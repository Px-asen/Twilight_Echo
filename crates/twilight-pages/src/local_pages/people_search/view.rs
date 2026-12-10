use super::*;
use css::Component::{Panel as Detail, Search};

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let mut root = div()
            .id("people-search")
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .role(Role::Group)
            .aria_label(l(
                locale,
                "统一搜索的人物与作品",
                "Unified People & Works Search",
            ))
            .when(self.selected.is_empty(), |e| {
                e.track_scroll(&self.scroll)
                    .max_h(px(340.))
                    .overflow_y_scroll()
            });
        if !self.inline_reference {
            root = root.child(
                Search.surface(
                    div()
                        .w_full()
                        .child(Search.text("h3", &[], l(locale, "人物与作品", "People & Works")))
                        .child(
                            Search.surface(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(l(locale, "范围", "Scope"))
                                    .child(self.select("people-scope", cx)),
                                "label",
                                &[],
                            ),
                        ),
                    "header",
                    &[],
                ),
            );
            if !self.error.is_empty() {
                root = root.child(
                    Search
                        .surface(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(self.error.clone())
                                .child(self.button(
                                    "people-retry".into(),
                                    l(locale, "重新读取", "Reload").into(),
                                    Action::Retry,
                                    true,
                                    false,
                                    cx,
                                )),
                            "p",
                            &[],
                        )
                        .css_attribute("role", "alert"),
                );
            } else if self.page.is_null() {
                root = root.child(
                    Search
                        .text(
                            "p",
                            &[],
                            l(locale, "正在查找人物与作品…", "Searching people & works…"),
                        )
                        .css_attribute("role", "status"),
                );
            } else if count(&self.page["total"]) == 0 {
                root = root.child(Search.text(
                    "p",
                    &[],
                    if self.scope == "library" {
                        l(
                            locale,
                            "暂无匹配的库内人物或作品。",
                            "No matching people or works in library.",
                        )
                    } else {
                        l(
                            locale,
                            "暂无匹配的已保存人物或作品。",
                            "No matching saved people or works.",
                        )
                    },
                ));
            } else {
                let mut list = div().w_full();
                for (i, item) in self.page["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let id = txt(item, "id");
                    let sources = if item["inLibrary"] == true {
                        if locale.is_en() {
                            format!("{} library sources", item["sourceCount"])
                        } else {
                            format!("库内 {} 个来源", item["sourceCount"])
                        }
                    } else {
                        l(locale, "仅目录缓存", "Catalog Cache Only").into()
                    };
                    list = list.child(Search.surface(
                        div().child(self.button_parts(
                            format!("people-item-{i}"),
                            txt(item, "title").into(),
                            Some(format!(
                                "· {} · {sources}",
                                label(txt(item, "kind"), locale)
                            )),
                            Action::Pick(id.into(), false),
                            !self.loading,
                            self.selected == id,
                            cx,
                        )),
                        "li",
                        &[],
                    ));
                }
                root = root.child(Search.surface(list, "ul", &[]));
                if count(&self.page["total"]) > 10 {
                    root = root.child(self.pagination(&self.page, false, cx));
                }
            }
        }
        if !self.selected.is_empty() {
            if !self.inline_reference {
                root = root.child(div().flex().child(self.button(
                    "people-collapse".into(),
                    l(locale, "收起详情", "Collapse Details").into(),
                    Action::Close,
                    true,
                    false,
                    cx,
                )));
            }
            root = root.child(self.detail_view(w, cx));
        }
        let contents = if self.inline_reference {
            div()
                .id("people-reference")
                .w_full()
                .child(root)
                .into_any_element()
        } else {
            Search
                .surface(root, "section", &["exploration-search"])
                .css_attribute("aria-busy", if self.loading { "true" } else { "false" })
                .into_any_element()
        };
        css::Root {
            element: div()
                .flex_none()
                .w_full()
                .when(self.selected.is_empty(), |e| {
                    e.on_children_prepainted(|b, _, cx| {
                        twilight_ui::audit::record("people-card-bounds".into(), b, cx)
                    })
                })
                .child(contents)
                .into_any_element(),
        }
    }
}

impl Panel {
    fn detail_view(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let locale = ActiveLocaleState::current(cx);
        let anchor = ScrollAnchor::for_handle(self.host_scroll.clone());
        if !self.card.is_null() && std::mem::take(&mut self.reveal_card) {
            let anchor = anchor.clone();
            w.on_next_frame(move |w, cx| anchor.scroll_to(w, cx));
        }
        let st = &self.detail_frame["state"];
        let ready = self.detail_frame["ready"] == true;
        let mut actions = div();
        if st["trail"].as_array().is_some_and(|a| !a.is_empty()) {
            actions = actions.child(self.button(
                "people-back".into(),
                l(locale, "返回上一层", "Back").into(),
                Action::Back,
                st["saving"] != true,
                false,
                cx,
            ));
        }
        actions = actions.child(self.button(
            "people-card-retry".into(),
            l(locale, "重新读取关系", "Reload Relations").into(),
            Action::View("refresh", json!([])),
            st["loading"] != true && st["saving"] != true,
            false,
            cx,
        ));
        let mut detail = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("people-detail-anchor")
                    .absolute()
                    .top(px(-44.))
                    .left_0()
                    .size(px(1.))
                    .anchor_scroll(Some(anchor)),
            )
            .child(
                Detail.surface(
                    div()
                        .w_full()
                        .child(Detail.text("h3", &[], l(locale, "人物与作品", "People & Works")))
                        .child(Detail.surface(actions, "div", &["actions"])),
                    "header",
                    &[],
                ),
            );
        for (field, message) in [
            (
                "loading",
                l(locale, "正在读取人物与作品关系…", "Loading relations…"),
            ),
            (
                "saving",
                l(locale, "正在保存人工演绎…", "Saving performance…"),
            ),
            (
                "blocked",
                l(
                    locale,
                    "关系或音乐库已变化，请重新读取；编辑内容已保留。",
                    "Relations or library changed. Please reload; your edits are preserved.",
                ),
            ),
        ] {
            if st[field] == true {
                detail = detail.child(
                    Detail
                        .text("p", &[], message)
                        .css_attribute("role", "status"),
                );
            }
        }
        if !self.card_error.is_empty() {
            detail = detail.child(
                Detail
                    .text("p", &[], self.card_error.clone())
                    .css_attribute("role", "alert"),
            );
        }
        if !txt(st, "notice").is_empty() {
            detail = detail.child(
                Detail
                    .text("p", &[], txt(st, "notice").to_owned())
                    .css_attribute("role", "status"),
            );
        }
        if !self.card.is_null() && self.card["detail"]["entity"].is_null() {
            detail = detail.child(Detail.text(
                "p",
                &[],
                l(
                    locale,
                    "此明确引用尚无已缓存的关系资料。",
                    "No cached relation data for this reference yet.",
                ),
            ));
        }
        if !self.card["detail"]["entity"].is_null() {
            let entity = &self.card["detail"]["entity"];
            let source_count = if entity["inLibrary"] == true {
                if locale.is_en() {
                    format!("{} library sources", entity["sourceCount"])
                } else {
                    format!("{} 个实际库内来源", entity["sourceCount"])
                }
            } else {
                l(
                    locale,
                    "外部目录缓存 · 尚无库内参与来源",
                    "External catalog cache · no library sources yet",
                )
                .into()
            };
            detail = detail.child(
                Detail.surface(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(div().flex().child(Detail.text(
                            "span",
                            &["kind"],
                            label(txt(entity, "kind"), locale),
                        )))
                        .child(Detail.text("h4", &[], txt(entity, "title").to_owned()))
                        .when(!txt(entity, "artist").is_empty(), |e| {
                            e.child(Detail.text("p", &[], txt(entity, "artist").to_owned()))
                        })
                        .child(Detail.text("p", &["hint"], source_count)),
                    "div",
                    &["entity-heading"],
                ),
            );
            let mut filters = div().w_full().child(
                Detail.surface(
                    div()
                        .child(l(locale, "内容范围", "Scope"))
                        .child(self.select("people-card-scope", cx)),
                    "label",
                    &[],
                ),
            );
            if entity["kind"] == "artist" {
                filters = filters.child(
                    Detail.surface(
                        div()
                            .child(l(locale, "参与角色", "Role"))
                            .child(self.select("people-role", cx)),
                        "label",
                        &[],
                    ),
                );
            }
            if entity["kind"] == "work" {
                filters = filters.child(self.vbutton(
                    "people-perf-new",
                    l(locale, "建立人工演绎", "Create Performance"),
                    "newPerformance",
                    json!([]),
                    ready,
                    cx,
                ));
            }
            if entity["kind"] == "performance"
                && self.card["relations"]["items"]
                    .as_array()
                    .is_some_and(|rows| {
                        rows.iter().any(|r| {
                            r["relation"]["kind"] == "work_performance"
                                && r["relation"]["origin"] == "manual"
                        })
                    })
            {
                filters = filters.child(self.vbutton(
                    "people-perf-edit-current",
                    l(locale, "编辑此人工演绎", "Edit Performance"),
                    "editPerformance",
                    json!([entity["id"]]),
                    ready,
                    cx,
                ));
            }
            detail = detail.child(Detail.surface(filters, "div", &["filters"]));
            if self.detail_scope == "catalog" {
                detail = detail.child(Detail.text("p", &["hint"],l(locale,"仅浏览已缓存目录，不会导入歌曲或发起补全。","Browsing cached catalog only; will not import tracks or trigger enrichment.")));
            }
            let relations = &self.card["relations"];
            if self.card["detail"]["providerTruncated"] == true
                || relations["providerTruncated"] == true
            {
                detail = detail.child(
                    Detail
                        .text(
                            "p",
                            &[],
                            l(
                                locale,
                                "来源提供的关系不完整；以下为已取得的部分。",
                                "Relations from source are incomplete; showing available subset.",
                            ),
                        )
                        .css_attribute("role", "status"),
                );
            }
            let items = relations["items"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if items.is_empty() {
                detail = detail.child(Detail.text(
                    "p",
                    &[],
                    l(
                        locale,
                        "当前范围内没有已知关系。",
                        "No known relations in current scope.",
                    ),
                ));
            }
            let mut list = div().w_full().flex().flex_col();
            for (i, item) in items.iter().enumerate() {
                list = list.child(self.relation_view(i, item, ready, locale, cx));
            }
            detail = detail.child(
                Detail
                    .surface(list, "ol", &["relation-list"])
                    .css_attribute("aria-label", "有序参与与作品关系"),
            );
            if count(&relations["total"]) > 12 {
                detail = detail.child(self.pagination(relations, true, cx));
            }
        }
        if let Some((_, _, personal)) = &self.personal {
            detail = detail.child(personal.clone());
        }
        let busy = st["loading"] == true || st["saving"] == true;
        detail = self.performance_sections(detail, w, cx);
        let root = Detail
            .surface(detail, "section", &["music-exploration"])
            .css_attribute("aria-busy", if busy { "true" } else { "false" });
        if self.inline_reference {
            root.into_any_element()
        } else {
            root.css_attribute("data-v-te-exploration-search", "")
                .into_any_element()
        }
    }

    fn relation_view(
        &self,
        i: usize,
        item: &Value,
        ready: bool,
        locale: UiLocale,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = &item["entity"];
        let edge = &item["relation"];
        let id = txt(target, "id");
        let origin = if edge["origin"] == "manual" {
            l(locale, "人工关系", "Manual")
        } else {
            l(locale, "来源关系", "Source")
        };
        let sources = if target["inLibrary"] == true {
            if locale.is_en() {
                format!("{} library sources", target["sourceCount"])
            } else {
                format!("{} 个库内来源", target["sourceCount"])
            }
        } else {
            l(locale, "外部目录缓存", "Catalog Cache").into()
        };
        let summary = if txt(edge, "kind") == "credit" {
            format!("{sources} · {origin}")
        } else if locale.is_en() {
            format!("{sources} · {origin} · Order {}", count(&edge["order"]) + 1)
        } else {
            format!("{sources} · {origin} · 顺序 {}", count(&edge["order"]) + 1)
        };
        let mut main = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .child(Detail.text("span", &["kind"], label(txt(target, "kind"), locale)))
                    .child(self.button(
                        format!("people-relation-{i}"),
                        txt(target, "title").into(),
                        Action::Pick(id.into(), true),
                        ready && !id.is_empty(),
                        false,
                        cx,
                    )),
            )
            .when(!txt(target, "artist").is_empty(), |e| {
                e.child(Detail.text("p", &[], txt(target, "artist").to_owned()))
            });
        let credit = &edge["credit"];
        if !credit.is_null() {
            let raw = txt(credit, "rawRole");
            let role = txt(credit, "role");
            let literal = credit["direction"] == "forward" || role == "other";
            let mut values = vec![
                (if literal {
                    if raw.is_empty() {
                        l(locale, "其他角色", "Other Role")
                    } else {
                        raw
                    }
                } else {
                    super::super::exploration::exploration_role_label_for(role, locale)
                })
                .to_owned(),
            ];
            if !literal && !raw.is_empty() && raw != role {
                values.push(raw.to_owned());
            }
            if !txt(credit, "joinphrase").is_empty() {
                values.push(txt(credit, "joinphrase").to_owned());
            }
            for attr in credit["attributes"].as_array().into_iter().flatten() {
                let value = txt(attr, "value");
                values.push(if value.is_empty() {
                    txt(attr, "name").into()
                } else if locale.is_en() {
                    format!("{}: {value}", txt(attr, "name"))
                } else {
                    format!("{}：{value}", txt(attr, "name"))
                });
            }
            if !txt(credit, "direction").is_empty() {
                values.push(
                    if credit["direction"] == "forward" {
                        l(locale, "正向关系", "Forward")
                    } else {
                        l(locale, "反向关系", "Reverse")
                    }
                    .into(),
                );
            }
            let begin = txt(credit, "begin");
            let end = txt(credit, "end");
            if !begin.is_empty() || !end.is_empty() {
                values.push(format!(
                    "{}–{}",
                    if begin.is_empty() { "…" } else { begin },
                    if end.is_empty() { "…" } else { end }
                ));
            }
            main = main.child(Detail.text("p", &["credit"], values.join(" · ")));
        }
        main = main.child(Detail.text("p", &["hint"], summary));
        let receipt = &edge["attribution"];
        if !receipt.is_null() {
            let by = if txt(receipt, "attribution").is_empty() {
                txt(receipt, "provider")
            } else {
                txt(receipt, "attribution")
            };
            main = main.child(
                Detail.text(
                    "p",
                    &["attribution"],
                    [by, txt(receipt, "license")]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                ),
            );
        }
        let mut actions = div();
        if target["kind"] == "performance" && edge["origin"] == "manual" {
            actions = actions
                .child(self.vbutton(
                    format!("people-perf-edit-{i}"),
                    l(locale, "编辑演绎", "Edit Performance"),
                    "editPerformance",
                    json!([id]),
                    ready,
                    cx,
                ))
                .child(self.vbutton(
                    format!("people-perf-delete-{i}"),
                    l(locale, "删除演绎", "Delete Performance"),
                    "requestDelete",
                    json!([id]),
                    ready,
                    cx,
                ));
        }
        Detail
            .surface(
                div()
                    .w_full()
                    .child(Detail.surface(main, "div", &["relation-main"]))
                    .child(Detail.surface(actions, "div", &["actions"])),
                "li",
                &[],
            )
            .into_any_element()
    }
}
