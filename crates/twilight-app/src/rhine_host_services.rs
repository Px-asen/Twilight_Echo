//! Native adapters for the experience service contract. Each open experience owns its references.
use super::*;
use serde_json::{Value, json};
use std::collections::VecDeque;
use twilight_core::twilight_network::{NetworkEntry, NetworkEntryKind};

#[path = "rhine_host_services/audio.rs"]
mod audio;
#[path = "rhine_host_services/media.rs"]
mod media;
#[path = "rhine_host_services/ui.rs"]
mod ui;
pub(super) use ui::handle_ui;

/// Remember source snapshots already read from the user's saved playlists or queue.
pub(super) async fn remember_saved_tracks(
    rt: &TwilightRuntime,
    state: &ServicesState,
    tracks: &[Value],
) -> Result<(), String> {
    let providers = rt.list_providers().await;
    for provider in providers {
        let Some(generation) = rt
            .plugin_manager()
            .account_generation(&provider.plugin_id, &provider.id)
            .await
        else {
            continue;
        };
        let rows = tracks
            .iter()
            .filter(|track| {
                track["source"].as_str() == Some(provider.id.as_str())
                    || track["id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with(&format!("{}:", provider.id)))
            })
            .cloned()
            .collect::<Vec<_>>();
        media::remember(state, &provider.id, generation, &rows)?;
    }
    Ok(())
}

#[derive(Default, Debug)]
pub(super) struct ServicesState {
    html_owner: Option<HtmlOwner>,
    closed: std::sync::atomic::AtomicBool,
    tracks: parking_lot::Mutex<VecDeque<(String, String, u64, Value)>>,
    entries: parking_lot::Mutex<VecDeque<NetworkEntry>>,
    mutation: tokio::sync::Mutex<()>,
    network_revision: std::sync::atomic::AtomicU64,
    network_jobs: parking_lot::Mutex<Vec<Value>>,
}

#[derive(Debug)]
struct HtmlOwner {
    mount_id: u64,
    plugin_id: String,
    permissions: Vec<String>,
}

impl ServicesState {
    pub(super) fn for_html(mount_id: u64, plugin_id: String, permissions: Vec<String>) -> Self {
        Self { html_owner: Some(HtmlOwner { mount_id, plugin_id, permissions }), ..Self::default() }
    }
    pub(super) fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::Release);
    }
    fn check_open(&self) -> Result<(), String> {
        if self.closed.load(std::sync::atomic::Ordering::Acquire) { Err("体验会话已关闭".into()) } else { Ok(()) }
    }
    async fn authorize(&self, rt: &TwilightRuntime, permission: twilight_core::twilight_plugins::TwilightPluginPermission) -> Result<(), String> {
        self.check_open()?;
        if let Some(owner) = &self.html_owner {
            let current = rt.list_plugins().await.into_iter().find(|p| p.enabled && p.manifest.id == owner.plugin_id)
                .ok_or("扩展已停用或移除")?;
            if !owner.permissions.iter().any(|p| p == permission.as_str()) || !current.manifest.permissions.contains(&permission) {
                return Err(format!("体验缺少 {} 权限", permission.as_str()));
            }
        } else {
            rt.authorize_rhine(permission).await.map_err(err)?;
        }
        self.check_open()
    }
}

#[derive(Clone, Debug)]
pub(super) struct UiRequest {
    pub method: String,
    pub args: Value,
    pub session: Arc<ServicesState>,
    reply: Arc<parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<Result<Value, String>>>>>,
}
impl UiRequest {
    pub(super) fn finish(&self, result: Result<Value, String>) {
        if let Some(reply) = self.reply.lock().take() {
            let _ = reply.send(result);
        }
    }
}

pub(super) const METHODS: &[&str] = &[
    "online.providers",
    "online.search",
    "online.login",
    "online.qr",
    "online.qrStatus",
    "online.logout",
    "online.library",
    "online.playlist",
    "online.recommendations",
    "online.cloud",
    "downloads.list",
    "downloads.create",
    "downloads.cancel",
    "downloads.retry",
    "radio.list",
    "radio.add",
    "radio.remove",
    "radio.import",
    "radio.search",
    "radio.play",
    "podcasts.list",
    "podcasts.episodes",
    "podcasts.subscribe",
    "podcasts.remove",
    "podcasts.refresh",
    "podcasts.play",
    "network.profiles",
    "network.create",
    "network.remove",
    "network.test",
    "network.browse",
    "network.library",
    "network.scan",
    "network.play",
    "stats.read",
    "diagnostics.status",
    "diagnostics.mark",
    "diagnostics.export",
    "plugins.list",
    "plugins.catalog",
    "plugins.enable",
    "plugins.disable",
    "plugins.install",
    "plugins.uninstall",
    "plugins.update",
    "audio.read",
    "audio.processing",
    "audio.output",
    "dsp.read",
    "dsp.create",
    "dsp.apply",
    "dsp.node",
    "dsp.import",
    "dsp.export",
    "themes.list",
    "themes.create",
    "themes.import",
    "themes.read",
    "themes.edit",
    "themes.export",
    "themes.apply",
    "window.mini",
    "window.tray",
    "window.lyrics",
    "host.panel",
    "host.fullscreen",
    "files.export",
];

pub(super) async fn dispatch(
    rt: Arc<TwilightRuntime>,
    state: Arc<ServicesState>,
    method: &str,
    args: Value,
    eq: SharedEventQueue,
) -> Option<Result<Value, String>> {
    if let Err(error) = state.check_open() { return Some(Err(error)); }
    if matches!(
        method,
        "player.play" | "player.setQueue" | "library.favorite" | "library.addToPlaylist"
    ) {
        if let Some(result) = media::remote_action(&rt, &state, method, &args).await {
            return Some(result);
        }
    }
    if !METHODS.contains(&method) {
        return None;
    }
    Some(
        async {
            state.check_open()?;
            // Root authenticates the method; adapters also enforce dependent permissions.
            if matches!(method, "radio.play" | "podcasts.play" | "network.play") {
                state.authorize(&rt,
                    twilight_core::twilight_plugins::TwilightPluginPermission::PlayerControl,
                )
                .await
                .map_err(err)?;
            }
            if method == "downloads.create" {
                state.authorize(&rt,
                    twilight_core::twilight_plugins::TwilightPluginPermission::Network,
                )
                .await
                .map_err(err)?;
            }
            if method == "host.panel" && args["name"] == "plugins" {
                state.authorize(&rt,
                    twilight_core::twilight_plugins::TwilightPluginPermission::PluginsManage,
                )
                .await
                .map_err(err)?;
            }
            if method == "themes.apply" {
                state.authorize(&rt, twilight_core::twilight_plugins::TwilightPluginPermission::AppSettings).await?;
            }
            if method == "podcasts.subscribe" {
                state.authorize(&rt, twilight_core::twilight_plugins::TwilightPluginPermission::Network).await?;
            }
            if method.starts_with("audio.")
                || matches!(method, "dsp.read" | "dsp.create" | "dsp.apply" | "dsp.node")
            {
                let _lane = state.mutation.lock().await;
                let method = method.to_owned();
                return tokio::task::spawn_blocking(move || audio::dispatch(&rt, &method, &args))
                    .await
                    .map_err(err)?;
            }
            if method.starts_with("themes.")
                || method.starts_with("window.")
                || matches!(
                    method,
                    "host.panel"
                        | "host.fullscreen"
                        | "dsp.import"
                        | "dsp.export"
                        | "diagnostics.export"
                        | "plugins.install"
                        | "plugins.update"
                        | "files.export"
                )
            {
                let (tx, rx) = tokio::sync::oneshot::channel();
                push_event(
                    &eq,
                    AppEvent::RhineHostUi(UiRequest {
                        method: method.into(),
                        args,
                        session: state.clone(),
                        reply: Arc::new(parking_lot::Mutex::new(Some(tx))),
                    }),
                );
                return rx.await.map_err(|_| "体验会话已关闭".to_string())?;
            }
            media::dispatch(&rt, &state, method, &args).await
        }
        .await,
    )
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn text<'a>(args: &'a Value, key: &str, max: usize) -> Result<&'a str, String> {
    args[key]
        .as_str()
        .filter(|v| v.encode_utf16().count() <= max)
        .ok_or_else(|| format!("无效的文本参数：{key}"))
}
fn optional_text<'a>(
    args: &'a Value,
    key: &str,
    fallback: &'a str,
    max: usize,
) -> Result<&'a str, String> {
    if args.get(key).is_none_or(Value::is_null) {
        Ok(fallback)
    } else {
        text(args, key, max)
    }
}
fn value<T: serde::Serialize>(v: T) -> Result<Value, String> {
    serde_json::to_value(v).map_err(err)
}
fn offset(args: &Value) -> Result<u64, String> {
    if args.get("offset").is_none_or(Value::is_null) {
        return Ok(0);
    }
    args["offset"]
        .as_f64()
        .filter(|x| x.is_finite() && (0.0..=100_000.0).contains(x))
        .map(|x| x as u64)
        .ok_or_else(|| "分页位置超出范围".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_limit_matches_javascript_utf16_and_offset_rejects_negative() {
        assert!(text(&json!({"q":"😀"}), "q", 1).is_err());
        assert!(text(&json!({"q":"😀"}), "q", 2).is_ok());
        assert!(offset(&json!({"offset":-1})).is_err());
        assert_eq!(offset(&json!({})).unwrap(), 0);
    }
    #[test]
    fn response_can_only_finish_once() {
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let req = UiRequest {
            method: "test".into(),
            args: Value::Null,
            session: Arc::default(),
            reply: Arc::new(parking_lot::Mutex::new(Some(tx))),
        };
        req.clone().finish(Ok(json!({"saved":true})));
        req.finish(Err("duplicate".into()));
        assert_eq!(rx.try_recv().unwrap().unwrap(), json!({"saved":true}));
    }

    #[tokio::test]
    async fn html_services_use_the_calling_plugin_and_stop_after_close() {
        let temp=tempfile::tempdir().unwrap();
        let root=temp.path().join("plugins");let package=root.join("generic");
        std::fs::create_dir_all(package.join("ui")).unwrap();
        let id="com.example.service-owner";
        let permissions=vec!["ui:inject".to_owned(),"network".to_owned(),"library:read".to_owned()];
        std::fs::write(package.join("ui/index.html"),"<!doctype html>").unwrap();
        std::fs::write(package.join("plugin.json"),json!({"id":id,"name":"Generic fixture","version":"1.0.0","description":"Host services","author":"Test","license":"MIT","type":["ui"],"apiVersion":4,"engines":{"twilightEcho":">=1.3.1-preview"},"permissions":permissions,"contributes":{"experiences":[{"id":"main","name":"Main","entry":"ui/index.html","bridgeVersion":2}]}}).to_string()).unwrap();
        let mut config=twilight_core::TwilightRuntimeConfig::isolated(temp.path().join("profile"),None);
        config.bundled_plugins_dir=Some(root);
        let rt=TwilightRuntime::new(config).unwrap();rt.plugin_manager().discover_plugins().await.unwrap();
        let state=Arc::new(ServicesState::for_html(1,id.into(),permissions));
        let events: SharedEventQueue = Arc::default();
        for method in ["online.providers","radio.list","podcasts.list","network.profiles","downloads.list","stats.read"] {
            assert!(dispatch(rt.clone(),state.clone(),method,json!({}),events.clone()).await.unwrap().is_ok(),"{method}");
        }
        let denied=dispatch(rt.clone(),state.clone(),"radio.play",json!({"id":"missing"}),events.clone()).await.unwrap().unwrap_err();
        assert!(denied.contains("player:control"),"{denied}");
        state.close();
        assert!(dispatch(rt.clone(),state,"radio.list",json!({}),events).await.unwrap().is_err());
        rt.shutdown_async().await.unwrap();
    }
}
