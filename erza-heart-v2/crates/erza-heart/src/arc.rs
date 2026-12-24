//! Zero-SQLite emotional trajectory & narrative arc reader for 24x7 VM and Muse/AI agents.
//!
//! Reads only the tail of `transitions.jsonl` in bounded I/O and memory (O(1) even on
//! multi-month 24x7 VM ledgers) and summarizes how the heart moved across recent moments:
//! feeling sequence, dominant dial shifts, causal trigger chain, flood episodes, and trend.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::dials::NAMES;
use crate::ledger::TransitionRecord;

/// Maximum bytes read from the tail of `transitions.jsonl` per query (256 KiB).
/// Enough for ~250-400 transition records while staying strictly bounded on a 24x7 VM.
const TAIL_READ_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialShift {
    pub dial: String,
    pub from: f64,
    pub to: f64,
    pub delta: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArcTrigger {
    pub ts: f64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stimulus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    pub feeling: String,
    pub confidence: f64,
    pub flooded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmotionalArc {
    pub window_events: usize,
    pub window_wall_s: f64,
    pub window_tau_rings: f64,
    /// Trend classification: "empty" | "steady" | "rising" | "settling" | "turbulent" | "flooding"
    pub trend: String,
    /// Consecutive deduplicated primary feeling names across the window.
    pub feeling_path: Vec<String>,
    /// Top dials that shifted most from the start of the window to the end.
    pub net_dial_shifts: Vec<DialShift>,
    /// Recent causal triggers (oldest -> newest within the window).
    pub triggers: Vec<ArcTrigger>,
    /// Number of flood_enter events observed in the window.
    pub flood_episodes: usize,
    /// Compact one-line summary suitable for LLM / Muse system prompts.
    pub summary: String,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Read up to the last `limit` valid `TransitionRecord`s from `dir/transitions.jsonl`
/// using a bounded tail seek so memory and I/O stay O(1) regardless of total ledger size.
pub fn read_recent_transitions(dir: &Path, limit: usize) -> io::Result<Vec<TransitionRecord>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let path = dir.join("transitions.jsonl");
    let mut file = match File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };

    let len = file.metadata()?.len();
    if len == 0 {
        return Ok(Vec::new());
    }

    // Scale read window gently with limit while keeping a hard cap of 1 MiB.
    let budget = ((limit as u64).saturating_mul(2048))
        .max(TAIL_READ_BYTES)
        .min(1024 * 1024);
    let start = len.saturating_sub(budget);
    file.seek(SeekFrom::Start(start))?;

    let mut raw = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw);

    // If we started mid-file, discard the potentially partial first line.
    let mut lines = text.lines();
    if start > 0 {
        let _ = lines.next();
    }

    let mut records: Vec<TransitionRecord> = lines
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<TransitionRecord>(l).ok())
        .collect();

    if records.len() > limit {
        let drain_end = records.len() - limit;
        records.drain(0..drain_end);
    }
    Ok(records)
}

/// Compute an `EmotionalArc` from a chronological slice of `TransitionRecord`s.
pub fn summarize_arc(records: &[TransitionRecord]) -> EmotionalArc {
    if records.is_empty() {
        return EmotionalArc {
            window_events: 0,
            window_wall_s: 0.0,
            window_tau_rings: 0.0,
            trend: "empty".to_string(),
            feeling_path: Vec::new(),
            net_dial_shifts: Vec::new(),
            triggers: Vec::new(),
            flood_episodes: 0,
            summary: "no recorded emotional transitions yet".to_string(),
        };
    }

    let first = &records[0];
    let last = &records[records.len() - 1];

    let window_wall_s = (last.wall_age_s - first.wall_age_s)
        .max(last.ts - first.ts)
        .max(0.0);
    let window_tau_rings = (last.felt_age_rings - first.felt_age_rings).max(0.0);

    let mut feeling_path: Vec<String> = Vec::new();
    let mut triggers: Vec<ArcTrigger> = Vec::with_capacity(records.len());
    let mut flood_episodes: usize = 0;

    for r in records {
        if r.kind == "flood_enter" {
            flood_episodes += 1;
        }
        let primary = r
            .top_feelings
            .first()
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "unmapped".to_string());
        if feeling_path.last().map(|s| s.as_str()) != Some(primary.as_str()) {
            feeling_path.push(primary.clone());
        }
        triggers.push(ArcTrigger {
            ts: round2(r.ts),
            kind: r.kind.clone(),
            stimulus: r.stimulus.clone(),
            why: r.why.clone(),
            feeling: primary,
            confidence: round3(r.confidence),
            flooded: r.flooded,
        });
    }

    let start_arr = first.pre_now.as_array();
    let end_arr = last.post_now.as_array();
    let mut shifts: Vec<DialShift> = NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| DialShift {
            dial: (*name).to_string(),
            from: round3(start_arr[i]),
            to: round3(end_arr[i]),
            delta: round3(end_arr[i] - start_arr[i]),
        })
        .filter(|s| s.delta.abs() >= 0.02)
        .collect();
    shifts.sort_by(|a, b| b.delta.abs().total_cmp(&a.delta.abs()));
    shifts.truncate(5);

    let d_val = end_arr[0] - start_arr[0]; // valence
    let d_tens = end_arr[2] - start_arr[2]; // tension
    let d_calm = end_arr[17] - start_arr[17]; // calm
    let d_rel = end_arr[3] - start_arr[3]; // release
    let max_abs_delta = shifts.first().map(|s| s.delta.abs()).unwrap_or(0.0);

    let trend = if last.flooded || flood_episodes > 0 {
        "flooding"
    } else if feeling_path.len() >= 4 && d_tens.abs() < 0.15 && d_val.abs() < 0.15 {
        "turbulent"
    } else if d_tens <= -0.08 || (d_calm + d_rel) >= 0.12 {
        "settling"
    } else if d_val >= 0.08 || d_tens >= 0.08 || max_abs_delta >= 0.12 {
        "rising"
    } else {
        "steady"
    }
    .to_string();

    let path_str = if feeling_path.len() <= 5 {
        feeling_path.join(" -> ")
    } else {
        let head = &feeling_path[..2];
        let tail = &feeling_path[feeling_path.len() - 2..];
        format!("{} -> ... -> {}", head.join(" -> "), tail.join(" -> "))
    };

    let shift_str = if shifts.is_empty() {
        String::new()
    } else {
        let top2: Vec<String> = shifts
            .iter()
            .take(2)
            .map(|s| format!("{:+.2} {}", s.delta, s.dial))
            .collect();
        format!(" ({})", top2.join(", "))
    };

    let summary = format!(
        "{trend}: {path_str}{shift_str} across {} event(s)",
        records.len()
    );

    EmotionalArc {
        window_events: records.len(),
        window_wall_s: round2(window_wall_s),
        window_tau_rings: round2(window_tau_rings),
        trend,
        feeling_path,
        net_dial_shifts: shifts,
        triggers,
        flood_episodes,
        summary,
    }
}

/// Convenience helper: read the tail of `transitions.jsonl` and summarize the arc.
pub fn compute_arc(dir: &Path, limit: usize) -> io::Result<EmotionalArc> {
    let records = read_recent_transitions(dir, limit)?;
    Ok(summarize_arc(&records))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dials::Dials;
    use crate::profiles::Reading;
    use std::fs;
    use std::io::Write;

    fn make_rec(
        ts: f64,
        kind: &str,
        stimulus: Option<&str>,
        feeling: &str,
        pre: Dials,
        post: Dials,
        flooded: bool,
    ) -> TransitionRecord {
        TransitionRecord {
            ts,
            kind: kind.to_string(),
            stimulus: stimulus.map(|s| s.to_string()),
            why: Some("test cue".to_string()),
            dedup_key: None,
            pre_now: pre,
            post_now: post,
            top_feelings: vec![Reading {
                name: feeling.to_string(),
                share: 0.72,
            }],
            confidence: 0.72,
            flooded,
            tau_rings: ts,
            felt_age_rings: ts * 1.2,
            wall_age_s: ts,
        }
    }

    #[test]
    fn empty_arc_when_missing_file() {
        let dir = std::env::temp_dir().join(format!("erza_arc_empty_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let arc = compute_arc(&dir, 10).unwrap();
        assert_eq!(arc.window_events, 0);
        assert_eq!(arc.trend, "empty");
        assert!(arc.feeling_path.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rising_and_flooding_trends_and_deduped_path() {
        let mut d0 = Dials::default();
        d0.calm = 0.5;
        let mut d1 = d0;
        d1.tension = 0.45;
        d1.valence = 0.2;
        let mut d2 = d1;
        d2.valence = 0.55;
        d2.warmth = 0.65;

        let recs = vec![
            make_rec(
                10.0,
                "moment",
                Some("buildup_tension"),
                "anticipation",
                d0,
                d1,
                false,
            ),
            make_rec(
                14.0,
                "moment",
                Some("buildup_tension"),
                "anticipation",
                d1,
                d1,
                false,
            ),
            make_rec(
                18.0,
                "moment",
                Some("resolution_home"),
                "warm_release",
                d1,
                d2,
                false,
            ),
        ];

        let arc = summarize_arc(&recs);
        assert_eq!(arc.window_events, 3);
        assert_eq!(arc.trend, "rising");
        assert_eq!(arc.feeling_path, vec!["anticipation", "warm_release"]);
        assert_eq!(arc.flood_episodes, 0);
        assert!(
            arc.net_dial_shifts
                .iter()
                .any(|s| s.dial == "warmth" && s.delta > 0.6)
        );
        assert!(arc.summary.contains("anticipation -> warm_release"));

        let flood_recs = vec![make_rec(
            20.0,
            "flood_enter",
            Some("acoustic_startle"),
            "overwhelmed",
            d1,
            d2,
            true,
        )];
        let farc = summarize_arc(&flood_recs);
        assert_eq!(farc.trend, "flooding");
        assert_eq!(farc.flood_episodes, 1);
    }

    #[test]
    fn tail_reader_handles_large_file_and_malformed_lines() {
        let dir = std::env::temp_dir().join(format!("erza_arc_tail_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let path = dir.join("transitions.jsonl");
        let mut f = File::create(&path).unwrap();
        let d0 = Dials::default();
        // Write > 300 KiB of transitions to force mid-file tail seek
        for i in 0..800 {
            let mut d = Dials::default();
            d.valence = ((i % 10) as f64) * 0.05;
            let rec = make_rec(
                i as f64,
                "moment",
                Some(&format!("stim_{i}")),
                &format!("feel_{}", i % 5),
                d0,
                d,
                false,
            );
            writeln!(f, "{}", serde_json::to_string(&rec).unwrap()).unwrap();
        }
        // Append a malformed trailing line to confirm graceful skip
        writeln!(f, "{{not valid json").unwrap();
        f.flush().unwrap();

        let recent = read_recent_transitions(&dir, 5).unwrap();
        assert_eq!(recent.len(), 5);
        assert_eq!(recent[0].stimulus.as_deref(), Some("stim_795"));
        assert_eq!(recent[4].stimulus.as_deref(), Some("stim_799"));

        let _ = fs::remove_dir_all(&dir);
    }
}
