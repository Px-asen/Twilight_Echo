//! A mounted account page owns just one sign-in attempt. Dropping a page, switching
//! providers and navigating back release its requests, QR polling and sensitive drafts.
mod backend;
mod motion;
mod success_ink;
#[cfg(feature="visual-tests")] pub(crate) use motion::CaptureTime;
mod sky;
#[cfg(test)]
mod tests;
mod view;
use backend::{Card, Progress, Provider, Qr, Scan, Session};
use gpui::{Context, Task, prelude::*};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use twilight_core::TwilightRuntime;

#[derive(Clone, Debug)]
pub enum Signal {
    Chrome,
    SignedIn(String),
    Configure(String),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Loading,
    List,
    Server,
    Notice,
    Generating,
    Ready,
    Scanned,
    Expired,
    Official,
    Profile,
    Success,
    Error,
}
impl Stage {
    fn key(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::List => "list",
            Self::Server => "server",
            Self::Notice => "notice",
            Self::Generating => "generating",
            Self::Ready => "ready",
            Self::Scanned => "scanned",
            Self::Expired => "expired",
            Self::Official => "official",
            Self::Profile => "profile",
            Self::Success => "success",
            Self::Error => "error",
        }
    }
}
pub struct Accounts {
    rt: Option<Arc<TwilightRuntime>>,
    signal: Arc<dyn Fn(Signal) + Send + Sync>,
    active: bool,
    force_profile: bool,
    signed_state_changed: bool,
    opened_epoch: u64,
    cards: Vec<Card>,
    selected: Option<String>,
    stage: Stage,
    revision: u64,
    job: Option<Task<()>>,
    watch: Option<Task<()>>,
    sky: Option<sky::Sky>,
    motion: motion::Styles,
    pub(crate) motion_tier:u32,
    notice_focus: Option<[gpui::FocusHandle; 2]>,
    visibility: Option<gpui::Subscription>,
    visible: bool,
    polling: bool,
    discovery_cancel: Arc<AtomicBool>,
    refresh: Option<Task<()>>,
    fields: [String; 3],
    busy: bool,
    error: String,
    confirmed: bool,
    accepted: bool,
    ncm_web_unavailable: bool,
    qr: Option<Qr>,
    copied: bool,
    title_badge: Option<(String, Option<String>)>,
    title_provider: Option<String>,
    title_epoch: Option<u64>,
    verified_ncm_login: Option<(u64, bool)>,
    registered_provider_ids: Vec<String>,
    title_job: Option<Task<()>>,
}
impl Accounts {
    pub fn new(
        rt: Option<Arc<TwilightRuntime>>,
        signal: Arc<dyn Fn(Signal) + Send + Sync>,
    ) -> Self {
        if let Some(runtime) = &rt
            && twilight_win32::provider_sign_in::available()
            && !runtime.qishui_auth().has_qqmusic_official_sign_in()
        {
            runtime.set_qqmusic_official_sign_in(Some(
                twilight_win32::provider_sign_in::open_qqmusic,
            ));
        }
        Self {
            rt,
            signal,
            active: false,
            force_profile: false,
            signed_state_changed: false,
            opened_epoch: 0,
            cards: vec![],
            selected: None,
            stage: Stage::List,
            revision: 0,
            job: None,
            watch: None,
            sky: None,
            motion: Default::default(),
            motion_tier:280,
            notice_focus: None,
            visibility: None,
            visible: true,
            polling: false,
            discovery_cancel: Arc::default(),
            refresh: None,
            fields: Default::default(),
            busy: false,
            error: String::new(),
            confirmed: false,
            accepted: false,
            ncm_web_unavailable: false,
            qr: None,
            copied: false,
            title_badge: None,
            title_provider: None,
            title_epoch: None,
            verified_ncm_login: None,
            registered_provider_ids: Vec::new(),
            title_job: None,
        }
    }
    pub fn account_button_hint(&self) -> String {
        use twilight_core::i18n::{translate, translate_with};
        let locale = self.rt.as_ref().map(|r| r.app().resolved_locale()).unwrap_or_default();
        if let Some((name, _)) = &self.title_badge {
            return if name.is_empty() { translate(locale, "titlebar.profile.details") } else { name.clone() };
        }
        match &self.title_provider {
            Some(name) => translate_with(locale, "titlebar.login.with", &[("name", name.as_str().into())].into()),
            None => translate(locale, "titlebar.login.default"),
        }
    }
    pub(crate) fn resolved_search_provider_is_ncm(&self, preferred:&str) -> bool {
        self.registered_provider_ids.iter().find(|id|id.as_str()==preferred)
            .or_else(||self.registered_provider_ids.first()).is_none_or(|id|id=="ncm")
    }
    pub(crate) fn ncm_logged_in(&self) -> bool {
        self.rt.as_ref().is_some_and(|rt| self.verified_ncm_login == Some((rt.plugin_manager().provider_epoch(),true)))
    }
    /// The shell only receives a drawable image from the artwork broker, not a remote avatar URL.
    pub fn account_badge(&self) -> Option<(String, Option<String>)> {
        let (_, origin) = self.title_badge.as_ref()?;
        let image = origin.as_ref().and_then(|s| {
            if s.starts_with("data:image/") {
                Some(s.clone())
            } else {
                self.rt
                    .as_ref()?
                    .artwork()
                    .observe(s, twilight_core::ArtworkSize::Row)
                    .map(|v| v.to_string())
            }
        });
        Some((self.account_button_hint(), image))
    }
    fn badge(s: &Session) -> Option<(String, Option<String>)> {
        let p = s.profile.as_ref().filter(|_| s.logged_in)?;
        Some((p.name.clone(), p.avatar.clone()))
    }
    /// The independent shell tick is cheap: only a changed plugin/account epoch requests an
    /// active NetEase session. Inspecting the title does not wake unrelated providers.
    pub fn probe_title(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.rt.clone() else {
            return;
        };
        let epoch = r.plugin_manager().provider_epoch();
        if self.active || self.title_epoch == Some(epoch) {
            return;
        }
        self.title_epoch = Some(epoch);
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let providers = r
                .plugin_manager()
                .list_providers_in_registration_order()
                .await;
            let ncm = providers
                .iter()
                .find(|p| p.id == "ncm" && backend::login_capable(p));
            let name = ncm
                .or_else(|| providers.iter().find(|p| backend::login_capable(p)))
                .map(|p| p.name.clone());
            let session = if let Some(p) = ncm { backend::session(&r,p).await.map(Some) } else { Ok(None) };
            let signed = ncm.is_some_and(|p|p.plugin_id == twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID)
                && session.as_ref().is_ok_and(|s|s.as_ref().is_some_and(|v|v.logged_in));
            (name, session.map(|s|s.as_ref().and_then(Self::badge)), signed, providers.into_iter().map(|p|p.id).collect::<Vec<_>>())
        });
        self.title_job = Some(cx.spawn(async move |this, cx| {
            if let Ok((name, badge, signed, ids)) = task.await {
                let _ = this.update(cx, |s, cx| {
                    if !s.active
                        && s.title_epoch == Some(epoch)
                        && s.rt
                            .as_ref()
                            .is_some_and(|r| r.plugin_manager().provider_epoch() == epoch)
                    {
                        let badge = badge.unwrap_or_else(|_| s.title_badge.clone());
                        if s.title_provider != name || s.title_badge != badge || s.verified_ncm_login != Some((epoch,signed)) || s.registered_provider_ids!=ids {
                            s.registered_provider_ids=ids;
                            s.verified_ncm_login=Some((epoch,signed));
                            s.title_provider = name;
                            s.title_badge = badge;
                            (s.signal)(Signal::Chrome);
                            cx.notify();
                        }
                    }
                });
            }
        }));
    }
    pub(super) fn listening_sync_status(&self) -> Option<twilight_core::hub::ListeningSyncLiveStatus> {
        self.rt.as_ref().map(|r| r.ncm_listening_sync_status())
    }
    pub fn observed(&self) -> Value {
        let sync = self.listening_sync_status();
        json!({"page":self.stage.key(),"provider":self.selected,"providers":self.cards.iter().map(|c|&c.provider.id).collect::<Vec<_>>(),
        "connected":self.card().is_some_and(|c|c.state.as_ref().is_ok_and(|s|s.logged_in)),
        "busy":self.busy,"confirmLogout":self.confirmed,"copied":self.copied,"hasError":!self.error.is_empty(),
        "ncmListeningSync": sync.map(|s| json!({
            "enabled": s.enabled,
            "available": s.available,
            "lastSubmittedTitle": s.last_submitted_title,
            "lastSubmittedSeconds": s.last_submitted_seconds,
            "lastError": s.last_error,
        }))})
    }
    /// The shell must discard account-scoped collections when the overlay closes,
    /// including logout and backing out of a completed login before its celebration ends.
    pub fn auth_changed(&self) -> bool {
        self.signed_state_changed
            || (self.active
                && self
                    .rt
                    .as_ref()
                    .is_some_and(|r| r.plugin_manager().provider_epoch() != self.opened_epoch))
    }
    pub fn can_back(&self) -> bool {
        self.active && self.selected.is_some()
    }
    fn card(&self) -> Option<&Card> {
        self.cards
            .iter()
            .find(|c| Some(&c.provider.id) == self.selected.as_ref())
    }
    fn provider(&self) -> Option<Provider> {
        let mut p = self.card()?.provider.clone();
        // Keep the registration intact. Retry, QR refresh and the view use this same projection.
        if self.ncm_web_unavailable && backend::ncm_qr_available(&p)
            && let Some(actions) = p.ui.as_mut().and_then(|ui| ui.login_extra_actions.as_mut())
        {
            actions.retain(|a| a.method != "openOfficialLogin");
        }
        Some(p)
    }
    fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.job = None;
        self.polling = false;
        self.busy = false;
    }
    fn reset_account(&mut self) {
        self.invalidate();
        self.selected = None;
        self.fields = Default::default();
        self.qr = None;
        self.error.clear();
        self.confirmed = false;
        self.accepted = false;
        self.notice_focus = None;
        self.copied = false;
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        self.active = false;
        self.watch = None;
        self.refresh = None;
        self.visibility = None;
        self.discovery_cancel.store(true, Ordering::Release);
        self.reset_account();
        self.cards.clear();
        cx.notify();
    }
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.can_back() {
            return false;
        }
        self.reset_account();
        self.stage = Stage::List;
        (self.signal)(Signal::Chrome);
        cx.notify();
        true
    }
    /// Title bar follows the original preference: NetEase first, then the first enabled login provider.
    pub fn enter_title(&mut self, cx: &mut Context<Self>) {
        self.enter(Some("ncm".into()), false, cx);
    }
    pub fn enter(
        &mut self,
        initial_provider: Option<String>,
        force_profile: bool,
        cx: &mut Context<Self>,
    ) {
        let changed = self.active && self.auth_changed();
        self.leave(cx);
        self.signed_state_changed = changed;
        self.opened_epoch = self
            .rt
            .as_ref()
            .map_or(0, |r| r.plugin_manager().provider_epoch());
        self.active = true;
        self.title_job = None;
        self.title_epoch = None;
        self.force_profile = force_profile;
        self.stage = Stage::Loading;
        self.discovery_cancel = Arc::default();
        self.load(initial_provider, force_profile, false, cx);
        cx.notify();
    }
    fn load(
        &mut self,
        initial: Option<String>,
        force: bool,
        recover: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.rt.clone() else {
            self.error("无法连接播放器运行时".into(), cx);
            return;
        };
        let f = self.discovery_cancel.clone();
        let (send, mut answers) = tokio::sync::mpsc::unbounded_channel();
        let pending = gpui_tokio::Tokio::spawn(
            cx,
            backend::discover_with(rt.clone(), f.clone(), move |p| {
                let _ = send.send(p);
            }),
        );
        let revision = self.revision;
        self.refresh = Some(cx.spawn(async move |this, cx| {
            while let Some(answer) = answers.recv().await {
                let _ = this.update(cx, |s, cx| {
                    if s.active && !f.load(Ordering::Acquire) {
                        s.show_answer(answer, initial.as_deref(), force || recover, cx);
                    }
                });
            }
            let result = pending.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if !s.active || f.load(Ordering::Acquire) {
                    return;
                }
                match result {
                    Err(e) => {
                        if s.selected.is_none() || s.stage == Stage::Loading {
                            s.error(e, cx);
                        }
                    }
                    Ok(cards) => {
                        let old = s.title_badge.clone();
                        let name = cards
                            .iter()
                            .find(|c| c.provider.id == "ncm")
                            .or_else(|| cards.first())
                            .map(|c| c.provider.name.clone());
                        let changed = name != s.title_provider;
                        s.title_provider = name;
                        match cards.iter().find(|c| c.provider.id == "ncm") {
                            None => s.title_badge = None,
                            Some(c) => {
                                if let Ok(login) = &c.state {
                                    s.title_badge = Self::badge(login);
                                }
                            }
                        }
                        if changed || old != s.title_badge {
                            (s.signal)(Signal::Chrome);
                        }
                        s.merge_cards(cards);
                        if s.selected.is_some() && s.card().is_none() {
                            s.reset_account();
                            s.stage = Stage::List;
                        }
                        if s.selected.is_none() {
                            s.stage = Stage::List;
                            let login = s
                                .cards
                                .iter()
                                .find(|c| c.state.as_ref().is_ok_and(|s| s.logged_in))
                                .map(|c| c.provider.id.clone());
                            let first = s.cards.first().map(|c| c.provider.id.clone());
                            let pick = if revision != s.revision {
                                None
                            } else if let Some(id) = initial {
                                if s.cards.iter().any(|c| c.provider.id == id) {
                                    Some(id)
                                } else {
                                    login.filter(|_| force).or(first)
                                }
                            } else if recover {
                                login.filter(|_| force).or(first)
                            } else {
                                login.filter(|_| force)
                            };
                            if let Some(id) = pick {
                                s.select(&id, cx);
                            }
                        }
                        if s.watch.is_none() {
                            s.watch_sources(rt, cx);
                        }
                        cx.notify();
                    }
                }
            });
        }));
    }
    /// Keeps what a provider already answered, including a sign-in made since then.
    fn merge_cards(&mut self, cards: Vec<Card>) {
        let known = std::mem::take(&mut self.cards);
        self.cards = cards
            .into_iter()
            .map(|c| {
                known
                    .iter()
                    .find(|k| !k.checking && k.provider == c.provider)
                    .cloned()
                    .unwrap_or(c)
            })
            .collect();
    }
    /// Leaves the loading page as soon as the source it waits for has answered.
    fn show_answer(
        &mut self,
        answer: Progress,
        initial: Option<&str>,
        needs_all: bool,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Progress::Found(cards) => self.merge_cards(cards),
            Progress::Checked(card) => {
                if let Some(c) = self.cards.iter_mut().find(|c| c.provider == card.provider) {
                    *c = card;
                }
            }
        }
        if self.stage == Stage::Loading {
            let wanted = self.selected.clone().or_else(|| initial.map(str::to_owned));
            match wanted {
                Some(id) => {
                    if self.cards.iter().any(|c| c.provider.id == id && !c.checking) {
                        self.select(&id, cx);
                    }
                }
                None if !needs_all && !self.cards.is_empty() => self.stage = Stage::List,
                None => {}
            }
        }
        cx.notify();
    }
    fn watch_sources(&mut self, r: Arc<TwilightRuntime>, cx: &mut Context<Self>) {
        let mut epoch = r.plugin_manager().provider_epoch();
        self.watch = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let current = r.plugin_manager().provider_epoch();
                if current == epoch {
                    continue;
                }
                epoch = current;
                let r2 = r.clone();
                let Ok(regs) = cx
                    .update(|cx| {
                        gpui_tokio::Tokio::spawn(cx, async move {
                            r2.collection_sources(Arc::default()).await
                        })
                    })
                    .await
                else {
                    continue;
                };
                let Ok((regs, _)) = regs else { continue };
                let regs: Vec<_> = regs.into_iter().filter(backend::login_capable).collect();
                let _ = this.update(cx, |s, cx| {
                    if !s.active || regs.iter().eq(s.cards.iter().map(|c| &c.provider)) {
                        return;
                    }
                    let removed = s.card().is_some_and(|c| {
                        !regs
                            .iter()
                            .any(|p| p.id == c.provider.id && p.plugin_id == c.provider.plugin_id)
                    });
                    if removed {
                        s.reset_account();
                        s.stage = Stage::Loading;
                        (s.signal)(Signal::Chrome);
                    }
                    s.load(None, s.force_profile && removed, removed, cx);
                });
            }
        }));
    }
    fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(c) = self.cards.iter().find(|c| c.provider.id == id).cloned() else {
            return;
        };
        self.reset_account();
        self.selected = Some(id.into());
        if backend::settings_only(&c.provider) {
            (self.signal)(Signal::Configure(c.provider.plugin_id));
        } else if c.checking {
            self.stage = Stage::Loading;
        } else {
            self.stage = match c.state {
                Err(e) => {
                    self.error = e;
                    Stage::Error
                }
                Ok(s) if s.logged_in => Stage::Profile,
                _ if backend::supports(&c.provider, "loginWithServer") => Stage::Server,
                _ => Stage::Notice,
            };
        }
        (self.signal)(Signal::Chrome);
        cx.notify();
    }
    fn error(&mut self, e: String, cx: &mut Context<Self>) {
        self.polling = false;
        self.busy = false;
        self.stage = Stage::Error;
        self.error = e;
        cx.notify();
    }
    /// The current attempt owns both Tokio I/O and UI completion. Replacing this task
    /// aborts the transport of cancellable official actions and invalidates late results.
    fn run<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        future: impl Future<Output = backend::Result<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, backend::Result<T>, &mut Context<Self>) + 'static,
    ) {
        let rev = self.revision;
        let task = gpui_tokio::Tokio::spawn(cx, future);
        self.job = Some(cx.spawn(async move |this, cx| {
            let out = task.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if s.active && s.revision == rev {
                    done(s, out, cx);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
    fn store_session(&mut self, state: Session) {
        if self.selected.as_deref() == Some("ncm") {
            self.title_badge = Self::badge(&state);
            self.title_epoch = self
                .rt
                .as_ref()
                .map(|r| r.plugin_manager().provider_epoch());
            self.verified_ncm_login=self.title_epoch.map(|epoch|(epoch,state.logged_in && self.card().is_some_and(|c|c.provider.plugin_id==twilight_core::twilight_plugins::INTERNAL_NCM_PLUGIN_ID)));
            (self.signal)(Signal::Chrome);
        }
        if let Some(c) = self
            .cards
            .iter_mut()
            .find(|c| Some(&c.provider.id) == self.selected.as_ref())
        {
            if c.state
                .as_ref()
                .is_ok_and(|old| old.logged_in != state.logged_in)
            {
                self.signed_state_changed = true;
            }
            c.state = Ok(state);
        }
    }
    fn success(&mut self, state: Session, cx: &mut Context<Self>) {
        self.signed_state_changed = true;
        self.invalidate();
        self.fields = Default::default();
        self.qr = None;
        self.store_session(state);
        self.stage = Stage::Success;
        self.run(
            cx,
            async {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                Ok(())
            },
            |s, _, _| s.finish(),
        );
    }
    fn finish(&self) {
        if let Some(id) = &self.selected {
            (self.signal)(Signal::SignedIn(id.clone()));
        }
    }
    fn accept(&mut self, cx: &mut Context<Self>) {
        if self.stage != Stage::Notice {
            return;
        }
        self.accepted = true;
        self.start_method(cx);
    }
    fn start_method(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.provider() else {
            return;
        };
        if !self.accepted {
            self.stage = Stage::Notice;
            cx.notify();
            return;
        }
        if let Some(action) = backend::extras(&p).find(|a| a.primary) {
            self.official(&action.method, cx);
        } else {
            self.create_qr(cx);
        }
    }
    fn official(&mut self, method: &str, cx: &mut Context<Self>) {
        let (Some(p), Some(r)) = (self.provider(), self.rt.clone()) else {
            return;
        };
        if !self.accepted
            || self.stage == Stage::Official
            || !backend::extras(&p).any(|a| a.method == method)
        {
            return;
        }
        let can_use_qr = method == "openOfficialLogin" && backend::ncm_qr_available(&p);
        let method = method.to_owned();
        self.invalidate();
        self.error.clear();
        self.qr = None;
        self.busy = true;
        self.stage = Stage::Official;
        self.run(
            cx,
            async move { backend::official(&r, &p, &method).await },
            move |s, v, cx| match v {
                Ok(v) => s.success(v, cx),
                Err(e) if can_use_qr && backend::missing_webview_interface(&e) => {
                    s.ncm_web_unavailable = true;
                    s.create_qr(cx);
                }
                Err(e) => s.error(e, cx),
            },
        );
    }
    fn create_qr(&mut self, cx: &mut Context<Self>) {
        let (Some(p), Some(r)) = (self.provider(), self.rt.clone()) else {
            return;
        };
        self.invalidate();
        self.qr = None;
        self.stage = Stage::Generating;
        self.run(
            cx,
            async move { backend::create_qr(&r, &p).await },
            |s, out, cx| match out {
                Ok(qr) => {
                    if let Some(url) = &qr.auth_url {
                        cx.open_url(url);
                    }
                    s.qr = Some(qr);
                    s.stage = Stage::Ready;
                    s.arm_poll(cx);
                }
                Err(e) => s.error(e, cx),
            },
        );
    }
    fn arm_poll(&mut self, cx: &mut Context<Self>) {
        if !self.visible {return;}
        self.poll_once(Duration::from_secs(5),cx);
    }
    // Headless acceptance uses a single explicit tick instead of enabling periodic
    // polls on hidden windows. Both paths still call & verify the actual package.
    #[cfg(feature="official-provider-tests")]
    pub(crate) fn fixture_tick(&mut self,cx:&mut Context<Self>){self.poll_once(Duration::ZERO,cx);}
    #[cfg(feature="official-provider-tests")]
    pub(crate) fn fixture_poll_pending(&self)->bool{self.polling}
    #[cfg(any(feature="official-provider-tests",feature="visual-tests"))]
    pub(crate) fn fixture_display_error(&self)->&str{&self.error}
    fn poll_once(&mut self,delay:Duration,cx:&mut Context<Self>){
        if self.polling || !matches!(self.stage, Stage::Ready | Stage::Scanned) {
            return;
        }
        let (Some(p), Some(r), Some(q)) = (self.provider(), self.rt.clone(), self.qr.as_ref())
        else {
            return;
        };
        self.polling = true;
        let key = q.key.clone();
        self.run(
            cx,
            async move {
                tokio::time::sleep(delay).await;
                let v = backend::call(&r, &p, "checkQrLogin", &[key.into()]).await?;
                let scan =
                    backend::scan(&v, p.ui.as_ref().and_then(|ui| ui.qr_status_codes.as_ref()))?;
                if scan == Scan::Success {
                    Ok((scan, Some(backend::verify(&r, &p, None).await?)))
                } else {
                    Ok((scan, None))
                }
            },
            |s, out, cx| {
                s.polling = false;
                match out {
                    Ok((_, Some(state))) => s.success(state, cx),
                    Ok((scan, None)) => {
                        s.stage = match scan {
                            Scan::Waiting => Stage::Ready,
                            Scan::Scanned => Stage::Scanned,
                            Scan::Expired => Stage::Expired,
                            _ => s.stage,
                        };
                        s.arm_poll(cx);
                    }
                    Err(e) => s.error(e, cx),
                }
            },
        );
    }
    fn retry(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (Some(p), Some(r)) = (self.provider(), self.rt.clone()) else {
            self.enter(None, self.force_profile, cx);
            return;
        };
        self.invalidate();
        self.busy = true;
        self.error.clear();
        self.run(
            cx,
            async move { backend::session(&r, &p).await },
            |s, out, cx| {
                s.busy = false;
                match out {
                    Ok(v)
                        if v.logged_in
                            && (s.selected.as_deref() != Some("ncm") || v.profile.is_some()) =>
                    {
                        s.success(v, cx)
                    }
                    Ok(v) => {
                        s.store_session(v);
                        if s.provider()
                            .is_some_and(|p| backend::supports(&p, "loginWithServer"))
                        {
                            s.stage = Stage::Server;
                        } else {
                            s.start_method(cx);
                        }
                    }
                    Err(e) => s.error(e, cx),
                }
            },
        );
    }
    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.stage != Stage::Server || self.busy {
            return;
        }
        let (Some(p), Some(r)) = (self.provider(), self.rt.clone()) else {
            return;
        };
        if !backend::server_url_valid(&self.fields[0]) || self.fields[1].trim().is_empty() {
            self.error = "请输入有效的服务器地址和用户名".into();
            cx.notify();
            return;
        }
        let args = [
            self.fields[0].trim().into(),
            self.fields[1].trim().into(),
            std::mem::take(&mut self.fields[2]),
        ];
        self.invalidate();
        self.busy = true;
        self.error.clear();
        self.run(
            cx,
            async move { backend::server(&r, &p, args).await },
            |s, out, cx| {
                s.busy = false;
                match out {
                    Ok(v) => s.success(v, cx),
                    Err(e) => s.error = e,
                }
            },
        );
    }
    fn logout(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.stage != Stage::Profile {
            return;
        }
        if !self.confirmed {
            self.confirmed = true;
            cx.notify();
            return;
        }
        let (Some(p), Some(r)) = (self.provider(), self.rt.clone()) else {
            return;
        };
        self.confirmed = false;
        self.busy = true;
        self.signed_state_changed = true;
        self.run(
            cx,
            async move {
                backend::call(&r, &p, "logout", &[]).await?;
                backend::session(&r, &p).await
            },
            |s, out, cx| {
                s.busy = false;
                match out {
                    Ok(v) => {
                        let id = s.selected.clone().unwrap_or_default();
                        s.store_session(v);
                        s.select(&id, cx);
                    }
                    Err(e) => s.error(e, cx),
                }
            },
        );
    }
}
