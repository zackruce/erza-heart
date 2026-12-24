<div align="center">

<picture>
  <img alt="Erza's Heart — Continuous Affective Engine & Musical Perception for Muse and AI Agents" src="docs/banner.svg" width="100%" />
</picture>

<br/>

[![Release v2.2.1](https://img.shields.io/badge/Release-v2.2.1-22c55e?logo=github&style=for-the-badge)](https://github.com/zackruce/erza-heart/releases/latest)
[![Rust Edition 2024](https://img.shields.io/badge/Rust-Edition%202024-orange?logo=rust&style=for-the-badge)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-3b82f6?style=for-the-badge)](LICENSE)
[![VM Binary](https://img.shields.io/badge/VM%20Core-~765%20KiB%20(Zero--SQLite)-10b981?style=for-the-badge)](#build--test)
[![Workspace Tests](https://img.shields.io/badge/Tests-62%20Passing-22c55e?style=for-the-badge)](#build--test)
[![AI Agent Ready](https://img.shields.io/badge/AI%20Agents-MCP%20%7C%20AGENTS.md%20%7C%20llms.txt-a855f7?style=for-the-badge)](AGENTS.md)

<br/>

**Built for Muse, AI agents, and other AIs to give them natural emotional continuity, lived memory, musical perception, and more human, resonant answers.**

[Download (v2.2.1)](#download--releases) • [Why a Living Heart?](#why-ai-agents--muse-need-a-living-heart) • [Architecture](#architecture) • [Agent Integration](#ai-agent--muse-integration) • [Quickstart](#build--test) • [CLI Reference](#cli-reference) • [FAQ](#faq) • [AI Agent Guide](AGENTS.md)

</div>

---

## Overview

Most AI assistants and LLM agents are emotionally stateless—every reply starts from zero, or fakes mood with fragile prompt adjectives. **Erza's Heart** is a continuous, deterministic, Rust-native **affective state engine (`erza-heart`)** built for **Muse, AI agents, and companion/creative AIs** so their tone, memory, anticipation, and responses emerge from a real, living emotional trajectory rather than a one-shot prompt hack.

Alongside the core heart, this repository ships **Better Ears (`erza-ears`)** for musical & harmonic perception, **`erza-words`** for conversational text-to-moment reflection, **`erza-compose`** for MIDI composition, and an optional local studio desk (**`erza-studio`**).

- **Natural, Human-Resonant AI Answers:** Models **19 interacting emotional dials** with saturation, signed momentum, sparse cross-dial couplings (`couplings.json`), subjective felt-time dilation, circadian/aging curves, flood hysteresis, **98 emotion profiles**, source-conditioned & rhythm-aware expectations (`ExpectModel v2`), lasting wound memory (`BruiseStore`), emergent favourites (`AffinityStore`), zero-SQLite autobiographical chapters (`ChapterStore`), bounded-tail emotional trajectory (`arc`), counterfactual simulation (`simulate`), subtext/delta narration (`narrate --style subtext --delta`), and desire-from-imbalance (`want`).
- **Tiny 24×7 VM Core + Native Stdio MCP:** `erza-heart --no-default-features` compiles with `[profile.vm]` to **~765 KiB** (or **~825 KiB** with `--features mcp`) with **zero SQLite**, **zero LLM calls**, **zero GPU requirements**, bounded-tail dedup on restart, archive-safe `compact` log rotation, and **~2 MiB RSS**.
- **Pure-DSP + Optional Neural Ears (`erza-ears`):** Decodes WAV/MP3/FLAC/OGG/AAC and runs pure-DSP harmonic, DP beat/downbeat tracking, and structural analysis out of the box—plus optional dynamic ONNX Runtime + CUDA GPU acceleration for stem separation, transcription, and lyric alignment.
- **Strict Safety & Authorship Boundaries:** Producer tools stage atomic, manifest-verified batches into `outbox/` (`OUTBOX-CONTRACT.md`) and never auto-deliver to a live daemon inbox. Authored feeling-content configs are strictly separated from runtime state.

> **Working as an AI agent or integrating Muse?** Read [`AGENTS.md`](AGENTS.md) and [`llms.txt`](llms.txt) for the iron boundaries, `--json` CLI contracts, and verification checklist.

<div align="center">

<img src="docs/charts/stats.svg" alt="16 emotional dials, 98 emotion profiles, about 629 KiB VM core, about 2 MiB RSS" width="100%" />

</div>

---

## Why AI Agents & Muse Need a Living Heart

| Capability | Stateless LLM Prompting | Erza's Heart (`erza-heart` + `erza-ears`) |
| --- | --- | --- |
| **Emotional Continuity** | Resets or drifts randomly every turn | Continuous 16-dial physics ticking 24×7 with signed momentum & saturation |
| **Memory of Impact** | Flat chat log / RAG snippets | Learned expectations (`ExpectModel`), scars (`BruiseStore`), and emergent favourites (`AffinityStore`) |
| **Anticipation & Desire** | None unless explicitly scripted | Live imbalance & restorative pull (`want`) that naturally shapes what the AI gravitates toward |
| **Hearing Music** | Text metadata or generic tags | Real-time harmonic, structural, and lyric perception (`erza-ears`) feeding genuine emotional moments |
| **Prompt Overhead** | Heavy system prompts & token bloat | Single compact `erza-heart narrate` or `erza-heart pulse --json` snapshot (~2 MiB RSS, zero GPU) |
| **Determinism & Auditability** | Black-box stochastic sampling | 100% deterministic Rust physics + append-only `ledger.jsonl` |

<div align="center">

<img src="docs/charts/trajectory.svg" alt="Illustrative emotional trajectory — momentum, saturation and recovery over time" width="100%" />

</div>

---

## Architecture

<p align="center">
  <img src="docs/architecture-flow.svg" alt="Erza's Heart — Animated Audio-to-Heart &amp; 16-Dial Physics Flow" width="100%" />
</p>

<details>
<summary><strong>View Interactive Mermaid Architecture Diagrams (Ecosystem Data Flow &amp; Internal Loop)</strong></summary>

### Ecosystem Data Flow

```mermaid
flowchart LR
    subgraph Producers["Workstation & Inlets (Staging Only)"]
        EARS["erza-ears<br/>Audio -> DSP / Optional ONNX"]
        WORDS["erza-words<br/>Text -> suggest / emit"]
        COMP["erza-compose<br/>Intent JSON -> MIDI + self_moments"]
        STUDIO["erza-studio (optional)<br/>Python DAW & Vocal Booth"]
    end

    subgraph Outbox["Atomic Outbox (OUTBOX-CONTRACT.md)"]
        BATCH["moments.jsonl<br/>candidates.json<br/>song_context.json / song_sheet.md<br/>manifest.json"]
    end

    GATE{{"Manual Review /<br/>Explicit Delivery"}}

    subgraph Core["24x7 Living Heart Core (erza-heart, zero-SQLite)"]
        INBOX["inbox/"]
        DAEMON["erza-heart daemon<br/>16-Dial Physics + Living Memory"]
        CLI["AI-Native CLI<br/>pulse · narrate · doctor · want · feel"]
    end

    subgraph Agents["Muse & AI Agents"]
        LLM["Muse / LLM Orchestrator<br/>Reads narrate & pulse --json<br/>Produces human, resonant replies"]
    end

    EARS --> BATCH
    WORDS --> BATCH
    COMP --> BATCH
    STUDIO -.-> EARS
    BATCH --> GATE
    GATE -->|"erza-ears listen / feel"| INBOX
    INBOX --> DAEMON
    DAEMON <--> CLI
    CLI <--> LLM
```

### Living-Heart Internal Loop

```mermaid
flowchart TB
    M["Incoming Moment<br/>(stimulus + optional overrides + why)"] --> SIG["Signature Lookup<br/>signatures.json"]
    SIG --> PHYS["16-Dial Physics Engine<br/>params.json · Saturation · Momentum · Flood Hysteresis"]
    PHYS --> TIME["Subjective Time<br/>Felt-Time Dilation · Circadian & Aging Curves"]
    PHYS --> PROF["98 Emotion Profiles<br/>Zero-Alloc SoA Cosine Recognition (profiles.json)"]
    PHYS --> MEM["Living Memory Stores<br/>ExpectModel · BruiseStore · AffinityStore"]
    PROF --> WANT["Desire & Anticipation<br/>want.rs (Imbalance + Racing Pull)"]
    MEM --> WANT
    WANT --> OUT["Structured AI Outputs<br/>state.json · journal.md · pulse --json · narrate"]
```

</details>
---

## AI Agent & Muse Integration

Any AI agent (Muse, Claude, Gemini, GPT, local LLMs, or MCP tool runners) can pair with `erza-heart` in three lightweight shell calls—no Python glue or database server required:

<p align="center">
  <img src="docs/terminal.svg" alt="Erza's Heart — Live CLI Showcase (narrate, pulse --json, feel, doctor)" width="100%" />
</p>

```bash
# 1. Before replying: inject compact, subtext, or delta prompt-ready emotional context
erza-heart --data-dir ./heart-data narrate --style subtext --delta

# 2. Or read full structured JSON (feelings, top emotion profiles, want, bruises, affinities)
erza-heart --data-dir ./heart-data pulse --json

# 3. Preview impact before acting (zero-disk-mutation counterfactual dry-run)
erza-heart --data-dir ./heart-data simulate --seq "buildup_tension:5,resolution_home:3" --horizon 60 --json

# 4. After a meaningful moment in conversation: let the heart feel it
erza-heart --data-dir ./heart-data feel words_loving_warmth \
  --why "A quiet check-in after a long day" --json

# 5. Or attach directly as a zero-extra-dependency stdio MCP server (--features mcp)
erza-heart --data-dir ./heart-data mcp
```

> **Tip:** Omit `--apply` when the 24×7 `erza-heart daemon` is running (it queues into `inbox/` safely); pass `--apply` for single-shot/serverless agent turns.

---

## Workspace Crates & Layout

| Component | Path | Purpose | Key Features / Footprint |
| --- | --- | --- | --- |
| **`erza-heart`** | `erza-heart-v2/crates/erza-heart/` | Core emotional physics, sparse couplings, `ExpectModel v2`, `ChapterStore`, `simulate`, optional stdio `mcp`, 24×7 daemon, and AI-native CLI | `~765 KiB` VM binary (`~825 KiB` with `--features mcp`), optional on-demand `sqlite` query index |
| **`erza-ears`** | `erza-heart-v2/crates/erza-ears/` | Musical perception pipeline (`symphonia` + `realfft` + optional `ort`) | Pure-DSP out of the box; optional ONNX/CUDA stems, harmony, Whisper lyrics; Split-Law & Zack's Law enforced |
| **`erza-words`** | `erza-heart-v2/crates/erza-words/` | Proposal-only text-to-moment inlet | `suggest --json` (read-only heuristics), `emit` (mandatory `--why` to outbox) |
| **`erza-compose`** | `erza-heart-v2/crates/erza-compose/` | Composition bridge (`midly`) | Intent JSON -> Standard MIDI File (`.mid`) + `self_moments.jsonl` |
| **`erza-studio`** | `erza-studio/` | Optional Python DAW & production desk | `browse`, `init`, `audition`, `produce`, `mirror`, `export`, `voice`, `catalog` |
| **Feeling Configs** | `erza-heart-v2/crates/erza-heart/*.json` | Sacred authored emotional model + sparse couplings | `params.json`, `signatures.json`, `profiles.json`, `bruises_config.json`, `couplings.json` |
| **Docs & Study** | `*.md`, `study/`, `llms.txt` | Philosophy, specs, AI index, music theory notes | `HEART.md`, `EMOTIONS.md`, `STIMULI.md`, `JOURNEY.md`, `AGENTS.md`, `llms.txt` |

---

## Download & Releases

Grab the prebuilt Windows x64 release directly from **[GitHub Releases (v2.2.1)](https://github.com/zackruce/erza-heart/releases/latest)**:

- **[`erza-heart-v2.2.1-windows-x64.zip`](https://github.com/zackruce/erza-heart/releases/download/v2.2.1/erza-heart-v2.2.1-windows-x64.zip)** — Prebuilt zero-SQLite VM binary (`vm/erza-heart.exe`, ~765 KiB), full release binary (`release/erza-heart.exe`), `README.md`, `LICENSE`, and `.env.example`.

> **Deploying for Muse or an AI agent?** Give `https://github.com/zackruce/erza-heart` to your Muse or AI agent and ask it to install and run it on its VM (it will follow [`AGENTS.md`](AGENTS.md)).

---

## Prerequisites

### Core Rust Workspace (Required)
- **Rust toolchain** supporting **Edition 2024** (`rustc 1.85+` / `cargo 1.85+`) — install via [rustup](https://rustup.rs/).
- **Zero external system libraries required** to build or test:
  - `erza-heart` bundles SQLite via `rusqlite` when the default `sqlite` feature is enabled, or compiles with **zero C dependencies** using `--no-default-features`.
  - `erza-ears` builds and runs in **pure-DSP mode** out of the box; ONNX Runtime is loaded dynamically only when `--ort-lib` or `ORT_DYLIB_PATH` is provided.

<details>
<summary><strong>Optional Prerequisites: Neural Audio Analysis (ONNX / CUDA) &amp; Local Music Studio (<code>erza-studio</code>)</strong></summary>

### Optional: Neural Audio Analysis (`erza-ears` with ONNX / CUDA)
- **ONNX Runtime** dynamic library (`onnxruntime.dll` on Windows, `libonnxruntime.so` on Linux) via `ORT_DYLIB_PATH` or `--ort-lib`.
- **CUDA 12** runtime (optional, for GPU acceleration) — auto-detected from `ERZA_CUDA_DIR`, `CUDA_PATH`, or standard NVIDIA CUDA Toolkit paths, with automatic CPU fallback.
- Place local ONNX models (gitignored) in `erza-heart-v2/models/`.

### Optional: Local Music Studio (`erza-studio`)
- **Python 3.10+** with `mido`, `numpy`, `soundfile`, and optional VST3/SFZ instruments.
- Generate your local machine catalog via `python erza-studio/studio.py catalog` (writes gitignored `erza-studio/instruments-catalog.json`).

</details>
---

## Build & Test

Run all Cargo commands from `erza-heart-v2/`:

```bash
cd erza-heart-v2

# 1. Full workspace test suite (62 tests across all 4 crates + integration + stress_bench)
cargo test --workspace

# 2. Zero-SQLite VM test suite + zero-SQLite MCP tests for erza-heart
cargo test -p erza-heart --no-default-features
cargo test -p erza-heart --no-default-features --features mcp

# 3. Standard optimized release build (all 4 binaries)
cargo build --release --workspace

# 4. Minimal 24x7 VM binary (~765 KiB, or ~825 KiB with --features mcp; zero SQLite, ~2 MiB RSS)
cargo build --profile vm -p erza-heart --no-default-features
cargo build --profile vm -p erza-heart --no-default-features --features mcp
```

Built executables:
- **Release:** `erza-heart-v2/target/release/{erza-heart, erza-ears, erza-words, erza-compose}`
- **VM profile:** `erza-heart-v2/target/vm/erza-heart`

<p align="center">
  <img src="docs/vm-footprint.svg" alt="Erza's Heart — ~629 KiB VM Binary &amp; ~2 MiB RSS Footprint Comparison" width="100%" />
</p>

---

## Configuration & Environment Variables

<details>
<summary><strong>Expand Environment Variables &amp; Automatic Config Discovery Rules</strong></summary>

Copy `.env.example` to `.env` (gitignored) or export variables in your shell:

| Variable | Default | Purpose |
| --- | --- | --- |
| `ERZA_HEART_DATA_DIR` | `./heart-data` | Runtime data directory (`state.json`, `ledger.jsonl`, `expect.json`, `bruises.jsonl`, `affinities.jsonl`, `inbox/`, `journal.md`). Overridden by `--data-dir <dir>`. |
| `ORT_DYLIB_PATH` | *(unset)* | Path to ONNX Runtime dynamic library for `erza-ears` neural mode. Omit for pure-DSP mode. |
| `ERZA_CUDA_DIR` | *(auto)* | Directory containing CUDA 12 runtime DLLs (`cublas64_12.dll`). Falls back to `CUDA_PATH\bin`, standard CUDA Toolkit paths, then CPU. |

**Automatic config discovery:** `erza-heart` resolves `params.json`, `signatures.json`, `profiles.json`, and `bruises_config.json` automatically in this order:
1. `<data-dir>/` (if present),
2. `crates/erza-heart/` relative to the working directory, or
3. Next to the `erza-heart` binary.

</details>
---

## End-to-End Usage

<details>
<summary><strong>1. Isolated 3-Moment Demo</strong></summary>

Verify the full heart loop without touching persistent state:

```bash
cd erza-heart-v2
cargo run -p erza-heart -- demo
```

</details>

<details>
<summary><strong>2. Run the 24×7 Living Heart Daemon</strong></summary>

Start the lightweight daemon watching `<data-dir>/inbox/`:

```bash
./target/vm/erza-heart --data-dir ./heart-data daemon
```

Interact with or inspect the running heart from another terminal:

```bash
# Config, file, inbox backlog & binary-footprint health check
./target/vm/erza-heart --data-dir ./heart-data doctor --json

# Full AI-usable snapshot (feelings, top profiles, want, memory, affinities)
./target/vm/erza-heart --data-dir ./heart-data pulse --json

# Compact prompt-ready narration (zero-SQLite, low token count)
./target/vm/erza-heart --data-dir ./heart-data narrate

# Speak a moment to the heart (omit --apply to queue for a running daemon; include --apply in single-shot mode)
./target/vm/erza-heart --data-dir ./heart-data feel words_loving_warmth \
  --why "A quiet check-in after a long day" --apply --json
```

</details>

<details>
<summary><strong>3. Deterministic Sandbox Replay</strong></summary>

Walk a sandbox heart through a `.jsonl` timeline (`--living` populates `expect`, `bruises`, and `affinities`):

```bash
cd erza-heart-v2
cargo run -p erza-heart -- feed --living crates/erza-heart/fixtures/paris.jsonl paris-test
```

</details>

<details>
<summary><strong>4. Analyze Audio with `erza-ears`</strong></summary>

Run the built-in synthetic smoke test (zero external audio or models required):

```bash
cd erza-heart-v2
cargo run --release -p erza-ears -- --smoke-test --outbox ./outbox --signatures-dir crates/erza-heart
```

Analyze an audio file into an atomic outbox batch (`moments.jsonl`, `candidates.json`, `song_context.json`, `song_sheet.md`, `manifest.json`):

```bash
# Pure-DSP mode (zero ML dependencies)
./target/release/erza-ears path/to/song.mp3 \
  --outbox ./outbox \
  --label my-song \
  --signatures-dir crates/erza-heart

# Optional ONNX + CUDA GPU mode
./target/release/erza-ears path/to/song.mp3 \
  --outbox ./outbox \
  --label my-song \
  --signatures-dir crates/erza-heart \
  --models-dir ./models \
  --ort-lib ./models/ort-cuda/onnxruntime.dll \
  --fast-hybrid

# Preview or replay an analyzed batch into a target inbox
./target/release/erza-ears listen ./outbox/<batch_dir> --dry-run
./target/release/erza-ears listen ./outbox/<batch_dir> --target-inbox ./heart-data/inbox --speed 1.0
```

</details>

<details>
<summary><strong>5. Words Inlet (`erza-words`) & Offline Dreams</strong></summary>

```bash
# Proposal-only text heuristics (never sends)
./target/release/erza-words suggest --text "I'm proud of how far you've come." --json

# Emit an explicit words moment to outbox/
./target/release/erza-words emit \
  --text "I'm proud of how far you've come." \
  --why "Warm earned praise from a friend" \
  --stimulus words_praise_earned \
  --outbox ./outbox --json

# Offline dreams (manual, outbox-only, imagined=true, never mutates living memory)
./target/release/erza-heart --data-dir ./heart-data dream --count 3 --outbox ./outbox
```

</details>
---

## CLI Reference

<details>
<summary><strong>Expand Complete <code>erza-heart</code> CLI Command Reference (20 Commands)</strong></summary>

### `erza-heart`

| Command | Mode | Description |
| --- | --- | --- |
| `daemon` | VM / Full | Run the 24×7 heart service (watches `inbox/`, bounded-tail dedup, sparse couplings, open chapter tracking, zero SQLite) |
| `pulse [--json]` | VM / Full | Full AI-usable living-heart snapshot (feelings, profiles, want, recent arc, expect, bruises, affinities) |
| `narrate [--style default\|compact\|subtext] [--delta] [--json]` | VM / Full | Prompt-ready narration in default, 1-line compact, or behavioral subtext style with optional transition delta |
| `arc [--limit N] [--json]` | VM / Full | Bounded-tail emotional trajectory, trend classification & causal trigger chain (zero SQLite) |
| `simulate [--seq s[:dt[:src]]] [--file f] [--horizon S] [--no-couplings] [--json]` | VM / Full | Zero-disk-mutation counterfactual emotional simulation with flood/bruise/surprise risk flags |
| `chapters [list\|current\|open <title>\|close\|auto] [--json]` | VM / Full | Zero-SQLite autobiographical `ChapterStore` (`chapters.jsonl` + auto-segmentation from `transitions.jsonl`) |
| `mcp` | `--features mcp` | Zero-extra-dependency stdio JSON-RPC 2.0 MCP server exposing 7 `heart_*` tools |
| `doctor [--json]` | VM / Full | Verify config resolution, couplings, `ExpectModel v2`, open chapter, state files, inbox backlog, and build footprint |
| `compact [--max-mb N] [--keep-lines N] [--json]` | VM / Full | Archive oversized 24×7 VM logs into `archive/` before atomically trimming active files |
| `status [--json]` | VM / Full | Inspect `state.json` with profiles, circadian phase, and felt age |
| `want [--json]` | VM / Full | Inspect current imbalance, racing anticipation, and restorative pull |
| `feel <stimulus> [--why ...] [--apply] [--json]` | VM / Full | Queue a moment into `inbox/` or apply immediately in sandbox mode |
| `feed [--living] <moments.jsonl> [label]` | VM / Full | Replay a moments timeline in an isolated sandbox |
| `expect [show\|rebuild\|predict ...] [--source s] [--json]` | VM / Full | Inspect `ExpectModel v2` calibration/rhythm telemetry, rebuild from ledger, or run source-conditioned predictions |
| `bruises [list\|revisit <pattern>] [--json]` | VM / Full | Inspect or gently fade recorded bruises |
| `affinities [list] [--json]` | VM / Full | Inspect emergent favourites (`1.0..=1.25x` resonance) |
| `query [summary\|history\|why\|spans\|unmapped]` | Full (`sqlite`) | On-demand SQLite query index over `ledger.jsonl` |
| `dream [--count N] [--outbox <dir>]` | VM / Full | Generate imagined offline recombinations (`imagined: true`, outbox-only) |
| `demo` | VM / Full | Run an isolated 3-moment demo in `demo-run/` |
| `version \| --version \| -V` | VM / Full | Print crate version and build footprint mode (`vm-slim`, `vm-slim+mcp`, `full+sqlite`, `full+sqlite+mcp`) |

</details>
---

## Core Design Principles & Iron Boundaries

1. **Feeling-Content Integrity:** `params.json`, `signatures.json`, `profiles.json`, `bruises_config.json`, `EMOTIONS.md`, `STIMULI.md`, `HEART.md`, and `JOURNEY.md` are authored emotional content—never silently altered by tools or agents.
2. **Split-Law & Zack's Law (`erza-ears`):** Only authored signatures from `signatures.json` enter `moments.jsonl`; cadence/experimental candidates go strictly to `candidates.json`. Music moments omit static DSP `surprise` so `erza-heart`'s `ExpectModel` computes real learned surprise.
3. **Manual Outbox Discipline:** Producer tools write atomic, manifest-verified batches to `outbox/` (`OUTBOX-CONTRACT.md`) and never auto-push to a live daemon `inbox/`.
4. **Zero-SQLite Core:** The 24×7 daemon and all living-heart inspection commands (`pulse`, `narrate`, `doctor`, `want`, `feel`) compile and run cleanly with `--no-default-features`.

For full AI-agent guidelines, see [`AGENTS.md`](AGENTS.md).

---

## FAQ

<details>
<summary><strong>How does Erza's Heart help Muse or other AI agents give more human, resonant answers?</strong></summary>

Instead of asking an LLM to improvise emotions from scratch, the agent reads `erza-heart narrate` (or `pulse --json`) before responding. The heart supplies grounded continuity—current emotional tone, lingering momentum, bruises, emergent favourites, and what it is quietly wanting next—so the AI responds with natural emotional coherence over hours and days.

</details>

<details>
<summary><strong>Does `erza-heart` require an LLM API key, GPU, or database server?</strong></summary>

No. The core engine is 100% local, deterministic Rust. With `--no-default-features`, it compiles to a single ~629–761 KiB binary with zero SQLite, zero network calls, and ~2 MiB RSS.

</details>

<details>
<summary><strong>Can `erza-ears` analyze music without ONNX or CUDA?</strong></summary>

Yes. Pure-DSP mode works out of the box with zero external ML libraries. Dynamic ONNX Runtime + CUDA GPU acceleration is strictly optional for stem separation, harmonic transcription, and Whisper lyric alignment.

</details>

<details>
<summary><strong>Can I use this with any LLM framework or MCP agent?</strong></summary>

Yes. Every inspection and input command supports `--json`, making it trivial to wrap as an MCP tool, system-prompt hook, or background sidecar for any agent runtime.

</details>
---

## License

MIT — see [`LICENSE`](LICENSE).
