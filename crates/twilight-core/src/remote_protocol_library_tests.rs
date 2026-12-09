use super::super::tests::{fixture, request};
use super::*;
async fn call(rt: &TwilightRuntime, epoch: &str, name: &str, p: Value, serial: usize) -> Value {
    let kind = if COMMANDS.contains(&name) {
        "command"
    } else {
        "query"
    };
    let r = rt
        .handle_remote_protocol(
            request(epoch, kind, name, p, &format!("library-{serial}")),
            Some("phone-a"),
            true,
        )
        .await;
    assert_eq!(r["ok"], true, "{name}: {r}");
    if kind == "command" {
        r["value"]["result"].clone()
    } else {
        r["value"].clone()
    }
}
fn seed(rt: &TwilightRuntime) {
    twilight_db::library::upsert_tracks(
        rt.app.db(),
        &(0..3)
            .map(|i| twilight_db::library::TrackInput {
                id: format!("t{i}"),
                file_key: format!("k{i}"),
                source: "local".into(),
                title: format!("Night {i}"),
                artist: "Mira".into(),
                album: "Night".into(),
                file_path: format!("C:/library/t{i}.flac"),
                duration: 30.,
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    while !twilight_db::local_catalog::backfill_batch(rt.app.db(), 200)
        .unwrap()
        .complete
    {}
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_library_personal_tags_and_playlist_cas_share_desktop_state() {
    let (_dir, rt) = fixture();
    seed(&rt);
    let epoch = rt.remote_rpc.lock().epoch.clone();
    let q = twilight_db::catalog::query(
        rt.app.db(),
        &twilight_db::catalog::CatalogQuery::new(twilight_db::catalog::CatalogKind::Recording),
    )
    .unwrap();
    let id = &q.items[0].id;
    let rated = call(&rt, &epoch, "ratings.detail", json!({"entityId":id}), 1).await;
    let written = call(
        &rt,
        &epoch,
        "ratings.set",
        json!({"entityId":id,"token":rated["token"],"steps":7}),
        2,
    )
    .await;
    assert_eq!(written["value"]["steps"], 7);
    assert_eq!(
        twilight_db::music_ratings::recording_detail(rt.app.db(), id)
            .unwrap()
            .value
            .unwrap()
            .steps,
        Some(7)
    );
    let stale = rt
        .handle_remote_protocol(
            request(
                &epoch,
                "command",
                "ratings.set",
                json!({"entityId":id,"token":rated["token"],"steps":9}),
                "stale",
            ),
            Some("phone-a"),
            true,
        )
        .await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let history = call(&rt, &epoch, "ratings.history", json!({"entityId":id}), 3).await;
    assert_eq!(history["items"][0]["steps"], 7);
    let prefs = call(&rt, &epoch, "preferences.detail", json!({"entityId":id}), 4).await;
    let prefs = call(
        &rt,
        &epoch,
        "preferences.set",
        json!({"entityId":id,"token":prefs["token"],"state":"ban"}),
        5,
    )
    .await;
    assert_eq!(prefs["value"]["state"], "ban");
    let favorite = call(
        &rt,
        &epoch,
        "preferences.set",
        json!({"entityId":id,"token":prefs["token"],"state":"favorite"}),
        105,
    )
    .await;
    let count=rt.app.db().read(|c|Ok(c.query_row("SELECT count(*) FROM playlist_items i JOIN playlists p ON p.id=i.playlist_id WHERE p.is_favorites_backing=1",[],|r|r.get::<_,i64>(0))?)).unwrap();
    assert_eq!(count, 1);
    call(
        &rt,
        &epoch,
        "preferences.set",
        json!({"entityId":id,"token":favorite["token"],"state":"none"}),
        106,
    )
    .await;
    let count=rt.app.db().read(|c|Ok(c.query_row("SELECT count(*) FROM playlist_items i JOIN playlists p ON p.id=i.playlist_id WHERE p.is_favorites_backing=1",[],|r|r.get::<_,i64>(0))?)).unwrap();
    assert_eq!(count, 0);
    let tags = call(&rt, &epoch, "tags.list", json!({}), 6).await;
    let tag = call(
        &rt,
        &epoch,
        "tags.create",
        json!({"name":"Night label","tagsRevision":tags["token"]["tagsRevision"]}),
        7,
    )
    .await;
    let linked=call(&rt,&epoch,"tags.member.set",json!({"tagId":tag["tag"]["id"],"entityId":id,"present":true,"membersRevision":tag["tag"]["membersRevision"]}),8).await;
    let members = call(
        &rt,
        &epoch,
        "tags.members",
        json!({"tagId":tag["tag"]["id"],"token":linked["token"]}),
        9,
    )
    .await;
    assert_eq!(members["items"][0]["id"], *id);
    let rows = call(
        &rt,
        &epoch,
        "tags.recordings",
        json!({"tagId":tag["tag"]["id"]}),
        10,
    )
    .await;
    assert_eq!(rows["total"], 1);
    let catalog = call(&rt, &epoch, "playlists.catalog", json!({}), 11).await;
    let created = call(
        &rt,
        &epoch,
        "playlists.edit",
        json!({"revision":catalog["revision"],"edit":{"kind":"create","name":"Remote list"}}),
        12,
    )
    .await;
    let source = twilight_db::catalog::sources(rt.app.db(), id, None, 0, 20)
        .unwrap()
        .items[0]
        .id
        .clone();
    let added=call(&rt,&epoch,"playlists.addSources",json!({"id":created["id"],"revision":created["revision"],"catalogRevision":twilight_db::library::get_browse_revision(rt.app.db(),"catalog").unwrap(),"sourceIds":[source]}),13).await;
    let members = call(
        &rt,
        &epoch,
        "playlists.members",
        json!({"id":created["id"],"revision":added["revision"]}),
        14,
    )
    .await;
    assert_eq!(members["total"], 1);
    assert!(!members.to_string().contains("C:/library"));
    let input = json!({"revision":added["revision"],"edit":{"kind":"remove","id":created["id"],"ids":[members["items"][0]["id"]]}});
    let foreign = rt
        .handle_remote_protocol(
            request(
                &epoch,
                "command",
                "playlists.edit",
                input.clone(),
                "foreign",
            ),
            Some("phone-b"),
            true,
        )
        .await;
    assert_eq!(foreign["error"]["code"], "STALE_REVISION");
    let removed = call(&rt, &epoch, "playlists.edit", input, 15).await;
    let empty = call(
        &rt,
        &epoch,
        "playlists.members",
        json!({"id":created["id"],"revision":removed["revision"]}),
        16,
    )
    .await;
    assert_eq!(empty["total"], 0);
    rt.shutdown_async().await.unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_library_metadata_edits_preserve_original_cas() {
    let (_dir, rt) = fixture();
    seed(&rt);
    let epoch = rt.remote_rpc.lock().epoch.clone();
    let q = twilight_db::catalog::query(
        rt.app.db(),
        &twilight_db::catalog::CatalogQuery::new(twilight_db::catalog::CatalogKind::Release),
    )
    .unwrap();
    let id = &q.items[0].id;
    let detail = call(
        &rt,
        &epoch,
        "metadata.entity.detail",
        json!({"entityId":id,"language":"zh-Hans"}),
        1,
    )
    .await;
    let p = json!({"entityId":id,"revision":detail["revision"],"mode":"value","value":"来自远程的专辑介绍","language":"zh-Hans"});
    call(&rt, &epoch, "metadata.entity.override", p.clone(), 2).await;
    let current = call(
        &rt,
        &epoch,
        "metadata.entity.detail",
        json!({"entityId":id,"language":"zh-Hans"}),
        3,
    )
    .await;
    assert_eq!(current["override"]["value"], "来自远程的专辑介绍");
    let stale = rt
        .handle_remote_protocol(
            request(
                &epoch,
                "command",
                "metadata.entity.override",
                p,
                "metadata-stale",
            ),
            Some("phone-a"),
            true,
        )
        .await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION", "{stale}");
    rt.shutdown_async().await.unwrap();
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_library_focus_preserves_original_ast_token_facets_and_saved_revisions() {
    let (_dir, rt) = fixture();
    seed(&rt);
    let epoch = rt.remote_rpc.lock().epoch.clone();
    let query = json!({"version":1,"entity":"recording","where":{"all":[{"text":"Night"},{"source":{"provider":"local"}}]},"sort":[{"field":"title","direction":"asc"}]});
    let page = call(
        &rt,
        &epoch,
        "focus.query",
        json!({"query":query,"limit":2}),
        1,
    )
    .await;
    assert_eq!(page["total"], 3);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["token"].as_object().unwrap().len(), 14);
    let tail = call(
        &rt,
        &epoch,
        "focus.query",
        json!({"query":query,"token":page["token"],"offset":2,"limit":2}),
        2,
    )
    .await;
    assert_eq!(tail["items"].as_array().unwrap().len(), 1);
    let facets = call(
        &rt,
        &epoch,
        "focus.facets",
        json!({"query":query,"token":page["token"],"facet":"provider"}),
        3,
    )
    .await;
    assert_eq!(facets["items"][0]["value"], "local");
    let plan=rt.remote_library_read("focus.playback",json!({"query":query,"token":page["token"],"anchorSourceId":tail["items"][0]["sourceId"]})).await.unwrap();
    assert_eq!(plan["total"], 3, "{plan}");
    assert_eq!(plan["items"][2]["sourceId"], tail["items"][0]["sourceId"]);
    // The query fixture has no audio engine: preparation must reject before
    // adopting a queue, and the receipt must not report a committed playback.
    let play=rt.handle_remote_protocol(request(&epoch,"command","focus.play",json!({"query":query,"token":page["token"],"sourceId":tail["items"][0]["sourceId"]}),"library-103"),Some("phone-a"),true).await;
    assert_eq!(play["error"]["code"], "NOT_FOUND", "{play}");
    let receipt = call(
        &rt,
        &epoch,
        "focus.play.status",
        json!({"requestId":"library-103","epoch":epoch}),
        104,
    )
    .await;
    assert_eq!(receipt, json!({"status":"not_committed"}));
    assert!(rt.app.playback().snapshot().window.is_none());
    let created = call(
        &rt,
        &epoch,
        "focus.saved.create",
        json!({"query":query,"name":"Night","savedRevision":page["token"]["savedRevision"]}),
        4,
    )
    .await;
    let saved = call(&rt, &epoch, "focus.saved.list", json!({}), 5).await;
    assert_eq!(saved["items"][0]["query"], query);
    let old = rt
        .handle_remote_protocol(
            request(
                &epoch,
                "query",
                "focus.query",
                json!({"query":query,"token":page["token"]}),
                "old",
            ),
            Some("phone-a"),
            true,
        )
        .await;
    assert_eq!(old["error"]["code"], "STALE_REVISION");
    let renamed=call(&rt,&epoch,"focus.saved.rename",json!({"id":created["item"]["id"],"name":"Late night","nameRevision":created["item"]["nameRevision"]}),6).await;
    assert_eq!(renamed["item"]["name"], "Late night");
    let same=call(&rt,&epoch,"focus.saved.rename",json!({"id":created["item"]["id"],"name":"  Late　night  ","nameRevision":renamed["item"]["nameRevision"]}),106).await;
    assert_eq!(same, renamed);
    let mut same_query = query.clone();
    same_query["scope"] = "library".into();
    let unchanged=call(&rt,&epoch,"focus.saved.update",json!({"id":created["item"]["id"],"query":same_query,"queryRevision":renamed["item"]["queryRevision"]}),107).await;
    assert_eq!(unchanged, renamed);
    let removed=call(&rt,&epoch,"focus.saved.delete",json!({"id":created["item"]["id"],"nameRevision":renamed["item"]["nameRevision"],"queryRevision":renamed["item"]["queryRevision"]}),7).await;
    assert_eq!(removed["deletedId"], created["item"]["id"]);
    rt.shutdown_async().await.unwrap();
}

#[cfg(feature = "visual-tests")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_focus_play_adopts_the_selected_occurrence_into_real_native_audio() {
    let (dir, rt) = fixture();
    let n = 48_000u32 * 2 * 10;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + n).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(96_000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(n.to_le_bytes());
    wav.resize(44 + n as usize, 0);
    let mut tracks = vec![];
    for i in 0..3 {
        let path = dir.path().join(format!("focus-{i}.wav"));
        std::fs::write(&path, &wav).unwrap();
        tracks.push(twilight_db::library::TrackInput {
            id: format!("native-focus-{i}"),
            file_key: format!("native-focus-{i}"),
            source: "local".into(),
            title: format!("Native Focus {i}"),
            artist: "Acceptance".into(),
            file_path: path.to_string_lossy().into_owned(),
            duration: 10.,
            codec: "WAV".into(),
            sample_rate: Some(48000),
            ..Default::default()
        });
    }
    twilight_db::library::upsert_tracks(rt.app.db(), &tracks).unwrap();
    while !twilight_db::local_catalog::backfill_batch(rt.app.db(), 200)
        .unwrap()
        .complete
    {}
    let app = rt.app.clone();
    tokio::task::spawn_blocking(move || {
        app.update_settings(|s| {
            s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
            s.audio_device = "48000/2".into();
            s.smtc_enabled = false;
            s.software_volume = 0.;
            s.audio_processing.direct_mode = false;
        })
        .unwrap();
        let engine = Arc::new(tae::Engine::new().unwrap());
        app.attach_native_engine(engine.clone()).unwrap();
        let config = tae::OutputConfig {
            output: tae::OutputBackend::from_wire("bridge-pcm"),
            device_id: "48000/2".into(),
            ..Default::default()
        };
        engine.set_output_backend(&config.output).unwrap();
        engine.set_output_device(&config.device_id).unwrap();
        engine.set_output_config(&config).unwrap();
        app.playback().apply_output_config(config).unwrap();
    })
    .await
    .unwrap();
    let mut client = crate::remote_acceptance::Client::connect(&rt)
        .await
        .unwrap();
    let query = json!({"version":1,"entity":"recording","where":{"text":"Native Focus"},"sort":[{"field":"title","direction":"asc"}]});
    let page = client
        .query("focus.query", json!({"query":query}))
        .await
        .unwrap();
    assert_eq!(page["total"], 3);
    let reply = client
        .raw(
            "command",
            "focus.play",
            json!({"query":query,"token":page["token"],"sourceId":page["items"][2]["sourceId"]}),
        )
        .await
        .unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["value"]["result"]["selectedIndex"], 2);
    let receipt = client
        .query(
            "focus.play.status",
            json!({"requestId":reply["requestId"],"epoch":reply["epoch"]}),
        )
        .await
        .unwrap();
    assert_eq!(receipt["status"], "committed");
    assert_eq!(receipt["playback"], "confirmed");
    let snapshot = rt.app.playback().snapshot();
    assert_eq!(snapshot.window.unwrap().queue.index, 2);
    let info = rt
        .app
        .playback()
        .native()
        .unwrap()
        .engine
        .playback_info()
        .unwrap();
    assert_eq!(info.output_info.actual_backend, "bridge-pcm");
    assert!(info.source.ends_with("focus-2.wav"), "{}", info.source);
    client.command("playback.pause", json!({})).await.unwrap();
    rt.shutdown_async().await.unwrap();
}
