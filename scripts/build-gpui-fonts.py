"""Build native OpenType faces from the unchanged bundled web font outlines.

Run with fonttools and brotli on PYTHONPATH. Outputs are checked in, so normal
Cargo builds need neither Python nor a font download. Keep source licenses in
resources/font alongside these generated files.
"""

from pathlib import Path
from tempfile import TemporaryDirectory
import json

from fontTools.merge import Merger
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "resources/font"
OUTPUT = SOURCE / "native"


def normalize_names(font, family, style, weight):
    # DirectWrite groups faces by OpenType family rather than CSS @font-face.
    names = font["name"]
    for record in list(names.names):
        if record.nameID in (1, 2, 3, 4, 6, 16, 17):
            names.names.remove(record)
    values = {1: family, 2: style, 3: f"{family}-{style}",
              4: f"{family} {style}", 6: f"{family.replace(' ', '')}-{style}",
              16: family, 17: style}
    for name_id, value in values.items():
        names.setName(value, name_id, 3, 1, 0x409)
    font["OS/2"].usWeightClass = weight
    font["OS/2"].fsSelection &= ~0x61
    font["OS/2"].fsSelection |= 0x20 if weight >= 700 else (0x40 if weight == 400 else 0)
    # All faces differ only in weight; preserve one WWS family in DirectWrite.
    font["OS/2"].fsSelection |= 0x100
    font["head"].macStyle &= ~3
    if weight >= 700:
        font["head"].macStyle |= 1
    font.flavor = None


def archive_caption():
    """CSS vertical-rl rotates this single Latin line; SVG uses the shipped Inter outlines."""
    from fontTools.pens.svgPathPen import SVGPathPen
    face = TTFont(OUTPUT / "Inter-400.ttf")
    glyphs, cmap = face.getGlyphSet(), face.getBestCmap()
    scale = 8 / face["head"].unitsPerEm
    svg, x = [], 0.0
    for ch in "ALL YOURS":
        name = cmap[ord(ch)]
        pen = SVGPathPen(glyphs)
        glyphs[name].draw(pen)
        if pen.getCommands():
            svg.append(f'<path transform="translate(0 {x:.3f}) matrix(0 {scale} {scale} 0 2 0)" d="{pen.getCommands()}"/>')
        x += glyphs[name].width * scale + 1.2
    (OUTPUT / "ArchiveAllYours.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 {x:.3f}" fill="currentColor">'+"".join(svg)+"</svg>\n", encoding="utf8")


def archive_display_face():
    """ArchiveHome uses the display outline at weight 500; the source family name is reserved."""
    source = SOURCE / "Lora-latin-wght-normal.woff2"
    face = instantiateVariableFont(TTFont(source), {"wght": 500}, inplace=True)
    normalize_names(face, "Twilight Archive Serif", "Medium", 500)
    destination = OUTPUT / "ArchiveSerif-500.ttf"
    face.save(destination)
    return {"file": destination.name, "family": "Twilight Archive Serif", "weight": 500,
            "characters": len(face.getBestCmap()), "sources": [source.relative_to(ROOT).as_posix()]}


def space_grotesk_fonts():
    source = SOURCE / "SpaceGrotesk-latin-wght-normal.woff2"
    manifest = []
    for style, weight in [("Regular", 400), ("Medium", 500), ("SemiBold", 600), ("DemiBold", 650), ("Bold", 700)]:
        face = TTFont(source, recalcTimestamp=False)
        expected = set(face.getBestCmap())
        instantiateVariableFont(face, {"wght": weight}, inplace=True)
        normalize_names(face, "Space Grotesk", style, weight)
        destination = OUTPUT / f"SpaceGrotesk-{weight}.ttf"
        face.save(destination)
        assert expected == set(TTFont(destination).getBestCmap())
        manifest.append({"file": destination.name, "family": "Space Grotesk", "weight": weight,
                         "characters": len(expected), "sources": [source.relative_to(ROOT).as_posix()]})
    return manifest


def deck_fonts():
    """Use the same mono digits and Phosphor Regular glyphs as HiFiSidebar.css."""
    import shutil
    source = SOURCE / "JetBrainsMono-latin-wght-normal.woff2"
    manifest = []
    for style, weight in [("Regular", 400), ("SemiBold", 600), ("Bold", 700)]:
        face = instantiateVariableFont(TTFont(source), {"wght": weight}, inplace=True)
        normalize_names(face, "Twilight Deck Mono", style, weight)
        output = OUTPUT / f"DeckMono-{weight}.ttf"
        face.save(output)
        manifest.append({"file": output.name, "family": "Twilight Deck Mono", "weight": weight, "characters": len(face.getBestCmap()), "sources": [source.relative_to(ROOT).as_posix()]})
    package = ROOT / "node_modules/@phosphor-icons/web"
    # These are the three public classes imported by the original renderer.
    for weight, family in [("regular","Phosphor"),("bold","Phosphor-Bold"),("fill","Phosphor-Fill")]:
        source = package / "src" / weight / (family + ".ttf")
        shutil.copyfile(source, OUTPUT / source.name)
        manifest.append({"file": source.name, "family": family, "weight": 400, "characters": len(TTFont(source).getBestCmap()), "sources": [source.relative_to(ROOT).as_posix()]})
    shutil.copyfile(package / "LICENSE", SOURCE / "Phosphor-LICENSE")
    return manifest


def main():
    OUTPUT.mkdir(exist_ok=True)
    manifest = []
    for style, weight in [("Regular", 400), ("Medium", 500), ("Bold", 700), ("Heavy", 900)]:
        inputs = sorted((SOURCE / "misans").glob(f"MiSans-{style}.*.woff2"))
        if not inputs:
            raise RuntimeError(f"Missing bundled MiSans {style}")
        expected = set()
        with TemporaryDirectory(dir=ROOT / ".cache") as directory:
            paths = []
            for index, source in enumerate(inputs):
                font = TTFont(source)
                expected.update(font.getBestCmap())
                font.flavor = None
                target = Path(directory) / f"{index}.ttf"
                font.save(target)
                paths.append(str(target))
            merged = Merger().merge(paths)
            normalize_names(merged, "MiSans", style, weight)
            # The merge must retain every source character.
            assert expected == set(merged.getBestCmap())
            destination = OUTPUT / f"MiSans-{style}.ttf"
            merged.save(destination)
            manifest.append({"file": destination.name, "family": "MiSans", "weight": weight,
                             "characters": len(expected), "sources": [str(p.relative_to(ROOT)).replace('\\', '/') for p in inputs]})
    manifest.extend(inter_fonts())
    manifest.extend(space_grotesk_fonts())
    manifest.extend(deck_fonts())
    manifest.append(archive_display_face())
    archive_caption()
    (OUTPUT / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf8")
    print(json.dumps([{k: v for k, v in item.items() if k != 'sources'} for item in manifest], indent=2))


def inter_fonts(weights=(400, 500, 600, 650, 700, 800, 850, 900)):
    sources = [SOURCE / "Inter-latin-wght-normal.woff2", SOURCE / "Inter-latin-ext-wght-normal.woff2"]
    manifest = []
    for weight in weights:
        expected = set()
        with TemporaryDirectory(dir=ROOT / ".cache") as directory:
            paths = []
            for index, source in enumerate(sources):
                face = instantiateVariableFont(TTFont(source), {"wght": weight}, inplace=True)
                face.flavor = None
                expected.update(face.getBestCmap())
                target = Path(directory) / f"{index}.ttf"
                face.save(target)
                paths.append(str(target))
            font = Merger().merge(paths)
        assert expected == set(font.getBestCmap())
        style = {400: "Regular", 500: "Medium", 600: "SemiBold", 650: "DemiBold", 700: "Bold", 800: "ExtraBold", 850: "UltraBold", 900: "Black"}[weight]
        normalize_names(font, "Inter", style, weight)
        destination = OUTPUT / f"Inter-{weight}.ttf"
        font.save(destination)
        manifest.append({"file": destination.name, "family": "Inter", "weight": weight,
                         "characters": len(font.getBestCmap()), "sources": [str(source.relative_to(ROOT)).replace('\\', '/') for source in sources]})
    return manifest


if __name__ == "__main__":
    main()
