//! Stress, performance benchmark, parity proof, and adversarial regression tests.
//! Run with: `cargo test --release --test stress_bench -- --nocapture`

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use erza_heart::bruises::BruiseConfig;
use erza_heart::dials::{Dials, NAMES};
use erza_heart::expect::ExpectModel;
use erza_heart::ledger::{self, DaemonLock};
use erza_heart::moment::Moment;
use erza_heart::profiles::{self, Profile};
#[cfg(feature = "sqlite")]
use erza_heart::query;
use erza_heart::signatures;
use erza_heart::state::{HeartState, Params};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("erza_v2_stress_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// Brute-force reference cosine recognizer (original algorithm) to prove our
/// optimized stack-tracked recognizer has ZERO quality loss.
fn naive_recognise_in(
    set: &[Profile],
    now: &Dials,
    source: Option<&str>,
    dilation: Option<f64>,
) -> (Vec<(String, f64)>, f64) {
    let mut scored: Vec<(String, f64)> = set
        .iter()
        .filter(|prof| {
            if let Some(want) = &prof.source {
                if source != Some(want.as_str()) {
                    return false;
                }
            }
            if let Some(min) = prof.min_dilation {
                match dilation {
                    Some(d) if d.is_finite() && d >= min => {}
                    _ => return false,
                }
            }
            true
        })
        .map(|prof| {
            let (mut dot, mut na, mut nb) = (0.0, 0.0, 0.0);
            for &n in &NAMES {
                let av = now.get(n);
                let bv = prof.pattern.get(n);
                dot += av * bv;
                na += av * av;
                nb += bv * bv;
            }
            let sim = if na == 0.0 || nb == 0.0 {
                0.0
            } else {
                (dot / (na.sqrt() * nb.sqrt())).max(0.0)
            };
            (prof.name.clone(), sim)
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let conf = scored.first().map(|(_, s)| *s).unwrap_or(0.0);
    if conf < 0.35 {
        return (vec![("unmapped".into(), 1.0)], conf);
    }
    let mut top: Vec<(String, f64)> = scored
        .into_iter()
        .take(3)
        .filter(|(_, s)| *s > 0.2)
        .collect();
    let sum: f64 = top.iter().map(|(_, s)| *s).sum();
    if sum > 0.0 {
        for (_, s) in &mut top {
            *s /= sum;
        }
    }
    (top, conf)
}

#[test]
fn bench_core_pulse_and_recognition_throughput() {
    let cfg = crate_dir();
    let (params, _) = Params::load_checked(&cfg);
    let profs = profiles::load_profiles(&cfg);

    let mut state = HeartState::new(&params);
    let pushes: HashMap<String, f64> = [
        ("ache".into(), 0.45),
        ("nostalgia".into(), 0.55),
        ("pull".into(), 0.30),
        ("tension".into(), 0.25),
    ]
    .into_iter()
    .collect();

    // 1. apply_push benchmark (50,000 calls)
    let t0 = Instant::now();
    for _ in 0..50_000 {
        state.apply_push(&params, &pushes, 0.85);
    }
    let push_ms = t0.elapsed().as_secs_f64() * 1000.0;

    // 2. tick benchmark with active momentum (50,000 calls of 5s)
    state.apply_push(&params, &pushes, 1.0);
    let t1 = Instant::now();
    for i in 0..50_000 {
        if i % 100 == 0 {
            state.apply_push(&params, &pushes, 0.5);
        }
        state.tick(&params, 5.0, 1.0, 0.1, 1.0);
    }
    let tick_ms = t1.elapsed().as_secs_f64() * 1000.0;

    // 3. recognise_in + CompiledProfiles::recognise_top3 benchmarks (50,000 calls across 98 profiles)
    let compiled = profiles::CompiledProfiles::from_profiles(&profs);
    let now = state.now();
    let mut checksum = 0.0f64;
    let t2 = Instant::now();
    for _ in 0..50_000 {
        let (r, c) = profiles::recognise_in(&profs, &now, Some("hand"), Some(1.4));
        checksum += c + r[0].share;
    }
    let rec_ms = t2.elapsed().as_secs_f64() * 1000.0;
    assert!(checksum > 0.0);

    let mut checksum_soa = 0.0f64;
    let t2b = Instant::now();
    for _ in 0..50_000 {
        let m = compiled.recognise_top3(&now, Some("hand"), Some(1.4));
        checksum_soa += m.confidence + m.shares[0];
    }
    let rec_soa_ms = t2b.elapsed().as_secs_f64() * 1000.0;
    assert!((checksum - checksum_soa).abs() < 1e-6);

    // 4. Batch inbox stress: 200-moment JSONL file through full inbox + bruises + expect + ledger
    let dir = temp_dir("batch200");
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox).unwrap();
    let sigs = signatures::load_signatures(&cfg);
    let mut s2 = HeartState::new(&params);
    let mut seen = HashSet::new();
    let mut expect = ExpectModel::default();
    let bcfg = BruiseConfig::default();

    let mut batch = String::new();
    for i in 0..200 {
        let stim = match i % 4 {
            0 => "motif_return_changed",
            1 => "drop_denied_twice",
            2 => "cold_sentence",
            _ => "whispered_close_vocal",
        };
        let m = Moment {
            ts: 1796830000.0 + i as f64 * 2.0,
            source: "hand".into(),
            stimulus: stim.into(),
            why: format!("stress moment {i}"),
            uncertainty: 0.15,
            surprise: if i % 4 == 2 { 0.85 } else { 0.5 },
            pushes: if i % 4 == 2 {
                [("cold".into(), 0.5), ("valence".into(), -0.4)].into_iter().collect()
            } else {
                [("ache".into(), 0.3), ("nostalgia".into(), 0.4)].into_iter().collect()
            },
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        batch.push_str(&serde_json::to_string(&m).unwrap());
        batch.push('\n');
    }
    fs::write(inbox.join("01_stress_200.jsonl"), &batch).unwrap();

    let t3 = Instant::now();
    let sum = ledger::process_inbox_once(
        &dir,
        &mut s2,
        &params,
        &sigs,
        &profs,
        &mut seen,
        Some(&mut expect),
        Some(&bcfg),
        false,
    )
    .unwrap();
    let batch_ms = t3.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(sum.applied_moments, 200);
    assert_eq!(sum.quarantined, 0);

    println!(
        "BENCH | apply_push(50k)={push_ms:.2}ms | tick(50k)={tick_ms:.2}ms | recognise(50k x 98)={rec_ms:.2}ms | recognise_soa(50k x 98)={rec_soa_ms:.2}ms | inbox_batch(200)={batch_ms:.2}ms"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn regression_exact_cosine_parity_against_naive_reference() {
    let profs = profiles::load_profiles(&crate_dir());
    let compiled = profiles::CompiledProfiles::from_profiles(&profs);
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next_f64 = || -> f64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed as f64) / (u64::MAX as f64)
    };

    for trial in 0..500 {
        let mut d = Dials::default();
        if trial > 0 {
            for (idx, &name) in NAMES.iter().enumerate() {
                let raw = next_f64();
                let val = if idx == 0 { raw * 2.0 - 1.0 } else { raw };
                if next_f64() > 0.4 {
                    d.set(name, val);
                }
            }
        }
        let src = match trial % 4 {
            0 => None,
            1 => Some("self"),
            2 => Some("ears"),
            _ => Some("hand"),
        };
        let dil = Some(1.0 + next_f64() * 0.6);

        let (fast_r, fast_c) = profiles::recognise_in(&profs, &d, src, dil);
        let soa_m = compiled.recognise_top3(&d, src, dil);
        let (ref_r, ref_c) = naive_recognise_in(&profs, &d, src, dil);

        assert!(
            (fast_c - ref_c).abs() < 1e-12 && (soa_m.confidence - ref_c).abs() < 1e-12,
            "trial {trial}: confidence drift {fast_c} / {} vs {ref_c}",
            soa_m.confidence
        );
        assert_eq!(fast_r.len(), ref_r.len(), "trial {trial}: len mismatch");
        assert_eq!(soa_m.count, ref_r.len(), "trial {trial}: soa len mismatch");
        for (slot, (a, b)) in fast_r.iter().zip(ref_r.iter()).enumerate() {
            assert_eq!(a.name, b.0, "trial {trial}: name mismatch");
            assert_eq!(soa_m.names[slot], b.0, "trial {trial}: soa name mismatch");
            assert!(
                (a.share - b.1).abs() < 1e-12 && (soa_m.shares[slot] - b.1).abs() < 1e-12,
                "trial {trial}: share drift {} / {} vs {}",
                a.share,
                soa_m.shares[slot],
                b.1
            );
        }
    }
}

#[test]
fn stress_2000_moments_batch_and_sqlite_bulk_index() {
    let cfg = crate_dir();
    let dir = temp_dir("bulk2000");
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox).unwrap();

    let (params, _) = Params::load_checked(&cfg);
    let sigs = signatures::load_signatures(&cfg);
    let profs = profiles::load_profiles(&cfg);
    let mut state = HeartState::new(&params);
    let mut seen = HashSet::new();
    let mut expect = ExpectModel::default();
    let bcfg = BruiseConfig::default();

    let mut lines = String::with_capacity(2000 * 200);
    for i in 0..2000 {
        let m = Moment {
            ts: 1796800000.0 + i as f64,
            source: if i % 3 == 0 { "ears" } else { "hand" }.into(),
            stimulus: format!("stim_{}", i % 12),
            why: format!("bulk stress {i}"),
            uncertainty: 0.15,
            surprise: ((i % 10) as f64) / 10.0,
            pushes: [
                (NAMES[i % 19].to_string(), if i % 5 == 0 { -0.3 } else { 0.35 }),
                (NAMES[(i + 7) % 19].to_string(), 0.2),
            ]
            .into_iter()
            .collect(),
            colour: None,
            texture: None,
            novelty: None,
            lastness: None,
            imagined: None,
            surprise_source: None,
        };
        lines.push_str(&serde_json::to_string(&m).unwrap());
        lines.push('\n');
    }
    fs::write(inbox.join("bulk_2000.jsonl"), &lines).unwrap();

    let t0 = Instant::now();
    let sum = ledger::process_inbox_once(
        &dir,
        &mut state,
        &params,
        &sigs,
        &profs,
        &mut seen,
        Some(&mut expect),
        Some(&bcfg),
        false,
    )
    .unwrap();
    let ingest_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(sum.applied_moments, 2000);
    assert!(state.validate_finite().is_ok());

    #[cfg(not(feature = "sqlite"))]
    println!("BULK 2000 | inbox_ingest={ingest_ms:.2}ms");

    #[cfg(feature = "sqlite")]
    {
        let db = dir.join("query-cache").join("heart.db");
        let t1 = Instant::now();
        let stats = query::build_query_db(&dir, &db).unwrap();
        let sql_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(stats.moments, 2000);
        assert_eq!(stats.transitions, 2000);
        println!("BULK 2000 | inbox_ingest={ingest_ms:.2}ms | sqlite_build={sql_ms:.2}ms");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn regression_stale_daemon_lock_reclaimed_while_live_lock_blocked() {
    let dir = temp_dir("stalelock");
    // Simulate a crash-orphaned lock file owned by an impossible dead PID.
    fs::write(dir.join("heart.lock"), "pid=9999999\n").unwrap();

    let live_lock = DaemonLock::acquire(&dir).expect("stale dead-PID lock must be reclaimed");
    // While live_lock is held by this process, a second acquire MUST fail.
    assert!(
        DaemonLock::acquire(&dir).is_err(),
        "live lock held by active PID must reject concurrent daemon"
    );
    drop(live_lock);
    assert!(!dir.join("heart.lock").exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn regression_zero_ts_inbox_retry_is_idempotent() {
    let cfg = crate_dir();
    let dir = temp_dir("zerots");
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox).unwrap();

    let (params, _) = Params::load_checked(&cfg);
    let sigs = signatures::load_signatures(&cfg);
    let profs = profiles::load_profiles(&cfg);
    let mut state = HeartState::new(&params);
    let mut seen = HashSet::new();

    let payload = r#"{"stimulus":"drop_denied_twice","surprise":0.5}"#;
    let fpath = inbox.join("retry_same.json");
    fs::write(&fpath, payload).unwrap();
    let mtime = fs::metadata(&fpath).unwrap().modified().unwrap();

    let sum1 = ledger::process_inbox_once(
        &dir,
        &mut state,
        &params,
        &sigs,
        &profs,
        &mut seen,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(sum1.applied_moments, 1);

    // Re-create the exact same file with the exact same mtime (simulating crash before unlink).
    fs::write(&fpath, payload).unwrap();
    let file = fs::OpenOptions::new().write(true).open(&fpath).unwrap();
    let _ = file.set_modified(mtime);

    let sum2 = ledger::process_inbox_once(
        &dir,
        &mut state,
        &params,
        &sigs,
        &profs,
        &mut seen,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(sum2.applied_moments, 0);
    assert_eq!(sum2.skipped_duplicates, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stress_adversarial_extreme_inputs_never_panic_or_poison() {
    let params = Params::default();
    let mut s = HeartState::new(&params);

    for i in 0..1000 {
        let val = match i % 7 {
            0 => f64::NAN,
            1 => f64::INFINITY,
            2 => f64::NEG_INFINITY,
            3 => 1e300,
            4 => -1e300,
            5 => 0.999,
            _ => -0.999,
        };
        let mut p = HashMap::new();
        p.insert(NAMES[i % 19].to_string(), val);
        p.insert("unknown_garbage_dial".into(), 0.99);
        s.apply_push(&params, &p, if i % 11 == 0 { f64::NAN } else { 1.5 });

        let dt = match i % 5 {
            0 => -50.0,
            1 => f64::NAN,
            2 => f64::INFINITY,
            3 => 1e8,
            _ => 5.0,
        };
        s.tick(&params, dt, f64::NAN, f64::INFINITY, f64::NEG_INFINITY);
        assert!(s.validate_finite().is_ok(), "state poisoned on iter {i}");
    }
}

/// Regression test for Bug #2: song-relative `.jsonl` streams (0.0, 60.0, 120.0)
/// anchor monotonically to file mtime without mixing epoch + relative ts, and
/// tick naturally across inter-moment gaps instead of slamming at dt = 0.
#[test]
fn regression_relative_jsonl_batch_anchors_monotonically_and_ticks_between_moments() {
    let cfg = crate_dir();
    let dir = temp_dir("rel_jsonl");
    let inbox = dir.join("inbox");
    fs::create_dir_all(&inbox).unwrap();

    let (params, _) = Params::load_checked(&cfg);
    let sigs = signatures::load_signatures(&cfg);
    let profs = profiles::load_profiles(&cfg);
    let mut state = HeartState::new(&params);
    let mut seen = HashSet::new();

    let song = concat!(
        r#"{"ts":0.0,"source":"ears","stimulus":"dynamic_swell","why":"intro","uncertainty":0.1,"surprise":0.5,"pushes":{"euphoria":0.8}}"#,
        "\n",
        r#"{"ts":60.0,"source":"ears","stimulus":"chord_change","why":"verse","uncertainty":0.2,"surprise":0.4,"pushes":{"calm":0.1}}"#,
        "\n",
        r#"{"ts":120.0,"source":"ears","stimulus":"song_outro_ending","why":"outro","uncertainty":0.15,"surprise":0.3,"pushes":{"calm":0.2}}"#,
        "\n"
    );
    fs::write(inbox.join("01_ears_song.jsonl"), song).unwrap();

    let sum = ledger::process_inbox_once(
        &dir,
        &mut state,
        &params,
        &sigs,
        &profs,
        &mut seen,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(sum.applied_moments, 3);

    // Check wall time breathed across the 120s song and fast euphoria decayed naturally.
    assert!(
        (state.wall_age_s - 120.0).abs() < 1e-6,
        "expected 120s elapsed inside relative song batch, got {}",
        state.wall_age_s
    );
    assert!(
        state.phasic.euphoria < 0.55,
        "euphoria should decay across 120s instead of piling at dt=0 (got {})",
        state.phasic.euphoria
    );

    // Verify all persisted ledger timestamps are strictly monotonic Unix epoch values spaced by 60s.
    let ledger_text = fs::read_to_string(dir.join("ledger.jsonl")).unwrap();
    let ts_list: Vec<f64> = ledger_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Moment>(l).unwrap().ts)
        .collect();
    assert_eq!(ts_list.len(), 3);
    assert!(ts_list[0] > 1_000_000_000.0);
    assert!(((ts_list[1] - ts_list[0]) - 60.0).abs() < 1e-6);
    assert!(((ts_list[2] - ts_list[1]) - 60.0).abs() < 1e-6);

    let _ = fs::remove_dir_all(&dir);
}
