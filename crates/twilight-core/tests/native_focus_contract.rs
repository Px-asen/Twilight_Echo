use serde_json::{Value, json};
use std::sync::{Arc, atomic::AtomicBool};
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig};
use twilight_db::{
    library::{self, TrackInput},
    local_catalog,
};
async fn call(rt: &TwilightRuntime, op: &str, q: Value) -> Value {
    rt.native_focus_request(op, q, None, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_focus_keeps_cas_shared_tokens_and_preparation_cancel_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(dir.path().join("none"));
    let rt = TwilightRuntime::new(cfg).unwrap();
    library::upsert_tracks(
        rt.app().db(),
        &[TrackInput {
            id: "native-focus".into(),
            file_key: "nf".into(),
            title: "Night".into(),
            artist: "Mira".into(),
            album: "Room".into(),
            source: "local".into(),
            file_path: "C:/fixture/night.wav".into(),
            duration: 120.,
            ..Default::default()
        }],
    )
    .unwrap();
    while !local_catalog::backfill_batch(rt.app().db(), 200)
        .unwrap()
        .complete
    {}
    let q = json!({"version":1,"entity":"recording","scope":"library","where":{"source":{"provider":"local"}}});
    let s = call(&rt, "saved", json!({})).await;
    let saved = call(
        &rt,
        "create",
        json!({"name":"Night","query":q,"savedRevision":s["savedRevision"]}),
    )
    .await;
    let stale = rt
        .native_focus_request(
            "create",
            json!({"name":"Second","query":q,"savedRevision":s["savedRevision"]}),
            None,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.1, "STALE_REVISION");
    let page = call(&rt, "query", json!({"query":q})).await;
    assert_eq!(page["total"], 1);
    let facets = call(
        &rt,
        "facets",
        json!({"query":q,"token":page["token"],"facet":"provider"}),
    )
    .await;
    assert_eq!(facets["token"], page["token"]);
    let epoch = call(&rt, "observe", json!({})).await["epoch"].clone();
    let result = rt
        .native_focus_request(
            "play",
            json!({"query":q,"token":page["token"]}),
            Some("cancel-before-start".into()),
            Arc::new(AtomicBool::new(true)),
        )
        .await;
    assert!(result.is_err());
    let receipt = call(
        &rt,
        "playStatus",
        json!({"requestId":"cancel-before-start","epoch":epoch}),
    )
    .await;
    assert_eq!(receipt["status"], "not_committed");
    assert!(rt.app().playback().snapshot().window.is_none());
    assert_eq!(
        call(&rt, "saved", json!({})).await["items"][0]["id"],
        saved["item"]["id"]
    );
    let raw = r#"{"type":"source","filter":{"provider":"local","sourceId":"native-focus","availability":"available"}}"#;
    twilight_core::focus::FocusService::new(rt.app().db().clone())
        .saved_save("old", "Old source", "", raw, 0, false, None)
        .unwrap();
    assert_eq!(
        call(&rt, "observe", json!({})).await["legacyPresets"],
        json!([{"id":"old","name":"Old source"}])
    );
    assert_eq!(
        twilight_db::focus_store::list_presets(rt.app().db())
            .unwrap()
            .iter()
            .find(|p| p.id == "old")
            .unwrap()
            .ast_json,
        raw
    );
    assert_eq!(call(&rt, "saved", json!({})).await["total"], 1);
}
