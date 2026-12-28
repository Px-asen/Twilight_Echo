//! MPRIS and Now Playing have process scope: changing GPUI windows must not tear down playback.
use crate::{Win32Error, Win32Result};
pub use crate::media_state::*;
use crossbeam_channel::{Receiver,Sender};
use souvlaki::{MediaControlEvent as Event, MediaControls,MediaMetadata,MediaPlayback,MediaPosition,PlatformConfig,SeekDirection};
use std::{cell::RefCell,time::Duration};

fn translate(event:Event)->Option<SmtcEvent> {
    use SmtcButton as B;
    use SeekDirection::*;
    let button=match event {
        Event::Play=>B::Play, Event::Pause=>B::Pause, Event::Next=>B::Next,
        Event::Previous=>B::Previous,Event::Stop=>B::Stop,
        Event::Seek(Forward)=>B::FastForward, Event::Seek(Backward)=>B::Rewind,
        Event::SeekBy(dir,amount)=>return Some(SmtcEvent::SeekBy{delta_seconds:amount.as_secs_f64()*if dir==Forward{1.}else{-1.}}),
        Event::SetPosition(p)=>return Some(SmtcEvent::Position{position_seconds:p.0.as_secs_f64()}),
        Event::Toggle=>return Some(SmtcEvent::Toggle),
        Event::SetVolume(v) if v.is_finite()=>return Some(SmtcEvent::Volume{volume:v.clamp(0.,1.)}),
        Event::Raise=>return Some(SmtcEvent::Raise),Event::Quit=>return Some(SmtcEvent::Quit),
        Event::OpenUri(_)|Event::SetVolume(_)=>return None,
    };
    Some(SmtcEvent::Button{button})
}

#[derive(Default)]
struct State {
    controls:Option<MediaControls>,
    metadata:Option<(String,Option<Duration>)>,
    error:Option<String>,
    #[cfg(target_os="linux")]
    volume:Option<f64>,
}

pub struct WindowsSmtcService {
    state:RefCell<State>,tx:Sender<SmtcEvent>,rx:Receiver<SmtcEvent>,
}
impl WindowsSmtcService {
    pub fn with_default_identity()->Self {
        let (tx,rx)=crossbeam_channel::unbounded();
        Self{state:Default::default(),tx,rx}
    }
    pub fn events(&self)->&Receiver<SmtcEvent>{&self.rx}
    pub fn rebind_hwnd(&self,_:Option<()>)->Win32Result<()>{
        let mut state=self.state.borrow_mut();
        if state.controls.is_some(){return Ok(())}
        let tx=self.tx.clone();
        let result=MediaControls::new(PlatformConfig{dbus_name:"TwilightEcho",display_name:"Twilight Echo",hwnd:None}).and_then(|mut controls|{
            controls.attach(move |event| {if let Some(action)=translate(event){let _=tx.send(action);}})?;
            Ok(controls)
        });
        match result {
            Ok(controls)=>{*state=State{controls:Some(controls),..Default::default()};Ok(())},
            Err(e)=>{state.error=Some(e.to_string());Err(Win32Error::Message(e.to_string()))}
        }
    }
    pub fn status(&self)->SystemMediaNativeStatus {
        let state=self.state.borrow();
        SystemMediaNativeStatus{supported:true,active:state.controls.is_some() && state.error.is_none(),last_error:state.error.clone()}
    }
    #[cfg(target_os="linux")]
    pub fn sync_volume(&self,v:f64){
        let mut s=self.state.borrow_mut();
        if v.is_finite() && s.volume!=Some(v) && let Some(c)=s.controls.as_mut() && c.set_volume(v).is_ok() {s.volume=Some(v);}
    }
    pub fn update(&self,u:SmtcUpdate)->bool {
        if !u.enabled {self.stop();return true;}
        let mut state=self.state.borrow_mut();
        let State{controls,metadata,error,..}=&mut *state;
        let Some(controls)=controls.as_mut() else{return false};
        let duration=Duration::try_from_secs_f64(u.duration_seconds).ok().filter(|d| !d.is_zero() && d.as_micros()<=i64::MAX as u128);
        let progress=Duration::try_from_secs_f64(u.position_seconds).ok().filter(|d|d.as_micros()<=i64::MAX as u128).map(MediaPosition);
        let current=u.has_track.then(||(u.metadata_key(),duration));
        if *metadata!=current {
            let meta=if u.has_track {MediaMetadata{
                title:Some(&u.title),artist:Some(&u.artist),album:Some(&u.album),duration,
                cover_url:(!u.cover_uri.is_empty()).then_some(u.cover_uri.as_str()),
            }}else{MediaMetadata::default()};
            if let Err(e)=controls.set_metadata(meta){*error=Some(e.to_string());return false;}
            *metadata=current;
        }
        let playback=if !u.has_track{MediaPlayback::Stopped}else if u.is_playing{MediaPlayback::Playing{progress}}else{MediaPlayback::Paused{progress}};
        *error=controls.set_playback(playback).err().map(|e|e.to_string());
        error.is_none()
    }
    pub fn stop(&self){*self.state.borrow_mut()=State::default();while self.rx.try_recv().is_ok(){}}
}

#[test]
fn relative_seek_preserves_direction_and_precision(){
    assert_eq!(translate(Event::SeekBy(SeekDirection::Backward,Duration::from_millis(1250))),Some(SmtcEvent::SeekBy{delta_seconds:-1.25}));
    assert_eq!(translate(Event::SetVolume(1.5)),Some(SmtcEvent::Volume{volume:1.}));
    assert_eq!(translate(Event::SetVolume(f64::NAN)),None);
}
