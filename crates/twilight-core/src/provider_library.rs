//! Library provider selection and account-bound playlists for the desktop library tab.
use super::TwilightRuntime;
use crate::{CoreError, CoreResult};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};
use twilight_media::atomic_json::{
    JsonFileLoadResult, JsonFileOptions, load_json_file_with_backup, write_json_value_atomic,
};
#[path="ncm_library_sections.rs"] mod ncm_sections;
#[path="recent_history.rs"] mod recent_history;
pub use ncm_sections::{NcmShelf,NcmSongs,RecentViewOptions};
fn order_opts(locale: crate::i18n::AppLocale) -> JsonFileOptions<'static> {
    JsonFileOptions {
        label: crate::i18n::pick(locale, "在线歌单排序", "Online playlist order"),
        max_bytes: 8 * 1024 * 1024,
    }
}
type Orders = BTreeMap<String, Vec<String>>;
fn orders(path: &Path, locale: crate::i18n::AppLocale) -> CoreResult<Orders> {
    let opts = order_opts(locale);
    Ok(
        match load_json_file_with_backup::<Orders, _>(path, opts, |_| true)? {
            JsonFileLoadResult::Missing => Orders::new(),
            JsonFileLoadResult::Loaded(v) | JsonFileLoadResult::Recovered { value: v, .. } => v,
        },
    )
}
fn key(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string())
}
/// The saved order belongs to one account of one provider.
fn order_key(provider: &str, profile: &Value) -> String {
    let account = crate::provider_profile::account_id(profile).unwrap_or_else(|| "guest".into());
    format!("{provider}:{account}")
}
/// Sorts `playlists` the way the listener arranged them in the library; new ones go last.
pub(crate) fn apply_saved_order(
    app: &crate::AppCore,
    provider: &str,
    profile: &Value,
    playlists: &mut [Value],
) -> CoreResult<()> {
    let path = app.paths().data_dir.join("streaming-playlist-order.json");
    let mut doc = orders(&path, app.resolved_locale())?;
    if let Some(ids) = doc.remove(&order_key(provider, profile)) {
        let by_id: BTreeMap<_, _> = ids.into_iter().enumerate().map(|(i, id)| (id, i)).collect();
        playlists.sort_by_key(|v| by_id.get(&key(&v["id"])).copied().unwrap_or(usize::MAX));
    }
    Ok(())
}
use std::sync::{Arc, atomic::AtomicBool};
use twilight_plugins::types::{
    TwilightMediaProviderCapability as Cap, TwilightMediaProviderRegistration as Provider,
};

#[derive(Clone, Debug)]
pub struct ProviderLibrary {
    pub options: Vec<Provider>,
    pub active: Option<Provider>,
    pub logged_in: bool,
    pub profile: Value,
    pub liked: Value,
    pub liked_playlists: Vec<Value>,
    pub playlists: Vec<Value>,
    pub error: Option<String>,
    pub order_error: Option<String>,
    context: String,
}
impl ProviderLibrary {
    /// In-memory key only. Keep the principal separate from the plugin's storage epoch.
    pub fn playlist_cache_context(&self) -> Option<String> {
        let p = self.active.as_ref()?;
        (self.logged_in && self.error.is_none() && !self.context.is_empty()).then(|| {
            json!([p.plugin_id, p.id, self.context, self.account()]).to_string()
        })
    }

    pub fn active_supports(&self, method: &str) -> bool {
        self.logged_in
            && self
                .active
                .as_ref()
                .is_some_and(|p| p.supported_methods.iter().any(|m| m == method))
    }
    pub fn select_liked_playlist(&mut self, index: usize) -> bool {
        let Some(chosen) = self.liked_playlists.get(index).cloned() else {
            return false;
        };
        self.liked = chosen;
        true
    }
    fn account(&self) -> String {
        order_key(self.active.as_ref().map_or("", |p| &p.id), &self.profile)
    }
    pub fn move_playlist(&mut self, rt: &TwilightRuntime, from: &str, to: &str) {
        let index = |id: &str| self.playlists.iter().position(|p| key(&p["id"]) == id);
        let (Some(a), Some(b)) = (index(from), index(to)) else {
            return;
        };
        if a == b {
            return;
        }
        let item = self.playlists.remove(a);
        self.playlists.insert(b, item);
        let path = rt
            .app
            .paths()
            .data_dir
            .join("streaming-playlist-order.json");
        let locale = rt.app.resolved_locale();
        let result = (|| -> CoreResult<()> {
            let mut doc = orders(&path, locale)?;
            doc.insert(
                self.account(),
                self.playlists.iter().map(|p| key(&p["id"])).collect(),
            );
            write_json_value_atomic(&path, &doc, order_opts(locale), |_| true)?;
            Ok(())
        })();
        self.order_error = result.err().map(|_| {
            crate::i18n::pick(
                locale,
                "顺序已调整，但无法保存；重启后将恢复原顺序",
                "Order adjusted, but failed to save; original order will restore on restart",
            )
            .into()
        });
    }
    pub fn playlist_source(&self, playlist: &Value, force: bool) -> CoreResult<Value> {
        self.playlist_source_for(playlist, force, crate::i18n::AppLocale::ZhCn)
    }
    pub fn playlist_source_for(
        &self,
        playlist: &Value,
        force: bool,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Value> {
        let p = self
            .active
            .as_ref()
            .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "未选择音源", "No audio source selected").into()))?;
        let id = &playlist["id"];
        if !(id.is_string() || id.is_number()) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "歌单标识无效",
                "Invalid playlist ID",
            )));
        }
        collection_source_for(p, "playlists", id, force, locale)
    }
}
pub(super) fn collection_source(
    p: &Provider,
    kind: &str,
    id: &Value,
    force: bool,
) -> CoreResult<Value> {
    collection_source_for(p, kind, id, force, crate::i18n::AppLocale::ZhCn)
}
pub(super) fn collection_source_for(
    p: &Provider,
    kind: &str,
    id: &Value,
    force: bool,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Value> {
    let has = |m: &str| p.supported_methods.iter().any(|s| s == m);
    let mut src = match kind {
        "playlists" if has("fetchPlaylistTracksPage") => {
            json!({"method":"fetchPlaylistTracksPage","args":[id,0,200,force],"paging":{"offsetArg":1,"limitArg":2}})
        }
        "playlists" if has("fetchPlaylistTracks") => {
            json!({"method":"fetchPlaylistTracks","args":[id,force]})
        }
        "albums" if has("fetchAlbumTracks") => json!({"method":"fetchAlbumTracks","args":[id]}),
        "artists" if has("fetchArtistTopSongs") => {
            json!({"method":"fetchArtistTopSongs","args":[id]})
        }
        _ => {
            return Err(CoreError::NotFound(
                crate::i18n::pick(
                    locale,
                    "当前音源不支持此详情",
                    "Current audio source does not support this detail",
                )
                .into(),
            ));
        }
    };
    src["providerId"] = p.id.clone().into();
    Ok(src)
}
impl TwilightRuntime {
    pub async fn provider_library(
        &self,
        preferred: Option<String>,
        force: bool,
        cancel: Arc<AtomicBool>,
    ) -> CoreResult<ProviderLibrary> {
        self.provider_library_with_selection(preferred,force,cancel,|_|{}).await
    }

    /// Publish the real selected registration before its account/library RPC completes.
    /// The view can describe the in-flight source without guessing from an identifier.
    pub async fn provider_library_with_selection(&self,preferred:Option<String>,force:bool,cancel:Arc<AtomicBool>,
        on_selected:impl FnOnce(&ProviderLibrary)+Send)->CoreResult<ProviderLibrary>{
        let (providers, warnings) = self.collection_sources(cancel.clone()).await?;
        let options = providers
            .into_iter()
            .filter(|p| {
                p.capabilities.contains(&Cap::Library)
                    && p.ui.as_ref().and_then(|u| u.streaming_library_tab) != Some(false)
                    && (p.id == "ncm"
                        || p.supported_methods.iter().any(|s| s == "fetchUserLibrary"))
            })
            .collect::<Vec<_>>();
        let pref =
            preferred.unwrap_or_else(|| self.app.settings().snapshot().streaming_active_provider);
        let active = options
            .iter()
            .find(|p| p.id == pref)
            .or(options.first())
            .cloned();
        let mut lib = ProviderLibrary {
            options,
            active,
            profile: Value::Null,
            liked: Value::Null,
            liked_playlists: Vec::new(),
            logged_in: false,
            playlists: Vec::new(),
            error: None,
            order_error: None,
            context: String::new(),
        };
        on_selected(&lib);
        let Some(p) = lib.active.clone() else {
            lib.error = warnings.into_iter().next();
            return Ok(lib);
        };
        let locale = self.app.resolved_locale();
        let result: CoreResult<()> = async {
            let (_, stamp) = self
                .plugin_manager
                .browse_identity(&p.id)
                .await?
                .ok_or_else(|| CoreError::NotFound(crate::i18n::pick(locale, "音源不可用", "Audio source is unavailable").into()))?;
            lib.context = stamp;
            if p.capabilities.contains(&Cap::Login) {
                if p.supported_methods.iter().any(|s| s == "checkLogin") {
                    let auth = self
                        .plugin_manager
                        .invoke_provider(&p.plugin_id, &p.id, "checkLogin", &[], None)
                        .await?;
                    lib.logged_in = auth["loggedIn"] == true;
                    lib.profile = auth["profile"].clone();
                }
            } else {
                lib.logged_in = true
            }
            if lib.logged_in {
                let data = self
                    .plugin_manager
                    .invoke_provider(
                        &p.plugin_id,
                        &p.id,
                        "fetchUserLibrary",
                        &[json!(force)],
                        None,
                    )
                    .await?;
                lib.playlists = serde_json::from_value(data["playlists"].clone()).unwrap_or_default();
                let folders: Vec<Value> =
                    serde_json::from_value(data["likedPlaylists"].clone()).unwrap_or_default();
                lib.liked = data["likedPlaylist"].clone();
                lib.liked_playlists = if !folders.is_empty() {
                    folders
                } else if lib.liked.is_object() {
                    vec![lib.liked.clone()]
                } else {
                    Vec::new()
                };
                if lib.liked.is_null() {
                    if let Some(first) = lib.liked_playlists.first() {
                        lib.liked = first.clone();
                    }
                }
            }
            if !self
                .plugin_manager
                .browse_identity(&p.id)
                .await?
                .is_some_and(|(_, s)| s == lib.context)
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "账号已变化，请重新打开音乐库",
                        "Account changed; please reopen Library",
                    )
                    .into(),
                ));
            }
            Ok(())
        }
        .await;
        if let Err(e) = result {
            lib.profile = Value::Null;
            lib.liked = Value::Null;
            lib.liked_playlists.clear();
            lib.playlists.clear();
            lib.error = Some(e.to_string());
        }
        if !lib.playlists.is_empty()
            && apply_saved_order(&self.app, &p.id, &lib.profile, &mut lib.playlists).is_err()
        {
            lib.order_error = Some(
                crate::i18n::pick(
                    locale,
                    "无法读取已保存的顺序，当前使用默认顺序",
                    "Unable to read saved order; using default order",
                )
                .into(),
            )
        }
        Ok(lib)
    }
    /// Whether a library read earlier still belongs to the same source and account.
    pub async fn library_is_current(&self, lib: &ProviderLibrary) -> bool {
        let Some(p) = &lib.active else { return false };
        self.plugin_manager
            .browse_identity(&p.id)
            .await
            .is_ok_and(|v| v.is_some_and(|(_, stamp)| stamp == lib.context))
    }
    pub async fn open_library_playlist(
        &self,
        lib: &ProviderLibrary,
        list: &Value,
        force: bool,
        cancel: &AtomicBool,
    ) -> CoreResult<super::ProviderBrowseWindow> {
        let src = lib.playlist_source(list, force)?;
        self.open_browse_for(src, Some(&lib.context), cancel).await
    }
}
