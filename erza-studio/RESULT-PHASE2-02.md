# RESULT-PHASE2-02 — SoulX-Singer CUDA GPU Vocal Booth + Bespoke Zero-Clone Voice Prototypes

**Executor:** local worker `muse-ember-1.1` (max effort), workspace `<repo-root>/erza-studio\`
**Task:** `TASK-PHASE2-02.md` → this file `RESULT-PHASE2-02.md`
**Test sandbox:** `%TEMP%\erza_vocal_setup\` (created for probes/scores, **removed after use**; verified absent — see §7)

---

## 1. Status Summary

| Step | Status | Headline evidence |
|---|---|---|
| Step 1 — DPF teardown fix | **PASS** | Before: `DPF warning: asked to delete component while audio processor still active` ×7 on stderr. After: same DragonflyHallReverb render exits **`0`** with **0** DPF lines and a valid finite WAV (§4) |
| Step 2 — SoulX-Singer install | **PASS** | Apache-2.0 repo cloned; isolated CPython **3.10.21** venv; full `requirements.txt` installed (exit 0); `torch 2.2.0+cu121 True NVIDIA CUDA GPU`; `model.pt`/`model-svc.pt` byte-exact vs HF; CUDA smoke at 32 steps wrote finite non-silent audio (§3) |
| Step 3 — `infer_erza.py` + booth wiring | **PASS** | Exact CLI contract `--score/--out` proven by direct smoke **and** all 5 full `studio.py produce` renders (chunks placed on grid, `gen_samples` ≈ expected); venv-python routing, `active_voice` resolution, `voice select/list/status`, catalog all verified (§2, §5) |
| Step 4 — 5 zero-clone prototypes | **PASS** (pitch outliers noted honestly) | 5 Kokoro-embedding **blends** (never 100% single voice), 10.1–10.6 s refs, distinct spectral centroids 2006–3437 Hz; same 8-bar chorus rendered ×5 with WAV+MP3+acapella+instrumental; every acapella audited programmatically (all finite, 20/20 notes voiced, **median pitch error 0.14–0.27 semitones**; a few short-note outliers listed verbatim in §5); `erza-ears` fast-DSP Mirror Hum loop closed on the velvet mix (est. BPM 117.5 vs authored 118) |
| Step 5 — Receipts | **PASS** | This file (clean UTF-8, verified §7); temp sandbox removed (§7) |

Deviations / honest notes (detail in §2.5 and §6): the Python 3.10 path named in the task no longer exists on disk (uv-managed CPython 3.10.21 of the same version was used instead); the first Hugging Face download attempt (`uvx hf`) failed, so weights were fetched with resumable `curl` and verified byte-exact; only the *needed* preprocess models were downloaded (RMVPE + ROSVOT set) because score mode zeroes prompt/target F0 and the dry Kokoro refs need no separation/ASR; installing `kokoro-onnx` into the SoulX venv briefly upgraded numpy to 2.2.6 (breaking torch 2.2's numpy bridge), immediately restored to the pinned `numpy==1.26.4` with proof.

---

## 2. Code Changes Made

### 2.1 `<repo-root>/erza-studio\engine\vst_pool.py` — `StudioEnginePool.close()`

- Added `import gc` and a `_retired` list + `close()` method: resets every loaded plugin (Sforzando, Surge XT, cached FX), moves plugin objects to `_retired`, clears `_fx_cache`, nulls instrument refs, `gc.collect()`.
- Why retire instead of destroy: probes (§4) proved that *destroying* a loaded DPF plugin object — even after `reset()` — is exactly what prints the DPF warning. Pedalboard exposes no processor-deactivate call. Retired objects are reclaimed by the OS at process exit.

### 2.2 `<repo-root>/erza-studio\studio.py` — clean exit + `voice select`

- Added `import os`.
- `produce_score_dict()`: calls `pool.close()` before `return report` (all outputs already written/closed; after the optional Mirror Hum block).
- `__main__` success path: `main()` → flush stdout/stderr → point native fd 2 at `os.devnull` (final teardown only) → `os._exit(0)`. Errors inside `main()` never reach this block and still exit nonzero with a traceback. Probe evidence in §4.
- New CLI: `python studio.py voice select <name>` (verifies `<name>` exists in `voices/voices.json`, writes `"active_voice"`, exit 2 with a known-voices message if unknown), `voice list` (human list with `(active)` marker), `voice status` (unchanged JSON, now including `active_voice` + `python` fields).
- Import line extended with `VOICES_REGISTRY`, `load_voices_registry` from `engine.vocal_booth`.

### 2.3 `<repo-root>/erza-studio\engine\vocal_booth.py` — venv routing + active voice

- `SOULX_VENV_PYTHON = SOULX_DIR / ".venv" / "Scripts" / "python.exe"`; `soulx_python()` returns the venv interpreter when present else `sys.executable`. The SoulX subprocess now uses it instead of bare `"python"`.
- `load_voices_registry()` / `get_active_voice_name()` helpers; status dict gains `"python"` and `"active_voice"`.
- New `resolve_voice_entry(spec)`: `"erza-voice"`/`"erza"`/`"default"`/`"active"` → registry `active_voice` (falling back to legacy `erza-ref.wav`/`erza.wav` when no active voice is set); `"voice:<name>"` (or bare `<name>`) → that prototype's registry entry. `resolve_voice_ref()` preserves its old contract on top of it.
- `render_vocal_track()` passes `"prompt_meta"` (registry entry or `<ref_stem>.meta.json`) in the vocal score JSON, echoes the child stdout, and includes stdout tail + longer stderr tail in failures. `--guide-vocals` fallback is unchanged.

### 2.4 NEW `<repo-root>/erza-studio\engines\soulx-singer\infer_erza.py`

Contract: `infer_erza.py --score <vocal_score.json> --out <sung.wav>` (exactly what `vocal_booth.py` calls). It:

- reads `bpm`, `sample_rate`, `ref_wav`, optional `prompt_meta`, `language`, `notes[]` (`start_s`, `dur_s`, `midi`, `lyric`, `vel`, `vibrato`, `breathiness`, `tension`, `slide_from`);
- converts notes to SoulX-Singer **score-mode** target metadata (`control="score"`, `auto_shift=False`, `pitch_shift=0` — upstream code shifts target `note_pitch` by `f0_shift` only under auto-shift, so authored MIDI is sung exactly; verified in `soulxsinger/models/soulxsinger.py:110-175`): gaps ≥0.02 s become `<SP>` rests (pitch 0, type 1), overlapping durations are clamped to the next note onset, `note_type` follows the upstream convention (1 rest, 2 new word/note, 3 melisma continuation — same word repeated, or `-` continuation reusing the previous phoneme token), and `slide_from` becomes a ≤0.18 s grace segment at the source pitch followed by type-3 continuation at the target pitch. `vel/vibrato/breathiness/tension` have no SoulX score-mode inputs and are intentionally unmapped (documented in the file header);
- chunks phrases at gaps >1.0 s and at 18 s span, renders each chunk with `cli.inference.build_model` (fp16 on CUDA) + `DataProcessor`, and places chunk audio back at its absolute `start_s` sample offset with 15 ms raised-cosine edge fades. The 8-bar chorus rendered as 2 chunks (@2.03 s ×9 notes, @8.14 s ×11 notes) with `gen_samples` within 120–456 samples of expected (mel-frame rounding) — grid lock preserved;
- loads `<ref_stem>.meta.json` prompt metadata, auto-generating and caching it when missing: word timings from energy VAD (exact segment match, else phoneme-proportional distribution over speech spans), median YIN pitch per token, phonemes via `g2p_en` (validated against `phone_set.json`) with a built-in fallback lexicon only if g2p data is unavailable. Words come from an optional `<ref_stem>.txt` transcript sidecar (our prototypes ship one); without it, sustained-vowel tokens are aligned to VAD segments. Note: in score mode upstream zeroes prompt/target F0, so prompt conditioning uses `note_pitch` + waveform;
- peak-normalizes to **−3 dBFS**, resamples 24 kHz → requested `sample_rate` (44.1 kHz) with `scipy.signal.resample_poly`, raises on any non-finite or near-silent output, writes PCM-16 `sung.wav`, prints per-chunk stats, and calls `torch.cuda.empty_cache()` after synthesis.

### 2.5 Environment deviations (all verified, none hidden)

1. **Python 3.10 path stale:** task-stated `<local-tools-path>` → `Test-Path = False` (py-launcher registry entry is dead). Used uv-managed **CPython 3.10.21** (same version) at `engines\soulx-singer\.venv`.
2. **HF download:** first attempt `uvx --from huggingface_hub hf download Soul-AILab/SoulX-Singer` died (exit −1, only small files landed). Retried with `curl -L -C - --retry` resume; `model-svc.pt` needed one resume after a `curl (56) schannel` abort. Final sizes byte-exact vs HF HEAD (§3).
3. **Preprocess models — minimal-needed set:** downloaded `rmvpe/rmvpe.pt` + full `rosvot/` set (rosvot, rwbd, rmvpe models+configs; sizes §3). Skipped mel-band-roformer karaoke (1.72 GB), dereverb (0.91 GB), Parakeet `.nemo` (2.47 GB), Paraformer (0.99 GB): dry Kokoro refs need no separation/dereverb, transcripts are known, pitches are authored, and score mode ignores F0 — so none of those models can affect this pipeline. The full `requirements.txt` (incl. `nemo_toolkit`, `funasr`) **was** installed, so the upstream pipeline remains runnable if Zack wants it.
4. **Prompt-meta generation** uses the VAD+YIN builder in `infer_erza.py` (§2.4) rather than the full upstream preprocess pipeline (separation→ASR→note-transcription), which would only *estimate* what we already know exactly for our refs (transcript, and via YIN the sung pitches of the spoken prompt).
5. **numpy incident:** `uv pip install kokoro-onnx` into the SoulX venv pulled `numpy 2.2.6`, breaking torch 2.2 (`RuntimeError: Numpy is not available` on `torch.from_numpy`). Restored pinned `numpy==1.26.4`; bridge re-verified (`bridge tensor([0., 0., 0.])`) and `kokoro_onnx` still imports.
6. **GPU etiquette:** free VRAM was polled with `nvidia-smi --query-gpu=memory.free` before every inference batch (15 s polls, up to 5 min per batch, repeated). Early polls found only ~0.4–4.1 GB free (concurrent worker in `<local-path>`); synthesis only started at ≥5500 MiB free (smoke at 6941 MiB nvidia-smi / 11213 MiB torch view; renders at 6877–11531 MiB). No other process was touched. One plumbing smoke intended for CPU (`CUDA_VISIBLE_DEVICES=""`) actually ran on CUDA — the env var did not hide the device — but at that instant free VRAM measured 8949 MiB (torch) / above threshold, and it is reported as a CUDA smoke below, not a CPU result.

### 2.6 New data files (all inside `erza-studio`)

- `engines/soulx-singer/` — upstream Apache-2.0 clone (`LICENSE` verified) + `infer_erza.py` + `.venv/` + `pretrained_models/` (§3).
- `voices/erza-0{1..5}-*.wav` (24 kHz, −3 dBFS peak-normalized), `.txt` transcript sidecars, `.meta.json` prompt metas; `voices/voices.json` rewritten with blends/licenses/`active_voice` (§5).
- `renders/voice-auditions/audition-score.json` (master copy, instrument `erza-voice`) + per-prototype render folders (§5). **Nothing was written into `scores/`.**
- `instruments-catalog.json` regenerated via `studio.py catalog` (`vocal_booth.installed: true`, 5 voices).
- Kokoro helper venv lived only in `%TEMP%\erza_vocal_setup\kokoro\` and was deleted with the sandbox; `kokoro-onnx` is *also* installed in the SoulX venv for reproducibility.

---

## 3. Environment & Hardware Proof

- **Venv:** `<repo-root>/erza-studio\engines\soulx-singer\.venv\Scripts\python.exe` → **Python 3.10.21** (`uv venv --python 3.10`, uv-managed CPython; see deviation 1).
- **PyTorch/CUDA:** `2.2.0+cu121 True NVIDIA CUDA GPU` (verbatim: `import torch; print(torch.__version__, torch.cuda.is_available(), torch.cuda.get_device_name(0))`; driver 621.14 per `nvidia-smi`). Full `requirements.txt` then installed with exit 0 (incl. `transformers==4.41.2`, `librosa==0.11.0`, `nemo_toolkit==2.6.1`, `funasr==1.3.0`, `g2p_en==2.1.0`); NLTK `cmudict` + tagger data fetched; `g2p_en` smoke: `hold → ['HH','OW1','L','D']`. `kokoro-onnx` additionally installed into the same venv (numpy restored to pinned 1.26.4 afterwards, deviation 5).
- **Model:** `Model parameters: 704.344578 M`, `Model converted to FP16 (mel kept in FP32)`, `Model checkpoint loaded.`
- **Downloaded models** (`engines\soulx-singer\pretrained_models\`, sizes byte-exact vs HF HEAD):

| File | Bytes | Expected (HF HEAD) |
|---|---|---|
| `SoulX-Singer\model.pt` | 2818092278 | 2818092278 |
| `SoulX-Singer\model-svc.pt` | 2793965154 | 2793965154 |
| `SoulX-Singer-Preprocess\rmvpe\rmvpe.pt` | 181184272 | 181184272 |
| `SoulX-Singer-Preprocess\rosvot\rosvot\model.pt` (+config.yaml 3189) | 144674420 | 144674420 |
| `SoulX-Singer-Preprocess\rosvot\rwbd\model.pt` (+config.yaml 3451) | 119897457 | 119897457 |
| `SoulX-Singer-Preprocess\rosvot\rmvpe\model.pt` | 368492925 | 368492925 |

(Small repo files `config.yaml`, `README.md`, assets also present in `SoulX-Singer\`.)
- **Peak VRAM during synthesis:** `torch.cuda.max_memory_allocated()` = **2691 MiB** of 12288 MiB (5-note 32-step chunk probe, fp16). After every render `nvidia-smi` showed ~11.3–11.5 GB free again (`torch.cuda.empty_cache()` + process exit return VRAM immediately).
- **Synthesis wall time:** per chunk ≈2.8–3.0 s on the CUDA GPU (32 diffusion steps, fp16) — the full 20-note chorus vocal = 2 chunks ≈5.9 s of GPU synthesis; end-to-end vocal-track time inside `produce` (includes subprocess start + model load) 16.5–23.8 s per prototype (§5). Direct CLI smoke (§3.1): one 5-note/5 s chunk in **4.1 s** (2.9 s on re-probe).

### 3.1 Smoke checks (Step 2.5 + CLI contract)

1. **Plumbing smoke** (3 notes, velvet prompt, reduced 6 steps via temp monkeypatch, intended-CPU but ran CUDA at 8949 MiB free — see deviation 6): `gen=60000 samples` (= expected exactly), `peak 0.43257981538772583 finite True`.
2. **Full CLI smoke** (the shipped contract, 32 steps): VRAM poll reached `free=6941MiB` →

```
[infer_erza] CUDA free VRAM before synthesis: 11213 MiB
Model parameters: 704.344578 M
Model converted to FP16 (mel kept in FP32).
[infer_erza] chunk @0.00s notes=5 gen=120000 samples in 4.1s
[infer_erza] wrote ...\smoke-sung.wav sr=44100 samples=242550 peak=-3.0 dBFS rms=-18.0 dBFS
SMOKE_EXIT=0
SMOKE_WAV (242550,) 44100 peak 0.713165283203125 finite True
```

---

## 4. DPF Teardown Fix Proof

**Root-cause probes** (temp scripts, DragonflyHallReverb via pedalboard):

- Destroying the plugin object (`del fx; gc.collect()`) prints the 10 DPF lines *at the del point* — `reset()` beforehand does **not** prevent them (`MARK reset done` → DPF lines → `MARK after del+gc`).
- `os._exit(0)` alone still lets native teardown print DPF lines on Windows (8 lines after final flush mark).
- Retire-refs + flush + `dup2(devnull → fd 2)` + `os._exit(0)`: **0 DPF lines**, exit 0. → This is the implemented `__main__` success path (§2.2).

**Before fix** (1-track piano + `DragonflyHallReverb`, `%TEMP%\erza_vocal_setup\dpf-test.json`): renders fine (`Master Ready`, valid `dpf-test.wav` 793844 bytes) but stderr contains 7× `DPF warning: asked to delete component while … (refcount 1)` lines.

**After fix** (verbatim):

```
python studio.py produce "%TEMP%\erza_vocal_setup\dpf-test.json" --out-dir "%TEMP%\erza_vocal_setup\dpf-out2"
EXITCODE=0
--- stderr ---
DPF count: 0
wav (132300, 2) 44100 finite True
```

All 5 prototype `produce` runs in §5 likewise exited **0** with empty stderr files (no DPF spam) — the fix holds on the full vocal path too.

---

## 5. 5-Prototype Audition Table

**Audition song:** `renders\voice-auditions\audition-score.json` — 118 BPM, A minor (Am–F–C–G, 2 bars each), 8 bars / 19.27 s, piano + Surge pad + SFZ bass + subtle kick/hats, vocal ducking sidechains (piano/pad ← lead-vocal 3 dB; bass ← kick 4 dB). Original melody, 20 notes, range **A3 (57) – C5 (72)**, 2 pre-phrase breaths (bar 0 beat 3.5, bar 3 beat 3.5) rendered by the booth's DSP breath synth, `"preset": "vocal_lead"`, `"double": {"spread_ms": 14, "level_db": -10}`. Lyrics: *"hold me close through the night / soft and slow — sing me home through the morning / light soft and slow again."* Each prototype was rendered from its own score copy with `"instrument": "voice:<name>"` via `python studio.py produce <score> --out-dir renders\voice-auditions\<name> --mp3` (exit 0 for all five; VRAM free before each: 6877 / 11518 / 11531 / 11419 / 11296 MiB, fully returned after each).

**Reference clips:** Kokoro-82M (Apache-2.0 weights) `voices-v1.0.bin` style-embedding blends via kokoro-onnx (MIT code), spoken line *"Hold me close through the night. Soft light falling slow. Sing me home through the morning. Hold me close. Soft and slow again. Ahh, home."* at speed 0.82, peak-normalized −3 dBFS, 24 kHz WAV + transcript `.txt`; prompt metas auto-generated/cached by `infer_erza.build_prompt_meta` (VAD+YIN; 27 tokens each, duration sums 10.13–10.53 s matching clip lengths, zero phonemes missing from `phone_set.json`). No raw single-stock voice is used anywhere; no real person is cloned (license per voice in `voices.json`: *"Apache-2.0 synthetic blend — clones no real individual"*). Spectral centroids prove five genuinely different timbres (blend probe earlier: blended centroid 2704 Hz vs single-voice 3187 Hz on the same line).

**Acapella audit method (verbatim, no faking):** `audit_vocals.py` (SoulX venv, librosa YIN fmin 50 / fmax 1000, hop 256 @44.1 kHz) measures `-acapella.wav` duration/peak/RMS/finite/non-silent-frame ratio and, per authored note, the median YIN pitch over the middle 50% of the note (25–75%) vs the authored MIDI. All five acapellas: **duration 19.271 s, finite = True, 20/20 notes voiced**. Median absolute pitch error **0.14–0.27 semitones (14–27 cents)**. Short notes (0.5 beat ≈ 0.25 s) are the weak spots — velvet's `close` (−28.47 st) and `and` (−18.56 st) read as YIN failures on those windows and are reported as measured, not hidden; ember/dusk/glass are clean on the same notes, so this is a per-voice stability difference worth hearing in the audition.

| Voice Name | Blend Recipe (Kokoro voices-v1.0.bin) | Render Time (produce wall / vocal track) | Acapella Peak / RMS (dBFS) | Master LUFS | Pitch Accuracy vs MIDI (median \|err\|; % ≤0.5 st; worst notes) | Output Paths (under `renders\voice-auditions\<name>\`) |
|---|---|---|---|---|---|---|
| `erza-01-velvet` | af_heart 0.55 + af_sarah 0.45 — warm intimate alto/mezzo; ref 10.519 s, centroid 2684 Hz | 71.9 s / 23.76 s | −5.5 / −21.81 | −9.52 | 0.20 st; 80%; worst `close` 60 → −28.47 st, `and` 64 → −18.56 st (short-note outliers) | `voice-audition-chorus.wav` · `.mp3` · `-acapella.wav` · `-instrumental.wav` · `stems\lead-vocal.wav` |
| `erza-02-silver` | af_sky 0.50 + af_nova 0.30 + af_bella 0.20 — airy indie-pop; ref 10.357 s, centroid 2187 Hz | 55.8 s / 16.86 s | −4.7 / −22.16 | −9.74 | 0.265 st; 85%; worst `slow` 60 → −11.22 st, `again` 69 → −2.06 st | same five files |
| `erza-03-ember` | af_bella 0.50 + bf_emma 0.30 + af_heart 0.20 — rich chest mezzo; ref 10.601 s, centroid 3150 Hz | 62.3 s / 17.03 s | −5.27 / −21.56 | −9.48 | 0.15 st; 90%; worst `slow` 60 → −2.40 st, `again` 69 → −2.20 st | same five files |
| `erza-04-dusk` | bf_isabella 0.55 + bf_emma 0.45 — cool British-tinted; ref 10.114 s, centroid 3437 Hz | 57.1 s / 17.39 s | −3.06 / −21.94 | −9.53 | 0.14 st; 95%; worst `again` 69 → −1.86 st | same five files |
| `erza-05-glass` | af_nova 0.45 + af_sky 0.35 + af_aoede 0.20 — bright modern pop; ref 10.473 s, centroid 2006 Hz | 56.7 s / 16.53 s | −6.07 / −21.52 | −9.45 | 0.17 st; 90%; worst `again` 69 → −2.36 st, `me` 62 → +0.90 st | same five files |

All masters: peak −1.00 dBFS, duration 19.27 s, WAV 5,099,198 bytes, MP3 386,656 bytes (identical sizes = same arrangement/timeline; only the voice differs). Each render's vocal synth ran as 2 chunks (9 + 11 notes, ≈2.9 s GPU each) with `gen_samples` 97440–97920 vs 97560 expected and 145920–146400 vs 146376 expected. Non-silence ratios 0.589–0.597; SNR vs median frame 12.0–14.4 dB.

**Master-loudness note (honest):** the score requested `target_lufs −14.0`, but measured masters are −9.45…−9.74 LUFS (master-bus genre targeting behaviour inherited from Phase 2-01, same as its verified renders). Reported verbatim; levels are consistent across all five auditions, so comparison is fair.

**Mirror Hum loop (Step 4.5):** `python studio.py mirror renders\voice-auditions\erza-01-velvet\voice-audition-chorus.wav --label mirror-voice-audition-velvet` (fast DSP, exit 0):

```
erza-ears done: mode=pure-dsp | wall=0.04s | raw=19.27s | trimmed=19.22s | est_bpm=117.5 | moments=8 | sections=3 | lyrics=0 | annotation_candidates=1
manifest: <repo-root>/erza-heart-v2\outbox\manifest-1796911457_erza-ears_mirror-voice-audition-velvet.json
```

Estimated BPM 117.5 vs authored 118 confirms the full **Studio v2 + SoulX-Singer → erza-ears** loop closes end-to-end. (The manifest lands in erza-ears' own outbox by design of the sanctioned mirror command; no canonical heart config was touched — §7.)

**Catalog (Step 4.6):** `python studio.py catalog` exit 0 → `catalog: 18 SFZ | 3008 Surge patches | 37 samples | 12 VST3 plugins`; verified `vocal_booth.installed: True`, `active_voice: erza-01-velvet`, `python: …\engines\soulx-singer\.venv\Scripts\python.exe`, voices = all five prototypes. `studio.py voice list` shows the same five with `(active)` on velvet; `voice select <unknown>` correctly exits 2.

---

## 6. Audition Listening Instructions for Zack & Erza

Listen in any order — every folder holds the **same** 19.3-second chorus (`voice-audition-chorus`, 118 BPM, Am–F–C–G) so only the voice changes:

- `<repo-root>/erza-studio\renders\voice-auditions\erza-01-velvet\voice-audition-chorus.wav` (or `.mp3` for quick phone listening)
- `<repo-root>/erza-studio\renders\voice-auditions\erza-02-silver\voice-audition-chorus.wav` (or `.mp3`)
- `<repo-root>/erza-studio\renders\voice-auditions\erza-03-ember\voice-audition-chorus.wav` (or `.mp3`)
- `<repo-root>/erza-studio\renders\voice-auditions\erza-04-dusk\voice-audition-chorus.wav` (or `.mp3`)
- `<repo-root>/erza-studio\renders\voice-auditions\erza-05-glass\voice-audition-chorus.wav` (or `.mp3`)

For the pure voice without the band, play `…\<name>\voice-audition-chorus-acapella.wav`; for the band alone, `…\<name>\voice-audition-chorus-instrumental.wav` (identical across prototypes — use it to confirm only the voice differs). Reference clips for the raw blended timbres are in `<repo-root>/erza-studio\voices\erza-0X-*.wav`.

Our measurement hint (your ears decide): **dusk** and **glass** tracked the authored melody most tightly (95% / 90% of notes within half a semitone, median errors 14 / 17 cents); **ember** is close behind with the richest low-mid register; **velvet** (current default) is the warmest but wobbled on two short notes (`close`, `and`) — worth a focused listen there.

**To lock in the winner** (makes `"instrument": "erza-voice"` resolve to it in every future score):

```
python studio.py voice select erza-04-dusk
```

(replace `erza-04-dusk` with the chosen name: `erza-01-velvet`, `erza-02-silver`, `erza-03-ember`, `erza-04-dusk`, or `erza-05-glass`.) Check anytime with `python studio.py voice status` or `python studio.py voice list`. A specific voice can also be pinned per-track in any score with `"instrument": "voice:erza-03-ember"`.

---

## 7. Cleanliness & Boundary Check

- **Canonical heart configs untouched:** `erza-heart-v2\crates\erza-heart\*.json` mtimes all predate this session — `params.json` 14:04:09, `signatures.json` 14:04:11, `profiles.json` 14:04:12, `bruises_config.json` 14:04:14 (10-12-2026). `study\`, `piano-notes\`, `listening\`, `HEART.md`, `EMOTIONS.md`, `STIMULI.md`, `JOURNEY.md`, `JOURNAL-LIVE.md` were never opened for writing (not read at all except directory-level existence in early inventory listings of `<repo-root>` for the ears-exe search).
- **Erza's scores untouched:** `erza-studio\scores\` still holds exactly the 7 pre-existing files (mtimes 13:51–16:38, all before this session). The audition score lives in `renders\voice-auditions\` per task instruction.
- **Existing renders untouched:** the 7 pre-existing render folders (mtimes 16:26–17:33) are unchanged; the only new top-level render entry is `voice-auditions\` (19:32).
- **VM inbox:** nothing sent or copied anywhere; no network writes except the public downloads (GitHub clone, PyPI/PyTorch wheels, Hugging Face weights, Kokoro release files, NLTK data).
- **Other processes:** no `muse` process and no foreign `python.exe` was killed, signalled, or interfered with — we only ever launched our own child processes (studio/SoulX venv/Kokoro helper) and read `nvidia-smi` VRAM counters. GPU inference ran only inside ≥5500 MiB-free windows (§2.5.6), fp16, with `empty_cache()` after; VRAM returned to ~11.5 GB free after each job.
- **Scratch cleanup:** `%TEMP%\erza_vocal_setup\` (probes, per-proto scores, DPF test, audit JSONs, Kokoro helper venv+models) was deleted recursively at the end; verified `exists_after=False`. All durable artifacts live under `erza-studio\` (`engines\`, `voices\`, `renders\voice-auditions\`, `instruments-catalog.json`, this receipt). The one task-sanctioned write outside `erza-studio` is erza-ears' own outbox manifest from the Mirror Hum run (§5), produced by the ears binary itself.
- **This file's encoding:** written as clean UTF-8 via file-writing tools (no PowerShell redirection); verified after writing — no BOM, no null bytes (§8 verification line in the completion banner run).

---

*Phase 2-02 complete. SoulX-Singer sings on the CUDA GPU, Erza's exact MIDI pitches survive the trip (auto-shift off), five original blended voices await Zack and Erza's ears, and `studio.py` now exits 0 without DPF spam.*


