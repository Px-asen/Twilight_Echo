#!/usr/bin/env python3
"""Stage Twilight Echo's Linux launcher and icons. Requires Pillow 9.1 or later."""

import argparse
from pathlib import Path
from shutil import copyfile

from PIL import Image, ImageChops, ImageDraw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destdir", type=Path, help="root of the package staging tree")
    args = parser.parse_args()

    source_dir = Path(__file__).resolve().parent
    share = args.destdir / "usr" / "share"
    desktop = source_dir / "com.TwilightEcho.gpui.desktop"
    applications = share / "applications"
    applications.mkdir(parents=True, exist_ok=True)
    copyfile(desktop, applications / desktop.name)

    with Image.open(source_dir.parents[1] / "build" / "icon.png") as source:
        icon = source.convert("RGBA")
        # Clip the dark fringe outside the icon's white rounded tile.
        mask = Image.new("L", icon.size)
        ImageDraw.Draw(mask).rounded_rectangle(
            (0, 0, icon.width - 1, icon.height - 1),
            radius=icon.width * 160 // 1024,
            fill=255,
        )
        icon.putalpha(ImageChops.multiply(icon.getchannel("A"), mask))
        for size in (16, 32, 48, 64, 128, 256, 512):
            directory = share / "icons" / "hicolor" / f"{size}x{size}" / "apps"
            directory.mkdir(parents=True, exist_ok=True)
            icon.resize((size, size), Image.Resampling.LANCZOS).save(
                directory / f"{desktop.stem}.png"
            )


if __name__ == "__main__":
    main()
