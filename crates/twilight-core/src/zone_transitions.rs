//! Group queue windows are bound by SQLite occurrence, not file name. Native preload
//! can promote before the DAC presents the boundary; the visible cursor must wait for both.
use super::*;
use std::ops::{Deref, DerefMut};
use twilight_bridge::{BridgeSourceTimeline, SyncGroupEngineState};
use twilight_db::TwilightDb;

#[derive(Clone)]
pub(super) struct Window {
    pub id: String,
    pub index: usize,
    pub items: Vec<tae::QueueItem>,
}
impl Window {
    pub fn read(db: &TwilightDb, id: &str, index: usize) -> CoreResult<Self> {
        Self::read_for(db, id, index, crate::i18n::AppLocale::ZhCn)
    }

    pub fn read_for(
        db: &TwilightDb,
        id: &str,
        index: usize,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Self> {
        let page = read_queue_page(db, id, index, 2)?;
        if page.items.is_empty() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "同步组当前曲目已经不在队列中",
                    "Current sync group track is no longer in the queue",
                )
                .into(),
            ));
        }
        let items = page
            .items
            .iter()
            .map(|v| {
                let mut q = crate::playback::build_tae_queue_item(db, v);
                q.logical_queue_end = Some(v.position + 1 == page.queue.total);
                q
            })
            .collect();
        Ok(Self {
            id: id.into(),
            index,
            items,
        })
    }
    fn occurrence(&self, n: usize) -> Option<&str> {
        self.items.get(n)?.queue_entry_id.as_deref()
    }
}

pub(crate) struct GroupPlaybackRun {
    pub(super) engine: SyncGroupEngine,
    members: Vec<Arc<ZoneSyncMemberOutput>>,
    window: Window,
    serial: Option<Vec<(u64, u64, u64)>>,
    advanced: bool,
    mix: Option<zone_collective_mix::Job>,
    origin: f64,
    position_offset: f64,
    mode: GroupAutoMixMode,
}
impl Deref for GroupPlaybackRun {
    type Target = SyncGroupEngine;
    fn deref(&self) -> &Self::Target {
        &self.engine
    }
}
impl DerefMut for GroupPlaybackRun {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.engine
    }
}
impl GroupPlaybackRun {
    pub(super) fn signal_engines(&self)->Vec<(String,Arc<tae::Engine>)>{self.members.iter().filter_map(|m|m.native_engine().ok().map(|e|(m.zone_id().to_string(),e))).collect()}
    pub(super) fn new(
        engine: SyncGroupEngine,
        members: Vec<Arc<ZoneSyncMemberOutput>>,
        window: Window,
        origin: f64,
        mode: GroupAutoMixMode,
    ) -> Self {
        Self {
            engine,
            members,
            window,
            origin,
            position_offset: 0.,
            serial: None,
            advanced: false,
            mix: None,
            mode,
        }
    }
    pub(crate) async fn pause(&mut self) -> twilight_bridge::BridgeResult<()> {
        self.mix.take();
        self.engine.set_submitted_automix(None);
        self.engine.pause().await
    }
    pub(super) fn mix_status(&self) -> (String, String) {
        if self.mode == GroupAutoMixMode::Off {
            return ("off".into(), String::new());
        }
        if let Some(j) = &self.mix {
            let (mut phase, why) = j.status();
            if let Some(ref plan) = j.submitted {
                let expected_boundary_secs = self.position_offset - self.origin
                    + (plan.current_start_frame + plan.output_frames)
                        / f64::from(plan.sample_rate.max(1));
                let any_mixing = self.members.iter().enumerate().any(|(i, m)| {
                    let info = m
                        .native_engine()
                        .ok()
                        .and_then(|e| e.playback_info().ok());
                    let tl = m.source_timeline();
                    info.is_some_and(|p| {
                        p.auto_mix_state == "mixing"
                            || p.auto_mix_state == "completed"
                            || (p.auto_mix_state == "degraded"
                                && (p.auto_mix_reason == "transition_completed"
                                    || (p.auto_mix_reason == "next_source_changed"
                                        && self
                                            .serial
                                            .as_ref()
                                            .and_then(|s| s.get(i))
                                            .is_some_and(|&(epoch, generation, serial)| {
                                                tl.as_ref().is_some_and(|t| {
                                                    t.epoch == epoch
                                                        && t.generation == generation
                                                        && t.transition_serial == serial + 1
                                                        && t.entry_id == plan.next_entry_id
                                                        && ((t.transition_frame as f64
                                                            / f64::from(t.sample_rate))
                                                            - expected_boundary_secs)
                                                            .abs()
                                                            <= 0.001
                                                })
                                            }))))
                    })
                });
                if any_mixing {
                    phase = "mixing".into();
                }
            }
            return (phase, why);
        }
        if self.window.items.len() < 2 {
            ("off".into(), "no_next_track".into())
        } else {
            ("preparing".into(), String::new())
        }
    }
    pub(super) fn mix_telemetry(&self) -> (String, f64, bool) {
        if let Some(ref j) = self.mix {
            (j.strategy.clone(), j.duration_seconds, j.stem_enhanced)
        } else {
            (String::new(), 0.0, false)
        }
    }
    pub(super) async fn drive(
        &mut self,
        rt: &TwilightRuntime,
    ) -> CoreResult<(SyncGroupEngineState, Option<usize>)> {
        let mut state = self.engine.tick(monotonic_ms()).await?.clone();
        let mut changed = None;
        if state.phase == SyncGroupPhase::Playing {
            match self.check_boundary(rt).await {
                Ok(index) => changed = index,
                Err(e) => {
                    self.mix.take();
                    self.engine.set_submitted_automix(None);
                    let _ = self.engine.pause().await;
                    return Err(e);
                }
            }
        }
        if let Some(ref mut pos) = state.source_position {
            *pos = (*pos - self.position_offset).max(0.);
        }
        Ok((state, changed))
    }
    async fn check_boundary(&mut self, rt: &TwilightRuntime) -> CoreResult<Option<usize>> {
        let locale = rt.app().resolved_locale();
        for m in &self.members {
            let e = m.native_engine()?;
            let graph = e.dsp_graph_status()?;
            if matches!(graph.apply_state.as_deref(), Some("failed"))
                || graph.compile_state == "failed"
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "组成员 DSP 应用失败；全部输出已暂停",
                        "Group member DSP apply failed; all outputs paused",
                    )
                    .into(),
                ));
            }
            let live_delay_ms = if graph.total_latency_frames == 0 {
                0.0
            } else if graph.latency_sample_rate > 0 {
                graph.total_latency_frames as f64 * 1000.0 / f64::from(graph.latency_sample_rate)
            } else {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "成员 DSP 未报告时延采样率",
                        "Member DSP did not report latency sample rate",
                    )
                    .into(),
                ));
            };
            if let Some(init_delay) = m.initial_dsp_delay_ms()
                && (live_delay_ms - init_delay).abs() > 0.01
            {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "组成员 DSP 时延变化；已暂停同步组",
                        "Group member DSP latency changed; sync group paused",
                    )
                    .into(),
                ));
            }
        }
        let Some(next) = self.window.occurrence(1).map(str::to_owned) else {
            return Ok(None);
        };
        let current = self
            .window
            .occurrence(0)
            .ok_or_else(|| {
                CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "当前 occurrence 缺失",
                        "Current occurrence is missing",
                    )
                    .into(),
                )
            })?;
        let Some(reads) = self
            .members
            .iter()
            .map(|m| m.source_timeline())
            .collect::<Option<Vec<BridgeSourceTimeline>>>()
        else {
            return Ok(None);
        };
        if self.serial.is_none() {
            if reads.iter().any(|t| t.entry_id != current) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "原生时间线没有绑定到当前曲目",
                        "Native timeline is not bound to current track",
                    )
                    .into(),
                ));
            }
            self.serial = Some(
                reads
                    .iter()
                    .map(|t| (t.epoch, t.generation, t.transition_serial))
                    .collect(),
            );
        }
        let initial = self.serial.as_ref().unwrap();
        let item_dur = self.window.items[0]
            .duration_seconds
            .filter(|d| d.is_finite() && *d > 0.0)
            .or_else(|| {
                self.members[0]
                    .native_engine()
                    .ok()
                    .and_then(|e| e.playback_info().ok())
                    .map(|p| p.duration)
                    .filter(|d| d.is_finite() && *d > 0.0)
            })
            .unwrap_or(0.0);
        let max_pos = reads
            .iter()
            .map(|t| t.position_frames as f64 / f64::from(t.sample_rate))
            .fold(0.0, f64::max);
        if self.mode != GroupAutoMixMode::Off {
            if self.mix.is_none() {
                if zone_collective_mix::ready_to_start(&self.members, &self.window) {
                    self.mix = Some(zone_collective_mix::Job::start(
                        rt,
                        &self.members,
                        &self.window,
                        self.mode,
                    )?);
                } else if item_dur > 0.0 && item_dur - max_pos <= 2.0 {
                    self.mix = Some(zone_collective_mix::Job::degraded(
                        "preparation_missed_boundary",
                    ));
                }
            }
            if let Some(j) = self.mix.as_mut() {
                j.observe()?;
                if item_dur > 0.0 && item_dur - max_pos <= 2.0 {
                    j.fall_back("preparation_missed_boundary");
                }
                if let Some(ref plan) = j.submitted {
                    if self.engine.submitted_automix().is_none() {
                        self.engine.set_submitted_automix(Some(plan.clone()));
                    }
                    self.advanced = true;
                    let expected_boundary_secs = self.position_offset - self.origin
                        + (plan.current_start_frame + plan.output_frames)
                            / f64::from(plan.sample_rate.max(1));
                    for (i, (m, t)) in self.members.iter().zip(&reads).enumerate() {
                        let info = m.native_engine()?.playback_info()?;
                        let retired_ok = info.auto_mix_state == "degraded"
                            && (info.auto_mix_reason == "transition_completed"
                                || (info.auto_mix_reason == "next_source_changed"
                                    && t.epoch == initial[i].0
                                    && t.generation == initial[i].1
                                    && t.transition_serial == initial[i].2 + 1
                                    && t.entry_id == plan.next_entry_id
                                    && ((t.transition_frame as f64 / f64::from(t.sample_rate))
                                        - expected_boundary_secs)
                                        .abs()
                                        <= 0.001));
                        if info.auto_mix_mode == "off"
                            || info.auto_mix_state == "off"
                            || (info.auto_mix_state == "degraded" && !retired_ok)
                        {
                            let why = if info.auto_mix_reason.is_empty() {
                                "group_native_preparation_failed".to_string()
                            } else {
                                info.auto_mix_reason
                            };
                            return Err(CoreError::Conflict(match locale {
                                crate::i18n::AppLocale::ZhCn => {
                                    format!("同步组 AutoMix 已提交后失效：{why}")
                                }
                                crate::i18n::AppLocale::EnUs => {
                                    format!("Sync group AutoMix became invalid after commit: {why}")
                                }
                            }));
                        }
                    }
                }
            }
        }
        let mut promoted = 0;
        let mut boundaries = Vec::new();
        let mut offsets = Vec::new();
        let submitted_plan = self.mix.as_ref().and_then(|j| j.submitted.as_ref());
        for (t, &(epoch, generation, serial)) in reads.iter().zip(initial) {
            if t.epoch != epoch || t.generation != generation {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "成员时间线在衔接期间被重置",
                        "Member timeline was reset during transition",
                    )
                    .into(),
                ));
            }
            if t.transition_serial == serial && t.entry_id == current {
                continue;
            }
            if !self.advanced || t.transition_serial != serial + 1 || t.entry_id != next {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "成员未经共同授权切换了曲目",
                        "Member switched tracks without mutual authorization",
                    )
                    .into(),
                ));
            }
            promoted += 1;
            let boundary = t.transition_frame as f64 / f64::from(t.sample_rate);
            boundaries.push(boundary);
            let offset = if let Some(plan) = submitted_plan {
                boundary - plan.next_end_frame / f64::from(plan.sample_rate.max(1))
            } else {
                (t.frames as f64 - t.position_frames as f64) / f64::from(t.sample_rate)
            };
            offsets.push(offset);
        }
        if let Some(plan) = submitted_plan
            && promoted < self.members.len()
        {
            let expected_boundary_secs = self.position_offset - self.origin
                + (plan.current_start_frame + plan.output_frames)
                    / f64::from(plan.sample_rate.max(1));
            if self.members.iter().all(|m| {
                m.presented_seconds()
                    .is_some_and(|p| p >= self.origin + expected_boundary_secs + 0.1)
            }) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "组成员没有在共同 AutoMix 边界完成推进，全部输出已暂停",
                        "Group members did not advance at the shared AutoMix boundary; all outputs paused",
                    )
                    .into(),
                ));
            }
        }
        if promoted > 0 {
            if promoted != self.members.len() {
                let min_b = boundaries.iter().copied().fold(f64::INFINITY, f64::min);
                if self
                    .members
                    .iter()
                    .all(|m| m.presented_seconds().is_some_and(|p| p >= self.origin + min_b + 0.1))
                {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "组成员未共同到达切曲边界，全部输出已暂停",
                            "Group members did not reach the track transition boundary together; all outputs paused",
                        )
                        .into(),
                    ));
                }
                return Ok(None);
            }
            let spread = |v: &[f64]| {
                v.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                    - v.iter().copied().fold(f64::INFINITY, f64::min)
            };
            if spread(&boundaries) > 0.001 || spread(&offsets) > 0.001 {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "各成员原生衔接边界相差超过 1 ms",
                        "Member native transition boundaries diverged by more than 1 ms",
                    )
                    .into(),
                ));
            }
            if self
                .members
                .iter()
                .zip(&boundaries)
                .any(|(m, b)| !m.presented_seconds().is_some_and(|p| p >= self.origin + b))
            {
                return Ok(None);
            }
            if let Some(plan) = self.mix.as_ref().and_then(|j| j.submitted.as_ref()) {
                let expected = self.position_offset - self.origin
                    + (plan.current_start_frame + plan.output_frames)
                        / f64::from(plan.sample_rate.max(1));
                if boundaries.iter().any(|b| (b - expected).abs() > 0.001) {
                    return Err(CoreError::Conflict(
                        crate::i18n::pick(
                            locale,
                            "组成员切换位置与共同 AutoMix 方案不一致",
                            "Group member transition position mismatched the shared AutoMix plan",
                        )
                        .into(),
                    ));
                }
            }
            let following = Window::read_for(
                rt.app().db(),
                &self.window.id,
                self.window.index + 1,
                locale,
            )?;
            if following.occurrence(0) != Some(next.as_str()) {
                return Err(CoreError::Conflict(
                    crate::i18n::pick(
                        locale,
                        "组队列在原生切换时发生改变",
                        "Group queue changed during native transition",
                    )
                    .into(),
                ));
            }
            for m in &self.members {
                m.rebind(&self.window.items[1], &following.items).await?;
            }
            self.position_offset = self.origin + offsets[0];
            self.engine.set_source_time_offset_secs(self.position_offset);
            self.engine.set_submitted_automix(None);
            self.mix.take();
            self.window = following;
            self.advanced = false;
            self.serial = Some(
                reads
                    .iter()
                    .map(|t| (t.epoch, t.generation, t.transition_serial))
                    .collect(),
            );
            return Ok(Some(self.window.index));
        }
        let end = item_dur;
        if (self.mode == GroupAutoMixMode::Off || self.mix.as_ref().is_some_and(|j| j.fallback))
            && !self.advanced
            && reads.iter().all(|t| {
                t.advance_ready && end - t.position_frames as f64 / f64::from(t.sample_rate) >= 0.75
            })
        {
            self.engine.advance_gapless(current, &next).await?;
            self.advanced = true;
        }
        Ok(None)
    }
}
