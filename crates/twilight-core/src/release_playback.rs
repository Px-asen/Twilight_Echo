//! Play an exact catalog source or try the ranked, manually equivalent recording sources
//! within the selected physical release. Preparation is cancellable without touching playback.
use super::*;
#[path = "scoped_catalog_playback.rs"]
mod scoped;
use scoped::Frozen;
use twilight_db::album_browse::Scope;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseAttempt {
    pub source_id: String,
    pub provider: String,
    pub status: String,
    pub code: Option<String>,
    pub message: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleasePlayback {
    pub status: String,
    pub requested_source_id: String,
    pub source_id: Option<String>,
    pub version_id: Option<String>,
    pub attempts: Vec<ReleaseAttempt>,
}
fn stop(c: &AtomicBool, locale: crate::i18n::AppLocale) -> CoreResult<()> {
    if c.load(Ordering::Acquire) {
        Err(CoreError::Conflict(
            crate::i18n::pick(
                locale,
                "已取消准备发行音源",
                "Cancelled preparing release source",
            )
            .into(),
        ))
    } else {
        Ok(())
    }
}
fn denied(locale: crate::i18n::AppLocale) -> CoreError {
    CoreError::Plugin(PluginError::Security(
        crate::i18n::pick(
            locale,
            "音频路径不在已授权目录内",
            "Audio path is not inside an authorized directory",
        )
        .into(),
    ))
}
fn local_file(
    scanner: Option<&crate::LibraryScanner>,
    settings: &AppSettings,
    raw: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<PathBuf> {
    let path = std::fs::canonicalize(raw).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "本地音频文件已移出或不可用",
                    "Local audio file was moved or is unavailable",
                )
                .into(),
            )
        } else {
            denied(locale)
        }
    })?;
    if !path.is_file() || !scanner.map_or_else(|| crate::scanner::is_supported_audio_path(&path), |s| s.is_supported_audio_path(&path)) {
        return Err(denied(locale));
    }
    if settings
        .library_folders
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .any(|r| path.starts_with(r))
    {
        return Ok(path);
    }
    if !settings.cache_path.is_empty()
        && let Ok(root) = std::fs::canonicalize(&settings.cache_path)
    {
        for folder in [
            "renderer-cache",
            "audio-engine-cache",
            "ncm-cache",
            "network-cache",
            "cover-cache",
        ] {
            if let Ok(p) = std::fs::canonicalize(root.join(folder))
                && p.starts_with(&root)
                && path.starts_with(p)
            {
                return Ok(path);
            }
        }
    }
    Err(denied(locale))
}
// The native engine uses sacdSource before filePath. Check the file actually addressed
// by the selector, not just the library row, both when preparing and when adopting it.
#[derive(Clone)]
struct LocalAudio {
    raw: String,
    disc: Option<String>,
}
impl LocalAudio {
    #[cfg_attr(not(test), allow(dead_code))]
    fn verify(&self, settings: &AppSettings) -> CoreResult<PathBuf> {
        self.verify_for(None, settings, crate::i18n::AppLocale::ZhCn)
    }
    fn verify_for(
        &self,
        scanner: Option<&crate::LibraryScanner>,
        settings: &AppSettings,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<PathBuf> {
        let path = local_file(scanner, settings, &self.raw, locale)?;
        if let Some(d) = &self.disc
            && (local_file(scanner, settings, d, locale)? != path
                || !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("iso")))
        {
            return Err(denied(locale));
        }
        Ok(path)
    }
}
#[cfg_attr(not(test), allow(dead_code))]
fn local_audio(track: &Value, provider: &str, url: Option<&str>) -> CoreResult<Option<LocalAudio>> {
    local_audio_for(track, provider, url, crate::i18n::AppLocale::ZhCn)
}
fn local_audio_for(
    track: &Value,
    provider: &str,
    url: Option<&str>,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Option<LocalAudio>> {
    let disc = track["sacdSource"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (path, query) = s.rsplit_once('?').ok_or_else(|| denied(locale))?;
            let mut area = false;
            let mut track = false;
            for pair in query.split('&') {
                match pair.split_once('=') {
                    Some(("area", "2ch" | "mch" | "multi")) if !area => area = true,
                    Some(("track", n)) if !track && n.parse::<u32>().is_ok_and(|v| v > 0) => {
                        track = true
                    }
                    _ => return Err(denied(locale)),
                }
            }
            if !area || !track {
                return Err(denied(locale));
            }
            Ok(path.to_owned())
        })
        .transpose()?;
    let raw = if provider == "local" {
        track["filePath"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| denied(locale))?
    } else if let Some(u) = url {
        if Path::new(u).is_absolute() {
            u
        } else if disc.is_none() && twilight_network::adapters::validate_http_url(u, true).is_ok() {
            return Ok(None);
        } else {
            return Err(denied(locale));
        }
    } else if provider == "network" && disc.is_none() {
        return Ok(None);
    } else {
        return Err(denied(locale));
    };
    Ok(Some(LocalAudio {
        raw: raw.to_owned(),
        disc,
    }))
}
fn fatal(e: &CoreError) -> bool {
    matches!(
        e,
        CoreError::Conflict(_)
            | CoreError::Db(_)
            | CoreError::Plugin(
                PluginError::PermissionDenied(_)
                    | PluginError::Security(_)
                    | PluginError::Aborted(_)
            )
    )
}
fn reason(e: &CoreError, locale: crate::i18n::AppLocale) -> (&'static str, &'static str) {
    match e {
        CoreError::NotFound(_) => (
            "SOURCE_MISSING",
            crate::i18n::pick(
                locale,
                "文件或音源当前不可用",
                "File or audio source is currently unavailable",
            ),
        ),
        CoreError::Plugin(PluginError::Timeout(_)) => (
            "SOURCE_TIMEOUT",
            crate::i18n::pick(locale, "音源准备超时", "Source preparation timed out"),
        ),
        CoreError::Plugin(PluginError::Network(_)) | CoreError::Network(_) => (
            "SOURCE_NETWORK_ERROR",
            crate::i18n::pick(locale, "音源连接失败", "Source connection failed"),
        ),
        _ => (
            "SOURCE_UNAVAILABLE",
            crate::i18n::pick(
                locale,
                "音源未能准备可播放的音频",
                "Source failed to prepare playable audio",
            ),
        ),
    }
}
impl TwilightRuntime {
    /// An issued catalog source uses the same provider preparation and file policy
    /// as the desktop release browser, then fences source and transport on adoption.
    pub(super) async fn play_remote_catalog_source(&self, source: &str, revision: i64) -> CoreResult<()> {
        let expected = self.app.playback().snapshot();
        let source = source.to_owned();
        let track = twilight_db::catalog::resolve_source(self.app.db(), &source, revision)?
            .ok_or_else(|| CoreError::NotFound("catalog source no longer exists".into()))?;
        let provider = track["source"].as_str().unwrap_or("local").to_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        let prepared = self.prepare_scoped_source(&provider, provider == "local", track.clone(), &cancel).await?;
        let (item, url, expires, recording) = match prepared {
            music_search::PreparedTrackSource::Recording(item) => (item, None, None, true),
            music_search::PreparedTrackSource::Locator { item, url, expires } => (item, url, expires, false),
        };
        let locale = self.app.resolved_locale();
        let local = if recording { None } else if let Some(file) = local_audio_for(&track, &provider, url.as_deref(), locale)? {
            Some((file.clone(), file.verify_for(Some(self.app.scanner()), &self.app.settings().snapshot(), locale)?))
        } else { None };
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || {
            app.playback().play_prepared_collection(&expected, &cancel, |db| {
                if twilight_db::catalog::resolve_source(db, &source, revision)? != Some(track) {
                    return Err(twilight_db::DbError::invalid_arg("catalog source changed"));
                }
                if let Some((file, path)) = &local
                    && file.verify_for(Some(app.scanner()), &app.settings().snapshot(), locale).ok().as_ref() != Some(path) {
                    return Err(twilight_db::DbError::invalid_arg("source permission changed"));
                }
                if expires.is_some_and(|at| at <= now_epoch_ms()) {
                    return Err(twilight_db::DbError::invalid_arg("source expired"));
                }
                twilight_db::queue::create_library_queue(db, None, &[item], twilight_db::queue::QueueOrder::Original,
                    Some(twilight_db::queue::QueuePlayMode::Sequential), Some(0), "remote-catalog", None)
            })
        }).await.map_err(|e|CoreError::invalid_arg(e))??;
        self.plugin_manager.set_active_playback_url(url).await;
        Ok(())
    }

    pub async fn play_release_source(
        &self,
        expected: PlaybackCoordinatorState,
        scope: Scope,
        source: String,
        unified: bool,
        order: Vec<String>,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<ReleasePlayback> {
        self.sync_album_provider_contexts().await?;
        let browser = self.app.album_browser().clone();
        let reader = browser.clone();
        let id = source.clone();
        let plan = Arc::new(
            tokio::task::spawn_blocking(move || reader.plan(&scope, &id, unified, &order))
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??,
        );
        self.play_frozen_sources(
            expected,
            source,
            unified,
            cancel,
            Frozen::Album(browser, plan),
        )
        .await
    }
    pub async fn play_genre_source(
        &self,
        expected: PlaybackCoordinatorState,
        reader: twilight_db::genre_store::browse::Reader,
        request: Value,
        unified: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<ReleasePlayback> {
        let locale = self.app.resolved_locale();
        let source = request["sourceId"]
            .as_str()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "缺少来源标识",
                    "Missing source identifier",
                ))
            })?
            .to_owned();
        let scope = request["scope"].clone();
        if !scope.is_object() || request["revision"] != scope["token"]["catalogRevision"] {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "当前来源修订不一致",
                "Current source revision mismatch",
            )));
        }
        let order = match request.get("providerOrder") {
            Some(v) => {
                serde_json::from_value::<Vec<String>>(v.clone()).map_err(CoreError::invalid_arg)?
            }
            None => vec![],
        };
        let contexts = self.effective_album_contexts().await?;
        let sep = self.app.settings().snapshot().genre_separators;
        let db = self.app.db().clone();
        let rd = reader.clone();
        let id = source.clone();
        let base = db.clone();
        let p = Arc::new(
            tokio::task::spawn_blocking(move || {
                rd.plan(&base, &scope, &id, unified, &order, &contexts, &sep)
            })
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))??,
        );
        self.play_frozen_sources(
            expected,
            source,
            unified,
            cancel,
            Frozen::Genre {
                db,
                reader,
                plan: p,
            },
        )
        .await
    }
    pub async fn genre_read(
        &self,
        reader: twilight_db::genre_store::browse::Reader,
        op: &'static str,
        args: Value,
    ) -> CoreResult<Value> {
        let context = self.effective_album_contexts().await?;
        let sep = self.app.settings().snapshot().genre_separators;
        let db = self.app.db().clone();
        Ok(tokio::task::spawn_blocking(move||{
          if op=="override"{let rev=twilight_db::genre_store::browse::persist_override(&db,&args)?;
              let e=reader.read("evidence",serde_json::json!({"target":args["target"],"revision":rev,"offset":0,"limit":1}),context,&sep)?;
              Ok::<_,twilight_db::DbError>(e["selection"].clone())
          }else{reader.read(op,args,context,&sep)}
       }).await.map_err(|e|CoreError::Conflict(e.to_string()))??)
    }
    async fn play_frozen_sources(
        &self,
        expected: PlaybackCoordinatorState,
        source: String,
        unified: bool,
        cancel: Arc<AtomicBool>,
        plan: Frozen,
    ) -> CoreResult<ReleasePlayback> {
        let locale = self.app.resolved_locale();
        let mut result = ReleasePlayback {
            status: "unavailable".into(),
            requested_source_id: source,
            source_id: None,
            version_id: plan.version(),
            attempts: Vec::new(),
        };
        for (index, candidate) in plan.rows().iter().enumerate() {
            stop(&cancel, locale)?;
            let p = plan.clone();
            let track = tokio::task::spawn_blocking(move || p.track(index))
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??;
            let prepared:CoreResult<_>=async{
            let track=track.ok_or_else(||CoreError::NotFound(crate::i18n::pick(locale, "来源已移除", "Source was removed").into()))?;
            let source=tokio::select!{
                r=self.prepare_scoped_source(&candidate.provider,candidate.provider=="local",track.clone(),&cancel)=>r?,
                _=music_search::cancellation(&cancel)=>return Err(CoreError::Conflict(crate::i18n::pick(locale, "已取消准备发行音源", "Cancelled preparing release source").into())),
            };
            let (item,url,expires) = match source {
                music_search::PreparedTrackSource::Recording(item) => return Ok((item,None,None,None)),
                music_search::PreparedTrackSource::Locator { item, url, expires } => (item,url,expires),
            };
            let local=if let Some(file)=local_audio_for(&track,&candidate.provider,url.as_deref(),locale)? {
                let settings=self.app.settings().snapshot();
                let scanner = self.app.scanner().clone();
                Some(tokio::task::spawn_blocking(move||file.verify_for(Some(&scanner), &settings,locale).map(|p|(file,p))).await.map_err(|e|CoreError::Conflict(e.to_string()))??)
            }else{None};
            if expires.is_some_and(|e|e<=now_epoch_ms()){return Err(CoreError::NotFound(crate::i18n::pick(locale, "音源播放地址已过期", "Source playback URL expired").into()))}
            Ok((item,url,expires,local))
        }.await;
            stop(&cancel, locale)?;
            let (item, url, expires, local) = match prepared {
                Ok(p) => p,
                Err(CoreError::Plugin(
                    PluginError::Security(_) | PluginError::PermissionDenied(_),
                )) => return Err(denied(locale)),
                Err(e) if fatal(&e) => return Err(e),
                Err(e) => {
                    let (code, msg) = reason(&e, locale);
                    if !unified {
                        return Err(CoreError::NotFound(msg.into()));
                    }
                    result.attempts.push(ReleaseAttempt {
                        source_id: candidate.id.clone(),
                        provider: candidate.provider.clone(),
                        status: "failed".into(),
                        code: Some(code.into()),
                        message: Some(msg.into()),
                    });
                    continue;
                }
            };
            plan.verify(self, Some(&candidate.id)).await?;
            let app = self.app.clone();
            let guard = cancel.clone();
            let p = plan.clone();
            let exp = expected.clone();
            tokio::task::spawn_blocking(move || {
                app.playback().play_prepared_collection(&exp, &guard, |_| {
                    if let Some((raw, path)) = local
                        && raw.verify_for(Some(app.scanner()), &app.settings().snapshot(), locale).ok().as_ref() != Some(&path)
                    {
                        return Err(twilight_db::DbError::invalid_arg(crate::i18n::pick(
                            locale,
                            "所选音源的文件或授权已变化，请重新读取",
                            "Selected source file or authorization changed; please reload",
                        )));
                    }
                    if expires.is_some_and(|e| e <= now_epoch_ms()) {
                        return Err(twilight_db::DbError::invalid_arg(crate::i18n::pick(
                            locale,
                            "音源播放地址已过期，请重新播放",
                            "Source playback URL expired; please play again",
                        )));
                    }
                    p.queue(index, &item, &guard)
                })
            })
            .await
            .map_err(|e| CoreError::Conflict(e.to_string()))??;
            self.plugin_manager.set_active_playback_url(url).await;
            result.status = "played".into();
            result.source_id = Some(candidate.id.clone());
            result.attempts.push(ReleaseAttempt {
                source_id: candidate.id.clone(),
                provider: candidate.provider.clone(),
                status: "selected".into(),
                code: None,
                message: None,
            });
            return Ok(result);
        }
        if !unified {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "所选音源不在当前发行中",
                    "Selected audio source is not in current release",
                )
                .into(),
            ));
        }
        plan.verify(self, None).await?;
        Ok(result)
    }
}

#[cfg(test)]
mod audio_policy_tests {
    use super::*;
    #[test]
    fn ordered_release_playback_checks_the_file_the_engine_opens() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("music");
        std::fs::create_dir(&root).unwrap();
        let disc = root.join("disc.iso");
        let outside = t.path().join("other.iso");
        std::fs::write(&disc, []).unwrap();
        std::fs::write(&outside, []).unwrap();
        let mut s = AppSettings::default();
        s.library_folders.push(root.to_string_lossy().into_owned());
        for (target, ok) in [(&disc, true), (&outside, false)] {
            let v = json!({"filePath":disc,"sacdSource":format!("{}?area=mch&track=3",target.display())});
            assert_eq!(
                local_audio(&v, "local", None)
                    .unwrap()
                    .unwrap()
                    .verify(&s)
                    .is_ok(),
                ok
            );
        }
        for url in [
            "file:///D:/other.iso",
            "https://name:pw@example.test/file",
            "concat:x|y",
        ] {
            assert!(local_audio(&Value::Null, "provider", Some(url)).is_err())
        }
        assert!(
            local_audio(
                &Value::Null,
                "provider",
                Some("https://media.example/music")
            )
            .unwrap()
            .is_none()
        );
    }
}
