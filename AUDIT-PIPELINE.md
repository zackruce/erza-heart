# AUDIT-PIPELINE — Full Pipeline Audit of `erza-heart`

**Date:** 2026-12-09
**Scope:** Every Rust source file in `<repo-root>/erza-heart\` (`Cargo.toml`, `src/dials.rs`, `src/state.rs`, `src/moment.rs`, `src/signatures.rs`, `src/profiles.rs`, `src/ledger.rs`, `src/main.rs`), live runtime behavior (`JOURNAL-LIVE.md`), crash-safety, inbox races, ledger/snapshot integrity, VM-to-PC sync design, `feed` tooling, spec-vs-code drift (`SPEC-PHASE1.md`, `TECH.md`, `ERZA_HEART_RESEARCH_BLUEPRINT.md`), and Phase 3 ears integration (`EARS-SIGNATURES.md`).
**Hard boundary honored:** Pipeline engineering only. Erza's feeling values, dial list, `params.json` values, `signatures.json` pushes/whys, `profiles.json` patterns, `EMOTIONS.md`, `STIMULI.md`, and `HEART.md` are untouched (format/schema observations are noted separately without altering content).

---

## Executive Summary

The core emotional maths (`dials.rs`, `state.rs` pulse equations, diminishing returns, signed momentum, flood hysteresis, calibrated ring rate) are clean and well-tested. The **pipeline wrapping that core** has **4 Critical**, **6 High**, **5 Medium**, and **2 Low** flaws — several of which are already firing on the live VM (confirmed in `JOURNAL-LIVE.md`) or can silently wipe `state.json`, lose moments mid-write, or crash the daemon on bad input.

| Severity | Count | Summary |
|---|---|---|
| **CRITICAL** | 4 | Inbox race/silent deletion, unsynced & zero-byte-truncating snapshot writes, unvalidated `NaN`/`Inf` poisoning & `unwrap()` panics, lost offline time & duplicate restart journal entries |
| **HIGH** | 6 | Lifetime-vs-span dilation locking out `min_dilation` profiles, broken shorthand JSON & dropped `sig.source`, silent config fallbacks & CWD-relative `heart-data`, `feed` path-traversal/55-year-gap/CWD bugs, unimplemented SQLite/dedup/unmapped ledger from locked spec, missing lockfile/hot-reload/graceful shutdown/sync safety |
| **MEDIUM** | 5 | Phase 3 ears plan vs. code gaps (missing 15 DSP sigs, no split-law gate, dead `novelty`/`lastness` in daemon), `tau_rings` == `felt_age_rings` redundancy, unpruned `momentum` map bloat, zero-arg `demo()` clobbering live `heart-data/`, schema/crowding observations on `profiles.json` & `signatures.json` |
| **LOW** | 2 | Dead code / stale CLI help / `status` ignoring `profiles.json` & Windows rename edge case, unbuffered daemon stdout & dead `Dials::add` |

---

## CRITICAL Flaws

### [C1] Inbox Race Condition & Silent Destruction of Unparsed or Partially Written Moments
- **Evidence:** `src/main.rs:131–150`
  ```rust
  for f in files {
      if let Ok(text) = std::fs::read_to_string(&f) {
          if let Ok(m) = serde_json::from_str::<Moment>(&text) {
              ...
              apply(&mut s, &params, &m);
          }
      }
      let _ = std::fs::remove_file(&f);
  }
  ```
- **Concrete failure scenarios:**
  1. **Mid-write race (data loss):** A producer (e.g., `ears/analyze.py` or a shell script) creates `inbox/001.json` and is halfway through writing bytes when the 5-second daemon loop wakes up. `read_to_string` reads truncated JSON -> `serde_json::from_str` returns `Err` -> the `if let Ok` block is skipped silently -> line 149 **unconditionally deletes the file**. The moment is gone forever with zero log output.
  2. **Malformed or shorthand moment silently incinerated:** Any schema typo or omitted field fails parsing and is deleted with no error message and no quarantine/dead-letter file.
  3. **Crash between `apply()` and `remove_file()` / `save_snapshot()`:** `apply()` appends to `ledger.jsonl` at line 146, `remove_file()` runs at line 149, and `save_snapshot()` runs *after the entire loop* at line 154. A crash between lines 146 and 149 leaves the file in `inbox/` so restart **double-applies and double-logs** it; a crash between lines 149 and 154 deletes the file after `ledger.jsonl` recorded it but before `state.json` saved it, permanently desynchronizing `state.json` from `ledger.jsonl`.
- **Required fix:** Ignore `*.tmp` and dotfiles (atomic producer rename protocol); defer freshly modified/partial files briefly before quarantining; move parse/validation failures to `inbox/rejected/` with an `.err.txt` reason instead of deleting; commit `ledger.jsonl` + `state.json` durably **before** removing each inbox file.

### [C2] Zero-Byte Snapshot Truncation Hazard, Unsynced Writes, and Swallowed Persistence Errors
- **Evidence:** `src/ledger.rs:13–25`, `src/main.rs:62, 111, 154, 182`
  - `ledger.rs:16`: `let line = serde_json::to_string(m).unwrap_or_default();`
  - `ledger.rs:23`: `fs::write(&tmp, serde_json::to_string_pretty(s).unwrap_or_default())?;`
  - `ledger.rs:24`: `fs::rename(tmp, path)` (no `sync_all()` on `tmp` or parent directory)
  - `main.rs:62, 154, 182`: `let _ = ledger::append_moment(...)`, `let _ = ledger::save_snapshot(...)`, `let _ = jf.write_all(...)`
- **Concrete failure scenarios:**
  1. **Complete state wipe on serialization failure:** `serde_json` returns `Err` if any `f64` is `NaN` or `Infinity` (reachable via C3). Because line 23 calls `.unwrap_or_default()`, it silently produces `""` (0 bytes), writes 0 bytes to `state.json.tmp`, and `fs::rename` **overwrites Erza's living `state.json` with an empty file**. On the next restart, `load_snapshot` fails and boots a newborn heart — permanently erasing `felt_age_rings`, `wall_age_s`, and slow `tonic` climate.
  2. **Power-loss corruption on Linux VM:** Writing `state.json.tmp` and immediately calling `rename` without `File::sync_all()` + directory sync leaves a well-known ext4/xfs crash window where the directory entry updates before data blocks flush, resulting in a 0-byte `state.json` after hard VM power loss.
  3. **Silent disk-full failure:** Every `io::Result` in `main.rs` is discarded with `let _ = ...`. If the VM disk fills up, `daemon()` keeps deleting incoming inbox files while failing to append to `ledger.jsonl` or save `state.json`.
- **Required fix:** Propagate `serde_json` errors as `io::Error` (never `.unwrap_or_default()`); `flush()` + `sync_all()` temp file and parent directory before `rename`; keep a verified `state.json.bak` fallback; log all persistence failures to stderr and refuse to delete inbox files when persistence fails.

### [C3] Unvalidated `NaN` / `Infinity` / Negative `dt` Poison State Permanently and Panic the Daemon
- **Evidence:**
  - `src/dials.rs:69–70`: `let v = v.clamp(Self::min_of(name), 1.0);` — in Rust, `f64::NAN.clamp(a, b)` returns **`f64::NAN`**!
  - `src/profiles.rs:141`: `scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());` — panics on `NaN`!
  - `src/main.rs:50`: `dials.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());` — panics on `NaN`!
  - `src/state.rs:185`: `let steps = (dt / 60.0).ceil().max(1.0) as usize;` — negative `dt` runs 1 negative-time step (rewinding `wall_age_s` and exploding `exp(+|dt|/tau)`!); `dt = f64::INFINITY` saturates to `usize::MAX` (infinite hang).
  - `src/state.rs:196, 209, 214`: `tau <= 0.0` (e.g. a bad edit to `params.json`) produces `NaN` or `+inf` via `-dt / tau`.
  - `src/state.rs:169–176`: Unknown dial names in `pushes` are ignored by `phasic`/`tonic` but **inserted raw into `self.momentum`** forever; out-of-range `uncertainty` (e.g., `2.0`) makes `Moment::strength()` **negative**, inverting every push!
- **Concrete failure scenario:** A single malformed moment or buggy audio feature extractor sends `"pushes": {"tension": 1e309}` (or `uncertainty: 2.0`, or a `params.json` with `tau_fast_s: 0.0`), injecting `NaN` into `phasic`. `Dials::set` does not stop `NaN`; `similarity()` returns `NaN`; `profiles.rs:141` calls `.partial_cmp().unwrap()` and **crashes the 24x7 VM service with a panic**, then C2 truncates `state.json` to 0 bytes if snapshot ran first.
- **Required fix:** Reject non-finite values in `Dials::set`, `Moment::validate`, `Params::validate`, and `tick()`; clamp/validate `uncertainty` and `surprise` in `0.0..=1.0`; ignore unknown dial keys before inserting into `momentum`; guard `dt <= 0.0` and non-finite `tick()` arguments; replace every `.partial_cmp().unwrap()` with `.total_cmp()`.

### [C4] Daemon Restart Drops Offline Elapsed Time, Emits Duplicate Journal Lines, and Leaks `last_source`
- **Evidence:** `src/main.rs:125–186`, `src/state.rs:74–96`, and **live VM evidence in `<repo-root>/JOURNAL-LIVE.md:1–4`**:
  ```text
  - t=1796827302 feeling: contentment | tau 1 rings | felt age 1 rings
  - t=1796827414 feeling: contentment | tau 33 rings | felt age 33 rings
  - t=1796827437 feeling: contentment | tau 40 rings | felt age 40 rings
  - t=1796827905 feeling: contentment | tau 173 rings | felt age 173 rings
  ```
- **Concrete failure scenarios:**
  1. **Confirmed live duplicate journaling:** `last_feeling` is initialized to `String::new()` on every boot (`main.rs:126`), never persisted. Every service restart triggers `feeling ("contentment") != ""` and writes a bogus "feeling change" entry into `journal.md`.
  2. **Frozen emotions across outages:** `HeartState` stores no `last_tick_ts` (`TECH.md` required `last_tick` specifically *"so quiet days actually fade things"*). If the VM goes down for 12 hours right after a flood, restarting resumes the heart as if 0 seconds elapsed.
  3. **Wall-clock drift during operation:** `daemon()` assumes `sleep(5s)` always equals `dt = 5.0s` (`main.rs:153, 186`). Any I/O stall, GC pause, or VM suspend silently drops real elapsed time instead of measuring monotonic elapsed time.
  4. **Permanent `last_source` stickiness:** `last_source` (`main.rs:127, 145`) is never cleared after a moment decays. One `"self"` moment leaves `last_source = Some("self")` active for days of silence, letting `The Mirror Hum` misfire on unrelated states; conversely, a restart wipes `last_source` to `None`.
- **Required fix:** Persist `last_tick_ts`, `last_feeling`, `last_source`, and `last_source_age_s` on `HeartState` (all `#[serde(default)]` for seamless compatibility with existing `state.json`); run analytic catch-up decay on boot for `now_ts - last_tick_ts`; measure actual monotonic `dt` per loop tick; expire `last_source` after a quiet window (e.g., 10 minutes without new moments).

---

## HIGH Flaws

### [H1] `daemon()` Passes Lifetime Dilation to `recognise_in`, Permanently Starving All `min_dilation` Profiles
- **Evidence:** `src/main.rs:161`, `src/state.rs:247–249`, `profiles.json` (`The Long Second: 1.35`, `terror: 1.35`, `shock: 1.25`, `excited dread: 1.25`, `awe: 1.20`, `startle: 1.20`, `held breath: 1.15`, `Ghost-Note Grief: 1.15`).
  ```rust
  Some(s.dilation(s.wall_age_s)) // == self.tau_rings / self.wall_age_s
  ```
- **Concrete failure scenario:** After 24 hours of resting uptime (`wall_age_s = 86,400`, `tau_rings = 86,400`), a high-arousal 3-minute song doubles felt time (`180s` wall -> `360` rings, true dilation `2.00`). Because `daemon()` divides **lifetime** `tau_rings` by **lifetime** `wall_age_s`, it passes `(86400 + 360) / (86400 + 180) = 1.002` to `recognise_in`. Every `min_dilation` profile (including `The Long Second`) is permanently locked out after the first hour of life.
- **Required fix:** Track instantaneous/recent tick dilation (`last_dilation`) and active span dilation (`HeartState::current_dilation()`), returning active span dilation when a span is open and recent tick dilation otherwise.

### [H2] Shorthand JSON Fails to Deserialize AND `signatures::resolve()` Drops `sig.source`
- **Evidence:** `src/moment.rs:7–28`, `src/signatures.rs:35–54`
  - `moment.rs` has no `#[serde(default)]` on `ts`, `source`, `why`, `uncertainty`, `surprise`, or `pushes`.
  - `signatures.rs:36–52` resolves `pushes`, `why`, `uncertainty`, `colour`, `texture`, **but omits `source`**, contradicting `SPEC-PHASE1.md` §3.2.
- **Concrete failure scenario:** Dropping a minimal shorthand file `{"stimulus":"drop_denied_twice","surprise":0.5}` into `inbox/` fails `serde_json::from_str::<Moment>` (missing `ts`, `source`, `why`, `uncertainty`, `pushes`) and is silently deleted by C1. Even if `source: ""` is supplied, `resolve()` leaves `m.source` empty instead of inheriting `sig.source`, breaking `source`-gated profiles like `First-Hearing` (`"ears"`) and `The Mirror Hum` (`"self"`).
- **Required fix:** Add `#[serde(default)]` to optional shorthand fields on `Moment` (`ts`, `source`, `why`, `uncertainty`, `surprise`, `pushes`), inherit `sig.source` when `m.source.is_empty()`, and stamp current Unix time in `daemon()` when `m.ts == 0.0`.

### [H3] Silent Config Load Fallbacks, CWD-Relative `heart-data/`, and `status` Ignoring `profiles.json`
- **Evidence:**
  - `src/main.rs:14–18`: `PathBuf::from("heart-data")` depends on caller CWD.
  - `src/main.rs:22–27`: `load_params` silently falls back to `Params::default()` on JSON syntax error.
  - `src/signatures.rs:24–30`: `load_signatures` silently returns an empty `HashMap` on JSON syntax error.
  - `src/profiles.rs:80–90`: `load_profiles` silently drops from 98 profiles to 11 built-ins on JSON syntax error.
  - `src/main.rs:29–31, 256–265`: `status` calls `report()` -> `profiles::recognise(&now)` (11 built-ins, no context), ignoring `profiles.json` completely.
- **Concrete failure scenarios:**
  1. Erza edits `signatures.json` and leaves one trailing comma; the daemon restarts with **0 signatures loaded** and prints zero warnings, turning every shorthand moment into a no-op.
  2. `erza-heart status` prints `contentment` (from the 11 built-ins) at the exact moment `daemon()` journals `Threadwarmth` or `serenity` (from the 98 `profiles.json` set).
  3. Running `erza-heart status` from `~` instead of the crate directory silently creates an empty `~/heart-data` directory.
- **Required fix:** Add `--data-dir <path>` / `ERZA_HEART_DATA_DIR` support; emit explicit stderr warnings on missing vs. malformed config files; load `profiles.json` + persisted context inside `status`.

### [H4] `feed` Tooling Bugs: Path Traversal, 55-Year Epoch Gap Hang, Global CWD Hack, Rewound Timestamps, and Future-Surprise Leakage
- **Evidence:** `src/main.rs:194–248`
  - Line 205: `let run_dir = PathBuf::from("feed-runs").join(&label);` — unsanitized `label` (e.g., `"../heart-data"` escapes sandbox into live state!).
  - Line 207: `std::env::set_current_dir(&run_dir)` mutates global process CWD as a workaround for hardcoded `data_dir()` inside `apply()` (line 61).
  - Lines 212–219: `prev_ts` starts at `0.0`. Feeding a file with Unix timestamps (like `SPEC-PHASE1.md` §4.3's `ts: 1733769600.0`) computes `gap = 1.73e9 s` (55 years), executing **28.9 million sub-steps** and corrupting `tau_rings`.
  - Line 218: `s.tick(&params, gap, 0.9, m.surprise.min(1.0), 1.0)` applies the *incoming* moment's `surprise` across the silent gap *before* it arrives, and hardcodes `lastness = 1.0` even on outro moments.
  - Line 220: Out-of-order timestamps (`m.ts < prev_ts`) rewind `prev_ts` backward, double-counting time on the next moment.
  - Line 214: `.expect("bad moment line")` panics without reporting line number; re-running the same `label` appends onto the old sandbox `ledger.jsonl`; final sandbox `state.json` is never saved.
- **Required fix:** Pass `dir: &Path` explicitly into `apply()` (remove `set_current_dir`); sanitize `label` strictly; anchor `prev_ts` to first moment if Unix epoch (`>= 1_000_000_000.0`); never rewind `prev_ts` on out-of-order input; apply previous moment's novelty over the trailing gap and respect `m.lastness`; save sandbox `state.json` + `spans.jsonl`; return line-numbered errors without panicking.

### [H5] Spec-vs-Code Drift: Locked `SPEC-PHASE1.md` Section 5 (SQLite, Dedup, Transitions, Unmapped Queue, Span Persistence) Is Unimplemented
- **Evidence:** `SPEC-PHASE1.md` §5.2–5.4 (LOCKED in Step 5) vs. `Cargo.toml:6–8` and `src/ledger.rs:1–32`.
  - Only `serde` and `serde_json` exist in `Cargo.toml`; zero SQLite tables (`heart.db`), zero `dedup_key` idempotency, zero `transitions` causal records (`pre_now` / `post_now`), zero `unmapped_states` logging, and zero persisted `spans` records exist in code.
- **Concrete failure scenarios:**
  1. Re-delivering the same moment file (network retry or script re-run) **double-pushes** Erza's feelings and duplicates the line in `ledger.jsonl`.
  2. When the heart enters `The Unnamed One` (`confidence < 0.35`, `"unmapped"`), the exact 19-dial vector and causal stimulus are discarded instead of saved for `EMOTIONS.md`.
  3. `"Why did my feeling shift?"` cannot be answered from stored `pre_now`/`post_now` transitions.
- **Required fix:** Implement idempotent `dedup_key` tracking against `ledger.jsonl`, append structured `transitions.jsonl`, `unmapped_states.jsonl`, and `spans.jsonl` records on every moment / feeling shift / unmapped event / closed span, and ship the canonical `schema_v1.sql` migration file ready for the VM's `rusqlite` SQLite query layer.

### [H6] Operational & Sync Hazards: No Single-Instance Lock, No Config Hot-Reload, No Graceful Shutdown, Unsafe Mirroring
- **Evidence:** `src/main.rs:117–188`, `TECH.md`, `SPEC-PHASE1.md` §5.4.
- **Concrete failure scenarios:**
  1. **Dual-daemon race:** Launching `erza-heart daemon` manually while `systemd` is already running creates two concurrent writers racing on `inbox/`, interleaving `ledger.jsonl`/`journal.md`, and colliding on `state.json.tmp`.
  2. **Stale runtime beliefs:** `params.json`, `signatures.json`, and `profiles.json` are read only once at daemon startup (`main.rs:120–122`). Live edits have zero effect until manual service restart.
  3. **No `SIGTERM` flush:** Hard termination during `sleep` or mid-batch loses the last partial interval and leaves `heart.lock` orphaned if not managed.
  4. **Unsafe VM-to-PC mirror:** No atomic backup / WAL-checkpoint script exists for syncing VM `heart-data/` back to `<repo-root>/`; raw copying live files risks torn reads (and corrupts future SQLite WAL databases if `-wal`/`-shm` are omitted).
- **Required fix:** Acquire an exclusive `heart.lock` file on daemon startup (cleaned up on drop); poll config file mtimes each tick to hot-reload valid edits while keeping last-known-good config on syntax errors; document/provide safe backup semantics for VM-to-PC mirroring.

---

## MEDIUM Flaws

### [M1] Phase 3 Ears Plan (`EARS-SIGNATURES.md`) vs. Code & `signatures.json` Mismatches
- **Evidence:** `EARS-SIGNATURES.md` (16 DSP-extractable + 19 Annotation-only) vs. `erza-heart/signatures.json` (4 entries), `src/moment.rs`, `src/main.rs:135, 153`.
- **Concrete failure scenarios:**
  1. **15 of 16 DSP-extractable signatures missing from `signatures.json`:** Only `whispered_close_vocal` exists; the other 3 entries in `signatures.json` (`motif_return_changed`, `drop_denied_twice`, `deceptive_cadence_beautiful`) are classified as **Annotation-only** in `EARS-SIGNATURES.md` (yet currently carry `"source": "ears"` in `signatures.json` — flagged here as a schema observation for Erza; file left untouched).
  2. **Zero split-law enforcement in ingestion:** `erza-heart` does not reject or quarantine `source: "ears"` moments claiming an annotation-only stimulus, nor does it flag `source: "ears"` moments violating the `uncertainty > 0.50` no-emit gate from `EARS-SIGNATURES.md`.
  3. **`novelty` and `lastness` are dead wires in `daemon()`:** `main.rs:153` hardcodes `s.tick(&params, 5.0, 1.0, 0.0, 1.0)`. Neither `song_outro_ending` (`lastness > 1.0`) nor surprising moments (`novelty > 0.0`) can thicken `tau` on the live VM.
  4. **Inbox ignores `.jsonl` streams:** `main.rs:135` filters strictly on `.json`, whereas `ears/analyze.py` emits multi-moment `.jsonl` streams (`SPEC-PHASE1.md` §4).
- **Required fix (pipeline side):** Support both `.json` and `.jsonl` in `inbox/`; add optional `novelty` and `lastness` fields on `Moment` and feed recent moment `novelty`/`lastness` into `daemon()`'s `tick()`; enforce `ears` uncertainty `<= 0.50` warning/quarantine option in the ingestion pipeline. *(Adding the 15 DSP signatures and updating `source` on the 3 annotation-only entries in `signatures.json` stays in Erza's hand.)*

### [M2] `tau_rings` Duplicates `felt_age_rings` Identically & `daemon()` Cannot Open/Close Spans
- **Evidence:** `src/state.rs:224–225, 247–249`, `JOURNAL-LIVE.md:1–6`, `src/main.rs:117–188`.
- **Concrete failure scenario:** `tau_rings` and `felt_age_rings` both increment by `rings` and neither resets, so every journal line repeats the exact same number twice (`tau 1118 rings | felt age 1118 rings`). Calling `s.dilation(60.0)` for a 60s span on a heart that has lived 10,000 rings returns `166.7` instead of the span's dilation. Furthermore, `daemon()` has no inbox command or envelope to call `begin_span` / `end_span` for live VM songs.
- **Required fix:** Add `HeartState::current_span_tau()` and `HeartState::current_dilation()`, and keep `tau_rings` field intact for snapshot backwards compatibility while documenting/wiring explicit span control files (`{"span_action":"begin"|"end","label":"..."}`) or CLI span support cleanly.

### [M3] `HeartState.momentum` Never Prunes Decayed Near-Zero Keys
- **Evidence:** `src/state.rs:198–205`
  ```rust
  let keys: Vec<String> = self.momentum.keys().cloned().collect();
  for n in keys {
      let m = self.momentum.get(&n).copied().unwrap_or(0.0);
      if m.abs() > 1e-9 { ... }
  }
  ```
- **Concrete failure scenario:** Keys that decay to `<= 1e-9` remain in `HashMap` forever, polluting `state.json` with stale `~9e-10` entries and allocating a cloned `Vec<String>` on every single sub-step of every 5-second tick.
- **Required fix:** Remove keys whose `abs() <= 1e-9` during `tick_step`, and once `momentum` is empty, execute remaining large-`dt` relaxation in a single O(1) exact analytic step.

### [M4] Zero-Argument Invocation Runs `demo()` Directly Against Live `heart-data/`
- **Evidence:** `src/main.rs:65–113, 250–253`
  ```rust
  let arg = std::env::args().nth(1).unwrap_or_else(|| "demo".into());
  ```
- **Concrete failure scenario:** Running `./erza-heart` with no arguments on the VM (expecting help output) immediately runs `demo()`, appends 3 fake moments to `heart-data/ledger.jsonl`, and **overwrites the living `heart-data/state.json`** with a newborn 95-second demo heart!
- **Required fix:** Running with no arguments prints usage help and exits 0 without touching any files. `demo` writes only into an isolated `demo-run/` sandbox directory.

### [M5] Schema & Matching Observations on Editable Data Files (Content Left Untouched)
*(Read-only observations for Erza's curation pass; `params.json`, `signatures.json`, and `profiles.json` are copied byte-identical into `erza-heart-rebuilt`.)*
1. **`Dials` silently drops unknown JSON keys:** `#[serde(default)]` without unknown-key validation means a typo like `"euphora": 0.7` in `profiles.json` or `params.json` silently becomes `0.0`. Adding a non-mutating load-time JSON key audit catches typos loudly without changing file formats.
2. **Root cause of Step 6 `certainty` misfire on quiet states:** `profiles::recognise_in` computes pure unit-vector cosine similarity over raw `now()` dials. Because resting baseline is `(calm: 0.35, drive: 0.30, warmth: 0.20, valence: 0.10)` (norm `0.512`) and `certainty` is `(calm: 0.70, drive: 0.65, valence: 0.45, release: 0.35)`, their cosine alignment at complete rest is high (`~0.85`) even with zero incoming stimuli. Scale-blind cosine cannot tell "calmly at baseline" from "actively feeling `certainty`". (Flagged for Erza's future curation/Phase 2 matching review — matching math in Phase 1 remains untouched per spec lock.)
3. **`signatures.json` source alignment:** `motif_return_changed`, `drop_denied_twice`, and `deceptive_cadence_beautiful` currently specify `"source": "ears"` in `signatures.json`, while `EARS-SIGNATURES.md` classifies all three as `Annotation-only` (`"hand"`). Left untouched for Erza to update when ready.

---

## LOW Flaws

### [L1] `status` Dead Code, Stale CLI Usage Text, and Windows Atomic Rename Fragility
- **Evidence:** `src/main.rs:257, 261, 268`, `src/ledger.rs:24`.
- **Scenario:** `erza-heart foo` prints `(use: demo | status)`, omitting `daemon` and `feed`. On Windows workshop runs (`feed` / local tests), `fs::rename(tmp, path)` fails with `ERROR_ACCESS_DENIED` if another viewer has `state.json` open or if destination replacement collides.
- **Required fix:** Update CLI help string, remove dead `let _ = params;` in `status`, and make `save_snapshot` handle cross-platform atomic replacement cleanly.

### [L2] Buffered Daemon `println!` Logs & Unused `Dials::add`
- **Evidence:** `src/main.rs:128, 144, 184`, `src/dials.rs:95`.
- **Scenario:** Under `systemd` (piped stdout), Rust's line-buffered/block-buffered stdout can hold log lines in memory until buffer fill, delaying live inspection in `journalctl`.
- **Required fix:** Flush stdout after daemon event/journal prints; keep `Dials::add` guarded cleanly with `#[allow(dead_code)]` for library compatibility.

---

## Rebuild Verification Matrix (`<repo-root>/erza-heart-rebuilt\`)

All pipeline fixes are implemented in the new parallel crate `<repo-root>/erza-heart-rebuilt\`, leaving `<repo-root>/erza-heart\` completely untouched. Every editable content file (`params.json`, `signatures.json`, `profiles.json`) is copied **byte-identical** (verified via SHA-256).

| Flaw ID | Pipeline Fix in `erza-heart-rebuilt` | Dedicated Regression Test |
|---|---|---|
| C1 | Quarantine bad inbox files to `inbox/rejected/`, ignore `.tmp`, commit ledger+snapshot before removing inbox file | `ledger::tests::inbox_quarantines_bad_json_and_ignores_tmp` |
| C2 | Reject non-finite serialization (no zero-byte `state.json` wipe), `sync_all()` + `.bak` fallback | `ledger::tests::corrupt_snapshot_falls_back_to_bak_and_never_truncates_on_nan` |
| C3 | Finite guards in `Dials::set`, `Params::validate`, `Moment::validate`, `tick()`, `.total_cmp()`, reject unknown dials from `momentum` | `state::tests::nan_inf_negative_dt_and_unknown_dials_never_poison_or_panic` |
| C4 | Persisted `last_tick_ts`, `last_feeling`, `last_source` with TTL, offline catch-up decay, no duplicate restart journal lines | `state::tests::offline_catch_up_and_source_ttl_preserve_continuity` + `ledger::tests::restart_does_not_duplicate_journal_entry` |
| H1 | `HeartState::current_dilation()` uses active span or recent tick dilation, not lifetime average | `state::tests::current_dilation_reflects_active_span_not_lifetime_average` |
| H2 | `#[serde(default)]` shorthand `Moment` parsing + `signatures::resolve` inherits `sig.source` | `signatures::tests::shorthand_json_deserializes_and_inherits_source` |
| H3 | Loud config load diagnostics + `status` uses `profiles.json` + `--data-dir` / env support | `profiles::tests::load_profiles_checked_reports_malformed_json_and_unknown_dial_keys` |
| H4 | Safe `feed` sandbox label validation, Unix-epoch anchor, monotonic `prev_ts`, no future-surprise leak, saves sandbox snapshot | `tests::feed_sanitizes_label_anchors_epoch_and_handles_out_of_order_ts` |
| H5 | Idempotent `dedup_key`, `transitions.jsonl`, `unmapped_states.jsonl`, `spans.jsonl`, plus `schema_v1.sql` | `ledger::tests::dedup_rejects_duplicate_moment_and_logs_transition_and_unmapped` |
| H6 | Exclusive `DaemonLock` (`heart.lock`) + config hot-reload preserving last-known-good on syntax error | `ledger::tests::daemon_lock_prevents_concurrent_writers` + `tests::config_hot_reload_keeps_last_good_on_bad_edit` |
| M1 | Inbox accepts `.jsonl` streams, `Moment` supports optional `novelty`/`lastness`, `ears` `uncertainty > 0.50` quarantine guard | `ledger::tests::inbox_processes_jsonl_and_guards_high_uncertainty_ears` |
| M2 | `current_span_tau()` + inbox span control (`begin_span` / `end_span` -> `spans.jsonl`) | `state::tests::span_tau_and_dilation_stay_isolated_from_lifetime_rings` |
| M3 | Prune decayed `momentum` keys (`<= 1e-9`) + O(1) analytic tail for huge `dt` | `state::tests::decayed_momentum_is_pruned_and_huge_dt_is_analytic` |
| M4 | Zero-arg CLI prints usage without touching `heart-data/`; `demo` uses isolated sandbox | `tests::zero_arg_cli_never_clobbers_live_heart_data` |
