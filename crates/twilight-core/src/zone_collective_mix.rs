//! One analysis job per queue pair; cancellation is fenced to its own decoder instances.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use tae::automix::{AutoMixPipelineOutcome, AutoMixPrepareContext, TwilightAutoMixCoordinator};

pub(super) struct Job {
    coord: Option<Arc<TwilightAutoMixCoordinator>>,
    cancel: Arc<AtomicBool>,
    followers: Vec<tae::Engine>,
    status: Arc<SyncMutex<(String, String)>>,
    result: Option<std::sync::mpsc::Receiver<tae::TaeResult<AutoMixPipelineOutcome>>>,
    locale: crate::i18n::AppLocale,
    pub submitted: Option<twilight_bridge::BridgeAutoMixPlan>,
    pub fallback: bool,
    pub strategy: String,
    pub duration_seconds: f64,
    pub stem_enhanced: bool,
}

pub(super) fn ready_to_start(
    members: &[Arc<ZoneSyncMemberOutput>],
    win: &zone_transitions::Window,
) -> bool {
    let (Some(current), Some(next)) = (win.items.first(), win.items.get(1)) else {
        return false;
    };
    let mut infos = Vec::with_capacity(members.len());
    for m in members {
        let Ok(engine) = m.native_engine() else {
            return false;
        };
        let Ok(info) = engine.playback_info() else {
            return false;
        };
        if !info.preload_ready || info.source != current.source {
            return false;
        }
        let upcoming_ok = info.upcoming_track.as_ref().is_some_and(|u| {
            u.id == next.id
                && u.source == next.source
                && (next.queue_entry_id.is_none() || u.queue_entry_id == next.queue_entry_id)
        });
        if !upcoming_ok {
            return false;
        }
        if !m
            .source_timeline()
            .is_some_and(|t| current.queue_entry_id.as_deref().is_none_or(|id| t.entry_id == id))
        {
            return false;
        }
        infos.push(info);
    }
    let Some(first) = infos.first() else {
        return false;
    };
    let cur_dur = if first.duration.is_finite() && first.duration > 0.0 {
        first.duration
    } else {
        current.duration_seconds.unwrap_or(0.0)
    };
    let nxt_dur = first
        .upcoming_track
        .as_ref()
        .and_then(|u| u.duration_seconds)
        .filter(|d| d.is_finite() && *d > 0.0)
        .or_else(|| next.duration_seconds.filter(|d| d.is_finite() && *d > 0.0))
        .unwrap_or(0.0);
    if !cur_dur.is_finite() || cur_dur <= 0.0 || !nxt_dur.is_finite() || nxt_dur <= 0.0 {
        return false;
    }
    for info in &infos {
        if info.duration.is_finite()
            && info.duration > 0.0
            && (info.duration - cur_dur).abs() > 0.021
        {
            return false;
        }
        if let Some(d) = info
            .upcoming_track
            .as_ref()
            .and_then(|u| u.duration_seconds)
            .filter(|d| d.is_finite() && *d > 0.0)
            && (d - nxt_dur).abs() > 0.021
        {
            return false;
        }
    }
    true
}

impl Job {
    pub fn degraded(reason: &str) -> Self {
        Self {
            coord: None,
            cancel: Arc::new(AtomicBool::new(true)),
            followers: Vec::new(),
            status: Arc::new(SyncMutex::new(("degraded".into(), reason.into()))),
            result: None,
            submitted: None,
            fallback: true,
            strategy: String::new(),
            duration_seconds: 0.0,
            stem_enhanced: false,
            locale: crate::i18n::AppLocale::ZhCn,
        }
    }

    pub fn start(
        rt: &TwilightRuntime,
        members: &[Arc<ZoneSyncMemberOutput>],
        win: &zone_transitions::Window,
        mode: GroupAutoMixMode,
    ) -> CoreResult<Self> {
        let locale = rt.app().resolved_locale();
        let engines = members
            .iter()
            .map(|m| m.native_engine().map(|e| (*e).clone()))
            .collect::<CoreResult<Vec<_>>>()?;
        let (leader, others) = engines
            .split_first()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "没有组输出",
                    "No group outputs",
                ))
            })?;

        let mut playback = leader.playback_info()?;
        let mut max_pos = playback.position;
        for (m, e) in members.iter().zip(&engines) {
            let info = e.playback_info()?;
            let dsp_lead = e
                .dsp_graph_status()
                .ok()
                .filter(|d| d.latency_sample_rate > 0)
                .map_or(0.0, |d| {
                    d.total_latency_frames as f64 / f64::from(d.latency_sample_rate)
                });
            let tl_pos = m.source_timeline().map_or(info.position, |t| {
                t.position_frames as f64 / f64::from(t.sample_rate.max(1))
            });
            max_pos = max_pos.max(info.position).max(tl_pos + dsp_lead);
        }
        playback.position = max_pos;
        if (!playback.duration.is_finite() || playback.duration <= 0.0)
            && let Some(dur) = win.items[0].duration_seconds.filter(|d| d.is_finite() && *d > 0.0)
        {
            playback.duration = dur;
        }

        let mut current = win.items[0].clone();
        if playback.duration.is_finite()
            && playback.duration > 0.0
            && current.duration_seconds.is_none_or(|d| !d.is_finite() || d <= 0.0)
        {
            current.duration_seconds = Some(playback.duration);
            current.duration_ms = current
                .duration_ms
                .or_else(|| Some((playback.duration * 1_000.0).round() as u64));
        }

        let mut next = win.items[1].clone();
        if let Some(upcoming) = playback
            .upcoming_track
            .as_ref()
            .filter(|u| u.id == next.id && u.source == next.source)
        {
            if let Some(dur) = upcoming.duration_seconds.filter(|d| d.is_finite() && *d > 0.0) {
                next.duration_seconds = Some(dur);
                next.duration_ms = upcoming
                    .duration_ms
                    .or_else(|| Some((dur * 1_000.0).round() as u64));
            }
            if upcoming.cue_start_seconds.is_some() {
                next.cue_start_seconds = upcoming.cue_start_seconds;
            }
            if upcoming.cue_end_seconds.is_some() {
                next.cue_end_seconds = upcoming.cue_end_seconds;
            }
        }

        let allow_stems = crate::playback::normalize_stem_mode(
            &rt.app().settings().snapshot().auto_mix_stem_mode,
        ) != "off";
        let ctx = AutoMixPrepareContext {
            mode: mode.to_tae(),
            current,
            next,
            playback,
            allow_stem_enhancement: allow_stems,
            allow_source_uris: false,
            background_analysis: false,
        };
        let coord = rt.app().playback().group_automix_coordinator(leader.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(SyncMutex::new(("preparing".into(), String::new())));
        let (tx, result) = std::sync::mpsc::channel();
        let (c, flag, others2, status) = (
            coord.clone(),
            cancel.clone(),
            others.to_vec(),
            state.clone(),
        );
        tokio::task::spawn_blocking(move || {
            let out = c.prepare_group(
                &ctx,
                Some(Arc::new(move |phase, reason| {
                    *status.lock() = (phase.into(), reason.into())
                })),
                flag,
                &others2,
            );
            let _ = tx.send(out);
        });
        Ok(Self {
            coord: Some(coord),
            cancel,
            followers: others.to_vec(),
            status: state,
            result: Some(result),
            locale,
            submitted: None,
            fallback: false,
            strategy: String::new(),
            duration_seconds: 0.0,
            stem_enhanced: false,
        })
    }
    pub fn fall_back(&mut self, reason: &str) {
        if self.fallback || self.submitted.is_some() {
            return;
        }
        self.cancel.store(true, Ordering::Release);
        if let Some(ref coord) = self.coord {
            coord.cancel_active();
        }
        for e in &self.followers {
            let _ = e.cancel_native_automix();
        }
        self.fallback = true;
        *self.status.lock() = ("degraded".into(), reason.into());
    }
    pub fn observe(&mut self) -> CoreResult<()> {
        if self.submitted.is_some() || self.fallback {
            return Ok(());
        }
        let Some(ref result) = self.result else {
            return Ok(());
        };
        match result.try_recv() {
            Ok(Ok(out)) => {
                let plan: twilight_bridge::BridgeAutoMixPlan = serde_json::from_value(
                    out.selection.shared_plan.ok_or_else(|| {
                        CoreError::Conflict(
                            crate::i18n::pick(
                                self.locale,
                                "同步组未收到原生共享方案",
                                "Sync group did not receive a native shared plan",
                            )
                            .into(),
                        )
                    })?,
                )?;
                self.strategy = out.selection.strategy;
                self.duration_seconds = if plan.sample_rate > 0 {
                    plan.output_frames / f64::from(plan.sample_rate)
                } else {
                    0.0
                };
                self.stem_enhanced = out.stem_enhanced;
                self.submitted = Some(plan);
                *self.status.lock() = ("ready".into(), String::new());
            }
            Ok(Err(e)) => {
                let why = match &e {
                    tae::TaeError::EngineOperation(reason) => reason.clone(),
                    _ => e.to_string(),
                };
                if why == "group_partial_commit" {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            self.locale,
                            "已有成员提交而其他成员拒绝；全组已停止",
                            "One member committed while another rejected; sync group stopped",
                        )
                        .into(),
                    ));
                }
                self.fallback = true;
                *self.status.lock() = ("degraded".into(), why);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(_) => {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        self.locale,
                        "AutoMix 分析任务已退出",
                        "AutoMix analysis task exited",
                    )
                    .into(),
                ));
            }
        }
        Ok(())
    }
    pub fn status(&self) -> (String, String) {
        self.status.lock().clone()
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(ref coord) = self.coord {
            coord.cancel_active();
        }
        for e in &self.followers {
            let _ = e.cancel_native_automix();
        }
    }
}
