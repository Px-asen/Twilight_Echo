//! Native GPUI Audio & DSP Workspace:
//! - [`AudioWorkspaceView`]: Unified `DspRack` + `Equalizer` workspace.
//! - Exact RBJ Biquad frequency-response math (`compute_biquad_coefficients`, `compute_composite_response`)
//!   matching `src/shared/eqResponse.ts` / `ParametricEqProcessor.cpp`.
//! - All 17 [`DspNodeKind`] cards with drag/drop + button reordering (`move_dsp_node`).
//! - 10-band / 32-band interactive Graphic & Parametric Equalizer canvas (`PathBuilder` curves & handles).
//! - OPRA headphone profile browser, Equal-Loudness A/B [`DspAuditionViewState`] (`±0.1 LU`, `-0.99 dBTP`),
//!   Convolver IR loader, Stereo Field, paged 32-param VST3 inspector, and OutputStage SRC/dither/-3dB headroom.

use super::{
    WorkspacePalette, labeled_select_row, labeled_slider_row, labeled_switch_row, section_heading,
};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSelect, BohrSwitch,
    BohrSwitchSize, SearchField, SelectOption,
};
use crate::hsla_from_rgb_u8;
use crate::icons::{ThemeIcon, ui_svg_icon, ui_svgs};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, DispatchPhase, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, Pixels,
    Point, RenderOnce, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, canvas, div, point, px, rgb, rgba,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use std::sync::Arc;
use twilight_theme::ThemeIconSlot;

mod actions;
mod catalog;
mod eq_response;
mod model;

pub use actions::*;
pub use catalog::*;
pub use eq_response::*;
pub use model::*;

mod eq_curves;
mod graphic_eq;
mod header;
mod inspector;
mod library;
mod output;
mod overview;
mod parametric_eq;
mod rack;
mod scene_rules;
mod vst3_parameters;


#[derive(Clone)]
struct EqUiLocalState {

    display_range_db: f64,
    clipboard: Option<(f64, Vec<EqBandModel>)>,
    seen_created_id:String,
    editing_preset_key: String,
    editing_preset_name: String,
    saving_preset: bool,
    preset_draft_name: String,
    show_measured_source: bool,
    show_target_response: bool,
    show_individual_filters: bool,
    show_combined_filter: bool,
    show_corrected_response: bool,
    fader_drag: Option<eq_graphic_fader::Drag>,
}

impl Default for EqUiLocalState {
    fn default() -> Self {
        Self {

            display_range_db: 12.0,
            clipboard: None,
            seen_created_id:String::new(),editing_preset_key:String::new(),editing_preset_name:String::new(),
            saving_preset: false,
            preset_draft_name: String::new(),
            show_measured_source: true,
            show_target_response: true,
            show_individual_filters: true,
            show_combined_filter: true,
            show_corrected_response: true,
            fader_drag: None,
        }
    }
}

#[derive(Default)]
struct EqCurveDragState {
    bounds: Arc<Mutex<Bounds<Pixels>>>,
    dragging_band: Arc<Mutex<Option<usize>>>,
}

#[derive(Default)]
struct RackDragState {
    source_idx: Arc<Mutex<Option<usize>>>,
}

/// Complete GPUI Audio / DSP Workspace element (`DspRackPage` + `EqualizerPage` + OPRA + A/B Audition).
#[derive(IntoElement)]
pub struct AudioWorkspaceView {
    id: ElementId,
    model: DspWorkspaceModel,
    actions: DspWorkspaceActions,
    detached_host: bool,
    embedded_console: bool,
    style: StyleRefinement,
}

#[path="eq_preset_menu.rs"]
mod eq_preset_menu;
#[path="opra_panel.rs"] mod opra_panel;
#[path="eq_graphic_fader.rs"] mod eq_graphic_fader;
#[path="eq_parameter_knob.rs"] mod eq_parameter_knob;
#[path="eq_parameter_edit.rs"] mod eq_parameter_edit;
#[path="eq_spectrum.rs"] mod eq_spectrum;
#[path="dsp_nova/mod.rs"] mod dsp_nova;
#[path="console_eq.rs"] mod console_eq;
#[path="console_rack.rs"] mod console_rack;

impl AudioWorkspaceView {
    pub fn new(id: impl Into<ElementId>, model: DspWorkspaceModel) -> Self {
        Self {
            id: id.into(),
            model,
            actions: DspWorkspaceActions::default(),
            detached_host: false,
            embedded_console: false,
            style: StyleRefinement::default(),
        }
    }

    pub fn actions(mut self, actions: DspWorkspaceActions) -> Self {
        self.actions = actions;
        self
    }

    pub fn detached_host(mut self, detached: bool) -> Self {
        self.detached_host = detached;
        self
    }

    pub fn embedded_console(mut self, embedded: bool) -> Self {
        self.embedded_console = embedded;
        self
    }

    /// Returns `(is_detached_placeholder, header_detach_label)` for layout & unit verification.
    pub fn detached_view_layout(model: &DspWorkspaceModel, detached_host: bool) -> (bool, &'static str) {
        Self::detached_view_layout_for(model, detached_host, crate::UiLocale::ZhCn)
    }

    pub fn detached_view_layout_for(
        model: &DspWorkspaceModel,
        detached_host: bool,
        locale: crate::UiLocale,
    ) -> (bool, &'static str) {
        let placeholder = !detached_host && model.detached_window_open;
        let button_label = if detached_host {
            crate::l(locale, "❐  收回", "❐  Dock")
        } else {
            crate::l(locale, "❐  弹出窗口", "❐  Pop out")
        };
        (placeholder, button_label)
    }
}

impl Styled for AudioWorkspaceView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl AudioWorkspaceView {
    fn render_detached_placeholder(
        &self,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Stateful<gpui::Div> {
        let on_focus = self.actions.on_focus_detached.clone();
        let on_dock = self.actions.on_dock_detached.clone();
        let focus_id = format!("{}-focus-detached-btn", self.id);
        let focus_audit = focus_id.clone();
        let dock_id = format!("{}-dock-detached-btn", self.id);
        let dock_audit = dock_id.clone();
        let mark_border = if pal.is_dark {
            rgba(0xffffff24)
        } else {
            rgba(0x0f172a24)
        };

        div()
            .id(format!("{}-detached-placeholder", self.id))
            .size_full()
            .p(px(24.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(
                div()
                    .size(px(56.0))
                    .mb(px(6.0))
                    .rounded_full()
                    .border_1()
                    .border_color(mark_border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(19.0))
                    .text_color(pal.fg_muted)
                    .child("❐"),
            )
            .child(
                div()
                    .text_size(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.fg)
                    .child(crate::l(
                        locale,
                        "DSP 工作台已在独立窗口中打开",
                        "DSP Workbench is open in a separate window",
                    )),
            )
            .child(
                div()
                    .max_w(px(380.0))
                    .text_center()
                    .text_size(px(13.0))
                    .line_height(px(21.0))
                    .text_color(pal.fg_muted)
                    .child(crate::l(
                        locale,
                        "草稿、试听与监测都在独立窗口中继续运行；收回后保持不变。",
                        "Drafts, audition, and monitoring continue running in the separate window and stay intact when docked back.",
                    )),
            )
            .child(
                div()
                    .mt(px(12.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(focus_audit.clone(), b, cx);
                            })
                            .child(
                                BohrButton::new(focus_id, crate::l(locale, "显示窗口", "Show Window"))
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_focus {
                                            cb(w, a);
                                        }
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .on_children_prepainted(move |b, _, cx| {
                                crate::audit::record(dock_audit.clone(), b, cx);
                            })
                            .child(
                                BohrButton::new(dock_id, crate::l(locale, "收回主窗口", "Dock to Main Window"))
                                    .size(BohrButtonSize::Md)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, w, a| {
                                        if let Some(cb) = &on_dock {
                                            cb(w, a);
                                        }
                                    }),
                            ),
                    ),
            )
    }
}

impl RenderOnce for AudioWorkspaceView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = super::workspace_palette_for_window(window, cx);
        let locale = crate::ActiveLocaleState::current(cx);
        let bg = if self.embedded_console { gpui::Hsla::transparent_black() } else if pal.is_dark {
            hsla_from_rgb_u8(16, 18, 22, 1.0)
        } else {
            pal.bg
        };

        let (show_placeholder, _) = Self::detached_view_layout_for(&self.model, self.detached_host, locale);
        if show_placeholder {
            let placeholder = self.render_detached_placeholder(&pal, locale);
            let mut root = div()
                .id(self.id)
                .size_full()
                .bg(bg)
                .child(placeholder);
            use gpui::Refineable as _;
            root.style().refine(&self.style);
            return root.into_any_element();
        }
        if !self.embedded_console && dsp_nova::on(cx) {
            return self.nova_render(pal, locale, window, cx);
        }

        let header = self.render_header(&pal, locale);
        let body = match self.model.active_tab {
            AudioWorkspaceTab::Overview => self.render_overview_tab(&pal, locale, window, cx),
            AudioWorkspaceTab::Equalizer => self.render_equalizer_tab(window, cx, &pal),
            AudioWorkspaceTab::DspRack if self.embedded_console => self.console_rack_toolbar(&pal, locale),
            AudioWorkspaceTab::DspRack => self.render_dsp_rack(window, cx, &pal),
            AudioWorkspaceTab::Output => self.render_output_tab(&pal, locale),
            AudioWorkspaceTab::Library => self.render_library_tab(&pal, locale),
        };

        let mut root = div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pb(px(28.0))
            .size_full()
            .overflow_y_scroll()
            .bg(bg);
        use gpui::Refineable as _;
        root.style().refine(&self.style);
        root.when(self.embedded_console, |d| d.pb_0())
            .when(self.embedded_console && self.model.active_tab != AudioWorkspaceTab::DspRack, |d| d.py(px(24.)))
            .when(!self.embedded_console, |d| d.child(header.flex_shrink_0()))
            .child(body.when(self.embedded_console && self.model.active_tab == AudioWorkspaceTab::Equalizer && self.model.eq_mode == EqMode::Graphic,
                |d| d.flex_1().min_h_0()).when(!(self.embedded_console && self.model.active_tab == AudioWorkspaceTab::Equalizer && self.model.eq_mode == EqMode::Graphic),|d|d.flex_shrink_0()))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
