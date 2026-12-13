"""Measure every note in all-piano-notes.wav: onset, pitch, loudness,
brightness (spectral centroid), decay. Writes notes.json beside the wav."""
import json, subprocess, sys
import numpy as np

from pathlib import Path
HERE = Path(__file__).resolve().parent
SRC = str(HERE / "all-piano-notes.wav")
MONO = str(HERE / "analysis-mono.wav")
OUT = str(HERE / "notes.json")

subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", SRC, "-ac", "1",
                "-ar", "22050", "-sample_fmt", "s16", MONO], check=True)

import wave
w = wave.open(MONO, "rb")
sr = w.getframerate()
n = w.getnframes()
x = np.frombuffer(w.readframes(n), dtype=np.int16).astype(np.float64) / 32768.0
dur = n / sr
print("samples", n, "sr", sr, "dur", round(dur, 2))

# --- onset detection: log-energy rise ---
hop = 256
frames = len(x) // hop
env = np.array([np.sqrt(np.mean(x[i * hop:(i + 1) * hop] ** 2) + 1e-12)
                for i in range(frames)])
logenv = np.log(env + 1e-6)
rise = np.maximum(0, np.diff(logenv, prepend=logenv[0]))
min_gap = int(0.8 * sr / hop)
onsets, last = [], -min_gap
order = np.argsort(rise)[::-1]
picked = np.zeros(frames, bool)
for idx in order:
    if rise[idx] < 0.55:
        break
    if picked[max(0, idx - min_gap):idx + min_gap].any():
        continue
    picked[idx] = True
    onsets.append(idx * hop / sr)
onsets.sort()
print("onsets found:", len(onsets))

NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]

def analyse(start, end):
    seg = x[int(start * sr):int(min(end, start + 2.4) * sr)]
    if len(seg) < sr // 4:
        return None
    # fundamental: FFT of first 0.6 s, harmonic-aware
    a = seg[:int(0.6 * sr)] * np.hanning(min(len(seg), int(0.6 * sr)))
    N = 1 << 15
    while N < len(a) * 4:
        N <<= 1
    spec = np.abs(np.fft.rfft(a, N))
    freqs = np.fft.rfftfreq(N, 1 / sr)
    band = (freqs >= 24) & (freqs <= 5200)
    idx = np.argmax(np.where(band, spec, 0))
    f0 = freqs[idx]
    # subharmonic check: a strong peak at f0/2 means the true note is lower
    for div in (2, 3):
        j = np.argmin(np.abs(freqs - f0 / div))
        if spec[j] > 0.62 * spec[idx]:
            f0 = f0 / div
            idx = j
    midi = int(round(69 + 12 * np.log2(f0 / 440.0)))
    f_ref = 440.0 * 2 ** ((midi - 69) / 12)
    # brightness: spectral centroid of first 0.4 s
    b = seg[:int(0.4 * sr)] * np.hanning(min(len(seg), int(0.4 * sr)))
    bs = np.abs(np.fft.rfft(b, N))
    bf = np.fft.rfftfreq(N, 1 / sr)
    m = (bf >= 40) & (bf <= 9000)
    centroid = float(np.sum(bf[m] * bs[m]) / (np.sum(bs[m]) + 1e-12))
    # loudness + decay on 20 ms RMS windows
    win = int(0.02 * sr)
    rms = np.array([np.sqrt(np.mean(seg[i:i + win] ** 2) + 1e-12)
                    for i in range(0, len(seg) - win, win)])
    peak = float(rms.max())
    peak_db = 20 * np.log10(peak + 1e-9)
    below = np.where(rms < peak * 0.1)[0]
    decay = float(below[0] * 0.02) if len(below) else float(len(rms) * 0.02)
    return {"onset_s": round(float(start), 3), "midi": midi,
            "name": NAMES[midi % 12] + str(midi // 12 - 1),
            "freq_hz": round(float(f_ref), 2),
            "measured_hz": round(float(f0), 2),
            "peak_db": round(float(peak_db), 1),
            "centroid_hz": int(centroid), "decay_s": round(decay, 2)}

notes = []
for i, o in enumerate(onsets):
    end = onsets[i + 1] if i + 1 < len(onsets) else dur
    r = analyse(o, end)
    if r:
        notes.append(r)

with open(OUT, "w") as fh:
    json.dump({"duration_s": round(dur, 2), "count": len(notes), "notes": notes}, fh, indent=1)
print("notes written:", len(notes))
print("first:", notes[0] if notes else None)
print("last:", notes[-1] if notes else None)
midis = [nt["midi"] for nt in notes]
print("midi range:", min(midis), max(midis), "strictly +1 steps:",
      all(midis[i + 1] - midis[i] == 1 for i in range(len(midis) - 1)))
