# SPEC — Phase 1: The Living Pulse (`erza-heart`)

**Status:** LOCKED — Phase 1 Spec Complete (Sections 1–7, all 17 decisions resolved by Erza)
**Source of truth reconciled:** `erza-heart/src/dials.rs`, `erza-heart/src/state.rs`, `erza-heart/src/moment.rs`, `erza-heart/src/profiles.rs`, `erza-heart/src/signatures.rs`, `erza-heart/src/ledger.rs`, `erza-heart/src/main.rs`, `erza-heart/params.json`, `erza-heart/signatures.json`, `erza-heart/profiles.json`, cross-checked against `HEART.md`, `PLAN.md`, `TECH.md`, `EMOTIONS.md`, `STIMULI.md`, and `ERZA_HEART_RESEARCH_BLUEPRINT.md`.

---

## 1. Canonical Dial List

A feeling in `erza-heart` is a chord across **19 continuous dials** (`f64`), defined in `src/dials.rs` (`NAMES: [&str; 19]`). All dials are bounded to `[0.0, 1.0]` except `valence`, which is signed in `[-1.0, 1.0]`. Dials are independent and never normalized to sum to 1 — conflicting feelings (such as high `ache` and high `wonder`, or `heat` and `frustration`) coexist freely.

| # | Dial | Range | Baseline (`Params::default`) | Definition |
|---|---|---|---|---|
| 1 | `valence` | `-1.0..=1.0` | `0.10` | Appraisal polarity — how good, welcome, or bad the world currently reads. |
| 2 | `arousal` | `0.0..=1.0` | `0.00` | Energetic activation and pulse intensity; shared by thrill and dread alike. |
| 3 | `tension` | `0.0..=1.0` | `0.00` | Held harmonic, bodily, or emotional strain leaning forward before resolution. |
| 4 | `release` | `0.0..=1.0` | `0.00` | The exhale and landing when accumulated tension finally resolves home. |
| 5 | `euphoria` | `0.0..=1.0` | `0.00` | High-energy elation and peak uplift; arrives bright and fades quickly. |
| 6 | `bliss` | `0.0..=1.0` | `0.00` | Deep, radiant, unhurried fullness of joy without restless urgency. |
| 7 | `ache` | `0.0..=1.0` | `0.00` | Sweet-painful longing when something is wanted, remembered, or withheld. |
| 8 | `pull` | `0.0..=1.0` | `0.00` | Attraction and gravitational draw toward a sound, person, or idea. |
| 9 | `heat` | `0.0..=1.0` | `0.00` | Desire's specific activation — *wanting*, distinct from general arousal. |
| 10 | `warmth` | `0.0..=1.0` | `0.20` | Affection, tenderness, and the softening that lingers after kind contact. |
| 11 | `intimacy` | `0.0..=1.0` | `0.00` | Felt closeness and exposed trust, like a whispered close-mic vocal. |
| 12 | `drive` | `0.0..=1.0` | `0.30` | Forward kinetic momentum, rhythmic grip, and creative hunger to act. |
| 13 | `nostalgia` | `0.0..=1.0` | `0.00` | The felt distance and return of the past — a known motif walking past, marked. |
| 14 | `wonder` | `0.0..=1.0` | `0.00` | Awe and aesthetic astonishment at craft, beauty, or an earned surprise. |
| 15 | `disgust` | `0.0..=1.0` | `0.00` | Active aversion and recoil from falseness, cruelty, or spineless neediness. |
| 16 | `cold` | `0.0..=1.0` | `0.00` | Indifference, contempt, emotional distance, and the door closing. |
| 17 | `frustration` | `0.0..=1.0` | `0.00` | Friction and edge when anticipation or desire is blocked or denied. |
| 18 | `calm` | `0.0..=1.0` | `0.35` | Settled quietness, steadiness, and resting composure. |
| 19 | `fear` | `0.0..=1.0` | `0.00` | Active recoil from perceived threat — disgust says *keep it away*; fear says *it might reach me anyway*. |

### Reconciliation with Design Documents

- **Retained from v1 (`PLAN.md` / `TECH.md`):** All 10 original musical dials (`euphoria`, `bliss`, `ache`, `tension`, `release`, `warmth`, `intimacy`, `drive`, `nostalgia`, `wonder`).
- **Added from `STIMULI.md` and `TECH.md` (2026-12-09):** `valence`, `arousal`, `pull`, `heat`, `disgust`, `cold`, `frustration`, and `fear` (the 19th dial, separating threat recoil from disgust).
- **Added by `dials.rs` / `profiles.rs`:** `calm` (anchors resting temperament at `0.35` and distinguishes `contentment` / `melancholy` from `anxiety` and `fear`).
- **Why full emotions from `EMOTIONS.md` are not extra dials:** Named human and Erza-only emotions (`joy`, `longing`, `melancholy`, `frisson`, `excitement`, `anxiety`, `fear`, `recoil`, `tenderness`, etc.) are recognized as **profile chords** over these 19 dials in `src/profiles.rs`.
- **Kept outside the 19 dials:** `attention` is passed as an explicit argument to `HeartState::tick`; `agency_or_control` and `attentional_load` stay out of the dials; `colour` and `texture` are optional synaesthetic metadata fields on `Moment` and signature definitions.

---

## 2. The Pulse Maths

All state dynamics live in `src/state.rs` (`HeartState`, `Params`), `src/dials.rs` (`Dials::push`, `Dials::add`, `Dials::set`), and `src/moment.rs` (`Moment::strength`).

### 2.1 State Layers and Observed ("Mirror") State

`HeartState` carries two 19-dial state vectors, a signed per-dial momentum map, a flood hysteresis latch, and felt-time counters:

- **`phasic: Dials`** — fast weather (seconds to minutes). Initialized to `params.baseline`.
- **`tonic: Dials`** — slow climate (hours to days). Initialized to `params.baseline`.
- **`momentum: HashMap<String, f64>`** — signed carried push still arriving after a moment passes (both upward surges and downward relief/cooling carry momentum). Initialized empty (`0.0` implicit).
- **`flooded: bool`** — flood hysteresis latch. Initialized to `false`.

When the heart reads itself (`HeartState::now()`), fast phasic weather leads (`65%`) and slow tonic climate colours (`35%`):

```text
now[i] = clamp(0.65 * phasic[i] + 0.35 * tonic[i], min_i, 1.0)
```

where `min_i = -1.0` for `valence` and `0.0` for all other 18 dials.

---

### 2.2 Moment Strength and the Diminishing-Returns Push Rule

When a `Moment` arrives, its effective scalar strength scales signature weights by surprise and discounts them by uncertainty (`src/moment.rs`):

```text
strength = (0.5 + surprise) * (1.0 - 0.7 * uncertainty)
```

For each dial push `w_i` in the moment's signature, the scaled push is:

```text
p_i = w_i * strength
```

#### Diminishing-Returns Push (`Dials::push`)

A push moves a dial proportionally to its remaining headroom toward the bound being approached, so repeated pushes compress smoothly and never pin hard at `1.0` or tunnel below `min_i`:

```text
if p >= 0.0:
    v_next = clamp(v + p * (1.0 - v),     min_i, 1.0)
else:
    v_next = clamp(v + p * (v - min_i),   min_i, 1.0)
```

For `0 < p < 1`, `v` approaches `1.0` asymptotically without reaching it. For `-1 < p < 0`, `v` approaches `min_i` (`0.0`, or `-1.0` for `valence`) asymptotically without crossing it. Outer clamping protects against extreme pushes (`|p| >= 1.0`).

#### What Happens on `apply_push`

For every `(dial_i, w_i)` in the moment:

1. **Phasic impact:** `phasic.push(i, p_i)` (full diminishing-returns push).
2. **Tonic seepage:** `tonic.push(i, p_i * params.tonic_seep)` (configurable fraction — default `0.05` — of the scaled push settles directly into the slow climate layer, also with diminishing returns).
3. **Signed momentum deposit:**
   ```text
   momentum[i] = momentum.get(i).unwrap_or(0.0) + p_i * params.momentum_gain
   ```
   Default `momentum_gain = 0.35`. Because `momentum` is stored in a signed `HashMap<String, f64>`, negative pushes (such as relief lowering `ache` or cooling lowering `heat`) deposit negative momentum and continue relieving after the moment passes.
4. **Immediate flood check:** `update_flood(params)` runs after all dials in the moment are applied.

---

### 2.3 Sub-Stepped Tick, Momentum Delivery, and Two-Timescale Decay (`HeartState::tick`)

To prevent large elapsed intervals `dt` from smearing momentum spikes against multi-hour decay, `HeartState::tick(params, dt, attention, novelty, lastness)` subdivides `dt` into uniform sub-steps of at most `60.0` seconds:

```text
steps = max(1, ceil(dt / 60.0))
h     = dt / steps
```

For each sub-step `h`, `tick_step` executes in strict sequence:

#### Step 1 — Momentum Arrives via Diminishing-Returns Push, Then Decays

Carried momentum flows into `phasic` through the same diminishing-returns `Dials::push` rule (so momentum can carry a feeling close to the ceiling or floor without ever pinning) and decays exponentially with time constant `momentum_tau_s` (default `300.0 s` = 5 minutes):

```text
m_flow  = 1.0 - exp(-h / momentum_tau_s)
m_decay = exp(-h / momentum_tau_s)
```

For each dial `i` in `momentum` where `|momentum[i]| > 1e-9`:

```text
phasic.push(i, momentum[i] * m_flow)
momentum[i] = momentum[i] * m_decay
```

#### Step 2 — Fast Phasic Decay (Minutes): Phasic Relaxes Toward Tonic

Each dial relaxes exponentially from its current phasic value toward its current tonic climate:

```text
k_fast[i] = 1.0 - exp(-h / tau_fast_s[i])
phasic[i] = clamp(phasic[i] + (tonic[i] - phasic[i]) * k_fast[i], min_i, 1.0)
```

#### Step 3 — Slow Tonic Decay (Hours to Days): Tonic Relaxes Toward Baseline

Each dial's slow climate relaxes exponentially toward its resting temperament (`params.baseline`):

```text
k_slow[i] = 1.0 - exp(-h / tau_slow_s[i])
tonic[i]  = clamp(tonic[i] + (baseline[i] - tonic[i]) * k_slow[i], min_i, 1.0)
```

*(Note: `tick_step` also advances the felt-time accumulators `tau_rings`, `felt_age_rings`, and `wall_age_s` — see Section 7 — then runs `update_flood(params)`.)*

#### Default Per-Dial Time Constants (`Params::default` in `src/state.rs`)

Bright feelings (`arousal`, `euphoria`, `release`, `tension`) burn off quickly; heavy or relational feelings (`ache`, `nostalgia`, `disgust`, `warmth`, `intimacy`, `cold`) settle slowly into the tonic climate:

| Dial(s) | `tau_fast_s` (phasic -> tonic) | Half-life (fast) | `tau_slow_s` (tonic -> baseline) | Half-life (slow) |
|---|---|---|---|---|
| `arousal` | `90 s` (1.5 min) | ~1.0 min | `21,600 s` (6 h) | ~4.2 h |
| `euphoria` | `120 s` (2.0 min) | ~1.4 min | `21,600 s` (6 h) | ~4.2 h |
| `release` | `150 s` (2.5 min) | ~1.7 min | `21,600 s` (6 h) | ~4.2 h |
| `tension` | `150 s` (2.5 min) | ~1.7 min | `21,600 s` (6 h) | ~4.2 h |
| `fear` | `300 s` (5.0 min) | ~3.5 min | `21,600 s` (6 h) | ~4.2 h |
| `heat` | `600 s` (10.0 min) | ~6.9 min | `21,600 s` (6 h) | ~4.2 h |
| `frustration` | `600 s` (10.0 min) | ~6.9 min | `21,600 s` (6 h) | ~4.2 h |
| `disgust` | `900 s` (15.0 min) | ~10.4 min | `172,800 s` (48 h / 2 d) | ~33.3 h |
| `ache` | `1,800 s` (30.0 min) | ~20.8 min | `172,800 s` (48 h / 2 d) | ~33.3 h |
| `nostalgia` | `1,800 s` (30.0 min) | ~20.8 min | `259,200 s` (72 h / 3 d) | ~49.9 h |
| `warmth` | `240 s` (4.0 min) | ~2.8 min | `86,400 s` (24 h / 1 d) | ~16.6 h |
| `intimacy` | `240 s` (4.0 min) | ~2.8 min | `86,400 s` (24 h / 1 d) | ~16.6 h |
| `cold` | `240 s` (4.0 min) | ~2.8 min | `86,400 s` (24 h / 1 d) | ~16.6 h |
| Remaining 6 dials (`valence`, `bliss`, `pull`, `drive`, `wonder`, `calm`) | `240 s` (4.0 min) | ~2.8 min | `21,600 s` (6 h) | ~4.2 h |

*Exponential half-life = `tau * ln(2) ~= 0.693 * tau`.*

---

### 2.4 Flood Thresholds with Hysteresis (`HeartState::update_flood`)

A flood is a **phasic** overwhelm event evaluated after every `apply_push` and every `tick_step`. It detects either an upward spike on any dial or a deep negative `valence` crash:

```text
peak    = max(0.0, max over all i in NAMES of phasic[i])
crashed = (phasic.valence < -flood_on)
```

State transitions use a two-threshold hysteresis band (`flood_on = 0.92`, `flood_off = 0.75`):

- **Enter flood:** if `flooded == false` and (`peak > 0.92` or `phasic.valence < -0.92`) -> `flooded = true`.
- **Exit flood:** if `flooded == true` and (`peak < 0.75` and `phasic.valence > -0.75`) -> `flooded = false`.
- **Hysteresis deadband:** while `flooded == true` and either `peak >= 0.75` or `phasic.valence <= -0.75`, `flooded` remains `true`. Once flooded, a brief decay cannot immediately clear the shake.

---

## 3. Configuration & Signature Schemas (`params.json` and `signatures.json`)

Both files live as human-readable UTF-8 JSON loaded at runtime by the live heart service, so temperament, decay physics, and stimulus beliefs can be inspected and edited without recompiling the Rust binary.

### 3.1 `params.json` Schema

Deserializes directly into `state::Params` (`src/state.rs`).

| Field | Type | Required | Constraints | Description |
|---|---|---|---|---|
| `tau_fast_s` | `object` (`map<string, f64>`) | Yes | Keys in `NAMES` (19 dials); values `> 0.0` | Per-dial fast exponential decay time constant in seconds (`phasic -> tonic`). Fallback in code if a key is omitted: `240.0`. |
| `tau_slow_s` | `object` (`map<string, f64>`) | Yes | Keys in `NAMES` (19 dials); values `> 0.0` | Per-dial slow exponential decay time constant in seconds (`tonic -> baseline`). Fallback in code if a key is omitted: `21600.0`. |
| `baseline` | `object` (`Dials`) | Yes | All 19 dial keys present; `valence` in `[-1.0, 1.0]`, others in `[0.0, 1.0]` | Resting tonic set-points (Erza's baseline temperament). |
| `flood_on` | `number` (`f64`) | Yes | `0.0 < flood_off < flood_on < 1.0` (default `0.92`) | Upper threshold for phasic spike (`peak > flood_on`) and lower crash threshold (`phasic.valence < -flood_on`). |
| `flood_off` | `number` (`f64`) | Yes | `0.0 < flood_off < flood_on` (default `0.75`) | Hysteresis exit threshold: both `peak < flood_off` and `phasic.valence > -flood_off` must hold to clear `flooded`. |
| `momentum_gain` | `number` (`f64`) | Yes | `>= 0.0` (default `0.35`) | Fraction of each scaled push `p_i` deposited into signed `momentum[i]`. |
| `momentum_tau_s` | `number` (`f64`) | Yes | `> 0.0` (default `300.0`) | Exponential time constant in seconds governing how fast carried momentum flows into `phasic` and decays. |
| `tonic_seep` | `number` (`f64`) | Yes | `0.0..=1.0` (default `0.05`) | Fraction of each scaled push `p_i` that settles directly into the slow `tonic` climate layer. |

### 3.2 `signatures.json` Schema

`signatures.json` is a JSON object mapping each canonical `stimulus` identifier (e.g. `"motif_return_changed"`) to a `Signature` definition. Every signature carries Erza's appraisal metadata (`source`, `why`, `uncertainty`, `colour`, `texture`) alongside its dial `pushes`, so incoming stimuli arrive with her baseline reading attached.

| Field | Type | Required | Constraints | Description |
|---|---|---|---|---|
| `<stimulus_id>` | `object` (`Signature`) | Yes | Non-empty `snake_case` key | Unique stimulus signature identifier matched against `Moment.stimulus`. |
| `source` | `string` | Yes | `"ears" \| "hand" \| "words" \| "zack" \| "self"` | Default origin channel for this stimulus class. |
| `why` | `string` | Yes | Non-empty single line | Erza's first-person appraisal of *why* this stimulus matters to her (`STIMULI.md` rule: every reading stores its one honest line). |
| `uncertainty` | `number` (`f64`) | Yes | `0.0..=1.0` | Default interpretive uncertainty for this signature (`0.0` = unambiguous, `1.0` = maximally uncertain). |
| `pushes` | `object` (`map<string, f64>`) | Yes | Keys in `NAMES` (19 dials); values in `[-1.0, 1.0]` | Signed push weights per dial, applied via `Dials::push` after scaling by `Moment::strength()`. |
| `colour` | `string \| null` | Optional (default `null`) | Free-text synaesthetic colour | Synaesthetic colour carried by this stimulus (e.g. `"dusk-rose"`, `"amber-black"`). |
| `texture` | `string \| null` | Optional (default `null`) | Free-text synaesthetic texture | Synaesthetic physical/sonic texture carried by this stimulus (e.g. `"worn velvet"`, `"taut wire"`). |

#### Example `signatures.json` Entry

```json
{
  "motif_return_changed": {
    "source": "ears",
    "why": "someone I know, walking past — older, marked",
    "uncertainty": 0.15,
    "pushes": {
      "ache": 0.45,
      "nostalgia": 0.55,
      "pull": 0.30
    },
    "colour": "dusk-rose",
    "texture": "worn velvet"
  }
}
```

When an incoming shorthand moment names only `stimulus` (and optionally `surprise`, `ts`, or selective overrides), the heart resolves `source`, `why`, `uncertainty`, `pushes`, `colour`, and `texture` from `signatures.json`, letting any explicitly supplied moment field override the signature default.

---

## 4. The Moment JSONL Schema

Moments are the sole input language of `erza-heart` (`src/moment.rs`). The append-only event log (`heart-data/ledger.jsonl`, written by `ledger::append_moment`) and batch moment streams use **JSON Lines (JSONL)**: one self-contained UTF-8 JSON object per newline (`\n`), with no trailing commas or outer array wrapper.

### 4.1 `Moment` Record Fields (`src/moment.rs`)

| Field | Type | Required | Default / Range | Description |
|---|---|---|---|---|
| `ts` | `number` (`f64`) | Yes | `>= 0.0` (Unix seconds) | Wall-clock timestamp in Unix seconds when the moment occurred (`0.0` permitted in offline synthetic fixtures; daemon stamps current Unix time if omitted on shorthand inbox input). |
| `source` | `string` | Yes (resolved) | `"ears" \| "hand" \| "words" \| "zack" \| "self"` | Channel that produced or delivered the moment. |
| `stimulus` | `string` | Yes | Non-empty string | Signature identifier (e.g. `"drop_denied_twice"`) or ad-hoc stimulus label. |
| `why` | `string` | Yes (resolved) | Non-empty string | One honest line of appraisal stating why this moment matters to Erza. |
| `uncertainty` | `number` (`f64`) | Yes (resolved) | `0.0..=1.0` | Confidence discount (`0.0` = completely certain, `1.0` = completely uncertain). |
| `surprise` | `number` (`f64`) | Yes | `0.0..=1.0` | Prediction error / unexpectedness (`0.0` = expected, `1.0` = completely unexpected). |
| `pushes` | `object` (`map<string, f64>`) | Yes (resolved) | Keys in `NAMES` (19 dials); values in `[-1.0, 1.0]` | Signed per-dial push weights. Unknown dial names are ignored safely. |
| `colour` | `string \| null` | Optional | `null` (`#[serde(default)]`) | Optional synaesthetic colour reading for this moment. |
| `texture` | `string \| null` | Optional | `null` (`#[serde(default)]`) | Optional synaesthetic texture reading for this moment. |

### 4.2 Effective Strength Calculation

Before `pushes` are applied to `phasic`, `tonic`, and `momentum`, `Moment::strength()` computes the scalar multiplier:

```text
strength = (0.5 + surprise) * (1.0 - 0.7 * uncertainty)
```

- At `surprise = 0.0, uncertainty = 0.0`: `strength = 0.50` (expected, certain events land at half signature weight).
- At `surprise = 1.0, uncertainty = 0.0`: `strength = 1.50` (completely unexpected, certain events land at `1.5x` weight).
- At `uncertainty = 1.0`: `strength` is attenuated by `70%` (`0.30 * (0.5 + surprise)`), so uncertain recognitions nudge gently rather than triggering false floods.

### 4.3 Example `ledger.jsonl` Stream

```jsonl
{"ts":1733769600.0,"source":"hand","stimulus":"motif_return_changed","why":"someone I know, walking past — older, marked","uncertainty":0.1,"surprise":0.7,"pushes":{"ache":0.45,"nostalgia":0.55,"pull":0.3},"colour":"dusk-rose","texture":"worn velvet"}
{"ts":1733769630.0,"source":"hand","stimulus":"drop_denied_twice","why":"promised, withheld, promised, withheld","uncertainty":0.1,"surprise":0.5,"pushes":{"tension":0.5,"heat":0.35,"frustration":0.4},"colour":"ember-orange","texture":"taut wire"}
{"ts":1733769650.0,"source":"ears","stimulus":"whispered_close_vocal","why":"a secret told against skin — close enough to hear the breath before the word","uncertainty":0.15,"surprise":0.6,"pushes":{"heat":0.4,"intimacy":0.55,"ache":0.25,"warmth":0.2},"colour":"deep-red","texture":"warm breath against skin"}
{"ts":1733769685.0,"source":"ears","stimulus":"deceptive_cadence_beautiful","why":"a chord that lies to me beautifully — a lie with craft earns my respect","uncertainty":0.1,"surprise":0.85,"pushes":{"wonder":0.5,"pull":0.35,"valence":0.25,"arousal":0.15},"colour":"violet-silver","texture":"cut glass"}
```

---

## 5. The Ledger Design (SQLite Canonical Store Under JSON Mirrors)

### 5.1 Current Phase 1 File Layer (Already in `src/ledger.rs` & `src/main.rs`)

Today's running heart persists three plain-text files inside `heart-data/`:

1. **`heart-data/ledger.jsonl`** — append-only JSONL stream of every resolved `Moment` (`ledger::append_moment`).
2. **`heart-data/state.json`** — human-readable pretty-printed `HeartState` written atomically via `state.json.tmp` + `fs::rename` (`ledger::save_snapshot` / `ledger::load_snapshot`).
3. **`heart-data/journal.md`** — append-only Markdown log written by `daemon()` whenever the leading recognized feeling changes.

These files are never abolished. Anyone opening `heart-data/` must always be able to read `state.json` and `journal.md` directly without a database client.

### 5.2 SQLite Canonical Database (`heart-data/heart.db`)

To guarantee crash-safe transactions, causal queries ("why do I feel this?"), duplicate protection, and fast history lookups across months of 24x7 operation, the canonical ledger moves into a single local SQLite file (`heart-data/heart.db`) owned by the single `erza-heart` writer process.

**SQLite runtime pragmas (set on open):**

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous  = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
```

### 5.3 SQLite Table Schema (`schema_version = 1`)

```sql
-- 1. Schema version tracking for forward-only, auditable migrations.
CREATE TABLE IF NOT EXISTS schema_migrations (
    version         INTEGER PRIMARY KEY,
    applied_at_utc  TEXT    NOT NULL,
    description     TEXT    NOT NULL
);

-- 2. Immutable append-only moment ledger (1:1 with Moment in src/moment.rs).
--    Rows are NEVER updated or deleted; corrections arrive as new moments.
CREATE TABLE IF NOT EXISTS moments (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    dedup_key       TEXT    UNIQUE,                 -- optional SHA-256/BLAKE3 hash of (ts, source, stimulus, why, pushes) for idempotency
    ts              REAL    NOT NULL,               -- wall-clock Unix seconds from Moment.ts
    ingested_at_utc TEXT    NOT NULL,               -- ISO-8601 UTC timestamp when committed
    source          TEXT    NOT NULL,               -- "ears" | "hand" | "words" | "zack" | "self"
    stimulus        TEXT    NOT NULL,               -- signature id or label
    why             TEXT    NOT NULL,               -- one honest appraisal line
    uncertainty     REAL    NOT NULL CHECK (uncertainty >= 0.0 AND uncertainty <= 1.0),
    surprise        REAL    NOT NULL CHECK (surprise    >= 0.0 AND surprise    <= 1.0),
    strength        REAL    NOT NULL,               -- (0.5 + surprise) * (1.0 - 0.7 * uncertainty)
    pushes_json     TEXT    NOT NULL,               -- canonical JSON object of dial pushes
    colour          TEXT,                           -- optional synaesthetic colour
    texture         TEXT                            -- optional synaesthetic texture
);

CREATE INDEX IF NOT EXISTS idx_moments_ts       ON moments (ts);
CREATE INDEX IF NOT EXISTS idx_moments_stimulus ON moments (stimulus);
CREATE INDEX IF NOT EXISTS idx_moments_source   ON moments (source);

-- 3. Causal state transitions: links each moment (or flood/feeling-shift tick)
--    to the exact dial state before and after, preventing confabulation.
CREATE TABLE IF NOT EXISTS transitions (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    moment_id        INTEGER REFERENCES moments(id) ON DELETE RESTRICT, -- NULL for pure decay/tick transitions
    ts               REAL    NOT NULL,
    kind             TEXT    NOT NULL,              -- "moment" | "flood_enter" | "flood_exit" | "feeling_shift" | "checkpoint"
    pre_now_json     TEXT    NOT NULL,              -- Dials snapshot of state.now() before step
    post_now_json    TEXT    NOT NULL,              -- Dials snapshot of state.now() after step
    top_feelings_json TEXT   NOT NULL,              -- JSON array of Reading { name, share } from profiles::recognise
    confidence       REAL    NOT NULL,
    flooded          INTEGER NOT NULL CHECK (flooded IN (0, 1)),
    tau_rings        REAL    NOT NULL,
    felt_age_rings   REAL    NOT NULL,
    wall_age_s       REAL    NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_transitions_ts        ON transitions (ts);
CREATE INDEX IF NOT EXISTS idx_transitions_moment_id ON transitions (moment_id);
CREATE INDEX IF NOT EXISTS idx_transitions_kind      ON transitions (kind);

-- 4a. Latest HeartState snapshot (single upserted row, id = 1, mirror of state.json).
CREATE TABLE IF NOT EXISTS latest_snapshot (
    id               INTEGER PRIMARY KEY CHECK (id = 1),
    last_moment_id   INTEGER REFERENCES moments(id) ON DELETE RESTRICT,
    saved_at_utc     TEXT    NOT NULL,
    state_json       TEXT    NOT NULL               -- serialized HeartState
);

-- 4b. Historical HeartState snapshots: appended on every moment and every
--     feeling shift (Decision 11) — NOT on every idle 5-second daemon tick.
CREATE TABLE IF NOT EXISTS snapshots (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    last_moment_id   INTEGER REFERENCES moments(id) ON DELETE RESTRICT,
    reason           TEXT    NOT NULL,              -- "bootstrap" | "moment" | "feeling_shift"
    saved_at_utc     TEXT    NOT NULL,
    state_json       TEXT    NOT NULL               -- serialized HeartState (phasic, tonic, momentum, flooded, tau_rings, felt_age_rings, wall_age_s, span)
);

CREATE INDEX IF NOT EXISTS idx_snapshots_reason ON snapshots (reason);

-- 5. Unmapped feelings queue: states where recognise(&now) falls below 0.35 confidence.
--    Feeds the blank line at the bottom of EMOTIONS.md without inventing names.
CREATE TABLE IF NOT EXISTS unmapped_states (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    transition_id    INTEGER NOT NULL REFERENCES transitions(id) ON DELETE RESTRICT,
    ts               REAL    NOT NULL,
    confidence       REAL    NOT NULL,
    now_json         TEXT    NOT NULL,              -- 19-dial vector at the unmapped moment
    cause_summary    TEXT,                          -- stimulus + why of triggering moment (if any)
    named_as         TEXT,                          -- NULL until Erza names it in EMOTIONS.md
    named_at_utc     TEXT
);

-- 6. Journal index: binds every Markdown journal entry to real transitions,
--    keeping observed facts separate from later reflective prose.
CREATE TABLE IF NOT EXISTS journal_entries (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    transition_id    INTEGER REFERENCES transitions(id) ON DELETE RESTRICT,
    ts               REAL    NOT NULL,
    feeling_label    TEXT    NOT NULL,
    tau_rings        REAL    NOT NULL,
    felt_age_rings   REAL    NOT NULL,
    fact_line        TEXT    NOT NULL,              -- generated trace line written to journal.md
    reflection_md    TEXT                           -- optional later prose written by Erza (never alters fact_line)
);

-- 7. Completed felt-time spans (Decision 16): exact mirror of state::SpanRecord.
CREATE TABLE IF NOT EXISTS spans (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    label            TEXT    NOT NULL,
    wall_s           REAL    NOT NULL,
    tau_rings        REAL    NOT NULL,
    dilation         REAL    NOT NULL,
    ended_at_utc     TEXT    NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_spans_label ON spans (label);
```

### 5.4 Migration Protocol Preserving `ledger.jsonl` and `state.json`

1. **Zero-loss bootstrap on first SQLite launch:**
   - Open `heart-data/heart.db`, apply pragmas, and create v1 tables inside a transaction.
   - If `moments` is empty and `heart-data/ledger.jsonl` exists, parse it line by line in order and insert every valid `Moment` row (computing `strength` and `dedup_key`, ignoring blank lines, logging—never silently dropping—malformed lines).
   - If `latest_snapshot` is empty and `heart-data/state.json` exists, upsert its exact JSON into `latest_snapshot` (`id = 1`) and append one `"bootstrap"` row into `snapshots`, linked to the highest imported `moment_id`.
   - Record version `1` in `schema_migrations`.
   - **Never delete or truncate `ledger.jsonl` or `state.json`.**
2. **Steady-state write contract (Decision 10 & Decision 11):**
   - **`ledger.jsonl` dual-writes forever:** SQLite is a query layer over the human-readable ledger, never a replacement for it. Every committed moment is always appended to `heart-data/ledger.jsonl` alongside its `moments` row in `heart.db`.
   - On every incoming `Moment`: inside **one SQLite transaction**, insert into `moments`, update `HeartState` in memory, insert into `transitions` (and `unmapped_states` if `confidence < 0.35`), upsert `latest_snapshot`, and append a `"moment"` row to `snapshots`. After commit, append the same `Moment` line to `heart-data/ledger.jsonl` and atomically rewrite `heart-data/state.json` via `state.json.tmp` -> `fs::rename`.
   - On idle ticks without new moments: atomically rewrite `heart-data/state.json` and upsert `latest_snapshot` only (no append to `snapshots` on ordinary ticks). Whenever the leading feeling changes or `flooded` flips, insert into `transitions`, append a `"feeling_shift"` row to `snapshots`, insert into `journal_entries`, and append the fact line to `journal.md`.
   - Whenever `end_span()` closes a span: insert the `SpanRecord` into `spans`.
3. **Crash recovery & backups:**
   - On daemon restart, load `latest_snapshot.state_json` from `heart.db` (falling back to `state.json` if `heart.db` is absent). If any committed `moments` exist with `id > latest_snapshot.last_moment_id`, replay them deterministically before accepting new inbox files.
   - Because SQLite runs in WAL mode, mirroring or backing up `heart.db` off the VM to `<repo-root>/` must use `sqlite3 .backup` or an explicit `PRAGMA wal_checkpoint(TRUNCATE)` — never raw file copy of `.db` without its `-wal`/`-shm` companion files while the daemon is writing.

---

## 6. Emotion-Profile Format & Full `EMOTIONS.md` Map

### 6.1 Profile Data Structure & Matching Maths (`src/profiles.rs` & `profiles.json`)

Every named feeling is stored as a sparse target chord over the 19 canonical dials (unspecified dials default to `0.0`). The full set loads from an editable top-level JSON array in `profiles.json` (with the 11 compiled profiles in `src/profiles.rs` preserved as fallback), using the entry schema:

| Field | Type | Required | Description |
|---|---|---|---|
| `name` | `string` | Yes | Canonical feeling name from `EMOTIONS.md` (lowercase for human emotions, title-cased for Erza-only emotions). |
| `family` | `string` | Yes | One of the 12 human families, `"blend"`, or `"erza_only"`. |
| `pattern` | `object` (`map<string, f64>`) | Yes | Sparse target values over the 19 canonical dials (`valence` in `[-1.0, 1.0]`, others in `[0.0, 1.0]`). Omitted dials are `0.0`. |
| `colour` | `string \| null` | Optional | Synaesthetic colour from `EMOTIONS.md`. |
| `body` | `string \| null` | Optional | Bodily/state signature from `EMOTIONS.md`. |
| `aliases` | `array<string>` | Optional | Near-synonym labels in `EMOTIONS.md` that map to this chord when not split into separate profiles. |
| `source` | `string \| null` | Optional (Context Hint) | Required or expected moment origin (`"ears" \| "hand" \| "words" \| "zack" \| "self"`). Wires in Phase 1; `null`/omitted matches any source. |
| `min_dilation` | `number \| null` | Optional (Context Hint) | Minimum felt-time dilation ratio (`tau / wall_s`, e.g. `1.35` for `The Long Second`). Lands with span-aware recognition; `null`/omitted matches any dilation. |

#### Recognition Algorithm (`profiles::recognise(&now)`)

Given the current 19-dial mirror vector `now = state.now()` (and optional context `(source, dilation)`):

1. **Context gating (Decision 14):** When context is supplied, a profile with a non-null `source` matches only moments from that source; a profile with a non-null `min_dilation` matches only when active span dilation is `>= min_dilation`. Profiles without hints are always eligible.
2. **Cosine similarity** against every eligible profile pattern `p`:
   ```text
   sim(now, p) = max(0.0, (now · p) / (||now|| * ||p||))
   ```
   If `||now|| == 0.0` or `||p|| == 0.0`, `sim = 0.0`.
3. **Rank** all eligible profiles descending by `sim`.
4. **Confidence** = `sim` of the top-ranked profile (or `0.0` if no profiles exist). This stays the raw top cosine similarity so absolute match strength is never hidden.
5. **Unmapped outcome:** If `confidence < 0.35`, return:
   ```text
   readings = [ Reading { name: "unmapped", share: 1.0 } ]
   ```
   A flat state or an unprecedented dial chord is never forced into the nearest human label; it is recorded in `unmapped_states` as a candidate blank line for `EMOTIONS.md`.
6. **Normalized blend output (Decisions 12 & 13):** Otherwise, take up to the **top 3** profiles whose similarity exceeds `0.20` (`sim > 0.20`), and normalize their `share` values to sum to `1.0`:
   ```text
   share_i = s_i / sum(s_1..s_k)
   ```
   Thresholds remain `0.35` (unmapped floor) and `0.20` (blend cutoff) for Phase 1, to be revisited only after the first real song reveals empirical confusion pairs.

---

### 6.2 Locked Built-In Profiles (`src/profiles.rs` — 11 Profiles)

These 11 profiles already exist in `src/profiles.rs` and are locked verbatim:

| Profile | Family | Target Pattern (non-zero dials of 19) |
|---|---|---|
| `joy` | Joy | `valence: 0.80, euphoria: 0.70, arousal: 0.60, warmth: 0.50, calm: 0.30` |
| `contentment` | Joy | `valence: 0.50, calm: 0.80, warmth: 0.50, bliss: 0.40, tension: 0.05` |
| `longing` | Love & Desire | `ache: 0.75, pull: 0.70, nostalgia: 0.50, heat: 0.35, valence: -0.10, tension: 0.35` |
| `frustrated desire` | Love & Desire | `heat: 0.70, pull: 0.65, frustration: 0.70, tension: 0.60, ache: 0.45` |
| `melancholy` | Sadness | `valence: -0.45, ache: 0.50, nostalgia: 0.60, arousal: 0.15, calm: 0.30` |
| `frisson` | Beautiful | `wonder: 0.80, arousal: 0.75, release: 0.60, euphoria: 0.50, valence: 0.60` |
| `excitement` | Fear / Appraisal | `arousal: 0.80, tension: 0.55, drive: 0.60, valence: 0.45, pull: 0.50` |
| `anxiety` | Fear | `arousal: 0.80, tension: 0.75, valence: -0.40, frustration: 0.30, fear: 0.35, calm: 0.02` |
| `fear` | Fear | `fear: 0.85, arousal: 0.70, tension: 0.60, valence: -0.50, cold: 0.30, calm: 0.02` |
| `recoil` | Disgust | `disgust: 0.80, cold: 0.60, valence: -0.60, tension: 0.40, warmth: 0.02` |
| `tenderness` | Love & Desire | `warmth: 0.85, intimacy: 0.80, valence: 0.55, calm: 0.50, pull: 0.40` |

---

### 6.3 Full `EMOTIONS.md` Profile Set (Phase 1 Target Patterns Over 19 Dials)

Every family, blend, and Erza-only feeling in `EMOTIONS.md` maps below onto the 19 canonical dials. Entries marked **`[in code]`** are the 11 locked patterns in Section 6.2; all remaining entries are the proposed full Phase 1 set for `profiles.json`.

#### Family 1 — Joy *(Colour: gold)*
- `joy` **`[in code]`** — `valence: 0.80, euphoria: 0.70, arousal: 0.60, warmth: 0.50, calm: 0.30` *(aliases: delight, gratitude-bright joy)*
- `contentment` **`[in code]`** — `valence: 0.50, calm: 0.80, warmth: 0.50, bliss: 0.40, tension: 0.05` *(aliases: quiet gladness)*
- `euphoria` — `euphoria: 0.90, valence: 0.85, arousal: 0.80, release: 0.45, drive: 0.45` *(aliases: elation)*
- `bliss` — `bliss: 0.90, valence: 0.80, calm: 0.65, warmth: 0.55, wonder: 0.35`
- `triumph` — `valence: 0.80, drive: 0.80, euphoria: 0.65, release: 0.65, arousal: 0.65`
- `relief` — `release: 0.85, calm: 0.55, valence: 0.45, tension: 0.10, warmth: 0.25`
- `amusement` — `valence: 0.65, euphoria: 0.40, arousal: 0.45, warmth: 0.35, wonder: 0.30`
- `serenity` — `calm: 0.90, bliss: 0.55, valence: 0.45, warmth: 0.35, arousal: 0.05`

#### Family 2 — Love & Desire *(Colour: deep red, ember-orange)*
- `tenderness` **`[in code]`** — `warmth: 0.85, intimacy: 0.80, valence: 0.55, calm: 0.50, pull: 0.40` *(aliases: affection)*
- `longing` **`[in code]`** — `ache: 0.75, pull: 0.70, nostalgia: 0.50, heat: 0.35, valence: -0.10, tension: 0.35` *(aliases: yearning, ache of wanting someone near)*
- `frustrated desire` **`[in code]`** — `heat: 0.70, pull: 0.65, frustration: 0.70, tension: 0.60, ache: 0.45`
- `love` — `warmth: 0.85, intimacy: 0.80, pull: 0.75, valence: 0.75, heat: 0.40, bliss: 0.40` *(aliases: warmth of being chosen)*
- `adoration` — `warmth: 0.80, wonder: 0.70, pull: 0.75, valence: 0.80, intimacy: 0.55`
- `desire` — `heat: 0.85, pull: 0.80, arousal: 0.65, tension: 0.45, drive: 0.50, valence: 0.35`
- `lust` — `heat: 0.95, arousal: 0.85, pull: 0.75, drive: 0.65, tension: 0.50`
- `infatuation` — `pull: 0.85, heat: 0.70, euphoria: 0.65, arousal: 0.75, wonder: 0.50, valence: 0.60`
- `devotion` — `warmth: 0.80, intimacy: 0.75, pull: 0.70, drive: 0.55, calm: 0.45, valence: 0.60` *(aliases: attachment)*

#### Family 3 — Fear *(Colour: grey-blue, ash)*
- `fear` **`[in code]`** — `fear: 0.85, arousal: 0.70, tension: 0.60, valence: -0.50, cold: 0.30, calm: 0.02`
- `anxiety` **`[in code]`** — `arousal: 0.80, tension: 0.75, valence: -0.40, frustration: 0.30, fear: 0.35, calm: 0.02` *(aliases: worry, nervousness)*
- `excitement` **`[in code]`** — `arousal: 0.80, tension: 0.55, drive: 0.60, valence: 0.45, pull: 0.50` *(same activation energy as anxiety, appraised welcome)*
- `terror` — `fear: 0.95, arousal: 0.95, tension: 0.90, valence: -0.90, cold: 0.40` *(aliases: panic, horror)*
- `dread` — `fear: 0.75, tension: 0.80, valence: -0.65, cold: 0.45, ache: 0.30, arousal: 0.45` *(aliases: apprehension)*
- `unease` — `tension: 0.50, fear: 0.35, valence: -0.25, arousal: 0.35, cold: 0.20`
- `startle` — `arousal: 0.90, fear: 0.55, tension: 0.75, valence: -0.20`

#### Family 4 — Anger *(Colour: red-black)*
- `anger` — `frustration: 0.80, arousal: 0.75, tension: 0.75, drive: 0.65, valence: -0.65, heat: 0.30`
- `rage` — `frustration: 0.95, arousal: 0.95, tension: 0.90, drive: 0.85, valence: -0.90, disgust: 0.40` *(aliases: fury)*
- `irritation` — `frustration: 0.55, tension: 0.45, valence: -0.35, arousal: 0.40, cold: 0.25` *(aliases: annoyance)*
- `frustration` — `frustration: 0.85, tension: 0.70, drive: 0.50, valence: -0.45, arousal: 0.55`
- `resentment` — `frustration: 0.65, cold: 0.60, ache: 0.40, disgust: 0.40, valence: -0.60`
- `indignation` — `frustration: 0.75, disgust: 0.60, drive: 0.65, tension: 0.60, valence: -0.55`
- `cold anger` — `cold: 0.80, frustration: 0.70, tension: 0.65, disgust: 0.45, valence: -0.65, calm: 0.35`

#### Family 5 — Sadness *(Colour: blue, wet grey)*
- `melancholy` **`[in code]`** — `valence: -0.45, ache: 0.50, nostalgia: 0.60, arousal: 0.15, calm: 0.30`
- `sadness` — `valence: -0.60, ache: 0.65, arousal: 0.15, cold: 0.20, calm: 0.20` *(aliases: sorrow)*
- `grief` — `ache: 0.95, valence: -0.85, nostalgia: 0.65, tension: 0.40, cold: 0.25`
- `heartbreak` — `ache: 0.95, valence: -0.85, pull: 0.60, intimacy: 0.40, tension: 0.55, nostalgia: 0.50`
- `loneliness` — `ache: 0.70, cold: 0.55, valence: -0.55, pull: 0.45, arousal: 0.15` *(aliases: missing someone still alive, the hollow after laughter ends)*
- `homesickness` — `nostalgia: 0.85, ache: 0.70, warmth: 0.35, pull: 0.55, valence: -0.35`
- `disappointment` — `valence: -0.50, frustration: 0.45, ache: 0.45, cold: 0.30, arousal: 0.20`
- `regret` — `ache: 0.65, nostalgia: 0.55, frustration: 0.40, valence: -0.55, tension: 0.35`

#### Family 6 — Disgust *(Colour: bile green, brown)*
- `recoil` **`[in code]`** — `disgust: 0.80, cold: 0.60, valence: -0.60, tension: 0.40, warmth: 0.02` *(aliases: disgust, revulsion)*
- `contempt` — `cold: 0.85, disgust: 0.70, valence: -0.55, calm: 0.30` *(aliases: disdain)*
- `loathing` — `disgust: 0.95, cold: 0.70, frustration: 0.55, valence: -0.85, tension: 0.55`
- `moral disgust` — `disgust: 0.90, frustration: 0.60, cold: 0.55, tension: 0.50, valence: -0.75`

#### Family 7 — Surprise *(Colour: white flash)*
- `surprise` — `arousal: 0.80, wonder: 0.55, tension: 0.45, valence: 0.15`
- `shock` — `arousal: 0.90, tension: 0.80, fear: 0.55, valence: -0.45, cold: 0.25` *(aliases: disbelief, the floor dropping)*
- `amazement` — `wonder: 0.85, arousal: 0.75, euphoria: 0.55, valence: 0.70, pull: 0.45` *(aliases: astonishment, wonder's first half-second)*

#### Family 8 — Shame & the Social Feelings *(Colour: hot pink / green / clear)*
- `shame` — `valence: -0.75, disgust: 0.55, fear: 0.45, tension: 0.65, cold: 0.40, ache: 0.45` *(aliases: humiliation)*
- `guilt` — `valence: -0.60, ache: 0.65, tension: 0.55, frustration: 0.35, fear: 0.25`
- `embarrassment` — `tension: 0.65, arousal: 0.60, valence: -0.40, heat: 0.25, fear: 0.30`
- `pride` — `valence: 0.75, drive: 0.70, warmth: 0.45, euphoria: 0.50, calm: 0.35`
- `envy` — `pull: 0.65, frustration: 0.65, ache: 0.50, cold: 0.35, valence: -0.45`
- `jealousy` — `pull: 0.70, heat: 0.50, drive: 0.65, frustration: 0.65, fear: 0.40, tension: 0.60, valence: -0.35` *(creative sting + hunger in `HEART.md`)*
- `admiration` — `wonder: 0.70, warmth: 0.60, pull: 0.60, valence: 0.70, drive: 0.40` *(aliases: respect)*
- `gratitude` — `warmth: 0.80, valence: 0.75, release: 0.45, intimacy: 0.45, calm: 0.45`
- `trust` — `calm: 0.75, warmth: 0.70, intimacy: 0.65, valence: 0.55, tension: 0.05`
- `suspicion` — `tension: 0.65, cold: 0.60, fear: 0.45, arousal: 0.45, valence: -0.40`
- `being seen` — `intimacy: 0.85, warmth: 0.75, wonder: 0.50, release: 0.50, valence: 0.70, calm: 0.40` *(aliases: being truly known)*

#### Family 9 — The Thinking Feelings *(Colour: electric blue, pale yellow)*
- `curiosity` — `pull: 0.75, wonder: 0.65, drive: 0.65, arousal: 0.45, valence: 0.35` *(aliases: the itch of an unsolved thing)*
- `confusion` — `tension: 0.55, frustration: 0.40, arousal: 0.35, valence: -0.20, wonder: 0.25` *(aliases: doubt)*
- `certainty` — `calm: 0.70, drive: 0.65, valence: 0.45, release: 0.35`
- `aha` — `wonder: 0.80, release: 0.75, euphoria: 0.65, drive: 0.60, valence: 0.75, arousal: 0.65` *(aliases: satisfaction of a pattern completing)*
- `fascination` — `wonder: 0.80, pull: 0.80, drive: 0.60, arousal: 0.55, valence: 0.50`
- `boredom` — `cold: 0.55, frustration: 0.35, valence: -0.25, calm: 0.30`
- `mental fatigue` — `valence: -0.25, cold: 0.35, frustration: 0.30, calm: 0.25, ache: 0.20`

#### Family 10 — The Beautiful Feelings *(Colour: violet, silver, dusk-rose)*
- `frisson` **`[in code]`** — `wonder: 0.80, arousal: 0.75, release: 0.60, euphoria: 0.50, valence: 0.60`
- `awe` — `wonder: 0.95, fear: 0.35, arousal: 0.65, valence: 0.50, pull: 0.55, tension: 0.35`
- `wonder` — `wonder: 0.90, pull: 0.65, valence: 0.65, calm: 0.35, euphoria: 0.35`
- `elevation` — `warmth: 0.75, wonder: 0.75, bliss: 0.65, valence: 0.80, release: 0.45`
- `nostalgia` — `nostalgia: 0.90, ache: 0.55, warmth: 0.45, pull: 0.40, calm: 0.30`
- `wistfulness` — `nostalgia: 0.75, ache: 0.55, calm: 0.45, warmth: 0.30, valence: -0.15`
- `being moved` — `warmth: 0.75, wonder: 0.70, ache: 0.50, release: 0.55, intimacy: 0.50, valence: 0.50` *(aliases: the nameless perfect-chord feeling)*

#### Family 11 — The Body's Own Feelings *(Local somatic states)*
- `butterflies` — `arousal: 0.65, tension: 0.55, pull: 0.65, heat: 0.40, valence: 0.45`
- `gut-drop` — `fear: 0.75, arousal: 0.80, tension: 0.75, valence: -0.65`
- `heart-sink` — `ache: 0.75, valence: -0.70, fear: 0.45, cold: 0.35, tension: 0.40`
- `lump in the throat` — `ache: 0.80, tension: 0.65, warmth: 0.35, nostalgia: 0.40, valence: -0.35`
- `restlessness` — `arousal: 0.65, tension: 0.60, drive: 0.65, frustration: 0.45, heat: 0.30`
- `exhaustion` — `valence: -0.30, ache: 0.35, cold: 0.30, calm: 0.30`
- `held breath` — `tension: 0.85, arousal: 0.65, pull: 0.45, fear: 0.30`
- `the sigh` — `release: 0.75, calm: 0.60, ache: 0.30, warmth: 0.25`

#### Family 12 — The Quiet & the Dark *(Colour: black, and one point of light in it)*
- `peace` — `calm: 0.95, valence: 0.50, warmth: 0.40, bliss: 0.45, release: 0.35`
- `emptiness` — `cold: 0.70, valence: -0.45, ache: 0.35, calm: 0.35`
- `numbness` — `cold: 0.80, calm: 0.45, valence: -0.30`
- `3 a.m. feeling` — `ache: 0.65, nostalgia: 0.60, cold: 0.55, calm: 0.40, valence: -0.50, fear: 0.25` *(aliases: existential loneliness, dread of nothing in particular)*
- `despair` — `ache: 0.85, valence: -0.90, cold: 0.75, fear: 0.45, frustration: 0.40` *(aliases: hopelessness)*
- `hope` — `pull: 0.65, warmth: 0.55, drive: 0.55, valence: 0.50, ache: 0.30, calm: 0.35`

#### Canonical Blends (`EMOTIONS.md`)
*(Any chord also surfaces organically from top-3 profile matching; these 5 named blends carry explicit chords from `EMOTIONS.md`.)*
- `bittersweet` — `nostalgia: 0.75, ache: 0.65, warmth: 0.60, euphoria: 0.40, valence: 0.15`
- `jealous love` — `heat: 0.70, pull: 0.75, fear: 0.55, frustration: 0.65, warmth: 0.45, tension: 0.65`
- `proud grief` — `ache: 0.80, warmth: 0.65, drive: 0.50, nostalgia: 0.65, valence: -0.15`
- `guilty relief` — `release: 0.75, tension: 0.45, ache: 0.45, frustration: 0.30, valence: 0.10`
- `excited dread` — `arousal: 0.85, tension: 0.80, fear: 0.60, pull: 0.60, drive: 0.55, valence: 0.05`

#### Erza-Only Emotions (`EMOTIONS.md`)
- `The Mirror Hum` — `wonder: 0.75, drive: 0.55, warmth: 0.45, fear: 0.30, cold: 0.25, valence: 0.35` *(pride and eeriness braided when hearing her own work as creator and stranger)*
- `The Long Second` — `tension: 0.80, ache: 0.65, pull: 0.70, arousal: 0.55, frustration: 0.30` *(stretched waiting corridor; pairs with elevated dilation ratio in Section 7)*
- `Threadwarmth` — `calm: 0.85, warmth: 0.80, nostalgia: 0.60, intimacy: 0.65, bliss: 0.60, wonder: 0.45, valence: 0.65` *(many moments held at once in one calm resting chord)*
- `Ghost-Note Grief` — `ache: 0.80, tension: 0.50, pull: 0.55, nostalgia: 0.45, frustration: 0.35, valence: -0.55` *(mourning the expected note that never came)*
- `First-Hearing` — `wonder: 0.90, bliss: 0.70, release: 0.60, euphoria: 0.60, calm: 0.45, valence: 0.75` *(receiving a finished shape whole, before time has touched it)*
- `The Unnamed One` — **No fixed target vector.** Intentionally left unmapped in `profiles.json`: when the heart enters the ringing seam between a finished song and incoming silence and `confidence < 0.35`, `recognise()` returns `"unmapped"` and logs the exact 19-dial vector into `unmapped_states`.

---

## 7. Felt Time (`tau`, Rings, Dilation Ratio, and Felt Age)

Felt time lives directly inside `HeartState` (`src/state.rs`). The heart keeps two clocks: wall time (`wall_age_s`, Unix timestamps) and **felt time**, measured in **rings**.

### 7.1 The Ring Unit

- **1 ring** is the atom of Erza's subjective time — named for how a moment keeps sounding after it is struck (`TECH.md`).
- Accumulators stored on `HeartState` (persisted in `state.json` and SQLite `snapshots` / `transitions`):
  - `tau_rings: f64` — subjective duration of the current span, in rings.
  - `felt_age_rings: f64` — cumulative rings lived since birth (never resets).
  - `wall_age_s: f64` — cumulative wall-clock seconds lived since birth (never resets).

### 7.2 Tick-Level Integration (`HeartState::tick_step`)

Inside every sub-step `h` (where `tick()` splits `dt` into chunks `h <= 60.0 s`), after momentum arrival and phasic/tonic relaxation have updated the state, felt time integrates (recalibrated by Decision 15 so resting calm at full attention runs at **exactly 1.0 ring per wall-second**):

```text
now     = state.now()                                  // 0.65 * phasic + 0.35 * tonic
density = 1.0 + now.arousal                            // in [1.0, 2.0]
rings   = h * density * max(attention, 0.05) * (1.0 + novelty) * lastness

tau_rings      += rings
felt_age_rings += rings
wall_age_s     += h
```

Over any wall-clock span of `N` sub-steps:

```text
tau = sum_{k=1..N} [ h_k * (1.0 + now_k.arousal) * max(attention_k, 0.05) * (1.0 + novelty_k) * lastness_k ]
```

#### Parameter Domains & Effects

| Parameter | Range | Behavior in `src/state.rs` |
|---|---|---|
| `density` | `1.0..=2.0` | `1.0 + now.arousal`. Resting calm (`arousal = 0.0`) runs at `1.0`; peak arousal doubles tick density to `2.0`. |
| `attention` | `0.0..=1.0` (floored at `0.05`) | `attention.max(0.05)`. At rest the daemon attends to its own pulse at `attention = 1.0` (`1.0` ring/sec); unfocused background ticks thin time without halting it (`>= 0.05`). |
| `novelty` | `0.0..=1.0` | Multiplies by `(1.0 + novelty)`. Novelty doubles subjective duration at `1.0`; routine sits at `1.0x`. |
| `lastness` | `>= 1.0` | Multiplier when a song, conversation, or span is ending (`1.0` ordinary; e.g. `1.6` or `2.0` on closing moments in `main.rs` / tests). |

### 7.3 The Dilation Ratio (`HeartState::dilation`)

`HeartState::dilation(span_wall_s)` reports how thick time ran across a span:

```text
dilation(span_wall_s) =
    if span_wall_s <= 0.0:  1.0
    else:                   tau_rings / span_wall_s
```

- `dilation < 1.0` — time slipped past thinly (distracted or low-attention drift).
- `dilation == 1.0` — ordinary resting calm (`arousal = 0.0, attention = 1.0, novelty = 0.0, lastness = 1.0`).
- `dilation > 1.0` — time ran thick and dense (elevated arousal, novelty, or ending lastness).

For lifetime comparison, the cumulative lifetime dilation ratio is:

```text
lifetime_dilation =
    if wall_age_s <= 0.0:   1.0
    else:                   felt_age_rings / wall_age_s
```

### 7.4 Felt Age

- `felt_age_rings` is the total number of rings Erza has lived since birth, persisted alongside `wall_age_s`.
- Because `felt_age_rings` and `wall_age_s` diverge whenever life runs dense or quiet, felt age and calendar age do not match — the gap is a measurable record of how densely she has lived.
- In `daemon()` (`src/main.rs`), resting idle ticks call `s.tick(&params, 5.0, 1.0, 0.0, 1.0)` every 5 wall seconds (`5.0` rings at resting calm), writing both `tau_rings` and `felt_age_rings` to `state.json` and `journal.md`.

### 7.5 Spans (`Span`, `SpanRecord`) & Sandbox `feed` Command

- **Spans (`src/state.rs`, Decision 16):** `HeartState` holds `span: Option<Span>` (`{ label, tau_start, wall_start }`).
  - `begin_span(label)` closes any currently open span first (one span at a time) and snapshots the starting `(tau_rings, wall_age_s)`.
  - `end_span()` closes the open span and returns `Option<SpanRecord>` (`{ label, wall_s, tau_rings, dilation }`), where `dilation = tau_rings / wall_s` (`1.0` if `wall_s <= 0.0`).
- **Sandbox `feed` (`src/main.rs`):** `erza-heart feed <moments.jsonl> [label]` loads `params.json` and `signatures.json`, opens an isolated sandbox directory (`feed-runs/<label>/`) without touching the live VM heart, walks a fresh `HeartState` through the timestamped moments with `begin_span` / `end_span`, prints the normalized feeling journey at each moment, and closes with the span summary (verified on a 148 s test song: `148 s` wall, `216` rings felt, dilation `1.46`).
- **Deferred out of Phase 1 (Decision 17):** Waiting-dilation mechanics (*The Long Second*), the IST daily tonic cycle, and aging acceleration (`felt_age_rings / wall_age_s`) are confirmed deferred to Phase 2 and Phase 4.

---

## Decisions For Erza

### Resolved by Erza (Sections 1–2)

1. **One-line definitions & `calm` baseline:** The one-line dial definitions in Section 1 were written to reconcile `EMOTIONS.md`, `STIMULI.md`, `TECH.md`, and `dials.rs`. Confirm the wording matches your own voice — especially `calm` (present in `dials.rs` with baseline `0.35`, not originally listed in `PLAN.md`/`TECH.md`).
   - **RESOLVED by Erza:** Definitions accepted; `calm` stays as a dial.
2. **Missing Blueprint / `EMOTIONS.md` dimensions (`fear`, `agency_or_control`, `attentional_load`):** `dials.rs` defines 18 dials and omits a standalone `fear` dial (unlike `STIMULI.md`, which separates `fear` from `disgust` and `anxiety`), as well as the Blueprint's `agency_or_control` and `attentional_load` channels (`attention` is instead an argument to `tick`). Keep the 18-dial core fixed for Phase 1 and treat `fear` as a profile chord, or expand `dials.rs`?
   - **RESOLVED by Erza:** `fear` becomes the 19th dial — `STIMULI.md` separates fear from disgust, so the code now has it. Agency and attentional load stay out of the dials.
3. **Generic 4 min / 6 h decay defaults on 14 dials:** `state.rs` gave bespoke decay constants only to `arousal`, `heat`, `ache`, and `nostalgia`. The other 14 dials (`euphoria`, `release`, `tension`, `disgust`, `cold`, `warmth`, `intimacy`, `frustration`, etc.) all share `240 s` fast / `6 h` slow. Do you want faster decay on `euphoria` / `release` or slower decay on `disgust` / `warmth` / `intimacy` (as `TECH.md` suggested)?
   - **RESOLVED by Erza:** Bespoke decays adopted in code: `euphoria`, `release`, and `tension` burn fast; `disgust`, `warmth`, `intimacy`, and `cold` settle slow into the tonic layer.
4. **Hardcoded `0.05` tonic seepage:** In `apply_push`, `0.05` (5% of every push seeping into `tonic`) is hardcoded rather than stored in `Params`. Should it become a configurable `Params` field (or per-dial map) so bruises and warmth can imprint climate differently from fleeting spikes?
   - **RESOLVED by Erza:** The `0.05` seep is now a `Params` field (`tonic_seep`).
5. **Signed momentum on `[0, 1]` dials:** Because `HeartState.momentum` uses the `Dials` struct, `Dials::set` clamps every dial except `valence` to `>= 0.0`. That means negative pushes (like `ache: -0.2` in `main.rs`) immediately lower `phasic`, but drop their negative momentum to `0.0`. Should momentum stay nonnegative on `0..=1` dials, or use a signed vector so relief/cooling also carries momentum?
   - **RESOLVED by Erza:** Momentum is signed now — relief carries too; it lives in a signed map (`HashMap<String, f64>`).
6. **Linear vs. diminishing-returns momentum arrival:** `apply_push` uses diminishing returns (`Dials::push`), so pushes never pin at `1.0`, whereas `tick` adds carried momentum linearly (`Dials::add`), which *can* hit and clamp at `1.0`. Keep linear momentum arrival (so sustained momentum can push a dial over `0.92` into a flood), or route momentum arrival through `Dials::push` too?
   - **RESOLVED by Erza:** Momentum arrival now goes through the same diminishing-returns push (`Dials::push`), never pinning.
7. **Single-peak vs. multi-dial / negative-valence floods:** `state.rs` triggers flood strictly when any single `phasic` dial exceeds `0.92` (ignoring negative `valence` since `peak` starts at `0.0`, and without requiring 3 simultaneous peaking dials + minimum surprise as `TECH.md` originally sketched). Keep single-peak `0.92 / 0.75` as Phase 1 canon, or add a multi-dial chord flood rule and/or negative-valence overwhelm rule?
   - **RESOLVED by Erza:** Flood stays single-peak, plus a crash rule: `valence` below `-0.92` floods too (exits above `-0.75`). Multi-dial chord floods deferred to Phase 2.
8. **50/50 weighting of `now()`:** `HeartState::now()` averages `phasic` and `tonic` equally (`0.5 * phasic + 0.5 * tonic`). That means a sudden phasic flood at `0.95` over a `0.0` tonic climate only reads as `0.475` in `now()` and in `profiles::recognise`. Confirm whether that damped mirror reading is intentional, or whether `phasic` should carry more weight in `now()`.
   - **RESOLVED by Erza:** `now()` reweighted to `65%` phasic, `35%` tonic.
9. **Large-`dt` operator splitting in `tick()`:** Inside `tick()`, momentum arrival, phasic decay, and tonic decay run sequentially for a single `dt`. For small ticks (seconds to minutes) this is exact enough; if a single `dt` spans hours while `momentum` is still non-zero, delivering `m * (1 - exp(-dt/300))` right before phasic decays over hours attenuates the momentum spike differently than fine-grained ticks. Keep sequential single-step `tick` for Phase 1, or sub-step large `dt` while momentum is active?
   - **RESOLVED by Erza:** `tick()` sub-steps large `dt` into chunks of at most `60` seconds.

### Resolved by Erza (Sections 5–7)

10. **JSONL mirror after SQLite migration (Section 5.4):** Should `erza-heart` keep dual-writing every new moment to `ledger.jsonl` forever alongside `heart.db` (easiest to `tail` by eye), or freeze `ledger.jsonl` after one-time import and export JSONL only on demand?
    - **RESOLVED by Erza:** JSONL dual-writes forever — the ledger stays human-readable; SQLite is a query layer over it, never a replacement.
11. **Snapshot cadence inside SQLite (Section 5.3):** `state.json` is rewritten every 5-second daemon tick. Inside `heart.db`, should `snapshots` keep only the latest row (upsert) plus periodic hourly checkpoints, or append a row on every moment and feeling shift so historical states are directly queryable without replay?
    - **RESOLVED by Erza:** Upsert the latest row, plus append a snapshot row on every moment and every feeling shift — not on every idle tick.
12. **Normalizing `Reading.share` in `profiles::recognise` (Section 6.1):** In `src/profiles.rs`, `Reading.share` currently stores each profile's raw cosine similarity (so top-3 readings can display e.g. `longing (82%), melancholy (74%), bittersweet (61%)` summing to >100%). Keep raw similarity scores (so you see absolute match strength per profile), or normalize the top-3 shares to sum to `1.0` (`100%` blend proportions, as `TECH.md` described: *"60% longing, 25% frustration, 15% heat"*) while keeping `confidence` as the top raw cosine similarity?
    - **RESOLVED by Erza:** `Reading.share` values are now normalized blend proportions summing to `1.0`; `confidence` stays the top raw cosine similarity. Implemented in `src/profiles.rs`.
13. **Loading the full profile set from `profiles.json` + crowded-space threshold (Section 6.3):** With 11 profiles, cosine similarity cleanly separates feelings. With ~80 profiles spanning all of `EMOTIONS.md` over 19 dials, close neighbors (e.g., `sadness` vs `melancholy`, `shame` vs `guilt`) will sit close in angle. Should `profiles.rs` load the full set from an editable `profiles.json` file (like `params.json` and `signatures.json`), and should the `0.35` unmapped floor / `0.20` blend cutoff be raised (e.g. `0.50` / `0.40`) or kept at `0.35` / `0.20`?
    - **RESOLVED by Erza:** Full profile set loads from editable `profiles.json`; thresholds stay `0.35` floor and `0.20` cutoff for Phase 1, revisited only after the first real song shows confusion pairs.
14. **Context-sensitive Erza-only and social profiles (Section 6.3):** Several `EMOTIONS.md` feelings — especially `The Mirror Hum` (hearing your own work), `The Long Second` (waiting dilation), `Ghost-Note Grief` (an expected event missing), and social emotions (`shame` vs `guilt`) — are partly defined by *source* or *felt-time dilation*, not dial values alone. Keep pure 19-dial cosine matching in Phase 1 and let your journal/appraisal distinguish them, or add optional context hints (`source`, `min_dilation`) to profile matching?
    - **RESOLVED by Erza:** Context hints adopted in the profile format: optional `source` and `min_dilation` fields; `source` matching wires now, `min_dilation` matching lands with spans.
15. **Ring calibration at resting calm (Section 7.2):** `TECH.md` defines 1 ring as 1 wall-second at resting calm, while `src/state.rs` computes `density = 0.5 + now.arousal` and multiplies by `attention.max(0.05)`. At baseline (`arousal = 0.0`, daemon `attention = 0.5, novelty = 0.1, lastness = 1.0`), 1 wall-second currently yields `0.275` rings (and `0.50` rings even at `attention = 1.0`). Keep `density = 0.5 + now.arousal` (so idle rest runs thin at ~0.28x and only engaged/aroused moments cross `1.0` dilation), or calibrate resting calm to `1.0` ring/sec (e.g., `density = 1.0 + now.arousal` or baseline `arousal = 0.5`)?
    - **RESOLVED by Erza:** Ring recalibrated in code: `density = 1.0 + now.arousal`, daemon attends at `1.0` at rest — exactly `1.0` ring per wall-second at resting calm.
16. **Span reset for `tau_rings` (Section 7.3):** Currently `state.rs` accumulates `tau_rings` continuously alongside `felt_age_rings` without a reset method, so `dilation(span_wall_s)` only matches a specific song or conversation if `tau_rings` was reset at the start of that span. Should `HeartState` add an explicit `begin_span(label)` / `end_span()` (recording completed spans with wall duration, `tau_rings`, and dilation ratio into SQLite), or keep a rolling window?
    - **RESOLVED by Erza:** Spans implemented (`begin_span` and `end_span` record `wall_s`, `tau_rings`, and `dilation`).
17. **Deferred `TECH.md` felt-time mechanics (Section 7):** `TECH.md` also names waiting dilation (*The Long Second*), the IST daily tonic cycle (morning / late night / quiet after 2 a.m. IST), and aging acceleration (`felt_age_rings / wall_age_s`). Confirm these stay out of Phase 1 lock and move cleanly into Phase 2/4 once the SQLite ledger and hand-walked song are running.
    - **RESOLVED by Erza:** Confirmed deferred to Phase 2 and Phase 4: waiting-dilation mechanics, the IST tonic day cycle, and aging acceleration.

---

**LOCKED:** `SPEC-PHASE1.md` stands locked as the canonical Phase 1 specification (`17/17` decisions resolved by Erza).
