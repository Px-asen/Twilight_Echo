//! Crisp Phosphor vector icons (all 62 canonical [`ThemeIconSlot`] variants x 3 weights:
//! `outline`, `rounded`, `filled`) plus custom `theme-asset://` / `data:` icon fallback.

#[path = "icons_data.rs"]
mod icons_data;
mod icons_home_data {
    include!("icons_home_data.rs");
}

use crate::theme_cx::{ActiveThemeState, hsla_from_rgb_u8};
use base64::Engine as _;
use gpui::{
    AnyElement, App, FontWeight, Hsla, Image, ImageFormat, ImageSource, IntoElement, ObjectFit,
    ParentElement as _, Pixels, RenderOnce, Resource, SharedUri, Styled as _, StyledImage as _,
    Window, div, img, px, svg,
};
use std::sync::Arc;
use twilight_theme::{THEME_ICON_SLOT_REGISTRY, ThemeIconFamily, ThemeIconSlot};

const SVG_PLAY_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M266 880a70.74 70.74 0 0 1-35-9.34c-24-13.6-38.92-40-38.92-68.66V222c0-28.74 14.92-55.06 38.92-68.66a70.26 70.26 0 0 1 71.54 0.9l495.7 296.72a72 72 0 0 1 0 122l-495.78 296.8A71 71 0 0 1 266 880z\"/></svg>";
const SVG_PAUSE_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M299 128h85a43 43 0 0 1 43 43v682a43 43 0 0 1-43 43h-85a43 43 0 0 1-43-43V171a43 43 0 0 1 43-43zM640 128h85a43 43 0 0 1 43 43v682a43 43 0 0 1-43 43h-85a43 43 0 0 1-43-43V171a43 43 0 0 1 43-43z\"/></svg>";
const SVG_NEXT_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M196 260v504c0 33 37 54 65 36l382-252a43 43 0 0 0 0-72L261 224c-28-18-65 3-65 36zM772 222c31 0 56 25 56 56v468c0 31-25 56-56 56s-56-25-56-56V278c0-31 25-56 56-56z\"/></svg>";
const SVG_PREV_SOLID: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M828 260v504c0 33-37 54-65 36L381 548a43 43 0 0 1 0-72l382-252c28-18 65 3 65 36zM252 222c-31 0-56 25-56 56v468c0 31 25 56 56 56s56-25 56-56V278c0-31-25-56-56-56z\"/></svg>";
const SVG_HIFI_SLIDERS: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M213 96a37 37 0 0 1 37 37v187h-74V133a37 37 0 0 1 37-37zM176 520h74v371a37 37 0 0 1-74 0V520zM109 320h208a24 24 0 0 1 24 24v152a24 24 0 0 1-24 24H109a24 24 0 0 1-24-24V344a24 24 0 0 1 24-24zM157 392v56h112v-56H157zM512 96a37 37 0 0 1 37 37v387h-74V133a37 37 0 0 1 37-37zM475 720h74v171a37 37 0 0 1-74 0V720zM408 520h208a24 24 0 0 1 24 24v152a24 24 0 0 1-24 24H408a24 24 0 0 1-24-24V544a24 24 0 0 1 24-24zM456 592v56h112v-56H456zM811 96a37 37 0 0 1 37 37v107h-74V133a37 37 0 0 1 37-37zM774 440h74v451a37 37 0 0 1-74 0V440zM707 240h208a24 24 0 0 1 24 24v152a24 24 0 0 1-24 24H707a24 24 0 0 1-24-24V264a24 24 0 0 1 24-24zM755 312v56h112v-56H755z\" fill-rule=\"evenodd\"/></svg>";
const SVG_MINI_PLAYER: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M171 170h682a86 86 0 0 1 86 86v512a86 86 0 0 1-86 86H171a86 86 0 0 1-86-86V256a86 86 0 0 1 86-86zM187 244h650a28 28 0 0 1 28 28v480a28 28 0 0 1-28 28H187a28 28 0 0 1-28-28V272a28 28 0 0 1 28-28zM534 448h234a42 42 0 0 1 42 42v172a42 42 0 0 1-42 42H534a42 42 0 0 1-42-42V490a42 42 0 0 1 42-42zM574 518h154a12 12 0 0 1 12 12v92a12 12 0 0 1-12 12H574a12 12 0 0 1-12-12v-92a12 12 0 0 1 12-12z\" fill-rule=\"evenodd\"/></svg>";
const SVG_QUEUE_LIST: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" fill=\"currentColor\"><path d=\"M144 212a44 44 0 1 1 0 88a44 44 0 1 1 0-88zM144 468a44 44 0 1 1 0 88a44 44 0 1 1 0-88zM144 724a44 44 0 1 1 0 88a44 44 0 1 1 0-88zM357 219h526a37 37 0 0 1 0 74H357a37 37 0 0 1 0-74zM357 475h526a37 37 0 0 1 0 74H357a37 37 0 0 1 0-74zM357 731h526a37 37 0 0 1 0 74H357a37 37 0 0 1 0-74z\"/></svg>";

/// Crisp outline Lucide-compatible vector icons matching Electron's exact iconography across
/// Settings, Appearance Dock, Locate FAB, Plugins, Streaming, Radio, Zones, and Task Center.
pub mod ui_svgs {
    pub const CROSSHAIR_TARGET: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"7\"/><circle cx=\"12\" cy=\"12\" r=\"2\" fill=\"currentColor\" stroke=\"none\"/><line x1=\"12\" y1=\"2\" x2=\"12\" y2=\"5\"/><line x1=\"12\" y1=\"19\" x2=\"12\" y2=\"22\"/><line x1=\"2\" y1=\"12\" x2=\"5\" y2=\"12\"/><line x1=\"19\" y1=\"12\" x2=\"22\" y2=\"12\"/></svg>";
    pub const HEADPHONES: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M3 18v-6a9 9 0 0 1 18 0v6\"/><path d=\"M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z\"/></svg>";
    pub const GRID_FOUR: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"3\" y=\"3\" width=\"7\" height=\"7\" rx=\"1.5\"/><rect x=\"14\" y=\"3\" width=\"7\" height=\"7\" rx=\"1.5\"/><rect x=\"14\" y=\"14\" width=\"7\" height=\"7\" rx=\"1.5\"/><rect x=\"3\" y=\"14\" width=\"7\" height=\"7\" rx=\"1.5\"/></svg>";
    pub const SLIDERS_HORIZONTAL: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><line x1=\"4\" y1=\"6\" x2=\"20\" y2=\"6\"/><circle cx=\"9\" cy=\"6\" r=\"2\" fill=\"currentColor\"/><line x1=\"4\" y1=\"12\" x2=\"20\" y2=\"12\"/><circle cx=\"15\" cy=\"12\" r=\"2\" fill=\"currentColor\"/><line x1=\"4\" y1=\"18\" x2=\"20\" y2=\"18\"/><circle cx=\"10\" cy=\"18\" r=\"2\" fill=\"currentColor\"/></svg>";
    pub const PALETTE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M12 2a10 10 0 0 0 0 20c1.4 0 2.2-.8 2.2-1.8 0-.5-.2-.9-.5-1.3-.3-.4-.4-.7-.4-1.2 0-.9.7-1.7 1.7-1.7H17a5 5 0 0 0 5-5c0-4.9-4.5-9-10-9z\"/><circle cx=\"7.5\" cy=\"10.5\" r=\"1\" fill=\"currentColor\"/><circle cx=\"10.5\" cy=\"7.5\" r=\"1\" fill=\"currentColor\"/><circle cx=\"14.5\" cy=\"7.5\" r=\"1\" fill=\"currentColor\"/><circle cx=\"16.5\" cy=\"10.5\" r=\"1\" fill=\"currentColor\"/></svg>";
    pub const WINDOW_LAYOUT: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"3\" y=\"4\" width=\"18\" height=\"16\" rx=\"2.5\"/><path d=\"M14 9l3 0 0 3\"/><line x1=\"17\" y1=\"9\" x2=\"12\" y2=\"14\"/></svg>";
    pub const LYRICS_LINES: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.9\" stroke-linecap=\"round\"><line x1=\"4\" y1=\"7\" x2=\"20\" y2=\"7\"/><line x1=\"4\" y1=\"12\" x2=\"16\" y2=\"12\"/><line x1=\"4\" y1=\"17\" x2=\"12\" y2=\"17\"/></svg>";
    pub const DOWNLOAD_TRAY: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4\"/><polyline points=\"7 10 12 15 17 10\"/><line x1=\"12\" y1=\"15\" x2=\"12\" y2=\"3\"/></svg>";
    pub const LINK_CHAIN: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71\"/><path d=\"M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71\"/></svg>";
    pub const BOLT: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><polygon points=\"13 2 3 14 12 14 11 22 21 10 12 10 13 2\"/></svg>";
    pub const INFO_CIRCLE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"9\"/><line x1=\"12\" y1=\"16\" x2=\"12\" y2=\"12\"/><circle cx=\"12\" cy=\"8\" r=\"0.8\" fill=\"currentColor\"/></svg>";
    pub const CHECK_CIRCLE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"9\"/><polyline points=\"8.5 12.5 11 15 16 9.5\"/></svg>";
    pub const COMPASS: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"9\"/><polygon points=\"16.2 7.8 14.1 14.1 7.8 16.2 9.9 9.9 16.2 7.8\"/></svg>";
    pub const CLOUD_DOWNLOAD: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M8 17l4 4 4-4\"/><line x1=\"12\" y1=\"12\" x2=\"12\" y2=\"21\"/><path d=\"M20.39 18.39A5 5 0 0 0 18 9h-1.26A8 8 0 1 0 3 16.3\"/></svg>";
    pub const WAVEFORM: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\"><line x1=\"4\" y1=\"10\" x2=\"4\" y2=\"14\"/><line x1=\"8\" y1=\"6\" x2=\"8\" y2=\"18\"/><line x1=\"12\" y1=\"3\" x2=\"12\" y2=\"21\"/><line x1=\"16\" y1=\"7\" x2=\"16\" y2=\"17\"/><line x1=\"20\" y1=\"10\" x2=\"20\" y2=\"14\"/></svg>";
    pub const MONITOR: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"2\" y=\"3\" width=\"20\" height=\"14\" rx=\"2\"/><line x1=\"8\" y1=\"21\" x2=\"16\" y2=\"21\"/><line x1=\"12\" y1=\"17\" x2=\"12\" y2=\"21\"/></svg>";
    pub const MIC: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"9\" y=\"2\" width=\"6\" height=\"11\" rx=\"3\"/><path d=\"M19 10v2a7 7 0 0 1-14 0v-2\"/><line x1=\"12\" y1=\"19\" x2=\"12\" y2=\"22\"/><line x1=\"8\" y1=\"22\" x2=\"16\" y2=\"22\"/></svg>";
    pub const PLUS_CIRCLE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"9\"/><line x1=\"12\" y1=\"8\" x2=\"12\" y2=\"16\"/><line x1=\"8\" y1=\"12\" x2=\"16\" y2=\"12\"/></svg>";
    pub const TRASH: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><polyline points=\"3 6 5 6 21 6\"/><path d=\"M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6\"/><path d=\"M10 11v6\"/><path d=\"M14 11v6\"/><path d=\"M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2\"/></svg>";
    pub const MOON: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z\"/></svg>";
    pub const USER_OUTLINE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2\"/><circle cx=\"12\" cy=\"7\" r=\"4\"/></svg>";
    pub const UPLOAD: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4\"/><polyline points=\"17 8 12 3 7 8\"/><line x1=\"12\" y1=\"3\" x2=\"12\" y2=\"15\"/></svg>";
    pub const CROWN: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M2 18h20l-2-11-5 4-3-6-3 6-5-4-2 11z\"/></svg>";
    pub const HOURGLASS: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M5 2h14\"/><path d=\"M5 22h14\"/><path d=\"M6 2v4a6 6 0 0 0 6 6 6 6 0 0 0 6-6V2\"/><path d=\"M6 22v-4a6 6 0 0 1 6-6 6 6 0 0 1 6 6v4\"/></svg>";
    pub const INBOX: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><polyline points=\"22 12 16 12 14 15 10 15 8 12 2 12\"/><path d=\"M5.45 5.11L2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z\"/></svg>";
    pub const CUBE_3D: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z\"/><polyline points=\"3.27 6.96 12 12.01 20.73 6.96\"/><line x1=\"12\" y1=\"22.08\" x2=\"12\" y2=\"12\"/></svg>";
    pub const SQUARE_OUTLINE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"4\" y=\"4\" width=\"16\" height=\"16\" rx=\"3\"/></svg>";
    pub const FRAME_OUTLINE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"3\" y=\"3\" width=\"18\" height=\"18\" rx=\"3\"/><rect x=\"7\" y=\"7\" width=\"10\" height=\"10\" rx=\"1.5\"/></svg>";
    pub const PLAY_CIRCLE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"9\"/><polygon points=\"10 8.5 16 12 10 15.5 10 8.5\" fill=\"currentColor\" stroke=\"none\"/></svg>";
    pub const LAYERS_CARD: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"4\" y=\"4\" width=\"13\" height=\"13\" rx=\"2.5\"/><path d=\"M9 20h9a2 2 0 0 0 2-2V9\"/></svg>";
    pub const TYPE_AA: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M4 18L9 6l5 12\"/><line x1=\"6\" y1=\"14\" x2=\"12\" y2=\"14\"/><path d=\"M16 14a2.5 2.5 0 1 1 5 0v4\"/><path d=\"M21 15.5h-3a1.5 1.5 0 0 0 0 3h3\"/></svg>";
    pub const HEADER_BAR: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"3\" y=\"4\" width=\"18\" height=\"16\" rx=\"2.5\"/><line x1=\"3\" y1=\"9\" x2=\"21\" y2=\"9\"/></svg>";
    pub const NETWORK_NODES: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"5\" r=\"2.5\"/><circle cx=\"6\" cy=\"18\" r=\"2.5\"/><circle cx=\"18\" cy=\"18\" r=\"2.5\"/><line x1=\"10.8\" y1=\"7.2\" x2=\"7.2\" y2=\"15.8\"/><line x1=\"13.2\" y1=\"7.2\" x2=\"16.8\" y2=\"15.8\"/></svg>";
    pub const SPARKLES: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3z\"/><path d=\"M19 16l.8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8L19 16z\"/></svg>";
    pub const FOLDER_PLUS: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z\"/><line x1=\"12\" y1=\"11\" x2=\"12\" y2=\"17\"/><line x1=\"9\" y1=\"14\" x2=\"15\" y2=\"14\"/></svg>";
    pub const FILTER_FUNNEL: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><polygon points=\"22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3\"/></svg>";
    pub const EXPAND_PREVIEW: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><rect x=\"3\" y=\"4\" width=\"18\" height=\"16\" rx=\"2.5\"/><polyline points=\"15 8 18 8 18 11\"/><polyline points=\"9 16 6 16 6 13\"/></svg>";
    pub const MUSIC_NOTE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M9 18V5l12-2v13\"/><circle cx=\"6\" cy=\"18\" r=\"3\"/><circle cx=\"18\" cy=\"16\" r=\"3\"/></svg>";
    pub const SEQUENTIAL_ARROW: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.9\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><line x1=\"4\" y1=\"12\" x2=\"19\" y2=\"12\"/><polyline points=\"14 7 19 12 14 17\"/></svg>";
    pub const BELL_OUTLINE: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9\"/><path d=\"M13.73 21a2 2 0 0 1-3.46 0\"/></svg>";
    pub const SUN: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><circle cx=\"12\" cy=\"12\" r=\"4\"/><line x1=\"12\" y1=\"2\" x2=\"12\" y2=\"4\"/><line x1=\"12\" y1=\"20\" x2=\"12\" y2=\"22\"/><line x1=\"4.93\" y1=\"4.93\" x2=\"6.34\" y2=\"6.34\"/><line x1=\"17.66\" y1=\"17.66\" x2=\"19.07\" y2=\"19.07\"/><line x1=\"2\" y1=\"12\" x2=\"4\" y2=\"12\"/><line x1=\"20\" y1=\"12\" x2=\"22\" y2=\"12\"/><line x1=\"6.34\" y1=\"17.66\" x2=\"4.93\" y2=\"19.07\"/><line x1=\"19.07\" y1=\"4.93\" x2=\"17.66\" y2=\"6.34\"/></svg>";
}

/// Renders a crisp vector SVG icon from [`ui_svgs`] at `size` tinted with `color`.
pub fn ui_svg_icon(bytes: &'static [u8], size: Pixels, color: impl Into<Hsla>) -> AnyElement {
    svg()
        .data(bytes)
        .size(size)
        .flex_shrink_0()
        .text_color(color.into())
        .into_any_element()
}

/// Uses the packaged PrimeIcons font from Electron for settings and its legacy controls.
pub fn prime_icon(name: &str, size: Pixels, color: impl Into<Hsla>) -> AnyElement {
    div()
        .size(size)
        .flex_shrink_0()
        .font_family("primeicons")
        .font_weight(FontWeight::NORMAL)
        .text_size(size)
        .line_height(size)
        .text_color(color.into())
        .child(
            crate::icons_prime_data::codepoint(name)
                .map(|c| c.to_string())
                .unwrap_or_default(),
        )
        .into_any_element()
}

/// Native equivalent of the registry's original <i class="pi pi-*"> / "ph ph-*" node.
pub fn contribution_icon(classes:&str, size:Pixels, color:Hsla)->AnyElement {
    let words=||classes.split_ascii_whitespace();
    if words().any(|w| w=="pi") && let Some(key)=words().find_map(|w|w.strip_prefix("pi-")) { return prime_icon(key,size,color); }
    static REGULAR:std::sync::LazyLock<std::collections::HashMap<&'static str,&'static str>>=std::sync::LazyLock::new(||
        include_str!("icons_phosphor_classes.tsv").lines().filter_map(|line|line.split_once('\t')).collect());
    let family=if words().any(|w|w=="ph-fill"){"Phosphor-Fill"}else if words().any(|w|w=="ph-bold"){"Phosphor-Bold"}else{"Phosphor"};
    let glyph=words().filter(|w|!matches!(*w,"ph-fill"|"ph-bold")).find_map(|w|w.strip_prefix("ph-").and_then(|key|REGULAR.get(key))).copied().unwrap_or("");
    div().size(size).text_size(size).line_height(size).font_family(family).font_weight(FontWeight::NORMAL).text_color(color).child(glyph).into_any_element()
}

/// Returns the static UTF-8 `<svg viewBox="0 0 1024 1024" ...>` bytes for `glyph` and `family`.
pub fn phosphor_glyph_svg(glyph: &str, family: ThemeIconFamily) -> Option<&'static [u8]> {
    icons_data::phosphor_glyph_svg_bytes(glyph, family)
        .or_else(|| icons_home_data::glyph(glyph, family))
}

/// Returns the built-in static `<svg>` bytes for any canonical [`ThemeIconSlot`] and [`ThemeIconFamily`].
pub fn theme_icon_svg(slot: ThemeIconSlot, family: ThemeIconFamily) -> &'static [u8] {
    match slot {
        ThemeIconSlot::PlaybackPlay | ThemeIconSlot::LibraryPlay => return SVG_PLAY_SOLID,
        ThemeIconSlot::PlaybackPause => return SVG_PAUSE_SOLID,
        ThemeIconSlot::PlaybackNext => return SVG_NEXT_SOLID,
        ThemeIconSlot::PlaybackPrevious => return SVG_PREV_SOLID,
        ThemeIconSlot::PlaybackEqualizer => return SVG_HIFI_SLIDERS,
        ThemeIconSlot::PlaybackMiniPlayer => return SVG_MINI_PLAYER,
        ThemeIconSlot::PlaybackQueue => return SVG_QUEUE_LIST,
        _ => {}
    }
    let resolved_family = match slot {
        ThemeIconSlot::PlaybackFavoriteActive => ThemeIconFamily::Filled,
        _ => family,
    };
    let glyph = slot.info().phosphor_glyph;
    icons_data::phosphor_glyph_svg_bytes(glyph, resolved_family).unwrap_or_else(|| {
        // Fallback safety net: every registry glyph exists in all 3 weights, verified by unit tests.
        let first = THEME_ICON_SLOT_REGISTRY[0].phosphor_glyph;
        icons_data::phosphor_glyph_svg_bytes(first, resolved_family).unwrap_or(b"<svg/>")
    })
}

/// Decodes a `data:image/...` URI into an image format and raw payload bytes.
pub fn decode_data_uri_asset(uri: &str) -> Option<(ImageFormat, Vec<u8>)> {
    let trimmed = uri.trim();
    let rest = trimmed.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let lower_meta = meta.to_ascii_lowercase();
    let is_base64 = lower_meta.split(';').any(|part| part.trim() == "base64");
    let mime = lower_meta
        .split(';')
        .next()
        .map(str::trim)
        .unwrap_or_default();

    let format = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        "image/svg+xml" => ImageFormat::Svg,
        "image/bmp" => ImageFormat::Bmp,
        "image/x-icon" | "image/vnd.microsoft.icon" => ImageFormat::Ico,
        _ => return None,
    };

    let bytes = if is_base64 {
        let cleaned: String = payload
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .ok()?
    } else if format == ImageFormat::Svg {
        percent_decode_bytes(payload)
    } else {
        return None;
    };

    Some((format, bytes))
}

// Embedded artwork is immutable. Reuse the encoded image before GPUI's pixel
// cache, otherwise each rendition decodes base64 and builds an image ID again.
#[derive(Default)]
struct EmbeddedImages {
    recent: std::collections::VecDeque<(Box<str>, Arc<Image>)>,
    bytes: usize,
}

impl EmbeddedImages {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    const MAX_ENTRIES: usize = 32;

    fn resolve(&mut self, uri: &str) -> Option<Arc<Image>> {
        if let Some(i) = self.recent.iter().position(|(key, _)| &**key == uri) {
            let entry = self.recent.remove(i).unwrap();
            let image = entry.1.clone();
            self.recent.push_front(entry);
            return Some(image);
        }
        let (format, bytes) = decode_data_uri_asset(uri)?;
        let cost = uri.len() + bytes.capacity();
        let image = Arc::new(Image::from_bytes(format, bytes));
        if cost <= Self::MAX_BYTES {
            while self.recent.len() >= Self::MAX_ENTRIES || self.bytes + cost > Self::MAX_BYTES {
                let (old_uri, old) = self.recent.pop_back().unwrap();
                self.bytes -= old_uri.len() + old.bytes.capacity();
            }
            self.recent.push_front((uri.into(), image.clone()));
            self.bytes += cost;
        }
        Some(image)
    }
}

thread_local! {
    static EMBEDDED: std::cell::RefCell<EmbeddedImages> = Default::default();
}

/// Converts a URL, filesystem path, or `data:` URI into a GPUI [`ImageSource`].
pub fn resolve_image_source(url_or_path: &str) -> ImageSource {
    let trimmed = url_or_path.trim();
    if trimmed.starts_with("data:")
        && let Some(image) = EMBEDDED.with_borrow_mut(|cache| cache.resolve(trimmed))
    {
        return ImageSource::Image(image);
    }
    if let Some(file_rest) = trimmed.strip_prefix("file://") {
        let decoded = percent_decode_bytes(file_rest);
        let decoded_str = String::from_utf8_lossy(&decoded);
        let local_path = if let Some(after_slash) = decoded_str.strip_prefix('/') {
            if after_slash.as_bytes().get(1).is_some_and(|&b| b == b':') {
                after_slash.to_string()
            } else {
                decoded_str.into_owned()
            }
        } else {
            format!("\\\\{}", decoded_str.replace('/', "\\"))
        };
        return ImageSource::Resource(Resource::Path(Arc::from(std::path::PathBuf::from(
            local_path,
        ))));
    }
    if trimmed.contains("://") {
        return ImageSource::Resource(Resource::Uri(SharedUri::from(trimmed.to_string())));
    }
    ImageSource::Resource(Resource::Path(Arc::from(std::path::PathBuf::from(trimmed))))
}

/// Crisp vector icon component driven by [`ThemeIconSlot`], supporting `outline`, `rounded`,
/// `filled`, and custom theme icon image overrides with Phosphor fallback.
#[derive(IntoElement)]
pub struct ThemeIcon {
    slot: ThemeIconSlot,
    family: Option<ThemeIconFamily>,
    size: Pixels,
    glyph_size: Option<Pixels>,
    color: Option<Hsla>,
    custom_url: Option<String>,
    asset_base_url: Option<String>,
    default_only: bool,
    opacity: f32,
}

impl ThemeIcon {
    /// Creates an icon element for `slot`, inheriting family and text color from [`ActiveThemeState`].
    pub fn new(slot: ThemeIconSlot) -> Self {
        Self {
            slot,
            family: None,
            size: px(16.0),
            glyph_size: None,
            color: None,
            custom_url: None,
            asset_base_url: None,
            default_only: false,
            opacity: 1.0,
        }
    }

    /// Overrides the Phosphor weight (`outline` / `rounded` / `filled`).
    pub fn family(mut self, family: ThemeIconFamily) -> Self {
        self.family = Some(family);
        self
    }

    /// Optionally overrides the Phosphor weight.
    pub fn family_opt(mut self, family: Option<ThemeIconFamily>) -> Self {
        self.family = family;
        self
    }

    /// Sets both width and height in logical pixels (defaults to `16px`).
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    /// Keep the image slot's size while using a smaller built-in glyph.
    pub fn glyph_size(mut self, size: Pixels) -> Self {
        self.glyph_size = Some(size);
        self
    }

    /// Sets an explicit foreground tint for vector glyphs.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Provides an explicit custom URL (`theme-asset://`, `data:`, or file/HTTP URI).
    pub fn custom_url(mut self, url: impl Into<Option<String>>) -> Self {
        self.custom_url = url.into();
        self
    }

    /// Sets the asset base URL used when looking up profile `icon_bindings` from [`ActiveThemeState`].
    pub fn asset_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.asset_base_url = Some(base_url.into());
        self
    }

    /// When `true`, ignores custom icon overrides and always renders the built-in Phosphor vector glyph.
    pub fn default_only(mut self, default_only: bool) -> Self {
        self.default_only = default_only;
        self
    }

    /// Multiplies icon opacity (`0.0..=1.0`).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    fn render_vector(
        slot: ThemeIconSlot,
        family: ThemeIconFamily,
        size: Pixels,
        color: Hsla,
    ) -> AnyElement {
        let bytes = theme_icon_svg(slot, family);
        svg()
            .data(bytes)
            .size(size)
            .flex_shrink_0()
            .text_color(color)
            .into_any_element()
    }
}

impl RenderOnce for ThemeIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveThemeState::for_window(window, cx);
        let family = self
            .family
            .or_else(|| theme.map(ActiveThemeState::icon_family))
            .unwrap_or_default();
        let tint = self
            .color
            .or_else(|| theme.map(|t| t.palette.fg))
            .unwrap_or_else(Hsla::white)
            .opacity(self.opacity);
        let glyph_size = self.glyph_size.unwrap_or(self.size);

        let custom = if self.default_only {
            None
        } else {
            self.custom_url.clone().or_else(|| {
                let base = self.asset_base_url.as_deref().unwrap_or("");
                theme.and_then(|t| t.custom_icon_url(self.slot, base))
            })
        };

        if let Some(url) = custom {
            if let Some((ImageFormat::Svg, bytes)) = decode_data_uri_asset(&url) {
                return svg()
                    .data(&bytes)
                    .size(self.size)
                    .flex_shrink_0()
                    .text_color(tint)
                    .into_any_element();
            }

            let slot = self.slot;
            let size = self.size;
            return div()
                .size(size)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(resolve_image_source(&url))
                        .size(size)
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(move || Self::render_vector(slot, family, glyph_size, tint)),
                )
                .into_any_element();
        }

        let glyph = Self::render_vector(self.slot, family, glyph_size, tint);
        if glyph_size == self.size {
            glyph
        } else {
            div().size(self.size).flex_shrink_0().flex().items_center().justify_center()
                .child(glyph).into_any_element()
        }
    }
}

/// Boxed `词` Desktop Lyrics toggle indicator matching `PlayerBar.css` (`.desktop-lyrics-icon`).
#[derive(IntoElement)]
pub struct DesktopLyricsBadge {
    size: Pixels,
    active: bool,
    color: Option<Hsla>,
}

impl DesktopLyricsBadge {
    pub fn new(active: bool) -> Self {
        Self {
            size: px(18.0),
            active,
            color: None,
        }
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
        self
    }

    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }
}

impl RenderOnce for DesktopLyricsBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = crate::ActiveLocaleState::current(cx);
        let theme = ActiveThemeState::try_global(cx);
        let default_fg = theme.map(|t| t.palette.fg).unwrap_or_else(Hsla::white);
        let accent = theme
            .map(|t| t.palette.primary)
            .unwrap_or_else(|| hsla_from_rgb_u8(59, 130, 246, 1.0));
        let fg = self
            .color
            .unwrap_or(if self.active { accent } else { default_fg });

        div()
            .size(self.size)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.5))
            .border_1()
            .border_color(if self.active { fg } else { fg.opacity(0.7) })
            .bg(if self.active {
                fg.opacity(0.14)
            } else {
                Hsla::transparent_black()
            })
            .text_size(px(if locale.is_en() { 10.0 } else { 11.0 }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .child(crate::l(locale, "词", "Ly"))
    }
}

/// Queue transport indicator. The three bars share one clock and never change the row layout.
#[derive(IntoElement, Clone)]
pub struct PlayingBarsIndicator {
    paused: bool,
    stops: Option<[Hsla; 2]>,
    full_motion: bool,
    system_reduced: bool,
}

impl PlayingBarsIndicator {
    pub fn new(paused: bool) -> Self {
        Self { paused, stops: None, full_motion: true, system_reduced: false }
    }
    pub fn color(self, color: impl Into<Hsla>) -> Self {
        let c = color.into();
        self.gradient(c, c)
    }
    pub fn gradient(mut self, top: Hsla, bottom: Hsla) -> Self {
        self.stops = Some([top,bottom]);
        self
    }
    pub fn motion(mut self, full: bool, system_reduced: bool) -> Self {
        self.full_motion=full;self.system_reduced=system_reduced;self
    }
}

fn queue_bar_scales(seconds:f32) -> [f32;3] {
    let ease=crate::CubicBezier { x1:0.42, y1:0., x2:0.58, y2:1. };
    [0.62,0.,0.30].map(|lead| {
        let p=((seconds+lead)/1.05).rem_euclid(1.);
        0.3+0.7*ease.sample(1.-(2.*p-1.).abs())
    })
}

impl RenderOnce for PlayingBarsIndicator {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use std::{cell::Cell,time::Instant};
        let stops=self.stops.unwrap_or_else(|| {
            let c=ActiveThemeState::try_global(cx).map(|t|t.palette.primary)
                .unwrap_or_else(||hsla_from_rgb_u8(59,130,246,1.)); [c,c]
        });
        let fill=gpui::linear_gradient(180., gpui::linear_color_stop(stops[0],0.), gpui::linear_color_stop(stops[1],1.));
        let epoch = window.use_keyed_state("queue-bars-clock",cx,|_,_|Cell::<Option<Instant>>::new(None));
        gpui::canvas(|_,_,_| (),move |bounds,_,w,cx| {
            let clock=epoch.read(cx);
            let scales=if self.paused || self.system_reduced || !self.full_motion {
                clock.set(None);
                [if self.paused {0.32} else if self.system_reduced {0.55} else {1.};3]
            } else {
                let now=Instant::now();
                let start=clock.get().unwrap_or(now); clock.set(Some(start));
                if w.is_visible() && w.is_window_active() && w.content_mask().bounds.intersects(&bounds) { w.request_animation_frame(); }
                queue_bar_scales(now.duration_since(start).as_secs_f32())
            };
            let rects=scales.into_iter().enumerate().map(|(i,scale)| {
                let h=px(14.*scale);
                gpui::Bounds::new(gpui::point(bounds.left()+px(i as f32*5.5),bounds.bottom()-h),gpui::size(px(3.),h))
            });
            if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
                crate::audit::record("queue-playing-bars".into(),rects.clone().collect(),cx);
            }
            for rect in rects {
                let mut q=gpui::fill(rect,fill); q.corner_radii=px(1.5).into(); w.paint_quad(q);
            }
        }).w(px(14.)).h(px(14.))
    }
}

#[cfg(test)]
mod embedded_image_tests {
    use super::*;

    #[test]
    fn reuses_the_same_payload_without_confusing_formats_or_content() {
        let image = |uri| match resolve_image_source(uri) {
            ImageSource::Image(image) => image,
            _ => panic!("expected embedded image"),
        };
        let a = image("data:image/png;base64,YQ==");
        assert!(Arc::ptr_eq(&a, &image(" data:image/png;base64,YQ== ")));
        assert_eq!(image("data:image/png;base64,Yg==").bytes, b"b");
        assert_eq!(image("data:image/jpeg;base64,YQ==").format, ImageFormat::Jpeg);
        assert!(matches!(resolve_image_source("data:image/png;base64,?"), ImageSource::Resource(_)));
    }

    #[test]
    fn evicts_cold_entries_and_bypasses_oversized_images() {
        let mut cache = EmbeddedImages::default();
        let entry = |n| format!("data:image/svg+xml,%3Csvg%3E{n}%3C/svg%3E");
        let first = cache.resolve(&entry(0)).unwrap();
        let second = cache.resolve(&entry(1)).unwrap();
        for i in 2..EmbeddedImages::MAX_ENTRIES {
            cache.resolve(&entry(i)).unwrap();
        }
        cache.resolve(&entry(0)).unwrap();
        cache.resolve(&entry(99)).unwrap();
        assert!(Arc::ptr_eq(&first, &cache.resolve(&entry(0)).unwrap()));
        assert!(!Arc::ptr_eq(&second, &cache.resolve(&entry(1)).unwrap()));
        let long = " ".repeat(EmbeddedImages::MAX_BYTES / 4);
        for i in 0..3 {
            cache.resolve(&format!("data:image/svg+xml,<svg>{long}{i}</svg>")).unwrap();
        }
        assert_eq!(cache.recent.len(), 1);
        let retained = cache.bytes;
        assert!(cache.resolve(&format!("data:image/svg+xml,<svg>{long}{long}</svg>")).is_some());
        assert_eq!(cache.bytes, retained);
    }
}

#[cfg(test)]
mod queue_bar_motion_tests {
    use super::queue_bar_scales;
    #[test]
    fn source_phases_share_a_period_but_do_not_pulse_in_unison() {
        let a=queue_bar_scales(0.);
        assert!((a[1]-0.3).abs()<1e-6 && (queue_bar_scales(0.525)[1]-1.).abs()<1e-6);
        assert!(a[0]>a[2] && a[2]>a[1]);
        for (a,b) in a.into_iter().zip(queue_bar_scales(1.05)) { assert!((a-b).abs()<0.00001); }
    }
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
