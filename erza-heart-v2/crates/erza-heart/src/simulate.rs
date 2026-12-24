//! Zero-disk-mutation counterfactual emotional simulator (`erza-heart simulate`).
//!
//! Clones the current `HeartState`, `ExpectModel`, `BruiseStore`, and `AffinityStore`
//! strictly in memory, plays a hypothetical sequence of stimuli and/or an idle time
//! horizon forward (with optional sparse cross-dial `CouplingMatrix`), and reports
//! projected feeling trajectory, dial peaks/deltas, flood/bruise/surprise risk flags,
//! and recovery distance — never writing a single byte to disk.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::affinities::AffinityStore;
use crate::bruises::{BruiseConfig, BruiseStore};
use crate::couplings::CouplingMatrix;
use crate::dials::{Dials, NAMES};
use crate::expect::ExpectModel;
use crate::moment::Moment;
use crate::profiles::{self, Profile};
use crate::signatures::{self, Signature};
use crate::state::{HeartState, Params};
use crate::want;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimStepInput {
    pub stimulus: String,
    #[serde(default)]
    pub gap_s: f64,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub uncertainty: Option<f64>,
    #[serde(default)]
    pub surprise: Option<f64>,
    #[serde(default)]
    pub pushes: HashMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimStepResult {
    pub index: usize,
    pub t_offset_s: f64,
    pub stimulus: String,
    pub source: String,
    pub surprise: f64,
    pub surprise_source: String,
    pub bruise_mult: f64,
    pub affinity_mult: f64,
    pub primary_feeling: String,
    pub confidence: f64,
    pub flooded: bool,
    pub racing: f64,
    pub imbalance: f64,
    pub top_dials: Vec<(String, f64)>,
    pub coupling_applied: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimDialDelta {
    pub dial: String,
    pub start: f64,
    pub end: f64,
    pub delta: f64,
    pub peak: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationReport {
    pub dry_run: bool,
    pub use_couplings: bool,
    pub horizon_s: f64,
    pub total_elapsed_s: f64,
    pub initial_feeling: String,
    pub final_feeling: String,
    pub final_confidence: f64,
    pub final_resting: bool,
    pub flood_triggered: bool,
    pub bruise_triggered: bool,
    pub peak_imbalance: f64,
    pub peak_racing: f64,
    pub peak_dilation: f64,
    pub risk_flags: Vec<String>,
    pub dial_deltas: Vec<SimDialDelta>,
    pub steps: Vec<SimStepResult>,
    pub summary: String,
}

pub const MAX_SIM_HORIZON_S: f64 = 31_536_000.0;
pub const MAX_SIM_STEPS: usize = 256;
pub const MAX_SIM_GAP_S: f64 = 31_536_000.0;

pub fn validate_horizon_s(horizon_s: f64) -> Result<f64, String> {
    if !horizon_s.is_finite() || horizon_s < 0.0 || horizon_s > MAX_SIM_HORIZON_S {
        return Err(format!(
            "horizon_s must be finite and within 0..={MAX_SIM_HORIZON_S} seconds (got {horizon_s})"
        ));
    }
    Ok(horizon_s)
}

pub fn validate_steps(steps: &[SimStepInput]) -> Result<(), String> {
    if steps.len() > MAX_SIM_STEPS {
        return Err(format!(
            "simulation step count {} exceeds maximum allowed ({MAX_SIM_STEPS})",
            steps.len()
        ));
    }
    for (idx, step) in steps.iter().enumerate() {
        if !step.gap_s.is_finite() || step.gap_s < 0.0 || step.gap_s > MAX_SIM_GAP_S {
            return Err(format!(
                "step {} gap_s must be finite and within 0..={MAX_SIM_GAP_S} seconds (got {})",
                idx + 1,
                step.gap_s
            ));
        }
    }
    Ok(())
}

fn round2(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let scaled = v * 100.0;
    if !scaled.is_finite() {
        return v;
    }
    scaled.round() / 100.0
}

fn round3(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let scaled = v * 1000.0;
    if !scaled.is_finite() {
        return v;
    }
    scaled.round() / 1000.0
}

fn top_dials(d: &Dials, limit: usize) -> Vec<(String, f64)> {
    let mut pairs: Vec<(String, f64)> = d
        .iter()
        .into_iter()
        .map(|(k, v)| (k.to_string(), round3(v)))
        .collect();
    pairs.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    pairs.truncate(limit);
    pairs
}

/// Parse a compact CLI sequence spec like `"buildup_tension:5,drop_denied_twice:10,resolution_home"`.
/// Each comma-separated entry is `stimulus[:gap_s[:source]]`.
pub fn parse_seq_spec(spec: &str) -> Result<Vec<SimStepInput>, String> {
    let mut out = Vec::new();
    for raw in spec.split(',') {
        let item = raw.trim();
        if item.is_empty() {
            continue;
        }
        if out.len() >= MAX_SIM_STEPS {
            return Err(format!(
                "simulation sequence exceeds maximum allowed steps ({MAX_SIM_STEPS})"
            ));
        }
        let mut parts = item.split(':');
        let stim = parts.next().unwrap_or("").trim();
        if stim.is_empty() {
            return Err(format!("empty stimulus in sequence item '{item}'"));
        }
        let gap_s = match parts.next() {
            Some(g) if !g.trim().is_empty() => g
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("invalid gap_s '{g}' in '{item}'"))?,
            _ => 0.0,
        };
        if !gap_s.is_finite() || gap_s < 0.0 || gap_s > MAX_SIM_GAP_S {
            return Err(format!(
                "gap_s must be finite and within 0..={MAX_SIM_GAP_S} in '{item}'"
            ));
        }
        let source = parts
            .next()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(SimStepInput {
            stimulus: stim.to_string(),
            gap_s,
            source,
            why: None,
            uncertainty: None,
            surprise: None,
            pushes: HashMap::new(),
        });
    }
    Ok(out)
}

/// Build `SimStepInput` list from a JSONL file of `Moment` records (preserving relative timing).
pub fn steps_from_jsonl(text: &str) -> Result<Vec<SimStepInput>, String> {
    let mut steps = Vec::new();
    let mut prev_ts: Option<f64> = None;
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if steps.len() >= MAX_SIM_STEPS {
            return Err(format!(
                "simulation JSONL exceeds maximum allowed steps ({MAX_SIM_STEPS})"
            ));
        }
        let pm = Moment::parse_json(line)
            .map_err(|e| format!("line {} invalid moment JSON: {e}", idx + 1))?;
        let m = pm.moment;
        let gap_s = match prev_ts {
            None => 0.0,
            Some(p) if m.ts.is_finite() && m.ts > p => (m.ts - p).min(86_400.0),
            Some(_) => 0.0,
        };
        if m.ts.is_finite() && m.ts > 0.0 {
            prev_ts = Some(m.ts);
        }
        steps.push(SimStepInput {
            stimulus: m.stimulus,
            gap_s,
            source: if m.source.trim().is_empty() {
                None
            } else {
                Some(m.source)
            },
            why: if m.why.trim().is_empty() {
                None
            } else {
                Some(m.why)
            },
            uncertainty: Some(m.uncertainty),
            surprise: if pm.has_explicit_surprise {
                Some(m.surprise)
            } else {
                None
            },
            pushes: m.pushes,
        });
    }
    Ok(steps)
}

/// Run a strictly in-memory counterfactual simulation without mutating any state or file.
#[allow(clippy::too_many_arguments)]
pub fn run_simulation(
    initial_state: &HeartState,
    params: &Params,
    profs: &[Profile],
    sigs: &HashMap<String, Signature>,
    initial_expect: &ExpectModel,
    bruises_cfg: &BruiseConfig,
    initial_bruises: &BruiseStore,
    initial_affinities: &AffinityStore,
    couplings: Option<&CouplingMatrix>,
    steps_in: &[SimStepInput],
    horizon_s: f64,
    base_ts: f64,
) -> SimulationReport {
    let mut state = initial_state.clone();
    let mut expect = initial_expect.clone();
    let mut bruises = initial_bruises.clone();
    let mut affinities = initial_affinities.clone();

    let start_now = state.now();
    let start_arr = start_now.as_array();
    let mut peak_arr = start_arr;
    let (init_readings, _, _) = profiles::recognise_with_baseline(
        profs,
        &start_now,
        &params.baseline,
        state.last_source.as_deref(),
        Some(state.current_dilation()),
    );
    let initial_feeling = init_readings
        .first()
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "unmapped".to_string());

    let mut elapsed_s = 0.0f64;
    let mut flood_triggered = state.flooded;
    let mut bruise_triggered = false;
    let mut high_surprise_hit = false;
    let mut peak_imbalance = 0.0f64;
    let mut peak_racing = 0.0f64;
    let mut peak_dilation = state.current_dilation();
    let bounded_steps = if steps_in.len() > MAX_SIM_STEPS {
        &steps_in[..MAX_SIM_STEPS]
    } else {
        steps_in
    };
    let mut results = Vec::with_capacity(bounded_steps.len());

    let ts_anchor = if base_ts.is_finite() && base_ts > 0.0 {
        base_ts
    } else {
        state.last_tick_ts.unwrap_or(1_700_000_000.0)
    };

    for (idx, step) in bounded_steps.iter().enumerate() {
        let gap = if step.gap_s.is_finite() && step.gap_s > 0.0 {
            step.gap_s.min(MAX_SIM_GAP_S)
        } else {
            0.0
        };
        if gap > 0.0 {
            state.tick(params, gap, 0.9, 0.0, 1.0);
            elapsed_s += gap;
        }
        let step_ts = ts_anchor + elapsed_s;
        state.last_tick_ts = Some(step_ts);

        let raw_m = Moment {
            ts: step_ts,
            source: step.source.clone().unwrap_or_else(|| "self".to_string()),
            stimulus: step.stimulus.clone(),
            why: step
                .why
                .clone()
                .unwrap_or_else(|| "counterfactual simulation".to_string()),
            uncertainty: step.uncertainty.unwrap_or(0.10).clamp(0.0, 1.0),
            surprise: step.surprise.unwrap_or(0.0).clamp(0.0, 1.0),
            pushes: step.pushes.clone(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        let mut m = signatures::resolve(raw_m, sigs);
        let s_src = if step.surprise.is_some() {
            "explicit".to_string()
        } else {
            m.surprise = expect.surprise_for_moment(&m.source, &m.stimulus, m.ts);
            m.surprise_source = Some("expect_v2".to_string());
            "expect_v2".to_string()
        };
        if m.surprise >= 0.72 {
            high_surprise_hit = true;
        }

        let (b_mult, b_ev) = bruises.evaluate(&m, bruises_cfg);
        if b_ev
            .as_ref()
            .map(|e| e.action == "formed" || e.action == "resonated")
            .unwrap_or(false)
        {
            bruise_triggered = true;
        }
        let (a_mult, _) = affinities.evaluate(&m);
        let total_mult = (b_mult * a_mult).clamp(0.5, 2.5);

        let effective_pushes = match couplings {
            Some(mat) if !mat.is_empty() => mat.expand_pushes(&m.pushes),
            _ => m.pushes.clone(),
        };
        let coupling_applied = effective_pushes.len() > m.pushes.len();

        state.note_source(&m.source);
        state.apply_push(params, &effective_pushes, m.strength() * total_mult);
        expect.observe_moment(&m.source, &m.stimulus, m.ts);

        let now = state.now();
        let now_arr = now.as_array();
        for i in 0..now_arr.len() {
            if now_arr[i].abs() > peak_arr[i].abs() {
                peak_arr[i] = now_arr[i];
            }
        }
        let (readings, conf, _) = profiles::recognise_with_baseline(
            profs,
            &now,
            &params.baseline,
            state.last_source.as_deref(),
            Some(state.current_dilation()),
        );
        let b_list = bruises.sorted_list();
        let a_list = affinities.sorted_list();
        let want_r = want::compute_want(&state, params, profs, sigs, &expect, &b_list, &a_list);

        if state.flooded {
            flood_triggered = true;
        }
        if want_r.imbalance > peak_imbalance {
            peak_imbalance = want_r.imbalance;
        }
        if want_r.anticipation.racing > peak_racing {
            peak_racing = want_r.anticipation.racing;
        }
        let dil = state.current_dilation();
        if dil > peak_dilation {
            peak_dilation = dil;
        }

        results.push(SimStepResult {
            index: idx + 1,
            t_offset_s: round2(elapsed_s),
            stimulus: m.stimulus,
            source: m.source,
            surprise: round3(m.surprise),
            surprise_source: s_src,
            bruise_mult: round3(b_mult),
            affinity_mult: round3(a_mult),
            primary_feeling: readings
                .first()
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "unmapped".to_string()),
            confidence: round3(conf),
            flooded: state.flooded,
            racing: want_r.anticipation.racing,
            imbalance: want_r.imbalance,
            top_dials: top_dials(&now, 4),
            coupling_applied,
        });
    }

    let safe_horizon = if horizon_s.is_finite() && horizon_s > 0.0 {
        horizon_s.min(MAX_SIM_HORIZON_S)
    } else {
        0.0
    };
    if safe_horizon > 0.0 {
        state.tick(params, safe_horizon, 0.85, 0.0, 1.0);
        elapsed_s += safe_horizon;
        state.last_tick_ts = Some(ts_anchor + elapsed_s);
        if state.flooded {
            flood_triggered = true;
        }
    }

    let end_now = state.now();
    let end_arr = end_now.as_array();
    let (final_readings, final_conf, final_resting) = profiles::recognise_with_baseline(
        profs,
        &end_now,
        &params.baseline,
        state.last_source.as_deref(),
        Some(state.current_dilation()),
    );
    let final_feeling = final_readings
        .first()
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "unmapped".to_string());

    let mut dial_deltas: Vec<SimDialDelta> = NAMES
        .iter()
        .enumerate()
        .map(|(i, &name)| SimDialDelta {
            dial: name.to_string(),
            start: round3(start_arr[i]),
            end: round3(end_arr[i]),
            delta: round3(end_arr[i] - start_arr[i]),
            peak: round3(peak_arr[i]),
        })
        .filter(|d| d.delta.abs() >= 0.02 || (d.peak - d.start).abs() >= 0.05)
        .collect();
    dial_deltas.sort_by(|a, b| b.delta.abs().total_cmp(&a.delta.abs()));
    dial_deltas.truncate(8);

    let mut risk_flags = Vec::new();
    if flood_triggered {
        risk_flags.push("flood_risk".to_string());
    }
    if bruise_triggered {
        risk_flags.push("bruise_risk".to_string());
    }
    if high_surprise_hit {
        risk_flags.push("high_surprise".to_string());
    }
    if peak_imbalance >= 0.65 {
        risk_flags.push("high_imbalance".to_string());
    }
    if peak_racing >= 0.60 {
        risk_flags.push("racing_spike".to_string());
    }

    let flags_note = if risk_flags.is_empty() {
        "no risk flags".to_string()
    } else {
        format!("risks: {}", risk_flags.join(", "))
    };
    let summary = format!(
        "sim ({} step(s), {:.0}s total): {} -> {} (conf {:.2}, {flags_note})",
        steps_in.len(),
        elapsed_s,
        initial_feeling,
        final_feeling,
        final_conf
    );

    SimulationReport {
        dry_run: true,
        use_couplings: couplings.map(|c| !c.is_empty()).unwrap_or(false),
        horizon_s: round2(safe_horizon),
        total_elapsed_s: round2(elapsed_s),
        initial_feeling,
        final_feeling,
        final_confidence: round3(final_conf),
        final_resting,
        flood_triggered,
        bruise_triggered,
        peak_imbalance: round3(peak_imbalance),
        peak_racing: round3(peak_racing),
        peak_dilation: round3(peak_dilation),
        risk_flags,
        dial_deltas,
        steps: results,
        summary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn simulation_is_zero_mutation_and_flags_flood_and_bruise_risks() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (params, _) = Params::load_checked(dir);
        let profs = profiles::load_profiles(dir);
        let sigs = signatures::load_signatures(dir);
        let (b_cfg, _) = BruiseConfig::load_checked(dir);
        let (couplings, _) = CouplingMatrix::load_checked(dir);
        let state = HeartState::new(&params);
        let expect = ExpectModel::default();
        let bruises = BruiseStore::default();
        let affinities = AffinityStore::default();

        let mut seq = vec![SimStepInput {
            stimulus: "cold_sentence".into(),
            gap_s: 2.0,
            source: Some("words".into()),
            why: Some("dismissed sharply".into()),
            uncertainty: Some(0.1),
            surprise: Some(0.85),
            pushes: HashMap::from([("cold".into(), 0.65), ("valence".into(), -0.50)]),
        }];
        seq.extend(parse_seq_spec("drop_denied_twice:4:ears").unwrap());
        let before_calm = state.phasic.calm;
        let rep = run_simulation(
            &state,
            &params,
            &profs,
            &sigs,
            &expect,
            &b_cfg,
            &bruises,
            &affinities,
            Some(&couplings),
            &seq,
            60.0,
            1_700_000_000.0,
        );

        assert!(rep.dry_run);
        assert!(rep.use_couplings);
        assert_eq!(rep.steps.len(), 2);
        assert!((rep.total_elapsed_s - 66.0).abs() < 1e-6);
        assert!(
            (state.phasic.calm - before_calm).abs() < 1e-12,
            "original state must stay untouched"
        );
        assert!(
            rep.steps.iter().any(|s| s.coupling_applied),
            "expected sparse coupling spillover on at least one step"
        );
        assert!(
            rep.bruise_triggered,
            "wounding high-surprise step must flag bruise_risk"
        );
        assert!(rep.risk_flags.iter().any(|f| f == "bruise_risk"));
        assert!(rep.risk_flags.iter().any(|f| f == "high_surprise"));
    }

    #[test]
    fn parse_seq_and_horizon_decay_toward_baseline() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (params, _) = Params::load_checked(dir);
        let profs = profiles::load_profiles(dir);
        let sigs = signatures::load_signatures(dir);
        let (b_cfg, _) = BruiseConfig::load_checked(dir);
        let mut state = HeartState::new(&params);
        let mut p = HashMap::new();
        p.insert("tension".into(), 0.90);
        state.apply_push(&params, &p, 1.0);

        let rep = run_simulation(
            &state,
            &params,
            &profs,
            &sigs,
            &ExpectModel::default(),
            &b_cfg,
            &BruiseStore::default(),
            &AffinityStore::default(),
            None,
            &[],
            1800.0,
            1_700_000_000.0,
        );
        assert!(
            rep.final_resting
                || rep
                    .dial_deltas
                    .iter()
                    .any(|d| d.dial == "tension" && d.delta < -0.5)
        );
    }

    #[test]
    fn simulation_bounds_reject_extreme_horizon_steps_and_never_emit_null() {
        assert!(validate_horizon_s(1e308).is_err());
        assert!(validate_horizon_s(-1.0).is_err());
        assert!(validate_horizon_s(f64::NAN).is_err());
        assert!(validate_horizon_s(f64::INFINITY).is_err());
        assert!(validate_horizon_s(MAX_SIM_HORIZON_S).is_ok());

        let too_many = vec!["buildup_tension:1"; MAX_SIM_STEPS + 1].join(",");
        assert!(parse_seq_spec(&too_many).is_err());
        assert!(parse_seq_spec("buildup_tension:1e308").is_err());

        // round2/round3 never produce non-finite numbers
        assert!(round2(f64::INFINITY).is_finite());
        assert!(round2(f64::NAN).is_finite());
        assert!(round2(1e308).is_finite());
        assert!(round3(1e308).is_finite());

        // Even direct run_simulation with extreme horizon_s clamps and serializes cleanly without null
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (params, _) = Params::load_checked(dir);
        let profs = profiles::load_profiles(dir);
        let sigs = signatures::load_signatures(dir);
        let (b_cfg, _) = BruiseConfig::load_checked(dir);
        let state = HeartState::new(&params);
        let rep = run_simulation(
            &state,
            &params,
            &profs,
            &sigs,
            &ExpectModel::default(),
            &b_cfg,
            &BruiseStore::default(),
            &AffinityStore::default(),
            None,
            &[],
            1e308,
            1_700_000_000.0,
        );
        let val = serde_json::to_value(&rep).unwrap();
        assert!(val["horizon_s"].is_number());
        assert!(val["total_elapsed_s"].is_number());
        assert!((rep.horizon_s - MAX_SIM_HORIZON_S).abs() < 1e-6);
    }
}
