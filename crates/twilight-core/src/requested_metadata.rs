//! Core-owned durable metadata work. Views hold no worker, database or provider lifetime.
use super::*;
pub use crate::maintenance::{AutoEnrichmentStatus, StopEnrichmentReport};
use twilight_db::metadata_work::{self, Command};
use twilight_plugins::metadata_realm::{MetadataPort, MetadataRealm, public_request};
#[path = "requested_metadata_health.rs"]
mod health;
#[path = "requested_metadata_apple.rs"]
mod apple;
#[path = "requested_metadata_isrc.rs"]
mod isrc;
#[path = "requested_metadata_acoustid.rs"]
mod acoustid;
#[path = "requested_metadata_apple_artist.rs"]
mod apple_artist;
#[path = "requested_metadata_ncm_artist.rs"]
mod ncm_artist;
#[path = "requested_metadata_fanart.rs"]
mod fanart;
pub(super) use apple::AppleWork;

pub(super) struct Owner {
    pub(super) realm: Arc<MetadataRealm>,
    _lease: File,
}

impl TwilightRuntime {
    pub(super) fn watch_metadata_configuration(&self) {
        let mut watch_task = self.metadata_watch.lock();
        if watch_task.is_some() {
            return;
        }
        let mut prefs = self.app.settings().subscribe_metadata();
        let mut index = self.app.subscribe_catalog_index();
        let mut scans = self.app.scan_service().subscribe();
        let weak = self.weak.clone();
        *watch_task = Some(tokio::spawn(async move {
            loop {
                let cancel = tokio::select! {
                    r=prefs.changed() => {if r.is_err(){break}true},
                    r=index.changed() => {if r.is_err(){break}false},
                    r=scans.changed() => {
                        if r.is_err() { break }
                        let scan = scans.borrow_and_update();
                        // An incremental import publishes on commit, without a
                        // transition of the startup catalog index back to Ready.
                        if scan.state.is_active() || (scan.progress.persisted_tracks == 0 && scan.removed_tracks == 0) {
                            continue;
                        }
                        false
                    },
                };
                let Some(rt) = weak.upgrade() else { break };
                if let Err(error) = rt.refresh_automatic_metadata(cancel, None).await {
                    warn!(%error,"automatic metadata refresh postponed");
                }
            }
        }));
    }
    pub(super) async fn refresh_automatic_metadata(
        &self,
        cancel: bool,
        provider: Option<String>,
    ) -> CoreResult<()> {
        if self.metadata_stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        // Exact store IDs from the files need no search; settle them alongside the realm.
        self.refresh_apple_identities();
        let p = self.app.settings().snapshot().music_identification;
        let existing = self
            .requested_metadata
            .lock()
            .await
            .as_ref()
            .map(|o| o.realm.clone());
        let realm = match existing {
            Some(r) => r,
            None if (p.new_imports || p.history) && p.setup.as_deref() != Some("pending") => {
                self.metadata_owner().await?
            }
            None => return Ok(()),
        };
        realm
            .act(
                "refresh-auto",
                json!({"cancelAutomatic":cancel,"provider":provider}),
            )
            .await?;
        Ok(())
    }
    pub(super) async fn metadata_owner(&self) -> CoreResult<Arc<MetadataRealm>> {
        let locale = self.app.resolved_locale();
        let mut slot = self.requested_metadata.lock().await;
        if self.metadata_stopped.load(Ordering::Acquire) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "资料服务正在关闭",
                    "Metadata service is shutting down",
                )
                .into(),
            ));
        }
        if let Some(o) = slot.as_ref() {
            return Ok(o.realm.clone());
        }
        let lease = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.config.paths.data_dir.join("metadata-worker.lock"))?;
        lease
            .try_lock()
            .map_err(|e| {
                CoreError::Conflict(match locale {
                    crate::i18n::AppLocale::ZhCn => {
                        format!("无法取得本资料库的后台任务锁：{e}")
                    }
                    crate::i18n::AppLocale::EnUs => {
                        format!("Could not acquire background task lock for this library: {e}")
                    }
                })
            })?;
        let weak = self.weak.clone();
        let port: MetadataPort = Arc::new(move |op, q| {
            let weak = weak.clone();
            Box::pin(async move {
                let rt = weak.upgrade().ok_or("资料库已关闭")?;
                rt.metadata_dispatch(&op, q)
                    .await
                    .map_err(|e| e.to_string())
            })
        });
        let realm = Arc::new(MetadataRealm::start(self.http.clone(), port).await?);
        if let Err(e) = realm.act("start", Value::Null).await {
            realm.shutdown().await;
            return Err(e.into());
        }
        *slot = Some(Owner {
            realm: realm.clone(),
            _lease: lease,
        });
        Ok(realm)
    }
    async fn metadata_inventory(&self) -> CoreResult<Vec<Value>> {
        let owners = self.list_plugins().await;
        let mut result = Vec::new();
        for p in self.list_providers().await {
            let Some(o) = owners.iter().find(|o| o.manifest.id == p.plugin_id) else {
                continue;
            };
            let healthy = p.health.as_ref().is_none_or(|h| {
                h["pluginStatus"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map_or(h["available"] != false, |s| s == "enabled")
            });
            let cfg = json!([
                p.plugin_id,
                o.manifest.version,
                self.plugin_manager
                    .settings_repository()
                    .metadata_storage_epoch(&p.plugin_id)?
            ])
            .to_string();
            result.push(json!({"id":p.id,"owner":p.plugin_id,"enabled":o.enabled&&healthy,"supportedMethods":p.supported_methods,"metadataContext":cfg,"configuration":json!([cfg,o.updated_at,self.metadata_provider_epochs.lock().get(&p.plugin_id).copied().unwrap_or(0)]).to_string()}));
        }
        Ok(result)
    }
    async fn metadata_dispatch(&self, op: &str, q: Value) -> CoreResult<Value> {
        match op {
            "health-inventory" => self.health_inventory(q).await,
            "rhine.plugins" => {
                Ok(Value::Array(self.plugin_manager.list_descriptors().await.into_iter()
                    .filter(|d|d.enabled && d.manifest.permissions.contains(&twilight_plugins::TwilightPluginPermission::LibraryWrite))
                    .map(|d|json!({"id":d.manifest.id,"enabled":d.enabled,"permissions":d.manifest.permissions.iter().map(|p|p.as_str()).collect::<Vec<_>>(),"paths":{"dataDir":d.paths.data_dir}})).collect()))
            }
            "rhine.document" => self.experience_document(q["pluginId"].as_str().unwrap_or(super::rhine::PLUGIN_ID),q.get("update").cloned().filter(|v|!v.is_null()),q["restore"].as_i64(),q["automatic"]==true).await,
            "rhine.inspect"=>self.experience_document_inspect(q["pluginId"].as_str().unwrap_or(super::rhine::PLUGIN_ID),q["operation"].as_str().unwrap_or(""),q["args"].clone()).await,
            "rhine.file"=>self.rhine_cache_file(q).await,
            "rhine.albums"=>{
                let plugin_id=q["pluginId"].as_str().unwrap_or(super::rhine::PLUGIN_ID);
                let page=if plugin_id==super::rhine::PLUGIN_ID { self.rhine_raw_catalog().await? }
                    else { self.experience_raw_catalog(plugin_id,twilight_plugins::TwilightPluginPermission::LibraryWrite).await? };
                Ok(Value::Array(page.albums.into_iter().map(|a|{let mut v=serde_json::to_value(&a).unwrap();v["collectionId"]=json!(a.collection_id);v["contentRevision"]=json!(page.revision);v}).collect()))
            }
            "config" => {
                let mut env = serde_json::Map::new();
                for k in [
                    "NODE_ENV",
                    "TWILIGHT_METADATA_ENABLED",
                    "TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED",
                    "TWILIGHT_METADATA_WIKIPEDIA_TEXT",
                    "TWILIGHT_METADATA_CONTACT",
                    "TWILIGHT_METADATA_COMMONS_IMAGES",
                    "TWILIGHT_METADATA_CAA_USAGE",
                    "TWILIGHT_METADATA_VOCADB",
                    "TWILIGHT_METADATA_THEAUDIODB",
                    "TWILIGHT_METADATA_THEAUDIODB_KEY",
                    "TWILIGHT_METADATA_DISCOGS",
                    "TWILIGHT_METADATA_DISCOGS_TOKEN",
                    "TWILIGHT_METADATA_PUBLIC_ARTWORK_USAGE",
                    "TWILIGHT_METADATA_PLATFORM_USAGE",
                    "TWILIGHT_METADATA_PLATFORM_ARTWORK_USAGE",
                    "TWILIGHT_METADATA_NCM_LOCAL_FALLBACK",
                ] {
                    if let Ok(v) = std::env::var(k) {
                        env.insert(k.into(), Value::String(v));
                    }
                }
                let inventory = self.metadata_inventory().await?;
                let prefs = self.app.settings().snapshot().music_identification;
                Ok(
                    json!({"env":env,"inventory":inventory,"localFallback":prefs.ncm_local_fallback!=Some(false),"preferences":prefs,"language": if self.app.resolved_locale().tag()=="en-US" {"en"} else {"zh-Hans"}}),
                )
            }
            "db" => {
                let cmd = Command::from_port(q[0].as_str().unwrap_or(""))?;
                let ready = matches!(
                    self.app.catalog_index_status(),
                    crate::catalog_index::CatalogIndexStatus::Ready
                );
                let db = self.app.db().clone();
                let args = q[1].clone();
                tokio::task::spawn_blocking(move || {
                    metadata_work::execute_for_library(&db, cmd, args, ready)
                })
                .await
                .map_err(CoreError::invalid_arg)?
                .or_else(|e|match e{twilight_db::DbError::StaleRevision{..}=>Ok(json!({"__nativeFailure":"STALE_REVISION"})),other=>Err(other)})
                .map_err(Into::into)
            }
            "http" => public_request(&self.http, &q)
                .await
                .map_err(CoreError::invalid_arg),
            "diagnostic" => {
                warn!("metadata worker is reconciling a failed operation");
                Ok(Value::Null)
            }
            "provider" => {
                let id = q["id"]
                    .as_str()
                    .ok_or_else(|| CoreError::invalid_arg("invalid provider"))?;
                let method = q["method"]
                    .as_str()
                    .ok_or_else(|| CoreError::invalid_arg("invalid method"))?;
                if !matches!(
                    method,
                    "fetchAlbumIdentity"
                        | "searchRecordingIdentities"
                        | "fetchArtistIdentity"
                        | "searchSongs"
                        | "searchAlbums"
                        | "searchArtists"
                        | "fetchAlbumMetadata"
                        | "fetchArtistMetadata"
                        | "fetchArtistIntro"
                ) {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        self.app.resolved_locale(),
                        "未授权的资料查询",
                        "Unauthorized metadata query",
                    )));
                }
                let args = q["args"]
                    .as_array()
                    .ok_or_else(|| CoreError::invalid_arg("invalid arguments"))?;
                let locale = self.app.resolved_locale();
                let p = self
                    .metadata_inventory()
                    .await?
                    .into_iter()
                    .find(|p| {
                        p["id"] == id
                            && p["enabled"] == true
                            && p["configuration"] == q["context"]
                            && p["supportedMethods"]
                                .as_array()
                                .is_some_and(|m| m.iter().any(|x| x == method))
                    })
                    .ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                locale,
                                "资料来源已变化",
                                "Metadata source changed",
                            )
                            .into(),
                        )
                    })?;
                self.plugin_manager
                    .invoke_metadata_provider(p["owner"].as_str().unwrap(), id, method, args)
                    .await
                    .map_err(|e| {
                        CoreError::Conflict(provider_failure_for(id, &e, locale).into())
                    })
            }
            _ => Err(CoreError::invalid_arg(crate::i18n::pick(
                self.app.resolved_locale(),
                "未知资料服务端口",
                "Unknown metadata service port",
            ))),
        }
    }
    pub async fn change_metadata_task(&self, action: &str, request: Value) -> CoreResult<String> {
        if !matches!(action, "retry" | "cancel" | "requery") {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                self.app.resolved_locale(),
                "未知任务操作",
                "Unknown task action",
            )));
        }
        let result = self
            .metadata_owner()
            .await?
            .act("archive-change", json!({"action":action,"request":request}))
            .await?;
        Ok(result.as_str().unwrap_or_default().to_owned())
    }
    /// First-import consent replaces the default source selection only on explicit
    /// acceptance. Declining does not read provider credentials or start a realm.
    pub async fn choose_metadata_setup(&self, enabled: bool) -> CoreResult<()> {
        let ids = if enabled {
            let v = self
                .metadata_owner()
                .await?
                .act("policy", json!({"selected":[]}))
                .await?;
            serde_json::from_value::<Vec<Value>>(v["options"].clone())
                .map_err(CoreError::invalid_arg)?
                .into_iter()
                .filter_map(|o| o["provider"].as_str().map(str::to_owned))
                .collect()
        } else {
            Vec::new()
        };
        self.app.update_settings(|s| {
            let p = &mut s.music_identification;
            if p.setup.as_deref() != Some("pending") {
                return;
            }
            if enabled {
                p.enable_all();
                p.sources.extend(ids);
                p.normalize()
            } else {
                p.new_imports = false;
                p.history = false;
                p.setup = Some("declined".into());
            }
        })?;
        Ok(())
    }
    pub async fn requested_metadata_policy(&self) -> CoreResult<Value> {
        let selected = self.app.settings().snapshot().music_identification.sources;
        Ok(self
            .metadata_owner()
            .await?
            .act("policy", json!({"selected":selected}))
            .await?)
    }
    pub async fn requested_metadata_view(&self, entity: &str, language: &str) -> CoreResult<Value> {
        Ok(self
            .metadata_owner()
            .await?
            .act("view", json!({"entityId":entity,"language":language}))
            .await?)
    }
    pub async fn update_requested_metadata(
        &self,
        entity: &str,
        language: &str,
    ) -> CoreResult<Value> {
        Ok(self
            .metadata_owner()
            .await?
            .act("update", json!({"entityId":entity,"language":language}))
            .await?)
    }
    pub async fn identify_requested_entity(&self, entity: &str) -> CoreResult<Value> {
        Ok(self
            .metadata_owner()
            .await?
            .act(
                "identify",
                json!({"entityId":entity,"batchId":uuid::Uuid::new_v4().to_string()}),
            )
            .await?)
    }
    /// Returns the current automatic metadata enrichment preferences alongside live active job count.
    pub fn auto_enrichment_status(&self) -> std::result::Result<AutoEnrichmentStatus, String> {
        let prefs = self.app.settings().snapshot().music_identification;
        let active_jobs = metadata_work::count_active_enrichment_jobs(self.app.db())
            .map_err(|e| e.to_string())?;
        Ok(AutoEnrichmentStatus {
            new_imports: prefs.new_imports,
            history: prefs.history,
            ncm_local_fallback: prefs.ncm_local_fallback != Some(false),
            setup: prefs.setup,
            active_jobs,
        })
    }
    /// Updates automatic metadata enrichment scheduler toggles (`new_imports` / `history`),
    /// immediately refreshing the metadata worker realm when active.
    pub async fn set_auto_enrichment_flags(
        &self,
        new_imports: Option<bool>,
        history: Option<bool>,
    ) -> std::result::Result<AutoEnrichmentStatus, String> {
        let cancelling = new_imports == Some(false) || history == Some(false);
        self.app
            .update_settings(|s| {
                let p = &mut s.music_identification;
                if let Some(enabled) = new_imports {
                    p.set_scope(false, enabled);
                }
                if let Some(enabled) = history {
                    p.set_scope(true, enabled);
                }
            })
            .map_err(|e| e.to_string())?;
        if let Err(error) = self.refresh_automatic_metadata(cancelling, None).await {
            warn!(%error, "refresh_automatic_metadata after toggling auto-enrichment flags");
        }
        self.auto_enrichment_status()
    }
    /// Cancels all active/queued metadata enrichment demands cleanly and optionally pauses
    /// automatic background enrichment (`new_imports` & `history`).
    pub async fn stop_all_metadata_enrichment(
        &self,
        pause_automatic: bool,
    ) -> std::result::Result<StopEnrichmentReport, String> {
        let mut paused_automatic = false;
        if pause_automatic {
            self.app
                .update_settings(|s| {
                    s.music_identification.history = false;
                    s.music_identification.new_imports = false;
                })
                .map_err(|e| e.to_string())?;
            paused_automatic = true;
            if let Err(error) = self.refresh_automatic_metadata(true, None).await {
                warn!(%error, "refresh_automatic_metadata during stop_all_metadata_enrichment");
            }
        }

        let db = self.app.db().clone();
        let demands = tokio::task::spawn_blocking(move || {
            metadata_work::list_cancellable_demands(&db)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

        let mut cancelled_demands = 0usize;
        let mut failed_demands = 0usize;

        for (job_id, batch_id) in demands {
            let db_gen = self.app.db().clone();
            let jid = job_id.clone();
            let generation = tokio::task::spawn_blocking(move || {
                db_gen.read(|conn| {
                    let mut stmt = conn.prepare_cached(
                        "SELECT json_extract(payload, '$.generation') FROM metadata_jobs WHERE id = ?1",
                    )?;
                    let mut rows = stmt.query([&jid])?;
                    if let Some(row) = rows.next()? {
                        Ok(row.get::<_, Option<i64>>(0)?)
                    } else {
                        Ok(None)
                    }
                })
            })
            .await
            .ok()
            .and_then(std::result::Result::ok)
            .flatten();

            let request = match generation {
                Some(generation_num) => json!({
                    "jobId": job_id,
                    "batchId": batch_id,
                    "generation": generation_num,
                }),
                None => json!({
                    "jobId": job_id,
                    "batchId": batch_id,
                }),
            };

            match self.change_metadata_task("cancel", request).await {
                Ok(_) => cancelled_demands += 1,
                Err(error) => {
                    warn!(%job_id, %batch_id, %error, "metadata demand cancel skipped or already settled");
                    failed_demands += 1;
                }
            }
        }

        Ok(StopEnrichmentReport {
            cancelled_demands,
            failed_demands,
            paused_automatic,
        })
    }
}

/// Forward the original NCM throttling category, never an arbitrary upstream
/// message (it can contain account identifiers or a tokenized resource URL).
#[cfg_attr(not(test), allow(dead_code))]
fn provider_failure(id: &str, error: &PluginError) -> &'static str {
    provider_failure_for(id, error, crate::i18n::AppLocale::ZhCn)
}

fn provider_failure_for(
    id: &str,
    error: &PluginError,
    locale: crate::i18n::AppLocale,
) -> &'static str {
    if id == "ncm" {
        // An open breaker is the host backing off after repeated upstream
        // throttling; it must be retried after the cooldown, not failed.
        if matches!(error, PluginError::CircuitOpen(_)) {
            return "NCM_METADATA_RATE_LIMITED";
        }
        let message = error.to_string();
        if [
            "NCM_METADATA_RATE_LIMITED",
            "操作频繁",
            "请求频繁",
            "高频",
            "风控",
        ]
        .iter()
        .any(|s| message.contains(s))
            || message
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|s| s == "405" || s == "429")
        {
            return "NCM_METADATA_RATE_LIMITED";
        }
    }
    crate::i18n::pick(
        locale,
        "资料来源未能完成请求",
        "Metadata source could not complete request",
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_only_ncm_rate_limits_and_does_not_publish_provider_messages() {
        for raw in ["NCM_METADATA_RATE_LIMITED", "HTTP 429: hidden", "请求频繁"] {
            assert_eq!(
                provider_failure("ncm", &PluginError::Network(raw.into())),
                "NCM_METADATA_RATE_LIMITED"
            );
            assert_eq!(
                provider_failure("other", &PluginError::Network(raw.into())),
                "资料来源未能完成请求"
            );
        }
        assert_eq!(
            provider_failure("ncm", &PluginError::Network("account 14290".into())),
            "资料来源未能完成请求"
        );
        let open = || PluginError::CircuitOpen("metadata circuit breaker open (9ms remaining)".into());
        assert_eq!(provider_failure("ncm", &open()), "NCM_METADATA_RATE_LIMITED");
        assert_eq!(provider_failure("other", &open()), "资料来源未能完成请求");
    }
}
