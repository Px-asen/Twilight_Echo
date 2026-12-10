use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use serde_json::json;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use twilight_shell::{AppShellView, view_model::QueueRowViewModel};
use twilight_ui::{ActiveThemeState, audit::NativeUiAudit};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

struct QueueFixture(Entity<AppShellView>);
impl Render for QueueFixture {
    fn render(&mut self,w:&mut Window,_:&mut Context<Self>)->impl IntoElement {
        let size=w.viewport_size();
        div().relative().w(size.width).h(size.height).bg(rgb(0x17191e)).child(self.0.clone())
    }
}

fn main() -> Result<()> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("expected evidence directory"))?,
    );
    std::fs::create_dir_all(&out)?;
    let result = Rc::new(RefCell::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move|cx| {
        cx.set_quit_mode(QuitMode::Explicit);
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        ActiveThemeState::init_global(cx);
        cx.set_global(NativeUiAudit::default());
        cx.spawn(async move |cx|{
            let job=async{
                let h=cx.update(|cx|{
                    let mut o=twilight_app::app_controller::main_window_options(cx);
                    o.show=false;o.focus=false;o.window_bounds=Some(WindowBounds::Windowed(Bounds::new(point(px(0.),px(0.)),size(px(1040.),px(720.)))));
                    cx.open_window_sync(o, |_,cx|cx.new(|cx|{
                    let mut view=AppShellView::new(&Default::default());
                    let m=&mut view.model;
                    m.menu_open=false;m.queue.open=true;m.queue.total=1;m.queue.current_index=Some(0);
                    m.playback.track_id=Some("a1".into());m.playback.is_playing=true;
                    m.queue.rows=vec![QueueRowViewModel{index:0,title:"01 · Daybreak".into(),artist:"Mira Chen".into(),track_id:"a1".into(),queue_entry_id:"occ-a1".into(),cover_url:None,unavailable:false}];
                    QueueFixture(cx.new(|_|view))
                }))})?;
                h.update(cx,|_,w,_|twilight_app::capture::present_motion_fixture(w,1040.,720.))??;
                cx.background_executor().timer(Duration::from_millis(220)).await;
                let mut records=Vec::new();
                for (kind,playing,ms,os,count) in [("playing",true,280,false,7),("paused",false,280,false,2),("off",true,0,false,2),("system-reduced",true,120,true,2),("resumed",true,280,false,3)] {
                    h.update(cx,|v,_,cx|v.0.update(cx,|v,cx|{v.model.playback.is_playing=playing;v.model.bar_motion_ms=ms;v.model.system_reduced_motion=os;cx.notify();}))?;
                    let start=Instant::now();let mut samples=Vec::new();
                    for n in 0..count {
                        let (bars,image,scale)=cx.update_window(h.into(),|_,w,cx|{
                            ensure!(w.is_visible() && unsafe{GetForegroundWindow()}!=twilight_app::capture::extract_window_hwnd(w).unwrap());
                            w.refresh();w.draw(cx).clear(cx);
                            let bars = cx.global::<NativeUiAudit>().elements.get("queue-playing-bars").cloned().ok_or_else(||anyhow::anyhow!("missing queue bars"))?;
                            let image=w.render_to_image()?; let scale=w.scale_factor();
                            let b=bars[0]; let x=((b[0]+1.5)*scale) as u32;let y=((b[1]+b[3]*0.5)*scale) as u32;
                            ensure!(x>5&&x<image.width()&&y<image.height(),"bars outside readback: {b:?}, scale {scale}, viewport {:?}, pixel dimensions {:?}",w.viewport_size(),image.dimensions());
                            let bar=image.get_pixel(x,y).0;let bg=image.get_pixel(x-5,y).0;
                            ensure!(bar[..3].iter().zip(&bg[..3]).any(|(a,b)|a.abs_diff(*b)>15),"unpainted queue at ({x},{y}): {bar:?} vs {bg:?}; scale {scale}, viewport {:?}",w.viewport_size());
                            Ok::<_,anyhow::Error>((bars,image,scale))
                        })??;
                        let file=format!("{kind}-{n}.png");
                        samples.push(bars.clone());records.push(json!({"file":file,"bars":bars,"scale":scale,"ms":start.elapsed().as_secs_f64()*1000.}));image.save(out.join(file))?;
                        cx.background_executor().timer(Duration::from_millis(77)).await;
                    }
                    if kind=="playing" || kind=="resumed" {ensure!(samples.windows(2).any(|s|(s[0][0][3]-s[1][0][3]).abs()>0.5),"bars did not move");}
                    else{let height=if !playing{4.48}else if os{7.7}else{14.}; ensure!(samples.iter().flatten().all(|r|(r[3]-height).abs()<0.001));}
                }
                std::fs::write(out.join("queue.json"),serde_json::to_vec_pretty(&records)?)?;
                Ok::<_,anyhow::Error>(())
            }.await;
            *result.borrow_mut()=Some(job);cx.update(|cx|cx.quit());
        }).detach();
    });
    ret.take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}
