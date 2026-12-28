//! Separate, shared-mode output for MV audio. It starts silent and acquires the song
//! suppression lease only after the exact occurrence and a decodable audio track are ready.
use super::worker::Clock;
use gpui::{AppContext, Task};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{runtime::Handle, sync::watch};
use twilight_core::{
    ActiveAudioZone, TwilightRuntime,
    tae::{Engine, InputProvider, OutputBackend, OutputConfig, SeekableInputStream},
    twilight_plugins::mv_media::{GrantedMedia, MediaReader},
};
use twilight_gpu_fx::MvSyncController;

const ADDRESS: &str = "twilight-mv://current/soundtrack.mp4";
struct Input {
    reader: Arc<MediaReader>,
    rt: Handle,
    stop: watch::Receiver<bool>,
}
struct Stream {
    reader: Arc<MediaReader>,
    rt: Handle,
    stop: watch::Receiver<bool>,
    local: watch::Sender<bool>,
}
impl InputProvider for Input {
    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        (source == ADDRESS && !*self.stop.borrow()).then(|| {
            Box::new(Stream {
                reader: self.reader.clone(),
                rt: self.rt.clone(),
                stop: self.stop.clone(),
                local: watch::channel(false).0,
            }) as _
        })
    }
}
impl SeekableInputStream for Stream {
    fn size(&self) -> i64 {
        self.reader.byte_len() as i64
    }
    fn read_at(&self, offset: u64, out: &mut [u8]) -> i32 {
        let mut cancelled = self.stop.clone();
        let mut local = self.local.subscribe();
        self.rt.block_on(async{
            tokio::select!{biased;_=cancelled.wait_for(|s|*s)=>-1,_=local.wait_for(|s|*s)=>-1,read=self.reader.read_at(offset,out)=>read.map_or(-1,|v|v as i32)}
        })
    }
    fn cancel(&self) {
        self.local.send_replace(true);
    }
}
#[derive(Clone, Copy)]
struct Plan {
    clock: Clock,
    volume: f64,
}
#[derive(Debug, Default, Clone)]
pub(super) struct Status {
    pub audible_route: bool,
    pub position: f64,
    pub gain: f64,
    pub state: String,
    pub error: bool,
    pub peak: Option<f64>,
}
pub(super) struct Audio {
    stop: watch::Sender<bool>,
    plan: watch::Sender<Plan>,
    status: Arc<Mutex<Status>>,
    _task: Task<Result<(), tokio::task::JoinError>>,
}
impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.send_replace(true);
    }
}
impl Audio {
    pub fn new<C: AppContext>(
        rt: Arc<TwilightRuntime>,
        occurrence: String,
        media: GrantedMedia,
        clock: Clock,
        volume: f64,
        cx: &C,
    ) -> Self {
        let (stop, mut cancel) = watch::channel(false);
        let (plan, mut plans) = watch::channel(Plan { clock, volume });
        let status = Arc::new(Mutex::new(Status::default()));
        let state = status.clone();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let result=async{
                let reader=tokio::select!{biased;_=cancel.wait_for(|c|*c)=>return Ok(()),r=media.open()=>r?};
                let handle=Handle::current();let state=state.clone();let mut stop=cancel.clone();
                tokio::task::spawn_blocking(move||->anyhow::Result<()>{
                    let e=Engine::new()?;
                    e.set_volume(0.)?;
                    e.set_output_config(&OutputConfig{output:OutputBackend::desktop_default(),exclusive:false,..Default::default()})?;
                    e.set_input_provider(Some(Arc::new(Input{reader:Arc::new(reader),rt:handle.clone(),stop:stop.clone()})))?;
                    e.load(ADDRESS,plans.borrow().clock.now().max(0.))?;
                    let current=rt.app().playback().snapshot();
                    if *stop.borrow()||current.window.as_ref().and_then(|w|w.current.as_ref()).map(|v|&v.entry_id)!=Some(&occurrence)||!matches!(rt.zones().active_zone(),ActiveAudioZone::Local){return Ok(())}
                    let duration=e.playback_info()?.duration;
                    let lease=rt.app().playback().suppress_song_for_movie()?;
                    // Stop the companion even on a native error before restoring the main output.
                    struct Route<'a>(&'a Engine,twilight_core::playback::MovieSongLease);
                    impl Drop for Route<'_>{fn drop(&mut self){let _=&self.1;let _=self.0.set_volume(0.);let _=self.0.stop();}}
                    let _route=Route(&e,lease);
                    let audit=std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE").is_some().then(||twilight_core::tae::VisualizationTap::new(e.clone()));
                    let _meter=audit.as_ref().and_then(|tap|tap.acquire().ok());
                    let mut prev:Option<Plan>=None;let mut running=false;let mut last_sync=std::time::Instant::now();
                    loop{
                        if *stop.borrow(){break}
                        let p=*plans.borrow_and_update();
                        let info=e.playback_info()?;
                        let (target,past_end)=MvSyncController::compute_target_time(p.clock.now(),0.,Some(duration));
                        let jump=prev.is_none_or(|o|(o.clock.at_position(p.clock.at)-p.clock.position).abs()>0.12 || (!p.clock.playing&&(o.clock.position-p.clock.position).abs()>0.001));
                        if jump||(last_sync.elapsed()>=Duration::from_millis(600)&&(info.position-target).abs()>1.35){
                            e.seek(target)?;last_sync=std::time::Instant::now();
                        }
                        let play=p.clock.playing&&!past_end;
                        if prev.is_none_or(|o|(o.volume-p.volume).abs()>0.0001){e.set_volume(p.volume)?;}
                        let drift=target-info.position;
                        let base=MvSyncController::clamp_rate(p.clock.rate);
                        let rate=if play&&!jump && drift.abs()>0.12{(base+drift*0.12).clamp(base*0.96,base*1.04)}else{base};
                        if (info.playback_rate-rate).abs()>0.002{e.set_playback_rate(rate)?;}
                        if play!=running{e.set_paused(!play)?;running=play;}
                        let actual=e.playback_info()?;
                        *state.lock().unwrap_or_else(|e|e.into_inner())=Status{audible_route:true,position:actual.position,gain:actual.volume,state:format!("{:?}",actual.state),peak:audit.as_ref().and_then(|tap|tap.capture(&twilight_core::tae::VisualizationOptions{spectrogram_frames:0,oscilloscope_points:0,..Default::default()}).ok()).map(|f|f.peak_db),error:false};
                        prev=Some(p);
                        let keep=handle.block_on(async{tokio::select!{biased;_=stop.wait_for(|v|*v)=>false,r=plans.changed()=>r.is_ok(),_=tokio::time::sleep(Duration::from_millis(200)),if running=>true}});
                        if !keep{break}
                    }
                    Ok(())
                }).await??;Ok::<_,anyhow::Error>(())
            }.await;
            if let Err(e) = result
                && !*cancel.borrow()
            {
                tracing::warn!(error=%e,"MV soundtrack unavailable");
                state.lock().unwrap_or_else(|e| e.into_inner()).error = true;
            }
        });
        Self {
            stop,
            plan,
            status,
            _task: task,
        }
    }
    pub fn update(&self, clock: Clock, volume: f64) {
        self.plan.send_if_modified(|v| {
            if v.clock.playing != clock.playing
                || (v.clock.rate - clock.rate).abs() > 0.001
                || (v.clock.at_position(clock.at) - clock.position).abs()
                    > if clock.playing { 0.065 } else { 0.001 }
                || (v.volume - volume).abs() > 0.0001
            {
                *v = Plan { clock, volume };
                true
            } else {
                false
            }
        });
    }
    pub fn status(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}
