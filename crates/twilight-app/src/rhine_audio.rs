//! Rhine's ambience and interface sounds have an independent PCM route. The song
//! engine, queue, output settings, DSP and volume are never borrowed or changed.
#[path = "rhine_audio/mixer.rs"]
mod mixer;

use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use twilight_core::tae::{
    AudioProcessingSettings, BridgeReceiver, Engine, OutputBackend, OutputConfig,
};
use twilight_pages::rhine::{RhinePreferences, RhineSoundCue};

const STEP: Duration = Duration::from_millis(24);
const RATE: usize = 48_000;
type Waiters = Arc<Mutex<Vec<oneshot::Sender<()>>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputMode {
    Shared,
    Probe,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub unlocked: bool,
    pub stopped: bool,
    pub bgm_playing: bool,
    pub bgm_gain: f32,
    pub bgm_position: f64,
    pub voices: usize,
    pub sample_rate: usize,
    pub rendered_frames: u64,
    pub receiver_created: bool,
    pub bgm_error: Option<String>,
    pub sound_error: Option<String>,
}

#[derive(Clone, PartialEq)]
struct Plan {
    sound: bool,
    sound_volume: f32,
    bgm: bool,
    bgm_volume: f32,
    transport: String,
    visible: bool,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            sound: false,
            sound_volume: 0.,
            bgm: false,
            bgm_volume: 0.,
            transport: "idle".into(),
            visible: false,
        }
    }
}
enum Command {
    Update(Plan),
    Unlock,
    Sound(RhineSoundCue, f32, f32),
    BeforePlay,
    PlayFailed,
    Stop,
}

pub struct Audio {
    sender: mpsc::Sender<Command>,
    stop: Arc<AtomicBool>,
    waiters: Waiters,
    status: Arc<Mutex<Status>>,
    pcm: Arc<Mutex<Vec<f32>>>,
}
impl Audio {
    pub fn new(package_root: PathBuf, output: OutputMode) -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let waiters = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(Mutex::new(Status {
            sample_rate: RATE,
            ..Default::default()
        }));
        let pcm = Arc::new(Mutex::new(Vec::new()));
        let worker = Worker::new(
            package_root,
            output,
            stop.clone(),
            waiters.clone(),
            status.clone(),
            pcm.clone(),
        );
        // A dropped JoinHandle detaches. Drop signals cancellation; native stop/destruction
        // remains on this worker, never on GPUI's UI thread.
        std::thread::Builder::new()
            .name("rhine-audio".into())
            .spawn(move || worker.run(receiver))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            sender,
            stop,
            waiters,
            status,
            pcm,
        })
    }
    pub fn update(&self, prefs: &RhinePreferences, transport: &str, visible: bool) {
        let _ = self.sender.send(Command::Update(Plan {
            sound: prefs.sound,
            sound_volume: unit(prefs.sound_volume),
            bgm: prefs.bgm,
            bgm_volume: unit(prefs.bgm_volume),
            transport: transport.into(),
            visible,
        }));
    }
    pub fn unlock(&self) {
        let _ = self.sender.send(Command::Unlock);
    }
    pub fn ui_sound(&self, cue: RhineSoundCue, pan: f32, gain: f32) {
        let _ = self.sender.send(Command::Sound(cue, pan, gain));
    }
    pub fn before_play(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let (tx, rx) = oneshot::channel();
        self.waiters.lock().unwrap().push(tx);
        if self.sender.send(Command::BeforePlay).is_err() {
            finish(&self.waiters);
        }
        async move {
            let _ = rx.await;
        }
    }
    /// A failed play command may leave the host in idle without a loading snapshot.
    pub fn play_failed(&self) {
        let _ = self.sender.send(Command::PlayFailed);
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
    pub fn probe_pcm(&self) -> Vec<f32> {
        std::mem::take(&mut *self.pcm.lock().unwrap())
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        finish(&self.waiters);
        let _ = self.sender.send(Command::Stop);
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        self.stop();
    }
}
fn finish(waiters: &Waiters) {
    for sender in waiters.lock().unwrap().drain(..) {
        let _ = sender.send(());
    }
}
fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0., 1.)
    } else {
        0.
    }
}

#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}
impl Fade {
    fn value(self, now: Instant) -> f32 {
        let t =
            now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32();
        self.from + (self.to - self.from) * t.clamp(0., 1.)
    }
    fn done(self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.duration
    }
}
struct Worker {
    source: PathBuf,
    output: OutputMode,
    stop: Arc<AtomicBool>,
    waiters: Waiters,
    status: Arc<Mutex<Status>>,
    pcm: Arc<Mutex<Vec<f32>>>,
    plan: Plan,
    unlocked: bool,
    suppressed: bool,
    play_waiting: bool,
    fade: Option<Fade>,
    target: f32,
    gain: f32,
    engine: Option<Engine>,
    receiver: Option<BridgeReceiver>,
    loaded: bool,
    bgm_playing: bool,
    bgm_failed: bool,
    sound_failed: bool,
    rate: usize,
    mixer: mixer::Mixer,
    rendered: u64,
    receiver_written: u64,
    drain_until: Option<u64>,
}
impl Worker {
    fn new(
        root: PathBuf,
        output: OutputMode,
        stop: Arc<AtomicBool>,
        waiters: Waiters,
        status: Arc<Mutex<Status>>,
        pcm: Arc<Mutex<Vec<f32>>>,
    ) -> Self {
        Self {
            source: root.join("dist/audio/atmosphere.ogg"),
            output,
            stop,
            waiters,
            status,
            pcm,
            plan: Plan::default(),
            unlocked: false,
            suppressed: false,
            play_waiting: false,
            fade: None,
            target: 0.,
            gain: 0.,
            engine: None,
            receiver: None,
            loaded: false,
            bgm_playing: false,
            bgm_failed: false,
            sound_failed: false,
            rate: RATE,
            mixer: mixer::Mixer::default(),
            rendered: 0,
            receiver_written: 0,
            drain_until: None,
        }
    }
    fn run(mut self, commands: mpsc::Receiver<Command>) {
        let mut next = Instant::now();
        while !self.stop.load(Ordering::Acquire) {
            let active = self.bgm_playing
                || self.fade.is_some()
                || self.mixer.active()
                || self.receiver.is_some();
            let delay = if active {
                next.saturating_duration_since(Instant::now())
            } else {
                Duration::from_secs(60)
            };
            match commands.recv_timeout(delay) {
                Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(command) => {
                    self.command(command);
                    while let Ok(command) = commands.try_recv() {
                        self.command(command);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if self.stop.load(Ordering::Acquire) {
                break;
            }
            self.reconcile();
            if Instant::now() >= next {
                self.render();
                next += STEP;
                if next < Instant::now() {
                    next = Instant::now();
                }
            }
            self.publish();
        }
        self.silence();
        finish(&self.waiters);
        if let Some(engine) = self.engine.take() {
            let _ = engine.stop();
        }
        let mut status = self.status.lock().unwrap();
        status.stopped = true;
        status.bgm_playing = false;
        status.bgm_gain = 0.;
        status.voices = 0;
    }
    fn command(&mut self, command: Command) {
        match command {
            Command::Update(plan) => {
                if plan.sound != self.plan.sound
                    || plan.bgm != self.plan.bgm
                    || plan.bgm_volume != self.plan.bgm_volume
                {
                    self.bgm_failed = false;
                    self.sound_failed = false;
                }
                if plan.transport != "idle" && plan.transport != "error" {
                    self.suppressed = false;
                }
                if plan.sound != self.plan.sound || plan.sound_volume != self.plan.sound_volume {
                    self.mixer.configure(plan.sound, plan.sound_volume);
                }
                self.plan = plan;
                if !self.plan.visible {
                    self.silence();
                    self.suppressed = false;
                    self.play_waiting = false;
                    finish(&self.waiters);
                }
            }
            Command::Unlock => {
                self.unlocked = true;
                self.bgm_failed = false;
                self.sound_failed = false;
            }
            Command::Sound(cue, pan, gain) => {
                if self.plan.visible && self.unlocked && self.plan.sound {
                    self.mixer.play(cue, pan, gain, Instant::now());
                }
            }
            Command::BeforePlay => {
                self.suppressed = true;
                self.play_waiting = true;
            }
            Command::PlayFailed => {
                self.suppressed = false;
            }
            Command::Stop => {
                self.stop.store(true, Ordering::Release);
            }
        }
    }
    fn ensure_engine(&mut self) -> Result<&Engine, String> {
        if self.engine.is_none() {
            let engine = Engine::new().map_err(|e| e.to_string())?;
            engine
                .set_output_backend(&OutputBackend::from_wire("bridge-pcm"))
                .map_err(|e| e.to_string())?;
            engine
                .set_output_device(&format!("{}/2", self.rate))
                .map_err(|e| e.to_string())?;
            engine
                .set_output_config(&OutputConfig {
                    output: OutputBackend::from_wire("bridge-pcm"),
                    device_id: format!("{}/2", self.rate),
                    exclusive: false,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            engine.set_volume(1.).map_err(|e| e.to_string())?;
            engine
                .set_dsp_config(&AudioProcessingSettings {
                    dsp_enabled: false,
                    fft_enabled: false,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            if engine
                .playback_info()
                .map_err(|e| e.to_string())?
                .output_info
                .actual_backend
                != "bridge-pcm"
            {
                return Err("氛围音乐没有取得独立PCM解码输出".into());
            }
            self.engine = Some(engine);
        }
        Ok(self.engine.as_ref().unwrap())
    }
    fn ensure_output(&mut self) -> Result<(), String> {
        if self.output == OutputMode::Probe || self.receiver.is_some() {
            return Ok(());
        }
        let devices = self
            .ensure_engine()?
            .enumerate_devices()
            .map_err(|e| e.to_string())?;
        let (backend, device) = match twilight_core::tae::OutputBackend::desktop_default() {
            twilight_core::tae::OutputBackend::Alsa => ("alsa", "auto"),
            twilight_core::tae::OutputBackend::Coreaudio => ("coreaudio", "auto"),
            _ => ("wasapi-shared", devices.iter().find(|d| {
                matches!(d.backend.as_str(), "wasapi" | "wasapi-shared") && d.is_default
                    && !twilight_core::tae::is_default_device_alias(&d.id)
            }).ok_or("系统默认共享音频设备不可用")?.id.as_str()),
        };
        let receiver = BridgeReceiver::open_pcm(backend, device, RATE as i32, 2)
            .map_err(|e| e.to_string())?;
        let facts: serde_json::Value =
            serde_json::from_str(&receiver.info_json().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if facts["exclusive"] == true || facts["channels"] != 2 {
            return Err("界面音频未取得共享立体声输出".into());
        }
        self.rate = facts["sampleRate"]
            .as_u64()
            .filter(|v| (44100..=192000).contains(v))
            .ok_or("界面音频采样率不可用")? as usize;
        self.engine
            .as_ref()
            .unwrap()
            .set_output_device(&format!("{}/2", self.rate))
            .map_err(|e| e.to_string())?;
        self.engine
            .as_ref()
            .unwrap()
            .set_output_config(&OutputConfig {
                output: OutputBackend::from_wire("bridge-pcm"),
                device_id: format!("{}/2", self.rate),
                exclusive: false,
                ..Default::default()
            })
            .map_err(|e| e.to_string())?;
        self.receiver = Some(receiver);
        self.receiver_written = 0;
        self.drain_until = None;
        self.status.lock().unwrap().receiver_created = true;
        Ok(())
    }
    fn start_bgm(&mut self) -> Result<(), String> {
        self.ensure_output()?;
        let source = self.source.to_string_lossy().into_owned();
        let loaded = self.loaded;
        let engine = self.ensure_engine()?;
        if loaded {
            if engine
                .playback_info()
                .map_err(|e| e.to_string())?
                .output_info
                .actual_backend
                != "bridge-pcm"
            {
                return Err("氛围音乐没有取得独立PCM解码输出".into());
            }
            engine.set_paused(false).map_err(|e| e.to_string())?;
        } else {
            engine.load(&source, 0.).map_err(|e| e.to_string())?;
            let info = engine.playback_info().map_err(|e| e.to_string())?;
            if info.output_info.actual_backend != "bridge-pcm" {
                return Err("氛围音乐没有取得独立PCM解码输出".into());
            }
            let duration = info.duration;
            if duration <= 0. {
                return Err("氛围音乐加载失败".into());
            }
            engine
                .set_loop_range(0., duration)
                .map_err(|e| e.to_string())?;
            engine.set_paused(false).map_err(|e| e.to_string())?;
            self.loaded = true;
        }
        self.bgm_playing = true;
        self.status.lock().unwrap().bgm_error = None;
        Ok(())
    }
    fn reconcile(&mut self) {
        let now = Instant::now();
        if let Some(fade) = self.fade {
            self.gain = fade.value(now);
            if fade.done(now) {
                self.fade = None;
            }
        }
        let desired = if self.plan.visible
            && self.unlocked
            && self.plan.bgm
            && !self.suppressed
            && matches!(self.plan.transport.as_str(), "idle" | "error")
        {
            self.plan.bgm_volume
        } else {
            0.
        };
        if desired > 0. && !self.bgm_playing && !self.bgm_failed {
            if let Err(e) = self.start_bgm() {
                self.bgm_failed = true;
                self.status.lock().unwrap().bgm_error = Some(format!("氛围音乐加载失败：{e}"));
            }
        }
        let desired = if self.bgm_failed { 0. } else { desired };
        if desired != self.target {
            self.target = desired;
            if !self.bgm_playing || (self.gain - desired).abs() < 0.001 {
                self.gain = desired;
                self.fade = None;
            } else {
                self.fade = Some(Fade {
                    from: self.gain,
                    to: desired,
                    start: Instant::now(),
                    duration: Duration::from_millis(if desired > 0. { 650 } else { 220 }),
                });
            }
        }
        if self.target == 0. && self.fade.is_none() {
            if self.bgm_playing {
                if let Some(e) = &self.engine {
                    let _ = e.pause();
                }
                self.bgm_playing = false;
                self.drain_until = Some(self.receiver_written);
            }
            let drained = self.receiver.as_ref().is_none_or(|r| {
                serde_json::from_str::<serde_json::Value>(&r.info_json().unwrap_or_default())
                    .ok()
                    .is_none_or(|v| {
                        v["consumedFrames"].as_u64().unwrap_or(0) >= self.drain_until.unwrap_or(0)
                    })
            });
            if drained && self.play_waiting {
                self.drain_until = None;
                {
                    let mut status = self.status.lock().unwrap();
                    status.bgm_playing = false;
                    status.bgm_gain = 0.;
                }
                finish(&self.waiters);
                self.play_waiting = false;
            }
        }
    }
    fn render(&mut self) {
        if !self.plan.visible || !self.unlocked {
            return;
        }
        if !self.bgm_playing && !self.mixer.active() {
            if self.receiver.as_ref().is_some_and(|r| {
                serde_json::from_str::<serde_json::Value>(&r.info_json().unwrap_or_default())
                    .ok()
                    .is_none_or(|v| v["bufferedFrames"].as_u64().unwrap_or(0) == 0)
            }) {
                self.receiver = None;
            }
            return;
        }
        if self.sound_failed {
            return;
        }
        if let Err(e) = self.ensure_output() {
            self.sound_failed = true;
            self.mixer.stop();
            self.status.lock().unwrap().sound_error = Some(format!("界面音频不可用：{e}"));
            return;
        }
        let frames = (self.rate as f64 * STEP.as_secs_f64()).round() as usize;
        let mut mixed = vec![0.; frames * 2];
        if self.bgm_playing {
            let mut offset = 0;
            while offset < frames {
                let count = (frames - offset).min(2048);
                match self
                    .engine
                    .as_ref()
                    .unwrap()
                    .pull_bridge_pcm_timeline(count, 2, 16384)
                {
                    Ok(Some(pcm))
                        if pcm.pcm_info.channels == 2
                            && pcm.pcm_info.sample_rate as usize == self.rate =>
                    {
                        for (to, from) in mixed[offset * 2..(offset + count) * 2]
                            .iter_mut()
                            .zip(pcm.pcm_samples)
                        {
                            *to = from * self.gain;
                        }
                    }
                    Ok(None) => {}
                    Ok(Some(_)) => {
                        self.fail_bgm("氛围音乐PCM格式发生变化".into());
                        break;
                    }
                    Err(e) => {
                        self.fail_bgm(e.to_string());
                        break;
                    }
                }
                offset += count;
            }
        }
        self.mixer.render(&mut mixed, self.rate);
        if self.output == OutputMode::Probe {
            let mut captured = self.pcm.lock().unwrap();
            if captured.len() + mixed.len() > RATE * 2 * 20 {
                let remove = (captured.len() + mixed.len() - RATE * 2 * 20).min(captured.len());
                captured.drain(..remove);
            }
            captured.extend_from_slice(&mixed);
        } else if let Some(receiver) = &self.receiver {
            let result = mixed
                .chunks(2048 * 2)
                .try_for_each(|part| receiver.write_pcm(part, part.len() / 2));
            if let Err(e) = result {
                self.status.lock().unwrap().sound_error = Some(e.to_string());
                self.sound_failed = true;
                self.silence();
                finish(&self.waiters);
                return;
            }
            self.receiver_written += frames as u64;
        }
        self.rendered += frames as u64;
    }
    fn fail_bgm(&mut self, error: String) {
        self.bgm_failed = true;
        self.bgm_playing = false;
        self.gain = 0.;
        self.target = 0.;
        self.fade = None;
        if let Some(e) = &self.engine {
            let _ = e.pause();
        }
        self.status.lock().unwrap().bgm_error = Some(format!("氛围音乐加载失败：{error}"));
        if self.receiver.is_none() && self.play_waiting {
            self.play_waiting = false;
            finish(&self.waiters);
        }
    }
    fn silence(&mut self) {
        self.receiver = None;
        self.mixer.clear();
        self.gain = 0.;
        self.target = 0.;
        self.fade = None;
        self.bgm_playing = false;
        if let Some(e) = &self.engine {
            let _ = e.pause();
        }
    }
    fn publish(&self) {
        let position = if self.loaded {
            self.engine
                .as_ref()
                .and_then(|e| e.playback_info().ok())
                .map(|p| p.position)
        } else {
            None
        };
        let mut status = self.status.lock().unwrap();
        status.unlocked = self.unlocked;
        status.bgm_gain = self.gain;
        status.bgm_playing = self.bgm_playing;
        status.voices = self.mixer.voices();
        status.sample_rate = self.rate;
        status.rendered_frames = self.rendered;
        if let Some(position) = position {
            status.bgm_position = position;
        }
    }
}
