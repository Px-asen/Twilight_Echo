//! Source-compatible podcast observation with ordered, asynchronous durable writes.
//! Playback only selects samples and sends messages; filesystem work stays on the IO runtime.

use std::{collections::BTreeMap, sync::Arc};

use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot};
use twilight_network::{NetworkSourceErrorCode, PodcastService};

use crate::{
    error::{CoreError, CoreResult},
    playback::{PlaybackClockSnapshot, PlaybackTransportState},
};

#[derive(Clone, Debug)]
struct Episode {
    subscription: String,
    guid: String,
    track: String,
    occurrence: String,
    duration: f64,
}

impl Episode {
    fn from_snapshot(track: &str, occurrence: &str, snapshot: Option<&str>, duration: f64) -> Option<Self> {
        if !track.starts_with("podcast:") { return None; }
        let value: serde_json::Value = serde_json::from_str(snapshot?).ok()?;
        let subscription = value["podcastSubscriptionId"].as_str()?.to_owned();
        let guid = value["podcastGuid"].as_str()
            .or_else(|| track.strip_prefix(&format!("podcast:{subscription}:")))?.to_owned();
        Some(Self {
            subscription, guid, track: track.to_owned(), occurrence: occurrence.to_owned(),
            duration: if duration.is_finite() && duration > 0. { duration }
                else { value["duration"].as_f64().unwrap_or(0.) },
        })
    }

    fn same_occurrence(&self, other: &Self) -> bool {
        self.track == other.track && self.occurrence == other.occurrence
    }
}

#[derive(Clone, Debug)]
struct Sample {
    episode: Option<Episode>,
    position: f64,
    state: PlaybackTransportState,
}

#[derive(Clone, Debug, PartialEq)]
struct Progress {
    subscription: String,
    guid: String,
    seconds: f64,
    completed: bool,
}

impl Progress {
    fn key(&self) -> (String, String) { (self.subscription.clone(), self.guid.clone()) }
}

#[derive(Default)]
struct Observations {
    previous: Option<Sample>,
    last: Option<(String, f64, i64)>,
    sealed: bool,
}

impl Observations {
    fn record(&mut self, sample: &Sample, force: bool, now: i64, out: &mut Vec<Progress>) {
        let Some(ep) = &sample.episode else { return };
        if !sample.position.is_finite() { return; }
        let seconds = sample.position.max(0.).floor();
        if !force && seconds < 1. { return; }
        if !force && let Some((track, last, at)) = &self.last
            && track == &ep.track
            && (((seconds - last).abs() < 2. && now - at < 8_000) || now - at < 4_000)
        { return; }
        self.last = Some((ep.track.clone(), seconds, now));
        out.push(Progress {
            subscription: ep.subscription.clone(), guid: ep.guid.clone(), seconds,
            completed: ep.duration > 0. && seconds >= ep.duration * 0.95,
        });
    }

    fn observe(&mut self, mut sample: Sample, now: i64) -> Vec<Progress> {
        if self.sealed { return Vec::new(); }
        let mut out = Vec::new();
        if let Some(previous) = self.previous.take() {
            let changed = match (&previous.episode, &sample.episode) {
                (Some(a), Some(b)) => !a.same_occurrence(b),
                (None, None) => false,
                _ => true,
            };
            if changed { self.record(&previous, true, now, &mut out); }
            let stopped = sample.state == PlaybackTransportState::Idle;
            let completed = previous.state == PlaybackTransportState::Ended
                && sample.state == PlaybackTransportState::Ended;
            if (stopped || completed) && !changed { sample.position = previous.position; }
            if previous.state == PlaybackTransportState::Playing
                && sample.state != PlaybackTransportState::Playing && !changed
            { self.record(&sample, true, now, &mut out); }
            else if sample.state == PlaybackTransportState::Playing {
                self.record(&sample, false, now, &mut out);
            }
        } else if sample.state == PlaybackTransportState::Playing {
            self.record(&sample, false, now, &mut out);
        }
        self.previous = Some(sample);
        out
    }

    fn finish(&mut self, mut sample: Sample, natural: bool, now: i64) -> Vec<Progress> {
        if self.sealed { return Vec::new(); }
        if natural && let Some(ep) = &sample.episode && ep.duration > 0. {
            sample.position = ep.duration;
        }
        let mut out = Vec::new();
        self.record(&sample, true, now, &mut out);
        // The final sample owns this boundary. A subsequent stopped/next snapshot must
        // not rewrite it with native Stop's zero or a stale previous observation.
        sample.state = if natural { PlaybackTransportState::Ended } else { PlaybackTransportState::Paused };
        self.previous = Some(sample);
        out
    }

    fn flush(&mut self, now: i64, closing: bool) -> Vec<Progress> {
        let mut out = Vec::new();
        if !self.sealed && let Some(previous) = self.previous.clone() {
            self.record(&previous, true, now, &mut out);
        }
        self.sealed |= closing;
        out
    }
}

enum Write {
    Progress(Progress),
    Flush(oneshot::Sender<Result<(), String>>),
}

pub(crate) struct Observer {
    observations: Mutex<Observations>,
    sender: mpsc::UnboundedSender<Write>,
}

impl Observer {
    pub(super) fn start(service: PodcastService, io: &super::IoRuntimeGuard) -> Arc<Self> {
        let (sender, receiver) = mpsc::unbounded_channel();
        io.spawn(write_progress(service, receiver));
        Arc::new(Self { observations: Mutex::new(Observations::default()), sender })
    }

    fn send(&self, writes: Vec<Progress>) {
        for progress in writes { let _ = self.sender.send(Write::Progress(progress)); }
    }

    pub(crate) fn observe(
        &self, entry: Option<&twilight_db::queue::QueueEntryView>, clock: &PlaybackClockSnapshot, now: i64,
    ) {
        // A tentative queue can still carry the previous engine clock. Do not attribute
        // that clock to the incoming episode before the coordinator commits its load.
        if entry.is_some_and(|e| e.track_id != clock.track_id)
            && clock.state != PlaybackTransportState::Idle { return; }
        let episode = entry.and_then(|e| Episode::from_snapshot(
            &e.track_id, &e.entry_id, e.snapshot_json.as_deref(), clock.duration));
        let mut state = self.observations.lock();
        self.send(state.observe(Sample { episode, position: clock.position, state: clock.state }, now));
    }

    pub(crate) fn finish(
        &self, track: &str, occurrence: &str, snapshot: Option<&str>,
        position: f64, duration: f64, natural: bool, now: i64,
    ) {
        let episode = Episode::from_snapshot(track, occurrence, snapshot, duration);
        let mut state = self.observations.lock();
        self.send(state.finish(Sample { episode, position, state: PlaybackTransportState::Playing }, natural, now));
    }

    pub(crate) fn capture(&self, now: i64, closing: bool) {
        let mut state = self.observations.lock();
        self.send(state.flush(now, closing));
    }

    pub(crate) fn resume(&self) { self.observations.lock().sealed = false; }

    pub(super) async fn flush(&self) -> CoreResult<()> {
        let (sender, receiver) = oneshot::channel();
        self.sender.send(Write::Flush(sender))
            .map_err(|_| CoreError::Conflict("podcast progress writer stopped before flush".into()))?;
        receiver.await
            .map_err(|_| CoreError::Conflict("podcast progress writer stopped during flush".into()))?
            .map_err(|error| CoreError::Conflict(format!("could not save podcast progress: {error}")))
    }
}

async fn persist(service: &PodcastService, progress: &Progress) -> Result<(), String> {
    match service.set_episode_progress(&progress.subscription, &progress.guid, progress.seconds, progress.completed).await {
        Ok(()) => Ok(()),
        // Unsubscribe/removal wins over an observation already queued by playback.
        Err(e) if e.source_code() == NetworkSourceErrorCode::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

async fn write_progress(service: PodcastService, mut receiver: mpsc::UnboundedReceiver<Write>) {
    let mut failed = BTreeMap::<(String, String), (Progress, String)>::new();
    while let Some(write) = receiver.recv().await {
        match write {
            Write::Progress(progress) => {
                let key = progress.key();
                match persist(&service, &progress).await {
                    Ok(()) => { failed.remove(&key); }
                    Err(error) => {
                        tracing::warn!(%error, "podcast progress save failed; retaining latest sample for retry");
                        failed.insert(key, (progress, error));
                    }
                }
            }
            Write::Flush(reply) => {
                // Retry the latest failed value per episode, never an older sample after
                // a newer successful write. Failed exit remains retryable by its caller.
                for (key, (progress, _)) in std::mem::take(&mut failed) {
                    if let Err(error) = persist(&service, &progress).await {
                        failed.insert(key, (progress, error));
                    }
                }
                let result = failed.values().next().map_or(Ok(()), |(_, error)| Err(error.clone()));
                let _ = reply.send(result);
            }
        }
    }
}

#[cfg(test)]
#[path = "podcast_progress_tests.rs"]
mod tests;
