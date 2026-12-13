//! Outbox convention (#9): workshop tools (erza-ears, erza-words, erza-compose,
//! erza-heart dream) write finished payloads atomically into `outbox/` and commit
//! a `manifest-<batch_id>.json` LAST, so Erza's VM puller only ever picks up
//! complete, verified batches.

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|s| s.to_str()).unwrap_or("part")
    ));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp, path) {
        #[cfg(windows)]
        {
            if path.exists() {
                let _ = fs::remove_file(path);
                fs::rename(&tmp, path)?;
            } else {
                return Err(err);
            }
        }
        #[cfg(not(windows))]
        {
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
    if trimmed.is_empty() {
        "batch".into()
    } else {
        trimmed.to_string()
    }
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
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let slug = sanitize_slug(label);
    let batch_id = format!("{ts}_{}_{}", sanitize_slug(producer), slug);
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
    let manifest_json = serde_json::to_vec_pretty(&manifest).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("manifest json: {e}"))
    })?;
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
}

