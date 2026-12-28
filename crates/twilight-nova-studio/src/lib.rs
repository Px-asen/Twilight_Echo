//! Nova 自定义主题: the editor for the Nova print language ([`NovaLook`]), the window
//! background and wallpaper under its paper, and the now-playing stage and lyrics.
//!
//! Every change applies to the whole app at once: colours are folded into the theme
//! tokens, everything else is published to `twilight_ui::nova` for the hand-drawn pages.
//! Discrete edits save straight away; a slider saves when it is let go. Undo and redo
//! walk the edits made since the page opened.

pub mod background_assets;
mod view;

use gpui::{AnyView, App, BorrowAppContext, ClipboardItem, Context, Entity, Render, SharedString};
use serde_json::json;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use twilight_core::{NowPlayingBackground, NowPlayingFluidSettings, TwilightRuntime};
use twilight_pages::playing_music::{ALL_LYRICS_STYLE_TARGETS, LyricsAlign, LyricsAppearanceSettings};
use twilight_theme::{
    AppBackgroundColorPair, AppBackgroundEffect, AppBackgroundKind, AppBackgroundPage, AppBackgroundPageOverride, AppBackgroundSettings,
    LiquidGlassSettings, MAX_NOVA_LOOK_PRESETS, NovaAccentSource, NovaLook, NovaLookPreset, SurfaceMaterial, built_in_nova_looks,
};
use twilight_ui::ActiveThemeState;

/// The editor's categories, in rail order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Looks,
    Colour,
    Backdrop,
    Layout,
    Type,
    Print,
    Shape,
    Sidebar,
    Stage,
    Bar,
    LiquidGlass,
    Motion,
}

impl Section {
    pub const ALL: [Section; 12] = [
        Section::Looks,
        Section::Colour,
        Section::Backdrop,
        Section::Layout,
        Section::Type,
        Section::Print,
        Section::Shape,
        Section::Sidebar,
        Section::Stage,
        Section::Bar,
        Section::LiquidGlass,
        Section::Motion,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Section::Looks => "looks",
            Section::Colour => "colour",
            Section::Backdrop => "backdrop",
            Section::Layout => "layout",
            Section::Type => "type",
            Section::Print => "print",
            Section::Shape => "shape",
            Section::Sidebar => "sidebar",
            Section::Stage => "stage",
            Section::Bar => "bar",
            Section::LiquidGlass => "liquid-glass",
            Section::Motion => "motion",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Looks => "外观预设",
            Section::Colour => "配色",
            Section::Backdrop => "背景与壁纸",
            Section::Layout => "排版",
            Section::Type => "文字",
            Section::Print => "印刷网点",
            Section::Shape => "形状与线条",
            Section::Sidebar => "侧边栏",
            Section::Stage => "播放页与歌词",
            Section::Bar => "播放栏",
            Section::LiquidGlass => "液态玻璃 · Beta",
            Section::Motion => "动效",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Section::Looks => "从一套成品外观开始，或把调好的外观存下来随时切换。",
            Section::Colour => "纸色、墨色和强调色，以及封面颜色渗进页面的程度。",
            Section::Backdrop => "给窗口换一张壁纸或一块底色，调模糊、亮度和取景，再决定纸面透出多少。",
            Section::Layout => "内容区的宽度、页边距和区块间距，列表行高、封面和侧边栏的尺寸。",
            Section::Type => "标题与正文的字体、数字与西文字体，以及字号、行距和字重。",
            Section::Print => "Nova 用半色调网点印出色块和高光，可以调大小和疏密，也可以关掉。",
            Section::Shape => "卡片、封面和按钮的圆角，以及分隔线的浓淡。",
            Section::Sidebar => "侧边栏的底色，和选中项下面那块标记的样式。",
            Section::Stage => "全屏播放页的背景，歌词的字号、对齐和滚动效果，以及封面的大小。",
            Section::Bar => "底部播放栏的形状、布局和显示行为。",
            Section::LiquidGlass => "调整全局材质、导航栏、播放栏和玻璃光学参数。",
            Section::Motion => "动画的快慢、页面入场编排和常驻的环境动画。",
        }
    }
}

/// Which colour the inline picker edits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Swatch {
    Paper,
    Ink,
    Accent,
    /// The window background's solid colour, in the scope being edited.
    Backdrop,
}

impl Swatch {
    pub fn label(self) -> &'static str {
        match self {
            Swatch::Paper => "纸色",
            Swatch::Ink => "墨色",
            Swatch::Accent => "强调色",
            Swatch::Backdrop => "背景色",
        }
    }
}

/// The full-screen player's settings the editor owns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    pub backdrop: NowPlayingBackground,
    pub fluid: NowPlayingFluidSettings,
    pub lyrics: LyricsAppearanceSettings,
}

/// Everything one undo step restores.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snap {
    pub look: NovaLook,
    pub bg: AppBackgroundSettings,
    pub stage: Stage,
    pub surface_material: SurfaceMaterial,
    pub liquid_glass: LiquidGlassSettings,
}

/// The background a scope shows, and whether a page scope still follows the global one.
pub(crate) fn scope_pair(bg: &AppBackgroundSettings, scope: Option<AppBackgroundPage>) -> (&AppBackgroundColorPair, bool) {
    match scope {
        None => (&bg.global, false),
        Some(page) => match bg.pages.get(&page) {
            Some(o) if !o.inherit => (&o.base, false),
            _ => (&bg.global, true),
        },
    }
}

/// The background a scope edits; a page scope stops following the global one.
pub(crate) fn scope_pair_mut(bg: &mut AppBackgroundSettings, scope: Option<AppBackgroundPage>) -> &mut AppBackgroundColorPair {
    match scope {
        None => &mut bg.global,
        Some(page) => {
            let global = bg.global.clone();
            let o = bg.pages.entry(page).or_insert_with(|| AppBackgroundPageOverride { base: global.clone(), inherit: true });
            if o.inherit {
                o.base = global;
                o.inherit = false;
            }
            &mut o.base
        }
    }
}

/// The wallpaper effect a scope shows for a tone.
pub(crate) fn effect_of(pair: &AppBackgroundColorPair, dark: bool) -> AppBackgroundEffect {
    pair.effects.as_ref().map(|e| if dark { e.dark } else { e.light }).unwrap_or_default()
}

/// Whether the background differs from a plain theme-coloured window.
pub(crate) fn custom_background(bg: &AppBackgroundSettings) -> bool {
    let custom = |p: &AppBackgroundColorPair| match p.kind {
        AppBackgroundKind::Image => !p.image.is_empty(),
        AppBackgroundKind::Color => p.customized == Some(true),
        AppBackgroundKind::Theme => false,
    };
    custom(&bg.global) || bg.pages.values().any(|o| !o.inherit && (custom(&o.base) || o.base.kind == AppBackgroundKind::Theme))
}

/// The lyric knobs the editor shows, put back to stock; colours and other settings stay.
pub(crate) fn reset_lyric_knobs(l: &mut LyricsAppearanceSettings) {
    let d = LyricsAppearanceSettings::default();
    l.font_size = d.font_size;
    l.font_weight = d.font_weight;
    l.line_height = d.line_height;
    l.align = d.align;
    l.inactive_opacity = d.inactive_opacity;
    l.anchor_position = d.anchor_position;
    l.lyrics_max_width = d.lyrics_max_width;
    l.cover_size = d.cover_size;
    l.cover_radius = d.cover_radius;
    l.scale_intensity = d.scale_intensity;
    l.blur_intensity = d.blur_intensity;
    l.cascade_speed = d.cascade_speed;
    l.karaoke_enabled = d.karaoke_enabled;
    l.hide_passed_lines = d.hide_passed_lines;
    for target in ALL_LYRICS_STYLE_TARGETS {
        let (from, to) = (d.styles.get(*target), l.styles.get_mut(*target));
        to.font_size = from.font_size;
        to.font_weight = from.font_weight;
        to.line_height = from.line_height;
        to.align = from.align;
    }
}

/// Whether the lyric knobs the editor shows differ from stock.
pub(crate) fn lyric_knobs_changed(l: &LyricsAppearanceSettings) -> bool {
    let mut stock = l.clone();
    reset_lyric_knobs(&mut stock);
    stock != *l
}

/// Lyric line size: the base, current-line and top-level sizes move together.
pub(crate) fn set_lyric_size(l: &mut LyricsAppearanceSettings, v: f64) {
    l.font_size = v;
    l.styles.normal.font_size = v;
    l.styles.active.font_size = v;
}

/// Translation and romanisation sizes move together, romanisation a touch smaller.
pub(crate) fn set_translation_size(l: &mut LyricsAppearanceSettings, v: f64) {
    l.styles.translation.font_size = v;
    l.styles.harmony.font_size = v;
    l.styles.romanization.font_size = (v - 2.).max(12.);
}

pub(crate) fn set_lyric_weight(l: &mut LyricsAppearanceSettings, w: u16) {
    l.font_weight = w;
    l.styles.normal.font_weight = w;
    l.styles.active.font_weight = w;
}

/// Lyric line height; the current line keeps its slightly tighter stock spacing.
pub(crate) fn set_lyric_leading(l: &mut LyricsAppearanceSettings, v: f64) {
    let d = LyricsAppearanceSettings::default();
    l.line_height = v;
    l.styles.normal.line_height = v;
    l.styles.active.line_height = (v - (d.styles.normal.line_height - d.styles.active.line_height)).max(1.1);
}

pub(crate) fn set_lyric_align(l: &mut LyricsAppearanceSettings, a: LyricsAlign) {
    l.align = a;
    for target in ALL_LYRICS_STYLE_TARGETS {
        l.styles.get_mut(*target).align = a;
    }
}

/// A short message under the action bar.
pub struct Notice {
    pub text: SharedString,
    pub error: bool,
    pub at: Instant,
    pub(crate) scheduled: bool,
}

pub struct NovaStudio {
    rt: Option<Arc<TwilightRuntime>>,
    bar: AnyView,
    begin_bar: Box<dyn Fn(&mut App)>,
    open_classic: Rc<dyn Fn(bool, &mut App)>,
    pub(crate) look: NovaLook,
    /// The window background, global and per page.
    pub(crate) bg: AppBackgroundSettings,
    /// The full-screen player and its lyrics.
    pub(crate) stage: Stage,
    /// The global chrome material and its optical parameters.
    pub(crate) surface_material: SurfaceMaterial,
    pub(crate) liquid_glass: LiquidGlassSettings,
    pub(crate) mine: Vec<NovaLookPreset>,
    history: Vec<Snap>,
    future: Vec<Snap>,
    /// The state before the slider currently being dragged moved it.
    drag_from: Option<Snap>,
    /// Which background the background section edits; `None` is the global one.
    pub(crate) bg_scope: Option<AppBackgroundPage>,
    /// A wallpaper is being imported.
    pub(crate) importing: bool,
    pub(crate) section: Section,
    pub(crate) section_at: Instant,
    /// The tone whose colours are being edited; `None` follows the theme.
    pub(crate) tone: Option<bool>,
    pub(crate) picker: Option<Swatch>,
    pub(crate) hex_draft: Option<(Swatch, String)>,
    pub(crate) renaming: Option<(String, String, u64)>,
    rename_serial: u64,
    pub(crate) font_menu: Option<u8>,
    pub(crate) fonts: Option<Rc<Vec<SharedString>>>,
    pub(crate) notice: Option<Notice>,
    pub(crate) opened_at: Instant,
    pub(crate) scroll: gpui::ScrollHandle,
    /// Where the rail's plate started gliding from, and where it was last drawn.
    pub(crate) rail_from: f32,
    pub(crate) rail_shown: f32,
    /// The colour the picker's sliders are moving, kept so a grey keeps its hue.
    pub(crate) picker_hsl: Option<gpui::Hsla>,
}

impl NovaStudio {
    /// The desktop owns the bar editor and its event queue. Studio only embeds
    /// its view and starts a fresh edit when the bar section is opened.
    pub fn new<B: Render + 'static>(
        rt: Option<Arc<TwilightRuntime>>,
        bar: Entity<B>,
        begin: fn(&mut B),
        open_classic: Rc<dyn Fn(bool, &mut App)>,
    ) -> Self {
        let (snap, mine) = Self::stored(rt.as_ref());
        Self {
            rt,
            bar: bar.clone().into(),
            begin_bar: Box::new(move |cx| {
                bar.update(cx, |bar, cx| {
                    begin(bar);
                    cx.notify();
                });
            }),
            open_classic,
            look: snap.look,
            bg: snap.bg,
            stage: snap.stage,
            surface_material: snap.surface_material,
            liquid_glass: snap.liquid_glass,
            mine,
            history: Vec::new(),
            future: Vec::new(),
            drag_from: None,
            bg_scope: None,
            importing: false,
            section: Section::Looks,
            section_at: Instant::now(),
            tone: None,
            picker: None,
            hex_draft: None,
            renaming: None,
            rename_serial: 0,
            font_menu: None,
            fonts: None,
            notice: None,
            opened_at: Instant::now(),
            scroll: gpui::ScrollHandle::new(),
            rail_from: 0.,
            rail_shown: 0.,
            picker_hsl: None,
        }
    }

    fn stored(rt: Option<&Arc<TwilightRuntime>>) -> (Snap, Vec<NovaLookPreset>) {
        rt.map(|rt| {
            let s = rt.app().settings().snapshot();
            let snap = Snap {
                look: s.nova_look.clone(),
                bg: s.app_background.clone(),
                stage: Stage {
                    backdrop: s.now_playing_background,
                    fluid: s.now_playing_fluid,
                    lyrics: LyricsAppearanceSettings::from_stored(s.lyrics_appearance.as_ref()),
                },
                surface_material: s.surface_material,
                liquid_glass: s.liquid_glass,
            };
            (snap, s.nova_looks.clone())
        })
        .unwrap_or_default()
    }

    pub(crate) fn runtime(&self) -> Option<&Arc<TwilightRuntime>> {
        self.rt.as_ref()
    }

    fn snap(&self) -> Snap {
        Snap {
            look: self.look.clone(),
            bg: self.bg.clone(),
            stage: self.stage.clone(),
            surface_material: self.surface_material,
            liquid_glass: self.liquid_glass,
        }
    }

    fn restore(&mut self, snap: Snap) {
        self.look = snap.look;
        self.bg = snap.bg;
        self.stage = snap.stage;
        self.surface_material = snap.surface_material;
        self.liquid_glass = snap.liquid_glass;
    }

    /// Called whenever the page opens: picks up the stored settings and starts a fresh history.
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        let (snap, mine) = Self::stored(self.rt.as_ref());
        self.restore(snap);
        self.mine = mine;
        self.history.clear();
        self.future.clear();
        self.drag_from = None;
        self.picker = None;
        self.hex_draft = None;
        self.renaming = None;
        self.font_menu = None;
        self.notice = None;
        self.opened_at = Instant::now();
        self.section_at = Instant::now();
        (self.begin_bar)(cx);
        cx.notify();
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn open_classic(&self, import: bool, cx: &mut App) {
        (self.open_classic)(import, cx)
    }

    pub fn select(&mut self, section: Section, cx: &mut Context<Self>) {
        if self.section != section {
            self.section = section;
            self.section_at = Instant::now();
            self.rail_from = self.rail_shown;
            self.picker = None;
            self.picker_hsl = None;
            self.font_menu = None;
            if section == Section::Bar {
                (self.begin_bar)(cx);
            }
        }
        cx.notify();
    }

    pub fn section(&self) -> Section {
        self.section
    }

    /// Whether the colours being edited are the dark tone's.
    pub fn editing_dark(&self, cx: &App) -> bool {
        self.tone.unwrap_or_else(|| ActiveThemeState::try_global(cx).is_some_and(|t| t.palette.is_dark))
    }

    /// Pushes the edited state into the global theme. Colour changes recompute the tokens;
    /// every other knob only republishes what the pages read each frame.
    fn push(&self, before: &Snap, cx: &mut App) {
        let look = self.look.clone();
        let recolor = before.look.paper != look.paper
            || before.look.ink != look.ink
            || before.look.accent != look.accent
            || before.look.accent_source != look.accent_source;
        let bg = (before.bg != self.bg).then(|| self.bg.clone());
        let stage = (before.stage.backdrop != self.stage.backdrop || before.stage.fluid != self.stage.fluid).then(|| {
            let mode = match self.stage.backdrop {
                NowPlayingBackground::Fluid => "fluid",
                NowPlayingBackground::Blur => "blur",
                NowPlayingBackground::Solid => "solid",
            };
            (mode, self.stage.fluid)
        });
        let surface_material = (before.surface_material != self.surface_material).then_some(self.surface_material);
        let liquid_glass = (before.liquid_glass != self.liquid_glass).then_some(self.liquid_glass);
        let needs_recompute = surface_material.is_some() || liquid_glass.is_some();
        let apply = move |t: &mut ActiveThemeState| {
            t.nova_look = look;
            if let Some(bg) = bg {
                t.app_background = bg;
            }
            if let Some((mode, fluid)) = stage {
                t.now_playing_background = mode.into();
                t.now_playing_fluid_speed = fluid.speed;
                t.now_playing_audio_reactive = fluid.audio_reactive;
            }
            if let Some(material) = surface_material {
                t.surface_material = material;
            }
            if let Some(settings) = liquid_glass {
                t.liquid_glass = settings;
            }
        };
        if recolor {
            ActiveThemeState::update_global(cx, apply);
        } else if cx.try_global::<ActiveThemeState>().is_some() {
            cx.update_global::<ActiveThemeState, _>(|t, _| {
                apply(t);
                if needs_recompute {
                    t.recompute();
                } else {
                    t.publish_nova_look();
                }
            });
        }
        cx.refresh_windows();
    }

    fn persist(&mut self) {
        let Some(rt) = self.rt.clone() else { return };
        let (look, mine, bg, stage, surface_material, liquid_glass) = (
            self.look.clone(),
            self.mine.clone(),
            self.bg.clone(),
            self.stage.clone(),
            self.surface_material,
            self.liquid_glass,
        );
        if let Err(e) = rt.app().try_update_settings(move |s| {
            s.nova_look = look;
            s.nova_looks = mine;
            s.app_background = bg;
            s.now_playing_background = stage.backdrop;
            s.now_playing_fluid = stage.fluid;
            s.surface_material = surface_material;
            s.liquid_glass = liquid_glass;
            // Only an actual lyric edit pins the stored profile; an untouched one keeps following
            // the first-run defaults.
            if stage.lyrics != LyricsAppearanceSettings::from_stored(s.lyrics_appearance.as_ref()) {
                s.lyrics_appearance = serde_json::to_value(&stage.lyrics).ok();
            }
            Ok(())
        }) {
            self.say(format!("保存失败：{e}"), true);
        }
    }

    pub fn say(&mut self, text: impl Into<SharedString>, error: bool) {
        self.notice = Some(Notice { text: text.into(), error, at: Instant::now(), scheduled: false });
    }

    /// Edits the look. A drag calls this with `committed = false` while it moves and once
    /// more with `true` when it lets go; the whole drag is one undo step.
    pub fn edit(&mut self, committed: bool, f: impl FnOnce(&mut NovaLook), cx: &mut Context<Self>) {
        self.edit_all(committed, |s| f(&mut s.look), cx);
    }

    /// Edits anything the editor owns: the look, the background or the player.
    pub fn edit_all(&mut self, committed: bool, f: impl FnOnce(&mut Snap), cx: &mut Context<Self>) {
        let before = self.snap();
        let origin = self.drag_from.take().unwrap_or_else(|| before.clone());
        let mut next = before.clone();
        f(&mut next);
        next.look.normalize();
        next.stage.lyrics.normalize();
        next.stage.fluid.speed = next.stage.fluid.speed.clamp(0.25, 2.5);
        next.liquid_glass = twilight_theme::clamp_liquid_glass_settings(next.liquid_glass);
        let moved = next != before;
        self.restore(next);
        if moved {
            self.push(&before, cx);
        }
        if committed {
            if self.snap() != origin {
                self.history.push(origin);
                if self.history.len() > 200 {
                    self.history.remove(0);
                }
                self.future.clear();
                self.persist();
            }
        } else {
            self.drag_from = Some(origin);
        }
        cx.notify();
    }

    /// Replaces the whole look as one undo step.
    pub fn replace(&mut self, look: NovaLook, cx: &mut Context<Self>) {
        self.edit(true, move |l| *l = look, cx);
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.history.pop() else { return };
        let before = self.snap();
        self.restore(prev);
        self.future.push(before.clone());
        self.push(&before, cx);
        self.persist();
        cx.notify();
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.future.pop() else { return };
        let before = self.snap();
        self.restore(next);
        self.history.push(before.clone());
        self.push(&before, cx);
        self.persist();
        cx.notify();
    }

    /// Everything the editor owns back to stock, as one undo step.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.edit_all(
            true,
            |s| {
                s.look = NovaLook::default();
                s.bg = AppBackgroundSettings::default();
                s.stage.backdrop = NowPlayingBackground::default();
                s.stage.fluid = NowPlayingFluidSettings::default();
                reset_lyric_knobs(&mut s.stage.lyrics);
                s.surface_material = SurfaceMaterial::Standard;
                s.liquid_glass = LiquidGlassSettings::default();
            },
            cx,
        );
        self.say("已恢复 Nova 默认外观，背景和播放页也一起还原了，可以撤销。", false);
    }

    /// Applies a built-in or saved look, with its wallpaper when it carries one.
    pub fn apply_preset(&mut self, preset: &NovaLookPreset, cx: &mut Context<Self>) {
        let (look, bg) = (preset.look.clone(), preset.background.clone());
        self.edit_all(
            true,
            move |s| {
                s.look = look;
                if let Some(bg) = bg {
                    s.bg = bg;
                }
            },
            cx,
        );
        self.say(format!("已套用「{}」，可以撤销。", preset.name), false);
    }

    /// The colour a swatch shows for a tone; `None` follows the theme.
    pub(crate) fn swatch_get(&self, which: Swatch, dark: bool) -> Option<String> {
        match which {
            Swatch::Paper => self.look.paper.pick(dark).map(str::to_owned),
            Swatch::Ink => self.look.ink.pick(dark).map(str::to_owned),
            Swatch::Accent => self.look.accent.pick(dark).map(str::to_owned),
            Swatch::Backdrop => {
                let (pair, _) = scope_pair(&self.bg, self.bg_scope);
                (pair.kind == AppBackgroundKind::Color).then(|| if dark { pair.dark.clone() } else { pair.light.clone() })
            }
        }
    }

    /// Sets a swatch for a tone; an empty `hex` goes back to following the theme.
    pub(crate) fn swatch_set(s: &mut Snap, which: Swatch, dark: bool, scope: Option<AppBackgroundPage>, hex: String) {
        match which {
            Swatch::Paper => s.look.paper.set(dark, hex),
            Swatch::Ink => s.look.ink.set(dark, hex),
            Swatch::Accent => {
                s.look.accent.set(dark, hex);
                s.look.accent_source = NovaAccentSource::Fixed;
            }
            Swatch::Backdrop => {
                if hex.is_empty() {
                    return;
                }
                let pair = scope_pair_mut(&mut s.bg, scope);
                pair.kind = AppBackgroundKind::Color;
                pair.customized = Some(true);
                if dark {
                    pair.dark = hex;
                } else {
                    pair.light = hex;
                }
                // A solid window colour only shows through a sheer page.
                if s.look.sheet > 0.92 {
                    s.look.sheet = 0.8;
                }
            }
        }
    }

    /// Sets one wallpaper effect for both tones of the scope being edited.
    pub(crate) fn set_effect(s: &mut Snap, scope: Option<AppBackgroundPage>, f: impl Fn(&mut AppBackgroundEffect)) {
        let pair = scope_pair_mut(&mut s.bg, scope);
        let effects = pair.effects.get_or_insert_with(twilight_theme::appearance::ToneEffectPair::default);
        for e in [&mut effects.light, &mut effects.dark] {
            f(e);
            e.blur = e.blur.clamp(0., 30.);
            e.brightness = e.brightness.clamp(50., 120.);
            e.dim = e.dim.clamp(0., 80.);
            e.scale = e.scale.clamp(1., 3.);
            e.position_x = e.position_x.clamp(0., 100.);
            e.position_y = e.position_y.clamp(0., 100.);
        }
        pair.customized = Some(true);
    }

    pub fn set_bg_kind(&mut self, kind: AppBackgroundKind, cx: &mut Context<Self>) {
        let scope = self.bg_scope;
        if kind == AppBackgroundKind::Image && scope_pair(&self.bg, scope).0.image.is_empty() {
            self.pick_wallpaper(cx);
            return;
        }
        self.edit_all(
            true,
            move |s| {
                let pair = scope_pair_mut(&mut s.bg, scope);
                pair.kind = kind;
                pair.customized = Some(kind != AppBackgroundKind::Theme);
                if kind != AppBackgroundKind::Theme && s.look.sheet > 0.92 {
                    s.look.sheet = 0.8;
                }
            },
            cx,
        );
    }

    /// Asks for a picture, copies it into the app's background folder and shows it.
    pub fn pick_wallpaper(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.rt.clone() else {
            self.say("没有可用的数据目录，无法导入图片。", true);
            cx.notify();
            return;
        };
        if self.importing {
            return;
        }
        let scope = self.bg_scope;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择背景图片 (.png / .jpg / .webp)".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |s, cx| {
                s.importing = true;
                cx.notify()
            });
            let imported = background_assets::import_picture(&rt, &path).map_err(|e| e.to_string());
            let palette = match &imported {
                Ok(handle) => {
                    let handle = handle.clone();
                    cx.background_executor()
                        .spawn(async move {
                            let img = image::load_from_memory(&std::fs::read(&path).ok()?).ok()?;
                            let rgba = img.resize_exact(48, 48, image::imageops::FilterType::Triangle).to_rgba8();
                            twilight_theme::extract_image_palette_from_rgba(&rgba, 48, 48, &handle)
                        })
                        .await
                }
                Err(_) => None,
            };
            let _ = this.update(cx, |s, cx| {
                s.importing = false;
                match imported {
                    Ok(handle) => {
                        s.edit_all(
                            true,
                            move |x| {
                                let pair = scope_pair_mut(&mut x.bg, scope);
                                pair.kind = AppBackgroundKind::Image;
                                pair.image = handle;
                                pair.image_palette = palette;
                                pair.customized = Some(true);
                                if x.look.sheet > 0.92 {
                                    x.look.sheet = 0.78;
                                }
                            },
                            cx,
                        );
                        s.say("壁纸已换上。纸面调成了半透明，可以在下面继续调整。", false);
                    }
                    Err(e) => s.say(format!("导入图片失败：{e}"), true),
                }
                cx.notify()
            });
        })
        .detach();
    }

    /// Takes the picture off the scope being edited and goes back to the theme colour.
    pub fn remove_wallpaper(&mut self, cx: &mut Context<Self>) {
        let scope = self.bg_scope;
        self.edit_all(
            true,
            move |s| {
                let pair = scope_pair_mut(&mut s.bg, scope);
                pair.kind = AppBackgroundKind::Theme;
                pair.image.clear();
                pair.image_palette = None;
                pair.customized = Some(false);
            },
            cx,
        );
    }

    /// Puts one category's knobs back to the stock values.
    pub fn reset_section(&mut self, section: Section, cx: &mut Context<Self>) {
        let d = NovaLook::default();
        let dark = self.editing_dark(cx);
        self.edit_all(
            true,
            move |s| {
                let l = &mut s.look;
                match section {
                    Section::Looks | Section::Bar => {}
                    Section::Colour => {
                        l.paper.set(dark, "");
                        l.ink.set(dark, "");
                        l.accent_source = d.accent_source;
                        l.accent = d.accent;
                        l.cover_tint = d.cover_tint;
                        l.chroma = d.chroma;
                        l.contrast = d.contrast;
                    }
                    Section::Backdrop => {
                        s.bg = AppBackgroundSettings::default();
                        l.sheet = d.sheet;
                    }
                    Section::Layout => {
                        l.content_width = d.content_width;
                        l.margin = d.margin;
                        l.spacing = d.spacing;
                        l.row_height = d.row_height;
                        l.cover_scale = d.cover_scale;
                        l.sidebar_width = d.sidebar_width;
                    }
                    Section::Print => {
                        l.halftone = d.halftone;
                        l.dot_size = d.dot_size;
                        l.dot_density = d.dot_density;
                    }
                    Section::Type => {
                        l.font_hei = d.font_hei;
                        l.font_num = d.font_num;
                        l.text_scale = d.text_scale;
                        l.title_scale = d.title_scale;
                        l.leading = d.leading;
                        l.weight = d.weight;
                    }
                    Section::Shape => {
                        l.radius = d.radius;
                        l.hairline = d.hairline;
                    }
                    Section::Sidebar => {
                        l.sidebar = d.sidebar;
                        l.puck = d.puck;
                    }
                    Section::Stage => {
                        s.stage.backdrop = NowPlayingBackground::default();
                        s.stage.fluid = NowPlayingFluidSettings::default();
                        reset_lyric_knobs(&mut s.stage.lyrics);
                    }
                    Section::LiquidGlass => {
                        s.surface_material = SurfaceMaterial::Standard;
                        s.liquid_glass = LiquidGlassSettings::default();
                    }
                    Section::Motion => {
                        l.motion = d.motion;
                        l.entrance = d.entrance;
                        l.ambient = d.ambient;
                    }
                }
            },
            cx,
        );
    }

    /// Whether a category differs from stock.
    pub fn section_changed(&self, section: Section) -> bool {
        let (l, d) = (&self.look, NovaLook::default());
        match section {
            Section::Looks | Section::Bar => false,
            Section::Colour => {
                l.paper != d.paper
                    || l.ink != d.ink
                    || l.accent_source != d.accent_source
                    || l.accent != d.accent
                    || l.cover_tint != d.cover_tint
                    || l.chroma != d.chroma
                    || l.contrast != d.contrast
            }
            Section::Backdrop => custom_background(&self.bg) || l.sheet != d.sheet,
            Section::Layout => {
                l.content_width != d.content_width
                    || l.margin != d.margin
                    || l.spacing != d.spacing
                    || l.row_height != d.row_height
                    || l.cover_scale != d.cover_scale
                    || l.sidebar_width != d.sidebar_width
            }
            Section::Print => l.halftone != d.halftone || l.dot_size != d.dot_size || l.dot_density != d.dot_density,
            Section::Type => {
                l.font_hei != d.font_hei
                    || l.font_num != d.font_num
                    || l.text_scale != d.text_scale
                    || l.title_scale != d.title_scale
                    || l.leading != d.leading
                    || l.weight != d.weight
            }
            Section::Shape => l.radius != d.radius || l.hairline != d.hairline,
            Section::Sidebar => l.sidebar != d.sidebar || l.puck != d.puck,
            Section::Stage => {
                self.stage.backdrop != NowPlayingBackground::default()
                    || self.stage.fluid != NowPlayingFluidSettings::default()
                    || lyric_knobs_changed(&self.stage.lyrics)
            }
            Section::LiquidGlass => {
                self.surface_material != SurfaceMaterial::Standard
                    || self.liquid_glass != LiquidGlassSettings::default()
            }
            Section::Motion => l.motion != d.motion || l.entrance != d.entrance || l.ambient != d.ambient,
        }
    }

    /// The built-in or saved look the current state matches, if any. A saved look that
    /// carries a wallpaper only matches with that wallpaper.
    pub fn matching(&self) -> Option<(String, String)> {
        built_in_nova_looks()
            .into_iter()
            .chain(self.mine.iter().cloned())
            .find(|p| p.look == self.look && p.background.as_ref().is_none_or(|bg| *bg == self.bg))
            .map(|p| (p.id, p.name))
    }

    /// The background a saved look keeps: only a customised one.
    fn background_to_keep(&self) -> Option<AppBackgroundSettings> {
        custom_background(&self.bg).then(|| self.bg.clone())
    }

    pub fn save_as_new(&mut self, cx: &mut Context<Self>) {
        if self.mine.len() >= MAX_NOVA_LOOK_PRESETS {
            self.say(format!("最多保存 {MAX_NOVA_LOOK_PRESETS} 套外观，请先删除一些。"), true);
            cx.notify();
            return;
        }
        let mut n = self.mine.len() + 1;
        let taken = |name: &str| self.mine.iter().any(|p| p.name == name);
        while taken(&format!("我的外观 {n}")) {
            n += 1;
        }
        let name = format!("我的外观 {n}");
        let id = format!("user:{}", chrono::Utc::now().timestamp_millis());
        self.mine.push(NovaLookPreset { id: id.clone(), name: name.clone(), look: self.look.clone(), background: self.background_to_keep() });
        self.persist();
        self.rename_serial += 1;
        self.renaming = Some((id, name, self.rename_serial));
        cx.notify();
    }

    /// Overwrites a saved look with the current one.
    pub fn overwrite(&mut self, id: &str, cx: &mut Context<Self>) {
        let background = self.background_to_keep();
        if let Some(p) = self.mine.iter_mut().find(|p| p.id == id) {
            p.look = self.look.clone();
            p.background = background;
            let name = p.name.clone();
            self.persist();
            self.say(format!("已更新「{name}」。"), false);
        }
        cx.notify();
    }

    pub fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.mine.iter().position(|p| p.id == id) {
            let gone = self.mine.remove(i);
            self.persist();
            self.say(format!("已删除「{}」。", gone.name), false);
        }
        if self.renaming.as_ref().is_some_and(|r| r.0 == id) {
            self.renaming = None;
        }
        cx.notify();
    }

    pub fn start_rename(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(p) = self.mine.iter().find(|p| p.id == id) {
            self.rename_serial += 1;
            self.renaming = Some((p.id.clone(), p.name.clone(), self.rename_serial));
        }
        cx.notify();
    }

    pub fn finish_rename(&mut self, cx: &mut Context<Self>) {
        if let Some((id, name, _)) = self.renaming.take() {
            let name: String = name.trim().chars().take(40).collect();
            if let Some(p) = self.mine.iter_mut().find(|p| p.id == id)
                && !name.is_empty()
                && p.name != name
            {
                p.name = name;
                self.persist();
            }
        }
        cx.notify();
    }

    /// Copies the look as a small JSON document.
    pub fn export(&mut self, cx: &mut Context<Self>) {
        let name = self.matching().map(|m| m.1).unwrap_or_else(|| "自定义外观".into());
        let doc = json!({ "twilightNovaLook": 1, "name": name, "look": self.look });
        match serde_json::to_string_pretty(&doc) {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.say("主题代码已复制，可以粘贴给别人，或之后从剪贴板导入。", false);
            }
            Err(e) => self.say(format!("导出失败：{e}"), true),
        }
        cx.notify();
    }

    /// Reads a look from the clipboard: the exported document, or a bare look.
    pub fn import(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        let parsed = serde_json::from_str::<serde_json::Value>(text.trim()).ok().and_then(|v| {
            let name = v.get("name").and_then(|n| n.as_str()).map(str::to_owned);
            let body = v.get("look").cloned().unwrap_or(v);
            body.is_object().then_some(())?;
            serde_json::from_value::<NovaLook>(body).ok().map(|l| (l.normalized(), name))
        });
        match parsed {
            Some((look, name)) => {
                self.replace(look, cx);
                match name {
                    Some(n) if !n.trim().is_empty() => self.say(format!("已导入「{}」，可以撤销。", n.trim()), false),
                    _ => self.say("已从剪贴板导入外观，可以撤销。", false),
                }
            }
            None => self.say("剪贴板里没有可识别的 Nova 主题代码。", true),
        }
        cx.notify();
    }

    /// Installed font families, read once.
    pub fn fonts(&mut self, cx: &App) -> Rc<Vec<SharedString>> {
        self.fonts
            .get_or_insert_with(|| {
                let mut names: Vec<SharedString> = cx
                    .text_system()
                    .all_font_names()
                    .into_iter()
                    .filter(|n| !n.starts_with('@') && !n.is_empty() && !matches!(n.as_str(), "primeicons" | "Phosphor" | "Phosphor-Fill" | "Phosphor-Bold"))
                    .map(SharedString::from)
                    .collect();
                names.sort_by_key(|n| n.to_lowercase());
                names.dedup();
                Rc::new(names)
            })
            .clone()
    }
}
