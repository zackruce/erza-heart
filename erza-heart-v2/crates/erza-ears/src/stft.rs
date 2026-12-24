//! Exact Torch-compatible STFT / iSTFT (n_fft=2048, hop=441, periodic Hann,
//! center=true reflect padding, unnormalized) for BS-RoFormer & Mel-Band RoFormer,
//! plus exact madmom/allin1 81-band logarithmic filtered spectrogram (`12` bands/oct,
//! `30..17000 Hz`, `hop=441`, `44.1 kHz`).

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::PI;
use std::sync::Arc;

pub const ROFORMER_N_FFT: usize = 2048;
pub const ROFORMER_HOP: usize = 441;
pub const ROFORMER_BINS: usize = ROFORMER_N_FFT / 2 + 1; // 1025
pub const ROFORMER_SEG_SAMPLES: usize = 352_800; // 8.0 s @ 44.1 kHz
pub const ROFORMER_FRAMES: usize = 801; // 352_800 / 441 + 1

pub struct StftEngine {
    r2c: Arc<dyn RealToComplex<f32>>,
    c2r: Arc<dyn ComplexToReal<f32>>,
    window: [f32; ROFORMER_N_FFT],
    win_sq: [f32; ROFORMER_N_FFT],
}

impl StftEngine {
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let r2c = planner.plan_fft_forward(ROFORMER_N_FFT);
        let c2r = planner.plan_fft_inverse(ROFORMER_N_FFT);
        let mut window = [0.0f32; ROFORMER_N_FFT];
        let mut win_sq = [0.0f32; ROFORMER_N_FFT];
        // Periodic Hann window matching `torch.hann_window(2048, periodic=True)`.
        for i in 0..ROFORMER_N_FFT {
            let w = 0.5 * (1.0 - (2.0 * PI * i as f32 / ROFORMER_N_FFT as f32).cos());
            window[i] = w;
            win_sq[i] = w * w;
        }
        StftEngine {
            r2c,
            c2r,
            window,
            win_sq,
        }
    }

    /// Compute unnormalized centered reflect-padded STFT on a mono signal of
    /// length `ROFORMER_SEG_SAMPLES` (352,800) -> `(re, im)` each laid out as
    /// `[bin * ROFORMER_FRAMES + frame]` (`1025 * 801`).
    pub fn stft_segment(&self, sig: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let pad = ROFORMER_N_FFT / 2; // 1024
        let n = sig.len();
        let padded_len = n + 2 * pad;
        let mut padded = vec![0.0f32; padded_len];

        // Reflect padding matching `torch.stft(..., center=True, pad_mode='reflect')`.
        if n > 1 {
            for i in 0..pad {
                let src = reflect_idx(pad as isize - i as isize, n);
                padded[i] = sig[src];
            }
            padded[pad..pad + n].copy_from_slice(sig);
            for i in 0..pad {
                let src = reflect_idx((n as isize - 2) - i as isize, n);
                padded[pad + n + i] = sig[src];
            }
        } else if n == 1 {
            padded.fill(sig[0]);
        }

        let n_frames = (padded_len - ROFORMER_N_FFT) / ROFORMER_HOP + 1;
        let mut re = vec![0.0f32; ROFORMER_BINS * n_frames];
        let mut im = vec![0.0f32; ROFORMER_BINS * n_frames];
        let mut buf_in = self.r2c.make_input_vec();
        let mut buf_out = self.r2c.make_output_vec();

        for frame in 0..n_frames {
            let start = frame * ROFORMER_HOP;
            for i in 0..ROFORMER_N_FFT {
                buf_in[i] = padded[start + i] * self.window[i];
            }
            let _ = self.r2c.process(&mut buf_in, &mut buf_out);
            for b in 0..ROFORMER_BINS {
                let idx = b * n_frames + frame;
                re[idx] = buf_out[b].re;
                im[idx] = buf_out[b].im;
            }
        }
        (re, im)
    }

    /// Exact inverse STFT matching `torch.istft(n_fft=2048, hop_length=441,
    /// window=hann, center=True, normalized=False, length=out_len)`.
    pub fn istft_segment(
        &self,
        re: &[f32],
        im: &[f32],
        n_frames: usize,
        out_len: usize,
    ) -> Vec<f32> {
        let pad = ROFORMER_N_FFT / 2;
        let padded_len = (n_frames - 1) * ROFORMER_HOP + ROFORMER_N_FFT;
        let mut y = vec![0.0f32; padded_len];
        let mut norm = vec![0.0f32; padded_len];
        let mut spec = self.c2r.make_input_vec();
        let mut time = self.c2r.make_output_vec();
        let inv_n = 1.0f32 / ROFORMER_N_FFT as f32;

        for frame in 0..n_frames {
            for b in 0..ROFORMER_BINS {
                let idx = b * n_frames + frame;
                spec[b].re = re[idx];
                spec[b].im = im[idx];
            }
            // realfft requires DC and Nyquist imaginary parts to be strictly 0.
            spec[0].im = 0.0;
            spec[ROFORMER_BINS - 1].im = 0.0;

            let _ = self.c2r.process(&mut spec, &mut time);
            let start = frame * ROFORMER_HOP;
            for i in 0..ROFORMER_N_FFT {
                y[start + i] += time[i] * inv_n * self.window[i];
                norm[start + i] += self.win_sq[i];
            }
        }

        let mut out = vec![0.0f32; out_len];
        for i in 0..out_len {
            let p = pad + i;
            if p < padded_len && norm[p] > 1e-8 {
                out[i] = y[p] / norm[p];
            }
        }
        out
    }
}

#[inline]
fn reflect_idx(mut idx: isize, len: usize) -> usize {
    let n = len as isize;
    if n <= 1 {
        return 0;
    }
    let period = 2 * (n - 1);
    idx = idx.rem_euclid(period);
    if idx >= n {
        (period - idx) as usize
    } else {
        idx as usize
    }
}

/// Build the exact madmom/allin1 81-band logarithmic triangular filterbank
/// (`44.1 kHz`, `n_fft = 2048`, `12` bands/octave, `fmin = 30 Hz`, `fmax = 17000 Hz`,
/// `fref = 440 Hz`, `unique_filters = True`, `norm_filters = True`) with madmom's
/// `int16` PCM amplitude scale (`* 32768.0`) and `log10(1.0 + x)` compression.
/// Produces `spec` of shape `[4, n_frames, 81]` in exact `allin1` stem order:
/// **`[bass, drums, other, vocals]`**.
pub fn compute_allin1_log_spec(
    bass_mono: &[f32],
    drums_mono: &[f32],
    other_mono: &[f32],
    vocals_mono: &[f32],
    sr: usize,
) -> (Vec<f32>, usize) {
    const N_FFT: usize = 2048;
    const HOP: usize = 441; // 100 fps @ 44.1 kHz
    const N_BINS: usize = N_FFT / 2 + 1;
    const N_BANDS: usize = 81;
    const INT16_PCM_SCALE: f32 = 32768.0;

    let n_samples = bass_mono
        .len()
        .min(drums_mono.len())
        .min(other_mono.len())
        .min(vocals_mono.len());
    let n_frames = (n_samples / HOP).max(1);

    // Exact madmom `log_frequencies(12, 30, 17000, fref=440)` mapped to unique FFT bins.
    let bin_hz = sr as f64 / N_FFT as f64;
    let left_oct = (30.0f64 / 440.0).log2().floor() as i32;
    let right_oct = (17000.0f64 / 440.0).log2().ceil() as i32;
    let mut unique_bins: Vec<usize> = Vec::new();
    for k in (left_oct * 12)..=(right_oct * 12) {
        let f = 440.0 * 2.0f64.powf(k as f64 / 12.0);
        if (30.0..=17000.0).contains(&f) {
            let b = (f / bin_hz).round() as usize;
            if b >= 1 && b < N_BINS && unique_bins.last().copied() != Some(b) {
                unique_bins.push(b);
            }
        }
    }
    // madmom produces 83 unique bin edges -> 81 triangular filters; guard length cleanly.
    while unique_bins.len() < N_BANDS + 2 {
        let next = (unique_bins.last().copied().unwrap_or(1) + 1).min(N_BINS - 1);
        unique_bins.push(next);
    }

    let mut fb: Vec<Vec<(usize, f32)>> = Vec::with_capacity(N_BANDS);
    for m in 0..N_BANDS {
        let b_lo = unique_bins[m];
        let b_c = unique_bins[m + 1];
        let b_hi = unique_bins[m + 2];
        let mut weights = Vec::new();
        let mut w_sum = 0.0f64;
        for b in b_lo..=b_hi {
            let w = if b == b_c {
                1.0
            } else if b > b_lo && b < b_c {
                (b - b_lo) as f64 / (b_c - b_lo).max(1) as f64
            } else if b > b_c && b < b_hi {
                (b_hi - b) as f64 / (b_hi - b_c).max(1) as f64
            } else {
                0.0
            };
            if w > 0.0 {
                weights.push((b, w as f32));
                w_sum += w;
            }
        }
        if weights.is_empty() {
            weights.push((b_c, 1.0));
        } else if w_sum > 0.0 {
            let inv = (1.0 / w_sum) as f32;
            for (_, w) in &mut weights {
                *w *= inv;
            }
        }
        fb.push(weights);
    }

    let mut hann = [0.0f32; N_FFT];
    for (i, w) in hann.iter_mut().enumerate() {
        *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / N_FFT as f32).cos());
    }

    let stems = [bass_mono, drums_mono, other_mono, vocals_mono];
    let stride = n_frames * N_BANDS;
    let mut out = vec![0.0f32; 4 * stride];

    // Process all 4 stems concurrently across 4 OS threads (zero extra deps, ~3.5x faster).
    std::thread::scope(|scope| {
        let fb_ref = &fb;
        let hann_ref = &hann;
        for (sig, out_chunk) in stems.iter().zip(out.chunks_mut(stride)) {
            let sig = *sig;
            scope.spawn(move || {
                let mut planner = RealFftPlanner::<f32>::new();
                let r2c = planner.plan_fft_forward(N_FFT);
                let mut buf_in = r2c.make_input_vec();
                let mut buf_out = r2c.make_output_vec();
                let mut mag = [0.0f32; N_BINS];
                let half = N_FFT / 2;

                for frame in 0..n_frames {
                    let center = frame * HOP;
                    for i in 0..N_FFT {
                        let s_idx = center as isize + i as isize - half as isize;
                        let sample = if s_idx >= 0 && (s_idx as usize) < sig.len() {
                            sig[s_idx as usize]
                        } else {
                            0.0
                        };
                        buf_in[i] = sample * hann_ref[i];
                    }
                    let _ = r2c.process(&mut buf_in, &mut buf_out);
                    for b in 0..N_BINS {
                        mag[b] =
                            (buf_out[b].re * buf_out[b].re + buf_out[b].im * buf_out[b].im).sqrt();
                    }
                    let row_base = frame * N_BANDS;
                    for (band, weights) in fb_ref.iter().enumerate() {
                        let mut acc = 0.0f32;
                        for &(b, w) in weights {
                            acc += mag[b] * w;
                        }
                        out_chunk[row_base + band] = (1.0 + acc * INT16_PCM_SCALE).log10();
                    }
                }
            });
        }
    });

    (out, n_frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_allin1_log_spec_scales_by_int16_pcm_and_zeros_silence() {
        let sr = 44_100usize;
        let n_samples = 4410usize; // 10 frames @ 441 hop
        let silence = vec![0.0f32; n_samples];
        let (silent_spec, silent_frames) =
            compute_allin1_log_spec(&silence, &silence, &silence, &silence, sr);
        assert_eq!(silent_frames, 10);
        assert_eq!(silent_spec.len(), 4 * 10 * 81);
        assert!(
            silent_spec.iter().all(|&v| v == 0.0),
            "silence must produce exact 0.0 log-spectrogram values"
        );

        // Normalized 440 Hz sine wave (amplitude 0.5) on stem 0 (bass).
        let mut sine = vec![0.0f32; n_samples];
        for (i, s) in sine.iter_mut().enumerate() {
            *s = 0.5 * (2.0 * PI * 440.0 * i as f32 / sr as f32).sin();
        }
        let (spec, n_frames) = compute_allin1_log_spec(&sine, &silence, &silence, &silence, sr);
        assert_eq!(n_frames, 10);

        // Check a centered frame (frame 5) where the full 2048-sample Hann window sits inside the buffer.
        let frame = 5usize;
        let row = &spec[frame * 81..(frame + 1) * 81];
        let peak_log = row.iter().copied().fold(0.0f32, f32::max);

        // Compute the unscaled peak filterbank energy directly via the same FFT to verify
        // exact log10(1.0 + acc * 32768.0) scaling.
        let mut planner = RealFftPlanner::<f32>::new();
        let r2c = planner.plan_fft_forward(2048);
        let mut buf_in = r2c.make_input_vec();
        let mut buf_out = r2c.make_output_vec();
        let center = frame * 441;
        for i in 0..2048 {
            let hann = 0.5 * (1.0 - (2.0 * PI * i as f32 / 2048.0).cos());
            let idx = center + i - 1024;
            buf_in[i] = sine[idx] * hann;
        }
        r2c.process(&mut buf_in, &mut buf_out).unwrap();
        let peak_mag = buf_out
            .iter()
            .map(|c| (c.re * c.re + c.im * c.im).sqrt())
            .fold(0.0f32, f32::max);
        // With 32768.0 PCM scaling, the 440 Hz bin log10(1 + acc * 32768) is > 5.0
        // (without scaling it would be < 2.5).
        assert!(
            peak_log > 5.0 && peak_log.is_finite(),
            "expected int16-scaled log10 peak > 5.0, got {peak_log}"
        );
        let expected_upper = (1.0 + peak_mag * 32768.0).log10();
        assert!(
            peak_log <= expected_upper + 1e-3,
            "peak_log {peak_log} should not exceed single-bin upper bound {expected_upper}"
        );
    }
}
