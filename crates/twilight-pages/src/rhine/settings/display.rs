use super::controls::choices;
use super::*;
use twilight_gpu_fx::rhine::ArchiveTone;
impl RhineView {
    pub(super) fn settings_display(
        &self,
        w: f32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let pref = &self.preferences;
        let themes = div()
            .flex()
            .gap(px(if w <= 430. { 8. } else { 12. }))
            .children(
                [
                    (ArchiveTone::Day, "晨雾", "暖色玻璃与清透封面"),
                    (ArchiveTone::Night, "月影", "极简星空与透光白卡"),
                ]
                .into_iter()
                .map(|(tone, label, caption)| {
                    let night = tone == ArchiveTone::Night;
                    self.settings_button(
                        if night {
                            "rhine-settings-theme-night"
                        } else {
                            "rhine-settings-theme-day"
                        },
                        "",
                        Action::Choose("theme", if night { "night" } else { "day" }.into()),
                        cx,
                    )
                    .aria_label(label)
                    .aria_toggled((pref.theme == tone).into())
                    .flex_1()
                    .min_w_0()
                    .p(px(if w <= 430. { 10. } else { 12. }))
                    .border_1()
                    .border_color(p.line)
                    .when(pref.theme == tone, |d| {
                        d.border_2()
                            .border_color(p.ink)
                            .p(px(if w <= 430. { 9. } else { 11. }))
                    })
                    .child(
                        div()
                            .relative()
                            .h(px(48.))
                            .mb(px(10.))
                            .bg(linear_gradient(
                                135.,
                                linear_color_stop(rgb(if night { 0x0c1728 } else { 0xded3bd }), 0.),
                                linear_color_stop(rgb(if night { 0x293b50 } else { 0xf0ede4 }), 1.),
                            ))
                            .when(night, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .left(relative(0.64))
                                        .top(relative(0.29))
                                        .size(px(2.))
                                        .rounded_full()
                                        .bg(rgb(0xeee9df)),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(relative(0.34))
                                        .top(relative(0.62))
                                        .size(px(2.))
                                        .rounded_full()
                                        .bg(rgb(0xe0deca)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    )
                    .child(
                        div()
                            .mt(px(5.))
                            .text_size(px(11.))
                            .line_height(px(18.15))
                            .text_color(p.muted)
                            .child(caption),
                    )
                }),
            );
        let appearance = self
            .settings_section("外观")
            .child(themes)
            .child(self.settings_checkbox(
                "defaultCovers",
                "使用默认封面",
                "晨雾用日光，月影用月夜；抽出专辑时显现原图",
                pref.use_default_covers,
                w,
                cx,
            ));
        let q = &pref.render_quality;
        let preset = ["performance", "original", "high", "ultra"]
            .into_iter()
            .find(|preset| {
                serde_json::to_value(
                    RhinePreferences::from_experience(&serde_json::json!({"quality":preset}))
                        .render_quality,
                )
                .ok()
                    == serde_json::to_value(q).ok()
            })
            .unwrap_or("custom");
        let mut quality = div()
            .py(px(22.))
            .border_b_1()
            .border_color(p.line)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("画质"),
                    )
                    .child(self.settings_select(
                        "quality-preset",
                        "画质预设",
                        preset,
                        choices(&[
                            ("performance", "性能"),
                            ("original", "原始"),
                            ("high", "高"),
                            ("ultra", "极高"),
                            ("custom", "自定义"),
                        ]),
                        false,
                        w,
                        cx,
                    )),
            )
            .child(
                self.settings_note(format!(
                    "渲染 {:.0}% · 像素上限 {}× · {}",
                    q.scale,
                    q.pixel_ratio,
                    if q.antialias == "off" {
                        "原始抗锯齿"
                    } else {
                        "SMAA"
                    }
                ))
                .mb(px(20.)),
            )
            .child(self.settings_disclosure(
                "quality",
                if w <= 430. {
                    "精细设置\n     清晰度 / 材质 / 阴影"
                } else {
                    "精细设置   清晰度 / 材质 / 阴影"
                },
                cx,
            ));
        if self.settings.folds.contains("quality") {
            quality = quality.child(self.settings_range(
                "scale",
                "渲染比例",
                "相对屏幕像素，受密度上限限制；高比例改善细线",
                q.scale,
                50.,
                200.,
                5.,
                w,
                cx,
            ));
            for (key, label, note, value, options) in [
                (
                    "pixelRatio",
                    "像素密度上限",
                    "控制高密度屏幕的原生像素倍率",
                    q.pixel_ratio.to_string(),
                    choices(&[("1", "1×"), ("1.5", "1.5×"), ("2", "2×"), ("3", "3×")]),
                ),
                (
                    "antialias",
                    "抗锯齿",
                    "SMAA 平滑模型边缘与后处理结果",
                    q.antialias.clone(),
                    choices(&[("off", "原始"), ("smaa", "SMAA")]),
                ),
                (
                    "anisotropy",
                    "纹理过滤",
                    "改善倾斜视角下的标签细节",
                    q.anisotropy.to_string(),
                    choices(&[
                        ("1", "1×"),
                        ("2", "2×"),
                        ("4", "4×"),
                        ("8", "8×"),
                        ("16", "16×"),
                    ]),
                ),
                (
                    "transmission",
                    "透明材质分辨率",
                    "控制盖板折射画面的清晰度",
                    q.transmission.to_string(),
                    choices(&[
                        ("0.25", "25%"),
                        ("0.5", "50%"),
                        ("0.75", "75%"),
                        ("1", "100%"),
                    ]),
                ),
                (
                    "shadows",
                    "阴影分辨率 · 阵列",
                    "更高分辨率保留更细的投影边缘",
                    q.shadow_size.to_string(),
                    choices(&[
                        ("0", "关闭"),
                        ("1024", "1024"),
                        ("2048", "2048"),
                        ("4096", "4096"),
                    ]),
                ),
                (
                    "aoSamples",
                    "环境遮蔽 · 阵列",
                    "采样越多，接缝暗部越细腻",
                    q.ao_samples.to_string(),
                    choices(&[
                        ("0", "关闭"),
                        ("16", "16 采样"),
                        ("32", "32 采样"),
                        ("64", "64 采样"),
                    ]),
                ),
                (
                    "aoResolution",
                    "遮蔽分辨率 · 阵列",
                    "降低可减轻环境遮蔽的渲染负担",
                    q.ao_resolution.to_string(),
                    choices(&[("0.5", "50%"), ("0.75", "75%"), ("1", "100%")]),
                ),
            ] {
                quality = quality.child(
                    div()
                        .border_t_1()
                        .border_color(p.line)
                        .child(self.settings_select_row(key, label, note, value, options, w, cx)),
                );
            }
            quality=quality.child(div().border_t_1().border_color(p.line).child(self.settings_range("depthOfField","景深强度 · 阵列","0% 关闭；100% 保留原始镜头虚化",q.depth_of_field,0.,150.,5.,w,cx)))
                .child(self.settings_note("清晰度与材质设置同步至 360° 查看器。渲染比例越高，性能开销越大。缓冲上限为 829 万像素，超过硬件限制时会自动降低。"));
        }
        quality = quality.child(self.settings_note("调整立即生效并自动保存。"));
        let display = self
            .settings_section("显示与动画")
            .child(self.settings_checkbox(
                "artistRatios",
                "所有比例使用歌手网格",
                "开启后所有窗口均使用歌手网格；关闭时仅竖屏使用",
                pref.artist_grid_all_ratios,
                w,
                cx,
            ))
            .child(self.settings_checkbox(
                "reduced",
                "减少动态效果",
                "简化镜头、文字与页签动画",
                pref.reduced,
                w,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(16.))
                    .child(
                        self.settings_button(
                            "rhine-settings-fullscreen",
                            "切换全屏",
                            Action::Fullscreen,
                            cx,
                        )
                        .text_color(p.accent),
                    )
                    .child(
                        self.settings_button(
                            "rhine-settings-replay",
                            "重播开场",
                            Action::Replay,
                            cx,
                        )
                        .text_color(p.accent),
                    ),
            );
        let audio = self
            .settings_section("播放与声音")
            .child(self.settings_range(
                "volume",
                "歌曲音量",
                "",
                self.preferences.volume * 100.,
                0.,
                100.,
                1.,
                w,
                cx,
            ))
            .child(self.settings_select_row(
                "song-transition",
                "歌曲衔接",
                "选择切换歌曲时的音量过渡",
                if self.playback.transition.is_empty() {
                    pref.song_transition.clone()
                } else {
                    self.playback.transition.clone()
                },
                choices(&[("fade-in-out", "宿主交叉淡化"), ("gapless", "无缝播放")]),
                w,
                cx,
            ))
            .child(self.settings_checkbox(
                "transition-control",
                "右上歌曲衔接按钮",
                "显示当前模式，点击切换淡入淡出与无缝播放",
                pref.show_song_transition_control,
                w,
                cx,
            ))
            .child(self.settings_checkbox(
                "sound",
                "界面音效",
                "玻璃卡片与终端操作",
                pref.sound,
                w,
                cx,
            ))
            .child(self.settings_range(
                "soundVolume",
                "音效音量",
                "",
                pref.sound_volume * 100.,
                0.,
                100.,
                1.,
                w,
                cx,
            ))
            .child(self.settings_checkbox(
                "bgm",
                "氛围音乐",
                "专辑开始前淡出，停止后淡入",
                pref.bgm,
                w,
                cx,
            ))
            .child(self.settings_range(
                "bgmVolume",
                "氛围音乐音量",
                "",
                pref.bgm_volume * 100.,
                0.,
                100.,
                1.,
                w,
                cx,
            ))
            .child(
                self.settings_button(
                    "rhine-settings-sound-preview",
                    "试听界面音效",
                    Action::PreviewSound,
                    cx,
                )
                .text_color(p.accent),
            )
            .child(self.settings_note("界面音效与氛围音乐由原生音频混音器播放，可分别调节音量。"));
        let output_status = if let Some(e) = self.host_errors.get("audio.read") {
            e.clone()
        } else if self.pending_requests.contains_key("audio.read") {
            "正在连接音频输出…".into()
        } else {
            "Twilight Echo 音频引擎已连接，格式与设备支持由宿主管理。".into()
        };
        let output=self.settings_section("音频输出")
            .child(self.settings_select_row("audio-backend","输出方式","选择歌曲使用的输出方式","twilight",choices(&[("twilight","Twilight Echo 音频引擎")]),w,cx))
            .child(self.settings_note(output_status)).child(self.settings_button("rhine-settings-output-refresh","刷新输出设备 ↻",Action::Query("audio.read"),cx).text_color(p.accent))
            .child(self.settings_note("APE、FLAC、WAV 等格式在本机解码；DSF / DFF 按宿主输出设备能力播放，源文件保持不变。原生输出直接连接所选设备。"));
        let mut developer = div()
            .py(px(22.))
            .border_b_1()
            .border_color(p.line)
            .child(self.settings_disclosure("developer", "高级调试", cx));
        if self.settings.folds.contains("developer") {
            developer = developer
                .child(self.settings_checkbox(
                    "developerMode",
                    "光效调试面板",
                    "调节光带节奏、亮度和范围",
                    pref.developer_mode,
                    w,
                    cx,
                ))
                .child(self.settings_checkbox(
                    "motionDebug",
                    "动画速度调试面板",
                    "统一调整专辑、镜头、文字和光带的动画速度",
                    pref.motion_debug,
                    w,
                    cx,
                ))
                .child(self.settings_note(
                    "两个面板可同时使用。调整立即生效并自动保存；关闭面板后仍保留设置。",
                ));
            let mut buttons = div().flex().flex_wrap().gap(px(16.));
            if pref.developer_mode {
                buttons = buttons.child(
                    self.settings_button(
                        "rhine-settings-open-lighting",
                        "打开光效调试面板",
                        Action::OpenDeveloper(false),
                        cx,
                    )
                    .text_color(p.accent),
                );
            }
            if pref.motion_debug {
                buttons = buttons.child(
                    self.settings_button(
                        "rhine-settings-open-motion",
                        "打开动画速度调试面板",
                        Action::OpenDeveloper(true),
                        cx,
                    )
                    .text_color(p.accent),
                );
            }
            developer = developer.child(
                buttons
                    .child(
                        self.settings_button(
                            "rhine-settings-performance",
                            "复制性能诊断",
                            Action::Performance,
                            cx,
                        )
                        .text_color(p.accent),
                    )
                    .child(
                        self.settings_button(
                            "rhine-settings-reload",
                            "重新载入界面",
                            Action::Reload,
                            cx,
                        )
                        .text_color(p.accent),
                    ),
            );
        }
        let mut about = div()
            .py(px(22.))
            .child(self.settings_disclosure("about", "关于", cx));
        if self.settings.folds.contains("about") {
            about = about.child(self.settings_note("Rhine Music · V0.2.9"));
            let mut license = None;
            for (id, label, url) in [
                (
                    "maintainer",
                    "音乐适配与维护：RonaldDeng ↗",
                    "https://github.com/RonaldDeng/Rhine-Music-Demo".to_string(),
                ),
                (
                    "original",
                    "原版界面：LBEILC / RhineLabUI ↗",
                    "https://github.com/LBEILC/RhineLabUI".to_string(),
                ),
                (
                    "license",
                    "代码 MIT 许可 ↗",
                    format!(
                        "file:///{}",
                        self.package_root
                            .join("dist/licenses/project-mit.txt")
                            .to_string_lossy()
                            .replace('\\', "/")
                    ),
                ),
                (
                    "notice",
                    "版权与资源说明 ↗",
                    "https://github.com/RonaldDeng/Rhine-Music-Demo/blob/v0.2.0/NOTICE.md"
                        .to_string(),
                ),
                (
                    "font",
                    "MiSans 字体许可 ↗",
                    format!(
                        "file:///{}",
                        self.package_root
                            .join("dist/fonts/MiSans-license.pdf")
                            .to_string_lossy()
                            .replace('\\', "/")
                    ),
                ),
            ] {
                let button = self
                    .settings_button(
                        &format!("rhine-settings-link-{id}"),
                        label,
                        Action::Link(url),
                        cx,
                    )
                    .min_h(px(24.))
                    .text_color(p.muted);
                if id == "license" {
                    license = Some(button);
                } else if id == "notice" {
                    about = about.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .children(license.take())
                            .child(button),
                    );
                } else {
                    about = about.child(button);
                }
            }
        }
        div()
            .child(appearance)
            .child(quality)
            .child(display)
            .child(audio)
            .child(output)
            .child(developer)
            .child(about)
    }
}
