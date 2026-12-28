//! Drives the real WebKitGTK helper. Needs `twilight-webview` built and a display; without them the
//! tests pass empty unless `TWILIGHT_REQUIRE_WEBVIEW` is set.
#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use twilight_win32::{
    remote_view::{Input, Modifiers, RemoteView, keysym},
    wallpaper_engine::{ClampedWallpaperLayout, WallpaperFit},
    webview_host::*,
};

fn ready() -> bool {
    let display = ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some());
    let ready = display && is_webview2_available();
    assert!(ready || std::env::var_os("TWILIGHT_REQUIRE_WEBVIEW").is_none(), "the embedded browser is required here");
    ready
}
fn wait<T>(what: &str, mut poll: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until {
        if let Some(value) = poll() {
            return value;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

const PAGE: &str = r#"<!doctype html><link rel=stylesheet href=page.css><script src=page.js></script>
<button id=go>go</button><input id=name><select id=pick><option>one<option disabled>two<option>三</select><a id=out href="https://example.invalid/x">out</a>"#;
const STYLE: &str = "body{margin:0;background:#102030}button,input,select,a{position:absolute;left:0;width:200px;height:40px;box-sizing:border-box;margin:0;border:0}
button{top:0;background:#fff;cursor:pointer}input{top:50px}select{top:100px}a{top:150px;background:#0a0}";
/// Reports through RPC arguments, the only way out a page has.
const SCRIPT: &str = r#"let port, id = 0;
const tell = (what, value) => port.postMessage({ id: ++id, method: 'host.environment', args: { what, value } });
addEventListener('message', event => {
  if (event.data?.type !== 'twilight-experience-connect') return;
  port = event.ports[0];
  port.onmessage = ({ data }) => tell('port', data);
  tell('connected', { origin: event.origin, own: location.origin, secure: isSecureContext, width: innerWidth, chrome: typeof window.require });
  fetch('https://example.invalid/').then(() => tell('fetch', 'leaked'), () => tell('fetch', 'blocked'));
});
addEventListener('DOMContentLoaded', () => {
  go.onclick = event => { tell('click', event.isTrusted); go.style.background = '#f00'; };
  document.getElementById('name').oninput = event => tell('typed', event.target.value);
  pick.onchange = () => tell('picked', pick.value);
  postMessage({ type: 'twilight-experience-ready', bridgeVersion: 1 }, '*');
});"#;

fn spec(root: &Path, page: &str) -> IsolatedWebViewSpec {
    std::fs::create_dir_all(root.join("ui")).unwrap();
    for (name, text) in [("index.html", page), ("page.css", STYLE), ("page.js", SCRIPT)] {
        std::fs::write(root.join("ui").join(name), text).unwrap();
    }
    IsolatedWebViewSpec {
        title: "Fixture".into(),
        plugin_id: "com.example.page".into(),
        experience_id: "page".into(),
        version: "1.0.0".into(),
        version_root: root.into(),
        entry_rel: "ui/index.html".into(),
        bridge_version: 1,
        permissions: vec!["ui:inject".into(), "player:observe".into()],
        width: 400,
        height: 300,
        embedded: Some(ExperiencePlacement { parent: 1, bounds: [0; 4], clip: [0; 4], visible: true }),
        cover_roots: vec![],
    }
}
struct Page {
    handle: IsolatedWebViewHandle,
    focus_left: Option<bool>,
    others: Vec<WebViewHostEvent>,
}
impl Page {
    fn view(&self) -> &Arc<RemoteView> {
        self.handle.view()
    }
    fn told(&mut self, what: &str) -> Value {
        wait(what, || {
            while let Some(event) = self.handle.try_recv() {
                match event {
                    WebViewHostEvent::RpcRequest { document, id, method, args } => {
                        assert_eq!(method, "host.environment");
                        self.handle.send(WebViewHostCommand::ReplyRpc { document, id, value: Some(json!({"answer": id})), error: None });
                        if args["what"] == what {
                            return Some(args["value"].clone());
                        }
                    }
                    WebViewHostEvent::MoveFocus { backward } => self.focus_left = Some(backward),
                    WebViewHostEvent::Error(problem) => panic!("{problem}"),
                    other => self.others.push(other),
                }
            }
            None
        })
    }
    fn click(&self, x: f64, y: f64) {
        let modifiers = Modifiers::default();
        self.view().input(Input::Move { x, y, modifiers });
        for down in [true, false] {
            self.view().input(Input::Button { x, y, button: 1, down, modifiers });
        }
    }
    fn press(&self, name: &str, typed: Option<&str>) {
        for down in [true, false] {
            self.view().input(Input::Key { keysym: keysym(name, typed).unwrap(), down, modifiers: Modifiers::default() });
        }
    }
    fn pixel(&self, what: &str, x: u32, y: u32, expected: [u8; 3]) {
        wait(what, || {
            let frame = self.view().take_frame()?;
            let at = ((y * frame.width + x) * 4) as usize;
            let [b, g, r, a] = frame.bgra[at..at + 4].try_into().unwrap();
            ([r, g, b, a] == [expected[0], expected[1], expected[2], 255]).then_some(())
        });
    }
}

#[test]
fn a_plugin_page_connects_answers_input_and_stays_isolated() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let handle = spawn_isolated_experience_webview(spec(dir.path(), PAGE)).unwrap();
    let mut page = Page { handle, focus_left: None, others: vec![] };
    // Two display pixels for each CSS pixel, as on a HiDPI screen.
    page.view().resize(800, 600, 2.);
    let hello = page.told("connected");
    assert_eq!(hello["origin"], hello["own"]);
    assert_eq!(hello["own"], "twilight-page://com.example.page.plugin-ui.twilight.local");
    assert_eq!((&hello["secure"], &hello["chrome"]), (&json!(true), &json!("undefined")));
    assert_eq!(page.told("fetch"), "blocked");
    assert!(page.others.iter().any(|e| matches!(e, WebViewHostEvent::Connected { bridge_version: 1 })));
    page.pixel("the page background", 700, 500, [0x10, 0x20, 0x30]);

    page.view().input(Input::Focus(true));
    page.click(100., 40.);
    assert_eq!(page.told("click"), true);
    page.pixel("the pressed button", 20, 10, [0xff, 0, 0]);
    wait("the cursor", || (page.view().cursor() == "pointer").then_some(()));

    page.click(100., 140.);
    wait("text input", || page.view().editing().then_some(()));
    page.press("a", Some("a"));
    assert_eq!(page.told("typed"), "a");
    page.view().input(Input::Preedit { text: "ni".into(), cursor: 2 });
    assert_eq!(page.told("typed"), "ani");
    page.view().input(Input::Commit("你".into()));
    wait("the finished composition", || (page.told("typed") == "a你").then_some(()));
    let [x, y, _, height] = page.view().caret();
    assert!((10..200).contains(&x) && (100..180).contains(&(y + height / 2)), "the caret is in the field: {x},{y}");

    page.click(100., 240.);
    let menu = wait("the options", || page.view().menu());
    assert_eq!(menu.items.iter().map(|i| (i.label.as_str(), i.enabled)).collect::<Vec<_>>(), [("one", true), ("two", false), ("三", true)]);
    page.view().input(Input::Choose(Some(2)));
    assert_eq!(page.told("picked"), "三");

    page.handle.send(WebViewHostCommand::PushEvent { event: "player".into(), value: json!({"cover": "cover://a.png"}) });
    let event = wait("the pushed event", || Some(page.told("port")).filter(|v| v["event"] == "player"));
    assert_eq!(event["value"]["cover"], "twilight-page://com.example.page.plugin-ui.twilight.local/_covers/a.png");

    // Keyboard traversal enters at the first control and leaves after the last.
    page.view().input(Input::FocusEdge { backward: false });
    for _ in 0..4 {
        page.press("tab", None);
    }
    page.handle.send(WebViewHostCommand::PushEvent { event: "queue".into(), value: Value::Null });
    wait("focus to leave", || {
        page.told("port");
        page.handle.send(WebViewHostCommand::PushEvent { event: "queue".into(), value: Value::Null });
        page.focus_left
    });
    assert_eq!(page.focus_left, Some(false));

    page.handle.send(WebViewHostCommand::Reload);
    page.told("connected");
    page.handle.send(WebViewHostCommand::Close);
    wait("the page to close", || match page.handle.try_recv()? {
        WebViewHostEvent::Closed(problem) => { assert_eq!(problem, None); Some(()) }
        _ => None,
    });
}

#[test]
fn a_page_that_never_connects_or_names_another_version_reports_it() {
    if !ready() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut wrong = spec(dir.path(), PAGE);
    wrong.bridge_version = 9;
    let handle = spawn_isolated_experience_webview(wrong).unwrap();
    wait("the version error", || match handle.try_recv()? {
        WebViewHostEvent::Error(problem) => Some(assert!(!problem.is_empty())),
        WebViewHostEvent::Connected { .. } => panic!("an unknown bridge must not connect"),
        _ => None,
    });
}

#[test]
fn a_wallpaper_page_streams_pictures_pauses_and_can_be_left() {
    if !ready() {
        return;
    }
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    let page = "<body style='background:rgb(0,0,200)'><script>addEventListener('te-wallpaper-properties',e=>document.body.style.background=e.detail.color.value)</script>";
    let handle = spawn_wallpaper_webview(WallpaperWebViewSpec {
        url: "https://wallpaper.twilight.local/web/1/index.html".into(),
        policy: WallpaperSandboxPolicy {
            allowed_origin: "https://wallpaper.twilight.local".into(),
            interactive: false,
            muted: true,
            kind_scene: false,
        },
        layout: ClampedWallpaperLayout { fit: WallpaperFit::Cover, scrim: 0., offset_x: 0., offset_y: 0., offset_z: 0., zoom: 100. },
        width: 320,
        height: 200,
        capture_interval_ms: 33,
        resources: Some(Arc::new(move |url, method, _| {
            log.lock().unwrap().push(format!("{method} {url}"));
            Ok(WallpaperResourceResponse {
                status: 200,
                headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
                body: page.into(),
            })
        })),
        properties: json!({"props": [{"name": "color", "ptype": "color", "value": "rgb(0, 200, 0)"}], "overrides": {}}),
        parent_hwnd: None,
        child_bounds: (0, 0, 320, 200),
    })
    .unwrap();
    let mut left = false;
    let mut picture = |what: &str, width: u32, color: [u8; 3]| {
        wait(what, || {
            while let Some(event) = handle.try_recv() {
                match event {
                    WallpaperWebViewEvent::Error(problem) => panic!("{problem}"),
                    WallpaperWebViewEvent::ExitInteraction => left = true,
                    _ => {}
                }
            }
            let frame = handle.take_frame()?;
            let at = (frame.width as usize * (frame.height as usize - 20) + 20) * 4;
            (frame.width == width && frame.bgra[at..at + 3] == [color[2], color[1], color[0]]).then_some(())
        });
        std::mem::take(&mut left)
    };
    picture("the configured colour", 320, [0, 200, 0]);
    assert_eq!(asked.lock().unwrap()[0], "GET https://wallpaper.twilight.local/web/1/index.html");
    handle.send(WallpaperWebViewCommand::SetProperties(json!({"overrides": {"color": "rgb(200, 0, 0)"}})));
    picture("the changed colour", 320, [200, 0, 0]);
    handle.send(WallpaperWebViewCommand::SetBounds { width: 480, height: 270, child_bounds: (0, 0, 480, 270) });
    picture("the new size", 480, [200, 0, 0]);
    handle.send(WallpaperWebViewCommand::SetBounds { width: 160, height: 100, child_bounds: (0, 0, 160, 100) });
    picture("a smaller size", 160, [200, 0, 0]);
    handle.send(WallpaperWebViewCommand::SetBounds { width: 480, height: 270, child_bounds: (0, 0, 480, 270) });
    picture("the larger size again", 480, [200, 0, 0]);

    handle.send(WallpaperWebViewCommand::SetInteractive { interactive: true, parent_hwnd: None, bounds: (0, 0, 480, 270) });
    handle.view().resize(480, 270, 1.);
    std::thread::sleep(Duration::from_millis(500));
    for down in [true, false] {
        handle.view().input(Input::Button { x: 430., y: 30., button: 1, down, modifiers: Modifiers::default() });
    }
    wait("the exit button", || matches!(handle.try_recv()?, WallpaperWebViewEvent::ExitInteraction).then_some(()));
}
