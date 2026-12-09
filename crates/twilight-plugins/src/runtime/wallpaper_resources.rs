//! Resources for one catalogued wallpaper. Browser guests receive project assets, never paths.
use super::{VideoLayout, display, safe_tree, text};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
};

pub const ORIGIN: &str = "https://wallpaper.twilight.local";

#[derive(Clone)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub paused: bool,
    pub interactive: bool,
    pub layout: VideoLayout,
    pub resources: Arc<Resources>,
}
impl Page {
    pub fn url(&self) -> String {
        match self.kind.as_str() {
            "scene" => format!(
                "{ORIGIN}/scene-live/index.html?type=scene&src={}&mediaBase=%2Fscene-files&fit={}&sceneFps={}&muted=true&renderDpr=1",
                self.id,
                if self.layout.fit == "fill" {
                    "stretch"
                } else {
                    &self.layout.fit
                },
                if self.layout.quality == "original" {
                    60
                } else {
                    30
                }
            ),
            "web" => format!("{ORIGIN}/web/{}/index.html", self.id),
            _ => format!("{ORIGIN}/preview-page/{}", self.id),
        }
    }
    pub fn properties(&self) -> Value {
        self.resources.properties.lock().unwrap().clone()
    }
}

pub struct ResourceResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
pub struct Resources {
    pub(super) id: String,
    pub(super) root: PathBuf,
    pub(super) runtime: PathBuf,
    pub(super) preview: String,
    pub(super) properties: Mutex<Value>,
}
impl Resources {
    pub fn response(
        &self,
        raw: &str,
        method: &str,
        range: Option<&str>,
    ) -> Result<ResourceResponse, String> {
        if !matches!(method, "GET" | "HEAD") {
            return Err("method not allowed".into());
        }
        if raw.len() > 8192 || raw.contains(['\\', '\0', '\r', '\n']) {
            return Err("invalid resource URL".into());
        }
        let raw_path = raw
            .split_once("://")
            .and_then(|(_, v)| v.split_once('/'))
            .map(|(_, v)| v.split(['?', '#']).next().unwrap_or(""))
            .unwrap_or("");
        for part in raw_path.split('/') {
            let mut segment = part.to_owned();
            for _ in 0..4 {
                if segment == "." || segment == ".." || segment.contains(['\\', '/', '\0', ':']) {
                    return Err("invalid resource path".into());
                }
                let next = decode(&segment)?;
                if next == segment {
                    break;
                }
                segment = next;
            }
        }
        let url = url::Url::parse(raw).map_err(|_| "invalid resource URL")?;
        if url.origin().ascii_serialization() != ORIGIN
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("wallpaper origin mismatch".into());
        }
        let segments = url
            .path_segments()
            .ok_or("invalid resource path")?
            .map(decode)
            .collect::<Result<Vec<_>, _>>()?;
        if segments
            .iter()
            .any(|s| s == ".." || s == "." || s.contains(['\\', '/', '\0', ':']))
        {
            return Err("invalid resource path".into());
        }
        let path = segments.join("/");
        if path == format!("api/props/{}", self.id) {
            return bytes(
                serde_json::to_vec(&*self.properties.lock().unwrap()).map_err(|e| e.to_string())?,
                "application/json",
                method,
            );
        }
        if path == format!("preview-page/{}", self.id) {
            return bytes(format!("<!doctype html><meta charset=utf-8><style>html,body{{margin:0;width:100%;height:100%;overflow:hidden;background:#000}}img{{width:100%;height:100%;object-fit:contain}}</style><img data-twilight-preview src='/preview/{}'>",self.id).into_bytes(),"text/html; charset=utf-8",method);
        }
        if path == "diag" {
            return bytes(Vec::new(), "text/plain", method);
        }
        let is_web_route = path.starts_with(&format!("web/{}/", self.id));
        let (base, relative) = if let Some(p) = path.strip_prefix("scene-live/") {
            (&self.runtime, p.to_owned())
        } else if let Some(p) = path.strip_prefix(&format!("scene-files/{}/", self.id)) {
            (&self.root, p.to_owned())
        } else if let Some(p) = path.strip_prefix(&format!("web/{}/", self.id)) {
            (&self.root, p.to_owned())
        } else if path == format!("preview/{}", self.id) {
            (&self.root, self.preview.clone())
        } else if let Some(p) = path.strip_prefix("web/") {
            // The original service resolves ../assets links from a root web entry here.
            if p.split('/')
                .next()
                .is_some_and(|s| s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                return Err("different wallpaper".into());
            }
            (&self.root, p.to_owned())
        } else {
            return Err("unknown wallpaper resource".into());
        };
        let file = contained(base, &relative)?;
        let mime = mime(&file).ok_or("unsupported wallpaper resource")?;
        let is_web_html = is_web_route
            && file
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
        if is_web_html && range.is_none() {
            let meta = std::fs::metadata(&file).map_err(|_| "wallpaper resource missing")?;
            if meta.len() > 32 * 1024 * 1024 {
                return Err("wallpaper html resource exceeds 32 MiB".into());
            }
            let raw_bytes = std::fs::read(&file).map_err(|_| "wallpaper resource missing")?;
            let injected = match String::from_utf8(raw_bytes) {
                Ok(html) => inject_web_wallpaper_scripts(&html, &self.id).into_bytes(),
                Err(e) => e.into_bytes(),
            };
            let mut resp = bytes(injected, "text/html; charset=utf-8", method)?;
            resp.headers
                .push(("X-Content-Type-Options".into(), "nosniff".into()));
            return Ok(resp);
        }
        let mut f = File::open(&file).map_err(|_| "wallpaper resource missing")?;
        let length = f
            .metadata()
            .map_err(|_| "wallpaper resource unavailable")?
            .len();
        if length > 512 * 1024 * 1024 {
            return Err("wallpaper resource exceeds 512 MiB".into());
        }
        let (start, end, status) = if let Some(r) = range {
            if length == 0 {
                return Err("range outside empty resource".into());
            }
            let bounds = r.strip_prefix("bytes=").ok_or("invalid byte range")?;
            let (a, b) = bounds.split_once('-').ok_or("invalid byte range")?;
            if a.is_empty() {
                let count = b.parse::<u64>().map_err(|_| "invalid range")?;
                if count == 0 {
                    return Err("invalid range".into());
                }
                (length.saturating_sub(count), length.saturating_sub(1), 206)
            } else {
                let start = a.parse::<u64>().map_err(|_| "invalid range")?;
                let end = if b.is_empty() {
                    length.saturating_sub(1)
                } else {
                    b.parse::<u64>()
                        .map_err(|_| "invalid range")?
                        .min(length.saturating_sub(1))
                };
                (start, end, 206)
            }
        } else {
            (0, length.saturating_sub(1), 200)
        };
        if length > 0 && (start > end || start >= length) {
            return Err("range outside resource".into());
        }
        let count = if length == 0 { 0 } else { end - start + 1 };
        let mut body = Vec::new();
        if method != "HEAD" {
            f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
            f.take(count)
                .read_to_end(&mut body)
                .map_err(|e| e.to_string())?;
        }
        let mut headers = vec![
            ("Content-Type".into(), mime.into()),
            ("Content-Length".into(), count.to_string()),
            ("Accept-Ranges".into(), "bytes".into()),
            ("X-Content-Type-Options".into(), "nosniff".into()),
        ];
        if status == 206 {
            headers.push((
                "Content-Range".into(),
                format!("bytes {start}-{end}/{length}"),
            ))
        }
        Ok(ResourceResponse {
            status,
            headers,
            body,
        })
    }
}
fn inject_web_wallpaper_scripts(html: &str, id: &str) -> String {
    let id_json = serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into());
    let mute = "<script>(function(){function m(){var n=document.querySelectorAll('audio,video');for(var i=0;i<n.length;i++){try{n[i].muted=true;n[i].volume=0}catch(e){}}}document.addEventListener('DOMContentLoaded',m);setInterval(m,1000);try{var C=window.AudioContext||window.webkitAudioContext;if(C&&!C.__teMute){var O=C;var W=function(){var c=new O();try{c.suspend()}catch(e){};return c};W.__teMute=true;window.AudioContext=W;if(window.webkitAudioContext)window.webkitAudioContext=W}}catch(e){}})();</script>";
    let prop_script = format!(
        "<script>(function(){{var id={id_json};function applyProps(values){{var props={{}};for(var k in values){{if(Object.prototype.hasOwnProperty.call(values,k))props[k]={{value:values[k]}}}}try{{if(window.wallpaperPropertyListener&&window.wallpaperPropertyListener.applyUserProperties)window.wallpaperPropertyListener.applyUserProperties(props)}}catch(e){{}}try{{window.dispatchEvent(new CustomEvent('te-wallpaper-properties',{{detail:props}}))}}catch(e){{}}}}function pull(){{fetch('/api/props/'+encodeURIComponent(id),{{cache:'no-store'}}).then(function(r){{return r.json()}}).then(function(d){{if(!d||!d.ok)return;var values={{}};for(var i=0;i<(d.props||[]).length;i++){{var p=d.props[i];if(p.ptype==='group'||p.ptype==='text'||p.value===null||p.value===undefined)continue;values[p.name]=p.value}}for(var k in d.overrides||{{}}){{if(Object.prototype.hasOwnProperty.call(d.overrides,k))values[k]=d.overrides[k]}}applyProps(values)}}).catch(function(){{}})}}window.addEventListener('message',function(e){{var d=e.data;if(!d||typeof d!=='object')return;if(d.type==='te-prop'&&d.name){{var v={{}};v[d.name]=d.value;applyProps(v)}}else if((d.type==='te-props'||d.type==='te-props-reset')&&d.values)applyProps(d.values)}});window.addEventListener('load',pull)}})();</script>"
    );
    let injected = format!("{mute}{prop_script}");
    let bytes = html.as_bytes();
    let mut i = 0;
    while i + 5 <= bytes.len() {
        if bytes[i..i + 5].eq_ignore_ascii_case(b"<head") {
            let next = bytes.get(i + 5).copied();
            if next == Some(b'>') || next.is_some_and(|b| b.is_ascii_whitespace()) {
                if let Some(rel_end) = html[i..].find('>') {
                    let insert_at = i + rel_end + 1;
                    let mut out = String::with_capacity(html.len() + injected.len());
                    out.push_str(&html[..insert_at]);
                    out.push_str(&injected);
                    out.push_str(&html[insert_at..]);
                    return out;
                }
            }
        }
        i += 1;
    }
    format!("{injected}{html}")
}

fn bytes(body: Vec<u8>, mime: &str, method: &str) -> Result<ResourceResponse, String> {
    let headers = vec![
        ("Content-Type".into(), mime.into()),
        ("Content-Length".into(), body.len().to_string()),
        ("Cache-Control".into(), "no-store".into()),
    ];
    Ok(ResourceResponse {
        status: 200,
        headers,
        body: if method == "HEAD" { vec![] } else { body },
    })
}
fn decode(s: &str) -> Result<String, String> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if i + 2 >= b.len() {
                return Err("invalid encoding".into());
            }
            let h = (b[i + 1] as char).to_digit(16).ok_or("invalid encoding")?;
            let l = (b[i + 2] as char).to_digit(16).ok_or("invalid encoding")?;
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "invalid encoding".into())
}
pub(super) fn contained(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let rel = Path::new(relative);
    if relative.is_empty()
        || relative.contains(':')
        || !rel.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("壁纸文件必须位于项目内".into());
    }
    let p = root.join(rel);
    if !safe_tree(&p) || !p.canonicalize().is_ok_and(|p| p.starts_with(root)) {
        return Err("壁纸资源不存在或越出项目".into());
    }
    Ok(p)
}
fn mime(p: &Path) -> Option<&'static str> {
    Some(
        match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "html" | "htm" => "text/html; charset=utf-8",
            "js" | "mjs" => "application/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "json" => "application/json",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "svg" => "image/svg+xml",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            "mp4" | "m4v" => "video/mp4",
            "mov" => "video/quicktime",
            "aac" => "audio/aac",
            "m4a" => "audio/mp4",
            "webm" => "video/webm",
            "ogg" | "oga" => "audio/ogg",
            "mp3" => "audio/mpeg",
            "wav" => "audio/wav",
            "flac" => "audio/flac",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            "wasm" => "application/wasm",
            "pkg" | "tex" | "bin" => "application/octet-stream",
            "txt" | "frag" | "vert" | "glsl" => "text/plain",
            "exe" | "dll" | "com" | "bat" | "cmd" | "ps1" | "msi" => return None,
            _ => "application/octet-stream",
        },
    )
}
pub(super) fn metadata(root: &Path) -> Value {
    fn walk(root: &Path, p: &Path, depth: u8, files: &mut Vec<String>) {
        if depth == 0 || files.len() >= 8192 || !safe_tree(p) {
            return;
        }
        if let Ok(entries) = p.read_dir() {
            for item in entries.take(8192).flatten() {
                let path = item.path();
                if !safe_tree(&path) {
                    continue;
                }
                if path.is_dir() {
                    walk(root, &path, depth - 1, files)
                } else if let Ok(rel) = path.strip_prefix(root) {
                    files.push(display(rel).replace('\\', "/"));
                }
                if files.len() >= 8192 {
                    break;
                }
            }
        }
    }
    let project = text(&root.join("project.json"), 1024 * 1024)
        .and_then(|s| serde_json::from_str::<Value>(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or(Value::Null);
    let mut files = vec![];
    walk(root, root, 8, &mut files);
    files.sort();
    json!({"project":project,"files":files})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_current_project_resources_are_served_with_browser_range_semantics() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("approved");
        let runtime = dir.path().join("runtime");
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::create_dir(&runtime).unwrap();
        std::fs::write(root.join("assets/a.js"), b"0123456789").unwrap();
        std::fs::write(root.join("launch.exe"), b"never executable").unwrap();
        std::fs::write(runtime.join("renderer.js"), b"runtime").unwrap();
        std::fs::write(dir.path().join("secret.txt"), b"secret").unwrap();
        let r = Resources {
            id: "0123456789abcdef".into(),
            root: root.canonicalize().unwrap(),
            runtime: runtime.canonicalize().unwrap(),
            preview: "assets/a.js".into(),
            properties: Mutex::new(json!({"ok":true,"props":[]})),
        };
        let url = format!("{ORIGIN}/web/{}/assets/a.js", r.id);
        let range = r.response(&url, "GET", Some("bytes=2-5")).unwrap();
        assert_eq!(range.status, 206);
        assert_eq!(range.body, b"2345");
        assert_eq!(
            r.response(&url, "GET", Some("bytes=-3")).unwrap().body,
            b"789"
        );
        assert!(r.response(&url, "GET", Some("bytes=-0")).is_err());
        assert!(r.response(&url, "GET", Some("bytes=20-")).is_err());
        let head = r.response(&url, "HEAD", None).unwrap();
        assert!(head.body.is_empty());
        assert!(
            head.headers
                .contains(&("Content-Length".into(), "10".into()))
        );
        assert!(r.response(&url, "POST", None).is_err());
        for path in [
            "web/0123456789abcdef/../secret.txt",
            "web/0123456789abcdef/%2e%2e/secret.txt",
            "web/0123456789abcdef/%252e%252e/secret.txt",
            "web/0123456789abcdef/a%2fb.js",
            "web/0123456789abcdef/a%5cb.js",
            "web/0123456789abcdef/launch.exe",
            "web/fedcba9876543210/assets/a.js",
            "scene-files/fedcba9876543210/project.json",
            "api/props/fedcba9876543210",
        ] {
            assert!(
                r.response(&format!("{ORIGIN}/{path}"), "GET", None)
                    .is_err(),
                "{path}"
            );
        }
        assert!(r.response("file:///etc/passwd", "GET", None).is_err());
        assert!(
            r.response(
                "https://wallpaper.twilight.local@other.invalid/web/assets/a.js",
                "GET",
                None
            )
            .is_err()
        );
        assert_eq!(
            r.response(&format!("{ORIGIN}/scene-live/renderer.js"), "GET", None)
                .unwrap()
                .body,
            b"runtime"
        );
        assert_eq!(
            r.response(&format!("{ORIGIN}/web/assets/a.js"), "GET", None)
                .unwrap()
                .body,
            b"0123456789"
        );
    }

    #[test]
    fn web_wallpaper_html_injects_mute_and_property_bridge_scripts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("approved");
        let runtime = dir.path().join("runtime");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::write(
            root.join("index.html"),
            "<!doctype html><html><header>hdr</header><HEAD data-test=\"1\"><title>W</title></HEAD><body>ok</body></html>",
        )
        .unwrap();
        std::fs::write(runtime.join("index.html"), "<html><head></head><body>scene</body></html>")
            .unwrap();
        let r = Resources {
            id: "0123456789abcdef".into(),
            root: root.canonicalize().unwrap(),
            runtime: runtime.canonicalize().unwrap(),
            preview: String::new(),
            properties: Mutex::new(json!({"ok":true,"props":[]})),
        };
        let web_url = format!("{ORIGIN}/web/{}/index.html", r.id);
        let resp = r.response(&web_url, "GET", None).unwrap();
        assert_eq!(resp.status, 200);
        let html = String::from_utf8(resp.body).unwrap();
        assert!(html.starts_with("<!doctype html><html><header>hdr</header><HEAD data-test=\"1\"><script>"));
        assert!(html.contains("AudioContext"));
        assert!(html.contains("wallpaperPropertyListener"));
        assert!(html.contains("te-wallpaper-properties"));
        assert!(html.contains("d.type==='te-prop'"));
        assert!(html.contains("/api/props/"));
        let head = r.response(&web_url, "HEAD", None).unwrap();
        assert!(head.body.is_empty());
        assert!(
            head.headers
                .contains(&("Content-Length".into(), html.len().to_string()))
        );
        // scene-live HTML must stay unmodified
        let scene_resp = r
            .response(&format!("{ORIGIN}/scene-live/index.html"), "GET", None)
            .unwrap();
        let scene_html = String::from_utf8(scene_resp.body).unwrap();
        assert_eq!(scene_html, "<html><head></head><body>scene</body></html>");
    }
    #[cfg(windows)]
    #[test]
    fn linked_project_resources_are_rejected() {
        use std::os::windows::fs::symlink_file;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let outside = dir.path().join("outside.js");
        std::fs::write(&outside, b"outside").unwrap();
        if let Err(error) = symlink_file(&outside, root.join("linked.js")) {
            assert_eq!(
                error.raw_os_error(),
                Some(1314),
                "unexpected symlink failure: {error}"
            );
            return;
        }
        assert!(contained(&root.canonicalize().unwrap(), "linked.js").is_err());
    }
}
