//! Complete native controls for the existing revision-checked metadata host.
use super::{
    view::{Palette, UiAction},
    *,
};
use gpui::{prelude::*, *};
use serde_json::json;

impl RhineView {
    pub(super) fn metadata_running(&self) -> bool {
        self.host_results
            .get("music.metadata.status")
            .and_then(Value::as_object)
            .is_some_and(|jobs| jobs.values().any(|job| job["running"] == true))
    }
    pub(super) fn metadata_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let busy = self.metadata_running();
        let scope = self
            .drafts
            .get("metadata-scope")
            .map_or("missing", String::as_str);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().text_size(px(20.)).child("资料任务与保护"));
        body = body.child(
            div().flex().flex_wrap().gap(px(8.)).children(
                [
                    ("missing", "缺失资料"),
                    ("all", "全部专辑"),
                    ("selected", "当前专辑"),
                ]
                .into_iter()
                .map(|(id, label)| {
                    self.button(
                        format!("rhine-metadata-scope-{id}"),
                        label,
                        UiAction::Draft("metadata-scope", id.into()),
                        cx,
                    )
                    .when(scope == id, |d| d.bg(p.ink).text_color(p.page))
                }),
            ),
        );
        body = body.child(
            self.button(
                "rhine-metadata-force",
                if self.draft("metadata-force") == "true" {
                    "● 重新查询已有资料"
                } else {
                    "○ 仅补充缺失资料"
                },
                UiAction::Draft(
                    "metadata-force",
                    if self.draft("metadata-force") == "true" {
                        "false"
                    } else {
                        "true"
                    }
                    .into(),
                ),
                cx,
            ),
        );
        if busy {
            body = body.child(
                div()
                    .text_color(p.muted)
                    .child("资料查询进行中。结束后可导出、预览、导入或恢复。"),
            );
        }
        let mut queries = div().flex().flex_wrap().gap(px(8.));
        for (operation, label) in [
            ("introductions", "百科介绍"),
            ("credits", "制作信息"),
            ("enrich", "MusicBrainz 资料"),
        ] {
            let running = self
                .host_results
                .get("music.metadata.status")
                .is_some_and(|v| v[operation]["running"] == true);
            if !running {
                queries = queries.child(self.button(
                    format!("rhine-metadata-query-{operation}"),
                    format!("查询{label}"),
                    UiAction::MetadataQuery(operation),
                    cx,
                ));
            }
        }
        body = body.child(queries).child(self.metadata_button(
            "status",
            "刷新任务状态",
            json!({}),
            cx,
        ));
        if let Some(status) = self.host_results.get("music.metadata.status") {
            for (key, label) in [
                ("introductions", "百科介绍"),
                ("credits", "制作信息"),
                ("enrich", "MusicBrainz 资料"),
            ] {
                let job = &status[key];
                if !job.is_object() {
                    continue;
                }
                let state = if job["running"] == true {
                    "查询中"
                } else if job["cancelled"] == true {
                    "已取消"
                } else {
                    "已结束"
                };
                let mut row = div()
                    .py(px(10.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(format!(
                        "{label} · {state} · {} / {}",
                        n(job, "completed"),
                        n(job, "total")
                    ))
                    .child(
                        div()
                            .mt(px(5.))
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(format!(
                                "更新 {} · 未找到 {} · 失败 {}",
                                n(job, "updated"),
                                n(job, "notFound"),
                                n(job, "failed")
                            )),
                    );
                if let Some(title) = job["currentAlbum"].as_str().filter(|s| !s.is_empty()) {
                    row = row.child(title.to_owned());
                }
                if let Some(error) = job["error"].as_str().filter(|s| !s.is_empty()) {
                    row = row.child(div().text_color(p.accent).child(error.to_owned()));
                }
                if job["running"] == true {
                    row = row.child(self.metadata_button_id(
                        format!("cancel-{key}"),
                        "取消剩余查询",
                        "cancel",
                        json!({"operation":key}),
                        cx,
                    ));
                }
                body = body.child(row);
            }
            if status["migration"].is_object() {
                let migration = &status["migration"];
                body = body.child(div().text_size(px(12.)).text_color(p.muted).child(format!(
                    "资料迁移：{} · {} / {} · 关联 {} · 未分配 {} · 冲突 {}",
                    migration["state"].as_str().unwrap_or_default(),
                    n(migration, "staged"),
                    n(migration, "expected"),
                    n(&migration["counts"], "bound"),
                    n(&migration["counts"], "unassigned"),
                    n(&migration["counts"], "conflicts")
                )));
            }
        }
        body = body
            .child(div().mt(px(20.)).text_size(px(20.)).child("历史版本与来源"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(self.metadata_button(
                        "history",
                        "历史版本",
                        json!({"offset":0,"limit":25}),
                        cx,
                    ))
                    .child(self.metadata_button(
                        "inventory",
                        "迁移清单",
                        json!({"offset":0,"limit":25}),
                        cx,
                    ))
                    .child(self.metadata_button(
                        "provenance.list",
                        "审阅历史资料",
                        json!({"offset":0,"limit":25,"includeReviewed":true}),
                        cx,
                    )),
            );
        if let Some(history) = self.host_results.get("music.metadata.history") {
            let offset = self
                .host_results
                .get("music.metadata.historyInput")
                .and_then(|p| p["offset"].as_u64())
                .unwrap_or(0);
            body = body.child(format!("{} 个历史版本", n(history, "total")));
            let rows = history["revisions"].as_array();
            for revision in rows.into_iter().flatten() {
                body = body.child(self.metadata_button_id(
                    format!("history-read-{revision}"),
                    &format!("查看版本 {revision}"),
                    "history.read",
                    json!({"revision":revision}),
                    cx,
                ));
            }
            body = body.child(self.metadata_pager(
                "history",
                offset,
                rows.map_or(0, Vec::len),
                n(history, "total"),
                cx,
            ));
        }
        if let Some(snapshot) = self.host_results.get("music.metadata.history.read") {
            let revision = &snapshot["revision"];
            if revision.is_number() {
                let count = snapshot["value"]["albums"]
                    .as_object()
                    .map_or(0, |m| m.len());
                body = body.child(
                    div()
                        .p(px(12.))
                        .border_1()
                        .border_color(p.line)
                        .child(format!("历史版本 {revision} · {count} 张专辑资料"))
                        .child(self.button(
                            "rhine-metadata-history-copy",
                            "复制完整版本 JSON",
                            UiAction::Copy(
                                serde_json::to_string_pretty(snapshot).unwrap_or_default(),
                            ),
                            cx,
                        ))
                        .when(!busy, |d| {
                            d.child(self.button(
                                "rhine-metadata-restore-review",
                                "准备恢复此版本",
                                UiAction::Draft("metadata-restore-revision", revision.to_string()),
                                cx,
                            ))
                        }),
                );
            }
        }
        if let Ok(revision) = self.draft("metadata-restore-revision").parse::<i64>() {
            if !busy {
                let expected = self
                    .host_results
                    .get("music.metadata.read")
                    .and_then(|v| v["revision"].as_i64());
                if let Some(expected) = expected {
                    body=body.child(div().p(px(12.)).border_1().border_color(p.accent)
                        .child(format!("将当前资料版本 {expected} 恢复为历史版本 {revision} 的内容。当前资料仍会保留在历史中。"))
                        .child(self.metadata_button("restore","确认恢复资料版本",json!({"revision":revision,"expectedRevision":expected}),cx))
                        .child(self.button("rhine-metadata-restore-cancel","取消",UiAction::Draft("metadata-restore-revision",String::new()),cx)));
                }
            }
        }
        if let Some(inventory) = self.host_results.get("music.metadata.inventory") {
            let rows = inventory["items"].as_array();
            body = body.child(format!("迁移清单 · {} 项", n(inventory, "total")));
            for item in rows.into_iter().flatten() {
                body = body.child(
                    div()
                        .py(px(8.))
                        .border_b_1()
                        .border_color(p.line)
                        .child(format!(
                            "{} · {} · {} 个关联",
                            s(item, "id"),
                            s(item, "disposition"),
                            item["bindings"].as_array().map_or(0, Vec::len)
                        ))
                        .child(self.button(
                            format!("rhine-metadata-inventory-copy-{}", s(item, "id")),
                            "复制保留的原始资料",
                            UiAction::Copy(serde_json::to_string_pretty(item).unwrap_or_default()),
                            cx,
                        )),
                );
            }
            let offset = self
                .host_results
                .get("music.metadata.inventoryInput")
                .and_then(|p| p["offset"].as_u64())
                .unwrap_or(0);
            body = body.child(self.metadata_pager(
                "inventory",
                offset,
                rows.map_or(0, Vec::len),
                n(inventory, "total"),
                cx,
            ));
        }
        if let Some(page) = self.host_results.get("music.metadata.provenance.list") {
            let rows = page["items"].as_array();
            body = body.child(format!("历史资料审阅 · {} 项", n(page, "total")));
            for (index, item) in rows.into_iter().flatten().enumerate() {
                body=body.child(div().py(px(10.)).border_b_1().border_color(p.line)
                    .child(format!("{} · {} · {}",s(item,"title"),s(item,"sourceName"),s(item,"disposition")))
                    .child(div().text_size(px(12.)).line_height(px(21.)).child(s(item,"description").to_owned()))
                    .child(self.metadata_button_id(format!("provenance-read-{index}"),"阅读全文并审阅","provenance.read",json!({"albumId":item["albumId"],"snapshotRevision":item["snapshotRevision"]}),cx)));
            }
            body = body.child(self.metadata_pager(
                "provenance.list",
                n(page, "offset"),
                rows.map_or(0, Vec::len),
                n(page, "total"),
                cx,
            ));
        }
        if let Some(review) = self.host_results.get("music.metadata.provenance.read") {
            let item = &review["item"];
            if item.is_object() {
                let mut panel = div()
                    .p(px(14.))
                    .border_1()
                    .border_color(p.line)
                    .child(format!("来源审阅 · {}", s(item, "title")))
                    .child(
                        div()
                            .my(px(10.))
                            .text_size(px(13.))
                            .line_height(px(23.))
                            .child(s(item, "description").to_owned()),
                    );
                if item["truncated"] == true {
                    panel = panel.child("内容尚未完整载入，请重新读取全文后审阅。");
                } else {
                    for (disposition, label) in [
                        ("manual", "确认为人工资料并保护"),
                        ("excluded", "排除此历史资料"),
                    ] {
                        panel=panel.child(self.metadata_button_id(format!("review-{disposition}"),label,"provenance.review",json!({"expectedRevision":review["revision"],"albumId":item["albumId"],"snapshotRevision":item["snapshotRevision"],"description":item["description"],"disposition":disposition}),cx));
                    }
                }
                body = body.child(panel);
            }
        }
        body.into_any_element()
    }
    fn metadata_pager(
        &self,
        operation: &str,
        offset: u64,
        count: usize,
        total: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div().flex().gap(px(8.));
        for (name, next) in [
            ("上一页", offset.checked_sub(25)),
            (
                "下一页",
                ((offset + count as u64) < total).then_some(offset + count as u64),
            ),
        ] {
            if let Some(next) = next {
                row = row.child(self.metadata_button_id(
                    format!("{operation}-page-{next}"),
                    name,
                    operation,
                    json!({"offset":next,"limit":25,"includeReviewed":true}),
                    cx,
                ));
            }
        }
        row.into_any_element()
    }
    fn metadata_button(
        &self,
        operation: &str,
        label: &str,
        body: Value,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.metadata_button_id(operation.to_owned(), label, operation, body, cx)
    }
    fn metadata_button_id(
        &self,
        id: String,
        label: &str,
        operation: &str,
        body: Value,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.button(
            format!("rhine-metadata-{id}"),
            label,
            UiAction::Host(
                "music.metadata.operate".into(),
                json!({"operation":operation,"body":body}),
            ),
            cx,
        )
    }
    pub(super) fn metadata_query(&mut self, operation: &str, cx: &mut Context<Self>) {
        if self.demo.active {
            return;
        }
        let scope = self
            .drafts
            .get("metadata-scope")
            .map_or("missing", String::as_str);
        let body = if scope == "selected" {
            json!({"albumIds":self.selected_album().map(|a|vec![a.id.clone()]).unwrap_or_default(),"force":self.draft("metadata-force")=="true"})
        } else {
            json!({"force":scope=="all"||self.draft("metadata-force")=="true"})
        };
        self.host(
            "music.metadata.operate",
            json!({"operation":operation,"body":body}),
            cx,
        );
    }
    pub(super) fn metadata_use_reconciled(&mut self, cx: &mut Context<Self>) {
        if let Some(value) = self
            .host_results
            .get("music.metadata.reconcile")
            .and_then(|v| v.get("result"))
        {
            self.drafts.insert(
                "metadata-json".into(),
                serde_json::to_string_pretty(value).unwrap_or_default(),
            );
            self.host_results.remove("music.metadata.preview");
            self.host_results.remove("music.metadata.previewInput");
            cx.notify();
        }
    }
}
fn n(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or(0)
}
fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}
