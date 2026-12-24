//! Zero-extra-dependency stdio JSON-RPC 2.0 MCP server (`--features mcp`).
//!
//! Works identically in full mode and `--no-default-features --features mcp`
//! (zero SQLite, minimal VM footprint). Implements MCP stdio framing
//! (newline-delimited JSON-RPC 2.0 messages) using only `std::io` + `serde_json`.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::affinities::{self, AffinityStore};
use crate::arc;
use crate::bruises::{self, BruiseConfig, BruiseStore};
use crate::chapters::ChapterStore;
use crate::couplings::CouplingMatrix;
use crate::expect::ExpectModel;
use crate::ledger;
use crate::moment::Moment;
use crate::profiles;
use crate::signatures;
use crate::simulate;
use crate::state::{HeartState, Params, ist_hour_from_unix, modulated_baseline_for_ist_hour};
use crate::want;

pub const PROTOCOL_VERSION: &str = "2024-11-05";
pub const MAX_STDIO_LINE_BYTES: usize = 1024 * 1024;

fn unix_now_s() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub fn tools_manifest() -> Value {
    json!({
        "tools": [
            {
                "name": "heart_pulse",
                "description": "Read Erza's live affective state, top dials, want/imbalance, racing anticipation, recent arc, and memory counts.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            },
            {
                "name": "heart_narrate",
                "description": "Generate prompt-ready emotional narration in default, compact, or subtext style, optionally with transition delta.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "style": { "type": "string", "enum": ["default", "compact", "subtext"] },
                        "delta": { "type": "boolean" }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "heart_arc",
                "description": "Read the bounded-tail emotional trajectory and causal trigger arc from transitions.jsonl (zero-SQLite).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200 }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "heart_feel",
                "description": "Queue or apply a single moment stimulus to Erza's Heart (apply=false writes atomically to inbox/; apply=true commits directly).",
                "inputSchema": {
                    "type": "object",
                    "required": ["stimulus"],
                    "properties": {
                        "stimulus": { "type": "string" },
                        "why": { "type": "string" },
                        "source": { "type": "string" },
                        "uncertainty": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                        "surprise": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                        "apply": { "type": "boolean" },
                        "pushes": { "type": "object", "additionalProperties": { "type": "number" } }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "heart_simulate",
                "description": "Run a zero-disk-mutation counterfactual simulation over a stimulus sequence and/or idle horizon.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "seq": { "type": "string", "description": "Comma-separated stimulus[:gap_s[:source]] entries" },
                        "horizon_s": { "type": "number", "minimum": 0.0 },
                        "use_couplings": { "type": "boolean" }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "heart_chapters",
                "description": "Manage zero-SQLite autobiographical chapters (list, current, open, close, auto).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "current", "open", "close", "auto"] },
                        "title": { "type": "string" },
                        "note": { "type": "string" },
                        "gap_s": { "type": "number", "minimum": 1.0 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "heart_expect",
                "description": "Inspect ExpectModel v2 calibration telemetry or predict next-stimulus probabilities.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["show", "predict"] },
                        "prev": { "type": "string" },
                        "next": { "type": "string" },
                        "source": { "type": "string" }
                    },
                    "additionalProperties": false
                }
            }
        ]
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    ino: u64,
}

fn stamp_of(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let len = meta.len();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileStamp {
            modified,
            len,
            ino: meta.ino(),
        })
    }
    #[cfg(not(unix))]
    {
        Some(FileStamp { modified, len })
    }
}

/// Cached config bundle + compiled profiles for the stdio MCP server.
/// Reloads individual config files only when their metadata stamp changes and
/// NEVER writes to `stdout` (which carries JSON-RPC 2.0 frames).
pub struct McpConfigCache {
    data_dir: PathBuf,
    config_dir: PathBuf,
    params: Params,
    sigs: HashMap<String, signatures::Signature>,
    profs: Vec<profiles::Profile>,
    compiled_profs: profiles::CompiledProfiles,
    bruises_cfg: BruiseConfig,
    couplings: CouplingMatrix,
    params_stamp: Option<FileStamp>,
    sigs_stamp: Option<FileStamp>,
    profs_stamp: Option<FileStamp>,
    bruises_stamp: Option<FileStamp>,
    couplings_stamp: Option<FileStamp>,
}

impl McpConfigCache {
    fn resolve_cfg_dir<'a>(data_dir: &'a Path, config_dir: &'a Path) -> &'a Path {
        if config_dir.join("profiles.json").exists() || config_dir.join("params.json").exists() {
            config_dir
        } else {
            data_dir
        }
    }

    pub fn load(data_dir: &Path, config_dir: &Path) -> Self {
        let cfg = Self::resolve_cfg_dir(data_dir, config_dir);
        let (params, pw) = Params::load_checked(cfg);
        for w in pw {
            eprintln!("warning: mcp config: {w}");
        }
        let sigs = signatures::load_signatures(cfg);
        let profs = profiles::load_profiles(cfg);
        let compiled_profs = profiles::CompiledProfiles::from_profiles(&profs);
        let (bruises_cfg, bw) = BruiseConfig::load_checked(cfg);
        for w in bw {
            eprintln!("warning: mcp config: {w}");
        }
        let (couplings, cw) = CouplingMatrix::load_checked(cfg);
        for w in cw {
            eprintln!("warning: mcp config: {w}");
        }
        McpConfigCache {
            data_dir: data_dir.to_path_buf(),
            config_dir: config_dir.to_path_buf(),
            params,
            sigs,
            profs,
            compiled_profs,
            bruises_cfg,
            couplings,
            params_stamp: stamp_of(&cfg.join("params.json")),
            sigs_stamp: stamp_of(&cfg.join("signatures.json")),
            profs_stamp: stamp_of(&cfg.join("profiles.json")),
            bruises_stamp: stamp_of(&cfg.join("bruises_config.json")),
            couplings_stamp: stamp_of(&cfg.join("couplings.json")),
        }
    }

    pub fn reload_if_changed(&mut self) -> usize {
        let cfg = Self::resolve_cfg_dir(&self.data_dir, &self.config_dir).to_path_buf();
        let mut reloaded = 0usize;

        let ps = stamp_of(&cfg.join("params.json"));
        if ps != self.params_stamp && ps.is_some() {
            self.params_stamp = ps;
            if let Ok(text) = std::fs::read_to_string(cfg.join("params.json")) {
                match serde_json::from_str::<Params>(&text) {
                    Ok(p) if p.validate().is_ok() => {
                        self.params = p;
                        reloaded += 1;
                    }
                    Ok(_) => eprintln!(
                        "warning: mcp hot-reload params.json failed validation; keeping previous"
                    ),
                    Err(e) => eprintln!(
                        "warning: mcp hot-reload params.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let ss = stamp_of(&cfg.join("signatures.json"));
        if ss != self.sigs_stamp && ss.is_some() {
            self.sigs_stamp = ss;
            if let Ok(text) = std::fs::read_to_string(cfg.join("signatures.json")) {
                match serde_json::from_str::<HashMap<String, signatures::Signature>>(&text) {
                    Ok(s) => {
                        self.sigs = s;
                        reloaded += 1;
                    }
                    Err(e) => eprintln!(
                        "warning: mcp hot-reload signatures.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let prs = stamp_of(&cfg.join("profiles.json"));
        if prs != self.profs_stamp && prs.is_some() {
            self.profs_stamp = prs;
            if let Ok(text) = std::fs::read_to_string(cfg.join("profiles.json")) {
                match serde_json::from_str::<Vec<profiles::Profile>>(&text) {
                    Ok(p) if !p.is_empty() => {
                        self.compiled_profs = profiles::CompiledProfiles::from_profiles(&p);
                        self.profs = p;
                        reloaded += 1;
                    }
                    Ok(_) => {
                        eprintln!("warning: mcp hot-reload profiles.json empty; keeping previous")
                    }
                    Err(e) => eprintln!(
                        "warning: mcp hot-reload profiles.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let bs = stamp_of(&cfg.join("bruises_config.json"));
        if bs != self.bruises_stamp && bs.is_some() {
            self.bruises_stamp = bs;
            if let Ok(text) = std::fs::read_to_string(cfg.join("bruises_config.json")) {
                match serde_json::from_str::<BruiseConfig>(&text) {
                    Ok(b) if b.validate().is_ok() => {
                        self.bruises_cfg = b;
                        reloaded += 1;
                    }
                    Ok(_) => eprintln!(
                        "warning: mcp hot-reload bruises_config.json failed validation; keeping previous"
                    ),
                    Err(e) => eprintln!(
                        "warning: mcp hot-reload bruises_config.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let cs = stamp_of(&cfg.join("couplings.json"));
        if cs != self.couplings_stamp && cs.is_some() {
            self.couplings_stamp = cs;
            let (mat, warns) = CouplingMatrix::load_checked(&cfg);
            if warns.is_empty() {
                self.couplings = mat;
                reloaded += 1;
            } else {
                for w in warns {
                    eprintln!("warning: mcp hot-reload {w}; keeping previous");
                }
            }
        }

        reloaded
    }
}

fn call_tool(
    name: &str,
    args: &Value,
    data_dir: &Path,
    cache: &mut McpConfigCache,
) -> Result<Value, String> {
    if !matches!(name, "heart_arc" | "heart_expect") {
        cache.reload_if_changed();
    }
    match name {
        "heart_pulse" => {
            let state =
                ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&cache.params));
            let now = state.now();
            let (top3, resting) = cache.compiled_profs.recognise_top3_with_baseline(
                &now,
                &cache.params.baseline,
                state.last_source.as_deref(),
                Some(state.current_dilation()),
            );
            let conf = top3.confidence;
            let feelings = top3.to_readings();
            let expect = ExpectModel::load_or_default(data_dir);
            let br = bruises::load_bruises(data_dir);
            let af = affinities::load_affinities(data_dir);
            let w = want::compute_want(
                &state,
                &cache.params,
                &cache.profs,
                &cache.sigs,
                &expect,
                &br,
                &af,
            );
            let recent_arc =
                arc::compute_arc(data_dir, 12).unwrap_or_else(|_| arc::summarize_arc(&[]));
            let ist_h = ist_hour_from_unix(state.last_tick_ts.unwrap_or_else(unix_now_s));
            let (_, ist_phase) = modulated_baseline_for_ist_hour(&cache.params.baseline, ist_h);
            Ok(json!({
                "feelings": feelings,
                "confidence": (conf * 1000.0).round() / 1000.0,
                "resting": resting,
                "flooded": state.flooded,
                "dilation": (state.current_dilation() * 1000.0).round() / 1000.0,
                "ist_phase": ist_phase,
                "want": w,
                "recent_arc": recent_arc,
                "bruise_count": br.len(),
                "affinity_count": af.len(),
                "expect_schema_version": expect.schema_version,
                "expect_events": expect.total_events,
                "expect_perplexity": (expect.perplexity_estimate() * 100.0).round() / 100.0,
            }))
        }
        "heart_narrate" => {
            let style = args
                .get("style")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let want_delta = args.get("delta").and_then(|v| v.as_bool()).unwrap_or(false);
            let state =
                ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&cache.params));
            let now = state.now();
            let (top3, resting) = cache.compiled_profs.recognise_top3_with_baseline(
                &now,
                &cache.params.baseline,
                state.last_source.as_deref(),
                Some(state.current_dilation()),
            );
            let conf = top3.confidence;
            let primary = if top3.count > 0 {
                top3.names[0].to_string()
            } else {
                "unmapped".into()
            };
            let expect = ExpectModel::load_or_default(data_dir);
            let br = bruises::load_bruises(data_dir);
            let af = affinities::load_affinities(data_dir);
            let w = want::compute_want(
                &state,
                &cache.params,
                &cache.profs,
                &cache.sigs,
                &expect,
                &br,
                &af,
            );
            let recent_arc =
                arc::compute_arc(data_dir, 8).unwrap_or_else(|_| arc::summarize_arc(&[]));

            let text = match style {
                "compact" => format!(
                    "[Heart | {primary} | conf={conf:.2} | imb={:.2} race={:.2} | arc={}]",
                    w.imbalance, w.anticipation.racing, recent_arc.trend
                ),
                "subtext" => {
                    let guard_hint = if !w.guarding_against.is_empty() {
                        " Stay gentle around tender edges."
                    } else {
                        ""
                    };
                    let tempo_hint = if state.flooded {
                        " Slow the pace; leave room to breathe."
                    } else if w.anticipation.racing >= 0.45 {
                        " Lean forward lightly; something is poised to turn."
                    } else if resting {
                        " Unhurried and open."
                    } else {
                        " Let tone follow the undercurrent rather than announcing feelings."
                    };
                    format!(
                        "Subtext ({primary}, imb {:.2}):{tempo_hint}{guard_hint}",
                        w.imbalance
                    )
                }
                _ => format!(
                    "Currently {primary} (conf {conf:.2}, flooded={}). Pull: {}. Recent arc: {}.",
                    state.flooded, w.summary, recent_arc.summary
                ),
            };
            let delta_obj = if want_delta {
                recent_arc.net_dial_shifts.first().map(|s| json!(s))
            } else {
                None
            };
            let active_chapter = ChapterStore::load(data_dir)
                .current()
                .map(|c| format!("{} ({})", c.title, c.id));
            Ok(json!({
                "style": style,
                "feeling": primary,
                "resting": resting,
                "flooded": state.flooded,
                "active_chapter": active_chapter,
                "narration": text,
                "delta": delta_obj,
            }))
        }
        "heart_arc" => {
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(12) as usize;
            let a = arc::compute_arc(data_dir, limit.clamp(1, 200)).map_err(|e| e.to_string())?;
            serde_json::to_value(a).map_err(|e| e.to_string())
        }
        "heart_feel" => {
            let stimulus = args
                .get("stimulus")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing required string field 'stimulus'".to_string())?;
            let why = args
                .get("why")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let source = args
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("self")
                .to_string();
            let uncertainty = args
                .get("uncertainty")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.10);
            let explicit_surprise = args.get("surprise").and_then(|v| v.as_f64());
            let apply = args.get("apply").and_then(|v| v.as_bool()).unwrap_or(false);
            let mut pushes = HashMap::new();
            if let Some(obj) = args.get("pushes").and_then(|v| v.as_object()) {
                for (k, v) in obj {
                    if let Some(f) = v.as_f64() {
                        pushes.insert(k.clone(), f);
                    }
                }
            }
            let ts = unix_now_s();
            let raw = Moment {
                ts,
                source,
                stimulus: stimulus.to_string(),
                why,
                uncertainty,
                surprise: explicit_surprise.unwrap_or(0.0),
                pushes,
                colour: None,
                texture: None,
                novelty: None,
                lastness: None,
                imagined: None,
                surprise_source: None,
            };
            let mut m = signatures::resolve(raw, &cache.sigs);
            std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
            if apply {
                let _lock = ledger::DaemonLock::acquire(data_dir).map_err(|e| {
                    format!(
                        "cannot apply directly while a live daemon holds {}/heart.lock (use apply=false to queue into inbox/): {e}",
                        data_dir.display()
                    )
                })?;
                let mut expect = ExpectModel::load_or_default(data_dir);
                if explicit_surprise.is_none() {
                    m.surprise = expect.surprise_for_moment(&m.source, &m.stimulus, m.ts);
                    m.surprise_source = Some("expect_v2".into());
                }
                m.validate()?;
                let mut state = ledger::load_snapshot(data_dir)
                    .unwrap_or_else(|| HeartState::new(&cache.params));
                let _ = state.catch_up_offline(&cache.params, ts);
                let mut seen = ledger::load_seen_dedup_keys(data_dir);
                let mut b_store = BruiseStore::load(data_dir);
                let mut a_store = AffinityStore::load(data_dir);
                ledger::commit_moment_batch_full(
                    data_dir,
                    &mut state,
                    &cache.params,
                    &cache.profs,
                    &mut seen,
                    std::slice::from_ref(&m),
                    Some(&mut expect),
                    Some(&cache.bruises_cfg),
                    Some(&mut b_store),
                    Some(&mut a_store),
                    Some(&cache.couplings),
                )
                .map_err(|e| e.to_string())?;
                state.last_tick_ts = Some(ts);
                ledger::save_snapshot(data_dir, &state).map_err(|e| e.to_string())?;
                let (top3, _) = cache.compiled_profs.recognise_top3_with_baseline(
                    &state.now(),
                    &cache.params.baseline,
                    state.last_source.as_deref(),
                    Some(state.current_dilation()),
                );
                let conf = top3.confidence;
                let cur_feel = if top3.count > 0 {
                    top3.names[0].to_string()
                } else {
                    "unmapped".into()
                };
                let mut ch_store = ChapterStore::load(data_dir);
                if ch_store.current().is_some() {
                    let _ = ch_store.record_moment(
                        data_dir,
                        &m,
                        &cur_feel,
                        &state.now(),
                        state.flooded,
                    );
                }
                Ok(json!({
                    "applied": true,
                    "stimulus": m.stimulus,
                    "surprise": (m.surprise * 1000.0).round() / 1000.0,
                    "feeling": cur_feel,
                    "confidence": (conf * 1000.0).round() / 1000.0,
                    "flooded": state.flooded,
                }))
            } else {
                m.validate()?;
                let inbox = data_dir.join("inbox");
                std::fs::create_dir_all(&inbox).map_err(|e| e.to_string())?;
                let mut val = serde_json::to_value(&m).map_err(|e| e.to_string())?;
                if explicit_surprise.is_none() {
                    if let Some(o) = val.as_object_mut() {
                        o.remove("surprise");
                    }
                }
                let fname = crate::outbox::unique_inbox_filename(ts, "mcp", &m.stimulus);
                let dest = inbox.join(&fname);
                let bytes = serde_json::to_vec(&val).map_err(|e| e.to_string())?;
                crate::outbox::atomic_write_bytes(&dest, &bytes).map_err(|e| e.to_string())?;
                Ok(json!({
                    "queued": true,
                    "inbox_file": dest.display().to_string(),
                    "stimulus": m.stimulus,
                }))
            }
        }
        "heart_simulate" => {
            let seq_s = args.get("seq").and_then(|v| v.as_str()).unwrap_or("");
            let horizon_s = match args.get("horizon_s") {
                None | Some(Value::Null) => 0.0,
                Some(v) => v
                    .as_f64()
                    .ok_or_else(|| "horizon_s must be a finite number".to_string())?,
            };
            let horizon_s = simulate::validate_horizon_s(horizon_s)?;
            let use_couplings = args
                .get("use_couplings")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let steps = simulate::parse_seq_spec(seq_s)?;
            simulate::validate_steps(&steps)?;
            let state =
                ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&cache.params));
            let expect = ExpectModel::load_or_default(data_dir);
            let b_store = BruiseStore::load(data_dir);
            let a_store = AffinityStore::load(data_dir);
            let rep = simulate::run_simulation(
                &state,
                &cache.params,
                &cache.profs,
                &cache.sigs,
                &expect,
                &cache.bruises_cfg,
                &b_store,
                &a_store,
                if use_couplings {
                    Some(&cache.couplings)
                } else {
                    None
                },
                &steps,
                horizon_s,
                unix_now_s(),
            );
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }
        "heart_chapters" => {
            let action = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("list");
            let mut store = ChapterStore::load(data_dir);
            let state =
                ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&cache.params));
            let (top3, _) = cache.compiled_profs.recognise_top3_with_baseline(
                &state.now(),
                &cache.params.baseline,
                state.last_source.as_deref(),
                Some(state.current_dilation()),
            );
            let cur_feel = if top3.count > 0 {
                top3.names[0]
            } else {
                "unmapped"
            };
            match action {
                "list" => {
                    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
                    serde_json::to_value(store.list(limit.clamp(1, 100))).map_err(|e| e.to_string())
                }
                "current" => serde_json::to_value(store.current()).map_err(|e| e.to_string()),
                "open" => {
                    let title = args
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("untitled");
                    let ch = store
                        .open_chapter(data_dir, title, &state, cur_feel, unix_now_s())
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(ch).map_err(|e| e.to_string())
                }
                "close" => {
                    let note = args.get("note").and_then(|v| v.as_str());
                    let closed = store
                        .close_chapter(data_dir, &state, cur_feel, unix_now_s(), note)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(closed).map_err(|e| e.to_string())
                }
                "auto" => {
                    let gap_s = match args.get("gap_s") {
                        None | Some(Value::Null) => 1800.0,
                        Some(v) => v
                            .as_f64()
                            .ok_or_else(|| "gap_s must be a finite number > 0".to_string())?,
                    };
                    if !gap_s.is_finite() || gap_s <= 0.0 {
                        return Err("gap_s must be a finite number > 0".to_string());
                    }
                    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(60) as usize;
                    let chs = ChapterStore::auto_segment_from_transitions(data_dir, gap_s, limit)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(chs).map_err(|e| e.to_string())
                }
                other => Err(format!("unknown chapters action '{other}'")),
            }
        }
        "heart_expect" => {
            let action = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("show");
            let model = ExpectModel::load_or_default(data_dir);
            match action {
                "predict" => {
                    let prev = args
                        .get("prev")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| "predict requires 'prev' stimulus".to_string())?;
                    let src = args.get("source").and_then(|v| v.as_str());
                    if let Some(next) = args.get("next").and_then(|v| v.as_str()) {
                        let p = model.probability_given_v2(src, None, prev, next);
                        let s = model.surprise_given_source(src, prev, next);
                        Ok(json!({
                            "prev": prev,
                            "next": next,
                            "source": src,
                            "probability": p,
                            "surprise": s,
                            "entropy_bits": model.entropy_bits_from(prev),
                        }))
                    } else {
                        let top: Vec<Value> = model
                            .top_next_for_source(src, prev, 8)
                            .into_iter()
                            .map(|(st, p, c)| json!({"stimulus": st, "probability": p, "count": c}))
                            .collect();
                        Ok(json!({
                            "prev": prev,
                            "source": src,
                            "entropy_bits": model.entropy_bits_from(prev),
                            "top_next": top,
                        }))
                    }
                }
                _ => Ok(json!({
                    "schema_version": model.schema_version,
                    "total_events": model.total_events,
                    "unique_stimuli": model.unigrams.len(),
                    "prev1": model.prev1,
                    "prev2": model.prev2,
                    "last_source": model.last_source,
                    "mean_dt_s": (model.mean_dt_s * 100.0).round() / 100.0,
                    "dt_std_s": (model.dt_std_s() * 100.0).round() / 100.0,
                    "ema_surprise": (model.ema_surprise * 1000.0).round() / 1000.0,
                    "high_surprise_streak": model.high_surprise_streak,
                    "perplexity_estimate": (model.perplexity_estimate() * 100.0).round() / 100.0,
                })),
            }
        }
        other => Err(format!("unknown MCP tool '{other}'")),
    }
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message.into() }
    })
}

/// Handle a single parsed JSON-RPC 2.0 request using a reusable config cache.
/// Returns `None` for valid notifications.
pub fn handle_rpc_request_with_cache(
    req: &Value,
    data_dir: &Path,
    cache: &mut McpConfigCache,
) -> Option<Value> {
    let Some(obj) = req.as_object() else {
        return Some(rpc_error(
            Value::Null,
            -32600,
            "invalid request: expected JSON object",
        ));
    };

    let id = obj.get("id").cloned();
    let err_id = id.clone().unwrap_or(Value::Null);

    match obj.get("jsonrpc").and_then(|v| v.as_str()) {
        Some("2.0") => {}
        _ => {
            return Some(rpc_error(
                err_id,
                -32600,
                "invalid request: jsonrpc must be \"2.0\"",
            ));
        }
    }

    let Some(method) = obj
        .get("method")
        .and_then(|v| v.as_str())
        .filter(|m| !m.is_empty())
    else {
        return Some(rpc_error(
            err_id,
            -32600,
            "invalid request: missing or non-string method",
        ));
    };

    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications carry no `id` (or use `notifications/*`) and expect no reply.
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id_val = id.unwrap();

    let result_or_err: Result<Value, (i64, String)> = match method {
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {
                "tools": {}
            },
            "serverInfo": {
                "name": "erza-heart",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(tools_manifest()),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call_tool(name, &args, data_dir, cache) {
                Ok(payload) => Ok(json!({
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                    }],
                    "isError": false
                })),
                Err(msg) => Ok(json!({
                    "content": [{
                        "type": "text",
                        "text": msg
                    }],
                    "isError": true
                })),
            }
        }
        other => Err((-32601, format!("method not found: {other}"))),
    };

    Some(match result_or_err {
        Ok(result) => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": result
        }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": { "code": code, "message": message }
        }),
    })
}

/// Handle a single parsed JSON-RPC 2.0 request. Returns `None` for valid notifications.
pub fn handle_rpc_request(req: &Value, data_dir: &Path, config_dir: &Path) -> Option<Value> {
    let mut cache = McpConfigCache::load(data_dir, config_dir);
    handle_rpc_request_with_cache(req, data_dir, &mut cache)
}

fn write_rpc_response<W: Write>(out: &mut W, val: &Value) -> io::Result<()> {
    let mut s = serde_json::to_string(val).unwrap_or_else(|_| "{}".into());
    s.push('\n');
    out.write_all(s.as_bytes())?;
    out.flush()
}

/// Process newline-delimited JSON-RPC 2.0 frames from `reader` to `writer`
/// with a strict `MAX_STDIO_LINE_BYTES` (1 MiB) per-frame cap. Oversized frames
/// are drained to the next newline and receive a `-32600` error without OOM.
pub fn serve_reader_writer<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    data_dir: &Path,
    config_dir: &Path,
) -> io::Result<()> {
    let mut cache = McpConfigCache::load(data_dir, config_dir);
    let mut line_buf: Vec<u8> = Vec::new();
    let mut oversized = false;

    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            if oversized {
                let err = rpc_error(
                    Value::Null,
                    -32600,
                    format!("invalid request: frame exceeds {MAX_STDIO_LINE_BYTES} byte limit"),
                );
                write_rpc_response(&mut writer, &err)?;
            } else if !line_buf.is_empty() {
                dispatch_frame(&line_buf, &mut writer, data_dir, &mut cache)?;
            }
            break;
        }

        if let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
            if !oversized {
                if line_buf.len() + nl_pos > MAX_STDIO_LINE_BYTES {
                    oversized = true;
                    line_buf.clear();
                } else {
                    line_buf.extend_from_slice(&buf[..nl_pos]);
                }
            }
            reader.consume(nl_pos + 1);

            if oversized {
                let err = rpc_error(
                    Value::Null,
                    -32600,
                    format!("invalid request: frame exceeds {MAX_STDIO_LINE_BYTES} byte limit"),
                );
                write_rpc_response(&mut writer, &err)?;
                oversized = false;
                line_buf.clear();
            } else {
                dispatch_frame(&line_buf, &mut writer, data_dir, &mut cache)?;
                line_buf.clear();
            }
        } else {
            let chunk_len = buf.len();
            if !oversized {
                if line_buf.len() + chunk_len > MAX_STDIO_LINE_BYTES {
                    oversized = true;
                    line_buf.clear();
                } else {
                    line_buf.extend_from_slice(buf);
                }
            }
            reader.consume(chunk_len);
        }
    }
    Ok(())
}

fn dispatch_frame<W: Write>(
    raw: &[u8],
    writer: &mut W,
    data_dir: &Path,
    cache: &mut McpConfigCache,
) -> io::Result<()> {
    let resp = match std::str::from_utf8(raw) {
        Ok(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(());
            }
            match serde_json::from_str::<Value>(trimmed) {
                Ok(req) => handle_rpc_request_with_cache(&req, data_dir, cache),
                Err(e) => Some(rpc_error(Value::Null, -32700, format!("parse error: {e}"))),
            }
        }
        Err(e) => Some(rpc_error(
            Value::Null,
            -32700,
            format!("parse error: invalid utf-8: {e}"),
        )),
    };
    if let Some(val) = resp {
        write_rpc_response(writer, &val)?;
    }
    Ok(())
}

/// Run the stdio JSON-RPC 2.0 MCP loop until EOF.
pub fn serve_stdio(data_dir: &Path, config_dir: &Path) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let out = io::BufWriter::new(stdout.lock());
    serve_reader_writer(stdin.lock(), out, data_dir, config_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_list_and_simulate_roundtrip() {
        let dir = std::env::temp_dir().join(format!("erza_mcp_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Path::new(env!("CARGO_MANIFEST_DIR"));

        let init = handle_rpc_request(
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            &dir,
            cfg,
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "erza-heart");
        assert_eq!(init["result"]["protocolVersion"], PROTOCOL_VERSION);

        let notif = handle_rpc_request(
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            &dir,
            cfg,
        );
        assert!(notif.is_none());

        let list = handle_rpc_request(
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            &dir,
            cfg,
        )
        .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 7);

        let sim = handle_rpc_request(
            &json!({
                "jsonrpc":"2.0",
                "id":3,
                "method":"tools/call",
                "params":{
                    "name":"heart_simulate",
                    "arguments":{"seq":"buildup_tension:3,resolution_home:2","horizon_s":10.0}
                }
            }),
            &dir,
            cfg,
        )
        .unwrap();
        assert_eq!(sim["result"]["isError"], false);
        let text = sim["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"dry_run\": true"));

        let chap = handle_rpc_request(
            &json!({
                "jsonrpc":"2.0",
                "id":4,
                "method":"tools/call",
                "params":{"name":"heart_chapters","arguments":{"action":"open","title":"mcp-session"}}
            }),
            &dir,
            cfg,
        )
        .unwrap();
        assert_eq!(chap["result"]["isError"], false);
        assert!(
            chap["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("mcp-session")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mcp_enforces_daemon_lock_on_direct_apply_and_unique_capped_inbox_files() {
        let dir = std::env::temp_dir().join(format!("erza_mcp_lock_inbox_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Path::new(env!("CARGO_MANIFEST_DIR"));

        // Hold DaemonLock to simulate a live daemon.
        let lock = ledger::DaemonLock::acquire(&dir).unwrap();
        let blocked = handle_rpc_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {
                    "name": "heart_feel",
                    "arguments": { "stimulus": "warm_recognition", "apply": true }
                }
            }),
            &dir,
            cfg,
        )
        .unwrap();
        assert_eq!(blocked["result"]["isError"], true);
        assert!(
            blocked["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("heart.lock")
        );
        assert!(
            !dir.join("state.json").exists(),
            "state.json must stay untouched when locked"
        );

        // Release lock: direct apply succeeds cleanly and releases lock.
        drop(lock);
        let applied = handle_rpc_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": {
                    "name": "heart_feel",
                    "arguments": { "stimulus": "warm_recognition", "apply": true }
                }
            }),
            &dir,
            cfg,
        )
        .unwrap();
        assert_eq!(applied["result"]["isError"], false);
        assert!(dir.join("state.json").exists());
        assert!(!dir.join("heart.lock").exists());

        // Two rapid same-second queued calls produce distinct files, and 300-char stimulus succeeds.
        let q1 = handle_rpc_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 12,
                "method": "tools/call",
                "params": { "name": "heart_feel", "arguments": { "stimulus": "warm_recognition", "apply": false } }
            }),
            &dir,
            cfg,
        )
        .unwrap();
        let q2 = handle_rpc_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 13,
                "method": "tools/call",
                "params": { "name": "heart_feel", "arguments": { "stimulus": "warm_recognition", "apply": false } }
            }),
            &dir,
            cfg,
        )
        .unwrap();
        let long_stim = "x".repeat(300);
        let q3 = handle_rpc_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 14,
                "method": "tools/call",
                "params": { "name": "heart_feel", "arguments": { "stimulus": long_stim, "apply": false } }
            }),
            &dir,
            cfg,
        )
        .unwrap();
        assert_eq!(q1["result"]["isError"], false);
        assert_eq!(q2["result"]["isError"], false);
        assert_eq!(q3["result"]["isError"], false);
        let inbox_count = std::fs::read_dir(dir.join("inbox")).unwrap().count();
        assert_eq!(inbox_count, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mcp_validates_jsonrpc_objects_bounds_stdio_frames_and_simulate_limits() {
        let dir = std::env::temp_dir().join(format!("erza_mcp_proto_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = Path::new(env!("CARGO_MANIFEST_DIR"));

        // Non-object JSON and missing method must return -32600.
        for bad in [
            json!([]),
            json!(42),
            json!({}),
            json!({"jsonrpc": "2.0", "id": 5}),
            json!({"jsonrpc": "1.0", "id": 6, "method": "ping"}),
        ] {
            let resp = handle_rpc_request(&bad, &dir, cfg)
                .expect("invalid request must get error response");
            assert_eq!(resp["error"]["code"], -32600, "expected -32600 for {bad}");
        }

        // Simulation limits rejected cleanly via tool error.
        let bad_sim = handle_rpc_request(
            &json!({
                "jsonrpc": "2.0",
                "id": 20,
                "method": "tools/call",
                "params": {
                    "name": "heart_simulate",
                    "arguments": { "horizon_s": 1e308 }
                }
            }),
            &dir,
            cfg,
        )
        .unwrap();
        assert_eq!(bad_sim["result"]["isError"], true);

        // Oversized (> 1 MiB) frame is drained and returns -32600 while keeping session alive.
        let mut input = Vec::new();
        input.extend_from_slice(&vec![b'a'; MAX_STDIO_LINE_BYTES + 128]);
        input.push(b'\n');
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"ping\"}\n");
        let mut output = Vec::new();
        serve_reader_writer(io::Cursor::new(input), &mut output, &dir, cfg).unwrap();

        let out_str = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = out_str.lines().collect();
        assert_eq!(lines.len(), 2);
        let r0: Value = serde_json::from_str(lines[0]).unwrap();
        let r1: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(r0["error"]["code"], -32600);
        assert_eq!(r1["id"], 99);
        assert!(r1["result"].is_object());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mcp_config_cache_reuses_hot_reloads_and_preserves_valid_config_on_corrupt_json() {
        let dir = std::env::temp_dir().join(format!("erza_mcp_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src_cfg = Path::new(env!("CARGO_MANIFEST_DIR"));
        for fname in [
            "params.json",
            "signatures.json",
            "profiles.json",
            "bruises_config.json",
            "couplings.json",
        ] {
            if src_cfg.join(fname).exists() {
                std::fs::copy(src_cfg.join(fname), dir.join(fname)).unwrap();
            }
        }

        let mut cache = McpConfigCache::load(&dir, &dir);
        // Second check without file mutation must perform zero reloads.
        assert_eq!(cache.reload_if_changed(), 0);
        let orig_sig_count = cache.sigs.len();

        // Update signatures.json with a new valid entry -> triggers hot reload.
        let mut updated_sigs = cache.sigs.clone();
        updated_sigs.insert(
            "test_cache_reload_sig".into(),
            signatures::Signature {
                source: "self".into(),
                why: "cache reload test".into(),
                pushes: [("warmth".into(), 0.4)].into_iter().collect(),
                uncertainty: 0.1,
                colour: None,
                texture: None,
            },
        );
        let bytes = serde_json::to_vec_pretty(&updated_sigs).unwrap();
        crate::outbox::atomic_write_bytes(&dir.join("signatures.json"), &bytes).unwrap();
        assert_eq!(cache.reload_if_changed(), 1);
        assert_eq!(cache.sigs.len(), orig_sig_count + 1);
        assert!(cache.sigs.contains_key("test_cache_reload_sig"));

        // Write invalid JSON to signatures.json -> must keep previous valid config.
        crate::outbox::atomic_write_bytes(&dir.join("signatures.json"), b"{broken json").unwrap();
        assert_eq!(cache.reload_if_changed(), 0);
        assert!(cache.sigs.contains_key("test_cache_reload_sig"));

        // heart_chapters auto rejects invalid gap_s <= 0.0 cleanly.
        let bad_gap = handle_rpc_request_with_cache(
            &json!({
                "jsonrpc": "2.0",
                "id": 77,
                "method": "tools/call",
                "params": {
                    "name": "heart_chapters",
                    "arguments": { "action": "auto", "gap_s": -5.0 }
                }
            }),
            &dir,
            &mut cache,
        )
        .unwrap();
        assert_eq!(bad_gap["result"]["isError"], true);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
