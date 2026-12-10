//! The two source-owned blocks above the HiFi output controls. The bridge
//! invitation is never part of UI snapshots; compact mode has no pairing form.
use gpui::{Context, prelude::*};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use twilight_core::{
    TwilightRuntime,
    device_profile_settings::NamedProfile,
    hub::desktop_bridge::OutputBridgeState,
    playback::output_profiles::{ProfileEdit, ProfileSnapshot},
};
#[path = "hifi_profiles/view.rs"]
mod view;
#[cfg(all(windows, feature = "visual-tests"))]
pub mod probe;
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Compact,
    Manage,
    Presets,
}
pub struct OutputExtras {
    mode: Mode,
    peer_input: String,
    invitation: String,
    setup_open: bool,
    sample_rate: u32,
    rt: Option<Arc<TwilightRuntime>>,
    changed: Arc<dyn Fn() + Send + Sync>,
    active: bool,
    watching: bool,
    reading: bool,
    epoch: u64,
    busy: bool,
    state: Option<ProfileSnapshot>,
    bridge: OutputBridgeState,
    local_path: Vec<(String, String)>,
    draft: Option<NamedProfile>,
    delete_target: Option<String>,
    open: bool,
    path_open: bool,
    menu: Option<&'static str>,
    feedback: String,
    error: String,
    seen_devices: Option<BTreeSet<String>>,
}
impl OutputExtras {
    pub fn new(rt: Option<Arc<TwilightRuntime>>, changed: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            mode: Mode::Compact,
            peer_input: String::new(),
            invitation: String::new(),
            setup_open: false,
            sample_rate: 48000,
            rt,
            changed,
            active: false,
            watching: false,
            reading: false,
            epoch: 0,
            busy: false,
            state: None,
            bridge: Default::default(),
            local_path: vec![],
            draft: None,
            delete_target: None,
            open: false,
            path_open: false,
            menu: None,
            feedback: String::new(),
            error: String::new(),
            seen_devices: None,
        }
    }
    pub fn managed(rt: Option<Arc<TwilightRuntime>>, changed: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            mode: Mode::Manage,
            ..Self::new(rt, changed)
        }
    }
    pub fn presets(rt: Option<Arc<TwilightRuntime>>, changed: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            mode: Mode::Presets,
            open: true,
            ..Self::new(rt, changed)
        }
    }
    /// Start once, after the engine is attached. Hidden monitoring only enumerates
    /// hardware when a stored preset opted into automatic attachment.
    pub fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watching {
            return;
        }
        self.watching = true;
        cx.spawn(async move |entity, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if entity
                    .update(cx, |s, cx| {
                        if s.active
                            || s.mode == Mode::Compact
                                && s.rt.as_ref().is_some_and(|r| {
                                    r.app()
                                        .settings()
                                        .snapshot()
                                        .audio_device_profiles
                                        .named
                                        .iter()
                                        .any(|p| p.auto_apply)
                                })
                        {
                            s.read(cx)
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach()
    }
    pub fn enter(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.watch(cx);
        self.read(cx)
    }
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.open = self.mode == Mode::Presets;
        self.setup_open = false;
        self.peer_input.clear();
        self.invitation.clear();
        self.path_open = false;
        self.draft = None;
        self.delete_target = None;
        self.menu = None;
        self.feedback.clear();
        self.error.clear();
        cx.notify()
    }
    pub fn observed(&self) -> Value {
        json!({"open":self.open,"pathOpen":self.path_open,"busy":self.busy,"reading":self.reading,"error":self.error,"feedback":self.feedback,"bridge":self.bridge,
        "profiles":self.state.as_ref().map(|s|s.state.named.iter().map(|p|json!({"id":p.id,"name":p.name,"stableDeviceId":p.stable_device_id})).collect::<Vec<_>>()),"current":self.state.as_ref().map(|s|&s.current),"volumeCeiling":self.state.as_ref().map(|s|s.state.volume_ceiling),"activeId":self.state.as_ref().and_then(|s|s.state.active_profile_id.as_ref()),"devices":self.state.as_ref().map(|s|&s.devices),"draft":self.draft,"menu":self.menu,"confirm":self.delete_target})
    }
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.clone() else { return };
        if self.reading || self.busy {
            return;
        }
        self.reading = true;
        let epoch = self.epoch;
        let manage = self.mode == Mode::Manage && self.active;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let bridge = rt.desktop_bridge_state().await;
            let invitation = if manage && bridge.hosting {
                rt.desktop_bridge_invitation().await.unwrap_or_default()
            } else {
                String::new()
            };
            let data = tokio::task::spawn_blocking(move || {
                let app = rt.app();
                let snapshot = app.playback().output_profiles(app.settings());
                let mut path = vec![];
                if let Some(n) = app.playback().native() {
                    if let Ok(info) = n.engine.playback_info() {
                        let source = info.source.clone();
                        if !source.is_empty() {
                            path.push((
                                "音源".into(),
                                source.rsplit(['\\', '/']).next().unwrap_or("").into(),
                            ))
                        }
                        let rack = n.dsp.rack_state();
                        path.push((
                            "Core 处理".into(),
                            if rack.processing.direct_mode {
                                "直通"
                            } else if rack.processing.dsp_enabled {
                                "DSP 已开启"
                            } else {
                                "DSP 未开启"
                            }
                            .into(),
                        ));
                        let o = &info.output_info;
                        path.push((
                            "本机输出".into(),
                            if !o.actual_device_id.is_empty() {
                                o.actual_device_id.clone()
                            } else {
                                snapshot.current.name.clone()
                            },
                        ));
                    }
                }
                (snapshot, path)
            })
            .await;
            (data, bridge, invitation)
        });
        cx.spawn(async move |e, cx| {
            let result = job.await;
            let _ = e.update(cx, |s, cx| {
                s.reading = false;
                if s.epoch != epoch {
                    return;
                }
                match result {
                    Ok((Ok((snapshot, path)), bridge, invitation)) => {
                        if s.active && s.mode == Mode::Manage {
                            s.invitation = invitation
                        }
                        let previous = s.seen_devices.replace(snapshot.attached());
                        let auto = previous.as_ref().map(|before| snapshot.on_attach(before));
                        s.state = Some(snapshot);
                        s.local_path = path;
                        s.bridge = bridge;
                        if s.mode == Mode::Compact
                            && !s.busy
                            && !s.bridge.hosting
                            && !s.bridge.selected
                            && s.bridge.group.is_none()
                        {
                            match auto {
                                Some(Ok(Some(id))) => s.edit_op(
                                    ProfileEdit::Apply(id),
                                    "已自动应用设备档案".into(),
                                    false,
                                    cx,
                                ),
                                Some(Err(e)) => s.error = e.to_string(),
                                _ => (),
                            }
                        }
                    }
                    Ok((Err(e), _, _)) => s.error = e.to_string(),
                    Err(e) => s.error = e.to_string(),
                }
                if s.active {
                    cx.notify()
                }
            });
        })
        .detach();
    }
    fn begin_draft(&mut self, profile: Option<NamedProfile>, copy: bool, cx: &mut Context<Self>) {
        let Some(s) = &self.state else { return };
        let new = profile.is_none();
        let mut draft = profile.unwrap_or_else(|| s.current.clone());
        if new || copy {
            draft.id = uuid::Uuid::new_v4().to_string()
        }
        if copy {
            draft.name.push_str(" 副本");
            draft.auto_apply = false
        }
        self.draft = Some(draft);
        self.delete_target = None;
        self.error.clear();
        self.feedback.clear();
        self.menu = None;
        cx.notify()
    }
    fn edit_op(&mut self, op: ProfileEdit, message: String, close: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (Some(rt), Some(s)) = (self.rt.clone(), &self.state) else {
            return;
        };
        let expected = s.state.clone();
        let applying = matches!(op, ProfileEdit::Apply(_));
        self.busy = true;
        self.epoch += 1;
        self.error.clear();
        self.feedback = if applying {
            "正在静音切换并确认输出与 DSP…".into()
        } else {
            String::new()
        };
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            if applying
                && (rt.desktop_bridge_state().await.selected
                    || matches!(
                        rt.zones().active_zone(),
                        twilight_core::ActiveAudioZone::SyncGroup { .. }
                    ))
            {
                return Err("先切回本机输出，再应用设备档案".to_owned());
            }
            tokio::task::spawn_blocking(move || {
                rt.app()
                    .playback()
                    .edit_profile(rt.app().settings(), &expected, op)
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())?
        });
        cx.spawn(async move |entity, cx| {
            let r = job.await;
            let _ = entity.update(cx, |s, cx| {
                s.busy = false;
                s.feedback.clear();
                match r {
                    Ok(Ok(snapshot)) => {
                        s.seen_devices = Some(snapshot.attached());
                        s.state = Some(snapshot);
                        s.feedback = message;
                        if close {
                            s.draft = None;
                            s.menu = None
                        }
                        if applying {
                            (s.changed)()
                        }
                    }
                    Ok(Err(e)) => s.error = e,
                    Err(e) => s.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn manage_bridge(&mut self, hosting: Option<bool>, cx: &mut Context<Self>) {
        if self.busy || self.mode != Mode::Manage {
            return;
        }
        let Some(rt) = self.rt.clone() else { return };
        self.busy = true;
        self.epoch += 1;
        self.feedback.clear();
        self.error.clear();
        let rate = self.sample_rate;
        let rev = self.bridge.revision;
        let invitation = self.peer_input.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            match hosting {
                Some(enable) => rt.desktop_host_output(rev, enable, rate).await,
                None => rt.desktop_connect_output(rev, invitation.trim()).await,
            }
        });
        cx.spawn(async move |e, cx| {
            let res = job.await;
            let _ = e.update(cx, |s, cx| {
                s.busy = false;
                match res {
                    Ok(Ok(b)) => {
                        s.bridge = b;
                        s.peer_input.clear();
                        s.feedback = match hosting {
                            None => "已连接输出桥。播放时由此电脑解码和处理。",
                            Some(true) => "已开启接收；仅发送邀请给你信任的 Core 电脑。",
                            Some(false) => "已关闭接收并撤销邀请。",
                        }
                        .into();
                        if !s.bridge.hosting {
                            s.invitation.clear()
                        }
                        (s.changed)()
                    }
                    Ok(Err(err)) => s.error = err.to_string(),
                    Err(err) => s.error = err.to_string(),
                }
                s.read(cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn select_bridge(&mut self, next: bool, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.clone() else { return };
        if self.busy {
            return;
        }
        self.busy = true;
        self.epoch += 1;
        self.error.clear();
        self.feedback.clear();
        let rev = self.bridge.revision;
        let job =
            gpui_tokio::Tokio::spawn(cx, async move { rt.desktop_select_output(rev, next).await });
        cx.spawn(async move |entity, cx| {
            let r = job.await;
            let _ = entity.update(cx, |s, cx| {
                s.busy = false;
                match r {
                    Ok(Ok(v)) => {
                        s.bridge = v;
                        (s.changed)()
                    }
                    Ok(Err(e)) => s.error = e.to_string(),
                    Err(e) => s.error = e.to_string(),
                }
                s.read(cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
