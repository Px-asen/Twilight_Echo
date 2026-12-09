//! The welcome sky follows the original five decorative CSS timelines. The
//! input layer is deliberately outside the moving background.
use super::*;
use std::sync::{Arc, LazyLock};
use twilight_gpu_fx::welcome_sky::{Blob, SkyFrame, WelcomeSky};
use twilight_theme::native_style::{
    Element as CssElement, ElementTree, MediaEnvironment, NativeStylesheet,
    keyframes::{Effect, Pose},
};

const CSS: &str =
    include_str!("../../../../src/renderer/src/components/onboarding/OnboardingWizard.css");
const NAMES: [&str; 5] = [
    "onb-blob-a",
    "onb-blob-b",
    "onb-blob-c",
    "onb-halo",
    "onb-ring",
];
pub(super) static SHEET: LazyLock<NativeStylesheet> =
    LazyLock::new(|| NativeStylesheet::parse(CSS).expect("bundled welcome stylesheet"));
/// Set exclusively by the matched Windows-frame fixture. Ordinary windows use the live clock.
pub struct CaptureTime(pub f32);
impl gpui::Global for CaptureTime {}
#[derive(PartialEq)]
struct StyleKey {
    width: u32,
    height: u32,
    dark: bool,
    no_blur: bool,
    ease: String,
}
#[derive(Default)]
struct SkyCache {
    key: Option<StyleKey>,
    effects: [Vec<Effect>; 5],
    surface: Arc<WelcomeSky>,
}
fn rgba(c: Hsla) -> [f32; 4] {
    let c = c.to_rgb();
    [c.r, c.g, c.b, c.a]
}
fn pose(
    id: &'static str,
    e: &[Effect],
    tier: u32,
    side: f32,
    w: &mut Window,
    cx: &mut App,
) -> Pose {
    if let Some(time) = cx.try_global::<CaptureTime>() {
        if tier != 280 {
            return Pose::default();
        }
        let v = w.viewport_size();
        return e.iter().fold(Pose::default(), |mut old, e| {
            let p = e.sample(time.0, [side, side], [v.width.as_f32(), v.height.as_f32()]);
            if p.opacity.is_some() {
                old.opacity = p.opacity
            }
            if p.transform.is_some() {
                old.transform = p.transform
            }
            old
        });
    }
    twilight_ui::css_motion::timeline(id, e, tier, w, cx).sample([side, side])
}
pub(super) fn render(
    m: &Model,
    dark: bool,
    accent: u32,
    parallax: [f32; 2],
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let size = w.viewport_size();
    let (vw, vh) = (size.width.as_f32(), size.height.as_f32());
    let theme = cx.global::<ActiveThemeState>();
    let token = |key: &str, fallback: Hsla| {
        theme
            .runtime
            .css_variables
            .get(key)
            .and_then(|v| twilight_ui::parse_css_color(v))
            .unwrap_or(fallback)
    };
    let base = m.live["appBackground"]["global"][if dark { "dark" } else { "light" }]
        .as_str()
        .and_then(twilight_ui::parse_css_color)
        .unwrap_or_else(|| token("--te-app-bg", color(if dark { 0x17181a } else { 0xf4f4f8 })));
    let pink = rgba(token("--te-glow-soft", gpui::rgba(0xff7eb633).into()));
    let cyan = rgba(token("--te-glow-cyan", gpui::rgba(0x22d3ee33).into()));
    let no_blur = m.live["blurEffect"] == false;
    let tier = match m.live["motionPreference"].as_str() {
        Some("off") => 0,
        Some("reduced") => 120,
        Some("system") | None if m.live["reducedMotion"] == true => 120,
        _ => 280,
    };
    let key = StyleKey {
        width: vw.to_bits(),
        height: vh.to_bits(),
        dark,
        no_blur,
        ease: theme
            .runtime
            .css_variables
            .get("--te-ease-enter")
            .cloned()
            .unwrap_or_default(),
    };
    let cell = w
        .use_keyed_state("onboarding-sky-paint", cx, |_, _| {
            Rc::new(RefCell::new(SkyCache::default()))
        })
        .read(cx)
        .clone();
    let mut c = cell.borrow_mut();
    if c.key.as_ref() != Some(&key) {
        let theme = cx.global::<ActiveThemeState>();
        let mut tree = ElementTree::default();
        let html = tree.push(
            CssElement::new("html", &[])
                .attribute("data-theme", if dark { "dark" } else { "pureWhite" }),
            None,
        );
        let body = tree.push(
            CssElement::new("body", if no_blur { &["te-no-blur"] } else { &[] }),
            Some(html),
        );
        let wizard = tree.push(
            CssElement::new("div", &["onboarding-wizard"]).attribute("data-motion", "full"),
            Some(body),
        );
        let backdrop = tree.push(CssElement::new("div", &["onb-backdrop"]), Some(wizard));
        for (i, name) in NAMES.iter().enumerate() {
            let classes = if i < 3 {
                vec!["onb-blob", *name]
            } else {
                vec![*name]
            };
            let n = tree.push(CssElement::new("div", &classes), Some(backdrop));
            c.effects[i] = SHEET
                .compute_with_environment(
                    &tree,
                    n,
                    &theme.runtime.css_variables,
                    Some(MediaEnvironment::viewport(vw, vh)),
                )
                .animations;
        }
        c.key = Some(key);
    }
    let bw = vw * 1.12;
    let bh = vh * 1.12;
    let x = -vw * 0.06 + parallax[0];
    let y = -vh * 0.06 + parallax[1];
    let sides = [
        0.58 * vw,
        0.62 * vw,
        0.44 * vw,
        1.3 * vw.max(vh),
        (0.72 * vh).min(0.6 * vw),
    ];
    let poses: [Pose; 5] =
        std::array::from_fn(|i| pose(NAMES[i], &c.effects[i], tier, sides[i], w, cx));
    let origins = [
        [x - 0.12 * bw, y - 0.18 * bh],
        [x + bw * 1.16 - sides[1], y + bh * 1.22 - sides[1]],
        [x + 0.46 * bw, y + 0.30 * bh],
    ];
    let blobs = std::array::from_fn(|i| {
        let side = sides[i];
        let p = poses[i].transform.unwrap_or([0., 0., 1., 1., 0.]);
        Blob {
            center: [
                origins[i][0] + side * 0.5 + p[0],
                origins[i][1] + side * 0.5 + p[1],
            ],
            radius: side * std::f32::consts::FRAC_1_SQRT_2 * [0.68, 0.66, 0.70][i],
            sigma: if no_blur { 0. } else { 90. },
            scale: p[2],
            alpha: [0.32, pink[3], cyan[3]][i]
                * if no_blur {
                    0.5
                } else if dark {
                    0.75
                } else {
                    1.
                },
        }
    });
    let center = [x + bw * 0.5, y + bh * 0.5];
    let ring = poses[4]
        .transform
        .unwrap_or([-sides[4] * 0.5, -sides[4] * 0.5, 1., 1., 0.]);
    let f = SkyFrame {
        dpi: w.scale_factor(),
        base: rgba(base),
        accent: rgba(color(accent)),
        pink,
        cyan,
        blobs,
        halo: [
            center[0],
            center[1],
            sides[3] * 0.5,
            poses[3].transform.map_or(0., |v| v[4].to_radians()),
        ],
        ring: [
            center[0] + sides[4] * 0.5 + ring[0],
            center[1] + sides[4] * 0.5 + ring[1],
            sides[4] * 0.5 * ring[2],
            (sides[4] * 0.5 + vh * 0.11) * ring[2],
        ],
        ring_scale: ring[2],
        ring_alpha: poses[4].opacity.unwrap_or(1.),
        dark,
        grain_alpha: 0.035,
        backdrop: [x, y, bw, bh],
    };
    if cx
        .try_global::<twilight_ui::audit::NativeUiAudit>()
        .is_some()
    {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("welcome-sky".into(),serde_json::json!({"tier":tier,"effects":c.effects.iter().map(Vec::len).collect::<Vec<_>>(),"poses":poses.iter().map(|v|v.transform).collect::<Vec<_>>(),"ringAlpha":f.ring_alpha,"base":f.base}).to_string());
    }
    c.surface.update(f);
    gpui::surface(c.surface.clone() as Arc<dyn gpui::CustomGpuSurface>)
        .absolute()
        .inset_0()
        .into_any_element()
}
