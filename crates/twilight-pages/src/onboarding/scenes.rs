use super::*;
impl Ui<'_> {
    pub(super) fn scene(&self, w: &mut Window, cx: &mut App) -> Div {
        use Scene::*;
        let m = self.m;
        let d = &m.flow.draft;
        let l_live = &m.live;
        let loc = self.locale;
        let mut body = col().items_center().gap(px(17.)).w_full();
        match m.flow.scene {
            Welcome => {
                body = body.child(self.head(
                    "T W I L I G H T   E C H O",
                    l(loc, "设置", "Customize "),
                    l(loc, "外观", "Appearance"),
                    "",
                    "",
                ));
                let theme = l_live["theme"].as_str().unwrap_or("system");
                let mut tones = row().gap(px(12.));
                for (k, title, icon) in [
                    ("system", l(loc, "跟随系统", "System"), "circle"),
                    ("pureWhite", l(loc, "浅色", "Light"), "sun"),
                    ("dark", l(loc, "深色", "Dark"), "moon"),
                ] {
                    let on = theme == k || (theme == "light" && k == "pureWhite");
                    tones = tones.child(
                        self.action(
                            &format!("theme-{k}"),
                            title,
                            self.live("theme", k),
                            true,
                            gpui::Role::RadioButton,
                            Some(on),
                            col()
                                .min_w(px(66.))
                                .h(px(78.))
                                .px(px(12.))
                                .items_center()
                                .justify_center()
                                .gap(px(8.))
                                .rounded(px(17.))
                                .bg(self.card)
                                .border_1()
                                .border_color(if on { self.accent } else { self.line })
                                .child(glyph(icon, 23., self.accent))
                                .child(txt(title, 13., self.ink)),
                            w,
                            cx,
                        ),
                    )
                }
                body = body.child(self.rise.row("div", "onb-theme-row", tones));
                let mut accents = row().gap(px(12.));
                let current = l_live[if self.dark {
                    "darkAccentColor"
                } else {
                    "lightAccentColor"
                }]
                .as_str()
                .unwrap_or("blue");
                for (k, title) in [
                    ("violet", l(loc, "紫罗兰", "Violet")),
                    ("blue", l(loc, "蓝", "Blue")),
                    ("emerald", l(loc, "翠绿", "Emerald")),
                    ("rose", l(loc, "玫瑰", "Rose")),
                    ("amber", l(loc, "琥珀", "Amber")),
                    ("slate", l(loc, "石板", "Slate")),
                ] {
                    let on = k == current;
                    accents = accents.child(
                        self.action(
                            &format!("accent-{k}"),
                            title,
                            self.live("accent", k),
                            true,
                            gpui::Role::RadioButton,
                            Some(on),
                            row()
                                .size(px(34.))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(color(accent_hex(k)))
                                .when(on, |b| {
                                    b.child(twilight_ui::icons::prime_icon(
                                        "check",
                                        px(15.),
                                        color(0xffffff),
                                    ))
                                }),
                            w,
                            cx,
                        ),
                    )
                }
                body = body
                    .child(self.rise.row("div", "onb-swatch-row", accents))
                    .child(self.rise.row(
                        "div",
                        "onb-segmented",
                        self.pills(
                            "uiDensity",
                            &[
                                ("compact", l(loc, "紧凑", "Compact")),
                                ("standard", l(loc, "标准", "Standard")),
                                ("comfortable", l(loc, "舒展", "Comfortable")),
                            ],
                            l_live["uiDensity"].as_str().unwrap_or("standard"),
                            true,
                            w,
                            cx,
                        ),
                    ));
                let colors = if self.dark {
                    [
                        ("#17181a", l(loc, "炭黑", "Charcoal")),
                        ("#111214", l(loc, "墨黑", "Ink Black")),
                        ("#09090b", l(loc, "纯黑", "Pure Black")),
                        ("#0f172a", l(loc, "深石板", "Deep Slate")),
                        ("#111827", l(loc, "深海", "Deep Sea")),
                        ("#17172a", l(loc, "夜靛", "Night Indigo")),
                    ]
                } else {
                    [
                        ("#f4f4f7", l(loc, "纸白", "Paper White")),
                        ("#f8fafc", l(loc, "雪白", "Snow White")),
                        ("#f1f5f9", l(loc, "雾灰", "Mist Gray")),
                        ("#eff6ff", l(loc, "蓝雾", "Blue Mist")),
                        ("#eef2ff", l(loc, "靛雾", "Indigo Mist")),
                        ("#f5f3ff", l(loc, "紫雾", "Violet Mist")),
                    ]
                };
                let g = &l_live["appBackground"]["global"];
                let key = if self.dark { "dark" } else { "light" };
                let mut sw = row().gap(px(10.)).flex_wrap().justify_center();
                for (i, (hex, label)) in colors.iter().enumerate() {
                    let selected = g["kind"] != "image"
                        && g[key].as_str().is_some_and(|s| s.eq_ignore_ascii_case(hex));
                    sw = sw.child(
                        self.action(
                            &format!("bg-{i}"),
                            label,
                            self.live("bg", *hex),
                            true,
                            gpui::Role::RadioButton,
                            Some(selected),
                            row()
                                .w(px(41.))
                                .h(px(27.))
                                .justify_center()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(if selected { self.accent } else { self.line })
                                .bg(rgb(u32::from_str_radix(&hex[1..], 16).unwrap()))
                                .when(selected, |e| {
                                    e.child(twilight_ui::icons::prime_icon(
                                        "check",
                                        px(12.),
                                        self.accent,
                                    ))
                                }),
                            w,
                            cx,
                        ),
                    )
                }
                sw = sw.child(
                    self.action(
                        "picture",
                        l(loc, "导入背景图片", "Import Background Image"),
                        Action::Picture,
                        true,
                        gpui::Role::Button,
                        None,
                        row()
                            .w(px(41.))
                            .h(px(27.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(self.accent)
                            .justify_center()
                            .child(twilight_ui::icons::prime_icon(
                                "image",
                                px(15.),
                                self.accent,
                            )),
                        w,
                        cx,
                    ),
                );
                if g["kind"] == "image" {
                    sw = sw.child(self.button(
                        "remove-picture",
                        l(loc, "移除背景图片", "Remove Background Image"),
                        self.live("clearPicture", true),
                        true,
                        false,
                        w,
                        cx,
                    ))
                }
                body = body.child(self.rise.row("div", "onb-bg-row", sw));
                if l_live["reducedMotion"] == true {
                    body = body.child(self.rise.row(
                        "div",
                        "onb-segmented onb-motion-row",
                        self.pills(
                            "motionPreference",
                            &[
                                ("system", l(loc, "跟随系统", "System")),
                                ("full", l(loc, "完整动效", "Full Motion")),
                                ("reduced", l(loc, "减弱动效", "Reduced Motion")),
                            ],
                            l_live["motionPreference"].as_str().unwrap_or("system"),
                            true,
                            w,
                            cx,
                        ),
                    ))
                }
            }
            Usage => {
                body = body.child(self.head(
                    l(loc, "听 歌 习 惯", "L I S T E N I N G   H A B I T S"),
                    l(loc, "你平时更常听", "Where do you listen to "),
                    l(loc, "哪里的音乐", "music"),
                    l(loc, "？", "?"),
                    l(
                        loc,
                        "用于选择启动主页，之后可在设置中更改。",
                        "Used to pick your startup home page. You can change this later in Settings.",
                    ),
                ));
                let mut cards = super::usage::group(self.width);
                for (k, t, h, i) in [
                    (
                        "local",
                        l(loc, "本地音乐", "Local Music"),
                        l(loc, "电脑上的音乐文件", "Music files on this computer"),
                        "server",
                    ),
                    (
                        "streaming",
                        l(loc, "流媒体", "Streaming"),
                        l(
                            loc,
                            "在线曲库、歌单和推荐",
                            "Online catalog, playlists, and picks",
                        ),
                        "cloud",
                    ),
                    (
                        "both",
                        l(loc, "两者都要", "Both"),
                        l(loc, "本地音乐和在线音乐", "Local files and online music"),
                        "intersect",
                    ),
                ] {
                    cards = cards.child(self.choice(
                        &format!("usage-{k}"),
                        t,
                        h,
                        i,
                        Some(d["usage"] == k),
                        super::usage::width(self.width),
                        self.pick("usage", k),
                        w,
                        cx,
                    ))
                }
                body = body.child(self.rise.row("div", "onb-cards", cards));
            }
            Local => {
                body = body.child(self.head(
                    l(loc, "本 地 曲 库", "L O C A L   L I B R A R Y"),
                    l(loc, "你的音乐", "Where is your "),
                    l(loc, "放在哪里", "music"),
                    l(loc, "？", " stored?"),
                    l(
                        loc,
                        "选择存放音乐的文件夹，Twilight Echo 会在后台扫描并整理曲目、封面与元数据。",
                        "Choose folders with your music. Twilight Echo scans and organizes tracks, artwork, and metadata in the background.",
                    ),
                ));
                let mut folders = self.surface().p(px(14.)).gap(px(8.));
                for (i, f) in l_live["folders"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .enumerate()
                {
                    folders = folders.child(
                        row()
                            .w_full()
                            .justify_between()
                            .child(
                                col()
                                    .flex_1()
                                    .overflow_hidden()
                                    .child(txt(
                                        f.rsplit(['/', '\\']).next().unwrap_or(f),
                                        14.,
                                        self.ink,
                                    ))
                                    .child(txt(f, 12., self.muted)),
                            )
                            .child(self.button(
                                &format!("remove-{i}"),
                                l(loc, "移除", "Remove"),
                                Action::Remove(f.into()),
                                true,
                                false,
                                w,
                                cx,
                            )),
                    )
                }
                folders = folders.child(self.button(
                    "folder",
                    l(loc, "＋  添加音乐文件夹", "+  Add Music Folder"),
                    Action::Folder,
                    true,
                    false,
                    w,
                    cx,
                ));
                let mut opts = self.surface();
                for (k, t, h) in [
                    (
                        "watchLibrary",
                        l(loc, "自动同步文件夹变化", "Watch folders for changes"),
                        l(
                            loc,
                            "新增或删除音乐时自动更新曲库，无需手动刷新。",
                            "Automatically update your library when files are added or removed.",
                        ),
                    ),
                    (
                        "autoAnalyzeBpm",
                        l(
                            loc,
                            "后台分析 BPM 与响度",
                            "Analyze BPM & loudness in background",
                        ),
                        l(
                            loc,
                            "在空闲时分析曲目节奏与响度，用于智能歌单与音量匹配。",
                            "Analyze tempo and loudness when idle for smart transitions and volume matching.",
                        ),
                    ),
                    (
                        "onlineLyricsFallback",
                        l(loc, "缺歌词时联网补齐", "Fetch missing lyrics online"),
                        l(
                            loc,
                            "本地文件没有歌词时，可从在线歌词库搜索；关闭后完全不发起该请求。",
                            "Search online lyrics when local files have none; never sends requests when disabled.",
                        ),
                    ),
                ] {
                    let on = d[k] == true;
                    opts = opts.child(self.toggle(k, t, h, on, self.pick(k, !on), w, cx))
                }
                body = body
                    .child(self.section().child(self.rise.row("div","onb-panel",folders)).child(self.rise.row("div","onb-panel",opts)))
                    .child(self.rise.row("p","onb-hint",self.note(l(
                        loc,
                        "也可以先跳过，之后在 设置 → 通用 中添加。",
                        "You can skip this for now and add folders later in Settings → General.",
                    ))));
            }
            Streaming => {
                body = body.child(self.head(
                    l(loc, "流 媒 体", "S T R E A M I N G"),
                    l(loc, "连接", "Connect "),
                    l(loc, "网易云音乐", "NetEase Cloud Music"),
                    "",
                    l(
                        loc,
                        "登录后同步歌单、收藏和每日推荐。也可以跳过。",
                        "Sign in to sync playlists, favorites, and daily picks. Or skip for now.",
                    ),
                ));
                let mut login = row().gap(px(12.)).justify_center().flex_wrap();
                for (on, t, h, i) in [
                    (
                        true,
                        l(loc, "完成后立即登录", "Sign in right after"),
                        l(
                            loc,
                            "向导结束后打开扫码登录页，一步接入你的曲库",
                            "Open QR sign-in after setup to connect your library immediately",
                        ),
                        "qrcode",
                    ),
                    (
                        false,
                        l(loc, "稍后再说", "Maybe later"),
                        l(
                            loc,
                            "先随便逛逛，需要时再从标题栏登录",
                            "Explore first and sign in anytime from the title bar",
                        ),
                        "compass",
                    ),
                ] {
                    login = login.child(self.choice(
                        if on { "login-now" } else { "login-later" },
                        t,
                        h,
                        i,
                        Some((d["wantsStreamingLogin"] == true) == on),
                        ((self.width - 64.) / 2.).min(224.),
                        self.pick("wantsStreamingLogin", on),
                        w,
                        cx,
                    ))
                }
                body = body
                    .child(self.rise.row("div", "onb-cards", login))
                    .child(self.rise.row(
                        "div",
                        "onb-segmented",
                        self.pills(
                            "ncmPlaybackQuality",
                            &[
                                ("auto", l(loc, "自动", "Auto")),
                                ("standard", l(loc, "标准", "Standard")),
                                ("exhigh", l(loc, "极高", "Very High")),
                                ("lossless", l(loc, "无损", "Lossless")),
                                ("hires", "Hi-Res"),
                            ],
                            d["ncmPlaybackQuality"].as_str().unwrap_or("auto"),
                            false,
                            w,
                            cx,
                        ),
                    ))
                    .child(
                        self.rise.row(
                            "div",
                            "onb-segmented is-small",
                            self.pills(
                                "cachePolicy.streamingAudio",
                                &[
                                    ("provider", l(loc, "跟随来源规则", "Follow Provider Rules")),
                                    ("off", l(loc, "不缓存音频", "Do Not Cache Audio")),
                                ],
                                d["cachePolicy"]["streamingAudio"]
                                    .as_str()
                                    .unwrap_or("provider"),
                                false,
                                w,
                                cx,
                            ),
                        ),
                    );
                let mut panel = self
                    .surface()
                    .child(self.toggle(
                        "market",
                        l(loc, "完成后逛逛插件市场", "Browse Extensions afterward"),
                        l(
                            loc,
                            "安装更多音乐源与主题插件，扩展你的聆听版图。",
                            "Install more music sources and theme plugins to expand your listening.",
                        ),
                        d["wantsPluginMarket"] == true,
                        self.pick("wantsPluginMarket", d["wantsPluginMarket"] != true),
                        w,
                        cx,
                    ))
                    .child(self.disclose(
                        "proxy",
                        l(loc, "网络代理（连接不上时再设置）", "Network Proxy (optional)"),
                        w,
                        cx,
                    ));
                if m.expanded {
                    panel = panel.child(self.pills(
                        "proxyMode",
                        &[
                            ("auto", l(loc, "跟随系统", "System")),
                            ("custom", l(loc, "自定义", "Custom")),
                            ("off", l(loc, "直连", "Direct")),
                        ],
                        l_live["proxyMode"].as_str().unwrap_or("auto"),
                        true,
                        w,
                        cx,
                    ));
                    if l_live["proxyMode"] == "custom" {
                        for (k, ph) in [
                            ("proxyHost", l(loc, "代理地址", "Proxy Host")),
                            ("proxyPort", l(loc, "端口", "Port")),
                        ] {
                            let bus = self.bus.clone();
                            let serial = m.flow.serial;
                            let v = l_live[k]
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| l_live[k].to_string());
                            let key = format!("onb-{k}");
                            let (focus, mark) = self.focus_entry(&key, w, cx);
                            panel = panel.child(
                                div()
                                    .on_children_prepainted(move |bounds, _, _| {
                                        mark.set(bounds.first().copied())
                                    })
                                    .child(
                                        BohrInput::new(key, v)
                                            .track_focus(focus)
                                            .placeholder(ph)
                                            .commit_on_blur()
                                            .on_change(move |v, _, _| {
                                                bus.dispatch(&DialogsAction::Onboarding(
                                                    serial,
                                                    Action::Live(k.into(), json!(v)),
                                                ))
                                            }),
                                    ),
                            )
                        }
                    }
                }
                body =
                    body.child(self.section().child(self.rise.row("div","onb-panel",panel))).child(self.rise.row("p","onb-hint",self.note(
                        l(
                            loc,
                            "无损与 Hi-Res 音质需要相应会员权益；音频缓存默认遵循音乐来源的规则。",
                            "Lossless and Hi-Res quality require a corresponding subscription; audio caching follows provider rules by default.",
                        ),
                    )));
            }
            Player => {
                body = body
                    .child(self.head(
                        l(loc, "播 放 器 形 态", "P L A Y E R   L A Y O U T"),
                        l(loc, "选择", "Choose "),
                        l(loc, "播放控制", "playback controls"),
                        l(loc, "的位置", " placement"),
                        l(
                            loc,
                            "主页和播放页可以分别设置，选择会在完成引导时保存。",
                            "Home and Now Playing can be configured separately and are saved when setup finishes.",
                        ),
                    ))
                    .child(self.rise.row("div","onb-segmented is-small",row()
                            .gap(px(4.))
                            .child(self.button(
                                "edit-home",
                                l(loc, "主页", "Home"),
                                Action::PlayerPage(false),
                                true,
                                !m.playing,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "edit-playing",
                                l(loc, "播放页", "Now Playing"),
                                Action::PlayerPage(true),
                                true,
                                m.playing,
                                w,
                                cx,
                            ))));
                let shape = if m.playing {
                    "playerBar.playingPageMode"
                } else {
                    "playerBar.mode"
                };
                let mut r = row().flex_wrap().justify_center().gap(px(12.));
                for (k, t, h, i) in [
                    (
                        "standard",
                        l(loc, "标准播放栏", "Standard Bar"),
                        l(
                            loc,
                            "封面、进度与全部控制都在主窗口底部",
                            "Cover, progress, and all controls along the bottom",
                        ),
                        "sliders-h",
                    ),
                    (
                        "mini",
                        l(loc, "迷你胶囊", "Mini Pill"),
                        l(loc, "胶囊形播放控制", "Floating pill playback controls"),
                        "minus",
                    ),
                    (
                        "compact",
                        l(loc, "紧凑模式", "Compact"),
                        l(loc, "贴边播放控制", "Edge-docked playback controls"),
                        "bars",
                    ),
                ] {
                    r = r.child(self.choice(
                        &format!("mode-{k}"),
                        t,
                        h,
                        i,
                        Some(self.bar_mode() == k),
                        ((self.width - 72.) / 3.).clamp(122., 193.),
                        self.pick(shape, k),
                        w,
                        cx,
                    ))
                }
                let bar = &d["playerBar"];
                let vis = if m.playing && bar["playingPageVisibility"] != "inherit" {
                    &bar["playingPageVisibility"]
                } else {
                    &bar["visibility"]
                };
                let key = if m.playing {
                    "playerBar.playingPageVisibility"
                } else {
                    "playerBar.visibility"
                };
                let visrow = self.surface().p(px(13.)).child(
                    row()
                        .flex_wrap()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            col()
                                .child(
                                    txt(
                                        l(loc, "播放栏可见性", "Player Bar Visibility"),
                                        14.,
                                        self.ink,
                                    )
                                    .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(txt(
                                    if m.playing {
                                        l(
                                            loc,
                                            "播放页上的控制什么时候出现。",
                                            "When controls appear on the Now Playing page.",
                                        )
                                    } else {
                                        l(
                                            loc,
                                            "主页的播放控制什么时候出现。",
                                            "When playback controls appear on Home.",
                                        )
                                    },
                                    12.,
                                    self.muted,
                                )),
                        )
                        .child(self.pills(
                            key,
                            &[
                                ("visible", l(loc, "常显", "Always Show")),
                                ("autoHide", l(loc, "指针靠近时浮现", "Show on Hover")),
                                ("hidden", l(loc, "隐藏播放栏", "Hidden")),
                            ],
                            vis.as_str().unwrap_or("visible"),
                            false,
                            w,
                            cx,
                        )),
                );
                let mut opts = self.surface().child(self.disclose(
                    "mini",
                    l(loc, "独立迷你播放器选项", "Standalone Mini Player Options"),
                    w,
                    cx,
                ));
                if m.expanded {
                    for (k, t, h, on) in [
                        (
                            "miniPlayer.showInTaskbar",
                            l(loc, "在任务栏显示", "Show in Taskbar"),
                            l(
                                loc,
                                "在 Windows 任务栏中保留迷你播放器",
                                "Keep Mini Player visible in the Windows taskbar",
                            ),
                            d["miniPlayer"]["showInTaskbar"] == true,
                        ),
                        (
                            "miniPlayer.alwaysOnTop",
                            l(loc, "窗口置顶", "Always on Top"),
                            l(loc, "保持在其他窗口之上", "Keep above other windows"),
                            d["miniPlayer"]["alwaysOnTop"] == true,
                        ),
                        (
                            "openMiniPlayerOnFinish",
                            l(loc, "完成后打开迷你播放器", "Open Mini Player on Finish"),
                            l(
                                loc,
                                "保存后切换到独立迷你窗口",
                                "Switch to the standalone mini window after saving",
                            ),
                            d["openMiniPlayerOnFinish"] == true,
                        ),
                    ] {
                        opts = opts.child(self.toggle(k, t, h, on, self.pick(k, !on), w, cx))
                    }
                }
                body = body
                    .child(self.rise.row("div","onb-cards onb-player-shape-cards has-selection",r))
                    .child(self.section().child(self.rise.row("div","onb-panel onb-visibility-panel",visrow)).child(self.rise.row("details","onb-panel onb-player-extras",opts)))
                    .child(self.rise.row("p","onb-hint",self.note(l(
                        loc,
                        "这些选择都可以在 设置 → 外观 / 播放栏 中随时修改。",
                        "All of these options can be changed anytime in Settings → Appearance / Player Bar.",
                    ))));
            }
            Audio => {
                body = body.child(self.head(
                    l(loc, "声 音 输 出", "A U D I O   O U T P U T"),
                    l(loc, "选择", "Select "),
                    l(loc, "输出设备", "output device"),
                    "",
                    l(
                        loc,
                        "独占模式会占用所选设备，其他应用可能无法使用。",
                        "Exclusive mode takes over the selected device and may block other apps.",
                    ),
                ));
                let devices = &m.devices;
                let mut dev = self.surface().p(px(8.)).gap(px(3.));
                if m.discover {
                    dev = dev.child(
                        txt(
                            l(loc, "正在读取输出设备…", "Reading output devices…"),
                            14.,
                            self.muted,
                        )
                        .p(px(12.)),
                    )
                } else if !m.audio_error.is_empty() {
                    dev = dev
                        .child(txt(&m.audio_error, 13., self.muted))
                        .child(self.button(
                            "devices-retry",
                            l(loc, "重新读取设备", "Reload Devices"),
                            Action::Devices,
                            true,
                            false,
                            w,
                            cx,
                        ))
                }
                if devices.is_object() {
                    for (i, v) in std::iter::once(
                        json!({"id":"auto","label": l(loc, "系统默认", "System Default")}),
                    )
                    .chain(devices["devices"].as_array().into_iter().flatten().cloned())
                    .enumerate()
                    {
                        let id = v["id"].as_str().unwrap_or("");
                        let name = v["label"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .or_else(|| v["name"].as_str())
                            .unwrap_or(id);
                        let on = devices["device"] == id;
                        let mut specs = Vec::new();
                        if let Some(n) = v["channelCount"].as_u64().filter(|n| *n > 0) {
                            specs.push(format!("{n}ch"))
                        }
                        let max = |key: &str| {
                            v[key]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_u64)
                                .max()
                        };
                        if let Some(hz) = max("sampleRates").filter(|v| *v > 0) {
                            specs.push(if hz < 1000 {
                                format!("{hz}Hz")
                            } else if hz % 1000 == 0 {
                                format!("{}kHz", hz / 1000)
                            } else {
                                format!("{:.1}kHz", hz as f64 / 1000.)
                            })
                        }
                        if let Some(bits) = max("bitDepths").filter(|v| *v > 0) {
                            specs.push(format!("{bits}bit"))
                        }
                        let hint = if !specs.is_empty() {
                            specs.join(" · ")
                        } else if i == 0 {
                            l(loc, "跟随系统默认输出", "Follow system default output").into()
                        } else if v["isDefault"] == true {
                            l(loc, "系统默认设备", "System default device").into()
                        } else {
                            l(loc, "原生输出设备", "Native output device").into()
                        };
                        let tags = format!("{name} {id} {}", v["backend"].as_str().unwrap_or(""))
                            .to_lowercase();
                        let icon = if [
                            "speaker",
                            "soundbar",
                            "monitor",
                            "音响",
                            "音箱",
                            "扬声器",
                            "喇叭",
                        ]
                        .iter()
                        .any(|x| tags.contains(x))
                        {
                            "speaker-hifi"
                        } else if ["usb", "dac", "asio", "hifi", "exclusive"]
                            .iter()
                            .any(|x| tags.contains(x))
                        {
                            "cpu"
                        } else {
                            "headphones"
                        };
                        let dsd = if v["nativeDsdSupportState"] == "verified"
                            || v["supportsNativeDsd"] == true
                        {
                            Some("Native DSD")
                        } else if v["dopSupportState"] == "verified" || v["supportsDop"] == true {
                            Some("DoP")
                        } else {
                            None
                        };
                        dev = dev.child(
                            self.action(
                                &format!("device-{i}"),
                                name,
                                Action::Device(id.into()),
                                true,
                                gpui::Role::RadioButton,
                                Some(on),
                                row()
                                    .w(px(self.body - 18.))
                                    .gap(px(12.))
                                    .p(px(13.))
                                    .rounded(px(12.))
                                    .when(on, |b| b.border_1().border_color(self.accent))
                                    .child(glyph(icon, 18., self.accent))
                                    .child(
                                        col()
                                            .flex_1()
                                            .child(txt(name, 14., self.ink))
                                            .child(txt(hint, 12., self.muted)),
                                    )
                                    .when_some(dsd, |b, label| {
                                        b.child(
                                            txt(label, 11., self.accent)
                                                .px(px(8.))
                                                .rounded_full()
                                                .bg(self.accent.opacity(0.12)),
                                        )
                                    })
                                    .when(
                                        v["supportsExclusive"] == true
                                            || i == 0 && devices["exclusiveAvailable"] == true,
                                        |b| {
                                            b.child(
                                                txt(l(loc, "独占", "Exclusive"), 11., self.accent)
                                                    .px(px(8.))
                                                    .rounded_full()
                                                    .bg(self.accent.opacity(0.12)),
                                            )
                                        },
                                    )
                                    .when(on, |b| {
                                        b.child(twilight_ui::icons::prime_icon(
                                            "check",
                                            px(13.),
                                            self.accent,
                                        ))
                                    }),
                                w,
                                cx,
                            ),
                        );
                    }
                }
                let vol = l_live["volume"].as_f64().unwrap_or(0.7);
                let bus = self.bus.clone();
                let keys = bus.clone();
                let g = m.flow.serial;
                let (volume_focus, mark) = self.focus_entry("onb-volume", w, cx);
                body = body
                    .child(self.section().child(self.rise.row("div","onb-panel onb-device-panel",dev)))
                    .child(self.rise.row("div","onb-audio-test",row()
                            .gap(px(10.))
                            .flex_wrap()
                            .justify_center()
                            .child(self.button(
                                "tone",
                                if m.tone {
                                    l(loc, "停止试听", "Stop Test Tone")
                                } else {
                                    l(loc, "试听当前设备", "Test Current Device")
                                },
                                Action::Tone,
                                devices.is_object(),
                                false,
                                w,
                                cx,
                            ))
                            .child(self.note(l(
                                loc,
                                "播放约 2 秒测试音：先左声道，再右声道。",
                                "Plays a ~2s test tone: left channel first, then right channel.",
                            )))))
                    .child(self.rise.row("label","onb-test-volume",row()
                            .gap(px(10.))
                            .child(txt(l(loc, "音量", "Volume"), 12., self.muted))
                            .child(
                                div()
                                    .on_children_prepainted(move |b, _, _| {
                                        mark.set(b.first().copied())
                                    })
                                    .id("onb-volume-control")
                                    .w(px((self.width * 0.8).min(340.)))
                                    .track_focus(&volume_focus)
                                    .tab_stop(true)
                                    .role(gpui::Role::Slider)
                                    .aria_label(l(loc, "试听音量", "Test Volume"))
                                    .on_key_down(move |e, w, cx| {
                                        let next = match e.keystroke.key.as_str() {
                                            "left" | "down" => vol - 0.01,
                                            "right" | "up" => vol + 0.01,
                                            "home" => 0.,
                                            "end" => 1.,
                                            _ => return,
                                        };
                                        keys.dispatch(&DialogsAction::Onboarding(
                                            g,
                                            Action::Volume(next.clamp(0., 1.)),
                                        ));
                                        w.prevent_default();
                                        cx.stop_propagation()
                                    })
                                    .child(
                                        BohrSlider::new("onb-volume", vol * 100., 0., 100.)
                                            .on_change(move |v, _, _, _| {
                                                bus.dispatch(&DialogsAction::Onboarding(
                                                    g,
                                                    Action::Volume(v / 100.),
                                                ))
                                            }),
                                    ),
                            )
                            .child(txt(format!("{:.0}%", vol * 100.), 12., self.muted))));
                let mut r = row().gap(px(12.));
                for (on, t, h, i) in [
                    (
                        false,
                        l(loc, "兼容模式", "Compatible Mode"),
                        l(
                            loc,
                            "与其他应用共享声音输出，省心的默认选择",
                            "Share audio output with other apps; hassle-free default",
                        ),
                        "th-large",
                    ),
                    (
                        true,
                        l(loc, "HiFi 独占", "HiFi Exclusive"),
                        l(
                            loc,
                            "WASAPI 独占输出，按位精确、无重采样",
                            "WASAPI exclusive output, bit-exact with no resampling",
                        ),
                        "bolt",
                    ),
                ] {
                    let card = self.choice(
                        if on { "exclusive" } else { "shared" },
                        t,
                        h,
                        i,
                        Some((d["audioExclusiveMode"] == true) == on),
                        ((self.width - 64.) / 2.).min(224.),
                        self.pick("audioExclusiveMode", on),
                        w,
                        cx,
                    );
                    r = r.child(
                        div()
                            .when(on && devices["exclusiveAvailable"] != true, |e| {
                                e.opacity(0.46)
                            })
                            .child(card),
                    )
                }
                body = body
                    .child(self.rise.row("div","onb-cards has-selection",r))
                    .child(self.section().child(self.rise.row("div","onb-panel",self.surface().child(self.toggle(
                        "gain",
                        l(loc, "响度匹配", "Loudness Matching"),
                        l(
                            loc,
                            "抹平不同专辑之间的音量差异，深夜切歌不再被吓一跳。",
                            "Even out volume differences across albums so track changes never startle you.",
                        ),
                        l_live["gain"] == true,
                        Action::Gain,
                        w,
                        cx,
                    )))))
                    .child(self.rise.row("p","onb-hint",self.note(l(
                        loc,
                        "设备与链路可随时在 设置 → 播放 中调整；DSD、ASIO 等进阶选项也在那里。",
                        "Device and chain settings can be adjusted anytime in Settings → Playback, including DSD and ASIO.",
                    ))));
            }
            System => {
                body = body.child(self.head(
                    l(
                        loc,
                        "任 务 栏 与 后 台",
                        "T A S K B A R   &   B A C K G R O U N D",
                    ),
                    l(loc, "让它", "Fit into "),
                    l(loc, "融入你的桌面", "your desktop"),
                    "",
                    "",
                ));
                let mut r = row().gap(px(12.)).justify_center().flex_wrap();
                for (k, t, h, i) in [
                    (
                        "quit",
                        l(loc, "直接退出", "Quit Directly"),
                        l(
                            loc,
                            "关闭窗口就是结束应用",
                            "Closing the window exits the app",
                        ),
                        "power-off",
                    ),
                    (
                        "tray",
                        l(loc, "进入托盘", "Minimize to Tray"),
                        l(
                            loc,
                            "音乐继续播放，从系统托盘唤回",
                            "Keep music playing and restore from the system tray",
                        ),
                        "inbox",
                    ),
                    (
                        "miniPlayer",
                        l(loc, "切换迷你播放器", "Switch to Mini Player"),
                        l(
                            loc,
                            "收起主窗口，显示迷你播放器",
                            "Hide the main window and show the Mini Player",
                        ),
                        "window-maximize",
                    ),
                ] {
                    r = r.child(self.choice(
                        &format!("close-{k}"),
                        t,
                        h,
                        i,
                        Some(d["closeWindowBehavior"] == k),
                        ((self.width - 72.) / 3.).clamp(122., 192.),
                        self.pick("closeWindowBehavior", k),
                        w,
                        cx,
                    ))
                }
                body = body.child(self.rise.row(
                    "div",
                    "onb-cards onb-close-behavior-cards has-selection",
                    r,
                ));
                let mut groups = self.section();
                for group in [
                    [
                        (
                            "taskbarThumbarButtonsEnabled",
                            l(loc, "任务栏缩略图按钮", "Taskbar Thumbnail Buttons"),
                            l(
                                loc,
                                "悬停在 Windows 任务栏图标上，即可切歌、播放/暂停和喜欢歌曲。",
                                "Hover over the Windows taskbar icon to skip, play/pause, or favorite tracks.",
                            ),
                        ),
                        (
                            "smtcEnabled",
                            l(loc, "系统媒体控制（SMTC）", "System Media Controls (SMTC)"),
                            l(
                                loc,
                                "让系统音量条、媒体键与锁屏界面显示正在播放的歌曲。",
                                "Show the current track on the system volume flyout, media keys, and lock screen.",
                            ),
                        ),
                        (
                            "globalShortcuts",
                            l(loc, "全局快捷键", "Global Shortcuts"),
                            l(
                                loc,
                                "在其他应用中切歌或暂停。",
                                "Skip or pause playback while using other apps.",
                            ),
                        ),
                    ],
                    [
                        (
                            "launchAtLogin",
                            l(loc, "开机自动启动", "Launch at Login"),
                            l(
                                loc,
                                "登录系统后在后台静候，随时开始播放。",
                                "Start quietly in the background when you sign in.",
                            ),
                        ),
                        (
                            "playbackResumeMode",
                            l(loc, "记住播放进度", "Remember Playback Position"),
                            l(
                                loc,
                                "下次启动时从上次停下的那首歌、那一秒继续。",
                                "Resume from the exact track and timestamp next time you launch.",
                            ),
                        ),
                        (
                            "discordRpcEnabled",
                            l(loc, "Discord 状态展示", "Discord Rich Presence"),
                            l(
                                loc,
                                "把正在听的歌曲展示在你的 Discord 个人状态上。",
                                "Display what you are listening to on your Discord profile.",
                            ),
                        ),
                    ],
                ] {
                    let mut opts = self.surface();
                    for (k, t, h) in group {
                        let resume = k == "playbackResumeMode";
                        let on = if resume { d[k] != "off" } else { d[k] == true };
                        opts = opts.child(self.toggle(
                            k,
                            t,
                            h,
                            on,
                            self.pick(
                                k,
                                if resume {
                                    json!(if on { "off" } else { "trackAndPosition" })
                                } else {
                                    json!(!on)
                                },
                            ),
                            w,
                            cx,
                        ))
                    }
                    groups = groups.child(self.rise.row("div", "onb-panel", opts))
                }
                body = body.child(groups);
            }
            Finish => {
                // Floating notes are an absolute sibling with animation:none, not a rising layout row.
                self.rise.decoration("onb-notes");
                let parts = super::finish::Parts::new(self, w, cx);
                body = body
                    .relative()
                    .child(parts.notes())
                    .child(self.rise.row("div", "onb-eq", parts.eq()))
                    .child(self.head(
                        l(
                            loc,
                            "你 的 聆 听 设 置",
                            "Y O U R   L I S T E N I N G   S E T U P",
                        ),
                        l(loc, "准备", "Ready to "),
                        l(loc, "开始", "begin"),
                        "",
                        l(
                            loc,
                            "确认这些选择，点击卡片右上角可返回修改。",
                            "Review your choices; click the top-right of any card to edit.",
                        ),
                    ));
                if d["usage"] != "streaming" {
                    let progress = &l_live["scanProgress"];
                    let label = if let Some(total) = progress["total"].as_u64() {
                        let current = progress["current"].as_u64().unwrap_or_default();
                        Some(if progress["phase"] == "enumerating" {
                            if loc.is_en() {
                                format!("Organizing library… found {total} files")
                            } else {
                                format!("正在整理曲库…发现 {total} 个文件")
                            }
                        } else if loc.is_en() {
                            format!("Organizing library… {current} / {total}")
                        } else {
                            format!("正在整理曲库…{current} / {total}")
                        })
                    } else {
                        l_live["tracks"].as_u64().filter(|n| *n > 0).map(|n| {
                            if loc.is_en() {
                                format!("Library ready, {n} tracks")
                            } else {
                                format!("曲库已就绪，共 {n} 首")
                            }
                        })
                    };
                    if let Some(label) = label {
                        if cx
                            .try_global::<twilight_ui::audit::NativeUiAudit>()
                            .is_some()
                        {
                            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                                .values
                                .insert("finish-scan-text".into(), label.clone());
                        }
                        body = body.child(
                            self.rise.row(
                                "p",
                                "onb-scan-status",
                                row()
                                    .gap(px(8.))
                                    .items_center()
                                    .px(px(18.))
                                    .py(px(8.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(self.line)
                                    .bg(self.card)
                                    .child(parts.record())
                                    .child(txt(label, 12.5, self.muted)),
                            ),
                        );
                    }
                }
                let mut tiles = vec![];
                let folders = l_live["folders"].as_array().map_or(0, Vec::len);
                if d["usage"] != "streaming" {
                    let track_count = l_live["tracks"].as_u64().unwrap_or(0);
                    tiles.push((
                        Local,
                        l(loc, "本地曲库", "Local Library"),
                        if folders == 0 {
                            l(loc, "尚未添加音乐文件夹", "No music folders added yet").into()
                        } else if loc.is_en() {
                            format!(
                                "{folders} music {}",
                                if folders == 1 { "folder" } else { "folders" }
                            )
                        } else {
                            format!("{folders} 个音乐文件夹")
                        },
                        if folders == 0 {
                            l(
                                loc,
                                "可以先进入主页，稍后再添加。",
                                "You can open Home now and add folders later.",
                            )
                            .into()
                        } else if loc.is_en() {
                            format!(
                                "{track_count} {} in library",
                                if track_count == 1 { "track" } else { "tracks" }
                            )
                        } else {
                            format!("曲库中有 {track_count} 首")
                        },
                    ))
                }
                if d["usage"] != "local" {
                    tiles.push((
                        Streaming,
                        l(loc, "在线音乐", "Online Music"),
                        l(loc, "网易云音乐", "NetEase Cloud Music").into(),
                        if d["wantsStreamingLogin"] == true {
                            l(loc, "完成后登录", "Sign in after setup")
                        } else {
                            l(loc, "稍后登录", "Sign in later")
                        }
                        .into(),
                    ))
                }
                let bar = &d["playerBar"];
                let mode = |key: &str| match key {
                    "mini" => l(loc, "迷你胶囊", "Mini Pill"),
                    "compact" => l(loc, "紧凑模式", "Compact"),
                    _ => l(loc, "标准播放栏", "Standard Bar"),
                };
                let vis = |key: &str| match key {
                    "autoHide" => l(loc, "靠近时浮现", "Show on Hover"),
                    "hidden" => l(loc, "隐藏", "Hidden"),
                    _ => l(loc, "常显", "Always Show"),
                };
                let home = bar["mode"].as_str().unwrap_or("standard");
                let playing = bar["playingPageMode"]
                    .as_str()
                    .filter(|s| *s != "inherit")
                    .unwrap_or(home);
                let hv = bar["visibility"].as_str().unwrap_or("visible");
                let pv = bar["playingPageVisibility"]
                    .as_str()
                    .filter(|s| *s != "inherit")
                    .unwrap_or(hv);
                let device = if l_live["device"] == "auto" {
                    l(loc, "系统默认", "System Default")
                } else {
                    m.devices["devices"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|v| v["id"] == l_live["device"])
                        .and_then(|v| v["label"].as_str())
                        .unwrap_or(l(loc, "系统默认输出", "System Default Output"))
                };
                tiles.extend([
                    (
                        Welcome,
                        l(loc, "外观", "Appearance"),
                        match l_live["theme"].as_str() {
                            Some("dark") => l(loc, "深色", "Dark"),
                            Some("pureWhite" | "light") => l(loc, "浅色", "Light"),
                            _ => l(loc, "跟随系统", "System"),
                        }
                        .into(),
                        if l_live["appBackground"]["global"]["kind"] == "image" {
                            l(loc, "自定义背景", "Custom Background")
                        } else {
                            l(loc, "纯色背景", "Solid Background")
                        }
                        .into(),
                    ),
                    (
                        Player,
                        l(loc, "播放控制", "Playback Controls"),
                        if loc.is_en() {
                            format!("Home · {} · {}", mode(home), vis(hv))
                        } else {
                            format!("主页 · {} · {}", mode(home), vis(hv))
                        },
                        if loc.is_en() {
                            format!("Now Playing · {} · {}", mode(playing), vis(pv))
                        } else {
                            format!("播放页 · {} · {}", mode(playing), vis(pv))
                        },
                    ),
                    (
                        Audio,
                        l(loc, "声音输出", "Audio Output"),
                        device.into(),
                        if d["audioExclusiveMode"] == true {
                            l(loc, "HiFi 独占", "HiFi Exclusive")
                        } else {
                            l(loc, "兼容模式", "Compatible Mode")
                        }
                        .into(),
                    ),
                    (
                        System,
                        l(loc, "关闭窗口", "Close Window"),
                        match d["closeWindowBehavior"].as_str() {
                            Some("miniPlayer") => l(loc, "切换迷你播放器", "Switch to Mini Player"),
                            Some("tray") => l(loc, "进入托盘", "Minimize to Tray"),
                            _ => l(loc, "直接退出", "Quit Directly"),
                        }
                        .into(),
                        if d["playbackResumeMode"] == "off" {
                            l(loc, "不恢复播放进度", "Do not resume playback position")
                        } else {
                            l(loc, "记住播放进度", "Remember playback position")
                        }
                        .into(),
                    ),
                ]);
                let narrow = self.width <= 560.;
                let short = w.viewport_size().height.as_f32() <= 880.;
                let pad = if short { 12. } else { 14. };
                let width = (self.width * 0.9)
                    .min(680.)
                    .min(self.width - 2. * (self.width * 0.08).clamp(24., 120.));
                let mut grid = col()
                    .w(px(width))
                    .flex_shrink_0()
                    .gap(px(8.))
                    .px(px(pad))
                    .py(px(if short { 10. } else { 14. }))
                    .rounded(px(20.))
                    .border_1()
                    .border_color(self.line)
                    .bg(self.card);
                let single = d["usage"] == "local";
                let mut i = 0;
                while i < tiles.len() {
                    let wide = narrow || (i == 0 && single);
                    let count = if wide { 1 } else { 2 };
                    let tile_width = if wide {
                        width - 2. * pad - 2.
                    } else {
                        (width - 2. * pad - 10.) / 2.
                    };
                    let mut r = row().w_full().gap(px(8.));
                    for (step, k, one, two) in &tiles[i..(i + count).min(tiles.len())] {
                        let icon = match step {
                            Local => "folder-notch",
                            Streaming => "cloud",
                            Welcome => "palette",
                            Player => "sliders-horizontal",
                            Audio => "speaker-high",
                            _ => "desktop",
                        };
                        let edit = self.action(
                            &format!("summary-{step:?}"),
                            &format!("{} · {}", k, l(loc, "修改", "Edit")),
                            Action::Go(*step),
                            m.flow.visited.contains(step),
                            gpui::Role::Button,
                            None,
                            txt(l(loc, "修改", "Edit"), 11., self.accent)
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(6.)),
                            w,
                            cx,
                        );
                        let mut tile = col()
                            .w(px(tile_width))
                            .flex_shrink_0()
                            .min_w_0()
                            .px(px(14.))
                            .py(px(12.))
                            .rounded(px(14.))
                            .border_1()
                            .border_color(self.accent.opacity(0.12))
                            .bg(self.accent.opacity(0.035))
                            .child(
                                row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        row()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(glyph(icon, 15., self.accent))
                                            .child(txt(*k, 11., self.muted)),
                                    )
                                    .child(edit),
                            )
                            .child(
                                txt(one, 13., self.ink)
                                    .mt(px(5.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_ellipsis(),
                            );
                        if *step == Local && folders > 0 {
                            let mut chips = row().gap(px(5.)).mt(px(6.)).overflow_hidden();
                            for path in l_live["folders"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str)
                                .take(2)
                            {
                                chips = chips.child(
                                    txt(path, 10., self.muted)
                                        .min_w_0()
                                        .max_w(px((tile_width - 30.) * 0.46))
                                        .px(px(7.))
                                        .py(px(3.))
                                        .rounded(px(6.))
                                        .bg(self.accent.opacity(0.08))
                                        .text_ellipsis(),
                                );
                            }
                            tile = tile.child(chips);
                            if folders > 2 {
                                let n = folders - 2;
                                tile = tile.child(
                                    txt(
                                        if loc.is_en() {
                                            format!("{n} more folders; go back to view them")
                                        } else {
                                            format!("另有 {n} 个文件夹，可返回查看")
                                        },
                                        11.,
                                        self.muted,
                                    )
                                    .mt(px(2.)),
                                );
                            }
                        } else {
                            tile = tile.child(txt(two, 11., self.muted).mt(px(2.)).text_ellipsis());
                        }
                        r = r.child(tile)
                    }
                    grid = grid.child(r);
                    i += count;
                }
                body = body.child(self.rise.row("div", "onb-panel onb-summary", grid));
                let f = m.flow.finish("local", None);
                body = body.child(self.rise.row("p","onb-next-copy",self.note(if f.destination == "streaming-login" {
                    l(
                        loc,
                        "保存后打开网易云登录页，连接你的歌单与收藏。",
                        "Saves and opens NetEase sign-in to connect your playlists and favorites.",
                    )
                } else if f.market {
                    l(
                        loc,
                        "保存后打开扩展中心，查找更多音乐来源。",
                        "Saves and opens Extensions to explore more music sources.",
                    )
                } else if f.mini {
                    l(
                        loc,
                        "保存后进入独立迷你播放器。",
                        "Saves and opens the standalone Mini Player.",
                    )
                } else if d["usage"] == "streaming" {
                    l(
                        loc,
                        "保存后进入在线音乐，随时可以从标题栏登录。",
                        "Saves and opens Online Music; you can sign in anytime from the title bar.",
                    )
                } else if folders > 0 {
                    l(
                        loc,
                        "保存后打开本地曲库；扫描与分析会继续在后台进行。",
                        "Saves and opens your Local Library; scanning and analysis continue in the background.",
                    )
                } else {
                    l(
                        loc,
                        "保存后进入主页，之后可在曲库中添加音乐文件夹。",
                        "Saves and opens Home; you can add music folders later in Library.",
                    )
                })));
                body = body.child(self.rise.row(
                    "div",
                    "onb-feature-grid",
                    super::finish::actions(self, w, cx),
                ));
                body = parts.fit(body);
            }
        };
        body
    }
    fn disclose(&self, id: &str, title: &str, w: &mut Window, cx: &mut App) -> AnyElement {
        self.action(
            id,
            title,
            Action::Expand,
            true,
            gpui::Role::Button,
            None,
            row()
                .w(px(self.body - 2.))
                .justify_between()
                .px(px(20.))
                .py(px(14.))
                .child(
                    col()
                        .child(txt(title, 14., self.ink))
                        .when(id == "mini", |b| {
                            b.child(txt(
                                l(
                                    self.locale,
                                    "任务栏、置顶与完成后打开",
                                    "Taskbar, always on top, and open on finish",
                                ),
                                12.,
                                self.muted,
                            ))
                        }),
                )
                .child(txt(
                    if self.m.expanded { "▴" } else { "▾" },
                    13.,
                    self.muted,
                )),
            w,
            cx,
        )
    }
}
