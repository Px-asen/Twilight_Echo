use serde_json::json;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use twilight_core::{
    SongSearchRequest, SongSearchScope, TwilightRuntime, TwilightRuntimeConfig,
    twilight_db::{
        library::{TrackInput, upsert_tracks},
        personal::upsert_app_kv_domain,
    },
};

#[tokio::test]
async fn real_plugin_pages_network_totals_failure_cancellation_and_version_fences() {
    let dir = tempfile::tempdir().unwrap();
    let plugins = dir.path().join("plugins");
    let plugin = plugins.join("fixture");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(plugin.join("plugin.json"),json!({"id":"com.example.searchfixture","name":"Search fixture","version":"1.0.0","description":"Test","author":"Test","license":"MIT","type":["provider"],"main":"index.js","engines":{"twilightEcho":">=0.20.0"},"apiVersion":4,"permissions":["network"]}).to_string()).unwrap();
    fs::write(plugin.join("index.js"),r#"module.exports={async activate(ctx){
        await ctx.twilight.mediaProviders.register({id:'fixture',name:'Fixture',capabilities:['search','playbackUrl'],async getPlaybackUrl(track){await new Promise(resolve=>setTimeout(resolve,200));return {url:__WAV__};},async searchSongs(query,limit,offset){
            if(query==='slow')await new Promise(resolve=>setTimeout(resolve,350));
            return {total:47,items:Array.from({length:Math.max(0,Math.min(limit,47-offset))},(_,n)=>({id:'fixture:'+(offset+n),title:'Needle '+(offset+n),artist:'Provider',album:'Test',duration:180,source:'fixture',format:'flac'}))};}});
        await ctx.twilight.mediaProviders.register({id:'lists',name:'Playlists only',capabilities:['playlist'],async searchPlaylists(){return {items:[],total:0}}});
        await ctx.twilight.mediaProviders.register({id:'albums',name:'Albums only',capabilities:['search'],async searchAlbums(){return {items:[],total:0}}});
        await ctx.twilight.mediaProviders.register({id:'broken',name:'Broken source',capabilities:['search'],async searchSongs(){throw new Error('fixture provider unavailable')}});
    }}"#).unwrap();
    let wav = dir.path().join("provider.wav");
    let bytes = 8 * 44100 * 4;
    let mut audio = Vec::new();
    audio.extend(b"RIFF");
    audio.extend((bytes + 36_u32).to_le_bytes());
    audio.extend(b"WAVEfmt ");
    audio.extend(16_u32.to_le_bytes());
    audio.extend(1_u16.to_le_bytes());
    audio.extend(2_u16.to_le_bytes());
    audio.extend(44100_u32.to_le_bytes());
    audio.extend(176400_u32.to_le_bytes());
    audio.extend(4_u16.to_le_bytes());
    audio.extend(16_u16.to_le_bytes());
    audio.extend(b"data");
    audio.extend(bytes.to_le_bytes());
    audio.resize(44 + bytes as usize, 0);
    fs::write(&wav, audio).unwrap();
    let source = fs::read_to_string(plugin.join("index.js"))
        .unwrap()
        .replace(
            "__WAV__",
            &serde_json::to_string(&wav.to_string_lossy()).unwrap(),
        );
    fs::write(plugin.join("index.js"), source).unwrap();
    let engine = Arc::new(twilight_core::tae::Engine::new().unwrap());
    let mut config =
        TwilightRuntimeConfig::isolated(dir.path().join("profile"), Some(engine.clone()));
    config.plugins_dir = Some(plugins);
    config.bundled_plugins_dir = Some(dir.path().join("no-bundled"));
    config.auto_activate_bundled_providers = false;
    let runtime = Arc::new(TwilightRuntime::bootstrap(config).await.unwrap());
    runtime
        .set_plugin_enabled("com.example.searchfixture", true)
        .await
        .unwrap();
    runtime
        .plugin_manager()
        .ensure_plugin_active("com.example.searchfixture")
        .await
        .unwrap();
    let next_wav = dir.path().join("next.wav");
    fs::copy(&wav, &next_wav).unwrap();
    let tracks = (0..1207)
        .map(|i| TrackInput {
            id: format!("local-{i}"),
            source: "local".into(),
            title: format!("Needle {i}"),
            artist: "Local".into(),
            album: "Test".into(),
            file_path: match i {
                39 | 40 => wav.to_string_lossy().into_owned(),
                41 => next_wav.to_string_lossy().into_owned(),
                _ => format!("D:/Fixture/{i}.flac"),
            },
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(runtime.app().db(), &tracks).unwrap();
    // Production scans publish catalog identities transactionally; this direct seed has a
    // separate index pass. Finish it before testing unrelated cancellation/version fences.
    while !twilight_db::local_catalog::backfill_batch(runtime.app().db(),200).unwrap().complete {}
    let local = runtime
        .search_songs_scoped(
            SongSearchRequest::new("Needle"),
            SongSearchScope::Local,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
    assert_eq!(local.total, 1207);
    assert!(local.health.is_empty());
    assert_eq!(local.items[1].track["id"], "local-1");
    let second_local = Arc::new(
        runtime
            .search_songs_scoped(
                SongSearchRequest {
                    query: "Needle".into(),
                    limit: 30,
                    offset: 30,
                    local_only: true,
                },
                SongSearchScope::Local,
                Arc::new(AtomicBool::new(false)),
            )
            .await
            .unwrap(),
    );
    assert_eq!(second_local.items.len(), 30);
    // Same audio file, same persisted source key; activation must use the clicked record id.
    let source = |index: usize| {
        twilight_core::twilight_db::playlist_migration::source_key(&second_local.items[index].track)
            .unwrap()
    };
    assert_eq!(source(9), source(10));
    let selected_key =
        twilight_core::SongSearchPage::row_key(&second_local.items[10].track).unwrap();
    let local_queue = runtime
        .play_search_page_track(
            second_local.clone(),
            &selected_key,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap()
        .window
        .unwrap();
    assert_eq!(local_queue.queue.total, 1207);
    assert_eq!(local_queue.current.as_ref().unwrap().position, 40);
    assert_eq!(local_queue.current.unwrap().track_id, "local-40");
    assert_eq!(local_queue.next.unwrap().track_id, "local-41");
    // The exact page's version fence still guards full-query playback.
    upsert_app_kv_domain(runtime.app().db(), "core:versions", 1, "{}").unwrap();
    assert!(
        runtime
            .play_search_page_track(
                second_local,
                &selected_key,
                Arc::new(AtomicBool::new(false))
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("版本偏好")
    );
    assert_eq!(
        runtime.app().playback().snapshot().window.unwrap().queue.id,
        local_queue.queue.id
    );
    let provider = runtime
        .search_songs_scoped(
            SongSearchRequest::new("Needle"),
            SongSearchScope::Provider("fixture".into()),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
    assert_eq!(provider.total, 47);
    assert!(provider.items.iter().all(|v| v.source == "fixture"));
    assert!(
        runtime
            .search_songs_scoped(
                SongSearchRequest::new("Needle"),
                SongSearchScope::Provider("broken".into()),
                Arc::new(AtomicBool::new(false))
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("fixture provider unavailable")
    );
    let profile=runtime.network_sources().create_profile(serde_json::from_value(json!({"name":"Network fixture","protocol":"webdav","host":"localhost","basePath":"/","credentialKind":"anonymous"})).unwrap()).await.unwrap();
    let entries=(0..5007).map(|i|json!({"id":format!("network-{i}"),"profileId":profile.id,"protocol":"webdav","remotePath":format!("/Needle {i}.flac"),"parentPath":"/","name":format!("Needle {i}.flac"),"kind":"audio","metadata":{"title":format!("Needle {i}"),"artist":"Network","album":"Test","duration":180,"format":"flac"}})).collect::<Vec<_>>();
    let file = runtime
        .app()
        .paths()
        .data_dir
        .join("network-sources/library.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        file,
        json!({profile.id.clone():{"roots":["/"],"entries":entries}}).to_string(),
    )
    .unwrap();
    let mut query = SongSearchRequest::new("Needle");
    query.offset = 40;
    let page = runtime
        .search_songs(query, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(page.total, 1207 + 47 + 5007);
    assert_eq!(page.items.len(), 20 + 7 + 20);
    assert!(page.has_more);
    assert_eq!(page.health["fixture"].result_count, 7);
    assert!(!page.health["lists"].searchable && page.health["lists"].available);
    assert!(!page.health["albums"].searchable && page.health["albums"].available);
    let providers = runtime.plugin_manager().list_registered_providers().await;
    let lists = providers.iter().find(|p| p.id == "lists").unwrap();
    assert_eq!(
        lists.capabilities,
        vec![twilight_core::twilight_plugins::types::TwilightMediaProviderCapability::Playlist]
    );
    assert_eq!(lists.supported_methods, vec!["searchPlaylists"]);
    assert!(!page.health["broken"].available);
    assert!(
        page.health["broken"]
            .last_error
            .as_ref()
            .unwrap()
            .contains("fixture provider unavailable")
    );
    assert!(
        page.items
            .iter()
            .any(|item| item.track["id"] == "fixture:40")
    );
    assert!(
        page.items.iter().any(|item| item.source == "network"
            && item.lossless
            && item.track["duration"] == 180.)
    );
    let page = Arc::new(page);
    let source_key = twilight_core::twilight_db::playlist_migration::source_key(
        &page
            .items
            .iter()
            .find(|v| v.track["id"] == "fixture:40")
            .unwrap()
            .track,
    )
    .unwrap();
    let state = runtime
        .play_search_result(page.clone(), &source_key, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(
        state.clock.state,
        twilight_core::PlaybackTransportState::Playing
    );
    assert_eq!(
        state.window.unwrap().current.unwrap().track_id,
        "fixture:40"
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while engine.playback_info().unwrap().position < 0.1 {
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let before = runtime.app().playback().snapshot();
    let appended = runtime
        .enqueue_search_track(page.clone(), &source_key, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(appended.window.as_ref().unwrap().queue.total, 2);
    assert_eq!(
        appended
            .window
            .as_ref()
            .unwrap()
            .current
            .as_ref()
            .unwrap()
            .entry_id,
        before
            .window
            .as_ref()
            .unwrap()
            .current
            .as_ref()
            .unwrap()
            .entry_id
    );
    assert_eq!(appended.clock.epoch, before.clock.epoch);
    let task_runtime = runtime.clone();
    let copy = page.clone();
    let key = source_key.clone();
    let playback = tokio::spawn(async move {
        task_runtime
            .play_search_result(copy, &key, Arc::new(AtomicBool::new(false)))
            .await
    });
    tokio::time::sleep(Duration::from_millis(75)).await;
    runtime.app().playback().pause().unwrap();
    assert!(
        playback
            .await
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("播放状态已变化")
    );
    assert_eq!(
        runtime.app().playback().snapshot().clock.state,
        twilight_core::PlaybackTransportState::Paused
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    let copy = cancelled.clone();
    let task_runtime = runtime.clone();
    let task = tokio::spawn(async move {
        task_runtime
            .search_songs(SongSearchRequest::new("slow"), copy)
            .await
    });
    tokio::time::sleep(Duration::from_millis(70)).await;
    cancelled.store(true, Ordering::Release);
    assert!(
        tokio::time::timeout(Duration::from_millis(200), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("取消")
    );
    let task_runtime = runtime.clone();
    let task = tokio::spawn(async move {
        task_runtime
            .search_songs(
                SongSearchRequest::new("slow"),
                Arc::new(AtomicBool::new(false)),
            )
            .await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    upsert_app_kv_domain(runtime.app().db(), "core:versions", 2, "{}").unwrap();
    assert!(
        task.await
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("版本偏好")
    );
    tagged_provider_cancellation_and_confirmed_playback(&runtime, &engine, &wav).await;
    scoped_release_fallback(&runtime, &engine, &wav).await;
    runtime.shutdown_async().await.unwrap();
}

async fn tagged_provider_cancellation_and_confirmed_playback(
    rt: &Arc<TwilightRuntime>,
    engine: &twilight_core::tae::Engine,
    wav: &std::path::Path,
) {
    use twilight_core::twilight_db::{music_tags as tags, playlist_migration::source_key};
    let db = rt.app().db();
    let dto = json!({"id":"fixture:tag-member","source":"fixture","sourceTrackId":"123","title":"Tag provider","artist":"Fixture","duration":8});
    db.write(|c|{
     c.execute_batch("INSERT INTO catalog_entities VALUES('tag-release','release','Album','Fixture','source'),('tag-recording','recording','Tag provider','Fixture','source');")?;
     c.execute("INSERT INTO catalog_sources VALUES('tag-source',?1,'fixture','fixture:tag-member','tag-recording','tag-release',NULL,?2,'indexed')",rusqlite::params![source_key(&dto)?,dto.to_string()])?;
     c.execute("INSERT INTO catalog_memberships VALUES('provider-library','tag-source')",[])?;Ok(())
 }).unwrap();
    let tag = tags::apply(
        db,
        "tag-release",
        &tags::Mutation::Create {
            name: "provider".into(),
            tags_revision: tags::current_token(db).unwrap().tags_revision,
        },
    )
    .unwrap()
    .unwrap();
    tags::apply(
        db,
        "tag-release",
        &tags::Mutation::Member {
            id: tag.id.clone(),
            present: true,
            members_revision: 0,
        },
    )
    .unwrap();
    let token = tags::current_token(db).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let active = rt.app().playback().snapshot();
    let old_queue = active.window.as_ref().unwrap().queue.id.clone();
    let task_rt = rt.clone();
    let tid = tag.id.clone();
    let guard = cancel.clone();
    let task = tokio::spawn(async move {
        task_rt
            .play_tag_collection(active, tid, token, None, guard)
            .await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    cancel.store(true, Ordering::Release);
    assert!(
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("取消")
    );
    assert_eq!(
        rt.app().playback().snapshot().window.unwrap().queue.id,
        old_queue
    );
    let st = rt
        .play_tag_collection(
            rt.app().playback().snapshot(),
            tag.id,
            token,
            Some("tag-source".into()),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
    let win = st.window.unwrap();
    assert_eq!(win.queue.total, 1);
    let entry = win.current.unwrap();
    let payload: serde_json::Value =
        serde_json::from_str(entry.snapshot_json.as_deref().unwrap()).unwrap();
    assert_eq!(entry.track_id, "fixture:tag-member");
    assert!(entry.track.is_none());
    assert_eq!(payload["source"], "fixture");
    assert_eq!(
        engine.playback_info().unwrap().source,
        wav.to_string_lossy()
    );
    // The independent versions workspace also includes non-library playlist snapshots,
    // and must use the provider resolver and engine, never treat the provider ID as a file.
    db.write(|tx|{
        tx.execute("INSERT INTO playlists(id,name,created_at,updated_at) VALUES('version-provider-test','providers',0,0)",[])?;
        tx.execute("INSERT INTO playlist_items(playlist_id,entry_id,track_id,position,source,snapshot_json,added_at) VALUES('version-provider-test','remote','fixture:tag-member',0,'fixture',?,0)",[dto.to_string()])?;
        Ok(())
    }).unwrap();
    use twilight_core::twilight_db::{version_catalog::Catalog, version_rules::Scope};
    let c = Arc::new(AtomicBool::new(false));
    let pick = Arc::new(Catalog::load(db, Scope::Tracks, &c).unwrap());
    let key = source_key(&dto).unwrap();
    let played = rt
        .play_version_source(rt.app().playback().snapshot(), pick, key, c)
        .await
        .unwrap();
    assert_eq!(
        played.window.unwrap().current.unwrap().track_id,
        "fixture:tag-member"
    );
    assert_eq!(
        engine.playback_info().unwrap().source,
        wav.to_string_lossy()
    );
}

async fn scoped_release_fallback(
    rt: &Arc<TwilightRuntime>,
    engine: &twilight_core::tae::Engine,
    wav: &std::path::Path,
) {
    use twilight_core::twilight_db::{
        album_browse::Scope as PlaybackScope,
        playlist_migration::source_key,
        version_rules::{Operation, Scope},
        version_store as rules,
    };
    let db = rt.app().db();
    let dead = json!({"id":"absent:42","source":"absent","title":"Tag provider"});
    let foreign = json!({"id":"fixture:other","source":"fixture","title":"Tag provider"});
    let live = json!({"id":"fixture:tag-member","source":"fixture"});
    db.write(|c|{
        c.execute("INSERT INTO catalog_entities VALUES('other-edition','release','Same','Fixture','source')",[])?;
        for (id,rel,v) in [("missing-source","tag-release",&dead),("foreign-source","other-edition",&foreign)]{
            c.execute("INSERT INTO catalog_sources VALUES(?1,?2,?3,?4,'tag-recording',?5,NULL,?6,'indexed')",rusqlite::params![id,source_key(v)?,v["source"].as_str(),v["id"].as_str(),rel,v.to_string()])?;
            c.execute("INSERT INTO catalog_memberships VALUES('provider-library',?)",[id])?;
        }Ok(())
    }).unwrap();
    let keys = [
        source_key(&dead).unwrap(),
        source_key(&foreign).unwrap(),
        source_key(&live).unwrap(),
    ];
    for (op, ks) in [
        (Operation::Sources, &keys[..]),
        (Operation::PreferSource, &keys[..1]),
    ] {
        let p = rules::preview(
            &rules::read(db).unwrap(),
            Scope::Tracks,
            op,
            ks,
            "same recording",
        )
        .unwrap();
        rules::confirm(db, &p).unwrap();
    }
    rt.sync_album_provider_contexts().await.unwrap();
    let browse = rt.app().album_browser();
    let page = browse.browse("tag-release", 0, 6, None).unwrap();
    let scope = PlaybackScope {
        entity_id: "tag-release".into(),
        release_id: page.current_release.unwrap().id,
        token: page.token,
    };
    let cancel = || Arc::new(AtomicBool::new(false));
    let old = rt.app().playback().snapshot().window.unwrap().queue.id;
    let denied = rt
        .play_release_source(
            rt.app().playback().snapshot(),
            scope.clone(),
            "tag-source".into(),
            true,
            vec!["fixture".into()],
            cancel(),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(
        denied.contains("授权") && !denied.contains(wav.to_str().unwrap()),
        "{denied}"
    );
    assert_eq!(rt.app().playback().snapshot().window.unwrap().queue.id, old);
    rt.app()
        .update_settings(|s| {
            s.watch_library = false;
            s.library_folders = vec![wav.parent().unwrap().to_string_lossy().into_owned()]
        })
        .unwrap();
    let exact = rt
        .play_release_source(
            rt.app().playback().snapshot(),
            scope.clone(),
            "missing-source".into(),
            false,
            vec![],
            cancel(),
        )
        .await;
    assert!(exact.is_err());
    assert_eq!(rt.app().playback().snapshot().window.unwrap().queue.id, old);
    let fence = cancel();
    let guard = fence.clone();
    let a = rt.clone();
    let sc = scope.clone();
    let slow = tokio::spawn(async move {
        a.play_release_source(
            a.app().playback().snapshot(),
            sc,
            "tag-source".into(),
            false,
            vec![],
            guard,
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(60)).await;
    fence.store(true, Ordering::Release);
    assert!(slow.await.unwrap().is_err());
    assert_eq!(rt.app().playback().snapshot().window.unwrap().queue.id, old);
    let chosen = rt
        .play_release_source(
            rt.app().playback().snapshot(),
            scope,
            "missing-source".into(),
            true,
            vec!["fixture".into()],
            cancel(),
        )
        .await
        .unwrap();
    assert_eq!(chosen.status, "played");
    assert_eq!(chosen.source_id.as_deref(), Some("tag-source"));
    assert_eq!(
        chosen
            .attempts
            .iter()
            .map(|v| (v.source_id.as_str(), v.status.as_str()))
            .collect::<Vec<_>>(),
        [("missing-source", "failed"), ("tag-source", "selected")]
    );
    assert_eq!(
        rt.app()
            .playback()
            .snapshot()
            .window
            .unwrap()
            .current
            .unwrap()
            .track_id,
        "fixture:tag-member"
    );
    assert_eq!(
        engine.playback_info().unwrap().source,
        wav.to_string_lossy()
    );
}
