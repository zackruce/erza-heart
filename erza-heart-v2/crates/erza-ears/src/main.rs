//! `erza-ears` — All-Rust audio workshop analyzer & real-time listen-along
//! streamer (PC-only, never runs on VM).
//!
//! Pipeline:
//! 1. Symphonia decode -> Rubato 44.1 kHz resample -> trailing-silence trim.
//! 2. GPU/CPU ONNX separation (`bs_roformer_4stem` + `htdemucs_ft_other` hybrid
//!    default, or full `--head-to-head` benchmark).
//! 3. `Basic Pitch` polyphonic notes on harmonic (`other+bass`) AND isolated
//!    `vocals` stems.
//! 4. `allin1` structural segmentation & beat tracking.
//! 5. `whisper-small` FP16 lyric transcription on isolated `vocals` stem.
//! 6. Key/mode, named chords + borrowed modal-interchange twists, vocal delivery
//!    contour + `vocal_crack` candidates, per-section arrangement & stereo width.
//! 7. Emits strict Zack-law `moments.jsonl` (`inbox_ready: true`) plus read-only
//!    sensory context (`sections.jsonl`, `candidates.json`, `lyrics.jsonl`,
//!    `song_context.json`, `song_sheet.md` — all `inbox_ready: false`).

mod decode;
mod dsp;
mod harmony;
mod listen;
mod onnx;
mod stft;
mod whisper;

use erza_heart::outbox;
use erza_heart::signatures;
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn print_usage() {
    println!(
        "usage:\n\
         \x20 erza-ears <audio_file> [--outbox <dir>] [--label <name>] [--signatures-dir <dir>]\n\
         \x20           [--models-dir <dir>] [--context <note>] [--head-to-head] [--fast-hybrid]\n\
         \x20           [--htdemucs <model.onnx>] [--basic-pitch <model.onnx>]\n\
         \x20           [--allin1 <model.onnx>] [--ort-lib <dylib>] [--cuda-dir <dir>]\n\
         \x20 erza-ears listen <batch_dir> [--target-inbox <dir>] [--speed <mult>] [--dry-run]\n\
         \x20 erza-ears --smoke-test [--outbox <dir>] [--signatures-dir <dir>]"
    );
}

fn synthesize_test_track(sr: u32) -> Vec<f32> {
    let total_s = 12usize;
    let mut out = vec![0.0f32; sr as usize * total_s];
    for (i, sample) in out.iter_mut().enumerate() {
        let t = i as f32 / sr as f32;
        let val = if t < 1.5 {
            0.05 * (2.0 * PI * 220.0 * t).sin()
        } else if t < 4.5 {
            let env = ((t - 1.5) / 1.0).min(1.0);
            env * (0.45 * (2.0 * PI * 60.0 * t).sin()
                + 0.25 * (2.0 * PI * 261.63 * t).sin()
                + 0.20 * (2.0 * PI * 329.63 * t).sin())
        } else if t < 5.8 {
            0.0005 * (2.0 * PI * 100.0 * t).sin()
        } else if t < 9.5 {
            0.35 * (2.0 * PI * 65.0 * t).sin()
                + 0.28 * (2.0 * PI * 369.99 * t).sin()
                + 0.26 * (2.0 * PI * 392.00 * t).sin()
                + 0.18 * (2.0 * PI * 1480.0 * t).sin()
        } else {
            let fade = (1.0 - (t - 9.5) / 2.5).max(0.0);
            fade * 0.25 * (2.0 * PI * 261.63 * t).sin()
        };
        *sample = val.clamp(-0.95, 0.95);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn run_analyze(
    audio_path: &Path,
    outbox_dir: &Path,
    label: &str,
    sig_dir: Option<&Path>,
    models: &onnx::ModelPaths,
    fast_hybrid: bool,
    context_note: Option<&str>,
) -> Result<(), String> {
    let total_sw = Instant::now();
    let decoded = decode::decode_and_resample(audio_path)?;
    eprintln!(
        "ears: decoded {:.2}s -> trimmed {:.2}s (removed {:.2}s silent tail)",
        decoded.raw_duration_s, decoded.duration_s, decoded.trimmed_tail_s
    );

    let sigs = sig_dir.map(signatures::load_signatures).unwrap_or_default();

    let mut mode_label = "pure-dsp".to_string();
    let mut hybrid_stems: Option<onnx::Stems4> = None;
    let mut h2h_report: Option<onnx::HeadToHeadReport> = None;
    let mut bp_notes: Option<Vec<onnx::NoteEvent>> = None;
    let mut vocal_notes: Option<Vec<onnx::NoteEvent>> = None;
    let mut allin1_out: Option<onnx::AllIn1Output> = None;
    let mut lyrics: Vec<whisper::LyricLine> = Vec::new();

    if models.any_model() {
        match onnx::OrtContext::init(models.ort_lib.as_deref(), models.cuda_dir.as_deref()) {
            Ok(ctx) => {
                eprintln!("ears-onnx: initialized {}", ctx.provider_label);
                let mut parts: Vec<String> = Vec::new();

                // 1. Stem separation: fast winning hybrid (default) or full head-to-head
                if fast_hybrid && models.bs_roformer_4stem.is_some() {
                    match onnx::run_hybrid_winners(&ctx, models, &decoded.stereo) {
                        Ok((stems, desc)) => {
                            eprintln!("ears-onnx: {desc}");
                            parts.push(desc);
                            hybrid_stems = Some(stems);
                        }
                        Err(e) => eprintln!(
                            "ears-onnx: fast hybrid failed ({e}); falling back to pure-DSP"
                        ),
                    }
                } else if models.htdemucs_ft_dir.is_some() || models.bs_roformer_4stem.is_some() {
                    match onnx::run_head_to_head_separation(
                        &ctx,
                        models,
                        &decoded.stereo,
                        decoded.sample_rate,
                    ) {
                        Ok((stems, report)) => {
                            let winners_str: Vec<String> = report
                                .winners
                                .iter()
                                .map(|(s, e)| format!("{s}={e}"))
                                .collect();
                            eprintln!("ears-onnx: hybrid winners: {}", winners_str.join(", "));
                            parts.push(format!("hybrid({})", winners_str.join(",")));
                            hybrid_stems = Some(stems);
                            h2h_report = Some(report);
                        }
                        Err(e) => eprintln!(
                            "ears-onnx: separation failed ({e}); falling back to pure-DSP"
                        ),
                    }
                }

                // 2. Basic Pitch polyphonic notes on harmonic stems AND isolated vocal contour
                if let Some(bp_path) = models.basic_pitch.as_deref() {
                    let harmonic_mono: Vec<f32> = if let Some(ref st) = hybrid_stems {
                        let o = onnx::Stems4::mono(&st.other);
                        let b = onnx::Stems4::mono(&st.bass);
                        o.iter()
                            .zip(b.iter())
                            .map(|(&x, &y)| 0.65 * x + 0.35 * y)
                            .collect()
                    } else {
                        decoded.mono.clone()
                    };
                    match onnx::run_basic_pitch(&ctx, bp_path, &harmonic_mono, decoded.sample_rate)
                    {
                        Ok((notes, _secs)) => {
                            parts.push(format!("basic_pitch_harm({}_notes)", notes.len()));
                            bp_notes = Some(notes);
                        }
                        Err(e) => eprintln!("ears-onnx: basic_pitch (harm) failed ({e})"),
                    }

                    if let Some(ref st) = hybrid_stems {
                        let vocals_mono = onnx::Stems4::mono(&st.vocals);
                        match onnx::run_basic_pitch(
                            &ctx,
                            bp_path,
                            &vocals_mono,
                            decoded.sample_rate,
                        ) {
                            Ok((vnotes, _secs)) => {
                                parts.push(format!("basic_pitch_voc({}_notes)", vnotes.len()));
                                vocal_notes = Some(vnotes);
                            }
                            Err(e) => eprintln!("ears-onnx: basic_pitch (vocals) failed ({e})"),
                        }
                    }
                }

                // 3. All-In-One structural segmentation & beat tracking on winning 4 stems
                if let Some(ref st) = hybrid_stems {
                    if models.allin1.is_some() || models.allin1_fallback.is_some() {
                        match onnx::run_allin1(
                            &ctx,
                            models.allin1.as_deref(),
                            models.allin1_fallback.as_deref(),
                            st,
                            decoded.sample_rate,
                            decoded.duration_s,
                        ) {
                            Ok(a1) => {
                                parts.push(format!(
                                    "allin1[{}:{}_sections,{:.2}s]",
                                    a1.model_used,
                                    a1.sections.len(),
                                    a1.elapsed_s
                                ));
                                allin1_out = Some(a1);
                            }
                            Err(e) => {
                                eprintln!("ears-onnx: allin1 failed ({e}); using DSP segmentation")
                            }
                        }
                    }
                }

                // 4. Whisper-small FP16 synced lyric transcription on isolated vocal stem
                if let Some(wdir) = models.whisper_dir.as_deref() {
                    let vocal_src = match &hybrid_stems {
                        Some(st) => onnx::Stems4::mono(&st.vocals),
                        None => decoded.mono.clone(),
                    };
                    match whisper::transcribe_vocals(&ctx, wdir, &vocal_src, decoded.sample_rate) {
                        Ok((lines, secs, ep)) => {
                            parts.push(format!("whisper[{}_lines,{:.1}s,{ep}]", lines.len(), secs));
                            lyrics = lines;
                        }
                        Err(e) => eprintln!("ears-onnx: whisper transcription skipped ({e})"),
                    }
                }

                if !parts.is_empty() {
                    mode_label = parts.join("+");
                }
            }
            Err(e) => {
                eprintln!("ears-onnx: {e}; falling back to pure-DSP.");
                mode_label = "pure-dsp-fallback".into();
            }
        }
    } else {
        eprintln!("ears: No ONNX model files supplied; running in pure-DSP mode.");
    }

    let mut analysis = dsp::analyze_full(
        &decoded.mono,
        decoded.sample_rate,
        hybrid_stems.as_ref(),
        bp_notes.as_deref(),
        allin1_out.as_ref(),
        &sigs,
    );

    // 5. Musical Intelligence & Full Listening Score (Upgrades 2, 3, 4 — works in both ONNX and pure-DSP modes)
    let beats_opt = if !analysis.beats_s.is_empty() {
        Some(analysis.beats_s.as_slice())
    } else {
        allin1_out.as_ref().map(|a| a.beats_s.as_slice())
    };
    let downbeats_opt = if !analysis.downbeats_s.is_empty() {
        Some(analysis.downbeats_s.as_slice())
    } else {
        allin1_out.as_ref().map(|a| a.downbeats_s.as_slice())
    };
    let song_ctx = Some(harmony::build_song_context(
        &decoded.stereo,
        hybrid_stems.as_ref(),
        &analysis.sections,
        bp_notes.as_deref(),
        vocal_notes.as_deref(),
        &lyrics,
        beats_opt,
        downbeats_opt,
        decoded.sample_rate,
        analysis.duration_s,
        &mut analysis.candidates,
    ));

    let mut moments_jsonl = String::new();
    for m in &analysis.moments {
        if dsp::ANNOTATION_ONLY_IDS.contains(&m.stimulus.as_str()) {
            return Err(format!(
                "split-law violation: attempted to emit annotation-only '{}'",
                m.stimulus
            ));
        }
        if !sigs.is_empty() && !sigs.contains_key(&m.stimulus) {
            return Err(format!(
                "Zack-law violation: attempted to emit unauthored signature '{}'",
                m.stimulus
            ));
        }
        m.validate()?;
        // Omit static `surprise` from emitted music moments (keeping `novelty` for
        // acoustic felt-time dilation) so `erza-heart`'s Expectation Engine computes
        // real learned surprise and betrayal spikes during inbox ingestion / living feed.
        let mut val = serde_json::to_value(m).map_err(|e| e.to_string())?;
        if let Some(obj) = val.as_object_mut() {
            obj.remove("surprise");
        }
        moments_jsonl.push_str(&serde_json::to_string(&val).map_err(|e| e.to_string())?);
        moments_jsonl.push('\n');
    }

    let mut spans_jsonl = String::new();
    for sp in &analysis.sections {
        spans_jsonl.push_str(&serde_json::to_string(sp).map_err(|e| e.to_string())?);
        spans_jsonl.push('\n');
    }

    let candidates_json =
        serde_json::to_string_pretty(&analysis.candidates).map_err(|e| e.to_string())?;

    let wall_s = total_sw.elapsed().as_secs_f64();
    let key_tag = song_ctx
        .as_ref()
        .map(|c| format!(" | key={}", c.key.label))
        .unwrap_or_default();
    let ctx_tag = context_note
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!(" | context={}", s.trim()))
        .unwrap_or_default();
    let notes = format!(
        "mode={mode_label} | wall={wall_s:.2}s | raw={:.2}s | trimmed={:.2}s | est_bpm={:.1}{key_tag} | moments={} | sections={} | lyrics={} | annotation_candidates={}{ctx_tag}",
        decoded.raw_duration_s,
        analysis.duration_s,
        analysis.estimated_bpm,
        analysis.moments.len(),
        analysis.sections.len(),
        lyrics.len(),
        analysis.candidates.len()
    );

    let mut payloads = vec![
        (
            "moments.jsonl".into(),
            "moments_jsonl".into(),
            moments_jsonl.into_bytes(),
            Some(analysis.moments.len()),
            true,
        ),
        (
            "sections.jsonl".into(),
            "spans_jsonl".into(),
            spans_jsonl.into_bytes(),
            Some(analysis.sections.len()),
            false,
        ),
        (
            "candidates.json".into(),
            "candidates_json".into(),
            candidates_json.into_bytes(),
            Some(analysis.candidates.len()),
            false,
        ),
    ];

    if !lyrics.is_empty() {
        let mut lyrics_jsonl = String::new();
        for l in &lyrics {
            lyrics_jsonl.push_str(&serde_json::to_string(l).map_err(|e| e.to_string())?);
            lyrics_jsonl.push('\n');
        }
        payloads.push((
            "lyrics.jsonl".into(),
            "lyrics_jsonl".into(),
            lyrics_jsonl.into_bytes(),
            Some(lyrics.len()),
            false,
        ));
    }

    if let Some(ref sctx) = song_ctx {
        let ctx_json = serde_json::to_string_pretty(sctx).map_err(|e| e.to_string())?;
        payloads.push((
            "song_context.json".into(),
            "song_context_json".into(),
            ctx_json.into_bytes(),
            Some(sctx.chords.len()),
            false,
        ));
        let sheet_md = harmony::render_song_sheet_md(
            label,
            analysis.duration_s,
            analysis.estimated_bpm,
            &mode_label,
            context_note,
            sctx,
            &analysis.moments,
            &analysis.candidates,
        );
        payloads.push((
            "song_sheet.md".into(),
            "song_sheet_md".into(),
            sheet_md.into_bytes(),
            None,
            false,
        ));
    }

    if let Some(ref report) = h2h_report {
        let rep_json = serde_json::to_string_pretty(report).map_err(|e| e.to_string())?;
        payloads.push((
            "stem_comparison.json".into(),
            "diagnostics_json".into(),
            rep_json.into_bytes(),
            Some(report.cards.len()),
            false,
        ));
    }

    let (mpath, _manifest) = outbox::write_batch(
        outbox_dir,
        "erza-ears",
        label,
        payloads,
        Some(notes.clone()),
    )
    .map_err(|e| format!("write outbox batch: {e}"))?;

    println!("erza-ears done: {notes}");
    println!("manifest: {}", mpath.display());
    Ok(())
}

enum EarsCommand {
    Analyze(EarsCli),
    Listen(ListenCli),
}

struct EarsCli {
    outbox_dir: PathBuf,
    label: Option<String>,
    sig_dir: Option<PathBuf>,
    models: onnx::ModelPaths,
    smoke: bool,
    fast_hybrid: bool,
    context_note: Option<String>,
    audio_file: Option<PathBuf>,
}

struct ListenCli {
    batch_dir: PathBuf,
    target_inbox: Option<PathBuf>,
    speed: f64,
    dry_run: bool,
}

fn parse_ears_args(args: &[String]) -> Result<Option<EarsCommand>, String> {
    if args.len() < 2 || matches!(args[1].as_str(), "-h" | "--help" | "help") {
        return Ok(None);
    }

    if args[1] == "listen" {
        let mut batch_dir: Option<PathBuf> = None;
        let mut target_inbox: Option<PathBuf> = None;
        let mut speed = 1.0f64;
        let mut dry_run = false;
        let mut i = 2;
        while i < args.len() {
            match args[i].as_str() {
                "--target-inbox" => {
                    let val = args
                        .get(i + 1)
                        .ok_or_else(|| "--target-inbox requires a path".to_string())?;
                    target_inbox = Some(PathBuf::from(val));
                    i += 2;
                }
                "--speed" => {
                    let val = args
                        .get(i + 1)
                        .ok_or_else(|| "--speed requires a number".to_string())?;
                    speed = val
                        .parse::<f64>()
                        .map_err(|_| format!("invalid --speed '{val}'"))?;
                    i += 2;
                }
                "--dry-run" => {
                    dry_run = true;
                    i += 1;
                }
                other if !other.starts_with("--") && batch_dir.is_none() => {
                    batch_dir = Some(PathBuf::from(other));
                    i += 1;
                }
                other => return Err(format!("unknown listen argument: {other}")),
            }
        }
        let batch_dir = batch_dir.ok_or_else(|| {
            "usage: erza-ears listen <batch_dir> [--target-inbox <dir>] [--speed N] [--dry-run]"
                .to_string()
        })?;
        return Ok(Some(EarsCommand::Listen(ListenCli {
            batch_dir,
            target_inbox,
            speed,
            dry_run,
        })));
    }

    let mut cli = EarsCli {
        outbox_dir: PathBuf::from("outbox"),
        label: None,
        sig_dir: None,
        models: onnx::ModelPaths::default(),
        smoke: false,
        fast_hybrid: true,
        context_note: None,
        audio_file: None,
    };

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--smoke-test" => {
                cli.smoke = true;
                i += 1;
            }
            "--fast-hybrid" => {
                cli.fast_hybrid = true;
                i += 1;
            }
            "--head-to-head" => {
                cli.fast_hybrid = false;
                i += 1;
            }
            "--outbox" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--outbox requires a path".to_string())?;
                cli.outbox_dir = PathBuf::from(val);
                i += 2;
            }
            "--label" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--label requires a value".to_string())?;
                cli.label = Some(val.clone());
                i += 2;
            }
            "--context" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--context requires a note".to_string())?;
                cli.context_note = Some(val.clone());
                i += 2;
            }
            "--signatures-dir" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--signatures-dir requires a path".to_string())?;
                cli.sig_dir = Some(PathBuf::from(val));
                i += 2;
            }
            "--models-dir" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--models-dir requires a path".to_string())?;
                cli.models = onnx::ModelPaths::from_models_dir(Path::new(val));
                i += 2;
            }
            "--htdemucs" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--htdemucs requires a path".to_string())?;
                cli.models.htdemucs_single = Some(PathBuf::from(val));
                i += 2;
            }
            "--basic-pitch" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--basic-pitch requires a path".to_string())?;
                cli.models.basic_pitch = Some(PathBuf::from(val));
                i += 2;
            }
            "--allin1" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--allin1 requires a path".to_string())?;
                cli.models.allin1 = Some(PathBuf::from(val));
                i += 2;
            }
            "--ort-lib" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--ort-lib requires a path".to_string())?;
                cli.models.ort_lib = Some(PathBuf::from(val));
                i += 2;
            }
            "--cuda-dir" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--cuda-dir requires a path".to_string())?;
                cli.models.cuda_dir = Some(PathBuf::from(val));
                i += 2;
            }
            other if !other.starts_with("--") && cli.audio_file.is_none() => {
                cli.audio_file = Some(PathBuf::from(other));
                i += 1;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Some(EarsCommand::Analyze(cli)))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args
        .get(1)
        .is_some_and(|a| matches!(a.as_str(), "-V" | "--version" | "version"))
    {
        println!("erza-ears v{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let cmd = match parse_ears_args(&args) {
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

    let res = match cmd {
        EarsCommand::Listen(lcli) => listen::run_listen_along(
            &lcli.batch_dir,
            lcli.target_inbox.as_deref(),
            lcli.speed,
            lcli.dry_run,
        ),
        EarsCommand::Analyze(cli) => {
            if cli.smoke {
                let wav = std::env::temp_dir().join("erza_ears_smoke_test.wav");
                let tone = synthesize_test_track(22_050);
                decode::write_test_wav(&wav, 22_050, &tone).and_then(|_| {
                    run_analyze(
                        &wav,
                        &cli.outbox_dir,
                        cli.label.as_deref().unwrap_or("smoke-test-tone"),
                        cli.sig_dir.as_deref(),
                        &cli.models,
                        cli.fast_hybrid,
                        cli.context_note.as_deref(),
                    )
                })
            } else if let Some(path) = cli.audio_file {
                let lbl = cli.label.unwrap_or_else(|| {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("track")
                        .to_string()
                });
                run_analyze(
                    &path,
                    &cli.outbox_dir,
                    &lbl,
                    cli.sig_dir.as_deref(),
                    &cli.models,
                    cli.fast_hybrid,
                    cli.context_note.as_deref(),
                )
            } else {
                print_usage();
                Ok(())
            }
        }
    };

    if let Err(e) = res {
        eprintln!("error: {e}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn ears_smoke_test_decodes_resamples_analyzes_and_enforces_split_law() {
        let dir = std::env::temp_dir().join(format!("erza_ears_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("test_tone_22k.wav");
        let outbox_dir = dir.join("outbox");

        let tone = synthesize_test_track(22_050);
        decode::write_test_wav(&wav, 22_050, &tone).unwrap();

        run_analyze(
            &wav,
            &outbox_dir,
            "smoke-tone",
            None,
            &onnx::ModelPaths::default(),
            false,
            Some("test listening session"),
        )
        .unwrap();

        let manifest_path = fs::read_dir(&outbox_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .starts_with("manifest-")
            })
            .expect("outbox manifest must be written");

        let manifest: outbox::OutboxManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(manifest.producer, "erza-ears");
        assert_eq!(manifest.files.len(), 5);
        assert!(
            manifest
                .files
                .iter()
                .any(|f| f.filename.ends_with("song_context.json")),
            "pure-DSP mode must emit song_context.json"
        );
        assert!(
            manifest
                .files
                .iter()
                .any(|f| f.filename.ends_with("song_sheet.md")),
            "pure-DSP mode must emit song_sheet.md"
        );

        let moments_file = outbox_dir.join(&manifest.files[0].filename);
        let text = fs::read_to_string(&moments_file).unwrap();
        let mut count = 0usize;
        let mut saw_silence = false;
        let mut saw_chord_or_swell = false;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let m: erza_heart::moment::Moment = serde_json::from_str(line).unwrap();
            assert_eq!(m.source, "ears");
            assert!(m.uncertainty <= 0.50);
            assert!(
                !dsp::ANNOTATION_ONLY_IDS.contains(&m.stimulus.as_str()),
                "annotation-only signature '{}' must never be emitted by ears",
                m.stimulus
            );
            if m.stimulus == "silence_held" {
                saw_silence = true;
            }
            if m.stimulus == "chord_change"
                || m.stimulus == "dynamic_swell"
                || m.stimulus == "minor_second"
            {
                saw_chord_or_swell = true;
            }
            count += 1;
        }
        assert!(
            count >= 3,
            "expected >= 3 DSP moments from test tone, got {count}"
        );
        assert!(saw_silence, "expected silence_held from 1.3s dropout");
        assert!(saw_chord_or_swell, "expected harmonic/dynamic transition");

        // Exercise real-time listen-along streamer in fast dry-run + live temp inbox mode.
        let batch_dir = moments_file.parent().unwrap();
        let test_inbox = dir.join("live_inbox");
        listen::run_listen_along(batch_dir, Some(&test_inbox), 500.0, false).unwrap();
        let emitted_count = fs::read_dir(&test_inbox).unwrap().count();
        assert_eq!(
            emitted_count,
            count + 2,
            "listen-along must emit span_begin + all moments + span_end"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_stft_istft_roundtrip_and_silence_trim() {
        let eng = stft::StftEngine::new();
        let n = stft::ROFORMER_SEG_SAMPLES;
        let mut sig = vec![0.0f32; n];
        for i in 0..n {
            sig[i] = 0.4 * (2.0 * PI * 440.0 * i as f32 / 44100.0).sin();
        }
        let (re, im) = eng.stft_segment(&sig);
        let rec = eng.istft_segment(&re, &im, stft::ROFORMER_FRAMES, n);
        let mut max_err = 0.0f32;
        for i in 2048..(n - 2048) {
            max_err = max_err.max((sig[i] - rec[i]).abs());
        }
        assert!(
            max_err < 1e-4,
            "STFT/iSTFT round-trip error too high: {max_err}"
        );

        let sr = 44_100usize;
        let mut audio = vec![0.2f32; sr * 5];
        audio.extend(vec![0.0f32; sr * 10]);
        let trimmed = decode::find_trimmed_end(&audio, &audio, sr);
        let trimmed_s = trimmed as f64 / sr as f64;
        assert!(
            (trimmed_s - 6.5).abs() < 0.1,
            "expected ~6.5s trimmed length, got {trimmed_s}"
        );
    }

    #[test]
    fn regression_missing_cli_flag_and_bad_ort_lib_never_panic() {
        let bad_args = vec!["erza-ears".into(), "song.wav".into(), "--outbox".into()];
        assert!(parse_ears_args(&bad_args).is_err());

        let bad_listen = vec![
            "erza-ears".into(),
            "listen".into(),
            "--speed".into(),
            "nope".into(),
        ];
        assert!(parse_ears_args(&bad_listen).is_err());

        let dummy =
            std::env::temp_dir().join(format!("erza_dummy_onnx_{}.onnx", std::process::id()));
        fs::write(&dummy, b"not-a-real-onnx").unwrap();
        let hint = onnx::probe_onnx_models(
            Some(&dummy),
            None,
            Some(Path::new("nonexistent_onnxruntime_lib.dll")),
        );
        assert_eq!(hint.mode_label, "pure-dsp-fallback");
        let _ = fs::remove_file(&dummy);
    }
}
