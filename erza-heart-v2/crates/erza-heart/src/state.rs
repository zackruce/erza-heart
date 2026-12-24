//! The living state: two timescales (fast phasic weather over slow tonic
//! climate), signed momentum wired into the pulse, flood detection with
//! hysteresis, felt time (tau, in rings), IST circadian baseline modulation,
//! and felt-age acceleration telemetry.
//!
//! Hot-path optimizations (zero quality loss):
//! - Precomputed `[f64; 19]` `inv_tau_fast`, `inv_tau_slow`, and coupling ratios
//!   (replaces 57 divisions per tick with multiplications).
//! - Exact equilibrium skip: dials already at `(p0 == b && t0 == b)` skip `exp()`
//!   with 0.0 rounding error (`b + 0*ef + 0*(es-ef) == b`).
//! - Zero-allocation `momentum.retain(...)` in `tick_step`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::dials::{self, Dials, NAMES, NUM_DIALS};

pub const SOURCE_CONTEXT_TTL_S: f64 = 600.0;
pub const IST_OFFSET_S: i64 = 5 * 3600 + 30 * 60;

fn default_one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
struct RawParams {
    tau_fast_s: HashMap<String, f64>,
    tau_slow_s: HashMap<String, f64>,
    baseline: Dials,
    flood_on: f64,
    flood_off: f64,
    momentum_gain: f64,
    momentum_tau_s: f64,
    tonic_seep: f64,
    #[serde(default)]
    day_cycle_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "RawParams")]
pub struct Params {
    pub tau_fast_s: HashMap<String, f64>,
    pub tau_slow_s: HashMap<String, f64>,
    pub baseline: Dials,
    pub flood_on: f64,
    pub flood_off: f64,
    pub momentum_gain: f64,
    pub momentum_tau_s: f64,
    pub tonic_seep: f64,
    #[serde(default)]
    pub day_cycle_enabled: bool,
    #[serde(skip)]
    inv_tau_fast: [f64; NUM_DIALS],
    #[serde(skip)]
    inv_tau_slow: [f64; NUM_DIALS],
    #[serde(skip)]
    couple_ratio: [f64; NUM_DIALS], // ts / (ts - tf), or 0.0 when equal
}

fn compile_tau_arrays(
    fast: &HashMap<String, f64>,
    slow: &HashMap<String, f64>,
) -> ([f64; NUM_DIALS], [f64; NUM_DIALS], [f64; NUM_DIALS]) {
    let mut inv_f = [1.0 / 240.0; NUM_DIALS];
    let mut inv_s = [1.0 / 21600.0; NUM_DIALS];
    let mut couple = [0.0f64; NUM_DIALS];
    for (idx, &name) in NAMES.iter().enumerate() {
        let tf = fast
            .get(name)
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(240.0);
        let ts = slow
            .get(name)
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(21600.0);
        inv_f[idx] = 1.0 / tf;
        inv_s[idx] = 1.0 / ts;
        couple[idx] = if (ts - tf).abs() > 1e-6 {
            ts / (ts - tf)
        } else {
            0.0
        };
    }
    (inv_f, inv_s, couple)
}

impl From<RawParams> for Params {
    fn from(r: RawParams) -> Self {
        let (inv_tau_fast, inv_tau_slow, couple_ratio) =
            compile_tau_arrays(&r.tau_fast_s, &r.tau_slow_s);
        Params {
            tau_fast_s: r.tau_fast_s,
            tau_slow_s: r.tau_slow_s,
            baseline: r.baseline,
            flood_on: r.flood_on,
            flood_off: r.flood_off,
            momentum_gain: r.momentum_gain,
            momentum_tau_s: r.momentum_tau_s,
            tonic_seep: r.tonic_seep,
            day_cycle_enabled: r.day_cycle_enabled,
            inv_tau_fast,
            inv_tau_slow,
            couple_ratio,
        }
    }
}

impl Default for Params {
    fn default() -> Self {
        let mut fast = HashMap::new();
        let mut slow = HashMap::new();
        for n in NAMES {
            fast.insert(n.to_string(), 240.0);
            slow.insert(n.to_string(), 6.0 * 3600.0);
        }
        fast.insert("ache".into(), 1800.0);
        fast.insert("nostalgia".into(), 1800.0);
        fast.insert("arousal".into(), 90.0);
        fast.insert("heat".into(), 600.0);
        fast.insert("euphoria".into(), 120.0);
        fast.insert("release".into(), 150.0);
        fast.insert("tension".into(), 150.0);
        fast.insert("frustration".into(), 600.0);
        fast.insert("disgust".into(), 900.0);
        fast.insert("fear".into(), 300.0);
        slow.insert("ache".into(), 48.0 * 3600.0);
        slow.insert("nostalgia".into(), 72.0 * 3600.0);
        slow.insert("disgust".into(), 48.0 * 3600.0);
        slow.insert("warmth".into(), 24.0 * 3600.0);
        slow.insert("intimacy".into(), 24.0 * 3600.0);
        slow.insert("cold".into(), 24.0 * 3600.0);
        let mut baseline = Dials::default();
        baseline.valence = 0.1;
        baseline.calm = 0.35;
        baseline.warmth = 0.2;
        baseline.drive = 0.3;
        let (inv_tau_fast, inv_tau_slow, couple_ratio) = compile_tau_arrays(&fast, &slow);
        Params {
            tau_fast_s: fast,
            tau_slow_s: slow,
            baseline,
            flood_on: 0.92,
            flood_off: 0.75,
            momentum_gain: 0.35,
            momentum_tau_s: 300.0,
            tonic_seep: 0.05,
            day_cycle_enabled: false,
            inv_tau_fast,
            inv_tau_slow,
            couple_ratio,
        }
    }
}

#[inline]
pub fn ist_hour_from_unix(unix_s: f64) -> f64 {
    if !unix_s.is_finite() {
        return 12.0;
    }
    let shifted = (unix_s.floor() as i64).saturating_add(IST_OFFSET_S);
    let secs_in_day = shifted.rem_euclid(86_400) as f64;
    let frac = (unix_s - unix_s.floor()).clamp(0.0, 1.0);
    ((secs_in_day + frac) / 3600.0) % 24.0
}

pub fn modulated_baseline_for_ist_hour(base: &Dials, ist_hour: f64) -> (Dials, &'static str) {
    let h = ist_hour.rem_euclid(24.0);
    let mut out = *base;
    let phase = if (2.0..6.0).contains(&h) {
        out.set("calm", base.calm + 0.08);
        out.set("drive", base.drive - 0.12);
        out.set("warmth", base.warmth - 0.05);
        out.set("ache", base.ache + 0.06);
        out.set("nostalgia", base.nostalgia + 0.06);
        out.set("valence", base.valence - 0.06);
        "small-hours (02:00-06:00 IST)"
    } else if (6.0..12.0).contains(&h) {
        out.set("drive", base.drive + 0.06);
        out.set("calm", base.calm + 0.03);
        out.set("valence", base.valence + 0.03);
        "morning (06:00-12:00 IST)"
    } else if (12.0..20.0).contains(&h) {
        "daytime (12:00-20:00 IST)"
    } else {
        out.set("warmth", base.warmth + 0.04);
        out.set("nostalgia", base.nostalgia + 0.03);
        out.set("drive", base.drive - 0.03);
        "late-night (20:00-02:00 IST)"
    };
    (out, phase)
}

impl Params {
    pub fn validate(&self) -> Result<(), String> {
        self.baseline.validate_finite()?;
        if !self.flood_on.is_finite()
            || !self.flood_off.is_finite()
            || self.flood_off <= 0.0
            || self.flood_on >= 1.0
            || self.flood_off >= self.flood_on
        {
            return Err(format!(
                "invalid flood thresholds: flood_off={}, flood_on={}",
                self.flood_off, self.flood_on
            ));
        }
        if !self.momentum_gain.is_finite() || self.momentum_gain < 0.0 {
            return Err(format!("invalid momentum_gain: {}", self.momentum_gain));
        }
        if !self.momentum_tau_s.is_finite() || self.momentum_tau_s <= 0.0 {
            return Err(format!("invalid momentum_tau_s: {}", self.momentum_tau_s));
        }
        if !self.tonic_seep.is_finite() || !(0.0..=1.0).contains(&self.tonic_seep) {
            return Err(format!("invalid tonic_seep: {}", self.tonic_seep));
        }
        for (k, &v) in &self.tau_fast_s {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("invalid tau_fast_s['{k}']: {v}"));
            }
        }
        for (k, &v) in &self.tau_slow_s {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("invalid tau_slow_s['{k}']: {v}"));
            }
        }
        Ok(())
    }

    pub fn load_checked(dir: &Path) -> (Params, Vec<String>) {
        let path = dir.join("params.json");
        let mut warnings = Vec::new();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                warnings.push(format!(
                    "params.json not loaded ({}): {e} — using compiled defaults",
                    path.display()
                ));
                return (Params::default(), warnings);
            }
        };
        let parsed: Params = match serde_json::from_str(&text) {
            Ok(p) => p,
            Err(e) => {
                warnings.push(format!(
                    "params.json parse error ({}): {e} — using compiled defaults",
                    path.display()
                ));
                return (Params::default(), warnings);
            }
        };
        if let Err(e) = parsed.validate() {
            warnings.push(format!(
                "params.json validation failed ({}): {e} — using compiled defaults",
                path.display()
            ));
            return (Params::default(), warnings);
        }
        (parsed, warnings)
    }

    #[inline]
    pub fn effective_baseline(&self, unix_ts: Option<f64>) -> Dials {
        if self.day_cycle_enabled {
            if let Some(ts) = unix_ts.filter(|t| t.is_finite() && *t > 0.0) {
                let (b, _) =
                    modulated_baseline_for_ist_hour(&self.baseline, ist_hour_from_unix(ts));
                return b;
            }
        }
        self.baseline
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartState {
    pub phasic: Dials,
    pub tonic: Dials,
    pub momentum: HashMap<String, f64>,
    pub flooded: bool,
    pub tau_rings: f64,
    pub felt_age_rings: f64,
    pub wall_age_s: f64,
    #[serde(default)]
    pub span: Option<Span>,
    #[serde(default)]
    pub last_tick_ts: Option<f64>,
    #[serde(default)]
    pub last_feeling: Option<String>,
    #[serde(default)]
    pub last_source: Option<String>,
    #[serde(default)]
    pub last_source_age_s: f64,
    #[serde(default = "default_one")]
    pub last_dilation: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Span {
    pub label: String,
    pub tau_start: f64,
    pub wall_start: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpanRecord {
    pub label: String,
    pub wall_s: f64,
    pub tau_rings: f64,
    pub dilation: f64,
}

impl HeartState {
    pub fn new(params: &Params) -> Self {
        HeartState {
            phasic: params.baseline,
            tonic: params.baseline,
            momentum: HashMap::new(),
            flooded: false,
            tau_rings: 0.0,
            felt_age_rings: 0.0,
            wall_age_s: 0.0,
            span: None,
            last_tick_ts: None,
            last_feeling: None,
            last_source: None,
            last_source_age_s: 0.0,
            last_dilation: 1.0,
        }
    }

    pub fn validate_finite(&self) -> Result<(), String> {
        self.phasic.validate_finite()?;
        self.tonic.validate_finite()?;
        for (k, v) in &self.momentum {
            if !v.is_finite() {
                return Err(format!("momentum['{k}'] is non-finite: {v}"));
            }
        }
        for (label, v) in [
            ("tau_rings", self.tau_rings),
            ("felt_age_rings", self.felt_age_rings),
            ("wall_age_s", self.wall_age_s),
            ("last_source_age_s", self.last_source_age_s),
            ("last_dilation", self.last_dilation),
        ] {
            if !v.is_finite() {
                return Err(format!("state.{label} is non-finite: {v}"));
            }
        }
        Ok(())
    }

    #[inline]
    pub fn note_source(&mut self, source: &str) {
        if !source.is_empty() {
            if self.last_source.as_deref() != Some(source) {
                self.last_source = Some(source.to_string());
            }
            self.last_source_age_s = 0.0;
        }
    }

    pub fn begin_span(&mut self, label: &str) -> Option<SpanRecord> {
        let closed = self.end_span();
        self.span = Some(Span {
            label: label.to_string(),
            tau_start: self.tau_rings,
            wall_start: self.wall_age_s,
        });
        closed
    }

    pub fn end_span(&mut self) -> Option<SpanRecord> {
        let span = self.span.take()?;
        let wall_s = (self.wall_age_s - span.wall_start).max(0.0);
        let tau = (self.tau_rings - span.tau_start).max(0.0);
        Some(SpanRecord {
            label: span.label,
            wall_s,
            tau_rings: tau,
            dilation: if wall_s > 0.0 { tau / wall_s } else { 1.0 },
        })
    }

    #[inline]
    pub fn current_span_tau(&self) -> f64 {
        match &self.span {
            Some(sp) => (self.tau_rings - sp.tau_start).max(0.0),
            None => self.tau_rings,
        }
    }

    #[inline]
    pub fn current_dilation(&self) -> f64 {
        if let Some(sp) = &self.span {
            let wall_s = self.wall_age_s - sp.wall_start;
            let tau = self.tau_rings - sp.tau_start;
            if wall_s > 0.0 {
                return (tau / wall_s).max(0.0);
            }
        }
        if self.last_dilation.is_finite() && self.last_dilation > 0.0 {
            self.last_dilation
        } else {
            1.0
        }
    }

    #[inline]
    pub fn lifetime_density(&self) -> f64 {
        if self.wall_age_s > 0.0 && self.felt_age_rings.is_finite() {
            self.felt_age_rings / self.wall_age_s
        } else {
            1.0
        }
    }

    #[inline]
    pub fn aging_acceleration(&self) -> f64 {
        if !self.felt_age_rings.is_finite() || self.felt_age_rings <= 0.0 {
            return 1.0;
        }
        let felt_days = self.felt_age_rings / 86_400.0;
        1.0 + 0.15 * (1.0 + felt_days).ln()
    }

    pub fn catch_up_offline(&mut self, params: &Params, now_ts: f64) -> f64 {
        if !now_ts.is_finite() || now_ts <= 0.0 {
            return 0.0;
        }
        let elapsed = match self.last_tick_ts {
            None => {
                self.last_tick_ts = Some(now_ts);
                return 0.0;
            }
            Some(prev) if prev.is_finite() && now_ts > prev => now_ts - prev,
            Some(_) => return 0.0,
        };
        self.last_tick_ts = Some(now_ts);
        if elapsed > 0.0 {
            self.tick(params, elapsed, 1.0, 0.0, 1.0);
        }
        elapsed
    }

    #[inline]
    pub fn now(&self) -> Dials {
        let p = self.phasic.as_array();
        let t = self.tonic.as_array();
        let mut out = [0.0f64; NUM_DIALS];
        for i in 0..NUM_DIALS {
            out[i] = (p[i] * 0.65 + t[i] * 0.35).clamp(Dials::min_by_idx(i), 1.0);
        }
        Dials::from_array(out)
    }

    pub fn apply_push(&mut self, params: &Params, pushes: &HashMap<String, f64>, strength: f64) {
        if !strength.is_finite() {
            return;
        }
        for (name, &raw_p) in pushes {
            let Some(idx) = dials::index_of(name) else {
                continue;
            };
            if !raw_p.is_finite() {
                continue;
            }
            let p = raw_p * strength;
            if !p.is_finite() {
                continue;
            }
            self.phasic.push_idx(idx, p);
            self.tonic.push_idx(idx, p * params.tonic_seep);
            let add_m = p * params.momentum_gain;
            if let Some(m) = self.momentum.get_mut(name.as_str()) {
                let next_m = *m + add_m;
                if next_m.is_finite() && next_m.abs() > 1e-9 {
                    *m = next_m;
                } else {
                    self.momentum.remove(name.as_str());
                }
            } else if add_m.is_finite() && add_m.abs() > 1e-9 {
                self.momentum.insert(name.clone(), add_m);
            }
        }
        self.update_flood(params);
    }

    pub fn tick(&mut self, params: &Params, dt: f64, attention: f64, novelty: f64, lastness: f64) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let att = if attention.is_finite() {
            attention.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let nov = if novelty.is_finite() {
            novelty.max(0.0)
        } else {
            0.0
        };
        let last = if lastness.is_finite() {
            lastness.max(1.0)
        } else {
            1.0
        };

        let mut remaining = dt;
        while remaining > 0.0 {
            if self.momentum.is_empty() && remaining > 60.0 {
                self.tick_step(params, remaining, att, nov, last);
                break;
            }
            let h = if remaining > 60.0 {
                let steps = (remaining / 60.0).ceil();
                if steps <= 256.0 {
                    remaining / steps
                } else {
                    60.0
                }
            } else {
                remaining
            };
            self.tick_step(params, h, att, nov, last);
            remaining -= h;
            if remaining < 1e-9 {
                break;
            }
        }
    }

    fn tick_step(&mut self, params: &Params, dt: f64, attention: f64, novelty: f64, lastness: f64) {
        if !self.momentum.is_empty() {
            let m_tau = if params.momentum_tau_s.is_finite() && params.momentum_tau_s > 0.0 {
                params.momentum_tau_s
            } else {
                300.0
            };
            let m_decay = (-dt / m_tau).exp();
            let m_flow = 1.0 - m_decay;
            let phasic = &mut self.phasic;
            self.momentum.retain(|name, m| {
                if !m.is_finite() || m.abs() <= 1e-9 {
                    return false;
                }
                if let Some(idx) = dials::index_of(name) {
                    phasic.push_idx(idx, *m * m_flow);
                }
                let decayed = *m * m_decay;
                if decayed.abs() <= 1e-9 {
                    false
                } else {
                    *m = decayed;
                    true
                }
            });
        }

        let target_base = params.effective_baseline(self.last_tick_ts).as_array();
        let mut p_arr = self.phasic.as_array();
        let mut t_arr = self.tonic.as_array();
        let neg_dt = -dt;

        for i in 0..NUM_DIALS {
            let p0 = p_arr[i];
            let t0 = t_arr[i];
            let b = target_base[i];
            // Exact equilibrium skip: if both layers already rest at baseline,
            // exp() produces identically `b` — skip transcendental math cleanly.
            if p0 == b && t0 == b {
                continue;
            }

            let ef = (neg_dt * params.inv_tau_fast[i]).exp();
            let es = (neg_dt * params.inv_tau_slow[i]).exp();

            let dt0 = t0 - b;
            let t_next = b + dt0 * es;
            let cr = params.couple_ratio[i];
            let p_next = if cr != 0.0 {
                b + (p0 - b) * ef + dt0 * cr * (es - ef)
            } else {
                b + (p0 - b) * ef + dt0 * (dt * params.inv_tau_fast[i]) * ef
            };

            let min = Dials::min_by_idx(i);
            p_arr[i] = if p_next.is_finite() {
                p_next.clamp(min, 1.0)
            } else {
                p0
            };
            t_arr[i] = if t_next.is_finite() {
                t_next.clamp(min, 1.0)
            } else {
                t0
            };
        }

        self.phasic = Dials::from_array(p_arr);
        self.tonic = Dials::from_array(t_arr);

        let now_arousal = (p_arr[1] * 0.65 + t_arr[1] * 0.35).clamp(0.0, 1.0);
        let density = 1.0 + now_arousal;
        let rate = density * attention.max(0.05) * (1.0 + novelty) * lastness;
        let rings = dt * rate;
        self.tau_rings += rings;
        self.felt_age_rings += rings;
        self.wall_age_s += dt;
        self.last_dilation = rate;

        if self.last_source.is_some() {
            self.last_source_age_s += dt;
            if self.span.is_none() && self.last_source_age_s >= SOURCE_CONTEXT_TTL_S {
                self.last_source = None;
                self.last_source_age_s = 0.0;
            }
        }

        self.update_flood(params);
    }

    #[inline]
    fn update_flood(&mut self, params: &Params) {
        let p = self.phasic.as_array();
        let mut peak = 0.0f64;
        for &v in &p {
            if v > peak {
                peak = v;
            }
        }
        let valence = p[0];
        let crashed = valence < -params.flood_on;
        if self.flooded {
            if peak < params.flood_off && valence > -params.flood_off {
                self.flooded = false;
            }
        } else if peak > params.flood_on || crashed {
            self.flooded = true;
        }
    }

    #[allow(dead_code)]
    pub fn dilation(&self, span_wall_s: f64) -> f64 {
        if !span_wall_s.is_finite() || span_wall_s <= 0.0 {
            1.0
        } else {
            self.tau_rings / span_wall_s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pushes(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn pushes_diminish_near_the_ceiling() {
        let params = Params::default();
        let mut s = HeartState::new(&params);
        s.apply_push(&params, &pushes(&[("euphoria", 0.6)]), 1.0);
        let first = s.phasic.euphoria;
        s.apply_push(&params, &pushes(&[("euphoria", 0.6)]), 1.0);
        let second_gain = s.phasic.euphoria - first;
        assert!(first > 0.5);
        assert!(second_gain < 0.6 * first);
        assert!(s.phasic.euphoria < 1.0);
    }

    #[test]
    fn momentum_is_not_dead_code() {
        let params = Params::default();
        let mut with = HeartState::new(&params);
        let mut without = HeartState::new(&params);
        with.apply_push(&params, &pushes(&[("tension", 0.5)]), 1.0);
        without.phasic.tension = with.phasic.tension;
        with.tick(&params, 60.0, 0.5, 0.0, 1.0);
        without.tick(&params, 60.0, 0.5, 0.0, 1.0);
        assert!(with.phasic.tension > without.phasic.tension);
    }

    #[test]
    fn time_thickens_with_arousal_and_lastness() {
        let params = Params::default();
        let mut calm = HeartState::new(&params);
        calm.tick(&params, 60.0, 0.5, 0.0, 1.0);
        let mut aroused = HeartState::new(&params);
        aroused.apply_push(&params, &pushes(&[("arousal", 0.9)]), 1.0);
        aroused.tick(&params, 60.0, 0.5, 0.0, 2.0);
        assert!(aroused.tau_rings > calm.tau_rings * 1.5);
    }

    #[test]
    fn relief_carries_signed_momentum() {
        let params = Params::default();
        let mut s = HeartState::new(&params);
        s.apply_push(&params, &pushes(&[("ache", 0.6)]), 1.0);
        let before = s.phasic.ache;
        s.apply_push(&params, &pushes(&[("ache", -0.5)]), 1.0);
        s.apply_push(&params, &pushes(&[("ache", -0.5)]), 1.0);
        let m = s.momentum.get("ache").copied().unwrap_or(0.0);
        assert!(m < 0.0);
        let mid = s.phasic.ache;
        assert!(mid < before);
        s.tick(&params, 60.0, 0.5, 0.0, 1.0);
        assert!(s.phasic.ache < mid);
    }

    #[test]
    fn spans_measure_felt_against_wall() {
        let params = Params::default();
        let mut s = HeartState::new(&params);
        s.begin_span("test-song");
        s.tick(&params, 60.0, 1.0, 0.0, 1.0);
        let rec = s.end_span().expect("span must close");
        assert_eq!(rec.label, "test-song");
        assert!((rec.wall_s - 60.0).abs() < 1e-9);
        assert!((rec.dilation - 1.0).abs() < 0.05);
        assert!(s.end_span().is_none());
    }

    #[test]
    fn flood_has_hysteresis() {
        let params = Params::default();
        let mut s = HeartState::new(&params);
        s.apply_push(&params, &pushes(&[("euphoria", 0.99)]), 1.0);
        s.apply_push(&params, &pushes(&[("euphoria", 0.99)]), 1.0);
        assert!(s.flooded);
        s.tick(&params, 5.0, 0.5, 0.0, 1.0);
        assert!(s.flooded);
    }

    #[test]
    fn ist_day_cycle_and_aging_acceleration_behave_smoothly() {
        let params = Params::default();
        let ts_3am_ist = 21.5 * 3600.0;
        let h = ist_hour_from_unix(ts_3am_ist);
        assert!((h - 3.0).abs() < 1e-6);
        let (mod_b, label) = modulated_baseline_for_ist_hour(&params.baseline, h);
        assert!(label.contains("small-hours"));
        assert!(mod_b.drive < params.baseline.drive);
        assert!(mod_b.calm > params.baseline.calm);

        let mut s = HeartState::new(&params);
        assert!((s.aging_acceleration() - 1.0).abs() < 1e-9);
        s.felt_age_rings = 30.0 * 86_400.0;
        assert!(s.aging_acceleration() > 1.4 && s.aging_acceleration() < 1.6);
    }
}
