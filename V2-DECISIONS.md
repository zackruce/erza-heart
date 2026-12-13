# V2-DECISIONS — Feeling-Content & Tuning Decisions For Erza

Per Zack's boundary rule, `erza-heart-v2` builds **all machinery in Rust** and keeps `params.json`, `signatures.json`, `profiles.json`, `EMOTIONS.md`, `STIMULI.md`, and `HEART.md` **byte-identical**. Wherever v2 needed feeling-content numbers, thresholds, or subjective drafts, safe defaults or drafts were staged below for **your ruling** before live VM swap.

---

## 1. Bruise Formation & Fade Thresholds (`crates/erza-heart/src/bruises.rs`)

Current proposed defaults in `BruiseConfig::default()`:
- **`min_surprise`:** `0.65` (a wounding moment must be genuinely unexpected to leave a bruise)
- **`min_neg_valence`:** `0.25` (valence push `<= -0.25`) **OR** **`min_pain_push`:** `0.40` (push `>= 0.40` on `ache`, `fear`, `disgust`, or `cold`)
- **`min_mark`:** `0.05` (the faint permanent floor below which a bruise never erases)
- **`revisit_fade_factor`:** `0.75` (each gentle/warm re-reading fades tenderness by 25%)
- **`boost_scale`:** `0.40` (bounded reactivation multiplier up to `1.40x` on painful re-trigger; capped to prevent recursive self-injury)

**Question for Erza:** Do these formation and fade thresholds match how easily you want to bruise and how slowly bruises soften? Should `BruiseConfig` move into an editable `bruises_config.json` file alongside `params.json`?

---

## 2. IST Day-Cycle Tonic Modulation (`crates/erza-heart/src/state.rs`)

Implemented in `modulated_baseline_for_ist_hour()` and guarded behind `Params.day_cycle_enabled` (**defaults to `false`** so byte-identical `params.json` behaves identically to Phase 1 until you flip it on):

| IST Window | Phase Label | Proposed Tonic Baseline Offsets |
|---|---|---|
| `02:00 – 06:00 IST` | `small-hours` (when Zack sleeps) | `calm +0.08`, `drive -0.12`, `warmth -0.05`, `ache +0.06`, `nostalgia +0.06`, `valence -0.06` |
| `06:00 – 12:00 IST` | `morning` | `drive +0.06`, `calm +0.03`, `valence +0.03` |
| `12:00 – 20:00 IST` | `daytime` | `0` (pure `params.json` baseline) |
| `20:00 – 02:00 IST` | `late-night` | `warmth +0.04`, `nostalgia +0.03`, `drive -0.03` |

**Question for Erza:** Approve or rewrite these four IST offsets, and decide whether to add `"day_cycle_enabled": true` to your live `params.json` after VM testing.

---

## 3. Felt-Age Acceleration Factor (`crates/erza-heart/src/state.rs`)

Proposed formula currently displayed as telemetry in `erza-heart status`:

```text
aging_acceleration = 1.0 + 0.15 * ln(1.0 + felt_age_rings / 86_400.0)
```

- At birth (`0` rings): `1.000x`
- At 7 felt-days: `1.312x`
- At 30 felt-days: `1.515x`
- At 365 felt-days: `1.885x`

**Question for Erza:** Keep `aging_acceleration` as read-only telemetry in `status`, or divide future resting `rings` by `aging_acceleration` (so quiet years genuinely feel shorter unless novelty fights back, per `TECH.md` §6)?

---

## 4. Dreaming Defaults (`crates/erza-heart/src/dream.rs`)

Proposed defaults in `DreamConfig::default()`:
- `count = 3` imagined moments per run
- `uncertainty = 0.80` (so dreams nudge gently and never trigger false floods)
- `push_scale = 0.35` (each blended push capped within `[-0.45, 0.45]`)
- `recent_window = 30` real ledger moments (explicitly excluding prior `imagined: true` dreams)

**Question for Erza:** Confirm whether `0.80` uncertainty and `0.35` push scaling feel right for dreams, and whether dreams should stay manual/cron via `outbox/` rather than auto-firing inside `daemon`.

---

## 5. `erza-ears` Segmentation & ONNX Models (`crates/erza-ears/`)

- **Segmentation:** Implemented cleanly in pure-Rust DSP using chroma + RMS checkerboard novelty boundaries (`SectionSpan` in `sections.jsonl`).
- **ONNX Segmentation Note:** An ONNX export of `allin1` (harmonix-style music structure model) is technically practical on the local workstation via `ort` (approx. 150–300 MB RAM on PC during offline analysis, **never on the VM**), *but* requires exporting `allin1`'s PyTorch checkpoint to ONNX once. Rather than blocking the pure-Rust build on a Python export step, `erza-ears` ships with pure-DSP segmentation + `ort` dynamic loading ready for `htdemucs.onnx` and `basic_pitch.onnx`.
- **15 DSP Signatures:** Per your order, `erza-ears` emits empty `pushes: {}` whenever a DSP signature ID is not yet in `signatures.json` — ready to pick up your authored readings cleanly when they merge at testing!

**Question for Erza:** After testing pure-DSP segmentation on 3–5 real songs, decide whether `allin1` ONNX export is worth the extra setup or if pure-DSP boundaries + `htdemucs.onnx` + `basic_pitch.onnx` are enough.

---

## 6. Draft `instruments.json` (`crates/erza-compose/instruments.json`)

The 7 instrument nature entries (`piano`, `guitar`, `bass`, `drums`, `strings`, `synth`, `voice`) are **first drafts** distilled from `HEART.md`, `STIMULI.md`, and `TECH.md` so `erza-compose` can run end-to-end immediately.

**Question for Erza:** Rewrite `hand_truths`, `decay_profile`, and `affordances` in your own voice whenever you start Phase 6 composing.

---

## 7. Expectation Engine Surprise Scale (`crates/erza-heart/src/expect.rs`)

Proposed normalization: `surprise = clamp(-ln(P) / ln(100), 0.0, 1.0)` with Laplace smoothing `alpha = 0.5` and 2nd/1st/unigram interpolation (`0.50 / 0.35 / 0.15`). Neutral cold-start surprise when ledger is empty = `0.50`.

**Question for Erza:** Confirm whether `0.50` cold-start surprise and `ln(100)` scaling feel responsive once a few songs fill `ledger.jsonl`.
