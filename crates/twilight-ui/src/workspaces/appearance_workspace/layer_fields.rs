//! Editable geometry, gradient, crop and mask of one selected layer.
use super::model::{AppearanceWorkspaceActions, AppearanceWorkspaceModel};
use crate::locale::{UiLocale, l};
use crate::{BohrInput, BohrSelect, SelectOption};
use gpui::{prelude::*, *};
use std::rc::Rc;
use twilight_theme::{
    ThemeAssetType, ThemeTone, WorkshopLayer, WorkshopLayerKind, WorkshopSurface,
};

type Update = Rc<dyn Fn(ThemeTone, WorkshopSurface, WorkshopLayer, &mut Window, &mut App)>;
struct FieldContext<'a> {
    id: &'a ElementId,
    tone: ThemeTone,
    surface: WorkshopSurface,
    layer: &'a WorkshopLayer,
    update: &'a Update,
}
impl FieldContext<'_> {
    fn field(
        &self,
        key: &str,
        label: &str,
        value: String,
        edit: impl Fn(&mut WorkshopLayer, &str) -> bool + 'static,
    ) -> Div {
        let (base, callback, tone, surface) = (
            self.layer.clone(),
            self.update.clone(),
            self.tone,
            self.surface,
        );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(80.))
            .gap(px(4.))
            .child(label.to_string())
            .child(
                BohrInput::new(format!("{}-ws-layer-{key}", self.id), value)
                    .commit_on_blur()
                    .on_submit(move |v, w, cx| {
                        let mut next = base.clone();
                        if edit(&mut next, v.as_ref()) {
                            callback(tone, surface, next, w, cx)
                        }
                    }),
            )
    }
    fn number(
        &self,
        key: &str,
        label: &str,
        value: f64,
        min: f64,
        max: f64,
        set: impl Fn(&mut WorkshopLayer, f64) + 'static,
    ) -> Div {
        self.field(key, label, value.to_string(), move |layer, input| {
            let Ok(v) = input.trim().parse::<f64>() else {
                return false;
            };
            if !v.is_finite() {
                return false;
            }
            set(layer, v.clamp(min, max));
            true
        })
    }
    fn color(
        &self,
        key: &str,
        label: &str,
        value: &str,
        set: impl Fn(&mut WorkshopLayer, String) + 'static,
    ) -> Div {
        self.field(key, label, value.into(), move |l, s| {
            let s = s.trim();
            if s.len() != 7 || !s.starts_with('#') || !s[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                return false;
            }
            set(l, s.to_owned());
            true
        })
    }
}
pub(super) fn render(
    id: &ElementId,
    m: &AppearanceWorkspaceModel,
    a: &AppearanceWorkspaceActions,
    locale: UiLocale,
) -> Div {
    let ws = &m.workshop;
    let layer = ws
        .project
        .layers
        .as_ref()
        .and_then(|p| p.for_tone(m.tone).get(&ws.active_surface))
        .and_then(|list| {
            list.iter()
                .find(|l| Some(l.id.as_str()) == ws.selected_layer_id.as_deref())
        });
    let (Some(selected_layer), Some(cb)) = (layer, &a.on_workshop_update_layer) else {
        return div().child(l(
            locale,
            "先在图层列表选择一个图层。",
            "Select a layer from the layer list first.",
        ));
    };
    let c = FieldContext {
        id,
        tone: m.tone,
        surface: ws.active_surface,
        layer: selected_layer,
        update: cb,
    };
    let row = || div().flex().gap(px(8.)).w_full();
    let mut panel = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(px(13.))
        .child(c.field("name", l(locale, "名称", "Name"), selected_layer.name.clone(), |l, v| {
            if v.trim().is_empty() {
                return false;
            }
            l.name = v.trim().into();
            true
        }))
        .child(
            row()
                .child(c.number(
                    "width",
                    l(locale, "宽度 (%)", "Width (%)"),
                    selected_layer.width,
                    1.,
                    300.,
                    |l, v| l.width = v,
                ))
                .child(c.number(
                    "height",
                    l(locale, "高度 (%)", "Height (%)"),
                    selected_layer.height,
                    1.,
                    300.,
                    |l, v| l.height = v,
                )),
        );
    if selected_layer.kind == WorkshopLayerKind::Gradient {
        panel = panel
            .child(
                row()
                    .child(c.color(
                        "from",
                        l(locale, "起始颜色", "Start Color"),
                        &selected_layer.color_start,
                        |l, v| l.color_start = v,
                    ))
                    .child(c.color(
                        "to",
                        l(locale, "结束颜色", "End Color"),
                        &selected_layer.color_end,
                        |l, v| l.color_end = v,
                    )),
            )
            .child(c.number(
                "angle",
                l(locale, "渐变角度 (°)", "Gradient Angle (°)"),
                selected_layer.angle,
                0.,
                360.,
                |l, v| l.angle = v,
            ));
    } else {
        let opts = std::iter::once(SelectOption::new("", l(locale, "选择图片", "Select Image")))
            .chain(
                ws.project
                    .assets
                    .iter()
                    .flatten()
                    .filter(|asset| asset.r#type == ThemeAssetType::Image)
                    .map(|asset| SelectOption::new(asset.id.clone(), asset.name.clone())),
            )
            .collect();
        let (layer, cb, tone, surf, toggle, close) = (
            selected_layer.clone(),
            cb.clone(),
            m.tone,
            ws.active_surface,
            a.on_toggle_dropdown.clone(),
            a.on_toggle_dropdown.clone(),
        );
        panel = panel.child(
            BohrSelect::new(
                format!("{id}-ws-layer-image"),
                selected_layer.asset_id.clone().unwrap_or_default(),
                opts,
            )
            .open(m.open_dropdown.as_deref() == Some("ws-layer-image"))
            .on_toggle(move |open, w, cx| {
                if let Some(cb) = &toggle {
                    cb(open.then(|| "ws-layer-image".into()), w, cx)
                }
            })
            .on_select(move |v, w, cx| {
                let mut next = layer.clone();
                next.asset_id = (!v.is_empty()).then(|| v.to_string());
                cb(tone, surf, next, w, cx);
                if let Some(cb) = &close {
                    cb(None, w, cx)
                }
            }),
        );
    }
    panel = panel.child(
        row()
            .child(c.color(
                "mask-color",
                l(locale, "遮罩颜色", "Mask Color"),
                &selected_layer.mask_color,
                |l, v| l.mask_color = v,
            ))
            .child(c.number(
                "mask-opacity",
                l(locale, "遮罩不透明度 (%)", "Mask Opacity (%)"),
                selected_layer.mask_opacity * 100.,
                0.,
                100.,
                |l, v| l.mask_opacity = v / 100.,
            )),
    );
    for (crop, label) in [
        (true, l(locale, "裁剪 (%)", "Crop (%)")),
        (false, l(locale, "边缘渐隐 (%)", "Edge Fade (%)")),
    ] {
        let e = if crop { &selected_layer.crop } else { &selected_layer.fade };
        let mut sides = div().flex().flex_wrap().gap(px(6.));
        for (side, value, text) in [
            ("top", e.top, l(locale, "上", "Top")),
            ("right", e.right, l(locale, "右", "Right")),
            ("bottom", e.bottom, l(locale, "下", "Bottom")),
            ("left", e.left, l(locale, "左", "Left")),
        ] {
            sides = sides.child(c.number(
                &format!("{}-{side}", if crop { "crop" } else { "fade" }),
                text,
                value,
                0.,
                49.,
                move |layer, v| {
                    let e = if crop {
                        &mut layer.crop
                    } else {
                        &mut layer.fade
                    };
                    match side {
                        "top" => e.top = v,
                        "right" => e.right = v,
                        "bottom" => e.bottom = v,
                        _ => e.left = v,
                    }
                },
            ));
        }
        panel = panel
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(sides);
    }
    panel
}
