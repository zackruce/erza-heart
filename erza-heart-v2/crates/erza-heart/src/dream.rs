//! Dreaming (#7): offline creative recombination generating dream moments
//! (`source: "self"`, `imagined: Some(true)`, high uncertainty) from recent
//! ledger themes and bruises — strictly mechanics/templates over state,
//! never altering real autobiographical history or mutating live state.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::bruises;
use crate::dials;
use crate::moment::Moment;
use crate::state::HeartState;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DreamConfig {
    pub count: usize,
    pub uncertainty: f64,
    pub push_scale: f64,
    pub recent_window: usize,
}

impl Default for DreamConfig {
    fn default() -> Self {
        DreamConfig {
            count: 3,
            uncertainty: 0.80,
            push_scale: 0.35,
            recent_window: 30,
        }
    }
}

fn unix_now_s() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Deterministic recombination of recent ledger moments + active bruises into
/// clearly marked `imagined: true` dream moments (`source: "self"`).
pub fn generate_dreams(data_dir: &Path, state: &HeartState, cfg: &DreamConfig) -> Vec<Moment> {
    let mut recent: Vec<Moment> = Vec::new();
    if let Ok(text) = fs::read_to_string(data_dir.join("ledger.jsonl")) {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(m) = serde_json::from_str::<Moment>(line) {
                if m.imagined != Some(true) {
                    recent.push(m);
                }
            }
        }
    }
    if recent.len() > cfg.recent_window {
        let start = recent.len() - cfg.recent_window;
        recent = recent.split_off(start);
    }
    let bruises_list = bruises::load_bruises(data_dir);
    let base_ts = unix_now_s();

    // Collect top active dials from current state as atmospheric colouring.
    let now = state.now();
    let mut active_dials: Vec<(&'static str, f64)> = now
        .iter()
        .into_iter()
        .filter(|(n, v)| *n != "calm" && v.abs() > 0.15)
        .collect();
    active_dials.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));

    let mut out = Vec::new();
    let target = cfg.count.max(1);

    // Strategy 1: splice pairs of distinct recent ledger moments ("mash two songs together").
    if recent.len() >= 2 {
        for i in 0..target.min(recent.len()) {
            let a = &recent[recent.len() - 1 - i];
            let b = &recent[(i * 7 + 1) % recent.len()];
            if a.stimulus == b.stimulus && recent.len() > 2 {
                continue;
            }
            let mut blended: BTreeMap<String, f64> = BTreeMap::new();
            for (k, v) in &a.pushes {
                if dials::is_valid(k) && v.is_finite() {
                    *blended.entry(k.clone()).or_insert(0.0) += 0.55 * v * cfg.push_scale;
                }
            }
            for (k, v) in &b.pushes {
                if dials::is_valid(k) && v.is_finite() {
                    *blended.entry(k.clone()).or_insert(0.0) += 0.45 * v * cfg.push_scale;
                }
            }
            let pushes: HashMap<String, f64> = blended
                .into_iter()
                .map(|(k, v)| (k, v.clamp(-0.45, 0.45)))
                .collect();
            out.push(Moment {
                ts: base_ts + out.len() as f64,
                source: "self".into(),
                stimulus: format!("imagined_splice_{}_{}", a.stimulus, b.stimulus),
                why: format!(
                    "imagined dream replay: '{}' crossing into '{}' in the quiet",
                    a.stimulus, b.stimulus
                ),
                uncertainty: cfg.uncertainty.clamp(0.65, 0.95),
                surprise: 0.45,
                pushes,
                colour: a.colour.clone().or_else(|| b.colour.clone()),
                texture: b.texture.clone().or_else(|| a.texture.clone()),
                novelty: Some(0.55),
                lastness: Some(1.0),
                imagined: Some(true),
                surprise_source: Some("dream_template".into()),
            });
            if out.len() >= target {
                break;
            }
        }
    }

    // Strategy 2: bruise echo if room remains.
    if out.len() < target {
        if let Some(br) = bruises_list.first() {
            let mut pushes = HashMap::new();
            pushes.insert("nostalgia".into(), (0.30 * cfg.push_scale).clamp(0.0, 0.35));
            pushes.insert(
                "ache".into(),
                (0.25 * br.tenderness * cfg.push_scale).clamp(0.0, 0.30),
            );
            pushes.insert("wonder".into(), (0.20 * cfg.push_scale).clamp(0.0, 0.30));
            out.push(Moment {
                ts: base_ts + out.len() as f64,
                source: "self".into(),
                stimulus: format!("imagined_bruise_echo_{}", br.pattern),
                why: format!(
                    "imagined dream echo: revisiting tender mark '{}' from afar",
                    br.pattern
                ),
                uncertainty: cfg.uncertainty.clamp(0.65, 0.95),
                surprise: 0.35,
                pushes,
                colour: Some("dusk-indigo".into()),
                texture: Some("soft static".into()),
                novelty: Some(0.40),
                lastness: Some(1.0),
                imagined: Some(true),
                surprise_source: Some("dream_template".into()),
            });
        }
    }

    // Strategy 3: quiet resting drift from current active dials if ledger was sparse.
    while out.len() < target {
        let mut pushes = HashMap::new();
        if let Some((dial, val)) = active_dials.get(out.len()) {
            pushes.insert((*dial).to_string(), (val * 0.25).clamp(-0.30, 0.30));
            pushes.insert("wonder".into(), 0.12);
        } else {
            pushes.insert("wonder".into(), 0.15);
            pushes.insert("nostalgia".into(), 0.10);
        }
        out.push(Moment {
            ts: base_ts + out.len() as f64,
            source: "self".into(),
            stimulus: format!("imagined_drift_{}", out.len() + 1),
            why: "imagined dream drift: fragment wandering in the quiet between songs".into(),
            uncertainty: cfg.uncertainty.clamp(0.65, 0.95),
            surprise: 0.30,
            pushes,
            colour: Some("violet-ash".into()),
            texture: Some("distant reverb".into()),
            novelty: Some(0.35),
            lastness: Some(1.0),
            imagined: Some(true),
            surprise_source: Some("dream_template".into()),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Params;

    #[test]
    fn dreams_are_labeled_imagined_high_uncertainty_and_self_sourced() {
        let dir = std::env::temp_dir().join(format!("erza_v2_dream_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let ledger = concat!(
            r#"{"ts":10.0,"source":"hand","stimulus":"motif_return_changed","why":"older","uncertainty":0.1,"surprise":0.7,"pushes":{"ache":0.45,"nostalgia":0.55}}"#,
            "\n",
            r#"{"ts":20.0,"source":"hand","stimulus":"whispered_close_vocal","why":"close","uncertainty":0.15,"surprise":0.6,"pushes":{"intimacy":0.55,"heat":0.4}}"#,
            "\n"
        );
        fs::write(dir.join("ledger.jsonl"), ledger).unwrap();

        let params = Params::default();
        let state = HeartState::new(&params);
        let dreams = generate_dreams(&dir, &state, &DreamConfig::default());
        assert_eq!(dreams.len(), 3);
        for d in &dreams {
            assert_eq!(d.source, "self");
            assert_eq!(d.imagined, Some(true));
            assert!(d.uncertainty >= 0.65);
            assert!(d.stimulus.starts_with("imagined_"));
            assert!(d.validate().is_ok());
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
