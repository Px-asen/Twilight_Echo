"""Convert the pinned Rhine Demibold web face without changing glyph outlines.

The source and license live in resources/font/rhine. Run with fonttools and
brotli on PYTHONPATH; normal Cargo builds consume the checked-in TTF.
"""

import json
from pathlib import Path
import runpy

from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[1]
def convert(style, weight):
    source = ROOT / f"resources/font/rhine/MiSans-{style}.woff2"
    output = ROOT / f"resources/font/native/Rhine-{style}.ttf"
    normalize = runpy.run_path(str(ROOT / "scripts/build-gpui-fonts.py"))["normalize_names"]
    face = TTFont(source)
    cmap = face.getBestCmap().copy()
    metrics = face["hmtx"].metrics.copy()
    normalize(face, f"Twilight Rhine {style}", style, weight)
    face.save(output)
    native = TTFont(output)
    assert native.getBestCmap() == cmap
    assert native["hmtx"].metrics == metrics
    sample = "SYNTHETIC ENSEMBLE WITH A VERY LONG ARTIST CREDIT"
    manifest = {
        "file": output.name,
        "family": f"Twilight Rhine {style}",
        "weight": weight,
        "source": source.relative_to(ROOT).as_posix(),
        "consumer": "com.twilightecho.experience.rhine-lab/0.2.9",
        "characters": len(cmap),
        "artistAdvanceAt12px": sum(metrics[cmap[ord(c)]][0] for c in sample) * 12 / face["head"].unitsPerEm,
    }
    output.with_suffix(".json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf8")
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    import sys
    for style, weight in [("Light", 300), ("Regular", 400), ("Demibold", 600), ("Bold", 700)]:
        if len(sys.argv) == 1 or style in sys.argv[1:]:
            convert(style, weight)
