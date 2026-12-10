use rusqlite::{Connection, params};
use serde_json::json;
use twilight_db::{TwilightDb, library::get_track_by_id, sync_from_legacy_userdata};

#[test]
fn modern_track_fields_and_file_identity_survive_import_and_old_projection_repair() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let sql = Connection::open(source.path().join("music-library.sqlite")).unwrap();
    sql.execute_batch("CREATE TABLE files(file_key TEXT PRIMARY KEY,file_path TEXT,identity TEXT,audio_metadata TEXT); CREATE TABLE tracks(seq INTEGER PRIMARY KEY,id TEXT,file_key TEXT,version INTEGER,payload TEXT);").unwrap();
    let exact_identity=json!({"filePath":"D:/Music/disc.flac","size":123456,"mtimeMs":1790000000123.591_f64,"metadataVersion":2}).to_string();
    sql.execute(
        "INSERT INTO files VALUES('file','D:/Music/disc.flac',?1,NULL)",
        [&exact_identity],
    )
    .unwrap();
    sql.execute_batch(
        "CREATE TABLE cue_definitions(cue_key TEXT PRIMARY KEY, audio_key TEXT,definition TEXT);",
    )
    .unwrap();
    sql.execute("INSERT INTO cue_definitions VALUES('d:/music/disc.cue','file',?1)",[json!({"parserVersion":1,"identity":{"filePath":"D:/Music/disc.cue","size":512,"mtimeMs":1790000000456i64},"audioPath":"D:/Music/disc.flac","definition":{"encoding":"gb18030","fileName":"disc.flac","tracks":[{"number":1},{"number":2}]}}).to_string()]).unwrap();
    for (index, id) in [(1, "untouched"), (2, "edited")] {
        sql.execute("INSERT INTO tracks VALUES(?1,?2,'file',4,?3)",params![index,id,json!({"id":id,"title":"原名称","artist":"原艺术家","source":"local","filePath":"D:/Music/disc.flac","duration":2.5,"format":"flac","bitDepth":24,"sampleRate":44100,"cueRange":{"startSeconds":1.25,"endSeconds":3.75,"pregapSeconds":0.},"cueSheetPath":"D:\\Music\\disc.cue","trackNumber":index,"replayGainTrackGainDb":-4.0}).to_string()]).unwrap();
    }
    let path = target.path().join("twilight.sqlite");
    let db = TwilightDb::open(&path).unwrap();
    assert_eq!(
        sync_from_legacy_userdata(&db, Some(source.path()))
            .unwrap()
            .tracks_synced,
        2
    );
    let current = get_track_by_id(&db, "untouched").unwrap().unwrap();
    assert_eq!(current.codec, "flac");
    assert_eq!(current.bits_per_sample, Some(24));
    assert!(current.is_lossless && current.is_hi_res);
    assert_eq!(current.cue_start_sec, Some(1.25));
    assert_eq!(current.cue_end_sec, Some(3.75));
    assert_eq!(current.cue_sheet_key.as_deref(), Some("d:/music/disc.cue"));
    assert_eq!(current.cue_track_no, Some(1));
    db.read(|conn| {
        let identity: (i64, i64) = conn.query_row(
            "SELECT size,mtime_ms FROM physical_files WHERE file_key='file'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(identity, (123456, 1790000000123i64));
        assert_eq!(
            conn.query_row(
                "SELECT source_identity_json FROM physical_files WHERE file_key='file'",
                [],
                |r| r.get::<_, String>(0)
            )?,
            exact_identity
        );
        let cue: (String, i64, i64, String) = conn.query_row(
            "SELECT cue_path,cue_mtime_ms,track_count,encoding FROM cue_sheets",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        assert_eq!(
            cue,
            (
                "d:/Music/disc.cue".into(),
                1790000000456,
                2,
                "gb18030".into()
            )
        );
        Ok(())
    })
    .unwrap();
    // Simulate an older import with unchanged source versions/watermarks, then newer local edits.
    db.write(|tx| {
        tx.execute_batch("UPDATE track_ext SET source_payload_json=json_remove(source_payload_json,'$.__legacyAudioProjection'); UPDATE tracks SET codec='',bits_per_sample=NULL,is_lossless=0,is_hi_res=0,cue_start_sec=NULL,cue_end_sec=NULL; UPDATE tracks SET title='我的名称',codec='user-codec',bits_per_sample=32,cue_start_sec=2.0,cue_end_sec=3.0 WHERE id='edited'; UPDATE legacy_sync_watermarks SET watermark_text=substr(watermark_text,9) WHERE domain='legacy_library'; UPDATE physical_files SET size=0,mtime_ms=0;")?;
        Ok(())
    }).unwrap();
    drop(db);
    let db = TwilightDb::open(&path).unwrap();
    let report = sync_from_legacy_userdata(&db, Some(source.path())).unwrap();
    assert_eq!(
        report.tracks_synced, 0,
        "source version is unchanged; repair stored projection only"
    );
    let fixed = get_track_by_id(&db, "untouched").unwrap().unwrap();
    assert_eq!(fixed.codec, "flac");
    assert_eq!(fixed.bits_per_sample, Some(24));
    assert!(fixed.is_lossless && fixed.is_hi_res);
    assert_eq!(fixed.cue_start_sec, Some(1.25));
    db.read(|conn| {
        assert_eq!(
            conn.query_row(
                "SELECT size FROM physical_files WHERE file_key='file'",
                [],
                |r| r.get::<_, i64>(0)
            )?,
            123456
        );
        Ok(())
    })
    .unwrap();
    let edited = get_track_by_id(&db, "edited").unwrap().unwrap();
    assert_eq!(edited.title, "我的名称");
    assert_eq!(edited.codec, "user-codec");
    assert_eq!(edited.bits_per_sample, Some(32));
    assert_eq!(edited.cue_start_sec, Some(2.));
    assert_eq!(edited.cue_end_sec, Some(3.));
    sync_from_legacy_userdata(&db, Some(source.path())).unwrap();
    assert_eq!(get_track_by_id(&db, "edited").unwrap().unwrap(), edited);
}
