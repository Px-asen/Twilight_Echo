# Native UI fonts

These OpenType faces contain the bundled Electron font outlines. The executable
embeds them and registers them with DirectWrite without installing system fonts.
MiSans subsets retain all 13,658 source characters per weight; Inter includes
the Latin and Latin extended subsets (950 characters). The source licenses are
`../OFL-Inter.txt` and `../misans/LICENSE`, also staged beside the executable.

To regenerate after changing the source fonts:

```powershell
python -m pip install --target .cache/font-build fonttools brotli
$env:PYTHONPATH = (Resolve-Path .cache/font-build).Path
python scripts/build-gpui-fonts.py
cargo run -p twilight-app --example font_probe --locked --offline
```

`manifest.json` records each input and output. The generator verifies Unicode
coverage after merging, normalizes native family/weight metadata, and preserves
the source hinting and smoothing tables. The native probe fails if DirectWrite
substitutes another family or weight. These checks do not establish pixel parity;
paired application captures measure rasterization separately.
