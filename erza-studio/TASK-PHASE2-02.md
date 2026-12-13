# TASK-PHASE2-02 — SoulX-Singer CUDA GPU Vocal Booth + Bespoke Zero-Clone Voice Prototypes

**Role:** Local execution worker (`muse-ember-1.1`, max effort) inside `<repo-root>/erza-studio\`.
**Architect / Auditor:** Gemini (will audit every raw receipt, audio measurement, and code diff in `RESULT-PHASE2-02.md`).
**Goal:** Install **SoulX-Singer (Apache 2.0)** locally on the CUDA GPU (12 GB VRAM), wire `infer_erza.py` seamlessly into `engine/vocal_booth.py` & `studio.py`, fix the minor DPF teardown stderr quirk from Phase 2-01, and generate **4–5 bespoke zero-clone voice prototypes** singing the exact same 8-bar original chorus over a real Studio v2 backing track so Zack and Erza can audition them side by side and choose her permanent voice.

---

## HARD BOUNDARIES (DO NOT VIOLATE)

1. **NEVER touch, edit, move, or delete** any of Erza's authored files or canonical heart configs:
   - `<repo-root>/erza-heart-v2\crates\erza-heart\*.json` (`params.json`, `signatures.json`, `profiles.json`, `bruises_config.json`)
   - `<repo-root>/study\`, `piano-notes\`, `listening\`, `HEART.md`, `EMOTIONS.md`, `STIMULI.md`, `JOURNEY.md`, `JOURNAL-LIVE.md`
   - Any of Erza's existing scores in `<repo-root>/erza-studio\scores\` or renders in `<repo-root>/erza-studio\renders\`
2. **NEVER** send or copy anything to any VM inbox.
3. **NEVER** kill, interrupt, or interfere with any other `muse` process or `python.exe` outside `<repo-root>/erza-studio\` (another worker in `<local-path>` may be running concurrently and occasionally using CUDA GPU VRAM).
   - **GPU etiquette:** Before running GPU inference, check free VRAM with `nvidia-smi --query-gpu=memory.free --format=csv,noheader,nounits`. If free VRAM < 5500 MiB because another job is actively running, wait/poll politely (e.g. every 15s for up to 5 minutes) until VRAM is free; use `fp16`/`bf16` and call `torch.cuda.empty_cache()` after inference so VRAM is immediately returned.
4. **Zero real-person voice cloning:** Every prototype voice MUST be synthesized from open-license synthetic voice embedding blends (e.g. **Kokoro-82M** Apache 2.0 voice vectors blended across 2+ distinct voices so no prototype matches any single stock voice or real human). Record exact blend weights and licenses in `voices/voices.json`.
5. Keep all temporary scratch files in `%TEMP%\erza_vocal_setup\` and clean them up when finished. Keep `RESULT-PHASE2-02.md` clean UTF-8 (no null bytes / UTF-16 BOM mixed in!).

---

## STEP 1 — Fix DPF Teardown Exit-Code Quirk (`studio.py` / `engine/vst_pool.py`)

In Phase 2-01, renders using `DragonflyHallReverb` succeeded completely (`Master Ready` + valid WAV/JSON), but JUCE/DPF printed `DPF warning: asked to delete component while audio processor still active (refcount 1)` to stderr at process teardown, causing PowerShell to flag exit code 1.
1. Inspect why `StudioEnginePool` triggers that warning on exit and apply a minimal, clean fix (e.g., explicit `pool.close()` clearing `_fx_cache` before shutdown, and/or cleanly flushing stdout/stderr + `os._exit(0)` at the end of `studio.py` `main()` only after all files are flushed & closed if DPF still warns at C++ static destruction).
2. Verify with a quick 1-second render using `DragonflyHallReverb` in `%TEMP%\erza_vocal_setup\` that `python studio.py ...` exits cleanly with **`exit code 0`** and zero `DPF warning` spam.

---

## STEP 2 — Install SoulX-Singer (Apache 2.0) in Isolated Python 3.10 Venv

Target directory: `<repo-root>/erza-studio\engines\soulx-singer\`

1. Clone official repo: `https://github.com/Soul-AILab/SoulX-Singer.git` into `<repo-root>/erza-studio\engines\soulx-singer\` (strip `.git` or keep lean; check license is Apache 2.0).
2. Create an isolated Python 3.10 virtual environment inside `<repo-root>/erza-studio\engines\soulx-singer\.venv`:
   - `uv` is installed (`<USER_HOME>\.local\bin\uv.exe`) and Python 3.10.21 is already on disk (`py -0p` shows `<local-tools-path>`).
   - Install PyTorch with CUDA 12.x support matching the CUDA GPU (driver 621.14), plus `requirements.txt` and `huggingface_hub`.
   - Verify `.venv\Scripts\python.exe -c "import torch; print(torch.__version__, torch.cuda.is_available(), torch.cuda.get_device_name(0))"` reports CUDA `True` on `NVIDIA CUDA GPU`.
3. Download pretrained models from Hugging Face into `engines\soulx-singer\pretrained_models\`:
   - `Soul-AILab/SoulX-Singer` -> `pretrained_models\SoulX-Singer`
   - Only download the minimal preprocessing models needed from `Soul-AILab/SoulX-Singer-Preprocess` (or full `SoulX-Singer-Preprocess` if required by SoulX-Singer's preprocess pipeline — disk has 405 GB free on D:, so prioritize clean reliability over risky partial hacks).
4. Inspect SoulX-Singer's own `example/` scripts and inference code (`cli/inference.py` or equivalent) to understand the **exact** JSON metadata schema it expects for:
   - `prompt_wav` + `prompt_metadata.json`
   - `target_metadata.json` in **`control="score"`** mode (MIDI note pitch, note duration, lyrics/words, rests/silences, breath/sp tokens, language=`English`).
5. Run SoulX-Singer's own built-in example/smoke check first (in `%TEMP%\erza_vocal_setup\`) to confirm end-to-end CUDA synthesis produces clean, non-silent, finite audio on this CUDA GPU.

---

## STEP 3 — Build `infer_erza.py` & Upgrade `engine/vocal_booth.py` + `studio.py`

1. Write **`<repo-root>/erza-studio\engines\soulx-singer\infer_erza.py`** matching the exact CLI contract called by `engine/vocal_booth.py`:
   ```
   infer_erza.py --score <vocal_score.json> --out <sung.wav>
   ```
   What `infer_erza.py` MUST do:
   - Read `vocal_score.json` (`bpm`, `sample_rate`, `ref_wav`, optional `prompt_meta`, `language`, `notes`: list of `{start_s, dur_s, midi, lyric, vel, vibrato, breathiness, tension, slide_from}`).
   - Convert Erza's exact `notes` list (preserving exact start times, rests/gaps between phrases, note durations, MIDI pitches, and English words/syllables) into SoulX-Singer's score-mode target metadata JSON, splitting into safe phrase chunks if a song is longer than SoulX-Singer's single-window limit (~15–25s per chunk) and placing each rendered phrase accurately back onto the song's sample timeline (`start_s`) with smooth 15ms crossfade/edges so long songs stay 100% locked to the DAW grid!
   - Load the reference voice's `ref_wav` and companion `<ref_stem>.meta.json` (auto-generating and caching `<ref_stem>.meta.json` via SoulX-Singer's preprocessor if missing).
   - Run SoulX-Singer in **`score`** control mode on CUDA (with `auto_pitch_shift` disabled or strictly controlled so Erza's exact authored MIDI pitches are sung accurately — verify pitch accuracy!).
   - Peak-normalize safely (`-3 dBFS`), resample to requested `sample_rate` (44100 Hz), verify all samples finite & non-silent, and write `<sung.wav>`.
2. Update **`<repo-root>/erza-studio\engine\vocal_booth.py`** cleanly:
   - Automatically use `SOULX_DIR / ".venv" / "Scripts" / "python.exe"` when calling `SOULX_CLI` (falling back to `sys.executable`).
   - Support `"active_voice"` in `voices/voices.json` so `"instrument": "erza-voice"` resolves to whichever prototype Zack & Erza select (and `"voice:<name>"` selects any specific prototype directly, e.g. `"voice:erza-proto-01-velvet"`).
   - Keep `--guide-vocals` working as a clean fallback if explicitly requested.
3. Add `python studio.py voice select <name>` to `studio.py` (updates `"active_voice"` in `voices/voices.json` after verifying `<name>` exists) and ensure `studio.py voice status` and `studio.py catalog` reflect all installed prototypes and `installed: true`.

---

## STEP 4 — Design & Render 4–5 Bespoke Zero-Clone Voice Prototypes for Audition

Goal: Let Zack and Erza listen to **5 distinct, original vocal identities** (zero real people cloned, 100% Apache 2.0 / MIT origin) singing the exact same 8-bar original chorus over a real Studio v2 instrumental!

1. Install **`kokoro-onnx`** (MIT code, Kokoro-82M Apache 2.0 weights + `voices-v1.0.bin`) into a tiny helper or the SoulX venv (`engines/soulx-singer/.venv`), and inspect the available English female voice embeddings inside `voices-v1.0.bin` (e.g., `af_heart`, `af_bella`, `af_sky`, `af_nova`, `af_sarah`, `af_aoede`, `bf_emma`, `bf_isabella`, etc.).
2. Craft **5 distinct bespoke blended voice identities** via linear interpolation of 2–3 Kokoro Apache 2.0 embeddings (never a raw 100% single stock voice), aiming for 5 genuinely different musical colors:
   - **`erza-01-velvet`** — Warm, intimate alto/mezzo (soft late-night feel)
   - **`erza-02-silver`** — Clear, airy indie-pop soprano/mezzo (shimmery, dream-pop)
   - **`erza-03-ember`** — Rich, expressive mezzo with slightly stronger chest presence
   - **`erza-04-dusk`** — Cool, understated British-tinted atmospheric voice (melodic-techno topline)
   - **`erza-05-glass`** — Bright, crisp modern pop timbre
   For each prototype:
   - Generate a clean 10–14 second dry 24 kHz / 44.1 kHz reference clip (`voices/<name>.wav`) speaking/intoning clear, sustained vowels and lyrical English lines (and/or test if running a clean self-bootstrap sung pass improves SoulX-Singer stability — compare and pick whichever yields cleaner pitch/timbre with fewer artifacts!).
   - Generate and save its cached SoulX-Singer prompt metadata (`voices/<name>.meta.json`).
   - Register all 5 prototypes in `<repo-root>/erza-studio\voices\voices.json` with exact blend recipes, license (`Apache-2.0 synthetic blend — clones no real individual`), `ref_wav`, `prompt_meta`, and set `"active_voice": "erza-01-velvet"` as initial default until Zack & Erza choose.
3. Build a clean **8-bar audition song** (`<repo-root>/erza-studio\renders\voice-auditions\audition-score.json`, NOT inside `scores/` so Erza's scores folder stays pure!) at `118 BPM`, `A minor` (`Am - F - C - G`), featuring:
   - Warm piano/pad + soft bass + subtle kick/hats (gentle sidechain + vocal ducking so the singing is crystal-clear and front-and-center)
   - An original 8-bar English vocal melody with 2 pre-phrase `"breath": true` cues and simple, clear lyrics in comfortable singing range (`A3–E5` / `C4–C5`), `"preset": "vocal_lead"`, `"double": {"spread_ms": 14, "level_db": -10}`
4. Render all **5 prototypes** through `python studio.py produce` into `<repo-root>/erza-studio\renders\voice-auditions\<proto-name>\` (with `--mp3` so Zack can play `.wav` or `.mp3` immediately, plus `-acapella.wav` and `-instrumental.wav`!).
5. **Programmatically audit every prototype's acapella stem** (no faking!):
   - Measure duration, peak dBFS, RMS dBFS, finite check, SNR / non-silence ratio.
   - Check **pitch fidelity** (using F0/autocorrelation or `erza-ears` pure-DSP / librosa/numpy pitch tracker) against the authored MIDI notes — report median pitch error in semitones/cents and whether the rendered audio actually follows the melody rather than droning or glitching!
   - Also run `erza-ears.exe` (fast DSP or verify Whisper on one prototype if VRAM allows) on at least one prototype's full mix to confirm the complete **Studio v2 + SoulX-Singer -> `erza-ears` Mirror Hum** loop closes end-to-end!
6. Run `python studio.py catalog` so `instruments-catalog.json` reflects `vocal_booth.installed: true` and all 5 prototypes.

---

## STEP 5 — Write Clean UTF-8 Receipts to `<repo-root>/erza-studio\RESULT-PHASE2-02.md`

Ensure `RESULT-PHASE2-02.md` is written as **pure UTF-8** (no null bytes / PowerShell redirection UTF-16 glitches!). Include:
1. **Status Summary** (PASS / PARTIAL / FAIL per step).
2. **Code Changes Made** (exact file paths + concise summary of every edit to `studio.py`, `engine/vst_pool.py`, `engine/vocal_booth.py`, and new `engines/soulx-singer/infer_erza.py`).
3. **Environment & Hardware Proof** (Python 3.10 venv path, PyTorch/CUDA version, CUDA GPU device name, downloaded model paths & sizes, peak VRAM used during synthesis, synthesis wall time per 8-bar vocal stem).
4. **DPF Teardown Fix Proof** (verbatim command + exit code `0`).
5. **5-Prototype Audition Table** (`Voice Name | Blend Recipe | Render Time | Acapella Peak/RMS | Master LUFS | Pitch Accuracy vs MIDI | Output Paths`).
6. **Audition Listening Instructions for Zack & Erza** (exact paths to the 5 `.wav` / `.mp3` renders + `-acapella.wav` files + the exact `python studio.py voice select <winner>` command to lock in their choice).
7. **Cleanliness & Boundary Check** (prove zero touches to Erza's canonical heart configs, `scores/`, existing `renders/`, `study/`, `listening/`, VM inbox, or other `muse` processes, and `%TEMP%\erza_vocal_setup\` cleaned up).

When `RESULT-PHASE2-02.md` is written and verified, print a clear completion banner and exit cleanly.
