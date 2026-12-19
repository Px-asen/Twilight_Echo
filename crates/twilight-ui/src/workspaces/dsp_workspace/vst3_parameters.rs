use super::*;

impl AudioWorkspaceView {
    pub(super) fn render_vst3_parameters(
        &self,
        node: &DspNodeView,
        pal: &WorkspacePalette,
        locale: crate::UiLocale,
    ) -> gpui::Div {
        const PAGE_SIZE: usize = 32;
        let visible: Vec<&Vst3ParameterView> =
            node.vst3_params.iter().filter(|p| !p.hidden).collect();
        let page_count = visible.len().max(1).div_ceil(PAGE_SIZE);
        let page = self.model.vst3_param_page.min(page_count.saturating_sub(1));
        let start = page * PAGE_SIZE;
        let slice = &visible[start.min(visible.len())..(start + PAGE_SIZE).min(visible.len())];

        let mut container = div().flex().flex_col().gap(px(8.0));
        if page_count > 1 {
            let on_prev = self.actions.on_set_vst3_page.clone();
            let on_next = self.actions.on_set_vst3_page.clone();
            container = container.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        BohrButton::new(
                            format!("{}-vst3-prev", self.id),
                            crate::l(locale, "上一页", "Previous"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(page == 0)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_prev {
                                    cb(page.saturating_sub(1), w, a);
                                }
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.fg_muted)
                            .child(if locale.is_en() {
                                format!(
                                    "{} / {} · {} params",
                                    page + 1,
                                    page_count,
                                    visible.len()
                                )
                            } else {
                                format!(
                                    "{} / {} · {} 个参数",
                                    page + 1,
                                    page_count,
                                    visible.len()
                                )
                            }),
                    )
                    .child(
                        BohrButton::new(
                            format!("{}-vst3-next", self.id),
                            crate::l(locale, "下一页", "Next"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(page + 1 >= page_count)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &on_next {
                                    cb(page + 1, w, a);
                                }
                            }),
                    ),
            );
        }

        for param in slice {
            let nid = node.id.clone();
            let pid = param.id;
            let on_set = self.actions.on_set_vst3_param.clone();
            if param.step_count == 1 {
                container = container.child(labeled_switch_row(
                    format!("{}-v3p-{pid}", self.id),
                    param.name.clone(),
                    param.unit.clone(),
                    param.normalized_value >= 0.5,
                    param.read_only,
                    move |checked, w, a| {
                        if let Some(cb) = &on_set {
                            cb(nid.clone(), pid, if checked { 1.0 } else { 0.0 }, w, a);
                        }
                    },
                    pal,
                ));
            } else {
                let step = if param.step_count > 1 {
                    1.0 / param.step_count as f64
                } else {
                    0.01
                };
                container = container.child(labeled_slider_row(
                    format!("{}-v3p-{pid}", self.id),
                    param.name.clone(),
                    param.unit.clone(),
                    param.normalized_value,
                    0.0,
                    1.0,
                    step,
                    param.read_only,
                    move |v, w, a| {
                        if let Some(cb) = &on_set {
                            cb(nid.clone(), pid, v, w, a);
                        }
                    },
                    pal,
                ));
            }
        }
        container
    }
}
