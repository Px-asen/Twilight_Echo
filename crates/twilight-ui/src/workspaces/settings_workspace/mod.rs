//! Native GPUI Settings Workspace:
//! - [`SettingsSectionKey`]: All 12 canonical sections (`overview`..`updates`) + all 6
//!   [`LegacySettingsSection`] aliases (`dsp`, `cache`, `performance`, `desktopLyrics`, `shortcuts`, `about`).
//! - [`SettingsQuickSetup`]: Collapsible onboarding banner with quick jumps to Folders / Audio / Theme.
//! - [`BridgeOutputPanel`]: Core <-> Bridge output switching (`local` | `bridge`), peer invitation
//!   pairing (`twilight-bridge://`), host mode with `44.1..=192 kHz` rate selector, and signal chain.
//! - [`PluginSettingsFormView`]: Strict schema-enforced dynamic plugin `settings-form` renderer
//!   (`MAX_PLUGIN_SETTINGS_FIELDS = 40`, `MAX_PLUGIN_SETTINGS_OPTIONS = 30`, 8 field types).
//! - [`SettingsPageView`]: Complete sidebar + search + 12-section native GPUI settings view.

use super::{WorkspacePalette, workspace_palette, workspace_palette_for_window};
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, SearchField};
use crate::locale::{ActiveLocaleState, UiLocale, l};
use crate::native_style_scope::NativeStyleElement as _;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, div, px, rgb, rgba,
};
use std::rc::Rc;


#[path = "../bpm_settings.rs"]
mod bpm_settings;
pub use bpm_settings::bytes as bpm_cache_size_label;

mod appearance;
mod wallpaper;
mod connections;
mod general;
mod helpers;
mod hotkeys;
mod interface;
mod library;
mod metadata_soft_button;
mod lyrics;
mod desktop_lyrics;
mod echo;
mod navigation;
use navigation::NavigationLayout;
mod overview;
mod playback;
mod playback_output;
mod output_devices;
mod playback_transitions;
mod playback_dsd;
mod playback_engine;
mod playback_recovery;
mod playback_dsp;
mod storage;
mod system;
mod types;
mod updates;

pub use connections::{BridgeOutputActions, BridgeOutputModel, BridgeOutputPanel};
pub use hotkeys::validate_binding_candidate as hotkeys_validate_binding;
pub use navigation::localized_search_title;
pub use overview::{SettingsQuickSetup, SettingsQuickSetupActions, SettingsQuickSetupModel};
pub use system::{
    PluginFieldKind, PluginSettingsField, PluginSettingsFormActions, PluginSettingsFormModel,
    PluginSettingsFormView, PluginSettingsOption, normalize_plugin_settings_form,
};
pub use types::*;

use helpers::{SectionColors, settings_section_icon};

#[derive(Default)]
struct SettingsScrollState {
    handle: gpui::ScrollHandle,
    targets: std::collections::BTreeMap<String, gpui::Bounds<Pixels>>,
    pending: Option<String>,
    fallback_notice: Option<String>,
    focus: std::collections::BTreeMap<String, gpui::FocusHandle>,
    markers: Rc<std::collections::BTreeMap<String, gpui::FocusHandle>>,
    flash: Option<String>,
    revision: u64,
    section: SettingsSectionKey,
    category_handle: gpui::ScrollHandle,
    search_handle: gpui::ScrollHandle,
    search_query: String,
    search_scroll_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedPendingTarget<'a, V> {
    pub bounds: &'a V,
    pub resolved_id: &'a str,
    pub fallback_reason: Option<&'static str>,
}

pub(crate) fn resolve_pending_target<'a, V>(
    pending_id: &'a str,
    targets: &'a std::collections::BTreeMap<String, V>,
    items: &[SettingsSearchItem],
) -> Option<ResolvedPendingTarget<'a, V>> {
    resolve_pending_target_for(pending_id, targets, items, UiLocale::ZhCn)
}

pub(crate) fn resolve_pending_target_for<'a, V>(
    pending_id: &'a str,
    targets: &'a std::collections::BTreeMap<String, V>,
    items: &[SettingsSearchItem],
    locale: UiLocale,
) -> Option<ResolvedPendingTarget<'a, V>> {
    if let Some(bounds) = targets.get(pending_id) {
        return Some(ResolvedPendingTarget {
            bounds,
            resolved_id: pending_id,
            fallback_reason: None,
        });
    }
    if let Some(num) = pending_id
        .strip_prefix("appearance-editor-")
        .and_then(|s| s.parse::<u32>().ok())
    {
        let candidates: &[&str] = match num {
            84..=93 => &["card-appearance", "background-editor", "appearance-workspace"],
            105..=107 => &["liquid-glass", "background-editor", "appearance-workspace"],
            _ => &["background-editor", "appearance-workspace"],
        };
        for &fallback_id in candidates {
            if let Some(bounds) = targets.get(fallback_id) {
                let reason = match fallback_id {
                    "card-appearance" => l(
                        locale,
                        "请在「卡片外观」或「外观工作区」中调整此项卡片参数。",
                        "Adjust this card option in \"Card Appearance\" or \"Appearance Workspace\".",
                    ),
                    "liquid-glass" => l(
                        locale,
                        "请在「液态玻璃材质」或「外观工作区」中调整此项玻璃参数。",
                        "Adjust this Liquid Glass option in \"Liquid Glass\" or \"Appearance Workspace\".",
                    ),
                    _ => l(
                        locale,
                        "请在「背景与界面材质」或「外观工作区」中调整此项外观参数。",
                        "Adjust this appearance option in \"Background & Materials\" or \"Appearance Workspace\".",
                    ),
                };
                return Some(ResolvedPendingTarget {
                    bounds,
                    resolved_id: fallback_id,
                    fallback_reason: Some(reason),
                });
            }
        }
    } else if pending_id.starts_with("appearance-editor-") {
        for fallback_id in ["background-editor", "appearance-workspace"] {
            if let Some(bounds) = targets.get(fallback_id) {
                return Some(ResolvedPendingTarget {
                    bounds,
                    resolved_id: fallback_id,
                    fallback_reason: Some(l(
                        locale,
                        "请在「背景与界面材质」或「外观工作区」中调整此项外观参数。",
                        "Adjust this appearance option in \"Background & Materials\" or \"Appearance Workspace\".",
                    )),
                });
            }
        }
    }
    let item = items.iter().find(|item| item.id == pending_id)?;
    let fallback_id = item.fallback_id?;
    let bounds = targets.get(fallback_id)?;
    Some(ResolvedPendingTarget {
        bounds,
        resolved_id: fallback_id,
        fallback_reason: item.fallback_reason,
    })
}

mod search_target;
pub use search_target::SettingsAnchors;

/// Native settings workspace with 12 canonical sections, search, quick-setup,
/// Bridge Output, and dynamic Plugin `settings-form` panels.
#[derive(IntoElement)]
pub struct SettingsPageView {
    disclosure_flow: crate::presence_motion::FlowScope,
    appearance_panel: Option<gpui::AnyView>,
    audio_panels:Option<[gpui::AnyView;2]>,
    mini_editor: Option<gpui::AnyView>,
    bind_mini: Option<Rc<dyn Fn(SettingsAnchors, &mut App)>>,
    bar_editor: Option<gpui::AnyView>,
    bind_bar:Option<Rc<dyn Fn(SettingsAnchors,&mut App)>>,
    id: ElementId,
    model: SettingsPageModel,
    actions: SettingsPageActions,
    style: StyleRefinement,
    available_width: f32,
    embedded_console: bool,
    scroll_state: Option<gpui::Entity<SettingsScrollState>>,
    anchors: Option<SettingsAnchors>,
    /// This render's motion when the default preset's look is on.
    echo: Option<echo::Frame>,
}

impl SettingsPageView {
    pub fn new(id: impl Into<ElementId>, model: SettingsPageModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: SettingsPageActions::default(),
            disclosure_flow: Default::default(),
            style: StyleRefinement::default(),
            mini_editor: None,
            bind_mini: None,
            appearance_panel: None,
            audio_panels:None,
            bar_editor:None,bind_bar:None,
            available_width: 1200.0,
            embedded_console: false,
            scroll_state: None,
            anchors: None,
            echo: None,
        }
    }

    pub fn actions(mut self, actions: SettingsPageActions) -> Self {
        self.actions = actions;
        self
    }

    pub fn bar_editor(mut self, view:gpui::AnyView,bind:impl Fn(SettingsAnchors,&mut App)+'static)->Self{self.bar_editor=Some(view);self.bind_bar=Some(Rc::new(bind));self}
    pub fn appearance_panel(mut self, view: Option<gpui::AnyView>) -> Self {
        self.appearance_panel = view;
        self
    }
    pub fn audio_panels(mut self, views:Option<[gpui::AnyView;2]>)->Self{self.audio_panels=views;self}
    pub fn mini_editor(mut self, view: gpui::AnyView) -> Self {
        self.mini_editor = Some(view);
        self
    }
    pub fn mini_editor_with_anchors(
        mut self,
        view: gpui::AnyView,
        bind: impl Fn(SettingsAnchors, &mut App) + 'static,
    ) -> Self {
        self.mini_editor = Some(view);
        self.bind_mini = Some(Rc::new(bind));
        self
    }
    pub fn available_width(mut self, width: f32) -> Self {
        self.available_width = width;
        self
    }

    pub fn embedded_console(mut self, embedded: bool) -> Self {
        self.embedded_console = embedded;
        self
    }

}

impl SettingsPageView {
    fn render_active_section(
        &self,
        pal: &WorkspacePalette,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = ActiveLocaleState::current(cx);
        let m = &self.model;
        let sec_info = m.active_section.info();
        let dark = pal.is_dark;
        let viewport = window.viewport_size();
        let wallpaper_sample = crate::theme_cx::ActiveThemeState::nova_wallpaper(window, cx)
            .and_then(|wall| {
                wall.ink([
                    360.,
                    280.,
                    (viewport.width.as_f32() - 360.).max(1.),
                    (viewport.height.as_f32() - 280.).max(1.),
                ])
            });
        let wallpaper = wallpaper_sample.is_some();
        let sampled_surface = wallpaper_sample.map(crate::nova::WallpaperInk::glass_surface);
        let border_c = if dark {
            if wallpaper { rgba(0xffffff28) } else { rgba(0xffffff12) }
        } else if wallpaper {
            rgba(0x0f172a28)
        } else {
            rgba(0x0f172a12)
        };
        let card_bg = if dark {
            if wallpaper { rgba(0x071018d8) } else { rgba(0xffffff05) }
        } else if wallpaper {
            sampled_surface.map(Into::into).unwrap_or_else(|| rgba(0xffffff92))
        } else {
            rgba(0xffffffe8)
        };
        let inner_bg = if dark {
            if wallpaper { rgba(0x00000066) } else { rgba(0xffffff04) }
        } else if wallpaper {
            sampled_surface
                .map(|color| color.opacity((color.a * 0.55).clamp(0.12, 0.32)).into())
                .unwrap_or_else(|| rgba(0xffffff38))
        } else {
            rgba(0x0f172a04)
        };
        let ink = if dark || wallpaper_sample.is_some_and(|sample| sample.light) {
            rgb(0xf8fafc)
        } else {
            rgb(0x10131a)
        };
        let muted = if dark || wallpaper_sample.is_some_and(|sample| sample.light) {
            rgb(0xc6d0df)
        } else if wallpaper {
            rgb(0x475569)
        } else {
            rgb(0x64748b)
        };
        let sc = SectionColors { dark, border_c, card_bg, inner_bg, ink, muted };

        let echo = self.echo.clone();
        let mut pane = div().flex().flex_col().gap(px(20.0));
        pane = if let Some(f) = &echo {
            let compact = window.viewport_size().width <= px(900.);
            pane.child(self.echo_hero(f, dark, compact, window, cx))
        } else { pane.child(
            div()
                .pt(px(8.0))
                .px(px(4.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(28.0))
                        .line_height(px(32.2))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(sec_info.localized_label(locale))
                        .css_scope("h1", &["settings-page-title"]),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .text_color(ink)
                        .child(sec_info.localized_description(locale))
                        .css_scope("p", &["settings-page-description"])
                        .observe_bounds(|b,_,c|crate::audit::record("settings-page-description".into(),vec![b],c)),
                ).css_scope("header", &["settings-page-header"]),
        ) };

        if !m.onboarding_completed && m.library_folders.is_empty() {
            let qs_open_state = window.use_keyed_state("settings-quick-setup-open", cx, |_, _| m.quick_setup.open);
            let mut qs_model = m.quick_setup.clone();
            qs_model.open = *qs_open_state.read(cx);
            let parent_toggle = self.actions.quick_setup.on_toggle_open.clone();
            let mut qs_actions = self.actions.quick_setup.clone();
            qs_actions.on_toggle_open = Some(Rc::new(move |open, w, a| {
                qs_open_state.update(a, |v, _| *v = open);
                if let Some(cb) = &parent_toggle {
                    cb(open, w, a);
                }
                w.refresh();
            }));
            pane = pane.child(
                SettingsQuickSetup::new(format!("{}-quick-setup", self.id), qs_model)
                    .motion(self.disclosure_flow.clone(),self.tier()).actions(qs_actions),
            );
        }

        let local_fallback_notice = self
            .scroll_state
            .as_ref()
            .and_then(|s| s.read(cx).fallback_notice.clone())
            .filter(|s| !s.is_empty());
        let notice_text = if !m.settings_notice.is_empty() {
            Some(m.settings_notice.clone())
        } else {
            local_fallback_notice
        };
        if notice_text.is_some() || !m.settings_error.is_empty() {
            let mut bar = div().w_full().flex().flex_col().gap(px(8.0));
            if let Some(notice) = notice_text {
                bar = bar.child(
                    div()
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(12.0))
                        .bg(pal.primary_soft)
                        .border_1()
                        .border_color(pal.primary.opacity(0.28))
                        .text_size(px(12.5))
                        .text_color(ink)
                        .child(notice),
                );
            }
            if !m.settings_error.is_empty() {
                bar = bar.child(
                    div()
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(12.0))
                        .bg(pal.danger.opacity(0.12))
                        .border_1()
                        .border_color(pal.danger.opacity(0.32))
                        .text_size(px(12.5))
                        .text_color(pal.danger)
                        .child(m.settings_error.clone()),
                );
            }
            pane = pane.child(bar);
        }

        if !m.restart_reasons.is_empty() {
            let on_relaunch = self.actions.on_relaunch.clone();
            pane = pane.child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-restart-banner",
                        self.id
                    ))))
                    .w_full()
                    .px(px(16.0))
                    .py(px(12.0))
                    .rounded(px(14.0))
                    .bg(pal.primary_soft)
                    .border_1()
                    .border_color(pal.primary.opacity(0.30))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                    div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(l(locale, "需要重启以应用更改", "Restart required to apply changes")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(m.restart_reasons.join(l(locale, "、", ", "))),
                            ),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-relaunch-btn", self.id),
                            l(locale, "立即重启", "Restart Now"),
                        )
                            .variant(BohrButtonVariant::Soft)
                            .size(BohrButtonSize::Sm)
                            .icon(twilight_theme::ThemeIconSlot::NavigationRefresh)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_relaunch {
                                    cb(w, a);
                                }
                            }),
                    ),
            );
        }

        let section = div().w_full().flex().flex_col().gap(px(20.));
        let section = match m.active_section {
            SettingsSectionKey::Overview => self.render_overview(section, pal, &sc, window, cx),
            SettingsSectionKey::General => self.render_general(section, pal, &sc, window, cx),
            SettingsSectionKey::Appearance => self.render_appearance(section, pal, &sc, window, cx),
            SettingsSectionKey::Interface => self.render_interface(section, pal, &sc, window, cx),
            SettingsSectionKey::Lyrics => self.render_lyrics(section, pal, &sc),
            SettingsSectionKey::Playback => self.render_playback(section, pal, &sc, window, cx),
            SettingsSectionKey::Library => self.render_library(section, pal, &sc, window, cx),
            SettingsSectionKey::Storage => self.render_storage(section, pal, &sc, window, cx),
            SettingsSectionKey::Connections => self.render_connections(section, pal, &sc, window, cx),
            SettingsSectionKey::Hotkeys => self.render_hotkeys(section, pal, &sc, window, cx),
            SettingsSectionKey::System => self.render_system(section, pal, &sc, window, cx),
            SettingsSectionKey::Updates => self.render_updates(section, pal, &sc, window, cx),
        };
        let body = self.target(search_target::SECTION, section);
        match &echo {
            // The section settles in under its hero; a search jump only fades so the
            // anchor it scrolls to is measured where it ends up.
            Some(f) => {
                let travel = if m.active_anchor.is_some() { 0. } else { f.travel(26.) };
                pane.child(echo::rise(body, f.out(0.16, 0.75), travel))
            }
            None => pane.child(body),
        }
    }
}

impl Styled for SettingsPageView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for SettingsPageView {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.disclosure_flow=crate::presence_motion::FlowScope::key(&format!("{}-{:?}",self.id,self.model.active_section),window,cx);
        let scroll = window.use_keyed_state("settings-scroll-state", cx, |_, _| {
            SettingsScrollState::default()
        });
        let echo_on = echo::on(self.embedded_console, cx);
        scroll.update(cx, |state, cx| {
            if state.section != self.model.active_section {
                state.section = self.model.active_section;
                if let Some(index) = ALL_SETTINGS_SECTIONS.iter().position(|s| s.key == state.section) {
                    // The default preset's rail draws its gliding plate as the strip's first child.
                    state.category_handle.scroll_to_item(index + usize::from(echo_on));
                }
                state.handle.set_offset(gpui::point(px(0.), px(0.)));
                state.targets.clear();
                state.focus.clear();
                state.fallback_notice = None;
            }
            if state.revision != self.model.anchor_revision {
                state.revision = self.model.anchor_revision;
                let anchor = self.model.active_anchor.as_deref().map(|id| match id {
                    "welcome-screen" => "onboarding",
                    "replay-welcome" => "reopen-onboarding",
                    _ => id,
                });
                state.markers = if self.model.search_anchor_revision == Some(state.revision) {
                    search_target::markers(anchor.unwrap_or(search_target::SECTION), cx)
                } else { Rc::default() };
                state.flash = None;
                state.targets.clear();
                state.pending = anchor.map(str::to_owned);
                if state.pending.is_none() {
                    state.handle.set_offset(gpui::point(px(0.), px(0.)));
                }
                state.fallback_notice = None;
            }
            if state.search_query != self.model.search_query {
                state.search_query = self.model.search_query.clone();
                state.search_handle.set_offset(gpui::point(px(0.), px(0.)));
            }
            if state.search_scroll_revision != self.model.search_scroll_revision {
                state.search_scroll_revision = self.model.search_scroll_revision;
                state
                    .search_handle
                    .scroll_to_item(self.model.search_selected);
            }
        });
        let handle = scroll.read(cx).handle.clone();
        self.scroll_state = Some(scroll.clone());
        // The original categories stylesheet is keyed to the confirmed document
        // theme, independently of the experience's day/night wrapper palette.
        let pal = if self.embedded_console { workspace_palette(cx) } else { workspace_palette_for_window(window, cx) };
        if echo_on {
            self.echo = Some(echo::frame(self.model.active_section, self.tier(), pal.is_dark, window, cx));
        }
        let anchors = SettingsAnchors { flow:self.disclosure_flow.clone(),tier:self.tier(),state: scroll.clone(), markers: scroll.read(cx).markers.clone(), flash: scroll.read(cx).flash.clone(), primary: pal.primary };
        self.anchors = Some(anchors.clone());
        if self.model.active_section == SettingsSectionKey::Interface {
            if let Some(bind) = &self.bind_bar {
                bind(anchors.clone(), cx);
            }
            if let Some(bind) = &self.bind_mini {
                bind(anchors, cx);
            }
        }
        let mut layout = NavigationLayout::new(window.viewport_size());
        layout.echo = self.echo.is_some();
        let sidebar = self.render_navigation(layout, &pal, &scroll, window, cx);
        let active_pane = self.render_active_section(&pal, window, cx);
        if let Some(f) = &self.echo {
            echo::settle(f, window);
        }
        let on_search_fallback = self.actions.on_search_fallback.clone();
        window.on_next_frame(move |w,cx| search_target::after_frame(scroll,layout.compact,on_search_fallback,w,cx));
        if self.embedded_console {
            let diagnostics_toast = self.diagnostics_toast();
            let compact = window.viewport_size().width <= px(760.);
            let inset = if compact { 16. } else { 36. };
            let top = if handle.bounds().size.height > px(0.) { handle.bounds().top().as_f32() } else { 208.72 };
            let stack = div().w_full().max_w(px(1120.)).mx_auto().flex()
                .when(!layout.compact, |d| d.flex_row().gap(px(32.)).child(div().w(px(192.)).flex_shrink_0()))
                .when(layout.compact, |d| d.flex_col().pt(px(120.)))
                .child(div().flex_1().min_w_0().on_children_prepainted(|bounds, _, cx| crate::audit::record("settings-content".into(), bounds, cx)).child(active_pane))
                .pb(px(24.));
            return div().id(self.id).relative().size_full().min_h_0()
                .child(div().id("settings-content-scroll").track_scroll(&handle)
                    .size_full().overflow_y_scroll().pt(px(24.)).pr(px(10.)).child(stack))
                .child(div().absolute()
                    .when(layout.compact, |d| d.left_0().right(px(10.)).top(px(24.)))
                    // A fixed rail in the Electron console can cover the EQ/DSP tab labels.
                    // Keep the reference x-position, but leave the terminal navigation clickable.
                    .when(!layout.compact, |d| d.left(px(layout.left() - inset)).top(px((layout.top() - top).max(24.))))
                    .on_children_prepainted(|bounds, _, cx| crate::audit::record("settings-navigation".into(), bounds, cx))
                    .child(sidebar))
                .children(diagnostics_toast)
                .css_scope("main", &["settings-preview-page"]).css_attribute("data-settings-layout","categories");
        }
        let content = div().flex().flex_col().flex_1().min_w_0().child(active_pane);
        let container = div()
            .w_full().max_w(px(1120.)).mx_auto()
            .flex().items_start()
            .when(!layout.compact, |e| e.flex_row().gap(px(32.)).child(div().w(px(192.)).flex_shrink_0()))
            .when(layout.compact, |e| e.flex_col().pt(px(120.)))
            .on_children_prepainted(|bounds, _, cx| {
                if let Some(content) = bounds.last() {
                    crate::audit::record("settings-content".into(), vec![*content], cx);
                }
            })
            .pb(px(48.)).child(content.w_full());
        let diagnostics_toast = self.diagnostics_toast();
        let mut root = div();
        *root.style() = self.style;
        let page_top = if handle.bounds().size.height > px(0.) { handle.bounds().top().as_f32() } else { 40. };
        root.id(self.id)
            .relative().flex().flex_col().size_full().overflow_hidden()
            .child(div()
                .id("settings-content-scroll").track_scroll(&handle)
                .size_full().overflow_y_scroll()
                .pl(px(if layout.compact { 16. } else { 32. }))
                .pr(px(if layout.compact { 26. } else { 42. }))
                .pt(px(if layout.compact { 16. } else { 28. }))
                .child(container))
            .child(div().absolute()
                .when(layout.compact, |e| e.left(px(16.)).right(px(26.)).top(px(16.)))
                // The original fixed rail centers its actual content height.
                // Authored input dimensions must move the rail with its content.
                .when(!layout.compact, |e| e.left(px(layout.left())).top(px(-page_top))
                    .h(window.viewport_size().height).flex().flex_col().justify_center())
                .on_children_prepainted(|bounds, _, cx| crate::audit::record("settings-navigation".into(), bounds, cx))
                .child(sidebar))
            .children(diagnostics_toast)
            .css_scope("main", &["settings-preview-page"]).css_attribute("data-settings-layout","categories")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_pending_target_uses_fallback_id_and_reason_when_anchor_absent() {
        let mut targets = std::collections::BTreeMap::new();
        targets.insert("player-bar-visibility".to_string(), 100u32);
        targets.insert("dsp-master".to_string(), 200u32);

        // Conditional anchor absent (`can_auto_hide() == false`): falls back to `player-bar-visibility`.
        let res = resolve_pending_target(
            "player-bar-threshold",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
        )
        .expect("fallback_id should resolve");
        assert_eq!(res.resolved_id, "player-bar-visibility");
        assert_eq!(*res.bounds, 100);
        assert_eq!(res.fallback_reason, None);

        let delay_res = resolve_pending_target(
            "player-bar-delay",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
        )
        .expect("delay fallback_id should resolve");
        assert_eq!(delay_res.resolved_id, "player-bar-visibility");
        assert_eq!(*delay_res.bounds, 100);

        // When primary anchor is present, it takes precedence over fallback_id.
        targets.insert("player-bar-threshold".to_string(), 300u32);
        let direct = resolve_pending_target(
            "player-bar-threshold",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
        )
        .expect("direct target should resolve");
        assert_eq!(direct.resolved_id, "player-bar-threshold");
        assert_eq!(*direct.bounds, 300);
        assert_eq!(direct.fallback_reason, None);

        // Item with fallback_reason surfaces reason when falling back.
        let dsp_res = resolve_pending_target(
            "volume-normalization",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
        )
        .expect("dsp fallback should resolve");
        assert_eq!(dsp_res.resolved_id, "dsp-master");
        assert_eq!(*dsp_res.bounds, 200);
        assert!(dsp_res.fallback_reason.is_some());

        // Missing target with no registered fallback returns None.
        assert!(
            resolve_pending_target("non-existent-anchor", &targets, DEFAULT_SETTINGS_SEARCH_ITEMS)
                .is_none()
        );

        // `appearance-editor-*` targets fall back to `background-editor` / `appearance-workspace`.
        targets.insert("appearance-workspace".to_string(), 400u32);
        let ed_ws = resolve_pending_target(
            "appearance-editor-84",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
        )
        .expect("appearance-editor fallback to workspace");
        assert_eq!(ed_ws.resolved_id, "appearance-workspace");
        assert!(ed_ws.fallback_reason.is_some());

        targets.insert("background-editor".to_string(), 500u32);
        let ed_bg = resolve_pending_target(
            "appearance-editor-73",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
        )
        .expect("appearance-editor fallback to background-editor");
        assert_eq!(ed_bg.resolved_id, "background-editor");
        assert!(ed_bg.fallback_reason.is_some());

        // Card & Liquid Glass search anchors resolve to dedicated Settings quick-links when present.
        targets.insert("card-appearance".to_string(), 600u32);
        targets.insert("liquid-glass".to_string(), 700u32);
        let ed_card = resolve_pending_target_for(
            "appearance-editor-84",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
            UiLocale::EnUs,
        )
        .expect("card anchor resolves to card-appearance");
        assert_eq!(ed_card.resolved_id, "card-appearance");
        assert_eq!(*ed_card.bounds, 600);
        assert!(ed_card.fallback_reason.is_some_and(|r| !r.is_empty()));

        let ed_glass = resolve_pending_target_for(
            "appearance-editor-105",
            &targets,
            DEFAULT_SETTINGS_SEARCH_ITEMS,
            UiLocale::EnUs,
        )
        .expect("glass anchor resolves to liquid-glass");
        assert_eq!(ed_glass.resolved_id, "liquid-glass");
        assert_eq!(*ed_glass.bounds, 700);
        assert!(ed_glass.fallback_reason.is_some_and(|r| !r.is_empty()));
    }
}

pub mod personal_backup_view;
