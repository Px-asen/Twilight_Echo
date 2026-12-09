"""Compare persisted library cards and the real shelf contents, not window hashes."""
import argparse
from datetime import datetime
import json
from pathlib import Path
import sqlite3
from html import escape


def read(file):
    return json.loads(file.read_text(encoding="utf-8"))


def rows(path, sql):
    with sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True) as db:
        return db.execute(sql).fetchall()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("reference", type=Path)
    ap.add_argument("native", type=Path)
    ap.add_argument("--member-regression", type=Path, help="408-member hidden window run in the same comparison directory")
    args = ap.parse_args()
    ref, nat = args.reference.resolve(), args.native.resolve()
    root = ref.parent
    result = read(ref / "shelf-result.json")
    candidate = read(nat / "shelf-result.json")
    assert result["passed"] and result["hidden"] and candidate["passed"]
    assert read(nat / "shelf-run.json")["passed"]
    assert result["initial"] == candidate["initial"] and result["final"] == candidate["final"]
    assert [(d["message"], d["accept"]) for d in result["confirms"]] == [
        (f"确定删除歌单「{n}」吗？", a) for n, a in [("夜车录音", False), ("我收藏的音乐", True), ("电台拾音", True)]]
    panels = ["all", "search-name", "search-kind", "search-source", "search-empty", "unpinned",
              "pinned", "manual-repair-entry", "delete-cancelled", "favorite-protected", "deleted"]
    by_state = {}
    sections = []
    for panel in panels:
        name = "shelf-" + panel
        assert read(ref / (name + ".json"))["hidden"] and read(nat / (name + ".json"))["hidden"]
        if panel != "manual-repair-entry":
            expected = read(ref / (name + "-shelf.json"))["cards"]
            visible = read(nat / (name + "-shelf.json"))
            assert [c["name"] for c in expected] == visible["titles"], panel
            native_cards = {p["title"]: p for p in visible["cards"]}
            for c in expected:
                p = native_cards[c["name"]]
                assert c["kind"] == ("外部歌单" if p["external_source_label"] else "聚合" if p["is_aggregate"] else "应用")
                assert c["summary"] == str(p["track_count"]) + " 首" + (" · " + p["external_source_label"] if p["external_source_label"] else "")
                assert c.get("pin") == (("取消置顶" if p["pinned"] else "置顶") if p["is_aggregate"] else None)
            by_state[panel] = visible["titles"]
        imgs = "".join(f'<a href="{d.name}/{name}.png"><img src="{d.name}/{name}.png" alt="{label} {name}"></a>' for d, label in ((ref, "Electron"), (nat, "GPUI")))
        sections.append(f"<h2>{escape(panel)}</h2><div>{imgs}</div>")
    ref_detail = read(ref / "shelf-manual-repair-entry.json")
    native_detail = read(nat / "shelf-manual-repair-entry.json")
    assert "01 · Daybreak" in ref_detail["text"] and "旧盘录音" not in ref_detail["text"]
    assert native_detail["rows"] == 1 and "sl-row-0" in native_detail["audit"] and "sl-row-1" not in native_detail["audit"]
    assert "playlist-repair-folder" in native_detail["audit"]
    for name in ("shelf-delete-confirm", "shelf-workbench-repair"):
        assert read(nat / (name + ".json"))["hidden"]
        sections.append(f'<h2>GPUI · {name}</h2><div><a href="{nat.name}/{name}.png"><img src="{nat.name}/{name}.png"></a></div>')

    initial = read(ref / "shelf-all.json")["document"]["data"]
    manual = next(p for p in initial if p["id"] == "shelf-manual")
    ref_db = Path(manual["trackSnapshots"]["shelf-missing"]["filePath"]).parents[1] / "manual.sqlite"
    assert ref_db.is_relative_to(ref) and ref_db.exists()
    (nat_db,) = nat.glob("profile-*/data/twilight.sqlite")
    (revision, raw), = rows(ref_db, "select revision,payload from personal_preference_playlists")
    source = json.loads(raw)
    assert source == result["persisted"]["data"] and revision == result["persisted"]["revision"]
    by_id = {p["id"]: p for p in source}
    actual = rows(nat_db, "select id,name,kind,is_favorites_backing,created_at,updated_at,metadata_json from playlists order by id")
    assert {r[0] for r in actual} == set(by_id) == {"pl_favorites", "shelf-manual", "shelf-mix"}
    member_rows = rows(nat_db, "select playlist_id,track_id from playlist_items order by playlist_id,position")
    kept = {}
    epoch = lambda t: round(datetime.fromisoformat(t).timestamp()*1000)
    for id_, name, kind, default, created, updated, metadata in actual:
        p = by_id[id_]
        refs = [t for pid, t in member_rows if pid == id_]
        assert (p["name"], p["kind"], bool(p.get("isDefault")), p["trackIds"]) == (name, kind, bool(default), refs)
        assert epoch(p["createdAt"]) == created
        if id_ == "shelf-mix":
            assert p["pinnedAt"] and json.loads(metadata)["pinnedAt"]
            assert updated > max(epoch(q["updatedAt"]) for q in initial)
        else:
            assert epoch(p["updatedAt"]) == updated
        kept[id_] = dict(name=name, kind=kind, protected=bool(default), members=refs, createdAt=p["createdAt"], pinned=bool(p.get("pinnedAt")))
    receipt = {"passed": True, "referenceDb":str(ref_db), "gpuiDb":str(nat_db), "states":by_state, "manualDetail":{"storedMembers":2,"visibleRows":1,"visibleTrack":"a1","missingRetainedForRepair":"shelf-missing"}, "persisted":kept, "referenceDialogs":result["confirms"]}
    if args.member_regression:
        batch = args.member_regression.resolve()
        assert batch.parent == root
        regression = read(batch / "result.json")
        for field in ("rows", "importedCount", "createdCount", "movedCount", "favoriteAdded", "favoriteRemoved", "restartedCount"):
            assert regression[field] == 408, field
        assert regression["failedCreateRolledBack"] and regression["scrolledBeyond200"] and regression["hidden"]
        parent = read(batch / "manual-context.json")["audit"]["library-context-surface"][0]
        menus = read(batch / "manual-submenu-add.json")["audit"]
        assert menus["library-context-surface"][0] == parent
        child, = [v[0] for k,v in menus.items() if k.startswith("library-context-child-") and k.endswith("-surface")]
        assert child[0] >= parent[0]+parent[2] and child[1]+child[3] <= 727
        receipt["memberRegression"] = {"persistedCounts":regression, "parentMenuRect":parent, "childMenuRect":child}
        sections.append(f'<h2>窗口底部的级联菜单 · 保持 408 项选择</h2><div><a href="{batch.name}/manual-context.png"><img src="{batch.name}/manual-context.png"></a><a href="{batch.name}/manual-submenu-add.png"><img src="{batch.name}/manual-submenu-add.png"></a></div><a href="{batch.name}/result.json">408 项事务和重开结果</a>')
    (root / "disk-readback.json").write_text(json.dumps(receipt,ensure_ascii=False,indent=2),encoding="utf-8")
    html = """<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>歌单架 · Electron / GPUI</title><style>body{margin:32px;font:16px system-ui;color:#172033;background:#f5f6f8}main{max-width:1600px;margin:auto}h2{font-size:16px;margin-top:36px}div{display:grid;grid-template-columns:1fr 1fr;gap:14px}img{width:100%;border-radius:6px}a{color:#164995}</style><main><h1>歌单架 · Electron / GPUI</h1><p>左：Electron　右：GPUI。点击查看 1264 × 727 原图。最后两图分别为原生确认与跨歌单修复工作区。</p><a href="disk-readback.json">退出窗口后读取两个 SQLite 数据库的结果</a>"""
    (root/"index.html").write_text(html+"".join(sections)+"</main>",encoding="utf-8")
    print(f"Compared {len(panels)} shared states; read both closed-window databases; {len(kept)} playlists kept.")


if __name__ == "__main__":
    main()
