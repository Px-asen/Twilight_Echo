use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tempfile::TempDir;
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig};
use twilight_db::{
    library::{self, TrackInput},
    local_catalog,
};

fn runtime(root: &std::path::Path) -> Arc<TwilightRuntime> {
    let rt = TwilightRuntime::new(TwilightRuntimeConfig::isolated(root, None)).unwrap();
    rt.app()
        .update_settings(|s| {
            s.watch_library = false;
            s.music_identification.new_imports = false;
            s.music_identification.history = false;
        })
        .unwrap();
    rt
}

async fn completed(rt: &TwilightRuntime) -> Value {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let state = rt.library_health("status", json!({})).await.unwrap();
            assert_eq!(state["error"], "", "health scan failed: {state}");
            if state["phase"] == "ready" {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("health scan did not finish")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn health_pages_diagnose_missing_artwork_and_persist_artist_edits() {
    let root = TempDir::new().unwrap();
    let rt = runtime(root.path());
    let tracks: Vec<_> = (0..35)
        .map(|i| TrackInput {
            id: format!("health-{i:02}"),
            file_key: format!("health-file-{i:02}"),
            source: "local".into(),
            title: format!("Night song {i:02}"),
            artist: "Mira Chen".into(),
            album: "A quiet room".into(),
            file_path: root
                .path()
                .join(format!("{i:02}.wav"))
                .to_string_lossy()
                .into_owned(),
            duration: 120.,
            ..Default::default()
        })
        .collect();
    library::upsert_tracks(rt.app().db(), &tracks).unwrap();
    while !local_catalog::backfill_batch(rt.app().db(), 200)
        .unwrap()
        .complete
    {}
    tokio::time::timeout(Duration::from_secs(10), async {
        while !matches!(
            rt.app().catalog_index_status(),
            twilight_core::catalog_index::CatalogIndexStatus::Ready
        ) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();

    // Diagnosis consumes indexed metadata and must not require reading these
    // deliberately absent media files or enabling automatic enrichment.
    rt.library_health("start", json!({})).await.unwrap();
    let state = completed(&rt).await;
    let report = &state["report"];
    assert_eq!(report["totals"]["tracks"], 35);
    assert!(report["totals"]["artists"].as_u64().unwrap() > 0);
    assert_eq!(report["metrics"]["track_cover"]["missing"], 35);
    assert_eq!(report["metrics"]["track_cover"]["present"], 0);

    let mut ids = Vec::new();
    for (offset, expected) in [(0, 20), (20, 15)] {
        let page = rt
            .library_health(
                "page",
                json!({
                    "id": report["id"], "category": "track_cover", "offset": offset, "limit": 20
                }),
            )
            .await
            .unwrap();
        assert_eq!(page["total"], 35);
        assert_eq!(page["items"].as_array().unwrap().len(), expected);
        for issue in page["items"].as_array().unwrap() {
            let track = &issue["track"];
            assert!(
                track.get("filePath").is_none(),
                "health pages expose only the public track DTO"
            );
            ids.push(track["id"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(ids, tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>());

    let artists = rt
        .library_health(
            "page",
            json!({
                "id": report["id"], "category": "artist_intro", "offset": 0, "limit": 20
            }),
        )
        .await
        .unwrap();
    let entity = artists["items"][0]["entity"]["id"].as_str().unwrap();
    let query = json!({"entityId": entity, "language": "zh-Hans"});
    let detail = rt.library_health("detail", query.clone()).await.unwrap();
    let updated = rt
        .library_health(
            "edit",
            json!({
                "operation": "text", "request": {
                    "entityId": entity, "language": "zh-Hans", "revision": detail["revision"],
                    "mode": "value", "value": "夜色里的声音。"
                }
            }),
        )
        .await
        .unwrap();
    assert_eq!(updated["introduction"]["value"], "夜色里的声音。");
    rt.shutdown_async().await.unwrap();
    drop(rt);

    let reopened = runtime(root.path());
    let saved = reopened.library_health("detail", query).await.unwrap();
    assert_eq!(saved["introduction"]["value"], "夜色里的声音。");
    assert!(
        !reopened
            .app()
            .settings()
            .snapshot()
            .music_identification
            .history
    );
    reopened.shutdown_async().await.unwrap();
}
