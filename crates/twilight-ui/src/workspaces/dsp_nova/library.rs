//! The library page: the binding target, correction assets as a shelf, and the VST3 plugin manager.

use super::*;

/// The colour and glyph each asset kind wears.
fn asset_look(k: &Kit, kind: &str) -> (Hsla, Glyph) {
    match kind {
        "convolverIr" => (if k.dark { hex(0x7fd1c0) } else { hex(0x0b8172) }, Glyph::Wave),
        "correctionProfile" => (if k.dark { hex(0x86a9ff) } else { hex(0x2f5bcc) }, Glyph::Sliders),
        "vst3Preset" => (if k.dark { hex(0xc6a6ff) } else { hex(0x6941cf) }, Glyph::Plug),
        "vst3State" => (if k.dark { hex(0xffa98f) } else { hex(0xc0322f) }, Glyph::Stack),
        _ => (k.hue, Glyph::Folder),
    }
}

impl AudioWorkspaceView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn nova_library(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let wide = w.viewport_size().width.as_f32() >= 1180.;
        let banner = self.nova_binding(f, k, locale, w, cx);
        let assets = self.nova_assets(f, k, locale, w, cx);
        let plugins = self.nova_plugins(f, k, pal, locale, w, cx);
        div()
            .px(px(crate::nova::margin(28.)))
            .flex()
            .flex_col()
            .gap(px(crate::nova::space(18.)))
            .child(rise(self.nova_draft_bar(k, locale, "lib"), f.out(0.16, 0.7), f.travel(12.)))
            .child(rise(banner, f.out(0.22, 0.8), f.travel(14.)))
            .child(
                div()
                    .w_full()
                    .flex()
                    .when(!wide, |d| d.flex_col())
                    .items_start()
                    .gap(px(18.))
                    .child(rise(assets, f.out(0.28, 0.8), f.travel(16.)).flex_1().min_w_0().when(!wide, |d| d.w_full()))
                    .child(rise(plugins, f.out(0.34, 0.8), f.travel(16.)).when(wide, |d| d.w(px(440.)).flex_shrink_0()).when(!wide, |d| d.w_full())),
            )
    }

    /// Which node an asset would bind to, drawn as a target with the node at its centre.
    fn nova_binding(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, _w: &mut Window, _cx: &mut App) -> Div {
        let m = &self.model;
        let scene = m.scenes.iter().find(|s| s.id == m.selected_scene_id).map(|s| s.name.clone()).unwrap_or_else(|| "Default".to_string());
        let node = m.selected_node_id.as_ref().and_then(|id| m.nodes.iter().find(|n| &n.id == id)).or_else(|| m.nodes.first());
        let label = node.map(|n| n.kind.localized_label(locale)).unwrap_or_else(|| crate::l(locale, "未选定节点", "No node selected"));
        let supports = node.is_some_and(|n| matches!(n.kind, DspNodeKind::Equalizer | DspNodeKind::Convolver | DspNodeKind::Vst3Plugin));
        let t = f.draw_t(2.4);
        let ink = if supports { k.hue } else { k.faint };
        let target = gpui::canvas(
            |_, _, _| {},
            move |b, _, w, _| {
                let o = b.origin;
                let c = (o.x.as_f32() + b.size.width.as_f32() / 2., o.y.as_f32() + b.size.height.as_f32() / 2.);
                for (i, r) in [30., 21., 12.].into_iter().enumerate() {
                    let kk = k_ease(t, 0.25 + i as f32 * 0.12, 0.7);
                    ring(w, c, r * (0.6 + 0.4 * kk), 1.6, ink.opacity(kk * (0.28 + 0.2 * i as f32)));
                }
                disc(w, c, 5. * k_ease(t, 0.6, 0.5), ink);
            },
        )
        .size(px(72.))
        .flex_shrink_0();
        let go = self.actions.on_select_tab.clone();
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(18.))
            .p(px(18.))
            .pr(px(22.))
            .rounded(crate::nova::rad(28.))
            .bg(if supports { k.tone } else { k.card })
            .when(!supports, |d| d.shadow(lift(k.dark)))
            .child(target)
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().text_size(px(13.)).text_color(k.muted).whitespace_nowrap().child(crate::l(locale, "绑定目标", "Bind Target")))
                            .when(supports, |d| d.child(div().size(px(7.)).rounded_full().bg(k.green))),
                    )
                    .child(
                        div()
                            .text_size(px(19.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(k.ink)
                            .truncate()
                            .child(format!("{label} · {scene}")),
                    )
                    .child(caption(
                        k,
                        if supports {
                            crate::l(
                                locale,
                                "可直接点击下方资料的「绑定到当前节点」应用到效果链。",
                                "Click \"Bind to selected node\" on any asset below to apply it to the signal chain.",
                            )
                        } else {
                            crate::l(
                                locale,
                                "当前节点不使用外部资料。选择参数均衡器、卷积或 VST3 节点即可绑定。",
                                "This node does not use external assets. Select a Parametric EQ, Convolver, or VST3 node to bind.",
                            )
                        },
                    )),
            )
            .child(
                Pill::new(k, format!("{}-lib-gorack", self.id), crate::l(locale, "前往效果链", "Go to Rack"))
                    .trail(Glyph::Arrow)
                    .look(if supports { Look::Solid } else { Look::Plain })
                    .on_click(send(&go, AudioWorkspaceTab::DspRack)),
            )
    }

    /// Correction assets: import, filter, search and the shelf itself.
    fn nova_assets(&self, f: &Frame, k: &Kit, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let m = &self.model;
        let a = &self.actions;
        let en = locale.is_en();
        let node = m.selected_node_id.as_ref().and_then(|id| m.nodes.iter().find(|n| &n.id == id)).or_else(|| m.nodes.first());
        let target_node_id = node.map(|n| n.id.clone()).unwrap_or_default();
        let count_kind = |kind: &str| m.assets.iter().filter(|a| a.kind == kind).count();
        let query_lc = m.asset_query.trim().to_ascii_lowercase();
        let filtered: Vec<&DspAssetSummary> = m
            .assets
            .iter()
            .filter(|a| m.asset_filter == "all" || a.kind == m.asset_filter)
            .filter(|a| query_lc.is_empty() || a.name.to_ascii_lowercase().contains(&query_lc) || a.file_name.to_ascii_lowercase().contains(&query_lc))
            .collect();
        let kind_label = |kind: &str| -> String {
            match kind {
                "convolverIr" => crate::l(locale, "脉冲响应", "Impulse Response").to_string(),
                "correctionProfile" => crate::l(locale, "EQ 校正", "EQ Correction").to_string(),
                "vst3Preset" => crate::l(locale, "VST3 预设", "VST3 Preset").to_string(),
                "vst3State" => crate::l(locale, "VST3 状态", "VST3 State").to_string(),
                other => other.to_string(),
            }
        };

        let imports = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(Pill::new(k, format!("{}-ir-import", self.id), crate::l(locale, "导入 IR", "Import IR")).glyph(Glyph::Plus).look(Look::Solid).on_click(send(&a.on_library_op, DspLibraryOp::ImportIr)))
            .child(Pill::new(k, format!("{}-imp-eq", self.id), crate::l(locale, "导入 EQ 校正", "Import EQ Correction")).glyph(Glyph::Plus).on_click(send(&a.on_library_op, DspLibraryOp::ImportCorrection)))
            .child(
                Pill::new(k, format!("{}-imp-v3p", self.id), crate::l(locale, "VST3 预设", "VST3 Preset"))
                    .glyph(Glyph::Plus)
                    .on_click(send(&a.on_library_op, DspLibraryOp::ImportVst3Asset("vst3Preset".into()))),
            )
            .child(
                Pill::new(k, format!("{}-imp-v3s", self.id), crate::l(locale, "VST3 状态", "VST3 State"))
                    .glyph(Glyph::Plus)
                    .on_click(send(&a.on_library_op, DspLibraryOp::ImportVst3Asset("vst3State".into()))),
            );

        let mut filters = div().flex().flex_wrap().items_center().gap(px(6.));
        for (key_s, lbl, cnt) in [
            ("all", crate::l(locale, "全部", "All"), m.assets.len()),
            ("convolverIr", crate::l(locale, "脉冲响应", "Impulse Response"), count_kind("convolverIr")),
            ("correctionProfile", crate::l(locale, "EQ 校正", "EQ Correction"), count_kind("correctionProfile")),
            ("vst3Preset", crate::l(locale, "VST3 预设", "VST3 Preset"), count_kind("vst3Preset")),
            ("vst3State", crate::l(locale, "VST3 状态", "VST3 State"), count_kind("vst3State")),
        ] {
            let active = m.asset_filter == key_s;
            let s = glide(format!("{}-nova-libf-{key_s}", self.id), if active { 1. } else { 0. }, 0.3, f, w, cx);
            let id = format!("{}-lib-f-{key_s}", self.id);
            let audit = id.clone();
            let act = send(&a.on_library_op, DspLibraryOp::SetFilter(key_s.to_string()));
            let dot = if key_s == "all" { k.hue } else { asset_look(k, key_s).0 };
            filters = filters.child(
                div()
                    .on_children_prepainted(move |b, _, cx| crate::audit::record(audit.clone(), b, cx))
                    .id(key(id))
                    .h(px(32.))
                    .pl(px(12.))
                    .pr(px(5.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded_full()
                    .bg(mix(k.well, k.deep, s))
                    .cursor_pointer()
                    .hover(|st| st.opacity(0.88))
                    .role(gpui::Role::Button)
                    .aria_label(lbl)
                    .on_click(move |_, w, cx| act(w, cx))
                    .when(key_s != "all", |d| d.child(div().size(px(7.)).rounded_full().bg(mix(dot, white(), s))))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(mix(k.ink, white(), s)).whitespace_nowrap().child(lbl))
                    .child(
                        num(div())
                            .min_w(px(22.))
                            .h(px(22.))
                            .px(px(6.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(mix(k.card, white().opacity(0.2), s))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(mix(k.muted, white(), s))
                            .child(cnt.to_string()),
                    ),
            );
        }
        let on_search = a.on_library_op.clone();
        let search = div().w(px(230.)).child(
            SearchField::new(format!("{}-lib-search", self.id), m.asset_query.clone())
                .placeholder(crate::l(locale, "搜索资料...", "Search assets..."))
                .on_change(move |q, w, cx| {
                    if let Some(cb) = &on_search {
                        cb(DspLibraryOp::SetQuery(q), w, cx);
                    }
                }),
        );

        let mut shelf = div().flex().flex_col().gap(px(8.));
        if filtered.is_empty() {
            let t = f.draw_t(2.6);
            let (c1, c2, c3) = (asset_look(k, "convolverIr").0, asset_look(k, "correctionProfile").0, asset_look(k, "vst3Preset").0);
            let art = gpui::canvas(
                |_, _, _| {},
                move |b, _, w, _| {
                    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                    let (cw, ch) = (b.size.width.as_f32(), b.size.height.as_f32());
                    let c = (o.0 + cw / 2., o.1 + ch / 2.);
                    for (i, (col, ang)) in [(c3, -0.32_f32), (c2, 0.18), (c1, -0.04)].into_iter().enumerate() {
                        let kk = kb(t, 0.15 + i as f32 * 0.14, 0.8);
                        let lift_y = (1. - kk) * 26.;
                        let cc = (c.0 + (i as f32 - 1.) * 18. * kk, c.1 + lift_y - 4. + i as f32 * 3.);
                        let a = ang * kk + (t * 0.8 + i as f32).sin() * 0.02;
                        fill(w, &[turned(cc, 58., 74., 10., a)], col.opacity(0.22 + 0.2 * i as f32).opacity(kk.clamp(0., 1.)));
                    }
                    let kk = k_ease(t, 0.7, 0.6);
                    line(w, &[(c.0 - 12., c.1 + 2.), (c.0 - 4., c.1 - 8.), (c.0 + 4., c.1 + 6.), (c.0 + 12., c.1 - 4.)], false, 2., white().opacity(0.85 * kk));
                },
            )
            .w(px(160.))
            .h(px(120.));
            shelf = shelf.child(
                div()
                    .w_full()
                    .py(px(28.))
                    .rounded(crate::nova::rad(22.))
                    .bg(k.well)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(art)
                    .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(if m.assets.is_empty() {
                        crate::l(locale, "资料库还是空的", "The library is empty")
                    } else {
                        crate::l(locale, "当前筛选下没有匹配的资料", "No matching assets under current filter")
                    }))
                    .child(div().max_w(px(420.)).text_center().child(caption(
                        k,
                        crate::l(
                            locale,
                            "导入房间 / 耳机的脉冲响应 (IR) 或 REW、Equalizer APO、AutoEq 校正文件。",
                            "Import room/headphone impulse responses (IR) or REW, Equalizer APO, or AutoEq correction files.",
                        ),
                    ))),
            );
        } else {
            for (i, asset) in filtered.iter().enumerate() {
                let (col, g) = asset_look(k, &asset.kind);
                let kind_lbl = kind_label(&asset.kind);
                let meta = if en {
                    format!("{kind_lbl} · {} · {} KB · {} refs", asset.file_name, (asset.bytes / 1024).max(1), asset.ref_count)
                } else {
                    format!("{kind_lbl} · {} · {} KB · 引用 {} 次", asset.file_name, (asset.bytes / 1024).max(1), asset.ref_count)
                };
                let group = SharedString::from(format!("{}-nova-asset-{}", self.id, asset.id));
                let row = div()
                    .id(key(format!("{}-nova-asset-{}", self.id, asset.id)))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .p(px(10.))
                    .pr(px(12.))
                    .rounded(crate::nova::rad(20.))
                    .hover(|s| s.bg(k.well))
                    .child(
                        div()
                            .size(px(46.))
                            .flex_shrink_0()
                            .rounded(crate::nova::rad(15.))
                            .bg(col.opacity(if k.dark { 0.2 } else { 0.12 }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(glyph(g, 19., col)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).truncate().child(asset.name.clone()))
                            .child(div().text_size(px(12.5)).text_color(k.muted).truncate().child(meta)),
                    )
                    .when(asset.ref_count > 0, |d| d.child(chip(k, if en { format!("{} refs", asset.ref_count) } else { format!("引用 {}", asset.ref_count) }, Some(k.green))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                Pill::new(k, format!("{}-asset-bind-{}", self.id, asset.id), crate::l(locale, "绑定到当前节点", "Bind to selected node"))
                                    .glyph(Glyph::Path)
                                    .look(Look::Lit)
                                    .small()
                                    .disabled(target_node_id.is_empty())
                                    .on_click(send(&a.on_library_op, DspLibraryOp::BindAsset(asset.id.clone(), target_node_id.clone()))),
                            )
                            .child(
                                Pill::new(k, format!("{}-asset-remove-{}", self.id, asset.id), crate::l(locale, "删除", "Delete"))
                                    .look(Look::Quiet)
                                    .small()
                                    .on_click(send(&a.on_library_op, DspLibraryOp::RemoveAsset(asset.id.clone()))),
                            ),
                    );
                shelf = shelf.child(rise(row, f.out(0.34 + i.min(12) as f32 * 0.035, 0.6), f.travel(8.)));
            }
        }

        card(k)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading(k, crate::l(locale, "校正资料", "Correction Assets"), Some(m.assets.len().to_string())))
                    .child(imports),
            )
            .child(div().flex().flex_wrap().items_center().justify_between().gap(px(10.)).child(filters).child(search))
            .child(shelf)
    }

    /// The VST3 plugin manager: the switch, scan, the folders scanned and the catalog.
    #[allow(clippy::too_many_arguments)]
    fn nova_plugins(&self, f: &Frame, k: &Kit, pal: &WorkspacePalette, locale: crate::UiLocale, w: &mut Window, cx: &mut App) -> Div {
        let m = &self.model;
        let a = &self.actions;
        let en = locale.is_en();
        let node = m.selected_node_id.as_ref().and_then(|id| m.nodes.iter().find(|n| &n.id == id)).or_else(|| m.nodes.first());
        let target_node_id = node.map(|n| n.id.clone()).unwrap_or_default();
        let can_assign = node.is_some_and(|n| n.kind == DspNodeKind::Vst3Plugin);
        let enable = toggle(k, f, format!("{}-lib-vst3-en", self.id), m.vst3_enabled, false, send_bool(&a.on_vst3_op, DspVst3Op::ToggleEnabled), w, cx);

        let mut roots = div().flex().flex_wrap().items_center().gap(px(6.));
        for root in &m.vst3_scan_roots {
            let rm = a.on_vst3_op.clone();
            let root_del = root.clone();
            roots = roots.child(
                div()
                    .h(px(32.))
                    .max_w_full()
                    .pl(px(12.))
                    .pr(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded_full()
                    .bg(k.well)
                    .child(glyph(Glyph::Folder, 13., k.hue))
                    .child(div().min_w_0().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(k.ink).truncate().child(root.clone()))
                    .child(
                        div()
                            .id(key(format!("{}-rm-root-{}", self.id, root)))
                            .size(px(24.))
                            .flex_shrink_0()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(k.hover))
                            .role(gpui::Role::Button)
                            .aria_label(crate::l(locale, "移除目录", "Remove folder"))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                if let Some(cb) = &rm {
                                    cb(DspVst3Op::RemoveRoot(root_del.clone()), w, cx);
                                }
                            })
                            .child(glyph(Glyph::Close, 10., k.muted)),
                    ),
            );
        }
        roots = roots.child(Pill::new(k, format!("{}-vst3-add-root", self.id), crate::l(locale, "添加目录", "Add folder")).glyph(Glyph::Plus).small().on_click(send(&a.on_vst3_op, DspVst3Op::AddRoot)));

        let mut list = div().flex().flex_col().gap(px(8.));
        if m.vst3_catalog.is_empty() {
            let t = f.draw_t(2.4);
            let ink = k.hue;
            let spark = k.spark;
            let art = gpui::canvas(
                |_, _, _| {},
                move |b, _, w, _| {
                    let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
                    let c = (o.0 + b.size.width.as_f32() / 2., o.1 + b.size.height.as_f32() / 2.);
                    let kk = kb(t, 0.2, 0.9);
                    let gap = 16. * (1. - kk) + 3.;
                    // Two halves of a plug easing together.
                    fill(w, &[rrect(c.0 - 34. - gap, c.1 - 14., 32., 28., 9.)], ink.opacity(0.85));
                    fill(w, &[rrect(c.0 + gap + 2., c.1 - 14., 32., 28., 9.)], ink.opacity(0.35));
                    for dy in [-6., 6.] {
                        fill(w, &[rrect(c.0 - 2. - gap, c.1 + dy - 2.5, 10., 5., 2.5)], ink.opacity(0.85));
                    }
                    line(w, &[(c.0 - 66., c.1), (c.0 - 36. - gap, c.1)], false, 2.4, ink.opacity(0.6));
                    line(w, &[(c.0 + 36. + gap, c.1), (c.0 + 66., c.1)], false, 2.4, ink.opacity(0.3));
                    let s = k_ease(t, 0.9, 0.5);
                    star(w, (c.0 + 2., c.1 - 26.), 6. * s, spark);
                },
            )
            .w(px(160.))
            .h(px(80.));
            list = list.child(
                div()
                    .w_full()
                    .py(px(22.))
                    .rounded(crate::nova::rad(22.))
                    .bg(k.well)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .child(art)
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(crate::l(locale, "尚未扫描结果", "No scan results yet"))),
            );
        } else {
            for (i, slot) in m.vst3_catalog.iter().enumerate() {
                let is_q = slot.quarantined || slot.status == "quarantined";
                let initial = slot.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "·".into());
                let row = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(14.))
                    .rounded(crate::nova::rad(20.))
                    .bg(if is_q { k.amber.opacity(0.1) } else { k.well })
                    .opacity(if slot.enabled || is_q { 1. } else { 0.72 })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .size(px(40.))
                                    .flex_shrink_0()
                                    .rounded(crate::nova::rad(13.))
                                    .bg(if is_q { k.amber.opacity(0.2) } else { k.tone })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if is_q { k.amber } else { k.hue })
                                    .child(initial),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .min_w_0()
                                            .child(div().min_w_0().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).truncate().child(format!("{} · {}", slot.name, slot.vendor)))
                                            .when(slot.has_editor, |d| d.child(crate::workspaces::badge_pill(crate::l(locale, "原生界面", "Native UI"), pal.primary, pal.primary_soft))),
                                    )
                                    .child(div().text_size(px(12.)).text_color(if is_q { k.amber } else { k.muted }).truncate().child(if en {
                                        format!("{} · Status: {}", slot.path, slot.status)
                                    } else {
                                        format!("{} · 状态: {}", slot.path, slot.status)
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .when(is_q, |d| {
                                d.child(
                                    Pill::new(k, format!("{}-lib-unq-{}", self.id, slot.catalog_id), crate::l(locale, "解除隔离", "Unquarantine"))
                                        .glyph(Glyph::Refresh)
                                        .small()
                                        .on_click(send(&a.on_vst3_op, DspVst3Op::Unquarantine(slot.catalog_id.clone()))),
                                )
                            })
                            .child(
                                Pill::new(
                                    k,
                                    format!("{}-lib-en-{}", self.id, slot.catalog_id),
                                    if slot.enabled { crate::l(locale, "禁用", "Disable") } else { crate::l(locale, "启用", "Enable") },
                                )
                                .glyph(Glyph::Power)
                                .look(if slot.enabled { Look::Plain } else { Look::Lit })
                                .small()
                                .on_click(send(&a.on_vst3_op, DspVst3Op::SetPluginEnabled(slot.catalog_id.clone(), !slot.enabled))),
                            )
                            .when(can_assign, |d| {
                                let cb = a.on_assign_vst3.clone();
                                let (nid, cid) = (target_node_id.clone(), slot.catalog_id.clone());
                                d.child(
                                    Pill::new(k, format!("{}-lib-bindv3-{}", self.id, slot.catalog_id), crate::l(locale, "加载到节点", "Load into node"))
                                        .glyph(Glyph::Arrow)
                                        .look(Look::Solid)
                                        .small()
                                        .on_click(move |w, cx| {
                                            if let Some(cb) = &cb {
                                                cb(nid.clone(), cid.clone(), w, cx);
                                            }
                                        }),
                                )
                            }),
                    );
                list = list.child(rise(row, f.out(0.4 + i.min(12) as f32 * 0.04, 0.6), f.travel(8.)));
            }
        }

        card(k)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(heading(k, crate::l(locale, "插件管理", "Plugin Manager"), Some(m.vst3_catalog.len().to_string())))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(div().flex().items_center().gap(px(8.)).child(enable).child(div().text_size(px(13.)).text_color(k.ink).child(crate::l(locale, "启用 VST3", "Enable VST3"))))
                            .child(Pill::new(k, format!("{}-lib-scan-vst3", self.id), crate::l(locale, "扫描插件", "Scan Plugins")).glyph(Glyph::Refresh).on_click(fire(&a.on_scan_vst3))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(14.))
                    .rounded(crate::nova::rad(20.))
                    .border_1()
                    .border_color(k.line)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(k.ink).child(crate::l(locale, "扫描目录", "Scan Folders")))
                            .child(caption(k, crate::l(locale, "插件仅在这些目录中查找", "Plugins are searched only in these folders"))),
                    )
                    .child(roots),
            )
            .child(list)
    }
}

/// Like `send`, for an op built from the new switch state.
fn send_bool<T: Clone + 'static>(cb: &Cb<T>, make: fn(bool) -> T) -> impl Fn(bool, &mut Window, &mut App) + 'static {
    let cb = cb.clone();
    move |v, w, cx| {
        if let Some(cb) = &cb {
            cb(make(v), w, cx);
        }
    }
}

/// `k` under another name, for canvases where a `k: &Kit` is in scope.
fn k_ease(t: f32, delay: f32, dur: f32) -> f32 {
    k(t, delay, dur)
}
