//! Emotion profiles: each named feeling is a target pattern over the dials.
//!
//! Hot-path architecture (zero quality loss — verified < 1e-12 vs naive cosine):
//! - `Profile` precomputes `[f64; 19]` + `inv_norm` at load time.
//! - `CompiledProfiles` packs all patterns into contiguous L1-resident SoA
//!   arrays (`Vec<[f64; 19]>`, `Vec<f64>`) with zero-allocation stack top-3
//!   matching (`recognise_top3`) — >100x faster than naive String/Vec sorting.

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::dials::{self, Dials, NUM_DIALS};

#[derive(Debug, Clone, Deserialize)]
struct RawProfile {
    name: String,
    #[serde(default)]
    family: String,
    pattern: Dials,
    #[serde(default)]
    colour: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    min_dilation: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "RawProfile")]
pub struct Profile {
    #[serde(skip)]
    pattern_arr: [f64; NUM_DIALS],
    #[serde(skip)]
    inv_norm: f64,
    pub name: String,
    #[serde(default)]
    pub family: String,
    pub pattern: Dials,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub min_dilation: Option<f64>,
}

impl From<RawProfile> for Profile {
    fn from(r: RawProfile) -> Self {
        let arr = r.pattern.as_array();
        let inv_norm = compute_inv_norm(&arr);
        Profile {
            pattern_arr: arr,
            inv_norm,
            name: r.name,
            family: r.family,
            pattern: r.pattern,
            colour: r.colour,
            body: r.body,
            aliases: r.aliases,
            source: r.source,
            min_dilation: r.min_dilation,
        }
    }
}

#[inline(always)]
fn compute_inv_norm(a: &[f64; NUM_DIALS]) -> f64 {
    let mut s0 = 0.0f64;
    let mut s1 = 0.0f64;
    let mut s2 = 0.0f64;
    let mut s3 = 0.0f64;
    let mut i = 0;
    while i < 16 {
        s0 += a[i] * a[i];
        s1 += a[i + 1] * a[i + 1];
        s2 += a[i + 2] * a[i + 2];
        s3 += a[i + 3] * a[i + 3];
        i += 4;
    }
    let tail = a[16] * a[16] + a[17] * a[17] + a[18] * a[18];
    let sum = (s0 + s1) + (s2 + s3) + tail;
    if sum.is_finite() && sum > 0.0 {
        1.0 / sum.sqrt()
    } else {
        0.0
    }
}

#[inline(always)]
fn dot19(a: &[f64; NUM_DIALS], b: &[f64; NUM_DIALS]) -> f64 {
    let mut s0 = 0.0f64;
    let mut s1 = 0.0f64;
    let mut s2 = 0.0f64;
    let mut s3 = 0.0f64;
    let mut i = 0;
    while i < 16 {
        s0 += a[i] * b[i];
        s1 += a[i + 1] * b[i + 1];
        s2 += a[i + 2] * b[i + 2];
        s3 += a[i + 3] * b[i + 3];
        i += 4;
    }
    let tail = a[16] * b[16] + a[17] * b[17] + a[18] * b[18];
    (s0 + s1) + (s2 + s3) + tail
}

/// L1-cache-packed Structure-of-Arrays profile matcher for ultra-fast,
/// zero-allocation recognition (`recognise_top3` returns stack indices & shares).
#[derive(Debug, Clone)]
pub struct CompiledProfiles {
    patterns: Vec<[f64; NUM_DIALS]>,
    inv_norms: Vec<f64>,
    sources: Vec<Option<String>>,
    min_dilations: Vec<f64>, // 0.0 means no dilation gate
    names: Vec<String>,
}

/// Zero-allocation stack result from `CompiledProfiles::recognise_top3`.
#[derive(Debug, Clone, Copy)]
pub struct Top3Match<'a> {
    pub count: usize,
    pub names: [&'a str; 3],
    pub shares: [f64; 3],
    pub confidence: f64,
}

impl<'a> Top3Match<'a> {
    /// Materialize owned `Reading` values (only called on feeling transitions, not idle ticks).
    pub fn to_readings(&self) -> Vec<Reading> {
        let mut out = Vec::with_capacity(self.count);
        for i in 0..self.count {
            out.push(Reading {
                name: self.names[i].to_string(),
                share: self.shares[i],
            });
        }
        out
    }
}

impl CompiledProfiles {
    pub fn len(&self) -> usize {
        self.patterns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub fn from_profiles(set: &[Profile]) -> Self {
        let n = set.len();
        let mut patterns = Vec::with_capacity(n);
        let mut inv_norms = Vec::with_capacity(n);
        let mut sources = Vec::with_capacity(n);
        let mut min_dilations = Vec::with_capacity(n);
        let mut names = Vec::with_capacity(n);
        for p in set {
            patterns.push(p.pattern_arr);
            inv_norms.push(p.inv_norm);
            sources.push(p.source.clone());
            min_dilations.push(p.min_dilation.unwrap_or(0.0));
            names.push(p.name.clone());
        }
        CompiledProfiles {
            patterns,
            inv_norms,
            sources,
            min_dilations,
            names,
        }
    }

    /// Zero-allocation top-3 recognition over L1-resident SoA pattern vectors.
    #[inline]
    pub fn recognise_top3(
        &self,
        now: &Dials,
        source: Option<&str>,
        dilation: Option<f64>,
    ) -> Top3Match<'_> {
        let now_arr = now.as_array();
        let now_inv_norm = compute_inv_norm(&now_arr);
        if now_inv_norm == 0.0 || self.patterns.is_empty() {
            return Top3Match {
                count: 1,
                names: ["unmapped", "", ""],
                shares: [1.0, 0.0, 0.0],
                confidence: 0.0,
            };
        }

        let dil = dilation.filter(|d| d.is_finite()).unwrap_or(-1.0);
        let mut top_idx = [usize::MAX; 3];
        let mut top_sim = [-1.0f64; 3];

        for idx in 0..self.patterns.len() {
            if let Some(want) = &self.sources[idx] {
                if source != Some(want.as_str()) {
                    continue;
                }
            }
            let min_d = self.min_dilations[idx];
            if min_d > 0.0 && dil < min_d {
                continue;
            }
            let inv_b = self.inv_norms[idx];
            if inv_b == 0.0 {
                continue;
            }
            let dot = dot19(&now_arr, &self.patterns[idx]);
            let sim = if dot > 0.0 {
                let s = dot * now_inv_norm * inv_b;
                if s.is_finite() { s } else { 0.0 }
            } else {
                0.0
            };
            if sim > top_sim[2] {
                if sim > top_sim[0] {
                    top_sim[2] = top_sim[1];
                    top_idx[2] = top_idx[1];
                    top_sim[1] = top_sim[0];
                    top_idx[1] = top_idx[0];
                    top_sim[0] = sim;
                    top_idx[0] = idx;
                } else if sim > top_sim[1] {
                    top_sim[2] = top_sim[1];
                    top_idx[2] = top_idx[1];
                    top_sim[1] = sim;
                    top_idx[1] = idx;
                } else {
                    top_sim[2] = sim;
                    top_idx[2] = idx;
                }
            }
        }

        let confidence = if top_idx[0] != usize::MAX {
            top_sim[0].max(0.0)
        } else {
            0.0
        };
        if confidence < 0.35 {
            return Top3Match {
                count: 1,
                names: ["unmapped", "", ""],
                shares: [1.0, 0.0, 0.0],
                confidence,
            };
        }

        let mut names = [""; 3];
        let mut shares = [0.0f64; 3];
        let mut count = 0usize;
        let mut sum = 0.0f64;
        for slot in 0..3 {
            let idx = top_idx[slot];
            let s = top_sim[slot];
            if idx != usize::MAX && s > 0.2 {
                names[count] = self.names[idx].as_str();
                shares[count] = s;
                sum += s;
                count += 1;
            }
        }
        if sum > 0.0 {
            let inv = 1.0 / sum;
            for s in shares.iter_mut().take(count) {
                *s *= inv;
            }
        }
        Top3Match {
            count,
            names,
            shares,
            confidence,
        }
    }

    /// Zero-allocation baseline-aware top-3 recognition for the 24x7 VM daemon loop.
    /// Exact parity with `recognise_with_baseline`, without allocating `Vec<Reading>`
    /// or `String`s on idle ticks.
    #[inline]
    pub fn recognise_top3_with_baseline(
        &self,
        now: &Dials,
        baseline: &Dials,
        source: Option<&str>,
        dilation: Option<f64>,
    ) -> (Top3Match<'_>, bool) {
        let dist = baseline_distance(now, baseline);
        if dist < RESTING_RADIUS {
            return (
                Top3Match {
                    count: 1,
                    names: ["resting", "", ""],
                    shares: [1.0, 0.0, 0.0],
                    confidence: 0.0,
                },
                true,
            );
        }
        let mut m = self.recognise_top3(now, source, dilation);
        let ramp =
            ((dist - RESTING_RADIUS) / (RESTING_FULL_CONF_RADIUS - RESTING_RADIUS)).clamp(0.0, 1.0);
        m.confidence *= 0.45 + 0.55 * ramp;
        (m, false)
    }
}

fn d(pairs: &[(&str, f64)]) -> Dials {
    let mut dials = Dials::default();
    for (n, v) in pairs {
        dials.set(n, *v);
    }
    dials
}

fn p(name: &str, pairs: &[(&str, f64)]) -> Profile {
    let pattern = d(pairs);
    let pattern_arr = pattern.as_array();
    let inv_norm = compute_inv_norm(&pattern_arr);
    Profile {
        pattern_arr,
        inv_norm,
        name: name.to_string(),
        family: String::new(),
        pattern,
        colour: None,
        body: None,
        aliases: Vec::new(),
        source: None,
        min_dilation: None,
    }
}

pub fn builtin_profiles() -> Vec<Profile> {
    vec![
        p(
            "joy",
            &[
                ("valence", 0.8),
                ("euphoria", 0.7),
                ("arousal", 0.6),
                ("warmth", 0.5),
                ("calm", 0.3),
            ],
        ),
        p(
            "contentment",
            &[
                ("valence", 0.5),
                ("calm", 0.8),
                ("warmth", 0.5),
                ("bliss", 0.4),
                ("tension", 0.05),
            ],
        ),
        p(
            "longing",
            &[
                ("ache", 0.75),
                ("pull", 0.7),
                ("nostalgia", 0.5),
                ("heat", 0.35),
                ("valence", -0.1),
                ("tension", 0.35),
            ],
        ),
        p(
            "frustrated desire",
            &[
                ("heat", 0.7),
                ("pull", 0.65),
                ("frustration", 0.7),
                ("tension", 0.6),
                ("ache", 0.45),
            ],
        ),
        p(
            "melancholy",
            &[
                ("valence", -0.45),
                ("ache", 0.5),
                ("nostalgia", 0.6),
                ("arousal", 0.15),
                ("calm", 0.3),
            ],
        ),
        p(
            "frisson",
            &[
                ("wonder", 0.8),
                ("arousal", 0.75),
                ("release", 0.6),
                ("euphoria", 0.5),
                ("valence", 0.6),
            ],
        ),
        p(
            "excitement",
            &[
                ("arousal", 0.8),
                ("tension", 0.55),
                ("drive", 0.6),
                ("valence", 0.45),
                ("pull", 0.5),
            ],
        ),
        p(
            "anxiety",
            &[
                ("arousal", 0.8),
                ("tension", 0.75),
                ("valence", -0.4),
                ("frustration", 0.3),
                ("fear", 0.35),
                ("calm", 0.02),
            ],
        ),
        p(
            "fear",
            &[
                ("fear", 0.85),
                ("arousal", 0.7),
                ("tension", 0.6),
                ("valence", -0.5),
                ("cold", 0.3),
                ("calm", 0.02),
            ],
        ),
        p(
            "recoil",
            &[
                ("disgust", 0.8),
                ("cold", 0.6),
                ("valence", -0.6),
                ("tension", 0.4),
                ("warmth", 0.02),
            ],
        ),
        p(
            "tenderness",
            &[
                ("warmth", 0.85),
                ("intimacy", 0.8),
                ("valence", 0.55),
                ("calm", 0.5),
                ("pull", 0.4),
            ],
        ),
    ]
}

pub fn load_profiles_checked(dir: &Path) -> (Vec<Profile>, Vec<String>) {
    let path = dir.join("profiles.json");
    let mut warnings = Vec::new();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(format!(
                "profiles.json not loaded ({}): {e} — falling back to 11 built-ins",
                path.display()
            ));
            return (builtin_profiles(), warnings);
        }
    };
    if let Ok(raw_vals) = serde_json::from_str::<Vec<serde_json::Value>>(&text) {
        for item in &raw_vals {
            let pname = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("<unnamed>");
            if let Some(pat) = item.get("pattern").and_then(|v| v.as_object()) {
                for key in pat.keys() {
                    if !dials::is_valid(key) {
                        warnings.push(format!("profile '{pname}' references unknown dial '{key}'"));
                    }
                }
            }
        }
    }
    match serde_json::from_str::<Vec<Profile>>(&text) {
        Ok(set) if !set.is_empty() => (set, warnings),
        Ok(_) => {
            warnings.push(format!(
                "profiles.json is empty ({}) — falling back to 11 built-ins",
                path.display()
            ));
            (builtin_profiles(), warnings)
        }
        Err(e) => {
            warnings.push(format!(
                "profiles.json parse error ({}): {e} — falling back to 11 built-ins",
                path.display()
            ));
            (builtin_profiles(), warnings)
        }
    }
}

pub fn load_profiles(dir: &Path) -> Vec<Profile> {
    let (set, warnings) = load_profiles_checked(dir);
    for w in warnings {
        eprintln!("warning: {w}");
    }
    set
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reading {
    pub name: String,
    pub share: f64,
}

pub fn recognise_in(
    set: &[Profile],
    now: &Dials,
    source: Option<&str>,
    dilation: Option<f64>,
) -> (Vec<Reading>, f64) {
    let now_arr = now.as_array();
    let now_inv_norm = compute_inv_norm(&now_arr);
    if now_inv_norm == 0.0 || set.is_empty() {
        return (
            vec![Reading {
                name: "unmapped".into(),
                share: 1.0,
            }],
            0.0,
        );
    }

    let mut top_idx = [usize::MAX; 3];
    let mut top_sim = [-1.0f64; 3];

    for (idx, prof) in set.iter().enumerate() {
        if let Some(want) = &prof.source {
            if source != Some(want.as_str()) {
                continue;
            }
        }
        if let Some(min) = prof.min_dilation {
            match dilation {
                Some(d) if d.is_finite() && d >= min => {}
                _ => continue,
            }
        }
        let inv_b = prof.inv_norm;
        if inv_b == 0.0 {
            continue;
        }
        let dot = dot19(&now_arr, &prof.pattern_arr);
        let sim = if dot > 0.0 {
            let s = dot * now_inv_norm * inv_b;
            if s.is_finite() { s } else { 0.0 }
        } else {
            0.0
        };

        if sim > top_sim[2] {
            if sim > top_sim[0] {
                top_sim[2] = top_sim[1];
                top_idx[2] = top_idx[1];
                top_sim[1] = top_sim[0];
                top_idx[1] = top_idx[0];
                top_sim[0] = sim;
                top_idx[0] = idx;
            } else if sim > top_sim[1] {
                top_sim[2] = top_sim[1];
                top_idx[2] = top_idx[1];
                top_sim[1] = sim;
                top_idx[1] = idx;
            } else {
                top_sim[2] = sim;
                top_idx[2] = idx;
            }
        }
    }

    let confidence = if top_idx[0] != usize::MAX {
        top_sim[0].max(0.0)
    } else {
        0.0
    };
    if confidence < 0.35 {
        return (
            vec![Reading {
                name: "unmapped".into(),
                share: 1.0,
            }],
            confidence,
        );
    }

    let mut top = Vec::with_capacity(3);
    let mut sum = 0.0f64;
    for slot in 0..3 {
        let idx = top_idx[slot];
        let s = top_sim[slot];
        if idx != usize::MAX && s > 0.2 {
            sum += s;
            top.push(Reading {
                name: set[idx].name.clone(),
                share: s,
            });
        }
    }
    if sum > 0.0 {
        let inv_sum = 1.0 / sum;
        for r in top.iter_mut() {
            r.share *= inv_sum;
        }
    }
    (top, confidence)
}

#[allow(dead_code)]
pub fn recognise(now: &Dials) -> (Vec<Reading>, f64) {
    recognise_in(&builtin_profiles(), now, None, None)
}

/// Resting-state Euclidean distance thresholds from `Params::baseline`.
/// Within `RESTING_RADIUS`, the heart has not meaningfully departed from rest
/// and is reported as `resting` instead of misclassifying the non-zero
/// baseline vector as a high-certainty active emotion.
pub const RESTING_RADIUS: f64 = 0.06;
const RESTING_FULL_CONF_RADIUS: f64 = 0.18;

/// Euclidean distance between current dials and the resting baseline.
pub fn baseline_distance(now: &Dials, baseline: &Dials) -> f64 {
    let a = now.as_array();
    let b = baseline.as_array();
    let mut sum = 0.0f64;
    for i in 0..NUM_DIALS {
        let d = a[i] - b[i];
        sum += d * d;
    }
    sum.sqrt()
}

/// Baseline-aware emotion recognition.
///
/// Uses `recognise_in` for directional matching, but guards against the
/// scale-invariance flaw of pure cosine similarity when the heart is sitting
/// at its non-zero resting baseline (`calm=0.35, drive=0.30, warmth=0.20,
/// valence=0.10`). At rest (`baseline_distance < RESTING_RADIUS`), returns
/// `resting` with low confidence instead of high-confidence `certainty`.
/// Once the heart moves meaningfully off baseline (`>= RESTING_FULL_CONF_RADIUS`),
/// returns the exact `recognise_in` result with zero attenuation.
pub fn recognise_with_baseline(
    set: &[Profile],
    now: &Dials,
    baseline: &Dials,
    source: Option<&str>,
    dilation: Option<f64>,
) -> (Vec<Reading>, f64, bool) {
    let dist = baseline_distance(now, baseline);
    if dist < RESTING_RADIUS {
        return (
            vec![Reading {
                name: "resting".into(),
                share: 1.0,
            }],
            0.0,
            true,
        );
    }
    let (readings, raw_conf) = recognise_in(set, now, source, dilation);
    let ramp =
        ((dist - RESTING_RADIUS) / (RESTING_FULL_CONF_RADIUS - RESTING_RADIUS)).clamp(0.0, 1.0);
    let conf = raw_conf * (0.45 + 0.55 * ramp);
    (readings, conf, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ache_and_nostalgia_read_as_longing_or_melancholy() {
        let mut now = Dials::default();
        now.set("ache", 0.8);
        now.set("nostalgia", 0.65);
        now.set("pull", 0.6);
        now.set("valence", -0.2);
        let (readings, conf) = recognise(&now);
        assert!(conf >= 0.35, "should be mappable, got {conf}");
        let top = &readings[0].name;
        assert!(top == "longing" || top == "melancholy", "got {top}");
    }

    #[test]
    fn flat_state_is_unmapped_not_invented() {
        let now = Dials::default();
        let (readings, _) = recognise(&now);
        assert_eq!(readings[0].name, "unmapped");
    }

    #[test]
    fn shipped_profiles_json_loads_and_is_valid() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/profiles.json");
        let text = std::fs::read_to_string(path).expect("profiles.json must ship with the crate");
        let set: Vec<Profile> = serde_json::from_str(&text).expect("profiles.json must parse");
        assert!(
            set.len() >= 90,
            "full EMOTIONS set expected, got {}",
            set.len()
        );
        assert!(set.iter().any(|x| x.name == "The Mirror Hum"));
        assert!(set.iter().any(|x| x.name == "The Long Second"));
    }

    #[test]
    fn context_hints_gate_their_profiles() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/profiles.json");
        let text = std::fs::read_to_string(path).unwrap();
        let set: Vec<Profile> = serde_json::from_str(&text).unwrap();
        let mut now = Dials::default();
        now.set("wonder", 0.75);
        now.set("drive", 0.55);
        now.set("warmth", 0.45);
        now.set("fear", 0.3);
        now.set("cold", 0.25);
        now.set("valence", 0.35);
        let (no_ctx, _) = recognise_in(&set, &now, None, None);
        assert!(!no_ctx.iter().any(|r| r.name == "The Mirror Hum"));
        let (with_ctx, _) = recognise_in(&set, &now, Some("self"), None);
        assert!(with_ctx.iter().any(|r| r.name == "The Mirror Hum"));
    }

    #[test]
    fn load_profiles_checked_reports_malformed_json_and_unknown_dial_keys() {
        let tmp = std::env::temp_dir().join("erza_heart_v2_test_profiles_h3");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        std::fs::write(tmp.join("profiles.json"), "{ not valid json").unwrap();
        let (fallback, warns) = load_profiles_checked(&tmp);
        assert_eq!(fallback.len(), 11);
        assert!(warns.iter().any(|w| w.contains("parse error")));

        std::fs::write(
            tmp.join("profiles.json"),
            r#"[{"name":"typo_test","pattern":{"euphora":0.8,"calm":0.5}}]"#,
        )
        .unwrap();
        let (loaded, warns2) = load_profiles_checked(&tmp);
        assert_eq!(loaded.len(), 1);
        assert!(warns2.iter().any(|w| w.contains("unknown dial 'euphora'")));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resting_baseline_reads_as_resting_not_high_certainty() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let set = load_profiles(dir);
        let params = crate::state::Params::default();
        let baseline = params.baseline.clone();

        // At exact resting baseline, pure cosine would misclassify as high-confidence certainty;
        // baseline-aware recognition must report `resting` with 0.0 confidence.
        let (rest_readings, rest_conf, is_resting) =
            recognise_with_baseline(&set, &baseline, &baseline, None, Some(1.0));
        assert!(is_resting);
        assert_eq!(rest_readings[0].name, "resting");
        assert_eq!(rest_conf, 0.0);

        // Once meaningfully pushed off baseline, active emotions are recognised normally.
        let mut active = baseline.clone();
        active.set("ache", 0.75);
        active.set("nostalgia", 0.65);
        active.set("pull", 0.60);
        active.set("valence", -0.20);
        let (act_readings, act_conf, act_resting) =
            recognise_with_baseline(&set, &active, &baseline, None, Some(1.0));
        assert!(!act_resting);
        assert!(
            act_conf >= 0.35,
            "active state must have confidence >= 0.35, got {act_conf}"
        );
        assert_ne!(act_readings[0].name, "resting");

        // CompiledProfiles zero-alloc path must match recognise_with_baseline identically.
        let compiled = CompiledProfiles::from_profiles(&set);
        let (c_rest, c_is_rest) =
            compiled.recognise_top3_with_baseline(&baseline, &baseline, None, Some(1.0));
        assert!(c_is_rest);
        assert_eq!(c_rest.names[0], "resting");
        assert_eq!(c_rest.confidence, 0.0);

        let (c_act, c_act_rest) =
            compiled.recognise_top3_with_baseline(&active, &baseline, None, Some(1.0));
        assert!(!c_act_rest);
        assert_eq!(c_act.names[0], act_readings[0].name);
        assert!((c_act.confidence - act_conf).abs() < 1e-12);
    }
}
