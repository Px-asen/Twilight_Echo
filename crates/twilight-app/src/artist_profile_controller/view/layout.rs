use super::*;
use gpui::{FocusHandle, Role};
use twilight_pages::local_pages::artist_style as css;
use twilight_ui::native_style_scope::current;

pub(super) fn tab_signal(index: usize) -> Signal {
    match index {
        0 => Signal::Overview,
        1 => Signal::Albums,
        2 => Signal::Songs,
        3 => Signal::Participation,
        _ => Signal::Identity(None),
    }
}

// The view uses CSS white-space: pre-line; the editors keep the exact input.
pub(super) fn pre_line(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(|line| {
        line.split(|c| matches!(c, ' ' | '\t' | '\x0c'))
            .filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
    }).collect::<Vec<_>>().join("\n")
}
impl Profile {
    fn portrait_credit(&self, attribution: &Value, cx: &mut Context<Self>) -> AnyElement {
        let mut node = twilight_theme::native_style::Element::new("details", &["artist-image-credit"])
            .attribute(css::CREDIT, "");
        if self.credit_open { node = node.attribute("open", ""); }
        let summary = css::button(
            row().id("artist-photo-credit").justify_center().size(px(28.))
                .role(Role::Button).aria_label("歌手图片来源与许可").aria_expanded(self.credit_open)
                .cursor_pointer().child("ⓘ")
                .on_click(cx.listener(|s, _, _, cx| { s.credit_open = !s.credit_open; cx.notify(); cx.stop_propagation(); })),
            twilight_theme::native_style::Element::new("summary", &[]).attribute(css::CREDIT, ""),
        );
        css::node(col().relative().child(audit("photo-credit", summary))
            .when(self.credit_open, |d| d.child(css::node(
                div().id("artist-photo-credit-scroll").overflow_y_scroll().max_h(px(180.))
                    .child(credit(attribution, "photo", &cx.global::<ActiveThemeState>().palette)),
                twilight_theme::native_style::Element::new("div", &["artist-image-credit-content"]).attribute(css::CREDIT, ""),
            ))), node).into_any_element()
    }
    fn section_tabs(&self, active: usize, cx: &mut Context<Self>, w: &mut Window) -> AnyElement {
        let artist = self.artist.as_ref().expect("active artist");
        let focuses: Vec<FocusHandle> = (0..5).map(|i| {
            w.use_keyed_state(format!("artist-profile-tab-focus-{i}"), cx,
                |_, cx| cx.focus_handle()).read(cx).clone().tab_stop(i == active)
        }).collect();
        let mut tabs = row().id("artist-section-tabs").role(Role::TabList).aria_label("艺术家详情分区");
        for (index, title) in ["概览", "专辑", "歌曲", "参与作品", "人物身份"].iter().enumerate() {
            let on = index == active;
            let signal = self.signal.clone();
            let keyboard = self.signal.clone();
            let targets = focuses.clone();
            let mut node = css::semantic("button", &[])
                .attribute("aria-selected", if on { "true" } else { "false" })
                .attribute("tabindex", if on { "0" } else { "-1" });
            node = node.attribute("data-te-interactive", "");
            let focus = focuses[index].clone();
            let observed = focus.clone();
            let button = row().id(SharedString::from(format!("artist-profile-tab-{index}")))
                .relative().role(Role::Tab).aria_label(*title).aria_selected(on)
                .cursor_pointer().child(*title)
                .when(index == 1 || index == 2, |d| d.child(css::text("span", &[],
                    if index == 1 { artist.album_count } else { artist.track_count }.to_string())))
                .child(css::After)
                .on_click(move |_, _, _| signal(tab_signal(index)))
                .on_key_down(move |event, window, cx| {
                    let Some(next) = super::super::sections::tab_destination(index, &event.keystroke.key) else { return };
                    targets[next].focus(window, cx);
                    keyboard(tab_signal(next));
                    window.prevent_default(); cx.stop_propagation();
                });
            let control = css::control(button, node, focus);
            tabs = tabs.child(div().on_children_prepainted(move |bounds, w, cx| {
                twilight_ui::audit::record(format!("artist-tab-{index}"), bounds.clone(), cx);
                if observed.is_focused(w) {
                    twilight_ui::audit::record(format!("artist-tab-focused-{index}"), bounds, cx);
                }
            }).child(control));
        }
        css::surface(tabs, "nav", &["artist-section-tabs"]).into_any_element()
    }
}
impl Render for Profile {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.artist.is_none() { return div().into_any_element(); }
        self.restore_editor_focus(w, cx);
        self.ensure_participation(cx);
        if let Some(host) = self.pages.as_ref().and_then(|p| p.upgrade()).and_then(|p| p.read(cx).echo_host(w, cx)) {
            return self.echo_view(host, w, cx);
        }
        let a = self.artist.as_ref().expect("active artist");
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let data = self.doc.as_ref().map(|v| &v.data).unwrap_or(&Value::Null);
        let parent = current(w, cx);
        let context = parent.as_ref().map(|c| c.descendant(css::semantic("section", &["artist-detail-page"])));
        let query_width = css::container_width(parent.as_ref(), w);
        let width = css::content_width(parent.as_ref(), query_width);
        let picture = self.doc.as_ref().and_then(|d| d.photo.as_deref()).and_then(|reference| {
            if reference.starts_with("data:") { self.manual_photo.clone() }
            else { self.rt.as_ref()?.artwork().observe(reference, twilight_core::ArtworkSize::Full)
                .map(|u| twilight_ui::resolve_image_source(&u)) }
        });
        let mut classes = vec!["artist-hero"];
        if picture.is_some() { classes.push("has-portrait"); }
        let hero_context = context.as_ref().map(|c| c.descendant(css::semantic("header", &classes)));
        let hero_style = hero_context.as_ref().map(|c| c.current_style());
        let fraction = hero_style.as_ref().and_then(css::portrait_fraction);
        let portrait_min = hero_style.as_ref().map(css::portrait_min_width).unwrap_or(260.);
        let hero_gap = hero_style.as_ref().map(|s| css::number(s, "column-gap", 0., w)).unwrap_or(0.);
        let hero_padding = hero_style.as_ref().map(|s| css::number(s, "padding-left", 0., w) + css::number(s, "padding-right", 0., w)).unwrap_or(0.);
        let portrait_width = ((width - hero_gap - hero_padding).max(0.) * fraction.unwrap_or(0.4)).max(portrait_min);
        let single = fraction.is_none();
        let name = data["displayName"].as_str().filter(|s| !s.is_empty()).unwrap_or(&a.name);
        let signal = self.signal.clone();
        let back = css::button(row().id("artist-back-link").gap(px(7.)).role(Role::Button)
            .aria_label("返回艺术家列表").cursor_pointer()
            .child("音乐库 / 艺术家").child(prime_icon("arrow-up-left", px(12.), p.fg_muted))
            .on_click(move |_, _, _| signal(Signal::Back)), css::semantic("button", &["artist-eyebrow", "artist-back"]));
        let mut copy = col().justify_center().items_start()
            .when(!single, |d| d.flex_1()).when(single, |d| d.w_full())
            .child(audit("back", back))
            .child(audit("title", css::surface(div().id("local-artist-title").min_w_0().role(Role::Heading).aria_level(2)
                .child(name.to_owned()), "h2", &[]).css_id("local-artist-title")))
            .when(name != a.name, |d| d.child(css::text("p", &["artist-original-name"], a.name.clone())));
        let stats = row().flex_wrap().child(css::text("span", &[], format!("{} 张本地专辑", a.album_count)))
            .child(css::surface(div().child("/"), "span", &[]).css_attribute("aria-hidden", "true"))
            .child(css::text("span", &[], format!("{} 首歌曲", a.track_count)));
        copy = copy.child(css::surface(stats, "p", &["artist-library-stats"]));
        let mut actions = row().flex_wrap();
        for (shuffle, title, id, class) in [
            (false, "播放全部", "play-all", "artist-play-primary"),
            (true, "随机播放", "shuffle", "artist-play-secondary"),
        ] {
            let signal = self.signal.clone();
            let enabled = a.track_count > 0;
            let mut node = css::semantic("button", &[class]); node.state.disabled = !enabled;
            let control = row().id(SharedString::from(format!("artist-{id}")))
                .role(Role::Button).aria_label(title).aria_disabled(!enabled).cursor_pointer()
                .child(twilight_ui::ThemeIcon::new(if shuffle {
                    twilight_theme::ThemeIconSlot::LibraryShuffle
                } else { twilight_theme::ThemeIconSlot::LibraryPlay })
                    .size(px(17.)).color(if shuffle { p.fg } else { p.on_accent }))
                .child(title).when(enabled, |d| d
                    .on_click(move |_, _, _| signal(Signal::Play { shuffle })));
            actions = actions.child(audit(id, css::button(control, node)));
        }
        copy = copy.child(css::surface(actions, "div", &["artist-hero-actions"]));
        let copy = css::surface(copy, "div", &["artist-hero-copy"]);
        let portrait_style = hero_context.as_ref().map(|c| c.compute(css::semantic("div", &["artist-portrait"])));
        let portrait_height = portrait_style.as_ref().and_then(|s| css::container_length(s, "height", query_width, w));
        let mut portrait = col().relative().overflow_hidden()
            .when(!single, |d| d.w(px(portrait_width)).min_w(px(portrait_min)).flex_shrink_0())
            .when(single, |d| d.w_full())
            .when_some(portrait_height, |d, h| d.h(px(h)));
        portrait = if let Some(uri) = picture {
            portrait.child(super::portrait::PortraitImage { source: uri })
        } else {
            let label = if self.busy && self.doc.is_none() { "正在读取人物资料…" }
                else if !self.error.is_empty() && self.doc.is_none() { "人物资料读取失败" }
                else if data["hiddenImage"] == true { "已隐藏人物照片" }
                else if data["photoError"].is_string() || self.doc.as_ref().is_some_and(|d| d.photo.is_some()) { "人物照片暂不可用" }
                else { "暂无人物照片" };
            portrait.child(super::portrait::placeholder(label))
        };
        if data["photo"]["attribution"].is_object() {
            portrait = portrait.child(self.portrait_credit(&data["photo"]["attribution"], cx));
        }
        let portrait = audit("portrait", css::surface(portrait, "div", &["artist-portrait"]));
        let hero = if single { col().child(portrait).child(copy) } else { row().items_stretch().child(copy).child(portrait) };
        let active = self.sections.tab.index();
        let mut out = col().w_full().child(audit("hero", css::surface(hero, "header", &classes)));
        if !data["savedChoice"].is_null() && (data["subject"].is_null() || data["shared"] == true) {
            out = out.child(css::surface(div().child("已保存一个人物资料选择。")
                .child(button("choose-auto", "恢复自动选择", false, !self.saving, &p,
                    cx.listener(|s, _, _, cx| s.choose(true, cx)))), "p", &["artist-inline-status"]));
        }
        out = out.child(css::surface(div().child(self.section_tabs(active, cx, w)), "div", &["artist-navigation-row"])
            .observe_bounds(|bounds, _, cx| twilight_ui::audit::record("artist-navigation-row".into(), vec![bounds], cx)));
        let mut disclosure_node = css::semantic("details", &["artist-manage-disclosure"]);
        if self.manager { disclosure_node = disclosure_node.attribute("open", ""); }
        let summary = css::button(row().id("artist-manage").gap(px(7.)).role(Role::Button)
            .aria_label("管理资料").aria_expanded(self.manager).cursor_pointer()
            .child("管理资料").child(prime_icon("sliders-h", px(14.), p.fg_muted))
            .on_click(cx.listener(|s, _, _, cx| s.toggle_manager(cx))), css::semantic("summary", &[]));
        let disclosure = css::node(col().relative().child(audit("manage", summary))
            .when(self.manager, |d| d.child(css::text("p", &["artist-scope-note"],
                "未识别时，可在“人物身份”中核对当前条目，再更新资料。资料源没有收录的人物可手动设置图片和介绍；无公开照片的乐团保留人物占位。"))
                .child(css::node(self.manager_view(data, &p, cx, w).id("artist-manager").role(Role::Group).aria_label("管理艺术家资料"),
                    twilight_theme::native_style::Element::new("section", &["artist-manager"]).attribute(css::MANAGER, "").attribute(css::DETAIL, ""))
                    .observe_bounds(|b, _, cx| twilight_ui::audit::record("artist-manager".into(), vec![b], cx)))), disclosure_node);
        out = out.child(audit("manage-disclosure", disclosure));
        if !self.error.is_empty() {
            out = out.child(css::surface(row().flex_wrap().gap(px(10.))
                .child(format!("人物资料读取失败：{}", self.error))
                .child(button("retry", "重试", false, !self.busy, &p,
                    cx.listener(|s, _, _, cx| s.load(true, cx)))), "p", &["artist-inline-status"]));
        }
        if matches!(self.sections.tab, Tab::Songs | Tab::Identity) {
            return css::surface(out, "section", &["artist-detail-page"]).into_any_element();
        }
        if self.sections.tab == Tab::Participation {
            let participation = if let Some((_, panel)) = &self.participation {
                div().child(panel.clone()).into_any_element()
            } else {
                col().child(css::text("h3", &[], "参与作品"))
                    .child(css::text("p", &["artist-empty-copy"], if self.busy { "正在读取人物身份…" }
                        else { "确认人物身份后，可浏览已有的参与作品资料。" })).into_any_element()
            };
            return css::surface(out.child(css::surface(div().id("artist-panel-participation").role(Role::TabPanel).child(participation),
                "section", &["artist-participation"])), "section", &["artist-detail-page"]).into_any_element();
        }
        let panel_id = if self.sections.tab == Tab::Overview { "artist-panel-overview" } else { "artist-panel-albums" };
        let mut panel = col().id(panel_id).role(Role::TabPanel);
        if self.sections.tab == Tab::Overview {
            let overview = context.as_ref().map(|c| c.descendant(css::semantic("div", &[]).attribute("id", panel_id))
                .descendant(css::semantic("div", &["artist-overview"])));
            let grid_style = overview.as_ref().map(|c| c.compute(css::semantic("div", &["artist-biography-grid"])));
            let biography_gap = grid_style.as_ref()
                .and_then(|s| css::container_length(s, "column-gap", query_width, w)).unwrap_or(32.);
            let biography_single = grid_style.as_ref().and_then(|s| s.properties.get("grid-template-columns"))
                .map_or(single, |cols| matches!(cols.trim(), "1fr" | "minmax(0, 1fr)" | "minmax(0px, 1fr)"));
            let intro = &data["introduction"];
            let text = intro["value"].as_str().unwrap_or_else(|| {
                if self.busy { "正在读取人物资料…" }
                else if data["hiddenIntroduction"] == true { "已隐藏介绍" }
                else if data["targetId"].is_string() { "暂无可用的艺术家简介。" }
                else if self.doc.is_some() { "尚未确认人物身份，可在人物身份中核对，或在管理资料中填写介绍。" }
                else { "暂无已保存的人物资料，可在管理资料中查看可用操作。" }
            });
            let long = !intro.is_null() && text.encode_utf16().count() > 280;
            let collapsed = long && !self.expanded;
            let mut text_classes = vec![if intro.is_null() { "artist-empty-copy" } else { "artist-biography-text" }];
            if collapsed { text_classes.push("collapsed"); }
            let mut biography = col().flex_1().child(css::text("span", &["artist-section-kicker"], "关于艺术家"))
                .child(css::text("h3", &[], "音乐背后的人"))
                .child(audit("biography", css::surface(div().min_w_0().child(pre_line(text)), "p", &text_classes)
                    .css_attribute("lang", intro["language"].as_str().unwrap_or("und"))
                    .resolve_style(move |d, style, w, _| {
                        let d = css::native_box(d, style, w);
                        if collapsed {
                            // GPUI's line_clamp limits soft wraps only. CSS
                            // counts explicit newlines as well in this paragraph.
                            let height = style.map(|s| css::line(s, 29.25, w)).unwrap_or(29.25);
                            d.line_height(px(height)).max_h(px(6. * height)).overflow_hidden()
                        } else { d }
                    })));
            if long {
                biography = biography.child(audit("expand-intro", css::button(row().id("artist-expand-intro").role(Role::Button)
                    .aria_expanded(self.expanded).cursor_pointer()
                    .child(if self.expanded { "收起简介" } else { "展开全文" })
                    .child(prime_icon(if self.expanded { "chevron-up" } else { "chevron-down" }, px(14.), p.primary))
                    .on_click(cx.listener(|s, _, _, cx| { s.expanded = !s.expanded; cx.notify(); })),
                    css::semantic("button", &["artist-text-button"]))));
            }
            if !intro.is_null() {
                let attribution = if intro["attribution"].is_object() { credit(&intro["attribution"], "intro", &p).into_any_element() }
                    else { div().child(if intro["origin"] == "manual" { "手工介绍" } else { "历史导入资料" }).into_any_element() };
                biography = biography.child(css::surface(row().flex_wrap()
                    .child(attribution)
                    .child(css::text("span", &[], format!(" · {}", if intro["language"] == "und" { "原文" } else { val(intro, "language") }))),
                    "div", &["artist-biography-attribution"]));
            }
            let mut stats = col();
            for (label, value) in [("本地专辑", a.album_count.to_string()), ("歌曲", a.track_count.to_string())] {
                stats = stats.child(css::surface(row().justify_between().items_baseline()
                    .child(css::text("dt", &[], label)).child(css::text("dd", &[], value)), "div", &[]));
            }
            if data["country"]["value"].is_string() {
                stats = stats.child(css::surface(row().justify_between().items_baseline()
                    .child(css::text("dt", &[], "地区")).child(css::text("dd", &[], val(&data["country"], "value").to_owned())), "div", &[]));
            }
            let aside = css::surface(col().w(px(210.)).flex_shrink_0()
                .child(css::text("span", &["artist-section-kicker"], "你的收藏"))
                .child(css::surface(stats, "dl", &[]))
                .when(data["country"]["attribution"].is_object(), |d| d.child(credit(&data["country"]["attribution"], "country", &p))),
                "aside", &["artist-library-aside"]);
            let biography = css::surface(biography, "section", &["artist-biography"]);
            let grid = if biography_single { col().child(biography) }
                else { row().items_start().gap_x(px(biography_gap)).child(biography).child(aside) };
            panel = panel.child(css::surface(audit("biography-grid", css::surface(grid, "div", &["artist-biography-grid"])), "div", &["artist-overview"]));
        }
        panel = panel.child(self.shelf_view(&p, width, w, cx));
        css::surface(out.child(css::surface(panel, "div", &[]).css_id(panel_id)), "section", &["artist-detail-page"]).into_any_element()
    }
}
