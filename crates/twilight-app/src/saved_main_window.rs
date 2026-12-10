//! Restore both Electron's geometry file and a native session checkpoint. Bounds are
//! logical screen coordinates; a detached monitor must not strand the next main window.
use super::{PresentationCheckpoint, TwilightDesktopApp};
use gpui::{
    App, Bounds, Context, Pixels, Size, Window, WindowBounds, WindowOptions, point, px, size,
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum SavedWindow {
    Native(PresentationCheckpoint),
    Electron(ElectronGeometry),
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ElectronGeometry {
    width: f32,
    height: f32,
    #[serde(default)]
    maximized: bool,
    #[serde(default, rename = "fullScreen")]
    fullscreen: bool,
}
impl SavedWindow {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Native(s) => s.is_valid(),
            Self::Electron(s) => {
                s.width.is_finite() && s.height.is_finite() && s.width > 0. && s.height > 0.
            }
        }
    }
    fn desired(&self) -> (Option<[f32; 2]>, [f32; 2]) {
        match self {
            Self::Native(s) => (Some([s.x, s.y]), [s.width, s.height]),
            Self::Electron(s) => (None, [s.width, s.height]),
        }
    }
    pub(crate) fn restore(
        self,
        view: &mut TwilightDesktopApp,
        w: &mut Window,
        cx: &mut Context<TwilightDesktopApp>,
    ) {
        match self {
            Self::Native(s) => view.restore_presentation(s, w, cx),
            Self::Electron(s) => restore_mode(w, s.maximized, s.fullscreen),
        }
    }
}
pub(super) fn restore_mode(w: &mut Window, maximized: bool, fullscreen: bool) {
    if maximized && !w.is_maximized() {
        w.zoom_window();
    }
    if fullscreen && !w.is_fullscreen() {
        w.toggle_fullscreen();
    }
}
pub(crate) fn minimum(area: Size<Pixels>) -> Size<Pixels> {
    size(px(760.).min(area.width), px(692.).min(area.height))
}
fn placement(
    primary: Bounds<Pixels>,
    areas: &[Bounds<Pixels>],
    origin: Option<[f32; 2]>,
    dimensions: [f32; 2],
) -> (Bounds<Pixels>, Size<Pixels>, Bounds<Pixels>) {
    let wanted = size(px(dimensions[0].round()), px(dimensions[1].round()));
    // Native checkpoints also remember position: preserve a visible saved monitor.
    // Electron does not save x/y and reopens on the primary work area.
    let mut chosen = primary;
    let mut overlap = 0.;
    let mut restore_position = false;
    if let Some([x, y]) = origin {
        for area in std::iter::once(&primary).chain(areas.iter()) {
            let a = area.origin;
            let b = area.bottom_right();
            let w = (b.x.as_f32().min(x + wanted.width.as_f32()) - a.x.as_f32().max(x)).max(0.);
            let h = (b.y.as_f32().min(y + wanted.height.as_f32()) - a.y.as_f32().max(y)).max(0.);
            if w * h > overlap {
                chosen = *area;
                overlap = w * h;
                restore_position = true;
            }
        }
    }
    let min = minimum(chosen.size);
    let dim = size(
        wanted.width.max(min.width).min(chosen.size.width),
        wanted.height.max(min.height).min(chosen.size.height),
    );
    let result = if let Some([x, y]) = origin.filter(|_| restore_position) {
        let lo = chosen.origin;
        let hi = chosen.bottom_right();
        Bounds::new(
            point(
                px(x).max(lo.x).min(hi.x - dim.width),
                px(y).max(lo.y).min(hi.y - dim.height),
            ),
            dim,
        )
    } else {
        Bounds::centered_at(chosen.center(), dim)
    };
    (result, min, chosen)
}
pub(crate) fn apply(cx: &App, opts: &mut WindowOptions, saved: &SavedWindow) {
    let (origin, dim) = saved.desired();
    let Some(primary) = cx.primary_display() else {
        return;
    };
    let displays = cx.displays();
    let areas = displays
        .iter()
        .map(|d| d.visible_bounds())
        .collect::<Vec<_>>();
    let (b, min, work_area) = placement(primary.visible_bounds(), &areas, origin, dim);
    // Windows interprets initial_bounds at the selected monitor's DPI.
    // Supplying the coordinates alone can fall back to the primary display.
    opts.display_id = Some(if work_area == primary.visible_bounds() {
        primary.id()
    } else {
        displays
            .iter()
            .find(|d| d.visible_bounds() == work_area)
            .map_or(primary.id(), |d| d.id())
    });
    opts.window_bounds = Some(WindowBounds::Windowed(b));
    opts.window_min_size = Some(min);
}

#[cfg(feature = "visual-tests")]
pub mod probe {
    use super::*;
    use gpui::{prelude::*, *};
    use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};
    struct View;
    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(rgb(0xe9eef4))
                .child("Twilight Echo · 窗口位置恢复")
        }
    }
    pub fn run(out: PathBuf) -> anyhow::Result<()> {
        anyhow::ensure!(
            std::env::var_os("TWILIGHT_GPUI_PRIVATE_DESKTOP").is_some(),
            "requires isolated desktop"
        );
        fs::create_dir_all(&out)?;
        let file = out.join("window-state.json");
        fs::write(
            &file,
            r#"{"width":1000,"height":750,"maximized":false,"fullScreen":false}"#,
        )?;
        let read = twilight_core::twilight_media::atomic_json::load_json_file_with_backup(
            &file,
            twilight_core::twilight_media::atomic_json::JsonFileOptions {
                label: "窗口状态",
                max_bytes: 65536,
            },
            |s: &SavedWindow| s.valid(),
        )?;
        use twilight_core::twilight_media::atomic_json::JsonFileLoadResult;
        let JsonFileLoadResult::Loaded(saved) = read else {
            anyhow::bail!("could not load original Electron window state");
        };
        let area = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let small = area(0., 0., 700., 600.);
        let large = area(0., 0., 1920., 1040.);
        let left = area(-1600., 0., 1600., 900.);
        let (b, m, _) = placement(small, &[], None, [1900., 1000.]);
        anyhow::ensure!(b == small && m == small.size);
        let (b, _, _) = placement(large, &[], Some([-1900., 40.]), [900., 700.]);
        anyhow::ensure!(b == Bounds::centered_at(large.center(), size(px(900.), px(700.))));
        let (b, _, _) = placement(large, &[left], Some([-1420., 96.]), [880., 700.]);
        anyhow::ensure!(b == area(-1420., 96., 880., 700.));
        let status = Rc::new(RefCell::new(None));
        let recv = status.clone();
        gpui_platform::application().run(move|cx|{
            cx.set_quit_mode(QuitMode::Explicit);
            cx.spawn(async move|cx|{
                let run=async{
                    let (h,wanted)=cx.update(|cx|{
                        let mut opts=super::super::main_window_options(cx);apply(cx,&mut opts,&saved);
                        let Some(WindowBounds::Windowed(wanted))=opts.window_bounds else{anyhow::bail!("missing window bounds")};
                        opts.focus=false;opts.show=true;
                        let h=cx.open_window_sync(opts,|_,cx|cx.new(|_|View))?;
                        Ok::<_,anyhow::Error>((h,wanted))
                    })?;
                    cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                    let actual=cx.update_window(h.into(),|_,w,cx|{
                        let hwnd=crate::capture::extract_window_hwnd(w).unwrap();anyhow::ensure!(unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()}!=hwnd);
                        w.refresh();w.draw(cx).clear(cx);w.render_to_image()?.save(out.join("restored.png"))?;
                        let actual=w.window_bounds().get_bounds();
                        let viewport=w.viewport_size();anyhow::ensure!((viewport.width-wanted.size.width).as_f32().abs()<1. && (viewport.height-wanted.size.height).as_f32().abs()<1.,"client size did not restore {viewport:?}");
                        let delta=|(a,b):(Pixels,Pixels)|(a-b).as_f32().abs();
                        anyhow::ensure!([(actual.origin.x,wanted.origin.x),(actual.origin.y,wanted.origin.y),(actual.size.width,wanted.size.width),(actual.size.height,wanted.size.height)].into_iter().all(|v|delta(v)<1.),"restore {wanted:?} vs {actual:?}");
                        restore_mode(w,true,true);
                        Ok::<_,anyhow::Error>(actual)
                    })??;
                    for _ in 0..40 {if h.update(cx,|_,w,_|w.is_fullscreen())?{break;}cx.background_executor().timer(std::time::Duration::from_millis(25)).await;}
                    h.update(cx,|_,w,_|->anyhow::Result<()>{
                        anyhow::ensure!(matches!(w.window_bounds(),WindowBounds::Fullscreen(_)),"fullscreen did not restore");
                        w.toggle_fullscreen();Ok(())
                    })??;
                    for _ in 0..40 {if h.update(cx,|_,w,_|!w.is_fullscreen()&&w.is_maximized())?{break;}cx.background_executor().timer(std::time::Duration::from_millis(25)).await;}
                    h.update(cx,|_,w,_|->anyhow::Result<()>{anyhow::ensure!(w.is_maximized()&&!w.is_fullscreen(),"leaving fullscreen did not return to maximized");Ok(())})??;
                    let receipt=serde_json::json!({"passed":true,"electronFile":true,"smallWorkArea":[700,600],"detachedMonitorRecentered":true,"existingSecondMonitorKept":true,"maximizedBehindFullscreen":true,"wanted":format!("{wanted:?}"),"actual":format!("{actual:?}")});
                    fs::write(out.join("result.json"),serde_json::to_vec_pretty(&receipt)?)?;
                    Ok::<_,anyhow::Error>(())
                }.await;
                *status.borrow_mut()=Some(run);cx.update(|cx|cx.quit());
            }).detach();
        });
        recv.borrow_mut()
            .take()
            .ok_or_else(|| anyhow::anyhow!("window restore fixture did not run"))?
    }
}
