//! Resolve the animation declarations in the shipped Vue stylesheet once per
//! theme, and attach a native clock only while the corresponding node is present.
use gpui::{App, ElementId, Window};
use std::sync::LazyLock;
use twilight_theme::native_style::{
    Element, ElementTree, NativeStylesheet,
    keyframes::{Effect, Pose},
};
use twilight_ui::ActiveThemeState;

#[cfg(feature = "visual-tests")]
pub struct CaptureTime(pub f32);
#[cfg(feature = "visual-tests")]
impl gpui::Global for CaptureTime {}
const SOURCE: &str = include_str!("../../../../src/renderer/src/components/LoginPage.vue");
static STYLE: LazyLock<NativeStylesheet> = LazyLock::new(|| {
    NativeStylesheet::parse(
        SOURCE
            .split_once("<style scoped>")
            .expect("LoginPage style")
            .1
            .split_once("</style>")
            .unwrap()
            .0,
    )
    .expect("bundled account stylesheet")
});
const CLASSES: [&[&str]; 8] = [
    &["sky-blob", "sky-blob-a"],
    &["sky-blob", "sky-blob-b"],
    &["qr-scanline"],
    &["qr-dot", "waiting"],
    &["qr-dot", "scanned"],
    &["lp-spinner"],
    &["provider-row"],
    &["id-card"],
];
#[derive(Default)]
pub(super) struct Styles {
    vars: Option<[String; 2]>,
    pub effects: [Vec<Effect>; 8],
    success: [Vec<Effect>; 3],
    rows: Vec<Vec<Effect>>,
}
impl Styles {
    pub fn resolve(&mut self, cx: &App) {
        let vars = &ActiveThemeState::global(cx).runtime.css_variables;
        let key = ["--te-ease-spring", "--te-ease-soft"]
            .map(|k| vars.get(k).cloned().unwrap_or_default());
        if self.vars.as_ref() == Some(&key) {
            return;
        }
        self.rows.clear();
        let mut tree = ElementTree::default();
        let root = tree.push(Element::new("div", &["login-page"]), None);
        for (i, c) in CLASSES.iter().enumerate() {
            let n = tree.push(Element::new("div", c), Some(root));
            self.effects[i] = STYLE.compute(&tree, n, vars).animations;
        }
        use twilight_theme::native_style::PseudoElement;
        let burst = tree.push(Element::new("div", &["success-burst"]), Some(root));
        let ring = tree.push(Element::pseudo(PseudoElement::Before), Some(burst));
        let svg = tree.push(Element::new("svg", &["success-check"]), Some(burst));
        let circle = tree.push(Element::new("circle", &["success-circle"]), Some(svg));
        let tick = tree.push(Element::new("path", &["success-tick"]), Some(svg));
        for (i, n) in [ring, circle, tick].into_iter().enumerate() {
            self.success[i] = STYLE.compute(&tree, n, vars).animations;
        }
        self.vars = Some(key);
    }
    pub fn prepare_rows(&mut self, n: usize, cx: &App) {
        if n <= self.rows.len() {
            return;
        }
        let vars = &ActiveThemeState::global(cx).runtime.css_variables;
        for ix in self.rows.len()..n {
            let mut tree = ElementTree::default();
            let p = tree.push(Element::new("div", &["login-page"]), None);
            let mut row = Element::new("button", &["provider-row"]);
            row.inline.insert("--d".into(), ix.to_string());
            let row = tree.push(row, Some(p));
            self.rows.push(STYLE.compute(&tree, row, vars).animations);
        }
    }
    pub fn row(
        &self,
        ix: usize,
        id: impl Into<ElementId>,
        tier: u32,
        w: &mut Window,
        cx: &mut App,
    ) -> Pose {
        sample(&self.rows[ix], id, tier, 1., w, cx)
    }
    pub fn success(
        &self,
        ix: usize,
        id: impl Into<ElementId>,
        tier: u32,
        w: &mut Window,
        cx: &mut App,
    ) -> Pose {
        sample(&self.success[ix], id, tier, 52., w, cx)
    }
    pub fn pose(
        &self,
        i: usize,
        id: impl Into<ElementId>,
        tier: u32,
        side: f32,
        w: &mut Window,
        cx: &mut App,
    ) -> Pose {
        sample(&self.effects[i], id, tier, side, w, cx)
    }
}
fn sample(
    effects: &[Effect],
    id: impl Into<ElementId>,
    tier: u32,
    side: f32,
    w: &mut Window,
    cx: &mut App,
) -> Pose {
    #[cfg(feature = "visual-tests")]
    if let Some(t) = cx.try_global::<CaptureTime>() {
        let v = w.viewport_size();
        return if tier > 120 {
            effects
                .first()
                .map(|e| e.sample(t.0, [side, side], [v.width.as_f32(), v.height.as_f32()]))
                .unwrap_or_default()
        } else {
            Pose::default()
        };
    }
    twilight_ui::css_motion::timeline(id, effects, tier, w, cx).sample([side, side])
}
