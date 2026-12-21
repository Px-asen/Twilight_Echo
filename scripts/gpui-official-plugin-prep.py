"""Prepare only checksum-pinned official .tep files for the offline GPUI audit.

Usage: python scripts/gpui-official-plugin-prep.py <official-plugin-repository> <new-directory>
Missing archives are recorded; a similarly named or newer archive is never substituted.
"""
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
from urllib.parse import unquote
import zipfile

source, out = (Path(s).resolve() for s in sys.argv[1:])
out.mkdir(parents=True, exist_ok=False)
index = Path(__file__).resolve().parents[1] / "resources/plugin-index/plugins.json"
rows = []
catalog = source / "plugins.json"
local_packages = {
    (p["id"], p["version"], p["checksumSha256"]): unquote(p["sourceUrl"][len("packages/"):])
    for p in (json.loads(catalog.read_text(encoding="utf-8"))["plugins"] if catalog.exists() else [])
    if p["sourceUrl"].startswith("packages/")
}
for entry in json.loads(index.read_text(encoding="utf-8"))["plugins"]:
    name = f"{entry['id']}-{entry['version']}.tep"
    expected = entry["checksumSha256"]
    data = None
    paths = [source / "packages" / name, source / "dist/r2/packages" / f"{name[:-4]}-{expected}.tep"]
    local = local_packages.get((entry['id'], entry['version'], expected))
    if local and Path(local).name == local and local.endswith('.tep') and ':' not in local:
        paths[:0] = [source / 'packages' / local, source / 'dist/r2/packages' / expected / local]
    for path in paths:
        if path.is_file():
            data = path.read_bytes()
            break
    if data is None and (source / ".git").exists():
        target = "packages/" + name
        history = subprocess.check_output(["git","-C",str(source),"rev-list","--objects","--all","--",target],text=True)
        for line in history.splitlines():
            obj, _, path = line.partition(" ")
            if path == target:
                old = subprocess.check_output(["git","-C",str(source),"cat-file","blob",obj])
                if hashlib.sha256(old).hexdigest() == expected:
                    data = old
                    break
    record = {"id":entry["id"],"version":entry["version"],"verifiedArchive":False}
    if data is not None:
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"Index checksum mismatch: {name}")
        destination = (out / "installed" / entry["id"] / entry["version"]).resolve()
        if not destination.is_relative_to(out / "installed"):
            raise ValueError("Invalid plugin identifier")
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            for member in archive.infolist():
                if not (destination/member.filename).resolve().is_relative_to(destination):
                    raise ValueError("Invalid archive path")
            archive.extractall(destination)
        manifest = json.loads((destination/"plugin.json").read_text(encoding="utf-8-sig"))
        if not (entry["id"] == manifest["id"] and entry["version"] == manifest["version"]):
            raise ValueError(f"Unexpected plugin manifest: {name}")
        record["verifiedArchive"] = True
    rows.append(record)
(out/"pins.json").write_text(json.dumps(rows,ensure_ascii=False,indent=2),encoding="utf-8")
