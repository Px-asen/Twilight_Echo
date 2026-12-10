use super::{
    view::{Palette, UiAction},
    *,
};
use gpui::{prelude::*, *};
use twilight_ui::BohrInput;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspacePage {
    Library,
    Queue,
    Playlists,
    Lyrics,
    Online,
    Radio,
    Podcasts,
    Network,
    Stats,
    Downloads,
    Audio,
    Dsp,
    Settings,
    Appearance,
    Plugins,
    Diagnostics,
    Themes,
    Metadata,
}
impl WorkspacePage {
    pub fn read_method(self) -> Option<&'static str> {
        self.method()
    }
    fn label(self) -> &'static str {
        match self {
            Self::Library => "音乐库",
            Self::Queue => "队列",
            Self::Playlists => "收藏与歌单",
            Self::Lyrics => "歌词",
            Self::Online => "在线音乐",
            Self::Radio => "电台",
            Self::Podcasts => "播客",
            Self::Network => "网络音乐源",
            Self::Stats => "聆听统计",
            Self::Downloads => "下载",
            Self::Audio => "声音与设备",
            Self::Dsp => "DSP",
            Self::Settings => "应用设置",
            Self::Appearance => "画面与声音",
            Self::Plugins => "插件",
            Self::Diagnostics => "诊断",
            Self::Themes => "主题工具",
            Self::Metadata => "专辑资料",
        }
    }
    fn method(self) -> Option<&'static str> {
        match self {
            Self::Library | Self::Lyrics | Self::Appearance => None,
            Self::Queue => Some("player.queue"),
            Self::Playlists => Some("library.playlists"),
            Self::Online => Some("online.providers"),
            Self::Radio => Some("radio.list"),
            Self::Podcasts => Some("podcasts.list"),
            Self::Network => Some("network.profiles"),
            Self::Stats => Some("stats.read"),
            Self::Downloads => Some("downloads.list"),
            Self::Audio => Some("audio.read"),
            Self::Dsp => Some("dsp.read"),
            Self::Settings => Some("settings.read"),
            Self::Plugins => Some("plugins.list"),
            Self::Diagnostics => Some("diagnostics.status"),
            Self::Themes => Some("themes.list"),
            Self::Metadata => Some("music.metadata.read"),
        }
    }
}
const PAGES: &[WorkspacePage] = &[
    WorkspacePage::Library,
    WorkspacePage::Queue,
    WorkspacePage::Playlists,
    WorkspacePage::Lyrics,
    WorkspacePage::Online,
    WorkspacePage::Radio,
    WorkspacePage::Podcasts,
    WorkspacePage::Network,
    WorkspacePage::Stats,
    WorkspacePage::Downloads,
    WorkspacePage::Audio,
    WorkspacePage::Dsp,
    WorkspacePage::Settings,
    WorkspacePage::Plugins,
    WorkspacePage::Diagnostics,
    WorkspacePage::Themes,
    WorkspacePage::Metadata,
];
impl RhineView {
    pub(super) fn load_workspace(&mut self, page: WorkspacePage, cx: &mut Context<Self>) {
        if page == WorkspacePage::Lyrics {
            self.open_lyrics(cx);
            return;
        }
        if let Some(method) = page.method() {
            let params = if page == WorkspacePage::Metadata {
                serde_json::json!({"albumId":self.selected_album().map(|a|&a.id)})
            } else {
                Value::Null
            };
            self.host(method, params, cx);
        }
    }
    pub(super) fn toggle_preference(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "reduced" => self.preferences.reduced = !self.preferences.reduced,
            "remember" => {
                self.preferences.remember_column_position =
                    !self.preferences.remember_column_position
            }
            "defaultCovers" => {
                self.preferences.use_default_covers = !self.preferences.use_default_covers
            }
            "artistRatios" => {
                self.preferences.artist_grid_all_ratios = !self.preferences.artist_grid_all_ratios
            }
            "sound" => self.preferences.sound = !self.preferences.sound,
            "bgm" => self.preferences.bgm = !self.preferences.bgm,
            "array" => {
                self.preferences.array_mode =
                    if self.preferences.array_mode == twilight_gpu_fx::rhine::ArrayMode::Filled {
                        twilight_gpu_fx::rhine::ArrayMode::Realistic
                    } else {
                        twilight_gpu_fx::rhine::ArrayMode::Filled
                    }
            }
            "transmission" => {
                self.preferences.render_quality.transmission =
                    if self.preferences.render_quality.transmission >= 1. {
                        0.5
                    } else {
                        1.
                    }
            }
            "developerMode" => self.preferences.developer_mode = !self.preferences.developer_mode,
            "motionDebug" => self.preferences.motion_debug = !self.preferences.motion_debug,
            "ao" => {
                self.preferences.render_quality.ao_samples =
                    if self.preferences.render_quality.ao_samples == 0 {
                        32
                    } else {
                        0
                    }
            }
            "dof" => {
                self.preferences.render_quality.depth_of_field =
                    if self.preferences.render_quality.depth_of_field == 0. {
                        100.
                    } else {
                        0.
                    }
            }
            _ => return,
        }
        self.save_preferences(cx);
    }
    pub(super) fn workspace_view(
        &self,
        page: WorkspacePage,
        w: f32,
        h: f32,
        s: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let width = (w - 64.).min(1100. * s);
        let height = (h - 64.).min(900. * s);
        let header = div()
            .flex()
            .justify_between()
            .items_start()
            .pb(px(24. * s))
            .border_b_1()
            .border_color(p.line)
            .child(
                div()
                    .child(
                        div()
                            .text_size(px(10. * s))
                            .text_color(p.muted)
                            .child("TWILIGHT ECHO / MUSIC WORKSPACE"),
                    )
                    .child(
                        div()
                            .mt(px(8. * s))
                            .text_size(px(30. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("音乐工作台"),
                    ),
            )
            .child(
                self.button("rhine-workspace-close", "×", UiAction::Back, cx)
                    .text_size(px(30. * s)),
            );
        let nav = div()
            .flex()
            .flex_wrap()
            .gap(px(5. * s))
            .py(px(18. * s))
            .children(PAGES.iter().map(|&item| {
                self.button(
                    format!("rhine-workspace-{item:?}"),
                    item.label(),
                    UiAction::Workspace(item),
                    cx,
                )
                .when(page == item, |d| d.bg(p.ink).text_color(p.page))
            }));
        let mut body = div().flex().flex_col().gap(px(18. * s));
        if page == WorkspacePage::Library {
            body = self.library_workspace(window, cx);
        } else if page == WorkspacePage::Settings {
            body = self.host_settings(window, cx);
        } else if page == WorkspacePage::Appearance {
            body = self.settings_workspace(cx);
        } else if page == WorkspacePage::Queue {
            body = self
                .queue_workspace(cx)
                .child(self.service_form(page, window, cx));
        } else if page == WorkspacePage::Metadata {
            body = self
                .metadata_workspace(cx)
                .child(self.metadata_controls(cx));
            body = body.child(self.metadata_forms(window, cx));
        } else if let Some(method) = page.method() {
            body = body.child(self.service_form(page, window, cx));
            if page == WorkspacePage::Online {
                body = body.child(self.online_account(cx));
            }
            if page == WorkspacePage::Themes {
                body = body.child(self.theme_editor(window, cx));
            }
            if page == WorkspacePage::Dsp {
                if let Some((_id, _previous)) = &self.dsp_confirmation {
                    body = body.child(
                        div()
                            .p(px(18.))
                            .border_1()
                            .border_color(p.accent)
                            .child(
                                div().child("当前 DSD 播放需要转换为 PCM 后才能应用此 DSP 场景。"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(12.))
                                    .child(self.button(
                                        "rhine-dsp-confirm",
                                        "转换为 PCM 并应用",
                                        UiAction::DspConfirm(true),
                                        cx,
                                    ))
                                    .child(self.button(
                                        "rhine-dsp-cancel",
                                        "取消并恢复上一个场景",
                                        UiAction::DspConfirm(false),
                                        cx,
                                    )),
                            ),
                    );
                }
            }
            body = body.child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_size(px(20. * s)).child(page.label()))
                    .child(self.button(
                        "rhine-workspace-reload",
                        "刷新 ↻",
                        UiAction::Host(method.into(), Value::Null),
                        cx,
                    )),
            );
            if let Some(value) = self.host_results.get(method) {
                if let Some(error) = value.get("error").and_then(Value::as_str) {
                    body = body.child(div().text_color(p.accent).child(error.to_owned()));
                } else {
                    body = body.child(self.service_content(page, value, cx));
                    if page == WorkspacePage::Audio {
                        body = body.child(self.audio_controls(window, cx));
                    }
                    if page == WorkspacePage::Dsp {
                        body = body.child(self.dsp_controls(window, cx));
                    }
                    body = body.child(self.service_results(page, cx));
                }
            } else {
                body = body.child(
                    div()
                        .text_size(px(13. * s))
                        .text_color(p.muted)
                        .child("正在读取…"),
                );
            }
        }
        for error in self.host_errors.values() {
            body = body.child(
                div()
                    .text_color(p.accent)
                    .text_size(px(13.))
                    .child(error.clone()),
            );
        }
        div()
            .absolute()
            .inset_0()
            .bg(gpui::black().opacity(0.25))
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|v, _, _, cx| v.back(cx)))
            .child(
                div()
                    .id("rhine-workspace-panel")
                    .w(px(width))
                    .h(px(height))
                    .bg(p.panel)
                    .p(px(32. * s))
                    .flex()
                    .flex_col()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(header)
                    .child(nav)
                    .children(self.host_errors.values().map(|error| {
                        div()
                            .py(px(6.))
                            .text_size(px(12.))
                            .text_color(p.accent)
                            .child(error.clone())
                    }))
                    .child(
                        div()
                            .id("rhine-workspace-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.workspace_scroll)
                            .pr(px(8. * s))
                            .child(body),
                    ),
            )
            .into_any_element()
    }
    fn library_workspace(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let weak = cx.entity().downgrade();
        let focus = window
            .use_keyed_state("rhine-search-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let search = BohrInput::new("rhine-library-search", self.search.clone())
            .w_full()
            .h(px(36.))
            .font_size(14.)
            .bg(p.page)
            .text_color(p.ink)
            .border_color(p.line)
            .placeholder("搜索专辑、歌手或曲目")
            .track_focus(focus)
            .on_change(move |value, _, cx| {
                let _ = weak.update(cx, |v, cx| {
                    v.search = value;
                    cx.notify();
                });
            });
        let query = self.search.to_lowercase();
        let mut body = div().flex().flex_col().gap(px(16.)).child(search).child(
            div()
                .flex()
                .gap(px(10.))
                .child(self.button(
                    "rhine-rescan",
                    "重新扫描音乐库",
                    UiAction::Host("music.scan".into(), Value::Null),
                    cx,
                ))
                .child(self.button(
                    "rhine-refresh",
                    "更新索引",
                    UiAction::Emit(RhineAction::RefreshCatalog),
                    cx,
                )),
        );
        let mut shown = 0;
        for album in self.albums.iter().filter(|a| {
            query.is_empty()
                || a.title.to_lowercase().contains(&query)
                || a.artist.to_lowercase().contains(&query)
                || a.tracks
                    .iter()
                    .any(|t| t.title.to_lowercase().contains(&query))
        }) {
            shown += 1;
            body = body.child(
                self.button(
                    format!("rhine-search-{}", album.id),
                    "",
                    UiAction::Select(album.id.clone()),
                    cx,
                )
                .w_full()
                .flex()
                .justify_between()
                .items_center()
                .border_b_1()
                .border_color(p.line)
                .py(px(14.))
                .child(
                    div()
                        .child(div().text_size(px(16.)).child(album.title.clone()))
                        .child(
                            div()
                                .mt(px(5.))
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(album.artist.clone()),
                        ),
                )
                .child(div().text_size(px(11.)).text_color(p.muted).child(format!(
                    "{} 首 · {}",
                    album.track_count,
                    view::time(album.total_duration)
                ))),
            );
        }
        body.child(
            div()
                .text_size(px(11.))
                .text_color(p.muted)
                .child(format!("{shown} 张专辑")),
        )
    }
    fn settings_workspace(&self, cx: &mut Context<Self>) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(px(22.)).child("档案馆外观与动画"));
        for (key, label, value) in [
            (
                "remember",
                "记住每列浏览位置",
                self.preferences.remember_column_position,
            ),
            (
                "defaultCovers",
                "使用统一档案封面",
                self.preferences.use_default_covers,
            ),
            (
                "artistRatios",
                "所有窗口比例使用歌手网格总览",
                self.preferences.artist_grid_all_ratios,
            ),
            (
                "array",
                "真实专辑阵列",
                self.preferences.array_mode == twilight_gpu_fx::rhine::ArrayMode::Realistic,
            ),
            ("reduced", "减少动态效果", self.preferences.reduced),
            ("sound", "界面音效", self.preferences.sound),
            ("bgm", "档案馆环境声", self.preferences.bgm),
            (
                "transmission",
                "全分辨率物理透射",
                self.preferences.render_quality.transmission >= 1.,
            ),
            (
                "ao",
                "环境遮蔽",
                self.preferences.render_quality.ao_samples > 0,
            ),
            (
                "dof",
                "景深",
                self.preferences.render_quality.depth_of_field > 0.,
            ),
        ] {
            body = body.child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .py(px(9.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(label)
                    .child(
                        self.button(
                            format!("rhine-setting-{key}"),
                            if value { "● 开启" } else { "○ 关闭" },
                            UiAction::Pref(key),
                            cx,
                        )
                        .text_color(if value { p.accent } else { p.muted }),
                    ),
            );
        }
        for (key, label, value) in [
            ("soundVolume", "界面音效音量", self.preferences.sound_volume),
            ("bgmVolume", "环境声音量", self.preferences.bgm_volume),
        ] {
            let weak = cx.entity().downgrade();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(format!("{label} · {:.0}%", value * 100.))
                    .child(
                        div().w(px(250.)).child(
                            twilight_ui::BohrSlider::new(
                                SharedString::from(format!("rhine-setting-{key}")),
                                value as f64,
                                0.,
                                1.,
                            )
                            .step(0.01)
                            .colors(p.accent, p.line, p.accent)
                            .on_change(move |value, _, _, cx| {
                                let _ = weak.update(cx, |v, cx| {
                                    if key == "soundVolume" {
                                        v.preferences.sound_volume = value as f32;
                                    } else {
                                        v.preferences.bgm_volume = value as f32;
                                    }
                                    v.save_preferences(cx);
                                });
                            }),
                        ),
                    ),
            );
        }
        body = body
            .child(div().text_size(px(20.)).mt(px(18.)).child("图形质量"))
            .child(
                div().flex().children(
                    [
                        ("performance", "性能"),
                        ("original", "原始"),
                        ("high", "高"),
                        ("ultra", "极高"),
                    ]
                    .into_iter()
                    .map(|(id, label)| {
                        self.button(
                            format!("rhine-quality-{id}"),
                            label,
                            UiAction::QualityPreset(id),
                            cx,
                        )
                        .when(self.preferences.quality == id, |d| {
                            d.bg(p.ink).text_color(p.page)
                        })
                    }),
                ),
            );
        let q = &self.preferences.render_quality;
        for (key, label, value, values) in [
            (
                "scale",
                "渲染分辨率 %",
                q.scale as f64,
                vec![50., 80., 100., 125., 150., 200.],
            ),
            (
                "pixelRatio",
                "像素比上限",
                q.pixel_ratio as f64,
                vec![1., 1.5, 2., 3.],
            ),
            (
                "shadows",
                "阴影分辨率",
                q.shadow_size as f64,
                vec![0., 1024., 2048., 4096.],
            ),
            (
                "aoSamples",
                "环境遮蔽采样",
                q.ao_samples as f64,
                vec![0., 16., 32., 64.],
            ),
            (
                "aoResolution",
                "环境遮蔽分辨率",
                q.ao_resolution as f64,
                vec![0.5, 0.75, 1.],
            ),
            (
                "depthOfField",
                "景深 %",
                q.depth_of_field as f64,
                vec![0., 50., 100., 150.],
            ),
            (
                "transmission",
                "透射分辨率",
                q.transmission as f64,
                vec![0.25, 0.5, 0.75, 1.],
            ),
            (
                "anisotropy",
                "各向异性过滤",
                q.anisotropy as f64,
                vec![1., 2., 4., 8., 16.],
            ),
        ] {
            body = body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(format!("{label} · {value}"))
                    .child(div().flex().children(values.into_iter().map(|choice| {
                        self.button(
                            format!("rhine-quality-{key}-{choice}"),
                            choice.to_string(),
                            UiAction::Quality(key, choice),
                            cx,
                        )
                        .when(value == choice, |d| d.text_color(p.accent))
                    }))),
            );
        }
        body = body.child(
            div()
                .flex()
                .justify_between()
                .child("SMAA 抗锯齿")
                .child(self.button(
                    "rhine-quality-antialias",
                    if q.antialias == "smaa" {
                        "● 开启"
                    } else {
                        "○ 关闭"
                    },
                    UiAction::Antialias(q.antialias != "smaa"),
                    cx,
                )),
        );
        body.child(
            div().flex().justify_between().child("浏览分类").child(
                div().flex().children(
                    [
                        (SortMode::Genre, "流派"),
                        (SortMode::Artist, "歌手"),
                        (SortMode::Album, "专辑"),
                    ]
                    .into_iter()
                    .map(|(mode, label)| {
                        self.button(
                            format!("rhine-sort-{mode:?}"),
                            label,
                            UiAction::Sort(mode),
                            cx,
                        )
                        .when(self.preferences.sort_mode == mode, |d| {
                            d.text_color(p.accent)
                        })
                    }),
                ),
            ),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child("动画速度调试面板")
                .child(self.button(
                    "rhine-motion-speed",
                    if self.preferences.motion_debug {
                        "● 开启"
                    } else {
                        "○ 关闭"
                    },
                    UiAction::Pref("motionDebug"),
                    cx,
                )),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child("光效调试面板")
                .child(self.button(
                    "rhine-lighting-debug",
                    if self.preferences.developer_mode {
                        "● 开启"
                    } else {
                        "○ 关闭"
                    },
                    UiAction::Pref("developerMode"),
                    cx,
                )),
        )
        .child(
            div()
                .flex()
                .gap(px(10.))
                .child(self.button(
                    "rhine-mini",
                    "迷你播放器",
                    UiAction::Host("window.mini".into(), serde_json::json!({"visible":true})),
                    cx,
                ))
                .child(self.button(
                    "rhine-desktop-lyrics",
                    "桌面歌词",
                    UiAction::Host("window.lyrics".into(), serde_json::json!({"visible":true})),
                    cx,
                )),
        )
    }
    fn queue_workspace(&self, cx: &mut Context<Self>) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let mut body = div().flex().flex_col().gap(px(12.)).child(
            div()
                .flex()
                .gap(px(10.))
                .child(self.button(
                    "rhine-queue-prev",
                    "上一首",
                    UiAction::Emit(RhineAction::Previous),
                    cx,
                ))
                .child(self.button(
                    "rhine-queue-play",
                    "播放 / 暂停",
                    UiAction::Emit(RhineAction::TogglePlayback),
                    cx,
                ))
                .child(self.button(
                    "rhine-queue-next",
                    "下一首",
                    UiAction::Emit(RhineAction::Next),
                    cx,
                )),
        );
        body = body.child(
            div().flex().children(
                [
                    ("sequential", "顺序"),
                    ("listLoop", "列表循环"),
                    ("repeat", "单曲循环"),
                    ("shuffle", "随机"),
                ]
                .into_iter()
                .map(|(value, label)| {
                    self.button(
                        format!("rhine-mode-{value}"),
                        label,
                        UiAction::Host("player.mode".into(), serde_json::json!({"value":value})),
                        cx,
                    )
                }),
            ),
        );
        let Some(queue) = self
            .host_results
            .get("player.queue")
            .and_then(Value::as_array)
        else {
            return body.child("正在读取队列…");
        };
        if queue.is_empty() {
            body = body.child(
                div()
                    .py(px(30.))
                    .text_color(p.muted)
                    .child("队列为空，请从专辑中选择歌曲。"),
            );
        }
        for (index, track) in queue.iter().enumerate() {
            let entry = track["queueEntryId"].clone();
            let id = track["id"].clone();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(
                        self.button(
                            format!("rhine-queue-item-{index}"),
                            "",
                            UiAction::Host(
                                "player.playQueue".into(),
                                serde_json::json!({"entryId":entry}),
                            ),
                            cx,
                        )
                        .flex_1()
                        .child(div().text_size(px(15.)).child(text(track, "title")))
                        .child(
                            div().text_size(px(11.)).text_color(p.muted).child(format!(
                                "{} · {}",
                                text(track, "artist"),
                                view::time(track["duration"].as_f64().unwrap_or(0.))
                            )),
                        ),
                    )
                    .child(self.button(
                        format!("rhine-queue-favorite-{index}"),
                        if track["favorite"] == true {
                            "♥"
                        } else {
                            "♡"
                        },
                        UiAction::Host("library.favorite".into(), serde_json::json!({"id":id})),
                        cx,
                    ))
                    .when(index > 0, |d| {
                        d.child(self.button(
                            format!("rhine-queue-up-{index}"),
                            "↑",
                            UiAction::Host(
                                "player.reorderQueue".into(),
                                serde_json::json!({"from":index,"to":index-1}),
                            ),
                            cx,
                        ))
                    })
                    .child(self.button(
                        format!("rhine-queue-remove-{index}"),
                        "移除",
                        UiAction::Host(
                            "player.removeQueue".into(),
                            serde_json::json!({"entryId":entry}),
                        ),
                        cx,
                    )),
            );
        }
        body.child(self.button(
            "rhine-queue-clear",
            "清空队列",
            UiAction::Host("player.clearQueue".into(), Value::Null),
            cx,
        ))
    }
    fn metadata_workspace(&self, cx: &mut Context<Self>) -> Div {
        let Some(album) = self.selected_album() else {
            return div().child("请先选择专辑");
        };
        let p = Palette::from_tone(self.preferences.theme);
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(px(23.)).child(album.title.clone()))
            .child(div().text_color(p.muted).child(album.artist.clone()))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(26.))
                    .child(album.description.clone().unwrap_or("专辑介绍待补充".into())),
            )
            .child(self.button(
                "rhine-metadata-refresh",
                "查询 / 更新专辑资料",
                UiAction::Host(
                    "music.metadata.operate".into(),
                    serde_json::json!({"operation":"enrich","body":{"albumId":album.id}}),
                ),
                cx,
            ))
            .child(self.button(
                "rhine-metadata-intro",
                "查询 / 更新百科介绍",
                UiAction::Host(
                    "music.metadata.operate".into(),
                    serde_json::json!({"operation":"introductions","body":{"albumId":album.id}}),
                ),
                cx,
            ))
            .children(album.producers.iter().map(|p| {
                div()
                    .py(px(8.))
                    .child(format!("{}  ·  {}  ·  {}", p.name, p.role, p.source))
            }))
    }
    fn service_content(
        &self,
        page: WorkspacePage,
        value: &Value,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let mut body = div().flex().flex_col().gap(px(12.));
        if page == WorkspacePage::Audio {
            for (key, label, param) in [
                ("outputs", "音频后端", "output"),
                ("devices", "输出设备", "device"),
            ] {
                body = body.child(div().text_size(px(17.)).child(label));
                for item in value[key].as_array().into_iter().flatten() {
                    body = body.child(self.button(
                        format!("rhine-audio-{key}-{}", text(item, "id")),
                        text(item, "label"),
                        UiAction::Host(
                            "audio.output".into(),
                            serde_json::json!({param:item["id"]}),
                        ),
                        cx,
                    ));
                }
            }
            return body.into_any_element();
        }
        if page == WorkspacePage::Stats {
            let days = value["days"].as_object();
            let seconds = days
                .into_iter()
                .flat_map(|d| d.values())
                .filter_map(Value::as_f64)
                .sum::<f64>();
            body = body
                .child(div().text_size(px(20.)).child("聆听记录 / LISTENING"))
                .child(format!(
                    "{:.1} 小时 · {} 个聆听日",
                    seconds / 3600.,
                    days.map_or(0, |d| d.len())
                ))
                .child(div().mt(px(14.)).text_size(px(17.)).child("最近 30 天"));
            let today = chrono::Local::now().date_naive();
            let series = (0..30)
                .map(|i| {
                    let key = (today - chrono::Duration::days(29 - i))
                        .format("%Y-%m-%d")
                        .to_string();
                    let seconds = days
                        .and_then(|d| d.get(&key))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.);
                    (key, seconds)
                })
                .collect::<Vec<_>>();
            let max = series.iter().map(|(_, s)| *s).fold(1., f64::max);
            body = body
                .child(div().flex().items_end().gap(px(4.)).h(px(120.)).children(
                    series.iter().map(|(_, seconds)| {
                        div()
                            .flex_1()
                            .h(px((seconds / max * 120.).max(2.) as f32))
                            .bg(p.accent)
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(series.first().unwrap().0.clone())
                        .child(series.last().unwrap().0.clone()),
                );
            for (key, label) in [("top", "常听曲目"), ("recent", "最近播放")] {
                body = body.child(div().mt(px(16.)).text_size(px(18.)).child(label));
                let rows = value[key].as_array();
                if rows.is_none_or(|r| r.is_empty()) {
                    body = body.child("开始播放后，这里会显示你的聆听记录。");
                }
                for row in rows.into_iter().flatten() {
                    body = body.child(div().py(px(8.)).border_b_1().border_color(p.line).child(
                        format!(
                            "{} · {} / {} 次 · {:.0} 分钟",
                            text(row, "title"),
                            text(row, "artist"),
                            row["plays"].as_u64().unwrap_or(0),
                            row["seconds"].as_f64().unwrap_or(0.) / 60.
                        ),
                    ));
                }
            }
            return body.into_any_element();
        }
        if page == WorkspacePage::Diagnostics {
            body = body.child(format!(
                "{} 个日志文件 · {:.1} MiB",
                value["files"].as_u64().unwrap_or(0),
                value["bytes"].as_f64().unwrap_or(0.) / 1024. / 1024.
            ));
            if let Some(error) = value["error"].as_str().filter(|s| !s.is_empty()) {
                body = body.child(error.to_owned());
            } else if let Some(at) = value["lastWriteAt"].as_i64() {
                body = body.child(format!(
                    "最近写入：{}",
                    chrono::DateTime::from_timestamp_millis(at)
                        .map(|d| d
                            .with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string())
                        .unwrap_or_default()
                ));
            } else {
                body = body.child("尚无日志");
            }
            body = body.child(self.button(
                "rhine-diagnostics-export",
                "导出诊断包",
                UiAction::Host("diagnostics.export".into(), Value::Null),
                cx,
            ));
            return body.into_any_element();
        }
        let rows = value
            .as_array()
            .or_else(|| value["items"].as_array())
            .or_else(|| value["plugins"].as_array())
            .or_else(|| value["presets"].as_array())
            .or_else(|| value["projects"].as_array())
            .or_else(|| value["state"]["scenes"].as_array());
        if let Some(rows) = rows {
            if rows.is_empty() {
                body = body.child(div().py(px(24.)).text_color(p.muted).child("暂无内容"));
            }
            for (index, row) in rows.iter().enumerate() {
                let name = row["name"]
                    .as_str()
                    .or_else(|| row["title"].as_str())
                    .or_else(|| row["label"].as_str())
                    .unwrap_or("未命名");
                let mut line = div()
                    .border_b_1()
                    .border_color(p.line)
                    .py(px(14.))
                    .child(div().text_size(px(17.)).child(name.to_owned()));
                if let Some(description) = row["description"].as_str() {
                    line = line.child(
                        div()
                            .mt(px(6.))
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(description.to_owned()),
                    );
                }
                let id = row["id"].clone();
                let mut actions = Vec::new();
                match page {
                    WorkspacePage::Radio => {
                        actions.push(("播放", "radio.play", serde_json::json!({"id":id})));
                        actions.push(("移除", "radio.remove", serde_json::json!({"id":id})));
                    }
                    WorkspacePage::Podcasts => {
                        actions.push((
                            "查看节目",
                            "podcasts.episodes",
                            serde_json::json!({"id":id}),
                        ));
                        actions.push(("刷新", "podcasts.refresh", serde_json::json!({"id":id})));
                        actions.push(("取消订阅", "podcasts.remove", serde_json::json!({"id":id})));
                    }
                    WorkspacePage::Network => {
                        actions.push(("测试连接", "network.test", serde_json::json!({"id":id})));
                        actions.push(("打开目录","network.browse",serde_json::json!({"id":id,"path":row["rootPath"].as_str().unwrap_or("/")})));
                        actions.push(("扫描", "network.scan", serde_json::json!({"id":id,"path":row["rootPath"].as_str().unwrap_or("/")})));
                        actions.push(("已扫描曲目", "network.library", serde_json::json!({"id":id,"path":row["rootPath"].as_str().unwrap_or("/")})));
                        actions.push(("移除连接", "network.remove", serde_json::json!({"id":id})));
                    }
                    WorkspacePage::Downloads => {
                        line = line.child(format!(
                            "{} · {} · {:.0}%",
                            text(row, "artist"),
                            text(row, "status"),
                            row["progress"].as_f64().unwrap_or(0.) * 100.
                        ));
                        if let Some(error) = row["error"].as_str().filter(|s| !s.is_empty()) {
                            line = line.child(error.to_owned());
                        }
                        if matches!(row["status"].as_str(), Some("failed" | "cancelled")) {
                            actions.push(("重试", "downloads.retry", serde_json::json!({"id":id})));
                        }
                        if matches!(
                            row["status"].as_str(),
                            Some("queued" | "preparing" | "downloading")
                        ) {
                            actions.push((
                                "取消",
                                "downloads.cancel",
                                serde_json::json!({"id":id}),
                            ));
                        }
                    }
                    WorkspacePage::Plugins => {
                        actions.push((
                            if row["enabled"] == true {
                                "停用"
                            } else {
                                "启用"
                            },
                            if row["enabled"] == true {
                                "plugins.disable"
                            } else {
                                "plugins.enable"
                            },
                            serde_json::json!({"id":id}),
                        ));
                        actions.push(("更新", "plugins.update", serde_json::json!({"id":id})));
                        if row["builtIn"] != true {
                            actions.push((
                                "卸载",
                                "plugins.uninstall",
                                serde_json::json!({"id":id}),
                            ));
                        }
                        line = line.child(format!(
                            "{} · {}",
                            text(row, "version"),
                            text(row, "status")
                        ));
                        line = line.child(format!(
                            "权限：{}",
                            row["permissions"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" / ")
                        ));
                        if let Some(error) = row["error"].as_str().filter(|s| !s.is_empty()) {
                            line = line.child(error.to_owned());
                        }
                    }
                    WorkspacePage::Themes => {
                        actions.push(("编辑", "themes.read", serde_json::json!({"id":id})));
                        actions.push((
                            "应用",
                            "themes.apply",
                            serde_json::json!({"id":id,"revision":row["revision"]}),
                        ));
                        actions.push((
                            "导出插件",
                            "themes.export",
                            serde_json::json!({"id":id,"revision":row["revision"],"format":"tep"}),
                        ));
                        actions.push(("导出项目", "themes.export", serde_json::json!({"id":id,"revision":row["revision"],"format":"project"})));
                    }
                    WorkspacePage::Dsp => {
                        actions.push(("应用", "dsp.apply", serde_json::json!({"id":id})));
                        actions.push(("导出", "dsp.export", serde_json::json!({"id":id})));
                        for (node_index, node) in row["graph"]["nodes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .enumerate()
                        {
                            let node_id = &node["id"];
                            let label = node["label"]
                                .as_str()
                                .or_else(|| node["type"].as_str())
                                .unwrap_or("处理节点");
                            line=line.child(div().flex().items_center().gap(px(8.)).child(label.to_owned()).child(self.button(format!("rhine-dsp-{index}-node-{node_index}-enabled"),if node["enabled"]==true{"停用"}else{"启用"},UiAction::Host("dsp.node".into(),serde_json::json!({"sceneId":id,"nodeId":node_id,"action":"update","enabled":node["enabled"]!=true})),cx)).child(self.button(format!("rhine-dsp-{index}-node-{node_index}-remove"),"移除",UiAction::Host("dsp.node".into(),serde_json::json!({"sceneId":id,"nodeId":node_id,"action":"remove"})),cx)));
                        }
                        for (i, item) in value["catalog"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .enumerate()
                        {
                            let kind = &item["type"];
                            if matches!(kind.as_str(), Some("nativePlugin" | "vst3Plugin")) {
                                continue;
                            }
                            line=line.child(self.button(format!("rhine-dsp-{index}-add-{i}"),format!("添加 {}",item["name"].as_str().or_else(||kind.as_str()).unwrap_or("节点")),UiAction::Host("dsp.node".into(),serde_json::json!({"sceneId":id,"action":"add","type":kind})),cx));
                        }
                    }
                    WorkspacePage::Online => {
                        line = line.child(self.button(
                            format!("rhine-provider-{}", text(row, "id")),
                            "选择音源",
                            UiAction::Draft("online-provider", text(row, "id")),
                            cx,
                        ));
                        actions.push((
                            "登录",
                            "online.login",
                            serde_json::json!({"providerId":id}),
                        ));
                        actions.push((
                            "推荐",
                            "online.recommendations",
                            serde_json::json!({"providerId":id}),
                        ));
                        actions.push((
                            "我的音乐",
                            "online.library",
                            serde_json::json!({"providerId":id}),
                        ));
                    }
                    WorkspacePage::Playlists => {
                        if row["isDefault"] != true {
                            actions.push((
                                "删除歌单",
                                "library.deletePlaylist",
                                serde_json::json!({"id":id}),
                            ));
                        }
                        if let Some(track) = &self.playback.current {
                            actions.push((
                                "加入正在播放的歌曲",
                                "library.addToPlaylist",
                                serde_json::json!({"playlistId":id,"id":track.id}),
                            ));
                        }
                        for (j, track) in row["tracks"].as_array().into_iter().flatten().enumerate()
                        {
                            line=line.child(self.button(format!("rhine-playlist-{index}-{j}"),text(track,"title"),UiAction::Host("player.play".into(),serde_json::json!({"id":track["id"],"ids":row["tracks"].as_array().unwrap().iter().map(|t|t["id"].clone()).collect::<Vec<_>>()})),cx));
                            line = line.child(self.button(
                                format!("rhine-playlist-{index}-{j}-remove"),
                                "移除",
                                UiAction::Host(
                                    "library.removeFromPlaylist".into(),
                                    serde_json::json!({"playlistId":id,"id":track["id"]}),
                                ),
                                cx,
                            ));
                        }
                    }
                    _ => {}
                }
                line = line.child(div().flex().gap(px(8.)).children(actions.into_iter().map(
                    |(label, method, params)| {
                        self.button(
                            format!("rhine-service-{index}-{method}"),
                            label,
                            UiAction::Host(method.into(), params),
                            cx,
                        )
                    },
                )));
                body = body.child(line);
            }
        }
        body.into_any_element()
    }
}
fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}
fn display(value: &Value) -> String {
    if let Some(s) = value.as_str() {
        s.to_owned()
    } else {
        value.to_string()
    }
}
