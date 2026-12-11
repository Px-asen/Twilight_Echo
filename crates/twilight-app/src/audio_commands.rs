use std::{collections::VecDeque, sync::Arc};

use parking_lot::Mutex;
use tokio::{sync::Notify, task::JoinHandle};
use twilight_core::{
    PlaybackCoordinatorState, PlaybackOrderMode, PlaybackTransportState, TwilightRuntime,
    playback::QueueEntryAction, twilight_db::queue::QueueInsertItem,
};

use super::{AppEvent, SharedEventQueue, push_event};
use crate::desktop_session::{SessionCommand, Transport};

type SessionCommands = Arc<std::sync::Mutex<Vec<SessionCommand>>>;

pub(crate) enum Command {
    TogglePlay,
    SetPlaying(bool),
    Step {
        next: bool,
    },
    JumpToEntry(String),
    LoadTracks {
        items: Vec<QueueInsertItem>,
        index: usize,
        mode: PlaybackOrderMode,
    },
    Seek {
        occurrence: String,
        position: f64,
    },
    SetVolume(f64),
    ToggleMute,
    CyclePlayMode,
    CycleRate,
    RemoveEntry(String),
    EditEntry {
        queue_id: String,
        revision: i64,
        entry_id: String,
        action: QueueEntryAction,
    },
    ClearQueue,
    System(Transport, SessionCommands),
}

impl Command {
    fn replaces(&self, older: &Self) -> bool {
        match (self, older) {
            (Self::SetVolume(_), Self::SetVolume(_)) => true,
            (Self::System(Transport::Volume(_), _), Self::System(Transport::Volume(_), _)) => true,
            (
                Self::Seek { occurrence, .. },
                Self::Seek {
                    occurrence: prior, ..
                },
            ) => occurrence == prior,
            _ => false,
        }
    }

    fn feedback(&self) -> Feedback {
        match self {
            Self::TogglePlay | Self::SetPlaying(_) => Feedback::Play,
            Self::Seek { .. } => Feedback::Seek,
            Self::SetVolume(_) | Self::ToggleMute => Feedback::Volume,
            Self::EditEntry { queue_id, .. } => Feedback::QueueEdit(queue_id.clone()),
            Self::System(..) => Feedback::System,
            _ => Feedback::Other,
        }
    }

    fn error_label(&self) -> &'static str {
        match self {
            Self::TogglePlay | Self::SetPlaying(_) => "播放操作失败",
            Self::Step { .. } => "切换歌曲失败",
            Self::JumpToEntry(_) => "选择队列歌曲失败",
            Self::LoadTracks { .. } => "播放失败",
            Self::Seek { .. } => "定位播放位置失败",
            Self::SetVolume(_) | Self::ToggleMute => "修改音量失败",
            Self::CyclePlayMode => "切换播放模式失败",
            Self::CycleRate => "切换播放倍速失败",
            Self::RemoveEntry(_) => "移除队列条目失败",
            Self::EditEntry { .. } => "修改队列失败",
            Self::ClearQueue => "清空队列失败",
            Self::System(..) => "播放控制失败",
        }
    }

    fn execute(self, rt: &TwilightRuntime) -> Result<Option<f64>, String> {
        let pb = rt.app().playback();
        let play = |playing| {
            if playing {
                if pb.native().is_none() {
                    return Err("音频引擎不可用，无法开始播放".into());
                }
                pb.play().map(|_| None).map_err(|e| e.to_string())
            } else {
                pb.pause().map(|_| None).map_err(|e| e.to_string())
            }
        };
        match self {
            Self::TogglePlay => {
                return play(pb.snapshot().clock.state != PlaybackTransportState::Playing);
            }
            Self::SetPlaying(playing) => return play(playing),
            Self::Step { next } => {
                if pb.native().is_none() {
                    return Err("音频引擎不可用，无法切换播放".into());
                }
                if next {
                    pb.next(true)
                } else {
                    pb.previous(true)
                }
                .map(drop)
            }
            Self::JumpToEntry(entry) => {
                if pb.native().is_none() {
                    return Err("音频引擎不可用，无法开始播放".into());
                }
                pb.jump_to_queue_entry(&entry, true).map(drop)
            }
            Self::LoadTracks { items, index, mode } => pb
                .load_tracks(&items, index, mode, "library", true)
                .map(drop),
            Self::Seek {
                occurrence,
                position,
            } => pb
                .seek_occurrence_if_current(&occurrence, position)
                .map(drop),
            Self::SetVolume(volume) => pb.set_volume(volume).map(drop),
            Self::ToggleMute => pb.toggle_user_mute().map(drop),
            Self::CyclePlayMode => {
                let mode = match pb.snapshot().play_mode {
                    PlaybackOrderMode::Sequential => PlaybackOrderMode::ListLoop,
                    PlaybackOrderMode::ListLoop => PlaybackOrderMode::Repeat,
                    PlaybackOrderMode::Repeat => PlaybackOrderMode::Shuffle,
                    PlaybackOrderMode::Shuffle => PlaybackOrderMode::Heart,
                    PlaybackOrderMode::Heart => PlaybackOrderMode::Sequential,
                };
                pb.set_play_mode(mode).map(drop)
            }
            Self::CycleRate => {
                return pb
                    .cycle_playback_rate()
                    .map(Some)
                    .map_err(|e| e.to_string());
            }
            Self::RemoveEntry(entry) => pb.remove_queue_entry(&entry).map(drop),
            Self::EditEntry {
                queue_id,
                revision,
                entry_id,
                action,
            } => pb
                .edit_queue_entry(&queue_id, revision, &entry_id, action)
                .map(drop),
            Self::ClearQueue => pb.clear_queue().map(drop),
            Self::System(transport, errors) => return execute_system(rt, transport, errors),
        }
        .map(|_| None)
        .map_err(|error| error.to_string())
    }
}

fn execute_system(
    runtime: &TwilightRuntime,
    command: Transport,
    errors: SessionCommands,
) -> Result<Option<f64>, String> {
    let pb = runtime.app().playback();
    if pb.is_managed_cast() {
        use twilight_core::hub::CastTransportCommand as Cast;
        let cast = match &command {
            Transport::Play => Some(Cast::Play),
            Transport::Pause => Some(Cast::Pause),
            Transport::Stop => Some(Cast::End),
            Transport::Toggle => Some(Cast::Toggle),
            Transport::Next => Some(Cast::Next(true)),
            Transport::Previous => Some(Cast::Previous(true)),
            Transport::Seek(position) => Some(Cast::Seek(*position)),
            Transport::SeekBy(delta) => {
                Some(Cast::Seek((pb.snapshot().clock.position + delta).max(0.)))
            }
            _ => None,
        };
        if let Some(cast) = cast {
            let (tx, rx) = tokio::sync::oneshot::channel();
            if runtime.submit_managed_cast(cast, move |result| {
                let _ = tx.send(result);
            }) {
                return rx
                    .blocking_recv()
                    .map_err(|error| error.to_string())?
                    .map(|_| None)
                    .map_err(|error| error.to_string());
            }
        }
    }
    let result = match command {
        Transport::Favorite => {
            if let Some(entry) = pb.snapshot().window.and_then(|window| window.current) {
                runtime.submit_playing_favorite(entry.entry_id, move |result| {
                    if let Err(error) = result {
                        errors
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push(SessionCommand::Error(error.to_string()));
                    }
                });
            }
            return Ok(None);
        }
        Transport::Play => pb.play().map(drop),
        Transport::Pause => pb.pause().map(drop),
        Transport::Stop => pb.stop().map(drop),
        Transport::Toggle if pb.snapshot().clock.state == PlaybackTransportState::Playing => {
            pb.pause().map(drop)
        }
        Transport::Toggle => pb.play().map(drop),
        Transport::Next => pb.next(true).map(drop),
        Transport::Previous => pb.previous(true).map(drop),
        Transport::CycleMode => return Command::CyclePlayMode.execute(runtime),
        Transport::Seek(position) => pb.seek(position).map(drop),
        Transport::SeekBy(delta) => pb
            .seek((pb.snapshot().clock.position + delta).max(0.))
            .map(drop),
        Transport::Mode(mode) => pb.set_play_mode(mode).map(drop),
        Transport::Volume(volume) => pb.set_volume(volume).map(drop),
        Transport::VolumeBy(delta) => pb.set_volume(pb.snapshot().volume + delta).map(drop),
    };
    result.map(|_| None).map_err(|error| error.to_string())
}

#[derive(Debug, Clone)]
enum Feedback {
    Play,
    Seek,
    Volume,
    QueueEdit(String),
    System,
    Other,
}

struct Work {
    id: u64,
    command: Command,
}

#[derive(Default)]
struct Mailbox {
    pending: VecDeque<Work>,
    closed: bool,
}

impl Mailbox {
    fn push(&mut self, work: Work) {
        let tail = self.pending.back_mut();
        if let Some(tail) = tail.filter(|tail| work.command.replaces(&tail.command)) {
            *tail = work;
        } else {
            self.pending.push_back(work);
        }
    }

    fn discard_window_work(&mut self) {
        self.pending
            .retain(|work| matches!(work.command, Command::System(..)));
    }
}

#[derive(Default)]
struct Channel {
    mailbox: Mutex<Mailbox>,
    ready: Notify,
}

impl Channel {
    async fn receive(&self) -> Option<Work> {
        loop {
            {
                let mut mailbox = self.mailbox.lock();
                if let Some(work) = mailbox.pending.pop_front() {
                    return Some(work);
                }
                if mailbox.closed {
                    return None;
                }
            }
            self.ready.notified().await;
        }
    }
}

struct Worker {
    channel: Arc<Channel>,
    task: Option<JoinHandle<()>>,
}

impl Worker {
    fn new(
        handle: &tokio::runtime::Handle,
        execute: impl Fn(Command) -> Result<Option<f64>, String> + Send + Sync + 'static,
        complete: impl Fn(Receipt) + Send + 'static,
    ) -> Self {
        let channel = Arc::new(Channel::default());
        let incoming = channel.clone();
        let execute = Arc::new(execute);
        let task = handle.spawn(async move {
            while let Some(Work { id, command }) = incoming.receive().await {
                let feedback = command.feedback();
                let label = command.error_label();
                let run = execute.clone();
                let result = tokio::task::spawn_blocking(move || run(command))
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|result| result)
                    .map_err(|error| format!("{label}：{error}"));
                if !incoming.mailbox.lock().closed {
                    complete(Receipt {
                        id,
                        feedback,
                        result,
                    });
                }
            }
        });
        Self {
            channel,
            task: Some(task),
        }
    }

    fn send(&self, work: Work) {
        self.channel.mailbox.lock().push(work);
        self.channel.ready.notify_one();
    }

    fn discard_window_work(&self) {
        self.channel.mailbox.lock().discard_window_work();
    }

    fn stop(mut self) -> JoinHandle<()> {
        self.task.take().expect("audio commands own their worker")
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        {
            let mut mailbox = self.channel.mailbox.lock();
            mailbox.closed = true;
            mailbox.pending.clear();
        }
        self.channel.ready.notify_one();
    }
}

#[derive(Debug, Clone)]
pub struct Receipt {
    id: u64,
    feedback: Feedback,
    result: Result<Option<f64>, String>,
}

#[derive(Default)]
struct LaneInner {
    worker: Option<Worker>,
    latest: u64,
    stopped: bool,
}

/// Lives with the session so tray and media-key controls remain available without a main window.
#[derive(Default)]
pub(crate) struct AudioLane(Mutex<LaneInner>);

impl AudioLane {
    fn submit<T>(
        &self,
        runtime: Arc<TwilightRuntime>,
        events: SharedEventQueue,
        session_errors: SessionCommands,
        cx: &gpui::App,
        command: Command,
        on_enqueue: impl FnOnce(u64, &Command) -> T,
    ) -> Option<T> {
        let mut lane = self.0.lock();
        if lane.stopped {
            return None;
        }
        lane.latest += 1;
        let id = lane.latest;
        let worker = lane.worker.get_or_insert_with(|| {
            Worker::new(
                &gpui_tokio::Tokio::handle(cx),
                move |command| command.execute(&runtime),
                move |receipt| {
                    if matches!(receipt.feedback, Feedback::System) {
                        if let Err(error) = receipt.result {
                            session_errors
                                .lock()
                                .unwrap_or_else(|error| error.into_inner())
                                .push(SessionCommand::Error(error));
                        }
                    } else {
                        push_event(&events, AppEvent::AudioCommandFinished(receipt));
                    }
                },
            )
        });
        let pending = on_enqueue(id, &command);
        worker.send(Work { id, command });
        Some(pending)
    }

    pub(crate) fn submit_system(
        &self,
        runtime: Arc<TwilightRuntime>,
        events: SharedEventQueue,
        errors: SessionCommands,
        cx: &gpui::App,
        command: Transport,
    ) {
        self.submit(
            runtime,
            events,
            errors.clone(),
            cx,
            Command::System(command, errors),
            |_, _| (),
        );
    }

    pub(crate) fn stop(&self) -> Option<JoinHandle<()>> {
        let mut lane = self.0.lock();
        lane.stopped = true;
        lane.worker.take().map(Worker::stop)
    }

    pub(crate) fn resume(&self) {
        self.0.lock().stopped = false;
    }

    pub(super) fn latest(&self) -> u64 {
        self.0.lock().latest
    }

    pub(super) fn discard_window_work(&self) {
        if let Some(worker) = &self.0.lock().worker {
            worker.discard_window_work();
        }
    }
}

#[derive(Default)]
pub(super) struct AudioCommands {
    latest: u64,
    retired: u64,
    play: Option<(u64, Option<String>, bool)>,
    seek: Option<(u64, String, f64)>,
    volume: Option<(u64, f64)>,
    queue_edit: Option<String>,
}

pub(super) enum Intent {
    Playing(bool),
    Position(f64),
    Volume(f64),
}

pub(super) enum Completion {
    Playback(Result<Option<f64>, String>),
    QueueEdit(String, Result<(), String>),
}

pub(super) struct Displayed {
    pub occurrence: Option<String>,
    pub playing: bool,
    pub volume: f64,
    pub restore_volume: f64,
}

pub(super) struct Presentation {
    pub is_playing: bool,
    pub is_buffering: bool,
    pub position: f64,
    pub volume: f64,
}

impl AudioCommands {
    pub(super) fn after(retired: u64) -> Self {
        Self {
            retired,
            latest: retired,
            ..Default::default()
        }
    }

    pub fn submit(
        &mut self,
        lane: &AudioLane,
        runtime: Arc<TwilightRuntime>,
        events: SharedEventQueue,
        session_errors: SessionCommands,
        cx: &gpui::App,
        command: Command,
        displayed: Displayed,
    ) -> Option<Intent> {
        lane.submit(
            runtime,
            events,
            session_errors,
            cx,
            command,
            |id, command| {
                self.latest = id;
                match command {
                    Command::TogglePlay | Command::SetPlaying(_) => {
                        let playing = match &command {
                            Command::SetPlaying(playing) => *playing,
                            _ => !displayed.playing,
                        };
                        self.play = Some((id, displayed.occurrence, playing));
                        Some(Intent::Playing(playing))
                    }
                    Command::Seek {
                        occurrence,
                        position,
                    } => {
                        self.seek = Some((id, occurrence.clone(), *position));
                        Some(Intent::Position(*position))
                    }
                    Command::SetVolume(_) | Command::ToggleMute => {
                        let volume = match &command {
                            Command::SetVolume(volume) => *volume,
                            _ if displayed.volume > 0. => 0.,
                            _ => displayed.restore_volume.max(0.01),
                        };
                        self.volume = Some((id, volume));
                        Some(Intent::Volume(volume))
                    }
                    Command::EditEntry { queue_id, .. } => {
                        self.queue_edit = Some(queue_id.clone());
                        None
                    }
                    _ => None,
                }
            },
        )
        .flatten()
    }

    /// An old receipt may neither clear a more recent intent nor display its error.
    /// Receipts never carry a playback snapshot. The caller reads the latest state.
    pub fn complete(&mut self, receipt: Receipt) -> Option<Completion> {
        if receipt.id <= self.retired {
            return None;
        }
        let id = receipt.id;
        match receipt.feedback {
            Feedback::Play if self.play.as_ref().is_some_and(|p| p.0 == id) => self.play = None,
            Feedback::Seek if self.seek.as_ref().is_some_and(|p| p.0 == id) => self.seek = None,
            Feedback::Volume if self.volume.is_some_and(|p| p.0 == id) => self.volume = None,
            Feedback::QueueEdit(queue_id) => {
                self.queue_edit = None;
                return Some(Completion::QueueEdit(queue_id, receipt.result.map(drop)));
            }
            Feedback::Other => {}
            _ => return None,
        }
        Some(Completion::Playback(receipt.result))
    }

    pub fn stop(&mut self) {
        self.retired = self.latest;
        self.play = None;
        self.seek = None;
        self.volume = None;
    }

    pub fn take_queue_edit(&mut self) -> Option<String> {
        self.queue_edit.take()
    }

    pub fn presentation(&self, state: &PlaybackCoordinatorState, casting: bool) -> Presentation {
        let occurrence = state
            .window
            .as_ref()
            .and_then(|w| w.current.as_ref())
            .map(|e| e.entry_id.as_str());
        let mut view = Presentation {
            is_playing: state.clock.state == PlaybackTransportState::Playing,
            is_buffering: state.clock.state == PlaybackTransportState::Loading,
            position: state.clock.position,
            volume: state.volume,
        };
        if let Some((_, volume)) = self.volume {
            view.volume = volume;
        }
        if casting {
            return view;
        }
        if let Some((_, id, playing)) = &self.play
            && occurrence == id.as_deref()
        {
            view.is_playing = *playing;
            view.is_buffering = false;
        }
        if let Some((_, id, position)) = &self.seek
            && occurrence == Some(id.as_str())
        {
            view.position = *position;
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    fn seek(occurrence: &str, position: f64) -> Command {
        Command::Seek {
            occurrence: occurrence.into(),
            position,
        }
    }

    #[test]
    fn merges_adjacent_samples_without_crossing_a_discrete_action_or_occurrence() {
        let mut mailbox = Mailbox::default();
        for (id, command) in [
            (1, seek("first", 5.)),
            (2, seek("first", 10.)),
            (3, seek("second", 7.)),
            (4, Command::Step { next: true }),
            (5, seek("second", 15.)),
            (6, Command::SetVolume(0.3)),
            (7, Command::SetVolume(0.5)),
            (8, Command::ToggleMute),
            (9, Command::SetVolume(0.7)),
        ] {
            mailbox.push(Work { id, command });
        }
        assert_eq!(
            mailbox
                .pending
                .iter()
                .map(|work| work.id)
                .collect::<Vec<_>>(),
            [2, 3, 4, 5, 7, 8, 9]
        );
    }

    #[test]
    fn closing_the_main_window_leaves_queued_media_keys_in_order() {
        let errors = SessionCommands::default();
        let mut mailbox = Mailbox::default();
        for (id, command) in [
            (1, Command::System(Transport::Stop, errors.clone())),
            (2, Command::SetPlaying(true)),
            (3, Command::System(Transport::Next, errors)),
        ] {
            mailbox.push(Work { id, command });
        }
        mailbox.discard_window_work();
        assert_eq!(
            mailbox
                .pending
                .iter()
                .map(|work| work.id)
                .collect::<Vec<_>>(),
            [1, 3]
        );
    }

    #[test]
    fn superseded_or_retired_receipts_do_not_clear_the_latest_intent() {
        let mut queue = AudioCommands {
            latest: 2,
            volume: Some((2, 0.8)),
            ..Default::default()
        };
        let receipt = |id| Receipt {
            id,
            feedback: Feedback::Volume,
            result: Err("error".into()),
        };
        assert!(queue.complete(receipt(1)).is_none());
        assert_eq!(queue.volume, Some((2, 0.8)));
        assert!(matches!(
            queue.complete(receipt(2)),
            Some(Completion::Playback(Err(_)))
        ));
        assert_eq!(queue.volume, None);
        queue.stop();
        queue.volume = Some((3, 0.5));
        assert!(queue.complete(receipt(2)).is_none());
        assert_eq!(queue.volume, Some((3, 0.5)));
    }

    #[tokio::test]
    async fn a_failed_command_does_not_block_the_next_command() {
        let (receipts, replies) = tokio::sync::mpsc::unbounded_channel();
        let (started, start) = tokio::sync::oneshot::channel();
        let started = Mutex::new(Some(started));
        let (release, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        let worker = Worker::new(
            &tokio::runtime::Handle::current(),
            move |command| match command {
                Command::SetPlaying(false) => {
                    let _ = started.lock().take().unwrap().send(());
                    wait.lock().recv_timeout(Duration::from_secs(5)).unwrap();
                    Err("host unavailable".into())
                }
                Command::Seek { position, .. } => Ok(Some(position)),
                _ => panic!("unexpected command"),
            },
            move |reply| {
                let _ = receipts.send(reply);
            },
        );
        worker.send(Work {
            id: 1,
            command: Command::SetPlaying(false),
        });
        tokio::time::timeout(Duration::from_secs(5), start)
            .await
            .unwrap()
            .unwrap();
        worker.send(Work {
            id: 2,
            command: seek("still-current", 12.),
        });
        worker.send(Work {
            id: 3,
            command: seek("still-current", 32.),
        });
        release.send(()).unwrap();
        let mut replies = replies;
        let mut reply = async || {
            tokio::time::timeout(Duration::from_secs(5), replies.recv())
                .await
                .unwrap()
                .unwrap()
        };
        let first = reply().await;
        assert_eq!(first.id, 1);
        assert!(first.result.unwrap_err().contains("host unavailable"));
        let second = reply().await;
        assert_eq!(second.id, 3);
        assert_eq!(second.result, Ok(Some(32.)));
        worker.stop().await.unwrap();
    }
}
