//! Information-carrying text in the compact player. The artist always has one
//! line; the title uses this strip only in compact and standard layouts.
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use twilight_model::MotionPreference;
use twilight_ui::{
    marquee::{FADE_LEFT, GAP, Strip},
    tracked_glyphs::tracked_layout,
};

#[cfg(feature = "visual-tests")]
pub struct MarqueeCaptureTime(pub f32);
#[cfg(feature = "visual-tests")]
impl Global for MarqueeCaptureTime {}

fn period(width: f32, reduced: bool) -> f32 {
    let travel = ((width.round() + GAP) / 32.).clamp(6., 24.);
    (travel / 0.6 * 10.).round() / 10. * if reduced { 2. } else { 1. }
}
fn pose(phase: f32, width: f32) -> (f32, f32) {
    let phase = phase.rem_euclid(1.);
    let left = ((phase - 0.4) / 0.04)
        .clamp(0., 1.)
        .min(((1. - phase) / 0.05).clamp(0., 1.))
        * FADE_LEFT;
    (-(width + GAP) * ((phase - 0.4) / 0.6).clamp(0., 1.), left)
}
#[derive(Default)]
struct Cache {
    shape: Option<(SharedString, Font, Pixels, Pixels, Arc<LineLayout>)>,
    track: String,
    since: Option<Instant>,
    wake: Option<(Instant, Task<()>)>,
}
#[allow(clippy::too_many_arguments)]
pub(super) fn label(
    id: &'static str,
    text: &str,
    track: &str,
    em: f32,
    leading: f32,
    tracking: f32,
    weight: FontWeight,
    ink: Hsla,
    mode: MotionPreference,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = w
        .use_keyed_state(id, cx, |_, _| Rc::new(RefCell::new(Cache::default())))
        .read(cx)
        .clone();
    let text: SharedString = text.to_owned().into();
    let track = track.to_owned();
    let line_height = px(em * leading);
    div().id(id).aria_label(text.clone()).w_full().min_w_0().h(line_height).overflow_hidden()
        .text_size(px(em)).font_weight(weight).text_color(ink)
        .child(canvas(move |bounds,w,cx|{
            let mut cache=state.borrow_mut();
            let font=w.text_style().font();
            let size=px(em); let space=px(em*tracking);
            if cache.shape.as_ref().is_none_or(|(old,f,sz,tr,_)| old!=&text || f!=&font || *sz!=size || *tr!=space) {
                let mut run=w.text_style().to_run(text.len());run.font=font.clone();
                let shaped=w.text_system().shape_line(text.clone(),size,&[run],None);
                cache.shape=Some((text.clone(),font,size,space,Arc::new(tracked_layout(&text,&shaped,space).0)));
            }
            let line=cache.shape.as_ref().unwrap().4.clone();
            let width=line.width.as_f32();
            let over=width.round()>bounds.size.width.as_f32().round()+1.;
            if cache.track!=track || !over || mode==MotionPreference::Off {
                cache.track.clone_from(&track);cache.since=None;cache.wake=None;
            }
            let now=Instant::now();let duration=period(width,mode==MotionPreference::Reduced);
            let mut phase=if over && mode!=MotionPreference::Off {
                let start=*cache.since.get_or_insert(now);
                (now.duration_since(start).as_secs_f32()/duration).fract()
            }else{0.};
            #[cfg(feature="visual-tests")]
            let frozen=cx.try_global::<MarqueeCaptureTime>().map(|v|v.0);
            #[cfg(not(feature="visual-tests"))]
            let frozen:Option<f32>=None;
            if let Some(p)=frozen {if over && mode!=MotionPreference::Off {phase=p}}
            if over && mode!=MotionPreference::Off && frozen.is_none() && w.is_visible() {
                if phase>=0.4 { cache.wake=None; w.request_animation_frame(); }
                else {
                    let deadline=now+Duration::from_secs_f32((0.4-phase)*duration);
                    // Sleep during the reading pause; resize, a different track and
                    // changes to the motion preference replace this single timer.
                    if cache.wake.as_ref().is_none_or(|(d,_)| (d.max(&deadline).duration_since(*d.min(&deadline))).as_millis()>3) {
                        let wait=deadline.saturating_duration_since(now);
                        cache.wake=Some((deadline,w.spawn(cx,async move |a|{
                            a.background_executor().timer(wait).await;
                            let _=a.update(|w,_|w.refresh());
                        })));
                    }
                }
            }
            let (x,left)=if over {pose(phase,width)}else{(0.,0.)};
            #[cfg(feature="visual-tests")]
            if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){
                let a=cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                a.values.insert(id.into(),serde_json::json!({"text":text.as_ref(),"width":width,"rect":[bounds.left().as_f32(),bounds.top().as_f32(),bounds.size.width.as_f32(),bounds.size.height.as_f32()],"overflow":over,"duration":duration,"x":x,"left":left,"right":if over{18}else{0}}).to_string());
            }
            Strip{line,font_size:size,line_height,ink,x,left,over}
        }, move|b,strip,w,_|strip.paint(b,w)).size_full()).into_any_element()
}
#[cfg(test)]
mod tests {
    use super::{period, pose};
    #[test]
    fn loop_rests_and_preserves_reading_speed() {
        assert_eq!(period(32., false), 10.);
        assert_eq!(period(1800., true), 80.);
        assert_eq!(pose(0.4, 112.), (0., 0.));
        assert!((pose(0.7, 112.).0 + 80.).abs() < 0.001);
        assert_eq!(pose(0.6, 112.).1, 16.);
        assert_eq!(pose(1., 112.), (0., 0.));
    }
}
