//! Legacy saved queries keep their track-level AST and evaluator, including fields
//! that cannot be represented by the recording/release Focus contract.
use super::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*, px};
use serde_json::Value;

fn describe(node: &Value) -> gpui::Div {
    let text = |key: &str| node[key].as_str().unwrap_or_default().to_owned();
    let bounds = |low: &str, high: &str| {
        format!(
            "{} 至 {}",
            node[low]
                .as_number()
                .map(ToString::to_string)
                .unwrap_or_else(|| "不限".into()),
            node[high]
                .as_number()
                .map(ToString::to_string)
                .unwrap_or_else(|| "不限".into())
        )
    };
    let kind = text("type");
    let label = match kind.as_str() {
        "all" => "全部满足 (AND)".into(),
        "any" => "任一满足 (OR)".into(),
        "not" => "不满足 (NOT)".into(),
        "genre" => format!("流派及子流派：{}", text("genre_id")),
        "tag" => format!("标签：{}", text("tag_id")),
        "rating" => format!(
            "评分步数 (2 步 = 1 星)：{}",
            bounds("min_steps", "max_steps")
        ),
        "year" => format!("曲目年份：{}", bounds("min", "max")),
        "source" => {
            let f = &node["filter"];
            let parts = [
                ("kind", "格式/类型"),
                ("provider", "来源"),
                ("sourceId", "来源条目"),
                ("availability", "可用性"),
            ]
            .into_iter()
            .filter_map(|(k, l)| f[k].as_str().map(|v| format!("{l}：{v}")))
            .collect::<Vec<_>>();
            format!(
                "来源（同时满足） · {}",
                if parts.is_empty() {
                    "不限".into()
                } else {
                    parts.join(" · ")
                }
            )
        }
        "preference" => format!("偏好：{}", text("state")),
        "automaticPlaybackBlocked" => format!(
            "自动播放屏蔽：{}",
            if node["blocked"] == true {
                "是"
            } else {
                "否"
            }
        ),
        "lastPlayed" => format!("最近 {} 天播放过", node["days"]),
        "notPlayedWithinDays" => format!("最近 {} 天未播放", node["days"]),
        "classification" => format!("分类 {}：{}", text("dimension"), text("value")),
        "text" => format!("关键词：{}", text("query")),
        _ => "未知条件".into(),
    };
    let mut body = div().flex().flex_col().gap(px(6.)).pl(px(12.)).child(label);
    for child in node["children"].as_array().into_iter().flatten() {
        body = body.child(describe(child));
    }
    if node["child"].is_object() {
        body = body.child(describe(&node["child"]));
    }
    body
}
impl LocalPagesView {
    pub(super) fn render_legacy_focus_controls(
        &self,
        bg: gpui::Rgba,
        border: gpui::Rgba,
        pill: gpui::Rgba,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let focus = w
            .use_keyed_state("legacy-focus-name", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let edit = self.actions.clone();
        let mut row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .p(px(12.))
            .bg(bg)
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .child("旧版曲目方案")
            .child(
                twilight_ui::BohrInput::new(
                    "legacy-focus-name",
                    self.model.curation.focus_preset_name_draft.clone(),
                )
                .placeholder("另存方案名称")
                .track_focus(focus)
                .on_change(move |s, _, _| {
                    edit.dispatch(&LocalPagesAction::Curation(
                        CurationAction::FocusPresetNameDraft(s),
                    ))
                }),
            );
        for (label, action) in [
            ("保存方案", CurationAction::FocusSavePreset),
            ("播放筛选曲目", CurationAction::FocusPlay),
            ("打开完整 Focus 编辑器", CurationAction::FocusClear),
        ] {
            let actions = self.actions.clone();
            row = row.child(
                div()
                    .id(SharedString::from(label))
                    .p(px(8.))
                    .bg(pill)
                    .rounded(px(8.))
                    .cursor_pointer()
                    .on_click(move |_, _, _| {
                        actions.dispatch(&LocalPagesAction::Curation(action.clone()))
                    })
                    .child(label),
            );
        }
        row
    }
    pub(super) fn render_legacy_focus(
        &self,
        ast: &Value,
        bg: gpui::Rgba,
        border: gpui::Rgba,
        muted: gpui::Rgba,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = &self.model.curation;
        let name = c
            .focus_presets
            .iter()
            .find(|p| Some(&p.id) == c.active_focus_preset_id.as_ref())
            .map(|p| p.name.as_str())
            .unwrap_or("旧版方案");
        let mut actions = div().flex().gap(px(8.));
        for (id, label, action) in [
            (
                "mf-legacy-play",
                "播放筛选曲目",
                LocalPagesAction::Curation(CurationAction::FocusPlay),
            ),
            (
                "mf-legacy-refresh",
                "刷新结果",
                LocalPagesAction::RefreshLibrary,
            ),
            (
                "mf-legacy-new",
                "打开完整 Focus 编辑器",
                LocalPagesAction::Curation(CurationAction::FocusClear),
            ),
            (
                "mf-legacy-delete",
                "删除旧方案",
                LocalPagesAction::Curation(CurationAction::FocusDeletePreset(
                    c.active_focus_preset_id.clone().unwrap_or_default(),
                )),
            ),
        ] {
            let dispatch = self.actions.clone();
            actions = actions.child(
                div()
                    .p(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .cursor_pointer()
                    .on_children_prepainted(move |b, _, cx| {
                        twilight_ui::audit::record(id.into(), b, cx)
                    })
                    .id(SharedString::from(id))
                    .on_click(move |_, _, _| dispatch.dispatch(&action))
                    .child(label),
            );
        }
        div()
            .id("legacy-focus-scroll")
            .max_h(px(320.))
            .overflow_y_scroll()
            .p(px(16.))
            .rounded(px(12.))
            .bg(bg)
            .border_1()
            .border_color(border)
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_size(px(13.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(format!("{name} · 旧版曲目方案 · {} 首", c.focus_total)),
            )
            .child(div().text_color(muted).child(
                "按原有曲目、来源与相对时间条件计算。新建录音或发行查询请打开完整 Focus 编辑器。",
            ))
            .child(describe(ast))
            .when_some(c.focus_error.as_ref(), |d, e| d.child(e.clone()))
            .child(actions)
            .into_any_element()
    }
}
