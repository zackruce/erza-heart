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


if __name__ == "__main__":
    unittest.main()
