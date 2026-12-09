use crate::view_session::ViewSession;
use serde_json::{Value, json};

fn vm() -> ViewSession {
    ViewSession::with(
        include_str!("../../assets/focus-view.js"),
        "focusAction",
        "focusFrame",
    )
    .unwrap()
}
fn state(revision: u64) -> Value {
    json!({"savedRevision":revision,"catalogRevision":1,"contentRevision":1,"genresRevision":1,"metadataRevision":1,"ratingsRevision":1,"preferencesRevision":1,"tagsRevision":1,"linkRevision":1,"historyRevision":1})
}
fn observe(v: &ViewSession, revision: u64) -> Value {
    v.call("observe",json!([{"epoch":"core-a","state":state(revision),"contexts":{},"separators":[";"]},"music-focus"])).unwrap()
}
fn event(f: &Value, op: &str) -> Value {
    f["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["op"] == op)
        .unwrap_or_else(|| panic!("missing {op}: {f}"))
        .clone()
}
fn reply(v: &ViewSession, e: &Value, value: Value) -> Value {
    v.call("resolve", json!([e["id"], value])).unwrap()
}
fn token() -> Value {
    let mut t = state(0);
    t["queryKey"] = "fixture".into();
    t["contextKey"] = "context".into();
    t["asOf"] = 1.into();
    t["expiresAt"] = Value::Null;
    t
}
fn saved(v: &ViewSession, items: Value, revision: u64) -> Value {
    let e = event(&v.call("readSaved", json!([])).unwrap(), "saved");
    reply(
        v,
        &e,
        json!({"savedRevision":revision,"offset":0,"total":items.as_array().unwrap().len(),"items":items}),
    )
}
fn evaluated(v: &ViewSession) -> Value {
    let e = event(&v.call("evaluate", json!([])).unwrap(), "query");
    let f = reply(
        v,
        &e,
        json!({"token":token(),"offset":0,"total":1,"items":[{"id":"r1","sourceId":"s1","playable":true}]}),
    );
    reply(
        v,
        &event(&f, "facets"),
        json!({"token":token(),"facet":"genre","offset":0,"total":0,"items":[]}),
    )
}

#[test]
fn nested_edits_withdraw_result_and_keep_original_query_contract() {
    let v = vm();
    observe(&v, 0);
    let f = v.call("toggle", json!([])).unwrap();
    let root = f["state"]["draft"]["root"]["id"].clone();
    let f = v.call("add", json!([root, "any"])).unwrap();
    let group = f["state"]["draft"]["root"]["children"][0]["id"].clone();
    let f = v.call("add", json!([group, "rating"])).unwrap();
    let leaf = f["state"]["draft"]["root"]["children"][0]["children"][0]["id"].clone();
    v.call("setField", json!([leaf, "gte", "3.5"])).unwrap();
    v.call("addSort", json!([])).unwrap();
    assert_eq!(evaluated(&v)["ready"], true);
    let f = v.call("setField", json!([leaf, "lte", "4.5"])).unwrap();
    assert!(f["state"]["page"].is_null());
    assert_eq!(f["events"], json!([]));
    assert_eq!(
        f["compiled"]["query"]["where"]["all"][0]["any"][0]["rating"],
        json!({"target":"self","mode":"personal","gteStars":3.5,"lteStars":4.5})
    );
    assert_eq!(f["compiled"]["query"]["sort"].as_array().unwrap().len(), 2);
    let f = v.call("sortField", json!([1, "title"])).unwrap();
    assert!(f["compiled"]["query"].is_null());
}

#[test]
fn polling_retains_accepted_save_revision_and_withdraws_external_changes() {
    let v = vm();
    observe(&v, 0);
    saved(&v, json!([]), 0);
    v.call("setName", json!(["晚间"])).unwrap();
    let e = event(&v.call("create", json!([])).unwrap(), "create");
    let f = reply(&v, &e, json!({}));
    reply(
        &v,
        &event(&f, "saved"),
        json!({"savedRevision":1,"offset":0,"total":0,"items":[]}),
    );
    let f = observe(&v, 1);
    assert_eq!(
        f["savedReady"], true,
        "own accepted save must remain usable"
    );
    let f = observe(&v, 2);
    assert_eq!(f["savedReady"], false);
    assert_eq!(f["state"]["savedBlocked"], true);
}

#[test]
fn uncertain_save_keeps_intent_and_requires_explicit_reapply() {
    let v = vm();
    observe(&v, 0);
    saved(&v, json!([]), 0);
    v.call("setName", json!(["晚间"])).unwrap();
    let e = event(&v.call("create", json!([])).unwrap(), "create");
    let f = v
        .call("reject", json!([e["id"], "revision", "STALE_REVISION"]))
        .unwrap();
    assert_eq!(f["state"]["intent"]["kind"], "create");
    assert_eq!(f["events"], json!([]));
    let f = saved(&v, json!([]), 1);
    assert_eq!(f["canSaveIntent"], true);
    assert_eq!(f["events"], json!([]));
    let e = event(&v.call("saveIntent", json!([])).unwrap(), "create");
    assert_eq!(e["q"]["savedRevision"], 1);
}

#[test]
fn cancelled_play_uses_same_request_id_for_receipt_without_replay() {
    let v = vm();
    observe(&v, 0);
    evaluated(&v);
    let e = event(&v.call("play", json!(["s1"])).unwrap(), "play");
    let f = v.call("cancelPlay", json!([])).unwrap();
    assert_eq!(f["cancelled"], json!([e["id"]]));
    assert_eq!(f["state"]["playUncertain"], true);
    assert_eq!(v.call("play", json!([])).unwrap()["events"], json!([]));
    let read = event(&v.call("reconcilePlay", json!([])).unwrap(), "playStatus");
    assert_eq!(read["q"]["requestId"], e["requestId"]);
    assert_eq!(read["q"]["epoch"], "core-a");
    let f = reply(&v, &read, json!({"status":"not_committed"}));
    assert_eq!(f["state"]["playUncertain"], false);
    assert_eq!(f["events"], json!([]));
}

#[test]
fn load_saved_selects_current_cas_item_and_catalog_cannot_play() {
    let v = vm();
    observe(&v, 0);
    let q = json!({"version":1,"entity":"release","scope":"catalog"});
    let f = v
        .call("load", json!([q,{"id":"saved-1","name":"目录查询"}]))
        .unwrap();
    let e = event(&f, "saved");
    let f = reply(
        &v,
        &e,
        json!({"savedRevision":0,"offset":0,"total":1,"items":[{"id":"saved-1","name":"目录查询","query":q,"nameRevision":2,"queryRevision":3,"updatedAt":1}]}),
    );
    assert_eq!(f["state"]["selectedId"], "saved-1");
    assert_eq!(event(&f, "query")["q"]["query"]["scope"], "catalog");
    let f = evaluated(&v);
    assert_eq!(f["ready"], true);
    assert_eq!(v.call("play", json!([])).unwrap()["events"], json!([]));
}

#[test]
fn polling_during_save_readback_and_late_load_cannot_discard_edits() {
    let v = vm();
    observe(&v, 0);
    saved(&v, json!([]), 0);
    v.call("setName", json!(["Night"])).unwrap();
    let e = event(&v.call("create", json!([])).unwrap(), "create");
    let f = reply(&v, &e, json!({}));
    let read = event(&f, "saved");
    let f = observe(&v, 1);
    assert_eq!(f["state"]["savedLoading"], true);
    assert_eq!(f["cancelled"], json!([]));
    let f = reply(
        &v,
        &read,
        json!({"savedRevision":1,"offset":0,"total":0,"items":[]}),
    );
    assert_eq!(f["savedReady"], true);
    let q = json!({"version":1,"entity":"release","scope":"catalog"});
    let f = v
        .call("load", json!([q,{"id":"one","name":"One"}]))
        .unwrap();
    let read = event(&f, "saved");
    v.call("entity", json!(["recording"])).unwrap();
    let f = reply(
        &v,
        &read,
        json!({"savedRevision":1,"offset":0,"total":1,"items":[{"id":"one","name":"One","query":q,"nameRevision":1,"queryRevision":1}]}),
    );
    assert_eq!(f["compiled"]["query"]["entity"], "recording");
    assert_eq!(f["events"], json!([]));
}
