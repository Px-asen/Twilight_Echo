#[path="home_archive.rs"]
mod archive;
#[path="home_archive_css.rs"]
pub(super) mod archive_css;
#[path="home_hero_transport.rs"]
mod hero_transport;
#[path="home_shortcuts.rs"]
mod shortcuts;
#[path="home_recent.rs"]
mod recent;
#[path="home_echo.rs"]
pub(super) mod echo;
use super::LocalPagesView;
use super::home_css;
use twilight_ui::native_style_scope::NativeStyleElement as _;
use super::helpers::*;
use super::types::*;
use chrono::{Datelike, Timelike};
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, ObjectFit, SharedString, Window, div, img,
    linear_color_stop, linear_gradient, point, px, rgb, rgba,
};
use std::sync::Arc;
use twilight_core::PlaybackOrderMode;
use twilight_theme::ThemeIconSlot;
use twilight_theme::presets::BuiltInThemePresetId;
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, CoverImg, HeroDeckVariant, ThemeIcon, UiLocale,
    hero_deck_image_source, hsla_from_rgb_u8, l, resolve_image_source, ui_svg_icon, ui_svgs,
};

// Fit old CSS backdrop art into the space between the native title and album
// cover. The fades keep the track text legible on both light and dark cards.
fn feature_backdrop(
    image: Arc<gpui::Image>, center: f32, height: f32, paper: gpui::Hsla, dark: bool,
) -> gpui::Div {
    let width = height * 1.23;
    let fade = |angle, end| div().absolute().inset_0().bg(linear_gradient(
        angle, linear_color_stop(paper, 0.), linear_color_stop(paper.opacity(0.), end),
    ));
    div().absolute().top_0().left(px(center - width / 2.)).w(px(width)).h(px(height))
        .child(img(image).size_full().object_fit(ObjectFit::Contain).opacity(if dark { 0.68 } else { 0.96 }))
        .child(fade(90., 0.29)).child(fade(270., 0.20)).child(fade(0., 0.12))
}

#[derive(Default)]
struct HomeCssMeasurements {
    sheet: usize,
    home: Option<twilight_theme::native_style::ContainerSize>,
    card: Option<twilight_theme::native_style::ContainerSize>,
}
fn home_semantic()->twilight_theme::native_style::Element {
    home_css::inner()
}
fn observe_home_size(state:&gpui::Entity<HomeCssMeasurements>,card:bool,size:twilight_theme::native_style::ContainerSize,w:&mut Window,cx:&mut gpui::App) {
    let changed=state.update(cx,|value,_|{
        let slot=if card{&mut value.card}else{&mut value.home};
        let changed=slot.is_none_or(|old|(old.width-size.width).abs()>0.001 || (!card&&(old.height-size.height).abs()>0.001));
        *slot=Some(size);changed
    });
    if changed {w.request_layout_retry();}
}

fn audit_home_panel(id:&'static str)->impl IntoElement {
    gpui::canvas(move|bounds,_,cx|twilight_ui::audit::record(id.into(),vec![bounds],cx),|_,_,_,_|{}).absolute().inset_0().size_full()
}
fn appearance_reference_mask(font_size:f32, color:gpui::Hsla)->impl IntoElement {
    div().absolute().left_0().right_0().top(gpui::relative(0.5)).mt(px(-font_size*0.35))
        .h(px(font_size*0.7)).rounded(px(font_size*0.25)).bg(color.opacity(0.24))
}
/// Original Sound Field jackets: motifs derive from the first UTF-16 code unit.
/// A real cover paints over the fallback, so a broken artwork URL still leaves the identity visible.
fn sound_field_jacket(title:&str,src:Option<&str>,side:f32,radius:f32,theme:&ActiveThemeState)->AnyElement {
    let code=title.encode_utf16().next().unwrap_or(0)%3;
    let ink=theme.tokens.color("color.neutral.900");
    let primary=theme.tokens.color("color.primary.500");
    let cyan=theme.tokens.color("--te-accent-cyan");
    let base=theme.tokens.color("color.neutral.100");
    let blend=|base:gpui::Hsla,over:gpui::Hsla,alpha:f32|->gpui::Hsla{
        let a:gpui::Rgba=base.into();let b:gpui::Rgba=over.into();
        gpui::Rgba{r:a.r+(b.r-a.r)*alpha,g:a.g+(b.g-a.g)*alpha,b:a.b+(b.b-a.b)*alpha,a:1.}.into()
    };
    let bg=match code {0=>blend(base,theme.tokens.color("color.primary.300"),0.35),1=>blend(base,cyan,0.2),_=>theme.tokens.color("color.neutral.200")};
    let motif=match code {
        0=>div().absolute().left(px(side*0.40)).top(px(side*0.30)).size(px(side*1.1)).rounded_full().border(px(28.)).border_color(primary.opacity(0.25)),
        1=>div().absolute().left(px(side*0.10)).top(px(side*0.50)).size(px(side)).rounded_tl(px(side*0.42)).bg(cyan.opacity(0.35)),
        _=>div().absolute().left(px(side*0.66)).top(px(side*0.32)).w(px(side*0.26)).h(px(side*0.85)).bg(ink.opacity(0.17)).child(div().absolute().left(px(-28.)).top(px(32.)).size_full().bg(primary.opacity(0.26))),
    };
    let mut wave=div().flex().items_center().gap(px(2.)).h(px(24.));
    for h in [8.,16.,22.,12.,17.,8.] {wave=wave.child(div().w(px(2.)).h(px(h)).rounded_full().bg(primary));}
    div().relative().w_full().h(px(side)).rounded(px(radius)).overflow_hidden().bg(bg).text_color(ink).child(motif)
        .child(div().absolute().inset_0().p(px(side*0.1)).flex().flex_col().justify_between().child(wave)
               .child(div().w_full().text_center().text_size(px(54.)).line_height(px(54.)).font_weight(FontWeight::MEDIUM).child(title.chars().next().unwrap_or('S').to_string()))
               .child(div().text_size(px(8.)).line_height(px(8.)).font_weight(FontWeight::MEDIUM).child("SOUND FIELD")))
        .when_some(src.filter(|s|!s.trim().is_empty()),|d,src|d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().object_fit(ObjectFit::Cover))).into_any_element()
}
struct HomeRenderCtx<'a> {
    dark: bool,
    compact: bool,
    m: &'a LocalPagesViewModel,
    home_neutral_50: gpui::Hsla,
    home_soft: gpui::Hsla,
    home_ink: gpui::Hsla,
    home_muted: gpui::Hsla,
    home_card: gpui::Hsla,
    home_line: gpui::Hsla,
    home_accent: gpui::Hsla,
    home_cyan: gpui::Hsla,
    viewport_width: f32,
    border_px: f32,
    now: chrono::DateTime<chrono::FixedOffset>,
    locale: UiLocale,
    weekday: &'static str,
    greeting: &'static str,
    is_zen: bool,
    muted: gpui::Rgba,
    border_subtle: gpui::Rgba,
    card_surface: gpui::Rgba,
    hero_bg: gpui::Background,
    hero_track: Option<&'a LibraryTrackItem>,
    act_shuffle: LocalPagesActions,
    act_play: LocalPagesActions,
    act_songs: LocalPagesActions,
    act_albums: LocalPagesActions,
    act_artists: LocalPagesActions,
    act_import: LocalPagesActions,
    track_count: usize,
    album_count: usize,
    artist_count: usize,
    total_minutes: u64,
    css_measurements: Option<gpui::Entity<HomeCssMeasurements>>,
}

impl LocalPagesView {
    pub(super) fn render_home(
        &mut self,
        dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let variant = resolve_home_variant(
            self.model.home_page_mode,
            self.model.total_library_tracks,
            self.model.preset_id,
        );
        if matches!(variant, HomeVariant::ArchiveHome) {
            self.archive_tab.get_or_insert(!self.model.recent_tracks.is_empty());
        } else {
            self.archive_tab=None; self.archive_page=0;
        }
        self.home_locator.reset(Some(variant));
        self.mount_online_dashboard(variant==HomeVariant::OnlineHome,cx);
        let css_measurements=if ActiveThemeState::for_window(window,cx).and_then(|t|t.workshop_runtime.as_ref()).is_some() {
            let state=window.use_keyed_state("home-css-measurements",cx,|_,_|HomeCssMeasurements::default());
            let sheet=ActiveThemeState::for_window(window,cx).and_then(|t|t.workshop_runtime.as_ref()).map(|r|Arc::as_ptr(&r.native_stylesheet) as usize).unwrap();
            state.update(cx,|value,_|{if value.sheet!=sheet{*value=HomeCssMeasurements{sheet,..Default::default()}}});
            Some(state)
        }else{None};
        let m = &self.model;
        let theme = twilight_ui::ActiveThemeState::for_window(window, cx)
            .unwrap_or_else(|| cx.global::<twilight_ui::ActiveThemeState>());
        let home_style=if variant==HomeVariant::LocalHome {
            twilight_ui::native_style_scope::current(window,cx).map(|c|c.compute(home_css::home()))
        }else{None};
        let local_color=|variable:&str,token:&str|home_style.as_ref()
            .and_then(|s|s.variables.get(variable))
            .and_then(|v|twilight_theme::native_style::Color::parse(v))
            .and_then(|c|match c{twilight_theme::native_style::Color::Rgba([r,g,b,a])=>Some(gpui::Rgba{r:r as f32/255.,g:g as f32/255.,b:b as f32/255.,a:a as f32/255.}.into()),_=>None})
            .unwrap_or_else(||theme.tokens.color(token));
        let home_ink = local_color("--home-ink","color.neutral.900");
        let home_muted = local_color("--home-muted","color.neutral.500");
        let home_card = local_color("--home-card","surface.card");
        let home_line = local_color("--home-line","surface.cardBorder");
        let home_accent = local_color("--home-accent","color.primary.500");
        let home_cyan = theme.tokens.color("--te-accent-cyan");
        let home_neutral_50 = theme.tokens.color("color.neutral.50");
        let rgba_array = |color: gpui::Hsla, alpha: f32| {
            let rgb = color.to_rgb();
            [rgb.r, rgb.g, rgb.b, alpha]
        };
        self.home_ambient
            .update(twilight_gpu_fx::ambient::AmbientState {
                accent: rgba_array(home_accent, 0.16),
                cyan: rgba_array(home_cyan, 0.15),
                seconds: self
                    .home_visual_frame
                    .unwrap_or_else(|| self.home_animation_started.elapsed().as_secs_f32()),
                scale: window.scale_factor(),
            });
        let viewport_width = window.viewport_size().width.as_f32();
        // CSS borders are snapped down to an integral device pixel by Chromium.
        let border_px = window.scale_factor().floor() / window.scale_factor();
        let locale = ActiveLocaleState::current(cx);
        let now = self
            .home_visual_clock
            .unwrap_or_else(|| chrono::Local::now().fixed_offset());
        let weekday = if locale.is_en() {
            ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
        } else {
            ["周日", "周一", "周二", "周三", "周四", "周五", "周六"]
        }[now.weekday().num_days_from_sunday() as usize];
        let greeting = match now.hour() {
            0..5 => l(locale, "夜深了", "Late Night"),
            5..11 => l(locale, "早上好", "Good Morning"),
            11..14 => l(locale, "中午好", "Good Noon"),
            14..18 => l(locale, "下午好", "Good Afternoon"),
            _ => l(locale, "晚上好", "Good Evening"),
        };
        let is_neon = m.preset_id == BuiltInThemePresetId::NeonGradient;
        let is_zen = m.preset_id == BuiltInThemePresetId::ZenMinimal;
        let muted = if dark { rgb(0x8e95a5) } else { rgb(0x64748b) };
        let border_subtle = if is_neon {
            rgba(0xff3fa432)
        } else if dark {
            rgba(0xffffff14)
        } else {
            rgba(0x0f172a12)
        };
        let card_surface = if is_neon {
            rgba(0x140824cc)
        } else if is_zen && !dark {
            rgba(0xfbfaf6f5)
        } else if dark {
            rgba(0xffffff08)
        } else {
            rgba(0xffffffef)
        };
        let hero_bg = if is_neon {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(20, 12, 38, 0.90), 0.0),
                linear_color_stop(hsla_from_rgb_u8(26, 22, 68, 0.88), 1.0),
            )
        } else if is_zen && !dark {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(242, 243, 245, 0.96), 0.0),
                linear_color_stop(hsla_from_rgb_u8(229, 232, 240, 0.96), 1.0),
            )
        } else if m.preset_id==BuiltInThemePresetId::StudioSplit && dark {
            linear_gradient(105.,linear_color_stop(rgb(0x131415),0.),linear_color_stop(rgb(0x181f29),1.))
        } else if dark {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(22, 24, 30, 0.96), 0.0),
                linear_color_stop(hsla_from_rgb_u8(24, 38, 68, 0.94), 1.0),
            )
        } else {
            linear_gradient(
                105.0,
                linear_color_stop(hsla_from_rgb_u8(252, 253, 255, 0.98), 0.0),
                linear_color_stop(hsla_from_rgb_u8(194, 212, 252, 0.92), 1.0),
            )
        };

        let hero_track = m.featured_track();
        let act_shuffle = self.actions.clone();
        let act_play = self.actions.clone();
        let act_songs = self.actions.clone();
        let act_albums = self.actions.clone();
        let act_artists = self.actions.clone();
        let act_import = self.actions.clone();

        let track_count = m.total_library_tracks.max(m.tracks.len());
        let album_count = m.albums.len();
        let artist_count = m.artists.len();
        let total_minutes = (m.total_library_duration_sec.max(0.0) / 60.0).round() as u64;

        let hctx = HomeRenderCtx {
            dark,
            compact: theme.runtime.modes.library.as_ref().and_then(|m|m.density)==Some(twilight_theme::modes::ThemeLibraryDensity::Compact),
            m,
            home_soft: theme.tokens.color("surface.subtle"),
            home_neutral_50,
            home_ink,
            home_muted,
            home_card,
            home_line,
            home_accent,
            home_cyan,
            viewport_width,
            border_px,
            now,
            locale,
            weekday,
            greeting,
            is_zen,
            muted,
            border_subtle,
            card_surface,
            hero_bg,
            hero_track,
            act_shuffle,
            act_play,
            act_songs,
            act_albums,
            act_artists,
            act_import,
            track_count,
            album_count,
            artist_count,
            total_minutes,
            css_measurements:css_measurements.clone(),
        };
        // The default preset's own home. Workshop stylesheets and appearance previews keep the
        // CSS-addressable dashboard below, since they style its selectors.
        if variant==HomeVariant::LocalHome && m.preset_id==BuiltInThemePresetId::TwilightEchoDefault
            && !self.appearance_preview && css_measurements.is_none() && !twilight_ui::classic_frontend(cx)
        {
            let host_width=(self.home_host_width.unwrap_or(viewport_width)-10.).max(0.);
            let side=twilight_ui::nova::margin((host_width*0.042).clamp(24.,64.));
            let content_width=(host_width.min(twilight_ui::nova::column(1440.))-side*2.).max(280.);
            let page=self.render_echo_home(&hctx,content_width,window,cx)
                .w_full().max_w(px(twilight_ui::nova::column(1440.))).mx_auto().px(px(side)).pt(px(twilight_ui::nova::space(76.))).pb(px(136.));
            return self.home_locator.wrap(page,self.home_chrome,self.appearance_preview,cx);
        }
        // The same preset's streaming home. It draws to the edges, so it lays out its own margins.
        if variant==HomeVariant::OnlineHome && self.online_feed.is_some() && m.preset_id==BuiltInThemePresetId::TwilightEchoDefault
            && !self.appearance_preview && css_measurements.is_none() && !twilight_ui::classic_frontend(cx)
        {
            let host_width=(self.home_host_width.unwrap_or(viewport_width)-10.).max(0.);
            let page=self.render_online_echo(greeting,now,host_width,window,cx);
            return self.home_locator.wrap(page,self.home_chrome,self.appearance_preview,cx);
        }
        let page_content = match variant {
            HomeVariant::LocalHome => self.render_local_home(&hctx,window,cx),
            _=>div().child(match variant {
            HomeVariant::OnlineHome if self.online_feed.is_some() => self.online_dashboard(greeting,window,cx),
            HomeVariant::OnlineHome => self.render_online_home(&hctx),
            HomeVariant::ArchiveHome => self.render_archive_home(&hctx, window, cx),
            HomeVariant::NightHarborHome => self.render_night_harbor_home(&hctx, cx),
            HomeVariant::SoundFieldHome => self.render_sound_field_home(&hctx, window.viewport_size().height.as_f32(),cx),
            HomeVariant::LocalHome=>unreachable!(),
            }),
        };
        let host_width = (self.home_host_width.unwrap_or(viewport_width)-10.).max(0.);
        let studio=m.preset_id==BuiltInThemePresetId::StudioSplit;
        let (max_width,side,top)=match variant {
            HomeVariant::ArchiveHome => (1400.,(host_width*0.04).clamp(24.,64.),72.),
            HomeVariant::NightHarborHome => (1416.,(host_width*0.042).clamp(24.,66.),64.),
            HomeVariant::SoundFieldHome => (1560.,if host_width<=1100.{24.}else{32.},78.),
            HomeVariant::LocalHome if studio => (8192.,14.,58.),
            HomeVariant::LocalHome if is_zen => (900.,(viewport_width*0.034).clamp(24.,48.),76.),
            HomeVariant::LocalHome if is_neon => (1280.,(viewport_width*0.028).clamp(24.,48.),76.),
            HomeVariant::LocalHome if self.appearance_preview => (1280.,(viewport_width*0.034).clamp(24.,48.),72.),
            HomeVariant::LocalHome => (1280.,(viewport_width*0.034).clamp(24.,48.),76.),
            HomeVariant::OnlineHome if self.online_feed.is_some() => (1320.,(viewport_width*0.034).clamp(22.,48.),64.),
            HomeVariant::OnlineHome => (8192.,36.,24.),
        };
        let side=if variant==HomeVariant::LocalHome && hctx.compact {(viewport_width*0.028).clamp(18.,36.)}else{side};
        
        let padded_content = page_content
            .when(variant==HomeVariant::ArchiveHome || variant==HomeVariant::LocalHome && m.preset_id==BuiltInThemePresetId::TwilightEchoDefault,
                |mut d| { d.style().preserve_fractional_padding=Some(true); d })
            .w_full()
            .max_w(px(max_width)).mx_auto().px(px(side)).pt(px(top)).pb(px(if matches!(variant,HomeVariant::LocalHome|HomeVariant::ArchiveHome) {120.}else{124.}));
        let padded_content=if variant==HomeVariant::LocalHome {
            padded_content.css_scope("main", &["home-inner"])
                .css_attribute(home_css::COMPONENT, "")
                .css_baseline("container-name", "dashboard")
                .css_baseline("container-type", "inline-size")
                .css_baseline("font-size", "14px")
                .observe_layout(move|size,w,cx|{if let Some(state)=&css_measurements{observe_home_size(state,false,size,w,cx)}}).into_any_element()
        }else if variant==HomeVariant::ArchiveHome {
            archive_css::surface(padded_content,"div", &["archive-page"]).into_any_element()
        }else{padded_content.into_any_element()};
        self.home_locator.wrap(padded_content,self.home_chrome,self.appearance_preview,cx)
    }

    fn render_local_home(&self, hctx: &HomeRenderCtx<'_>,window:&mut Window,cx:&mut Context<Self>) -> gpui::Div {
        let HomeRenderCtx {
            dark, m, home_neutral_50, home_ink, home_muted, home_card, home_line, home_accent,
            home_cyan, viewport_width, border_px, now, locale, weekday, greeting, is_zen,
            muted, border_subtle, card_surface, hero_bg, hero_track,
            act_shuffle, act_play, act_songs, act_albums, act_artists, act_import,
            track_count, album_count, artist_count, total_minutes: _, ..
        } = hctx;
        let dark = *dark;
        let m = *m;
        let home_neutral_50 = *home_neutral_50;
        let home_ink = *home_ink;
        let home_muted = *home_muted;
        let home_card = *home_card;
        let home_line = *home_line;
        let home_accent = *home_accent;
        let home_cyan = *home_cyan;
        let viewport_width = *viewport_width;
        let border_px = *border_px;
        let now = *now;
        let locale = *locale;
        let weekday = *weekday;
        let greeting = *greeting;
        let is_zen = *is_zen;
        let muted = *muted;
        let border_subtle = *border_subtle;
        let card_surface = *card_surface;
        let hero_bg = hero_bg.clone();
        let default=m.preset_id==BuiltInThemePresetId::TwilightEchoDefault;
        let original_typography=default || self.appearance_preview;
        // LocalDashboard.css cqi units follow the actual content box, including an open sidebar.
        let home_side=if hctx.compact {(viewport_width*0.028).clamp(18.,36.)}else{(viewport_width*0.034).clamp(24.,48.)};
        let container_w=hctx.css_measurements.as_ref().and_then(|s|s.read(cx).home).map(|s|s.width).unwrap_or_else(||((self.home_host_width.unwrap_or(viewport_width)-10.).min(1280.)-2.*home_side).max(1.));
        // cqi belongs to .home-inner's content box; the card border only reduces
        // the space available to its grid columns, not the typography unit.
        let card_w=hctx.css_measurements.as_ref().and_then(|s|s.read(cx).card).map(|s|s.width).unwrap_or_else(||(container_w-2.).max(1.));
        let card_style=twilight_ui::native_style_scope::current(window,cx).map(|c|c.descendant(home_css::home()).descendant(home_semantic().content_size(container_w,0.)).compute(home_css::semantic("section",&["feature-card"])));
        // cqi in hero descendants resolves to the nearest size container. The
        // named dashboard breakpoint still queries dashboard when card is named.
        let hero_cqi=if card_style.as_ref().is_some_and(|c|c.container.inline_size){card_w}else{container_w};
        // .home button { font: inherit } outranks .hero-secondary's font rule.
        let hero_button_font=card_style.as_ref().map(|c|c.font_px).unwrap_or(14.);
        let local_pad=(container_w*0.028).clamp(20.,36.);
        let hero_track = *hero_track;
        let act_shuffle = act_shuffle.clone();
        let act_play = act_play.clone();
        let act_songs = act_songs.clone();
        let act_albums = act_albums.clone();
        let act_artists = act_artists.clone();
        let act_import = act_import.clone();
        let track_count = *track_count;
        let album_count = *album_count;
        let artist_count = *artist_count;
                let header = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        home_css::masked(div()
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(home_muted)
                            .when(self.appearance_preview, |d| d.relative().self_start().text_color(gpui::transparent_black()).child(appearance_reference_mask(12.,ActiveThemeState::for_window(window,cx).unwrap().tokens.color("color.neutral.500"))))
                            .child(if locale.is_en() {
                                const MONTHS: [&str; 12] = [
                                    "Jan", "Feb", "Mar", "Apr", "May", "Jun",
                                    "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
                                ];
                                let month_str = MONTHS[now.month0() as usize];
                                format!("{month_str} {} · {weekday} · Local Music Library", now.day())
                            } else {
                                format!(
                                    "{}月{}日 · {weekday} · 本地音乐库",
                                    now.month(),
                                    now.day()
                                )
                            }), "p", "masthead-kicker", self.appearance_preview),
                    )
                    .child(
                        div()
                            .text_size(px(26.0))
                            .line_height(px(33.8))
                            .font_weight(FontWeight(650.0))
                            .text_color(home_ink)
                            .child(greeting).css_scope("h1", &["masthead-title"]).css_attribute(home_css::COMPONENT,""),
                    ).css_scope("div", &["masthead-copy"]).css_attribute(home_css::COMPONENT,"");
                let header = home_css::surface(div().child(header), "header", &["masthead"]);

                // Hero card (`上次播放`, solid `[▶ 播放]` + bordered `[⇄ 随机播放]`, grooved vinyl peeking behind cover)
                let hero: AnyElement = if let Some(track) = hero_track {
                    let play_tid = track.id.clone();
                    let play_focus=window.use_keyed_state("home-play-css-focus",cx,|_,cx|cx.focus_handle()).read(cx).clone();
                    let shuffle_focus=window.use_keyed_state("home-shuffle-css-focus",cx,|_,cx|cx.focus_handle()).read(cx).clone();
                    let active_match = m.active_track_id.as_deref() == Some(track.id.as_str());
                    let fmt_base = if active_match && !m.playback.codec.to_ascii_uppercase().starts_with("PCM_")
                        && !matches!(m.playback.codec.trim(), "" | "—" | "-")
                    {
                        m.playback.codec.trim().to_ascii_uppercase()
                    } else {
                        let b = track.format_badge.trim();
                        if matches!(b, "" | "—" | "-") {
                            "AUDIO".to_string()
                        } else {
                            b.to_string()
                        }
                    };
                    let sr = track.sample_rate_hz.or_else(|| {
                        active_match
                            .then_some(m.playback.sample_rate_hz)
                            .flatten()
                    });
                    let fmt_pill = if !fmt_base.contains('·')
                        && let Some(hz) = sr.filter(|&r| r > 0)
                    {
                        let khz = hz as f64 / 1000.0;
                        let khz_str = if khz.fract().abs() < 0.05 {
                            format!("{khz:.0}kHz")
                        } else {
                            format!("{khz:.1}kHz")
                        };
                        format!("{fmt_base} · {khz_str}")
                    } else {
                        fmt_base
                    };
                    let hero_is_playing = active_match && m.playback.is_playing;
                    let hero_has_transport=default && active_match && self.home_bar_yields_transport;
                    let hero_label = if hero_is_playing {
                        l(locale, "正在播放", "Now Playing")
                    } else {
                        l(locale, "上次播放", "Last Played")
                    };
                    let hero_play_label = if !active_match {
                        l(locale, "开始收听", "Listen Now")
                    } else if hero_is_playing {
                        l(locale, "暂停", "Pause")
                    } else {
                        l(locale, "播放", "Play")
                    };
                    let primary_btn_bg = if dark { if default {rgb(0xf7f7f2)}else{rgb(0xffffff)} } else { rgb(0x0f172a) };
                    let primary_btn_fg = if dark { if default {rgb(0x050505)}else{rgb(0x0b0e14)} } else { rgb(0xffffff) };

                    let (pad_x,pad_y,gap,art_w,scale,title_px)=if default{
                        let x=(hero_cqi*0.028).clamp(20.,36.);let y=(hero_cqi*0.036).clamp(28.,44.);let gap=(hero_cqi*0.03).clamp(24.,40.);
                        let sleeve=if container_w<=720.{136.}else{(hero_cqi*0.19).clamp(168.,224.)};let art_w=if container_w<=720.{sleeve*1.5}else{((card_w-2.*x-gap)*0.85/2.10).max(240.)};
                        (x,y,gap,art_w,sleeve/198.,(hero_cqi*0.032).clamp(26.,36.))
                    }else{(36.,34.,28.,344.*0.90,0.90,34.)};
                    let side=scale*198.;
                    if self.appearance_preview && cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
                            "appearance-local-home-metrics".into(),
                            format!("[{},{},{},{}]",self.home_host_width.unwrap_or(viewport_width),card_w,title_px,side),
                        );
                    }
                    let card_h=if container_w>720.{(pad_y*2.+side*1.16).max(310.)+2.}else{(side*1.16).max(201.)+2.*pad_y+2.};
                    let art=if default{twilight_ui::local_record::artwork(track.cover_url.clone(),dark,side,card_w,card_h,home_line,hctx.home_soft,window,cx)}else{None};
                    let feature = ActiveThemeState::for_window(window, cx).and_then(ActiveThemeState::home_feature_image);
                    let record_hover=window.use_keyed_state("local-hero-record-hover",cx,|_,_|false);
                    div()
                        .id("local-hero-card")
                        .relative()
                        .child(gpui::canvas(|b,_,_|b,|b,_,_,cx|twilight_ui::audit::record("appearance-local-home-card".into(),vec![b],cx)).absolute().inset_0())
                        .when(default || feature.is_some(),|d|d.relative().overflow_hidden())
                        .on_hover({let hover=record_hover.clone();move|v,w,cx|{hover.update(cx,|h,_|*h=*v);w.refresh();}})
                        .rounded(px(24.0))
                        .bg(if default { home_card.into() } else { hero_bg })
                        .border_1()
                        .border_color(border_subtle)
                        .when_some(art.as_ref().filter(|_| feature.is_none()),|d,print|d.child(print.backdrop()))
                        .when_some(feature, |d, image| d.child(feature_backdrop(
                            image, card_w * 0.53, card_h.min(card_w * 0.4), home_card, dark,
                        )))
                        .child(div().relative().flex().flex_row().items_center().justify_between()
                            .when(default, |mut d| { d.style().preserve_fractional_padding=Some(true); d })
                            .gap(px(gap)).px(px(pad_x)).py(px(if default{0.}else{pad_y}))
                            .when(default && container_w>720.,|d|d.min_h(px(310.)).py(px(pad_y)))
                            .when(default && container_w<=720.,|d|d.py(px(pad_y)))
                        .child(
                            div()
                                .relative()
                                .child(audit_home_panel("home-hero-copy"))
                                .on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("home-hero-copy-children".into(),bounds,cx))
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(if original_typography {0.}else{10.}))
                                .child(
                                    div()
                                        .text_size(px(if original_typography {10.5}else{12.}))
                                        .when(original_typography, |d| d.line_height(px(15.75)).font_weight(FontWeight(650.)))
                                        .text_color(muted)
                                        .when(original_typography, |d| d.text_color(home_muted))
                                        .child(if original_typography {
                                            crate::home_text::TrackedText::new("home-hero-eyebrow", hero_label).tracking(px(10.5*0.17)).css_tracking().into_any_element()
                                        } else { hero_label.into_any_element() }).css_scope("span", &["hero-eyebrow"]).css_attribute(home_css::COMPONENT,""),
                                )
                                .child(
                                    home_css::surface(div().w_full().min_w_0().mt(px(if original_typography{12.}else{0.})).child(div()
                                        .on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("home-hero-title-bounds".into(),bounds,cx))
                                        .when(original_typography, |d| d.text_color(home_ink))
                                        .text_size(px(title_px)).font_weight(if default{FontWeight(650.)}else{FontWeight::BOLD})
                                        .line_height(px(if default{title_px*1.25}else{40.}))
                                        .when(!original_typography, |d| d.text_ellipsis())
                                        .child(if original_typography {
                                            crate::home_text::TrackedText::new("home-hero-title", track.title.clone()).tracking(px(-0.035*title_px)).css_tracking().line_clamp(2).into_any_element()
                                        } else { track.title.clone().into_any_element() })
                                        .css_scope("h2", &["hero-title"]).css_attribute(home_css::COMPONENT,""))
                                .child(
                                    div()
                                        .text_size(px(if original_typography {14.}else{15.}))
                                        .when(original_typography, |d| d.mt(px(10.)).line_height(px(21.)))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if dark {
                                            rgb(0xd4d8e2)
                                        } else {
                                            rgb(0x334155)
                                        })
                                        .when(original_typography, |d| d.text_color(home_ink.opacity(0.76)))
                                        .child(track.artist.clone()).css_scope("p", &["hero-artist"]).css_attribute(home_css::COMPONENT,""),
                                ), "div", &["hero-track-info"]))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when(original_typography, |d| d.mt(px(4.)).gap(px(10.)).line_height(px(18.)))
                                        .child(
                                            home_css::masked(div()
                                                .text_size(px(if original_typography {12.}else{12.5}))
                                                .text_color(muted)
                                                .when(original_typography, |d| d.text_color(home_muted))
                                                .when(self.appearance_preview, |d| d.relative().text_color(gpui::transparent_black()).child(appearance_reference_mask(12.,ActiveThemeState::for_window(window,cx).unwrap().tokens.color("color.neutral.500"))))
                                                .child(track.album.clone()), "span", "hero-album", self.appearance_preview),
                                        )
                                        .child(
                                            home_css::masked(div()
                                                .px(px(8.0))
                                                .py(px(2.0))
                                                .rounded(px(if default{99.}else{6.})).when(default,|d|d.line_height(px(15.)))
                                                .border_1()
                                                .border_color(border_subtle)
                                                .bg(if dark {
                                                    rgba(0xffffff08)
                                                } else {
                                                    rgba(0x0f172a06)
                                                })
                                                .text_size(px(10.5))
                                                .text_color(muted)
                                                .when(original_typography, |d| d.py(px(1.)).line_height(px(15.75)).font_weight(FontWeight::SEMIBOLD).bg(gpui::transparent_black()).text_color(home_muted))
                                                .when(self.appearance_preview, |d| d.relative().py(px(1.)).line_height(px(15.75)).font_weight(FontWeight::SEMIBOLD).text_color(gpui::transparent_black()).child(appearance_reference_mask(10.5,ActiveThemeState::for_window(window,cx).unwrap().tokens.color("color.neutral.500"))))
                                                .child(if original_typography {
                                                    crate::home_text::TrackedText::new("home-hero-format", fmt_pill).tracking(px(10.5*0.04)).css_tracking().into_any_element()
                                                } else { fmt_pill.into_any_element() }), "span", "hero-audio-meta", self.appearance_preview),
                                        ).css_scope("p", &["hero-meta"]).css_attribute(home_css::COMPONENT,"")
                                )
                                .when(hero_has_transport,|col|col.children(hero_transport::controls(
                                    hctx,&track.id,(primary_btn_bg.into(),primary_btn_fg.into()),self.home_chrome.motion,window,cx)))
                                .when(!hero_has_transport,|col|col.child(
                                    div()
                                        .mt(px(if original_typography {26.}else{14.}))
                                        .relative().child(audit_home_panel("appearance-local-home-actions"))
                                        .flex()
                                        .flex_row()
                                        .flex_wrap().self_start().max_w_full()
                                        .items_center()
                                        .gap(px(if original_typography {12.}else{10.}))
                                        .child(
                                            home_css::control_defaults(div()
                                                .on_children_prepainted(|b, _, cx| {
                                                    twilight_ui::audit::record(
                                                        "home-hero-play".into(),
                                                        b,
                                                        cx,
                                                    )
                                                })
                                                .id("home-hero-play")
                                                .track_focus(&play_focus).tab_stop(true).role(gpui::Role::Button).aria_label(hero_play_label)
                                                .relative()
                                                .child(gpui::canvas(|b,_,_|b,|b,_,_,cx|twilight_ui::audit::record("appearance-local-home-play".into(),vec![b],cx)).absolute().inset_0())
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(if original_typography {10.}else{7.}))
                                                .h(px(if original_typography {44.}else{42.}))
                                                .px(px(if original_typography {20.}else{22.}))
                                                .rounded_full()
                                                .bg(primary_btn_bg)
                                                .text_color(primary_btn_fg)
                                                .cursor_pointer()
                                                .on_click(
                                                    move |_ev, _w, _cx| {
                                                        act_play.dispatch(
                                                            &LocalPagesAction::TogglePlayPauseHero(
                                                                play_tid.clone(),
                                                            ),
                                                        );
                                                    },
                                                )
                                                .child(
                                                    home_css::InheritedIcon {slot: if hero_is_playing {
                                                        ThemeIconSlot::PlaybackPause
                                                    } else {
                                                        ThemeIconSlot::PlaybackPlay
                                                    },side:if original_typography {16.}else{13.}},
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(if original_typography {13.}else{13.5}))
                                                        .font_weight(if original_typography {FontWeight::SEMIBOLD}else{FontWeight::BOLD})
                                                        .when(original_typography, |d| d.line_height(px(19.5)))
                                                        .child(crate::home_text::TrackedText::new("home-play-label",hero_play_label).css_tracking())
                                                        .css_scope("span", &["transport-play-label"]).css_attribute(home_css::COMPONENT,""),
                                                ),
                                            &["transport-button","transport-play","is-labelled"],play_focus.clone(),Some(gpui::Hsla::from(primary_btn_bg).blend(gpui::Hsla::from(primary_btn_fg).opacity(0.14))),-1.,self.home_chrome.motion)
                                        )
                                        .child(
                                            home_css::control_defaults(div()
                                                .id("home-hero-shuffle")
                                                .track_focus(&shuffle_focus).tab_stop(true).role(gpui::Role::Button).aria_label(l(locale,"随机播放","Shuffle"))
                                                .relative()
                                                .child(gpui::canvas(|b,_,_|b,|b,_,_,cx|{
                                                    // Absolute children use the padding box; compare the
                                                    // authored 1px border box with DOMRect in the probe.
                                                    twilight_ui::audit::record("home-hero-shuffle-bounds".into(),vec![gpui::Bounds::new(b.origin-gpui::point(px(1.),px(1.)),b.size+gpui::size(px(2.),px(2.)))],cx);
                                                }).absolute().inset_0())
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(if original_typography {8.}else{7.}))
                                                .when(original_typography, |d| d.min_h(px(44.)).py(px(10.)))
                                                .when(!original_typography, |d| d.h(px(42.)))
                                                .px(px(if original_typography {18.}else{20.}))
                                                .rounded_full()
                                                .bg(if dark {
                                                    rgba(0xffffff0a)
                                                } else {
                                                    rgba(0xffffffb8)
                                                })
                                                .border_1()
                                                .border_color(if original_typography {home_line}else{border_subtle.into()})
                                                .when(original_typography, |d| d.bg(gpui::transparent_black()).text_color(home_ink))
                                                .cursor_pointer()
                                                .on_click(
                                                    move |_ev, _w, _cx| {
                                                        act_shuffle.dispatch(
                                                            &LocalPagesAction::ShuffleAllTracks,
                                                        );
                                                    },
                                                )
                                                .child(
                                                    home_css::InheritedIcon {slot:ThemeIconSlot::LibraryShuffle,side:if original_typography {16.}else{14.}},
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(if original_typography {hero_button_font}else{13.5}))
                                                        .font_weight(if original_typography {FontWeight::NORMAL}else{FontWeight::MEDIUM})
                                                        .when(original_typography, |d| d.line_height(gpui::relative(1.65)))
                                                        .child(l(locale, "随机播放", "Shuffle")).css_scope("span", &[]).css_attribute(home_css::COMPONENT,"").css_baseline("line-height","1.65"),
                                                ),
                                            &["hero-secondary"],shuffle_focus.clone(),Some(home_ink.opacity(0.06)),0.,self.home_chrome.motion)
                                        ).css_scope("div", &["hero-actions"]).css_attribute(home_css::COMPONENT,""),
                                )).css_scope("div", &["hero-copy"]).css_attribute(home_css::COMPONENT,""),
                        )
                        .when(!default||card_w>520.,|d|d.child(div().flex().items_center().justify_center().flex_none().w(px(art_w)).child(if default{
                            twilight_ui::local_record::LocalRecordArt{side,art,motion:self.home_chrome.motion,track_id:track.id.clone(),hover:record_hover.clone(),dark,live:hero_is_playing,ink:home_ink,card:home_card,line:home_line,accent:home_accent}.into_any_element()
                        }else{render_hero_vinyl_deck(&track.title,track.cover_url.as_deref(),HeroDeckVariant::TrackCover{accent_rgb:cover_accent_from_title(&track.title),dark},scale).into_any_element()})))
                        .css_scope("div", &["hero-inner"]).css_attribute(home_css::COMPONENT,""))
                        .css_scope("section", &["feature-card"])
                        .css_attribute(home_css::COMPONENT,"")
                        .observe_layout({let state=hctx.css_measurements.clone();move|size,w,cx|{if let Some(state)=&state{observe_home_size(state,true,size,w,cx)}}})
                        .background_image(default.then(|| twilight_ui::linear_gradient_layer(115., gpui::transparent_black(), home_accent.opacity(0.09))))
                        .into_any_element()
                } else {
                    let empty_focus=window.use_keyed_state("home-empty-css-focus",cx,|_,cx|cx.focus_handle()).read(cx).clone();
                    let chip = |glyph, label: &'static str| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .px(px(14.0))
                            .py(px(7.0))
                            .border(px(border_px))
                            .border_color(home_line)
                            .rounded_full()
                            .bg(home_card.opacity(0.66))
                            .text_size(px(12.0))
                            .line_height(px(19.8))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(home_muted)
                            .child(home_css::InheritedGlyph{name:glyph,side:12.0})
                            .child(label).css_scope("span", &[]).css_attribute(home_css::COMPONENT,"")
                    };
                    let title_size = (viewport_width * 0.036).clamp(30.0, 42.0);
                    div()
                        .id("home-empty-stage")
                        .relative()
                        .child(audit_home_panel("appearance-local-home-empty-stage"))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .min_h(px(440.0))
                        .py(px(64.0))
                        .px(px(24.0))
                        .rounded(px(24.0))
                        .bg(home_card)
                        .border(px(border_px))
                        .border_color(home_line)
                        .overflow_hidden()
                        .child(
                            home_css::parent_radius(gpui::surface(
                                self.home_ambient.clone() as Arc<dyn gpui::CustomGpuSurface>
                            )
                            .absolute()
                            .inset_0()
                            .rounded(px(24.0))),
                        )
                        .child(
                            div()
                                .relative()
                                .size(px(74.0))
                                .child(audit_home_panel("appearance-local-home-empty-badge"))
                                .flex_shrink_0()
                                .rounded(px(22.0))
                                .border(px(border_px))
                                .border_color(home_accent.opacity(0.2))
                                .bg(linear_gradient(
                                    135.0,
                                    linear_color_stop(home_accent.opacity(0.12), 0.0),
                                    linear_color_stop(home_cyan.opacity(0.12), 1.0),
                                ))
                                .flex()
                                .items_center()
                                .justify_center().text_color(home_accent)
                                .child(home_css::InheritedGlyph{name:"music-note",side:30.0}).css_scope("span", &["empty-badge"]).css_attribute(home_css::COMPONENT,""),
                        )
                        .child(
                            div()
                                .relative()
                                .mt(px(12.0))
                                .child(audit_home_panel("appearance-local-home-empty-title"))
                                .text_size(px(title_size))
                                .line_height(gpui::relative(1.18))
                                .font_weight(FontWeight::BLACK)
                                .text_color(home_ink)
                                .child(crate::home_text::TrackedText::new("home-empty-title",l(locale, "暂无本地音乐", "No Local Music Yet")).tracking(px(-0.01*title_size)).css_tracking())
                                .css_scope("h2", &["empty-title"]).css_attribute(home_css::COMPONENT,"").css_baseline("line-height","1.18"),
                        )
                        .child(
                            home_css::control_defaults(div()
                                .on_children_prepainted(|b,_,cx|twilight_ui::audit::record("home-empty-import".into(),b,cx))
                                .id("home-empty-import").role(gpui::Role::Button).aria_label(l(locale, "添加音乐库文件夹", "Add Music Folder")).track_focus(&empty_focus).tab_stop(true)
                                .relative()
                                .mt(px(32.0))
                                .child(audit_home_panel("appearance-local-home-empty-cta"))
                                .min_w(px(192.0))
                                .h(px(48.0))
                                .flex_shrink_0()
                                .px(px(28.0))
                                .rounded_full()
                                .bg(home_ink)
                                .text_color(home_neutral_50)
                                .text_size(px(14.0))
                                .line_height(px(23.1))
                                .font_weight(FontWeight::NORMAL)
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(9.0))
                                .cursor_pointer()
                                .shadow(vec![gpui::BoxShadow {
                                    color: home_ink.opacity(0.26),
                                    offset: point(px(0.0), px(16.0)),
                                    blur_radius: px(34.0),
                                    spread_radius: px(0.0),
                                    inset: false,
                                }])
                                .on_click(move |_ev, _w, _cx| {
                                    act_import.dispatch(&LocalPagesAction::OpenImportSettings);
                                })
                                .child(div().flex().items_center().justify_center().gap(px(9.))
                                    .child(home_css::InheritedGlyph{name:"folder-simple-plus",side:14.})
                                    .child(home_css::surface(div().child(l(locale, "添加音乐库文件夹", "Add Music Folder")),"span",&[]))
                                    .css_scope("span", &["empty-cta-content"]).css_attribute(home_css::COMPONENT,"")),
                                &["empty-cta"],empty_focus,Some(home_ink.blend(home_accent.opacity(0.16))),-2.,self.home_chrome.motion),
                        )
                        .child(
                            div()
                                .relative()
                                .flex()
                                .gap(px(10.0))
                                .child(audit_home_panel("appearance-local-home-empty-chips"))
                                .mt(px(30.0))
                                .child(chip("folder-simple-plus", l(locale, "批量扫描", "Batch Scan")))
                                .child(chip("disc", l(locale, "无损格式", "Lossless")))
                                .child(chip("chart-line-up", l(locale, "聆听统计", "Listening Stats")))
                                .css_scope("div", &["empty-chips"]).css_attribute(home_css::COMPONENT,""),
                        )
                        .css_scope("section", &["empty-stage"]).css_attribute(home_css::COMPONENT,"")
                        .into_any_element()
                };

                // 3 horizontal stat cards matching `ref_screenshots/01_home_dark.png`
                let stat_card = |id: &'static str,
                                 slot: ThemeIconSlot,
                                 value: String,
                                 sub: String,
                                 act_nav: LocalPagesActions,
                                 mode: SongListDisplayMode| {
                    div()
                        .id(id)
                        .flex_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(if default{local_pad}else{22.}))
                        .py(px(18.0))
                        .rounded(px(if default{16.}else{18.}))
                        .bg(card_surface)
                        .border_1()
                        .border_color(border_subtle)
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgba(0x3b82f655)))
                        .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                            act_nav.dispatch(&LocalPagesAction::NavigateRoute(
                                LocalPageRoute::SongList,
                            ));
                            act_nav.dispatch(&LocalPagesAction::SetDisplayMode(mode));
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(14.0))
                                .child(ThemeIcon::new(slot).size(px(if default{22.}else{20.})).color(if default{home_accent}else{rgb(0x3b82f6).into()}))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(22.0))
                                                .font_weight(FontWeight::BOLD)
                                                .child(value),
                                        )
                                        .child(
                                            div().text_size(px(12.0)).text_color(muted).child(sub),
                                        ),
                                ),
                        )
                        .child(div().text_size(px(12.0)).text_color(muted).child("↗"))
                };

                let figures = if default {
                    shortcuts::render(hctx,container_w,self.home_chrome.motion,window,cx)
                } else { div()
                    .flex()
                    .flex_row()
                    .gap(px(16.0))
                    .child(stat_card(
                        "fig-tracks",
                        ThemeIconSlot::NavigationSongs,
                        track_count.to_string(),
                        if locale.is_en() {
                            format!(
                                "Tracks · {}",
                                format_library_duration_for(m.total_library_duration_sec, locale)
                            )
                        } else {
                            format!(
                                "首歌曲 · 共 {}",
                                format_library_duration(m.total_library_duration_sec)
                            )
                        },
                        act_songs.clone(),
                        SongListDisplayMode::Table,
                    ))
                    .child(stat_card(
                        "fig-albums",
                        ThemeIconSlot::NavigationAlbums,
                        album_count.to_string(),
                        l(locale, "张专辑", "Albums").into(),
                        act_albums,
                        SongListDisplayMode::AlbumGrid,
                    ))
                    .child(stat_card(
                        "fig-artists",
                        ThemeIconSlot::NavigationArtists,
                        artist_count.to_string(),
                        l(locale, "位艺术家", "Artists").into(),
                        act_artists,
                        SongListDisplayMode::ArtistGrid,
                    )).into_any_element() };

                // `最近添加` 6-card shelf with top-left white format pill badges
                let act_all_songs = self.actions.clone();
                let added_slice = if m.added_tracks.is_empty() {
                    &m.tracks
                } else {
                    &m.added_tracks
                };
                let mut recent_row = div().grid().grid_cols(6).gap(px(16.0)).w_full();
                for (ti, tr) in added_slice.iter().take(6).enumerate() {
                    let tid = tr.id.clone();
                    let act_tr = self.actions.clone();
                    let short_fmt = tr
                        .format_badge
                        .split('·')
                        .next()
                        .unwrap_or("FLAC")
                        .trim()
                        .to_string();
                    recent_row = recent_row.child(
                        div()
                            .id(SharedString::from(format!("home-recent-{ti}-{}", tr.id)))
                            .relative()
                            .relative().child(self.home_track_marker(&tr.id))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Right,
                                act_tr.track_context_handler(tid.clone(), None),
                            )
                            .on_mouse_down(MouseButton::Left, move |ev, _w, _cx| {
                                act_tr.dispatch(&LocalPagesAction::TrackClick {
                                    track_id: tid.clone(),
                                    row_index: None,
                                    count: ev.click_count,
                                    control: ev.modifiers.control,
                                    shift: ev.modifiers.shift,
                                });
                            })
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(180.0))
                                    .rounded(px(14.0))
                                    .overflow_hidden()
                                    .child(CoverImg::new(tr.cover_url.clone(), px(184.0), px(14.0)))
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(10.0))
                                            .left(px(10.0))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded_full()
                                            .bg(rgb(0xffffff))
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0x0f172a))
                                            .child(short_fmt),
                                    ),
                            ),
                    );
                }

                let recent_section = div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(19.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(l(locale, "最近添加", "Recently Added")),
                            )
                            .child(
                                div()
                                    .id("home-all-songs-pill")
                                    .px(px(14.0))
                                    .py(px(6.0))
                                    .rounded_full()
                                    .bg(card_surface)
                                    .border_1()
                                    .border_color(border_subtle)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                        act_all_songs.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::SongList,
                                        ));
                                    })
                                    .child(l(locale, "全部歌曲 →", "All Songs →")),
                            ),
                    )
                    .child(recent_row);
                let recent_section=if default {recent::render(self,hctx,container_w,self.home_chrome.motion,window,cx)}else{recent_section.into_any_element()};

                div()
                    .flex()
                    .flex_col()
                    .when(original_typography,|d|d.font_features(gpui::FontFeatures(Arc::new(["kern","liga","calt","ss01"].into_iter().map(|tag|(tag.to_owned(),1)).collect()))))
                    .gap(px(if hctx.compact {34.}else if m.preset_id==BuiltInThemePresetId::StudioSplit {12.} else if is_zen {58.} else if m.preset_id==BuiltInThemePresetId::NeonGradient {(viewport_width*0.04).clamp(42.,58.)} else {32.}))
                    .max_w(px(1400.))
                    .w_full()
                    .mx_auto()
                    .child(header)
                    .child(hero)
                    .when(track_count > 0, |page| {
                        page.child(figures).child(recent_section).child(self.home_lower(viewport_width,container_w,now.date_naive(),window,cx))
                    })
    }

    fn render_online_home(&self, hctx: &HomeRenderCtx<'_>) -> AnyElement {
        let HomeRenderCtx {
            dark, m, home_neutral_50: _, home_ink: _, home_muted: _, home_card: _, home_line: _, home_accent: _,
            viewport_width: _, border_px: _, now: _, locale, weekday: _, greeting, is_zen: _,
            muted, border_subtle, card_surface: _, hero_bg, hero_track: _,
            act_shuffle: _, act_play: _, act_songs: _, act_albums: _, act_artists: _, act_import,
            track_count: _, album_count: _, artist_count: _, total_minutes: _, ..
        } = hctx;
        let dark = *dark;
        let m = *m;
        let locale = *locale;
        let greeting = *greeting;
        let muted = *muted;
        let border_subtle = *border_subtle;
        let hero_bg = hero_bg.clone();
        let act_import = act_import.clone();
        let act_connect = self.actions.clone();
        let act_radio = self.actions.clone();
        let act_sources = self.actions.clone();
        let act_manage = self.actions.clone();
        let online_card_bg = if dark {
            rgba(0xffffff08)
        } else {
            rgba(0xffffffeb)
        };
        let online_pill_bg = if dark { rgb(0xffffff) } else { rgb(0x0f172a) };
        let online_pill_fg = if dark { rgb(0x0b0e14) } else { rgb(0xffffff) };
        let empty_deck = div()
            .relative()
            .w(px(336.0))
            .h(px(252.0))
            .flex_shrink_0()
            .child(
                img(hero_deck_image_source(HeroDeckVariant::EmptyOnlineSleeve {
                    dark,
                }))
                .w(px(336.0))
                .h(px(252.0))
                .object_fit(ObjectFit::Contain),
            )
            .child(
                div()
                    .absolute()
                    .left(px(36.0))
                    .top(px(58.0))
                    .child(ui_svg_icon(ui_svgs::HEADPHONES, px(26.0), rgb(0xf8fafc))),
            )
            .child(
                div()
                    .absolute()
                    .left(px(38.0))
                    .top(px(152.0))
                    .flex()
                    .flex_col()
                    .line_height(px(17.0))
                    .text_size(px(14.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(0xf8fafc))
                    .child("TWILIGHT")
                    .child("ECHO"),
            )
            .child(
                div()
                    .absolute()
                    .left(px(74.0))
                    .bottom(px(8.0))
                    .text_size(px(8.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(0x94a3b8b8))
                    .child("TWILIGHT ECHO  /  PRESS PLAY"),
            );

        let act_discover_tl = self.actions.clone();
        let mut toplists_section = div()
            .on_children_prepainted(|bounds, _, cx| {
                twilight_ui::audit::record("online-toplists-section".to_string(), bounds, cx);
            })
            .id("online-toplists-section")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::BOLD)
                            .child(l(locale, "热门排行榜", "Top Charts")),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "online-toplists-discover".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("online-toplists-discover")
                            .text_size(px(12.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_discover_tl
                                    .dispatch(&LocalPagesAction::NavigatePage("streaming-home".into()));
                            })
                            .child(l(locale, "更多榜单  →", "More Charts  →")),
                    ),
            );
        if m.ncm_toplists_loading {
            toplists_section = toplists_section.child(
                div()
                    .p(px(16.0))
                    .rounded(px(14.0))
                    .bg(online_card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(l(locale, "正在加载云端精选榜单…", "Loading cloud top charts…")),
            );
        } else if !m.ncm_toplists.is_empty() {
            let mut grid = div().grid().grid_cols(4).gap(px(14.0)).w_full();
            for item in m.ncm_toplists.iter().take(8) {
                let tid = item.id.clone();
                let card_audit = format!("online-toplist-{}", item.id);
                let act_tl = self.actions.clone();
                let mut card = div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(card_audit.clone(), bounds, cx);
                    })
                    .id(SharedString::from(format!("online-toplist-{}", item.id)))
                    .p(px(12.0))
                    .rounded(px(14.0))
                    .bg(online_card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_tl.dispatch(&LocalPagesAction::OpenNcmToplist(tid.clone()));
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .rounded(px(10.0))
                            .child(CoverImg::new(item.cover_url.clone(), px(224.0), px(10.0))),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_ellipsis()
                            .child(item.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(if item.update_frequency.is_empty() {
                                if locale.is_en() {
                                    format!("{} tracks", item.track_count)
                                } else {
                                    format!("{} 首曲目", item.track_count)
                                }
                            } else {
                                item.update_frequency.clone()
                            }),
                    );
                for (pi, (ptitle, partist)) in item.tracks_preview.iter().take(2).enumerate() {
                    let preview_line = if partist.is_empty() {
                        format!("{}. {ptitle}", pi + 1)
                    } else {
                        format!("{}. {ptitle} - {partist}", pi + 1)
                    };
                    card = card.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted)
                            .text_ellipsis()
                            .child(preview_line),
                    );
                }
                grid = grid.child(card);
            }
            toplists_section = toplists_section.child(grid);
        } else {
            toplists_section = toplists_section.child(
                div()
                    .p(px(16.0))
                    .rounded(px(14.0))
                    .bg(online_card_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(muted)
                            .child(l(
                                locale,
                                "离线或未登录状态暂不可用 · 联网后将自动载入网易云音乐热门排行榜",
                                "Unavailable offline or when signed out · NetEase Cloud Music charts load automatically online",
                            )),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(24.0))
            .max_w(px(1040.0))
            .w_full()
            .mx_auto()
            .pt(px(26.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(30.0))
                            .font_weight(FontWeight::BOLD)
                            .child(greeting),
                    )
                    .child(
                        div()
                            .id("online-import-btn")
                            .px(px(15.0))
                            .py(px(8.0))
                            .rounded_full()
                            .bg(online_card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_import.dispatch(&LocalPagesAction::OpenImportSettings);
                            })
                            .child(ui_svg_icon(ui_svgs::FOLDER_PLUS, px(14.0), muted))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(l(locale, "添加本地音乐", "Add Local Music")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(28.0))
                    .px(px(44.0))
                    .py(px(32.0))
                    .rounded(px(24.0))
                    .bg(hero_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(22.0))
                            .child(
                                div()
                                    .text_size(px(38.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(l(locale, "在线音乐", "Online Music")),
                            )
                            .child(
                                div()
                                    .id("online-connect-pill")
                                    .w(px(176.0))
                                    .h(px(44.0))
                                    .rounded_full()
                                    .bg(online_pill_bg)
                                    .text_color(online_pill_fg)
                                    .cursor_pointer()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(8.0))
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_connect.dispatch(&LocalPagesAction::OpenOnlineConnect);
                                    })
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::BOLD)
                                            .child(l(locale, "接入在线音源", "Connect Online Source")),
                                    )
                                    .child(div().text_size(px(14.0)).child("→")),
                            ),
                    )
                    .child(empty_deck),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(16.0))
                    .w_full()
                    .child(
                        div()
                            .id("online-card-radio")
                            .flex_1()
                            .px(px(22.0))
                            .py(px(20.0))
                            .rounded(px(16.0))
                            .bg(online_card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_radio.dispatch(&LocalPagesAction::NavigatePage("radio".into()));
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(14.0))
                                    .child(
                                        div()
                                            .w(px(36.0))
                                            .h(px(36.0))
                                            .rounded(px(10.0))
                                            .bg(rgba(0x3b82f618))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(ui_svg_icon(
                                                ui_svgs::MIC,
                                                px(17.0),
                                                rgb(0x60a5fa),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(l(locale, "电台与播客", "Radio & Podcasts")),
                                    ),
                            )
                            .child(div().text_size(px(13.0)).text_color(muted).child("↗")),
                    )
                    .child(
                        div()
                            .id("online-card-sources")
                            .flex_1()
                            .px(px(22.0))
                            .py(px(20.0))
                            .rounded(px(16.0))
                            .bg(online_card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_sources.dispatch(&LocalPagesAction::OpenPluginsTool);
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(14.0))
                                    .child(
                                        div()
                                            .w(px(36.0))
                                            .h(px(36.0))
                                            .rounded(px(10.0))
                                            .bg(rgba(0x3b82f618))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(ui_svg_icon(
                                                ui_svgs::PLUS_CIRCLE,
                                                px(17.0),
                                                rgb(0x60a5fa),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(l(locale, "接入更多音源", "Connect More Sources")),
                                    ),
                            )
                            .child(div().text_size(px(13.0)).text_color(muted).child("↗")),
                    ),
            )
            .child(toplists_section)
            .child(
                div()
                    .mt(px(8.0))
                    .pt(px(14.0))
                    .border_t_1()
                    .border_color(border_subtle)
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .id("online-manage-sources")
                            .text_size(px(12.0))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_manage.dispatch(&LocalPagesAction::NavigatePage("network".into()));
                            })
                            .child(l(locale, "管理音源  ↗", "Manage Sources  ↗")),
                    ),
            )
            .into_any_element()
    }

    fn render_night_harbor_home(&self, hctx: &HomeRenderCtx<'_>, cx: &mut Context<Self>) -> AnyElement {
        let HomeRenderCtx {
            dark: _, m, home_neutral_50: _, home_ink: _, home_muted: _, home_card: _, home_line: _, home_accent: _,
            viewport_width: _, border_px: _, now: _, locale, weekday: _, greeting, is_zen: _,
            muted, border_subtle, card_surface: _, hero_bg: _, hero_track,
            act_shuffle, act_play, act_songs, act_albums, act_artists, act_import,
            track_count, album_count, artist_count, total_minutes, ..
        } = hctx;
        let m = *m;
        let locale = *locale;
        let greeting = *greeting;
        let muted = *muted;
        let border_subtle = *border_subtle;
        let hero_track = *hero_track;
        let act_shuffle = act_shuffle.clone();
        let act_play = act_play.clone();
        let act_songs = act_songs.clone();
        let act_albums = act_albums.clone();
        let act_artists = act_artists.clone();
        let act_analytics = self.actions.clone();
        let act_import = act_import.clone();
        let measured=(self.home_host_width.unwrap_or(1200.)-10.).max(1.);
        let nh_size=(measured*0.038).clamp(32.,48.);let nh_gap=(measured*0.035).clamp(26.,50.);
        let stage_width=(measured.min(1416.)-2.*(measured*0.042).clamp(24.,66.)).max(1.);
        let nh_rail=((stage_width-nh_gap)*0.3/1.3).max(220.);
        let track_count = *track_count;
        let album_count = *album_count;
        let artist_count = *artist_count;
        let total_minutes = *total_minutes;

        let hero_is_current =
            hero_track.is_some_and(|tr| m.active_track_id.as_deref() == Some(tr.id.as_str()));
        let hero_is_playing = hero_is_current && m.playback.is_playing;
        let pos_sec = if hero_is_current {
            m.playback.position_sec.max(0.0)
        } else {
            0.0
        };
        let dur_sec = if hero_is_current && m.playback.duration_sec > 0.0 {
            m.playback.duration_sec
        } else {
            hero_track.map(|t| t.duration_sec).unwrap_or(0.0)
        };
        let progress_ratio = if dur_sec > 0.0 {
            (pos_sec / dur_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let playback_codec = m.playback.codec.trim();
        let codec_badge = if hero_is_current && !playback_codec.to_ascii_uppercase().starts_with("PCM_") && !matches!(playback_codec, "" | "—" | "-") {
            playback_codec.to_ascii_uppercase()
        } else {
            hero_track
                .map(|t| t.format_badge.split('·').next().unwrap_or("").trim().to_string())
                .filter(|s| !matches!(s.as_str(), "" | "—" | "-"))
                .unwrap_or_else(|| "AUDIO".into())
        };

        let is_recent_tab = self.nh_tab == 1;
        let rot_source: &[LibraryTrackItem] = if is_recent_tab {
            &m.recent_tracks
        } else if !m.added_tracks.is_empty() {
            &m.added_tracks
        } else {
            &m.tracks
        };
        let mut rotation_grid = div().grid().grid_cols(2).gap(px(16.0)).w_full();
        for (ri, tr) in rot_source.iter().take(6).enumerate() {
            let tid = tr.id.clone();
            let act_tr = self.actions.clone();
            rotation_grid = rotation_grid.child(
                div()
                    .id(SharedString::from(format!("nh-rot-{ri}-{}", tr.id))).relative().child(self.home_track_marker(&tr.id))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(border_subtle)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Right,
                        act_tr.track_context_handler(tid.clone(), None),
                    )
                    .on_mouse_down(MouseButton::Left, move |ev, _w, _cx| {
                        act_tr.dispatch(&LocalPagesAction::TrackClick {
                            track_id: tid.clone(),
                            row_index: None,
                            count: ev.click_count,
                            control: ev.modifiers.control,
                            shift: ev.modifiers.shift,
                        });
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .w(px(22.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(format!("{:02}", ri + 1)),
                            )
                            .child(CoverImg::new(tr.cover_url.clone(), px(42.0), px(8.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_ellipsis()
                                            .child(tr.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .text_ellipsis()
                                            .child(tr.artist.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(format_mm_ss(tr.duration_sec)),
                            )
                            .child(
                                div()
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(border_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                            .size(px(11.0)),
                                    ),
                            ),
                    ),
            );
        }

        let hero_card: AnyElement = if let Some(tr) = hero_track {
            let title_str = tr.title.clone();
            let artist_str = tr.artist.clone();
            let album_str = tr.album.clone();
            let play_tid = tr.id.clone();

            let mut seek_strips = div().absolute().inset_0().flex().flex_row();
            for si in 0..20 {
                let ratio = (si as f64 + 0.5) / 20.0;
                let act_seek = self.actions.clone();
                seek_strips = seek_strips.child(
                    div()
                        .id(SharedString::from(format!("nh-seek-{si}")))
                        .flex_1()
                        .h_full()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_seek.dispatch(&LocalPagesAction::SeekPlaybackRatio(ratio));
                        }),
                );
            }

            let hero_status = if hero_is_playing {
                l(locale, "•  正在播放", "•  Now Playing")
            } else if hero_is_current {
                l(locale, "•  已暂停", "•  Paused")
            } else if m.recent_tracks.iter().any(|r| r.id == tr.id) {
                l(locale, "•  继续聆听", "•  Continue Listening")
            } else {
                l(locale, "•  从这首开始", "•  Start Here")
            };
            let deck_foot: AnyElement = if hero_is_current && dur_sec > 0.0 {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(format_mm_ss(pos_sec)),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h(px(10.0))
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .w_full()
                                    .h(px(3.0))
                                    .rounded_full()
                                    .bg(rgba(0xffffff1c))
                                    .child(
                                        div()
                                            .w(gpui::relative(progress_ratio))
                                            .h_full()
                                            .rounded_full()
                                            .bg(rgb(0x3b82f6)),
                                    ),
                            )
                            .child(seek_strips),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(format_mm_ss(dur_sec)),
                    )
                    .into_any_element()
            } else {
                div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(rgba(0xffffff14))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(ui_svg_icon(ui_svgs::HEADPHONES, px(14.0), muted))
                    .child(l(locale, "放下一切，听完这一首。", "Let everything else wait for this track."))
                    .into_any_element()
            };

            div()
                .flex_1().relative().when(cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(),|d|d.child(audit_home_panel("nh-turntable"))).when(measured>1050.,|d|d.min_h(px(396.5)))
                .p(px(26.0))
                .rounded(px(12.0))
                .bg(rgb(0x272d2a))
                .border_1()
                .border_color(rgba(0xffffff18))
                .flex()
                .flex_col()
                .justify_between()
                .gap(px(18.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(if hero_is_playing {
                            rgb(0x60a5fa).into()
                        } else {
                            muted
                        })
                        .child(hero_status),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(28.0))
                        .child(render_hero_vinyl_deck(
                            &title_str,
                            tr.cover_url.as_deref(),
                            HeroDeckVariant::ObsidianDarkVinyl {
                                accent_rgb: 0x4779ea,
                            },
                            0.90,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(28.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_ellipsis()
                                        .child(title_str),
                                )
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .text_color(rgb(0xd4d8e2))
                                        .child(artist_str),
                                )
                                .child(div().text_size(px(12.0)).text_color(muted).child(album_str))
                                .child(
                                    div()
                                        .mt(px(8.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .id("nh-listen-btn")
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .px(px(18.0))
                                                .py(px(9.0))
                                                .rounded(px(8.0))
                                                .bg(rgb(0x2f6df6))
                                                .hover(|s| s.bg(rgb(0x3b82f6)))
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0xffffff))
                                                .cursor_pointer()
                                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                    act_play.dispatch(
                                                        &LocalPagesAction::TogglePlayPauseHero(
                                                            play_tid.clone(),
                                                        ),
                                                    );
                                                })
                                                .child(
                                                    ThemeIcon::new(if hero_is_playing {
                                                        ThemeIconSlot::PlaybackPause
                                                    } else {
                                                        ThemeIconSlot::PlaybackPlay
                                                    })
                                                    .size(px(13.0))
                                                    .color(rgb(0xffffff)),
                                                )
                                                .child(if hero_is_playing {
                                                    l(locale, "暂停播放", "Pause")
                                                } else if hero_is_current {
                                                    l(locale, "继续聆听", "Resume")
                                                } else {
                                                    l(locale, "开始聆听", "Listen")
                                                }),
                                        )
                                        .child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(4.0))
                                                .rounded(px(6.0))
                                                .border_1()
                                                .border_color(border_subtle)
                                                .text_size(px(10.5))
                                                .text_color(muted)
                                                .child(codec_badge),
                                        ),
                                ),
                        ),
                )
                .child(deck_foot)
                .into_any_element()
        } else {
            let act_imp = act_import.clone();
            div()
                .flex_1()
                .p(px(32.0))
                .rounded(px(20.0))
                .bg(rgb(0x202523))
                .border_1()
                .border_color(rgba(0xffffff18))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.0))
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "本地曲库暂无曲目", "No Local Tracks Yet")),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(muted)
                        .child(l(
                            locale,
                            "导入你的本地音乐文件夹，点亮夜港唱片台。",
                            "Import a local music folder to light up the Night Harbor turntable.",
                        )),
                )
                .child(
                    div()
                        .id("nh-empty-import-btn")
                        .px(px(18.0))
                        .py(px(9.0))
                        .rounded(px(10.0))
                        .bg(rgb(0x2f6df6))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xffffff))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_imp.dispatch(&LocalPagesAction::OpenImportSettings);
                        })
                        .child(l(locale, "添加本地音乐", "Add Local Music")),
                )
                .into_any_element()
        };

        let act_songs_header = act_songs.clone();
        let act_songs_stat = act_songs.clone();
        let act_rot_all = self.actions.clone();

        let mut album_shelf = div().grid().grid_cols(4).gap(px(16.0)).w_full();
        for (ai, alb) in m.albums.iter().take(4).enumerate() {
            let aid = alb.id.clone();
            let act_a = self.actions.clone();
            album_shelf = album_shelf.child(
                div()
                    .id(SharedString::from(format!("nh-alb-{ai}-{}", alb.id)))
                    .p(px(12.0))
                    .rounded(px(14.0))
                    .bg(rgba(0xffffff08))
                    .border_1()
                    .border_color(border_subtle)
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_a.dispatch(&LocalPagesAction::OpenAlbum(aid.clone()));
                    })
                    .child(CoverImg::new(alb.cover_url.clone(), px(220.0), px(10.0)))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_ellipsis()
                            .child(alb.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .text_ellipsis()
                            .child(if locale.is_en() {
                                format!("{} · {} tracks", alb.artist, alb.track_count)
                            } else {
                                format!("{} · {} 首", alb.artist, alb.track_count)
                            }),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(38.))
            .max_w(px(1416.))
            .w_full()
            .mx_auto()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start().pt(px(9.)).h(px(9.+nh_size*1.25+12.+29.-38.))
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(nh_size)).line_height(px(nh_size*1.25))
                            .font_weight(FontWeight::MEDIUM)
                            .child(greeting),
                    )
                    .child(
                        div()
                            .id("nh-lib-link")
                            .text_size(px(12.5))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_ev, _w, _cx| {
                                act_songs_header.dispatch(&LocalPagesAction::NavigateRoute(
                                    LocalPageRoute::SongList,
                                ));
                            })
                            .child(l(locale, "我的音乐库  ↗", "My Library  ↗")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(nh_gap))
                    .items_stretch()
                    .child(hero_card)
                    .child(
                        div()
                            .w(px(nh_rail))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(46.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_height(px(48.0))
                                            .child(track_count.to_string()),
                                    )
                                    .child(
                                        div()
                                            .id("nh-stat-tracks")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_row()
                                            .justify_between()
                                            .pb(px(12.0))
                                            .border_b_1()
                                            .border_color(border_subtle)
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_songs_stat.dispatch(
                                                    &LocalPagesAction::NavigateRoute(
                                                        LocalPageRoute::SongList,
                                                    ),
                                                );
                                                act_songs_stat.dispatch(
                                                    &LocalPagesAction::SetDisplayMode(
                                                        SongListDisplayMode::Table,
                                                    ),
                                                );
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(muted)
                                                    .child(l(locale, "首私藏曲目", "Private Tracks")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(rgb(0x3b82f6))
                                                    .child("↗"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("nh-stat-albums")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(12.5))
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_albums.dispatch(
                                                    &LocalPagesAction::NavigateRoute(
                                                        LocalPageRoute::SongList,
                                                    ),
                                                );
                                                act_albums.dispatch(
                                                    &LocalPagesAction::SetDisplayMode(
                                                        SongListDisplayMode::AlbumGrid,
                                                    ),
                                                );
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .text_color(muted)
                                                    .child(
                                                        ThemeIcon::new(
                                                            ThemeIconSlot::NavigationAlbums,
                                                        )
                                                        .size(px(13.0))
                                                        .color(muted),
                                                    )
                                                    .child(l(locale, "专辑", "Albums")),
                                            )
                                            .child(format!("{album_count}  >")),
                                    )
                                    .child(
                                        div()
                                            .id("nh-stat-artists")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(12.5))
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_artists.dispatch(
                                                    &LocalPagesAction::NavigateRoute(
                                                        LocalPageRoute::SongList,
                                                    ),
                                                );
                                                act_artists.dispatch(
                                                    &LocalPagesAction::SetDisplayMode(
                                                        SongListDisplayMode::ArtistGrid,
                                                    ),
                                                );
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .text_color(muted)
                                                    .child(
                                                        ThemeIcon::new(
                                                            ThemeIconSlot::NavigationArtists,
                                                        )
                                                        .size(px(13.0))
                                                        .color(muted),
                                                    )
                                                    .child(l(locale, "艺术家", "Artists")),
                                            )
                                            .child(format!("{artist_count}  >")),
                                    )
                                    .child(
                                        div()
                                            .id("nh-stat-duration")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(12.5))
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_analytics.dispatch(
                                                    &LocalPagesAction::NavigateRoute(
                                                        LocalPageRoute::ListeningAnalytics,
                                                    ),
                                                );
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .text_color(muted)
                                                    .child(ui_svg_icon(
                                                        ui_svgs::HOURGLASS,
                                                        px(13.0),
                                                        muted,
                                                    ))
                                                    .child(l(locale, "音乐时长", "Duration")),
                                            )
                                            .child(if locale.is_en() {
                                                format!("{total_minutes} min")
                                            } else {
                                                format!("{total_minutes} 分钟")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("nh-shuffle-card")
                                    .p(px(18.0))
                                    .rounded(px(16.0))
                                    .bg(rgba(0x1e3a6e44))
                                    .border_1()
                                    .border_color(rgba(0x3b82f638))
                                    .cursor_pointer()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_shuffle.dispatch(&LocalPagesAction::ShuffleAllTracks);
                                    })
                                    .child(
                                        div()
                                            .text_size(px(17.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child(l(locale, "不如，随心一首。", "Shuffle a Track.")),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(muted)
                                                    .child(l(
                                                        locale,
                                                        "下一首惊喜，交给偶然。",
                                                        "Leave the next surprise to chance.",
                                                    )),
                                            )
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                                    .size(px(16.0))
                                                    .color(rgb(0x3b82f6)),
                                            ),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_end()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(0x3b82f6))
                                            .child("01"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child(l(locale, "最近轮换", "Heavy Rotation")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(14.0))
                                    .child(
                                        div()
                                            .id("nh-tab-recent")
                                            .cursor_pointer()
                                            .pb(px(3.0))
                                            .when(is_recent_tab, |d| {
                                                d.border_b_2().border_color(rgb(0x3b82f6))
                                            })
                                            .text_size(px(12.0))
                                            .font_weight(if is_recent_tab {
                                                FontWeight::BOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if is_recent_tab {
                                                rgb(0xffffff).into()
                                            } else {
                                                muted
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.nh_tab = 1;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(l(locale, "最近聆听", "Recently Played")),
                                    )
                                    .child(
                                        div()
                                            .id("nh-tab-added")
                                            .cursor_pointer()
                                            .pb(px(3.0))
                                            .when(!is_recent_tab, |d| {
                                                d.border_b_2().border_color(rgb(0x3b82f6))
                                            })
                                            .text_size(px(12.0))
                                            .font_weight(if !is_recent_tab {
                                                FontWeight::BOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if !is_recent_tab {
                                                rgb(0xffffff).into()
                                            } else {
                                                muted
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.nh_tab = 0;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(l(locale, "最近添加", "Recently Added")),
                                    )
                                    .child(
                                        div()
                                            .id("nh-rot-all")
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(border_subtle)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                let route = if is_recent_tab {
                                                    LocalPageRoute::RecentPlayback
                                                } else {
                                                    LocalPageRoute::SongList
                                                };
                                                act_rot_all.dispatch(
                                                    &LocalPagesAction::NavigateRoute(route),
                                                );
                                            })
                                            .child("↗"),
                                    ),
                            ),
                    )
                    .child(rotation_grid),
            )
            .when(!m.albums.is_empty(), |d| {
                let act_all_alb = self.actions.clone();
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_end()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(0x3b82f6))
                                        .child("02"),
                                )
                                .child(
                                    div()
                                        .text_size(px(20.0))
                                        .font_weight(FontWeight::BOLD)
                                        .child(l(locale, "我的唱片架", "Record Shelf")),
                                ),
                        )
                        .child(
                            div()
                                .id("nh-all-albums")
                                .text_size(px(12.0))
                                .text_color(muted)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_all_alb.dispatch(&LocalPagesAction::NavigateRoute(
                                        LocalPageRoute::SongList,
                                    ));
                                    act_all_alb.dispatch(&LocalPagesAction::SetDisplayMode(
                                        SongListDisplayMode::AlbumGrid,
                                    ));
                                })
                                .child(l(locale, "全部专辑  ↗", "All Albums  ↗")),
                        ),
                )
                .child(album_shelf)
            })
            .into_any_element()
    }

    fn render_sound_field_home(&self, hctx: &HomeRenderCtx<'_>, viewport_height:f32, cx: &mut Context<Self>) -> AnyElement {
        let HomeRenderCtx {
            dark, m, home_neutral_50: _, home_ink: _, home_muted: _, home_card: _, home_line: _, home_accent: _,
            viewport_width, border_px: _, now: _, locale, weekday: _, greeting, is_zen: _,
            muted, border_subtle: _, card_surface: _, hero_bg: _, hero_track,
            act_shuffle, act_play, act_songs, act_albums, act_artists, act_import,
            track_count, album_count, artist_count, total_minutes: _, ..
        } = hctx;
        let dark = *dark;
        let viewport_width = *viewport_width;
        let m = *m;
        let locale = *locale;
        let greeting = *greeting;
        let muted = *muted;
        let hero_track = *hero_track;
        let act_shuffle = act_shuffle.clone();
        let act_play = act_play.clone();
        let act_songs = act_songs.clone();
        let act_albums = act_albums.clone();
        let act_artists = act_artists.clone();
        let act_import = act_import.clone();
        let track_count = *track_count;
        let album_count = *album_count;
        let artist_count = *artist_count;
        let sf_surface = if dark { rgb(0x202322) } else { rgb(0xf2f2f2) };
        let sf_border = if dark {
            rgba(0xffffff18)
        } else {
            rgba(0x0f172a12)
        };
        let sf_sage = rgb(0x267780);

        let measured=(self.home_host_width.unwrap_or(viewport_width)-10.).max(1.);
        let wide=measured>820.;let slim=measured<=1100.;
        let dock=if slim {252.}else{300.};let gap=if slim{24.}else{36.};let inset=if slim&&wide{18.}else{22.};
        let featured_is_current =
            hero_track.is_some_and(|tr| m.active_track_id.as_deref() == Some(tr.id.as_str()));
        let featured_is_playing = featured_is_current && m.playback.is_playing;
        let featured_status = if featured_is_playing {
            l(locale, "• 正在播放", "• Now Playing")
        } else if featured_is_current {
            l(locale, "• 已暂停", "• Paused")
        } else if hero_track.is_some_and(|tr| m.recent_tracks.iter().any(|r| r.id == tr.id)) {
            l(locale, "• 继续收听", "• Continue Listening")
        } else {
            l(locale, "• 今日开场", "• Today's Opener")
        };
        let is_fav = featured_is_current && m.playback.is_favorite;
        let pos_sec = if featured_is_current {
            m.playback.position_sec.max(0.0)
        } else {
            0.0
        };
        let dur_sec = if featured_is_current && m.playback.duration_sec > 0.0 {
            m.playback.duration_sec
        } else {
            hero_track.map(|t| t.duration_sec).unwrap_or(0.0)
        };
        let progress_ratio = if dur_sec > 0.0 {
            (pos_sec / dur_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let vol = if m.playback.muted {
            0.0
        } else {
            m.playback.volume.clamp(0.0, 1.0)
        };
        let vol_ratio = vol as f32;
        let queue_total = m.playback.queue_total;

        let playback_codec = m.playback.codec.trim();
        let codec_badge = if featured_is_current && !playback_codec.to_ascii_uppercase().starts_with("PCM_") && !matches!(playback_codec, "" | "—" | "-") {
            playback_codec.to_ascii_uppercase()
        } else {
            hero_track
                .map(|t| t.format_badge.split('·').next().unwrap_or("").trim().to_string())
                .filter(|s| !matches!(s.as_str(), "" | "—" | "-"))
                .unwrap_or_else(|| "AUDIO".into())
        };
        let bit_depth = if featured_is_current {
            m.playback.bit_depth.or_else(|| hero_track.and_then(|t| t.bit_depth))
        } else {
            hero_track.and_then(|t| t.bit_depth)
        };
        let sample_rate = if featured_is_current {
            m.playback
                .sample_rate_hz
                .or_else(|| hero_track.and_then(|t| t.sample_rate_hz))
        } else {
            hero_track.and_then(|t| t.sample_rate_hz)
        };
        let format_khz = |sr: i64| -> String {
            let khz = sr as f64 / 1000.0;
            if khz.fract().abs() < 0.05 {
                format!("{khz:.0} kHz")
            } else {
                format!("{khz:.1} kHz")
            }
        };
        let spec_suffix = match (bit_depth, sample_rate) {
            (Some(b), Some(sr)) if b > 0 && sr > 0 => {
                format!("|  {} BIT  |  {}", b, format_khz(sr))
            }
            (None, Some(sr)) if sr > 0 => format!("|  {}", format_khz(sr)),
            (Some(b), None) if b > 0 => format!("|  {b} BIT"),
            _ => String::new(),
        };

        let left_dock: AnyElement = if let Some(tr) = hero_track {
            let title_str = tr.title.clone();
            let artist_str = tr.artist.clone();
            let album_str = tr.album.clone();
            let cover_opt = tr.cover_url.clone();
            let play_tid = tr.id.clone();
            let fav_tid = Some(tr.id.clone());

            let act_fav = self.actions.clone();
            let act_mode = self.actions.clone();
            let act_mode_loop = self.actions.clone();
            let act_prev = self.actions.clone();
            let act_next = self.actions.clone();
            let act_mute = self.actions.clone();
            let act_queue = self.actions.clone();
            let act_lyrics = self.actions.clone();
            let act_audio = self.actions.clone();

            let seek_enabled = featured_is_current && dur_sec > 0.0;
            let mut seek_strips = div().absolute().inset_0().flex().flex_row();
            for si in 0..20 {
                let ratio = (si as f64 + 0.5) / 20.0;
                let act_seek = self.actions.clone();
                seek_strips = seek_strips.child(
                    div()
                        .id(SharedString::from(format!("sf-seek-{si}")))
                        .flex_1()
                        .h_full()
                        .when(seek_enabled, |d| {
                            d.cursor_pointer().on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_seek.dispatch(&LocalPagesAction::SeekPlaybackRatio(ratio));
                            })
                        }),
                );
            }

            let mut vol_strips = div().absolute().inset_0().flex().flex_row();
            for vi in 0..20 {
                let v = (vi as f64 + 1.0) / 20.0;
                let act_v = self.actions.clone();
                vol_strips = vol_strips.child(
                    div()
                        .id(SharedString::from(format!("sf-vol-{vi}")))
                        .flex_1()
                        .h_full()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_v.dispatch(&LocalPagesAction::SetPlaybackVolume(v));
                        }),
                );
            }

            let loop_slot = match m.playback.play_mode {
                PlaybackOrderMode::Repeat => ThemeIconSlot::PlaybackRepeat,
                PlaybackOrderMode::Shuffle => ThemeIconSlot::LibraryShuffle,
                _ => ThemeIconSlot::PlaybackListLoop,
            };

            div()
                .relative().when(cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(),|d|d.child(audit_home_panel("sf-session"))).when(wide,|d|d.w(px(dock))).when(!wide,|d|d.w_full())
                .flex_shrink_0()
                .p(px(inset))
                .rounded(px(20.0))
                .bg(sf_surface)
                .border_1()
                .border_color(sf_border)
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::LibraryPlaying)
                                        .size(px(13.0))
                                        .color(sf_sage),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(muted)
                                        .child("ECHO / 04"),
                                ),
                        )
                        .child(
                            div()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded_full()
                                .bg(rgba(0x0f172a0d))
                                .text_size(px(10.5))
                                .text_color(if featured_is_playing {
                                    sf_sage.into()
                                } else {
                                    muted
                                })
                                .child(featured_status),
                        ),
                )
                .child({
                    let side=if wide{(viewport_height-570.).clamp(100.,254.)}else{((measured-48.-44.-28.)*0.75/2.15).clamp(100.,240.)};
                    let jacket=div().w(px(side)).flex_shrink_0().when(wide,|d|d.mx_auto())
                        .child(sound_field_jacket(&title_str,cover_opt.as_deref(),side,14.,cx.global::<ActiveThemeState>()));
                    let details=div().min_w_0().flex().flex_col().gap(px(14.)).when(wide,|d|d.w_full()).when(!wide,|d|d.flex_1())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(l(locale, "此刻，耳边", "Right Now")),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.0))
                                .flex()
                                .flex_row()
                                .items_start()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .text_size(px(21.0))
                                        .font_weight(FontWeight::BOLD)
                                        .line_height(px(27.0))
                                        .child(title_str),
                                )
                                .when(featured_is_current, |d| {
                                    d.child(
                                        div()
                                            .id("sf-fav-btn")
                                            .flex_shrink_0()
                                            .pt(px(5.0))
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_fav.dispatch(
                                                    &LocalPagesAction::TogglePlaybackFavorite(
                                                        fav_tid.clone(),
                                                    ),
                                                );
                                            })
                                            .child(
                                                ThemeIcon::new(ThemeIconSlot::PlaybackFavorite)
                                                    .size(px(17.0))
                                                    .color(if is_fav {
                                                        rgb(0xe11d48)
                                                    } else {
                                                        muted
                                                    }),
                                            ),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(muted)
                                .child(artist_str),
                        )
                        .child(div().text_size(px(11.5)).text_color(muted).child(album_str)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().text_color(sf_sage).child(codec_badge))
                        .when(!spec_suffix.is_empty(), |d| {
                            d.child(div().text_color(muted).child(spec_suffix))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(px(10.0))
                                .flex()
                                .items_center()
                                .when(!seek_enabled, |d| d.opacity(0.45))
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(3.0))
                                        .rounded_full()
                                        .bg(rgba(0x0f172a18))
                                        .child(
                                            div()
                                                .w(gpui::relative(progress_ratio))
                                                .h_full()
                                                .rounded_full()
                                                .bg(sf_sage),
                                        ),
                                )
                                .child(seek_strips),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child(format_mm_ss(pos_sec))
                                .child(format_mm_ss(dur_sec)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(10.0))
                        .child(
                            div()
                                .id("sf-shuffle-btn")
                                .cursor_pointer()
                                .p(px(4.0))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_mode.dispatch(&LocalPagesAction::ShuffleAllTracks);
                                })
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                        .size(px(14.0))
                                        .color(if m.playback.play_mode == PlaybackOrderMode::Shuffle {
                                            sf_sage
                                        } else {
                                            muted
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("sf-prev-btn")
                                .p(px(4.0))
                                .when(featured_is_current, |d| {
                                    d.cursor_pointer().on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_prev.dispatch(&LocalPagesAction::StepPlayback(-1));
                                    })
                                })
                                .when(!featured_is_current, |d| d.opacity(0.35))
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackPrevious)
                                        .size(px(16.0))
                                        .color(if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) }),
                                ),
                        )
                        .child(
                            div()
                                .id("sf-play-circle")
                                .w(px(50.0))
                                .h(px(50.0))
                                .rounded_full()
                                .bg(if dark { rgb(0xf8fafc) } else { rgb(0x111827) })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_play.dispatch(&LocalPagesAction::TogglePlayPauseHero(
                                        play_tid.clone(),
                                    ));
                                })
                                .child(
                                    ThemeIcon::new(if featured_is_playing {
                                        ThemeIconSlot::PlaybackPause
                                    } else {
                                        ThemeIconSlot::PlaybackPlay
                                    })
                                    .size(px(18.0))
                                    .color(if dark {
                                        rgb(0x0f172a)
                                    } else {
                                        rgb(0xffffff)
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("sf-next-btn")
                                .p(px(4.0))
                                .when(featured_is_current, |d| {
                                    d.cursor_pointer().on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_next.dispatch(&LocalPagesAction::StepPlayback(1));
                                    })
                                })
                                .when(!featured_is_current, |d| d.opacity(0.35))
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                                        .size(px(16.0))
                                        .color(if dark { rgb(0xf8fafc) } else { rgb(0x0f172a) }),
                                ),
                        )
                        .child(
                            div()
                                .id("sf-loop-btn")
                                .cursor_pointer()
                                .p(px(4.0))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_mode_loop.dispatch(&LocalPagesAction::CyclePlayMode);
                                })
                                .child(
                                    ThemeIcon::new(loop_slot)
                                        .size(px(14.0))
                                        .color(if m.playback.play_mode != PlaybackOrderMode::Sequential {
                                            sf_sage
                                        } else {
                                            muted
                                        }),
                                ),
                        ),
                )
                    ;
                    div().flex().when(wide,|d|d.flex_col().gap(px(14.))).when(!wide,|d|d.flex_row().items_center().gap(px(28.))).child(jacket).child(details)
                })
                .when(wide,|d|d
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("sf-mute-btn")
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_mute.dispatch(&LocalPagesAction::TogglePlaybackMute);
                                })
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                                        .size(px(14.0))
                                        .color(if m.playback.muted {
                                            rgb(0xe11d48)
                                        } else {
                                            muted
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .h(px(12.0))
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .h(px(4.0))
                                        .rounded_full()
                                        .bg(rgba(0x0f172a18))
                                        .child(
                                            div()
                                                .w(gpui::relative(vol_ratio))
                                                .h_full()
                                                .rounded_full()
                                                .bg(sf_sage),
                                        )
                                        .child(
                                            div()
                                                .absolute()
                                                .left(gpui::relative((vol_ratio - 0.02).max(0.0)))
                                                .top(px(-4.0))
                                                .size(px(12.0))
                                                .rounded_full()
                                                .bg(sf_sage)
                                                .border_2()
                                                .border_color(sf_surface),
                                        ),
                                )
                                .child(vol_strips),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("{:.0}%", vol * 100.0)),
                        ),
                )
                .child(
                    div()
                        .pt(px(10.0))
                        .border_t_1()
                        .border_color(sf_border)
                        .flex()
                        .flex_row()
                        .justify_between()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(
                            div()
                                .id("sf-dock-queue")
                                .cursor_pointer()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_queue.dispatch(&LocalPagesAction::OpenQueueDrawer);
                                })
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackQueue)
                                        .size(px(12.0))
                                        .color(muted),
                                )
                                .child(if locale.is_en() {
                                    format!("Queue {queue_total}")
                                } else {
                                    format!("队列 {queue_total}")
                                }),
                        )
                        .child(
                            div()
                                .id("sf-dock-lyrics")
                                .cursor_pointer()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_lyrics.dispatch(&LocalPagesAction::OpenPlayingLyrics);
                                })
                                .child(ui_svg_icon(ui_svgs::LYRICS_LINES, px(12.0), muted))
                                .child(l(locale, "歌词", "Lyrics")),
                        )
                        .child(
                            div()
                                .id("sf-dock-audio")
                                .cursor_pointer()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_audio.dispatch(&LocalPagesAction::OpenAudioPanel);
                                })
                                .child(ui_svg_icon(
                                    ui_svgs::SLIDERS_HORIZONTAL,
                                    px(12.0),
                                    muted,
                                ))
                                .child(l(locale, "音频", "Audio")),
                        ),
                )
                )
                .into_any_element()
        } else {
            let act_imp = act_import.clone();
            div()
                .relative().when(cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(),|d|d.child(audit_home_panel("sf-session"))).when(wide,|d|d.w(px(dock))).when(!wide,|d|d.w_full())
                .flex_shrink_0()
                .p(px(24.0))
                .rounded(px(20.0))
                .bg(sf_surface)
                .border_1()
                .border_color(sf_border)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "声场已就绪", "Sound Field Ready")),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child(l(
                            locale,
                            "添加本地音乐后，可在这里直接控制播放与队列。",
                            "Add local music to control playback and queue right here.",
                        )),
                )
                .child(
                    div()
                        .id("sf-empty-import-btn")
                        .px(px(16.0))
                        .py(px(8.0))
                        .rounded_full()
                        .bg(sf_sage)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xffffff))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_imp.dispatch(&LocalPagesAction::OpenImportSettings);
                        })
                        .child(l(locale, "添加本地音乐", "Add Local Music")),
                )
                .into_any_element()
        };

        let album_per_page = 4usize;
        let album_total_pages = m.albums.len().div_ceil(album_per_page).max(1);
        let album_page = self.sf_album_page.min(album_total_pages - 1);
        let sf_outer_w = (measured - if slim{48.}else{64.}).min(1496.0);
        let sf_album_cover_h = ((sf_outer_w - (if wide{dock+gap}else{0.}) - 2.*inset - (if slim{36.}else{54.})) / 4.).clamp(76., 240.);
        let mut picks_grid = div().grid().grid_cols(4).gap(px(if slim{12.}else{18.})).w_full();
        for alb in m
            .albums
            .iter()
            .skip(album_page * album_per_page)
            .take(album_per_page)
        {
            let aid = alb.id.clone();
            let act_a = self.actions.clone();
            let alb_cover_src = alb.cover_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let alb_cover=sound_field_jacket(&alb.title,alb_cover_src,sf_album_cover_h,10.,cx.global::<ActiveThemeState>());
            picks_grid = picks_grid.child(
                div()
                    .id(SharedString::from(format!("sf-alb-{}", alb.id)))
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_a.dispatch(&LocalPagesAction::OpenAlbum(aid.clone()));
                    })
                    .child(alb_cover)
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_ellipsis()
                            .child(alb.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!("{} · {} tracks", alb.artist, alb.track_count)
                            } else {
                                format!("{} · {} 首", alb.artist, alb.track_count)
                            }),
                    ),
            );
        }

        let active_sf_tab = self
            .sf_tab
            .unwrap_or_else(|| if !m.recent_tracks.is_empty() { 0 } else { 1 });
        let is_recent_tab = active_sf_tab == 0;
        let recent_len = m.recent_tracks.len();
        let added_source: &[LibraryTrackItem] = if !m.added_tracks.is_empty() {
            &m.added_tracks
        } else {
            &m.tracks
        };
        let added_len = added_source.len().max(track_count);
        let sf_list: &[LibraryTrackItem] = if is_recent_tab {
            &m.recent_tracks
        } else {
            added_source
        };

        let mut sf_rows = div().flex().flex_col().gap(px(2.0)).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .pb(px(6.0))
                .border_b_1()
                .border_color(sf_border)
                .text_size(px(11.0))
                .text_color(muted)
                .child(div().w(px(24.0)).child("#"))
                .child(div().w(px(36.0)))
                .child(div().flex_1().child(l(locale, "曲目 / 艺术家", "Track / Artist")))
                .child(div().w(px(220.0)).child(l(locale, "专辑", "Album")))
                .child(div().w(px(56.0)).child(l(locale, "时长", "Duration")))
                .child(div().w(px(28.0))),
        );
        if sf_list.is_empty() {
            sf_rows = sf_rows.child(
                div()
                    .py(px(22.0))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(if is_recent_tab {
                        l(locale, "暂无最近收听记录", "No recent listening history")
                    } else {
                        l(locale, "暂无曲目", "No tracks yet")
                    }),
            );
        } else {
            for (ti, tr) in sf_list.iter().take(5).enumerate() {
                let tid = tr.id.clone();
                let act_t = self.actions.clone();
                sf_rows = sf_rows.child(
                    div()
                        .id(SharedString::from(format!("sf-tr-{ti}-{}", tr.id))).relative().child(self.home_track_marker(&tr.id))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .py(px(8.0))
                        .border_b_1()
                        .border_color(sf_border)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Right,
                            act_t.track_context_handler(tid.clone(), None),
                        )
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_t.dispatch(&LocalPagesAction::PlayTrack(tid.clone()));
                        })
                        .child(
                            div()
                                .w(px(24.0))
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(format!("{:02}", ti + 1)),
                        )
                        .child(CoverImg::new(tr.cover_url.clone(), px(36.0), px(6.0)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_ellipsis()
                                        .child(tr.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(muted)
                                        .text_ellipsis()
                                        .child(tr.artist.clone()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(220.0))
                                .text_size(px(12.0))
                                .text_color(muted)
                                .text_ellipsis()
                                .child(tr.album.clone()),
                        )
                        .child(
                            div()
                                .w(px(56.0))
                                .text_size(px(12.0))
                                .text_color(muted)
                                .child(format_mm_ss(tr.duration_sec)),
                        )
                        .child(
                            div()
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded_full()
                                .border_1()
                                .border_color(sf_border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    ThemeIcon::new(ThemeIconSlot::PlaybackPlay)
                                        .size(px(10.0))
                                        .color(muted),
                                ),
                        ),
                );
            }
        }

        let act_view_all = self.actions.clone();
        let act_stat_tracks = act_songs.clone();
        let act_stat_albums = act_albums.clone();
        let act_stat_artists = act_artists.clone();
        let act_all_albums_btn = act_albums.clone();

        let right_col = div().pt(px(4.)).when(!wide,|d|d.w_full())
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(
                div().h(px(91.69-28.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(l(locale, "本地音乐库", "Local Music Library")),
                            )
                            .child(
                                div()
                                    .text_size(px(36.)).line_height(px(43.2))
                                    .font_weight(FontWeight(550.))
                                    .child(greeting),
                            ),
                    )
                    .child(
                        div()
                            .id("sf-shuffle-pill")
                            .px(px(16.0))
                            .py(px(9.0))
                            .rounded_full()
                            .bg(sf_sage.opacity(0.14))
                            .border_1()
                            .border_color(sf_sage.opacity(0.28))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_shuffle.dispatch(&LocalPagesAction::ShuffleAllTracks);
                            })
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibraryShuffle)
                                    .size(px(14.0))
                                    .color(sf_sage),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(l(locale, "随心播放", "Shuffle")),
                            ),
                    ),
            )
            .child(
                div()
                    .relative().when(cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(),|d|d.child(audit_home_panel("sf-albums")))
                    .p(px(inset))
                    .rounded(px(18.0))
                    .bg(sf_surface)
                    .border_1()
                    .border_color(sf_border)
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between().min_h(px(32.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_baseline()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(16.5))
                                            .font_weight(FontWeight::BOLD)
                                            .child(l(locale, "从一张专辑开始", "Start With an Album")),
                                    )
                                    .when(!slim,|d|d.child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child("ALBUM PICKS"),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when(album_total_pages>1,|d|d.child(
                                        div()
                                            .id("sf-alb-prev")
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(sf_border)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.sf_album_page =
                                                        this.sf_album_page.saturating_sub(1);
                                                    cx.notify();
                                                }),
                                            )
                                            .child("←"),
                                    ))
                                    .when(album_total_pages>1,|d|d.child(
                                        div()
                                            .id("sf-alb-next")
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(sf_border)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    if this.sf_album_page + 1 < album_total_pages {
                                                        this.sf_album_page += 1;
                                                        cx.notify();
                                                    }
                                                }),
                                            )
                                            .child("→"),
                                    ))
                                    .child(
                                        div()
                                            .id("sf-all-albums")
                                            .ml(px(4.0))
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                                act_all_albums_btn.dispatch(
                                                    &LocalPagesAction::NavigateRoute(
                                                        LocalPageRoute::SongList,
                                                    ),
                                                );
                                                act_all_albums_btn.dispatch(
                                                    &LocalPagesAction::SetDisplayMode(
                                                        SongListDisplayMode::AlbumGrid,
                                                    ),
                                                );
                                            })
                                            .child(l(locale, "全部专辑 ↗", "All Albums ↗")),
                                    ),
                            ),
                    )
                    .child(picks_grid),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(l(locale, "聆听轨迹", "Listening Trail")),
                            )
                            .child(
                                div()
                                    .id("sf-view-all-tracks")
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        let r = if is_recent_tab {
                                            LocalPageRoute::RecentPlayback
                                        } else {
                                            LocalPageRoute::SongList
                                        };
                                        act_view_all.dispatch(&LocalPagesAction::NavigateRoute(r));
                                    })
                                    .child(l(locale, "查看全部 ↗", "View All ↗")),
                            ),
                    )
                    .child(
                        div().flex().flex_row().items_center().child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .p(px(3.0))
                                .rounded(px(10.0))
                                .bg(rgba(0x0f172a09))
                                .border_1()
                                .border_color(sf_border)
                                .child(
                                    div()
                                        .id("sf-tab-recent")
                                        .cursor_pointer()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .when(is_recent_tab, |d| {
                                            d.bg(sf_surface).border_1().border_color(sf_border)
                                        })
                                        .text_size(px(12.0))
                                        .when(is_recent_tab, |d| d.font_weight(FontWeight::SEMIBOLD))
                                        .text_color(if is_recent_tab { sf_sage.into() } else { muted })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.sf_tab = Some(0);
                                                cx.notify();
                                            }),
                                        )
                                        .child(if locale.is_en() {
                                            format!("Recent {recent_len}")
                                        } else {
                                            format!("最近收听 {recent_len}")
                                        }),
                                )
                                .child(
                                    div()
                                        .id("sf-tab-added")
                                        .cursor_pointer()
                                        .px(px(12.0))
                                        .py(px(5.0))
                                        .rounded(px(7.0))
                                        .when(!is_recent_tab, |d| {
                                            d.bg(sf_surface).border_1().border_color(sf_border)
                                        })
                                        .text_size(px(12.0))
                                        .when(!is_recent_tab, |d| d.font_weight(FontWeight::SEMIBOLD))
                                        .text_color(if !is_recent_tab { sf_sage.into() } else { muted })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.sf_tab = Some(1);
                                                cx.notify();
                                            }),
                                        )
                                        .child(if locale.is_en() {
                                            format!("Added {added_len}")
                                        } else {
                                            format!("新近入库 {added_len}")
                                        }),
                                ),
                        ),
                    )
                    .child(sf_rows),
            )
            .child(
                div()
                    .p(px(18.0))
                    .rounded(px(16.0))
                    .bg(sf_surface)
                    .border_1()
                    .border_color(sf_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(sf_sage)
                                    .child("THE COLLECTION"),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(l(locale, "音乐库", "Music Library")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(20.0))
                            .text_size(px(12.5))
                            .child(
                                div()
                                    .id("sf-coll-tracks")
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_stat_tracks.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::SongList,
                                        ));
                                        act_stat_tracks.dispatch(&LocalPagesAction::SetDisplayMode(
                                            SongListDisplayMode::Table,
                                        ));
                                    })
                                    .child(if locale.is_en() {
                                        format!("{track_count} tracks")
                                    } else {
                                        format!("{track_count} 首曲目")
                                    }),
                            )
                            .child(
                                div()
                                    .id("sf-coll-albums")
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_stat_albums.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::SongList,
                                        ));
                                        act_stat_albums.dispatch(&LocalPagesAction::SetDisplayMode(
                                            SongListDisplayMode::AlbumGrid,
                                        ));
                                    })
                                    .child(if locale.is_en() {
                                        format!("{album_count} albums")
                                    } else {
                                        format!("{album_count} 张专辑")
                                    }),
                            )
                            .child(
                                div()
                                    .id("sf-coll-artists")
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                        act_stat_artists.dispatch(&LocalPagesAction::NavigateRoute(
                                            LocalPageRoute::SongList,
                                        ));
                                        act_stat_artists.dispatch(&LocalPagesAction::SetDisplayMode(
                                            SongListDisplayMode::ArtistGrid,
                                        ));
                                    })
                                    .child(if locale.is_en() {
                                        format!("{artist_count} artists")
                                    } else {
                                        format!("{artist_count} 位艺术家")
                                    }),
                            )
                            .child(
                                div()
                                    .text_color(muted)
                                    .child(format_library_duration_for(
                                        m.total_library_duration_sec,
                                        locale,
                                    )),
                            ),
                    ),
            );

        div()
            .flex()
            .when(wide,|d|d.flex_row()).when(!wide,|d|d.flex_col())
            .items_start()
            .gap(px(gap))
            .max_w(px(1560.0))
            .w_full()
            .mx_auto()
            .child(left_dock)
            .child(right_col)
            .into_any_element()
    }
}

