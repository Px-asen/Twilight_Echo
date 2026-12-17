use rusqlite::params;
use serde_json::json;
use twilight_db::{
    DbError, TwilightDb, library::*, local_catalog::backfill_batch, music_ratings,
    personal::build_target_key,
};

fn track(id: &str, path: &str) -> TrackInput {
    TrackInput {
        id: id.into(),
        file_key: path.into(),
        source: "local".into(),
        title: "Song".into(),
        album: "Ｎight".into(),
        artist: "AC/DC / Guest".into(),
        file_path: path.into(),
        ..Default::default()
    }
}
fn file(t: &TrackInput) -> PhysicalFileInput {
    PhysicalFileInput {
        file_key: t.file_key.clone(),
        abs_path: t.file_path.clone(),
        size: 12345,
        ..Default::default()
    }
}
fn source(db: &TwilightDb, id: &str) -> (String, String, String, Option<String>, String) {
    db.read(|c|Ok(c.query_row("SELECT id,source_key,recording_id,release_id,availability FROM catalog_sources WHERE track_id=?1 ORDER BY (availability='indexed') DESC,rowid DESC LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?)).unwrap()
}
fn count(db: &TwilightDb, sql: &str) -> i64 {
    db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}
fn scan(db: &TwilightDb, t: &TrackInput) {
    commit_scanned_library(db, &[file(t)], &[], std::slice::from_ref(t)).unwrap()
}

#[test]
fn collection_images_follow_confirmed_credits_and_current_permissions() {
    use twilight_db::{
        album_browse::{Browser, collection_artwork::Picture},
        collection_view::Kind,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    scan(&db, &track("duet", "D:/Music/duet.flac"));
    let browser = Browser::new(db.clone());
    db.write(|tx| {
        for (title, kind, id) in [("AC/DC", "artist", "11"), ("Guest", "artist", "22"), ("Ｎight", "release", "33")] {
            let entity: String = tx.query_row("SELECT id FROM catalog_entities WHERE kind=? AND title=?", params![kind, title], |r| r.get(0))?;
            tx.execute("INSERT INTO metadata_identity_links VALUES(?1,?2,?3,1,?1,'confirmed')", params![id,entity,kind])?;
            tx.execute("INSERT INTO metadata_identity_refs VALUES('ncm',?1,'native',?2,?2)", params![kind,id])?;
            let fact = json!({"field":"artwork", "scope":kind, "providerContext":"granted",
                "targetRef":{"provider":"ncm","kind":kind,"idType":"native","value":id},
                "resource":format!("https://p3.music.126.net/photo/{id}.jpg"),
                "usage":{"display":true,"cache":true,"crossSource":true,"export":false}});
            tx.execute("INSERT INTO metadata_facts VALUES(?1,'platform.ncm','artwork',?2,?3)", params![id,kind,fact.to_string()])?;
        }
        Ok(())
    }).unwrap();
    let artists = || browser.collection_artwork(Kind::Artists).unwrap().1;
    assert!(artists().is_empty());
    browser.set_provider_contexts([("ncm".into(), "granted".into())].into());
    let pictures = artists();
    assert_eq!(pictures.len(), 2);
    for (name, id) in [("AC/DC", "11"), ("Guest", "22")] {
        let key: String = db.read(|c| Ok(c.query_row("SELECT artist_key FROM artists WHERE name=?", [name], |r| r.get(0))?)).unwrap();
        assert!(matches!(&pictures[&key], Picture::Provider(url) if url.ends_with(&format!("/{id}.jpg"))));
    }
    let (token, albums) = browser.collection_artwork(Kind::Albums).unwrap();
    assert!(matches!(albums.values().next(), Some(Picture::Provider(url)) if url.ends_with("/33.jpg")));
    browser.set_provider_contexts([("ncm".into(), "wrong-account".into())].into());
    assert!(browser.observe_display(&token).is_err());
    assert!(artists().is_empty());
    browser.set_provider_contexts([("ncm".into(), "granted".into())].into());
    let mut another = track("other", "D:/Music/other.flac");
    another.artist = "Guest".to_owned();
    scan(&db, &another);
    db.write(|tx| {
        tx.execute("INSERT INTO metadata_identity_links SELECT 'conflict',a.artist_id,'artist',1,'different','confirmed'
            FROM catalog_source_artists a JOIN catalog_sources s ON s.id=a.source_id WHERE s.track_id='other'", [])?;
        Ok(())
    }).unwrap();
    let unambiguous = artists();
    assert_eq!(unambiguous.len(), 1);
    assert!(matches!(unambiguous.values().next(), Some(Picture::Provider(url)) if url.ends_with("/11.jpg")));
    db.write(|tx| {
        tx.execute_batch("DELETE FROM metadata_identity_links WHERE id='conflict';
            UPDATE metadata_facts SET payload=json_set(payload,'$.usage.expiresAt',1) WHERE target_id='11';
            UPDATE metadata_facts SET payload=json_set(payload,'$.resource','https://p3.music.126.net/x/18686200114669622.jpg') WHERE target_id='22';
            UPDATE metadata_identity_links SET state='detached',target_id=NULL WHERE id='33';")?;
        Ok(())
    }).unwrap();
    assert!(artists().is_empty());
    assert!(browser.collection_artwork(Kind::Albums).unwrap().1.is_empty());
    db.write(|tx| {
        tx.execute_batch(r#"UPDATE metadata_facts SET payload=json_remove(payload,'$.usage.expiresAt') WHERE target_id='11';
            INSERT INTO metadata_artwork_overrides SELECT entity_id,'{"mode":"clear"}' FROM metadata_identity_links WHERE id='11';"#)?;
        Ok(())
    }).unwrap();
    assert!(matches!(artists().values().next(), Some(Picture::Hidden)));
}
fn cue(t: &mut TrackInput, start: f64, end: f64) {
    t.cue_sheet_key = Some("sheet".into());
    t.cue_track_no = Some(1);
    t.cue_start_sec = Some(start);
    t.cue_end_sec = Some(end);
    t.source_payload_json=Some(json!({"cueSheetPath":"D:/Library/Night/disc.cue","cueRange":{
        "startSeconds":start,"endSeconds":end,"pregapSeconds":0,"virtualPregapSeconds":0,"sourcePregapSeconds":0}}).to_string());
}
#[test]
fn source_aliases_release_project_rating_identity_survive_tag_rename_restart_and_reset() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let db = TwilightDb::open(&path).unwrap();
    let mut a = track("one", "D:/Library/Night/A.flac");
    let mut b = track("two", "D:/Library/Other/B.flac");
    let mut blank = track("untagged", "D:/Library/Night/C.flac");
    blank.album.clear();
    commit_scanned_library(
        &db,
        &[file(&a), file(&b), file(&blank)],
        &[],
        &[a.clone(), b.clone(), blank],
    )
    .unwrap();
    let first = source(&db, "one");
    let release = first.3.as_ref().unwrap();
    assert_eq!(first.1, r#"["local","d:/library/night/a.flac",null,null]"#);
    assert_eq!(source(&db, "untagged").3, None);
    assert_ne!(source(&db, "two").3.as_ref(), Some(release));
    assert_eq!(
        count(&db, "SELECT count(*) FROM catalog_release_projects"),
        2
    );
    assert_eq!(count(&db, "SELECT count(*) FROM catalog_source_artists"), 6);
    let alias = db
        .read(|c| {
            Ok(c.query_row(
                "SELECT key FROM catalog_aliases WHERE namespace='source.release' AND entity_id=?1",
                [release],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        alias,
        json!(["album", "local", "dir:d:\\library\\night\u{1f}night"]).to_string()
    );
    let score = music_ratings::set(
        &db,
        release,
        &music_ratings::detail(&db, release).unwrap().token,
        Some(7),
        10,
    )
    .unwrap();
    let rev = get_browse_revision(&db, "catalog").unwrap();
    scan(&db, &a);
    assert_eq!(
        get_browse_revision(&db, "catalog").unwrap(),
        rev,
        "repeat publication is not a catalog edit"
    );
    a.album = "Renamed".into();
    scan(&db, &a);
    assert_eq!(source(&db, "one"), first);
    assert_eq!(
        music_ratings::detail(&db, release).unwrap().value,
        score.value
    );
    b.album_id = Some("ID.1".into());
    scan(&db, &b);
    assert_ne!(source(&db, "two").3, Some(release.clone()));
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM catalog_sources WHERE json_extract(payload,'$.filePath')<>'' OR json_extract(payload,'$.fileName')<>''"
        ),
        0
    );
    let before = get_browse_revision(&db, "catalog").unwrap();
    reset_local_library(&db, get_browse_revision(&db, "library").unwrap()).unwrap();
    assert!(get_browse_revision(&db, "catalog").unwrap() > before);
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM catalog_memberships WHERE owner='local'"
        ),
        0
    );
    assert_eq!(source(&db, "one").4, "missing");
    assert_eq!(
        music_ratings::detail(&db, release)
            .unwrap()
            .value
            .unwrap()
            .steps,
        Some(7)
    );
    a.id = "new-rust-id".into();
    scan(&db, &a);
    assert!(get_track_by_id(&db, "one").unwrap().is_some());
    assert!(get_track_by_id(&db, &a.id).unwrap().is_none());
    assert_eq!(source(&db, "one"), first);
}
#[test]
fn exact_imported_file_track_and_personal_source_ids_are_adopted_without_guessing() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut old = track("old-electron-id", r"d:\music\Été.flac");
    old.file_key = "old-file".into();
    old.is_favorite = true;
    old.album_id = Some("physical999".into());
    old.source_track_id = Some("cached-id".into());
    old.source_payload_json=Some(json!({"__legacySynced":true,"albumId":"physical999","identityTags":{"version":1,"scope":"audio_file"},"custom":"preserved"}).to_string());
    upsert_physical_files(&db, &[file(&old)]).unwrap();
    upsert_tracks(&db, &[old.clone()]).unwrap();
    assert!(backfill_batch(&db, 20).unwrap().complete);
    assert_eq!(count(&db, "SELECT count(*) FROM catalog_sources"), 0);
    let mut fresh = track("scan-id", "D:/Music/été.flac");
    scan(&db, &fresh);
    let saved = get_track_by_id(&db, &old.id).unwrap().unwrap();
    assert_eq!(saved.file_key, "old-file");
    assert_eq!(saved.source_track_id, old.source_track_id);
    assert!(saved.is_favorite);
    assert_eq!(saved.album_key, "id:physical999");
    assert!(get_track_by_id(&db, &fresh.id).unwrap().is_none());
    assert_eq!(count(&db, "SELECT count(*) FROM physical_files"), 1);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM track_ext WHERE json_extract(source_payload_json,'$.custom')='preserved'"
        ),
        1
    );
    let first = source(&db, &old.id);
    db.write(|tx| {
        tx.execute(
            "INSERT INTO catalog_memberships VALUES('playlists',?1)",
            [&first.0],
        )?;
        Ok(())
    })
    .unwrap();
    remove_tracks(&db, std::slice::from_ref(&old.id)).unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM catalog_memberships WHERE owner='playlists'"
        ),
        1
    );
    upsert_tracks(
        &db,
        &[TrackInput {
            id: old.id.clone(),
            source: "ncm".into(),
            file_path: "".into(),
            ..Default::default()
        }],
    )
    .unwrap();
    assert!(matches!(
        commit_scanned_library(&db, &[file(&fresh)], &[], &[fresh.clone()]),
        Err(DbError::Sync(_))
    ));
    assert_eq!(source(&db, &old.id).4, "missing");
    remove_tracks(&db, std::slice::from_ref(&old.id)).unwrap();
    fresh.album_id = old.album_id;
    scan(&db, &fresh);
    assert_eq!(source(&db, &old.id), first);
    let mut dup = fresh.clone();
    dup.id = "duplicate".into();
    dup.file_key = "old-file".into();
    upsert_tracks(&db, &[dup]).unwrap();
    assert!(matches!(
        commit_scanned_library(&db, &[file(&fresh)], &[], &[fresh]),
        Err(DbError::Sync(_))
    ));
}
#[test]
fn native_backfill_is_bounded_resumable_and_completes_recording_only_favorites() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("db");
    let db = TwilightDb::open(&path).unwrap();
    let a = track("favorited", "D:/a.flac");
    let b = track("other", "D:/b.flac");
    let mut old = track("legacy", "D:/already-managed.flac");
    old.source_payload_json = Some(r#"{"__legacySynced":true}"#.into());
    upsert_tracks(&db, &[a, b, old]).unwrap();
    let key = r#"["local","d:/a.flac",null,null]"#;
    db.write(|tx|{tx.execute_batch("INSERT INTO catalog_entities VALUES('recording','recording','Song','Artist','source');")?;
        tx.execute("INSERT INTO catalog_sources VALUES('favorite',?1,'local','favorited','recording',NULL,NULL,'{}','unknown')",[key])?;
        tx.execute("INSERT INTO catalog_aliases VALUES('source.recording',?1,'recording')",[key])?;
        tx.execute("INSERT INTO personal_preference_values VALUES(?1,'favorite',123,3)",[build_target_key("entity","recording","recording")])?;Ok(())}).unwrap();
    assert!(backfill_batch(&db, 201).is_err());
    let first = backfill_batch(&db, 1).unwrap();
    assert_eq!(
        (first.visited, first.indexed, first.complete),
        (1, 1, false)
    );
    let s = source(&db, "favorited");
    assert_eq!((s.0.as_str(), s.2.as_str()), ("favorite", "recording"));
    assert!(s.3.is_some());
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    let next = backfill_batch(&db, 2).unwrap();
    assert_eq!((next.visited, next.indexed, next.complete), (2, 1, true));
    let r = get_browse_revision(&db, "catalog").unwrap();
    assert_eq!(backfill_batch(&db, 2).unwrap().visited, 0);
    assert_eq!(get_browse_revision(&db, "catalog").unwrap(), r);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM personal_preference_values WHERE state='favorite' AND revision=3"
        ),
        1
    );
}
#[test]
fn cue_selectors_follow_json_stringify_and_replacement_removes_only_the_obsolete_segment_atomically()
 {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut t = track("cue-1", "D:/Library/Night/disc.flac");
    cue(&mut t, 0., 10.5);
    let mut other = t.clone();
    other.id = "cue-2".into();
    cue(&mut other, 10.5, 20.);
    other.cue_track_no = Some(2);
    let sheet = CueSheetInput {
        cue_key: "sheet".into(),
        audio_file_key: Some(t.file_key.clone()),
        cue_path: "D:/Library/Night/disc.cue".into(),
        raw_meta_json: "{}".into(),
        track_count: 2,
        ..Default::default()
    };
    commit_scanned_library(&db, &[file(&t)], &[sheet], &[t.clone(), other.clone()]).unwrap();
    let s = source(&db, &t.id);
    assert_eq!(
        s.1,
        r#"["local","d:/library/night/disc.flac",null,{"startSeconds":0,"endSeconds":10.5,"pregapSeconds":0,"virtualPregapSeconds":0,"sourcePregapSeconds":0}]"#
    );
    assert_ne!(source(&db, &other.id).2, s.2);
    t.id = "refreshed".into();
    cue(&mut t, 0., 12.);
    let stale = vec!["cue-1".into(), "cue-2".into()];
    // On a late failure the updated file/fingerprint, source, removed sibling and journal must all roll back.
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER reject_journal BEFORE INSERT ON library_history BEGIN SELECT RAISE(ABORT,'journal failed'); END;")?;Ok(())}).unwrap();
    let result =
        commit_scanned_library_replacing(&db, &[file(&t)], &[], std::slice::from_ref(&t), &stale);
    assert!(result.is_err());
    assert_eq!(source(&db, "cue-1"), s);
    assert!(get_track_by_id(&db, "cue-2").unwrap().is_some());
    db.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_journal")?;
        Ok(())
    })
    .unwrap();
    let (_, removed) =
        commit_scanned_library_replacing(&db, &[file(&t)], &[], &[t], &stale).unwrap();
    assert_eq!(removed, 1);
    assert!(get_track_by_id(&db, "cue-2").unwrap().is_none());
    assert!(get_track_by_id(&db, "cue-1").unwrap().is_some());
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM library_history WHERE json_extract(payload_json,'$.removedTrackIds[0]')='cue-2' AND json_array_length(payload_json,'$.removedTrackIds')=1"
        ),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM catalog_sources WHERE availability='indexed'"
        ),
        1
    );
}

#[test]
fn old_partial_cue_waits_for_exact_scan_and_sacd_areas_keep_independent_recordings() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut t = track("cue-old", "D:/Library/Night/disc.flac");
    cue(&mut t, 0., 10.5);
    let sheet = CueSheetInput {
        cue_key: "sheet".into(),
        audio_file_key: Some(t.file_key.clone()),
        cue_path: "D:/Library/Night/disc.cue".into(),
        raw_meta_json: "{}".into(),
        track_count: 1,
        ..Default::default()
    };
    upsert_physical_files(&db, &[file(&t)]).unwrap();
    upsert_cue_sheets(&db, &[sheet]).unwrap();
    let mut vague = t.clone();
    vague.source_payload_json = None;
    upsert_tracks(&db, &[vague]).unwrap();
    db.write(|c|{
        let partial=r#"["local","d:/library/night/disc.flac",null,{"startSeconds":0.0,"endSeconds":10.5}]"#;
        c.execute("INSERT INTO catalog_entities VALUES('kept','recording','Song','A','source')",[])?;
        c.execute("INSERT INTO catalog_aliases VALUES('source.recording',?1,'kept')",[partial])?;
        c.execute("INSERT INTO catalog_sources VALUES('starred',?1,'local','cue-old','kept',NULL,NULL,'{}','unknown')",[partial])?;Ok(())
    }).unwrap();
    let backfill = backfill_batch(&db, 20).unwrap();
    assert_eq!(backfill.indexed, 0);
    assert_eq!(source(&db, "cue-old").3, None);
    t.id = "cue-rust".into();
    scan(&db, &t);
    let fixed = source(&db, "cue-old");
    assert_eq!(fixed.0, "starred");
    assert_eq!(fixed.2, "kept");
    assert!(fixed.3.is_some());
    let mut a = track("iso-two", "D:/ISOs/Night.iso");
    a.sacd_iso_track = Some(1);
    let mut b = a.clone();
    b.id = "iso-multi".into();
    let stereo = "D:/ISOs/Night.iso?area=2ch&track=1";
    let multi = "D:/ISOs/Night.iso?area=mch&track=1";
    a.source_payload_json = Some(json!({"subTrack":"2ch:1","sacdSource":stereo}).to_string());
    b.source_payload_json = Some(json!({"subTrack":"mch:1","sacdSource":multi}).to_string());
    upsert_tracks(&db, &[a.clone(), b.clone()]).unwrap();
    backfill_batch(&db, 5).unwrap();
    let before = [source(&db, &a.id), source(&db, &b.id)];
    assert_ne!(before[0].2, before[1].2);
    assert_eq!(
        before[1].1,
        json!(["local", "d:/isos/night.iso", multi, null]).to_string()
    );
    a.id = "proposed-stereo".into();
    b.id = "proposed-mch".into();
    a.source_payload_json = Some(json!({"subTrack":stereo,"sacdSource":stereo}).to_string());
    b.source_payload_json = Some(json!({"subTrack":multi,"sacdSource":multi}).to_string());
    commit_scanned_library(&db, &[file(&a)], &[], &[b, a]).unwrap();
    assert_eq!(before, [source(&db, "iso-two"), source(&db, "iso-multi")]);
}

#[test]
fn a_second_database_cannot_silently_rebind_a_rated_native_recording_or_release() {
    let db = TwilightDb::open_in_memory().unwrap();
    let t = track("native", "D:/same.flac");
    scan(&db, &t);
    let before = source(&db, "native");
    let release = before.3.as_ref().unwrap();
    let saved = music_ratings::set(
        &db,
        release,
        &music_ratings::detail(&db, release).unwrap().token,
        Some(9),
        9,
    )
    .unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let sqlite = rusqlite::Connection::open(temporary.path().join("music-library.sqlite")).unwrap();
    sqlite
        .execute_batch(include_str!("../src/catalog_schema.sql"))
        .unwrap();
    sqlite.execute_batch("INSERT INTO catalog_state VALUES('revision','7'); INSERT INTO catalog_entities VALUES('other-recording','recording','Song','AC/DC','source'),('other-release','release','Night','AC/DC','source');").unwrap();
    sqlite.execute("INSERT INTO catalog_sources VALUES('other-source',?1,'local','legacy','other-recording','other-release','whatever','{}','indexed')",params![before.1]).unwrap();
    assert!(matches!(
        twilight_db::sync_from_legacy_userdata(&db, Some(temporary.path())),
        Err(DbError::Sync(_))
    ));
    assert_eq!(source(&db, "native"), before);
    assert_eq!(
        music_ratings::detail(&db, release).unwrap().value,
        saved.value
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM catalog_entities WHERE id IN ('other-recording','other-release')"
        ),
        0
    );
}

#[test]
fn artist_wall_shows_commons_portraits_only_for_the_identitys_musicbrainz_id() {
    use twilight_db::{
        album_browse::{Browser, collection_artwork::Picture},
        collection_view::Kind,
    };
    let db = TwilightDb::open_in_memory().unwrap();
    scan(&db, &track("duet", "D:/Music/duet.flac"));
    let browser = Browser::new(db.clone());
    let mbid = "aeacef89-e4f3-415e-ac9b-0864f438e6a3";
    db.write(|tx| {
        let entity: String = tx.query_row(
            "SELECT id FROM catalog_entities WHERE kind='artist' AND title='AC/DC'",
            [],
            |r| r.get(0),
        )?;
        tx.execute("INSERT INTO metadata_identity_links VALUES('t1',?1,'artist',1,'t1','confirmed')", [&entity])?;
        tx.execute("INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid',?1,'t1')", [mbid])?;
        // Stored by the public artwork adapter: no reference object, only the artist it was found for.
        let fact = json!({"field":"artwork","scope":"artist","targetId":"00000000-0000-0000-0000-000000000000",
            "resource":"https://upload.wikimedia.org/wikipedia/commons/a/ab/Portrait.jpg",
            "providerContext":"granted",
            "usage":{"display":true,"cache":true,"crossSource":true,"export":true}});
        tx.execute("INSERT INTO metadata_facts VALUES('t1','public-artwork','artwork','artist',?1)", [fact.to_string()])?;
        Ok(())
    })
    .unwrap();
    let artists = || browser.collection_artwork(Kind::Artists).unwrap().1;
    browser.set_provider_contexts([("public-artwork".into(), "granted".into())].into());
    // A portrait of some other MusicBrainz artist is never shown.
    assert!(artists().is_empty());
    db.write(|tx| {
        tx.execute("UPDATE metadata_facts SET payload=json_set(payload,'$.targetId',?1)", [mbid])?;
        Ok(())
    })
    .unwrap();
    let pictures = artists();
    assert_eq!(pictures.len(), 1);
    assert!(matches!(pictures.values().next(), Some(Picture::Provider(url)) if url.ends_with("/Portrait.jpg")));
    // Still bound to the current permission receipt.
    browser.set_provider_contexts([("public-artwork".into(), "withdrawn".into())].into());
    assert!(artists().is_empty());
    // Album covers are not read this way.
    assert!(browser.collection_artwork(Kind::Albums).unwrap().1.is_empty());
}

#[test]
fn artist_wall_shows_fanart_pictures_only_for_the_identitys_musicbrainz_id() {
    use std::collections::BTreeMap;
    use twilight_db::{
        album_browse::{Browser, collection_artwork::Picture},
        collection_view::Kind,
        music_identity::fanart_artist::{self, FanartArtist},
    };
    let db = TwilightDb::open_in_memory().unwrap();
    scan(&db, &track("duet", "D:/Music/duet.flac"));
    let browser = Browser::new(db.clone());
    let mbid = "aeacef89-e4f3-415e-ac9b-0864f438e6a3";
    db.write(|tx| {
        let entity: String = tx.query_row(
            "SELECT id FROM catalog_entities WHERE kind='artist' AND title='AC/DC'",
            [],
            |r| r.get(0),
        )?;
        tx.execute("INSERT INTO metadata_identity_links VALUES('t1',?1,'artist',1,'t1','confirmed')", [&entity])?;
        tx.execute("INSERT INTO metadata_identity_refs VALUES('musicbrainz','artist','mbid',?1,'t1')", [mbid])?;
        Ok(())
    })
    .unwrap();
    let artists = BTreeMap::from([(
        mbid.to_owned(),
        FanartArtist { photo: Some("https://assets.fanart.tv/fanart/acdc.jpg".into()), retrieved_at: 1 },
    )]);
    assert_eq!(fanart_artist::apply(&db, &artists, 2).unwrap(), 1);
    let wall = || browser.collection_artwork(Kind::Artists).unwrap().1;
    // Shown only while the source is allowed.
    assert!(wall().is_empty());
    let granted: BTreeMap<String, String> =
        [(fanart_artist::PROVIDER.into(), fanart_artist::CONTEXT.into())].into();
    browser.set_provider_contexts(granted.clone());
    let pictures = wall();
    assert_eq!(pictures.len(), 1);
    assert!(matches!(pictures.values().next(), Some(Picture::Provider(url)) if url.ends_with("/acdc.jpg")));
    // A picture read for another MusicBrainz artist is never shown.
    db.write(|tx| {
        tx.execute(
            "UPDATE metadata_facts SET payload=json_set(payload,'$.targetRef.value','00000000-0000-4000-8000-000000000000')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    browser.set_provider_contexts(granted);
    assert!(wall().is_empty());
}
