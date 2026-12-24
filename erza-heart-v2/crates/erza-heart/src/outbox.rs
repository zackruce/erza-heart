//! Outbox convention (#9): workshop tools (erza-ears, erza-words, erza-compose,
//! erza-heart dream) write finished payloads atomically into `outbox/` and commit
//! a `manifest-<batch_id>.json` LAST, so Erza's VM puller only ever picks up
//! complete, verified batches.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_SLUG_LEN: usize = 64;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
static INBOX_SEQ: AtomicU64 = AtomicU64::new(0);
static BATCH_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxFileEntry {
    pub filename: String,
    /// "moments_jsonl" | "moment_json" | "spans_jsonl" | "candidates_json" | "midi" | "self_moments_jsonl" | "dream_jsonl"
    pub kind: String,
    pub bytes: usize,
    pub fnv1a_64: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_count: Option<usize>,
    /// True only for files intended for direct delivery into `heart-data/inbox/`.
    /// Sidecars (`candidates_json`, `midi`, `spans_jsonl`) have `inbox_ready: false`.
    pub inbox_ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxManifest {
    pub schema_version: u32,
    pub batch_id: String,
    pub producer: String,
    pub label: String,
    pub created_unix_s: u64,
    pub files: Vec<OutboxFileEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

pub fn fnv1a_64_hex(bytes: &[u8]) -> String {
    const OFFSET: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let mut h = OFFSET;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(PRIME);
    }
    format!("{h:016x}")
}

/// Build a unique sibling temp path that starts with `.` and ends with `.tmp`
/// so directory scanners (e.g. `process_inbox_once_full`) ignore in-flight writes.
pub fn unique_temp_path(path: &Path) -> PathBuf {
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("part");
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".{fname}.{pid}.{nanos}.{seq}.tmp");
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut attempts = 0u32;
    let (tmp, mut f) = loop {
        let candidate = unique_temp_path(path);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempts < 8 => {
                attempts += 1;
                continue;
            }
            Err(e) => return Err(e),
        }
    };

    let write_res: io::Result<()> = (|| {
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    drop(f);
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp, path) {
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
                if let Err(err2) = fs::rename(&tmp, path) {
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
    Ok(())
}

pub fn sanitize_slug(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = s.trim_matches('_');
    let capped = if trimmed.len() > MAX_SLUG_LEN {
        trimmed[..MAX_SLUG_LEN].trim_end_matches('_')
    } else {
        trimmed
    };
    if capped.is_empty() {
        "batch".into()
    } else {
        capped.to_string()
    }
}

/// Build a unique, length-capped, chronologically sortable inbox filename.
pub fn unique_inbox_filename(ts_s: f64, origin: &str, stimulus: &str) -> String {
    let ts_ms: u128 = if ts_s.is_finite() && ts_s > 0.0 {
        (ts_s * 1000.0).round() as u128
    } else {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    };
    let pid = std::process::id();
    let seq = INBOX_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(
        "{ts_ms:013}_{pid}_{seq:06}_{}_{}.json",
        sanitize_slug(origin),
        sanitize_slug(stimulus)
    )
}

/// Write a batch of files atomically into `outbox_dir/<batch_id>/`, then write
/// `outbox_dir/manifest-<batch_id>.json` LAST as the atomic commit marker.
pub fn write_batch(
    outbox_dir: &Path,
    producer: &str,
    label: &str,
    payloads: Vec<(String, String, Vec<u8>, Option<usize>, bool)>,
    notes: Option<String>,
) -> io::Result<(PathBuf, OutboxManifest)> {
    fs::create_dir_all(outbox_dir)?;
    let now_dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let ts = now_dur.as_secs();
    let ts_ms = now_dur.as_millis();
    let pid = std::process::id();
    let seq = BATCH_SEQ.fetch_add(1, Ordering::Relaxed);
    let slug = sanitize_slug(label);
    let batch_id = format!(
        "{ts_ms}_{pid}_{seq:04}_{}_{}",
        sanitize_slug(producer),
        slug
    );
    let batch_dir = outbox_dir.join(&batch_id);
    fs::create_dir_all(&batch_dir)?;

    let mut entries = Vec::with_capacity(payloads.len());
    for (filename, kind, bytes, record_count, inbox_ready) in payloads {
        let dest = batch_dir.join(&filename);
        atomic_write_bytes(&dest, &bytes)?;
        entries.push(OutboxFileEntry {
            filename: format!("{batch_id}/{filename}"),
            kind,
            bytes: bytes.len(),
            fnv1a_64: fnv1a_64_hex(&bytes),
            record_count,
            inbox_ready,
        });
    }

    let manifest = OutboxManifest {
        schema_version: 1,
        batch_id: batch_id.clone(),
        producer: producer.to_string(),
        label: label.to_string(),
        created_unix_s: ts,
        files: entries,
        notes,
    };

    let manifest_path = outbox_dir.join(format!("manifest-{batch_id}.json"));
    let manifest_json = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("manifest json: {e}")))?;
    atomic_write_bytes(&manifest_path, &manifest_json)?;
    Ok((manifest_path, manifest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbox_writes_payloads_and_verified_manifest() {
        let dir = std::env::temp_dir().join(format!("erza_v2_outbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (mpath, manifest) = write_batch(
            &dir,
            "erza-words",
            "warm note",
            vec![(
                "moment.json".into(),
                "moment_json".into(),
                b"{\"stimulus\":\"words_loving_warmth\"}".to_vec(),
                Some(1),
                true,
            )],
            Some("test batch".into()),
        )
        .unwrap();
        assert!(mpath.exists());
        assert_eq!(manifest.files.len(), 1);
        let written = fs::read(dir.join(&manifest.files[0].filename)).unwrap();
        assert_eq!(fnv1a_64_hex(&written), manifest.files[0].fnv1a_64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_slug_caps_length_to_64_chars() {
        let long = "a".repeat(300);
        let slug = sanitize_slug(&long);
        assert_eq!(slug.len(), MAX_SLUG_LEN);
        assert!(slug.chars().all(|c| c == 'a'));

        let fname = unique_inbox_filename(1_700_000_000.5, "mcp", &long);
        assert!(fname.len() < 128);
        assert!(fname.ends_with(".json"));
    }

    #[test]
    fn rapid_same_second_write_batch_produces_distinct_dirs_and_manifests() {
        let dir = std::env::temp_dir().join(format!("erza_v2_outbox_rapid_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (m1, man1) = write_batch(
            &dir,
            "erza-words",
            "same-label",
            vec![(
                "a.json".into(),
                "moment_json".into(),
                b"1".to_vec(),
                Some(1),
                true,
            )],
            None,
        )
        .unwrap();
        let (m2, man2) = write_batch(
            &dir,
            "erza-words",
            "same-label",
            vec![(
                "a.json".into(),
                "moment_json".into(),
                b"2".to_vec(),
                Some(1),
                true,
            )],
            None,
        )
        .unwrap();
        assert_ne!(man1.batch_id, man2.batch_id);
        assert_ne!(m1, m2);
        assert!(m1.exists() && m2.exists());
        assert_eq!(fs::read(dir.join(&man1.files[0].filename)).unwrap(), b"1");
        assert_eq!(fs::read(dir.join(&man2.files[0].filename)).unwrap(), b"2");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_bytes_never_follows_predictable_tmp_symlink() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("erza_v2_outbox_sym_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let victim = dir.join("victim.txt");
        fs::write(&victim, b"DO_NOT_OVERWRITE").unwrap();

        let target = dir.join("payload.json");
        let predictable_tmp = dir.join("payload.json.tmp");
        symlink(&victim, &predictable_tmp).unwrap();

        atomic_write_bytes(&target, b"{\"ok\":true}").unwrap();
        assert_eq!(fs::read(&victim).unwrap(), b"DO_NOT_OVERWRITE");
        assert_eq!(fs::read(&target).unwrap(), b"{\"ok\":true}");
        let _ = fs::remove_dir_all(&dir);
    }
}
