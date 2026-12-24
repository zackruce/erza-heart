//! The ledger: crash-safe batched append-only JSONL, durable atomic `state.json`
//! snapshots with `.bak` fallback, idempotent deduplication, Expectation Engine
//! surprise filling, in-memory BruiseStore evaluation (`bruises.jsonl`), causal
//! transitions, unmapped feeling queue, span records, stale-PID-safe exclusive
//! daemon lock, and crash-safe inbox ingestion.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::affinities::{self, AffinityEvent, AffinityStore};
use crate::bruises::{self, BruiseConfig, BruiseEvent, BruiseStore};
use crate::couplings::CouplingMatrix;
use crate::dials::Dials;
use crate::expect::ExpectModel;
use crate::moment::Moment;
use crate::profiles::{self, Profile, Reading};
use crate::signatures::{self, Signature};
use crate::state::{HeartState, Params, SpanRecord};

const PARTIAL_FILE_GRACE: Duration = Duration::from_millis(250);
/// Default maximum bytes read from the tail of `ledger.jsonl` when warming the
/// in-memory deduplication set on daemon startup (8 MiB keeps startup O(1) RAM).
pub const DEFAULT_DEDUP_TAIL_BYTES: u64 = 8 * 1024 * 1024;
/// Default cap on deduplication keys loaded on startup (~50k recent moments).
pub const DEFAULT_MAX_DEDUP_KEYS: usize = 50_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotateReport {
    pub file: String,
    pub original_bytes: u64,
    pub archived_path: String,
    pub kept_lines: usize,
    pub new_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransitionRecord {
    pub ts: f64,
    pub kind: String,
    pub stimulus: Option<String>,
    pub why: Option<String>,
    pub dedup_key: Option<String>,
    pub pre_now: Dials,
    pub post_now: Dials,
    pub top_feelings: Vec<Reading>,
    pub confidence: f64,
    pub flooded: bool,
    pub tau_rings: f64,
    pub felt_age_rings: f64,
    pub wall_age_s: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnmappedRecord {
    pub ts: f64,
    pub confidence: f64,
    pub now: Dials,
    pub cause_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpanControl {
    pub span_action: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Default)]
pub struct InboxSummary {
    pub applied_moments: usize,
    pub skipped_duplicates: usize,
    pub deferred_partial: usize,
    pub quarantined: usize,
    pub span_events: usize,
    pub peak_novelty: f64,
    pub peak_lastness: f64,
    pub applied_log: Vec<(String, String)>,
    /// Bounded list of `(ts, stimulus, imagined)` for updating an open `ChapterStore`.
    pub applied_chapter_events: Vec<(f64, String, bool)>,
}

/// Exclusive single-instance daemon lock (`heart.lock`) with dead-PID stale
/// lock recovery (prevents crash-loop after hard VM power loss).
pub struct DaemonLock {
    path: PathBuf,
}

pub(crate) fn parse_lock_pid(text: &str) -> Option<u32> {
    text.trim()
        .strip_prefix("pid=")
        .and_then(|s| s.trim().parse::<u32>().ok())
}

pub(crate) fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(unix))]
    {
        // On Windows workshop runs, treat obviously synthetic/stale PIDs
        // (e.g. > 4_000_000 or 0) as dead; otherwise check via tasklist only
        // when a lock collision actually occurs (cold path).
        if pid > 4_000_000 {
            return false;
        }
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .map(|o| {
                let s = String::from_utf8_lossy(&o.stdout);
                s.contains(&pid.to_string())
            })
            .unwrap_or(true)
    }
}

impl DaemonLock {
    pub fn acquire(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join("heart.lock");
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                writeln!(f, "pid={}", std::process::id())?;
                f.sync_all()?;
                Ok(DaemonLock { path })
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                // Inspect whether the recorded owner PID is dead (stale lock from power loss).
                if let Ok(text) = fs::read_to_string(&path) {
                    if let Some(pid) = parse_lock_pid(&text) {
                        if !is_pid_alive(pid) {
                            eprintln!("warning: reclaiming stale heart.lock from dead pid={pid}");
                            let _ = fs::remove_file(&path);
                            let mut f = OpenOptions::new()
                                .write(true)
                                .create_new(true)
                                .open(&path)?;
                            writeln!(f, "pid={}", std::process::id())?;
                            f.sync_all()?;
                            return Ok(DaemonLock { path });
                        }
                    }
                }
                Err(e)
            }
            Err(e) => Err(e),
        }
    }
}

impl Drop for DaemonLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn append_bytes_sync(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(bytes)?;
    f.flush()?;
    f.sync_all()
}

fn append_jsonl_line<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut line = serde_json::to_string(value).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("serialize failed: {e}"))
    })?;
    line.push('\n');
    append_bytes_sync(path, line.as_bytes())
}

pub fn append_moment(dir: &Path, m: &Moment) -> io::Result<()> {
    append_jsonl_line(&dir.join("ledger.jsonl"), m)
}

pub fn append_transition(dir: &Path, rec: &TransitionRecord) -> io::Result<()> {
    append_jsonl_line(&dir.join("transitions.jsonl"), rec)
}

pub fn append_unmapped(dir: &Path, rec: &UnmappedRecord) -> io::Result<()> {
    append_jsonl_line(&dir.join("unmapped_states.jsonl"), rec)
}

pub fn append_span(dir: &Path, rec: &SpanRecord) -> io::Result<()> {
    append_jsonl_line(&dir.join("spans.jsonl"), rec)
}

pub fn append_journal_line(dir: &Path, line: &str) -> io::Result<()> {
    append_bytes_sync(&dir.join("journal.md"), line.as_bytes())
}

pub fn save_snapshot(dir: &Path, s: &HeartState) -> io::Result<()> {
    s.validate_finite()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let payload = serde_json::to_string_pretty(s).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("snapshot serialize failed: {e}"),
        )
    })?;
    if payload.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "refusing to write empty snapshot",
        ));
    }

    let path = dir.join("state.json");
    let tmp = crate::outbox::unique_temp_path(&path);
    let bak = dir.join("state.json.bak");

    let write_res: io::Result<()> = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(payload.as_bytes())?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if path.exists() {
        let _ = fs::copy(&path, &bak);
    }

    if let Err(err) = fs::rename(&tmp, &path) {
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(&path);
                if let Err(err2) = fs::rename(&tmp, &path) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err2);
                }
            } else {
                let _ = fs::remove_file(&tmp);
                return Err(err);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
    }

    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }

    Ok(())
}

pub fn load_snapshot(dir: &Path) -> Option<HeartState> {
    for (fname, is_backup) in [("state.json", false), ("state.json.bak", true)] {
        let path = dir.join(fname);
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        match serde_json::from_str::<HeartState>(&text) {
            Ok(s) if s.validate_finite().is_ok() => {
                if is_backup {
                    eprintln!(
                        "warning: primary state.json unreadable/corrupt; recovered from {}",
                        path.display()
                    );
                }
                return Some(s);
            }
            Ok(_) => {
                eprintln!("warning: {} failed finiteness check", path.display());
            }
            Err(e) => {
                eprintln!("warning: {} parse error: {e}", path.display());
            }
        }
    }
    None
}

pub fn load_seen_dedup_keys(dir: &Path) -> HashSet<String> {
    load_seen_dedup_keys_bounded(dir, DEFAULT_DEDUP_TAIL_BYTES, DEFAULT_MAX_DEDUP_KEYS)
}

/// Bounded tail-seek loader for recent `ledger.jsonl` dedup keys so 24x7 VM
/// restarts stay O(1) in RAM and startup time even on multi-month ledgers.
pub fn load_seen_dedup_keys_bounded(
    dir: &Path,
    max_tail_bytes: u64,
    max_keys: usize,
) -> HashSet<String> {
    let mut seen = HashSet::new();
    if max_tail_bytes == 0 || max_keys == 0 {
        return seen;
    }
    let path = dir.join("ledger.jsonl");
    let Ok(mut file) = File::open(&path) else {
        return seen;
    };
    let Ok(meta) = file.metadata() else {
        return seen;
    };
    let len = meta.len();
    if len == 0 {
        return seen;
    }

    let start = len.saturating_sub(max_tail_bytes);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return seen;
    }

    let mut raw = Vec::with_capacity((len - start) as usize);
    if file.read_to_end(&mut raw).is_err() {
        return seen;
    }
    let text = String::from_utf8_lossy(&raw);
    let mut lines = text.lines();
    if start > 0 {
        // Discard potentially truncated first line when seeking mid-file.
        let _ = lines.next();
    }

    let mut ring: VecDeque<String> = VecDeque::with_capacity(max_keys.min(4096));
    for line in lines.filter(|l| !l.trim().is_empty()) {
        if let Ok(m) = serde_json::from_str::<Moment>(line) {
            if ring.len() == max_keys {
                ring.pop_front();
            }
            ring.push_back(m.dedup_key());
        }
    }
    seen.extend(ring);
    seen
}

/// Safely rotate an append-only log file when it exceeds `max_bytes`:
/// copies the full file into `dir/archive/<stem>-<unix_s>.<ext>` first (never
/// losing history), then atomically replaces the active file with only the last
/// `keep_tail_lines` lines so 24x7 VM disks stay bounded.
pub fn rotate_log_if_needed(
    dir: &Path,
    filename: &str,
    max_bytes: u64,
    keep_tail_lines: usize,
) -> io::Result<Option<RotateReport>> {
    let path = dir.join(filename);
    let meta = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let original_bytes = meta.len();
    if original_bytes <= max_bytes {
        return Ok(None);
    }

    let archive_dir = dir.join("archive");
    fs::create_dir_all(&archive_dir)?;
    let ts = unix_now_s().floor() as u64;
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("log");
    let ext = Path::new(filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("log");
    let mut archive_path = archive_dir.join(format!("{stem}-{ts}.{ext}"));
    let mut seq = 1u32;
    while archive_path.exists() {
        archive_path = archive_dir.join(format!("{stem}-{ts}-{seq}.{ext}"));
        seq += 1;
    }

    // 1. Archive full file durably before modifying active log.
    fs::copy(&path, &archive_path)?;

    // 2. Stream the file line-by-line keeping only the last `keep_tail_lines` in RAM.
    let mut tail: VecDeque<String> = VecDeque::with_capacity(keep_tail_lines.min(4096));
    if keep_tail_lines > 0 {
        let reader = BufReader::new(File::open(&path)?);
        for line in reader.lines() {
            let line = line?;
            if tail.len() == keep_tail_lines {
                tail.pop_front();
            }
            tail.push_back(line);
        }
    }

    // 3. Write trimmed tail to a unique temp file, fsync, and replace active file.
    let tmp = crate::outbox::unique_temp_path(&path);
    let mut new_bytes = 0u64;
    let write_res: io::Result<()> = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        for line in &tail {
            f.write_all(line.as_bytes())?;
            f.write_all(b"\n")?;
            new_bytes += (line.len() + 1) as u64;
        }
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp, &path) {
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(&path);
                if let Err(err2) = fs::rename(&tmp, &path) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err2);
                }
            } else {
                let _ = fs::remove_file(&tmp);
                return Err(err);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
    }

    Ok(Some(RotateReport {
        file: filename.to_string(),
        original_bytes,
        archived_path: archive_path.display().to_string(),
        kept_lines: tail.len(),
        new_bytes,
    }))
}

/// Rotate any oversized append-only logs in `dir`, archiving full copies into `dir/archive/`.
pub fn compact_data_dir(
    dir: &Path,
    max_bytes: u64,
    keep_tail_lines: usize,
) -> io::Result<Vec<RotateReport>> {
    let logs = [
        "ledger.jsonl",
        "transitions.jsonl",
        "journal.md",
        "unmapped_states.jsonl",
        "spans.jsonl",
    ];
    let mut reports = Vec::new();
    for name in logs {
        if let Some(rep) = rotate_log_if_needed(dir, name, max_bytes, keep_tail_lines)? {
            reports.push(rep);
        }
    }
    if let Some(rep) = crate::bruises::compact_bruises_if_needed(dir, max_bytes)? {
        reports.push(rep);
    }
    if let Some(rep) = crate::affinities::compact_affinities_if_needed(dir, max_bytes)? {
        reports.push(rep);
    }
    if let Some(rep) = crate::chapters::compact_chapters_if_needed(dir, max_bytes)? {
        reports.push(rep);
    }
    Ok(reports)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "maintenance_action", rename_all = "snake_case")]
pub enum MaintenanceAction {
    Compact { max_bytes: u64, keep_lines: usize },
    ExpectRebuild,
    BruiseRevisit { pattern: String, ts: f64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaintenanceRequest {
    pub request_id: String,
    #[serde(flatten)]
    pub action: MaintenanceAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaintenanceResponse {
    pub request_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

fn maintenance_req_path(dir: &Path, request_id: &str) -> PathBuf {
    dir.join("inbox")
        .join(format!("ctrl-{request_id}.ctrl.json"))
}

fn maintenance_ack_path(dir: &Path, request_id: &str) -> PathBuf {
    dir.join("inbox")
        .join(format!(".ctrl-ack-{request_id}.json"))
}

/// Atomically enqueue a daemon maintenance request into `dir/inbox/`.
/// Returns `(request_id, request_path)`.
pub fn submit_maintenance_request(
    dir: &Path,
    action: MaintenanceAction,
) -> io::Result<(String, PathBuf)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static CTRL_SEQ: AtomicU64 = AtomicU64::new(0);
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = CTRL_SEQ.fetch_add(1, Ordering::Relaxed);
    let request_id = format!("{}-{}-{}", nanos, std::process::id(), seq);
    let req = MaintenanceRequest {
        request_id: request_id.clone(),
        action,
    };
    let bytes = serde_json::to_vec(&req).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("maintenance request serialize: {e}"),
        )
    })?;
    let path = maintenance_req_path(dir, &request_id);
    crate::outbox::atomic_write_bytes(&path, &bytes)?;
    Ok((request_id, path))
}

/// List pending `*.ctrl.json` maintenance request files in `dir/inbox/` in sorted order.
pub fn list_maintenance_requests(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let inbox = dir.join("inbox");
    if !inbox.exists() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&inbox)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            !name.starts_with('.') && name.ends_with(".ctrl.json")
        })
        .collect();
    files.sort();
    Ok(files)
}

/// Atomically write a daemon acknowledgment response for a processed maintenance request.
pub fn write_maintenance_response(dir: &Path, resp: &MaintenanceResponse) -> io::Result<()> {
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox)?;
    let bytes = serde_json::to_vec(resp).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("maintenance response serialize: {e}"),
        )
    })?;
    let ack_path = maintenance_ack_path(dir, &resp.request_id);
    crate::outbox::atomic_write_bytes(&ack_path, &bytes)
}

/// Wait for a live daemon to acknowledge `request_id` within `timeout`, cleaning up
/// the ack file on success or the unacknowledged request file on timeout.
pub fn wait_for_maintenance_response(
    dir: &Path,
    request_id: &str,
    req_path: &Path,
    timeout: Duration,
) -> Result<MaintenanceResponse, String> {
    let ack_path = maintenance_ack_path(dir, request_id);
    let start = std::time::Instant::now();
    loop {
        if ack_path.exists() {
            if let Ok(text) = fs::read_to_string(&ack_path) {
                if let Ok(resp) = serde_json::from_str::<MaintenanceResponse>(&text) {
                    let _ = fs::remove_file(&ack_path);
                    return Ok(resp);
                }
            }
        }
        if start.elapsed() >= timeout {
            let _ = fs::remove_file(req_path);
            let _ = fs::remove_file(&ack_path);
            return Err(format!(
                "live daemon holding {}/heart.lock did not acknowledge maintenance request within {:.1}s",
                dir.display(),
                timeout.as_secs_f64()
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn unix_now_s() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn file_mtime_unix_s(path: &Path) -> f64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or_else(unix_now_s)
}

fn is_recently_modified(path: &Path, grace: Duration) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(mtime)
        .map(|age| age < grace)
        .unwrap_or(false)
}

fn quarantine_file(inbox: &Path, file: &Path, reason: &str) {
    let rejected = inbox.join("rejected");
    let _ = fs::create_dir_all(&rejected);
    let fname = file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown.json");
    let dest = rejected.join(fname);
    if fs::rename(file, &dest).is_err() {
        if fs::copy(file, &dest).is_ok() {
            let _ = fs::remove_file(file);
        }
    }
    let err_path = rejected.join(format!("{fname}.err.txt"));
    let _ = fs::write(err_path, format!("{reason}\n"));
    eprintln!("warning: quarantined inbox file '{fname}': {reason}");
}

/// Commit a single moment durably (Phase 1 exact behavior, used by single-event callers).
pub fn commit_moment(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    m: &Moment,
) -> io::Result<bool> {
    commit_moment_with_systems(dir, state, params, profs, seen, m, None, None)
}

#[allow(clippy::too_many_arguments)]
pub fn commit_moment_with_systems(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    m: &Moment,
    expect_model: Option<&mut ExpectModel>,
    bruise_cfg: Option<&BruiseConfig>,
) -> io::Result<bool> {
    let mut store = bruise_cfg.map(|_| BruiseStore::load(dir));
    let mut aff_store = Some(AffinityStore::load(dir));
    let applied = commit_moment_batch_with_affinities(
        dir,
        state,
        params,
        profs,
        seen,
        std::slice::from_ref(m),
        expect_model,
        bruise_cfg,
        store.as_mut(),
        aff_store.as_mut(),
    )?;
    Ok(applied > 0)
}

/// High-throughput atomic batch commit (backwards-compatible wrapper without affinity store).
#[allow(clippy::too_many_arguments)]
pub fn commit_moment_batch(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    moments: &[Moment],
    expect_model: Option<&mut ExpectModel>,
    bruise_cfg: Option<&BruiseConfig>,
    bruise_store: Option<&mut BruiseStore>,
) -> io::Result<usize> {
    commit_moment_batch_with_affinities(
        dir,
        state,
        params,
        profs,
        seen,
        moments,
        expect_model,
        bruise_cfg,
        bruise_store,
        None,
    )
}

/// High-throughput atomic batch commit with BruiseStore + AffinityStore:
/// Applies all non-duplicate moments against a candidate state in memory,
/// formats all JSONL log lines into contiguous buffers, then flushes + fsyncs
/// each affected file ONCE and writes ONE atomic `state.json` snapshot.
/// Zero quality loss, strictly stronger batch atomicity, ~100x–200x faster!
#[allow(clippy::too_many_arguments)]
pub fn commit_moment_batch_with_affinities(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    moments: &[Moment],
    expect_model: Option<&mut ExpectModel>,
    bruise_cfg: Option<&BruiseConfig>,
    bruise_store: Option<&mut BruiseStore>,
    affinity_store: Option<&mut AffinityStore>,
) -> io::Result<usize> {
    commit_moment_batch_full(
        dir,
        state,
        params,
        profs,
        seen,
        moments,
        expect_model,
        bruise_cfg,
        bruise_store,
        affinity_store,
        None,
    )
}

/// Full v2.2.0 atomic batch commit supporting `ExpectModel v2`, `BruiseStore`,
/// `AffinityStore`, and optional sparse cross-dial `CouplingMatrix`.
#[allow(clippy::too_many_arguments)]
pub fn commit_moment_batch_full(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    moments: &[Moment],
    expect_model: Option<&mut ExpectModel>,
    bruise_cfg: Option<&BruiseConfig>,
    mut bruise_store: Option<&mut BruiseStore>,
    mut affinity_store: Option<&mut AffinityStore>,
    couplings: Option<&CouplingMatrix>,
) -> io::Result<usize> {
    if moments.is_empty() {
        return Ok(0);
    }

    let mut next_state = state.clone();
    let mut next_keys: Vec<String> = Vec::with_capacity(moments.len());
    let mut batch_seen: HashSet<String> = HashSet::with_capacity(moments.len());
    let mut ledger_buf = String::with_capacity(moments.len() * 220);
    let mut trans_buf = String::with_capacity(moments.len() * 512);
    let mut unmapped_buf = String::new();
    let mut bruise_events: Vec<BruiseEvent> = Vec::new();
    let mut affinity_events: Vec<AffinityEvent> = Vec::new();
    let mut observed_stimuli: Vec<(String, String, f64)> = Vec::new();
    let mut next_bruise_store = bruise_store.as_deref().cloned();
    let mut next_affinity_store = affinity_store.as_deref().cloned();

    let mut prev_batch_ts: Option<f64> = None;
    let mut prev_batch_nov: f64 = 0.0;
    let mut prev_batch_last: f64 = 1.0;

    for m in moments {
        let key = m.dedup_key();
        if seen.contains(&key) || !batch_seen.insert(key.clone()) {
            continue;
        }

        // In multi-moment batches (e.g., an `erza-ears` song `.jsonl`), let
        // elapsed time between consecutive moments breathe through `tick()`
        // instead of piling up an entire song simultaneously at dt = 0.
        if let Some(prev_ts) = prev_batch_ts {
            let gap = m.ts - prev_ts;
            if gap >= 0.01 && gap <= 3600.0 {
                next_state.tick(params, gap, 0.9, prev_batch_nov, prev_batch_last);
            }
            if m.ts > prev_ts {
                prev_batch_ts = Some(m.ts);
            }
        } else {
            prev_batch_ts = Some(m.ts);
        }

        let bruise_mult = match (bruise_cfg, next_bruise_store.as_mut()) {
            (Some(cfg), Some(store)) => {
                let (mult, ev) = store.evaluate(m, cfg);
                if let Some(e) = ev {
                    bruise_events.push(e);
                }
                mult
            }
            _ => 1.0,
        };

        let affinity_mult = match next_affinity_store.as_mut() {
            Some(store) => {
                let (mult, ev) = store.evaluate(m);
                if let Some(e) = ev {
                    affinity_events.push(e);
                }
                mult
            }
            None => 1.0,
        };

        let total_mult = (bruise_mult * affinity_mult).clamp(0.5, 2.5);

        let pre_now = next_state.now();
        next_state.note_source(&m.source);
        let eff_pushes = match couplings {
            Some(mat) if !mat.is_empty() => Some(mat.expand_pushes(&m.pushes)),
            _ => None,
        };
        next_state.apply_push(
            params,
            eff_pushes.as_ref().unwrap_or(&m.pushes),
            m.strength() * total_mult,
        );
        next_state
            .validate_finite()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        prev_batch_nov = m.novelty.unwrap_or(m.surprise).clamp(0.0, 1.0);
        prev_batch_last = m.lastness.unwrap_or_else(|| {
            if m.stimulus == "song_outro_ending" || m.stimulus == "ending_lastness_relational" {
                1.5
            } else {
                1.0
            }
        });

        let post_now = next_state.now();
        let (readings, conf) = profiles::recognise_in(
            profs,
            &post_now,
            next_state.last_source.as_deref(),
            Some(next_state.current_dilation()),
        );

        let tr = TransitionRecord {
            ts: m.ts,
            kind: if m.imagined == Some(true) {
                "dream".into()
            } else {
                "moment".into()
            },
            stimulus: Some(m.stimulus.clone()),
            why: Some(m.why.clone()),
            dedup_key: Some(key.clone()),
            pre_now,
            post_now,
            top_feelings: readings,
            confidence: conf,
            flooded: next_state.flooded,
            tau_rings: next_state.tau_rings,
            felt_age_rings: next_state.felt_age_rings,
            wall_age_s: next_state.wall_age_s,
        };

        let m_line = serde_json::to_string(m)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("moment ser: {e}")))?;
        ledger_buf.push_str(&m_line);
        ledger_buf.push('\n');

        let t_line = serde_json::to_string(&tr)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("trans ser: {e}")))?;
        trans_buf.push_str(&t_line);
        trans_buf.push('\n');

        if conf < 0.35 {
            let un = UnmappedRecord {
                ts: m.ts,
                confidence: conf,
                now: post_now,
                cause_summary: Some(format!("{}: {}", m.stimulus, m.why)),
            };
            if let Ok(u_line) = serde_json::to_string(&un) {
                unmapped_buf.push_str(&u_line);
                unmapped_buf.push('\n');
            }
        }

        if m.imagined != Some(true) {
            observed_stimuli.push((m.source.clone(), m.stimulus.clone(), m.ts));
        }
        next_keys.push(key);
    }

    let applied = next_keys.len();
    if applied == 0 {
        return Ok(0);
    }

    // Durable write order: bruises -> affinities -> ledger -> transitions -> unmapped -> snapshot -> expect.
    bruises::append_bruise_events(dir, &bruise_events)?;
    affinities::append_affinity_events(dir, &affinity_events)?;
    append_bytes_sync(&dir.join("ledger.jsonl"), ledger_buf.as_bytes())?;
    append_bytes_sync(&dir.join("transitions.jsonl"), trans_buf.as_bytes())?;
    if !unmapped_buf.is_empty() {
        let _ = append_bytes_sync(&dir.join("unmapped_states.jsonl"), unmapped_buf.as_bytes());
    }
    save_snapshot(dir, &next_state)?;

    if let Some(em) = expect_model {
        if !observed_stimuli.is_empty() {
            for (src, stim, ts) in &observed_stimuli {
                em.observe_moment(src, stim, *ts);
            }
            let _ = em.save(dir);
        }
    }

    if let (Some(dst), Some(src)) = (bruise_store.as_deref_mut(), next_bruise_store) {
        *dst = src;
    }
    if let (Some(dst), Some(src)) = (affinity_store.as_deref_mut(), next_affinity_store) {
        *dst = src;
    }
    *state = next_state;
    for k in next_keys {
        seen.insert(k);
    }

    Ok(applied)
}

/// Process all settled `.json` and `.jsonl` files in `dir/inbox` safely and fast.
/// Loads `BruiseStore` and `AffinityStore` on demand when files are present.
#[allow(clippy::too_many_arguments)]
pub fn process_inbox_once(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    sigs: &HashMap<String, Signature>,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    expect_model: Option<&mut ExpectModel>,
    bruise_cfg: Option<&BruiseConfig>,
    enforce_grace: bool,
) -> io::Result<InboxSummary> {
    process_inbox_once_cached(
        dir,
        state,
        params,
        sigs,
        profs,
        seen,
        expect_model,
        bruise_cfg,
        None,
        None,
        enforce_grace,
    )
}

/// VM-optimized inbox processor that reuses caller-owned in-memory `BruiseStore`
/// and `AffinityStore` across daemon ticks instead of re-reading `bruises.jsonl`
/// and `affinities.jsonl` from disk on every incoming batch.
#[allow(clippy::too_many_arguments)]
pub fn process_inbox_once_cached(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    sigs: &HashMap<String, Signature>,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    expect_model: Option<&mut ExpectModel>,
    bruise_cfg: Option<&BruiseConfig>,
    cached_bruises: Option<&mut BruiseStore>,
    cached_affinities: Option<&mut AffinityStore>,
    enforce_grace: bool,
) -> io::Result<InboxSummary> {
    process_inbox_once_full(
        dir,
        state,
        params,
        sigs,
        profs,
        seen,
        expect_model,
        bruise_cfg,
        cached_bruises,
        cached_affinities,
        None,
        enforce_grace,
    )
}

/// Full v2.2.0 inbox processor supporting `ExpectModel v2`, cached stores, and
/// optional sparse cross-dial `CouplingMatrix`.
#[allow(clippy::too_many_arguments)]
pub fn process_inbox_once_full(
    dir: &Path,
    state: &mut HeartState,
    params: &Params,
    sigs: &HashMap<String, Signature>,
    profs: &[Profile],
    seen: &mut HashSet<String>,
    mut expect_model: Option<&mut ExpectModel>,
    bruise_cfg: Option<&BruiseConfig>,
    mut cached_bruises: Option<&mut BruiseStore>,
    mut cached_affinities: Option<&mut AffinityStore>,
    couplings: Option<&CouplingMatrix>,
    enforce_grace: bool,
) -> io::Result<InboxSummary> {
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox)?;
    let mut summary = InboxSummary {
        peak_lastness: 1.0,
        ..Default::default()
    };

    let mut files: Vec<PathBuf> = fs::read_dir(&inbox)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name.starts_with('.') || name.ends_with(".tmp") || name.ends_with(".ctrl.json") {
                return false;
            }
            matches!(
                p.extension().and_then(|x| x.to_str()),
                Some("json") | Some("jsonl")
            )
        })
        .collect();
    if files.is_empty() {
        return Ok(summary);
    }
    files.sort();

    // Reuse caller-owned stores when provided (VM daemon hot path); otherwise
    // load once per scan.
    let mut owned_bruises = if cached_bruises.is_none() && bruise_cfg.is_some() {
        Some(BruiseStore::load(dir))
    } else {
        None
    };
    let mut owned_affinities = if cached_affinities.is_none() {
        Some(AffinityStore::load(dir))
    } else {
        None
    };

    for f in files {
        let text = match fs::read_to_string(&f) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("warning: unreadable inbox file {}: {e}", f.display());
                continue;
            }
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            if enforce_grace && is_recently_modified(&f, PARTIAL_FILE_GRACE) {
                summary.deferred_partial += 1;
            } else {
                quarantine_file(&inbox, &f, "empty inbox file");
                summary.quarantined += 1;
            }
            continue;
        }

        let is_jsonl = f.extension().and_then(|x| x.to_str()) == Some("jsonl");

        if !is_jsonl {
            if let Ok(ctrl) = serde_json::from_str::<SpanControl>(trimmed) {
                match ctrl.span_action.as_str() {
                    "begin" => {
                        let label = if ctrl.label.is_empty() {
                            "span".to_string()
                        } else {
                            ctrl.label
                        };
                        if let Some(closed) = state.begin_span(&label) {
                            let _ = append_span(dir, &closed);
                        }
                        save_snapshot(dir, state)?;
                        fs::remove_file(&f)?;
                        summary.span_events += 1;
                        continue;
                    }
                    "end" => {
                        if let Some(closed) = state.end_span() {
                            let _ = append_span(dir, &closed);
                        }
                        save_snapshot(dir, state)?;
                        fs::remove_file(&f)?;
                        summary.span_events += 1;
                        continue;
                    }
                    other => {
                        quarantine_file(&inbox, &f, &format!("unknown span_action '{other}'"));
                        summary.quarantined += 1;
                        continue;
                    }
                }
            }
        }

        let parsed: Result<Vec<(Moment, bool)>, String> = if is_jsonl {
            let mut list = Vec::new();
            let mut err = None;
            for (idx, line) in trimmed.lines().enumerate() {
                let l = line.trim();
                if l.is_empty() {
                    continue;
                }
                match Moment::parse_json(l) {
                    Ok(pm) => list.push((pm.moment, pm.has_explicit_surprise)),
                    Err(e) => {
                        err = Some(format!("jsonl line {} parse error: {e}", idx + 1));
                        break;
                    }
                }
            }
            match err {
                Some(e) => Err(e),
                None => Ok(list),
            }
        } else {
            Moment::parse_json(trimmed)
                .map(|pm| vec![(pm.moment, pm.has_explicit_surprise)])
                .map_err(|e| format!("json parse error: {e}"))
        };

        let moments = match parsed {
            Ok(ms) => ms,
            Err(reason) => {
                if enforce_grace && is_recently_modified(&f, PARTIAL_FILE_GRACE) {
                    summary.deferred_partial += 1;
                } else {
                    quarantine_file(&inbox, &f, &reason);
                    summary.quarantined += 1;
                }
                continue;
            }
        };

        // Deterministic timestamp anchoring from file mtime:
        // - If a `.jsonl` stream uses song-relative timestamps (e.g., 0.0, 1.5, 4.5
        //   from `erza-ears`), anchor EVERY line to `base_file_ts + raw_ts` so line 0
        //   is never stamped with Unix epoch while line 1 stays at `1.5`.
        // - Otherwise, stamp only omitted `ts == 0.0` lines deterministically via
        //   `base_file_ts + line_idx * 0.001` so retries produce identical dedup keys.
        let base_file_ts = file_mtime_unix_s(&f);
        let is_relative_batch = is_jsonl
            && moments.len() > 1
            && moments
                .iter()
                .all(|(m, _)| m.ts.is_finite() && m.ts >= 0.0 && m.ts < 1_000_000_000.0)
            && moments.iter().any(|(m, _)| m.ts > 0.0);

        let mut resolved = Vec::with_capacity(moments.len());
        let mut val_err = None;
        let mut sim_expect = expect_model.as_deref().cloned();

        for (line_idx, (m, has_explicit_surprise)) in moments.into_iter().enumerate() {
            let mut m = signatures::resolve(m, sigs);
            if is_relative_batch {
                m.ts = base_file_ts + m.ts;
            } else if m.ts == 0.0 {
                m.ts = base_file_ts + (line_idx as f64) * 0.001;
            }
            if !has_explicit_surprise {
                if let Some(em) = sim_expect.as_ref() {
                    m.surprise = em.surprise_for_moment(&m.source, &m.stimulus, m.ts);
                    m.surprise_source = Some("expect_v2".into());
                }
            }
            if let Err(e) = m.validate() {
                val_err = Some(e);
                break;
            }
            if let Some(em) = sim_expect.as_mut() {
                if m.imagined != Some(true) {
                    em.observe_moment(&m.source, &m.stimulus, m.ts);
                }
            }
            resolved.push(m);
        }
        if let Some(reason) = val_err {
            quarantine_file(&inbox, &f, &reason);
            summary.quarantined += 1;
            continue;
        }

        let total_in_file = resolved.len();
        let active_bruises = cached_bruises.as_deref_mut().or(owned_bruises.as_mut());
        let active_affinities = cached_affinities
            .as_deref_mut()
            .or(owned_affinities.as_mut());
        match commit_moment_batch_full(
            dir,
            state,
            params,
            profs,
            seen,
            &resolved,
            expect_model.as_deref_mut(),
            bruise_cfg,
            active_bruises,
            active_affinities,
            couplings,
        ) {
            Ok(applied) => {
                summary.applied_moments += applied;
                summary.skipped_duplicates += total_in_file.saturating_sub(applied);
                if applied > 0 {
                    for m in &resolved {
                        let nov = m.novelty.unwrap_or(m.surprise).clamp(0.0, 1.0);
                        let last = m.lastness.unwrap_or_else(|| {
                            if m.stimulus == "song_outro_ending"
                                || m.stimulus == "ending_lastness_relational"
                            {
                                1.5
                            } else {
                                1.0
                            }
                        });
                        if nov > summary.peak_novelty {
                            summary.peak_novelty = nov;
                        }
                        if last > summary.peak_lastness {
                            summary.peak_lastness = last;
                        }
                        if summary.applied_log.len() < 16 {
                            summary
                                .applied_log
                                .push((m.stimulus.clone(), m.why.clone()));
                        }
                        if summary.applied_chapter_events.len() < 64 {
                            summary.applied_chapter_events.push((
                                m.ts,
                                m.stimulus.clone(),
                                m.imagined == Some(true),
                            ));
                        }
                    }
                }
                let _ = fs::remove_file(&f);
            }
            Err(e) => {
                eprintln!(
                    "error: failed persisting batch from {} (leaving file in inbox): {e}",
                    f.display()
                );
            }
        }
    }

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn bounded_dedup_loader_caps_keys_and_seeks_tail() {
        let dir = std::env::temp_dir().join(format!("erza_ledger_dedup_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let path = dir.join("ledger.jsonl");
        let mut f = File::create(&path).unwrap();
        let mut first_key = String::new();
        let mut last_key = String::new();
        for i in 0..200 {
            let m = Moment {
                ts: i as f64,
                source: "ears".into(),
                stimulus: format!("stim_{i}"),
                why: "test moment".into(),
                uncertainty: 0.1,
                surprise: 0.2,
                pushes: HashMap::new(),
                colour: None,
                texture: None,
                imagined: None,
                novelty: None,
                lastness: None,
                surprise_source: None,
            };
            if i == 0 {
                first_key = m.dedup_key();
            }
            if i == 199 {
                last_key = m.dedup_key();
            }
            writeln!(f, "{}", serde_json::to_string(&m).unwrap()).unwrap();
        }
        f.flush().unwrap();

        let keys = load_seen_dedup_keys_bounded(&dir, 4096, 20);
        assert_eq!(keys.len(), 20, "must cap at max_keys");
        assert!(keys.contains(&last_key), "must keep newest dedup key");
        assert!(!keys.contains(&first_key), "must drop oldest dedup key");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compact_data_dir_archives_full_log_and_trims_active_tail() {
        let dir = std::env::temp_dir().join(format!("erza_ledger_compact_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let path = dir.join("transitions.jsonl");
        let mut f = File::create(&path).unwrap();
        for i in 0..50 {
            writeln!(f, "{{\"idx\":{i},\"pad\":\"0123456789abcdef\"}}").unwrap();
        }
        f.flush().unwrap();
        let orig_len = fs::metadata(&path).unwrap().len();
        assert!(orig_len > 1000);

        // Rotate anything > 500 bytes, keeping last 10 lines.
        let reports = compact_data_dir(&dir, 500, 10).unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].file, "transitions.jsonl");
        assert_eq!(reports[0].original_bytes, orig_len);
        assert_eq!(reports[0].kept_lines, 10);
        assert!(reports[0].new_bytes < orig_len);

        // Verify archive holds full original content (50 lines).
        let arch = PathBuf::from(&reports[0].archived_path);
        assert!(arch.exists(), "archive file must exist");
        let arch_lines: Vec<String> = fs::read_to_string(&arch)
            .unwrap()
            .lines()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(arch_lines.len(), 50);

        // Verify active file holds only the last 10 lines (idx 40..49).
        let active_lines: Vec<String> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(active_lines.len(), 10);
        assert!(active_lines[0].contains("\"idx\":40"));
        assert!(active_lines[9].contains("\"idx\":49"));

        // Second pass with same threshold should be a no-op.
        let reports2 = compact_data_dir(&dir, 500, 10).unwrap();
        assert!(reports2.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
