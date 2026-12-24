//! M2 Shell Overlay Host state (`NoticeStore`), `CastDeckBridge` sync, `SidebarWidgets` async sync,
//! and interactive `ExperienceFlyout` runtime wiring for `TwilightDesktopApp`.

use super::*;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::time::Instant;
use twilight_core::ActiveAudioZone;
use twilight_core::hub::hub_plugins::OpenedPluginExperience;
use twilight_core::twilight_bridge::{CastDeviceInfo, CastProtocol};
use twilight_core::twilight_plugins::experience::{ExperienceActionEvent, ExperienceLaunch};
use twilight_core::twilight_plugins::types::{TwilightUiContribution, TwilightUiContributionKind};
use twilight_pages::dialogs::{ExperienceFlyoutContent, ExperienceFlyoutState};
use twilight_shell::hub_pages::{ExperienceUiEvent, ZonesAction};
use twilight_shell::player_bar::{CastDeckAction, CastDeckBridge, CastDeckDevice};
use twilight_shell::shell_notices::{
    NoticeHostCallbacks, NoticeHostItem, NoticeHostModel, ShellOverlayHost,
};
use twilight_shell::side_menu::{SidebarWidgetEntry, SidebarWidgetKind, SidebarWidgetsState};
use twilight_ui::overlays::{GlobalNoticeAction, GlobalNoticeBus, GlobalNoticeRequest, ToastKind};

pub const MAX_VISIBLE_NOTICES: usize = 4;
pub const MAX_NOTICE_HISTORY: usize = 50;
pub const MIN_AUTO_DISMISS_MS: u64 = 2_500;
pub const DEFAULT_AUTO_DISMISS_MS: u64 = 7_000;

#[derive(Clone)]
pub enum Event {
    PushNotice(GlobalNoticeRequest),
    DismissNotice(u64),
    HoverNotice(u64, bool),
    FocusNotice(Option<u64>),
    SidebarWidgetsLoaded(Vec<SidebarWidgetEntry>),
    SidebarWidgetAction {
        plugin_id: String,
        widget_id: String,
        event: ExperienceUiEvent,
    },
    SidebarWidgetActionFinished {
        plugin_id: String,
        widget_id: String,
        schema_json: Option<Value>,
        error: Option<String>,
    },
    SidebarWidgetCommandFinished {
        plugin_id: String,
        widget_id: String,
        result: Result<Value, String>,
    },
    ExperienceFlyoutLoaded {
        plugin_id: String,
        button_id: Option<String>,
        experience_id: Option<String>,
        title: String,
        result: Result<ExperienceFlyoutContent, String>,
    },
    ExperienceFlyoutActionFinished {
        plugin_id: String,
        experience_id: String,
        result: Result<(Value, Option<Value>), String>,
    },
    ExperienceFlyoutCommandRefreshed {
        plugin_id: String,
        contribution_id: String,
        result: Result<Value, String>,
    },
}

impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PushNotice(req) => f
                .debug_struct("PushNotice")
                .field("kind", &req.kind)
                .field("message", &req.message)
                .field("dedupe_key", &req.dedupe_key)
                .finish(),
            Self::DismissNotice(id) => f.debug_tuple("DismissNotice").field(id).finish(),
            Self::FocusNotice(id) => f.debug_tuple("FocusNotice").field(id).finish(),
            Self::HoverNotice(id, hovered) => {
                f.debug_tuple("HoverNotice").field(id).field(hovered).finish()
            }
            Self::SidebarWidgetsLoaded(entries) => f
                .debug_tuple("SidebarWidgetsLoaded")
                .field(&entries.len())
                .finish(),
            Self::SidebarWidgetAction {
                plugin_id,
                widget_id,
                ..
            } => f
                .debug_struct("SidebarWidgetAction")
                .field("plugin_id", plugin_id)
                .field("widget_id", widget_id)
                .finish(),
            Self::SidebarWidgetActionFinished {
                plugin_id,
                widget_id,
                error,
                ..
            } => f
                .debug_struct("SidebarWidgetActionFinished")
                .field("plugin_id", plugin_id)
                .field("widget_id", widget_id)
                .field("error", error)
                .finish(),
            Self::SidebarWidgetCommandFinished {
                plugin_id,
                widget_id,
                result,
            } => f
                .debug_struct("SidebarWidgetCommandFinished")
                .field("plugin_id", plugin_id)
                .field("widget_id", widget_id)
                .field("ok", &result.is_ok())
                .finish(),
            Self::ExperienceFlyoutLoaded {
                plugin_id,
                experience_id,
                title,
                result,
                ..
            } => f
                .debug_struct("ExperienceFlyoutLoaded")
                .field("plugin_id", plugin_id)
                .field("experience_id", experience_id)
                .field("title", title)
                .field("ok", &result.is_ok())
                .finish(),
            Self::ExperienceFlyoutActionFinished {
                plugin_id,
                experience_id,
                result,
            } => f
                .debug_struct("ExperienceFlyoutActionFinished")
                .field("plugin_id", plugin_id)
                .field("experience_id", experience_id)
                .field("ok", &result.is_ok())
                .finish(),
            Self::ExperienceFlyoutCommandRefreshed {
                plugin_id,
                contribution_id,
                result,
            } => f
                .debug_struct("ExperienceFlyoutCommandRefreshed")
                .field("plugin_id", plugin_id)
                .field("contribution_id", contribution_id)
                .field("ok", &result.is_ok())
                .finish(),
        }
    }
}

/// Active floating toast item inside [`NoticeStore`].
#[derive(Clone)]
pub(crate) struct ActiveNotice {
    pub id: u64,
    pub kind: ToastKind,
    pub title: Option<gpui::SharedString>,
    pub message: gpui::SharedString,
    pub dedupe_key: Option<String>,
    pub sticky: bool,
    pub remaining_ms: u64,
    pub action: Option<GlobalNoticeAction>,
    pub action_pending: bool,
}

/// Notice history record retained in memory up to [`MAX_NOTICE_HISTORY`] (50).
#[derive(Clone)]
pub(crate) struct NoticeHistoryRecord {
    id:u64,
    action:Option<GlobalNoticeAction>,
    pub kind: ToastKind,
    pub message: String,
    pub has_action: bool,
    pub dedupe_key: Option<String>,
}

/// Deterministic queue/timer/dedupe store mirroring `useAppNoticeStore.ts`.
pub(crate) struct NoticeStore {
    next_id: u64,
    pub active: Vec<ActiveNotice>,
    history: Vec<NoticeHistoryRecord>,
    suppressed_dedupe: HashMap<String, String>,
    pub hovered_id: Option<u64>,
    pub focused_id: Option<u64>,
    pub last_tick: Instant,
    sidebar_widgets_loaded: bool,
}

impl Default for NoticeStore {
    fn default() -> Self {
        Self {
            next_id: 1,
            active: Vec::new(),
            history: Vec::new(),
            suppressed_dedupe: HashMap::new(),
            hovered_id: None,
            focused_id: None,
            last_tick: Instant::now(),
            sidebar_widgets_loaded: false,
        }
    }
}

impl NoticeStore {
    fn append_history(&mut self, record: NoticeHistoryRecord) {
        if let Some(old)=self.history.iter_mut().find(|n|n.id==record.id){*old=record;}else{self.history.insert(0,record);}
        while self.history.len() > MAX_NOTICE_HISTORY {
            let ordinary = self.history.iter().rposition(|n| {
                !n.has_action && matches!(n.kind, ToastKind::Info | ToastKind::Success)
            });
            let idx = ordinary.or_else(|| self.history.iter().rposition(|n| !n.has_action));
            match idx {
                Some(i) => {
                    self.history.remove(i);
                }
                None => break,
            }
        }
    }

    #[cfg(test)]
    pub fn push(&mut self,req:GlobalNoticeRequest,dnd:bool)->u64{self.receive(req,dnd).0}
    fn receive(&mut self, req:GlobalNoticeRequest,do_not_disturb:bool)->(u64,Option<(u64,bool)>){
        let trimmed = req.message.trim().to_string();
        if trimmed.is_empty() {
            return (0,None);
        }
        if let Some(ref key) = req.dedupe_key {
            if !req.fresh && self.suppressed_dedupe.get(key).is_some_and(|m| m == &trimmed) {
                return (0,None);
            }
            self.suppressed_dedupe.remove(key);
        }

        let has_action = req.action.is_some();
        let old=req.dedupe_key.as_ref().and_then(|key|self.history.iter().find(|n|n.dedupe_key.as_ref()==Some(key)));
        let active=req.dedupe_key.as_ref().and_then(|key|self.active.iter().find(|n|n.dedupe_key.as_ref()==Some(key)));
        let existing=old.map(|n|n.id).or_else(||active.map(|n|n.id));
        let id=existing.unwrap_or_else(||{let id=self.next_id;self.next_id=self.next_id.wrapping_add(1).max(1);id});
        let changed=req.fresh||old.map(|n|n.message!=trimmed||n.kind!=req.kind||n.action.as_ref().map(|a|&a.label)!=req.action.as_ref().map(|a|&a.label))
            .or_else(||active.map(|n|n.message.as_ref()!=trimmed||n.kind!=req.kind||n.action.as_ref().map(|a|&a.label)!=req.action.as_ref().map(|a|&a.label))).unwrap_or(true);
        let receipt=(old.is_some()||changed).then_some((id,changed));
        if receipt.is_some(){self.append_history(NoticeHistoryRecord {id, action:req.action.clone(),kind:req.kind,message:trimmed.clone(),has_action,dedupe_key:req.dedupe_key.clone()});}

        if do_not_disturb {
            return (0,receipt);
        }

        let sticky = req
            .sticky
            .unwrap_or_else(|| matches!(req.kind, ToastKind::Warning | ToastKind::Error) || has_action);
        let duration_ms = req
            .duration_ms
            .unwrap_or(DEFAULT_AUTO_DISMISS_MS)
            .max(MIN_AUTO_DISMISS_MS);

        if let Some(ref key) = req.dedupe_key
            && let Some(existing) = self
                .active
                .iter_mut()
                .find(|n| n.dedupe_key.as_deref() == Some(key.as_str()))
        {
            existing.kind = req.kind;
            existing.title = req.title;
            existing.message = trimmed.into();
            existing.sticky = sticky;
            existing.remaining_ms = duration_ms;
            existing.action = req.action;
            existing.action_pending = false;
            return (existing.id,receipt);
        }

        if self.active.len() >= MAX_VISIBLE_NOTICES {
            let removed = self.active.remove(0);
            if self.hovered_id == Some(removed.id) {
                self.hovered_id = None;
            }
            if self.focused_id == Some(removed.id) {
                self.focused_id = None;
            }
        }

        self.active.push(ActiveNotice {
            id,
            kind: req.kind,
            title: req.title,
            message: trimmed.into(),
            dedupe_key: req.dedupe_key,
            sticky,
            remaining_ms: duration_ms,
            action: req.action,
            action_pending: false,
        });
        (id,receipt)
    }

    pub fn dismiss(&mut self, id: u64) -> bool {
        self.dismiss_returning_dedupe_key(id).is_some()
    }

    pub fn dismiss_returning_dedupe_key(&mut self, id: u64) -> Option<Option<String>> {
        let pos = self.active.iter().position(|n| n.id == id)?;
        let removed = self.active.remove(pos);
        if let Some(ref key) = removed.dedupe_key {
            self.suppressed_dedupe
                .insert(key.clone(), removed.message.to_string());
        }
        if self.hovered_id == Some(id) {
            self.hovered_id = None;
        }
        if self.focused_id == Some(id) {
            self.focused_id = None;
        }
        Some(removed.dedupe_key)
    }

    pub fn dismiss_by_dedupe_key(&mut self, key: &str) -> bool {
        self.suppressed_dedupe.remove(key);
        let before = self.active.len();
        self.active
            .retain(|n| n.dedupe_key.as_deref() != Some(key));
        self.active.len() != before
    }

    pub fn clear_active_for_dnd(&mut self) {
        self.active.clear();
        self.hovered_id = None;
        self.focused_id = None;
    }

    pub fn set_hover(&mut self, id: u64, hovered: bool) {
        if hovered {
            self.hovered_id = Some(id);
        } else if self.hovered_id == Some(id) {
            self.hovered_id = None;
        }
    }

    pub fn tick_elapsed(&mut self, dt_ms: u64, history_open: bool) -> bool {
        if history_open || self.active.is_empty() {
            return false;
        }
        let mut expired = false;
        let hovered = self.hovered_id;
        let focused = self.focused_id;
        self.active.retain_mut(|n| {
            if n.sticky || hovered == Some(n.id) || focused == Some(n.id) {
                return true;
            }
            n.remaining_ms = n.remaining_ms.saturating_sub(dt_ms);
            if n.remaining_ms == 0 {
                expired = true;
                false
            } else {
                true
            }
        });
        if expired {
            if let Some(hid) = self.hovered_id
                && !self.active.iter().any(|n| n.id == hid)
            {
                self.hovered_id = None;
            }
            if let Some(fid) = self.focused_id
                && !self.active.iter().any(|n| n.id == fid)
            {
                self.focused_id = None;
            }
        }
        expired
    }

    pub fn to_host_model(&self, hidden: bool, has_player_bar: bool) -> NoticeHostModel {
        NoticeHostModel {
            visible: self
                .active
                .iter()
                .map(|n| NoticeHostItem {
                    id: n.id,
                    kind: n.kind,
                    title: n.title.clone(),
                    message: n.message.clone(),
                    action_label: n.action.as_ref().map(|a| a.label.clone()),
                    action_pending: n.action_pending,
                })
                .collect(),
            hidden,
            has_player_bar,
            hovered_id: self.hovered_id,
            focused_id: self.focused_id,
        }
    }

    pub(super) fn clear_history(&mut self){self.history.clear();}
    #[cfg(any(test, feature = "visual-tests"))]
    pub fn history(&self) -> &[NoticeHistoryRecord] {
        &self.history
    }
}

fn toast_kind_from_plugin(raw: &str) -> ToastKind {
    match raw.trim().to_ascii_lowercase().as_str() {
        "success" => ToastKind::Success,
        "warning" | "warn" => ToastKind::Warning,
        "error" | "danger" => ToastKind::Error,
        _ => ToastKind::Info,
    }
}

fn format_command_output(val: &Value) -> String {
    serde_json::to_string_pretty(val).unwrap_or_else(|_| val.to_string())
}

fn cast_device_from_core(d: &CastDeviceInfo, active_usn: Option<&str>) -> CastDeckDevice {
    CastDeckDevice {
        usn: d.usn.clone(),
        name: d.friendly_name.clone(),
        protocol: match d.protocol {
            CastProtocol::Chromecast => "chromecast".to_string(),
            CastProtocol::Dlna => "dlna".to_string(),
        },
        manufacturer: d.manufacturer.clone(),
        model_name: d.model_name.clone(),
        active: active_usn == Some(d.usn.as_str()),
    }
}

impl TwilightDesktopApp {
    pub(super) fn install_global_notice_bus(&self, cx: &mut Context<Self>) {
        let eq = self.event_queue.clone();
        cx.set_global(GlobalNoticeBus {
            emit: Some(Arc::new(move |req, _app| {
                push_event(
                    &eq,
                    AppEvent::ShellNotices(Event::PushNotice(req)),
                );
            })),
        });
    }

    pub(super) fn push_global_notice(&mut self, req: GlobalNoticeRequest, cx: &mut Context<Self>) {
        let dnd = self.dialogs_host.read(cx).model.do_not_disturb;
        let (toast,accepted)=self.notice_store.receive(req.clone(),dnd);
        if let Some((id,changed))=accepted{self.publish_global_notice_record(id,&req,changed,cx);}
        if toast!=0||accepted.is_some(){cx.notify();}
    }

    pub(super) fn push_center_notice(&mut self, req: GlobalNoticeRequest, cx: &mut Context<Self>) {
        let (_, accepted) = self.notice_store.receive(req.clone(), true);
        if let Some((id, changed)) = accepted {
            self.publish_global_notice_record(id, &req, changed, cx);
            cx.notify();
        }
    }

    pub(super) fn dismiss_runtime_error_notice(&mut self) {
        self.notice_store.dismiss_by_dedupe_key("runtime-error");
    }

    pub(super) fn dismiss_notice(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(dedupe_key) = self.notice_store.dismiss_returning_dedupe_key(id) {
            if dedupe_key.as_deref() == Some("runtime-error") {
                self.runtime_error = None;
            }
            cx.notify();
        }
    }

    pub(super) fn run_global_notice_action(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The same callback remains available from history after a toast times out or is dismissed.
        let action=self.notice_store.history.iter_mut().find(|n|n.id==id).and_then(|n|{n.has_action=false;n.action.take()})
            .or_else(||self.notice_store.active.iter_mut().find(|n|n.id==id&&!n.action_pending).and_then(|n|n.action.take()));
        if let Some(action)=action{
            if let Some(n)=self.notice_store.active.iter_mut().find(|n|n.id==id){n.action=None;n.action_pending=true;}
            (action.on_run)(window,cx);
            self.notice_store.dismiss(id);
            self.complete_global_notice_record(id,cx);
            cx.notify();
        }
    }

    pub(super) fn tick_shell_notices(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt_ms = now
            .saturating_duration_since(self.notice_store.last_tick)
            .as_millis()
            .min(5_000) as u64;
        self.notice_store.last_tick = now;

        let dnd = self.dialogs_host.read(cx).model.do_not_disturb;
        let history_open = self.dialogs_host.read(cx).model.task_center_open;

        if dnd && !self.notice_store.active.is_empty() {
            self.notice_store.clear_active_for_dnd();
            cx.notify();
        }

        if let Some(rt) = self.runtime.clone() {
            let notes = rt.experience_host().drain_notifications();
            for rec in notes {
                let kind_str = rec.notification.kind.clone();
                let mut req = GlobalNoticeRequest::new(
                    toast_kind_from_plugin(&kind_str),
                    rec.notification.message,
                )
                .dedupe_key(format!("plugin-notice:{kind_str}"));
                if let Some(ms) = rec.notification.duration_ms {
                    req = req.duration_ms(ms);
                }
                self.push_global_notice(req,cx);
            }

            if !self.is_tour_mode && !self.notice_store.sidebar_widgets_loaded {
                self.notice_store.sidebar_widgets_loaded = true;
                self.refresh_sidebar_widgets(cx);
            }
        }

        if self.notice_store.tick_elapsed(dt_ms, history_open) {
            cx.notify();
        }

        self.sync_cast_deck_bridge(cx);
    }

    pub(super) fn render_shell_overlay_host(&self, cx: &mut Context<Self>) -> ShellOverlayHost {
        let dnd = self.dialogs_host.read(cx).model.do_not_disturb;
        let history_open = self.dialogs_host.read(cx).model.task_center_open;
        let has_player_bar = self
            .shell
            .read(cx)
            .effective_has_player_bar(cx.try_global::<ActiveThemeState>());
        let model = self
            .notice_store
            .to_host_model(dnd || history_open, has_player_bar);

        let weak_dismiss = cx.entity().downgrade();
        let weak_action = cx.entity().downgrade();
        let eq_hover = self.event_queue.clone();

        let callbacks = NoticeHostCallbacks {
            on_dismiss: Arc::new(move |id, _win, app| {
                let _ = weak_dismiss.update(app, |this, cx| {
                    this.dismiss_notice(id, cx);
                });
            }),
            on_action: Arc::new(move |id, win, app| {
                let _ = weak_action.update(app, |this, cx| {
                    this.run_global_notice_action(id, win, cx);
                });
            }),
            on_hover_change: Arc::new(move |id, hovered, _app| {
                push_event(&eq_hover, AppEvent::ShellNotices(Event::HoverNotice(id, hovered)));
            }),
        };

        let queue=self.event_queue.clone();
        ShellOverlayHost::new(model, callbacks).motion_tier(self.shell.read(cx).model.bar_motion_ms)
            .on_notice_focus(move|id,_|push_event(&queue,AppEvent::ShellNotices(Event::FocusNotice(id))))
    }

    pub(super) fn sync_cast_deck_bridge(&self, cx: &mut Context<Self>) {
        // This runs on every tick, so never wait for a song that is still opening. The last
        // known entry stands in: casting checks it again before it does anything.
        let occurrence = match self.runtime.as_ref().map(|r| r.app().playback().try_shared_snapshot()) {
            Some(Some(s)) => s.window.as_ref().and_then(|w| w.current.as_ref()).map(|e| e.entry_id.clone()),
            Some(None) => cx.try_global::<CastDeckBridge>().and_then(|b| b.occurrence.clone()),
            None => None,
        };
        let can_cast = self.shell.read(cx).model.playback.track_id.is_some() && occurrence.is_some();
        let (mut devices, busy, mut target_name, error) = self
            .shared
            .lock()
            .map(|g| {
                let z = &g.zones;
                let mapped: Vec<CastDeckDevice> = z
                    .cast_devices
                    .iter()
                    .map(|d| CastDeckDevice {
                        usn: d.usn.clone(),
                        name: d.friendly_name.clone(),
                        protocol: d.protocol.clone(),
                        manufacturer: d.manufacturer.clone(),
                        model_name: d.model_name.clone(),
                        active: d.active,
                    })
                    .collect();
                let target = mapped
                    .iter()
                    .find(|d| d.active)
                    .map(|d| d.name.clone())
                    .or_else(|| z.active_cast_usn.clone());
                (mapped, z.busy || z.cast_scanning, target, z.error.clone())
            })
            .unwrap_or_default();

        let error=error.or_else(||self.runtime.as_ref().and_then(|r|r.cast_transport_error()));
        if devices.is_empty()
            && let Some(rt) = self.runtime.as_ref()
        {
            let cached = rt.cached_cast_devices();
            let active_zone = rt.zones().active_zone();
            let active_usn = match &active_zone {
                ActiveAudioZone::Dlna { device } => Some(device.usn.clone()),
                ActiveAudioZone::Chromecast { host, port, .. } => cached
                    .iter()
                    .find(|d| d.host.as_deref() == Some(host.as_str()) && d.port == Some(*port))
                    .map(|d| d.usn.clone())
                    .or_else(|| Some(format!("chromecast:{host}:{port}"))),
                _ => None,
            };
            devices = cached
                .iter()
                .map(|d| cast_device_from_core(d, active_usn.as_deref()))
                .collect();
            if target_name.is_none() {
                target_name = match active_zone {
                    ActiveAudioZone::Dlna { device } => Some(device.friendly_name),
                    ActiveAudioZone::Chromecast { name, .. } => Some(name),
                    _ => None,
                };
            }
        }

        let eq = self.event_queue.clone();
        let next = CastDeckBridge {
            occurrence:occurrence.clone(),
            devices,
            target_name,
            busy,
            can_cast,
            error,
            on_action: Some(Arc::new(move |act, _app| {
                let z_act = match act {
                    CastDeckAction::Refresh => ZonesAction::ScanCastDevices,
                    CastDeckAction::CastTo(usn) => {let Some(occurrence)=occurrence.clone() else{return};ZonesAction::CastToOccurrence{usn,occurrence}},
                    CastDeckAction::Stop => ZonesAction::DisconnectCast,
                };
                push_event(&eq, AppEvent::Zones(z_act));
            })),
        };

        let unchanged = cx.try_global::<CastDeckBridge>().is_some_and(|cur| {
            cur.devices == next.devices
                && cur.target_name == next.target_name
                && cur.busy == next.busy
                && cur.can_cast == next.can_cast && cur.occurrence==next.occurrence
                && cur.error == next.error
                && cur.on_action.is_some()
        });
        if !unchanged {
            cx.set_global(next);
        }
    }

    pub(super) fn refresh_sidebar_widgets(&self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let eq = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let exps = rt.plugin_manager().list_experiences().await;
            let descriptors=rt.plugin_manager().list_descriptors().await;
            let schemas = rt.experience_host().list_schemas();
            let contribs = rt.list_plugin_ui_contributions().await;

            let mut entries = Vec::new();
            let mut seen: BTreeSet<(String, String)> = BTreeSet::new();

            for (plugin_id, exp) in exps {
                if exp.launch != ExperienceLaunch::Sidebar {
                    continue;
                }
                let Some(desc)=descriptors.iter().find(|d|d.manifest.id==plugin_id&&d.enabled) else{continue};
                seen.insert((plugin_id.clone(), exp.id.clone()));
                let live_schema = schemas
                    .iter()
                    .find(|s| s.plugin_id == plugin_id && s.experience_id == exp.id)
                    .and_then(|s| serde_json::to_value(&s.schema).ok())
                    .or_else(|| {
                        exp.ui_schema
                            .as_ref()
                            .and_then(|s| serde_json::to_value(s).ok())
                    });
                let body = if let Some(json_val) = live_schema {
                    SidebarWidgetKind::Declarative(json_val)
                } else if twilight_core::hub::hub_plugins::is_sdk_sidebar_battery(desc,&exp) {SidebarWidgetKind::SdkBattery
                } else {
                    SidebarWidgetKind::HtmlPlaceholder {
                        entry_path: exp.entry.clone(),
                    }
                };
                let height_px = exp
                    .sidebar
                    .as_ref()
                    .and_then(|s| s.height)
                    .unwrap_or(144) as f32;
                entries.push(SidebarWidgetEntry {
                    plugin_id,
                    widget_id: exp.id,
                    title: exp.name,
                    height_px,
                    body,
                });
            }

            for c in contribs {
                if c.kind != TwilightUiContributionKind::SidebarWidget {
                    continue;
                }
                let widget_id = c
                    .experience_id
                    .clone()
                    .unwrap_or_else(|| c.id.clone());
                if !seen.insert((c.plugin_id.clone(), widget_id.clone())) {
                    continue;
                }
                let live_schema = schemas
                    .iter()
                    .find(|s| s.plugin_id == c.plugin_id && s.experience_id == widget_id)
                    .and_then(|s| serde_json::to_value(&s.schema).ok());
                let body = if let Some(json_val) = live_schema {
                    SidebarWidgetKind::Declarative(json_val)
                } else {
                    SidebarWidgetKind::Command {
                        command: c.command.clone(),
                        description: c.description.clone(),
                    }
                };
                entries.push(SidebarWidgetEntry {
                    plugin_id: c.plugin_id,
                    widget_id,
                    title: c.title,
                    height_px: 144.0,
                    body,
                });
            }

            push_event(&eq, AppEvent::ShellNotices(Event::SidebarWidgetsLoaded(entries)));
        })
        .detach();
    }

    fn apply_sidebar_widgets(&self, entries: Vec<SidebarWidgetEntry>, cx: &mut Context<Self>) {
        let active_flyout_key = {
            let dh = &self.dialogs_host.read(cx).model;
            if dh.experience_flyout_open && !dh.experience_flyout.plugin_id.is_empty() {
                dh.experience_flyout
                    .experience_id
                    .as_ref()
                    .map(|eid| format!("{}:{eid}", dh.experience_flyout.plugin_id))
            } else {
                None
            }
        };
        let eq_act = self.event_queue.clone();
        let eq_cmd = self.event_queue.clone();
        cx.set_global(SidebarWidgetsState {
            entries,
            active_flyout_key,
            on_action: Some(Arc::new(move |plugin_id, widget_id, event| {
                push_event(
                    &eq_act,
                    AppEvent::ShellNotices(Event::SidebarWidgetAction {
                        plugin_id,
                        widget_id,
                        event,
                    }),
                );
            })),
            on_command: Some(Arc::new(move |plugin_id, widget_id, cmd| {
                let _ = (&plugin_id, &widget_id, &cmd);
                push_event(
                    &eq_cmd,
                    AppEvent::ShellNotices(Event::SidebarWidgetAction {
                        plugin_id,
                        widget_id,
                        event: ExperienceUiEvent::Action {
                            action_id: format!("command:{cmd}"),
                            payload: None,
                        },
                    }),
                );
            })),
        });
        cx.notify();
    }

    /// The rail owns its open widget. Removing the rail unmounts the embedded
    /// experience, but must leave unrelated title-bar flyouts alone.
    pub(super) fn reconcile_sidebar_widget_flyout(&mut self, window: &Window, cx: &mut Context<Self>) {
        let dialog = &self.dialogs_host.read(cx).model;
        if !dialog.experience_flyout_open || dialog.experience_flyout.button_id.is_some() { return; }
        let target = &dialog.experience_flyout;
        let Some(id) = target.experience_id.as_deref() else { return; };
        if !cx.try_global::<SidebarWidgetsState>().is_some_and(|s| s.entries.iter()
            .any(|e| e.plugin_id == target.plugin_id && e.widget_id == id)) { return; }
        let shell = self.shell.read(cx);
        let geometry = shell.resolve_geometry_with_theme(ActiveThemeState::for_window(window, cx));
        let visible = geometry.primary_navigation_rect.is_some()
            && !self.rhine.active && self.sdk_collection.is_none();
        if !visible || geometry.side_menu.style != twilight_shell::side_menu::SideMenuStyle::Rail {
            self.close_experience_flyout(cx);
        }
    }

    pub(super) fn sync_sidebar_widgets_active_key(&self, cx: &mut Context<Self>) {
        let active_flyout_key = {
            let dh = &self.dialogs_host.read(cx).model;
            if dh.experience_flyout_open && !dh.experience_flyout.plugin_id.is_empty() {
                dh.experience_flyout
                    .experience_id
                    .as_ref()
                    .map(|eid| format!("{}:{eid}", dh.experience_flyout.plugin_id))
            } else {
                None
            }
        };
        if cx.try_global::<SidebarWidgetsState>().is_some() {
            cx.update_global::<SidebarWidgetsState, _>(|state, _| {
                state.active_flyout_key = active_flyout_key;
            });
        }
    }

    pub(super) fn toggle_or_open_experience_flyout(
        &mut self,
        plugin_id: String,
        button_id: Option<String>,
        experience_id: Option<String>,
        title_hint: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let should_close = {
            let dh = &self.dialogs_host.read(cx).model;
            dh.experience_flyout_open
                && dh.experience_flyout.plugin_id == plugin_id
                && dh.experience_flyout.experience_id == experience_id
                && dh.experience_flyout.button_id == button_id
        };
        if should_close {
            self.close_experience_flyout(cx);
            return;
        }

        if plugin_id == "com.twilightecho.experience.rhine-lab" || plugin_id == "rhine-archive-ui" {
            self.close_experience_flyout(cx);
            self.navigate_to_page("rhine-archive", cx);
            return;
        }

        let resolved_title = title_hint
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.shell
                    .read(cx)
                    .model
                    .plugin_title_buttons
                    .iter()
                    .find(|b| {
                        b.plugin_id == plugin_id
                            && button_id.as_deref() == Some(b.button_id.as_str())
                    })
                    .map(|b| b.title.clone())
            })
            .unwrap_or_else(|| plugin_id.clone());

        self.shell.update(cx, |sh, _| {
            for btn in &mut sh.model.plugin_title_buttons {
                btn.active = btn.plugin_id == plugin_id
                    && button_id.as_deref() == Some(btn.button_id.as_str());
            }
        });

        self.dialogs_host.update(cx, |dh, cx| {
            dh.experience_body=None;
            dh.model.experience_flyout_open = true;
            dh.model.experience_flyout_title = resolved_title.clone();
            dh.model.experience_flyout_body.clear();
            dh.model.experience_flyout = ExperienceFlyoutState {
                plugin_id: plugin_id.clone(),
                button_id: button_id.clone(),
                experience_id: experience_id.clone(),
                content: ExperienceFlyoutContent::Loading {
                    plugin_id: plugin_id.clone(),
                    experience_id: experience_id.clone(),
                },
            };
            cx.notify();
        });
        self.sync_sidebar_widgets_active_key(cx);

        let Some(rt) = self.runtime.clone() else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.experience_flyout.content = ExperienceFlyoutContent::Error {
                    plugin_id,
                    message: "当前处于离线预览模式，无法连接扩展宿主。".to_string(),
                };
                cx.notify();
            });
            return;
        };

        let eq = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = load_flyout_content(
                &rt,
                &plugin_id,
                button_id.as_deref(),
                experience_id.as_deref(),
            )
            .await;
            let final_title = match &result {
                Ok((_, Some(name))) if !name.trim().is_empty() => name.clone(),
                _ => resolved_title,
            };
            push_event(
                &eq,
                AppEvent::ShellNotices(Event::ExperienceFlyoutLoaded {
                    plugin_id,
                    button_id,
                    experience_id,
                    title: final_title,
                    result: result.map(|(content, _)| content),
                }),
            );
        })
        .detach();
    }

    pub(super) fn close_experience_flyout(&mut self, cx: &mut Context<Self>) {
        self.dialogs_host.update(cx, |dh, cx| {
            dh.experience_body=None;
            dh.model.experience_flyout_open = false;
            cx.notify();
        });
        self.shell.update(cx, |sh, _| {
            for btn in &mut sh.model.plugin_title_buttons {
                btn.active = false;
            }
        });
        self.sync_sidebar_widgets_active_key(cx);
    }

    pub(super) fn dispatch_experience_flyout_action(
        &mut self,
        plugin_id: String,
        experience_id: String,
        action_id: String,
        bind_key: Option<String>,
        value_json: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let parsed_value = value_json.as_deref().map(|raw| {
            serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.into()))
        });
        if let (Some(bk), Some(val)) = (bind_key.as_ref(), parsed_value.as_ref()) {
            self.dialogs_host.update(cx, |dh, cx| {
                if let ExperienceFlyoutContent::Declarative {
                    ref mut schema_json,
                    ref mut error,
                    ..
                } = dh.model.experience_flyout.content
                {
                    *error = None;
                    if let Some(state_obj) = schema_json
                        .as_object_mut()
                        .and_then(|o| o.get_mut("state"))
                        .and_then(Value::as_object_mut)
                    {
                        state_obj.insert(bk.clone(), val.clone());
                    }
                }
                cx.notify();
            });
        }

        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let eq = self.event_queue.clone();
        let pid = plugin_id.clone();
        let eid = experience_id.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let ev = ExperienceActionEvent {
                experience_id: eid.clone(),
                action_id,
                bind_key,
                value: parsed_value,
            };
            let result = rt
                .dispatch_experience_action(&pid, &ev)
                .await
                .map(|val| {
                    let updated_schema = rt
                        .experience_host()
                        .get_schema(&pid, &eid)
                        .and_then(|s| serde_json::to_value(s.schema).ok());
                    (val, updated_schema)
                })
                .map_err(|e| e.to_string());
            push_event(
                &eq,
                AppEvent::ShellNotices(Event::ExperienceFlyoutActionFinished {
                    plugin_id: pid,
                    experience_id: eid,
                    result,
                }),
            );
        })
        .detach();
    }

    pub(super) fn refresh_experience_flyout_command(&mut self, cx: &mut Context<Self>) {
        let target = {
            let dh = &self.dialogs_host.read(cx).model;
            if let ExperienceFlyoutContent::ExtensionCommand {
                ref plugin_id,
                ref contribution_id,
                command: Some(ref cmd),
                ..
            } = dh.experience_flyout.content
            {
                Some((plugin_id.clone(), contribution_id.clone(), cmd.clone()))
            } else {
                None
            }
        };
        let Some((plugin_id, contribution_id, cmd)) = target else {
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let eq = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = rt
                .invoke_plugin_command(&plugin_id, &cmd, &[])
                .await
                .map_err(|e| e.to_string());
            push_event(
                &eq,
                AppEvent::ShellNotices(Event::ExperienceFlyoutCommandRefreshed {
                    plugin_id,
                    contribution_id,
                    result,
                }),
            );
        })
        .detach();
    }

    pub(super) fn handle_shell_notices_event(
        &mut self,
        event: Event,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            Event::PushNotice(req) => self.push_global_notice(req, cx),
            Event::DismissNotice(id) => self.dismiss_notice(id, cx),
            Event::FocusNotice(id)=>self.notice_store.focused_id=id.filter(|id|self.notice_store.active.iter().any(|n|n.id==*id)),
            Event::HoverNotice(id, hovered) => {
                self.notice_store.set_hover(id, hovered);
            }
            Event::SidebarWidgetsLoaded(entries) => {
                let target=&self.dialogs_host.read(cx).model;
                let removed=target.experience_flyout_open && target.experience_flyout.button_id.is_none()
                    && target.experience_flyout.experience_id.as_deref().is_some_and(|id|{
                      let matches=|e:&SidebarWidgetEntry|e.plugin_id==target.experience_flyout.plugin_id&&e.widget_id==id;
                      cx.try_global::<SidebarWidgetsState>().is_some_and(|s|s.entries.iter().any(matches)) && !entries.iter().any(matches)
                    });
                if removed {self.close_experience_flyout(cx);}
                self.apply_sidebar_widgets(entries, cx);
            }
            Event::SidebarWidgetAction {
                plugin_id,
                widget_id,
                event,
            } => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let eq = self.event_queue.clone();
                match event {
                    ExperienceUiEvent::Action { action_id, payload } => {
                        if let Some(cmd) = action_id.strip_prefix("command:").map(str::to_string) {
                            gpui_tokio::Tokio::spawn(cx, async move {
                                let result = rt
                                    .invoke_plugin_command(&plugin_id, &cmd, &[])
                                    .await
                                    .map_err(|e| e.to_string());
                                push_event(
                                    &eq,
                                    AppEvent::ShellNotices(Event::SidebarWidgetCommandFinished {
                                        plugin_id,
                                        widget_id,
                                        result,
                                    }),
                                );
                            })
                            .detach();
                            return;
                        }
                        gpui_tokio::Tokio::spawn(cx, async move {
                            let ev = ExperienceActionEvent {
                                experience_id: widget_id.clone(),
                                action_id,
                                bind_key: None,
                                value: payload,
                            };
                            let result = rt.dispatch_experience_action(&plugin_id, &ev).await;
                            let schema_json = rt
                                .experience_host()
                                .get_schema(&plugin_id, &widget_id)
                                .and_then(|s| serde_json::to_value(s.schema).ok());
                            push_event(
                                &eq,
                                AppEvent::ShellNotices(Event::SidebarWidgetActionFinished {
                                    plugin_id,
                                    widget_id,
                                    schema_json,
                                    error: result.err().map(|e| e.to_string()),
                                }),
                            );
                        })
                        .detach();
                    }
                    ExperienceUiEvent::StateChange {
                        bind_key,
                        value,
                        action_id,
                    } => {
                        if cx.try_global::<SidebarWidgetsState>().is_some() {
                            cx.update_global::<SidebarWidgetsState, _>(|state, _| {
                                if let Some(entry) = state.entries.iter_mut().find(|e| {
                                    e.plugin_id == plugin_id && e.widget_id == widget_id
                                }) && let SidebarWidgetKind::Declarative(ref mut schema_json) =
                                    entry.body
                                    && let Some(state_obj) = schema_json
                                        .as_object_mut()
                                        .and_then(|o| o.get_mut("state"))
                                        .and_then(Value::as_object_mut)
                                {
                                    state_obj.insert(bind_key.clone(), value.clone());
                                }
                            });
                        }
                        gpui_tokio::Tokio::spawn(cx, async move {
                            let ev = ExperienceActionEvent {
                                experience_id: widget_id.clone(),
                                action_id: action_id
                                    .unwrap_or_else(|| format!("state:{bind_key}")),
                                bind_key: Some(bind_key),
                                value: Some(value),
                            };
                            let result = rt.dispatch_experience_action(&plugin_id, &ev).await;
                            let schema_json = rt
                                .experience_host()
                                .get_schema(&plugin_id, &widget_id)
                                .and_then(|s| serde_json::to_value(s.schema).ok());
                            push_event(
                                &eq,
                                AppEvent::ShellNotices(Event::SidebarWidgetActionFinished {
                                    plugin_id,
                                    widget_id,
                                    schema_json,
                                    error: result.err().map(|e| e.to_string()),
                                }),
                            );
                        })
                        .detach();
                    }
                }
            }
            Event::SidebarWidgetActionFinished {
                plugin_id,
                widget_id,
                schema_json,
                error,
            } => {
                if let Some(json_val) = schema_json
                    && cx.try_global::<SidebarWidgetsState>().is_some()
                {
                    cx.update_global::<SidebarWidgetsState, _>(|state, _| {
                        if let Some(entry) = state
                            .entries
                            .iter_mut()
                            .find(|e| e.plugin_id == plugin_id && e.widget_id == widget_id)
                        {
                            entry.body = SidebarWidgetKind::Declarative(json_val);
                        }
                    });
                    cx.notify();
                }
                if let Some(err) = error {
                    self.push_global_notice(
                        GlobalNoticeRequest::new(ToastKind::Error, err)
                            .dedupe_key(format!("sidebar-widget-err:{plugin_id}:{widget_id}")),
                        cx,
                    );
                }
            }
            Event::SidebarWidgetCommandFinished {
                plugin_id,
                widget_id,
                result,
            } => {
                if let Err(err) = result {
                    self.push_global_notice(
                        GlobalNoticeRequest::new(ToastKind::Error, err)
                            .dedupe_key(format!("sidebar-widget-cmd:{plugin_id}:{widget_id}")),
                        cx,
                    );
                } else {
                    self.refresh_sidebar_widgets(cx);
                }
            }
            Event::ExperienceFlyoutLoaded {
                plugin_id,
                button_id,
                experience_id,
                title,
                result,
            } => {
                if matches!(
                    result,
                    Ok(ExperienceFlyoutContent::Static)
                ) {
                    return;
                }
                let rt=self.runtime.clone();
                self.dialogs_host.update(cx, |dh, cx| {
                    if dh.model.experience_flyout.plugin_id == plugin_id
                        && dh.model.experience_flyout.button_id == button_id
                        && dh.model.experience_flyout.experience_id == experience_id
                    {
                        if !dh.model.experience_flyout_open {return}
                        dh.experience_body=match (&result,rt) {
                           (Ok(ExperienceFlyoutContent::PowerPulse),Some(rt)) => Some(cx.new(|cx|powerpulse_panel::Panel::new(rt,cx)).into()),
                           (Ok(ExperienceFlyoutContent::Declarative {plugin_id, experience_id, schema_json,..}),Some(rt))
                             if echo_panel::accepts(plugin_id,experience_id,&schema_json["state"]["nativePanel"]) =>
                                 Some(cx.new(|cx|echo_panel::Panel::new(rt,cx)).into()),
                           _=>None,
                        };
                        dh.model.experience_flyout_title = title;
                        dh.model.experience_flyout.content = match result {
                            Ok(content) => content,
                            Err(message) => ExperienceFlyoutContent::Error {
                                plugin_id: plugin_id.clone(),
                                message,
                            },
                        };
                        cx.notify();
                    }
                });
            }
            Event::ExperienceFlyoutActionFinished {
                plugin_id,
                experience_id,
                result,
            } => {
                self.dialogs_host.update(cx, |dh, cx| {
                    if dh.model.experience_flyout.plugin_id == plugin_id
                        && let ExperienceFlyoutContent::Declarative {
                            experience_id: ref mut cur_eid,
                            ref mut schema_json,
                            ref mut last_result,
                            ref mut error,
                            ..
                        } = dh.model.experience_flyout.content
                        && cur_eid == &experience_id
                    {
                        match result {
                            Ok((val, updated)) => {
                                *error = None;
                                if let Some(s) = updated {
                                    *schema_json = s;
                                }
                                *last_result = if val.is_null() {
                                    None
                                } else {
                                    Some(format!("操作已执行：{val}"))
                                };
                            }
                            Err(err) => {
                                *error = Some(err);
                            }
                        }
                        cx.notify();
                    }
                });
            }
            Event::ExperienceFlyoutCommandRefreshed {
                plugin_id,
                contribution_id,
                result,
            } => {
                self.dialogs_host.update(cx, |dh, cx| {
                    if dh.model.experience_flyout.plugin_id == plugin_id
                        && let ExperienceFlyoutContent::ExtensionCommand {
                            contribution_id: ref cur_cid,
                            ref mut output_text,
                            ref mut error,
                            ..
                        } = dh.model.experience_flyout.content
                        && cur_cid == &contribution_id
                    {
                        match result {
                            Ok(val) => {
                                *error = None;
                                *output_text = format_command_output(&val);
                            }
                            Err(err) => {
                                *error = Some(err);
                            }
                        }
                        cx.notify();
                    }
                });
            }
        }
    }
}

fn find_sidebar_widget_contribution<'a>(
    contribs: &'a [TwilightUiContribution],
    plugin_id: &str,
    widget_id: &str,
) -> Option<&'a TwilightUiContribution> {
    contribs.iter().find(|c| {
        c.plugin_id == plugin_id
            && c.kind == TwilightUiContributionKind::SidebarWidget
            && (c.id == widget_id || c.experience_id.as_deref() == Some(widget_id))
    })
}

fn build_sidebar_widget_flyout_content(
    plugin_id: &str,
    contrib: &TwilightUiContribution,
    command_output: Option<&Value>,
) -> (ExperienceFlyoutContent, Option<String>) {
    let command = contrib
        .command
        .as_ref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let output_text = command_output
        .map(format_command_output)
        .unwrap_or_default();
    (
        ExperienceFlyoutContent::ExtensionCommand {
            plugin_id: plugin_id.to_string(),
            contribution_id: contrib.id.clone(),
            description: contrib.description.clone(),
            command,
            output_text,
            error: None,
        },
        Some(contrib.title.clone()),
    )
}

async fn load_flyout_content(
    rt: &Arc<TwilightRuntime>,
    plugin_id: &str,
    button_id: Option<&str>,
    experience_id: Option<&str>,
) -> Result<(ExperienceFlyoutContent, Option<String>), String> {
    if let Some(eid) = experience_id {
        if let Some(stored) = rt.experience_host().get_schema(plugin_id, eid) {
            let schema_json = serde_json::to_value(&stored.schema).map_err(|e| e.to_string())?;
            return Ok((
                ExperienceFlyoutContent::Declarative {
                    plugin_id: plugin_id.to_string(),
                    experience_id: eid.to_string(),
                    schema_json,
                    last_result: None,
                    error: None,
                },
                stored.schema.title,
            ));
        }
        let exps = rt.plugin_manager().list_experiences().await;
        if let Some((_, exp)) = exps.into_iter().find(|(p, e)| p == plugin_id && e.id == eid) {
            let desc=rt.plugin_manager().list_descriptors().await.into_iter().find(|d|d.enabled&&d.manifest.id==plugin_id).ok_or("扩展已停用或移除")?;
            if exp.id==twilight_core::twilight_plugins::powerpulse::PANEL && exp.entry.as_deref()==Some("ui/panel.html") && exp.bridge_version==2 && exp.launch==twilight_core::twilight_plugins::experience::ExperienceLaunch::Panel && twilight_core::twilight_plugins::powerpulse::reviewed(&desc.paths.version_root,&desc.manifest){return Ok((ExperienceFlyoutContent::PowerPulse,Some(exp.name)));}
            if twilight_core::hub::hub_plugins::is_sdk_sidebar_battery(&desc,&exp){return Ok((ExperienceFlyoutContent::SdkBattery,Some(exp.name)));}
            if let Some(schema) = exp.ui_schema {
                rt.experience_host()
                    .upsert_schema(plugin_id, &exp.id, schema.clone());
                let schema_json = serde_json::to_value(&schema).map_err(|e| e.to_string())?;
                return Ok((
                    ExperienceFlyoutContent::Declarative {
                        plugin_id: plugin_id.to_string(),
                        experience_id: exp.id,
                        schema_json,
                        last_result: None,
                        error: None,
                    },
                    Some(exp.name),
                ));
            }
            if let Some(entry_rel) = exp.entry {
                return Ok((
                    ExperienceFlyoutContent::HtmlBridge {
                        plugin_id: plugin_id.to_string(),
                        experience_id: exp.id,
                        entry_path: entry_rel,
                        bridge_version: exp.bridge_version,
                        permissions: desc.manifest.permissions.iter().map(|p|p.as_str().to_owned()).collect(),
                    },
                    Some(exp.name),
                ));
            }
        }
        let contribs = rt.list_plugin_ui_contributions().await;
        if let Some(c) = find_sidebar_widget_contribution(&contribs, plugin_id, eid) {
            let cmd_out = if let Some(cmd) =
                c.command.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                Some(
                    rt.invoke_plugin_command(plugin_id, cmd, &[])
                        .await
                        .map_err(|e| e.to_string())?,
                )
            } else {
                None
            };
            return Ok(build_sidebar_widget_flyout_content(
                plugin_id,
                c,
                cmd_out.as_ref(),
            ));
        }
    }

    if let Some(bid) = button_id {
        let contribs = rt.list_plugin_ui_contributions().await;
        if let Some(c) = contribs.into_iter().find(|c| {
            c.plugin_id == plugin_id
                && c.id == bid
                && c.kind == TwilightUiContributionKind::TitleBarButton
        }) {
            if let Some(ref cmd) = c.command
                && !cmd.trim().is_empty()
            {
                let val = rt
                    .invoke_plugin_command(plugin_id, cmd, &[])
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(stored) = rt
                    .experience_host()
                    .list_schemas()
                    .into_iter()
                    .find(|s| s.plugin_id == plugin_id)
                {
                    let schema_json =
                        serde_json::to_value(&stored.schema).map_err(|e| e.to_string())?;
                    return Ok((
                        ExperienceFlyoutContent::Declarative {
                            plugin_id: plugin_id.to_string(),
                            experience_id: stored.experience_id,
                            schema_json,
                            last_result: Some(format!("命令 `{cmd}` 已更新界面")),
                            error: None,
                        },
                        Some(c.title),
                    ));
                }
                return Ok((
                    ExperienceFlyoutContent::ExtensionCommand {
                        plugin_id: plugin_id.to_string(),
                        contribution_id: c.id,
                        description: c.description,
                        command: Some(cmd.clone()),
                        output_text: format_command_output(&val),
                        error: None,
                    },
                    Some(c.title),
                ));
            }
        }
    }

    let opened = rt
        .open_plugin_experience(plugin_id)
        .await
        .map_err(|e| e.to_string())?;
    match opened {
        OpenedPluginExperience::HtmlBridge{native_powerpulse:true,name,..}=>Ok((ExperienceFlyoutContent::PowerPulse,Some(name))),
        OpenedPluginExperience::Declarative {
            plugin_id,
            experience_id,
            title,
            schema,
        } => {
            let schema_json = serde_json::to_value(&schema).map_err(|e| e.to_string())?;
            Ok((
                ExperienceFlyoutContent::Declarative {
                    plugin_id,
                    experience_id,
                    schema_json,
                    last_result: None,
                    error: None,
                },
                Some(title),
            ))
        }
        OpenedPluginExperience::ExtensionPage {
            plugin_id,
            contribution,
            command_output,
        } => Ok((
            ExperienceFlyoutContent::ExtensionCommand {
                plugin_id,
                contribution_id: contribution.id,
                description: contribution.description,
                command: contribution.command,
                output_text: format_command_output(&command_output),
                error: None,
            },
            Some(contribution.title),
        )),
        OpenedPluginExperience::HtmlBridge {
            plugin_id,
            experience_id,
            name,
            entry_path,
            bridge_version,
            permissions, ..
        } => Ok((
            ExperienceFlyoutContent::HtmlBridge {
                plugin_id,
                experience_id,
                entry_path: entry_path.display().to_string(),
                bridge_version,
                permissions,
            },
            Some(name),
        )),
        OpenedPluginExperience::RhineLab { plugin_id } => Ok((
            ExperienceFlyoutContent::ExtensionCommand {
                plugin_id,
                contribution_id: "rhine-archive".to_string(),
                description: Some("莱茵档案馆由原生 3D 档案馆视图提供。".to_string()),
                command: None,
                output_text: serde_json::to_string_pretty(&json!({ "route": "rhine-archive" }))
                    .unwrap_or_default(),
                error: None,
            },
            Some("莱茵档案馆".to_string()),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_store_caps_visible_at_4_and_enforces_sticky_defaults() {
        let mut store = NoticeStore::default();
        for i in 1..=5 {
            store.push(
                GlobalNoticeRequest::new(ToastKind::Info, format!("msg {i}")),
                false,
            );
        }
        assert_eq!(store.active.len(), 4);
        assert_eq!(store.active[0].message, "msg 2");
        assert_eq!(store.active[3].message, "msg 5");
        assert!(!store.active[0].sticky);
        assert_eq!(store.active[0].remaining_ms, DEFAULT_AUTO_DISMISS_MS);

        // Warning, Error, and notices with actions default to sticky.
        let warn_id = store.push(
            GlobalNoticeRequest::new(ToastKind::Warning, "warn"),
            false,
        );
        let err_id = store.push(
            GlobalNoticeRequest::new(ToastKind::Error, "err"),
            false,
        );
        let act_id = store.push(
            GlobalNoticeRequest::new(ToastKind::Info, "act").action("重试", |_, _| {}),
            false,
        );
        assert!(store.active.iter().find(|n| n.id == warn_id).unwrap().sticky);
        assert!(store.active.iter().find(|n| n.id == err_id).unwrap().sticky);
        assert!(store.active.iter().find(|n| n.id == act_id).unwrap().sticky);
    }

    #[test]
    fn center_history_keeps_action_and_identity_after_toast_dismissal_or_dnd(){
        let mut store=NoticeStore::default();
        let first=GlobalNoticeRequest::new(ToastKind::Info,"First").dedupe_key("library-result").action("Open",|_,_|{});
        let (id,history)=store.receive(first.clone(),false);assert_eq!(history,Some((id,true)));
        assert!(store.dismiss(id));assert!(store.history()[0].action.is_some());
        assert_eq!(store.receive(first.clone(),false),(0,None));
        let (toast,history)=store.receive(GlobalNoticeRequest::new(ToastKind::Success,"Ready").dedupe_key("library-result"),true);
        assert_eq!(toast,0);assert_eq!(history,Some((id,true)));assert_eq!(store.history().len(),1);assert!(store.history()[0].action.is_none());
        store.clear_history();assert!(store.history().is_empty());
    }
    #[test]
    fn notice_store_pauses_on_hover_and_history_and_dedupes_with_suppression() {
        let mut store = NoticeStore::default();
        let id = store.push(
            GlobalNoticeRequest::new(ToastKind::Success, "ok")
                .duration_ms(1000) // clamps to 2500ms min
                .dedupe_key("sync-key"),
            false,
        );
        assert_eq!(store.active[0].remaining_ms, MIN_AUTO_DISMISS_MS);

        // Pause on hover.
        store.set_hover(id, true);
        assert!(!store.tick_elapsed(3000, false));
        assert_eq!(store.active.len(), 1);

        // Pause on history.
        store.set_hover(id, false);
        assert!(!store.tick_elapsed(3000, true));
        assert_eq!(store.active.len(), 1);

        // Dedupe updates in place.
        let id2 = store.push(
            GlobalNoticeRequest::new(ToastKind::Info, "updated").dedupe_key("sync-key"),
            false,
        );
        assert_eq!(id2, id);
        assert_eq!(store.active.len(), 1);
        assert_eq!(store.active[0].message, "updated");

        // Dismiss suppresses identical repeats unless fresh: true.
        assert!(store.dismiss(id));
        assert_eq!(
            store.push(
                GlobalNoticeRequest::new(ToastKind::Info, "updated").dedupe_key("sync-key"),
                false,
            ),
            0
        );
        assert_ne!(
            store.push(
                GlobalNoticeRequest::new(ToastKind::Info, "updated")
                    .dedupe_key("sync-key")
                    .fresh(true),
                false,
            ),
            0
        );

        // Do-not-disturb suppresses toast stack but records history up to 50.
        for i in 0..60 {
            assert_eq!(
                store.push(
                    GlobalNoticeRequest::new(ToastKind::Info, format!("dnd {i}")),
                    true,
                ),
                0
            );
        }
        assert_eq!(store.history().len(), MAX_NOTICE_HISTORY);
    }

    #[test]
    fn sidebar_widget_contribution_lookup_and_command_flyout_resolution() {
        let make_contrib = |id: &str,
                            plugin_id: &str,
                            kind: TwilightUiContributionKind,
                            command: Option<&str>,
                            experience_id: Option<&str>| TwilightUiContribution {
            id: id.to_string(),
            plugin_id: plugin_id.to_string(),
            kind,
            title: format!("Title {id}"),
            description: Some(format!("Desc {id}")),
            icon: None,
            command: command.map(str::to_string),
            render_mode: None,
            auto_load: None,
            submit_command: None,
            reset_command: None,
            fields: None,
            experience_id: experience_id.map(str::to_string),
        };

        let contribs = vec![
            make_contrib(
                "widget-cmd",
                "other-plugin",
                TwilightUiContributionKind::SidebarWidget,
                Some("other.cmd"),
                None,
            ),
            make_contrib(
                "widget-cmd",
                "demo.plugin",
                TwilightUiContributionKind::TitleBarButton,
                Some("title.cmd"),
                None,
            ),
            make_contrib(
                "widget-cmd",
                "demo.plugin",
                TwilightUiContributionKind::SidebarWidget,
                Some("demo.refreshWidget"),
                None,
            ),
        ];

        let matched = find_sidebar_widget_contribution(&contribs, "demo.plugin", "widget-cmd")
            .expect("should match command-only SidebarWidget by contribution id");
        assert_eq!(matched.plugin_id, "demo.plugin");
        assert_eq!(matched.kind, TwilightUiContributionKind::SidebarWidget);

        let payload = json!({ "status": "ok", "count": 3 });
        let (content, title) =
            build_sidebar_widget_flyout_content("demo.plugin", matched, Some(&payload));
        assert_eq!(title.as_deref(), Some("Title widget-cmd"));
        match content {
            ExperienceFlyoutContent::ExtensionCommand {
                plugin_id,
                contribution_id,
                description,
                command,
                output_text,
                error,
            } => {
                assert_eq!(plugin_id, "demo.plugin");
                assert_eq!(contribution_id, "widget-cmd");
                assert_eq!(description.as_deref(), Some("Desc widget-cmd"));
                assert_eq!(command.as_deref(), Some("demo.refreshWidget"));
                assert!(output_text.contains("\"status\": \"ok\""));
                assert!(error.is_none());
            }
            other => panic!("expected ExtensionCommand, got {other:?}"),
        }

        assert!(find_sidebar_widget_contribution(&contribs, "demo.plugin", "missing").is_none());
    }

    #[test]
    fn notice_store_dismiss_returning_dedupe_key_tracks_runtime_error_key() {
        let mut store = NoticeStore::default();
        let id = store.push(
            GlobalNoticeRequest::new(ToastKind::Error, "boom")
                .dedupe_key("runtime-error")
                .sticky(true)
                .fresh(true),
            false,
        );
        assert_eq!(
            store.dismiss_returning_dedupe_key(id),
            Some(Some("runtime-error".to_string()))
        );
        assert!(store.active.is_empty());
        assert_eq!(store.dismiss_returning_dedupe_key(id), None);

        // Fresh push with identical message still succeeds after manual dismiss.
        let id2 = store.push(
            GlobalNoticeRequest::new(ToastKind::Error, "boom")
                .dedupe_key("runtime-error")
                .sticky(true)
                .fresh(true),
            false,
        );
        assert_ne!(id2, 0);
        assert_eq!(store.active.len(), 1);
    }
}
