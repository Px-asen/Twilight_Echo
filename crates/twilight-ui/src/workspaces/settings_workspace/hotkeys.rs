use super::super::WorkspacePalette;
use crate::native_style_scope::NativeStyleElement as _;
use super::SettingsPageView;
use super::helpers::SectionColors;
use super::types::*;
use crate::controls::{BohrButton, BohrButtonSize, BohrButtonVariant, BohrSwitch, BohrSwitchSize};
use crate::icons::prime_icon;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, BorrowAppContext as _, Context, ElementId, FocusHandle, IntoElement, FontWeight, Hsla, InteractiveElement as _,
    ParentElement, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Window, div,
    px, rgb, rgba,
};
use std::collections::BTreeMap;

pub(crate) const LOCAL_SHORTCUTS: &[(&str, &str, &str)] = &[
    ("closeWindow", "关闭窗口", "CommandOrControl+W"),
    ("commandPalette", "命令面板", "CommandOrControl+K"),
    ("playbackSpace", "播放 / 暂停", "Space"),
];

pub(crate) const EDITABLE_BINDINGS: &[(&str, &str)] = &[
    ("volumeUp", "增加音量"),
    ("volumeDown", "降低音量"),
    ("previous", "上一首"),
    ("next", "下一首"),
    ("playPause", "播放 / 暂停"),
    ("toggleDesktopLyrics", "桌面歌词"),
    ("toggleDesktopLyricsLock", "锁定 / 解锁桌面歌词"),
];

pub(crate) const MEDIA_KEY_SHORTCUTS: &[(&str, &str)] = &[
    ("MediaPreviousTrack", "上一首"),
    ("MediaNextTrack", "下一首"),
    ("MediaPlayPause", "播放 / 暂停"),
    ("MediaStop", "停止"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotkeyStatusTone {
    Idle,
    Ok,
    Failed,
}

struct HotkeysRecorderState {
    last_focus: Option<String>,
    conflict_binding: Option<String>,
    conflict_reason: Option<String>,
    local_details_open: bool,
    focus_handles: BTreeMap<String, FocusHandle>,
    _focus_subscriptions: Vec<Subscription>,
}

impl HotkeysRecorderState {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut focus_handles = BTreeMap::new();
        let mut subscriptions = Vec::with_capacity(2*EDITABLE_BINDINGS.len());
        for &(key, _) in EDITABLE_BINDINGS {
            let fh = cx.focus_handle().tab_stop(true);
            subscriptions.push(cx.on_focus(&fh,window,|_,window,_| window.refresh()));
            let sub = cx.on_blur(&fh,window,|_,window,_| window.refresh());
            focus_handles.insert(key.to_string(), fh);
            subscriptions.push(sub);
        }
        Self {
            last_focus: None,
            conflict_binding: None,
            conflict_reason: None,
            local_details_open: false,
            focus_handles,
            _focus_subscriptions: subscriptions,
        }
    }
}

pub fn format_accelerator(accelerator: &str) -> String {
    format_accelerator_for(accelerator, crate::UiLocale::ZhCn)
}

pub fn format_accelerator_for(accelerator: &str, locale: crate::UiLocale) -> String {
    accelerator
        .split('+')
        .map(|raw| {
            let part = raw.trim();
            match part.to_ascii_lowercase().as_str() {
                "commandorcontrol" | "cmdorctrl" | "control" | "ctrl" => "Ctrl".to_string(),
                "command" | "cmd" => "Cmd".to_string(),
                "alt" | "option" | "altgr" => "Alt".to_string(),
                "shift" => "Shift".to_string(),
                "meta" | "super" | "win" => "Win".to_string(),
                "space" => crate::l(locale, "空格", "Space").to_string(),
                "left" | "arrowleft" => "←".to_string(),
                "right" | "arrowright" => "→".to_string(),
                "up" | "arrowup" => "↑".to_string(),
                "down" | "arrowdown" => "↓".to_string(),
                lower if lower.len() == 1 && lower.as_bytes()[0].is_ascii_alphanumeric() => {
                    lower.to_ascii_uppercase()
                }
                lower
                    if lower.starts_with('f')
                        && lower[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) =>
                {
                    lower.to_ascii_uppercase()
                }
                _ => part.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn is_supported_fn_key(key: &str) -> bool {
    key.starts_with('F') && key[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))
}

fn normalize_accelerator_canonical(accelerator: &str) -> Option<(bool, bool, bool, bool, String)> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut primary: Option<String> = None;

    for raw in accelerator.split('+') {
        let part = raw.trim();
        if part.is_empty() {
            return None;
        }
        match part.to_ascii_lowercase().as_str() {
            "commandorcontrol" | "cmdorctrl" | "ctrl" | "control" => ctrl = true,
            "alt" | "option" | "altgr" => alt = true,
            "shift" => shift = true,
            "super" | "win" | "meta" | "command" | "cmd" => win = true,
            lower => {
                if primary.is_some() {
                    return None;
                }
                let normalized = match lower {
                    "left" | "arrowleft" => "Left".to_string(),
                    "right" | "arrowright" => "Right".to_string(),
                    "up" | "arrowup" => "Up".to_string(),
                    "down" | "arrowdown" => "Down".to_string(),
                    "space" => "Space".to_string(),
                    _ if lower.len() == 1 && lower.as_bytes()[0].is_ascii_alphanumeric() => {
                        lower.to_ascii_uppercase()
                    }
                    _ if lower.starts_with('f')
                        && lower[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) =>
                    {
                        lower.to_ascii_uppercase()
                    }
                    _ => return None,
                };
                primary = Some(normalized);
            }
        }
    }

    primary.map(|p| (ctrl, alt, shift, win, p))
}

pub(crate) fn accelerators_equivalent(a: &str, b: &str) -> bool {
    match (
        normalize_accelerator_canonical(a),
        normalize_accelerator_canonical(b),
    ) {
        (Some(na), Some(nb)) => na == nb,
        _ => a.trim() == b.trim(),
    }
}

pub fn is_reserved_command_palette_accelerator(accelerator: &str) -> bool {
    matches!(
        normalize_accelerator_canonical(accelerator),
        Some((true, false, false, false, ref key)) if key == "K"
    )
}

pub fn is_reserved_close_window_accelerator(accelerator: &str) -> bool {
    matches!(
        normalize_accelerator_canonical(accelerator),
        Some((true, false, false, false, ref key)) if key == "W"
    )
}

pub fn keystroke_to_accelerator(
    raw_key: &str,
    control: bool,
    platform: bool,
    alt: bool,
    shift: bool,
) -> Option<String> {
    let lower = if raw_key == " " {
        "space".to_string()
    } else {
        raw_key.trim().to_ascii_lowercase()
    };
    if matches!(
        lower.as_str(),
        "" | "control"
            | "ctrl"
            | "alt"
            | "shift"
            | "meta"
            | "super"
            | "win"
            | "platform"
            | "capslock"
            | "tab"
            | "escape"
            | "esc"
    ) {
        return None;
    }

    let main_key = match lower.as_str() {
        " " | "space" => "Space".to_string(),
        "left" | "arrowleft" => "Left".to_string(),
        "right" | "arrowright" => "Right".to_string(),
        "up" | "arrowup" => "Up".to_string(),
        "down" | "arrowdown" => "Down".to_string(),
        _ if lower.starts_with('f')
            && lower[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) =>
        {
            lower.to_ascii_uppercase()
        }
        _ if lower.len() == 1 && lower.as_bytes()[0].is_ascii_alphanumeric() => {
            lower.to_ascii_uppercase()
        }
        _ => return None,
    };

    let is_fn_key = is_supported_fn_key(&main_key);

    let mut parts = Vec::new();
    if control {
        parts.push("CommandOrControl");
    }
    if platform {
        #[cfg(target_os = "macos")]
        parts.push("CommandOrControl");
        #[cfg(not(target_os = "macos"))]
        parts.push("Super");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if parts.is_empty() && !is_fn_key {
        return None;
    }
    parts.push(&main_key);
    Some(parts.join("+"))
}

fn localized_local_shortcut_label(key: &str, fallback: &'static str, locale: crate::UiLocale) -> &'static str {
    match key {
        "closeWindow" => crate::l(locale, "关闭窗口", "Close window"),
        "commandPalette" => crate::l(locale, "命令面板", "Command palette"),
        "playbackSpace" => crate::l(locale, "播放 / 暂停", "Play / Pause"),
        _ => fallback,
    }
}

fn localized_editable_binding_label(key: &str, fallback: &'static str, locale: crate::UiLocale) -> &'static str {
    match key {
        "volumeUp" => crate::l(locale, "增加音量", "Volume up"),
        "volumeDown" => crate::l(locale, "降低音量", "Volume down"),
        "previous" => crate::l(locale, "上一首", "Previous track"),
        "next" => crate::l(locale, "下一首", "Next track"),
        "playPause" => crate::l(locale, "播放 / 暂停", "Play / Pause"),
        "toggleDesktopLyrics" => crate::l(locale, "桌面歌词", "Desktop lyrics"),
        "toggleDesktopLyricsLock" => crate::l(locale, "锁定 / 解锁桌面歌词", "Lock / Unlock desktop lyrics"),
        _ => fallback,
    }
}

fn localized_media_key_label(accel: &str, fallback: &'static str, locale: crate::UiLocale) -> &'static str {
    match accel {
        "MediaPreviousTrack" => crate::l(locale, "上一首", "Previous track"),
        "MediaNextTrack" => crate::l(locale, "下一首", "Next track"),
        "MediaPlayPause" => crate::l(locale, "播放 / 暂停", "Play / Pause"),
        "MediaStop" => crate::l(locale, "停止", "Stop"),
        _ => fallback,
    }
}

pub fn validate_binding_candidate(
    key: &str,
    accelerator: &str,
    bindings: &GlobalShortcutBindingsModel,
) -> Result<(), String> {
    validate_binding_candidate_for(key, accelerator, bindings, crate::UiLocale::ZhCn)
}

pub fn validate_binding_candidate_for(
    key: &str,
    accelerator: &str,
    bindings: &GlobalShortcutBindingsModel,
    locale: crate::UiLocale,
) -> Result<(), String> {
    let trimmed = accelerator.trim();
    if trimmed.is_empty() {
        return Err(crate::l(locale, "组合键不能为空", "Shortcut cannot be empty").into());
    }
    let Some(candidate_norm) = normalize_accelerator_canonical(trimmed) else {
        return Err(crate::l(
            locale,
            "无效的快捷键组合，已保留原值",
            "Invalid key combination; previous value kept",
        )
        .into());
    };
    if is_reserved_command_palette_accelerator(trimmed) {
        return Err(crate::l(
            locale,
            "Ctrl+K / ⌘K 已保留给应用内命令面板，已保留原值",
            "Ctrl+K / ⌘K is reserved for the in-app Command Palette; previous value kept",
        )
        .into());
    }
    if is_reserved_close_window_accelerator(trimmed) {
        return Err(crate::l(
            locale,
            "Ctrl+W / ⌘W 已保留给应用内关闭窗口，已保留原值",
            "Ctrl+W / ⌘W is reserved for closing the window; previous value kept",
        )
        .into());
    }
    let (ctrl, alt, shift, win, ref primary) = candidate_norm;
    let has_modifier = ctrl || alt || shift || win;
    if !has_modifier && !is_supported_fn_key(primary) {
        return Err(crate::l(
            locale,
            "请至少搭配一个修饰键（或使用 F1–F24），已保留原值",
            "Include at least one modifier key (or use F1–F24); previous value kept",
        )
        .into());
    }
    for &(other_key, other_label) in EDITABLE_BINDINGS {
        if other_key == key {
            continue;
        }
        if let Some(other_val) = bindings.get(other_key)
            && (other_val == trimmed
                || normalize_accelerator_canonical(other_val).as_ref() == Some(&candidate_norm))
        {
            let lbl = localized_editable_binding_label(other_key, other_label, locale);
            return Err(if locale.is_en() {
                format!("Duplicates \"{lbl}\"; previous value kept")
            } else {
                format!("与「{lbl}」的组合键重复，已保留原值")
            });
        }
    }
    Ok(())
}

pub(crate) fn hotkey_status_summary(
    global_shortcuts: bool,
    statuses: &[ShortcutStatusViewModel],
) -> (HotkeyStatusTone, String) {
    hotkey_status_summary_for(global_shortcuts, statuses, crate::UiLocale::ZhCn)
}

pub(crate) fn hotkey_status_summary_for(
    global_shortcuts: bool,
    statuses: &[ShortcutStatusViewModel],
    locale: crate::UiLocale,
) -> (HotkeyStatusTone, String) {
    if !global_shortcuts {
        return (
            HotkeyStatusTone::Idle,
            crate::l(
                locale,
                "全局快捷键已关闭，下方组合键与媒体键当前不会向系统注册。",
                "Global hotkeys are disabled; the shortcuts and media keys below are not registered with the OS.",
            )
            .into(),
        );
    }
    if statuses.is_empty() {
        return (
            HotkeyStatusTone::Idle,
            crate::l(locale, "快捷键状态：读取中…", "Hotkey status: loading…").into(),
        );
    }
    let failed: Vec<&ShortcutStatusViewModel> = statuses
        .iter()
        .filter(|s| s.enabled && !s.registered)
        .collect();
    if !failed.is_empty() {
        let detail = failed
            .iter()
            .map(|s| {
                if locale.is_en() {
                    format!(
                        "{} ({})",
                        s.label,
                        s.error.as_deref().unwrap_or("Registration failed")
                    )
                } else {
                    format!(
                        "{}（{}）",
                        s.label,
                        s.error.as_deref().unwrap_or("注册失败")
                    )
                }
            })
            .collect::<Vec<_>>()
            .join(crate::l(locale, "；", "; "));
        return (
            HotkeyStatusTone::Failed,
            if locale.is_en() {
                format!(
                    "Hotkey status: {} failed to register — {detail}",
                    failed.len()
                )
            } else {
                format!("快捷键状态：{} 项注册失败 — {detail}", failed.len())
            },
        );
    }
    let registered = statuses.iter().filter(|s| s.registered).count();
    let disabled = statuses.iter().filter(|s| !s.enabled).count();
    let tone = if registered > 0 {
        HotkeyStatusTone::Ok
    } else {
        HotkeyStatusTone::Idle
    };
    (
        tone,
        if locale.is_en() {
            format!("Hotkey status: {registered} registered, {disabled} disabled.")
        } else {
            format!("快捷键状态：{registered} 项已注册，{disabled} 项已关闭。")
        },
    )
}

fn default_binding_for(key: &str) -> &'static str {
    match key {
        "volumeUp" => "CommandOrControl+Alt+Up",
        "volumeDown" => "CommandOrControl+Alt+Down",
        "previous" => "CommandOrControl+Alt+Left",
        "next" => "CommandOrControl+Alt+Right",
        "playPause" => "CommandOrControl+Alt+Space",
        "toggleDesktopLyrics" => "CommandOrControl+Alt+D",
        "toggleDesktopLyricsLock" => "CommandOrControl+Alt+L",
        _ => "",
    }
}

fn dot_color(tone: HotkeyStatusTone, pal: &WorkspacePalette, muted: Hsla) -> Hsla {
    match tone {
        HotkeyStatusTone::Ok => pal.success,
        HotkeyStatusTone::Failed => pal.danger,
        HotkeyStatusTone::Idle => muted.opacity(0.45),
    }
}

/// Category settings override the standalone component's compact rows and keycaps.
struct ShortcutRowMetrics {
    row_height: f32,
    row_padding: f32,
    cap_min: f32,
    body: gpui::Pixels,
}
impl ShortcutRowMetrics {
    fn row(&self) -> gpui::Div {
        div().w_full().min_h(px(self.row_height)).py(px(self.row_padding)).rounded(px(8.))
            .flex().flex_row().items_center().gap(px(9.))
    }
    fn cap<T: Styled>(&self, control: T) -> T {
        control.flex_none().w(px(200.)).max_w(gpui::relative(0.45)).min_w(px(self.cap_min))
            .min_h(px(36.)).py(px(6.)).px(px(12.)).rounded(px(8.))
    }
}

// Same PrimeIcons glyph used by SettingsGroup.vue; resources/font/PrimeIcons-LICENSE.
const DISCLOSURE_CHEVRON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><path transform="translate(0 960) scale(1 -1)" fill="white" d="M512 185.734c-0.084 0-0.183 0-0.282 0-16.621 0-31.655 6.79-42.481 17.748l-403.49 403.49c-6.608 9.557-10.557 21.395-10.557 34.153 0 33.426 27.098 60.522 60.522 60.522 13.37 0 25.728-4.335 35.742-11.677l-0.17 0.119 360.715-358.295 360.715 358.295c9.294 6.106 20.686 9.741 32.927 9.741 33.426 0 60.522-27.098 60.522-60.522 0-11.002-2.935-21.318-8.065-30.207l0.155 0.294-403.485-403.485c-10.561-11.928-25.717-19.583-42.668-20.171l-0.102-0.002z"/></svg>"#;

/// CSS transform transition: sample the current angle before reversing direction.
fn disclosure_chevron(open: bool, animate: bool, color: Hsla, w: &mut Window, cx: &mut App) -> impl IntoElement {
    use std::{cell::Cell, time::Instant};
    let now = Instant::now();
    let target = if open { 1_f32 } else { 0. };
    let state = w.use_keyed_state("hotkeys-chevron-transition", cx, |_, _| Cell::new((target, target, now)));
    let cell = state.read(cx);
    let (from, to, since) = cell.get();
    let duration = (to - from).abs() * 160.;
    let elapsed = now.duration_since(since).as_secs_f32() * 1000.;
    let value = if !animate { target } else if elapsed >= duration { to } else {
        from + (to - from) * crate::presence_motion::bezier(elapsed / duration, 0.23, 1., 0.32, 1.)
    };
    if to != target || (!animate && from != target) {
        cell.set((value, target, now));
    }
    if value != target { w.request_animation_frame(); }
    if cx.try_global::<crate::audit::NativeUiAudit>().is_some() {
        cx.global_mut::<crate::audit::NativeUiAudit>().values.insert("hotkey-chevron-turn".into(), value.to_string());
    }
    gpui::svg().data(DISCLOSURE_CHEVRON).size(px(14.)).flex_shrink_0().text_color(color)
        .with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI * value)))
}

fn hotkey_marker(id:String)->impl IntoElement {
    gpui::canvas(move|b,_,cx|crate::audit::record(id.clone(),vec![b],cx),|_,_,_,_|{}).absolute().inset_0()
}

impl SettingsPageView {
    pub(super) fn render_hotkeys(
        &self,
        mut pane: gpui::Div,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model;
        let dark = sc.dark;
        let ink = if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) };
        let muted = if dark { rgb(0x9b9b9b) } else { rgb(0x64748b) };
        let card_bg = if dark { rgb(0x181818) } else { rgb(0xffffff) };
        let theme = crate::ActiveThemeState::try_global(cx);
        let (row_height, row_padding) = match m.appearance.ui_density.as_str() {
            "compact" => (50., 10.),
            "comfortable" => (66., 18.),
            _ => (58., 14.),
        };
        let metrics = ShortcutRowMetrics {
            row_height, row_padding,
            cap_min: if window.viewport_size().width <= px(760.) { 108. } else { 128. },
            body: theme.map_or(px(14.), |t| t.palette.font_size_body),
        };
        let color = |token: &str, fallback: Hsla| theme.and_then(|t| t.tokens.color_opt(token)).unwrap_or(fallback);
        let error_ink = color("--te-danger-soft-fg", if dark { rgb(0xf9a8c2) } else { rgb(0xb91c1c) }.into());
        let error_bg = color("--te-danger-soft-bg", if dark { rgba(0xd94f7d29) } else { rgb(0xfef2f2) }.into());
        let warning_ink = color("--te-warning-text", ink.into());
        let cap_border = color("--te-settings-control-border", if dark { rgba(0xffffff19) } else { rgba(0x0f172a0f) }.into());
        let panel_bg = if dark {
            rgba(0xffffff05)
        } else {
            rgba(0x0f172a04)
        };
        let border_c =
            Hsla::from(if dark { rgb(0xffffff) } else { rgb(0x0f172a) }).opacity(0.1);
        let border_width = px(window.scale_factor().floor() / window.scale_factor());
        let control_shadow = vec![gpui::BoxShadow {
            color: Hsla::from(rgb(0)).opacity(if dark { 0.22 } else { 0.06 }),
            offset: gpui::point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(0.),
            inset: false,
        }];

        let rec_state = window.use_keyed_state("hotkeys-recorder-state", cx, |window, cx| {
            HotkeysRecorderState::new(window, cx)
        });
        let rec_snap = rec_state.read(cx);
        let focus_handles = rec_snap.focus_handles.clone();
        let details_open = m.shortcut_details_open || (self.actions.on_hotkeys.is_none() && rec_snap.local_details_open);
        // Logical window focus is the recorder. OS activation changes must not disarm a focused key.
        let recording_key = focus_handles.iter().find(|(_, fh)| details_open && fh.is_focused(window))
            .map(|(key, _)| key.clone());
        if rec_snap.last_focus != recording_key {
            rec_state.update(cx, |s, _| {
                s.last_focus = recording_key.clone();
                if recording_key.is_some() {
                    s.conflict_binding = None;
                    s.conflict_reason = None;
                }
            });
        }
        let conflict_binding = rec_state.read(cx).conflict_binding.clone();
        let conflict_reason = rec_state.read(cx).conflict_reason.clone();

        let locale = crate::ActiveLocaleState::current(cx);
        if cx.try_global::<crate::audit::NativeUiAudit>().is_some(){
            cx.update_global::<crate::audit::NativeUiAudit,_>(|a,_|{a.values.insert("hotkey-recorder".into(),serde_json::json!({"recording":recording_key,"conflict":conflict_binding,"note":conflict_reason,"open":details_open,"focus":focus_handles.iter().find(|(_,f)|f.is_focused(window)).map(|(k,_)|k)}).to_string());});
        }
        let is_shortcut_enabled = |id: &str| m.shortcut_enabled.get(id).copied() != Some(false);
        let (summary_tone, summary_text) =
            hotkey_status_summary_for(m.global_shortcuts, &m.shortcut_statuses, locale);

        // 1. 应用内快捷键
        let mut local_rows = div().flex().flex_col();
        for &(id, label, accel) in LOCAL_SHORTCUTS {
            let enabled = is_shortcut_enabled(id);
            let on_hk = self.actions.on_hotkeys.clone();
            local_rows = local_rows.child(
                metrics.row()
                        .child(div().size(px(7.0)).rounded_full().bg(dot_color(
                        if enabled {
                            HotkeyStatusTone::Ok
                        } else {
                            HotkeyStatusTone::Idle
                        },
                        pal,
                        muted.into(),
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(metrics.body * (15. / 14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(localized_local_shortcut_label(id, label, locale)),
                    )
                    .child(
                        metrics.cap(div()).font_family("Consolas")
                                .bg(card_bg)
                            .border(border_width)
                            .border_color(cap_border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(metrics.body * (13. / 14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted)
                            .child(format_accelerator_for(accel, locale)),
                    )
                    .child(
                        BohrSwitch::new(format!("{}-hk-local-{id}", self.id), enabled)
                            .accessible_name(format!("{}{}",localized_local_shortcut_label(id,label,locale),crate::l(locale,"快捷键"," shortcut")))
                                .settings_style()
                            .size(BohrSwitchSize::Md)
                            .on_toggle(move |v, w, a| {
                                if let Some(cb) = &on_hk {
                                    cb(HotkeysSettingsCommand::ToggleShortcut(id.into(), v), w, a);
                                }
                            }),
                    ),
            );
        }

        let local_panel = self.target(
            "local-shortcuts",
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(crate::l(locale, "应用内快捷键", "In-App Shortcuts")),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(crate::l(
                                    locale,
                                    "仅在应用窗口内生效，可逐项开关。",
                                    "Active only when the app window is focused; toggle individually.",
                                )),
                        ),
                )
                .child(local_rows)
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(18.0))
                        .text_color(muted)
                        .child(crate::l(
                            locale,
                            "关闭窗口遵循「关闭窗口时」设置：退出、收起到托盘或切换到迷你播放器。",
                            "Close window follows \"When closing main window\": quit, minimize to tray, or switch to Mini Player.",
                        )),
                ),
        );

        // 2. 全局快捷键主开关
        let on_hk_global = self.actions.on_hotkeys.clone();
        let on_tog_fallback = self.actions.on_toggle_bool.clone();
        let global_row = self.target(
            "global-shortcuts",
            div()
                .w_full()
                .px(px(16.0))
                .py(px(14.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(24.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(15.0))
                                .line_height(px(21.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(crate::l(locale, "全局快捷键", "Global Shortcuts")),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(19.8))
                                .text_color(muted)
                                .child(crate::l(
                                    locale,
                                    "应用位于后台时，依然响应下方组合键与系统媒体键。",
                                    "Keep responding to the shortcuts and system media keys below even when the app is in the background.",
                                )),
                        ),
                )
                .child(
                    BohrSwitch::new(format!("{}-hk-global", self.id), m.global_shortcuts)
                        .accessible_name(crate::l(locale,"全局快捷键","Global shortcuts"))
                                .settings_style()
                        .size(BohrSwitchSize::Md)
                        .on_toggle(move |v, w, a| {
                            if let Some(cb) = &on_hk_global {
                                cb(HotkeysSettingsCommand::ToggleGlobal(v), w, a);
                            } else if let Some(cb) = &on_tog_fallback {
                                cb("globalShortcuts", v, w, a);
                            }
                        }),
                ),
        );

        // 3. 组合键与注册状态 disclosure
        let attention_text = conflict_reason.clone().or_else(|| {
            (summary_tone == HotkeyStatusTone::Failed).then(|| summary_text.clone())
        });
        let on_hk_details = self.actions.on_hotkeys.clone();
        let rec_for_toggle = rec_state.clone();
        let next_details_open = !details_open;

        let mut disclosure = div()
            .w_full()
            .rounded(px(12.0))
            .border(border_width)
            .border_color(border_c)
            .bg(panel_bg)
            .flex()
            .flex_col()
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "{}-hk-details-trigger",
                        self.id
                    ))))
                    .role(gpui::Role::Button).focusable().tab_stop(true).aria_label(crate::l(locale,"组合键与注册状态","Key bindings and registration status"))
                    .relative().child(hotkey_marker("hotkey-details-trigger".into()))
                    .w_full()
                    .px(px(16.0))
                    .py(px(14.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(if dark {
                            rgba(0xffffff08)
                        } else {
                            rgba(0x0f172a06)
                        })
                    })
                    .on_click(move |_, w, a| {
                        rec_for_toggle.update(a, |s, _| {
                            s.local_details_open = next_details_open;
                        });
                        if let Some(cb) = &on_hk_details {
                            cb(HotkeysSettingsCommand::ToggleDetails(next_details_open), w, a);
                        }
                        w.refresh();
                    })
                    .child(
                        div().flex().flex_col().gap(px(4.)).flex_1().min_w_0()
                            .child(div().text_size(metrics.body).font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink).child(crate::l(locale, "组合键与注册状态", "Key Bindings & Status")))
                            .child(div().text_size(metrics.body * (12. / 14.)).line_height(metrics.body * (19.2 / 14.))
                                .text_color(muted).child(summary_text.clone()))
                            .when_some(attention_text, |d, msg| d.child(div()
                                .text_size(metrics.body * (12. / 14.)).line_height(metrics.body * (19.2 / 14.))
                                .text_color(warning_ink).child(msg))),
                    )
                    .child(disclosure_chevron(details_open, self.tier() > 120, muted.into(), window, cx)),
            );

        if details_open {
            let defaults = GlobalShortcutBindingsModel::default();
            let modified = EDITABLE_BINDINGS.iter().any(|(key, _)| {
                let cur = m.global_shortcut_bindings.get(key).unwrap_or("");
                let def = defaults.get(key).unwrap_or("");
                !accelerators_equivalent(cur, def)
            });
            let on_reset_all = self.actions.on_hotkeys.clone();
            let rec_for_reset_all = rec_state.clone();

            let mut binding_rows = div().flex().flex_col();
            for &(key, label) in EDITABLE_BINDINGS {
                let current_accel = m
                    .global_shortcut_bindings
                    .get(key)
                    .unwrap_or_else(|| default_binding_for(key))
                    .to_string();
                let default_accel = default_binding_for(key);
                let is_modified = !accelerators_equivalent(&current_accel, default_accel);
                let enabled = is_shortcut_enabled(key);
                let fh = focus_handles
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| cx.focus_handle());
                let is_recording = recording_key.as_deref() == Some(key) && fh.is_focused(window);
                let is_conflict = conflict_binding.as_deref() == Some(key);

                let status = m
                    .shortcut_statuses
                    .iter()
                    .find(|s| !s.accelerator.starts_with("Media") && (s.id == key || s.action == key));
                let row_tone = if !m.global_shortcuts || !enabled || status.is_none() {
                    HotkeyStatusTone::Idle
                } else if status.is_some_and(|s| s.registered) {
                    HotkeyStatusTone::Ok
                } else {
                    HotkeyStatusTone::Failed
                };

                let on_reset = self.actions.on_hotkeys.clone();
                let on_hk_set = self.actions.on_hotkeys.clone();
                let on_hk_tog = self.actions.on_hotkeys.clone();
                let rec_key = rec_state.clone();
                let rec_hover_border=pal.primary.opacity(0.55);
                let fh_for_key = fh.clone();
                let rec_reset = rec_state.clone();
                let bindings_snapshot = m.global_shortcut_bindings.clone();
                let key_owned = key.to_string();
                let key_for_keydown = key_owned.clone();
                let key_for_reset = key_owned.clone();
                let key_for_tog = key_owned.clone();
                let fh_for_click = fh.clone();
                let fh_for_out = fh.clone();

                binding_rows = binding_rows.child(
                    metrics.row().when(is_conflict, |d| d.bg(error_bg))
                        .child(div().size(px(7.0)).rounded_full().bg(dot_color(
                            row_tone,
                            pal,
                            muted.into(),
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(metrics.body * (15. / 14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(localized_editable_binding_label(key, label, locale)),
                        )
                        .when(is_modified, |d| {
                            d.child(
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "{}-hk-revert-{key}",
                                        self.id
                                    ))))
                                    .role(gpui::Role::Button).focusable().tab_stop(true)
                                            .aria_label(format!("{}：{}",localized_editable_binding_label(key,label,locale),crate::l(locale,"恢复默认组合键","Restore default shortcut")))
                                            .relative().child(hotkey_marker(format!("hotkey-revert-{key}")))
                                            .size(px(24.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(if dark {
                                            rgba(0xffffff10)
                                        } else {
                                            rgba(0x0f172a0c)
                                        })
                                    })
                                    .on_click(move |_, w, a| {
                                        let def = default_binding_for(&key_for_reset);
                                        match validate_binding_candidate_for(
                                            &key_for_reset,
                                            def,
                                            &bindings_snapshot,
                                            locale,
                                        ) {
                                            Ok(()) => {
                                                rec_reset.update(a, |s, _| {
                                                    s.conflict_binding = None;
                                                    s.conflict_reason = None;
                                                });
                                                if let Some(cb) = &on_reset {
                                                    cb(
                                                        HotkeysSettingsCommand::ResetBinding(
                                                            key_for_reset.clone(),
                                                        ),
                                                        w,
                                                        a,
                                                    );
                                                }
                                            }
                                            Err(err) => {
                                                rec_reset.update(a, |s, _| {
                                                    s.conflict_binding = Some(key_for_reset.clone());
                                                    s.conflict_reason = Some(err);
                                                });
                                            }
                                        }
                                        w.refresh();
                                    })
                                    .child(prime_icon("undo", px(11.5), muted)),
                            )
                        })
                        .child(
                            metrics.cap(div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "{}-hk-rec-{key}",
                                    self.id
                                ))))
                                .role(gpui::Role::Button)
                                .aria_label(format!("{}：{}",crate::l(locale,"自定义全局快捷键","Edit global shortcut"),localized_editable_binding_label(key,label,locale)))
                                .aria_toggled(if is_recording{gpui::Toggled::True}else{gpui::Toggled::False})
                                .track_focus(&fh)
                                .tab_stop(true))
                                .bg(if is_recording {
                                    pal.primary.opacity(0.08)
                                } else {
                                    card_bg.into()
                                })
                                .border(border_width)
                                .border_color(if is_conflict {
                                    error_ink
                                } else if is_recording {
                                    pal.primary.opacity(0.70)
                                } else {
                                    cap_border
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_size(metrics.body * (13. / 14.))
                                .when(!is_recording,|d|d.font_family("Consolas"))
                                .font_weight(if is_recording {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::SEMIBOLD
                                })
                                .text_color(if is_recording { muted } else { ink })
                                .relative().child(hotkey_marker(format!("hotkey-recorder-{key}")))
                                .when(!is_conflict&&!is_recording,|d|d.hover(move |s|s.border_color(rec_hover_border)))
                                .on_click(move |_, w, a| {if !fh_for_click.is_focused(w){w.focus(&fh_for_click,a);}})
                                .on_mouse_down_out(move |_, w, a| {
                                    if fh_for_out.is_focused(w) { w.blur(a); w.refresh(); }
                                })
                                .on_key_down({
                                    let bindings_for_key = m.global_shortcut_bindings.clone();
                                    move |ev, w, a| {
                                        if !fh_for_key.is_focused(w) { return; }
                                        let k = ev.keystroke.key.as_str();
                                        if k == "tab" {return;}
                                        w.prevent_default();
                                        a.stop_propagation();
                                        if k == "escape" {
                                            w.blur(a);
                                            w.refresh();
                                            return;
                                        }
                                        let Some(accel) = keystroke_to_accelerator(
                                            k,
                                            ev.keystroke.modifiers.control,
                                            ev.keystroke.modifiers.platform,
                                            ev.keystroke.modifiers.alt,
                                            ev.keystroke.modifiers.shift,
                                        ) else {
                                            return;
                                        };
                                        match validate_binding_candidate_for(
                                            &key_for_keydown,
                                            &accel,
                                            &bindings_for_key,
                                            locale,
                                        ) {
                                            Ok(()) => {
                                                rec_key.update(a, |s, _| {
                                                    s.conflict_binding = None;
                                                    s.conflict_reason = None;
                                                });
                                                if bindings_for_key.get(&key_for_keydown)!=Some(accel.as_str()) && let Some(cb) = &on_hk_set {
                                                    cb(
                                                        HotkeysSettingsCommand::SetBinding(
                                                            key_for_keydown.clone(),
                                                            accel,
                                                        ),
                                                        w,
                                                        a,
                                                    );
                                                }
                                            }
                                            Err(err) => {
                                                rec_key.update(a, |s, _| {
                                                    s.conflict_binding =
                                                        Some(key_for_keydown.clone());
                                                    s.conflict_reason = Some(err);
                                                });
                                            }
                                        }
                                        w.refresh();
                                    }
                                })
                                .child(if is_recording {
                                    crate::l(locale, "按下组合键…", "Press shortcut…").to_string()
                                } else {
                                    format_accelerator_for(&current_accel, locale)
                                }),
                        )
                        .child(
                            BohrSwitch::new(format!("{}-hk-bind-{key}", self.id), enabled)
                                .accessible_name(format!("{}{}",localized_editable_binding_label(key,label,locale),crate::l(locale,"全局快捷键"," global shortcut")))
                                .settings_style()
                                .size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_hk_tog {
                                        cb(
                                            HotkeysSettingsCommand::ToggleShortcut(
                                                key_for_tog.clone(),
                                                v,
                                            ),
                                            w,
                                            a,
                                        );
                                    }
                                }),
                        ),
                );
            }

            let bindings_panel = self.target(
                "shortcut-bindings",
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_baseline()
                                    .flex_wrap()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ink)
                                            .child(crate::l(locale, "自定义组合键", "Custom Shortcuts")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(crate::l(
                                                locale,
                                                "点击右侧按钮后直接按下组合键，Esc 取消",
                                                "Click the button on the right and press your shortcut; Esc to cancel",
                                            )),
                                    ),
                            )
                            .when(modified, |d| {
                                d.child(
                                    BohrButton::new(
                                        format!("{}-hk-reset-all", self.id),
                                        crate::l(locale, "全部恢复默认", "Reset All"),
                                    )
                                    .variant(BohrButtonVariant::Secondary)
                                    .size(BohrButtonSize::Sm)
                                    .on_click(move |_, w, a| {
                                        rec_for_reset_all.update(a, |s, _| {
                                            s.conflict_binding = None;
                                            s.conflict_reason = None;
                                        });
                                        if let Some(cb) = &on_reset_all {
                                            cb(HotkeysSettingsCommand::ResetAllBindings, w, a);
                                        }
                                        w.refresh();
                                    }),
                                )
                            }),
                    )
                    .child(binding_rows)
                    .when_some(conflict_reason, |d, reason| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(error_ink)
                                .child(reason),
                        )
                    }),
            );

            // Sub-panel B: 系统媒体键
            let mut media_rows = div().flex().flex_col();
            for &(accel, fallback_label) in MEDIA_KEY_SHORTCUTS {
                let status = m
                    .shortcut_statuses
                    .iter()
                    .find(|s| s.accelerator == accel);
                let label = if locale.is_en() {
                    localized_media_key_label(accel, fallback_label, locale).to_string()
                } else {
                    status
                        .map(|s| s.label.replace("（媒体键）", ""))
                        .unwrap_or_else(|| fallback_label.to_string())
                };
                let enabled = status
                    .map(|s| s.enabled && is_shortcut_enabled(accel))
                    .unwrap_or_else(|| is_shortcut_enabled(accel));
                let tone = if !m.global_shortcuts || !enabled || status.is_none() {
                    HotkeyStatusTone::Idle
                } else if status.is_some_and(|s| s.registered) {
                    HotkeyStatusTone::Ok
                } else {
                    HotkeyStatusTone::Failed
                };
                let media_name = format!("{}{}",label,crate::l(locale,"媒体快捷键"," media shortcut"));
                let on_hk_media = self.actions.on_hotkeys.clone();
                media_rows = media_rows.child(
                    metrics.row()
                        .child(div().size(px(7.0)).rounded_full().bg(dot_color(
                            tone,
                            pal,
                            muted.into(),
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(metrics.body * (15. / 14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(label),
                        )
                        .child(
                            metrics.cap(div()).font_family("Consolas")
                                .bg(card_bg)
                                .border(border_width)
                                .border_color(cap_border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(metrics.body * (13. / 14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child(accel),
                        )
                        .child(
                            BohrSwitch::new(format!("{}-hk-media-{accel}", self.id), enabled)
                                .accessible_name(media_name)
                                .settings_style()
                                .size(BohrSwitchSize::Md)
                                .on_toggle(move |v, w, a| {
                                    if let Some(cb) = &on_hk_media {
                                        cb(
                                            HotkeysSettingsCommand::ToggleShortcut(
                                                accel.into(),
                                                v,
                                            ),
                                            w,
                                            a,
                                        );
                                    }
                                }),
                        ),
                );
            }

            let media_panel = self.target(
                "media-keys",
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(crate::l(locale, "系统媒体键", "System Media Keys")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(crate::l(
                                        locale,
                                        "键盘与耳机上的播放控制键，固定绑定",
                                        "Fixed playback control keys on keyboards and headsets",
                                    )),
                            ),
                    )
                    .child(media_rows),
            );

            let status_note = self.target(
                "shortcut-status",
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.0))
                    .text_color(match summary_tone {
                        HotkeyStatusTone::Ok => pal.success,
                        HotkeyStatusTone::Failed => pal.danger,
                        HotkeyStatusTone::Idle => Hsla::from(muted),
                    })
                    .child(summary_text),
            );

            disclosure = disclosure.child(self.present("shortcut-details",
                div()
                    .w_full()
                    .p(px(16.0))
                    .border_t_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(19.0))
                            .text_color(muted)
                            .child(crate::l(
                                locale,
                                "需要修改后台播放组合键，或排查快捷键冲突时展开。系统媒体控制和全局快捷键分别配置。",
                                "Expand to change background playback shortcuts or troubleshoot conflicts. System media controls and global hotkeys are configured separately.",
                            )),
                    )
                    .child(bindings_panel)
                    .child(media_panel)
                    .child(status_note),
            ));
        }else{disclosure=disclosure.child(self.disclosure("shortcut-details",None));}

        pane = pane.child(self.target(
            "shortcuts",
            div()
                .w_full()
                .p(px(24.0))
                .rounded(px(20.0))
                .bg(card_bg)
                .border(border_width)
                .border_color(border_c)
                .shadow(control_shadow)
                .flex()
                .flex_col()
                .gap(px(16.0))
                .css_scope("section", &["glass-card","preview-section"]).css_id("hotkeys")
                .child(local_panel)
                .child(global_row)
                .child(self.target("shortcut-details", disclosure)),
        ));
        pane
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accelerator_formatting_and_keystroke_capture() {
        assert_eq!(
            format_accelerator("CommandOrControl+Alt+Space"),
            "Ctrl+Alt+空格"
        );
        assert_eq!(
            format_accelerator("control+alt+space"),
            "Ctrl+Alt+空格"
        );
        assert_eq!(format_accelerator("ctrl+arrowup"), "Ctrl+↑");
        assert_eq!(format_accelerator("CommandOrControl+Alt+Up"), "Ctrl+Alt+↑");
        assert_eq!(format_accelerator("Shift+F10"), "Shift+F10");
        assert_eq!(format_accelerator("super+f5"), "Win+F5");

        // Bare letter without modifiers is rejected; Fn keys without modifiers are allowed.
        assert_eq!(
            keystroke_to_accelerator("a", false, false, false, false),
            None
        );
        assert_eq!(
            keystroke_to_accelerator("f8", false, false, false, false),
            Some("F8".into())
        );
        // Bare modifiers, Tab, Escape are ignored.
        assert_eq!(
            keystroke_to_accelerator("control", true, false, false, false),
            None
        );
        assert_eq!(
            keystroke_to_accelerator("escape", false, false, false, false),
            None
        );
        assert_eq!(
            keystroke_to_accelerator("tab", false, false, false, false),
            None
        );
        assert_eq!(
            keystroke_to_accelerator(" ", true, false, true, false),
            Some("CommandOrControl+Alt+Space".into())
        );
        assert_eq!(
            keystroke_to_accelerator("space", true, false, true, false),
            Some("CommandOrControl+Alt+Space".into())
        );
        assert_eq!(
            keystroke_to_accelerator("ArrowLeft", true, false, false, true),
            Some("CommandOrControl+Shift+Left".into())
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            keystroke_to_accelerator("k", false, true, false, false),
            Some("Super+K".into())
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            keystroke_to_accelerator("k", true, true, false, false),
            Some("CommandOrControl+Super+K".into())
        );
    }

    #[test]
    fn conflict_detection_blocks_reserved_duplicate_bare_and_malformed_bindings() {
        let bindings = GlobalShortcutBindingsModel::default();
        assert!(
            validate_binding_candidate("playPause", "CommandOrControl+K", &bindings)
                .unwrap_err()
                .contains("命令面板")
        );
        assert!(
            validate_binding_candidate("playPause", "Ctrl+W", &bindings)
                .unwrap_err()
                .contains("关闭窗口")
        );
        assert!(
            validate_binding_candidate("playPause", "CommandOrControl+Alt+Up", &bindings)
                .unwrap_err()
                .contains("增加音量")
        );
        // Bare non-Fn keys, out-of-range Fn keys, dangling '+', modifier-only, and unknown keys are rejected.
        for bad in [
            "A",
            "Space",
            "F0",
            "F25",
            "CommandOrControl+",
            "CommandOrControl",
            "InvalidKeyFoo",
        ] {
            assert!(
                validate_binding_candidate("playPause", bad, &bindings).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
        assert!(validate_binding_candidate("playPause", "F8", &bindings).is_ok());
        assert!(validate_binding_candidate("playPause", "Super+K", &bindings).is_ok());
        assert!(validate_binding_candidate("playPause", "CommandOrControl+Alt+Space", &bindings).is_ok());
        assert!(validate_binding_candidate("playPause", "Ctrl+Shift+P", &bindings).is_ok());

        // Canonical equivalence ignores alias/case/modifier-order differences.
        assert!(accelerators_equivalent(
            "Alt+Control+ArrowUp",
            "CommandOrControl+Alt+Up"
        ));
        assert!(!accelerators_equivalent(
            "Super+Alt+Up",
            "CommandOrControl+Alt+Up"
        ));
    }

    #[test]
    fn hotkey_status_summary_covers_disabled_ok_and_failed_states() {
        let (tone, msg) = hotkey_status_summary(false, &[]);
        assert_eq!(tone, HotkeyStatusTone::Idle);
        assert!(msg.contains("全局快捷键已关闭"));

        let statuses = vec![
            ShortcutStatusViewModel {
                id: "volumeUp".into(),
                accelerator: "CommandOrControl+Alt+Up".into(),
                action: "volumeUp".into(),
                label: "增加音量".into(),
                enabled: true,
                registered: true,
                error: None,
            },
            ShortcutStatusViewModel {
                id: "MediaStop".into(),
                accelerator: "MediaStop".into(),
                action: "pause".into(),
                label: "停止（媒体键）".into(),
                enabled: false,
                registered: false,
                error: None,
            },
        ];
        let (tone, msg) = hotkey_status_summary(true, &statuses);
        assert_eq!(tone, HotkeyStatusTone::Ok);
        assert_eq!(msg, "快捷键状态：1 项已注册，1 项已关闭。");

        let mut failed = statuses.clone();
        failed[0].registered = false;
        failed[0].error = Some("已被其他程序占用".into());
        let (tone, msg) = hotkey_status_summary(true, &failed);
        assert_eq!(tone, HotkeyStatusTone::Failed);
        assert!(msg.contains("1 项注册失败"));
        assert!(msg.contains("已被其他程序占用"));
    }
}
