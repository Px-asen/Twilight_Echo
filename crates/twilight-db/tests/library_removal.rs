use std::{fs, path::Path};
use tempfile::tempdir;
use twilight_db::{
    TwilightDb,
    library::{TrackInput, get_track_by_id, upsert_tracks},
    library_removal as remove,
    music_preferences::exclusions::list_exclusions,
};

fn input(id: &str, path: &Path, source: &str) -> TrackInput {
    TrackInput {
        id: id.into(),
        source: source.into(),
        title: id.into(),
        artist: "Echo Quartet".into(),
        album: "Night Garden".into(),
        file_path: path.to_string_lossy().into(),
        ..Default::default()
    }
}

#[test]
fn cue_siblings_share_one_confirmation_but_provider_collisions_and_new_exclusions_are_preserved() {
    let d = tempdir().unwrap();
    let db = TwilightDb::open(&d.path().join("db.sqlite")).unwrap();
    let disc = d.path().join("disc.flac");
    let net = d.path().join("cloud");
    fs::write(&disc, b"untouched").unwrap();
    upsert_tracks(
        &db,
        &[
            input("cue-1", &disc, "local"),
            input("cue-2", &disc, "local"),
            input("ncm", &net, "ncm"),
        ],
    )
    .unwrap();
    db.write(|t|{t.execute_batch("INSERT INTO catalog_entities VALUES ('r','recording','A','B','source');INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES('remote-shared','remote-key','ncm','cue-1','r','{}','indexed'); INSERT INTO catalog_memberships VALUES('library','remote-shared');")?;Ok(())}).unwrap();
    let selection = ["cue-2", "ncm", "cue-1"].map(|id| get_track_by_id(&db, id).unwrap().unwrap());
    let plan = remove::capture(&db, &selection).unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].track_ids().count(), 2);
    assert_eq!(remove::exclude_batch(&db, &plan).unwrap(), vec![Ok(2)]);
    assert_eq!(fs::read(&disc).unwrap(), b"untouched");
    assert!(
        get_track_by_id(&db, "cue-1").unwrap().is_none()
            && get_track_by_id(&db, "cue-2").unwrap().is_none()
    );
    assert!(get_track_by_id(&db, "ncm").unwrap().is_some());
    assert_eq!(
        db.read(|c| Ok(c.query_row(
            "SELECT count(*) FROM catalog_memberships WHERE source_id='remote-shared'",
            [],
            |r| r.get::<_, i64>(0)
        )?))
        .unwrap(),
        1
    );
    let shown = list_exclusions(&db).unwrap();
    assert_eq!(shown[0].title, "cue-2");
    assert_eq!(shown[0].artist, "Echo Quartet");
    let other = d.path().join("new.wav").to_string_lossy().into_owned();
    twilight_db::music_preferences::exclusions::add_exclusion(&db, &other, "other").unwrap();
    assert_eq!(
        remove::clear_records(&db, &shown, &[shown[0].path.clone()]).unwrap(),
        1
    );
    assert!(list_exclusions(&db).unwrap()[0].path.ends_with("new.wav"));
}

#[test]
fn recovery_never_recycles_again_and_only_settles_the_original_missing_file() {
    let d = tempdir().unwrap();
    let db = TwilightDb::open(&d.path().join("db.sqlite")).unwrap();
    let a = d.path().join("a.flac");
    let b = d.path().join("b.flac");
    let c = d.path().join("c.flac");
    for path in [&a, &b, &c] {
        fs::write(path, b"fixture").unwrap();
    }
    upsert_tracks(
        &db,
        &[
            input("a", &a, "local"),
            input("b", &b, "local"),
            input("c", &c, "local"),
        ],
    )
    .unwrap();
    let selected = ["a", "b", "c"].map(|id| get_track_by_id(&db, id).unwrap().unwrap());
    let files = remove::capture(&db, &selected).unwrap();
    for f in &files {
        remove::claim(&db, f).unwrap();
    }
    // Model a lost database reply: only the first OS move completed. The second was never run.
    fs::rename(&a, d.path().join("simulated-receiver.bin")).unwrap();
    // A replaced row at the third path can never be authorized by the old claim.
    fs::rename(&c, d.path().join("previous.bin")).unwrap();
    db.write(|tx| {
        tx.execute("UPDATE tracks SET version=version+1 WHERE id='c'", [])?;
        Ok(())
    })
    .unwrap();
    drop(db);
    let reopened = TwilightDb::open(&d.path().join("db.sqlite")).unwrap();
    assert_eq!(remove::recover_claims(&reopened).unwrap(), 1);
    assert_eq!(remove::recover_claims(&reopened).unwrap(), 0);
    assert!(b.exists());
    assert!(get_track_by_id(&reopened, "a").unwrap().is_none());
    assert!(get_track_by_id(&reopened, "b").unwrap().is_some());
    assert!(get_track_by_id(&reopened, "c").unwrap().is_some());
    assert_eq!(list_exclusions(&reopened).unwrap().len(), 1);
}

#[test]
fn changes_after_confirmation_reject_the_whole_physical_file_before_the_os_callback() {
    let d = tempdir().unwrap();
    let db = TwilightDb::open_in_memory().unwrap();
    let path = d.path().join("shared.flac");
    fs::write(&path, b"audio").unwrap();
    upsert_tracks(
        &db,
        &[input("a", &path, "local"), input("b", &path, "local")],
    )
    .unwrap();
    let file = remove::capture(&db, &[get_track_by_id(&db, "a").unwrap().unwrap()])
        .unwrap()
        .pop()
        .unwrap();
    remove::claim(&db, &file).unwrap();
    db.write(|tx| {
        tx.execute("UPDATE tracks SET version=version+1 WHERE id='b'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(
        remove::recycle_claimed(&db, &file, |_| panic!("stale group reached OS"))
            .unwrap()
            .is_err()
    );
    assert!(
        get_track_by_id(&db, "a").unwrap().is_some()
            && get_track_by_id(&db, "b").unwrap().is_some()
    );
    assert_eq!(list_exclusions(&db).unwrap().len(), 0);
}
