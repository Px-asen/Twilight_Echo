use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use twilight_shell::{AppShellView, view_model::NavigationPageEntry};
use twilight_ui::{ActiveThemeState, audit::NativeUiAudit};

struct Host(Entity<AppShellView>);
impl Render for Host {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let z = w.viewport_size();
        div()
            .relative()
            .w(z.width)
            .h(z.height)
            .bg(rgb(0x17191e))
            .child(self.0.clone())
    }
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("expected capture directory"))?,
    );
    std::fs::create_dir_all(&out)?;
    let result = Rc::new(RefCell::new(None));
    let ret = result.clone();
    gpui_platform::application().run(move |cx|{
        cx.set_quit_mode(QuitMode::Explicit);
        twilight_app::fonts::register_bundled_fonts(cx).unwrap();
        ActiveThemeState::init_global(cx);
        cx.set_global(NativeUiAudit::default());
        cx.spawn(async move|cx|{
            let job=async {
                let h=cx.update(|cx|{
                    let mut o=twilight_app::app_controller::main_window_options(cx);
                    o.focus=false;o.show=false;
                    cx.open_window_sync(o,|w,cx|{
                        let mut theme=cx.global::<ActiveThemeState>().clone();
                        theme.set_mode(twilight_theme::ThemeMode::Dark,true);
                        ActiveThemeState::set_window_theme(w.window_handle().window_id(),theme,cx);
                        let shell=cx.new(|_|{
                            let mut v=AppShellView::new(&Default::default());let m=&mut v.model;
                            m.menu_open=true;m.active_page_id="search".into();m.active_route_title="搜索".into();
                            m.bar_motion_ms=280;m.theme_mode=twilight_theme::ThemeMode::Dark;
                            m.pages=[("local-home","主页","navigation.home"),("search","搜索","navigation.search"),("streaming-home","流媒体音乐","navigation.streaming"),("local-library","音乐库","navigation.songs"),("recent","最近播放","navigation.recent")]
                                .into_iter().map(|(id,title,icon)|NavigationPageEntry{id:id.into(),title:title.into(),icon:icon.into(),group_id:None,group_title:None,custom_icon:None,visible:true}).collect();
                            v
                        });cx.new(|_|Host(shell))
                    })
                })?;
                h.update(cx,|_,w,_|twilight_app::capture::present_motion_fixture(w,1040.,720.))??;
                cx.background_executor().timer(Duration::from_millis(220)).await;
                let (raw,scale)=cx.update_window(h.into(),|_,w,_|(twilight_app::capture::extract_window_hwnd(w).unwrap().0 as usize,w.scale_factor()))?;
                for _ in 0..3{
                    let z=cx.update_window(h.into(),|_,w,cx|{w.bounds_changed(cx);w.viewport_size()})?;
                    if (z.width.as_f32()-1040.).abs()<1. && (z.height.as_f32()-720.).abs()<1.{break}
                    cx.background_executor().spawn(async move{twilight_app::app_controller::settings_navigation_probe::size_hidden(raw,(1040.*scale)as i32,(720.*scale)as i32)}).await?;
                }
                for phase in ["initial","close","open"] {
                    let open=phase!="close";
                    h.update(cx,|v,_,cx|v.0.update(cx,|s,cx|{s.model.menu_open=open;cx.notify()}))?;
                    let samples=cx.update_window(h.into(),|_,w,cx|{
                        let z=w.viewport_size();anyhow::ensure!(w.is_visible()&&(z.width.as_f32()-1040.).abs()<1. && (z.height.as_f32()-720.).abs()<1.,"viewport {:?}",z);
                        anyhow::ensure!(unsafe{windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()}!=twilight_app::capture::extract_window_hwnd(w).unwrap());
                        let start=Instant::now();let mut seq=Vec::new();
                        loop{
                            w.refresh();w.draw(cx).clear(cx);let a=cx.global::<NativeUiAudit>();
                            let state:Value=serde_json::from_str(&a.values["sidebar-motion"])?;
                            let frame=json!({"ms":start.elapsed().as_secs_f64()*1000.,"scale":w.scale_factor(),"sidebar":state});
                            let image=w.render_to_image()?;
                            // Keep readback time on the real clock; store only the evidence region.
                            let region=image::imageops::crop_imm(&image,0,0,(210.*scale) as u32,(330.*scale) as u32).to_image();
                            seq.push((frame,region));
                            if start.elapsed()>=Duration::from_millis(if phase=="initial"{50}else{400}){break;}
                        } Ok::<_,anyhow::Error>(seq)
                    })??;
                    let mut frames=Vec::new();
                    for(i,(mut frame,img))in samples.into_iter().enumerate(){let file=format!("{phase}-{i:02}.png");img.save(out.join(&file))?;frame["file"]=file.into();frames.push(frame);}
                    std::fs::write(out.join(format!("{phase}.json")),serde_json::to_vec_pretty(&frames)?)?;
                    if phase!="initial" {anyhow::ensure!(frames.iter().any(|f|f["sidebar"]["labelOpacity"].as_f64().is_some_and(|a|a>0.3&&a<0.96)),"no early transition captured");}
                }
                Ok::<_,anyhow::Error>(())
            }.await;
            *result.borrow_mut()=Some(job);cx.update(|cx|cx.quit());
        }).detach();
    });
    ret.take()
        .ok_or_else(|| anyhow::anyhow!("probe did not finish"))?
}
