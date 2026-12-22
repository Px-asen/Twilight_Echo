pub use crate::tray_menu::*;
use crate::{Win32Error,Win32Result};
use crossbeam_channel::{Sender,Receiver};
use std::{cell::RefCell,path::Path};

pub struct SystemTrayHost {
    native:RefCell<Option<platform::Native>>,
    tx: Sender<TrayEvent>, rx:Receiver<TrayEvent>,
}
impl SystemTrayHost {
    pub fn new()->Self{
        let (tx,rx)=crossbeam_channel::unbounded();
        Self {native:Default::default(),tx,rx}
    }
    pub fn start(&self,path:Option<&Path>,initial:TrayMenuState)->Win32Result<()> {
        let image=match path {
            None=>image::load_from_memory(include_bytes!("../../../resources/icon.png")),
            Some(path)=>image::open(path),
        }.map_err(|e|Win32Error::Message(e.to_string()))?;
        let icon=image.resize_exact(36,36,image::imageops::FilterType::Lanczos3).into_rgba8().into_raw();
        *self.native.borrow_mut()=Some(platform::Native::start(self.tx.clone(),initial,icon)?);
        Ok(())
    }
    pub fn is_available(&self)->bool {self.native.borrow().as_ref().is_some_and(platform::Native::available)}
    pub fn update(&self,state:TrayMenuState)->bool {self.native.borrow().as_ref().is_some_and(|t|t.update(state))}
    pub fn events(&self)->&Receiver<TrayEvent>{&self.rx}
    pub fn stop(&self){self.native.borrow_mut().take();}
}

#[cfg(target_os="linux")]
mod platform {
    use super::*;
    use ksni::{MenuItem,blocking::{TrayMethods,Handle},menu::*};
    use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
    struct Tray {tx:Sender<TrayEvent>,state:TrayMenuState,icon:Vec<u8>,online:Arc<AtomicBool>}
    impl ksni::Tray for Tray {
        fn id(&self)->String{"twilight-echo".into()}
        fn title(&self)->String{self.state.tooltip()}
        fn icon_pixmap(&self)->Vec<ksni::Icon>{vec![ksni::Icon{width:36,height:36,data:self.icon.clone()}]}
        fn activate(&mut self,_:i32,_:i32){let _=self.tx.send(TrayEvent::RestoreMainWindow);}
        fn menu(&self)->Vec<MenuItem<Self>>{items(build_tray_menu_entries(&self.state))}
        fn watcher_online(&self){self.online.store(true,Ordering::Release);}
        fn watcher_offline(&self,_:ksni::OfflineReason)->bool{
            self.online.store(false,Ordering::Release);
            let _=self.tx.send(TrayEvent::RestoreMainWindow);
            true
        }
    }
    fn items(entries:Vec<TrayMenuEntry>)->Vec<MenuItem<Tray>>{
        entries.into_iter().map(|TrayMenuEntry{id,label,kind,enabled}|{
            let activate=Box::new(move |t:&mut Tray|{if enabled && let Some(ev)=command_id_to_event(id){let _=t.tx.send(ev);}});
            match kind {
                TrayMenuEntryKind::Separator=>MenuItem::Separator,
                TrayMenuEntryKind::Submenu(children)=>SubMenu{label,enabled,submenu:items(children),..Default::default()}.into(),
                TrayMenuEntryKind::Checkbox{checked}|TrayMenuEntryKind::Radio{checked}=>CheckmarkItem{label,checked,enabled,activate,..Default::default()}.into(),
                TrayMenuEntryKind::Normal=>StandardItem{label,enabled,activate,..Default::default()}.into(),
            }
        }).collect()
    }
    pub struct Native(Handle<Tray>,Arc<AtomicBool>);
    impl Native {
        pub fn start(tx:Sender<TrayEvent>,state:TrayMenuState,mut icon:Vec<u8>)->Win32Result<Self>{
            for rgba in icon.chunks_exact_mut(4){rgba.rotate_right(1);}
            let online=Arc::new(AtomicBool::new(true));
            let tray=Tray{tx,state,icon,online:online.clone()};
            let handle=tray.spawn().map_err(|e|Win32Error::Message(e.to_string()))?;
            Ok(Self(handle,online))
        }
        pub fn available(&self)->bool{!self.0.is_closed() && self.1.load(Ordering::Acquire)}
        pub fn update(&self,state:TrayMenuState)->bool{self.0.update(|t|t.state=state).is_some()}
    }
    impl Drop for Native {fn drop(&mut self){self.0.shutdown().wait();}}
}

#[cfg(target_os="macos")]
mod platform {
    use super::*;
    use tray_icon::{TrayIcon,TrayIconBuilder,Icon,menu::{Menu,MenuEvent,MenuItem,CheckMenuItem,PredefinedMenuItem,Submenu,IsMenuItem}};
    fn failure(e:impl std::fmt::Display)->Win32Error{Win32Error::Message(e.to_string())}
    fn item(entry:TrayMenuEntry)->Win32Result<Box<dyn IsMenuItem>>{
        let TrayMenuEntry{id,label,enabled,kind}=entry;
        let id=format!("twilight.tray.{id}");
        Ok(match kind {
            TrayMenuEntryKind::Separator=>Box::new(PredefinedMenuItem::separator()),
            TrayMenuEntryKind::Submenu(entries)=>{
                let sub=Submenu::new(label,enabled);
                for entry in entries {sub.append(item(entry)?.as_ref()).map_err(failure)?;}
                Box::new(sub)
            },
            TrayMenuEntryKind::Checkbox{checked}|TrayMenuEntryKind::Radio{checked}=>Box::new(CheckMenuItem::with_id(id,label,enabled,checked,None)),
            TrayMenuEntryKind::Normal=>Box::new(MenuItem::with_id(id,label,enabled,None)),
        })
    }
    fn menu(state:&TrayMenuState)->Win32Result<Menu>{
        let menu=Menu::new();
        menu.append(&MenuItem::with_id("twilight.restore","Twilight Echo",true,None)).map_err(failure)?;
        for entry in build_tray_menu_entries(state){menu.append(item(entry)?.as_ref()).map_err(failure)?;}
        Ok(menu)
    }
    pub struct Native(TrayIcon);
    impl Native {
        pub fn start(tx:Sender<TrayEvent>,state:TrayMenuState,icon:Vec<u8>)->Win32Result<Self>{
            let tray=TrayIconBuilder::new().with_icon(Icon::from_rgba(icon,36,36).map_err(failure)?)
                .with_menu(Box::new(menu(&state)?)).with_tooltip(state.tooltip()).build().map_err(failure)?;
            MenuEvent::set_event_handler(Some(move |event:MenuEvent| {
                let id=event.id.0;
                if id=="twilight.restore" {let _=tx.send(TrayEvent::RestoreMainWindow);}
                else if let Some(ev)=id.strip_prefix("twilight.tray.").and_then(|s|s.parse().ok()).and_then(command_id_to_event){let _=tx.send(ev);}
            }));
            Ok(Self(tray))
        }
        pub fn available(&self)->bool{true}
        pub fn update(&self,state:TrayMenuState)->bool{
            let Ok(menu)=menu(&state) else{return false};
            self.0.set_menu(Some(Box::new(menu)));
            self.0.set_tooltip(Some(state.tooltip())).is_ok()
        }
    }
}
