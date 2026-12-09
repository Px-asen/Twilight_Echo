"""Verify the two drawers' receipts and reopen their isolated stores after exit."""
import json
from pathlib import Path
import sqlite3
import sys


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


root, reference, native = map(lambda p: Path(p).resolve(), sys.argv[1:4])
assert reference.parent == root and native.parent == root
candidate = native / "twilight-echo-default"
ref_state, gp_state = (read(d / "identity-workflow.json") for d in (reference, candidate))
for state in (ref_state, gp_state):
    assert state["hidden"] and state["positions"] == [8, 16, 8]
    a, b, back = state["keys"]
    assert a == back and a != b and a.endswith("#cue:0") and b.endswith("#cue:12.25")
for name in ("identity-cue-1", "identity-cue-2", "identity-cue-return"):
    assert all((d / (name + ".png")).is_file() for d in (reference, candidate))
(src,) = reference.glob("profile-*/bookmarks.json")
(sql,) = native.glob("profiles/*/data/twilight.sqlite")
source_doc = read(src)["data"]["bookmarks"]
ref_rows = sorted((b["trackKey"], b["positionSeconds"]) for b in source_doc if b["trackKey"] in ref_state["keys"])
with sqlite3.connect(sql.as_uri()+"?mode=ro", uri=True) as conn:
    native_rows = conn.execute("SELECT track_id,position_sec FROM bookmarks WHERE track_id IN (?,?) ORDER BY track_id",gp_state["keys"][:2]).fetchall()
for rows in (ref_rows,native_rows):
    assert [(k.rsplit("#",1)[-1],v) for k,v in rows] == [("cue:0",8),("cue:12.25",16)]
raw = read(root / "native-before.json")
after = read(root / "native-after.json")
original_read = read(root / "electron-read-native.json")
assert len(raw)==len(after)==len(original_read)==14 and sum(r["gpui"]!=r["electron"] for r in raw)==12
assert [r["gpui"] for r in after] == [r["electron"] for r in after] == [r["trackKey"] for r in original_read]
held=read(root/"unresolved-export.json")["data"]["bookmarks"]["bookmarks"]
assert len(held)==2 and all(b["trackKey"].startswith("gpui-unresolved/") and b["unresolvedSourceKey"] for b in held)
resume=read(candidate/"long-resume.json")
assert resume["progressTicksDoNotWrite"] and resume["acceptedAfterFiveSeconds"] and resume["rewindDidNotRearm"] and resume["dismissDidNotSeek"]
receipt={"originalCases":14,"oldKeyDisagreements":12,"currentKeyDisagreements":0,"electronReopenedNativeExport":14,"sourceStore":str(src),"nativeDb":str(sql),"sourceCueRows":ref_rows,"nativeCueRows":native_rows,"recoverableExamples":held,"resume":resume}
(root/"closed-store-readback.json").write_text(json.dumps(receipt,ensure_ascii=False,indent=2),encoding="utf-8")
print("14 cross-engine keys, two closed stores, two unresolved examples, 8/16/8 drawer states.")
