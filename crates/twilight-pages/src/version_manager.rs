//! Standalone version manager opened from an album or song, not the release metadata panel.
use crate::dialogs::{DialogsAction, DialogsActions};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, rc::Rc};
use twilight_core::twilight_db::{
    version_catalog::{DetailRow, Row},
    version_rules::{Operation, Scope},
};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrInput, UiLocale, l};
pub const OPS: [(Operation, &str); 8] = [
    (Operation::Sources, "关联为同版本的多个来源"),
    (Operation::Family, "关联为不同版本"),
    (Operation::Split, "拆分所选来源"),
    (Operation::Reset, "撤回所选人工关系"),
    (Operation::Label, "修改版本标签"),
    (Operation::PreferSource, "设为偏好来源"),
    (Operation::PreferVersion, "设为偏好版本"),
    (Operation::ClearPreference, "清除偏好"),
];
pub fn op_label(op: Operation, locale: UiLocale) -> &'static str {
    match op {
        Operation::Sources => l(
            locale,
            "关联为同版本的多个来源",
            "Link as sources of same version",
        ),
        Operation::Family => l(locale, "关联为不同版本", "Link as distinct versions"),
        Operation::Split => l(locale, "拆分所选来源", "Split selected sources"),
        Operation::Reset => l(locale, "撤回所选人工关系", "Reset manual links"),
        Operation::Label => l(locale, "修改版本标签", "Edit version label"),
        Operation::PreferSource => l(locale, "设为偏好来源", "Set preferred source"),
        Operation::PreferVersion => l(locale, "设为偏好版本", "Set preferred version"),
        Operation::ClearPreference => l(locale, "清除偏好", "Clear preference"),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmbeddedHost {
    TrackInfo,
    LibraryInbox,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub scope: Scope,
    #[serde(default)]
    pub from_release: bool,
    #[serde(default)]
    pub embedded: Option<EmbeddedHost>,
    pub query: String,
    pub label: String,
    pub selected: Vec<String>,
    pub page: usize,
    pub total: usize,
    pub rows: Vec<Row>,
    pub related: bool,
    pub loading: bool,
    pub saving: bool,
    pub playing: bool,
    pub scope_open: bool,
    pub error: String,
    pub notice: String,
    pub stale: bool,
    pub preview: String,
    pub changes: Vec<(String, String, String)>,
    pub changes_total: usize,
    pub changes_page: usize,
    pub detail: Option<Row>,
    pub details: Vec<DetailRow>,
    pub detail_page: usize,
    pub detail_total: usize,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            scope: Scope::Tracks,
            from_release: false,
            embedded: None,
            query: String::new(),
            label: String::new(),
            selected: vec![],
            page: 0,
            total: 0,
            rows: vec![],
            related: false,
            loading: false,
            saving: false,
            playing: false,
            scope_open: false,
            error: String::new(),
            notice: String::new(),
            stale: false,
            preview: String::new(),
            changes: vec![],
            changes_total: 0,
            changes_page: 0,
            detail: None,
            details: vec![],
            detail_page: 0,
            detail_total: 0,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    ScopeMenu(bool),
    Scope(Scope),
    Query(String),
    Label(String),
    Toggle(String),
    Clear,
    Related(Option<String>),
    Page(usize),
    Read,
    Prepare(Operation),
    Confirm,
    CancelPreview,
    PreviewPage(usize),
    Details(Option<String>, usize),
    Play,
    CancelPlay,
    CloseParent,
    TrackInfoBackKey,
}
pub(crate) fn render(m: &Model, a: &DialogsActions, w: &mut Window, cx: &mut App) -> AnyElement {
    render_content(m, a, w, cx, false)
}
pub(crate) fn render_embedded(
    m: &Model,
    a: &DialogsActions,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_content(m, a, w, cx, true)
}
fn render_content(
    m: &Model,
    a: &DialogsActions,
    w: &mut Window,
    cx: &mut App,
    embedded: bool,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let ink = p.neutral_900;
    let muted = p.neutral_500;
    let line = p.card_border;
    let fill = p.subtle_bg;
    let hover = p.hover_bg;
    let (close, restore) = w
        .use_keyed_state("versions-focus", cx, |w, cx| {
            let r = w.focused(cx);
            let f = cx.focus_handle().tab_stop(true);
            f.focus(w, cx);
            (f, r)
        })
        .read(cx)
        .clone();
    let scope_focus = w
        .use_keyed_state("versions-dialog-scope", cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone();
    let stops = Rc::new(RefCell::new(vec![]));
    // The nested Electron dialog inherits the metadata panel's compact line height.
    let control_h = if m.from_release { 32.67 } else { 38.43 };
    let btn = |id: &str,
               label: String,
               enabled: bool,
               intent: Option<Intent>,
               w: &mut Window,
               cx: &mut App| {
        let key = format!("versions-{id}");
        let audit = key.clone();
        let fh = if intent.is_none() {
            close.clone()
        } else {
            w.use_keyed_state(format!("{key}-focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        };
        let bus = a.clone();
        let back = restore.clone();
        let call = Rc::new(move |w: &mut Window, cx: &mut App| {
            if let Some(i) = &intent {
                bus.dispatch(&DialogsAction::Versions(i.clone()));
            } else {
                if let Some(f) = &back {
                    f.focus(w, cx);
                }
                bus.dispatch(&DialogsAction::DismissModal);
            }
        });
        let click = call.clone();
        let enter = call.clone();
        if enabled {
            stops.borrow_mut().push(fh.clone());
        }
        div()
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record(audit.clone(), b, cx)
            })
            .id(SharedString::from(key))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(7.))
            .min_h(px(control_h))
            .rounded(px(6.))
            .border_1()
            .border_color(line)
            .text_color(ink)
            .when(fh.is_focused(w), |d| d.border_color(p.primary))
            .aria_label(label.clone())
            .child(label)
            .when(enabled, |d| {
                d.track_focus(&fh)
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .focus_visible(move |s| s.border_color(p.primary))
                    .on_click(move |event, w, cx| {
                        if !matches!(event, ClickEvent::Keyboard(_)) {
                            click(w, cx)
                        }
                    })
                    .on_key_down(move |e, w, cx| {
                        if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            enter(w, cx);
                            cx.stop_propagation()
                        }
                    })
            })
            .when(!enabled, |d| d.opacity(0.5))
            .into_any_element()
    };
    let back = btn("back", l(locale, "返回", "Back").into(), !m.saving, None, w, cx);
    let row = || div().flex().flex_wrap().items_center().gap(px(10.));
    let info = |s: String| div().my(px(7.)).text_color(muted).child(s);
    let field =
        |id: &'static str, value: &str, place: &str, label: bool, w: &mut Window, cx: &mut App| {
            let fh = w
                .use_keyed_state(format!("{id}-fh"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            stops.borrow_mut().push(fh.clone());
            let bus = a.clone();
            let input = BohrInput::new(id, value.to_owned());
            let input = if label { input.max_length(100) } else { input };
            input
                .placeholder(place.to_owned())
                .track_focus(fh)
                .font_size(14.)
                .w(px(if m.from_release {
                    174.67
                } else if embedded {
                    207.33
                } else {
                    199.33
                }))
                .h(px(control_h))
                .disabled(m.saving)
                .on_change(move |v, _, _| {
                    bus.dispatch(&DialogsAction::Versions(if label {
                        Intent::Label(v)
                    } else {
                        Intent::Query(v)
                    }))
                })
        };
    let idle = !m.saving && !m.loading && !m.playing;
    let scope_label = if m.scope == Scope::Albums {
        l(locale, "专辑版本", "Album versions")
    } else {
        l(locale, "歌曲版本", "Track versions")
    };
    let menu_open = m.scope_open;
    let menu_enabled = !m.saving;
    let trigger_rect =
        w.use_keyed_state("versions-scope-bounds", cx, |_, _| None::<Bounds<Pixels>>);
    let rect = trigger_rect.clone();
    let keys = a.clone();
    let fh = |id: &str, w: &mut Window, cx: &mut App| {
        w.use_keyed_state(format!("versions-{id}-focus"), cx, |_, cx| {
            cx.focus_handle()
        })
        .read(cx)
        .clone()
    };
    let trigger = fh("scope", w, cx);
    let tracks = fh("scope-tracks", w, cx);
    let albums = fh("scope-albums", w, cx);
    let mut scope = div()
        .on_children_prepainted(move |bounds, _, cx| {
            rect.update(cx, |v, _| *v = bounds.first().copied())
        })
        .id("versions-scope-wrapper")
        .relative()
        .on_key_down(move |e, w, cx| {
            if !menu_enabled {
                return;
            }
            match e.keystroke.key.as_str() {
                "escape" if menu_open => {
                    keys.dispatch(&DialogsAction::Versions(Intent::ScopeMenu(false)));
                    trigger.focus(w, cx);
                }
                "up" | "down" => {
                    if !menu_open {
                        keys.dispatch(&DialogsAction::Versions(Intent::ScopeMenu(true)));
                    }
                    let next = if tracks.is_focused(w) {
                        &albums
                    } else if albums.is_focused(w) || e.keystroke.key == "down" {
                        &tracks
                    } else {
                        &albums
                    };
                    next.focus(w, cx);
                }
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation()
        })
        .child(btn(
            "scope",
            format!("{scope_label}  ⌄"),
            !m.saving,
            Some(Intent::ScopeMenu(!m.scope_open)),
            w,
            cx,
        ));
    if m.scope_open {
        let outside = a.clone();
        scope = scope.child(
            deferred(
                div()
                    .absolute()
                    .top(px(control_h))
                    .left_0()
                    .w(px(106.))
                    .flex()
                    .flex_col()
                    .bg(p.card_bg)
                    .occlude()
                    .on_mouse_down_out(move |e, _, cx| {
                        if trigger_rect
                            .read(cx)
                            .is_none_or(|b| !b.contains(&e.position))
                        {
                            outside.dispatch(&DialogsAction::Versions(Intent::ScopeMenu(false)));
                        }
                    })
                    .border_1()
                    .border_color(line)
                    .child(btn(
                        "scope-tracks",
                        l(locale, "歌曲版本", "Track versions").into(),
                        true,
                        Some(Intent::Scope(Scope::Tracks)),
                        w,
                        cx,
                    ))
                    .child(btn(
                        "scope-albums",
                        l(locale, "专辑版本", "Album versions").into(),
                        true,
                        Some(Intent::Scope(Scope::Albums)),
                        w,
                        cx,
                    )),
            )
            .with_priority(3),
        )
    }
    let mut tools = row()
        .mb(px(12.))
        .child(row().gap(px(4.)).child(l(locale, "范围", "Scope")).child(scope))
        .child(row().gap(px(4.)).child(l(locale, "搜索", "Search")).child(field(
            "versions-query",
            &m.query,
            l(
                locale,
                "歌曲、专辑、来源或版本标签",
                "Track, album, source, or version label",
            ),
            false,
            w,
            cx,
        )))
        .child(
            row()
                .gap(px(4.))
                .child(l(locale, "版本标签", "Version label"))
                .child(field(
                    "versions-label",
                    &m.label,
                    l(
                        locale,
                        "例如：录音室版、现场版、2024 重制版",
                        "e.g., Studio, Live, 2024 Remaster",
                    ),
                    true,
                    w,
                    cx,
                )),
        )
        .child(btn(
            "clear",
            l(locale, "清空选择", "Clear selection").into(),
            !m.saving,
            Some(Intent::Clear),
            w,
            cx,
        ))
        .child(match locale {
            UiLocale::ZhCn => format!("{} 项已选", m.selected.len()),
            UiLocale::EnUs => format!("{} selected", m.selected.len()),
        });
    if m.related {
        tools = tools.child(btn(
            "all",
            l(locale, "显示全部来源", "Show all sources").into(),
            idle,
            Some(Intent::Related(None)),
            w,
            cx,
        ))
    }
    let mut ops = row().mb(px(12.));
    for (i, (op, _)) in OPS.iter().enumerate() {
        ops = ops.child(btn(
            &format!("op-{i}"),
            op_label(*op, locale).to_string(),
            idle && !m.stale && !m.selected.is_empty(),
            Some(Intent::Prepare(*op)),
            w,
            cx,
        ))
    }
    ops = ops.child(btn(
        "play",
        if m.playing {
            l(locale, "取消准备", "Cancel")
        } else {
            l(locale, "播放偏好版本", "Play preferred version")
        }
        .into(),
        m.playing || idle && !m.stale && m.selected.len() == 1,
        Some(if m.playing {
            Intent::CancelPlay
        } else {
            Intent::Play
        }),
        w,
        cx,
    ));
    let mut pane = div()
        .id("versions-scroll")
        .overflow_y_scroll()
        .occlude()
        .when(!embedded, |d| {
            d.w(px((w.viewport_size().width.as_f32() - 32.).clamp(1., 1000.)))
                .max_h(px((w.viewport_size().height.as_f32() - 48.).max(90.)))
        })
        .when(embedded, |d| {
            d.w_full().max_h(px((w.viewport_size().height.as_f32()
                - if m.embedded == Some(EmbeddedHost::LibraryInbox) {
                    200.
                } else {
                    58.
                })
            .max(90.)))
        })
        .p(px(20.))
        .text_size(px(14.))
        .line_height(px(if m.from_release { 17.33 } else { 23.1 }))
        .text_color(ink)
        .when(!embedded, |d| d.rounded(px(12.)).border_1())
        .border_color(line)
        .bg(p.card_bg)
        .child(
            row()
                .mb(px(12.))
                .justify_between()
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .child(l(locale, "歌曲与专辑版本", "Track & Album Versions")),
                )
                .child(back),
        )
        .child(info(
            l(
                locale,
                "同录音的多个来源可归入同一版本；现场、重制等不同版本保持独立。关联不会合并文件。",
                "Multiple sources of the same recording can be grouped into one version; live, remaster, and distinct versions stay separate. Linking never merges files.",
            )
            .into(),
        ))
        .child(tools)
        .child(ops);
    if !m.error.is_empty() {
        pane = pane.child(
            row()
                .child(div().text_color(p.warning).child(m.error.clone()))
                .child(btn(
                    "refresh",
                    l(locale, "重新读取", "Reload").into(),
                    !m.saving,
                    Some(Intent::Read),
                    w,
                    cx,
                )),
        )
    }
    if m.loading {
        pane = pane.child(info(
            l(locale, "正在读取数据库分页...", "Loading database page...").into(),
        ))
    } else if !m.notice.is_empty() {
        pane = pane.child(info(m.notice.clone()))
    }
    if !m.preview.is_empty() {
        let mut pr = div()
            .id("versions-preview-scroll")
            .max_h(px(300.))
            .overflow_y_scroll()
            .border_1()
            .border_color(line)
            .p(px(12.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(match locale {
                        UiLocale::ZhCn => format!("{} · 影响 {} 个来源", m.preview, m.changes_total),
                        UiLocale::EnUs => format!(
                            "{} · affects {} {}",
                            m.preview,
                            m.changes_total,
                            if m.changes_total == 1 {
                                "source"
                            } else {
                                "sources"
                            }
                        ),
                    }),
            );
        for (name, from, to) in &m.changes {
            pr = pr.child(
                div()
                    .py(px(10.))
                    .border_b_1()
                    .border_color(line)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                    .child(info(format!("{from} → {to}"))),
            )
        }
        pane = pane.child(
            pr.child(
                row()
                    .gap_0()
                    .child(btn(
                        "preview-prev",
                        l(locale, "上一页预览", "Previous preview").into(),
                        !m.saving && m.changes_page > 0,
                        Some(Intent::PreviewPage(m.changes_page.saturating_sub(1))),
                        w,
                        cx,
                    ))
                    .child(btn(
                        "preview-next",
                        l(locale, "下一页预览", "Next preview").into(),
                        !m.saving && (m.changes_page + 1) * 50 < m.changes_total,
                        Some(Intent::PreviewPage(m.changes_page + 1)),
                        w,
                        cx,
                    ))
                    .child(btn(
                        "confirm",
                        l(locale, "确认保存关系", "Confirm & save links").into(),
                        idle && !m.stale,
                        Some(Intent::Confirm),
                        w,
                        cx,
                    ))
                    .child(btn(
                        "cancel-preview",
                        l(locale, "取消预览", "Cancel preview").into(),
                        !m.saving,
                        Some(Intent::CancelPreview),
                        w,
                        cx,
                    )),
            ),
        );
    }
    let mut list = div()
        .id("versions-list")
        .max_h(px(360.))
        .overflow_y_scroll()
        .mt(px(14.))
        .mb(px(if embedded { 0. } else { 14. }));
    for (i, r) in m.rows.iter().enumerate() {
        let sel = m.selected.contains(&r.key);
        let bus = a.clone();
        let k = r.key.clone();
        let k2 = k.clone();
        let bus2 = bus.clone();
        let audit = format!("versions-check-{i}");
        let fh = w
            .use_keyed_state(format!("versions-check-{i}-fh"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        if idle {
            stops.borrow_mut().push(fh.clone())
        }
        let header = div()
            .on_children_prepainted(move |b, _, cx| {
                twilight_ui::audit::record(audit.clone(), b, cx)
            })
            .id(SharedString::from(format!("versions-check-{i}")))
            .flex()
            .items_center()
            .gap(px(8.))
            .when(idle, |d| {
                d.track_focus(&fh)
                    .tab_stop(true)
                    .cursor_pointer()
                    .on_click(move |event, _, _| {
                        if !matches!(event, ClickEvent::Keyboard(_)) {
                            bus.dispatch(&DialogsAction::Versions(Intent::Toggle(k.clone())))
                        }
                    })
                    .on_key_down(move |e, _, cx| {
                        if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                            bus2.dispatch(&DialogsAction::Versions(Intent::Toggle(k2.clone())));
                            cx.stop_propagation()
                        }
                    })
            })
            .child(
                div()
                    .size(px(15.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if sel { p.primary } else { line })
                    .bg(if sel { p.primary } else { fill })
                    .text_size(px(12.))
                    .child(if sel { "✓" } else { "" }),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(r.title.clone()),
            )
            .child(format!("· {}", r.artist));
        list = list.child(
            div()
                .py(px(10.))
                .border_b_1()
                .border_color(line)
                .child(header)
                .child(info(if r.count == 0 {
                    match locale {
                        UiLocale::ZhCn => format!("{} · 未载入，人工关系保留", r.provider),
                        UiLocale::EnUs => format!(
                            "{} · Not loaded, manual links preserved",
                            r.provider
                        ),
                    }
                } else {
                    match locale {
                        UiLocale::ZhCn => format!("{} · {} 首，按需读取曲目", r.provider, r.count),
                        UiLocale::EnUs => format!(
                            "{} · {} {}, tracks loaded on demand",
                            r.provider,
                            r.count,
                            if r.count == 1 { "track" } else { "tracks" }
                        ),
                    }
                }))
                .child(info(r.description.clone()))
                .child(
                    row()
                        .gap_0()
                        .child(btn(
                            &format!("related-{i}"),
                            l(locale, "查看关联版本", "View linked versions").into(),
                            idle,
                            Some(Intent::Related(Some(r.key.clone()))),
                            w,
                            cx,
                        ))
                        .child(btn(
                            &format!("detail-{i}"),
                            l(locale, "查看来源与曲序", "View sources & tracklist").into(),
                            idle,
                            Some(Intent::Details(Some(r.key.clone()), 0)),
                            w,
                            cx,
                        )),
                ),
        );
    }
    pane = pane.child(list);
    if !m.loading && m.total == 0 {
        pane = pane.child(info(
            l(
                locale,
                "没有匹配的来源。可在歌曲信息中打开此面板，或先加载对应歌单/搜索结果。",
                "No matching sources. Open this panel from Track Info or load the playlist/search results first.",
            )
            .into(),
        ))
    }
    pane = pane.child(
        row()
            .justify_between()
            .mb(px(12.))
            .child(btn(
                "prev",
                l(locale, "上一页", "Previous").into(),
                idle && m.page > 0,
                Some(Intent::Page(m.page.saturating_sub(1))),
                w,
                cx,
            ))
            .child(match locale {
                UiLocale::ZhCn => format!(
                    "{} / {} 页 · {} 个来源",
                    m.page + 1,
                    m.total.div_ceil(50).max(1),
                    m.total
                ),
                UiLocale::EnUs => format!(
                    "Page {} / {} · {} {}",
                    m.page + 1,
                    m.total.div_ceil(50).max(1),
                    m.total,
                    if m.total == 1 { "source" } else { "sources" }
                ),
            })
            .child(btn(
                "next",
                l(locale, "下一页", "Next").into(),
                idle && (m.page + 1) * 50 < m.total,
                Some(Intent::Page(m.page + 1)),
                w,
                cx,
            )),
    );
    if let Some(r) = &m.detail {
        pane = pane.child(
            div()
                .font_weight(FontWeight::BOLD)
                .child(match locale {
                    UiLocale::ZhCn => format!("{} · 原始曲序", r.title),
                    UiLocale::EnUs => format!("{} · Original tracklist", r.title),
                }),
        );
        if m.detail_total == 0 {
            pane = pane.child(info(match locale {
                UiLocale::ZhCn => format!("来源未载入：{}", r.key),
                UiLocale::EnUs => format!("Source not loaded: {}", r.key),
            }))
        }
        for (i, t) in m.details.iter().enumerate() {
            pane = pane.child(
                div()
                    .pl(px(20.))
                    .child(format!(
                        "{}.  {}-{} · {} · {}s · {}",
                        i + 1,
                        t.disc.unwrap_or(1),
                        t.number.map_or_else(|| "—".into(), |n| n.to_string()),
                        t.title,
                        t.duration,
                        if t.format.is_empty() {
                            l(locale, "格式待解析", "Format pending")
                        } else {
                            &t.format
                        }
                    ))
                    .child(info(format!("{} · {}", t.source, t.id))),
            )
        }
        pane = pane.child(
            row()
                .gap_0()
                .child(btn(
                    "detail-prev",
                    l(locale, "上一页曲目", "Previous tracks").into(),
                    idle && m.detail_page > 0,
                    Some(Intent::Details(
                        Some(r.key.clone()),
                        m.detail_page.saturating_sub(1),
                    )),
                    w,
                    cx,
                ))
                .child(btn(
                    "detail-next",
                    l(locale, "下一页曲目", "Next tracks").into(),
                    idle && (m.detail_page + 1) * 50 < m.detail_total,
                    Some(Intent::Details(Some(r.key.clone()), m.detail_page + 1)),
                    w,
                    cx,
                ))
                .child(btn(
                    "detail-close",
                    l(locale, "收起曲序", "Hide tracklist").into(),
                    idle,
                    Some(Intent::Details(None, 0)),
                    w,
                    cx,
                )),
        )
    }
    let bus = a.clone();
    let saving = m.saving;
    let host = m.embedded;
    // Saving removes the focused confirmation button. Keep Escape and Tab attached
    // to this live modal tree when a conditional control disappears.
    if !scope_focus.contains_focused(w, cx) {
        if saving {
            scope_focus.focus(w, cx);
        } else {
            close.focus(w, cx);
        }
    }
    div()
        .id("versions-overlay")
        .track_focus(&scope_focus)
        .when(!embedded, |d| {
            d.absolute().inset_0().bg(p.neutral_900.opacity(0.35))
        })
        .when(embedded, |d| d.relative().w_full())
        .occlude()
        .on_key_down(move |e, w, cx| match e.keystroke.key.as_str() {
            "escape" if !saving => {
                // Electron's global Back ignores text fields. A focused field therefore
                // gets the native dialog's cancel action instead of navigating the page.
                let editing = twilight_ui::settings_text_input::is_editing(w, cx);
                if let Some(f) = &restore {
                    f.focus(w, cx)
                }
                bus.dispatch(&match host {
                    Some(EmbeddedHost::TrackInfo) if !editing && !e.is_held =>
                        DialogsAction::Versions(Intent::TrackInfoBackKey),
                    Some(EmbeddedHost::LibraryInbox) => DialogsAction::Versions(Intent::CloseParent),
                    _ => DialogsAction::DismissModal,
                });
                cx.stop_propagation()
            }
            "tab" => {
                let v = stops.borrow();
                if !v.is_empty() {
                    let i = w.focused(cx).and_then(|f| v.iter().position(|s| *s == f));
                    let n = if e.keystroke.modifiers.shift {
                        i.unwrap_or(0).wrapping_add(v.len() - 1) % v.len()
                    } else {
                        i.map_or(0, |i| (i + 1) % v.len())
                    };
                    v[n].focus(w, cx)
                }
                w.prevent_default();
                cx.stop_propagation()
            }
            _ => {}
        })
        .child(pane)
        .into_any_element()
}
