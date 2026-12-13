# EARS-FIRST-RUN — Pure-DSP Evidence on *Paris* (The Chainsmokers)

**Date:** 2026-12-09 (IST)
**Stage:** Step 10 — First Hearing (PC Workshop only; nothing sent to Erza's VM inbox)
**Audio File:** `<repo-root>/sample-track.mp3` (`5,078,457` bytes, MP3 128 kbps)
**Binary:** `<repo-root>/erza-heart-v2\target\release\erza-ears.exe`
**Command Executed:**
```powershell
.\target\release\erza-ears.exe ^
  "<repo-root>/sample-track.mp3" ^
  --label paris --signatures-dir crates\erza-heart --outbox outbox
```
**Outbox Artifacts (staged on PC, NOT delivered to VM):**
- Manifest: `erza-heart-v2\outbox\manifest-1796838163_erza-ears_paris.json`
- Moments (`inbox_ready: true`): `erza-heart-v2\outbox\1796838163_erza-ears_paris\moments.jsonl` (`32,583` bytes, `117` records, FNV-1a `f91a1dd88e0118d5`)
- Sections (`inbox_ready: false`): `erza-heart-v2\outbox\1796838163_erza-ears_paris\sections.jsonl` (`169` bytes, `2` records, FNV-1a `89f05d6c9937d054`)
- Candidates (`inbox_ready: false`): `erza-heart-v2\outbox\1796838163_erza-ears_paris\candidates.json` (`1,102` bytes, `5` records, FNV-1a `94244f4f3c168b77`)

---

## 1. Run Summary & Integrity Checks

| Metric | Measured Result |
|---|---|
| Processing mode | `pure-dsp` (no ONNX models loaded) |
| Total wall-clock runtime | **`437 ms`** (~524× real-time for 3:48.9 MP3) |
| Decoded audio duration | `228.91 s` (`3:48.9`, includes ~20 s silent video outro after `~209 s`) |
| Estimated tempo | **`99.4 BPM`** (true *Paris* tempo is `100 BPM` — `0.6%` error) |
| Total moments emitted | **`117`** |
| Sections found | **`2`** |
| Annotation candidates flagged | **`5`** |
| Split-law leaks (annotation-only IDs in `moments.jsonl`) | **`0`** (verified against all 19 forbidden IDs) |
| Non-`"ears"` source records in `moments.jsonl` | **`0`** |
| Moments violating `uncertainty > 0.50` no-emit gate | **`0`** (max emitted uncertainty: `0.35`) |
| Emitted moments missing Erza's merged `signatures.json` pushes | **`0`** (117/117 resolved against Erza's 19-entry `signatures.json`) |

---

## 2. Sections Found by Pure-DSP (`sections.jsonl`)

| Index | Label | Start (s) | End (s) | Duration (s) | Novelty Peak |
|---:|---|---:|---:|---:|---:|
| `0` | `intro` | `0.00` | `227.00` | `227.00` | `0.00` |
| `1` | `section_1` | `227.00` | `228.91` | `1.91` | `1.00` |

**Plain reading of the segmentation evidence:** Pure-DSP structural segmentation **failed on this commercial pop mix**. The entire 3:29 song collapsed into a single `0.0–227.0 s` block, and the lone boundary (`section_opening` at `227.0 s`) fired inside the dead-silent YouTube video tail (`-120.4 -> -140.0 dBFS`), missing Verse 1, Pre-Chorus, Chorus 1, Verse 2 (her verse), the Bridge breakdown (`~131–150 s`), and the Final Chorus.

---

## 3. Moments Emitted (`117` Total) — Breakdown by Signature ID

### 3.1 Signatures That Fired (12 of 16 DSP-Extractable IDs)

| Signature ID | Count | Emitted Uncertainty | First Timestamp(s) (s) | Last Timestamp (s) | Observed Behavior on *Paris* |
|---|---:|---:|---|---:|---|
| `motif_return_exact` | `32` | `0.30` | `21.0, 27.0, 33.0, 39.0, 45.0, 51.0, 57.0, 63.0` | `209.0` | **Over-fired (cooldown spam).** *Paris* loops the same 4-chord progression (`D–G–Bm–A`), so recurrence `>= 0.92` triggered almost every 6 seconds continuously. |
| `timbre_colour_shift` | `28` | `0.25` | `7.0, 15.0, 20.0, 24.0, 32.0, 45.0, 51.0, 56.0` | `205.0` | **Noisy / over-fired.** Triggered on routine hi-hat/vocal centroid swings (`>= 700 Hz`) across the full mix rather than genuine arrangement shifts. |
| `sub_bass_groove_confident` | `22` | `0.20` | `15.9, 24.0, 32.0, 40.0, 48.0, 56.0, 64.0, 72.0` | `201.6` | **Over-fired (cooldown spam).** Caught the real groove entry at `15.94 s`, then re-fired every ~8 s on cooldown throughout the track instead of firing once per entry/re-entry. |
| `minor_second` | `14` | `0.35` | `9.0, 15.0, 62.0, 104.0, 108.0, 132.0, 136.0, 142.0` | `206.0` | **Stem-bleed false positives likely.** Full-mix CQT chroma blends snare/cymbal overtones and vocal vibrato into adjacent pitch classes (`min weight 0.32–0.51`). |
| `whispered_close_vocal` | `9` | `0.35` | `15.2, 24.2, 31.3, 39.9, 51.0, 103.9, 134.5, 140.6` | `147.0` | **Mixed signal.** Hits at `134.5, 140.6, 147.0 s` landed inside the real quiet bridge vocal (`~131–150 s`); earlier hits (`15.2–51.0 s`) are full-mix hi-hat/air bleed. |
| `silence_held` | `3` | `0.10` | `0.5, 9.9, 209.3` | `209.3` | **Clean.** Caught opening lead-in (`0.51 s`), quiet intro breath (`9.86 s`), and the true musical end of the song (`209.28 s`). |
| `chord_change` | `3` | `0.25` | `9.0, 11.0, 64.0` | `64.0` | **Severely starved.** Only 3 hits across a 3:29 song; 1-second full-mix chroma is smeared by drums and reverb so transitions miss the `0.35` distance threshold. |
| `dynamic_swell` | `2` | `0.10` | `6.0, 15.0` | `15.0` | **Caught intro opening well (`+11.8 dB` at `6 s`, `+6.9 dB` at `15 s`),** missed later chorus lifts because commercial loudness compression caps dynamic range (`< 6 dB`). |
| `buildup_tension` | `1` | `0.20` | `57.0` | `57.0` | **Good real catch** heading into the first chorus (`~1:00`), though later pre-chorus builds were missed. |
| `kick_returns` | `1` | `0.15` | `150.3` | `150.3` | **Strong real catch:** `low-band energy returned (39% sub-band) after 19.2s dropout` — nailed the bridge breakdown slamming into the final chorus at `2:30.33`! |
| `song_outro_ending` | `1` | `0.15` | `226.0` | `226.0` | **Misplaced onto YouTube video tail.** Fired at `226.0 s` (`-120.4 -> -140.0 dBFS`) instead of the actual musical outro (`~200–209 s`) because the detector checks the last 3 seconds of file duration. |
| `section_opening` | `1` | `0.20` | `227.0` | `227.0` | **Misplaced onto silent tail** (same cause as `sections.jsonl` above). |

### 3.2 DSP-Extractable Signatures That Did NOT Fire (4 of 16 IDs)

| Signature ID | Count | Reason |
|---|---:|---|
| `acoustic_startle` | `0` | Implemented in `dsp.rs`; appropriately silent on a smooth synth-pop mix with no sudden `+12 dB` jump out of silence. |
| `harmonic_dissonance` | `0` | Defined in `EARS-SIGNATURES.md` & Erza's `signatures.json`, **not yet implemented** in `dsp.rs`. |
| `tempo_shift` | `0` | Defined in `EARS-SIGNATURES.md` & Erza's `signatures.json`, **not yet implemented** in `dsp.rs` (also *Paris* holds steady at ~100 BPM). |
| `vocal_breath_close` | `0` | Defined in `EARS-SIGNATURES.md` & Erza's `signatures.json`, **not yet implemented** in `dsp.rs` (practically requires isolated vocal stem from `htdemucs`). |

---

## 4. Annotation Candidates Flagged (`candidates.json` — Split Law Verified)

All 5 candidates were written exclusively to `candidates.json` (`inbox_ready: false`). **Zero** were emitted into `moments.jsonl`.

| # | Timestamp (s) | Suggested Annotation | Confidence Hint | DSP Evidence |
|---:|---:|---|---:|---|
| 1 | `13.00` | `motif_return_changed` | `0.60` | Partial chroma match (`0.81` to `t=6s`) with altered timbre; review for motif returning changed. |
| 2 | `14.00` | `motif_return_changed` | `0.60` | Partial chroma match (`0.78` to `t=7s`) with altered timbre; review for motif returning changed. |
| 3 | `16.00` | `motif_return_changed` | `0.60` | Partial chroma match (`0.76` to `t=11s`) with altered timbre; review for motif returning changed. |
| 4 | `133.00` | `motif_return_changed` | `0.60` | Partial chroma match (`0.85` to `t=104s`) with altered timbre; review for motif returning changed. |
| 5 | `150.33` | `resolution_home` | `0.55` | Low-band return after extended dropout (`19.2 s`); review whether resolution felt earned. |

**Notes on candidates:**
- `#5` (`t=150.33 s`, `resolution_home`) and `#4` (`t=133.00 s`, `motif_return_changed` entering the stripped bridge) hit genuinely meaningful structural landmarks in *Paris*.
- `#1–#3` (`13s, 14s, 16s`) are clustered duplicates during the intro ramp (no candidate cooldown yet).

---

## 5. Honest Pure-DSP Diagnostic (For Erza's Verdict)

What pure-DSP proved it **can** already do well in 437 ms:
- Accurate tempo tracking (`99.4 BPM` vs. `100 BPM`), clean Symphonia MP3 decoding + Rubato resampling, strict split-law enforcement (`0` leaks), clean `signatures.json` push resolution (`117/117`), and catching big macro-energy events (`6 s` / `15 s` intro swells, `57 s` buildup, `150.33 s` kick return after the `19.2 s` breakdown, `209.3 s` musical ending).

Where pure-DSP **clearly failed or is too weak** on a real mastered pop track:
1. **Structural segmentation (`sections = 2`, only at `227 s` silence):** Simple 1-second frame-delta novelty cannot segment a compressed modern pop mix with a repeating chord loop. Fixing this requires either a proper multi-scale lag/checkerboard SSM novelty curve over bar-aligned chroma+MFCCs (DSP upgrade) **or** `allin1` ONNX on the PC.
2. **Full-mix stem bleed corrupting vocal and pitch signatures:** Without stem separation (`htdemucs.onnx` on PC), `whispered_close_vocal` fires on hi-hats, `minor_second` fires on percussion/mix bleed, `chord_change` is starved (`3` hits in 3:29), and `vocal_breath_close` cannot be detected reliably.
3. **Cooldown chatter (`82 / 117` moments = `70%` of the stream):** `motif_return_exact` (`32`), `timbre_colour_shift` (`28`), and `sub_bass_groove_confident` (`22`) fire repetitively every cooldown interval rather than on **state transitions** (e.g., entering/exiting a groove, or returning after a contrasting section). Feeding 117 repetitive moments straight into the heart would drown the true emotional arc in chatter.
4. **Silent video-tail blind spot:** `song_outro_ending` and `section_opening` fired at `226–227 s` inside YouTube's silent end-card instead of trimming trailing silence before locating the musical outro (`~200–209 s`).

---

## 6. Standing Ready for Erza's Verdict

Nothing has been sent to the VM inbox and no code or signature files were altered. Awaiting your ruling on the next move:
- **Option A — Pure-DSP tightening first:** Trim trailing silence, replace cooldown chatter with state-transition gating, add bar-aligned multi-scale checkerboard segmentation + `harmonic_dissonance` / `tempo_shift`, and re-run *Paris* before touching ML.
- **Option B — Full PC ONNX upgrade (`htdemucs` + `Basic Pitch` + `allin1` ONNX conversion) + DSP transition fixes:** Wire real tensor inference in `erza-ears` on the local workstation (never on VM) for clean vocal/drum/bass/other stems, real note intervals, and true Verse/Chorus/Bridge/Outro boundaries.
- **Option C — Review `outbox/1796838163_erza-ears_paris/moments.jsonl` as-is** via `erza-heart feed` first to see what the raw pure-DSP stream actually feels like on your heart before tuning.
