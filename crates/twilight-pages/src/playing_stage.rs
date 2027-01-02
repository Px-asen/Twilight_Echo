//! Artwork-backed playing surface. Layout uses the actual client, not the tour viewport.
use super::*;
use gpui::{AnyElement, Context, Div, FontWeight, Hsla, ObjectFit, Window, div, px, rgb, rgba};
use std::time::Instant;
use twilight_core::{NowPlayingBackground, NowPlayingFluidSettings, NowPlayingLayout};
use twilight_gpu_fx::{
    FluidCoverTransition, FluidPhaseIntegrator, FluidPhaseStepInput, MasteredFluidCover,
    create_fallback_fluid_cover,
};
#[path = "playing_background.rs"]
mod background;

pub fn default_cover_bytes(light: bool) -> &'static [u8] {
    if light {
        include_bytes!("../../../resources/gpui/default-track-cover-light.webp")
    } else {
        include_bytes!("../../../resources/gpui/default-track-cover-dark.webp")
    }
}

pub(super) fn metadata_font_features(tabular: bool) -> gpui::FontFeatures {
    let mut tags = vec!["kern", "liga", "calt", "ss01"];
    if tabular {
        tags.push("tnum");
    }
    gpui::FontFeatures(Arc::new(
        tags.into_iter().map(|tag| (tag.to_owned(), 1)).collect(),
    ))
}
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StaticMaterial {
    pub width: u32,
    pub height: u32,
    pub blurred: bool,
    pub light: bool,
    pub accent: u32,
    pub base: u32,
    pub asset: Option<String>,
}
pub type StaticMaterialLoader =
    Arc<dyn Fn(&StaticMaterial) -> Arc<gpui::RenderImage> + Send + Sync>;
#[derive(Default)]
struct StaticLayer {
    requested: Option<StaticMaterial>,
    applied: Option<StaticMaterial>,
    work: bool,
    texture: Option<Arc<gpui::RenderImage>>,
    previous: Option<Arc<gpui::RenderImage>>,
    changed: Option<Instant>,
}
pub type ArtworkLoader =
    Arc<dyn Fn(&str, MaterialTone) -> Option<Arc<MasteredFluidCover>> + Send + Sync>;
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub enum LyricReadState {
    #[default]
    Ready,
    Loading,
    Failed(String),
}
#[derive(Clone, PartialEq, Eq)]
struct Key {
    url: Option<String>,
    tone: MaterialTone,
    fallback: u32,
}
pub struct PlayingStage {
    /// Which of the two playing pages is shown.
    pub layout: NowPlayingLayout,
    pub playlist_origin: Option<(String, serde_json::Value)>,
    pub volume: f64,
    pub muted: bool,
    pub drift_loader: Option<apple::DriftLoader>,
    pub lyrics: LyricReadState,
    pub is_ttml: bool,
    pub lyric_editor_resume: Option<(LyricsStyleTarget, String)>,
    pub backdrop: NowPlayingBackground,
    pub fluid: NowPlayingFluidSettings,
    pub fallback_color: u32,
    pub full_motion: bool,
    pub motion_off: bool,
    pub mv_dark_text: bool,
    pub playback_rate: f64,
    pub energy: f32,
    pub loader: Option<ArtworkLoader>,
    pub material_loader: Option<StaticMaterialLoader>,
    pub background_color: Option<u32>,
    /// A custom player surface is supplied by the shell, together with its text
    /// and muted colors. Artwork-backed surfaces instead use the player theme tokens.
    pub page_background_ink: Option<(Hsla, Hsla)>,
    pub background_image: Option<String>,
    static_layer: StaticLayer,
    accent_cache: background::AccentCache,
    want: Option<Key>,
    applied: Option<Key>,
    busy: bool,
    has_artwork: bool,
    transition: FluidCoverTransition,
    phase: FluidPhaseIntegrator,
    last: Instant,
}
impl Default for PlayingStage {
    fn default() -> Self {
        let cover = Arc::new(create_fallback_fluid_cover("#1a73e8", MaterialTone::Dark));
        Self {
            layout: Default::default(),
            playlist_origin: None,
            volume: 1.,
            muted: false,
            drift_loader: None,
            lyrics: Default::default(),
            is_ttml: false,
            lyric_editor_resume: None,
            backdrop: NowPlayingBackground::default(),
            fluid: Default::default(),
            fallback_color: 0x1a73e8,
            full_motion: true,
            motion_off: false,
            mv_dark_text: false,
            playback_rate: 1.,
            energy: 0.,
            loader: None,
            material_loader: None,
            background_color: None,
            page_background_ink: None,
            background_image: None,
            static_layer: Default::default(),
            accent_cache: Default::default(),
            want: None,
            applied: None,
            busy: false,
            has_artwork: false,
            transition: FluidCoverTransition::new(cover),
            phase: FluidPhaseIntegrator::new(0.65, false),
            last: Instant::now(),
        }
    }
}
impl PlayingStage {
    pub fn is_static_material_ready(&self) -> bool {
        self.static_layer.texture.is_some()
            && self.static_layer.requested == self.static_layer.applied
    }
    pub fn is_artwork_ready(&self) -> bool {
        self.applied.is_some() && self.applied == self.want && self.has_artwork
    }
    fn install(
        &mut self,
        key: Key,
        cover: Option<Arc<MasteredFluidCover>>,
        fallback: u32,
        still: bool,
    ) {
        self.has_artwork = cover.is_some();
        let c = cover.unwrap_or_else(|| {
            Arc::new(create_fallback_fluid_cover(
                &format!("#{fallback:06x}"),
                key.tone,
            ))
        });
        self.transition
            .set_cover(c, still || self.applied.is_none());
        self.applied = Some(key);
    }
}
/// Left padding of the side-by-side lyrics column, inside its flex slot.
pub const LYRICS_COLUMN_INSET: f32 = 6.;
/// Padding and cover/grid widths in CSS pixels. A pending or failed read still occupies
/// the lyrics column; an empty completed read releases it for the single-sleeve layout.
#[derive(Debug, Clone, Copy)]
pub struct StageGeometry {
    pub single: bool,
    pub stacked: bool,
    pub pad_x: f32,
    pub top: f32,
    pub bottom: f32,
    pub gap: f32,
    pub cover_col: f32,
    pub cover: f32,
    pub max_width: f32,
    /// Side by side: the page x of the lyrics list box's left edge. Zero otherwise.
    pub lyrics_left: f32,
    /// Side by side: the relative x shift that centres the cover column in the free
    /// space between the page's left edge and `lyrics_left`. Zero otherwise.
    pub cover_shift: f32,
    /// Space added below the cover column so the song details stay above the player bar.
    pub cover_lift: f32,
}
/// Room kept under the cover for the title, artist and album.
const COVER_META: f32 = 180.;
impl StageGeometry {
    /// Keeps the cover column above a player bar of this height; the lyrics avoid it on their own.
    pub fn clear_player_bar(mut self, h: f32, bar: f32) -> Self {
        if self.stacked && !self.single {
            return self;
        }
        self.cover = self.cover.min((h - self.top - bar.max(self.bottom) - COVER_META).max(120.));
        let column = self.cover + COVER_META;
        let ends_at = (self.top + h - self.bottom + column) * 0.5;
        // The column is centred, so padding below lifts it by half as much.
        self.cover_lift = (2. * (ends_at - (h - bar))).max(0.);
        self
    }
    pub fn resolve(w: f32, h: f32, single: bool, a: &LyricsAppearanceSettings) -> Self {
        let stacked = w <= 1120.;
        let (top, bottom, pad_x) = if w <= 760. {
            (98., 16., 16.)
        } else if stacked {
            (98., 20., 22.)
        } else {
            (72., 28., 36.)
        };
        let gap = if stacked {
            (a.cover_gap as f32).min(28.)
        } else {
            a.cover_gap as f32
        };
        let content = (w.min(1560.) - 2. * pad_x).max(1.);
        let cover_col = if single {
            440_f32.min(content)
        } else if stacked {
            720_f32.min(content)
        } else {
            360_f32.min(content)
        };
        let max_w = content;
        let scale = a.cover_size as f32 / 100.;
        let cover = if stacked && !single {
            180_f32.min(cover_col)
        } else {
            (cover_col * scale)
                .min(cover_col)
                .min((h - top - bottom - COVER_META).max(120.))
        };
        // The row is [cover column | gap | lyrics column]. The lyrics stay where that row
        // puts them; the cover column is then moved so that it sits exactly in the middle of
        // the space left of the lyrics list, for every window width (and so every DPI scale,
        // since all of this is in logical pixels).
        let (lyrics_left, cover_shift) = if single || stacked {
            (0., 0.)
        } else {
            let row_left = pad_x + ((w - 2. * pad_x) - max_w).max(0.) * 0.5;
            let inner_left = row_left + cover_col + gap + LYRICS_COLUMN_INSET;
            let inner_w = (max_w - cover_col - gap - LYRICS_COLUMN_INSET).max(0.);
            let list_w = (a.lyrics_max_width as f32).min(inner_w);
            let lyrics_left = inner_left + (inner_w - list_w) * 0.5 + a.lyrics_offset_x as f32;
            let cover_left = ((lyrics_left - cover_col) * 0.5).max(0.);
            (lyrics_left, cover_left - row_left)
        };
        Self {
            single,
            stacked,
            pad_x,
            top,
            bottom,
            gap,
            cover_col,
            cover,
            max_width: max_w,
            lyrics_left,
            cover_shift,
            cover_lift: 0.,
        }
    }
}
pub(super) fn audit(id: &'static str, d: Div) -> Div {
    d.relative().child(
        gpui::canvas(
            move |bounds, _, cx| twilight_ui::audit::record(id.into(), vec![bounds], cx),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}
pub(crate) fn default_art(light: bool) -> gpui::ImageSource {
    static LIGHT: std::sync::OnceLock<Arc<gpui::Image>> = std::sync::OnceLock::new();
    static DARK: std::sync::OnceLock<Arc<gpui::Image>> = std::sync::OnceLock::new();
    let cache = if light { &LIGHT } else { &DARK };
    gpui::ImageSource::Image(
        cache
            .get_or_init(|| {
                Arc::new(gpui::Image::from_bytes(
                    gpui::ImageFormat::Webp,
                    default_cover_bytes(light).to_vec(),
                ))
            })
            .clone(),
    )
}
fn cover_image(src: Option<&str>, radius: f32, light: bool) -> AnyElement {
    let fallback = move || {
        gpui::img(default_art(light))
            .size_full()
            .rounded(px(radius))
            .object_fit(ObjectFit::Cover)
    };
    match src.filter(|s| !s.is_empty()) {
        Some(s) => css::surface(
            gpui::img(twilight_ui::resolve_image_source(s))
                .size_full()
                .rounded(px(radius))
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || fallback().into_any_element()),
            "img",
            &["cover-image"],
        )
        .into_any_element(),
        None => css::surface(fallback(), "img", &["cover-image"]).into_any_element(),
    }
}
impl PlayingMusicView {
    fn load_stage_art(&mut self, tone: MaterialTone, still: bool, cx: &mut Context<Self>) {
        let fallback = self.stage.fallback_color;
        let url = self.model.cover_url.clone();
        let key = Key {
            fallback: if url.is_some() { 0 } else { fallback },
            url,
            tone,
        };
        self.stage.want = Some(key.clone());
        if self.stage.busy || self.stage.applied.as_ref() == Some(&key) {
            return;
        }
        let Some((loader, src)) = self.stage.loader.clone().zip(key.url.clone()) else {
            self.stage.install(key, None, fallback, still);
            return;
        };
        self.stage.busy = true;
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async move { loader(&src, tone) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.stage.busy = false;
                if v.stage.want.as_ref() == Some(&key) {
                    v.stage.install(key, image, fallback, still);
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn render_backdrop(&mut self, w: &Window, cx: &mut Context<Self>) -> Div {
        let tone = if self.model.theme_mode == ThemeMode::Light {
            MaterialTone::Light
        } else {
            MaterialTone::Dark
        };
        let light = tone == MaterialTone::Light;
        let base = if light { rgb(0xf2f2f6) } else { rgb(0x090b10) };
        let mut layer = div().absolute().inset_0().overflow_hidden().bg(base);
        match self.stage.backdrop {
            NowPlayingBackground::Fluid => {
                let still = !self.stage.full_motion || cx.reduce_motion();
                self.load_stage_art(tone, still, cx);
                let now = Instant::now();
                let dt = (now - self.stage.last).as_secs_f64().min(0.1);
                self.stage.last = now;
                let run = self.model.is_playing
                    || self.stage.transition.is_transitioning()
                    || self.stage.phase.state().play_factor > 0.2
                    || self.stage.phase.state().swell > 0.01;
                if !still && run {
                    self.stage.phase.step(FluidPhaseStepInput {
                        dt_seconds: dt,
                        playing: self.model.is_playing,
                        speed_multiplier: self.stage.fluid.speed,
                        tempo_multiplier: self
                            .model
                            .visualizer
                            .bpm
                            .map_or(1., |b| (f64::from(b) / 120.).clamp(0.35, 3.)),
                        low_freq_energy: self.stage.energy,
                        audio_reactive: self.stage.fluid.audio_reactive,
                    });
                }
                self.stage
                    .transition
                    .advance_ms(if still { 1200. } else { dt as f32 * 1000. });
                if let Some(surface) = self.fluid_surface.clone() {
                    layer = layer.child(
                        FluidBackdropView::new()
                            .surface(surface)
                            .from_integrator(&self.stage.phase, &self.stage.transition, tone, 1.)
                            .animate(!still && run)
                            .size_full(),
                    );
                }
                if cx
                    .try_global::<twilight_ui::audit::NativeUiAudit>()
                    .is_some()
                {
                    let phase = self.stage.phase.state();
                    cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                        .values
                        .insert(
                        "playing-fluid-state".into(),
                        serde_json::json!({
                            "phase":phase.phase,"swell":phase.swell,"playFactor":phase.play_factor,
                            "fallback":format!("#{:06x}",self.stage.fallback_color),"light":light,
                            "transitioning":self.stage.transition.is_transitioning()
                        })
                        .to_string(),
                    );
                }
                layer.child(background::render(
                    light,
                    self.stage.fallback_color,
                    &mut self.stage.accent_cache,
                    w,
                    cx,
                ))
            }
            NowPlayingBackground::Blur | NowPlayingBackground::Solid => {
                let size = w.viewport_size();
                let blurred = self.stage.backdrop == NowPlayingBackground::Blur;
                let request = StaticMaterial {
                    width: f32::from(size.width).round() as u32,
                    height: f32::from(size.height).round() as u32,
                    blurred,
                    light,
                    accent: self.stage.fallback_color,
                    base: self.stage.background_color.unwrap_or(if light {
                        if blurred { 0xf2f2f6 } else { 0xf4f4f7 }
                    } else {
                        0x17181a
                    }),
                    asset: if blurred {
                        self.model.cover_url.clone()
                    } else {
                        self.stage.background_image.clone()
                    },
                };
                // Until the background texture arrives, keep white lyrics readable.
                layer = layer.bg(rgb(if self.stage.static_layer.texture.is_none() {
                    if light { 0x080e17 } else { 0x0b0e16 }
                } else { request.base }));
                let loader = self.stage.material_loader.clone();
                let state = &mut self.stage.static_layer;
                state.requested = Some(request.clone());
                if !state.work
                    && state.applied.as_ref() != Some(&request)
                    && let Some(load) = loader
                {
                    state.work = true;
                    cx.spawn(async move |weak, cx| {
                        let k = request.clone();
                        let texture = cx
                            .background_executor()
                            .spawn(async move { load(&k) })
                            .await;
                        let _ = weak.update(cx, |view, cx| {
                            let s = &mut view.stage.static_layer;
                            s.work = false;
                            if s.requested.as_ref() == Some(&request) {
                                let fade = view.stage.full_motion
                                    && s.applied.as_ref().is_some_and(|old| {
                                        old.asset != request.asset && old.blurred && request.blurred
                                    });
                                let old = s.texture.replace(texture);
                                s.previous = if fade { old } else { None };
                                s.changed = Some(Instant::now());
                                s.applied = Some(request);
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
                if let Some(tex) = state.texture.as_ref() {
                    let opacity = if state.previous.is_some() && self.stage.full_motion {
                        (state
                            .changed
                            .map_or(1., |t| t.elapsed().as_secs_f32() / 0.4))
                        .clamp(0., 1.)
                    } else {
                        1.
                    };
                    if let Some(old) = state.previous.as_ref().filter(|_| opacity < 1.) {
                        layer = layer.child(
                            gpui::img(old.clone())
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Fill),
                        );
                        w.request_animation_frame();
                    } else {
                        state.previous = None;
                    }
                    layer = layer.child(
                        div()
                            .absolute()
                            .inset_0()
                            .opacity(1. - (1. - opacity).powi(3))
                            .child(
                                gpui::img(tex.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Fill),
                            ),
                    );
                }
                layer
            }
        }
    }
    pub(super) fn render_cover_column(
        &self,
        g: StageGeometry,
        w: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = &self.model;
        let names=m.track_artist.split(" / ").map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>();
        let mut parts=vec![(m.track_title.clone(),"\n".into())];
        parts.extend(names.iter().enumerate().map(|(i,name)|(name.to_string(),if i+1<names.len(){" / ".into()}else{"\n".into()})));
        let album_index=parts.len();
        parts.push((m.track_album.clone(),String::new()));
        let focus={let mut doc=self.metadata_selection.borrow_mut();doc.sync(parts);doc.focus.get_or_insert_with(||cx.focus_handle()).clone()};
        let span=|index|crate::home_text::selection::Span {document:self.metadata_selection.clone(),index,focus:focus.clone(),
            cursor:if index==0 {gpui::CursorStyle::IBeam}else{gpui::CursorStyle::PointingHand}};
        let copy_selection=self.metadata_selection.clone();
        let r = m.appearance.cover_radius as f32;
        let (title, artist, album) = match self.stage.page_background_ink {
            Some((text, muted)) => (text, muted, muted),
            None => match twilight_ui::ActiveThemeState::try_global(cx).map(|t| t.playback_theme()) {
                Some(t) => (
                    t.tokens.color("playback.track.title"),
                    t.tokens.color("playback.track.artist"),
                    t.tokens.color("playback.track.album"),
                ),
                None => (
                    Hsla::white(),
                    Hsla::white().opacity(0.78),
                    Hsla::white().opacity(0.48),
                ),
            },
        };
        let side = g.stacked && !g.single;
        let light = m.theme_mode == ThemeMode::Light;
        let art = css::surface(
            audit(
                "playing-cover-frame",
                div()
                    .flex_shrink_0()
                    .size(px(g.cover))
                    .rounded(px(r))
                    .shadow(vec![gpui::BoxShadow {
                        color: if light {
                            Hsla::from(rgb(0x0f172a)).opacity(0.28)
                        } else {
                            Hsla::black().opacity(0.55)
                        },
                        offset: gpui::point(px(0.), px(26.)),
                        // GPUI's shader accepts Gaussian sigma; CSS blur is twice sigma.
                        blur_radius: px(35.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .child(cover_image(
                        m.cover_url.as_deref(),
                        r,
                        m.theme_mode == ThemeMode::Light,
                    ))
                    .when(!light, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(px(r))
                                .border_1()
                                .border_color(Hsla::white().opacity(0.06)),
                        )
                    }),
            ),
            "div",
            &["cover-frame"],
        );
        let mut meta = div()
            .track_focus(&focus)
            .on_mouse_down_out(cx.listener(|view,_,_,cx| {
                if view.context_menu.is_none() && view.metadata_selection.borrow().selected_text().is_some() {
                    view.metadata_selection.borrow_mut().clear();cx.notify();
                }
            }))
            .on_key_down(move |event,_,cx| {
                if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
                    && event.keystroke.key.eq_ignore_ascii_case("c")
                    && let Some(text)=copy_selection.borrow().selected_text()
                {cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));cx.stop_propagation();}
            })
            .when(!(g.stacked && g.single), |d| d.w_full())
            // The metadata never grows past the cover column into the lyric side.
            .max_w_full()
            .min_w_0()
            .font_features(metadata_font_features(false))
            .flex()
            .flex_col()
            .when(side, |v| v.flex_1())
            .when(g.single, |v| v.text_center().items_center())
            .child(css::surface(
                div()
                    .on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("playing-track-title".into(), b, cx)
                    })
                    .max_w_full()
                    .min_w_0()
                    .text_size(px(if w <= 760. { 28. } else { 32. }))
                    .line_height(px(if w <= 760. { 34. } else { 39. }))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(title)
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|view, e: &gpui::MouseDownEvent, w, cx| {
                            view.open_stage_menu(
                                e.position,
                                Some(view.model.track_title.clone()),
                                w,
                                cx,
                            )
                        }),
                    )
                    .child(
                        crate::home_text::TrackedText::new(
                            "playing-title-text",
                            m.track_title.clone(),
                        )
                        .tracking(px(if w <= 760. { -0.28 } else { -0.32 }))
                        .css_tracking()
                        .selectable(span(0))
                        .line_clamp(2),
                    ),
                "h1",
                &["track-title"],
            ));
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        if !m.track_artist.is_empty() {
            let mut artists = div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .when(g.single, |d| d.justify_center())
                .mt(px(10.))
                .text_color(artist)
                .text_size(px(if w <= 760. { 16. } else { 18. }))
                .line_height(px(if w <= 760. { 20. } else { 21. }))
                .font_weight(FontWeight::BOLD);
            for (i, name) in m
                .track_artist
                .split(" / ")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .enumerate()
            {
                if i > 0 {
                    artists = artists.child(" / ");
                }
                let action = self.actions.clone();
                let name = name.to_string();
                let target = name.clone();
                let copy = name.clone();
                let selection=self.metadata_selection.clone();
                artists = artists.child(css::control(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(format!("playing-artist-{i}"), b, cx)
                        })
                        .id(format!("playing-artist-{i}"))
                        .role(gpui::Role::Button)
                        .aria_label(if locale.is_en() {
                            format!("Open artist: {name}")
                        } else {
                            format!("打开歌手：{name}")
                        })
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, e: &gpui::MouseDownEvent, w, cx| {
                                view.open_stage_menu(e.position, Some(copy.clone()), w, cx)
                            }),
                        )
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        // A long credit wraps inside the column and ellipsizes instead of
                        // running across the lyrics.
                        .min_w_0()
                        .max_w_full()
                        .on_click(move |event, _, _| {
                            if matches!(event,gpui::ClickEvent::Keyboard(_)) || selection.borrow().allow_click(i+1) {
                                action.dispatch(&PlayingMusicAction::OpenArtist(target.clone()))
                            }
                        })
                        .child(crate::home_text::TrackedText::new(format!("playing-artist-text-{i}"),name).line_clamp(2).selectable(span(i+1))),
                    "span",
                    &["cover-metadata-link"],
                    |style| style.underline(),
                ));
            }
            meta = meta.child(css::surface(artists, "p", &["track-artist"]));
        }
        if !m.track_album.is_empty() {
            let action = self.actions.clone();
            let selection=self.metadata_selection.clone();
            meta = meta.child(css::surface(
                div()
                    .mt(px(4.))
                    .text_size(px(14.))
                    .line_height(px(23.1))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(album)
                    .max_w_full()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(css::control(
                        div()
                            .on_children_prepainted(|b, _, cx| {
                                twilight_ui::audit::record("playing-cover-album".into(), b, cx)
                            })
                            .id("playing-cover-album")
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|view, e: &gpui::MouseDownEvent, w, cx| {
                                    view.open_stage_menu(
                                        e.position,
                                        Some(view.model.track_album.clone()),
                                        w,
                                        cx,
                                    )
                                }),
                            )
                            .role(gpui::Role::Button)
                            .aria_label(if locale.is_en() {
                                format!("Open album: {}", m.track_album)
                            } else {
                                format!("打开专辑：{}", m.track_album)
                            })
                            .focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .max_w_full()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .on_click(move |event, _, _| {
                                if matches!(event,gpui::ClickEvent::Keyboard(_)) || selection.borrow().allow_click(album_index) {
                                    action.dispatch(&PlayingMusicAction::OpenAlbum)
                                }
                            })
                            .child(crate::home_text::TrackedText::new("playing-album-text",m.track_album.clone()).line_clamp(1).selectable(span(album_index))),
                        "span",
                        &["cover-metadata-link"],
                        |style| style.underline(),
                    )),
                "p",
                &["track-album"],
            ));
        }
        let col = div()
            .w(px(g.cover_col))
            .max_w_full()
            .min_w_0()
            .flex_shrink_0()
            .when(g.cover_shift != 0., |d| d.relative().left(px(g.cover_shift)))
            .pb(px(g.cover_lift))
            .flex()
            .items_center()
            .when(!side, |d| d.flex_col())
            .gap(px(if g.stacked { 22. } else { 18. }))
            .child(twilight_ui::playback_surface_motion::cover(art,true,m.cover_url.clone(),r))
            .child(css::surface(
                audit("playing-cover-meta", meta),
                "div",
                &["cover-meta"],
            ));
        css::surface(
            audit("playing-cover-column", col),
            "section",
            &["cover-column"],
        )
        .into_any_element()
    }
    pub(super) fn open_stage_menu(
        &mut self,
        pos: gpui::Point<gpui::Pixels>,
        metadata: Option<String>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let size = w.viewport_size();
        let anchor = gpui::point(
            pos.x.min(size.width - px(260.)).max(px(8.)),
            pos.y
                .min(
                    size.height
                        - px(if metadata.is_some() {
                            52.
                        } else {
                            let m = &self.model.movie;
                            if !m.active_track {
                                132.
                            } else if !m.available {
                                248.
                            } else if !m.enabled {
                                288.
                            } else if m.offset != 0. {
                                432.
                            } else {
                                396.
                            }
                        }),
                )
                .max(px(8.)),
        );
        let metadata=metadata.map(|whole|self.metadata_selection.borrow().selected_text().unwrap_or(whole));
        self.context_menu = Some((anchor, metadata));
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn render_stage_menu(
        &self,
        pos: gpui::Point<gpui::Pixels>,
        text: Option<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let light = self.model.theme_mode == twilight_theme::ThemeMode::Light;
        let border = if light {
            rgba(0x00000020)
        } else {
            rgba(0xffffff22)
        };
        let mut menu = div()
            .absolute()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .left(pos.x)
            .top(pos.y)
            .w(px(232.))
            .p(px(5.))
            .rounded(px(6.))
            .bg(if light { rgb(0xffffff) } else { rgb(0x202020) })
            .border_1()
            .border_color(border)
            .shadow_lg()
            .text_color(if light { rgb(0x212121) } else { rgb(0xeeeeee) });
        let mut items = Vec::new();
        if text.is_some() {
            items.push((
                "pm-copy",
                twilight_ui::l(locale, "复制", "Copy").to_owned(),
                None,
            ));
        } else {
            items.push((
                "pm-edit-lyrics",
                twilight_ui::l(locale, "歌词个性化", "Lyric Style").into(),
                Some(PlayingMusicAction::ToggleCustomizer),
            ));
            items.push((
                "pm-edit-appearance",
                twilight_ui::l(locale, "定制此区域外观", "Customize Area Appearance").into(),
                Some(PlayingMusicAction::OpenPlayerAppearance),
            ));
            items.push((
                "pm-apple-page",
                twilight_ui::l(locale, "切换到 Apple Music 风格", "Switch to Apple Music Style").into(),
                Some(PlayingMusicAction::SetLayout(NowPlayingLayout::AppleMusic)),
            ));
            let m = &self.model.movie;
            if m.active_track {
                if !m.enabled || m.available {
                    let cinema = self.model.mv_mode == twilight_gpu_fx::MvDisplayMode::Cinema;
                    items.push((
                        "pm-mv-cinema",
                        if cinema {
                            twilight_ui::l(locale, "退出纯享 MV", "Exit Pure MV")
                        } else {
                            twilight_ui::l(locale, "播放纯享 MV", "Play Pure MV")
                        }
                        .into(),
                        Some(PlayingMusicAction::SetMvMode(if cinema {
                            twilight_gpu_fx::MvDisplayMode::Ambient
                        } else {
                            twilight_gpu_fx::MvDisplayMode::Cinema
                        })),
                    ));
                }
                if m.available {
                    items.push((
                        "pm-mv-audio",
                        if self.model.mv_original_audio {
                            twilight_ui::l(locale, "切回歌曲音源", "Switch to Track Audio")
                        } else {
                            twilight_ui::l(locale, "播放 MV 原声", "Play MV Original Audio")
                        }
                        .into(),
                        Some(PlayingMusicAction::ToggleMvOriginalAudio),
                    ));
                }
                items.push((
                    "pm-mv-enable",
                    if m.enabled {
                        twilight_ui::l(locale, "关闭背景 MV", "Disable Background MV")
                    } else {
                        twilight_ui::l(locale, "开启背景 MV", "Enable Background MV")
                    }
                    .into(),
                    Some(PlayingMusicAction::ToggleMovieEnabled),
                ));
                let source = if m.preferred_source == "ncm" {
                    if m.provider_id == "bili" {
                        twilight_ui::l(
                            locale,
                            "网易云（已回退 B站）",
                            "NetEase (Fallback: Bilibili)",
                        )
                    } else {
                        twilight_ui::l(locale, "网易云", "NetEase")
                    }
                } else if m.provider_id == "ncm" {
                    twilight_ui::l(
                        locale,
                        "哔哩哔哩优先（已切网易云）",
                        "Bilibili First (Switched: NetEase)",
                    )
                } else {
                    twilight_ui::l(locale, "哔哩哔哩优先", "Bilibili First")
                };
                items.push((
                    "pm-mv-source",
                    if locale.is_en() {
                        format!("MV Source: {source}")
                    } else {
                        format!("MV 来源：{source}")
                    },
                    Some(PlayingMusicAction::CycleMovieSource),
                ));
                if m.available && m.enabled {
                    let quality = match m.preferred_quality.as_str() {
                        "1080p" => twilight_ui::l(locale, "超清 1080P", "1080P FHD"),
                        "720p" => twilight_ui::l(locale, "高清 720P", "720P HD"),
                        "480p" => twilight_ui::l(locale, "标清 480P", "480P SD"),
                        _ => twilight_ui::l(locale, "自动", "Auto"),
                    };
                    items.push((
                        "pm-mv-quality",
                        if locale.is_en() {
                            format!("MV Quality: {quality}")
                        } else {
                            format!("MV 画质：{quality}")
                        },
                        Some(PlayingMusicAction::CycleMovieQuality),
                    ));
                    items.push((
                        "pm-mv-earlier",
                        twilight_ui::l(locale, "MV 画面提前 0.5 秒", "MV Video -0.5s").into(),
                        Some(PlayingMusicAction::AdjustMovieOffset(-0.5)),
                    ));
                    items.push((
                        "pm-mv-later",
                        twilight_ui::l(locale, "MV 画面延后 0.5 秒", "MV Video +0.5s").into(),
                        Some(PlayingMusicAction::AdjustMovieOffset(0.5)),
                    ));
                    if m.offset != 0. {
                        items.push((
                            "pm-mv-reset",
                            if locale.is_en() {
                                format!("Reset MV Sync ({:+}s)", m.offset)
                            } else {
                                format!("重置 MV 同步 ({:+}s)", m.offset)
                            },
                            Some(PlayingMusicAction::ResetMovieOffset),
                        ));
                    }
                }
            }
        }
        for (id, label, action) in items {
            let glyph = match id {
                "pm-edit-lyrics" => '\u{e6ee}',
                "pm-edit-appearance" => '\u{e6c8}',
                "pm-apple-page" => '\u{e660}',
                "pm-mv-cinema" if self.model.mv_mode == twilight_gpu_fx::MvDisplayMode::Cinema => {
                    '\u{e1ce}'
                }
                "pm-mv-cinema" => '\u{e3d2}',
                "pm-mv-audio" if self.model.mv_original_audio => '\u{e340}',
                "pm-mv-audio" => '\u{e44a}',
                "pm-mv-enable" => '\u{e792}',
                "pm-mv-source" => '\u{e0a0}',
                "pm-mv-quality" => '\u{e434}',
                "pm-mv-earlier" => '\u{e6a8}',
                "pm-mv-later" => '\u{e6a6}',
                "pm-mv-reset" => '\u{e038}',
                _ => '\u{e1ca}',
            };

            if id == "pm-mv-cinema" || (id == "pm-mv-enable" && self.model.movie.enabled && !self.model.movie.available) {
                menu = menu.child(div().mx(px(6.)).my(px(4.)).h(px(1.)).bg(border));
            }
            let copy = text.clone();
            menu = menu.child(audit(
                id,
                div().w_full().child(
                    div()
                        .id(id)
                        .role(gpui::Role::Button)
                        .aria_label(label.clone())
                        .focusable()
                        .tab_stop(true)
                        .w_full()
                        .px(px(9.))
                        .min_h(px(36.))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0xffffff19)))
                        .focus_visible(|s| s.bg(rgba(0xffffff19)))
                        .on_click(
                            cx.listener(move |v, _, _, cx| {
                                if !matches!(action, Some(PlayingMusicAction::AdjustMovieOffset(_)))
                                {
                                    v.context_menu = None;
                                }
                                if let Some(t) = &copy {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        t.clone(),
                                    ));
                                } else if let Some(action) = &action {
                                    v.actions.dispatch(action);
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .text_size(px(14.))
                        .child(
                            div()
                                .font_family("Phosphor")
                                .text_size(px(16.))
                                .child(glyph.to_string()),
                        )
                        .child(label),
                ),
            ));
        }
        div()
            .absolute()
            .inset_0()
            .child(div().absolute().inset_0().occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, _, cx| {
                    v.context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            ))
            .child(menu)
    }

    pub(super) fn pending_label(&self) -> Option<&'static str> {
        self.pending_label_for(twilight_ui::UiLocale::ZhCn)
    }

    pub(super) fn pending_label_for(&self, locale: twilight_ui::UiLocale) -> Option<&'static str> {
        match self.stage.lyrics {
            LyricReadState::Loading => Some(twilight_ui::l(locale, "加载歌词…", "Loading lyrics…")),
            LyricReadState::Failed(_) => Some(twilight_ui::l(
                locale,
                "歌词加载失败",
                "Failed to load lyrics",
            )),
            LyricReadState::Ready => None,
        }
    }
}
