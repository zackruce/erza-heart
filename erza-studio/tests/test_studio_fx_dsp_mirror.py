"""Comprehensive unit tests for FX pool snapshot restoration, validation guards,
vectorized DSP & LUFS reuse, sampler caching/choke groups, and isolated mirror feeling reports."""

from __future__ import annotations

import contextlib
import io
import json
import math
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

STUDIO_DIR = Path(__file__).resolve().parent.parent
if str(STUDIO_DIR) not in sys.path:
    sys.path.insert(0, str(STUDIO_DIR))

# Reuse test_security's optional audio stubs if native audio libs are absent
import tests.test_security  # noqa: F401,E402

import numpy as np  # noqa: E402
from engine import meters, mixer, sampler, security, vst_pool  # noqa: E402
import studio  # noqa: E402


# ---------------------------------------------------------------------------
# Minimal pure-Python NumPy-compatible array harness for sandbox DSP parity tests
# (only used when native numpy is not installed; real numpy is used otherwise)
# ---------------------------------------------------------------------------

HAS_REAL_NUMPY = hasattr(np, "array") and hasattr(np, "full")


class _MiniArray:
    """Compact 1D/2D numeric array supporting the NumPy ops used in mixer/meters/sampler."""

    def __init__(self, data, dtype=float):
        self.dtype = dtype
        if isinstance(data, _MiniArray):
            data = data.tolist()
        if isinstance(data, list) and data and isinstance(data[0], list):
            self._data = [[dtype(v) for v in row] for row in data]
            self.ndim = 2
            self.shape = (len(self._data), len(self._data[0]))
        else:
            self._data = [dtype(v) for v in data]
            self.ndim = 1
            self.shape = (len(self._data),)
        self.size = self.shape[0] * (self.shape[1] if self.ndim == 2 else 1)

    def tolist(self):
        if self.ndim == 2:
            return [list(r) for r in self._data]
        return list(self._data)

    def copy(self):
        return _MiniArray(self.tolist(), dtype=self.dtype)

    def astype(self, dtype):
        return _MiniArray(self.tolist(), dtype=dtype)

    @property
    def T(self):
        if self.ndim == 1:
            return self.copy()
        rows, cols = self.shape
        return _MiniArray([[self._data[r][c] for r in range(rows)] for c in range(cols)], dtype=self.dtype)

    def __len__(self):
        return self.shape[0]

    def __iter__(self):
        if self.ndim == 2:
            for r in self._data:
                yield _MiniArray(r, dtype=self.dtype)
        else:
            yield from self._data

    def reshape(self, *shape):
        if len(shape) == 1 and isinstance(shape[0], tuple):
            shape = shape[0]
        flat = [v for r in self._data for v in r] if self.ndim == 2 else list(self._data)
        if len(shape) == 1:
            return _MiniArray(flat, dtype=self.dtype)
        r, c = shape
        return _MiniArray([flat[i * c : (i + 1) * c] for i in range(r)], dtype=self.dtype)

    def max(self, axis=None):
        return _MiniNumPy.max(self, axis=axis)

    def __getitem__(self, idx):
        if self.ndim == 1:
            if isinstance(idx, tuple):
                if len(idx) == 2 and idx[0] is None and idx[1] == slice(None):
                    return _MiniArray([list(self._data)], dtype=self.dtype)
                idx = idx[0]
            if isinstance(idx, _MiniArray):
                if idx.dtype is bool:
                    return _MiniArray([v for v, keep in zip(self._data, idx._data) if keep], dtype=self.dtype)
                return _MiniArray([self._data[int(i)] for i in idx._data], dtype=self.dtype)
            if isinstance(idx, slice):
                return _MiniArray(self._data[idx], dtype=self.dtype)
            return self._data[int(idx)]
        # 2D
        if isinstance(idx, tuple):
            r_idx, c_idx = idx
            if isinstance(r_idx, int):
                row = self._data[r_idx]
                return _MiniArray(row[c_idx], dtype=self.dtype) if isinstance(c_idx, slice) else row[c_idx]
            rows = self._data[r_idx]
            if isinstance(c_idx, slice):
                return _MiniArray([r[c_idx] for r in rows], dtype=self.dtype)
            return _MiniArray([r[c_idx] for r in rows], dtype=self.dtype)
        return _MiniArray(self._data[idx], dtype=self.dtype)

    def __setitem__(self, idx, val):
        if self.ndim == 1:
            if isinstance(idx, slice):
                vals = val._data if isinstance(val, _MiniArray) else list(val)
                self._data[idx] = [self.dtype(v) for v in vals]
            else:
                self._data[int(idx)] = self.dtype(val)
            return
        if isinstance(idx, tuple):
            r_idx, c_idx = idx
            r_indices = range(*r_idx.indices(self.shape[0])) if isinstance(r_idx, slice) else [int(r_idx)]
            c_indices = range(*c_idx.indices(self.shape[1])) if isinstance(c_idx, slice) else [int(c_idx)]
            for ri, r in enumerate(r_indices):
                for ci, c in enumerate(c_indices):
                    if isinstance(val, _MiniArray):
                        v = val._data[ri][ci] if val.ndim == 2 else val._data[ci]
                    else:
                        v = val
                    self._data[r][c] = self.dtype(v)

    def _binop(self, other, fn, out_dtype=None):
        dt = out_dtype or self.dtype
        if isinstance(other, _MiniArray):
            if self.ndim == 1 and other.ndim == 1:
                return _MiniArray([fn(a, b) for a, b in zip(self._data, other._data)], dtype=dt)
            if self.ndim == 2 and other.ndim == 2:
                rows = []
                for r in range(self.shape[0]):
                    orow = other._data[0] if other.shape[0] == 1 else other._data[r]
                    rows.append([fn(a, b) for a, b in zip(self._data[r], orow)])
                return _MiniArray(rows, dtype=dt)
            if self.ndim == 2 and other.ndim == 1:
                return _MiniArray([[fn(a, b) for a, b in zip(row, other._data)] for row in self._data], dtype=dt)
            if self.ndim == 1 and other.ndim == 2:
                return _MiniArray([[fn(a, b) for a, b in zip(self._data, row)] for row in other._data], dtype=dt)
        if self.ndim == 2:
            return _MiniArray([[fn(a, other) for a in row] for row in self._data], dtype=dt)
        return _MiniArray([fn(a, other) for a in self._data], dtype=dt)

    def __add__(self, other):
        return self._binop(other, lambda a, b: a + b)

    def __radd__(self, other):
        return self._binop(other, lambda a, b: b + a)

    def __sub__(self, other):
        return self._binop(other, lambda a, b: a - b)

    def __rsub__(self, other):
        return self._binop(other, lambda a, b: b - a)

    def __mul__(self, other):
        return self._binop(other, lambda a, b: a * b)

    def __rmul__(self, other):
        return self._binop(other, lambda a, b: b * a)

    def __truediv__(self, other):
        return self._binop(other, lambda a, b: a / b, out_dtype=float)

    def __rtruediv__(self, other):
        return self._binop(other, lambda a, b: b / a, out_dtype=float)

    def __pow__(self, other):
        return self._binop(other, lambda a, b: a**b, out_dtype=float)

    def __rpow__(self, other):
        return self._binop(other, lambda a, b: b**a, out_dtype=float)

    def __neg__(self):
        return self._binop(0.0, lambda a, _: -a)

    def __gt__(self, other):
        return self._binop(other, lambda a, b: a > b, out_dtype=bool)

    def __iadd__(self, other):
        res = self + other
        self._data = res._data
        return self

    def __imul__(self, other):
        res = self * other
        self._data = res._data
        return self


class _MaximumUfunc:
    def __call__(self, a, b):
        if isinstance(a, _MiniArray):
            return a._binop(b, max)
        if isinstance(b, _MiniArray):
            return b._binop(a, lambda x, y: max(y, x))
        return max(a, b)

    @staticmethod
    def accumulate(a):
        arr = _MiniNumPy.asarray(a, dtype=float)
        out = []
        cur = float("-inf")
        for v in arr._data:
            if v > cur:
                cur = v
            out.append(cur)
        return _MiniArray(out, dtype=arr.dtype)


class _MiniNumPy:
    float32 = float
    float64 = float
    int64 = int
    ndarray = _MiniArray
    maximum = _MaximumUfunc()

    @staticmethod
    def array(data, dtype=float):
        return _MiniArray(data, dtype=dtype)

    @staticmethod
    def asarray(data, dtype=float):
        if isinstance(data, _MiniArray):
            return data.astype(dtype) if dtype is not None else data
        return _MiniArray(data, dtype=dtype or float)

    @staticmethod
    def zeros(shape, dtype=float):
        if isinstance(shape, int):
            return _MiniArray([0.0] * shape, dtype=dtype)
        return _MiniArray([[0.0] * shape[1] for _ in range(shape[0])], dtype=dtype)

    @staticmethod
    def empty(shape, dtype=float):
        return _MiniNumPy.zeros(shape, dtype=dtype)

    @staticmethod
    def full(shape, fill_value, dtype=float):
        if isinstance(shape, int):
            return _MiniArray([fill_value] * shape, dtype=dtype)
        return _MiniArray([[fill_value] * shape[1] for _ in range(shape[0])], dtype=dtype)

    @staticmethod
    def arange(start, stop=None, step=1, dtype=float):
        if stop is None:
            start, stop = 0, start
        return _MiniArray(list(range(int(start), int(stop), int(step))), dtype=dtype)

    @staticmethod
    def linspace(start, stop, num, dtype=float):
        num = int(num)
        if num <= 0:
            return _MiniArray([], dtype=dtype)
        if num == 1:
            return _MiniArray([start], dtype=dtype)
        step = (stop - start) / (num - 1)
        return _MiniArray([start + i * step for i in range(num)], dtype=dtype)

    @staticmethod
    def minimum(a, b):
        if isinstance(a, _MiniArray):
            return a._binop(b, min)
        if isinstance(b, _MiniArray):
            return b._binop(a, lambda x, y: min(y, x))
        return min(a, b)

    @staticmethod
    def clip(a, lo, hi):
        if isinstance(a, _MiniArray):
            return a._binop(0.0, lambda v, _: max(lo, min(hi, v)))
        return max(lo, min(hi, a))

    @staticmethod
    def abs(a):
        if isinstance(a, _MiniArray):
            return a._binop(0.0, lambda v, _: abs(v))
        return abs(a)

    @staticmethod
    def sqrt(a):
        if isinstance(a, _MiniArray):
            return a._binop(0.0, lambda v, _: math.sqrt(max(0.0, v)))
        return math.sqrt(max(0.0, a))

    @staticmethod
    def log10(a):
        if isinstance(a, _MiniArray):
            return a._binop(0.0, lambda v, _: math.log10(v))
        return math.log10(a)

    @staticmethod
    def max(a, axis=None):
        arr = _MiniNumPy.asarray(a, dtype=float)
        if axis is None:
            if arr.ndim == 2:
                return max(max(r) for r in arr._data) if arr.size else 0.0
            return max(arr._data) if arr.size else 0.0
        if axis == 1 and arr.ndim == 2:
            return _MiniArray([max(r) for r in arr._data], dtype=float)
        raise NotImplementedError

    @staticmethod
    def mean(a):
        arr = _MiniNumPy.asarray(a, dtype=float)
        flat = [v for r in arr._data for v in r] if arr.ndim == 2 else arr._data
        return sum(flat) / len(flat) if flat else 0.0

    @staticmethod
    def cumsum(a):
        arr = _MiniNumPy.asarray(a, dtype=float)
        out = []
        total = 0.0
        for v in arr._data:
            total += v
            out.append(total)
        return _MiniArray(out, dtype=float)

    @staticmethod
    def insert(a, idx, val):
        arr = _MiniNumPy.asarray(a, dtype=float)
        data = list(arr._data)
        data.insert(idx, float(val))
        return _MiniArray(data, dtype=float)

    @staticmethod
    def pad(a, pad_width, mode="constant"):
        arr = _MiniNumPy.asarray(a, dtype=float)
        if arr.ndim == 1:
            pl, pr = pad_width
            left = [arr._data[0] if mode == "edge" and arr._data else 0.0] * pl
            right = [arr._data[-1] if mode == "edge" and arr._data else 0.0] * pr
            return _MiniArray(left + list(arr._data) + right, dtype=arr.dtype)
        (pt, pb), (pl, pr) = pad_width
        rows = [([0.0] * pl) + list(r) + ([0.0] * pr) for r in arr._data]
        return _MiniArray(rows, dtype=arr.dtype)

    @staticmethod
    def stack(arrs, axis=0):
        rows = [_MiniNumPy.asarray(a, dtype=float)._data for a in arrs]
        return _MiniArray(rows, dtype=float)

    @staticmethod
    def repeat(a, n, axis=0):
        arr = _MiniNumPy.asarray(a, dtype=float)
        if arr.ndim == 2 and axis == 0:
            rows = []
            for r in arr._data:
                for _ in range(n):
                    rows.append(list(r))
            return _MiniArray(rows, dtype=arr.dtype)
        return arr

    @staticmethod
    def interp(x, xp, fp):
        xv = _MiniNumPy.asarray(x, dtype=float)._data
        xpv = _MiniNumPy.asarray(xp, dtype=float)._data
        fpv = _MiniNumPy.asarray(fp, dtype=float)._data
        out = []
        for xi in xv:
            if xi <= xpv[0]:
                out.append(fpv[0])
            elif xi >= xpv[-1]:
                out.append(fpv[-1])
            else:
                lo, hi = 0, len(xpv) - 1
                while hi - lo > 1:
                    mid = (lo + hi) // 2
                    if xpv[mid] <= xi:
                        lo = mid
                    else:
                        hi = mid
                t = (xi - xpv[lo]) / (xpv[hi] - xpv[lo])
                out.append(fpv[lo] + t * (fpv[hi] - fpv[lo]))
        return _MiniArray(out, dtype=float)


def _mini_sliding_window_view(a, window_shape):
    arr = _MiniNumPy.asarray(a, dtype=float)._data
    w = int(window_shape)
    return _MiniArray([arr[i : i + w] for i in range(len(arr) - w + 1)], dtype=float)


@contextlib.contextmanager
def _numeric_numpy_env():
    """Use real numpy if installed, otherwise patch studio/engine modules with _MiniNumPy."""
    if HAS_REAL_NUMPY:
        yield np
        return
    with (
        mock.patch.object(mixer, "np", _MiniNumPy),
        mock.patch.object(mixer, "sliding_window_view", _mini_sliding_window_view),
        mock.patch.object(meters, "np", _MiniNumPy),
        mock.patch.object(meters, "sliding_window_view", _mini_sliding_window_view),
        mock.patch.object(sampler, "np", _MiniNumPy),
        mock.patch.object(studio, "np", _MiniNumPy),
    ):
        yield _MiniNumPy


# ---------------------------------------------------------------------------
# 1. FX Pool Snapshot Restoration & Context-Manager Lifecycle Tests
# ---------------------------------------------------------------------------


class _StatefulVstPlugin:
    """Mock VST3 plugin whose raw_state serializes/restores its parameters."""

    def __init__(self, decay: float = 1.5, wet_level: float = 0.25) -> None:
        self.parameters = {"decay": object(), "wet_level": object()}
        self.decay = decay
        self.wet_level = wet_level
        self.reset_calls = 0

    @property
    def raw_state(self) -> bytes:
        return json.dumps({"decay": self.decay, "wet_level": self.wet_level}).encode("utf-8")

    @raw_state.setter
    def raw_state(self, blob: bytes) -> None:
        data = json.loads(blob.decode("utf-8"))
        self.decay = float(data["decay"])
        self.wet_level = float(data["wet_level"])

    def reset(self) -> None:
        self.reset_calls += 1


class _ParamFallbackVstPlugin:
    """Mock VST3 plugin without raw_state support (tests fallback parameter snapshot)."""

    def __init__(self, decay: float = 1.2, wet_level: float = 0.3) -> None:
        self.parameters = {"decay": object(), "wet_level": object()}
        self.decay = decay
        self.wet_level = wet_level
        self.reset_calls = 0

    @property
    def raw_state(self) -> bytes:
        raise AttributeError("raw_state unsupported")

    def reset(self) -> None:
        self.reset_calls += 1


class FxPoolSnapshotAndLifecycleTests(unittest.TestCase):
    def test_load_fx_restores_raw_state_snapshot_across_aliases(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            local_vst = Path(td) / "vst3"
            local_vst.mkdir()
            (local_vst / "DragonflyHallReverb.vst3").write_bytes(b"fake")

            plugin_instance = _StatefulVstPlugin(decay=1.5, wet_level=0.25)
            load_mock = mock.Mock(return_value=plugin_instance)

            with (
                mock.patch.object(vst_pool, "LOCAL_VST3_DIR", local_vst),
                mock.patch.object(vst_pool, "SYSTEM_VST3_DIR", Path(td) / "sys_empty"),
                mock.patch.object(vst_pool, "_VST3_CACHE", None),
                mock.patch.object(vst_pool.pedalboard, "load_plugin", load_mock),
            ):
                with vst_pool.StudioEnginePool() as pool:
                    p1 = pool.load_fx("DragonflyHallReverb")
                    self.assertIs(p1, plugin_instance)
                    self.assertEqual(p1.decay, 1.5)
                    self.assertEqual(p1.wet_level, 0.25)

                    # Mutate Track 1 parameters
                    p1.decay = 8.0
                    p1.wet_level = 0.9

                    # Checkout via alias string: must reuse same instance AND restore factory defaults
                    p2 = pool.load_fx("dragonfly")
                    self.assertIs(p2, plugin_instance)
                    self.assertEqual(load_mock.call_count, 1)
                    self.assertEqual(p2.decay, 1.5)
                    self.assertEqual(p2.wet_level, 0.25)
                    self.assertEqual(p2.reset_calls, 2)

    def test_load_fx_restores_param_snapshot_when_raw_state_unavailable(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            local_vst = Path(td) / "vst3"
            local_vst.mkdir()
            (local_vst / "SimpleReverb.vst3").write_bytes(b"fake")

            plugin_instance = _ParamFallbackVstPlugin(decay=1.2, wet_level=0.3)
            load_mock = mock.Mock(return_value=plugin_instance)

            with (
                mock.patch.object(vst_pool, "LOCAL_VST3_DIR", local_vst),
                mock.patch.object(vst_pool, "SYSTEM_VST3_DIR", Path(td) / "sys_empty"),
                mock.patch.object(vst_pool, "_VST3_CACHE", None),
                mock.patch.object(vst_pool.pedalboard, "load_plugin", load_mock),
            ):
                with vst_pool.StudioEnginePool() as pool:
                    p1 = pool.load_fx("SimpleReverb")
                    p1.decay = 9.5
                    p1.wet_level = 0.99

                    p2 = pool.load_fx("simplereverb")
                    self.assertIs(p2, plugin_instance)
                    self.assertEqual(p2.decay, 1.2)
                    self.assertEqual(p2.wet_level, 0.3)
                    self.assertEqual(p2.reset_calls, 2)

    def test_produce_score_dict_retires_plugins_on_exception(self) -> None:
        fake_plugin = _StatefulVstPlugin()
        retired_before = len(vst_pool._RETIRED_PLUGINS)

        class _ExplodingPool(vst_pool.StudioEnginePool):
            def render_sfz(self, sfz_path, msgs, duration_s):
                self._sforzando = fake_plugin
                raise RuntimeError("simulated synth crash")

        class _Msg:
            def __init__(self, kind, **kw):
                self.type = kind
                self.time = kw.get("time", 0.0)
                self.kw = kw

            def copy(self, **kw):
                merged = dict(self.kw)
                merged.update(kw)
                return _Msg(self.type, **merged)

        score = {
            "title": "crash-test",
            "bpm": 120,
            "tracks": [
                {
                    "name": "keys",
                    "instrument": "piano",
                    "events": [{"beat": 0, "note": "C4", "dur": 1.0, "vel": 90}],
                }
            ],
        }
        with tempfile.TemporaryDirectory() as td:
            with (
                mock.patch.object(studio, "StudioEnginePool", _ExplodingPool),
                mock.patch.object(studio.mido, "Message", _Msg),
            ):
                with self.assertRaisesRegex(RuntimeError, "simulated synth crash"):
                    studio.produce_score_dict(score, Path(td))

        self.assertGreater(len(vst_pool._RETIRED_PLUGINS), retired_before)
        self.assertIn(fake_plugin, vst_pool._RETIRED_PLUGINS[retired_before:])
        self.assertGreaterEqual(fake_plugin.reset_calls, 1)


# ---------------------------------------------------------------------------
# 2. Track Name/Slug Uniqueness & Timing/CLI Validation Guards
# ---------------------------------------------------------------------------


class TrackNamingAndValidationGuardsTests(unittest.TestCase):
    def test_unique_track_names_and_stem_slugs_no_overwrite(self) -> None:
        with _numeric_numpy_env() as num:
            track_names = ["pad", "pad-2", "pad", "Lead Vocal", "lead-vocal"]
            # Distinct powers of 2 per track so sum uniquely proves each track was summed exactly once
            amplitudes = [0.01, 0.02, 0.04, 0.08, 0.16]
            call_idx = {"i": 0}
            captured_mix: dict[str, object] = {}

            def fake_render_sample_track(tr, bpm, total_samples, sample_rate, preroll_s=0.15, audio_cache=None):
                amp = amplitudes[call_idx["i"]]
                call_idx["i"] += 1
                return num.full((2, total_samples), amp, dtype=num.float32), 1

            def fake_master_bus(mix_stereo, master_cfg, genre="pop", sr=44100, pool=None, return_lufs_powers=False):
                captured_mix["mix"] = mix_stereo
                powers = num.full(4, 1e-2, dtype=num.float64)
                return (mix_stereo, powers) if return_lufs_powers else mix_stereo

            def fake_analyze_mix(master, stems, sr, genre="pop", sections=None, bpm=100.0, precomputed_lufs_powers=None):
                captured_mix["stems"] = dict(stems)
                return {
                    "peak_dbfs": -6.0,
                    "rms_dbfs": -12.0,
                    "integrated_lufs": -14.0,
                    "stereo": {"stereo_width": 0.0},
                    "engineer_notes": [],
                    "masking_alerts": [],
                }

            written_files: list[Path] = []

            def fake_sf_write(path, data, sr, subtype=None):
                p = Path(path)
                p.write_bytes(b"RIFF")
                written_files.append(p)

            score = {
                "title": "collision-test",
                "bpm": 120,
                "tail_s": 0.0,
                "tracks": [
                    {
                        "name": name,
                        "instrument": "kit",
                        "events": [{"beat": 0, "hit": "kick"}],
                    }
                    for name in track_names
                ],
            }

            with tempfile.TemporaryDirectory() as td:
                render_dir = Path(td)
                with (
                    mock.patch.object(studio, "SAMPLE_RATE", 100),
                    mock.patch.object(studio, "render_sample_track", side_effect=fake_render_sample_track),
                    mock.patch.object(studio, "apply_track_fx", side_effect=lambda s, *a, **kw: s),
                    mock.patch.object(studio, "master_bus", side_effect=fake_master_bus),
                    mock.patch.object(studio, "analyze_mix", side_effect=fake_analyze_mix),
                    mock.patch.object(studio, "export_multitrack_midi"),
                    mock.patch.object(studio.sf, "write", side_effect=fake_sf_write),
                ):
                    report = studio.produce_score_dict(score, render_dir)

                # Verify 5 unique track names in raw_stems/clean_stems
                stem_keys = list(captured_mix["stems"].keys())
                self.assertEqual(len(stem_keys), 5)
                self.assertEqual(len(set(stem_keys)), 5)
                self.assertEqual(stem_keys, ["pad", "pad-2", "pad-3", "Lead Vocal", "lead-vocal"])

                # Verify 5 unique stem .wav files on disk
                stem_wavs = sorted(p.name for p in (render_dir / "stems").glob("*.wav"))
                self.assertEqual(
                    stem_wavs,
                    ["lead-vocal-2.wav", "lead-vocal.wav", "pad-2.wav", "pad-3.wav", "pad.wav"],
                )
                self.assertEqual(len(report["tracks"]), 5)

                # Verify exact single-summing: 0.01 + 0.02 + 0.04 + 0.08 + 0.16 == 0.31
                mix_val = float(captured_mix["mix"][0, 0])
                self.assertAlmostEqual(mix_val, sum(amplitudes), places=5)

    def test_invalid_bpm_and_steps_per_bar_raise_value_error(self) -> None:
        valid_track = {
            "name": "piano",
            "instrument": "piano",
            "events": [{"beat": 0, "note": "C4", "dur": 1.0}],
        }
        bad_pattern_track = {
            "name": "drums",
            "instrument": "kit",
            "patterns": [{"start_bar": 0, "bars": 1, "steps_per_bar": 0, "hits": {"kick": [0]}}],
        }

        for bad_bpm in (0, -120, float("nan"), float("inf")):
            with self.subTest(bad_bpm=bad_bpm):
                with self.assertRaisesRegex(ValueError, "bpm"):
                    studio.compile_track_events(valid_track, bad_bpm, [], False)
                with self.assertRaisesRegex(ValueError, "bpm"):
                    sampler.render_sample_track(bad_pattern_track, bad_bpm, 100, 44100)
                with tempfile.TemporaryDirectory() as td:
                    with self.assertRaisesRegex(ValueError, "bpm"):
                        studio.produce_score_dict({"title": "t", "bpm": bad_bpm, "tracks": [valid_track]}, Path(td))

        with self.assertRaisesRegex(ValueError, "steps_per_bar"):
            studio.compile_track_events(bad_pattern_track, 120.0, [], True)
        with self.assertRaisesRegex(ValueError, "steps_per_bar"):
            sampler.render_sample_track(bad_pattern_track, 120.0, 100, 44100)
        with tempfile.TemporaryDirectory() as td:
            with self.assertRaisesRegex(ValueError, "steps_per_bar"):
                studio.produce_score_dict({"title": "t", "bpm": 120.0, "tracks": [bad_pattern_track]}, Path(td))

    def test_negative_strum_ms_clamps_note_on_to_zero(self) -> None:
        # Provide a lightweight copy-capable Message stub if mido is stubbed
        class _Msg:
            def __init__(self, kind, **kw):
                self.type = kind
                self.time = kw.get("time", 0.0)
                self.kw = kw

            def copy(self, **kw):
                merged = dict(self.kw)
                merged.update(kw)
                return _Msg(self.type, **merged)

        track = {
            "name": "guitar",
            "events": [
                {"beat": 0.0, "chord": ["C4", "E4", "G4"], "dur": 1.0, "strum_ms": -80},
            ],
        }
        with mock.patch.object(studio.mido, "Message", _Msg):
            pb_msgs, midi_events, max_end_s, note_count = studio.compile_track_events(
                track, bpm=120.0, default_cc=[], is_drums=False, preroll_s=0.15
            )
        self.assertEqual(note_count, 3)
        self.assertGreater(max_end_s, 0.0)
        for t_s, _ in midi_events:
            self.assertGreaterEqual(t_s, 0.0)
        for msg in pb_msgs:
            self.assertGreaterEqual(msg.time, 0.0)

    def test_audition_cli_validates_bars_and_unmatched_track(self) -> None:
        score = {
            "title": "demo",
            "bpm": 120,
            "tracks": [
                {"name": "piano", "instrument": "piano", "events": [{"beat": 0, "note": "C4"}]},
                {"name": "bass", "instrument": "bass", "events": [{"beat": 0, "note": "C2"}]},
            ],
        }
        with self.assertRaises(ValueError) as ctx:
            studio.slice_score_for_audition(score, 0.0, 4.0, track_filter="ghost")
        self.assertIn("piano", str(ctx.exception))
        self.assertIn("bass", str(ctx.exception))

        with tempfile.TemporaryDirectory() as td:
            score_path = Path(td) / "demo.json"
            score_path.write_text(json.dumps(score), encoding="utf-8")

            for bad_args, expected_fragment in [
                (["audition", str(score_path), "--bars", "4"], "--bars"),
                (["audition", str(score_path), "--bars", "a:b"], "--bars"),
                (["audition", str(score_path), "--bars", "4:2"], "end"),
                (["audition", str(score_path), "--bars", "0:4", "--track", "ghost"], "piano"),
            ]:
                with self.subTest(bad_args=bad_args):
                    err_buf = io.StringIO()
                    with (
                        mock.patch.object(sys, "argv", ["studio.py", *bad_args]),
                        contextlib.redirect_stderr(err_buf),
                    ):
                        with self.assertRaises(SystemExit) as sysexit:
                            studio.main()
                    self.assertEqual(sysexit.exception.code, 2)
                    self.assertIn(expected_fragment, err_buf.getvalue())


# ---------------------------------------------------------------------------
# 3. Vectorized DSP Envelopes & LUFS Block-Power Reuse Parity Tests
# ---------------------------------------------------------------------------


class VectorizedDspAndLufsParityTests(unittest.TestCase):
    def test_upsample_linear_f32_matches_scalar_interp(self) -> None:
        with _numeric_numpy_env() as num:
            self.assertEqual(mixer._upsample_linear_f32(num.array([1.0, 2.0]), 0).shape[0], 0)
            single = mixer._upsample_linear_f32(num.array([0.75]), 5)
            for v in single.tolist():
                self.assertAlmostEqual(v, 0.75, places=5)

            ctrl = [0.2, 1.0, 0.4, 0.9, 0.1]
            n = 53
            got = mixer._upsample_linear_f32(num.array(ctrl, dtype=num.float32), n, chunk_size=13).tolist()
            # Reference linear interpolation on uniform grid
            m = len(ctrl)
            for i in range(n):
                pos = i * (m - 1) / (n - 1)
                idx = min(int(pos), m - 2)
                frac = pos - idx
                ref = ctrl[idx] + frac * (ctrl[idx + 1] - ctrl[idx])
                self.assertAlmostEqual(got[i], ref, places=5)

    def test_exp_release_and_causal_smooth_match_scalar_recurrence(self) -> None:
        with _numeric_numpy_env() as num:
            xs = [0.0] * 10 + [1.0, 0.2, 0.0, 0.0, 0.8] + [0.0] * 300 + [0.5] * 20
            x_arr = num.array(xs, dtype=num.float32)

            for a in (0.67, 0.985):
                # Reference scalar peak-release
                ref_rel = []
                cur = 0.0
                for v in xs:
                    cur = max(v, a * cur)
                    ref_rel.append(cur)
                got_rel = mixer._exp_release_max(x_arr, a, init=0.0).tolist()
                for g, r in zip(got_rel, ref_rel):
                    self.assertAlmostEqual(g, r, places=5)

                # Reference scalar causal 1-pole smoother
                ref_sm = []
                cur = 0.0
                for v in xs:
                    cur = a * cur + (1.0 - a) * v
                    ref_sm.append(cur)
                got_sm = mixer._exp_smooth_causal(x_arr, a, init=0.0).tolist()
                for g, r in zip(got_sm, ref_sm):
                    self.assertAlmostEqual(g, r, places=5)

    def test_lookahead_limiter_enforces_brickwall_ceiling_and_unity_below(self) -> None:
        with _numeric_numpy_env() as num:
            sr = 2000
            n = 400
            ceiling_db = -1.0
            ceiling_lin = 10.0 ** (ceiling_db / 20.0)

            # Quiet signal below ceiling -> strictly 0.0 dB gain
            quiet = num.full((2, n), 0.2, dtype=num.float32)
            out_quiet = mixer._lookahead_limiter(quiet, ceiling_db=ceiling_db, sr=sr)
            self.assertAlmostEqual(float(out_quiet[0, 100]), 0.2, places=6)

            # Hot signal with spike exceeding ceiling -> strictly <= ceiling_lin
            hot = num.full((2, n), 0.3, dtype=num.float32)
            for i in range(120, 160):
                hot[0, i] = 2.5
                hot[1, i] = -2.2
            out_hot = mixer._lookahead_limiter(hot, ceiling_db=ceiling_db, sr=sr)
            peak = float(num.max(num.abs(out_hot)))
            self.assertLessEqual(peak, ceiling_lin + 1e-6)
            self.assertGreater(peak, 0.5)

    def test_apply_sidechain_ducks_during_trigger_and_recovers(self) -> None:
        with _numeric_numpy_env() as num:
            sr = 1000
            n = 500
            target = num.full((2, n), 0.5, dtype=num.float32)
            trigger = num.zeros((2, n), dtype=num.float32)
            for i in range(50, 90):
                trigger[0, i] = 1.0
                trigger[1, i] = 1.0

            ducked = mixer.apply_sidechain(
                target,
                trigger,
                {"amount_db": 12.0, "threshold_db": -24.0, "attack_ms": 5.0, "release_ms": 60.0},
                sr=sr,
            )
            # Before trigger: untouched
            self.assertAlmostEqual(float(ducked[0, 10]), 0.5, places=4)
            # During trigger: visibly ducked
            self.assertLess(float(ducked[0, 80]), 0.35)
            # After release: recovered toward 0.5
            self.assertGreater(float(ducked[0, 490]), float(ducked[0, 80]))

    def test_lufs_from_block_powers_and_analyze_mix_section_arc_reuse(self) -> None:
        with _numeric_numpy_env() as num:
            # 20 blocks at 100 ms hop = ~2.3 s
            sr = 1000
            n_samples = 2400
            master = num.full((2, n_samples), 0.25, dtype=num.float32)
            # First 10 blocks quieter, last 10 blocks louder
            powers = num.array([0.01] * 10 + [0.10] * 10, dtype=num.float64)

            int_lufs, st_lufs = meters.lufs_from_block_powers(powers)
            self.assertGreater(int_lufs, -30.0)
            self.assertGreaterEqual(st_lufs, int_lufs - 0.1)

            sections = [
                {"name": "verse", "bar": 0.0},   # 0.0s..1.2s (>= 0.4s -> slices precomputed powers)
                {"name": "hit", "bar": 0.6},     # 1.2s..1.5s (0.3s < 0.4s -> fallback direct compute)
                {"name": "chorus", "bar": 0.75}, # 1.5s..2.4s (>= 0.4s -> slices precomputed powers)
            ]
            with (
                mock.patch.object(meters, "compute_lufs_block_powers", side_effect=AssertionError("must reuse precomputed")) as blk_mock,
                mock.patch.object(meters, "compute_lufs_and_short_term", return_value=(-18.5, -18.5)) as fallback_mock,
                mock.patch.object(meters, "compute_6band_spectrum", return_value={k: -20.0 for k, _, _ in meters.BANDS}),
                mock.patch.object(
                    meters,
                    "compute_stereo_metrics",
                    return_value={"stereo_width": 0.1, "phase_correlation": 1.0, "low_end_correlation": 1.0},
                ),
            ):
                res = meters.analyze_mix(
                    master,
                    {},
                    sr=sr,
                    genre="pop",
                    sections=sections,
                    bpm=120.0,  # 2.0s per bar
                    precomputed_lufs_powers=powers,
                )
            blk_mock.assert_not_called()
            # Only the short 0.3s section ("hit") fell back to direct calculation
            self.assertEqual(fallback_mock.call_count, 1)
            self.assertEqual(res["integrated_lufs"], int_lufs)
            self.assertEqual([s["name"] for s in res["section_arc"]], ["verse", "hit", "chorus"])
            self.assertEqual(res["section_arc"][1]["lufs"], -18.5)
            # Chorus blocks (0.10) must be louder than verse blocks (0.01)
            self.assertGreater(res["section_arc"][2]["lufs"], res["section_arc"][0]["lufs"])

    def test_master_bus_skips_second_fft_below_ceiling_and_returns_powers(self) -> None:
        with _numeric_numpy_env() as num:
            audio = num.full((2, 400), 0.1, dtype=num.float32)
            base_powers = num.full(4, 0.01, dtype=num.float64)  # ~ -20.69 LUFS
            compute_mock = mock.Mock(return_value=base_powers)

            with (
                mock.patch.object(mixer, "compute_lufs_block_powers", compute_mock),
                mock.patch.object(mixer, "_lookahead_limiter", side_effect=AssertionError("limiter should be skipped below ceiling")),
            ):
                limited, final_powers = mixer.master_bus(
                    audio,
                    {"target_lufs": -14.69, "ceiling_db": -1.0},  # +6 dB -> peak 0.2 <= 0.891
                    sr=1000,
                    return_lufs_powers=True,
                )
            # Only 1 LUFS FFT pass was needed!
            self.assertEqual(compute_mock.call_count, 1)
            self.assertEqual(limited.shape, (2, 400))
            # Gain ~ +6 dB (~2x amplitude -> ~4x power)
            self.assertAlmostEqual(float(final_powers[0]), 0.01 * (10.0 ** (6.0 / 10.0)), places=4)


# ---------------------------------------------------------------------------
# 4. Sampler Shared Cache & O(H) Choke Group Tests
# ---------------------------------------------------------------------------


class SamplerCacheAndChokeTests(unittest.TestCase):
    def test_shared_audio_cache_and_variant_caching(self) -> None:
        with _numeric_numpy_env() as num:
            with tempfile.TemporaryDirectory() as td:
                samples_dir = Path(td) / "samples"
                samples_dir.mkdir()
                kick_wav = samples_dir / "kick.wav"
                kick_wav.write_bytes(b"RIFF")

                base_data = num.full((32, 2), 0.5, dtype=num.float32)
                sf_read_mock = mock.Mock(return_value=(base_data, 1000))
                resample_orig = sampler._resample_linear
                resample_spy = mock.Mock(side_effect=resample_orig)

                track_a = {
                    "name": "drums-a",
                    "instrument": "sample:kick",
                    "events": [
                        {"beat": 0.0, "vel": 100},
                        {"beat": 0.5, "vel": 100},
                        {"beat": 1.0, "vel": 100, "semitones": 3.0},
                        {"beat": 1.5, "vel": 100, "semitones": 3.0},
                        {"beat": 2.0, "vel": 100, "reverse": True},
                    ],
                }
                track_b = {
                    "name": "drums-b",
                    "instrument": "sample:kick",
                    "events": [
                        {"beat": 0.0, "vel": 100, "semitones": 3.0},
                        {"beat": 0.5, "vel": 100, "reverse": True},
                    ],
                }

                shared_cache: dict = {}
                with (
                    mock.patch.object(sampler, "SAMPLES_DIR", samples_dir),
                    mock.patch.object(sampler.sf, "read", sf_read_mock),
                    mock.patch.object(sampler, "_resample_linear", resample_spy),
                ):
                    out_a, cnt_a = sampler.render_sample_track(
                        track_a, bpm=120.0, total_samples=3000, sample_rate=1000, preroll_s=0.0, audio_cache=shared_cache
                    )
                    out_b, cnt_b = sampler.render_sample_track(
                        track_b, bpm=120.0, total_samples=3000, sample_rate=1000, preroll_s=0.0, audio_cache=shared_cache
                    )

                self.assertEqual(cnt_a, 5)
                self.assertEqual(cnt_b, 2)
                self.assertEqual(out_a.shape, (2, 3000))
                self.assertEqual(out_b.shape, (2, 3000))
                # Loaded from disk exactly ONCE across both tracks
                self.assertEqual(sf_read_mock.call_count, 1)
                # Pitch-shifted (+3 semitones) resampled exactly ONCE across all 3 shifted hits
                self.assertEqual(resample_spy.call_count, 1)

    def test_choke_group_linear_pass_preserves_simultaneous_hits(self) -> None:
        with _numeric_numpy_env() as num:
            with tempfile.TemporaryDirectory() as td:
                samples_dir = Path(td) / "samples"
                samples_dir.mkdir()
                (samples_dir / "hh_open.wav").write_bytes(b"RIFF")
                (samples_dir / "hh_closed.wav").write_bytes(b"RIFF")

                # 200-sample sustained hi-hat at 1000 Hz (0.2s)
                hat_data = num.full((200, 2), 1.0, dtype=num.float32)

                track = {
                    "name": "hats",
                    "instrument": "kit",
                    "kit": {"hh_open": "hh_open", "hh_closed": "hh_closed"},
                    "events": [
                        # Two simultaneous hits at beat 0.0 (t=0.0s): must NOT choke each other!
                        {"beat": 0.0, "hit": "hh_open", "vel": 127},
                        {"beat": 0.0, "hit": "hh_closed", "vel": 127},
                        # Strictly later hit at beat 0.2 (t=0.1s at 120 BPM): chokes both t=0.0 hits at sample 100
                        {"beat": 0.2, "hit": "hh_closed", "vel": 127},
                    ],
                }
                with (
                    mock.patch.object(sampler, "SAMPLES_DIR", samples_dir),
                    mock.patch.object(sampler.sf, "read", return_value=(hat_data, 1000)),
                ):
                    out, count = sampler.render_sample_track(
                        track, bpm=120.0, total_samples=400, sample_rate=1000, preroll_s=0.0
                    )

                self.assertEqual(count, 3)
                # At sample 50 (before t=0.1s choke): BOTH simultaneous hits are active -> sum == 2.0
                self.assertAlmostEqual(float(out[0, 50]), 2.0, places=4)
                # At sample 150 (after t=0.1s choke): only the 3rd hit is active -> sum == 1.0
                self.assertAlmostEqual(float(out[0, 150]), 1.0, places=4)


# ---------------------------------------------------------------------------
# 5. Isolated Mirror Sandbox & Closed-Loop mirror_feeling_report Tests
# ---------------------------------------------------------------------------


class MirrorSandboxAndFeelingReportTests(unittest.TestCase):
    def test_build_mirror_feeling_report_parses_jsonl_and_correlates_sections(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            tr_path = d / "transitions.jsonl"
            sp_path = d / "spans.jsonl"

            transitions = [
                {
                    "ts": 1.0,
                    "stimulus": "piano_warm_chord",
                    "post_now": {"warmth": 0.65, "calm": 0.50, "tension": 0.15},
                    "top_feelings": [{"name": "warmth", "share": 0.60}, {"name": "calm", "share": 0.40}],
                    "confidence": 0.85,
                    "flooded": False,
                },
                {
                    "ts": 5.0,
                    "stimulus": "chorus_drop",
                    "post_now": {"warmth": 0.80, "euphoria": 0.92, "tension": 0.40},
                    "top_feelings": [{"name": "euphoria", "share": 0.70}, {"name": "warmth", "share": 0.30}],
                    "confidence": 0.90,
                    "flooded": True,
                },
            ]
            tr_path.write_text("\n".join(json.dumps(t) for t in transitions) + "\n", encoding="utf-8")
            sp_path.write_text(
                json.dumps({"label": "mirror-demo", "wall_s": 8.0, "tau_rings": 14.5, "dilation": 1.25}) + "\n",
                encoding="utf-8",
            )

            sections = [
                {"bar": 0, "name": "intro", "intent": "warm opening"},   # 0..4s at 120 BPM (2s/bar)
                {"bar": 2, "name": "chorus", "intent": "euphoric lift"}, # 4..end
            ]
            report = studio.build_mirror_feeling_report(
                transitions_path=tr_path,
                spans_path=sp_path,
                sections=sections,
                bpm=120.0,
                target_feeling="warmth",
                label="mirror-demo",
            )

            self.assertEqual(report["transition_count"], 2)
            self.assertEqual(report["span"]["tau_rings"], 14.5)
            self.assertEqual(report["span"]["dilation"], 1.25)
            self.assertTrue(report["target_feeling_match"]["matched"])
            self.assertEqual(report["target_feeling_match"]["hits"], 2)
            self.assertAlmostEqual(report["target_feeling_match"]["peak_share"], 0.60, places=4)
            self.assertAlmostEqual(report["dial_peaks"]["euphoria"], 0.92, places=4)
            self.assertAlmostEqual(report["dial_peaks"]["warmth"], 0.80, places=4)
            self.assertTrue(report["flooded"])
            self.assertEqual(report["flooded_count"], 1)
            self.assertEqual(report["flood_alerts"][0]["section"], "chorus")

            self.assertEqual(len(report["sections"]), 2)
            self.assertEqual(report["sections"][0]["name"], "intro")
            self.assertFalse(report["sections"][0]["flooded"])
            self.assertEqual(report["sections"][1]["name"], "chorus")
            self.assertTrue(report["sections"][1]["flooded"])

    def test_run_mirror_hum_uses_isolated_temp_dir_and_preserves_sibling_feed_runs(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            heart_dir = Path(td) / "heart"
            outbox_dir = heart_dir / "outbox"
            sibling_dir = heart_dir / "feed-runs" / "sibling-run"
            outbox_dir.mkdir(parents=True)
            sibling_dir.mkdir(parents=True)
            sibling_marker = sibling_dir / "keep.txt"
            sibling_marker.write_text("do not delete", encoding="utf-8")

            ears_exe = heart_dir / "erza-ears.exe"
            heart_exe = heart_dir / "erza-heart.exe"
            ears_exe.write_bytes(b"exe")
            heart_exe.write_bytes(b"exe")

            (outbox_dir / "moments.jsonl").write_text("{}\n", encoding="utf-8")
            (outbox_dir / "manifest.json").write_text(
                json.dumps({"files": [{"filename": "moments.jsonl"}]}), encoding="utf-8"
            )

            observed: dict[str, object] = {}

            def fake_subprocess_run(cmd, cwd=None, text=True, capture_output=False):
                if str(ears_exe) in cmd[0]:
                    return types.SimpleNamespace(returncode=0, stdout="manifest: outbox/manifest.json\n", stderr="")
                # erza-heart feed invocation
                observed["cmd"] = list(cmd)
                observed["cwd"] = Path(cwd)
                run_dir = Path(cwd) / "feed-runs" / "mirror-song"
                run_dir.mkdir(parents=True, exist_ok=True)
                (run_dir / "transitions.jsonl").write_text(
                    json.dumps(
                        {
                            "ts": 1.0,
                            "stimulus": "chord",
                            "post_now": {"warmth": 0.72},
                            "top_feelings": [{"name": "warmth", "share": 0.75}],
                            "confidence": 0.88,
                            "flooded": False,
                        }
                    )
                    + "\n",
                    encoding="utf-8",
                )
                (run_dir / "spans.jsonl").write_text(
                    json.dumps({"label": "mirror-song", "wall_s": 4.0, "tau_rings": 6.0, "dilation": 1.1}) + "\n",
                    encoding="utf-8",
                )
                return types.SimpleNamespace(returncode=0, stdout="", stderr="")

            with (
                mock.patch.object(studio, "HEART_V2_DIR", heart_dir),
                mock.patch.object(studio, "EARS_EXE", ears_exe),
                mock.patch.object(studio, "HEART_EXE", heart_exe),
                mock.patch.object(studio.subprocess, "run", side_effect=fake_subprocess_run),
            ):
                report = studio.run_mirror_hum(
                    heart_dir / "song.wav",
                    label="mirror-song",
                    sandbox_heart=True,
                    sections=[{"bar": 0, "name": "intro"}],
                    bpm=120.0,
                    target_feeling="warmth",
                )

            self.assertIsNotNone(report)
            self.assertIn("--living", observed["cmd"])
            self.assertNotEqual(observed["cwd"].resolve(), heart_dir.resolve())
            # Per-run temp directory was cleaned up
            self.assertFalse(observed["cwd"].exists())
            # Sibling feed-runs directory in HEART_V2_DIR was NEVER deleted
            self.assertTrue(sibling_marker.is_file())
            self.assertEqual(report["top_perceived_feelings"][0]["name"], "warmth")
            self.assertTrue(report["target_feeling_match"]["matched"])

    def test_produce_score_dict_persists_mirror_feeling_report_in_render_report_json(self) -> None:
        with _numeric_numpy_env() as num:
            fake_mirror_report = {
                "label": "mirror-loop",
                "target_feeling": "warmth",
                "transition_count": 1,
                "span": {"label": "mirror-loop", "wall_s": 2.0, "tau_rings": 3.0, "dilation": 1.0},
                "top_perceived_feelings": [{"name": "warmth", "avg_share": 0.8, "peak_share": 0.8, "count": 1}],
                "target_feeling_match": {"target": "warmth", "matched": True, "match_score": 0.8, "peak_share": 0.8, "avg_share": 0.8, "hits": 1},
                "dial_peaks": {"warmth": 0.8},
                "flooded": False,
                "flooded_count": 0,
                "flood_alerts": [],
                "sections": [],
            }
            score = {
                "title": "loop",
                "bpm": 120,
                "tail_s": 0.0,
                "target_feeling": "warmth",
                "sections": [{"bar": 0, "name": "intro"}],
                "tracks": [{"name": "drums", "instrument": "kit", "events": [{"beat": 0, "hit": "kick"}]}],
            }
            with tempfile.TemporaryDirectory() as td:
                render_dir = Path(td)
                with (
                    mock.patch.object(studio, "SAMPLE_RATE", 100),
                    mock.patch.object(
                        studio,
                        "render_sample_track",
                        side_effect=lambda tr, bpm, tot, sr, **kw: (num.full((2, tot), 0.1, dtype=num.float32), 1),
                    ),
                    mock.patch.object(studio, "apply_track_fx", side_effect=lambda s, *a, **kw: s),
                    mock.patch.object(
                        studio,
                        "master_bus",
                        side_effect=lambda m, *a, **kw: (m, num.full(2, 0.01, dtype=num.float64)),
                    ),
                    mock.patch.object(
                        studio,
                        "analyze_mix",
                        return_value={
                            "peak_dbfs": -6.0,
                            "rms_dbfs": -12.0,
                            "integrated_lufs": -14.0,
                            "stereo": {"stereo_width": 0.1},
                            "engineer_notes": [],
                            "masking_alerts": [],
                        },
                    ),
                    mock.patch.object(studio, "export_multitrack_midi"),
                    mock.patch.object(studio.sf, "write"),
                    mock.patch.object(studio, "run_mirror_hum", return_value=fake_mirror_report) as mirror_mock,
                ):
                    report = studio.produce_score_dict(
                        score, render_dir, run_mirror=True, run_sandbox_heart=True
                    )

                mirror_mock.assert_called_once()
                self.assertEqual(report["mirror_feeling_report"], fake_mirror_report)
                saved = json.loads((render_dir / "render_report.json").read_text(encoding="utf-8"))
                self.assertEqual(saved["mirror_feeling_report"], fake_mirror_report)
                # Backward-compatible fields preserved
                self.assertEqual(saved["schema_version"], 2)
                self.assertEqual(saved["target_feeling"], "warmth")


if __name__ == "__main__":
    unittest.main()
