use super::{
    view::{Palette, UiAction},
    *,
};
use gpui::{prelude::*, *};
use serde_json::json;
use twilight_ui::BohrInput;

#[derive(Clone)]
pub(super) struct HostField {
    pub id: String,
    pub method: String,
    pub args: Value,
    pub pointer: String,
    pub current: Value,
    pub range: Option<(f64, f64)>,
}
impl RhineView {
    pub(super) fn commit_host_field(&mut self, field: HostField, cx: &mut Context<Self>) {
        if self.pending_requests.contains_key(&field.method) {
            return;
        }
        let input = self.drafts.get(&field.id).cloned().unwrap_or_else(|| {
            field
                .current
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| field.current.to_string())
        });
        let value = if let Some((min, max)) = field.range {
            match input.parse::<f64>() {
                Ok(n) if n.is_finite() && n >= min && n <= max => {
                    if field.current.is_i64() || field.current.is_u64() {
                        json!(n.round() as i64)
                    } else {
                        json!(n)
                    }
                }
                _ => {
                    self.host_errors.insert(
                        field.method.clone(),
                        format!("请输入 {min} 至 {max} 范围内的数值"),
                    );
                    cx.notify();
                    return;
                }
            }
        } else {
            json!(input)
        };
        let mut args = field.args;
        let Some(slot) = args.pointer_mut(&field.pointer) else {
            return;
        };
        *slot = value;
        self.drafts.remove(&field.id);
        self.host(&field.method, args, cx);
    }
    fn host_field(
        &self,
        label: &str,
        field: HostField,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let value = self.drafts.get(&field.id).cloned().unwrap_or_else(|| {
            field
                .current
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| field.current.to_string())
        });
        let weak = cx.entity().downgrade();
        let key = field.id.clone();
        let focus = w
            .use_keyed_state(format!("rhine-host-field-{key}"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let input = BohrInput::new(format!("rhine-input-{key}"), value)
            .w_full()
            .h(px(34.))
            .font_size(13.)
            .bg(p.page)
            .text_color(p.ink)
            .border_color(p.line)
            .track_focus(focus)
            .on_change(move |value, _, cx| {
                let _ = weak.update(cx, |v, cx| {
                    v.drafts.insert(key.clone(), value);
                    cx.notify()
                });
            });
        let pending = self.pending_requests.contains_key(&field.method);
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(p.line)
            .child(div().flex_1().child(label.to_owned()))
            .child(div().w(px(200.)).child(input))
            .child(
                self.button(
                    format!("rhine-save-{}", field.id),
                    if pending { "保存中…" } else { "保存" },
                    UiAction::HostField(field),
                    cx,
                )
                .when(pending, |d| d.opacity(0.5)),
            )
    }
    fn host_choice(
        &self,
        id: &str,
        label: &str,
        current: &Value,
        choices: &[(&str, &str)],
        method: &str,
        args: &Value,
        pointer: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .py(px(7.))
            .border_b_1()
            .border_color(p.line)
            .child(label.to_owned())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .children(choices.iter().map(|(value, label)| {
                        let mut args = args.clone();
                        if let Some(slot) = args.pointer_mut(pointer) {
                            *slot = json!(value);
                        }
                        self.button(
                            format!("rhine-{id}-{value}"),
                            *label,
                            UiAction::Host(method.into(), args),
                            cx,
                        )
                        .when(current.as_str() == Some(*value), |d| {
                            d.bg(p.ink).text_color(p.page)
                        })
                    })),
            )
    }
    fn host_toggle(
        &self,
        id: &str,
        label: &str,
        current: bool,
        method: &str,
        args: Value,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        div()
            .flex()
            .items_center()
            .justify_between()
            .py(px(7.))
            .border_b_1()
            .border_color(p.line)
            .child(label.to_owned())
            .child(
                self.button(
                    format!("rhine-{id}"),
                    if current { "● 开启" } else { "○ 关闭" },
                    UiAction::Host(method.into(), args),
                    cx,
                )
                .when(current, |d| d.text_color(p.accent)),
            )
    }
    fn setting_args(&self, path: &str, value: Value) -> Value {
        let mut parts = path.split('/');
        let root = parts.next().unwrap();
        if let Some(field) = parts.next() {
            let mut nested = self
                .host_results
                .get("settings.read")
                .map(|v| v["settings"][root].clone())
                .unwrap_or(json!({}));
            nested[field] = value;
            json!({"patch":{root:nested}})
        } else {
            json!({"patch":{root:value}})
        }
    }
    pub(super) fn host_settings(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let s = self
            .host_results
            .get("settings.read")
            .map(|v| &v["settings"])
            .unwrap_or(&Value::Null);
        let at = |path: &str| s.pointer(&format!("/{path}")).cloned().unwrap_or_default();
        let mut body = div().flex().flex_col().gap(px(14.));
        if s.is_null() {
            return body.child("正在读取应用设置…");
        }
        body = body.child(div().text_size(px(20.)).child("独立播放窗口 / WINDOWS"));
        body = body.child(
            div().flex().children(
                [
                    ("mini", "迷你播放器"),
                    ("lyrics", "桌面歌词"),
                    ("tray", "托盘播放器"),
                ]
                .into_iter()
                .map(|(id, label)| {
                    self.button(
                        format!("rhine-window-{id}"),
                        label,
                        UiAction::Host(format!("window.{id}"), Value::Null),
                        cx,
                    )
                }),
            ),
        );
        for (group, fields) in [
            (
                "通用设置",
                vec![
                    ("launchAtLogin", "登录系统时启动"),
                    ("minimizeToTray", "最小化到托盘"),
                    ("globalShortcuts", "全局快捷键"),
                    ("smtcEnabled", "系统媒体控制"),
                    ("discordRpcEnabled", "Discord 正在播放"),
                    ("watchLibrary", "自动监控音乐文件夹"),
                    ("onlineLyricsFallback", "在线补充歌词"),
                    ("autoAnalyzeBpm", "自动分析 BPM"),
                ],
            ),
            (
                "启动与交互",
                vec![
                    ("hardwareAcceleration", "硬件加速（重启生效）"),
                    ("taskbarThumbarButtonsEnabled", "任务栏播放按钮"),
                    ("autoCheckLogin", "启动时检查登录状态"),
                ],
            ),
            (
                "播放偏好",
                vec![
                    ("audioExclusiveMode", "独占输出"),
                    ("audioExclusiveAutoRelease", "暂停时释放独占设备"),
                ],
            ),
            (
                "下载与缓存",
                vec![
                    ("downloadPreferences/embedMetadata", "写入歌曲标签"),
                    ("downloadPreferences/saveLyrics", "保存歌词"),
                    ("cachePolicy/cover", "缓存封面"),
                    ("cachePolicy/lyrics", "缓存歌词"),
                    ("cachePolicy/metadata", "缓存歌曲信息"),
                ],
            ),
        ] {
            body = body.child(div().mt(px(12.)).text_size(px(20.)).child(group));
            for (path, label) in fields {
                let v = at(path) == true;
                body = body.child(self.host_toggle(
                    &format!("settings-{}", path.replace('/', "-")),
                    label,
                    v,
                    "settings.update",
                    self.setting_args(path, json!(!v)),
                    cx,
                ));
            }
        }
        body = body.child(div().mt(px(12.)).text_size(px(20.)).child("界面与播放选项"));
        for (path, label, choices) in [
            (
                "closeWindowBehavior",
                "关闭窗口",
                vec![
                    ("quit", "退出"),
                    ("tray", "托盘"),
                    ("miniPlayer", "迷你播放器"),
                ],
            ),
            (
                "playbackResumeMode",
                "恢复播放",
                vec![
                    ("off", "关闭"),
                    ("trackAndPosition", "恢复进度"),
                    ("track", "恢复歌曲"),
                ],
            ),
            (
                "previousButtonAction",
                "上一首按钮",
                vec![("restart", "先重播当前曲目"), ("previous", "切换上一首")],
            ),
            (
                "language",
                "宿主语言",
                vec![
                    ("system", "跟随系统"),
                    ("zh-CN", "简体中文"),
                    ("en-US", "English"),
                ],
            ),
            (
                "motionPreference",
                "宿主动效",
                vec![
                    ("system", "跟随系统"),
                    ("full", "完整"),
                    ("reduced", "减少动态效果"),
                    ("off", "关闭"),
                ],
            ),
            (
                "trackActivationMode",
                "曲目操作",
                vec![("singleClick", "单击播放"), ("doubleClick", "双击播放")],
            ),
            (
                "ncmPlaybackQuality",
                "网易云播放音质",
                vec![
                    ("auto", "自动"),
                    ("standard", "标准"),
                    ("exhigh", "极高"),
                    ("lossless", "无损"),
                    ("hires", "Hi-Res"),
                ],
            ),
            (
                "autoMixMode",
                "AutoMix",
                vec![("off", "关闭"), ("natural", "自然过渡"), ("dj", "DJ 混音")],
            ),
            (
                "downloadPreferences/naming",
                "下载文件命名",
                vec![
                    ("provider", "音源默认"),
                    ("artist-title", "歌手 - 标题"),
                    ("title-artist", "标题 - 歌手"),
                    ("title", "标题"),
                ],
            ),
            (
                "cachePolicy/streamingAudio",
                "流媒体音频缓存",
                vec![("off", "关闭"), ("provider", "按音源缓存")],
            ),
            (
                "proxyMode",
                "网络代理模式",
                vec![("auto", "跟随系统"), ("off", "直连"), ("custom", "手动")],
            ),
        ] {
            body = body.child(self.host_choice(
                &format!("settings-{}", path.replace('/', "-")),
                label,
                &at(path),
                &choices,
                "settings.update",
                &self.setting_args(path, Value::Null),
                &format!("/patch/{path}"),
                cx,
            ));
        }
        let startup = at("startupExperience");
        body=body.child(div().flex().items_center().justify_between().child("启动界面（下次启动生效）").child(div().flex().children([
            ("rhine","莱茵生命",json!({"pluginId":"com.twilightecho.experience.rhine-lab","experienceId":"rhine-lab"})),("default","Twilight Echo 默认界面",Value::Null)
        ].into_iter().map(|(id,label,value)|self.button(format!("rhine-startup-{id}"),label,UiAction::Host("settings.update".into(),self.setting_args("startupExperience",value.clone())),cx).when(startup==value,|d|d.bg(p.ink).text_color(p.page))))));
        if !startup.is_null() && startup["pluginId"] != "com.twilightecho.experience.rhine-lab" {
            body = body.child("当前使用其他已选完整界面");
        }
        for (path, label, range) in [
            ("proxyHost", "代理服务器", None),
            ("proxyPort", "代理端口", Some((1., 65535.))),
            ("downloadFolder", "下载目录（留空使用曲库目录）", None),
            (
                "sleepTimer/defaultMinutes",
                "默认定时分钟",
                Some((1., 720.)),
            ),
            (
                "sleepTimer/fadeSeconds",
                "停止前淡出（秒）",
                Some((0., 120.)),
            ),
        ] {
            body = body.child(self.host_field(
                label,
                HostField {
                    id: format!("settings-{}", path.replace('/', "-")),
                    method: "settings.update".into(),
                    args: self.setting_args(path, Value::Null),
                    pointer: format!("/patch/{path}"),
                    current: at(path),
                    range,
                },
                w,
                cx,
            ));
        }
        let fallback = at("proxyAllowDirectFallback") == true;
        body = body.child(self.host_toggle(
            "settings-proxy-fallback",
            "允许直连回退",
            fallback,
            "settings.update",
            self.setting_args("proxyAllowDirectFallback", json!(!fallback)),
            cx,
        ));
        body = body.child(
            div()
                .text_size(px(20.))
                .mt(px(12.))
                .child("本次播放定时与速度"),
        );
        body = body.child(self.host_field(
            "指定时长（分钟）",
            HostField {
                id: "sleep-minutes".into(),
                method: "player.sleep".into(),
                args: json!({"mode":"minutes","minutes":null}),
                pointer: "/minutes".into(),
                current: at("sleepTimer/defaultMinutes"),
                range: Some((1., 720.)),
            },
            w,
            cx,
        ));
        body = body.child(
            div().flex().children(
                [
                    ("trackEnd", "当前曲目结束"),
                    ("queueEnd", "队列结束"),
                    ("cancel", "取消定时"),
                ]
                .into_iter()
                .map(|(mode, label)| {
                    self.button(
                        format!("rhine-sleep-{mode}"),
                        label,
                        UiAction::Host(
                            "player.sleep".into(),
                            json!({"mode":if mode=="cancel"{Value::Null}else{json!(mode)}}),
                        ),
                        cx,
                    )
                }),
            ),
        );
        if let Some(state) = self.host_results.get("player.sleep") {
            body = body.child(if state["sleepTimer"]["active"] == true {
                "定时已开启"
            } else {
                "定时已关闭"
            });
        }
        body = body.child(self.host_field(
            "播放速度",
            HostField {
                id: "player-rate".into(),
                method: "player.rate".into(),
                args: json!({"value":null}),
                pointer: "/value".into(),
                current: json!(self.playback.clock.as_ref().map_or(1., |c| c.rate)),
                range: Some((0.5, 2.)),
            },
            w,
            cx,
        ));
        body = body.child(
            div()
                .text_size(px(20.))
                .mt(px(12.))
                .child("全局快捷键 / SHORTCUTS"),
        );
        for (key, label) in [
            ("playPause", "播放 / 暂停"),
            ("previous", "上一首"),
            ("next", "下一首"),
            ("volumeUp", "增大音量"),
            ("volumeDown", "减小音量"),
            ("toggleDesktopLyrics", "显示桌面歌词"),
            ("toggleDesktopLyricsLock", "锁定桌面歌词"),
        ] {
            let path = format!("globalShortcutBindings/{key}");
            body = body.child(self.host_field(
                label,
                HostField {
                    id: format!("shortcut-{key}"),
                    method: "settings.update".into(),
                    args: self.setting_args(&path, Value::Null),
                    pointer: format!("/patch/{path}"),
                    current: at(&path),
                    range: None,
                },
                w,
                cx,
            ));
        }
        body
    }
    pub(super) fn audio_controls(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let value = self.host_results.get("audio.read").unwrap_or(&Value::Null);
        let s = &value["processing"];
        let mut body = div().flex().flex_col().gap(px(12.));
        if s.is_null() {
            return body;
        }
        body = body.child(div().text_size(px(20.)).child("信号处理"));
        for (key, label) in [
            ("dspEnabled", "启用 DSP"),
            ("directMode", "直通模式"),
            ("clipGuard", "削波保护"),
            ("gapless", "无缝播放"),
            ("crossfeedEnabled", "耳机串音混合"),
            ("eqEnabled", "启用均衡器"),
        ] {
            body = body.child(self.host_toggle(
                &format!("audio-{key}"),
                label,
                s[key] == true,
                "audio.processing",
                json!({"patch":{key:s[key]!=true}}),
                cx,
            ));
        }
        for (key, label, min, max) in [
            ("crossfadeSeconds", "交叉淡化（秒）", 0., 12.),
            ("eqPreamp", "前级增益（dB）", -24., 24.),
        ] {
            body = body.child(self.host_field(
                label,
                HostField {
                    id: format!("audio-{key}"),
                    method: "audio.processing".into(),
                    args: json!({"patch":{key:null}}),
                    pointer: format!("/patch/{key}"),
                    current: s[key].clone(),
                    range: Some((min, max)),
                },
                w,
                cx,
            ));
        }
        for (key, label, choices) in [
            (
                "volumeNormalization",
                "响度归一化",
                vec![("off", "关闭"), ("track", "按曲目"), ("album", "按专辑")],
            ),
            (
                "eqMode",
                "均衡器模式",
                vec![("graphic", "图示均衡器"), ("parametric", "参数均衡器")],
            ),
        ] {
            body = body.child(self.host_choice(
                &format!("audio-{key}"),
                label,
                &s[key],
                &choices,
                "audio.processing",
                &json!({"patch":{key:null}}),
                &format!("/patch/{key}"),
                cx,
            ));
        }
        for (index, band) in s["eqBands"].as_array().into_iter().flatten().enumerate() {
            body = body.child(
                div()
                    .mt(px(12.))
                    .text_size(px(17.))
                    .child(format!("均衡器频段 {:02}", index + 1)),
            );
            let args = json!({"patch":{"eqBands":s["eqBands"]}});
            for (key, label, min, max) in [
                ("frequency", "频率 Hz", 10., 24000.),
                ("gain", "增益 dB", -24., 24.),
                ("q", "Q", 0.1, 30.),
            ] {
                body = body.child(self.host_field(
                    label,
                    HostField {
                        id: format!("audio-band-{index}-{key}"),
                        method: "audio.processing".into(),
                        args: args.clone(),
                        pointer: format!("/patch/eqBands/{index}/{key}"),
                        current: band[key].clone(),
                        range: Some((min, max)),
                    },
                    w,
                    cx,
                ));
            }
            body = body.child(self.host_choice(
                &format!("audio-band-{index}-filter"),
                "滤波器",
                &band["filterType"],
                &[
                    ("peak", "峰值"),
                    ("lowShelf", "低架"),
                    ("highShelf", "高架"),
                    ("lowPass", "低通"),
                    ("highPass", "高通"),
                    ("notch", "陷波"),
                    ("bandPass", "带通"),
                    ("allPass", "全通"),
                ],
                "audio.processing",
                &args,
                &format!("/patch/eqBands/{index}/filterType"),
                cx,
            ));
        }
        body
    }
    pub(super) fn dsp_controls(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let value = self.host_results.get("dsp.read").unwrap_or(&Value::Null);
        let state = &value["state"];
        let mut body = div().flex().flex_col().gap(px(12.));
        let engine = &value["status"];
        let report = engine["applyError"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| engine["compileError"].as_str().filter(|s| !s.is_empty()))
            .or_else(|| {
                state["effectiveBypassReason"]
                    .as_str()
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("音频图已加载");
        body = body
            .child(format!(
                "{report} · {} samples",
                engine["totalLatencyFrames"].as_u64().unwrap_or(0)
            ))
            .child(self.button(
                "rhine-dsp-auto",
                "自动选择场景",
                UiAction::Host("dsp.apply".into(), json!({"id":null})),
                cx,
            ));
        for (scene_index, scene) in state["scenes"].as_array().into_iter().flatten().enumerate() {
            for (node_index, node) in scene["graph"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let scene_id = scene["id"].clone();
                let node_id = node["id"].clone();
                let label = value["catalog"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|c| c["type"] == node["type"])
                    .and_then(|c| c["label"].as_str())
                    .or_else(|| node["type"].as_str())
                    .unwrap_or("模块");
                body = body.child(div().mt(px(14.)).text_size(px(17.)).child(format!(
                    "{} / {:02} {label}",
                    scene["name"].as_str().unwrap_or("场景"),
                    node_index + 1
                )));
                for (key, value) in node["params"].as_object().into_iter().flatten() {
                    let args = json!({"sceneId":scene_id,"nodeId":node_id,"action":"update","params":{key:null}});
                    let field = format!("dsp-{scene_index}-{node_index}-{key}");
                    let (label, range) = match key.as_str() {
                        "thresholdDb" => ("阈值 dB", Some((-100., 0.))),
                        "ratio" => ("压缩比", Some((1., 40.))),
                        "attackMs" => ("启动 ms", Some((0.01, 1000.))),
                        "releaseMs" => ("释放 ms", Some((1., 10000.))),
                        "makeupDb" => ("补偿 dB", Some((-24., 24.))),
                        "preampDb" => ("前级 dB", Some((-24., 24.))),
                        "fallbackDb" => ("回退增益 dB", Some((-24., 24.))),
                        "strength" => ("强度", Some((0., 1.))),
                        "delayMs" => ("延迟 ms", Some((0., 1000.))),
                        "cutoffHz" => ("截止频率 Hz", Some((10., 24000.))),
                        "crossoverHz" => ("分频 Hz", Some((10., 24000.))),
                        "lfeGainDb" => ("LFE 增益 dB", Some((-24., 24.))),
                        "ceilingDb" => ("上限 dB", Some((-24., 0.))),
                        "lookaheadMs" => ("前视 ms", Some((0., 100.))),
                        "width" => ("宽度", Some((0., 2.))),
                        "wet" => ("湿声", Some((0., 1.))),
                        "dry" => ("干声", Some((0., 1.))),
                        "amount" => ("强度", Some((0., 1.))),
                        "clip" => ("防止削波", None),
                        "enabled" => ("启用", None),
                        _ => ("", None),
                    };
                    if !label.is_empty() && value.is_boolean() {
                        let mut args = args.clone();
                        args["params"][key] = json!(value != true);
                        body = body.child(self.host_toggle(
                            &field,
                            label,
                            value == true,
                            "dsp.node",
                            args,
                            cx,
                        ));
                    } else if !label.is_empty() && value.is_number() && range.is_some() {
                        body = body.child(self.host_field(
                            label,
                            HostField {
                                id: field,
                                method: "dsp.node".into(),
                                args,
                                pointer: format!("/params/{key}"),
                                current: value.clone(),
                                range,
                            },
                            w,
                            cx,
                        ));
                    } else if key == "mode" || key == "algorithm" {
                        let choices = if key == "mode" {
                            vec![("off", "关闭"), ("track", "曲目"), ("album", "专辑")]
                        } else {
                            vec![("custom", "自定义"), ("bs2b", "BS2B")]
                        };
                        if choices.iter().any(|(v, _)| value.as_str() == Some(*v)) {
                            body = body.child(self.host_choice(
                                &field,
                                if key == "mode" { "模式" } else { "算法" },
                                value,
                                &choices,
                                "dsp.node",
                                &args,
                                &format!("/params/{key}"),
                                cx,
                            ));
                        }
                    }
                }
                if node_index > 0 {
                    body=body.child(self.button(format!("rhine-dsp-{scene_index}-{node_index}-up"),"上移模块",UiAction::Host("dsp.node".into(),json!({"sceneId":scene_id,"nodeId":node_id,"action":"move","to":node_index-1})),cx));
                }
            }
        }
        body
    }
}
