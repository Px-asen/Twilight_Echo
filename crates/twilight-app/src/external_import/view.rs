use super::*;
use gpui::{
    AnyElement, Div, FontWeight, Hsla, KeyDownEvent, MouseButton, Role, SharedString, Window, div,
    px, rgba,
};
use std::rc::Rc;
use twilight_ui::{ActiveThemeState, BohrInput, BohrPalette, BohrSelect, SelectOption};
pub(crate) fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
pub(crate) fn row() -> Div {
    div().flex().items_center().min_w_0()
}
pub(crate) fn label(s: impl Into<String>, pxs: f32, fg: Hsla, bold: bool) -> Div {
    div()
        .text_size(px(pxs))
        .text_color(fg)
        .when(bold, |d| d.font_weight(FontWeight::SEMIBOLD))
        .child(s.into())
}
pub(crate) fn audit(key: &str, child: impl IntoElement) -> Div {
    let key = format!("import-{key}");
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.clone(), b, cx))
        .child(child)
}
pub(crate) fn val<'a>(v: &'a Value, key: &str, alt: &'a str) -> &'a str {
    v[key].as_str().filter(|s| !s.is_empty()).unwrap_or(alt)
}
pub(crate) fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub(crate) fn action<T: Render>(
    id: &str,
    body: Div,
    hint: &str,
    enabled: bool,
    cx: &Context<T>,
    f: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> AnyElement {
    let h = Rc::new(f);
    audit(
        id,
        body.id(SharedString::from(format!("import-{id}")))
            .role(Role::Button)
            .aria_label(hint.to_owned())
            .when(enabled, |d| {
                d.tab_index(0)
                    .cursor_pointer()
                    .hover(|d| d.opacity(0.84))
                    .focus_visible(|d| d.border_2())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        h(s, cx);
                    }))

            })
            .when(!enabled, |d| d.opacity(0.52)),
    )
    .into_any_element()
}
pub(crate) fn button<T: Render>(
    id: &str,
    s: &str,
    primary: bool,
    enabled: bool,
    p: &BohrPalette,
    cx: &Context<T>,
    f: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> AnyElement {
    action(
        id,
        row()
            .justify_center()
            .min_h(px(37.))
            .px(px(14.))
            .py(px(7.))
            .rounded(px(9.))
            .bg(if primary { p.primary } else { p.subtle_bg })
            .border_1()
            .border_color(if primary { p.primary } else { p.card_border })
            .child(label(
                s,
                14.,
                if primary { p.on_accent } else { p.neutral_900 },
                false,
            )),
        s,
        enabled,
        cx,
        f,
    )
}
pub(crate) fn input<T: Render>(
    id: &str,
    title: &str,
    hint: &str,
    value: &str,
    masked: bool,
    busy: bool,
    p: &BohrPalette,
    cx: &Context<T>,
    change: impl Fn(&mut T, String, &mut Context<T>) + 'static,
    submit: impl Fn(&mut T, &mut Context<T>) + 'static,
) -> Div {
    let a = cx.weak_entity();
    let b = a.clone();
    let field = BohrInput::new(
        SharedString::from(format!("import-input-{id}")),
        value.to_owned(),
    )
    .masked(masked)
    .disabled(busy)
    .placeholder(hint.to_owned())
    .w_full()
    .h(px(40.))
    .rounded(px(8.))
    .bg(p.subtle_bg)
    .on_change(move |v, _, cx| {
        let _ = a.update(cx, |s, cx| {
            change(s, v, cx);
            cx.notify();
        });
    })
    .on_submit(move |_, _, cx| {
        let _ = b.update(cx, |s, cx| submit(s, cx));
    });
    col()
        .w_full()
        .gap(px(8.))
        .when(!title.is_empty(), |d| {
            d.child(label(title, 13., p.neutral_900, true))
        })
        .child(audit(id, field))
}
impl Importer {
    fn selector(
        &self,
        id: &str,
        title: &str,
        value: String,
        options: Vec<SelectOption>,
        p: &BohrPalette,
        cx: &Context<Self>,
        selected: impl Fn(&mut Self, &str, &mut Context<Self>) + 'static,
    ) -> Div {
        let handle = cx.weak_entity();
        let select = handle.clone();
        let name = id.to_string();
        let open = self.menu == id;
        let field = BohrSelect::new(
            SharedString::from(format!("imp-select-{id}")),
            value,
            options,
        )
        .open(open)
        .disabled(self.source_locked())
        .w_full()
        .on_toggle(move |open, _, cx| {
            let _ = handle.update(cx, |s, cx| {
                s.menu = if open { name.clone() } else { String::new() };
                cx.notify();
            });
        })
        .on_select(move |v, _, cx| {
            let _ = select.update(cx, |s, cx| {
                s.menu.clear();
                selected(s, v.as_ref(), cx);
                cx.notify();
            });
        });
        col()
            .min_w_0()
            .gap(px(8.))
            .child(label(title, 13., p.neutral_900, true))
            .child(audit(id, field))
    }
    fn file_tab(&self, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let file = col()
            .w_full()
            .py(px(28.))
            .px(px(16.))
            .items_center()
            .gap(px(12.))
            .rounded(px(9.))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border)
            .child(label("↥", 30., p.primary, false))
            .child(label(
                val(&self.stage["preview"]["source"], "label", "选择歌单文件"),
                14.,
                p.neutral_900,
                true,
            ))
            .child(
                label(
                    "M3U / M3U8 · PLS · XSPF · WPL · ASX · KGL · Apple XML · CSV / TXT",
                    12.,
                    p.fg_muted,
                    false,
                )
                .text_center(),
            );
        col().gap(px(10.)).child(action("file",file,"选择歌单文件",!self.source_locked(),cx,|s,cx|s.choose_file(cx)))
            .child(label("每个文件最多 8 MiB、每份歌单最多 20,000 条。FPL / FPLite 使用“歌单文件桥接”插件，或从 foobar2000 导出 M3U8。",12.,p.fg_muted,false).line_height(px(20.)))
    }
    fn link_tab(&self, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let mut d=col().gap(px(10.)).child(input("link","歌单分享链接","网易云、QQ、Spotify、Apple Music…",&self.url,false,self.source_locked(),p,cx,|s,v,cx|{s.url=v;s.detect(cx)},|s,cx|s.link(cx)))
            .child(label("国内音源复用已启用插件。Spotify、Apple Music、TIDAL 支持有权限时直读；受限时可切换文件导入。",12.,p.fg_muted,false).line_height(px(20.)));
        d=d.child(action("link-help",row().py(px(4.)).child(label(if self.link_help{"收起导入帮助"}else{"如何获取歌单链接？"},13.,p.primary,true)),
            "如何获取歌单链接？",true,cx,|s,cx|{s.link_help=!s.link_help;cx.notify()}));
        if self.link_help {
            for line in [
                "打开歌单，在手机的分享菜单或电脑的「…」中复制链接。可以粘贴整段分享文案。",
                "QQ 音乐  ·  y.qq.com/n/ryqq/playlist/123 或 QQ:123。先启用 QQ 音乐音源；受限歌单请登录有权限的账号。",
                "网易云  ·  music.163.com/playlist?id=123 或 网易云:123，也支持 163cn.tv 分享短链。",
                "Spotify  ·  open.spotify.com/playlist/…   TIDAL  ·  tidal.com/playlist/…  受限内容需访问令牌。",
                "Apple Music  ·  music.apple.com/cn/playlist/…  私人资料库需开发者和用户令牌。",
                "短链无法识别时，请在浏览器打开再复制完整地址。遇到 500003 请检查插件版本与登录权限，也可切换到文件导入 M3U8 或 CSV。",
            ]{d=d.child(label(line,13.,p.fg_muted,false).line_height(px(20.)))}
        }
        if matches!(self.platform.as_str(), "spotify" | "apple" | "tidal") {
            d = d.child(action(
                "auth-expand",
                row().py(px(4.)).child(label(
                    if self.auth_open {
                        "▾  本次读取授权"
                    } else {
                        "▸  本次读取授权"
                    },
                    13.,
                    p.fg_muted,
                    false,
                )),
                "本次读取授权",
                !self.source_locked(),
                cx,
                |s, cx| {
                    s.auth_open = !s.auth_open;
                    cx.notify();
                },
            ));
            if self.auth_open {
                let fields: &[(usize, &str)] = if self.platform == "apple" {
                    &[(1, "开发者令牌"), (2, "Music User Token（私人资料库）")]
                } else {
                    &[(0, "OAuth 访问令牌")]
                };
                for &(i, name) in fields {
                    d = d.child(input(
                        &format!("credential-{i}"),
                        name,
                        "",
                        &self.credentials[i],
                        true,
                        self.source_locked(),
                        p,
                        cx,
                        move |s, v, _| s.credentials[i] = v,
                        |_, _| {},
                    ));
                }
                if self.platform != "spotify" {
                    d = d.child(input(
                        "country",
                        "地区代码",
                        "US",
                        &self.country,
                        false,
                        self.source_locked(),
                        p,
                        cx,
                        |s, v, _| s.country = v.chars().take(2).collect(),
                        |_, _| {},
                    ));
                }
                d = d.child(label(
                    "令牌仅用于本次读取，不随歌单保存。",
                    12.,
                    p.fg_muted,
                    false,
                ));
            }
        }
        d.child(row().child(button(
            "read",
            if self.source_locked() {
                "正在读取…"
            } else if self.target_id.is_some() {
                "读取更新预览"
            } else {
                "读取歌单"
            },
            true,
            self.can_read_link(),
            p,
            cx,
            |s, cx| s.link(cx),
        )))
    }
    fn preview(&self, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let preview = &self.stage["preview"];
        let mut d = col()
            .mt(px(22.))
            .pt(px(20.))
            .gap(px(14.))
            .border_t_1()
            .border_color(p.card_border)
            .child(input(
                "name",
                "歌单名称",
                "",
                &self.name,
                false,
                self.source_locked(),
                p,
                cx,
                |s, v, _| s.name = v.chars().take(80).collect(),
                |_, _| {},
            ));
        if preview["playlistCount"].as_u64().unwrap_or(0) > 1 {
            let opts = list(&self.stage["lists"])
                .iter()
                .map(|l| {
                    SelectOption::new(
                        l["index"].to_string(),
                        format!("{}（{}）", val(l, "name", ""), l["count"]),
                    )
                })
                .collect();
            d = d.child(self.selector(
                "apple-playlist",
                "选择 Apple 资料库歌单",
                self.playlist_index.to_string(),
                opts,
                p,
                cx,
                |s, v, cx| {
                    if let Ok(i) = v.parse::<usize>() {
                        s.draft_action("configure", json!({"playlistIndex":i}), cx);
                    }
                },
            ));
        }
        if preview["columnCount"].as_u64().unwrap_or(0) > 0 {
            d = d.child(action(
                "mapping",
                row().child(label(
                    if self.columns_open {
                        "▾  识别列：可调整歌名、艺术家和时长"
                    } else {
                        "▸  识别列：可调整歌名、艺术家和时长"
                    },
                    13.,
                    p.fg_muted,
                    false,
                )),
                "识别列",
                !self.source_locked(),
                cx,
                |s, cx| {
                    s.columns_open = !s.columns_open;
                    cx.notify();
                },
            ));
            if self.columns_open {
                let mut grid = div().grid().grid_cols(2).gap(px(12.));
                for (key, title) in [
                    ("title", "歌名"),
                    ("artist", "艺术家"),
                    ("album", "专辑"),
                    ("duration", "时长"),
                    ("isrc", "ISRC"),
                    ("location", "路径 / URL"),
                ] {
                    let mut opts = vec![SelectOption::new("none", "未提供")];
                    opts.extend(list(&self.stage["columns"]).iter().map(|c| {
                        SelectOption::new(c["index"].to_string(), val(c, "name", "").to_string())
                    }));
                    grid = grid.child(
                        self.selector(
                            &format!("map-{key}"),
                            title,
                            self.mapping[key]
                                .as_u64()
                                .map(|i| i.to_string())
                                .unwrap_or_else(|| "none".into()),
                            opts,
                            p,
                            cx,
                            move |s, v, cx| {
                                let mut next=s.mapping.clone();
                                if let Ok(i) = v.parse::<u64>() { next[key]=i.into(); }
                                else if let Some(m)=next.as_object_mut(){m.remove(key);}
                                s.mapping=next.clone();s.mapping_draft=true;
                                s.draft_action("configure", json!({"columns":next}), cx);
                            },
                        ),
                    );
                }
                d = d.child(grid);
            }
        }
        for w in list(&preview["warnings"]) {
            if let Some(t) = w.as_str() {
                d = d.child(label(t, 12., p.fg_muted, false));
            }
        }
        d = d.child(label(
            format!("{} 条 · 原始顺序与重复歌曲均保留", preview["count"]),
            13.,
            p.neutral_900,
            true,
        ));
        let mut rows = col().pl(px(14.));
        for (i, v) in list(&self.stage["rows"]).iter().enumerate() {
            rows = rows.child(
                row()
                    .gap(px(12.))
                    .py(px(6.))
                    .child(
                        label(
                            format!("{}.  {}", i + 1, val(&v["original"], "title", "信息缺失")),
                            13.,
                            p.neutral_900,
                            false,
                        )
                        .truncate(),
                    )
                    .child(
                        label(
                            val(&v["original"], "artist", "艺术家未提供"),
                            12.,
                            p.fg_muted,
                            false,
                        )
                        .truncate(),
                    ),
            );
        }
        d = d.child(rows);
        if let Some(n) = preview["count"].as_u64().filter(|n| *n > 8) {
            d = d.child(label(
                format!("另有 {} 条，导入后分页显示。", n - 8),
                12.,
                p.fg_muted,
                false,
            ));
        }
        if self.target["locallyEdited"] == true {
            d = d.child(action(
                "overwrite",
                row()
                    .gap(px(8.))
                    .child(
                        row()
                            .size(px(13.))
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(if self.overwrite {
                                p.primary
                            } else {
                                p.card_border
                            })
                            .bg(if self.overwrite { p.primary } else { p.card_bg })
                            .when(self.overwrite, |r| {
                                r.child(label("✓", 10., p.on_accent, true))
                            }),
                    )
                    .child(label(
                        "覆盖原歌单中的本地成员编辑（默认另存副本）",
                        12.,
                        p.neutral_900,
                        false,
                    )),
                "覆盖本地成员编辑",
                !self.source_locked(),
                cx,
                |s, cx| {
                    s.overwrite = !s.overwrite;
                    cx.notify();
                },
            ));
        }
        d.child(
            row()
                .justify_end()
                .flex_wrap()
                .gap(px(12.))
                .child(button(
                    "discard",
                    "丢弃暂存",
                    false,
                    !self.source_locked(),
                    p,
                    cx,
                    |s, cx| s.draft_action("discard", json!({}), cx),
                ))
                .child(button(
                    "later",
                    "稍后继续",
                    false,
                    true,
                    p,
                    cx,
                    |s, cx| s.close(cx),
                ))
                .child(button(
                    "save",
                    if self.target_id.is_some() {
                        if self.target["locallyEdited"] == true && !self.overwrite {
                            "另存为副本"
                        } else {
                            "确认更新"
                        }
                    } else {
                        "保存到歌单"
                    },
                    true,
                    !self.source_locked() && preview["complete"] == true,
                    p,
                    cx,
                    |s, cx| s.save(cx),
                )),
        )
    }
}
pub(crate) fn modal_focus<T: 'static>(
    w: &mut Window,
    cx: &mut Context<T>,
    id: String,
) -> gpui::FocusHandle {
    w.use_keyed_state(SharedString::from(id), cx, |w, cx| {
        let h = cx.focus_handle();
        h.focus(w, cx);
        h
    })
    .read(cx)
    .clone()
}
pub(crate) fn trap_tab(
    trap: &gpui::FocusHandle,
    e: &KeyDownEvent,
    w: &mut Window,
    cx: &mut gpui::App,
) {
    if e.keystroke.key != "tab" {
        return;
    }
    cx.stop_propagation();
    w.prevent_default();
    if e.keystroke.modifiers.shift {
        w.focus_prev(cx);
    } else {
        w.focus_next(cx);
    }
    if !trap.contains_focused(w, cx) {
        trap.focus(w, cx);
        w.focus_next(cx);
    }
}
impl Render for Importer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let trap = modal_focus(w, cx, format!("external-import-focus-{}", self.epoch));
        let mut panel = col()
            .id("external-import-dialog")
            .track_focus(&trap)
            .tab_stop(false)
            .capture_key_down(move |e, w, cx| trap_tab(&trap, e, w, cx))
            .tab_group()
            .role(Role::Dialog)
            .aria_label("外部歌单导入")
            .occlude()
            .w(px((w.viewport_size().width.as_f32() - 56.).min(620.)))
            .max_h(px((w.viewport_size().height.as_f32() - 56.).max(140.)))
            .overflow_y_scroll().track_scroll(&self.scroll)
            .rounded(px(20.))
            .border_1()
            .border_color(p.card_border)
            .p(px(28.))
            .bg(p.card_bg)
            .text_color(p.neutral_900)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        col()
                            .gap(px(8.))
                            .child(label("PLAYLIST IMPORT", 11., p.primary, true))
                            .child(label(
                                if self.target_id.is_some() {
                                    "更新外部歌单"
                                } else {
                                    "导入外部歌单"
                                },
                                25.,
                                p.neutral_900,
                                true,
                            )),
                    )
                    .child(action(
                        "close",
                        row().justify_center().size(px(32.)).child(label(
                            "×",
                            22.,
                            p.neutral_900,
                            false,
                        )),
                        "关闭导入",
                        true,
                        cx,
                        |s, cx| s.close(cx),
                    )),
            )
            .child(
                label(
                    "读取和音源匹配在后台继续；确认保存后加入歌单库。",
                    14.,
                    p.fg_muted,
                    false,
                )
                .mt(px(6.))
                .mb(px(22.)),
            );
        let mut tabs = row()
            .w_full()
            .gap(px(6.))
            .p(px(4.))
            .rounded(px(11.))
            .bg(p.subtle_bg);
        for (file, t) in [(false, "粘贴链接"), (true, "选择文件")] {
            let selected = self.mode_file == file;
            tabs = tabs.child(
                div().flex_1().child(action(
                    if file { "tab-file" } else { "tab-link" },
                    row()
                        .w_full()
                        .justify_center()
                        .h(px(37.))
                        .rounded(px(9.))
                        .when(selected, |d| d.bg(p.card_bg).shadow_sm())
                        .child(label(
                            t,
                            14.,
                            if selected { p.primary } else { p.neutral_900 },
                            false,
                        )),
                    t,
                    !self.source_locked(),
                    cx,
                    move |s, cx| {
                        s.mode_file = file;
                        s.menu.clear();
                        cx.notify();
                    },
                )),
            );
        }
        panel = panel.child(tabs.mb(px(22.))).child(if self.mode_file {
            self.file_tab(&p, cx)
        } else {
            self.link_tab(&p, cx)
        });
        let doc = &self.stage["preview"];
        let locale = twilight_ui::ActiveLocaleState::current(cx);
        let page = doc["page"].as_u64().unwrap_or(1);
        if doc["reading"] == true {
            let phase = if self.stage["queued"] == true {
                twilight_ui::l(locale, "排队中", "Queued")
            } else if doc["retrying"] == true {
                twilight_ui::l(locale, "重试中", "Retrying")
            } else {
                twilight_ui::l(locale, "读取中", "Reading")
            };
            let n = doc["count"].as_f64().unwrap_or(0.);
            let total = doc["total"].as_f64().unwrap_or(1.).max(1.);
            panel = panel.child(
                col()
                    .mt(px(12.))
                    .p(px(14.))
                    .gap(px(8.))
                    .rounded(px(10.))
                    .bg(p.subtle_bg)
                    .child(label(if locale.is_en() { format!("Page {page} · {phase}") }
                        else { format!("第 {page} 页 · {phase}") }, 13., p.fg_muted, true))
                    .child(
                        div()
                            .h(px(5.))
                            .w_full()
                            .rounded_full()
                            .bg(p.card_border)
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative((n / total).clamp(0., 1.) as f32))
                                    .bg(p.primary),
                            ),
                    )
                    .child(label(
                        format!(
                            "已读取 {} / {} 条 · 完成前保留“不完整”标记",
                            n,
                            doc["total"]
                                .as_i64()
                                .map(|i| i.to_string())
                                .unwrap_or_else(|| "…".into())
                        ),
                        12.,
                        p.fg_muted,
                        false,
                    ))
                    .child(button(
                        "cancel-read",
                        "取消读取",
                        false,
                        self.can_cancel_read(),
                        &p,
                        cx,
                        |s, cx| s.draft_action("cancel", json!({}), cx),
                    )),
            );
        }
        let msg = if self.error.is_empty() {
            doc["error"].as_str().unwrap_or("")
        } else {
            &self.error
        };
        if !msg.is_empty() {
            let from_read = self.error.is_empty() && doc["page"].is_number();
            let mut notice = twilight_shell::user_notice::import_notice(
                locale, msg,
                if from_read { doc["firstError"].as_str().unwrap_or_default() } else { "" },
                if from_read { self.cooldown() } else { 0 },
            );
            if from_read {
                notice.title = if locale.is_en() { format!("Page {page} · {}", notice.title) }
                    else { format!("第 {page} 页 · {}", notice.title) };
            }
            panel = panel.child(
                col().gap(px(4.)).text_color(p.fg_muted)
                    .child(label(notice.title, 14., p.danger, true))
                    .child(label(notice.advice, 13., p.fg_muted, false))
                    .child(twilight_ui::overlays::TechnicalDetails {
                        id: "import-error-details", text: notice.details,
                    })
                    .line_height(px(20.8))
                    .bg(p.danger.opacity(0.08))
                    .p(px(12.))
                    .rounded(px(8.))
                    .mt(px(12.))
                    .id("import-error")
                    .role(Role::Alert),
            );
        }
        if doc.is_object() {
            panel = panel.child(self.preview(&p, cx));
        }
        div()
            .id("external-import")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x0000007a))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    w.prevent_default();
                    cx.stop_propagation();
                    if !s.menu.is_empty() {
                        s.menu.clear();
                        cx.notify();
                    } else {
                        s.close(cx);
                    }
                }
            }))
            .on_click(cx.listener(|s, _, _, cx| s.close(cx)))
            .child(twilight_ui::BackdropBlur::new(
                "external-import-blur",
                px(8.),
            ))
            .child(panel)
    }
}
