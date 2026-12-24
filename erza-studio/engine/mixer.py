"""
Erza Studio v2 — Production Mixing, Automation, Sidechain, Vocal Strip & LUFS Mastering.

Everything runs locally at $0 forever using Spotify Pedalboard + vectorized NumPy DSP,
with optional pass-through to installed free pro VST3 effects (TDR Nova, TDR Kotelnikov,
ChowTapeModel, ValhallaSupermassive, Dragonfly Reverb, Airwindows, Surge XT Effects).
"""

from __future__ import annotations

import math
from typing import Any

import numpy as np
from numpy.lib.stride_tricks import sliding_window_view
import pedalboard

from .meters import (
    GENRE_TARGETS,
    compute_lufs_and_short_term,
    compute_lufs_block_powers,
    lufs_from_block_powers,
)
from .security import apply_plugin_params


def ensure_stereo(audio: np.ndarray) -> np.ndarray:
    arr = np.asarray(audio, dtype=np.float32)
    if arr.ndim == 1:
        return np.stack([arr, arr], axis=0)
    if arr.shape[0] == 1:
        return np.repeat(arr, 2, axis=0)
    if arr.shape[0] > 2 and arr.shape[1] == 2:
        return arr.T
    return arr[:2]


def apply_pan_and_width(stereo: np.ndarray, pan: float = 0.0, width: float = 1.0) -> np.ndarray:
    """Apply M/S stereo width (0=mono, 1=natural, 1.5=wide) and constant-power pan (-1..+1)."""
    l, r = stereo[0], stereo[1]
    if abs(width - 1.0) > 1e-3:
        mid = 0.5 * (l + r)
        side = 0.5 * (l - r) * float(np.clip(width, 0.0, 2.0))
        l = mid + side
        r = mid - side
    pan_c = float(np.clip(pan, -1.0, 1.0))
    if abs(pan_c) < 1e-4:
        return np.stack([l, r], axis=0).astype(np.float32)
    angle = (pan_c + 1.0) * 0.25 * math.pi
    gl = math.cos(angle) * math.sqrt(2.0)
    gr = math.sin(angle) * math.sqrt(2.0)
    return np.stack([l * gl, r * gr], axis=0).astype(np.float32)


def _moving_avg_o_n(x: np.ndarray, win: int) -> np.ndarray:
    """Exact O(N) centered boxcar moving average via cumulative sum."""
    n = x.size
    if n == 0 or win <= 1:
        return x.astype(np.float32)
    w = min(win, n)
    pad_l = w // 2
    pad_r = w - 1 - pad_l
    padded = np.pad(x.astype(np.float64), (pad_l, pad_r), mode="constant")
    cs = np.cumsum(np.insert(padded, 0, 0.0))
    return ((cs[w:] - cs[:-w]) / float(w)).astype(np.float32)


# ---------------------------------------------------------------------------
# Vocal Studio Channel Strip, Soft De-Esser & Stereo Doubler
# ---------------------------------------------------------------------------


def apply_soft_deesser(
    stereo: np.ndarray, sr: int, threshold_db: float = -24.0, max_cut_db: float = 4.5
) -> np.ndarray:
    """Split-band sibilance tamer (5.5-9.5 kHz dynamic ducking)."""
    if stereo.shape[1] == 0:
        return stereo
    sib = pedalboard.Pedalboard(
        [
            pedalboard.HighpassFilter(cutoff_frequency_hz=5500.0),
            pedalboard.LowpassFilter(cutoff_frequency_hz=9500.0),
        ]
    )(stereo, sr)
    env_raw = np.sqrt(0.5 * (sib[0] ** 2 + sib[1] ** 2))
    env = _moving_avg_o_n(env_raw, max(16, int(0.008 * sr)))
    env_db = 20.0 * np.log10(np.maximum(env, 1e-6))
    over = np.maximum(0.0, env_db - threshold_db)
    cut_db = np.minimum(max_cut_db, over * 0.55)
    gain = (10.0 ** (-cut_db / 20.0)).astype(np.float32)
    return (stereo - sib * (1.0 - gain)[None, :]).astype(np.float32)


def apply_vocal_double(stereo: np.ndarray, cfg: dict[str, Any], sr: int) -> np.ndarray:
    """Create a studio stereo chorus double (asymmetric Haas spread + gentle chorus)."""
    n = stereo.shape[1]
    if n == 0:
        return stereo
    spread_l_s = float(cfg.get("spread_ms", 14.0)) / 1000.0
    spread_r_s = spread_l_s * 1.45
    level_db = float(cfg.get("level_db", -9.0))
    width = float(cfg.get("width", 1.35))

    dl = int(round(spread_l_s * sr))
    dr = int(round(spread_r_s * sr))
    dbl_l = np.zeros(n, dtype=np.float32)
    dbl_r = np.zeros(n, dtype=np.float32)
    if dl < n:
        dbl_l[dl:] = stereo[0, : n - dl]
    if dr < n:
        dbl_r[dr:] = stereo[1, : n - dr]
    dbl = pedalboard.Pedalboard(
        [
            pedalboard.HighpassFilter(cutoff_frequency_hz=180.0),
            pedalboard.Chorus(rate_hz=0.65, depth=0.18, mix=0.45),
        ]
    )(np.stack([dbl_l, dbl_r], axis=0), sr)
    dbl = apply_pan_and_width(dbl, pan=0.0, width=width)
    return (stereo + dbl * float(10.0 ** (level_db / 20.0))).astype(np.float32)


def apply_vocal_preset(stereo: np.ndarray, preset: str, bpm: float, sr: int) -> np.ndarray:
    """Studio vocal presets: vocal_lead, vocal_double, vocal_harmony, vocal_whisper."""
    p = preset.strip().lower()
    if p == "vocal_lead":
        out = apply_soft_deesser(stereo, sr, threshold_db=-24.0, max_cut_db=4.5)
        eighth_s = min(0.6, max(0.08, (60.0 / bpm) * 0.5))
        return pedalboard.Pedalboard(
            [
                pedalboard.HighpassFilter(cutoff_frequency_hz=85.0),
                pedalboard.PeakFilter(cutoff_frequency_hz=280.0, gain_db=-2.0, q=1.2),
                pedalboard.Compressor(threshold_db=-18.0, ratio=3.5, attack_ms=6.0, release_ms=70.0),
                pedalboard.Compressor(threshold_db=-22.0, ratio=2.0, attack_ms=25.0, release_ms=180.0),
                pedalboard.HighShelfFilter(cutoff_frequency_hz=9500.0, gain_db=2.2),
                pedalboard.Delay(delay_seconds=eighth_s, feedback=0.18, mix=0.10),
                pedalboard.Reverb(room_size=0.48, damping=0.55, wet_level=0.18, dry_level=0.90, width=0.9),
            ]
        )(out, sr)
    if p == "vocal_double":
        out = apply_soft_deesser(stereo, sr, threshold_db=-26.0, max_cut_db=5.5)
        proc = pedalboard.Pedalboard(
            [
                pedalboard.HighpassFilter(cutoff_frequency_hz=140.0),
                pedalboard.Compressor(threshold_db=-20.0, ratio=4.0, attack_ms=5.0, release_ms=90.0),
                pedalboard.Chorus(rate_hz=0.7, depth=0.22, mix=0.35),
                pedalboard.Reverb(room_size=0.55, damping=0.5, wet_level=0.26, dry_level=0.80, width=1.0),
            ]
        )(out, sr)
        return apply_pan_and_width(proc, pan=0.0, width=1.4)
    if p == "vocal_harmony":
        out = apply_soft_deesser(stereo, sr, threshold_db=-26.0, max_cut_db=5.5)
        proc = pedalboard.Pedalboard(
            [
                pedalboard.HighpassFilter(cutoff_frequency_hz=160.0),
                pedalboard.LowpassFilter(cutoff_frequency_hz=10500.0),
                pedalboard.Compressor(threshold_db=-20.0, ratio=3.5, attack_ms=8.0, release_ms=110.0),
                pedalboard.Reverb(room_size=0.65, damping=0.45, wet_level=0.32, dry_level=0.72, width=1.0),
            ]
        )(out, sr)
        return apply_pan_and_width(proc, pan=0.0, width=1.35)
    if p == "vocal_whisper":
        out = apply_soft_deesser(stereo, sr, threshold_db=-28.0, max_cut_db=3.5)
        return pedalboard.Pedalboard(
            [
                pedalboard.HighpassFilter(cutoff_frequency_hz=180.0),
                pedalboard.HighShelfFilter(cutoff_frequency_hz=6500.0, gain_db=3.5),
                pedalboard.Compressor(threshold_db=-26.0, ratio=3.0, attack_ms=8.0, release_ms=120.0),
                pedalboard.Reverb(room_size=0.38, damping=0.65, wet_level=0.14, dry_level=0.92, width=0.6),
            ]
        )(out, sr)
    return stereo


# ---------------------------------------------------------------------------
# Track FX Chain (Built-in Pedalboard + Optional Free Pro VST3 FX)
# ---------------------------------------------------------------------------


def apply_track_fx(
    stereo: np.ndarray,
    mix: dict[str, Any],
    bpm: float = 100.0,
    sr: int = 44100,
    pool: Any = None,
) -> np.ndarray:
    if stereo.shape[1] == 0:
        return stereo
    out = stereo

    # 1. Optional vocal studio preset & standalone de-esser (pre-compression/reverb)
    if mix.get("preset"):
        out = apply_vocal_preset(out, str(mix["preset"]), bpm=bpm, sr=sr)
    if mix.get("deess"):
        d = mix["deess"] if isinstance(mix["deess"], dict) else {}
        out = apply_soft_deesser(
            out, sr, threshold_db=float(d.get("threshold_db", -24.0)), max_cut_db=float(d.get("max_cut_db", 4.5))
        )

    # 2. Optional built-in Pedalboard strip
    plugins: list[Any] = []
    if mix.get("highpass_hz"):
        plugins.append(pedalboard.HighpassFilter(cutoff_frequency_hz=float(mix["highpass_hz"])))
    if mix.get("lowpass_hz"):
        plugins.append(pedalboard.LowpassFilter(cutoff_frequency_hz=float(mix["lowpass_hz"])))
    if mix.get("low_shelf_db"):
        plugins.append(
            pedalboard.LowShelfFilter(
                cutoff_frequency_hz=float(mix.get("low_shelf_hz", 140.0)),
                gain_db=float(mix["low_shelf_db"]),
            )
        )
    if mix.get("high_shelf_db"):
        plugins.append(
            pedalboard.HighShelfFilter(
                cutoff_frequency_hz=float(mix.get("high_shelf_hz", 6000.0)),
                gain_db=float(mix["high_shelf_db"]),
            )
        )
    if mix.get("eq_bell"):
        bells = mix["eq_bell"] if isinstance(mix["eq_bell"], list) else [mix["eq_bell"]]
        for b in bells:
            plugins.append(
                pedalboard.PeakFilter(
                    cutoff_frequency_hz=float(b["hz"]),
                    gain_db=float(b["gain_db"]),
                    q=float(b.get("q", 1.2)),
                )
            )
    if mix.get("compress"):
        c = mix["compress"] if isinstance(mix["compress"], dict) else {}
        plugins.append(
            pedalboard.Compressor(
                threshold_db=float(c.get("threshold_db", -18.0)),
                ratio=float(c.get("ratio", 3.0)),
                attack_ms=float(c.get("attack_ms", 12.0)),
                release_ms=float(c.get("release_ms", 120.0)),
            )
        )
    if mix.get("chorus"):
        ch = mix["chorus"] if isinstance(mix["chorus"], dict) else {}
        plugins.append(
            pedalboard.Chorus(
                rate_hz=float(ch.get("rate_hz", 0.8)),
                depth=float(ch.get("depth", 0.25)),
                mix=float(ch.get("mix", 0.25)),
            )
        )
    if mix.get("delay"):
        dl = mix["delay"] if isinstance(mix["delay"], dict) else {}
        delay_s = float(dl["beats"]) * (60.0 / bpm) if "beats" in dl else float(dl.get("delay_s", 0.35))
        plugins.append(
            pedalboard.Delay(
                delay_seconds=max(0.01, min(2.0, delay_s)),
                feedback=float(dl.get("feedback", 0.25)),
                mix=float(dl.get("mix", 0.18)),
            )
        )
    if mix.get("reverb"):
        rv = mix["reverb"] if isinstance(mix["reverb"], dict) else {}
        plugins.append(
            pedalboard.Reverb(
                room_size=float(rv.get("room_size", 0.45)),
                damping=float(rv.get("damping", 0.5)),
                wet_level=float(rv.get("wet", 0.22)),
                dry_level=float(rv.get("dry", 0.85)),
                width=float(rv.get("width", 1.0)),
            )
        )
    gain_db = float(mix.get("gain_db", 0.0))
    if abs(gain_db) > 1e-3:
        plugins.append(pedalboard.Gain(gain_db=gain_db))

    if plugins:
        out = pedalboard.Pedalboard(plugins)(out, sr)

    # 3. Optional stereo vocal double
    if mix.get("double"):
        dbl_cfg = mix["double"] if isinstance(mix["double"], dict) else {}
        out = apply_vocal_double(out, dbl_cfg, sr)

    # 4. Optional external free VST3 FX rack
    if pool is not None and mix.get("vst_fx"):
        for fx_spec in mix["vst_fx"]:
            fx_name = fx_spec["name"] if isinstance(fx_spec, dict) else str(fx_spec)
            try:
                plugin = pool.load_fx(fx_name)
                if isinstance(fx_spec, dict) and fx_spec.get("params"):
                    apply_plugin_params(plugin, fx_spec["params"], plugin_name=fx_name)
                wet = np.asarray(plugin(out, sr), dtype=np.float32)
                mix_amt = float(fx_spec.get("mix", 1.0)) if isinstance(fx_spec, dict) else 1.0
                out = (out * (1.0 - mix_amt) + wet * mix_amt).astype(np.float32)
            except FileNotFoundError as exc:
                print(f"  [fx-warn] {exc} (skipping)", flush=True)

    return apply_pan_and_width(
        out,
        pan=float(mix.get("pan", 0.0)),
        width=float(mix.get("width", 1.0)),
    )


# ---------------------------------------------------------------------------
# Automation Curves (Gain, Width, Pan, Continuous IIR Sweeps, Sends)
# ---------------------------------------------------------------------------


def _eval_curve(
    points: list[dict[str, Any]],
    n_samples: int,
    bpm: float,
    sr: int,
    preroll_s: float,
    log_scale: bool = False,
) -> np.ndarray:
    """Piecewise automation curve (linear or octave-logarithmic for frequency sweeps)."""
    sec_per_beat = 60.0 / bpm
    knots = sorted(
        (
            (max(0.0, (float(pt.get("beat", 0.0)) + float(pt.get("bar", 0.0)) * 4.0) * sec_per_beat) + preroll_s) * sr,
            float(pt["val"]),
        )
        for pt in points
    )
    xs = np.array([k[0] for k in knots], dtype=np.float64)
    ys = np.array([k[1] for k in knots], dtype=np.float64)
    grid = np.arange(n_samples, dtype=np.float64)
    if log_scale:
        log_y = np.log2(np.maximum(ys, 20.0))
        return np.power(2.0, np.interp(grid, xs, log_y)).astype(np.float32)
    return np.interp(grid, xs, ys).astype(np.float32)


def _sweep_filter(stereo: np.ndarray, freq_curve: np.ndarray, mode: str, sr: int) -> np.ndarray:
    """Continuous stateful IIR filter sweep updated every 10 ms (zero block-edge transients)."""
    n = stereo.shape[1]
    if n == 0:
        return stereo
    hop = max(128, int(0.010 * sr))
    init_fc = float(np.clip(freq_curve[0], 25.0, 20000.0))
    flt = (
        pedalboard.LowpassFilter(cutoff_frequency_hz=init_fc)
        if mode == "lowpass"
        else pedalboard.HighpassFilter(cutoff_frequency_hz=init_fc)
    )
    out = np.empty_like(stereo)
    for pos in range(0, n, hop):
        end = min(n, pos + hop)
        fc = float(np.clip(freq_curve[min(n - 1, pos + (end - pos) // 2)], 25.0, 20000.0))
        flt.cutoff_frequency_hz = fc
        out[:, pos:end] = flt(stereo[:, pos:end], sr, reset=False)
    return out


def apply_automation(
    stereo: np.ndarray,
    lanes: list[dict[str, Any]],
    bpm: float,
    sr: int,
    preroll_s: float = 0.15,
) -> np.ndarray:
    """Apply all automation lanes authored on a track."""
    n = stereo.shape[1]
    if n == 0:
        return stereo
    out = stereo.copy()
    for lane in lanes:
        param = str(lane.get("param", "")).strip().lower()
        points = lane.get("points", [])
        if not points:
            continue
        is_freq = param in ("lowpass_hz", "lpf", "highpass_hz", "hpf")
        curve = _eval_curve(points, n, bpm, sr, preroll_s, log_scale=is_freq)

        if param == "gain_db":
            out *= (10.0 ** (curve / 20.0)).astype(np.float32)[None, :]
        elif param == "width":
            mid = 0.5 * (out[0] + out[1])
            side = 0.5 * (out[0] - out[1]) * np.clip(curve, 0.0, 2.0)
            out[0] = mid + side
            out[1] = mid - side
        elif param == "pan":
            angle = (np.clip(curve, -1.0, 1.0) + 1.0) * (0.25 * math.pi)
            out[0] *= np.cos(angle) * math.sqrt(2.0)
            out[1] *= np.sin(angle) * math.sqrt(2.0)
        elif param in ("lowpass_hz", "lpf"):
            out = _sweep_filter(out, curve, "lowpass", sr)
        elif param in ("highpass_hz", "hpf"):
            out = _sweep_filter(out, curve, "highpass", sr)
        elif param == "reverb_send":
            send_audio = out * np.clip(curve, 0.0, 1.5)[None, :]
            wet = pedalboard.Reverb(
                room_size=float(lane.get("room_size", 0.72)),
                damping=float(lane.get("damping", 0.45)),
                wet_level=1.0,
                dry_level=0.0,
                width=1.0,
            )(send_audio, sr)
            out = (out + wet).astype(np.float32)
        elif param == "delay_send":
            send_audio = out * np.clip(curve, 0.0, 1.5)[None, :]
            delay_s = (
                float(lane["beats"]) * (60.0 / bpm)
                if "beats" in lane
                else float(lane.get("delay_s", 0.375))
            )
            wet = pedalboard.Delay(
                delay_seconds=max(0.02, min(2.0, delay_s)),
                feedback=float(lane.get("feedback", 0.42)),
                mix=1.0,
            )(send_audio, sr)
            out = (out + wet * 0.7).astype(np.float32)
    return out


# ---------------------------------------------------------------------------
# True Sidechain Ducking (Kick -> Bass/Pad, Vocal -> Synths)
# ---------------------------------------------------------------------------


def _upsample_linear_f32(ctrl: np.ndarray, n: int, chunk_size: int = 65536) -> np.ndarray:
    """Linearly upsample a 1D uniform-grid control curve to length `n` in float32 with bounded peak RAM."""
    if n <= 0:
        return np.empty(0, dtype=np.float32)
    c = np.asarray(ctrl, dtype=np.float32)
    m = c.shape[0]
    if m == 0:
        return np.zeros(n, dtype=np.float32)
    if m == 1 or n == 1:
        return np.full(n, float(c[0]), dtype=np.float32)
    if m == n:
        return c.copy()

    out = np.empty(n, dtype=np.float32)
    scale = float(m - 1) / float(n - 1)
    max_idx0 = m - 2
    for start in range(0, n, chunk_size):
        end = min(n, start + chunk_size)
        pos = np.arange(start, end, dtype=np.float64) * scale
        idx0 = np.minimum(pos.astype(np.int64), max_idx0)
        frac = (pos - idx0).astype(np.float32)
        c0 = c[idx0]
        c1 = c[idx0 + 1]
        out[start:end] = c0 + frac * (c1 - c0)
    return out


def _exp_release_max(x: np.ndarray, a: float, init: float = 0.0) -> np.ndarray:
    """Chunked vectorized exponential peak-release envelope: y[i] = max(x[i], a * y[i-1])."""
    arr = np.asarray(x, dtype=np.float64)
    n = arr.shape[0]
    if n == 0:
        return np.empty(0, dtype=np.float32)
    if a <= 0.0:
        return np.maximum(arr, 0.0).astype(np.float32)
    if a >= 1.0:
        return np.maximum.accumulate(np.maximum(arr, float(init))).astype(np.float32)

    # Bound chunk size so a**(-chunk) <= exp(12) (~1.6e5), preventing float64 overflow/precision loss
    decay_rate = max(-math.log(a), 1e-9)
    max_chunk = min(256, max(1, int(12.0 / decay_rate)))

    out = np.empty(n, dtype=np.float32)
    prev = float(init)
    w_full = a ** np.arange(max_chunk, dtype=np.float64)
    inv_w_full = 1.0 / w_full

    for start in range(0, n, max_chunk):
        end = min(n, start + max_chunk)
        seg_len = end - start
        w = w_full[:seg_len]
        inv_w = inv_w_full[:seg_len]
        scaled = arr[start:end] * inv_w
        acc = np.maximum.accumulate(scaled)
        acc = np.maximum(acc, prev * a)
        y = acc * w
        out[start:end] = y.astype(np.float32)
        prev = float(y[-1])
    return out


def _exp_smooth_causal(x: np.ndarray, a: float, init: float = 0.0) -> np.ndarray:
    """Chunked vectorized causal 1-pole IIR smoother: y[i] = a * y[i-1] + (1 - a) * x[i]."""
    arr = np.asarray(x, dtype=np.float64)
    n = arr.shape[0]
    if n == 0:
        return np.empty(0, dtype=np.float32)
    if a <= 0.0:
        return arr.astype(np.float32)
    if a >= 1.0:
        return np.full(n, float(init), dtype=np.float32)

    decay_rate = max(-math.log(a), 1e-9)
    max_chunk = min(256, max(1, int(12.0 / decay_rate)))

    out = np.empty(n, dtype=np.float32)
    prev = float(init)
    one_minus_a = 1.0 - a
    w_full = a ** np.arange(max_chunk, dtype=np.float64)
    inv_w_full = 1.0 / w_full

    for start in range(0, n, max_chunk):
        end = min(n, start + max_chunk)
        seg_len = end - start
        w = w_full[:seg_len]
        inv_w = inv_w_full[:seg_len]
        y = w * (a * prev + one_minus_a * np.cumsum(arr[start:end] * inv_w))
        out[start:end] = y.astype(np.float32)
        prev = float(y[-1])
    return out


def apply_sidechain(
    target: np.ndarray,
    trigger: np.ndarray,
    sc_cfg: dict[str, Any],
    sr: int,
) -> np.ndarray:
    """Smooth attack/release envelope follower ducking target whenever trigger hits."""
    amount_db = float(sc_cfg.get("amount_db", 6.0))
    n = min(target.shape[1], trigger.shape[1])
    if n == 0 or amount_db <= 0.0:
        return target

    threshold_db = float(sc_cfg.get("threshold_db", -26.0))
    attack_ms = max(1.0, float(sc_cfg.get("attack_ms", 5.0)))
    release_ms = max(15.0, float(sc_cfg.get("release_ms", 140.0)))

    trig_mono = np.sqrt(0.5 * (trigger[0, :n] ** 2 + trigger[1, :n] ** 2)).astype(np.float32)

    ctrl_step = max(1, int(0.002 * sr))
    n_ctrl = (n + ctrl_step - 1) // ctrl_step
    pad_n = n_ctrl * ctrl_step - n
    trig_pad = np.pad(trig_mono, (0, pad_n)) if pad_n > 0 else trig_mono
    block_peak = np.max(trig_pad.reshape(n_ctrl, ctrl_step), axis=1)

    ctrl_dt_ms = (ctrl_step / float(sr)) * 1000.0
    a_att = math.exp(-ctrl_dt_ms / attack_ms)
    a_rel = math.exp(-ctrl_dt_ms / release_ms)

    rel_env = _exp_release_max(block_peak, a_rel, init=0.0)
    env = _exp_smooth_causal(rel_env, a_att, init=0.0)

    env_db = 20.0 * np.log10(np.maximum(env, 1e-6))
    depth = np.clip((env_db - threshold_db) / 18.0, 0.0, 1.0)
    duck_ctrl = (10.0 ** (-(depth * amount_db) / 20.0)).astype(np.float32)

    gain_full = _upsample_linear_f32(duck_ctrl, n)

    out = target.copy()
    out[:, :n] *= gain_full[None, :]
    return out


# ---------------------------------------------------------------------------
# Transparent 5 ms Lookahead Brickwall Limiter & Exact LUFS Master Bus
# ---------------------------------------------------------------------------


def _lookahead_limiter(
    stereo: np.ndarray, ceiling_db: float = -1.0, release_ms: float = 75.0, sr: int = 44100
) -> np.ndarray:
    """
    Transparent lookahead peak limiter with strictly 0.0 dB gain below `ceiling_db`
    (replaces pedalboard.Limiter, whose JUCE maximizer adds +4.75 dB hidden makeup gain).
    """
    n = stereo.shape[1]
    if n == 0:
        return stereo
    ceiling_lin = float(10.0 ** (ceiling_db / 20.0))
    peak = np.maximum(np.abs(stereo[0]), np.abs(stereo[1]))
    if float(np.max(peak)) <= ceiling_lin:
        return stereo.astype(np.float32)

    step = max(1, int(0.0005 * sr))  # 0.5 ms control grid
    n_ctrl = (n + step - 1) // step
    pad_n = n_ctrl * step - n
    peak_pad = np.pad(peak, (0, pad_n)) if pad_n > 0 else peak
    block_max = np.max(peak_pad.reshape(n_ctrl, step), axis=1)

    # 5 ms lookahead max-hold sees transients before they arrive
    la_blocks = max(1, int(round(0.005 * sr / step)))
    la_peak = sliding_window_view(np.pad(block_max, (0, la_blocks), mode="edge"), la_blocks + 1).max(axis=1)

    g_target = np.minimum(1.0, ceiling_lin / np.maximum(la_peak, 1e-9)).astype(np.float32)
    g_instant = np.minimum(1.0, ceiling_lin / np.maximum(block_max, 1e-9)).astype(np.float32)

    dt_ms = (step / float(sr)) * 1000.0
    a_att = math.exp(-dt_ms / 1.5)
    a_rel = math.exp(-dt_ms / max(10.0, release_ms))

    gr_rel = _exp_release_max(1.0 - g_target, a_rel, init=0.0)
    gr_smooth = _exp_smooth_causal(gr_rel, a_att, init=0.0)
    g_env = np.minimum(1.0 - gr_smooth, g_instant).astype(np.float32)

    g_full = _upsample_linear_f32(g_env, n)
    limited = stereo * g_full[None, :]
    return np.clip(limited, -ceiling_lin, ceiling_lin).astype(np.float32)


def master_bus(
    mix_stereo: np.ndarray,
    master_cfg: dict[str, Any],
    genre: str = "pop",
    sr: int = 44100,
    pool: Any = None,
    return_lufs_powers: bool = False,
) -> np.ndarray | tuple[np.ndarray, np.ndarray]:
    if mix_stereo.shape[1] == 0:
        empty_powers = np.empty(0, dtype=np.float64)
        return (mix_stereo, empty_powers) if return_lufs_powers else mix_stereo
    g_key = genre.lower() if genre.lower() in GENRE_TARGETS else "pop"
    target_lufs = float(master_cfg.get("target_lufs", GENRE_TARGETS[g_key]["target_lufs"]))
    ceiling_db = float(master_cfg.get("ceiling_db", -1.0))

    pre_plugins: list[Any] = [
        pedalboard.HighpassFilter(cutoff_frequency_hz=float(master_cfg.get("sub_clean_hz", 26.0))),
        pedalboard.Compressor(
            threshold_db=float(master_cfg.get("glue_threshold_db", -14.0)),
            ratio=float(master_cfg.get("glue_ratio", 2.0)),
            attack_ms=20.0,
            release_ms=160.0,
        ),
    ]
    if float(master_cfg.get("room_reverb", 0.0)) > 0.0:
        pre_plugins.append(
            pedalboard.Reverb(
                room_size=0.35,
                damping=0.65,
                wet_level=float(master_cfg["room_reverb"]),
                dry_level=0.95,
            )
        )
    out = pedalboard.Pedalboard(pre_plugins)(mix_stereo, sr)

    if pool is not None and master_cfg.get("vst_fx"):
        for fx_spec in master_cfg["vst_fx"]:
            fx_name = fx_spec["name"] if isinstance(fx_spec, dict) else str(fx_spec)
            try:
                plugin = pool.load_fx(fx_name)
                if isinstance(fx_spec, dict) and fx_spec.get("params"):
                    apply_plugin_params(plugin, fx_spec["params"], plugin_name=fx_name)
                out = np.asarray(plugin(out, sr), dtype=np.float32)
            except FileNotFoundError as exc:
                print(f"  [master-fx-warn] {exc} (skipping)", flush=True)

    # 2-pass exact ITU-R BS.1770 LUFS targeting into transparent lookahead limiter
    base_powers = compute_lufs_block_powers(out, sr)
    cur_lufs, _ = lufs_from_block_powers(base_powers)
    if cur_lufs <= -60.0:
        limited = _lookahead_limiter(out, ceiling_db=ceiling_db, sr=sr)
        return (limited, base_powers) if return_lufs_powers else limited

    ceiling_lin = float(10.0 ** (ceiling_db / 20.0))
    out_peak = float(np.max(np.abs(out)))

    drive_db = float(np.clip(target_lufs - cur_lufs, -18.0, 18.0))
    gain_lin = float(10.0 ** (drive_db / 20.0))
    if out_peak * gain_lin <= ceiling_lin:
        limited = (out * gain_lin).astype(np.float32)
        final_powers = np.maximum(base_powers * (gain_lin * gain_lin), 1e-12)
        post_lufs, _ = lufs_from_block_powers(final_powers)
    else:
        limited = _lookahead_limiter(out * gain_lin, ceiling_db=ceiling_db, sr=sr)
        final_powers = compute_lufs_block_powers(limited, sr)
        post_lufs, _ = lufs_from_block_powers(final_powers)

    err_db = target_lufs - post_lufs
    if abs(err_db) > 0.25 and post_lufs > -60.0:
        drive_db2 = float(np.clip(drive_db + err_db, -18.0, 20.0))
        if abs(drive_db2 - drive_db) > 1e-4:
            gain_lin2 = float(10.0 ** (drive_db2 / 20.0))
            if out_peak * gain_lin2 <= ceiling_lin:
                limited = (out * gain_lin2).astype(np.float32)
                final_powers = np.maximum(base_powers * (gain_lin2 * gain_lin2), 1e-12)
            else:
                limited = _lookahead_limiter(out * gain_lin2, ceiling_db=ceiling_db, sr=sr)
                final_powers = compute_lufs_block_powers(limited, sr)

    return (limited, final_powers) if return_lufs_powers else limited
