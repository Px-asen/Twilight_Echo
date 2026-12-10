use std::{fs, time::Duration};
use tempfile::TempDir;
use twilight_core::{AppCore, AppCorePaths, catalog_index::CatalogIndexStatus};
use twilight_db::{
    TwilightDb,
    library::{PhysicalFileInput, TrackInput, upsert_physical_files, upsert_tracks},
    music_ratings::{album_release_targets, detail, history, set},
};

// The old native scanner wrote files and tracks, but no catalog entities or membership.
fn unindexed(paths: &AppCorePaths, n: usize) -> Vec<String> {
    fs::create_dir_all(&paths.data_dir).unwrap();
    let db = TwilightDb::open(&paths.db_path).unwrap();
    let tracks: Vec<_> = (0..n)
        .map(|i| TrackInput {
            id: format!("local:old-{i}"),
            source: "local".into(),
            file_key: format!("f{i}"),
            file_path: format!("D:/Music/Live/{i}.wav"),
            title: format!("Song {i}"),
            album: "Live".into(),
            artist: "Player".into(),
            ..Default::default()
        })
        .collect();
    let files: Vec<_> = tracks
        .iter()
        .map(|t| PhysicalFileInput {
            file_key: t.file_key.clone(),
            abs_path: t.file_path.clone(),
            ..Default::default()
        })
        .collect();
    upsert_physical_files(&db, &files).unwrap();
    upsert_tracks(&db, &tracks).unwrap();
    let ids: Vec<_> = tracks.into_iter().map(|t| t.id).collect();
    assert!(album_release_targets(&db, &ids).unwrap().is_empty());
    ids
}

async fn ready(core: &AppCore) {
    let mut rx = core.subscribe_catalog_index();
    let done = tokio::time::timeout(
        Duration::from_secs(15),
        rx.wait_for(|s| !matches!(s, CatalogIndexStatus::Idle | CatalogIndexStatus::Indexing)),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(*done, CatalogIndexStatus::Ready);
}

#[tokio::test]
async fn fills_old_native_tracks_off_ui_thread_without_a_rescan_and_retains_rating_after_restart() {
    let dir = TempDir::new().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let ids = unindexed(&paths, 205);
    let (release, revision) = {
        let core = AppCore::bootstrap(paths.clone(), None, false).unwrap();
        ready(&core).await;
        let targets = album_release_targets(core.db(), &ids).unwrap();
        assert_eq!(targets.len(), 1);
        let counts: i64 = core
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM catalog_memberships WHERE owner='local'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(counts, 205);
        let id = &targets[0].entity_id;
        let original = detail(core.db(), id).unwrap();
        let score = set(core.db(), id, &original.token, Some(7), 100).unwrap();
        core.shutdown().unwrap();
        (id.clone(), score.token)
    };
    let reopened = AppCore::bootstrap(paths, None, false).unwrap();
    ready(&reopened).await;
    assert_eq!(
        album_release_targets(reopened.db(), &ids).unwrap()[0].entity_id,
        release
    );
    let score = detail(reopened.db(), &release).unwrap();
    assert_eq!(score.token, revision);
    assert_eq!(score.value.unwrap().steps, Some(7));
    assert_eq!(history(reopened.db(), &release, 0, 6).unwrap().total, 1);
    reopened.shutdown().unwrap();
}

#[tokio::test]
async fn failed_import_does_not_assign_ids_and_a_successful_retry_resumes_the_backfill() {
    let dir = TempDir::new().unwrap();
    let legacy = dir.path().join("old");
    fs::create_dir(&legacy).unwrap();
    let source = legacy.join("music-library.sqlite");
    fs::write(&source, b"interrupted database copy").unwrap();
    let paths = AppCorePaths::isolated(dir.path()).with_legacy_userdata_dir(legacy.clone());
    let ids = unindexed(&paths, 1);
    let core = AppCore::bootstrap(paths, None, true).unwrap();
    assert!(matches!(
        core.catalog_index_status(),
        CatalogIndexStatus::ImportBlocked { .. }
    ));
    core.retry_catalog_index();
    assert!(
        !core
            .sync_legacy_userdata_now(&dir.path().join("missing"))
            .unwrap()
            .found
    );
    assert!(core.last_legacy_sync_error().is_some());
    assert!(matches!(
        core.catalog_index_status(),
        CatalogIndexStatus::ImportBlocked { .. }
    ));
    assert!(album_release_targets(core.db(), &ids).unwrap().is_empty());
    fs::remove_file(&source).unwrap();
    rusqlite::Connection::open(source)
        .unwrap()
        .execute_batch("CREATE TABLE meta (key TEXT PRIMARY KEY,value TEXT)")
        .unwrap();
    core.sync_legacy_userdata_now(&legacy).unwrap();
    ready(&core).await;
    assert_eq!(album_release_targets(core.db(), &ids).unwrap().len(), 1);
    core.shutdown().unwrap();
}

#[tokio::test]
async fn retry_after_a_failed_catalog_write_resumes_at_the_last_durable_cursor() {
    let dir = TempDir::new().unwrap();
    let paths = AppCorePaths::isolated(dir.path());
    let ids = unindexed(&paths, 201);
    {
        let db = TwilightDb::open(&paths.db_path).unwrap();
        db.write(|tx| {
            tx.execute_batch("CREATE TRIGGER reject_second_batch BEFORE INSERT ON catalog_sources
                WHEN NEW.track_id='local:old-200' BEGIN SELECT RAISE(ABORT,'test write failure'); END")?;
            Ok(())
        }).unwrap();
    }
    let core = AppCore::bootstrap(paths, None, false).unwrap();
    let mut rx = core.subscribe_catalog_index();
    drop(
        tokio::time::timeout(
            Duration::from_secs(15),
            rx.wait_for(|s| matches!(s, CatalogIndexStatus::Failed { .. })),
        )
        .await
        .unwrap()
        .unwrap(),
    );
    assert!(
        album_release_targets(core.db(), &ids[200..])
            .unwrap()
            .is_empty()
    );
    let committed = album_release_targets(core.db(), &ids[..200]).unwrap();
    assert_eq!(committed.len(), 1);
    core.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER reject_second_batch")?;
            Ok(())
        })
        .unwrap();
    core.retry_catalog_index();
    ready(&core).await;
    assert_eq!(
        album_release_targets(core.db(), &ids[200..]).unwrap(),
        committed
    );
    core.shutdown().unwrap();
}
