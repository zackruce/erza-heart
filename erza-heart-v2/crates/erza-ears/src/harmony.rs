//! Musical Intelligence & Full Listening Score (Upgrades 2, 3 & 4):
//! - Key & Mode estimation (Krumhansl-Schmuckler over isolated harmonic stems + Basic Pitch notes)
//! - Named Chord Timeline + Roman numerals + Borrowed / Modal-Interchange detection
//! - Vocal Delivery & Melody Contour (register, melodic shape, dynamics, closeness/width)
//!   + real `vocal_crack` candidates routed to `candidates.json` (never emitted as moments)
//! - Per-Section Arrangement & Stereo Spatial Map (who enters/drops out, stereo width)
//! - Unified chronological `song_sheet.md` (`inbox_ready: false`) combining lyrics,
//!   chords, arrangement, vocal delivery, emitted moments, and Erza review candidates.

use crate::dsp::{CandidateCue, SectionSpan};
use crate::onnx::{NoteEvent, Stems4};
use crate::whisper::LyricLine;
use erza_heart::moment::Moment;
use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

const PITCH_NAMES_SHARP: [&str; 12] = [
    "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];

// Krumhansl-Schmuckler major & minor key profiles.
const KS_MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const KS_MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyEstimate {
    pub tonic: String,
    pub tonic_pc: usize,
    pub mode: String, // "major" or "minor"
    pub label: String,
    pub confidence: f64,
    pub relative_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChordSpan {
    pub start_s: f64,
    pub end_s: f64,
    pub chord: String,
    pub roman: String,
    pub borrowed: bool,
    pub borrowed_note: Option<String>,
    pub confidence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VocalDelivery {
    pub start_s: f64,
    pub end_s: f64,
    pub text: Option<String>,
    pub median_midi: Option<f64>,
    pub register: String,
    pub contour: String,
    pub delivery: String,
    pub stereo_closeness: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionArrangement {
    pub index: usize,
    pub label: String,
    pub start_s: f64,
    pub end_s: f64,
    pub active_stems: Vec<String>,
    pub entered: Vec<String>,
    pub dropped: Vec<String>,
    pub stereo_width: f64,
    pub space_label: String,
    pub energy_db: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongArc {
    pub dynamic_range_db: f64,
    pub peak_energy_db: f64,
    pub peak_time_s: f64,
    pub peak_section: String,
    pub quietest_db: f64,
    pub quietest_time_s: f64,
    pub contour_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongContext {
    pub key: KeyEstimate,
    pub chords: Vec<ChordSpan>,
    pub borrowed_chords: Vec<ChordSpan>,
    pub arc: SongArc,
    pub vocal_range_midi: Option<(u8, u8)>,
    pub vocal_median_midi: Option<f64>,
    pub vocal_delivery: Vec<VocalDelivery>,
    pub arrangement: Vec<SectionArrangement>,
}

fn midi_to_name(midi: u8) -> String {
    let pc = (midi % 12) as usize;
    let oct = (midi as i32 / 12) - 1;
    format!("{}{oct}", PITCH_NAMES_SHARP[pc])
}

/// Extract fine-grained (10 Hz / 0.1 s) normalized 12-bin chroma and RMS dBFS from a mono harmonic signal.
fn extract_chroma_frames(mono: &[f32], sr: usize) -> (Vec<[f64; 12]>, Vec<f64>, f64) {
    const N_FFT: usize = 4096;
    const HOP: usize = 1024;
    const N_BINS: usize = N_FFT / 2 + 1;
    const FRAME_S: f64 = 0.1;

    let dur_s = mono.len() as f64 / sr as f64;
    let n_frames = ((dur_s / FRAME_S).ceil() as usize).max(1);
    let mut frame_chroma = vec![[0.0f64; 12]; n_frames];
    let mut frame_rms = vec![-120.0f64; n_frames];
    let mut frame_cnt = vec![0usize; n_frames];

    if mono.len() < N_FFT {
        return (frame_chroma, frame_rms, FRAME_S);
    }

    let mut planner = RealFftPlanner::<f32>::new();
    let r2c = planner.plan_fft_forward(N_FFT);
    let mut inp = r2c.make_input_vec();
    let mut spec = r2c.make_output_vec();
    let mut hann = [0.0f32; N_FFT];
    for (i, w) in hann.iter_mut().enumerate() {
        *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / N_FFT as f32).cos());
    }

    let bin_hz = sr as f32 / N_FFT as f32;
    let mut bin_pc = [255u8; N_BINS];
    for k in 1..N_BINS {
        let hz = k as f32 * bin_hz;
        if (48.0..=3500.0).contains(&hz) {
            let midi = 69.0 + 12.0 * (hz / 440.0).log2();
            bin_pc[k] = (midi.round() as i32).rem_euclid(12) as u8;
        }
    }

    let mut pos = 0usize;
    while pos + N_FFT <= mono.len() {
        let center_s = (pos + N_FFT / 2) as f64 / sr as f64;
        let f_idx = ((center_s / FRAME_S).floor() as usize).min(n_frames - 1);
        let mut sq = 0.0f64;
        for i in 0..N_FFT {
            let v = mono[pos + i];
            sq += (v as f64) * (v as f64);
            inp[i] = v * hann[i];
        }
        let rms_db = 20.0 * ((sq / N_FFT as f64).sqrt().max(1e-7)).log10();
        let _ = r2c.process(&mut inp, &mut spec);
        for k in 1..N_BINS {
            let pc = bin_pc[k];
            if pc < 12 {
                let c = spec[k];
                let e = (c.re as f64) * (c.re as f64) + (c.im as f64) * (c.im as f64);
                frame_chroma[f_idx][pc as usize] += e.sqrt();
            }
        }
        if frame_cnt[f_idx] == 0 {
            frame_rms[f_idx] = rms_db;
        } else {
            frame_rms[f_idx] += rms_db;
        }
        frame_cnt[f_idx] += 1;
        pos += HOP;
    }

    for s in 0..n_frames {
        if frame_cnt[s] > 0 {
            frame_rms[s] /= frame_cnt[s] as f64;
            let norm = frame_chroma[s].iter().map(|v| v * v).sum::<f64>().sqrt();
            if norm > 1e-12 {
                for v in &mut frame_chroma[s] {
                    *v /= norm;
                }
            }
        }
    }

    (frame_chroma, frame_rms, FRAME_S)
}

fn pearson12(a: &[f64; 12], b: &[f64; 12]) -> f64 {
    let ma = a.iter().sum::<f64>() / 12.0;
    let mb = b.iter().sum::<f64>() / 12.0;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        let xa = a[i] - ma;
        let xb = b[i] - mb;
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    if da <= 1e-12 || db <= 1e-12 {
        0.0
    } else {
        num / (da.sqrt() * db.sqrt())
    }
}

fn detect_key(
    chroma_1s: &[[f64; 12]],
    rms_1s: &[f64],
    bp_notes: Option<&[NoteEvent]>,
) -> KeyEstimate {
    let mut global = [0.0f64; 12];
    for (s, c) in chroma_1s.iter().enumerate() {
        if rms_1s[s] > -42.0 {
            for pc in 0..12 {
                global[pc] += c[pc];
            }
        }
    }
    // Fuse Basic Pitch duration-weighted harmonic notes for sharp tonic resolution.
    if let Some(notes) = bp_notes {
        let mut bp_hist = [0.0f64; 12];
        for n in notes {
            let dur = (n.end_s - n.start_s).clamp(0.05, 8.0);
            let bass_boost = if n.midi < 55 { 1.4 } else { 1.0 };
            bp_hist[(n.midi % 12) as usize] += dur * n.confidence * bass_boost;
        }
        let g_norm = global.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
        let b_norm = bp_hist.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
        for pc in 0..12 {
            global[pc] = 0.55 * (global[pc] / g_norm) + 0.45 * (bp_hist[pc] / b_norm);
        }
    }

    let mut best_pc = 0usize;
    let mut best_major = true;
    let mut best_corr = f64::NEG_INFINITY;

    for tonic in 0..12 {
        let mut rot_maj = [0.0f64; 12];
        let mut rot_min = [0.0f64; 12];
        for i in 0..12 {
            rot_maj[(tonic + i) % 12] = KS_MAJOR[i];
            rot_min[(tonic + i) % 12] = KS_MINOR[i];
        }
        let cmaj = pearson12(&global, &rot_maj);
        if cmaj > best_corr {
            best_corr = cmaj;
            best_pc = tonic;
            best_major = true;
        }
        let cmin = pearson12(&global, &rot_min);
        if cmin > best_corr {
            best_corr = cmin;
            best_pc = tonic;
            best_major = false;
        }
    }

    let tonic_name = PITCH_NAMES_SHARP[best_pc].to_string();
    let mode = if best_major { "major" } else { "minor" }.to_string();
    let rel_pc = if best_major {
        (best_pc + 9) % 12
    } else {
        (best_pc + 3) % 12
    };
    let relative_key = if best_major {
        format!("{} Minor", PITCH_NAMES_SHARP[rel_pc])
    } else {
        format!("{} Major", PITCH_NAMES_SHARP[rel_pc])
    };
    let label = format!(
        "{} {}",
        tonic_name,
        if best_major { "Major" } else { "Minor" }
    );

    KeyEstimate {
        tonic: tonic_name,
        tonic_pc: best_pc,
        mode,
        label,
        confidence: best_corr.clamp(0.0, 1.0),
        relative_key,
    }
}

#[derive(Clone, Copy)]
enum ChordQual {
    Maj,
    Min,
    Maj7,
    Min7,
    Dom7,
    Sus4,
    Dim,
}

impl ChordQual {
    fn suffix(self) -> &'static str {
        match self {
            ChordQual::Maj => "",
            ChordQual::Min => "m",
            ChordQual::Maj7 => "maj7",
            ChordQual::Min7 => "m7",
            ChordQual::Dom7 => "7",
            ChordQual::Sus4 => "sus4",
            ChordQual::Dim => "dim",
        }
    }

    fn intervals(self) -> &'static [(usize, f64)] {
        match self {
            ChordQual::Maj => &[(0, 1.0), (4, 0.85), (7, 0.9)],
            ChordQual::Min => &[(0, 1.0), (3, 0.85), (7, 0.9)],
            ChordQual::Maj7 => &[(0, 1.0), (4, 0.8), (7, 0.85), (11, 0.7)],
            ChordQual::Min7 => &[(0, 1.0), (3, 0.8), (7, 0.85), (10, 0.7)],
            ChordQual::Dom7 => &[(0, 1.0), (4, 0.8), (7, 0.85), (10, 0.7)],
            ChordQual::Sus4 => &[(0, 1.0), (5, 0.85), (7, 0.9)],
            ChordQual::Dim => &[(0, 1.0), (3, 0.85), (6, 0.85)],
        }
    }
}

fn roman_and_borrowed(
    root_pc: usize,
    qual: ChordQual,
    key: &KeyEstimate,
) -> (String, bool, Option<String>) {
    let deg = (root_pc + 12 - key.tonic_pc) % 12;
    let is_minor_chord = matches!(qual, ChordQual::Min | ChordQual::Min7);
    let is_dim = matches!(qual, ChordQual::Dim);
    let is_sus4 = matches!(qual, ChordQual::Sus4);
    let ext = match qual {
        ChordQual::Maj7 => "maj7",
        ChordQual::Min7 | ChordQual::Dom7 => "7",
        ChordQual::Sus4 => "sus4",
        _ => "",
    };

    // Properly name suspended chords (no third) so diatonic sus4s like Dsus4 in F Major (vi)
    // or Asus4 in D Minor (v) are never mislabeled as chromatic `deg+9*`.
    if is_sus4 {
        if key.mode == "major" {
            return match deg {
                0 => ("Isus4".into(), false, None),
                2 => ("iisus4".into(), false, None),
                4 => ("iiisus4".into(), false, None),
                7 => ("Vsus4".into(), false, None),
                9 => ("visus4".into(), false, None),
                5 => (
                    "IVsus4".into(),
                    true,
                    Some("suspended IVsus4 (introduces b7 Mixolydian color)".into()),
                ),
                10 => (
                    "bVIIsus4".into(),
                    true,
                    Some("borrowed bVIIsus4 (Mixolydian suspended color)".into()),
                ),
                _ => (
                    format!("{}sus4", chromatic_roman_upper(deg)),
                    true,
                    Some("chromatic suspended chord".into()),
                ),
            };
        } else {
            return match deg {
                0 => ("isus4".into(), false, None),
                3 => ("bIIIsus4".into(), false, None),
                5 => ("ivsus4".into(), false, None),
                7 => ("vsus4".into(), false, None),
                10 => ("bVIIsus4".into(), false, None),
                _ => (
                    format!("{}sus4", chromatic_roman_upper(deg)),
                    true,
                    Some("chromatic suspended chord".into()),
                ),
            };
        }
    }

    if key.mode == "major" {
        match (deg, is_minor_chord, is_dim) {
            (0, false, false) => (format!("I{ext}"), false, None),
            (2, true, false) => (format!("ii{ext}"), false, None),
            (4, true, false) => (format!("iii{ext}"), false, None),
            (5, false, false) => (format!("IV{ext}"), false, None),
            (7, false, false) => (format!("V{ext}"), false, None),
            (9, true, false) => (format!("vi{ext}"), false, None),
            (11, _, true) => ("vii°".into(), false, None),
            // Expressive borrowed / modal-interchange chords in Major!
            (5, true, false) => (
                format!("iv{ext}"),
                true,
                Some(
                    "borrowed minor iv (modal interchange — bittersweet shadow in major key)"
                        .into(),
                ),
            ),
            (8, false, false) => (
                format!("bVI{ext}"),
                true,
                Some("borrowed bVI (modal interchange — sudden cinematic lift)".into()),
            ),
            (10, false, false) => (
                format!("bVII{ext}"),
                true,
                Some("borrowed bVII (Mixolydian / modal color)".into()),
            ),
            (3, false, false) => (
                format!("bIII{ext}"),
                true,
                Some("borrowed bIII (modal interchange — dark brightness)".into()),
            ),
            (7, true, false) => (
                format!("v{ext}"),
                true,
                Some("borrowed minor v (softened dominant pull)".into()),
            ),
            (2, false, false) => (
                format!("V/V{ext}"),
                true,
                Some("secondary dominant II / V-of-V (bright harmonic lift)".into()),
            ),
            (4, false, false) => (
                format!("V/vi{ext}"),
                true,
                Some("secondary dominant III / V-of-vi (aching pull toward relative minor)".into()),
            ),
            (9, false, false) => (
                format!("V/ii{ext}"),
                true,
                Some("secondary dominant VI / V-of-ii (warm chromatic lift)".into()),
            ),
            (0, true, false) => (
                format!("i{ext}"),
                true,
                Some("parallel minor tonic i (sudden modal shadow)".into()),
            ),
            _ => (
                format_chromatic_roman(deg, is_minor_chord, is_dim, ext),
                true,
                Some("chromatic / outside diatonic key".into()),
            ),
        }
    } else {
        // Natural / harmonic minor diatonic set
        match (deg, is_minor_chord, is_dim) {
            (0, true, false) => (format!("i{ext}"), false, None),
            (2, _, true) => ("ii°".into(), false, None),
            (3, false, false) => (format!("bIII{ext}"), false, None),
            (5, true, false) => (format!("iv{ext}"), false, None),
            (7, true, false) => (format!("v{ext}"), false, None),
            (7, false, false) => (format!("V{ext}"), false, None), // harmonic minor V
            (8, false, false) => (format!("bVI{ext}"), false, None),
            (10, false, false) => (format!("bVII{ext}"), false, None),
            (0, false, false) => (
                format!("I{ext}"),
                true,
                Some("Picardy major I (sudden sunlight in minor key)".into()),
            ),
            (5, false, false) => (
                format!("IV{ext}"),
                true,
                Some("Dorian major IV (bittersweet warmth in minor key)".into()),
            ),
            (2, true, false) => (
                format!("ii{ext}"),
                true,
                Some("Dorian minor ii (modal lift in minor key)".into()),
            ),
            (1, false, false) => (
                format!("bII{ext}"),
                true,
                Some("Neapolitan / Phrygian bII (dark dramatic tension)".into()),
            ),
            _ => (
                format_chromatic_roman(deg, is_minor_chord, is_dim, ext),
                true,
                Some("chromatic / borrowed chord".into()),
            ),
        }
    }
}

fn chromatic_roman_upper(deg: usize) -> &'static str {
    match deg % 12 {
        0 => "I",
        1 => "bII",
        2 => "II",
        3 => "bIII",
        4 => "III",
        5 => "IV",
        6 => "#IV",
        7 => "V",
        8 => "bVI",
        9 => "VI",
        10 => "bVII",
        _ => "VII",
    }
}

fn format_chromatic_roman(deg: usize, is_minor: bool, is_dim: bool, ext: &str) -> String {
    let base = chromatic_roman_upper(deg);
    if is_dim {
        format!("{}°", base.to_lowercase())
    } else if is_minor {
        format!("{}{ext}", base.to_lowercase())
    } else {
        format!("{base}{ext}")
    }
}

/// Build chord analysis time windows: prefer beat/downbeat boundaries from `allin1`
/// (gives bar/half-bar aligned harmonic changes); fall back to 2.0-second windows.
fn build_chord_windows(
    duration_s: f64,
    beats_s: Option<&[f64]>,
    downbeats_s: Option<&[f64]>,
) -> Vec<(f64, f64)> {
    // 1. Prefer downbeats (split long bars > 2.6s in half so 2-chord bars aren't smeared).
    if let Some(dbs) = downbeats_s {
        let mut pts: Vec<f64> = dbs
            .iter()
            .copied()
            .filter(|&t| t.is_finite() && t >= 0.0 && t <= duration_s)
            .collect();
        pts.sort_by(|a, b| a.total_cmp(b));
        pts.dedup_by(|a, b| (*a - *b).abs() < 0.15);
        if pts.len() >= 4 {
            let mut wins = Vec::with_capacity(pts.len() * 2);
            if pts[0] > 0.5 {
                wins.push((0.0, pts[0]));
            }
            for w in pts.windows(2) {
                let dur = w[1] - w[0];
                if dur > 2.6 {
                    let mid = 0.5 * (w[0] + w[1]);
                    wins.push((w[0], mid));
                    wins.push((mid, w[1]));
                } else if dur >= 0.4 {
                    wins.push((w[0], w[1]));
                }
            }
            if let Some(&last) = pts.last() {
                if duration_s - last >= 0.4 {
                    wins.push((last, duration_s));
                }
            }
            if !wins.is_empty() {
                return wins;
            }
        }
    }

    // 2. Next best: group raw beats into 2-beat (half-bar) windows.
    if let Some(bs) = beats_s {
        let mut pts: Vec<f64> = bs
            .iter()
            .copied()
            .filter(|&t| t.is_finite() && t >= 0.0 && t <= duration_s)
            .collect();
        pts.sort_by(|a, b| a.total_cmp(b));
        pts.dedup_by(|a, b| (*a - *b).abs() < 0.10);
        if pts.len() >= 6 {
            let mut wins = Vec::new();
            if pts[0] > 0.5 {
                wins.push((0.0, pts[0]));
            }
            let mut idx = 0usize;
            while idx + 2 < pts.len() {
                let t0 = pts[idx];
                let t1 = pts[idx + 2];
                if t1 - t0 >= 0.4 {
                    wins.push((t0, t1));
                }
                idx += 2;
            }
            if idx < pts.len() && duration_s - pts[idx] >= 0.4 {
                wins.push((pts[idx], duration_s));
            }
            if !wins.is_empty() {
                return wins;
            }
        }
    }

    // 3. Fallback: fixed 2.0s grid.
    let mut wins = Vec::new();
    let mut t = 0.0f64;
    while t < duration_s {
        let t1 = (t + 2.0).min(duration_s);
        if t1 - t >= 0.25 {
            wins.push((t, t1));
        }
        t += 2.0;
    }
    wins
}

/// Detect named chords over beat/downbeat-aligned windows (or 2-second fallback) using
/// isolated `other` chroma + `bass` pitch emphasis + `Basic Pitch` harmonic notes.
#[allow(clippy::too_many_arguments)]
fn detect_chords(
    other_chroma: &[[f64; 12]],
    other_rms: &[f64],
    bass_chroma: &[[f64; 12]],
    bass_rms: &[f64],
    frame_s: f64,
    bp_notes: Option<&[NoteEvent]>,
    beats_s: Option<&[f64]>,
    downbeats_s: Option<&[f64]>,
    key: &KeyEstimate,
    duration_s: f64,
) -> Vec<ChordSpan> {
    let quals = [
        ChordQual::Maj,
        ChordQual::Min,
        ChordQual::Maj7,
        ChordQual::Min7,
        ChordQual::Dom7,
        ChordQual::Sus4,
        ChordQual::Dim,
    ];
    let n_frames = other_chroma.len();
    let windows = build_chord_windows(duration_s, beats_s, downbeats_s);
    let mut raw: Vec<ChordSpan> = Vec::new();

    for (t0, t1) in windows {
        let f0 = ((t0 / frame_s).floor() as usize).min(n_frames);
        let f1 = ((t1 / frame_s).ceil() as usize)
            .clamp(f0 + 1, n_frames)
            .min(n_frames);
        if f0 >= f1 {
            continue;
        }

        // Average harmonic & bass chroma across window
        let mut h = [0.0f64; 12];
        let mut b = [0.0f64; 12];
        let mut max_rms = -120.0f64;
        for k in f0..f1 {
            max_rms = max_rms.max(other_rms[k]).max(bass_rms[k]);
            if other_rms[k] > -42.0 {
                for pc in 0..12 {
                    h[pc] += other_chroma[k][pc];
                }
            }
            if bass_rms[k] > -42.0 {
                for pc in 0..12 {
                    b[pc] += bass_chroma[k][pc];
                }
            }
        }
        if max_rms <= -42.0 {
            continue;
        }

        // Fuse Basic Pitch harmonic notes overlapping [t0, t1]
        let mut bp = [0.0f64; 12];
        if let Some(notes) = bp_notes {
            for n in notes {
                let ov = n.end_s.min(t1) - n.start_s.max(t0);
                if ov > 0.05 {
                    bp[(n.midi % 12) as usize] += ov * n.confidence;
                }
            }
        }

        let norm = |arr: &mut [f64; 12]| {
            let l = arr.iter().map(|v| v * v).sum::<f64>().sqrt();
            if l > 1e-9 {
                for v in arr.iter_mut() {
                    *v /= l;
                }
            }
        };
        norm(&mut h);
        norm(&mut b);
        norm(&mut bp);

        let mut vec12 = [0.0f64; 12];
        for pc in 0..12 {
            vec12[pc] = 0.50 * h[pc] + 0.25 * b[pc] + 0.25 * bp[pc];
        }
        norm(&mut vec12);

        // Bass dominant pitch class gets a subtle root preference (prevents inversions from mislabeling).
        let bass_pc = b
            .iter()
            .enumerate()
            .max_by(|x, y| x.1.total_cmp(y.1))
            .filter(|&(_, &val)| val > 0.45)
            .map(|(idx, _)| idx);

        let mut best_root = 0usize;
        let mut best_qual = ChordQual::Maj;
        let mut best_score = -1.0f64;

        for root in 0..12 {
            for &qual in &quals {
                let mut tmpl = [0.0f64; 12];
                for &(iv, w) in qual.intervals() {
                    tmpl[(root + iv) % 12] = w;
                }
                norm(&mut tmpl);
                let mut dot = 0.0f64;
                for pc in 0..12 {
                    dot += vec12[pc] * tmpl[pc];
                }
                // Slight parsimony bias toward triads unless 7th clearly adds fit,
                // plus bass-root alignment bonus.
                let triad_bias = match qual {
                    ChordQual::Maj | ChordQual::Min => 0.03,
                    ChordQual::Maj7 | ChordQual::Min7 | ChordQual::Dom7 => 0.0,
                    ChordQual::Sus4 | ChordQual::Dim => -0.02,
                };
                let bass_bonus = if bass_pc == Some(root) { 0.06 } else { 0.0 };
                let score = dot + triad_bias + bass_bonus;
                if score > best_score {
                    best_score = score;
                    best_root = root;
                    best_qual = qual;
                }
            }
        }

        if best_score >= 0.55 {
            let chord = format!("{}{}", PITCH_NAMES_SHARP[best_root], best_qual.suffix());
            let (roman, borrowed, borrowed_note) = roman_and_borrowed(best_root, best_qual, key);
            raw.push(ChordSpan {
                start_s: (t0 * 100.0).round() / 100.0,
                end_s: (t1 * 100.0).round() / 100.0,
                chord,
                roman,
                borrowed,
                borrowed_note,
                confidence: (best_score.min(1.0) * 100.0).round() / 100.0,
            });
        }
    }

    // Merge consecutive identical chord spans.
    let mut merged: Vec<ChordSpan> = Vec::new();
    for ch in raw {
        if let Some(last) = merged.last_mut() {
            if last.chord == ch.chord && (ch.start_s - last.end_s).abs() <= 0.5 {
                last.end_s = ch.end_s;
                last.confidence = last.confidence.max(ch.confidence);
                continue;
            }
        }
        merged.push(ch);
    }
    merged
}

/// Compute RMS dBFS and stereo width (`0.0 = dead mono/center`, `1.0 = ultra-wide`)
/// on a stereo audio slice `[start..end]`.
fn slice_rms_and_width(stereo: &[Vec<f32>; 2], start: usize, end: usize) -> (f64, f64) {
    let hi = end.min(stereo[0].len()).min(stereo[1].len());
    let lo = start.min(hi);
    if hi <= lo {
        return (-120.0, 0.0);
    }
    let mut mid_e = 0.0f64;
    let mut side_e = 0.0f64;
    let n = (hi - lo) as f64;
    for i in lo..hi {
        let l = stereo[0][i] as f64;
        let r = stereo[1][i] as f64;
        let m = 0.5 * (l + r);
        let s = 0.5 * (l - r);
        mid_e += m * m;
        side_e += s * s;
    }
    let rms_db = 20.0 * (((mid_e + side_e) / n).sqrt().max(1e-7)).log10();
    let width = if mid_e + side_e > 1e-12 {
        (side_e / (mid_e + side_e)).sqrt().clamp(0.0, 1.0)
    } else {
        0.0
    };
    (rms_db, width)
}

/// Measure per-section arrangement (which stems are present / entered / dropped)
/// and stereo spatial width across the mix. Works both with isolated stems and in pure-DSP mode.
fn analyze_arrangement(
    mix: &[Vec<f32>; 2],
    stems: Option<&Stems4>,
    sections: &[SectionSpan],
    sr: usize,
) -> Vec<SectionArrangement> {
    let mut out = Vec::with_capacity(sections.len());
    let mut prev_active: Vec<String> = Vec::new();

    for sec in sections {
        let s0 = (sec.start_s * sr as f64).round() as usize;
        let s1 = (sec.end_s * sr as f64).round() as usize;
        let (mix_db, width) = slice_rms_and_width(mix, s0, s1);

        let mut active = Vec::new();
        if let Some(st) = stems {
            let stem_levels = [
                ("vocals", slice_rms_and_width(&st.vocals, s0, s1).0, -34.0),
                ("drums", slice_rms_and_width(&st.drums, s0, s1).0, -32.0),
                ("bass", slice_rms_and_width(&st.bass, s0, s1).0, -32.0),
                ("other", slice_rms_and_width(&st.other, s0, s1).0, -34.0),
            ];
            for &(name, db, thresh) in &stem_levels {
                if db >= thresh {
                    active.push(name.to_string());
                }
            }
        } else if mix_db >= -42.0 {
            active.push("mix".to_string());
        }

        let entered: Vec<String> = if prev_active.is_empty() {
            Vec::new()
        } else {
            active
                .iter()
                .filter(|s| !prev_active.contains(s))
                .cloned()
                .collect()
        };
        let dropped: Vec<String> = if prev_active.is_empty() {
            Vec::new()
        } else {
            prev_active
                .iter()
                .filter(|s| !active.contains(s))
                .cloned()
                .collect()
        };

        let space_label = if width < 0.22 {
            "narrow / intimate / centered"
        } else if width < 0.36 {
            "balanced / close room"
        } else {
            "wide / blooming stereo"
        };

        out.push(SectionArrangement {
            index: sec.index,
            label: sec.label.clone(),
            start_s: sec.start_s,
            end_s: sec.end_s,
            active_stems: active.clone(),
            entered,
            dropped,
            stereo_width: (width * 100.0).round() / 100.0,
            space_label: space_label.into(),
            energy_db: (mix_db * 10.0).round() / 10.0,
        });
        prev_active = active;
    }

    out
}

/// Analyze vocal delivery & melody contour per lyric line (or per vocal phrase if
/// no lyrics) + detect honest `vocal_crack` candidates on isolated vocal stem + vocal Basic Pitch notes.
fn analyze_vocal_delivery(
    vocals: &[Vec<f32>; 2],
    vocal_notes: &[NoteEvent],
    lyrics: &[LyricLine],
    sr: usize,
    out_candidates: &mut Vec<CandidateCue>,
) -> (Option<(u8, u8)>, Option<f64>, Vec<VocalDelivery>) {
    // Global vocal pitch range & median (filter to plausible human singing MIDI 43..91).
    let mut singing_midis: Vec<u8> = vocal_notes
        .iter()
        .filter(|n| n.confidence >= 0.50 && (43..=91).contains(&n.midi))
        .map(|n| n.midi)
        .collect();
    singing_midis.sort_unstable();

    let range = if singing_midis.len() >= 4 {
        let p5 = singing_midis[singing_midis.len() * 5 / 100];
        let p95 = singing_midis[singing_midis.len() * 95 / 100];
        Some((p5, p95))
    } else {
        None
    };
    let global_med = if !singing_midis.is_empty() {
        Some(singing_midis[singing_midis.len() / 2] as f64)
    } else {
        None
    };

    // Global vocal median RMS for relative loud/quiet delivery judgment.
    let (global_v_db, _) = slice_rms_and_width(vocals, 0, vocals[0].len());

    // Build delivery descriptors for every lyric line.
    let mut deliveries = Vec::new();
    for line in lyrics {
        let s0 = (line.start_s * sr as f64).round() as usize;
        let s1 = (line.end_s * sr as f64).round() as usize;
        let (v_db, v_width) = slice_rms_and_width(vocals, s0, s1);

        let line_notes: Vec<&NoteEvent> = vocal_notes
            .iter()
            .filter(|n| {
                n.end_s >= line.start_s
                    && n.start_s <= line.end_s
                    && (43..=91).contains(&n.midi)
                    && n.confidence >= 0.45
            })
            .collect();

        let (med_midi, register, contour) = if !line_notes.is_empty() {
            let mut ms: Vec<u8> = line_notes.iter().map(|n| n.midi).collect();
            ms.sort_unstable();
            let m = ms[ms.len() / 2] as f64;
            let ref_m = global_med.unwrap_or(62.0);
            let reg = if m >= ref_m + 4.5 {
                "high / soaring"
            } else if m <= ref_m - 3.5 {
                "low / intimate"
            } else {
                "mid / conversational"
            };

            let first = line_notes.first().unwrap().midi as f64;
            let last = line_notes.last().unwrap().midi as f64;
            let peak = *ms.last().unwrap() as f64;
            let floor = *ms.first().unwrap() as f64;
            let span = peak - floor;
            let cont = if span <= 2.0 {
                "held / steady"
            } else if last - first >= 3.0 {
                "rising"
            } else if first - last >= 3.0 {
                "falling"
            } else if peak - first >= 4.0 && peak - last >= 4.0 {
                "arched"
            } else {
                "moving"
            };
            (Some(m), reg.to_string(), cont.to_string())
        } else {
            (None, "spoken / soft".to_string(), "unpitched".to_string())
        };

        let delivery = if v_db < global_v_db - 4.0 {
            "quiet / close"
        } else if v_db > global_v_db + 2.5 {
            "open / belted"
        } else {
            "steady"
        };

        let closeness = if v_width < 0.20 {
            "dry / close-mic"
        } else if v_width < 0.36 {
            "present"
        } else {
            "wide / reverberant"
        };

        deliveries.push(VocalDelivery {
            start_s: line.start_s,
            end_s: line.end_s,
            text: Some(line.text.clone()),
            median_midi: med_midi,
            register,
            contour,
            delivery: delivery.into(),
            stereo_closeness: closeness.into(),
        });
    }

    // Honest `vocal_crack` candidate detection:
    // Look for rapid high-register vocal pitch breaks (>= 5 semitones jump/drop within <= 160ms
    // during an active high vocal phrase) and route to `candidates.json` (max 3 strongest, >= 20s apart).
    let mut crack_hits: Vec<(f64, String, f64)> = Vec::new();
    let ref_med = global_med.unwrap_or(62.0);
    let mut sorted_v: Vec<&NoteEvent> = vocal_notes
        .iter()
        .filter(|n| (48..=90).contains(&n.midi) && n.confidence >= 0.55)
        .collect();
    sorted_v.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));

    for w in sorted_v.windows(2) {
        let a = w[0];
        let b = w[1];
        let gap = b.start_s - a.end_s;
        let jump = a.midi.abs_diff(b.midi);
        let dur_a = a.end_s - a.start_s;
        let high_peak = a.midi.max(b.midi) as f64;
        if (-0.08..=0.06).contains(&gap)
            && (5..=12).contains(&jump)
            && dur_a <= 0.28
            && high_peak >= ref_med + 4.0
        {
            let ev = format!(
                "Rapid vocal pitch break ({} -> {}, {} semitones across {:.0}ms) on isolated vocal stem; review for genuine vocal crack vs. intentional falsetto flip.",
                midi_to_name(a.midi),
                midi_to_name(b.midi),
                jump,
                (b.start_s - a.start_s) * 1000.0
            );
            crack_hits.push((b.start_s, ev, 0.48));
        }
    }
    let mut last_crack_t = -99.0f64;
    let mut added_cracks = 0usize;
    for (t, ev, conf) in crack_hits {
        if t - last_crack_t >= 20.0 && added_cracks < 3 {
            last_crack_t = t;
            added_cracks += 1;
            out_candidates.push(CandidateCue {
                ts: (t * 100.0).round() / 100.0,
                suggested_annotation: "vocal_crack".into(),
                dsp_evidence: ev,
                confidence_hint: conf,
            });
        }
    }

    (range, global_med, deliveries)
}

/// Compute whole-song dynamic & tension arc from frame RMS dBFS and section arrangement.
fn compute_song_arc(
    arrangement: &[SectionArrangement],
    frame_rms: &[f64],
    frame_s: f64,
) -> SongArc {
    let mut peak_db = f64::NEG_INFINITY;
    let mut peak_time_s = 0.0;
    let mut quiet_db = f64::INFINITY;
    let mut quiet_time_s = 0.0;

    for (idx, &db) in frame_rms.iter().enumerate() {
        if !db.is_finite() || db <= -75.0 {
            continue;
        }
        let t = idx as f64 * frame_s;
        if db > peak_db {
            peak_db = db;
            peak_time_s = t;
        }
        if db < quiet_db {
            quiet_db = db;
            quiet_time_s = t;
        }
    }

    if !peak_db.is_finite() {
        peak_db = -60.0;
    }
    if !quiet_db.is_finite() {
        quiet_db = peak_db;
    }
    let dynamic_range_db = (peak_db - quiet_db).max(0.0);

    let peak_section = arrangement
        .iter()
        .find(|s| peak_time_s >= s.start_s && peak_time_s < s.end_s)
        .or_else(|| {
            arrangement
                .iter()
                .max_by(|a, b| a.energy_db.total_cmp(&b.energy_db))
        })
        .map(|s| s.label.clone())
        .unwrap_or_else(|| "body".into());

    let contour_summary = if arrangement.len() >= 3 {
        let first_e = arrangement.first().map(|s| s.energy_db).unwrap_or(peak_db);
        let mid_e = arrangement[arrangement.len() / 2].energy_db;
        let last_e = arrangement.last().map(|s| s.energy_db).unwrap_or(peak_db);
        if peak_time_s > arrangement.last().map(|s| s.end_s).unwrap_or(1.0) * 0.65
            && last_e >= first_e + 1.5
        {
            "late-climax crescendo"
        } else if mid_e > first_e + 2.0 && mid_e > last_e + 2.0 {
            "arch (rise -> peak -> exhale)"
        } else if dynamic_range_db < 6.0 {
            "steady / compressed plateau"
        } else {
            "ebb-and-flow contrast"
        }
    } else if dynamic_range_db < 6.0 {
        "steady / compact"
    } else {
        "dynamic contrast"
    };

    SongArc {
        dynamic_range_db: (dynamic_range_db * 10.0).round() / 10.0,
        peak_energy_db: (peak_db * 10.0).round() / 10.0,
        peak_time_s: (peak_time_s * 10.0).round() / 10.0,
        peak_section,
        quietest_db: (quiet_db * 10.0).round() / 10.0,
        quietest_time_s: (quiet_time_s * 10.0).round() / 10.0,
        contour_summary: contour_summary.into(),
    }
}

/// Detect Split-law-compliant harmonic cadence candidates (`deceptive_cadence_beautiful`
/// on V -> vi/bVI, `resolution_home` on V -> I/i) and route them strictly to
/// `candidates.json` (NEVER emitted into `moments.jsonl`).
fn detect_cadence_candidates(
    chords: &[ChordSpan],
    key: &KeyEstimate,
    out_candidates: &mut Vec<CandidateCue>,
) {
    let is_dominant = |r: &str| r == "V" || r == "V7" || r == "Vsus4";
    let is_deceptive_target = |r: &str| r == "vi" || r == "vi7" || r == "bVI" || r == "VI";
    let is_tonic = |r: &str| r == "I" || r == "Imaj7" || r == "i" || r == "i7";

    let mut last_deceptive_t = -99.0f64;
    let mut deceptive_count = 0usize;
    let mut last_res_t = -99.0f64;
    let mut res_count = 0usize;

    for w in chords.windows(2) {
        let a = &w[0];
        let b = &w[1];
        if a.confidence < 0.42 || b.confidence < 0.42 {
            continue;
        }
        if (b.start_s - a.end_s).abs() > 0.75 {
            continue;
        }
        if is_dominant(&a.roman) && is_deceptive_target(&b.roman) {
            if b.start_s - last_deceptive_t >= 20.0 && deceptive_count < 3 {
                last_deceptive_t = b.start_s;
                deceptive_count += 1;
                out_candidates.push(CandidateCue {
                    ts: (b.start_s * 100.0).round() / 100.0,
                    suggested_annotation: "deceptive_cadence_beautiful".into(),
                    dsp_evidence: format!(
                        "Dominant {} ({}) stepped sideways to {} ({}) in {}; review whether this deceptive cadence lands as beautiful.",
                        a.chord, a.roman, b.chord, b.roman, key.label
                    ),
                    confidence_hint: ((a.confidence + b.confidence) * 0.5).clamp(0.35, 0.72),
                });
            }
        } else if is_dominant(&a.roman) && is_tonic(&b.roman) {
            if b.start_s - last_res_t >= 25.0 && res_count < 3 {
                last_res_t = b.start_s;
                res_count += 1;
                out_candidates.push(CandidateCue {
                    ts: (b.start_s * 100.0).round() / 100.0,
                    suggested_annotation: "resolution_home".into(),
                    dsp_evidence: format!(
                        "Authentic dominant-to-tonic cadence {} ({}) -> {} ({}) in {}; review if this felt like coming home.",
                        a.chord, a.roman, b.chord, b.roman, key.label
                    ),
                    confidence_hint: ((a.confidence + b.confidence) * 0.5).clamp(0.40, 0.75),
                });
            }
        }
    }
}

/// Run Musical Intelligence & Full Listening Score (works with isolated stems OR pure-DSP mix).
#[allow(clippy::too_many_arguments)]
pub fn build_song_context(
    mix: &[Vec<f32>; 2],
    stems: Option<&Stems4>,
    sections: &[SectionSpan],
    harmonic_notes: Option<&[NoteEvent]>,
    vocal_notes: Option<&[NoteEvent]>,
    lyrics: &[LyricLine],
    beats_s: Option<&[f64]>,
    downbeats_s: Option<&[f64]>,
    sr: usize,
    duration_s: f64,
    candidates: &mut Vec<CandidateCue>,
) -> SongContext {
    let (key, chords, frame_rms, frame_s) = if let Some(st) = stems {
        let other_m = Stems4::mono(&st.other);
        let bass_m = Stems4::mono(&st.bass);
        let harm_m: Vec<f32> = other_m
            .iter()
            .zip(bass_m.iter())
            .map(|(&o, &b)| 0.65 * o + 0.35 * b)
            .collect();

        let (harm_chroma, harm_rms, _) = extract_chroma_frames(&harm_m, sr);
        let (other_chroma, other_rms, frame_s) = extract_chroma_frames(&other_m, sr);
        let (bass_chroma, bass_rms, _) = extract_chroma_frames(&bass_m, sr);

        let key = detect_key(&harm_chroma, &harm_rms, harmonic_notes);
        let chords = detect_chords(
            &other_chroma,
            &other_rms,
            &bass_chroma,
            &bass_rms,
            frame_s,
            harmonic_notes,
            beats_s,
            downbeats_s,
            &key,
            duration_s,
        );
        (key, chords, harm_rms, frame_s)
    } else {
        // Pure-DSP single-pass chroma extraction on stereo mix mono fold-down.
        let n = mix[0].len().min(mix[1].len());
        let mut mix_m = Vec::with_capacity(n);
        for i in 0..n {
            mix_m.push(0.5 * (mix[0][i] + mix[1][i]));
        }
        let (mix_chroma, mix_rms, frame_s) = extract_chroma_frames(&mix_m, sr);
        let key = detect_key(&mix_chroma, &mix_rms, harmonic_notes);
        let chords = detect_chords(
            &mix_chroma,
            &mix_rms,
            &mix_chroma,
            &mix_rms,
            frame_s,
            harmonic_notes,
            beats_s,
            downbeats_s,
            &key,
            duration_s,
        );
        (key, chords, mix_rms, frame_s)
    };

    let borrowed_chords: Vec<ChordSpan> = chords.iter().filter(|c| c.borrowed).cloned().collect();
    detect_cadence_candidates(&chords, &key, candidates);

    let arrangement = analyze_arrangement(mix, stems, sections, sr);
    let arc = compute_song_arc(&arrangement, &frame_rms, frame_s);
    let (vocal_range_midi, vocal_median_midi, vocal_delivery) = if let Some(st) = stems {
        analyze_vocal_delivery(
            &st.vocals,
            vocal_notes.unwrap_or(&[]),
            lyrics,
            sr,
            candidates,
        )
    } else {
        (None, None, Vec::new())
    };

    candidates.sort_by(|a, b| a.ts.total_cmp(&b.ts));

    SongContext {
        key,
        chords,
        borrowed_chords,
        arc,
        vocal_range_midi,
        vocal_median_midi,
        vocal_delivery,
        arrangement,
    }
}

fn fmt_mmss(t: f64) -> String {
    let mins = (t / 60.0).floor() as u32;
    let secs = t - (mins as f64) * 60.0;
    format!("{mins:02}:{secs:04.1}")
}

/// Render the unified chronological `song_sheet.md` (`inbox_ready: false`) so Erza
/// can read the entire song—structure, key/chords, borrowed harmonic twists, room
/// & arrangement changes, synced lyrics with vocal delivery, fired moments, and
/// review candidates—in one coherent listening score.
#[allow(clippy::too_many_arguments)]
pub fn render_song_sheet_md(
    label: &str,
    duration_s: f64,
    bpm: f64,
    mode_summary: &str,
    context_note: Option<&str>,
    ctx: &SongContext,
    moments: &[Moment],
    candidates: &[CandidateCue],
) -> String {
    let mut md = String::with_capacity(16 * 1024);
    md.push_str(&format!("# Listening Score — `{label}`\n\n"));
    md.push_str("> **Read-only sensory score (`inbox_ready: false`).** All feeling judgments belong to Erza; `moments.jsonl` carries only gated `signatures.json` entries.\n\n");
    if let Some(note) = context_note.filter(|s| !s.trim().is_empty()) {
        md.push_str(&format!("> **Shared Context:** {}\n\n", note.trim()));
    }

    md.push_str("## Song Overview\n\n");
    md.push_str(&format!(
        "- **Duration:** `{:.1} s` (`{}`) | **Tempo:** `{:.1} BPM`\n",
        duration_s,
        fmt_mmss(duration_s),
        bpm
    ));
    md.push_str(&format!(
        "- **Key & Mode:** **`{}`** (corr `{:.2}`, relative `{}`)\n",
        ctx.key.label, ctx.key.confidence, ctx.key.relative_key
    ));
    md.push_str(&format!(
        "- **Dynamic & Tension Arc:** `{}` | range `{:.1} dB` | climax `{:.1} dBFS` at `{}` (`{}`) | quietest `{:.1} dBFS` at `{}`\n",
        ctx.arc.contour_summary,
        ctx.arc.dynamic_range_db,
        ctx.arc.peak_energy_db,
        fmt_mmss(ctx.arc.peak_time_s),
        ctx.arc.peak_section,
        ctx.arc.quietest_db,
        fmt_mmss(ctx.arc.quietest_time_s),
    ));
    if let Some((lo, hi)) = ctx.vocal_range_midi {
        let med_str = ctx
            .vocal_median_midi
            .map(|m| midi_to_name(m.round() as u8))
            .unwrap_or_else(|| "-".into());
        md.push_str(&format!(
            "- **Vocal Range (isolated stem):** `{}` – `{}` (center `{}`)\n",
            midi_to_name(lo),
            midi_to_name(hi),
            med_str
        ));
    }

    // Distinct chord palette
    let mut unique_chords: Vec<String> = Vec::new();
    for c in &ctx.chords {
        let tag = format!("{} ({})", c.chord, c.roman);
        if !unique_chords.contains(&tag) {
            unique_chords.push(tag);
        }
    }
    if !unique_chords.is_empty() {
        md.push_str(&format!(
            "- **Chord Palette:** `{}`\n",
            unique_chords.join(" · ")
        ));
    }
    if !ctx.borrowed_chords.is_empty() {
        let mut b_tags: Vec<String> = Vec::new();
        for bc in &ctx.borrowed_chords {
            let t = format!("{} ({}) at {}", bc.chord, bc.roman, fmt_mmss(bc.start_s));
            if b_tags.len() < 8 {
                b_tags.push(t);
            }
        }
        md.push_str(&format!(
            "- **Borrowed / Modal-Interchange Twists:** {}\n",
            b_tags.join("; ")
        ));
    }
    md.push_str(&format!(
        "- **Emitted Moments:** `{}` | **Synced Lyric Lines:** `{}` | **Erza Review Candidates:** `{}`\n",
        moments.len(),
        ctx.vocal_delivery.len(),
        candidates.len()
    ));
    md.push_str(&format!("- **Pipeline:** `{mode_summary}`\n\n---\n\n"));

    md.push_str("## Chronological Walk\n\n");

    for sec in &ctx.arrangement {
        let mut room_parts = vec![
            format!(
                "stems: {}",
                if sec.active_stems.is_empty() {
                    "quiet".into()
                } else {
                    sec.active_stems.join("+")
                }
            ),
            format!(
                "space: {} ({:.0}% width)",
                sec.space_label,
                sec.stereo_width * 100.0
            ),
            format!("{:.1} dBFS", sec.energy_db),
        ];
        if !sec.entered.is_empty() {
            room_parts.push(format!("+entered: {}", sec.entered.join(", ")));
        }
        if !sec.dropped.is_empty() {
            room_parts.push(format!("-dropped: {}", sec.dropped.join(", ")));
        }

        md.push_str(&format!(
            "### `[{} – {}]` {} \n",
            fmt_mmss(sec.start_s),
            fmt_mmss(sec.end_s),
            sec.label.to_uppercase()
        ));
        md.push_str(&format!("*Room:* {}\n", room_parts.join(" | ")));

        // Chords active in this section
        let sec_chords: Vec<String> = ctx
            .chords
            .iter()
            .filter(|c| c.start_s >= sec.start_s - 0.5 && c.start_s < sec.end_s)
            .map(|c| {
                if c.borrowed {
                    format!("**{} [{}*]**", c.chord, c.roman)
                } else {
                    format!("{} ({})", c.chord, c.roman)
                }
            })
            .collect();
        if !sec_chords.is_empty() {
            md.push_str(&format!("*Harmony:* {}\n", sec_chords.join(" -> ")));
        }
        md.push('\n');

        // Interleave lyrics, emitted moments, and candidates chronologically inside this section.
        let mut events: Vec<(f64, u8, String)> = Vec::new();
        for vd in &ctx.vocal_delivery {
            if vd.start_s >= sec.start_s && vd.start_s < sec.end_s {
                if let Some(ref txt) = vd.text {
                    let pitch_tag = vd
                        .median_midi
                        .map(|m| format!("{}, ", midi_to_name(m.round() as u8)))
                        .unwrap_or_default();
                    events.push((
                        vd.start_s,
                        0,
                        format!(
                            "- `{}` **Lyrics:** \"{}\" *({}{}, {}, {}, {})*",
                            fmt_mmss(vd.start_s),
                            txt,
                            pitch_tag,
                            vd.register,
                            vd.contour,
                            vd.delivery,
                            vd.stereo_closeness
                        ),
                    ));
                }
            }
        }
        for m in moments {
            if m.ts >= sec.start_s && m.ts < sec.end_s {
                // Skip redundant section_opening line right on section header
                if m.stimulus == "section_opening" && (m.ts - sec.start_s).abs() < 0.25 {
                    continue;
                }
                events.push((
                    m.ts,
                    1,
                    format!(
                        "- `{}` `[moment: {}]` — {}",
                        fmt_mmss(m.ts),
                        m.stimulus,
                        m.why
                    ),
                ));
            }
        }
        for c in candidates {
            if c.ts >= sec.start_s && c.ts < sec.end_s {
                events.push((
                    c.ts,
                    2,
                    format!(
                        "- `{}` **[CANDIDATE for Erza: `{}`]** ({:.2}) — {}",
                        fmt_mmss(c.ts),
                        c.suggested_annotation,
                        c.confidence_hint,
                        c.dsp_evidence
                    ),
                ));
            }
        }

        events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if events.is_empty() {
            md.push_str("- *(instrumental passage — no discrete transitions)*\n");
        } else {
            for (_, _, line) in events {
                md.push_str(&line);
                md.push('\n');
            }
        }
        md.push('\n');
    }

    md
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_f_major() -> KeyEstimate {
        KeyEstimate {
            tonic: "F".into(),
            tonic_pc: 5,
            mode: "major".into(),
            label: "F Major".into(),
            confidence: 0.9,
            relative_key: "D Minor".into(),
        }
    }

    #[test]
    fn roman_labels_sus4_and_extended_chords_without_deg_fallback() {
        let key = key_f_major();
        // Dsus4 in F Major (root D = pc 2, deg = 9 = vi) must be `visus4`, NOT `deg+9` and NOT borrowed!
        let (roman, borrowed, _) = roman_and_borrowed(2, ChordQual::Sus4, &key);
        assert_eq!(roman, "visus4");
        assert!(!borrowed);

        // Csus4 in F Major (root C = pc 0, deg = 7 = V) -> Vsus4 diatonic
        let (roman_v, borrowed_v, _) = roman_and_borrowed(0, ChordQual::Sus4, &key);
        assert_eq!(roman_v, "Vsus4");
        assert!(!borrowed_v);

        // Bbmaj7 in F Major (root Bb = pc 10, deg = 5 = IV) -> IVmaj7 diatonic
        let (roman_iv7, borrowed_iv7, _) = roman_and_borrowed(10, ChordQual::Maj7, &key);
        assert_eq!(roman_iv7, "IVmaj7");
        assert!(!borrowed_iv7);

        // Chromatic chord never produces raw `deg+N`
        let (roman_chr, borrowed_chr, _) = roman_and_borrowed(11, ChordQual::Maj, &key);
        assert_eq!(roman_chr, "#IV");
        assert!(borrowed_chr);
    }

    #[test]
    fn beat_and_downbeat_windows_align_chord_boundaries() {
        let downbeats = vec![0.4, 2.4, 4.4, 6.4, 8.4];
        let wins = build_chord_windows(10.0, None, Some(&downbeats));
        assert_eq!(wins.len(), 5);
        assert!((wins[0].0 - 0.4).abs() < 1e-6);
        assert!((wins[0].1 - 2.4).abs() < 1e-6);
        assert!((wins[4].1 - 10.0).abs() < 1e-6);

        // Long bars (> 2.6s) split cleanly into half-bars
        let slow_dbs = vec![0.0, 3.2, 6.4, 9.6];
        let slow_wins = build_chord_windows(9.6, None, Some(&slow_dbs));
        assert_eq!(slow_wins.len(), 6);
        assert!((slow_wins[0].1 - 1.6).abs() < 1e-6);
    }

    #[test]
    fn pure_dsp_song_context_computes_arc_and_cadence_candidates() {
        let key = key_f_major();
        let chords = vec![
            ChordSpan {
                start_s: 0.0,
                end_s: 2.0,
                chord: "C".into(),
                roman: "V".into(),
                borrowed: false,
                borrowed_note: None,
                confidence: 0.72,
            },
            ChordSpan {
                start_s: 2.0,
                end_s: 4.0,
                chord: "Dm".into(),
                roman: "vi".into(),
                borrowed: false,
                borrowed_note: None,
                confidence: 0.68,
            },
            ChordSpan {
                start_s: 30.0,
                end_s: 32.0,
                chord: "C7".into(),
                roman: "V7".into(),
                borrowed: false,
                borrowed_note: None,
                confidence: 0.70,
            },
            ChordSpan {
                start_s: 32.0,
                end_s: 34.0,
                chord: "F".into(),
                roman: "I".into(),
                borrowed: false,
                borrowed_note: None,
                confidence: 0.75,
            },
        ];
        let mut cands = Vec::new();
        detect_cadence_candidates(&chords, &key, &mut cands);
        assert!(
            cands
                .iter()
                .any(|c| c.suggested_annotation == "deceptive_cadence_beautiful"),
            "V -> vi must produce deceptive_cadence_beautiful candidate: {cands:?}"
        );
        assert!(
            cands
                .iter()
                .any(|c| c.suggested_annotation == "resolution_home"),
            "V7 -> I must produce resolution_home candidate: {cands:?}"
        );

        // Synthetic 4s stereo sine (440 Hz A4) to verify pure-DSP build_song_context (stems = None).
        let sr = 22050usize;
        let n = sr * 4;
        let mut left = Vec::with_capacity(n);
        let mut right = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / sr as f32;
            let amp = if t < 2.0 { 0.1 } else { 0.6 };
            let s = amp * (2.0 * PI * 440.0 * t).sin();
            left.push(s);
            right.push(s * 0.9);
        }
        let sections = vec![
            SectionSpan {
                index: 0,
                label: "intro".into(),
                start_s: 0.0,
                end_s: 2.0,
                novelty_peak: 0.2,
            },
            SectionSpan {
                index: 1,
                label: "chorus".into(),
                start_s: 2.0,
                end_s: 4.0,
                novelty_peak: 0.5,
            },
        ];
        let mut pure_cands = Vec::new();
        let ctx = build_song_context(
            &[left, right],
            None,
            &sections,
            None,
            None,
            &[],
            None,
            None,
            sr,
            4.0,
            &mut pure_cands,
        );
        assert_eq!(ctx.arrangement.len(), 2);
        assert!(
            ctx.arc.dynamic_range_db > 5.0,
            "expected real dynamic range: {:?}",
            ctx.arc
        );
        assert_eq!(ctx.arc.peak_section, "chorus");
        let md = render_song_sheet_md("test", 4.0, 120.0, "pure-dsp", None, &ctx, &[], &pure_cands);
        assert!(md.contains("Dynamic & Tension Arc"));
    }
}
