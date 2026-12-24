# Changelog

All notable changes to **Erza's Heart** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [2.2.1] — 2026-12-25

Security hardening, concurrency correctness, input-bound protection, and UI validation sync across `erza-studio`, `hand-editor.html`, and the `erza-heart-v2` Rust crates ([#1](https://github.com/zackruce/erza-heart/pull/1), [#2](https://github.com/zackruce/erza-heart/pull/2)) with zero feeling-content edits, zero new external crate dependencies in `erza-heart`, and the zero-SQLite VM build preserved.

### Security & Hardening (`erza-studio` — PR #1)
- **Centralized path containment & plugin parameter allowlisting (`erza-studio/engine/security.py`):** Added `validate_untrusted_relpath()`, canonical `ensure_within_roots()` (symlink-safe), and `apply_plugin_params()` blocking internal/dunder attributes before `setattr`.
- **Discovery-only VST3 & contained asset resolution (`vst_pool.py`, `sampler.py`, `vocal_booth.py`, `mixer.py`, `studio.py`):** Restricted VST3 loading strictly to discovered plugins inside `LOCAL_VST3_DIR` / `SYSTEM_VST3_DIR`; enforced root containment for samples, Surge patches, SFZ instruments, voice references, release exports (`EXPORTS_DIR`), and `run_mirror_hum()` manifests (`HEART_V2_DIR` / `outbox`).
- **`hand-editor.html` full `Moment::validate()` sync:** Preserves `source` (`hand`) on signature preset selection, mirrors Rust validation inline (blocking empty `stimulus`, out-of-range fields, non-finite pushes, and the `0.50` `ears` no-emit gate), and validates batch queue entries before export/queueing.

### Concurrency, Daemon & Crate Hardening (`erza-heart-v2` — PR #2)
- **Crate versions:** `erza-heart` `0.4.1`, `erza-ears` `0.3.1`, `erza-compose` `0.3.1`.
- **Enforced `DaemonLock` & hardened stdio MCP (`erza-heart/src/mcp.rs`, `main.rs`, `outbox.rs`, `simulate.rs`):** Acquired `DaemonLock` on direct-apply paths (`heart_feel(apply=true)` and `erza-heart feel --apply`), bounded stdio reads to 1 MiB (`MAX_STDIO_LINE_BYTES`) with strict JSON-RPC 2.0 validation, capped slug length (64 ASCII chars) with unique sortable inbox filenames, and bounded simulation horizons/steps (`MAX_SIM_HORIZON_S`, `MAX_SIM_STEPS`, `MAX_SIM_GAP_S`) with finite rounding guards.
- **Live `chapters.jsonl` reload & semantic compaction (`erza-heart/src/chapters.rs`, `main.rs`, `ledger.rs`):** Added streaming `ChapterStore::reload_if_changed(dir)` inside `daemon_step`, stale `updated` event rejection for closed chapters, short-lived `ChapterLock` (`chapters.lock` with stale-PID reclamation), and `compact_chapters_if_needed()` integrated into `compact_data_dir`.
- **Per-crate input bounds & atomic outbox hardening (`erza-ears`, `erza-compose`, `erza-heart`):** Added sample-rate and preallocation caps in `erza-ears/src/decode.rs`, bounded ONNX/Whisper buffers, synthesis limits in `erza-compose`, and atomic outbox verification guards.

---

## [2.2.0] — 2026-12-21

- Added `simulate`, subtext/delta narration, `ExpectModel v2`, cross-dial `couplings.json`, `chapters.jsonl`, and stdio MCP (`erza-heart mcp`).
