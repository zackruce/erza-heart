//! Pure-Rust Whisper ONNX lyric transcriber (`whisper-small` FP16 via `ort` CUDA)
//! running strictly on local workstation over the isolated vocal stem (`bs_roformer_4stem`).
//! Zero Python at runtime, zero tokenizer crate dependencies (built-in GPT-2
//! byte-level BPE decoder + exact OpenAI Slaney 80-mel log spectrogram).

use crate::decode;
use crate::onnx::OrtContext;
use ort::value::Tensor;
use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::fs;
use std::path::Path;
use std::time::Instant;

const WHISPER_SR: usize = 16_000;
const WHISPER_N_FFT: usize = 400;
const WHISPER_HOP: usize = 160;
const WHISPER_N_MELS: usize = 80;
const WHISPER_FRAMES: usize = 3000;
const WHISPER_CHUNK_SAMPLES: usize = 480_000; // 30.0 s @ 16 kHz
const MAX_VOCAB_ID: usize = 262_144;

const TOK_EOT: i64 = 50257;
const TOK_SOT: i64 = 50258;
const TOK_EN: i64 = 50259;
const TOK_TRANSCRIBE: i64 = 50359;
const TOK_NO_TIMESTAMPS: i64 = 50363;
const TOK_TS_BEGIN: i64 = 50364;
const TOK_TS_END: i64 = 51864;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricLine {
    pub start_s: f64,
    pub end_s: f64,
    pub text: String,
}

/// GPT-2 byte-level BPE decoder built directly from `vocab.json` (zero extra deps).
struct WhisperVocab {
    id_to_token: Vec<String>,
    char_to_byte: HashMap<char, u8>,
}

impl WhisperVocab {
    fn load(vocab_path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(vocab_path)
            .map_err(|e| format!("read whisper vocab '{}': {e}", vocab_path.display()))?;
        let map: HashMap<String, usize> =
            serde_json::from_str(&text).map_err(|e| format!("parse whisper vocab: {e}"))?;
        let max_id = map.values().copied().max().unwrap_or(0);
        if max_id > MAX_VOCAB_ID {
            return Err(format!(
                "whisper vocab max_id {max_id} exceeds maximum allowed ({MAX_VOCAB_ID})"
            ));
        }
        let mut id_to_token = vec![String::new(); max_id + 1];
        for (tok, id) in map {
            if id < id_to_token.len() {
                id_to_token[id] = tok;
            }
        }
        Ok(WhisperVocab {
            id_to_token,
            char_to_byte: build_gpt2_char_to_byte(),
        })
    }

    fn decode(&self, tokens: &[i64]) -> String {
        let mut bytes: Vec<u8> = Vec::with_capacity(tokens.len() * 4);
        for &tok in tokens {
            if tok < 0 || tok >= TOK_EOT {
                continue;
            }
            let idx = tok as usize;
            if idx < self.id_to_token.len() {
                for ch in self.id_to_token[idx].chars() {
                    if let Some(&b) = self.char_to_byte.get(&ch) {
                        bytes.push(b);
                    } else {
                        let mut buf = [0u8; 4];
                        bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                }
            }
        }
        String::from_utf8_lossy(&bytes).trim().to_string()
    }
}

/// Exact inverse of GPT-2's `bytes_to_unicode()` table used by OpenAI Whisper BPE.
fn build_gpt2_char_to_byte() -> HashMap<char, u8> {
    let mut bs: Vec<u32> = Vec::with_capacity(256);
    for b in 33u32..=126 {
        bs.push(b);
    }
    for b in 161u32..=172 {
        bs.push(b);
    }
    for b in 174u32..=255 {
        bs.push(b);
    }
    let mut cs = bs.clone();
    let mut n = 0u32;
    for b in 0u32..256 {
        if !bs.contains(&b) {
            bs.push(b);
            cs.push(256 + n);
            n += 1;
        }
    }
    let mut map = HashMap::with_capacity(256);
    for (b, c) in bs.into_iter().zip(cs.into_iter()) {
        if let Some(ch) = char::from_u32(c) {
            map.insert(ch, b as u8);
        }
    }
    map
}

#[inline]
fn hz_to_mel_slaney(f: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = (6.4f64).ln() / 27.0;
    if f >= min_log_hz {
        min_log_mel + (f / min_log_hz).ln() / logstep
    } else {
        f / f_sp
    }
}

#[inline]
fn mel_to_hz_slaney(m: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = (6.4f64).ln() / 27.0;
    if m >= min_log_mel {
        min_log_hz * (logstep * (m - min_log_mel)).exp()
    } else {
        f_sp * m
    }
}

/// Exact OpenAI Whisper Slaney 80-mel filterbank (`sr=16000, n_fft=400, fmin=0, fmax=8000`).
fn build_whisper_mel_fb() -> Vec<Vec<(usize, f32)>> {
    let n_bins = WHISPER_N_FFT / 2 + 1; // 201
    let min_mel = hz_to_mel_slaney(0.0);
    let max_mel = hz_to_mel_slaney(8000.0);
    let mut f_pts = Vec::with_capacity(WHISPER_N_MELS + 2);
    for i in 0..(WHISPER_N_MELS + 2) {
        let m = min_mel + (max_mel - min_mel) * (i as f64 / (WHISPER_N_MELS + 1) as f64);
        f_pts.push(mel_to_hz_slaney(m));
    }

    let mut fft_freqs = Vec::with_capacity(n_bins);
    for k in 0..n_bins {
        fft_freqs.push(k as f64 * (WHISPER_SR as f64 / WHISPER_N_FFT as f64));
    }

    let mut fb = Vec::with_capacity(WHISPER_N_MELS);
    for m in 0..WHISPER_N_MELS {
        let f_lo = f_pts[m];
        let f_c = f_pts[m + 1];
        let f_hi = f_pts[m + 2];
        let enorm = 2.0 / (f_hi - f_lo).max(1e-9); // Slaney area normalization
        let mut weights = Vec::new();
        for (k, &hz) in fft_freqs.iter().enumerate() {
            let lower = (hz - f_lo) / (f_c - f_lo).max(1e-9);
            let upper = (f_hi - hz) / (f_hi - f_c).max(1e-9);
            let w = lower.min(upper).max(0.0) * enorm;
            if w > 0.0 {
                weights.push((k, w as f32));
            }
        }
        fb.push(weights);
    }
    fb
}

/// Compute exact OpenAI Whisper log-mel features `[1, 80, 3000]` for a 30-second
/// 16 kHz mono audio chunk.
fn compute_whisper_mel(chunk: &[f32], fb: &[Vec<(usize, f32)>]) -> Vec<f32> {
    let n_bins = WHISPER_N_FFT / 2 + 1;
    let pad = WHISPER_N_FFT / 2; // 200
    let mut padded = vec![0.0f32; WHISPER_CHUNK_SAMPLES + 2 * pad];
    let copy_len = chunk.len().min(WHISPER_CHUNK_SAMPLES);
    // Reflect pad front & back for centered STFT
    if copy_len > 1 {
        for i in 0..pad {
            let src = (pad - i).min(copy_len - 1);
            padded[i] = chunk[src];
        }
        padded[pad..pad + copy_len].copy_from_slice(&chunk[..copy_len]);
    }

    let mut planner = RealFftPlanner::<f32>::new();
    let r2c = planner.plan_fft_forward(WHISPER_N_FFT);
    let mut inp = r2c.make_input_vec();
    let mut spec = r2c.make_output_vec();
    let mut hann = [0.0f32; WHISPER_N_FFT];
    for (i, w) in hann.iter_mut().enumerate() {
        *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / WHISPER_N_FFT as f32).cos());
    }
    let mut pow = vec![0.0f32; n_bins];

    // Layout: [80, 3000]
    let mut mel = vec![0.0f32; WHISPER_N_MELS * WHISPER_FRAMES];
    let mut max_log = f32::NEG_INFINITY;

    for frame in 0..WHISPER_FRAMES {
        let start = frame * WHISPER_HOP;
        for i in 0..WHISPER_N_FFT {
            inp[i] = padded[start + i] * hann[i];
        }
        let _ = r2c.process(&mut inp, &mut spec);
        for k in 0..n_bins {
            pow[k] = spec[k].re * spec[k].re + spec[k].im * spec[k].im;
        }
        for (m, weights) in fb.iter().enumerate() {
            let mut acc = 0.0f32;
            for &(k, w) in weights {
                acc += pow[k] * w;
            }
            let lv = acc.max(1e-10).log10();
            if lv > max_log {
                max_log = lv;
            }
            mel[m * WHISPER_FRAMES + frame] = lv;
        }
    }

    let floor = max_log - 8.0;
    for v in &mut mel {
        *v = (v.max(floor) + 4.0) / 4.0;
    }
    mel
}

fn clean_lyric_text(raw: &str) -> String {
    let stripped: String = raw
        .chars()
        .filter(|&c| c != '♪' && c != '♫' && c != '♬')
        .collect();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Detect any degenerate repetition loop of period `p` in `3..=24` repeated 3x
/// consecutively inside `tokens[3..]`. Returns `Some(p)` so we can trim the loop.
fn detect_token_loop(tokens: &[i64]) -> Option<usize> {
    if tokens.len() < 12 {
        return None;
    }
    let body = &tokens[3..];
    let n = body.len();
    for p in 3..=24 {
        if n >= 3 * p
            && body[n - p..n] == body[n - 2 * p..n - p]
            && body[n - 2 * p..n - p] == body[n - 3 * p..n - 2 * p]
        {
            return Some(p);
        }
    }
    None
}

fn is_hallucination(text: &str) -> bool {
    let lower = text.trim().to_lowercase();
    if lower.is_empty() || lower.len() < 2 {
        return true;
    }
    let junk = [
        "thank you for watching",
        "thanks for watching",
        "subscribe",
        "subtitles by",
        "captioned by",
        "amara.org",
        "music",
        "[music]",
        "(music)",
        "♪",
        "you",
        "thank you.",
        "bye.",
    ];
    junk.iter().any(|&j| {
        lower == j || lower.contains("thank you for watching") || lower.contains("subscribe to")
    })
}

fn slice_rms_db(sig: &[f32], start: usize, end: usize) -> f64 {
    let hi = end.min(sig.len());
    let lo = start.min(hi);
    if hi <= lo {
        return -120.0;
    }
    let sq: f64 = sig[lo..hi].iter().map(|&x| (x as f64) * (x as f64)).sum();
    20.0 * ((sq / (hi - lo) as f64).sqrt().max(1e-7)).log10()
}

/// Transcribe the isolated vocal stem (44.1 kHz mono) into timestamped `LyricLine`s
/// using `models/whisper/{encoder.onnx, decoder.onnx, vocab.json}` on CUDA GPU.
pub fn transcribe_vocals(
    ctx: &OrtContext,
    whisper_dir: &Path,
    vocals_mono_44k: &[f32],
    sr: usize,
) -> Result<(Vec<LyricLine>, f64, &'static str), String> {
    let enc_path = whisper_dir.join("encoder.onnx");
    let dec_path = whisper_dir.join("decoder.onnx");
    let vocab_path = whisper_dir.join("vocab.json");
    if !enc_path.is_file() || !dec_path.is_file() || !vocab_path.is_file() {
        return Err(format!(
            "whisper files incomplete in '{}'",
            whisper_dir.display()
        ));
    }

    let t0 = Instant::now();
    let vocab = WhisperVocab::load(&vocab_path)?;
    let fb = build_whisper_mel_fb();
    let audio_16k = decode::resample_mono(vocals_mono_44k, sr, WHISPER_SR)?;
    let duration_s = audio_16k.len() as f64 / WHISPER_SR as f64;

    let (mut enc_sess, ep) = ctx.load_session(&enc_path)?;
    let (mut dec_sess, _) = ctx.load_session(&dec_path)?;

    let mut lines: Vec<LyricLine> = Vec::new();
    let mut seek_samples = 0usize;
    let mut chunk_idx = 0usize;

    while seek_samples < audio_16k.len() {
        chunk_idx += 1;
        let chunk_start_s = seek_samples as f64 / WHISPER_SR as f64;
        let end_samples = (seek_samples + WHISPER_CHUNK_SAMPLES).min(audio_16k.len());
        let chunk = &audio_16k[seek_samples..end_samples];
        let chunk_dur_s = chunk.len() as f64 / WHISPER_SR as f64;

        // Skip instrumental/silent windows cleanly so Whisper never hallucinates.
        if slice_rms_db(chunk, 0, chunk.len()) < -42.0 {
            seek_samples += WHISPER_CHUNK_SAMPLES;
            continue;
        }

        let mel = compute_whisper_mel(chunk, &fb);
        let mel_tensor = Tensor::<f32>::from_array(([1usize, WHISPER_N_MELS, WHISPER_FRAMES], mel))
            .map_err(|e| format!("whisper mel tensor: {e}"))?;
        let enc_out = enc_sess
            .run(ort::inputs!["input_features" => mel_tensor])
            .map_err(|e| format!("whisper encoder chunk {chunk_idx}: {e}"))?;
        let (enc_shape, enc_data) = enc_out[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("whisper enc extract: {e}"))?;
        let enc_dims: Vec<usize> = enc_shape.iter().map(|&d| d as usize).collect();
        let enc_vec: Vec<f32> = enc_data.to_vec();

        // Autoregressive greedy timestamp-guided decoding (max 160 tokens per 30s chunk).
        let mut tokens: Vec<i64> = vec![TOK_SOT, TOK_EN, TOK_TRANSCRIBE];
        let mut last_ts_tok: i64 = TOK_TS_BEGIN;
        let mut expect_ts_next = true;
        let max_gen = 160usize;

        let hid_tensor = Tensor::<f32>::from_array((enc_dims, enc_vec))
            .map_err(|e| format!("whisper hid tensor: {e}"))?;

        for _step in 0..max_gen {
            let seq_len = tokens.len();
            let ids_tensor = Tensor::<i64>::from_array(([1usize, seq_len], tokens.clone()))
                .map_err(|e| format!("whisper ids tensor: {e}"))?;

            let dec_out = dec_sess
                .run(ort::inputs![
                    "input_ids" => ids_tensor,
                    "encoder_hidden_states" => &hid_tensor
                ])
                .map_err(|e| format!("whisper decoder chunk {chunk_idx}: {e}"))?;
            let (l_shape, logits_all) = dec_out[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| format!("whisper logits extract: {e}"))?;
            let vocab_size = l_shape[2] as usize;
            let last_off = (seq_len - 1) * vocab_size;
            let step_logits = &logits_all[last_off..last_off + vocab_size];

            // Select best valid token respecting Whisper timestamp grammar.
            let mut best_tok = TOK_EOT;
            let mut best_val = f32::NEG_INFINITY;

            if expect_ts_next {
                let max_ts = (TOK_TS_BEGIN + (chunk_dur_s / 0.02).ceil() as i64).min(TOK_TS_END);
                if last_ts_tok >= max_ts && tokens.len() > 3 {
                    break;
                }
                // Allow only monotonic timestamp tokens (>= last_ts_tok) or EOT (after at least 1 segment).
                if tokens.len() > 3 && step_logits[TOK_EOT as usize] > best_val {
                    best_val = step_logits[TOK_EOT as usize];
                    best_tok = TOK_EOT;
                }
                for t in last_ts_tok..=max_ts {
                    let v = step_logits[t as usize];
                    if v > best_val {
                        best_val = v;
                        best_tok = t;
                    }
                }
            } else {
                // Allow text tokens (0..TOK_EOT), EOT, or closing timestamp (> last_ts_tok).
                for t in 0..=TOK_EOT {
                    let v = step_logits[t as usize];
                    if v > best_val {
                        best_val = v;
                        best_tok = t;
                    }
                }
                let min_close = (last_ts_tok + 1).min(TOK_TS_END);
                let max_ts = (TOK_TS_BEGIN + (chunk_dur_s / 0.02).ceil() as i64).min(TOK_TS_END);
                for t in min_close..=max_ts {
                    let v = step_logits[t as usize];
                    if v > best_val {
                        best_val = v;
                        best_tok = t;
                    }
                }
            }
            let _ = TOK_NO_TIMESTAMPS;

            if best_tok == TOK_EOT {
                break;
            }
            tokens.push(best_tok);

            if best_tok >= TOK_TS_BEGIN {
                last_ts_tok = best_tok;
                // A timestamp immediately after text closes that segment; the next token
                // begins the following segment (another timestamp or EOT).
                expect_ts_next = !expect_ts_next;
            } else {
                expect_ts_next = false;
                // Guard against degenerate chorus repetition loops of any period 3..=24.
                if let Some(period) = detect_token_loop(&tokens) {
                    let trim_to = tokens.len().saturating_sub(2 * period);
                    tokens.truncate(trim_to);
                    break;
                }
            }
        }

        // Parse `<|ts_start|> text... <|ts_end|>` segments out of `tokens[3..]`.
        let mut seg_start_rel: Option<f64> = None;
        let mut seg_text_toks: Vec<i64> = Vec::new();
        let mut last_closed_rel = 0.0f64;

        for &tok in &tokens[3..] {
            if tok >= TOK_TS_BEGIN {
                let rel_s = (tok - TOK_TS_BEGIN) as f64 * 0.02;
                if seg_start_rel.is_none() {
                    seg_start_rel = Some(rel_s);
                    seg_text_toks.clear();
                } else if !seg_text_toks.is_empty() {
                    let st = seg_start_rel.unwrap();
                    let en = rel_s.max(st + 0.1);
                    let txt = clean_lyric_text(&vocab.decode(&seg_text_toks));
                    let abs_st = (chunk_start_s + st).min(duration_s);
                    let abs_en = (chunk_start_s + en).min(duration_s);
                    let seg_rms = slice_rms_db(
                        &audio_16k,
                        (abs_st * WHISPER_SR as f64) as usize,
                        (abs_en * WHISPER_SR as f64) as usize,
                    );
                    if !is_hallucination(&txt) && seg_rms > -44.0 {
                        lines.push(LyricLine {
                            start_s: (abs_st * 100.0).round() / 100.0,
                            end_s: (abs_en * 100.0).round() / 100.0,
                            text: txt,
                        });
                    }
                    last_closed_rel = en;
                    seg_start_rel = None;
                    seg_text_toks.clear();
                } else {
                    // Consecutive timestamp -> update start to latest timestamp.
                    seg_start_rel = Some(rel_s);
                }
            } else if tok < TOK_EOT {
                seg_text_toks.push(tok);
            }
        }

        // Flush a final unclosed segment only when we are at the end of the audio
        // OR when no closed segments were emitted in this chunk (so the next chunk
        // will not re-transcribe from `last_closed_rel`).
        let will_seek_to_closed =
            last_closed_rel >= 4.0 && last_closed_rel <= 28.5 && end_samples < audio_16k.len();
        if !will_seek_to_closed {
            if let Some(st) = seg_start_rel {
                if !seg_text_toks.is_empty() {
                    let txt = clean_lyric_text(&vocab.decode(&seg_text_toks));
                    let abs_st = (chunk_start_s + st).min(duration_s);
                    let abs_en = (chunk_start_s + chunk_dur_s)
                        .min(abs_st + 16.0)
                        .min(duration_s);
                    let seg_rms = slice_rms_db(
                        &audio_16k,
                        (abs_st * WHISPER_SR as f64) as usize,
                        (abs_en * WHISPER_SR as f64) as usize,
                    );
                    if !is_hallucination(&txt) && abs_en - abs_st >= 0.25 && seg_rms > -44.0 {
                        lines.push(LyricLine {
                            start_s: (abs_st * 100.0).round() / 100.0,
                            end_s: (abs_en * 100.0).round() / 100.0,
                            text: txt,
                        });
                    }
                }
            }
        }

        // Seek cleanly to the last closed segment boundary; when unclosed, step
        // conservatively (16s) so opening lines of a verse are never jumped over.
        let advance_s = if will_seek_to_closed {
            last_closed_rel
        } else {
            16.0
        };
        let advance_samples =
            ((advance_s * WHISPER_SR as f64).round() as usize).max(WHISPER_SR * 4);
        if end_samples >= audio_16k.len() {
            break;
        }
        seek_samples += advance_samples;
    }

    let deduped = dedup_lyric_lines(lines);

    let elapsed = t0.elapsed().as_secs_f64();
    eprintln!(
        "ears-onnx: whisper-small transcribed {} lyric lines in {elapsed:.2}s ({chunk_idx} chunks on {ep})",
        deduped.len()
    );
    Ok((deduped, elapsed, ep))
}

fn normalize_lyric_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '\'')
                .collect::<String>()
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn word_overlap_ratio(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (shorter, longer) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let mut matched = 0usize;
    let mut used = vec![false; longer.len()];
    for w in shorter {
        if let Some((idx, _)) = longer
            .iter()
            .enumerate()
            .find(|&(i, lw)| !used[i] && lw == w)
        {
            used[idx] = true;
            matched += 1;
        }
    }
    matched as f64 / shorter.len() as f64
}

/// Remove overlapping duplicate lines and unclosed mega-segments at 30s chunk seams.
pub fn dedup_lyric_lines(mut lines: Vec<LyricLine>) -> Vec<LyricLine> {
    if lines.len() <= 1 {
        return lines;
    }
    lines.sort_by(|a, b| {
        a.start_s
            .total_cmp(&b.start_s)
            .then_with(|| a.end_s.total_cmp(&b.end_s))
    });

    // Pass 1: Drop any long "mega-line" (>= 10 words, >= 7s) whose words are
    // largely covered by 2+ shorter overlapping lines in the same time window.
    let norm_words: Vec<Vec<String>> = lines
        .iter()
        .map(|l| normalize_lyric_words(&l.text))
        .collect();
    let mut drop_mask = vec![false; lines.len()];

    for i in 0..lines.len() {
        let dur_i = lines[i].end_s - lines[i].start_s;
        if norm_words[i].len() < 10 || dur_i < 7.0 {
            continue;
        }
        let mut child_words: Vec<String> = Vec::new();
        let mut child_count = 0usize;
        for j in 0..lines.len() {
            if i == j || drop_mask[j] {
                continue;
            }
            let overlap =
                lines[i].end_s.min(lines[j].end_s) - lines[i].start_s.max(lines[j].start_s);
            let dur_j = lines[j].end_s - lines[j].start_s;
            if overlap >= 0.25 && dur_j < dur_i * 0.75 && norm_words[j].len() < norm_words[i].len()
            {
                let cov = word_overlap_ratio(&norm_words[j], &norm_words[i]);
                if cov >= 0.65 {
                    child_count += 1;
                    child_words.extend(norm_words[j].iter().cloned());
                }
            }
        }
        if child_count >= 2 && word_overlap_ratio(&norm_words[i], &child_words) >= 0.60 {
            drop_mask[i] = true;
        }
    }

    // Pass 2: Deduplicate adjacent/overlapping lines with identical or strongly
    // overlapping wording across chunk seams.
    let mut out: Vec<LyricLine> = Vec::with_capacity(lines.len());
    let mut out_words: Vec<Vec<String>> = Vec::new();

    for (idx, line) in lines.into_iter().enumerate() {
        if drop_mask[idx] {
            continue;
        }
        let words = norm_words[idx].clone();
        if words.is_empty() {
            continue;
        }

        let mut duplicate_of: Option<usize> = None;
        for back in (0..out.len()).rev().take(3) {
            let prev = &out[back];
            let starts_close = (line.start_s - prev.start_s).abs() < 3.0;
            let time_overlaps = line.start_s < prev.end_s - 0.15;
            if !starts_close && !time_overlaps {
                continue;
            }
            let norm_a = out_words[back].join(" ");
            let norm_b = words.join(" ");
            if norm_a == norm_b {
                duplicate_of = Some(back);
                break;
            }
            let ratio = word_overlap_ratio(&out_words[back], &words);
            if ratio >= 0.80 && (starts_close || time_overlaps) {
                duplicate_of = Some(back);
                break;
            }
        }

        if let Some(prev_idx) = duplicate_of {
            let prev_dur = out[prev_idx].end_s - out[prev_idx].start_s;
            let curr_dur = line.end_s - line.start_s;
            let prefer_curr = (words.len() > out_words[prev_idx].len() && curr_dur <= 12.0)
                || (prev_dur > 12.0 && curr_dur <= 12.0);
            if prefer_curr {
                out[prev_idx] = line;
                out_words[prev_idx] = words;
            }
            continue;
        }

        out.push(line);
        out_words.push(words);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_removes_unclosed_mega_line_and_seam_duplicates() {
        let lines = vec![
            LyricLine {
                start_s: 107.0,
                end_s: 110.5,
                text: "There's a silence in the things we said".into(),
            },
            LyricLine {
                start_s: 107.0,
                end_s: 123.0,
                text: "There's a silence in the things we said every word hangs heavy in the air and I don't know how to let it go".into(),
            },
            LyricLine {
                start_s: 110.6,
                end_s: 114.2,
                text: "Every word hangs heavy in the air".into(),
            },
            LyricLine {
                start_s: 114.3,
                end_s: 117.9,
                text: "And I don't know how to let it go".into(),
            },
            LyricLine {
                start_s: 114.5,
                end_s: 118.0,
                text: "and I don't know how to let it go.".into(),
            },
        ];

        let clean = dedup_lyric_lines(lines);
        assert_eq!(clean.len(), 3, "expected 3 clean lines, got {clean:#?}");
        assert_eq!(clean[0].text, "There's a silence in the things we said");
        assert_eq!(clean[1].text, "Every word hangs heavy in the air");
        assert_eq!(clean[2].text, "And I don't know how to let it go");
    }

    #[test]
    fn whisper_vocab_rejects_extreme_max_id_without_oom() {
        let path = std::env::temp_dir().join(format!(
            "erza_whisper_bad_vocab_{}.json",
            std::process::id()
        ));
        fs::write(&path, r#"{"hello": 999999999}"#).unwrap();
        let err = WhisperVocab::load(&path)
            .err()
            .expect("extreme token ID must fail cleanly");
        assert!(
            err.contains("exceeds maximum allowed"),
            "unexpected error: {err}"
        );

        fs::write(&path, r#"{"hello": 42}"#).unwrap();
        let vocab = WhisperVocab::load(&path).expect("valid small vocab must load");
        assert_eq!(vocab.id_to_token[42], "hello");
        let _ = fs::remove_file(&path);
    }
}
