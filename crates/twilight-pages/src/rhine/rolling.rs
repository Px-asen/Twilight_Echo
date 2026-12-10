//! Shelf's ten rolling text/number fields and their ordinary wrapping fallback.
use super::{rolling_model as model, text_paint, title_layout};
use gpui::{prelude::*, *};
use std::{collections::HashMap, time::Instant};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
pub(super) struct Style {
    pub size: f32,
    pub line: f32,
    pub tracking: f32,
    pub weight: f32,
    pub ink: Hsla,
    pub tabular: bool,
}
impl Style {
    fn family(&self) -> &'static str {
        if self.weight == 300. {
            "Twilight Rhine Light"
        } else if self.weight == 600. {
            title_layout::DEMIBOLD
        } else if self.weight == 700. {
            "Twilight Rhine Bold"
        } else {
            "Twilight Rhine Regular"
        }
    }
    pub(super) fn shape(&self, text: &str, window: &Window) -> LineLayout {
        let mut run = window.text_style().to_run(text.len());
        run.font = gpui::font(self.family());
        run.font.weight = FontWeight(if self.weight == 500. {
            400.
        } else {
            self.weight
        });
        let mut features = vec![("kern".into(), 1)];
        if self.tabular {
            features.push(("tnum".into(), 1));
        }
        run.font.features = FontFeatures(std::sync::Arc::new(features));
        let line =
            window
                .text_system()
                .shape_line(text.to_owned().into(), px(self.size), &[run], None);
        let mut output = LineLayout {
            font_size: line.font_size,
            width: line.width,
            ascent: line.ascent,
            descent: line.descent,
            runs: line.runs.clone(),
            len: line.len(),
        };
        let starts: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
        for run in &mut output.runs {
            for (index, position) in run.glyphs.indexed_positions_mut() {
                let i = starts
                    .partition_point(|i| *i <= index)
                    .saturating_sub(1);
                position.x += px(i as f32 * self.tracking);
            }
        }
        output.width += px(starts.len() as f32 * self.tracking);
        output
    }
    /// Keep the complete shaped advance, including leading/trailing spaces.
    /// Adjacent inline prefixes must not each round their width to a pixel.
    pub(super) fn label(&self, id: &'static str, text: &str, window: &Window) -> AnyElement {
        self.inline(id, &[(id, text, 0., 0.)], window)
    }
    pub(super) fn inline(
        &self,
        id: &'static str,
        parts: &[(&'static str, &str, f32, f32)],
        window: &Window,
    ) -> AnyElement {
        let mut width = px(0.);
        let mut text = String::new();
        let spans = parts
            .iter()
            .map(|(key, value, before, after)| {
                let line = self.shape(value, window);
                width += px(*before);
                let x = width;
                width += line.width + px(*after);
                text.push_str(value);
                (*key, line, x)
            })
            .collect::<Vec<_>>();
        let boxes = spans
            .iter()
            .map(|(key, line, x)| (*key, *x, line.width))
            .collect::<Vec<_>>();
        let style = *self;
        div()
            .id(id)
            .role(Role::Label)
            .aria_label(text)
            .relative()
            .w(width)
            .h(px(style.line))
            .flex_shrink_0()
            .child(
                canvas(
                    move |bounds, _, cx| {
                        twilight_ui::audit::record(id.into(), vec![bounds], cx);
                        for (key, x, width) in &boxes {
                            twilight_ui::audit::record(
                                (*key).into(),
                                vec![Bounds::new(
                                    bounds.origin + point(*x, px(0.)),
                                    size(*width, px(style.line)),
                                )],
                                cx,
                            );
                        }
                    },
                    move |bounds, _, window, cx| {
                        for (_, line, x) in &spans {
                            let decoration = DecorationRun {
                                len: line.len as u32,
                                color: style.ink,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let _ = line.paint(
                                bounds.origin + point(*x, px(0.)),
                                px(style.line),
                                TextAlign::Left,
                                None,
                                &[decoration],
                                window,
                                cx,
                            );
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}
struct Field {
    state: model::State,
    layout: model::Layout,
    clock: Instant,
}
#[derive(Default)]
pub(super) struct Fields {
    fields: HashMap<&'static str, Field>,
    pub row_direction: i8,
    pub lane_direction: i8,
    pub code_direction: i8,
}
impl Fields {
    pub fn navigate(&mut self, lane: i32, row: i32) {
        self.row_direction = if lane == 0 { row.signum() as i8 } else { 0 };
        self.lane_direction = if lane != 0 { lane.signum() as i8 } else { 0 };
        self.code_direction = if lane != 0 {
            lane.signum() as i8
        } else {
            row.signum() as i8
        };
    }
    pub fn clear(&mut self) {
        self.fields.clear();
    }
    pub fn label(
        &mut self,
        id: &'static str,
        text: String,
        style: Style,
        width: Option<f32>,
        digits: bool,
        direction: i8,
        enabled: bool,
        speed: f32,
        window: &Window,
    ) -> AnyElement {
        let signature = format!(
            "{}/{}/{}/{}/{}",
            style.family(),
            style.size,
            style.line,
            style.tracking,
            style.tabular
        );
        let now = Instant::now();
        let field = self.fields.entry(id).or_insert_with(|| Field {
            state: Default::default(),
            layout: Default::default(),
            clock: now,
        });
        if field.layout.text != text || field.layout.signature != signature {
            let zero = style.shape("0", window).width.as_f32();
            let clusters: Vec<_> = text.graphemes(true).collect();
            let mut x = 0.;
            let glyphs = clusters
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    let width = if style.tabular && g.chars().all(|c| c.is_ascii_digit()) {
                        zero
                    } else {
                        style.shape(g, window).width.as_f32()
                    };
                    let glyph = model::Glyph {
                        key: if digits {
                            format!("digit:{}", clusters.len() - i - 1)
                        } else {
                            format!("char:{i}")
                        },
                        text: (*g).into(),
                        x,
                        width,
                        digit: if digits { g.parse().ok() } else { None },
                    };
                    x += width;
                    glyph
                })
                .collect();
            field.layout = model::Layout {
                text: text.clone(),
                width: x,
                height: style.line,
                signature,
                glyphs,
            };
        }
        let wrapped = width.is_some_and(|w| field.layout.width > w);
        let dt = now.duration_since(field.clock).as_secs_f32() * speed;
        field.clock = now;
        let frame = field
            .state
            .update(&field.layout, enabled && !wrapped, direction, dt);
        let audit_frame = frame.clone();
        let audit_text = text.clone();
        let width = width;
        let frame_width = frame.width;
        let frame_height = frame.height;
        let audit=canvas(move|bounds,_,cx| {
            twilight_ui::audit::record(id.into(),vec![bounds],cx);
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                let a=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                a.values.insert(format!("{id}-motion"),serde_json::json!({"text":audit_text,"wrapped":wrapped,"moving":audit_frame.moving,"width":audit_frame.width,"height":audit_frame.height,"slots":audit_frame.slots.iter().map(|s|serde_json::json!({"key":s.key,"x":s.x,"width":s.width,"opacity":s.opacity,"faces":s.faces.iter().map(|f|serde_json::json!({"text":f.text,"y":f.y})).collect::<Vec<_>>()})).collect::<Vec<_>>()} ).to_string());
            }
        },move|bounds,_,window,_| {
            if wrapped{return;}
            for slot in &frame.slots {
                if slot.opacity<=0.{continue;}
                let mask=Bounds::new(bounds.origin+point(px(slot.x-style.size*0.15),px(0.)),size(px(slot.width+style.size*0.3),px(frame.height)));
                for face in &slot.faces {
                    let line=style.shape(&face.text,window);
                    let center=(slot.width-line.width.as_f32())*0.5;
                    text_paint::faded_line(&line,bounds.origin+point(px(slot.x+center),px(face.y)),frame.height,mask,style.size*0.08,style.ink,slot.opacity,window);
                }
            }
        }).absolute().inset_0();
        let mut d = div()
            .id(id)
            .role(Role::Label)
            .aria_label(text.clone())
            .relative()
            .flex_shrink_0();
        if wrapped {
            d = d
                .w(px(width.unwrap()))
                .font_family(style.family())
                .font_weight(FontWeight(if style.weight == 500. {
                    400.
                } else {
                    style.weight
                }))
                .text_size(px(style.size))
                .line_height(px(style.line))
                .text_color(style.ink)
                .child(text);
        } else {
            d = d.w(px(frame_width)).h(px(frame_height));
        }
        d.child(audit).into_any_element()
    }
}
