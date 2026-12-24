//! Emergent Affinities ("unexplained favourites" — HEART.md):
//! The positive living counterpart to `bruises.rs`.
//!
//! When a stimulus pattern repeatedly arrives with genuine positive resonance
//! (warmth, wonder, bliss, euphoria, intimacy, release, or bright valence) and
//! clear reading (low uncertainty), the heart quietly remembers that it likes it.
//! Future encounters carry a gentle, bounded resonance boost (`1.0..=1.25x`),
//! and `want.rs` can surface what the heart naturally gravitates toward.
//!
//! Append-only JSONL (`affinities.jsonl`), zero SQLite, zero static config edits.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ledger::RotateReport;
use crate::moment::Moment;

const MAX_AFFINITY: f64 = 1.0;
const MAX_RESONANCE_BOOST: f64 = 0.25; // max multiplier = 1.25x (gentle, never runaway)
const MIN_POSITIVE_VALENCE: f64 = 0.25;
const MIN_POSITIVE_DIAL: f64 = 0.35;
const MAX_FORM_UNCERTAINTY: f64 = 0.45;
const BASE_FORMATION: f64 = 0.22;
const REVISIT_GAIN: f64 = 0.14;
const NEGATIVE_DAMPEN: f64 = 0.85;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Affinity {
    pub pattern: String,
    pub strength: f64,
    pub hits: u32,
    pub first_ts: f64,
    pub last_ts: f64,
    pub why: String,
    #[serde(default)]
    pub dominant_dial: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffinityEvent {
    pub ts: f64,
    pub action: String, // "formed" | "deepened" | "cooled"
    pub affinity: Affinity,
}

#[derive(Debug, Clone, Default)]
pub struct AffinityStore {
    pub by_pattern: HashMap<String, Affinity>,
}

impl AffinityStore {
    pub fn load(dir: &Path) -> Self {
        let mut by_pattern = HashMap::new();
        let path = dir.join("affinities.jsonl");
        if let Ok(file) = File::open(path) {
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if let Ok(ev) = serde_json::from_str::<AffinityEvent>(trimmed) {
                            by_pattern.insert(ev.affinity.pattern.clone(), ev.affinity);
                        }
                    }
                }
            }
        }
        AffinityStore { by_pattern }
    }

    /// Evaluate a real (non-imagined) moment against the affinity store.
    /// Returns `(strength_multiplier, optional_event_to_persist)`.
    pub fn evaluate(&mut self, m: &Moment) -> (f64, Option<AffinityEvent>) {
        if m.imagined == Some(true) || m.stimulus.trim().is_empty() {
            return (1.0, None);
        }

        let pos = positive_resonance_score(m);
        let neg = is_negative_counter(m);

        if let Some(existing) = self.by_pattern.get_mut(&m.stimulus) {
            if pos.is_some() && m.uncertainty <= MAX_FORM_UNCERTAINTY {
                let (score, dom_dial) = pos.unwrap();
                let mult = 1.0 + (existing.strength * MAX_RESONANCE_BOOST).min(MAX_RESONANCE_BOOST);
                let delta = REVISIT_GAIN * score * (1.0 - existing.strength);
                existing.strength = (existing.strength + delta).clamp(0.0, MAX_AFFINITY);
                existing.hits = existing.hits.saturating_add(1);
                existing.last_ts = m.ts;
                if !m.why.trim().is_empty() {
                    existing.why = m.why.clone();
                }
                if dom_dial.is_some() {
                    existing.dominant_dial = dom_dial;
                }
                let ev = AffinityEvent {
                    ts: m.ts,
                    action: "deepened".into(),
                    affinity: existing.clone(),
                };
                return (mult, Some(ev));
            } else if neg {
                existing.strength = (existing.strength * NEGATIVE_DAMPEN).max(0.05);
                existing.last_ts = m.ts;
                let ev = AffinityEvent {
                    ts: m.ts,
                    action: "cooled".into(),
                    affinity: existing.clone(),
                };
                return (1.0, Some(ev));
            }
            let mult =
                1.0 + (existing.strength * MAX_RESONANCE_BOOST * 0.5).min(MAX_RESONANCE_BOOST);
            return (mult, None);
        }

        // Not yet an affinity: form one if this moment is clearly positive & resonant.
        if let Some((score, dom_dial)) = pos {
            if m.uncertainty <= MAX_FORM_UNCERTAINTY {
                let initial = (BASE_FORMATION * score * (0.8 + 0.4 * m.surprise.clamp(0.0, 1.0)))
                    .clamp(0.10, 0.45);
                let aff = Affinity {
                    pattern: m.stimulus.clone(),
                    strength: initial,
                    hits: 1,
                    first_ts: m.ts,
                    last_ts: m.ts,
                    why: if m.why.trim().is_empty() {
                        format!("resonant moment ({})", m.stimulus)
                    } else {
                        m.why.clone()
                    },
                    dominant_dial: dom_dial,
                };
                self.by_pattern.insert(m.stimulus.clone(), aff.clone());
                let ev = AffinityEvent {
                    ts: m.ts,
                    action: "formed".into(),
                    affinity: aff,
                };
                return (1.0, Some(ev));
            }
        }

        (1.0, None)
    }

    pub fn sorted_list(&self) -> Vec<Affinity> {
        let mut list: Vec<Affinity> = self.by_pattern.values().cloned().collect();
        list.sort_by(|a, b| {
            b.strength
                .total_cmp(&a.strength)
                .then_with(|| b.hits.cmp(&a.hits))
                .then_with(|| a.pattern.cmp(&b.pattern))
        });
        list
    }
}

fn positive_resonance_score(m: &Moment) -> Option<(f64, Option<String>)> {
    let val = m.pushes.get("valence").copied().unwrap_or(0.0);
    if val < -0.10 {
        return None;
    }
    let pos_dials = [
        "warmth", "wonder", "bliss", "euphoria", "intimacy", "release", "calm",
    ];
    let mut best_dial: Option<(&str, f64)> = None;
    for &d in &pos_dials {
        if let Some(&v) = m.pushes.get(d) {
            if v > best_dial.map(|x| x.1).unwrap_or(0.0) {
                best_dial = Some((d, v));
            }
        }
    }
    let best_v = best_dial.map(|x| x.1).unwrap_or(0.0);
    if val >= MIN_POSITIVE_VALENCE || best_v >= MIN_POSITIVE_DIAL {
        let score = (0.5 * val.max(0.0) + 0.7 * best_v).clamp(0.3, 1.0);
        Some((score, best_dial.map(|x| x.0.to_string())))
    } else {
        None
    }
}

fn is_negative_counter(m: &Moment) -> bool {
    let val = m.pushes.get("valence").copied().unwrap_or(0.0);
    let neg_peak = ["disgust", "fear", "cold", "frustration"]
        .iter()
        .filter_map(|k| m.pushes.get(*k).copied())
        .fold(0.0f64, f64::max);
    val <= -0.25 || neg_peak >= 0.35
}

pub fn load_affinities(dir: &Path) -> Vec<Affinity> {
    AffinityStore::load(dir).sorted_list()
}

pub fn append_affinity_events(dir: &Path, events: &[AffinityEvent]) -> io::Result<()> {
    if events.is_empty() {
        return Ok(());
    }
    let mut buf = String::with_capacity(events.len() * 200);
    for ev in events {
        let line = serde_json::to_string(ev).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("affinity serialize: {e}"),
            )
        })?;
        buf.push_str(&line);
        buf.push('\n');
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("affinities.jsonl"))?;
    f.write_all(buf.as_bytes())?;
    f.flush()?;
    f.sync_all()
}

/// Semantically compact `affinities.jsonl` when it exceeds `max_bytes`:
/// archives the full raw log to `dir/archive/` first, then atomically rewrites
/// one canonical `AffinityEvent` per active pattern from `AffinityStore` so
/// older untouched affinities are never lost.
pub fn compact_affinities_if_needed(
    dir: &Path,
    max_bytes: u64,
) -> io::Result<Option<RotateReport>> {
    let path = dir.join("affinities.jsonl");
    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let original_bytes = meta.len();
    if original_bytes <= max_bytes {
        return Ok(None);
    }

    let archive_dir = dir.join("archive");
    fs::create_dir_all(&archive_dir)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut archive_path = archive_dir.join(format!("affinities-{ts}.jsonl"));
    let mut seq = 1u32;
    while archive_path.exists() {
        archive_path = archive_dir.join(format!("affinities-{ts}-{seq}.jsonl"));
        seq += 1;
    }

    // 1. Archive full affinities.jsonl durably before modifying.
    fs::copy(&path, &archive_path)?;

    // 2. Load canonical active affinities (one per pattern).
    let active = AffinityStore::load(dir).sorted_list();

    // 3. Write one canonical event per active affinity to a unique temp file.
    let tmp = crate::outbox::unique_temp_path(&path);
    let mut new_bytes = 0u64;
    let kept_lines = active.len();
    let write_res: io::Result<()> = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        for a in active {
            let ev = AffinityEvent {
                ts: a.last_ts,
                action: "compacted".into(),
                affinity: a,
            };
            let line = serde_json::to_string(&ev).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("affinity compact serialize: {e}"),
                )
            })?;
            f.write_all(line.as_bytes())?;
            f.write_all(b"\n")?;
            new_bytes += (line.len() + 1) as u64;
        }
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp, &path) {
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(&path);
                if let Err(err2) = fs::rename(&tmp, &path) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err2);
                }
            } else {
                let _ = fs::remove_file(&tmp);
                return Err(err);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
    }

    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }

    Ok(Some(RotateReport {
        file: "affinities.jsonl".to_string(),
        original_bytes,
        archived_path: archive_path.display().to_string(),
        kept_lines,
        new_bytes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warm_moment(ts: f64, stim: &str) -> Moment {
        let mut pushes = HashMap::new();
        pushes.insert("valence".into(), 0.45);
        pushes.insert("warmth".into(), 0.55);
        pushes.insert("wonder".into(), 0.40);
        Moment {
            ts,
            source: "ears".into(),
            stimulus: stim.into(),
            why: "that chord opened the whole room".into(),
            uncertainty: 0.15,
            surprise: 0.65,
            pushes,
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        }
    }

    #[test]
    fn affinity_forms_deepens_bounded_and_ignores_imagined_dreams() {
        let mut store = AffinityStore::default();
        let m1 = warm_moment(10.0, "warm_cadence");
        let (mult1, ev1) = store.evaluate(&m1);
        assert!((mult1 - 1.0).abs() < 1e-9);
        assert_eq!(ev1.unwrap().action, "formed");

        let mut prev_s = store.by_pattern["warm_cadence"].strength;
        for i in 1..=8 {
            let (mult, ev) = store.evaluate(&warm_moment(10.0 + i as f64 * 10.0, "warm_cadence"));
            assert!(
                mult > 1.0 && mult <= 1.250001,
                "multiplier must be bounded: {mult}"
            );
            assert_eq!(ev.unwrap().action, "deepened");
            let cur_s = store.by_pattern["warm_cadence"].strength;
            assert!(cur_s >= prev_s && cur_s <= 1.0);
            prev_s = cur_s;
        }

        // Imagined dreams must never form or mutate affinities
        let mut dream = warm_moment(200.0, "dream_only_stim");
        dream.imagined = Some(true);
        let (dm, dev) = store.evaluate(&dream);
        assert!((dm - 1.0).abs() < 1e-9);
        assert!(dev.is_none());
        assert!(!store.by_pattern.contains_key("dream_only_stim"));
    }

    #[test]
    fn compact_affinities_preserves_older_untouched_patterns_and_archives_raw_log() {
        let dir =
            std::env::temp_dir().join(format!("erza_v2_affinity_compact_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut store = AffinityStore::default();
        let mut events = Vec::new();
        if let (_, Some(ev)) = store.evaluate(&warm_moment(1.0, "old_untouched_affinity")) {
            events.push(ev);
        }
        for i in 0..10 {
            if let (_, Some(ev)) =
                store.evaluate(&warm_moment(10.0 + i as f64, "frequent_affinity"))
            {
                events.push(ev);
            }
        }
        append_affinity_events(&dir, &events).unwrap();

        let before = load_affinities(&dir);
        assert_eq!(before.len(), 2);

        let rep = compact_affinities_if_needed(&dir, 100)
            .unwrap()
            .expect("should compact oversized affinities.jsonl");
        assert_eq!(rep.file, "affinities.jsonl");
        assert_eq!(rep.kept_lines, 2);
        assert!(rep.new_bytes < rep.original_bytes);
        assert!(Path::new(&rep.archived_path).exists());

        let after = load_affinities(&dir);
        assert_eq!(after.len(), before.len());
        for (a, b) in after.iter().zip(before.iter()) {
            assert_eq!(a.pattern, b.pattern);
            assert!((a.strength - b.strength).abs() < 1e-12);
            assert_eq!(a.hits, b.hits);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
