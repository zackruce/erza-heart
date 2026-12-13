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
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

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
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                if let Ok(ev) = serde_json::from_str::<AffinityEvent>(line) {
                    by_pattern.insert(ev.affinity.pattern.clone(), ev.affinity);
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
            let mult = 1.0 + (existing.strength * MAX_RESONANCE_BOOST * 0.5).min(MAX_RESONANCE_BOOST);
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
        "warmth",
        "wonder",
        "bliss",
        "euphoria",
        "intimacy",
        "release",
        "calm",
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
            io::Error::new(io::ErrorKind::InvalidData, format!("affinity serialize: {e}"))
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
            assert!(mult > 1.0 && mult <= 1.250001, "multiplier must be bounded: {mult}");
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
}
