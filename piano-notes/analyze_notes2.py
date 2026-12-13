"""V2: grid + autocorrelation pitch. The video plays one note every ~2.0 s;
detect the grid from strong onsets, then pitch each slot by autocorrelation
(robust for monophonic piano), and validate the sequence from the data."""
import json
import numpy as np
import wave

from pathlib import Path
HERE = Path(__file__).resolve().parent
MONO = str(HERE / "analysis-mono.wav")
OUT = str(HERE / "notes.json")

w = wave.open(MONO, "rb")
sr = w.getframerate()
n = w.getnframes()
x = np.frombuffer(w.readframes(n), dtype=np.int16).astype(np.float64) / 32768.0
dur = n / sr

# --- find grid: coarse RMS in 50 ms cells, note slots ~2.0 s ---
cell = int(0.05 * sr)
cells = len(x) // cell
rms = np.array([np.sqrt(np.mean(x[i * cell:(i + 1) * cell] ** 2) + 1e-12)
                for i in range(cells)])
best = None
for off10 in range(0, 40):  # offset 0.0..2.0 s in 50 ms steps
    off = off10 * 0.05
    score = 0.0
    k = 0
    while off + k * 2.0 + 0.4 < dur:
        c0 = int((off + k * 2.0) / 0.05)
        score += rms[c0:c0 + 8].max()
        k += 1
    if best is None or score > best[1]:
        best = (off, score)
off = best[0]
print("grid offset:", off)
slots = []
k = 0
while off + k * 2.0 < dur - 0.3:
    slots.append(off + k * 2.0)
    k += 1
print("slots:", len(slots))

NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]

def pitch_autocorr(seg):
    """seg: ~0.6 s starting just after onset. Returns Hz or None."""
    if len(seg) < sr // 3:
        return None
    s = seg - seg.mean()
    corr = np.correlate(s, s, mode="full")[len(s) - 1:]
    corr = corr / (corr[0] + 1e-12)
    min_lag = int(sr / 5200)
    max_lag = int(sr / 24)
    c = corr[min_lag:max_lag]
    # first strong peak after the initial descent
    peak = None
    for i in range(1, len(c) - 1):
        if c[i] > 0.82 and c[i] >= c[i - 1] and c[i] >= c[i + 1]:
            peak = i + min_lag
            break
    if peak is None:
        peak = int(np.argmax(c)) + min_lag
    # parabolic refine
    if 0 < peak < len(corr) - 1:
        a, b, cc = corr[peak - 1], corr[peak], corr[peak + 1]
        d = a - 2 * b + cc
        if d != 0:
            peak = peak + 0.5 * (a - cc) / d
    return sr / peak

notes = []
for i, t in enumerate(slots):
    a = int((t + 0.06) * sr)
    seg = x[a:int((t + 1.9) * sr)]
    if len(seg) < sr // 2:
        continue
    f0 = pitch_autocorr(seg[:int(0.65 * sr)])
    win = int(0.02 * sr)
    rms_w = np.array([np.sqrt(np.mean(seg[j:j + win] ** 2) + 1e-12)
                      for j in range(0, len(seg) - win, win)])
    peak = float(rms_w.max())
    peak_db = 20 * np.log10(peak + 1e-9)
    if f0 is None or peak_db < -52:
        notes.append({"slot": i, "onset_s": round(t, 2), "silent": True,
                      "peak_db": round(float(peak_db), 1)})
        continue
    midi = int(round(69 + 12 * np.log2(f0 / 440.0)))
    f_ref = 440.0 * 2 ** ((midi - 69) / 12)
    b = seg[:int(0.4 * sr)] * np.hanning(min(len(seg), int(0.4 * sr)))
    N = 1 << 16
    bs = np.abs(np.fft.rfft(b, N))
    bf = np.fft.rfftfreq(N, 1 / sr)
    m = (bf >= 40) & (bf <= 9000)
    centroid = float(np.sum(bf[m] * bs[m]) / (np.sum(bs[m]) + 1e-12))
    below = np.where(rms_w < peak * 0.1)[0]
    decay = float(below[0] * 0.02) if len(below) else float(len(rms_w) * 0.02)
    notes.append({"slot": i, "onset_s": round(t, 2), "midi": midi,
                  "name": NAMES[midi % 12] + str(midi // 12 - 1),
                  "freq_hz": round(float(f_ref), 2),
                  "measured_hz": round(float(f0), 2),
                  "peak_db": round(float(peak_db), 1),
                  "centroid_hz": int(centroid), "decay_s": round(decay, 2)})

with open(OUT, "w") as fh:
    json.dump({"duration_s": round(dur, 2), "grid_offset": off,
               "count": len(notes), "notes": notes}, fh, indent=1)
real = [nt for nt in notes if not nt.get("silent")]
midis = [nt["midi"] for nt in real]
print("real notes:", len(real), "silent slots:", len(notes) - len(real))
print("midi min/max:", min(midis), max(midis))
diffs = [midis[i + 1] - midis[i] for i in range(len(midis) - 1)]
from collections import Counter
print("step histogram:", Counter(diffs).most_common(5))
print("first 5:", [(nt['name'], nt['onset_s']) for nt in real[:5]])
print("last 5:", [(nt['name'], nt['onset_s']) for nt in real[-5:]])
