//! Project metadata and installed-source candidates share the original Workshop form.
use super::{model::*, workshop_parameter_controls as controls};
use crate::{
    BohrInput, audit,
    locale::{UiLocale, l},
    workspaces::WorkspacePalette,
};
use gpui::{prelude::*, *};
use std::rc::Rc;

type Action = Option<Rc<dyn Fn(&mut Window, &mut App)>>;
fn button(
    id: &str,
    label: &str,
    enabled: bool,
    pal: &WorkspacePalette,
    action: Action,
) -> Stateful<Div> {
    controls::button(
        id.into(),
        label.into(),
        enabled,
        pal,
        Rc::new(move |w, cx| {
            if let Some(cb) = &action {
                cb(w, cx)
            }
        }),
    )
}

pub(super) fn render(
    id: &ElementId,
    model: &AppearanceWorkspaceModel,
    actions: &AppearanceWorkspaceActions,
    pal: &WorkspacePalette,
    locale: UiLocale,
) -> Div {
    let ws = &model.workshop;
    let p = &ws.project;
    let ready = !ws.checking_base;
    let valid = ws.invalid_meta.is_empty();
    let mut panel = div()
        .flex()
        .flex_col()
        .text_size(px(15.))
        .line_height(px(22.5));
    for (key, suffix, label, value) in [
        ("name", "name", l(locale, "名称", "Name"), &p.name),
        ("author", "author", l(locale, "作者", "Author"), &p.author),
        ("version", "ver", l(locale, "版本", "Version"), &p.version),
        (
            "description",
            "desc",
            l(locale, "描述", "Description"),
            &p.description,
        ),
    ] {
        let change = actions.on_workshop_meta_field.clone();
        let value = ws.invalid_meta.get(key).unwrap_or(value).clone();
        panel = panel.child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .mb(px(12.))
                .child(label)
                .child(
                    BohrInput::new(format!("{id}-ws-meta-{suffix}"), value)
                        .font_size(15.)
                        .bg(white())
                        .border_1()
                        .border_color(rgb(0x858d99))
                        .rounded(px(8.))
                        .w_full()
                        .h(px(if key == "description" { 63. } else { 35. }))
                        .when(key == "description", |input| {
                            input.multiline(2).row_metrics(22.5, 8.)
                        })
                        .disabled(!ready)
                        .on_change(move |value, w, cx| {
                            if let Some(cb) = &change {
                                cb(key.into(), value, w, cx)
                            }
                        }),
                ),
        );
    }
    if !valid {
        panel = panel.child(
            div()
                .id("appearance-workshop-project-invalid-meta")
                .role(Role::Alert)
                .text_color(rgb(0xb42318))
                .mb(px(8.))
                .child(l(
                    locale,
                    "补全名称和版本后才能保存或切换项目。",
                    "Complete the name and version before saving or switching projects.",
                )),
        );
    }
    panel = panel
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(button(
                    "appearance-workshop-project-duplicate",
                    l(locale, "复制项目", "Duplicate Project"),
                    ready && valid,
                    pal,
                    actions.on_workshop_duplicate.clone(),
                ))
                .child(button(
                    "appearance-workshop-project-delete",
                    l(locale, "删除项目…", "Delete Project…"),
                    ready,
                    pal,
                    actions.on_workshop_delete.clone(),
                )),
        )
        .child(div().flex().child(button(
            "appearance-workshop-project-restore",
            l(locale, "恢复上次应用版本", "Restore Applied Version"),
            ready && p.last_applied.is_some(),
            pal,
            actions.on_workshop_restore_applied.clone(),
        )))
        .child(
            div()
                .relative()
                .mt(px(6.))
                .mb(px(12.))
                .text_size(px(13.))
                .line_height(px(20.8))
                .flex()
                .flex_col()
                .child(format!(
                    "{}{} {}",
                    l(locale, "来源：", "Source: "),
                    p.base.plugin_id.as_deref().unwrap_or(l(
                        locale,
                        "内置模板",
                        "Built-in Template"
                    )),
                    p.base.version.as_deref().unwrap_or_default()
                ))
                .child(format!(
                    "{}{}",
                    l(locale, "许可：", "License: "),
                    p.base.license
                ))
                .child(
                    canvas(
                        |b, _, _| b,
                        |b, _, _, cx| {
                            audit::record("appearance-workshop-project-source".into(), vec![b], cx)
                        },
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(button(
                    "appearance-workshop-project-export",
                    l(locale, "导出可编辑项目", "Export Editable Project"),
                    ready && valid,
                    pal,
                    actions.on_workshop_export_project.clone(),
                ))
                .child(button(
                    "appearance-workshop-project-pack",
                    l(locale, "导出独立 .tep", "Export Standalone .tep"),
                    ws.can_finish(),
                    pal,
                    actions.on_workshop_export_tep.clone(),
                )),
        );
    if p.base.plugin_id.is_some() {
        panel = panel.child(div().flex().child(button(
            "appearance-workshop-base-check",
            if ready {
                l(locale, "检查基础主题更新", "Check Base Theme Update")
            } else {
                l(locale, "正在检查…", "Checking…")
            },
            ready,
            pal,
            actions.on_workshop_update_base.clone(),
        )));
    }
    if let Some(candidate) = &ws.candidate {
        panel=panel.child(div().flex_shrink_0().relative().flex().flex_col()
            .child(format!("{}{}{}",l(locale,"正在预览来源 ","Previewing source "),candidate.version.as_deref().unwrap_or_default(),l(locale,"。个人参数声明保留；采用后请查看参数兼容性诊断。",". Personal parameters are preserved; review compatibility diagnostics after adoption.")))
            .child(div().flex().flex_wrap()
                .child(button("appearance-workshop-base-adopt",l(locale,"采用新基础","Adopt New Base"),ready,pal,actions.on_workshop_adopt_base.clone()))
                .child(button("appearance-workshop-base-cancel",l(locale,"取消候选预览","Cancel Candidate Preview"),true,pal,actions.on_workshop_cancel_base.clone())))
            .child(canvas(|b,_,_|b,|b,_,_,cx|audit::record("appearance-workshop-base-candidate".into(),vec![b],cx)).absolute().inset_0()));
    }
    if p.editor.is_none() && p.base.editor.is_none() {
        panel=panel.child(div().mt(px(6.)).mb(px(12.)).text_size(px(13.)).line_height(px(20.8)).child(l(locale,"来源没有专属参数，可调整标准外观，或切换专业模式自行设计参数。","This source has no custom parameters. Adjust the standard appearance or design parameters in professional mode.")));
    }
    panel
}
