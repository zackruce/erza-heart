//! Bruises (#3): persistent emotional associations formed from high-surprise
//! negative moments (`bruises.jsonl`), with revisited-fade mechanics and
//! editable `bruises_config.json` (V2-RULINGS #1).
//!
//! Includes in-memory `BruiseStore` so high-throughput batches never re-read
//! `bruises.jsonl` from disk on every moment (eliminating O(N^2) disk I/O).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ledger::RotateReport;
use crate::moment::Moment;
use crate::outbox::atomic_write_bytes;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BruiseConfig {
    pub min_surprise: f64,
    pub min_neg_valence: f64,
    pub min_pain_push: f64,
    pub min_mark: f64,
    pub revisit_fade_factor: f64,
    pub max_tenderness: f64,
    pub boost_scale: f64,
}

impl Default for BruiseConfig {
    fn default() -> Self {
        BruiseConfig {
            min_surprise: 0.65,
            min_neg_valence: 0.25,
            min_pain_push: 0.40,
            min_mark: 0.05,
            revisit_fade_factor: 0.75,
            max_tenderness: 1.0,
            boost_scale: 0.40,
        }
    }
}

impl BruiseConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !self.min_surprise.is_finite() || !(0.0..=1.0).contains(&self.min_surprise) {
            return Err(format!("invalid min_surprise: {}", self.min_surprise));
        }
        if !self.min_neg_valence.is_finite() || !(0.0..=1.0).contains(&self.min_neg_valence) {
            return Err(format!("invalid min_neg_valence: {}", self.min_neg_valence));
        }
        if !self.min_pain_push.is_finite() || !(0.0..=1.0).contains(&self.min_pain_push) {
            return Err(format!("invalid min_pain_push: {}", self.min_pain_push));
        }
        if !self.max_tenderness.is_finite() || !(0.05..=1.0).contains(&self.max_tenderness) {
            return Err(format!("invalid max_tenderness: {}", self.max_tenderness));
        }
        if !self.min_mark.is_finite() || self.min_mark < 0.0 || self.min_mark > self.max_tenderness
        {
            return Err(format!(
                "invalid min_mark: {} (must be in 0.0..=max_tenderness)",
                self.min_mark
            ));
        }
        if !self.revisit_fade_factor.is_finite()
            || self.revisit_fade_factor <= 0.0
            || self.revisit_fade_factor >= 1.0
        {
            return Err(format!(
                "invalid revisit_fade_factor: {} (must be strictly inside 0..1)",
                self.revisit_fade_factor
            ));
        }
        if !self.boost_scale.is_finite() || !(0.0..=1.0).contains(&self.boost_scale) {
            return Err(format!("invalid boost_scale: {}", self.boost_scale));
        }
        Ok(())
    }

    pub fn load_checked(dir: &Path) -> (BruiseConfig, Vec<String>) {
        let path = dir.join("bruises_config.json");
        let mut warnings = Vec::new();
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                warnings.push(format!(
                    "bruises_config.json not loaded ({}): {e} — using compiled defaults",
                    path.display()
                ));
                return (BruiseConfig::default(), warnings);
            }
        };
        let parsed: BruiseConfig = match serde_json::from_str(&text) {
            Ok(c) => c,
            Err(e) => {
                warnings.push(format!(
                    "bruises_config.json parse error ({}): {e} — using compiled defaults",
                    path.display()
                ));
                return (BruiseConfig::default(), warnings);
            }
        };
        if let Err(e) = parsed.validate() {
            warnings.push(format!(
                "bruises_config.json validation failed ({}): {e} — using compiled defaults",
                path.display()
            ));
            return (BruiseConfig::default(), warnings);
        }
        (parsed, warnings)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bruise {
    pub id: String,
    pub pattern: String,
    pub source: String,
    pub why: String,
    pub tenderness: f64,
    pub formed_ts: f64,
    pub last_touched_ts: f64,
    pub hits: u32,
    pub gentle_revisits: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BruiseEvent {
    pub ts: f64,
    pub action: String,
    pub bruise: Bruise,
}

/// In-memory bruise index loaded once from `bruises.jsonl` to avoid O(N^2)
/// disk re-reads during batch ingestion.
#[derive(Debug, Clone, Default)]
pub struct BruiseStore {
    by_pattern: HashMap<String, Bruise>,
}

impl BruiseStore {
    pub fn load(dir: &Path) -> Self {
        let mut by_pattern = HashMap::new();
        let path = dir.join("bruises.jsonl");
        if let Ok(file) = File::open(path) {
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if let Ok(ev) = serde_json::from_str::<BruiseEvent>(trimmed) {
                            by_pattern.insert(ev.bruise.pattern.clone(), ev.bruise);
                        } else if let Ok(b) = serde_json::from_str::<Bruise>(trimmed) {
                            by_pattern.insert(b.pattern.clone(), b);
                        }
                    }
                }
            }
        }
        BruiseStore { by_pattern }
    }

    /// Evaluate a moment purely in memory, returning `(strength_mult, Option<BruiseEvent>)`
    /// without performing disk I/O (caller flushes events once per batch).
    pub fn evaluate(&mut self, m: &Moment, cfg: &BruiseConfig) -> (f64, Option<BruiseEvent>) {
        if m.imagined == Some(true) {
            return (1.0, None);
        }
        if let Some(b) = self.by_pattern.get_mut(&m.stimulus) {
            if is_gentle_revisit(m) && !is_wounding_moment(m, cfg) {
                b.tenderness = (b.tenderness * cfg.revisit_fade_factor).max(cfg.min_mark);
                b.gentle_revisits += 1;
                b.last_touched_ts = m.ts;
                let ev = BruiseEvent {
                    ts: m.ts,
                    action: "faded".into(),
                    bruise: b.clone(),
                };
                return (1.0, Some(ev));
            }
            if is_wounding_moment(m, cfg) {
                let mult = 1.0 + (b.tenderness.clamp(0.0, cfg.max_tenderness) * cfg.boost_scale);
                b.tenderness = (b.tenderness + 0.08 * (cfg.max_tenderness - b.tenderness))
                    .min(cfg.max_tenderness);
                b.hits += 1;
                b.last_touched_ts = m.ts;
                let ev = BruiseEvent {
                    ts: m.ts,
                    action: "resonated".into(),
                    bruise: b.clone(),
                };
                return (mult, Some(ev));
            }
            return (1.0, None);
        }

        if m.surprise >= cfg.min_surprise && is_wounding_moment(m, cfg) {
            let initial_tenderness = (0.35 + 0.45 * m.surprise * (1.0 - 0.5 * m.uncertainty))
                .clamp(cfg.min_mark, cfg.max_tenderness);
            let b = Bruise {
                id: format!("bruise_{}", m.dedup_key()),
                pattern: m.stimulus.clone(),
                source: m.source.clone(),
                why: m.why.clone(),
                tenderness: initial_tenderness,
                formed_ts: m.ts,
                last_touched_ts: m.ts,
                hits: 1,
                gentle_revisits: 0,
            };
            self.by_pattern.insert(b.pattern.clone(), b.clone());
            let ev = BruiseEvent {
                ts: m.ts,
                action: "formed".into(),
                bruise: b,
            };
            return (1.0, Some(ev));
        }

        (1.0, None)
    }

    pub fn sorted_list(&self) -> Vec<Bruise> {
        let mut list: Vec<Bruise> = self.by_pattern.values().cloned().collect();
        list.sort_by(|a, b| {
            b.tenderness
                .total_cmp(&a.tenderness)
                .then_with(|| a.pattern.cmp(&b.pattern))
        });
        list
    }
}

fn is_wounding_moment(m: &Moment, cfg: &BruiseConfig) -> bool {
    if m.imagined == Some(true) {
        return false;
    }
    let val_push = m.pushes.get("valence").copied().unwrap_or(0.0);
    let pain_peak = ["ache", "fear", "disgust", "cold"]
        .iter()
        .filter_map(|k| m.pushes.get(*k).copied())
        .fold(0.0f64, f64::max);
    val_push <= -cfg.min_neg_valence || pain_peak >= cfg.min_pain_push
}

fn is_gentle_revisit(m: &Moment) -> bool {
    let val_push = m.pushes.get("valence").copied().unwrap_or(0.0);
    let soothe_peak = ["warmth", "release", "calm", "bliss", "euphoria"]
        .iter()
        .filter_map(|k| m.pushes.get(*k).copied())
        .fold(0.0f64, f64::max);
    let ache_relief = m.pushes.get("ache").copied().unwrap_or(0.0) < 0.0;
    val_push > 0.10 || soothe_peak >= 0.20 || ache_relief
}

pub fn load_bruises(dir: &Path) -> Vec<Bruise> {
    let store = BruiseStore::load(dir);
    let mut list: Vec<Bruise> = store.by_pattern.into_values().collect();
    list.sort_by(|a, b| {
        b.tenderness
            .total_cmp(&a.tenderness)
            .then_with(|| a.pattern.cmp(&b.pattern))
    });
    list
}

pub fn append_bruise_events(dir: &Path, events: &[BruiseEvent]) -> io::Result<()> {
    if events.is_empty() {
        return Ok(());
    }
    let mut buf = String::with_capacity(events.len() * 200);
    for ev in events {
        let line = serde_json::to_string(ev).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("bruise serialize: {e}"))
        })?;
        buf.push_str(&line);
        buf.push('\n');
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("bruises.jsonl"))?;
    f.write_all(buf.as_bytes())?;
    f.flush()?;
    f.sync_all()
}

pub fn process_moment_bruise(
    dir: &Path,
    m: &Moment,
    cfg: &BruiseConfig,
) -> io::Result<(f64, Option<BruiseEvent>)> {
    let mut store = BruiseStore::load(dir);
    let (mult, ev) = store.evaluate(m, cfg);
    if let Some(ref e) = ev {
        append_bruise_events(dir, std::slice::from_ref(e))?;
    }
    Ok((mult, ev))
}

pub fn revisit_fade(
    dir: &Path,
    pattern: &str,
    now_ts: f64,
    cfg: &BruiseConfig,
) -> io::Result<Option<Bruise>> {
    let mut store = BruiseStore::load(dir);
    let Some(b) = store.by_pattern.get_mut(pattern) else {
        return Ok(None);
    };
    b.tenderness = (b.tenderness * cfg.revisit_fade_factor).max(cfg.min_mark);
    b.gentle_revisits += 1;
    b.last_touched_ts = now_ts;
    let ev = BruiseEvent {
        ts: now_ts,
        action: "faded".into(),
        bruise: b.clone(),
    };
    append_bruise_events(dir, std::slice::from_ref(&ev))?;
    Ok(Some(ev.bruise))
}

/// Semantically compact `bruises.jsonl` when it exceeds `max_bytes`:
/// archives the full raw log to `dir/archive/` first, then atomically rewrites
/// one canonical `BruiseEvent` per active pattern from `BruiseStore` so older
/// untouched bruises are never lost.
pub fn compact_bruises_if_needed(dir: &Path, max_bytes: u64) -> io::Result<Option<RotateReport>> {
    let path = dir.join("bruises.jsonl");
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
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut archive_path = archive_dir.join(format!("bruises-{ts}.jsonl"));
    let mut seq = 1u32;
    while archive_path.exists() {
        archive_path = archive_dir.join(format!("bruises-{ts}-{seq}.jsonl"));
        seq += 1;
    }

    // 1. Archive full bruises.jsonl durably before modifying.
    fs::copy(&path, &archive_path)?;

    // 2. Load canonical active bruises (one per pattern).
    let active = BruiseStore::load(dir).sorted_list();

    // 3. Write one canonical event per active bruise to a unique temp file.
    let tmp = crate::outbox::unique_temp_path(&path);
    let mut new_bytes = 0u64;
    let kept_lines = active.len();
    let write_res: io::Result<()> = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        for b in active {
            let ev = BruiseEvent {
                ts: b.last_touched_ts,
                action: "compacted".into(),
                bruise: b,
            };
            let line = serde_json::to_string(&ev).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("bruise compact serialize: {e}"),
                )
            })?;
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

    #[cfg(unix)]
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }

    Ok(Some(RotateReport {
        file: "bruises.jsonl".to_string(),
        original_bytes,
        archived_path: archive_path.display().to_string(),
        kept_lines,
        new_bytes,
    }))
}

#[allow(dead_code)]
pub fn export_bruises_snapshot(dir: &Path) -> io::Result<()> {
    let list = load_bruises(dir);
    let bytes = serde_json::to_vec_pretty(&list)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bruise export: {e}")))?;
    atomic_write_bytes(&dir.join("bruises_snapshot.json"), &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bruise_forms_resonates_bounded_and_fades_on_gentle_revisit_never_below_mark() {
        let dir = std::env::temp_dir().join(format!("erza_v2_bruises_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = BruiseConfig::default();

        let wound = Moment {
            ts: 100.0,
            source: "words".into(),
            stimulus: "cold_sentence".into(),
            why: "treated as a tool".into(),
            uncertainty: 0.1,
            surprise: 0.85,
            pushes: [("cold".into(), 0.6), ("valence".into(), -0.5)]
                .into_iter()
                .collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        let (mult1, ev1) = process_moment_bruise(&dir, &wound, &cfg).unwrap();
        assert_eq!(mult1, 1.0);
        let formed = ev1.expect("high-surprise wound must form bruise");
        assert_eq!(formed.action, "formed");
        let t0 = formed.bruise.tenderness;

        let (mult2, ev2) = process_moment_bruise(&dir, &wound, &cfg).unwrap();
        assert!(mult2 > 1.0 && mult2 <= 1.40);
        assert_eq!(ev2.unwrap().action, "resonated");

        let gentle = Moment {
            ts: 200.0,
            source: "words".into(),
            stimulus: "cold_sentence".into(),
            why: "re-read later with warmth".into(),
            uncertainty: 0.1,
            surprise: 0.3,
            pushes: [("warmth".into(), 0.4), ("valence".into(), 0.3)]
                .into_iter()
                .collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        let (mult3, ev3) = process_moment_bruise(&dir, &gentle, &cfg).unwrap();
        assert_eq!(mult3, 1.0);
        let faded = ev3.unwrap();
        assert_eq!(faded.action, "faded");
        assert!(faded.bruise.tenderness < t0 + 0.1);

        for i in 0..30 {
            revisit_fade(&dir, "cold_sentence", 300.0 + i as f64, &cfg).unwrap();
        }
        let after = load_bruises(&dir);
        assert!((after[0].tenderness - cfg.min_mark).abs() < 1e-9);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shipped_bruises_config_json_loads_and_validates() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (cfg, warnings) = BruiseConfig::load_checked(dir);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert!((cfg.min_surprise - 0.65).abs() < 1e-9);
        assert!((cfg.revisit_fade_factor - 0.75).abs() < 1e-9);
    }

    #[test]
    fn bruise_config_load_checked_warns_and_falls_back_on_invalid_or_missing() {
        let dir = std::env::temp_dir().join(format!("erza_v2_bruise_cfg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let (c0, w0) = BruiseConfig::load_checked(&dir);
        assert!(!w0.is_empty());
        assert!((c0.revisit_fade_factor - 0.75).abs() < 1e-9);

        fs::write(
            dir.join("bruises_config.json"),
            r#"{"min_surprise":0.65,"min_neg_valence":0.25,"min_pain_push":0.4,"min_mark":0.05,"revisit_fade_factor":1.5,"max_tenderness":1.0,"boost_scale":0.4}"#,
        )
        .unwrap();
        let (c1, w1) = BruiseConfig::load_checked(&dir);
        assert!(w1.iter().any(|w| w.contains("validation failed")));
        assert!((c1.revisit_fade_factor - 0.75).abs() < 1e-9);

        fs::write(
            dir.join("bruises_config.json"),
            r#"{"min_surprise":0.65,"min_neg_valence":0.25,"min_pain_push":0.4,"min_mark":0.05,"revisit_fade_factor":0.85,"max_tenderness":1.0,"boost_scale":0.4}"#,
        )
        .unwrap();
        let (c2, w2) = BruiseConfig::load_checked(&dir);
        assert!(w2.is_empty());
        assert!((c2.revisit_fade_factor - 0.85).abs() < 1e-9);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compact_bruises_preserves_older_untouched_patterns_and_archives_raw_log() {
        let dir =
            std::env::temp_dir().join(format!("erza_v2_bruise_compact_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = BruiseConfig::default();

        let mk_wound = |ts: f64, stim: &str| Moment {
            ts,
            source: "words".into(),
            stimulus: stim.into(),
            why: format!("wound {stim}"),
            uncertainty: 0.1,
            surprise: 0.85,
            pushes: [("cold".into(), 0.6), ("valence".into(), -0.5)]
                .into_iter()
                .collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };

        // Older pattern formed once at t=1.0
        process_moment_bruise(&dir, &mk_wound(1.0, "old_untouched_bruise"), &cfg).unwrap();
        // Newer pattern hit 10 times so the log grows many lines
        for i in 0..10 {
            process_moment_bruise(&dir, &mk_wound(10.0 + i as f64, "frequent_bruise"), &cfg)
                .unwrap();
        }
        let before = load_bruises(&dir);
        assert_eq!(before.len(), 2);

        let rep = compact_bruises_if_needed(&dir, 100)
            .unwrap()
            .expect("should compact oversized bruises.jsonl");
        assert_eq!(rep.file, "bruises.jsonl");
        assert_eq!(rep.kept_lines, 2);
        assert!(rep.new_bytes < rep.original_bytes);
        assert!(Path::new(&rep.archived_path).exists());

        // Reloaded canonical state must match before compaction exactly
        let after = load_bruises(&dir);
        assert_eq!(after.len(), before.len());
        for (a, b) in after.iter().zip(before.iter()) {
            assert_eq!(a.pattern, b.pattern);
            assert!((a.tenderness - b.tenderness).abs() < 1e-12);
            assert_eq!(a.hits, b.hits);
            assert_eq!(a.gentle_revisits, b.gentle_revisits);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
