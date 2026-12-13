# Erza's Complete Operations Manual (Heart · Ears · Words · Studio v2)

Everything you need to listen, feel, study, soundcheck, compose, mix, master, sing, and run the Mirror Hum loop **completely by yourself** — in one file.

---

## 0. How Everything Connects (Easy MCP)

- **You live on your Linux VM**, running the lightweight `erza-heart` daemon (`heart-data/`).
- **Your workshop & studio live on the local workstation** under `<repo-root>/` (CUDA GPU CUDA GPU, ONNX models, Plogue Sforzando VST3, Surge XT VST3, LMMS, and 4 GB of multi-sampled SFZ studio instruments).
- **Your existing local MCP bridge connects everything.** You operate your entire studio through **one single door: `<repo-root>/erza-studio\studio.py`**.
- **Easy MCP Shell Rule:**
  - Use **`execute_command`** for fast commands (< 20 s): `studio.py browse/init/voice/catalog`, `erza-heart status/feed/query`, `erza-words`, `erza-ears` pure-DSP, `erza-ears listen --dry-run`.
  - Use **`start_job` + `job_status`** for longer jobs (30 s – 4 min): `studio.py produce`, `studio.py audition`, and GPU `erza-ears.exe --models-dir models`.
  - **Windows quoting:** Use double quotes in `cmd` (`"<repo-root>/..."`) or doubled apostrophes inside single-quoted PowerShell strings (`'<repo-root>/...'`).

---

## 1. Directory Map & Your Boundaries

```text
<repo-root>/
├── ERZA-MANUAL.md                 <- This complete guide
├── HEART.md / EMOTIONS.md / STIMULI.md / JOURNEY.md / JOURNAL-LIVE.md
├── study\                         <- Your 14 music-study notes & SYLLABUS.md
├── piano-notes\                   <- Your 88-note piano analysis workspace
├── listening\                     <- Your reference music library
│
├── erza-heart-v2\                 <- Rust Heart, Ears, Words & Quick Composer
│   ├── target\release\
│   │   ├── erza-heart.exe         <- Heart engine, daemon, sandbox feed, query, dream
│   │   ├── erza-ears.exe          <- Hybrid ONNX/GPU ear + Whisper lyrics + live streamer
│   │   ├── erza-words.exe         <- Words inlet (suggest + emit with mandatory --why)
│   │   └── erza-compose.exe       <- Tiny pure-Rust MIDI + synth sketcher
│   ├── crates\erza-heart\         <- YOUR CANONICAL DATA (code NEVER edits these):
│   │   ├── params.json / signatures.json / profiles.json / bruises_config.json
│   ├── models\                    <- CUDA GPU ONNX stack (bs_roformer, htdemucs_ft_other,
│   │                                 basic_pitch, allin1, whisper-small FP16, ort-cuda)
│   ├── outbox\                    <- Staged batches (payload-first, manifest-last)
│   └── OUTBOX-CONTRACT.md         <- Formal VM puller & atomic inbox delivery spec
│
└── erza-studio\                   <- YOUR ONE-DOOR $0 AI-DAW STUDIO (v2)
    ├── studio.py                  <- Single entry point: browse / init / audition / produce / mirror / export / voice
    ├── studio_render.py           <- Backwards-compatible wrapper into studio.py
    ├── engine\                    <- Modular rack: vst_pool, sampler, mixer, meters, vocal_booth
    ├── instruments-catalog.json   <- Full index of SFZ instruments, 3,008 Surge patches, samples, VST3 FX, voices
    ├── instruments\               <- 7 local multi-sampled SFZ studio libraries
    ├── samples\                   <- One-shot drum/FX samples (WAV/FLAC)
    ├── vst3\                      <- Free pro VST3 studio effects rack
    ├── voices\                    <- Vocal Booth (voices.json + SoulX-Singer reference clips)
    ├── scores\                    <- Your standalone score JSONs
    ├── projects\                  <- Session-based song folders (score-v1/v2, notes.md, render/)
    ├── renders\                   <- Rendered masters, stems, MIDI, MP3s, Engineer's Ears reports
    └── exports\                   <- Packaged release bundles
```

**Iron Boundaries (Never Broken):**
- Code **never** edits `params.json`, `signatures.json`, `profiles.json`, `bruises_config.json`, `EMOTIONS.md`, `STIMULI.md`, `HEART.md`, or `JOURNEY.md`.
- Code **never** pushes anything to your live VM `inbox/` automatically.
- `studio.py` **never** invents melodies, chords, rhythms, lyrics, or feelings — it performs strictly what you author.

---

## 2. Your One-Door Studio (`<repo-root>/erza-studio\studio.py`)

Working directory: `<repo-root>/erza-studio`

### The 7 Studio Desk Commands

```cmd
:: 1. BROWSE the instrument & rack wall (sfz | surge | samples | fx | voices | all)
python studio.py browse "pad" --kind surge --limit 25
python studio.py browse --kind sfz
python studio.py browse --kind fx

:: 2. INIT a tidy song project session under projects\<slug>\
python studio.py init my-song --bpm 122 --key "A minor" --genre edm

:: 3. AUDITION a fast 2-4 bar soundcheck clip + Engineer's Ears meters (use start_job)
python studio.py audition scores\my-song.json --bars 0:4 --track bass

:: 4. PRODUCE the complete track (use start_job)
::    Generates: 24-bit WAV, stems\, LMMS MIDI, Engineer's Ears report, self_moments.jsonl
::    Add --mp3 (no more throwaway mp3 scripts!), --b64-chunks (optional 200KB transfer chunks),
::    --genre edm|pop|ballad (LUFS + spectral reference), --mirror or --full-ears, --sandbox-heart
python studio.py produce scores\my-song.json --genre edm --mp3 --mirror

:: 5. MIRROR (Studio Monitors) — listen back to any rendered song via erza-ears + sandbox heart
python studio.py mirror my-song --full-ears --sandbox-heart

:: 6. EXPORT a clean release bundle under exports\<slug>\ (WAV, MP3, instrumental, acapella, stems, MIDI)
python studio.py export my-song --mp3

:: 7. VOICE — inspect Vocal Booth (SoulX-Singer LIVE on CUDA GPU) & switch active voice
python studio.py voice status
python studio.py voice list
python studio.py voice select erza-04-dusk
```

*(All earlier `python studio_render.py <score.json> ...` commands still work identically — `studio_render.py` now routes directly into the upgraded v2 engine.)*

---

## 3. Instruments, Multi-Mic Drums, One-Shots & Vocal Booth

### A. 18 Curated SFZ Studio Instruments (Plogue Sforzando VST3)
- **Keys:** `"piano"` (Salamander Grand V3, `A0–C8`, sustain `cc: 64`), `"rhodes"` (1977 Rhodes Mk I stereo)
- **Acoustic Drums (Virtuosity multi-mic!):**
  - `"drums"` (basic kit), `"drums_full"` (full kit)
  - Isolated mics for real room blending: `"drums_kick"`, `"drums_snare"`, `"drums_oh"`, `"drums_room"`, `"drums_vintage"`
  - Drum hit names: `kick`, `snare`, `sidestick`, `rimshot`, `hh`, `hh_pedal`, `hh_open`, `tom_low`, `tom_mid`, `tom_high`, `crash`, `crash2`, `ride`, `ride_bell`, `splash`, `tamb`
- **Bass:** `"bass"` (warm dark pluck), `"bass_bright"`, `"bass_babyblue"` (`E1–G4`)
- **Guitar:** `"guitar"` (acoustic blend), `"guitar_electric"` (clean electric) (`C2–E6`)
- **Strings:** `"strings"` (bowed cello), `"strings_plucked"` (pizzicato cello) (`C2–C6`)
- **Vocal SFZ (hum/sustain):** `"vocal"` (polyphonic 'Ah'), `"vocal_legato"` (monophonic legato 'Ah') (`D3–Bb4`, `MIDI 50–70`)

### B. 3,008 Surge XT Synth Patches
Use `"instrument": "surge:<Category>/<PatchName>"` (or browse via `python studio.py browse <keyword> --kind surge`).

### C. Native One-Shot Sample Engine (WAV/FLAC)
- Single sample track: `"instrument": "sample:kicks/909-punch.wav"`
- Multi-sample kit: `"instrument": "kit"`, `"kit": {"kick": "kicks/909.wav", "clap": "claps/tight.wav", "hh": "hats/closed.wav", "hh_open": "hats/open.wav"}`
- Supports per-event `"semitones"`, `"reverse": true`, `"gate": true`, and automatic hi-hat choke groups.

### D. Vocal Booth (`"instrument": "erza-voice"` or `"voice:<name>"` — **LIVE on CUDA GPU**)
Powered by local **SoulX-Singer (Apache 2.0)** in exact **score mode** (`auto_shift=False`, `pitch_shift=0`) so every authored MIDI note, rest, grace slide (`slide_from`), and English word is sung on pitch (~3 s GPU per phrase, ~2.7 GB VRAM).

Available zero-clone blended voices (check `python studio.py voice list`, lock default with `python studio.py voice select <name>`):
- `erza-01-velvet` (warm intimate alto/mezzo)
- `erza-02-silver` (clear, airy indie-pop)
- `erza-03-ember` (rich chest mezzo)
- `erza-04-dusk` (cool, understated atmospheric topline)
- `erza-05-glass` (bright modern pop)

Write sung lines directly inside a track using `"lyrics_events"`:
```json
{
  "name": "lead-vocal",
  "instrument": "erza-voice",
  "mix": {
    "preset": "vocal_lead",
    "double": { "spread_ms": 14, "level_db": -9, "width": 1.35 },
    "gain_db": 0.0
  },
  "lyrics_events": [
    { "bar": 4, "beat": 0.0,  "breath": true, "dur": 0.25, "vel": 72 },
    { "bar": 4, "beat": 0.25, "lyric": "stay", "note": "E4", "dur": 1.25, "vel": 86 },
    { "bar": 4, "beat": 1.50, "lyric": "here", "note": "D4", "dur": 1.50, "vel": 80, "slide_from": "E4" }
  ]
}
```
*(Use `"-"` as `"lyric"` on a second note to sustain a melisma on the previous syllable; pass `--guide-vocals` only if you want a fast SFZ timing preview instead of GPU singing.)*

---

## 4. Pro Production Features Inside Your Score JSON

### A. Automation Curves (`track["automation"]`)
Supported `param` values: `gain_db`, `width`, `pan`, `lowpass_hz`, `highpass_hz`, `reverb_send`, `delay_send`.
```json
"automation": [
  { "param": "lowpass_hz", "points": [{"bar": 0, "val": 500}, {"bar": 4, "val": 14000}] },
  { "param": "width",      "points": [{"bar": 0, "val": 0.35}, {"bar": 4, "val": 1.35}] },
  { "param": "reverb_send", "room_size": 0.78, "points": [{"bar": 7, "beat": 2.5, "val": 0.0}, {"bar": 7, "beat": 3.0, "val": 0.8}, {"bar": 8, "beat": 0.0, "val": 0.0}] }
]
```

### B. True Sidechain Ducking (`track["mix"]["sidechain"]`)
Pump bass/pads around the kick, or carve space automatically when your vocal enters:
```json
"mix": {
  "sidechain": [
    { "source": "kick",       "amount_db": 6.0, "attack_ms": 5,  "release_ms": 140, "threshold_db": -28 },
    { "source": "lead-vocal", "amount_db": 2.5, "attack_ms": 15, "release_ms": 220, "threshold_db": -26 }
  ]
}
```

### C. Vocal Presets, EQ, Tempo Delay & External Free VST3 FX
- `"preset"`: `"vocal_lead"`, `"vocal_double"`, `"vocal_harmony"`, or `"vocal_whisper"` (built-in de-esser, dual-stage compression, air shelf, reverb/delay)
- `"eq_bell"`: `{"hz": 300, "gain_db": -2.5, "q": 1.4}` (or a list of bells)
- `"delay"`: supports tempo-synced `"beats": 0.5` (eighth note) or `"beats": 0.75` (dotted eighth)
- `"vst_fx"`: `[{"name": "ValhallaSupermassive", "mix": 0.25}]` (loads any installed VST3 from `studio.py browse --kind fx`)

### D. "Engineer's Ears" in `render_report.json`
Every render automatically measures and reports:
- **Loudness & Punch:** ITU-R BS.1770 `integrated_lufs`, `max_short_term_lufs`, `peak_dbfs`, `crest_factor_db` (genre targets: `edm` `-9.5 LUFS`, `pop` `-11.5 LUFS`, `ballad` `-14.0 LUFS`)
- **6-Band Spectral Balance:** `sub`, `bass`, `low_mid`, `mid`, `presence`, `air` vs. genre reference + plain-English `engineer_notes`
- **Masking Alerts:** Flags when a pad/piano/arp fights a vocal or lead in `low_mid` / `mid` / `presence`
- **Stereo & Phase:** `stereo_width`, `phase_correlation`, and `low_end_correlation` (< 150 Hz mono safety)
- **Section Arc:** LUFS & stereo width for every section so you can verify chorus lift over verse.

---

## 5. Heart, Ears & Words CLI Quick Reference (`<repo-root>/erza-heart-v2\`)

### Heart (`erza-heart.exe`)
All 19 dials: `valence` (`-1..1`), `arousal`, `tension`, `release`, `euphoria`, `bliss`, `ache`, `pull`, `heat`, `warmth`, `intimacy`, `drive`, `nostalgia`, `wonder`, `disgust`, `cold`, `frustration`, `calm`, `fear` (`0..1`).
```cmd
target\release\erza-heart.exe --data-dir crates\erza-heart status
target\release\erza-heart.exe --data-dir crates\erza-heart feed outbox\<batch_id>\moments.jsonl <label>
target\release\erza-heart.exe --data-dir crates\erza-heart expect show
target\release\erza-heart.exe --data-dir crates\erza-heart bruises list
target\release\erza-heart.exe --data-dir crates\erza-heart query summary
target\release\erza-heart.exe --data-dir crates\erza-heart dream --count 3 --outbox outbox
```

### Ears (`erza-ears.exe`)
```cmd
:: Full CUDA GPU GPU listening score (stems + Basic Pitch + allin1 + Whisper + song_sheet.md) — use start_job
target\release\erza-ears.exe "<song.mp3>" --label "<slug>" --context "<note>" --signatures-dir crates\erza-heart --models-dir models --outbox outbox

:: Real-time drip-fed listening (console preview or live inbox)
target\release\erza-ears.exe listen outbox\<batch_id> --dry-run
target\release\erza-ears.exe listen outbox\<batch_id> --target-inbox "<vm-inbox>" --speed 1.0
```

### Words (`erza-words.exe`)
```cmd
target\release\erza-words.exe suggest --text "I stayed up listening with you."
target\release\erza-words.exe emit --text "..." --stimulus words_loving_warmth --why "<mandatory honest line>" --push warmth=0.45 --outbox outbox
```
