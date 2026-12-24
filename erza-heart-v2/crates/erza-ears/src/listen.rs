//! Real-time "Listen-Along" Streamer (`erza-ears listen`):
//! Replays a staged `erza-ears` outbox batch at real wall-clock song speed
//! (or scaled via `--speed`), printing synced lyrics, chords, and room shifts
//! live on console while optionally dripping each moment atomically into an
//! explicit `--target-inbox` so Erza's heart breathes through the song in real
//! time rather than absorbing a 3-minute song in 20 milliseconds.

use crate::harmony::SongContext;
use crate::whisper::LyricLine;
use erza_heart::moment::Moment;
use erza_heart::outbox::atomic_write_bytes;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

enum LiveEvent {
    Section(String),
    Lyric(String),
    ChordTwist(String),
    Moment(Moment, bool),
}

fn unix_now_s() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn fmt_mmss(t: f64) -> String {
    let mins = (t / 60.0).floor() as u32;
    let secs = t - (mins as f64) * 60.0;
    format!("{mins:02}:{secs:04.1}")
}

/// Stream a staged outbox batch directory (containing `moments.jsonl`, plus
/// optional `lyrics.jsonl` and `song_context.json`) at real-time pace.
pub fn run_listen_along(
    batch_dir: &Path,
    target_inbox: Option<&Path>,
    speed: f64,
    dry_run: bool,
) -> Result<(), String> {
    if !speed.is_finite() || speed <= 0.0 || speed > 500.0 {
        return Err(format!("--speed must be in (0, 500], got {speed}"));
    }

    let moments_path = if batch_dir.is_file() {
        batch_dir.to_path_buf()
    } else {
        batch_dir.join("moments.jsonl")
    };
    let root_dir = if batch_dir.is_file() {
        batch_dir.parent().unwrap_or_else(|| Path::new("."))
    } else {
        batch_dir
    };

    let mtext = fs::read_to_string(&moments_path)
        .map_err(|e| format!("read '{}': {e}", moments_path.display()))?;
    let mut moments: Vec<(Moment, bool)> = Vec::new();
    for (idx, line) in mtext.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        let pm =
            Moment::parse_json(l).map_err(|e| format!("moments.jsonl line {}: {e}", idx + 1))?;
        pm.moment.validate()?;
        moments.push((pm.moment, pm.has_explicit_surprise));
    }
    if moments.is_empty() {
        return Err("moments.jsonl contains 0 moments".into());
    }

    let mut events: Vec<(f64, u8, LiveEvent)> = Vec::new();
    for (m, has_explicit_surprise) in &moments {
        events.push((
            m.ts,
            2,
            LiveEvent::Moment(m.clone(), *has_explicit_surprise),
        ));
    }

    // Optional synced lyrics
    if let Ok(ltext) = fs::read_to_string(root_dir.join("lyrics.jsonl")) {
        for line in ltext.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(ll) = serde_json::from_str::<LyricLine>(line) {
                events.push((ll.start_s, 1, LiveEvent::Lyric(ll.text)));
            }
        }
    }

    // Optional song_context.json (sections + borrowed chord twists)
    if let Ok(ctext) = fs::read_to_string(root_dir.join("song_context.json")) {
        if let Ok(ctx) = serde_json::from_str::<SongContext>(&ctext) {
            for sec in &ctx.arrangement {
                let mut tag = format!(
                    "{} [{} | {}]",
                    sec.label.to_uppercase(),
                    sec.active_stems.join("+"),
                    sec.space_label
                );
                if !sec.entered.is_empty() {
                    tag.push_str(&format!(" +{}", sec.entered.join(",")));
                }
                if !sec.dropped.is_empty() {
                    tag.push_str(&format!(" -{}", sec.dropped.join(",")));
                }
                events.push((sec.start_s, 0, LiveEvent::Section(tag)));
            }
            for bc in &ctx.borrowed_chords {
                events.push((
                    bc.start_s,
                    1,
                    LiveEvent::ChordTwist(format!(
                        "{} ({}) — {}",
                        bc.chord,
                        bc.roman,
                        bc.borrowed_note.as_deref().unwrap_or("borrowed harmony")
                    )),
                ));
            }
        }
    }

    events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let song_label = root_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("song");

    let live_inbox = if dry_run { None } else { target_inbox };
    if let Some(inbox) = live_inbox {
        fs::create_dir_all(inbox).map_err(|e| format!("create target inbox: {e}"))?;
        let begin_ctrl = serde_json::json!({
            "span_action": "begin",
            "label": song_label
        });
        let begin_bytes = serde_json::to_vec(&begin_ctrl).map_err(|e| e.to_string())?;
        let fname = format!("{}_0000_span_begin.json", unix_now_s() as u64);
        atomic_write_bytes(&inbox.join(fname), &begin_bytes)
            .map_err(|e| format!("write span begin: {e}"))?;
    }

    println!(
        "— listen-along '{}' ({} moments, speed={:.2}x, mode={}) —",
        song_label,
        moments.len(),
        speed,
        if let Some(p) = live_inbox {
            format!("LIVE -> {}", p.display())
        } else {
            "DRY-RUN (console only)".into()
        }
    );
    let _ = std::io::stdout().flush();

    let started = Instant::now();
    let mut seq = 0usize;

    for (ts, _, ev) in events {
        let target_wall_s = (ts / speed).max(0.0);
        let elapsed_s = started.elapsed().as_secs_f64();
        if target_wall_s > elapsed_s {
            std::thread::sleep(Duration::from_secs_f64(target_wall_s - elapsed_s));
        }

        match ev {
            LiveEvent::Section(tag) => {
                println!("\n[{}] === {} ===", fmt_mmss(ts), tag);
            }
            LiveEvent::Lyric(txt) => {
                println!("[{}]  ♪ \"{}\"", fmt_mmss(ts), txt);
            }
            LiveEvent::ChordTwist(txt) => {
                println!("[{}]  ~ harmony twist: {}", fmt_mmss(ts), txt);
            }
            LiveEvent::Moment(mut m, has_explicit_surprise) => {
                seq += 1;
                println!("[{}]  ♥ {:<26} — {}", fmt_mmss(ts), m.stimulus, m.why);
                if let Some(inbox) = live_inbox {
                    m.ts = unix_now_s();
                    let mut val = serde_json::to_value(&m).map_err(|e| e.to_string())?;
                    if !has_explicit_surprise {
                        if let Some(obj) = val.as_object_mut() {
                            obj.remove("surprise");
                        }
                    }
                    let bytes = serde_json::to_vec(&val).map_err(|e| e.to_string())?;
                    let fname = format!(
                        "{}_{:04}_{}.json",
                        m.ts as u64,
                        seq,
                        erza_heart::outbox::sanitize_slug(&m.stimulus)
                    );
                    atomic_write_bytes(&inbox.join(fname), &bytes)
                        .map_err(|e| format!("write moment {seq}: {e}"))?;
                }
            }
        }
        let _ = std::io::stdout().flush();
    }

    if let Some(inbox) = live_inbox {
        let end_ctrl = serde_json::json!({ "span_action": "end" });
        let end_bytes = serde_json::to_vec(&end_ctrl).map_err(|e| e.to_string())?;
        let fname = format!("{}_9999_span_end.json", unix_now_s() as u64);
        atomic_write_bytes(&inbox.join(fname), &end_bytes)
            .map_err(|e| format!("write span end: {e}"))?;
    }

    println!(
        "— listen-along complete ({seq} moments paced over {:.1}s) —",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
