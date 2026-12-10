//! The pinned Rhine Settings dialog. Host services remain the authority for music data.
mod actions;
mod controls;
mod display;
mod library;
use super::{
    view::{Palette, UiAction},
    *,
};
use gpui::{prelude::*, *};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Library,
    Display,
}
impl Tab {
    fn index(self) -> usize {
        usize::from(self == Self::Display)
    }
}
// Source cubic-bezier(.22,1,.36,1) for entrance/tab and (.4,0,1,1) for exit.
fn timing_curve(x: f32, enter: bool) -> f32 {
    let (x1, y1, x2, y2) = if enter {
        (0.22, 1., 0.36, 1.)
    } else {
        (0.4, 0., 1., 1.)
    };
    let bezier = |t: f32, a: f32, b: f32| {
        3. * (1. - t) * (1. - t) * t * a + 3. * (1. - t) * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..16 {
        let t = (lo + hi) * 0.5;
        if bezier(t, x1, x2) < x {
            lo = t
        } else {
            hi = t
        }
    }
    bezier((lo + hi) * 0.5, y1, y2)
}
#[derive(Clone)]
pub(super) enum Action {
    Open(Option<Tab>),
    Tab(Tab),
    Close,
    Fold(&'static str),
    Choose(&'static str, String),
    Range(&'static str, f32),
    Toggle(&'static str),
    Menu(&'static str, bool),
    Fullscreen,
    Replay,
    Demo,
    Reload,
    PreviewSound,
    OpenDeveloper(bool),
    Performance,
    Link(String),
    Scan(bool),
    EditGenres,
    SaveGenres,
    BackGenres,
    SaveConfig,
    Query(&'static str),
    ExportTask,
    ChooseResult,
    PreviewResult,
    ReconcileResult,
    ImportResult,
    Draft(String, String),
}
pub(super) struct Settings {
    tab: Tab,
    scroll: [ScrollHandle; 2],
    ai_anchor: ScrollAnchor,
    ai_scroll_pending: bool,
    genre_scroll: Point<Pixels>,
    genre_editor: bool,
    folds: HashSet<&'static str>,
    menu: Option<&'static str>,
    notice: String,
    focus: FocusHandle,
    close_focus: FocusHandle,
    tab_focus: [FocusHandle; 2],
    opener: Option<FocusHandle>,
    opening_focus: bool,
    restore_focus: bool,
    controls: RefCell<HashMap<String, FocusHandle>>,
    bounds: RefCell<HashMap<&'static str, Rc<Cell<[f32; 2]>>>>,
    pub(super) drag: Option<(&'static str, f32)>,
    pub(super) bar_drag: Option<(f32, f32, f32)>,
    page_bounds: Rc<Cell<[f32; 4]>>,
    pending_action: Option<&'static str>,
    pending_write: Option<&'static str>,
    operation_request: Option<u64>,
    write_request: Option<u64>,
    pending_focus: Option<String>,
    transition: Option<(Instant, f32, bool)>,
    alpha: f32,
    tab_started: Option<Instant>,
    after_close: Option<Action>,
    toast: Option<(String, Instant)>,
    library_key: Option<String>,
    task_library_key: String,
    pending_task_key: Option<String>,
    pending_preview: Option<(String, bool, String)>,
    pub(super) roots: Vec<twilight_core::twilight_db::rhine_library::Root>,
    pub(super) scan: twilight_core::twilight_db::rhine_library::Scan,
}
impl Settings {
    pub(super) fn new(cx: &mut Context<RhineView>) -> Self {
        let scroll = [ScrollHandle::new(), ScrollHandle::new()];
        Self {
            tab: Tab::Display,
            ai_anchor: ScrollAnchor::for_handle(scroll[0].clone()),
            ai_scroll_pending: false,
            scroll,
            genre_scroll: point(px(0.), px(0.)),
            genre_editor: false,
            folds: HashSet::new(),
            menu: None,
            notice: String::new(),
            focus: cx.focus_handle(),
            close_focus: cx.focus_handle().tab_stop(true),
            tab_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            opener: None,
            opening_focus: false,
            restore_focus: false,
            controls: RefCell::new(HashMap::new()),
            bounds: RefCell::new(HashMap::new()),
            drag: None,
            bar_drag: None,
            page_bounds: Rc::new(Cell::new([0.; 4])),
            pending_action: None,
            pending_write: None,
            operation_request: None,
            write_request: None,
            pending_focus: None,
            transition: None,
            alpha: 1.,
            tab_started: None,
            after_close: None,
            toast: None,
            library_key: None,
            task_library_key: String::new(),
            pending_task_key: None,
            pending_preview: None,
            roots: vec![],
            scan: Default::default(),
        }
    }
}
impl RhineView {
    pub(super) fn settings_scroll_drag(&mut self, offset: f32, cx: &mut Context<Self>) {
        let scroll = &self.settings.scroll[self.settings.tab.index()];
        let max = f32::from(scroll.max_offset().y).max(0.);
        scroll.set_offset(point(px(0.), px(-offset.clamp(0., max))));
        cx.notify();
    }
    pub(super) fn settings_active(&self) -> bool {
        self.workspace == Some(WorkspacePage::Appearance)
    }
    pub fn set_library_status(
        &mut self,
        roots: Vec<twilight_core::twilight_db::rhine_library::Root>,
        scan: twilight_core::twilight_db::rhine_library::Scan,
        cx: &mut Context<Self>,
    ) {
        self.settings.roots = roots;
        self.settings.scan = scan;
        cx.notify();
    }
    pub(super) fn settings_open(&mut self, tab: Option<Tab>, cx: &mut Context<Self>) {
        let fresh = !self.settings_active();
        self.workspace = Some(WorkspacePage::Appearance);
        if let Some(tab) = tab {
            self.settings.tab = tab;
        }
        if fresh {
            self.settings.task_library_key = self.settings_library_key();
            self.settings.after_close = None;
            self.settings.pending_focus = None;
            self.settings.alpha = if self.preferences.reduced { 1. } else { 0. };
            self.settings.transition =
                (!self.preferences.reduced).then(|| (Instant::now(), 0., true));
            self.settings.opening_focus = true;
            self.settings.folds.clear();
            self.settings.genre_editor = false;
            self.settings.menu = None;
            for s in &self.settings.scroll {
                s.set_offset(point(px(0.), px(0.)));
            }
            self.settings.notice.clear();
            self.drafts.insert(
                "roots".into(),
                self.settings
                    .roots
                    .iter()
                    .map(|r| r.path.clone())
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            self.drafts.insert("intro-batch".into(), "false".into());
            self.drafts.insert("intro-batch-number".into(), "1".into());
            self.host("music.metadata.read", Value::Null, cx);
            self.host(
                "music.metadata.operate",
                serde_json::json!({"operation":"status","body":{}}),
                cx,
            );
            self.host("audio.read", Value::Null, cx);
            self.metadata_poll = Instant::now();
        } else if self
            .settings
            .transition
            .is_some_and(|(_, _, opening)| !opening)
        {
            self.settings.after_close = None;
            self.settings.transition = Some((Instant::now(), self.settings.alpha, true));
        }
        cx.notify();
    }
    pub(super) fn settings_open_album_ai(&mut self, cx: &mut Context<Self>) {
        self.settings_open(Some(Tab::Library), cx);
        self.settings.folds.insert("intro-ai");
        self.drafts.insert("intro-scope".into(), "selected".into());
        self.settings.pending_focus = Some("rhine-settings-intro-scope".into());
        self.settings.ai_scroll_pending = true;
        cx.notify();
    }
    fn settings_close(&mut self, cx: &mut Context<Self>) {
        if self.preferences.reduced {
            self.settings_finish_close(cx);
        } else if !self
            .settings
            .transition
            .is_some_and(|(_, _, opening)| !opening)
        {
            self.settings.transition = Some((Instant::now(), self.settings.alpha, false));
        }
        self.settings.menu = None;
        self.settings.drag = None;
        self.settings.bar_drag = None;
        cx.notify();
    }
    fn settings_finish_close(&mut self, cx: &mut Context<Self>) {
        self.workspace = None;
        self.settings.transition = None;
        self.settings.alpha = 0.;
        self.settings.pending_focus = None;
        self.settings.restore_focus = true;
        if let Some(action) = self.settings.after_close.take() {
            self.settings_action(action, cx);
        }
    }
    pub(super) fn settings_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((start, from, opening)) = self.settings.transition {
            let duration = if opening { 0.3 } else { 0.2 };
            let progress = if self.preferences.reduced {
                1.
            } else {
                (start.elapsed().as_secs_f32() * self.preferences.motion_speed
                    / (duration * (if opening { 1. - from } else { from }).sqrt()).max(0.072))
                .min(1.)
            };
            let eased = timing_curve(progress, opening);
            self.settings.alpha = from + ((if opening { 1. } else { 0. }) - from) * eased;
            if progress >= 1. {
                self.settings.transition = None;
                if !opening {
                    self.settings_finish_close(cx);
                }
            } else {
                window.request_animation_frame();
            }
        }
        if let Some(start) = self.settings.tab_started {
            if self.preferences.reduced
                || start.elapsed().as_secs_f32() * self.preferences.motion_speed >= 0.36
            {
                self.settings.tab_started = None;
            } else {
                window.request_animation_frame();
            }
        }
        if !self.settings_active() {
            self.settings.pending_focus = None;
        }
        if !self.settings.opening_focus
            && let Some(id) = self.settings.pending_focus.take()
        {
            if let Some(focus) = self.settings.controls.borrow().get(&id) {
                window.focus(focus, cx);
                if self.settings.ai_scroll_pending {
                    self.settings.ai_scroll_pending = false;
                    self.settings.ai_anchor.scroll_to(window, cx);
                }
            } else {
                self.settings.pending_focus = Some(id);
                window.request_animation_frame();
            }
        }
        if self
            .settings
            .toast
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed().as_secs_f32() > 3.)
        {
            self.settings.toast = None;
        }
    }
    pub(super) fn settings_focus_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.restore_focus {
            self.settings.restore_focus = false;
            if let Some(f) = self.settings.opener.take() {
                window.focus(&f, cx);
            }
        }
    }
    pub(super) fn settings_view(
        &mut self,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let narrow = w <= 600.;
        let edge = if narrow { 12. } else { 28. };
        let width = 700f32.min((w - edge * 2.).max(0.));
        let height = if h <= 500. {
            h - edge * 2.
        } else {
            800f32.min(h - edge * 2. - 20.)
        };
        let pad = if narrow { 20. } else { 30. };
        if self.settings.opening_focus {
            self.settings.opening_focus = false;
            self.settings.opener = window.focused(cx);
            window.focus(&self.settings.close_focus, cx);
        }
        let header = div()
            .h(px(if h <= 500. {
                71.4
            } else if narrow {
                90.4
            } else {
                100.4
            }))
            .flex()
            .flex_shrink_0()
            .justify_between()
            .items_start()
            .px(px(pad))
            .pt(px(if h <= 500. {
                12.
            } else if narrow {
                20.
            } else {
                26.
            }))
            .pb(px(if h <= 500. {
                8.
            } else if narrow {
                14.
            } else {
                18.
            }))
            .child(
                div()
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(18.15))
                            .text_color(p.muted)
                            .child("SETTINGS"),
                    )
                    .child(
                        div()
                            .mt(px(if h <= 500. { 2. } else { 7. }))
                            .text_size(px(22.))
                            .line_height(px(28.6))
                            .font_weight(FontWeight::MEDIUM)
                            .child("设置"),
                    ),
            )
            .child(
                self.settings_button("rhine-settings-close", "×", Action::Close, cx)
                    .track_focus(&self.settings.close_focus)
                    .w(px(36.))
                    .min_h(px(if narrow { 44. } else { 36. }))
                    .text_size(px(29.))
                    .line_height(px(29.))
                    .text_center(),
            );
        let tabs = div()
            .flex()
            .flex_shrink_0()
            .gap(px(if narrow { 22. } else { 24. }))
            .mx(px(pad))
            .border_b_1()
            .border_color(p.line)
            .children(
                [(Tab::Library, "音乐库设置"), (Tab::Display, "画面与声音")]
                    .into_iter()
                    .map(|(tab, label)| {
                        let chosen = self.settings.tab == tab;
                        let focus = self.settings.tab_focus[tab.index()].clone();
                        self.settings_button(
                            if tab == Tab::Library {
                                "rhine-settings-tab-library"
                            } else {
                                "rhine-settings-tab-display"
                            },
                            label,
                            Action::Tab(tab),
                            cx,
                        )
                        .role(Role::Tab)
                        .aria_selected(chosen)
                        .track_focus(&focus)
                        .tab_stop(chosen)
                        .relative()
                        .h(px(if h <= 500. { 40. } else { 44.4 }))
                        .py(px(10.))
                        .text_size(px(14.))
                        .text_color(if chosen { p.ink } else { p.muted })
                        .when(chosen, |d| {
                            d.font_weight(FontWeight::MEDIUM).child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom(px(-1.))
                                    .h(px(2.))
                                    .bg(p.accent),
                            )
                        })
                        .on_key_down(cx.listener(
                            move |v, e: &KeyDownEvent, win, cx| {
                                let next = match e.keystroke.key.as_str() {
                                    "home" => Some(Tab::Library),
                                    "end" => Some(Tab::Display),
                                    "left" | "right" => Some(if tab == Tab::Library {
                                        Tab::Display
                                    } else {
                                        Tab::Library
                                    }),
                                    _ => None,
                                };
                                if let Some(next) = next {
                                    v.settings.tab = next;
                                    v.settings.tab_started = Some(Instant::now());
                                    v.settings.menu = None;
                                    win.focus(&v.settings.tab_focus[next.index()], cx);
                                    win.prevent_default();
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            },
                        ))
                    }),
            );
        let body = if self.settings.tab == Tab::Display {
            self.settings_display(w, window, cx)
        } else {
            self.settings_library(w, window, cx)
        };
        let scroll = self.settings.scroll[self.settings.tab.index()].clone();
        let bounds = self.settings.page_bounds.clone();
        let mut page = div()
            .opacity(self.settings.tab_started.map_or(1., |start| {
                0.35 + 0.65
                    * timing_curve(
                        (start.elapsed().as_secs_f32() * self.preferences.motion_speed / 0.36)
                            .min(1.),
                        true,
                    )
            }))
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .on_children_prepainted(move |items, _, cx| {
                        if let Some(b) = items.first() {
                            bounds.set([
                                f32::from(b.origin.x),
                                f32::from(b.origin.y),
                                f32::from(b.size.width),
                                f32::from(b.size.height),
                            ]);
                        }
                        twilight_ui::audit::record("rhine-settings-page".into(), items, cx);
                    })
                    .size_full()
                    .child(
                        div()
                            .id("rhine-settings-page-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .pl(px(pad))
                            .pr(px(pad + 8.))
                            .pb(px(if narrow { 20. } else { 26. }))
                            .child(body),
                    ),
            );
        let max = f32::from(scroll.max_offset().y).max(0.);
        let view_height = self.settings.page_bounds.get()[3];
        if max > 1. && view_height > 0. {
            let thumb = (view_height * view_height / (view_height + max)).max(24.);
            let travel = (view_height - thumb).max(1.);
            let offset = (-f32::from(scroll.offset().y)).clamp(0., max);
            page = page.child(
                div()
                    .absolute()
                    .right(px(2.))
                    .top(px(offset / max * travel))
                    .w(px(5.))
                    .h(px(thumb))
                    .rounded_full()
                    .bg(p.muted)
                    .id("rhine-settings-scrollbar")
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                            v.settings.bar_drag =
                                Some((f32::from(e.position.y), offset, max / travel));
                            w.prevent_default();
                            cx.stop_propagation();
                        }),
                    ),
            );
        }
        if cx
            .try_global::<twilight_ui::audit::NativeUiAudit>()
            .is_some()
        {
            let value=serde_json::json!({"tab":if self.settings.tab==Tab::Library{"library"}else{"display"},"scroll":[f32::from(self.settings.scroll[0].offset().y),f32::from(self.settings.scroll[1].offset().y)],"pageBounds":self.settings.page_bounds.get(),"genreEditor":self.settings.genre_editor,"notice":self.settings.notice,"focusInside":self.settings.focus.contains_focused(window,cx),"closeFocused":self.settings.close_focus.is_focused(window),"genreFocused":self.settings.controls.borrow().get("genres").is_some_and(|f|f.is_focused(window)),"editGenresFocused":self.settings.controls.borrow().get("rhine-settings-edit-genres").is_some_and(|f|f.is_focused(window)),"alpha":self.settings.alpha,"transitioning":self.settings.transition.is_some(),"tabAnimating":self.settings.tab_started.is_some(),"libraryAlbumCount":self.library_albums().len(),"libraryTrackCount":self.catalog_track_count,"demo":self.demo.active,"canExportIntroductions":self.settings_action_enabled(&Action::ExportTask),"introScope":self.draft("intro-scope"),"introAiOpen":self.settings.folds.contains("intro-ai"),"introScopeFocused":self.settings.controls.borrow().get("rhine-settings-intro-scope").is_some_and(|f|f.is_focused(window))}).to_string();
            cx.update_global::<twilight_ui::audit::NativeUiAudit, _>(|a, _| {
                a.values.insert("rhine-settings".into(), value);
            });
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .opacity(self.settings.alpha)
            .child(twilight_ui::BackdropBlur::new(
                "rhine-settings-blur",
                px(8.),
            ))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x040c1340))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, _, _, cx| v.settings_close(cx)),
                    )
                    .child(
                        div()
                            .relative()
                            .top(px(
                                if self
                                    .settings
                                    .transition
                                    .is_some_and(|(_, _, opening)| !opening)
                                {
                                    6. * (1. - self.settings.alpha)
                                } else {
                                    10. * (1. - self.settings.alpha)
                                },
                            ))
                            .id("rhine-settings-panel")
                            .track_focus(&self.settings.focus)
                            .tab_stop(false)
                            .role(Role::Dialog)
                            .aria_label("设置")
                            .w(px(width))
                            .h(px(height))
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .border_1()
                            .border_color(p.line)
                            .bg(p.panel.opacity(
                                if self.preferences.theme
                                    == twilight_gpu_fx::rhine::ArchiveTone::Night
                                {
                                    0.97
                                } else {
                                    1.
                                },
                            ))
                            .text_size(px(13.))
                            .line_height(px(20.8))
                            .shadow(vec![BoxShadow {
                                inset: false,
                                color: rgba(0x00000021).into(),
                                offset: point(px(0.), px(24.)),
                                blur_radius: px(90.),
                                spread_radius: px(0.),
                            }])
                            .on_mouse_down(MouseButton::Left, |_, win, cx| {
                                win.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_key_down(cx.listener(|v, e: &KeyDownEvent, win, cx| {
                                // Printable input must reach GPUI's text handler.
                                if twilight_ui::settings_text_input::is_editing(win, cx)
                                    && !matches!(e.keystroke.key.as_str(), "escape" | "tab")
                                {
                                    return;
                                }
                                match e.keystroke.key.as_str() {
                                    "escape" => v.settings_close(cx),
                                    "tab" => {
                                        for _ in 0..256 {
                                            if e.keystroke.modifiers.shift {
                                                win.focus_prev(cx)
                                            } else {
                                                win.focus_next(cx)
                                            }
                                            if v.settings.focus.contains_focused(win, cx) {
                                                break;
                                            }
                                        }
                                        win.prevent_default();
                                    }
                                    _ => {}
                                }
                                cx.stop_propagation();
                            }))
                            .child(header)
                            .child(tabs)
                            .child(page),
                    ),
            )
            .when_some(self.settings.toast.as_ref(), |d, (text, _)| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(16.))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px(px(18.))
                                .py(px(12.))
                                .bg(p.ink)
                                .text_color(p.page)
                                .text_size(px(11.))
                                .child(text.clone()),
                        ),
                )
            })
            .into_any_element()
    }
}
