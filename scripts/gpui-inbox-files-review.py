"""Compare completed hidden-window file-workbench runs, rereading both stopped profiles."""
from pathlib import Path
import html
import json
import os
import sqlite3
import struct
import sys

source, native, output = map(Path, sys.argv[1:4])
states = [
    ("files-default", "文件问题"), ("files-inspected", "只查看，不勾选"),
    ("files-selected-page1", "选择本页"), ("files-cross-page", "跨页保留 51 项"),
    ("files-marked-done", "标记已处理"), ("files-marked-ignored", "忽略"),
    ("tags-open", "文件标签"), ("tags-preview", "预览待写字段"),
    ("tags-cancel-return", "取消返回"), ("tags-written", "确认写入"),
    ("tags-restored", "从日志还原"), ("tags-duplicates", "编辑器内的重复检查"),
    ("tags-failed", "损坏文件与逐项结果"), ("tags-retry-preview", "仅预览失败项"),
    ("tags-retry-written", "修正文件后重试"), ("files-duplicates", "检查重复文件"),
    ("files-rescanned", "全库重扫后旧重复证据失效"),
    ("tags-track-open", "从歌曲信息进入同一编辑器"), ("tags-track-return", "Escape 返回同一歌曲"),
]

def read(base, filename):
    return json.loads((base / filename).read_text(encoding="utf-8-sig"))

def uri(path):
    return html.escape(Path(os.path.relpath(path, output)).as_posix(), quote=True)

def connect(path):
    return sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)

def originals(music):
    wav = b"RIFF" + struct.pack("<I", 16036) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, 8000, 16000, 2, 16) + b"data" + struct.pack("<I",16000) + bytes(16000)
    files = list(music.rglob("review-*.wav"))
    assert len(files) == 65 and all(f.read_bytes() == wav for f in files), music
    return len(files)

contract = read(source, "inbox-files-result.json")
assert contract["passed"] and contract == read(native, "inbox-files-result.json")
assert read(source, "track-entry-result.json")["passed"]
assert read(native, "inbox-files-run.json") == {"passed": True, "error": None}
assert read(native, "probe-lifecycle.json") == {"phase":"runtime-shutdown-complete","error":None}
for state, size in [("files-inspected",0),("files-selected-page1",50),("files-cross-page",51)]:
    assert len(read(native, state+"-files.json")["files"]["selected"]) == size
    assert f"{size} 首已选" in read(source, state+"-inbox.json")["text"]
for name, status, summary in [("tags-written","success","已成功 1"),("tags-restored","success","已成功 1"),("tags-failed","rolledBack","已回滚 1"),("tags-retry-written","success","已成功 1")]:
    receipt=read(native,name+"-files.json")["tags"]["receipt"]["rows"]
    assert [(r["name"],r["status"]) for r in receipt]==[("review-000.wav",status)]
    assert summary in read(source,name+".json")["text"]
members = read(native,"tags-duplicates-files.json")["tags"]["duplicates"]["groups"][0]["items"]
assert len(members)==65 and members[0]["id"]=="review-0"
assert read(native,"files-duplicates-files.json")["files"]["rows"][0]["id"]=="review-0"
original_members=read(source,"tags-duplicates.json")["text"].split("仅展示建议，不会删除文件、合并条目或修改标签。",1)[1]
assert 0 <= original_members.find("review-000.wav") < original_members.find("review-001.wav")
assert read(native,"files-rescanned-files.json")["files"]["counts"]["duplicate"] == 0
assert read(native,"files-full-rescan.json")["state"].lower() == "completed"
source_job = read(source,"files-full-rescan.json")
assert source_job["mode"]=="full" and not source_job["result"]["cancelled"]
matches=[p.parent for p in source.glob("profile-*/tag-rescans.json") if any(scan["id"]==source_job["id"] for scan in json.loads(p.read_text(encoding="utf8")))]
assert len(matches)==1, matches
source_profile=matches[0]
native_file=Path(read(native,"tags-open-files.json")["tags"]["files"][0]["path"])
data=native_file.parent.parent
with connect(data/"twilight.sqlite") as db:
    total,npaths=db.execute("SELECT COUNT(*),COUNT(DISTINCT portable_path) FROM tracks").fetchone()
    records=db.execute("SELECT id,file_key,portable_path FROM tracks WHERE portable_path LIKE '%/inbox-music/%'").fetchall()
    decisions=dict(db.execute("SELECT status,COUNT(*) FROM library_inbox_decisions GROUP BY status"))
    assert (total,npaths)==(77,77) and len(records)==len(set(r[1] for r in records))==65
    assert all(not p.startswith("//?/") for _,_,p in records) and any(i=="review-0" and p.endswith("/review-000.wav") for i,_,p in records)
    assert decisions=={"done":1,"ignored":50}
with connect(source_profile/"manual.sqlite") as db:
    source_total=db.execute("SELECT COUNT(*) FROM tracks").fetchone()[0]
    source_rows=[json.loads(r[0]) for r in db.execute("SELECT payload FROM tracks")]
    paths={r["filePath"].replace("\\","/").casefold() for r in source_rows if "/inbox-music/" in r["filePath"].replace("\\","/").casefold()}
    assert source_total==77 and len(paths)==65 and any(t["id"]=="review-0" for t in source_rows)
output.mkdir(parents=True,exist_ok=True)
readback={"passed":True,"sourceRows":source_total,"nativeRows":total,"nativeDistinctPaths":npaths,"testFiles":len(records),"distinctPhysicalKeys":len(set(r[1] for r in records)),"preservedTrackId":"review-0","duplicateReview":{"members":len(members),"firstId":members[0]["id"]},"originalWavs":{"Electron":originals(source_profile/"inbox-music"),"GPUI":originals(native_file.parent)},"bytesPerWav":16044,"savedDecisions":decisions,"nativeScan":read(native,"files-full-rescan.json"),"sourceScan":source_job}
(output/"disk-readback.json").write_text(json.dumps(readback,ensure_ascii=False,indent=2),encoding="utf8")
sections=[]
for name,label in states:
    frames=[]
    for kind,folder in [("Electron",source),("GPUI",native)]:
        path=folder/(name+".png");assert path.is_file(),path
        frames.append(f'<figure><figcaption>{kind}</figcaption><a href="{uri(path)}"><img loading="lazy" src="{uri(path)}" alt="{kind} · {label}"></a></figure>')
    sections.append(f'<section><h2>{label}</h2><div>'+''.join(frames)+'</div></section>')
(output/"index.html").write_text('<!doctype html><meta charset="utf-8"><title>文件工作台 · Windows 实窗</title><style>body{margin:32px auto;padding:0 22px;max-width:1760px;font:16px/1.5 system-ui;color:#202636}section{margin:32px 0}section>div{display:flex;gap:16px}figure{margin:0;min-width:0;flex:1}img{display:block;width:100%;height:auto}figcaption{color:#566070}a{color:#174aad}</style><h1>曲库文件工作台</h1><p>同机后台窗口，点击对照图查看原始尺寸。<a href="disk-readback.json">进程关闭后的文件和曲库读回</a></p>'+''.join(sections),encoding="utf8")
print(f"{len(states)} paired states; SQLite and 65 original WAVs verified for each app: {output}")
