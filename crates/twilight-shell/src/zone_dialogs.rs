//! All 6 Zone & SyncGroup modal dialogs, Electron `zoneDialogRules.ts` validation rules,
//! and extended detail models for `ZonesPageView` (M5b F20).

use std::collections::{BTreeMap, BTreeSet};

use gpui::prelude::*;
use gpui::{AnyElement, App, Div, ElementId, FontWeight, SharedString, Window, div, px, rgb, rgba};
use serde::{Deserialize, Serialize};
use twilight_theme::ThemeIconSlot;
use twilight_ui::{
    ActiveLocaleState, BohrButtonSize, BohrButtonVariant, BohrInput, BohrSlider,
    BohrSwitch, ThemeIcon, UiLocale, l,
};

use super::{
    HubBadgeTone, HubPalette, ZonesAction, ZonesActions, ZonesPageModel, hub_badge, hub_banner,
    make_focus_handle, render_secret_input,
};

pub const ZONE_MAX_LIMIT: usize = 4;
pub const ZONE_GROUP_MIN_MEMBERS: usize = 2;
pub const ZONE_GROUP_MAX_MEMBERS: usize = ZONE_MAX_LIMIT;
pub const ZONE_DOWNSTREAM_DELAY_MIN_MS: u16 = 0;
pub const ZONE_DOWNSTREAM_DELAY_MAX_MS: u16 = 250;
pub const ZONE_NAME_MAX_CHARS: usize = 80;
pub const ZONE_NAME_SUGGESTIONS: &[&str] = &["书房", "客厅", "卧室", "厨房", "餐厅", "阳台"];
pub const ZONE_NAME_SUGGESTIONS_EN: &[&str] = &[
    "Study",
    "Living Room",
    "Bedroom",
    "Kitchen",
    "Dining Room",
    "Balcony",
];
pub const INVALID_BRIDGE_INVITATION_MSG: &str = "输出桥邀请无效，请复制完整邀请";
pub const INVALID_BRIDGE_INVITATION_MSG_EN: &str =
    "Invalid bridge invitation; please copy the full invitation";

pub fn zone_name_suggestions_for(locale: UiLocale) -> &'static [&'static str] {
    if locale.is_en() {
        ZONE_NAME_SUGGESTIONS_EN
    } else {
        ZONE_NAME_SUGGESTIONS
    }
}

pub fn invalid_bridge_invitation_msg(locale: UiLocale) -> &'static str {
    l(
        locale,
        INVALID_BRIDGE_INVITATION_MSG,
        INVALID_BRIDGE_INVITATION_MSG_EN,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ZoneSignalToneKind {
    Exact,
    Adapted,
    Enhanced,
    Fault,
    #[default]
    Idle,
}

impl ZoneSignalToneKind {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Exact, UiLocale::EnUs) => "Lossless Direct",
            (Self::Exact, UiLocale::ZhCn) => "直通无损",
            (Self::Adapted, UiLocale::EnUs) => "Format Adapted",
            (Self::Adapted, UiLocale::ZhCn) => "格式适配",
            (Self::Enhanced, UiLocale::EnUs) => "DSP Enhanced",
            (Self::Enhanced, UiLocale::ZhCn) => "数字增强",
            (Self::Fault, UiLocale::EnUs) => "Signal Fault",
            (Self::Fault, UiLocale::ZhCn) => "链路异常",
            (Self::Idle, UiLocale::EnUs) => "Idle",
            (Self::Idle, UiLocale::ZhCn) => "待机空闲",
        }
    }

    pub(super) const fn badge_tone(self) -> HubBadgeTone {
        match self {
            Self::Exact => HubBadgeTone::Success,
            Self::Adapted => HubBadgeTone::Info,
            Self::Enhanced => HubBadgeTone::Warning,
            Self::Fault => HubBadgeTone::Danger,
            Self::Idle => HubBadgeTone::Neutral,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneSignalNodeModel {
    pub id: String,
    pub stage_id: String,
    pub stage_label: String,
    pub label: String,
    pub value: String,
    pub tone: ZoneSignalToneKind,
    #[serde(default)]
    pub detail: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneSignalPathModel {
    pub zone_id: String,
    pub owner_name: String,
    pub verdict_label: String,
    pub verdict_tone: ZoneSignalToneKind,
    #[serde(default)]
    pub nodes: Vec<ZoneSignalNodeModel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneQueueItemModel {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneDspModel {
    pub dsp_enabled: bool,
    pub direct_mode: bool,
    pub eq_enabled: bool,
    pub eq_preamp_db: f32,
    pub loudnorm_enabled: bool,
    pub crossfeed_enabled: bool,
    pub limiter_enabled: bool,
    #[serde(default)]
    pub eq_mode: String,
    #[serde(default)]
    pub eq_band_count: usize,
    #[serde(default)]
    pub scenes: Vec<ZoneDspSceneModel>,
    #[serde(default)]
    pub active_scene_id: Option<String>,
    #[serde(default)]
    pub pinned_scene_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct ZoneDspSceneModel { pub id:String,pub name:String,pub enabled:bool }

impl Default for ZoneDspModel {
    fn default() -> Self {
        Self {
            dsp_enabled: true,
            direct_mode: false,
            eq_enabled: false,
            eq_preamp_db: 0.0,
            loudnorm_enabled: false,
            crossfeed_enabled: false,
            limiter_enabled: true,
            eq_mode: "graphic".into(),
            eq_band_count: 0,
            scenes: Vec::new(),
            active_scene_id: None,
            pinned_scene_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZoneDetailModel {
    pub peer_uri_configured: bool,
    pub adaptive_supported: bool,
    pub queue_total: usize,
    pub queue_index: Option<usize>,
    #[serde(default)]
    pub queue_items: Vec<ZoneQueueItemModel>,
    pub signal_path: Option<ZoneSignalPathModel>,
    #[serde(default)]
    pub dsp: ZoneDspModel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupDetailModel {
    pub automix_mode: String,
    pub automix_available: bool,
    pub inspected_member_id: Option<String>,
    pub queue_total: usize,
    pub queue_index: Option<usize>,
    #[serde(default)]
    pub queue_items: Vec<ZoneQueueItemModel>,
    pub signal_path: Option<ZoneSignalPathModel>,
}

impl Default for SyncGroupDetailModel {
    fn default() -> Self {
        Self {
            automix_mode: "off".to_string(),
            automix_available: true,
            inspected_member_id: None,
            queue_total: 0,
            queue_index: None,
            queue_items: Vec::new(),
            signal_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CastDeviceModel {
    pub usn: String,
    pub friendly_name: String,
    pub protocol: String,
    pub location: String,
    pub manufacturer: String,
    pub model_name: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub active: bool,
}

/// Request discriminator for opening any of the 6 Zone/SyncGroup dialogs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ZoneDialogOpen {
    Create,
    Connect(String),
    Remove(String),
    Handoff(String),
    ComposeGroup,
    DissolveGroup(String),
}

/// Live UI state for all 6 Zone/SyncGroup modal dialogs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ZoneDialogState {
    Create {
        name_input: String,
        invitation_input: String,
        attempted: bool,
        error: Option<String>,
    },
    Connect {
        zone_id: String,
        invitation_input: String,
        attempted: bool,
        error: Option<String>,
    },
    Remove {
        zone_id: String,
        error: Option<String>,
    },
    Handoff {
        source_id: String,
        target_id: Option<String>,
        replace_confirmed: bool,
        resume_playback: bool,
        error: Option<String>,
    },
    ComposeGroup {
        name_input: String,
        selected_member_ids: Vec<String>,
        delays_ms: BTreeMap<String, u16>,
        source_zone_id: Option<String>,
        error: Option<String>,
    },
    DissolveGroup {
        group_id: String,
        error: Option<String>,
    },
}

// ---------------------------------------------------------------------------
// Pure validation rules (100% parity with Electron `zoneDialogRules.ts`)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeInvitationPreview {
    pub valid: bool,
    pub host_port: Option<String>,
    pub short_fingerprint: Option<String>,
    pub error: Option<String>,
}

pub fn short_fingerprint(fp: &str) -> String {
    let clean = fp.trim().to_ascii_lowercase();
    if clean.len() <= 12 {
        return clean;
    }
    format!("{} {} … {}", &clean[..4], &clean[4..8], &clean[clean.len() - 4..])
}

pub fn parse_bridge_invitation_preview(raw: &str) -> BridgeInvitationPreview {
    parse_bridge_invitation_preview_for(raw, UiLocale::ZhCn)
}

pub fn parse_bridge_invitation_preview_for(raw: &str, locale: UiLocale) -> BridgeInvitationPreview {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return BridgeInvitationPreview {
            valid: false,
            host_port: None,
            short_fingerprint: None,
            error: None,
        };
    }
    match twilight_core::twilight_bridge::BridgeUri::parse(trimmed) {
        Ok(uri) => {
            let host_fmt = if uri.host.contains(':') {
                format!("[{}]:{}", uri.host, uri.port)
            } else {
                format!("{}:{}", uri.host, uri.port)
            };
            BridgeInvitationPreview {
                valid: true,
                host_port: Some(host_fmt),
                short_fingerprint: Some(short_fingerprint(&uri.fingerprint)),
                error: None,
            }
        }
        Err(_) => BridgeInvitationPreview {
            valid: false,
            host_port: None,
            short_fingerprint: None,
            error: Some(invalid_bridge_invitation_msg(locale).to_string()),
        },
    }
}

pub fn zone_create_blocked_reason(count: usize, limit: usize) -> Option<String> {
    zone_create_blocked_reason_for(count, limit, UiLocale::ZhCn)
}

pub fn zone_create_blocked_reason_for(
    count: usize,
    limit: usize,
    locale: UiLocale,
) -> Option<String> {
    if count >= limit {
        Some(if locale.is_en() {
            format!("Reached the limit of {limit} zones. Remove a zone first.")
        } else {
            format!("已达到 {limit} 个声区的上限，请先移除一个声区")
        })
    } else {
        None
    }
}

pub fn validate_zone_name(name: &str, taken_names: &[String]) -> Option<String> {
    validate_zone_name_for(name, taken_names, UiLocale::ZhCn)
}

pub fn validate_zone_name_for(
    name: &str,
    taken_names: &[String],
    locale: UiLocale,
) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Some(l(locale, "请输入声区名称", "Please enter a zone name").to_string());
    }
    if trimmed.chars().count() > ZONE_NAME_MAX_CHARS {
        return Some(if locale.is_en() {
            format!("Zone name can be at most {ZONE_NAME_MAX_CHARS} characters")
        } else {
            format!("声区名称最多 {ZONE_NAME_MAX_CHARS} 个字符")
        });
    }
    if trimmed.contains('\0') {
        return Some(l(locale, "声区名称包含无效字符", "Zone name contains invalid characters").to_string());
    }
    if taken_names.iter().any(|existing| existing.trim() == trimmed) {
        return Some(
            l(
                locale,
                "已有同名声区，换一个名字以便区分",
                "A zone with this name already exists; choose a different name",
            )
            .to_string(),
        );
    }
    None
}

pub fn zone_remove_blocked_reason(zone_id: &str, group_id: Option<&str>) -> Option<String> {
    zone_remove_blocked_reason_for(zone_id, group_id, UiLocale::ZhCn)
}

pub fn zone_remove_blocked_reason_for(
    zone_id: &str,
    group_id: Option<&str>,
    locale: UiLocale,
) -> Option<String> {
    if zone_id == "local" {
        return Some(l(locale, "本机声区不能移除", "The local zone cannot be removed").to_string());
    }
    if group_id.is_some() {
        return Some(
            l(
                locale,
                "该声区在同步组中，请先解除编组",
                "This zone is in a sync group; dissolve the group first",
            )
            .to_string(),
        );
    }
    None
}

pub fn zone_connect_blocked_reason(zone_id: &str) -> Option<String> {
    zone_connect_blocked_reason_for(zone_id, UiLocale::ZhCn)
}

pub fn zone_connect_blocked_reason_for(zone_id: &str, locale: UiLocale) -> Option<String> {
    if zone_id == "local" {
        Some(
            l(
                locale,
                "本机声区的输出在「本机输出与输出桥」中设置",
                "Configure the local zone output in \"Local Output & Bridge\"",
            )
            .to_string(),
        )
    } else {
        None
    }
}

pub fn handoff_source_issue(
    zone_name: &str,
    group_id: Option<&str>,
    queue_total: usize,
) -> Option<String> {
    handoff_source_issue_for(zone_name, group_id, queue_total, UiLocale::ZhCn)
}

pub fn handoff_source_issue_for(
    zone_name: &str,
    group_id: Option<&str>,
    queue_total: usize,
    locale: UiLocale,
) -> Option<String> {
    if group_id.is_some() {
        return Some(if locale.is_en() {
            format!("\"{zone_name}\" is in a sync group; dissolve the group first")
        } else {
            format!("「{zone_name}」在同步组中，请先解除编组")
        });
    }
    if queue_total == 0 {
        return Some(if locale.is_en() {
            format!("\"{zone_name}\" has an empty queue; nothing to hand off")
        } else {
            format!("「{zone_name}」的队列为空，没有可接力的内容")
        });
    }
    None
}

pub fn handoff_target_issue(group_id: Option<&str>) -> Option<String> {
    handoff_target_issue_for(group_id, UiLocale::ZhCn)
}

pub fn handoff_target_issue_for(group_id: Option<&str>, locale: UiLocale) -> Option<String> {
    group_id.map(|_| {
        l(
            locale,
            "已加入同步组，请先解除编组",
            "Already in a sync group; dissolve the group first",
        )
        .to_string()
    })
}

pub fn handoff_needs_replace(target_queue_total: usize) -> bool {
    target_queue_total > 0
}

pub fn handoff_resume_issue(target_id: &str, connected: bool, peer_configured: bool) -> Option<String> {
    handoff_resume_issue_for(target_id, connected, peer_configured, UiLocale::ZhCn)
}

pub fn handoff_resume_issue_for(
    target_id: &str,
    connected: bool,
    peer_configured: bool,
    locale: UiLocale,
) -> Option<String> {
    if target_id == "local" {
        return if peer_configured && !connected {
            Some(
                l(
                    locale,
                    "目标输出桥未连接，接力后保持暂停",
                    "Target output bridge is disconnected; stays paused after handoff",
                )
                .to_string(),
            )
        } else {
            None
        };
    }
    if !connected {
        if peer_configured {
            Some(
                l(
                    locale,
                    "目标输出桥未连接，接力后保持暂停",
                    "Target output bridge is disconnected; stays paused after handoff",
                )
                .to_string(),
            )
        } else {
            Some(
                l(
                    locale,
                    "目标声区尚未连接输出桥，接力后保持暂停",
                    "Target zone has no output bridge connected; stays paused after handoff",
                )
                .to_string(),
            )
        }
    } else {
        None
    }
}

pub fn validate_handoff_draft(
    model: &ZonesPageModel,
    source_id: &str,
    target_id: Option<&str>,
    replace_confirmed: bool,
) -> Result<(), String> {
    validate_handoff_draft_for(
        model,
        source_id,
        target_id,
        replace_confirmed,
        UiLocale::ZhCn,
    )
}

pub fn validate_handoff_draft_for(
    model: &ZonesPageModel,
    source_id: &str,
    target_id: Option<&str>,
    replace_confirmed: bool,
    locale: UiLocale,
) -> Result<(), String> {
    let Some(source) = model.zones.iter().find(|z| z.id == source_id) else {
        return Err(l(locale, "源声区已不存在，请刷新后重试", "Source zone no longer exists; refresh and retry").to_string());
    };
    let src_total = model
        .zone_details
        .get(source_id)
        .map_or(0, |d| d.queue_total);
    if let Some(issue) = handoff_source_issue_for(&source.name, source.group_id.as_deref(), src_total, locale) {
        return Err(issue);
    }
    let Some(tid) = target_id else {
        return Err(l(locale, "请选择接力的目标声区", "Please select a target zone for handoff").to_string());
    };
    if tid == source_id {
        return Err(l(locale, "请选择另一个声区作为目标", "Please choose another zone as the target").to_string());
    }
    let Some(target) = model.zones.iter().find(|z| z.id == tid) else {
        return Err(l(locale, "目标声区已不存在，请刷新后重试", "Target zone no longer exists; refresh and retry").to_string());
    };
    if let Some(issue) = handoff_target_issue_for(target.group_id.as_deref(), locale) {
        return Err(if locale.is_en() {
            format!("\"{}\": {issue}", target.name)
        } else {
            format!("「{}」{issue}", target.name)
        });
    }
    let tgt_total = model.zone_details.get(tid).map_or(0, |d| d.queue_total);
    if handoff_needs_replace(tgt_total) && !replace_confirmed {
        return Err(if locale.is_en() {
            format!("Confirm replacing \"{}\" current queue first", target.name)
        } else {
            format!("请先确认替换「{}」当前的队列", target.name)
        });
    }
    Ok(())
}

pub fn clamp_downstream_delay_ms(delay_ms: i32) -> u16 {
    delay_ms.clamp(
        i32::from(ZONE_DOWNSTREAM_DELAY_MIN_MS),
        i32::from(ZONE_DOWNSTREAM_DELAY_MAX_MS),
    ) as u16
}

pub fn format_downstream_delay(delay_ms: u16) -> String {
    format_downstream_delay_for(delay_ms, UiLocale::ZhCn)
}

pub fn format_downstream_delay_for(delay_ms: u16, locale: UiLocale) -> String {
    if delay_ms == 0 {
        l(locale, "未校准", "Uncalibrated").to_string()
    } else {
        format!("{delay_ms} ms")
    }
}

pub fn default_group_name(names: &[&str]) -> String {
    let joined: String = names
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" + ");
    if joined.chars().count() <= ZONE_NAME_MAX_CHARS {
        joined
    } else {
        let cut: String = joined.chars().take(ZONE_NAME_MAX_CHARS - 1).collect();
        format!("{cut}…")
    }
}

pub(super) fn member_readiness_label(
    zone_id: &str,
    connected: bool,
    peer_configured: bool,
    adaptive_supported: bool,
) -> (bool, &'static str, HubBadgeTone) {
    member_readiness_label_for(
        zone_id,
        connected,
        peer_configured,
        adaptive_supported,
        UiLocale::ZhCn,
    )
}

pub(super) fn member_readiness_label_for(
    zone_id: &str,
    connected: bool,
    peer_configured: bool,
    adaptive_supported: bool,
    locale: UiLocale,
) -> (bool, &'static str, HubBadgeTone) {
    if zone_id == "local" && !peer_configured {
        return (
            false,
            l(locale, "需要输出桥", "Bridge Required"),
            HubBadgeTone::Warning,
        );
    }
    if peer_configured && !connected {
        return (
            false,
            l(locale, "输出桥离线", "Bridge Offline"),
            HubBadgeTone::Danger,
        );
    }
    if !peer_configured {
        return (
            false,
            l(locale, "未配对输出桥", "No Bridge Paired"),
            HubBadgeTone::Warning,
        );
    }
    if connected && adaptive_supported {
        return (
            true,
            l(locale, "可同步", "Sync Ready"),
            HubBadgeTone::Success,
        );
    }
    (
        false,
        l(locale, "不支持时钟自适应", "Adaptive Clock Unsupported"),
        HubBadgeTone::Warning,
    )
}

pub fn validate_group_composer_draft(
    model: &ZonesPageModel,
    name_input: &str,
    member_ids: &[String],
    delays_ms: &BTreeMap<String, u16>,
    source_zone_id: Option<&str>,
) -> Result<(String, String), String> {
    validate_group_composer_draft_for(
        model,
        name_input,
        member_ids,
        delays_ms,
        source_zone_id,
        UiLocale::ZhCn,
    )
}

pub fn validate_group_composer_draft_for(
    model: &ZonesPageModel,
    name_input: &str,
    member_ids: &[String],
    delays_ms: &BTreeMap<String, u16>,
    source_zone_id: Option<&str>,
    locale: UiLocale,
) -> Result<(String, String), String> {
    let unique: BTreeSet<&str> = member_ids.iter().map(String::as_str).collect();
    if unique.len() != member_ids.len() {
        return Err(l(locale, "同一个声区只能选择一次", "Each zone can only be selected once").to_string());
    }
    if unique.len() < ZONE_GROUP_MIN_MEMBERS {
        return Err(if locale.is_en() {
            format!("Select at least {ZONE_GROUP_MIN_MEMBERS} zones")
        } else {
            format!("至少选择 {ZONE_GROUP_MIN_MEMBERS} 个声区")
        });
    }
    if unique.len() > ZONE_GROUP_MAX_MEMBERS {
        return Err(if locale.is_en() {
            format!("Select at most {ZONE_GROUP_MAX_MEMBERS} zones")
        } else {
            format!("最多选择 {ZONE_GROUP_MAX_MEMBERS} 个声区")
        });
    }
    let mut member_names = Vec::with_capacity(unique.len());
    for zid in member_ids {
        let Some(zone) = model.zones.iter().find(|z| &z.id == zid) else {
            return Err(l(locale, "所选声区已不存在，请刷新后重试", "Selected zone no longer exists; refresh and retry").to_string());
        };
        if zone.group_id.is_some() {
            return Err(if locale.is_en() {
                format!("\"{}\" is already in a sync group", zone.name)
            } else {
                format!("「{}」已在同步组中", zone.name)
            });
        }
        let delay = delays_ms.get(zid).copied().unwrap_or(0);
        if delay > ZONE_DOWNSTREAM_DELAY_MAX_MS {
            return Err(if locale.is_en() {
                format!(
                    "Downstream delay for \"{}\" must be between 0–{ZONE_DOWNSTREAM_DELAY_MAX_MS} ms",
                    zone.name
                )
            } else {
                format!(
                    "「{}」的下游延迟需在 0–{ZONE_DOWNSTREAM_DELAY_MAX_MS} ms 之间",
                    zone.name
                )
            });
        }
        member_names.push(zone.name.as_str());
    }
    let effective_source = source_zone_id
        .filter(|sid| {
            unique.contains(*sid)
                && model
                    .zone_details
                    .get(*sid)
                    .is_some_and(|d| d.queue_total > 0)
        })
        .or_else(|| {
            member_ids.iter().map(String::as_str).find(|sid| {
                model
                    .zone_details
                    .get(*sid)
                    .is_some_and(|d| d.queue_total > 0)
            })
        });
    let Some(src_id) = effective_source else {
        return Err(
            l(
                locale,
                "所选声区的队列都是空的，先为其中一个选择音乐",
                "All selected zones have empty queues; load music into one first",
            )
            .to_string(),
        );
    };
    let suggested = default_group_name(&member_names);
    let final_name = if name_input.trim().is_empty() {
        suggested
    } else {
        name_input.trim().to_string()
    };
    if final_name.is_empty() {
        return Err(l(locale, "请输入组名", "Please enter a group name").to_string());
    }
    if final_name.chars().count() > ZONE_NAME_MAX_CHARS {
        return Err(if locale.is_en() {
            format!("Group name can be at most {ZONE_NAME_MAX_CHARS} characters")
        } else {
            format!("组名最多 {ZONE_NAME_MAX_CHARS} 个字符")
        });
    }
    Ok((final_name, src_id.to_string()))
}

// ---------------------------------------------------------------------------
// Dialog rendering helpers

#[derive(gpui::IntoElement)]
struct DialogButton {
    id: ElementId, label: SharedString, variant: BohrButtonVariant, small: bool,
    disabled: bool, focus: Option<gpui::FocusHandle>, style: gpui::StyleRefinement,
    click: Option<std::rc::Rc<dyn Fn(&gpui::ClickEvent,&mut Window,&mut App)>>,
}
impl DialogButton {
    fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self { Self {id:id.into(),label:label.into(),variant:BohrButtonVariant::Secondary,small:false,disabled:false,focus:None,style:Default::default(),click:None} }
    fn variant(mut self,v:BohrButtonVariant)->Self{self.variant=v;self}
    fn size(mut self,v:BohrButtonSize)->Self{self.small=v==BohrButtonSize::Sm;self}
    fn disabled(mut self,v:bool)->Self{self.disabled=v;self}
    fn track_focus(mut self,v:gpui::FocusHandle)->Self{self.focus=Some(v);self}
    fn on_click(mut self,f:impl Fn(&gpui::ClickEvent,&mut Window,&mut App)+'static)->Self{self.click=Some(std::rc::Rc::new(f));self}
}
impl gpui::Styled for DialogButton {fn style(&mut self)->&mut gpui::StyleRefinement{&mut self.style}}
impl gpui::RenderOnce for DialogButton {
    fn render(self,w:&mut Window,cx:&mut App)->impl IntoElement {
        let p=HubPalette::resolve(cx);
        let primary=self.variant==BohrButtonVariant::Primary;
        let danger=matches!(self.variant,BohrButtonVariant::Danger|BohrButtonVariant::DangerSolid);
        let close=self.label.as_ref()=="×";
        let bg=if primary {p.fg} else if danger {twilight_ui::ActiveThemeState::for_window(w,cx).map_or(rgb(0xdc2626).into(),|t|t.palette.danger)} else {gpui::Hsla::transparent_black()};
        let fg=if primary||danger {p.card_bg} else {p.fg};
        let mut button=div().id(self.id).role(gpui::Role::Button).flex_none().flex().items_center().justify_center()
            .h(px(if self.small {28.} else {40.})).px(px(if self.small {12.} else {18.})).rounded_full()
            .border_1().border_color(if close {gpui::Hsla::transparent_black()} else if primary||danger {bg} else {p.card_border})
            .bg(bg).text_color(fg).text_size(px(if self.small {12.} else {13.})).font_weight(FontWeight::SEMIBOLD)
            .when(close,|d|d.size(px(32.)).p(px(0.)).text_size(px(20.)).text_color(p.fg_muted));
        if let Some(f)=self.focus {button=button.track_focus(&f.tab_stop(!self.disabled));} else {button=button.focusable().tab_stop(!self.disabled);}
        button=button.focus_visible(move|d|d.border_color(p.primary));
        if self.disabled {button=button.opacity(0.38);} else {
            button=button.cursor_pointer().hover(move|d|if primary||danger{d.opacity(0.88)}else{d.bg(p.hover_bg)});
            if let Some(f)=self.click {button=button.on_click(move|e,w,cx|f(e,w,cx));}
        }
        button.child(self.label)
    }
}

fn record_audit(id: impl Into<String>, el: impl IntoElement) -> Div {
    let audit_id = id.into();
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
        })
        .child(el)
}

fn dialog_frame(
    title: impl Into<SharedString>, description: impl Into<SharedString>, wide: bool,
    error: Option<String>, body: Div, footer_note: Option<String>,
    cancel_btn: AnyElement, submit_btn: AnyElement, actions: &ZonesActions, pal: &HubPalette,
    busy: bool, window: &mut Window, cx: &mut App,
) -> AnyElement {
    let motion = window.use_keyed_state("zones-dialog-motion", cx, |_,_| twilight_ui::dialog_motion::DialogTransition::default());
    let planes = motion.read(cx).planes().expect("visible zone dialog owns drawing planes");
    let theme = twilight_ui::ActiveThemeState::for_window(window,cx);
    let radius = theme.map_or(px(20.), |t| t.palette.dialog_radius);
    let scrim = theme.map_or(rgba(0x00000059).into(), |t| t.palette.dialog_backdrop);
    let viewport = window.viewport_size();
    let close = actions.clone(); let backdrop = actions.clone();
    let scope = make_focus_handle("zone-dialog-scope",window,cx).tab_stop(false);
    let fallback = make_focus_handle("zone-dialog-close-focus",window,cx);
    let close_focus = fallback.clone(); let key_bus=actions.clone(); let key_scope=scope.clone();

    let panel = div().id("zone-dialog-card").w(px(if wide {640.} else {560.})).max_w_full()
        .max_h(viewport.height-px(64.)).overflow_hidden().rounded(radius).bg(pal.card_bg)
        .border_1().border_color(pal.card_border).flex().flex_col()
        .on_mouse_down(gpui::MouseButton::Left, |_,_,cx| cx.stop_propagation())
        .on_click(|_,_,cx| cx.stop_propagation())
        .child(div().flex_shrink_0().px(px(24.)).pt(px(24.)).pb(px(8.)).flex().flex_col().gap(px(6.))
            .child(div().flex().items_start().justify_between().gap(px(16.))
                .child(div().flex_1().text_size(px(20.)).line_height(px(26.)).font_weight(FontWeight(650.)).text_color(pal.fg).child(title.into()))
                .child(record_audit("zone-dialog-close",DialogButton::new("zone-dialog-close-button","×")
                    .size(BohrButtonSize::Sm).variant(BohrButtonVariant::Ghost).disabled(busy).track_focus(close_focus)
                    .on_click(move|_,_,_|close.emit(&ZonesAction::CloseZoneDialog)))))
            .child(div().text_size(px(13.)).line_height(px(20.8)).text_color(pal.fg_muted).child(description.into())))
        .child(div().id("zone-dialog-body-scroll").flex_1().min_h_0().overflow_y_scroll().px(px(24.)).pt(px(16.)).pb(px(20.)).child(body))
        .when_some(error,|d,e|d.child(div().mx(px(24.)).mb(px(4.)).child(hub_banner(e,true,pal))))
        .child(div().flex_shrink_0().px(px(24.)).pt(px(16.)).pb(px(24.)).flex().flex_wrap().items_center().justify_end().gap(px(10.))
            .when_some(footer_note,|d,n|d.child(div().flex_1().min_w(px(180.)).text_size(px(12.)).text_color(pal.fg_muted).child(n)))
            .child(cancel_btn).child(submit_btn));
    let layer = div().id("zone-dialog-backdrop").absolute().inset_0().occlude().track_focus(&scope)
        .capture_key_down(move|e,w,cx|match e.keystroke.key.as_str(){
            "escape"=>{if !busy {key_bus.emit(&ZonesAction::CloseZoneDialog);}w.prevent_default();cx.stop_propagation();}
            "tab"=>{let mut visited=vec![];loop{
                if e.keystroke.modifiers.shift {w.focus_prev(cx)} else {w.focus_next(cx)}
                if key_scope.contains_focused(w,cx){break}
                let current=w.focused(cx);if current.is_none()||visited.contains(&current){fallback.focus(w,cx);break}visited.push(current);
            }w.prevent_default();cx.stop_propagation();}
            _=>{}
        })
        .flex().items_center().justify_center().px(px(20.)).py(px(32.))
        .on_click(move|_,_,_|{if !busy {backdrop.emit(&ZonesAction::CloseZoneDialog);}})
        .child(planes.backdrop(div().absolute().inset_0().bg(scrim)))
        .child(planes.panel(panel));
    gpui::deferred(gpui::anchored().position(gpui::point(px(0.),px(0.)))
        .child(div().w(viewport.width).h(viewport.height).child(layer))).with_priority(40).into_any_element()
}

pub(super) fn render_zone_dialog_overlay(
    model: &ZonesPageModel,
    actions: &ZonesActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> Option<AnyElement> {
    let target = model.active_dialog.as_ref().map(|d| match d {
        ZoneDialogState::Create {..} => "zone-create", ZoneDialogState::Connect {..} => "zone-connect",
        ZoneDialogState::Remove {..} => "zone-remove", ZoneDialogState::Handoff {..} => "zone-handoff",
        ZoneDialogState::ComposeGroup {..} => "zone-compose", ZoneDialogState::DissolveGroup {..} => "zone-dissolve",
    });
    let motion = window.use_keyed_state("zones-dialog-motion", cx, |_,_|twilight_ui::dialog_motion::DialogTransition::default());
    let tier = crate::control_transition::policy(window,cx);
    motion.update(cx,|m,cx|m.update_scoped(target,tier,None,"zones-dialog-motion",window,cx));
    let focused=window.use_keyed_state("zone-dialog-initial-focus",cx,|_,_|None::<&'static str>);
    if *focused.read(cx)!=target {
        focused.update(cx,|v,_|*v=target);
        if let Some(target)=target {
            make_focus_handle(match target {"zone-create"=>"zone-dlg-create-name","zone-connect"=>"zone-dlg-connect-inv","zone-compose"=>"zone-dlg-comp-name",_=>"zone-dialog-close-focus"},window,cx).focus(window,cx);
        }
    }
    if let Some(leaving) = motion.read(cx).leaving() {
        let viewport = window.viewport_size();
        return Some(gpui::deferred(gpui::anchored().position(gpui::point(px(0.),px(0.)))
            .child(div().w(viewport.width).h(viewport.height).child(leaving))).with_priority(40).into_any_element());
    }
    let dialog = model.active_dialog.as_ref()?;
    let locale = ActiveLocaleState::current(cx);
    match dialog {
        ZoneDialogState::Create {
            name_input,
            invitation_input,
            attempted,
            error,
        } => Some(render_create_dialog(
            model,
            name_input,
            invitation_input,
            *attempted,
            error.clone(),
            actions,
            locale,
            window,
            cx,
            pal,
        )),
        ZoneDialogState::Connect {
            zone_id,
            invitation_input,
            attempted,
            error,
        } => Some(render_connect_dialog(
            model,
            zone_id,
            invitation_input,
            *attempted,
            error.clone(),
            actions,
            locale,
            window,
            cx,
            pal,
        )),
        ZoneDialogState::Remove { zone_id, error } => Some(render_remove_dialog(
            model,
            zone_id,
            error.clone(),
            actions,
            locale,
            pal,
            window,
            cx,
        )),
        ZoneDialogState::Handoff {
            source_id,
            target_id,
            replace_confirmed,
            resume_playback,
            error,
        } => Some(render_handoff_dialog(
            model,
            source_id,
            target_id.as_deref(),
            *replace_confirmed,
            *resume_playback,
            error.clone(),
            actions,
            locale,
            pal,
            window,
            cx,
        )),
        ZoneDialogState::ComposeGroup {
            name_input,
            selected_member_ids,
            delays_ms,
            source_zone_id,
            error,
        } => Some(render_compose_group_dialog(
            model,
            name_input,
            selected_member_ids,
            delays_ms,
            source_zone_id.as_deref(),
            error.clone(),
            actions,
            locale,
            window,
            cx,
            pal,
        )),
        ZoneDialogState::DissolveGroup { group_id, error } => Some(render_dissolve_group_dialog(
            model,
            group_id,
            error.clone(),
            actions,
            locale,
            pal,
            window,
            cx,
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_create_dialog(
    model: &ZonesPageModel,
    name_input: &str,
    invitation_input: &str,
    attempted: bool,
    error: Option<String>,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let count = model.zones.len();
    let blocked = zone_create_blocked_reason_for(count, ZONE_MAX_LIMIT, locale);
    let taken: Vec<String> = model.zones.iter().map(|z| z.name.clone()).collect();
    let name_issue = validate_zone_name_for(name_input, &taken, locale);
    let show_name_err = if attempted || !name_input.trim().is_empty() {
        name_issue.clone()
    } else {
        None
    };
    let preview = parse_bridge_invitation_preview_for(invitation_input, locale);
    let suggestions: Vec<&str> = zone_name_suggestions_for(locale)
        .iter()
        .copied()
        .filter(|s| !taken.iter().any(|t| t.trim() == *s))
        .collect();

    let f_name = make_focus_handle("zone-dlg-create-name", window, cx);
    let f_inv = make_focus_handle("zone-dlg-create-inv", window, cx);
    let b_name = actions.clone();
    let b_inv = actions.clone();
    let b_cancel = actions.clone();
    let b_submit = actions.clone();

    let capacity_bar = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div().flex().flex_row().gap(px(6.0)).children((1..=ZONE_MAX_LIMIT).map(|slot| {
                let bg = if blocked.is_none() && slot == count + 1 { pal.primary } else if slot <= count { pal.fg_muted.opacity(0.3) } else { pal.subtle_bg };
                div().flex_1().h(px(6.0)).rounded_full().bg(bg)
            })),
        )
        .child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(
            if blocked.is_some() {
                if locale.is_en() {
                    format!("{count} zones configured (max {ZONE_MAX_LIMIT})")
                } else {
                    format!("已有 {count} 个声区，最多 {ZONE_MAX_LIMIT} 个")
                }
            } else if locale.is_en() {
                format!("Zone {} (max {ZONE_MAX_LIMIT})", count + 1)
            } else {
                format!("这是第 {} 个声区，最多 {ZONE_MAX_LIMIT} 个", count + 1)
            },
        ));

    let body = div()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(capacity_bar)
        .when_some(blocked.clone(), |col, msg| col.child(hub_banner(msg, true, pal)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "名称", "Name")),
                )
                .child(record_audit(
                    "zone-dlg-create-name",
                    BohrInput::new("zone-dlg-create-name-in", name_input.to_string())
                        .placeholder(format!(
                            "{}{}",
                            l(locale, "例如：", "e.g. "),
                            suggestions
                                .first()
                                .copied()
                                .unwrap_or(l(locale, "书房", "Study"))
                        ))
                        .disabled(blocked.is_some() || model.busy)
                        .track_focus(f_name)
                        .on_change(move |v, win, _| {
                            b_name.emit(&ZonesAction::DialogUpdateName(v));
                            win.refresh();
                        }),
                ))
                .when_some(show_name_err, |col, err| {
                    col.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(0xf87171))
                            .child(err),
                    )
                })
                .when(!suggestions.is_empty(), |col| {
                    col.child(div().flex().flex_wrap().gap(px(6.0)).children(
                        suggestions.iter().enumerate().map(|(i, sug)| {
                            let label = (*sug).to_string();
                            let picked = name_input.trim() == *sug;
                            let bus = actions.clone();
                            record_audit(
                                format!("zone-dlg-chip-{i}"),
                                DialogButton::new(format!("zone-dlg-chip-btn-{i}"), label.clone())
                                    .size(BohrButtonSize::Sm)
                                    .variant(if picked {
                                        BohrButtonVariant::Primary
                                    } else {
                                        BohrButtonVariant::Secondary
                                    })
                                    .disabled(blocked.is_some() || model.busy)
                                    .on_click(move |_, _, _| {
                                        bus.emit(&ZonesAction::DialogPickSuggestion(label.clone()));
                                    }),
                            )
                        }),
                    ))
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "输出桥邀请（可选）", "Output Bridge Invitation (Optional)")),
                )
                .child(render_secret_input(
                    "zone-dlg-create-inv",
                    invitation_input.to_string(),
                    "twilight-bridge://…",
                    blocked.is_some() || model.busy,
                    f_inv,
                    pal,
                    window,
                    move |v, win, _| {
                        b_inv.emit(&ZonesAction::DialogUpdateInvitation(v));
                        win.refresh();
                    },
                    None,
                ))
                .when(preview.valid, |col| {
                    col.child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(pal.radius_sm)
                            .bg(pal.subtle_bg)
                            .text_size(px(11.5))
                            .text_color(pal.fg)
                            .child(if locale.is_en() {
                                format!(
                                    "Invitation valid · {} · Fingerprint {}",
                                    preview.host_port.as_deref().unwrap_or(""),
                                    preview.short_fingerprint.as_deref().unwrap_or("")
                                )
                            } else {
                                format!(
                                    "邀请有效 · {} · 证书指纹 {}",
                                    preview.host_port.as_deref().unwrap_or(""),
                                    preview.short_fingerprint.as_deref().unwrap_or("")
                                )
                            }),
                    )
                })
                .when_some(preview.error.clone(), |col, err| {
                    col.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(0xf87171))
                            .child(err),
                    )
                })
                .when(!preview.valid && preview.error.is_none(), |col| {
                    col.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.fg_muted)
                            .child(l(
                                locale,
                                "在输出电脑的「本机输出与输出桥」中复制邀请；也可以先新建，稍后再连接。",
                                "Copy the invitation from the output computer; you can also create the zone now and connect later.",
                            )),
                    )
                }),
        );

    let body=body.child(div().px(px(14.)).py(px(12.)).rounded(px(10.)).bg(pal.subtle_bg)
        .text_size(px(13.)).text_color(pal.fg_muted).child(l(locale,"新声区在连接输出桥之前保持安静，不会借用本机扬声器。","New zones stay silent until connected to an output bridge.")));
    let cancel_btn = record_audit(
        "zone-dlg-cancel",
        DialogButton::new("zone-dlg-cancel-btn", l(locale, "取消", "Cancel")).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.))
            .variant(BohrButtonVariant::Ghost)
            .disabled(model.busy)
            .on_click(move |_, _, _| b_cancel.emit(&ZonesAction::CloseZoneDialog)),
    )
    .into_any_element();

    let submit_label = if model.busy {
        l(locale, "正在创建", "Creating")
    } else if preview.valid {
        l(locale, "创建并连接", "Create & Connect")
    } else {
        l(locale, "创建", "Create")
    };
    let submit_btn = record_audit(
        "zone-dlg-submit",
        DialogButton::new("zone-dlg-submit-btn", submit_label)
            .variant(BohrButtonVariant::Primary).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.)).bg(pal.fg).text_color(pal.card_bg)
            .disabled(model.busy || blocked.is_some() || preview.error.is_some())
            .on_click(move |_, _, _| b_submit.emit(&ZonesAction::SubmitZoneDialog)),
    )
    .into_any_element();

    dialog_frame(
        l(locale, "新建声区", "New Zone"),
        l(
            locale,
            "每个声区有自己的队列、音量与处理，可以和其他声区同时播放不同的音乐。",
            "Each zone has its own queue, volume, and DSP and can play independently.",
        ),
        false,
        error,
        body,
        None,
        cancel_btn,
        submit_btn,
        actions,
        pal,
        model.busy,
        window,
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_connect_dialog(
    model: &ZonesPageModel,
    zone_id: &str,
    invitation_input: &str,
    attempted: bool,
    error: Option<String>,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let zone = model.zones.iter().find(|z| z.id == zone_id);
    let zone_name = zone.map_or(l(locale, "声区", "Zone"), |z| z.name.as_str());
    let blocked = zone_connect_blocked_reason_for(zone_id, locale);
    let reconnect = zone.and_then(|z| z.peer_name.as_ref()).is_some();
    let replacing = zone
        .filter(|z| z.connected)
        .and_then(|z| z.peer_name.clone());
    let preview = parse_bridge_invitation_preview_for(invitation_input, locale);

    let f_inv = make_focus_handle("zone-dlg-connect-inv", window, cx);
    let b_inv = actions.clone();
    let b_cancel = actions.clone();
    let b_submit = actions.clone();

    let body = div()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(
            div()
                .p(px(10.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(zone_name.to_string()),
                )
                .child(hub_badge(
                    if zone.is_some_and(|z| z.connected) {
                        l(locale, "已连接", "Connected")
                    } else if reconnect {
                        l(locale, "离线", "Offline")
                    } else {
                        l(locale, "未配对输出桥", "No Bridge Paired")
                    },
                    if zone.is_some_and(|z| z.connected) {
                        HubBadgeTone::Success
                    } else if reconnect {
                        HubBadgeTone::Danger
                    } else {
                        HubBadgeTone::Neutral
                    },
                    pal,
                )),
        )
        .when_some(blocked.clone(), |col, msg| col.child(hub_banner(msg, true, pal)))
        .when(blocked.is_none(), |col| {
            col.child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.fg_muted)
                    .child(l(
                        locale,
                        "1. 在输出电脑开启「允许此电脑作为输出桥」并复制邀请  2. 粘贴至下方连接",
                        "1. Enable \"Allow this PC as Output Bridge\" on the output device and copy the invitation  2. Paste below to connect",
                    )),
            )
            .child(render_secret_input(
                "zone-dlg-connect-in",
                invitation_input.to_string(),
                "twilight-bridge://…",
                model.busy,
                f_inv,
                pal,
                window,
                move |v, win, _| {
                    b_inv.emit(&ZonesAction::DialogUpdateInvitation(v));
                    win.refresh();
                },
                None,
            ))
            .when(preview.valid, |c| {
                c.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(pal.radius_sm)
                        .bg(pal.subtle_bg)
                        .text_size(px(11.5))
                        .text_color(pal.fg)
                        .child(if locale.is_en() {
                            format!(
                                "Target {} · Fingerprint {}",
                                preview.host_port.as_deref().unwrap_or(""),
                                preview.short_fingerprint.as_deref().unwrap_or("")
                            )
                        } else {
                            format!(
                                "目标地址 {} · 证书指纹 {}",
                                preview.host_port.as_deref().unwrap_or(""),
                                preview.short_fingerprint.as_deref().unwrap_or("")
                            )
                        }),
                )
            })
            .when_some(
                preview.error.clone().or_else(|| {
                    (attempted && invitation_input.trim().is_empty())
                        .then(|| invalid_bridge_invitation_msg(locale).to_string())
                }),
                |c, err| {
                    c.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(0xf87171))
                            .child(err),
                    )
                },
            )
            .when_some(replacing, |c, peer| {
                c.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(if locale.is_en() {
                            format!(
                                "\"{zone_name}\" is currently connected to \"{peer}\"; connecting with a new invitation will replace it."
                            )
                        } else {
                            format!(
                                "「{zone_name}」现在连接着「{peer}」；用新的邀请连接会替换它。"
                            )
                        }),
                )
            })
        });

    let cancel_btn = record_audit(
        "zone-dlg-cancel",
        DialogButton::new("zone-dlg-cancel-btn", l(locale, "取消", "Cancel")).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.))
            .variant(BohrButtonVariant::Ghost)
            .disabled(model.busy)
            .on_click(move |_, _, _| b_cancel.emit(&ZonesAction::CloseZoneDialog)),
    )
    .into_any_element();

    let submit_btn = record_audit(
        "zone-dlg-submit",
        DialogButton::new(
            "zone-dlg-submit-btn",
            if model.busy {
                l(locale, "正在连接", "Connecting")
            } else if reconnect {
                l(locale, "重新连接", "Reconnect")
            } else {
                l(locale, "连接", "Connect")
            },
        )
        .variant(BohrButtonVariant::Primary).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.)).bg(pal.fg).text_color(pal.card_bg)
        .disabled(model.busy || blocked.is_some() || !preview.valid)
        .on_click(move |_, _, _| b_submit.emit(&ZonesAction::SubmitZoneDialog)),
    )
    .into_any_element();

    dialog_frame(
        if reconnect {
            l(locale, "重新连接输出桥", "Reconnect Output Bridge")
        } else {
            l(locale, "连接输出桥", "Connect Output Bridge")
        },
        if locale.is_en() {
            format!(
                "Paste the invitation copied from the output PC; \"{zone_name}\" will play through that device. The queue stays paused after connecting."
            )
        } else {
            format!(
                "粘贴输出电脑上复制的邀请，「{zone_name}」会通过那台电脑发声。连接后队列保持暂停。"
            )
        },
        false,
        error,
        body,
        None,
        cancel_btn,
        submit_btn,
        actions,
        pal,
        model.busy,
        window,
        cx,
    )
}

fn render_remove_dialog(
    model: &ZonesPageModel,
    zone_id: &str,
    error: Option<String>,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let zone = model.zones.iter().find(|z| z.id == zone_id);
    let zone_name = zone.map_or(l(locale, "声区", "Zone"), |z| z.name.as_str());
    let group_id = zone.and_then(|z| z.group_id.as_deref());
    let blocked = zone_remove_blocked_reason_for(zone_id, group_id, locale);
    let queued = model
        .zone_details
        .get(zone_id)
        .map_or(0, |d| d.queue_total);

    let b_cancel = actions.clone();
    let b_submit = actions.clone();

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .p(px(12.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(zone_name.to_string()),
                )
                .child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(
                    zone.and_then(|z| z.peer_name.clone())
                        .map(|p| format!("{} · {p}", l(locale, "输出桥", "Output Bridge")))
                        .unwrap_or_else(|| l(locale, "未配对输出桥", "No Bridge Paired").to_string()),
                )),
        )
        .when_some(blocked.clone(), |col, msg| col.child(hub_banner(msg, true, pal)))
        .when(blocked.is_none() && queued > 0, |col| {
            col.child(
                div()
                    .p(px(10.0))
                    .rounded(pal.radius_sm)
                    .bg(pal.subtle_bg)
                    .text_size(px(12.0))
                    .text_color(pal.fg_muted)
                    .child(if locale.is_en() {
                        format!(
                            "The {queued} tracks in \"{zone_name}\" queue will not be kept; hand them off to another zone first if you want to continue listening."
                        )
                    } else {
                        format!(
                            "「{zone_name}」队列里的 {queued} 首不会保留；想接着听，先把它接力到另一个声区。"
                        )
                    }),
            )
        });

    let cancel_btn = record_audit(
        "zone-dlg-cancel",
        DialogButton::new("zone-dlg-cancel-btn", l(locale, "取消", "Cancel")).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.))
            .variant(BohrButtonVariant::Ghost)
            .disabled(model.busy)
            .on_click(move |_, _, _| b_cancel.emit(&ZonesAction::CloseZoneDialog)),
    )
    .into_any_element();

    let submit_btn = record_audit(
        "zone-dlg-submit",
        DialogButton::new(
            "zone-dlg-submit-btn",
            if model.busy {
                l(locale, "正在移除", "Removing")
            } else {
                l(locale, "移除", "Remove")
            },
        )
        .variant(BohrButtonVariant::Danger)
        .disabled(model.busy || blocked.is_some())
        .on_click(move |_, _, _| b_submit.emit(&ZonesAction::SubmitZoneDialog)),
    )
    .into_any_element();

    dialog_frame(
        if locale.is_en() {
            format!("Remove \"{zone_name}\"?")
        } else {
            format!("移除「{zone_name}」？")
        },
        l(
            locale,
            "停止该声区并断开它的输出桥。",
            "Stops this zone and disconnects its output bridge.",
        ),
        false,
        error,
        body,
        None,
        cancel_btn,
        submit_btn,
        actions,
        pal,
        model.busy,
        window,
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_handoff_dialog(
    model: &ZonesPageModel,
    source_id: &str,
    target_id: Option<&str>,
    replace_confirmed: bool,
    resume_playback: bool,
    error: Option<String>,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let source = model.zones.iter().find(|z| z.id == source_id);
    let source_name = source.map_or(l(locale, "源声区", "Source Zone"), |z| z.name.as_str());
    let target = target_id.and_then(|tid| model.zones.iter().find(|z| z.id == tid));
    let target_total = target_id
        .and_then(|tid| model.zone_details.get(tid))
        .map_or(0, |d| d.queue_total);
    let needs_replace = target.is_some() && handoff_needs_replace(target_total);
    let resume_issue = target.and_then(|t| {
        let peer_cfg = model
            .zone_details
            .get(&t.id)
            .is_some_and(|d| d.peer_uri_configured);
        handoff_resume_issue_for(&t.id, t.connected, peer_cfg, locale)
    });
    let validation =
        validate_handoff_draft_for(model, source_id, target_id, replace_confirmed, locale);

    let b_replace = actions.clone();
    let b_resume = actions.clone();
    let b_cancel = actions.clone();
    let b_submit = actions.clone();

    let route_preview = div()
        .p(px(12.0))
        .rounded(pal.radius_md)
        .bg(pal.subtle_bg)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(source_name.to_string()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(
                            source
                                .and_then(|s| s.track_title.clone())
                                .unwrap_or_else(|| l(locale, "队列为空", "Queue is empty").to_string()),
                        ),
                ),
        )
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::BOLD)
                .text_color(pal.primary)
                .child("→"),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.fg)
                        .child(target.map_or(l(locale, "选择目标声区", "Select Target Zone").to_string(), |t| t.name.clone())),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(target.map_or(l(locale, "未选择", "Not Selected").to_string(), |t| t.kind.label_for(locale).to_string())),
                ),
        );

    let targets: Vec<_> = model.zones.iter().filter(|z| z.id != source_id).collect();
    let targets_list = if targets.is_empty() {
        div()
            .p(px(12.0))
            .rounded(pal.radius_md)
            .bg(pal.subtle_bg)
            .text_size(px(12.0))
            .text_color(pal.fg_muted)
            .child(l(
                locale,
                "还没有其他声区。新建一个声区后即可把音乐接力过去。",
                "No other zones yet. Create another zone to hand off music to it.",
            ))
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(targets.into_iter().enumerate().map(|(i, z)| {
                let issue = handoff_target_issue_for(z.group_id.as_deref(), locale);
                let selected = target_id == Some(z.id.as_str());
                let zid = z.id.clone();
                let bus = actions.clone();
                let q_total = model.zone_details.get(&z.id).map_or(0, |d| d.queue_total);
                record_audit(
                    format!("zone-dlg-handoff-target-{i}"),
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "zone-dlg-handoff-target-row-{i}"
                        ))))
                        .p(px(10.0))
                        .rounded(pal.radius_md)
                        .bg(if selected {
                            pal.primary_soft
                        } else {
                            pal.subtle_bg
                        })
                        .border_1()
                        .border_color(if selected {
                            pal.primary_line
                        } else {
                            pal.card_border
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .on_click(move |_, _, _| {
                            if issue.is_none() {
                                bus.emit(&ZonesAction::DialogSelectHandoffTarget(zid.clone()));
                            }
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .child(z.name.clone()),
                                )
                                .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                    if locale.is_en() {
                                        format!(
                                            "{} · {q_total} queued",
                                            z.peer_name.as_deref().unwrap_or(z.kind.label_for(locale)),
                                        )
                                    } else {
                                        format!(
                                            "{} · {q_total} 首队列",
                                            z.peer_name.as_deref().unwrap_or(z.kind.label_for(locale)),
                                        )
                                    },
                                )),
                        )
                        .child(hub_badge(
                            if selected {
                                l(locale, "已选", "Selected")
                            } else if z.group_id.is_some() {
                                l(locale, "编组中", "Grouped")
                            } else if z.connected {
                                l(locale, "就绪", "Ready")
                            } else {
                                l(locale, "未连接", "Disconnected")
                            },
                            if selected {
                                HubBadgeTone::Accent
                            } else if z.group_id.is_some() {
                                HubBadgeTone::Warning
                            } else if z.connected {
                                HubBadgeTone::Success
                            } else {
                                HubBadgeTone::Neutral
                            },
                            pal,
                        )),
                )
            }))
    };

    let body = div()
        .flex()
        .flex_col()
        .gap(px(22.0))
        .child(route_preview)
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.fg)
                .child(l(locale, "目标声区", "Target Zone")),
        )
        .child(targets_list)
        .when(needs_replace, |col| {
            let tname = target
                .map_or(l(locale, "目标声区", "Target Zone"), |t| t.name.as_str())
                .to_string();
            col.child(record_audit(
                "zone-dlg-handoff-replace",
                div()
                    .p(px(10.0))
                    .rounded(pal.radius_md)
                    .bg(pal.subtle_bg)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg)
                                    .child(if locale.is_en() {
                                        format!("Replace \"{tname}\" current queue")
                                    } else {
                                        format!("替换「{tname}」当前的队列")
                                    }),
                            )
                            .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                                if locale.is_en() {
                                    format!("\"{tname}\" currently has {target_total} tracks and will be overwritten.")
                                } else {
                                    format!("「{tname}」现有 {target_total} 首，接力后将被覆盖。")
                                },
                            )),
                    )
                    .child(
                        BohrSwitch::new("zone-dlg-handoff-replace-sw", replace_confirmed)
                            .on_toggle(move |next, _, _| {
                                b_replace.emit(&ZonesAction::DialogToggleHandoffReplace(next));
                            }),
                    ),
            ))
        })
        .child(record_audit(
            "zone-dlg-handoff-resume",
            div()
                .p(px(10.0))
                .rounded(pal.radius_md)
                .bg(pal.subtle_bg)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.fg)
                                .child(l(locale, "接力后继续播放", "Resume Playback After Handoff")),
                        )
                        .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                            resume_issue
                                .clone()
                                .unwrap_or_else(|| {
                                    l(
                                        locale,
                                        "在目标声区从同一位置接着播放",
                                        "Continue from the same position on the target zone",
                                    )
                                    .to_string()
                                }),
                        )),
                )
                .child(
                    BohrSwitch::new(
                        "zone-dlg-handoff-resume-sw",
                        resume_playback && resume_issue.is_none(),
                    )
                    .disabled(resume_issue.is_some())
                    .on_toggle(move |next, _, _| {
                        b_resume.emit(&ZonesAction::DialogToggleHandoffResume(next));
                    }),
                ),
        ));

    let cancel_btn = record_audit(
        "zone-dlg-cancel",
        DialogButton::new("zone-dlg-cancel-btn", l(locale, "取消", "Cancel")).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.))
            .variant(BohrButtonVariant::Ghost)
            .disabled(model.busy)
            .on_click(move |_, _, _| b_cancel.emit(&ZonesAction::CloseZoneDialog)),
    )
    .into_any_element();

    let submit_btn = record_audit(
        "zone-dlg-submit",
        DialogButton::new(
            "zone-dlg-submit-btn",
            if model.busy {
                l(locale, "正在接力", "Handing Off")
            } else {
                l(locale, "接力", "Hand Off")
            },
        )
        .variant(BohrButtonVariant::Primary).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.)).bg(pal.fg).text_color(pal.card_bg)
        .disabled(model.busy || validation.is_err())
        .on_click(move |_, _, _| b_submit.emit(&ZonesAction::SubmitZoneDialog)),
    )
    .into_any_element();

    dialog_frame(
        l(locale, "接力到另一个声区", "Hand Off to Another Zone"),
        if locale.is_en() {
            format!(
                "\"{source_name}\" will pause first, then copy its queue and playback position to the target zone."
            )
        } else {
            format!("「{source_name}」会先暂停，再把队列和播放位置复制到目标声区。")
        },
        false,
        error,
        body,
        validation.err(),
        cancel_btn,
        submit_btn,
        actions,
        pal,
        model.busy,
        window,
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_compose_group_dialog(
    model: &ZonesPageModel,
    name_input: &str,
    selected_member_ids: &[String],
    delays_ms: &BTreeMap<String, u16>,
    source_zone_id: Option<&str>,
    error: Option<String>,
    actions: &ZonesActions,
    locale: UiLocale,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let validation = validate_group_composer_draft_for(
        model,
        name_input,
        selected_member_ids,
        delays_ms,
        source_zone_id,
        locale,
    );
    let selected_names: Vec<&str> = model
        .zones
        .iter()
        .filter(|z| selected_member_ids.contains(&z.id))
        .map(|z| z.name.as_str())
        .collect();
    let suggested = default_group_name(&selected_names);
    let effective_source = validation.as_ref().ok().map(|(_, s)| s.as_str());

    let has_unready_selected = selected_member_ids.iter().any(|zid| {
        model.zones.iter().find(|z| &z.id == zid).is_some_and(|z| {
            let detail = model.zone_details.get(&z.id);
            let (ready, _, _) = member_readiness_label_for(
                &z.id,
                z.connected,
                detail.is_some_and(|d| d.peer_uri_configured),
                detail.is_some_and(|d| d.adaptive_supported),
                locale,
            );
            !ready
        })
    });

    let f_name = make_focus_handle("zone-dlg-comp-name", window, cx);
    let b_name = actions.clone();
    let b_cancel = actions.clone();
    let b_submit = actions.clone();

    let member_rows = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(model.zones.iter().enumerate().map(|(i, z)| {
            let picked = selected_member_ids.contains(&z.id);
            let detail = model.zone_details.get(&z.id);
            let (_, ready_label, ready_tone) = member_readiness_label_for(
                &z.id,
                z.connected,
                detail.is_some_and(|d| d.peer_uri_configured),
                detail.is_some_and(|d| d.adaptive_supported),
                locale,
            );
            let delay_ms = delays_ms.get(&z.id).copied().unwrap_or(0);
            let zid_toggle = z.id.clone();
            let zid_delay = z.id.clone();
            let b_toggle = actions.clone();
            let b_delay = actions.clone();
            let grouped = z.group_id.is_some();

            div()
                .p(px(9.0))
                .rounded(pal.radius_md)
                .bg(if picked { pal.primary_soft } else { pal.subtle_bg })
                .border_1()
                .border_color(if picked { pal.primary_line } else { pal.card_border })
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(record_audit(
                    format!("zone-dlg-comp-member-{i}"),
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "zone-dlg-comp-mbtn-{i}"
                        ))))
                        .flex()
                        .items_center()
                        .justify_between()
                        .cursor_pointer()
                        .on_click(move |_, _, _| {
                            if !grouped {
                                b_toggle.emit(&ZonesAction::DialogToggleComposerMember(
                                    zid_toggle.clone(),
                                ));
                            }
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(pal.fg)
                                        .child(z.name.clone()),
                                )
                                .child(hub_badge(
                                    if grouped {
                                        l(locale, "已在同步组中", "In a Sync Group")
                                    } else {
                                        ready_label
                                    },
                                    if grouped {
                                        HubBadgeTone::Neutral
                                    } else {
                                        ready_tone
                                    },
                                    pal,
                                )),
                        )
                        .child(hub_badge(
                            if picked {
                                l(locale, "已选", "Selected")
                            } else {
                                l(locale, "选择", "Select")
                            },
                            if picked {
                                HubBadgeTone::Accent
                            } else {
                                HubBadgeTone::Neutral
                            },
                            pal,
                        )),
                ))
                .when(picked, |card| {
                    card.child(record_audit(
                        format!("zone-dlg-comp-delay-{i}"),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.fg_muted)
                                    .child(l(locale, "下游延迟", "Downstream Delay")),
                            )
                            .child(
                                div().flex_1().child(
                                    BohrSlider::new(
                                        format!("zone-dlg-delay-sl-{i}"),
                                        f64::from(delay_ms),
                                        f64::from(ZONE_DOWNSTREAM_DELAY_MIN_MS),
                                        f64::from(ZONE_DOWNSTREAM_DELAY_MAX_MS),
                                    )
                                    .step(1.0)
                                    .on_change(move |v, _, _, _| {
                                        b_delay.emit(&ZonesAction::DialogSetComposerDelay {
                                            zone_id: zid_delay.clone(),
                                            delay_ms: clamp_downstream_delay_ms(v.round() as i32),
                                        });
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .w(px(56.0))
                                    .text_size(px(11.5))
                                    .text_color(pal.fg)
                                    .child(format_downstream_delay_for(delay_ms, locale)),
                            ),
                    ))
                })
        }));

    let queue_sources = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(
            model
                .zones
                .iter()
                .filter(|z| selected_member_ids.contains(&z.id))
                .enumerate()
                .map(|(i, z)| {
                    let q_total = model.zone_details.get(&z.id).map_or(0, |d| d.queue_total);
                    let chosen = effective_source == Some(z.id.as_str());
                    let zid = z.id.clone();
                    let bus = actions.clone();
                    record_audit(
                        format!("zone-dlg-comp-source-{i}"),
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "zone-dlg-comp-src-{i}"
                            ))))
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(pal.radius_sm)
                            .bg(if chosen {
                                pal.primary_soft
                            } else {
                                pal.subtle_bg
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_click(move |_, _, _| {
                                if q_total > 0 {
                                    bus.emit(&ZonesAction::DialogSelectComposerSource(zid.clone()));
                                }
                            })
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(pal.fg)
                                    .child(format!(
                                        "{} · {}",
                                        z.name,
                                        if q_total > 0 {
                                            if locale.is_en() {
                                                format!("{q_total} tracks")
                                            } else {
                                                format!("{q_total} 首曲目")
                                            }
                                        } else {
                                            l(locale, "队列为空", "Queue is empty").to_string()
                                        }
                                    )),
                            )
                            .child(hub_badge(
                                if chosen {
                                    l(locale, "采用此队列", "Use This Queue")
                                } else if q_total > 0 {
                                    l(locale, "可选", "Available")
                                } else {
                                    l(locale, "不可用", "Unavailable")
                                },
                                if chosen {
                                    HubBadgeTone::Accent
                                } else {
                                    HubBadgeTone::Neutral
                                },
                                pal,
                            )),
                    )
                }),
        );

    let readiness_hints = div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(pal.fg_muted)
                .child(l(
                    locale,
                    "下游延迟 0–250 ms；0 表示 DAC 模拟输出尚未校准。建组后不能再调整。",
                    "Downstream delay 0–250 ms; 0 means uncalibrated DAC analog output. Cannot be changed after creation.",
                )),
        )
        .child(if has_unready_selected {
            div()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(pal.radius_sm)
                .bg(pal.warning.opacity(0.14))
                .border_1()
                .border_color(pal.warning.opacity(0.35))
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    ThemeIcon::new(ThemeIconSlot::NavigationNotification)
                        .size(px(12.0))
                        .color(pal.warning),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.warning)
                        .child(l(
                            locale,
                            "同步播放需要每个成员都连接支持时钟自适应的输出桥。",
                            "Sync playback requires every member to connect an output bridge supporting adaptive clock.",
                        )),
                )
        } else {
            div()
                .text_size(px(11.0))
                .text_color(pal.fg_muted)
                .child(l(
                    locale,
                    "同步播放需要每个成员都连接支持时钟自适应的输出桥。",
                    "Sync playback requires every member to connect an output bridge supporting adaptive clock.",
                ))
        });

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "成员", "Members")),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(if locale.is_en() {
                            format!("Selected {} / {ZONE_GROUP_MAX_MEMBERS}", selected_member_ids.len())
                        } else {
                            format!("已选 {} / {ZONE_GROUP_MAX_MEMBERS}", selected_member_ids.len())
                        }),
                ),
        )
        .child(member_rows)
        .child(readiness_hints)
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.fg)
                .child(l(locale, "采用哪份队列", "Queue Source")),
        )
        .child(queue_sources)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(l(locale, "组名", "Group Name")),
                )
                .child(record_audit(
                    "zone-dlg-comp-name",
                    BohrInput::new("zone-dlg-comp-name-in", name_input.to_string())
                        .placeholder(if suggested.is_empty() {
                            l(locale, "例如：全屋音乐", "e.g. Whole House Audio").to_string()
                        } else {
                            suggested.clone()
                        })
                        .track_focus(f_name)
                        .on_change(move |v, win, _| {
                            b_name.emit(&ZonesAction::DialogUpdateName(v));
                            win.refresh();
                        }),
                ))
                .child(div().text_size(px(11.0)).text_color(pal.fg_muted).child(
                    if suggested.is_empty() {
                        l(
                            locale,
                            "留空则用成员的名称组合",
                            "Leave blank to combine member names",
                        )
                        .to_string()
                    } else if locale.is_en() {
                        format!("Leave blank to use \"{suggested}\"")
                    } else {
                        format!("留空则使用「{suggested}」")
                    },
                )),
        );

    let cancel_btn = record_audit(
        "zone-dlg-cancel",
        DialogButton::new("zone-dlg-cancel-btn", l(locale, "取消", "Cancel")).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.))
            .variant(BohrButtonVariant::Ghost)
            .disabled(model.busy)
            .on_click(move |_, _, _| b_cancel.emit(&ZonesAction::CloseZoneDialog)),
    )
    .into_any_element();

    let submit_btn = record_audit(
        "zone-dlg-submit",
        DialogButton::new(
            "zone-dlg-submit-btn",
            if model.busy {
                l(locale, "正在建立", "Creating")
            } else {
                l(locale, "建立同步组", "Create Sync Group")
            },
        )
        .variant(BohrButtonVariant::Primary).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.)).bg(pal.fg).text_color(pal.card_bg)
        .disabled(model.busy || validation.is_err())
        .on_click(move |_, _, _| b_submit.emit(&ZonesAction::SubmitZoneDialog)),
    )
    .into_any_element();

    dialog_frame(
        l(locale, "建立同步组", "Create Sync Group"),
        l(
            locale,
            "选择 2–4 个声区，采用其中一份队列。编组后暂停待播，各自原队列保留。",
            "Select 2–4 zones and pick one queue to share. Playback starts paused; each zone keeps its original queue.",
        ),
        true,
        error,
        body,
        validation.err(),
        cancel_btn,
        submit_btn,
        actions,
        pal,
        model.busy,
        window,
        cx,
    )
}

fn render_dissolve_group_dialog(
    model: &ZonesPageModel,
    group_id: &str,
    error: Option<String>,
    actions: &ZonesActions,
    locale: UiLocale,
    pal: &HubPalette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let group = model.sync_groups.iter().find(|g| g.id == group_id);
    let group_name = group.map_or(l(locale, "同步组", "Sync Group"), |g| g.name.as_str());
    let grp_queue_total = model
        .group_details
        .get(group_id)
        .map_or(0, |d| d.queue_total);

    let b_cancel = actions.clone();
    let b_submit = actions.clone();

    let members_list = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .children(group.into_iter().flat_map(|g| g.members.iter()).map(|m| {
            let q_total = model
                .zone_details
                .get(&m.zone_id)
                .map_or(0, |d| d.queue_total);
            let zone_track = model
                .zones
                .iter()
                .find(|z| z.id == m.zone_id)
                .and_then(|z| z.track_title.clone());
            let return_note = if q_total > 0 {
                let fallback = l(locale, "原队列", "original queue").to_string();
                let title = zone_track.unwrap_or(fallback);
                if locale.is_en() {
                    format!("Return to: {title} · {q_total} tracks")
                } else {
                    format!("回到：{title} · 共 {q_total} 首")
                }
            } else {
                l(locale, "回到空队列", "Return to empty queue").to_string()
            };
            div()
                .p(px(10.0))
                .rounded(pal.radius_sm)
                .bg(pal.subtle_bg)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.fg)
                        .child(m.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.fg_muted)
                        .child(return_note),
                )
        }));

    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.fg)
                .child(l(
                    locale,
                    "成员回到各自独立队列",
                    "Members return to their own queues",
                )),
        )
        .child(members_list)
        .child(
            div()
                .p(px(10.0))
                .rounded(pal.radius_sm)
                .bg(pal.subtle_bg)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            ThemeIcon::new(ThemeIconSlot::PlaybackQueue)
                                .size(px(14.0))
                                .color(pal.fg_muted),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.fg)
                                .child(if locale.is_en() {
                                    format!("Group Queue · {grp_queue_total} tracks")
                                } else {
                                    format!("组队列 · {grp_queue_total} 首")
                                }),
                        ),
                )
                .child(hub_badge(
                    l(locale, "不保留", "Discarded"),
                    HubBadgeTone::Warning,
                    pal,
                )),
        );

    let cancel_btn = record_audit(
        "zone-dlg-cancel",
        DialogButton::new("zone-dlg-cancel-btn", l(locale, "取消", "Cancel")).h(px(40.)).px(px(18.)).rounded_full().text_size(px(13.))
            .variant(BohrButtonVariant::Ghost)
            .disabled(model.busy)
            .on_click(move |_, _, _| b_cancel.emit(&ZonesAction::CloseZoneDialog)),
    )
    .into_any_element();

    let submit_btn = record_audit(
        "zone-dlg-submit",
        DialogButton::new(
            "zone-dlg-submit-btn",
            if model.busy {
                l(locale, "正在解除", "Dissolving")
            } else {
                l(locale, "停止并解除", "Stop & Dissolve")
            },
        )
        .variant(BohrButtonVariant::Danger)
        .disabled(model.busy || group.is_none())
        .on_click(move |_, _, _| b_submit.emit(&ZonesAction::SubmitZoneDialog)),
    )
    .into_any_element();

    dialog_frame(
        if locale.is_en() {
            format!("Dissolve \"{group_name}\"?")
        } else {
            format!("解除「{group_name}」？")
        },
        l(
            locale,
            "所有成员停止，回到各自原来的队列并保持暂停，不保留组队列。",
            "Stops all members and restores each zone's paused original queue. The group queue will not be kept.",
        ),
        false,
        error,
        body,
        None,
        cancel_btn,
        submit_btn,
        actions,
        pal,
        model.busy,
        window,
        cx,
    )
}

#[cfg(test)]
mod zone_dialog_rule_tests {
    use super::*;
    use crate::hub_pages::{ZoneDeviceCard, ZoneKind};

    fn dummy_zone(id: &str, name: &str, connected: bool, group_id: Option<&str>) -> ZoneDeviceCard {
        ZoneDeviceCard {
            id: id.into(),
            name: name.into(),
            kind: if id == "local" {
                ZoneKind::Local
            } else {
                ZoneKind::Bridge
            },
            selected: false,
            connected,
            playing: false,
            transport_error: None,
            transport_clock: Some((0.0, 180.0)),
            group_id: group_id.map(str::to_string),
            track_title: None,
            track_artist: None,
            cover_url: None,
            volume: 0.75,
            volume_trim_db: 0.0,
            peer_name: None,
            telemetry: None,
        }
    }

    #[test]
    fn zone_create_rules_enforce_cap_length_and_uniqueness() {
        assert!(zone_create_blocked_reason(3, ZONE_MAX_LIMIT).is_none());
        assert!(zone_create_blocked_reason(4, ZONE_MAX_LIMIT).is_some());
        assert!(validate_zone_name("   ", &[]).is_some());
        assert!(validate_zone_name(&"a".repeat(81), &[]).is_some());
        assert!(validate_zone_name("书房", &["书房".into()]).is_some());
        assert!(validate_zone_name("客厅", &["书房".into()]).is_none());
    }

    #[test]
    fn zone_connect_and_remove_rules_block_local_and_grouped() {
        assert!(zone_connect_blocked_reason("local").is_some());
        assert!(zone_connect_blocked_reason("zone-1").is_none());
        assert!(zone_remove_blocked_reason("local", None).is_some());
        assert!(zone_remove_blocked_reason("zone-1", Some("group-1")).is_some());
        assert!(zone_remove_blocked_reason("zone-1", None).is_none());
    }

    #[test]
    fn invitation_preview_parses_valid_uri_and_redacts_token() {
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef";
        let fp = "c47e19b0aabbccddeeff00112233445566778899aabbccddeeff001122335f31";
        let uri = format!("twilight-bridge://127.0.0.1:47321?token={token}&fp={fp}");
        let p = parse_bridge_invitation_preview(&uri);
        assert!(p.valid);
        assert_eq!(p.host_port.as_deref(), Some("127.0.0.1:47321"));
        assert_eq!(p.short_fingerprint.as_deref(), Some("c47e 19b0 … 5f31"));
        assert!(p.error.is_none());

        let bad = parse_bridge_invitation_preview("http://invalid");
        assert!(!bad.valid);
        assert!(bad.error.is_some());
    }

    #[test]
    fn handoff_rules_require_source_queue_replace_confirm_and_online_resume() {
        let mut model = ZonesPageModel::default();
        model.zones = vec![
            dummy_zone("local", "此电脑主会话", true, None),
            dummy_zone("zone-1", "书房", false, None),
            dummy_zone("zone-2", "客厅", true, Some("group-a")),
        ];
        model.zone_details.insert(
            "local".into(),
            ZoneDetailModel {
                queue_total: 3,
                ..Default::default()
            },
        );
        model.zone_details.insert(
            "zone-1".into(),
            ZoneDetailModel {
                queue_total: 2,
                ..Default::default()
            },
        );

        // Grouped target blocked
        assert!(validate_handoff_draft(&model, "local", Some("zone-2"), true).is_err());
        // Non-empty target requires replace confirmation
        assert!(validate_handoff_draft(&model, "local", Some("zone-1"), false).is_err());
        assert!(validate_handoff_draft(&model, "local", Some("zone-1"), true).is_ok());
        // Offline non-local target cannot resume
        assert!(handoff_resume_issue("zone-1", false, false).is_some());
        assert!(handoff_resume_issue("zone-1", true, true).is_none());
    }

    #[test]
    fn sync_group_composer_rules_enforce_members_delay_source_queue_and_default_name() {
        let mut model = ZonesPageModel::default();
        model.zones = vec![
            dummy_zone("local", "此电脑主会话", true, None),
            dummy_zone("zone-1", "书房", true, None),
            dummy_zone("zone-2", "客厅", true, Some("group-old")),
        ];
        model.zone_details.insert(
            "local".into(),
            ZoneDetailModel {
                queue_total: 4,
                ..Default::default()
            },
        );

        let delays = BTreeMap::from([("local".into(), 0), ("zone-1".into(), 45)]);
        assert_eq!(format_downstream_delay(0), "未校准");
        assert_eq!(format_downstream_delay(45), "45 ms");
        assert_eq!(clamp_downstream_delay_ms(999), 250);

        // <2 members fails
        assert!(validate_group_composer_draft(&model, "", &["local".into()], &delays, Some("local")).is_err());
        // grouped member fails
        assert!(validate_group_composer_draft(&model, "", &["local".into(), "zone-2".into()], &delays, Some("local")).is_err());
        // valid 2 members auto-fills default name "此电脑主会话 + 书房"
        let (name, src) = validate_group_composer_draft(
            &model,
            "",
            &["local".into(), "zone-1".into()],
            &delays,
            None,
        )
        .unwrap();
        assert_eq!(name, "此电脑主会话 + 书房");
        assert_eq!(src, "local");
    }

    #[test]
    fn member_readiness_covers_all_five_bridge_and_local_states() {
        // 1. Unbridged local MUST show amber "需要输出桥" even if connected/adaptive flags are set
        assert_eq!(
            member_readiness_label("local", true, false, false),
            (false, "需要输出桥", HubBadgeTone::Warning)
        );
        assert_eq!(
            member_readiness_label("local", true, false, true),
            (false, "需要输出桥", HubBadgeTone::Warning)
        );
        // 2. Bridged + adaptive local shows green "可同步"
        assert_eq!(
            member_readiness_label("local", true, true, true),
            (true, "可同步", HubBadgeTone::Success)
        );
        // 3. Remote configured but offline shows danger "输出桥离线"
        assert_eq!(
            member_readiness_label("zone-1", false, true, false),
            (false, "输出桥离线", HubBadgeTone::Danger)
        );
        // 4. Remote unpaired shows amber "未配对输出桥"
        assert_eq!(
            member_readiness_label("zone-1", false, false, false),
            (false, "未配对输出桥", HubBadgeTone::Warning)
        );
        // 5. Remote connected but non-adaptive shows amber "不支持时钟自适应"
        assert_eq!(
            member_readiness_label("zone-1", true, true, false),
            (false, "不支持时钟自适应", HubBadgeTone::Warning)
        );
        // 6. Remote connected + adaptive shows green "可同步"
        assert_eq!(
            member_readiness_label("zone-1", true, true, true),
            (true, "可同步", HubBadgeTone::Success)
        );
        assert_eq!(
            member_readiness_label_for("local", false, false, false, UiLocale::EnUs),
            (false, "Bridge Required", HubBadgeTone::Warning)
        );
        assert_eq!(
            member_readiness_label_for("zone-1", true, true, true, UiLocale::EnUs),
            (true, "Sync Ready", HubBadgeTone::Success)
        );
        assert_eq!(
            format_downstream_delay_for(0, UiLocale::EnUs),
            "Uncalibrated"
        );
        assert!(validate_zone_name_for("", &[], UiLocale::EnUs)
            .unwrap()
            .contains("zone name"));
    }
}
