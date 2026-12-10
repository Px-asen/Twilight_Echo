//! Reopening an existing library must update browse indexes without rescanning or relinking personal data.
use rusqlite::params;
use serde_json::json;
use twilight_db::{
    TwilightDb,
    collection_search::{CollectionIndexCache, Kind},
    library::{self, TrackInput},
};

fn row(id: &str, artist: &str) -> TrackInput {
    TrackInput {
        id: id.into(),
        title: id.into(),
        source: "local".into(),
        artist: artist.into(),
        album: "太美丽".into(),
        album_artist: "陶喆".into(),
        file_path: format!("D:/Music/Album/{id}.flac"),
        ..Default::default()
    }
}

#[test]
fn reopens_split_solo_duet_and_keeps_source_ids_ratings_and_structured_credits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("library.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    let mut duet = row("duet", "蔡依林，陶喆");
    duet.rating_steps = Some(9);
    duet.is_favorite = true;
    let mut keyed = row("other-edition", "Coproducers");
    keyed.album_id = Some("202".into());
    keyed.source_payload_json = Some(json!({"albumId":202, "artists":[
        {"name":"A&B","id":"band-7"}, {"name":"Other","id":8}
    ]}).to_string());
    library::upsert_tracks(&db, &[row("solo","陶喆"),duet,keyed]).unwrap();
    twilight_db::local_catalog::backfill_batch(&db,50).unwrap();
    let source_key = json!(["album","local","dir:d:\\music\\album\u{1f}太美丽"]).to_string();
    db.write(|tx| {
        // Recreate the old release's already-referenced source key, plus the joined artist.
        tx.execute("UPDATE tracks SET album_key=?1 WHERE id='solo'",["dir:d:/Music/Album\u{1f}太美丽"])?;
        tx.execute("INSERT INTO catalog_entities VALUES('historical-release','release','太美丽','陶喆','source')",[])?;
        tx.execute("INSERT INTO catalog_entities VALUES('historical-project','album_project','太美丽','陶喆','manual')",[])?;
        tx.execute("INSERT INTO catalog_release_projects VALUES('historical-release','historical-project')",[])?;
        tx.execute("INSERT INTO catalog_aliases VALUES('source.release',?1,'historical-release')",[&source_key])?;
        tx.execute("UPDATE catalog_sources SET album_key=?1,release_id='historical-release' WHERE track_id='solo'",[&source_key])?;
        tx.execute("DELETE FROM track_artist_credits WHERE track_id IN ('duet','other-edition')",[])?;
        tx.execute("INSERT INTO track_artist_credits VALUES('duet',0,'artist:蔡依林陶喆','蔡依林，陶喆','primary')",[])?;
        tx.execute("INSERT INTO track_artist_credits VALUES('other-edition',0,'artist:coproducers','Coproducers','primary')",[])?;
        tx.execute("INSERT INTO track_artist_credits VALUES('duet',7,'artist:作词人','作词人','lyricist')",[])?;
        tx.execute("DELETE FROM browse_revisions WHERE scope='native.localArtistIndex.v2'",[])?;
        Ok(())
    }).unwrap();
    library::rebuild_all_collections(&db).unwrap();
    drop(db);

    let db = TwilightDb::open(&path).unwrap();
    let duet = library::get_track_by_id(&db,"duet").unwrap().unwrap();
    assert!(duet.is_favorite);
    assert_eq!(duet.rating_steps,Some(9));
    assert_eq!(duet.local_artist_links,vec![
        ("artist:蔡依林".into(),"蔡依林".into()),("artist:陶喆".into(),"陶喆".into())]);
    let solo=library::get_track_by_id(&db,"solo").unwrap().unwrap();
    assert_eq!(solo.album_key,duet.album_key);
    let cache=CollectionIndexCache::new(db.clone());
    assert_eq!(cache.catalog_page(Kind::Albums,0,100).unwrap().total,2);
    assert_eq!(cache.resolve_album_link(&solo.album_key).unwrap().1.members.len(),2);
    assert_eq!(cache.resolve_album_link("id:202").unwrap().1.members,["other-edition"]);
    db.read(|c| {
        assert_eq!(c.query_row("SELECT count(*) FROM artists WHERE name='蔡依林，陶喆'",[],|r|r.get::<_,i64>(0))?,0);
        assert_eq!(c.query_row("SELECT track_count FROM artists WHERE name='陶喆'",[],|r|r.get::<_,i64>(0))?,2);
        assert_eq!(c.query_row("SELECT count(*) FROM track_artist_credits WHERE track_id='duet' AND ord=7 AND role='lyricist'",[],|r|r.get::<_,i64>(0))?,1);
        assert!(c.query_row("SELECT EXISTS(SELECT 1 FROM catalog_sources s JOIN catalog_release_projects p ON p.release_id=s.release_id WHERE s.track_id='solo' AND s.album_key=? AND s.release_id='historical-release' AND p.project_id='historical-project')",params![source_key],|r|r.get::<_,bool>(0))?);
        let raw:String=c.query_row("SELECT payload FROM catalog_sources WHERE track_id='other-edition'",[],|r|r.get(0))?;
        let artists=&serde_json::from_str::<serde_json::Value>(&raw)?["artists"];
        assert_eq!(artists,&json!([{"name":"A&B","id":"band-7"},{"name":"Other","id":8}]));
        Ok(())
    }).unwrap();
    let revision=library::get_browse_revision(&db,"library").unwrap();
    drop(cache);
    drop(db);
    let again=TwilightDb::open(path).unwrap();
    assert_eq!(library::get_browse_revision(&again,"library").unwrap(),revision);
}

#[test]
fn provider_upserts_keep_structured_band_and_use_legacy_fallback_only_without_credits() {
    let db = TwilightDb::open_in_memory().unwrap();
    let mut band = TrackInput {
        id: "ncm:42".into(),
        source: "ncm".into(),
        artist: "A&B".into(),
        source_payload_json: Some(json!({"artists": [{"name": "A&B", "id": 73}]}).to_string()),
        ..Default::default()
    };
    let unstructured = TrackInput {
        id: "ncm:43".into(),
        source: "ncm".into(),
        artist: "AC/DC / Alias&Partner".into(),
        ..Default::default()
    };
    library::upsert_tracks(&db, &[band.clone(), unstructured, row("local-duet", "A&B")]).unwrap();
    let indexed = |id: &str| {
        db.read(|conn| {
            let mut stmt = conn.prepare(
                "SELECT artist_name FROM track_artist_credits WHERE track_id=? AND role='primary' ORDER BY ord",
            )?;
            Ok(stmt.query_map([id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
        }).unwrap()
    };
    assert_eq!(indexed("ncm:42"), ["A&B"]);
    assert_eq!(indexed("ncm:43"), ["AC/DC", "Alias&Partner"]);
    assert_eq!(indexed("local-duet"), ["A", "B"]);

    // An update without a replacement sidecar keeps the provider's authoritative credit and ID.
    band.artist = "A & B".into();
    band.source_payload_json = None;
    library::upsert_tracks(&db, &[band]).unwrap();
    assert_eq!(indexed("ncm:42"), ["A&B"]);
    let stored_id: i64 = db.read(|conn| Ok(conn.query_row(
        "SELECT json_extract(source_payload_json,'$.artists[0].id') FROM track_ext WHERE track_id='ncm:42'",
        [], |r| r.get(0),
    )?)).unwrap();
    assert_eq!(stored_id, 73);
    let artists = CollectionIndexCache::new(db).catalog_page(Kind::Artists, 0, 50).unwrap();
    let members = |name: &str| &artists.items.iter().find(|item| item.summary["name"] == name).unwrap().members;
    assert_eq!(members("A&B").as_slice(), ["ncm:42"]);
    assert_eq!(members("Alias&Partner").as_slice(), ["ncm:43"]);
    assert_eq!(members("A").as_slice(), ["local-duet"]);
}
