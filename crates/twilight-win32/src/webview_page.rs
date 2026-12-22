//! What the WebKit hosts of Linux and macOS share. Neither engine lets an application answer
//! requests for an `https` host, so pages live on the same virtual host under a private scheme and
//! are translated back before the shared policy sees them.
use crate::{locale::active_locale, webview_protocol::*};
use crossbeam_channel::Sender;
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) const PAGE_SCHEME: &str = "twilight-page";

/// `https://host/path` as the page sees it. Loopback wallpaper servers keep their address.
pub(crate) fn page_url(url: &str) -> String {
    match url.strip_prefix("https://") {
        Some(rest) => format!("{PAGE_SCHEME}://{rest}"),
        None => url.into(),
    }
}
/// The address the shared policy was written for.
pub(crate) fn policy_url(url: &str) -> String {
    match url.strip_prefix(PAGE_SCHEME).and_then(|rest| rest.strip_prefix("://")) {
        Some(rest) => format!("https://{rest}"),
        None => url.into(),
    }
}
fn origin_of(url: &str) -> Option<String> {
    url::Url::parse(&policy_url(url)).ok().map(|u| u.origin().ascii_serialization())
}

/// The part of `window.chrome.webview` that Twilight's own scripts use, over WebKit's handler.
/// Pages posted to it in Chromium's shape long before there was a second engine.
pub(crate) const CHANNEL_SCRIPT: &str = r#"(() => {
  const handler = window.webkit?.messageHandlers?.twilight;
  if (!handler || window.__twilightDeliver) return;
  const listeners = new Set();
  const webview = {
    postMessage: value => handler.postMessage(JSON.stringify(value)),
    addEventListener: (type, listener) => { if (type === 'message') listeners.add(listener); },
    removeEventListener: (type, listener) => { if (type === 'message') listeners.delete(listener); }
  };
  Object.defineProperty(window, '__twilightDeliver', { value: data => {
    for (const listener of [...listeners]) { try { listener({ data }); } catch (error) { console.error(error); } }
  } });
  Object.defineProperty(window, 'chrome', { configurable: true, value: { ...window.chrome, webview } });
})();"#;

pub(crate) fn deliver_script(message: &Value) -> String {
    format!("window.__twilightDeliver?.({message})")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Navigation {
    Allow,
    Deny,
    /// Refused here, and opened in the user's browser because they clicked it.
    External,
}
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NavigationKind {
    pub gesture: bool,
    pub new_window: bool,
}
pub(crate) fn blank(url: &str) -> bool {
    matches!(url, "about:blank" | "about:srcdoc")
}

/// What a plugin page may load. Hosts that must not block share it with another thread.
pub(crate) struct ExperienceFiles {
    resources: ExperienceResourceConfig,
    /// Where artwork is found, for pages allowed to see it.
    cover_roots: Option<Vec<std::path::PathBuf>>,
}
impl ExperienceFiles {
    pub fn resource(&self, url: &str, method: &str) -> WallpaperResourceResponse {
        let url = policy_url(url);
        let found = match &self.cover_roots {
            Some(roots) if url::Url::parse(&url).is_ok_and(|u| u.path().starts_with("/_covers/")) => {
                resolve_experience_cover(&self.resources.plugin_id, roots, &url, method)
            }
            _ => resolve_experience_resource(&self.resources, &url, method),
        };
        match found {
            Ok(file) => WallpaperResourceResponse {
                status: 200,
                headers: file.headers.into_iter().map(|(k, v)| (k.into(), v)).collect(),
                body: file.body,
            },
            Err(reject) => refused(reject.status),
        }
    }
}

/// One plugin page: which document is current, whether it completed the handshake, and what may
/// pass between it and the desktop. The engines only carry the messages.
pub(crate) struct ExperienceSession {
    files: Arc<ExperienceFiles>,
    origin: String,
    pub entry_url: String,
    bridge_version: u32,
    permissions: Vec<String>,
    events: Sender<WebViewHostEvent>,
    document: u64,
    pub connected: bool,
    in_flight: usize,
    deadline: Option<Instant>,
}
impl ExperienceSession {
    pub fn new(spec: &IsolatedWebViewSpec, events: Sender<WebViewHostEvent>) -> crate::Win32Result<Self> {
        Ok(Self {
            entry_url: page_url(&experience_entry_url(&spec.plugin_id, &spec.version, &spec.entry_rel)?),
            origin: experience_origin(&spec.plugin_id)?,
            files: Arc::new(ExperienceFiles {
                resources: ExperienceResourceConfig {
                    plugin_id: spec.plugin_id.clone(),
                    version: spec.version.clone(),
                    version_root: spec.version_root.clone(),
                    entry_rel: spec.entry_rel.clone(),
                },
                cover_roots: spec
                    .permissions
                    .iter()
                    .any(|p| matches!(p.as_str(), "library:read" | "player:observe"))
                    .then(|| spec.cover_roots.clone()),
            }),
            bridge_version: spec.bridge_version,
            permissions: spec.permissions.clone(),
            events,
            document: 0,
            connected: false,
            in_flight: 0,
            deadline: None,
        })
    }
    pub fn scripts(&self) -> [String; 2] {
        [CHANNEL_SCRIPT.into(), build_bridge_bootstrap_script(&page_url(&self.origin))]
    }
    pub fn files(&self) -> Arc<ExperienceFiles> {
        self.files.clone()
    }
    pub fn navigation(&self, url: &str, kind: NavigationKind) -> Navigation {
        let own = blank(url) || (url.starts_with(PAGE_SCHEME) && origin_of(url).as_deref() == Some(&self.origin));
        if own && !kind.new_window {
            Navigation::Allow
        } else if kind.gesture && !own {
            Navigation::External
        } else {
            Navigation::Deny
        }
    }
    /// The first load, a reload, or the page moving to another document of its own.
    pub fn document_started(&mut self) {
        self.document = self.document.wrapping_add(1);
        self.connected = false;
        self.in_flight = 0;
        self.deadline = Some(Instant::now() + Duration::from_millis(EXPERIENCE_HANDSHAKE_TIMEOUT_MS));
        let _ = self.events.send(WebViewHostEvent::Connecting);
    }
    pub fn tick(&mut self) {
        if !self.connected && self.deadline.is_some_and(|at| Instant::now() >= at) {
            self.deadline = None;
            self.error(active_locale().l(
                "界面未能连接。可以返回 Twilight Echo 后重试。",
                "Failed to connect to the interface. Return to Twilight Echo and try again.",
            ));
        }
    }
    pub fn error(&self, message: impl Into<String>) {
        let _ = self.events.send(WebViewHostEvent::Error(message.into()));
    }
    #[cfg(target_os = "macos")]
    pub fn closed(&self) {
        let _ = self.events.send(WebViewHostEvent::Closed(None));
    }
    pub fn crashed(&self) {
        self.error(active_locale().l(
            "网页渲染进程异常退出，可重试连接",
            "The page renderer exited unexpectedly; retry connecting",
        ));
    }
    /// Handles one message posted by the page and returns the immediate answer, if there is one.
    pub fn message(&mut self, source: &str, raw: &str) -> Option<Value> {
        if !source.starts_with(PAGE_SCHEME) || origin_of(source).as_deref() != Some(&self.origin) {
            return None;
        }
        let message: Value = serde_json::from_str(raw).ok()?;
        let text = |name: &str| message.get(name).and_then(Value::as_str);
        match text("kind")? {
            "ready" => {
                let version = match parse_guest_bridge_version(&message) {
                    Ok(version) => version,
                    Err(problem) => {
                        self.error(problem);
                        return None;
                    }
                };
                if version != self.bridge_version {
                    self.error(active_locale().l(
                        "界面桥接版本不匹配，请更新插件或宿主。",
                        "Interface bridge version mismatch; please update the plugin or host.",
                    ));
                    return None;
                }
                self.connected = true;
                let _ = self.events.send(WebViewHostEvent::Connected { bridge_version: version });
                Some(json!({"type": "twilight-experience-connect", "bridgeVersion": version}))
            }
            "tone" => {
                let tone = if text("tone") == Some("night") { "night" } else { "day" };
                let _ = self.events.send(WebViewHostEvent::ToneChanged(tone.into()));
                None
            }
            "focus-leave" => {
                let backward = message.get("backward").and_then(Value::as_bool).unwrap_or(false);
                let _ = self.events.send(WebViewHostEvent::MoveFocus { backward });
                None
            }
            "rpc" => {
                let id = message.get("id").and_then(Value::as_i64)?;
                let method = text("method")?;
                if let Err(refusal) = authorize_bridge_request(method, raw.len(), &self.permissions, self.in_flight) {
                    return Some(json!({"kind": "rpc-reply", "id": id, "error": refusal.message}));
                }
                self.in_flight += 1;
                let args = message.get("args").filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
                let _ = self.events.send(WebViewHostEvent::RpcRequest {
                    document: self.document,
                    id,
                    method: method.into(),
                    args,
                });
                None
            }
            _ => None,
        }
    }
    pub fn event(&self, name: &str, mut value: Value) -> Option<Value> {
        if !self.connected {
            return None;
        }
        if matches!(name, "player" | "library" | "queue") {
            map_cover_urls(&mut value, &self.origin);
        }
        self.localize_covers(&mut value);
        Some(json!({"kind": "event", "event": name, "value": value}))
    }
    pub fn reply(&mut self, document: u64, id: i64, value: Option<Value>, error: Option<String>) -> Option<Value> {
        if document != self.document {
            return None;
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        Some(match error {
            Some(error) => json!({"kind": "rpc-reply", "id": id, "error": error}),
            None => {
                let mut value = value.unwrap_or(Value::Null);
                self.localize_covers(&mut value);
                json!({"kind": "rpc-reply", "id": id, "value": value})
            }
        })
    }
    /// The desktop addresses artwork on the policy origin; the page can only load its own.
    fn localize_covers(&self, value: &mut Value) {
        match value {
            Value::Object(object) => object.values_mut().for_each(|v| self.localize_covers(v)),
            Value::Array(items) => items.iter_mut().for_each(|v| self.localize_covers(v)),
            Value::String(url) if url.strip_prefix(&self.origin).is_some_and(|p| p.starts_with("/_covers/")) => {
                *url = page_url(url);
            }
            _ => {}
        }
    }
}

fn refused(status: u16) -> WallpaperResourceResponse {
    WallpaperResourceResponse {
        status,
        headers: vec![
            ("X-Content-Type-Options".into(), "nosniff".into()),
            ("Cache-Control".into(), "no-store".into()),
        ],
        body: vec![],
    }
}

/// Serves a wallpaper's own files; one from a loopback server has none.
pub(crate) fn wallpaper_resource(
    files: Option<&WallpaperResourceProvider>,
    url: &str,
    method: &str,
    range: Option<&str>,
) -> WallpaperResourceResponse {
    files
        .and_then(|provider| provider(&policy_url(url), method, range).ok())
        .unwrap_or_else(|| refused(403))
}

/// One web or scene wallpaper and the script that keeps it in step with its settings.
pub(crate) struct WallpaperSession {
    policy: WallpaperSandboxPolicy,
    resources: Option<WallpaperResourceProvider>,
    layout: crate::wallpaper_engine::ClampedWallpaperLayout,
    scene: bool,
    properties: Value,
    pub interactive: bool,
    paused: bool,
}
pub(crate) const INSPECT_SCRIPT: &str = "({url:location.href,viewport:[innerWidth,innerHeight],state:window.__wp?.getState?.()??null,stats:window.__wpStats?.frame?.()??null,properties:window.__wp?.getProperties?.()??null,fallback:!!document.querySelector('.we-fallback'),background:getComputedStyle(document.body).backgroundColor,attributes:Object.fromEntries([...document.body.attributes].map(a=>[a.name,a.value])),exit:!!document.getElementById('__twilight_we_exit')})";
impl WallpaperSession {
    pub fn new(spec: &WallpaperWebViewSpec) -> crate::Win32Result<Self> {
        if !validate_wallpaper_navigation(&spec.policy, &spec.url) {
            return Err(crate::Win32Error::InvalidArgument(format!(
                "wallpaper URL `{}` rejected by sandbox policy",
                spec.url
            )));
        }
        Ok(Self {
            policy: spec.policy.clone(),
            resources: spec.resources.clone(),
            layout: spec.layout.clone(),
            scene: spec.policy.kind_scene,
            properties: spec.properties.clone(),
            interactive: spec.policy.interactive,
            paused: false,
        })
    }
    pub fn script(&self) -> String {
        wallpaper_page_script(&self.layout, self.scene, self.interactive, &self.properties, self.paused)
    }
    pub fn address(&self, url: &str) -> Option<String> {
        validate_wallpaper_navigation(&self.policy, url)
            .then(|| if self.resources.is_some() { page_url(url) } else { url.into() })
    }
    pub fn navigation(&self, url: &str, kind: NavigationKind) -> Navigation {
        let own = blank(url)
            || (url.starts_with(PAGE_SCHEME) == self.resources.is_some()
                && validate_wallpaper_navigation(&self.policy, &policy_url(url)));
        if own && !kind.new_window { Navigation::Allow } else { Navigation::Deny }
    }
    pub fn files(&self) -> Option<WallpaperResourceProvider> {
        self.resources.clone()
    }
    pub fn is_exit(&self, source: &str, raw: &str) -> bool {
        raw == "\"twilight-wallpaper-exit\"" && validate_wallpaper_navigation(&self.policy, &policy_url(source))
    }
    /// Applies a setting; true when the page has to run [`Self::script`] again.
    pub fn apply(&mut self, command: &WallpaperWebViewCommand) -> bool {
        match command {
            WallpaperWebViewCommand::SetLayout { layout, kind_scene } => {
                self.layout = layout.clone();
                self.scene = *kind_scene;
            }
            WallpaperWebViewCommand::SetPaused(paused) => self.paused = *paused,
            WallpaperWebViewCommand::SetProperties(properties) => self.properties = properties.clone(),
            WallpaperWebViewCommand::SetInteractive { interactive, .. } => self.interactive = *interactive && !self.scene,
            _ => return false,
        }
        true
    }
    pub fn scene(&self) -> bool {
        self.scene
    }
    pub fn crash_message() -> String {
        active_locale().l("壁纸网页渲染进程异常退出", "The wallpaper page renderer exited unexpectedly").into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(root: &std::path::Path) -> (ExperienceSession, crossbeam_channel::Receiver<WebViewHostEvent>) {
        std::fs::create_dir_all(root.join("ui")).unwrap();
        std::fs::write(root.join("ui/index.html"), "<p>page</p>").unwrap();
        let (tx, rx) = crossbeam_channel::unbounded();
        let spec = IsolatedWebViewSpec {
            title: "t".into(),
            plugin_id: "com.example.Page".into(),
            experience_id: "page".into(),
            version: "1.0.0".into(),
            version_root: root.into(),
            entry_rel: "ui/index.html".into(),
            bridge_version: 1,
            permissions: vec!["player:observe".into()],
            width: 640,
            height: 480,
            embedded: None,
            cover_roots: vec![],
        };
        (ExperienceSession::new(&spec, tx).unwrap(), rx)
    }
    const PAGE: &str = "twilight-page://com.example.page.plugin-ui.twilight.local/1.0.0/ui/index.html";

    #[test]
    fn a_page_is_served_and_kept_on_its_own_private_origin() {
        let dir = tempfile::tempdir().unwrap();
        let (session, _events) = session(dir.path());
        assert_eq!(session.entry_url, PAGE);
        let files = session.files();
        let page = files.resource(PAGE, "GET");
        assert_eq!((page.status, page.body.as_slice()), (200, b"<p>page</p>".as_slice()));
        assert!(page.headers.iter().any(|(k, v)| k == "Content-Security-Policy" && v == EXPERIENCE_CSP));
        assert_eq!(files.resource(&PAGE.replace("index.html", "missing.js"), "GET").status, 404);
        assert_eq!(files.resource(PAGE, "POST").status, 405);
        assert_eq!(files.resource(&PAGE.replace("com.example.page", "com.example.other"), "GET").status, 403);

        let click = NavigationKind { gesture: true, new_window: false };
        let window = NavigationKind { gesture: true, new_window: true };
        assert_eq!(session.navigation(PAGE, Default::default()), Navigation::Allow);
        assert_eq!(session.navigation(PAGE, window), Navigation::Deny);
        assert_eq!(session.navigation("https://example.com/", Default::default()), Navigation::Deny);
        assert_eq!(session.navigation("https://example.com/", click), Navigation::External);
        // The policy address itself is not reachable from the page.
        assert_eq!(session.navigation(&policy_url(PAGE), Default::default()), Navigation::Deny);
        assert_eq!(session.navigation("file:///etc/passwd", Default::default()), Navigation::Deny);
    }

    #[test]
    fn replies_reach_only_the_document_that_asked() {
        let dir = tempfile::tempdir().unwrap();
        let (mut session, events) = session(dir.path());
        session.document_started();
        assert!(session.event("player", Value::Null).is_none(), "nothing is pushed before the handshake");
        assert!(session.message("https://example.com/", r#"{"kind":"ready","bridgeVersion":1}"#).is_none());
        assert!(!session.connected);
        let hello = session.message(PAGE, r#"{"kind":"ready","bridgeVersion":1}"#).unwrap();
        assert_eq!(hello["type"], "twilight-experience-connect");
        let denied = session.message(PAGE, r#"{"kind":"rpc","id":1,"method":"player.play"}"#).unwrap();
        assert!(denied["error"].as_str().unwrap().contains("player.play"));
        assert!(session.message(PAGE, r#"{"kind":"rpc","id":2,"method":"player.state"}"#).is_none());
        let document = events
            .try_iter()
            .find_map(|e| match e {
                WebViewHostEvent::RpcRequest { document, id: 2, .. } => Some(document),
                _ => None,
            })
            .unwrap();
        let cover = json!({"coverUrl": "https://com.example.page.plugin-ui.twilight.local/_covers/a.png"});
        let reply = session.reply(document, 2, Some(cover), None).unwrap();
        assert_eq!(reply["value"]["coverUrl"], "twilight-page://com.example.page.plugin-ui.twilight.local/_covers/a.png");
        let pushed = session.event("player", json!({"cover": "cover://b.png"})).unwrap();
        assert_eq!(pushed["value"]["cover"], "twilight-page://com.example.page.plugin-ui.twilight.local/_covers/b.png");
        session.document_started();
        assert!(session.reply(document, 2, None, None).is_none(), "a reloaded page never sees old answers");
    }
}
