use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tempfile::tempdir;
use twilight_core::{
    LibraryScanner, ScanMode, ScanOptions,
    scanner::{SacdIsoProbe, SacdIsoSubTrack},
};
use twilight_db::{
    TwilightDb,
    library::{
        CueSheetInput, PhysicalFileInput, TrackInput, upsert_cue_sheets, upsert_physical_files,
        upsert_tracks,
    },
};

fn wav(path: &Path) {
    let data = 8000u32 * 2 * 6;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(8000u32.to_le_bytes());
    b.extend(16000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    b.resize(b.len() + data as usize, 0);
    fs::write(path, b).unwrap();
}
fn sheet(count: usize) -> String {
    let mut text = "TITLE \"Edition\"\nFILE \"Disc.wav\" WAVE\n".to_owned();
    for i in 0..count {
        text += &format!(" TRACK {:02} AUDIO\n TITLE \"Part {}\"\n", i + 1, i + 1);
        if i == 1 {
            text += " INDEX 00 00:00:60\n";
        }
        if i == 2 {
            text += " PREGAP 00:00:15\n";
        }
        text += &format!(" INDEX 01 00:{i:02}:00\n");
    }
    text
}
fn ids(db: &TwilightDb) -> Vec<String> {
    db.read(|c| {
        Ok(c.prepare("SELECT id FROM tracks ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    })
    .unwrap()
}
fn raw(db: &TwilightDb, id: &str) -> serde_json::Value {
    db.read(|c| {
        let payload: String = c.query_row(
            "SELECT source_payload_json FROM track_ext WHERE track_id=?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&payload)?)
    })
    .unwrap()
}
fn legacy_file(db: &TwilightDb, path: &Path) {
    upsert_physical_files(
        db,
        &[PhysicalFileInput {
            file_key: "old-file-key".into(),
            abs_path: path.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
}
fn track(id: &str, path: &Path, source: &str) -> TrackInput {
    TrackInput {
        id: id.into(),
        file_key: "old-file-key".into(),
        source: source.into(),
        file_path: path.to_string_lossy().into_owned(),
        title: "Same title".into(),
        artist: "Artist".into(),
        album: "Edition".into(),
        ..Default::default()
    }
}
fn options(root: &Path) -> ScanOptions {
    ScanOptions {
        roots: vec![root.to_owned()],
        mode: ScanMode::Incremental,
        ..Default::default()
    }
}
// One audio track with either an AAC-LC descriptor, an ALAC cookie, or a bare
// mp4a entry. The scanner needs the sample description, not decodable audio.
fn mp4_metadata_fixture(codec: &str) -> Vec<u8> {
    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let size = (8 + data.len()) as u32;
        [&size.to_be_bytes()[..], kind, data].concat()
    }
    let mut entry = vec![0u8; 28];
    entry[7] = 1;
    entry[17] = 2;
    entry[19] = 16;
    entry[24..26].copy_from_slice(&44_100u16.to_be_bytes());
    let kind = match codec {
        "ALAC" => {
            let mut cookie = [0u8; 28];
            cookie[9] = 24;
            cookie[13] = 2;
            cookie[24..28].copy_from_slice(&44_100u32.to_be_bytes());
            entry.extend(atom(b"alac", &cookie));
            b"alac"
        }
        "AAC" => {
            let mut esds = vec![0, 0, 0, 0, 3, 25, 0, 1, 0, 4, 17, 0x40, 0x15];
            esds.extend([0; 11]);
            esds.extend([5, 2, 0x12, 0x10, 6, 1, 2]);
            entry.extend(atom(b"esds", &esds));
            b"mp4a"
        }
        "unknown" => b"mp4a",
        _ => unreachable!(),
    };
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(atom(kind, &entry));
    let mut mdhd = vec![0; 12];
    mdhd.extend(44_100u32.to_be_bytes());
    mdhd.extend(88_200u32.to_be_bytes());
    mdhd.extend([0; 4]);
    let mut mdia = atom(b"mdhd", &mdhd);
    mdia.extend(atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun\0\0\0\0\0\0\0\0\0\0\0\0\0"));
    mdia.extend(atom(b"minf", &atom(b"stbl", &atom(b"stsd", &stsd))));
    let mut file = atom(b"ftyp", b"M4A \0\0\0\0M4A isom");
    file.extend(atom(b"moov", &atom(b"trak", &atom(b"mdia", &mdia))));
    file.extend(atom(b"mdat", &[0; 32]));
    file
}

#[test]
fn incremental_scan_repairs_m4a_codecs_once_without_changing_mp4() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("Music");
    fs::create_dir(&root).unwrap();
    for (name, codec) in [("a.M4A", "AAC"), ("b.m4a", "ALAC"), ("c.m4a", "unknown"), ("d.mp4", "unknown")] {
        fs::write(root.join(name), mp4_metadata_fixture(codec)).unwrap();
    }
    let db = TwilightDb::open(temp.path().join("db")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let options = options(&root);
    let initial = scanner.scan(&options).unwrap();
    assert!(initial.errors.is_empty(), "{:?}", initial.errors);
    let original_ids = ids(&db);
    assert_eq!(original_ids.len(), 4);
    db.write(|c| {
        c.execute("UPDATE tracks SET codec='mp4',is_favorite=1 WHERE file_name IN ('a.M4A','c.m4a')", [])?;
        Ok(())
    }).unwrap();
    let repaired = scanner.scan(&options).unwrap();
    assert!(repaired.errors.is_empty(), "{:?}", repaired.errors);
    assert_eq!(repaired.skipped_unchanged, 2);
    assert_eq!(ids(&db), original_ids);
    let saved: Vec<(String, bool, bool, i64, Option<i64>)> = db.read(|c| {
        Ok(c.prepare("SELECT codec,is_lossless,is_favorite,sample_rate,bits_per_sample FROM tracks ORDER BY file_name")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<Result<_, _>>()?)
    }).unwrap();
    assert_eq!(saved, vec![
        ("AAC".into(), false, true, 44_100, None),
        ("ALAC".into(), true, false, 44_100, Some(24)),
        ("M4A".into(), false, true, 44_100, None),
        ("MP4".into(), false, false, 44_100, None),
    ]);
    assert_eq!(scanner.scan(&options).unwrap().skipped_unchanged, 4);
}

// A Vorbis metadata fixture with a 44.1 kHz identification header and a final
// granule at 88,200 samples. The scanner reads the container without decoding it.
fn vorbis_metadata_fixture() -> Vec<u8> {
    fn page(flags: u8, granule: u64, seq: u32, packets: &[&[u8]]) -> Vec<u8> {
        let mut data = b"OggS\0".to_vec();
        data.push(flags);
        data.extend(granule.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend(seq.to_le_bytes());
        data.extend([0; 4]); // Ogg CRC field
        data.push(packets.len() as u8);
        data.extend(packets.iter().map(|packet| packet.len() as u8));
        packets.iter().for_each(|packet| data.extend_from_slice(packet));
        let mut crc = 0u32;
        for &b in &data {
            crc ^= u32::from(b) << 24;
            for _ in 0..8 {
                let polynomial = if crc & (1 << 31) != 0 { 0x04c11db7 } else { 0 };
                crc = (crc << 1) ^ polynomial;
            }
        }
        data[22..26].copy_from_slice(&crc.to_le_bytes());
        data
    }

    let mut header = b"\x01vorbis".to_vec();
    header.extend(0u32.to_le_bytes());
    header.push(1);
    header.extend(44_100u32.to_le_bytes());
    header.extend([0; 12]);
    header.extend([0xb8, 1]);
    let mut fixture = page(2, 0, 0, &[&header]);
    fixture.extend(page(0, 0, 1, &[b"\x03vorbis\0\0\0\0\0\0\0\0\x01", b"\x05vorbis"]));
    fixture.extend(page(4, 88_200, 2, &[b"\0"]));
    fixture
}

#[test]
fn incremental_scan_repairs_an_unchanged_ogg_row_with_zero_duration() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("Music");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("Recording.OGG"), vorbis_metadata_fixture()).unwrap();

    let db = TwilightDb::open(temp.path().join("db")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let options = options(&root);
    let initial = scanner.scan(&options).unwrap();
    assert!(initial.errors.is_empty(), "{:?}", initial.errors);
    let id = ids(&db).pop().unwrap();
    db.write(|conn| {
        conn.execute("UPDATE tracks SET duration=0,is_favorite=1 WHERE id=?1", [&id])?;
        Ok(())
    }).unwrap();

    let repaired = scanner.scan(&options).unwrap();
    assert!(repaired.errors.is_empty(), "{:?}", repaired.errors);
    assert_eq!(repaired.skipped_unchanged, 0);
    let saved: (f64, i64, bool) = db.read(|conn| {
        Ok(conn.query_row(
            "SELECT duration,sample_rate,is_favorite FROM tracks WHERE id=?1",
            [&id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?)
    }).unwrap();
    assert_eq!(saved, (2.0, 44_100, true));
    assert_eq!(scanner.scan(&options).unwrap().skipped_unchanged, 1);
}

#[test]
fn whole_file_keeps_the_migrated_row_and_does_not_adopt_another_provider() {
    let d = tempdir().unwrap();
    let root = d.path().join("Music");
    fs::create_dir(&root).unwrap();
    let f = root.join("Disc.wav");
    wav(&f);
    let db = TwilightDb::open(d.path().join("db")).unwrap();
    legacy_file(&db, &f);
    let mut local = track("migrated-recording", &f, "local");
    local.is_favorite = true;
    local.album_id = Some("source-album-key".into());
    upsert_tracks(&db, &[local, track("provider-track", &f, "ncm")]).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let s = scanner.scan(&options(&root)).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(ids(&db), ["migrated-recording", "provider-track"]);
    db.read(|c|{let v:(String,bool,String,String)=c.query_row("SELECT file_key,is_favorite,source,album_key FROM tracks WHERE id='migrated-recording'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;assert_eq!(v,("old-file-key".into(),true,"local".into(),"id:source-album-key".into()));
        assert_eq!(c.query_row("SELECT title FROM tracks WHERE id='provider-track'",[],|r|r.get::<_,String>(0))?,"Same title");Ok(())}).unwrap();
    assert_eq!(scanner.scan(&options(&root)).unwrap().skipped_unchanged, 1);
}
#[test]
fn sidecar_edits_keep_ids_audio_facts_and_measured_ranges_and_retire_only_vanished_segments() {
    let d = tempdir().unwrap();
    let root = d.path().join("Music");
    fs::create_dir(&root).unwrap();
    let f = root.join("Disc.wav");
    let cue = root.join("Disc.cue");
    wav(&f);
    fs::write(&cue, sheet(3)).unwrap();
    let db = TwilightDb::open(d.path().join("db")).unwrap();
    legacy_file(&db, &f);
    upsert_cue_sheets(
        &db,
        &[CueSheetInput {
            cue_key: "legacy-sheet-key".into(),
            audio_file_key: Some("old-file-key".into()),
            cue_path: cue.to_string_lossy().into_owned(),
            ..Default::default()
        }],
    )
    .unwrap();
    let mut t = track("original-second", &f, "local");
    t.cue_sheet_key = Some("legacy-sheet-key".into());
    t.cue_track_no = Some(2);
    t.track_number = Some(2);
    t.cue_start_sec = Some(1.);
    t.cue_end_sec = Some(2.);
    upsert_tracks(&db, &[t]).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let opts = options(&root);
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.tracks_upserted, 3);
    let originals = ids(&db);
    assert!(originals.iter().any(|s| s == "original-second"));
    let source = raw(&db, "original-second");
    assert_eq!(source["identityTags"]["scope"], "cue_track");
    assert_eq!(source["identityTags"]["title"]["origin"], "cue");
    let range = &source["cueRange"];
    assert_eq!(
        range
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "startSeconds",
            "endSeconds",
            "pregapSeconds",
            "virtualPregapSeconds",
            "sourcePregapSeconds"
        ]
    );
    assert!((range["sourcePregapSeconds"].as_f64().unwrap() - 0.2).abs() < 1e-8);
    assert_eq!(range["virtualPregapSeconds"], 0.);
    assert_eq!(range["endSeconds"], 2.);
    assert_eq!(scanner.scan(&opts).unwrap().skipped_unchanged, 1);
    fs::write(&cue, sheet(2)).unwrap();
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.tracks_removed, 1);
    assert_eq!(ids(&db).len(), 2);
    assert_eq!(raw(&db, "original-second")["cueRange"]["endSeconds"], 6.);
    let after = ids(&db);
    let facts:(i64,i64,String,String)=db.read(|c|Ok(c.query_row("SELECT sample_rate,bits_per_sample,file_key,cue_sheet_key FROM tracks WHERE id='original-second'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?)).unwrap();
    assert_eq!(
        facts,
        (8000, 16, "old-file-key".into(), "legacy-sheet-key".into())
    );
    fs::write(
        &cue,
        "FILE \"Disc.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 20:00:00\n",
    )
    .unwrap();
    let bad = scanner.scan(&opts).unwrap();
    assert!(!bad.errors.is_empty());
    assert_eq!(ids(&db), after);
    // The CUE now points elsewhere. A failed read there is not a valid replacement
    // for the still-readable previous backing and its original track IDs.
    let moved = root.join("Moved.wav");
    fs::write(&moved, b"invalid wave").unwrap();
    fs::write(&cue, sheet(1).replace("Disc.wav", "Moved.wav")).unwrap();
    let bad = scanner.scan(&opts).unwrap();
    assert!(!bad.errors.is_empty());
    assert_eq!(ids(&db), after);
    fs::remove_file(moved).unwrap();
    fs::write(&cue, sheet(1)).unwrap();
    fs::write(&f, b"unreadable audio").unwrap();
    let bad = scanner.scan(&opts).unwrap();
    assert!(!bad.errors.is_empty());
    assert_eq!(ids(&db), after);
    wav(&f);
    fs::remove_file(&cue).unwrap();
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.tracks_removed, 2);
    assert_eq!(ids(&db).len(), 1);
}
struct MultiArea(AtomicUsize);
impl SacdIsoProbe for MultiArea {
    fn probe_iso(&self, path: &Path) -> Vec<SacdIsoSubTrack> {
        ["stereo", "multi"]
            .into_iter()
            .take(self.0.load(Ordering::SeqCst))
            .map(|area| SacdIsoSubTrack {
                track_number: 1,
                disc_number: None,
                sub_track: format!("{area}:1"),
                source_uri: Some(format!("{}?area={area}&track=1", path.display())),
                title: "Same programme title".into(),
                artist: "Artist".into(),
                album: "Album".into(),
                album_artist: None,
                genre: None,
                year: None,
                duration_seconds: 3.,
                sample_rate: Some(2822400),
                bit_depth: Some(1),
                codec: "SACD ISO".into(),
            })
            .collect()
    }
}
#[test]
fn sacd_stereo_and_multichannel_track_one_retain_separate_migrated_ids() {
    let d = tempdir().unwrap();
    let root = d.path().join("Music");
    fs::create_dir(&root).unwrap();
    let f = root.join("Disc.iso");
    fs::write(&f, b"iso fixture").unwrap();
    let db = TwilightDb::open(d.path().join("db")).unwrap();
    legacy_file(&db, &f);
    let ts:Vec<_>=["stereo","multi"].into_iter().map(|area|{let mut t=track(area,&f,"local");t.track_number=Some(1);
        t.source_payload_json=Some(serde_json::json!({"subTrack":format!("{}?area={area}&track=1",f.display()),"__legacySynced":true}).to_string());t}).collect();
    upsert_tracks(&db, &ts).unwrap();
    let probe = Arc::new(MultiArea(AtomicUsize::new(2)));
    let scanner = LibraryScanner::new(db.clone()).with_sacd_probe(probe.clone());
    let opts = ScanOptions {
        mode: ScanMode::Full,
        ..options(&root)
    };
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(ids(&db), ["multi", "stereo"]);
    assert_eq!(
        raw(&db, "multi")["subTrack"],
        format!("{}?area=multi&track=1", f.display())
    );
    probe.0.store(0, Ordering::SeqCst);
    let s = scanner.scan(&opts).unwrap();
    assert!(!s.errors.is_empty());
    assert_eq!(ids(&db), ["multi", "stereo"]);
    probe.0.store(1, Ordering::SeqCst);
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.tracks_removed, 1);
    assert_eq!(ids(&db), ["stereo"]);
    assert_eq!(raw(&db, "stereo")["__legacySynced"], true);
}

/// Only STREAMINFO and the Vorbis comment block are needed for a metadata scan.
fn flac_with_cue(path: &Path, cue: &str) {
    flac_with_comments(path, &[format!("CUESHEET={cue}"), "ARTIST=Ensemble".to_string()]);
}

fn flac_with_comments(path: &Path, comments: &[String]) {
    let mut bytes = b"fLaC\0\0\0\x22".to_vec();
    bytes.extend([0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend(((8000_u64 << 44) | (15_u64 << 36) | 48000).to_be_bytes());
    bytes.extend([0; 16]);
    let mut block = 0u32.to_le_bytes().to_vec();
    block.extend((comments.len() as u32).to_le_bytes());
    for comment in comments {
        block.extend((comment.len() as u32).to_le_bytes());
        block.extend(comment.as_bytes());
    }
    bytes.push(0x84);
    bytes.extend(&(block.len() as u32).to_be_bytes()[1..]);
    bytes.extend(block);
    fs::write(path, bytes).unwrap();
}

#[test]
fn import_confirms_exact_recordings_and_populates_collection_artwork_automatically() {
    use std::{process::Command, time::Duration};
    use twilight_core::{TwilightRuntime, TwilightRuntimeConfig};
    use twilight_db::collection_view::Kind;
    if std::env::var_os("TWILIGHT_EXACT_IMPORT_CHILD").is_none() {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "import_confirms_exact_recordings_and_populates_collection_artwork_automatically", "--nocapture"])
            .env("TWILIGHT_EXACT_IMPORT_CHILD", "1")
            .env("TWILIGHT_METADATA_ENABLED", "1")
            .env("TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED", "0")
            .env("TWILIGHT_METADATA_NCM_LOCAL_FALLBACK", "1")
            .status().unwrap();
        assert!(status.success());
        return;
    }
    let temp = tempdir().unwrap();
    let root = temp.path().join("music");
    let owner = twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID;
    let plug = temp.path().join("bundled").join(owner);
    fs::create_dir_all(&plug).unwrap();
    fs::create_dir(&root).unwrap();
    flac_with_comments(&root.join("one.flac"), &[
        "TITLE=Duet".into(), "ARTIST=One".into(), "ARTIST=Two".into(), "ALBUM=Edition".into(),
    ]);
    // Synthetic native tag: recording 8888, album 55, one artist (44) with
    // punctuation in the name. The search fixture has no matching recording.
    flac_with_comments(&root.join("two.flac"), &[
        "TITLE=Orbit".into(), "ARTIST=25時、ナイトコードで。".into(), "ALBUM=North".into(),
        "COMMENT=163 key(Don't modify):L64FU3W4YxX3ZFTmbZ+8/S83JgiSmh+zzflZNSlkQ9r7xCsKh6qMe+4OrpUbKdnYd3SWQScEp8Vwd3CYLoZVokEkznWJXrhRFTXxF1WyACHhZrbDMfqUu26Zkw3DVMR//iUXO1Scem+9uzoVW7r87gKPbLIk1SHt6BoOwMTQYI7WtZm2/GmF4W1f7pt4EZU1".into(),
    ]);
    flac_with_comments(&root.join("three.flac"), &[
        "TITLE=Same".into(), "ARTIST=Twin".into(), "ALBUM=Double".into(),
    ]);
    fs::write(plug.join("plugin.json"), serde_json::json!({"id":owner,"name":"Offline import","version":"1.0.0","description":"test","author":"test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string()).unwrap();
    fs::write(plug.join("index.js"), r#"
    function detail(kind,id) {
        return {status:'ok', metadata:{schemaVersion:1,provider:'ncm',kind,id,
            name:({'11':'One','22':'Two','33':'Edition','44':'25時、ナイトコードで。','55':'North'})[id],texts:[],
            artwork:[{resource:'https://p3.music.126.net/photo/'+id+'.jpg',
                url:'https://music.163.com/#/'+(kind==='artist'?'artist':'album')+'?id='+id,
                revision:'',attribution:'Fixture',license:'',licenseUrl:''}]}}
    }
    module.exports={async activate(ctx){await ctx.twilight.mediaProviders.register({
        id:'ncm',name:'Offline',capabilities:['search'],
        async searchRecordingIdentities(q){
            if (q.startsWith('Same ')) return {total:null,items:[{id:'66',title:'Same',durationSeconds:6,
                artists:[{id:'77',name:'Twin'}],album:{id:'88',title:'Double'}}]}
            return {total:1,items:[{id:'42',title:'Duet',durationSeconds:6.1,
            artists:[{id:'11',name:'One'},{id:'22',name:'Two'}],album:{id:'33',title:'Edition'}}]}},
        async fetchArtistMetadata(id){return detail('artist',id)},
        async fetchAlbumMetadata(id){return detail('release',id)}
    })}}"#).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(temp.path().join("profile"), None);
    cfg.bundled_plugins_dir = Some(temp.path().join("bundled"));
    cfg.auto_activate_bundled_providers = true;
    tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build().unwrap().block_on(async {
        let rt = TwilightRuntime::bootstrap(cfg).await.unwrap();
        rt.set_plugin_enabled(owner, true).await.unwrap();
        rt.app().update_settings(|s| {
            s.music_identification.set_scope(false, true);
            s.music_identification.sources = vec!["platform.ncm".into()];
        }).unwrap();
        rt.app().scan_service().scan_roots(vec![root], ScanMode::Incremental).unwrap();
        let db = rt.app().db();
        let count = |sql: &str| db.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_,i64>(0))?)).unwrap();
        for _ in 0..200 {
            if count("SELECT count(*) FROM metadata_facts WHERE field='artwork'") == 5
                && count("SELECT count(*) FROM metadata_jobs WHERE state IN ('running','queued')") == 0 { break; }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let jobs: Vec<String> = db.read(|c| Ok(c.prepare("SELECT state||':'||coalesce(json_extract(payload,'$.errorCode'),'') FROM metadata_jobs")?
            .query_map([], |r| r.get(0))?.collect::<Result<_,_>>()?)).unwrap();
        assert_eq!(count("SELECT count(*) FROM catalog_sources WHERE json_extract(payload,'$.identityTags.ncm.recordingId')='8888' AND json_extract(payload,'$.identityTags.ncm.durationSeconds')=6.021"), 1);
        assert_eq!(count("SELECT count(*) FROM track_artist_credits WHERE artist_name='25時、ナイトコードで。'"), 1);
        assert_eq!(count("SELECT count(*) FROM metadata_identity_links WHERE state='confirmed' AND kind IN ('artist','release')"), 5, "{jobs:?}");
        assert_eq!(count("SELECT count(*) FROM metadata_facts WHERE field='artwork'"), 5, "{jobs:?}");
        assert_eq!(count("SELECT count(*) FROM metadata_identity_refs WHERE value IN ('77','88')"), 0);
        rt.sync_album_provider_contexts().await.unwrap();
        let browser = rt.app().album_browser();
        assert_eq!(browser.collection_artwork(Kind::Artists).unwrap().1.len(), 3);
        assert_eq!(browser.collection_artwork(Kind::Albums).unwrap().1.len(), 2);
        rt.shutdown_async().await.unwrap();
    });
}

#[test]
fn embedded_cue_exposes_a_full_range_and_removes_only_changed_container_segments() {
    let d = tempdir().unwrap();
    let root = d.path().join("Music");
    fs::create_dir(&root).unwrap();
    let path = root.join("Disc.flac");
    let third = sheet(3).replace("Disc.wav", "Disc.flac");
    flac_with_cue(&path, &third);
    // An invalid sibling is not a competing valid definition; preserve the embedded one.
    fs::write(
        root.join("OutOfRange.cue"),
        sheet(2)
            .replace("Disc.wav", "Disc.flac")
            .replace("00:01:00", "01:00:00"),
    )
    .unwrap();

    let db = TwilightDb::open(d.path().join("db")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let opts = options(&root);
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.tracks_upserted, 3);
    let third_id: String = db
        .read(|c| {
            Ok(
                c.query_row("SELECT id FROM tracks WHERE cue_track_no=3", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    let second_id: String = db
        .read(|c| {
            Ok(
                c.query_row("SELECT id FROM tracks WHERE cue_track_no=2", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    let initial = raw(&db, &third_id);
    assert_eq!(initial["cueSheetPath"], path.to_str().unwrap());
    assert_eq!(initial["cueRange"]["virtualPregapSeconds"], 0.2);
    assert_eq!(initial["cueRange"]["sourcePregapSeconds"], 0.);
    assert_eq!(initial["cueRange"]["endSeconds"], 6.);
    assert_eq!(scanner.scan(&opts).unwrap().skipped_unchanged, 1);
    flac_with_cue(&path, &sheet(2).replace("Disc.wav", "Disc.flac"));
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(s.tracks_removed, 1);
    assert!(!ids(&db).contains(&third_id));
    assert_eq!(raw(&db, &second_id)["cueRange"]["endSeconds"], 6.);
}

#[test]
fn competing_valid_siblings_keep_the_whole_file_then_resolve_only_the_unique_valid_sheet() {
    let d = tempdir().unwrap();
    let root = d.path().join("Music");
    fs::create_dir(&root).unwrap();
    let f = root.join("Disc.wav");
    let named = root.join("Disc.cue");
    let alternative = root.join("Other.cue");
    wav(&f);
    fs::write(&named, sheet(3)).unwrap();
    fs::write(&alternative, sheet(2)).unwrap();
    let db = TwilightDb::open(d.path().join("db")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let opts = options(&root);
    let shape = || {
        db.read(|c| {
            Ok(
                c.query_row("SELECT count(*),count(cue_track_no) FROM tracks", [], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
                })?,
            )
        })
        .unwrap()
    };
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(shape(), (1, 0));
    assert_eq!(s.cue_sheets_parsed, 0);
    assert_eq!(scanner.scan(&opts).unwrap().skipped_unchanged, 1);
    // Both files still exist, but the other sheet's INDEX 01 is outside this six-second WAV.
    fs::write(&alternative, sheet(2).replace("00:01:00", "00:12:00")).unwrap();
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(shape(), (3, 3));
    assert_eq!(s.tracks_removed, 1);
    let s = scanner.scan(&opts).unwrap();
    assert_eq!(s.skipped_unchanged, 1);
    // Reintroducing the competitor invalidates the now-ambiguous segmentation on unchanged audio.
    fs::write(&alternative, sheet(2).replace("00:00:60", "00:02:00")).unwrap();
    let invalid_index00 = scanner.scan(&opts).unwrap();
    assert_eq!(invalid_index00.skipped_unchanged, 1);
    assert_eq!(shape(), (3, 3));
    fs::write(&alternative, sheet(2)).unwrap();
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(shape(), (1, 0));
    assert_eq!(s.tracks_removed, 3);
    fs::remove_file(&named).unwrap();
    let s = scanner.scan(&opts).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(shape(), (2, 2));
}

#[test]
fn cue_cannot_partition_audio_in_a_different_directory() {
    let d = tempdir().unwrap();
    let root = d.path().join("Music");
    let sub = root.join("Sub");
    fs::create_dir_all(&sub).unwrap();
    wav(&root.join("Disc.wav"));
    wav(&sub.join("Disc.wav"));
    fs::write(
        root.join("parent.cue"),
        sheet(2).replace("Disc.wav", "Sub/Disc.wav"),
    )
    .unwrap();
    fs::write(
        sub.join("child.cue"),
        sheet(2).replace("Disc.wav", "../Disc.wav"),
    )
    .unwrap();
    let db = TwilightDb::open(d.path().join("db")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let opts = options(&root);
    let s = scanner.scan(&opts).unwrap();
    assert_eq!(s.cue_sheets_parsed, 0);
    assert_eq!(ids(&db).len(), 2);
    assert!(s.errors.iter().any(|e| e.contains("child.cue")));
    // An unrelated parent's file must not compete with the actual sibling sheet.
    fs::write(sub.join("Disc.cue"), sheet(3)).unwrap();
    let s = scanner.scan(&opts).unwrap();
    assert_eq!(s.cue_sheets_parsed, 1);
    assert_eq!(ids(&db).len(), 4);
    db.read(|c| {
        let segmented: Vec<String> = c
            .prepare("SELECT DISTINCT dir_path FROM tracks WHERE cue_track_no IS NOT NULL")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        assert_eq!(segmented.len(), 1);
        assert!(segmented[0].ends_with("/Sub"));
        Ok(())
    })
    .unwrap();
}


#[test]
fn incremental_scan_repairs_missing_evidence_and_replaces_stale_catalog_tags_once() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("music");
    fs::create_dir(&root).unwrap();
    flac_with_comments(&root.join("duet.flac"), &[
        "TITLE=Song".into(), "ARTIST=One".into(), "ARTIST=Two".into(),
        "ALBUM=Edition".into(), "TRACKNUMBER=3".into(),
    ]);
    let db = TwilightDb::open(temp.path().join("db")).unwrap();
    let scanner = LibraryScanner::new(db.clone());
    let opts = options(&root);
    assert_eq!(scanner.scan(&opts).unwrap().tracks_upserted, 1);
    let id = ids(&db).pop().unwrap();
    let tags = raw(&db, &id)["identityTags"].clone();
    assert_eq!(tags["artists"]["value"], serde_json::json!(["One", "Two"]));
    assert_eq!(tags["album"]["origin"], "audio_tag");
    assert_eq!(tags["durationSeconds"]["value"], 6.0);
    db.write(|c| {
        c.execute_batch("UPDATE track_ext SET source_payload_json=json_remove(source_payload_json,'$.identityTags');
          UPDATE catalog_sources SET payload=json_set(payload,'$.identityTags.title.value','Old');
          UPDATE metadata_identification_schedule SET dirty=0;")?;
        Ok(())
    }).unwrap();
    assert_eq!(scanner.scan(&opts).unwrap().tracks_upserted, 1);
    assert_eq!(ids(&db), [id]);
    db.read(|c| {
        let saved: String = c.query_row("SELECT json_extract(payload,'$.identityTags') FROM catalog_sources", [], |r| r.get(0))?;
        assert_eq!(serde_json::from_str::<serde_json::Value>(&saved)?, tags);
        let pending: i64 = c.query_row("SELECT count(*) FROM metadata_identification_schedule d JOIN catalog_entities e ON e.id=d.entity_id WHERE e.kind IN ('artist','release') AND d.dirty=1", [], |r| r.get(0))?;
        assert_eq!(pending, 3);
        Ok(())
    }).unwrap();
    assert_eq!(scanner.scan(&opts).unwrap().skipped_unchanged, 1);
}

/// Exercise real repeated Vorbis comments, not a flattened display fixture.
#[test]
fn scan_indexes_each_artist_and_keeps_duets_in_the_album_artists_collection() {
    use twilight_db::collection_search::{Kind, CollectionIndexCache};
    let temp = tempdir().unwrap();
    let root = temp.path().join("music");
    fs::create_dir(&root).unwrap();
    let raw = [
        ("solo","独唱",vec!["陶喆"]),
        ("duet","今天你要嫁给我",vec!["蔡依林，陶喆"]),
        ("bands","演出",vec!["AC/DC; Earth, Wind & Fire＆Guest"]),
        // A genuinely structured list outranks our text heuristic.
        ("structured","嘉宾",vec!["Tom & Jerry","Earth, Wind & Fire"]),
    ].map(|(id, title, artists)| {
        let mut tags=vec![format!("TITLE={title}"),"ALBUM=太美丽".into(),"ALBUMARTIST=陶喆".into()];
        tags.extend(artists.into_iter().map(|a|format!("ARTIST={a}")));
        let path=root.join(format!("{id}.flac")); flac_with_comments(&path,&tags);
        (path.clone(), fs::read(&path).unwrap())
    });
    let db=TwilightDb::open(temp.path().join("db")).unwrap();
    let scan=LibraryScanner::new(db.clone()).scan(&options(&root)).unwrap();
    assert!(scan.errors.is_empty(),"{:?}",scan.errors);
    assert_eq!(scan.tracks_upserted,4);
    let lookup=CollectionIndexCache::new(db.clone());
    let albums=lookup.catalog_page(Kind::Albums,0,20).unwrap();
    assert_eq!(albums.total,1);
    assert_eq!(albums.items[0].summary["artist"],"陶喆");
    assert_eq!(albums.items[0].members.len(),4);
    let artists=lookup.catalog_page(Kind::Artists,0,20).unwrap();
    let by_name=|name:&str| artists.items.iter().find(|a|a.summary["name"]==name)
        .unwrap_or_else(||panic!("No {name} in {:?}", artists.items)).members.clone();
    let duet=by_name("蔡依林").pop().unwrap();
    assert!(by_name("陶喆").contains(&duet));
    assert_eq!(by_name("陶喆").len(),2);
    assert_eq!(by_name("AC/DC").len(),1);
    assert_eq!(by_name("Tom & Jerry").len(),1);
    assert_eq!(by_name("Earth, Wind & Fire").len(),2);
    assert_eq!(artists.total,6);
    let track=twilight_db::library::get_track_by_id(&db,&duet).unwrap().unwrap();
    assert_eq!(track.artist,"蔡依林，陶喆");
    assert_eq!(track.local_artist_links.iter().map(|(_,n)|n.as_str()).collect::<Vec<_>>(),["蔡依林","陶喆"]);
    db.read(|c| {
        assert_eq!(c.query_row("SELECT count(DISTINCT release_id) FROM catalog_sources WHERE provider='local'",[],|r|r.get::<_,i64>(0))?,1);
        for (key,name) in &track.local_artist_links {
            let (artist,count):(String,i64)=c.query_row("SELECT name,track_count FROM artists WHERE artist_key=?1",[key],|r|Ok((r.get(0)?,r.get(1)?)))?;
            assert_eq!((&artist,count),(name,if name=="陶喆"{2}else{1}));
            // Same indexed member predicate as the artist profile song tab.
            let member:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM track_artist_credits WHERE track_id=?1 AND artist_key=?2)",[&duet,key],|r|r.get(0))?;
            assert!(member);
        }
        Ok(())
    }).unwrap();
    for (path,bytes) in raw { assert_eq!(fs::read(path).unwrap(),bytes); }
}
