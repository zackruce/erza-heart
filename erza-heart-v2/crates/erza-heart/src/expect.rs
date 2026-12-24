//! Expectation Engine v2: source-conditioned, recency-weighted, rhythm-aware
//! transition statistics rebuilt from `ledger.jsonl`.
//!
//! Upgrades over v1 (while auto-migrating v1 `expect_model.json` seamlessly):
//! - Source-conditioned transitions `P(next | source, prev1)` so music (`ears`)
//!   habits never dilute conversational (`zack`/`words`) expectations.
//! - Exponential recency-weighted transitions (`recency_transitions`) so fresh
//!   sessions adapt smoothly without erasing long-term habits.
//! - Adaptive confidence-weighted backoff (Kneser-Ney style sample-size blending)
//!   across 2nd-order bigram -> source-conditioned -> recency -> global 1st-order
//!   -> unigram.
//! - Welford online inter-event timing rhythm (`mean_dt_s`, `m2_dt_s`, `dt_samples`)
//!   contributing a gentle bounded timing-surprise term when cadence breaks sharply.
//! - Live calibration telemetry (`ema_surprise`, `high_surprise_streak`, `perplexity_estimate()`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::Path;

use crate::moment::Moment;
use crate::outbox::atomic_write_bytes;

pub const MODEL_SCHEMA_VERSION: u32 = 2;
const START_TOKEN: &str = "<START>";
const LAPLACE_ALPHA: f64 = 0.5;
const RECENCY_DECAY: f64 = 0.94;
const RECENCY_PRUNE_EPS: f64 = 1e-3;
const EMA_ALPHA: f64 = 0.15;
/// Normalization scale: surprise = clamp(-ln(P) / LN_NORM, 0.0, 1.0).
/// P = 0.01 -> -ln(0.01)/4.605 ~= 1.0; P = 0.50 -> ~0.15; P = 0.90 -> ~0.02.
const LN_NORM: f64 = 4.605_170_185_988_091;

fn default_ema_surprise() -> f64 {
    0.50
}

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
    /// v2: Source-conditioned first-order transitions: source -> prev1 -> (next -> count).
    #[serde(default)]
    pub by_source: BTreeMap<String, BTreeMap<String, BTreeMap<String, u64>>>,
    /// v2: Exponentially decayed recent transition weights: prev1 -> (next -> weight).
    #[serde(default)]
    pub recency_transitions: BTreeMap<String, BTreeMap<String, f64>>,
    /// v2: Most recent observed source.
    #[serde(default)]
    pub last_source: Option<String>,
    /// v2: Timestamp (unix seconds) of the most recent observed event.
    #[serde(default)]
    pub last_ts: Option<f64>,
    /// v2: Welford online inter-event interval (`dt`) stats for rhythm surprise.
    #[serde(default)]
    pub dt_samples: u64,
    #[serde(default)]
    pub mean_dt_s: f64,
    #[serde(default)]
    pub m2_dt_s: f64,
    /// v2: Exponential moving average of recent computed surprises.
    #[serde(default = "default_ema_surprise")]
    pub ema_surprise: f64,
    /// v2: Consecutive count of high-surprise (>= 0.65) observations.
    #[serde(default)]
    pub high_surprise_streak: u32,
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
            by_source: BTreeMap::new(),
            recency_transitions: BTreeMap::new(),
            last_source: None,
            last_ts: None,
            dt_samples: 0,
            mean_dt_s: 0.0,
            m2_dt_s: 0.0,
            ema_surprise: 0.50,
            high_surprise_streak: 0,
        }
    }
}

impl ExpectModel {
    pub fn model_path(dir: &Path) -> std::path::PathBuf {
        dir.join("expect_model.json")
    }

    /// Loads v2 or seamlessly auto-migrates v1 `expect_model.json` without losing history.
    pub fn load_or_default(dir: &Path) -> Self {
        let path = Self::model_path(dir);
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(mut m) = serde_json::from_str::<ExpectModel>(&text) {
                if m.schema_version == 1 || m.schema_version == MODEL_SCHEMA_VERSION {
                    m.schema_version = MODEL_SCHEMA_VERSION;
                    if !m.ema_surprise.is_finite() {
                        m.ema_surprise = 0.50;
                    }
                    if !m.mean_dt_s.is_finite() || m.mean_dt_s < 0.0 {
                        m.mean_dt_s = 0.0;
                    }
                    if !m.m2_dt_s.is_finite() || m.m2_dt_s < 0.0 {
                        m.m2_dt_s = 0.0;
                    }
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

    /// Rebuild a clean v2 expectation model deterministically from `ledger.jsonl`.
    /// Streams line-by-line via `BufReader` to keep heap usage bounded on large ledgers.
    /// Imagined dream moments (`imagined == Some(true)`) are excluded so dreams
    /// never corrupt real musical/conversational expectations.
    pub fn rebuild_from_ledger(dir: &Path) -> io::Result<Self> {
        let mut model = Self::default();
        let ledger_path = dir.join("ledger.jsonl");
        let file = match File::open(ledger_path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(model),
            Err(e) => return Err(e),
        };
        let mut reader = BufReader::new(file);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(m) = serde_json::from_str::<Moment>(trimmed) {
                if m.imagined == Some(true) {
                    continue;
                }
                model.observe_moment(&m.source, &m.stimulus, m.ts);
            }
        }
        Ok(model)
    }

    /// Predict probability of `next` given the current streaming context
    /// `(last_source, prev2, prev1)` using v2 adaptive-confidence interpolation.
    pub fn probability(&self, next: &str) -> f64 {
        let prev1 = self.prev1.as_deref().unwrap_or(START_TOKEN);
        self.probability_given_v2(
            self.last_source.as_deref(),
            self.prev2.as_deref(),
            prev1,
            next,
        )
    }

    /// Backwards-compatible v1 signature delegating to v2 adaptive interpolation.
    pub fn probability_given(&self, prev2: Option<&str>, prev1: &str, next: &str) -> f64 {
        self.probability_given_v2(None, prev2, prev1, next)
    }

    /// Adaptive confidence-weighted interpolation across:
    /// 2nd-order bigram -> source-conditioned 1st-order -> recency-weighted 1st-order
    /// -> global 1st-order -> Laplace-smoothed unigram.
    pub fn probability_given_v2(
        &self,
        source: Option<&str>,
        prev2: Option<&str>,
        prev1: &str,
        next: &str,
    ) -> f64 {
        let vocab = (self.unigrams.len().max(1) + 1) as f64;

        // Unigram probability with Laplace smoothing.
        let uni_count = self.unigrams.get(next).copied().unwrap_or(0) as f64;
        let p_uni =
            (uni_count + LAPLACE_ALPHA) / (self.total_events as f64 + LAPLACE_ALPHA * vocab);

        let mut weighted_sum = 0.12 * p_uni;
        let mut weight_total = 0.12;

        // Global first-order transition P(next | prev1).
        if let Some(row) = self.transitions.get(prev1) {
            let row_total: u64 = row.values().sum();
            if row_total > 0 {
                let c = row.get(next).copied().unwrap_or(0) as f64;
                let p_1 = (c + LAPLACE_ALPHA) / (row_total as f64 + LAPLACE_ALPHA * vocab);
                let conf = (row_total as f64) / (row_total as f64 + 2.0);
                let w = 0.30 * conf;
                weighted_sum += w * p_1;
                weight_total += w;
            }
        }

        // Recency-weighted first-order transition (adapts quickly to fresh sessions).
        if let Some(row) = self.recency_transitions.get(prev1) {
            let row_total: f64 = row.values().copied().sum();
            if row_total > 0.25 {
                let c = row.get(next).copied().unwrap_or(0.0);
                let p_rec = (c + LAPLACE_ALPHA * 0.5) / (row_total + LAPLACE_ALPHA * 0.5 * vocab);
                let conf = row_total / (row_total + 1.5);
                let w = 0.24 * conf;
                weighted_sum += w * p_rec;
                weight_total += w;
            }
        }

        // Source-conditioned first-order transition P(next | source, prev1).
        if let Some(src) = source.filter(|s| !s.trim().is_empty()) {
            if let Some(src_map) = self.by_source.get(src) {
                if let Some(row) = src_map.get(prev1) {
                    let row_total: u64 = row.values().sum();
                    if row_total > 0 {
                        let c = row.get(next).copied().unwrap_or(0) as f64;
                        let p_src =
                            (c + LAPLACE_ALPHA) / (row_total as f64 + LAPLACE_ALPHA * vocab);
                        let conf = (row_total as f64) / (row_total as f64 + 2.0);
                        let w = 0.36 * conf;
                        weighted_sum += w * p_src;
                        weight_total += w;
                    }
                }
            }
        }

        // Second-order bigram transition P(next | prev2, prev1).
        if let Some(p2) = prev2 {
            let key = format!("{p2}|{prev1}");
            if let Some(row) = self.bigrams.get(&key) {
                let row_total: u64 = row.values().sum();
                if row_total > 0 {
                    let c = row.get(next).copied().unwrap_or(0) as f64;
                    let p_2 = (c + LAPLACE_ALPHA) / (row_total as f64 + LAPLACE_ALPHA * vocab);
                    let conf = (row_total as f64) / (row_total as f64 + 3.0);
                    let w = 0.45 * conf;
                    weighted_sum += w * p_2;
                    weight_total += w;
                }
            }
        }

        let p = if weight_total > 0.0 {
            weighted_sum / weight_total
        } else {
            p_uni
        };
        p.clamp(1e-6, 1.0)
    }

    /// Standard deviation of observed inter-event intervals in seconds.
    pub fn dt_std_s(&self) -> f64 {
        if self.dt_samples < 2 {
            return 0.0;
        }
        let var = (self.m2_dt_s / ((self.dt_samples - 1) as f64)).max(0.0);
        var.sqrt()
    }

    /// Gentle bounded timing surprise (0.0..=0.25) when an event arrives sharply
    /// earlier or later than the learned inter-event cadence.
    pub fn timing_surprise(&self, ts: f64) -> f64 {
        if self.dt_samples < 4 || !ts.is_finite() || ts <= 0.0 {
            return 0.0;
        }
        let Some(prev_ts) = self.last_ts.filter(|t| t.is_finite() && *t > 0.0) else {
            return 0.0;
        };
        let dt = ts - prev_ts;
        if !(0.01..=3600.0).contains(&dt) {
            return 0.0;
        }
        let std = self.dt_std_s().max(self.mean_dt_s * 0.25).max(1.0);
        let z = ((dt - self.mean_dt_s).abs() / std).max(0.0);
        if z <= 1.25 {
            0.0
        } else {
            ((z - 1.25) * 0.08).clamp(0.0, 0.25)
        }
    }

    /// Information-theoretic surprise normalized into `0.0..=1.0`.
    /// When the model has no history yet (`total_events == 0`), returns `0.50`.
    pub fn surprise_for(&self, next: &str) -> f64 {
        if self.total_events == 0 {
            return 0.50;
        }
        let p = self.probability(next);
        ((-p.ln()) / LN_NORM).clamp(0.0, 1.0)
    }

    /// Full v2 surprise using source-conditioned transitions + gentle timing rhythm.
    pub fn surprise_for_moment(&self, source: &str, next: &str, ts: f64) -> f64 {
        if self.total_events == 0 {
            return 0.50;
        }
        let prev1 = self.prev1.as_deref().unwrap_or(START_TOKEN);
        let src_opt = if source.trim().is_empty() {
            self.last_source.as_deref()
        } else {
            Some(source)
        };
        let p = self.probability_given_v2(src_opt, self.prev2.as_deref(), prev1, next);
        let trans_s = ((-p.ln()) / LN_NORM).clamp(0.0, 1.0);
        let time_s = self.timing_surprise(ts);
        if time_s > 0.0 {
            (trans_s * 0.88 + time_s).clamp(0.0, 1.0)
        } else {
            trans_s
        }
    }

    pub fn surprise_given(&self, prev1: &str, next: &str) -> f64 {
        if self.total_events == 0 {
            return 0.50;
        }
        let p = self.probability_given(None, prev1, next);
        ((-p.ln()) / LN_NORM).clamp(0.0, 1.0)
    }

    pub fn surprise_given_source(&self, source: Option<&str>, prev1: &str, next: &str) -> f64 {
        if self.total_events == 0 {
            return 0.50;
        }
        let p = self.probability_given_v2(source, None, prev1, next);
        ((-p.ln()) / LN_NORM).clamp(0.0, 1.0)
    }

    /// Estimated perplexity derived from `ema_surprise` (`exp(ema_surprise * LN_NORM)`).
    pub fn perplexity_estimate(&self) -> f64 {
        if self.total_events == 0 {
            return 1.0;
        }
        (self.ema_surprise.clamp(0.0, 1.0) * LN_NORM).exp()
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

    /// Backwards-compatible observation without source/timestamp.
    pub fn observe(&mut self, stimulus: &str) {
        self.observe_moment("", stimulus, 0.0);
    }

    /// Record a real observed stimulus with source & timestamp, updating v2
    /// source buckets, recency decay weights, Welford timing rhythm, and calibration EMA.
    pub fn observe_moment(&mut self, source: &str, stimulus: &str, ts: f64) {
        if stimulus.trim().is_empty() {
            return;
        }

        // Update calibration telemetry BEFORE mutating tables so we measure true
        // out-of-sample predictive surprise.
        if self.total_events > 0 {
            let s = self.surprise_for_moment(source, stimulus, ts);
            self.ema_surprise = (1.0 - EMA_ALPHA) * self.ema_surprise + EMA_ALPHA * s;
            if s >= 0.65 {
                self.high_surprise_streak = self.high_surprise_streak.saturating_add(1);
            } else {
                self.high_surprise_streak = 0;
            }
        }

        // Update Welford online inter-event interval stats for sensible gaps.
        if ts.is_finite() && ts > 0.0 {
            if let Some(prev_ts) = self.last_ts.filter(|t| t.is_finite() && *t > 0.0) {
                let dt = ts - prev_ts;
                if (0.01..=3600.0).contains(&dt) {
                    self.dt_samples = self.dt_samples.saturating_add(1);
                    let delta = dt - self.mean_dt_s;
                    self.mean_dt_s += delta / (self.dt_samples as f64);
                    let delta2 = dt - self.mean_dt_s;
                    self.m2_dt_s += delta * delta2;
                }
            }
            self.last_ts = Some(ts);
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

        if !source.trim().is_empty() {
            *self
                .by_source
                .entry(source.to_string())
                .or_default()
                .entry(prev1.clone())
                .or_default()
                .entry(stimulus.to_string())
                .or_insert(0) += 1;
            self.last_source = Some(source.to_string());
        }

        // Exponentially decay the active `prev1` recency row and bump observed `stimulus`.
        let rec_row = self.recency_transitions.entry(prev1).or_default();
        for w in rec_row.values_mut() {
            *w *= RECENCY_DECAY;
        }
        rec_row.retain(|_, w| *w >= RECENCY_PRUNE_EPS);
        *rec_row.entry(stimulus.to_string()).or_insert(0.0) += 1.0;

        self.total_events += 1;
        self.prev2 = self.prev1.take();
        self.prev1 = Some(stimulus.to_string());
    }

    /// Top `limit` most likely next stimuli from `prev1` with probabilities.
    pub fn top_next(&self, prev1: &str, limit: usize) -> Vec<(String, f64, u64)> {
        self.top_next_for_source(self.last_source.as_deref(), prev1, limit)
    }

    pub fn top_next_for_source(
        &self,
        source: Option<&str>,
        prev1: &str,
        limit: usize,
    ) -> Vec<(String, f64, u64)> {
        let Some(row) = self.transitions.get(prev1) else {
            return Vec::new();
        };
        let mut items: Vec<(String, f64, u64)> = row
            .iter()
            .map(|(k, &c)| {
                (
                    k.clone(),
                    self.probability_given_v2(source, None, prev1, k),
                    c,
                )
            })
            .collect();
        items.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
        items.truncate(limit);
        items
    }

    /// Helper returning unigram summary counts as a standard HashMap.
    #[allow(dead_code)]
    pub fn counts_map(&self) -> HashMap<String, u64> {
        self.unigrams.iter().map(|(k, &v)| (k.clone(), v)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_transition_lowers_surprise_while_betrayal_spikes_it() {
        let mut model = ExpectModel::default();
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
    fn v2_source_conditioning_and_rhythm_and_v1_migration_work() {
        let mut model = ExpectModel::default();
        let mut t = 100.0;
        // Teach ears: anchor -> drop_hit every 10s
        for _ in 0..8 {
            model.observe_moment("ears", "anchor", t);
            t += 10.0;
            model.observe_moment("ears", "drop_hit", t);
            t += 10.0;
        }
        // Teach zack: anchor -> warm_reply every 10s
        for _ in 0..8 {
            model.observe_moment("zack", "anchor", t);
            t += 10.0;
            model.observe_moment("zack", "warm_reply", t);
            t += 10.0;
        }
        model.observe_moment("zack", "anchor", t);

        let s_zack_expected = model.surprise_for_moment("zack", "warm_reply", t + 10.0);
        let s_zack_wrong_source = model.surprise_for_moment("zack", "drop_hit", t + 10.0);
        assert!(
            s_zack_expected < s_zack_wrong_source,
            "source-conditioned zack expectation must prefer warm_reply ({s_zack_expected} vs {s_zack_wrong_source})"
        );

        // Rhythm shock (300s late vs 10s rhythm) adds gentle bounded timing surprise
        let s_on_time = model.surprise_for_moment("zack", "warm_reply", t + 10.0);
        let s_late = model.surprise_for_moment("zack", "warm_reply", t + 300.0);
        assert!(
            s_late > s_on_time,
            "late arrival must raise timing surprise ({s_late} vs {s_on_time})"
        );

        // Seamless v1 migration check
        let dir = std::env::temp_dir().join(format!("erza_v2_mig_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let v1_json = r#"{"schema_version":1,"total_events":2,"unigrams":{"a":1,"b":1},"transitions":{"<START>":{"a":1},"a":{"b":1}},"bigrams":{},"prev2":"a","prev1":"b"}"#;
        fs::write(ExpectModel::model_path(&dir), v1_json).unwrap();
        let migrated = ExpectModel::load_or_default(&dir);
        assert_eq!(migrated.schema_version, MODEL_SCHEMA_VERSION);
        assert_eq!(migrated.total_events, 2);
        let _ = fs::remove_dir_all(&dir);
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
        assert!(model.by_source.contains_key("ears"));
        model.save(&dir).unwrap();
        let reloaded = ExpectModel::load_or_default(&dir);
        assert_eq!(reloaded.total_events, 2);
        assert_eq!(reloaded.schema_version, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rebuild_from_ledger_streams_skipping_empty_malformed_and_missing_files() {
        let dir =
            std::env::temp_dir().join(format!("erza_v2_expect_stream_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Missing ledger.jsonl yields an empty default model cleanly.
        let empty = ExpectModel::rebuild_from_ledger(&dir).unwrap();
        assert_eq!(empty.total_events, 0);

        let lines = concat!(
            "\n",
            "   \n",
            "{not valid json}\n",
            r#"{"ts":10.0,"source":"zack","stimulus":"warm_greeting","why":"hi","uncertainty":0.1,"surprise":0.4,"pushes":{}}"#,
            "\n",
            r#"{"ts":20.0,"source":"self","stimulus":"dream_skip","why":"dream","uncertainty":0.5,"surprise":0.5,"pushes":{},"imagined":true}"#,
            "\n",
            r#"{"ts":30.0,"source":"zack","stimulus":"shared_laugh","why":"laugh","uncertainty":0.1,"surprise":0.3,"pushes":{}}"#,
            "\n"
        );
        fs::write(dir.join("ledger.jsonl"), lines).unwrap();

        let model = ExpectModel::rebuild_from_ledger(&dir).unwrap();
        assert_eq!(model.total_events, 2);
        assert_eq!(model.prev2.as_deref(), Some("warm_greeting"));
        assert_eq!(model.prev1.as_deref(), Some("shared_laugh"));
        assert!(!model.unigrams.contains_key("dream_skip"));

        let _ = fs::remove_dir_all(&dir);
    }
}
