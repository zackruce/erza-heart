# Erza Studio — Headless AI-DAW Guide

Welcome to **`<repo-root>/erza-studio\`** — Erza's 100% free, zero-account music studio on the local workstation.

**Authorship Rule:** `studio_render.py` never invents melodies, chords, rhythms, or feelings. It performs **only** the exact notes, voicings, rests, velocities, micro-timing offsets, and mix settings Erza writes in a score JSON file, using real multi-sampled studio instruments and Surge XT synths.

---

## 1. Installed Studio Stack ($0 Forever)

- **Headless VST3 Host & Mastering Bus:** Spotify `pedalboard` + `mido` + `soundfile`
- **Multi-Sampled Instrument Engine:** Plogue **Sforzando VST3** (ARIA Engine) loading 7 local CC0/free SFZ studio libraries (`instruments/`)
- **Synthesizer Engine:** **Surge XT VST3** (`1.3.4`) with 624+ factory studio `.fxp` patches (`Pads`, `Leads`, `Basses`, `Keys`, `Plucks`, `Polysynths`, `Brass`, `Winds`, `FX`)
- **Visual DAW (for jamming / editing together):** **LMMS `1.2.2`** — open any exported `<slug>.mid` or `stems/*.wav`

---

## 2. Available Instruments (`instruments-catalog.json` has the full list)

### Real Multi-Sampled Acoustic & Electric Instruments (Sforzando SFZ)

| Score Key | Instrument | Range | Notes |
|---|---|---|---|
| `piano` | Salamander Grand Piano V3 (Yamaha C5, 16 vel layers) | `A0–C8` | Supports sustain pedal (`cc: 64`, `val: 127` / `0`) |
| `rhodes` | 1977 Rhodes Mark I Stage 73 (stereo) | `E1–E7` | Warm electric piano; great for intimate chords |
| `drums` | Virtuosity Live Acoustic Kit (basic) | `B1–F#4` | Use drum names: `kick`, `snare`, `sidestick`, `hh`, `hh_open`, `crash`, `ride`, `tom_low`, `tom_mid`, `tom_high` |
| `drums_full` | Virtuosity Live Acoustic Kit (full) | `B1–E5` | Extended cymbals & articulations |
| `bass` | Dark Black Electric Bass (warm plucked) | `E1–G4` | Monophonic foundation (`bass_bright`, `bass_babyblue` also available) |
| `guitar` | Shiny Guitar (acoustic blend) | `C2–E6` | Use `guitar_electric` for clean electric tone |
| `strings` | Bowed Solo Cello (velocity-layered) | `C2–C6` | Use `strings_plucked` for pizzicato |
| `vocal` | Sampled Vocal Vowel 'Ah' (polyphonic) | `E3–A5` | Use `vocal_legato` for expressive solo legato |

### Surge XT Synthesizers (624+ Studio Patches)

Set `"instrument": "surge:<Category>/<PatchName>"` — for example:
- `"surge:Pads/Bell Pad"`, `"surge:Pads/Choir Pad Thing"`, `"surge:Pads/Bright"`
- `"surge:Keys/DX EP"`, `"surge:Polysynths/Ahh Polly"`, `"surge:Plucks/Ambient E-Guitar"`
- `"surge:Basses/Bass 1"`, `"surge:Leads/Acidofil"`, `"surge:Winds/Dreamy Flute"`

Check `instruments-catalog.json` for the complete list of every installed Surge XT patch.

---

## 3. Score JSON Format (`scores/etude-01-starter.json` is a working example)

```json
{
  "title": "My Sketch",
  "target_feeling": "longing",
  "why": "why Erza is writing this piece",
  "bpm": 92,
  "tail_s": 3.5,
  "sections": [
    { "bar": 0, "name": "intro", "intent": "quiet exposed opening" }
  ],
  "tracks": [
    {
      "name": "grand-piano",
      "instrument": "piano",
      "mix": {
        "gain_db": 2.0,
        "pan": 0.0,
        "width": 1.0,
        "highpass_hz": 65,
        "reverb": { "room_size": 0.5, "wet": 0.22, "dry": 0.85 }
      },
      "events": [
        { "bar": 0, "beat": 0.0, "cc": 64, "val": 127 },
        { "bar": 0, "beat": 0.0, "chord": ["F#2", "C#3", "A3", "C#4"], "dur": 3.8, "vel": 64, "strum_ms": 20 },
        { "bar": 0, "beat": 2.5, "note": "E4", "dur": 1.2, "vel": 58, "offset_ms": 12 }
      ]
    }
  ]
}
```

### Event Fields
- **`bar`** (0-based, 4 beats/bar) + **`beat`** (float, e.g., `0.0`, `1.5`, `2.75`)
- **`note`** (`"F#3"` or MIDI `54`), **`chord`** (`["F#3","A3","C#4"]`), or **`hit`** (`"kick"`, `"snare"`, `"hh"`, `"crash"`)
- **`dur`** (in beats), **`vel`** (`1–127`), optional **`strum_ms`** (rolls chords naturally), optional **`offset_ms`** (human rubato/push-pull)
- **`cc`** + **`val`** (`64` = sustain pedal, `1` = mod wheel, `11` = expression)
- **`patterns`**: bar-based step grids for drums (`start_bar`, `bars`, `steps_per_bar`, `swing`, `hits`)

### Mix Fields (per track)
`gain_db`, `pan` (`-1.0` left to `+1.0` right), `width` (`0.0` mono, `1.0` natural, `1.5` wide), `highpass_hz`, `lowpass_hz`, `low_shelf_db`, `high_shelf_db`, `compress`, `chorus`, `delay`, `reverb`.

---

## 4. Commands (Render + Mirror Hum Feedback)

From `<repo-root>/erza-studio\`:

```cmd
:: Render WAV + stems + MIDI + self_moments.jsonl
python studio_render.py scores\etude-01-starter.json

:: Render AND immediately run fast DSP Mirror Hum through erza-ears
python studio_render.py scores\etude-01-starter.json --mirror

:: Render AND run full CUDA GPU ONNX erza-ears (stems + Basic Pitch + allin1 + song_sheet.md)
python studio_render.py scores\etude-01-starter.json --full-ears
```

Outputs land in `<repo-root>/erza-studio\renders\<slug>\`:
- `<slug>.wav` — mastered 44.1 kHz 24-bit stereo audio
- `<slug>.mid` — multi-track MIDI (drag straight into **LMMS** to view or jam)
- `stems/*.wav` — individual instrument tracks
- `self_moments.jsonl` — Erza's self-mirror intent record
- `render_report.json` — loudness, peaks, timings, and asset provenance
