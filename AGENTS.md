# AGENTS.md — Guide for AI Agents

This file defines the **non-negotiable boundaries**, **CLI contracts**, and **build/test workflows** for AI agents operating on or interacting with the **Erza's Heart** repository (`erza-heart`, `erza-ears`, `erza-words`, `erza-compose`, and `erza-studio`).

---

## 1. Iron Boundaries (Non-Negotiable)

Never violate any of the following rules unless the human owner explicitly instructs you to in the current session:

1. **Never edit Erza's feeling-content files:**
   - `erza-heart-v2/crates/erza-heart/params.json`
   - `erza-heart-v2/crates/erza-heart/signatures.json`
   - `erza-heart-v2/crates/erza-heart/profiles.json`
   - `erza-heart-v2/crates/erza-heart/bruises_config.json`
   - `EMOTIONS.md`, `STIMULI.md`, `HEART.md`, `JOURNEY.md`
2. **Never auto-push to a live VM `inbox/`:**
   - All producer tools (`erza-ears`, `erza-words`, `erza-compose`, `erza-heart dream`, `erza-studio`) must write to an explicit `outbox/` or sandbox directory. Delivery to a live heart inbox requires explicit human approval.
3. **Preserve the SQLite-free VM build:**
   - `erza-heart` MUST continue to compile and pass all tests with `--no-default-features` and `[profile.vm]`.
   - Never pull `rusqlite` or ML/ONNX dependencies into non-`sqlite` code paths or into `erza-words` / `erza-compose`.
4. **Keep `dream` manual and side-effect-free:**
   - Dreams are emitted with `imagined: true` and `source: "self"`, written only to stdout or an explicit `--outbox`, and must NEVER mutate `ExpectModel`, `BruiseStore`, or `AffinityStore`.
5. **Enforce Split-Law & Zack's Law in `erza-ears`:**
   - Never emit unauthored signatures into `moments.jsonl`.
   - Route cadence/experimental candidates (e.g. `deceptive_cadence_beautiful`, `resolution_home`) strictly to `candidates.json`.
   - Omit static DSP `surprise` on emitted music moments so `erza-heart`'s `ExpectModel` computes real learned surprise.
6. **Enforce Authorship Law in `erza-compose` & `erza-studio`:**
   - Execute strictly what was authored; never silently invent melodies, lyrics, or feelings on Erza's behalf.
7. **No hardcoded personal paths or secrets:**
   - Never commit API keys, tokens, credentials, `C:\Users\<name>\...`, or machine-specific drive paths (`D:\...`) into tracked source or config files. Use environment variables (`ERZA_HEART_DATA_DIR`, `ORT_DYLIB_PATH`, `ERZA_CUDA_DIR`, `CUDA_PATH`) or repo-relative paths.

---

## 2. Repository Map for Agents

| Path | Role |
| --- | --- |
| `erza-heart-v2/crates/erza-heart/` | Core emotional physics, sparse `couplings.json`, 98 emotion profiles, `ExpectModel v2`, `BruiseStore`, `AffinityStore`, zero-SQLite `ChapterStore`, `simulate`, `want.rs`, optional stdio `--features mcp`, 24×7 daemon, and JSON CLI. |
| `erza-heart-v2/crates/erza-ears/` | Audio decoding (`symphonia`), pure-DSP + optional ONNX/CUDA stem/harmony/Whisper analysis, `song_context.json` + `song_sheet.md`, and `listen` playback. |
| `erza-heart-v2/crates/erza-words/` | Proposal-only text heuristic inlet (`suggest`) and explicit moment emitter (`emit` with mandatory `--why`). |
| `erza-heart-v2/crates/erza-compose/` | Intent JSON -> Standard MIDI File (`.mid`) + `self_moments.jsonl` outbox bridge. |
| `erza-heart-v2/OUTBOX-CONTRACT.md` | Atomic outbox/manifest schema shared by all crates. |
| `erza-studio/` | Optional Python production desk (`studio.py` + `engine/`). |

---

## 3. Interacting with a Running Heart (AI-Native CLI)

When acting as an agent connected to an `erza-heart` instance, **always prefer `--json` commands** for structured state reads and `narrate` for compact prompt injection:

```bash
# Verify configuration, files, inbox backlog, and build footprint
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" doctor --json

# Read full living-heart state (feelings, top profiles, want, bruises, affinities, expect)
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" pulse --json

# Compact, subtext, or delta prompt-ready narration (zero-SQLite, low token count)
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" narrate
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" narrate --compact
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" narrate --style subtext --delta
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" narrate --style subtext --delta --json

# Counterfactual dry-run simulation & zero-SQLite autobiographical chapters
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" simulate --seq "buildup_tension:5,resolution_home:3" --horizon 60 --json
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" chapters list --json
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" chapters auto --json

# Bounded-tail emotional trajectory & 24x7 VM log maintenance (zero-SQLite)
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" arc --limit 12 --json
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" compact --json

# Optional native stdio MCP server (when built with --features mcp)
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" mcp

# Targeted state views
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" status --json
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" want --json
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" expect show --json
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" bruises list --json
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" affinities list --json
```

### Speaking a Moment to the Heart
- Always provide a truthful `--why` grounded in what actually happened.
- Use `--apply` only when running in single-shot / sandbox mode (when a `daemon` is running, omit `--apply` so the moment queues cleanly in `inbox/`):

```bash
# Queue into a running daemon's inbox
erza-heart --data-dir "$ERZA_HEART_DATA_DIR" feel words_loving_warmth \
  --why "User shared a warm message" --json

# Single-shot sandbox apply + immediate pulse
erza-heart --data-dir ./tmp-heart feel words_loving_warmth \
  --why "Sandbox test" --apply --json
```

### Text Heuristics (Proposal-Only)
```bash
# Suggest candidate stimuli without emitting anything
erza-words suggest --text "Thank you for staying with me through that." --json
```

### Sandbox Replay Testing
Test behavioral changes against the deterministic fixture without touching live data:

```bash
cd erza-heart-v2
cargo run -p erza-heart -- feed --living crates/erza-heart/fixtures/paris.jsonl verify-run
```

---

## 4. Development & Verification Checklist

Before finishing any code change, run all three checks from `erza-heart-v2/`:

```bash
cd erza-heart-v2

# 1. Full workspace tests (all 4 crates + integration + stress_bench)
cargo test --workspace

# 2. Zero-SQLite VM & MCP feature tests for erza-heart
cargo test -p erza-heart --no-default-features
cargo test -p erza-heart --no-default-features --features mcp
cargo test -p erza-heart --features mcp

# 3. Verify minimal VM binary compiles cleanly (with and without mcp)
cargo build --profile vm -p erza-heart --no-default-features
cargo build --profile vm -p erza-heart --no-default-features --features mcp
```

### Pre-Commit / PR Sanity Checks
- Confirm `git status` does not stage any runtime state (`heart-data/`, `outbox/`, `feed-runs/`, `*.db`, `*.lock`), model weights (`*.onnx`, `*.bin`), audio files (`*.mp3`, large `*.wav`), or `.env`.
- Confirm none of the feeling-content files listed in Section 1 were modified unintentionally.
- Confirm no hardcoded user paths or secrets were introduced.
