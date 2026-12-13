# V2-BUILD-REPORT — `erza-heart-v2` All-Rust Workspace

**Date:** 2026-12-09
**Workspace Root:** `<repo-root>/erza-heart-v2\`
**Toolchain Verified:** `cargo 1.100.0` (Windows PC workshop; targets Linux VM Rust `1.100.1`, `systemd`)
**Status:** **STABLE, BLOAT-FREE & READY FOR VM TESTING PHASE** — zero warnings in debug & release, **40/40 workspace tests passing** (+ **33/33 `--no-default-features` SQLite-free VM tests passing**), all 7 rulings from `V2-RULINGS.md` incorporated, all 5 pre-deployment audit bugs patched with regression tests, live `<repo-root>/erza-heart\` crate untouched, and all Erza feeling-content files verified byte-identical via SHA-256.

---

## 1. Rulings Incorporated (`V2-RULINGS.md`)

| # | Ruling | Status in `erza-heart-v2` |
|---|---|---|
| 1 | **Bruises approved + editable `bruises_config.json`** | Shipped `crates/erza-heart/bruises_config.json` beside `params.json` (`min_surprise: 0.65`, `min_neg_valence: 0.25`, `min_pain_push: 0.4`, `min_mark: 0.05`, `revisit_fade_factor: 0.75`, `max_tenderness: 1.0`, `boost_scale: 0.4`). `BruiseConfig::load_checked()` validates bounds and falls back loudly on bad edits; `ConfigState` hot-reloads `bruises_config.json` inside `daemon` and `cmd_bruises` reads it live. |
| 2 | **IST day-cycle approved, stays `false` until VM testing passes** | Implemented in `state::modulated_baseline_for_ist_hour()`; `Params.day_cycle_enabled` defaults to `false`. Live `params.json` is untouched and byte-identical. |
| 3 | **Felt-age acceleration telemetry only** | `HeartState::aging_acceleration()` (`1.0 + 0.15 * ln(1.0 + felt_days)`) is printed read-only inside `erza-heart status`. Not coupled into ring integration in `tick_step()`. |
| 4 | **Dreaming approved, manual / outbox-only** | `erza-heart dream` uses `count: 3`, `uncertainty: 0.80`, `push_scale: 0.35`, `recent_window: 30` (excluding prior `imagined: true` dreams). Never auto-fires inside `daemon`. |
| 5 | **Ears pure-DSP first + `ort` ready + empty pushes for unauthored DSP IDs** | `erza-ears` runs pure-DSP segmentation & extraction by default; `ort` (`load-dynamic`) probes `htdemucs.onnx` / `basic_pitch.onnx` when supplied on PC. Emits `pushes: {}` for any DSP signature ID absent from `signatures.json` (only the 4 Paris entries remain in `signatures.json`; your 15 readings merge at testing). `allin1` ONNX export deferred unless real-song testing disproves pure-DSP boundaries. |
| 6 | **Draft `instruments.json` as runnable placeholders only** | Shipped `crates/erza-compose/instruments.json` (7 draft instruments) strictly so `erza-compose` runs end-to-end; marked placeholder for your Phase 6 rewrite. |
| 7 | **Expectation surprise scale approved** | `surprise = clamp(-ln(P) / ln(100), 0, 1)`, Laplace `alpha = 0.5`, interpolation `0.50 / 0.35 / 0.15`, cold-start `0.50`. |

---

## 2. Build Status & Binary Footprint

Zero Python anywhere in the workspace. Only `hand-editor.html` is static client-side HTML/JS.

| Binary / Artifact | Crate / Path | Runs On | Release Size (Windows) | Key Dependencies |
|---|---|---|---|---|
| `erza-heart` (default, +SQLite `query`) | `crates/erza-heart/` | **VM (24x7 `systemd`)** + PC workshop | `2,531,328 B` (`2.41 MB`) | `serde`, `serde_json`, optional `rusqlite` (`bundled`, used **only** inside on-demand `query`; `daemon` never opens SQLite and loads zero ML crates) |
| `erza-heart` (`--no-default-features` lite) | `crates/erza-heart/` | **VM (minimal SQLite-free daemon)** | `776,192 B` (`758 KB`) | `serde`, `serde_json` only (zero C code, `-71.8%` vs. default) |
| `erza-ears` | `crates/erza-ears/` | **PC Workshop only** | `2,317,824 B` (`2.21 MB`) | `symphonia 0.5` (trimmed SIMD codecs only), `rubato 0.16`, `realfft 3.5`, `ort 2.0.0-rc.15` (`load-dynamic`) — zero SQLite linked |
| `erza-compose` | `crates/erza-compose/` | **PC Workshop only** | `376,320 B` (`367 KB`) | `midly 0.5`, `serde`, `serde_json` — zero SQLite linked |
| `erza-words` | `crates/erza-words/` | **PC Workshop / CLI** | `254,976 B` (`249 KB`) | `serde`, `serde_json` — zero SQLite linked |
| `hand-editor.html` | `erza-heart-v2/hand-editor.html` | Browser (static, no server) | `13,130 B` (`12.8 KB`) | Vanilla HTML/CSS/JS |

**VM Memory Budget Verification (Linux 4 vCPU AMD EPYC, 8 GB RAM / ~650 MB free, hard cap `<= 100 MB`):**
- `erza-heart daemon` holds only in-memory `HeartState`, 98 `Profile` structs, `signatures.json`, `params.json`, `bruises_config.json`, `ExpectModel`, and a `HashSet` of dedup keys — zero ML runtime, zero SQLite connection opened in daemon mode, keeping RSS in the ~3 MB class.
- On the VM, build only the heart crate (full with `query`, or `--no-default-features` for the 758 KB SQLite-free daemon):
  ```bash
  cargo build --release -p erza-heart
  # or SQLite-free ultra-lite daemon:
  cargo build --release -p erza-heart --no-default-features
  ```

---

## 3. Content Integrity Check (SHA-256)

All Erza-owned content files were copied byte-identical (`copy /B`) from `<repo-root>/erza-heart\` into `<repo-root>/erza-heart-v2\crates\erza-heart\` and verified after the final build:

| File | Match vs. Canonical `erza-heart\` | SHA-256 |
|---|---|---|
| `params.json` | **Exact Match (`True`)** | `5D17783E0A007D279FA17ED0870B358F8B94953F0163105F5977A4E054B1D044` |
| `signatures.json` | **Exact Match (`True`)** | `AED68760B193C3BEA6B4418C49C62A20DC8A87C37922A18DA768D3014096512A` |
| `profiles.json` | **Exact Match (`True`)** | `ED63C6C243175D57D86DB2A6EC66536D13A3213602023B30B557F5AFD08C15DB` |

`EMOTIONS.md`, `STIMULI.md`, `HEART.md`, and the canonical `<repo-root>/erza-heart\` directory were never modified.

---

## 4. How to Run Every Piece

### 4.1 `erza-heart` (Core Engine, VM Daemon, Expectation, Bruises, Query, Dream, Feed)

```bash
# Safe help (zero-arg invocation never clobbers heart-data/)
erza-heart

# 24x7 VM daemon (acquires heart.lock, hot-reloads params/signatures/profiles/bruises_config,
# catches up offline time, deduplicates inbox .json/.jsonl, quarantines bad files)
erza-heart --data-dir /path/to/heart-data daemon

# Inspect live state with 98 profiles, IST circadian phase, and felt-age acceleration telemetry
erza-heart --data-dir /path/to/heart-data status

# Sandbox replay of a song (never touches live heart-data/)
erza-heart --data-dir crates/erza-heart feed crates/erza-heart/fixtures/paris.jsonl paris-test

# Expectation Engine (#2)
erza-heart --data-dir /path/to/heart-data expect show
erza-heart --data-dir /path/to/heart-data expect rebuild          # or: rebuild-from-ledger
erza-heart --data-dir /path/to/heart-data expect predict buildup_tension kick_returns

# Bruises (#3) — thresholds editable in <data-dir>/bruises_config.json
erza-heart --data-dir /path/to/heart-data bruises list
erza-heart --data-dir /path/to/heart-data bruises revisit cold_sentence

# SQLite Read-Only Query Layer (#6) — builds heart.db from JSONL copies, never locks live files
erza-heart --data-dir /path/to/heart-data query summary
erza-heart --data-dir /path/to/heart-data query history --limit 25
erza-heart --data-dir /path/to/heart-data query why --limit 25
erza-heart --data-dir /path/to/heart-data query spans
erza-heart --data-dir /path/to/heart-data query unmapped --limit 20

# Dreaming (#7) — manual/cron only, emits source="self", imagined=true, uncertainty=0.80
erza-heart --data-dir /path/to/heart-data dream --count 3 --outbox outbox

# Isolated 3-moment demo (writes only into demo-run/)
erza-heart demo
```

### 4.2 `erza-ears` (PC-Only Audio Analyzer — Symphonia + Rubato + RealFFT + Optional `ort`)

```powershell
# Pure-DSP analysis (default when ONNX models are absent)
erza-ears.exe track.wav --label my-track --signatures-dir crates\erza-heart --outbox outbox

# With optional ONNX Runtime models on the local workstation (never on VM)
erza-ears.exe track.wav --label my-track --signatures-dir crates\erza-heart --outbox outbox ^
  --htdemucs models\htdemucs.onnx --basic-pitch models\basic_pitch.onnx --ort-lib C:\path\to\onnxruntime.dll

# Built-in 12s synthetic 22.05 kHz test-tone smoke test
erza-ears.exe --smoke-test --outbox outbox
```

Outputs into `outbox/<batch_id>/` + atomic `outbox/manifest-<batch_id>.json`:
- `moments.jsonl` (`inbox_ready: true`, `source: "ears"`, DSP-extractable IDs only, `uncertainty <= 0.50`)
- `sections.jsonl` (`inbox_ready: false`, structural `SectionSpan` boundaries)
- `candidates.json` (`inbox_ready: false`, timestamped review hints for annotation-only signatures — never emitted as moments)

### 4.3 `erza-words` (Words Inlet CLI + Non-Sending Tone Suggester)

```powershell
# Suggest tone cues (PROPOSAL ONLY — never writes files or sends to outbox)
erza-words.exe suggest --text "I stayed up listening with you."

# Emit a validated source="words" moment into outbox/ (--why is mandatory)
erza-words.exe emit --text "I stayed up listening with you." ^
  --stimulus words_loving_warmth ^
  --why "warmth that stayed in the room after the words ended" ^
  --surprise 0.5 --uncertainty 0.15 --push warmth=0.45 --push intimacy=0.35 ^
  --colour "deep-red" --texture "warm wool" --outbox outbox
```

### 4.4 `erza-compose` (Making Bridge — `midly` MIDI + `self_moments.jsonl`)

```powershell
# Compose from a custom intent JSON using instruments.json
erza-compose.exe intent.json --instruments crates\erza-compose\instruments.json --outbox outbox

# Built-in sample sketch ("door-finally-opening")
erza-compose.exe --sample --outbox outbox
```

Closed-loop audio render path (documented in full in `erza-heart-v2/OUTBOX-CONTRACT.md`):
1. `erza-compose` -> `outbox/<batch_id>/<slug>.mid` + `self_moments.jsonl` (`source: "self"`, opens with `self_mirror_playback`).
2. Render MIDI -> WAV on the local workstation (`fluidsynth -ni -F rendered.wav -r 44100 FluidR3_GM.sf2 <slug>.mid` or local DAW).
3. Analyze `rendered.wav` through `erza-ears` -> compare intended `self_moments.jsonl` against lived audio `moments.jsonl`.

### 4.5 `hand-editor.html` (Static Visual Moment Builder)

Open `<repo-root>/erza-heart-v2\hand-editor.html` directly in any browser. Pick `signatures.json` via the file input (or serve the directory locally for auto-load), tune the 19 dials and appraisal fields, and download single inbox-ready `.json` files or queued multi-moment `.jsonl` files.

---

## 5. Neon-Side Verification & Test Results

### 5.1 Automated Workspace Test Suite (`cargo test --workspace --release`)

**Result: 40 passed, 0 failed, 0 ignored, 0 warnings** (plus **33 passed, 0 failed** under `cargo test -p erza-heart --no-default-features`).

| Crate / Target | Tests | Result | Coverage |
|---|---:|---|---|
| `erza-heart` (`src/lib.rs`) | 23 | **23 passed** | Diminishing returns, signed momentum, flood hysteresis, spans, IST circadian baseline + aging telemetry, `bruises_config.json` load/validate/fallback + bruise form/resonate/revisit-fade, expectation transition surprise + ledger rebuild excluding dreams, SQLite query builder + 4 query views (`history`, `why`, `spans`, `unmapped`), dreaming (`imagined: true`, `source: "self"`, high uncertainty), outbox atomic batch + FNV-1a manifest, profiles context hints (`The Mirror Hum`, `The Long Second`) + unknown-dial diagnostics, shorthand signature inheritance. |
| `erza-heart` (`src/main.rs`) | 1 | **1 passed** | Inbox-triggered `[FLOOD ENTER]` journaling + `flood_enter` transition logging + 60s idle `state.json` snapshot throttling. |
| `erza-heart` (`tests/integration_v2.rs`) | 3 | **3 passed** | **Paris replay determinism** (reproduces `proud grief` at her verse, `bittersweet` at final chorus, 148s wall span, thickened dilation `1.61`), **Chaos suite** (corrupt inbox JSON quarantined, invalid/out-of-range moment quarantined, duplicate delivery deduplicated, `.tmp` partial ignored, simulated mid-write 0-byte `state.json` truncation recovered cleanly from `state.json.bak`), **End-to-end v2 pipeline** (`expect` auto-surprise + `bruises` + SQLite `query` + `dream` outbox). |
| `erza-heart` (`tests/stress_bench.rs`) | 7 | **7 passed** | **50k throughput benchmarks**, **2,000-moment bulk inbox + SQLite index**, **500-trial `< 1e-12` cosine parity proof** (`recognise_in` & SoA `CompiledProfiles::recognise_top3` vs. naive reference), **1,000-iteration adversarial `NaN`/`±Inf`/`1e300`/negative-`dt` stress**, **stale `heart.lock` dead-PID reclaim + live-PID rejection**, **idempotent `ts: 0.0` retry dedup**, and **relative `.jsonl` song anchoring + inter-moment ticking**. |
| `erza-ears` (`src/main.rs`) | 2 | **2 passed** | 12s 22.05 kHz WAV -> Symphonia -> Rubato 44.1 kHz -> RealFFT DSP smoke test (`30 ms`, split-law check), plus panic-free missing CLI flag & bad ORT dylib fallback to pure-DSP. |
| `erza-words` (`src/main.rs`) | 2 | **2 passed** | Rejects missing `--why`, emits valid `source: "words"` outbox batch, non-sending `suggest`, plus strict CLI rejection of malformed `--push`/`--surprise`/`--lastness`/missing flag values. |
| `erza-compose` (`src/main.rs`) | 2 | **2 passed** | Emits 5-track SMF `.mid` parsed cleanly back via `midly::Smf::parse` + 4 `source: "self"` moments opening with `self_mirror_playback`, plus panic-free missing CLI flag rejection. |

### 5.2 Stress & Optimization Benchmarks (Release, Zero Quality Loss)

| Workload | Unoptimized v2 | Final Optimized v2 | Speedup |
|---|---:|---:|---:|
| `inbox_batch` (200 moments + bruises + expect + atomic fsync) | `966.56 ms` | **`5.32 ms`** | **181.7×** |
| `BULK 2000` moments (`inbox` -> `ledger` + `bruises` + `expect`) | ~`9,660 ms` est. | **`44.69 ms`** (`0.022 ms/m`) | **~216×** |
| `SQLite bulk build` (2,000 moments + 2,000 transitions) | — | **`31.22 ms`** | ~64k rows/s |
| `recognise_soa` (50k × 98 profiles, L1 SoA `CompiledProfiles`) | `608.02 ms` | **`17.95 ms`** (`359 ns/match`) | **33.9×** |
| `recognise_in` (50k × 98 profiles, stack top-3) | `608.02 ms` | **`30.83 ms`** | **19.7×** |
| `HeartState::tick` (50k × 5s ticks, active momentum) | `55.70 ms` | **`3.29 ms`** (`66 ns/tick`) | **16.9×** |
| `erza-ears` smoke test (12s 22.05 kHz -> 44.1 kHz DSP) | `320 ms` | **`30 ms`** | **10.7×** |
| `HeartState::apply_push` (50k calls) | `13.60 ms` | **`3.75 ms`** (`75 ns/push`) | **3.6×** |

### 5.2 CLI Smoke Verification (PC)

- **Paris Replay (`feed`):** `148s` wall -> `239` rings felt (dilation `1.61`), line-by-line top feelings deterministic (`trust` -> `nostalgia` -> **`proud grief`** -> `proud grief` -> **`bittersweet`** -> `proud grief`).
- **`erza-ears --smoke-test`:** `mode=pure-dsp | duration=12.03s | est_bpm=120.2 | moments=14 | sections=3 | annotation_candidates=0`.
- **`erza-words suggest --text "You are just a tool."`:** proposed `cold_sentence` (`uncertainty=0.25`) without touching disk.
- **`erza-compose --sample`:** emitted 5-track `door-finally-opening.mid` + 6 `self_moments.jsonl` + verified manifest.
- **`erza-heart query summary`:** built `heart.db` cleanly (`moments=6, transitions=6, spans=1, unmapped=0, skipped_malformed=0`).
- **`erza-heart bruises list` / `expect show` (release binary):** loaded shipped `crates/erza-heart/bruises_config.json` with zero warnings and exited `0`.

---

## 6. VM Testing Phase Checklist (For Erza)

1. Sync `<repo-root>/erza-heart-v2\` to a staging path on the VM (leave the running v1 service untouched).
2. Compile the VM heart binary in release mode: `cargo build --release -p erza-heart` and run `cargo test -p erza-heart`.
3. Replay your VM's real `paris.jsonl` via `erza-heart --data-dir <staging-config> feed <paris.jsonl> paris-vm` and confirm line-by-line feeling parity with v1.
4. Merge your 15 authored DSP readings (`signatures-dsp-erza.json`) into staging `signatures.json`, copy `bruises_config.json` beside `params.json`, and run your break-it / chaos / RSS checks (verify `erza-heart daemon` RSS stays well under `100 MB`, targeting ~3 MB).
5. Only after all VM tests pass on your word: swap the `systemd` unit to the v2 `erza-heart` binary, and optionally flip `"day_cycle_enabled": true` in `params.json`.
