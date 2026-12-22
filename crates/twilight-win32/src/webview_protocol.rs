//! Shared resource, RPC and sandbox policy for all desktop browser hosts.
use crate::error::{Win32Error, Win32Result};
use crate::locale::active_locale;
use crate::wallpaper_engine::{ClampedWallpaperLayout, WallpaperFit, WallpaperQuality};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use crossbeam_channel::{Receiver, Sender};
use serde_json::Value;
pub const EXPERIENCE_VIRTUAL_HOST_SUFFIX: &str = "plugin-ui.twilight.local";
pub const EXPERIENCE_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; media-src 'self'; worker-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";
pub const MAX_EXPERIENCE_IN_FLIGHT: usize = 16;
pub const DEFAULT_EXPERIENCE_REQUEST_LIMIT: usize = 256 * 1024;
pub const MEDIUM_EXPERIENCE_REQUEST_LIMIT: usize = 5 * 1024 * 1024;
pub const LARGE_EXPERIENCE_REQUEST_LIMIT: usize = 17 * 1024 * 1024;
pub const EXPERIENCE_HANDSHAKE_TIMEOUT_MS: u64 = 20_000;
pub(super) const MAX_EXPERIENCE_ASSET_BYTES: u64 = 64 * 1024 * 1024;

// ============================================================================
// Pure-Rust Security & Policy Core (100% testable without WebView2 GUI)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperienceResourceConfig {
    pub plugin_id: String,
    pub version: String,
    pub version_root: PathBuf,
    pub entry_rel: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedResource {
    pub file_path: PathBuf,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceReject {
    pub status: u16,
    pub reason: String,
}

pub fn validate_plugin_id(plugin_id: &str) -> bool {
    let bytes = plugin_id.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn validate_experience_entry_rel(entry_rel: &str) -> bool {
    if entry_rel.is_empty() || entry_rel.starts_with('/') || entry_rel.contains(['\\', '\0', ':'])
    {
        return false;
    }
    let Some(stem_and_dirs) = entry_rel.strip_suffix(".html") else {
        return false;
    };
    if stem_and_dirs.is_empty() || stem_and_dirs.ends_with('/') {
        return false;
    }
    for seg in stem_and_dirs.split('/') {
        if seg.is_empty()
            || !seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return false;
        }
    }
    true
}

pub fn experience_host_name(plugin_id: &str) -> Win32Result<String> {
    if !validate_plugin_id(plugin_id) {
        return Err(Win32Error::InvalidArgument(format!(
            "invalid plugin id `{plugin_id}`"
        )));
    }
    Ok(format!(
        "{}.{}",
        plugin_id.to_ascii_lowercase(),
        EXPERIENCE_VIRTUAL_HOST_SUFFIX
    ))
}

pub fn experience_origin(plugin_id: &str) -> Win32Result<String> {
    Ok(format!("https://{}", experience_host_name(plugin_id)?))
}

pub fn experience_entry_url(plugin_id: &str, version: &str, entry_rel: &str) -> Win32Result<String> {
    if version.is_empty()
        || version == "."
        || version == ".."
        || version.contains(['/', '\\', ':', '\0'])
    {
        return Err(Win32Error::InvalidArgument(format!(
            "invalid plugin version `{version}`"
        )));
    }
    if !validate_experience_entry_rel(entry_rel) {
        return Err(Win32Error::InvalidArgument(format!(
            "invalid experience entry `{entry_rel}`"
        )));
    }
    let origin = experience_origin(plugin_id)?;
    let encoded_ver: String = url::form_urlencoded::byte_serialize(version.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    Ok(format!("{origin}/{encoded_ver}/{entry_rel}"))
}

pub fn mime_for_experience_path(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "html" => Some("text/html; charset=utf-8"),
        "js" | "mjs" => Some("application/javascript; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "json" => Some("application/json; charset=utf-8"),
        "glb" => Some("model/gltf-binary"),
        "woff2" => Some("font/woff2"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "ogg" => Some("audio/ogg"),
        "txt" => Some("text/plain; charset=utf-8"),
        "pdf" => Some("application/pdf"),
        _ => None,
    }
}

pub(super) fn percent_decode_segment(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub(super) fn contains_no_symlinks(root: &Path, target: &Path) -> Result<bool, std::io::Error> {
    let rel = target
        .strip_prefix(root)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "outside root"))?;
    let mut cursor = root.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                cursor.push(seg);
                let meta = fs::symlink_metadata(&cursor)?;
                if meta.file_type().is_symlink() {
                    return Ok(false);
                }
            }
            Component::CurDir => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

pub fn resolve_experience_resource(
    cfg: &ExperienceResourceConfig,
    request_url: &str,
    method: &str,
) -> Result<ResolvedResource, ResourceReject> {
    let method_upper = method.trim().to_ascii_uppercase();
    if method_upper != "GET" && method_upper != "HEAD" {
        return Err(ResourceReject {
            status: 405,
            reason: "Method not allowed".into(),
        });
    }
    if request_url.contains(['\\', '\0']) {
        return Err(ResourceReject {
            status: 403,
            reason: "Forbidden path character".into(),
        });
    }
    let expected_host = experience_host_name(&cfg.plugin_id).map_err(|e| ResourceReject {
        status: 403,
        reason: e.to_string(),
    })?;
    if !validate_experience_entry_rel(&cfg.entry_rel) {
        return Err(ResourceReject {
            status: 403,
            reason: "Invalid entry path".into(),
        });
    }

    let parsed = url::Url::parse(request_url).map_err(|_| ResourceReject {
        status: 400,
        reason: "Malformed URL".into(),
    })?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.host_str() != Some(expected_host.as_str())
    {
        return Err(ResourceReject {
            status: 403,
            reason: "Origin mismatch".into(),
        });
    }

    let raw_path = parsed.path();
    let lower_raw_path = raw_path.to_ascii_lowercase();
    if lower_raw_path.contains("%2f")
        || lower_raw_path.contains("%5c")
        || lower_raw_path.contains("%00")
    {
        return Err(ResourceReject {
            status: 403,
            reason: "Encoded separator or null byte rejected".into(),
        });
    }

    let raw_trimmed = raw_path.strip_prefix('/').unwrap_or(raw_path);
    let mut segments = Vec::new();
    for seg in raw_trimmed.split('/') {
        let decoded = percent_decode_segment(seg).ok_or_else(|| ResourceReject {
            status: 400,
            reason: "Invalid percent encoding".into(),
        })?;
        if decoded.is_empty()
            || decoded == "."
            || decoded == ".."
            || decoded.contains(['/', '\\', ':', '\0'])
        {
            return Err(ResourceReject {
                status: 403,
                reason: "Unsafe path segment".into(),
            });
        }
        segments.push(decoded);
    }
    if segments.len() < 2 || segments[0] != cfg.version {
        return Err(ResourceReject {
            status: 404,
            reason: "Version or resource path mismatch".into(),
        });
    }

    let canonical_root = fs::canonicalize(&cfg.version_root).map_err(|_| ResourceReject {
        status: 404,
        reason: "Plugin version root unavailable".into(),
    })?;
    let entry_parent_rel = Path::new(&cfg.entry_rel)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let entry_dir_joined = if entry_parent_rel.as_os_str().is_empty() {
        cfg.version_root.clone()
    } else {
        cfg.version_root.join(entry_parent_rel)
    };
    match contains_no_symlinks(&cfg.version_root, &entry_dir_joined) {
        Ok(true) => {}
        Ok(false) => {
            return Err(ResourceReject {
                status: 403,
                reason: "Symlink in entry directory".into(),
            });
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(ResourceReject {
                status: 404,
                reason: "Experience directory unavailable".into(),
            });
        }
        Err(_) => {
            return Err(ResourceReject {
                status: 403,
                reason: "Entry directory containment check failed".into(),
            });
        }
    }
    let canonical_entry_dir = fs::canonicalize(&entry_dir_joined).map_err(|_| ResourceReject {
        status: 404,
        reason: "Experience directory unavailable".into(),
    })?;
    if !canonical_entry_dir.starts_with(&canonical_root) {
        return Err(ResourceReject {
            status: 403,
            reason: "Entry directory escapes plugin root".into(),
        });
    }

    let mut candidate = cfg.version_root.clone();
    for seg in &segments[1..] {
        candidate.push(seg);
    }
    match contains_no_symlinks(&cfg.version_root, &candidate) {
        Ok(true) => {}
        Ok(false) => {
            return Err(ResourceReject {
                status: 403,
                reason: "Symlink containment violation".into(),
            });
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if !candidate.starts_with(&entry_dir_joined) {
                return Err(ResourceReject {
                    status: 403,
                    reason: "Path escapes experience directory".into(),
                });
            }
            return Err(ResourceReject {
                status: 404,
                reason: "Resource not found".into(),
            });
        }
        Err(_) => {
            return Err(ResourceReject {
                status: 403,
                reason: "Symlink containment violation".into(),
            });
        }
    }
    let canonical_file = fs::canonicalize(&candidate).map_err(|_| ResourceReject {
        status: 404,
        reason: "Resource not found".into(),
    })?;
    if !canonical_file.starts_with(&canonical_entry_dir) {
        return Err(ResourceReject {
            status: 403,
            reason: "Path escapes experience directory".into(),
        });
    }
    let meta = fs::metadata(&canonical_file).map_err(|_| ResourceReject {
        status: 404,
        reason: "Resource metadata unavailable".into(),
    })?;
    if !meta.is_file() {
        return Err(ResourceReject {
            status: 403,
            reason: "Target is not a regular file".into(),
        });
    }
    if meta.len() > MAX_EXPERIENCE_ASSET_BYTES {
        return Err(ResourceReject {
            status: 413,
            reason: "Asset exceeds size limit".into(),
        });
    }
    let Some(content_type) = mime_for_experience_path(&canonical_file) else {
        return Err(ResourceReject {
            status: 403,
            reason: "Disallowed MIME type".into(),
        });
    };

    let body = if method_upper == "HEAD" {
        Vec::new()
    } else {
        fs::read(&canonical_file).map_err(|_| ResourceReject {
            status: 404,
            reason: "Failed reading resource".into(),
        })?
    };

    Ok(ResolvedResource {
        file_path: canonical_file,
        content_type,
        headers: vec![
            ("Content-Type", content_type.to_string()),
            ("X-Content-Type-Options", "nosniff".to_string()),
            ("Cache-Control", "no-store".to_string()),
            ("Content-Security-Policy", EXPERIENCE_CSP.to_string()),
        ],
        body,
    })
}

/// Complete Electron `EXPERIENCE_METHOD_PERMISSIONS` allowlist (`src/shared/pluginExperience.ts:123-240`).
pub const EXPERIENCE_METHOD_PERMISSIONS: &[(&str, &str)] = &[
    ("themes.list", "app:settings"),
    ("themes.create", "app:settings"),
    ("themes.read", "app:settings"),
    ("themes.edit", "app:settings"),
    ("themes.export", "app:settings"),
    ("themes.import", "app:settings"),
    ("themes.apply", "plugins:manage"),
    ("radio.list", "network"),
    ("radio.add", "library:write"),
    ("radio.remove", "library:write"),
    ("radio.import", "library:write"),
    ("radio.search", "network"),
    ("radio.play", "network"),
    ("podcasts.list", "network"),
    ("podcasts.episodes", "network"),
    ("podcasts.subscribe", "library:write"),
    ("podcasts.remove", "library:write"),
    ("podcasts.refresh", "network"),
    ("podcasts.play", "network"),
    ("network.profiles", "network"),
    ("network.create", "app:settings"),
    ("network.remove", "app:settings"),
    ("network.test", "network"),
    ("network.browse", "network"),
    ("network.library", "network"),
    ("network.scan", "library:write"),
    ("network.play", "network"),
    ("stats.read", "library:read"),
    ("diagnostics.status", "app:settings"),
    ("diagnostics.mark", "app:settings"),
    ("diagnostics.export", "app:settings"),
    ("plugins.catalog", "plugins:manage"),
    ("plugins.update", "plugins:manage"),
    ("music.library", "library:read"),
    ("music.scan", "library:write"),
    ("music.metadata.read", "library:write"),
    ("music.metadata.write", "library:write"),
    ("music.metadata.operate", "library:write"),
    ("player.transition", "player:control"),
    ("player.setQueue", "player:control"),
    ("player.reorderQueue", "player:control"),
    ("player.playQueue", "player:control"),
    ("host.capabilities", "ui:inject"),
    ("files.export", "library:write"),
    ("online.providers", "network"),
    ("online.search", "network"),
    ("online.login", "network"),
    ("online.qr", "network"),
    ("online.qrStatus", "network"),
    ("online.logout", "network"),
    ("online.library", "network"),
    ("online.playlist", "network"),
    ("online.recommendations", "network"),
    ("online.cloud", "network"),
    ("downloads.list", "network"),
    ("downloads.create", "library:write"),
    ("downloads.cancel", "library:write"),
    ("downloads.retry", "library:write"),
    ("library.list", "library:read"),
    ("library.album", "library:read"),
    ("library.search", "library:read"),
    ("library.playlists", "library:read"),
    ("library.favorite", "library:write"),
    ("library.createPlaylist", "library:write"),
    ("library.addToPlaylist", "library:write"),
    ("library.removeFromPlaylist", "library:write"),
    ("library.deletePlaylist", "library:write"),
    ("library.scan", "library:write"),
    ("player.state", "player:observe"),
    ("player.sleep", "player:control"),
    ("player.rate", "player:control"),
    ("player.queue", "player:observe"),
    ("player.lyrics", "player:observe"),
    ("player.play", "player:control"),
    ("player.toggle", "player:control"),
    ("player.pause", "player:control"),
    ("player.stop", "player:control"),
    ("player.next", "player:control"),
    ("player.previous", "player:control"),
    ("player.seek", "player:control"),
    ("player.volume", "player:control"),
    ("player.mode", "player:control"),
    ("player.removeQueue", "player:control"),
    ("player.clearQueue", "player:control"),
    ("settings.read", "app:settings"),
    ("settings.update", "app:settings"),
    ("audio.read", "app:settings"),
    ("audio.processing", "app:settings"),
    ("audio.output", "app:settings"),
    ("dsp.read", "app:settings"),
    ("dsp.create", "app:settings"),
    ("dsp.apply", "app:settings"),
    ("dsp.node", "app:settings"),
    ("dsp.import", "app:settings"),
    ("dsp.export", "app:settings"),
    ("plugins.list", "plugins:manage"),
    ("plugins.enable", "plugins:manage"),
    ("plugins.disable", "plugins:manage"),
    ("plugins.install", "plugins:manage"),
    ("plugins.uninstall", "plugins:manage"),
    ("preferences.read", "settings"),
    ("preferences.write", "settings"),
    ("host.environment", "ui:inject"),
    ("host.exit", "ui:inject"),
    ("host.fullscreen", "ui:inject"),
    ("host.openLink", "ui:inject"),
    ("window.mini", "ui:inject"),
    ("window.lyrics", "ui:inject"),
    ("host.panel", "app:settings"),
    ("plugin.request", "network"),
];

pub fn required_permission_for_method(method: &str) -> Option<&'static str> {
    EXPERIENCE_METHOD_PERMISSIONS
        .iter()
        .find_map(|(m, p)| (*m == method).then_some(*p))
}

pub fn allowed_methods_for_permissions(permissions: &[String]) -> Vec<&'static str> {
    EXPERIENCE_METHOD_PERMISSIONS
        .iter()
        .filter_map(|(method, perm)| {
            permissions
                .iter()
                .any(|granted| granted == perm)
                .then_some(*method)
        })
        .collect()
}

pub fn request_byte_limit(method: &str) -> usize {
    match method {
        "music.metadata.operate" | "files.export" => MEDIUM_EXPERIENCE_REQUEST_LIMIT,
        "music.metadata.write" => LARGE_EXPERIENCE_REQUEST_LIMIT,
        _ => DEFAULT_EXPERIENCE_REQUEST_LIMIT,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeRpcError {
    pub message: String,
}

pub fn authorize_bridge_request(
    method: &str,
    raw_json_len: usize,
    granted_permissions: &[String],
    in_flight: usize,
) -> Result<&'static str, BridgeRpcError> {
    if in_flight >= MAX_EXPERIENCE_IN_FLIGHT {
        return Err(BridgeRpcError {
            message: "Too many requests".into(),
        });
    }
    if raw_json_len > request_byte_limit(method) {
        return Err(BridgeRpcError {
            message: "Request too large".into(),
        });
    }
    let Some(req_perm) = required_permission_for_method(method) else {
        return Err(BridgeRpcError {
            message: format!("Experience operation denied: {method}"),
        });
    };
    if !granted_permissions.iter().any(|p| p == req_perm) {
        return Err(BridgeRpcError {
            message: format!("Experience operation denied: {method}"),
        });
    }
    Ok(req_perm)
}

pub fn validate_external_https_url(raw: &str) -> bool {
    raw.len() <= 8192
        && !raw.contains(['\r', '\n', '\0'])
        && url::Url::parse(raw).is_ok_and(|u| {
            u.scheme() == "https"
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
        })
}

/// Builds the pre-document-creation `MessageChannel` shim injected for `HtmlBridge` experiences.
///
/// Mirrors Electron's `ExperienceView.vue` / `sdk/examples/sidebar-widget/ui/widget.js` handshake
/// without ever injecting `window.api` or `window.require`.
pub fn build_bridge_bootstrap_script(expected_origin: &str) -> String {
    let origin_json = serde_json::to_string(expected_origin).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(() => {{
  const expectedOrigin = {origin_json};
  if (window.location.origin !== expectedOrigin) return;
  const wv = window.chrome && window.chrome.webview;
  if (!wv) return;
  if (window.__twilightBridgeInstalled) return;
  window.__twilightBridgeInstalled = true;

  let activePort = null;
  const nativePostMessage = window.postMessage.bind(window);
  window.postMessage = function(data) {{
    if (data && typeof data === 'object') {{
      if (data.type === 'twilight-experience-ready') {{
        wv.postMessage({{
          kind: 'ready',
          bridgeVersion: data.bridgeVersion === undefined ? 1 : data.bridgeVersion
        }});
        return;
      }}
      if (data.type === 'twilight-experience-tone') {{
        wv.postMessage({{
          kind: 'tone',
          tone: data.tone === 'night' ? 'night' : 'day'
        }});
        return;
      }}
    }}
    return nativePostMessage.apply(this, arguments);
  }};

  wv.addEventListener('message', (event) => {{
    const msg = event && event.data;
    if (!msg || typeof msg !== 'object') return;
    if (msg.type === 'twilight-experience-connect') {{
      const ch = new MessageChannel();
      if (activePort) {{
        try {{ activePort.close(); }} catch (_) {{}}
      }}
      activePort = ch.port1;
      activePort.onmessage = (portEvent) => {{
        const req = portEvent && portEvent.data;
        if (!req || !Number.isSafeInteger(req.id) || typeof req.method !== 'string') return;
        wv.postMessage({{
          kind: 'rpc',
          id: req.id,
          method: req.method,
          args: req.args && typeof req.args === 'object' && !Array.isArray(req.args) ? req.args : {{}}
        }});
      }};
      activePort.start();
      window.dispatchEvent(new MessageEvent('message', {{
        data: {{
          type: 'twilight-experience-connect',
          bridgeVersion: msg.bridgeVersion
        }},
        origin: expectedOrigin,
        source: window.parent,
        ports: [ch.port2]
      }}));
      return;
    }}
    if (!activePort) return;
    if (msg.kind === 'rpc-reply') {{
      if (msg.error !== undefined && msg.error !== null) {{
        activePort.postMessage({{ id: msg.id, error: String(msg.error) }});
      }} else {{
        activePort.postMessage({{ id: msg.id, value: msg.value === undefined ? null : msg.value }});
      }}
      return;
    }}
    if (msg.kind === 'event') {{
      activePort.postMessage({{ event: msg.event, value: msg.value }});
    }}
  }});
}})();"#
    )
}

// ============================================================================
// Pure-Rust Wallpaper Engine Sandbox Policy & 16:9 Scene Geometry
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperSandboxPolicy {
    pub allowed_origin: String,
    pub interactive: bool,
    pub muted: bool,
    pub kind_scene: bool,
}

pub(super) fn origin_string(u: &url::Url) -> Option<String> {
    let host = u.host_str()?;
    let port = u.port_or_known_default()?;
    Some(format!("{}://{}:{}", u.scheme(), host, port))
}

pub fn default_wallpaper_sandbox_policy(
    api_base: &str,
    interactive: bool,
    kind_scene: bool,
) -> Win32Result<WallpaperSandboxPolicy> {
    let parsed = url::Url::parse(api_base.trim())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(Win32Error::InvalidArgument(
            "wallpaper bridge origin must be http/https without credentials".into(),
        ));
    }
    let is_loopback = parsed
        .host_str()
        .is_some_and(|h| h == "127.0.0.1" || h == "localhost" || h == "[::1]");
    if !is_loopback {
        return Err(Win32Error::InvalidArgument(
            "wallpaper bridge origin must target loopback".into(),
        ));
    }
    let allowed_origin = origin_string(&parsed)
        .ok_or_else(|| Win32Error::InvalidArgument("missing loopback port/host".into()))?;
    Ok(WallpaperSandboxPolicy {
        allowed_origin,
        interactive: interactive && !kind_scene,
        muted: true,
        kind_scene,
    })
}

pub fn validate_wallpaper_navigation(policy: &WallpaperSandboxPolicy, raw_url: &str) -> bool {
    if raw_url.len() > 8192 || raw_url.contains(['\r', '\n', '\0', '\\']) {
        return false;
    }
    let lower = raw_url.split(['?','#']).next().unwrap_or(raw_url).to_ascii_lowercase();
    if lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
        || lower.contains("%00")
        || lower.contains("%252e")
        || lower.contains("%252f")
        || lower.contains("%255c")
        || lower.contains("%2500")
    {
        return false;
    }
    if let Some(after_scheme) = raw_url.split_once("://").map(|(_, rest)| rest)
        && let Some((_, raw_path_and_query)) = after_scheme.split_once('/')
    {
        let raw_path = raw_path_and_query
            .split(['?', '#'])
            .next()
            .unwrap_or("");
        for raw_seg in raw_path.split('/') {
            let mut cur = raw_seg.to_string();
            for _ in 0..4 {
                if cur == ".." || cur == "." || cur.contains(['/', '\\', '\0']) {
                    return false;
                }
                let Some(next) = percent_decode_segment(&cur) else {
                    break;
                };
                if next == cur {
                    break;
                }
                cur = next;
            }
            if cur == ".." || cur == "." || cur.contains(['/', '\\', '\0']) {
                return false;
            }
        }
    }
    let Ok(expected) = url::Url::parse(&policy.allowed_origin) else {
        return false;
    };
    let Ok(target) = url::Url::parse(raw_url) else {
        return false;
    };
    if target.scheme() != expected.scheme()
        || !target.username().is_empty()
        || target.password().is_some()
        || target.host_str() != expected.host_str()
        || target.port_or_known_default() != expected.port_or_known_default()
    {
        return false;
    }
    !target
        .path_segments()
        .is_some_and(|mut segs| segs.any(|s| s == ".." || s == "."))
}

pub fn parse_guest_bridge_version(val: &Value) -> std::result::Result<u32, &'static str> {
    let locale = active_locale();
    match val.get("bridgeVersion") {
        None | Some(Value::Null) => Ok(1),
        Some(v) => {
            let raw = v.as_u64().ok_or(locale.l(
                "界面桥接版本格式无效，请使用整数版本号。",
                "Invalid interface bridge version format; please use an integer version number.",
            ))?;
            u32::try_from(raw).map_err(|_| {
                locale.l(
                    "界面桥接版本号超出支持范围。",
                    "Interface bridge version number is out of supported range.",
                )
            })
        }
    }
}

pub fn wallpaper_scene_raster_size(quality: WallpaperQuality) -> (i32, i32) {
    match quality {
        WallpaperQuality::P720 => (1280, 720),
        WallpaperQuality::P1080 | WallpaperQuality::Original => (1600, 900),
    }
}

pub fn resolve_wallpaper_offscreen_size(
    requested_w: i32,
    requested_h: i32,
    kind_scene: bool,
    locked_scene_size: (i32, i32),
) -> (i32, i32) {
    if kind_scene {
        let lw = locked_scene_size.0.clamp(320, 1920);
        let lh = locked_scene_size.1.clamp(180, 1080);
        let fallback = if lw * 9 == lh * 16 { (lw, lh) } else { (1280, 720) };
        let rw = requested_w.clamp(320, 1920);
        let rh = requested_h.clamp(180, 1080);
        if rw * 9 == rh * 16 {
            (rw, rh)
        } else {
            fallback
        }
    } else {
        (requested_w.clamp(1, 8192), requested_h.clamp(1, 8192))
    }
}

pub fn scale_logical_bounds_for_dpi(bounds: (i32, i32, i32, i32), dpi: u32) -> (i32, i32, i32, i32) {
    let eff_dpi = dpi.max(96) as f64;
    let factor = eff_dpi / 96.0;
    let x = (bounds.0 as f64 * factor).round() as i32;
    let y = (bounds.1 as f64 * factor).round() as i32;
    let w = ((bounds.2 as f64 * factor).round() as i32).max(1);
    let h = ((bounds.3 as f64 * factor).round() as i32).max(1);
    (x, y, w, h)
}

/// Computes `16:9` cover-crop / contain / fill geometry matching `we-background.js:403-427`.
pub fn compute_scene_cover_rect(
    viewport_w: f32,
    viewport_h: f32,
    fit: WallpaperFit,
) -> (f32, f32, f32, f32) {
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    let scene_aspect = 16.0_f32 / 9.0_f32;
    let vp_aspect = vw / vh;
    match fit {
        WallpaperFit::Fill => (0.0, 0.0, vw, vh),
        WallpaperFit::Contain => {
            let (fw, fh) = if vp_aspect > scene_aspect {
                (vh * scene_aspect, vh)
            } else {
                (vw, vw / scene_aspect)
            };
            ((vw - fw) * 0.5, (vh - fh) * 0.5, fw, fh)
        }
        WallpaperFit::Cover => {
            let (fw, fh) = if vp_aspect > scene_aspect {
                (vw, vw / scene_aspect)
            } else {
                (vh * scene_aspect, vh)
            };
            ((vw - fw) * 0.5, (vh - fh) * 0.5, fw, fh)
        }
    }
}

pub fn build_wallpaper_layout_script(
    layout: &ClampedWallpaperLayout,
    kind_scene: bool,
) -> String {
    let alpha = (layout.scrim / 100.0).clamp(0.0, 0.8);
    let tx = layout.offset_x;
    let ty = layout.offset_y;
    let tz = layout.offset_z;
    let scale = layout.zoom / 100.0;
    let fit = match layout.fit {
        WallpaperFit::Cover => "cover",
        WallpaperFit::Contain => "contain",
        WallpaperFit::Fill => "fill",
    };
    format!(
        r#"(() => {{
  const root = document.documentElement;
  if (!root) return;
  root.style.overflow = 'hidden';
  if (document.body) {{
    document.body.style.margin = '0';
    document.body.style.overflow = 'hidden';
    document.body.style.transformOrigin = 'center center';
    document.body.style.transform = 'perspective(1200px) translate3d({tx:.2}%, {ty:.2}%, {tz:.2}px) scale({scale:.4})';
  }}
  let scrimEl = document.getElementById('__twilight_we_scrim');
  if (!scrimEl && document.body) {{
    scrimEl = document.createElement('div');
    scrimEl.id = '__twilight_we_scrim';
    scrimEl.style.position = 'fixed';
    scrimEl.style.inset = '0';
    scrimEl.style.pointerEvents = 'none';
    scrimEl.style.zIndex = '2147483647';
    document.body.appendChild(scrimEl);
  }}
  if (scrimEl) {{
    scrimEl.style.background = 'rgba(0,0,0,{alpha:.4})';
  }}
  root.dataset.twilightWeFit = '{fit}';
  root.dataset.twilightWeScene = '{kind_scene}';
  for (const m of document.querySelectorAll('audio,video')) {{
    m.muted = true;
    m.volume = 0;
  }}
}})();"#
    )
}
/// Brings a loaded wallpaper page in step with its settings; safe to run again at any time.
pub(super) fn wallpaper_page_script(layout:&ClampedWallpaperLayout,scene:bool,interactive:bool,props:&Value,paused:bool)->String{
    let mut css=layout.clone();if !interactive{css.scrim=0.;css.offset_x=0.;css.offset_y=0.;css.offset_z=0.;css.zoom=100.;}
    let base=build_wallpaper_layout_script(&css,scene);
    let data=serde_json::to_string(props).unwrap_or_else(|_|"{}".into());
    let fit=match layout.fit{WallpaperFit::Cover=>"cover",WallpaperFit::Contain=>"contain",WallpaperFit::Fill=>"stretch"};
    let exit_label = active_locale().l("退出交互", "Exit interactive");
    format!(r#"{base}
(()=>{{
const data={data},flat={{}},wire={{}};
for(const p of data.props||[])if(!['group','text'].includes(p.ptype)&&p.value!=null)flat[p.name]=p.value;
Object.assign(flat,data.overrides||{{}});for(const [k,value]of Object.entries(flat))wire[k]={{value}};
const preview=document.querySelector('img[data-twilight-preview]');if(preview)preview.style.objectFit='{fit}'==='stretch'?'fill':'{fit}';
try{{const sent=JSON.stringify(wire);if(window.__twilightAppliedProps!==sent){{window.wallpaperPropertyListener?.applyUserProperties?.(wire);window.dispatchEvent(new CustomEvent('te-wallpaper-properties',{{detail:wire}}));window.__wp?.updateWebProps?.(wire);window.__twilightAppliedProps=sent;}}window.__wp?.setFit?.('{fit}');}}catch(e){{}}
if({paused}){{window.__wp?.pause?.();for(const m of document.querySelectorAll('video,audio'))m.pause();}}else{{window.__wp?.resume?.();for(const m of document.querySelectorAll('video')){{m.muted=true;m.play().catch(()=>{{}});}}}}
let exit=document.getElementById('__twilight_we_exit');
if({interactive}&&!exit){{exit=document.createElement('button');exit.id='__twilight_we_exit';exit.textContent='{exit_label}';exit.style.cssText='all:initial;box-sizing:border-box;display:block;position:fixed;left:auto;bottom:auto;transform:none;right:16px;top:16px;z-index:2147483647;border:1px solid #ffffff55;border-radius:9px;padding:9px 16px;color:white;background:#181818e8;font:14px sans-serif;cursor:pointer';exit.onclick=()=>window.chrome?.webview?.postMessage('twilight-wallpaper-exit');document.documentElement.append(exit);}}
if(!{interactive})exit?.remove();
}})();"#)
}

#[derive(Debug, Clone)]
pub struct IsolatedWebViewSpec {
    pub title: String,
    pub plugin_id: String,
    pub experience_id: String,
    pub version: String,
    pub version_root: PathBuf,
    pub entry_rel: String,
    pub bridge_version: u32,
    pub permissions: Vec<String>,
    pub width: i32,
    pub height: i32,
    /// Native child window placement, in physical parent-client pixels.
    pub embedded: Option<ExperiencePlacement>,
    pub cover_roots: Vec<PathBuf>,
}

/// Host artwork is served through the same isolated origin, never through file://.
pub fn resolve_experience_cover(plugin_id:&str,roots:&[PathBuf],request_url:&str,method:&str)->Result<ResolvedResource,ResourceReject> {
    let url=url::Url::parse(request_url).map_err(|_|ResourceReject{status:400,reason:"Invalid cover URL".into()})?;
    if !url.path().starts_with("/_covers/") {return Err(ResourceReject{status:404,reason:"Unknown cover path".into()});}
    let mut error=ResourceReject{status:404,reason:"Cover unavailable".into()};
    for root in roots {
        let cfg=ExperienceResourceConfig{plugin_id:plugin_id.into(),version:"_covers".into(),version_root:root.clone(),entry_rel:"index.html".into()};
        match resolve_experience_resource(&cfg,request_url,method) {
            Ok(resource) if resource.content_type.starts_with("image/")=>return Ok(resource),
            Ok(_)=>return Err(ResourceReject{status:403,reason:"Only artwork images may be read".into()}),
            Err(rejected)=>error=rejected,
        }
    }
    Err(error)
}
pub fn map_cover_urls(value:&mut Value,origin:&str) {
    match value {
        Value::Object(object)=>for (key,value) in object {
            if matches!(key.as_str(),"coverUrl"|"cover"|"coverRef"|"artwork")
                && let Some(handle)=value.as_str().and_then(|s|s.strip_prefix("cover://")) {
                *value=Value::String(format!("{origin}/_covers/{handle}"));
            } else {map_cover_urls(value,origin);}
        },
        Value::Array(items)=>for item in items{map_cover_urls(item,origin);},
        _=>{},
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperiencePlacement {
    pub parent: isize,
    pub bounds: [i32; 4],
    pub clip: [i32; 4],
    pub visible: bool,
}

#[derive(Debug, Clone)]
pub enum WebViewHostCommand {
    Place(ExperiencePlacement),
    FocusFromTab { backward:bool },
    #[cfg(feature="visual-tests")]
    EvaluateForTest { script:String, reply:std::sync::mpsc::Sender<Result<Value,String>> },
    #[cfg(feature="visual-tests")]
    CaptureForTest { reply:std::sync::mpsc::Sender<Result<Vec<u8>,String>> },
    PushEvent { event: String, value: Value },
    ReplyRpc { document:u64, id: i64, value: Option<Value>, error: Option<String> },
    SetTitle(String),
    Focus,
    Reload,
    Close,
}

#[derive(Debug, Clone)]
pub enum WebViewHostEvent {
    Focused,
    MoveFocus { backward:bool },
    Connecting,
    Connected { bridge_version: u32 },
    ToneChanged(String),
    RpcRequest { document:u64, id: i64, method: String, args: Value },
    Error(String),
    Closed(Option<String>),
}

pub struct IsolatedWebViewHandle {
    pub(super) cmd_tx: Sender<WebViewHostCommand>,
    pub(super) event_rx: Receiver<WebViewHostEvent>,
    #[cfg(target_os = "linux")]
    pub(super) view: Arc<crate::remote_view::RemoteView>,
    #[cfg(target_os = "macos")]
    pub(super) page: Arc<crate::webview_macos::NativePage>,
    pub(super) shutdown: Arc<AtomicBool>,
    pub(super) join: Option<std::thread::JoinHandle<()>>,
}

impl IsolatedWebViewHandle {
    /// The page as a native view, placed by the shell.
    #[cfg(target_os = "macos")]
    pub fn page(&self) -> &Arc<crate::webview_macos::NativePage> {
        &self.page
    }

    /// The page as a picture with its input, painted by the shell.
    #[cfg(target_os = "linux")]
    pub fn view(&self) -> &Arc<crate::remote_view::RemoteView> {
        &self.view
    }

    pub fn send(&self, cmd: WebViewHostCommand) -> bool {
        self.cmd_tx.send(cmd).is_ok()
    }

    pub fn sender(&self) -> Sender<WebViewHostCommand> {
        self.cmd_tx.clone()
    }

    pub fn try_recv(&self) -> Option<WebViewHostEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn close(&self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(WebViewHostCommand::Close);
    }
}

impl Drop for IsolatedWebViewHandle {
    fn drop(&mut self) {
        self.close();
        let _ = self.join.take();
    }
}

pub struct WallpaperResourceResponse {pub status:u16,pub headers:Vec<(String,String)>,pub body:Vec<u8>}
pub type WallpaperResourceProvider=Arc<dyn Fn(&str,&str,Option<&str>)->Result<WallpaperResourceResponse,String>+Send+Sync>;
#[derive(Clone)]
pub struct WallpaperWebViewSpec {
    pub url: String,
    pub policy: WallpaperSandboxPolicy,
    pub layout: ClampedWallpaperLayout,
    pub width: i32,
    pub height: i32,
    pub capture_interval_ms: u64,
    pub resources: Option<WallpaperResourceProvider>,
    pub properties: Value,
    pub parent_hwnd: Option<isize>,
    pub child_bounds: (i32, i32, i32, i32),
}

#[derive(Debug, Clone)]
pub enum WallpaperWebViewCommand {
    Navigate(String),
    SetLayout {
        layout: ClampedWallpaperLayout,
        kind_scene: bool,
    },
    SetPaused(bool),
    SetProperties(Value),
    Inspect,
    #[cfg(debug_assertions)]
    ClickElement(String),
    SetInteractive {
        interactive: bool,
        parent_hwnd: Option<isize>,
        bounds: (i32, i32, i32, i32),
    },
    SetBounds {
        width: i32,
        height: i32,
        child_bounds: (i32, i32, i32, i32),
    },
    SetVisible(bool),
    Close,
}

#[derive(Debug, Clone)]
pub enum WallpaperWebViewEvent {
    Ready,
    ExitInteraction,
    Observed(Value),
    FramePng {
        width: u32,
        height: u32,
        png_bytes: Vec<u8>,
    },
    Error(String),
    Closed,
}

/// Opaque BGRA pixels of a page, tightly packed.
#[cfg(unix)]
#[derive(Clone)]
pub struct PageFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<[u8]>,
}

pub struct WallpaperWebViewHandle {
    pub(super) cmd_tx: Sender<WallpaperWebViewCommand>,
    pub(super) event_rx: Receiver<WallpaperWebViewEvent>,
    #[cfg(target_os = "macos")]
    pub(super) frames: Arc<parking_lot::Mutex<Option<PageFrame>>>,
    #[cfg(target_os = "macos")]
    pub(super) page: Arc<crate::webview_macos::NativePage>,
    #[cfg(target_os = "linux")]
    pub(super) view: Arc<crate::remote_view::RemoteView>,
    pub(super) shutdown: Arc<AtomicBool>,
    pub(super) join: Option<std::thread::JoinHandle<()>>,
}

impl WallpaperWebViewHandle {
    /// The newest picture since the last call. Windows sends `FramePng` events instead.
    #[cfg(target_os = "linux")]
    pub fn take_frame(&self) -> Option<PageFrame> {
        self.view.take_frame()
    }
    #[cfg(target_os = "macos")]
    pub fn take_frame(&self) -> Option<PageFrame> {
        self.frames.lock().take()
    }
    #[cfg(target_os = "macos")]
    pub fn page(&self) -> &Arc<crate::webview_macos::NativePage> {
        &self.page
    }
    #[cfg(target_os = "linux")]
    pub fn view(&self) -> &Arc<crate::remote_view::RemoteView> {
        &self.view
    }

    pub fn send(&self, cmd: WallpaperWebViewCommand) -> bool {
        self.cmd_tx.send(cmd).is_ok()
    }

    pub fn try_recv(&self) -> Option<WallpaperWebViewEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn close(&self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.cmd_tx.send(WallpaperWebViewCommand::Close);
    }
}

impl Drop for WallpaperWebViewHandle {
    fn drop(&mut self) {
        self.close();
        let _ = self.join.take();
    }
}
