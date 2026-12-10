use super::{Ui, rise::Stage, sky::SHEET};
use gpui::{prelude::*, *};
use std::rc::Rc;
use twilight_theme::native_style::{
    ComputedStyle, Element as Node, ElementTree, Length, MediaEnvironment, keyframes::Effect,
};
use twilight_ui::ActiveThemeState;

const NOTES: [&str; 6] = [
    "music-note",
    "music-notes",
    "music-note-simple",
    "music-notes-simple",
    "music-note",
    "music-notes",
];
struct Note {
    left: f32,
    size: f32,
    fx: Option<Effect>,
}
struct Bar {
    height: f32,
    fx: Option<Effect>,
}
struct Sheet {
    notes: [Note; 6],
    bars: [Bar; 5],
    spin: Option<Effect>,
    height: f32,
    width: f32,
    gap: f32,
    bottom: f32,
}
#[derive(PartialEq)]
struct Key {
    size: [f32; 2],
    font: String,
    ease: String,
    dark: bool,
}
#[derive(Clone)]
pub(super) struct Parts {
    sheet: Rc<Sheet>,
    fitted: Rc<std::cell::Cell<f32>>,
    stage: Stage,
    accent: Hsla,
}
fn number(v: Option<Length>, default: f32) -> f32 {
    match v {
        Some(Length::Px(x) | Length::Percent(x)) => x,
        _ => default,
    }
}
impl Parts {
    pub fn new(u: &Ui<'_>, w: &mut Window, cx: &mut App) -> Self {
        let vp = w.viewport_size();
        let k = {
            let t = cx.global::<ActiveThemeState>();
            let v = &t.runtime.css_variables;
            Key {
                size: [vp.width.as_f32(), vp.height.as_f32()],
                font: v.get("--te-font-size-body").cloned().unwrap_or_default(),
                ease: v.get("--te-ease-enter").cloned().unwrap_or_default(),
                dark: u.dark,
            }
        };
        let cell = w.use_keyed_state("welcome-finish-style", cx, |_, _| None::<(Key, Rc<Sheet>)>);
        let sheet = if let Some(s) = cell
            .read(cx)
            .as_ref()
            .filter(|(old, _)| *old == k)
            .map(|(_, s)| s.clone())
        {
            s
        } else {
            let theme = cx.global::<ActiveThemeState>();
            let env = Some(MediaEnvironment::viewport(k.size[0], k.size[1]));
            let mut t = ElementTree::default();
            let html = t.push(
                Node::new("html", &[])
                    .attribute("data-theme", if k.dark { "dark" } else { "pureWhite" }),
                None,
            );
            let body = t.push(Node::new("body", &[]), Some(html));
            let wiz = t.push(Node::new("div", &["onboarding-wizard"]), Some(body));
            let viewport = t.push(Node::new("div", &["onb-viewport"]), Some(wiz));
            let section = t.push(
                Node::new("section", &["onb-stage"]).attribute("data-scene", "08"),
                Some(viewport),
            );
            let notes = t.push(Node::new("div", &["onb-notes"]), Some(section));
            let eq = t.push(Node::new("div", &["onb-eq"]), Some(section));
            let status = t.push(Node::new("p", &["onb-scan-status"]), Some(section));
            let rec = t.push(Node::new("i", &["ph", "ph-vinyl-record"]), Some(status));
            let ns: [usize; 6] = std::array::from_fn(|i| {
                t.push(
                    Node::new("i", &["ph"]).sibling_position(i + 1, 6),
                    Some(notes),
                )
            });
            let bs: [usize; 5] = std::array::from_fn(|i| {
                t.push(Node::new("span", &[]).sibling_position(i + 1, 5), Some(eq))
            });
            let style =
                |i| SHEET.compute_with_environment(&t, i, &theme.runtime.css_variables, env);
            let effect = |v: &ComputedStyle, name: &str| {
                v.animations.iter().find(|e| e.name == name).cloned()
            };
            let e = style(eq);
            let en = style(bs[0]);
            let nn = style(ns[0]);
            let s = Rc::new(Sheet {
                height: number(e.patch.height, 54.),
                width: number(en.patch.width, 9.),
                gap: number(e.patch.gap[1], 7.),
                bottom: number(
                    nn.properties.get("bottom").and_then(|v| Length::parse(v)),
                    -40.,
                ),
                notes: ns.map(|n| {
                    let s = style(n);
                    Note {
                        left: number(s.properties.get("left").and_then(|v| Length::parse(v)), 0.)
                            / 100.,
                        size: s.font_px,
                        fx: effect(&s, "onb-note-float"),
                    }
                }),
                bars: bs.map(|n| {
                    let s = style(n);
                    Bar {
                        height: number(s.patch.height, 100.) / 100.,
                        fx: effect(&s, "onb-eq-bounce"),
                    }
                }),
                spin: effect(&style(rec), "onb-spin"),
            });
            cell.update(cx, |v, _| *v = Some((k, s.clone())));
            s
        };
        let fitted = w
            .use_keyed_state("welcome-eq-flex", cx, |_, _| {
                Rc::new(std::cell::Cell::new(sheet.height))
            })
            .read(cx)
            .clone();
        Self {
            fitted,
            sheet,
            stage: u.rise.clone(),
            accent: u.accent,
        }
    }
    pub fn notes(&self) -> AnyElement {
        let rig = self.clone();
        canvas(|_,_,_|(),move |b,_,w,cx|{
            if !w.is_visible(){return}
            let age=rig.stage.animation_age(w);let mut audit=vec![];
            // The absolute source overlay is the stage's scrollport, not the entire height of the summary.
            let mask=w.content_mask().bounds;let stage=Bounds::new(point(mask.left(),b.top()-px(if w.viewport_size().height.as_f32()<=880.{18.}else{24.})),size(mask.size.width,mask.size.height));
            let screen=w.viewport_size();let vp=[screen.width.as_f32(),screen.height.as_f32()];
            w.with_content_mask(Some(ContentMask{bounds:stage}),|w|for (i,n) in rig.sheet.notes.iter().enumerate(){
                let p=age.and_then(|t|n.fx.as_ref().map(|e|e.sample(t,[n.size;2],vp))).unwrap_or_default();
                let [_,dy,_,_,deg]=p.transform.unwrap_or([0.,0.,1.,1.,0.]);let a=p.opacity.unwrap_or(1.);
                let xy=point(stage.left()+stage.size.width*n.left,stage.bottom()-px(rig.sheet.bottom+n.size)+px(dy));
                if audit_enabled(cx){audit.push(serde_json::json!({"left":n.left,"size":n.size,"dy":dy,"deg":deg,"alpha":a,"delay":n.fx.as_ref().map(|e|e.delay_ms)}));}
                let rect=Bounds::new(xy,size(px(n.size),px(n.size)));if a>0. && rect.intersects(&stage){icon(w,cx,NOTES[i],rect,deg,rig.accent.opacity(0.3*a));}
            });
            record(cx,"onb-finish-notes",||serde_json::json!({"age":age,"parts":audit,"clip":[stage.origin.x.as_f32(),stage.origin.y.as_f32(),stage.size.width.as_f32(),stage.size.height.as_f32()]}));if age.is_some(){w.request_animation_frame();}
        }).absolute().inset_0().into_any_element()
    }
    /// Like the authored vertical flexbox, the decorative row yields height
    /// before the readable summary, and regains it when the scrollport grows.
    pub fn fit(&self, body: Div) -> Div {
        let fit = self.fitted.clone();
        let max = self.sheet.height;
        body.on_children_prepainted(move |rows, w, cx| {
            let (Some(eq), Some(last)) = (rows.get(1), rows.last()) else {
                return;
            };
            record(cx, "onb-finish-eq-layout", ||serde_json::json!({"height":eq.size.height.as_f32(),"width":eq.size.width.as_f32(),"top":eq.top().as_f32(),"stage":w.content_mask().bounds.size.height.as_f32()}));
            let rest = (last.bottom() - eq.top() - eq.size.height).as_f32()+if w.viewport_size().height.as_f32()<=880.{30.}else{40.};
            let height = (w.content_mask().bounds.size.height.as_f32() - rest).clamp(0., max);
            if (fit.get() - height).abs() > 0.25 {
                fit.set(height);
                w.on_next_frame(|w, _| w.refresh());
            }
        })
    }
    pub fn eq(&self) -> AnyElement {
        let rig = self.clone();
        let h = self.fitted.get();
        let width = self.sheet.width * 5. + self.sheet.gap * 4.;
        canvas(|_,_,_|(),move |b,_,w,cx|{
            let age=rig.stage.animation_age(w);let mut audit=vec![];let screen=w.viewport_size();
            for (i,bar) in rig.sheet.bars.iter().enumerate(){let t=age.and_then(|age|bar.fx.as_ref().map(|e|e.sample(age,[rig.sheet.width,h*bar.height],[screen.width.as_f32(),screen.height.as_f32()]))).and_then(|p|p.transform).map_or(1.,|t|t[3]);
                let bh=px(h*bar.height*t);let r=Bounds::new(point(b.left()+px(i as f32*(rig.sheet.width+rig.sheet.gap)),b.bottom()-bh),size(px(rig.sheet.width),bh));let radius=px(rig.sheet.width/2.);
                w.paint_css_outset_shadows(r,radius.into(),&[super::shadow(rig.accent.opacity(0.35),0.,12.,0.)]);
                w.paint_quad(quad(r,radius,linear_gradient(0.,linear_color_stop(rig.accent,0.),linear_color_stop(rig.accent.opacity(0.45),1.)),px(0.),transparent_black(),BorderStyle::default()));
                if audit_enabled(cx){audit.push(serde_json::json!({"scaleY":t,"height":h*bar.height,"delay":bar.fx.as_ref().map(|e|e.delay_ms),"left":r.left().as_f32(),"bottom":r.bottom().as_f32()}));}
            }
            record(cx,"onb-finish-eq",||serde_json::json!({"age":age,"parts":audit}));if age.is_some(){w.request_animation_frame();}
        }).w(px(width)).h(px(h)).flex_shrink_0().into_any_element()
    }
    pub fn record(&self) -> AnyElement {
        let rig = self.clone();
        canvas(
            |_, _, _| (),
            move |b, _, w, cx| {
                let t = rig.stage.animation_age(w);
                let a = t
                    .and_then(|a| {
                        rig.sheet
                            .spin
                            .as_ref()
                            .map(|s| s.sample(a, [16.; 2], [0.; 2]))
                    })
                    .and_then(|s| s.transform)
                    .map_or(0., |a| a[4]);
                icon(w, cx, "vinyl-record", b, a, rig.accent);
                if t.is_some() {
                    w.request_animation_frame();
                }
            },
        )
        .size(px(16.))
        .into_any_element()
    }
}
fn icon(w: &mut Window, cx: &App, name: &'static str, b: Bounds<Pixels>, angle: f32, ink: Hsla) {
    let Some(svg) =
        twilight_ui::icons::phosphor_glyph_svg(name, twilight_theme::ThemeIconFamily::Outline)
    else {
        return;
    };
    let c = b.center();
    let s = w.scale_factor();
    let m = TransformationMatrix::unit()
        .translate(c.scale(s))
        .rotate(radians(angle.to_radians()))
        .translate(c.scale(-s));
    let _ = w.paint_svg(
        b,
        SharedString::from(format!("finish-phosphor-{name}")),
        Some(svg),
        m,
        ink,
        cx,
    );
}
fn audit_enabled(cx: &App) -> bool {
    cx.try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
}
fn record(cx: &mut App, key: &'static str, v: impl FnOnce() -> serde_json::Value) {
    if audit_enabled(cx) {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
            .values
            .insert(key.into(), v().to_string());
    }
}

/// These are independent commands: a persisted switch with a separate state label,
/// and a one-shot alternate destination offered only for the combined route.
pub(super) fn actions(u: &Ui<'_>, w: &mut Window, cx: &mut App) -> AnyElement {
    use super::{Action, color, l, row, txt};
    let on = u.m.live["lyrics"] == true;
    let accent = u.accent;
    let title = l(u.locale, "桌面歌词", "Desktop Lyrics");
    let state = if on {
        l(u.locale, "已开启", "On")
    } else {
        l(u.locale, "点击开启", "Enable")
    };
    let base = if u.dark {
        color(0x1e1e20).opacity(0.82)
    } else {
        cx.global::<ActiveThemeState>()
            .runtime
            .css_variables
            .get("--te-glass-bg")
            .and_then(|v| twilight_ui::theme_cx::parse_css_color(v))
            .unwrap_or(color(0xffffff).opacity(0.9))
    };
    let border = if on {
        accent
    } else if u.dark {
        color(0xffffff).opacity(0.09)
    } else {
        cx.global::<ActiveThemeState>()
            .runtime
            .css_variables
            .get("--te-glass-border")
            .and_then(|v| twilight_ui::theme_cx::parse_css_color(v))
            .unwrap_or(color(0xffffff).opacity(0.55))
    };
    let switch = row()
        .items_center()
        .flex_shrink_0()
        .gap(px(9.))
        .px(px(16.))
        .py(px(10.))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(if on { accent.opacity(0.1) } else { base })
        .child(twilight_ui::icons::contribution_icon(
            "ph ph-microphone-stage",
            px(17.),
            accent,
        ))
        .child(txt(title, 12.5, if on { u.ink } else { u.muted }).line_height(px(20.625)))
        .child(txt(state, 11., accent).line_height(px(18.15)).pl(px(6.)));
    let mut group = row()
        .gap(px(12.))
        .items_center()
        .justify_center()
        .flex_wrap()
        .child(u.action(
            "lyrics",
            title,
            Action::Lyrics,
            true,
            gpui::Role::Switch,
            Some(on),
            switch,
            w,
            cx,
        ));
    if u.m.flow.draft["usage"] == "both" {
        let caption = l(u.locale, "先打开在线音乐", "Open Streaming First");
        let ghost = row()
            .items_center()
            .gap(px(3.))
            .px(px(18.))
            .py(px(10.))
            .rounded_full()
            .child(txt(caption, 13.5, u.faint).line_height(px(22.275)))
            .child(twilight_ui::icons::contribution_icon(
                "ph ph-arrow-up-right",
                px(13.5),
                u.faint,
            ));
        group = group.child(u.action(
            "other-home",
            caption,
            Action::Finish(Some("streaming".into())),
            true,
            gpui::Role::Button,
            None,
            ghost,
            w,
            cx,
        ));
    }
    group.into_any_element()
}
