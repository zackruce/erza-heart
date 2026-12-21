//! Zero-extra-dependency stdio JSON-RPC 2.0 MCP server (`--features mcp`).
//!
//! Works identically in full mode and `--no-default-features --features mcp`
//! (zero SQLite, minimal VM footprint). Implements MCP stdio framing
//! (newline-delimited JSON-RPC 2.0 messages) using only `std::io` + `serde_json`.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::Path;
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

fn load_configs(data_dir: &Path, config_dir: &Path) -> (
    Params,
    HashMap<String, signatures::Signature>,
    Vec<profiles::Profile>,
    BruiseConfig,
    CouplingMatrix,
) {
    let cfg = if config_dir.join("profiles.json").exists() || config_dir.join("params.json").exists() {
        config_dir
    } else {
        data_dir
    };
    let (params, _) = Params::load_checked(cfg);
    let sigs = signatures::load_signatures(cfg);
    let profs = profiles::load_profiles(cfg);
    let (b_cfg, _) = BruiseConfig::load_checked(cfg);
    let (couplings, _) = CouplingMatrix::load_checked(cfg);
    (params, sigs, profs, b_cfg, couplings)
}

fn call_tool(name: &str, args: &Value, data_dir: &Path, config_dir: &Path) -> Result<Value, String> {
    let (params, sigs, profs, b_cfg, couplings) = load_configs(data_dir, config_dir);
    match name {
        "heart_pulse" => {
            let state = ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&params));
            let now = state.now();
            let (feelings, conf, resting) = profiles::recognise_with_baseline(
                &profs,
                &now,
                &params.baseline,
                state.last_source.as_deref(),
                Some(state.current_dilation()),
            );
            let expect = ExpectModel::load_or_default(data_dir);
            let br = bruises::load_bruises(data_dir);
            let af = affinities::load_affinities(data_dir);
            let w = want::compute_want(&state, &params, &profs, &sigs, &expect, &br, &af);
            let recent_arc = arc::compute_arc(data_dir, 12).unwrap_or_else(|_| arc::summarize_arc(&[]));
            let ist_h = ist_hour_from_unix(state.last_tick_ts.unwrap_or_else(unix_now_s));
            let (_, ist_phase) = modulated_baseline_for_ist_hour(&params.baseline, ist_h);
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
            let style = args.get("style").and_then(|v| v.as_str()).unwrap_or("default");
            let want_delta = args.get("delta").and_then(|v| v.as_bool()).unwrap_or(false);
            let state = ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&params));
            let now = state.now();
            let (feelings, conf, resting) = profiles::recognise_with_baseline(
                &profs,
                &now,
                &params.baseline,
                state.last_source.as_deref(),
                Some(state.current_dilation()),
            );
            let primary = feelings.first().map(|r| r.name.clone()).unwrap_or_else(|| "unmapped".into());
            let expect = ExpectModel::load_or_default(data_dir);
            let br = bruises::load_bruises(data_dir);
            let af = affinities::load_affinities(data_dir);
            let w = want::compute_want(&state, &params, &profs, &sigs, &expect, &br, &af);
            let recent_arc = arc::compute_arc(data_dir, 8).unwrap_or_else(|_| arc::summarize_arc(&[]));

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
                    format!("Subtext ({primary}, imb {:.2}):{tempo_hint}{guard_hint}", w.imbalance)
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
            let why = args.get("why").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let source = args.get("source").and_then(|v| v.as_str()).unwrap_or("self").to_string();
            let uncertainty = args.get("uncertainty").and_then(|v| v.as_f64()).unwrap_or(0.10);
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
            let mut m = signatures::resolve(raw, &sigs);
            std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
            if apply {
                let mut expect = ExpectModel::load_or_default(data_dir);
                if explicit_surprise.is_none() {
                    m.surprise = expect.surprise_for_moment(&m.source, &m.stimulus, m.ts);
                    m.surprise_source = Some("expect_v2".into());
                }
                m.validate()?;
                let mut state = ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&params));
                let _ = state.catch_up_offline(&params, ts);
                let mut seen = ledger::load_seen_dedup_keys(data_dir);
                let mut b_store = BruiseStore::load(data_dir);
                let mut a_store = AffinityStore::load(data_dir);
                ledger::commit_moment_batch_full(
                    data_dir,
                    &mut state,
                    &params,
                    &profs,
                    &mut seen,
                    std::slice::from_ref(&m),
                    Some(&mut expect),
                    Some(&b_cfg),
                    Some(&mut b_store),
                    Some(&mut a_store),
                    Some(&couplings),
                )
                .map_err(|e| e.to_string())?;
                state.last_tick_ts = Some(ts);
                ledger::save_snapshot(data_dir, &state).map_err(|e| e.to_string())?;
                let (feelings, conf, _) = profiles::recognise_with_baseline(
                    &profs,
                    &state.now(),
                    &params.baseline,
                    state.last_source.as_deref(),
                    Some(state.current_dilation()),
                );
                let cur_feel = feelings
                    .first()
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| "unmapped".into());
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
                let fname = format!(
                    "{}_{}_mcp_{}.json",
                    ts as u64,
                    std::process::id(),
                    crate::outbox::sanitize_slug(&m.stimulus)
                );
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
            let horizon_s = args.get("horizon_s").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let use_couplings = args.get("use_couplings").and_then(|v| v.as_bool()).unwrap_or(true);
            let steps = simulate::parse_seq_spec(seq_s)?;
            let state = ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&params));
            let expect = ExpectModel::load_or_default(data_dir);
            let b_store = BruiseStore::load(data_dir);
            let a_store = AffinityStore::load(data_dir);
            let rep = simulate::run_simulation(
                &state,
                &params,
                &profs,
                &sigs,
                &expect,
                &b_cfg,
                &b_store,
                &a_store,
                if use_couplings { Some(&couplings) } else { None },
                &steps,
                horizon_s,
                unix_now_s(),
            );
            serde_json::to_value(rep).map_err(|e| e.to_string())
        }
        "heart_chapters" => {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("list");
            let mut store = ChapterStore::load(data_dir);
            let state = ledger::load_snapshot(data_dir).unwrap_or_else(|| HeartState::new(&params));
            let (feelings, _, _) = profiles::recognise_with_baseline(
                &profs,
                &state.now(),
                &params.baseline,
                state.last_source.as_deref(),
                Some(state.current_dilation()),
            );
            let cur_feel = feelings.first().map(|r| r.name.as_str()).unwrap_or("unmapped");
            match action {
                "list" => {
                    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
                    serde_json::to_value(store.list(limit.clamp(1, 100))).map_err(|e| e.to_string())
                }
                "current" => serde_json::to_value(store.current()).map_err(|e| e.to_string()),
                "open" => {
                    let title = args.get("title").and_then(|v| v.as_str()).unwrap_or("untitled");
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
                    let gap_s = args.get("gap_s").and_then(|v| v.as_f64()).unwrap_or(1800.0);
                    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(60) as usize;
                    let chs = ChapterStore::auto_segment_from_transitions(data_dir, gap_s, limit)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(chs).map_err(|e| e.to_string())
                }
                other => Err(format!("unknown chapters action '{other}'")),
            }
        }
        "heart_expect" => {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("show");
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

/// Handle a single parsed JSON-RPC 2.0 request. Returns `None` for notifications.
pub fn handle_rpc_request(req: &Value, data_dir: &Path, config_dir: &Path) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications carry no `id` and expect no reply.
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
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(name, &args, data_dir, config_dir) {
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

/// Run the stdio JSON-RPC 2.0 MCP loop until EOF.
pub fn serve_stdio(data_dir: &Path, config_dir: &Path) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => handle_rpc_request(&req, data_dir, config_dir),
            Err(e) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("parse error: {e}") }
            })),
        };
        if let Some(val) = resp {
            let mut s = serde_json::to_string(&val).unwrap_or_else(|_| "{}".into());
            s.push('\n');
            out.write_all(s.as_bytes())?;
            out.flush()?;
        }
    }
    Ok(())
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
        assert!(chap["result"]["content"][0]["text"].as_str().unwrap().contains("mcp-session"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
