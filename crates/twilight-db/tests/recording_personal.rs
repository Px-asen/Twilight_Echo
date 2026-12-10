use serde_json::json;
use twilight_db::{
    DbError, PreferenceState as P, TwilightDb, music_preferences as pref,
    music_ratings::RecordingSelection as Scope,
    music_tags::{self as tags, Mutation, Query},
    playlist_migration::source_key,
};

fn sources(db: &TwilightDb) {
    db.write(|tx|{
        for provider in ["ncm","qq"]{
            let id=format!("rec-{provider}");let source=format!("src-{provider}");
            let payload=json!({"id":"17","source":provider,"title":"Nocturne","artist":"Twilight Quartet","duration":187});
            tx.execute("INSERT INTO catalog_entities VALUES(?1,'recording','Nocturne','Twilight Quartet','source')",[&id])?;
            tx.execute("INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES(?1,?2,?3,'17',?4,?5,'indexed')",[source.clone(),source_key(&payload)?,provider.into(),id,payload.to_string()])?;
            tx.execute("INSERT INTO catalog_memberships VALUES('saved',?1)",[source])?;
        }
        Ok(())
    }).unwrap();
}
fn scope(db: &TwilightDb, p: &str) -> Scope {
    Scope::read(db, p, "17", 0, None).unwrap()
}
fn flip(db: &TwilightDb, s: &Scope, state: P) {
    let (d, rev) = pref::recording_preference(db, s).unwrap();
    pref::set_recording_preference(db, s, &d.token, rev, state, 100).unwrap()
}
fn favorite_sources(db: &TwilightDb) -> Vec<String> {
    db.read(|c|{let mut st=c.prepare("SELECT i.source FROM playlist_items i JOIN playlists p ON p.id=i.playlist_id WHERE p.is_favorites_backing ORDER BY i.source")?;Ok(st.query_map([],|r|r.get(0))?.collect::<Result<_,_>>()?)}).unwrap()
}
#[test]
fn source_scoped_favorites_ban_and_shared_identity_survive_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("profile.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    sources(&db);
    let n = scope(&db, "ncm");
    let q = scope(&db, "qq");
    let (old, versions) = pref::recording_preference(&db, &q).unwrap();
    flip(&db, &n, P::Favorite);
    assert!(matches!(
        pref::set_recording_preference(&db, &q, &old.token, versions, P::Ban, 101),
        Err(DbError::StaleRevision { .. })
    ));
    assert_eq!(favorite_sources(&db), ["ncm"]);
    flip(&db, &q, P::Favorite);
    assert_eq!(favorite_sources(&db), ["ncm"]); // same raw ID: keep the first playlist representative
    flip(&db, &n, P::Ban);
    assert_eq!(favorite_sources(&db), ["qq"]);
    assert_eq!(
        pref::recording_preference(&db, &n)
            .unwrap()
            .0
            .value
            .unwrap()
            .state,
        P::Ban
    );
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(
        pref::recording_preference(&db, &scope(&db, "qq"))
            .unwrap()
            .0
            .value
            .unwrap()
            .state,
        P::Favorite
    );
    assert_eq!(favorite_sources(&db), ["qq"]);
    flip(&db, &q, P::None);
    db.write(|tx|{tx.execute_batch("INSERT INTO identity_targets VALUES('shared','mb','recording','mb-echo','Nocturne');INSERT INTO metadata_identity_links VALUES('l1','rec-ncm','recording',1,'shared','confirmed'),('l2','rec-qq','recording',1,'shared','confirmed');")?;Ok(())}).unwrap();
    flip(&db, &n, P::Favorite);
    assert_eq!(
        pref::recording_preference(&db, &q).unwrap().0.scope,
        "identity"
    );
    assert_eq!(
        pref::recording_preference(&db, &q)
            .unwrap()
            .0
            .value
            .unwrap()
            .state,
        P::Favorite
    );
    flip(&db, &q, P::Ban);
    assert!(favorite_sources(&db).is_empty());
}
#[test]
fn tags_reference_only_the_selected_recording_and_keep_different_receipts() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("tags.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    sources(&db);
    let n = scope(&db, "ncm");
    let q = scope(&db, "qq");
    let query = Query {
        list: Some(0),
        ..Default::default()
    };
    let snap = tags::snapshot_for_recording(&db, &n, &query, None).unwrap();
    let tag = tags::apply_for_recording(
        &db,
        &n,
        "rec-ncm",
        &Mutation::Create {
            name: "Night set".into(),
            tags_revision: snap.token.tags_revision,
        },
        Some(snap.token),
    )
    .unwrap()
    .unwrap();
    let join = Mutation::Member {
        id: tag.id.clone(),
        present: true,
        members_revision: tag.members_revision,
    };
    tags::apply_for_recording(&db, &n, "rec-ncm", &join, Some(snap.token)).unwrap();
    let full = tags::snapshot_for_recording(
        &db,
        &n,
        &Query {
            selected: Some(tag.id.clone()),
            ..query.clone()
        },
        None,
    )
    .unwrap();
    assert_eq!(full.assigned.items[0].id, tag.id);
    let sel = full.selected.unwrap();
    assert_eq!(sel.members.items[0].id, "rec-ncm");
    assert_eq!(sel.recordings.total, 1);
    assert_eq!(sel.recordings.items[0].provider, "ncm");
    assert!(
        tags::snapshot_for_recording(&db, &q, &query, None)
            .unwrap()
            .assigned
            .items
            .is_empty()
    );
    assert!(matches!(
        tags::apply_for_recording(&db, &q, "rec-qq", &join, Some(full.token)),
        Err(DbError::StaleRevision { .. })
    ));
    let name = tags::apply_for_recording(
        &db,
        &n,
        "rec-ncm",
        &Mutation::Rename {
            id: tag.id.clone(),
            name: "After dark".into(),
            name_revision: tag.name_revision,
        },
        Some(full.token),
    )
    .unwrap()
    .unwrap();
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(
        tags::snapshot_for_recording(&db, &n, &query, None)
            .unwrap()
            .assigned
            .items[0]
            .name,
        "After dark"
    );
    let del = Mutation::Delete {
        id: tag.id,
        name_revision: name.name_revision,
        members_revision: name.members_revision,
    };
    tags::apply_for_recording(&db, &n, "rec-ncm", &del, None).unwrap();
    assert!(
        tags::snapshot_for_recording(&db, &n, &query, None)
            .unwrap()
            .assigned
            .items
            .is_empty()
    );
    db.write(|tx| {
        tx.execute(
            "DELETE FROM catalog_memberships WHERE source_id='src-ncm'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(tags::snapshot_for_recording(&db, &n, &query, None).is_err());
    assert!(pref::recording_preference(&db, &n).is_err());
}
#[test]
fn editing_an_indexed_local_recording_updates_the_library_and_preserves_its_private_source() {
    let db = TwilightDb::open_in_memory().unwrap();
    let id = "private";
    let path = "D:/Music/Nocturne.flac";
    twilight_db::library::upsert_tracks(
        &db,
        &[twilight_db::library::TrackInput {
            id: id.into(),
            title: "Nocturne".into(),
            source: "local".into(),
            file_path: path.into(),
            ..Default::default()
        }],
    )
    .unwrap();
    let key = source_key(&json!({"id":id,"source":"local","filePath":path})).unwrap();
    db.write(|tx|{tx.execute("INSERT INTO catalog_entities VALUES('r','recording','Nocturne','','source')",[])?;
      tx.execute("INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES('s',?1,'local','private','r','{}','indexed')",[key])?;
      tx.execute("INSERT INTO catalog_memberships VALUES('local','s')",[])?;tx.execute("DELETE FROM catalog_pending WHERE track_id='private'",[])?;Ok(())}).unwrap();
    pref::set_track_preference(&db, id, P::Ban, 1).unwrap();
    let s = Scope::read(&db, "local", id, 0, None).unwrap();
    flip(&db, &s, P::Favorite);
    assert_eq!(pref::get_track_preference(&db, id).unwrap(), P::Favorite);
    db.read(|c|{let (path,fav):(String,bool)=c.query_row("SELECT json_extract(snapshot_json,'$.filePath'),t.is_favorite FROM playlist_items i JOIN tracks t ON t.id=i.track_id WHERE t.id='private'",[],|r|Ok((r.get(0)?,r.get(1)?)))?;assert_eq!(path.to_lowercase(),"d:/music/nocturne.flac");assert!(fav);Ok(())}).unwrap();
    flip(&db, &s, P::None);
    assert_eq!(pref::get_track_preference(&db, id).unwrap(), P::None);
    assert!(favorite_sources(&db).is_empty());
}
