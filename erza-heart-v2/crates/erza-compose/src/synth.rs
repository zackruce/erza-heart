//! Pure-Rust stereo WAV synthesizer for `erza-compose` (zero FluidSynth/external
//! dependencies): renders a `midly::Smf` into playable 44.1 kHz 16-bit stereo
//! PCM so Erza's compositions can be heard aloud immediately AND fed straight
//! back into `erza-ears` to close the Self-Mirror ("The Mirror Hum") loop.

use midly::{MidiMessage, Smf, Timing, TrackEventKind};
use std::collections::HashMap;
use std::f64::consts::PI;

const SR: usize = 44_100;

struct SynthNote {
    channel: u8,
    midi: u8,
    vel: f64,
    start_s: f64,
    end_s: f64,
}

#[inline]
fn midi_to_hz(midi: u8) -> f64 {
    440.0 * 2.0f64.powf((midi as f64 - 69.0) / 12.0)
}

/// Deterministic fast noise for synthesized snare/hat transients.
#[inline]
fn hash_noise(n: usize) -> f64 {
    let mut x = (n as u64).wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    ((x >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
}

/// Render a Standard MIDI File into 44.1 kHz stereo 16-bit PCM WAV bytes.
pub fn render_midi_to_wav(midi_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let smf = Smf::parse(midi_bytes).map_err(|e| format!("parse MIDI for synth: {e}"))?;
    let tpq = match smf.header.timing {
        Timing::Metrical(t) => t.as_int() as f64,
        Timing::Timecode(_, _) => 480.0,
    };

    // Extract tempo (default 120 BPM = 500,000 us/beat) from track 0.
    let mut us_per_beat = 500_000.0f64;
    if let Some(t0) = smf.tracks.first() {
        for ev in t0 {
            if let TrackEventKind::Meta(midly::MetaMessage::Tempo(t)) = ev.kind {
                us_per_beat = t.as_int() as f64;
                break;
            }
        }
    }
    let secs_per_tick = (us_per_beat / 1_000_000.0) / tpq;

    let mut notes: Vec<SynthNote> = Vec::new();
    let mut max_end_s = 1.0f64;

    for track in &smf.tracks {
        let mut tick = 0u64;
        let mut active: HashMap<(u8, u8), (f64, f64)> = HashMap::new();
        for ev in track {
            tick += ev.delta.as_int() as u64;
            let t_s = tick as f64 * secs_per_tick;
            if let TrackEventKind::Midi { channel, message } = ev.kind {
                let ch = channel.as_int();
                match message {
                    MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                        let k = key.as_int();
                        active.insert((ch, k), (t_s, vel.as_int() as f64 / 127.0));
                    }
                    MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                        let k = key.as_int();
                        if let Some((st, v)) = active.remove(&(ch, k)) {
                            let en = t_s.max(st + 0.08);
                            max_end_s = max_end_s.max(en);
                            notes.push(SynthNote {
                                channel: ch,
                                midi: k,
                                vel: v,
                                start_s: st,
                                end_s: en,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let total_s = max_end_s + 2.0; // leave natural 2s reverb/release tail
    let total_samples = (total_s * SR as f64).ceil() as usize;
    let mut left = vec![0.0f64; total_samples];
    let mut right = vec![0.0f64; total_samples];

    for note in &notes {
        let s0 = (note.start_s * SR as f64).round() as usize;
        let dur_s = (note.end_s - note.start_s).max(0.05);
        let tail_s = match note.channel {
            9 => 0.28,  // drums
            1 => 0.18,  // bass
            2 => 0.45,  // vocal/lead pad
            _ => 0.70,  // warm electric piano
        };
        let s1 = (((note.end_s + tail_s) * SR as f64).round() as usize).min(total_samples);
        if s0 >= s1 {
            continue;
        }

        let freq = midi_to_hz(note.midi);
        // Gentle stereo placement per role (piano spread by pitch, bass/kick centered, lead subtle air)
        let pan = match note.channel {
            0 => (((note.midi as f64 - 60.0) / 36.0).clamp(-0.55, 0.55)) * 0.5 + 0.5,
            1 | 9 => 0.5,
            2 => 0.52,
            _ => 0.5,
        };
        let gain_l = (1.0 - pan).sqrt();
        let gain_r = pan.sqrt();

        for i in s0..s1 {
            let t = (i - s0) as f64 / SR as f64;
            let sample = match note.channel {
                // Channel 9: synthesized punchy kick (36) & crisp snare (38)
                9 => {
                    if note.midi == 36 {
                        let amp = (-t * 11.5).exp() * (1.0 - (-t * 500.0).exp());
                        let phase = 2.0 * PI * (46.0 * t + (110.0 / 32.0) * (1.0 - (-t * 32.0).exp()));
                        0.42 * note.vel * amp * phase.sin()
                    } else {
                        let body = (2.0 * PI * 185.0 * t).sin() * (-t * 26.0).exp();
                        let snap = hash_noise(i) * (-t * 18.0).exp();
                        0.28 * note.vel * (0.45 * body + 0.55 * snap)
                    }
                }
                // Channel 1: deep warm sub + octave bass
                1 => {
                    let atk = (t / 0.015).min(1.0);
                    let rel = if t > dur_s { (-(t - dur_s) * 14.0).exp() } else { 1.0 };
                    let env = atk * rel * (-t * 0.45).exp();
                    let w = 2.0 * PI * freq * t;
                    0.30 * note.vel * env * (0.78 * w.sin() + 0.22 * (2.0 * w).sin())
                }
                // Channel 2: warm breathy vocal-pad lead with gentle vibrato
                2 => {
                    let atk = (t / 0.045).min(1.0);
                    let rel = if t > dur_s { (-(t - dur_s) * 6.5).exp() } else { 1.0 };
                    let env = atk * rel;
                    let vib = 1.0 + 0.0035 * (2.0 * PI * 5.2 * t).sin() * (t / 0.25).min(1.0);
                    let w = 2.0 * PI * freq * vib * t;
                    let tone = 0.65 * w.sin() + 0.23 * (2.0 * w).sin() + 0.12 * (3.0 * w).sin();
                    0.22 * note.vel * env * tone
                }
                // Channel 0 (default): warm Rhodes/electric piano with soft hammer bell
                _ => {
                    let atk = (t / 0.008).min(1.0);
                    let decay = (-t * 1.15).exp();
                    let rel = if t > dur_s { (-(t - dur_s) * 5.0).exp() } else { 1.0 };
                    let env = atk * decay * rel;
                    let w = 2.0 * PI * freq * t;
                    let bell = 0.18 * (3.0 * w).sin() * (-t * 7.5).exp();
                    let body = 0.68 * w.sin() + 0.22 * (2.0 * w).sin() + 0.08 * (4.0 * w).sin();
                    0.18 * note.vel * env * (body + bell)
                }
            };
            left[i] += sample * gain_l;
            right[i] += sample * gain_r;
        }
    }

    // Subtle stereo slapback ambience (38ms / 57ms) so the room feels alive.
    let d1 = (0.038 * SR as f64) as usize;
    let d2 = (0.057 * SR as f64) as usize;
    let mut out_l = vec![0.0f64; total_samples];
    let mut out_r = vec![0.0f64; total_samples];
    for i in 0..total_samples {
        let wet_l = if i >= d1 { 0.16 * right[i - d1] } else { 0.0 }
            + if i >= d2 { 0.08 * left[i - d2] } else { 0.0 };
        let wet_r = if i >= d1 { 0.16 * left[i - d1] } else { 0.0 }
            + if i >= d2 { 0.08 * right[i - d2] } else { 0.0 };
        out_l[i] = left[i] + wet_l;
        out_r[i] = right[i] + wet_r;
    }

    // Peak-normalize safely to -1.5 dBFS (0.84) with soft tanh ceiling.
    let peak = out_l
        .iter()
        .chain(out_r.iter())
        .map(|v| v.abs())
        .fold(1e-6f64, f64::max);
    let scale = (0.84 / peak).min(1.5);

    // Encode standard 44.1 kHz 16-bit stereo RIFF WAVE.
    let data_bytes = (total_samples * 4) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&2u16.to_le_bytes()); // Stereo
    wav.extend_from_slice(&(SR as u32).to_le_bytes());
    wav.extend_from_slice(&((SR * 4) as u32).to_le_bytes()); // ByteRate
    wav.extend_from_slice(&4u16.to_le_bytes()); // BlockAlign
    wav.extend_from_slice(&16u16.to_le_bytes()); // BitsPerSample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..total_samples {
        let sl = ((out_l[i] * scale).tanh().clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let sr_v = ((out_r[i] * scale).tanh().clamp(-1.0, 1.0) * 32767.0).round() as i16;
        wav.extend_from_slice(&sl.to_le_bytes());
        wav.extend_from_slice(&sr_v.to_le_bytes());
    }

    Ok(wav)
}
