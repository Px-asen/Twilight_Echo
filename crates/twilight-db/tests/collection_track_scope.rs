//! An entity table owns its order and only the revisions used to produce that order.
use std::sync::atomic::AtomicBool;
use twilight_db::{
    TwilightDb,
    album_view::{AlbumSort, AlbumViewState},
    browse_actions::AggregateTarget,
    library::{self, QueryFence, QueryWindowSnapshot, TrackInput},
    personal,
    queue::{self, QueueOrder, QueuePlayMode},
};

fn catalog() -> (TwilightDb, QueryWindowSnapshot) {
    let db = TwilightDb::open_in_memory().unwrap();
    let tracks = ["a", "b", "c"].map(|id| TrackInput {
        id: id.into(),
        title: "Same recording title".into(),
        album: "Scope".into(),
        artist: "Guest".into(),
        file_path: format!("D:/Scope/{id}.wav"),
        source: "local".into(),
        ..Default::default()
    });
    library::upsert_tracks(&db, &tracks).unwrap();
    let snapshot = library::query_window_snapshot(&db, &Default::default()).unwrap();
    (db, snapshot)
}

#[test]
fn selected_ordinal_survives_same_id_and_shuffle() {
    let (db, catalog) = catalog();
    let members = ["b", "a", "b"].map(str::to_string);
    let scope = library::collection_member_window(&db, &members, catalog.library_revision, "", None).unwrap();
    let fence = QueryFence {library_revision: catalog.library_revision, versions:Some(scope.versions), history_revision:None};
    let queue = queue::create_fenced_view_queue(
        &db, &scope.snapshot, &fence, Some(2), QueueOrder::Shuffle, QueuePlayMode::Shuffle,
        "library", &AtomicBool::new(false),
    ).unwrap();
    let rows = queue::read_queue_page(&db, &queue.id, 0, 20).unwrap().items;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].track_id, "b");
    assert_eq!(rows[0].original_position, 2, "selected the first equal ID instead of the displayed occurrence");
    assert_ne!(rows[0].entry_id, rows.iter().find(|r|r.original_position==0).unwrap().entry_id);
}

#[test]
fn stale_version_and_last_play_order_roll_back_without_restricting_plain_queries() {
    let (db, catalog) = catalog();
    let stop = AtomicBool::new(false);
    let members = ["a", "b", "c"].map(str::to_string);
    let versioned = library::collection_member_window(&db,&members,catalog.library_revision,"",None).unwrap();
    let version_fence=QueryFence{library_revision:catalog.library_revision,versions:Some(versioned.versions),history_revision:None};
    let by_history=library::catalog_table_window(&db,"",&AlbumViewState{sort_key:AlbumSort::LastPlayed,..Default::default()}).unwrap();
    let history_fence=QueryFence{library_revision:catalog.library_revision,versions:None,history_revision:by_history.history_revision};
    assert!(history_fence.history_revision.is_some());
    let queues=||db.read(|c|Ok(c.query_row("SELECT COUNT(*) FROM queues",[],|r|r.get::<_,i64>(0))?)).unwrap();
    let before=queues();
    let target=AggregateTarget::capture(&db,None,"Pending draft").unwrap();
    let track=library::get_track_by_id(&db,"a").unwrap().unwrap();
    personal::upsert_app_kv_domain(&db,"core:versions",1,"{}").unwrap();
    let create=|s:&QueryWindowSnapshot,f:&QueryFence|{
        queue::create_fenced_view_queue(&db,s,f,Some(0),QueueOrder::Original,QueuePlayMode::RepeatOne,"library",&stop)
    };
    assert!(create(&versioned.snapshot,&version_fence).is_err());
    assert!(target.append_library_query(&db,std::slice::from_ref(&track),&version_fence,&stop).is_err());
    db.write(|tx|{tx.execute(r#"INSERT INTO listening_track_stats(stat_key,last_played_at,source_ids_json,updated_at) VALUES('late',200,'[{"trackId":"c"}]',200)"#,[])?;Ok(())}).unwrap();
    assert!(create(&by_history.snapshot,&history_fence).is_err());
    assert!(target.append_library_query(&db,&[track],&history_fence,&stop).is_err());
    assert!(!personal::list_playlists(&db).unwrap().iter().any(|p|p.name=="Pending draft"));

    assert_eq!(queues(),before);
    let plain=create(&catalog,&QueryFence::library(catalog.library_revision)).unwrap();
    assert_eq!(plain.total,3);
    assert_eq!(plain.play_mode,Some(QueuePlayMode::RepeatOne));
}
