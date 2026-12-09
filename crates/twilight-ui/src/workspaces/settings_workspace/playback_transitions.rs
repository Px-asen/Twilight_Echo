use super::super::WorkspacePalette;
use super::{SettingsPageView, helpers::SectionColors, types::PlaybackSettingsCommand as Command};
use crate::controls::{
    BohrButton, BohrButtonSize, BohrButtonVariant, BohrSelect, BohrSwitch, BohrSwitchSize,
    SelectOption,
};
use crate::icons::prime_icon;
use crate::overlays::ModalDialogShell;
use gpui::prelude::FluentBuilder as _;
use gpui::{App, FontWeight, SharedString, Window, anchored, deferred, div, point, prelude::*, px, rgb, rgba};
use serde::Deserialize;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AutoMixStemPackView {
    cpu: bool,
    gpu: bool,
    gpu_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AutoMixStemCapabilitiesView {
    status: String,
    cpu: bool,
    gpu: bool,
    packs: Vec<AutoMixStemPackView>,
    reason: Option<String>,
}

impl Default for AutoMixStemCapabilitiesView {
    fn default() -> Self {
        Self {
            status: "missing".into(),
            cpu: false,
            gpu: false,
            packs: Vec::new(),
            reason: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AutoMixStemInstallStatusView {
    phase: String,
    completed_bytes: u64,
    total_bytes: u64,
    file_name: Option<String>,
    reason: Option<String>,
}

impl Default for AutoMixStemInstallStatusView {
    fn default() -> Self {
        Self {
            phase: "idle".into(),
            completed_bytes: 0,
            total_bytes: 0,
            file_name: None,
            reason: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AutoMixSnapshotView {
    mode: String,
    stem_mode: String,
    stem_device: String,
    stem_cache_mib: u32,
    phase: String,
    reason: String,
    strategy: String,
    duration_seconds: f64,
    stem_enhanced: bool,
    capabilities: AutoMixStemCapabilitiesView,
    stem_checking: bool,
    install_status: AutoMixStemInstallStatusView,
    stem_cache_bytes: u64,
}

impl Default for AutoMixSnapshotView {
    fn default() -> Self {
        Self {
            mode: "off".into(),
            stem_mode: "auto".into(),
            stem_device: "auto".into(),
            stem_cache_mib: 512,
            phase: "off".into(),
            reason: String::new(),
            strategy: String::new(),
            duration_seconds: 0.0,
            stem_enhanced: false,
            capabilities: AutoMixStemCapabilitiesView::default(),
            stem_checking: false,
            install_status: AutoMixStemInstallStatusView::default(),
            stem_cache_bytes: 0,
        }
    }
}

struct AutoMixTransitionUiState {
    dj_dialog_open: bool,
    install_dialog_open: bool,
    enable_stems_after_install: bool,
    selecting_zip: bool,
    poll_active: Arc<AtomicBool>,
    keep_polling: Arc<AtomicBool>,
}

impl Default for AutoMixTransitionUiState {
    fn default() -> Self {
        Self {
            dj_dialog_open: false,
            install_dialog_open: false,
            enable_stems_after_install: true,
            selecting_zip: false,
            poll_active: Arc::new(AtomicBool::new(false)),
            keep_polling: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl SettingsPageView {
    fn transition_select(
        &self,
        key: &'static str,
        value: &str,
        choices: &[(&str, &str)],
        width: f32,
    ) -> impl IntoElement {
        let toggle = self.actions.on_playback.clone();
        let choose = self.actions.on_playback.clone();
        BohrSelect::new(
            format!("settings-transition-{key}"),
            value.to_owned(),
            choices
                .iter()
                .map(|(id, label)| SelectOption::new(id.to_string(), label.to_string()))
                .collect(),
        )
        .settings_style()
        .w(px(width))
        .disabled(self.model.playback.pending || !self.model.playback.engine_available)
        .open(self.model.playback.menu.as_deref() == Some(key))
        .on_toggle(move |open, w, cx| {
            if let Some(cb) = &toggle {
                cb(Command::Menu(key.into(), open), w, cx)
            }
        })
        .on_select(move |value, w, cx| {
            if let Some(cb) = &choose {
                cb(Command::Select(key.into(), value.to_string()), w, cx)
            }
        })
    }

    pub(super) fn playback_transitions(
        &self,
        pal: &WorkspacePalette,
        sc: &SectionColors,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Div {
        let m = &self.model.playback;
        let t = &m.transitions;
        let group = "playback-transitions";
        let state = window.use_keyed_state(group, cx, |_, cx| {
            (false, None::<u64>, cx.focus_handle().tab_stop(true))
        });
        if self.model.active_anchor.as_deref().is_some_and(|id| {
            matches!(
                id,
                "playback-transitions"
                    | "autoMixMode"
                    | "autoMixStemMode"
                    | "autoMixStemDevice"
                    | "autoMixStemCacheMiB"
                    | "gapless"
                    | "bpm-analysis"
                    | "playback-policy"
            )
        }) && state.read(cx).1 != Some(self.model.anchor_revision)
        {
            state.update(cx, |s, _| {
                *s = (true, Some(self.model.anchor_revision), s.2.clone())
            });
        }

        let locale = crate::ActiveLocaleState::current(cx);
        let copy = &m.recovery.copy;
        let tr = |key: &str, fallback: &str| -> String {
            copy.get(key)
                .filter(|v| !v.is_empty())
                .cloned()
                .unwrap_or_else(|| fallback.to_owned())
        };

        let snap: AutoMixSnapshotView = copy
            .get("automix.snapshot")
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default();

        let effective_mode = match snap.mode.as_str() {
            "natural" => "natural",
            "dj" => "dj",
            _ => "off",
        };
        let mode_label = match effective_mode {
            "natural" => crate::l(locale, "自然", "Natural"),
            "dj" => "DJ",
            _ => crate::l(locale, "关闭", "Off"),
        };

        let ui_state = window.use_keyed_state("playback-transitions-automix-ui", cx, |_, _| {
            AutoMixTransitionUiState::default()
        });
        let (dj_dialog_open, install_dialog_open, enable_after_install, selecting_zip, poll_active, keep_polling) = {
            let s = ui_state.read(cx);
            (
                s.dj_dialog_open,
                s.install_dialog_open,
                s.enable_stems_after_install,
                s.selecting_zip,
                Arc::clone(&s.poll_active),
                Arc::clone(&s.keep_polling),
            )
        };

        let install_phase = snap.install_status.phase.as_str();
        let backend_installing = matches!(install_phase, "checking" | "extracting" | "verifying");
        keep_polling.store(backend_installing, Ordering::Release);
        if backend_installing && !poll_active.swap(true, Ordering::AcqRel) {
            let poll_cb = self.actions.on_playback.clone();
            let poll_flag = Arc::clone(&poll_active);
            let keep_flag = Arc::clone(&keep_polling);
            window
                .spawn(cx, async move |async_cx| {
                    while keep_flag.load(Ordering::Acquire) {
                        async_cx
                            .background_executor()
                            .timer(Duration::from_millis(400))
                            .await;
                        if !keep_flag.load(Ordering::Acquire) {
                            break;
                        }
                        let ok = async_cx
                            .update(|w, cx| {
                                if let Some(cb) = &poll_cb {
                                    cb(Command::Refresh, w, cx);
                                }
                            })
                            .is_ok();
                        if !ok {
                            break;
                        }
                    }
                    poll_flag.store(false, Ordering::Release);
                })
                .detach();
        }

        let stem_installing = selecting_zip || backend_installing;
        let stem_install_text = if selecting_zip || install_phase == "selecting" {
            tr(
                "automix.stems.install.selecting",
                crate::l(locale, "请选择分轨包 ZIP…", "Select stem pack ZIP…"),
            )
        } else {
            match install_phase {
                "checking" => tr(
                    "automix.stems.install.checking",
                    crate::l(locale, "正在检查分轨包和可用空间…", "Checking stem pack and free space…"),
                ),
                "extracting" => {
                    let base = tr(
                        "automix.stems.install.extracting",
                        crate::l(locale, "正在解压分轨包", "Extracting stem pack"),
                    );
                    if let Some(pct) = snap
                        .install_status
                        .completed_bytes
                        .saturating_mul(100)
                        .checked_div(snap.install_status.total_bytes)
                    {
                        let pct = pct.min(100);
                        format!("{base} {pct}%")
                    } else {
                        base
                    }
                }
                "verifying" => tr(
                    "automix.stems.install.verifying",
                    crate::l(locale, "正在校验文件并检测 GPU / CPU…", "Verifying files and probing GPU / CPU…"),
                ),
                "ready" => tr(
                    "automix.stems.install.ready",
                    crate::l(
                        locale,
                        "分轨包安装完成，请选择计算设备并开启分轨增强。",
                        "Stem pack installed. Choose a compute device and enable stem enhancement.",
                    ),
                ),
                "cancelled" => tr(
                    "automix.stems.install.cancelled",
                    crate::l(locale, "已取消安装。", "Installation cancelled."),
                ),
                "failed" => {
                    let reason = snap.install_status.reason.as_deref().unwrap_or("io");
                    tr(
                        &format!("automix.stems.install.error.{reason}"),
                        crate::l(
                            locale,
                            "安装失败：无法读取 ZIP 或写入安装目录，请检查文件和磁盘后重试。",
                            "Installation failed: unable to read the ZIP or write to the install folder. Check the file and disk space, then retry.",
                        ),
                    )
                }
                _ => String::new(),
            }
        };

        let attention = if stem_installing {
            if stem_install_text.is_empty() {
                crate::l(locale, "正在安装分轨包…", "Installing stem pack…").to_string()
            } else {
                stem_install_text.clone()
            }
        } else if install_phase == "failed" {
            stem_install_text.clone()
        } else {
            String::new()
        };

        let open = state.read(cx).0;
        let focus = state.read(cx).2.clone();
        let mouse = state.clone();
        let keyboard = state.clone();
        let summary = if locale.is_en() {
            format!(
                "Gapless {} · Crossfade {} s · AutoMix {mode_label}",
                if t.gapless { "On" } else { "Off" },
                t.crossfade_seconds
            )
        } else {
            format!(
                "无缝播放已{} · 淡化 {} 秒 · AutoMix {mode_label}",
                if t.gapless { "开启" } else { "关闭" },
                t.crossfade_seconds
            )
        };
        let header = div()
            .on_children_prepainted(|bounds, _, cx| {
                crate::audit::record("settings-playback-transitions".into(), bounds, cx)
            })
            .id("settings-playback-transitions")
            .track_focus(&focus)
            .cursor_pointer()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::l(locale, "歌曲衔接", "Transitions")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(19.2))
                            .text_color(sc.muted)
                            .child(summary),
                    )
                    .when(!attention.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(19.2))
                                .text_color(if install_phase == "failed" {
                                    rgb(0xfca5a5).into()
                                } else {
                                    pal.primary
                                })
                                .child(attention.clone()),
                        )
                    }),
            )
            .child(prime_icon(
                if open { "chevron-up" } else { "chevron-down" },
                px(14.),
                sc.muted,
            ))
            .on_click(move |_, w, cx| {
                mouse.update(cx, |s, _| s.0 = !s.0);
                w.refresh()
            })
            .on_key_down(move |e, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    keyboard.update(cx, |s, _| s.0 = !s.0);
                    cx.stop_propagation();
                    w.refresh()
                }
            });
        let card = div()
            .border_1()
            .border_color(sc.border_c)
            .rounded(px(14.))
            .bg(if sc.dark {
                rgba(0xffffff08)
            } else {
                rgba(0x00000008)
            })
            .text_color(sc.ink)
            .child(header);
        if !open {
            return self.target(group, card.child(self.disclosure(group,None)));
        }

        let disabled = m.pending || !m.engine_available;
        let cb = self.actions.on_playback.clone();
        let text = t.crossfade_seconds.to_string();
        let editor = window.use_keyed_state("settings-crossfade-seconds", cx, |w, cx| {
            crate::settings_text_input::SettingsTextInput::new(
                "settings-crossfade-seconds".into(),
                text.clone(),
                w,
                cx,
            )
        });
        editor.update(cx, |e, _| {
            e.configure_decimal_number(
                &text,
                (0., 12., 0.5),
                disabled,
                cb.map(|cb| {
                    Rc::new(move |v: String, w: &mut Window, cx: &mut App| {
                        if let Ok(n) = v.parse() {
                            cb(Command::CrossfadeSeconds(n), w, cx)
                        }
                    }) as _
                }),
            )
        });

        let row_copy = |title: &str, lines: Vec<(String, Option<gpui::Hsla>)>, controls: gpui::AnyElement| {
            let mut copy_col = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(21.))
                        .child(title.to_string()),
                );
            for (line, color_override) in lines {
                if !line.is_empty() {
                    copy_col = copy_col.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(20.4))
                            .text_color(color_override.unwrap_or_else(|| sc.muted.into()))
                            .child(line),
                    );
                }
            }
            div()
                .w_full()
                .px(px(16.))
                .py(px(14.))
                .flex()
                .items_center()
                .gap(px(24.))
                .child(copy_col)
                .child(controls)
        };
        let row = |title: &str, help: String, controls: gpui::AnyElement| {
            row_copy(title, vec![(help, None)], controls)
        };

        // --- Row 1: Twilight AutoMix (`autoMixMode`) ---
        let automix_status_text = copy
            .get("automix.statusText")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_default();
        let mut automix_lines = vec![
            (
                crate::l(
                    locale,
                    "自然模式保留歌曲内容；DJ 模式加入更长对拍和退出效果。",
                    "Natural mode preserves the song; DJ mode adds longer beat-matched transitions and outros.",
                )
                .to_string(),
                None,
            ),
            (
                crate::l(
                    locale,
                    "AutoMix 已开放试用。分轨增强需要另外安装分轨包；请先选择模式，再开始播放队列。",
                    "AutoMix is available in preview. Stem enhancement requires a separate stem pack; choose a mode before starting the queue.",
                )
                .to_string(),
                None,
            ),
        ];
        if !automix_status_text.is_empty() {
            automix_lines.push((automix_status_text, Some(sc.ink.into())));
        }
        let install_ui_open = ui_state.clone();
        let initial_enable_after = snap.stem_mode != "off";
        let dj_ui = ui_state.clone();
        let am_toggle = self.actions.on_playback.clone();
        let am_choose = self.actions.on_playback.clone();
        let current_mode_owned = effective_mode.to_owned();
        let automix_mode_controls = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
            .child(
                BohrButton::new(
                    "settings-automix-install-pack",
                    tr(
                        "automix.stems.install.button",
                        crate::l(locale, "安装分轨包…", "Install Stem Pack…"),
                    ),
                )
                .variant(BohrButtonVariant::Secondary)
                .size(BohrButtonSize::Field)
                .disabled(stem_installing)
                .on_click(move |_, w, cx| {
                    install_ui_open.update(cx, |s, _| {
                        s.enable_stems_after_install = initial_enable_after;
                        s.install_dialog_open = true;
                    });
                    w.refresh();
                }),
            )
            .child(
                BohrSelect::new(
                    "settings-transition-autoMixMode",
                    effective_mode.to_owned(),
                    vec![
                        SelectOption::new("off", crate::l(locale, "关闭", "Off")),
                        SelectOption::new("natural", crate::l(locale, "自然", "Natural")),
                        SelectOption::new("dj", "DJ"),
                    ],
                )
                .settings_style()
                .w(px(120.))
                .disabled(m.pending)
                .open(m.menu.as_deref() == Some("autoMixMode"))
                .on_toggle(move |open, w, cx| {
                    if let Some(cb) = &am_toggle {
                        cb(Command::Menu("autoMixMode".into(), open), w, cx);
                    }
                })
                .on_select(move |val, w, cx| {
                    let chosen = val.as_ref();
                    if chosen == "dj" && current_mode_owned != "dj" {
                        if let Some(cb) = &am_choose {
                            cb(Command::Menu("autoMixMode".into(), false), w, cx);
                        }
                        dj_ui.update(cx, |s, _| s.dj_dialog_open = true);
                        w.refresh();
                    } else if let Some(cb) = &am_choose {
                        cb(Command::Select("autoMixMode".into(), chosen.to_string()), w, cx);
                    }
                }),
            );

        // --- Row 2: Stem Enhancement (`autoMixStemMode`) ---
        let stem_available =
            snap.capabilities.status == "ready" && (snap.capabilities.cpu || snap.capabilities.gpu);
        let stem_device_available = match snap.stem_device.as_str() {
            "gpu" => snap.capabilities.gpu,
            "cpu" => snap.capabilities.cpu,
            _ => stem_available,
        };
        let stem_enabled = snap.stem_mode != "off" && stem_device_available;
        let stem_detection_text = if snap.stem_checking {
            tr(
                "automix.stems.checking",
                crate::l(locale, "正在检测分轨器和计算设备…", "Detecting stem separator and compute devices…"),
            )
        } else if snap.capabilities.status == "missing" {
            tr(
                "automix.stems.missing",
                crate::l(
                    locale,
                    "未检测到分轨器。点击上方“安装分轨包”选择 ZIP，安装后可选择 GPU / CPU。",
                    "No stem separator found. Click \"Install Stem Pack\" above to select a ZIP, then choose GPU / CPU.",
                ),
            )
        } else if snap.capabilities.status == "unavailable" {
            let reason = snap
                .capabilities
                .reason
                .as_deref()
                .unwrap_or("runtime_unavailable");
            tr(
                &format!("automix.stems.{reason}"),
                crate::l(
                    locale,
                    "分轨器运行检测失败，请检查增强包后重新检测。",
                    "Stem separator runtime check failed. Check the pack and re-detect.",
                ),
            )
        } else if !stem_device_available {
            tr(
                "automix.stems.deviceUnavailable",
                crate::l(
                    locale,
                    "已保存的计算设备当前不可用，请选择可用设备。",
                    "Saved compute device is currently unavailable. Choose an available device.",
                ),
            )
        } else if !snap.capabilities.gpu {
            tr(
                "automix.stems.cpuReady",
                crate::l(
                    locale,
                    "已检测到分轨器 · CPU 可用，GPU 不可用",
                    "Stem separator detected · CPU available, GPU unavailable",
                ),
            )
        } else {
            let base = tr(
                "automix.stems.gpuReady",
                crate::l(
                    locale,
                    "已检测到分轨器 · GPU / CPU 可用",
                    "Stem separator detected · GPU / CPU available",
                ),
            );
            let mut gpu_names: Vec<String> = Vec::new();
            for p in &snap.capabilities.packs {
                if let Some(name) = p.gpu_name.as_deref().map(str::trim).filter(|s| !s.is_empty())
                    && !gpu_names.iter().any(|n| n == name)
                {
                    gpu_names.push(name.to_owned());
                }
            }
            if gpu_names.is_empty() {
                base
            } else {
                format!("{base} · {}", gpu_names.join(", "))
            }
        };

        let mut stem_lines: Vec<(String, Option<gpui::Hsla>)> = vec![
            (
                tr(
                    "automix.stems.description",
                    crate::l(
                        locale,
                        "开启后使用人声和贝斯分轨辅助交接；关闭或准备未完成时使用基础 AutoMix。",
                        "Use vocal and bass stems for transitions when enabled; falls back to basic AutoMix if disabled or not ready.",
                    ),
                ),
                None,
            ),
            (stem_detection_text, None),
        ];
        if stem_enabled {
            stem_lines.push((
                tr(
                    "automix.stems.resourceNotice",
                    crate::l(
                        locale,
                        "分轨增强会使用内存处理音频；使用 GPU 时还会占用显存。占用量取决于音频和计算设备，可随时关闭分轨增强。",
                        "Stem enhancement uses system memory (and VRAM on GPU) while processing audio. Usage depends on audio and device; you can turn it off anytime.",
                    ),
                ),
                None,
            ));
        }
        if !stem_install_text.is_empty() {
            stem_lines.push((
                stem_install_text.clone(),
                if install_phase == "failed" {
                    Some(rgb(0xfca5a5).into())
                } else {
                    None
                },
            ));
        }
        if stem_installing
            && let Some(ref file_name) = snap.install_status.file_name
        {
            stem_lines.push((file_name.clone(), None));
        }

        let cancel_cb = self.actions.on_playback.clone();
        let probe_cb = self.actions.on_playback.clone();
        let stem_switch_cb = self.actions.on_playback.clone();
        let mut stem_controls = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0();
        if stem_installing && !selecting_zip && install_phase != "selecting" {
            stem_controls = stem_controls.child(
                BohrButton::new(
                    "settings-automix-stem-cancel",
                    tr(
                        "automix.stems.install.cancel",
                        crate::l(locale, "取消安装", "Cancel installation"),
                    ),
                )
                .variant(BohrButtonVariant::Secondary)
                .size(BohrButtonSize::Field)
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &cancel_cb {
                        cb(
                            Command::Select("autoMixStemInstallCancel".into(), String::new()),
                            w,
                            cx,
                        );
                    }
                }),
            );
        }
        stem_controls = stem_controls
            .child(
                BohrButton::new(
                    "settings-automix-stem-refresh",
                    tr(
                        "automix.stems.refresh",
                        crate::l(locale, "重新检测", "Re-detect"),
                    ),
                )
                .variant(BohrButtonVariant::Secondary)
                .size(BohrButtonSize::Field)
                .disabled(m.pending || snap.stem_checking || stem_installing)
                .on_click(move |_, w, cx| {
                    if let Some(cb) = &probe_cb {
                        cb(
                            Command::Select("autoMixStemProbe".into(), String::new()),
                            w,
                            cx,
                        );
                    }
                }),
            )
            .child(
                BohrSwitch::new("settings-automix-stem-toggle", stem_enabled)
                    .size(BohrSwitchSize::Md)
                    .settings_style()
                    .disabled(m.pending || snap.stem_checking || !stem_device_available)
                    .on_toggle(move |on, w, cx| {
                        if let Some(cb) = &stem_switch_cb {
                            cb(
                                Command::Select(
                                    "autoMixStemMode".into(),
                                    if on { "auto" } else { "off" }.into(),
                                ),
                                w,
                                cx,
                            );
                        }
                    }),
            );

        let mut stem_row = row_copy(
            &tr(
                "automix.stems.title",
                crate::l(locale, "分轨增强", "Stem Enhancement"),
            ),
            stem_lines,
            stem_controls.into_any_element(),
        );
        if install_phase == "extracting" {
            let ratio = if snap.install_status.total_bytes > 0 {
                (snap.install_status.completed_bytes as f32
                    / snap.install_status.total_bytes as f32)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            stem_row = div().flex().flex_col().child(stem_row).child(
                div().px(px(16.)).pb(px(12.)).child(
                    div()
                        .w_full()
                        .max_w(px(320.))
                        .h(px(6.))
                        .rounded(px(3.))
                        .bg(sc.border_c)
                        .overflow_hidden()
                        .child(div().h_full().w(gpui::relative(ratio)).bg(pal.primary)),
                ),
            );
        }

        // --- Row 3: Stem Compute Device (`autoMixStemDevice`) ---
        let mut disabled_dev_opts: Vec<SharedString> = Vec::new();
        if !snap.capabilities.gpu {
            disabled_dev_opts.push("gpu".into());
        }
        if !snap.capabilities.cpu {
            disabled_dev_opts.push("cpu".into());
        }
        let dev_toggle = self.actions.on_playback.clone();
        let dev_choose = self.actions.on_playback.clone();
        let stem_device_select = BohrSelect::new(
            "settings-transition-autoMixStemDevice",
            snap.stem_device.clone(),
            vec![
                SelectOption::new(
                    "auto",
                    tr(
                        "automix.stems.deviceAuto",
                        crate::l(locale, "自动（优先 GPU）", "Auto (prefer GPU)"),
                    ),
                ),
                SelectOption::new("gpu", "GPU"),
                SelectOption::new("cpu", "CPU"),
            ],
        )
        .settings_style()
        .w(px(180.))
        .disabled(m.pending || !stem_available || snap.stem_checking)
        .disabled_options(disabled_dev_opts)
        .open(m.menu.as_deref() == Some("autoMixStemDevice"))
        .on_toggle(move |open, w, cx| {
            if let Some(cb) = &dev_toggle {
                cb(Command::Menu("autoMixStemDevice".into(), open), w, cx);
            }
        })
        .on_select(move |val, w, cx| {
            if let Some(cb) = &dev_choose {
                cb(
                    Command::Select("autoMixStemDevice".into(), val.to_string()),
                    w,
                    cx,
                );
            }
        });

        // --- Row 4: Stem Cache Capacity (`autoMixStemCacheMiB`) ---
        let cache_toggle = self.actions.on_playback.clone();
        let cache_choose = self.actions.on_playback.clone();
        let clear_cache_cb = self.actions.on_playback.clone();
        let cache_desc = {
            let base = tr(
                "automix.stems.cache.description",
                crate::l(
                    locale,
                    "复用已完成的分轨。按最近使用顺序清理；关闭后不保留声部缓存。",
                    "Reuse completed stems. Cleaned up by least recently used; disables stem caching when off.",
                ),
            );
            if snap.stem_cache_bytes > 0 {
                if locale.is_en() {
                    format!(
                        "{base}\nCurrent cache usage: {:.1} MiB",
                        snap.stem_cache_bytes as f64 / (1024.0 * 1024.0)
                    )
                } else {
                    format!(
                        "{base}\n当前缓存占用：{:.1} MiB",
                        snap.stem_cache_bytes as f64 / (1024.0 * 1024.0)
                    )
                }
            } else {
                base
            }
        };
        let mut cache_controls = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0();
        if snap.stem_cache_bytes > 0 {
            cache_controls = cache_controls.child(
                BohrButton::new(
                    "settings-automix-stem-cache-clear",
                    crate::l(locale, "清空缓存", "Clear cache"),
                )
                    .variant(BohrButtonVariant::Secondary)
                    .size(BohrButtonSize::Field)
                    .disabled(m.pending)
                    .on_click(move |_, w, cx| {
                        if let Some(cb) = &clear_cache_cb {
                            cb(
                                Command::Select("autoMixStemCacheClear".into(), String::new()),
                                w,
                                cx,
                            );
                        }
                    }),
            );
        }
        cache_controls = cache_controls.child(
            BohrSelect::new(
                "settings-transition-autoMixStemCacheMiB",
                snap.stem_cache_mib.to_string(),
                vec![
                    SelectOption::new(
                        "0",
                        tr("automix.stems.off", crate::l(locale, "关闭", "Off")),
                    ),
                    SelectOption::new("256", "256 MiB"),
                    SelectOption::new("512", "512 MiB"),
                    SelectOption::new("1024", "1024 MiB"),
                    SelectOption::new("2048", "2048 MiB"),
                ],
            )
            .settings_style()
            .w(px(140.))
            .disabled(m.pending)
            .open(m.menu.as_deref() == Some("autoMixStemCacheMiB"))
            .on_toggle(move |open, w, cx| {
                if let Some(cb) = &cache_toggle {
                    cb(Command::Menu("autoMixStemCacheMiB".into(), open), w, cx);
                }
            })
            .on_select(move |val, w, cx| {
                if let Some(cb) = &cache_choose {
                    cb(
                        Command::Select("autoMixStemCacheMiB".into(), val.to_string()),
                        w,
                        cx,
                    );
                }
            }),
        );

        let switch = self.actions.on_playback.clone();
        let bpm = self.actions.on_toggle_bool.clone();
        let gapless_controls = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(14.))
            .max_w(px(480.))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(sc.muted)
                    .child(crate::l(locale, "交叉淡入淡出 (秒)", "Crossfade (s)"))
                    .child(
                        div()
                            .w(px(56.))
                            .h(px(36.))
                            .px(px(10.))
                            .border_1()
                            .border_color(sc.border_c)
                            .rounded(px(10.))
                            .bg(sc.inner_bg)
                            .child(editor),
                    ),
            )
            .child(self.transition_select(
                "crossfadeCurve",
                &t.crossfade_curve,
                &[
                    ("linear", crate::l(locale, "线性", "Linear")),
                    ("equal-power", crate::l(locale, "等功率", "Equal-power")),
                ],
                144.,
            ))
            .child(self.transition_select(
                "crossfadeContent",
                &t.crossfade_content,
                &[
                    ("conservative", crate::l(locale, "保留同专辑与短曲边界", "Keep same-album & short track boundaries")),
                    ("all", crate::l(locale, "允许同专辑与短曲淡化", "Allow crossfade within albums & short tracks")),
                    ("live", crate::l(locale, "现场内容：保留边界", "Live recordings: keep boundaries")),
                ],
                144.,
            ))
            .child(
                BohrSwitch::new("settings-gapless", t.gapless)
                    .size(BohrSwitchSize::Md)
                    .settings_style()
                    .disabled(disabled)
                    .on_toggle(move |on, w, cx| {
                        if let Some(cb) = &switch {
                            cb(Command::Gapless(on), w, cx)
                        }
                    }),
            );
        let mut gapless_help = crate::l(
            locale,
            "同格式专辑连续播放时尝试无缝衔接；crossfade 会关闭 true gapless\n交叉淡化会改变 PCM 信号。等功率曲线仍可能削波；CUE、未知时长和变速播放始终保留边界。",
            "Attempt gapless playback across matching-format album tracks; crossfade disables true gapless.\nCrossfading modifies the PCM signal and equal-power curves may still clip; CUE sheets, unknown durations, and speed-adjusted playback always preserve boundaries.",
        )
        .to_string();
        if !t.crossfade_status.is_empty() {
            gapless_help.push('\n');
            gapless_help.push_str(&t.crossfade_status);
        }
        let mut policy_controls = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(14.))
            .max_w(px(480.))
            .flex_shrink_0()
            .child(self.transition_select(
                "playbackPolicy",
                &t.playback_policy,
                &[
                    ("bit-perfect-first", crate::l(locale, "原样优先", "Bit-perfect first")),
                    ("continuity-first", crate::l(locale, "连续优先", "Continuity first")),
                ],
                150.,
            ));
        let mut policy_help = crate::l(
            locale,
            "原样优先保留来源格式；连续优先将 PCM 统一为双声道 Float32，允许重采样，不保证 bit-perfect。DSD 单独切换。",
            "Bit-perfect first preserves source formats; Continuity first normalizes PCM to stereo Float32 with resampling allowed (not bit-perfect). DSD switches separately.",
        )
        .to_string();
        if t.playback_policy == "continuity-first" {
            if locale.is_en() {
                policy_help.push_str(&format!(
                    "\nTarget: {} Hz / 32 bit / 2 ch. Requires Auto channel routing and PCM-to-DSD off; switching policies reopens output while keeping playback position.",
                    t.continuity_sample_rate
                ));
            } else {
                policy_help.push_str(&format!(
                    "\n目标：{} Hz / 32 bit / 2 声道。需自动声道路由并关闭 PCM 转 DSD；切换策略会保留进度重新打开输出。",
                    t.continuity_sample_rate
                ));
            }
            policy_controls = policy_controls.child(self.transition_select(
                "continuitySampleRate",
                &t.continuity_sample_rate.to_string(),
                &[
                    ("44100", "44.1 kHz"),
                    ("48000", "48 kHz"),
                    ("96000", "96 kHz"),
                ],
                130.,
            ));
        }
        if !t.continuity_status.is_empty() {
            policy_help.push('\n');
            policy_help.push_str(&t.continuity_status);
        }
        let mut body = div()
            .p(px(16.))
            .border_t_1()
            .border_color(sc.border_c)
            .child(
                div()
                    .mt(px(4.))
                    .mb(px(16.))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .text_color(sc.muted)
                    .child(crate::l(
                        locale,
                        "想让歌曲之间更连贯，或尝试自动混音时，再调整这些选项。无缝播放、淡化与 AutoMix 分别配置。",
                        "Adjust these options for smoother track transitions or AutoMix. Gapless, crossfade, and AutoMix are configured independently.",
                    )),
            )
            .child(self.target(
                "autoMixMode",
                row_copy(
                    "Twilight AutoMix",
                    automix_lines,
                    automix_mode_controls.into_any_element(),
                ),
            ))
            .child(div().h(px(1.)).bg(sc.border_c))
            .child(self.target("autoMixStemMode", stem_row))
            .child(div().h(px(1.)).bg(sc.border_c))
            .child(self.target(
                "autoMixStemDevice",
                row(
                    &tr(
                        "automix.stems.device",
                        crate::l(locale, "分轨计算设备", "Stem Compute Device"),
                    ),
                    tr(
                        "automix.stems.deviceDescription",
                        crate::l(
                            locale,
                            "自动优先使用 GPU，显存不足时回退 CPU；指定 GPU 时失败会使用基础 AutoMix。已有分轨缓存可直接复用。",
                            "Auto prefers GPU and falls back to CPU on low VRAM; if a specific GPU fails, basic AutoMix is used. Existing stem caches are reused.",
                        ),
                    ),
                    stem_device_select.into_any_element(),
                ),
            ))
            .child(div().h(px(1.)).bg(sc.border_c))
            .child(self.target(
                "autoMixStemCacheMiB",
                row(
                    &tr(
                        "automix.stems.cache.title",
                        crate::l(locale, "分轨缓存容量", "Stem Cache Capacity"),
                    ),
                    cache_desc,
                    cache_controls.into_any_element(),
                ),
            ))
            .child(div().h(px(1.)).bg(sc.border_c))
            .child(self.target(
                "gapless",
                row(
                    crate::l(locale, "无缝播放", "Gapless Playback"),
                    gapless_help,
                    gapless_controls.into_any_element(),
                ),
            ))
            .child(div().h(px(1.)).bg(sc.border_c))
            .child(self.target(
                "bpm-analysis",
                row(
                    crate::l(locale, "BPM 自动分析", "Automatic BPM Analysis"),
                    crate::l(
                        locale,
                        "首次播放本地歌曲时在后台分析节拍，并保存结果供下次使用。",
                        "Analyze tempo in the background on first playback of local tracks and save the result for future sessions.",
                    )
                    .into(),
                    BohrSwitch::new("settings-transition-bpm", self.model.auto_analyze_bpm)
                        .size(BohrSwitchSize::Md)
                        .settings_style()
                        .on_toggle(move |on, w, cx| {
                            if let Some(cb) = &bpm {
                                cb("autoAnalyzeBpm", on, w, cx)
                            }
                        })
                        .into_any_element(),
                ),
            ))
            .child(
                div()
                    .mt(px(24.))
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::l(locale, "连续播放策略", "Continuous Playback Policy")),
            )
            .child(self.target(
                "playback-policy",
                row(
                    crate::l(locale, "连续播放策略", "Continuous Playback Policy"),
                    policy_help,
                    policy_controls.into_any_element(),
                ),
            ))
            .when(!m.error.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(0xfca5a5))
                        .child(m.error.clone()),
                )
            });

        let viewport = window.viewport_size();

        if dj_dialog_open {
            let dismiss_ui = ui_state.clone();
            let cancel_ui = ui_state.clone();
            let confirm_ui = ui_state.clone();
            let confirm_cb = self.actions.on_playback.clone();
            let dj_modal = ModalDialogShell::new("settings-automix-dj-modal")
                .title(tr(
                    "automix.djNotice.title",
                    crate::l(locale, "开启 DJ 模式？", "Enable DJ mode?"),
                ))
                .width(px(480.))
                .on_dismiss(move |w, cx| {
                    dismiss_ui.update(cx, |s, _| s.dj_dialog_open = false);
                    w.refresh();
                })
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(21.))
                        .text_color(sc.muted)
                        .child(tr(
                            "automix.djNotice.description",
                            crate::l(
                                locale,
                                "DJ 模式可能为了对拍和过渡，大幅跳过歌曲的开头或结尾，并让两首歌曲较长时间重叠混音。若希望保留更多歌曲内容，请选择自然模式。",
                                "DJ mode may skip large portions of intros/outros for beatmatching and blend two tracks for longer periods. Choose Natural mode to preserve more of each track.",
                            ),
                        )),
                )
                .footer(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            BohrButton::new(
                                "settings-automix-dj-cancel",
                                tr("automix.notice.cancel", crate::l(locale, "取消", "Cancel")),
                            )
                            .variant(BohrButtonVariant::Secondary)
                            .size(BohrButtonSize::Field)
                            .disabled(m.pending)
                            .on_click(move |_, w, cx| {
                                cancel_ui.update(cx, |s, _| s.dj_dialog_open = false);
                                w.refresh();
                            }),
                        )
                        .child(
                            BohrButton::new(
                                "settings-automix-dj-confirm",
                                tr("automix.djNotice.confirm", crate::l(locale, "确认开启 DJ", "Enable DJ Mode")),
                            )
                            .variant(BohrButtonVariant::Primary)
                            .size(BohrButtonSize::Field)
                            .disabled(m.pending)
                            .on_click(move |_, w, cx| {
                                confirm_ui.update(cx, |s, _| s.dj_dialog_open = false);
                                if let Some(cb) = &confirm_cb {
                                    cb(Command::Select("autoMixMode".into(), "dj".into()), w, cx);
                                }
                                w.refresh();
                            }),
                        ),
                );
            body = body.child(
                deferred(
                    anchored()
                        .position(point(px(0.), px(0.)))
                        .child(div().w(viewport.width).h(viewport.height).child(dj_modal)),
                )
                .with_priority(30),
            );
        }

        if install_dialog_open {
            let dismiss_ui = ui_state.clone();
            let cancel_ui = ui_state.clone();
            let toggle_ui = ui_state.clone();
            let choose_ui = ui_state.clone();
            let choose_cb = self.actions.on_playback.clone();
            let pick_prompt = tr(
                "automix.stems.install.pick",
                crate::l(locale, "选择 AutoMix 分轨包 ZIP", "Select AutoMix Stem Pack ZIP"),
            );
            let install_modal = ModalDialogShell::new("settings-automix-stem-install-modal")
                .title(tr(
                    "automix.stems.install.button",
                    crate::l(locale, "安装分轨包…", "Install Stem Pack…"),
                ))
                .width(px(500.))
                .on_dismiss(move |w, cx| {
                    dismiss_ui.update(cx, |s, _| s.install_dialog_open = false);
                    w.refresh();
                })
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(21.))
                        .text_color(sc.muted)
                        .child(tr(
                            "automix.stems.resourceNotice",
                            crate::l(
                                locale,
                                "分轨增强会使用内存处理音频；使用 GPU 时还会占用显存。占用量取决于音频和计算设备，可随时关闭分轨增强。",
                                "Stem enhancement uses system memory (and VRAM on GPU) while processing audio. Usage depends on audio and device; you can turn it off anytime.",
                            ),
                        )),
                )
                .child(
                    div()
                        .id("settings-automix-install-enable-after")
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .py(px(4.))
                        .on_click(move |_, w, cx| {
                            toggle_ui.update(cx, |s, _| {
                                s.enable_stems_after_install = !s.enable_stems_after_install
                            });
                            w.refresh();
                        })
                        .child(
                            div()
                                .size(px(16.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(if enable_after_install {
                                    pal.primary
                                } else {
                                    sc.border_c.into()
                                })
                                .bg(if enable_after_install {
                                    pal.primary
                                } else {
                                    sc.inner_bg.into()
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(enable_after_install, |box_div| {
                                    box_div.child(prime_icon("check", px(10.), rgb(0xffffff)))
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(sc.ink)
                                .child(tr(
                                    "automix.stems.install.enableAfter",
                                    crate::l(locale, "安装完成后开启分轨增强", "Enable stem enhancement after installation"),
                                )),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(19.2))
                        .text_color(sc.muted)
                        .child(tr(
                            "automix.stems.install.enableDescription",
                            crate::l(
                                locale,
                                "勾选后自动选择 GPU / CPU；不勾选则在安装成功后关闭分轨增强。取消或安装失败保留当前设置。",
                                "When checked, GPU / CPU is selected automatically; when unchecked, stem enhancement stays off after installation. Cancelling or failing keeps your current settings.",
                            ),
                        )),
                )
                .footer(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            BohrButton::new(
                                "settings-automix-install-cancel",
                                tr("automix.notice.cancel", crate::l(locale, "取消", "Cancel")),
                            )
                            .variant(BohrButtonVariant::Secondary)
                            .size(BohrButtonSize::Field)
                            .on_click(move |_, w, cx| {
                                cancel_ui.update(cx, |s, _| s.install_dialog_open = false);
                                w.refresh();
                            }),
                        )
                        .child(
                            BohrButton::new(
                                "settings-automix-install-choose",
                                tr("automix.stems.install.choose", crate::l(locale, "选择 ZIP 并安装", "Choose ZIP & Install")),
                            )
                            .variant(BohrButtonVariant::Primary)
                            .size(BohrButtonSize::Field)
                            .on_click(move |_, w, cx| {
                                choose_ui.update(cx, |s, _| {
                                    s.install_dialog_open = false;
                                    s.selecting_zip = true;
                                });
                                let picker = cx.prompt_for_filtered_paths(
                                    gpui::PathPromptOptions {
                                        files: true,
                                        directories: false,
                                        multiple: false,
                                        prompt: Some(pick_prompt.clone().into()),
                                    },
                                    ("AutoMix ZIP", "*.zip"),
                                );
                                let done_ui = choose_ui.clone();
                                let cb = choose_cb.clone();
                                w.spawn(cx, async move |async_cx| {
                                    let picked = picker.await;
                                    let _ = async_cx.update(|w, cx| {
                                        done_ui.update(cx, |s, _| s.selecting_zip = false);
                                        if let Ok(Ok(Some(paths))) = picked
                                            && let Some(path) = paths.into_iter().next()
                                            && let Some(cb) = &cb
                                        {
                                            let payload = serde_json::json!({
                                                "path": path.to_string_lossy(),
                                                "enableAfter": enable_after_install,
                                            });
                                            cb(
                                                Command::Select(
                                                    "autoMixStemInstallStart".into(),
                                                    payload.to_string(),
                                                ),
                                                w,
                                                cx,
                                            );
                                        }
                                        w.refresh();
                                    });
                                })
                                .detach();
                            }),
                        ),
                );
            body = body.child(
                deferred(
                    anchored()
                        .position(point(px(0.), px(0.)))
                        .child(div().w(viewport.width).h(viewport.height).child(install_modal)),
                )
                .with_priority(30),
            );
        }

        self.target(group, card.child(self.present(group,body)))
    }
}
