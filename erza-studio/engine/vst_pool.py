"""
Headless VST3 instrument & FX pool for Erza Studio v2.

Handles:
  - Plogue Sforzando VST3 (ARIA Engine) for all 18 local multi-sampled SFZ slots
  - Surge XT VST3 for all 3,008 factory + third-party .fxp synthesizer patches
  - External free VST3 effects auto-discovery (Dragonfly Reverb, ChowTapeModel,
    Airwindows Consolidated, Valhalla Supermassive, TDR Nova, TDR Kotelnikov, Surge XT FX)
"""

from __future__ import annotations

import gc
import struct
import time
import xml.etree.ElementTree as ET
from xml.sax.saxutils import escape as xml_escape
import zlib
from pathlib import Path
from typing import Any

import mido
import numpy as np
import pedalboard

from .security import (
    PathContainmentError,
    apply_plugin_params,
    ensure_within_roots,
    validate_untrusted_relpath,
)

STUDIO_DIR = Path(__file__).resolve().parent.parent
INSTRUMENTS_DIR = STUDIO_DIR / "instruments"
LOCAL_VST3_DIR = STUDIO_DIR / "vst3"
SYSTEM_VST3_DIR = Path(r"C:\Program Files\Common Files\VST3")

SFORZANDO_VST3 = (
    SYSTEM_VST3_DIR / "sforzando.vst3" / "Contents" / "x86_64-win" / "sforzando.vst3"
)
SURGE_XT_VST3 = (
    SYSTEM_VST3_DIR / "Surge Synth Team" / "Surge XT.vst3" / "Contents" / "x86_64-win" / "Surge XT.vst3"
)
SURGE_PATCHES_ROOT = Path(r"C:\ProgramData\Surge XT\patches_factory")
SURGE_3RDPARTY_ROOT = Path(r"C:\ProgramData\Surge XT\patches_3rdparty")

SAMPLE_RATE = 44100

# Curated SFZ instrument registry (all local CC0/free multi-sampled studio libraries)
SFZ_INSTRUMENTS: dict[str, dict[str, Any]] = {
    "piano": {
        "sfz": INSTRUMENTS_DIR / "salamander-piano" / "Salamander Grand Piano V3.sfz",
        "gm_program": 0,
        "role": "Yamaha C5 Concert Grand Piano (16 velocity layers)",
        "range": [21, 108],
        "default_cc": [(7, 110), (20, 64), (21, 50), (72, 64)],
    },
    "rhodes": {
        "sfz": INSTRUMENTS_DIR / "rhodes-mk1" / "jRhodes3c-looped-flac-sfz" / "_jRhodes-stereo-looped.sfz",
        "gm_program": 4,
        "role": "1977 Rhodes Mark I Stage 73 Electric Piano (stereo)",
        "range": [28, 100],
        "default_cc": [],
    },
    "drums": {
        "sfz": INSTRUMENTS_DIR / "virtuosity-drums" / "Programs" / "01-basic-kit.sfz",
        "gm_program": 0,
        "is_drums": True,
        "role": "Virtuosity Live Acoustic Drum Kit (basic multi-mic)",
        "range": [35, 66],
        "default_cc": [],
    },
    "drums_full": {
        "sfz": INSTRUMENTS_DIR / "virtuosity-drums" / "Programs" / "02-full-kit.sfz",
        "gm_program": 0,
        "is_drums": True,
        "role": "Virtuosity Live Acoustic Drum Kit (full kit)",
        "range": [35, 76],
        "default_cc": [],
    },
    "drums_kick": {
        "sfz": INSTRUMENTS_DIR / "virtuosity-drums" / "Programs" / "03-kick-mic.sfz",
        "gm_program": 0,
        "is_drums": True,
        "role": "Virtuosity Drums — isolated close kick mic",
        "range": [35, 36],
        "default_cc": [],
    },
    "drums_snare": {
        "sfz": INSTRUMENTS_DIR / "virtuosity-drums" / "Programs" / "04-snare-mic.sfz",
        "gm_program": 0,
        "is_drums": True,
        "role": "Virtuosity Drums — isolated close snare mic",
        "range": [37, 40],
        "default_cc": [],
    },
    "drums_oh": {
        "sfz": INSTRUMENTS_DIR / "virtuosity-drums" / "Programs" / "05-oh-mic.sfz",
        "gm_program": 0,
        "is_drums": True,
        "role": "Virtuosity Drums — stereo overhead mics",
        "range": [35, 76],
        "default_cc": [],
    },
    "drums_room": {
        "sfz": INSTRUMENTS_DIR / "virtuosity-drums" / "Programs" / "07-room-mic.sfz",
        "gm_program": 0,
        "is_drums": True,
        "role": "Virtuosity Drums — live studio room mics (layer under close kit)",
        "range": [35, 76],
        "default_cc": [],
    },
    "drums_vintage": {
        "sfz": INSTRUMENTS_DIR / "virtuosity-drums" / "Programs" / "08-vintage-mic.sfz",
        "gm_program": 0,
        "is_drums": True,
        "role": "Virtuosity Drums — warm vintage mono/character mic",
        "range": [35, 76],
        "default_cc": [],
    },
    "bass": {
        "sfz": INSTRUMENTS_DIR / "electric-bass" / "Programs" / "06-darkblack_pluck_warm.sfz",
        "gm_program": 33,
        "role": "Dark Black Electric Bass (warm plucked)",
        "range": [28, 67],
        "default_cc": [(90, 127), (105, 100)],
    },
    "bass_bright": {
        "sfz": INSTRUMENTS_DIR / "electric-bass" / "Programs" / "05-darkblack_pluck.sfz",
        "gm_program": 33,
        "role": "Dark Black Electric Bass (present plucked)",
        "range": [28, 67],
        "default_cc": [(90, 127), (105, 100)],
    },
    "bass_babyblue": {
        "sfz": INSTRUMENTS_DIR / "electric-bass" / "Programs" / "04-babyblue_warm.sfz",
        "gm_program": 33,
        "role": "Baby Blue Electric Bass (warm fingered)",
        "range": [28, 67],
        "default_cc": [],
    },
    "guitar": {
        "sfz": INSTRUMENTS_DIR / "clean-guitar" / "Programs" / "erza_shinyguitar.sfz",
        "gm_program": 25,
        "role": "Shiny Guitar (acoustic blend, cc100=0 acoustic / 127 electric)",
        "range": [36, 88],
        "default_cc": [(7, 110), (100, 0), (101, 115)],
    },
    "guitar_electric": {
        "sfz": INSTRUMENTS_DIR / "clean-guitar" / "Programs" / "erza_shinyguitar.sfz",
        "gm_program": 27,
        "role": "Shiny Guitar (clean electric blend)",
        "range": [36, 88],
        "default_cc": [(7, 110), (100, 127), (101, 115)],
    },
    "strings": {
        "sfz": INSTRUMENTS_DIR / "cello-strings" / "Programs" / "01- Bowed (velocity layer).sfz",
        "gm_program": 42,
        "role": "Bowed Solo Cello (velocity-layered expression)",
        "range": [36, 84],
        "default_cc": [],
    },
    "strings_plucked": {
        "sfz": INSTRUMENTS_DIR / "cello-strings" / "Programs" / "03- Plucked.sfz",
        "gm_program": 45,
        "role": "Pizzicato Plucked Cello",
        "range": [36, 84],
        "default_cc": [],
    },
    "vocal": {
        "sfz": INSTRUMENTS_DIR / "legato-vocal" / "Programs" / "01-no_legato_polyphonic_only_no_vibrato_a.sfz",
        "gm_program": 52,
        "role": "Sampled Vocal Vowel 'Ah' (polyphonic sustain)",
        "range": [50, 70],
        "default_cc": [(1, 80), (31, 100)],
    },
    "vocal_legato": {
        "sfz": INSTRUMENTS_DIR / "legato-vocal" / "Programs" / "09-complete_original_legato_a.sfz",
        "gm_program": 52,
        "role": "Sampled Legato Solo Vocal 'Ah' (expressive monophonic)",
        "range": [50, 70],
        "default_cc": [(1, 80), (31, 100)],
    },
}

DRUM_NAME_MAP: dict[str, int] = {
    "kick": 36, "bd": 36, "kick_alt": 35,
    "sidestick": 37, "rim": 37,
    "snare": 38, "sd": 38, "snare_off": 39, "rimshot": 40,
    "tom_low": 41, "hh": 42, "hihat": 42, "hh_closed": 42, "chh": 42,
    "tom_mid_low": 43, "hh_pedal": 44, "tom_mid": 45, "hh_open": 46, "ohh": 46,
    "tom_high": 48, "crash": 49, "ride": 51, "ride_bell": 53,
    "tamb": 54, "tambourine": 54, "splash": 55, "cowbell": 56, "crash2": 57,
}

# ---------------------------------------------------------------------------
# JUCE VC2! VST3 State Codec
# ---------------------------------------------------------------------------

JUCE_B64 = ".ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+"
JUCE_DEC = {ch: i for i, ch in enumerate(JUCE_B64)}


def juce_b64_decode(s: str) -> bytes:
    n_str, data = s.split(".", 1)
    size = int(n_str)
    out = bytearray(size)
    pos = i = 0
    while i < len(data) and pos < size:
        c0 = JUCE_DEC[data[i]] if i < len(data) else 0
        c1 = JUCE_DEC[data[i + 1]] if i + 1 < len(data) else 0
        c2 = JUCE_DEC[data[i + 2]] if i + 2 < len(data) else 0
        c3 = JUCE_DEC[data[i + 3]] if i + 3 < len(data) else 0
        i += 4
        if pos < size:
            out[pos] = ((c0 & 0x3F) | ((c1 & 0x03) << 6)) & 0xFF
            pos += 1
        if pos < size:
            out[pos] = (((c1 >> 2) & 0x0F) | ((c2 & 0x0F) << 4)) & 0xFF
            pos += 1
        if pos < size:
            out[pos] = (((c2 >> 4) & 0x03) | ((c3 & 0x3F) << 2)) & 0xFF
            pos += 1
    return bytes(out)


def juce_b64_encode(raw: bytes) -> str:
    size = len(raw)
    chars: list[str] = []
    i = 0
    while i < size:
        b0 = raw[i]
        b1 = raw[i + 1] if i + 1 < size else 0
        b2 = raw[i + 2] if i + 2 < size else 0
        chars.append(JUCE_B64[b0 & 0x3F])
        chars.append(JUCE_B64[((b0 >> 6) & 0x03) | ((b1 & 0x0F) << 2)])
        chars.append(JUCE_B64[((b1 >> 4) & 0x0F) | ((b2 & 0x03) << 4)])
        chars.append(JUCE_B64[(b2 >> 2) & 0x3F])
        i += 3
    return f"{size}." + "".join(chars)


def unpack_vc2(raw_state: bytes) -> tuple[ET.Element, bytes, bytes]:
    if raw_state[:4] != b"VC2!":
        raise ValueError("Unexpected VST3 state header (expected VC2!)")
    xml_len = struct.unpack("<I", raw_state[4:8])[0]
    root = ET.fromstring(raw_state[8 : 8 + xml_len].decode("utf-8"))
    comp_el = root.find("IComponent")
    if comp_el is None or not comp_el.text:
        raise ValueError("VST3 VC2! state missing IComponent payload")
    return root, juce_b64_decode(comp_el.text), raw_state[8 + xml_len :]


def pack_vc2(root: ET.Element, comp: bytes, tail: bytes) -> bytes:
    comp_el = root.find("IComponent")
    if comp_el is None:
        raise ValueError("VST3 VC2! state missing IComponent element")
    comp_el.text = juce_b64_encode(comp)
    xml_bytes = b'<?xml version="1.0" encoding="UTF-8"?> ' + ET.tostring(root, encoding="utf-8")
    return b"VC2!" + struct.pack("<I", len(xml_bytes)) + xml_bytes + tail


# ---------------------------------------------------------------------------
# Cached Patch & External VST3 Discovery
# ---------------------------------------------------------------------------

_SURGE_INDEX: list[tuple[str, str, Path]] | None = None
_VST3_CACHE: dict[str, Path] | None = None
# Module-level retirement pool so DPF-based VST3s (e.g. DragonflyHallReverb)
# stay alive after `produce_score_dict()` returns until `clean_cli_exit(0)`.
_RETIRED_PLUGINS: list[Any] = []


def _get_surge_index() -> list[tuple[str, str, Path]]:
    global _SURGE_INDEX
    if _SURGE_INDEX is None:
        idx: list[tuple[str, str, Path]] = []
        for root in (SURGE_PATCHES_ROOT, SURGE_3RDPARTY_ROOT):
            if not root.exists():
                continue
            for p in root.rglob("*.fxp"):
                try:
                    resolved = ensure_within_roots(p, (root,), label="surge patch")
                except (PathContainmentError, FileNotFoundError):
                    continue
                if not resolved.is_file():
                    continue
                rel = str(p.relative_to(root)).replace("\\", "/").lower()
                idx.append((rel, p.stem.lower(), resolved))
        _SURGE_INDEX = idx
    return _SURGE_INDEX


def resolve_surge_patch(spec: str) -> Path:
    """Resolve 'surge:Pads/Bell Pad', 'Pads/Bell Pad.fxp', or fuzzy patch name within Surge roots."""
    raw = spec.strip()
    if raw.lower().startswith("surge:"):
        raw = raw[6:].strip()
    rel_path = validate_untrusted_relpath(raw, label="surge patch")
    rel_str = rel_path.as_posix()

    for root in (SURGE_PATCHES_ROOT, SURGE_3RDPARTY_ROOT):
        if root.exists():
            for candidate in (root / rel_path, root / f"{rel_str}.fxp"):
                resolved = ensure_within_roots(
                    candidate, (root,), label="surge patch", allow_nonexistent=True
                )
                if resolved.is_file():
                    return resolved

    needle = rel_str.lower().removesuffix(".fxp")
    matches: list[Path] = []
    for rel, base, p in _get_surge_index():
        if rel == needle or rel == f"{needle}.fxp" or base == needle:
            return ensure_within_roots(p, (SURGE_PATCHES_ROOT, SURGE_3RDPARTY_ROOT), label="surge patch")
        if needle in rel:
            matches.append(p)
    if matches:
        matches.sort(key=lambda x: len(str(x)))
        return ensure_within_roots(
            matches[0], (SURGE_PATCHES_ROOT, SURGE_3RDPARTY_ROOT), label="surge patch"
        )
    raise FileNotFoundError(
        f"Surge XT patch {spec!r} not found under {SURGE_PATCHES_ROOT} or {SURGE_3RDPARTY_ROOT}"
    )


def resolve_sfz_path(spec: str) -> Path:
    """Resolve a relative .sfz instrument path strictly inside INSTRUMENTS_DIR."""
    rel_path = validate_untrusted_relpath(spec, label="sfz instrument")
    resolved = ensure_within_roots(
        INSTRUMENTS_DIR / rel_path, (INSTRUMENTS_DIR,), label="sfz instrument", allow_nonexistent=True
    )
    if not resolved.is_file():
        raise FileNotFoundError(f"SFZ file not found under {INSTRUMENTS_DIR}: {spec!r}")
    return resolved


def discover_vst3_plugins(refresh: bool = False) -> dict[str, Path]:
    """
    Scan both erza-studio/vst3 and C:\\Program Files\\Common Files\\VST3 for
    loadable x86_64-win VST3 binaries. Cached per process unless refresh=True.
    """
    global _VST3_CACHE
    if _VST3_CACHE is not None and not refresh:
        return dict(_VST3_CACHE)
    found: dict[str, Path] = {}
    for root in (LOCAL_VST3_DIR, SYSTEM_VST3_DIR):
        if not root.exists():
            continue
        for entry in root.rglob("*.vst3"):
            candidate: Path | None = None
            if entry.is_file():
                candidate = entry
            elif entry.is_dir():
                inner = entry / "Contents" / "x86_64-win" / entry.name
                if inner.is_file():
                    candidate = inner
            if candidate is None:
                continue
            try:
                resolved = ensure_within_roots(candidate, (root,), label="VST3 plugin")
            except (PathContainmentError, FileNotFoundError):
                continue
            if resolved.is_file():
                found[entry.stem.lower()] = resolved
    _VST3_CACHE = found
    return dict(found)


def resolve_vst3_fx(name_or_path: str) -> Path:
    """Resolve a VST3 FX plugin strictly from discovered plugins under LOCAL_VST3_DIR / SYSTEM_VST3_DIR."""
    if not isinstance(name_or_path, str):
        raise PathContainmentError("Invalid VST3 plugin spec: expected string plugin name")
    raw = name_or_path.strip()
    if not raw:
        raise PathContainmentError("Invalid VST3 plugin spec: name must not be empty")
    if "\x00" in raw or "/" in raw or "\\" in raw or ".." in raw or ":" in raw:
        raise PathContainmentError(
            f"Blocked VST3 plugin path {name_or_path!r}: arbitrary paths are not allowed; "
            "reference an installed plugin by name under LOCAL_VST3_DIR or SYSTEM_VST3_DIR"
        )

    plugins = discover_vst3_plugins()
    needle = raw.lower().removesuffix(".vst3")
    if needle in plugins:
        return ensure_within_roots(
            plugins[needle], (LOCAL_VST3_DIR, SYSTEM_VST3_DIR), label="VST3 plugin"
        )
    for k, v in plugins.items():
        if needle in k:
            return ensure_within_roots(v, (LOCAL_VST3_DIR, SYSTEM_VST3_DIR), label="VST3 plugin")
    raise FileNotFoundError(
        f"VST3 FX plugin {name_or_path!r} not installed. Discovered: {sorted(plugins)}"
    )


class StudioEnginePool:
    """Reuses a single Sforzando + Surge XT instance across tracks for fast rendering."""

    def __init__(self) -> None:
        self._sforzando = None
        self._sf_root = None
        self._sf_tail = None
        self._surge = None
        self._sg_root = None
        self._sg_tail = None
        self._fx_cache: dict[str, Any] = {}
        self._fx_defaults: dict[str, tuple[bytes | None, dict[str, Any]]] = {}

    def __enter__(self) -> StudioEnginePool:
        return self

    def __exit__(self, exc_type: Any, exc_val: Any, exc_tb: Any) -> None:
        self.close()

    def close(self) -> None:
        """Reset all loaded plugins and retire references at module scope until process exit."""
        plugins: list[Any] = []
        if self._sforzando is not None:
            plugins.append(self._sforzando)
        if self._surge is not None:
            plugins.append(self._surge)
        plugins.extend(self._fx_cache.values())
        for plugin in plugins:
            try:
                plugin.reset()
            except Exception:
                pass
        _RETIRED_PLUGINS.extend(plugins)
        self._sforzando = None
        self._surge = None
        self._fx_cache.clear()
        self._fx_defaults.clear()
        gc.collect()

    @staticmethod
    def _capture_fx_defaults(plugin: Any) -> tuple[bytes | None, dict[str, Any]]:
        """Capture factory default state via raw_state with parameter-value fallback."""
        default_raw_state: bytes | None = None
        try:
            raw = getattr(plugin, "raw_state", None)
            if isinstance(raw, (bytes, bytearray)):
                default_raw_state = bytes(raw)
        except Exception:
            default_raw_state = None

        default_params: dict[str, Any] = {}
        params = getattr(plugin, "parameters", None)
        if isinstance(params, dict):
            for pname in params:
                try:
                    default_params[pname] = getattr(plugin, pname)
                except Exception:
                    pass
        return default_raw_state, default_params

    @staticmethod
    def _restore_fx_defaults(plugin: Any, defaults: tuple[bytes | None, dict[str, Any]]) -> None:
        """Restore captured default state before calling plugin.reset()."""
        default_raw_state, default_params = defaults
        restored_raw = False
        if default_raw_state is not None:
            try:
                plugin.raw_state = default_raw_state
                restored_raw = True
            except Exception:
                restored_raw = False
        if not restored_raw and default_params:
            for pname, pval in default_params.items():
                try:
                    setattr(plugin, pname, pval)
                except Exception:
                    pass

    def _ensure_sforzando(self):
        if self._sforzando is None:
            if not SFORZANDO_VST3.is_file():
                raise FileNotFoundError(f"Sforzando VST3 missing: {SFORZANDO_VST3}")
            t0 = time.time()
            print("studio: loading Plogue Sforzando VST3...", flush=True)
            self._sforzando = pedalboard.load_plugin(str(SFORZANDO_VST3))
            self._sf_root, _, self._sf_tail = unpack_vc2(self._sforzando.raw_state)
            print(f"studio: Sforzando ready ({time.time() - t0:.1f}s)", flush=True)
        return self._sforzando

    def _ensure_surge(self):
        if self._surge is None:
            if not SURGE_XT_VST3.is_file():
                raise FileNotFoundError(f"Surge XT VST3 missing: {SURGE_XT_VST3}")
            t0 = time.time()
            print("studio: loading Surge XT VST3...", flush=True)
            self._surge = pedalboard.load_plugin(str(SURGE_XT_VST3))
            self._sg_root, _, self._sg_tail = unpack_vc2(self._surge.raw_state)
            ctrl = self._sg_root.find("IController")
            if ctrl is not None:
                self._sg_root.remove(ctrl)
            print(f"studio: Surge XT ready ({time.time() - t0:.1f}s)", flush=True)
        return self._surge

    def load_fx(self, name_or_path: str):
        plugin_path = resolve_vst3_fx(name_or_path).resolve()
        key = str(plugin_path)
        if key not in self._fx_cache:
            plugin = pedalboard.load_plugin(key)
            self._fx_cache[key] = plugin
            self._fx_defaults[key] = self._capture_fx_defaults(plugin)
        else:
            plugin = self._fx_cache[key]
            self._restore_fx_defaults(plugin, self._fx_defaults[key])
        plugin.reset()
        return plugin

    def render_sfz(
        self, sfz_path: Path, msgs: list[mido.Message], duration_s: float
    ) -> np.ndarray:
        sfz_path = ensure_within_roots(sfz_path, (INSTRUMENTS_DIR,), label="sfz instrument")
        if not sfz_path.is_file():
            raise FileNotFoundError(f"SFZ file not found: {sfz_path}")
        sf = self._ensure_sforzando()
        escaped = xml_escape(str(sfz_path).replace("\\", "/"), {"'": "&apos;", '"': "&quot;"})
        aria_xml = (
            '<?xml version="1.0" ?>\n'
            '<AriaSave version="1971" productID="1014">\n'
            '    <Settings quality="1" streaming="32" maxStreamAllocMB="512" '
            'MIDIOutMode="1" automationSlot="0" automationlevel="instrument" '
            'liveMode="0" sc="2" scala="01 - equal.scl" scalaCenter="60" '
            'globalTuning="0" />\n'
            f'    <Slot id="0" name="{escaped}" bankId="-1" version="0" '
            'channel="-1" poly="64" tuning="0" pb_range="-1" ptrans="0" '
            'mtrans="0" moctave="0" sc="2" mute="0" />\n'
            '    <EffectSlot id="0" sc="2" name="Ambience" bankId="1014" '
            'version="1949" procMode="0" />\n'
            "    <GUI />\n"
            "</AriaSave>\n"
        ).encode("utf-8")
        comp_z = zlib.compress(aria_xml)
        new_comp = struct.pack("<II4sI", 0, 8 + len(comp_z), b"CEGP", len(aria_xml)) + comp_z
        sf.raw_state = pack_vc2(self._sf_root, new_comp, self._sf_tail)
        return np.asarray(sf(msgs, duration=duration_s, sample_rate=SAMPLE_RATE), dtype=np.float32)

    def render_surge(
        self,
        patch_path: Path | None,
        msgs: list[mido.Message],
        duration_s: float,
        param_overrides: dict[str, Any] | None = None,
    ) -> np.ndarray:
        sg = self._ensure_surge()
        if patch_path is not None:
            fxp = patch_path.read_bytes()
            sub3_idx = fxp.find(b"sub3")
            if sub3_idx < 0:
                raise ValueError(f"Invalid Surge XT .fxp (missing sub3): {patch_path}")
            sg.raw_state = pack_vc2(self._sg_root, fxp[sub3_idx:], self._sg_tail)
            # Warm up audio thread so Surge XT commits the new patch before note_on
            _ = sg([], duration=0.25, sample_rate=SAMPLE_RATE, reset=False)
        if param_overrides:
            apply_plugin_params(sg, param_overrides, plugin_name="Surge XT")
        return np.asarray(
            sg(msgs, duration=duration_s, sample_rate=SAMPLE_RATE, reset=False), dtype=np.float32
        )
