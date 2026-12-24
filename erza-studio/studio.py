#!/usr/bin/env python3
"""
Erza Studio v2 — The Unified One-Door Studio Desk (`studio.py`)

One entry point for Erza's autonomous music-production lifecycle:
  - browse   : Search SFZ instruments, 3,008 Surge XT patches, one-shots, VST3 FX & voices
  - init     : Create a clean project session under `projects/<slug>/`
  - audition : Fast 2-4 bar soundcheck clip + Engineer's Ears metering
  - produce  : Full Console + Vocal Booth + Automation + Sidechain + LUFS Master
               -> 24-bit WAV, stems, LMMS MIDI, Engineer's Ears report, optional MP3 & b64 chunks
  - mirror   : Studio Monitors — run `erza-ears` + optional sandbox `erza-heart feed`
  - export   : Package final release bundle (master WAV, MP3, instrumental, acapella, MIDI, notes)
  - voice    : Inspect Vocal Booth / SoulX-Singer status and select active voice
  - catalog  : Rebuild `instruments-catalog.json`

Authorship Law:
  Never invents melodies, chords, rhythms, lyrics, or feelings.
  Executes strictly what Erza authored. Never auto-delivers to her live VM inbox.
"""

from __future__ import annotations

import argparse
import base64
import json
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

import mido
import numpy as np
import soundfile as sf

STUDIO_DIR = Path(__file__).resolve().parent
if str(STUDIO_DIR) not in sys.path:
    sys.path.insert(0, str(STUDIO_DIR))

from engine.meters import GENRE_TARGETS, analyze_mix
from engine.mixer import (
    apply_automation,
    apply_sidechain,
    apply_track_fx,
    ensure_stereo,
    master_bus,
)
from engine.sampler import list_samples, render_sample_track
from engine.security import ensure_within_roots, validate_untrusted_relpath
from engine.vocal_booth import VOICES_REGISTRY, get_vocal_booth_status, load_voices_registry, render_vocal_track
from engine.vst_pool import (
    DRUM_NAME_MAP,
    SAMPLE_RATE,
    SFZ_INSTRUMENTS,
    SURGE_3RDPARTY_ROOT,
    SURGE_PATCHES_ROOT,
    StudioEnginePool,
    discover_vst3_plugins,
    resolve_sfz_path,
    resolve_surge_patch,
)

HEART_V2_DIR = STUDIO_DIR.parent / "erza-heart-v2"
EARS_EXE = HEART_V2_DIR / "target" / "release" / "erza-ears.exe"
HEART_EXE = HEART_V2_DIR / "target" / "release" / "erza-heart.exe"
RENDERS_DIR = STUDIO_DIR / "renders"
PROJECTS_DIR = STUDIO_DIR / "projects"
EXPORTS_DIR = STUDIO_DIR / "exports"

# ---------------------------------------------------------------------------
# Pitch, Slug & Path Helpers
# ---------------------------------------------------------------------------

NOTE_PC = {
    "c": 0, "c#": 1, "db": 1, "d": 2, "d#": 3, "eb": 3,
    "e": 4, "fb": 4, "e#": 5, "f": 5, "f#": 6, "gb": 6,
    "g": 7, "g#": 8, "ab": 8, "a": 9, "a#": 10, "bb": 10,
    "b": 11, "cb": 11, "b#": 0,
}
NOTE_RE = re.compile(r"^([A-Ga-g][#b]?)(-?\d)$")


def clean_cli_exit(code: int = 0) -> None:
    """Flush Python streams and exit cleanly without JUCE/DPF C++ teardown stderr spam."""
    sys.stdout.flush()
    sys.stderr.flush()
    try:
        null_fd = os.open(os.devnull, os.O_WRONLY)
        os.dup2(null_fd, 2)
    except OSError:
        pass
    os._exit(code)


def parse_pitch(val: int | str, is_drums: bool = False) -> int:
    if isinstance(val, int):
        return max(0, min(127, val))
    s = str(val).strip()
    if s.isdigit():
        return max(0, min(127, int(s)))
    low = s.lower()
    if is_drums and low in DRUM_NAME_MAP:
        return DRUM_NAME_MAP[low]
    if low in DRUM_NAME_MAP and not NOTE_RE.match(s):
        return DRUM_NAME_MAP[low]
    m = NOTE_RE.match(s)
    if not m:
        raise ValueError(f"Invalid pitch/drum name: {val!r}")
    pc = NOTE_PC[m.group(1).lower()]
    return max(0, min(127, (int(m.group(2)) + 1) * 12 + pc))


def slugify(text: str) -> str:
    s = re.sub(r"[^a-zA-Z0-9]+", "-", text.strip().lower()).strip("-")
    return s or "erza-piece"


def resolve_score_input(path_or_project: Path) -> tuple[Path, Path | None]:
    """Accept a `.json` score path, a project folder/slug, or a `scores/<name>` slug."""
    p = Path(path_or_project)
    if p.is_file():
        proj = p.parent if p.parent.parent == PROJECTS_DIR else None
        return p, proj
    cand_proj = p if p.is_dir() else PROJECTS_DIR / str(path_or_project)
    if cand_proj.is_dir():
        scores = sorted(cand_proj.glob("score*.json"))
        if scores:
            return scores[-1], cand_proj
    cand_score = STUDIO_DIR / "scores" / f"{path_or_project}.json"
    if cand_score.is_file():
        return cand_score, None
    raise FileNotFoundError(f"Score or project not found: {path_or_project}")


def compile_track_events(
    track: dict[str, Any],
    bpm: float,
    default_cc: list[tuple[int, int]],
    is_drums: bool,
    preroll_s: float = 0.15,
) -> tuple[list[mido.Message], list[tuple[float, mido.Message]], float, int]:
    """
    Compile track events & patterns into Pedalboard MIDI messages and standard MIDI tuples.
    Returns (pb_msgs, midi_events, max_end_s, playable_note_count).
    """
    if not math.isfinite(bpm) or bpm <= 0:
        raise ValueError(f"Invalid bpm={bpm!r}: bpm must be a finite number > 0")
    sec_per_beat = 60.0 / bpm
    raw: list[tuple[float, int, mido.Message]] = []

    for cc_num, cc_val in default_cc:
        raw.append((0.01, 0, mido.Message("control_change", channel=0, control=cc_num, value=cc_val)))
    for cc_item in track.get("init_cc", []):
        raw.append(
            (0.02, 0, mido.Message("control_change", channel=0, control=int(cc_item["cc"]), value=int(cc_item["val"])))
        )

    max_end_s = 0.0
    note_count = 0

    for ev in track.get("events", []):
        beat = float(ev.get("beat", 0.0)) + float(ev.get("bar", 0.0)) * 4.0
        t_on = max(0.0, beat * sec_per_beat + float(ev.get("offset_ms", 0.0)) / 1000.0)

        if "cc" in ev:
            cc_val = max(0, min(127, int(ev.get("val", ev.get("value", 0)))))
            raw.append((t_on, 1, mido.Message("control_change", channel=0, control=int(ev["cc"]), value=cc_val)))
            max_end_s = max(max_end_s, t_on)
            continue
        if "pitchwheel" in ev:
            pw = max(-8192, min(8191, int(ev["pitchwheel"])))
            raw.append((t_on, 1, mido.Message("pitchwheel", channel=0, pitch=pw)))
            max_end_s = max(max_end_s, t_on)
            continue

        dur_s = max(0.03, float(ev.get("dur", 1.0)) * sec_per_beat)
        vel = max(1, min(127, int(ev.get("vel", 85))))

        pitches: list[int] = []
        if "chord" in ev:
            pitches = [parse_pitch(p, is_drums=is_drums) for p in ev["chord"]]
        elif "notes" in ev:
            pitches = [parse_pitch(p, is_drums=is_drums) for p in ev["notes"]]
        elif "note" in ev:
            pitches = [parse_pitch(ev["note"], is_drums=is_drums)]
        elif "hit" in ev:
            pitches = [parse_pitch(ev["hit"], is_drums=True)]

        strum_s = float(ev.get("strum_ms", 0.0)) / 1000.0
        for idx, midi_note in enumerate(pitches):
            t_n_on = max(0.0, t_on + idx * strum_s)
            t_n_off = t_n_on + dur_s
            raw.append((t_n_on, 3, mido.Message("note_on", channel=0, note=midi_note, velocity=vel)))
            raw.append((t_n_off, 2, mido.Message("note_off", channel=0, note=midi_note, velocity=0)))
            max_end_s = max(max_end_s, t_n_off)
            note_count += 1

    for pat in track.get("patterns", []):
        start_bar = int(pat.get("start_bar", 0))
        bars = int(pat.get("bars", 1))
        steps_per_bar = int(pat.get("steps_per_bar", 16))
        if steps_per_bar <= 0:
            raise ValueError(
                f"Invalid steps_per_bar={steps_per_bar!r} in track {track.get('name', '?')!r}: must be > 0"
            )
        step_beats = 4.0 / steps_per_bar
        base_vel = int(pat.get("vel", 92))
        swing = float(pat.get("swing", 0.0))
        for bar_i in range(bars):
            bar_beat0 = (start_bar + bar_i) * 4.0
            for hit_name, steps in pat.get("hits", {}).items():
                midi_note = parse_pitch(hit_name, is_drums=is_drums)
                for step_spec in steps:
                    if isinstance(step_spec, dict):
                        step_idx = float(step_spec["step"])
                        vel = int(step_spec.get("vel", base_vel))
                        off_s = float(step_spec.get("offset_ms", 0.0)) / 1000.0
                    else:
                        step_idx = float(step_spec)
                        vel = base_vel
                        off_s = 0.0
                    swing_shift = swing * step_beats if int(round(step_idx)) % 2 == 1 else 0.0
                    t_on = max(0.0, (bar_beat0 + step_idx * step_beats + swing_shift) * sec_per_beat + off_s)
                    t_off = t_on + max(0.06, step_beats * sec_per_beat * 0.85)
                    vel = max(1, min(127, vel))
                    raw.append((t_on, 3, mido.Message("note_on", channel=0, note=midi_note, velocity=vel)))
                    raw.append((t_off, 2, mido.Message("note_off", channel=0, note=midi_note, velocity=0)))
                    max_end_s = max(max_end_s, t_off)
                    note_count += 1

    if note_count == 0:
        return [], [], 0.0, 0

    raw.sort(key=lambda x: (x[0], x[1]))
    pb_msgs = [msg.copy(time=t_s + preroll_s) for t_s, _, msg in raw]
    midi_events = [(t_s, msg) for t_s, _, msg in raw]
    return pb_msgs, midi_events, max_end_s, note_count


def _slice_automation(lanes: list[dict[str, Any]], beat_lo: float, beat_hi: float) -> list[dict[str, Any]]:
    """Slice and shift automation lanes into [0, beat_hi - beat_lo] preserving boundary values."""
    sliced = []
    for lane in lanes:
        pts = lane.get("points", [])
        if not pts:
            continue
        param = str(lane.get("param", "")).strip().lower()
        is_freq = param in ("lowpass_hz", "lpf", "highpass_hz", "hpf")
        knots = sorted(
            (float(pt.get("beat", 0.0)) + float(pt.get("bar", 0.0)) * 4.0, float(pt["val"]))
            for pt in pts
        )
        xs = np.array([k[0] for k in knots], dtype=np.float64)
        ys = np.array([k[1] for k in knots], dtype=np.float64)

        def eval_at(b: float) -> float:
            if is_freq:
                return float(2.0 ** float(np.interp(b, xs, np.log2(np.maximum(ys, 20.0)))))
            return float(np.interp(b, xs, ys))

        new_pts = [{"beat": 0.0, "val": round(eval_at(beat_lo), 4)}]
        for b, v in knots:
            if beat_lo < b < beat_hi:
                new_pts.append({"beat": round(b - beat_lo, 4), "val": v})
        new_pts.append({"beat": round(beat_hi - beat_lo, 4), "val": round(eval_at(beat_hi), 4)})
        nlane = dict(lane)
        nlane["points"] = new_pts
        sliced.append(nlane)
    return sliced


def slice_score_for_audition(
    score: dict[str, Any], bar_start: float, bar_end: float, track_filter: str | None = None
) -> dict[str, Any]:
    """Extract a [bar_start, bar_end) slice shifted to bar 0 (events, patterns, automation & sections)."""
    if bar_end <= bar_start:
        raise ValueError(f"Invalid --bars slice: end ({bar_end}) must be > start ({bar_start})")
    out = dict(score)
    out["title"] = f"{score.get('title', 'audition')}-audition-b{int(bar_start)}-{int(bar_end)}"
    out["tail_s"] = min(float(score.get("tail_s", 2.0)), 2.0)
    beat_lo = bar_start * 4.0
    beat_hi = bar_end * 4.0

    # Slice & shift sections cleanly so Engineer's Ears section_arc matches the audition window
    if score.get("sections"):
        sorted_secs = sorted(score["sections"], key=lambda s: float(s.get("bar", 0)))
        new_secs = []
        active_before = None
        for sec in sorted_secs:
            b = float(sec.get("bar", 0))
            if b <= bar_start:
                active_before = sec
            elif b < bar_end:
                nsec = dict(sec)
                nsec["bar"] = round(b - bar_start, 4)
                new_secs.append(nsec)
        if active_before is not None:
            first_sec = dict(active_before)
            first_sec["bar"] = 0.0
            new_secs.insert(0, first_sec)
        out["sections"] = new_secs

    new_tracks = []
    for tr in score.get("tracks", []):
        if track_filter and tr.get("name", "").lower() != track_filter.lower():
            continue
        ntr = dict(tr)
        for key in ("events", "lyrics_events"):
            if key in tr:
                kept = []
                for ev in tr[key]:
                    b = float(ev.get("beat", 0.0)) + float(ev.get("bar", 0.0)) * 4.0
                    if beat_lo <= b < beat_hi:
                        nev = dict(ev)
                        nev.pop("bar", None)
                        nev["beat"] = round(b - beat_lo, 4)
                        kept.append(nev)
                ntr[key] = kept
        if "patterns" in tr:
            kpats = []
            for pat in tr["patterns"]:
                p0 = float(pat.get("start_bar", 0))
                p1 = p0 + float(pat.get("bars", 1))
                ov0 = max(p0, bar_start)
                ov1 = min(p1, bar_end)
                if ov1 > ov0:
                    npat = dict(pat)
                    npat["start_bar"] = int(round(ov0 - bar_start))
                    npat["bars"] = max(1, int(round(ov1 - ov0)))
                    kpats.append(npat)
            ntr["patterns"] = kpats
        if tr.get("automation"):
            ntr["automation"] = _slice_automation(tr["automation"], beat_lo, beat_hi)
        new_tracks.append(ntr)
    if track_filter and not new_tracks:
        available = [str(tr.get("name", "")) for tr in score.get("tracks", [])]
        raise ValueError(
            f"No track matched --track {track_filter!r}. Available tracks: {available}"
        )
    out["tracks"] = new_tracks
    return out


# ---------------------------------------------------------------------------
# Export Helpers (MIDI, MP3, Optional B64 Transfer Chunks, Self Moments)
# ---------------------------------------------------------------------------


def export_multitrack_midi(
    out_path: Path,
    bpm: float,
    track_midi_list: list[tuple[str, int, bool, list[tuple[float, mido.Message]]]],
) -> None:
    tpq = 480
    tempo = mido.bpm2tempo(bpm)
    mid = mido.MidiFile(type=1, ticks_per_beat=tpq)
    meta_tr = mido.MidiTrack()
    meta_tr.append(mido.MetaMessage("set_tempo", tempo=tempo, time=0))
    mid.tracks.append(meta_tr)

    next_ch = 0
    for name, gm_prog, is_drums, events in track_midi_list:
        if is_drums:
            ch = 9
        else:
            if next_ch == 9:
                next_ch = 10
            ch = min(next_ch, 15)
            next_ch += 1
        tr = mido.MidiTrack()
        tr.append(mido.MetaMessage("track_name", name=name, time=0))
        if not is_drums:
            tr.append(mido.Message("program_change", channel=ch, program=gm_prog, time=0))
        abs_ticks = sorted(
            [(max(0, int(round(mido.second2tick(t_s, tpq, tempo)))), msg.copy(channel=ch, time=0)) for t_s, msg in events],
            key=lambda x: x[0],
        )
        prev = 0
        for tick, msg in abs_ticks:
            tr.append(msg.copy(time=max(0, tick - prev)))
            prev = tick
        tr.append(mido.MetaMessage("end_of_track", time=0))
        mid.tracks.append(tr)
    mid.save(str(out_path))


def write_self_moments(out_path: Path, score: dict[str, Any]) -> int:
    now_s = time.time()
    title = score.get("title", "untitled")
    feeling = score.get("target_feeling", "open")
    why = score.get("why", "composing in erza-studio")
    bpm = float(score.get("bpm", 100))

    moments = [
        {
            "ts": round(now_s, 3),
            "source": "self",
            "stimulus": "self_mirror_playback",
            "why": f"composed '{title}' in erza-studio aiming for '{feeling}' — {why}",
            "uncertainty": 0.10,
            "surprise": 0.45,
            "pushes": {"drive": 0.40, "wonder": 0.30, "pull": 0.25},
            "colour": score.get("colour", "warm amber over dark wood"),
            "texture": score.get("texture", "fresh ink"),
            "novelty": 0.55,
            "lastness": 1.0,
        }
    ]
    sec_per_beat = 60.0 / bpm
    for idx, sec in enumerate(score.get("sections", [])):
        t_sec = float(sec.get("bar", 0)) * 4.0 * sec_per_beat
        moments.append(
            {
                "ts": round(now_s + t_sec + 0.01 * (idx + 1), 3),
                "source": "self",
                "stimulus": f"compose_{slugify(sec.get('name', 'section'))}",
                "why": f"section '{sec.get('name', 'section')}' — {sec.get('intent', feeling)}",
                "uncertainty": 0.20,
                "surprise": 0.40,
                "pushes": {},
                "novelty": 0.45,
                "lastness": 1.5 if sec.get("name", "").lower() == "outro" else 1.0,
            }
        )
    with out_path.open("w", encoding="utf-8") as f:
        for m in moments:
            f.write(json.dumps(m, ensure_ascii=False) + "\n")
    return len(moments)


def export_mp3_and_chunks(wav_path: Path, mp3_path: Path, make_b64_chunks: bool = False) -> dict[str, Any]:
    res = subprocess.run(
        ["ffmpeg", "-y", "-v", "error", "-i", str(wav_path), "-codec:a", "libmp3lame", "-b:a", "160k", str(mp3_path)],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0 or not mp3_path.is_file():
        return {"mp3_error": res.stderr.strip()}
    info: dict[str, Any] = {"mp3": str(mp3_path), "mp3_bytes": mp3_path.stat().st_size}
    if make_b64_chunks:
        chunk_dir = wav_path.parent / "transfer_b64"
        chunk_dir.mkdir(exist_ok=True)
        b64 = base64.b64encode(mp3_path.read_bytes())
        step = 200_000
        parts = 0
        for i, off in enumerate(range(0, len(b64), step)):
            (chunk_dir / f"{mp3_path.stem}.b64.part{i:02d}").write_bytes(b64[off : off + step])
            parts += 1
        info["b64_chunk_dir"] = str(chunk_dir)
        info["b64_parts"] = parts
    return info


# ---------------------------------------------------------------------------
# Core Production Pipeline (`produce` / `audition`)
# ---------------------------------------------------------------------------


def produce_score_dict(
    score: dict[str, Any],
    render_dir: Path,
    genre: str | None = None,
    make_mp3: bool = False,
    make_b64_chunks: bool = False,
    run_mirror: bool = False,
    full_ears: bool = False,
    run_sandbox_heart: bool = False,
    guide_vocals: bool = False,
) -> dict[str, Any]:
    t_start = time.time()
    title = score.get("title", "untitled")
    slug = slugify(title)
    bpm = float(score.get("bpm", 100.0))
    if not math.isfinite(bpm) or bpm <= 0:
        raise ValueError(f"Invalid bpm={bpm!r}: bpm must be a finite number > 0")
    tail_s = float(score.get("tail_s", 3.0))
    preroll_s = 0.15
    genre_key = (genre or score.get("genre") or "pop").lower()

    tracks = score.get("tracks", [])
    if not tracks:
        raise ValueError("Score must define at least one track in 'tracks'")

    stems_dir = render_dir / "stems"
    stems_dir.mkdir(parents=True, exist_ok=True)

    # Pass 1: plan all tracks, disambiguate duplicate names & stem slugs, and measure total duration
    planned = []
    used_names: set[str] = set()
    used_slugs: set[str] = set()
    piece_end_s = 1.0
    sec_per_beat = 60.0 / bpm

    for tr in tracks:
        if tr.get("mute"):
            continue
        base_name = str(tr.get("name", tr.get("instrument", "track")))
        name = base_name
        if name in used_names:
            cnt = 2
            while f"{base_name}-{cnt}" in used_names:
                cnt += 1
            name = f"{base_name}-{cnt}"
        used_names.add(name)

        base_slug = slugify(name)
        stem_slug = base_slug
        if stem_slug in used_slugs:
            scnt = 2
            while f"{base_slug}-{scnt}" in used_slugs:
                scnt += 1
            stem_slug = f"{base_slug}-{scnt}"
        used_slugs.add(stem_slug)

        inst_spec = str(tr.get("instrument", "piano")).strip()
        low = inst_spec.lower()

        if low == "erza-voice" or low.startswith("voice:"):
            v_events = list(tr.get("lyrics_events", [])) + list(tr.get("events", []))
            if not v_events:
                print(f"  [skip] {name} (0 events)", flush=True)
                continue
            v_end = max(
                (float(ev.get("beat", 0.0)) + float(ev.get("bar", 0.0)) * 4.0 + float(ev.get("dur", 1.0))) * sec_per_beat
                for ev in v_events
            )
            piece_end_s = max(piece_end_s, v_end)
            planned.append((tr, name, stem_slug, inst_spec, "vocal_booth", 52, False, None, None, None))
        elif low.startswith("sample:") or low == "kit":
            if not tr.get("events") and not tr.get("patterns"):
                print(f"  [skip] {name} (0 events)", flush=True)
                continue
            s_end = 0.0
            for ev in tr.get("events", []):
                b = float(ev.get("beat", 0.0)) + float(ev.get("bar", 0.0)) * 4.0
                s_end = max(s_end, (b + float(ev.get("dur", 1.0))) * sec_per_beat)
            for pat in tr.get("patterns", []):
                spb = int(pat.get("steps_per_bar", 16))
                if spb <= 0:
                    raise ValueError(
                        f"Invalid steps_per_bar={spb!r} in sample track {name!r}: must be > 0"
                    )
                s_end = max(s_end, (float(pat.get("start_bar", 0)) + float(pat.get("bars", 1))) * 4.0 * sec_per_beat)
            piece_end_s = max(piece_end_s, s_end)
            planned.append((tr, name, stem_slug, inst_spec, "sampler", 0, True, None, None, None))
        elif low.startswith("surge:") or low.endswith(".fxp"):
            pb_msgs, midi_events, tr_end, n_notes = compile_track_events(tr, bpm, [], False, preroll_s)
            if n_notes == 0:
                print(f"  [skip] {name} (0 notes)", flush=True)
                continue
            piece_end_s = max(piece_end_s, tr_end)
            planned.append(
                (tr, name, stem_slug, inst_spec, "surge", 81, False, resolve_surge_patch(inst_spec), pb_msgs, midi_events)
            )
        elif low.endswith(".sfz"):
            is_d = bool(tr.get("is_drums", False))
            pb_msgs, midi_events, tr_end, n_notes = compile_track_events(tr, bpm, [], is_d, preroll_s)
            if n_notes == 0:
                print(f"  [skip] {name} (0 notes)", flush=True)
                continue
            piece_end_s = max(piece_end_s, tr_end)
            sfz_path = resolve_sfz_path(inst_spec)
            planned.append(
                (tr, name, stem_slug, inst_spec, "sfz", int(tr.get("gm_program", 0)), is_d, sfz_path, pb_msgs, midi_events)
            )
        else:
            if low not in SFZ_INSTRUMENTS:
                raise ValueError(
                    f"Unknown instrument {inst_spec!r}. Use an SFZ key {sorted(SFZ_INSTRUMENTS)}, "
                    "'surge:<Category>/<Patch>', 'sample:<file>', 'kit', or 'erza-voice'."
                )
            meta = SFZ_INSTRUMENTS[low]
            is_d = bool(meta.get("is_drums", False))
            pb_msgs, midi_events, tr_end, n_notes = compile_track_events(
                tr, bpm, list(meta.get("default_cc", [])), is_d, preroll_s
            )
            if n_notes == 0:
                print(f"  [skip] {name} (0 notes)", flush=True)
                continue
            piece_end_s = max(piece_end_s, tr_end)
            planned.append(
                (tr, name, stem_slug, inst_spec, "sfz", int(meta["gm_program"]), is_d, Path(meta["sfz"]), pb_msgs, midi_events)
            )

    total_render_s = preroll_s + piece_end_s + tail_s
    total_samples = int(round(total_render_s * SAMPLE_RATE))
    preroll_samples = int(round(preroll_s * SAMPLE_RATE))

    raw_stems: dict[str, np.ndarray] = {}
    stem_meta: list[tuple[dict[str, Any], str, str, str, str, int, float]] = []
    midi_export_tracks = []
    vocal_track_names: set[str] = set()
    sample_audio_cache: dict[tuple[Any, ...], np.ndarray] = {}

    print(
        f"=== Erza Studio v2: producing '{title}' ({bpm:.1f} BPM, genre={genre_key}, {piece_end_s:.1f}s + {tail_s:.1f}s tail, {len(planned)} active tracks) ===",
        flush=True,
    )

    with StudioEnginePool() as pool:
        # Pass 2: render every active track + per-track FX & automation
        for tr, name, stem_slug, inst_spec, kind, gm_prog, is_d, asset_path, pb_msgs, midi_events in planned:
            t0 = time.time()
            if kind == "vocal_booth":
                vocal_track_names.add(name)
                raw_audio, v_midi, ev_count = render_vocal_track(
                    tr, bpm, total_samples, SAMPLE_RATE, parse_pitch, pool=pool, preroll_s=preroll_s, guide_fallback=guide_vocals
                )
                midi_export_tracks.append((name, gm_prog, False, v_midi))
                asset_str = "vocal-booth"
            elif kind == "sampler":
                raw_audio, ev_count = render_sample_track(
                    tr, bpm, total_samples, SAMPLE_RATE, preroll_s=preroll_s, audio_cache=sample_audio_cache
                )
                asset_str = inst_spec
            else:
                ev_count = len(midi_events)
                raw_audio = (
                    pool.render_sfz(asset_path, pb_msgs, total_render_s)
                    if kind == "sfz"
                    else pool.render_surge(asset_path, pb_msgs, total_render_s, tr.get("params"))
                )
                midi_export_tracks.append((name, gm_prog, is_d, midi_events))
                asset_str = str(asset_path)

            stereo = ensure_stereo(raw_audio)
            if stereo.shape[1] < total_samples:
                stereo = np.pad(stereo, ((0, 0), (0, total_samples - stereo.shape[1])))
            else:
                stereo = stereo[:, :total_samples]

            proc = apply_track_fx(stereo, tr.get("mix", {}), bpm=bpm, sr=SAMPLE_RATE, pool=pool)
            if tr.get("automation"):
                proc = apply_automation(proc, tr["automation"], bpm=bpm, sr=SAMPLE_RATE, preroll_s=preroll_s)

            raw_stems[name] = proc
            stem_meta.append((tr, name, stem_slug, inst_spec, asset_str, ev_count, time.time() - t0))

        # Pass 3: cross-track sidechain ducking
        for tr, name, *_ in stem_meta:
            sc = tr.get("mix", {}).get("sidechain")
            if sc:
                for sc_cfg in (sc if isinstance(sc, list) else [sc]):
                    src_name = sc_cfg.get("source")
                    if src_name in raw_stems:
                        raw_stems[name] = apply_sidechain(raw_stems[name], raw_stems[src_name], sc_cfg, SAMPLE_RATE)
                        print(f"  [sidechain] '{src_name}' -> ducking '{name}' ({sc_cfg.get('amount_db', 6.0)} dB)", flush=True)

        # Pass 4: sum mix & export stems
        mix_buf = np.zeros((2, total_samples), dtype=np.float32)
        inst_buf = np.zeros((2, total_samples), dtype=np.float32)
        vox_buf = np.zeros((2, total_samples), dtype=np.float32)
        clean_stems: dict[str, np.ndarray] = {}
        track_stats = []

        for tr, name, stem_slug, inst_spec, asset_str, ev_count, dt in stem_meta:
            audio = raw_stems[name]
            mix_buf += audio
            if name in vocal_track_names or any(w in name.lower() for w in ("vocal", "voice", "hum")):
                vox_buf += audio
            else:
                inst_buf += audio

            stem_clean = audio[:, preroll_samples:]
            clean_stems[name] = stem_clean
            stem_path = stems_dir / f"{stem_slug}.wav"
            sf.write(str(stem_path), stem_clean.T, SAMPLE_RATE, subtype="PCM_24")

            peak_db = 20.0 * math.log10(max(float(np.max(np.abs(stem_clean))), 1e-7))
            rms_db = 20.0 * math.log10(max(float(np.sqrt(np.mean(stem_clean.astype(np.float64) ** 2))), 1e-7))
            print(
                f"  [ok] {name:<16} ({inst_spec:<28}) {dt:5.2f}s | peak={peak_db:5.1f} dBFS | rms={rms_db:5.1f} dBFS",
                flush=True,
            )
            track_stats.append(
                {
                    "name": name,
                    "instrument": inst_spec,
                    "asset": asset_str,
                    "events": ev_count,
                    "render_s": round(dt, 2),
                    "peak_dbfs": round(peak_db, 2),
                    "rms_dbfs": round(rms_db, 2),
                    "stem_wav": str(stem_path),
                }
            )

        master_res = master_bus(
            mix_buf[:, preroll_samples:],
            score.get("master", {}),
            genre=genre_key,
            sr=SAMPLE_RATE,
            pool=pool,
            return_lufs_powers=True,
        )
        if isinstance(master_res, tuple):
            master_clean, master_lufs_powers = master_res
        else:
            master_clean, master_lufs_powers = master_res, None
        master_wav = render_dir / f"{slug}.wav"
        sf.write(str(master_wav), master_clean.T, SAMPLE_RATE, subtype="PCM_24")

        extra_exports: dict[str, str] = {}
        if vocal_track_names:
            inst_master = master_bus(
                inst_buf[:, preroll_samples:], score.get("master", {}), genre=genre_key, sr=SAMPLE_RATE, pool=pool
            )
            inst_wav = render_dir / f"{slug}-instrumental.wav"
            sf.write(str(inst_wav), inst_master.T, SAMPLE_RATE, subtype="PCM_24")
            vox_wav = render_dir / f"{slug}-acapella.wav"
            sf.write(str(vox_wav), vox_buf[:, preroll_samples:].T, SAMPLE_RATE, subtype="PCM_24")
            extra_exports["instrumental_wav"] = str(inst_wav)
            extra_exports["acapella_wav"] = str(vox_wav)

        midi_path = render_dir / f"{slug}.mid"
        export_multitrack_midi(midi_path, bpm=bpm, track_midi_list=midi_export_tracks)

        self_moments_path = render_dir / "self_moments.jsonl"
        n_self = write_self_moments(self_moments_path, score)

        meters = analyze_mix(
            master_clean,
            clean_stems,
            sr=SAMPLE_RATE,
            genre=genre_key,
            sections=score.get("sections"),
            bpm=bpm,
            precomputed_lufs_powers=master_lufs_powers,
        )

        transfer_info = {}
        if make_mp3 or make_b64_chunks:
            transfer_info = export_mp3_and_chunks(master_wav, render_dir / f"{slug}.mp3", make_b64_chunks=make_b64_chunks)

        wall_s = time.time() - t_start
        report: dict[str, Any] = {
            "schema_version": 2,
            "title": title,
            "slug": slug,
            "genre": genre_key,
            "target_feeling": score.get("target_feeling"),
            "why": score.get("why"),
            "bpm": bpm,
            "duration_s": round(master_clean.shape[1] / SAMPLE_RATE, 2),
            "sample_rate": SAMPLE_RATE,
            "master_wav": str(master_wav),
            "midi_file": str(midi_path),
            "self_moments_jsonl": str(self_moments_path),
            "self_moments_count": n_self,
            "master_peak_dbfs": meters["peak_dbfs"],
            "master_rms_dbfs": meters["rms_dbfs"],
            "master_lufs": meters["integrated_lufs"],
            "render_wall_s": round(wall_s, 2),
            "extra_exports": extra_exports,
            "transfer": transfer_info,
            "engineers_ears": meters,
            "tracks": track_stats,
        }
        report_path = render_dir / "render_report.json"
        report_path.write_text(json.dumps(report, indent=2), encoding="utf-8")

        print(
            f"=== Master Ready ({wall_s:.1f}s) -> {master_wav} | {meters['integrated_lufs']:.1f} LUFS | "
            f"peak={meters['peak_dbfs']:.1f} dBFS | width={meters['stereo']['stereo_width']:.2f} ===",
            flush=True,
        )
        if meters["engineer_notes"]:
            print("  Engineer's Ears notes:", flush=True)
            for note in meters["engineer_notes"]:
                print(f"    - {note}", flush=True)
        if meters["masking_alerts"]:
            print("  Masking alerts:", flush=True)
            for alert in meters["masking_alerts"]:
                print(f"    ! {alert['suggestion']}", flush=True)

        if run_mirror or full_ears:
            mirror_report = run_mirror_hum(
                master_wav,
                label=f"mirror-{slug}",
                context=f"Erza listening back to '{title}' (target: {score.get('target_feeling', 'open')})",
                full_ears=full_ears,
                sandbox_heart=run_sandbox_heart,
                sections=score.get("sections"),
                bpm=bpm,
                target_feeling=score.get("target_feeling"),
            )
            if mirror_report is not None:
                report["mirror_feeling_report"] = mirror_report
                report_path.write_text(json.dumps(report, indent=2), encoding="utf-8")

    return report


# ---------------------------------------------------------------------------
# Subcommand Handlers
# ---------------------------------------------------------------------------


def _read_jsonl_records(path: Path | None) -> list[dict[str, Any]]:
    if path is None or not path.is_file():
        return []
    records: list[dict[str, Any]] = []
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line:
            continue
        try:
            obj = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(obj, dict):
            records.append(obj)
    return records


def _target_feeling_matches(feeling_name: str, target_feeling: str) -> bool:
    norm_name = re.sub(r"[^a-z0-9]+", " ", feeling_name.lower()).strip()
    norm_target = re.sub(r"[^a-z0-9]+", " ", target_feeling.lower()).strip()
    if not norm_name or not norm_target:
        return False
    return norm_name == norm_target or norm_target in norm_name or norm_name in norm_target


def build_mirror_feeling_report(
    transitions_path: Path | None,
    spans_path: Path | None,
    sections: list[dict[str, Any]] | None = None,
    bpm: float = 100.0,
    target_feeling: str | None = None,
    label: str = "",
) -> dict[str, Any]:
    """Parse sandboxed erza-heart feed JSONL outputs and correlate against score sections and target_feeling."""
    transitions = _read_jsonl_records(transitions_path)
    spans = _read_jsonl_records(spans_path)

    span_summary: dict[str, Any] | None = None
    if spans:
        last_span = spans[-1]
        span_summary = {
            "label": str(last_span.get("label", label)),
            "wall_s": round(float(last_span.get("wall_s", 0.0)), 3),
            "tau_rings": round(float(last_span.get("tau_rings", 0.0)), 3),
            "dilation": round(float(last_span.get("dilation", 1.0)), 4),
        }

    # Normalize timestamps relative to song start if epoch timestamps were emitted
    raw_ts = [float(t.get("ts", 0.0)) for t in transitions]
    ts_offset = raw_ts[0] if raw_ts and raw_ts[0] >= 1_000_000_000.0 else 0.0
    rel_transitions: list[tuple[float, dict[str, Any]]] = [
        (max(0.0, float(t.get("ts", 0.0)) - ts_offset), t) for t in transitions
    ]

    # Build section windows in seconds
    sec_windows: list[tuple[dict[str, Any], float, float]] = []
    if sections and bpm > 0 and math.isfinite(bpm):
        sec_per_bar = (60.0 / bpm) * 4.0
        sorted_secs = sorted(sections, key=lambda s: float(s.get("bar", 0.0)))
        max_ts = max((t_s for t_s, _ in rel_transitions), default=0.0)
        for idx, sec in enumerate(sorted_secs):
            t0 = max(0.0, float(sec.get("bar", 0.0)) * sec_per_bar)
            if idx + 1 < len(sorted_secs):
                t1 = max(t0, float(sorted_secs[idx + 1].get("bar", 0.0)) * sec_per_bar)
            else:
                t1 = max(t0, max_ts)
            sec_windows.append((sec, t0, t1))

    def section_name_for_ts(t_s: float) -> str | None:
        for idx, (sec, t0, t1) in enumerate(sec_windows):
            is_last = idx == len(sec_windows) - 1
            if (t0 <= t_s < t1) or (is_last and t_s >= t0):
                return str(sec.get("name", f"section-{idx}"))
        return None

    feeling_stats: dict[str, dict[str, float]] = {}
    dial_peaks: dict[str, float] = {}
    flood_alerts: list[dict[str, Any]] = []
    target_shares: list[float] = []
    target_hits = 0
    clean_target = target_feeling.strip() if isinstance(target_feeling, str) and target_feeling.strip() else None

    for t_s, tr in rel_transitions:
        post_now = tr.get("post_now")
        if isinstance(post_now, dict):
            for dial_k, dial_v in post_now.items():
                if isinstance(dial_v, (int, float)) and math.isfinite(dial_v):
                    prev = dial_peaks.get(dial_k)
                    if prev is None or float(dial_v) > prev:
                        dial_peaks[dial_k] = float(dial_v)

        if bool(tr.get("flooded", False)):
            flood_alerts.append(
                {
                    "ts": round(t_s, 3),
                    "stimulus": tr.get("stimulus"),
                    "section": section_name_for_ts(t_s),
                }
            )

        best_target_in_tr = 0.0
        for reading in tr.get("top_feelings") or []:
            if not isinstance(reading, dict):
                continue
            fname = str(reading.get("name", "")).strip()
            if not fname:
                continue
            share = float(reading.get("share", 0.0))
            st = feeling_stats.setdefault(fname, {"sum": 0.0, "peak": 0.0, "count": 0.0})
            st["sum"] += share
            st["peak"] = max(st["peak"], share)
            st["count"] += 1.0
            if clean_target and _target_feeling_matches(fname, clean_target):
                best_target_in_tr = max(best_target_in_tr, share)

        if clean_target:
            target_shares.append(best_target_in_tr)
            if best_target_in_tr > 0.0:
                target_hits += 1

    n_tr = len(rel_transitions)
    top_perceived = sorted(
        (
            {
                "name": fname,
                "avg_share": round(st["sum"] / max(1, n_tr), 4),
                "peak_share": round(st["peak"], 4),
                "count": int(st["count"]),
            }
            for fname, st in feeling_stats.items()
        ),
        key=lambda item: (-item["avg_share"], -item["peak_share"], item["name"]),
    )[:8]

    target_peak = round(max(target_shares), 4) if target_shares else 0.0
    target_avg = round(sum(target_shares) / len(target_shares), 4) if target_shares else 0.0
    target_match_score = round(0.5 * target_peak + 0.5 * target_avg, 4) if clean_target and target_shares else 0.0

    section_reports: list[dict[str, Any]] = []
    for idx, (sec, t0, t1) in enumerate(sec_windows):
        is_last = idx == len(sec_windows) - 1
        sec_trs = [
            tr
            for t_s, tr in rel_transitions
            if (t0 <= t_s < t1) or (is_last and t_s >= t0)
        ]
        sec_feelings: dict[str, dict[str, float]] = {}
        sec_dials: dict[str, float] = {}
        sec_flooded = False
        sec_target_shares: list[float] = []

        for tr in sec_trs:
            if bool(tr.get("flooded", False)):
                sec_flooded = True
            post_now = tr.get("post_now")
            if isinstance(post_now, dict):
                for dk, dv in post_now.items():
                    if isinstance(dv, (int, float)) and math.isfinite(dv):
                        prev = sec_dials.get(dk)
                        if prev is None or float(dv) > prev:
                            sec_dials[dk] = float(dv)
            best_t = 0.0
            for reading in tr.get("top_feelings") or []:
                if not isinstance(reading, dict):
                    continue
                fname = str(reading.get("name", "")).strip()
                if not fname:
                    continue
                share = float(reading.get("share", 0.0))
                st = sec_feelings.setdefault(fname, {"sum": 0.0, "peak": 0.0})
                st["sum"] += share
                st["peak"] = max(st["peak"], share)
                if clean_target and _target_feeling_matches(fname, clean_target):
                    best_t = max(best_t, share)
            if clean_target:
                sec_target_shares.append(best_t)

        sec_top = sorted(
            (
                {
                    "name": fname,
                    "avg_share": round(st["sum"] / max(1, len(sec_trs)), 4),
                    "peak_share": round(st["peak"], 4),
                }
                for fname, st in sec_feelings.items()
            ),
            key=lambda item: (-item["avg_share"], -item["peak_share"], item["name"]),
        )[:3]

        sec_t_score = (
            round(0.5 * max(sec_target_shares) + 0.5 * (sum(sec_target_shares) / len(sec_target_shares)), 4)
            if clean_target and sec_target_shares
            else 0.0
        )
        section_reports.append(
            {
                "name": str(sec.get("name", f"section-{idx}")),
                "intent": sec.get("intent"),
                "start_s": round(t0, 2),
                "end_s": round(t1, 2),
                "transition_count": len(sec_trs),
                "top_feelings": sec_top,
                "dial_peaks": {k: round(v, 4) for k, v in sorted(sec_dials.items())},
                "flooded": sec_flooded,
                "target_match_score": sec_t_score,
            }
        )

    return {
        "label": label,
        "target_feeling": clean_target,
        "transition_count": n_tr,
        "span": span_summary,
        "top_perceived_feelings": top_perceived,
        "target_feeling_match": {
            "target": clean_target,
            "matched": target_hits > 0,
            "match_score": target_match_score,
            "peak_share": target_peak,
            "avg_share": target_avg,
            "hits": target_hits,
        },
        "dial_peaks": {k: round(v, 4) for k, v in sorted(dial_peaks.items())},
        "flooded": len(flood_alerts) > 0,
        "flooded_count": len(flood_alerts),
        "flood_alerts": flood_alerts,
        "sections": section_reports,
    }


def run_mirror_hum(
    audio_path: Path,
    label: str,
    context: str | None = None,
    full_ears: bool = False,
    sandbox_heart: bool = False,
    sections: list[dict[str, Any]] | None = None,
    bpm: float = 100.0,
    target_feeling: str | None = None,
) -> dict[str, Any] | None:
    if not EARS_EXE.is_file():
        raise FileNotFoundError(f"erza-ears.exe not found at {EARS_EXE}")
    cmd = [
        str(EARS_EXE),
        str(audio_path),
        "--label",
        label,
        "--signatures-dir",
        str(HEART_V2_DIR / "crates" / "erza-heart"),
        "--outbox",
        str(HEART_V2_DIR / "outbox"),
    ]
    if context:
        cmd.extend(["--context", context])
    if full_ears:
        cmd.extend(["--models-dir", str(HEART_V2_DIR / "models")])

    print(
        f"=== Studio Monitors (Mirror Hum): {audio_path.name} ({'FULL CUDA ONNX' if full_ears else 'fast DSP'}) ===",
        flush=True,
    )
    res = subprocess.run(cmd, cwd=str(HEART_V2_DIR), text=True, capture_output=True)
    print(res.stdout, end="")
    if res.stderr:
        print(res.stderr, end="", file=sys.stderr)
    if res.returncode != 0:
        raise RuntimeError(f"erza-ears failed with exit code {res.returncode}")

    if sandbox_heart and HEART_EXE.is_file():
        m = re.search(r"manifest:\s*(.+)", res.stdout)
        if m:
            raw_mpath = m.group(1).strip()
            mpath = Path(raw_mpath)
            if not mpath.is_absolute():
                mpath = HEART_V2_DIR / mpath
            mpath = ensure_within_roots(mpath, (HEART_V2_DIR,), label="mirror manifest")
            manifest = json.loads(mpath.read_text(encoding="utf-8"))
            files = manifest.get("files") or []
            if not files or "filename" not in files[0]:
                raise ValueError(f"Mirror manifest {mpath} missing files[0].filename")
            rel_filename = validate_untrusted_relpath(
                str(files[0]["filename"]), label="mirror manifest filename"
            )
            outbox_dir = HEART_V2_DIR / "outbox"
            moments_abs = ensure_within_roots(
                outbox_dir / rel_filename, (outbox_dir,), label="mirror moments"
            )
            print(f"=== Sandbox Heart Walk ({label}) ===", flush=True)
            with tempfile.TemporaryDirectory(prefix=f"erza-mirror-{slugify(label)}-") as sandbox_tmp:
                sandbox_dir = Path(sandbox_tmp)
                hres = subprocess.run(
                    [
                        str(HEART_EXE),
                        "--data-dir",
                        str(HEART_V2_DIR / "crates" / "erza-heart"),
                        "feed",
                        "--living",
                        str(moments_abs),
                        label,
                    ],
                    cwd=str(sandbox_dir),
                    text=True,
                )
                if hres.returncode == 0:
                    feed_runs_dir = sandbox_dir / "feed-runs"
                    transitions_path = feed_runs_dir / label / "transitions.jsonl"
                    spans_path = feed_runs_dir / label / "spans.jsonl"
                    if not transitions_path.is_file() and feed_runs_dir.is_dir():
                        found_tr = sorted(feed_runs_dir.rglob("transitions.jsonl"))
                        transitions_path = found_tr[0] if found_tr else None
                    if not spans_path.is_file() and feed_runs_dir.is_dir():
                        found_sp = sorted(feed_runs_dir.rglob("spans.jsonl"))
                        spans_path = found_sp[0] if found_sp else None
                    return build_mirror_feeling_report(
                        transitions_path=transitions_path,
                        spans_path=spans_path,
                        sections=sections,
                        bpm=bpm,
                        target_feeling=target_feeling,
                        label=label,
                    )
    return None


def build_catalog() -> Path:
    factory: dict[str, list[str]] = {}
    if SURGE_PATCHES_ROOT.exists():
        for p in sorted(SURGE_PATCHES_ROOT.rglob("*.fxp")):
            factory.setdefault(p.parent.name, []).append(p.stem)
    third_party: dict[str, list[str]] = {}
    if SURGE_3RDPARTY_ROOT.exists():
        for p in sorted(SURGE_3RDPARTY_ROOT.rglob("*.fxp")):
            rel_cat = str(p.parent.relative_to(SURGE_3RDPARTY_ROOT)).replace("\\", "/")
            third_party.setdefault(rel_cat, []).append(p.stem)

    sfz_entries = {
        k: {
            "role": v["role"],
            "range_midi": v["range"],
            "is_drums": bool(v.get("is_drums", False)),
            "sfz": str(v["sfz"]),
            "exists": Path(v["sfz"]).is_file(),
        }
        for k, v in SFZ_INSTRUMENTS.items()
    }
    vst_fx = {k: str(v) for k, v in sorted(discover_vst3_plugins(refresh=True).items())}
    samples = list_samples()
    vocal_status = get_vocal_booth_status()

    catalog = {
        "schema_version": 2,
        "studio_dir": str(STUDIO_DIR),
        "sfz_instruments": sfz_entries,
        "drum_hits": DRUM_NAME_MAP,
        "one_shot_samples_count": len(samples),
        "one_shot_samples": samples,
        "vst3_plugins": vst_fx,
        "vocal_booth": vocal_status,
        "surge_xt_factory_count": sum(len(v) for v in factory.values()),
        "surge_xt_3rdparty_count": sum(len(v) for v in third_party.values()),
        "surge_xt_factory": factory,
        "surge_xt_3rdparty": third_party,
    }
    out = STUDIO_DIR / "instruments-catalog.json"
    out.write_text(json.dumps(catalog, indent=2), encoding="utf-8")
    print(
        f"catalog: {len(sfz_entries)} SFZ | {catalog['surge_xt_factory_count'] + catalog['surge_xt_3rdparty_count']} Surge patches | "
        f"{len(samples)} samples | {len(vst_fx)} VST3 plugins -> {out}",
        flush=True,
    )
    return out


def cmd_browse(query: str, kind: str, limit: int) -> None:
    q = query.strip().lower()
    if kind in ("all", "sfz"):
        print("=== SFZ Multi-Sampled Studio Instruments ===")
        for k, v in SFZ_INSTRUMENTS.items():
            if not q or q in k or q in v["role"].lower():
                print(f"  {k:<16} {v['role']} (MIDI {v['range'][0]}-{v['range'][1]})")
    if kind in ("all", "surge"):
        print("=== Surge XT Synth Patches ===")
        hits = []
        for tag, root in (("factory", SURGE_PATCHES_ROOT), ("3rdparty", SURGE_3RDPARTY_ROOT)):
            if not root.exists():
                continue
            for p in sorted(root.rglob("*.fxp")):
                rel = str(p.relative_to(root)).replace("\\", "/").removesuffix(".fxp")
                if not q or q in rel.lower():
                    hits.append(f"surge:{rel}  [{tag}]")
        for h in hits[:limit]:
            print(f"  {h}")
        if len(hits) > limit:
            print(f"  ... ({len(hits) - limit} more — refine query or pass --limit)")
    if kind in ("all", "samples"):
        samples = [s for s in list_samples() if not q or q in s["rel_path"].lower()]
        print(f"=== One-Shot Samples ({len(samples)}) ===")
        for s in samples[:limit]:
            print(f"  sample:{s['rel_path']}")
    if kind in ("all", "fx"):
        plugins = discover_vst3_plugins()
        print(f"=== Installed VST3 Plugins ({len(plugins)}) ===")
        for k, v in sorted(plugins.items()):
            if not q or q in k:
                print(f"  {k:<28} -> {v}")
    if kind in ("all", "voices"):
        st = get_vocal_booth_status()
        print(f"=== Vocal Booth (installed={st['installed']}, active={st.get('active_voice')}) ===")
        for v in st["voices"]:
            marker = " (active)" if v.get("name") == st.get("active_voice") else ""
            print(f"  voice:{v['name']} -> {v['ref_wav']}{marker}")


def cmd_init_project(slug_raw: str, bpm: float, key: str, genre: str) -> None:
    slug = slugify(slug_raw)
    pdir = PROJECTS_DIR / slug
    pdir.mkdir(parents=True, exist_ok=True)
    score_path = pdir / "score-v1.json"
    notes_path = pdir / "notes.md"
    if not score_path.exists():
        starter = {
            "title": slug,
            "genre": genre,
            "key": key,
            "target_feeling": "",
            "why": "",
            "bpm": bpm,
            "tail_s": 3.5,
            "sections": [{"bar": 0, "name": "intro", "intent": ""}],
            "master": {"target_lufs": GENRE_TARGETS.get(genre, GENRE_TARGETS["pop"])["target_lufs"], "ceiling_db": -1.0},
            "tracks": [],
        }
        score_path.write_text(json.dumps(starter, indent=2), encoding="utf-8")
    if not notes_path.exists():
        notes_path.write_text(
            f"# Session Notes — {slug}\n\n- **Key:** {key}\n- **BPM:** {bpm}\n- **Genre:** {genre}\n- **Intent:** \n\n## Revision Log\n- v1: \n",
            encoding="utf-8",
        )
    print(f"studio: initialized project session -> {pdir}\n  Score: {score_path}\n  Notes: {notes_path}")


def cmd_export_release(project_or_render: Path, make_mp3: bool) -> None:
    cand = project_or_render if project_or_render.is_dir() else RENDERS_DIR / slugify(str(project_or_render))
    if not cand.is_dir():
        cand = PROJECTS_DIR / slugify(str(project_or_render)) / "render"
    if not cand.is_dir():
        raise FileNotFoundError(f"Rendered folder not found for {project_or_render}")

    report_path = cand / "render_report.json"
    raw_slug = json.loads(report_path.read_text(encoding="utf-8")).get("slug", cand.name) if report_path.is_file() else cand.name
    slug = slugify(str(raw_slug))
    EXPORTS_DIR.mkdir(parents=True, exist_ok=True)
    bundle = ensure_within_roots(
        EXPORTS_DIR / slug, (EXPORTS_DIR,), label="export bundle", allow_nonexistent=True
    )
    bundle.mkdir(parents=True, exist_ok=True)

    copied = []
    for f in cand.iterdir():
        if f.is_file() and f.suffix.lower() in {".wav", ".mp3", ".mid", ".json", ".jsonl", ".md"}:
            src = ensure_within_roots(f, (cand,), label="release artifact")
            dst = ensure_within_roots(bundle / f.name, (bundle,), label="export file", allow_nonexistent=True)
            shutil.copy2(src, dst)
            copied.append(f.name)
    if (cand / "stems").is_dir():
        src_stems = ensure_within_roots(cand / "stems", (cand,), label="stems directory")
        dst_stems = ensure_within_roots(bundle / "stems", (bundle,), label="export stems", allow_nonexistent=True)
        shutil.copytree(src_stems, dst_stems, dirs_exist_ok=True)
        copied.append("stems/")
    if make_mp3:
        wav = bundle / f"{slug}.wav"
        if wav.is_file() and not (bundle / f"{slug}.mp3").is_file():
            export_mp3_and_chunks(wav, bundle / f"{slug}.mp3", make_b64_chunks=False)
            copied.append(f"{slug}.mp3")
    print(f"studio: packaged release bundle -> {bundle} ({', '.join(copied)})")


# ---------------------------------------------------------------------------
# CLI Entry Point
# ---------------------------------------------------------------------------


def main() -> None:
    ap = argparse.ArgumentParser(description="Erza Studio v2 — Unified One-Door AI-DAW")
    sub = ap.add_subparsers(dest="cmd", required=True)

    p_br = sub.add_parser("browse", help="Search instruments, Surge patches, samples, VST3 FX & voices")
    p_br.add_argument("query", nargs="?", default="", help="Optional filter keyword")
    p_br.add_argument("--kind", choices=["all", "sfz", "surge", "samples", "fx", "voices"], default="all")
    p_br.add_argument("--limit", type=int, default=25)

    p_init = sub.add_parser("init", help="Create a new song project session under projects/<slug>/")
    p_init.add_argument("slug", help="Song slug / title")
    p_init.add_argument("--bpm", type=float, default=120.0)
    p_init.add_argument("--key", default="A minor")
    p_init.add_argument("--genre", choices=["edm", "pop", "ballad"], default="pop")

    p_aud = sub.add_parser("audition", help="Render a fast 2-4 bar soundcheck clip + meters")
    p_aud.add_argument("score", type=Path, help="Score JSON or project slug")
    p_aud.add_argument("--bars", default="0:4", help="Bar slice start:end (default 0:4)")
    p_aud.add_argument("--track", default=None, help="Solo a single track name")
    p_aud.add_argument("--guide-vocals", action="store_true")

    p_prod = sub.add_parser("produce", help="Render full track, stems, MIDI, meters & optional Mirror Hum")
    p_prod.add_argument("score", type=Path, help="Score JSON or project slug")
    p_prod.add_argument("--out-dir", type=Path, default=None)
    p_prod.add_argument("--genre", choices=["edm", "pop", "ballad"], default=None)
    p_prod.add_argument("--mp3", action="store_true", help="Also export 160k MP3")
    p_prod.add_argument("--b64-chunks", action="store_true", help="Export 200KB base64 MP3 chunks for transfer")
    p_prod.add_argument("--mirror", action="store_true", help="Run fast DSP Mirror Hum after render")
    p_prod.add_argument("--full-ears", action="store_true", help="Run full CUDA ONNX erza-ears after render")
    p_prod.add_argument("--sandbox-heart", action="store_true", help="Also run sandbox erza-heart feed on Mirror Hum")
    p_prod.add_argument("--guide-vocals", action="store_true", help="Render fast SFZ timing guide instead of GPU SoulX-Singer")

    p_mir = sub.add_parser("mirror", help="Listen back to any rendered WAV via erza-ears + optional sandbox heart")
    p_mir.add_argument("audio", type=Path, help="Path to WAV/MP3 or render folder/slug")
    p_mir.add_argument("--label", default=None)
    p_mir.add_argument("--context", default=None)
    p_mir.add_argument("--full-ears", action="store_true")
    p_mir.add_argument("--sandbox-heart", action="store_true")

    p_exp = sub.add_parser("export", help="Package a clean release bundle under exports/<slug>/")
    p_exp.add_argument("target", type=Path, help="Render folder or song slug")
    p_exp.add_argument("--mp3", action="store_true")

    p_vox = sub.add_parser("voice", help="Inspect Vocal Booth & SoulX-Singer status, or select active voice")
    p_vox.add_argument("action", choices=["status", "list", "select"], default="status", nargs="?")
    p_vox.add_argument("name", nargs="?", default=None, help="Voice name for 'voice select <name>'")

    sub.add_parser("catalog", help="Rebuild instruments-catalog.json")

    args = ap.parse_args()

    if args.cmd == "browse":
        cmd_browse(args.query, args.kind, args.limit)
    elif args.cmd == "init":
        cmd_init_project(args.slug, args.bpm, args.key, args.genre)
    elif args.cmd == "catalog":
        build_catalog()
    elif args.cmd == "voice":
        if args.action == "select":
            if not args.name:
                ap.error("voice select requires a voice <name> (see 'studio.py voice list')")
            registry = load_voices_registry()
            known = {str(v.get("name", "")).lower(): str(v.get("name", "")) for v in registry.get("voices", [])}
            chosen = known.get(args.name.strip().lower())
            if chosen is None:
                print(
                    f"studio voice select: unknown voice {args.name!r}. Known voices: {sorted(known.values())}",
                    file=sys.stderr,
                )
                raise SystemExit(2)
            registry["active_voice"] = chosen
            VOICES_REGISTRY.write_text(json.dumps(registry, indent=2), encoding="utf-8")
            print(f"studio voice select: active voice -> {chosen} (instrument 'erza-voice' now resolves to it)")
        elif args.action == "list":
            st = get_vocal_booth_status()
            print(f"Vocal Booth installed={st['installed']} active_voice={st.get('active_voice')}")
            for v in st["voices"]:
                marker = " (active)" if v.get("name") == st.get("active_voice") else ""
                print(f"  voice:{v['name']} -> {v.get('ref_wav')}{marker}")
        else:
            print(json.dumps(get_vocal_booth_status(), indent=2))
    elif args.cmd == "audition":
        parts = str(args.bars).split(":")
        if len(parts) != 2:
            ap.error(f"Invalid --bars {args.bars!r}: expected 'start:end' (two numbers separated by ':')")
        try:
            bar_start = float(parts[0])
            bar_end = float(parts[1])
        except ValueError:
            ap.error(f"Invalid --bars {args.bars!r}: start and end must be numbers (e.g. '0:4')")
        if not (math.isfinite(bar_start) and math.isfinite(bar_end)):
            ap.error(f"Invalid --bars {args.bars!r}: start and end must be finite numbers")
        score_path, _ = resolve_score_input(args.score)
        score = json.loads(score_path.read_text(encoding="utf-8"))
        try:
            sliced = slice_score_for_audition(score, bar_start, bar_end, track_filter=args.track)
        except ValueError as exc:
            ap.error(str(exc))
        out_dir = RENDERS_DIR / "_auditions" / slugify(sliced["title"])
        produce_score_dict(sliced, out_dir, make_mp3=True, guide_vocals=args.guide_vocals)
    elif args.cmd == "produce":
        score_path, proj_dir = resolve_score_input(args.score)
        score = json.loads(score_path.read_text(encoding="utf-8"))
        slug = slugify(score.get("title", score_path.stem))
        out_dir = args.out_dir or (proj_dir / "render" if proj_dir else RENDERS_DIR / slug)
        produce_score_dict(
            score,
            out_dir,
            genre=args.genre,
            make_mp3=args.mp3,
            make_b64_chunks=args.b64_chunks,
            run_mirror=args.mirror,
            full_ears=args.full_ears,
            run_sandbox_heart=args.sandbox_heart,
            guide_vocals=args.guide_vocals,
        )
    elif args.cmd == "mirror":
        audio = args.audio
        if not audio.is_file():
            s = slugify(str(audio))
            for cand_dir in (RENDERS_DIR / s, PROJECTS_DIR / s / "render"):
                if cand_dir.is_dir():
                    exact = cand_dir / f"{s}.wav"
                    if exact.is_file():
                        audio = exact
                        break
                    wavs = sorted(cand_dir.glob("*.wav"))
                    if wavs:
                        audio = wavs[0]
                        break
        if not audio.is_file():
            raise FileNotFoundError(f"Audio file not found: {args.audio}")
        lbl = args.label or f"mirror-{slugify(audio.stem)}"
        run_mirror_hum(audio, label=lbl, context=args.context, full_ears=args.full_ears, sandbox_heart=args.sandbox_heart)
    elif args.cmd == "export":
        cmd_export_release(args.target, make_mp3=args.mp3)


if __name__ == "__main__":
    main()
    clean_cli_exit(0)
