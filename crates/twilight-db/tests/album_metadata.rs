use rusqlite::params;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use twilight_db::{
    TwilightDb,
    album_browse::{
        Browser,
        metadata::{Edit, calendar_date, date_label},
    },
};

fn library() -> TwilightDb {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|c|{c.execute_batch("
        INSERT INTO catalog_entities VALUES('a','release','Album','A','source'),('b','release','Album','B','source'),
        ('pr','album_project','Album','A','source'),('tr','recording','Song','A','source');
        INSERT INTO catalog_release_projects VALUES('a','pr');
        INSERT INTO identity_targets VALUES('external','internal','release','r','A'),('project','internal','album_project','p','Album');
        INSERT INTO metadata_identity_links VALUES('al','a','release',3,'external','confirmed'),('pl','pr','album_project',2,'project','confirmed');
        INSERT INTO catalog_sources VALUES('sample','sample','local','not-indexed','tr','a','a','{}','unknown');
        INSERT INTO catalog_memberships VALUES('test','sample');
    ")?;Ok(())}).unwrap();
    db
}
fn add(
    db: &TwilightDb,
    target: &str,
    p: &str,
    field: &str,
    lang: &str,
    v: &str,
    restricted: Option<(&str, &str, Value)>,
) {
    let mut payload = json!({"field":field,"language":lang,"value":v,"attribution":{"provider":p,"attribution":"Source credit","license":"CC0","revision":"1"}});
    if let Some((source, ctx, usage)) = restricted {
        payload["sourceProvider"] = json!(source);
        payload["providerContext"] = json!(ctx);
        payload["usage"] = usage;
    }
    db.write(|c| {
        c.execute(
            "INSERT INTO metadata_facts VALUES(?,?,?,?,?)",
            params![target, p, field, lang, payload.to_string()],
        )?;
        Ok(())
    })
    .unwrap()
}
#[test]
fn language_field_preference_project_fallback_and_revision_checked_overrides() {
    let db = library();
    let b = Browser::new(db.clone());
    add(
        &db,
        "project",
        "wikipedia",
        "introduction",
        "en",
        "Project text",
        None,
    );
    let token = || b.browse("a", 0, 1, None).unwrap().token;
    let read = |id: &str, lang: &str| b.metadata("a", id, lang, &token()).unwrap();
    let write = |e| {
        b.change_metadata("a", "a", &token(), read("a", "en").revision, &e)
            .unwrap()
    };
    let first = read("a", "en");
    assert!(first.project_prose);
    assert_eq!(first.introduction.unwrap().value, "Project text");
    add(
        &db,
        "external",
        "discogs",
        "description",
        "zh-CN",
        "简体描述",
        None,
    );
    add(
        &db,
        "external",
        "wikipedia",
        "introduction",
        "en-GB",
        "English introduction",
        None,
    );
    add(
        &db,
        "external",
        "wikipedia",
        "introduction",
        "zh-TW",
        "繁體介紹",
        None,
    );
    assert_eq!(
        read("a", "zh-Hans").introduction.unwrap().value,
        "繁體介紹",
        "introduction precedes description; reporting language is retained"
    );
    let seen = read("a", "en");
    assert_eq!(seen.revision, 3);
    assert_eq!(seen.introduction.unwrap().language, "en-GB");
    let old = token();
    write(Edit::Provider(Some("discogs".into())));
    let missing = read("a", "en");
    assert!(!missing.preferred_available);
    assert_eq!(missing.introduction.unwrap().value, "English introduction");
    assert_eq!(read("a", "zh-Hans").introduction.unwrap().value, "简体描述");
    assert!(b.change_metadata("a", "a", &old, 3, &Edit::Reset).is_err());
    assert!(
        b.change_metadata("a", "a", &token(), 3, &Edit::Reset)
            .is_err()
    );
    assert!(
        b.change_metadata("a", "b", &token(), 0, &Edit::Reset)
            .is_err()
    );
    let limit = "🌕".repeat(10000);
    write(Edit::Value {
        value: limit.clone(),
        language: "zh-Hant".into(),
    });
    let current = read("a", "en");
    assert_eq!(current.revision, 5);
    assert_eq!(current.introduction.unwrap().value, limit);
    assert!(
        b.change_metadata(
            "a",
            "a",
            &token(),
            5,
            &Edit::Value {
                value: format!("{limit}!"),
                language: "en".into()
            }
        )
        .is_err()
    );
    assert_eq!(read("a", "en").revision, 5);
    write(Edit::Clear {
        language: "en".into(),
    });
    let cleared = read("a", "en");
    assert_eq!(cleared.hint, "已隐藏介绍");
    assert!(cleared.introduction.is_none() && !cleared.project_prose);
    write(Edit::Reset);
    assert_eq!(
        read("a", "en").introduction.unwrap().value,
        "English introduction"
    );
    assert_eq!(read("pr", "en").revision, 2);
}
#[test]
fn only_matching_grants_reach_prose_and_date_projection_including_public_ncm_v2() {
    let db = library();
    let b = Browser::new(db.clone());
    let exp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 30000;
    let usage =
        json!({"cache":true,"display":true,"crossSource":true,"export":false,"expiresAt":exp});
    let config = json!([
        "public-metadata-v2",
        json!(["com.twilightecho.provider.ncm", "4", "old"]).to_string()
    ])
    .to_string();
    let ctx = |configuration: &str, grant: &Value| {
        json!([
            configuration,
            true,
            ["other", "fetchAlbumMetadata"],
            grant,
            null,
            "ncm-exact-link-v1"
        ])
        .to_string()
    };
    let saved = ctx(&config, &usage);
    let current = ctx("public-ncm-metadata-v3", &usage);
    add(
        &db,
        "external",
        "platform.ncm",
        "introduction",
        "en",
        "Cookie-free text",
        Some(("ncm", &saved, usage.clone())),
    );
    add(
        &db,
        "external",
        "platform.other",
        "introduction",
        "en",
        "Private account note",
        Some(("other", "private:one", usage.clone())),
    );
    add(
        &db,
        "external",
        "platform.other",
        "releaseDate",
        "und",
        "2024-02-29T23:45:10.4+08:00",
        Some(("other", "private:one", usage.clone())),
    );
    let token = || b.browse("a", 0, 1, None).unwrap().token;
    let a = ["a".into()];
    let read = || b.metadata("a", "a", "en", &token()).unwrap();
    assert!(read().introduction.is_none());
    b.set_provider_contexts(BTreeMap::from([
        ("ncm".into(), current.clone()),
        ("other".into(), "private:two".into()),
    ]));
    assert_eq!(read().introduction.unwrap().value, "Cookie-free text");
    assert_eq!(token().expires_at, Some(exp));
    b.set_provider_contexts(BTreeMap::from([
        ("ncm".into(), current),
        ("other".into(), "private:one".into()),
    ]));
    assert_eq!(
        read().introduction.unwrap().value,
        "Private account note",
        "NCM is last choice locally unless explicitly preferred"
    );
    assert_eq!(
        b.collection_date(&a, &token()).unwrap().unwrap().value,
        "2024-02-29"
    );
    assert!(
        b.collection_date(&["a".into(), "b".into()], &token())
            .unwrap()
            .is_none()
    );
    let old = token();
    b.set_provider_contexts(BTreeMap::from([(
        "ncm".into(),
        ctx(
            "public-ncm-metadata-v3",
            &json!({"display":true,"cache":true,"crossSource":false,"export":false}),
        ),
    )]));
    assert!(b.metadata("a", "a", "en", &old).is_err());
    assert!(read().facts.is_empty());
    assert!(
        !serde_json::to_string(&read())
            .unwrap()
            .contains("private:one")
    );
}
#[test]
fn imported_manual_clear_is_local_and_distinct_from_conflicting_text() {
    let db = library();
    let b = Browser::new(db.clone());
    add(
        &db,
        "external",
        "wikipedia",
        "introduction",
        "en",
        "Automatic",
        None,
    );
    db.write(|c|{c.execute_batch("INSERT INTO metadata_legacy_documents VALUES('p','published',1,1,1,0,'{}',0);
       INSERT INTO metadata_legacy_albums VALUES('p','x','{\"description\":\"Historical\"}','bound');
       INSERT INTO metadata_legacy_bindings VALUES('p','x','a','{}');
       INSERT INTO metadata_legacy_provenance VALUES('p','x',-1,'description','\"Historical\"','manual','{}');")?;Ok(())}).unwrap();
    let read = || {
        b.metadata("a", "a", "en", &b.browse("a", 0, 1, None).unwrap().token)
            .unwrap()
    };
    assert_eq!(read().introduction.unwrap().origin, "imported");
    db.write(|c|{c.execute_batch("UPDATE metadata_legacy_albums SET payload='{\"description\":\"\"}',disposition='conflict';UPDATE metadata_legacy_provenance SET value='\"\"';")?;Ok(())}).unwrap();
    let d = read();
    assert!(d.introduction.is_none());
    assert!(d.hint.contains("冲突"));
    for bad in [
        "0000",
        "2023-02-29",
        "2024-00",
        "2024-11/21",
        "2024-02-29T24:30",
        "2024-02T12:00",
        "2024-02-29T12:92",
        "2024/02/29Z",
    ] {
        assert!(calendar_date(bad).is_none(), "{bad}");
    }
    assert_eq!(date_label("2024/02/29").unwrap(), "2024年2月29日");
    assert_eq!(date_label("1999-10").unwrap(), "1999年10月");
    assert_eq!(date_label("2010").unwrap(), "2010年");
}

#[test]
fn one_display_album_can_have_multiple_metadata_subjects_or_one_manual_album_version() {
    use twilight_db::{
        library::{TrackInput, upsert_tracks},
        version_rules::{Operation, Scope},
        version_store as versions,
    };
    let db = library();
    let ids = vec!["not-indexed".to_string(), "other-id".into()];
    let rows = ids
        .iter()
        .enumerate()
        .map(|(n, id)| TrackInput {
            id: id.clone(),
            source: "local".into(),
            file_path: format!("D:/notes/disc{n}/a.flac"),
            title: "Song".into(),
            album: "Album".into(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(&db, &rows).unwrap();
    db.write(|c|{c.execute_batch("DELETE FROM catalog_pending;INSERT INTO catalog_sources VALUES('other-sample','other','local','other-id','tr','b','b','{}','indexed');
       INSERT INTO catalog_memberships VALUES('music','other-sample');")?;Ok(())}).unwrap();
    let b = Browser::new(db.clone());
    let (t, p) = b.subjects(&ids, false, 0, None).unwrap();
    assert_eq!(p.total, 2);
    assert!(p.select(None).is_none());
    assert_eq!(p.select(Some("a")).unwrap().id, "a");
    assert_eq!(p.projects, 1);
    assert_eq!(p.date_ids.len(), 2);
    assert!(b.observe_display(&t).is_ok());
    let change = versions::preview(
        &versions::read(&db).unwrap(),
        Scope::Albums,
        Operation::Sources,
        &["a".into(), "b".into()],
        "Manual release",
    )
    .unwrap();
    versions::confirm(&db, &change).unwrap();
    assert!(b.observe_display(&t).is_err());
    let (t, p) = b.subjects(&ids, false, 0, None).unwrap();
    let m = p.select(None).unwrap();
    assert_ne!(m.id, "a");
    assert_ne!(m.id, "b");
    assert_eq!(m.count, 2);
    let d = b.metadata(&m.id, &m.id, "en", &t).unwrap();
    b.change_metadata(
        &m.id,
        &m.id,
        &t,
        d.revision,
        &Edit::Value {
            value: "Manual version note".into(),
            language: "en".into(),
        },
    )
    .unwrap();
    let t = b.subjects(&ids, false, 0, None).unwrap().0;
    assert_eq!(
        b.metadata(&m.id, &m.id, "en", &t)
            .unwrap()
            .introduction
            .unwrap()
            .value,
        "Manual version note"
    );
    assert!(b.metadata("a", "a", "en", &t).unwrap().manual.is_none());
}

#[test]
fn artwork_has_its_own_bytes_clear_marker_and_receipt() {
    use twilight_db::personal_artwork::{ArtworkEdit::*, Bitmap};
    let db = library();
    let b = Browser::new(db.clone());
    let token = || b.browse("a", 0, 1, None).unwrap().token;
    let rev = |id| b.metadata("a", id, "en", &token()).unwrap().revision;
    let write = |id, edit| b.change_metadata("a", id, &token(), rev(id), &Edit::Artwork(edit));
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(3, 2, image::Rgb([21, 48, 65]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    let bitmap = Bitmap::decode(out.get_ref(), "image/png").unwrap();
    let stale = token();
    let original = rev("a");
    write("a", Value(Some(bitmap.clone()))).unwrap();
    assert!(
        b.change_metadata("a", "a", &stale, original, &Edit::Artwork(Clear))
            .is_err()
    );
    assert!(
        b.change_metadata("a", "a", &token(), original, &Edit::Artwork(Clear))
            .is_err()
    );
    let raw = |id: &str| {
        db.read(|c| {
            use rusqlite::OptionalExtension;
            Ok(c.query_row(
                "SELECT payload FROM metadata_artwork_overrides WHERE entity_id=?",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|s| serde_json::from_str::<serde_json::Value>(&s).unwrap()))
        })
        .unwrap()
    };
    assert_eq!(raw("a").unwrap()["dataUrl"], bitmap.data_url());
    assert!(raw("b").is_none() && raw("pr").is_none());
    assert!(write("a", Value(None)).is_err());
    assert_eq!(original + 1, rev("a"));
    write("pr", Clear).unwrap();
    assert_eq!(raw("pr").unwrap()["mode"], "clear");
    assert!(raw("pr").unwrap().get("dataUrl").is_none());
    assert_eq!(
        b.artwork_mode("a", &token()).unwrap().as_deref(),
        Some("value")
    );
    assert!(
        b.metadata("a", "a", "en", &token())
            .unwrap()
            .manual
            .is_none()
    );
    write("pr", Reset).unwrap();
    assert!(raw("pr").is_none());
    assert!(raw("a").is_some());
    assert!(
        b.change_metadata("a", "b", &token(), 0, &Edit::Artwork(Clear))
            .is_err()
    );
    db.write(|c| {
        c.execute(
            "UPDATE metadata_artwork_overrides SET payload=? WHERE entity_id='a'",
            [r#"{"mode":"value","dataUrl":"data:text/html;base64,AAAA"}"#],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        b.artwork_mode("a", &token()).unwrap().as_deref(),
        Some("invalid")
    );
    write("a", Reset).unwrap();
    assert!(raw("a").is_none());
}
