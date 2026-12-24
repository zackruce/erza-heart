//! Anticipation ("it races") & Wanting / Desire-from-Imbalance (HEART.md, PLAN.md Phase 6):
//!
//! Computes:
//! 1. `AnticipationReading`: how strongly the heart is leaning forward right now,
//!    combining `ExpectModel` transition certainty (inverse entropy + top predicted
//!    next stimuli) with live dial `momentum`, `tension`, and `pull`.
//! 2. `WantReading`: what the heart currently lacks, strains under, and is drawn
//!    toward — computed purely from the heart's own live state (`now`, `tonic`,
//!    `baseline`, `flooded`), active `bruises`, emergent `affinities`, and
//!    `signatures`/`profiles` cosine alignment. Zero canned templates.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::affinities::Affinity;
use crate::bruises::Bruise;
use crate::dials::{NAMES, NUM_DIALS};
use crate::expect::ExpectModel;
use crate::profiles::Profile;
use crate::signatures::Signature;
use crate::state::{HeartState, Params};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpectedNext {
    pub stimulus: String,
    pub probability: f64,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialDelta {
    pub dial: String,
    pub amount: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnticipationReading {
    /// 0..1 — how strongly the heart is leaning forward / racing ahead.
    pub racing: f64,
    /// Last real stimulus anchoring expectation, if any.
    pub after_stimulus: Option<String>,
    /// Shannon entropy (bits) of next-stimulus distribution from `after_stimulus`.
    pub entropy_bits: f64,
    /// Top predicted next stimuli from `ExpectModel`.
    pub expected_next: Vec<ExpectedNext>,
    /// Dials currently rising with positive momentum.
    pub rising_dials: Vec<DialDelta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrawnToward {
    pub kind: String, // "profile" | "stimulus" | "affinity"
    pub name: String,
    pub alignment: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WantReading {
    /// 0..1 — overall magnitude of current tonic/phasic imbalance.
    pub imbalance: f64,
    /// Short, honest state-grounded summary of the heart's pull (never scripted prose).
    pub summary: String,
    /// Dials currently below baseline/equilibrium that the heart is hungry for.
    pub lacking: Vec<DialDelta>,
    /// Dials currently straining above equilibrium (tension, ache, fear, etc.).
    pub straining: Vec<DialDelta>,
    /// Feelings, stimuli, or emergent affinities whose vectors best relieve the imbalance.
    pub drawn_toward: Vec<DrawnToward>,
    /// Active tender bruises the heart is guarding around.
    pub guarding_against: Vec<String>,
    /// Live forward-leaning anticipation ("it races").
    pub anticipation: AnticipationReading,
}

/// Compute live anticipation ("it races") from `HeartState` + `ExpectModel`.
pub fn compute_anticipation(state: &HeartState, expect: &ExpectModel) -> AnticipationReading {
    let after_stimulus = expect.prev1.clone();
    let (entropy_bits, expected_next, top_prob) = if let Some(ref prev) = after_stimulus {
        let h = expect.entropy_bits_from(prev);
        let top: Vec<ExpectedNext> = expect
            .top_next(prev, 4)
            .into_iter()
            .map(|(stimulus, probability, count)| ExpectedNext {
                stimulus,
                probability: (probability * 1000.0).round() / 1000.0,
                count,
            })
            .collect();
        let tp = top.first().map(|x| x.probability).unwrap_or(0.0);
        (h, top, tp)
    } else {
        (0.0, Vec::new(), 0.0)
    };

    let now = state.now();
    let mut rising: Vec<DialDelta> = state
        .momentum
        .iter()
        .into_iter()
        .filter(|(_, v)| **v > 0.02)
        .map(|(d, v)| DialDelta {
            dial: d.to_string(),
            amount: (*v * 1000.0).round() / 1000.0,
        })
        .collect();
    rising.sort_by(|a, b| b.amount.total_cmp(&a.amount));
    rising.truncate(4);

    let momentum_energy: f64 = rising.iter().map(|r| r.amount).sum::<f64>().min(1.0);
    // Expectation certainty is high when top_prob is strong and entropy is low.
    let expect_certainty = if expected_next.is_empty() {
        0.0
    } else {
        (top_prob * (1.0 / (1.0 + 0.35 * entropy_bits))).clamp(0.0, 1.0)
    };

    // Racing combines tension, pull, arousal, rising momentum, and expectation certainty.
    let raw_racing = 0.28 * now.tension
        + 0.24 * now.pull
        + 0.16 * now.arousal
        + 0.18 * momentum_energy
        + 0.14 * expect_certainty;
    let racing = (raw_racing.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;

    AnticipationReading {
        racing,
        after_stimulus,
        entropy_bits: (entropy_bits * 100.0).round() / 100.0,
        expected_next,
        rising_dials: rising,
    }
}

/// Compute what the heart wants from its own current imbalance, bruises, and affinities.
#[allow(clippy::too_many_arguments)]
pub fn compute_want(
    state: &HeartState,
    params: &Params,
    profs: &[Profile],
    sigs: &HashMap<String, Signature>,
    expect: &ExpectModel,
    bruises: &[Bruise],
    affinities: &[Affinity],
) -> WantReading {
    let now = state.now();
    let now_arr = now.as_array();
    let base_arr = params.baseline.as_array();
    let tonic_arr = state.tonic.as_array();

    let anticipation = compute_anticipation(state, expect);

    // Build a restorative desire vector across all 19 dials:
    // positive values = dials the heart wants MORE of; negative = dials it wants LESS of.
    let mut desire = [0.0f64; NUM_DIALS];
    let mut lacking: Vec<DialDelta> = Vec::new();
    let mut straining: Vec<DialDelta> = Vec::new();

    // Homeostatic deficits against baseline/tonic
    for idx in 0..NUM_DIALS {
        let name = NAMES[idx];
        let diff_base = base_arr[idx] - now_arr[idx]; // positive => below baseline
        let diff_tonic = tonic_arr[idx] - now_arr[idx];
        match name {
            // Positive/restorative dials: deficit creates wanting
            "valence" | "warmth" | "calm" | "intimacy" | "wonder" | "release" | "bliss" => {
                let deficit = (0.65 * diff_base + 0.35 * diff_tonic).max(0.0);
                if deficit > 0.04 {
                    desire[idx] += deficit;
                    lacking.push(DialDelta {
                        dial: name.to_string(),
                        amount: (deficit * 1000.0).round() / 1000.0,
                    });
                }
            }
            // Strain/distress dials: excess above baseline creates wanting for relief
            "tension" | "ache" | "frustration" | "disgust" | "cold" | "fear" => {
                let excess = (now_arr[idx] - base_arr[idx]).max(0.0);
                if excess > 0.12 {
                    desire[idx] -= excess;
                    straining.push(DialDelta {
                        dial: name.to_string(),
                        amount: (excess * 1000.0).round() / 1000.0,
                    });
                }
            }
            _ => {}
        }
    }

    // Dynamic complementary pulls grounded in emotional physics:
    // - High tension without release -> wants release
    if now.tension > 0.35 && now.release < 0.45 {
        let need = (now.tension - now.release).clamp(0.0, 1.0) * 0.7;
        desire[3] += need; // release
    }
    // - High ache or cold -> wants warmth & intimacy
    if now.ache > 0.30 || now.cold > 0.25 {
        let need = now.ache.max(now.cold) * 0.65;
        desire[9] += need; // warmth
        desire[10] += need * 0.5; // intimacy
    }
    // - High fear or frustration or flooded -> wants calm
    if state.flooded || now.fear > 0.25 || now.frustration > 0.30 {
        let need = if state.flooded {
            0.75
        } else {
            now.fear.max(now.frustration) * 0.65
        };
        desire[17] += need; // calm
    }
    // - Flat / numb low arousal + low wonder + low drive -> wants spark (wonder / drive)
    if now.arousal < 0.20 && now.wonder < 0.20 && now.drive < 0.20 && !state.flooded {
        desire[13] += 0.35; // wonder
        desire[11] += 0.25; // drive
        lacking.push(DialDelta {
            dial: "wonder".into(),
            amount: 0.35,
        });
    }

    lacking.sort_by(|a, b| b.amount.total_cmp(&a.amount));
    lacking.truncate(5);
    straining.sort_by(|a, b| b.amount.total_cmp(&a.amount));
    straining.truncate(5);

    let desire_norm = desire.iter().map(|v| v * v).sum::<f64>().sqrt();
    let imbalance = (desire_norm / 1.4).clamp(0.0, 1.0);
    let imbalance_rounded = (imbalance * 1000.0).round() / 1000.0;

    let mut drawn_toward: Vec<DrawnToward> = Vec::new();

    if desire_norm > 0.05 {
        // 1. Score feeling profiles against restorative desire vector
        let mut best_profs: Vec<(String, f64)> = Vec::new();
        for p in profs {
            let pv = p.pattern.as_array();
            let cos = cosine_slice(&desire, &pv);
            if cos > 0.25 {
                best_profs.push((p.name.clone(), cos));
            }
        }
        best_profs.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (name, cos) in best_profs.into_iter().take(2) {
            drawn_toward.push(DrawnToward {
                kind: "profile".into(),
                name,
                alignment: (cos * 1000.0).round() / 1000.0,
                reason: "feeling state aligned with current restorative pull".into(),
            });
        }

        // 2. Score known signatures against restorative desire vector (excluding tender bruises)
        let bruised_set: HashMap<&str, f64> = bruises
            .iter()
            .filter(|b| b.tenderness >= 0.35)
            .map(|b| (b.pattern.as_str(), b.tenderness))
            .collect();
        let aff_map: HashMap<&str, f64> = affinities
            .iter()
            .map(|a| (a.pattern.as_str(), a.strength))
            .collect();

        let mut best_sigs: Vec<(String, f64, bool)> = Vec::new();
        for (id, sig) in sigs {
            if bruised_set.contains_key(id.as_str()) {
                continue;
            }
            let mut sv = [0.0f64; NUM_DIALS];
            for (k, &v) in &sig.pushes {
                if let Some(i) = crate::dials::index_of(k) {
                    sv[i] = v;
                }
            }
            let cos = cosine_slice(&desire, &sv);
            let aff_bonus = aff_map.get(id.as_str()).copied().unwrap_or(0.0) * 0.15;
            let score = cos + aff_bonus;
            if cos > 0.20 {
                best_sigs.push((id.clone(), score.min(1.0), aff_bonus > 0.0));
            }
        }
        best_sigs.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (name, score, is_aff) in best_sigs.into_iter().take(3) {
            drawn_toward.push(DrawnToward {
                kind: if is_aff { "affinity" } else { "stimulus" }.into(),
                name,
                alignment: (score * 1000.0).round() / 1000.0,
                reason: if is_aff {
                    "emergent favourite that eases current imbalance".into()
                } else {
                    "stimulus push aligns with what the heart currently lacks".into()
                },
            });
        }
    } else if let Some(top_aff) = affinities.first() {
        // Heart is settled/balanced — surface its strongest emergent favourite quietly.
        drawn_toward.push(DrawnToward {
            kind: "affinity".into(),
            name: top_aff.pattern.clone(),
            alignment: (top_aff.strength * 1000.0).round() / 1000.0,
            reason: "settled baseline; quiet pull toward emergent favourite".into(),
        });
    }

    let guarding_against: Vec<String> = bruises
        .iter()
        .filter(|b| b.tenderness >= 0.30)
        .take(5)
        .map(|b| format!("{} (tenderness {:.2})", b.pattern, b.tenderness))
        .collect();

    let summary = build_summary(
        state.flooded,
        imbalance_rounded,
        &straining,
        &lacking,
        &anticipation,
    );

    WantReading {
        imbalance: imbalance_rounded,
        summary,
        lacking,
        straining,
        drawn_toward,
        guarding_against,
        anticipation,
    }
}

fn cosine_slice(a: &[f64; NUM_DIALS], b: &[f64; NUM_DIALS]) -> f64 {
    let (mut dot, mut na, mut nb) = (0.0, 0.0, 0.0);
    for i in 0..NUM_DIALS {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na <= 1e-12 || nb <= 1e-12 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

fn build_summary(
    flooded: bool,
    imbalance: f64,
    straining: &[DialDelta],
    lacking: &[DialDelta],
    anticipation: &AnticipationReading,
) -> String {
    if flooded {
        return "flooded — wants stillness, space, and calm before taking more in".into();
    }
    if imbalance < 0.12 {
        if anticipation.racing >= 0.45 {
            return format!(
                "balanced but leaning forward (racing {:.2})",
                anticipation.racing
            );
        }
        return "settled near baseline — open, no acute deficit".into();
    }
    let strain_s = straining
        .first()
        .map(|s| format!("carrying {} (+{:.2})", s.dial, s.amount));
    let lack_s = lacking
        .first()
        .map(|l| format!("lacking {} (-{:.2})", l.dial, l.amount));
    match (strain_s, lack_s) {
        (Some(st), Some(lk)) => format!("{st}; {lk}"),
        (Some(st), None) => st,
        (None, Some(lk)) => lk,
        (None, None) => format!("imbalance {:.2}", imbalance),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles;
    use crate::signatures;
    use std::path::Path;

    #[test]
    fn want_surfaces_release_and_calm_when_tense_and_aching() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let params = Params::default();
        let profs = profiles::load_profiles(dir);
        let sigs = signatures::load_signatures(dir);
        let mut state = HeartState::new(&params);

        let mut pushes = HashMap::new();
        pushes.insert("tension".into(), 0.85);
        pushes.insert("ache".into(), 0.70);
        pushes.insert("valence".into(), -0.50);
        state.apply_push(&params, &pushes, 1.0);

        let mut expect = ExpectModel::default();
        for _ in 0..6 {
            expect.observe("buildup_tension");
            expect.observe("kick_returns");
        }
        expect.observe("buildup_tension");

        let reading = compute_want(&state, &params, &profs, &sigs, &expect, &[], &[]);
        assert!(
            reading.imbalance > 0.25,
            "tense/aching heart must show imbalance: {}",
            reading.imbalance
        );
        assert!(
            reading.straining.iter().any(|d| d.dial == "tension"),
            "tension must appear in straining: {:?}",
            reading.straining
        );
        assert!(
            reading.anticipation.racing > 0.25,
            "tense heart with strong expectation must be racing: {}",
            reading.anticipation.racing
        );
        assert_eq!(
            reading.anticipation.expected_next[0].stimulus,
            "kick_returns"
        );
        assert!(
            !reading.drawn_toward.is_empty(),
            "imbalanced heart must identify restorative directions"
        );
    }
}
