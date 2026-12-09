use rusqlite::{Connection, params};
use serde_json::{Value, json};
use twilight_db::{DbError, TwilightDb, catalog::*, library::*, sync_from_legacy_userdata};

fn fixture(root: &std::path::Path) -> Connection {
    let source = Connection::open(root.join("music-library.sqlite")).unwrap();
    source
        .execute_batch(include_str!("../src/catalog_schema.sql"))
        .unwrap();
    source
        .execute("INSERT INTO catalog_state VALUES('revision','9')", [])
        .unwrap();
    source
}
fn entity(source: &Connection, id: &str, kind: &str, title: &str) {
    source
        .execute(
            "INSERT INTO catalog_entities VALUES(?1,?2,?3,'Artist','source')",
            params![id, kind, title],
        )
        .unwrap();
}
fn source(
    source: &Connection,
    id: &str,
    provider: &str,
    track: &str,
    recording: &str,
    release: &str,
) {
    let key = if provider == "local" {
        json!(["local", "d:/music/original.flac", null, null])
    } else {
        json!([provider, track])
    };
    source.execute("INSERT INTO catalog_sources VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'indexed')",params![id,key.to_string(),provider,track,recording,release,format!("album:{id}"),json!({"id":track,"source":provider,"title":"Track","artist":"Artist","filePath":"D:/Music/original.flac","duration":125.,"format":"flac","bitDepth":24}).to_string()]).unwrap();
}

#[test]
fn source_catalog_preserves_project_versions_membership_facts_and_exact_playback_identity() {
    let root = tempfile::tempdir().unwrap();
    let sql = fixture(root.path());
    let db = TwilightDb::open_in_memory().unwrap();
    for (id, kind) in [
        ("r1", "recording"),
        ("r2", "recording"),
        ("rv", "recording"),
        ("a1", "release"),
        ("a2", "release"),
        ("av", "release"),
        ("p1", "album_project"),
        ("pv", "album_project"),
        ("artist", "artist"),
        ("r-off", "recording"),
        ("a-off", "release"),
    ] {
        entity(&sql, id, kind, id);
    }
    source(&sql, "s1", "local", "one", "r1", "a1");
    source(&sql, "s2", "qq", "two", "r2", "a2");
    source(&sql, "s-off", "qq", "off", "r-off", "a-off");
    sql.execute_batch("INSERT INTO catalog_memberships VALUES('local','s1'),('playlists','s2'); INSERT INTO catalog_source_artists VALUES('s1','artist'),('s2','artist'); INSERT INTO catalog_release_projects VALUES('a1','p1'),('av','pv'); INSERT INTO catalog_versions VALUES('tracks','tv','rv','same',NULL,'family','preferred-version'),('albums','av','av','album','album:s2',NULL,NULL); INSERT INTO catalog_version_sources SELECT 'tracks',source_key,'tv' FROM catalog_sources WHERE id IN ('s1','s2'); INSERT INTO catalog_version_sources VALUES('albums','album:s1','av'),('albums','album:s2','av'); INSERT INTO catalog_facts VALUES('s1','a1','album','Local album','file'),('s2','a2','album','Provider album','provider');").unwrap();
    sql.execute(
        "INSERT INTO catalog_aliases VALUES('source.release',?1,'a2')",
        [json!(["album", "qq", "id:remote-album"]).to_string()],
    )
    .unwrap();
    // A previous version stored this project as a recording, with the exact imported identity.
    db.write(|tx|{tx.execute("INSERT INTO catalog_recordings(id,title,artist_credit,payload_json,updated_at) VALUES('p1','p1','Artist','{\"identity\":\"source\"}',1)",[])?;Ok(())}).unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    db.read(|conn| {
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM catalog_recordings WHERE id IN ('p1','pv')",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            0
        );
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM catalog_album_projects", [], |r| r
                .get::<_, i64>(0))?,
            2
        );
        assert_eq!(
            conn.query_row(
                "SELECT family_id FROM catalog_versions WHERE scope='tracks'",
                [],
                |r| r.get::<_, String>(0)
            )?,
            "family"
        );
        Ok(())
    })
    .unwrap();
    for (kind, id) in [
        (CatalogKind::Recording, "rv"),
        (CatalogKind::Release, "av"),
        (CatalogKind::AlbumProject, "pv"),
        (CatalogKind::Artist, "artist"),
    ] {
        let page = query(&db, &CatalogQuery::new(kind)).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].id, id);
        assert_eq!(page.items[0].source_count, 2);
    }
    let mut all = CatalogQuery::new(CatalogKind::Recording);
    all.all = true;
    assert_eq!(query(&db, &all).unwrap().total, 2);
    let details = detail(&db, "pv", None).unwrap();
    assert_eq!(details.facts.len(), 2);
    assert!(!details.facts_truncated);
    let sources = sources(&db, "av", Some(details.revision), 0, 200).unwrap();
    assert_eq!(sources.total, 2);
    assert!(!sources.items[0].preferred);
    assert!(sources.items[1].preferred);
    assert!(sources.items[0].track.get("filePath").is_none());
    assert!(sources.items[0].track.get("id").is_none());
    let mut contextual = CatalogQuery::new(CatalogKind::AlbumProject);
    contextual.context = Some(CatalogContext::Native {
        provider: "qq".into(),
        id: "remote-album".into(),
    });
    assert_eq!(query(&db, &contextual).unwrap().items[0].id, "pv");
    assert!(
        resolve_source(&db, "s1", details.revision)
            .unwrap()
            .is_none()
    );
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "one".into(),
            source: "local".into(),
            title: "Current title".into(),
            file_path: "D:/Music/original.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    assert_eq!(
        resolve_source(&db, "s1", details.revision)
            .unwrap()
            .unwrap()["title"],
        "Current title"
    );
    upsert_tracks(
        &db,
        &[TrackInput {
            id: "one".into(),
            source: "local".into(),
            file_path: "D:/Music/replacement.flac".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    assert!(
        resolve_source(&db, "s1", details.revision)
            .unwrap()
            .is_none()
    );
    let mut changed = CatalogQuery::new(CatalogKind::Recording);
    changed.revision = Some(details.revision + 1);
    assert!(matches!(
        query(&db, &changed),
        Err(DbError::StaleRevision { .. })
    ));
}

#[test]
fn repeat_import_and_transactional_conflicts_preserve_local_changes_and_source_deletions() {
    let root = tempfile::tempdir().unwrap();
    let sql = fixture(root.path());
    let target = tempfile::tempdir().unwrap();
    let path = target.path().join("db.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    entity(&sql, "r", "recording", "Source");
    entity(&sql, "a", "release", "Album");
    source(&sql, "s", "qq", "one", "r", "a");
    sql.execute(
        "INSERT INTO catalog_memberships VALUES('playlists','s')",
        [],
    )
    .unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    db.write(|tx| {
        tx.execute(
            "UPDATE catalog_entities SET title='Local edit' WHERE id='r'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    assert_eq!(
        detail(&db, "r", None).unwrap().entity.unwrap().title,
        "Local edit"
    );
    sql.execute_batch("UPDATE catalog_entities SET title='Source edit' WHERE id='r'; INSERT INTO catalog_entities VALUES('new','recording','New','Artist','source'); UPDATE catalog_state SET value='10' WHERE key='revision';").unwrap();
    assert!(sync_from_legacy_userdata(&db, Some(root.path())).is_err());
    assert!(detail(&db, "new", None).unwrap().entity.is_none());
    db.write(|tx| {
        tx.execute(
            "UPDATE catalog_entities SET title='Source' WHERE id='r'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    assert_eq!(
        detail(&db, "r", None).unwrap().entity.unwrap().title,
        "Source edit"
    );
    sql.execute_batch("DELETE FROM catalog_memberships; DELETE FROM catalog_sources; UPDATE catalog_state SET value='11' WHERE key='revision';").unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    assert_eq!(
        query(&db, &CatalogQuery::new(CatalogKind::Recording))
            .unwrap()
            .total,
        0
    );
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(
        detail(&db, "r", None).unwrap().entity.unwrap().title,
        "Source edit"
    );
}

#[test]
fn catalog_pages_cover_over_five_hundred_entities_without_exposing_private_payload() {
    let root = tempfile::tempdir().unwrap();
    let sql = fixture(root.path());
    sql.execute_batch("BEGIN").unwrap();
    entity(&sql, "album", "release", "Album");
    for n in 0..1207 {
        let id = format!("r{n:04}");
        entity(&sql, &id, "recording", &id);
        source(&sql, &format!("s{n}"), "qq", &format!("t{n}"), &id, "album");
        sql.execute(
            "INSERT INTO catalog_memberships VALUES('playlists',?1)",
            [format!("s{n}")],
        )
        .unwrap();
    }
    sql.execute_batch("COMMIT").unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    sync_from_legacy_userdata(&db, Some(root.path())).unwrap();
    let mut ids = Vec::new();
    for offset in (0..1207).step_by(200) {
        let mut q = CatalogQuery::new(CatalogKind::Recording);
        q.offset = offset;
        let page = query(&db, &q).unwrap();
        assert_eq!(page.total, 1207);
        ids.extend(page.items.into_iter().map(|e| e.id));
    }
    assert_eq!(ids.len(), 1207);
    assert_eq!(ids.last().unwrap(), "r1206");
    let mut q = CatalogQuery::new(CatalogKind::Recording);
    q.search = "r1206".into();
    assert_eq!(query(&db, &q).unwrap().total, 1);
    q.limit = 201;
    assert!(query(&db, &q).is_err());
    let original: Value = serde_json::from_str(
        &sql.query_row("SELECT payload FROM catalog_sources LIMIT 1", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
    )
    .unwrap();
    assert!(original.get("filePath").is_some());
}
