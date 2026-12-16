mod audio;
pub mod chrome;
mod prefs;
mod worker;
use gpui::{AppContext, Task};
use prefs::Prefs;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::Instant,
};
use twilight_core::{
    PlaybackCoordinatorState, PlaybackTransportState, TwilightRuntime,
    twilight_db::queue::QueueEntryView, twilight_plugins::mv_media::ProviderMovie,
};
use twilight_gpu_fx::{MvDisplayMode, MvVideoSurface};
use twilight_pages::playing_music::{MovieControls, PlayingMusicAction};
use worker::{Clock, Worker};

type LookupTask = (
    Task<Result<(), tokio::task::JoinError>>,
    Receiver<Result<Option<ProviderMovie>, String>>,
);
#[derive(Default)]
pub struct Owner {
    prefs: Prefs,
    sound: Option<audio::Audio>,
    wanted: bool,
    notice: Option<String>,
    pending: Option<(String, Instant)>,
    path: Option<PathBuf>,
    key: Option<(String, String, String)>,
    track_id: String,
    track_source: String,
    lookup: Option<LookupTask>,
    movie: Option<ProviderMovie>,
    worker: Option<Worker>,
    retry: u8,
    frames: u64,
    pts: Option<f64>,
    last_failure: Option<String>,
}
pub struct Frame {
    pub controls: MovieControls,
    pub advancing: bool,
    pub wanted: bool,
    pub notice: Option<String>,
    pub mode: MvDisplayMode,
    pub surface: Option<Arc<MvVideoSurface>>,
}
impl Owner {
    pub fn has_surface_work(&self) -> bool {
        self.key.is_some()
    }
    pub fn request_cinema(&mut self, id: &str) {
        self.pending = Some((id.to_owned(), Instant::now()));
        if self.track_id == id && self.movie.is_none() {
            self.key = None;
        }
    }
    pub fn close(&mut self) {
        self.pending = None;
        self.reset_surface();
    }
    fn reset_surface(&mut self) {
        self.wanted = false;
        self.sound.take();
        self.lookup.take();
        self.worker.take();
        self.key = None;
        self.movie = None;
        self.retry = 0;
        self.pts = None;
        self.frames = 0;
        self.last_failure = None;
        self.track_id.clear();
        self.track_source.clear();
    }
    fn bind_profile(&mut self, rt: &TwilightRuntime) {
        let path = rt.app().paths().data_dir.join("playing-mv.json");
        if self.path.as_ref() == Some(&path) {
            return;
        }
        self.reset_surface();
        self.prefs = Prefs::load(&path).unwrap_or_else(|e| {
            tracing::warn!(error=%e,"cannot load playing-page movie settings");
            Prefs::default()
        });
        self.path = Some(path);
    }
    pub fn toggle_audio(&mut self, rt: &TwilightRuntime) -> anyhow::Result<()> {
        if self.wanted {
            self.wanted = false;
            self.sound.take();
            return Ok(());
        }
        if self.movie.is_none() {
            return Ok(());
        }
        if let Some(reason) = Self::blocked(rt) {
            anyhow::bail!("{reason}")
        }
        if !self.prefs.enabled {
            self.action(&PlayingMusicAction::ToggleMovieEnabled)?;
        }
        self.wanted = true;
        Ok(())
    }
    fn blocked(rt: &TwilightRuntime) -> Option<&'static str> {
        if !matches!(
            rt.zones().active_zone(),
            twilight_core::ActiveAudioZone::Local
        ) {
            Some("当前正在远程投屏，暂不支持切换 MV 原声")
        } else if rt
            .app()
            .playback()
            .native()
            .is_some_and(|s| s.router.committed_config().exclusive)
        {
            Some("独占音频模式下声卡由原生引擎独占，请先关闭独占模式再开启 MV 原声")
        } else {
            None
        }
    }
    pub fn action(&mut self, action: &PlayingMusicAction) -> anyhow::Result<()> {
        let mut next = self.prefs.clone();
        match action {
            PlayingMusicAction::SetMvMode(MvDisplayMode::Cinema) if self.movie.is_none() => {
                self.request_cinema(&self.track_id.clone());
                return Ok(());
            }
            PlayingMusicAction::SetMvMode(mode) => {
                next.display_mode = *mode;
                if *mode == MvDisplayMode::Cinema {
                    next.enabled = true
                }
            }
            PlayingMusicAction::ToggleMovieEnabled => {
                next.enabled = !next.enabled;
                if !next.enabled {
                    next.display_mode = MvDisplayMode::Ambient;
                }
            }
            PlayingMusicAction::CycleMovieSource => {
                next.source = if next.source == "ncm" { "bili" } else { "ncm" }.into();
            }
            PlayingMusicAction::CycleMovieQuality => next.cycle_quality(),
            PlayingMusicAction::AdjustMovieOffset(delta) => {
                next.set_offset(&self.track_id, next.offset(&self.track_id) + delta)
            }
            PlayingMusicAction::ResetMovieOffset => next.set_offset(&self.track_id, 0.),
            _ => return Ok(()),
        }
        next.save(
            self.path
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("播放页尚未就绪"))?,
        )?;
        if self.prefs.enabled && !next.enabled {
            self.close();
        } else if !self.prefs.enabled && next.enabled && self.movie.is_none() {
            // Bind again even when the switch was clicked on the current track.
            self.key = None;
        }
        self.prefs = next;
        Ok(())
    }
    fn start_query<C: AppContext>(
        &mut self,
        rt: Arc<TwilightRuntime>,
        entry: QueueEntryView,
        force: bool,
        source: String,
        cx: &C,
    ) {
        self.sound.take();
        self.worker.take();
        self.lookup.take();
        self.movie = None;
        self.pts = None;
        self.frames = 0;
        let quality = self.prefs.quality.clone();
        let (send, result) = mpsc::channel();
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let _ = send.send(rt.playing_movie(entry, &quality, &source, force).await);
        });
        self.lookup = Some((task, result));
    }
    pub fn sync<C: AppContext>(
        &mut self,
        rt: &Arc<TwilightRuntime>,
        state: &PlaybackCoordinatorState,
        active: bool,
        dark_text: bool,
        cx: &C,
    ) -> Frame {
        let entry = active
            .then_some(())
            .and_then(|_| state.window.as_ref()?.current.as_ref());
        if let Some(entry) = entry {
            self.bind_profile(rt);
            if self
                .pending
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed().as_secs() >= 15)
            {
                self.pending = None;
                if !self.prefs.enabled {
                    self.lookup.take();
                }
            }
            let cinema_requested = self.pending.as_ref().is_some_and(|(id, _)| id == &entry.track_id);
            let changed = self.key.as_ref().is_none_or(|(id, src, q)| {
                id != &entry.entry_id || src != &self.prefs.source || q != &self.prefs.quality
            });
            if changed {
                let wanted = self.wanted;
                self.reset_surface();
                self.wanted = wanted;
                self.track_id = entry.track_id.clone();
                self.track_source = entry
                    .track
                    .as_ref()
                    .map(|t| t.source.clone())
                    .or_else(|| {
                        entry
                            .snapshot_json
                            .as_deref()
                            .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
                            .and_then(|v| v["source"].as_str().map(str::to_owned))
                    })
                    .unwrap_or_default();
                self.key = Some((
                    entry.entry_id.clone(),
                    self.prefs.source.clone(),
                    self.prefs.quality.clone(),
                ));
                if (self.prefs.enabled || cinema_requested)
                    && !matches!(self.track_source.as_str(), "radio" | "podcast")
                {
                    self.start_query(
                        rt.clone(),
                        entry.clone(),
                        false,
                        self.prefs.source.clone(),
                        cx,
                    )
                }
            }
            if let Some(result) = self
                .lookup
                .as_ref()
                .and_then(|(_, rx)| match rx.try_recv() {
                    Ok(v) => Some(v),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => Some(Err("MV 查询已结束".into())),
                })
            {
                self.lookup.take();
                match result {
                    Ok(found) => {
                        self.movie = found;
                        self.last_failure = None
                    }
                    Err(s) => self.last_failure = Some(s),
                }
            }
            if self.lookup.is_none() && cinema_requested {
                self.pending = None;
                if self.movie.is_some() {
                    if let Err(e) =
                        self.action(&PlayingMusicAction::SetMvMode(MvDisplayMode::Cinema))
                    {
                        self.notice = Some(e.to_string());
                    }
                } else {
                    let _ = self.action(&PlayingMusicAction::SetMvMode(MvDisplayMode::Ambient));
                    self.notice = Some("当前歌曲暂无可用 MV".into());
                }
            }
            let clock = Clock {
                at: Instant::now(),
                position: state.clock.position + self.prefs.offset(&self.track_id),
                rate: state.clock.rate,
                playing: state.clock.state == PlaybackTransportState::Playing,
            };
            if self.prefs.enabled
                && let Some(movie) = &self.movie
            {
                let worker = self
                    .worker
                    .get_or_insert_with(|| Worker::start(movie.video.clone(), clock, cx));
                worker.update(clock);
                worker
                    .surface
                    .set_presentation(self.prefs.display_mode, dark_text);
                let status = worker.status();
                self.pts = status.picture;
                self.frames = status.frames;
                if let Some(error) = status.failure {
                    let fallback = movie.provider_id == "bili" && self.track_source != "bili";
                    self.last_failure = Some(error);
                    self.worker.take();
                    self.movie = None;
                    self.pts = None;
                    self.frames = 0;
                    if self.retry == 0 || self.retry == 1 && fallback {
                        self.retry += 1;
                        let src = if self.retry == 2 {
                            "ncm".into()
                        } else {
                            self.prefs.source.clone()
                        };
                        self.start_query(rt.clone(), entry.clone(), true, src, cx);
                    }
                }
            } else {
                self.worker.take();
                self.pts = None;
                self.frames = 0
            }
            if self.wanted
                && let Some(reason) = Self::blocked(rt)
            {
                self.wanted = false;
                self.notice = Some(reason.into());
            }
            if self.wanted
                && self.pts.is_some()
                && let Some(movie) = &self.movie
            {
                let gain = (state.volume * state.sleep_fade_gain).clamp(0., 1.);
                let sound = self.sound.get_or_insert_with(|| {
                    audio::Audio::new(
                        rt.clone(),
                        entry.entry_id.clone(),
                        movie.audio.as_ref().unwrap_or(&movie.video).clone(),
                        clock,
                        gain,
                        cx,
                    )
                });
                sound.update(clock, gain);
                if sound.status().error {
                    self.wanted = false;
                    self.sound.take();
                    self.notice = Some("无法播放 MV 原声，已切回歌曲音源".into());
                }
            } else {
                self.sound.take();
            }
        } else if self.key.is_some() {
            self.close()
        }
        let quality = self
            .movie
            .as_ref()
            .and_then(|m| {
                let height = m.height.unwrap_or(0);
                [
                    (2000, "4K", "4K"),
                    (1080, "1080p", "1080P"),
                    (720, "720p", "720P"),
                    (480, "480p", "480P"),
                ]
                .into_iter()
                .find(|(h, q, _)| height >= *h || m.quality.as_deref() == Some(*q))
                .map(|(_, _, label)| label)
            })
            .unwrap_or("");
        Frame {
            advancing: self.worker.as_ref().is_some_and(|w| w.status().advancing),
            wanted: self.wanted,
            notice: self.notice.take(),
            controls: MovieControls {
                available: self.movie.is_some(),
                enabled: self.prefs.enabled,
                active_track: self.key.is_some()
                    && !matches!(self.track_source.as_str(), "radio" | "podcast"),
                preferred_source: self.prefs.source.clone(),
                provider_id: self
                    .movie
                    .as_ref()
                    .map(|m| m.provider_id.clone())
                    .unwrap_or_default(),
                preferred_quality: self.prefs.quality.clone(),
                quality_badge: quality.into(),
                offset: self.prefs.offset(&self.track_id),
            },
            mode: self.prefs.display_mode,
            surface: self
                .worker
                .as_ref()
                .filter(|_| self.pts.is_some())
                .map(|w| w.surface.clone()),
        }
    }
    pub fn audit(&self) -> serde_json::Value {
        let sound = self.sound.as_ref().map(|s| s.status());
        serde_json::json!({"sound":sound.map(|s|serde_json::json!({"routed":s.audible_route,"peak":s.peak,"position":s.position,"volume":s.gain,"state":s.state,"failed":s.error})),"wantsAudio":self.wanted,"track":self.track_id,"occurrence":self.key.as_ref().map(|k|&k.0),"loading":self.lookup.is_some(),"ready":self.pts.is_some(),"frames":self.frames,"pts":self.pts,"mode":self.prefs.display_mode,"provider":self.movie.as_ref().map(|m|&m.provider_id),"quality":self.movie.as_ref().and_then(|m|m.quality.as_deref()),"offset":self.prefs.offset(&self.track_id),"enabled":self.prefs.enabled,"source":self.prefs.source,"retry":self.retry,"failure":self.last_failure})
    }
}
