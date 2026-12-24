//! Full GPU-accelerated ONNX Runtime (`ort` 2.0.0-rc.15 `load-dynamic` + CUDA EP)
//! inference stack for `erza-ears` (local workstation ONLY — never runs on VM).
//!
//! Engines implemented:
//! 1. `htdemucs_ft` 4-bag FP32 ensemble (`drums`, `bass`, `other`, `vocals`) +
//!    single-model `htdemucs.onnx` fallback.
//! 2. `BS-RoFormer 4-stem` (`bs_roformer_4stem_rhythm_fp16.onnx`, host-STFT).
//! 3. `BS-RoFormer ViperX ep_317` (`bs_roformer_ep317.onnx`, vocal specialist).
//! 4. `Mel-Band RoFormer` (`mel-roformer.fp16.onnx`, Kimberley Jensen vocal specialist).
//! 5. Per-stem head-to-head bleed & clarity comparator -> Hybrid winning `Stems4`.
//! 6. `Basic Pitch` (`basic_pitch.onnx`) polyphonic MIDI note extraction.
//! 7. `All-In-One` (`allin1.onnx` / `allin1_fold0.onnx`) structural segmentation & beats.

use crate::decode;
use crate::dsp::SectionSpan;
use crate::stft::{
    ROFORMER_BINS, ROFORMER_FRAMES, ROFORMER_SEG_SAMPLES, StftEngine, compute_allin1_log_spec,
};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::time::Instant;

const DEMUCS_SEG: usize = 343_980; // 7.8 s @ 44.1 kHz
const BP_SR: usize = 22_050;
const BP_WINDOW: usize = 43_844;
const BP_OVERLAP_SAMPLES: usize = 30 * 256; // 7,680 samples (30 frames @ 256 hop)
const BP_HOP_SAMPLES: usize = 256;
const BP_FRAMES: usize = 172;
const BP_BINS: usize = 88;

pub const ALLIN1_LABELS: [&str; 10] = [
    "start", "end", "intro", "outro", "break", "bridge", "inst", "solo", "verse", "chorus",
];

#[derive(Debug, Clone)]
pub struct Stems4 {
    pub drums: [Vec<f32>; 2],
    pub bass: [Vec<f32>; 2],
    pub other: [Vec<f32>; 2],
    pub vocals: [Vec<f32>; 2],
}

impl Stems4 {
    pub fn mono(stereo: &[Vec<f32>; 2]) -> Vec<f32> {
        stereo[0]
            .iter()
            .zip(stereo[1].iter())
            .map(|(&l, &r)| 0.5 * (l + r))
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteEvent {
    pub start_s: f64,
    pub end_s: f64,
    pub midi: u8,
    pub confidence: f64,
}

#[derive(Debug, Clone)]
pub struct AllIn1Output {
    pub sections: Vec<SectionSpan>,
    pub beats_s: Vec<f64>,
    #[allow(dead_code)]
    pub downbeats_s: Vec<f64>,
    pub model_used: String,
    pub elapsed_s: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StemScoreCard {
    pub engine: String,
    pub stem: String,
    pub active_rms_db: f64,
    pub silence_floor_db: f64,
    pub bleed_rejection_db: f64,
    pub clarity_metric: f64,
    pub cross_leak_corr: f64,
    pub composite_score: f64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineTiming {
    pub engine: String,
    pub elapsed_s: f64,
    pub recon_snr_db: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeadToHeadReport {
    pub provider: String,
    pub timings: Vec<EngineTiming>,
    pub cards: Vec<StemScoreCard>,
    pub winners: Vec<(String, String)>, // (stem, winning_engine)
}

#[derive(Debug, Clone, Default)]
pub struct ModelPaths {
    pub ort_lib: Option<PathBuf>,
    pub cuda_dir: Option<PathBuf>,
    pub htdemucs_single: Option<PathBuf>,
    pub htdemucs_ft_dir: Option<PathBuf>,
    pub bs_roformer_4stem: Option<PathBuf>,
    pub bs_roformer_vocals: Option<PathBuf>,
    pub mel_roformer_vocals: Option<PathBuf>,
    pub basic_pitch: Option<PathBuf>,
    pub allin1: Option<PathBuf>,
    pub allin1_fallback: Option<PathBuf>,
    pub whisper_dir: Option<PathBuf>,
}

impl ModelPaths {
    pub fn from_models_dir(dir: &Path) -> Self {
        let pick = |rel: &str| {
            let p = dir.join(rel);
            if p.is_file() { Some(p) } else { None }
        };
        let ort_lib = pick("ort-cuda/onnxruntime.dll").or_else(|| pick("onnxruntime.dll"));
        let has_ft_any = dir.join("htdemucs_ft_other.onnx").is_file();
        let wdir = dir.join("whisper");
        let whisper_dir = if wdir.join("encoder.onnx").is_file()
            && wdir.join("decoder.onnx").is_file()
            && wdir.join("vocab.json").is_file()
        {
            Some(wdir)
        } else {
            None
        };
        let cuda_dir = auto_find_cuda_dir();
        ModelPaths {
            ort_lib,
            cuda_dir,
            htdemucs_single: pick("htdemucs.onnx"),
            htdemucs_ft_dir: if has_ft_any {
                Some(dir.to_path_buf())
            } else {
                None
            },
            bs_roformer_4stem: pick("bs_roformer_4stem_rhythm_fp16.onnx"),
            bs_roformer_vocals: pick("bs_roformer_ep317.onnx"),
            mel_roformer_vocals: pick("mel-roformer.fp16.onnx"),
            basic_pitch: pick("basic_pitch.onnx"),
            allin1: pick("allin1.onnx"),
            allin1_fallback: pick("allin1_fold0.onnx"),
            whisper_dir,
        }
    }

    pub fn any_model(&self) -> bool {
        self.htdemucs_single.is_some()
            || self.htdemucs_ft_dir.is_some()
            || self.bs_roformer_4stem.is_some()
            || self.bs_roformer_vocals.is_some()
            || self.mel_roformer_vocals.is_some()
            || self.basic_pitch.is_some()
            || self.allin1.is_some()
            || self.allin1_fallback.is_some()
            || self.whisper_dir.is_some()
    }
}

fn auto_find_cuda_dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ERZA_CUDA_DIR") {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            return Some(pb);
        }
    }
    if let Ok(cuda_path) = std::env::var("CUDA_PATH") {
        let pb = PathBuf::from(cuda_path).join("bin");
        if pb.join("cublas64_12.dll").is_file() {
            return Some(pb);
        }
    }
    let candidates = [
        r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.4\bin",
        r"C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.6\bin",
    ];
    for c in candidates {
        let pb = PathBuf::from(c);
        if pb.join("cublas64_12.dll").is_file() {
            return Some(pb);
        }
    }
    None
}

#[cfg(windows)]
fn register_windows_dll_dirs(dirs: &[PathBuf]) {
    use std::os::windows::ffi::OsStrExt;
    const LOAD_LIBRARY_SEARCH_DEFAULT_DIRS: u32 = 0x0000_1000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
        fn AddDllDirectory(new_directory: *const u16) -> *mut std::ffi::c_void;
    }
    // SAFETY: `SetDefaultDllDirectories` and `AddDllDirectory` are thread-safe
    // Win32 loader APIs accepting a NUL-terminated UTF-16 directory path.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        for dir in dirs {
            let wide: Vec<u16> = dir
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let _ = AddDllDirectory(wide.as_ptr());
        }
    }
}

pub struct OrtContext {
    pub env: Environment,
    pub use_cuda: bool,
    pub provider_label: String,
    pub cpu_threads: usize,
}

impl OrtContext {
    pub fn init(ort_lib: Option<&Path>, cuda_dir: Option<&Path>) -> Result<Self, String> {
        let lib_path = ort_lib
            .map(PathBuf::from)
            .or_else(|| std::env::var("ORT_DYLIB_PATH").ok().map(PathBuf::from))
            .ok_or_else(|| "no ORT library path (--ort-lib or ORT_DYLIB_PATH)".to_string())?;

        if !lib_path.is_file() {
            return Err(format!(
                "ORT library '{}' does not exist",
                lib_path.display()
            ));
        }
        let abs_lib = std::path::absolute(&lib_path).unwrap_or(lib_path);

        // On Windows, register `abs_lib`'s parent and `cuda_dir` via Win32
        // `AddDllDirectory` so `onnxruntime_providers_cuda.dll` resolves CUDA 12 /
        // cuDNN 9 DLLs without mutating process-global `PATH`. On Unix,
        // `ort::init_from(&abs_lib)` loads the explicit library path directly.
        #[cfg(windows)]
        {
            let mut dll_dirs: Vec<PathBuf> = Vec::new();
            if let Some(parent) = abs_lib.parent() {
                dll_dirs.push(parent.to_path_buf());
            }
            if let Some(cdir) = cuda_dir.filter(|p| p.is_dir()) {
                dll_dirs.push(cdir.to_path_buf());
            }
            if !dll_dirs.is_empty() {
                register_windows_dll_dirs(&dll_dirs);
            }
        }
        #[cfg(not(windows))]
        let _ = cuda_dir;

        // CRITICAL: Call `ort::init_from(&abs_lib)` BEFORE any other `ort::*` call
        // so `ort` binds our staged CUDA-enabled DLL instead of System32/onnxruntime.dll.
        let builder = ort::init_from(&abs_lib)
            .map_err(|e| format!("ort::init_from('{}') failed: {e}", abs_lib.display()))?;
        let env = builder
            .with_name("erza-ears")
            .build()
            .map_err(|e| format!("ort env build failed: {e}"))?;

        let cpu_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);

        let has_cuda_provider_dll = abs_lib
            .parent()
            .map(|p| {
                p.join("onnxruntime_providers_cuda.dll").is_file()
                    || p.join("libonnxruntime_providers_cuda.so").is_file()
            })
            .unwrap_or(false);
        let use_cuda = has_cuda_provider_dll;
        let provider_label = if use_cuda {
            format!("CUDA GPU + {cpu_threads}-thread CPU fallback")
        } else {
            format!("CPU ({cpu_threads} threads)")
        };

        Ok(OrtContext {
            env,
            use_cuda,
            provider_label,
            cpu_threads,
        })
    }

    pub fn load_session(&self, model_path: &Path) -> Result<(Session, &'static str), String> {
        self.load_session_with_mode(model_path, false)
    }

    pub fn load_session_with_mode(
        &self,
        model_path: &Path,
        force_cpu: bool,
    ) -> Result<(Session, &'static str), String> {
        if self.use_cuda && !force_cpu {
            let cuda_res: Result<Session, String> = (|| {
                let b = Session::builder(&self.env).map_err(|e| e.to_string())?;
                // Prevent WDDM PCIe VRAM spilling & BFC arena fragmentation on 12 GB CUDA GPU:
                // - SameAsRequested stops power-of-two arena doubling past 12 GB
                // - with_memory_pattern(false) stops chunk-2 double-allocation OOM in RoFormer attention
                // - Heuristic + max_workspace(false) avoids multi-GB exhaustive cuDNN scratch
                let cuda_ep = ort::ep::CUDA::default()
                    .with_arena_extend_strategy(ort::ep::ArenaExtendStrategy::SameAsRequested)
                    .with_conv_algorithm_search(ort::ep::cuda::ConvAlgorithmSearch::Heuristic)
                    .with_conv_max_workspace(false)
                    .with_memory_limit(10_800_000_000)
                    .build()
                    .error_on_failure();
                let b = b
                    .with_execution_providers([cuda_ep])
                    .map_err(|e| e.to_string())?;
                let b = b.with_memory_pattern(false).map_err(|e| e.to_string())?;
                let mut b = b
                    .with_intra_threads(self.cpu_threads)
                    .map_err(|e| e.to_string())?;
                b.commit_from_file(model_path).map_err(|e| e.to_string())
            })();
            match cuda_res {
                Ok(sess) => return Ok((sess, "CUDAExecutionProvider")),
                Err(e) => eprintln!(
                    "ears-onnx: CUDA EP unavailable for '{}' ({e}); falling back to CPUExecutionProvider",
                    model_path.display()
                ),
            }
        }
        let b = Session::builder(&self.env).map_err(|e| format!("session builder: {e}"))?;
        let b = b
            .with_memory_pattern(false)
            .map_err(|e| format!("mem pattern: {e}"))?;
        let mut b = b
            .with_intra_threads(self.cpu_threads)
            .map_err(|e| format!("intra threads: {e}"))?;
        let sess = b
            .commit_from_file(model_path)
            .map_err(|e| format!("load ONNX '{}': {e}", model_path.display()))?;
        Ok((sess, "CPUExecutionProvider"))
    }
}

/// Probe helper preserved for unit regression test compatibility.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct StemHint {
    pub has_htdemucs: bool,
    pub has_basic_pitch: bool,
    pub mode_label: String,
    pub notes: Vec<String>,
}

#[allow(dead_code)]
pub fn probe_onnx_models(
    htdemucs_path: Option<&Path>,
    basic_pitch_path: Option<&Path>,
    ort_lib_path: Option<&Path>,
) -> StemHint {
    let mut notes = Vec::new();
    let htd_present = htdemucs_path.map(|p| p.is_file()).unwrap_or(false);
    let bp_present = basic_pitch_path.map(|p| p.is_file()).unwrap_or(false);
    if !htd_present && !bp_present {
        notes.push("No ONNX model files supplied; running in pure-DSP mode.".into());
        return StemHint {
            has_htdemucs: false,
            has_basic_pitch: false,
            mode_label: "pure-dsp".into(),
            notes,
        };
    }
    let ctx = match OrtContext::init(ort_lib_path, None) {
        Ok(c) => c,
        Err(e) => {
            notes.push(format!("{e}; falling back to pure-DSP."));
            return StemHint {
                has_htdemucs: false,
                has_basic_pitch: false,
                mode_label: "pure-dsp-fallback".into(),
                notes,
            };
        }
    };
    let mut ok_htd = false;
    let mut ok_bp = false;
    if let Some(p) = htdemucs_path.filter(|p| p.is_file()) {
        if ctx.load_session(p).is_ok() {
            ok_htd = true;
        }
    }
    if let Some(p) = basic_pitch_path.filter(|p| p.is_file()) {
        if ctx.load_session(p).is_ok() {
            ok_bp = true;
        }
    }
    let mode_label = match (ok_htd, ok_bp) {
        (true, true) => "onnx-htdemucs+basic_pitch+dsp".into(),
        (true, false) => "onnx-htdemucs+dsp".into(),
        (false, true) => "onnx-basic_pitch+dsp".into(),
        (false, false) => "pure-dsp-fallback".into(),
    };
    StemHint {
        has_htdemucs: ok_htd,
        has_basic_pitch: ok_bp,
        mode_label,
        notes,
    }
}

fn make_demucs_window(seg: usize) -> Vec<f32> {
    let trans = seg / 4;
    let mut w = vec![1.0f32; seg];
    for i in 0..trans {
        let f = i as f32 / (trans.saturating_sub(1).max(1)) as f32;
        w[i] = f;
        w[seg - 1 - i] = f;
    }
    w
}

/// Run the full 4-bag `htdemucs_ft` FP32 ensemble (one specialist per stem,
/// exact one-hot bag routing matching Meta's `htdemucs_ft.yaml`).
pub fn run_htdemucs_ft(
    ctx: &OrtContext,
    models_dir: &Path,
    mix: &[Vec<f32>; 2],
) -> Result<(Stems4, f64, &'static str), String> {
    let t0 = Instant::now();
    let total = mix[0].len().min(mix[1].len());
    let overlap = DEMUCS_SEG / 4;
    let stride = DEMUCS_SEG - overlap;
    let n_chunks = ((total + stride - 1) / stride).max(1);
    let win = make_demucs_window(DEMUCS_SEG);

    let files = [
        ("drums", 0usize, models_dir.join("htdemucs_ft_drums.onnx")),
        ("bass", 1usize, models_dir.join("htdemucs_ft_bass.onnx")),
        ("other", 2usize, models_dir.join("htdemucs_ft_other.onnx")),
        ("vocals", 3usize, models_dir.join("htdemucs_ft_vocals.onnx")),
    ];

    let mut out_stems = [
        [vec![0.0f32; total], vec![0.0f32; total]],
        [vec![0.0f32; total], vec![0.0f32; total]],
        [vec![0.0f32; total], vec![0.0f32; total]],
        [vec![0.0f32; total], vec![0.0f32; total]],
    ];
    let mut used_ep = "CPUExecutionProvider";

    // Run each specialist cleanly one at a time on GPU (keeps peak VRAM < 2 GB
    // on CUDA GPU 12 GB while saturating CUDA cores across all chunks).
    for (stem_name, row_idx, path) in &files {
        let st = Instant::now();
        let (mut sess, ep) = ctx.load_session(path)?;
        used_ep = ep;
        let mut weight = vec![0.0f32; total];
        for c in 0..n_chunks {
            let start = c * stride;
            let end = (start + DEMUCS_SEG).min(total);
            let clen = end - start;
            let mut input_buf = vec![0.0f32; 2 * DEMUCS_SEG];
            input_buf[..clen].copy_from_slice(&mix[0][start..end]);
            input_buf[DEMUCS_SEG..DEMUCS_SEG + clen].copy_from_slice(&mix[1][start..end]);

            let tensor = Tensor::<f32>::from_array(([1usize, 2, DEMUCS_SEG], input_buf))
                .map_err(|e| format!("htdemucs_ft tensor: {e}"))?;
            let outputs = sess
                .run(ort::inputs!["mix" => tensor])
                .map_err(|e| format!("htdemucs_ft {stem_name} chunk {c}: {e}"))?;
            let (_, data) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| format!("htdemucs_ft extract: {e}"))?;

            // Output layout: [1, 4, 2, 343980]; pick specialist `row_idx`.
            let row_base = row_idx * 2 * DEMUCS_SEG;
            let l_base = row_base;
            let r_base = row_base + DEMUCS_SEG;
            for i in 0..clen {
                let w = win[i];
                out_stems[*row_idx][0][start + i] += data[l_base + i] * w;
                out_stems[*row_idx][1][start + i] += data[r_base + i] * w;
                weight[start + i] += w;
            }
        }
        for i in 0..total {
            let w = weight[i].max(1e-8);
            out_stems[*row_idx][0][i] /= w;
            out_stems[*row_idx][1][i] /= w;
        }
        eprintln!(
            "ears-onnx: htdemucs_ft_{stem_name} done in {:.2}s ({n_chunks} chunks on {ep})",
            st.elapsed().as_secs_f64()
        );
    }

    let [drums, bass, other, vocals] = out_stems;
    Ok((
        Stems4 {
            drums,
            bass,
            other,
            vocals,
        },
        t0.elapsed().as_secs_f64(),
        used_ep,
    ))
}

/// Fast production hybrid mode (after Step 13 head-to-head proved winners):
/// runs ONLY `bs_roformer_4stem` (winning vocals, drums, bass) + `htdemucs_ft_other`
/// (winning harmony/synths stem) — ~80s total on CUDA GPU instead of 280s!
pub fn run_hybrid_winners(
    ctx: &OrtContext,
    paths: &ModelPaths,
    mix: &[Vec<f32>; 2],
) -> Result<(Stems4, String), String> {
    let bs4 = paths
        .bs_roformer_4stem
        .as_deref()
        .ok_or_else(|| "missing bs_roformer_4stem_rhythm_fp16.onnx".to_string())?;
    let (mut stems, bs_s, bs_ep) = run_bs_roformer_4stem(ctx, bs4, mix, false)?;

    let mut other_label = "bs_roformer_4stem".to_string();
    if let Some(ft_dir) = &paths.htdemucs_ft_dir {
        let other_path = ft_dir.join("htdemucs_ft_other.onnx");
        if other_path.is_file() {
            let st = Instant::now();
            let total = mix[0].len().min(mix[1].len());
            let overlap = DEMUCS_SEG / 4;
            let stride = DEMUCS_SEG - overlap;
            let n_chunks = ((total + stride - 1) / stride).max(1);
            let win = make_demucs_window(DEMUCS_SEG);
            let (mut sess, ep) = ctx.load_session(&other_path)?;
            let mut out = [vec![0.0f32; total], vec![0.0f32; total]];
            let mut weight = vec![0.0f32; total];
            let row_idx = 2usize; // other
            for c in 0..n_chunks {
                let start = c * stride;
                let end = (start + DEMUCS_SEG).min(total);
                let clen = end - start;
                let mut input_buf = vec![0.0f32; 2 * DEMUCS_SEG];
                input_buf[..clen].copy_from_slice(&mix[0][start..end]);
                input_buf[DEMUCS_SEG..DEMUCS_SEG + clen].copy_from_slice(&mix[1][start..end]);
                let tensor = Tensor::<f32>::from_array(([1usize, 2, DEMUCS_SEG], input_buf))
                    .map_err(|e| format!("htdemucs_ft_other tensor: {e}"))?;
                let outputs = sess
                    .run(ort::inputs!["mix" => tensor])
                    .map_err(|e| format!("htdemucs_ft_other chunk {c}: {e}"))?;
                let (_, data) = outputs[0]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("htdemucs_ft_other extract: {e}"))?;
                let row_base = row_idx * 2 * DEMUCS_SEG;
                for i in 0..clen {
                    let w = win[i];
                    out[0][start + i] += data[row_base + i] * w;
                    out[1][start + i] += data[row_base + DEMUCS_SEG + i] * w;
                    weight[start + i] += w;
                }
            }
            for i in 0..total {
                let w = weight[i].max(1e-8);
                out[0][i] /= w;
                out[1][i] /= w;
            }
            let ot_s = st.elapsed().as_secs_f64();
            eprintln!(
                "ears-onnx: htdemucs_ft_other done in {ot_s:.2}s ({n_chunks} chunks on {ep})"
            );
            stems.other = out;
            other_label = format!("htdemucs_ft({ot_s:.1}s)");
        }
    }

    Ok((
        stems,
        format!(
            "hybrid-fast(vocals+drums+bass=bs_roformer_4stem[{bs_s:.1}s,{bs_ep}],other={other_label})"
        ),
    ))
}

/// Build the 0.8 s fade overlap window for 8 s RoFormer segments (matching MSST `demix`).
fn make_roformer_window(seg: usize) -> Vec<f32> {
    let fade = seg / 10; // 0.8 s fade at 44.1 kHz
    let mut w = vec![1.0f32; seg];
    for i in 0..fade {
        let f = i as f32 / (fade.saturating_sub(1).max(1)) as f32;
        w[i] = f;
        w[seg - 1 - i] = f;
    }
    w
}

/// Reflect-pad stereo audio by `pad` samples on both ends (MSST `demix` boundary hygiene).
fn reflect_pad_stereo(mix: &[Vec<f32>; 2], pad: usize) -> [Vec<f32>; 2] {
    let n = mix[0].len().min(mix[1].len());
    let mut out = [vec![0.0f32; n + 2 * pad], vec![0.0f32; n + 2 * pad]];
    for ch in 0..2 {
        if n > 1 {
            let period = 2 * (n as isize - 1);
            for i in 0..pad {
                let mut idx = (pad as isize - i as isize).rem_euclid(period);
                if idx >= n as isize {
                    idx = period - idx;
                }
                out[ch][i] = mix[ch][idx as usize];
            }
            out[ch][pad..pad + n].copy_from_slice(&mix[ch][..n]);
            for i in 0..pad {
                let mut idx = ((n as isize - 2) - i as isize).rem_euclid(period);
                if idx >= n as isize {
                    idx = period - idx;
                }
                out[ch][pad + n + i] = mix[ch][idx as usize];
            }
        }
    }
    out
}

/// Run `BS-RoFormer 4-stem` (`bs_roformer_4stem_rhythm_fp16.onnx`):
/// Inputs: `spec_real`, `spec_imag [1, 2, 1025, 801]`
/// Outputs: `out_spec_real`, `out_spec_imag [1, 4, 2, 1025, 801]` (`[drums, bass, other, vocals]`).
pub fn run_bs_roformer_4stem(
    ctx: &OrtContext,
    model_path: &Path,
    mix: &[Vec<f32>; 2],
    force_cpu: bool,
) -> Result<(Stems4, f64, &'static str), String> {
    let t0 = Instant::now();
    let (mut sess, ep) = ctx.load_session_with_mode(model_path, force_cpu)?;
    let stft = StftEngine::new();

    let total = mix[0].len().min(mix[1].len());
    let pad = ROFORMER_SEG_SAMPLES / 4; // 2.0 s reflect border
    let padded = reflect_pad_stereo(mix, pad);
    let plen = padded[0].len();

    let stride = (ROFORMER_SEG_SAMPLES * 3) / 4; // 6.0 s stride (2.0 s overlap > 0.8 s fade)
    let n_chunks = ((plen + stride - 1) / stride).max(1);
    let win = make_roformer_window(ROFORMER_SEG_SAMPLES);

    let mut acc = [
        [vec![0.0f32; plen], vec![0.0f32; plen]],
        [vec![0.0f32; plen], vec![0.0f32; plen]],
        [vec![0.0f32; plen], vec![0.0f32; plen]],
        [vec![0.0f32; plen], vec![0.0f32; plen]],
    ];
    let mut weight = vec![0.0f32; plen];
    let plane = ROFORMER_BINS * ROFORMER_FRAMES;

    for c in 0..n_chunks {
        let start = c * stride;
        let end = (start + ROFORMER_SEG_SAMPLES).min(plen);
        let clen = end - start;
        let mut seg_l = vec![0.0f32; ROFORMER_SEG_SAMPLES];
        let mut seg_r = vec![0.0f32; ROFORMER_SEG_SAMPLES];
        seg_l[..clen].copy_from_slice(&padded[0][start..end]);
        seg_r[..clen].copy_from_slice(&padded[1][start..end]);

        let (re_l, im_l) = stft.stft_segment(&seg_l);
        let (re_r, im_r) = stft.stft_segment(&seg_r);

        let mut spec_re = Vec::with_capacity(2 * plane);
        spec_re.extend_from_slice(&re_l);
        spec_re.extend_from_slice(&re_r);
        let mut spec_im = Vec::with_capacity(2 * plane);
        spec_im.extend_from_slice(&im_l);
        spec_im.extend_from_slice(&im_r);

        let t_re =
            Tensor::<f32>::from_array(([1usize, 2, ROFORMER_BINS, ROFORMER_FRAMES], spec_re))
                .map_err(|e| format!("bs4 t_re: {e}"))?;
        let t_im =
            Tensor::<f32>::from_array(([1usize, 2, ROFORMER_BINS, ROFORMER_FRAMES], spec_im))
                .map_err(|e| format!("bs4 t_im: {e}"))?;

        let outputs = sess
            .run(ort::inputs!["spec_real" => t_re, "spec_imag" => t_im])
            .map_err(|e| format!("bs_roformer_4stem chunk {c}: {e}"))?;
        let (_, out_re) = outputs["out_spec_real"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("bs4 extract re: {e}"))?;
        let (_, out_im) = outputs["out_spec_imag"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("bs4 extract im: {e}"))?;

        for s in 0..4 {
            for ch in 0..2 {
                let off = (s * 2 + ch) * plane;
                let wav = stft.istft_segment(
                    &out_re[off..off + plane],
                    &out_im[off..off + plane],
                    ROFORMER_FRAMES,
                    ROFORMER_SEG_SAMPLES,
                );
                for i in 0..clen {
                    acc[s][ch][start + i] += wav[i] * win[i];
                }
            }
        }
        for i in 0..clen {
            weight[start + i] += win[i];
        }
        if c == 0 || (c + 1) % 10 == 0 || c + 1 == n_chunks {
            eprintln!(
                "ears-onnx: bs_roformer_4stem chunk {}/{n_chunks} ({:.1}s elapsed)",
                c + 1,
                t0.elapsed().as_secs_f64()
            );
        }
    }
    drop(sess);

    let mut out_stems = [
        [vec![0.0f32; total], vec![0.0f32; total]],
        [vec![0.0f32; total], vec![0.0f32; total]],
        [vec![0.0f32; total], vec![0.0f32; total]],
        [vec![0.0f32; total], vec![0.0f32; total]],
    ];
    for i in 0..total {
        let w = weight[pad + i].max(1e-8);
        for s in 0..4 {
            out_stems[s][0][i] = acc[s][0][pad + i] / w;
            out_stems[s][1][i] = acc[s][1][pad + i] / w;
        }
    }

    let elapsed = t0.elapsed().as_secs_f64();
    eprintln!("ears-onnx: bs_roformer_4stem done in {elapsed:.2}s ({n_chunks} chunks on {ep})");
    let [drums, bass, other, vocals] = out_stems;
    Ok((
        Stems4 {
            drums,
            bass,
            other,
            vocals,
        },
        elapsed,
        ep,
    ))
}

/// Run `BS-RoFormer ViperX ep_317` (`bs_roformer_ep317.onnx` — vocal specialist):
/// Input: `input [1, 801, 4100]` (`frame * 4100 + bin * 4 + ch * 2 + ri`)
/// Output: `output [1, 1, 2050, 801, 2]` (complex mask at `((bin*2 + ch)*801 + frame)*2 + ri`).
pub fn run_bs_roformer_viperx_vocals(
    ctx: &OrtContext,
    model_path: &Path,
    mix: &[Vec<f32>; 2],
    force_cpu: bool,
) -> Result<([Vec<f32>; 2], f64, &'static str), String> {
    let t0 = Instant::now();
    let (mut sess, ep) = ctx.load_session_with_mode(model_path, force_cpu)?;
    let stft = StftEngine::new();

    let total = mix[0].len().min(mix[1].len());
    let pad = ROFORMER_SEG_SAMPLES / 4;
    let padded = reflect_pad_stereo(mix, pad);
    let plen = padded[0].len();
    let stride = (ROFORMER_SEG_SAMPLES * 3) / 4; // 6.0 s stride (2.0 s overlap > 0.8 s fade)
    let n_chunks = ((plen + stride - 1) / stride).max(1);
    let win = make_roformer_window(ROFORMER_SEG_SAMPLES);

    let mut acc = [vec![0.0f32; plen], vec![0.0f32; plen]];
    let mut weight = vec![0.0f32; plen];
    let plane = ROFORMER_BINS * ROFORMER_FRAMES;

    for c in 0..n_chunks {
        let start = c * stride;
        let end = (start + ROFORMER_SEG_SAMPLES).min(plen);
        let clen = end - start;
        let mut seg_l = vec![0.0f32; ROFORMER_SEG_SAMPLES];
        let mut seg_r = vec![0.0f32; ROFORMER_SEG_SAMPLES];
        seg_l[..clen].copy_from_slice(&padded[0][start..end]);
        seg_r[..clen].copy_from_slice(&padded[1][start..end]);

        let (re_l, im_l) = stft.stft_segment(&seg_l);
        let (re_r, im_r) = stft.stft_segment(&seg_r);

        // Pack [1, 801, 4100] where 4100 = bin*4 + ch*2 + (0 re, 1 im).
        let mut inp = vec![0.0f32; ROFORMER_FRAMES * 4100];
        for frame in 0..ROFORMER_FRAMES {
            let fbase = frame * 4100;
            for bin in 0..ROFORMER_BINS {
                let sidx = bin * ROFORMER_FRAMES + frame;
                let bbase = fbase + bin * 4;
                inp[bbase] = re_l[sidx];
                inp[bbase + 1] = im_l[sidx];
                inp[bbase + 2] = re_r[sidx];
                inp[bbase + 3] = im_r[sidx];
            }
        }

        let tensor = Tensor::<f32>::from_array(([1usize, ROFORMER_FRAMES, 4100], inp))
            .map_err(|e| format!("viperx tensor: {e}"))?;
        let outputs = sess
            .run(ort::inputs!["input" => tensor])
            .map_err(|e| format!("bs_roformer_ep317 chunk {c}: {e}"))?;
        let (_, mask) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("viperx extract: {e}"))?;

        // Complex multiply mix STFT by mask [1, 1, 2050, 801, 2].
        let mut v_re_l = vec![0.0f32; plane];
        let mut v_im_l = vec![0.0f32; plane];
        let mut v_re_r = vec![0.0f32; plane];
        let mut v_im_r = vec![0.0f32; plane];

        for bin in 0..ROFORMER_BINS {
            let row_l = (bin * 2) * ROFORMER_FRAMES;
            let row_r = (bin * 2 + 1) * ROFORMER_FRAMES;
            for frame in 0..ROFORMER_FRAMES {
                let sidx = bin * ROFORMER_FRAMES + frame;
                let ml = (row_l + frame) * 2;
                let mr = (row_r + frame) * 2;
                let (m_rl, m_il) = (mask[ml], mask[ml + 1]);
                let (m_rr, m_ir) = (mask[mr], mask[mr + 1]);
                v_re_l[sidx] = re_l[sidx] * m_rl - im_l[sidx] * m_il;
                v_im_l[sidx] = re_l[sidx] * m_il + im_l[sidx] * m_rl;
                v_re_r[sidx] = re_r[sidx] * m_rr - im_r[sidx] * m_ir;
                v_im_r[sidx] = re_r[sidx] * m_ir + im_r[sidx] * m_rr;
            }
        }

        let wav_l = stft.istft_segment(&v_re_l, &v_im_l, ROFORMER_FRAMES, ROFORMER_SEG_SAMPLES);
        let wav_r = stft.istft_segment(&v_re_r, &v_im_r, ROFORMER_FRAMES, ROFORMER_SEG_SAMPLES);
        for i in 0..clen {
            acc[0][start + i] += wav_l[i] * win[i];
            acc[1][start + i] += wav_r[i] * win[i];
            weight[start + i] += win[i];
        }
        if c == 0 || (c + 1) % 10 == 0 || c + 1 == n_chunks {
            eprintln!(
                "ears-onnx: bs_roformer_ep317 chunk {}/{n_chunks} ({:.1}s elapsed)",
                c + 1,
                t0.elapsed().as_secs_f64()
            );
        }
    }
    drop(sess);

    let mut out = [vec![0.0f32; total], vec![0.0f32; total]];
    for i in 0..total {
        let w = weight[pad + i].max(1e-8);
        out[0][i] = acc[0][pad + i] / w;
        out[1][i] = acc[1][pad + i] / w;
    }

    let elapsed = t0.elapsed().as_secs_f64();
    eprintln!(
        "ears-onnx: bs_roformer_ep317 (ViperX) done in {elapsed:.2}s ({n_chunks} chunks on {ep})"
    );
    Ok((out, elapsed, ep))
}

/// Run `Mel-Band RoFormer` (`mel-roformer.fp16.onnx` — Kimberley Jensen vocal specialist):
/// Input: `mix_spec [1, 4, 1025, 801]` (`[L_re, L_im, R_re, R_im]`)
/// Output: `stems_spec [1, 4, 1025, 801]` (`[L_re, L_im, R_re, R_im]`, already masked vocals).
pub fn run_mel_roformer_vocals(
    ctx: &OrtContext,
    model_path: &Path,
    mix: &[Vec<f32>; 2],
    force_cpu: bool,
) -> Result<([Vec<f32>; 2], f64, &'static str), String> {
    let t0 = Instant::now();
    let (mut sess, ep) = ctx.load_session_with_mode(model_path, force_cpu)?;
    let stft = StftEngine::new();

    let total = mix[0].len().min(mix[1].len());
    let pad = ROFORMER_SEG_SAMPLES / 4;
    let padded = reflect_pad_stereo(mix, pad);
    let plen = padded[0].len();
    let stride = (ROFORMER_SEG_SAMPLES * 3) / 4; // 6.0 s stride (2.0 s overlap > 0.8 s fade)
    let n_chunks = ((plen + stride - 1) / stride).max(1);
    let win = make_roformer_window(ROFORMER_SEG_SAMPLES);

    let mut acc = [vec![0.0f32; plen], vec![0.0f32; plen]];
    let mut weight = vec![0.0f32; plen];
    let plane = ROFORMER_BINS * ROFORMER_FRAMES;

    for c in 0..n_chunks {
        let start = c * stride;
        let end = (start + ROFORMER_SEG_SAMPLES).min(plen);
        let clen = end - start;
        let mut seg_l = vec![0.0f32; ROFORMER_SEG_SAMPLES];
        let mut seg_r = vec![0.0f32; ROFORMER_SEG_SAMPLES];
        seg_l[..clen].copy_from_slice(&padded[0][start..end]);
        seg_r[..clen].copy_from_slice(&padded[1][start..end]);

        let (re_l, im_l) = stft.stft_segment(&seg_l);
        let (re_r, im_r) = stft.stft_segment(&seg_r);

        let mut inp = Vec::with_capacity(4 * plane);
        inp.extend_from_slice(&re_l);
        inp.extend_from_slice(&im_l);
        inp.extend_from_slice(&re_r);
        inp.extend_from_slice(&im_r);

        let tensor = Tensor::<f32>::from_array(([1usize, 4, ROFORMER_BINS, ROFORMER_FRAMES], inp))
            .map_err(|e| format!("mel_roformer tensor: {e}"))?;
        let outputs = sess
            .run(ort::inputs!["mix_spec" => tensor])
            .map_err(|e| format!("mel_roformer chunk {c}: {e}"))?;
        let (_, spec) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("mel_roformer extract: {e}"))?;

        let wav_l = stft.istft_segment(
            &spec[0..plane],
            &spec[plane..2 * plane],
            ROFORMER_FRAMES,
            ROFORMER_SEG_SAMPLES,
        );
        let wav_r = stft.istft_segment(
            &spec[2 * plane..3 * plane],
            &spec[3 * plane..4 * plane],
            ROFORMER_FRAMES,
            ROFORMER_SEG_SAMPLES,
        );
        for i in 0..clen {
            acc[0][start + i] += wav_l[i] * win[i];
            acc[1][start + i] += wav_r[i] * win[i];
            weight[start + i] += win[i];
        }
        if c == 0 || (c + 1) % 10 == 0 || c + 1 == n_chunks {
            eprintln!(
                "ears-onnx: mel-roformer chunk {}/{n_chunks} ({:.1}s elapsed)",
                c + 1,
                t0.elapsed().as_secs_f64()
            );
        }
    }
    drop(sess);

    let mut out = [vec![0.0f32; total], vec![0.0f32; total]];
    for i in 0..total {
        let w = weight[pad + i].max(1e-8);
        out[0][i] = acc[0][pad + i] / w;
        out[1][i] = acc[1][pad + i] / w;
    }

    let elapsed = t0.elapsed().as_secs_f64();
    eprintln!("ears-onnx: mel-roformer done in {elapsed:.2}s ({n_chunks} chunks on {ep})");
    Ok((out, elapsed, ep))
}

/// Compute energy-band & bleed metrics for a mono stem at 44.1 kHz.
struct StemMetrics {
    active_rms_db: f64,
    silence_floor_db: f64, // p15 RMS dB (quiet/inactive floor — lower = cleaner)
    sub_db_rel: f64,       // 30-120 Hz energy relative to total
    low_db_rel: f64,       // 30-250 Hz energy relative to total
    mid_db_rel: f64,       // 250-4000 Hz energy relative to total
    high_db_rel: f64,      // 2000-12000 Hz energy relative to total
    transient_crest: f64,  // p95 / p50 onset flux (higher = sharper drums)
    env_10hz: Vec<f64>,    // 100 ms RMS envelope for cross-stem bleed correlation
}

fn measure_stem(mono: &[f32], sr: usize) -> StemMetrics {
    const N_FFT: usize = 2048;
    const HOP: usize = 1024;
    let mut planner = RealFftPlanner::<f32>::new();
    let r2c = planner.plan_fft_forward(N_FFT);
    let mut inp = r2c.make_input_vec();
    let mut spec = r2c.make_output_vec();
    let mut hann = [0.0f32; N_FFT];
    for (i, w) in hann.iter_mut().enumerate() {
        *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / N_FFT as f32).cos());
    }
    let bin_hz = sr as f64 / N_FFT as f64;

    let mut sub_e = 1e-12;
    let mut low_e = 1e-12;
    let mut mid_e = 1e-12;
    let mut high_e = 1e-12;
    let mut tot_e = 1e-12;
    let mut prev_mag = vec![0.0f64; spec.len()];
    let mut fluxes = Vec::new();

    let mut pos = 0usize;
    while pos + N_FFT <= mono.len() {
        for i in 0..N_FFT {
            inp[i] = mono[pos + i] * hann[i];
        }
        let _ = r2c.process(&mut inp, &mut spec);
        let mut flux = 0.0;
        for (k, c) in spec.iter().enumerate().skip(1) {
            let e = (c.re as f64).powi(2) + (c.im as f64).powi(2);
            let mag = e.sqrt();
            let hz = k as f64 * bin_hz;
            tot_e += e;
            if (30.0..=120.0).contains(&hz) {
                sub_e += e;
            }
            if (30.0..=250.0).contains(&hz) {
                low_e += e;
            }
            if (250.0..=4000.0).contains(&hz) {
                mid_e += e;
            }
            if (2000.0..=12000.0).contains(&hz) {
                high_e += e;
            }
            let d = mag - prev_mag[k];
            if d > 0.0 {
                flux += d;
            }
            prev_mag[k] = mag;
        }
        fluxes.push(flux);
        pos += HOP;
    }

    // 100 ms RMS envelope
    let step = (sr / 10).max(1);
    let mut env = Vec::with_capacity(mono.len() / step + 1);
    let mut dbs = Vec::with_capacity(mono.len() / step + 1);
    for chunk in mono.chunks(step) {
        let sq: f64 = chunk.iter().map(|&s| (s as f64) * (s as f64)).sum();
        let rms = (sq / chunk.len().max(1) as f64).sqrt();
        env.push(rms);
        dbs.push(20.0 * rms.max(1e-7).log10());
    }
    let (p15, p85) = if dbs.is_empty() {
        (-140.0, -140.0)
    } else {
        dbs.sort_by(|a, b| a.total_cmp(b));
        let p15 = dbs[(dbs.len() * 15 / 100).min(dbs.len().saturating_sub(1))];
        let p85 = dbs[(dbs.len() * 85 / 100).min(dbs.len().saturating_sub(1))];
        (p15, p85)
    };

    let transient_crest = if fluxes.is_empty() {
        0.0
    } else {
        fluxes.sort_by(|a, b| a.total_cmp(b));
        let f50 = fluxes[fluxes.len() / 2].max(1e-9);
        let f95 = fluxes[(fluxes.len() * 95 / 100).min(fluxes.len().saturating_sub(1))];
        f95 / f50
    };

    StemMetrics {
        active_rms_db: p85,
        silence_floor_db: p15,
        sub_db_rel: 10.0 * (sub_e / tot_e).log10(),
        low_db_rel: 10.0 * (low_e / tot_e).log10(),
        mid_db_rel: 10.0 * (mid_e / tot_e).log10(),
        high_db_rel: 10.0 * (high_e / tot_e).log10(),
        transient_crest,
        env_10hz: env,
    }
}

fn pearson_corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let ma = a[..n].iter().sum::<f64>() / n as f64;
    let mb = b[..n].iter().sum::<f64>() / n as f64;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let xa = a[i] - ma;
        let xb = b[i] - mb;
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    if da <= 1e-12 || db <= 1e-12 {
        0.0
    } else {
        (num / (da.sqrt() * db.sqrt())).clamp(-1.0, 1.0)
    }
}

fn reconstruction_snr_db(mix: &[Vec<f32>; 2], stems: &Stems4) -> f64 {
    let n = mix[0].len().min(stems.drums[0].len());
    let (mut sig_e, mut err_e) = (1e-12f64, 1e-12f64);
    for ch in 0..2 {
        for i in 0..n {
            let m = mix[ch][i] as f64;
            let rec = stems.drums[ch][i] as f64
                + stems.bass[ch][i] as f64
                + stems.other[ch][i] as f64
                + stems.vocals[ch][i] as f64;
            sig_e += m * m;
            let e = m - rec;
            err_e += e * e;
        }
    }
    10.0 * (sig_e / err_e).log10()
}

/// Run the full Step 13 head-to-head across available engines (`htdemucs_ft`,
/// `bs_roformer_4stem`, `bs_roformer_ep317`, `mel_roformer`), measure objective
/// bleed/clarity per stem, select the best engine per stem, and return the
/// winning hybrid `Stems4` + full `HeadToHeadReport`.
pub fn run_head_to_head_separation(
    ctx: &OrtContext,
    paths: &ModelPaths,
    mix: &[Vec<f32>; 2],
    sr: usize,
) -> Result<(Stems4, HeadToHeadReport), String> {
    let mut timings = Vec::new();
    let mut four_stem_candidates: Vec<(String, Stems4)> = Vec::new();
    let mut vocal_candidates: Vec<(String, [Vec<f32>; 2])> = Vec::new();

    // 1. htdemucs_ft 4-bag FP32 (only when all 4 bag checkpoints are present)
    if let Some(ft_dir) = &paths.htdemucs_ft_dir {
        let all_four = [
            "htdemucs_ft_drums.onnx",
            "htdemucs_ft_bass.onnx",
            "htdemucs_ft_other.onnx",
            "htdemucs_ft_vocals.onnx",
        ]
        .iter()
        .all(|f| ft_dir.join(f).is_file());
        if all_four {
            let (stems, secs, ep) = run_htdemucs_ft(ctx, ft_dir, mix)?;
            let snr = reconstruction_snr_db(mix, &stems);
            timings.push(EngineTiming {
                engine: format!("htdemucs_ft_4bag ({ep})"),
                elapsed_s: secs,
                recon_snr_db: Some(snr),
            });
            vocal_candidates.push(("htdemucs_ft_vocals".into(), stems.vocals.clone()));
            four_stem_candidates.push(("htdemucs_ft".into(), stems));
        }
    }

    // 2. BS-RoFormer 4-stem (ZFTurbo rhythm fp16) — GPU first, fault-isolated CPU retry on OOM
    if let Some(bs4) = &paths.bs_roformer_4stem {
        let res = match run_bs_roformer_4stem(ctx, bs4, mix, false) {
            Ok(v) => Ok(v),
            Err(e) if ctx.use_cuda => {
                eprintln!(
                    "ears-onnx: bs_roformer_4stem GPU note ({e}); retrying on 16-core CPU..."
                );
                run_bs_roformer_4stem(ctx, bs4, mix, true)
            }
            Err(e) => Err(e),
        };
        match res {
            Ok((stems, secs, ep)) => {
                let snr = reconstruction_snr_db(mix, &stems);
                timings.push(EngineTiming {
                    engine: format!("bs_roformer_4stem ({ep})"),
                    elapsed_s: secs,
                    recon_snr_db: Some(snr),
                });
                vocal_candidates.push(("bs_roformer_4stem".into(), stems.vocals.clone()));
                four_stem_candidates.push(("bs_roformer_4stem".into(), stems));
            }
            Err(e) => eprintln!("ears-onnx: bs_roformer_4stem skipped ({e})"),
        }
    }

    // 3. BS-RoFormer ViperX ep_317 (vocal specialist) — GPU first, fault-isolated CPU retry
    if let Some(vx) = &paths.bs_roformer_vocals {
        let res = match run_bs_roformer_viperx_vocals(ctx, vx, mix, false) {
            Ok(v) => Ok(v),
            Err(e) if ctx.use_cuda => {
                eprintln!(
                    "ears-onnx: bs_roformer_ep317 GPU note ({e}); retrying on 16-core CPU..."
                );
                run_bs_roformer_viperx_vocals(ctx, vx, mix, true)
            }
            Err(e) => Err(e),
        };
        match res {
            Ok((voc, secs, ep)) => {
                timings.push(EngineTiming {
                    engine: format!("bs_roformer_ep317 ({ep})"),
                    elapsed_s: secs,
                    recon_snr_db: None,
                });
                vocal_candidates.push(("bs_roformer_ep317".into(), voc));
            }
            Err(e) => eprintln!("ears-onnx: bs_roformer_ep317 skipped ({e})"),
        }
    }

    // 4. Mel-Band RoFormer (Kimberley Jensen vocal specialist) — GPU first, fault-isolated CPU retry
    if let Some(mel) = &paths.mel_roformer_vocals {
        let res = match run_mel_roformer_vocals(ctx, mel, mix, false) {
            Ok(v) => Ok(v),
            Err(e) if ctx.use_cuda => {
                eprintln!(
                    "ears-onnx: mel_roformer_fp16 GPU note ({e}); retrying on 16-core CPU..."
                );
                run_mel_roformer_vocals(ctx, mel, mix, true)
            }
            Err(e) => Err(e),
        };
        match res {
            Ok((voc, secs, ep)) => {
                timings.push(EngineTiming {
                    engine: format!("mel_roformer_fp16 ({ep})"),
                    elapsed_s: secs,
                    recon_snr_db: None,
                });
                vocal_candidates.push(("mel_roformer_fp16".into(), voc));
            }
            Err(e) => eprintln!("ears-onnx: mel_roformer_fp16 skipped ({e})"),
        }
    }

    if four_stem_candidates.is_empty() {
        return Err(
            "no 4-stem separation model available (need htdemucs_ft or bs_roformer_4stem)".into(),
        );
    }

    // Reference rhythm/bass envelope from first 4-stem engine for cross-bleed checks.
    let ref_drums_env = measure_stem(&Stems4::mono(&four_stem_candidates[0].1.drums), sr).env_10hz;
    let ref_bass_env = measure_stem(&Stems4::mono(&four_stem_candidates[0].1.bass), sr).env_10hz;

    let mut cards: Vec<StemScoreCard> = Vec::new();
    let mut winners: Vec<(String, String)> = Vec::new();

    // --- VOCALS HEAD-TO-HEAD ---
    let mut best_voc_idx = 0usize;
    let mut best_voc_score = f64::NEG_INFINITY;
    for (idx, (name, voc)) in vocal_candidates.iter().enumerate() {
        let m = measure_stem(&Stems4::mono(voc), sr);
        // Bleed rejection: active-vs-quiet dynamic range + mid-over-sub rejection.
        let dyn_range = (m.active_rms_db - m.silence_floor_db).clamp(0.0, 90.0);
        let sub_rej = (m.mid_db_rel - m.sub_db_rel).clamp(0.0, 60.0);
        let drum_corr = pearson_corr(&m.env_10hz, &ref_drums_env).abs();
        let bass_corr = pearson_corr(&m.env_10hz, &ref_bass_env).abs();
        let leak_corr = 0.5 * (drum_corr + bass_corr);
        // Higher dynamic rejection + higher sub-bass rejection + lower drum/bass leak = cleaner vocals.
        let score = 0.45 * dyn_range + 0.45 * sub_rej - 30.0 * leak_corr;
        if score > best_voc_score {
            best_voc_score = score;
            best_voc_idx = idx;
        }
        cards.push(StemScoreCard {
            engine: name.clone(),
            stem: "vocals".into(),
            active_rms_db: m.active_rms_db,
            silence_floor_db: m.silence_floor_db,
            bleed_rejection_db: sub_rej,
            clarity_metric: dyn_range,
            cross_leak_corr: leak_corr,
            composite_score: score,
            note: format!(
                "quiet_floor={:.1}dB, mid-sub={:.1}dB, rhythm_corr={:.3}",
                m.silence_floor_db, sub_rej, leak_corr
            ),
        });
    }
    let winning_vocals_name = vocal_candidates[best_voc_idx].0.clone();
    let winning_vocals = vocal_candidates[best_voc_idx].1.clone();
    let winning_voc_env = measure_stem(&Stems4::mono(&winning_vocals), sr).env_10hz;
    winners.push(("vocals".into(), winning_vocals_name));

    // --- DRUMS HEAD-TO-HEAD ---
    let mut best_drums_idx = 0usize;
    let mut best_drums_score = f64::NEG_INFINITY;
    for (idx, (name, st)) in four_stem_candidates.iter().enumerate() {
        let m = measure_stem(&Stems4::mono(&st.drums), sr);
        let voc_corr = pearson_corr(&m.env_10hz, &winning_voc_env).abs();
        let dyn_range = (m.active_rms_db - m.silence_floor_db).clamp(0.0, 80.0);
        // Drums win on transient sharpness (crest) + clean silent breakdowns - vocal bleed.
        let score = 8.0 * m.transient_crest + 0.40 * dyn_range - 25.0 * voc_corr;
        if score > best_drums_score {
            best_drums_score = score;
            best_drums_idx = idx;
        }
        cards.push(StemScoreCard {
            engine: name.clone(),
            stem: "drums".into(),
            active_rms_db: m.active_rms_db,
            silence_floor_db: m.silence_floor_db,
            bleed_rejection_db: dyn_range,
            clarity_metric: m.transient_crest,
            cross_leak_corr: voc_corr,
            composite_score: score,
            note: format!(
                "crest={:.2}x, quiet_floor={:.1}dB, vocal_corr={:.3}",
                m.transient_crest, m.silence_floor_db, voc_corr
            ),
        });
    }
    winners.push((
        "drums".into(),
        four_stem_candidates[best_drums_idx].0.clone(),
    ));
    let winning_drums = four_stem_candidates[best_drums_idx].1.drums.clone();

    // --- BASS HEAD-TO-HEAD ---
    let mut best_bass_idx = 0usize;
    let mut best_bass_score = f64::NEG_INFINITY;
    for (idx, (name, st)) in four_stem_candidates.iter().enumerate() {
        let m = measure_stem(&Stems4::mono(&st.bass), sr);
        let high_rej = (m.low_db_rel - m.high_db_rel).clamp(0.0, 70.0);
        let voc_corr = pearson_corr(&m.env_10hz, &winning_voc_env).abs();
        let dyn_range = (m.active_rms_db - m.silence_floor_db).clamp(0.0, 70.0);
        // Bass wins on low-over-high rejection (no hi-hat/vocal bleed) + breakdown silence floor.
        let score = 0.65 * high_rej + 0.30 * dyn_range - 20.0 * voc_corr;
        if score > best_bass_score {
            best_bass_score = score;
            best_bass_idx = idx;
        }
        cards.push(StemScoreCard {
            engine: name.clone(),
            stem: "bass".into(),
            active_rms_db: m.active_rms_db,
            silence_floor_db: m.silence_floor_db,
            bleed_rejection_db: high_rej,
            clarity_metric: dyn_range,
            cross_leak_corr: voc_corr,
            composite_score: score,
            note: format!(
                "low-high={:.1}dB, quiet_floor={:.1}dB, vocal_corr={:.3}",
                high_rej, m.silence_floor_db, voc_corr
            ),
        });
    }
    winners.push(("bass".into(), four_stem_candidates[best_bass_idx].0.clone()));
    let winning_bass = four_stem_candidates[best_bass_idx].1.bass.clone();

    // --- OTHER (HARMONY / SYNTHS) HEAD-TO-HEAD ---
    let mut best_other_idx = 0usize;
    let mut best_other_score = f64::NEG_INFINITY;
    for (idx, (name, st)) in four_stem_candidates.iter().enumerate() {
        let m = measure_stem(&Stems4::mono(&st.other), sr);
        let sub_rej = (m.mid_db_rel - m.sub_db_rel).clamp(0.0, 60.0);
        let voc_corr = pearson_corr(&m.env_10hz, &winning_voc_env).abs();
        let drum_corr = pearson_corr(&m.env_10hz, &ref_drums_env).abs();
        let leak = 0.5 * (voc_corr + drum_corr);
        let score = 0.60 * sub_rej - 30.0 * leak
            + 0.25 * (m.active_rms_db - m.silence_floor_db).clamp(0.0, 60.0);
        if score > best_other_score {
            best_other_score = score;
            best_other_idx = idx;
        }
        cards.push(StemScoreCard {
            engine: name.clone(),
            stem: "other".into(),
            active_rms_db: m.active_rms_db,
            silence_floor_db: m.silence_floor_db,
            bleed_rejection_db: sub_rej,
            clarity_metric: 1.0 - leak,
            cross_leak_corr: leak,
            composite_score: score,
            note: format!("mid-sub={:.1}dB, voc+drum_corr={:.3}", sub_rej, leak),
        });
    }
    winners.push((
        "other".into(),
        four_stem_candidates[best_other_idx].0.clone(),
    ));
    let winning_other = four_stem_candidates[best_other_idx].1.other.clone();

    let hybrid = Stems4 {
        drums: winning_drums,
        bass: winning_bass,
        other: winning_other,
        vocals: winning_vocals,
    };

    Ok((
        hybrid,
        HeadToHeadReport {
            provider: ctx.provider_label.clone(),
            timings,
            cards,
            winners,
        },
    ))
}

/// Run Spotify's `Basic Pitch` ONNX (`basic_pitch.onnx`) over the winning
/// harmonic stems (`other + bass` mono, resampled to 22,050 Hz) to extract
/// clean polyphonic MIDI notes (`Vec<NoteEvent>`).
pub fn run_basic_pitch(
    ctx: &OrtContext,
    model_path: &Path,
    harmonic_mono_44k: &[f32],
    sr: usize,
) -> Result<(Vec<NoteEvent>, f64), String> {
    let t0 = Instant::now();
    let (mut sess, ep) = ctx.load_session(model_path)?;
    let audio_22k = decode::resample_mono(harmonic_mono_44k, sr, BP_SR)?;
    if audio_22k.is_empty() {
        return Ok((Vec::new(), 0.0));
    }

    let stride = BP_WINDOW - BP_OVERLAP_SAMPLES;
    let pad_front = BP_OVERLAP_SAMPLES / 2;
    let mut padded = vec![0.0f32; pad_front];
    padded.extend_from_slice(&audio_22k);
    let n_chunks = ((padded.len() + stride - 1) / stride).max(1);

    let half_ov_frames = 15usize; // half of 30 overlap frames
    let fps = BP_SR as f64 / BP_HOP_SAMPLES as f64; // ~86.1328 Hz

    let mut all_note_frames: Vec<[f32; BP_BINS]> = Vec::new();
    let mut all_onset_frames: Vec<[f32; BP_BINS]> = Vec::new();

    for c in 0..n_chunks {
        let start = c * stride;
        let end = (start + BP_WINDOW).min(padded.len());
        let mut win = vec![0.0f32; BP_WINDOW];
        win[..end - start].copy_from_slice(&padded[start..end]);

        let tensor = Tensor::<f32>::from_array(([1usize, BP_WINDOW, 1], win))
            .map_err(|e| format!("basic_pitch tensor: {e}"))?;
        let outputs = sess
            .run(ort::inputs!["serving_default_input_2:0" => tensor])
            .map_err(|e| format!("basic_pitch chunk {c}: {e}"))?;

        let (_, note_flat) = outputs["StatefulPartitionedCall:1"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("bp note extract: {e}"))?;
        let (_, onset_flat) = outputs["StatefulPartitionedCall:2"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("bp onset extract: {e}"))?;

        let f_start = half_ov_frames;
        let f_end = BP_FRAMES - half_ov_frames;
        for f in f_start..f_end {
            let mut n_row = [0.0f32; BP_BINS];
            let mut o_row = [0.0f32; BP_BINS];
            let base = f * BP_BINS;
            n_row.copy_from_slice(&note_flat[base..base + BP_BINS]);
            o_row.copy_from_slice(&onset_flat[base..base + BP_BINS]);
            all_note_frames.push(n_row);
            all_onset_frames.push(o_row);
        }
    }

    // Decode polyphonic note events (note >= 0.50, onset trigger >= 0.35, min duration 120 ms).
    let max_t = harmonic_mono_44k.len() as f64 / sr as f64;
    let min_frames = (0.12 * fps).round() as usize;
    let mut notes = Vec::new();

    for bin in 0..BP_BINS {
        let midi = (21 + bin) as u8;
        let mut active_start: Option<usize> = None;
        let mut peak_conf = 0.0f32;
        for f in 0..all_note_frames.len() {
            let nv = all_note_frames[f][bin];
            let ov = all_onset_frames[f][bin];
            let is_on = nv >= 0.50;
            let retrigger =
                ov >= 0.55 && active_start.map(|s| f - s >= min_frames).unwrap_or(false);

            if retrigger {
                if let Some(s) = active_start {
                    let start_s = s as f64 / fps;
                    let end_s = (f as f64 / fps).min(max_t);
                    if end_s - start_s >= 0.12 && start_s < max_t {
                        notes.push(NoteEvent {
                            start_s,
                            end_s,
                            midi,
                            confidence: peak_conf as f64,
                        });
                    }
                }
                active_start = Some(f);
                peak_conf = nv;
            } else if is_on {
                if active_start.is_none() {
                    active_start = Some(f);
                    peak_conf = nv;
                } else if nv > peak_conf {
                    peak_conf = nv;
                }
            } else if let Some(s) = active_start.take() {
                if f - s >= min_frames {
                    let start_s = s as f64 / fps;
                    let end_s = (f as f64 / fps).min(max_t);
                    if start_s < max_t {
                        notes.push(NoteEvent {
                            start_s,
                            end_s,
                            midi,
                            confidence: peak_conf as f64,
                        });
                    }
                }
                peak_conf = 0.0;
            }
        }
        if let Some(s) = active_start {
            let f = all_note_frames.len();
            if f - s >= min_frames {
                let start_s = s as f64 / fps;
                let end_s = (f as f64 / fps).min(max_t);
                if start_s < max_t {
                    notes.push(NoteEvent {
                        start_s,
                        end_s,
                        midi,
                        confidence: peak_conf as f64,
                    });
                }
            }
        }
    }

    notes.sort_by(|a, b| a.start_s.total_cmp(&b.start_s).then(a.midi.cmp(&b.midi)));
    let elapsed = t0.elapsed().as_secs_f64();
    eprintln!(
        "ears-onnx: basic_pitch decoded {} notes in {elapsed:.2}s ({n_chunks} chunks on {ep})",
        notes.len()
    );
    Ok((notes, elapsed))
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Run `allin1` (`allin1.onnx` or `allin1_fold0.onnx`) over the winning 4-stem
/// `[bass, drums, other, vocals]` 81-band log-filtered spectrogram (`100 fps`).
pub fn run_allin1(
    ctx: &OrtContext,
    primary_path: Option<&Path>,
    fallback_path: Option<&Path>,
    stems: &Stems4,
    sr: usize,
    duration_s: f64,
) -> Result<AllIn1Output, String> {
    let t0 = Instant::now();
    let bass_m = Stems4::mono(&stems.bass);
    let drums_m = Stems4::mono(&stems.drums);
    let other_m = Stems4::mono(&stems.other);
    let vocals_m = Stems4::mono(&stems.vocals);

    let (spec_data, n_frames) = compute_allin1_log_spec(&bass_m, &drums_m, &other_m, &vocals_m, sr);
    let fps = 100.0f64;

    // Prefer `allin1_fold0.onnx` if `allin1.onnx` hits a trace-length limit, or try primary first.
    let candidates: Vec<&Path> = [primary_path, fallback_path]
        .into_iter()
        .flatten()
        .filter(|p| p.is_file())
        .collect();
    if candidates.is_empty() {
        return Err("no allin1 ONNX model available".into());
    }

    let mut last_err = String::new();
    for path in candidates {
        let model_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("allin1.onnx")
            .to_string();
        let (mut sess, ep) = match ctx.load_session(path) {
            Ok(v) => v,
            Err(e) => {
                last_err = e;
                continue;
            }
        };

        let tensor = match Tensor::<f32>::from_array(([1usize, 4, n_frames, 81], spec_data.clone()))
        {
            Ok(t) => t,
            Err(e) => {
                last_err = e.to_string();
                continue;
            }
        };

        let outputs = match sess.run(ort::inputs!["spec" => tensor]) {
            Ok(o) => o,
            Err(e) => {
                last_err = format!("{model_name} run failed: {e}");
                eprintln!("ears-onnx: {last_err}; trying next allin1 model...");
                continue;
            }
        };

        let (_, beat_logits) = outputs["logits_beat"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("allin1 beat extract: {e}"))?;
        let (_, downbeat_logits) = outputs["logits_downbeat"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("allin1 downbeat extract: {e}"))?;
        let (_, sec_logits) = outputs["logits_section"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("allin1 section extract: {e}"))?;
        let (_, func_logits) = outputs["logits_function"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("allin1 function extract: {e}"))?;

        let beats_s = pick_peaks_1d(beat_logits, 0.2175, 24, fps);
        let downbeats_s = pick_peaks_1d(downbeat_logits, 0.24, 60, fps);

        // Official `allin1` boundary peak picking: light 50ms smoothing (+-5 frames)
        // preserves narrow section spikes; pick local maxima over +-6.0s (600 frames)
        // above `max(0.04, mean * 5.0)`.
        let sec_probs: Vec<f32> = sec_logits.iter().map(|&x| sigmoid(x)).collect();
        let max_prob = sec_probs.iter().copied().fold(0.0f32, f32::max);
        let mean_prob = sec_probs.iter().sum::<f32>() / sec_probs.len().max(1) as f32;
        eprintln!("ears-onnx: {model_name} sec_prob stats: max={max_prob:.4}, mean={mean_prob:.5}");

        let light = smooth_1d(&sec_probs, 5); // +-0.05 s
        let thresh = (mean_prob * 5.0).max(0.04).min(0.15);
        let mut boundaries: Vec<(usize, f64)> = vec![(0, 0.0)];

        let mut raw_peaks: Vec<(usize, f64)> = Vec::new();
        for i in 300..light.len().saturating_sub(300) {
            if light[i] >= light[i - 1] && light[i] > light[i + 1] && light[i] >= thresh {
                let mut local_max = light[i];
                for j in i.saturating_sub(300)..=(i + 300).min(light.len() - 1) {
                    if light[j] > local_max {
                        local_max = light[j];
                    }
                }
                if (light[i] - local_max).abs() < 1e-6 {
                    let raw_peak = sec_probs
                        [i.saturating_sub(15)..=(i + 15).min(sec_probs.len() - 1)]
                        .iter()
                        .copied()
                        .fold(light[i], f32::max);
                    raw_peaks.push((i, raw_peak as f64));
                }
            }
        }
        // Greedy non-max suppression with minimum 6.0 s spacing (600 frames).
        raw_peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut kept: Vec<(usize, f64)> = Vec::new();
        for (idx, score) in raw_peaks {
            if kept.iter().all(|&(k, _)| k.abs_diff(idx) >= 600) {
                kept.push((idx, score));
            }
        }
        kept.sort_by_key(|&(idx, _)| idx);

        // If `logits_section` still yielded < 3 boundaries, also harvest sustained
        // functional-label transitions from `logits_function` (3s smoothed argmax).
        if kept.len() < 3 && n_frames > 600 {
            let mut frame_cls = vec![8usize; n_frames];
            for f in 0..n_frames {
                let mut best_c = 8usize;
                let mut best_v = f32::NEG_INFINITY;
                for cls in 2..10 {
                    let v = func_logits[cls * n_frames + f];
                    if v > best_v {
                        best_v = v;
                        best_c = cls;
                    }
                }
                frame_cls[f] = best_c;
            }
            // Majority vote in 3-second windows (step 1s) to find clean functional shifts.
            let n_sec = n_frames / 100;
            let mut sec_lbl = vec![8usize; n_sec];
            for s in 0..n_sec {
                let lo = s.saturating_sub(1) * 100;
                let hi = ((s + 2) * 100).min(n_frames);
                let mut counts = [0usize; 10];
                for &c in &frame_cls[lo..hi] {
                    counts[c] += 1;
                }
                let best = (2..10).max_by_key(|&c| counts[c]).unwrap_or(8);
                sec_lbl[s] = best;
            }
            for s in 4..n_sec.saturating_sub(3) {
                if sec_lbl[s] != sec_lbl[s - 1] {
                    let f_idx = s * 100;
                    if kept.iter().all(|&(k, _)| k.abs_diff(f_idx) >= 600) {
                        let p = sec_probs
                            [f_idx.saturating_sub(50)..=(f_idx + 50).min(n_frames - 1)]
                            .iter()
                            .copied()
                            .fold(0.05f32, f32::max);
                        kept.push((f_idx, p as f64));
                    }
                }
            }
            kept.sort_by_key(|&(idx, _)| idx);
        }

        let top_dbg: Vec<String> = kept
            .iter()
            .take(12)
            .map(|&(idx, sc)| format!("{:.1}s({:.2})", idx as f64 / fps, sc))
            .collect();
        eprintln!(
            "ears-onnx: {model_name} boundaries: [{}]",
            top_dbg.join(", ")
        );
        boundaries.extend(kept);

        // Label each segment from mean `logits_function` [1, 10, n_frames] across its span.
        let mut raw_sections: Vec<SectionSpan> = Vec::new();
        for s_idx in 0..boundaries.len() {
            let f_start = boundaries[s_idx].0;
            let f_end = if s_idx + 1 < boundaries.len() {
                boundaries[s_idx + 1].0
            } else {
                n_frames
            };
            let nov = boundaries[s_idx].1;
            let mut mean_func = [0.0f64; 10];
            let span_len = f_end.saturating_sub(f_start).max(1) as f64;
            for cls in 0..10 {
                let row_off = cls * n_frames;
                let mut sum = 0.0f64;
                for f in f_start..f_end.min(n_frames) {
                    if row_off + f < func_logits.len() {
                        sum += func_logits[row_off + f] as f64;
                    }
                }
                mean_func[cls] = sum / span_len;
            }
            // Pick best musical label among indices 2..10 (exclude "start"/"end" control classes).
            let mut best_cls = 8usize; // default verse
            let mut best_val = f64::NEG_INFINITY;
            for cls in 2..10 {
                if mean_func[cls] > best_val {
                    best_val = mean_func[cls];
                    best_cls = cls;
                }
            }
            raw_sections.push(SectionSpan {
                index: s_idx,
                label: ALLIN1_LABELS[best_cls].to_string(),
                start_s: ((f_start as f64 / fps) * 100.0).round() / 100.0,
                end_s: ((f_end as f64 / fps).min(duration_s) * 100.0).round() / 100.0,
                novelty_peak: (nov * 1000.0).round() / 1000.0,
            });
        }

        // Merge tiny (< 4s) slivers or consecutive identical labels except keeping real transitions.
        let mut sections: Vec<SectionSpan> = Vec::new();
        for sec in raw_sections {
            if let Some(last) = sections.last_mut() {
                if last.label == sec.label && (sec.end_s - sec.start_s) < 12.0 {
                    last.end_s = sec.end_s;
                    last.novelty_peak = last.novelty_peak.max(sec.novelty_peak);
                    continue;
                }
            }
            sections.push(sec);
        }
        for (idx, sec) in sections.iter_mut().enumerate() {
            sec.index = idx;
        }

        let elapsed = t0.elapsed().as_secs_f64();
        eprintln!(
            "ears-onnx: {model_name} found {} sections, {} beats in {elapsed:.2}s (on {ep})",
            sections.len(),
            beats_s.len()
        );
        return Ok(AllIn1Output {
            sections,
            beats_s,
            downbeats_s,
            model_used: format!("{model_name} ({ep})"),
            elapsed_s: elapsed,
        });
    }

    Err(last_err)
}

fn smooth_1d(data: &[f32], radius: usize) -> Vec<f32> {
    let n = data.len();
    if n == 0 {
        return Vec::new();
    }
    let mut prefix = vec![0.0f64; n + 1];
    for i in 0..n {
        prefix[i + 1] = prefix[i] + data[i] as f64;
    }
    let mut out = vec![0.0f32; n];
    for i in 0..n {
        let lo = i.saturating_sub(radius);
        let hi = (i + radius + 1).min(n);
        out[i] = ((prefix[hi] - prefix[lo]) / (hi - lo) as f64) as f32;
    }
    out
}

fn pick_peaks_1d(logits: &[f32], thresh: f32, min_dist: usize, fps: f64) -> Vec<f64> {
    let probs: Vec<f32> = logits.iter().map(|&x| sigmoid(x)).collect();
    let mut peaks = Vec::new();
    let mut last_idx: Option<usize> = None;
    for i in 1..probs.len().saturating_sub(1) {
        if probs[i] >= thresh && probs[i] >= probs[i - 1] && probs[i] > probs[i + 1] {
            if last_idx.map(|l| i - l >= min_dist).unwrap_or(true) {
                peaks.push(i as f64 / fps);
                last_idx = Some(i);
            }
        }
    }
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_stem_handles_empty_and_short_buffers_without_panicking() {
        let empty = measure_stem(&[], 44_100);
        assert!(empty.active_rms_db.is_finite());
        assert!(empty.silence_floor_db.is_finite());
        assert_eq!(empty.transient_crest, 0.0);
        assert!(empty.env_10hz.is_empty());

        // Shorter than N_FFT (2048 samples): fluxes is empty, dbs has 1 entry.
        let short = vec![0.25f32; 512];
        let m = measure_stem(&short, 44_100);
        assert!(m.active_rms_db.is_finite());
        assert!(m.silence_floor_db.is_finite());
        assert_eq!(m.transient_crest, 0.0);
        assert_eq!(m.env_10hz.len(), 1);
    }
}
