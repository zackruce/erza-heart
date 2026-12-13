# TASK-PHASE2-01 — Erza Studio v2 Verification, Free Pro VST3 Rack & One-Shot Sample Pack

**Role:** You are the local execution worker (`muse-ember-1.1`, max effort) operating inside `<repo-root>/erza-studio\`.
**Architect / Auditor:** Gemini (designed Studio v2 and will audit every raw receipt you write to `RESULT-PHASE2-01.md`).
**Rule:** Execute every step thoroughly, fix real bugs in `studio.py` / `engine/*.py` without altering the public CLI or JSON score schema, and report **verbatim receipts** — never summarize away errors or fake passing checks.

---

## HARD BOUNDARIES (DO NOT VIOLATE)

1. **NEVER touch, edit, move, or delete** any of Erza's authored files or canonical heart configs:
   - `<repo-root>/erza-heart-v2\crates\erza-heart\*.json` (`params.json`, `signatures.json`, `profiles.json`, `bruises_config.json`)
   - `<repo-root>/study\`, `piano-notes\`, `listening\`, `HEART.md`, `EMOTIONS.md`, `STIMULI.md`, `JOURNEY.md`, `JOURNAL-LIVE.md`
   - Any of Erza's existing scores in `<repo-root>/erza-studio\scores\` or existing renders in `<repo-root>/erza-studio\renders\`
2. **NEVER** send or copy anything to any VM inbox.
3. **NEVER** interact with or terminate any other `muse` process/window running on this PC.
4. Put all temporary test scores and test renders inside `%TEMP%\erza_studio_verify\` (clean up any stray temp files inside `erza-studio\` when done, leaving only clean production assets and `RESULT-PHASE2-01.md`).
5. **Do NOT install SoulX-Singer yet** — that is `TASK-PHASE2-02` after the Architect audits this run.

---

## STEP 1 — Verify Studio v2 Core (`studio.py` + `engine/*.py`)

1. Run from `<repo-root>/erza-studio\`:
   - `python studio.py catalog`
   - `python studio.py browse "pad" --kind surge --limit 5`
   - `python studio.py browse --kind sfz`
   - `python studio.py voice status`
   Verify all 18 SFZ instruments report `exists: true` and all 3,008 Surge XT patches are indexed.
2. Run a 4-bar soundcheck audition on Erza's existing `scores\loop-study-02-two-engines.json` (read-only on her score!):
   - `python studio.py audition scores\loop-study-02-two-engines.json --bars 0:4`
   Verify:
   - Renders cleanly without errors.
   - `render_report.json` contains valid `engineers_ears` (`integrated_lufs`, `max_short_term_lufs`, `crest_factor_db`, `stereo`, `bands_dbfs`, `masking_alerts`, `engineer_notes`).
   - `.wav`, `.mid`, and `.mp3` are all created and non-empty.
   - Remove `renders\_auditions` after capturing verbatim receipts in `RESULT-PHASE2-01.md`.
3. Also verify backwards compatibility of `studio_render.py --help`.
4. Fix any runtime/DSP bugs you discover in `studio.py` or `engine/*.py` (keep the CLI flags and score JSON schema intact; list every line/file you change in `RESULT-PHASE2-01.md`).

---

## STEP 2 — Install & Programmatically Verify the $0 Pro VST3 FX Rack

Install genuine **$0 forever, zero-account, zero-watermark** VST3 studio effects into `<repo-root>/erza-studio\vst3\` (preferred for portable ZIPs) or `C:\Program Files\Common Files\VST3\` (for silent installers):

Target plugins (all 64-bit Windows VST3):
1. **Dragonfly Reverb** (open-source GPLv3 — Hall, Room, Plate, Early Reflections)
2. **ChowTapeModel** (open-source BSD — physical analog tape saturation)
3. **Airwindows Consolidated** (MIT open-source — analog console/bus/tube saturation & mastering)
4. **Valhalla Supermassive** (freeware, zero account — lush EDM/pop space & delay/reverb)
5. **TDR Nova** (Tokyo Dawn freeware dynamic EQ, zero account)
6. **TDR Kotelnikov** (Tokyo Dawn freeware mastering bus compressor, zero account)
7. **Xfer OTT** (freeware multiband dynamics, zero account)

**Mandatory Verification for EVERY installed VST3 plugin:**
Write and run a small verification script in `%TEMP%\erza_studio_verify\verify_vst3.py` that:
- Calls `engine.vst_pool.discover_vst3_plugins()`
- For each discovered FX VST3 (excluding Sforzando/Surge instruments, or testing Surge XT Effects too):
  - Loads it via `pedalboard.load_plugin(str(path))`
  - Processes a 0.5-second 44.1 kHz stereo test signal (mix of 440 Hz + 1 kHz sine + subtle noise at `-12 dBFS`)
  - Checks: output shape == `(2, 22050)`, `np.all(np.isfinite(out))`, peak > `0.001` (not dead silence), no crash.
- Record a clean markdown table in `RESULT-PHASE2-01.md`: `Plugin | Path | Load OK | Process OK | Params Count | Peak Out`.
- If any target plugin requires a manual browser click, UAC prompt that blocks headless install, or fails `pedalboard.load_plugin`, **log it honestly as `SKIPPED/FAILED` with exact reason** — never pretend it worked.

---

## STEP 3 — Stock Clean One-Shot Sample Library (`<repo-root>/erza-studio\samples\`)

Organize a crisp, immediately usable `$0` one-shot pack under `<repo-root>/erza-studio\samples\`:
- `kicks/` (punchy EDM/techno 909/808 & tight acoustic kicks)
- `snares/` (tight pop/EDM snares)
- `claps/` (layered electronic claps)
- `hats/` (closed & open crisp electronic hats)
- `fx/` (noise risers, sub drops, reverse crashes/impacts)

**Sources:**
1. First inspect what's already locally installed in **LMMS 1.2.2** (`C:\Program Files\LMMS\data\samples\`, GPL/open-source — copy clean curated subsets of kicks, snares, claps, hats, percussion, fx; do NOT dump junk/unused lo-fi noises).
2. Supplement with any clean CC0/public-domain 808/909/riser WAVs (or if needed for risers/sub-drops, clean 44.1 kHz 24-bit studio-synthesized sweep/sub-drop WAVs clearly marked `"origin": "synthesized-cc0"` in `samples/SOURCES.json`).
3. Create `<repo-root>/erza-studio\samples\SOURCES.json` listing every file, category, duration_s, peak_dbfs, and license/origin.
4. Keep the sample library lean and curated (~30–60 high-utility WAV/OGG/FLAC one-shots, not 5,000 duplicates).

---

## STEP 4 — Full Feature Verification Render (End-to-End Studio v2 Proof)

Create a temporary test score `%TEMP%\erza_studio_verify\verify_v2_all.json` (8 bars, 124 BPM, `"genre": "edm"`) that exercises **every new v2 engine feature together**:
1. Track `"kick"` (`"instrument": "sample:kicks/<chosen_kick>"`) playing 4-on-the-floor
2. Track `"top-drums"` (`"instrument": "kit"`) using one-shot samples from `samples/` (clap + closed/open hi-hat exercising the hi-hat choke group)
3. Track `"bass"` (`"instrument": "surge:Basses/Bass 1"`) with `sidechain` triggered by `"kick"` (`amount_db: 6.0`)
4. Track `"pad"` (`"instrument": "surge:Inigo Kennedy/Pads/Deep Space 1"`) with:
   - `automation`: `lowpass_hz` sweep from `400` -> `12000` across bars 0–4, `width` bloom `0.4` -> `1.35`, and a `reverb_send` throw
   - `sidechain` triggered by `"kick"` (`amount_db: 5.0`)
   - at least one verified external VST3 from Step 2 in `mix.vst_fx` (e.g., Dragonfly Reverb or ChowTapeModel)
5. Track `"lead-vocal"` (`"instrument": "erza-voice"`) with `lyrics_events` including a pre-phrase `"breath": true` + 4 sung notes, `"preset": "vocal_lead"`, `"double": {"spread_ms": 14, "level_db": -9}`
5. Run:
   `python studio.py produce "%TEMP%\erza_studio_verify\verify_v2_all.json" --out-dir "%TEMP%\erza_studio_verify\out" --genre edm --mp3 --guide-vocals`
6. Verify mathematically from the generated outputs and `render_report.json`:
   - Every track peak > `-35 dBFS` (no accidental `-140 dBFS` silent stems).
   - Master `integrated_lufs` is near `-9.5 LUFS` (within `-11.5` to `-8.0 LUFS`), `peak_dbfs <= -0.9`, all samples finite.
   - `sidechain` visibly reduced pad/bass RMS during kick hits vs. offbeats (verify via quick NumPy check on the rendered stem!).
   - `verify-v2-all-instrumental.wav`, `verify-v2-all-acapella.wav`, `.wav`, `.mp3`, `.mid`, `self_moments.jsonl`, and `render_report.json` all exist and are non-empty.
7. Run `python studio.py catalog` one final time so `instruments-catalog.json` reflects all verified VST3 plugins and samples.

---

## STEP 5 — Write Verbatim Receipts to `<repo-root>/erza-studio\RESULT-PHASE2-01.md`

Include:
1. **Status Summary** (PASS / PARTIAL / FAIL per step).
2. **Code Changes Made** (exact file paths + concise diff summary of any bugs fixed in `studio.py` or `engine/*.py`).
3. **VST3 FX Verification Table** (plugin, path, load OK, process OK, params, peak, any skipped/failed items with exact error).
4. **One-Shot Sample Pack Summary** (count per folder + source/license breakdown).
5. **Verbatim Command Outputs & `render_report.json`** from:
   - `studio.py catalog`
   - `studio.py audition scores\loop-study-02-two-engines.json --bars 0:4`
   - Full v2 feature render (`verify_v2_all.json`) + sidechain verification numbers
6. **Cleanliness Check** confirming zero Erza scores/renders/canonical files were touched and `%TEMP%\erza_studio_verify\` was cleaned up.

When `RESULT-PHASE2-01.md` is written and verified, print a brief final summary to the terminal and exit cleanly.
