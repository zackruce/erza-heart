//! Zero-SQLite Autobiographical ChapterStore (`chapters.jsonl`).
//!
//! Organizes lived emotional spans into durable narrative chapters without
//! requiring SQLite or heavy indexes:
//! - Append-only `chapters.jsonl` event stream (`opened`, `updated`, `closed`)
//! - Explicit lifecycle (`open_chapter`, `close_chapter`) plus automatic
//!   moment tracking while a chapter is open
//! - Zero-SQLite `auto_segment_from_transitions()` to infer chapters directly
//!   from the bounded tail of `transitions.jsonl`

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::arc;
use crate::dials::{Dials, NAMES};
use crate::moment::Moment;
use crate::state::HeartState;

const MAX_DOMINANT_FEELINGS: usize = 6;
const MAX_KEY_STIMULI: usize = 6;
const MAX_PEAK_DIALS: usize = 5;

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    pub id: String,
    pub title: String,
    /// "open" | "closed"
    pub status: String,
    pub started_ts: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ts: Option<f64>,
    pub start_felt_age_rings: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_felt_age_rings: Option<f64>,
    pub start_wall_age_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_wall_age_s: Option<f64>,
    pub opening_feeling: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closing_feeling: Option<String>,
    #[serde(default)]
    pub dominant_feelings: Vec<String>,
    #[serde(default)]
    pub moment_count: u64,
    #[serde(default)]
    pub flood_count: u64,
    #[serde(default)]
    pub peak_dials: BTreeMap<String, f64>,
    #[serde(default)]
    pub key_stimuli: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterEvent {
    pub ts: f64,
    /// "opened" | "updated" | "closed"
    pub action: String,
    pub chapter: Chapter,
}

#[derive(Debug, Clone, Default)]
pub struct ChapterStore {
    order: Vec<String>,
    by_id: BTreeMap<String, Chapter>,
    next_seq: u64,
}

impl ChapterStore {
    pub fn path(dir: &Path) -> std::path::PathBuf {
        dir.join("chapters.jsonl")
    }

    pub fn load(dir: &Path) -> Self {
        let mut store = ChapterStore::default();
        let path = Self::path(dir);
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                if let Ok(ev) = serde_json::from_str::<ChapterEvent>(line) {
                    let id = ev.chapter.id.clone();
                    if let Some(num) = id.strip_prefix("ch_").and_then(|s| s.parse::<u64>().ok()) {
                        if num >= store.next_seq {
                            store.next_seq = num + 1;
                        }
                    }
                    if !store.by_id.contains_key(&id) {
                        store.order.push(id.clone());
                    }
                    store.by_id.insert(id, ev.chapter);
                }
            }
        }
        if store.next_seq == 0 {
            store.next_seq = (store.order.len() as u64) + 1;
        }
        store
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub fn current(&self) -> Option<&Chapter> {
        self.order
            .iter()
            .rev()
            .filter_map(|id| self.by_id.get(id))
            .find(|c| c.status == "open")
    }

    pub fn current_mut(&mut self) -> Option<&mut Chapter> {
        let open_id = self
            .order
            .iter()
            .rev()
            .find(|id| self.by_id.get(*id).map(|c| c.status == "open").unwrap_or(false))
            .cloned()?;
        self.by_id.get_mut(&open_id)
    }

    /// Return up to `limit` chapters ordered newest-first.
    pub fn list(&self, limit: usize) -> Vec<Chapter> {
        self.order
            .iter()
            .rev()
            .filter_map(|id| self.by_id.get(id).cloned())
            .take(limit)
            .collect()
    }

    fn append_event(dir: &Path, ev: &ChapterEvent) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(Self::path(dir))?;
        let line = serde_json::to_string(ev).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("chapter serialize: {e}"))
        })?;
        writeln!(f, "{line}")?;
        f.flush()?;
        Ok(())
    }

    /// Open a new named chapter, cleanly closing any currently open chapter first.
    pub fn open_chapter(
        &mut self,
        dir: &Path,
        title: &str,
        state: &HeartState,
        feeling: &str,
        ts: f64,
    ) -> io::Result<Chapter> {
        let clean_title = title.trim();
        let final_title = if clean_title.is_empty() {
            "untitled chapter".to_string()
        } else {
            clean_title.to_string()
        };

        if self.current().is_some() {
            let _ = self.close_chapter(dir, state, feeling, ts, Some("auto-closed on new chapter"))?;
        }

        let seq = self.next_seq.max(1);
        self.next_seq = seq + 1;
        let id = format!("ch_{seq:04}");
        let feeling_s = if feeling.trim().is_empty() {
            "unmapped".to_string()
        } else {
            feeling.to_string()
        };
        let mut ch = Chapter {
            id: id.clone(),
            title: final_title,
            status: "open".to_string(),
            started_ts: round2(ts),
            ended_ts: None,
            start_felt_age_rings: round2(state.felt_age_rings),
            end_felt_age_rings: None,
            start_wall_age_s: round2(state.wall_age_s),
            end_wall_age_s: None,
            opening_feeling: feeling_s.clone(),
            closing_feeling: None,
            dominant_feelings: vec![feeling_s],
            moment_count: 0,
            flood_count: 0,
            peak_dials: top_dials_map(&state.now()),
            key_stimuli: Vec::new(),
            note: None,
            summary: String::new(),
        };
        ch.summary = format_chapter_summary(&ch);

        Self::append_event(
            dir,
            &ChapterEvent {
                ts: round2(ts),
                action: "opened".into(),
                chapter: ch.clone(),
            },
        )?;
        self.order.push(id.clone());
        self.by_id.insert(id, ch.clone());
        Ok(ch)
    }

    /// Close the currently open chapter (if any) and persist the closure event.
    pub fn close_chapter(
        &mut self,
        dir: &Path,
        state: &HeartState,
        feeling: &str,
        ts: f64,
        note: Option<&str>,
    ) -> io::Result<Option<Chapter>> {
        let Some(ch) = self.current_mut() else {
            return Ok(None);
        };
        let feeling_s = if feeling.trim().is_empty() {
            ch.dominant_feelings
                .last()
                .cloned()
                .unwrap_or_else(|| "unmapped".to_string())
        } else {
            feeling.to_string()
        };
        ch.status = "closed".to_string();
        ch.ended_ts = Some(round2(ts));
        ch.end_felt_age_rings = Some(round2(state.felt_age_rings));
        ch.end_wall_age_s = Some(round2(state.wall_age_s));
        ch.closing_feeling = Some(feeling_s.clone());
        push_unique_bounded(&mut ch.dominant_feelings, &feeling_s, MAX_DOMINANT_FEELINGS);
        if let Some(n) = note.filter(|s| !s.trim().is_empty()) {
            ch.note = Some(n.trim().to_string());
        }
        ch.summary = format_chapter_summary(ch);
        let closed = ch.clone();

        Self::append_event(
            dir,
            &ChapterEvent {
                ts: round2(ts),
                action: "closed".into(),
                chapter: closed.clone(),
            },
        )?;
        Ok(Some(closed))
    }

    /// Record a real moment into the currently open chapter (if one is open).
    /// Imagined dream moments are never mixed into autobiographical chapters.
    pub fn record_moment(
        &mut self,
        dir: &Path,
        m: &Moment,
        feeling: &str,
        now: &Dials,
        flooded: bool,
    ) -> io::Result<bool> {
        if m.imagined == Some(true) {
            return Ok(false);
        }
        let Some(ch) = self.current_mut() else {
            return Ok(false);
        };
        ch.moment_count = ch.moment_count.saturating_add(1);
        if flooded {
            ch.flood_count = ch.flood_count.saturating_add(1);
        }
        if !feeling.trim().is_empty() {
            push_unique_bounded(&mut ch.dominant_feelings, feeling, MAX_DOMINANT_FEELINGS);
        }
        if !m.stimulus.trim().is_empty() {
            push_unique_bounded(&mut ch.key_stimuli, &m.stimulus, MAX_KEY_STIMULI);
        }
        merge_peak_dials(&mut ch.peak_dials, now);
        ch.summary = format_chapter_summary(ch);
        let updated = ch.clone();

        Self::append_event(
            dir,
            &ChapterEvent {
                ts: round2(m.ts),
                action: "updated".into(),
                chapter: updated,
            },
        )?;
        Ok(true)
    }

    /// Zero-SQLite automatic chapter segmentation directly from the bounded tail
    /// of `transitions.jsonl`. Splits chapters when idle gap >= `gap_s` or a
    /// flood onset marks a dramatic turn.
    pub fn auto_segment_from_transitions(
        dir: &Path,
        gap_s: f64,
        limit: usize,
    ) -> io::Result<Vec<Chapter>> {
        let records = arc::read_recent_transitions(dir, limit.max(1))?;
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let gap_threshold = if gap_s.is_finite() && gap_s > 0.0 {
            gap_s
        } else {
            1800.0
        };

        let mut buckets: Vec<Vec<&crate::ledger::TransitionRecord>> = Vec::new();
        for rec in &records {
            let start_new = match buckets.last().and_then(|b| b.last()) {
                None => true,
                Some(prev) => {
                    let dt = (rec.ts - prev.ts).max(0.0);
                    dt >= gap_threshold || (rec.kind == "flood_enter" && !prev.flooded && buckets.last().map(|b| b.len()).unwrap_or(0) >= 3)
                }
            };
            if start_new {
                buckets.push(vec![rec]);
            } else if let Some(b) = buckets.last_mut() {
                b.push(rec);
            }
        }

        let mut chapters = Vec::with_capacity(buckets.len());
        for (idx, bucket) in buckets.iter().enumerate() {
            let first = bucket[0];
            let last = bucket[bucket.len() - 1];
            let open_feel = first
                .top_feelings
                .first()
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "unmapped".to_string());
            let close_feel = last
                .top_feelings
                .first()
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "unmapped".to_string());

            let mut dom_feelings = Vec::new();
            let mut key_stimuli = Vec::new();
            let mut peak_dials = BTreeMap::new();
            let mut flood_count = 0u64;
            for r in bucket {
                if let Some(f) = r.top_feelings.first() {
                    push_unique_bounded(&mut dom_feelings, &f.name, MAX_DOMINANT_FEELINGS);
                }
                if let Some(ref s) = r.stimulus {
                    push_unique_bounded(&mut key_stimuli, s, MAX_KEY_STIMULI);
                }
                if r.kind == "flood_enter" {
                    flood_count += 1;
                }
                merge_peak_dials(&mut peak_dials, &r.post_now);
            }

            let title = if open_feel == close_feel {
                format!("auto: {open_feel}")
            } else {
                format!("auto: {open_feel} -> {close_feel}")
            };
            let is_last = idx + 1 == buckets.len();
            let mut ch = Chapter {
                id: format!("auto_{:04}", idx + 1),
                title,
                status: if is_last { "open" } else { "closed" }.to_string(),
                started_ts: round2(first.ts),
                ended_ts: if is_last { None } else { Some(round2(last.ts)) },
                start_felt_age_rings: round2(first.felt_age_rings),
                end_felt_age_rings: if is_last {
                    None
                } else {
                    Some(round2(last.felt_age_rings))
                },
                start_wall_age_s: round2(first.wall_age_s),
                end_wall_age_s: if is_last {
                    None
                } else {
                    Some(round2(last.wall_age_s))
                },
                opening_feeling: open_feel,
                closing_feeling: if is_last { None } else { Some(close_feel) },
                dominant_feelings: dom_feelings,
                moment_count: bucket.len() as u64,
                flood_count,
                peak_dials,
                key_stimuli,
                note: None,
                summary: String::new(),
            };
            ch.summary = format_chapter_summary(&ch);
            chapters.push(ch);
        }
        Ok(chapters)
    }
}

fn push_unique_bounded(vec: &mut Vec<String>, item: &str, max_len: usize) {
    if vec.iter().any(|x| x == item) {
        return;
    }
    if vec.len() >= max_len {
        vec.remove(0);
    }
    vec.push(item.to_string());
}

fn top_dials_map(d: &Dials) -> BTreeMap<String, f64> {
    let mut pairs: Vec<(&str, f64)> = NAMES
        .iter()
        .enumerate()
        .map(|(i, &n)| (n, d.get_idx(i)))
        .filter(|(_, v)| v.abs() >= 0.15)
        .collect();
    pairs.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    pairs.truncate(MAX_PEAK_DIALS);
    pairs
        .into_iter()
        .map(|(k, v)| (k.to_string(), round3(v)))
        .collect()
}

fn merge_peak_dials(peaks: &mut BTreeMap<String, f64>, d: &Dials) {
    for (i, &name) in NAMES.iter().enumerate() {
        let v = d.get_idx(i);
        if v.abs() < 0.15 {
            continue;
        }
        let rounded = round3(v);
        match peaks.get(name) {
            Some(&prev) if prev.abs() >= rounded.abs() => {}
            _ => {
                peaks.insert(name.to_string(), rounded);
            }
        }
    }
    if peaks.len() > MAX_PEAK_DIALS {
        let mut sorted: Vec<(String, f64)> = peaks.iter().map(|(k, &v)| (k.clone(), v)).collect();
        sorted.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        sorted.truncate(MAX_PEAK_DIALS);
        *peaks = sorted.into_iter().collect();
    }
}

fn format_chapter_summary(ch: &Chapter) -> String {
    let arc_str = if ch.dominant_feelings.is_empty() {
        ch.opening_feeling.clone()
    } else if ch.dominant_feelings.len() <= 3 {
        ch.dominant_feelings.join(" -> ")
    } else {
        format!(
            "{} -> ... -> {}",
            ch.dominant_feelings[0],
            ch.dominant_feelings[ch.dominant_feelings.len() - 1]
        )
    };
    let flood_tag = if ch.flood_count > 0 {
        format!(", {} flood(s)", ch.flood_count)
    } else {
        String::new()
    };
    format!(
        "[{}] '{}' ({}): {} ({} moment(s){flood_tag})",
        ch.id, ch.title, ch.status, arc_str, ch.moment_count
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Params;
    use std::collections::HashMap;

    #[test]
    fn chapter_store_opens_tracks_persists_and_closes_without_sqlite() {
        let dir = std::env::temp_dir().join(format!("erza_chapters_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let params = Params::default();
        let mut state = HeartState::new(&params);
        let mut store = ChapterStore::load(&dir);
        assert!(store.current().is_none());

        let ch1 = store
            .open_chapter(&dir, "late-night build", &state, "steady", 100.0)
            .unwrap();
        assert_eq!(ch1.id, "ch_0001");
        assert_eq!(ch1.status, "open");

        let mut pushes = HashMap::new();
        pushes.insert("warmth".into(), 0.55);
        state.apply_push(&params, &pushes, 1.0);
        let m = Moment {
            ts: 120.0,
            source: "zack".into(),
            stimulus: "warm_recognition".into(),
            why: "felt seen".into(),
            uncertainty: 0.1,
            surprise: 0.4,
            pushes,
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        assert!(store
            .record_moment(&dir, &m, "warmth", &state.now(), false)
            .unwrap());

        // Imagined dream moments must never mutate chapters.
        let mut dream_m = m.clone();
        dream_m.imagined = Some(true);
        dream_m.stimulus = "dream_echo".into();
        assert!(!store
            .record_moment(&dir, &dream_m, "dreaming", &state.now(), false)
            .unwrap());

        let closed = store
            .close_chapter(&dir, &state, "content", 200.0, Some("wrapped cleanly"))
            .unwrap()
            .expect("must close open chapter");
        assert_eq!(closed.status, "closed");
        assert_eq!(closed.moment_count, 1);
        assert_eq!(closed.note.as_deref(), Some("wrapped cleanly"));
        assert!(!closed.key_stimuli.contains(&"dream_echo".to_string()));

        // Reload from chapters.jsonl deterministically.
        let reloaded = ChapterStore::load(&dir);
        assert_eq!(reloaded.len(), 1);
        assert!(reloaded.current().is_none());
        let listed = reloaded.list(10);
        assert_eq!(listed[0].id, "ch_0001");
        assert_eq!(listed[0].status, "closed");
        assert_eq!(listed[0].moment_count, 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
