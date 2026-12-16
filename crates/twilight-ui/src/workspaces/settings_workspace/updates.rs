#[path = "about_dialogs.rs"]
mod about_dialogs;
#[path = "update_button.rs"]
mod update_button;
#[path = "about_support.rs"]
mod about_support;
use update_button::{UpdateButton, UpdatePreferenceRow};
use super::super::WorkspacePalette;
use super::SettingsPageView;
use super::helpers::SectionColors;
use super::types::*;
use crate::audit;
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrSelect, BohrSwitch, BohrSwitchSize,
    SelectOption,
};
use crate::icons::{prime_icon, ui_svg_icon, ui_svgs};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, FontWeight, Hsla, Image, ImageFormat, ImageSource, InteractiveElement as _,
    IntoElement, MouseButton, ObjectFit, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, StyledImage as _, Window, anchored, deferred, div,
    img, px, rgb, rgba,
};
use std::sync::Arc;
use std::rc::Rc;
use std::cell::Cell;
use std::time::Instant;

// The shipped PrimeIcons spinner glyph, kept as vector ink for rotation.
const UPDATE_SPINNER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><path transform="translate(0 960) scale(1 -1)" fill="white" d="M512-63.985c-282.573 0.249-511.548 229.377-511.548 511.985 0 282.761 229.224 511.985 511.985 511.985 136.039 0 259.684-53.057 351.374-139.607l-0.248 0.232c7.709-7.718 12.478-18.378 12.478-30.15s-4.768-22.431-12.478-30.151v0c-7.654-7.849-18.334-12.718-30.15-12.718s-22.495 4.869-30.142 12.709l-0.008 0.009c-76.159 71.371-178.876 115.207-291.832 115.207-235.949 0-427.224-191.274-427.224-427.224s191.274-427.224 427.224-427.224c235.845 0 427.056 191.106 427.224 426.913v0.016c0 23.563 19.102 42.665 42.665 42.665s42.665-19.102 42.665-42.665v0c0-282.761-229.224-511.985-511.985-511.985v0z"/></svg>"#;

fn update_spinner(busy: bool, tier: u32, ink: Hsla, w: &mut Window, cx: &mut App) -> gpui::AnyElement {
    let clock = w.use_keyed_state("app-update-spinner-clock",cx,|_,_|None::<Instant>);
    let period = if tier == 120 {4.} else {2.};
    let turn = clock.update(cx,|start,_| {
        if !busy { *start=None; return 0.; }
        let start=start.get_or_insert_with(Instant::now);
        if tier == 0 {0.} else { (start.elapsed().as_secs_f32()/period).fract() }
    });
    if busy && tier != 0 && w.is_visible() {w.request_animation_frame();}
    if cx.try_global::<audit::NativeUiAudit>().is_some() {
        cx.global_mut::<audit::NativeUiAudit>().values.insert("app-update-spinner".into(),serde_json::json!({"busy":busy,"turn":turn,"period":period,"tier":tier}).to_string());
    }
    gpui::svg().data(UPDATE_SPINNER).size(px(18.)).text_color(ink)
        .with_transformation(gpui::Transformation::rotate(gpui::radians(turn*std::f32::consts::TAU))).into_any_element()
}

const APP_ICON_PNG: &[u8] = include_bytes!("../../../../../resources/icon.png");
const ALIPAY_QR_JPG: &[u8] = include_bytes!("../../../../../resources/sponsor/alipay.jpg");
const WECHAT_QR_PNG: &[u8] = include_bytes!("../../../../../resources/sponsor/wechat.png");
const QQ_GROUP_QR_JPG: &[u8] = include_bytes!("../../../../../resources/qq-group-qrcode.jpg");

pub const AFDIAN_URL: &str = "https://ifdian.net/a/pxasen";
pub const GITHUB_URL: &str = "https://github.com/Px-asen/Twilight_Echo";
pub const RELEASES_URL: &str = "https://github.com/Px-asen/Twilight_Echo/releases";
pub const HOMEPAGE_URL: &str = "https://twilightecho.com";
pub const QQ_GROUP_NUMBER: &str = "1093775290";

pub const SPONSORS: &[(&str, &str)] = &[
    ("anbaichi", "AnBaichi"),
    ("meng-hui-fan-hua", "梦回繁华"),
    (
        "when-we-talk-about-question-mark",
        "我们谈论问号时到底在谈论什么",
    ),
    ("noro", "Noro"),
    ("celestique", "Celestique"),
    ("afdian-user-b3f86", "爱发电用户_b3f86"),
    ("jiang-feng-jiang1021", "江枫Jiang1021"),
    ("your-rain", "YourRain"),
    ("afdian-user-fa664", "剑锋"),
    ("yunshan", "云杉"),
    ("yu", "羽"),
    ("mumu-hina", "MuMuHina"),
    ("yjo", "YJO"),
    ("basement-little-evil-cow", "地下室的小邪牛本人"),
    ("afdian-user-3adb7", "爱发电用户_3adb7"),
    ("kobe-kotori", "神戶小鳥"),
    ("yuediao-xiaogui", "月调的小桂"),
    ("lengying-zz", "冷莺zz"),
    (
        "supernova-burning-little-asteroid-belt",
        "超新星燃烧小小行星带",
    ),
    ("lotywe", "lotywe"),
    ("wan-zhong-kong-zou", "晚钟空奏"),
    ("hehe-htpo", "呵呵htpo"),
    ("yang-chun-zui-you-yu-zhi-ren", "阳春最忧郁之人"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdatesModalKind {
    Sponsor,
    SponsorList,
    QqGroup,
}

#[derive(Default)]
struct UpdatesUiState {
    modal: Option<UpdatesModalKind>,
    opener: Option<gpui::FocusHandle>,
    local_notes_open: bool,
    local_channel_menu: bool,
    local_interval_menu: bool,
}

impl UpdatesUiState {
    fn open(&mut self, modal:UpdatesModalKind, window:&Window,cx:&App) {
        self.opener=window.focused(cx);
        self.modal=Some(modal);
    }
    fn dismiss(&mut self,window:&mut Window,cx:&mut App) {
        self.modal=None;
        if let Some(opener)=self.opener.take(){window.focus(&opener,cx);}
    }
}

fn format_bytes(value: u64) -> String {
    if value == 0 {
        return "—".into();
    }
    if value < 1024 * 1024 {
        format!("{:.1} KB", value as f64 / 1024.0)
    } else {
        format!("{:.1} MB", value as f64 / (1024.0 * 1024.0))
    }
}

fn format_epoch_ms(ms: i64) -> String {
    (ms > 0).then(|| chrono::DateTime::from_timestamp_millis(ms)).flatten()
        .map(|t| t.with_timezone(&chrono::Local).format("%Y/%-m/%-d %H:%M:%S").to_string())
        .unwrap_or_else(|| "—".into())
}

fn format_release_date(value: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|t| format_epoch_ms(t.timestamp_millis()))
        .unwrap_or_else(|_| "—".into())
}

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn update_status_title(u: &UpdatesSettingsModel, locale: crate::UiLocale) -> String {
    if u.checking {
        return crate::l(locale, "正在检查更新…", "Checking for updates…").into();
    }
    if !u.action_error.is_empty() {
        return crate::l(locale, "更新操作未完成", "Update Action Incomplete").into();
    }
    match u.progress_phase.as_str() {
        "resolving" => return crate::l(locale, "正在准备下载…", "Preparing download…").into(),
        "downloading" => return crate::l(locale, "正在下载更新…", "Downloading update…").into(),
        "retrying" => return crate::l(locale, "正在重试下载…", "Retrying download…").into(),
        "cancelling" => return crate::l(locale, "正在取消下载…", "Cancelling download…").into(),
        "verifying" => return crate::l(locale, "正在校验更新包…", "Verifying update package…").into(),
        "installing" => return crate::l(locale, "正在准备安装…", "Preparing installation…").into(),
        "paused" => return crate::l(locale, "下载已暂停，可继续下载", "Download paused — ready to resume").into(),
        "cancelled" => return crate::l(locale, "下载已暂停，可继续下载", "Download paused — ready to resume").into(),
        "error" => return crate::l(locale, "更新未完成", "Update Incomplete").into(),
        _ => {}
    }
    if !u.ready_version.is_empty() {
        return if locale.is_en() {
            format!("Update v{} ready to install", u.ready_version)
        } else {
            format!("v{} 更新包已就绪", u.ready_version)
        };
    }
    if !u.check_error.is_empty() {
        return crate::l(locale, "检查更新未完成", "Update Check Failed").into();
    }
    if u.has_update && !u.latest_version.is_empty() {
        return if locale.is_en() {
            format!("New version v{} available", u.latest_version)
        } else {
            format!("发现新版本 v{}", u.latest_version)
        };
    }
    if u.has_check {
        return crate::l(locale, "当前已是最新版本", "You're up to date").into();
    }
    crate::l(locale, "软件更新", "Software Updates").into()
}

fn embedded_image(
    key: &'static str,
    format: ImageFormat,
    bytes: &'static [u8],
    window: &mut Window,
    cx: &mut App,
) -> ImageSource {
    let entity = window.use_keyed_state(key, cx, |_, _| {
        Arc::new(Image::from_bytes(format, bytes.to_vec()))
    });
    ImageSource::Image(entity.read(cx).clone())
}

impl SettingsPageView {
    pub(super) fn render_updates(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model;
        let u = &m.updates;
        let dark = sc.dark;
        let ink = if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) };
        let muted = if dark { rgb(0x9b9b9b) } else { rgb(0x64748b) };
        let card_bg = if dark { rgb(0x181818) } else { rgb(0xffffff) };
        let panel_bg = if dark {
            rgba(0xffffff05)
        } else {
            rgba(0x0f172a04)
        };
        let border_c =
            Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.1);
        let border_width = px(window.scale_factor().floor() / window.scale_factor());
        let theme = crate::ActiveThemeState::for_window(window, cx);
        let color = |key: &str, fallback: Hsla| theme
            .and_then(|t| t.runtime.css_variables.get(key))
            .and_then(|s| crate::parse_css_color(s)).unwrap_or(fallback);
        let primary_light = color("--te-primary-300", pal.primary);
        let success_ink = color("--te-success-soft-fg", rgb(0x5ee3b4).into());
        let success_bg = color("--te-success-soft-bg", rgb(0x14b881).opacity(0.15).into());
        let search_bg = color("--te-settings-search-bg", if dark { rgb(0x282827) } else { rgb(0xeef0f3) }.into());
        let control_shadow = vec![gpui::BoxShadow {
            color: Hsla::from(rgb(0)).opacity(if dark { 0.22 } else { 0.06 }),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(0.),
            inset: false,
        }];

        let ui_state = window.use_keyed_state("settings-updates-ui", cx, |_, _| UpdatesUiState::default());
        let active_modal = ui_state.read(cx).modal;
        let modal_motion = window.use_keyed_state("about-dialog-motion", cx, |_, _| crate::dialog_motion::DialogTransition::default());
        let modal_id = active_modal.map(|kind| match kind {
            UpdatesModalKind::Sponsor => "about-sponsor",
            UpdatesModalKind::SponsorList => "about-list",
            UpdatesModalKind::QqGroup => "about-qq",
        });
        modal_motion.update(cx, |motion, cx| motion.update_scoped(modal_id, self.tier(), None, "about-dialog-motion", window, cx));
        let has_cb = self.actions.on_updates.is_some();
        let notes_open = if has_cb {
            u.notes_open || ui_state.read(cx).local_notes_open
        } else {
            ui_state.read(cx).local_notes_open
        };
        let channel_menu_open = if has_cb {
            u.channel_menu_open
        } else {
            ui_state.read(cx).local_channel_menu
        };
        let interval_menu_open = if has_cb {
            u.interval_menu_open
        } else {
            ui_state.read(cx).local_interval_menu
        };

        let on_upd = self.actions.on_updates.clone();
        let emit_upd = |cmd: UpdatesSettingsCommand| {
            let cb = on_upd.clone();
            move |w: &mut Window, a: &mut App| {
                if let Some(cb) = &cb {
                    cb(cmd.clone(), w, a);
                }
            }
        };

        // 1. Version Hero (`app-version` + legacy `about` anchor)
        let icon_src = embedded_image("updates-app-icon", ImageFormat::Png, APP_ICON_PNG, window, cx);
        let hero_card=self.target("about",self.target("app-version",
            div().w_full().flex().items_start().gap(px(24.)).mb(px(32.))
                .when(window.viewport_size().width<=px(900.),|d|d.items_center())
                .when(window.viewport_size().width<=px(600.),|d|d.flex_col())
                .child(div().size(px(96.)).flex_shrink_0().flex().items_center().justify_center()
                    .child(img(icon_src).size(px(88.)).rounded(px(12.)).object_fit(ObjectFit::Contain)))
                .child(div().flex().flex_col().items_start().gap(px(10.))
                    .when(window.viewport_size().width<=px(600.),|d|d.items_center())
                    .child(div().text_size(px(14.)).line_height(px(21.)).mb(px(8.)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(crate::PRODUCT_NAME))
                    .child(div().rounded_full().px(px(10.)).py(px(4.)).bg(if dark {pal.primary.opacity(0.16).to_rgb()}else{rgb(0xeef0f3)})
                        .text_color(if dark {primary_light}else{muted.into()})
                        .text_size(px(12.)).line_height(px(19.8)).font_weight(FontWeight(550.)).child(if m.app_version.is_empty(){"—".into()}else{format!("v{}", m.app_version)})))));
        // 2. AppUpdatePanel (`app-update` + `app-update-install`)
        let phase = u.progress_phase.as_str();
        let in_transfer = matches!(
            phase,
            "resolving" | "downloading" | "retrying" | "cancelling" | "verifying"
        );
        let busy = u.checking || in_transfer || phase == "installing";
        let can_cancel = matches!(
            phase,
            "resolving" | "downloading" | "retrying" | "verifying"
        );
        let can_pause = phase == "downloading";
        let can_download = u.has_update
            && u.has_checksum
            && u.check_error.is_empty()
            && !u.latest_version.is_empty()
            && u.latest_version != u.ready_version
            && !in_transfer;
        let problem = if !u.action_error.is_empty() {
            u.action_error.clone()
        } else if !u.progress_error.is_empty() {
            u.progress_error.clone()
        } else if !u.check_error.is_empty() {
            u.check_error.clone()
        } else {
            String::new()
        };
        let is_current = u.has_check && !u.has_update && problem.is_empty();
        let status_message = if !problem.is_empty() {
            problem.clone()
        } else if !u.progress_message.is_empty() && phase != "idle" {
            u.progress_message.clone()
        } else if !u.action_notice.is_empty() {
            u.action_notice.clone()
        } else if !u.has_check {
            crate::l(locale, "检查新版本，获取最新功能与修复。", "Check for new versions, features, and fixes.").into()
        } else {
            String::new()
        };
        let status_ink = if !problem.is_empty() {muted.into()} else if dark {success_ink} else {pal.primary};
        let spinner = update_spinner(busy, self.tier(), status_ink, window, cx);
        let status_icon = if busy {
            spinner
        } else if !problem.is_empty() {
            prime_icon("exclamation-circle", px(18.0), status_ink)
        } else if is_current {
            ui_svg_icon(ui_svgs::CHECK_CIRCLE, px(18.0), status_ink)
        } else {
            prime_icon("sync", px(18.0), status_ink)
        };

        let mut action_btns = div().flex().flex_wrap().items_center().gap(px(8.0));
        if can_pause {
            let act = emit_upd(UpdatesSettingsCommand::Pause);
            action_btns = action_btns.child(
                UpdateButton::new(
                    format!("{}-upd-pause", self.id),
                    crate::l(locale, "暂停下载", "Pause"),
                )
                    .accented(false)
                    .on_click(move |w, a| act(w, a)),
            );
        }
        if can_cancel {
            let act = emit_upd(UpdatesSettingsCommand::Cancel);
            action_btns = action_btns.child(
                UpdateButton::new(
                    format!("{}-upd-cancel", self.id),
                    crate::l(locale, "取消下载", "Cancel"),
                )
                    .accented(false)
                    .on_click(move |w, a| act(w, a)),
            );
        }
        if !u.ready_version.is_empty() {
            let act = emit_upd(UpdatesSettingsCommand::Install);
            action_btns = action_btns.child(
                UpdateButton::new(
                    format!("{}-upd-install", self.id),
                    crate::l(locale, "安装并退出", "Install & Quit"),
                )
                    .accented(true)
                    .disabled(busy)
                    .on_click(move |w, a| act(w, a)),
            );
        }
        if can_download {
            let act = emit_upd(UpdatesSettingsCommand::Download);
            let label = if matches!(phase, "paused" | "cancelled" | "error") {
                crate::l(locale, "重试 / 继续下载", "Retry / Resume")
            } else {
                crate::l(locale, "下载更新", "Download Update")
            };
            action_btns = action_btns.child(
                UpdateButton::new(format!("{}-upd-download", self.id), label)
                    .accented(true)
                    .disabled(busy)
                    .on_click(move |w, a| act(w, a)),
            );
        }
        {
            let act = emit_upd(UpdatesSettingsCommand::Check);
            action_btns = action_btns.child(
                UpdateButton::new(
                    format!("{}-upd-check", self.id),
                    crate::l(locale, "检查更新", "Check for Updates"),
                )
                    .accented(true)
                    .disabled(busy)
                    .on_click(move |w, a| act(w, a)),
            );
        }
        {
            let act = emit_upd(UpdatesSettingsCommand::OpenReleasePage);
            action_btns = action_btns.child(
                UpdateButton::new(
                    format!("{}-upd-release", self.id),
                    crate::l(locale, "打开发布页", "Release Page"),
                )
                    .accented(false).external(true)
                    .on_click(move |w, a| act(w, a)),
            );
        }
        if !u.ready_version.is_empty() && !u.installer_path.is_empty() {
            let act = emit_upd(UpdatesSettingsCommand::OpenInstallerFolder);
            action_btns = action_btns.child(
                UpdateButton::new(
                    format!("{}-upd-folder", self.id),
                    crate::l(locale, "打开安装包目录", "Open Installer Folder"),
                )
                    .accented(false)
                    .disabled(busy)
                    .on_click(move |w, a| act(w, a)),
            );
        }

        let mut update_card = div()
            .w_full()
            .p(px(if window.viewport_size().width<=px(640.) {16.} else {20.}))
            .rounded(px(16.0))
            .bg(card_bg)
            .border(border_width)
            .border_color(border_c)
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .w_full()
                    .pb(px(18.0))
                    .border_b_1()
                    .border_color(border_c)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .flex_1()
                            .min_w(px(220.0))
                            .child(
                                div()
                                    .size(px(40.0))
                                    .rounded(px(12.0))
                                    .bg(if !problem.is_empty() {search_bg} else if dark {success_bg} else {pal.primary.opacity(0.10)})
                                    .border_1()
                                    .border_color(if !problem.is_empty() {
                                        border_c
                                    } else if dark {
                                        rgb(0x4ade80).opacity(0.24).into()
                                    } else {
                                        pal.primary.opacity(0.12)
                                    })
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(status_icon),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ink)
                                            .child(update_status_title(u, locale)),
                                    )
                                    .when(!status_message.is_empty(), |d| d.child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(muted)
                                            .child(status_message.clone()),
                                    ))
                                    .when(u.checked_at > 0, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(muted)
                                                .child(if locale.is_en() {
                                                    format!(
                                                        "Last checked: {}",
                                                        format_epoch_ms(u.checked_at)
                                                    )
                                                } else {
                                                    format!(
                                                        "上次检查：{}",
                                                        format_epoch_ms(u.checked_at)
                                                    )
                                                }),
                                        )
                                    }),
                            ),
                    )
                    .child(self.target("app-update-install", action_btns).w_auto().flex_shrink_0()),
            );

        if matches!(
            phase,
            "downloading" | "retrying" | "cancelling" | "cancelled" | "paused" | "verifying"
        ) {
            let pct = (u.progress_percent.min(100) as f32) / 100.0;
            let mut speed_eta = String::new();
            if phase == "downloading"
                && let Some(bps) = u.bytes_per_second
                && bps > 0
            {
                speed_eta = format!("{}/s", format_bytes(bps));
                if let Some(eta) = u.remaining_seconds {
                    let eta_txt = if eta >= 60 {
                        if locale.is_en() {
                            format!("~{} min", eta.div_ceil(60))
                        } else {
                            format!("约 {} 分钟", eta.div_ceil(60))
                        }
                    } else if locale.is_en() {
                        format!("{eta} s")
                    } else {
                        format!("{eta} 秒")
                    };
                    speed_eta.push_str(&format!(" · {eta_txt}"));
                }
            }
            update_card = update_card.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(12.0))
                            .text_color(muted)
                            .child(format!(
                                "{} / {} ({}%)",
                                format_bytes(u.received_bytes),
                                format_bytes(u.total_bytes),
                                u.progress_percent
                            ))
                            .child(speed_eta),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.0))
                            .rounded_full()
                            .bg(panel_bg)
                            .border(border_width)
                            .border_color(border_c)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(pct)).bg(pal.primary)),
                    ),
            );
        }

        if !u.pending_install_version.is_empty() {
            update_card = update_card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(if locale.is_en() {
                        format!(
                            "Installer v{} was opened earlier. Upgrade not yet confirmed — restart after completing installation to confirm.",
                            u.pending_install_version
                        )
                    } else {
                        format!(
                            "上次已打开 v{} 安装程序。当前版本尚未确认升级，完成安装后重新启动即可确认。",
                            u.pending_install_version
                        )
                    }),
            );
        }
        if !u.completed_version.is_empty() {
            update_card = update_card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.success)
                    .child(if locale.is_en() {
                        format!("Updated to v{}.", u.completed_version)
                    } else {
                        format!("已确认更新至 v{}。", u.completed_version)
                    }),
            );
        }

        if !u.release_notes.is_empty() {
            let next_notes = !notes_open;
            let on_notes = on_upd.clone();
            let ui_notes = ui_state.clone();
            let toggle: Rc<dyn Fn(&mut Window,&mut App)> = Rc::new(move |w,a| {
                ui_notes.update(a,|s,_|s.local_notes_open=next_notes);
                if let Some(cb)=&on_notes {cb(UpdatesSettingsCommand::ToggleNotes(next_notes),w,a);}
                w.refresh();
            });
            let (notes_focus, space) = window.use_keyed_state("app-update-notes-keyboard",cx,|_,cx|(cx.focus_handle().tab_stop(true),Rc::new(Cell::new(false)))).read(cx).clone();
            if !notes_focus.is_focused(window) {space.set(false);}
            let (key_focus, up_focus, mouse_focus)=(notes_focus.clone(),notes_focus.clone(),notes_focus.clone());
            let (key_toggle, up_toggle, click_toggle)=(toggle.clone(),toggle.clone(),toggle);
            let key_space=space.clone();
            let focus_color=pal.primary;
            let size_hint = if u.asset_size > 0 {
                format!(" · {}", format_bytes(u.asset_size))
            } else {
                String::new()
            };
            update_card = update_card.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .on_children_prepainted(|b,_,cx|audit::record("app-update-notes-toggle".into(),b,cx))
                            .id(ElementId::Name(SharedString::from(format!(
                                "{}-upd-notes-toggle",
                                self.id
                            ))))
                            .role(gpui::Role::Button)
                            .aria_label(crate::l(locale,"更新说明","Release notes"))
                            .aria_expanded(notes_open)
                            .track_focus(&notes_focus)
                            .py(px(12.)).pr(px(32.))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .cursor_pointer()
                            .relative()
                            .on_mouse_down(MouseButton::Left,move|_,w,cx|w.focus(&mouse_focus,cx))
                            .on_click(move|e,w,cx|{if !matches!(e,gpui::ClickEvent::Keyboard(_)){click_toggle(w,cx)}})
                            .on_key_down(move|e,w,cx| {
                                if !key_focus.is_focused(w) {return;}
                                match e.keystroke.key.as_str() {
                                    "enter"=>key_toggle(w,cx),
                                    "space"=>key_space.set(true),
                                    _=>return,
                                }
                                w.prevent_default();cx.stop_propagation();
                            })
                            .on_key_up(move|e,w,cx|{
                                if e.keystroke.key=="space" && space.replace(false) && up_focus.is_focused(w) {up_toggle(w,cx);w.prevent_default();cx.stop_propagation();}
                            })
                            .when(notes_focus.is_focused(window)&&window.last_input_was_keyboard(),|d|d.child(div().absolute().inset(px(-5.)).border_2().border_color(focus_color)))
                            .child(div().absolute().right(px(10.)).top(px(15.)).child(prime_icon(if notes_open {"angle-up"}else{"angle-down"},px(14.),ink)))
                            .child(
                                div()
                                    .text_size(px(15.0)).font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .child({
                                        let ver = if u.latest_version.is_empty() {
                                            &m.app_version
                                        } else {
                                            &u.latest_version
                                        };
                                        if locale.is_en() {
                                            format!("v{ver} Release Notes{size_hint}")
                                        } else {
                                            format!("v{ver} 更新说明{size_hint}")
                                        }
                                    }),
                            ),
                    )
                    .when(notes_open, |d| {
                        d.when(!u.published_at.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!(
                                            "Published: {}",
                                            format_release_date(&u.published_at)
                                        )
                                    } else {
                                        format!(
                                            "发布时间：{}",
                                            format_release_date(&u.published_at)
                                        )
                                    }),
                            )
                        })
                        .child(
                            div()
                                .on_children_prepainted(|b,_,cx|audit::record("app-update-notes-body".into(),b,cx))
                                .max_h(px(260.0))
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-upd-notes-body",
                                    self.id
                                ))))
                                .overflow_y_scroll()
                                .text_size(px(13.0))
                                .line_height(px(22.1))
                                .text_color(ink)
                                .child(u.release_notes.clone()),
                        )
                    }),
            );
        }

        // Update preferences (autoCheck, checkIntervalHours, channel)
        let on_auto = on_upd.clone();
        let on_int_tog = on_upd.clone();
        let on_int_sel = on_upd.clone();
        let ui_int_tog = ui_state.clone();
        let ui_int_sel = ui_state.clone();
        let on_chan_tog = on_upd.clone();
        let on_chan_sel = on_upd.clone();
        let ui_chan_tog = ui_state.clone();
        let ui_chan_sel = ui_state.clone();

        let pref_row = |id: &'static str, title: &'static str,
                        desc: String,
                        right: gpui::AnyElement,
                        has_border: bool| {
            UpdatePreferenceRow { id: format!("{}-{id}", self.id), body: div()
                .w_full()
                .py(px(14.0)).px(px(16.))
                .when(has_border, |d| d.border_t_1().border_color(border_c))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(24.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .line_height(px(21.)).font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(title),
                        )
                        .child(div().text_size(px(13.)).line_height(px(22.)).text_color(muted).child(desc)),
                )
                .child(div().flex_shrink_0().child(right)) }
        };

        let interval_opts = vec![
            SelectOption::new("6", crate::l(locale, "每 6 小时", "Every 6 hours")),
            SelectOption::new("24", crate::l(locale, "每天", "Daily")),
            SelectOption::new("72", crate::l(locale, "每 3 天", "Every 3 days")),
        ];
        let channel_opts = vec![
            SelectOption::new("stable", crate::l(locale, "稳定版", "Stable")),
            SelectOption::new(
                "preview",
                crate::l(locale, "测试版（含预发布）", "Preview (Includes Pre-release)"),
            ),
        ];

        update_card = update_card.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(pref_row(
                    "upd-auto-row",
                    crate::l(locale, "自动检查更新", "Check for Updates Automatically"),
                    crate::l(
                        locale,
                        "只提醒新版本，下载和安装由你决定。",
                        "Notifies you of new versions; downloading and installing remain up to you.",
                    )
                    .into(),
                    BohrSwitch::new(format!("{}-upd-auto", self.id), u.auto_check)
                        .settings_style()
                        .size(BohrSwitchSize::Md)
                        .disabled(busy)
                        .on_toggle(move |v, w, a| {
                            if let Some(cb) = &on_auto {
                                cb(UpdatesSettingsCommand::SetAutoCheck(v), w, a);
                            }
                        })
                        .into_any_element(),
                    false,
                ))
                .child(pref_row(
                    "upd-interval-row",
                    crate::l(locale, "检查间隔", "Check Interval"),
                    if u.auto_check {
                        crate::l(
                            locale,
                            "选择自动检查的频率。",
                            "Choose how often to check automatically.",
                        )
                        .into()
                    } else {
                        crate::l(
                            locale,
                            "开启自动检查后可调整；仍可手动检查更新。",
                            "Available when auto-check is enabled; manual checks always work.",
                        )
                        .into()
                    },
                    BohrSelect::new(
                        format!("{}-upd-interval", self.id),
                        u.check_interval_hours.to_string(),
                        interval_opts,
                    )
                    .settings_style().open(interval_menu_open)
                    .disabled(busy || !u.auto_check)
                    .w(px(200.))
                    .on_toggle(move |open, w, a| {
                        ui_int_tog.update(a, |s, _| s.local_interval_menu = open);
                        if let Some(cb) = &on_int_tog {
                            cb(UpdatesSettingsCommand::IntervalMenu(open), w, a);
                        }
                        w.refresh();
                    })
                    .on_select(move |val, w, a| {
                        ui_int_sel.update(a, |s, _| s.local_interval_menu = false);
                        if let Ok(hours) = val.parse::<u32>()
                            && let Some(cb) = &on_int_sel
                        {
                            cb(UpdatesSettingsCommand::SetIntervalHours(hours), w, a);
                        }
                        w.refresh();
                    })
                    .into_any_element(),
                    true,
                ))
                .child(pref_row(
                    "upd-channel-row",
                    crate::l(locale, "更新频道", "Update Channel"),
                    crate::l(
                        locale,
                        "稳定版适合日常使用；测试版可能包含尚未稳定的功能。",
                        "Stable is recommended for daily use; Preview may include experimental features.",
                    )
                    .into(),
                    BohrSelect::new(
                        format!("{}-upd-channel", self.id),
                        if u.channel == "preview" {
                            "preview".to_string()
                        } else {
                            "stable".to_string()
                        },
                        channel_opts,
                    )
                    .settings_style().open(channel_menu_open)
                    .disabled(busy)
                    .w(px(200.))
                    .on_toggle(move |open, w, a| {
                        ui_chan_tog.update(a, |s, _| s.local_channel_menu = open);
                        if let Some(cb) = &on_chan_tog {
                            cb(UpdatesSettingsCommand::ChannelMenu(open), w, a);
                        }
                        w.refresh();
                    })
                    .on_select(move |val, w, a| {
                        ui_chan_sel.update(a, |s, _| s.local_channel_menu = false);
                        if let Some(cb) = &on_chan_sel {
                            cb(UpdatesSettingsCommand::SetChannel(val.to_string()), w, a);
                        }
                        w.refresh();
                    })
                    .into_any_element(),
                    true,
                )),
        );

        if u.has_update || !u.ready_version.is_empty() {
            let act_later = emit_upd(UpdatesSettingsCommand::DismissLater);
            let act_skip = emit_upd(UpdatesSettingsCommand::SkipVersion);
            let mut rem = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(
                    UpdateButton::new(
                        format!("{}-upd-later", self.id),
                        crate::l(locale, "明天提醒", "Remind Tomorrow"),
                    ).narrow_full_width()
                        .accented(false)
                        .disabled(busy)
                        .on_click(move |w, a| act_later(w, a)),
                )
                .child(
                    UpdateButton::new(
                        format!("{}-upd-skip", self.id),
                        crate::l(locale, "跳过此版本", "Skip This Version"),
                    ).narrow_full_width()
                        .accented(false)
                        .disabled(busy)
                        .on_click(move |w, a| act_skip(w, a)),
                );
            if !u.skipped_version.is_empty() {
                rem = rem.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(if locale.is_en() {
                            format!(
                                "Skipped v{}; run a manual check to restore reminders.",
                                u.skipped_version
                            )
                        } else {
                            format!(
                                "已跳过 v{}；手动检查可恢复提醒。",
                                u.skipped_version
                            )
                        }),
                );
            } else if u.remind_after > now_epoch_ms() {
                rem = rem.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(muted)
                        .child(if locale.is_en() {
                            format!(
                                "Next reminder no earlier than {}",
                                format_epoch_ms(u.remind_after)
                            )
                        } else {
                            format!(
                                "下次提醒不早于 {}",
                                format_epoch_ms(u.remind_after)
                            )
                        }),
                );
            }
            update_card = update_card.child(rem);
        }

        let sponsor_card = self.target("project-support", about_support::card(ui_state.clone(),ink.into(),dark,locale,window,cx));
        let links_bar = self.target("project-links", about_support::links(self,ui_state.clone(),border_c,window,cx));
        if let Some(instructions) = &u.manual_update_instructions {
            let open=emit_upd(UpdatesSettingsCommand::OpenReleasePage);
            update_card=div().w_full().px(px(16.)).py(px(16.)).flex().items_center().gap(px(16.)).rounded(px(12.)).border_1().border_color(border_c)
                .child(prime_icon("download", px(18.), pal.primary))
                .child(div().flex_1().flex().flex_col().gap(px(4.))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(crate::l(locale, "手动更新", "Manual Update")))
                    .child(div().text_size(px(13.)).text_color(muted).child(instructions.clone())))
                .child(self.target("app-update-install",BohrButton::new("updates-portable-release",crate::l(locale, "打开发布页", "Release Page")).variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Sm).on_click(move|_,w,cx|open(w,cx))).w_auto().flex_shrink_0());
        }
        pane = pane.child(div().w_full().p(px(24.)).rounded(px(20.)).bg(card_bg).border(border_width).border_color(border_c)
            .shadow(control_shadow.clone()).flex().flex_col()
            .child(hero_card)
            .child(div().w_full().flex().flex_col().gap(px(12.)).mb(px(32.)).child(self.target("app-update",update_card)).child(sponsor_card))
            .child(links_bar));

        // 5. Modals (Sponsor, SponsorList, QqGroup)
        if let Some(modal_kind) = active_modal {
            let planes = modal_motion.read(cx).planes().unwrap();
            let focus=window.use_keyed_state("about-dialog-focus",cx,|_,cx|(cx.focus_handle(),cx.focus_handle(),false));
            let (close_focus,link_focus,entered)=focus.read(cx).clone();
            if !entered {
                focus.update(cx,|s,_|s.2=true);
                let initial=close_focus.clone();
                window.on_next_frame(move|w,cx|w.focus(&initial,cx));
            }
            let dismiss_keys=ui_state.clone();
            let ui_close_bg = ui_state.clone();
            let ui_close_btn = ui_state.clone();
            let modal_body=about_dialogs::render(modal_kind,pal,ui_close_btn,close_focus.clone(),link_focus.clone(),
                emit_upd(UpdatesSettingsCommand::OpenUrl(AFDIAN_URL.into())),window,cx);
            let primary = pal.primary.to_rgb();
            let scrim_tint = crate::css_background(&format!(
                "radial-gradient(circle at 28% 12%, rgba({:.0}, {:.0}, {:.0}, 0.16), transparent 36%)",
                primary.r * 255., primary.g * 255., primary.b * 255.,
            ), window, cx);

            let vp = window.viewport_size();
            pane = pane.child(
                deferred(
                    anchored()
                        .anchor(gpui::Anchor::TopLeft)
                        .position(gpui::point(px(0.0), px(0.0)))
                        .child(planes.composite(
                            div()
                                .on_children_prepainted(|bounds,_,cx|audit::record("about-open-dialog".into(),bounds,cx))
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-upd-modal-backdrop",
                                    self.id
                                ))))
                                .role(gpui::Role::Dialog)
                                .aria_label(match modal_kind{UpdatesModalKind::Sponsor=>crate::l(locale, "赞助作者", "Sponsor Author"),UpdatesModalKind::SponsorList=>crate::l(locale, "赞助名单", "Sponsors"),UpdatesModalKind::QqGroup=>crate::l(locale, "QQ群", "QQ Group")})
                                .on_key_down(move|event,w,cx| {
                                    match event.keystroke.key.as_str() {
                                        "escape"=>dismiss_keys.update(cx,|s,cx|s.dismiss(w,cx)),
                                        "tab"=>{if modal_kind==UpdatesModalKind::Sponsor && close_focus.is_focused(w){w.focus(&link_focus,cx);}else{w.focus(&close_focus,cx);}},
                                        _=>return,
                                    }
                                    w.prevent_default();cx.stop_propagation();w.refresh();
                                })
                                .w(vp.width)
                                .h(vp.height)
                                .relative()
                                .child(planes.backdrop(div().absolute().inset_0()
                                    .child(crate::gpu_surfaces::BackdropBlur::new("about-scrim-blur", px(12.)).rounded_filter(px(0.),1.25))
                                    .child(div().absolute().inset_0().bg(rgba(0x070a12ad)))
                                    .when_some(scrim_tint, |d, tint| d.child(div().absolute().inset_0().child(tint)))))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(MouseButton::Left, move |_, w, a| {
                                    ui_close_bg.update(a, |s, cx| s.dismiss(w,cx));
                                    w.refresh();
                                })
                                .child(planes.panel(modal_body)),
                        )),
                )
                .with_priority(30),
            );
        } else if let Some(leaving) = modal_motion.read(cx).leaving() {
            let vp = window.viewport_size();
            pane = pane.child(deferred(anchored().anchor(gpui::Anchor::TopLeft)
                .position(gpui::point(px(0.), px(0.)))
                .child(div().w(vp.width).h(vp.height).relative().child(leaving)))
                .with_priority(30));
        }

        pane
    }
}
