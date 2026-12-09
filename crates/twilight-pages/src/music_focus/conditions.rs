use super::controls::*;
use super::*;
use gpui::{Div, Window, prelude::*, px};
use twilight_ui::{ActiveThemeState, SelectOption};
impl Panel {
    fn number_fields(
        &self,
        node: &Value,
        prefix: &str,
        label: &str,
        rating: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = txt(&node["id"]);
        let fields = &node["fields"];
        let exists = format!("{prefix}exists");
        let mode = fields[&exists].as_str().unwrap_or("any");
        let mut body = row().child(self.select(
            format!("mf-{id}-{exists}"),
            format!("{label}记录"),
            mode.into(),
            options(&[
                ("any", "按数值比较"),
                ("present", "有记录"),
                ("missing", "无记录"),
            ]),
            "setField",
            json!([id, exists]),
            self.frame["editable"] == true,
            cx,
        ));
        if mode != "missing" {
            for key in if rating {
                &["gte", "lte"][..]
            } else {
                &["eq", "gte", "lte"][..]
            } {
                let field = format!("{prefix}{key}");
                body = body.child(self.input(
                    format!("mf-{id}-{field}"),
                    format!(
                        "{label}{}",
                        match *key {
                            "eq" => "等于",
                            "gte" => "至少",
                            _ => "至多",
                        }
                    ),
                    txt(&fields[&field]),
                    "setField",
                    json!([id, field]),
                    false,
                    w,
                    cx,
                ));
            }
        }
        body
    }
    pub(super) fn condition(
        &self,
        node: &Value,
        depth: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = txt(&node["id"]);
        let kind = txt(&node["kind"]);
        let f = &node["fields"];
        let editable = self.frame["editable"] == true;
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let kinds = rows(&self.frame["kinds"])
            .iter()
            .map(|v| SelectOption::new(txt(&v[0]), txt(&v[1])))
            .collect::<Vec<_>>();
        let group = matches!(kind.as_str(), "all" | "any" | "not");
        let mut body = col()
            .mt(px(10.))
            .p(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.card_border)
            .bg(if group {
                p.primary.opacity(0.04)
            } else {
                p.neutral_500.opacity(0.03)
            })
            .when(group, |d| d.border_l_4().border_color(p.primary))
            .child(
                row()
                    .child(self.select(
                        format!("mf-{id}-kind"),
                        "",
                        kind.clone(),
                        kinds.clone(),
                        "setKind",
                        json!([id]),
                        editable,
                        cx,
                    ))
                    .child(self.button(
                        format!("mf-{id}-remove"),
                        "移除",
                        "remove",
                        json!([id]),
                        editable,
                        false,
                        w,
                        cx,
                    )),
            );
        if group {
            body = body.child(self.hint(
                match kind.as_str() {
                    "all" => "以下条件全部满足",
                    "any" => "以下条件满足任意一项",
                    _ => "取当前范围内不满足以下条件的条目，包括缺值条目",
                },
                cx,
            ));
            for child in rows(&node["children"]) {
                body = body.child(self.condition(child, depth + 1, w, cx));
            }
            if rows(&node["children"]).is_empty() {
                body = body.child(self.hint(
                    if kind == "all" {
                        "没有附加条件，保留当前范围的全部条目。"
                    } else {
                        "空的任一分组没有命中。"
                    },
                    cx,
                ));
            }
            if kind != "not" || rows(&node["children"]).is_empty() {
                let key = format!("mf-{id}-addition");
                let value = self
                    .additions
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| "source".into());
                body = body.child(
                    row()
                        .child(self.select(
                            key,
                            "添加条件",
                            value.clone(),
                            kinds,
                            "addition",
                            json!([]),
                            editable && depth < 8,
                            cx,
                        ))
                        .child(self.button(
                            format!("mf-{id}-add"),
                            "添加",
                            "add",
                            json!([id, value]),
                            editable && depth < 8,
                            false,
                            w,
                            cx,
                        )),
                );
            }
            return body;
        }
        match kind.as_str() {
            "source" => {
                body = body
                    .child(
                        row()
                            .child(self.input(
                                format!("mf-{id}-provider"),
                                "来源 ID",
                                txt(&f["provider"]),
                                "setField",
                                json!([id, "provider"]),
                                false,
                                w,
                                cx,
                            ))
                            .child(self.input(
                                format!("mf-{id}-format"),
                                "音频格式",
                                txt(&f["format"]),
                                "setField",
                                json!([id, "format"]),
                                false,
                                w,
                                cx,
                            )),
                    )
                    .child(self.button(
                        format!("mf-{id}-lookup"),
                        "浏览已有来源",
                        "lookup",
                        json!([id, "provider", ""]),
                        editable,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.number_fields(node, "bitDepth.", "位深 (bit)", false, w, cx))
                    .child(self.number_fields(node, "sampleRate.", "采样率 (Hz)", false, w, cx))
                    .child(self.hint(
                        "这些要求必须由同一个来源满足。跨来源的要求请另建来源条件。",
                        cx,
                    ));
            }
            "genre" | "tag" => {
                body = body.child(self.hint(
                    if f["id"].as_str().is_some_and(|s| !s.is_empty()) {
                        format!(
                            "已选：{}",
                            f["label"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(f["id"].as_str().unwrap_or(""))
                        )
                    } else {
                        "请查找并选择条目。".into()
                    },
                    cx,
                ));
                if kind == "genre" {
                    body = body.child(self.select(
                        format!("mf-{id}-descendants"),
                        "子流派",
                        (f["includeDescendants"] == true).to_string(),
                        options(&[("true", "包含子流派"), ("false", "仅此流派")]),
                        "fieldBoolean",
                        json!([id, "includeDescendants"]),
                        editable,
                        cx,
                    ));
                }
                let key = format!("mf-{id}-search");
                let search = self.inputs.get(&key).cloned().unwrap_or_default();
                body = body.child(
                    row()
                        .child(self.input(
                            key,
                            "按名称查找",
                            search.clone(),
                            "local",
                            json!([]),
                            false,
                            w,
                            cx,
                        ))
                        .child(self.button(
                            format!("mf-{id}-lookup"),
                            "查找",
                            "lookup",
                            json!([id, kind, search]),
                            editable,
                            false,
                            w,
                            cx,
                        )),
                );
            }
            "rating" => {
                body = body.child(self.select(
                    format!("mf-{id}-mode"),
                    "评分模式",
                    txt(&f["mode"]),
                    options(&[
                        ("personal", "个人评分"),
                        ("base", "资料评分"),
                        ("effective", "有效评分（个人优先）"),
                    ]),
                    "setField",
                    json!([id, "mode"]),
                    editable,
                    cx,
                ));
                if f["mode"] != "personal" {
                    body = body.child(self.hint(
                        "当前没有获准的资料评分源。资料评分为空；有效评分使用个人评分。",
                        cx,
                    ));
                }
                if f["provider"].as_str().is_some_and(|s| !s.is_empty()) {
                    body = body.child(self.input(
                        format!("mf-{id}-rating-provider"),
                        "资料评分来源 ID",
                        txt(&f["provider"]),
                        "setField",
                        json!([id, "provider"]),
                        false,
                        w,
                        cx,
                    ));
                }
                body = body
                    .child(self.number_fields(node, "", "评分", true, w, cx))
                    .child(self.hint(
                        "“无评分记录”与“低于某星级”分别筛选；缺值不满足数值比较。",
                        cx,
                    ));
            }
            "year" => {
                body = body
                    .child(self.select(
                        format!("mf-{id}-target"),
                        "年份层级",
                        txt(&f["target"]),
                        options(&[("release", "具体发行年"), ("project", "项目首发年")]),
                        "setField",
                        json!([id, "target"]),
                        editable,
                        cx,
                    ))
                    .child(self.number_fields(node, "", "年份", false, w, cx));
            }
            "lastPlayed" => {
                body = body
                    .child(self.number_fields(node, "", "播放", false, w, cx))
                    .child(self.hint(
                        "选择无播放记录查找历史缺失条目；数值比较使用最后播放时间戳（毫秒）。",
                        cx,
                    ));
            }
            "notPlayedWithinDays" => {
                body = body
                    .child(self.input(
                        format!("mf-{id}-days"),
                        "最近未播放的天数",
                        txt(&f["days"]),
                        "setField",
                        json!([id, "days"]),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.hint("含无播放记录；按本次查询时刻的 N × 24 小时计算。", cx));
            }
            "automaticPlaybackBlocked" => {
                body = body.child(self.select(
                    format!("mf-{id}-blocked"),
                    "自动禁播",
                    (f["blocked"] == true).to_string(),
                    options(&[("false", "排除自动禁播"), ("true", "仅自动禁播")]),
                    "fieldBoolean",
                    json!([id, "blocked"]),
                    editable,
                    cx,
                ));
            }
            "preference" => {
                body = body.child(self.select(
                    format!("mf-{id}-preference"),
                    "收藏状态",
                    txt(&f["value"]),
                    options(&[
                        ("favorite", "已收藏"),
                        ("ban", "已禁播"),
                        ("none", "无偏好"),
                    ]),
                    "setField",
                    json!([id, "value"]),
                    editable,
                    cx,
                ));
            }
            "classification" => {
                let choices = rows(&self.frame["facets"])
                    .iter()
                    .filter(|v| rows(&self.frame["dimensions"]).contains(&v["value"]))
                    .map(|v| SelectOption::new(txt(&v["value"]), txt(&v["label"])))
                    .collect();
                body = body
                    .child(self.select(
                        format!("mf-{id}-dimension"),
                        "分类维度",
                        txt(&f["dimension"]),
                        choices,
                        "setField",
                        json!([id, "dimension"]),
                        editable,
                        cx,
                    ))
                    .child(self.input(
                        format!("mf-{id}-values"),
                        "分类值（每行一个，unknown 为未知）",
                        txt(&f["values"]),
                        "setField",
                        json!([id, "values"]),
                        true,
                        w,
                        cx,
                    ));
            }
            _ => {
                body = body.child(self.input(
                    format!("mf-{id}-text"),
                    "名称关键词",
                    txt(&f["value"]),
                    "setField",
                    json!([id, "value"]),
                    false,
                    w,
                    cx,
                ));
            }
        }
        let choice = &self.frame["state"]["choice"];
        if choice["nodeId"] == id {
            if choice["loading"] == true {
                body = body.child(self.hint("正在查找…", cx));
            }
            if let Some(e) = choice["error"].as_str().filter(|s| !s.is_empty()) {
                body = body.child(self.hint(e, cx));
            }
            for (i, item) in rows(&choice["page"]["items"]).iter().enumerate() {
                body = body.child(self.button(
                    format!("mf-{id}-choice-{i}"),
                    txt(&item["name"]),
                    "choose",
                    json!([id, item]),
                    editable,
                    false,
                    w,
                    cx,
                ));
            }
            if choice["page"]["total"] == 0 {
                body = body.child(self.hint("没有匹配项。", cx));
            }
            if choice["page"]["total"].as_u64().unwrap_or(0) > 20 {
                body = body.child(self.pager(
                    &format!("mf-{id}-choices"),
                    &choice["page"],
                    20,
                    "lookup",
                    vec![json!(id), choice["kind"].clone(), choice["search"].clone()],
                    editable && choice["loading"] != true,
                    w,
                    cx,
                ));
            }
        }
        body
    }
}
