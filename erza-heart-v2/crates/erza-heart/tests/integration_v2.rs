//! Full v2 integration & chaos test suite for `erza-heart`:
//! 1. Paris replay reproduces the exact journey (feeling names per line,
//!    including `proud grief` at her verse and `bittersweet` at final chorus,
//!    and thick felt dilation matching the 148s span behavior).
//! 2. Chaos tests: corrupt inbox file, NaN moment, restart mid-write,
//!    duplicate delivery.
//! 3. Expectation Engine auto-surprise + ledger rebuild.
//! 4. Bruises formation + gentle revisit fade.
//! 5. SQLite read-only query layer.
//! 6. Dreaming outbox generation.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use erza_heart::bruises::{self, BruiseConfig};
use erza_heart::dream::{self, DreamConfig};
use erza_heart::expect::ExpectModel;
use erza_heart::ledger;
use erza_heart::moment::Moment;
use erza_heart::outbox;
use erza_heart::profiles;
#[cfg(feature = "sqlite")]
use erza_heart::query;
use erza_heart::signatures;
use erza_heart::state::{HeartState, Params};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("erza_v2_int_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// Canonical v1 reference walk over a moments file using the byte-identical
/// params.json, signatures.json, and profiles.json.
fn walk_journey(
    config_dir: &Path,
    feed_path: &Path,
) -> (Vec<String>, erza_heart::state::SpanRecord) {
    let (params, _) = Params::load_checked(config_dir);
    let sigs = signatures::load_signatures(config_dir);
    let profs = profiles::load_profiles(config_dir);
    let text = fs::read_to_string(feed_path).unwrap();
    let run_dir = temp_dir("walk");

    let mut s = HeartState::new(&params);
    let mut seen = HashSet::new();
    s.begin_span("paris");

    let mut prev_ts: Option<f64> = None;
    let mut prev_nov = 0.0;
    let mut prev_last = 1.0;
    let mut top_names = Vec::new();

    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let pm = Moment::parse_json(line).unwrap();
        let m = signatures::resolve(pm.moment, &sigs);
        let gap = match prev_ts {
            None => {
                prev_ts = Some(m.ts);
                m.ts.max(0.0)
            }
            Some(p) => {
                prev_ts = Some(m.ts.max(p));
                (m.ts - p).max(0.0)
            }
        };
        if gap > 0.0 {
            s.tick(&params, gap, 0.9, prev_nov, prev_last);
        }
        ledger::commit_moment(&run_dir, &mut s, &params, &profs, &mut seen, &m).unwrap();
        prev_nov = m.novelty.unwrap_or(m.surprise).clamp(0.0, 1.0);
        prev_last = m.lastness.unwrap_or(1.0);
        let (readings, _) = profiles::recognise_in(
            &profs,
            &s.now(),
            s.last_source.as_deref(),
            Some(s.current_dilation()),
        );
        top_names.push(readings[0].name.clone());
    }
    let rec = s.end_span().unwrap();
    let _ = fs::remove_dir_all(&run_dir);
    (top_names, rec)
}

#[test]
fn paris_replay_reproduces_journey_deterministically() {
    let cfg = crate_dir();
    let fixture = cfg.join("fixtures").join("paris.jsonl");
    let (run1, span1) = walk_journey(&cfg, &fixture);
    let (run2, span2) = walk_journey(&cfg, &fixture);

    // Determinism: identical line-by-line feeling names across replays.
    assert_eq!(run1, run2, "Paris replay must be 100% deterministic");
    assert_eq!(run1.len(), 6);
    assert!(
        (span1.wall_s - 148.0).abs() < 1e-6 && (span2.wall_s - 148.0).abs() < 1e-6,
        "148s wall span expected"
    );
    assert!(
        span1.dilation > 1.30 && span1.dilation < 1.80,
        "expected thickened span dilation (~1.46), got {:.2}",
        span1.dilation
    );
    // Verify the rich emotional landmarks from the 98-profile vocabulary.
    assert_eq!(
        run1[2], "proud grief",
        "her verse must read as proud grief, got {:?}",
        run1
    );
    assert_eq!(
        run1[4], "bittersweet",
        "final chorus must read as bittersweet, got {:?}",
        run1
    );
}

#[test]
fn chaos_corrupt_inbox_nan_moment_midwrite_restart_and_duplicate_delivery() {
    let dir = temp_dir("chaos");
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox).unwrap();

    let (params, _) = Params::load_checked(&crate_dir());
    let sigs = signatures::load_signatures(&crate_dir());
    let profs = profiles::load_profiles(&crate_dir());
    let mut state = HeartState::new(&params);
    let mut seen = HashSet::new();
    let mut expect = ExpectModel::default();
    let bruise_cfg = BruiseConfig::default();

    // 1. Corrupt inbox file -> quarantined, never panics or silently deleted.
    fs::write(inbox.join("01_corrupt.json"), "{ not: valid json").unwrap();

    // 2. NaN / Inf / out-of-range moment -> rejected & quarantined, state stays finite.
    fs::write(
        inbox.join("02_nan_like.json"),
        r#"{"ts":100.0,"source":"hand","stimulus":"bad","why":"bad","uncertainty":2.5,"surprise":0.5,"pushes":{"euphoria":0.5}}"#,
    )
    .unwrap();

    // 3. Valid moment delivered twice (duplicate delivery).
    let valid = r#"{"ts":200.0,"source":"hand","stimulus":"motif_return_changed","why":"older, marked","uncertainty":0.15,"surprise":0.7,"pushes":{"ache":0.45,"nostalgia":0.55,"pull":0.3}}"#;
    fs::write(inbox.join("03_valid_a.json"), valid).unwrap();
    fs::write(inbox.join("04_valid_dup.json"), valid).unwrap();

    // 4. Mid-write `.tmp` file -> left untouched by inbox scanner.
    fs::write(
        inbox.join("05_partial.json.tmp"),
        r#"{"stimulus":"in_flight"#,
    )
    .unwrap();

    let sum = ledger::process_inbox_once(
        &dir,
        &mut state,
        &params,
        &sigs,
        &profs,
        &mut seen,
        Some(&mut expect),
        Some(&bruise_cfg),
        false,
    )
    .unwrap();

    assert_eq!(
        sum.quarantined, 2,
        "corrupt + invalid uncertainty must quarantine"
    );
    assert_eq!(sum.applied_moments, 1, "valid moment must apply once");
    assert_eq!(
        sum.skipped_duplicates, 1,
        "duplicate delivery must be skipped"
    );
    assert!(inbox.join("05_partial.json.tmp").exists());
    assert!(state.validate_finite().is_ok());

    // 5. Simulated restart mid-write: corrupt primary state.json to 0 bytes ->
    //    must recover cleanly from state.json.bak without wiping felt age or tonic!
    let saved_ache = state.phasic.ache;
    state.tick(&params, 10.0, 1.0, 0.0, 1.0);
    ledger::save_snapshot(&dir, &state).unwrap(); // populates .bak from prior save
    fs::write(dir.join("state.json"), "").unwrap(); // simulated power-loss truncation

    let recovered = ledger::load_snapshot(&dir).expect("must recover from .bak");
    assert!(recovered.phasic.ache > 0.0 && (recovered.phasic.ache - saved_ache).abs() < 0.05);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn end_to_end_expect_bruise_query_and_dream_pipeline() {
    let dir = temp_dir("e2e");
    let inbox = dir.join("inbox");
    let ob = dir.join("outbox");
    fs::create_dir_all(&inbox).unwrap();

    let (params, _) = Params::load_checked(&crate_dir());
    let sigs = signatures::load_signatures(&crate_dir());
    let profs = profiles::load_profiles(&crate_dir());
    let mut state = HeartState::new(&params);
    let mut seen = HashSet::new();
    let mut expect = ExpectModel::default();
    let bruise_cfg = BruiseConfig::default();

    // Send a wounding high-surprise moment, then a shorthand moment without `surprise`
    // so the Expectation Engine fills `surprise` and tags `surprise_source: "expect_v1"`.
    fs::write(
        inbox.join("01_wound.json"),
        r#"{"ts":500.0,"source":"words","stimulus":"cold_sentence","why":"dismissed","uncertainty":0.1,"surprise":0.85,"pushes":{"cold":0.6,"valence":-0.5}}"#,
    )
    .unwrap();
    fs::write(
        inbox.join("02_no_surprise.json"),
        r#"{"ts":530.0,"stimulus":"drop_denied_twice"}"#,
    )
    .unwrap();

    let sum = ledger::process_inbox_once(
        &dir,
        &mut state,
        &params,
        &sigs,
        &profs,
        &mut seen,
        Some(&mut expect),
        Some(&bruise_cfg),
        false,
    )
    .unwrap();
    assert_eq!(sum.applied_moments, 2);

    // Bruise formed from wound.
    let br = bruises::load_bruises(&dir);
    assert_eq!(br.len(), 1);
    assert_eq!(br[0].pattern, "cold_sentence");

    // Expectation model observed both stimuli.
    let rebuilt = ExpectModel::rebuild_from_ledger(&dir).unwrap();
    assert_eq!(rebuilt.total_events, 2);

    // SQLite read-only query layer builds cleanly over live JSONL without modifying it.
    #[cfg(feature = "sqlite")]
    {
        let db = dir.join("query-cache").join("heart.db");
        let stats = query::build_query_db(&dir, &db).unwrap();
        assert_eq!(stats.moments, 2);
        let why = query::query_why_chain(&db, 10).unwrap();
        assert_eq!(why.len(), 2);
    }

    // Dream generator emits imagined high-uncertainty self moments to outbox/.
    let dreams = dream::generate_dreams(&dir, &state, &DreamConfig::default());
    assert_eq!(dreams.len(), 3);
    let mut bytes = Vec::new();
    for d in &dreams {
        bytes.extend_from_slice(serde_json::to_string(d).unwrap().as_bytes());
        bytes.push(b'\n');
    }
    let (mpath, manifest) = outbox::write_batch(
        &ob,
        "erza-heart-dream",
        "night",
        vec![(
            "dreams.jsonl".into(),
            "dream_jsonl".into(),
            bytes,
            Some(dreams.len()),
            true,
        )],
        None,
    )
    .unwrap();
    assert!(mpath.exists());
    assert_eq!(manifest.files[0].record_count, Some(3));

    let _ = fs::remove_dir_all(&dir);
}
