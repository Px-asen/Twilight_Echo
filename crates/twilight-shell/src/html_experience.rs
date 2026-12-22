//! A mounted HTML surface owns one browser session. The desktop controller supplies
//! the isolated native child window; shell views only publish layout and UI state.
use gpui::{prelude::*, *};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
use crate::hub_pages::HtmlBridgeSessionStatus;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Placement { Page, Panel, Sidebar }
#[derive(Clone,Copy)]
pub struct Geometry { pub window:AnyWindowHandle,pub bounds:Bounds<Pixels>,pub clip:Bounds<Pixels>,pub scale:f32 }
pub struct Mount {
    pub id:u64,pub plugin_id:String,pub experience_id:String,pub title:String,pub placement:Placement,
    pub geometry:Cell<Option<Geometry>>,pub status:RefCell<HtmlBridgeSessionStatus>,
    pub retry:Cell<bool>,pub exited:Cell<bool>,
    pub focus:FocusHandle,pub focused:Cell<bool>,pub focus_request:Cell<Option<bool>>,
    /// The page as a picture, where the desktop cannot place a native child window.
    #[cfg(target_os="linux")]
    pub remote:RefCell<Option<Rc<crate::remote_page::RemotePage>>>,
    /// The page as a view of its own, composited beneath whatever the interface draws over it.
    #[cfg(target_os="macos")]
    pub native:RefCell<Option<NativeView>>,
}
thread_local! {
    static NEXT:Cell<u64>=const{Cell::new(0)};
    static MOUNTS:RefCell<Vec<Weak<Mount>>>=const{RefCell::new(Vec::new())};
}
pub fn mounted()->Vec<Rc<Mount>> {
    MOUNTS.with(|list|{let mut list=list.borrow_mut();list.retain(|m|m.strong_count()>0);list.iter().filter_map(Weak::upgrade).collect()})
}
#[derive(IntoElement)]
pub struct HtmlExperience {plugin_id:String,experience_id:String,title:String,placement:Placement}
impl HtmlExperience {
    pub fn new(plugin_id:impl Into<String>,experience_id:impl Into<String>,title:impl Into<String>,placement:Placement)->Self {
        Self{plugin_id:plugin_id.into(),experience_id:experience_id.into(),title:title.into(),placement}
    }
}
impl RenderOnce for HtmlExperience {
    fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement {
        let key=SharedString::from(format!("html-experience-{:?}-{}-{}",self.placement,self.plugin_id,self.experience_id));
        let state=w.use_keyed_state(key,cx,|_,cx| {
            let mount=Rc::new(Mount{id:NEXT.with(|n|{let id=n.get()+1;n.set(id);id}),plugin_id:self.plugin_id,experience_id:self.experience_id,title:self.title,placement:self.placement,geometry:Cell::new(None),status:RefCell::new(HtmlBridgeSessionStatus::Connecting),retry:Cell::new(false),exited:Cell::new(false),focus:cx.focus_handle(),focused:Cell::new(false),focus_request:Cell::new(None),#[cfg(target_os="linux")]remote:RefCell::new(None),#[cfg(target_os="macos")]native:RefCell::new(None)});
            MOUNTS.with(|list|list.borrow_mut().push(Rc::downgrade(&mount)));mount
        });
        let mount=state.read(cx).clone();
        let status=mount.status.borrow().clone();
        let locale=twilight_ui::ActiveLocaleState::current(cx);
        let error=match &status {HtmlBridgeSessionStatus::Error(e)|HtmlBridgeSessionStatus::Unavailable(e)=>Some(e.clone()),_=>None};
        let connected=matches!(status,HtmlBridgeSessionStatus::Connected{..});
        let exited=mount.exited.get();let retry=mount.clone();
        #[cfg(target_os="linux")]
        let remote=mount.remote.borrow().clone().filter(|_|connected&&!exited);
        #[cfg(target_os="linux")]
        let (clicked,focus)=(remote.clone(),mount.focus.clone());
        #[cfg(target_os="macos")]
        let native=mount.native.borrow().clone().filter(|_|connected&&!exited);
        let mut root=div().id("html-surface").track_focus(&mount.focus).tab_stop(connected).relative().size_full().min_w_0().min_h_0().overflow_hidden()
            .child(canvas(move|b,w,_|{
                mount.geometry.set(Some(Geometry{window:w.window_handle(),bounds:b,clip:b.intersect(&w.content_mask().bounds),scale:w.scale_factor()}));
                let focused=mount.focus.is_focused(w);
                #[cfg(target_os="linux")]
                if clicked.as_ref().is_some_and(|page|page.take_pressed()) {mount.focused.set(true);}
                if focused && !mount.focused.replace(focused) {mount.focus_request.set(Some(w.modifiers().shift));}
                if !focused {mount.focused.set(false);}
            },|_,_,_,_|{}).size_full());
        #[cfg(target_os="linux")]
        if let Some(page)=&remote {
            root=crate::remote_page::keyboard(root.child(crate::remote_page::picture(page,&focus,w,cx)),page);
        }
        #[cfg(target_os="macos")]
        if let Some(page)=native {
            root=root.child(div().absolute().inset_0().child(page));
        }
        if !connected || exited {
            let label=error.clone().unwrap_or_else(||twilight_ui::l(locale,if exited{"界面已关闭"}else{"正在连接…"},if exited{"Interface closed"}else{"Connecting…"}).into());
            root=root.child(div().absolute().inset_0().flex().flex_col().items_center().justify_center().gap_2().p_3().text_size(px(12.)).child(label)
                .when(error.is_some()||exited,|d|d.child(twilight_ui::BohrButton::new("html-retry",twilight_ui::l(locale,"重试","Retry")).size(twilight_ui::BohrButtonSize::Sm).on_click(move|_,w,cx|{retry.retry.set(true);retry.exited.set(false);w.refresh();cx.refresh_windows();}))));
        }
        root
    }
}
