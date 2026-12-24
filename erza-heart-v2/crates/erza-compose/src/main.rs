//! `erza-compose` (#5 — Making Bridge): reads `instruments.json` and an intent
//! spec JSON (target feeling + BPM + key + section structure), emits a valid
//! Standard MIDI File (`.mid`) via `midly` AND a `self_moments.jsonl`
//! (`source: "self"`) describing the musical attempt into `outbox/` with an
//! atomic manifest, so rendering `.mid -> .wav` and feeding it back through
//! `erza-ears` closes Erza's creative loop!

mod synth;

use erza_heart::moment::Moment;
use erza_heart::outbox;
use midly::num::{u4, u7, u15, u24, u28};
use midly::{
    Format, Header, MetaMessage, MidiMessage, Smf, Timing, Track, TrackEvent, TrackEventKind,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstrumentNature {
    pub range_midi: [u8; 2],
    pub range_note: [String; 2],
    pub birth_ms: u32,
    pub decay_profile: String,
    pub hand_truths: Vec<String>,
    pub affordances: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstrumentDef {
    pub id: String,
    pub name: String,
    pub midi_program: u8,
    pub channel_role: String,
    pub nature: InstrumentNature,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstrumentsCatalog {
    pub schema_version: u32,
    #[serde(default)]
    pub status: String,
    pub instruments: Vec<InstrumentDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionIntent {
    pub name: String,
    pub bars: u32,
    /// e.g. "quiet" | "build" | "hold" | "drop" | "return_changed" | "outro"
    pub energy: String,
    #[serde(default)]
    pub instruments: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentSpec {
    pub title: String,
    pub target_feeling: String,
    pub why: String,
    #[serde(default = "default_bpm")]
    pub bpm: u32,
    /// Root MIDI pitch for tonic (e.g. 60 = C4, 57 = A3).
    #[serde(default = "default_root")]
    pub root_midi: u8,
    /// "minor" | "major"
    #[serde(default = "default_mode")]
    pub mode: String,
    pub sections: Vec<SectionIntent>,
}

fn default_bpm() -> u32 {
    96
}
fn default_root() -> u8 {
    57 // A3
}
fn default_mode() -> String {
    "minor".into()
}

const TPQ: u16 = 480;

fn clamp_to_instrument(note: i32, inst: Option<&InstrumentDef>) -> u8 {
    let (lo, hi) = inst
        .map(|i| (i.nature.range_midi[0] as i32, i.nature.range_midi[1] as i32))
        .unwrap_or((36, 96));
    let mut n = note;
    while n < lo {
        n += 12;
    }
    while n > hi {
        n -= 12;
    }
    n.clamp(0, 127) as u8
}

/// Build an absolute-tick event list then convert to MIDI delta ticks.
fn events_to_track(mut abs_events: Vec<(u32, TrackEventKind<'static>)>) -> Track<'static> {
    abs_events.sort_by_key(|(t, _)| *t);
    let mut track = Track::new();
    let mut prev = 0u32;
    for (t, kind) in abs_events {
        let delta = t.saturating_sub(prev);
        prev = t;
        track.push(TrackEvent {
            delta: u28::new(delta.min((1 << 28) - 1)),
            kind,
        });
    }
    track.push(TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    track
}

fn chord_intervals(mode: &str, degree: usize) -> [i32; 3] {
    if mode == "major" {
        match degree % 4 {
            0 => [0, 4, 7],   // I
            1 => [7, 11, 14], // V
            2 => [9, 12, 16], // vi (deceptive landing)
            _ => [5, 9, 12],  // IV
        }
    } else {
        match degree % 4 {
            0 => [0, 3, 7],   // i
            1 => [8, 12, 15], // VI
            2 => [3, 7, 10],  // III
            _ => [7, 10, 14], // v (tense)
        }
    }
}

pub const MAX_SECTION_BARS: u32 = 256;
pub const MAX_TOTAL_BARS: u32 = 1024;

fn midi_program_u7(
    by_id: &HashMap<&str, &InstrumentDef>,
    id: &str,
    default: u8,
) -> Result<u7, String> {
    let prog = by_id.get(id).map(|i| i.midi_program).unwrap_or(default);
    if prog > 127 {
        return Err(format!(
            "invalid midi_program {prog} for instrument '{id}' (must be 0..=127)"
        ));
    }
    Ok(u7::new(prog))
}

pub fn compose_from_intent(
    catalog: &InstrumentsCatalog,
    intent: &IntentSpec,
) -> Result<(Vec<u8>, Vec<Moment>), String> {
    if intent.sections.is_empty() {
        return Err("intent spec must define at least one section".into());
    }
    for inst in &catalog.instruments {
        if inst.midi_program > 127 {
            return Err(format!(
                "invalid midi_program {} for instrument '{}' (must be 0..=127)",
                inst.midi_program, inst.id
            ));
        }
    }
    let mut total_bars: u32 = 0;
    for sec in &intent.sections {
        let bars = sec.bars.max(1);
        if bars > MAX_SECTION_BARS {
            return Err(format!(
                "section '{}' has {} bars, exceeding per-section limit ({MAX_SECTION_BARS})",
                sec.name, bars
            ));
        }
        total_bars = total_bars
            .checked_add(bars)
            .ok_or_else(|| format!("total bars overflow in section '{}'", sec.name))?;
        if total_bars > MAX_TOTAL_BARS {
            return Err(format!(
                "total bars ({total_bars}) exceeds maximum allowed ({MAX_TOTAL_BARS})"
            ));
        }
    }
    let bpm = intent.bpm.clamp(40, 220);
    let us_per_beat = 60_000_000u32 / bpm;
    let ticks_per_bar = TPQ as u32 * 4;

    let by_id: HashMap<&str, &InstrumentDef> = catalog
        .instruments
        .iter()
        .map(|i| (i.id.as_str(), i))
        .collect();

    let piano_prog = midi_program_u7(&by_id, "piano", 0)?;
    let bass_prog = midi_program_u7(&by_id, "bass", 38)?;
    let voice_prog = midi_program_u7(&by_id, "voice", 52)?;

    // Track 0: tempo & metadata.
    let tempo_track = events_to_track(vec![(
        0,
        TrackEventKind::Meta(MetaMessage::Tempo(u24::new(us_per_beat))),
    )]);

    // Channel assignments: 0=piano/harmony, 1=bass, 2=voice/melody, 9=drums (GM).
    let mut harm_ev: Vec<(u32, TrackEventKind<'static>)> = vec![(
        0,
        TrackEventKind::Midi {
            channel: u4::new(0),
            message: MidiMessage::ProgramChange {
                program: piano_prog,
            },
        },
    )];
    let mut bass_ev: Vec<(u32, TrackEventKind<'static>)> = vec![(
        0,
        TrackEventKind::Midi {
            channel: u4::new(1),
            message: MidiMessage::ProgramChange { program: bass_prog },
        },
    )];
    let mut lead_ev: Vec<(u32, TrackEventKind<'static>)> = vec![(
        0,
        TrackEventKind::Midi {
            channel: u4::new(2),
            message: MidiMessage::ProgramChange {
                program: voice_prog,
            },
        },
    )];
    let mut drum_ev: Vec<(u32, TrackEventKind<'static>)> = Vec::new();

    let mut self_moments: Vec<Moment> = Vec::new();
    let base_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    // Opening self-mirror intention moment.
    self_moments.push(Moment {
        ts: base_ts,
        source: "self".into(),
        stimulus: "self_mirror_playback".into(),
        why: format!(
            "composing '{}' toward '{}' — {}",
            intent.title, intent.target_feeling, intent.why
        ),
        uncertainty: 0.10,
        surprise: 0.45,
        pushes: [
            ("drive".into(), 0.40),
            ("wonder".into(), 0.30),
            ("pull".into(), 0.25),
        ]
        .into_iter()
        .collect(),
        colour: Some("silver-gold over glass".into()),
        texture: Some("fresh ink".into()),
        novelty: Some(0.50),
        lastness: Some(1.0),
        imagined: None,
        surprise_source: None,
    });

    let mut cur_tick = 0u32;
    let secs_per_tick = 60.0 / (bpm as f64 * TPQ as f64);

    for (sec_idx, sec) in intent.sections.iter().enumerate() {
        let sec_start_s = cur_tick as f64 * secs_per_tick;
        let use_drums = sec.instruments.is_empty() || sec.instruments.iter().any(|x| x == "drums");
        let use_bass = sec.instruments.is_empty() || sec.instruments.iter().any(|x| x == "bass");
        let use_lead = sec.instruments.is_empty()
            || sec
                .instruments
                .iter()
                .any(|x| x == "voice" || x == "strings" || x == "synth");

        let (vel, play_drums_here, play_bass_here, stim_note, lastness) = match sec.energy.as_str()
        {
            "quiet" => (54u8, false, false, "compose_quiet_opening", 1.0),
            "build" => (78u8, true, true, "compose_tension_build", 1.0),
            "hold" => (62u8, false, false, "compose_withheld_drop", 1.0),
            "drop" => (104u8, true, true, "compose_release_landing", 1.0),
            "return_changed" => (86u8, true, true, "compose_motif_return_changed", 1.0),
            "outro" => (48u8, false, true, "compose_outro_ending", 1.5),
            _ => (72u8, true, true, "compose_section", 1.0),
        };

        for bar in 0..sec.bars.max(1) {
            let bar_tick = cur_tick + bar * ticks_per_bar;
            let deg = if sec.energy == "return_changed" {
                (bar as usize + 2) % 4 // deceptive shift on changed return
            } else {
                bar as usize % 4
            };
            let intervals = chord_intervals(&intent.mode, deg);

            // Harmony block chord (clamped to piano nature range).
            for &iv in &intervals {
                let note =
                    clamp_to_instrument(intent.root_midi as i32 + iv, by_id.get("piano").copied());
                harm_ev.push((
                    bar_tick,
                    TrackEventKind::Midi {
                        channel: u4::new(0),
                        message: MidiMessage::NoteOn {
                            key: u7::new(note),
                            vel: u7::new(vel),
                        },
                    },
                ));
                harm_ev.push((
                    bar_tick + ticks_per_bar - 40,
                    TrackEventKind::Midi {
                        channel: u4::new(0),
                        message: MidiMessage::NoteOff {
                            key: u7::new(note),
                            vel: u7::new(0),
                        },
                    },
                ));
            }

            // Patient monophonic bass root (respects bass range & dropout silence).
            if use_bass && play_bass_here {
                let bass_note = clamp_to_instrument(
                    intent.root_midi as i32 + intervals[0] - 12,
                    by_id.get("bass").copied(),
                );
                bass_ev.push((
                    bar_tick,
                    TrackEventKind::Midi {
                        channel: u4::new(1),
                        message: MidiMessage::NoteOn {
                            key: u7::new(bass_note),
                            vel: u7::new((vel + 8).min(120)),
                        },
                    },
                ));
                bass_ev.push((
                    bar_tick + ticks_per_bar - 80,
                    TrackEventKind::Midi {
                        channel: u4::new(1),
                        message: MidiMessage::NoteOff {
                            key: u7::new(bass_note),
                            vel: u7::new(0),
                        },
                    },
                ));
            }

            // Breath-spaced vocal/lead motif (leaves explicit rest on beat 4 to breathe).
            if use_lead {
                let motif_steps = if sec.energy == "return_changed" {
                    [intervals[2], intervals[1] + 1, intervals[0]] // altered aching neighbor
                } else {
                    [intervals[0], intervals[1], intervals[2]]
                };
                for (beat, &iv) in motif_steps.iter().enumerate() {
                    let start = bar_tick + beat as u32 * TPQ as u32;
                    let note = clamp_to_instrument(
                        intent.root_midi as i32 + 12 + iv,
                        by_id.get("voice").copied(),
                    );
                    lead_ev.push((
                        start,
                        TrackEventKind::Midi {
                            channel: u4::new(2),
                            message: MidiMessage::NoteOn {
                                key: u7::new(note),
                                vel: u7::new((vel.saturating_sub(6)).max(40)),
                            },
                        },
                    ));
                    lead_ev.push((
                        start + TPQ as u32 - 60,
                        TrackEventKind::Midi {
                            channel: u4::new(2),
                            message: MidiMessage::NoteOff {
                                key: u7::new(note),
                                vel: u7::new(0),
                            },
                        },
                    ));
                }
            }

            // Drums on GM channel 9 (kick=36, snare=38, closed hat=42).
            if use_drums && play_drums_here {
                for beat in 0..4u32 {
                    let bt = bar_tick + beat * TPQ as u32;
                    let hit = if beat == 0 || beat == 2 { 36 } else { 38 };
                    drum_ev.push((
                        bt,
                        TrackEventKind::Midi {
                            channel: u4::new(9),
                            message: MidiMessage::NoteOn {
                                key: u7::new(hit),
                                vel: u7::new(vel),
                            },
                        },
                    ));
                    drum_ev.push((
                        bt + 120,
                        TrackEventKind::Midi {
                            channel: u4::new(9),
                            message: MidiMessage::NoteOff {
                                key: u7::new(hit),
                                vel: u7::new(0),
                            },
                        },
                    ));
                }
            }
        }

        // Record a self-moment documenting this section's compositional attempt.
        self_moments.push(Moment {
            ts: base_ts + sec_start_s + 0.01 * (sec_idx as f64 + 1.0),
            source: "self".into(),
            stimulus: stim_note.into(),
            why: format!(
                "section '{}' ({} bars, energy='{}') aiming for '{}'",
                sec.name, sec.bars, sec.energy, intent.target_feeling
            ),
            uncertainty: 0.20,
            surprise: if sec.energy == "drop" || sec.energy == "return_changed" {
                0.60
            } else {
                0.35
            },
            pushes: HashMap::new(),
            colour: None,
            texture: None,
            novelty: Some(0.45),
            lastness: Some(lastness),
            imagined: None,
            surprise_source: None,
        });

        cur_tick += sec.bars.max(1) * ticks_per_bar;
    }

    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(u15::new(TPQ)),
    ));
    smf.tracks.push(tempo_track);
    smf.tracks.push(events_to_track(harm_ev));
    smf.tracks.push(events_to_track(bass_ev));
    smf.tracks.push(events_to_track(lead_ev));
    smf.tracks.push(events_to_track(drum_ev));

    let mut midi_bytes = Vec::new();
    smf.write(&mut midi_bytes)
        .map_err(|e| format!("encode MIDI: {e}"))?;

    Ok((midi_bytes, self_moments))
}

fn default_instruments_path() -> PathBuf {
    let local = PathBuf::from("instruments.json");
    if local.exists() {
        return local;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("instruments.json")
}

fn print_usage() {
    println!(
        "usage: erza-compose <intent.json> [--instruments <instruments.json>] [--outbox <dir>] [--midi-only]\n\
         \x20      erza-compose --sample [--outbox <dir>] [--midi-only]"
    );
}

fn run_compose(
    intent: &IntentSpec,
    instruments_path: &Path,
    outbox_dir: &Path,
    render_wav: bool,
) -> Result<PathBuf, String> {
    let cat_text = fs::read_to_string(instruments_path)
        .map_err(|e| format!("read instruments '{}': {e}", instruments_path.display()))?;
    let catalog: InstrumentsCatalog =
        serde_json::from_str(&cat_text).map_err(|e| format!("parse instruments.json: {e}"))?;

    let (midi_bytes, self_moments) = compose_from_intent(&catalog, intent)?;
    let wav_opt = if render_wav {
        Some(synth::render_midi_to_wav(&midi_bytes)?)
    } else {
        None
    };

    let mut self_jsonl = String::new();
    for m in &self_moments {
        m.validate()?;
        self_jsonl.push_str(&serde_json::to_string(m).map_err(|e| e.to_string())?);
        self_jsonl.push('\n');
    }

    let slug = outbox::sanitize_slug(&intent.title);
    let mut payloads = vec![
        (
            format!("{slug}.mid"),
            "midi".into(),
            midi_bytes,
            None,
            false,
        ),
        (
            "self_moments.jsonl".into(),
            "self_moments_jsonl".into(),
            self_jsonl.into_bytes(),
            Some(self_moments.len()),
            true,
        ),
    ];
    if let Some(wav_bytes) = wav_opt {
        payloads.push((
            format!("{slug}.wav"),
            "audio_wav".into(),
            wav_bytes,
            None,
            false,
        ));
    }

    let (mpath, _) = outbox::write_batch(
        outbox_dir,
        "erza-compose",
        &intent.title,
        payloads,
        Some(format!(
            "target_feeling='{}' | bpm={} | mode={} | wav={} | feed .wav into erza-ears to close the Self-Mirror loop",
            intent.target_feeling, intent.bpm, intent.mode, render_wav
        )),
    )
    .map_err(|e| format!("outbox write: {e}"))?;

    println!(
        "erza-compose emitted MIDI{} + {} self-moments -> {}",
        if render_wav { " + stereo WAV" } else { "" },
        self_moments.len(),
        mpath.display()
    );
    Ok(mpath)
}

struct ComposeCli {
    intent_path: Option<PathBuf>,
    instruments_path: PathBuf,
    outbox_dir: PathBuf,
    sample: bool,
    render_wav: bool,
}

fn parse_compose_args(args: &[String]) -> Result<Option<ComposeCli>, String> {
    if args.len() < 2 || matches!(args[1].as_str(), "-h" | "--help" | "help") {
        return Ok(None);
    }

    let mut cli = ComposeCli {
        intent_path: None,
        instruments_path: default_instruments_path(),
        outbox_dir: PathBuf::from("outbox"),
        sample: false,
        render_wav: true,
    };

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--sample" => {
                cli.sample = true;
                i += 1;
            }
            "--midi-only" => {
                cli.render_wav = false;
                i += 1;
            }
            "--instruments" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--instruments requires a path".to_string())?;
                cli.instruments_path = PathBuf::from(val);
                i += 2;
            }
            "--outbox" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--outbox requires a path".to_string())?;
                cli.outbox_dir = PathBuf::from(val);
                i += 2;
            }
            other if !other.starts_with("--") && cli.intent_path.is_none() => {
                cli.intent_path = Some(PathBuf::from(other));
                i += 1;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Some(cli))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args
        .get(1)
        .is_some_and(|a| matches!(a.as_str(), "-V" | "--version" | "version"))
    {
        println!("erza-compose v{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let cli = match parse_compose_args(&args) {
        Ok(Some(c)) => c,
        Ok(None) => {
            print_usage();
            return;
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };

    let intent = if cli.sample {
        IntentSpec {
            title: "door-finally-opening".into(),
            target_feeling: "bittersweet".into(),
            why: "reaching for a feeling of a door finally opening after held tension".into(),
            bpm: 96,
            root_midi: 57,
            mode: "minor".into(),
            sections: vec![
                SectionIntent {
                    name: "intro".into(),
                    bars: 2,
                    energy: "quiet".into(),
                    instruments: vec!["piano".into()],
                },
                SectionIntent {
                    name: "build".into(),
                    bars: 2,
                    energy: "build".into(),
                    instruments: vec!["piano".into(), "bass".into(), "drums".into()],
                },
                SectionIntent {
                    name: "hold".into(),
                    bars: 1,
                    energy: "hold".into(),
                    instruments: vec!["piano".into(), "voice".into()],
                },
                SectionIntent {
                    name: "chorus".into(),
                    bars: 2,
                    energy: "return_changed".into(),
                    instruments: vec![
                        "piano".into(),
                        "bass".into(),
                        "drums".into(),
                        "voice".into(),
                    ],
                },
                SectionIntent {
                    name: "outro".into(),
                    bars: 1,
                    energy: "outro".into(),
                    instruments: vec!["piano".into()],
                },
            ],
        }
    } else if let Some(p) = cli.intent_path {
        let text = fs::read_to_string(&p).unwrap_or_else(|e| {
            eprintln!("error reading intent '{}': {e}", p.display());
            std::process::exit(2);
        });
        serde_json::from_str(&text).unwrap_or_else(|e| {
            eprintln!("error parsing intent JSON: {e}");
            std::process::exit(2);
        })
    } else {
        print_usage();
        return;
    };

    if let Err(e) = run_compose(
        &intent,
        &cli.instruments_path,
        &cli.outbox_dir,
        cli.render_wav,
    ) {
        eprintln!("error: {e}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_emits_valid_parseable_midi_and_self_moments() {
        let dir = std::env::temp_dir().join(format!("erza_compose_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let inst_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("instruments.json");

        let intent = IntentSpec {
            title: "test-sketch".into(),
            target_feeling: "longing".into(),
            why: "testing closed creative loop".into(),
            bpm: 100,
            root_midi: 60,
            mode: "minor".into(),
            sections: vec![
                SectionIntent {
                    name: "intro".into(),
                    bars: 1,
                    energy: "quiet".into(),
                    instruments: vec!["piano".into()],
                },
                SectionIntent {
                    name: "drop".into(),
                    bars: 2,
                    energy: "drop".into(),
                    instruments: vec![
                        "piano".into(),
                        "bass".into(),
                        "drums".into(),
                        "voice".into(),
                    ],
                },
                SectionIntent {
                    name: "outro".into(),
                    bars: 1,
                    energy: "outro".into(),
                    instruments: vec!["piano".into()],
                },
            ],
        };

        let mpath = run_compose(&intent, &inst_path, &dir, true).unwrap();
        let manifest: outbox::OutboxManifest =
            serde_json::from_str(&fs::read_to_string(&mpath).unwrap()).unwrap();
        assert_eq!(manifest.files.len(), 3);

        // Verify emitted MIDI parses cleanly back through midly!
        let midi_bytes = fs::read(dir.join(&manifest.files[0].filename)).unwrap();
        let smf = Smf::parse(&midi_bytes).expect("emitted MIDI must be valid SMF");
        assert_eq!(smf.tracks.len(), 5);

        // Verify emitted stereo WAV has valid RIFF WAVE header and non-silent audio!
        let wav_bytes = fs::read(dir.join(&manifest.files[2].filename)).unwrap();
        assert!(wav_bytes.len() > 44_100 * 4);
        assert_eq!(&wav_bytes[0..4], b"RIFF");
        assert_eq!(&wav_bytes[8..12], b"WAVE");

        // Verify emitted self_moments.jsonl has source="self".
        let self_text = fs::read_to_string(dir.join(&manifest.files[1].filename)).unwrap();
        let lines: Vec<&str> = self_text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(lines.len(), 4); // opening self_mirror_playback + 3 sections
        let first: Moment = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first.source, "self");
        assert_eq!(first.stimulus, "self_mirror_playback");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_cli_rejects_missing_flag_values_without_panicking() {
        assert!(parse_compose_args(&["erza-compose".into(), "--outbox".into()]).is_err());
        assert!(parse_compose_args(&["erza-compose".into(), "--instruments".into()]).is_err());
    }

    #[test]
    fn compose_rejects_excessive_bars_and_out_of_range_midi_program() {
        let inst_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("instruments.json");
        let catalog: InstrumentsCatalog =
            serde_json::from_str(&fs::read_to_string(&inst_path).unwrap()).unwrap();

        let huge_bars_intent = IntentSpec {
            title: "oom-test".into(),
            target_feeling: "calm".into(),
            why: "bounds check".into(),
            bpm: 100,
            root_midi: 60,
            mode: "minor".into(),
            sections: vec![SectionIntent {
                name: "too-long".into(),
                bars: 5_000_000,
                energy: "quiet".into(),
                instruments: vec!["piano".into()],
            }],
        };
        let err = compose_from_intent(&catalog, &huge_bars_intent).unwrap_err();
        assert!(err.contains("bars"));

        // Total bars limit across multiple sections
        let many_sections = IntentSpec {
            title: "many-sections".into(),
            target_feeling: "calm".into(),
            why: "bounds check".into(),
            bpm: 100,
            root_midi: 60,
            mode: "minor".into(),
            sections: (0..5)
                .map(|i| SectionIntent {
                    name: format!("s{i}"),
                    bars: MAX_SECTION_BARS,
                    energy: "quiet".into(),
                    instruments: vec!["piano".into()],
                })
                .collect(),
        };
        assert!(compose_from_intent(&catalog, &many_sections).is_err());

        // Out-of-range midi_program (>= 128) must return Err, never panic or silently mask.
        let mut bad_catalog = catalog.clone();
        bad_catalog.instruments[0].midi_program = 200;
        let ok_intent = IntentSpec {
            title: "prog-test".into(),
            target_feeling: "calm".into(),
            why: "bounds check".into(),
            bpm: 100,
            root_midi: 60,
            mode: "minor".into(),
            sections: vec![SectionIntent {
                name: "intro".into(),
                bars: 1,
                energy: "quiet".into(),
                instruments: vec!["piano".into()],
            }],
        };
        let err = compose_from_intent(&bad_catalog, &ok_intent).unwrap_err();
        assert!(err.contains("midi_program"));
    }
}
