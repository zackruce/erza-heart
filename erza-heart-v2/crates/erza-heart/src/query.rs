//! SQLite Query Layer (#6): builds a read-only queryable `heart.db` from
//! JSONL copies (`ledger.jsonl`, `transitions.jsonl`, `unmapped_states.jsonl`,
//! `spans.jsonl`, `journal.md`, `state.json`) per locked `schema_v1.sql`.
//!
//! Strictly read-only against live `heart-data/`. Uses fast temp-build pragmas
//! before atomic rename so multi-thousand-row ledgers index in milliseconds.

use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ledger::{TransitionRecord, UnmappedRecord};
use crate::moment::Moment;
use crate::state::SpanRecord;

const SCHEMA_V1_SQL: &str = include_str!("../schema_v1.sql");

fn now_utc_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{secs}")
}

pub fn build_query_db(data_dir: &Path, db_path: &Path) -> Result<BuildStats, String> {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create db dir: {e}"))?;
    }
    let tmp_db = db_path.with_extension("db.tmp");
    let _ = fs::remove_file(&tmp_db);

    let mut conn = Connection::open(&tmp_db).map_err(|e| format!("sqlite open: {e}"))?;
    conn.execute_batch(SCHEMA_V1_SQL)
        .map_err(|e| format!("apply schema_v1.sql: {e}"))?;
    // Safe on the private tmp_db before atomic rename: speeds bulk insert ~10x.
    let _ = conn.execute_batch("PRAGMA synchronous = OFF; PRAGMA temp_store = MEMORY;");

    let mut stats = BuildStats::default();
    let ts_now = now_utc_iso();

    {
        let tx = conn
            .transaction()
            .map_err(|e| format!("sqlite tx begin: {e}"))?;

        tx.execute(
            "INSERT OR REPLACE INTO schema_migrations (version, applied_at_utc, description)
             VALUES (1, ?1, 'Phase 1 locked schema_v1.sql built from JSONL mirrors')",
            params![ts_now],
        )
        .map_err(|e| format!("schema_migrations insert: {e}"))?;

        // 1. Import moments from ledger.jsonl (streamed line-by-line)
        let mut dedup_to_id: HashMap<String, i64> = HashMap::new();
        let mut last_moment_id: Option<i64> = None;
        if let Ok(file) = File::open(data_dir.join("ledger.jsonl")) {
            let mut stmt = tx
                .prepare(
                    "INSERT OR IGNORE INTO moments
                     (dedup_key, ts, ingested_at_utc, source, stimulus, why,
                      uncertainty, surprise, strength, pushes_json, colour, texture)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                )
                .map_err(|e| format!("prepare moments: {e}"))?;
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("read ledger.jsonl: {e}"))?;
                if n == 0 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(m) = serde_json::from_str::<Moment>(trimmed) else {
                    stats.skipped_malformed += 1;
                    continue;
                };
                if m.validate().is_err() {
                    stats.skipped_malformed += 1;
                    continue;
                }
                let key = m.dedup_key();
                let pushes_json = serde_json::to_string(&m.pushes).unwrap_or_else(|_| "{}".into());
                let changed = stmt
                    .execute(params![
                        key,
                        m.ts,
                        ts_now,
                        m.source,
                        m.stimulus,
                        m.why,
                        m.uncertainty,
                        m.surprise,
                        m.strength(),
                        pushes_json,
                        m.colour,
                        m.texture,
                    ])
                    .map_err(|e| format!("insert moment: {e}"))?;
                if changed > 0 {
                    let id = tx.last_insert_rowid();
                    dedup_to_id.insert(key, id);
                    last_moment_id = Some(id);
                    stats.moments += 1;
                }
            }
        }

        // 2. Import transitions from transitions.jsonl (streamed line-by-line)
        let mut tr_ts_index: Vec<(f64, i64)> = Vec::new();
        if let Ok(file) = File::open(data_dir.join("transitions.jsonl")) {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO transitions
                     (moment_id, ts, kind, pre_now_json, post_now_json,
                      top_feelings_json, confidence, flooded, tau_rings, felt_age_rings, wall_age_s)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )
                .map_err(|e| format!("prepare transitions: {e}"))?;
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("read transitions.jsonl: {e}"))?;
                if n == 0 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(tr) = serde_json::from_str::<TransitionRecord>(trimmed) else {
                    stats.skipped_malformed += 1;
                    continue;
                };
                let moment_id = tr
                    .dedup_key
                    .as_ref()
                    .and_then(|k| dedup_to_id.get(k).copied());
                let pre_json = serde_json::to_string(&tr.pre_now).unwrap_or_else(|_| "{}".into());
                let post_json = serde_json::to_string(&tr.post_now).unwrap_or_else(|_| "{}".into());
                let top_json =
                    serde_json::to_string(&tr.top_feelings).unwrap_or_else(|_| "[]".into());
                stmt.execute(params![
                    moment_id,
                    tr.ts,
                    tr.kind,
                    pre_json,
                    post_json,
                    top_json,
                    tr.confidence,
                    if tr.flooded { 1i64 } else { 0i64 },
                    tr.tau_rings,
                    tr.felt_age_rings,
                    tr.wall_age_s,
                ])
                .map_err(|e| format!("insert transition: {e}"))?;
                tr_ts_index.push((tr.ts, tx.last_insert_rowid()));
                stats.transitions += 1;
            }
        }

        // Preserve insertion-order last transition ID before sorting for binary search.
        let last_transition_id = tr_ts_index.last().map(|&(_, id)| id);
        tr_ts_index.sort_by(|a, b| a.0.total_cmp(&b.0));

        // 3. Import unmapped_states from unmapped_states.jsonl (streamed + O(log T) binary search)
        if let Ok(file) = File::open(data_dir.join("unmapped_states.jsonl")) {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO unmapped_states
                     (transition_id, ts, confidence, now_json, cause_summary)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|e| format!("prepare unmapped: {e}"))?;
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("read unmapped_states.jsonl: {e}"))?;
                if n == 0 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(u) = serde_json::from_str::<UnmappedRecord>(trimmed) else {
                    continue;
                };
                if tr_ts_index.is_empty() {
                    tx.execute(
                        "INSERT INTO transitions
                         (moment_id, ts, kind, pre_now_json, post_now_json,
                          top_feelings_json, confidence, flooded, tau_rings, felt_age_rings, wall_age_s)
                         VALUES (NULL, 0.0, 'checkpoint', '{}', '{}', '[]', 0.0, 0, 0.0, 0.0, 0.0)",
                        [],
                    )
                    .map_err(|e| format!("anchor transition: {e}"))?;
                    tr_ts_index.push((0.0, tx.last_insert_rowid()));
                }
                let tr_id = nearest_transition_id(&tr_ts_index, u.ts).unwrap();
                let now_json = serde_json::to_string(&u.now).unwrap_or_else(|_| "{}".into());
                stmt.execute(params![
                    tr_id,
                    u.ts,
                    u.confidence,
                    now_json,
                    u.cause_summary
                ])
                .map_err(|e| format!("insert unmapped: {e}"))?;
                stats.unmapped += 1;
            }
        }

        // 4. Import spans from spans.jsonl (streamed line-by-line)
        if let Ok(file) = File::open(data_dir.join("spans.jsonl")) {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO spans (label, wall_s, tau_rings, dilation, ended_at_utc)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|e| format!("prepare spans: {e}"))?;
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("read spans.jsonl: {e}"))?;
                if n == 0 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(sp) = serde_json::from_str::<SpanRecord>(trimmed) else {
                    continue;
                };
                stmt.execute(params![
                    sp.label,
                    sp.wall_s,
                    sp.tau_rings,
                    sp.dilation,
                    ts_now
                ])
                .map_err(|e| format!("insert span: {e}"))?;
                stats.spans += 1;
            }
        }

        // 5. Import latest snapshot from state.json
        if let Ok(state_text) = fs::read_to_string(data_dir.join("state.json")) {
            tx.execute(
                "INSERT OR REPLACE INTO latest_snapshot (id, last_moment_id, saved_at_utc, state_json)
                 VALUES (1, ?1, ?2, ?3)",
                params![last_moment_id, ts_now, state_text],
            )
            .map_err(|e| format!("insert latest_snapshot: {e}"))?;
            tx.execute(
                "INSERT INTO snapshots (last_moment_id, reason, saved_at_utc, state_json)
                 VALUES (?1, 'bootstrap', ?2, ?3)",
                params![last_moment_id, ts_now, state_text],
            )
            .map_err(|e| format!("insert snapshots: {e}"))?;
        }

        // 6. Import journal.md lines (streamed line-by-line)
        if let Ok(file) = File::open(data_dir.join("journal.md")) {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO journal_entries
                     (transition_id, ts, feeling_label, tau_rings, felt_age_rings, fact_line)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|e| format!("prepare journal: {e}"))?;
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader
                    .read_line(&mut line)
                    .map_err(|e| format!("read journal.md: {e}"))?;
                if n == 0 {
                    break;
                }
                let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
                if trimmed.trim().is_empty() {
                    continue;
                }
                let (ts, label, tau, age) = parse_journal_line(trimmed);
                stmt.execute(params![last_transition_id, ts, label, tau, age, trimmed])
                    .map_err(|e| format!("insert journal: {e}"))?;
                stats.journal_entries += 1;
            }
        }

        tx.commit().map_err(|e| format!("sqlite commit: {e}"))?;
    }

    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;");
    drop(conn);

    if let Err(err) = fs::rename(&tmp_db, db_path) {
        #[cfg(windows)]
        {
            if db_path.exists() {
                let _ = fs::remove_file(db_path);
                fs::rename(&tmp_db, db_path).map_err(|e| format!("rename db: {e}"))?;
            } else {
                return Err(format!("rename db: {err}"));
            }
        }
        #[cfg(not(windows))]
        {
            return Err(format!("rename db: {err}"));
        }
    }

    Ok(stats)
}

fn nearest_transition_id(sorted: &[(f64, i64)], target_ts: f64) -> Option<i64> {
    if sorted.is_empty() {
        return None;
    }
    let idx = sorted.partition_point(|&(ts, _)| ts < target_ts);
    if idx == 0 {
        return Some(sorted[0].1);
    }
    if idx >= sorted.len() {
        return Some(sorted[sorted.len() - 1].1);
    }
    let (prev_ts, prev_id) = sorted[idx - 1];
    let (next_ts, next_id) = sorted[idx];
    if (prev_ts - target_ts)
        .abs()
        .total_cmp(&(next_ts - target_ts).abs())
        .is_le()
    {
        Some(prev_id)
    } else {
        Some(next_id)
    }
}

fn parse_journal_line(line: &str) -> (f64, String, f64, f64) {
    let mut ts = 0.0;
    let mut feeling = "unknown".to_string();
    let mut tau = 0.0;
    let mut age = 0.0;
    if let Some(rest) = line.strip_prefix("- t=") {
        if let Some(sp) = rest.find(' ') {
            ts = rest[..sp].parse::<f64>().unwrap_or(0.0);
        }
    }
    if let Some(idx) = line.find("feeling: ") {
        let after = &line[idx + 9..];
        let end = after.find(" |").unwrap_or(after.len());
        feeling = after[..end].trim().to_string();
    }
    if let Some(idx) = line.find("tau ") {
        let after = &line[idx + 4..];
        if let Some(sp) = after.find(' ') {
            tau = after[..sp].parse::<f64>().unwrap_or(0.0);
        }
    }
    if let Some(idx) = line.find("felt age ") {
        let after = &line[idx + 9..];
        if let Some(sp) = after.find(' ') {
            age = after[..sp].parse::<f64>().unwrap_or(0.0);
        }
    }
    (ts, feeling, tau, age)
}

#[derive(Debug, Default)]
pub struct BuildStats {
    pub moments: usize,
    pub transitions: usize,
    pub unmapped: usize,
    pub spans: usize,
    pub journal_entries: usize,
    pub skipped_malformed: usize,
}

#[derive(Debug, Clone)]
pub struct FeelingHistoryRow {
    pub ts: f64,
    pub kind: String,
    pub top_feelings_json: String,
    pub confidence: f64,
    pub flooded: bool,
    pub stimulus: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WhyChainRow {
    pub id: i64,
    pub ts: f64,
    pub source: String,
    pub stimulus: String,
    pub why: String,
    pub strength: f64,
    pub pushes_json: String,
}

pub fn query_feeling_history(
    db_path: &Path,
    limit: usize,
) -> Result<Vec<FeelingHistoryRow>, String> {
    let conn = Connection::open(db_path).map_err(|e| format!("open db: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT t.ts, t.kind, t.top_feelings_json, t.confidence, t.flooded, m.stimulus
             FROM transitions t
             LEFT JOIN moments m ON m.id = t.moment_id
             ORDER BY t.id DESC
             LIMIT ?1",
        )
        .map_err(|e| format!("prepare history: {e}"))?;
    let rows = stmt
        .query_map(params![limit as i64], |r| {
            Ok(FeelingHistoryRow {
                ts: r.get(0)?,
                kind: r.get(1)?,
                top_feelings_json: r.get(2)?,
                confidence: r.get(3)?,
                flooded: r.get::<_, i64>(4)? != 0,
                stimulus: r.get(5)?,
            })
        })
        .map_err(|e| format!("query history: {e}"))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    out.reverse();
    Ok(out)
}

pub fn query_why_chain(db_path: &Path, limit: usize) -> Result<Vec<WhyChainRow>, String> {
    let conn = Connection::open(db_path).map_err(|e| format!("open db: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT id, ts, source, stimulus, why, strength, pushes_json
             FROM moments
             ORDER BY id DESC
             LIMIT ?1",
        )
        .map_err(|e| format!("prepare why: {e}"))?;
    let rows = stmt
        .query_map(params![limit as i64], |r| {
            Ok(WhyChainRow {
                id: r.get(0)?,
                ts: r.get(1)?,
                source: r.get(2)?,
                stimulus: r.get(3)?,
                why: r.get(4)?,
                strength: r.get(5)?,
                pushes_json: r.get(6)?,
            })
        })
        .map_err(|e| format!("query why: {e}"))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    out.reverse();
    Ok(out)
}

pub fn query_spans(db_path: &Path) -> Result<Vec<SpanRecord>, String> {
    let conn = Connection::open(db_path).map_err(|e| format!("open db: {e}"))?;
    let mut stmt = conn
        .prepare("SELECT label, wall_s, tau_rings, dilation FROM spans ORDER BY id ASC")
        .map_err(|e| format!("prepare spans: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SpanRecord {
                label: r.get(0)?,
                wall_s: r.get(1)?,
                tau_rings: r.get(2)?,
                dilation: r.get(3)?,
            })
        })
        .map_err(|e| format!("query spans: {e}"))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn query_unmapped(
    db_path: &Path,
    limit: usize,
) -> Result<Vec<(f64, f64, Option<String>, String)>, String> {
    let conn = Connection::open(db_path).map_err(|e| format!("open db: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT ts, confidence, cause_summary, now_json
             FROM unmapped_states
             ORDER BY id DESC
             LIMIT ?1",
        )
        .map_err(|e| format!("prepare unmapped: {e}"))?;
    let rows = stmt
        .query_map(params![limit as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(|e| format!("query unmapped: {e}"))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    out.reverse();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger;
    use crate::profiles;
    use crate::state::{HeartState, Params};
    use std::collections::HashSet;

    #[test]
    fn sqlite_query_builds_from_jsonl_and_answers_all_four_views() {
        let dir = std::env::temp_dir().join(format!("erza_v2_query_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let params = Params::default();
        let mut s = HeartState::new(&params);
        let profs = profiles::builtin_profiles();
        let mut seen = HashSet::new();

        s.begin_span("query-song");
        let m = Moment {
            ts: 100.0,
            source: "hand".into(),
            stimulus: "motif_return_changed".into(),
            why: "older, marked".into(),
            uncertainty: 0.1,
            surprise: 0.7,
            pushes: [("ache".into(), 0.5), ("nostalgia".into(), 0.6)]
                .into_iter()
                .collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        ledger::commit_moment(&dir, &mut s, &params, &profs, &mut seen, &m).unwrap();
        s.tick(&params, 60.0, 1.0, 0.2, 1.0);
        let rec = s.end_span().unwrap();
        ledger::append_span(&dir, &rec).unwrap();

        ledger::append_unmapped(
            &dir,
            &UnmappedRecord {
                ts: 160.0,
                confidence: 0.12,
                now: s.now(),
                cause_summary: Some("seam between songs".into()),
            },
        )
        .unwrap();

        let db_path = dir.join("query-cache").join("heart.db");
        let stats = build_query_db(&dir, &db_path).unwrap();
        assert_eq!(stats.moments, 1);
        assert_eq!(stats.transitions, 1);
        assert_eq!(stats.spans, 1);
        assert_eq!(stats.unmapped, 1);

        let hist = query_feeling_history(&db_path, 10).unwrap();
        assert_eq!(hist.len(), 1);
        let why = query_why_chain(&db_path, 10).unwrap();
        assert_eq!(why[0].why, "older, marked");
        let spans = query_spans(&db_path).unwrap();
        assert_eq!(spans[0].label, "query-song");
        let un = query_unmapped(&db_path, 10).unwrap();
        assert_eq!(un.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nearest_transition_binary_search_handles_boundaries_and_out_of_order_inputs() {
        assert_eq!(nearest_transition_id(&[], 10.0), None);
        let mut idx: Vec<(f64, i64)> = vec![(300.0, 3), (100.0, 1), (200.0, 2)];
        idx.sort_by(|a, b| a.0.total_cmp(&b.0));

        // Before first timestamp
        assert_eq!(nearest_transition_id(&idx, 50.0), Some(1));
        // Exact match
        assert_eq!(nearest_transition_id(&idx, 200.0), Some(2));
        // Closer to left neighbor
        assert_eq!(nearest_transition_id(&idx, 140.0), Some(1));
        // Closer to right neighbor
        assert_eq!(nearest_transition_id(&idx, 160.0), Some(2));
        // Past last timestamp
        assert_eq!(nearest_transition_id(&idx, 999.0), Some(3));
    }

    #[test]
    fn build_query_db_inserts_anchor_when_only_unmapped_exists() {
        use crate::dials::Dials;
        use crate::ledger;

        let dir = std::env::temp_dir().join(format!("erza_v2_query_anchor_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        ledger::append_unmapped(
            &dir,
            &UnmappedRecord {
                ts: 42.0,
                confidence: 0.1,
                now: Dials::default(),
                cause_summary: Some("orphan unmapped".into()),
            },
        )
        .unwrap();

        let db_path = dir.join("heart.db");
        let stats = build_query_db(&dir, &db_path).unwrap();
        assert_eq!(stats.unmapped, 1);
        let un = query_unmapped(&db_path, 5).unwrap();
        assert_eq!(un.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }
}
