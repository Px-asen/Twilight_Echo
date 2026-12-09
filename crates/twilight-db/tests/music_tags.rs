use rusqlite::params;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use twilight_db::{
    TwilightDb,
    library::{TrackInput, upsert_tracks},
    music_tags::{self as tags, Mutation as M, Query},
    playlist_migration::source_key,
};

fn fixture(db: &TwilightDb) {
    db.write(|tx|{
  for(id,kind,identity) in [("r1","recording","source"),("r2","recording","source"),("a","release","source"),("b","release","source"),("project","album_project","source"),("manual","release","manual"),("person","artist","source"),("work","work","source")] {
   tx.execute("INSERT INTO catalog_entities VALUES(?1,?2,'Same','Echo',?3)",params![id,kind,identity])?;
  }
  for(id,release,recording) in [("one","a","r1"),("two","a","r2"),("three","b","r2")]{
   let track=json!({"id":id,"source":"local","filePath":format!("D:/tags/{id}.wav"),"duration":4});
   tx.execute("INSERT INTO catalog_sources VALUES(?1,?2,'local',?1,?3,?4,'album',?5,'indexed')",params![id,source_key(&track)?,recording,release,track.to_string()])?;
   tx.execute("INSERT INTO catalog_memberships VALUES('local',?)",[id])?;
  }
  tx.execute_batch("INSERT INTO music_exploration_sets VALUES('set','work','manual','credits',1,0,'manual');
  INSERT INTO music_exploration_relations VALUES('credit','set','work','r1','credit',0,'{}');")?;Ok(())}).unwrap();
    upsert_tracks(
        db,
        &["one", "two", "three"].map(|i| TrackInput {
            id: i.into(),
            source: "local".into(),
            file_path: format!("D:/tags/{i}.wav"),
            title: i.into(),
            duration: 4.,
            ..Default::default()
        }),
    )
    .unwrap();
}
fn create(db: &TwilightDb, name: &str) -> tags::Tag {
    tags::apply(
        db,
        "a",
        &M::Create {
            name: name.into(),
            tags_revision: tags::current_token(db).unwrap().tags_revision,
        },
    )
    .unwrap()
    .unwrap()
}
fn member(db: &TwilightDb, t: &tags::Tag, entity: &str, present: bool) -> tags::Tag {
    tags::apply(
        db,
        entity,
        &M::Member {
            id: t.id.clone(),
            members_revision: t.members_revision,
            present,
        },
    )
    .unwrap()
    .unwrap()
}

#[test]
fn displayed_album_must_still_contain_the_physical_release() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open(dir.path().join("rebound.sqlite")).unwrap();
    fixture(&db);
    let members = vec!["one".into(), "two".into()];
    let library = tags::current_token(&db).unwrap().content_revision;
    let read = |release, revision| {
        tags::snapshot_for_album(&db, release, &Query::default(), None, &members, revision)
    };
    assert!(read("a", library).is_ok());
    assert!(matches!(
        read("b", library),
        Err(twilight_db::DbError::AlbumReleaseChanged)
    ));
    assert!(matches!(
        read("a", library - 1),
        Err(twilight_db::DbError::AlbumReleaseChanged)
    ));
    db.write(|tx| {
        tx.execute(
            "UPDATE catalog_sources SET release_id='b' WHERE release_id='a'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(tags::snapshot(&db, "a", &Query::default(), None).is_ok());
    assert!(matches!(
        read("a", library),
        Err(twilight_db::DbError::AlbumReleaseChanged)
    ));
    assert!(read("b", library).is_ok());
}

#[test]
fn exact_anchor_names_independent_receipts_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tags.sqlite");
    let db = TwilightDb::open(&file).unwrap();
    fixture(&db);
    let t = create(&db, "  ＮIGHT\u{3000} 星  ");
    assert_eq!(t.name, "NIGHT 星");
    assert_eq!(t.member_count, 0);
    assert!(
        tags::apply(
            &db,
            "a",
            &M::Create {
                name: "night 星".into(),
                tags_revision: tags::current_token(&db).unwrap().tags_revision
            }
        )
        .is_err()
    );
    assert!(tags::name_value(&"😀".repeat(41)).is_err());
    assert!(tags::name_value("\u{feff} ").is_err());
    assert_eq!(tags::name_value("A\u{85}B").unwrap().1, "a\u{85}b");
    for wrong in ["project", "manual", "missing"] {
        assert!(
            tags::apply(
                &db,
                wrong,
                &M::Member {
                    id: t.id.clone(),
                    members_revision: t.members_revision,
                    present: true
                }
            )
            .is_err()
        );
    }
    let updated = member(&db, &t, "a", true);
    let token = tags::current_token(&db).unwrap();
    assert_eq!(member(&db, &updated, "a", true), updated);
    assert_eq!(tags::current_token(&db).unwrap(), token);
    // A membership change does not invalidate a name edit based on the same name revision.
    let renamed = tags::apply(
        &db,
        "a",
        &M::Rename {
            id: t.id.clone(),
            name: "Evening".into(),
            name_revision: t.name_revision,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(updated.members_revision, renamed.members_revision);
    assert!(renamed.name_revision > t.name_revision);
    assert!(
        tags::apply(
            &db,
            "a",
            &M::Delete {
                id: t.id.clone(),
                name_revision: t.name_revision,
                members_revision: updated.members_revision
            }
        )
        .is_err()
    );
    assert!(
        tags::apply(
            &db,
            "a",
            &M::Member {
                id: t.id.clone(),
                members_revision: t.members_revision,
                present: false
            }
        )
        .is_err()
    );
    let q = Query {
        list: Some(0),
        selected: Some(t.id.clone()),
        ..Default::default()
    };
    assert!(tags::snapshot(&db, "a", &q, Some(&token)).is_err());
    drop(db);
    let db = TwilightDb::open(file).unwrap();
    let detail = tags::snapshot(&db, "a", &q, None).unwrap();
    assert_eq!(
        detail.assigned.items.as_slice(),
        std::slice::from_ref(&renamed)
    );
    assert!(
        tags::snapshot(&db, "b", &q, None)
            .unwrap()
            .assigned
            .items
            .is_empty()
    );
    let d = detail.selected.unwrap();
    assert_eq!(d.members.items[0].source_count, 2);
    assert_eq!(d.recordings.total, 2);
    db.write(|tx| {
        tx.execute("DELETE FROM catalog_memberships WHERE owner='local'", [])?;
        Ok(())
    })
    .unwrap();
    let d = tags::snapshot(&db, "a", &q, None)
        .unwrap()
        .selected
        .unwrap();
    assert_eq!(d.members.total, 1);
    assert_eq!(d.members.items[0].source_count, 0);
    assert_eq!(d.recordings.total, 0);
    tags::apply(
        &db,
        "a",
        &M::Delete {
            id: t.id,
            name_revision: renamed.name_revision,
            members_revision: renamed.members_revision,
        },
    )
    .unwrap();
    assert_eq!(
        tags::snapshot(&db, "a", &Query::default(), None)
            .unwrap()
            .assigned
            .total,
        0
    );
    assert!(
        twilight_db::library::get_track_by_id(&db, "one")
            .unwrap()
            .is_some()
    );
}

#[test]
fn dedup_tokens_private_playback_participation_and_queue_rollback() {
    let db = TwilightDb::open_in_memory().unwrap();
    fixture(&db);
    let t = create(&db, "all");
    let t = member(&db, &t, "work", true);
    let q = Query {
        selected: Some(t.id.clone()),
        ..Default::default()
    };
    let work = tags::snapshot(&db, "a", &q, None)
        .unwrap()
        .selected
        .unwrap();
    assert_eq!(work.recordings.total, 0);
    assert_eq!(work.members.items[0].source_count, 1);
    db.write(|tx| {
        tx.execute_batch(
            "UPDATE music_exploration_relations SET payload='{\"sourceProvider\":\"account\"}'",
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        tags::snapshot(&db, "a", &q, None)
            .unwrap()
            .selected
            .unwrap()
            .members
            .items[0]
            .source_count,
        0
    );
    let t = member(&db, &t, "a", true);
    let _ = member(&db, &t, "r1", true);
    let first = tags::snapshot(&db, "a", &q, None).unwrap();
    assert_eq!(first.selected.as_ref().unwrap().recordings.total, 2);
    db.write(|tx|{tx.execute_batch("INSERT INTO identity_targets VALUES('linked','mb','recording','ext','Same');INSERT INTO metadata_identity_links VALUES('l1','r1','recording',1,'linked','confirmed'),('l2','r2','recording',1,'linked','confirmed');
 INSERT INTO catalog_state VALUES('membership_added:two','12');")?;Ok(())}).unwrap();
    assert!(tags::snapshot(&db, "a", &q, Some(&first.token)).is_err());
    let second = tags::snapshot(&db, "a", &q, None).unwrap();
    let rows = second.selected.unwrap().recordings.items;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source_count, 2);
    assert_eq!(rows[0].source_id, "two");
    let cancel = AtomicBool::new(false);
    let (plan, index) =
        tags::playback_plan(&db, &t.id, &second.token, Some("two"), &cancel).unwrap();
    assert_eq!(index, 0);
    assert_eq!(plan[0].1["id"], "two");
    assert!(plan[0].1["filePath"].is_string());
    assert!(
        serde_json::to_value(&rows[0])
            .unwrap()
            .get("filePath")
            .is_none()
    );
    let item = twilight_db::queue::QueueInsertItem {
        track_id: "two".into(),
        snapshot_json: None,
    };
    cancel.store(true, Ordering::Release);
    assert!(tags::create_queue(&db, &t.id, &second.token, &[item], 0, &cancel).is_err());
    assert_eq!(
        db.read(|c| Ok(c.query_row("SELECT count(*) FROM queues", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        0
    );
    db.write(|tx| {
        tx.execute_batch("INSERT INTO catalog_pending VALUES('two');")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        tags::snapshot(&db, "a", &q, None)
            .unwrap()
            .selected
            .unwrap()
            .recordings
            .items[0]
            .source_id,
        "one"
    );
}

#[test]
fn full_paging_and_rollbacks_cover_all_dirty_receipts() {
    let db = TwilightDb::open_in_memory().unwrap();
    fixture(&db);
    for i in 0..17 {
        let t = create(&db, &format!("test{i:02}"));
        member(&db, &t, "a", true);
    }
    let p = tags::snapshot(
        &db,
        "a",
        &Query {
            list: Some(12),
            assigned: 12,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!((p.assigned.total, p.assigned.items.len()), (17, 5));
    assert_eq!(p.assigned, p.list.unwrap());
    let t = &p.assigned.items[0];
    db.write(|tx|{tx.execute_batch("CREATE TRIGGER injected_failure BEFORE INSERT ON personal_tag_history BEGIN SELECT RAISE(ABORT,'unavailable'); END;")?;Ok(())}).unwrap();
    assert!(
        tags::apply(
            &db,
            "a",
            &M::Member {
                id: t.id.clone(),
                members_revision: t.members_revision,
                present: false
            }
        )
        .is_err()
    );
    let after = tags::snapshot(
        &db,
        "a",
        &Query {
            assigned: 12,
            ..Default::default()
        },
        Some(&p.token),
    )
    .unwrap();
    assert_eq!(p.assigned, after.assigned);
}

#[test]
fn incomplete_tag_schema_is_rejected_instead_of_granting_unfenced_writes() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("incomplete.sqlite");
    let db = TwilightDb::open(&file).unwrap();
    db.write(|t| {
        t.execute("DROP TRIGGER tags_renamed", [])?;
        Ok(())
    })
    .unwrap();
    drop(db);
    assert!(
        TwilightDb::open(file)
            .err()
            .unwrap()
            .to_string()
            .contains("标签数据库结构不完整")
    );
}
