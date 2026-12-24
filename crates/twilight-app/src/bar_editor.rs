//! The playback-bar section shared by live Settings and the Appearance draft.
use super::bar_preferences::{self as prefs, Arrangement, EditorValue as Bar, REGIONS, SHAPES};
use super::{AppEvent, SharedEventQueue, TwilightRuntime, push_event};
use gpui::{prelude::*, *};
use std::sync::Arc;
use twilight_shell::player_bar::{
    ALL_PLAYER_BAR_CONTROLS, PlayerBarControlId as Control, PlayerBarLayoutSettings as Layout,
    PlayerBarMode as Shape, PlayerBarRegionName as Region, PlayerBarVisibility as Visible,
};
use twilight_ui::{
    ActiveThemeState, BohrPalette, BohrSelect, BohrSlider, BohrSwitch, EditableRangeValue,
    SelectOption,
};

pub(crate) struct BarEditor {
    runtime: Option<Arc<TwilightRuntime>>,
    events: SharedEventQueue,
    staged: bool,
    pub anchors:Option<twilight_ui::workspaces::settings_workspace::SettingsAnchors>,
    pub base: Bar,
    pub value: Bar,
    history: Vec<Bar>,
    future: Vec<Bar>,
    shape_open: bool,
    behavior_open: bool,
    layout_open: bool,
    edit_shape: Shape,
    menu: Option<String>,
    number: Option<(Number, f64)>,
    pub error: Option<String>,
    stage: InspectorStage,
    mini_open: bool,
    mini: Option<Entity<twilight_windows::mini_player::InlineMiniEditor>>,
    color_pending: bool,
    epoch: u64,
    mat_drag: Option<(MatField, f64)>,
}
#[derive(Clone, Copy, PartialEq)]
enum Number {
    Threshold,
    Delay,
}
#[derive(Clone, Copy)]
enum Act {
    Shape(Shape),
    Visibility(Visible),
    PageShape(Option<Shape>),
    PageVisibility(Option<Visible>),
    Number(Number, u32),
    Spectrum,
    ShapeGroup,
    Behavior,
    Layout,
    Edit(Shape),
    Arrange(Arrangement),
}
const VIS: [Visible; 3] = [Visible::Visible, Visible::AutoHide, Visible::Hidden];
fn shape_name(s: Shape) -> &'static str {
    match s {
        Shape::Standard => "标准",
        Shape::Mini => "迷你",
        Shape::Compact => "紧凑",
    }
}
fn vis_name(v: Visible) -> &'static str {
    match v {
        Visible::Visible => "常显",
        Visible::AutoHide => "自动隐藏",
        Visible::Hidden => "完全隐藏",
    }
}
fn region_name(r: Region) -> &'static str {
    match r {
        Region::Left => "左侧",
        Region::Center => "中间",
        Region::Right => "右侧",
    }
}
fn control(c: Control) -> (&'static str, &'static str, &'static str) {
    use Control::*;
    match c {
        Cover => ("封面", "image", ""),
        TrackInfo => ("曲目信息", "list", ""),
        Transport => ("上一首 / 播放 / 下一首", "play-circle", ""),
        PlayPause => ("单独的播放按钮", "play", ""),
        Time => ("时间读数", "clock", ""),
        Favorite => ("收藏", "heart", "仅在当前来源支持收藏时出现"),
        AddToPlaylist => ("加入歌单", "plus", "把正在播放的歌曲加入歌单"),
        PlayMode => ("播放顺序", "arrows-left-right", ""),
        Volume => ("音量", "speaker-high", ""),
        Queue => ("播放列表", "list", ""),
        Hifi => ("HiFi 控制台", "faders", ""),
        Equalizer => ("均衡器", "sliders-horizontal", ""),
        DesktopLyrics => ("桌面歌词", "subtitles", ""),
        MiniPlayer => ("迷你播放器", "picture-in-picture", ""),
        ExitPlayingPage => ("退出播放页", "arrows-out-simple", "仅在播放页出现"),
    }
}
fn icon(g: &str, size: f32, fg: Hsla) -> AnyElement {
    twilight_ui::phosphor_glyph_svg(g, twilight_theme::ThemeIconFamily::Outline)
        .map(|bytes| twilight_ui::ui_svg_icon(bytes, px(size), fg).into_any_element())
        .unwrap_or_else(|| div().into_any_element())
}
fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn txt(t: impl Into<SharedString>, sz: f32, fg: Hsla) -> Div {
    div().text_size(px(sz)).text_color(fg).child(t.into())
}
fn label(t: &str, n: &str, p: &BohrPalette) -> Div {
    col()
        .flex_1()
        .gap(px(4.))
        .child(txt(t.to_owned(), 14., p.fg).font_weight(FontWeight::SEMIBOLD))
        .when(!n.is_empty(), |d| {
            d.child(txt(n.to_owned(), 12., p.fg_muted).line_height(px(19.)))
        })
}
fn observed(id: &str, d: Div) -> Div {
    let key = id.to_string();
    d.on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(key.clone(), b, cx))
}
impl BarEditor {
    pub fn new(
        runtime: Option<Arc<TwilightRuntime>>,
        events: SharedEventQueue,
        staged: bool,
    ) -> Self {
        let b = runtime
            .as_ref()
            .map(|rt| Bar::read(&rt.app().settings().snapshot()))
            .unwrap_or_else(|| Bar::read(&Default::default()));
        Self {
            runtime,
            events,
            staged,
            anchors:None,
            base: b.clone(),
            edit_shape: b.shape,
            value: b,
            history: vec![],
            future: vec![],
            shape_open: true,
            behavior_open: false,
            layout_open: false,
            menu: None,
            number: None,
            error: None,
            stage: InspectorStage::Chip,
            mini_open: false,
            mini: None,
            color_pending: false,
            epoch: 0,
            mat_drag: None,
        }
    }
    pub fn attach_mini(&mut self, v: Entity<twilight_windows::mini_player::InlineMiniEditor>) {
        self.mini = Some(v)
    }
    pub fn select_part(&mut self) {
        self.stage = InspectorStage::Chip;
        self.menu = None;
        self.mini_open = false;
        self.epoch += 1;
        self.color_pending = false;
    }
    pub fn dirty(&self) -> bool {
        self.base != self.value
    }
    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
    pub fn reveal(&mut self,anchor:&str) {
        match anchor{
            "player-page-mode"|"player-page-visibility"|"player-bar-threshold"|"player-bar-delay"=>self.behavior_open=true,
            "player-bar-layout"=>self.layout_open=true,
            _=>{}
        }
    }
    pub fn begin(&mut self) {
        self.reload();
        self.edit_shape = self.value.shape;
        self.behavior_open = false;
        self.layout_open = false;
        self.shape_open = true;
        self.menu = None;
        self.number = None;
    }
    pub fn reload(&mut self) {
        if let Some(rt) = &self.runtime {
            self.base = Bar::read(&rt.app().settings().snapshot())
        }
        self.value = self.base.clone();
        self.error = None;
        self.history.clear();
        self.future.clear();
    }
    pub fn undo(&mut self) {
        if let Some(b) = self.history.pop() {
            self.future.push(std::mem::replace(&mut self.value, b));
            self.error = None;
        }
    }
    pub fn redo(&mut self) {
        if let Some(b) = self.future.pop() {
            self.history.push(std::mem::replace(&mut self.value, b));
            self.error = None;
        }
    }
    pub fn save(&mut self) -> bool {
        let Some(rt) = &self.runtime else {
            self.error = Some("播放条设置尚未就绪".into());
            return false;
        };
        let old = self.base.clone();
        let next = self.value.clone();
        match rt.app().try_update_settings(|s| next.write(s, &old)) {
            Ok(s) => {
                self.base = Bar::read(&s);
                self.value = self.base.clone();
                self.history.clear();
                self.future.clear();
                self.error = None;
                true
            }
            Err(e) => {
                if !self.staged {
                    self.reload()
                }
                self.error = Some(format!("未能保存：{e}"));
                false
            }
        }
    }
    /// The Appearance transaction already committed both theme and bar settings.
    pub fn accept_saved(&mut self, settings: &twilight_core::AppSettings) {
        self.base = Bar::read(settings);
        self.value = self.base.clone();
        self.history.clear();
        self.future.clear();
        self.error = None;
    }
    fn act(&mut self, action: Act, cx: &mut Context<Self>) {
        self.menu = None;
        self.number = None;
        match action {
            Act::ShapeGroup => self.shape_open = !self.shape_open,
            Act::Behavior => self.behavior_open = !self.behavior_open,
            Act::Layout => self.layout_open = !self.layout_open,
            Act::Edit(s) => self.edit_shape = s,
            action => {
                let before = self.value.clone();
                match action {
                    Act::Shape(s) => {
                        self.value.shape = s;
                        self.value.user_shape = true
                    }
                    Act::Visibility(v) => self.value.visibility = v,
                    Act::PageShape(s) => self.value.page_shape = s,
                    Act::PageVisibility(v) => self.value.page_visibility = v,
                    Act::Spectrum => self.value.spectrum = !self.value.spectrum,
                    Act::Arrange(op) => self.value.edit_layout(self.edit_shape, op),
                    Act::Number(Number::Threshold, n) => self.value.threshold = n.clamp(24, 400),
                    Act::Number(Number::Delay, n) => self.value.delay = n.min(5000),
                    _ => unreachable!(),
                }
                if before != self.value {
                    if self.staged {
                        self.history.push(before);
                        self.future.clear();
                        self.error = None;
                    } else {
                        self.save();
                    }
                    push_event(&self.events, AppEvent::BarEdited(self.staged));
                }
            }
        }
        cx.notify();
    }
    fn btn(
        &self,
        id: String,
        title: String,
        active: bool,
        enabled: bool,
        body: Div,
        action: Act,
        p: &BohrPalette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let d = observed(&id, div())
            .id(id)
            .role(Role::Button)
            .aria_label(title)
            .focusable()
            .tab_stop(enabled)
            .rounded(px(6.))
            .text_color(if active { p.fg } else { p.fg_muted })
            .when(active, |d| d.bg(p.active_bg))
            .when(!enabled, |d| d.opacity(0.38))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(p.hover_bg))
                    .focus_visible(|s| s.border_1().border_color(p.primary))
                    .on_click(cx.listener(move |this, _, _, cx| this.act(action, cx)))
            })
            .child(body);
        d.into_any_element()
    }
    fn section(
        &self,
        id: &str,
        title: &str,
        note: &str,
        open: bool,
        a: Act,
        p: &BohrPalette,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.btn(
            id.into(),
            title.into(),
            false,
            true,
            row()
                .w_full()
                .when(!self.staged, |d| {
                    d.bg(p.hover_bg.opacity(0.48))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(p.card_border)
                })
                .justify_between()
                .px(px(7.))
                .py(px(11.))
                .child(label(title, note, p))
                .child(icon(
                    if open { "caret-up" } else { "caret-down" },
                    14.,
                    p.fg_muted,
                )),
            a,
            p,
            cx,
        )
    }
    fn segment(
        &self,
        id: &str,
        choices: Vec<(&str, &str, Act, bool, bool)>,
        p: &BohrPalette,
        cx: &Context<Self>,
    ) -> Div {
        let mut bar = row()
            .flex_shrink_0()
            .p(px(3.))
            .gap(px(2.))
            .rounded(px(8.))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border);
        for (k, name, a, on, enabled) in choices {
            let glyph = match k {
                "standard" => "rectangle",
                "mini" => "picture-in-picture",
                "compact" => "minus",
                "visible" => "eye",
                "autoHide" => "arrow-down",
                "hidden" => "eye-slash",
                _ => "",
            };
            let body = row()
                .gap(px(5.))
                .justify_center()
                .h(px(29.))
                .px(px(10.))
                .when(!glyph.is_empty(), |d| {
                    d.child(icon(glyph, 13., if on { p.fg } else { p.fg_muted }))
                })
                .child(div().text_size(px(12.)).child(name.to_owned()));
            bar = bar.child(self.btn(
                format!("bar-{id}-{k}"),
                name.into(),
                on,
                enabled,
                body,
                a,
                p,
                cx,
            ));
        }
        bar
    }
    fn shape_selector(&self, id: &str, editing: bool, p: &BohrPalette, cx: &Context<Self>) -> Div {
        self.segment(
            id,
            SHAPES
                .into_iter()
                .map(|s| {
                    (
                        match s {
                            Shape::Standard => "standard",
                            Shape::Mini => "mini",
                            Shape::Compact => "compact",
                        },
                        shape_name(s),
                        if editing { Act::Edit(s) } else { Act::Shape(s) },
                        s == if editing {
                            self.edit_shape
                        } else {
                            self.value.shape
                        },
                        true,
                    )
                })
                .collect(),
            p,
            cx,
        )
    }
    fn select(
        &self,
        id: &str,
        title: &str,
        value: String,
        opts: Vec<(String, String, Option<Act>, bool)>,
        width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let menu_key = id.to_owned();
        let toggled = menu_key.clone();
        let w = cx.entity().downgrade();
        let v = w.clone();
        let labels = opts
            .iter()
            .map(|(key, name, _, _)| SelectOption::new(key.clone(), name.clone()))
            .collect();
        let disabled = opts
            .iter()
            .filter(|i| !i.3)
            .map(|i| SharedString::from(i.0.clone()))
            .collect();
        let has = opts.iter().any(|t| t.2.is_some() && t.3);
        observed(id, div())
            .id(format!("{id}-field"))
            .role(Role::Group)
            .flex_shrink_0()
            .aria_label(title.to_owned())
            .child(
                BohrSelect::new(id.to_owned(), value, labels)
                    .settings_style()
                    .w(px(width))
                    .disabled(!has)
                    .disabled_options(disabled)
                    .open(self.menu.as_ref() == Some(&menu_key))
                    .on_toggle(move |open, _, cx| {
                        let _ = w.update(cx, |s, cx| {
                            s.menu = open.then(|| toggled.clone());
                            cx.notify()
                        });
                    })
                    .on_select(move |selected, _, cx| {
                        if let Some(a) = opts
                            .iter()
                            .find(|(k, _, _, en)| k == selected.as_ref() && *en)
                            .and_then(|i| i.2)
                        {
                            let _ = v.update(cx, |s, cx| s.act(a, cx));
                        }
                    }),
            )
            .into_any_element()
    }
    fn setting(
        &self,
        title: &str,
        note: &str,
        control: impl IntoElement,
        narrow: bool,
        p: &BohrPalette,
    ) -> Div {
        let d = if narrow {
            col().gap(px(8.))
        } else {
            row().justify_between().gap(px(16.))
        };
        let d=d.w_full()
            .py(px(12.))
            .border_b_1()
            .border_color(p.card_border)
            .child(label(title, note, p))
            .child(control);
        let target=match title{"播放条形态"=>Some("player-bar-mode"),"播放条可见性"=>Some("player-bar-visibility"),"播放页形态"=>Some("player-page-mode"),"播放页可见性"=>Some("player-page-visibility"),
            "触发距离"=>Some("player-bar-threshold"),"收起延迟"=>Some("player-bar-delay"),"歌词页底部动态频谱（仅紧凑形态）"=>Some("compact-visualizer"),"编辑哪种形态"=>Some("player-bar-layout"),_=>None};
        if let(Some(anchor),Some(target))=(&self.anchors,target){anchor.wrap(target,d)}else{d}
    }
    fn number(&self, key: Number, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let (id, title, note, prefix, unit, min, max, step, n) = match key {
            Number::Threshold => (
                "threshold",
                "触发距离",
                "鼠标距窗口底边多近时展开播放条。",
                "距离",
                "px",
                24.,
                400.,
                1.,
                self.value.threshold,
            ),
            Number::Delay => (
                "delay",
                "收起延迟",
                "鼠标离开触发区后延迟多久收起播放条。",
                "延迟",
                "ms",
                0.,
                5000.,
                50.,
                self.value.delay,
            ),
        };
        let value = self
            .number
            .filter(|(k, _)| *k == key)
            .map_or(f64::from(n), |(_, v)| v);
        let w = cx.entity().downgrade();
        let v = w.clone();
        let band = row()
            .gap(px(8.))
            .child(txt(prefix, 12., p.fg_muted))
            .child(
                observed(&format!("bar-slider-{id}"), div())
                    .w(px(114.))
                    .child(
                        BohrSlider::new(format!("bar-slider-{id}"), value, min, max)
                            .step(step)
                            .on_change(move |n, commit, _, cx| {
                                let _ = w.update(cx, |s, cx| {
                                    if commit {
                                        s.act(Act::Number(key, n.round() as u32), cx)
                                    } else {
                                        s.number = Some((key, n));
                                        cx.notify()
                                    }
                                });
                            }),
                    ),
            )
            .child(
                observed(&format!("bar-value-{id}"), div()).child(
                    EditableRangeValue::new(format!("bar-value-{id}"), value, min, max)
                        .step(step)
                        .suffix(unit)
                        .on_change(move |n, _, cx| {
                            let _ =
                                v.update(cx, |s, cx| s.act(Act::Number(key, n.round() as u32), cx));
                        }),
                ),
            );
        self.setting(title, note, band, self.staged, p)
    }
    fn disclosure(&self,key:&'static str,body:Option<AnyElement>)->AnyElement{
        if let Some(a)=&self.anchors{a.disclosure(key,body)}else{body.unwrap_or_else(||div().hidden().into_any_element())}
    }
    fn following(&self,key:&str,child:impl IntoElement)->AnyElement{if let Some(a)=&self.anchors{a.following(key,child)}else{child.into_any_element()}}
    fn shape_controls(&self, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let b = &self.value;
        let mut body=col().w_full()
            .child(self.setting("播放条形态","迷你形态是 40px 扁平长进度条；紧凑形态贴着窗口底边通栏，进度走顶边细线。每种形态装哪些按钮见下面的「播放条按钮编排」。",self.shape_selector("mode",false,p,cx),false,p))
            .child(self.setting("播放条可见性","常显始终保留播放条；自动隐藏平时收起、鼠标靠近窗口底边时滑出（需迷你或紧凑形态）；完全隐藏则不再出现，也不会被鼠标唤出。",
                self.segment("visibility",VIS.into_iter().map(|v|(match v{Visible::Visible=>"visible",Visible::AutoHide=>"autoHide",Visible::Hidden=>"hidden"},vis_name(v),Act::Visibility(v),b.visibility==v,v!=Visible::AutoHide||b.shape!=Shape::Standard)).collect(),p,cx),self.staged,p))
            .child(self.section("bar-behavior","播放页与自动隐藏",&format!("播放页：{}",b.page_shape.map(shape_name).unwrap_or("跟随全局形态")),self.behavior_open,Act::Behavior,p,cx));
        let details=if self.behavior_open {
            let mut modes = vec![(
                "inherit".into(),
                "跟随全局形态".into(),
                Some(Act::PageShape(None)),
                true,
            )];
            modes.extend(SHAPES.map(|s| {
                (
                    prefs::wire(s),
                    format!(
                        "{}{}",
                        shape_name(s),
                        if s != Shape::Standard {
                            "（可自动隐藏）"
                        } else {
                            ""
                        }
                    ),
                    Some(Act::PageShape(Some(s))),
                    true,
                )
            }));
            let mut vis = vec![(
                "inherit".into(),
                "跟随全局可见性".into(),
                Some(Act::PageVisibility(None)),
                true,
            )];
            vis.extend(VIS.map(|v| {
                (
                    prefs::wire(v),
                    if v == Visible::AutoHide {
                        "自动隐藏（需迷你或紧凑形态）"
                    } else {
                        vis_name(v)
                    }
                    .into(),
                    Some(Act::PageVisibility(Some(v))),
                    v != Visible::AutoHide || b.page_shape.unwrap_or(b.shape) != Shape::Standard,
                )
            }));
            let mut details = col().w_full()
                .child(txt(
                    "可以只改变播放页；触发距离和收起延迟仅在自动隐藏可用时显示。",
                    12.,
                    p.fg_muted,
                ))
                .child(
                    self.setting(
                        "播放页形态",
                        "可以只在播放页换一种形态，其余界面保持全局形态。",
                        self.select(
                            "bar-page-mode",
                            "播放页形态",
                            b.page_shape
                                .map(prefs::wire)
                                .unwrap_or_else(|| "inherit".into()),
                            modes,
                            165.,
                            cx,
                        ),
                        false,
                        p,
                    ),
                )
                .child(
                    self.setting(
                        "播放页可见性",
                        "可以只在播放页自动隐藏或完全隐藏播放条，其余界面保持全局可见性。",
                        self.select(
                            "bar-page-visibility",
                            "播放页可见性",
                            b.page_visibility
                                .map(prefs::wire)
                                .unwrap_or_else(|| "inherit".into()),
                            vis,
                            180.,
                            cx,
                        ),
                        false,
                        p,
                    ),
                );
            if b.can_auto_hide() {
                details = details
                    .child(self.number(Number::Threshold, p, cx))
                    .child(self.number(Number::Delay, p, cx))
            }
            Some(details.into_any_element())
        }else{None};
        body=body.child(self.disclosure("player-bar-behavior-details",details));
        let w = cx.entity().downgrade();
        body.child(self.following("bar-spectrum-row",self.setting(
            "歌词页底部动态频谱（仅紧凑形态）",
            if self.staged {
                ""
            } else {
                "播放页的播放条为紧凑形态时，在它上方显示动态频谱；标准和迷你形态没有频谱。关闭时停止频谱数据轮询。"
            },
            observed("bar-spectrum", div()).child(
                BohrSwitch::new("bar-spectrum", b.spectrum).on_toggle(move |_, _, cx| {
                    let _ = w.update(cx, |s, cx| s.act(Act::Spectrum, cx));
                }),
            ),
            false,
            p,
        )))
    }
    fn layout_controls(&self, p: &BohrPalette, cx: &Context<Self>) -> Div {
        let shape = self.edit_shape;
        let regions = self.value.layout.regions_for(shape);
        let note = match shape {
            Shape::Standard => "标准形态的内联进度条与两侧时间标签由形态本身渲染，不在编排范围内。",
            Shape::Mini => {
                "迷你形态中间那条长进度轨由形态本身渲染，占满中间一列，所以中间通常留空。"
            }
            Shape::Compact => "紧凑形态的进度线贴在播放条顶边，由形态本身渲染，不在编排范围内。",
        };
        let mut root = col()
            .w_full()
            .gap(px(8.))
            .child(txt("播放条按钮编排", 14., p.fg).font_weight(FontWeight::SEMIBOLD))
            .child(self.setting(
                "编辑哪种形态",
                note,
                self.shape_selector("edit", true, p, cx),
                self.staged,
                p,
            ));
        let mut columns = div().w_full().flex().flex_wrap().items_start().gap(px(12.));
        for region in REGIONS {
            let key = prefs::wire(region);
            let items = prefs::items(regions, region);
            let mut group = col()
                .flex_basis(px(220.))
                .min_w(px(220.))
                .flex_grow(1.)
                .gap(px(8.))
                .px(px(10.))
                .py(px(9.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .justify_between()
                        .child(
                            txt(region_name(region), 13., p.fg).font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(txt(format!("{} 个", items.len()), 11., p.fg_muted)),
                );
            if items.is_empty() {
                group = group.child(txt("这一侧是空的", 12., p.fg_muted))
            }
            for (i, &id) in items.iter().enumerate() {
                let (name, glyph, hint) = control(id);
                let mut line = row()
                    .w_full()
                    .py(px(4.))
                    .gap(px(7.))
                    .child(icon(glyph, 15., p.fg_muted))
                    .child(label(name, hint, p));
                for (cmd, verb, g, enabled, op) in [
                    (
                        "up",
                        "上移",
                        "caret-up",
                        i > 0,
                        Arrangement::Step(region, id, -1),
                    ),
                    (
                        "down",
                        "下移",
                        "caret-down",
                        i + 1 < items.len(),
                        Arrangement::Step(region, id, 1),
                    ),
                    ("remove", "移除", "x", true, Arrangement::Remove(region, id)),
                ] {
                    line = line.child(
                        self.btn(
                            format!("bar-{key}-{}-{cmd}", prefs::wire(id)),
                            format!("{verb}{name}"),
                            false,
                            enabled,
                            row()
                                .size(px(25.))
                                .justify_center()
                                .child(icon(g, 13., p.fg_muted)),
                            Act::Arrange(op),
                            p,
                            cx,
                        ),
                    );
                }
                group = group.child(line);
            }
            let mut options = vec![(String::new(), "添加按钮…".into(), None, true)];
            options.extend(
                ALL_PLAYER_BAR_CONTROLS
                    .iter()
                    .filter(|c| !items.contains(c))
                    .map(|&id| {
                        (
                            prefs::wire(id),
                            control(id).0.into(),
                            Some(Act::Arrange(Arrangement::Place(region, id))),
                            true,
                        )
                    }),
            );
            columns = columns.child(group.child(self.select(
                &format!("bar-{key}-add"),
                &format!("往{}添加按钮", region_name(region)),
                String::new(),
                options,
                195.,
                cx,
            )));
        }
        root = root.child(columns);
        let enabled = regions != Layout::default().regions_for(shape);
        root.child(self.setting(
            "恢复默认编排",
            &format!(
                "只重置「{}」这一种形态，其余形态的编排不动。",
                shape_name(shape)
            ),
            self.btn(
                "bar-layout-reset".into(),
                "恢复默认".into(),
                false,
                enabled,
                row().px(px(11.)).h(px(30.)).child("恢复默认"),
                Act::Arrange(Arrangement::Reset),
                p,
                cx,
            ),
            false,
            p,
        ))
    }
}
impl BarEditor {
    fn bar_section(&self, cx: &Context<Self>) -> Div {
        let p = ActiveThemeState::global(cx).palette.clone();
        let mut root = col().w_full().text_color(p.fg);
        if self.staged {
            root = root.child(self.section(
                "bar-shape-group",
                "形态与显示",
                "全局、播放页与自动隐藏",
                self.shape_open,
                Act::ShapeGroup,
                &p,
                cx,
            ))
        } else {
            root = root.child(txt("播放条", 16., p.fg).font_weight(FontWeight::SEMIBOLD));
        }
        if self.shape_open {
            root = root.child(self.shape_controls(&p, cx))
        }
        let summary = if self.staged {
            "分别调整每种形态，不切换当前形态".into()
        } else {
            format!("当前全局形态：{}", shape_name(self.value.shape))
        };
        root = root.child(self.following("bar-layout-group",self.section(
            "bar-layout",
            "按钮编排",
            &summary,
            self.layout_open,
            Act::Layout,
            &p,
            cx,
        )));
        root = root.child(self.disclosure("player-bar-layout-details",self.layout_open.then(||self.layout_controls(&p,cx).into_any_element())));
        root.when_some(self.error.clone(), |d, e| d.child(txt(e, 12., p.danger)))
    }
}

#[path = "bar_inspector.rs"]
mod inspector;
use inspector::{InspectorStage, MatField};
impl Render for BarEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.staged {
            self.inspector(cx)
        } else {
            self.bar_section(cx)
        }
    }
}
