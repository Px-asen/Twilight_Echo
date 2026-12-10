//! Captures the same mixed inline cases exercised by gpui_css_inline.
#[path = "../tests/support/inline_layout_fixture.rs"]
mod fixture;

use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, point, px, size};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

fn main() -> anyhow::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("expected a fresh capture directory"))?;
    anyhow::ensure!(!out.exists(), "capture directory already exists");
    std::fs::create_dir_all(&out)?;
    std::thread::Builder::new()
        .name("inline-review".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || run(out))?
        .join()
        .map_err(|_| anyhow::anyhow!("inline review panicked"))?
}

fn run(out: PathBuf) -> anyhow::Result<()> {
    let result = Arc::new(Mutex::new(None));
    let completion = result.clone();
    gpui_platform::application().run(move |cx| {
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        let observed = fixture::Observed::default();
        let h = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(520.), px(220.))))),
            show: false,
            focus: false,
            ..Default::default()
        }, |_, cx| cx.new(|_| fixture::MixedBoxView {
            observed: observed.clone(), width: 400., margins: false, sizing: false, shifted: false, with_text: true, fixed_children: false,
        })).unwrap();
        cx.spawn(async move |cx| {
            let captured = async {
                #[cfg(windows)]
                {
                    let (hwnd, scale) = cx.update_window(h.into(), |_, w, _| {
                        (twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize, w.scale_factor())
                    })?;
                    cx.background_executor().spawn(async move {
                        use windows::Win32::{Foundation::{HWND,RECT}, UI::WindowsAndMessaging::*};
                        let h = HWND(hwnd as *mut _);
                        let (mut outer, mut client)=(RECT::default(),RECT::default());
                        unsafe {
                            GetWindowRect(h,&mut outer)?; GetClientRect(h,&mut client)?;
                            SetWindowPos(h,None,0,0,(520.*scale) as i32+outer.right-outer.left-client.right+client.left,
                                (220.*scale) as i32+outer.bottom-outer.top-client.bottom+client.top,
                                SWP_NOACTIVATE|SWP_NOZORDER|SWP_NOMOVE)?;
                        }
                        Ok::<_,anyhow::Error>(())
                    }).await?;
                    cx.background_executor().timer(Duration::from_millis(80)).await;
                }
                let mut states = Vec::new();
                for (name, width, margins, sizing, shifted, text, fixed_children) in [
                    ("baseline", 400., false, false, false, true, false),
                    ("margins", 400., true, false, false, true, false),
                    ("sizing-wide", 200., false, true, false, true, false),
                    ("sizing-narrow", 120., false, true, false, true, false),
                    ("sizing-fixed", 200., false, true, false, true, true),
                    ("relative-text", 400., false, false, true, true, false),
                    ("baseline-boxes", 400., false, false, false, false, false),
                    ("relative-boxes", 400., false, false, true, false, false),
                    ("restored", 400., false, false, false, true, false),
                ] {
                    h.update(cx, |v, w, cx| {
                        v.width=width; v.margins=margins; v.sizing=sizing; v.shifted=shifted; v.with_text=text; v.fixed_children=fixed_children;
                        v.observed.borrow_mut().clear(); cx.notify(); w.refresh();
                    })?;
                    cx.background_executor().timer(Duration::from_millis(80)).await;
                    let (viewport, scale) = cx.update_window(h.into(), |_, w, cx| -> anyhow::Result<_> {
                        anyhow::ensure!(w.viewport_size().width > px(400.) && w.viewport_size().height > px(180.), "invalid hidden viewport {:?}", w.viewport_size());
                        #[cfg(windows)] {
                            let h=twilight_app::capture::extract_window_hwnd(w).unwrap();
                            anyhow::ensure!(!unsafe{windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h)}.as_bool(), "fixture became visible");
                        }
                        w.draw(cx).clear(cx);
                        let image=w.render_to_image()?;
                        anyhow::ensure!(image.width()>400 && image.height()>180,"invalid capture dimensions");
                        image.save(out.join(format!("{name}.png")))?;
                        Ok(([w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()], w.scale_factor()))
                    })??;
                    let rects = observed.borrow().iter().map(|(key,b)| ((*key).to_owned(),serde_json::json!({
                        "x":b.left().as_f32(),"y":b.top().as_f32(),"width":b.size.width.as_f32(),"height":b.size.height.as_f32()
                    }))).collect::<std::collections::BTreeMap<_,_>>();
                    states.push(serde_json::json!({"name":name,"width":width,"margins":margins,"sizing":sizing,"shifted":shifted,"text":text,"fixedChildren":fixed_children,"rects":rects,"viewport":viewport,"scale":scale}));
                }
                std::fs::write(out.join("geometry.json"), serde_json::to_vec_pretty(&states)?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *completion.lock().unwrap() = Some(captured);
            cx.update(|cx| cx.quit());
        }).detach();
    });
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("capture exited without a result"))?
}
