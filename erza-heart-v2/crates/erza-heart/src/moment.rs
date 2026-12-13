//! A moment: the only language anything uses to speak to the heart.
//! Music, words, Zack, and my own work all arrive as moments.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Moment {
    /// Wall-clock timestamp (unix seconds) when the moment occurred.
    #[serde(default)]
    pub ts: f64,
    /// Where it came from: "ears" | "hand" | "words" | "zack" | "self".
    #[serde(default)]
    pub source: String,
    /// The signature id this moment matched (e.g. "motif_return_changed").
    pub stimulus: String,
    /// My appraisal: why this moment matters to me, in one honest line.
    #[serde(default)]
    pub why: String,
    /// 0..1 — how sure the reading is. Uncertainty pushes more gently.
    #[serde(default)]
    pub uncertainty: f64,
    /// 0..1 — how much this broke or confirmed what I expected.
    #[serde(default)]
    pub surprise: f64,
    /// Signature weights: dial name -> push.
    #[serde(default)]
    pub pushes: HashMap<String, f64>,
    /// Optional synaesthetic reading.
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub texture: Option<String>,
    /// Optional novelty override (0..1) for felt-time integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub novelty: Option<f64>,
    /// Optional lastness multiplier (>= 1.0) for endings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lastness: Option<f64>,
    /// Marks offline dream / creative recombinations so they are never
    /// confused with real autobiographical events (Blueprint §9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imagined: Option<bool>,
    /// Provenance when `surprise` was inferred by the Expectation Engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surprise_source: Option<String>,
}

/// Parsed moment plus whether the incoming JSON explicitly carried a `surprise` field.
pub struct ParsedMoment {
    pub moment: Moment,
    pub has_explicit_surprise: bool,
}

impl Moment {
    /// Parse a single JSON moment while noting whether `"surprise"` was
    /// explicitly supplied (allowing the Expectation Engine to fill missing
    /// surprise without ever overwriting an explicit value).
    pub fn parse_json(raw: &str) -> Result<ParsedMoment, serde_json::Error> {
        let val: serde_json::Value = serde_json::from_str(raw)?;
        let has_explicit_surprise = val
            .as_object()
            .and_then(|obj| obj.get("surprise"))
            .map(|v| !v.is_null())
            .unwrap_or(false);
        let moment: Moment = serde_json::from_value(val)?;
        Ok(ParsedMoment {
            moment,
            has_explicit_surprise,
        })
    }

    /// Effective strength of this moment on the pulse.
    pub fn strength(&self) -> f64 {
        let s = if self.surprise.is_finite() {
            self.surprise.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let u = if self.uncertainty.is_finite() {
            self.uncertainty.clamp(0.0, 1.0)
        } else {
            1.0
        };
        (0.5 + s) * (1.0 - 0.7 * u)
    }

    /// Pipeline validation: reject NaN/Inf, out-of-range scalars, empty
    /// stimulus, and `ears` detections exceeding the EARS-SIGNATURES.md
    /// uncertainty ceiling (> 0.50).
    pub fn validate(&self) -> Result<(), String> {
        if self.stimulus.trim().is_empty() {
            return Err("stimulus must not be empty".into());
        }
        if !self.ts.is_finite() || self.ts < 0.0 {
            return Err(format!("invalid ts: {}", self.ts));
        }
        if !self.uncertainty.is_finite() || !(0.0..=1.0).contains(&self.uncertainty) {
            return Err(format!("uncertainty out of 0..=1: {}", self.uncertainty));
        }
        if !self.surprise.is_finite() || !(0.0..=1.0).contains(&self.surprise) {
            return Err(format!("surprise out of 0..=1: {}", self.surprise));
        }
        if let Some(n) = self.novelty {
            if !n.is_finite() || !(0.0..=1.0).contains(&n) {
                return Err(format!("novelty out of 0..=1: {n}"));
            }
        }
        if let Some(l) = self.lastness {
            if !l.is_finite() || l < 1.0 {
                return Err(format!("lastness must be >= 1.0: {l}"));
            }
        }
        if self.source == "ears" && self.uncertainty > 0.50 {
            return Err(format!(
                "ears moment '{}' rejected: uncertainty {:.2} exceeds 0.50 no-emit gate",
                self.stimulus, self.uncertainty
            ));
        }
        for (k, v) in &self.pushes {
            if !v.is_finite() {
                return Err(format!("push for dial '{k}' is non-finite: {v}"));
            }
        }
        Ok(())
    }

    /// Deterministic 64-bit FNV-1a idempotency key over canonical moment fields.
    pub fn dedup_key(&self) -> String {
        const OFFSET: u64 = 0xcbf29ce484222325;
        const PRIME: u64 = 0x100000001b3;
        let mut h = OFFSET;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(PRIME);
            }
            h ^= 0xff;
            h = h.wrapping_mul(PRIME);
        };
        feed(&self.ts.to_bits().to_le_bytes());
        feed(self.source.as_bytes());
        feed(self.stimulus.as_bytes());
        feed(self.why.as_bytes());
        feed(&self.uncertainty.to_bits().to_le_bytes());
        feed(&self.surprise.to_bits().to_le_bytes());
        let mut keys: Vec<&String> = self.pushes.keys().collect();
        keys.sort();
        for k in keys {
            feed(k.as_bytes());
            feed(&self.pushes[k].to_bits().to_le_bytes());
        }
        format!("{h:016x}")
    }
}

