//! macOS browser host: `WKWebView` inside the desktop process, main thread only. Commands arrive on
//! a channel like on every platform, and a small thread forwards them to the main queue in order.
//!
//! Plugin pages and a wallpaper the user is working in are handed to the interface as native views,
//! which GPUI composites and focuses. Every other wallpaper runs in a window of its own outside the
//! screens, and its pictures go the same way as those of the other platforms. All decisions are
//! taken by the shared policy.
use crate::{Win32Error, Win32Result, sign_in_policy::SignInSpec, webview_page::*, webview_protocol::*};
use block2::{DynBlock, RcBlock};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use dispatch2::{DispatchQoS, DispatchQueue, DispatchTime, GlobalQueueIdentifier, MainThreadBound};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEvent, NSEventModifierFlags, NSImage, NSModalResponse, NSModalResponseOK,
    NSOpenPanel, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSHTTPCookie, NSHTTPURLResponse, NSNotification, NSNumber, NSPoint, NSRect,
    NSSize, NSString, NSURL, NSURLRequest,
};
use objc2_web_kit::*;
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_void,
    ptr::NonNull,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// AppKit moves on when Tab runs past the last control, but only the interface knows what is next.
const LEAVE_SCRIPT: &str = r#"(() => {
  const channel = window.chrome?.webview;
  if (!channel) return;
  addEventListener('keydown', event => {
    if (event.key !== 'Tab' || event.ctrlKey || event.altKey || event.metaKey) return;
    setTimeout(() => {
      const at = document.activeElement;
      if (!event.defaultPrevented && (!at || at === document.body || at === document.documentElement)) {
        channel.postMessage({ kind: 'focus-leave', backward: event.shiftKey });
      }
    });
  });
})();"#;
const MAX_IDLE_CAPTURE_MS: u64 = 500;

pub(crate) fn available() -> bool {
    !std::env::var("TWILIGHT_DISABLE_WEBVIEW2").is_ok_and(|v| v.trim() == "1")
}
fn main_thread() -> Win32Result<MainThreadMarker> {
    if !available() {
        return Err(Win32Error::InvalidState("embedded web content is disabled".into()));
    }
    MainThreadMarker::new().ok_or_else(|| Win32Error::InvalidState("web pages belong to the main thread".into()))
}
fn on_main(work: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(work);
}
fn on_main_after(ms: u64, work: impl FnOnce() + Send + 'static) {
    match DispatchTime::try_from(Duration::from_millis(ms)) {
        Ok(at) => drop(DispatchQueue::main().after(at, work)),
        Err(_) => on_main(work),
    }
}
fn in_background(work: impl FnOnce() + Send + 'static) {
    DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated)).exec_async(work);
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}
thread_local! {
    static PAGES: RefCell<HashMap<u64, Rc<Page>>> = RefCell::new(HashMap::new());
}
/// WebKit may call back while a page is in use, so the map is never borrowed for longer than this.
fn page(id: u64) -> Option<Rc<Page>> {
    PAGES.with(|pages| pages.borrow().get(&id).cloned())
}

/// The view of one page, for the interface to show.
pub struct NativePage {
    id: u64,
    view: MainThreadBound<Retained<PageView>>,
    lent: AtomicBool,
}
impl NativePage {
    pub fn id(&self) -> u64 {
        self.id
    }
    /// The page's `NSView`, taken out of its present place. The host leaves it alone until
    /// [`give_back`](Self::give_back).
    pub fn lend(&self) -> Option<NonNull<c_void>> {
        let view = self.view.get(MainThreadMarker::new()?);
        self.lent.store(true, Ordering::Release);
        view.removeFromSuperview();
        NonNull::new(Retained::as_ptr(view).cast_mut().cast())
    }
    /// Ends the loan, once the interface no longer holds the view.
    pub fn give_back(&self) {
        self.lent.store(false, Ordering::Release);
        let id = self.id;
        on_main(move || {
            if let Some(page) = page(id) {
                page.capture_if_needed();
            }
        });
    }
    fn lent(&self) -> bool {
        self.lent.load(Ordering::Acquire)
    }
}

type Files = Arc<dyn Fn(&str, &str, Option<&str>) -> WallpaperResourceResponse + Send + Sync>;
enum Role {
    Experience { session: RefCell<ExperienceSession>, started: Cell<bool> },
    Wallpaper(Wallpaper),
    SignIn { spec: SignInSpec, events: Sender<SignInEvent> },
}
struct Wallpaper {
    session: RefCell<WallpaperSession>,
    events: Sender<WallpaperWebViewEvent>,
    frames: Arc<parking_lot::Mutex<Option<PageFrame>>>,
    last: Arc<parking_lot::Mutex<Option<PageFrame>>>,
    size: Cell<(i32, i32)>,
    interval: u64,
    wait: Cell<u64>,
    loaded: Cell<bool>,
    visible: Cell<bool>,
    capturing: Cell<bool>,
}
enum SignInEvent {
    Cookies(Vec<(String, String, String)>),
    Closed,
}
struct Page {
    id: u64,
    native: Arc<NativePage>,
    view: Retained<PageView>,
    /// WebKit and AppKit keep only weak references to it.
    _delegate: Retained<PageDelegate>,
    window: Option<Retained<NSWindow>>,
    role: Role,
    files: Option<Files>,
    tasks: RefCell<Vec<(u64, Retained<ProtocolObject<dyn WKURLSchemeTask>>)>>,
}

define_class!(
    // SAFETY: WKWebView may be subclassed, and nothing here implements Drop.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[name = "TwilightPageView"]
    struct PageView;

    impl PageView {
        /// WebKit leaves the editing shortcuts to an Edit menu, which this application has none of.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            // SAFETY: The superclass implements this method with the same signature.
            let handled: bool = unsafe { msg_send![super(self), performKeyEquivalent: event] };
            handled || self.edit(event)
        }
    }
);
impl PageView {
    fn edit(&self, event: &NSEvent) -> bool {
        let held = event.modifierFlags()
            & (NSEventModifierFlags::Command
                | NSEventModifierFlags::Shift
                | NSEventModifierFlags::Option
                | NSEventModifierFlags::Control);
        let key = event.charactersIgnoringModifiers().map(|k| k.to_string().to_lowercase()).unwrap_or_default();
        let Some(action) = edit_action(&key, held) else { return false };
        // SAFETY: The standard editing actions take the sender as their only argument.
        unsafe { NSApplication::sharedApplication(self.mtm()).sendAction_to_from(action, None, Some(self)) }
    }
}
fn edit_action(key: &str, held: NSEventModifierFlags) -> Option<Sel> {
    let command = NSEventModifierFlags::Command;
    if held == command | NSEventModifierFlags::Shift {
        return (key == "z").then_some(sel!(redo:));
    }
    if held != command {
        return None;
    }
    Some(match key {
        "c" => sel!(copy:),
        "x" => sel!(cut:),
        "v" => sel!(paste:),
        "a" => sel!(selectAll:),
        "z" => sel!(undo:),
        _ => return None,
    })
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and nothing here implements Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TwilightPageDelegate"]
    #[ivars = u64]
    struct PageDelegate;

    unsafe impl NSObjectProtocol for PageDelegate {}

    unsafe impl WKNavigationDelegate for PageDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(&self, _view: &WKWebView, action: &WKNavigationAction, answer: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let allow = page(*self.ivars()).is_some_and(|page| page.navigates(action));
            answer.call((if allow { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
        }
        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(&self, _view: &WKWebView, response: &WKNavigationResponse, answer: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            // SAFETY: Plain accessors on a live object.
            let allow = page(*self.ivars()).is_some_and(|page| unsafe {
                response.canShowMIMEType()
                    && (!response.isForMainFrame()
                        || response.response().URL().is_some_and(|url| page.shows(&text_of(&url))))
            });
            answer.call((if allow { WKNavigationResponsePolicy::Allow } else { WKNavigationResponsePolicy::Cancel },));
        }
        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>) {
            if let Some(page) = page(*self.ivars()) {
                page.committed();
            }
        }
        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>) {
            if let Some(page) = page(*self.ivars()) {
                page.finished();
            }
        }
        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_early(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            if let Some(page) = page(*self.ivars()) {
                page.failed(error);
            }
        }
        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            if let Some(page) = page(*self.ivars()) {
                page.failed(error);
            }
        }
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn terminated(&self, _view: &WKWebView) {
            if let Some(page) = page(*self.ivars()) {
                page.crashed();
            }
        }
    }

    unsafe impl WKUIDelegate for PageDelegate {
        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn capture_permission(
            &self,
            _view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            _kind: WKMediaCaptureType,
            answer: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            answer.call((WKPermissionDecision::Deny,));
        }
        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_files(
            &self,
            _view: &WKWebView,
            parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            answer: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let panel = NSOpenPanel::openPanel(self.mtm());
            // SAFETY: Plain accessors on a live object.
            unsafe {
                panel.setAllowsMultipleSelection(parameters.allowsMultipleSelection());
                panel.setCanChooseDirectories(parameters.allowsDirectories());
            }
            let (answer, chosen) = (answer.copy(), panel.clone());
            panel.beginWithCompletionHandler(&RcBlock::new(move |response: NSModalResponse| {
                let files = (response == NSModalResponseOK).then(|| chosen.URLs());
                answer.call((files.map_or(std::ptr::null_mut(), Retained::autorelease_ptr),));
            }));
        }
    }

    unsafe impl WKScriptMessageHandler for PageDelegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _controller: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: Plain accessors on live objects.
            let (body, source) = unsafe {
                let frame = message.frameInfo();
                if !frame.isMainFrame() {
                    return;
                }
                (message.body(), source_of(&frame.securityOrigin()))
            };
            if let (Some(page), Some(body)) = (page(*self.ivars()), body.downcast_ref::<NSString>()) {
                page.message(&source, &body.to_string());
            }
        }
    }

    unsafe impl WKURLSchemeHandler for PageDelegate {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, _view: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            if let Some(page) = page(*self.ivars()) {
                page.request(task);
            }
        }
        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _view: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            if let Some(page) = page(*self.ivars()) {
                page.tasks.borrow_mut().retain(|(_, waiting)| !std::ptr::eq(&**waiting, task));
            }
        }
    }

    unsafe impl NSWindowDelegate for PageDelegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if let Some(page) = page(*self.ivars())
                && let Role::SignIn { events, .. } = &page.role
            {
                let _ = events.send(SignInEvent::Closed);
            }
        }
    }
);
impl PageDelegate {
    fn new(id: u64, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(id);
        // SAFETY: NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }
}

fn text_of(url: &NSURL) -> String {
    url.absoluteString().map(|s| s.to_string()).unwrap_or_default()
}
/// The origin WebKit vouches for, as an address the policy can check.
fn source_of(origin: &WKSecurityOrigin) -> String {
    // SAFETY: Plain accessors on a live object.
    let (scheme, host, port) = unsafe { (origin.protocol(), origin.host(), origin.port()) };
    if port > 0 { format!("{scheme}://{host}:{port}/") } else { format!("{scheme}://{host}/") }
}
fn rect(width: i32, height: i32) -> NSRect {
    NSRect::new(NSPoint::new(0., 0.), NSSize::new(width.max(1).into(), height.max(1).into()))
}
/// Sets a preference of WebKit that has no public setter; without it the page still works.
fn prefer(view: &PageView, setter: Sel, key: &str, value: bool) {
    if view.respondsToSelector(setter) {
        // SAFETY: The setter exists, and key-value coding unboxes the number to its argument type.
        unsafe {
            let _: () = msg_send![view, setValue: &*NSNumber::new_isize(value.into()), forKey: &*NSString::from_str(key)];
        }
    }
}

struct NewPage<'a> {
    id: u64,
    size: (i32, i32),
    scripts: &'a [String],
    files: Option<Files>,
    muted: bool,
    /// Extra text after WebKit's own name, for sites that refuse a browser without a version.
    browser: Option<&'a str>,
}
impl NewPage<'_> {
    fn open(self, mtm: MainThreadMarker, role: Role, window: impl FnOnce(&PageView, &PageDelegate) -> Option<Retained<NSWindow>>) -> Rc<Page> {
        let delegate = PageDelegate::new(self.id, mtm);
        // SAFETY: Everything is created and used on the main thread, with arguments of the types
        // these methods declare. The scheme is ours, so WebKit accepts a handler for it.
        let view: Retained<PageView> = unsafe {
            let configuration = WKWebViewConfiguration::new(mtm);
            configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            configuration.preferences().setTabFocusesLinks(true);
            if self.muted {
                configuration.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::Audio);
            }
            if let Some(browser) = self.browser {
                configuration.setApplicationNameForUserAgent(Some(&NSString::from_str(browser)));
            }
            if self.files.is_some() {
                configuration.setURLSchemeHandler_forURLScheme(
                    Some(ProtocolObject::from_ref(&*delegate)),
                    &NSString::from_str(PAGE_SCHEME),
                );
            }
            let content = configuration.userContentController();
            if !self.scripts.is_empty() {
                content.addScriptMessageHandler_name(ProtocolObject::from_ref(&*delegate), &NSString::from_str("twilight"));
            }
            for script in self.scripts {
                content.addUserScript(&WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(script),
                    WKUserScriptInjectionTime::AtDocumentStart,
                    true,
                ));
            }
            let view = PageView::alloc(mtm).set_ivars(());
            let view: Retained<PageView> =
                msg_send![super(view), initWithFrame: rect(self.size.0, self.size.1), configuration: &*configuration];
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            view.setAllowsLinkPreview(false);
            view
        };
        if self.muted {
            prefer(&view, sel!(_setPageMuted:), "pageMuted", true);
        }
        let window = window(&view, &delegate);
        let page = Rc::new(Page {
            id: self.id,
            native: Arc::new(NativePage {
                id: self.id,
                view: MainThreadBound::new(view.clone(), mtm),
                lent: AtomicBool::new(false),
            }),
            view,
            _delegate: delegate,
            window,
            role,
            files: self.files,
            tasks: RefCell::default(),
        });
        PAGES.with(|pages| pages.borrow_mut().insert(self.id, page.clone()));
        page
    }
}

impl Page {
    fn load(&self, url: &str) {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
            // SAFETY: A complete request on the main thread.
            unsafe { self.view.loadRequest(&NSURLRequest::requestWithURL(&url)) };
        }
    }
    fn run(&self, script: &str) {
        // SAFETY: No completion handler to match.
        unsafe { self.view.evaluateJavaScript_completionHandler(&NSString::from_str(script), None) };
    }
    /// Runs an expression and passes on what it evaluates to, or the problem.
    fn evaluate(&self, expression: &str, done: impl Fn(Result<Value, String>) + 'static) {
        let block = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit passes live objects or null.
            let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
            done(match (value.and_then(|v| v.downcast_ref::<NSString>()), error) {
                (Some(json), _) => serde_json::from_str(&json.to_string()).map_err(|e| e.to_string()),
                (None, Some(error)) => Err(error.localizedDescription().to_string()),
                (None, None) => Ok(Value::Null),
            });
        });
        let source = NSString::from_str(&format!("JSON.stringify({expression})"));
        // SAFETY: The block takes the arguments WebKit declares.
        unsafe { self.view.evaluateJavaScript_completionHandler(&source, Some(&block)) };
    }
    fn deliver(&self, message: Option<Value>) {
        if let Some(message) = message {
            self.run(&deliver_script(&message));
        }
    }
    fn decide(&self, url: &str, kind: NavigationKind) -> Navigation {
        match &self.role {
            Role::Experience { session, .. } => session.borrow().navigation(url, kind),
            Role::Wallpaper(wallpaper) => wallpaper.session.borrow().navigation(url, kind),
            Role::SignIn { spec, .. } => match blank(url) || (spec.origin_ok)(url) {
                true => Navigation::Allow,
                false if kind.gesture => Navigation::External,
                false => Navigation::Deny,
            },
        }
    }
    fn shows(&self, url: &str) -> bool {
        self.decide(url, NavigationKind::default()) == Navigation::Allow
    }
    fn navigates(&self, action: &WKNavigationAction) -> bool {
        // SAFETY: Plain accessors on a live object.
        let (url, target, gesture, download) = unsafe {
            (
                action.request().URL().map(|url| text_of(&url)).unwrap_or_default(),
                action.targetFrame().map(|frame| frame.isMainFrame()),
                action.navigationType() == WKNavigationType::LinkActivated,
                action.shouldPerformDownload(),
            )
        };
        if download {
            return false;
        }
        let kind = NavigationKind { gesture, new_window: target.is_none() };
        if let Role::SignIn { .. } = self.role {
            // The provider's page embeds its own login frames; only the window's document is ours.
            if target == Some(false) && !gesture {
                return true;
            }
            // Providers open their consent page in a popup; it continues in this window.
            if kind.new_window && self.shows(&url) {
                self.load(&url);
                return false;
            }
        }
        let decision = self.decide(&url, kind);
        if decision == Navigation::External {
            crate::webview_host::open_external_https_url(&url);
        }
        decision == Navigation::Allow
    }
    fn document_started(&self) {
        if let Role::Experience { session, .. } = &self.role {
            session.borrow_mut().document_started();
            let id = self.id;
            on_main_after(EXPERIENCE_HANDSHAKE_TIMEOUT_MS + 100, move || {
                if let Some(page) = page(id)
                    && let Role::Experience { session, .. } = &page.role
                {
                    session.borrow_mut().tick();
                }
            });
        }
    }
    fn committed(&self) {
        // The first document was announced when the page was opened.
        if let Role::Experience { started, .. } = &self.role
            && started.replace(true)
        {
            self.document_started();
        }
    }
    fn finished(&self) {
        if let Role::Wallpaper(wallpaper) = &self.role {
            wallpaper.loaded.set(true);
            self.run(&wallpaper.session.borrow().script());
            let _ = wallpaper.events.send(WallpaperWebViewEvent::Ready);
            self.capture_if_needed();
        }
    }
    fn failed(&self, error: &NSError) {
        // Cancelled by a newer load, or refused by the policy above.
        const CANCELLED: isize = -999;
        const INTERRUPTED_BY_POLICY: isize = 102;
        let own = error.domain().to_string() == "WebKitErrorDomain";
        if error.code() == CANCELLED || (own && error.code() == INTERRUPTED_BY_POLICY) {
            return;
        }
        let problem = error.localizedDescription().to_string();
        match &self.role {
            Role::Experience { session, .. } => session.borrow().error(problem),
            Role::Wallpaper(wallpaper) => {
                let _ = wallpaper.events.send(WallpaperWebViewEvent::Error(problem));
            }
            Role::SignIn { .. } => tracing::warn!(%problem, "sign-in page did not load"),
        }
    }
    fn crashed(&self) {
        match &self.role {
            Role::Experience { session, .. } => session.borrow().crashed(),
            Role::Wallpaper(wallpaper) => {
                wallpaper.loaded.set(false);
                let _ = wallpaper.events.send(WallpaperWebViewEvent::Error(WallpaperSession::crash_message()));
            }
            Role::SignIn { spec, .. } => self.load(spec.initial_url),
        }
    }
    fn message(&self, source: &str, body: &str) {
        match &self.role {
            Role::Experience { session, .. } => {
                let answer = session.borrow_mut().message(source, body);
                self.deliver(answer);
            }
            Role::Wallpaper(wallpaper) => {
                if wallpaper.session.borrow().is_exit(source, body) {
                    let _ = wallpaper.events.send(WallpaperWebViewEvent::ExitInteraction);
                }
            }
            Role::SignIn { .. } => {}
        }
    }
    /// Reads the file away from the main thread and answers unless WebKit has lost interest.
    fn request(&self, task: &ProtocolObject<dyn WKURLSchemeTask>) {
        // SAFETY: Plain accessors on live objects.
        let request = unsafe { task.request() };
        let (Some(url), Some(files)) = (request.URL(), self.files.clone()) else { return };
        let url = text_of(&url);
        let method = request.HTTPMethod().map(|m| m.to_string()).unwrap_or_else(|| "GET".into());
        let range = request.valueForHTTPHeaderField(&NSString::from_str("Range")).map(|r| r.to_string());
        let (id, ticket) = (self.id, next_id());
        self.tasks.borrow_mut().push((ticket, task.retain()));
        in_background(move || {
            let response = files(&url, &method, range.as_deref());
            on_main(move || {
                if let Some(page) = page(id) {
                    page.answer(ticket, &url, &response);
                }
            });
        });
    }
    fn answer(&self, ticket: u64, url: &str, response: &WallpaperResourceResponse) {
        let task = {
            let mut tasks = self.tasks.borrow_mut();
            let Some(at) = tasks.iter().position(|(waiting, _)| *waiting == ticket) else { return };
            tasks.swap_remove(at).1
        };
        let (names, values): (Vec<_>, Vec<_>) = response
            .headers
            .iter()
            .filter(|(name, value)| !name.contains(['\r', '\n']) && !value.contains(['\r', '\n']))
            .map(|(name, value)| (NSString::from_str(name), NSString::from_str(value)))
            .unzip();
        let headers = NSDictionary::from_slices(
            &names.iter().map(|v| &**v).collect::<Vec<_>>(),
            &values.iter().map(|v| &**v).collect::<Vec<_>>(),
        );
        let head = NSURL::URLWithString(&NSString::from_str(url)).and_then(|url| {
            NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                NSHTTPURLResponse::alloc(),
                &url,
                response.status as isize,
                Some(&NSString::from_str("HTTP/1.1")),
                Some(&headers),
            )
        });
        // SAFETY: The task was not stopped, and gets one response, its data and one end, in order.
        unsafe {
            match head {
                Some(head) => {
                    task.didReceiveResponse(&head);
                    task.didReceiveData(&NSData::with_bytes(&response.body));
                    task.didFinish();
                }
                None => task.didFailWithError(&NSError::errorWithDomain_code_userInfo(
                    &NSString::from_str("Twilight"),
                    1,
                    None,
                )),
            }
        }
    }

    fn experience_command(&self, command: WebViewHostCommand) {
        let Role::Experience { session, .. } = &self.role else { return };
        match command {
            // The interface places and focuses the view itself.
            WebViewHostCommand::Place(_) | WebViewHostCommand::Focus | WebViewHostCommand::SetTitle(_) => {}
            WebViewHostCommand::FocusFromTab { backward } => self.run(&format!(
                "(()=>{{const all=[...document.querySelectorAll('a[href],button,input,select,textarea,[tabindex],[contenteditable]')]\
                 .filter(e=>!e.disabled&&e.tabIndex>=0&&e.getClientRects().length);all.at({})?.focus();}})()",
                if backward { -1 } else { 0 }
            )),
            WebViewHostCommand::PushEvent { event, value } => {
                let message = session.borrow().event(&event, value);
                self.deliver(message);
            }
            WebViewHostCommand::ReplyRpc { document, id, value, error } => {
                let message = session.borrow_mut().reply(document, id, value, error);
                self.deliver(message);
            }
            WebViewHostCommand::Reload => {
                session.borrow_mut().connected = false;
                // SAFETY: Plain calls on the main thread.
                match unsafe { self.view.URL() } {
                    Some(_) => drop(unsafe { self.view.reload() }),
                    None => {
                        let entry = session.borrow().entry_url.clone();
                        self.load(&entry);
                    }
                }
            }
            #[cfg(feature = "visual-tests")]
            WebViewHostCommand::EvaluateForTest { script, reply } => {
                self.evaluate(&script, move |result| drop(reply.send(result)));
            }
            #[cfg(feature = "visual-tests")]
            WebViewHostCommand::CaptureForTest { reply } => {
                let _ = reply.send(Err("pages are part of the window picture on macOS".into()));
            }
            WebViewHostCommand::Close => {}
        }
    }

    fn wallpaper_command(&self, command: WallpaperWebViewCommand) {
        let Role::Wallpaper(wallpaper) = &self.role else { return };
        let changed = wallpaper.session.borrow_mut().apply(&command);
        if changed && wallpaper.loaded.get() {
            self.run(&wallpaper.session.borrow().script());
        }
        match command {
            WallpaperWebViewCommand::Navigate(url) => {
                let address = wallpaper.session.borrow().address(&url);
                if let Some(url) = address {
                    wallpaper.loaded.set(false);
                    self.load(&url);
                }
            }
            WallpaperWebViewCommand::SetBounds { width, height, .. } => {
                let scene = wallpaper.session.borrow().scene();
                wallpaper.size.set(resolve_wallpaper_offscreen_size(width, height, scene, wallpaper.size.get()));
            }
            WallpaperWebViewCommand::SetVisible(visible) => wallpaper.visible.set(visible),
            WallpaperWebViewCommand::Inspect => {
                let events = wallpaper.events.clone();
                self.evaluate(INSPECT_SCRIPT, move |result| {
                    if let Ok(value) = result {
                        let _ = events.send(WallpaperWebViewEvent::Observed(value));
                    }
                });
            }
            #[cfg(debug_assertions)]
            WallpaperWebViewCommand::ClickElement(id) => {
                self.run(&format!("document.getElementById({})?.click()", Value::from(id)));
            }
            _ => {}
        }
        wallpaper.wait.set(wallpaper.interval);
        self.capture_if_needed();
    }
    /// Starts the picture loop unless it runs already. It ends by itself when nothing shows it.
    fn capture_if_needed(&self) {
        if let Role::Wallpaper(wallpaper) = &self.role
            && !wallpaper.capturing.replace(true)
        {
            self.capture();
        }
    }
    fn capture(&self) {
        let Role::Wallpaper(wallpaper) = &self.role else { return };
        let wanted = wallpaper.loaded.get()
            && wallpaper.visible.get()
            && !self.native.lent()
            && !wallpaper.session.borrow().interactive;
        let (true, Some(window)) = (wanted, &self.window) else {
            wallpaper.capturing.set(false);
            return;
        };
        let (width, height) = wallpaper.size.get();
        self.stage(window, rect(width, height));
        let (id, frames, last) = (self.id, wallpaper.frames.clone(), wallpaper.last.clone());
        let done = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
            // SAFETY: WebKit passes a live image or null; a null rectangle asks for all of it.
            let picture = unsafe {
                image.as_ref().and_then(|i| i.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None))
            };
            let Some(picture) = picture else {
                on_main_after(MAX_IDLE_CAPTURE_MS, move || next_capture(id, false));
                return;
            };
            let picture: CFRetained<CGImage> = picture.into();
            let (frames, last) = (frames.clone(), last.clone());
            in_background(move || {
                let changed = pixels(&picture, width as usize, height as usize).is_some_and(|frame| {
                    let mut last = last.lock();
                    let same = last.as_ref().is_some_and(|l| (l.width, l.height) == (frame.width, frame.height) && l.bgra == frame.bgra);
                    if !same {
                        *last = Some(frame.clone());
                        *frames.lock() = Some(frame);
                    }
                    !same
                });
                on_main(move || next_capture(id, changed));
            });
        });
        // SAFETY: A complete configuration on the main thread, and a block of the declared type.
        unsafe {
            let configuration = WKSnapshotConfiguration::new(self.view.mtm());
            configuration.setAfterScreenUpdates(false);
            // The picture gets the pixels asked for, whatever the density of the display.
            let points = f64::from(width) / window.backingScaleFactor().max(1.);
            configuration.setSnapshotWidth(Some(&NSNumber::new_f64(points)));
            self.view.takeSnapshotWithConfiguration_completionHandler(Some(&configuration), &done);
        }
    }
    /// Puts the page in its own window, where it keeps running without being seen.
    fn stage(&self, window: &NSWindow, frame: NSRect) {
        let Some(content) = window.contentView() else { return };
        // SAFETY: Both views are live and belong to the main thread.
        let staged = unsafe { self.view.superview() }.is_some_and(|parent| parent == content);
        if !staged {
            content.addSubview(&self.view);
        }
        if self.view.frame().size != frame.size {
            window.setContentSize(frame.size);
            self.view.setFrame(frame);
        }
    }
    fn ask_cookies(&self) {
        let Role::SignIn { events, .. } = &self.role else { return };
        let events = events.clone();
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            // SAFETY: WebKit passes a live array.
            let rows = unsafe { cookies.as_ref() }
                .iter()
                .map(|c| (c.name().to_string(), c.domain().to_string(), c.value().to_string()))
                .collect();
            let _ = events.send(SignInEvent::Cookies(rows));
        });
        // SAFETY: A block of the declared type, on the main thread.
        unsafe { self.view.configuration().websiteDataStore().httpCookieStore().getAllCookies(&block) };
    }
}
fn next_capture(id: u64, changed: bool) {
    let Some(page) = page(id) else { return };
    let Role::Wallpaper(wallpaper) = &page.role else { return };
    // A still page is asked less and less often.
    let wait = if changed { wallpaper.interval } else { (wallpaper.wait.get() * 2).min(MAX_IDLE_CAPTURE_MS) };
    wallpaper.wait.set(wait);
    on_main_after(wait, move || {
        if let Some(page) = self::page(id) {
            page.capture();
        }
    });
}
fn pixels(picture: &CGImage, width: usize, height: usize) -> Option<PageFrame> {
    let mut bgra = vec![0u8; width * height * 4];
    // SAFETY: The buffer has exactly the described size and outlives the context.
    unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let context = CGBitmapContextCreate(
            bgra.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
        )?;
        CGContext::draw_image(Some(&context), rect(width as i32, height as i32), Some(picture));
    }
    Some(PageFrame { width: width as u32, height: height as u32, bgra: bgra.into() })
}

/// Forwards commands to the main thread until the owner closes the page or goes away.
fn forward<C: Send + 'static>(
    name: &str,
    id: u64,
    commands: Receiver<C>,
    is_close: fn(&C) -> bool,
    run: fn(&Page, C),
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name(name.into()).spawn(move || {
        while let Ok(command) = commands.recv() {
            if is_close(&command) {
                break;
            }
            on_main(move || {
                if let Some(page) = page(id) {
                    run(&page, command);
                }
            });
        }
        on_main(move || close(id));
    })
}
fn close(id: u64) {
    let Some(page) = PAGES.with(|pages| pages.borrow_mut().remove(&id)) else { return };
    page.tasks.borrow_mut().clear();
    // SAFETY: Plain calls on the main thread.
    unsafe {
        page.view.stopLoading();
        page.view.setNavigationDelegate(None);
        page.view.setUIDelegate(None);
        page.view.configuration().userContentController().removeScriptMessageHandlerForName(&NSString::from_str("twilight"));
        // The interface may hold the view a little longer; nothing in it should keep running.
        page.view.loadHTMLString_baseURL(&NSString::from_str(""), None);
    }
    if let Some(window) = &page.window {
        window.setDelegate(None);
        window.close();
    }
    match &page.role {
        Role::Experience { session, .. } => session.borrow().closed(),
        Role::Wallpaper(wallpaper) => drop(wallpaper.events.send(WallpaperWebViewEvent::Closed)),
        Role::SignIn { .. } => {}
    }
}

pub(crate) fn experience(spec: IsolatedWebViewSpec) -> Win32Result<IsolatedWebViewHandle> {
    let mtm = main_thread()?;
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let session = ExperienceSession::new(&spec, event_tx)?;
    let id = next_id();
    let join = forward(
        &format!("TwilightExperience-{}", spec.plugin_id),
        id,
        cmd_rx,
        |command| matches!(command, WebViewHostCommand::Close),
        Page::experience_command,
    )?;
    let mut scripts = session.scripts().to_vec();
    scripts.push(LEAVE_SCRIPT.into());
    let (entry, files) = (session.entry_url.clone(), session.files());
    let page = NewPage {
        id,
        size: (spec.width, spec.height),
        scripts: &scripts,
        files: Some(Arc::new(move |url, method, _range| files.resource(url, method))),
        muted: false,
        browser: None,
    }
    .open(mtm, Role::Experience { session: RefCell::new(session), started: Cell::new(false) }, |_, _| None);
    page.document_started();
    page.load(&entry);
    Ok(IsolatedWebViewHandle {
        cmd_tx,
        event_rx,
        page: page.native.clone(),
        shutdown: Arc::new(AtomicBool::new(false)),
        join: Some(join),
    })
}

pub(crate) fn wallpaper(spec: WallpaperWebViewSpec) -> Win32Result<WallpaperWebViewHandle> {
    let mtm = main_thread()?;
    let session = WallpaperSession::new(&spec)?;
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
    let (event_tx, event_rx) = crossbeam_channel::unbounded();
    let id = next_id();
    let join = forward(
        "TwilightWallpaperWebView",
        id,
        cmd_rx,
        |command| matches!(command, WallpaperWebViewCommand::Close),
        Page::wallpaper_command,
    )?;
    let size = resolve_wallpaper_offscreen_size(spec.width, spec.height, spec.policy.kind_scene, (1280, 720));
    let frames = Arc::new(parking_lot::Mutex::new(None));
    let interval = spec.capture_interval_ms.clamp(16, 250);
    let (address, files) = (session.address(&spec.url), session.files());
    let role = Role::Wallpaper(Wallpaper {
        session: RefCell::new(session),
        events: event_tx,
        frames: frames.clone(),
        last: Arc::default(),
        size: Cell::new(size),
        interval,
        wait: Cell::new(interval),
        loaded: Cell::new(false),
        visible: Cell::new(true),
        capturing: Cell::new(false),
    });
    let page = NewPage {
        id,
        size,
        scripts: &[CHANNEL_SCRIPT.into()],
        files: files.is_some().then(|| -> Files {
            Arc::new(move |url, method, range| wallpaper_resource(files.as_ref(), url, method, range))
        }),
        muted: spec.policy.muted,
        browser: None,
    }
    .open(mtm, role, |view, _| {
        let window = backstage(mtm, size);
        // WebKit suspends a page whose window nobody can see, which here is always the case.
        prefer(view, sel!(_setWindowOcclusionDetectionEnabled:), "windowOcclusionDetectionEnabled", false);
        if let Some(content) = window.contentView() {
            content.addSubview(view);
        }
        window.orderBack(None);
        Some(window)
    });
    if let Some(url) = address {
        page.load(&url);
    }
    Ok(WallpaperWebViewHandle {
        cmd_tx,
        event_rx,
        frames,
        page: page.native.clone(),
        shutdown: Arc::new(AtomicBool::new(false)),
        join: Some(join),
    })
}
/// A borderless window beyond every screen, for a page that is only ever seen as a picture.
fn backstage(mtm: MainThreadMarker, (width, height): (i32, i32)) -> Retained<NSWindow> {
    let frame = NSRect::new(NSPoint::new(-32000., -32000.), rect(width, height).size);
    // SAFETY: A new window on the main thread, owned by its `Retained` alone.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setIgnoresMouseEvents(true);
    window.setExcludedFromWindowsMenu(true);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::CanJoinAllSpaces,
    );
    window
}

pub(crate) fn sign_in(
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    spec: &SignInSpec,
    _fixture: Option<(&str, &str, &str)>,
) -> Result<String, String> {
    use tokio::sync::oneshot::error::TryRecvError;
    struct Window(u64);
    impl Drop for Window {
        fn drop(&mut self) {
            let id = self.0;
            on_main(move || close(id));
        }
    }
    if !matches!(cancel.try_recv(), Err(TryRecvError::Empty)) {
        return Err(spec.cancel_msg.into());
    }
    let (events, answers) = crossbeam_channel::unbounded();
    let window = Window(next_id());
    let (id, copy) = (window.0, *spec);
    on_main(move || open_sign_in(id, copy, events));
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
            on_main(move || {
                if let Some(page) = page(id) {
                    page.ask_cookies();
                }
            });
        }
        match answers.recv_timeout(Duration::from_millis(50)) {
            Ok(SignInEvent::Cookies(rows)) => {
                asked = false;
                let rows = rows.into_iter().filter(|(name, ..)| spec.cookie_names.contains(&name.as_str())).collect();
                if let Some(session) = (spec.extract)(rows) {
                    return Ok(session);
                }
            }
            Ok(SignInEvent::Closed) | Err(RecvTimeoutError::Disconnected) => return Err(spec.cancel_msg.into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
fn open_sign_in(id: u64, spec: SignInSpec, events: Sender<SignInEvent>) {
    // Dropping `events` tells the waiting side that there will be no window.
    let Ok(mtm) = main_thread() else { return };
    let size = (920, 680);
    let page = NewPage {
        id,
        size,
        scripts: &[],
        files: None,
        muted: false,
        browser: Some("Version/17.6 Safari/605.1.15"),
    }
    .open(mtm, Role::SignIn { spec, events }, |view, delegate| {
        // SAFETY: A new window on the main thread, owned by its `Retained` alone.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(size.0, size.1),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(&NSString::from_str(spec.title));
        window.setDelegate(Some(ProtocolObject::from_ref(delegate)));
        let content: &NSView = view;
        window.setContentView(Some(content));
        window.center();
        Some(window)
    });
    page.load(spec.initial_url);
    if let Some(window) = &page.window {
        window.makeKeyAndOrderFront(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_editing_shortcuts_are_taken_from_the_interface() {
        let command = NSEventModifierFlags::Command;
        assert_eq!(edit_action("c", command), Some(sel!(copy:)));
        assert_eq!(edit_action("z", command | NSEventModifierFlags::Shift), Some(sel!(redo:)));
        assert_eq!(edit_action("c", command | NSEventModifierFlags::Option), None);
        assert_eq!(edit_action("q", command), None);
        assert_eq!(edit_action("c", NSEventModifierFlags::empty()), None);
    }

    #[test]
    fn a_picture_becomes_tightly_packed_bgra() {
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
        let mut red = vec![0u8, 0, 255, 255].repeat(4);
        // SAFETY: Two by two pixels, which the buffer holds.
        let picture = unsafe {
            let info = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
            let context = CGBitmapContextCreate(red.as_mut_ptr().cast(), 2, 2, 8, 8, Some(&space), info).unwrap();
            objc2_core_graphics::CGBitmapContextCreateImage(Some(&context)).unwrap()
        };
        let frame = pixels(&picture, 4, 2).unwrap();
        assert_eq!((frame.width, frame.height, frame.bgra.len()), (4, 2, 32));
        assert!(frame.bgra.chunks(4).all(|p| p == [0, 0, 255, 255]));
    }
}
