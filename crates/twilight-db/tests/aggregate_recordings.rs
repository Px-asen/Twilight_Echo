use serde_json::json;
use std::sync::atomic::AtomicBool;
use twilight_db::{
    TwilightDb,
    aggregate_view::{AggregateEdit as Edit, edit},
    browse_actions::AggregateTarget,
    personal::{get_playlist_items, list_playlists},
    playlist_view::open_playlist,
};
#[test]
fn grouping_hiding_pinning_and_removing_are_recording_scoped() {
    let db = TwilightDb::open_in_memory().unwrap();
    let cancel = AtomicBool::new(false);
    let track = |id: &str, source: &str, title: &str| json!({"id":id,"source":source,"title":title,"artist":"Meridian Ensemble","album":"Bay","duration":20,"filePath":if source=="local"{"C:/Music/coast.flac"}else{""},"fileName":"Coast.flac"});
    let row = AggregateTarget::capture(&db, None, "  Bay Editions  ").unwrap();
    let (id, added) = row
        .append(
            &db,
            [
                track("radio-test:a", "radio-test", "Coast"),
                track("local:b", "local", "Coast"),
                track("radio-test:c", "radio-test", "Return"),
            ]
            .into_iter()
            .map(Ok),
            &cancel,
        )
        .unwrap();
    assert_eq!(added, 3);
    let read = || open_playlist(&db, &id, &Default::default()).unwrap();
    let first = read();
    let g = first.aggregate.as_ref().unwrap();
    assert_eq!(first.entry_ids.len(), 2);
    assert_eq!(g.rows[0].selected_source, "local");
    assert_eq!(g.rows[0].members.len(), 2);
    assert_eq!(g.counts["radio-test"], 2);
    edit(
        &db,
        &first,
        Edit::Choose {
            index: 0,
            source: "radio-test".into(),
        },
    )
    .unwrap();
    assert!(edit(&db, &first, Edit::TogglePin).is_err());
    let chosen = read();
    assert!(chosen.aggregate.as_ref().unwrap().rows[0].pinned);
    assert_eq!(
        chosen.aggregate.as_ref().unwrap().rows[0].selected_source,
        "radio-test"
    );
    edit(&db, &chosen, Edit::ToggleSource("radio-test".into())).unwrap();
    let hidden = read();
    assert_eq!(hidden.entry_ids.len(), 1);
    assert_eq!(
        hidden.aggregate.as_ref().unwrap().rows[0].selected_source,
        "local"
    );
    edit(&db, &hidden, Edit::ToggleSource("radio-test".into())).unwrap();
    let restored = read();
    assert_eq!(
        restored.aggregate.as_ref().unwrap().rows[0].selected_source,
        "radio-test"
    );
    edit(&db, &restored, Edit::RemoveRecording(0)).unwrap();
    let kept = get_playlist_items(&db, &id).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].track_id, "radio-test:c");
    assert_eq!(kept[0].position, 0);
    let snap = read();
    assert!(
        edit(&db, &snap, Edit::ToggleSource("radio-test".into()))
            .unwrap_err()
            .to_string()
            .contains("至少要保留一个显示的音源")
    );
    assert_eq!(read().entry_ids.len(), 1);
    edit(&db, &snap, Edit::TogglePin).unwrap();
    let record = list_playlists(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap();
    assert!(
        serde_json::from_str::<serde_json::Value>(&record.metadata_json).unwrap()["pinnedAt"]
            .is_string()
    );
}
