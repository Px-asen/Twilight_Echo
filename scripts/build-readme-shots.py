#!/usr/bin/env python3
"""Builds the README screenshot spreads in assets/readme/ as WebP.

The layouts live in scripts/readme-shots.html. This script serves the repo on localhost, opens
that page in headless Edge (or Chrome) and saves the WebP data URLs the page prints. Any PNG
captures in assets/screenshots/nova/ are first turned into full-size WebP masters next to them;
the spreads are always composed from the .webp masters.

    python scripts/build-readme-shots.py            # masters (if any PNGs) + every spread
    python scripts/build-readme-shots.py wall hero-dark

Set EDGE=<path to msedge.exe or chrome.exe> if the browser isn't found.
"""

from __future__ import annotations

import base64
import functools
import html
import http.server
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
SHOTS = ASSETS / "screenshots" / "nova"

BROWSERS = [
    os.environ.get("EDGE", ""),
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    shutil.which("msedge") or "",
    shutil.which("chrome") or "",
    shutil.which("chromium") or "",
]


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


def browser() -> str:
    for path in BROWSERS:
        if path and Path(path).is_file():
            return path
    sys.exit("No Edge or Chrome found; set EDGE to the browser executable.")


def render(url: str) -> str:
    with tempfile.TemporaryDirectory() as profile:
        run = subprocess.run(
            [
                browser(),
                "--headless=new",
                "--disable-gpu",
                "--no-first-run",
                f"--user-data-dir={profile}",
                "--virtual-time-budget=120000",
                "--dump-dom",
                url,
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=600,
        )
    return run.stdout


def compose(port: int, query: str) -> None:
    dom = render(f"http://127.0.0.1:{port}/scripts/readme-shots.html?{query}")
    error = re.search(r'<pre id="error">(.*?)</pre>', dom, re.S)
    if error or 'id="done"' not in dom:
        sys.exit("Composer failed:\n" + html.unescape(error.group(1) if error else dom[-2000:]))
    for name, data in re.findall(r'<pre data-out="([^"]+)">data:image/webp;base64,([^<]+)</pre>', dom):
        out = ASSETS / f"{name}.webp"
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes(base64.b64decode(data))
        print(f"{out.relative_to(ROOT)}  {out.stat().st_size // 1024} KB")


def main(only: list[str]) -> None:
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(ROOT)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]
    try:
        masters = sorted(p.stem for p in SHOTS.glob("*.png"))
        if masters:
            compose(port, f"masters={','.join(masters)}")
        compose(port, f"spreads=1&only={','.join(only)}")
    finally:
        server.shutdown()


if __name__ == "__main__":
    main(sys.argv[1:])
