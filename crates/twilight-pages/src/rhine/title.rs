//! Rolling title paint; the accessible title always retains the complete media name.
use super::{
    title_layout,
    title_model::{Frame, Kind, Layout, split},
};
use crate::home_text::TrackedText;
use gpui::{prelude::*, *};

pub(super) fn shelf(
    title: String,
    layout: Layout,
    frame: Frame,
    ink: Hsla,
    muted: Hsla,
) -> AnyElement {
    let audit_title = title.clone();
    let audit_frame = frame.clone();
    let audit_layout = layout.clone();
    div().id("rhine-shelf-title").role(Role::Label).aria_label(title)
        .relative().w_full().h(px(frame.height)).flex_shrink_0()
        .child(canvas(move |bounds,_,cx| {
            twilight_ui::audit::record("rhine-shelf-title".into(),vec![bounds],cx);
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let audit=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                let parts=split(&audit_title);
                audit.values.insert("rhine-title-state".into(),serde_json::json!({
                    "title":audit_title,"main":parts.main,"translation":parts.translation,
                    "size":audit_layout.size,"height":audit_frame.height,"targetHeight":audit_layout.height,
                    "moving":audit_frame.moving,"glyphs":audit_layout.glyphs.iter().map(|g|serde_json::json!({
                        "key":g.key,"text":g.text,"x":g.x,"y":g.y,"width":g.width,"height":g.height,"size":g.size
                    })).collect::<Vec<_>>(),
                    "slots":audit_frame.slots.iter().map(|s|serde_json::json!({
                        "key":s.key,"x":s.x,"y":s.y,"width":s.width,"height":s.height,"roll":s.roll,
                        "faces":s.faces.iter().map(|f|f.text.as_str()).collect::<Vec<_>>()
                    })).collect::<Vec<_>>()
                }).to_string());
            }
        },move |bounds,_,window,cx| {
            let edge=layout.size*0.08;
            let outer=Bounds::new(bounds.origin-point(px(edge),px(edge)),size(bounds.size.width+px(edge*2.),bounds.size.height+px(edge*2.)));
            window.with_content_mask(Some(ContentMask {bounds:outer}),|window| {
                for slot in &frame.slots {
                    let pad=slot.faces.iter().map(|f|f.size*0.15).fold(0.,f32::max);
                    let mask=Bounds::new(bounds.origin+point(px(slot.x-pad),px(slot.y)),size(px(slot.width+pad*2.),px(slot.height)));
                    window.with_content_mask(Some(ContentMask {bounds:mask}),|window| {
                        let mut offset=-slot.roll;
                        for face in &slot.faces {
                            if !face.text.is_empty()&&offset+face.height>0.&&offset<slot.height {
                                let weight=if face.kind==Kind::Main{FontWeight::BOLD}else{FontWeight::SEMIBOLD};
                                let line=title_layout::shape(&face.text,face.size,face.tracking,weight,window);
                                let color=if face.kind==Kind::Main{ink}else{muted};
                                let full_height=slot.faces.iter().map(|f|f.height).fold(slot.height,f32::max);
                                let fade_mask=Bounds::new(mask.origin,size(mask.size.width,px(full_height)));
                                let edge=slot.faces.iter().map(|f|f.size).fold(face.size,f32::max)*0.02;
                                super::text_paint::faded_line(&line,bounds.origin+point(px(slot.x),px(slot.y+offset)),face.height,fade_mask,edge,color,1.,window);
                            }
                            offset+=face.height;
                        }
                    });
                }
            });
        }).size_full()).into_any_element()
}

pub(super) fn album(
    title: &str,
    font_size: f32,
    muted: Hsla,
    redaction: super::redaction::Redaction,
) -> AnyElement {
    let parts = split(title);
    let main = parts.main.to_owned();
    let translation = parts.translation.to_owned();
    div()
        .on_children_prepainted(move |bounds, window, cx| {
            if let Some(b) = bounds.first() {
                redaction.title_rows(0, *b, &main, font_size, font_size * 1.22, -0.6, window);
            }
            if let Some(b) = bounds.get(1) {
                redaction.title_rows(
                    1,
                    *b,
                    &translation,
                    font_size * 0.5,
                    font_size * 0.5 * 1.45,
                    font_size * 0.005,
                    window,
                );
            }
            twilight_ui::audit::record("rhine-album-title".into(), bounds, cx)
        })
        .id("rhine-album-title")
        .role(Role::Label)
        .aria_label(title.to_owned())
        .w_full()
        .text_size(px(font_size))
        .font_family(title_layout::DEMIBOLD)
        .line_height(px(font_size * 1.22))
        .font_weight(FontWeight::SEMIBOLD)
        .child(
            TrackedText::new("rhine-album-title-main", parts.main.to_owned())
                .tracking(px(-0.6))
                .fractional_line_height()
                .line_clamp(usize::MAX),
        )
        .when(!parts.translation.is_empty(), |d| {
            d.child(
                div()
                    .mt(px(font_size * 0.5 * 0.48))
                    .text_size(px(font_size * 0.5))
                    .line_height(px(font_size * 0.5 * 1.45))
                    .text_color(muted)
                    .child(
                        TrackedText::new(
                            "rhine-album-title-translation",
                            parts.translation.to_owned(),
                        )
                        .tracking(px(font_size * 0.5 * 0.01))
                        .fractional_line_height()
                        .line_clamp(usize::MAX),
                    ),
            )
        })
        .into_any_element()
}
