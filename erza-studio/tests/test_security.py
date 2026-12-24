"""Unit tests for erza-studio path containment, VST3 discovery, parameter allowlisting, and exports."""

from __future__ import annotations

import json
import os
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

STUDIO_DIR = Path(__file__).resolve().parent.parent
if str(STUDIO_DIR) not in sys.path:
    sys.path.insert(0, str(STUDIO_DIR))


def _install_optional_audio_stubs() -> None:
    """Install lightweight stubs when optional native audio libs are absent in CI."""
    if "numpy" not in sys.modules:
        np_stub = types.ModuleType("numpy")
        np_stub.float32 = float
        np_stub.float64 = float
        np_stub.ndarray = list
        np_stub.asarray = lambda x, dtype=None: x
        np_stub.zeros = lambda shape, dtype=None: [[0.0] * shape[1] for _ in range(shape[0])]
        np_stub.clip = lambda v, lo, hi: max(lo, min(hi, v))
        np_stub.stack = lambda arrs, axis=0: list(arrs)
        np_stub.sqrt = lambda x: x
        np_stub.abs = lambda x: x
        np_stub.max = lambda x: 0.0
        np_stub.mean = lambda x: 0.0
        np_stub.log10 = lambda x: 0.0
        np_stub.maximum = lambda a, b: a
        np_stub.minimum = lambda a, b: a
        np_stub.pad = lambda x, *a, **kw: x
        np_stub.empty = lambda n, dtype=None: [0.0] * n
        np_stub.empty_like = lambda x: x
        np_stub.linspace = lambda a, b, n, dtype=None: [0.0] * n
        np_stub.arange = lambda n, dtype=None: list(range(n))
        np_stub.interp = lambda x, xp, fp: [0.0] * len(x)
        np_stub.cumsum = lambda x: x
        np_stub.insert = lambda x, i, v: x
        np_stub.power = lambda a, b: a
        np_stub.log2 = lambda x: x
        np_stub.repeat = lambda x, n, axis=0: x

        stride_mod = types.ModuleType("numpy.lib.stride_tricks")
        stride_mod.sliding_window_view = lambda a, w: a
        lib_mod = types.ModuleType("numpy.lib")
        lib_mod.stride_tricks = stride_mod
        np_stub.lib = lib_mod

        sys.modules["numpy"] = np_stub
        sys.modules["numpy.lib"] = lib_mod
        sys.modules["numpy.lib.stride_tricks"] = stride_mod

    if "soundfile" not in sys.modules:
        sf_stub = types.ModuleType("soundfile")
        sf_stub.read = lambda *a, **kw: ([], 44100)
        sf_stub.write = lambda *a, **kw: None
        sys.modules["soundfile"] = sf_stub

    if "mido" not in sys.modules:
        mido_stub = types.ModuleType("mido")
        mido_stub.Message = type("Message", (), {"__init__": lambda self, *a, **kw: None})
        mido_stub.MetaMessage = type("MetaMessage", (), {"__init__": lambda self, *a, **kw: None})
        mido_stub.MidiFile = type("MidiFile", (), {"__init__": lambda self, *a, **kw: None})
        mido_stub.MidiTrack = list
        mido_stub.bpm2tempo = lambda bpm: int(60_000_000 / bpm)
        mido_stub.second2tick = lambda s, tpq, tempo: 0
        sys.modules["mido"] = mido_stub

    if "pedalboard" not in sys.modules:
        pb_stub = types.ModuleType("pedalboard")

        class _Passthrough:
            def __init__(self, *a, **kw):
                pass

            def __call__(self, audio, sr=44100, reset=True):
                return audio

        pb_stub.Pedalboard = _Passthrough
        pb_stub.HighpassFilter = _Passthrough
        pb_stub.LowpassFilter = _Passthrough
        pb_stub.LowShelfFilter = _Passthrough
        pb_stub.HighShelfFilter = _Passthrough
        pb_stub.PeakFilter = _Passthrough
        pb_stub.Compressor = _Passthrough
        pb_stub.Chorus = _Passthrough
        pb_stub.Delay = _Passthrough
        pb_stub.Reverb = _Passthrough
        pb_stub.Gain = _Passthrough
        pb_stub.load_plugin = mock.Mock(side_effect=AssertionError("pedalboard.load_plugin must not be called"))
        sys.modules["pedalboard"] = pb_stub


_install_optional_audio_stubs()

from engine import mixer, sampler, security, vocal_booth, vst_pool
import studio


class FakeAudioArray:
    """Minimal 2D array stub compatible with mixer.apply_track_fx and master_bus."""

    def __init__(self, length: int = 8) -> None:
        self.shape = (2, length)
        self.ndim = 2

    def __mul__(self, other):
        return self

    def __add__(self, other):
        return self

    def astype(self, _dtype):
        return self

    def __getitem__(self, idx):
        return [0.0] * self.shape[1]


class FakePlugin:
    """Mock VST3 plugin exposing an allowlisted `parameters` dict and internal `raw_state`."""

    def __init__(self, allowed_params: dict[str, object]) -> None:
        self.parameters = dict(allowed_params)
        self.raw_state = b"initial-raw-state"
        self.preset_data = b"initial-preset"
        self.mix = 0.25
        self.decay = 1.0
        self.set_calls: list[tuple[str, object]] = []

    def __setattr__(self, name: str, value: object) -> None:
        if name in self.__dict__ and name != "set_calls" and "set_calls" in self.__dict__:
            self.set_calls.append((name, value))
        super().__setattr__(name, value)

    def reset(self) -> None:
        pass

    def __call__(self, audio, sr=44100, duration=None, sample_rate=44100, reset=True):
        return audio


class SecurityHelperTests(unittest.TestCase):
    def test_validate_untrusted_relpath_blocks_escapes(self) -> None:
        bad_inputs = [
            "",
            "   ",
            "/etc/passwd",
            "\\Windows\\System32\\cmd.exe",
            "C:\\Users\\evil\\plugin.vst3",
            "C:relative_drive.wav",
            "../secret.wav",
            "sub/../../secret.wav",
            "sub\\..\\..\\secret.wav",
            "good\x00.wav",
            ".",
        ]
        for raw in bad_inputs:
            with self.subTest(raw=raw):
                with self.assertRaises(security.PathContainmentError):
                    security.validate_untrusted_relpath(raw)

    def test_validate_untrusted_relpath_allows_nested_relative(self) -> None:
        self.assertEqual(security.validate_untrusted_relpath("Pads/Bell Pad.fxp"), Path("Pads/Bell Pad.fxp"))
        self.assertEqual(security.validate_untrusted_relpath(r"kicks\kick01.wav"), Path("kicks/kick01.wav"))

    def test_ensure_within_roots_blocks_escaping_symlink(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td) / "root"
            outside = Path(td) / "outside"
            root.mkdir()
            outside.mkdir()
            secret = outside / "secret.wav"
            secret.write_bytes(b"secret")
            link = root / "escape.wav"
            os.symlink(secret, link)

            with self.assertRaises(security.PathContainmentError):
                security.ensure_within_roots(link, (root,), label="test")


class VstPoolSecurityTests(unittest.TestCase):
    def setUp(self) -> None:
        self._td = tempfile.TemporaryDirectory()
        base = Path(self._td.name)
        self.local_vst = base / "local_vst3"
        self.sys_vst = base / "sys_vst3"
        self.outside = base / "outside"
        self.surge_factory = base / "surge_factory"
        self.surge_3rd = base / "surge_3rd"
        self.instruments = base / "instruments"
        for d in (self.local_vst, self.sys_vst, self.outside, self.surge_factory, self.surge_3rd, self.instruments):
            d.mkdir(parents=True)

        # Installed local VST3 plugin
        self.valid_vst = self.local_vst / "DragonflyHallReverb.vst3"
        self.valid_vst.write_bytes(b"fake-vst3")

        # Outside malicious VST3 + symlink inside LOCAL_VST3_DIR pointing outside
        self.outside_vst = self.outside / "evil.vst3"
        self.outside_vst.write_bytes(b"evil-vst3")
        os.symlink(self.outside_vst, self.local_vst / "linked_evil.vst3")

        # Surge patch + escaping symlink
        (self.surge_factory / "Pads").mkdir()
        self.valid_patch = self.surge_factory / "Pads" / "Bell Pad.fxp"
        self.valid_patch.write_bytes(b"sub3data")
        self.outside_patch = self.outside / "evil.fxp"
        self.outside_patch.write_bytes(b"sub3evil")
        os.symlink(self.outside_patch, self.surge_factory / "escape.fxp")

        # SFZ instrument + escaping symlink
        (self.instruments / "piano").mkdir()
        self.valid_sfz = self.instruments / "piano" / "grand.sfz"
        self.valid_sfz.write_text("<region> sample=a.wav\n", encoding="utf-8")
        self.outside_sfz = self.outside / "evil.sfz"
        self.outside_sfz.write_text("<region>\n", encoding="utf-8")
        os.symlink(self.outside_sfz, self.instruments / "escape.sfz")

    def tearDown(self) -> None:
        self._td.cleanup()

    def test_resolve_vst3_fx_and_load_fx_block_outside_paths(self) -> None:
        load_mock = mock.Mock()
        with (
            mock.patch.object(vst_pool, "LOCAL_VST3_DIR", self.local_vst),
            mock.patch.object(vst_pool, "SYSTEM_VST3_DIR", self.sys_vst),
            mock.patch.object(vst_pool, "_VST3_CACHE", None),
            mock.patch.object(vst_pool.pedalboard, "load_plugin", load_mock),
        ):
            # Discovery ignores escaping symlink
            discovered = vst_pool.discover_vst3_plugins(refresh=True)
            self.assertIn("dragonflyhallreverb", discovered)
            self.assertNotIn("linked_evil", discovered)

            # Valid installed plugin resolves cleanly
            self.assertEqual(vst_pool.resolve_vst3_fx("DragonflyHallReverb"), self.valid_vst.resolve())

            # Outside path, traversal, and Windows path all fail BEFORE load_plugin
            pool = vst_pool.StudioEnginePool()
            for bad in (str(self.outside_vst), "../outside/evil.vst3", r"C:\evil\bad.vst3", "sub/evil.vst3"):
                with self.subTest(bad=bad):
                    with self.assertRaises(security.PathContainmentError):
                        pool.load_fx(bad)
            load_mock.assert_not_called()

    def test_resolve_surge_patch_containment(self) -> None:
        with (
            mock.patch.object(vst_pool, "SURGE_PATCHES_ROOT", self.surge_factory),
            mock.patch.object(vst_pool, "SURGE_3RDPARTY_ROOT", self.surge_3rd),
            mock.patch.object(vst_pool, "_SURGE_INDEX", None),
        ):
            self.assertEqual(vst_pool.resolve_surge_patch("surge:Pads/Bell Pad"), self.valid_patch.resolve())
            self.assertEqual(vst_pool.resolve_surge_patch("surge:Bell Pad"), self.valid_patch.resolve())

            for bad in (str(self.outside_patch), "surge:../outside/evil.fxp", "surge:escape.fxp"):
                with self.subTest(bad=bad):
                    with self.assertRaises(security.PathContainmentError):
                        vst_pool.resolve_surge_patch(bad)

    def test_resolve_sfz_path_and_render_sfz_containment(self) -> None:
        with mock.patch.object(vst_pool, "INSTRUMENTS_DIR", self.instruments):
            self.assertEqual(vst_pool.resolve_sfz_path("piano/grand.sfz"), self.valid_sfz.resolve())

            for bad in (str(self.outside_sfz), "../outside/evil.sfz", "escape.sfz"):
                with self.subTest(bad=bad):
                    with self.assertRaises(security.PathContainmentError):
                        vst_pool.resolve_sfz_path(bad)

            pool = vst_pool.StudioEnginePool()
            with self.assertRaises(security.PathContainmentError):
                pool.render_sfz(self.outside_sfz, [], 1.0)


class SamplerSecurityTests(unittest.TestCase):
    def test_resolve_sample_path_containment(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            samples_dir = base / "samples"
            outside = base / "outside"
            (samples_dir / "kicks").mkdir(parents=True)
            outside.mkdir()

            valid = samples_dir / "kicks" / "kick01.wav"
            valid.write_bytes(b"RIFF")
            secret = outside / "secret.wav"
            secret.write_bytes(b"RIFF")
            os.symlink(secret, samples_dir / "link.wav")

            with mock.patch.object(sampler, "SAMPLES_DIR", samples_dir):
                self.assertEqual(sampler.resolve_sample_path("sample:kicks/kick01"), valid.resolve())
                self.assertEqual(sampler.resolve_sample_path("kick01"), valid.resolve())

                listed = [item["rel_path"] for item in sampler.list_samples()]
                self.assertEqual(listed, ["kicks/kick01.wav"])

                for bad in (str(secret), "sample:../outside/secret.wav", "sample:link.wav"):
                    with self.subTest(bad=bad):
                        with self.assertRaises(security.PathContainmentError):
                            sampler.resolve_sample_path(bad)


class VocalBoothSecurityTests(unittest.TestCase):
    def test_voice_entry_ref_and_prompt_meta_containment(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            voices_dir = base / "voices"
            outside = base / "outside"
            voices_dir.mkdir()
            outside.mkdir()

            valid_wav = voices_dir / "erza-01.wav"
            valid_wav.write_bytes(b"RIFF")
            valid_meta = voices_dir / "erza-01.meta.json"
            valid_meta.write_text("{}", encoding="utf-8")

            outside_wav = outside / "secret.wav"
            outside_wav.write_bytes(b"RIFF")
            outside_meta = outside / "secret.meta.json"
            outside_meta.write_text("{}", encoding="utf-8")
            os.symlink(outside_wav, voices_dir / "symlink.wav")

            reg = {
                "active_voice": "erza-01",
                "voices": [
                    {"name": "erza-01", "ref_wav": "erza-01.wav", "prompt_meta": "erza-01.meta.json"},
                    {"name": "bad-ref", "ref_wav": "../outside/secret.wav", "prompt_meta": "erza-01.meta.json"},
                    {"name": "bad-abs-ref", "ref_wav": str(outside_wav)},
                    {"name": "bad-meta", "ref_wav": "erza-01.wav", "prompt_meta": "../outside/secret.meta.json"},
                ],
            }
            reg_path = voices_dir / "voices.json"
            reg_path.write_text(json.dumps(reg), encoding="utf-8")

            with (
                mock.patch.object(vocal_booth, "VOICES_DIR", voices_dir),
                mock.patch.object(vocal_booth, "VOICES_REGISTRY", reg_path),
            ):
                # Valid voice resolves cleanly
                self.assertEqual(vocal_booth.resolve_voice_ref("erza-voice"), valid_wav.resolve())
                entry = vocal_booth.resolve_voice_entry("erza-voice")
                self.assertIsNotNone(entry)
                self.assertEqual(vocal_booth.resolve_voice_prompt_meta(entry, valid_wav), valid_meta.resolve())

                # Direct traversal and escaping symlink are rejected
                for bad_spec in ("voice:../outside/secret", f"voice:{outside_wav}", "voice:symlink"):
                    with self.subTest(bad_spec=bad_spec):
                        with self.assertRaises(security.PathContainmentError):
                            vocal_booth.resolve_voice_entry(bad_spec)

                # Tampered registry entries for ref_wav and prompt_meta are rejected
                with self.assertRaises(security.PathContainmentError):
                    vocal_booth.resolve_voice_ref("voice:bad-ref")
                with self.assertRaises(security.PathContainmentError):
                    vocal_booth.resolve_voice_ref("voice:bad-abs-ref")
                bad_meta_entry = vocal_booth.resolve_voice_entry("voice:bad-meta")
                with self.assertRaises(security.PathContainmentError):
                    vocal_booth.resolve_voice_prompt_meta(bad_meta_entry, valid_wav)


class PluginParameterAllowlistTests(unittest.TestCase):
    def test_apply_plugin_params_allows_real_params_and_blocks_internal_attrs(self) -> None:
        plugin = FakePlugin({"mix": object(), "decay": object()})
        security.apply_plugin_params(plugin, {"mix": 0.75, "decay": 2.5}, plugin_name="Reverb")
        self.assertEqual(plugin.mix, 0.75)
        self.assertEqual(plugin.decay, 2.5)

        for bad_key in ("raw_state", "preset_data", "__class__", "__dict__", "unknown_attr"):
            with self.subTest(bad_key=bad_key):
                before_calls = list(plugin.set_calls)
                with self.assertRaises(security.PluginParameterError):
                    security.apply_plugin_params(plugin, {bad_key: b"pwned"}, plugin_name="Reverb")
                self.assertEqual(plugin.set_calls, before_calls)
                self.assertEqual(plugin.raw_state, b"initial-raw-state")

    def test_mixer_and_render_surge_reject_raw_state(self) -> None:
        plugin = FakePlugin({"mix": object()})

        class FakePool:
            def load_fx(self, _name: str):
                return plugin

        audio = FakeAudioArray()
        with self.assertRaises(security.PluginParameterError):
            mixer.apply_track_fx(
                audio,
                {"vst_fx": [{"name": "Reverb", "params": {"raw_state": b"evil"}}]},
                pool=FakePool(),
            )
        self.assertEqual(plugin.raw_state, b"initial-raw-state")

        with (
            mock.patch.object(mixer, "compute_lufs_and_short_term", return_value=(-70.0, [])),
            mock.patch.object(mixer, "_lookahead_limiter", side_effect=lambda x, **kw: x),
        ):
            with self.assertRaises(security.PluginParameterError):
                mixer.master_bus(
                    audio,
                    {"vst_fx": [{"name": "Reverb", "params": {"preset_data": b"evil"}}]},
                    pool=FakePool(),
                )
        self.assertEqual(plugin.preset_data, b"initial-preset")

        surge_plugin = FakePlugin({"filter_cutoff": object()})
        pool = vst_pool.StudioEnginePool()
        pool._surge = surge_plugin
        with self.assertRaises(security.PluginParameterError):
            pool.render_surge(None, [], 1.0, param_overrides={"raw_state": b"evil"})
        self.assertEqual(surge_plugin.raw_state, b"initial-raw-state")


class StudioExportAndMirrorSecurityTests(unittest.TestCase):
    def test_cmd_export_release_sanitizes_traversal_slug(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            renders_dir = base / "renders"
            exports_dir = base / "exports"
            render_folder = renders_dir / "song"
            render_folder.mkdir(parents=True)
            (render_folder / "song.wav").write_bytes(b"RIFF")
            (render_folder / "render_report.json").write_text(
                json.dumps({"slug": "../escaped_export"}), encoding="utf-8"
            )

            with (
                mock.patch.object(studio, "RENDERS_DIR", renders_dir),
                mock.patch.object(studio, "EXPORTS_DIR", exports_dir),
            ):
                studio.cmd_export_release(render_folder, make_mp3=False)

            self.assertFalse((base / "escaped_export").exists())
            self.assertTrue((exports_dir / "escaped-export" / "song.wav").is_file())

    def test_run_mirror_hum_blocks_traversal_in_manifest_filename(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            heart_dir = Path(td) / "heart"
            outbox_dir = heart_dir / "outbox"
            outbox_dir.mkdir(parents=True)
            ears_exe = heart_dir / "erza-ears.exe"
            heart_exe = heart_dir / "erza-heart.exe"
            ears_exe.write_bytes(b"exe")
            heart_exe.write_bytes(b"exe")

            manifest_path = outbox_dir / "manifest.json"
            for bad_filename in ("../escaped.jsonl", "/etc/passwd"):
                manifest_path.write_text(
                    json.dumps({"files": [{"filename": bad_filename}]}), encoding="utf-8"
                )
                fake_ears_res = types.SimpleNamespace(
                    returncode=0, stdout=f"manifest: outbox/manifest.json\n", stderr=""
                )
                sub_mock = mock.Mock(return_value=fake_ears_res)

                with (
                    self.subTest(bad_filename=bad_filename),
                    mock.patch.object(studio, "HEART_V2_DIR", heart_dir),
                    mock.patch.object(studio, "EARS_EXE", ears_exe),
                    mock.patch.object(studio, "HEART_EXE", heart_exe),
                    mock.patch.object(studio.subprocess, "run", sub_mock),
                ):
                    with self.assertRaises(security.PathContainmentError):
                        studio.run_mirror_hum(heart_dir / "test.wav", label="test", sandbox_heart=True)
                    # Only erza-ears was invoked; erza-heart was NEVER invoked
                    self.assertEqual(sub_mock.call_count, 1)


if __name__ == "__main__":
    unittest.main()
