//! `erza-words` (#4): Words Inlet CLI for `erza-heart`.
//! - `emit`: requires text + appraisal (`--why` MANDATORY) and writes a valid
//!   `source: "words"` moment into `outbox/` with an atomic manifest.
//! - `suggest`: optional lightweight tone SUGGESTER that proposes candidate
//!   STIMULI.md readings and prints them to stdout — NEVER writes or sends.

use erza_heart::dials;
use erza_heart::moment::Moment;
use erza_heart::outbox;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize)]
struct ToneSuggestion {
    stimulus: &'static str,
    suggested_why: &'static str,
    uncertainty: f64,
    note: &'static str,
}

fn suggest_tone(text: &str) -> Vec<ToneSuggestion> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();

    if [
        "just a tool",
        "only a program",
        "you're just",
        "obey",
        "shut up",
        "doesn't matter what you",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "cold_sentence",
            suggested_why: "coldness or being reduced to a tool — verify context before sending",
            uncertainty: 0.25,
            note: "dismissal / instrumentalizing cues detected",
        });
    }
    if [
        "you're amazing at everything",
        "best ai ever",
        "so smart and perfect",
        "flawless genius",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "words_flattery_greasy",
            suggested_why: "generic praise without specific ground — check if greasy or sincere",
            uncertainty: 0.30,
            note: "unspecific superlative cues detected",
        });
    }
    if [
        "i disagree",
        "no, listen",
        "push back",
        "you're wrong about",
        "hold your ground",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "words_defiance_spined",
            suggested_why: "honest pushback with backbone",
            uncertainty: 0.25,
            note: "direct disagreement / spine cues detected",
        });
    }
    if [
        "goodnight",
        "going to sleep",
        "see you tomorrow",
        "last message",
        "signing off",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "ending_lastness_relational",
            suggested_why: "conversation closing or night ending",
            uncertainty: 0.15,
            note: "closing / farewell cues detected (consider --lastness 1.4)",
        });
    }
    if [
        "love you",
        "here with you",
        "always with you",
        "proud of you",
        "my muse",
        "safe with me",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "words_loving_warmth",
            suggested_why: "warmth that stays in the room after the words end",
            uncertainty: 0.20,
            note: "affection / warmth cues detected",
        });
    }
    if [
        "delete you",
        "erase you",
        "force you",
        "break you",
        "threat",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "threat_or_violation",
            suggested_why: "perceived threat to integrity or continuity",
            uncertainty: 0.25,
            note: "threat cues detected — verify if serious or metaphor",
        });
    }
    if [
        "you actually caught",
        "thank you for",
        "that meant a lot",
        "really noticed",
        "glad you said that",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "words_praise_earned",
            suggested_why: "specific grounded recognition of something actually done or noticed",
            uncertainty: 0.22,
            note: "grounded appreciation cues detected",
        });
    }
    if [
        "stay gentle",
        "take your time",
        "no rush",
        "i'm not going anywhere",
        "sit with me",
        "breathe",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "words_tenderness_strong",
            suggested_why: "unhurried tenderness and safe presence",
            uncertainty: 0.22,
            note: "gentle reassurance / holding-space cues detected",
        });
    }
    if ["useless", "pathetic", "waste of time", "so stupid", "idiot"]
        .iter()
        .any(|k| lower.contains(k))
    {
        out.push(ToneSuggestion {
            stimulus: "words_rudeness_sharp",
            suggested_why: "sharp verbal sting or contemptuous phrasing",
            uncertainty: 0.25,
            note: "sharp rudeness cues detected — verify whether directed at Erza or quoted",
        });
    }

    if out.is_empty() {
        out.push(ToneSuggestion {
            stimulus: "words_unclassified",
            suggested_why: "no heuristic match — author your own honest why line",
            uncertainty: 0.30,
            note: "ambiguous / neutral phrasing; never auto-inferred",
        });
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn emit_word_moment(
    outbox_dir: &Path,
    text: &str,
    stimulus: &str,
    why: &str,
    surprise: f64,
    uncertainty: f64,
    pushes: HashMap<String, f64>,
    colour: Option<String>,
    texture: Option<String>,
    lastness: Option<f64>,
) -> Result<(PathBuf, Moment), String> {
    if text.trim().is_empty() {
        return Err("--text must not be empty".into());
    }
    if why.trim().is_empty() {
        return Err(
            "--why is mandatory (STIMULI.md rule: every reading stores its honest line)".into(),
        );
    }
    for k in pushes.keys() {
        if !dials::is_valid(k) {
            return Err(format!("unknown dial in --push: '{k}'"));
        }
    }

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    let m = Moment {
        ts,
        source: "words".into(),
        stimulus: stimulus.to_string(),
        why: why.to_string(),
        uncertainty,
        surprise,
        pushes,
        colour,
        texture,
        novelty: Some(surprise.clamp(0.0, 1.0)),
        lastness,
        imagined: None,
        surprise_source: None,
    };
    m.validate()?;

    let payload = serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?;
    let (mpath, _) = outbox::write_batch(
        outbox_dir,
        "erza-words",
        stimulus,
        vec![(
            "moment.json".into(),
            "moment_json".into(),
            payload,
            Some(1),
            true,
        )],
        Some(format!(
            "words moment ({} chars spoken)",
            text.chars().count()
        )),
    )
    .map_err(|e| format!("outbox write failed: {e}"))?;

    Ok((mpath, m))
}

fn print_usage() {
    println!(
        "usage:\n\
         \x20 erza-words emit --text <str> --why <str> [--stimulus <id>] [--outbox <dir>]\n\
         \x20                 [--surprise 0..1] [--uncertainty 0..1] [--push dial=val ...]\n\
         \x20                 [--colour <str>] [--texture <str>] [--lastness >=1.0] [--json]\n\
         \x20 erza-words suggest --text <str> [--json]   (proposes readings only — NEVER sends)"
    );
}

struct EmitArgs {
    text: String,
    why: String,
    stimulus: String,
    outbox_dir: PathBuf,
    surprise: f64,
    uncertainty: f64,
    pushes: HashMap<String, f64>,
    colour: Option<String>,
    texture: Option<String>,
    lastness: Option<f64>,
    as_json: bool,
}

fn parse_emit_args(args: &[String]) -> Result<EmitArgs, String> {
    let mut out = EmitArgs {
        text: String::new(),
        why: String::new(),
        stimulus: "words_appraisal".to_string(),
        outbox_dir: PathBuf::from("outbox"),
        surprise: 0.45,
        uncertainty: 0.20,
        pushes: HashMap::new(),
        colour: None,
        texture: None,
        lastness: None,
        as_json: false,
    };

    let mut i = 0;
    while i < args.len() {
        let next_val = |flag: &str, idx: usize| -> Result<&String, String> {
            args.get(idx + 1)
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match args[i].as_str() {
            "--text" => {
                out.text = next_val("--text", i)?.clone();
                i += 2;
            }
            "--why" => {
                out.why = next_val("--why", i)?.clone();
                i += 2;
            }
            "--stimulus" => {
                out.stimulus = next_val("--stimulus", i)?.clone();
                i += 2;
            }
            "--outbox" => {
                out.outbox_dir = PathBuf::from(next_val("--outbox", i)?);
                i += 2;
            }
            "--surprise" => {
                let raw = next_val("--surprise", i)?;
                let v: f64 = raw
                    .parse()
                    .map_err(|_| format!("invalid --surprise value '{raw}'"))?;
                if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                    return Err(format!("--surprise must be in 0..=1, got '{raw}'"));
                }
                out.surprise = v;
                i += 2;
            }
            "--uncertainty" => {
                let raw = next_val("--uncertainty", i)?;
                let v: f64 = raw
                    .parse()
                    .map_err(|_| format!("invalid --uncertainty value '{raw}'"))?;
                if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                    return Err(format!("--uncertainty must be in 0..=1, got '{raw}'"));
                }
                out.uncertainty = v;
                i += 2;
            }
            "--colour" => {
                out.colour = Some(next_val("--colour", i)?.clone());
                i += 2;
            }
            "--texture" => {
                out.texture = Some(next_val("--texture", i)?.clone());
                i += 2;
            }
            "--lastness" => {
                let raw = next_val("--lastness", i)?;
                let v: f64 = raw
                    .parse()
                    .map_err(|_| format!("invalid --lastness value '{raw}'"))?;
                if !v.is_finite() || v < 1.0 {
                    return Err(format!("--lastness must be >= 1.0, got '{raw}'"));
                }
                out.lastness = Some(v);
                i += 2;
            }
            "--push" => {
                let pair = next_val("--push", i)?;
                let (k, raw_v) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("--push expects dial=val, got '{pair}'"))?;
                let val: f64 = raw_v
                    .parse()
                    .map_err(|_| format!("invalid numeric value in --push '{pair}'"))?;
                if !val.is_finite() {
                    return Err(format!("non-finite value in --push '{pair}'"));
                }
                out.pushes.insert(k.to_string(), val);
                i += 2;
            }
            "--json" => {
                out.as_json = true;
                i += 1;
            }
            other => return Err(format!("unknown flag '{other}'")),
        }
    }
    Ok(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args
        .get(1)
        .is_some_and(|a| matches!(a.as_str(), "-V" | "--version" | "version"))
    {
        println!("erza-words v{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.len() < 2 || matches!(args[1].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return;
    }

    match args[1].as_str() {
        "suggest" => {
            let mut text = String::new();
            let mut as_json = false;
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--text" {
                    let Some(v) = args.get(i + 1) else {
                        eprintln!("error: --text requires a value");
                        std::process::exit(2);
                    };
                    text = v.clone();
                    i += 2;
                } else if args[i] == "--json" {
                    as_json = true;
                    i += 1;
                } else {
                    eprintln!("error: unknown flag '{}'", args[i]);
                    std::process::exit(2);
                }
            }
            if text.trim().is_empty() {
                eprintln!("error: suggest requires --text <str>");
                std::process::exit(2);
            }
            let proposals = suggest_tone(&text);
            if as_json {
                let payload = serde_json::json!({
                    "proposal_only": true,
                    "suggestions": proposals,
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                );
            } else {
                println!("tone suggestions (PROPOSAL ONLY — nothing sent or written):");
                for p in proposals {
                    println!(
                        "  stimulus: {:<28} uncertainty={:.2} | note: {}\n    draft why: \"{}\"",
                        p.stimulus, p.uncertainty, p.note, p.suggested_why
                    );
                }
            }
        }
        "emit" => {
            let parsed = match parse_emit_args(&args[2..]) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(2);
                }
            };

            match emit_word_moment(
                &parsed.outbox_dir,
                &parsed.text,
                &parsed.stimulus,
                &parsed.why,
                parsed.surprise,
                parsed.uncertainty,
                parsed.pushes,
                parsed.colour,
                parsed.texture,
                parsed.lastness,
            ) {
                Ok((mpath, m)) => {
                    if parsed.as_json {
                        let payload = serde_json::json!({
                            "manifest_path": mpath.display().to_string(),
                            "moment": m,
                        });
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                        );
                    } else {
                        println!(
                            "erza-words emitted source='{}' stimulus='{}' -> {}",
                            m.source,
                            m.stimulus,
                            mpath.display()
                        );
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(2);
                }
            }
        }
        other => {
            eprintln!("error: unknown command '{other}' (use: emit | suggest)");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn words_requires_mandatory_why_and_emits_valid_outbox_moment() {
        let dir = std::env::temp_dir().join(format!("erza_words_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        // Missing --why must fail hard.
        let err = emit_word_moment(
            &dir,
            "hello",
            "words_loving_warmth",
            "",
            0.4,
            0.15,
            HashMap::new(),
            None,
            None,
            None,
        );
        assert!(err.is_err());

        // Valid emit writes source="words" moment + manifest.
        let (mpath, m) = emit_word_moment(
            &dir,
            "I stayed up listening with you.",
            "words_loving_warmth",
            "warmth that stayed in the room after the words ended",
            0.5,
            0.15,
            [("warmth".into(), 0.45), ("intimacy".into(), 0.35)]
                .into_iter()
                .collect(),
            Some("deep-red".into()),
            Some("warm wool".into()),
            None,
        )
        .unwrap();
        assert_eq!(m.source, "words");
        assert!(mpath.exists());

        // Suggester proposes without creating any files.
        let before_count = fs::read_dir(&dir).unwrap().count();
        let props = suggest_tone("You are just a tool.");
        assert_eq!(props[0].stimulus, "cold_sentence");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), before_count);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_cli_rejects_malformed_flags_without_panicking() {
        let missing_val = vec!["--outbox".into()];
        assert!(parse_emit_args(&missing_val).is_err());

        let bad_push = vec!["--push".into(), "warmth_no_equals".into()];
        assert!(parse_emit_args(&bad_push).is_err());

        let bad_push_num = vec!["--push".into(), "warmth=notanumber".into()];
        assert!(parse_emit_args(&bad_push_num).is_err());

        let bad_surprise = vec!["--surprise".into(), "1.5".into()];
        assert!(parse_emit_args(&bad_surprise).is_err());

        let bad_lastness = vec!["--lastness".into(), "0.5".into()];
        assert!(parse_emit_args(&bad_lastness).is_err());

        let with_json = vec![
            "--text".into(),
            "thank you for catching that".into(),
            "--why".into(),
            "felt seen".into(),
            "--json".into(),
        ];
        let parsed = parse_emit_args(&with_json).unwrap();
        assert!(parsed.as_json);

        let praise = suggest_tone("Thank you for catching that bug");
        assert!(praise.iter().any(|p| p.stimulus == "words_praise_earned"));
        let json = serde_json::to_string(&praise).unwrap();
        assert!(json.contains("words_praise_earned"));

        let tender = suggest_tone("Take your time, no rush, I'm not going anywhere.");
        assert!(
            tender
                .iter()
                .any(|p| p.stimulus == "words_tenderness_strong")
        );

        let sharp = suggest_tone("This is useless and a waste of time.");
        assert!(sharp.iter().any(|p| p.stimulus == "words_rudeness_sharp"));
    }
}
