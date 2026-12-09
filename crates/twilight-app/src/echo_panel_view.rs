use super::*;
#[path = "echo_glyph.rs"]
mod glyph;
use glyph::icon;
#[derive(Clone, Copy)]
struct Ink {
    bg: Hsla,
    paper: Hsla,
    text: Hsla,
    muted: Hsla,
    line: Hsla,
    raised: Hsla,
    accent: Hsla,
}
fn inks(w: &Window, cx: &App) -> Ink {
    let theme = twilight_ui::ActiveThemeState::for_window(w, cx);
    let night = theme.is_some_and(|t| t.palette.is_dark);
    let c = |a, b| -> Hsla { rgb(if night { b } else { a }).into() };
    Ink {
        bg: c(0xfafafa, 0x141414),
        paper: c(0xffffff, 0x1e1e1e),
        text: c(0x222222, 0xeeeeee),
        muted: c(0x626262, 0xb0b0b0),
        line: c(0xe1e1e1, 0x343434),
        raised: c(0xf0f0f0, 0x292929),
        accent: theme
            .map(|t| t.palette.primary)
            .unwrap_or(c(0x222222, 0xeeeeee)),
    }
}
fn label(s: impl Into<SharedString>, sz: f32, c: Hsla) -> Div {
    div().text_size(px(sz)).text_color(c).child(s.into())
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn button(
    id: impl Into<SharedString>,
    name: &str,
    symbol: &str,
    visible: bool,
    action: Action,
    p: Ink,
    cx: &mut Context<Panel>,
) -> Stateful<Div> {
    let id = id.into();
    let key = id.to_string();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.clone(), b, cx))
        .id(id)
        .role(Role::Button)
        .aria_label(name.to_owned())
        .tab_stop(true)
        .focusable()
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .rounded(px(8.))
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(p.muted)
        .hover(move |d| d.bg(p.raised).text_color(p.text))
        .focus_visible(move |d| d.border_2().border_color(p.accent))
        .when(visible, |d| d.px(px(8.)).gap(px(6.)))
        .when(!visible, |d| d.w(px(32.)))
        .when(!symbol.is_empty(), |d| d.child(icon(symbol, 16., p.muted)))
        .when(visible, |d| d.child(name.to_owned()))
        .on_click(cx.listener(move |s, _, _, cx| {
            cx.stop_propagation();
            s.act(action.clone(), cx)
        }))
}
fn field(
    id: &str,
    title: &str,
    key: &'static str,
    masked: bool,
    p: Ink,
    s: &Panel,
    cx: &mut Context<Panel>,
) -> Div {
    let owner = cx.entity().downgrade();
    col().gap(px(5.)).child(label(title, 12., p.muted)).child(
        twilight_ui::BohrInput::new(id.to_owned(), text(&s.profile, key).to_owned())
            .w_full()
            .masked(masked)
            .on_change(move |value, _, cx| {
                let _ = owner.update(cx, |s, cx| {
                    s.profile[key] = json!(value);
                    cx.notify()
                });
            }),
    )
}
fn tasks(panel: &Panel, w: &mut Window, p: Ink, cx: &mut Context<Panel>) -> Div {
    let specs=[("quality","曲库体检","音质与信息完整度",Action::Workflow("quality")),("duplicates","查找重复","对比疑似重复的曲目",Action::Workflow("duplicates")),
 ("playlist","主题歌单","为此刻挑选音乐",Action::Open(Sheet::Playlist)),("settings","设置建议","让聆听更适合你",Action::Fill("先读取当前播放状态和应用设置，给出 3 项有依据的声音或界面调整建议。说明理由，修改前让我确认，不自动提高音量。".into()))];
    let mut grid = col().gap(px(10.));
    for pair in specs.chunks(2) {
        let mut r = row().gap(px(10.));
        for (id, name, hint, a) in pair {
            let action = a.clone();
            let key = format!("echo-task-{id}");
            let mark = key.clone();
            let hover_key = format!(
                "{}:{id}",
                if panel.sheet == Sheet::Tasks {
                    "menu"
                } else {
                    "main"
                }
            );
            let tick = std::time::Instant::now();
            let full = panel
                .rt
                .app()
                .settings()
                .snapshot()
                .motion_preference
                .resolve(crate::app_controller::reduced_motion())
                == twilight_core::MotionPreference::Full;
            let t = panel
                .card_motion
                .get(&hover_key)
                .map(|h| {
                    let (v, moving) = h.value(tick);
                    if moving && full {
                        w.request_animation_frame();
                    }
                    if full { v } else { h.to }
                })
                .unwrap_or(0.);
            r = r.child(
                div()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(mark.clone(), b, cx)
                    })
                    .id(key)
                    .role(Role::Button)
                    .aria_label(name.to_string())
                    .focusable()
                    .tab_stop(true)
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(13.))
                    .py(px(15.))
                    .rounded(px(13.))
                    .border_1()
                    .border_color(p.line.blend(p.accent.opacity(0.30 * t)))
                    .bg(p.paper.blend(p.accent.opacity(0.08 * t)))
                    .relative()
                    .top(px(-2. * t))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |s, on, _, cx| {
                        let now = std::time::Instant::now();
                        let target = if *on { 1. } else { 0. };
                        let from = s
                            .card_motion
                            .get(&hover_key)
                            .map(|h| h.value(now).0)
                            .unwrap_or(0.);
                        s.card_motion.insert(
                            hover_key.clone(),
                            Hover {
                                at: now,
                                from,
                                to: target,
                            },
                        );
                        cx.notify();
                    }))
                    .focus_visible(move |d| d.border_color(p.accent))
                    .child(icon(id, 20., p.accent))
                    .child(
                        col()
                            .gap(px(3.))
                            .child(label(*name, 14., p.text).font_weight(FontWeight::MEDIUM))
                            .child(label(*hint, 12., p.muted)),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| s.act(action.clone(), cx))),
            );
        }
        grid = grid.child(r)
    }
    grid
}
impl Panel {
    fn header(&self, p: Ink, cx: &mut Context<Self>) -> Div {
        let title = text(&self.session, "title");
        let profile = rows(&self.data["profiles"])
            .iter()
            .find(|p| p["id"] == self.data["activeProfileId"])
            .map(|v| text(v, "label"))
            .unwrap_or("接入 AI 服务");
        let role = self.session["prompt"]["name"]
            .as_str()
            .or_else(|| {
                rows(&self.data["promptLibrary"]["presets"])
                    .first()
                    .and_then(|v| v["name"].as_str())
            })
            .unwrap_or("音乐助手");
        col()
            .px(px(16.))
            .py(px(9.))
            .border_b_1()
            .border_color(p.line)
            .gap(px(2.))
            .child(
                row()
                    .justify_between()
                    .child(
                        label(
                            if title.is_empty() {
                                "音乐与灵感"
                            } else {
                                title
                            }
                            .to_owned(),
                            15.,
                            p.text,
                        )
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .flex_1(),
                    )
                    .child(
                        row()
                            .child(button(
                                "echo-history",
                                "历史对话",
                                "history",
                                false,
                                Action::History,
                                p,
                                cx,
                            ))
                            .child(button(
                                "echo-new",
                                "新对话",
                                "plus",
                                false,
                                Action::New,
                                p,
                                cx,
                            ))
                            .child(button(
                                "echo-settings",
                                "助手设置",
                                "settings",
                                false,
                                Action::Open(Sheet::Settings),
                                p,
                                cx,
                            )),
                    ),
            )
            .child(
                row()
                    .child(button(
                        "echo-model",
                        profile,
                        "",
                        true,
                        Action::Open(Sheet::Settings),
                        p,
                        cx,
                    ))
                    .child(label("│", 12., p.line))
                    .child(button(
                        "echo-role",
                        role,
                        "",
                        true,
                        Action::Open(Sheet::Roles),
                        p,
                        cx,
                    )),
            )
    }
    fn welcome(&self, p: Ink, w: &mut Window, cx: &mut Context<Self>) -> Div {
        col()
            .pt(px(
                (w.viewport_size().height.as_f32() * 0.07).clamp(20., 64.)
            ))
            .child(
                div()
                    .size(px(46.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(15.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.raised)
                    .child(icon("sound", 25., p.accent)),
            )
            .child(
                label("从你的音乐库开始", 24., p.text)
                    .mt(px(22.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(label("检查、整理，或为此刻挑一份歌单。", 14., p.muted).mt(px(6.)))
            .child(div().mt(px(27.)).child(tasks(self, w, p, cx)))
            .when(rows(&self.data["profiles"]).is_empty(), |d| {
                d.child(div().mt(px(22.)).child(button(
                    "echo-connect",
                    "接入 AI，解锁策展与建议",
                    "arrow",
                    true,
                    Action::Open(Sheet::Settings),
                    p,
                    cx,
                )))
            })
            .child(
                label(
                    if rows(&self.data["profiles"]).is_empty() {
                        "曲库检查在本地运行，无需 API。"
                    } else {
                        "检查结果与后续分析都保存在这段对话里。"
                    },
                    12.,
                    p.muted,
                )
                .mt(px(5.)),
            )
    }
    fn history(&self, p: Ink, cx: &mut Context<Self>) -> Div {
        let mut list = col().gap(px(8.));
        for v in rows(&self.data["sessions"]) {
            let id = text(v, "id");
            let title = text(v, "title");
            let mut r = row()
                .justify_between()
                .py(px(5.))
                .border_b_1()
                .border_color(p.line);
            if self.confirm.as_deref() == Some(id) {
                r = r
                    .child(label("删除这段对话？", 13., p.muted))
                    .child(button(
                        "echo-delete-confirm",
                        "确认删除",
                        "trash",
                        true,
                        Action::Delete(id.into()),
                        p,
                        cx,
                    ))
                    .child(button(
                        "echo-delete-cancel",
                        "取消",
                        "",
                        true,
                        Action::CancelDelete,
                        p,
                        cx,
                    ));
            } else {
                r = r
                    .child(
                        col()
                            .child(button(
                                format!("echo-open-{id}"),
                                title,
                                "",
                                true,
                                Action::Load(id.into()),
                                p,
                                cx,
                            ))
                            .child(label(
                                text(v, "updatedAt")
                                    .split('T')
                                    .next()
                                    .unwrap_or("")
                                    .replace('-', "/"),
                                12.,
                                p.muted,
                            )),
                    )
                    .child(button(
                        format!("echo-remove-{id}"),
                        "删除对话",
                        "trash",
                        false,
                        Action::AskDelete(id.into()),
                        p,
                        cx,
                    ));
            }
            list = list.child(r);
        }
        if rows(&self.data["sessions"]).is_empty() {
            list = list.child(label("还没有对话，从一个音乐任务开始。", 13., p.muted))
        }
        list
    }
    fn sheet(&self, w: &mut Window, p: Ink, cx: &mut Context<Self>) -> AnyElement {
        let caption = match self.sheet {
            Sheet::History => "历史对话",
            Sheet::Tasks => "音乐任务",
            Sheet::Roles => "助手角色",
            Sheet::Shortcuts => "快捷指令",
            Sheet::Settings => "接入 AI 服务",
            Sheet::Playlist => "主题歌单",
            _ => "",
        };
        let mut content = col().gap(px(12.));
        match self.sheet {
            Sheet::History => content = content.child(self.history(p, cx)),
            Sheet::Tasks => content = content.child(tasks(self, w, p, cx)),
            Sheet::Roles | Sheet::Shortcuts => {
                let roles = self.sheet == Sheet::Roles;
                for v in
                    rows(&self.data["promptLibrary"][if roles { "presets" } else { "shortcuts" }])
                {
                    let id = text(v, "id");
                    content = content.child(button(
                        format!("echo-choice-{id}"),
                        text(v, "name"),
                        "",
                        true,
                        if roles {
                            Action::Role(id.into())
                        } else {
                            Action::Fill(text(v, "text").into())
                        },
                        p,
                        cx,
                    ));
                }
            }
            Sheet::Playlist => {
                content = content.child(label(
                    "从你的本地曲库中挑选，创建前会先给你看预览。",
                    13.,
                    p.muted,
                ));
                for (key, caption) in [
                    ("scene", "场景或心情"),
                    ("style", "偏爱的风格（可选）"),
                    ("count", "曲目数量"),
                ] {
                    let owner = cx.entity().downgrade();
                    content = content.child(label(caption, 13., p.text)).child(
                        twilight_ui::BohrInput::new(
                            format!("echo-playlist-{key}"),
                            text(&self.playlist, key).to_owned(),
                        )
                        .w_full()
                        .on_change(move |v, _, cx| {
                            let _ = owner.update(cx, |s, cx| {
                                s.playlist[key] = json!(v);
                                cx.notify();
                            });
                        }),
                    );
                }
                content = content.child(button(
                    "echo-playlist-apply",
                    "填入对话",
                    "",
                    true,
                    Action::ComposePlaylist,
                    p,
                    cx,
                ));
            }
            Sheet::Settings => {
                for v in rows(&self.data["profiles"]) {
                    let id = text(v, "id");
                    content = content.child(
                        row()
                            .child(button(
                                format!("echo-activate-{id}"),
                                text(v, "label"),
                                "check",
                                true,
                                Action::SelectProfile(id.into()),
                                p,
                                cx,
                            ))
                            .child(button(
                                format!("echo-edit-{id}"),
                                "编辑",
                                "edit",
                                false,
                                Action::EditProfile(id.into()),
                                p,
                                cx,
                            )),
                    );
                }
                content = content.child(button(
                    "echo-add-profile",
                    "新增配置",
                    "plus",
                    true,
                    Action::EditProfile(String::new()),
                    p,
                    cx,
                ));
                content =
                    content.child(field("echo-label", "配置名称", "label", false, p, self, cx));
                let mut protocol = row();
                for (id, name) in [
                    ("openai-chat", "Chat"),
                    ("openai-responses", "Responses"),
                    ("anthropic", "Claude"),
                ] {
                    protocol = protocol.child(button(
                        format!("echo-proto-{id}"),
                        name,
                        if text(&self.profile, "protocol") == id {
                            "check"
                        } else {
                            ""
                        },
                        true,
                        Action::Protocol(id.into()),
                        p,
                        cx,
                    ))
                }
                content = content
                    .child(label("接口协议", 12., p.muted))
                    .child(protocol)
                    .child(field("echo-url", "API 地址", "baseUrl", false, p, self, cx))
                    .child(field("echo-key", "API Key", "apiKey", true, p, self, cx))
                    .child(field(
                        "echo-model-field",
                        "模型",
                        "model",
                        false,
                        p,
                        self,
                        cx,
                    ))
                    .child(button(
                        "echo-save-profile",
                        "保存配置",
                        "check",
                        true,
                        Action::SaveProfile,
                        p,
                        cx,
                    ));
            }
            _ => {}
        }
        let motion = self
            .rt
            .app()
            .settings()
            .snapshot()
            .motion_preference
            .resolve(crate::app_controller::reduced_motion())
            == twilight_core::MotionPreference::Full;
        let room = (w.viewport_size().height.as_f32() - 64.).max(80.);
        let sheet = col()
            .w_full()
            .min_h_0()
            .max_h(px(room))
            .bg(p.paper)
            .border_1()
            .border_color(p.line)
            .rounded(px(17.))
            .shadow_lg()
            .occlude()
            .child(
                row()
                    .flex_shrink_0()
                    .justify_between()
                    .px(px(19.))
                    .pt(px(15.))
                    .pb(px(8.))
                    .child(label(caption, 16., p.text).font_weight(FontWeight::SEMIBOLD))
                    .child(button(
                        "echo-dismiss",
                        "关闭",
                        "close",
                        false,
                        Action::Open(Sheet::Chat),
                        p,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("echo-sheet-scroll")
                    .min_h_0()
                    .max_h(px((room - 62.).max(30.)))
                    .overflow_y_scroll()
                    .px(px(19.))
                    .pt(px(5.))
                    .pb(px(20.))
                    .child(content),
            );
        let sheet = if motion {
            sheet
                .with_animation(
                    "echo-sheet-arrival",
                    Animation::new(Duration::from_millis(200)).with_easing(|t| {
                        twilight_ui::CubicBezier {
                            x1: 0.,
                            y1: 0.,
                            x2: 0.58,
                            y2: 1.,
                        }
                        .sample(t)
                    }),
                    |d, t| d.relative().top(px(5. * (1. - t))).opacity(t),
                )
                .into_any_element()
        } else {
            sheet.into_any_element()
        };
        let overlay = col()
            .absolute()
            .inset_0()
            .p(px(12.))
            .items_center()
            .justify_center()
            .bg(rgba(if p.bg.l < 0.5 { 0x000000b8 } else { 0x00000060 }))
            .occlude()
            .child(sheet);
        if motion {
            overlay
                .with_animation(
                    "echo-scrim-arrival",
                    Animation::new(Duration::from_millis(180)).with_easing(|t| {
                        twilight_ui::CubicBezier {
                            x1: 0.,
                            y1: 0.,
                            x2: 0.58,
                            y2: 1.,
                        }
                        .sample(t)
                    }),
                    |d, t| d.opacity(t),
                )
                .into_any_element()
        } else {
            overlay.into_any_element()
        }
    }
    fn transcript(&self, p: Ink, cx: &mut Context<Self>) -> Div {
        let mut d = col().gap(px(20.));
        for m in rows(&self.session["messages"]) {
            let user = m["role"] == "user";
            let body = rows(&m["content"])
                .iter()
                .filter(|v| v["type"] == "text")
                .map(|v| text(v, "text"))
                .collect::<Vec<_>>()
                .join("\n");
            if m["report"].is_object() {
                d = d.child(self.report(m, p, cx));
            } else if !body.is_empty() {
                if user {
                    d = d.child(
                        div()
                            .self_end()
                            .max_w(relative(0.87))
                            .px(px(15.))
                            .py(px(11.))
                            .border_1()
                            .rounded(px(16.))
                            .rounded_br(px(4.))
                            .border_color(p.line.blend(p.accent.opacity(0.30)))
                            .bg(p.paper.blend(p.accent.opacity(0.12)))
                            .child(label(body, 14., p.text)),
                    );
                } else {
                    d = d.child(
                        col()
                            .gap(px(6.))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(icon("sound", 14., p.accent))
                                    .child(label("回声", 12., p.muted)),
                            )
                            .child(label(body, 14., p.text)),
                    );
                }
            }
        }
        d
    }
}

impl Panel {
    fn report(&self, m: &Value, p: Ink, cx: &mut Context<Self>) -> Div {
        let report = &m["report"];
        let r = &report["result"];
        let dup = report["kind"] == "duplicates";
        let id = text(m, "id");
        let kind = if dup { "duplicates" } else { "quality" };
        let title = if dup { "重复检查" } else { "曲库体检" };
        let scope = match (r["scanned"].as_u64(), r["libraryTotal"].as_u64()) {
            (Some(n), Some(t)) => format!("已检查 {n} / {t} 首曲目"),
            (Some(n), _) => format!("已检查 {n} 首曲目"),
            _ => "正在读取检查结果".into(),
        };
        let state = if r["cancelled"] == true {
            "部分结果 · 已停止"
        } else if r["stale"] == true {
            "结果已过期"
        } else if r["complete"] == true {
            "检查完成"
        } else {
            "部分结果"
        };
        let mut card = col()
            .p(px(15.))
            .border_1()
            .border_color(p.line)
            .rounded(px(15.))
            .bg(p.paper)
            .child(
                row()
                    .gap(px(7.))
                    .child(icon(kind, 18., p.accent))
                    .child(
                        label(title, 15., p.text)
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        label(state, 11., p.muted)
                            .px(px(7.))
                            .py(px(3.))
                            .bg(p.raised)
                            .rounded(px(8.)),
                    ),
            )
            .child(label(scope.clone(), 12., p.muted).mt(px(9.)));
        if r["stale"] == true {
            card = card.child(label("曲库已变化，重新检查可获得当前结果。", 12., p.muted));
        } else if r["freshnessUnknown"] == true {
            card = card.child(label("暂时无法核对曲库是否变化。", 12., p.muted));
        }
        let when = text(report, "createdAt");
        if !when.is_empty() {
            let time = chrono::DateTime::parse_from_rfc3339(when)
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%m/%d %H:%M")
                        .to_string()
                })
                .unwrap_or_else(|_| when.to_owned());
            card = card.child(label(time, 12., p.muted).mt(px(4.)));
        }
        if !dup {
            let values = [
                ("无损曲目", "lossless"),
                ("高采样率", "hiRes"),
                ("缺失流派", "missingGenre"),
                ("缺失封面", "missingCover"),
                ("缺失 BPM", "missingBpm"),
            ];
            let mut metrics = col().mt(px(23.)).mb(px(15.)).gap(px(17.));
            for group in values.chunks(3) {
                let mut line = row().gap(px(6.));
                for (caption, key) in group {
                    line = line.child(
                        col()
                            .flex_1()
                            .child(label(
                                r[*key]
                                    .as_u64()
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "—".into()),
                                23.,
                                p.text,
                            ))
                            .child(label(*caption, 12., p.muted)),
                    );
                }
                if group.len() == 2 {
                    line = line.child(div().flex_1())
                }
                metrics = metrics.child(line);
            }
            card = card.child(metrics).child(button(
                format!("echo-report-details-{id}"),
                "格式、采样率与位深",
                "down",
                true,
                Action::ToggleReport(id.into()),
                p,
                cx,
            ));
            if self.reports.contains(id) {
                for (cap, k) in [
                    ("格式", "formats"),
                    ("采样率", "sampleRates"),
                    ("位深", "bitDepths"),
                ] {
                    card = card.child(label(cap, 13., p.text));
                    if let Some(obj) = r[k].as_object().filter(|m| !m.is_empty()) {
                        let mut rows: Vec<_> = obj.iter().collect();
                        rows.sort_by_key(|(_, n)| std::cmp::Reverse(n.as_u64()));
                        for (name, n) in rows {
                            let t = match k {
                                "sampleRates" => name
                                    .parse::<f32>()
                                    .ok()
                                    .filter(|v| *v > 0.)
                                    .map(|n| format!("{} kHz", n / 1000.))
                                    .unwrap_or_else(|| "未知".into()),
                                "bitDepths" => format!("{name} bit"),
                                _ => name.clone(),
                            };
                            card = card.child(
                                row()
                                    .justify_between()
                                    .child(label(t, 12., p.muted))
                                    .child(label(n.to_string(), 12., p.muted)),
                            );
                        }
                    } else {
                        card = card.child(label("暂无数据", 12., p.muted));
                    }
                }
            }
        } else {
            let count = r["totalGroups"].as_u64().unwrap_or_default();
            card = card.child(label(format!("{count} 组疑似重复"), 18., p.text).my(px(12.)));
            for g in rows(&r["duplicateGroups"]) {
                card = card.child(label(text(g, "title").to_owned(), 14., p.text));
                for t in rows(&g["candidates"]) {
                    card = card.child(label(
                        format!("{} · {}", text(t, "title"), text(t, "artist")),
                        12.,
                        p.muted,
                    ))
                }
            }
        }
        card.child(row().gap(px(6.)).mt(px(12.)).child(button(format!("echo-report-ai-{id}"),"用 AI 分析","sound",true,Action::Analyze(format!("请分析这段对话中报告时间为 {when} 的{title}报告（{scope}），先列方案，不自动修改或删除。")),p,cx)).child(button(format!("echo-report-redo-{id}"),"重新检查","",true,Action::Workflow(kind),p,cx)))
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = inks(w, cx);
        let key = self.current();
        let draft = self.drafts.get(&key).cloned().unwrap_or_default();
        let mut chat = col().px(px(19.)).pt(px(24.)).pb(px(28.));
        if rows(&self.session["messages"]).is_empty() {
            chat = chat.child(self.welcome(p, w, cx))
        } else {
            chat = chat.child(self.transcript(p, cx))
        }
        if !self.run.is_null() {
            let msg = text(&self.run, "streaming");
            if !msg.is_empty() {
                chat = chat.child(label(msg.to_owned(), 14., p.text));
            }
            if active(&self.run) {
                chat = chat.child(label(
                    if self.run["phase"] == "scanning" {
                        "正在检查曲库…"
                    } else {
                        "正在处理…"
                    },
                    13.,
                    p.muted,
                ));
            }
            if let Some(e) = self.run["error"].as_str() {
                chat = chat.child(label(e.to_owned(), 13., p.text));
            }
            for c in rows(&self.run["cards"])
                .iter()
                .filter(|c| c["resolved"] != true)
            {
                let card = &c["card"];
                let id = text(card, "id");
                let mut details = col().gap(px(4.));
                let preview = &card["preview"];
                for (key, val) in preview["patch"].as_object().into_iter().flatten() {
                    details = details.child(label(format!("{key} → {val}"), 13., p.text));
                }
                for patch in rows(&preview["patches"]) {
                    details = details.child(label(
                        format!("{} — {}", text(patch, "title"), text(patch, "artist")),
                        14.,
                        p.text,
                    ));
                    for (key, val) in patch["changes"].as_object().into_iter().flatten() {
                        details = details.child(label(format!("{key} → {val}"), 13., p.muted));
                    }
                }
                for track in rows(&preview["tracks"]) {
                    details = details.child(label(
                        format!("{} — {}", text(track, "title"), text(track, "artist")),
                        13.,
                        p.text,
                    ));
                }
                if let Some(n) = preview["total"].as_u64() {
                    details = details.child(label(format!("共 {n} 首"), 12., p.muted));
                }
                chat = chat.child(
                    col()
                        .gap(px(7.))
                        .border_1()
                        .border_color(p.line)
                        .rounded(px(12.))
                        .bg(p.paper)
                        .p(px(12.))
                        .child(label("需要你的确认", 12., p.muted))
                        .child(label(text(card, "title").to_owned(), 15., p.text))
                        .child(label(text(card, "reason").to_owned(), 13., p.muted))
                        .child(details)
                        .child(
                            row()
                                .child(button(
                                    format!("echo-allow-{id}"),
                                    "确认",
                                    "check",
                                    true,
                                    Action::Confirm(id.into(), true),
                                    p,
                                    cx,
                                ))
                                .child(button(
                                    format!("echo-reject-{id}"),
                                    "拒绝",
                                    "close",
                                    true,
                                    Action::Confirm(id.into(), false),
                                    p,
                                    cx,
                                )),
                        ),
                );
            }
        }
        let stop = active(&self.run);
        let can_send = !self.busy && (stop || !draft.trim().is_empty());
        let action = if stop { Action::Stop } else { Action::Send };
        let send = button(
            "echo-send",
            if stop {
                "停止本轮操作"
            } else {
                "发送消息"
            },
            if stop { "stop" } else { "send" },
            false,
            action,
            Ink {
                muted: gpui::white(),
                ..p
            },
            cx,
        )
        .bg(p.accent)
        .size(px(33.))
        .rounded(px(10.))
        .aria_disabled(!can_send)
        .when(!can_send, |d| d.opacity(0.4));
        let owner = cx.entity().downgrade();
        let bottom = col()
            .flex_shrink_0()
            .px(px(16.))
            .pt(px(6.))
            .pb(px(16.))
            .gap(px(8.))
            .border_t_1()
            .border_color(p.line)
            .child(
                row()
                    .child(button(
                        "echo-task-menu",
                        "音乐任务",
                        "plus",
                        true,
                        Action::Open(Sheet::Tasks),
                        p,
                        cx,
                    ))
                    .child(button(
                        "echo-shortcuts",
                        "快捷指令",
                        "playlist",
                        true,
                        Action::Open(Sheet::Shortcuts),
                        p,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(label("Ctrl ↵ 发送", 11., p.muted)),
            )
            .child(
                row()
                    .items_end()
                    .rounded(px(15.))
                    .border_1()
                    .border_color(p.line)
                    .bg(p.paper)
                    .px(px(12.))
                    .py(px(9.))
                    .gap(px(10.))
                    .child(
                        div().flex_1().min_w_0().child(
                            twilight_ui::BohrInput::new(format!("echo-draft-{key}"), draft)
                                .multiline(2)
                                .row_metrics(18., 0.)
                                .bg(p.paper)
                                .border_0()
                                .w_full()
                                .placeholder("聊聊音乐，或交给我一个任务…")
                                .on_change(move |v, _, cx| {
                                    let _ = owner.update(cx, |s, cx| {
                                        s.drafts.insert(key.clone(), v);
                                        cx.notify()
                                    });
                                }),
                        ),
                    )
                    .child(send),
            );
        let mut pane = col()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.bg)
            .font_family("Segoe UI")
            .text_color(p.text)
            .child(self.header(p, cx))
            .child(
                div()
                    .id("echo-timeline")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(chat),
            )
            .child(bottom);
        if self.sheet != Sheet::Chat {
            pane = pane.child(self.sheet(w, p, cx));
        }
        if let Some(e) = &self.error {
            pane = pane.child(
                div()
                    .absolute()
                    .bottom(px(110.))
                    .left(px(12.))
                    .right(px(12.))
                    .p(px(10.))
                    .rounded(px(8.))
                    .bg(p.raised)
                    .child(label(e.clone(), 13., p.text))
                    .child(button(
                        "echo-retry",
                        "刷新",
                        "",
                        true,
                        Action::Refresh,
                        p,
                        cx,
                    )),
            )
        }
        pane.id("echo-native-panel")
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                if (e.keystroke.modifiers.control || e.keystroke.modifiers.platform)
                    && e.keystroke.key == "enter"
                    && s.sheet == Sheet::Chat
                {
                    s.act(Action::Send, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                } else if e.keystroke.key == "escape" && s.sheet != Sheet::Chat {
                    s.act(Action::Open(Sheet::Chat), cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
    }
}
