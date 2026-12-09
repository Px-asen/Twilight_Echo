use twilight_core::{
    recording_editor::{RecordingEdit as E, RecordingEditor},
    twilight_db::{TwilightDb, music_ratings::recording_detail},
};
fn seed(db: &TwilightDb) {
    db.write(|tx| {
        for (i,provider,track) in (0..7).map(|n|(n,"ncm","collision")).chain([(7,"qq","collision"),(8,"ncm","else")]) {
            let r=format!("record-{i}"); let src=format!("source-{i}");
            tx.execute("INSERT INTO catalog_entities VALUES(?1,'recording','Same name','Quartet','source')",[&r])?;
            tx.execute("INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES(?1,?1,?2,?3,?4,'{}','indexed')",[&src,provider,track,&r])?;
            tx.execute("INSERT INTO catalog_memberships VALUES('saved',?1)",[&src])?;
        } Ok(())
    }).unwrap();
}
#[test]
fn explicit_provider_membership_draft_history_and_conflicts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("recordings.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    seed(&db);
    let mut e = RecordingEditor::open(&db, "ncm", "collision");
    assert_eq!(e.selection.total, 7);
    assert_eq!(e.selection.items.len(), 6);
    assert!(!e.ready());
    assert!(!e.apply(&db, E::Set(Some(7)), 1));
    e.apply(&db, E::Targets(6), 1);
    assert!(!e.ready());
    e.apply(&db, E::Select("record-6".into()), 1);
    assert!(e.ready());
    e.apply(&db, E::Draft(7), 1);
    assert_eq!(e.saved(), None);
    assert!(e.apply(&db, E::Save, 2));
    assert_eq!(e.saved(), Some(7));
    e.apply(&db, E::Draft(4), 3);
    e.apply(&db, E::Discard, 3);
    assert_eq!(e.saved(), Some(7));
    let mut other = e.clone();
    assert!(other.apply(&db, E::Set(Some(2)), 4));
    assert!(!e.apply(&db, E::Set(Some(8)), 5));
    assert!(e.error.is_some());
    assert_eq!(e.draft, Some(8));
    e.apply(&db, E::Refresh, 6);
    assert_eq!(e.saved(), Some(2));
    assert_eq!(e.draft, Some(8));
    assert!(e.apply(&db, E::Save, 6));
    for s in 1..7 {
        assert!(e.apply(&db, E::Set(Some(s)), 10 + s as i64));
    }
    assert!(e.apply(&db, E::Set(None), 20));
    e.apply(&db, E::History(Some(0)), 21);
    let h = e.history.as_ref().unwrap();
    assert_eq!((h.total, h.items.len(), h.items[0].steps), (10, 6, None));
    e.apply(&db, E::History(Some(6)), 21);
    assert_eq!(e.history.as_ref().unwrap().items.len(), 4);
    assert!(recording_detail(&db, "record-0").unwrap().value.is_none());
    assert!(
        RecordingEditor::open(&db, "qq", "collision")
            .saved()
            .is_none()
    );
    assert!(!RecordingEditor::open(&db, "local", "collision").ready());
    db.write(|tx| {
        tx.execute(
            "DELETE FROM catalog_memberships WHERE source_id='source-6'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(!e.apply(&db, E::Set(Some(10)), 22));
    assert!(e.error.is_some());
    e.apply(&db, E::Refresh, 23);
    assert!(!e.ready());
    assert_eq!(e.draft, None);
    drop(db);
    let db = TwilightDb::open(path).unwrap();
    assert_eq!(
        recording_detail(&db, "record-6")
            .unwrap()
            .value
            .unwrap()
            .steps,
        None
    );
    assert_eq!(
        twilight_core::twilight_db::music_ratings::recording_history(&db, "record-6", None, 6, 6)
            .unwrap()
            .items
            .len(),
        4
    );
}

#[test]
fn confirmed_recording_identity_is_shared_without_losing_the_shown_edit_receipt() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    let mut local = RecordingEditor::open(&db, "ncm", "else");
    local.apply(&db, E::Draft(9), 1);
    db.write(|tx|{
        tx.execute_batch("INSERT INTO identity_targets VALUES('id-shared','mb','recording','mb7','Nocturne');
            INSERT INTO metadata_identity_links VALUES('link-a','record-8','recording',1,'id-shared','confirmed'),('link-b','record-7','recording',1,'id-shared','confirmed');")?;
        Ok(())
    }).unwrap();
    assert!(!local.apply(&db, E::Save, 2));
    local.apply(&db, E::Refresh, 3);
    assert_eq!(local.selection.detail.as_ref().unwrap().scope, "identity");
    assert_eq!(local.draft, Some(9));
    assert!(local.apply(&db, E::Save, 4));
    let mut paired = RecordingEditor::open(&db, "qq", "collision");
    assert_eq!(paired.saved(), Some(9));
    assert!(paired.apply(&db, E::Set(None), 5));
    assert_eq!(RecordingEditor::open(&db, "ncm", "else").saved(), None);
}
