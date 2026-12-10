//! MediaPartRows uses the detail stage's scoped CSS and native controls.
use super::{
    css,
    detail::{column, icon, row, surface, text},
};
use gpui::{prelude::*, *};
use std::rc::Rc;

pub(crate) type PageChange = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct Group {
    pub id: String,
    pub title: String,
    pub count: usize,
    pub expanded: bool,
    pub playing: bool,
    pub cover: Option<String>,
    pub artist: String,
    pub dark: bool,
    pub refocus: Option<u64>,
    pub toggle: css::Click,
}
impl RenderOnce for Group {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = format!("stream-part-group-{}", self.id);
        if let Some(revision) = self.refocus {
            let applied = w.use_keyed_state(format!("{id}-focus-revision"), cx, |_, _| 0_u64);
            if *applied.read(cx) != revision {
                applied.update(cx, |value, _| *value = revision);
                let focus = w.use_keyed_state(format!("streaming-focus-{id}"), cx, |_, cx| {
                    cx.focus_handle()
                });
                focus.read(cx).clone().focus(w, cx);
            }
        }
        let mut meta = row()
            .child(text("span", &["part-count"], format!("{} P", self.count)))
            .child(text(
                "span",
                &["part-toggle-label"],
                if self.expanded {
                    "收起分P"
                } else {
                    "展开分P"
                },
            ))
            .child(icon(
                if self.expanded {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
                &["part-chevron"],
            ));
        if self.playing {
            meta = meta.child(text("span", &["part-now-playing"], "正在播放"));
        }
        let disclosure = css::control(
            column()
                .id(SharedString::from(id))
                .role(Role::Button)
                .aria_expanded(self.expanded)
                .aria_label(format!(
                    "{} {} 的 {} 个分P",
                    if self.expanded { "收起" } else { "展开" },
                    self.title,
                    self.count
                ))
                .flex_1()
                .items_start()
                .child(text("span", &["part-video-title"], self.title))
                .child(surface(meta, "span", &["part-video-meta"])),
            css::semantic(css::DETAIL, "button", &["part-disclosure"])
                .attribute("data-part-group", &self.id)
                .attribute(
                    "aria-expanded",
                    if self.expanded { "true" } else { "false" },
                ),
            Some(self.toggle),
        );
        surface(
            row()
                .child(css::Cover {
                    component: css::DETAIL,
                    source: self.cover,
                    classes: vec!["part-video-cover"],
                    dark: self.dark,
                })
                .child(disclosure)
                .child(
                    text("span", &["part-video-artist"], self.artist)
                        .flex_basis(relative(0.2))
                        .flex_shrink(1.),
                ),
            "li",
            if self.expanded {
                &["part-video-row", "expanded"]
            } else {
                &["part-video-row"]
            },
        )
    }
}

fn button(
    id: String,
    label: &str,
    glyph: &str,
    disabled: bool,
    classes: &[&str],
    action: css::Click,
) -> AnyElement {
    let mut semantic = css::semantic(css::DETAIL, "button", classes);
    semantic.state.disabled = disabled;
    let mut element = row()
        .id(SharedString::from(id))
        .role(Role::Button)
        .aria_label(label.to_owned())
        .justify_center();
    if !classes.is_empty() {
        element = element.child("收起");
    }
    element = element.child(icon(glyph, &[]));
    css::control(element, semantic, Some(action)).into_any_element()
}

#[derive(IntoElement)]
pub(crate) struct Pager {
    pub id: String,
    pub title: String,
    pub page: usize,
    pub pages: usize,
    pub total: usize,
    pub filtered: bool,
    pub change: PageChange,
    pub collapse: css::Click,
}
impl RenderOnce for Pager {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut element = row().child(
            text(
                "span",
                &["part-range"],
                format!(
                    "{}–{} / {} P{}",
                    self.page * 20 + 1,
                    ((self.page + 1) * 20).min(self.total),
                    self.total,
                    if self.filtered { " 匹配" } else { "" }
                ),
            )
            .flex_1(),
        );
        if self.pages > 1 {
            let previous = self.change.clone();
            let next = self.change.clone();
            let page = self.page;
            let navigation = row()
                .child(button(
                    format!("stream-part-prev-{}", self.id),
                    "上一页分P",
                    "chevron-left",
                    page == 0,
                    &[],
                    Rc::new(move |_, w, cx| previous(page.saturating_sub(1), w, cx)),
                ))
                .child(Select {
                    id: self.id.clone(),
                    page,
                    pages: self.pages,
                    change: self.change,
                })
                .child(button(
                    format!("stream-part-next-{}", self.id),
                    "下一页分P",
                    "chevron-right",
                    page + 1 == self.pages,
                    &[],
                    Rc::new(move |_, w, cx| next(page + 1, w, cx)),
                ));
            element = element.child(css::node(
                navigation,
                css::semantic(css::DETAIL, "nav", &["part-pagination"])
                    .attribute("aria-label", &format!("{} 分P分页", self.title)),
            ));
        }
        element = element.child(button(
            format!("stream-part-collapse-{}", self.id),
            "收起",
            "chevron-up",
            false,
            &["part-collapse"],
            self.collapse,
        ));
        surface(element, "li", &["part-pager"])
    }
}

#[derive(IntoElement)]
struct Select {
    id: String,
    page: usize,
    pages: usize,
    change: PageChange,
}
impl RenderOnce for Select {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = format!("stream-part-page-{}", self.id);
        let open = w.use_keyed_state(format!("{id}-open"), cx, |_, _| false);
        let is_open = *open.read(cx);
        let toggle = open.clone();
        let close = open.clone();
        let change = self.change.clone();
        let page = self.page;
        let pages = self.pages;
        let select = css::control(
            row()
                .id(SharedString::from(id.clone()))
                .role(Role::ComboBox)
                .aria_label("选择分P页码")
                .aria_expanded(is_open)
                .gap(px(5.))
                .child(format!("{} / {}", page + 1, pages))
                .child(icon("chevron-down", &[]))
                .on_key_down(move |e, w, cx| {
                    let next = match e.keystroke.key.as_str() {
                        "up" => Some(page.saturating_sub(1)),
                        "down" => Some((page + 1).min(pages - 1)),
                        "home" => Some(0),
                        "end" => Some(pages - 1),
                        "escape" => {
                            close.update(cx, |v, _| *v = false);
                            None
                        }
                        _ => return,
                    };
                    if let Some(next) = next {
                        change(next, w, cx)
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    w.refresh();
                }),
            css::semantic(css::DETAIL, "select", &[]),
            Some(Rc::new(move |_, w, cx| {
                toggle.update(cx, |v, _| *v = !*v);
                w.refresh();
            })),
        );
        let mut root = div().relative().child(select);
        if is_open {
            let p = twilight_ui::ActiveThemeState::for_window(w, cx)
                .cloned()
                .unwrap_or_default()
                .palette;
            let close = open.clone();
            let mut options = column()
                .id(SharedString::from(format!("{id}-options")))
                .role(Role::ListBox)
                .absolute()
                .bottom(px(34.))
                .right_0()
                .max_h(px(240.))
                .overflow_y_scroll()
                .min_w(px(90.))
                .py(px(4.))
                .rounded(px(8.))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.card_border)
                .shadow_md()
                .occlude()
                .on_mouse_down_out(move |_, w, cx| {
                    close.update(cx, |v, _| *v = false);
                    w.refresh();
                });
            for page in 0..pages {
                let change = self.change.clone();
                let close = open.clone();
                let audit = format!("{id}-{page}");
                let mark = audit.clone();
                options = options.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(mark.clone(), b, cx)
                        })
                        .id(SharedString::from(audit.clone()))
                        .role(Role::ListBoxOption)
                        .focusable()
                        .tab_stop(true)
                        .px(px(10.))
                        .py(px(5.))
                        .text_color(p.fg)
                        .when(page == self.page, |d| d.bg(p.active_bg))
                        .hover(move |s| s.bg(p.hover_bg))
                        .cursor_pointer()
                        .child(format!("{} / {}", page + 1, pages))
                        .on_click(move |_, w, cx| {
                            close.update(cx, |v, _| *v = false);
                            change(page, w, cx);
                            w.refresh();
                        }),
                );
            }
            root = root.child(deferred(options).with_priority(12));
        }
        root
    }
}
