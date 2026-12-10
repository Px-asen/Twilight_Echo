//! One decoder per visible movie. The HiFi clock drives picture selection; a bounded
//! lookahead waits on either the next picture deadline or a real transport change.
use gpui::{AppContext, Task};
use std::{
    io,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{runtime::Handle, sync::watch};
use twilight_core::twilight_plugins::mv_media::{GrantedMedia, MediaReader};
use twilight_gpu_fx::{MvDisplayMode, MvFrameCursor, MvReadAt, MvVideoDecoder, MvVideoSurface};

#[derive(Clone, Copy)]
pub(super) struct Clock {
    pub at: Instant,
    pub position: f64,
    pub rate: f64,
    pub playing: bool,
}
impl Clock {
    pub(super) fn now(self) -> f64 {
        self.at_position(Instant::now())
    }
    pub(super) fn at_position(self, when: Instant) -> f64 {
        self.position
            + if self.playing {
                when.saturating_duration_since(self.at).as_secs_f64() * self.rate
            } else {
                0.
            }
    }
}
struct Bytes {
    reader: MediaReader,
    runtime: Handle,
    stop: watch::Receiver<bool>,
}
impl MvReadAt for Bytes {
    fn byte_len(&self) -> u64 {
        self.reader.byte_len()
    }
    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<usize> {
        let mut stop = self.stop.clone();
        self.runtime.block_on(async{
            tokio::select!{biased; _=stop.wait_for(|v|*v)=>Err(io::Error::new(io::ErrorKind::Interrupted,"movie closed")), r=self.reader.read_at(offset,out)=>r}
        })
    }
}
#[derive(Clone, Default)]
pub(super) struct Status {
    pub picture: Option<f64>,
    pub frames: u64,
    pub advancing: bool,
    pub failure: Option<String>,
}
pub(super) struct Worker {
    pub surface: Arc<MvVideoSurface>,
    status: Arc<Mutex<Status>>,
    stop: watch::Sender<bool>,
    clock: watch::Sender<Clock>,
    _task: Task<Result<(), tokio::task::JoinError>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.send_replace(true);
    }
}
impl Worker {
    pub fn start<C: AppContext>(media: GrantedMedia, initial: Clock, cx: &C) -> Self {
        let (stop, rx) = watch::channel(false);
        let (clock, mut ticks) = watch::channel(initial);
        let status = Arc::new(Mutex::new(Status::default()));
        let state = status.clone();
        let surface = Arc::new(MvVideoSurface::new(MvDisplayMode::Ambient));
        let target = surface.clone();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let mut cancel = rx.clone();
            let result=async{
                let reader=tokio::select!{biased;_=cancel.wait_for(|v|*v)=>return Ok(()),r=media.open()=>r?};
                let rt=Handle::current();
                let result=state.clone();
                tokio::task::spawn_blocking(move||->anyhow::Result<()>{
                    if *rx.borrow(){return Ok(())}
                    let mut decoder=MvFrameCursor::new(MvVideoDecoder::open_stream(Arc::new(Bytes{reader,runtime:rt.clone(),stop:rx.clone()}),None)?);
                    let mut stop=rx;
                    let mut last=None;
                    loop{
                        if *stop.borrow(){break}
                        let clock=*ticks.borrow_and_update();let time=clock.now();
                        if let Some(f)=decoder.frame_at(time)? && last!=Some(f.pts_seconds){
                            target.set_picture(Some(f.pixels.clone()));last=Some(f.pts_seconds);
                            let mut s=result.lock().unwrap_or_else(|e|e.into_inner());
                            s.picture=last;s.frames+=1;
                        }
                        let deadline=decoder.next_picture_time().filter(|_|clock.playing && clock.rate>0.)
                            .filter(|_|decoder.duration_seconds()<=0. || time<decoder.duration_seconds()-0.08)
                            .map(|p|Duration::from_secs_f64(((p-clock.now())/clock.rate).clamp(0.001,86400.)));
                        result.lock().unwrap_or_else(|e|e.into_inner()).advancing=deadline.is_some();
                        let keep=rt.block_on(async{
                            tokio::select!{biased;_=stop.wait_for(|s|*s)=>false, r=ticks.changed()=>r.is_ok(),_=async{match deadline{Some(d)=>tokio::time::sleep(d).await,None=>std::future::pending().await}}=>true}
                        });
                        if !keep{break}
                    }
                    Ok(())
                }).await??;
                Ok::<_,anyhow::Error>(())
            }.await;
            if let Err(e) = result
                && !*cancel.borrow()
            {
                tracing::warn!(error=%e,"MV decoder stopped");
                state.lock().unwrap_or_else(|e| e.into_inner()).failure =
                    Some("MV 视频读取失败".into());
            }
        });
        Self {
            surface,
            status,
            stop,
            clock,
            _task: task,
        }
    }
    pub fn update(&self, clock: Clock) {
        self.clock.send_if_modified(|old| {
            // Audio snapshots at 20 Hz do not restart the film's 24/30/60 Hz schedule.
            if old.playing != clock.playing
                || (old.rate - clock.rate).abs() > 0.0001
                || (old.now() - clock.position).abs() > if clock.playing { 0.065 } else { 0.001 }
            {
                *old = clock;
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
