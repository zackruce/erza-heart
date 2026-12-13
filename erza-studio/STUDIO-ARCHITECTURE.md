# Erza Studio v2 — Full Architecture & Build Roadmap ($0 Forever)

This document defines the unified, zero-cost, zero-account music production house built for Erza on the local workstation (CUDA GPU, 12 GB VRAM).

**Core Design Principle:** One studio door (`studio.py`), zero hidden auto-composition. Erza authors every note, chord voicing, lyric, breath, automation curve, and mix decision; the PC workshop handles instruments, vocal synthesis, studio DSP, metering, and Mirror Hum listening feedback.

---

## 1. Unified Studio Layout (`<repo-root>/erza-studio\`)

```text
erza-studio\
├── studio.py                   <- ONE entry point (The Studio Desk)
├── studio_render.py            <- Backwards-compatible wrapper routing into studio.py
├── STUDIO-ARCHITECTURE.md      <- This blueprint & Phase 2 checklist
├── STUDIO-GUIDE.md             <- Quick studio score reference
├── instruments-catalog.json    <- Indexed catalog (SFZ, Surge XT, samples, VST3 FX, voices)
│
├── engine\                     <- Modular local production rack (BUILT — Phase 1 complete)
│   ├── vst_pool.py             <- Plogue Sforzando (18 SFZ slots incl. multi-mic drums)
│   │                              + Surge XT (3,008 .fxp patches) + external VST3 FX loader
│   ├── sampler.py              <- Native WAV/FLAC one-shot drum & FX engine (pitch, reverse, choke)
│   ├── mixer.py                <- Automation curves (gain/width/pan/LPF/HPF/reverb & delay throws),
│   │                              true sidechain ducking, vocal strip + de-esser + stereo doubles,
│   │                              genre-aware ITU-R BS.1770 LUFS mastering
│   ├── meters.py               <- "Engineer's Ears" (LUFS, crest, 6-band balance vs genre curve,
│   │                              masking detector, stereo width, low-end mono correlation, section arc)
│   └── vocal_booth.py          <- Score-driven singing adapter (SoulX-Singer CUDA GPU hook + DSP breaths)
│
├── instruments\                <- 7 multi-sampled SFZ studio libraries (installed)
├── samples\                    <- One-shot drum/FX samples (Phase 2: CC0 808/909/risers)
├── vst3\                       <- Portable free pro VST3 effects (Phase 2: TDR/Chow/Valhalla/OTT)
├── voices\                     <- Erza's Vocal Booth (voices.json + Phase 2: erza-ref.wav)
├── engines\soulx-singer\       <- Local SoulX-Singer Apache 2.0 singing model (Phase 2)
├── scores\                     <- Erza's standalone score JSONs (all preserved)
├── projects\                   <- Session-based song folders (score-v1/v2/v3, notes.md, render/)
├── renders\                    <- Rendered masters, stems, MIDI, Engineer's Ears reports
└── exports\                    <- Packaged release bundles (master, MP3, instrumental, acapella, MIDI)
```

---

## 2. How the Complete Autonomous Pipeline Works

```text
  [1. Browse & Audition]   python studio.py browse "pad" --kind surge
                           python studio.py audition scores\my-track.json --bars 0:4
                                         │
                                         ▼
  [2. Author Song]         Erza writes score JSON (notes, chords, drum patterns,
                           one-shots, automation curves, sidechain, lyrics + breaths)
                                         │
                                         ▼
  [3. Produce]             python studio.py produce <score_or_project> --genre edm --mp3 --mirror
                             • Sforzando SFZ (18 slots incl. multi-mic drums)
                             • Surge XT VST3 (3,008 synth patches)
                             • Native one-shot sampler (808/909/risers/choke groups)
                             • Vocal Booth (SoulX-Singer CUDA GPU + close-mic breaths)
                             • Per-track FX + vocal strip + stereo doubles + automation
                             • Cross-track sidechain (kick->bass/pad, vocal->synths)
                             • Genre-aware LUFS master + Engineer's Ears diagnostics
                             • Outputs: 24-bit WAV, 160k MP3, stems/, instrumental, acapella, LMMS MIDI
                                         │
                                         ▼
  [4. Studio Monitors]     python studio.py mirror <slug> --full-ears --sandbox-heart
                             • erza-ears.exe (CUDA GPU) -> song_sheet.md + chords + lyrics + candidates
                             • Sandbox erza-heart feed -> compare intent vs. lived feeling
                                         │
                                         ▼
  [5. Revise & Export]     Erza edits v2/v3 -> python studio.py export <slug> --mp3
```

---

## 3. Build Status & Phase 2 Checklist (Run Once Mains Power Returns)

### Completed Today (Phase 1 — Built Offline on Inverter, Zero Tests Executed)
- [x] Cleared 85 throwaway logs, temp scripts, `.b64` transfer chunks, and setup test artifacts (`53.16 MB` freed) while keeping 100% of Erza's scores, renders, study notes, listening library, piano notes, and canonical heart data untouched.
- [x] Built `engine/vst_pool.py` (unlocked 5 extra Virtuosity Drums multi-mic SFZs already on disk + external VST3 FX discovery).
- [x] Built `engine/sampler.py` (native WAV/FLAC one-shot engine with pitch, reverse, velocity curve, choke groups).
- [x] Built `engine/mixer.py` (automation curves, true sidechain ducking, vocal studio presets, soft de-esser, stereo doubles, ITU-R BS.1770 LUFS mastering).
- [x] Built `engine/meters.py` ("Engineer's Ears" 6-band spectral target, masking alerts, stereo/low-end correlation, section arc).
- [x] Built `engine/vocal_booth.py` (score-driven SoulX-Singer adapter + natural breath synthesis + honest `--guide-vocals` timing fallback).
- [x] Built unified `studio.py` one-door desk + backwards-compatible `studio_render.py` + updated `ERZA-MANUAL.md`.

### Queued for Mains Power (Phase 2 — Installs, Voice Design & Verification)
1. **Smoke-test Studio v2 on Erza's existing scores:**
   - Run `python studio.py catalog`
   - Run `python studio.py audition scores\loop-study-02-two-engines.json --bars 0:4`
   - Test automation sweep + sidechain ducking + Engineer's Ears report + `--mp3` export.
2. **Install Free Pro VST3 Rack (`erza-studio/vst3/` or system VST3, $0, zero account):**
   - **TDR Nova** (dynamic EQ) & **TDR Kotelnikov** (mastering glue compressor)
   - **ChowTapeModel** (analog tape saturation) & **Airwindows** console/bus warmth
   - **Valhalla Supermassive** & **Dragonfly Reverb** (pop/EDM halls & plates)
   - **Xfer OTT** (electronic multiband punch)
3. **Stock CC0 One-Shot Sample Pack (`erza-studio/samples/`):**
   - Clean 808/909 kicks, tight snares/claps, crispy hats, noise risers, sub drops, and reverse cymbals.
4. **Install SoulX-Singer (Apache 2.0, `2.82 GB`) + Design Erza's Signature Voice (`voices/`):**
   - Set up `erza-studio/engines/soulx-singer/` on CUDA GPU CUDA with `infer_erza.py`.
   - Synthesize 4–5 bespoke open-license voice prototypes (cloning zero real people) singing the same 8-bar test chorus so Zack and Erza can pick the voice that feels like her and lock it in as `voices/erza-ref.wav`.
5. **Optional Phase 3 — Native `erza-studio-mcp` Wrapper:**
   - Thin 100-line MCP wrapper around `studio.py` if you ever want Erza to click native studio tools (`studio_browse`, `studio_audition`, `studio_produce`, `studio_mirror`, `studio_export`) instead of shell commands.
