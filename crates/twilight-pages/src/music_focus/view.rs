use super::controls::*;
use super::*;
use gpui::{Div, FontWeight, Render, Window, div, prelude::*, px};
use twilight_ui::{ActiveThemeState, SelectOption};
impl Panel {
    fn saved(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let s = &self.frame["state"];
        let editable = self.frame["editable"] == true;
        let ready = self.frame["savedReady"] == true;
        let compiled = self.frame["compiled"]["query"].is_object();
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let mut body = col()
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::BOLD).child(format!(
                            "保存的查询{}",
                            s["saved"]["total"]
                                .as_u64()
                                .map(|n| format!(" · {n}"))
                                .unwrap_or_default()
                        )))
                    .child(self.button(
                        "mf-saved-refresh",
                        "重新读取查询",
                        "readSaved",
                        json!([]),
                        editable && s["savedLoading"] != true,
                        false,
                        w,
                        cx,
                    )),
            )
            .child(
                row()
                    .child(self.input(
                        "mf-name",
                        "新查询名称",
                        txt(&s["name"]),
                        "setName",
                        json!([]),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "mf-create",
                        "保存为新查询",
                        "create",
                        json!([]),
                        ready && compiled && self.frame["validName"] == true,
                        false,
                        w,
                        cx,
                    )),
            );
        if s["selectedId"].is_string() {
            body = body.child(
                col()
                    .mt(px(12.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.card_border)
                    .child(txt(&s["selectedName"]))
                    .child(
                        row()
                            .child(self.button(
                                "mf-update",
                                "更新此查询条件",
                                "update",
                                json!([]),
                                ready && s["selectedSaved"].is_object() && compiled,
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "mf-close-saved",
                                "取消当前选择",
                                "closeSaved",
                                json!([]),
                                editable,
                                false,
                                w,
                                cx,
                            )),
                    ),
            );
        }
        body = body.child(
            row()
                .mt(px(12.))
                .child(self.input(
                    "mf-saved-search",
                    "查找保存的查询",
                    txt(&s["savedSearch"]),
                    "setSavedSearch",
                    json!([]),
                    false,
                    w,
                    cx,
                ))
                .child(self.button(
                    "mf-saved-find",
                    "查找查询",
                    "readSaved",
                    json!([]),
                    editable && s["savedLoading"] != true,
                    false,
                    w,
                    cx,
                )),
        );
        for (key, message) in [
            ("savedLoading", "正在读取保存的查询…"),
            (
                "savedBlocked",
                "请重新读取保存的查询；保留的条件不会被覆盖。",
            ),
        ] {
            if s[key] == true {
                body = body.child(self.hint(message, cx));
            }
        }
        if let Some(e) = s["savedError"].as_str().filter(|v| !v.is_empty()) {
            body = body.child(div().text_color(p.danger).child(e.to_owned()));
        }
        if s["saved"]["total"] == 0 {
            body = body.child(self.hint("没有匹配的保存查询。空音乐库也可以保存条件。", cx));
        }
        for (i, item) in rows(&s["saved"]["items"]).iter().enumerate() {
            let mut card = col()
                .py(px(10.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .items_center()
                        .child(self.button(
                            format!("mf-saved-open-{i}"),
                            txt(&item["name"]),
                            "openSaved",
                            json!([item]),
                            ready,
                            false,
                            w,
                            cx,
                        ))
                        .child(self.button(
                            format!("mf-saved-rename-{i}"),
                            "重命名",
                            "startRename",
                            json!([item]),
                            ready,
                            false,
                            w,
                            cx,
                        ))
                        .child(self.button(
                            format!("mf-saved-delete-{i}"),
                            "删除",
                            "requestDelete",
                            json!([item]),
                            ready,
                            false,
                            w,
                            cx,
                        )),
                )
                .child(self.hint(
                    format!(
                        "{} · {}",
                        if item["query"]["entity"] == "release" {
                            "具体发行"
                        } else {
                            "录音"
                        },
                        if item["query"]["scope"] == "catalog" {
                            "已缓存目录"
                        } else {
                            "音乐库"
                        }
                    ),
                    cx,
                ));
            if s["renameId"] == item["id"] {
                card = card.child(
                    row()
                        .child(self.input(
                            "mf-rename-name",
                            "查询新名称",
                            txt(&s["renameName"]),
                            "setRenameName",
                            json!([]),
                            false,
                            w,
                            cx,
                        ))
                        .child(self.button(
                            "mf-rename-save",
                            "保存名称",
                            "rename",
                            json!([]),
                            ready && self.frame["validRename"] == true,
                            false,
                            w,
                            cx,
                        ))
                        .child(self.button(
                            "mf-rename-cancel",
                            "取消重命名",
                            "cancelRename",
                            json!([]),
                            editable,
                            false,
                            w,
                            cx,
                        )),
                );
            }
            body = body.child(card);
        }
        if s["saved"]["total"].as_u64().unwrap_or(0) > 10 {
            body = body.child(self.pager(
                "mf-saved",
                &s["saved"],
                10,
                "savedPage",
                vec![],
                ready,
                w,
                cx,
            ));
        }
        if s["intent"].is_object() {
            body = body.child(
                col()
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.card_border)
                    .child(format!("保留的操作：{}", txt(&self.frame["intentLabel"])))
                    .child(
                        row()
                            .child(self.button(
                                "mf-intent-save",
                                "保存保留的查询操作",
                                "saveIntent",
                                json!([]),
                                self.frame["canSaveIntent"] == true,
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "mf-intent-discard",
                                "放弃保留的操作",
                                "discardIntent",
                                json!([]),
                                editable,
                                false,
                                w,
                                cx,
                            )),
                    ),
            );
        }
        if s["deleteItem"].is_object() {
            body = body.child(
                col()
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.card_border)
                    .child(format!(
                        "删除“{}”？只删除保存的查询，不删除音乐或整理数据。",
                        txt(&s["deleteItem"]["name"])
                    ))
                    .child(
                        row()
                            .child(self.button(
                                "mf-delete-confirm",
                                "确认删除查询",
                                "confirmDelete",
                                json!([]),
                                ready,
                                false,
                                w,
                                cx,
                            ))
                            .child(self.button(
                                "mf-delete-cancel",
                                "保留查询",
                                "cancelDelete",
                                json!([]),
                                editable,
                                false,
                                w,
                                cx,
                            )),
                    ),
            );
        }
        if !rows(&self.frame["legacyPresets"]).is_empty() {
            body = body
                .child(
                    div()
                        .mt(px(16.))
                        .font_weight(FontWeight::BOLD)
                        .child("旧版曲目方案"),
                )
                .child(self.hint("这些方案保留原来的曲目筛选方式。", cx));
            for (i, item) in rows(&self.frame["legacyPresets"]).iter().enumerate() {
                body = body.child(self.button(
                    format!("mf-legacy-{i}"),
                    txt(&item["name"]),
                    "openLegacy",
                    json!([item["id"]]),
                    editable,
                    false,
                    w,
                    cx,
                ));
            }
        }
        body
    }
    fn results(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let s = &self.frame["state"];
        let page = &s["page"];
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let ready = self.frame["ready"] == true;
        let playable = ready
            && s["evaluated"]["scope"] != "catalog"
            && s["playing"] != true
            && s["playUncertain"] != true;
        let mut body = col()
            .mt(px(20.))
            .pt(px(16.))
            .border_t_1()
            .border_color(p.card_border)
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::BOLD).child(format!(
                        "当前结果 · {} {}",
                        page["total"],
                        if s["evaluated"]["entity"] == "release" {
                            "个发行"
                        } else {
                            "个录音"
                        }
                    )))
                    .child(self.button(
                        "mf-play",
                        "播放 Focus 集合",
                        "play",
                        json!([]),
                        playable && page["total"].as_u64().unwrap_or(0) > 0,
                        false,
                        w,
                        cx,
                    )),
            )
            .child(self.hint(
                "结果数量、分面与播放共用本次快照。播放成功后，后续改条件不会重排当前队列。",
                cx,
            ));
        let mut items = col().flex_1();
        for (i, item) in rows(&page["items"]).iter().enumerate() {
            let rating = item["personalRating"]
                .as_f64()
                .map(|v| format!("{v} 星"))
                .unwrap_or_else(|| "未评分".into());
            let history = item["lastPlayed"]
                .as_i64()
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|t| format!("最后播放 {}", t.format("%Y-%m-%d")))
                .unwrap_or_else(|| "无播放记录".into());
            let details = col()
                .flex_1()
                .min_w(px(120.))
                .gap(px(2.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(txt(&item["title"])),
                )
                .child(self.hint(
                    format!(
                        "{} · {} 个匹配来源{}",
                        txt(&item["artist"]),
                        item["sourceCount"],
                        if item["inLibrary"] == true {
                            ""
                        } else {
                            " · 不在音乐库"
                        }
                    ),
                    cx,
                ))
                .child(self.hint(
                    format!(
                            "{rating} · {history}{}",
                            item["releaseYear"]
                                .as_i64()
                                .map(|y| format!(" · {y}"))
                                .unwrap_or_default()
                        ),
                    cx,
                ));
            let r = row()
                .items_center()
                .p(px(10.))
                .border_b_1()
                .border_color(p.card_border)
                .child(details);
            items = items.child(
                if item["sourceId"].is_string()
                    && item["playable"] == true
                    && s["evaluated"]["scope"] != "catalog"
                {
                    r.child(self.button(
                        format!("mf-play-{i}"),
                        "从此项播放",
                        "play",
                        json!([item["sourceId"]]),
                        playable,
                        false,
                        w,
                        cx,
                    ))
                } else {
                    r.child(self.hint("不提供播放", cx))
                },
            );
        }
        if page["total"] == 0 {
            items = items.child("当前条件没有结果。");
        }
        if page["total"].as_u64().unwrap_or(0) > 20 {
            items = items.child(self.pager("mf-results", page, 20, "page", vec![], ready, w, cx));
        }
        let choices = rows(&self.frame["facets"])
            .iter()
            .map(|v| SelectOption::new(txt(&v["value"]), txt(&v["label"])))
            .collect();
        let mut facets = col()
            .w(px(270.))
            .p(px(12.))
            .border_1()
            .border_color(p.card_border)
            .rounded(px(10.))
            .child(self.select(
                "mf-facet",
                "当前结果中的数量",
                txt(&s["facet"]),
                choices,
                "chooseFacet",
                json!([]),
                s["loading"] != true && s["saving"] != true,
                cx,
            ));
        for item in rows(&s["facets"]["items"]) {
            facets = facets.child(
                row().justify_between().child(txt(&item["label"])).child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .child(item["count"].to_string()),
                ),
            );
        }
        if s["facets"]["total"] == 0 {
            facets = facets.child(self.hint("没有可汇总的值。", cx));
        }
        if s["facets"]["total"].as_u64().unwrap_or(0) > 20 {
            facets = facets.child(self.pager(
                "mf-facets",
                &s["facets"],
                20,
                "chooseFacet",
                vec![s["facet"].clone()],
                ready,
                w,
                cx,
            ));
        }
        let narrow = w.viewport_size().width.as_f32() <= 1000.;
        body = body.child(
            div()
                .flex()
                .items_start()
                .gap(px(24.))
                .when(narrow, |d| d.flex_col())
                .child(items)
                .child(facets.when(narrow, |d| d.w_full())),
        );
        body
    }
}
impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let s = &self.frame["state"];
        let editable = self.frame["editable"] == true;
        let mut root = col()
            .id("music-focus")
            .w_full()
            .p(px(16.))
            .border_1()
            .border_color(p.card_border)
            .rounded(px(12.))
            .bg(p.card_bg)
            .text_color(p.neutral_900)
            .text_size(px(13.))
            .line_height(px(19.5))
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(
                        col()
                            .gap(px(2.))
                            .child(div().font_weight(FontWeight::BOLD).child("Focus"))
                            .child(self.hint("组合音乐库条件，或打开保存的查询。", cx)),
                    )
                    .child(self.button(
                        "mf-toggle",
                        if s["opened"] == true {
                            "收起 Focus"
                        } else {
                            "展开 Focus"
                        },
                        "toggle",
                        json!([]),
                        editable,
                        false,
                        w,
                        cx,
                    )),
            );
        if !self.error.is_empty() {
            root = root.child(div().text_color(p.danger).child(self.error.clone()));
        }
        if s["opened"] != true {
            return root;
        }
        let d = &s["draft"];
        let mut editor = col().flex_1().flex_grow(1.55).child(
            row()
                .child(self.select(
                    "mf-entity",
                    "查询条目",
                    txt(&d["entity"]),
                    options(&[("recording", "录音"), ("release", "具体发行")]),
                    "entity",
                    json!([]),
                    editable,
                    cx,
                ))
                .child(self.select(
                    "mf-scope",
                    "查询范围",
                    txt(&d["scope"]),
                    options(&[("library", "音乐库"), ("catalog", "已缓存目录")]),
                    "scope",
                    json!([]),
                    editable,
                    cx,
                )),
        );
        if d["scope"] == "catalog" {
            editor = editor.child(self.hint("只查询已缓存目录；目录范围不提供集合播放。", cx));
        }
        if d["root"].is_object() {
            editor = editor.child(self.condition(&d["root"], 1, w, cx));
        }
        let mut sort = col()
            .mt(px(14.))
            .p(px(12.))
            .border_1()
            .border_color(p.card_border)
            .rounded(px(10.))
            .child("排序优先级");
        for (i, item) in rows(&d["sort"]).iter().enumerate() {
            let choices = rows(&self.frame["sorts"])
                .iter()
                .map(|v| SelectOption::new(txt(&v[0]), txt(&v[1])))
                .collect();
            sort = sort.child(
                row()
                    .child(self.select(
                        format!("mf-sort-{i}"),
                        format!("第 {} 项", i + 1),
                        txt(&item["field"]),
                        choices,
                        "sortField",
                        json!([i]),
                        editable,
                        cx,
                    ))
                    .child(self.select(
                        format!("mf-sort-direction-{i}"),
                        "顺序",
                        txt(&item["direction"]),
                        options(&[("asc", "升序"), ("desc", "降序")]),
                        "sortDirection",
                        json!([i]),
                        editable,
                        cx,
                    ))
                    .child(self.button(
                        format!("mf-sort-remove-{i}"),
                        "移除",
                        "removeSort",
                        json!([i]),
                        editable,
                        false,
                        w,
                        cx,
                    )),
            );
        }
        sort = sort.child(self.button(
            "mf-sort-add",
            "添加排序",
            "addSort",
            json!([]),
            editable && rows(&d["sort"]).len() < 5,
            false,
            w,
            cx,
        ));
        editor = editor.child(sort);
        if let Some(e) = self.frame["compiled"]["error"]
            .as_str()
            .filter(|v| !v.is_empty())
        {
            editor = editor.child(div().text_color(p.danger).child(e.to_owned()));
        }
        editor = editor.child(self.button(
            "mf-evaluate",
            "刷新 Focus 结果",
            "evaluate",
            json!([]),
            editable && s["loading"] != true && self.frame["compiled"]["query"].is_object(),
            true,
            w,
            cx,
        ));
        for (key, message) in [
            (
                "blocked",
                "查询依据已变化，旧结果与数量已撤下；条件已保留，请刷新。",
            ),
            ("loading", "正在计算 Focus 结果与分面…"),
        ] {
            if s[key] == true {
                editor = editor.child(self.hint(message, cx));
            }
        }
        for key in ["error", "notice"] {
            if let Some(v) = s[key].as_str().filter(|s| !s.is_empty()) {
                editor = editor.child(self.hint(v, cx));
            }
        }
        let narrow = w.viewport_size().width.as_f32() <= 1000.;
        let saved = self
            .saved(w, cx)
            .flex_1()
            .min_w(px(270.))
            .when(narrow, |d| d.flex_none().w_full().pt(px(16.)).border_t_1())
            .pl(px(if narrow { 0. } else { 20. }))
            .when(!narrow, |d| d.border_l_1())
            .border_color(p.card_border);
        root = root.child(
            div()
                .flex()
                .gap(px(24.))
                .mt(px(14.))
                .pt(px(14.))
                .border_t_1()
                .border_color(p.card_border)
                .when(narrow, |d| d.flex_col())
                .child(editor)
                .child(saved),
        );
        if s["page"].is_object() {
            root = root.child(self.results(w, cx));
        }
        if s["playing"] == true {
            root = root.child(self.button(
                "mf-cancel-play",
                "取消 Focus 准备",
                "cancelPlay",
                json!([]),
                true,
                false,
                w,
                cx,
            ));
        }
        for key in ["playError", "playNotice"] {
            if let Some(v) = s[key].as_str().filter(|v| !v.is_empty()) {
                root = root.child(self.hint(v, cx));
            }
        }
        if s["playReceipt"].is_object() && s["playing"] != true {
            root = root.child(self.button(
                "mf-reconcile",
                "查询本次播放结果",
                "reconcilePlay",
                json!([]),
                s["playChecking"] != true,
                false,
                w,
                cx,
            ));
        }
        if s["playUncertain"] == true && s["playStatus"]["status"] == "unknown" {
            root = root.child(self.button(
                "mf-acknowledge",
                "我已人工核对当前队列",
                "acknowledgePlay",
                json!([]),
                s["playChecking"] != true,
                false,
                w,
                cx,
            ));
        }
        root
    }
}
