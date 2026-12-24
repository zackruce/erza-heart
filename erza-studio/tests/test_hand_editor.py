"""Automated Playwright tests for erza-heart-v2/hand-editor.html validation and source preservation."""

from __future__ import annotations

import functools
import http.server
import json
import os
import threading
import unittest
from pathlib import Path

from playwright.sync_api import sync_playwright

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
HEART_V2_DIR = REPO_ROOT / "erza-heart-v2"
SIGNATURES_PATH = HEART_V2_DIR / "crates" / "erza-heart" / "signatures.json"


class _QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


class HandEditorPlaywrightTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        handler = functools.partial(_QuietHandler, directory=str(HEART_V2_DIR))
        cls.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        cls.port = cls.httpd.server_address[1]
        cls.server_thread = threading.Thread(target=cls.httpd.serve_forever, daemon=True)
        cls.server_thread.start()
        cls.url = f"http://127.0.0.1:{cls.port}/hand-editor.html"
        cls.signatures = json.loads(SIGNATURES_PATH.read_text(encoding="utf-8"))

    @classmethod
    def tearDownClass(cls) -> None:
        cls.httpd.shutdown()
        cls.httpd.server_close()

    def test_signature_selection_preserves_hand_source_for_all_19_signatures(self) -> None:
        self.assertEqual(len(self.signatures), 19)
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            for sig_id in sorted(self.signatures.keys()):
                page.select_option("#sigPicker", sig_id)
                self.assertEqual(page.input_value("#source"), "hand", f"{sig_id} overwrote #source")
                preview = json.loads(page.text_content("#preview") or "{}")
                self.assertEqual(preview["source"], "hand")
                self.assertEqual(preview["stimulus"], sig_id)
                self.assertNotIn("surprise", preview)
                hint = page.text_content("#sourceHint") or ""
                self.assertIn("ears", hint)

            if os.environ.get("CAPTURE_SCREENSHOTS") == "1":
                page.select_option("#sigPicker", "motif_return_changed")
                page.screenshot(path="/tmp/hand_editor_valid.png", full_page=True)

            browser.close()

    def test_validation_blocks_ears_uncertainty_and_negative_ts(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")
            page.select_option("#sigPicker", "motif_return_changed")

            # Valid initially
            self.assertFalse(page.is_disabled("#btnDownloadJson"))
            self.assertFalse(page.is_disabled("#btnQueue"))

            # ears + uncertainty 0.75 -> blocked
            page.select_option("#source", "ears")
            page.eval_on_selector("#uncertainty", "el => { el.value = '0.75'; el.dispatchEvent(new Event('input')); }")
            self.assertTrue(page.is_disabled("#btnDownloadJson"))
            self.assertTrue(page.is_disabled("#btnQueue"))
            self.assertIn("0.50 no-emit gate", page.text_content("#err-uncertainty") or "")

            if os.environ.get("CAPTURE_SCREENSHOTS") == "1":
                page.screenshot(path="/tmp/hand_editor_validation_error.png", full_page=True)

            # Reset source to hand, test negative ts -> blocked
            page.select_option("#source", "hand")
            page.fill("#ts", "-5")
            self.assertTrue(page.is_disabled("#btnDownloadJson"))
            self.assertTrue(page.is_disabled("#btnQueue"))
            self.assertIn("invalid ts", page.text_content("#err-ts") or "")

            # Fix ts, clear stimulus -> blocked (no silent unnamed_moment)
            page.fill("#ts", "0")
            page.fill("#stimulus", "   ")
            self.assertTrue(page.is_disabled("#btnDownloadJson"))
            self.assertTrue(page.is_disabled("#btnQueue"))
            self.assertIn("stimulus must not be empty", page.text_content("#err-stimulus") or "")

            browser.close()

    def test_auto_infer_surprise_optional_novelty_and_backfill_preview(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")
            page.select_option("#sigPicker", "motif_return_changed")

            # Default: auto-infer surprise omits "surprise" and omits "novelty"
            m0 = json.loads(page.text_content("#preview") or "{}")
            self.assertNotIn("surprise", m0)
            self.assertNotIn("novelty", m0)

            # Enable explicit surprise and optional novelty
            page.uncheck("#surpriseAuto")
            page.eval_on_selector("#surprise", "el => { el.value = '0.80'; el.dispatchEvent(new Event('input')); }")
            page.check("#noveltyEnabled")
            page.eval_on_selector("#novelty", "el => { el.value = '0.65'; el.dispatchEvent(new Event('input')); }")
            m1 = json.loads(page.text_content("#preview") or "{}")
            self.assertAlmostEqual(m1["surprise"], 0.80)
            self.assertAlmostEqual(m1["novelty"], 0.65)

            # Re-enable auto-infer surprise, clear why & zero dials -> backfill warning + resolved preview
            page.check("#surpriseAuto")
            page.fill("#why", "")
            page.click("#btnResetDials")
            self.assertTrue(page.is_visible("#backfillBanner"))
            backfill_text = page.text_content("#backfillBanner") or ""
            self.assertIn("pushes is empty", backfill_text)
            self.assertIn("why is empty", backfill_text)
            self.assertTrue(page.is_visible("#warn-why"))

            page.click("#tabResolvedJson")
            resolved = json.loads(page.text_content("#preview") or "{}")
            self.assertEqual(resolved["why"], self.signatures["motif_return_changed"]["why"])
            self.assertEqual(resolved["pushes"], self.signatures["motif_return_changed"]["pushes"])
            self.assertEqual(resolved["surprise_source"], "expect_v2")

            if os.environ.get("CAPTURE_SCREENSHOTS") == "1":
                page.screenshot(path="/tmp/hand_editor_backfill_resolved.png", full_page=True)

            browser.close()

    def test_queue_validation_blocks_invalid_batch_export(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")
            page.select_option("#sigPicker", "motif_return_changed")

            # Empty queue disables JSONL download
            self.assertTrue(page.is_disabled("#btnDownloadJsonl"))

            # Queue valid moment -> enables JSONL download
            page.click("#btnQueue")
            self.assertFalse(page.is_disabled("#btnDownloadJsonl"))

            # Inject an invalid queued entry -> inline error & JSONL download disabled
            page.evaluate(
                """() => {
                    const q = window.__handEditor.getQueue();
                    q.push({ ts: -2, source: 'ears', stimulus: 'bad_line', why: '', uncertainty: 0.9, pushes: {} });
                    window.__handEditor.setQueue(q);
                }"""
            )
            self.assertTrue(page.is_disabled("#btnDownloadJsonl"))
            self.assertTrue(page.is_visible("#queueBanner"))
            self.assertIn("quarantine", page.text_content("#queueBannerText") or "")
            self.assertEqual(page.locator(".queue-item.invalid").count(), 1)

            browser.close()

    def test_localstorage_persistence_across_reload(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            page.select_option("#sigPicker", "motif_return_changed")
            page.fill("#why", "persisted custom appraisal line")
            page.click("#btnQueue")
            page.select_option("#sigPicker", "whispered_close_vocal")
            page.click("#btnQueue")
            self.assertEqual(page.text_content("#queueCount"), "2")

            page.reload(wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            self.assertEqual(page.text_content("#queueCount"), "2")
            q = page.evaluate("() => window.__handEditor.getQueue()")
            self.assertEqual(len(q), 2)
            self.assertEqual(q[0]["stimulus"], "motif_return_changed")
            self.assertEqual(q[0]["why"], "persisted custom appraisal line")
            self.assertEqual(q[1]["stimulus"], "whispered_close_vocal")
            self.assertEqual(page.input_value("#stimulus"), "whispered_close_vocal")

            browser.close()

    def test_auto_step_timestamps_and_pacing_warning(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            page.select_option("#sigPicker", "motif_return_changed")
            page.click("#btnQueue")
            page.click("#btnQueue")
            page.click("#btnQueue")

            q = page.evaluate("() => window.__handEditor.getQueue()")
            self.assertEqual(len(q), 3)
            ts_vals = [item["ts"] for item in q]
            self.assertGreaterEqual(ts_vals[1] - ts_vals[0], 0.01)
            self.assertGreaterEqual(ts_vals[2] - ts_vals[1], 0.01)
            self.assertEqual(ts_vals, [0, 2, 4])
            self.assertFalse(page.is_visible("#queuePacingWarn"))

            # Inject all-zero timestamps -> inline pacing warning appears
            page.evaluate(
                """() => {
                    const q = window.__handEditor.getQueue().map(m => ({ ...m, ts: 0 }));
                    window.__handEditor.setQueue(q);
                }"""
            )
            self.assertTrue(page.is_visible("#queuePacingWarn"))
            self.assertIn("0.01s", page.text_content("#queuePacingWarnText") or "")

            browser.close()

    def test_queue_edit_reorder_import_undo_redo_and_guarded_clear(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            page.select_option("#sigPicker", "motif_return_changed")
            page.click("#btnQueue")
            page.select_option("#sigPicker", "whispered_close_vocal")
            page.click("#btnQueue")

            # Edit first queued moment
            page.locator(".queue-edit-btn").nth(0).click()
            self.assertTrue(page.is_visible("#btnUpdateQueueItem"))
            page.fill("#why", "edited moment one")
            page.click("#btnUpdateQueueItem")
            q = page.evaluate("() => window.__handEditor.getQueue()")
            self.assertEqual(q[0]["why"], "edited moment one")

            # Reorder second moment up -> swaps positions
            page.locator(".queue-up-btn").nth(1).click()
            q = page.evaluate("() => window.__handEditor.getQueue()")
            self.assertEqual(q[0]["stimulus"], "whispered_close_vocal")
            self.assertEqual(q[1]["stimulus"], "motif_return_changed")

            # Undo & Redo
            page.click("#btnUndo")
            q = page.evaluate("() => window.__handEditor.getQueue()")
            self.assertEqual(q[0]["stimulus"], "motif_return_changed")
            page.click("#btnRedo")
            q = page.evaluate("() => window.__handEditor.getQueue()")
            self.assertEqual(q[0]["stimulus"], "whispered_close_vocal")

            # Zero dials + Undo toast restores dials
            page.select_option("#sigPicker", "motif_return_changed")
            page.click("#btnResetDials")
            self.assertTrue(page.is_visible("#dialsUndoToast"))
            self.assertEqual(page.input_value("#dial-ache"), "0")
            page.click("#btnUndoToast")
            self.assertEqual(float(page.input_value("#dial-ache")), 0.45)

            # Clear Queue requires inline confirmation
            page.click("#btnClearQueue")
            self.assertTrue(page.is_visible("#clearConfirmBar"))
            self.assertEqual(page.text_content("#queueCount"), "2")
            page.click("#btnConfirmClearQueue")
            self.assertEqual(page.text_content("#queueCount"), "0")
            self.assertTrue(page.is_disabled("#btnDownloadJsonl"))

            # Undo restores cleared queue
            page.click("#btnUndo")
            self.assertEqual(page.text_content("#queueCount"), "2")

            # Import .jsonl and toggle raw JSONL drawer
            sample_jsonl = (
                json.dumps({"ts": 8.0, "source": "hand", "stimulus": "buildup_tension", "why": "imported 1", "uncertainty": 0.1, "pushes": {"tension": 0.4}})
                + "\n"
                + json.dumps({"ts": 10.0, "source": "hand", "stimulus": "deceptive_cadence_beautiful", "why": "imported 2", "uncertainty": 0.1, "pushes": {"wonder": 0.5}})
                + "\n"
            )
            page.set_input_files(
                "#jsonlImportFile",
                {"name": "song.jsonl", "mimeType": "application/x-ndjson", "buffer": sample_jsonl.encode("utf-8")},
            )
            self.assertEqual(page.text_content("#queueCount"), "4")
            page.click("#btnToggleRawJsonl")
            self.assertEqual(page.get_attribute("#btnToggleRawJsonl", "aria-expanded"), "true")
            self.assertIn("imported 2", page.text_content("#queuePreview") or "")

            browser.close()

    def test_accessibility_labels_live_region_and_mobile_viewport_no_overflow(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 375, "height": 812})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            audit = page.evaluate(
                """() => {
                    const dialSliders = Array.from(document.querySelectorAll('#dials input[type="range"]'));
                    const unlabeledDials = dialSliders.filter(el => {
                        if (!el.id) return true;
                        const lbl = document.querySelector(`label[for="${el.id}"]`);
                        return !lbl || !el.getAttribute('aria-label');
                    }).length;
                    const labels = Array.from(document.querySelectorAll('label'));
                    const orphanLabels = labels.filter(lbl => {
                        const forId = lbl.getAttribute('for');
                        if (forId) return !document.getElementById(forId);
                        return !lbl.querySelector('input, select, textarea');
                    }).map(l => l.textContent.trim());
                    const sigStatus = document.getElementById('sigStatus');
                    const pickerRect = document.getElementById('sigPicker').getBoundingClientRect();
                    return {
                        dialCount: dialSliders.length,
                        unlabeledDials,
                        orphanLabels,
                        sigStatusLive: sigStatus.getAttribute('aria-live'),
                        sigStatusRole: sigStatus.getAttribute('role'),
                        scrollWidth: document.documentElement.scrollWidth,
                        innerWidth: window.innerWidth,
                        pickerWidth: pickerRect.width
                    };
                }"""
            )

            self.assertEqual(audit["dialCount"], 19)
            self.assertEqual(audit["unlabeledDials"], 0)
            self.assertEqual(audit["orphanLabels"], [])
            self.assertEqual(audit["sigStatusLive"], "polite")
            self.assertEqual(audit["sigStatusRole"], "status")
            self.assertLessEqual(
                audit["scrollWidth"],
                audit["innerWidth"],
                f"Horizontal overflow at 375x812: scrollWidth={audit['scrollWidth']} > innerWidth={audit['innerWidth']}",
            )
            self.assertGreaterEqual(audit["pickerWidth"], 200)

            if os.environ.get("CAPTURE_SCREENSHOTS") == "1":
                page.select_option("#sigPicker", "motif_return_changed")
                page.click("#btnQueue")
                page.screenshot(path="/tmp/hand_editor_mobile.png", full_page=True)

            browser.close()

    def test_signature_upload_rejects_malformed_json_and_preserves_picker(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            # Upload malformed array JSON [123, "bad"]
            page.set_input_files(
                "#sigFile",
                {"name": "bad.json", "mimeType": "application/json", "buffer": b'[123, "bad"]'},
            )
            status_text = page.text_content("#sigStatus") or ""
            self.assertIn("Invalid signatures JSON", status_text)
            self.assertEqual(page.locator("#sigPicker option").count(), 20)

            # Upload object with unknown dial name
            bad_dial_payload = json.dumps({"custom_bad": {"pushes": {"not_a_real_dial": 0.5}}}).encode("utf-8")
            page.set_input_files(
                "#sigFile",
                {"name": "bad_dial.json", "mimeType": "application/json", "buffer": bad_dial_payload},
            )
            self.assertIn("unknown dial", page.text_content("#sigStatus") or "")
            self.assertEqual(page.locator("#sigPicker option").count(), 20)

            browser.close()

    def test_offline_trajectory_preview_sparklines_feelings_flood_and_click_sync(self) -> None:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            page = browser.new_page(viewport={"width": 1360, "height": 960})
            page.goto(self.url, wait_until="networkidle")
            page.wait_for_function("document.querySelectorAll('#sigPicker option').length === 20")

            # Sequence a 4-moment song arc
            for sig in [
                "motif_return_changed",
                "buildup_tension",
                "whispered_close_vocal",
                "deceptive_cadence_beautiful",
            ]:
                page.select_option("#sigPicker", sig)
                page.click("#btnQueue")

            self.assertGreaterEqual(page.locator("#trajectorySvg .trajectory-sparkline").count(), 1)
            self.assertEqual(page.locator("#trajectorySvg .trajectory-node").count(), 4)
            self.assertEqual(page.locator("#feelingBands .feeling-band-chip").count(), 4)
            self.assertIn("flood: clear", page.text_content("#trajectoryFloodBadge") or "")

            # Click second timeline point -> highlights corresponding queue card & updates inspector
            page.locator('#trajectorySvg .trajectory-node[data-queue-idx="1"]').click()
            self.assertEqual(page.locator('.queue-item.selected[data-queue-idx="1"]').count(), 1)
            self.assertIn("Moment #2", page.text_content("#trajectoryInspector") or "")

            if os.environ.get("CAPTURE_SCREENSHOTS") == "1":
                page.screenshot(path="/tmp/hand_editor_trajectory.png", full_page=True)

            # Trigger flood threshold (> 0.92) with high-intensity pushes
            page.evaluate(
                """() => {
                    const q = window.__handEditor.getQueue();
                    q.push(
                        { ts: 10.0, source: 'hand', stimulus: 'peak_surge_1', why: 'surge 1', surprise: 0.95, uncertainty: 0.0, pushes: { tension: 0.90, fear: 0.85 } },
                        { ts: 12.0, source: 'hand', stimulus: 'peak_surge_2', why: 'surge 2', surprise: 0.95, uncertainty: 0.0, pushes: { tension: 0.95, fear: 0.90 } }
                    );
                    window.__handEditor.setQueue(q);
                }"""
            )
            traj = page.evaluate("() => window.__handEditor.getTrajectory()")
            self.assertTrue(traj["anyFlooded"])
            self.assertIn("FLOODED", page.text_content("#trajectoryFloodBadge") or "")
            self.assertGreaterEqual(page.locator("#trajectorySvg .flood-marker").count(), 1)

            if os.environ.get("CAPTURE_SCREENSHOTS") == "1":
                page.screenshot(path="/tmp/hand_editor_flooded.png", full_page=True)

            browser.close()


if __name__ == "__main__":
    unittest.main()
