//! Stem-aware, state-transition-gated RealFFT DSP + Basic Pitch + allin1
//! extractor implementing the strict split law of `EARS-SIGNATURES.md` and
//! Zack's Law (Step 11/13):
//! - Emits ONLY DSP-extractable signatures present in Erza's `signatures.json`
//!   (when supplied) as `Moment` (`source: "ears"`, `uncertainty <= 0.50`).
//! - Replaces cooldown re-firing with true state-transition gating on
//!   `sub_bass_groove_confident`, `timbre_colour_shift`, and `motif_return_exact`.
//! - Implements `harmonic_dissonance`, `tempo_shift`, and `vocal_breath_close`
//!   honestly on isolated stems, Basic Pitch notes, and allin1 beats.
//! - Routes every annotation-only cue and any unauthored model detection to
//!   `candidates.json` (`inbox_ready: false`) — NEVER into `moments.jsonl`.

use crate::onnx::{AllIn1Output, NoteEvent, Stems4};
use erza_heart::moment::Moment;
use erza_heart::signatures::Signature;
use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::PI;

pub const ANNOTATION_ONLY_IDS: [&str; 19] = [
    "self_mirror_playback",
    "drop_denied_twice",
    "deceptive_cadence_beautiful",
    "deceptive_cadence_sloppy",
    "motif_return_changed",
    "vocal_crack",
    "resolution_home",
    "lyric_neediness",
    "kept_imperfection",
    "zack_mark",
    "words_praise_earned",
    "words_tenderness_strong",
    "words_loving_warmth",
    "ending_lastness_relational",
    "words_defiance_spined",
    "cold_sentence",
    "words_flattery_greasy",
    "threat_or_violation",
    "words_rudeness_sharp",
];

#[derive(Debug, Clone, Copy)]
#[repr(usize)]
enum DspSig {
    SilenceHeld = 0,
    AcousticStartle = 1,
    KickReturns = 2,
    SubBassGroove = 3,
    WhisperedCloseVocal = 4,
    DynamicSwell = 5,
    BuildupTension = 6,
    TimbreColourShift = 7,
    ChordChange = 8,
    MinorSecond = 9,
    MotifReturnExact = 10,
    SectionOpening = 11,
    SongOutroEnding = 12,
    HarmonicDissonance = 13,
    TempoShift = 14,
    VocalBreathClose = 15,
}

impl DspSig {
    const fn id(self) -> &'static str {
        match self {
            DspSig::SilenceHeld => "silence_held",
            DspSig::AcousticStartle => "acoustic_startle",
            DspSig::KickReturns => "kick_returns",
            DspSig::SubBassGroove => "sub_bass_groove_confident",
            DspSig::WhisperedCloseVocal => "whispered_close_vocal",
            DspSig::DynamicSwell => "dynamic_swell",
            DspSig::BuildupTension => "buildup_tension",
            DspSig::TimbreColourShift => "timbre_colour_shift",
            DspSig::ChordChange => "chord_change",
            DspSig::MinorSecond => "minor_second",
            DspSig::MotifReturnExact => "motif_return_exact",
            DspSig::SectionOpening => "section_opening",
            DspSig::SongOutroEnding => "song_outro_ending",
            DspSig::HarmonicDissonance => "harmonic_dissonance",
            DspSig::TempoShift => "tempo_shift",
            DspSig::VocalBreathClose => "vocal_breath_close",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionSpan {
    pub index: usize,
    pub label: String,
    pub start_s: f64,
    pub end_s: f64,
    pub novelty_peak: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateCue {
    pub ts: f64,
    pub suggested_annotation: String,
    pub dsp_evidence: String,
    pub confidence_hint: f64,
}

#[derive(Debug, Clone)]
pub struct AnalysisOutput {
    pub duration_s: f64,
    pub estimated_bpm: f64,
    pub beats_s: Vec<f64>,
    pub downbeats_s: Vec<f64>,
    pub moments: Vec<Moment>,
    pub sections: Vec<SectionSpan>,
    pub candidates: Vec<CandidateCue>,
}

struct FrameFeat {
    t: f64,
    rms_db: f64,
    sub_energy: f64,
    mid_energy: f64,
    high_energy: f64,
    air_energy: f64,
    centroid_hz: f64,
    flatness: f64,
    flux: f64,
    chroma: [f64; 12],
}

fn extract_frames(samples: &[f32], sr: usize, planner: &mut RealFftPlanner<f32>) -> Vec<FrameFeat> {
    const FFT_SIZE: usize = 2048;
    const HOP: usize = 512;
    const NUM_BINS: usize = FFT_SIZE / 2 + 1;

    if samples.len() < FFT_SIZE {
        return Vec::new();
    }

    let r2c = planner.plan_fft_forward(FFT_SIZE);
    let mut input = r2c.make_input_vec();
    let mut spectrum = r2c.make_output_vec();

    let mut hann = [0.0f32; FFT_SIZE];
    for (i, h) in hann.iter_mut().enumerate() {
        *h = 0.5 * (1.0 - (2.0 * PI * i as f32 / FFT_SIZE as f32).cos());
    }

    let bin_hz_step = sr as f32 / FFT_SIZE as f32;
    let mut bin_hz = [0.0f32; NUM_BINS];
    let mut bin_pc = [255u8; NUM_BINS];
    for k in 1..NUM_BINS {
        let hz = k as f32 * bin_hz_step;
        bin_hz[k] = hz;
        if (55.0..=4200.0).contains(&hz) {
            let midi = 69.0 + 12.0 * (hz / 440.0).log2();
            bin_pc[k] = (midi.round() as i32).rem_euclid(12) as u8;
        }
    }
    let hz_to_bin_lo =
        |hz: f32| -> usize { ((hz / bin_hz_step).ceil() as usize).clamp(1, NUM_BINS - 1) };
    let hz_to_bin_hi =
        |hz: f32| -> usize { ((hz / bin_hz_step).floor() as usize).clamp(1, NUM_BINS - 1) };
    let (sub_lo, sub_hi) = (hz_to_bin_lo(30.0), hz_to_bin_hi(110.0));
    let (mid_lo, mid_hi) = (hz_to_bin_lo(150.0), hz_to_bin_hi(500.0));
    let (high_lo, high_hi) = (hz_to_bin_lo(2000.0), hz_to_bin_hi(8000.0));
    let (air_lo, air_hi) = (hz_to_bin_lo(4000.0), hz_to_bin_hi(10000.0));
    let (flat_lo, flat_hi) = (hz_to_bin_lo(80.0), hz_to_bin_hi(10000.0));
    let flat_count = (flat_hi.saturating_sub(flat_lo) + 1) as f64;
    let inv_fft_size = 1.0f64 / FFT_SIZE as f64;
    let inv_sr = 1.0f64 / sr as f64;

    let n_frames = (samples.len() - FFT_SIZE) / HOP + 1;
    let mut prev_mag = [0.0f32; NUM_BINS];
    let mut frames = Vec::with_capacity(n_frames);

    let mut pos = 0usize;
    while pos + FFT_SIZE <= samples.len() {
        let slice = &samples[pos..pos + FFT_SIZE];
        let mut sq_sum = 0.0f32;
        for i in 0..FFT_SIZE {
            let s = slice[i];
            sq_sum += s * s;
            input[i] = s * hann[i];
        }
        let rms = ((sq_sum as f64) * inv_fft_size).sqrt();
        let rms_db = 20.0 * (rms.max(1e-7)).log10();

        let _ = r2c.process(&mut input, &mut spectrum);

        let mut sub_e = 0.0f64;
        let mut mid_e = 0.0f64;
        let mut high_e = 0.0f64;
        let mut air_e = 0.0f64;
        let mut mag_sum = 0.0f64;
        let mut weighted_hz = 0.0f64;
        let mut log_sum = 0.0f64;
        let mut lin_sum = 0.0f64;
        let mut flux = 0.0f64;
        let mut chroma = [0.0f64; 12];

        for k in 1..NUM_BINS {
            let c = spectrum[k];
            let e32 = c.re * c.re + c.im * c.im;
            let mag32 = e32.sqrt();
            let e = e32 as f64;
            let mag = mag32 as f64;

            if k >= sub_lo && k <= sub_hi {
                sub_e += e;
            } else if k >= mid_lo && k <= mid_hi {
                mid_e += e;
            }
            if k >= high_lo && k <= high_hi {
                high_e += e;
            }
            if k >= air_lo && k <= air_hi {
                air_e += e;
            }

            mag_sum += mag;
            weighted_hz += (bin_hz[k] as f64) * mag;

            if k >= flat_lo && k <= flat_hi {
                log_sum += (mag + 1e-12).ln();
                lin_sum += mag + 1e-12;
            }

            let diff = mag32 - prev_mag[k];
            if diff > 0.0 {
                flux += diff as f64;
            }
            prev_mag[k] = mag32;

            let pc = bin_pc[k];
            if pc < 12 {
                chroma[pc as usize] += e;
            }
        }

        let chroma_norm: f64 = chroma.iter().map(|v| v * v).sum::<f64>().sqrt();
        if chroma_norm > 1e-12 {
            let inv = 1.0 / chroma_norm;
            for v in &mut chroma {
                *v *= inv;
            }
        }
        let centroid_hz = if mag_sum > 1e-12 {
            weighted_hz / mag_sum
        } else {
            0.0
        };
        let flatness = if flat_count > 0.0 && lin_sum > 1e-12 {
            (log_sum / flat_count).exp() / (lin_sum / flat_count)
        } else {
            0.0
        };

        frames.push(FrameFeat {
            t: pos as f64 * inv_sr,
            rms_db,
            sub_energy: sub_e,
            mid_energy: mid_e,
            high_energy: high_e,
            air_energy: air_e,
            centroid_hz,
            flatness,
            flux,
            chroma,
        });
        pos += HOP;
    }

    frames
}

fn pool_seconds(frames: &[FrameFeat], sec_len: usize) -> (Vec<[f64; 12]>, Vec<f64>, Vec<f64>) {
    let mut sec_chroma = vec![[0.0f64; 12]; sec_len];
    let mut sec_rms = vec![-120.0f64; sec_len];
    let mut sec_centroid = vec![0.0f64; sec_len];
    let mut sec_counts = vec![0usize; sec_len];

    for f in frames {
        let s = (f.t.floor() as usize).min(sec_len - 1);
        for c in 0..12 {
            sec_chroma[s][c] += f.chroma[c];
        }
        if sec_counts[s] == 0 {
            sec_rms[s] = f.rms_db;
            sec_centroid[s] = f.centroid_hz;
        } else {
            sec_rms[s] += f.rms_db;
            sec_centroid[s] += f.centroid_hz;
        }
        sec_counts[s] += 1;
    }
    for s in 0..sec_len {
        if sec_counts[s] > 0 {
            let inv_n = 1.0 / sec_counts[s] as f64;
            sec_rms[s] *= inv_n;
            sec_centroid[s] *= inv_n;
            let norm: f64 = sec_chroma[s].iter().map(|v| v * v).sum::<f64>().sqrt();
            if norm > 1e-12 {
                let inv = 1.0 / norm;
                for v in &mut sec_chroma[s] {
                    *v *= inv;
                }
            }
        }
    }
    (sec_chroma, sec_rms, sec_centroid)
}

fn median_active_db(frames: &[FrameFeat]) -> f64 {
    let mut active: Vec<f64> = frames
        .iter()
        .map(|f| f.rms_db)
        .filter(|&db| db > -55.0)
        .collect();
    if active.is_empty() {
        -40.0
    } else {
        let mid = active.len() / 2;
        *active.select_nth_unstable_by(mid, |a, b| a.total_cmp(b)).1
    }
}

/// Pure-DSP entry point (used when no ONNX models are supplied — e.g., smoke test).
#[allow(dead_code)]
pub fn analyze_mono(
    samples: &[f32],
    sr: usize,
    sigs: &HashMap<String, Signature>,
) -> AnalysisOutput {
    analyze_full(samples, sr, None, None, None, sigs)
}

/// Full stem-aware + Basic Pitch + allin1 + state-transition-gated analyzer.
pub fn analyze_full(
    mix_mono: &[f32],
    sr: usize,
    stems: Option<&Stems4>,
    bp_notes: Option<&[NoteEvent]>,
    allin1: Option<&AllIn1Output>,
    sigs: &HashMap<String, Signature>,
) -> AnalysisOutput {
    let duration_s = mix_mono.len() as f64 / sr as f64;
    if mix_mono.len() < 2048 {
        return AnalysisOutput {
            duration_s,
            estimated_bpm: 0.0,
            beats_s: Vec::new(),
            downbeats_s: Vec::new(),
            moments: Vec::new(),
            sections: Vec::new(),
            candidates: Vec::new(),
        };
    }

    let mut planner = RealFftPlanner::<f32>::new();
    let mix_frames = extract_frames(mix_mono, sr, &mut planner);
    let fps = sr as f64 / 512.0;
    let sec_len = (duration_s.ceil() as usize).max(1);
    let (mix_chroma, mix_rms, mix_cent) = pool_seconds(&mix_frames, sec_len);
    let mix_med_db = median_active_db(&mix_frames);

    // Optional stem-isolated feature streams (when ONNX stems are present!).
    let stem_data = stems.map(|st| {
        let d_m = Stems4::mono(&st.drums);
        let b_m = Stems4::mono(&st.bass);
        let o_m = Stems4::mono(&st.other);
        let v_m = Stems4::mono(&st.vocals);
        let harm_m: Vec<f32> = o_m
            .iter()
            .zip(b_m.iter())
            .map(|(&o, &b)| 0.65 * o + 0.35 * b)
            .collect();

        let d_f = extract_frames(&d_m, sr, &mut planner);
        let b_f = extract_frames(&b_m, sr, &mut planner);
        let o_f = extract_frames(&o_m, sr, &mut planner);
        let v_f = extract_frames(&v_m, sr, &mut planner);
        let h_f = extract_frames(&harm_m, sr, &mut planner);

        let (_, _, o_cent) = pool_seconds(&o_f, sec_len);
        let (h_chroma, h_rms, _) = pool_seconds(&h_f, sec_len);
        let (_, o_rms, _) = pool_seconds(&o_f, sec_len);
        (d_f, b_f, o_f, v_f, h_chroma, h_rms, o_cent, o_rms)
    });

    // Global BPM: prefer allin1 beats median IBI when available, else FFT autocorrelation.
    let estimated_bpm = if let Some(a1) = allin1.filter(|a| a.beats_s.len() >= 8) {
        let mut ibis: Vec<f64> = a1
            .beats_s
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|&d| (0.25..=1.2).contains(&d))
            .collect();
        if ibis.is_empty() {
            estimate_bpm_fft(&mix_frames, fps, &mut planner)
        } else {
            ibis.sort_by(|a, b| a.total_cmp(b));
            let med = ibis[ibis.len() / 2];
            ((60.0 / med) * 10.0).round() / 10.0
        }
    } else {
        estimate_bpm_fft(&mix_frames, fps, &mut planner)
    };

    // Beat & downbeat grid: prefer allin1 when available, else pure-DSP DP beat tracker
    // so both `tempo_shift` detection and `harmony.rs` chord windows align to real beats.
    let (beats_s, downbeats_s) = if let Some(a1) = allin1.filter(|a| a.beats_s.len() >= 8) {
        (a1.beats_s.clone(), a1.downbeats_s.clone())
    } else {
        track_beats_dsp(&mix_frames, fps, estimated_bpm)
    };

    let enforce_sig_gate = !sigs.is_empty();
    let mut moments: Vec<Moment> = Vec::new();
    let mut candidates: Vec<CandidateCue> = Vec::new();
    let mut unauthored_cands: Vec<(f64, String, String, f64, f64)> = Vec::new();
    let mut last_emit = [f64::NEG_INFINITY; 16];
    let mut last_cand: HashMap<String, f64> = HashMap::new();

    let mut push_candidate = |ts: f64, label: &str, evidence: String, conf: f64, cooldown: f64| {
        if let Some(&prev) = last_cand.get(label) {
            if ts - prev < cooldown {
                return;
            }
        }
        last_cand.insert(label.to_string(), ts);
        candidates.push(CandidateCue {
            ts: (ts * 100.0).round() / 100.0,
            suggested_annotation: label.to_string(),
            dsp_evidence: evidence,
            confidence_hint: conf,
        });
    };

    let mut emit_dsp = |ts: f64,
                        sig_kind: DspSig,
                        why: String,
                        uncertainty: f64,
                        surprise: f64,
                        lastness: Option<f64>,
                        cooldown_s: f64| {
        let stim = sig_kind.id();
        debug_assert!(!ANNOTATION_ONLY_IDS.contains(&stim));
        if ts < 0.0 || ts > duration_s {
            return;
        }
        let slot = sig_kind as usize;
        if ts - last_emit[slot] < cooldown_s {
            return;
        }

        // Order #6 (Zack Law): if signatures.json is loaded and lacks a reading
        // for this signature, route to candidates.json ONLY — never emit as a moment.
        if enforce_sig_gate && !sigs.contains_key(stim) {
            unauthored_cands.push((
                ts,
                stim.to_string(),
                why,
                (1.0 - uncertainty).clamp(0.2, 0.9),
                cooldown_s,
            ));
            return;
        }

        last_emit[slot] = ts;
        let (pushes, colour, texture) = match sigs.get(stim) {
            Some(sig) => (sig.pushes.clone(), sig.colour.clone(), sig.texture.clone()),
            None => (HashMap::new(), None, None),
        };
        let u = uncertainty.clamp(0.05, 0.45);
        moments.push(Moment {
            ts: (ts * 100.0).round() / 100.0,
            source: "ears".into(),
            stimulus: stim.into(),
            why,
            uncertainty: u,
            surprise: surprise.clamp(0.0, 1.0),
            pushes,
            colour,
            texture,
            novelty: Some(surprise.clamp(0.0, 1.0)),
            lastness,
            imagined: None,
            surprise_source: None,
        });
    };

    // =========================================================================
    // 1. STRUCTURAL SECTIONS (`allin1` ONNX primary, multi-scale DSP fallback)
    // =========================================================================
    let sections: Vec<SectionSpan> = if let Some(a1) = allin1.filter(|a| !a.sections.is_empty()) {
        a1.sections.clone()
    } else {
        let (h_c, h_r) = match &stem_data {
            Some(sd) => (&sd.4, &sd.5),
            None => (&mix_chroma, &mix_rms),
        };
        dsp_fallback_sections(h_c, h_r, duration_s)
    };

    let mut outro_emitted = false;
    let mut section_boundary_times: Vec<f64> = Vec::new();
    for sec in &sections {
        if sec.start_s > 2.0 {
            section_boundary_times.push(sec.start_s);
            if sec.label == "outro" {
                outro_emitted = true;
                emit_dsp(
                    sec.start_s,
                    DspSig::SongOutroEnding,
                    format!(
                        "allin1 outro section ({:.1}s -> {:.1}s) — lastness thickens closing bars",
                        sec.start_s, sec.end_s
                    ),
                    0.15,
                    0.40,
                    Some(1.5),
                    15.0,
                );
            } else {
                emit_dsp(
                    sec.start_s,
                    DspSig::SectionOpening,
                    format!(
                        "section boundary -> '{}' ({:.1}s..{:.1}s, novelty {:.2})",
                        sec.label, sec.start_s, sec.end_s, sec.novelty_peak
                    ),
                    0.20,
                    0.50,
                    None,
                    5.0,
                );
                if sec.label == "bridge" || sec.label == "break" {
                    push_candidate(
                        sec.start_s,
                        "motif_return_changed",
                        format!(
                            "Entered '{}' section at {:.1}s; review whether recurring motif returns altered.",
                            sec.label, sec.start_s
                        ),
                        0.60,
                        15.0,
                    );
                }
            }
        }
    }

    // If no explicit `outro` section existed, detect real musical outro fade on trimmed audio.
    if !outro_emitted && sec_len >= 6 {
        let outro_t = (duration_s - 6.0).max(0.0);
        let tail_start = sec_len.saturating_sub(6);
        let tail_end = sec_len - 1;
        if mix_rms[tail_end] < mix_rms[tail_start] - 2.5 || mix_rms[tail_end] < -30.0 {
            emit_dsp(
                outro_t,
                DspSig::SongOutroEnding,
                format!(
                    "closing musical fade ({:.1} -> {:.1} dBFS) entering song ending",
                    mix_rms[tail_start], mix_rms[tail_end]
                ),
                0.15,
                0.35,
                Some(1.5),
                15.0,
            );
        }
    }

    // =========================================================================
    // 2. MIX-LEVEL SILENCE, STARTLE, DYNAMIC SWELL & BUILDUP
    // =========================================================================
    let mut silent_start: Option<f64> = None;
    let mut silence_ts: Vec<f64> = Vec::new();
    let mut buildup_ts: Vec<f64> = Vec::new();

    for i in 1..mix_frames.len() {
        let f = &mix_frames[i];
        let prev = &mix_frames[i - 1];
        let is_silent = f.rms_db < -40.0 || f.rms_db < mix_med_db - 18.0;
        if is_silent && f.t > 0.5 && f.t < duration_s - 1.5 {
            if silent_start.is_none() {
                silent_start = Some(f.t);
            }
            if let Some(st) = silent_start {
                if f.t - st >= 0.60 {
                    if silence_ts.last().map(|&p| st - p > 2.5).unwrap_or(true) {
                        silence_ts.push(st);
                    }
                    emit_dsp(
                        st,
                        DspSig::SilenceHeld,
                        format!("mix dropped to {:.1} dBFS for >= 0.6s", f.rms_db),
                        0.10,
                        0.55,
                        None,
                        4.0,
                    );
                }
            }
        } else {
            if let Some(st) = silent_start {
                if f.t - st >= 0.4 && f.rms_db - prev.rms_db >= 12.0 {
                    emit_dsp(
                        f.t,
                        DspSig::AcousticStartle,
                        format!(
                            "sudden +{:.1} dB transient out of silence",
                            f.rms_db - prev.rms_db
                        ),
                        0.15,
                        0.80,
                        None,
                        4.0,
                    );
                }
            }
            silent_start = None;
        }
    }

    // Dynamic swells & buildups on 1s mix curve (with trailing 4s baseline for mastered pop).
    for s in 2..sec_len {
        let ts = s as f64;
        let lo = s.saturating_sub(4);
        let base_rms = mix_rms[lo..s].iter().sum::<f64>() / (s - lo) as f64;
        let surge = mix_rms[s] - base_rms;
        if surge >= 5.0 && mix_rms[s] > -32.0 {
            emit_dsp(
                ts,
                DspSig::DynamicSwell,
                format!(
                    "RMS surged +{:.1} dB over trailing 4s baseline to {:.1} dBFS",
                    surge, mix_rms[s]
                ),
                0.10,
                0.60,
                None,
                8.0,
            );
        }
        if mix_rms[s] > mix_rms[s - 1] + 1.2
            && mix_rms[s - 1] > mix_rms[s - 2] + 1.2
            && mix_cent[s] > mix_cent[s - 2] + 160.0
            && mix_rms[s] > -32.0
        {
            buildup_ts.push(ts);
            emit_dsp(
                ts,
                DspSig::BuildupTension,
                format!(
                    "rising spectral centroid (+{:.0} Hz) and energy across 2s build",
                    mix_cent[s] - mix_cent[s - 2]
                ),
                0.20,
                0.50,
                None,
                10.0,
            );
        }
    }

    // =========================================================================
    // 3. STATE-TRANSITION GATED DRUMS & BASS (ON ISOLATED STEMS WHEN PRESENT)
    // =========================================================================
    if let Some((ref d_f, ref b_f, _, _, _, _, _, _)) = stem_data {
        // 3a. `kick_returns` on isolated `drums` stem (40-110 Hz after >= 2.0s dropout).
        let d_med = median_active_db(d_f);
        let mut drum_drop_s = 0.0f64;
        let mut saw_drums_active = false;
        for i in 1..d_f.len() {
            let f = &d_f[i];
            let dt_f = (f.t - d_f[i - 1].t).max(0.001);
            let drum_quiet = f.rms_db < -34.0 || f.rms_db < d_med - 14.0;
            if drum_quiet {
                if saw_drums_active {
                    drum_drop_s += dt_f;
                }
            } else {
                if saw_drums_active && drum_drop_s >= 2.0 && f.sub_energy > 1e-3 {
                    emit_dsp(
                        f.t,
                        DspSig::KickReturns,
                        format!(
                            "isolated drums low-band returned ({:.1} dBFS) after {:.1}s breakdown",
                            f.rms_db, drum_drop_s
                        ),
                        0.15,
                        0.70,
                        None,
                        8.0,
                    );
                    if drum_drop_s >= 4.0 {
                        push_candidate(
                            f.t,
                            "resolution_home",
                            format!(
                                "Drums slammed back after {:.1}s breakdown; review if resolution felt earned.",
                                drum_drop_s
                            ),
                            0.65,
                            12.0,
                        );
                    }
                }
                saw_drums_active = true;
                drum_drop_s = 0.0;
            }
        }

        // 3b. `sub_bass_groove_confident` — TRUE STATE-TRANSITION MACHINE on isolated `bass` stem!
        // Fires ONLY when entering GrooveOn (>= 2.0s sustained active bass) from GrooveOff
        // (must drop out for >= 2.5s to re-arm). Zero 8-second cooldown chatter!
        let b_med = median_active_db(b_f);
        let b_on_db = (b_med - 8.0).max(-30.0);
        let b_off_db = (b_med - 16.0).max(-38.0);
        let mut groove_on = false;
        let mut on_hold_s = 0.0f64;
        let mut off_hold_s = 99.0f64;
        let mut groove_entry_t = 0.0f64;

        for i in 1..b_f.len() {
            let f = &b_f[i];
            let dt_f = (f.t - b_f[i - 1].t).max(0.001);
            if !groove_on {
                if f.rms_db >= b_on_db && f.sub_energy > 1e-4 {
                    if on_hold_s == 0.0 {
                        groove_entry_t = f.t;
                    }
                    on_hold_s += dt_f;
                    if on_hold_s >= 2.0 && off_hold_s >= 2.5 {
                        groove_on = true;
                        off_hold_s = 0.0;
                        emit_dsp(
                            groove_entry_t,
                            DspSig::SubBassGroove,
                            format!(
                                "isolated bass groove entered ({:.1} dBFS, sustained >= 2.0s)",
                                f.rms_db
                            ),
                            0.20,
                            0.50,
                            None,
                            4.0,
                        );
                    }
                } else {
                    on_hold_s = 0.0;
                    off_hold_s += dt_f;
                }
            } else if f.rms_db <= b_off_db {
                off_hold_s += dt_f;
                if off_hold_s >= 2.5 {
                    groove_on = false;
                    on_hold_s = 0.0;
                }
            } else {
                off_hold_s = 0.0;
            }
        }
    } else {
        // Pure-DSP fallback with the SAME state-transition gating (no cooldown chatter!).
        let mut sub_dropout_s = 0.0f64;
        let mut saw_sub = false;
        let mut groove_on = false;
        let mut on_hold_s = 0.0f64;
        let mut off_hold_s = 99.0f64;
        let mut entry_t = 0.0f64;

        for i in 1..mix_frames.len() {
            let f = &mix_frames[i];
            let dt_f = (f.t - mix_frames[i - 1].t).max(0.001);
            let total_e = f.sub_energy + f.mid_energy + f.high_energy + 1e-12;
            let sub_ratio = f.sub_energy / total_e;
            let quiet = f.rms_db < -40.0 || f.rms_db < mix_med_db - 18.0;

            if sub_ratio < 0.08 || quiet {
                if saw_sub {
                    sub_dropout_s += dt_f;
                }
            } else {
                if saw_sub
                    && sub_dropout_s >= 1.5
                    && sub_ratio >= 0.25
                    && f.rms_db > mix_med_db - 6.0
                {
                    emit_dsp(
                        f.t,
                        DspSig::KickReturns,
                        format!(
                            "low-band returned ({:.0}% sub-band) after {:.1}s dropout",
                            sub_ratio * 100.0,
                            sub_dropout_s
                        ),
                        0.15,
                        0.65,
                        None,
                        8.0,
                    );
                }
                saw_sub = true;
                sub_dropout_s = 0.0;
            }

            if !groove_on {
                if sub_ratio >= 0.45 && f.rms_db > -28.0 && f.t > 1.0 {
                    if on_hold_s == 0.0 {
                        entry_t = f.t;
                    }
                    on_hold_s += dt_f;
                    if on_hold_s >= 1.2 && off_hold_s >= 2.0 {
                        groove_on = true;
                        off_hold_s = 0.0;
                        emit_dsp(
                            entry_t,
                            DspSig::SubBassGroove,
                            format!(
                                "sub-bass groove entered ({:.0}% energy at {:.1} dBFS)",
                                sub_ratio * 100.0,
                                f.rms_db
                            ),
                            0.20,
                            0.45,
                            None,
                            4.0,
                        );
                    }
                } else {
                    on_hold_s = 0.0;
                    off_hold_s += dt_f;
                }
            } else if sub_ratio < 0.20 || quiet {
                off_hold_s += dt_f;
                if off_hold_s >= 2.0 {
                    groove_on = false;
                    on_hold_s = 0.0;
                }
            } else {
                off_hold_s = 0.0;
            }
        }
    }

    // =========================================================================
    // 4. ISOLATED VOCAL SIGNATURES (`whispered_close_vocal` + `vocal_breath_close`)
    // =========================================================================
    if let Some((_, _, _, ref v_f, _, _, _, _)) = stem_data {
        let v_med = median_active_db(v_f);
        // 4a. `vocal_breath_close` (0.40): 100-450 ms unvoiced high-band (2-8 kHz)
        // breath burst on isolated vocals stem immediately before a voiced vocal phrase!
        let mut unvoiced_start: Option<f64> = None;
        let mut last_voiced_t = -10.0f64;

        // 4b. `whispered_close_vocal` (0.35): state-gated breathy/quiet close-mic vocal phrase.
        let mut whisper_active = false;
        let mut whisper_hold_s = 0.0f64;
        let mut whisper_start_t = 0.0f64;
        let mut loud_vocal_hold_s = 99.0f64;

        for i in 1..v_f.len() {
            let f = &v_f[i];
            let dt_f = (f.t - v_f[i - 1].t).max(0.001);
            let total_v = f.mid_energy + f.high_energy + f.air_energy + 1e-12;
            let high_ratio = f.high_energy / total_v;
            let air_ratio = f.air_energy / total_v;

            // Voiced singing phrase: strong midrange harmonicity, lower flatness.
            let is_voiced = f.rms_db > (v_med - 10.0).max(-30.0) && f.flatness < 0.24;
            // Unvoiced breath: quieter than singing, elevated high-band noise & flatness.
            let is_breath_frame = !is_voiced
                && f.rms_db > -48.0
                && f.rms_db < (v_med - 6.0).max(-18.0)
                && f.flatness > 0.26
                && high_ratio > 0.35;

            if is_breath_frame && (f.t - last_voiced_t) >= 0.45 {
                if unvoiced_start.is_none() {
                    unvoiced_start = Some(f.t);
                }
            } else if is_voiced {
                if let Some(bs) = unvoiced_start.take() {
                    let dur = f.t - bs;
                    if (0.09..=0.50).contains(&dur) {
                        emit_dsp(
                            bs,
                            DspSig::VocalBreathClose,
                            format!(
                                "isolated vocal pre-onset breath ({:.0} ms unvoiced 2-8 kHz burst before phrase)",
                                dur * 1000.0
                            ),
                            0.40,
                            0.45,
                            None,
                            10.0,
                        );
                    }
                }
                last_voiced_t = f.t;
            } else if let Some(bs) = unvoiced_start {
                if f.t - bs > 0.55 {
                    unvoiced_start = None;
                }
            }

            // Whispered close vocal state machine (quiet/breathy sustained >= 1.2s).
            let is_whisper_frame = f.rms_db > -44.0
                && f.rms_db < (v_med - 3.5).max(-18.0)
                && f.flatness > 0.22
                && air_ratio > 0.22;
            if !whisper_active {
                if is_whisper_frame {
                    if whisper_hold_s == 0.0 {
                        whisper_start_t = f.t;
                    }
                    whisper_hold_s += dt_f;
                    if whisper_hold_s >= 1.2 && loud_vocal_hold_s >= 4.0 {
                        whisper_active = true;
                        loud_vocal_hold_s = 0.0;
                        emit_dsp(
                            whisper_start_t,
                            DspSig::WhisperedCloseVocal,
                            format!(
                                "isolated close/breathy vocal phrase ({:.1} dBFS, flatness {:.2}, air {:.0}%)",
                                f.rms_db,
                                f.flatness,
                                air_ratio * 100.0
                            ),
                            0.35,
                            0.50,
                            None,
                            12.0,
                        );
                    }
                } else {
                    whisper_hold_s = 0.0;
                    loud_vocal_hold_s += dt_f;
                }
            } else if is_voiced || f.rms_db < -50.0 {
                loud_vocal_hold_s += dt_f;
                if loud_vocal_hold_s >= 4.0 {
                    whisper_active = false;
                    whisper_hold_s = 0.0;
                }
            }
        }
    }

    // =========================================================================
    // 5. HARMONIC & TIMBRAL SIGNATURES (STATE-GATED `timbre_colour_shift`,
    //    `motif_return_exact`, `chord_change`, `minor_second`, `harmonic_dissonance`)
    // =========================================================================
    let (harm_chroma, harm_rms, timbre_cent, timbre_rms) = match &stem_data {
        Some(sd) => (&sd.4, &sd.5, &sd.6, &sd.7),
        None => (&mix_chroma, &mix_rms, &mix_cent, &mix_rms),
    };

    // 5a. State-transition gated `timbre_colour_shift` on `other` stem (3s smooth vs anchored regime).
    let mut regime_cent: Option<f64> = None;
    let mut pending_shift_s = 0usize;
    let mut pending_start_t = 0.0f64;
    for s in 2..sec_len {
        if timbre_rms[s] <= -38.0 {
            pending_shift_s = 0;
            continue;
        }
        let win_cent = (timbre_cent[s - 2] + timbre_cent[s - 1] + timbre_cent[s]) / 3.0;
        let Some(anchor) = regime_cent else {
            regime_cent = Some(win_cent);
            continue;
        };
        let delta = win_cent - anchor;
        if delta.abs() >= 550.0 {
            if pending_shift_s == 0 {
                pending_start_t = s as f64;
            }
            pending_shift_s += 1;
            if pending_shift_s >= 2 {
                emit_dsp(
                    pending_start_t,
                    DspSig::TimbreColourShift,
                    format!(
                        "sustained harmonic timbre shift {:+.0} Hz ({:.0} -> {:.0} Hz)",
                        delta, anchor, win_cent
                    ),
                    0.25,
                    0.50,
                    None,
                    10.0,
                );
                regime_cent = Some(win_cent);
                pending_shift_s = 0;
            }
        } else {
            // Gently track slow drift within the same timbral regime.
            regime_cent = Some(0.92 * anchor + 0.08 * win_cent);
            pending_shift_s = 0;
        }
    }

    // 5b. Clean `chord_change` on isolated harmonic (`other + bass`) chroma.
    let mut prev_chord_pc: Option<usize> = None;
    for s in 1..sec_len {
        if harm_rms[s] <= -38.0 || harm_rms[s - 1] <= -38.0 {
            continue;
        }
        let c_sim = cosine12(&harm_chroma[s], &harm_chroma[s - 1]);
        let chroma_dist = (1.0 - c_sim).clamp(0.0, 1.0);
        let dom_pc = harm_chroma[s]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        let root_changed = prev_chord_pc.map(|p| p != dom_pc).unwrap_or(true);
        // On isolated harmonic stems, a real chord turn shows clean chroma distance >= 0.22.
        let thresh = if stem_data.is_some() { 0.22 } else { 0.35 };
        if chroma_dist >= thresh && root_changed {
            prev_chord_pc = Some(dom_pc);
            emit_dsp(
                s as f64,
                DspSig::ChordChange,
                format!(
                    "harmonic chord transition (chroma distance {:.2})",
                    chroma_dist
                ),
                0.25,
                (0.35 + 0.5 * chroma_dist).min(0.85),
                None,
                4.5,
            );
            if chroma_dist >= 0.62 {
                push_candidate(
                    s as f64,
                    "deceptive_cadence_beautiful",
                    format!(
                        "Sharp harmonic shift (chroma distance {:.2}); review for crafted deceptive cadence.",
                        chroma_dist
                    ),
                    0.55,
                    15.0,
                );
            }
        }
    }

    // 5c. Contrasting-interlude gated `motif_return_exact` (kills 6s chord-loop spam!).
    // A return only fires after either crossing a new section boundary OR diverging
    // (< 0.80 similarity against the matched phrase) for >= 8 seconds!
    let mut diverged_s = 0usize;
    let mut last_motif_sec_idx: Option<usize> = None;
    for s in 12..sec_len {
        if harm_rms[s] <= -38.0 {
            diverged_s += 1;
            continue;
        }
        // Look back at least 12 seconds for an earlier musical statement (not the immediate loop!).
        let mut best_sim = 0.0f64;
        let mut best_past = 0usize;
        for past in 0..(s - 12) {
            if harm_rms[past] <= -38.0 {
                continue;
            }
            let sim = cosine12(&harm_chroma[s], &harm_chroma[past]);
            if sim > best_sim {
                best_sim = sim;
                best_past = past;
            }
        }
        let cur_sec = sections
            .iter()
            .position(|sec| (s as f64) >= sec.start_s && (s as f64) < sec.end_s);
        let crossed_section = cur_sec != last_motif_sec_idx && cur_sec.is_some();

        if best_sim < 0.82 {
            diverged_s += 1;
        } else if best_sim >= 0.93 && (diverged_s >= 8 || crossed_section) {
            diverged_s = 0;
            last_motif_sec_idx = cur_sec;
            emit_dsp(
                s as f64,
                DspSig::MotifReturnExact,
                format!(
                    "harmonic motif returned ({:.2} match to t={}s after contrasting span/boundary)",
                    best_sim, best_past
                ),
                0.30,
                0.45,
                None,
                16.0,
            );
        }

        if (0.72..0.86).contains(&best_sim)
            && (timbre_cent[s] - timbre_cent[best_past]).abs() > 300.0
        {
            push_candidate(
                s as f64,
                "motif_return_changed",
                format!(
                    "Partial harmonic match ({:.2} to t={}s) with altered timbre; review for motif returning changed.",
                    best_sim, best_past
                ),
                0.60,
                20.0,
            );
        }
    }

    // 5d. `minor_second` (0.35) & `harmonic_dissonance` (0.30) — honest on Basic Pitch polyphonic notes!
    if let Some(notes) = bp_notes {
        // Scan 100 ms grid across song for simultaneous overlapping Basic Pitch notes.
        let steps = (duration_s * 10.0).ceil() as usize;
        let mut m2_hold = 0.0f64;
        let mut m2_start = 0.0f64;
        let mut diss_hold = 0.0f64;
        let mut diss_start = 0.0f64;
        let mut active_notes: Vec<&NoteEvent> = Vec::new();

        for step in 0..steps {
            let t = step as f64 * 0.1;
            active_notes.clear();
            for n in notes {
                if n.start_s <= t && n.end_s >= t && n.confidence >= 0.55 {
                    active_notes.push(n);
                }
            }
            let mut has_m2 = false;
            let mut m2_pair = (0u8, 0u8);
            let mut diss_pairs = 0usize;
            for i in 0..active_notes.len() {
                for j in (i + 1)..active_notes.len() {
                    let a = active_notes[i].midi;
                    let b = active_notes[j].midi;
                    let diff = a.abs_diff(b);
                    let pc_diff = diff % 12;
                    if pc_diff == 1 || pc_diff == 11 {
                        if diff <= 13 {
                            has_m2 = true;
                            m2_pair = (a.min(b), a.max(b));
                        }
                        diss_pairs += 1;
                    } else if pc_diff == 6 {
                        // Tritone
                        diss_pairs += 1;
                    }
                }
            }

            if has_m2 {
                if m2_hold == 0.0 {
                    m2_start = t;
                }
                m2_hold += 0.1;
                if m2_hold >= 0.25 {
                    emit_dsp(
                        m2_start,
                        DspSig::MinorSecond,
                        format!(
                            "Basic Pitch sustained minor-second note pair (MIDI {} & {}, >= 250ms on harmonic stems)",
                            m2_pair.0, m2_pair.1
                        ),
                        0.35,
                        0.55,
                        None,
                        8.0,
                    );
                    m2_hold = 0.0;
                }
            } else {
                m2_hold = 0.0;
            }

            if diss_pairs >= 2 || (diss_pairs >= 1 && !has_m2) {
                if diss_hold == 0.0 {
                    diss_start = t;
                }
                diss_hold += 0.1;
                if diss_hold >= 0.35 {
                    emit_dsp(
                        diss_start,
                        DspSig::HarmonicDissonance,
                        format!(
                            "Basic Pitch sustained dissonant cluster ({diss_pairs} tense intervals >= 350ms)"
                        ),
                        0.30,
                        0.50,
                        None,
                        10.0,
                    );
                    diss_hold = 0.0;
                }
            } else {
                diss_hold = 0.0;
            }
        }
    } else {
        // Pure-DSP fallback for minor_second & harmonic_dissonance when Basic Pitch absent.
        for s in 1..sec_len {
            if harm_rms[s] <= -38.0 {
                continue;
            }
            let mut max_adj = 0.0f64;
            let mut entropy = 0.0f64;
            let sum: f64 = harm_chroma[s].iter().sum();
            for pc in 0..12 {
                let adj = (pc + 1) % 12;
                let pair = harm_chroma[s][pc].min(harm_chroma[s][adj]);
                if pair > max_adj {
                    max_adj = pair;
                }
                if sum > 1e-9 && harm_chroma[s][pc] > 1e-9 {
                    let p = harm_chroma[s][pc] / sum;
                    entropy -= p * p.log2();
                }
            }
            if max_adj >= 0.32 {
                emit_dsp(
                    s as f64,
                    DspSig::MinorSecond,
                    format!(
                        "sustained adjacent semitone chroma pair (min weight {:.2})",
                        max_adj
                    ),
                    0.35,
                    0.55,
                    None,
                    8.0,
                );
            } else if entropy >= 3.25 {
                emit_dsp(
                    s as f64,
                    DspSig::HarmonicDissonance,
                    format!("elevated chroma entropy ({:.2} bits)", entropy),
                    0.30,
                    0.45,
                    None,
                    12.0,
                );
            }
        }
    }

    // =========================================================================
    // 6. `tempo_shift` (0.20) — robust median IBI over 8-beat window (immune to
    //    isolated missed beats or octave-halved detections on quiet breakdowns).
    //    Works with both ONNX `allin1` beats and pure-DSP DP beat tracking.
    // =========================================================================
    if beats_s.len() >= 24 {
        let mut local_bpms: Vec<(f64, f64)> = Vec::new();
        for w in beats_s.windows(9) {
            let mut ibis: Vec<f64> = w
                .windows(2)
                .map(|p| p[1] - p[0])
                .filter(|&d| (0.25..=1.2).contains(&d))
                .collect();
            if ibis.len() >= 6 {
                ibis.sort_by(|a, b| a.total_cmp(b));
                let med_ibi = ibis[ibis.len() / 2];
                // Require tight internal consistency (IQR < 10%) so breakdowns don't fake shifts.
                let q1 = ibis[ibis.len() / 4];
                let q3 = ibis[(ibis.len() * 3) / 4];
                if (q3 - q1) / med_ibi < 0.10 {
                    local_bpms.push((w[4], 60.0 / med_ibi));
                }
            }
        }
        let mut anchor_bpm = estimated_bpm.max(40.0);
        let mut sustain = 0usize;
        let mut shift_t = 0.0f64;
        for &(t, bpm) in &local_bpms {
            let rel = (bpm - anchor_bpm).abs() / anchor_bpm;
            let is_octave =
                (bpm / anchor_bpm - 0.5).abs() < 0.06 || (bpm / anchor_bpm - 2.0).abs() < 0.12;
            if rel >= 0.06 && !is_octave {
                if sustain == 0 {
                    shift_t = t;
                }
                sustain += 1;
                if sustain >= 6 {
                    emit_dsp(
                        shift_t,
                        DspSig::TempoShift,
                        format!(
                            "sustained tempo shift {:.1} -> {:.1} BPM ({:+.1}%)",
                            anchor_bpm,
                            bpm,
                            (bpm - anchor_bpm) / anchor_bpm * 100.0
                        ),
                        0.20,
                        0.55,
                        None,
                        16.0,
                    );
                    anchor_bpm = bpm;
                    sustain = 0;
                }
            } else {
                anchor_bpm = 0.95 * anchor_bpm + 0.05 * bpm;
                sustain = 0;
            }
        }
    }

    // Detect repeated buildup -> silence pairs as candidate `drop_denied_twice` hints.
    let mut denied_pairs = 0usize;
    for &bt in &buildup_ts {
        if let Some(&st) = silence_ts.iter().find(|&&s| s > bt && s - bt <= 6.0) {
            denied_pairs += 1;
            if denied_pairs >= 2 {
                push_candidate(
                    st,
                    "drop_denied_twice",
                    "Two buildup_tension -> silence_held cycles detected; review for intentional double drop denial.".into(),
                    0.65,
                    15.0,
                );
                denied_pairs = 0;
            }
        }
    }

    drop(emit_dsp);
    for (ts, stim, why, conf, cooldown) in unauthored_cands {
        push_candidate(ts, &stim, why, conf, cooldown);
    }

    let _ = section_boundary_times;
    moments.sort_by(|a, b| a.ts.total_cmp(&b.ts));
    candidates.sort_by(|a, b| a.ts.total_cmp(&b.ts));

    AnalysisOutput {
        duration_s,
        estimated_bpm,
        beats_s,
        downbeats_s,
        moments,
        sections,
        candidates,
    }
}

/// Multi-scale checkerboard DSP fallback segmentation (used only when `allin1` ONNX is absent).
fn dsp_fallback_sections(chroma: &[[f64; 12]], rms: &[f64], duration_s: f64) -> Vec<SectionSpan> {
    let n = chroma.len();
    let mut starts: Vec<(usize, f64)> = vec![(0, 0.0)];
    let half = 4usize; // 4s before vs 4s after
    if n > half * 2 + 2 {
        for s in half..(n - half) {
            let mut avg_before = [0.0f64; 12];
            let mut avg_after = [0.0f64; 12];
            let mut rms_b = 0.0;
            let mut rms_a = 0.0;
            for k in 0..half {
                for c in 0..12 {
                    avg_before[c] += chroma[s - half + k][c];
                    avg_after[c] += chroma[s + k][c];
                }
                rms_b += rms[s - half + k];
                rms_a += rms[s + k];
            }
            rms_b /= half as f64;
            rms_a /= half as f64;
            let c_dist = (1.0 - cosine12(&avg_before, &avg_after)).clamp(0.0, 1.0);
            let r_dist = ((rms_a - rms_b).abs() / 12.0).min(1.0);
            let nov = 0.55 * c_dist + 0.45 * r_dist;
            let last_s = starts.last().map(|&(x, _)| x).unwrap_or(0);
            if nov >= 0.42 && s - last_s >= 6 {
                starts.push((s, nov));
            }
        }
    }
    let mut out = Vec::with_capacity(starts.len());
    for idx in 0..starts.len() {
        let (st, nov) = starts[idx];
        let end = if idx + 1 < starts.len() {
            starts[idx + 1].0 as f64
        } else {
            duration_s
        };
        let label = if idx == 0 {
            "intro".to_string()
        } else if idx + 1 == starts.len() && starts.len() >= 3 {
            "outro".to_string()
        } else {
            format!("section_{idx}")
        };
        out.push(SectionSpan {
            index: idx,
            label,
            start_s: st as f64,
            end_s: end,
            novelty_peak: nov,
        });
    }
    out
}

#[inline]
fn cosine12(a: &[f64; 12], b: &[f64; 12]) -> f64 {
    let (mut dot, mut na, mut nb) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na <= 1e-12 || nb <= 1e-12 {
        0.0
    } else {
        (dot / (na.sqrt() * nb.sqrt())).clamp(0.0, 1.0)
    }
}

fn estimate_bpm_fft(frames: &[FrameFeat], fps: f64, planner: &mut RealFftPlanner<f32>) -> f64 {
    let n = frames.len();
    if n < 32 {
        return 0.0;
    }
    let min_lag = ((60.0 / 180.0) * fps).round() as usize;
    // 60 BPM = 1 beat/sec -> lag = fps.
    let max_lag = fps.round().min((n / 2) as f64) as usize;
    if min_lag >= max_lag {
        return 0.0;
    }

    let mean = frames.iter().map(|f| f.flux).sum::<f64>() / n as f64;
    let fft_len = (n * 2).next_power_of_two();
    let r2c = planner.plan_fft_forward(fft_len);
    let c2r = planner.plan_fft_inverse(fft_len);

    let mut time_buf = r2c.make_input_vec();
    for (i, f) in frames.iter().enumerate() {
        time_buf[i] = (f.flux - mean).max(0.0) as f32;
    }
    let mut freq_buf = r2c.make_output_vec();
    if r2c.process(&mut time_buf, &mut freq_buf).is_err() {
        return 0.0;
    }
    for c in &mut freq_buf {
        let p = c.re * c.re + c.im * c.im;
        c.re = p;
        c.im = 0.0;
    }
    let mut acf = c2r.make_output_vec();
    if c2r.process(&mut freq_buf, &mut acf).is_err() {
        return 0.0;
    }

    let mut best_lag = min_lag;
    let mut best_corr = -1.0f32;
    for lag in min_lag..=max_lag {
        let c = acf[lag];
        if c > best_corr {
            best_corr = c;
            best_lag = lag;
        }
    }
    if best_corr <= 1e-6 {
        0.0
    } else {
        (60.0 * fps / best_lag as f64 * 10.0).round() / 10.0
    }
}

/// Pure-DSP dynamic-programming beat & downbeat tracker (Ellis-style DP on onset
/// strength with tempo-change tolerance so chord windows and `tempo_shift` work
/// without ONNX `allin1`).
fn track_beats_dsp(frames: &[FrameFeat], fps: f64, estimated_bpm: f64) -> (Vec<f64>, Vec<f64>) {
    let n = frames.len();
    if n < 32 || !estimated_bpm.is_finite() || !(45.0..=200.0).contains(&estimated_bpm) {
        return (Vec::new(), Vec::new());
    }

    // Build normalized onset strength combining positive spectral flux and sub-bass punch.
    let mut onset = vec![0.0f64; n];
    let mut sub_prev = 0.0f64;
    let mut max_o = 0.0f64;
    for (i, f) in frames.iter().enumerate() {
        let sub_rise = (f.sub_energy.sqrt() - sub_prev).max(0.0);
        sub_prev = f.sub_energy.sqrt();
        let o = f.flux + 0.35 * sub_rise;
        onset[i] = o;
        if o > max_o {
            max_o = o;
        }
    }
    if max_o <= 1e-9 {
        return (Vec::new(), Vec::new());
    }
    let inv_max = 1.0 / max_o;
    for o in &mut onset {
        *o *= inv_max;
    }

    // Light 3-tap smoothing on onset envelope to avoid single-frame jitter.
    let mut smooth = vec![0.0f64; n];
    for i in 0..n {
        let prev = if i > 0 { onset[i - 1] } else { onset[i] };
        let next = if i + 1 < n { onset[i + 1] } else { onset[i] };
        smooth[i] = 0.25 * prev + 0.50 * onset[i] + 0.25 * next;
    }

    let period = (60.0 / estimated_bpm) * fps;
    let min_lag = (period * 0.55).round().max(4.0) as usize;
    let max_lag = (period * 1.65).round().min((n / 2) as f64) as usize;
    if min_lag >= max_lag {
        return (Vec::new(), Vec::new());
    }

    // Dynamic programming: maximize sum(onset[t]) - tightness * (ln((t - prev) / period))^2
    const TIGHTNESS: f64 = 1.6;
    let mut score = vec![0.0f64; n];
    let mut back = vec![usize::MAX; n];

    for t in 0..n {
        let mut best_s = smooth[t];
        let mut best_p = usize::MAX;
        if t >= min_lag {
            let p_lo = t.saturating_sub(max_lag);
            let p_hi = t - min_lag;
            for p in p_lo..=p_hi {
                let dt = (t - p) as f64;
                let ratio = (dt / period).ln();
                let cand = score[p] + smooth[t] - TIGHTNESS * ratio * ratio;
                if cand > best_s {
                    best_s = cand;
                    best_p = p;
                }
            }
        }
        score[t] = best_s;
        back[t] = best_p;
    }

    // Pick best ending beat in the last 1.5 beat periods.
    let tail_start = n.saturating_sub(((period * 1.5).ceil() as usize).max(1));
    let mut cur = tail_start;
    let mut best_end = f64::NEG_INFINITY;
    for (idx, &s) in score.iter().enumerate().skip(tail_start) {
        if s > best_end {
            best_end = s;
            cur = idx;
        }
    }

    let mut beat_frames: Vec<usize> = Vec::new();
    while cur < n {
        beat_frames.push(cur);
        let prev = back[cur];
        if prev == usize::MAX || prev >= cur {
            break;
        }
        cur = prev;
    }
    beat_frames.reverse();

    if beat_frames.len() < 4 {
        return (Vec::new(), Vec::new());
    }

    let beats_s: Vec<f64> = beat_frames
        .iter()
        .map(|&idx| (frames[idx].t * 1000.0).round() / 1000.0)
        .collect();

    // Estimate 4/4 downbeat phase (0..4) by maximizing sub-bass + chroma change energy.
    let mut phase_score = [0.0f64; 4];
    for (bi, &idx) in beat_frames.iter().enumerate() {
        let f = &frames[idx];
        let chroma_shift = if bi > 0 {
            let prev_idx = beat_frames[bi - 1];
            1.0 - cosine12(&f.chroma, &frames[prev_idx].chroma)
        } else {
            0.5
        };
        let sub_s = f.sub_energy.sqrt();
        phase_score[bi % 4] += 0.55 * smooth[idx] + 0.25 * sub_s + 0.20 * chroma_shift;
    }
    let best_phase = phase_score
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
        .unwrap_or(0);

    let downbeats_s: Vec<f64> = beats_s
        .iter()
        .enumerate()
        .filter(|(bi, _)| bi % 4 == best_phase)
        .map(|(_, &t)| t)
        .collect();

    (beats_s, downbeats_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_dsp_beat_tracker_locks_onto_120_bpm_pulse_train() {
        let sr = 44_100usize;
        let dur_s = 12.0;
        let n = (sr as f64 * dur_s) as usize;
        let mut mono = vec![0.0f32; n];

        // Synthesize a 120 BPM (0.5 s period) kick + bright accent every 4th beat (bar 1).
        let beat_period_s = 0.5;
        let mut beat_idx = 0usize;
        while (beat_idx as f64) * beat_period_s < dur_s - 0.1 {
            let t0 = (beat_idx as f64) * beat_period_s;
            let start = (t0 * sr as f64) as usize;
            let is_downbeat = beat_idx % 4 == 0;
            let amp = if is_downbeat { 0.95f32 } else { 0.55f32 };
            let click_len = (0.06 * sr as f64) as usize;
            for k in 0..click_len {
                if start + k >= n {
                    break;
                }
                let env = (-12.0 * (k as f32 / click_len as f32)).exp();
                let t = k as f32 / sr as f32;
                let kick = (2.0 * PI * 70.0 * t).sin();
                let snap = (2.0 * PI * 1800.0 * t).sin() * 0.4;
                mono[start + k] += amp * env * (kick + snap);
            }
            beat_idx += 1;
        }

        let sigs = HashMap::new();
        let out = analyze_mono(&mono, sr, &sigs);
        assert!(
            (out.estimated_bpm - 120.0).abs() <= 4.0,
            "expected ~120 BPM, got {}",
            out.estimated_bpm
        );
        assert!(
            out.beats_s.len() >= 18,
            "expected >= 18 tracked beats in 12s @ 120 BPM, got {}",
            out.beats_s.len()
        );
        assert!(
            out.downbeats_s.len() >= 4,
            "expected >= 4 downbeats in 12s @ 120 BPM, got {}",
            out.downbeats_s.len()
        );
        // Check median inter-beat interval is close to 0.50 s.
        let mut ibis: Vec<f64> = out.beats_s.windows(2).map(|w| w[1] - w[0]).collect();
        ibis.sort_by(|a, b| a.total_cmp(b));
        let med_ibi = ibis[ibis.len() / 2];
        assert!(
            (med_ibi - 0.5).abs() <= 0.04,
            "expected median IBI ~0.50s, got {med_ibi:.3}s"
        );
    }

    #[test]
    fn motif_variation_in_072_to_082_emits_candidate_only_and_never_moment() {
        // Synthesize a 16-second clip at 44.1 kHz:
        // - 0..2s: C major triad (C4, E4, G4) with low spectral centroid (pure fundamentals).
        // - 2..13s: silent / contrasting span.
        // - 13..16s: C major + D (or C+E+G with partial altered pitch + bright upper harmonics)
        //   so chroma cosine similarity falls in 0.72..0.82 AND spectral centroid shifts by > 300 Hz.
        let sr = 44_100usize;
        let dur_s = 16usize;
        let mut mono = vec![0.0f32; sr * dur_s];

        // 0..2s: C5 (523.25 Hz), E5 (659.25 Hz), G5 (783.99 Hz) -> centroid ~655 Hz
        for i in 0..(2 * sr) {
            let t = i as f32 / sr as f32;
            mono[i] = 0.25 * (2.0 * PI * 523.25 * t).sin()
                + 0.25 * (2.0 * PI * 659.25 * t).sin()
                + 0.25 * (2.0 * PI * 783.99 * t).sin();
        }

        // 13..16s: C6 (1046.50 Hz), E6 (1318.51 Hz), A6 (1760.00 Hz) -> centroid ~1320 Hz (>300 Hz shift)
        // Shares C & E with C5+E5+G5, placing chroma cosine similarity strictly inside 0.72..0.82.
        for i in (13 * sr)..(16 * sr) {
            let t = i as f32 / sr as f32;
            mono[i] = 0.28 * (2.0 * PI * 1046.50 * t).sin()
                + 0.28 * (2.0 * PI * 1318.51 * t).sin()
                + 0.20 * (2.0 * PI * 1760.00 * t).sin();
        }

        let sigs = HashMap::new();
        let out = analyze_mono(&mono, sr, &sigs);

        let motif_cands: Vec<_> = out
            .candidates
            .iter()
            .filter(|c| c.suggested_annotation == "motif_return_changed")
            .collect();
        assert!(
            !motif_cands.is_empty(),
            "expected motif_return_changed candidate for 0.72..0.82 partial match with timbre shift; got candidates: {:?}",
            out.candidates
        );
        assert!(
            out.moments
                .iter()
                .all(|m| m.stimulus != "motif_return_changed"),
            "motif_return_changed must remain annotation-only (candidates.json, never moments)"
        );
    }
}
