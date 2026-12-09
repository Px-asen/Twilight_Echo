//! StreamingDetailStage parts shared with the provider's virtual list and preview.
use super::css::{self, DETAIL, TOOLS};
use gpui::{prelude::*, *};
use twilight_ui::native_style_scope::NativeStyleScope;

pub(crate) fn row() -> Div {
    div().flex().items_center().min_w_0()
}
pub(crate) fn column() -> Div {
    div().flex().flex_col().min_w_0()
}
pub(crate) fn surface<E: Element + Styled>(
    element: E,
    tag: &str,
    classes: &[&str],
) -> NativeStyleScope<E> {
    css::surface(element, DETAIL, tag, classes)
}
pub(crate) fn text(
    tag: &str,
    classes: &[&str],
    value: impl Into<SharedString>,
) -> NativeStyleScope<Div> {
    css::text(DETAIL, tag, classes, value)
}
pub(crate) fn icon(name: &str, classes: &[&str]) -> NativeStyleScope<Div> {
    css::icon(DETAIL, name, classes)
}
pub(crate) fn root(element: Div, kind: &str) -> NativeStyleScope<Div> {
    css::node(
        element,
        css::semantic(DETAIL, "section", &["detail-stage"]).attribute("data-kind", kind),
    )
}
/// The source body's bottom padding belongs after the last virtual item,
/// outside the bordered list. It lets the pager and tail clear the player.
#[derive(IntoElement)]
pub(crate) struct BottomSpace;
impl RenderOnce for BottomSpace {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let padding = twilight_ui::native_style_scope::current(w, cx)
            .and_then(|context| context.ancestor_style("streaming-content-body"))
            .and_then(|style| style.properties.get("padding-bottom")
                .and_then(|value| css::length(value, &style, w)));
        let space = div().w_full().flex_shrink_0();
        match padding {
            Some(Length::Definite(value)) => space.pb(value),
            _ => space.pb(px(126.)),
        }
    }
}
pub(crate) fn button(
    id: impl Into<SharedString>,
    classes: &[&str],
    label: &str,
    glyph: &str,
    disabled: bool,
    action: Option<css::Click>,
) -> AnyElement {
    let id: SharedString = id.into();
    let mut node = css::semantic(DETAIL, "button", classes);
    node.state.disabled = disabled;
    let mut element = row()
        .id(id)
        .role(Role::Button)
        .aria_label(label.to_owned())
        .justify_center()
        .cursor_pointer();
    if !glyph.is_empty() {
        element = element.child(icon(
            glyph,
            if glyph == "play" {
                &["playback-icon"]
            } else {
                &[]
            },
        ));
    }
    if !label.is_empty() {
        element = element.child(text("span", &[], label.to_owned()));
    }
    css::control(element, node, action).into_any_element()
}

#[derive(IntoElement)]
pub(crate) struct Hero {
    pub kind: String,
    pub title: String,
    pub explicit: bool,
    pub count_label: String,
    pub count: usize,
    pub duration: f64,
    pub description: String,
    pub intro: String,
    pub cover: Option<String>,
    pub glyph: String,
    pub dark: bool,
    pub viewport: f32,
    pub actions: Vec<AnyElement>,
}
impl RenderOnce for Hero {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let kind = match self.kind.as_str() {
            "liked" => "收藏",
            "playlist" => "歌单",
            "album" => "专辑",
            "rec" => "推荐",
            "artist" => "艺人",
            "recent" => "最近",
            "ranking" => "排行",
            "user_list" => "社交",
            "user_playlists" => "歌单集",
            _ => "列表",
        };
        let size = if self.viewport <= 640. {
            120.
        } else if self.viewport <= 920. {
            132.
        } else {
            168.
        };
        let cover = if self.cover.is_some() {
            css::Cover {
                component: DETAIL,
                source: self.cover,
                classes: vec!["stage-cover"],
                dark: self.dark,
            }
            .into_any_element()
        } else {
            surface(
                row()
                    .size(px(size))
                    .justify_center()
                    .child(icon(&self.glyph, &[])),
                "div",
                &["stage-cover", "stage-cover-fallback"],
            )
            .into_any_element()
        };
        let frame = surface(
            div()
                .relative()
                .flex_shrink_0()
                .size(px(size))
                .child(cover)
                .child(surface(div().absolute(), "span", &["stage-cover-ring"])),
            "div",
            &["stage-cover-frame"],
        );
        let mut kicker = row()
            .child(surface(
                div().flex_shrink_0(),
                "span",
                &["stage-kicker-mark"],
            ))
            .child(text("span", &["stage-kicker-text"], kind));
        if !self.count_label.is_empty() {
            kicker = kicker.child(text(
                "span",
                &["stage-kicker-meta"],
                format!("·   {}", self.count_label),
            ));
        }
        let mut title_row = row()
            .items_baseline()
            .child(text("h2", &["stage-title"], self.title));
        if self.kind == "album" && self.explicit {
            title_row = title_row.child(twilight_ui::ExplicitBadge::new());
        }
        let mut copy = column()
            .flex_1()
            .child(surface(kicker, "div", &["stage-kicker"]))
            .child(surface(title_row, "div", &["stage-title-row"]));
        if !self.description.is_empty() {
            copy = copy.child(text("p", &["stage-desc"], self.description));
        }
        if !self.intro.is_empty() {
            copy = copy.child(text("p", &["stage-intro"], self.intro).line_clamp(2));
        }
        let mut chips = row().flex_wrap();
        if self.duration > 0. {
            let minutes = (self.duration / 60.).floor() as u64;
            chips = chips.child(text(
                "span",
                &["stage-chip"],
                if minutes >= 60 {
                    format!("约 {} 小时 {} 分", minutes / 60, minutes % 60)
                } else {
                    format!("约 {minutes} 分钟")
                },
            ));
        }
        if self.count > 0 {
            chips = chips.child(text(
                "span",
                &["stage-chip", "muted"],
                format!("{} 首在列", self.count),
            ));
        }
        copy = copy
            .child(surface(chips, "div", &["stage-meta-row"]))
            .child(surface(
                row().flex_wrap().children(self.actions),
                "div",
                &["stage-actions"],
            ));
        surface(
            if self.viewport <= 640. {
                column()
                    .child(frame)
                    .child(surface(copy, "div", &["stage-copy"]))
            } else {
                row()
                    .items_start()
                    .child(frame)
                    .child(surface(copy, "div", &["stage-copy"]))
            },
            "header",
            &["stage-hero"],
        )
    }
}

pub(crate) fn index_width(viewport: f32) -> f32 {
    if viewport <= 640. {
        44.
    } else if viewport <= 920. {
        48.
    } else {
        56.
    }
}
pub(crate) fn time_width(viewport: f32) -> f32 {
    if viewport <= 640. {
        56.
    } else if viewport <= 920. {
        64.
    } else {
        72.
    }
}
pub(crate) fn like_width(viewport: f32) -> f32 {
    if viewport <= 640. {
        36.
    } else if viewport <= 920. {
        40.
    } else {
        44.
    }
}
pub(crate) fn heading(viewport: f32, no_like: bool) -> AnyElement {
    // The source's .no-like selector in the 920px rule wins over the less
    // specific 640px rule for ordinary rows. Part rows have their own override.
    let (index, time) = if no_like && viewport <= 920. {
        (48., 64.)
    } else {
        (index_width(viewport), time_width(viewport))
    };
    let mut element = row()
        .min_h(px(40.))
        .child(
            text("span", &["col-index"], "#")
                .w(px(index))
                .flex_shrink_0(),
        )
        .child(
            text("span", &["col-title"], "曲目")
                .flex_basis(px(0.))
                .flex_grow(if no_like { 1.8 } else { 1.6 }),
        );
    if !no_like {
        element = element.child(surface(
            div().w(px(like_width(viewport))).flex_shrink_0(),
            "span",
            &["col-like"],
        ));
    }
    if viewport > 920. {
        element = element.child(
            text("span", &["col-album"], "专辑")
                .flex_basis(px(0.))
                .flex_grow(1.),
        );
    }
    element = element.child(
        text("span", &["col-time"], "时长")
            .w(px(time))
            .flex_shrink_0(),
    );
    surface(element, "div", &["stage-list-head"]).into_any_element()
}
/// A virtual item paints only its slice of the single CSS list surface.
pub(crate) fn list_strip(child: AnyElement, no_like: bool, last: bool) -> NativeStyleScope<Div> {
    let classes = if no_like {
        vec!["stage-list", "no-like"]
    } else {
        vec!["stage-list"]
    };
    surface(div().w_full().child(child), "div", &classes).resolve_style(move |mut element, _, _, _| {
        // The header owns the shadow; intermediate strips join edge to edge.
        element.style().box_shadow = None;
        let element = element.rounded_t(px(0.)).border_t_0();
        if last {
            element
        } else {
            element.rounded_b(px(0.)).border_b_0()
        }
    })
}
pub(crate) fn rows_context(child: AnyElement) -> NativeStyleScope<Div> {
    css::node(
        div().child(child),
        css::semantic(DETAIL, "ul", &["stage-rows"]),
    )
    .paint_self(false)
}
pub(crate) fn empty(query: bool, kind: &str) -> AnyElement {
    let value = if query {
        "没有匹配的歌曲，试试其他关键词"
    } else {
        match kind {
            "recent" => "还没有播放记录",
            "ranking" => "还没有听歌排行",
            "liked" => "收藏夹还是空的",
            "rec" => "暂时没有推荐曲目",
            _ => "这里还没有可播放的曲目",
        }
    };
    surface(
        column()
            .items_center()
            .justify_center()
            .child(icon("wave-pulse", &[]))
            .child(text("p", &[], value)),
        "div",
        &["stage-empty"],
    )
    .into_any_element()
}
pub(crate) fn skeleton(viewport: f32, no_like: bool) -> AnyElement {
    let mut list = column().child(heading(viewport, no_like));
    for _ in 0..8 {
        let mut r = row()
            .child(surface(
                div()
                    .w(px(index_width(viewport)))
                    .child(surface(div(), "span", &["sk", "sk-num"])),
                "div",
                &["col-index"],
            ))
            .child(surface(
                row()
                    .flex_basis(px(0.))
                    .flex_grow(if no_like { 1.8 } else { 1.6 })
                    .child(surface(div().flex_shrink_0(), "span", &["sk", "sk-cover"]))
                    .child(surface(
                        column()
                            .flex_1()
                            .child(surface(div(), "span", &["sk", "sk-line", "wide"]))
                            .child(surface(div(), "span", &["sk", "sk-line", "narrow"])),
                        "span",
                        &["sk-copy"],
                    )),
                "div",
                &["col-title"],
            ));
        if !no_like {
            r = r.child(surface(
                div().w(px(like_width(viewport))),
                "div",
                &["col-like"],
            ));
        }
        if viewport > 920. {
            r = r.child(surface(
                div().flex_basis(px(0.)).flex_grow(1.).child(surface(
                    div(),
                    "span",
                    &["sk", "sk-line", "mid"],
                )),
                "div",
                &["col-album"],
            ));
        }
        r = r.child(surface(
            div().w(px(time_width(viewport))).child(surface(
                div(),
                "span",
                &["sk", "sk-line", "short"],
            )),
            "div",
            &["col-time"],
        ));
        list = list.child(surface(r, "div", &["stage-row", "skeleton-row"]));
    }
    surface(
        list,
        "div",
        if no_like {
            &["stage-list", "stage-list-skeleton", "no-like"]
        } else {
            &["stage-list", "stage-list-skeleton"]
        },
    )
    .into_any_element()
}

pub(crate) fn toolbar(child: Div) -> NativeStyleScope<Div> {
    css::node(
        child,
        css::semantic(TOOLS, "div", &["track-tools"])
            .attribute(DETAIL, "")
            .attribute("role", "region")
            .attribute("aria-label", "歌单检索与排序"),
    )
}
pub(crate) fn tool_button(
    id: impl Into<SharedString>,
    glyph: &str,
    disabled: bool,
    action: Option<css::Click>,
) -> AnyElement {
    let id: SharedString = id.into();
    let mut node = css::semantic(TOOLS, "button", &[]);
    node.state.disabled = disabled;
    css::control(
        row()
            .id(id)
            .role(Role::Button)
            .justify_center()
            .child(css::icon(TOOLS, glyph, &[])),
        node,
        action,
    )
    .into_any_element()
}

#[derive(IntoElement)]
pub(crate) struct TrackRow {
    pub element: Stateful<Div>,
    pub focus: Option<FocusHandle>,
    pub index: usize,
    pub id: String,
    pub title: String,
    pub artists: Vec<(String, Option<css::Click>)>,
    pub album: String,
    pub duration: f64,
    pub cover: Option<String>,
    pub current: bool,
    pub selected: bool,
    pub part: Option<usize>,
    pub previous_is_part: bool,
    pub viewport: f32,
    pub dark: bool,
    pub no_like: bool,
    pub inert: bool,
    pub animate: bool,
    pub play: Option<css::Click>,
    pub open_title: Option<css::Click>,
    pub open_album: Option<css::Click>,
    pub heart: Option<AnyElement>,
}
impl RenderOnce for TrackRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (index, time) = if self.part.is_some() {
            if self.viewport <= 640. {
                (44., 56.)
            } else {
                (56., 72.)
            }
        } else if self.no_like && self.viewport <= 920. {
            (48., 64.)
        } else {
            (index_width(self.viewport), time_width(self.viewport))
        };
        let mut classes = vec!["stage-row"];
        if self.current {
            classes.push("playing")
        }
        if self.selected {
            classes.push("selected")
        }
        if self.part.is_some() {
            classes.push("part-track")
        }
        let mut semantic = css::semantic(DETAIL, "li", &classes)
            .attribute("data-te-interactive", "")
            .attribute("data-te-track-id", &self.id);
        semantic.attributes.insert("role".into(), "listitem".into());
        let mut play_classes = vec!["row-play-btn"];
        if self.current {
            play_classes.push("playing")
        }
        let mut play = row()
            .id(SharedString::from(format!(
                "stream-recording-button-{}",
                self.index
            )))
            .role(Role::Button)
            .aria_label(if self.current {
                "正在播放".to_owned()
            } else {
                format!("播放 {}", self.title)
            })
            .justify_center()
            .relative();
        if self.current {
            let mut bars = row().items_end();
            for j in 0..3 {
                let id=self.index*3+j;
                let node=css::semantic(DETAIL,"i",&[]);
                let bar=css::node(div().relative().w(px(2.)).h(px([5.,11.,7.][j])).child(EqBarInk{id,animate:self.animate}),node.clone())
                    .preceding_siblings(vec![node;j]).paint_self(false);
                bars=bars.child(bar);
            }
            play = play.child(surface(bars, "span", &["eq-bars"]));
        } else {
            play = play
                .child(text(
                    "span",
                    &["row-index-num"],
                    self.part
                        .map(|n| format!("P{n}"))
                        .unwrap_or_else(|| format!("{:02}", self.index + 1)),
                ))
                .child(icon("play", &["row-play-icon"]));
        }
        let play = css::control(
            play,
            css::semantic(DETAIL, "button", &play_classes),
            self.play,
        )
        .observe_bounds({
            let index = self.index;
            move |bounds, w, cx| {
                twilight_ui::audit::record(format!("stream-row-play-{index}"), vec![bounds], cx);
                twilight_ui::audit::record(
                    format!("stream-recording-button-{index}"),
                    vec![bounds],
                    cx,
                );
                twilight_ui::audit::record(
                    format!(
                        "window:{:?}:stream-recording-button-{index}",
                        w.window_handle().window_id()
                    ),
                    vec![bounds],
                    cx,
                );
            }
        });
        let title = css::control(
            div()
                .id(SharedString::from(format!(
                    "stream-row-title-{}",
                    self.index
                )))
                .role(Role::Button)
                .min_w_0()
                .when(self.part.is_none(), |e| e.truncate())
                .when(self.part.is_some(), |e| e.line_clamp(2))
                .text_left()
                .child(self.title),
            css::semantic(DETAIL, "button", &["row-title", "metadata-link"]),
            self.open_title,
        );
        let mut copy = column().flex_1().child(title);
        if self.part.is_none() {
            let mut artists = row();
            if self.artists.is_empty() {
                artists = artists.child(text("span", &[], "未知艺人"));
            }
            for (index, (name, callback)) in self.artists.into_iter().enumerate() {
                if index > 0 {
                    artists = artists.child(text("span", &["row-artist-separator"], "/"));
                }
                artists = artists.child(css::control(
                    div()
                        .id(SharedString::from(format!(
                            "stream-row-artist-{}-{index}",
                            self.index
                        )))
                        .cursor_pointer()
                        .child(name),
                    css::semantic(DETAIL, "button", &["row-artist", "metadata-link"]),
                    callback,
                ));
            }
            copy = copy.child(surface(artists, "div", &["row-artists"]));
        }
        let mut title = row()
            .flex_basis(px(0.))
            .flex_grow(if self.no_like { 1.8 } else { 1.6 });
        if self.part.is_none() {
            title = title.child(css::Cover {
                component: DETAIL,
                source: self.cover,
                classes: vec!["row-cover"],
                dark: self.dark,
            });
        }
        title = title.child(surface(copy, "div", &["row-copy"]));
        let mut element = self
            .element
            .flex()
            .items_center()
            .min_w_0()
            .child(surface(
                row()
                    .w(px(index))
                    .flex_shrink_0()
                    .justify_center()
                    .child(play),
                "div",
                &["col-index"],
            ))
            .child(surface(title, "div", &["col-title"]));
        if !self.no_like {
            element = element.child(surface(
                row()
                    .w(px(if self.part.is_some() && self.viewport > 640. {
                        44.
                    } else {
                        like_width(self.viewport)
                    }))
                    .flex_shrink_0()
                    .justify_center()
                    .children(self.heart),
                "div",
                &["col-like"],
            ));
        }
        if self.viewport > 920. && self.part.is_none() {
            let album_name = if self.album.is_empty() {
                "—".to_owned()
            } else {
                self.album
            };
            let album = if let Some(callback) = self.open_album {
                css::control(
                    div()
                        .id(SharedString::from(format!(
                            "stream-row-album-{}",
                            self.index
                        )))
                        .min_w_0()
                        .cursor_pointer()
                        .child(album_name),
                    css::semantic(DETAIL, "button", &["metadata-link"]),
                    Some(callback),
                )
                .into_any_element()
            } else {
                text("button", &["metadata-link"], album_name)
                    .truncate()
                    .into_any_element()
            };
            element = element.child(surface(
                div()
                    .flex_basis(px(0.))
                    .flex_grow(1.)
                    .min_w_0()
                    .child(album),
                "div",
                &["col-album"],
            ));
        }
        let seconds = self.duration.max(0.).floor() as u64;
        element = element.child(
            text(
                "span",
                &["col-time"],
                format!("{}:{:02}", seconds / 60, seconds % 60),
            )
            .w(px(time))
            .flex_shrink_0(),
        );
        css::control_with_focus(
            element,
            semantic,
            (!self.inert).then(|| {
                std::rc::Rc::new(|_: &ClickEvent, _: &mut Window, _: &mut App| {}) as css::Click
            }),
            self.focus,
        )
        .preceding_siblings(if self.part.is_some() && self.previous_is_part {
            vec![css::semantic(DETAIL, "li", &["stage-row", "part-track"])]
        } else {
            Vec::new()
        })
    }
}

/// A vertical scale on this decorative rectangle does not change the button
/// or row hitbox. Read the individual nth-child delay from the original CSS.
#[derive(IntoElement)]
struct EqBarInk{id:usize,animate:bool}
impl RenderOnce for EqBarInk{
    fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement{
        let style=twilight_ui::native_style_scope::current(w,cx).map(|c|c.current_style()).unwrap_or_default();
        let f=twilight_ui::css_motion::timeline(("stream-eq-cascade",self.id),&style.animations,if self.animate{280}else{0},w,cx);
        let ink=style.properties.get("background-color").and_then(|v|twilight_ui::parse_css_color(v)).unwrap_or_else(||w.text_style().color);
        canvas(|_,_,_|(),move|b,_,w,cx|{
            let p=f.sample([b.size.width.as_f32(),b.size.height.as_f32()]);
            let [x,y,sx,sy,_]=p.transform.unwrap_or([0.,0.,1.,1.,0.]);
            let sz=size(b.size.width*sx,b.size.height*sy);
            let rect=Bounds::new(b.center()+point(px(x),px(y))-point(sz.width/2.,sz.height/2.),sz);
            w.paint_quad(fill(rect,ink.opacity(p.opacity.unwrap_or(1.))).corner_radii(px(999.)));
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){
                cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(format!("stream-eq-{}",self.id),serde_json::json!([b.size.height.as_f32(),sy,rect.top().as_f32()]).to_string());
            }
        }).absolute().inset_0()
    }
}
