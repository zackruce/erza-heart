"""
Erza Studio v2 — Vocal Booth (Score-Driven Singing Adapter for SoulX-Singer).

Bridges Erza's authored vocal tracks ("instrument": "erza-voice" or "voice:<name>")
into local GPU SoulX-Singer synthesis without taking songwriting authorship away:
  - Accepts exact MIDI notes, lyrics, rests, audible breaths ("breath": true or "AP"),
    velocities, and grace slides ("slide_from") directly from her score JSON.
  - Synthesizes realistic close-mic pre-phrase breaths in DSP.
  - Supports `--guide-vocals` for fast CPU SFZ timing previews even when SoulX-Singer is installed.
"""

from __future__ import annotations

import json
import math
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

import mido
import numpy as np
import pedalboard
import soundfile as sf

from .security import ensure_within_roots, validate_untrusted_relpath

STUDIO_DIR = Path(__file__).resolve().parent.parent
VOICES_DIR = STUDIO_DIR / "voices"
VOICES_REGISTRY = VOICES_DIR / "voices.json"
SOULX_DIR = STUDIO_DIR / "engines" / "soulx-singer"
SOULX_CLI = SOULX_DIR / "infer_erza.py"
SOULX_MODEL = SOULX_DIR / "pretrained_models" / "SoulX-Singer" / "model.pt"
SOULX_VENV_PYTHON = SOULX_DIR / ".venv" / "Scripts" / "python.exe"


def soulx_python() -> str:
    """Isolated SoulX-Singer venv interpreter when present, else this one."""
    return str(SOULX_VENV_PYTHON) if SOULX_VENV_PYTHON.is_file() else sys.executable


def load_voices_registry() -> dict[str, Any]:
    if VOICES_REGISTRY.is_file():
        try:
            return json.loads(VOICES_REGISTRY.read_text(encoding="utf-8"))
        except Exception:
            return {}
    return {}


def get_active_voice_name(registry: dict[str, Any] | None = None) -> str | None:
    reg = registry if registry is not None else load_voices_registry()
    name = reg.get("active_voice")
    return str(name) if name else None


def get_vocal_booth_status() -> dict[str, Any]:
    registry = load_voices_registry()
    voices: list[dict[str, Any]] = list(registry.get("voices", []))
    if not voices and not VOICES_REGISTRY.is_file() and VOICES_DIR.exists():
        for wav in sorted(VOICES_DIR.glob("*.wav")):
            voices.append({"name": wav.stem, "ref_wav": str(wav), "status": "ref_clip_ready"})

    return {
        "engine": "SoulX-Singer (Apache 2.0, local CUDA GPU)",
        "engine_dir": str(SOULX_DIR),
        "installed": SOULX_CLI.is_file() and SOULX_MODEL.is_file(),
        "python": soulx_python(),
        "active_voice": get_active_voice_name(registry),
        "voices_dir": str(VOICES_DIR),
        "voices": voices,
    }


def _resolve_voice_file(raw_path: str | Path, *, label: str) -> Path:
    """Resolve a voice asset path strictly inside VOICES_DIR."""
    if isinstance(raw_path, Path):
        cand = raw_path if raw_path.is_absolute() else (VOICES_DIR / raw_path)
    else:
        text = str(raw_path).strip()
        if not text:
            raise ValueError(f"Empty {label} path")
        p = Path(text)
        if p.is_absolute():
            cand = p
        else:
            rel = validate_untrusted_relpath(text, label=label)
            cand = VOICES_DIR / rel
    return ensure_within_roots(cand, (VOICES_DIR,), label=label, allow_nonexistent=True)


def resolve_voice_entry(spec: str) -> dict[str, Any] | None:
    """Resolve 'erza-voice' (active voice) or 'voice:<name>' to a registry entry."""
    registry = load_voices_registry()
    name = spec.strip().lower()
    if name.startswith("voice:"):
        name = name[6:].strip()
    if name in ("erza-voice", "erza", "default", "active"):
        active = get_active_voice_name(registry)
        if active:
            name = active.lower()
        else:
            for cand in (VOICES_DIR / "erza-ref.wav", VOICES_DIR / "erza.wav"):
                resolved = ensure_within_roots(cand, (VOICES_DIR,), label="voice", allow_nonexistent=True)
                if resolved.is_file():
                    return {"name": resolved.stem, "ref_wav": str(resolved)}
            return None
    for v in registry.get("voices", []):
        if str(v.get("name", "")).lower() == name:
            return v
    rel_name = validate_untrusted_relpath(name, label="voice")
    direct = ensure_within_roots(
        VOICES_DIR / f"{rel_name.as_posix()}.wav", (VOICES_DIR,), label="voice", allow_nonexistent=True
    )
    if direct.is_file():
        return {"name": direct.stem, "ref_wav": str(direct)}
    return None


def resolve_voice_ref(spec: str) -> Path | None:
    """Resolve 'erza-voice' or 'voice:<name>' to a reference WAV in voices/."""
    entry = resolve_voice_entry(spec)
    if entry is not None:
        raw_ref_val = str(entry.get("ref_wav", "")).strip()
        if not raw_ref_val:
            return None
        ref = _resolve_voice_file(raw_ref_val, label="voice ref_wav")
        if ref.is_file():
            return ref
        direct = ensure_within_roots(
            VOICES_DIR / f"{ref.stem}.wav", (VOICES_DIR,), label="voice ref_wav", allow_nonexistent=True
        )
        if direct.is_file():
            return direct
    return None


def resolve_voice_prompt_meta(voice_entry: dict[str, Any], ref_wav: Path) -> Path | None:
    """Resolve optional prompt_meta JSON strictly inside VOICES_DIR."""
    raw_meta = voice_entry.get("prompt_meta")
    if raw_meta:
        resolved_meta = _resolve_voice_file(str(raw_meta), label="voice prompt_meta")
        return resolved_meta if resolved_meta.is_file() else None
    cand_meta = ensure_within_roots(
        ref_wav.with_name(ref_wav.stem + ".meta.json"),
        (VOICES_DIR,),
        label="voice prompt_meta",
        allow_nonexistent=True,
    )
    return cand_meta if cand_meta.is_file() else None


def synthesize_breath(dur_s: float, intensity: float, sr: int, seed: int = 42) -> np.ndarray:
    """Generate a soft close-mic pre-phrase inhale (1.8-7.2 kHz air band)."""
    n = max(64, int(round(max(0.08, min(0.65, dur_s)) * sr)))
    rng = np.random.default_rng(seed)
    noise = rng.standard_normal(n).astype(np.float32) * 0.12
    peak_i = int(n * 0.65)
    env = np.empty(n, dtype=np.float32)
    env[:peak_i] = np.sin(np.linspace(0.0, math.pi * 0.5, max(1, peak_i))) ** 1.4
    env[peak_i:] = np.cos(np.linspace(0.0, math.pi * 0.5, max(1, n - peak_i))) ** 1.6
    shaped = np.stack([noise * env, noise * env], axis=0)
    filtered = pedalboard.Pedalboard(
        [
            pedalboard.HighpassFilter(cutoff_frequency_hz=1800.0),
            pedalboard.LowpassFilter(cutoff_frequency_hz=7200.0),
            pedalboard.PeakFilter(cutoff_frequency_hz=3600.0, gain_db=3.0, q=1.1),
        ]
    )(shaped, sr)
    return (filtered * float(np.clip(intensity, 0.1, 1.0)) * 0.35).astype(np.float32)


def render_vocal_track(
    track: dict[str, Any],
    bpm: float,
    total_samples: int,
    sample_rate: int,
    parse_pitch_fn: Any,
    pool: Any = None,
    preroll_s: float = 0.15,
    guide_fallback: bool = False,
) -> tuple[np.ndarray, list[tuple[float, mido.Message]], int]:
    """Render an authored vocal track into a dry stereo stem + MIDI events."""
    sec_per_beat = 60.0 / bpm
    raw_events = list(track.get("lyrics_events", [])) + list(track.get("events", []))
    out = np.zeros((2, total_samples), dtype=np.float32)
    midi_events: list[tuple[float, mido.Message]] = []
    sung_notes: list[dict[str, Any]] = []
    breath_count = 0

    for idx, ev in enumerate(raw_events):
        beat = float(ev.get("beat", 0.0)) + float(ev.get("bar", 0.0)) * 4.0
        off_s = float(ev.get("offset_ms", 0.0)) / 1000.0
        t_on = max(0.0, beat * sec_per_beat + off_s)
        dur_s = max(0.05, float(ev.get("dur", 0.5)) * sec_per_beat)
        lyric = str(ev.get("lyric", "")).strip()

        if ev.get("breath") or lyric.upper() == "AP":
            breath_count += 1
            b_audio = synthesize_breath(dur_s, float(ev.get("vel", 70)) / 127.0, sample_rate, seed=100 + idx)
            s0 = int(round((t_on + preroll_s) * sample_rate))
            s1 = min(total_samples, s0 + b_audio.shape[1])
            if s1 > s0:
                out[:, s0:s1] += b_audio[:, : s1 - s0]
            continue

        if "note" not in ev:
            continue
        midi_note = parse_pitch_fn(ev["note"], is_drums=False)
        vel = max(1, min(127, int(ev.get("vel", 88))))
        midi_events.append((t_on, mido.Message("note_on", channel=0, note=midi_note, velocity=vel)))
        midi_events.append((t_on + dur_s, mido.Message("note_off", channel=0, note=midi_note, velocity=0)))
        sung_notes.append(
            {
                "start_s": round(t_on, 4),
                "dur_s": round(dur_s, 4),
                "midi": midi_note,
                "lyric": lyric or "ah",
                "vel": vel,
                "vibrato": float(ev.get("vibrato", 0.25)),
                "breathiness": float(ev.get("breathiness", 0.2)),
                "tension": float(ev.get("tension", 0.3)),
                "slide_from": parse_pitch_fn(ev["slide_from"], is_drums=False) if ev.get("slide_from") else None,
            }
        )

    if not sung_notes:
        return out, midi_events, breath_count

    inst_spec = str(track.get("instrument", "erza-voice"))
    status = get_vocal_booth_status()
    ref_wav = resolve_voice_ref(inst_spec)

    if not guide_fallback and status["installed"] and ref_wav is not None:
        voice_entry = resolve_voice_entry(inst_spec) or {}
        prompt_meta_path = resolve_voice_prompt_meta(voice_entry, ref_wav)
        prompt_meta = str(prompt_meta_path) if prompt_meta_path is not None else None
        with tempfile.TemporaryDirectory(prefix="erza_vocal_") as td:
            td_path = Path(td)
            vscore_path = td_path / "vocal_score.json"
            out_wav = td_path / "sung.wav"
            vscore_path.write_text(
                json.dumps(
                    {
                        "bpm": bpm,
                        "sample_rate": sample_rate,
                        "ref_wav": str(ref_wav),
                        "prompt_meta": prompt_meta,
                        "language": track.get("language", "en"),
                        "notes": sung_notes,
                    },
                    indent=2,
                ),
                encoding="utf-8",
            )
            res = subprocess.run(
                [soulx_python(), str(SOULX_CLI), "--score", str(vscore_path), "--out", str(out_wav)],
                text=True,
                capture_output=True,
            )
            if res.stdout:
                print(res.stdout, end="", flush=True)
            if res.returncode != 0 or not out_wav.is_file():
                raise RuntimeError(
                    f"SoulX-Singer failed ({res.returncode}): {res.stderr[-1200:]} stdout_tail={res.stdout[-600:]}"
                )
            sung, sr_in = sf.read(str(out_wav), dtype="float32", always_2d=True)
            sung_st = np.stack([sung[:, 0], sung[:, 0]], axis=0) if sung.shape[1] == 1 else sung[:, :2].T
            if sr_in != sample_rate and sung_st.shape[1] > 1:
                new_len = int(round(sung_st.shape[1] * (sample_rate / float(sr_in))))
                x_o = np.linspace(0.0, 1.0, sung_st.shape[1])
                x_n = np.linspace(0.0, 1.0, new_len)
                sung_st = np.stack(
                    [np.interp(x_n, x_o, sung_st[0]).astype(np.float32), np.interp(x_n, x_o, sung_st[1]).astype(np.float32)],
                    axis=0,
                )
            s0 = int(round(preroll_s * sample_rate))
            s1 = min(total_samples, s0 + sung_st.shape[1])
            if s1 > s0:
                out[:, s0:s1] += sung_st[:, : s1 - s0]
        return out, midi_events, len(sung_notes) + breath_count

    if guide_fallback and pool is not None:
        from .vst_pool import SFZ_INSTRUMENTS

        print(
            f"  [vocal-guide] rendering fast SFZ timing guide via 'vocal_legato' for '{track.get('name')}'",
            flush=True,
        )
        pb_msgs = [m.copy(time=t + preroll_s) for t, m in sorted(midi_events, key=lambda x: x[0])]
        pb_msgs.insert(0, mido.Message("control_change", channel=0, control=1, value=80, time=0.01))
        guide = pool.render_sfz(
            Path(SFZ_INSTRUMENTS["vocal_legato"]["sfz"]),
            pb_msgs,
            total_samples / float(sample_rate),
        )
        guide_st = np.stack([guide, guide], axis=0) if guide.ndim == 1 else guide[:2]
        n = min(total_samples, guide_st.shape[1])
        out[:, :n] += guide_st[:, :n]
        return out, midi_events, len(sung_notes) + breath_count

    raise RuntimeError(
        "Vocal Booth engine (SoulX-Singer) is not installed or reference voice clip is missing.\n"
        f"  Expected CLI:   {SOULX_CLI}\n"
        f"  Expected model: {SOULX_MODEL}\n"
        f"  Active voice:   {status.get('active_voice')}\n"
        "  Tip: pass --guide-vocals to audition melody/breath timing via 'vocal_legato' SFZ."
    )
