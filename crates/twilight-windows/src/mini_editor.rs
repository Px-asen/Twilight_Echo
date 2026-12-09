//! The original mini-window editor. Paths and preferences are owned by the desktop host;
//! the companion owns its current preview and its open/undo session.
use super::*;
use gpui::{AnyElement, Role, Stateful};
use twilight_ui::icons::{phosphor_glyph_svg, ui_svg_icon};
use twilight_ui::{ActiveLocaleState, BohrSlider};
/// Shared editable preferences for the standalone window and embedded settings editor.
pub struct EditorSession {
    pub settings: MiniPlayerSettings,
    pub customizer_tab: MiniPlayerCustomizerTab,
    pub(super) committed: MiniPlayerSettings,
    pub(super) save_error: Option<String>,
    pub(super) editor_epoch: u64,
    pub(super) editor_busy: bool,
    pub(super) undo_settings: Option<MiniPlayerSettings>,
}
impl EditorSession {
    pub(super) fn new(settings: MiniPlayerSettings) -> Self {
        let settings = settings.normalized();
        Self {
            committed: settings.clone(),
            settings,
            customizer_tab: MiniPlayerCustomizerTab::Theme,
            save_error: None,
            editor_epoch: 0,
            editor_busy: false,
            undo_settings: None,
        }
    }
    // Undo only this host's edits. A concurrent save in the other editor or a window move
    // must survive an undo, including changes first observed in our own commit receipt.
    fn retain_external(&mut self, expected: &MiniPlayerSettings, actual: &MiniPlayerSettings) {
        let Some(undo) = &mut self.undo_settings else {
            return;
        };
        if expected == actual {
            return;
        }
        fn overlay(
            target: &mut serde_json::Value,
            old: &serde_json::Value,
            new: &serde_json::Value,
        ) {
            if old == new {
                return;
            }
            if let (Some(n), Some(o)) = (new.as_object(), old.as_object()) {
                for (k, v) in n {
                    overlay(
                        &mut target[k],
                        o.get(k).unwrap_or(&serde_json::Value::Null),
                        v,
                    );
                }
            } else {
                *target = new.clone()
            }
        }
        if let (Ok(mut t), Ok(o), Ok(n)) = (
            serde_json::to_value(&*undo),
            serde_json::to_value(expected),
            serde_json::to_value(actual),
        ) {
            overlay(&mut t, &o, &n);
            if let Ok(next) = serde_json::from_value(t) {
                *undo = next
            }
        }
    }
    pub fn accept(&mut self, latest: &MiniPlayerSettings) {
        if &self.committed != latest && self.settings == self.committed {
            self.retain_external(&self.committed.clone(), latest);
            self.settings = latest.clone();
            self.committed = latest.clone();
        }
    }
    pub(super) fn commit(&mut self, cb: &MiniPlayerCallbacks) {
        if let Some(commit) = &cb.persist {
            let receipt = commit(&self.committed, &self.settings);
            let expected = if receipt.error.is_some() {
                self.committed.clone()
            } else {
                self.settings.clone().normalized()
            };
            self.retain_external(&expected, &receipt.current);
            self.save_error = receipt.error;
            self.settings = receipt.current;
        } else {
            self.settings = self.settings.clone().normalized();
            self.save_error = None
        }
        self.committed = self.settings.clone();
        if self.save_error.is_none()
            && let Some(notify) = &cb.on_settings_changed
        {
            notify(self.settings.clone())
        }
    }
}

type Palette = ResolvedMiniPlayerPalette;

pub(super) fn art_fallback(dark:bool)->Arc<gpui::Image> {
    static DEFAULT: std::sync::LazyLock<Arc<gpui::Image>> = std::sync::LazyLock::new(|| {
        Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Webp,
            include_bytes!(
                "../../../src/renderer/src/assets/images/default-track-cover-light.webp"
            )
            .to_vec(),
        ))
    });
    static DARK:std::sync::LazyLock<Arc<gpui::Image>>=std::sync::LazyLock::new(||Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Webp,include_bytes!("../../../src/renderer/src/assets/images/default-track-cover-dark.webp").to_vec())));
    if dark { DARK.clone() } else { DEFAULT.clone() }
}
pub(super) fn art_frame(edge:f32,radius:f32,profile:&MiniPlayerThemeProfile)->Div {
    let a = &profile.appearance;
    div()
        .size(px(edge))
        .flex_shrink_0()
        .rounded(px(radius))
        .shadow(vec![BoxShadow {
            color: css_to_hsla(&a.shadow_color, 0.62 * a.shadow_strength / 100.),
            offset: point(px(0.), px(14.)),
            blur_radius: px(30.),
            spread_radius: px(-12.),
            inset: false,
        }])

}
fn glyph(name: &str, size: f32, color: Hsla) -> AnyElement {
    phosphor_glyph_svg(name, twilight_theme::ThemeIconFamily::Outline)
        .map(|s| ui_svg_icon(s, px(size), color))
        .unwrap_or_else(|| div().into_any_element())
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn text(value: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div()
        .text_size(px(size))
        .text_color(color)
        .child(value.into())
}
fn audit(el: Div, id: &str) -> Div {
    let id = id.to_string();
    el.relative().child(
        gpui::canvas(
            move |bounds, _, cx| twilight_ui::audit::record(id.clone(), vec![bounds], cx),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}

#[derive(Clone, Copy, Debug)]
enum Num {
    Angle,
    Blur,
    Brightness,
    Saturation,
    Opacity,
    Overlay,
    Surface,
    Glass,
    Radius,
    Border,
    Shadow,
}
impl Num {
    fn data(self, locale: UiLocale) -> (&'static str, &'static str, f32, f32, &'static str) {
        use Num::*;
        match self {
            Angle => ("angle", l(locale, "渐变角度", "Gradient angle"), 0., 360., "°"),
            Blur => ("blur", l(locale, "背景模糊", "Background blur"), 0., 40., "px"),
            Brightness => ("brightness", l(locale, "背景亮度", "Brightness"), 50., 150., "%"),
            Saturation => ("saturation", l(locale, "背景饱和度", "Saturation"), 0., 200., "%"),
            Opacity => ("opacity", l(locale, "背景不透明度", "Bg opacity"), 0., 100., "%"),
            Overlay => ("overlay", l(locale, "遮罩强度", "Overlay"), 0., 90., "%"),
            Surface => ("surface", l(locale, "表面不透明度", "Surface opacity"), 40., 100., "%"),
            Glass => ("glass", l(locale, "毛玻璃", "Frosted glass"), 0., 40., "px"),
            Radius => ("radius", l(locale, "窗口圆角", "Corner radius"), 0., 36., "px"),
            Border => ("border", l(locale, "边框粗细", "Border width"), 0., 3., "px"),
            Shadow => ("shadow", l(locale, "阴影强度", "Shadow"), 0., 100., "%"),
        }
    }
    fn field(self, p: &mut MiniPlayerThemeProfile) -> &mut f32 {
        use Num::*;
        match self {
            Angle => &mut p.background.gradient_angle,
            Blur => &mut p.background.blur,
            Brightness => &mut p.background.brightness,
            Saturation => &mut p.background.saturation,
            Opacity => &mut p.background.opacity,
            Overlay => &mut p.background.overlay_opacity,
            Surface => &mut p.appearance.surface_opacity,
            Glass => &mut p.appearance.glass_blur,
            Radius => &mut p.appearance.corner_radius,
            Border => &mut p.appearance.border_width,
            Shadow => &mut p.appearance.shadow_strength,
        }
    }
}
#[derive(Clone, Copy)]
enum Color {
    Solid,
    Start,
    End,
    Fallback,
    Overlay,
    Accent,
    Primary,
    Muted,
    Border,
}
impl Color {
    fn data(self, locale: UiLocale) -> (&'static str, &'static str) {
        use Color::*;
        match self {
            Solid => ("solid", l(locale, "背景颜色", "Background color")),
            Start => ("start", l(locale, "起始颜色", "Start color")),
            End => ("end", l(locale, "结束颜色", "End color")),
            Fallback => ("fallback", l(locale, "回退颜色", "Fallback color")),
            Overlay => ("overlay", l(locale, "遮罩颜色", "Overlay color")),
            Accent => ("accent", l(locale, "强调颜色", "Accent color")),
            Primary => ("primary", l(locale, "主要文字", "Primary text")),
            Muted => ("muted", l(locale, "次要文字", "Secondary text")),
            Border => ("border", l(locale, "边框颜色", "Border color")),
        }
    }
    fn field(self, p: &mut MiniPlayerThemeProfile) -> &mut String {
        use Color::*;
        match self {
            Solid => &mut p.background.solid_color,
            Start => &mut p.background.gradient_start,
            End => &mut p.background.gradient_end,
            Fallback => &mut p.background.fallback_color,
            Overlay => &mut p.background.overlay_color,
            Accent => &mut p.appearance.accent_color,
            Primary => &mut p.appearance.primary_text_color,
            Muted => &mut p.appearance.muted_text_color,
            Border => &mut p.appearance.border_color,
        }
    }
}
#[derive(Clone, Copy)]
enum Visibility {
    Art,
    Album,
    Eq,
    Time,
    Volume,
    Mode,
    Queue,
}
impl Visibility {
    fn data(self, locale: UiLocale) -> (&'static str, &'static str) {
        use Visibility::*;
        match self {
            Art => ("artwork", l(locale, "专辑封面", "Album cover")),
            Album => ("album", l(locale, "专辑名称", "Album name")),
            Eq => ("equalizer", l(locale, "律动指示", "Equalizer")),
            Time => ("time", l(locale, "时间信息", "Time display")),
            Volume => ("volume", l(locale, "音量控制", "Volume")),
            Mode => ("playMode", l(locale, "播放模式", "Playback mode")),
            Queue => ("queuePosition", l(locale, "队列位置", "Queue position")),
        }
    }
    fn field(self, p: &mut MiniPlayerVisibilitySettings) -> &mut bool {
        use Visibility::*;
        match self {
            Art => &mut p.artwork,
            Album => &mut p.album,
            Eq => &mut p.equalizer,
            Time => &mut p.time,
            Volume => &mut p.volume,
            Mode => &mut p.play_mode,
            Queue => &mut p.queue_position,
        }
    }
}
#[derive(Clone, Copy)]
enum Action {
    Tab(MiniPlayerCustomizerTab),
    Theme(&'static str),
    Kind(MiniPlayerBackgroundKind),
    Fit(MiniPlayerImageFit),
    Layout(MiniPlayerLayoutPreference),
    Toggle(Visibility),
    Accent(MiniPlayerAccentMode),
    Text(MiniPlayerTextMode),
    Color(Color),
    Pick,
    Remove,
    Undo,
    Reset,
    Close,
}
trait EditorHost: std::ops::DerefMut<Target = EditorSession> + Sized + 'static {
    fn callbacks(&self) -> &MiniPlayerCallbacks;
    fn editing(&self) -> bool;
    fn inline(&self) -> bool {
        false
    }
    fn ui_locale(&self, cx: &gpui::App) -> UiLocale {
        ActiveLocaleState::current(cx)
    }
    fn asset_error(&self) -> Option<String> {
        None
    }
    fn finish_action(&mut self, undo: bool, w: &mut Window, cx: &mut Context<Self>);
    fn publish(&mut self) {
        let cb = self.callbacks().clone();
        self.commit(&cb)
    }
    fn editor_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if !self.editing() || self.editor_busy {
            return;
        }
        use Action::*;
        match action {
            Tab(tab) => {
                self.customizer_tab = tab;
                cx.notify();
                return;
            }
            Theme(id) => self.settings.active_style_id = id.into(),
            Kind(k) => {
                if k == MiniPlayerBackgroundKind::Image
                    && self
                        .settings
                        .active_profile()
                        .background
                        .image_url
                        .is_empty()
                {
                    self.settings.active_profile_mut().background.kind =
                        MiniPlayerBackgroundKind::Solid;
                    self.publish();
                    if self.save_error.is_some() {
                        cx.notify();
                        return;
                    }
                    self.pick_editor_image(cx);
                    return;
                }
                self.settings.active_profile_mut().background.kind = k;
            }
            Fit(v) => self.settings.active_profile_mut().background.image_fit = v,
            Layout(v) => self.settings.active_profile_mut().layout_preference = v,
            Toggle(key) => {
                let v = key.field(&mut self.settings.active_profile_mut().visibility);
                *v = !*v;
            }
            Accent(v) => self.settings.active_profile_mut().appearance.accent_mode = v,
            Text(v) => self.settings.active_profile_mut().appearance.text_mode = v,
            Color(key) => {
                self.pick_editor_color(key, w, cx);
                return;
            }
            Pick => {
                self.pick_editor_image(cx);
                return;
            }
            Remove => {
                let b = &mut self.settings.active_profile_mut().background;
                b.image_url.clear();
                b.kind = MiniPlayerBackgroundKind::Solid;
            }
            Undo => {
                self.finish_action(true, w, cx);
                return;
            }
            Reset => {
                let style = self.settings.active_style_id.clone();
                self.settings
                    .profiles
                    .insert(style.clone(), MiniPlayerThemeProfile::built_in(&style));
            }
            Close => {
                self.finish_action(false, w, cx);
                return;
            }
        }
        self.publish();
        cx.notify();
    }
    fn editor_num(&mut self, k: Num, value: f32, committed: bool, cx: &mut Context<Self>) {
        if !self.editing() || self.editor_busy {
            return;
        }
        let (_, _, lo, hi, _) = k.data(UiLocale::ZhCn);
        *k.field(self.settings.active_profile_mut()) = value.round().clamp(lo, hi);
        if committed {
            self.publish();
        }
        cx.notify();
    }
    fn pick_editor_image(&mut self, cx: &mut Context<Self>) {
        let locale = self.ui_locale(cx);
        let Some(import) = self.callbacks().import_image.clone() else {
            self.save_error = Some(
                l(
                    locale,
                    "未连接背景图片缓存",
                    "Background image cache not connected",
                )
                .into(),
            );
            cx.notify();
            return;
        };
        let epoch = self.editor_epoch;
        let style = self.settings.active_style_id.clone();
        self.editor_busy = true;
        cx.notify();
        let chosen = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(l(locale, "选择背景图片", "Choose background image").into()),
        });
        cx.spawn(async move |this, cx| {
            let result = match chosen.await {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                    let path = paths.remove(0);
                    cx.background_executor()
                        .spawn(async move { import(&path).map(Some) })
                        .await
                }
                Ok(Ok(_)) => Ok(None),
                Ok(Err(e)) => Err(e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = this.update(cx, |this, cx| {
                if this.editor_epoch != epoch || this.settings.active_style_id != style {
                    return;
                }
                this.editor_busy = false;
                match result {
                    Ok(Some(uri)) => {
                        let bg = &mut this.settings.active_profile_mut().background;
                        bg.image_url = uri;
                        bg.kind = MiniPlayerBackgroundKind::Image;
                        this.publish();
                    }
                    Ok(None) => {}
                    Err(e) => this.save_error = Some(e),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn pick_editor_color(&mut self, k: Color, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            let Some(hwnd) = extract_win32_hwnd(w) else {
                return;
            };
            let raw = hwnd.0 as isize;
            let seed = k.field(&mut self.settings.active_profile()).clone();
            let style = self.settings.active_style_id.clone();
            let epoch = self.editor_epoch;
            let win32_locale = match self.ui_locale(cx) {
                UiLocale::ZhCn => twilight_win32::Win32Locale::ZhCn,
                UiLocale::EnUs => twilight_win32::Win32Locale::EnUs,
            };
            self.editor_busy = true;
            cx.notify();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        crate::common::choose_rgb_color_for_locale(raw, &seed, win32_locale)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.editor_epoch != epoch || this.settings.active_style_id != style {
                        return;
                    }
                    this.editor_busy = false;
                    match result {
                        Ok(Some(hex)) => {
                            *k.field(this.settings.active_profile_mut()) = hex;
                            this.publish();
                        }
                        Ok(None) => {}
                        Err(e) => this.save_error = Some(e),
                    }
                    cx.notify()
                });
            })
            .detach();
        }
    }
    fn render_panel(&self, width: f32, pal: &Palette, cx: &mut Context<Self>) -> Div {
        let locale = self.ui_locale(cx);
        let c = Controls {
            pal,
            cx,
            busy: self.editor_busy,
            locale,
        };
        let tab = self.customizer_tab;
        let mut tabs = row()
            .h(px(46.))
            .flex_shrink_0()
            .w_full()
            .px(px(8.))
            .gap(px(4.))
            .border_b_1()
            .border_color(pal.hairline);
        for (id, key, label, icon) in [
            ("theme", MiniPlayerCustomizerTab::Theme, l(locale, "主题", "Theme"), "swatches"),
            (
                "background",
                MiniPlayerCustomizerTab::Background,
                l(locale, "背景", "Background"),
                "image",
            ),
            (
                "appearance",
                MiniPlayerCustomizerTab::Appearance,
                l(locale, "外观", "Style"),
                "sliders-horizontal",
            ),
            ("layout", MiniPlayerCustomizerTab::Layout, l(locale, "布局", "Layout"), "layout"),
        ] {
            let on = key == tab;
            let fg = if on { pal.accent } else { pal.muted };
            tabs = tabs.child(
                c.button(
                    &format!("mp-editor-tab-{id}"),
                    label,
                    Action::Tab(key),
                    row()
                        .flex_1()
                        .h(px(34.))
                        .justify_center()
                        .gap(px(4.))
                        .rounded(px(6.))
                        .when(on, |e| e.bg(pal.text.opacity(0.08)))
                        .child(glyph(icon, 14., fg))
                        .child(text(label, 11., fg)),
                    Some(on),
                    Role::Tab,
                ),
            )
        }
        col()
            .when(!self.inline(), |d| {
                d.w(px(width))
                    .rounded_tr(px(pal.corner_radius)).rounded_br(px(pal.corner_radius))
                    .flex_shrink_0()
                    .h_full()
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(pal.hairline)
                    .bg(Hsla {
                        a: 0.96,
                        ..pal.surface_bg
                    })
                    .on_scroll(|_, _, cx| cx.stop_propagation())
            })
            .when(self.inline(), |d| {
                d.w_full().px(px(12.)).pt(px(8.)).gap(px(12.))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .h(px(42.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .w_full()
                    .justify_between()
                    .border_b_1()
                    .border_color(pal.hairline)
                    .child(
                        text(l(locale, "独立迷你窗口", "Mini Player"), 13., pal.text)
                            .font_weight(FontWeight::BOLD),
                    )
                    .when(!self.inline(), |d| {
                        d.child(
                            c.button(
                                "mp-cust-done",
                                l(locale, "关闭自定义面板", "Close customization"),
                                Action::Close,
                                row()
                                    .size(px(28.))
                                    .rounded(px(6.))
                                    .justify_center()
                                    .child(glyph("x", 15., pal.muted)),
                                None,
                                Role::Button,
                            ),
                        )
                    }),
            )
            .child(tabs)
            .child(
                div()
                    .id(format!("mp-editor-scroll-{tab:?}"))
                    .w_full()
                    .when(!self.inline(), |v| v.flex_1().min_h_0().overflow_y_scroll())
                    .child(c.body(tab, &self.settings, self.callbacks().resolve_image.as_ref())),
            )
            .when_some(
                self.save_error.clone().or_else(|| self.asset_error()),
                |d, e| {
                    d.child(
                        text(e, 10., css_to_hsla("#db5263", 1.))
                            .px(px(12.))
                            .py(px(6.)),
                    )
                },
            )
            .child(
                row()
                    .w_full()
                    .flex_shrink_0()
                    .h(px(47.))
                    .border_t_1()
                    .border_color(pal.hairline)
                    .justify_end()
                    .gap(px(6.))
                    .px(px(10.))
                    .child(c.small(
                        "mp-undo",
                        l(locale, "撤销本次", "Undo"),
                        "arrow-counter-clockwise",
                        Action::Undo,
                    ))
                    .child(c.small(
                        "mp-reset",
                        l(locale, "恢复默认", "Reset"),
                        "clock-counter-clockwise",
                        Action::Reset,
                    )),
            )
    }
}
struct Controls<'a, 'b, V: EditorHost> {
    pal: &'a Palette,
    cx: &'a Context<'b, V>,
    busy: bool,
    locale: UiLocale,
}
impl<V: EditorHost> Controls<'_, '_, V> {
    fn button(
        &self,
        id: &str,
        label: &str,
        action: Action,
        el: Div,
        selected: Option<bool>,
        role: Role,
    ) -> Stateful<Div> {
        let p = self.pal;
        let enabled = !self.busy;
        let ring = p.accent;
        let hover = p.text.opacity(0.08);
        audit(el, id)
            .id(id.to_string())
            .role(role)
            .aria_label(label.to_owned())
            .when_some(selected, |e, on| e.aria_toggled(on.into()))
            .when(enabled, |e| {
                e.focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .focus_visible(move |s| s.border_1().border_color(ring))
                    .on_click(
                        self.cx
                            .listener(move |this, _, w, cx| this.editor_action(action, w, cx)),
                    )
            })
    }
    fn small(&self, id: &str, label: &str, name: &str, action: Action) -> AnyElement {
        self.button(
            id,
            label,
            action,
            row()
                .h(px(30.))
                .px(px(10.))
                .justify_center()
                .gap(px(6.))
                .rounded(px(6.))
                .bg(self.pal.text.opacity(0.08))
                .child(glyph(name, 13., self.pal.muted))
                .child(text(label.to_owned(), 10., self.pal.text)),
            None,
            Role::Button,
        )
        .into_any_element()
    }
    fn choices(&self, items: &[(&str, &str, &str, Action, bool)]) -> Div {
        let mut controls = row()
            .w_full()
            .gap(px(3.))
            .p(px(3.))
            .rounded(px(8.))
            .border_1()
            .border_color(self.pal.hairline)
            .bg(self.pal.text.opacity(0.08));
        for &(id, label, icon, action, on) in items {
            let fg = if on { self.pal.accent } else { self.pal.muted };
            controls = controls.child(
                self.button(
                    id,
                    label,
                    action,
                    row()
                        .flex_1()
                        .min_w_0()
                        .h(px(30.))
                        .justify_center()
                        .gap(px(3.))
                        .rounded(px(6.))
                        .bg(if on {
                            self.pal.accent.opacity(0.18)
                        } else {
                            Hsla::transparent_black()
                        })
                        .when(!icon.is_empty(), |d| d.child(glyph(icon, 13., fg)))
                        .child(text(label.to_owned(), 10., fg)),
                    Some(on),
                    Role::RadioButton,
                ),
            );
        }
        controls
    }
    fn swatch(&self, key: Color, p: &mut MiniPlayerThemeProfile) -> Div {
        let (id, label) = key.data(self.locale);
        let value = key.field(p).clone();
        row()
            .w_full()
            .justify_between()
            .child(text(label, 11., self.pal.text).flex_1())
            .child(
                self.button(
                    &format!("mp-color-{id}"),
                    label,
                    Action::Color(key),
                    row()
                        .w(px(30.))
                        .h(px(26.))
                        .p(px(3.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(self.pal.hairline)
                        .child(div().size_full().bg(css_to_hsla(&value, 1.))),
                    None,
                    Role::Button,
                ),
            )
            .child(
                text(value, 9., self.pal.muted)
                    .w(px(70.))
                    .text_right()
                    .truncate(),
            )
    }
    fn number(&self, key: Num, p: &mut MiniPlayerThemeProfile) -> Div {
        let (id, label, lo, hi, unit) = key.data(self.locale);
        let value = *key.field(p);
        let weak = self.cx.weak_entity();
        let sid = format!("mp-slider-{id}");
        let range = audit(div().flex_1().min_w(px(80.)), &sid)
            .id(sid.clone())
            .role(Role::Slider)
            .aria_label(label)
            .focusable()
            .tab_stop(true)
            .on_key_down(
                self.cx
                    .listener(move |this, e: &gpui::KeyDownEvent, w, cx| {
                        let v = match e.keystroke.key.as_str() {
                            "left" | "down" => value - 1.,
                            "right" | "up" => value + 1.,
                            "home" => lo,
                            "end" => hi,
                            _ => return,
                        };
                        this.editor_num(key, v, true, cx);
                        w.prevent_default();
                        cx.stop_propagation()
                    }),
            )
            .child(
                BohrSlider::new(format!("{sid}-track"), value.into(), lo.into(), hi.into())
                    .step(1.)
                    .colors(
                        self.pal.accent,
                        self.pal.text.opacity(0.18),
                        self.pal.accent,
                    )
                    .on_change(move |v, done, _, cx| {
                        let _ =
                            weak.update(cx, |this, cx| this.editor_num(key, v as f32, done, cx));
                    }),
            );
        row()
            .w_full()
            .gap(px(8.))
            .child(text(label, 11., self.pal.text).w(px(if self.locale.is_en() { 112. } else { 92. })))
            .child(range)
            .child(
                text(format!("{value:.0}{unit}"), 9., self.pal.muted)
                    .w(px(38.))
                    .text_right(),
            )
    }
    fn color_modes(&self, label: &str, options: &[(&str, &str, &str, Action, bool)]) -> Div {
        row()
            .w_full()
            .gap(px(8.))
            .child(
                text(label.to_owned(), 11., self.pal.text)
                    .w(px(if self.locale.is_en() { 86. } else { 78. })),
            )
            .child(div().flex_1().child(self.choices(options)))
    }
    fn body(
        &self,
        tab: MiniPlayerCustomizerTab,
        settings: &MiniPlayerSettings,
        resolve: Option<&Arc<MiniImagePath>>,
    ) -> Div {
        let mut p = settings.active_profile();
        let mut section = col().w_full().gap(px(10.)).p(px(12.));
        let pal = self.pal;
        let locale = self.locale;
        match tab {
            MiniPlayerCustomizerTab::Theme => {
                for (id, style, name) in [
                    (
                        "mp-style-aurora",
                        DEFAULT_MINI_PLAYER_STYLE_ID,
                        l(locale, "暮光玻璃", "Aurora Glass"),
                    ),
                    (
                        "mp-style-porcelain",
                        PORCELAIN_MINI_PLAYER_STYLE_ID,
                        l(locale, "月白", "Porcelain"),
                    ),
                ] {
                    let on = settings.active_style_id == style;
                    let bg = MiniPlayerThemeProfile::built_in(style)
                        .background
                        .fallback_color;
                    section = section.child(
                        self.button(
                            id,
                            name,
                            Action::Theme(style),
                            row()
                                .w_full()
                                .h(px(44.))
                                .px(px(10.))
                                .gap(px(10.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(if on {
                                    pal.accent.opacity(0.5)
                                } else {
                                    Hsla::transparent_black()
                                })
                                .bg(pal.text.opacity(0.08))
                                .child(
                                    div()
                                        .size(px(26.))
                                        .rounded(px(6.))
                                        .bg(css_to_hsla(&bg, 1.))
                                        .border_1()
                                        .border_color(pal.hairline),
                                )
                                .child(
                                    text(name, 13., pal.text)
                                        .flex_1()
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .when(on, |e| e.child(glyph("check", 14., pal.accent))),
                            Some(on),
                            Role::RadioButton,
                        ),
                    )
                }
            }
            MiniPlayerCustomizerTab::Background => {
                use MiniPlayerBackgroundKind::*;
                let kind = p.background.kind;
                section = section.child(self.choices(&[
                    (
                        "mp-bg-solid",
                        l(locale, "纯色", "Solid"),
                        "square",
                        Action::Kind(Solid),
                        kind == Solid,
                    ),
                    (
                        "mp-bg-gradient",
                        l(locale, "渐变", "Gradient"),
                        "gradient",
                        Action::Kind(Gradient),
                        kind == Gradient,
                    ),
                    (
                        "mp-bg-cover",
                        l(locale, "封面", "Cover"),
                        "vinyl-record",
                        Action::Kind(Cover),
                        kind == Cover,
                    ),
                    (
                        "mp-bg-image",
                        l(locale, "图片", "Image"),
                        "image-square",
                        Action::Kind(Image),
                        kind == Image,
                    ),
                ]));
                if kind == Cover {
                    return section.child(
                        text(
                            l(
                                locale,
                                "封面背景沿用歌词页的模糊、暗色遮罩与封面取色效果。",
                                "Cover background reuses the lyrics view blur, dark overlay, and cover palette.",
                            ),
                            12.,
                            pal.muted,
                        )
                        .line_height(px(18.)),
                    );
                }
                match kind {
                    Solid => section = section.child(self.swatch(Color::Solid, &mut p)),
                    Gradient => {
                        section = section
                            .child(self.swatch(Color::Start, &mut p))
                            .child(self.swatch(Color::End, &mut p))
                    }
                    Image => {
                        let path = resolve.and_then(|f| f(&p.background.image_url));
                        section = section
                            .child(
                                row()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .w(px(42.))
                                            .h(px(32.))
                                            .rounded(px(6.))
                                            .overflow_hidden()
                                            .bg(pal.text.opacity(0.08))
                                            .when_some(path, |v, path| {
                                                v.child(
                                                    gpui::img(path)
                                                        .size_full()
                                                        .object_fit(gpui::ObjectFit::Cover),
                                                )
                                            }),
                                    )
                                    .child(div().flex_1().child(self.small(
                                        "mp-image-pick",
                                        l(locale, "更换图片", "Change image"),
                                        "image-square",
                                        Action::Pick,
                                    )))
                                    .child(
                                        self.button(
                                            "mp-image-remove",
                                            l(locale, "移除背景图片", "Remove background image"),
                                            Action::Remove,
                                            row()
                                                .size(px(28.))
                                                .justify_center()
                                                .child(glyph("trash", 14., pal.text)),
                                            None,
                                            Role::Button,
                                        ),
                                    ),
                            )
                            .child(self.choices(&[
                                (
                                    "mp-image-cover",
                                    l(locale, "填满", "Fill"),
                                    "",
                                    Action::Fit(MiniPlayerImageFit::Cover),
                                    p.background.image_fit == MiniPlayerImageFit::Cover,
                                ),
                                (
                                    "mp-image-contain",
                                    l(locale, "完整", "Fit"),
                                    "",
                                    Action::Fit(MiniPlayerImageFit::Contain),
                                    p.background.image_fit == MiniPlayerImageFit::Contain,
                                ),
                            ]));
                    }
                    Cover => unreachable!(),
                }
                section = section
                    .child(self.swatch(Color::Fallback, &mut p))
                    .child(self.swatch(Color::Overlay, &mut p));
                if kind == Gradient {
                    section = section.child(self.number(Num::Angle, &mut p))
                }
                for k in [
                    Num::Blur,
                    Num::Brightness,
                    Num::Saturation,
                    Num::Opacity,
                    Num::Overlay,
                ] {
                    section = section.child(self.number(k, &mut p))
                }
            }
            MiniPlayerCustomizerTab::Appearance => {
                let cover = p.background.kind == MiniPlayerBackgroundKind::Cover;
                if cover {
                    section = section.child(
                        text(
                            l(
                                locale,
                                "背景和文字明暗随封面自动调整，强调色跟随封面取色。",
                                "Background and text contrast adapt to the cover automatically, with accent color following cover art.",
                            ),
                            12.,
                            pal.muted,
                        )
                        .line_height(px(18.)),
                    )
                } else {
                    let custom = p.appearance.accent_mode == MiniPlayerAccentMode::Custom;
                    section = section.child(self.color_modes(
                        l(locale, "强调色", "Accent"),
                        &[
                            (
                                "mp-accent-track",
                                l(locale, "跟随封面", "Cover"),
                                "",
                                Action::Accent(MiniPlayerAccentMode::Track),
                                !custom,
                            ),
                            (
                                "mp-accent-custom",
                                l(locale, "自定义", "Custom"),
                                "",
                                Action::Accent(MiniPlayerAccentMode::Custom),
                                custom,
                            ),
                        ],
                    ));
                    if custom {
                        section = section.child(self.swatch(Color::Accent, &mut p))
                    }
                    let custom = p.appearance.text_mode == MiniPlayerTextMode::Custom;
                    section = section.child(self.color_modes(
                        l(locale, "文字颜色", "Text color"),
                        &[
                            (
                                "mp-text-auto",
                                l(locale, "自动", "Auto"),
                                "",
                                Action::Text(MiniPlayerTextMode::Auto),
                                !custom,
                            ),
                            (
                                "mp-text-custom",
                                l(locale, "自定义", "Custom"),
                                "",
                                Action::Text(MiniPlayerTextMode::Custom),
                                custom,
                            ),
                        ],
                    ));
                    if custom {
                        section = section
                            .child(self.swatch(Color::Primary, &mut p))
                            .child(self.swatch(Color::Muted, &mut p))
                    }
                }
                section = section.child(self.swatch(Color::Border, &mut p));
                if !cover {
                    section = section.child(self.number(Num::Surface, &mut p))
                }
                for k in [Num::Glass, Num::Radius, Num::Border, Num::Shadow] {
                    section = section.child(self.number(k, &mut p))
                }
            }
            MiniPlayerCustomizerTab::Layout => {
                use MiniPlayerLayoutPreference::*;
                section = section.child(self.choices(&[
                    (
                        "mp-layout-auto",
                        l(locale, "自动", "Auto"),
                        "",
                        Action::Layout(Auto),
                        p.layout_preference == Auto,
                    ),
                    (
                        "mp-layout-compact",
                        l(locale, "条形", "Strip"),
                        "",
                        Action::Layout(Compact),
                        p.layout_preference == Compact,
                    ),
                    (
                        "mp-layout-standard",
                        l(locale, "卡片", "Card"),
                        "",
                        Action::Layout(Standard),
                        p.layout_preference == Standard,
                    ),
                    (
                        "mp-layout-wide",
                        l(locale, "舞台", "Stage"),
                        "",
                        Action::Layout(Wide),
                        p.layout_preference == Wide,
                    ),
                    (
                        "mp-layout-poster",
                        l(locale, "海报", "Poster"),
                        "",
                        Action::Layout(Poster),
                        p.layout_preference == Poster,
                    ),
                ]));
                for k in [
                    Visibility::Art,
                    Visibility::Album,
                    Visibility::Eq,
                    Visibility::Time,
                    Visibility::Volume,
                    Visibility::Mode,
                    Visibility::Queue,
                ] {
                    let (id, label) = k.data(locale);
                    let on = *k.field(&mut p.visibility);
                    section = section.child(
                        self.button(
                            &format!("mp-show-{id}"),
                            label,
                            Action::Toggle(k),
                            row()
                                .h(px(30.))
                                .w_full()
                                .px(px(2.))
                                .justify_between()
                                .child(text(label, 11., pal.text))
                                .child(
                                    row().w(px(34.)).justify_center().child(
                                        row()
                                            .size(px(16.))
                                            .rounded(px(3.))
                                            .justify_center()
                                            .border_1()
                                            .border_color(if on {
                                                pal.accent
                                            } else {
                                                pal.hairline
                                            })
                                            .when(on, |d| {
                                                d.bg(pal.accent).child(glyph(
                                                    "check",
                                                    13.,
                                                    pal.inverted_play_icon_color(),
                                                ))
                                            }),
                                    ),
                                ),
                            Some(on),
                            Role::CheckBox,
                        ),
                    )
                }
            }
        }
        section
    }
}

impl EditorHost for MiniPlayerWindow {
    fn callbacks(&self) -> &MiniPlayerCallbacks {
        &self.callbacks
    }
    fn editing(&self) -> bool {
        self.customizer_open
    }
    fn ui_locale(&self, cx: &gpui::App) -> UiLocale {
        resolve_window_locale(cx, self.state.locale)
    }
    fn asset_error(&self) -> Option<String> {
        self.material.error.clone()
    }
    fn finish_action(&mut self, undo: bool, w: &mut Window, cx: &mut Context<Self>) {
        if undo {
            self.undo_customization();
            if !self.customizer_open {
                self.place_bounds(self.settings.resolve_bounds(self.work_area), w, cx);
                if let Some(focus) = &self.focus_handle {
                    w.focus(focus, cx);
                }
            }
        } else {
            let r = self.set_customizer_open(false);
            self.place_bounds(r, w, cx);
            if !self.customizer_open
                && let Some(focus) = &self.focus_handle
            {
                w.focus(focus, cx);
            }
        }
        cx.notify();
    }
}
pub struct InlineMiniEditor {
    prefs: EditorSession,
    callbacks: MiniPlayerCallbacks,
    expanded: bool,
    pub anchors: Option<twilight_ui::workspaces::settings_workspace::SettingsAnchors>,
}
impl std::ops::Deref for InlineMiniEditor {
    type Target = EditorSession;
    fn deref(&self) -> &EditorSession {
        &self.prefs
    }
}
impl std::ops::DerefMut for InlineMiniEditor {
    fn deref_mut(&mut self) -> &mut EditorSession {
        &mut self.prefs
    }
}
impl InlineMiniEditor {
    pub fn new(settings: MiniPlayerSettings, cb: MiniPlayerCallbacks) -> Self {
        let mut prefs = EditorSession::new(settings);
        prefs.undo_settings = Some(prefs.settings.clone());
        Self {
            prefs,
            callbacks: cb,
            expanded: true,
            anchors: None,
        }
    }
    pub fn set_anchors(
        &mut self,
        anchors: twilight_ui::workspaces::settings_workspace::SettingsAnchors,
    ) {
        self.anchors = Some(anchors);
    }
    pub fn expand(&mut self) {
        if !self.expanded {
            self.expanded = true;
            self.begin_session();
        }
    }
    pub fn reveal(&mut self, anchor: &str) {
        if matches!(anchor, "mini-player" | "mini-taskbar") {
            self.expand();
        }
    }
    pub fn begin_session(&mut self) {
        self.editor_epoch += 1;
        self.editor_busy = false;
        self.undo_settings = Some(self.settings.clone());
        self.customizer_tab = MiniPlayerCustomizerTab::Theme;
        self.save_error = None;
    }
}
impl EditorHost for InlineMiniEditor {
    fn callbacks(&self) -> &MiniPlayerCallbacks {
        &self.callbacks
    }
    fn editing(&self) -> bool {
        self.expanded
    }
    fn inline(&self) -> bool {
        true
    }
    fn finish_action(&mut self, undo: bool, _: &mut Window, cx: &mut Context<Self>) {
        if undo && let Some(prev) = self.undo_settings.clone() {
            self.settings = prev;
            self.publish()
        }
        cx.notify();
    }
}
impl Render for InlineMiniEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let base = twilight_ui::ActiveThemeState::global(cx);
        let mut pal = resolve_mini_player_palette(
            &self.settings.active_profile(),
            DEFAULT_DOMINANT_COLOR,
            None,
            ExperienceWindowTheme::default(),
        );
        let dark = base.palette.is_dark;
        pal.text = css_to_hsla(if dark { "#f2f0ea" } else { "#1b2034" }, 1.);
        pal.muted = css_to_hsla(if dark { "#aaa9b0" } else { "#656a7b" }, 1.);
        pal.hairline = pal.text.opacity(0.13);
        pal.accent = base.palette.primary;
        let on = self.settings.show_in_taskbar;
        let header=col()
            .w_full()
            .gap(px(6.))
            .child(
                audit(row().py(px(11.)).gap(px(10.)), "settings-mini-disclosure")
                    .id("settings-mini-disclosure")
                    .role(Role::Button)
                    .aria_label(l(locale, "迷你播放器", "Mini Player"))
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .child(
                        col()
                            .flex_1()
                            .gap(px(3.))
                            .child(
                                text(l(locale, "迷你播放器", "Mini Player"), 14., pal.text)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(text(
                                l(
                                    locale,
                                    "自定义迷你播放器窗口的主题、背景与布局。",
                                    "Customize theme, background, and layout for the Mini Player window.",
                                ),
                                12.,
                                pal.muted,
                            )),
                    )
                    .child(text(if self.expanded { "⌃" } else { "⌄" }, 13., pal.muted))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.editor_busy {
                            return;
                        }
                        if this.expanded {
                            if this.settings != this.committed {
                                this.publish()
                            }
                            if this.save_error.is_none() {
                                this.expanded = false
                            }
                        } else {
                            this.expanded = true;
                            this.begin_session()
                        }
                        cx.notify()
                    })),
            )
            ;
        let body=self.expanded.then(|| {
                let taskbar_row = row()
                    .w_full()
                    .gap(px(12.))
                    .py(px(10.))
                    .child(
                        col()
                            .flex_1()
                            .gap(px(3.))
                            .child(text(
                                l(locale, "迷你播放器显示在任务栏", "Show Mini Player in taskbar"),
                                13.,
                                pal.text,
                            ))
                            .child(text(
                                l(
                                    locale,
                                    "开启后可从任务栏独立唤回迷你播放器；关闭后仅剩下悬浮小窗。",
                                    "When enabled, Mini Player can be restored from the taskbar independently; when disabled, it stays a floating window only.",
                                ),
                                12.,
                                pal.muted,
                            )),
                    )
                    .child(
                        audit(
                            row()
                                .w(px(38.))
                                .h(px(22.))
                                .px(px(3.))
                                .rounded_full()
                                .bg(if on {
                                    pal.accent
                                } else {
                                    pal.text.opacity(0.26)
                                })
                                .when(on, |v| v.justify_end())
                                .child(div().size(px(16.)).rounded_full().bg(gpui::white())),
                            "settings-mini-taskbar",
                        )
                        .id("settings-mini-taskbar")
                        .role(Role::Switch)
                        .aria_label(l(locale, "迷你播放器显示在任务栏", "Show Mini Player in taskbar"))
                        .aria_toggled(on.into())
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.show_in_taskbar = !this.settings.show_in_taskbar;
                            this.publish();
                            cx.notify()
                        })),
                    );
                let taskbar_row = if let Some(anchors) = &self.anchors {
                    anchors.wrap("mini-taskbar", taskbar_row)
                } else {
                    taskbar_row
                };
                col().w_full().gap(px(6.)).child(taskbar_row).child(self.render_panel(0., &pal, cx)).into_any_element()
            });
        if let Some(a)=&self.anchors{header.child(a.disclosure("mini-player-content",body))}else{header.children(body)}
    }
}

impl MiniPlayerWindow {
    pub(super) fn render_customizer_panel(
        &self,
        width: f32,
        p: &ResolvedMiniPlayerPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        self.render_panel(width, p, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_undo_keeps_external_geometry_and_disjoint_skin_edits() {
        let initial = MiniPlayerSettings::default();
        let mut editor = EditorSession::new(initial.clone());
        editor.undo_settings = Some(initial.clone());
        editor.settings.active_style_id = "porcelain".into();
        editor.commit(&MiniPlayerCallbacks::default());
        let mut other = editor.settings.clone();
        other.window_x = 72;
        other.active_profile_mut().background.gradient_angle = 78.;
        editor.accept(&other);
        let undo = editor.undo_settings.as_ref().unwrap();
        assert_eq!(undo.active_style_id, initial.active_style_id);
        assert_eq!(undo.window_x, 72);
        assert_eq!(undo.profiles["porcelain"].background.gradient_angle, 78.);
    }
    #[test]
    fn only_portable_background_assets_survive_normalization() {
        let mut s = MiniPlayerSettings::default().active_profile();
        for bad in [
            "untitled.png",
            "file:///C:/photo.png",
            "background://../foreign.jpg",
            "background://123a.png",
            "background://123456789012345678901234.svg",
        ] {
            s.background.image_url = bad.into();
            s.background.kind = MiniPlayerBackgroundKind::Image;
            let normalized = s.clone().normalized();
            assert!(normalized.background.image_url.is_empty());
            assert_eq!(normalized.background.kind, MiniPlayerBackgroundKind::Solid);
        }
        s.background.image_url = "background://ABCDEfab1234567890abcdef.webp".into();
        assert_eq!(s.clone().normalized().background, s.background);
    }
}
