//! StreamingTrackToolbar uses the same native text service as other live editors.
use super::{
    css::{self, TOOLS},
    detail::{row, tool_button, toolbar},
};
use gpui::{prelude::*, *};
use std::rc::Rc;
use twilight_ui::settings_text_input::{InlineInputOptions, SettingsTextInput};

#[derive(Clone)]
pub(crate) enum Action {
    Query(String),
    Sort(&'static str),
    Direction,
    Refresh,
}
pub(crate) type Change = Rc<dyn Fn(Action, &mut Window, &mut App)>;
const SORTS: [(&str, &str); 5] = [
    ("default", "默认顺序"),
    ("title", "歌曲名称"),
    ("artist", "歌手"),
    ("album", "专辑"),
    ("duration", "时长"),
];
#[derive(IntoElement)]
pub(crate) struct Toolbar {
    pub id: String,
    pub query: String,
    pub sort: &'static str,
    pub descending: bool,
    pub count: usize,
    pub total: usize,
    pub refreshing: bool,
    pub on_change: Option<Change>,
}
impl RenderOnce for Toolbar {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut search = row();
        let mut focused = false;
        search = search.child(css::icon(TOOLS, "search", &[]));
        if let Some(change) = self.on_change.clone() {
            let key = format!("{}-query", self.id);
            let input = w.use_keyed_state(key.clone(), cx, move |w, cx| {
                SettingsTextInput::new(key, String::new(), w, cx)
            });
            let focus = input.read(cx).focus_handle();
            focused = focus.is_focused(w);
            let change = Rc::new(move |value: String, w: &mut Window, cx: &mut App| {
                change(Action::Query(value), w, cx)
            });
            input.update(cx, |input, _| {
                input.configure_inline(
                    &self.query,
                    InlineInputOptions {
                        placeholder: "在歌单中搜索".into(),
                        masked: false,
                        disabled: false,
                        font_size: 14.,
                    },
                    Some(change),
                    None,
                );
                input.set_max_length(None);
            });
            let mut semantic = css::semantic(TOOLS, "input", &[])
                .attribute("aria-label", "搜索当前歌单的歌曲、歌手或专辑");
            semantic.state.focus = focused;
            let font = input.clone();
            search = search.child(
                css::node(div().h(px(24.)).flex_1().min_w_0().child(input), semantic)
                    .resolve_style(move |e, s, _, cx| {
                        if let Some(s) = s {
                            font.update(cx, |input, _| input.set_inline_font_size(s.font_px));
                        }
                        e
                    }),
            );
        } else {
            search = search.child(css::text(TOOLS, "input", &[], "在歌单中搜索").flex_1());
        }
        if !self.query.is_empty() {
            let callback = self.on_change.clone().map(|change| {
                Rc::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                    change(Action::Query(String::new()), w, cx)
                }) as css::Click
            });
            search = search.child(tool_button(
                format!("{}-clear", self.id),
                "times",
                false,
                callback,
            ));
        }
        let mut semantic = css::semantic(TOOLS, "label", &["track-search"]);
        semantic.state.focus = focused;
        let search = css::node(search, semantic);
        let count = if self.count == self.total {
            format!("{} 首", self.count)
        } else {
            format!("{} / {} 首", self.count, self.total)
        };
        let change = self.on_change.clone();
        let direction = change.clone().map(|change| {
            Rc::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                change(Action::Direction, w, cx)
            }) as css::Click
        });
        let refresh = change.clone().map(|change| {
            Rc::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                change(Action::Refresh, w, cx)
            }) as css::Click
        });
        toolbar(
            row()
                .flex_wrap()
                .child(search)
                .child(css::text(TOOLS, "span", &["track-count"], count))
                .child(css::surface(
                    row()
                        .child(Sort {
                            id: format!("{}-sort", self.id),
                            value: self.sort,
                            on_change: change,
                        })
                        .child(tool_button(
                            format!("{}-direction", self.id),
                            if self.descending {
                                "sort-amount-down"
                            } else {
                                "sort-amount-up-alt"
                            },
                            self.sort == "default",
                            direction,
                        ))
                        .child(css::surface(div(), TOOLS, "span", &["tool-divider"]))
                        .child(tool_button(
                            format!("{}-refresh", self.id),
                            "refresh",
                            self.refreshing,
                            refresh,
                        )),
                    TOOLS,
                    "div",
                    &["track-tool-actions"],
                )),
        )
    }
}
#[derive(IntoElement)]
struct Sort {
    id: String,
    value: &'static str,
    on_change: Option<Change>,
}
impl RenderOnce for Sort {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = w.use_keyed_state(format!("{}-open", self.id), cx, |_, _| false);
        let is_open = *open.read(cx);
        let toggle = self.on_change.as_ref().map(|_| {
            let open = open.clone();
            Rc::new(move |_: &ClickEvent, w: &mut Window, cx: &mut App| {
                open.update(cx, |v, _| *v = !*v);
                w.refresh();
            }) as css::Click
        });
        let label = SORTS
            .iter()
            .find(|(key, _)| *key == self.value)
            .map(|(_, label)| *label)
            .unwrap_or("默认顺序");
        let keyboard = self.on_change.clone();
        let keyboard_open = open.clone();
        let index = SORTS
            .iter()
            .position(|(key, _)| *key == self.value)
            .unwrap_or(0);
        let select = css::control(
            row()
                .id(SharedString::from(self.id.clone()))
                .role(Role::ComboBox)
                .aria_label("歌单排序方式")
                .aria_expanded(is_open)
                .gap(px(6.))
                .child(label)
                .child(css::icon(TOOLS, "chevron-down", &[]))
                .on_key_down(move |e, w, cx| {
                    let Some(change) = &keyboard else { return };
                    let next = match e.keystroke.key.as_str() {
                        "up" => Some(index.saturating_sub(1)),
                        "down" => Some((index + 1).min(SORTS.len() - 1)),
                        "home" => Some(0),
                        "end" => Some(SORTS.len() - 1),
                        "escape" if is_open => {
                            keyboard_open.update(cx, |v, _| *v = false);
                            None
                        }
                        _ => return,
                    };
                    if let Some(i) = next {
                        change(Action::Sort(SORTS[i].0), w, cx);
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    w.refresh();
                }),
            css::semantic(TOOLS, "select", &[]),
            toggle,
        );
        let mut root = div().relative().child(select);
        if is_open && let Some(change) = self.on_change {
            let theme = twilight_ui::ActiveThemeState::for_window(w, cx)
                .cloned()
                .unwrap_or_default();
            let p = theme.palette;
            let close = open.clone();
            let mut options = div()
                .id(SharedString::from(format!("{}-options", self.id)))
                .role(Role::ListBox)
                .absolute()
                .top(px(36.))
                .right_0()
                .min_w(px(138.))
                .flex()
                .flex_col()
                .py(px(4.))
                .bg(p.card_bg)
                .border_1()
                .border_color(p.card_border)
                .rounded(px(8.))
                .shadow_md()
                .occlude()
                .on_mouse_down_out(move |_, w, cx| {
                    close.update(cx, |v, _| *v = false);
                    w.refresh();
                });
            for (key, label) in SORTS {
                let change = change.clone();
                let open = open.clone();
                let audit = format!("{}-{key}", self.id);
                options = options.child(
                    div()
                        .on_children_prepainted(move |b, _, cx| {
                            twilight_ui::audit::record(audit.clone(), b, cx)
                        })
                        .id(SharedString::from(format!("{}-{key}", self.id)))
                        .role(Role::ListBoxOption)
                        .focusable()
                        .tab_stop(true)
                        .px(px(12.))
                        .py(px(5.))
                        .text_color(p.fg)
                        .when(key == self.value, |d| d.bg(p.active_bg))
                        .hover(move |d| d.bg(p.hover_bg))
                        .cursor_pointer()
                        .child(label)
                        .on_click(move |_, w, cx| {
                            open.update(cx, |v, _| *v = false);
                            change(Action::Sort(key), w, cx);
                            w.refresh();
                        }),
                );
            }
            root = root.child(deferred(options).with_priority(12));
        }
        root
    }
}
