"""
Native One-Shot Sample Engine for Erza Studio v2.

Renders WAV/FLAC/OGG one-shots (kicks, snares, claps, hats, risers, sub drops)
at sample accuracy with zero VST overhead.
"""

from __future__ import annotations

import math
from pathlib import Path
from typing import Any

import numpy as np
import soundfile as sf

from .security import PathContainmentError, ensure_within_roots, validate_untrusted_relpath

SAMPLES_DIR = Path(__file__).resolve().parent.parent / "samples"
AUDIO_EXTS = {".wav", ".flac", ".ogg", ".aiff", ".aif"}


def list_samples() -> list[dict[str, str]]:
    if not SAMPLES_DIR.exists():
        return []
    out = []
    for p in sorted(SAMPLES_DIR.rglob("*")):
        if p.suffix.lower() not in AUDIO_EXTS:
            continue
        try:
            resolved = ensure_within_roots(p, (SAMPLES_DIR,), label="sample")
        except (PathContainmentError, FileNotFoundError):
            continue
        if resolved.is_file():
            rel = str(p.relative_to(SAMPLES_DIR)).replace("\\", "/")
            cat = p.parent.name if p.parent != SAMPLES_DIR else "root"
            out.append({"name": p.stem, "category": cat, "rel_path": rel, "path": str(resolved)})
    return out


def resolve_sample_path(spec: str) -> Path:
    raw = spec.strip()
    if raw.lower().startswith("sample:"):
        raw = raw[7:].strip()
    rel_path = validate_untrusted_relpath(raw, label="sample")
    rel_str = rel_path.as_posix()

    for ext in ("", ".wav", ".flac", ".ogg"):
        cand = SAMPLES_DIR / f"{rel_str}{ext}"
        resolved = ensure_within_roots(cand, (SAMPLES_DIR,), label="sample", allow_nonexistent=True)
        if resolved.is_file():
            return resolved

    needle = rel_str.lower()
    matches: list[Path] = []
    if SAMPLES_DIR.exists():
        for p in SAMPLES_DIR.rglob("*"):
            if p.suffix.lower() not in AUDIO_EXTS:
                continue
            try:
                resolved = ensure_within_roots(p, (SAMPLES_DIR,), label="sample")
            except (PathContainmentError, FileNotFoundError):
                continue
            if resolved.is_file():
                rel = str(p.relative_to(SAMPLES_DIR)).replace("\\", "/").lower()
                if rel == needle or p.stem.lower() == needle:
                    return resolved
                if needle in rel:
                    matches.append(resolved)
    if matches:
        matches.sort(key=lambda x: len(str(x)))
        return ensure_within_roots(matches[0], (SAMPLES_DIR,), label="sample")
    raise FileNotFoundError(f"One-shot sample {spec!r} not found under {SAMPLES_DIR}")


def _resample_linear(stereo: np.ndarray, new_len: int) -> np.ndarray:
    x_old = np.linspace(0.0, 1.0, stereo.shape[1], dtype=np.float64)
    x_new = np.linspace(0.0, 1.0, new_len, dtype=np.float64)
    return np.stack(
        [
            np.interp(x_new, x_old, stereo[0]).astype(np.float32),
            np.interp(x_new, x_old, stereo[1]).astype(np.float32),
        ],
        axis=0,
    )


def _load_stereo_resampled(
    path: Path, target_sr: int, cache: dict[tuple[Any, ...], np.ndarray]
) -> np.ndarray:
    cache_key = (path, target_sr)
    if cache_key in cache:
        return cache[cache_key]
    data, sr = sf.read(str(path), dtype="float32", always_2d=True)
    stereo = np.stack([data[:, 0], data[:, 0]], axis=0) if data.shape[1] == 1 else data[:, :2].T.copy()
    if sr != target_sr and stereo.shape[1] > 1:
        new_len = max(1, int(round(stereo.shape[1] * (target_sr / float(sr)))))
        stereo = _resample_linear(stereo, new_len)
    cache[cache_key] = stereo
    return stereo


def render_sample_track(
    track: dict[str, Any],
    bpm: float,
    total_samples: int,
    sample_rate: int,
    preroll_s: float = 0.15,
    audio_cache: dict[tuple[Any, ...], np.ndarray] | None = None,
) -> tuple[np.ndarray, int]:
    """Render a one-shot sample or sample-kit track into a (2, total_samples) buffer."""
    if not math.isfinite(bpm) or bpm <= 0:
        raise ValueError(f"Invalid bpm={bpm!r}: bpm must be a finite number > 0")

    for pat in track.get("patterns", []):
        spb = int(pat.get("steps_per_bar", 16))
        if spb <= 0:
            raise ValueError(
                f"Invalid steps_per_bar={spb!r} in sample track {track.get('name', '?')!r}: must be > 0"
            )

    if total_samples <= 0:
        return np.zeros((2, 0), dtype=np.float32), 0

    sec_per_beat = 60.0 / bpm
    inst_spec = str(track.get("instrument", "")).strip()
    kit_cfg: dict[str, str] = track.get("kit", {})
    choke_groups: dict[str, str] = track.get(
        "choke_groups", {"hh": "hihat", "hh_closed": "hihat", "hh_open": "hihat", "hh_pedal": "hihat"}
    )

    default_path = resolve_sample_path(inst_spec) if inst_spec.lower().startswith("sample:") else None
    path_cache: dict[str | None, Path] = {}

    def pick_path(hit_name: str | None) -> Path:
        if hit_name not in path_cache:
            if hit_name and hit_name in kit_cfg:
                path_cache[hit_name] = resolve_sample_path(kit_cfg[hit_name])
            elif default_path is not None:
                path_cache[hit_name] = default_path
            elif hit_name:
                path_cache[hit_name] = resolve_sample_path(hit_name)
            else:
                raise ValueError(f"Sample track '{track.get('name')}' missing sample path or kit mapping")
        return path_cache[hit_name]

    hits: list[tuple[float, Path, float, float, bool, float | None, str | None]] = []

    for ev in track.get("events", []):
        beat = float(ev.get("beat", 0.0)) + float(ev.get("bar", 0.0)) * 4.0
        off_s = float(ev.get("offset_ms", 0.0)) / 1000.0
        t_on = max(0.0, beat * sec_per_beat + off_s) + preroll_s
        hit_name = ev.get("hit") or ev.get("sample")
        p = pick_path(str(hit_name) if hit_name else None)
        vel = max(1, min(127, int(ev.get("vel", 100)))) / 127.0
        semitones = float(ev.get("semitones", 0.0))
        reverse = bool(ev.get("reverse", False))
        max_dur_s = float(ev["dur"]) * sec_per_beat if "dur" in ev and ev.get("gate", False) else None
        choke = choke_groups.get(str(hit_name).lower()) if hit_name else None
        hits.append((t_on, p, vel, semitones, reverse, max_dur_s, choke))

    for pat in track.get("patterns", []):
        start_bar = int(pat.get("start_bar", 0))
        bars = int(pat.get("bars", 1))
        steps_per_bar = int(pat.get("steps_per_bar", 16))
        step_beats = 4.0 / steps_per_bar
        base_vel = int(pat.get("vel", 95))
        swing = float(pat.get("swing", 0.0))
        for bar_i in range(bars):
            bar_beat0 = (start_bar + bar_i) * 4.0
            for hit_name, steps in pat.get("hits", {}).items():
                p = pick_path(hit_name)
                choke = choke_groups.get(hit_name.lower())
                for step_spec in steps:
                    if isinstance(step_spec, dict):
                        step_idx = float(step_spec["step"])
                        vel = max(1, min(127, int(step_spec.get("vel", base_vel)))) / 127.0
                        off_s = float(step_spec.get("offset_ms", 0.0)) / 1000.0
                        semis = float(step_spec.get("semitones", 0.0))
                        rev = bool(step_spec.get("reverse", False))
                    else:
                        step_idx = float(step_spec)
                        vel = max(1, min(127, base_vel)) / 127.0
                        off_s = 0.0
                        semis = 0.0
                        rev = False
                    swing_shift = swing * step_beats if int(round(step_idx)) % 2 == 1 else 0.0
                    t_on = max(0.0, (bar_beat0 + step_idx * step_beats + swing_shift) * sec_per_beat + off_s) + preroll_s
                    hits.append((t_on, p, vel, semis, rev, None, choke))

    hits.sort(key=lambda x: x[0])

    # O(H) reverse pass to precompute next strictly-later hit in the same choke group
    next_choke_time: list[float | None] = [None] * len(hits)
    choke_latest: dict[str, float] = {}
    choke_strict_after: dict[str, float | None] = {}
    for idx in range(len(hits) - 1, -1, -1):
        t_on = hits[idx][0]
        choke = hits[idx][6]
        if choke is None:
            continue
        prev_t = choke_latest.get(choke)
        if prev_t is None:
            next_choke_time[idx] = None
            choke_latest[choke] = t_on
            choke_strict_after[choke] = None
        elif prev_t > t_on:
            next_choke_time[idx] = prev_t
            choke_strict_after[choke] = prev_t
            choke_latest[choke] = t_on
        else:
            # Simultaneous hit in the same choke group: must not choke each other
            next_choke_time[idx] = choke_strict_after.get(choke)

    out = np.zeros((2, total_samples), dtype=np.float32)
    cache: dict[tuple[Any, ...], np.ndarray] = audio_cache if audio_cache is not None else {}

    for idx, (t_on, path, vel, semis, rev, max_dur_s, choke) in enumerate(hits):
        semis_key = round(semis, 4) if abs(semis) >= 1e-4 else 0.0
        variant_key = (path, sample_rate, semis_key, rev)
        clip = cache.get(variant_key)
        if clip is None:
            clip = _load_stereo_resampled(path, sample_rate, cache)
            if semis_key != 0.0 and clip.shape[1] >= 2:
                clip = _resample_linear(clip, max(2, int(round(clip.shape[1] / (2.0 ** (semis / 12.0))))))
            if rev:
                clip = clip[:, ::-1].copy()
            cache[variant_key] = clip

        start_i = max(0, int(round(t_on * sample_rate)))
        if start_i >= total_samples:
            continue

        clip_len = clip.shape[1]
        if max_dur_s is not None:
            clip_len = min(clip_len, max(64, int(round(max_dur_s * sample_rate))))
        choke_t = next_choke_time[idx]
        if choke_t is not None:
            choke_i = int(round((choke_t - t_on) * sample_rate))
            if choke_i < clip_len:
                clip_len = max(64, choke_i)

        if clip_len < clip.shape[1]:
            seg = clip[:, :clip_len].copy()
            fade_n = min(int(0.008 * sample_rate), clip_len)
            if fade_n > 1:
                seg[:, -fade_n:] *= np.linspace(1.0, 0.0, fade_n, dtype=np.float32)
        else:
            seg = clip

        end_i = min(total_samples, start_i + seg.shape[1])
        n = end_i - start_i
        if n > 0:
            out[:, start_i:end_i] += seg[:, :n] * math.pow(max(0.01, vel), 1.6)

    return out, len(hits)
