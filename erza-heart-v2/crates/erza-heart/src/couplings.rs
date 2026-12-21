//! Sparse cross-dial coupling matrix (`couplings.json`) for v2.2.0.
//!
//! Encodes gentle, bounded secondary cross-talk between emotional dials
//! (e.g. `release -> -tension`, `tension -> -calm`, `intimacy -> +warmth`)
//! without altering authored chord ratios on dials that a moment already pushes
//! explicitly. Compiles down to a compact flat `Vec<CompiledEdge>` for zero-cost
//! hot-path evaluation.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::dials::{self, NAMES, NUM_DIALS};

const DEFAULT_MAX_SPILLOVER: f64 = 0.22;
const MAX_EDGE_WEIGHT: f64 = 0.50;

fn default_max_spillover() -> f64 {
    DEFAULT_MAX_SPILLOVER
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouplingEdge {
    pub from: String,
    pub to: String,
    pub weight: f64,
    #[serde(default)]
    pub threshold: f64,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouplingFile {
    #[serde(default = "default_max_spillover")]
    pub max_spillover: f64,
    #[serde(default)]
    pub edges: Vec<CouplingEdge>,
}

#[derive(Debug, Clone, Copy)]
struct CompiledEdge {
    from_idx: usize,
    to_idx: usize,
    weight: f64,
    threshold: f64,
}

#[derive(Debug, Clone)]
pub struct CouplingMatrix {
    pub max_spillover: f64,
    pub edges: Vec<CouplingEdge>,
    compiled: Vec<CompiledEdge>,
}

impl Default for CouplingMatrix {
    fn default() -> Self {
        Self::empty()
    }
}

impl CouplingMatrix {
    pub fn empty() -> Self {
        CouplingMatrix {
            max_spillover: DEFAULT_MAX_SPILLOVER,
            edges: Vec::new(),
            compiled: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.compiled.is_empty()
    }

    pub fn len(&self) -> usize {
        self.compiled.len()
    }

    pub fn from_file_struct(file: CouplingFile) -> Result<Self, String> {
        if !file.max_spillover.is_finite() || !(0.0..=0.5).contains(&file.max_spillover) {
            return Err(format!(
                "invalid max_spillover {}: must be in 0.0..=0.5",
                file.max_spillover
            ));
        }
        let mut compiled = Vec::with_capacity(file.edges.len());
        for (idx, edge) in file.edges.iter().enumerate() {
            let Some(from_idx) = dials::index_of(&edge.from) else {
                return Err(format!(
                    "coupling edge #{idx} has unknown source dial '{}'",
                    edge.from
                ));
            };
            let Some(to_idx) = dials::index_of(&edge.to) else {
                return Err(format!(
                    "coupling edge #{idx} has unknown target dial '{}'",
                    edge.to
                ));
            };
            if from_idx == to_idx {
                return Err(format!(
                    "coupling edge #{idx} cannot self-couple dial '{}'",
                    edge.from
                ));
            }
            if !edge.weight.is_finite() || edge.weight.abs() > MAX_EDGE_WEIGHT {
                return Err(format!(
                    "coupling edge #{idx} ('{}'->'{}') weight {} exceeds +/-{MAX_EDGE_WEIGHT}",
                    edge.from, edge.to, edge.weight
                ));
            }
            if !edge.threshold.is_finite() || !(0.0..=1.0).contains(&edge.threshold) {
                return Err(format!(
                    "coupling edge #{idx} ('{}'->'{}') threshold {} out of 0..=1",
                    edge.from, edge.to, edge.threshold
                ));
            }
            compiled.push(CompiledEdge {
                from_idx,
                to_idx,
                weight: edge.weight,
                threshold: edge.threshold,
            });
        }
        Ok(CouplingMatrix {
            max_spillover: file.max_spillover,
            edges: file.edges,
            compiled,
        })
    }

    pub fn load_checked(dir: &Path) -> (Self, Vec<String>) {
        let path = dir.join("couplings.json");
        let mut warnings = Vec::new();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Self::empty(), warnings);
            }
            Err(e) => {
                warnings.push(format!(
                    "couplings.json unreadable ({}): {e} — couplings disabled",
                    path.display()
                ));
                return (Self::empty(), warnings);
            }
        };
        let parsed: CouplingFile = match serde_json::from_str(&text) {
            Ok(f) => f,
            Err(e) => {
                warnings.push(format!(
                    "couplings.json parse error ({}): {e} — couplings disabled",
                    path.display()
                ));
                return (Self::empty(), warnings);
            }
        };
        match Self::from_file_struct(parsed) {
            Ok(mat) => (mat, warnings),
            Err(e) => {
                warnings.push(format!(
                    "couplings.json validation failed ({}): {e} — couplings disabled",
                    path.display()
                ));
                (Self::empty(), warnings)
            }
        }
    }

    /// Compute bounded secondary spillover deltas for dials NOT explicitly present
    /// in `pushes`. Preserves authored chord ratios while allowing physical
    /// cross-dial interactions (e.g. release -> -tension, tension -> -calm).
    pub fn compute_spillover(&self, pushes: &HashMap<String, f64>) -> [f64; NUM_DIALS] {
        let mut out = [0.0f64; NUM_DIALS];
        if self.compiled.is_empty() || pushes.is_empty() || self.max_spillover <= 0.0 {
            return out;
        }

        let mut explicit = [0.0f64; NUM_DIALS];
        let mut has_explicit = [false; NUM_DIALS];
        for (name, &raw_p) in pushes {
            if let Some(idx) = dials::index_of(name) {
                if raw_p.is_finite() {
                    explicit[idx] = raw_p;
                    has_explicit[idx] = true;
                }
            }
        }

        for edge in &self.compiled {
            if !has_explicit[edge.from_idx] || has_explicit[edge.to_idx] {
                continue;
            }
            let src = explicit[edge.from_idx];
            if src > 0.0 && src >= edge.threshold {
                out[edge.to_idx] += src * edge.weight;
            }
        }

        let cap = self.max_spillover;
        for v in &mut out {
            if v.is_finite() {
                *v = v.clamp(-cap, cap);
                if v.abs() < 1e-9 {
                    *v = 0.0;
                }
            } else {
                *v = 0.0;
            }
        }
        out
    }

    /// Return a new push map combining explicit pushes with sparse spillover deltas.
    pub fn expand_pushes(&self, pushes: &HashMap<String, f64>) -> HashMap<String, f64> {
        let mut merged = pushes.clone();
        let spill = self.compute_spillover(pushes);
        for (idx, &delta) in spill.iter().enumerate() {
            if delta.abs() >= 1e-9 {
                merged.insert(NAMES[idx].to_string(), delta);
            }
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_couplings_json_loads_and_validates() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (mat, warnings) = CouplingMatrix::load_checked(dir);
        assert!(warnings.is_empty(), "unexpected warnings: {:?}", warnings);
        assert!(mat.len() >= 10, "expected sparse coupling edges");
    }

    #[test]
    fn spillover_applies_bounded_crosstalk_without_overwriting_explicit_dials() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (mat, _) = CouplingMatrix::load_checked(dir);

        let mut pushes = HashMap::new();
        pushes.insert("release".to_string(), 0.80);
        let expanded = mat.expand_pushes(&pushes);
        assert!(
            expanded.get("tension").copied().unwrap_or(0.0) < -0.15,
            "release must discharge tension via coupling: {:?}",
            expanded
        );
        assert!(
            expanded.get("calm").copied().unwrap_or(0.0) > 0.05,
            "release must gently lift calm via coupling: {:?}",
            expanded
        );

        // Explicit target dial must never be overwritten by spillover.
        pushes.insert("tension".to_string(), 0.40);
        let expanded2 = mat.expand_pushes(&pushes);
        assert!((expanded2["tension"] - 0.40).abs() < 1e-9);
    }

    #[test]
    fn rejects_invalid_self_loops_and_unknown_dials() {
        let bad = CouplingFile {
            max_spillover: 0.2,
            edges: vec![CouplingEdge {
                from: "tension".into(),
                to: "tension".into(),
                weight: 0.1,
                threshold: 0.1,
                note: String::new(),
            }],
        };
        assert!(CouplingMatrix::from_file_struct(bad).is_err());

        let bad_dial = CouplingFile {
            max_spillover: 0.2,
            edges: vec![CouplingEdge {
                from: "made_up_dial".into(),
                to: "calm".into(),
                weight: 0.1,
                threshold: 0.1,
                note: String::new(),
            }],
        };
        assert!(CouplingMatrix::from_file_struct(bad_dial).is_err());
    }
}
