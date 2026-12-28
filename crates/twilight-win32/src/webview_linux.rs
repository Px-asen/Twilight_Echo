//! Linux browser host. WebKitGTK runs in the separate `twilight-webview` process: the desktop links
//! neither GTK nor WebKit, keeps working without them, and survives a browser crash. Every decision
//! is taken here with the policy shared by all platforms; see `crates/twilight-webview/src/helper.c`
//! for the other end of the messages.
use crate::{
    Win32Error, Win32Result,
    locale::active_locale,
    remote_view::{EVAL_COPY, Menu, MenuItem, Packet, RemoteView},
    webview_page::*,
    webview_protocol::*,
};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, select};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::Shutdown,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_MESSAGE: usize = 96 * 1024 * 1024;
const EVAL_INSPECT: u32 = 2;
/// WebKit draws where no pointer or window focus exists, so the page itself reports the cursor it
/// wants and when keyboard traversal has run past its last control.
const OFFSCREEN_SCRIPT: &str = r#"(() => {
  const channel = window.chrome?.webview;
  if (!channel) return;
  let current = '';
  addEventListener('mouseover', event => {
    let name = getComputedStyle(event.target).cursor;
    if (name === 'auto') {
      const field = event.target.closest('textarea,input,[contenteditable]');
      const typed = field && (field.tagName !== 'INPUT' || !/^(button|checkbox|color|file|image|radio|range|reset|submit)$/.test(field.type));
      name = event.target.closest('a[href]') ? 'pointer' : typed ? 'text' : 'default';
    }
    if (name !== current) channel.postMessage({ kind: 'cursor', name: current = name });
  }, { capture: true, passive: true });
  addEventListener('keydown', event => {
    if (event.key !== 'Tab' || event.ctrlKey || event.altKey || event.defaultPrevented) return;
    setTimeout(() => {
      if (!document.hasFocus()) channel.postMessage({ kind: 'focus-leave', backward: event.shiftKey });
    });
  });
})();"#;

fn helper() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TWILIGHT_WEBVIEW_HELPER") {
        return Some(path.into()).filter(|p: &PathBuf| p.is_file());
    }
    Some(std::env::current_exe().ok()?.with_file_name("twilight-webview")).filter(|p| p.is_file())
}
/// The helper only starts when its WebKitGTK libraries are installed.
pub(crate) fn available() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    if std::env::var("TWILIGHT_DISABLE_WEBVIEW2").is_ok_and(|v| v.trim() == "1") {
        return false;
    }
    *FOUND.get_or_init(|| {
        let Some(helper) = helper() else { return false };
        match Command::new(&helper).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output() {
            Ok(out) if out.status.success() => {
                tracing::info!(engine = %String::from_utf8_lossy(&out.stdout).trim(), "embedded browser ready");
                true
            }
            result => {
                tracing::warn!(?result, "embedded browser unavailable; is WebKitGTK 4.1 installed?");
                false
            }
        }
    })
}
pub(crate) fn unavailable() -> Win32Error {
    Win32Error::InvalidState(
        active_locale()
            .l("需要安装 WebKitGTK 4.1 才能显示网页内容", "Install WebKitGTK 4.1 to show web content")
            .into(),
    )
}

enum Event {
    Navigation { id: u32, kind: NavigationKind, main_response: bool, url: String },
    Request { id: u32, method: String, url: String, range: Option<String> },
    Message { source: String, body: String },
    Committed,
    Finished,
    Problem(String),
    Crashed,
    CloseRequested,
    Evaluated { id: u32, ok: bool, value: String },
    Cookies(Vec<(String, String, String)>),
    Exited,
}

struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        self.take(n).map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

/// Pictures the helper wrote. It may only ever grow, which the seal below guarantees.
struct Pictures {
    file: std::fs::File,
    map: *mut libc::c_void,
    len: usize,
}
// SAFETY: The mapping belongs to this value and is only read through `&mut self`.
unsafe impl Send for Pictures {}
impl Pictures {
    fn new() -> std::io::Result<Self> {
        // SAFETY: A valid name and flags; the returned descriptor is owned immediately.
        let fd = unsafe { libc::memfd_create(c"twilight-page".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` was just created and has no other owner.
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        // SAFETY: Sealing a descriptor this process owns.
        if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { file, map: std::ptr::null_mut(), len: 0 })
    }
    fn unmap(&mut self) {
        if self.len > 0 {
            // SAFETY: Exactly the range returned by mmap.
            unsafe { libc::munmap(self.map, self.len) };
            self.len = 0;
        }
    }
    fn frame(&mut self, offset: u64, width: u32, height: u32) -> Option<PageFrame> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return None;
        }
        let start = usize::try_from(offset).ok()?;
        let size = width as usize * height as usize * 4;
        let end = start.checked_add(size)?;
        if end > self.len {
            let len = usize::try_from(self.file.metadata().ok()?.len()).ok()?;
            if end > len {
                return None;
            }
            self.unmap();
            // SAFETY: A shared read-only view of a file that cannot shrink.
            let map = unsafe {
                libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, self.file.as_raw_fd(), 0)
            };
            if map == libc::MAP_FAILED {
                return None;
            }
            (self.map, self.len) = (map, len);
        }
        let mut bgra = Arc::<[u8]>::new_uninit_slice(size);
        // SAFETY: The range is inside the mapping, the destination is new, and the helper leaves the
        // slot alone until it is returned. Bytes have no invalid values.
        let bgra = unsafe {
            std::ptr::copy_nonoverlapping(
                self.map.cast::<u8>().add(start),
                Arc::get_mut(&mut bgra)?.as_mut_ptr().cast::<u8>(),
                size,
            );
            bgra.assume_init()
        };
        Some(PageFrame { width, height, bgra })
    }
}
impl Drop for Pictures {
    fn drop(&mut self) {
        self.unmap();
    }
}

struct Browser {
    child: Child,
    socket: UnixStream,
    view: Arc<RemoteView>,
    events: Receiver<Event>,
}
enum Mode<'a> {
    Offscreen,
    Window(&'a str),
}
impl Browser {
    fn start(mode: Mode, width: i32, height: i32) -> Win32Result<Self> {
        let helper = helper().ok_or_else(unavailable)?;
        let (socket, remote) = UnixStream::pair()?;
        let pictures = Pictures::new()?;
        let (control, shared) = (remote.as_raw_fd(), pictures.file.as_raw_fd());
        let (kind, title) = match mode {
            Mode::Offscreen => ("offscreen", ""),
            Mode::Window(title) => ("window", title),
        };
        let mut command = Command::new(helper);
        command
            .args([kind, &width.to_string(), &height.to_string(), title, PAGE_SCHEME])
            .args([control.to_string(), shared.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        // SAFETY: Only async-signal-safe calls on descriptors that outlive the spawn.
        unsafe {
            command.pre_exec(move || {
                for fd in [control, shared] {
                    if libc::fcntl(fd, libc::F_SETFD, 0) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        drop(remote);
        let (out, outgoing) = crossbeam_channel::unbounded::<Vec<u8>>();
        let (tx, events) = crossbeam_channel::unbounded();
        let view = Arc::new(RemoteView::new(out));
        let browser = Self { child, socket, view: view.clone(), events };
        let mut writer = browser.socket.try_clone()?;
        std::thread::Builder::new().name("TwilightPageOut".into()).spawn(move || {
            while let Ok(packet) = outgoing.recv() {
                if writer.write_all(&packet).is_err() {
                    break;
                }
            }
        })?;
        let mut reader = browser.socket.try_clone()?;
        let weak = Arc::downgrade(&view);
        std::thread::Builder::new().name("TwilightPageIn".into()).spawn(move || {
            let mut pictures = pictures;
            let _ = read_events(&mut reader, &mut pictures, &weak, &tx);
            let _ = tx.send(Event::Exited);
        })?;
        Ok(browser)
    }
    fn send(&self, packet: Packet) {
        let _ = self.view.out.send(packet.done());
    }
    fn script(&self, source: &str) {
        self.send(Packet::new(b'S').text(source).u8(0));
    }
    fn load(&self, url: &str) {
        self.send(Packet::new(b'L').text(url));
    }
    fn evaluate(&self, id: u32, source: &str) {
        self.send(Packet::new(b'E').u32(id).text(source));
    }
    fn deliver(&self, message: Option<Value>) {
        if let Some(message) = message {
            self.evaluate(0, &deliver_script(&message));
        }
    }
    fn decide(&self, id: u32, allow: bool) {
        if id != 0 {
            self.send(Packet::new(b'D').u32(id).u8(allow.into()));
        }
    }
    fn navigate(&self, id: u32, url: &str, decision: Navigation) {
        self.decide(id, decision == Navigation::Allow);
        if decision == Navigation::External {
            crate::webview_host::open_external_https_url(url);
        }
    }
    fn answer(&self, id: u32, response: WallpaperResourceResponse) {
        let full_type = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.to_ascii_lowercase())
            .unwrap_or_default();
        let content_type = full_type.split(';').next().unwrap_or_default().trim();
        // WebKit drops the charset of a private scheme and guesses Latin-1. A byte order mark
        // states the encoding of the documents whose own text would otherwise be misread.
        let mark: &[u8] = if response.status == 200
            && full_type.contains("charset=utf-8")
            && matches!(content_type, "text/html" | "text/css" | "text/javascript" | "application/javascript")
            && !response.body.is_empty()
            && !response.body.starts_with(b"\xef\xbb\xbf")
        {
            b"\xef\xbb\xbf"
        } else {
            b""
        };
        let headers: String = response
            .headers
            .iter()
            .filter(|(name, value)| {
                // The stream states its own length.
                !name.eq_ignore_ascii_case("content-length") && !(name.clone() + value).contains(['\r', '\n'])
            })
            .map(|(name, value)| format!("{name}: {value}\n"))
            .collect();
        self.send(Packet::new(b'R').u32(id).u32(response.status.into()).text(content_type).text(&headers).raw(mark).raw(&response.body));
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
        // The helper leaves by itself; do not wait on one that hangs.
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_events(
    socket: &mut UnixStream,
    pictures: &mut Pictures,
    view: &std::sync::Weak<RemoteView>,
    events: &Sender<Event>,
) -> std::io::Result<()> {
    loop {
        let mut head = [0; 5];
        socket.read_exact(&mut head)?;
        let len = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
        if len > MAX_MESSAGE {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let mut body = vec![0; len];
        socket.read_exact(&mut body)?;
        let Some(view) = view.upgrade() else { return Ok(()) };
        if let Some(event) = decode(head[4], &mut Reader(&body), pictures, &view)
            && events.send(event).is_err()
        {
            return Ok(());
        }
    }
}
/// Handles what concerns only the picture and its input here; the rest is for the page's session.
fn decode(kind: u8, r: &mut Reader, pictures: &mut Pictures, view: &RemoteView) -> Option<Event> {
    Some(match kind {
        b'H' => {
            if r.u8()? == 0 {
                tracing::warn!("the system does not allow bubblewrap its namespaces; web pages run without WebKit's sandbox");
            }
            return None;
        }
        b'F' => {
            let (slot, offset, width, height) = (r.u32()?, r.u64()?, r.u32()?, r.u32()?);
            let frame = pictures.frame(offset, width, height);
            let _ = view.out.send(Packet::new(b'A').u32(slot).done());
            view.state.lock().frame = Some(frame?);
            view.changed.notify_one();
            return None;
        }
        b'i' => {
            view.state.lock().editing = r.u8()? != 0;
            view.changed.notify_one();
            return None;
        }
        b'c' => {
            view.state.lock().caret = [r.i32()?, r.i32()?, r.i32()?, r.i32()?];
            return None;
        }
        b'O' => {
            let anchor = [r.i32()?, r.i32()?, r.i32()?, r.i32()?];
            let count = r.u32()?;
            let mut items = Vec::new();
            for _ in 0..count {
                let flags = r.u8()?;
                items.push(MenuItem {
                    label: r.text()?,
                    enabled: flags & 1 != 0,
                    selected: flags & 2 != 0,
                    heading: flags & 4 != 0,
                });
            }
            view.state.lock().menu = Some(Menu { anchor, items });
            view.changed.notify_one();
            return None;
        }
        b'q' => {
            view.state.lock().menu = None;
            view.changed.notify_one();
            return None;
        }
        b'N' => {
            let (id, flags) = (r.u32()?, r.u8()?);
            Event::Navigation {
                id,
                kind: NavigationKind { gesture: flags & 1 != 0, new_window: flags & 2 != 0 },
                main_response: flags & 4 != 0,
                url: r.text()?,
            }
        }
        b'Q' => Event::Request {
            id: r.u32()?,
            method: r.text()?,
            url: r.text()?,
            range: r.text().filter(|v| !v.is_empty()),
        },
        b'G' => {
            let (source, body) = (r.text()?, r.text()?);
            if let Some(name) = body
                .contains("\"cursor\"")
                .then(|| serde_json::from_str::<Value>(&body).ok())
                .flatten()
                .filter(|v| v["kind"] == "cursor")
                .and_then(|v| v["name"].as_str().map(str::to_owned))
            {
                view.state.lock().cursor = name;
                view.changed.notify_one();
                return None;
            }
            Event::Message { source, body }
        }
        b'B' => Event::Committed,
        b'L' => Event::Finished,
        b'E' => Event::Problem(r.text()?),
        b'X' => Event::Crashed,
        b'W' => Event::CloseRequested,
        b'V' => {
            let (id, ok, value) = (r.u32()?, r.u8()? != 0, r.text()?);
            if id == EVAL_COPY {
                if let Ok(Value::String(text)) = serde_json::from_str(&value)
                    && ok
                    && !text.is_empty()
                {
                    view.state.lock().clipboard = Some(text);
                    view.changed.notify_one();
                }
                return None;
            }
            Event::Evaluated { id, ok, value }
        }
        b'K' => {
            let count = r.u32()?;
            let mut rows = Vec::new();
            for _ in 0..count {
                rows.push((r.text()?, r.text()?, r.text()?));
            }
            Event::Cookies(rows)
        }
        _ => return None,
    })
}
fn helper_gone() -> String {
    active_locale().l("内嵌浏览器进程已退出，可重试连接", "The embedded browser exited; retry connecting").into()
}

// ---- plugin experiences ----
pub(crate) fn experience(spec: IsolatedWebViewSpec) -> Win32Result<IsolatedWebViewHandle> {
    if !available() {
        return Err(unavailable());
    }
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = shutdown.clone();
    let mut session = ExperienceSession::new(&spec, event_tx.clone())?;
    let browser = Browser::start(Mode::Offscreen, spec.width.max(1), spec.height.max(1))?;
    let view = browser.view.clone();
    let join = std::thread::Builder::new()
        .name(format!("TwilightExperience-{}", spec.plugin_id))
        .spawn(move || {
            let failure = run_experience(&mut session, &browser, &cmd_rx, &stop);
            drop(browser);
            if let Some(problem) = &failure {
                session.error(problem.clone());
            }
            let _ = event_tx.send(WebViewHostEvent::Closed(failure));
        })?;
    Ok(IsolatedWebViewHandle { cmd_tx, event_rx, shutdown, join: Some(join), view })
}
fn run_experience(
    session: &mut ExperienceSession,
    browser: &Browser,
    commands: &Receiver<WebViewHostCommand>,
    stop: &AtomicBool,
) -> Option<String> {
    for script in session.scripts() {
        browser.script(&script);
    }
    browser.script(OFFSCREEN_SCRIPT);
    session.document_started();
    browser.load(&session.entry_url);
    let files = session.files();
    #[cfg(feature = "visual-tests")]
    let mut evaluations = std::collections::HashMap::new();
    #[cfg(feature = "visual-tests")]
    let mut next_evaluation = 16u32;
    let mut started = false;
    while !stop.load(Ordering::Acquire) {
        select! {
            recv(browser.events) -> event => match event.unwrap_or(Event::Exited) {
                Event::Navigation { id, kind, main_response, url } => {
                    let decision = session.navigation(&url, if main_response { NavigationKind::default() } else { kind });
                    browser.navigate(id, &url, decision);
                }
                Event::Request { id, method, url, .. } => browser.answer(id, files.resource(&url, &method)),
                Event::Message { source, body } => browser.deliver(session.message(&source, &body)),
                // The first document was announced when the session started.
                Event::Committed => if std::mem::replace(&mut started, true) { session.document_started() },
                Event::Problem(problem) => session.error(problem),
                Event::Crashed => session.crashed(),
                Event::CloseRequested => return None,
                Event::Exited => return Some(helper_gone()),
                #[cfg(feature = "visual-tests")]
                Event::Evaluated { id, ok, value } => if let Some(reply) = evaluations.remove(&id) {
                    let reply: std::sync::mpsc::Sender<Result<Value, String>> = reply;
                    let _ = reply.send(if ok { serde_json::from_str(&value).map_err(|e| e.to_string()) } else { Err(value) });
                },
                _ => {}
            },
            recv(commands) -> command => match command.unwrap_or(WebViewHostCommand::Close) {
                // The shell sizes and paints the picture; only its visibility matters here.
                WebViewHostCommand::Place(place) => browser.send(Packet::new(b'v').u8(place.visible.into())),
                WebViewHostCommand::FocusFromTab { backward } => {
                    browser.view.input(crate::remote_view::Input::FocusEdge { backward });
                }
                WebViewHostCommand::Focus => browser.view.input(crate::remote_view::Input::Focus(true)),
                WebViewHostCommand::PushEvent { event, value } => browser.deliver(session.event(&event, value)),
                WebViewHostCommand::ReplyRpc { document, id, value, error } => {
                    browser.deliver(session.reply(document, id, value, error));
                }
                WebViewHostCommand::SetTitle(title) => browser.send(Packet::new(b'T').text(&title)),
                WebViewHostCommand::Reload => {
                    session.connected = false;
                    browser.send(Packet::new(b'r'));
                }
                WebViewHostCommand::Close => return None,
                #[cfg(feature = "visual-tests")]
                WebViewHostCommand::EvaluateForTest { script, reply } => {
                    evaluations.insert(next_evaluation, reply);
                    browser.evaluate(next_evaluation, &script);
                    next_evaluation += 1;
                }
                #[cfg(feature = "visual-tests")]
                WebViewHostCommand::CaptureForTest { reply } => {
                    let _ = reply.send(Err("pages are part of the window picture on Linux".into()));
                }
            },
            default(Duration::from_millis(250)) => {}
        }
        session.tick();
    }
    None
}

// ---- wallpapers ----
pub(crate) fn wallpaper(spec: WallpaperWebViewSpec) -> Win32Result<WallpaperWebViewHandle> {
    if !available() {
        return Err(unavailable());
    }
    let session = WallpaperSession::new(&spec)?;
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = shutdown.clone();
    let size = resolve_wallpaper_offscreen_size(spec.width, spec.height, spec.policy.kind_scene, (1280, 720));
    let browser = Browser::start(Mode::Offscreen, size.0, size.1)?;
    let view = browser.view.clone();
    let join = std::thread::Builder::new().name("TwilightWallpaperWebView".into()).spawn(move || {
        if let Err(problem) = run_wallpaper(session, &spec, size, &browser, &cmd_rx, &event_tx, &stop) {
            let _ = event_tx.send(WallpaperWebViewEvent::Error(problem));
        }
        drop(browser);
        let _ = event_tx.send(WallpaperWebViewEvent::Closed);
    })?;
    Ok(WallpaperWebViewHandle { cmd_tx, event_rx, shutdown, join: Some(join), view })
}
fn run_wallpaper(
    mut session: WallpaperSession,
    spec: &WallpaperWebViewSpec,
    mut size: (i32, i32),
    browser: &Browser,
    commands: &Receiver<WallpaperWebViewCommand>,
    events: &Sender<WallpaperWebViewEvent>,
    stop: &AtomicBool,
) -> Result<(), String> {
    browser.script(CHANNEL_SCRIPT);
    browser.script(OFFSCREEN_SCRIPT);
    browser.send(Packet::new(b'M').u8(spec.policy.muted.into()));
    browser.send(Packet::new(b'I').u32(spec.capture_interval_ms.clamp(16, 250) as u32));
    let files = session.files();
    // No picture leaves before the page has its settings.
    let (mut loaded, mut visible) = (false, true);
    let show = |on: bool| browser.send(Packet::new(b'v').u8(on.into()));
    show(false);
    browser.view.resize(size.0 as u32, size.1 as u32, 1.);
    if let Some(url) = session.address(&spec.url) {
        browser.load(&url);
    }
    while !stop.load(Ordering::Acquire) {
        select! {
            recv(browser.events) -> event => match event.unwrap_or(Event::Exited) {
                Event::Navigation { id, kind, main_response, url } => {
                    let decision = session.navigation(&url, if main_response { NavigationKind::default() } else { kind });
                    browser.navigate(id, &url, decision);
                }
                Event::Request { id, method, url, range } => {
                    browser.answer(id, wallpaper_resource(files.as_ref(), &url, &method, range.as_deref()));
                }
                Event::Message { source, body } => if session.is_exit(&source, &body) {
                    let _ = events.send(WallpaperWebViewEvent::ExitInteraction);
                },
                Event::Finished => {
                    loaded = true;
                    browser.evaluate(0, &session.script());
                    show(visible);
                    let _ = events.send(WallpaperWebViewEvent::Ready);
                }
                Event::Evaluated { id: EVAL_INSPECT, ok: true, value } => {
                    if let Ok(value) = serde_json::from_str(&value) {
                        let _ = events.send(WallpaperWebViewEvent::Observed(value));
                    }
                }
                Event::Problem(problem) => { let _ = events.send(WallpaperWebViewEvent::Error(problem)); }
                Event::Crashed => { let _ = events.send(WallpaperWebViewEvent::Error(WallpaperSession::crash_message())); }
                Event::Exited => return Err(helper_gone()),
                _ => {}
            },
            recv(commands) -> command => {
                let command = command.unwrap_or(WallpaperWebViewCommand::Close);
                if session.apply(&command) && loaded {
                    browser.evaluate(0, &session.script());
                }
                match command {
                    WallpaperWebViewCommand::Navigate(url) => if let Some(url) = session.address(&url) {
                        loaded = false;
                        show(false);
                        browser.load(&url);
                    },
                    // While the user works in the page, the shell lays it out like any other view.
                    WallpaperWebViewCommand::SetInteractive { .. } => if !session.interactive {
                        browser.view.input(crate::remote_view::Input::Focus(false));
                        browser.view.resize(size.0 as u32, size.1 as u32, 1.);
                    },
                    WallpaperWebViewCommand::SetBounds { width, height, .. } => {
                        size = resolve_wallpaper_offscreen_size(width, height, session.scene(), size);
                        if !session.interactive {
                            browser.view.resize(size.0 as u32, size.1 as u32, 1.);
                        }
                    }
                    WallpaperWebViewCommand::SetVisible(on) => {
                        visible = on;
                        show(visible && loaded);
                    }
                    WallpaperWebViewCommand::Inspect => browser.evaluate(EVAL_INSPECT, INSPECT_SCRIPT),
                    #[cfg(debug_assertions)]
                    WallpaperWebViewCommand::ClickElement(id) => {
                        browser.evaluate(0, &format!("document.getElementById({})?.click()", Value::from(id)));
                    }
                    WallpaperWebViewCommand::Close => return Ok(()),
                    _ => {}
                }
            },
            default(Duration::from_millis(250)) => {}
        }
    }
    Ok(())
}

// ---- official sign-in ----
pub(crate) fn sign_in(
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    spec: &crate::sign_in_policy::SignInSpec,
    fixture: Option<(&str, &str, &str)>,
) -> Result<String, String> {
    use tokio::sync::oneshot::error::TryRecvError;
    if !matches!(cancel.try_recv(), Err(TryRecvError::Empty)) {
        return Err(spec.cancel_msg.into());
    }
    let browser = Browser::start(Mode::Window(spec.title), 920, 680).map_err(|e| e.to_string())?;
    match fixture {
        Some((name, domain, value)) => browser.send(Packet::new(b'Y').text(name).text(domain).text(value)),
        None => browser.load(spec.initial_url),
    }
    browser.send(Packet::new(b'w'));
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut next = Instant::now();
    let mut asked = false;
    loop {
        if !matches!(cancel.try_recv(), Err(TryRecvError::Empty)) {
            return Err(spec.cancel_msg.into());
        }
        if Instant::now() >= deadline {
            return Err(spec.timeout_msg.into());
        }
        if !asked && Instant::now() >= next {
            next = Instant::now() + Duration::from_millis(700);
            asked = true;
            browser.send(Packet::new(b'K').text(spec.cookie_url));
        }
        match browser.events.recv_timeout(Duration::from_millis(50)) {
            Ok(Event::Navigation { id, kind, main_response, url }) => {
                let official = blank(&url) || (spec.origin_ok)(&url);
                if kind.new_window {
                    // Providers open their consent page in a popup; it continues in this window.
                    browser.decide(id, false);
                    if official {
                        browser.load(&url);
                    } else if kind.gesture {
                        crate::webview_host::open_external_https_url(&url);
                    }
                } else if official || (!main_response && !kind.gesture) {
                    // WebKit asks about embedded frames here as well. The window's own document is
                    // checked once more when its response arrives, before any of it is shown.
                    browser.decide(id, true);
                } else {
                    browser.navigate(id, &url, if main_response { Navigation::Deny } else { Navigation::External });
                }
            }
            Ok(Event::Request { id, .. }) => browser.answer(id, WallpaperResourceResponse { status: 403, headers: vec![], body: vec![] }),
            Ok(Event::Cookies(rows)) => {
                asked = false;
                let rows = rows.into_iter().filter(|(name, ..)| spec.cookie_names.contains(&name.as_str())).collect();
                if let Some(session) = (spec.extract)(rows) {
                    return Ok(session);
                }
            }
            Ok(Event::CloseRequested) => return Err(spec.cancel_msg.into()),
            Ok(Event::Crashed) => browser.load(spec.initial_url),
            Ok(Event::Exited) | Err(RecvTimeoutError::Disconnected) => return Err(helper_gone()),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
