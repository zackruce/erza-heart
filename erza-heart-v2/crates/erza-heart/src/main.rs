use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use erza_heart::affinities::{self, Affinity, AffinityEvent, AffinityStore};
use erza_heart::arc::{self, EmotionalArc};
use erza_heart::bruises::{self, Bruise, BruiseConfig, BruiseEvent, BruiseStore};
use erza_heart::chapters::ChapterStore;
use erza_heart::couplings::CouplingMatrix;
use erza_heart::dials::{Dials, NAMES};
use erza_heart::dream::{self, DreamConfig};
use erza_heart::expect::ExpectModel;
use erza_heart::ledger;
#[cfg(feature = "mcp")]
use erza_heart::mcp;
use erza_heart::moment::Moment;
use erza_heart::outbox;
use erza_heart::profiles::{self, CompiledProfiles, Profile, Reading};
#[cfg(feature = "sqlite")]
use erza_heart::query;
use erza_heart::signatures::{self, Signature};
use erza_heart::simulate;
use erza_heart::state::{HeartState, Params, ist_hour_from_unix, modulated_baseline_for_ist_hour};
use erza_heart::want::{self, WantReading};

/// Minimum interval between idle `state.json` snapshots when no moments, spans,
/// feeling shifts, or flood transitions occurred (cuts idle VM fsyncs 12x).
const IDLE_SNAPSHOT_INTERVAL: Duration = Duration::from_secs(60);
/// Default interval between daemon-side periodic log compaction checks (10 minutes).
const PERIODIC_COMPACT_INTERVAL: Duration = Duration::from_secs(600);
/// Default max file size before daemon periodic compaction rotates/compacts a log (16 MiB).
const DAEMON_COMPACT_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Default tail lines kept for append-only logs during daemon periodic compaction.
const DAEMON_COMPACT_KEEP_LINES: usize = 2000;
/// Default wait timeout when routing CLI maintenance to a live daemon via inbox control file.
const DEFAULT_MAINTENANCE_ACK_TIMEOUT_MS: u64 = 10_000;

fn maintenance_ack_timeout() -> Duration {
    std::env::var("ERZA_MAINTENANCE_TIMEOUT_MS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or_else(|| Duration::from_millis(DEFAULT_MAINTENANCE_ACK_TIMEOUT_MS))
}

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_shutdown_signal(_sig: i32) {
    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
fn install_signal_handlers() {
    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;
    unsafe extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    }
    unsafe {
        signal(SIGINT, handle_shutdown_signal);
        signal(SIGTERM, handle_shutdown_signal);
    }
}

#[cfg(not(unix))]
fn install_signal_handlers() {}

fn unix_now_s() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn resolve_data_dir(explicit: Option<&str>) -> PathBuf {
    if let Some(p) = explicit {
        return PathBuf::from(p);
    }
    if let Ok(env_dir) = std::env::var("ERZA_HEART_DATA_DIR") {
        if !env_dir.trim().is_empty() {
            return PathBuf::from(env_dir);
        }
    }
    PathBuf::from("heart-data")
}

fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStampInner {
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    ino: u64,
}

type FileStamp = Option<FileStampInner>;

fn stamp_of(path: &Path) -> FileStamp {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let len = meta.len();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileStampInner {
            modified,
            len,
            ino: meta.ino(),
        })
    }
    #[cfg(not(unix))]
    {
        Some(FileStampInner { modified, len })
    }
}

/// Tracks `FileStamp`s for daemon-cached living stores (`bruises.jsonl`,
/// `expect_model.json`, `affinities.jsonl`) and periodic compaction cadence.
struct DaemonSyncState {
    bruises_stamp: FileStamp,
    expect_stamp: FileStamp,
    affinities_stamp: FileStamp,
    last_compact: Instant,
    compact_interval: Duration,
    compact_max_bytes: u64,
    compact_keep_lines: usize,
}

impl DaemonSyncState {
    fn load(dir: &Path) -> Self {
        DaemonSyncState {
            bruises_stamp: stamp_of(&dir.join("bruises.jsonl")),
            expect_stamp: stamp_of(&ExpectModel::model_path(dir)),
            affinities_stamp: stamp_of(&dir.join("affinities.jsonl")),
            last_compact: Instant::now(),
            compact_interval: PERIODIC_COMPACT_INTERVAL,
            compact_max_bytes: DAEMON_COMPACT_MAX_BYTES,
            compact_keep_lines: DAEMON_COMPACT_KEEP_LINES,
        }
    }

    fn refresh_stamps(&mut self, dir: &Path) {
        self.bruises_stamp = stamp_of(&dir.join("bruises.jsonl"));
        self.expect_stamp = stamp_of(&ExpectModel::model_path(dir));
        self.affinities_stamp = stamp_of(&dir.join("affinities.jsonl"));
    }

    fn reload_external_if_changed(
        &mut self,
        dir: &Path,
        expect_model: &mut ExpectModel,
        bruise_store: &mut BruiseStore,
        affinity_store: &mut AffinityStore,
    ) {
        let bs = stamp_of(&dir.join("bruises.jsonl"));
        if bs != self.bruises_stamp {
            self.bruises_stamp = bs;
            *bruise_store = BruiseStore::load(dir);
            println!(
                "daemon: reloaded bruises.jsonl ({} active)",
                bruise_store.sorted_list().len()
            );
        }

        let es = stamp_of(&ExpectModel::model_path(dir));
        if es != self.expect_stamp {
            self.expect_stamp = es;
            *expect_model = ExpectModel::load_or_default(dir);
            println!(
                "daemon: reloaded expect_model.json ({} events)",
                expect_model.total_events
            );
        }

        let afs = stamp_of(&dir.join("affinities.jsonl"));
        if afs != self.affinities_stamp {
            self.affinities_stamp = afs;
            *affinity_store = AffinityStore::load(dir);
            println!(
                "daemon: reloaded affinities.jsonl ({} active)",
                affinity_store.sorted_list().len()
            );
        }
    }
}

fn resolve_config_dir(data_dir: &Path) -> PathBuf {
    if data_dir.join("profiles.json").exists() || data_dir.join("params.json").exists() {
        return data_dir.to_path_buf();
    }
    let cwd_crate = PathBuf::from("crates").join("erza-heart");
    if cwd_crate.join("profiles.json").exists() {
        return cwd_crate;
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().take(4) {
            let candidate = anc.join("crates").join("erza-heart");
            if candidate.join("profiles.json").exists() {
                return candidate;
            }
            if anc.join("profiles.json").exists() {
                return anc.to_path_buf();
            }
        }
    }
    data_dir.to_path_buf()
}

struct ConfigState {
    config_dir: PathBuf,
    params: Params,
    sigs: HashMap<String, Signature>,
    profs: Vec<Profile>,
    compiled_profs: CompiledProfiles,
    bruises_cfg: BruiseConfig,
    couplings: CouplingMatrix,
    params_stamp: FileStamp,
    sigs_stamp: FileStamp,
    profs_stamp: FileStamp,
    bruises_stamp: FileStamp,
    couplings_stamp: FileStamp,
}

impl ConfigState {
    fn load(dir: &Path) -> Self {
        let cfg_dir = resolve_config_dir(dir);
        let (params, pw) = Params::load_checked(&cfg_dir);
        for w in pw {
            eprintln!("warning: {w}");
        }
        let sigs = signatures::load_signatures(&cfg_dir);
        let profs = profiles::load_profiles(&cfg_dir);
        let compiled_profs = CompiledProfiles::from_profiles(&profs);
        let (bruises_cfg, bw) = BruiseConfig::load_checked(&cfg_dir);
        for w in bw {
            eprintln!("warning: {w}");
        }
        let (couplings, cw) = CouplingMatrix::load_checked(&cfg_dir);
        for w in cw {
            eprintln!("warning: {w}");
        }
        ConfigState {
            params,
            sigs,
            profs,
            compiled_profs,
            bruises_cfg,
            couplings,
            params_stamp: stamp_of(&cfg_dir.join("params.json")),
            sigs_stamp: stamp_of(&cfg_dir.join("signatures.json")),
            profs_stamp: stamp_of(&cfg_dir.join("profiles.json")),
            bruises_stamp: stamp_of(&cfg_dir.join("bruises_config.json")),
            couplings_stamp: stamp_of(&cfg_dir.join("couplings.json")),
            config_dir: cfg_dir,
        }
    }

    fn reload_if_changed(&mut self, dir: &Path) {
        let cfg_dir = if dir.join("profiles.json").exists() || dir.join("params.json").exists() {
            dir
        } else {
            self.config_dir.as_path()
        };
        let ps = stamp_of(&cfg_dir.join("params.json"));
        if ps != self.params_stamp && ps.is_some() {
            self.params_stamp = ps;
            if let Ok(text) = std::fs::read_to_string(cfg_dir.join("params.json")) {
                match serde_json::from_str::<Params>(&text) {
                    Ok(p) if p.validate().is_ok() => {
                        self.params = p;
                        println!("config: reloaded params.json");
                    }
                    Ok(_) => eprintln!(
                        "warning: hot-reload params.json failed validation; keeping previous"
                    ),
                    Err(e) => eprintln!(
                        "warning: hot-reload params.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let ss = stamp_of(&cfg_dir.join("signatures.json"));
        if ss != self.sigs_stamp && ss.is_some() {
            self.sigs_stamp = ss;
            if let Ok(text) = std::fs::read_to_string(cfg_dir.join("signatures.json")) {
                match serde_json::from_str::<HashMap<String, Signature>>(&text) {
                    Ok(s) => {
                        self.sigs = s;
                        println!(
                            "config: reloaded signatures.json ({} entries)",
                            self.sigs.len()
                        );
                    }
                    Err(e) => eprintln!(
                        "warning: hot-reload signatures.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let prs = stamp_of(&cfg_dir.join("profiles.json"));
        if prs != self.profs_stamp && prs.is_some() {
            self.profs_stamp = prs;
            if let Ok(text) = std::fs::read_to_string(cfg_dir.join("profiles.json")) {
                match serde_json::from_str::<Vec<Profile>>(&text) {
                    Ok(p) if !p.is_empty() => {
                        self.compiled_profs = CompiledProfiles::from_profiles(&p);
                        self.profs = p;
                        println!(
                            "config: reloaded profiles.json ({} entries)",
                            self.profs.len()
                        );
                    }
                    Ok(_) => eprintln!("warning: hot-reload profiles.json empty; keeping previous"),
                    Err(e) => eprintln!(
                        "warning: hot-reload profiles.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let bs = stamp_of(&cfg_dir.join("bruises_config.json"));
        if bs != self.bruises_stamp && bs.is_some() {
            self.bruises_stamp = bs;
            if let Ok(text) = std::fs::read_to_string(cfg_dir.join("bruises_config.json")) {
                match serde_json::from_str::<BruiseConfig>(&text) {
                    Ok(b) if b.validate().is_ok() => {
                        self.bruises_cfg = b;
                        println!("config: reloaded bruises_config.json");
                    }
                    Ok(_) => eprintln!(
                        "warning: hot-reload bruises_config.json failed validation; keeping previous"
                    ),
                    Err(e) => eprintln!(
                        "warning: hot-reload bruises_config.json parse error ({e}); keeping previous"
                    ),
                }
            }
        }

        let cs = stamp_of(&cfg_dir.join("couplings.json"));
        if cs != self.couplings_stamp && cs.is_some() {
            self.couplings_stamp = cs;
            let (mat, warns) = CouplingMatrix::load_checked(cfg_dir);
            if warns.is_empty() {
                self.couplings = mat;
                println!(
                    "config: reloaded couplings.json ({} edges)",
                    self.couplings.len()
                );
            } else {
                for w in warns {
                    eprintln!("warning: hot-reload {w}; keeping previous");
                }
            }
        }
    }
}

fn report_with(state: &HeartState, params: &Params, profs: &[Profile], label: &str) {
    let now = state.now();
    let (readings, conf, is_resting) = profiles::recognise_with_baseline(
        profs,
        &now,
        &params.baseline,
        state.last_source.as_deref(),
        Some(state.current_dilation()),
    );
    let names: Vec<String> = readings
        .iter()
        .map(|r| format!("{} ({:.0}%)", r.name, r.share * 100.0))
        .collect();
    let rest_tag = if is_resting { " [resting]" } else { "" };
    println!(
        "[{}] feeling: {}{} | confidence {:.2} | flooded: {} | span tau {:.0} rings | felt age {:.0} rings | dilation {:.2}",
        label,
        names.join(", "),
        rest_tag,
        conf,
        state.flooded,
        state.current_span_tau(),
        state.felt_age_rings,
        state.current_dilation()
    );
    let ist_h = ist_hour_from_unix(state.last_tick_ts.unwrap_or_else(unix_now_s));
    let (_, phase_label) = modulated_baseline_for_ist_hour(&params.baseline, ist_h);
    println!(
        "    time: IST {:02}:{:02} ({}, modulation {}) | lifetime density {:.2}x | aging accel {:.3}x",
        ist_h.floor() as u32,
        ((ist_h.fract() * 60.0).floor() as u32) % 60,
        phase_label,
        if params.day_cycle_enabled {
            "ON"
        } else {
            "OFF"
        },
        state.lifetime_density(),
        state.aging_acceleration()
    );
    let mut dials: Vec<(&'static str, f64)> = now.iter().into_iter().collect();
    dials.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top: Vec<String> = dials
        .iter()
        .take(5)
        .map(|(n, v)| format!("{} {:.2}", n, v))
        .collect();
    println!("    top dials: {}", top.join(", "));
}

fn sanitize_label(label: &str) -> Result<String, String> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err("label must not be empty".into());
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed == "."
    {
        return Err(format!("unsafe sandbox label '{label}'"));
    }
    Ok(trimmed.to_string())
}

fn demo(sandbox_dir: &Path) -> Result<(), String> {
    ensure_dir(sandbox_dir).map_err(|e| format!("create demo dir failed: {e}"))?;
    for f in ["ledger.jsonl", "transitions.jsonl", "unmapped_states.jsonl"] {
        let _ = std::fs::remove_file(sandbox_dir.join(f));
    }
    let params = Params::default();
    let profs = profiles::builtin_profiles();
    let mut s = HeartState::new(&params);
    let mut seen = HashSet::new();
    let mk = |ts: f64, stimulus: &str, why: &str, surprise: f64, pairs: &[(&str, f64)]| Moment {
        ts,
        source: "hand".into(),
        stimulus: stimulus.into(),
        why: why.into(),
        uncertainty: 0.1,
        surprise,
        pushes: pairs
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect::<HashMap<_, _>>(),
        colour: None,
        texture: None,
        novelty: None,
        lastness: None,
        imagined: None,
        surprise_source: None,
    };

    println!(
        "-- a heart, beating for the first time (isolated sandbox: {}) --",
        sandbox_dir.display()
    );
    report_with(&s, &params, &profs, "birth");

    let m1 = mk(
        1.0,
        "motif_return_changed",
        "someone I know, walking past — older, marked",
        0.7,
        &[("ache", 0.45), ("nostalgia", 0.55), ("pull", 0.3)],
    );
    ledger::commit_moment(sandbox_dir, &mut s, &params, &profs, &mut seen, &m1)
        .map_err(|e| e.to_string())?;
    s.tick(&params, 30.0, 0.8, 0.6, 1.0);
    report_with(&s, &params, &profs, "the motif returns, changed");

    let m2 = mk(
        31.0,
        "drop_denied_twice",
        "promised, withheld, promised, withheld",
        0.5,
        &[("tension", 0.5), ("heat", 0.35), ("frustration", 0.4)],
    );
    ledger::commit_moment(sandbox_dir, &mut s, &params, &profs, &mut seen, &m2)
        .map_err(|e| e.to_string())?;
    s.tick(&params, 20.0, 0.9, 0.3, 1.0);
    report_with(&s, &params, &profs, "the drop is denied");

    let m3 = mk(
        51.0,
        "resolution_home",
        "it comes home at last, and it was worth the ache",
        0.8,
        &[
            ("release", 0.7),
            ("euphoria", 0.6),
            ("valence", 0.5),
            ("ache", -0.2),
        ],
    );
    ledger::commit_moment(sandbox_dir, &mut s, &params, &profs, &mut seen, &m3)
        .map_err(|e| e.to_string())?;
    s.tick(&params, 45.0, 0.9, 0.5, 1.6);
    report_with(&s, &params, &profs, "resolution — lastness thickens it");

    ledger::save_snapshot(sandbox_dir, &s).map_err(|e| e.to_string())?;
    println!(
        "sandbox state saved to {}/state.json; moments in {}/ledger.jsonl",
        sandbox_dir.display(),
        sandbox_dir.display()
    );
    Ok(())
}

/// Process any atomic `inbox/*.ctrl.json` maintenance requests while the daemon
/// holds `heart.lock`, updating in-memory stores and stamps and writing atomic
/// `.ctrl-ack-<id>.json` acknowledgments.
#[allow(clippy::too_many_arguments)]
fn process_daemon_maintenance_requests(
    dir: &Path,
    cfg: &ConfigState,
    expect_model: &mut ExpectModel,
    bruise_store: &mut BruiseStore,
    affinity_store: &mut AffinityStore,
    chapter_store: &mut ChapterStore,
    sync: &mut DaemonSyncState,
) {
    let req_files = match ledger::list_maintenance_requests(dir) {
        Ok(files) => files,
        Err(e) => {
            eprintln!("error: maintenance control scan failed: {e}");
            return;
        }
    };
    for req_path in req_files {
        let text = match std::fs::read_to_string(&req_path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!(
                    "warning: unreadable control file {}: {e}",
                    req_path.display()
                );
                continue;
            }
        };
        let req = match serde_json::from_str::<ledger::MaintenanceRequest>(text.trim()) {
            Ok(r) => r,
            Err(e) => {
                eprintln!(
                    "warning: malformed control file {}: {e}",
                    req_path.display()
                );
                let _ = std::fs::remove_file(&req_path);
                continue;
            }
        };
        let resp = match req.action {
            ledger::MaintenanceAction::Compact {
                max_bytes,
                keep_lines,
            } => match ledger::compact_data_dir(dir, max_bytes, keep_lines) {
                Ok(reports) => {
                    if reports.iter().any(|r| r.file == "bruises.jsonl") {
                        *bruise_store = BruiseStore::load(dir);
                    }
                    if reports.iter().any(|r| r.file == "affinities.jsonl") {
                        *affinity_store = AffinityStore::load(dir);
                    }
                    if reports.iter().any(|r| r.file == "chapters.jsonl") {
                        chapter_store.reload_if_changed(dir);
                    }
                    sync.refresh_stamps(dir);
                    sync.last_compact = Instant::now();
                    ledger::MaintenanceResponse {
                        request_id: req.request_id.clone(),
                        ok: true,
                        error: None,
                        payload: serde_json::to_value(&reports).ok(),
                    }
                }
                Err(e) => ledger::MaintenanceResponse {
                    request_id: req.request_id.clone(),
                    ok: false,
                    error: Some(e.to_string()),
                    payload: None,
                },
            },
            ledger::MaintenanceAction::ExpectRebuild => {
                match ExpectModel::rebuild_from_ledger(dir).and_then(|m| {
                    m.save(dir)?;
                    Ok(m)
                }) {
                    Ok(model) => {
                        let payload = serde_json::to_value(&model).ok();
                        *expect_model = model;
                        sync.expect_stamp = stamp_of(&ExpectModel::model_path(dir));
                        ledger::MaintenanceResponse {
                            request_id: req.request_id.clone(),
                            ok: true,
                            error: None,
                            payload,
                        }
                    }
                    Err(e) => ledger::MaintenanceResponse {
                        request_id: req.request_id.clone(),
                        ok: false,
                        error: Some(e.to_string()),
                        payload: None,
                    },
                }
            }
            ledger::MaintenanceAction::BruiseRevisit { pattern, ts } => {
                match bruises::revisit_fade(dir, &pattern, ts, &cfg.bruises_cfg) {
                    Ok(Some(b)) => {
                        *bruise_store = BruiseStore::load(dir);
                        sync.bruises_stamp = stamp_of(&dir.join("bruises.jsonl"));
                        ledger::MaintenanceResponse {
                            request_id: req.request_id.clone(),
                            ok: true,
                            error: None,
                            payload: serde_json::to_value(&b).ok(),
                        }
                    }
                    Ok(None) => ledger::MaintenanceResponse {
                        request_id: req.request_id.clone(),
                        ok: false,
                        error: Some(format!("no bruise matching pattern '{pattern}'")),
                        payload: None,
                    },
                    Err(e) => ledger::MaintenanceResponse {
                        request_id: req.request_id.clone(),
                        ok: false,
                        error: Some(e.to_string()),
                        payload: None,
                    },
                }
            }
        };
        let _ = std::fs::remove_file(&req_path);
        if let Err(e) = ledger::write_maintenance_response(dir, &resp) {
            eprintln!("error: failed to write maintenance ack: {e}");
        }
    }
}

/// One deterministic iteration of the daemon loop. Separated from the sleep
/// loop so inbox-triggered flood journaling and idle snapshot throttling can
/// be directly verified by regression tests.
///
/// VM hot-path optimizations:
/// - Reuses caller-owned `BruiseStore` and `AffinityStore` in RAM across ticks.
/// - Uses L1-packed zero-allocation `CompiledProfiles::recognise_top3_with_baseline`
///   on every tick; only allocates owned `Vec<Reading>` when a feeling or flood
///   transition actually occurs.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn daemon_step(
    dir: &Path,
    cfg: &mut ConfigState,
    s: &mut HeartState,
    seen: &mut HashSet<String>,
    expect_model: &mut ExpectModel,
    bruise_store: &mut BruiseStore,
    affinity_store: &mut AffinityStore,
    chapter_store: &mut ChapterStore,
    dt: f64,
    last_snapshot: &mut Instant,
    enforce_grace: bool,
) -> bool {
    let mut sync = DaemonSyncState::load(dir);
    daemon_step_with_sync(
        dir,
        cfg,
        s,
        seen,
        expect_model,
        bruise_store,
        affinity_store,
        chapter_store,
        &mut sync,
        dt,
        last_snapshot,
        enforce_grace,
    )
}

#[allow(clippy::too_many_arguments)]
fn daemon_step_with_sync(
    dir: &Path,
    cfg: &mut ConfigState,
    s: &mut HeartState,
    seen: &mut HashSet<String>,
    expect_model: &mut ExpectModel,
    bruise_store: &mut BruiseStore,
    affinity_store: &mut AffinityStore,
    chapter_store: &mut ChapterStore,
    sync: &mut DaemonSyncState,
    dt: f64,
    last_snapshot: &mut Instant,
    enforce_grace: bool,
) -> bool {
    cfg.reload_if_changed(dir);
    sync.reload_external_if_changed(dir, expect_model, bruise_store, affinity_store);
    process_daemon_maintenance_requests(
        dir,
        cfg,
        expect_model,
        bruise_store,
        affinity_store,
        chapter_store,
        sync,
    );

    // Capture pre-step flood & mirror state BEFORE inbox ingestion so floods
    // triggered directly by an arriving moment are ALWAYS journaled!
    let pre_now = s.now();
    let was_flooded = s.flooded;

    let inbox_summary = match ledger::process_inbox_once_full(
        dir,
        s,
        &cfg.params,
        &cfg.sigs,
        &cfg.profs,
        seen,
        Some(expect_model),
        Some(&cfg.bruises_cfg),
        Some(bruise_store),
        Some(affinity_store),
        Some(&cfg.couplings),
        enforce_grace,
    ) {
        Ok(sum) => {
            for (stim, why) in &sum.applied_log {
                println!("moment: {stim} — {why}");
            }
            if sum.applied_moments > sum.applied_log.len() {
                println!(
                    "moment: ... +{} more in batch",
                    sum.applied_moments - sum.applied_log.len()
                );
            }
            sum
        }
        Err(e) => {
            eprintln!("error: inbox scan failed: {e}");
            ledger::InboxSummary {
                peak_lastness: 1.0,
                ..Default::default()
            }
        }
    };
    if inbox_summary.applied_moments > 0 {
        sync.refresh_stamps(dir);
    }

    let novelty = if inbox_summary.applied_moments > 0 {
        inbox_summary.peak_novelty
    } else {
        0.0
    };
    let lastness = if inbox_summary.applied_moments > 0 {
        inbox_summary.peak_lastness
    } else {
        1.0
    };

    s.last_tick_ts = Some(unix_now_s());
    s.tick(&cfg.params, dt, 1.0, novelty, lastness);

    let post_now = s.now();
    let (top3, _is_resting) = cfg.compiled_profs.recognise_top3_with_baseline(
        &post_now,
        &cfg.params.baseline,
        s.last_source.as_deref(),
        Some(s.current_dilation()),
    );
    let feeling = if top3.count > 0 {
        top3.names[0]
    } else {
        "unmapped"
    };

    let feeling_changed = s.last_feeling.as_deref() != Some(feeling);
    let flood_changed = s.flooded != was_flooded;

    chapter_store.reload_if_changed(dir);
    if chapter_store.current().is_some() && !inbox_summary.applied_chapter_events.is_empty() {
        for (ev_ts, ev_stim, imagined) in &inbox_summary.applied_chapter_events {
            if *imagined {
                continue;
            }
            let tmp_m = Moment {
                ts: *ev_ts,
                source: s.last_source.clone().unwrap_or_default(),
                stimulus: ev_stim.clone(),
                why: String::new(),
                uncertainty: 0.0,
                surprise: 0.0,
                pushes: HashMap::new(),
                colour: None,
                texture: None,
                novelty: None,
                lastness: None,
                imagined: None,
                surprise_source: None,
            };
            let _ = chapter_store.record_moment(dir, &tmp_m, feeling, &post_now, s.flooded);
        }
    }

    if feeling_changed || flood_changed {
        let feeling_owned = feeling.to_string();
        let readings = top3.to_readings();
        let conf = top3.confidence;
        s.last_feeling = Some(feeling_owned.clone());
        let ts = unix_now_s();
        let flood_tag = if flood_changed {
            if s.flooded {
                " [FLOOD ENTER]"
            } else {
                " [FLOOD EXIT]"
            }
        } else {
            ""
        };
        let line = format!(
            "- t={} feeling: {}{} | tau {:.0} rings | felt age {:.0} rings\n",
            ts as u64,
            feeling_owned,
            flood_tag,
            s.current_span_tau(),
            s.felt_age_rings
        );
        if let Err(e) = ledger::append_journal_line(dir, &line) {
            eprintln!("error: journal write failed: {e}");
        } else {
            println!("journal: {}", line.trim());
        }

        let tr = ledger::TransitionRecord {
            ts,
            kind: if flood_changed {
                if s.flooded {
                    "flood_enter"
                } else {
                    "flood_exit"
                }
            } else {
                "feeling_shift"
            }
            .into(),
            stimulus: None,
            why: None,
            dedup_key: None,
            pre_now,
            post_now,
            top_feelings: readings,
            confidence: conf,
            flooded: s.flooded,
            tau_rings: s.tau_rings,
            felt_age_rings: s.felt_age_rings,
            wall_age_s: s.wall_age_s,
        };
        let _ = ledger::append_transition(dir, &tr);
    }

    // Persist snapshot immediately on any real event/shift/flood, or throttle
    // idle snapshots to once every 60s to spare VM disk fsyncs.
    let should_save = inbox_summary.applied_moments > 0
        || inbox_summary.span_events > 0
        || feeling_changed
        || flood_changed
        || last_snapshot.elapsed() >= IDLE_SNAPSHOT_INTERVAL;

    if should_save {
        if let Err(e) = ledger::save_snapshot(dir, s) {
            eprintln!("error: snapshot save failed: {e}");
        } else {
            *last_snapshot = Instant::now();
        }
    }

    // Periodic daemon-owned compaction while holding heart.lock with no batch
    // commit in flight, keeping 24x7 VM logs bounded without dropping live moments.
    if sync.last_compact.elapsed() >= sync.compact_interval {
        match ledger::compact_data_dir(dir, sync.compact_max_bytes, sync.compact_keep_lines) {
            Ok(reports) => {
                if !reports.is_empty() {
                    for r in &reports {
                        println!(
                            "daemon compact: {} ({:.1} KiB -> {:.1} KiB, kept {} lines) -> {}",
                            r.file,
                            r.original_bytes as f64 / 1024.0,
                            r.new_bytes as f64 / 1024.0,
                            r.kept_lines,
                            r.archived_path
                        );
                    }
                    if reports.iter().any(|r| r.file == "bruises.jsonl") {
                        *bruise_store = BruiseStore::load(dir);
                    }
                    if reports.iter().any(|r| r.file == "affinities.jsonl") {
                        *affinity_store = AffinityStore::load(dir);
                    }
                    if reports.iter().any(|r| r.file == "chapters.jsonl") {
                        chapter_store.reload_if_changed(dir);
                    }
                    sync.refresh_stamps(dir);
                }
            }
            Err(e) => eprintln!("error: daemon periodic compaction failed: {e}"),
        }
        sync.last_compact = Instant::now();
    }

    should_save
}

/// The living 24x7 VM service: stays <= 100 MB (targets ~3 MB RSS), NEVER opens
/// SQLite and NEVER loads ML models. Handles SIGTERM/SIGINT gracefully.
fn daemon(dir: &Path) -> Result<(), String> {
    SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
    install_signal_handlers();

    ensure_dir(dir).map_err(|e| format!("create data dir failed: {e}"))?;
    let _lock = ledger::DaemonLock::acquire(dir).map_err(|e| {
        format!(
            "cannot acquire {}/heart.lock (another daemon running?): {e}",
            dir.display()
        )
    })?;

    let mut cfg = ConfigState::load(dir);
    let inbox = dir.join("inbox");
    ensure_dir(&inbox).map_err(|e| format!("create inbox failed: {e}"))?;

    let mut s = ledger::load_snapshot(dir).unwrap_or_else(|| HeartState::new(&cfg.params));
    let mut seen = ledger::load_seen_dedup_keys(dir);
    let mut expect_model = ExpectModel::load_or_default(dir);
    if expect_model.total_events == 0 && dir.join("ledger.jsonl").exists() {
        if let Ok(rebuilt) = ExpectModel::rebuild_from_ledger(dir) {
            if rebuilt.total_events > 0 {
                let _ = rebuilt.save(dir);
                expect_model = rebuilt;
            }
        }
    }
    let mut bruise_store = BruiseStore::load(dir);
    let mut affinity_store = AffinityStore::load(dir);
    let mut chapter_store = ChapterStore::load(dir);

    let boot_ts = unix_now_s();
    let offline_s = s.catch_up_offline(&cfg.params, boot_ts);
    if offline_s > 0.0 {
        println!(
            "daemon: caught up {:.1}s of offline elapsed time",
            offline_s
        );
    }

    if s.last_feeling.is_none() && s.wall_age_s > 0.0 {
        let (r, _) = cfg.compiled_profs.recognise_top3_with_baseline(
            &s.now(),
            &cfg.params.baseline,
            s.last_source.as_deref(),
            Some(s.current_dilation()),
        );
        s.last_feeling = Some(if r.count > 0 {
            r.names[0].to_string()
        } else {
            "unmapped".into()
        });
    }

    println!(
        "heart daemon alive — data: {} | inbox: {}",
        dir.display(),
        inbox.display()
    );
    let _ = std::io::stdout().flush();

    let mut last_instant = Instant::now();
    let mut last_snapshot = Instant::now();
    let mut sync = DaemonSyncState::load(dir);
    while !SHUTDOWN_REQUESTED.load(Ordering::SeqCst) {
        let now_instant = Instant::now();
        let dt = now_instant
            .duration_since(last_instant)
            .as_secs_f64()
            .max(0.001);
        last_instant = now_instant;

        daemon_step_with_sync(
            dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect_model,
            &mut bruise_store,
            &mut affinity_store,
            &mut chapter_store,
            &mut sync,
            dt,
            &mut last_snapshot,
            true,
        );
        let _ = std::io::stdout().flush();

        // Interruptible 5-second sleep (wakes within 100ms on SIGTERM/SIGINT).
        for _ in 0..50 {
            if SHUTDOWN_REQUESTED.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    // Graceful shutdown: flush final durable snapshot and let `_lock` drop cleanly.
    s.last_tick_ts = Some(unix_now_s());
    if let Err(e) = ledger::save_snapshot(dir, &s) {
        eprintln!("error: final shutdown snapshot failed: {e}");
    }
    println!("heart daemon stopped cleanly.");
    let _ = std::io::stdout().flush();
    Ok(())
}

/// Fast sandbox replay: writes logs via buffered strings and flushes once at the
/// end of the song (100x faster on large feeds while preserving exact state/output).
/// When `living == true`, runs with live `ExpectModel`, `BruiseStore`, and `AffinityStore`
/// inside the sandbox run directory.
fn run_feed_sandbox(
    config_dir: &Path,
    feed_path: &Path,
    sandbox_root: &Path,
    label: &str,
    living: bool,
) -> Result<erza_heart::state::SpanRecord, String> {
    let safe_label = sanitize_label(label)?;
    let cfg = ConfigState::load(config_dir);
    let text = std::fs::read_to_string(feed_path)
        .map_err(|e| format!("feed file '{}' unreadable: {e}", feed_path.display()))?;

    let run_dir = sandbox_root.join(&safe_label);
    ensure_dir(&run_dir).map_err(|e| format!("create sandbox dir failed: {e}"))?;
    for f in [
        "ledger.jsonl",
        "transitions.jsonl",
        "unmapped_states.jsonl",
        "spans.jsonl",
        "bruises.jsonl",
        "affinities.jsonl",
        "expect_model.json",
    ] {
        let _ = std::fs::remove_file(run_dir.join(f));
    }

    let mut s = HeartState::new(&cfg.params);
    let mut seen = HashSet::new();
    let mut ledger_buf = String::new();
    let mut trans_buf = String::new();
    let mut unmapped_buf = String::new();
    let mut expect_model = ExpectModel::default();
    let mut bruise_store = BruiseStore::default();
    let mut affinity_store = AffinityStore::default();
    let mut bruise_events: Vec<BruiseEvent> = Vec::new();
    let mut affinity_events: Vec<AffinityEvent> = Vec::new();

    s.begin_span(&safe_label);
    if living {
        println!(
            "— feeding '{}' (living mode: expect + bruises + affinities) —",
            safe_label
        );
    } else {
        println!("— feeding '{}' —", safe_label);
    }

    let mut prev_ts: Option<f64> = None;
    let mut prev_novelty: f64 = 0.0;
    let mut prev_lastness: f64 = 1.0;

    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let parsed = Moment::parse_json(line)
            .map_err(|e| format!("line {} invalid moment JSON: {e}", idx + 1))?;
        let mut m = signatures::resolve(parsed.moment, &cfg.sigs);
        if living && !parsed.has_explicit_surprise {
            m.surprise = expect_model.surprise_for_moment(&m.source, &m.stimulus, m.ts);
            m.surprise_source = Some("expect_v2".into());
        }
        m.validate()
            .map_err(|e| format!("line {} invalid moment: {e}", idx + 1))?;

        let gap = match prev_ts {
            None => {
                if m.ts >= 1_000_000_000.0 {
                    prev_ts = Some(m.ts);
                    0.0
                } else {
                    prev_ts = Some(m.ts);
                    m.ts.max(0.0)
                }
            }
            Some(prev) => {
                if m.ts < prev {
                    eprintln!(
                        "warning: line {} timestamp {:.2} precedes previous {:.2}; clamping gap to 0 without rewinding",
                        idx + 1,
                        m.ts,
                        prev
                    );
                    0.0
                } else {
                    prev_ts = Some(m.ts);
                    m.ts - prev
                }
            }
        };

        if gap > 0.0 {
            s.tick(&cfg.params, gap, 0.9, prev_novelty, prev_lastness);
        }

        let key = m.dedup_key();
        if seen.insert(key.clone()) {
            let total_mult = if living {
                let (b_mult, b_ev) = bruise_store.evaluate(&m, &cfg.bruises_cfg);
                if let Some(ev) = b_ev {
                    bruise_events.push(ev);
                }
                let (a_mult, a_ev) = affinity_store.evaluate(&m);
                if let Some(ev) = a_ev {
                    affinity_events.push(ev);
                }
                (b_mult * a_mult).clamp(0.5, 2.5)
            } else {
                1.0
            };

            let pre_now = s.now();
            s.note_source(&m.source);
            let eff_pushes = if living && !cfg.couplings.is_empty() {
                Some(cfg.couplings.expand_pushes(&m.pushes))
            } else {
                None
            };
            s.apply_push(
                &cfg.params,
                eff_pushes.as_ref().unwrap_or(&m.pushes),
                m.strength() * total_mult,
            );
            if living && m.imagined != Some(true) {
                expect_model.observe_moment(&m.source, &m.stimulus, m.ts);
            }
            let post_now = s.now();
            let (readings, conf) = profiles::recognise_in(
                &cfg.profs,
                &post_now,
                s.last_source.as_deref(),
                Some(s.current_dilation()),
            );

            if let Ok(ml) = serde_json::to_string(&m) {
                ledger_buf.push_str(&ml);
                ledger_buf.push('\n');
            }
            let tr = ledger::TransitionRecord {
                ts: m.ts,
                kind: "moment".into(),
                stimulus: Some(m.stimulus.clone()),
                why: Some(m.why.clone()),
                dedup_key: Some(key),
                pre_now,
                post_now,
                top_feelings: readings.clone(),
                confidence: conf,
                flooded: s.flooded,
                tau_rings: s.tau_rings,
                felt_age_rings: s.felt_age_rings,
                wall_age_s: s.wall_age_s,
            };
            if let Ok(tl) = serde_json::to_string(&tr) {
                trans_buf.push_str(&tl);
                trans_buf.push('\n');
            }
            if conf < 0.35 {
                let un = ledger::UnmappedRecord {
                    ts: m.ts,
                    confidence: conf,
                    now: post_now,
                    cause_summary: Some(format!("{}: {}", m.stimulus, m.why)),
                };
                if let Ok(ul) = serde_json::to_string(&un) {
                    unmapped_buf.push_str(&ul);
                    unmapped_buf.push('\n');
                }
            }

            let names: Vec<String> = readings
                .iter()
                .map(|r| format!("{} {:.0}%", r.name, r.share * 100.0))
                .collect();
            println!(
                "t={:>6.1}s  {:<28} -> {} (conf {:.2}, tau {:.0})",
                m.ts,
                m.stimulus,
                names.join(" / "),
                conf,
                s.current_span_tau()
            );
        }

        prev_novelty = m.novelty.unwrap_or(m.surprise).clamp(0.0, 1.0);
        prev_lastness = m.lastness.unwrap_or_else(|| {
            if m.stimulus == "song_outro_ending" || m.stimulus == "ending_lastness_relational" {
                1.5
            } else {
                1.0
            }
        });
    }

    let _ = std::fs::write(run_dir.join("ledger.jsonl"), ledger_buf);
    let _ = std::fs::write(run_dir.join("transitions.jsonl"), trans_buf);
    if !unmapped_buf.is_empty() {
        let _ = std::fs::write(run_dir.join("unmapped_states.jsonl"), unmapped_buf);
    }
    if living {
        let _ = bruises::append_bruise_events(&run_dir, &bruise_events);
        let _ = affinities::append_affinity_events(&run_dir, &affinity_events);
        let _ = expect_model.save(&run_dir);
    }

    let rec = s
        .end_span()
        .ok_or_else(|| "span unexpectedly missing".to_string())?;
    let _ = ledger::append_span(&run_dir, &rec);
    let _ = ledger::save_snapshot(&run_dir, &s);
    println!(
        "— span '{}': {:.0}s wall, {:.0} rings felt, dilation {:.2} —",
        rec.label, rec.wall_s, rec.tau_rings, rec.dilation
    );
    if living {
        let bruises_list = bruise_store.sorted_list();
        let aff_list = affinity_store.sorted_list();
        let w = want::compute_want(
            &s,
            &cfg.params,
            &cfg.profs,
            &cfg.sigs,
            &expect_model,
            &bruises_list,
            &aff_list,
        );
        println!(
            "— living: {} bruises, {} affinities | racing {:.2} | want: {} —",
            bruises_list.len(),
            aff_list.len(),
            w.anticipation.racing,
            w.summary
        );
    }
    Ok(rec)
}

#[derive(Debug, Serialize)]
struct StatusSnapshot {
    feelings: Vec<Reading>,
    confidence: f64,
    resting: bool,
    baseline_distance: f64,
    flooded: bool,
    span_tau_rings: f64,
    felt_age_rings: f64,
    wall_age_s: f64,
    dilation: f64,
    ist_time: String,
    ist_phase: String,
    day_cycle_enabled: bool,
    lifetime_density: f64,
    aging_acceleration: f64,
    last_source: Option<String>,
    top_dials: Vec<(String, f64)>,
    dials: Dials,
}

#[derive(Debug, Serialize)]
struct PulseSnapshot {
    status: StatusSnapshot,
    want: WantReading,
    recent_arc: EmotionalArc,
    bruise_count: usize,
    top_bruises: Vec<Bruise>,
    affinity_count: usize,
    top_affinities: Vec<Affinity>,
    expect_events: u64,
}

fn build_status_snapshot(state: &HeartState, params: &Params, profs: &[Profile]) -> StatusSnapshot {
    let now = state.now();
    let bdist = profiles::baseline_distance(&now, &params.baseline);
    let (feelings, conf, resting) = profiles::recognise_with_baseline(
        profs,
        &now,
        &params.baseline,
        state.last_source.as_deref(),
        Some(state.current_dilation()),
    );
    let ist_h = ist_hour_from_unix(state.last_tick_ts.unwrap_or_else(unix_now_s));
    let (_, phase_label) = modulated_baseline_for_ist_hour(&params.baseline, ist_h);
    let mut dials_vec: Vec<(String, f64)> = now
        .iter()
        .into_iter()
        .map(|(k, v)| (k.to_string(), (v * 1000.0).round() / 1000.0))
        .collect();
    dials_vec.sort_by(|a, b| b.1.total_cmp(&a.1));
    dials_vec.truncate(6);

    StatusSnapshot {
        feelings,
        confidence: (conf * 1000.0).round() / 1000.0,
        resting,
        baseline_distance: (bdist * 1000.0).round() / 1000.0,
        flooded: state.flooded,
        span_tau_rings: (state.current_span_tau() * 100.0).round() / 100.0,
        felt_age_rings: (state.felt_age_rings * 100.0).round() / 100.0,
        wall_age_s: (state.wall_age_s * 100.0).round() / 100.0,
        dilation: (state.current_dilation() * 1000.0).round() / 1000.0,
        ist_time: format!(
            "{:02}:{:02}",
            ist_h.floor() as u32,
            ((ist_h.fract() * 60.0).floor() as u32) % 60
        ),
        ist_phase: phase_label.to_string(),
        day_cycle_enabled: params.day_cycle_enabled,
        lifetime_density: (state.lifetime_density() * 1000.0).round() / 1000.0,
        aging_acceleration: (state.aging_acceleration() * 1000.0).round() / 1000.0,
        last_source: state.last_source.clone(),
        top_dials: dials_vec,
        dials: now,
    }
}

fn build_pulse_snapshot(dir: &Path, state: &HeartState, cfg: &ConfigState) -> PulseSnapshot {
    let status = build_status_snapshot(state, &cfg.params, &cfg.profs);
    let expect_model = ExpectModel::load_or_default(dir);
    let bruises_list = bruises::load_bruises(dir);
    let affinities_list = affinities::load_affinities(dir);
    let want_reading = want::compute_want(
        state,
        &cfg.params,
        &cfg.profs,
        &cfg.sigs,
        &expect_model,
        &bruises_list,
        &affinities_list,
    );
    let recent_arc = arc::compute_arc(dir, 12).unwrap_or_else(|_| arc::summarize_arc(&[]));
    PulseSnapshot {
        status,
        want: want_reading,
        recent_arc,
        bruise_count: bruises_list.len(),
        top_bruises: bruises_list.into_iter().take(5).collect(),
        affinity_count: affinities_list.len(),
        top_affinities: affinities_list.into_iter().take(5).collect(),
        expect_events: expect_model.total_events,
    }
}

fn cmd_expect(dir: &Path, args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let offline_only = args.iter().any(|a| a == "--offline");
    let pos: Vec<&str> = args
        .iter()
        .filter(|a| a.as_str() != "--json" && a.as_str() != "--offline")
        .map(|s| s.as_str())
        .collect();
    let sub = pos.first().copied().unwrap_or("show");
    match sub {
        "rebuild" => {
            let model = match ledger::DaemonLock::acquire(dir) {
                Ok(_lock) => {
                    let m = ExpectModel::rebuild_from_ledger(dir).map_err(|e| e.to_string())?;
                    m.save(dir).map_err(|e| e.to_string())?;
                    m
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if offline_only {
                        return Err(format!(
                            "cannot run offline expect rebuild while live daemon holds {}/heart.lock",
                            dir.display()
                        ));
                    }
                    let (req_id, req_path) = ledger::submit_maintenance_request(
                        dir,
                        ledger::MaintenanceAction::ExpectRebuild,
                    )
                    .map_err(|err| format!("enqueue expect rebuild failed: {err}"))?;
                    let resp = ledger::wait_for_maintenance_response(
                        dir,
                        &req_id,
                        &req_path,
                        maintenance_ack_timeout(),
                    )?;
                    if !resp.ok {
                        return Err(resp
                            .error
                            .unwrap_or_else(|| "daemon rejected expect rebuild".into()));
                    }
                    resp.payload
                        .and_then(|v| serde_json::from_value::<ExpectModel>(v).ok())
                        .unwrap_or_else(|| ExpectModel::load_or_default(dir))
                }
                Err(e) => {
                    return Err(format!(
                        "cannot acquire {}/heart.lock for expect rebuild: {e}",
                        dir.display()
                    ));
                }
            };
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&model).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "expect: rebuilt v{} from ledger ({} events, {} unique stimuli) -> {}",
                    model.schema_version,
                    model.total_events,
                    model.unigrams.len(),
                    ExpectModel::model_path(dir).display()
                );
            }
            Ok(())
        }
        "predict" => {
            let mut src_filter: Option<&str> = None;
            let mut clean_pos: Vec<&str> = Vec::new();
            let mut pi = 1;
            while pi < pos.len() {
                if pos[pi] == "--source" {
                    src_filter = pos.get(pi + 1).copied();
                    pi += 2;
                } else {
                    clean_pos.push(pos[pi]);
                    pi += 1;
                }
            }
            let prev = clean_pos
                .first()
                .copied()
                .ok_or_else(|| "usage: erza-heart expect predict <prev_stimulus> [next_stimulus] [--source <src>] [--json]".to_string())?;
            let model = ExpectModel::load_or_default(dir);
            if let Some(next) = clean_pos.get(1).copied() {
                let p = model.probability_given_v2(src_filter, None, prev, next);
                let s = model.surprise_given_source(src_filter, prev, next);
                let h = model.entropy_bits_from(prev);
                if as_json {
                    let obj = serde_json::json!({
                        "schema_version": model.schema_version,
                        "source": src_filter,
                        "prev": prev,
                        "next": next,
                        "probability": p,
                        "surprise": s,
                        "entropy_bits": h,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&obj).map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "P({next} | {prev}{}) = {:.4} | surprise = {:.3} | H(next | {prev}) = {:.2} bits",
                        src_filter.map(|s| format!(", src={s}")).unwrap_or_default(),
                        p,
                        s,
                        h
                    );
                }
            } else {
                let top = model.top_next_for_source(src_filter, prev, 8);
                let h = model.entropy_bits_from(prev);
                if as_json {
                    let next_list: Vec<_> = top
                        .into_iter()
                        .map(|(nxt, p, c)| serde_json::json!({"stimulus": nxt, "probability": p, "count": c}))
                        .collect();
                    let obj = serde_json::json!({
                        "schema_version": model.schema_version,
                        "source": src_filter,
                        "prev": prev,
                        "entropy_bits": h,
                        "total_events": model.total_events,
                        "top_next": next_list,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&obj).map_err(|e| e.to_string())?
                    );
                } else {
                    println!(
                        "expect v{} after '{}' (entropy {:.2} bits, {} total events):",
                        model.schema_version, prev, h, model.total_events
                    );
                    for (nxt, p, c) in top {
                        println!("  -> {:<28} p={:.3}  count={}", nxt, p, c);
                    }
                }
            }
            Ok(())
        }
        "show" => {
            let model = ExpectModel::load_or_default(dir);
            let sources: Vec<&str> = model.by_source.keys().map(|s| s.as_str()).collect();
            if as_json {
                let top_next: Vec<_> = model
                    .prev1
                    .as_deref()
                    .map(|p1| {
                        model
                            .top_next(p1, 5)
                            .into_iter()
                            .map(|(nxt, p, c)| serde_json::json!({"stimulus": nxt, "probability": p, "count": c}))
                            .collect()
                    })
                    .unwrap_or_default();
                let obj = serde_json::json!({
                    "schema_version": model.schema_version,
                    "total_events": model.total_events,
                    "unique_stimuli": model.unigrams.len(),
                    "sources": sources,
                    "prev1": model.prev1,
                    "prev2": model.prev2,
                    "last_source": model.last_source,
                    "mean_dt_s": (model.mean_dt_s * 100.0).round() / 100.0,
                    "dt_std_s": (model.dt_std_s() * 100.0).round() / 100.0,
                    "ema_surprise": (model.ema_surprise * 1000.0).round() / 1000.0,
                    "high_surprise_streak": model.high_surprise_streak,
                    "perplexity_estimate": (model.perplexity_estimate() * 100.0).round() / 100.0,
                    "likely_next": top_next,
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&obj).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "expect model v{}: {} events, {} stimuli, sources={:?}, prev1={:?}, prev2={:?}",
                    model.schema_version,
                    model.total_events,
                    model.unigrams.len(),
                    sources,
                    model.prev1,
                    model.prev2
                );
                println!(
                    "  rhythm: mean_dt={:.1}s std={:.1}s ({} samples) | calibration: ema_s={:.3} ppl={:.2} streak={}",
                    model.mean_dt_s,
                    model.dt_std_s(),
                    model.dt_samples,
                    model.ema_surprise,
                    model.perplexity_estimate(),
                    model.high_surprise_streak
                );
                if let Some(ref p1) = model.prev1 {
                    for (nxt, p, c) in model.top_next(p1, 5) {
                        println!("  likely next after '{p1}': {nxt:<28} p={p:.3} (n={c})");
                    }
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown expect subcommand '{other}' (use: show | rebuild | predict)"
        )),
    }
}

fn cmd_bruises(dir: &Path, args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let offline_only = args.iter().any(|a| a == "--offline");
    let pos: Vec<&str> = args
        .iter()
        .filter(|a| a.as_str() != "--json" && a.as_str() != "--offline")
        .map(|s| s.as_str())
        .collect();
    let sub = pos.first().copied().unwrap_or("list");
    let (cfg, warns) = BruiseConfig::load_checked(dir);
    for w in warns {
        eprintln!("warning: {w}");
    }
    match sub {
        "list" => {
            let list = bruises::load_bruises(dir);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?
                );
            } else if list.is_empty() {
                println!("no bruises recorded in {}/bruises.jsonl", dir.display());
            } else {
                println!("bruises ({} active patterns):", list.len());
                for b in list {
                    println!(
                        "  {:<28} tenderness={:.2} hits={} gentle_revisits={} — {}",
                        b.pattern, b.tenderness, b.hits, b.gentle_revisits, b.why
                    );
                }
            }
            Ok(())
        }
        "revisit" => {
            let pat = pos.get(1).copied().ok_or_else(|| {
                "usage: erza-heart bruises revisit <pattern> [--json]".to_string()
            })?;
            let now_ts = unix_now_s();
            let faded = match ledger::DaemonLock::acquire(dir) {
                Ok(_lock) => {
                    bruises::revisit_fade(dir, pat, now_ts, &cfg).map_err(|e| e.to_string())?
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if offline_only {
                        return Err(format!(
                            "cannot run offline bruises revisit while live daemon holds {}/heart.lock",
                            dir.display()
                        ));
                    }
                    let (req_id, req_path) = ledger::submit_maintenance_request(
                        dir,
                        ledger::MaintenanceAction::BruiseRevisit {
                            pattern: pat.to_string(),
                            ts: now_ts,
                        },
                    )
                    .map_err(|err| format!("enqueue bruises revisit failed: {err}"))?;
                    let resp = ledger::wait_for_maintenance_response(
                        dir,
                        &req_id,
                        &req_path,
                        maintenance_ack_timeout(),
                    )?;
                    if !resp.ok {
                        return Err(resp
                            .error
                            .unwrap_or_else(|| format!("no bruise matching pattern '{pat}'")));
                    }
                    resp.payload
                        .and_then(|v| serde_json::from_value::<Bruise>(v).ok())
                }
                Err(e) => {
                    return Err(format!(
                        "cannot acquire {}/heart.lock for bruises revisit: {e}",
                        dir.display()
                    ));
                }
            };
            match faded {
                Some(b) => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&b).map_err(|e| e.to_string())?
                        );
                    } else {
                        println!(
                            "bruise '{}' faded -> tenderness {:.3} (gentle_revisits={})",
                            b.pattern, b.tenderness, b.gentle_revisits
                        );
                    }
                    Ok(())
                }
                None => Err(format!("no bruise matching pattern '{pat}'")),
            }
        }
        other => Err(format!(
            "unknown bruises subcommand '{other}' (use: list | revisit <pattern>)"
        )),
    }
}

fn cmd_affinities(dir: &Path, args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let pos: Vec<&str> = args
        .iter()
        .filter(|a| a.as_str() != "--json")
        .map(|s| s.as_str())
        .collect();
    let sub = pos.first().copied().unwrap_or("list");
    match sub {
        "list" => {
            let list = affinities::load_affinities(dir);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?
                );
            } else if list.is_empty() {
                println!(
                    "no affinities recorded in {}/affinities.jsonl",
                    dir.display()
                );
            } else {
                println!("affinities ({} emergent favourites):", list.len());
                for a in list {
                    println!(
                        "  {:<28} strength={:.2} hits={} dial={} — {}",
                        a.pattern,
                        a.strength,
                        a.hits,
                        a.dominant_dial.as_deref().unwrap_or("-"),
                        a.why
                    );
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown affinities subcommand '{other}' (use: list [--json])"
        )),
    }
}

fn cmd_want(dir: &Path, args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let cfg = ConfigState::load(dir);
    let state = match ledger::load_snapshot(dir) {
        Some(s) => s,
        None => {
            if as_json {
                println!("null");
            } else {
                println!("no heart state yet in {}", dir.display());
            }
            return Ok(());
        }
    };
    let expect_model = ExpectModel::load_or_default(dir);
    let bruises_list = bruises::load_bruises(dir);
    let affinities_list = affinities::load_affinities(dir);
    let reading = want::compute_want(
        &state,
        &cfg.params,
        &cfg.profs,
        &cfg.sigs,
        &expect_model,
        &bruises_list,
        &affinities_list,
    );
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&reading).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "[want] imbalance {:.2} | racing {:.2} | {}",
            reading.imbalance, reading.anticipation.racing, reading.summary
        );
        if !reading.straining.is_empty() {
            let s: Vec<String> = reading
                .straining
                .iter()
                .map(|d| format!("{} +{:.2}", d.dial, d.amount))
                .collect();
            println!("    straining: {}", s.join(", "));
        }
        if !reading.lacking.is_empty() {
            let l: Vec<String> = reading
                .lacking
                .iter()
                .map(|d| format!("{} -{:.2}", d.dial, d.amount))
                .collect();
            println!("    lacking:   {}", l.join(", "));
        }
        if !reading.drawn_toward.is_empty() {
            let d: Vec<String> = reading
                .drawn_toward
                .iter()
                .map(|x| format!("[{}] {} ({:.2})", x.kind, x.name, x.alignment))
                .collect();
            println!("    drawn to:  {}", d.join(", "));
        }
        if !reading.guarding_against.is_empty() {
            println!("    guarding:  {}", reading.guarding_against.join(", "));
        }
        if !reading.anticipation.expected_next.is_empty() {
            let e: Vec<String> = reading
                .anticipation
                .expected_next
                .iter()
                .take(3)
                .map(|x| format!("{} ({:.0}%)", x.stimulus, x.probability * 100.0))
                .collect();
            println!(
                "    expecting (after {}, H={:.2}b): {}",
                reading
                    .anticipation
                    .after_stimulus
                    .as_deref()
                    .unwrap_or("-"),
                reading.anticipation.entropy_bits,
                e.join(", ")
            );
        }
    }
    Ok(())
}

fn cmd_pulse(dir: &Path, args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let cfg = ConfigState::load(dir);
    let state = match ledger::load_snapshot(dir) {
        Some(s) => s,
        None => {
            if as_json {
                println!("null");
            } else {
                println!("no heart state yet in {}", dir.display());
            }
            return Ok(());
        }
    };
    let pulse = build_pulse_snapshot(dir, &state, &cfg);
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&pulse).map_err(|e| e.to_string())?
        );
    } else {
        report_with(&state, &cfg.params, &cfg.profs, "pulse");
        println!(
            "    want:      imbalance {:.2} | racing {:.2} | {}",
            pulse.want.imbalance, pulse.want.anticipation.racing, pulse.want.summary
        );
        if !pulse.want.drawn_toward.is_empty() {
            let d: Vec<String> = pulse
                .want
                .drawn_toward
                .iter()
                .take(3)
                .map(|x| format!("[{}] {} ({:.2})", x.kind, x.name, x.alignment))
                .collect();
            println!("    drawn to:  {}", d.join(", "));
        }
        if pulse.recent_arc.window_events > 0 {
            println!("    arc:       {}", pulse.recent_arc.summary);
        }
        println!(
            "    memory:    {} bruises, {} affinities, {} expect events",
            pulse.bruise_count, pulse.affinity_count, pulse.expect_events
        );
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct HeartNarration {
    style: String,
    feeling: String,
    confidence: f64,
    resting: bool,
    flooded: bool,
    ist_time: String,
    ist_phase: String,
    dilation: f64,
    imbalance: f64,
    racing: f64,
    want_summary: String,
    recent_arc_summary: String,
    top_dials: Vec<(String, f64)>,
    bruise_count: usize,
    affinity_count: usize,
    expect_events: u64,
    active_chapter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delta_summary: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    delta_shifts: Vec<(String, f64)>,
    compact_line: String,
    subtext_line: String,
    prompt_block: String,
}

fn build_subtext_line(
    primary: &str,
    secondary_name: Option<&str>,
    pulse: &PulseSnapshot,
) -> String {
    let mut cues: Vec<&'static str> = Vec::new();
    if pulse.status.flooded {
        cues.push("pace way down and hold room to breathe before pushing forward");
    } else if pulse.want.anticipation.racing >= 0.48 {
        cues.push("lean forward gently — something feels poised to turn");
    } else if pulse.status.resting {
        cues.push("keep the voice unhurried, open, and grounded");
    } else {
        cues.push(
            "let the emotional texture shape rhythm and word choice instead of naming it outright",
        );
    }

    if !pulse.want.guarding_against.is_empty() {
        cues.push("tread softly near tender memory");
    }
    if pulse.status.dials.warmth >= 0.45 || pulse.status.dials.intimacy >= 0.35 {
        cues.push("favor closeness and quiet warmth");
    } else if pulse.status.dials.cold >= 0.35 || pulse.status.dials.disgust >= 0.30 {
        cues.push("keep clean boundaries without sharpening into cruelty");
    }
    if pulse.status.dials.ache >= 0.35 || pulse.status.dials.nostalgia >= 0.40 {
        cues.push("carry the memory lightly in cadence, not melodrama");
    }
    let blend = match secondary_name {
        Some(sec) => format!("{primary} under {sec}"),
        None => primary.to_string(),
    };
    format!(
        "[Subtext | {} IST | {blend} | imb={:.2}] {}",
        pulse.status.ist_time,
        pulse.want.imbalance,
        cues.join("; ")
    )
}

fn compute_last_delta(dir: &Path) -> (Option<String>, Vec<(String, f64)>) {
    let recs = match arc::read_recent_transitions(dir, 2) {
        Ok(r) if !r.is_empty() => r,
        _ => return (None, Vec::new()),
    };
    let last = &recs[recs.len() - 1];
    let pre = if recs.len() >= 2 {
        recs[recs.len() - 2].post_now.as_array()
    } else {
        last.pre_now.as_array()
    };
    let post = last.post_now.as_array();
    let mut shifts: Vec<(String, f64)> = NAMES
        .iter()
        .enumerate()
        .map(|(i, &n)| {
            (
                n.to_string(),
                ((post[i] - pre[i]) * 1000.0).round() / 1000.0,
            )
        })
        .filter(|(_, d)| d.abs() >= 0.02)
        .collect();
    shifts.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    shifts.truncate(4);
    let prev_feel = if recs.len() >= 2 {
        recs[recs.len() - 2]
            .top_feelings
            .first()
            .map(|r| r.name.as_str())
            .unwrap_or("unmapped")
    } else {
        "prior"
    };
    let cur_feel = last
        .top_feelings
        .first()
        .map(|r| r.name.as_str())
        .unwrap_or("unmapped");
    let shift_txt = shifts
        .iter()
        .take(3)
        .map(|(k, v)| format!("{k} {v:+.2}"))
        .collect::<Vec<_>>()
        .join(", ");
    let cause = last
        .stimulus
        .as_deref()
        .map(|s| format!(" via {s}"))
        .unwrap_or_default();
    let summary = if shift_txt.is_empty() {
        format!("{prev_feel} -> {cur_feel}{cause} (steady)")
    } else {
        format!("{prev_feel} -> {cur_feel}{cause} ({shift_txt})")
    };
    (Some(summary), shifts)
}

fn build_heart_narration_styled(
    dir: &Path,
    state: &HeartState,
    cfg: &ConfigState,
    style: &str,
    include_delta: bool,
) -> HeartNarration {
    let pulse = build_pulse_snapshot(dir, state, cfg);
    let primary = pulse
        .status
        .feelings
        .first()
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "unmapped".to_string());
    let secondary_name = pulse
        .status
        .feelings
        .get(1)
        .filter(|r| r.share >= 0.20)
        .map(|r| r.name.clone());
    let secondary = secondary_name
        .as_deref()
        .map(|s| format!(" with an undertow of {s}"))
        .unwrap_or_default();

    let state_phrase = if pulse.status.flooded {
        format!("flooded in {primary}{secondary}")
    } else if pulse.status.resting {
        format!("resting near baseline (closest: {primary})")
    } else {
        format!(
            "feeling {primary}{secondary} (confidence {:.2})",
            pulse.status.confidence
        )
    };

    let dials_brief: Vec<String> = pulse
        .status
        .top_dials
        .iter()
        .take(4)
        .map(|(k, v)| format!("{k}={v:.2}"))
        .collect();

    let mut lines = vec![
        format!(
            "[Erza's Heart | {} IST ({})] Currently {}; felt-time dilation {:.2}x (span {:.0} rings, felt age {:.0} rings).",
            pulse.status.ist_time,
            pulse.status.ist_phase,
            state_phrase,
            pulse.status.dilation,
            pulse.status.span_tau_rings,
            pulse.status.felt_age_rings,
        ),
        format!("Active dials: {}.", dials_brief.join(", ")),
        format!(
            "Pull & anticipation: {} (imbalance {:.2}, racing {:.2}).",
            pulse.want.summary, pulse.want.imbalance, pulse.want.anticipation.racing
        ),
    ];

    if !pulse.want.drawn_toward.is_empty() {
        let drawn: Vec<String> = pulse
            .want
            .drawn_toward
            .iter()
            .take(3)
            .map(|d| format!("{} ({})", d.name, d.kind))
            .collect();
        lines.push(format!("Drawn toward: {}.", drawn.join(", ")));
    }
    if !pulse.want.guarding_against.is_empty() {
        lines.push(format!(
            "Guarding against: {}.",
            pulse.want.guarding_against.join(", ")
        ));
    }
    if !pulse.top_affinities.is_empty() {
        let favs: Vec<String> = pulse
            .top_affinities
            .iter()
            .take(3)
            .map(|a| format!("{} ({:.2})", a.pattern, a.strength))
            .collect();
        lines.push(format!("Warm affinities: {}.", favs.join(", ")));
    }
    if pulse.recent_arc.window_events > 0 {
        lines.push(format!("Recent arc: {}.", pulse.recent_arc.summary));
    }
    let ch_store = ChapterStore::load(dir);
    let active_chapter = ch_store
        .current()
        .map(|c| format!("{} ({})", c.title, c.id));
    if let Some(ref ch_label) = active_chapter {
        lines.push(format!("Active chapter: {ch_label}."));
    }
    if pulse.bruise_count > 0 || pulse.affinity_count > 0 || pulse.expect_events > 0 {
        lines.push(format!(
            "Memory trace: {} bruise(s), {} affinity(s), {} learned transition event(s).",
            pulse.bruise_count, pulse.affinity_count, pulse.expect_events
        ));
    }

    let (delta_summary, delta_shifts) = if include_delta {
        compute_last_delta(dir)
    } else {
        (None, Vec::new())
    };
    if let Some(ref ds) = delta_summary {
        lines.push(format!("Delta: {ds}."));
    }

    let compact_dials: Vec<String> = pulse
        .status
        .top_dials
        .iter()
        .take(3)
        .map(|(k, v)| format!("{k}={v:.2}"))
        .collect();
    let compact_arc = if pulse.recent_arc.window_events > 0 {
        format!(" | arc={}", pulse.recent_arc.trend)
    } else {
        String::new()
    };
    let delta_tag = delta_summary
        .as_deref()
        .map(|ds| format!(" | d={ds}"))
        .unwrap_or_default();
    let compact_line = format!(
        "[Heart {} IST | {primary}{secondary} | {} | imb={:.2} race={:.2}{compact_arc}{delta_tag}]",
        pulse.status.ist_time,
        compact_dials.join(","),
        pulse.want.imbalance,
        pulse.want.anticipation.racing,
    );
    let mut subtext_line = build_subtext_line(&primary, secondary_name.as_deref(), &pulse);
    if let Some(ref ds) = delta_summary {
        subtext_line.push_str(&format!(" (shift: {ds})"));
    }

    let prompt_block = lines.join("\n");
    HeartNarration {
        style: style.to_string(),
        feeling: primary,
        confidence: pulse.status.confidence,
        resting: pulse.status.resting,
        flooded: pulse.status.flooded,
        ist_time: pulse.status.ist_time,
        ist_phase: pulse.status.ist_phase,
        dilation: pulse.status.dilation,
        imbalance: pulse.want.imbalance,
        racing: pulse.want.anticipation.racing,
        want_summary: pulse.want.summary,
        recent_arc_summary: pulse.recent_arc.summary,
        top_dials: pulse.status.top_dials,
        bruise_count: pulse.bruise_count,
        affinity_count: pulse.affinity_count,
        expect_events: pulse.expect_events,
        active_chapter,
        delta_summary,
        delta_shifts,
        compact_line,
        subtext_line,
        prompt_block,
    }
}

fn cmd_narrate(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut as_json = false;
    let mut style = "default".to_string();
    let mut include_delta = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--compact" => {
                style = "compact".to_string();
                i += 1;
            }
            "--delta" => {
                include_delta = true;
                i += 1;
            }
            "--style" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--style requires default|compact|subtext".to_string())?;
                match v.as_str() {
                    "default" | "plain" => style = "default".to_string(),
                    "compact" | "subtext" => style = v.clone(),
                    other => {
                        return Err(format!(
                            "unknown narrate --style '{other}' (use: default | compact | subtext)"
                        ));
                    }
                }
                i += 2;
            }
            other => {
                return Err(format!(
                    "unknown narrate flag '{other}' (use: --style default|compact|subtext | --compact | --delta | --json)"
                ));
            }
        }
    }
    let cfg = ConfigState::load(dir);
    let state = match ledger::load_snapshot(dir) {
        Some(s) => s,
        None => {
            if as_json {
                println!("null");
            } else {
                println!("no heart state yet in {}", dir.display());
            }
            return Ok(());
        }
    };
    let narration = build_heart_narration_styled(dir, &state, &cfg, &style, include_delta);
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&narration).map_err(|e| e.to_string())?
        );
    } else if style == "compact" {
        println!("{}", narration.compact_line);
    } else if style == "subtext" {
        println!("{}", narration.subtext_line);
    } else {
        println!("{}", narration.prompt_block);
    }
    Ok(())
}

fn cmd_arc(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut as_json = false;
    let mut limit: usize = 12;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--limit" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--limit requires a number".to_string())?;
                limit = v
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --limit '{v}'"))?;
                i += 2;
            }
            other => {
                return Err(format!(
                    "unknown arc flag '{other}' (use: --limit N | --json)"
                ));
            }
        }
    }

    let arc = arc::compute_arc(dir, limit).map_err(|e| e.to_string())?;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&arc).map_err(|e| e.to_string())?
        );
    } else if arc.window_events == 0 {
        println!("arc: no recorded transitions yet in {}", dir.display());
    } else {
        println!("arc: {}", arc.summary);
        println!(
            "  window: {} events | wall={:.1}s | tau={:.1} rings | floods={}",
            arc.window_events, arc.window_wall_s, arc.window_tau_rings, arc.flood_episodes
        );
        if !arc.net_dial_shifts.is_empty() {
            let shifts: Vec<String> = arc
                .net_dial_shifts
                .iter()
                .map(|s| format!("{} {:+.2} ({:.2}->{:.2})", s.dial, s.delta, s.from, s.to))
                .collect();
            println!("  shifts: {}", shifts.join(", "));
        }
        for t in arc.triggers.iter().rev().take(6).rev() {
            let stim = t.stimulus.as_deref().unwrap_or("-");
            let why = t.why.as_deref().unwrap_or("");
            println!(
                "  t={:<8.1} [{:<11}] {:<24} -> {} (conf={:.2}){}",
                t.ts,
                t.kind,
                stim,
                t.feeling,
                t.confidence,
                if why.is_empty() {
                    String::new()
                } else {
                    format!(" | {why}")
                }
            );
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct FileSizeInfo {
    name: String,
    exists: bool,
    bytes: u64,
}

#[derive(Debug, Serialize)]
struct DoctorReport {
    ok: bool,
    data_dir: String,
    config_dir: String,
    sqlite_feature_enabled: bool,
    mcp_feature_enabled: bool,
    profile_count: usize,
    compiled_profile_count: usize,
    signature_count: usize,
    coupling_edges: usize,
    expect_schema_version: u32,
    open_chapter: Option<String>,
    has_state_snapshot: bool,
    lock_file_present: bool,
    inbox_pending_files: usize,
    total_data_bytes: u64,
    files: Vec<FileSizeInfo>,
    warnings: Vec<String>,
}

fn build_doctor_report(dir: &Path) -> DoctorReport {
    let cfg = ConfigState::load(dir);
    let mut warnings = Vec::new();
    if cfg.profs.is_empty() {
        warnings.push("profiles.json not found or empty".into());
    }
    if cfg.sigs.is_empty() {
        warnings.push("signatures.json not found or empty".into());
    }
    if let Err(e) = cfg.params.validate() {
        warnings.push(format!("params.json validation issue: {e}"));
    }

    let tracked = [
        "state.json",
        "ledger.jsonl",
        "transitions.jsonl",
        "journal.md",
        "bruises.jsonl",
        "affinities.jsonl",
        "chapters.jsonl",
        "expect_model.json",
        "spans.jsonl",
        "unmapped_states.jsonl",
    ];
    let mut files = Vec::with_capacity(tracked.len());
    let mut total_data_bytes = 0u64;
    for name in tracked {
        let p = dir.join(name);
        match std::fs::metadata(&p) {
            Ok(m) => {
                total_data_bytes += m.len();
                files.push(FileSizeInfo {
                    name: name.into(),
                    exists: true,
                    bytes: m.len(),
                });
            }
            Err(_) => {
                files.push(FileSizeInfo {
                    name: name.into(),
                    exists: false,
                    bytes: 0,
                });
            }
        }
    }

    let inbox_pending_files = std::fs::read_dir(dir.join("inbox"))
        .ok()
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .count()
        })
        .unwrap_or(0);
    if inbox_pending_files > 50 {
        warnings.push(format!(
            "inbox backlog has {inbox_pending_files} pending files (is daemon running?)"
        ));
    }

    let has_state_snapshot = dir.join("state.json").exists();
    let lock_file_present = dir.join("heart.lock").exists();
    let expect_model = ExpectModel::load_or_default(dir);
    let chapter_store = ChapterStore::load(dir);

    DoctorReport {
        ok: warnings.is_empty(),
        data_dir: dir.display().to_string(),
        config_dir: cfg.config_dir.display().to_string(),
        sqlite_feature_enabled: cfg!(feature = "sqlite"),
        mcp_feature_enabled: cfg!(feature = "mcp"),
        profile_count: cfg.profs.len(),
        compiled_profile_count: cfg.compiled_profs.len(),
        signature_count: cfg.sigs.len(),
        coupling_edges: cfg.couplings.len(),
        expect_schema_version: expect_model.schema_version,
        open_chapter: chapter_store
            .current()
            .map(|c| format!("{} ({})", c.title, c.id)),
        has_state_snapshot,
        lock_file_present,
        inbox_pending_files,
        total_data_bytes,
        files,
        warnings,
    }
}

fn cmd_doctor(dir: &Path, args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let rep = build_doctor_report(dir);
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "[doctor] status={} | sqlite={} | mcp={} | profiles={} (compiled {}) | signatures={} | couplings={} | expect=v{}",
            if rep.ok { "OK" } else { "WARN" },
            if rep.sqlite_feature_enabled {
                "on"
            } else {
                "off (VM-slim)"
            },
            if rep.mcp_feature_enabled { "on" } else { "off" },
            rep.profile_count,
            rep.compiled_profile_count,
            rep.signature_count,
            rep.coupling_edges,
            rep.expect_schema_version
        );
        println!("    data_dir:   {}", rep.data_dir);
        println!("    config_dir: {}", rep.config_dir);
        println!(
            "    runtime:    state={} | lock={} | inbox_pending={} | disk={:.1} KiB",
            rep.has_state_snapshot,
            rep.lock_file_present,
            rep.inbox_pending_files,
            rep.total_data_bytes as f64 / 1024.0
        );
        for w in &rep.warnings {
            println!("    warning:    {w}");
        }
    }
    Ok(())
}

fn cmd_compact(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut as_json = false;
    let mut offline_only = false;
    let mut max_mb: f64 = 16.0;
    let mut keep_lines: usize = 2000;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--offline" => {
                offline_only = true;
                i += 1;
            }
            "--max-mb" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--max-mb requires a number".to_string())?;
                max_mb = v
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --max-mb '{v}'"))?;
                if !max_mb.is_finite() || max_mb <= 0.0 {
                    return Err("--max-mb must be > 0".to_string());
                }
                i += 2;
            }
            "--keep-lines" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--keep-lines requires a number".to_string())?;
                keep_lines = v
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --keep-lines '{v}'"))?;
                i += 2;
            }
            other => {
                return Err(format!(
                    "unknown compact flag '{other}' (use: --max-mb N | --keep-lines N | --offline | --json)"
                ));
            }
        }
    }

    let max_bytes = (max_mb * 1024.0 * 1024.0).round() as u64;
    let reports: Vec<ledger::RotateReport> = match ledger::DaemonLock::acquire(dir) {
        Ok(_lock) => {
            ledger::compact_data_dir(dir, max_bytes, keep_lines).map_err(|e| e.to_string())?
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if offline_only {
                return Err(format!(
                    "cannot run offline compact while live daemon holds {}/heart.lock",
                    dir.display()
                ));
            }
            let (req_id, req_path) = ledger::submit_maintenance_request(
                dir,
                ledger::MaintenanceAction::Compact {
                    max_bytes,
                    keep_lines,
                },
            )
            .map_err(|err| format!("enqueue compact failed: {err}"))?;
            let resp = ledger::wait_for_maintenance_response(
                dir,
                &req_id,
                &req_path,
                maintenance_ack_timeout(),
            )?;
            if !resp.ok {
                return Err(resp
                    .error
                    .unwrap_or_else(|| "daemon rejected compact request".into()));
            }
            resp.payload
                .and_then(|v| serde_json::from_value::<Vec<ledger::RotateReport>>(v).ok())
                .unwrap_or_default()
        }
        Err(e) => {
            return Err(format!(
                "cannot acquire {}/heart.lock for compact: {e}",
                dir.display()
            ));
        }
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&reports).map_err(|e| e.to_string())?
        );
    } else if reports.is_empty() {
        println!(
            "compact: all logs in {} are within {:.1} MiB — nothing rotated.",
            dir.display(),
            max_mb
        );
    } else {
        for r in &reports {
            println!(
                "compact: {} ({:.1} KiB -> {:.1} KiB, kept {} lines) archived -> {}",
                r.file,
                r.original_bytes as f64 / 1024.0,
                r.new_bytes as f64 / 1024.0,
                r.kept_lines,
                r.archived_path
            );
        }
    }
    Ok(())
}

/// AI-facing single-moment ingestion command:
/// `erza-heart feel <stimulus> [--why "..."] [--source self|zack|words|hand]
///   [--uncertainty 0.1] [--surprise 0.5] [--push dial=val ...] [--apply] [--json]`
///
/// - Default (safe for live daemon): writes an atomic `.json` moment file to `<dir>/inbox/`.
/// - With `--apply` (standalone/sandbox heart without a running daemon): commits directly
///   through `commit_moment_with_systems` (expect + bruises + affinities) and returns the
///   resulting `PulseSnapshot`.
fn cmd_feel(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut stimulus: Option<String> = None;
    let mut why = String::new();
    let mut source = "self".to_string();
    let mut uncertainty = 0.1_f64;
    let mut surprise: Option<f64> = None;
    let mut pushes: HashMap<String, f64> = HashMap::new();
    let mut apply_now = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--why" => {
                why = args
                    .get(i + 1)
                    .ok_or_else(|| "--why requires text".to_string())?
                    .clone();
                i += 2;
            }
            "--source" => {
                source = args
                    .get(i + 1)
                    .ok_or_else(|| "--source requires a value".to_string())?
                    .clone();
                i += 2;
            }
            "--uncertainty" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--uncertainty requires a number".to_string())?;
                uncertainty = v
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --uncertainty '{v}'"))?;
                i += 2;
            }
            "--surprise" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--surprise requires a number".to_string())?;
                surprise = Some(
                    v.parse::<f64>()
                        .map_err(|_| format!("invalid --surprise '{v}'"))?,
                );
                i += 2;
            }
            "--push" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--push requires dial=val".to_string())?;
                let (k, val_s) = v
                    .split_once('=')
                    .ok_or_else(|| format!("--push expects dial=val, got '{v}'"))?;
                let val = val_s
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --push value '{val_s}'"))?;
                pushes.insert(k.trim().to_string(), val);
                i += 2;
            }
            "--apply" => {
                apply_now = true;
                i += 1;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown feel flag '{other}'"));
            }
            other => {
                if stimulus.is_none() {
                    stimulus = Some(other.to_string());
                } else if why.is_empty() {
                    why = other.to_string();
                } else {
                    return Err(format!("unexpected argument '{other}'"));
                }
                i += 1;
            }
        }
    }

    let stim = stimulus.ok_or_else(|| {
        "usage: erza-heart feel <stimulus> [--why \"...\"] [--source self] [--push dial=val] [--apply] [--json]".to_string()
    })?;

    ensure_dir(dir).map_err(|e| format!("create data dir failed: {e}"))?;
    let cfg = ConfigState::load(dir);
    let ts = unix_now_s();
    let has_explicit_surprise = surprise.is_some();

    let raw_moment = Moment {
        ts,
        source,
        stimulus: stim,
        why,
        uncertainty,
        surprise: surprise.unwrap_or(0.0),
        pushes,
        colour: None,
        texture: None,
        novelty: None,
        lastness: None,
        imagined: None,
        surprise_source: None,
    };

    if apply_now {
        ensure_dir(dir).map_err(|e| format!("create data dir failed: {e}"))?;
        let _lock = ledger::DaemonLock::acquire(dir).map_err(|e| {
            format!(
                "cannot --apply directly while a live daemon holds {}/heart.lock (omit --apply to queue into inbox/): {e}",
                dir.display()
            )
        })?;
        let mut m = signatures::resolve(raw_moment, &cfg.sigs);
        let mut expect_model = ExpectModel::load_or_default(dir);
        if !has_explicit_surprise {
            m.surprise = expect_model.surprise_for_moment(&m.source, &m.stimulus, m.ts);
            m.surprise_source = Some("expect_v2".into());
        }
        m.validate()?;

        let mut state = ledger::load_snapshot(dir).unwrap_or_else(|| HeartState::new(&cfg.params));
        let offline_s = state.catch_up_offline(&cfg.params, ts);
        let _ = offline_s;
        let mut seen = ledger::load_seen_dedup_keys(dir);
        let mut b_store = BruiseStore::load(dir);
        let mut a_store = AffinityStore::load(dir);
        ledger::commit_moment_batch_full(
            dir,
            &mut state,
            &cfg.params,
            &cfg.profs,
            &mut seen,
            std::slice::from_ref(&m),
            Some(&mut expect_model),
            Some(&cfg.bruises_cfg),
            Some(&mut b_store),
            Some(&mut a_store),
            Some(&cfg.couplings),
        )
        .map_err(|e| e.to_string())?;
        state.last_tick_ts = Some(ts);
        ledger::save_snapshot(dir, &state).map_err(|e| e.to_string())?;

        let mut chapter_store = ChapterStore::load(dir);
        if chapter_store.current().is_some() {
            let (readings, _, _) = profiles::recognise_with_baseline(
                &cfg.profs,
                &state.now(),
                &cfg.params.baseline,
                state.last_source.as_deref(),
                Some(state.current_dilation()),
            );
            let cur_feel = readings
                .first()
                .map(|r| r.name.as_str())
                .unwrap_or("unmapped");
            let _ = chapter_store.record_moment(dir, &m, cur_feel, &state.now(), state.flooded);
        }

        let pulse = build_pulse_snapshot(dir, &state, &cfg);
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&pulse).map_err(|e| e.to_string())?
            );
        } else {
            println!("felt: {} (surprise {:.2})", m.stimulus, m.surprise);
            report_with(&state, &cfg.params, &cfg.profs, "pulse");
            println!(
                "    want:      imbalance {:.2} | racing {:.2} | {}",
                pulse.want.imbalance, pulse.want.anticipation.racing, pulse.want.summary
            );
        }
        Ok(())
    } else {
        // Queue atomically into `<dir>/inbox/` so a live daemon ingests it safely.
        let m = signatures::resolve(raw_moment, &cfg.sigs);
        m.validate()?;
        let inbox = dir.join("inbox");
        ensure_dir(&inbox).map_err(|e| format!("create inbox failed: {e}"))?;
        let mut val = serde_json::to_value(&m).map_err(|e| e.to_string())?;
        if !has_explicit_surprise {
            if let Some(obj) = val.as_object_mut() {
                obj.remove("surprise");
            }
        }
        let payload = serde_json::to_vec(&val).map_err(|e| e.to_string())?;
        let fname = outbox::unique_inbox_filename(ts, "feel", &m.stimulus);
        let dest = inbox.join(&fname);
        outbox::atomic_write_bytes(&dest, &payload)
            .map_err(|e| format!("write inbox moment failed: {e}"))?;
        if as_json {
            let out = serde_json::json!({
                "queued": true,
                "inbox_file": dest.display().to_string(),
                "stimulus": m.stimulus,
                "ts": m.ts,
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
            );
        } else {
            println!("queued moment '{}' -> {}", m.stimulus, dest.display());
        }
        Ok(())
    }
}

#[cfg(feature = "sqlite")]
fn cmd_query(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut db_override: Option<PathBuf> = None;
    let mut limit: usize = 20;
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--db" {
            let v = args
                .get(i + 1)
                .ok_or_else(|| "--db requires a path".to_string())?;
            db_override = Some(PathBuf::from(v));
            i += 2;
        } else if args[i] == "--limit" {
            let v = args
                .get(i + 1)
                .ok_or_else(|| "--limit requires a number".to_string())?;
            limit = v
                .parse::<usize>()
                .map_err(|_| format!("invalid --limit '{v}'"))?;
            i += 2;
        } else {
            pos.push(args[i].clone());
            i += 1;
        }
    }
    let sub = pos.first().map(|s| s.as_str()).unwrap_or("summary");
    let db_path = db_override.unwrap_or_else(|| dir.join("query-cache").join("heart.db"));

    let stats = query::build_query_db(dir, &db_path)?;

    match sub {
        "build" | "summary" => {
            println!(
                "query db ready: {} (moments={}, transitions={}, spans={}, unmapped={}, journal={}, skipped_malformed={})",
                db_path.display(),
                stats.moments,
                stats.transitions,
                stats.spans,
                stats.unmapped,
                stats.journal_entries,
                stats.skipped_malformed
            );
            Ok(())
        }
        "history" => {
            let rows = query::query_feeling_history(&db_path, limit)?;
            for r in rows {
                println!(
                    "t={:<12.1} {:<14} conf={:.2} flood={} stim={:<24} {}",
                    r.ts,
                    r.kind,
                    r.confidence,
                    r.flooded,
                    r.stimulus.unwrap_or_else(|| "-".into()),
                    r.top_feelings_json
                );
            }
            Ok(())
        }
        "why" => {
            let rows = query::query_why_chain(&db_path, limit)?;
            for r in rows {
                println!(
                    "#{} t={:.1} [{}] {} (str={:.2}) — {} | {}",
                    r.id, r.ts, r.source, r.stimulus, r.strength, r.why, r.pushes_json
                );
            }
            Ok(())
        }
        "spans" => {
            let rows = query::query_spans(&db_path)?;
            for sp in rows {
                println!(
                    "{:<24} wall={:.1}s  tau={:.1} rings  dilation={:.2}x",
                    sp.label, sp.wall_s, sp.tau_rings, sp.dilation
                );
            }
            Ok(())
        }
        "unmapped" => {
            let rows = query::query_unmapped(&db_path, limit)?;
            if rows.is_empty() {
                println!("no unmapped states recorded.");
            } else {
                for (ts, conf, cause, now_json) in rows {
                    println!(
                        "t={:.1} conf={:.2} cause={} now={}",
                        ts,
                        conf,
                        cause.unwrap_or_else(|| "-".into()),
                        now_json
                    );
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown query subcommand '{other}' (use: summary | build | history | why | spans | unmapped)"
        )),
    }
}

#[cfg(not(feature = "sqlite"))]
fn cmd_query(_dir: &Path, _args: &[String]) -> Result<(), String> {
    Err("this erza-heart binary was built with --no-default-features (sqlite disabled)".into())
}

fn cmd_dream(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut cfg = DreamConfig::default();
    let mut outbox_dir: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--count" {
            let v = args
                .get(i + 1)
                .ok_or_else(|| "--count requires a number".to_string())?;
            cfg.count = v
                .parse::<usize>()
                .map_err(|_| format!("invalid --count '{v}'"))?;
            i += 2;
        } else if args[i] == "--outbox" {
            let v = args
                .get(i + 1)
                .ok_or_else(|| "--outbox requires a path".to_string())?;
            outbox_dir = Some(PathBuf::from(v));
            i += 2;
        } else {
            i += 1;
        }
    }

    let cfg_state = ConfigState::load(dir);
    let state = ledger::load_snapshot(dir).unwrap_or_else(|| HeartState::new(&cfg_state.params));
    let dreams = dream::generate_dreams(dir, &state, &cfg);

    let mut jsonl = String::new();
    for d in &dreams {
        let line = serde_json::to_string(d).map_err(|e| e.to_string())?;
        jsonl.push_str(&line);
        jsonl.push('\n');
    }

    if let Some(ob) = outbox_dir {
        let (mpath, _) = outbox::write_batch(
            &ob,
            "erza-heart-dream",
            "idle-dream",
            vec![(
                "dreams.jsonl".into(),
                "dream_jsonl".into(),
                jsonl.into_bytes(),
                Some(dreams.len()),
                true,
            )],
            Some(
                "imagined offline recombinations (source=self, imagined=true, high uncertainty)"
                    .into(),
            ),
        )
        .map_err(|e| e.to_string())?;
        println!(
            "dream: wrote {} imagined moments -> {}",
            dreams.len(),
            mpath.display()
        );
    } else {
        print!("{jsonl}");
    }
    Ok(())
}

fn cmd_simulate(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut seq_spec: Option<String> = None;
    let mut file_path: Option<PathBuf> = None;
    let mut horizon_s = 0.0f64;
    let mut use_couplings = true;
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--seq" => {
                seq_spec = Some(
                    args.get(i + 1)
                        .ok_or_else(|| "--seq requires stim[:gap_s[:source]],...".to_string())?
                        .clone(),
                );
                i += 2;
            }
            "--file" => {
                let p = args
                    .get(i + 1)
                    .ok_or_else(|| "--file requires a JSONL path".to_string())?;
                file_path = Some(PathBuf::from(p));
                i += 2;
            }
            "--horizon" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--horizon requires seconds".to_string())?;
                horizon_s = v
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --horizon '{v}'"))?;
                horizon_s = simulate::validate_horizon_s(horizon_s)?;
                i += 2;
            }
            "--no-couplings" => {
                use_couplings = false;
                i += 1;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            other => {
                return Err(format!(
                    "unknown simulate flag '{other}' (use: --seq ... | --file ... | --horizon S | --no-couplings | --json)"
                ));
            }
        }
    }

    let mut steps = Vec::new();
    if let Some(ref spec) = seq_spec {
        steps.extend(simulate::parse_seq_spec(spec)?);
    }
    if let Some(ref fp) = file_path {
        let text = std::fs::read_to_string(fp)
            .map_err(|e| format!("failed reading simulate file '{}': {e}", fp.display()))?;
        steps.extend(simulate::steps_from_jsonl(&text)?);
    }
    simulate::validate_steps(&steps)?;
    if steps.is_empty() && horizon_s <= 0.0 {
        return Err(
            "usage: erza-heart simulate [--seq \"stim[:gap_s[:source]],...\"] [--file moments.jsonl] [--horizon S] [--no-couplings] [--json]".to_string(),
        );
    }

    let cfg = ConfigState::load(dir);
    let state = ledger::load_snapshot(dir).unwrap_or_else(|| HeartState::new(&cfg.params));
    let expect_model = ExpectModel::load_or_default(dir);
    let bruise_store = BruiseStore::load(dir);
    let affinity_store = AffinityStore::load(dir);

    let rep = simulate::run_simulation(
        &state,
        &cfg.params,
        &cfg.profs,
        &cfg.sigs,
        &expect_model,
        &cfg.bruises_cfg,
        &bruise_store,
        &affinity_store,
        if use_couplings {
            Some(&cfg.couplings)
        } else {
            None
        },
        &steps,
        horizon_s,
        unix_now_s(),
    );

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rep).map_err(|e| e.to_string())?
        );
    } else {
        println!("[simulate | dry-run] {}", rep.summary);
        println!(
            "  couplings={} | peak_imbalance={:.2} | peak_racing={:.2} | peak_dilation={:.2}x",
            rep.use_couplings, rep.peak_imbalance, rep.peak_racing, rep.peak_dilation
        );
        for st in &rep.steps {
            println!(
                "  #{:<2} t+{:<6.1}s {:<24} -> {:<18} (conf={:.2}, s={:.2} {}, race={:.2})",
                st.index,
                st.t_offset_s,
                st.stimulus,
                st.primary_feeling,
                st.confidence,
                st.surprise,
                st.surprise_source,
                st.racing
            );
        }
        if !rep.dial_deltas.is_empty() {
            let ds: Vec<String> = rep
                .dial_deltas
                .iter()
                .map(|d| format!("{} {:+.2} (peak {:.2})", d.dial, d.delta, d.peak))
                .collect();
            println!("  deltas: {}", ds.join(", "));
        }
    }
    Ok(())
}

fn cmd_chapters(dir: &Path, args: &[String]) -> Result<(), String> {
    let mut as_json = false;
    let mut limit: usize = 12;
    let mut gap_s: f64 = 1800.0;
    let mut note: Option<String> = None;
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                as_json = true;
                i += 1;
            }
            "--limit" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--limit requires N".to_string())?;
                limit = v
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --limit '{v}'"))?;
                i += 2;
            }
            "--gap" => {
                let v = args
                    .get(i + 1)
                    .ok_or_else(|| "--gap requires seconds".to_string())?;
                gap_s = v
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --gap '{v}'"))?;
                i += 2;
            }
            "--note" => {
                note = Some(
                    args.get(i + 1)
                        .ok_or_else(|| "--note requires text".to_string())?
                        .clone(),
                );
                i += 2;
            }
            other => {
                pos.push(other.to_string());
                i += 1;
            }
        }
    }

    let sub = pos.first().map(|s| s.as_str()).unwrap_or("list");
    let cfg = ConfigState::load(dir);
    let state = ledger::load_snapshot(dir).unwrap_or_else(|| HeartState::new(&cfg.params));
    let (feelings, _, _) = profiles::recognise_with_baseline(
        &cfg.profs,
        &state.now(),
        &cfg.params.baseline,
        state.last_source.as_deref(),
        Some(state.current_dilation()),
    );
    let cur_feel = feelings
        .first()
        .map(|r| r.name.as_str())
        .unwrap_or("unmapped");
    let mut store = ChapterStore::load(dir);

    match sub {
        "list" => {
            let list = store.list(limit);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?
                );
            } else if list.is_empty() {
                println!(
                    "chapters: none recorded in {}/chapters.jsonl",
                    dir.display()
                );
            } else {
                for ch in list {
                    println!("  {}", ch.summary);
                }
            }
            Ok(())
        }
        "current" => {
            let cur = store.current();
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&cur).map_err(|e| e.to_string())?
                );
            } else if let Some(ch) = cur {
                println!("current chapter: {}", ch.summary);
            } else {
                println!("chapters: no open chapter");
            }
            Ok(())
        }
        "open" => {
            let title = if pos.len() > 1 {
                pos[1..].join(" ")
            } else {
                return Err("usage: erza-heart chapters open <title> [--json]".to_string());
            };
            let ch = store
                .open_chapter(dir, &title, &state, cur_feel, unix_now_s())
                .map_err(|e| e.to_string())?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&ch).map_err(|e| e.to_string())?
                );
            } else {
                println!("opened: {}", ch.summary);
            }
            Ok(())
        }
        "close" => {
            let closed = store
                .close_chapter(dir, &state, cur_feel, unix_now_s(), note.as_deref())
                .map_err(|e| e.to_string())?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&closed).map_err(|e| e.to_string())?
                );
            } else if let Some(ch) = closed {
                println!("closed: {}", ch.summary);
            } else {
                println!("chapters: no open chapter to close");
            }
            Ok(())
        }
        "auto" => {
            let chs = ChapterStore::auto_segment_from_transitions(dir, gap_s, limit.max(20))
                .map_err(|e| e.to_string())?;
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&chs).map_err(|e| e.to_string())?
                );
            } else if chs.is_empty() {
                println!("chapters auto: no transitions in {}", dir.display());
            } else {
                for ch in chs {
                    println!("  {}", ch.summary);
                }
            }
            Ok(())
        }
        other => Err(format!(
            "unknown chapters subcommand '{other}' (use: list | current | open <title> | close | auto)"
        )),
    }
}

#[cfg(feature = "mcp")]
fn cmd_mcp(dir: &Path) -> Result<(), String> {
    let cfg_dir = resolve_config_dir(dir);
    mcp::serve_stdio(dir, &cfg_dir).map_err(|e| format!("mcp stdio error: {e}"))
}

#[cfg(not(feature = "mcp"))]
fn cmd_mcp(_dir: &Path) -> Result<(), String> {
    Err(
        "this erza-heart binary was built without MCP support (rebuild with `--features mcp`)"
            .into(),
    )
}

fn print_usage() {
    println!(
        "usage: erza-heart [--data-dir <dir>] <command>\n\
         commands:\n\
         \x20 daemon                                  Run 24x7 VM heart service (no SQLite, no ML)\n\
         \x20 status [--json]                         Inspect state.json with profiles, IST phase & aging\n\
         \x20 pulse [--json]                          Full AI-usable living-heart snapshot (feeling + want + memory)\n\
         \x20 narrate [--style default|compact|subtext] [--delta] [--json]  Prompt-ready narration (zero-SQLite)\n\
         \x20 arc [--limit N] [--json]                Bounded-tail emotional trajectory & causal arc (zero-SQLite)\n\
         \x20 simulate [--seq s[:dt]] [--file f] [--horizon S] [--no-couplings] [--json]  Counterfactual dry-run\n\
         \x20 chapters [list|current|open|close|auto] [--json]  Zero-SQLite autobiographical chapters\n\
         \x20 doctor [--json]                         Check VM config, files, couplings & binary footprint mode\n\
         \x20 compact [--max-mb N] [--keep-lines N]   Archive & trim oversized 24x7 VM logs safely into archive/\n\
         \x20 want [--json]                           Inspect current imbalance, racing anticipation & restorative pull\n\
         \x20 feel <stimulus> [--why ...] [--apply]   Speak a single moment to the heart (inbox or --apply + pulse)\n\
         \x20 feed [--living] <moments.jsonl> [label] Walk a sandbox heart through a moments file\n\
         \x20 expect [show|rebuild|predict ...] [--source s] [--json]  ExpectModel v2 telemetry & prediction\n\
         \x20 bruises [list|revisit <pattern>] [--json]  Inspect or gently fade recorded bruises\n\
         \x20 affinities [list] [--json]              Inspect emergent favourites (positive resonance memory)\n\
         \x20 query [summary|history|why|spans|unmapped] [--db <p>] [--limit N]\n\
         \x20 mcp                                     Run stdio JSON-RPC 2.0 MCP server (requires --features mcp)\n\
         \x20 dream [--count N] [--outbox <dir>]      Generate imagined dream moments from ledger\n\
         \x20 demo                                    Run 3-moment demo inside isolated demo-run/\n\
         \x20 version | --version | -V                Print crate version and build footprint mode\n\
         \x20 help                                    Print this usage message"
    );
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let mut explicit_dir: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--data-dir" {
            let val = args
                .get(i + 1)
                .ok_or_else(|| "--data-dir requires a path".to_string())?;
            explicit_dir = Some(val.clone());
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }

    let Some(cmd) = rest.first().map(|s| s.as_str()) else {
        print_usage();
        return Ok(());
    };

    let dir = resolve_data_dir(explicit_dir.as_deref());
    match cmd {
        "help" | "-h" | "--help" => {
            print_usage();
            Ok(())
        }
        "version" | "-V" | "--version" => {
            let mode = match (cfg!(feature = "sqlite"), cfg!(feature = "mcp")) {
                (true, true) => "full+sqlite+mcp",
                (true, false) => "full+sqlite",
                (false, true) => "vm-slim+mcp (no-sqlite)",
                (false, false) => "vm-slim (no-sqlite)",
            };
            println!("erza-heart v{} ({mode})", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "demo" => demo(&PathBuf::from("demo-run")),
        "daemon" => daemon(&dir),
        "feed" => {
            let mut living = false;
            let mut pos: Vec<&str> = Vec::new();
            for a in &rest[1..] {
                if a == "--living" {
                    living = true;
                } else {
                    pos.push(a.as_str());
                }
            }
            let path = pos.first().copied().ok_or_else(|| {
                "usage: erza-heart feed [--living] <moments.jsonl> [label]".to_string()
            })?;
            let label = pos.get(1).copied().unwrap_or("feed");
            run_feed_sandbox(&dir, Path::new(path), Path::new("feed-runs"), label, living)
                .map(|_| ())
        }
        "expect" => cmd_expect(&dir, &rest[1..]),
        "rebuild-from-ledger" => cmd_expect(&dir, &["rebuild".to_string()]),
        "bruises" => cmd_bruises(&dir, &rest[1..]),
        "affinities" => cmd_affinities(&dir, &rest[1..]),
        "want" => cmd_want(&dir, &rest[1..]),
        "pulse" => cmd_pulse(&dir, &rest[1..]),
        "narrate" => cmd_narrate(&dir, &rest[1..]),
        "arc" => cmd_arc(&dir, &rest[1..]),
        "simulate" => cmd_simulate(&dir, &rest[1..]),
        "chapters" => cmd_chapters(&dir, &rest[1..]),
        "mcp" => cmd_mcp(&dir),
        "doctor" => cmd_doctor(&dir, &rest[1..]),
        "compact" => cmd_compact(&dir, &rest[1..]),
        "feel" => cmd_feel(&dir, &rest[1..]),
        "query" => cmd_query(&dir, &rest[1..]),
        "dream" => cmd_dream(&dir, &rest[1..]),
        "status" => {
            let as_json = rest[1..].iter().any(|a| a == "--json");
            let cfg = ConfigState::load(&dir);
            match ledger::load_snapshot(&dir) {
                Some(s) => {
                    if as_json {
                        let snap = build_status_snapshot(&s, &cfg.params, &cfg.profs);
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
                        );
                    } else {
                        report_with(&s, &cfg.params, &cfg.profs, "status");
                    }
                    Ok(())
                }
                None => {
                    if as_json {
                        println!("null");
                    } else {
                        println!("no heart state yet in {}", dir.display());
                    }
                    Ok(())
                }
            }
        }
        other => Err(format!(
            "unknown command: {other} (use: daemon | status | pulse | narrate | arc | simulate | chapters | mcp | doctor | compact | want | feel | feed | expect | bruises | affinities | query | dream | demo | help)"
        )),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Err(e) = run_cli(&args) {
        eprintln!("error: {e}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression test for Bug #1 (inbox-triggered floods must journal [FLOOD ENTER])
    /// and Bug #4 (idle daemon ticks must throttle redundant state.json snapshots).
    #[test]
    fn regression_inbox_triggered_flood_is_journaled_and_idle_snapshots_throttled() {
        let dir = std::env::temp_dir().join(format!("erza_v2_daemon_flood_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inbox = dir.join("inbox");
        std::fs::create_dir_all(&inbox).unwrap();

        let mut cfg = ConfigState::load(Path::new(env!("CARGO_MANIFEST_DIR")));
        let mut s = HeartState::new(&cfg.params);
        let mut seen = HashSet::new();
        let mut expect = ExpectModel::default();
        let mut bruises = BruiseStore::default();
        let mut affinities = AffinityStore::default();
        let mut chapters = ChapterStore::default();
        let mut last_snap = Instant::now();

        // First quiet step initializes baseline feeling & journals once.
        let saved0 = daemon_step(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect,
            &mut bruises,
            &mut affinities,
            &mut chapters,
            5.0,
            &mut last_snap,
            false,
        );
        assert!(saved0, "initial feeling shift must save snapshot");

        // Second immediate idle step with no changes must throttle snapshot write.
        let saved_idle = daemon_step(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect,
            &mut bruises,
            &mut affinities,
            &mut chapters,
            5.0,
            &mut last_snap,
            false,
        );
        assert!(
            !saved_idle,
            "idle tick within 60s must not hammer state.json"
        );

        // Drop a high-push moment into inbox that triggers a phasic flood (> 0.92).
        std::fs::write(
            inbox.join("01_flood.json"),
            r#"{"ts":1796839000.0,"source":"hand","stimulus":"peak_burst","why":"everything peaked at once","uncertainty":0.0,"surprise":1.0,"pushes":{"euphoria":0.98}}"#,
        )
        .unwrap();

        let saved_flood = daemon_step(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect,
            &mut bruises,
            &mut affinities,
            &mut chapters,
            1.0,
            &mut last_snap,
            false,
        );
        assert!(saved_flood, "inbox flood step must save snapshot");
        assert!(s.flooded, "heart must be flooded");

        let journal = std::fs::read_to_string(dir.join("journal.md")).unwrap();
        assert!(
            journal.contains("[FLOOD ENTER]"),
            "inbox-triggered flood must be tagged [FLOOD ENTER] in journal.md; got:\n{journal}"
        );
        let transitions = std::fs::read_to_string(dir.join("transitions.jsonl")).unwrap();
        assert!(
            transitions.contains("\"kind\":\"flood_enter\""),
            "inbox-triggered flood must log flood_enter transition"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn living_feed_populates_affinities_expect_and_pulse_json() {
        let dir = std::env::temp_dir().join(format!("erza_v2_living_feed_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let feed_file = dir.join("song.jsonl");
        let lines = [
            r#"{"ts":0.0,"source":"ears","stimulus":"buildup_tension","why":"rising snare","uncertainty":0.15,"pushes":{"tension":0.6,"arousal":0.5,"pull":0.4}}"#,
            r#"{"ts":4.0,"source":"ears","stimulus":"resolution_home","why":"warm tonic return","uncertainty":0.10,"pushes":{"release":0.7,"warmth":0.6,"valence":0.55}}"#,
            r#"{"ts":8.0,"source":"ears","stimulus":"buildup_tension","why":"second rise","uncertainty":0.15,"pushes":{"tension":0.65,"arousal":0.55,"pull":0.45}}"#,
            r#"{"ts":12.0,"source":"ears","stimulus":"resolution_home","why":"second warm return","uncertainty":0.10,"pushes":{"release":0.7,"warmth":0.6,"valence":0.55}}"#,
            r#"{"ts":16.0,"source":"ears","stimulus":"buildup_tension","why":"final cliff","uncertainty":0.15,"pushes":{"tension":0.8,"ache":0.45,"pull":0.6}}"#,
        ];
        std::fs::write(&feed_file, lines.join("\n")).unwrap();

        let cfg_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let sandbox_root = dir.join("runs");
        let rec =
            run_feed_sandbox(cfg_dir, &feed_file, &sandbox_root, "living-test", true).unwrap();
        assert!(rec.wall_s >= 15.0);

        let run_dir = sandbox_root.join("living-test");
        let cfg = ConfigState::load(cfg_dir);
        let state = ledger::load_snapshot(&run_dir).expect("snapshot must exist");
        let pulse = build_pulse_snapshot(&run_dir, &state, &cfg);

        assert!(
            pulse.expect_events >= 5,
            "expect model must record real events"
        );
        assert!(
            pulse.affinity_count >= 1,
            "repeated warm resolution must form an affinity"
        );
        assert!(
            pulse
                .top_affinities
                .iter()
                .any(|a| a.pattern == "resolution_home" && a.hits >= 2),
            "resolution_home must be deepened as an emergent favourite: {:?}",
            pulse.top_affinities
        );
        assert!(
            pulse.want.anticipation.racing > 0.25,
            "ending on buildup_tension must race: {}",
            pulse.want.anticipation.racing
        );
        assert_eq!(
            pulse
                .want
                .anticipation
                .expected_next
                .first()
                .map(|e| e.stimulus.as_str()),
            Some("resolution_home")
        );

        let json = serde_json::to_string_pretty(&pulse).expect("pulse must serialize to JSON");
        assert!(json.contains("\"racing\""));
        assert!(json.contains("\"drawn_toward\""));
        assert!(json.contains("\"recent_arc\""));
        assert!(pulse.recent_arc.window_events >= 5);
        assert!(!pulse.recent_arc.feeling_path.is_empty());

        let narration = build_heart_narration_styled(&run_dir, &state, &cfg, "default", false);
        assert!(narration.prompt_block.contains("[Erza's Heart |"));
        assert!(narration.prompt_block.contains("Active dials:"));
        assert!(narration.prompt_block.contains("Recent arc:"));
        assert!(narration.compact_line.starts_with("[Heart "));
        assert!(narration.compact_line.contains("arc="));
        assert!(!narration.compact_line.contains('\n'));
        assert!(narration.affinity_count >= 1);
        assert!(!narration.recent_arc_summary.is_empty());
        let narr_json = serde_json::to_string_pretty(&narration).expect("narration JSON");
        assert!(narr_json.contains("\"prompt_block\""));
        assert!(narr_json.contains("\"compact_line\""));
        assert!(narr_json.contains("\"recent_arc_summary\""));
        assert!(narr_json.contains("\"subtext_line\""));

        let narr_sub = build_heart_narration_styled(&run_dir, &state, &cfg, "subtext", true);
        assert_eq!(narr_sub.style, "subtext");
        assert!(narr_sub.subtext_line.starts_with("[Subtext | "));
        assert!(narr_sub.delta_summary.is_some());

        // Verify --version / -V succeeds cleanly in CLI dispatch.
        assert!(run_cli(&["erza-heart".into(), "--version".into()]).is_ok());
        assert!(run_cli(&["erza-heart".into(), "-V".into()]).is_ok());

        let doc = build_doctor_report(&run_dir);
        assert!(doc.has_state_snapshot);
        assert!(doc.total_data_bytes > 0);
        assert!(doc.compiled_profile_count > 0);
        assert_eq!(doc.expect_schema_version, 2);

        let doc_cfg = build_doctor_report(cfg_dir);
        assert!(
            doc_cfg.coupling_edges >= 10,
            "expected shipped couplings.json edges, got {}",
            doc_cfg.coupling_edges
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_daemon_step_reloads_external_chapter_open_and_close_and_feel_apply_respects_lock()
    {
        let dir =
            std::env::temp_dir().join(format!("erza_v2_daemon_ch_lock_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inbox = dir.join("inbox");
        std::fs::create_dir_all(&inbox).unwrap();

        let cfg_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut cfg = ConfigState::load(cfg_dir);
        let mut s = HeartState::new(&cfg.params);
        let mut seen = HashSet::new();
        let mut expect_model = ExpectModel::default();
        let mut bruise_store = BruiseStore::default();
        let mut affinity_store = AffinityStore::default();
        let mut chapter_store = ChapterStore::load(&dir);
        let mut last_snap = Instant::now();

        // 1. Live daemon holds heart.lock; CLI `feel --apply` must fail fast and leave state.json untouched.
        let lock = ledger::DaemonLock::acquire(&dir).unwrap();
        let apply_err = cmd_feel(
            &dir,
            &[
                "warm_recognition".into(),
                "--why".into(),
                "should be blocked".into(),
                "--apply".into(),
            ],
        )
        .unwrap_err();
        assert!(apply_err.contains("heart.lock"));
        assert!(!dir.join("state.json").exists());

        // 2. External CLI opens ch_0001 while daemon is running.
        let mut cli_ch = ChapterStore::load(&dir);
        cli_ch
            .open_chapter(&dir, "live-chapter", &s, "steady", unix_now_s())
            .unwrap();

        // Queue a moment into inbox and run one daemon_step.
        cmd_feel(
            &dir,
            &[
                "warm_recognition".into(),
                "--why".into(),
                "arrived during live chapter".into(),
            ],
        )
        .unwrap();
        daemon_step(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect_model,
            &mut bruise_store,
            &mut affinity_store,
            &mut chapter_store,
            1.0,
            &mut last_snap,
            false,
        );
        let after_open = ChapterStore::load(&dir);
        assert_eq!(after_open.current().map(|c| c.moment_count), Some(1));

        // 3. External CLI closes ch_0001 while daemon is running.
        cli_ch
            .close_chapter(&dir, &s, "content", unix_now_s(), Some("finished"))
            .unwrap();

        // Queue another moment and run daemon_step: closed chapter must NOT be resurrected.
        cmd_feel(
            &dir,
            &[
                "buildup_tension".into(),
                "--why".into(),
                "after chapter close".into(),
            ],
        )
        .unwrap();
        daemon_step(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect_model,
            &mut bruise_store,
            &mut affinity_store,
            &mut chapter_store,
            1.0,
            &mut last_snap,
            false,
        );
        let after_close = ChapterStore::load(&dir);
        assert!(
            after_close.current().is_none(),
            "closed chapter must never be resurrected"
        );
        assert_eq!(after_close.list(5)[0].status, "closed");
        assert_eq!(after_close.list(5)[0].moment_count, 1);

        drop(lock);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn regression_cli_maintenance_respects_daemon_lock_routes_safely_and_persists_through_commits()
    {
        let dir = std::env::temp_dir().join(format!("erza_v2_maint_lock_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inbox = dir.join("inbox");
        std::fs::create_dir_all(&inbox).unwrap();

        let cfg_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut cfg = ConfigState::load(cfg_dir);
        let mut s = HeartState::new(&cfg.params);
        let mut seen = HashSet::new();
        let mut expect_model = ExpectModel::default();
        let mut bruise_store = BruiseStore::default();
        let mut affinity_store = AffinityStore::default();
        let mut chapter_store = ChapterStore::load(&dir);

        // Seed a bruise and ledger moments offline first.
        let wound = Moment {
            ts: 100.0,
            source: "words".into(),
            stimulus: "cold_dismissal".into(),
            why: "felt unheard".into(),
            uncertainty: 0.1,
            surprise: 0.9,
            pushes: [("cold".into(), 0.7), ("valence".into(), -0.6)]
                .into_iter()
                .collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        ledger::commit_moment_batch_full(
            &dir,
            &mut s,
            &cfg.params,
            &cfg.profs,
            &mut seen,
            std::slice::from_ref(&wound),
            Some(&mut expect_model),
            Some(&cfg.bruises_cfg),
            Some(&mut bruise_store),
            Some(&mut affinity_store),
            Some(&cfg.couplings),
        )
        .unwrap();

        // 1. Offline maintenance acquires & releases heart.lock cleanly when no daemon runs.
        assert!(!dir.join("heart.lock").exists());
        cmd_expect(&dir, &["rebuild".into()]).unwrap();
        assert!(!dir.join("heart.lock").exists());
        cmd_compact(&dir, &["--max-mb".into(), "16".into()]).unwrap();
        assert!(!dir.join("heart.lock").exists());

        let initial_tenderness = bruises::load_bruises(&dir)[0].tenderness;

        // 2. While live daemon holds heart.lock, --offline maintenance must fail and never mutate.
        let lock = ledger::DaemonLock::acquire(&dir).unwrap();
        let err_compact = cmd_compact(&dir, &["--offline".into()]).unwrap_err();
        assert!(err_compact.contains("heart.lock"));
        let err_expect = cmd_expect(&dir, &["rebuild".into(), "--offline".into()]).unwrap_err();
        assert!(err_expect.contains("heart.lock"));
        let err_bruise = cmd_bruises(
            &dir,
            &[
                "revisit".into(),
                "cold_dismissal".into(),
                "--offline".into(),
            ],
        )
        .unwrap_err();
        assert!(err_bruise.contains("heart.lock"));
        assert!((bruises::load_bruises(&dir)[0].tenderness - initial_tenderness).abs() < 1e-12);

        // 3. Live daemon control routing for bruises revisit + expect rebuild + compact.
        let mut sync = DaemonSyncState::load(&dir);
        let mut last_snap = Instant::now();

        let (req_id, req_path) = ledger::submit_maintenance_request(
            &dir,
            ledger::MaintenanceAction::BruiseRevisit {
                pattern: "cold_dismissal".into(),
                ts: 200.0,
            },
        )
        .unwrap();
        daemon_step_with_sync(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect_model,
            &mut bruise_store,
            &mut affinity_store,
            &mut chapter_store,
            &mut sync,
            1.0,
            &mut last_snap,
            false,
        );
        let resp =
            ledger::wait_for_maintenance_response(&dir, &req_id, &req_path, Duration::from_secs(1))
                .unwrap();
        assert!(resp.ok);
        let faded_tenderness = bruises::load_bruises(&dir)[0].tenderness;
        assert!(
            faded_tenderness < initial_tenderness,
            "faded tenderness {faded_tenderness} must be < {initial_tenderness}"
        );
        assert_eq!(bruises::load_bruises(&dir)[0].gentle_revisits, 1);

        // 4. Subsequent moment commit in the live daemon must NOT clobber the faded bruise!
        let follow_up = Moment {
            ts: 210.0,
            source: "words".into(),
            stimulus: "warm_recognition".into(),
            why: "gentle check-in".into(),
            uncertainty: 0.1,
            surprise: 0.3,
            pushes: [("warmth".into(), 0.5), ("valence".into(), 0.4)]
                .into_iter()
                .collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        ledger::commit_moment_batch_full(
            &dir,
            &mut s,
            &cfg.params,
            &cfg.profs,
            &mut seen,
            std::slice::from_ref(&follow_up),
            Some(&mut expect_model),
            Some(&cfg.bruises_cfg),
            Some(&mut bruise_store),
            Some(&mut affinity_store),
            Some(&cfg.couplings),
        )
        .unwrap();
        assert_eq!(bruises::load_bruises(&dir)[0].gentle_revisits, 1);
        assert!((bruises::load_bruises(&dir)[0].tenderness - faded_tenderness).abs() < 1e-12);

        // 5. FileStamp hot-reload picks up external expect_model.json changes cleanly.
        let mut rebuilt = ExpectModel::default();
        rebuilt.observe_moment("zack", "external_signal", 500.0);
        rebuilt.save(&dir).unwrap();
        daemon_step_with_sync(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect_model,
            &mut bruise_store,
            &mut affinity_store,
            &mut chapter_store,
            &mut sync,
            1.0,
            &mut last_snap,
            false,
        );
        assert!(expect_model.unigrams.contains_key("external_signal"));

        // 6. Periodic daemon compaction rotates/compacts oversized logs including bruises.jsonl.
        sync.compact_interval = Duration::from_secs(0);
        sync.compact_max_bytes = 50;
        sync.compact_keep_lines = 5;
        daemon_step_with_sync(
            &dir,
            &mut cfg,
            &mut s,
            &mut seen,
            &mut expect_model,
            &mut bruise_store,
            &mut affinity_store,
            &mut chapter_store,
            &mut sync,
            1.0,
            &mut last_snap,
            false,
        );
        assert!(dir.join("archive").exists());
        assert_eq!(bruises::load_bruises(&dir).len(), 1);
        assert_eq!(bruises::load_bruises(&dir)[0].gentle_revisits, 1);

        drop(lock);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
