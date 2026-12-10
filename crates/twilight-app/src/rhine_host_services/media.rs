use super::*;
use twilight_core::hub::provider_downloads::ProviderDownloadQuality;

fn track_dto(track: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in [
        "id",
        "albumId",
        "title",
        "artist",
        "album",
        "duration",
        "format",
        "trackNumber",
        "discNumber",
        "sampleRate",
        "bitrate",
        "queueEntryId",
    ] {
        if let Some(v) = track.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    out.insert("bitsPerSample".into(), track["bitDepth"].clone());
    out.insert("browserPlayable".into(), true.into());
    out.insert("audioUrl".into(), "".into());
    out.insert("relativePath".into(), "".into());
    out.insert(
        "favorite".into(),
        track.get("favorite").cloned().unwrap_or(false.into()),
    );
    Value::Object(out)
}
pub(super) fn remember(
    state: &ServicesState,
    provider: &str,
    generation: u64,
    tracks: &[Value],
) -> Result<Vec<Value>, String> {
    let mut cache = state.tracks.lock();
    tracks
        .iter()
        .map(|track| {
            let id = track["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("音源返回了无效的曲目")?;
            if let Some(i) = cache.iter().position(|(key, _, _, _)| key == id) {
                cache.remove(i);
            }
            cache.push_back((id.into(), provider.into(), generation, track.clone()));
            if cache.len() > 10_000 {
                cache.pop_front();
            }
            Ok(track_dto(track))
        })
        .collect()
}
pub(super) async fn dispatch(
    rt: &Arc<TwilightRuntime>,
    state: &Arc<ServicesState>,
    method: &str,
    args: &Value,
) -> Result<Value, String> {
    if method.starts_with("online.") {
        return online(rt, state, method, args).await;
    }
    match method {
        "downloads.list" => Ok(json!(rt.downloads().list().iter().map(|t|json!({"id":t.id,"title":t.track.title,"artist":t.track.artist,"status":t.status,"progress":t.progress,"error":t.error})).collect::<Vec<_>>())),
        "downloads.create" => {
            let id=text(args,"id",4096)?;let provider=text(args,"providerId",4096)?;
            let quality=optional_text(args,"quality","lossless",20)?;
            if !matches!(quality,"aac"|"lossless"|"hi-res"){return Err("无效的下载音质".into())}
            let cached=state.tracks.lock().iter().find(|(key,_,_,_)|key==id).cloned();
            let track=if let Some((_,pid,generation,track))=cached {
                let registration=rt.list_providers().await.into_iter().find(|p|p.id==pid).ok_or("音源已移除")?;
                if pid!=provider || rt.plugin_manager().account_generation(&registration.plugin_id,provider).await!=Some(generation) { return Err("音源或账号已变化，请刷新曲目".into()); }
                track
            } else {
                let t=twilight_core::twilight_db::library::get_track_by_id(rt.app().db(),id).map_err(err)?.ok_or("曲目已失效，请刷新列表")?;
                value(t)?
            };
            let t=rt.downloads().create(provider.into(),track,ProviderDownloadQuality::parse(quality).map_err(err)?,None).await.map_err(err)?;
            Ok(json!({"id":t.id}))
        }
        "downloads.cancel" => {rt.downloads().cancel(text(args,"id",4096)?).await.map_err(err)?;Ok(Value::Null)}
        "downloads.retry" => {rt.downloads().retry(text(args,"id",4096)?).await.map_err(err)?;Ok(Value::Null)}
        "radio.list" => Ok(json!(rt.radio().list_stations().await.map_err(err)?.iter().map(|s|json!({"id":s.id,"name":s.name,"tags":s.tags})).collect::<Vec<_>>())),
        "radio.add" => {
            let input=serde_json::from_value(json!({"name":text(args,"name",120)?,"url":text(args,"url",4096)?,"allowInsecureHttp":args["allowInsecureHttp"]==true})).map_err(err)?;
            rt.radio().add_station(input).await.map_err(err)?;Ok(Value::Null)
        }
        "radio.remove" => {rt.radio().remove_station(text(args,"id",4096)?).await.map_err(err)?;Ok(Value::Null)}
        "radio.import" => {
            let imported=rt.radio().import_playlist(text(args,"content",200_000)?,None,args["allowInsecureHttp"]==true).await.map_err(err)?;
            Ok(json!(imported.len()))
        }
        "radio.search" => Ok(json!(rt.radio_browser().search(text(args,"query",200)?,50,0).await.map_err(err)?.iter().map(|s|json!({"stationuuid":s.station_uuid,"name":s.name,"url":s.stream_url,"urlResolved":s.stream_url,"homepage":s.homepage_url,"favicon":s.favicon_url,"tags":s.tags,"countryCode":s.country,"bitrate":s.bitrate,"codec":s.codec,"votes":s.votes})).collect::<Vec<_>>())),
        "radio.play" => {
            let id=text(args,"id",4096)?;let station=rt.radio().list_stations().await.map_err(err)?.into_iter().find(|s|s.id==id).ok_or("电台已移除")?;
            rt.play_radio_station(&station,true).await.map_err(err)?;Ok(Value::Null)
        }
        "podcasts.list" => Ok(json!(rt.podcasts().list_subscriptions().await.map_err(err)?.iter().map(|s|json!({"id":s.id,"title":s.title,"author":s.author,"count":s.episodes.len()})).collect::<Vec<_>>())),
        "podcasts.episodes"|"podcasts.play" => {
            let id=text(args,"id",4096)?;let s=rt.podcasts().list_subscriptions().await.map_err(err)?.into_iter().find(|s|s.id==id).ok_or("订阅已移除")?;
            if method=="podcasts.episodes" {return Ok(json!(s.episodes.iter().map(|e|json!({"guid":e.guid,"title":e.title,"duration":e.portable_duration_seconds.or(e.duration_secs.map(|d|d as f64)),"progress":e.progress_secs})).collect::<Vec<_>>()));}
            let guid=text(args,"guid",4096)?;let e=s.episodes.iter().find(|e|e.guid==guid).ok_or("节目已失效，请刷新订阅")?;
            rt.play_podcast_episode(&s,e,true).await.map_err(err)?;Ok(Value::Null)
        }
        "podcasts.subscribe" => {
            let raw=text(args,"url",4096)?;
            let url=twilight_core::twilight_network::adapters::validate_http_url(raw,true).map_err(err)?;
            if !url.username().is_empty()||url.password().is_some(){return Err("RSS 地址不能包含账号密码".into());}
            rt.podcasts().subscribe(url.as_str(),url.scheme()=="http").await.map_err(err)?;Ok(Value::Null)
        }
        "podcasts.remove" => {rt.podcasts().unsubscribe(text(args,"id",4096)?).await.map_err(err)?;Ok(Value::Null)}
        "podcasts.refresh" => {rt.podcasts().refresh_subscription(text(args,"id",4096)?).await.map_err(err)?;Ok(Value::Null)}
        "network.profiles" => Ok(json!(rt.network_sources().list_profiles().await.map_err(err)?.iter().map(profile_dto).collect::<Vec<_>>())),
        "network.create" => {
            let profile=profile_input(args.get("profile").filter(|v|v.is_object()).ok_or("无效的连接配置")?)?;
            Ok(profile_dto(&rt.network_sources().create_profile(profile).await.map_err(err)?))
        }
        "network.remove" => {let id=text(args,"id",4096)?;rt.network_sources().delete_profile(id).await.map_err(err)?;state.entries.lock().retain(|e|e.profile_id!=id);Ok(Value::Null)}
        "network.test" => {match rt.network_sources().test_connection(text(args,"id",4096)?).await {Ok(())=>Ok(json!({"ok":true})),Err(error)=>Ok(json!({"ok":false,"errorCode":error.source_code()}))}}
        "network.browse"|"network.library" => {
            let id=text(args,"id",4096)?;
            let mut rows=if method=="network.browse" {rt.network_sources().list_directory(id,Some(optional_text(args,"path","/",4096)?)).await.map_err(err)?}
                else {rt.network_sources().search_library(Some(id),optional_text(args,"query","",200)?,200).await.map_err(err)?};
            rows.truncate(200);rt.cache_network_entries(&rows);let mut cache=state.entries.lock();
            for e in &rows {if let Some(i)=cache.iter().position(|old|old.id==e.id){cache.remove(i);}cache.push_back(e.clone());if cache.len()>10_000{cache.pop_front();}}
            Ok(json!(rows.iter().map(network_dto).collect::<Vec<_>>()))
        }
        "network.scan" => {
            let id=text(args,"id",4096)?.to_owned();let path=optional_text(args,"path","/",4096)?.to_owned();
            let profiles=rt.network_sources().list_profiles().await.map_err(err)?;if !profiles.iter().any(|p|p.id==id){return Err("网络源已移除".into());}
            let job_id=uuid::Uuid::new_v4().to_string();
            let snapshot={let mut jobs=state.network_jobs.lock();if jobs.iter().any(|j|j["profileId"]==id&&j["state"]=="running"){return Err("此网络源已有扫描任务正在运行".into());}
                if jobs.len()>=50&&let Some(index)=jobs.iter().position(|j|j["state"]!="running"){jobs.remove(index);}
                jobs.push(json!({"id":job_id,"profileId":id,"kind":"scan","state":"running"}));
                let revision=state.network_revision.fetch_add(1,std::sync::atomic::Ordering::AcqRel)+1;json!({"revision":revision,"profiles":profiles.len(),"jobs":&*jobs})};
            let runtime=rt.clone();let state=Arc::downgrade(state);
            tokio::spawn(async move {let result=runtime.scan_network_directory(&id,Some(&path)).await;
                if let Some(state)=state.upgrade(){if let Some(job)=state.network_jobs.lock().iter_mut().find(|j|j["id"]==job_id){match result{Ok(r)=>{job["state"]="completed".into();job["result"]=json!({"added":r.audio_entries,"total":r.audio_entries});},Err(e)=>{job["state"]="failed".into();job["error"]=e.to_string().into();}}}state.network_revision.fetch_add(1,std::sync::atomic::Ordering::AcqRel);}
            });Ok(snapshot)
        },
        "network.play" => {
            let id=text(args,"id",4096)?;let e=state.entries.lock().iter().find(|e|e.id==id&&e.kind==NetworkEntryKind::Audio).cloned().ok_or("条目已失效，请刷新目录")?;
            if !rt.network_sources().list_profiles().await.map_err(err)?.iter().any(|p|p.id==e.profile_id){return Err("网络源已移除".into());}
            rt.play_network_entry(&e,false,true,true).await.map_err(err)?;Ok(Value::Null)
        }
        "stats.read" => {
            let s=rt.app().stats();let clean=|t:twilight_core::ListeningTrackStatRecord|json!({"title":t.title,"artist":t.artist,"seconds":t.seconds,"plays":t.plays,"lastPlayed":t.last_played_at});
            let days=s.daily_series("0001-01-01","9999-12-31").map_err(err)?.iter().map(|d|(d.day_key.clone(),json!(d.seconds))).collect::<serde_json::Map<_,_>>();
            Ok(json!({"days":days,"recent":s.recent_tracks(50).map_err(err)?.into_iter().map(clean).collect::<Vec<_>>(),"top":s.top_tracks(50).map_err(err)?.into_iter().map(clean).collect::<Vec<_>>(),"artists":s.top_artists(30).map_err(err)?.iter().map(|a|json!({"name":a.name,"seconds":a.seconds,"plays":a.plays})).collect::<Vec<_>>()}))
        }
        "diagnostics.status" => Ok(twilight_core::diagnostics_bundle::status(&rt.app().paths().data_dir)),
        "diagnostics.mark" => {
            twilight_core::diagnostics_bundle::mark_problem(rt.clone(),optional_text(args,"note","",1000)?.into()).await.map_err(err)
        }
        "plugins.list" => Ok(json!(rt.list_plugins().await.iter().map(|p|json!({"id":p.manifest.id,"name":p.manifest.name,"version":p.manifest.version,"description":p.manifest.description,"enabled":p.enabled,"error":p.error,"builtIn":p.built_in,"permissions":p.manifest.permissions,"status":p.status})).collect::<Vec<_>>())),
        "plugins.catalog" => Ok(json!(rt.refresh_plugin_market().await.map_err(err)?.entries.iter().map(|p|json!({"id":p.manifest.id,"name":p.manifest.name,"version":p.manifest.version,"description":p.manifest.description})).collect::<Vec<_>>())),
        "plugins.enable"|"plugins.disable" => {rt.set_plugin_enabled(text(args,"id",4096)?,method=="plugins.enable").await.map_err(err)?;Ok(Value::Null)}
        "plugins.uninstall" => {rt.uninstall_plugin(text(args,"id",4096)?,false).await.map_err(err)?;Ok(Value::Null)}
        _ => Err("未实现的体验服务".into()),
    }
}

async fn online(
    rt: &TwilightRuntime,
    state: &ServicesState,
    method: &str,
    args: &Value,
) -> Result<Value, String> {
    let providers = rt.list_providers().await;
    if method == "online.providers" {
        return Ok(json!(providers.iter().map(|p|json!({"id":p.id,"name":p.name,"methods":p.supported_methods,"authType":p.ui.as_ref().map(|u|&u.auth_type),"qrStatusCodes":p.ui.as_ref().and_then(|u|u.qr_status_codes.as_ref())})).collect::<Vec<_>>()));
    }
    let id = text(args, "providerId", 4096)?;
    let provider = providers
        .iter()
        .find(|p| p.id == id)
        .ok_or("音源已移除或未启用")?;
    if method == "online.login"
        && !provider.capabilities.contains(
            &twilight_core::twilight_plugins::types::TwilightMediaProviderCapability::Login,
        )
    {
        return Ok(json!({"loggedIn":false,"nickname":""}));
    }
    let manager = rt.plugin_manager();
    let generation = manager
        .account_generation(&provider.plugin_id, id)
        .await
        .ok_or("音源尚未就绪")?;
    let (call, params) = match method {
        "online.search" => (
            "searchSongs",
            vec![
                json!(optional_text(args, "query", "", 200)?),
                json!(50),
                json!(offset(args)?),
            ],
        ),
        "online.login" => ("checkLogin", vec![]),
        "online.qr" => ("getQrLogin", vec![]),
        "online.qrStatus" => ("checkQrLogin", vec![json!(text(args, "key", 4096)?)]),
        "online.logout" => ("logout", vec![]),
        "online.library" => ("fetchUserLibrary", vec![json!(false)]),
        "online.playlist" => (
            "fetchPlaylistTracksPage",
            vec![
                json!(text(args, "id", 4096)?),
                json!(offset(args)?),
                json!(100),
                json!(false),
            ],
        ),
        "online.recommendations" => ("fetchRecommendSongs", vec![]),
        "online.cloud" => (
            "fetchCloudSongsPage",
            vec![json!(offset(args)?), json!(100)],
        ),
        _ => return Err("未知的音源操作".into()),
    };
    let result = if matches!(call, "logout" | "checkQrLogin") {
        manager
            .invoke_provider(&provider.plugin_id, id, call, &params, None)
            .await
            .map_err(err)?
    } else {
        manager
            .invoke_account_provider(&provider.plugin_id, id, generation, call, &params)
            .await
            .map_err(err)?
    };
    let rows = |key: &str| {
        result
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| "音源返回了无效的列表".to_string())
    };
    let remember_rows = |tracks: &[Value]| -> Result<Vec<Value>, String> {
        let mut rows = remember(state, id, generation, tracks)?;
        let liked =
            twilight_core::twilight_db::music_search::favorite_states(rt.app().db(), tracks)
                .map_err(err)?;
        for (row, liked) in rows.iter_mut().zip(liked) {
            row["favorite"] = json!(liked);
        }
        Ok(rows)
    };
    match method {
        "online.search" => {
            Ok(json!({"items":remember_rows(rows("items")?)?,"total":result["total"]}))
        }
        "online.login" => Ok(
            json!({"loggedIn":result["loggedIn"]==true,"nickname":result["profile"]["nickname"].as_str().unwrap_or("")}),
        ),
        "online.qr" => {
            if result.is_null() {
                Ok(Value::Null)
            } else {
                Ok(
                    json!({"key":result["key"],"qrContent":result["qrContent"],"imageDataUrl":result["imageDataUrl"],"expiresInSeconds":result["expiresInSeconds"]}),
                )
            }
        }
        "online.qrStatus" => Ok(json!({"code":result["code"],"message":result["message"]})),
        "online.logout" => {
            state.tracks.lock().retain(|(_, pid, _, _)| pid != id);
            Ok(Value::Null)
        }
        "online.library" => {
            let mut all = Vec::new();
            if result["likedPlaylist"].is_object() {
                all.push(result["likedPlaylist"].clone());
            }
            all.extend(rows("playlists")?.clone());
            Ok(json!(
                all.iter()
                    .map(|p| json!({"id":p["id"],"name":p["name"],"trackCount":p["trackCount"]}))
                    .collect::<Vec<_>>()
            ))
        }
        "online.playlist" => Ok(
            json!({"total":result["total"],"nextOffset":result["nextOffset"],"hasMore":result["hasMore"],"items":remember_rows(rows("tracks")?)?}),
        ),
        "online.recommendations" => value(remember_rows(
            result.as_array().ok_or("音源返回了无效的推荐列表")?,
        )?),
        "online.cloud" => {
            let mut items = Vec::new();
            for item in rows("items")? {
                let mut track = remember_rows(&[item["track"].clone()])?.remove(0);
                track["cloudSongId"] = item["cloudSongId"].clone();
                items.push(track);
            }
            Ok(json!({"total":result["total"],"items":items}))
        }
        _ => unreachable!(),
    }
}

pub(super) async fn remote_action(
    rt: &Arc<TwilightRuntime>,
    state: &ServicesState,
    method: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    let has_remote = {
        let cache = state.tracks.lock();
        cache.iter().any(|(id, _, _, _)| {
            args["id"].as_str() == Some(id.as_str())
                || args["ids"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(id.as_str())))
        })
    };
    if !has_remote {
        return None;
    }
    Some(
        async {
            let _lane = state.mutation.lock().await;
            if matches!(method, "library.favorite" | "library.addToPlaylist") {
                let (_, track) = resolve_track(rt, state, text(args, "id", 4096)?).await?;
                if method == "library.addToPlaylist" {
                    super::super::rhine_library_bridge::append_snapshot(
                        rt,
                        text(args, "playlistId", 4096)?,
                        &track,
                    )?;
                    return Ok(Value::Null);
                }
                let db = rt.app().db();
                let liked = twilight_core::twilight_db::music_search::favorite_states(
                    db,
                    std::slice::from_ref(&track),
                )
                .map_err(err)?
                .first()
                .copied()
                .unwrap_or(false);
                let rev = twilight_core::twilight_db::library::get_browse_revision(db, "library")
                    .map_err(err)?;
                let stamp = db
                    .read(|conn| twilight_core::twilight_db::music_search::read_versions(conn))
                    .map_err(err)?
                    .0;
                twilight_core::twilight_db::music_search::set_favorites(
                    db,
                    std::slice::from_ref(&track),
                    rev,
                    &stamp,
                    !liked,
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .map_err(err)?;
                let mut dto = track_dto(&track);
                dto["favorite"] = json!(!liked);
                return Ok(dto);
            }
            let ids = if let Some(v) = args.get("ids") {
                v.as_array()
                    .filter(|v| v.len() <= 10_000)
                    .ok_or("无效的播放队列")?
                    .iter()
                    .map(|v| v.as_str().map(str::to_string).ok_or("无效的曲目标识"))
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                vec![text(args, "id", 4096)?.to_string()]
            };
            let mut items = Vec::with_capacity(ids.len());
            for id in &ids {
                let (source, track) = resolve_track(rt, state, id).await?;
                items.push(
                    rt.prepare_lazy_queue_item(&source, source == "local", track)
                        .await
                        .map_err(err)?,
                );
            }
            let selected = if method == "player.play" {
                let id = text(args, "id", 4096)?;
                ids.iter()
                    .position(|i| i == id)
                    .ok_or("所选曲目已不在队列中")?
            } else {
                0
            };
            let mode = rt.app().playback().snapshot().play_mode;
            let result = rt
                .app()
                .playback()
                .load_tracks(
                    &items,
                    selected,
                    mode,
                    "experience",
                    method == "player.play",
                )
                .map_err(err)?;
            if method == "player.play" {
                Ok(
                    super::super::wallpaper_movie::webview_experience::build_player_state_dto(
                        rt, &result,
                    ),
                )
            } else {
                Ok(Value::Null)
            }
        }
        .await,
    )
}
async fn resolve_track(
    rt: &TwilightRuntime,
    state: &ServicesState,
    id: &str,
) -> Result<(String, Value), String> {
    let cached = state
        .tracks
        .lock()
        .iter()
        .find(|(key, _, _, _)| key == id)
        .cloned();
    if let Some((_, provider, generation, track)) = cached {
        let registration = rt
            .list_providers()
            .await
            .into_iter()
            .find(|p| p.id == provider)
            .ok_or("音源已移除")?;
        if rt
            .plugin_manager()
            .account_generation(&registration.plugin_id, &provider)
            .await
            != Some(generation)
        {
            return Err("音源或账号已变化，请刷新曲目".into());
        }
        Ok((provider, track))
    } else {
        let t = twilight_core::twilight_db::library::get_track_by_id(rt.app().db(), id)
            .map_err(err)?
            .ok_or("曲目已失效，请刷新列表")?;
        Ok(("local".into(), value(t)?))
    }
}

fn profile_input(
    raw: &Value,
) -> Result<twilight_core::twilight_network::NetworkSourceProfileInput, String> {
    let mut mapped = raw.clone();
    mapped["basePath"] = raw.get("rootPath").cloned().unwrap_or(json!("/"));
    let kind = raw["auth"]["kind"].as_str().ok_or("缺少网络源认证方式")?;
    if !matches!(kind, "anonymous" | "password" | "privateKey") {
        return Err("无效的网络源认证方式".into());
    }
    mapped["credentialKind"] = kind.into();
    if kind == "password" {
        mapped["password"] = json!(text(&raw["auth"], "password", 16384)?);
    }
    if kind == "privateKey" {
        mapped["privateKeyPath"] = json!(text(&raw["auth"], "keyPath", 4096)?);
        mapped["passphrase"] = raw["auth"]["passphrase"].clone();
    }
    if let Some(read_only) = raw["readOnly"].as_bool() {
        mapped["options"] = json!({"readOnly":read_only});
    }
    let input: twilight_core::twilight_network::NetworkSourceProfileInput =
        serde_json::from_value(mapped).map_err(err)?;
    if input.port == Some(0) {
        return Err("端口必须是 1–65535 的整数".into());
    }
    input.normalize_desktop_endpoint().map_err(err)
}
fn profile_dto(p: &twilight_core::twilight_network::NetworkSourceProfileSummary) -> Value {
    let root = match p.protocol {
        twilight_core::twilight_network::NetworkProtocol::Smb => format!(
            "/{}/{}",
            p.share_name.as_deref().unwrap_or(""),
            p.base_path.trim_start_matches('/')
        ),
        twilight_core::twilight_network::NetworkProtocol::Nfs => {
            p.export_path.clone().unwrap_or_else(|| p.base_path.clone())
        }
        _ => p.base_path.clone(),
    };
    json!({"id":p.id,"protocol":p.protocol,"name":p.name,"host":p.host,"port":p.port,"rootPath":root,"webdavScheme":p.webdav_scheme,"username":p.credential.username,"keyPath":p.credential.private_key_path,"credentialKind":p.credential.kind,"options":p.options,"bookmarks":p.bookmarks,"createdAt":chrono::DateTime::parse_from_rfc3339(&p.created_at).ok().map(|t|t.timestamp_millis()),"lastConnectedAt":Value::Null})
}

fn network_dto(e: &NetworkEntry) -> Value {
    let mut out = json!({"id":e.id,"name":e.name,"kind":match e.kind{NetworkEntryKind::Audio=>"audio",NetworkEntryKind::Folder=>"directory",NetworkEntryKind::Other=>"other"},"path":e.remote_path});
    if let Some(m) = &e.metadata {
        let mut metadata = serde_json::Map::new();
        for (key, val) in [
            ("title", &m.title),
            ("artist", &m.artist),
            ("album", &m.album),
            ("format", &m.format),
        ] {
            if let Some(v) = val {
                metadata.insert(key.into(), json!(v));
            }
        }
        if let Some(v) = m.duration_secs {
            metadata.insert("duration".into(), json!(v));
        }
        if let Some(v) = m.sample_rate {
            metadata.insert("sampleRate".into(), json!(v));
        }
        if let Some(v) = m.bitrate_kbps {
            metadata.insert("bitrate".into(), json!(v));
        }
        if let Some(v) = m.bit_depth {
            metadata.insert("bitDepth".into(), json!(v));
        }
        out["metadata"] = Value::Object(metadata);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remembered_tracks_are_bounded_and_dto_never_reveals_source_credentials() {
        let state = ServicesState::default();
        let tracks=(0..10_001).map(|i|json!({"id":format!("provider:{i}"),"title":"Track","streamUrl":"https://private.example/token","headers":{"Authorization":"secret"},"filePath":"D:/Private/music.flac"})).collect::<Vec<_>>();
        let dto = remember(&state, "provider", 4, &tracks).unwrap();
        assert_eq!(state.tracks.lock().len(), 10_000);
        assert_eq!(state.tracks.lock().front().unwrap().0, "provider:1");
        assert_eq!(dto[0]["audioUrl"], "");
        assert!(dto[0].get("streamUrl").is_none());
        assert!(dto[0].get("headers").is_none());
        assert!(dto[0].get("filePath").is_none());
        assert!(ServicesState::default().tracks.lock().is_empty());
    }
    #[test]
    fn network_profile_adapter_preserves_root_and_auth_contract() {
        let input=profile_input(&json!({"name":"DAV","protocol":"webdav","host":"https://example.org","rootPath":"/music","username":"listener","auth":{"kind":"password","password":"fixture-only"},"readOnly":false})).unwrap();
        assert_eq!(input.base_path.as_deref(), Some("/music"));
        assert_eq!(input.password.as_deref(), Some("fixture-only"));
        assert_eq!(
            input.credential_kind,
            twilight_core::twilight_network::NetworkCredentialKind::Password
        );
        assert_eq!(
            input.webdav_scheme,
            Some(twilight_core::twilight_network::WebdavScheme::Https)
        );
        assert!(!input.options.unwrap().read_only);
        assert!(profile_input(&json!({"name":"bad","protocol":"webdav","host":"example.org","rootPath":"/","auth":{"kind":"password"}})).is_err());
    }
    #[tokio::test]
    async fn service_writes_are_durable_and_invalid_entries_do_not_mutate_playback() {
        let dir = tempfile::tempdir().unwrap();
        let rt = TwilightRuntime::new(twilight_core::TwilightRuntimeConfig::isolated(
            dir.path(),
            None,
        ))
        .unwrap();
        let state = Arc::new(ServicesState::default());
        dispatch(
            &rt,
            &state,
            "radio.add",
            &json!({"name":"Fixture station","url":"https://example.org/radio.flac"}),
        )
        .await
        .unwrap();
        let list = dispatch(&rt, &state, "radio.list", &json!({}))
            .await
            .unwrap();
        assert_eq!(list[0]["name"], "Fixture station");
        assert!(list[0].get("url").is_none());
        let fresh = twilight_core::twilight_network::RadioService::new(rt.radio().store_path());
        assert_eq!(fresh.list_stations().await.unwrap().len(), 1);
        dispatch(&rt, &state, "radio.remove", &json!({"id":list[0]["id"]}))
            .await
            .unwrap();
        assert!(fresh.list_stations().await.unwrap().is_empty());
        assert!(
            dispatch(&rt, &state, "network.play", &json!({"id":"unseen"}))
                .await
                .is_err()
        );
        assert!(rt.app().playback().snapshot().window.is_none());
        let stats = dispatch(&rt, &state, "stats.read", &json!({}))
            .await
            .unwrap();
        assert!(stats["days"].is_object());
        assert!(stats["recent"].is_array());
        assert!(stats.get("totalTracks").is_none());
        dispatch(
            &rt,
            &state,
            "diagnostics.mark",
            &json!({"note":"Fixture mark"}),
        )
        .await
        .unwrap();
        let diagnostics = dispatch(&rt, &state, "diagnostics.status", &json!({}))
            .await
            .unwrap();
        assert!(diagnostics["bytes"].as_u64().unwrap() > 0);
        assert!(diagnostics["files"].as_u64().unwrap() > 0);
        assert!(diagnostics["lastWriteAt"].is_string());
        let before = rt.app().settings().snapshot().audio_processing;
        assert!(
            super::super::audio::dispatch(
                &rt,
                "audio.processing",
                &json!({"patch":{"eqEnabled":true}})
            )
            .is_err()
        );
        assert_eq!(rt.app().settings().snapshot().audio_processing, before);
        rt.shutdown_async().await.unwrap();
    }
}
