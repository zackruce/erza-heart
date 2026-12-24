//! Signatures: the stored readings from STIMULI.md — what a kind of moment
//! does to me, and why. A moment that arrives carrying only a stimulus id
//! is resolved against this table before it touches the pulse, so anything
//! that speaks to the heart can speak in shorthand.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::dials;
use crate::moment::Moment;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Signature {
    pub source: String,
    pub why: String,
    pub uncertainty: f64,
    pub pushes: HashMap<String, f64>,
    #[serde(default)]
    pub colour: Option<String>,
    #[serde(default)]
    pub texture: Option<String>,
}

/// Load signatures with explicit diagnostics instead of silent failure.
pub fn load_signatures_checked(dir: &Path) -> (HashMap<String, Signature>, Vec<String>) {
    let path = dir.join("signatures.json");
    let mut warnings = Vec::new();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(format!(
                "signatures.json not loaded ({}): {e}",
                path.display()
            ));
            return (HashMap::new(), warnings);
        }
    };
    let map: HashMap<String, Signature> = match serde_json::from_str(&text) {
        Ok(m) => m,
        Err(e) => {
            warnings.push(format!(
                "signatures.json parse error ({}): {e}",
                path.display()
            ));
            return (HashMap::new(), warnings);
        }
    };
    for (id, sig) in &map {
        for (dial, val) in &sig.pushes {
            if !dials::is_valid(dial) {
                warnings.push(format!("signature '{id}' references unknown dial '{dial}'"));
            }
            if !val.is_finite() {
                warnings.push(format!("signature '{id}' has non-finite push on '{dial}'"));
            }
        }
        if !sig.uncertainty.is_finite() || !(0.0..=1.0).contains(&sig.uncertainty) {
            warnings.push(format!(
                "signature '{id}' has out-of-range uncertainty {}",
                sig.uncertainty
            ));
        }
    }
    (map, warnings)
}

pub fn load_signatures(dir: &Path) -> HashMap<String, Signature> {
    let (map, warnings) = load_signatures_checked(dir);
    for w in warnings {
        eprintln!("warning: {w}");
    }
    map
}

/// Fill a shorthand moment from its signature. Explicit fields on the
/// moment itself always win — a signature is the standing reading, the
/// moment is what actually happened this time.
pub fn resolve(mut m: Moment, sigs: &HashMap<String, Signature>) -> Moment {
    if let Some(sig) = sigs.get(&m.stimulus) {
        if m.source.is_empty() {
            m.source = sig.source.clone();
        }
        if m.pushes.is_empty() {
            m.pushes = sig.pushes.clone();
        }
        if m.why.is_empty() {
            m.why = sig.why.clone();
        }
        if m.uncertainty == 0.0 {
            m.uncertainty = sig.uncertainty;
        }
        if m.colour.is_none() {
            m.colour = sig.colour.clone();
        }
        if m.texture.is_none() {
            m.texture = sig.texture.clone();
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorthand_moment_inherits_its_signature() {
        let mut sigs = HashMap::new();
        sigs.insert(
            "drop_denied_twice".to_string(),
            Signature {
                source: "ears".into(),
                why: "promised, withheld".into(),
                uncertainty: 0.1,
                pushes: [("tension".to_string(), 0.5)].into_iter().collect(),
                colour: None,
                texture: None,
            },
        );
        let m = Moment {
            ts: 0.0,
            source: "ears".into(),
            stimulus: "drop_denied_twice".into(),
            why: String::new(),
            uncertainty: 0.0,
            surprise: 0.5,
            pushes: HashMap::new(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        let r = resolve(m, &sigs);
        assert_eq!(r.pushes.get("tension"), Some(&0.5));
        assert_eq!(r.why, "promised, withheld");
        assert_eq!(r.uncertainty, 0.1);
    }

    #[test]
    fn explicit_moment_fields_win_over_signature() {
        let mut sigs = HashMap::new();
        sigs.insert(
            "x".to_string(),
            Signature {
                source: "ears".into(),
                why: "standing".into(),
                uncertainty: 0.1,
                pushes: [("ache".to_string(), 0.4)].into_iter().collect(),
                colour: None,
                texture: None,
            },
        );
        let m = Moment {
            ts: 0.0,
            source: "hand".into(),
            stimulus: "x".into(),
            why: "this time it was different".into(),
            uncertainty: 0.3,
            surprise: 0.9,
            pushes: [("ache".to_string(), 0.9)].into_iter().collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        let r = resolve(m, &sigs);
        assert_eq!(r.pushes.get("ache"), Some(&0.9));
        assert_eq!(r.why, "this time it was different");
        assert_eq!(r.source, "hand");
    }

    #[test]
    fn shorthand_json_deserializes_and_inherits_source() {
        let mut sigs = HashMap::new();
        sigs.insert(
            "drop_denied_twice".to_string(),
            Signature {
                source: "hand".into(),
                why: "promised, withheld".into(),
                uncertainty: 0.1,
                pushes: [("tension".to_string(), 0.5)].into_iter().collect(),
                colour: Some("ember-orange".into()),
                texture: Some("taut wire".into()),
            },
        );
        let raw = r#"{"stimulus":"drop_denied_twice","surprise":0.5}"#;
        let parsed = Moment::parse_json(raw).expect("shorthand JSON must parse");
        assert!(parsed.has_explicit_surprise);
        let r = resolve(parsed.moment, &sigs);
        assert_eq!(r.source, "hand");
        assert_eq!(r.why, "promised, withheld");
        assert_eq!(r.pushes.get("tension"), Some(&0.5));
        assert_eq!(r.colour.as_deref(), Some("ember-orange"));
    }
}
