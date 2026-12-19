use gpui::App;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot};
use twilight_core::{
    TwilightRuntime,
    tae::{
        analysis::VisualizationLease,
        types::{OutputStageStatus, PlaybackInfo, VisualizationData, VisualizationOptions},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SpectrumMode {
    Off,
    Compact,
    Island,
    Analyzer,
}

impl SpectrumMode {
    pub(super) fn for_demand(playing: bool, analyzer: bool, island: bool, compact: bool) -> Self {
        if !playing {
            Self::Off
        } else if analyzer {
            Self::Analyzer
        } else if island {
            Self::Island
        } else if compact {
            Self::Compact
        } else {
            Self::Off
        }
    }
}

#[test]
fn spectrum_requires_playback_and_a_consumer() {
    use SpectrumMode::*;
    assert_eq!(SpectrumMode::for_demand(false, true, true, true), Off);
    assert_eq!(SpectrumMode::for_demand(true, false, false, false), Off);
    assert_eq!(SpectrumMode::for_demand(true, false, false, true), Compact);
    assert_eq!(SpectrumMode::for_demand(true, false, true, true), Island);
    assert_eq!(SpectrumMode::for_demand(true, true, true, true), Analyzer);
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Demand {
    pub spectrum: SpectrumMode,
    pub occurrence: Option<String>,
    pub clock_epoch: Option<u64>,
}

pub(super) struct Sample {
    pub demand: Demand,
    pub spectrum: Option<VisualizationData>,
    pub lease_active: bool,
    pub output_stage: Option<OutputStageStatus>,
    pub polled_output_stage: bool,
    pub cast_playback_info: Option<PlaybackInfo>,
    pub polled_cast: bool,
}

struct Request {
    demand: Demand,
    output_stage: bool,
    cast: bool,
}

pub(super) struct PollWorker<Input, Output> {
    requests: mpsc::Sender<(Input, oneshot::Sender<Output>)>,
    pending: Option<oneshot::Receiver<Output>>,
    worker: tokio::task::JoinHandle<()>,
}

impl<Input: Send + 'static, Output: Send + 'static> PollWorker<Input, Output> {
    pub fn new<State: Send + 'static>(
        cx: &App,
        mut state: State,
        mut sample: impl FnMut(&mut State, Input) -> Output + Send + 'static,
    ) -> Self {
        let (requests, mut incoming) = mpsc::channel::<(Input, oneshot::Sender<Output>)>(1);
        let worker = gpui_tokio::Tokio::handle(cx).spawn(async move {
            while let Some((request, reply)) = incoming.recv().await {
                if reply.is_closed() {
                    continue;
                }
                // Give the blocking worker ownership of leases and other host-facing state.
                let Ok((next_state, next_sample, result)) =
                    tokio::task::spawn_blocking(move || {
                        let result = sample(&mut state, request);
                        (state, sample, result)
                    })
                    .await
                else {
                    return;
                };
                state = next_state;
                sample = next_sample;
                let _ = reply.send(result);
            }
            // Releasing the last lease can itself send a host request.
            let _ = tokio::task::spawn_blocking(move || drop(state)).await;
        });
        Self {
            requests,
            pending: None,
            worker,
        }
    }

    pub fn stop(self) -> tokio::task::JoinHandle<()> {
        drop(self.pending);
        drop(self.requests);
        self.worker
    }

    pub fn take_sample(&mut self) -> Option<Output> {
        let result = match self.pending.as_mut()?.try_recv() {
            Ok(result) => Some(result),
            Err(oneshot::error::TryRecvError::Empty) => return None,
            Err(oneshot::error::TryRecvError::Closed) => None,
        };
        self.pending = None;
        result
    }

    pub fn request(&mut self, request: Input) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (reply, result) = oneshot::channel();
        if self.requests.try_send((request, reply)).is_err() {
            return false;
        }
        self.pending = Some(result);
        true
    }
}

pub(super) struct AudioPresentation(PollWorker<Request, Sample>);

impl AudioPresentation {
    pub fn new(runtime: Arc<TwilightRuntime>, cx: &App) -> Self {
        Self(PollWorker::new(
            cx,
            None::<VisualizationLease>,
            move |lease, request: Request| {
                let playback = runtime.app().playback();
                let recovering = playback.audio_recovery_state().busy();
                let spectrum = match request.demand.spectrum {
                    SpectrumMode::Off => {
                        *lease = None;
                        None
                    }
                    _ if recovering => None,
                    mode => {
                        if lease.is_none() {
                            *lease = playback.acquire_visualization_lease().ok();
                        }
                        lease.as_ref().and_then(|_| {
                            let mut options = VisualizationOptions {
                                spectrogram_frames: 0,
                                oscilloscope_points: 0,
                                ..Default::default()
                            };
                            if mode == SpectrumMode::Analyzer {
                                options.spectrum_points = 4096;
                                options.waveform_points = 256;
                                options.visualizer_bar_count = 140;
                            } else if mode == SpectrumMode::Island {
                                // The Island port of apple-like-waves needs the
                                // same raw 2048-sample mono window as the
                                // reference WebAudio bridge (fftSize = 2048).
                                options.oscilloscope_points = 2048;
                            }
                            playback.sample_visualization(&options).ok()
                        })
                    }
                };
                let output_stage = if request.output_stage && !recovering {
                    playback
                        .native()
                        .and_then(|native| native.engine.dsp_graph_status().ok())
                        .map(|graph| graph.output_stage)
                } else {
                    None
                };
                let cast_playback_info =
                    if request.cast && playback.is_managed_cast() && !recovering {
                        playback.native_playback_info().ok().flatten()
                    } else {
                        None
                    };
                Sample {
                    demand: request.demand,
                    spectrum,
                    lease_active: lease.is_some(),
                    output_stage,
                    polled_output_stage: request.output_stage,
                    cast_playback_info,
                    polled_cast: request.cast,
                }
            },
        ))
    }

    pub fn stop(self) -> tokio::task::JoinHandle<()> {
        self.0.stop()
    }

    pub fn take_sample(&mut self) -> Option<Sample> {
        self.0.take_sample()
    }

    pub fn request(&mut self, demand: Demand, output_stage: bool, cast: bool) -> bool {
        self.0.request(Request {
            demand,
            output_stage,
            cast,
        })
    }
}
