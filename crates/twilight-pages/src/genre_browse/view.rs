use super::*;
use gpui::{AnyElement, Div, FontWeight, SharedString, Window, div, prelude::*, px};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrInput, BohrSelect, SelectOption, UiLocale, l};
fn dim_label(k: &str, fallback: &str, locale: UiLocale) -> String {
    if !locale.is_en() {
        return fallback.to_owned();
    }
    match k {
        "language" => "Track language",
        "region" => "Region",
        "projectYear" => "First release year",
        "releaseYear" => "Release year",
        "albumType" => "Album type",
        "versionAttribute" => "Version attribute",
        "format" => "Format",
        "bitDepth" => "Bit depth",
        "sampleRate" => "Sample rate",
        "management" => "Management status",
        _ => return fallback.to_owned(),
    }
    .to_owned()
}
fn origin_label(k: &str, fallback: &str, locale: UiLocale) -> String {
    if !locale.is_en() {
        return fallback.to_owned();
    }
    match k {
        "manual" => "Manual",
        "source" => "Source tags",
        "external" => "Enriched metadata",
        "none" => "Unclassified",
        _ => return fallback.to_owned(),
    }
    .to_owned()
}
fn class_label(k: &str, fallback: &str, locale: UiLocale) -> String {
    if !locale.is_en() {
        return fallback.to_owned();
    }
    match k {
        "direct" => "Direct",
        "from-tracks" => "From tracks",
        "none" => "No genre",
        _ => return fallback.to_owned(),
    }
    .to_owned()
}
fn avail_label(k: &str, fallback: &str, locale: UiLocale) -> String {
    if !locale.is_en() {
        return fallback.to_owned();
    }
    match k {
        "indexed" => "Indexed",
        "unknown" => "Pending check",
        "missing" => "Source missing",
        _ => return fallback.to_owned(),
    }
    .to_owned()
}
fn prov_label(k: &str, fallback: &str, locale: UiLocale) -> String {
    if !locale.is_en() {
        return fallback.to_owned();
    }
    if k == "local" {
        "Local".to_owned()
    } else {
        fallback.to_owned()
    }
}
fn facet_value_label(dim: &str, val: &str, fallback: &str, locale: UiLocale) -> String {
    if !locale.is_en() {
        return fallback.to_owned();
    }
    if val == "unknown" {
        return "Unknown".to_owned();
    }
    match (dim, val) {
        ("management", "identified") => "Identified".into(),
        ("management", "unidentified") => "Unidentified".into(),
        ("management", "release_confirmed") => "Release confirmed".into(),
        ("management", "release_pending") => "Release pending".into(),
        ("management", "has_introduction") => "Has introduction".into(),
        ("management", "missing_introduction") => "Missing introduction".into(),
        ("management", "source_indexed") => "Source indexed".into(),
        ("management", "source_unknown") => "Source status unknown".into(),
        ("management", "source_missing") => "Source missing".into(),
        ("albumType", "album") => "Album".into(),
        ("albumType", "single") => "Single".into(),
        ("albumType", "ep") => "EP".into(),
        ("albumType", "compilation") => "Compilation".into(),
        ("albumType", "broadcast") => "Broadcast".into(),
        ("albumType", "other") => "Other".into(),
        _ => fallback.to_owned(),
    }
}
fn st(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_owned()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn stack() -> Div {
    div().flex().flex_col().gap(px(8.))
}
fn line() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}
impl Panel {
    fn button(
        &self,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: &'static str,
        args: Value,
        enabled: bool,
        selected: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let id = id.into();
        let label = label.into();
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let handle = w
            .use_keyed_state(format!("gb-f-{id}"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let name = action == "selectEntity" || action == "selectGenre" && args[0].is_object();
        let result = action == "selectEntity";
        let mark = id.clone();
        let key = args.clone();
        let mut b = div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .min_h(px(30.))
            .flex()
            .items_center()
            .py(px(4.))
            .px(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(if selected {
                p.primary.opacity(0.55)
            } else {
                gpui::transparent_black()
            })
            .bg(p.primary.opacity(if selected { 0.23 } else { 0.10 }))
            .text_size(px(13.))
            .text_color(p.fg);
        if name {
            let (main, sub) = if result {
                (
                    st(&args[0], "title"),
                    args[0]["artist"]
                        .as_str()
                        .filter(|a| !a.is_empty())
                        .unwrap_or(l(locale, "未知艺人", "Unknown Artist"))
                        .to_owned(),
                )
            } else {
                (st(&args[0], "name"), st(&args[0], "nameEn"))
            };
            b = b
                .w_full()
                .flex_col()
                .items_start()
                .gap(px(3.))
                .py(px(if result { 2. } else { 6. }))
                .when(result, |v| {
                    v.bg(if selected {
                        p.primary.opacity(0.22)
                    } else {
                        gpui::transparent_black()
                    })
                    .px(px(0.))
                    .aria_expanded(selected)
                })
                .child(div().font_weight(FontWeight::SEMIBOLD).child(main))
                .child(
                    div()
                        .text_color(p.fg.opacity(0.70))
                        .text_size(px(12.))
                        .child(sub),
                );
        } else {
            b = b.child(label)
        }
        if enabled {
            b = b
                .tab_stop(true)
                .track_focus(&handle)
                .cursor_pointer()
                .focus_visible(move |s| s.border_color(p.primary))
                .hover(move |s| s.bg(p.primary.opacity(0.2)))
                .on_click(cx.listener(move |p, _, _, cx| p.act(action, args.clone(), cx)))
                .on_key_down(cx.listener(move |p, e: &gpui::KeyDownEvent, _, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        p.act(action, key.clone(), cx);
                        cx.stop_propagation()
                    }
                }));
        } else {
            b = b.opacity(0.46)
        }
        div()
            .flex()
            .when(name, |v| v.flex_1().min_w(px(66.)))
            .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(mark.clone(), b, cx))
            .child(b)
            .into_any_element()
    }
    fn search(
        &self,
        i: usize,
        label: String,
        placeholder: &'static str,
        button: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = ["gb-tree-input", "gb-results-input", "gb-facet-input"][i];
        let action = ["searchTree", "setFilters", "searchFacets"][i];
        let ready = self.frame["ready"] == true;
        let h = w
            .use_keyed_state(format!("{id}-focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let a = cx.entity().downgrade();
        let submit = a.clone();
        let query = |s: &str| {
            if i == 1 {
                json!([{"search":s}])
            } else {
                json!([s])
            }
        };
        let input = BohrInput::new(id, self.edits[i].clone())
            .w_full()
            .h(px(34.))
            .max_length(512)
            .font_size(13.)
            .placeholder(placeholder)
            .disabled(!ready)
            .track_focus(h)
            .on_change(move |s, _, cx| {
                let _ = a.update(cx, |p, cx| {
                    p.edits[i] = s;
                    cx.notify()
                });
            })
            .on_submit(move |value, _, cx| {
                let _ = submit.update(cx, |p, cx| {
                    p.act(
                        action,
                        if i == 1 {
                            json!([{"search":value}])
                        } else {
                            json!([value])
                        },
                        cx,
                    )
                });
            });
        line()
            .items_end()
            .child(
                stack()
                    .flex_1()
                    .min_w(px(100.))
                    .text_size(px(12.))
                    .child(label)
                    .child(
                        div()
                            .w_full()
                            .on_children_prepainted(move |b, _, cx| {
                                twilight_ui::audit::record(id.into(), b, cx)
                            })
                            .child(input),
                    ),
            )
            .child(self.button(
                format!("{id}-submit"),
                button,
                action,
                query(&self.edits[i]),
                ready,
                false,
                w,
                cx,
            ))
    }
    fn select(
        &self,
        id: &'static str,
        caption: &'static str,
        current: &str,
        options: Vec<SelectOption>,
        action: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let vg = cx.entity().downgrade();
        let a = vg.clone();
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let unavailable = if action == "setProviderPreference"
            && list(&self.frame["state"]["page"]["providers"])
                .iter()
                .filter(|v| v.as_str() != Some("local"))
                .count()
                > 128
        {
            vec!["streaming".into()]
        } else {
            vec![]
        };
        line().child(caption).child(
            BohrSelect::new(id, current.to_owned(), options)
                .disabled_options(unavailable)
                .w(px(142.))
                .compact_surface(p.card_bg, p.fg, p.card_border)
                .open(self.menu == id)
                .disabled(
                    self.frame["ready"] != true
                        || (action == "setProviderPreference"
                            && !self.frame["state"]["playingId"].is_null()),
                )
                .on_toggle(move |open, _, cx| {
                    let _ = vg.update(cx, |p, cx| {
                        p.menu = if open { id.into() } else { String::new() };
                        cx.notify()
                    });
                })
                .on_select(move |s, _, cx| {
                    let _ = a.update(cx, |p, cx| {
                        p.act(
                            action,
                            if action == "setFilters" {
                                json!([{"source":s.as_ref()}])
                            } else if action == "chooseDimension" && s.is_empty() {
                                json!([null])
                            } else {
                                json!([s.as_ref()])
                            },
                            cx,
                        )
                    });
                }),
        )
    }
    fn pager(
        &self,
        id: &'static str,
        label: &'static str,
        page: &Value,
        action: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let total = page["total"].as_u64().unwrap_or(0);
        let start = page["offset"].as_u64().unwrap_or(0);
        let end = start + list(&page["items"]).len() as u64;
        let ready = self.frame["ready"] == true;
        line()
            .justify_between()
            .child(self.button(
                format!("gb-{id}-prev"),
                match locale {
                    UiLocale::ZhCn => format!("上一页{label}"),
                    UiLocale::EnUs => format!("Previous {label}"),
                },
                action,
                json!([start.saturating_sub(20)]),
                ready && start > 0,
                false,
                w,
                cx,
            ))
            .child(format!("{}–{end} / {total}", start + 1))
            .child(self.button(
                format!("gb-{id}-next"),
                match locale {
                    UiLocale::ZhCn => format!("下一页{label}"),
                    UiLocale::EnUs => format!("Next {label}"),
                },
                action,
                json!([start + 20]),
                ready && end < total,
                false,
                w,
                cx,
            ))
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let s = &self.frame["state"];
        let labels = &self.frame["labels"];
        let ready = self.frame["ready"] == true;
        let busy = self.frame["busy"] == true;
        let can = self.frame["canEdit"] == true;
        let heading = |v: String| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(16.))
                .child(v)
        };
        let note = |v: String| {
            div()
                .text_color(p.fg.opacity(0.72))
                .text_size(px(12.))
                .child(v)
        };
        let section = || stack().min_w(px(0.));
        let mut root = stack()
            .w_full()
            .rounded(px(14.))
            .bg(p.card_bg)
            .border_1()
            .border_color(p.card_border)
            .px(px(20.))
            .py(px(16.))
            .text_color(p.fg)
            .text_size(px(13.))
            .child(
                line()
                    .justify_between()
                    .mb(px(8.))
                    .pb(px(12.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(
                        stack()
                            .child(heading(l(locale, "按分类探索", "Explore by Genre").into()))
                            .child(note(
                                l(
                                    locale,
                                    "同一首歌或专辑的多个来源合并显示，数量按条目去重。",
                                    "Multiple sources of the same track or album are merged; counts are deduplicated by item.",
                                )
                                .into(),
                            )),
                    )
                    .child(self.button(
                        "gb-refresh",
                        l(locale, "重新读取结果", "Reload results"),
                        "refresh",
                        json!([]),
                        !busy && s["playingId"].is_null(),
                        false,
                        w,
                        cx,
                    )),
            );
        if !self.vm_error.is_empty() {
            return root.child(div().text_color(p.danger).child(self.vm_error.clone()));
        }
        for k in ["error", "notice"] {
            if let Some(m) = s[k].as_str().filter(|m| !m.is_empty()) {
                root = root.child(
                    div()
                        .text_color(if k == "error" { p.danger } else { p.fg })
                        .child(m.to_owned()),
                );
            }
        }
        let narrow = w.viewport_size().width < px(760.);
        let mut tree = section()
            .when(!narrow, |d| {
                d.w(px(320.))
                    .pr(px(20.))
                    .border_r_1()
                    .border_color(p.card_border)
                    .flex_shrink_0()
            })
            .when(narrow, |d| d.w_full())
            .child(self.search(
                0,
                l(locale, "查找流派", "Find genres").into(),
                l(locale, "名称或英文名", "Name or English name"),
                l(locale, "查找流派", "Find"),
                w,
                cx,
            ));
        let mut crumbs = line()
            .my(px(4.))
            .py(px(6.))
            .px(px(10.))
            .rounded(px(8.))
            .bg(p.primary.opacity(0.06))
            .child(self.button(
                "gb-root",
                l(locale, "根流派", "Root genres"),
                "browseTree",
                json!([null]),
                ready,
                false,
                w,
                cx,
            ));
        for (i, c) in list(&s["breadcrumbs"]).iter().enumerate() {
            crumbs = crumbs.child("/").child(self.button(
                format!("gb-crumb-{i}"),
                st(c, "name"),
                "breadcrumb",
                json!([i]),
                ready,
                false,
                w,
                cx,
            ));
        }
        if !st(s, "treeSearch").is_empty() {
            crumbs = crumbs.child(l(locale, "/ 全层级查找", "/ All levels"))
        }
        tree = tree.child(crumbs).child(self.button(
            "gb-all-genres",
            l(locale, "全部流派", "All genres"),
            "selectGenre",
            json!([null]),
            ready,
            s["selectedGenre"].is_null(),
            w,
            cx,
        ));
        if s["loadingTree"] == true {
            tree = tree.child(note(l(locale, "正在读取流派…", "Loading genres…").into()))
        }
        if s["tree"]["total"] == 0 {
            tree = tree.child(note(
                l(locale, "此层级暂无流派。", "No genres at this level.").into(),
            ))
        }
        for node in list(&s["tree"]["items"]) {
            let id = st(node, "id");
            let mut row = line().child(self.button(
                format!("gb-genre-{id}"),
                format!("{} · {}", st(node, "name"), st(node, "nameEn")),
                "selectGenre",
                json!([node]),
                ready,
                s["selectedGenre"]["id"] == id,
                w,
                cx,
            ));
            if node["childCount"].as_u64().unwrap_or(0) > 0 {
                row = row.child(self.button(
                    format!("gb-down-{id}"),
                    match locale {
                        UiLocale::ZhCn => format!("子类 {} →", node["childCount"]),
                        UiLocale::EnUs => format!("Sub {} →", node["childCount"]),
                    },
                    "browseTree",
                    json!([node]),
                    ready,
                    false,
                    w,
                    cx,
                ));
            }
            if s["evidenceTarget"].is_object() {
                row = row.child(self.button(
                    format!("gb-add-{id}"),
                    l(locale, "加入人工分类", "Add manual genre"),
                    "addGenre",
                    json!([node]),
                    can && s["draftGenreIds"].is_array()
                        && list(&s["draftGenreIds"]).len() < 200
                        && !list(&s["draftGenreIds"]).iter().any(|g| g == &id),
                    false,
                    w,
                    cx,
                ));
            }
            tree = tree.child(
                row.px(px(8.))
                    .py(px(9.))
                    .border_b_1()
                    .border_color(p.card_border),
            );
        }
        if s["tree"]["total"].as_u64().unwrap_or(0) > 20 {
            tree = tree.child(self.pager(
                "tree",
                l(locale, "流派", "genres"),
                &s["tree"],
                "treePage",
                w,
                cx,
            ))
        }
        let mut options = vec![SelectOption::new("", l(locale, "全部来源", "All sources"))];
        for v in list(&s["page"]["providers"])
            .iter()
            .filter_map(Value::as_str)
        {
            options.push(SelectOption::new(
                v.to_owned(),
                if v == "local" {
                    l(locale, "本地", "Local").into()
                } else {
                    v.to_owned()
                },
            ));
        }
        let mut results = section()
            .flex_1()
            .when(narrow, |d| d.w_full())
            .child(
                line()
                    .justify_between()
                    .p(px(10.))
                    .bg(p.fg.opacity(0.035))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.card_border)
                    .child(
                        line()
                            .gap(px(4.))
                            .child(self.button(
                                "gb-kind-recording",
                                l(locale, "歌曲", "Tracks"),
                                "setFilters",
                                json!([{"kind":"recording"}]),
                                ready,
                                s["kind"] == "recording",
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "gb-kind-release",
                                l(locale, "专辑", "Albums"),
                                "setFilters",
                                json!([{"kind":"release"}]),
                                ready,
                                s["kind"] == "release",
                                w,
                                cx,
                            )),
                    )
                    .child(self.button(
                        "gb-descendants",
                        if s["includeDescendants"] == true {
                            l(locale, "☑ 包含子流派", "☑ Include subgenres")
                        } else {
                            l(locale, "☐ 包含子流派", "☐ Include subgenres")
                        },
                        "setFilters",
                        json!([{"includeDescendants":s["includeDescendants"]!=true}]),
                        ready && !s["selectedGenre"].is_null(),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.select(
                        "gb-source",
                        l(locale, "来源", "Source"),
                        &st(s, "source"),
                        options,
                        "setFilters",
                        cx,
                    )),
            )
            .child(
                self.search(
                    1,
                    if s["kind"] == "release" {
                        l(locale, "查找专辑", "Find albums")
                    } else {
                        l(locale, "查找歌曲", "Find tracks")
                    }
                    .into(),
                    l(locale, "名称或艺人", "Title or artist"),
                    l(locale, "查找音乐", "Search"),
                    w,
                    cx,
                ),
            );
        let mut dims = vec![SelectOption::new(
            "",
            l(locale, "选择分类维度", "Select dimension"),
        )];
        for k in [
            "language",
            "region",
            "projectYear",
            "releaseYear",
            "albumType",
            "versionAttribute",
            "format",
            "bitDepth",
            "sampleRate",
            "management",
        ] {
            dims.push(SelectOption::new(
                k,
                dim_label(k, labels["dimensions"][k].as_str().unwrap_or(k), locale),
            ));
        }
        results = results.child(self.select(
            "gb-dimension",
            l(locale, "进一步筛选", "Filter further"),
            &st(s, "facetDimension"),
            dims,
            "chooseDimension",
            cx,
        ));
        for (i, f) in list(&s["filters"]).iter().enumerate() {
            let filter_label = if locale.is_en() {
                let dim = st(f, "dimension");
                let dim_text = dim_label(&dim, &dim, locale);
                let vals = list(&f["values"])
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|v| {
                        let raw = match dim.as_str() {
                            "bitDepth" => format!("{v}-bit"),
                            "sampleRate" => v
                                .parse::<f64>()
                                .ok()
                                .filter(|n| n.is_finite() && *n >= 1000.)
                                .map_or_else(|| format!("{v} Hz"), |n| format!("{} kHz", n / 1000.)),
                            _ => v.to_owned(),
                        };
                        facet_value_label(&dim, v, &raw, locale)
                    })
                    .collect::<Vec<_>>()
                    .join(" / ");
                format!("{dim_text}: {vals}")
            } else {
                labels["filters"][i].as_str().unwrap_or("").to_owned()
            };
            results = results.child(self.button(
                format!("gb-remove-filter-{i}"),
                format!("{filter_label} ×"),
                "removeFilter",
                json!([f["dimension"]]),
                ready,
                false,
                w,
                cx,
            ))
        }
        if s["facetDimension"].is_string() {
            let dim = st(s, "facetDimension");
            let f = &s["facets"];
            results = results.child(self.search(
                2,
                l(locale, "查找分类值", "Find values").into(),
                l(locale, "查找当前维度的值", "Search values in dimension"),
                l(locale, "查找分类值", "Find"),
                w,
                cx,
            ));
            if s["loadingFacets"] == true {
                results = results.child(note(l(locale, "正在读取分类值…", "Loading values…").into()))
            }
            if let Some(msg) = f["reason"].as_str() {
                results = results.child(note(msg.into()))
            }
            if f["total"] == 0 {
                results = results.child(note(
                    l(
                        locale,
                        "当前条件下没有分类值。",
                        "No values match the current criteria.",
                    )
                    .into(),
                ))
            }
            for (i, item) in list(&f["items"]).iter().enumerate() {
                let v = &item["value"];
                let selected = list(&s["facetDraft"]).contains(v);
                let val_str = v.as_str().unwrap_or("");
                let lbl = facet_value_label(&dim, val_str, &st(item, "label"), locale);
                results = results.child(self.button(
                    format!("gb-facet-{i}"),
                    format!(
                        "{} {lbl} · {}",
                        if selected { "☑" } else { "☐" },
                        item["count"]
                    ),
                    "toggleFacet",
                    json!([v]),
                    ready,
                    selected,
                    w,
                    cx,
                ));
            }
            if f["total"].as_u64().unwrap_or(0) > 20 {
                results = results.child(self.pager(
                    "facet",
                    l(locale, "分类值", "values"),
                    f,
                    "facetsPage",
                    w,
                    cx,
                ))
            }
            let mut drafts = line();
            for (i, v) in list(&s["facetDraft"]).iter().enumerate() {
                let val_str = v.as_str().unwrap_or("");
                let disp = facet_value_label(&dim, val_str, val_str, locale);
                drafts = drafts.child(self.button(
                    format!("gb-facet-draft-{i}"),
                    format!("{disp} ×"),
                    "removeFacetDraft",
                    json!([v]),
                    ready,
                    false,
                    w,
                    cx,
                ))
            }
            results = results.child(drafts).child(self.button(
                "gb-apply",
                if list(&s["facetDraft"]).is_empty() {
                    l(locale, "清除此维度条件", "Clear dimension filter")
                } else {
                    l(locale, "应用所选条件", "Apply selected filters")
                },
                "applyFacets",
                json!([]),
                ready,
                false,
                w,
                cx,
            ));
        }
        let page = &s["page"];
        if s["loadingPage"] == true {
            results = results.child(note(
                l(locale, "正在读取音乐条目…", "Loading music items…").into(),
            ))
        } else if page.is_object() {
            results = results.child(
                line()
                    .mt(px(14.))
                    .pb(px(8.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .justify_between()
                    .child(
                        div().font_weight(FontWeight::SEMIBOLD).child(
                            s["selectedGenre"]["name"]
                                .as_str()
                                .unwrap_or(l(locale, "全部音乐", "All Music"))
                                .to_owned(),
                        ),
                    )
                    .child(note(format!(
                        "{} {}",
                        page["total"],
                        if s["kind"] == "release" {
                            l(locale, "张专辑", "albums")
                        } else {
                            l(locale, "首歌曲", "tracks")
                        }
                    ))),
            );
            if page["total"] == 0 {
                results = results.child(note(
                    l(
                        locale,
                        "当前条件下没有音乐条目。",
                        "No music items match the current criteria.",
                    )
                    .into(),
                ))
            }
        }
        for (i, item) in list(&page["items"]).iter().enumerate() {
            let summary = genre_names(&item["genres"], locale);
            let cls_key = st(item, "classification");
            let cls_label = class_label(
                &cls_key,
                st(&labels["classification"], &cls_key).as_str(),
                locale,
            );
            results = results.child(
                stack()
                    .py(px(6.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(self.button(
                        format!("gb-item-{i}"),
                        format!("{} · {}", st(item, "title"), st(item, "artist")),
                        "selectEntity",
                        json!([item]),
                        ready,
                        s["selectedEntity"]["id"] == item["id"],
                        w,
                        cx,
                    ))
                    .child(
                        line()
                            .justify_between()
                            .child(note(if summary.is_empty() {
                                l(locale, "暂无流派", "No genres").into()
                            } else {
                                summary
                            }))
                            .child(note(match locale {
                                UiLocale::ZhCn => {
                                    format!("{cls_label} · {} 个库内来源", item["sourceCount"])
                                }
                                UiLocale::EnUs => {
                                    format!("{cls_label} · {} library sources", item["sourceCount"])
                                }
                            })),
                    ),
            );
        }
        if page["total"].as_u64().unwrap_or(0) > 20 {
            results = results.child(self.pager(
                "page",
                l(locale, "音乐", "items"),
                page,
                "page",
                w,
                cx,
            ))
        }
        if s["selectedEntity"].is_object() {
            results = results.child(
                self.members(
                    stack()
                        .p(px(14.))
                        .mt(px(10.))
                        .rounded(px(12.))
                        .bg(p.fg.opacity(0.035))
                        .border_1()
                        .border_color(p.card_border),
                    w,
                    cx,
                ),
            )
        }
        if s["evidenceTarget"].is_object() {
            results = self.evidence(results, w, cx)
        }
        root.child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(24.))
                .when(narrow, |d| d.flex_col())
                .child(tree)
                .child(results),
        )
    }
}

impl Panel {
    fn members(&self, mut root: Div, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let s = &self.frame["state"];
        let labels = &self.frame["labels"];
        let ready = self.frame["ready"] == true;
        let playing = !s["playingId"].is_null();
        let page = &s["members"];
        let note = |v: String| {
            div()
                .text_color(p.fg.opacity(0.72))
                .text_size(px(12.))
                .child(v)
        };
        root = root.child(
            line()
                .justify_between()
                .pt(px(12.))
                .border_t_1()
                .border_color(p.card_border)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.))
                        .child(st(&s["selectedEntity"], "title")),
                )
                .when(page.is_object(), |r| {
                    r.child(note(match locale {
                        UiLocale::ZhCn => format!("{} 个符合条件的库内来源", page["total"]),
                        UiLocale::EnUs => format!("{} matching library sources", page["total"]),
                    }))
                }),
        );
        if s["loadingMembers"] == true {
            root = root.child(note(l(locale, "正在读取来源…", "Loading sources…").into()))
        } else if page["total"] == 0 {
            root = root.child(note(
                l(
                    locale,
                    "此条目在当前条件下没有库内来源。",
                    "No library sources for this item under current filters.",
                )
                .into(),
            ))
        }
        if let Some(error) = s["playError"].as_str().filter(|e| !e.is_empty()) {
            root = root.child(div().text_color(p.danger).child(error.to_owned()));
        }
        let mut opts = vec![
            SelectOption::new("default", l(locale, "默认顺序", "Default order")),
            SelectOption::new("local", l(locale, "本地优先", "Local first")),
        ];
        opts.push(SelectOption::new(
            "streaming",
            l(locale, "流媒体优先", "Streaming first"),
        ));
        root = root.child(self.select(
            "gb-preference",
            l(locale, "统一播放的来源顺序", "Unified playback source order"),
            &st(s, "providerPreference"),
            opts,
            "setProviderPreference",
            cx,
        ));
        let result = &s["unifiedResult"];
        if result.is_object() {
            root = root.child(note(if result["status"] == "played" {
                l(
                    locale,
                    "已按偏好选择等价来源",
                    "Equivalent source selected by preference",
                )
                .into()
            } else {
                l(
                    locale,
                    "当前范围内没有可用的等价来源",
                    "No playable equivalent source in current scope",
                )
                .into()
            }));
            for attempt in list(&result["attempts"]) {
                let provider = st(attempt, "provider");
                let name = list(&page["items"])
                    .iter()
                    .find(|m| m["sourceId"] == attempt["sourceId"])
                    .and_then(|m| m["title"].as_str())
                    .unwrap_or(l(locale, "等价来源", "Equivalent source"));
                let status = if attempt["status"] == "selected" {
                    l(locale, "正在播放", "Playing")
                } else {
                    attempt["message"]
                        .as_str()
                        .unwrap_or(l(locale, "不可用", "Unavailable"))
                };
                let p_name = prov_label(
                    &provider,
                    labels["providers"][&provider]
                        .as_str()
                        .unwrap_or(&provider),
                    locale,
                );
                let sep = l(locale, "：", ": ");
                root = root.child(
                    div()
                        .py(px(6.))
                        .border_b_1()
                        .border_color(p.card_border)
                        .child(format!("{p_name} · {name}{sep}{status}")),
                );
            }
        }
        for (i, m) in list(&page["items"]).iter().enumerate() {
            let provider = st(m, "provider");
            let p_name = prov_label(
                &provider,
                labels["providers"][&provider]
                    .as_str()
                    .unwrap_or(&provider),
                locale,
            );
            let title = format!("{p_name} · {}", st(m, "title"));
            let facts = |c: &Value, none: &str| {
                let orig = st(c, "origin");
                format!(
                    "{} · {}",
                    {
                        let g = genre_names(&c["genres"], locale);
                        if g.is_empty() { none.into() } else { g }
                    },
                    origin_label(&orig, labels["origins"][&orig].as_str().unwrap_or(""), locale)
                )
            };
            let avail_key = st(m, "availability");
            let avail_text = avail_label(
                &avail_key,
                st(&labels["availability"], &avail_key).as_str(),
                locale,
            );
            let mut item = stack()
                .mt(px(4.))
                .p(px(9.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    line()
                        .justify_between()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(note(avail_text)),
                )
                .child(note(format!(
                    "{}{}",
                    l(locale, "歌曲：", "Track: "),
                    facts(&m["sourceClassification"], l(locale, "暂无流派", "No genres"))
                )));
            if m["collectionClassification"].is_object() {
                item = item.child(note(format!(
                    "{}{}",
                    l(locale, "专辑：", "Album: "),
                    facts(
                        &m["collectionClassification"],
                        l(locale, "暂无直接分类", "No direct genres")
                    )
                )))
            }
            let mut actions = line()
                .child(self.button(
                    format!("gb-play-{i}"),
                    if s["playingId"] == m["sourceId"] {
                        l(locale, "正在准备此来源…", "Preparing source…")
                    } else {
                        l(locale, "播放此来源", "Play source")
                    },
                    "play",
                    json!([m]),
                    ready && !playing && m["availability"] != "missing",
                    false,
                    w,
                    cx,
                ))
                .child(self.button(
                    format!("gb-unified-{i}"),
                    l(locale, "按偏好选源播放", "Play by preference"),
                    "playUnified",
                    json!([m]),
                    ready && !playing,
                    false,
                    w,
                    cx,
                ))
                .child(self.button(
                    format!("gb-evidence-{i}"),
                    l(locale, "歌曲分类出处", "Track genre provenance"),
                    "showEvidence",
                    json!([m]),
                    ready,
                    false,
                    w,
                    cx,
                ));
            if m["collectionTarget"].is_object() {
                actions = actions.child(self.button(
                    format!("gb-collection-{i}"),
                    l(locale, "专辑分类出处", "Album genre provenance"),
                    "showEvidence",
                    json!([m, true]),
                    ready,
                    false,
                    w,
                    cx,
                ))
            }
            root = root.child(item.child(actions));
        }
        if page["total"].as_u64().unwrap_or(0) > 20 {
            root = root.child(self.pager(
                "members",
                l(locale, "来源", "sources"),
                page,
                "membersPage",
                w,
                cx,
            ))
        }
        root
    }
    fn evidence(&self, root: Div, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let locale = ActiveLocaleState::current(cx);
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let s = &self.frame["state"];
        let e = &s["evidence"];
        let can = self.frame["canEdit"] == true;
        let muted = |v: String| {
            div()
                .text_size(px(12.))
                .text_color(p.fg.opacity(0.72))
                .child(v)
        };
        let ev_label_raw = st(s, "evidenceLabel");
        let ev_label = if locale.is_en() {
            let ev_label = ev_label_raw
                .replacen("本地 · ", "Local · ", 1)
                .replace(" · 专辑分类", " · Album genres")
                .replace(" · 歌曲分类", " · Track genres");
            ev_label
        } else {
            ev_label_raw
        };
        let mut card = stack()
            .mt(px(12.))
            .p(px(14.))
            .border_1()
            .border_color(p.card_border)
            .rounded(px(10.))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ev_label),
            );
        if s["loadingEvidence"] == true {
            card = card.child(muted(
                l(locale, "正在读取分类出处…", "Loading provenance…").into(),
            ))
        }
        if e.is_object() {
            let sel = &e["selection"];
            let orig = st(sel, "origin");
            let orig_text = origin_label(
                &orig,
                self.frame["labels"]["origins"][&orig]
                    .as_str()
                    .unwrap_or(""),
                locale,
            );
            card = card.child(muted(format!(
                "{}{orig_text}{}",
                l(locale, "当前使用：", "Currently using: "),
                if sel["override"] == json!([]) {
                    l(locale, " · 已明确清空", " · Explicitly cleared")
                } else {
                    ""
                }
            )));
        }
        if s["draftGenreIds"].is_array() {
            let mut editor = stack()
                .p(px(12.))
                .bg(p.card_bg)
                .rounded(px(8.))
                .border_1()
                .border_color(p.card_border)
                .child(l(
                    locale,
                    "人工流派仅作用于上方目标。在流派列表中点“加入人工分类”，可选择多个流派。",
                    "Manual genres apply only to the target above. Click \"Add manual genre\" in the genre list to select multiple genres.",
                ));
            let mut tags = line();
            for (i, g) in list(&s["draftGenreIds"]).iter().enumerate() {
                let id = g.as_str().unwrap_or("");
                tags = tags.child(self.button(
                    format!("gb-draft-remove-{i}"),
                    format!("{} ×", s["draftNames"][id].as_str().unwrap_or(id)),
                    "removeGenre",
                    json!([id]),
                    can,
                    false,
                    w,
                    cx,
                ));
            }
            editor = editor.child(tags);
            if list(&s["draftGenreIds"]).is_empty() {
                editor = editor.child(muted(
                    l(
                        locale,
                        "人工集合为空，保存后将明确不使用任何流派。",
                        "Manual list is empty; saving will explicitly clear all genres.",
                    )
                    .into(),
                ))
            }
            if self.frame["ready"] == true && !can {
                editor = editor.child(muted(
                    l(
                        locale,
                        "请在当前来源页重新选择分类目标后保存。",
                        "Reselect the classification target on the current source page before saving.",
                    )
                    .into(),
                ))
            }
            card = card.child(
                editor.child(
                    line()
                        .child(self.button(
                            "gb-save-override",
                            l(locale, "保存人工流派", "Save manual genres"),
                            "saveOverride",
                            json!([]),
                            can,
                            false,
                            w,
                            cx,
                        ))
                        .child(self.button(
                            "gb-clear-override",
                            l(locale, "明确清空流派", "Clear genres"),
                            "clearOverride",
                            json!([]),
                            can,
                            false,
                            w,
                            cx,
                        ))
                        .child(self.button(
                            "gb-reset-override",
                            l(locale, "恢复自动分类", "Restore auto classification"),
                            "resetOverride",
                            json!([]),
                            can,
                            false,
                            w,
                            cx,
                        )),
                ),
            );
        }
        for a in list(&e["items"]) {
            let tokens = list(&a["values"])
                .iter()
                .map(|v| {
                    format!(
                        "{}{}",
                        st(v, "value"),
                        if v["ignored"] == true {
                            l(locale, "（已忽略）", " (Ignored)")
                        } else if v["genreId"].is_null() {
                            l(locale, "（未映射）", " (Unmapped)")
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" · ");
            card = card.child(
                stack()
                    .py(px(5.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(format!("{} · {}", st(a, "provider"), st(a, "provenance")))
                    .child(muted(tokens)),
            );
        }
        if e["total"] == 0 {
            card = card.child(muted(
                l(locale, "没有原始分类证据。", "No raw genre evidence.").into(),
            ))
        }
        if e["total"].as_u64().unwrap_or(0) > 20 {
            card = card.child(self.pager(
                "evidence",
                l(locale, "出处", "provenance"),
                e,
                "evidencePage",
                w,
                cx,
            ))
        }
        root.child(card)
    }
}

fn genre_names(g: &Value, locale: UiLocale) -> String {
    let mut text = list(&g["items"])
        .iter()
        .map(|item| st(item, "name"))
        .collect::<Vec<_>>()
        .join(l(locale, "、", ", "));
    if g["truncated"] == true {
        text.push_str(&match locale {
            UiLocale::ZhCn => format!(" · 共 {} 类", g["total"]),
            UiLocale::EnUs => format!(" · {} total", g["total"]),
        })
    }
    text
}
