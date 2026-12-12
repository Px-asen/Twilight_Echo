use twilight_db::{
    TwilightDb,
    collection_view::{self, Kind, Sort, State},
    library::{TrackInput, upsert_tracks},
};

fn seed(db: &TwilightDb) {
    let rows = [
        ("a1", "Album 2", "Mira / Nils", "Opening", "Jazz;Rock", 10),
        ("a2", "Album 2", "Mira", "Finale", "Classical", 90),
        ("b1", "Album 10", "Mira", "Opening", "Jazz", 30),
        ("c1", "Album 3", "Solo", "Other", "Jazz Fusion", 30),
        ("d1", "夜曲", "周杰伦", "夜的第七章", "华语/Pop", 5),
    ]
    .map(|(id, album, artist, title, genre, added)| TrackInput {
        id: id.into(),
        album: album.into(),
        album_id: Some(album.into()),
        artist: artist.into(),
        title: title.into(),
        genre: genre.into(),
        added_at: added,
        duration: 60.,
        file_path: format!("D:/Collection/{album}/{id}-needle.wav"),
        source: "local".into(),
        ..Default::default()
    });
    upsert_tracks(db, &rows).unwrap();
}
fn names(db: &TwilightDb, kind: Kind, state: State, search: &str) -> Vec<String> {
    collection_view::query(db, kind, &state, search, ";/")
        .unwrap()
        .items
        .into_iter()
        .map(|i| i.summary.name)
        .collect()
}
#[test]
fn collection_order_uses_latest_member_and_natural_name_ties() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    assert_eq!(
        names(&db, Kind::Albums, State::default(), "Album"),
        ["Album 2", "Album 3", "Album 10"]
    );
    assert_eq!(
        names(
            &db,
            Kind::Albums,
            State {
                sort: Sort::NameDesc,
                ..Default::default()
            },
            "Album"
        ),
        ["Album 10", "Album 3", "Album 2"]
    );
    assert_eq!(
        names(
            &db,
            Kind::Albums,
            State {
                sort: Sort::AddedNewest,
                ..Default::default()
            },
            "Album"
        ),
        ["Album 2", "Album 3", "Album 10"]
    );
    assert_eq!(
        names(
            &db,
            Kind::Albums,
            State {
                sort: Sort::AddedOldest,
                ..Default::default()
            },
            "Album"
        ),
        ["Album 3", "Album 10", "Album 2"]
    );
}
#[test]
fn genre_and_song_search_choose_whole_collections_and_separate_credits() {
    let db = TwilightDb::open_in_memory().unwrap();
    seed(&db);
    let state = State {
        genre: Some(" jAzZ ".into()),
        ..Default::default()
    };
    let s = collection_view::query(&db, Kind::Albums, &state, "Finale", ";/").unwrap();
    assert_eq!(s.items.len(), 1);
    assert_eq!(s.items[0].summary.name, "Album 2");
    assert_eq!(s.items[0].summary.track_count, 2);
    assert_eq!(s.items[0].added_at, 90);
    assert_eq!(
        names(&db, Kind::Albums, state.clone(), "needle"),
        ["Album 2", "Album 10"]
    );
    assert_eq!(names(&db, Kind::Artists, state, ""), ["Mira", "Nils"]);
    let unfiltered = State {
        genre: Some(" ".into()),
        ..Default::default()
    };
    let s = collection_view::query(&db, Kind::Artists, &unfiltered, "needle", ";/").unwrap();
    assert_eq!(s.items.len(), 4);
    let mira = s.items.iter().find(|i| i.summary.name == "Mira").unwrap();
    assert_eq!(mira.summary.track_count, 3);
    assert_eq!(mira.added_at, 90);
    assert_eq!(
        names(
            &db,
            Kind::Albums,
            State {
                genre: Some("Pop".into()),
                ..Default::default()
            },
            "yq"
        ),
        ["夜曲"]
    );
    assert!(
        names(
            &db,
            Kind::Albums,
            State {
                genre: Some("Fusion".into()),
                ..Default::default()
            },
            ""
        )
        .is_empty()
    );
}
#[test]
fn preferences_survive_reopen_without_changing_song_table_or_other_collection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    seed(&db);
    let album = State {
        sort: Sort::AddedOldest,
        genre: Some(" Jazz ".into()),
    };
    album.save(&db, Kind::Albums).unwrap();
    State {
        sort: Sort::NameDesc,
        genre: None,
    }
    .save(&db, Kind::Artists)
    .unwrap();
    assert_eq!(
        twilight_db::album_view::AlbumViewState::read_catalog(&db).unwrap(),
        twilight_db::album_view::AlbumViewState::catalog_default()
    );
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    let restored = State::read(&db, Kind::Albums).unwrap();
    assert_eq!(restored.genre.as_deref(), Some("Jazz"));
    assert_eq!(restored.sort, Sort::AddedOldest);
    assert_eq!(
        State::read(&db, Kind::Artists).unwrap().sort,
        Sort::NameDesc
    );
    assert_eq!(
        names(&db, Kind::Albums, restored, ""),
        ["Album 10", "Album 2"]
    );
    State::default().save(&db, Kind::Albums).unwrap();
    assert_eq!(
        State::read(&db, Kind::Artists).unwrap().sort,
        Sort::NameDesc
    );
}
#[test]
fn failed_preference_write_preserves_the_last_saved_query() {
    let db = TwilightDb::open_in_memory().unwrap();
    State {
        sort: Sort::NameDesc,
        genre: None,
    }
    .save(&db, Kind::Albums)
    .unwrap();
    db.write(|c|{c.execute_batch("CREATE TRIGGER reject_collection BEFORE UPDATE ON app_kv_domains BEGIN SELECT RAISE(ABORT,'disk error'); END")?;Ok(())}).unwrap();
    assert!(
        State {
            sort: Sort::AddedNewest,
            genre: Some("Jazz".into())
        }
        .save(&db, Kind::Albums)
        .is_err()
    );
    assert_eq!(
        State::read(&db, Kind::Albums).unwrap(),
        State {
            sort: Sort::NameDesc,
            genre: None
        }
    );
}
