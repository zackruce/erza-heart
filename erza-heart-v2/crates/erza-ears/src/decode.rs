//! Symphonia audio decode, zero-churn Rubato resampling (44.1 kHz and 22.05 kHz
//! for Basic Pitch), and trailing-silence trimming (Step 11/13 Order #3).

use rubato::{FftFixedIn, Resampler};
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const TARGET_SR: usize = 44_100;
pub const MIN_SAMPLE_RATE: usize = 8_000;
pub const MAX_SAMPLE_RATE: usize = 384_000;
/// Cap initial `Vec::with_capacity` pre-allocation from untrusted container headers (~16 MiB/ch).
pub const MAX_PREALLOC_FRAMES: usize = 4_000_000;
/// Maximum decoded audio duration (30 minutes), sufficient for standard songs up to 20+ minutes.
pub const MAX_DECODED_DURATION_S: usize = 1_800;
/// Hard ceiling on decoded frames per channel across all sample rates.
pub const MAX_DECODED_FRAMES_HARD: usize = 150_000_000;

pub fn validate_sample_rate(sr: usize) -> Result<(), String> {
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sr) {
        return Err(format!(
            "unsupported sample rate {sr} Hz (expected {MIN_SAMPLE_RATE}..={MAX_SAMPLE_RATE} Hz)"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct DecodedAudio {
    pub sample_rate: usize,
    pub mono: Vec<f32>,
    pub stereo: [Vec<f32>; 2],
    pub raw_duration_s: f64,
    pub duration_s: f64,
    pub trimmed_tail_s: f64,
}

/// Decode any audio file supported by Symphonia (WAV, FLAC, MP3, OGG, AAC/M4A),
/// resample cleanly to `TARGET_SR` (44.1 kHz) via Rubato, and trim dead
/// trailing silence (e.g., silent YouTube video end-cards) while preserving a
/// natural 1.5 s fade tail.
pub fn decode_and_resample(path: &Path) -> Result<DecodedAudio, String> {
    let file = File::open(path).map_err(|e| format!("open audio '{}': {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("probe audio '{}': {e}", path.display()))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| "no supported audio track found".to_string())?;
    let track_id = track.id;
    let src_sr = track
        .codec_params
        .sample_rate
        .ok_or_else(|| "missing sample rate in audio stream".to_string())?
        as usize;
    validate_sample_rate(src_sr)?;

    let max_decoded_frames = src_sr
        .saturating_mul(MAX_DECODED_DURATION_S)
        .min(MAX_DECODED_FRAMES_HARD);

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("create decoder: {e}"))?;

    let est_frames = track
        .codec_params
        .n_frames
        .unwrap_or(0)
        .min(MAX_PREALLOC_FRAMES as u64) as usize;
    let mut left: Vec<f32> = Vec::with_capacity(est_frames);
    let mut right: Vec<f32> = Vec::with_capacity(est_frames);
    let mut sbuf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("read packet: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let ch = spec.channels.count().max(1);
                let cap = decoded.capacity() as u64;
                let buf = match sbuf.as_mut() {
                    Some(b) if b.capacity() >= decoded.capacity() => b,
                    _ => {
                        sbuf = Some(SampleBuffer::<f32>::new(cap, spec));
                        sbuf.as_mut().unwrap()
                    }
                };
                buf.copy_interleaved_ref(decoded);
                let samples = buf.samples();
                let incoming_frames = if ch == 1 {
                    samples.len()
                } else {
                    samples.len() / ch
                };
                if left.len().saturating_add(incoming_frames) > max_decoded_frames {
                    return Err(format!(
                        "audio stream exceeds maximum decoded frame limit ({max_decoded_frames} frames)"
                    ));
                }
                if ch == 1 {
                    left.extend_from_slice(samples);
                    right.extend_from_slice(samples);
                } else {
                    for frame in samples.chunks_exact(ch) {
                        left.push(frame[0]);
                        right.push(frame[1]);
                    }
                }
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(_)) => break,
            Err(e) => return Err(format!("decode audio: {e}")),
        }
    }

    if left.is_empty() {
        return Err("audio file decoded to 0 samples".into());
    }

    let (mut stereo_l, mut stereo_r) = if src_sr == TARGET_SR {
        (left, right)
    } else {
        let [rl, rr] = resample_stereo(&left, &right, src_sr, TARGET_SR)?;
        (rl, rr)
    };

    let raw_len = stereo_l.len().min(stereo_r.len());
    stereo_l.truncate(raw_len);
    stereo_r.truncate(raw_len);
    let raw_duration_s = raw_len as f64 / TARGET_SR as f64;

    // Trim dead trailing silence (< -50 dBFS), preserving up to 1.5s natural fade tail.
    let trim_len = find_trimmed_end(&stereo_l, &stereo_r, TARGET_SR);
    stereo_l.truncate(trim_len);
    stereo_r.truncate(trim_len);

    let mut mono = Vec::with_capacity(trim_len);
    for i in 0..trim_len {
        mono.push(0.5 * (stereo_l[i] + stereo_r[i]));
    }
    let duration_s = trim_len as f64 / TARGET_SR as f64;
    let trimmed_tail_s = (raw_duration_s - duration_s).max(0.0);

    Ok(DecodedAudio {
        sample_rate: TARGET_SR,
        mono,
        stereo: [stereo_l, stereo_r],
        raw_duration_s,
        duration_s,
        trimmed_tail_s,
    })
}

/// Find the end sample index after trimming trailing silence below -38 dBFS
/// (removes quiet YouTube video end-card noise floor while keeping a 1.5 s tail
/// after the last audible 50 ms frame).
pub fn find_trimmed_end(left: &[f32], right: &[f32], sr: usize) -> usize {
    let n = left.len().min(right.len());
    let block = (sr / 20).max(1); // 50 ms
    let rms_thresh = 10.0f64.powf(-38.0 / 20.0); // -38 dBFS = 0.01259
    let mut last_active_end = n;
    let mut found_active = false;

    let mut end = n;
    while end >= block {
        let start = end - block;
        let mut sq = 0.0f64;
        for i in start..end {
            let m = 0.5 * (left[i] as f64 + right[i] as f64);
            sq += m * m;
        }
        let rms = (sq / block as f64).sqrt();
        if rms >= rms_thresh {
            last_active_end = end;
            found_active = true;
            break;
        }
        end = start;
    }

    if !found_active {
        return n;
    }
    let tail_pad = (sr * 3) / 2; // 1.5 s tail
    (last_active_end + tail_pad).min(n)
}

/// Resample mono audio cleanly between arbitrary sample rates (used to feed
/// 22,050 Hz mono harmonic stems into Basic Pitch ONNX).
pub fn resample_mono(mono: &[f32], src_sr: usize, dst_sr: usize) -> Result<Vec<f32>, String> {
    validate_sample_rate(src_sr)?;
    validate_sample_rate(dst_sr)?;
    if src_sr == dst_sr {
        return Ok(mono.to_vec());
    }
    let chunk_size = 1024usize;
    let mut resampler = FftFixedIn::<f32>::new(src_sr, dst_sr, chunk_size, 2, 1)
        .map_err(|e| format!("rubato mono init ({src_sr}->{dst_sr}): {e}"))?;
    let est_out =
        ((mono.len() as u64 * dst_sr as u64) / src_sr.max(1) as u64) as usize + chunk_size * 2;
    let mut out = Vec::with_capacity(est_out);
    let mut out_buf = resampler.output_buffer_allocate(true);
    let mut pos = 0usize;
    while pos + chunk_size <= mono.len() {
        let in_slices = [&mono[pos..pos + chunk_size]];
        let (_, written) = resampler
            .process_into_buffer(&in_slices, &mut out_buf, None)
            .map_err(|e| format!("rubato mono process: {e}"))?;
        out.extend_from_slice(&out_buf[0][..written]);
        pos += chunk_size;
    }
    if pos < mono.len() {
        let in_slices = [&mono[pos..]];
        let (_, written) = resampler
            .process_partial_into_buffer(Some(&in_slices), &mut out_buf, None)
            .map_err(|e| format!("rubato mono tail: {e}"))?;
        out.extend_from_slice(&out_buf[0][..written]);
    }
    Ok(out)
}

fn resample_stereo(
    left: &[f32],
    right: &[f32],
    src_sr: usize,
    dst_sr: usize,
) -> Result<[Vec<f32>; 2], String> {
    validate_sample_rate(src_sr)?;
    validate_sample_rate(dst_sr)?;
    let chunk_size = 1024usize;
    let mut resampler = FftFixedIn::<f32>::new(src_sr, dst_sr, chunk_size, 2, 2)
        .map_err(|e| format!("rubato init ({src_sr}->{dst_sr}): {e}"))?;

    let total = left.len().min(right.len());
    let est_out = ((total as u64 * dst_sr as u64) / src_sr.max(1) as u64) as usize + chunk_size * 2;
    let mut out_l = Vec::with_capacity(est_out);
    let mut out_r = Vec::with_capacity(est_out);

    let mut out_buf = resampler.output_buffer_allocate(true);
    let mut pos = 0usize;

    while pos + chunk_size <= total {
        let in_slices = [&left[pos..pos + chunk_size], &right[pos..pos + chunk_size]];
        let (_, written) = resampler
            .process_into_buffer(&in_slices, &mut out_buf, None)
            .map_err(|e| format!("rubato process: {e}"))?;
        out_l.extend_from_slice(&out_buf[0][..written]);
        out_r.extend_from_slice(&out_buf[1][..written]);
        pos += chunk_size;
    }

    if pos < total {
        let in_slices = [&left[pos..total], &right[pos..total]];
        let (_, written) = resampler
            .process_partial_into_buffer(Some(&in_slices), &mut out_buf, None)
            .map_err(|e| format!("rubato tail: {e}"))?;
        out_l.extend_from_slice(&out_buf[0][..written]);
        out_r.extend_from_slice(&out_buf[1][..written]);
    }

    Ok([out_l, out_r])
}

/// Write a 16-bit PCM mono WAV file (buffered, used by smoke/unit tests).
pub fn write_test_wav(path: &Path, sample_rate: u32, mono: &[f32]) -> Result<(), String> {
    use std::io::{BufWriter, Write};
    let num_channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let data_bytes = (mono.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate * num_channels as u32 * (bits_per_sample as u32 / 8);
    let block_align = num_channels * (bits_per_sample / 8);

    let file = File::create(path).map_err(|e| format!("create wav: {e}"))?;
    let mut f = BufWriter::with_capacity(64 * 1024, file);
    f.write_all(b"RIFF").map_err(|e| e.to_string())?;
    f.write_all(&riff_size.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(b"WAVE").map_err(|e| e.to_string())?;
    f.write_all(b"fmt ").map_err(|e| e.to_string())?;
    f.write_all(&16u32.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&1u16.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&num_channels.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&sample_rate.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&byte_rate.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&block_align.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(&bits_per_sample.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(b"data").map_err(|e| e.to_string())?;
    f.write_all(&data_bytes.to_le_bytes())
        .map_err(|e| e.to_string())?;
    for &s in mono {
        let clamped = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        f.write_all(&clamped.to_le_bytes())
            .map_err(|e| e.to_string())?;
    }
    f.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn decode_rejects_malformed_44byte_wav_without_oom() {
        let path =
            std::env::temp_dir().join(format!("erza_ears_oom_wav_{}.wav", std::process::id()));
        // 44-byte WAV header claiming data chunk size = 0x7FFFFFFC (~2.14 GB) with 0 payload bytes.
        let mut hdr = Vec::with_capacity(44);
        hdr.extend_from_slice(b"RIFF");
        hdr.extend_from_slice(&0x7FFFFFFCu32.to_le_bytes());
        hdr.extend_from_slice(b"WAVE");
        hdr.extend_from_slice(b"fmt ");
        hdr.extend_from_slice(&16u32.to_le_bytes());
        hdr.extend_from_slice(&1u16.to_le_bytes()); // PCM
        hdr.extend_from_slice(&1u16.to_le_bytes()); // Mono
        hdr.extend_from_slice(&44100u32.to_le_bytes());
        hdr.extend_from_slice(&88200u32.to_le_bytes());
        hdr.extend_from_slice(&2u16.to_le_bytes());
        hdr.extend_from_slice(&16u16.to_le_bytes());
        hdr.extend_from_slice(b"data");
        hdr.extend_from_slice(&0x7FFFFFFCu32.to_le_bytes());
        assert_eq!(hdr.len(), 44);
        fs::write(&path, &hdr).unwrap();

        let res = decode_and_resample(&path);
        assert!(
            res.is_err(),
            "44-byte malformed WAV must return Err cleanly without OOM"
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn sample_rate_validation_rejects_out_of_range_rates() {
        assert!(validate_sample_rate(0).is_err());
        assert!(validate_sample_rate(1_000).is_err());
        assert!(validate_sample_rate(1_000_000).is_err());
        assert!(validate_sample_rate(8_000).is_ok());
        assert!(validate_sample_rate(44_100).is_ok());
        assert!(validate_sample_rate(384_000).is_ok());
        assert!(resample_mono(&[0.0; 16], 0, 44_100).is_err());
    }
}
