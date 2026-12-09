"""Verify both already-closed isolated profiles and publish their paired original PNGs.

Usage: python -X utf8 scripts/gpui-local-import-review.py .cache/parity/local-import
"""
import html
import json
import sqlite3
import sys
from pathlib import Path

base = Path(sys.argv[1]).resolve()
native, source = base / "native", base / "source"

def load(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))

def read_tracks(path):
    with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True) as db:
        columns = [r[1] for r in db.execute("PRAGMA table_info(tracks)")]
        if "file_name" in columns:
            return [r[0] for r in db.execute("SELECT file_name FROM tracks ORDER BY file_name")]
        payload = next(c for c in ("record_json","record","payload","json","data","track_json") if c in columns)
        return [json.loads(r[0])["fileName"] for r in db.execute(f'SELECT "{payload}" FROM tracks')]

nr, sr = load(native/"result.json"), load(source/"result.json")
assert nr["passed"] and sr["passed"]
np, sp = Path(nr["profile"]), Path(sr["profile"])
assert np.parent == native and sp.parent == source
native_tracks = read_tracks(np / "data/twilight.sqlite")
source_tracks = read_tracks(sp / "library.sqlite")
assert native_tracks == source_tracks == ["Daybreak.wav"]
def audio_shape(path):
    with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True) as db:
        rate, duration = db.execute("SELECT sample_rate, duration FROM tracks").fetchone()
        return {"sampleRateHz": rate, "durationSeconds": duration}
native_audio=audio_shape(np/"data/twilight.sqlite")
source_audio=audio_shape(sp/"library.sqlite")
assert native_audio == source_audio == {"sampleRateHz": 48000, "durationSeconds": 1}
ns, ss = load(np/"data/settings.json"), load(sp/"fixture-settings.json")
def folder_names(s):
    return sorted(Path(f).name for f in s["libraryFolders"])
assert folder_names(ns) == folder_names(ss) == ["Retained", "Selected"]
assert all(not s["musicIdentification"]["newImports"] for s in (ns, ss))
assert load(np/"data/library-scan.json")["state"] == "completed"
states = [
    ("empty", "首次打开", "未配置文件夹，未完成在线资料设置；显示空列表，不请求在线补全。"),
    ("draft", "选择真实目录", "点“添加文件夹”后仅增加草稿；曲库根、扫描记录和 SQLite 曲目数均不变。"),
    ("cancelled", "取消后重新打开", "丢弃上次的临时路径；没有创建扫描任务。"),
    ("metadata-draft", "试选自动补全", "4 个可用来源，勾选只写草稿；关闭再开即还原。"),
    ("ready", "只选一个待导入目录", "Retained 为已配置根、Selected 与 Skipped 为草稿。只选中 Selected。"),
    ("running", "扫描已接受", "全量扫描只接收 Selected；首个持久任务 ACK 后保存 Selected，未勾选的新根不保存。"),
    ("reopened-running", "扫描时关闭并重新打开", "同一任务、同一范围，后台扫描继续；显示已配置根，编辑保持禁用。"),
    ("scrolled-running", "滚动查看扫描操作", "向下滚动内容区，页脚固定不动。上次的四个可用来源在重新读取时保留。"),
    ("paused", "暂停后继续", "两端均由实际任务控制器确认暂停；暂停不产生曲目，点击继续后提交同一任务。"),
    ("completed", "提交扫描结果", "实际解析并写入一首 48 kHz 双声道 WAV。检查、解析、入库各 1，失败为 0。"),
    ("reopened", "完成后重开", "已配置根为 Retained 和 Selected，不包含 Skipped。"),
    ("failed", "选择之后目录失效", "程序显示提交错误，原有曲目与根不变；不会自动重试。"),
    ("worker-failed", "后台扫描失败", "原版的隔离工作器故障与 GPUI 临时 SQLite 提交故障都会进入真实失败状态；先前入库的 Daybreak 不受影响。"),
    ("retried", "继续失败任务", "解除夹具故障，点击“继续扫描”。沿用原任务 ID 和原来的单目录范围，没有引入未勾选目录。"),
]
rows=[]
for key,title,sub in states:
    n,s=load(native/f"native-{key}.json"),load(source/f"source-{key}.json")
    assert n["open"] and n["hidden"] and s["open"]
    if key in ("running","reopened-running","scrolled-running","paused"):
        assert [item[0] for item in n["model"]["availableSources"]]==["musicbrainz","vocadb","theaudiodb","discogs"]
        assert "Discogs" in s["text"]
    assert (native/f"gpui-{key}.png").is_file() and (source/f"electron-{key}.png").is_file()
    rect=n["controls"]["import-panel"][0]
    text=lambda r: " × ".join(f"{v:.0f}" for v in r[-2:])+" px"
    figures=[]
    for dir,pref,label,size,j in (("source","electron","Electron · 原版",text(s["dialog"]),"source"),("native","gpui","GPUI · 原生",text(rect),"native")):
        u=f"{dir}/{pref}-{key}.png"
        figures.append(f'<figure><figcaption>{label} <span>{size} · <a href="{dir}/{j}-{key}.json">状态数据</a></span></figcaption><a href="{u}"><img src="{u}" loading="lazy"></a></figure>')
    rows.append(f'<section><h2>{html.escape(title)}</h2><p>{html.escape(sub)}</p><div class="pair">{"".join(figures)}</div></section>')
receipt={"nativeDatabase":str(np/"data/twilight.sqlite"),"electronDatabase":str(sp/"library.sqlite"),"nativeTracks":native_tracks,"electronTracks":source_tracks,"nativeAudio":native_audio,"electronAudio":source_audio,"nativeRoots":ns["libraryFolders"],"electronRoots":ss["libraryFolders"],"pendingSelectionPersisted":False,"physicalAudio":False}
(base/"disk-readback.json").write_text(json.dumps(receipt,ensure_ascii=False,indent=2),encoding="utf-8")
(base/"review.html").write_text("""<!doctype html><html lang=zh-CN><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>本地音乐导入 · 双端实机对照</title><style>*{box-sizing:border-box}body{margin:0 auto;background:#101318;color:#e7ecf5;max-width:1900px;padding:36px;font:15px/1.55 system-ui}header{max-width:940px}h1{font-size:32px}h2{font-size:20px;margin:0}p{color:#b5c1ce}a{color:#9ec6ff}section{margin:36px 0}figure{margin:0}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figcaption{margin-bottom:8px}span{color:#a3afbb;font-size:12px;margin-left:10px}img{width:100%;display:block;border-radius:8px}@media(max-width:850px){.pair{grid-template-columns:1fr}body{padding:16px}}</style><header><h1>本地音乐导入</h1><p>1264 × 727 · 原版 Vue 导入窗口与 Windows GPUI 原生窗口。点击原图查看原尺寸。原版只挂载 ImportDialog，背景不作对照；两端通过独立资料目录解析同一个真实 WAV。只隔离目录选择、资料可用性和扫描时序，不调用系统选择器、不出声。</p><p><a href="disk-readback.json">退出后重新打开两端 SQLite 与设置文件的核验记录</a></p></header>"""+''.join(rows),encoding="utf-8")
