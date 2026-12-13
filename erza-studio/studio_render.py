#!/usr/bin/env python3
"""
Backwards-compatible wrapper for Erza Studio v2 (`studio.py`).

Keeps every existing `python studio_render.py <score.json> [--mirror] [--full-ears]
[--build-catalog] [--out-dir ...]` command working seamlessly while routing through
the upgraded Studio v2 engine.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from studio import (
    RENDERS_DIR,
    build_catalog,
    clean_cli_exit,
    produce_score_dict,
    resolve_score_input,
    slugify,
)


def main() -> None:
    ap = argparse.ArgumentParser(description="Erza Studio — Headless AI-DAW Score Renderer (v2 Engine)")
    ap.add_argument("score_json", type=Path, nargs="?", default=None, help="Path to Erza's score JSON file")
    ap.add_argument("--out-dir", type=Path, default=None, help="Override render output directory")
    ap.add_argument("--genre", choices=["edm", "pop", "ballad"], default=None, help="Mastering & meter target genre")
    ap.add_argument("--mp3", action="store_true", help="Also export 160k MP3")
    ap.add_argument("--b64-chunks", action="store_true", help="Also export 200KB base64 MP3 chunks")
    ap.add_argument("--build-catalog", action="store_true", help="Rebuild instruments-catalog.json")
    ap.add_argument("--mirror", action="store_true", help="Run fast DSP Mirror Hum after render")
    ap.add_argument("--full-ears", action="store_true", help="Run full CUDA ONNX erza-ears after render")
    ap.add_argument("--guide-vocals", action="store_true", help="Render fast SFZ timing guide instead of GPU SoulX-Singer")
    args = ap.parse_args()

    if args.build_catalog:
        build_catalog()
        if args.score_json is None:
            return
    if args.score_json is None:
        ap.error("Provide a score_json path or --build-catalog")

    score_path, proj_dir = resolve_score_input(args.score_json)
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
        guide_vocals=args.guide_vocals,
    )


if __name__ == "__main__":
    main()
    clean_cli_exit(0)
