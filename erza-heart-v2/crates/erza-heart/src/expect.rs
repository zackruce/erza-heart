//! Expectation Engine (#2): transition statistics over stimulus sequences
//! rebuilt from `ledger.jsonl`. Computes information-theoretic surprise for
//! incoming moments that omit an explicit `surprise` value, without ever
//! altering Erza's feeling definitions.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::Path;

use crate::moment::Moment;
use crate::outbox::atomic_write_bytes;

pub const MODEL_SCHEMA_VERSION: u32 = 1;
const START_TOKEN: &str = "<START>";
const LAPLACE_ALPHA: f64 = 0.5;
/// Normalization scale: surprise = clamp(-ln(P) / LN_NORM, 0.0, 1.0).
/// P = 0.01 -> -ln(0.01)/4.605 ~= 1.0; P = 0.50 -> ~0.15; P = 0.90 -> ~0.02.
const LN_NORM: f64 = 4.605_170_185_988_091;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpectModel {
    pub schema_version: u32,
    pub total_events: u64,
    /// Unigram stimulus counts.
    pub unigrams: BTreeMap<String, u64>,
    /// First-order Markov transitions: prev_stimulus -> (next_stimulus -> count).
    pub transitions: BTreeMap<String, BTreeMap<String, u64>>,
    /// Second-order backoff context: "prev2|prev1" -> (next_stimulus -> count).
    #[serde(default)]
    pub bigrams: BTreeMap<String, BTreeMap<String, u64>>,
    /// Most recent two observed stimuli for live streaming inference.
    #[serde(default)]
    pub prev2: Option<String>,
    #[serde(default)]
    pub prev1: Option<String>,
}

impl Default for ExpectModel {
    fn default() -> Self {
        ExpectModel {
            schema_version: MODEL_SCHEMA_VERSION,
            total_events: 0,
            unigrams: BTreeMap::new(),
            transitions: BTreeMap::new(),
            bigrams: BTreeMap::new(),
            prev2: None,
            prev1: None,
        }
    }
}

impl ExpectModel {
    pub fn model_path(dir: &Path) -> std::path::PathBuf {
        dir.join("expect_model.json")
    }

    pub fn load_or_default(dir: &Path) -> Self {
        let path = Self::model_path(dir);
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(m) = serde_json::from_str::<ExpectModel>(&text) {
                if m.schema_version == MODEL_SCHEMA_VERSION {
                    return m;
                }
            }
        }
        Self::default()
    }

    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("expect serialize: {e}"))
        })?;
        atomic_write_bytes(&Self::model_path(dir), &bytes)
    }

    /// Rebuild a clean expectation model deterministically from `ledger.jsonl`.
    /// Imagined dream moments (`imagined == Some(true)`) are excluded so dreams
    /// never corrupt real musical/conversational expectations.
    pub fn rebuild_from_ledger(dir: &Path) -> io::Result<Self> {
        let mut model = Self::default();
        let ledger_path = dir.join("ledger.jsonl");
        if let Ok(text) = fs::read_to_string(ledger_path) {
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                if let Ok(m) = serde_json::from_str::<Moment>(line) {
                    if m.imagined == Some(true) {
                        continue;
                    }
                    model.observe(&m.stimulus);
                }
            }
        }
        Ok(model)
    }

    /// Predict probability of `next` given the current streaming context
    /// `(prev2, prev1)` using interpolated 2nd-order -> 1st-order -> unigram
    /// Laplace smoothing.
    pub fn probability(&self, next: &str) -> f64 {
        let prev1 = self.prev1.as_deref().unwrap_or(START_TOKEN);
        self.probability_given(self.prev2.as_deref(), prev1, next)
    }

    pub fn probability_given(&self, prev2: Option<&str>, prev1: &str, next: &str) -> f64 {
        let vocab = (self.unigrams.len().max(1) + 1) as f64;

        // Unigram probability with Laplace smoothing.
        let uni_count = self.unigrams.get(next).copied().unwrap_or(0) as f64;
        let p_uni = (uni_count + LAPLACE_ALPHA) / (self.total_events as f64 + LAPLACE_ALPHA * vocab);

        // First-order transition probability P(next | prev1).
        let p_1 = if let Some(row) = self.transitions.get(prev1) {
            let row_total: u64 = row.values().sum();
            let c = row.get(next).copied().unwrap_or(0) as f64;
            (c + LAPLACE_ALPHA) / (row_total as f64 + LAPLACE_ALPHA * vocab)
        } else {
            p_uni
        };

        // Second-order transition probability P(next | prev2, prev1).
        let p_2 = if let Some(p2) = prev2 {
            let key = format!("{p2}|{prev1}");
            if let Some(row) = self.bigrams.get(&key) {
                let row_total: u64 = row.values().sum();
                let c = row.get(next).copied().unwrap_or(0) as f64;
                Some((c + LAPLACE_ALPHA) / (row_total as f64 + LAPLACE_ALPHA * vocab))
            } else {
                None
            }
        } else {
            None
        };

        let p = match p_2 {
            Some(p2) => 0.50 * p2 + 0.35 * p_1 + 0.15 * p_uni,
            None => 0.70 * p_1 + 0.30 * p_uni,
        };
        p.clamp(1e-6, 1.0)
    }

    /// Information-theoretic surprise normalized into `0.0..=1.0`.
    /// When the model has no history yet (`total_events == 0`), returns a
    /// neutral `0.50` baseline surprise.
    pub fn surprise_for(&self, next: &str) -> f64 {
        if self.total_events == 0 {
            return 0.50;
        }
        let p = self.probability(next);
        ((-p.ln()) / LN_NORM).clamp(0.0, 1.0)
    }

    pub fn surprise_given(&self, prev1: &str, next: &str) -> f64 {
        if self.total_events == 0 {
            return 0.50;
        }
        let p = self.probability_given(None, prev1, next);
        ((-p.ln()) / LN_NORM).clamp(0.0, 1.0)
    }

    /// Shannon entropy (bits) of the next-stimulus distribution from `prev1`.
    pub fn entropy_bits_from(&self, prev1: &str) -> f64 {
        let Some(row) = self.transitions.get(prev1) else {
            return 0.0;
        };
        let total: u64 = row.values().sum();
        if total == 0 {
            return 0.0;
        }
        let mut h = 0.0;
        for &c in row.values() {
            if c > 0 {
                let p = c as f64 / total as f64;
                h -= p * p.log2();
            }
        }
        h
    }

    /// Record a real observed stimulus and advance streaming context.
    pub fn observe(&mut self, stimulus: &str) {
        if stimulus.trim().is_empty() {
            return;
        }
        let prev1 = self
            .prev1
            .clone()
            .unwrap_or_else(|| START_TOKEN.to_string());
        *self.unigrams.entry(stimulus.to_string()).or_insert(0) += 1;
        *self
            .transitions
            .entry(prev1.clone())
            .or_default()
            .entry(stimulus.to_string())
            .or_insert(0) += 1;
        if let Some(prev2) = &self.prev2 {
            let key = format!("{prev2}|{prev1}");
            *self
                .bigrams
                .entry(key)
                .or_default()
                .entry(stimulus.to_string())
                .or_insert(0) += 1;
        }
        self.total_events += 1;
        self.prev2 = self.prev1.take();
        self.prev1 = Some(stimulus.to_string());
    }

    /// Top `limit` most likely next stimuli from `prev1` with probabilities.
    pub fn top_next(&self, prev1: &str, limit: usize) -> Vec<(String, f64, u64)> {
        let Some(row) = self.transitions.get(prev1) else {
            return Vec::new();
        };
        let mut items: Vec<(String, f64, u64)> = row
            .iter()
            .map(|(k, &c)| (k.clone(), self.probability_given(None, prev1, k), c))
            .collect();
        items.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.1.total_cmp(&a.1)));
        items.truncate(limit);
        items
    }

    /// Helper returning unigram summary counts as a standard HashMap.
    #[allow(dead_code)]
    pub fn counts_map(&self) -> HashMap<String, u64> {
        self.unigrams
            .iter()
            .map(|(k, &v)| (k.clone(), v))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_transition_lowers_surprise_while_betrayal_spikes_it() {
        let mut model = ExpectModel::default();
        // Train strong habit: buildup -> kick_returns
        for _ in 0..12 {
            model.observe("buildup_tension");
            model.observe("kick_returns");
        }
        model.observe("buildup_tension");
        let expected_s = model.surprise_for("kick_returns");
        let betrayal_s = model.surprise_for("drop_denied_twice");
        assert!(
            expected_s < 0.25,
            "learned transition must have low surprise, got {expected_s}"
        );
        assert!(
            betrayal_s > expected_s + 0.35,
            "unexpected transition must be far more surprising ({betrayal_s} vs {expected_s})"
        );
    }

    #[test]
    fn rebuild_from_ledger_excludes_imagined_dreams_and_persists() {
        let dir = std::env::temp_dir().join(format!("erza_v2_expect_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let lines = concat!(
            r#"{"ts":1.0,"source":"ears","stimulus":"a","why":"x","uncertainty":0.1,"surprise":0.5,"pushes":{}}"#,
            "\n",
            r#"{"ts":2.0,"source":"ears","stimulus":"b","why":"x","uncertainty":0.1,"surprise":0.5,"pushes":{}}"#,
            "\n",
            r#"{"ts":3.0,"source":"self","stimulus":"dream_x","why":"imagined","uncertainty":0.8,"surprise":0.4,"pushes":{},"imagined":true}"#,
            "\n"
        );
        fs::write(dir.join("ledger.jsonl"), lines).unwrap();

        let model = ExpectModel::rebuild_from_ledger(&dir).unwrap();
        assert_eq!(model.total_events, 2);
        assert!(!model.unigrams.contains_key("dream_x"));
        model.save(&dir).unwrap();
        let reloaded = ExpectModel::load_or_default(&dir);
        assert_eq!(reloaded.total_events, 2);

        let _ = fs::remove_dir_all(&dir);
    }
}

