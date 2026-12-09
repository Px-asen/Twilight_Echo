use rusty_leveldb::{DB, Options};
use std::{collections::BTreeMap, fs, path::Path};
use twilight_db::{
    TwilightDb,
    collection_view::{Kind, Sort, State},
    legacy_local_storage, sync_from_legacy_userdata,
};

const NAME: &str = "twilight-echo:library-collection-view:v1";
#[test]
fn playlist_preferences_import_after_collection_receipt_preserves_native_and_other_views() {
    use twilight_db::album_view::{AlbumSort, AlbumViewState};
    let dir = tempfile::tempdir().unwrap();
    seed(
        dir.path(),
        "file://",
        r#"{"albums":{"sort":"name-desc"}}"#,
        true,
        false,
    );
    let native = TwilightDb::open_in_memory().unwrap();
    assert_eq!(
        legacy_local_storage::import(&native, dir.path())
            .unwrap()
            .imported,
        1
    );
    let mut storage = DB::open(
        dir.path().join("Local Storage/leveldb"),
        Options {
            create_if_missing: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut key = b"_file://\0".to_vec();
    key.extend(string("twilight-echo:library-view-preferences:v2", false));
    storage.put(&key,&string(r#"{"playlists:playlist:Mix":{"sortKey":"artist","sortDirection":"desc","filters":{"lossless":true,"sampleRate":48000}},"playlists:playlist:Native":{"sortKey":"title"},"recent:":{"sortKey":"duration"}}"#,true)).unwrap();
    storage.flush().unwrap();
    drop(storage);
    let mut state = AlbumViewState::playlist_default();
    state.sort_key = AlbumSort::Album;
    state.save_playlist(&native, "Native").unwrap();
    let before = bytes(dir.path());
    let report = legacy_local_storage::import(&native, dir.path()).unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(report.retained_native, 1);
    let mixed = AlbumViewState::read_playlist(&native, "Mix").unwrap();
    assert_eq!(mixed.sort_key, AlbumSort::Artist);
    assert_eq!(mixed.filters.sample_rate, Some(48000));
    assert!(mixed.filters.lossless);
    assert_eq!(
        AlbumViewState::read_playlist(&native, "Native").unwrap(),
        state
    );
    assert_eq!(bytes(dir.path()), before);
    assert_eq!(
        legacy_local_storage::import(&native, dir.path())
            .unwrap()
            .imported,
        0
    );
}
fn string(value: &str, utf16: bool) -> Vec<u8> {
    if utf16 {
        std::iter::once(0)
            .chain(value.encode_utf16().flat_map(u16::to_le_bytes))
            .collect()
    } else {
        std::iter::once(1).chain(value.bytes()).collect()
    }
}
fn seed(root: &Path, origin: &str, payload: &str, utf16: bool, compressed: bool) {
    let folder = root.join("Local Storage/leveldb");
    fs::create_dir_all(&folder).unwrap();
    let mut db = DB::open(
        &folder,
        Options {
            compressor: u8::from(compressed),
            write_buffer_size: 1024,
            ..Default::default()
        },
    )
    .unwrap();
    db.put(b"VERSION", b"1").unwrap();
    let mut key = format!("_{origin}\0").into_bytes();
    key.extend(string(NAME, false));
    db.put(&key, &string(payload, utf16)).unwrap();
    // Force ordinary compressed SST data as well as a WAL record.
    if compressed {
        for i in 0..150 {
            db.put(format!("_ignored\0{i:04}").as_bytes(), &vec![b'x'; 256])
                .unwrap();
        }
    }
    db.flush().unwrap();
}
fn bytes(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(root.join("Local Storage/leveldb"))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().to_string_lossy().into_owned(),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn chromium_utf16_snapshot_import_is_read_only_idempotent_and_preserves_native_edits() {
    let dir = tempfile::tempdir().unwrap();
    seed(
        dir.path(),
        "file://",
        r#"{"albums":{"sort":"added-newest","genre":" 华语 "},"artists":{"sort":"name-desc","genre":"Jazz"}}"#,
        true,
        true,
    );
    let before = bytes(dir.path());
    let db = TwilightDb::open_in_memory().unwrap();
    let first = sync_from_legacy_userdata(&db, Some(dir.path())).unwrap();
    assert_eq!(first.browser_preferences.imported, 2);
    assert_eq!(first.browser_preferences.error, None);
    assert_eq!(
        State::read(&db, Kind::Albums).unwrap(),
        State {
            sort: Sort::AddedNewest,
            genre: Some("华语".into())
        }
    );
    assert_eq!(
        State::read(&db, Kind::Artists).unwrap().sort,
        Sort::NameDesc
    );
    assert_eq!(bytes(dir.path()), before);
    State {
        sort: Sort::AddedOldest,
        genre: None,
    }
    .save(&db, Kind::Albums)
    .unwrap();
    let second = sync_from_legacy_userdata(&db, Some(dir.path())).unwrap();
    assert_eq!(second.browser_preferences.imported, 0);
    assert_eq!(
        State::read(&db, Kind::Albums).unwrap().sort,
        Sort::AddedOldest
    );
    assert_eq!(bytes(dir.path()), before);
}

#[test]
fn latin1_import_retains_preexisting_native_state_and_normalizes_like_source() {
    let dir = tempfile::tempdir().unwrap();
    seed(
        dir.path(),
        "file://",
        r#"{"albums":{"sort":"name-desc","genre":"Rock"},"artists":{"sort":"invalid","genre":"  Jazz  "}}"#,
        false,
        false,
    );
    let db = TwilightDb::open_in_memory().unwrap();
    State::default().save(&db, Kind::Albums).unwrap();
    let report = legacy_local_storage::import(&db, dir.path()).unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(report.retained_native, 1);
    assert_eq!(State::read(&db, Kind::Albums).unwrap(), State::default());
    assert_eq!(
        State::read(&db, Kind::Artists).unwrap(),
        State {
            sort: Sort::NameAsc,
            genre: Some("Jazz".into())
        }
    );
}

#[test]
fn other_origins_and_corrupt_optional_preferences_do_not_block_other_domains() {
    let unrelated = tempfile::tempdir().unwrap();
    seed(
        unrelated.path(),
        "https://untrusted.example",
        r#"{"albums":{"sort":"name-desc"}}"#,
        false,
        false,
    );
    let db = TwilightDb::open_in_memory().unwrap();
    assert_eq!(
        legacy_local_storage::import(&db, unrelated.path())
            .unwrap()
            .imported,
        0
    );
    let broken = tempfile::tempdir().unwrap();
    seed(broken.path(), "file://", "not JSON", false, false);
    let report = sync_from_legacy_userdata(&db, Some(broken.path())).unwrap();
    assert!(report.browser_preferences.error.unwrap().contains("JSON"));
    assert_eq!(State::read(&db, Kind::Albums).unwrap(), State::default());
    // A repaired source can be retried because an unsuccessful import writes no receipt.
    seed(
        broken.path(),
        "file://",
        r#"{"albums":{"sort":"name-desc"}}"#,
        false,
        false,
    );
    assert_eq!(
        legacy_local_storage::import(&db, broken.path())
            .unwrap()
            .imported,
        1
    );
}

#[test]
fn unreadable_storage_is_reported_without_modifying_source() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Local Storage/leveldb");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("CURRENT"), b"MANIFEST-999999\n").unwrap();
    let before = bytes(dir.path());
    let db = TwilightDb::open_in_memory().unwrap();
    let report = sync_from_legacy_userdata(&db, Some(dir.path())).unwrap();
    assert!(report.browser_preferences.error.is_some());
    assert_eq!(report.browser_preferences.imported, 0);
    assert_eq!(bytes(dir.path()), before);
}
