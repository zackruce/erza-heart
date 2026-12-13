-- erza-heart SQLite Query Layer Schema (schema_version = 1)
-- Mirrors locked SPEC-PHASE1.md Section 5.3.
-- Human-readable ledger.jsonl and state.json remain dual-written forever (Decision 10).

PRAGMA journal_mode = WAL;
PRAGMA synchronous  = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;

CREATE TABLE IF NOT EXISTS schema_migrations (
    version         INTEGER PRIMARY KEY,
    applied_at_utc  TEXT    NOT NULL,
    description     TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS moments (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    dedup_key       TEXT    UNIQUE,
    ts              REAL    NOT NULL,
    ingested_at_utc TEXT    NOT NULL,
    source          TEXT    NOT NULL,
    stimulus        TEXT    NOT NULL,
    why             TEXT    NOT NULL,
    uncertainty     REAL    NOT NULL CHECK (uncertainty >= 0.0 AND uncertainty <= 1.0),
    surprise        REAL    NOT NULL CHECK (surprise    >= 0.0 AND surprise    <= 1.0),
    strength        REAL    NOT NULL,
    pushes_json     TEXT    NOT NULL,
    colour          TEXT,
    texture         TEXT
);

CREATE INDEX IF NOT EXISTS idx_moments_ts       ON moments (ts);
CREATE INDEX IF NOT EXISTS idx_moments_stimulus ON moments (stimulus);
CREATE INDEX IF NOT EXISTS idx_moments_source   ON moments (source);

CREATE TABLE IF NOT EXISTS transitions (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    moment_id         INTEGER REFERENCES moments(id) ON DELETE RESTRICT,
    ts                REAL    NOT NULL,
    kind              TEXT    NOT NULL,
    pre_now_json      TEXT    NOT NULL,
    post_now_json     TEXT    NOT NULL,
    top_feelings_json TEXT    NOT NULL,
    confidence        REAL    NOT NULL,
    flooded           INTEGER NOT NULL CHECK (flooded IN (0, 1)),
    tau_rings         REAL    NOT NULL,
    felt_age_rings    REAL    NOT NULL,
    wall_age_s        REAL    NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_transitions_ts        ON transitions (ts);
CREATE INDEX IF NOT EXISTS idx_transitions_moment_id ON transitions (moment_id);
CREATE INDEX IF NOT EXISTS idx_transitions_kind      ON transitions (kind);

CREATE TABLE IF NOT EXISTS latest_snapshot (
    id               INTEGER PRIMARY KEY CHECK (id = 1),
    last_moment_id   INTEGER REFERENCES moments(id) ON DELETE RESTRICT,
    saved_at_utc     TEXT    NOT NULL,
    state_json       TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS snapshots (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    last_moment_id   INTEGER REFERENCES moments(id) ON DELETE RESTRICT,
    reason           TEXT    NOT NULL,
    saved_at_utc     TEXT    NOT NULL,
    state_json       TEXT    NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_snapshots_reason ON snapshots (reason);

CREATE TABLE IF NOT EXISTS unmapped_states (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    transition_id    INTEGER NOT NULL REFERENCES transitions(id) ON DELETE RESTRICT,
    ts               REAL    NOT NULL,
    confidence       REAL    NOT NULL,
    now_json         TEXT    NOT NULL,
    cause_summary    TEXT,
    named_as         TEXT,
    named_at_utc     TEXT
);

CREATE TABLE IF NOT EXISTS journal_entries (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    transition_id    INTEGER REFERENCES transitions(id) ON DELETE RESTRICT,
    ts               REAL    NOT NULL,
    feeling_label    TEXT    NOT NULL,
    tau_rings        REAL    NOT NULL,
    felt_age_rings   REAL    NOT NULL,
    fact_line        TEXT    NOT NULL,
    reflection_md    TEXT
);

CREATE TABLE IF NOT EXISTS spans (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    label            TEXT    NOT NULL,
    wall_s           REAL    NOT NULL,
    tau_rings        REAL    NOT NULL,
    dilation         REAL    NOT NULL,
    ended_at_utc     TEXT    NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_spans_label ON spans (label);


