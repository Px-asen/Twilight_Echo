use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    manual_members::Members,
    personal::get_playlist_items,
    playlist_batch::*,
    playlist_shelf::create_aggregate,
    playlist_view::{PlaylistSnapshot, open_playlist},
};

fn track(id: &str, source: &str) -> Value {
    json!({"id":id,"source":source,"title":"Coast","artist":"Meridian Ensemble","album":"Bay","duration":20,"filePath":if source=="local"{"C:/Music/coast.flac"}else{""},"fileName":"Coast.flac"})
}
fn view(db: &TwilightDb, id: &str) -> PlaylistSnapshot {
    open_playlist(db, id, &Default::default()).unwrap()
}
fn list(db: &TwilightDb, name: &str, rows: &[Value]) -> String {
    save(db, &Target::New(name.into()), rows, None, false)
        .unwrap()
        .0
}
#[test]
fn destination_identity_and_exact_membership() {
    let db = TwilightDb::open_in_memory().unwrap();
    let a = track("local:b", "local");
    let b = track("radio-test:a", "radio-test");
    let old = list(&db, "Night", &[a.clone(), b.clone(), b.clone()]);
    let other = create_aggregate(&db, "Night", None).unwrap();
    let rows = vec![a, b];
    assert_eq!(destinations(&db).unwrap().len(), 2);
    assert_eq!(overlap(&db, &rows).unwrap()[&old], 2);
    assert_eq!(
        save(&db, &Target::Existing(other.clone()), &rows, None, false)
            .unwrap()
            .1,
        2
    );
    assert_eq!(
        save(&db, &Target::Existing(other.clone()), &rows, None, false)
            .unwrap()
            .1,
        0
    );
    assert!(save(&db, &Target::New("Night".into()), &rows, None, false).is_err());
    assert_eq!(get_playlist_items(&db, &old).unwrap().len(), 2);
    assert_eq!(get_playlist_items(&db, &other).unwrap().len(), 2);
}
#[test]
fn grouping_is_a_reversible_view() {
    let db = TwilightDb::open_in_memory().unwrap();
    let rows = vec![
        track("radio-test:a", "radio-test"),
        track("local:b", "local"),
    ];
    let id = list(&db, "Night", &rows);
    let initial = view(&db, &id);
    set_grouped(&db, &initial, true).unwrap();
    let grouped = view(&db, &id);
    assert_eq!(grouped.aggregate.as_ref().unwrap().rows[0].members.len(), 2);
    set_grouped(&db, &grouped, false).unwrap();
    assert_eq!(view(&db, &id).entry_ids, initial.entry_ids);
    let legacy = create_aggregate(&db, "Day", None).unwrap();
    save(&db, &Target::Existing(legacy.clone()), &rows, None, false).unwrap();
    set_grouped(&db, &view(&db, &legacy), false).unwrap();
    let expanded = view(&db, &legacy);
    assert_eq!(expanded.entry_ids.len(), 2);
    assert!(Members::capture(&db, &expanded, 0, &[]).is_ok());
}
#[test]
fn move_rolls_back_and_preserves_occurrences() {
    let db = TwilightDb::open_in_memory().unwrap();
    let id = list(
        &db,
        "One",
        &[track("test:1", "test"), track("test:2", "test")],
    );
    let initial = view(&db, &id);
    let selected = Members::capture(&db, &initial, 1, &[]).unwrap();
    let rows = selected.snapshots().unwrap();
    for bad in [
        Target::Existing(id.clone()),
        Target::Existing("missing".into()),
    ] {
        assert!(save(&db, &bad, &rows, Some(&selected), true).is_err());
        assert_eq!(view(&db, &id).entry_ids, initial.entry_ids);
    }
    let dest = list(&db, "Two", &rows);
    assert_eq!(
        save(
            &db,
            &Target::Existing(dest.clone()),
            &rows,
            Some(&selected),
            true
        )
        .unwrap()
        .1,
        0
    );
    assert_eq!(view(&db, &id).entry_ids.as_ref(), &initial.entry_ids[..1]);
    assert_eq!(view(&db, &dest).entry_ids.len(), 1);
}
#[test]
fn cleanup_keeps_other_versions_and_refuses_stale_preview() {
    let db = TwilightDb::open_in_memory().unwrap();
    let id = list(
        &db,
        "One",
        &[track("test:1", "test"), track("test:2", "test")],
    );
    db.write(|tx|{
        tx.execute("INSERT INTO playlist_items(playlist_id,position,entry_id,track_id,source,portable_path,portable_path_rev,snapshot_json,added_at)
            SELECT playlist_id,2,'copy',track_id,source,portable_path,portable_path_rev,snapshot_json,added_at FROM playlist_items WHERE playlist_id=?1 AND position=0",[&id])?;
        Ok(())
    }).unwrap();
    let before = view(&db, &id);
    let dups = duplicates(&db, &before).unwrap();
    assert_eq!(dups.len(), 2);
    assert!(!dups[0].exact);
    assert!(dups[1].exact);
    let selected = ["copy".to_string()].into();
    clean(&db, &before, &selected).unwrap();
    assert!(clean(&db, &before, &selected).is_err());
    assert_eq!(view(&db, &id).entry_ids.as_ref(), &before.entry_ids[..2]);
}
