//! Search collection cards retain the source's independent lift and shadow clocks.
use super::*;
use crate::control_transition::{self, Timing, Tween, timing};
use std::time::Instant;
use twilight_theme::native_style::{Element as Node, keyframes::Transform};

pub(super) fn result_opacity(visible: bool, w: &mut Window, cx: &mut App) -> f32 {
    let style = ink::results(w, cx).compute(
        Node::new("div", &["search-results-content"]).attribute("data-v-te-streaming-search", ""),
    );
    let effects = if visible { style.animations.as_slice() } else { &[] };
    let tier = if control_transition::animation_enabled(w, cx) { 280 } else { 0 };
    let alpha = twilight_ui::css_motion::timeline("search-result-arrival", effects, tier, w, cx)
        .sample([0., 0.]).opacity.unwrap_or(1.);
    if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("search-result-opacity".into(), alpha.to_string());
    }
    alpha
}

pub(super) fn present(
    mut card: Stateful<Div>, id: &str, artist: bool, album: bool,
    w: &mut Window, cx: &mut App,
) -> AnyElement {
    let hot = w.use_keyed_state(format!("{id}-card-hover"), cx, |_, _| false);
    let mut classes = vec!["playlist-grid-card"];
    if album { classes.push("album-search-card"); }
    if artist { classes.push("artist-card"); }
    let mut node = Node::new("button", &classes)
        .attribute("data-v-te-streaming-search", "").attribute("data-te-interactive", "");
    node.state.hover = *hot.read(cx);
    let parent = ink::results(w, cx)
        .descendant(Node::new("div", &["search-results-content"]).attribute("data-v-te-streaming-search", ""))
        .descendant(Node::new("div", &["playlist-grid"]).attribute("data-v-te-streaming-search", ""));
    let style = parent.compute(node);
    let target = style.properties.get("transform")
        .and_then(|s| Transform::parse(s))
        .map(|t| t.at([0., 0.], [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()])[1])
        .unwrap_or(0.);
    let shadows = style.properties.get("box-shadow")
        .map(|s| twilight_ui::parse_css_shadows(s)).unwrap_or_default();
    let target_shadow = shadows.first().map(shadow_values).unwrap_or([0.; 8]);
    let now = sample_time(w, cx);
    let lift = w.use_keyed_state(format!("{id}-card-lift"), cx, |_, _| Tween::new(target, now));
    let shade = w.use_keyed_state(format!("{id}-card-shadow"), cx, |_, _| Tween::new(target_shadow, now));
    let setting = |property| if control_transition::animation_enabled(w, cx) { timing(&style, property) } else { Timing::default() };
    let lift_time = setting("transform");
    let shadow_time = setting("box-shadow");
    let (y, a) = lift.update(cx, |t, _| t.sample(target, lift_time, now, |a,b,p| a+(b-a)*p));
    let (s, b) = shade.update(cx, |t, _| t.sample(target_shadow, shadow_time, now, |a,b,p| std::array::from_fn(|i|a[i]+(b[i]-a[i])*p)));
    if a || b { w.request_animation_frame(); }
    card = card.shadow(vec![BoxShadow {
        color: gpui::Rgba { r:s[0],g:s[1],b:s[2],a:s[3] }.into(),
        offset:point(px(s[4]),px(s[5])),blur_radius:px(s[6]),spread_radius:px(s[7]),inset:false,
    }]).on_hover(move |value,w,cx| {
        if *hot.read(cx) != *value {
            hot.update(cx, |v,cx| { *v=*value;cx.notify(); });w.refresh();
        }
    });
    if let Some(audit) = cx.try_global::<twilight_ui::audit::NativeUiAudit>() {
        let _ = audit;
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
            format!("{id}-motion"), serde_json::json!({"y":y,"target":target,"shadow":s,"moving":a||b,"duration":lift_time.duration}).to_string(),
        );
    }
    let hit_id=format!("{id}-hit");
    let card=div().w_full().on_children_prepainted(move |bounds,_,cx| {
        twilight_ui::audit::record(hit_id.clone(),bounds,cx);
    }).child(card);
    twilight_ui::css_motion::translated_target(card, point(px(0.),px(y)), 1.).into_any_element()
}
fn shadow_values(s: &BoxShadow) -> [f32; 8] {
    let c:gpui::Rgba=s.color.into();
    [c.r,c.g,c.b,c.a,s.offset.x.as_f32(),s.offset.y.as_f32(),s.blur_radius.as_f32(),s.spread_radius.as_f32()]
}
fn sample_time(w:&mut Window,cx:&mut App)->Instant {
    if let Some(ms)=cx.try_global::<twilight_ui::audit::NativeUiAudit>()
        .and_then(|a|a.values.get("search-card-clock-ms")).and_then(|s|s.parse::<u64>().ok()) {
        let epoch=w.use_keyed_state("search-card-clock-epoch",cx,|_,_|Instant::now());
        *epoch.read(cx)+std::time::Duration::from_millis(ms)
    } else { Instant::now() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn search_card_uses_its_own_scoped_lift_and_independent_shadow_curve() {
        use twilight_theme::native_style::{ElementTree, NativeStylesheet};
        let sheet=NativeStylesheet::parse("").unwrap();
        let defaults=[("--te-font-size-body".into(),"14px".into())].into_iter().collect();
        let mut tree=ElementTree::default();
        let mut root=Node::new("html",&[]).attribute("data-te-motion","full");
        root.inline.insert("--te-font-size-body".into(),"14px".into());
        root.inline.insert("--te-ease-soft".into(),"cubic-bezier(.22,1,.36,1)".into());
        let root=tree.push(root,None);
        let page=tree.push(Node::new("div",&["search-view"]).attribute("data-v-te-streaming-search",""),Some(root));
        let mut node=Node::new("button",&["playlist-grid-card","album-search-card"])
            .attribute("data-v-te-streaming-search","").attribute("data-te-interactive","");
        node.state.hover=true;
        let card=tree.push(node,Some(page));
        let css=sheet.compute(&tree,card,&defaults);
        assert_eq!(Transform::parse(&css.properties["transform"]).unwrap().at([200.,260.],[1100.,720.])[1],-4.);
        let lift=timing(&css,"transform");let shadow=timing(&css,"box-shadow");
        assert_eq!(lift.duration,0.26);assert_eq!(shadow.duration,0.26);
        assert!(lift.curve.sample(0.5)>shadow.curve.sample(0.5));
        let shadow=twilight_ui::parse_css_shadows(&css.properties["box-shadow"]);
        assert_eq!(shadow[0].offset.y,px(18.));assert_eq!(shadow[0].blur_radius,px(38.));
        let results=tree.push(Node::new("div",&["search-results-content"]).attribute("data-v-te-streaming-search",""),Some(page));
        assert!(!sheet.compute(&tree,results,&defaults).animations.is_empty());
    }
}
