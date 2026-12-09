//! Isolated out-of-process audio host (`twilight-audio-host.exe`).
//!
//! Supports two modes:
//! - `--mode engine`: Stateful playback, output routing, DSP, visualization,
//!   and reverse-RPC `InputProvider` engine host.
//! - `--mode analysis-worker`: Isolated offline BPM, loudness, AutoMix, and
//!   PCM segment rendering worker.

use crossbeam_channel::Sender;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;
use tae::error::{TaeError, TaeResult};
use tae::ffi::{AutoMixCancel, Engine, InputProvider, SeekableInputStream};
use tae::host::{connect_client_pipes, mark_host_process, spawn_parent_watchdog};
use tae::host_protocol::{
    ChildToParent, FRAME_TAG_INPUT_READ_RESPONSE, FRAME_TAG_JSON, HostErrorPayload, HostMethod,
    HostValue, InputRpcOp, InputRpcResult, MAX_CONTROL_FRAME_BYTES, MAX_LARGE_FRAME_BYTES,
    ParentToChild, PulledBridgeAudioWire, PulledBridgePcmWire, decode_input_read_response,
    read_tagged_frame, write_tagged_frame,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum HostMode {
    Engine,
    AnalysisWorker,
}

struct CliArgs {
    mode: HostMode,
    p2c_pipe: String,
    c2p_pipe: String,
    parent_pid: Option<u32>,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut mode = None;
    let mut p2c = None;
    let mut c2p = None;
    let mut parent_pid = None;
    let mut it = env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--mode" => {
                let val = it.next().ok_or("missing value for --mode")?;
                mode = Some(match val.as_str() {
                    "engine" => HostMode::Engine,
                    "analysis-worker" => HostMode::AnalysisWorker,
                    other => return Err(format!("unknown --mode: {other}")),
                });
            }
            "--p2c" => p2c = Some(it.next().ok_or("missing value for --p2c")?),
            "--c2p" => c2p = Some(it.next().ok_or("missing value for --c2p")?),
            "--parent-pid" => {
                let val = it.next().ok_or("missing value for --parent-pid")?;
                parent_pid = Some(
                    val.parse::<u32>()
                        .map_err(|e| format!("invalid --parent-pid: {e}"))?,
                );
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(CliArgs {
        mode: mode.ok_or("missing --mode")?,
        p2c_pipe: p2c.ok_or("missing --p2c")?,
        c2p_pipe: c2p.ok_or("missing --c2p")?,
        parent_pid,
    })
}

enum InputRpcOutcome {
    Json(InputRpcResult),
    Read { code: i32, bytes: Vec<u8> },
    Closed,
}

struct InputRpcClient {
    tx: Sender<ChildToParent>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<InputRpcOutcome>>>,
    closed: AtomicBool,
}

impl InputRpcClient {
    fn new(tx: Sender<ChildToParent>) -> Self {
        Self {
            tx,
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
        }
    }

    fn complete_json(&self, id: u64, res: InputRpcResult) {
        if let Some(waiter) = self.pending.lock().remove(&id) {
            let _ = waiter.send(InputRpcOutcome::Json(res));
        }
    }

    fn complete_read(&self, id: u64, code: i32, bytes: Vec<u8>) {
        if let Some(waiter) = self.pending.lock().remove(&id) {
            let _ = waiter.send(InputRpcOutcome::Read { code, bytes });
        }
    }

    fn close_all(&self) {
        self.closed.store(true, Ordering::Release);
        for (_, waiter) in self.pending.lock().drain() {
            let _ = waiter.send(InputRpcOutcome::Closed);
        }
    }

    fn request(&self, op: InputRpcOp) -> Option<InputRpcOutcome> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.pending.lock().insert(id, tx);
        if self
            .tx
            .send(ChildToParent::InputRequest { id, op })
            .is_err()
        {
            self.pending.lock().remove(&id);
            return None;
        }
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(InputRpcOutcome::Closed) | Err(_) => {
                self.pending.lock().remove(&id);
                None
            }
            Ok(outcome) => Some(outcome),
        }
    }

    fn fire_and_forget(&self, op: InputRpcOp) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        let _ = self.tx.send(ChildToParent::InputRequest { id, op });
    }
}

struct ProxyInputProvider {
    rpc: Arc<InputRpcClient>,
}

impl InputProvider for ProxyInputProvider {
    fn open(&self, source: &str) -> Option<Box<dyn SeekableInputStream>> {
        match self.rpc.request(InputRpcOp::Open {
            source: source.to_string(),
        })? {
            InputRpcOutcome::Json(InputRpcResult::Opened {
                stream_id: Some(stream_id),
                local_path,
            }) => Some(Box::new(ProxyStream {
                stream_id,
                local_path: local_path.map(PathBuf::from),
                rpc: Arc::clone(&self.rpc),
            })),
            _ => None,
        }
    }
}

struct ProxyStream {
    stream_id: u64,
    local_path: Option<PathBuf>,
    rpc: Arc<InputRpcClient>,
}

impl SeekableInputStream for ProxyStream {
    fn size(&self) -> i64 {
        match self.rpc.request(InputRpcOp::Size {
            stream_id: self.stream_id,
        }) {
            Some(InputRpcOutcome::Json(InputRpcResult::Size(n))) => n,
            _ => -1,
        }
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> i32 {
        match self.rpc.request(InputRpcOp::ReadAt {
            stream_id: self.stream_id,
            offset,
            count: dst.len(),
        }) {
            Some(InputRpcOutcome::Read { code, bytes }) => {
                if code > 0 {
                    let n = (code as usize).min(bytes.len()).min(dst.len());
                    dst[..n].copy_from_slice(&bytes[..n]);
                    n as i32
                } else {
                    code
                }
            }
            _ => -1,
        }
    }

    fn cancel(&self) {
        self.rpc.fire_and_forget(InputRpcOp::Cancel {
            stream_id: self.stream_id,
        });
    }

    fn local_path(&self) -> Option<&Path> {
        self.local_path.as_deref()
    }
}

impl Drop for ProxyStream {
    fn drop(&mut self) {
        self.rpc.fire_and_forget(InputRpcOp::Close {
            stream_id: self.stream_id,
        });
    }
}

struct HostContext {
    engine: Engine,
    mode: HostMode,
    input_rpc: Arc<InputRpcClient>,
    cancel_tokens: Mutex<HashMap<u64, Arc<AutoMixCancel>>>,
}

fn snapshot_analysis_counts() -> [u64; 3] {
    [
        Engine::analysis_execution_count("bpm"),
        Engine::analysis_execution_count("loudness"),
        Engine::analysis_execution_count("automix"),
    ]
}

fn diff_analysis_counts(before: [u64; 3], after: [u64; 3]) -> BTreeMap<String, u64> {
    let mut map = BTreeMap::new();
    for (idx, key) in ["bpm", "loudness", "automix"].iter().enumerate() {
        let delta = after[idx].saturating_sub(before[idx]);
        if delta > 0 {
            map.insert((*key).to_string(), delta);
        }
    }
    map
}

fn execute_method(ctx: &HostContext, method: HostMethod) -> (TaeResult<HostValue>, BTreeMap<String, u64>) {
    let tracks_analysis = matches!(
        method,
        HostMethod::AnalyzeBpm { .. }
            | HostMethod::AnalyzeLoudness { .. }
            | HostMethod::AnalyzeLoudnessGroup { .. }
            | HostMethod::AnalyzeAutoMixJson { .. }
    );
    let before = if tracks_analysis {
        snapshot_analysis_counts()
    } else {
        [0; 3]
    };

    let result = match method {
        HostMethod::Ping => Ok(HostValue::Unit),
        HostMethod::CapabilitiesJson => ctx.engine.capabilities_json().map(HostValue::String),
        HostMethod::EnumerateBackendsJson => {
            ctx.engine.enumerate_backends_json().map(HostValue::String)
        }
        HostMethod::EnumerateDevicesJson => {
            ctx.engine.enumerate_devices_json().map(HostValue::String)
        }
        HostMethod::SetOutputBackend { backend } => {
            ctx.engine.set_output_backend(&backend).map(|()| HostValue::Unit)
        }
        HostMethod::SetOutputDevice { device_id } => ctx
            .engine
            .set_output_device(&device_id)
            .map(|()| HostValue::Unit),
        HostMethod::SetOutputConfig { config } => {
            ctx.engine.set_output_config(&config).map(|()| HostValue::Unit)
        }
        HostMethod::LoadQueue { items, start_index } => ctx
            .engine
            .load_queue(&items, start_index)
            .map(|()| HostValue::Unit),
        HostMethod::RebindQueue {
            items,
            start_index,
            mode,
            expected_item,
            expected_index,
        } => ctx
            .engine
            .rebind_queue(
                &items,
                start_index,
                &mode,
                expected_item.as_ref(),
                expected_index,
            )
            .map(HostValue::Bool),
        HostMethod::AppendQueueItems { items } => {
            ctx.engine.append_queue_items(&items).map(HostValue::I32)
        }
        HostMethod::UpdateQueueItemSource { index, source } => ctx
            .engine
            .update_queue_item_source(index, &source)
            .map(|()| HostValue::Unit),
        HostMethod::QueueStateJson => ctx
            .engine
            .queue_state()
            .and_then(|q| Ok(HostValue::String(serde_json::to_string(&q)?))),
        HostMethod::QueueJson => ctx.engine.queue_json().map(HostValue::String),
        HostMethod::UpcomingTrackJson => ctx.engine.upcoming_track_json().map(HostValue::String),
        HostMethod::SelectQueueIndex { index } => ctx
            .engine
            .select_queue_index(index)
            .map(|()| HostValue::Unit),
        HostMethod::Play {
            source,
            start_time_seconds,
        } => ctx
            .engine
            .play(&source, start_time_seconds)
            .map(|()| HostValue::Unit),
        HostMethod::Load {
            source,
            start_time_seconds,
        } => ctx
            .engine
            .load(&source, start_time_seconds)
            .map(|()| HostValue::Unit),
        HostMethod::Pause => ctx.engine.pause().map(|()| HostValue::Unit),
        HostMethod::SetPaused { paused } => {
            ctx.engine.set_paused(paused).map(|()| HostValue::Unit)
        }
        HostMethod::SetPauseAtTrackEnd { enabled } => ctx
            .engine
            .set_pause_at_track_end(enabled)
            .map(|()| HostValue::Unit),
        HostMethod::Stop => ctx.engine.stop().map(|()| HostValue::Unit),
        HostMethod::Next => ctx.engine.next().map(|()| HostValue::Unit),
        HostMethod::Previous => ctx.engine.previous().map(|()| HostValue::Unit),
        HostMethod::Seek { position_seconds } => {
            ctx.engine.seek(position_seconds).map(|()| HostValue::Unit)
        }
        HostMethod::SetVolume { volume } => ctx.engine.set_volume(volume).map(|()| HostValue::Unit),
        HostMethod::SetPlaybackRate { rate } => {
            ctx.engine.set_playback_rate(rate).map(|()| HostValue::Unit)
        }
        HostMethod::SetLoopRange {
            start_seconds,
            end_seconds,
        } => ctx
            .engine
            .set_loop_range(start_seconds, end_seconds)
            .map(|()| HostValue::Unit),
        HostMethod::SetPlayMode { mode } => {
            ctx.engine.set_play_mode(&mode).map(|()| HostValue::Unit)
        }
        HostMethod::PlaybackInfoJson => ctx.engine.playback_info_json().map(HostValue::String),
        HostMethod::SetDspConfig { processing } => ctx
            .engine
            .set_dsp_config(&processing)
            .map(|()| HostValue::Unit),
        HostMethod::DspConfig => ctx
            .engine
            .dsp_config()
            .map(HostValue::AudioProcessingSettings),
        HostMethod::SetDspGraph { graph } => {
            ctx.engine.set_dsp_graph(&graph).map(|()| HostValue::Unit)
        }
        HostMethod::ApplyDspState {
            revision,
            processing,
            graph,
            graph_update_mode,
            scene_id,
        } => ctx
            .engine
            .apply_dsp_state(
                revision,
                &processing,
                &graph,
                &graph_update_mode,
                scene_id.as_deref(),
            )
            .map(|()| HostValue::Unit),
        HostMethod::DspGraphStatusJson => ctx.engine.dsp_graph_status_json().map(HostValue::String),
        HostMethod::WaitDspRevision {
            target_revision,
            timeout_ms,
        } => ctx
            .engine
            .wait_dsp_revision(target_revision, Duration::from_millis(timeout_ms))
            .map(HostValue::DspGraphStatus),
        HostMethod::LoadImpulseResponse { ir_path } => ctx
            .engine
            .load_impulse_response(Path::new(&ir_path))
            .map(|()| HostValue::Unit),
        HostMethod::UnloadImpulseResponse => ctx
            .engine
            .unload_impulse_response()
            .map(|()| HostValue::Unit),
        HostMethod::ConvolverInfo => ctx.engine.convolver_info().map(HostValue::ConvolverInfo),
        HostMethod::SetVisualizationDemand { active } => ctx
            .engine
            .set_visualization_demand(active)
            .map(|()| HostValue::Unit),
        HostMethod::VisualizationDataJson { options } => ctx
            .engine
            .visualization_data_json(&options)
            .map(HostValue::String),
        HostMethod::SpectrumData { bins } => ctx.engine.spectrum_data(bins).map(HostValue::F32Vec),
        HostMethod::MetadataJson { source } => {
            ctx.engine.metadata_json(&source).map(HostValue::String)
        }
        HostMethod::DiagnosticLog {
            since_sequence,
            max_entries,
        } => ctx
            .engine
            .diagnostic_log(since_sequence, max_entries)
            .map(HostValue::DiagnosticLog),
        HostMethod::AnalyzeBpm {
            source,
            options_json,
        } => ctx
            .engine
            .analyze_bpm(&source, options_json.as_deref())
            .map(HostValue::Bpm),
        HostMethod::AnalyzeLoudness { source, options } => ctx
            .engine
            .analyze_loudness(&source, &options)
            .map(HostValue::Loudness),
        HostMethod::AnalyzeLoudnessGroup { options } => ctx
            .engine
            .analyze_loudness_group(&options)
            .map(HostValue::LoudnessGroup),
        HostMethod::SetAutoMixMode { mode } => {
            ctx.engine.set_automix_mode(&mode).map(|()| HostValue::Unit)
        }
        HostMethod::AnalyzeAutoMixJson {
            source,
            options_json,
            cancel_id,
        } => with_cancel_token(ctx, cancel_id, |tok| {
            ctx.engine
                .analyze_automix_json(&source, options_json.as_deref(), tok)
                .map(HostValue::String)
        }),
        HostMethod::SelectAutoMix { request_json } => ctx
            .engine
            .select_automix(&request_json)
            .map(HostValue::AutoMixSelection),
        HostMethod::IdentifyAutoMixSource { source, cancel_id } => {
            with_cancel_token(ctx, cancel_id, |tok| {
                ctx.engine
                    .identify_automix_source(&source, tok)
                    .map(HostValue::AutoMixSourceIdentity)
            })
        }
        HostMethod::BindBridgeAutoMixSelection { request_json } => ctx
            .engine
            .bind_bridge_automix_selection(&request_json)
            .map(HostValue::Value),
        HostMethod::PrepareAutoMix { request_json } => ctx
            .engine
            .prepare_automix(&request_json)
            .map(|()| HostValue::Unit),
        HostMethod::SubmitAutoMix { plan_id } => ctx
            .engine
            .submit_automix(plan_id)
            .map(|()| HostValue::Unit),
        HostMethod::CancelNativeAutoMix => ctx
            .engine
            .cancel_native_automix()
            .map(|()| HostValue::Unit),
        HostMethod::CancelAutoMix { cancel_id } => {
            if let Some(tok) = ctx.cancel_tokens.lock().get(&cancel_id).cloned() {
                tok.cancel();
            }
            Ok(HostValue::Unit)
        }
        HostMethod::PullBridgePcmTimeline {
            frames,
            channels_hint,
            timeline_capacity,
        } => ctx
            .engine
            .pull_bridge_pcm_timeline(frames, channels_hint, timeline_capacity)
            .map(|opt| {
                HostValue::PulledBridgePcm(opt.map(|p| {
                    PulledBridgePcmWire::from_samples(&p.pcm_samples, p.pcm_info, p.timeline_json)
                }))
            }),
        HostMethod::PullBridgeAudio { frames } => ctx.engine.pull_bridge_audio(frames).map(|p| {
            HostValue::PulledBridgeAudio(PulledBridgeAudioWire::from_bytes(&p.bytes, p.info))
        }),
        HostMethod::SetBridgeQueueControl {
            owned,
            current_entry,
            next_entry,
        } => ctx
            .engine
            .set_bridge_queue_control(owned, &current_entry, next_entry.as_deref())
            .map(|()| HostValue::Unit),
        HostMethod::CommitBridgeSourceControls => ctx
            .engine
            .commit_bridge_source_controls()
            .map(|()| HostValue::Unit),
        HostMethod::SetBridgeAutoMixMode { mode } => ctx
            .engine
            .set_bridge_auto_mix_mode(&mode)
            .map(|()| HostValue::Unit),
        HostMethod::RenderPcmSegment {
            source,
            output_path,
            start_seconds,
            end_seconds,
            virtual_pregap_seconds,
        } => Engine::render_pcm_segment_to_file(
            &source,
            Path::new(&output_path),
            start_seconds,
            end_seconds,
            virtual_pregap_seconds,
        )
        .map(|()| HostValue::Unit),
        HostMethod::SetStateEventsEnabled { enabled } => ctx
            .engine
            .set_state_events_enabled(enabled)
            .map(|()| HostValue::Unit),
        HostMethod::SetInputProviderEnabled { enabled } => {
            if ctx.mode != HostMode::Engine {
                Err(TaeError::EngineOperation(
                    "input provider is only supported in engine mode".into(),
                ))
            } else if enabled {
                ctx.engine
                    .set_input_provider(Some(Arc::new(ProxyInputProvider {
                        rpc: Arc::clone(&ctx.input_rpc),
                    })))
                    .map(|()| HostValue::Unit)
            } else {
                ctx.engine.set_input_provider(None).map(|()| HostValue::Unit)
            }
        }
        HostMethod::SetDiagnosticContext { context } => {
            Engine::set_diagnostic_context(&context).map(|()| HostValue::Unit)
        }
        HostMethod::SetDebugCapture {
            session_id,
            directory,
        } => Engine::set_debug_capture(&session_id, &directory).map(|()| HostValue::Unit),
        HostMethod::LastErrorInfo => Ok(HostValue::LastErrorInfo(ctx.engine.last_error_info())),
        HostMethod::AnalysisExecutionCount { kind } => {
            Ok(HostValue::U64(Engine::analysis_execution_count(&kind)))
        }
    };

    let deltas = if tracks_analysis {
        let after = snapshot_analysis_counts();
        diff_analysis_counts(before, after)
    } else {
        BTreeMap::new()
    };
    (result, deltas)
}

fn with_cancel_token<F>(
    ctx: &HostContext,
    cancel_id: Option<u64>,
    f: F,
) -> TaeResult<HostValue>
where
    F: FnOnce(Option<&AutoMixCancel>) -> TaeResult<HostValue>,
{
    let Some(id) = cancel_id else {
        return f(None);
    };
    let tok = Arc::new(AutoMixCancel::new(0)?);
    ctx.cancel_tokens.lock().insert(id, Arc::clone(&tok));
    let out = f(Some(&tok));
    ctx.cancel_tokens.lock().remove(&id);
    out
}

fn main() {
    mark_host_process();

    let args = match parse_args() {
        Ok(a) => a,
        Err(err) => {
            eprintln!("twilight-audio-host argument error: {err}");
            std::process::exit(64);
        }
    };

    if let Some(ppid) = args.parent_pid {
        spawn_parent_watchdog(ppid, || {
            std::process::exit(0);
        });
    }

    let (mut pipe_r, mut pipe_w) = match connect_client_pipes(&args.p2c_pipe, &args.c2p_pipe) {
        Ok(pair) => pair,
        Err(err) => {
            eprintln!("twilight-audio-host failed to connect pipes: {err}");
            std::process::exit(1);
        }
    };

    let engine = match Engine::new_in_process() {
        Ok(eng) => eng,
        Err(err) => {
            let msg = ChildToParent::FatalStartup {
                error: err.to_string(),
            };
            if let Ok(bytes) = serde_json::to_vec(&msg) {
                let _ = write_tagged_frame(
                    &mut pipe_w,
                    FRAME_TAG_JSON,
                    &bytes,
                    MAX_CONTROL_FRAME_BYTES,
                );
            }
            std::process::exit(2);
        }
    };

    let (out_tx, out_rx) = crossbeam_channel::unbounded::<(ChildToParent, usize)>();
    let writer_handle = thread::Builder::new()
        .name("tae-host-c2p-writer".into())
        .spawn(move || {
            while let Ok((msg, max_bytes)) = out_rx.recv() {
                if let Ok(bytes) = serde_json::to_vec(&msg) {
                    if write_tagged_frame(&mut pipe_w, FRAME_TAG_JSON, &bytes, max_bytes).is_err() {
                        break;
                    }
                }
            }
        })
        .expect("spawn c2p writer");

    let event_thread = if args.mode == HostMode::Engine {
        let rx = engine.subscribe_events();
        let tx = out_tx.clone();
        Some(
            thread::Builder::new()
                .name("tae-host-event-forward".into())
                .spawn(move || {
                    while let Ok(ev) = rx.recv() {
                        if tx
                            .send((
                                ChildToParent::Event {
                                    name: ev.name,
                                    payload_json: ev.payload_json,
                                },
                                MAX_CONTROL_FRAME_BYTES,
                            ))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .expect("spawn event forwarder"),
        )
    } else {
        None
    };

    let (input_out_tx, input_out_rx) = crossbeam_channel::unbounded::<ChildToParent>();
    let out_tx_input = out_tx.clone();
    let input_relay_thread = thread::Builder::new()
        .name("tae-host-input-relay".into())
        .spawn(move || {
            while let Ok(msg) = input_out_rx.recv() {
                if out_tx_input.send((msg, MAX_CONTROL_FRAME_BYTES)).is_err() {
                    break;
                }
            }
        })
        .expect("spawn input relay");

    let input_rpc = Arc::new(InputRpcClient::new(input_out_tx));
    let ctx = Arc::new(HostContext {
        engine: engine.clone(),
        mode: args.mode,
        input_rpc: Arc::clone(&input_rpc),
        cancel_tokens: Mutex::new(HashMap::new()),
    });

    // Separate fast-lane and slow-lane worker queues so Ping & fast queries are never blocked
    // behind slow metadata/BPM/loudness/output calls.
    let (fast_tx, fast_rx) = crossbeam_channel::unbounded::<(u64, HostMethod)>();
    let (slow_tx, slow_rx) = crossbeam_channel::unbounded::<(u64, HostMethod)>();
    let mut workers = Vec::new();
    for i in 0..2 {
        let rx_f = fast_rx.clone();
        let ctx_f = Arc::clone(&ctx);
        let tx_f = out_tx.clone();
        workers.push(
            thread::Builder::new()
                .name(format!("tae-host-fast-{i}"))
                .spawn(move || {
                    while let Ok((id, method)) = rx_f.recv() {
                        let max_bytes = if method.allows_large_response() {
                            MAX_LARGE_FRAME_BYTES
                        } else {
                            MAX_CONTROL_FRAME_BYTES
                        };
                        let (res, analysis_deltas) = execute_method(&ctx_f, method);
                        let _ = tx_f.send((
                            ChildToParent::Response {
                                id,
                                result: res.map_err(|e| HostErrorPayload::from_tae_error(&e)),
                                analysis_deltas,
                            },
                            max_bytes,
                        ));
                    }
                })
                .expect("spawn fast worker"),
        );
    }
    let slow_count = if args.mode == HostMode::Engine { 4 } else { 1 };
    for i in 0..slow_count {
        let rx_s = slow_rx.clone();
        let ctx_s = Arc::clone(&ctx);
        let tx_s = out_tx.clone();
        workers.push(
            thread::Builder::new()
                .name(format!("tae-host-slow-{i}"))
                .spawn(move || {
                    while let Ok((id, method)) = rx_s.recv() {
                        let max_bytes = if method.allows_large_response() {
                            MAX_LARGE_FRAME_BYTES
                        } else {
                            MAX_CONTROL_FRAME_BYTES
                        };
                        let (res, analysis_deltas) = execute_method(&ctx_s, method);
                        let _ = tx_s.send((
                            ChildToParent::Response {
                                id,
                                result: res.map_err(|e| HostErrorPayload::from_tae_error(&e)),
                                analysis_deltas,
                            },
                            max_bytes,
                        ));
                    }
                })
                .expect("spawn slow worker"),
        );
    }
    drop(fast_rx);
    drop(slow_rx);

    let _ = out_tx.send((
        ChildToParent::Ready {
            pid: std::process::id(),
            engine_version: tae::engine_version().to_string(),
        },
        MAX_CONTROL_FRAME_BYTES,
    ));

    while let Ok((tag, payload)) = read_tagged_frame(&mut pipe_r, MAX_LARGE_FRAME_BYTES) {
        match tag {
            FRAME_TAG_JSON => {
                let Ok(msg) = serde_json::from_slice::<ParentToChild>(&payload) else {
                    break;
                };
                match msg {
                    ParentToChild::Request { id, method } => {
                        if matches!(method, HostMethod::Ping) {
                            let _ = out_tx.send((
                                ChildToParent::Response {
                                    id,
                                    result: Ok(HostValue::Unit),
                                    analysis_deltas: BTreeMap::new(),
                                },
                                MAX_CONTROL_FRAME_BYTES,
                            ));
                        } else if matches!(method, HostMethod::CancelAutoMix { .. }) {
                            let _ = fast_tx.send((id, method));
                        } else if method.is_slow() {
                            let _ = slow_tx.send((id, method));
                        } else {
                            let _ = fast_tx.send((id, method));
                        }
                    }
                    ParentToChild::InputResponse { id, result } => {
                        input_rpc.complete_json(id, result);
                    }
                    ParentToChild::Shutdown => {
                        break;
                    }
                }
            }
            FRAME_TAG_INPUT_READ_RESPONSE => {
                if let Ok((id, code, bytes)) = decode_input_read_response(&payload) {
                    input_rpc.complete_read(id, code, bytes.to_vec());
                }
            }
            _ => break,
        }
    }

    input_rpc.close_all();
    drop(fast_tx);
    drop(slow_tx);
    let _ = ctx.engine.stop();
    let _ = ctx.engine.set_input_provider(None);
    for w in workers {
        let _ = w.join();
    }
    drop(ctx);
    drop(input_rpc);
    drop(engine);
    drop(out_tx);
    let _ = input_relay_thread.join();
    if let Some(et) = event_thread {
        let _ = et.join();
    }
    let _ = writer_handle.join();
}
