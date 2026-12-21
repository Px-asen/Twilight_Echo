use super::*;

mod connections;
mod detail;

use connections::{render_bridge_host_card, render_cast_devices_card, render_remote_pairing_card};
use detail::{render_selected_group_detail, render_selected_zone_detail};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ZoneKind {
    #[default]
    Local,
    Bridge,
    DlnaCast,
    Chromecast,
}

impl ZoneKind {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Local, UiLocale::EnUs) => "Local Output",
            (Self::Local, UiLocale::ZhCn) => "本机输出",
            (Self::Bridge, _) => "Audio Bridge",
            (Self::DlnaCast, UiLocale::EnUs) => "DLNA Cast",
            (Self::DlnaCast, UiLocale::ZhCn) => "DLNA 投送",
            (Self::Chromecast, _) => "Chromecast",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SyncPhaseKind {
    #[default]
    Idle,
    Preparing,
    Armed,
    Playing,
    Rebuffering,
    Completed,
    Failed,
}

impl SyncPhaseKind {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Idle, UiLocale::EnUs) => "Paused",
            (Self::Idle, UiLocale::ZhCn) => "已暂停",
            (Self::Preparing, UiLocale::EnUs) => "Pre-buffering",
            (Self::Preparing, UiLocale::ZhCn) => "共同预缓冲",
            (Self::Armed, UiLocale::EnUs) => "Scheduled",
            (Self::Armed, UiLocale::ZhCn) => "已调度起播",
            (Self::Playing, UiLocale::EnUs) => "Sync Playing",
            (Self::Playing, UiLocale::ZhCn) => "同步播放中",
            (Self::Rebuffering, UiLocale::EnUs) => "Rebuffering",
            (Self::Rebuffering, UiLocale::ZhCn) => "共同重缓冲",
            (Self::Completed, UiLocale::EnUs) => "Queue Ended",
            (Self::Completed, UiLocale::ZhCn) => "队列已结束",
            (Self::Failed, UiLocale::EnUs) => "Recovery Needed",
            (Self::Failed, UiLocale::ZhCn) => "需要恢复",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneOutputTelemetry {
    pub clock_offset_ms: Option<f64>,
    pub rtt_ms: Option<f64>,
    pub drift_ppm: Option<f64>,
    pub pi_rate_correction_ppm: f64,
    pub buffer_fill_ms: f64,
    pub dsp_delay_ms: f64,
    pub wire_format: String,
    pub sample_rate_hz: u32,
    pub channels: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneDeviceCard {
    pub id: String,
    pub name: String,
    pub kind: ZoneKind,
    pub selected: bool,
    pub connected: bool,
    pub playing: bool,
    #[serde(default)] pub transport_error: Option<String>,
    /// Live transport position and duration; absent when the device does not publish them.
    #[serde(default)]
    pub transport_clock: Option<(f64, f64)>,
    pub group_id: Option<String>,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    pub cover_url: Option<String>,
    pub volume: f32,
    pub volume_trim_db: f32,
    pub peer_name: Option<String>,
    pub telemetry: Option<ZoneOutputTelemetry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupMemberModel {
    pub zone_id: String,
    pub name: String,
    pub output_label: String,
    pub connected: bool,
    #[serde(default)]
    pub adaptive_supported: bool,
    pub volume_trim: f32,
    pub downstream_delay_ms: f64,
    pub dsp_delay_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupCard {
    pub id: String,
    pub name: String,
    pub revision: u64,
    pub phase: SyncPhaseKind,
    #[serde(default)]pub mix_state:String, #[serde(default)]pub mix_reason:String,
    pub skew_ms: Option<f64>,
    pub range_ms: Option<f64>,
    pub tolerance_ms: f64,
    pub playing: bool,
    #[serde(default)]pub transport_clock:Option<(f64,f64)>,
    pub volume: f32,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    #[serde(default)]pub cover_url:Option<String>,
    #[serde(default)]pub format_line:Option<String>,
    pub automix_enabled: bool,
    pub members: Vec<SyncGroupMemberModel>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairingRequestItem {
    pub id: String,
    pub device_name: String,
    pub address: String,
    pub verification_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrustedDeviceItem {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RemoteControlStatusModel {
    pub enabled: bool,
    pub running: bool,
    pub server_name: String,
    pub port: Option<u16>,
    pub pin: Option<String>,
    pub discovery_status: String,
    pub paired: bool,
    pub client_count: usize,
    pub urls: Vec<String>,
    pub qr_data_uri: Option<String>,
    pub pairing_requests: Vec<RemotePairingRequestItem>,
    pub trusted_devices: Vec<RemoteTrustedDeviceItem>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneBridgeHostSettings {
    pub supported: bool,
    pub hosting: bool,
    pub receiving: bool,
    pub wire_format: String,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub invitation_uri: Option<String>,
    pub invitation_revealed: bool,
}

impl Default for ZoneBridgeHostSettings {
    fn default() -> Self {
        Self {
            supported: true,
            hosting: false,
            receiving: false,
            wire_format: "float32-le".to_string(),
            sample_rate_hz: 48_000,
            channels: 2,
            invitation_uri: None,
            invitation_revealed: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupComposerState {
    pub open: bool,
    pub name_input: String,
    pub selected_member_ids: BTreeSet<String>,
    pub tolerance_ms: f64,
}

impl Default for SyncGroupComposerState {
    fn default() -> Self {
        Self {
            open: false,
            name_input: "客厅同步组".to_string(),
            selected_member_ids: BTreeSet::new(),
            tolerance_ms: 8.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ZonesPageModel {
    pub ready: bool,
    pub selected_zone_id: Option<String>,
    pub selected_group_id: Option<String>,
    pub zones: Vec<ZoneDeviceCard>,
    pub sync_groups: Vec<SyncGroupCard>,
    pub bridge_connect_input: String,
    pub bridge_host: ZoneBridgeHostSettings,
    pub composer: SyncGroupComposerState,
    pub remote: RemoteControlStatusModel,
    pub busy: bool,
    pub error: Option<String>,
    #[serde(default)]
    pub zone_details: BTreeMap<String, ZoneDetailModel>,
    #[serde(default)]
    pub group_details: BTreeMap<String, SyncGroupDetailModel>,
    #[serde(default)]
    pub bridge_main_output: String,
    #[serde(default)]
    pub bridge_paired_peer: Option<String>,
    #[serde(default)]
    pub cast_devices: Vec<CastDeviceModel>,
    #[serde(default)]
    pub cast_scanning: bool,
    #[serde(default)]
    pub active_cast_usn: Option<String>,
    #[serde(default)]
    pub active_dialog: Option<ZoneDialogState>,
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(default)]
    pub queue_search_input: String,
    #[serde(default)]
    pub queue_loader_target: Option<String>,
    #[serde(default)]
    pub queue_loading: bool,
    #[serde(default)]
    pub selected_signal_node_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ZonesAction {
    SelectZone(String),
    SelectGroup(String),
    ToggleZonePlayPause(String),
    ZonePrevious(String),
    ZoneNext(String),
    SeekZone { zone_id:String, position:f64 },
    SetZoneVolume { zone_id: String, volume: f32 },
    SetZoneVolumeTrim { zone_id: String, trim: f32 },
    ToggleGroupPlayPause(String),
    GroupPrevious(String),
    GroupNext(String),
    SeekGroup{group_id:String,position:f64},
    SetGroupVolume { group_id: String, volume: f32 },
    ToggleGroupAutoMix(String),
    SetGroupAutoMixMode { group_id: String, mode: String },
    InspectGroupMember { group_id: String, member_id: String },
    DissolveGroup(String),
    OpenComposer,
    CloseComposer,
    UpdateComposerName(String),
    ToggleComposerMember(String),
    SubmitComposeGroup,
    UpdateBridgeConnectUri(String),
    ConnectBridge,
    ToggleBridgeHost(bool),
    SetBridgeFormat(String),
    SetBridgeRate(u32),
    SetBridgeChannels(u8),
    SelectMainOutput(bool),
    ToggleRevealInvitation,
    CopyInvitation,
    ToggleRemoteEnabled(bool),
    RotateRemotePin,
    RefreshRemoteStatus,
    DecidePairing { request_id: String, allow: bool },
    RevokeRemoteDevice(String),
    CopyRemoteUrl(String),
    ScanCastDevices,
    CastToDevice(String),
    CastToOccurrence {usn:String, occurrence:String},
    DisconnectCast,
    CreateZone,
    RemoveZone(String),
    SelectSignalPathNode(String),
    UpdateQueueSearch(String),
    OpenQueueLoader(String),
    CloseQueueLoader,
    LoadZoneQueue { zone_id: String, query: String },
    LoadGroupQueue { group_id: String, query: String },
    ApplyZoneDspScene { zone_id: String, scene_id: Option<String> },
    UpdateZoneDsp {
        zone_id: String,
        dsp_enabled: Option<bool>,
        direct_mode: Option<bool>,
        eq_enabled: Option<bool>,
        eq_preamp_db: Option<f32>,
        loudnorm_enabled: Option<bool>,
        crossfeed_enabled: Option<bool>,
        limiter_enabled: Option<bool>,
    },
    OpenZoneDialog(ZoneDialogOpen),
    CloseZoneDialog,
    DialogUpdateName(String),
    DialogPickSuggestion(String),
    DialogUpdateInvitation(String),
    DialogSelectHandoffTarget(String),
    DialogToggleHandoffReplace(bool),
    DialogToggleHandoffResume(bool),
    DialogToggleComposerMember(String),
    DialogSetComposerDelay { zone_id: String, delay_ms: u16 },
    DialogSelectComposerSource(String),
    SubmitZoneDialog,
}

pub type ZonesActions = ActionBus<ZonesAction>;

/// Computed alignment meter summary (`skew_pct`, `tolerance_pct`, `aligned`) for SyncGroup UI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncAlignmentMetrics {
    pub measured: bool,
    pub skew_ms: f64,
    pub scale_ms: f64,
    pub skew_percent: f64,
    pub tolerance_percent: f64,
    pub aligned: bool,
}

pub fn compute_sync_alignment_metrics(group: &SyncGroupCard) -> SyncAlignmentMetrics {
    let tol = group.tolerance_ms.max(1.0);
    let skew = group.skew_ms.unwrap_or(0.0).max(0.0);
    let scale = (tol * 2.5).max(skew * 1.25).max(16.0);
    let measured = group.skew_ms.is_some();
    SyncAlignmentMetrics {
        measured,
        skew_ms: skew,
        scale_ms: scale,
        skew_percent: ((skew / scale) * 100.0).clamp(0.0, 100.0),
        tolerance_percent: ((tol / scale) * 100.0).clamp(0.0, 100.0),
        aligned: measured && skew <= tol,
    }
}

/// Allowed sample rates per Bridge wire format (`float32-le`, `dop-int24-le`, `dsd-*`).
pub fn allowed_bridge_sample_rates(wire_format: &str) -> &'static [u32] {
    if wire_format.starts_with("dop") {
        &[
            176_400, 192_000, 352_800, 384_000, 705_600, 768_000, 1_411_200, 1_536_000,
        ]
    } else if wire_format.starts_with("dsd") {
        &[
            2_822_400, 3_072_000, 5_644_800, 6_144_800, 11_289_600, 12_288_000, 22_579_200,
            24_576_000,
        ]
    } else {
        &[
            44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000, 705_600, 768_000,
        ]
    }
}

#[derive(Clone, IntoElement)]
pub struct ZonesPageView {
    pub model: ZonesPageModel,
    pub actions: ZonesActions,
    pub caption_padding: f32,
}

impl ZonesPageView {
    pub fn new(model: ZonesPageModel, actions: ZonesActions) -> Self {
        Self { model, actions, caption_padding: 52. }
    }
}

pub(super) fn zone_audit(id: impl Into<String>, el: impl IntoElement) -> gpui::Div {
    let audit_id = id.into();
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
        })
        .child(el)
}

pub(super) fn zone_pick_request(window:&mut Window,cx:&mut App)->std::rc::Rc<std::cell::RefCell<Option<String>>>{
    window.use_keyed_state(ElementId::Name("zones-queue-reveal-request".into()),cx,|_,_|std::rc::Rc::new(std::cell::RefCell::new(None::<String>))).read(cx).clone()
}

impl RenderOnce for ZonesPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if crate::echo::nova(window, cx) {
            return zones_nova::page(self, window, cx);
        }
        let pal = HubPalette::resolve(cx);
        let viewport = window.viewport_size().width.as_f32();
        let observed = window.use_keyed_state("zones-page-width", cx, |_, _| viewport);
        let inset = (viewport * 0.034).clamp(22., 48.);
        let available = (*observed.read(cx) - inset * 2.).clamp(200., 1320.);
        let columns = if available >= 1140. { 4. } else if available >= 820. { 3. } else if available >= 560. { 2. } else { 1. };
        let slot = (available - 18. * (columns - 1.)) / columns;
        let locale = ActiveLocaleState::current(cx);
        let b_comp = self.actions.clone();
        let b_new = self.actions.clone();
        let b_new2 = self.actions.clone();
        let ungrouped_count = self
            .model
            .zones
            .iter()
            .filter(|z| z.group_id.is_none())
            .count();
        let playing_count = self.model.zones.iter().filter(|z| z.playing).count()
            + self.model.sync_groups.iter().filter(|g| g.playing).count();
        let mut caption_parts = vec![if locale.is_en() {
            format!("{} zones", self.model.zones.len())
        } else {
            format!("{} 个声区", self.model.zones.len())
        }];
        if playing_count > 0 {
            caption_parts.push(if locale.is_en() {
                format!("{playing_count} playing")
            } else {
                format!("{playing_count} 处在播")
            });
        } else {
            caption_parts.push(l(locale, "暂无在播", "Nothing playing").to_string());
        }
        if !self.model.sync_groups.is_empty() {
            caption_parts.push(if locale.is_en() {
                format!("{} sync groups", self.model.sync_groups.len())
            } else {
                format!("{} 个同步组", self.model.sync_groups.len())
            });
        }
        let summary_caption = caption_parts.join(" · ");

        let remaining_slots = ZONE_MAX_LIMIT.saturating_sub(self.model.zones.len());
        let header = div()
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .flex_wrap()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.fg_muted)
                            .child(summary_caption),
                    )
                    .child(
                        div()
                            .text_size(px((viewport * 0.024).clamp(22., 30.)))
                            .line_height(gpui::relative(1.15))
                            .font_weight(FontWeight(650.))
                            .text_color(pal.fg)
                            .child(l(locale, "声区", "Zones")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(zone_audit(
                        "zone-compose",
                        BohrButton::new(
                            "zone-compose-btn",
                            l(locale, "建立同步组", "Create Sync Group"),
                        )
                            .size(BohrButtonSize::Pill).h(px(40.)).px(px(18.)).text_size(px(12.5))
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(!self.model.ready || ungrouped_count < 2)
                            .on_click(move |_, _, _| {
                                b_comp.emit(&ZonesAction::OpenZoneDialog(
                                    ZoneDialogOpen::ComposeGroup,
                                ));
                            }),
                    ))
                    .child(zone_audit(
                        "zone-create-white",
                        div()
                            .id("zone-create-white-btn")
                            .px(px(18.0))
                            .h(px(40.0))
                            .rounded_full()
                            .bg(pal.fg)
                            .when(remaining_slots == 0, |d| d.opacity(0.42))
                            .hover(|s| s.opacity(0.86))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .on_click(move |_, _, _| {
                                if remaining_slots > 0 {
                                    b_new.emit(&ZonesAction::OpenZoneDialog(
                                        ZoneDialogOpen::Create,
                                    ));
                                }
                            })
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibraryAdd)
                                    .size(px(13.0))
                                    .color(pal.card_bg),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.card_bg)
                                    .child(l(locale, "新建声区", "New Zone")),
                            ),
                    )),
            );

        let selected_group = self
            .model
            .selected_group_id
            .as_deref()
            .and_then(|gid| self.model.sync_groups.iter().find(|g| g.id == gid))
            .cloned();
        let selected_zone = if selected_group.is_some() {
            None
        } else {
            self.model
                .selected_zone_id
                .as_deref()
                .and_then(|sid| self.model.zones.iter().find(|z| z.id == sid))
                .or_else(|| self.model.zones.first())
                .cloned()
        };

        let mut zones_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_stretch()
            .gap(px(18.0));

        // 2. Render ungrouped Zone window cards (`ZoneWindowCard`)
        for (i, z) in self
            .model
            .zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.group_id.is_none())
        {
            let is_sel = selected_zone.as_ref().is_some_and(|s| s.id == z.id);
            let hover = zone_visuals::card_motion(&z.id, is_sel, &pal, window, cx);
            let zid_sel = z.id.clone();
            let pick=zone_pick_request(window,cx);let pick_zone=z.id.clone();let b_pick=self.actions.clone();
            let offline=z.id!="local"&&!z.connected;let empty=z.track_title.is_none();
            let zid_prev = z.id.clone();
            let zid_pp = z.id.clone();
            let zid_seek=z.id.clone(); let b_seek=self.actions.clone();
            let playable=z.track_title.is_some() && (z.id=="local"||z.connected);
            let zid_next = z.id.clone();
            let zid_vol = z.id.clone();
            let zid_conn = z.id.clone();
            let b_sel = self.actions.clone();
            let b_prev = self.actions.clone();
            let b_pp = self.actions.clone();
            let b_next = self.actions.clone();
            let b_vol = self.actions.clone();
            let b_conn = self.actions.clone();
            let vol_pct = (z.volume * 100.0).round() as u32;
            let detail = self.model.zone_details.get(&z.id);
            let chain_line=if z.track_title.is_some(){detail.and_then(|d|d.signal_path.as_ref()).and_then(|p|p.nodes.iter().find(|n|n.id=="source")).map(|n|n.value.clone()).unwrap_or_else(||"—".into())}else{"—".into()};

            zones_row = zones_row.child(zone_audit(
                format!("zone-card-{i}"),
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "zone-card-{i}-{}",
                        z.id
                    ))))
                    .w(px(slot)).h_full()
                    .p(px(10.0))
                    .rounded(px(20.0))
                    .bg(pal.card_bg)
                    .border_1()
                    .border_color(hover.border)
                    .when(is_sel, |d| d.shadow(vec![gpui::BoxShadow { inset: false, color: pal.primary, offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(1.) }]))
                    .on_hover({ let state = hover.hover.clone(); move |v,w,cx| { state.update(cx, |s,_| *s = *v); w.refresh(); } })
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .on_click(move |_, _, _| b_sel.emit(&ZonesAction::SelectZone(zid_sel.clone())))
                    .child(
                        div()
                            .w_full()
                            .h(px((slot - 22.) * if columns == 1. { 9. / 16. } else { 3. / 4. }))
                            .relative()
                            .rounded(px(14.0))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(pal.subtle_bg)
                            .when(!offline && !empty,|v|v.child(zone_visuals::Cover { id: z.id.clone(), source: z.cover_url.clone(), playing: z.playing, hovered: hover.hovered }))
                            .when(offline||empty,|v|v.flex_col().gap(px(8.)).px(px(14.)).child(ThemeIcon::new(ThemeIconSlot::NavigationZones).size(px(26.)).color(pal.fg_muted))
                                .when(offline,|c|c.child(div().text_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(z.peer_name.as_ref().map(|p|if locale.is_en(){format!("\"{p}\" is not responding")}else{format!("「{p}」没有响应")}).unwrap_or_else(||l(locale,"还没有声音出口","No audio output yet").into())))
                                    .child(div().text_center().text_size(px(11.5)).text_color(pal.fg_muted).child(if z.peer_name.is_some(){l(locale,"不会改用本机输出","Will not fall back to local speakers")}else{l(locale,"连接另一台电脑的输出桥后即可播放","Connect an output bridge on another PC to play")}))
                                    .child(zone_audit(format!("zone-card-connect-{i}"),BohrButton::new(format!("zone-card-conn-btn-{i}"),if z.peer_name.is_some(){l(locale,"重新连接","Reconnect")}else{l(locale,"连接输出桥","Connect Bridge")}).size(BohrButtonSize::Sm).variant(BohrButtonVariant::Secondary)
                                        .on_click(move|_,_,cx|{cx.stop_propagation();b_conn.emit(&ZonesAction::OpenZoneDialog(ZoneDialogOpen::Connect(zid_conn.clone())));}))))
                                .when(!offline&&empty,|c|c.child(zone_audit(format!("zone-card-music-{i}"),BohrButton::new(format!("zone-card-music-btn-{i}"),l(locale,"选择音乐","Choose Music")).size(BohrButtonSize::Sm).variant(BohrButtonVariant::Secondary)
                                    .on_click(move|_,w,cx|{cx.stop_propagation();*pick.borrow_mut()=Some(pick_zone.clone());b_pick.emit(&ZonesAction::SelectZone(pick_zone.clone()));b_pick.emit(&ZonesAction::OpenQueueLoader(pick_zone.clone()));w.refresh();}))))),
                    )
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(14.)).px(px(8.)).pt(px(14.)).pb(px(4.))
                    .child(div().flex().items_start().justify_between().gap(px(10.))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                            .child(div().text_size(px(16.)).line_height(px(20.8)).font_weight(FontWeight(650.)).text_ellipsis().child(z.name.clone()))
                            .child(div().flex().items_center().gap(px(5.)).text_size(px(12.)).text_color(pal.fg_muted)
                                .child(ui_svg_icon(ui_svgs::MONITOR,px(13.),pal.fg_muted))
                                .child(div().min_w_0().text_ellipsis().child(z.peer_name.clone().map(|p|format!("{} · {p}",l(locale,"输出桥","Bridge"))).unwrap_or_else(||z.kind.label_for(locale).into())))))
                        .child(hub_badge(if z.transport_error.is_some(){l(locale,"需要处理","Action Needed")}else if offline{if z.peer_name.is_some(){l(locale,"输出桥离线","Bridge Offline")}else{l(locale,"待配对","Unpaired")}}else if empty{l(locale,"队列为空","Queue Empty")}else if z.playing{l(locale,"播放中","Playing")}else{l(locale,"已暂停","Paused")},
                            if z.transport_error.is_some()||(offline&&z.peer_name.is_some()){HubBadgeTone::Danger}else if z.playing{HubBadgeTone::Success}else{HubBadgeTone::Neutral},&pal)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .text_ellipsis()
                                    .child(
                                        z.track_title
                                            .clone()
                                            .unwrap_or_else(|| l(locale, "尚未载入音乐", "No music loaded").into()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(16.8))
                                    .text_color(pal.fg_muted)
                                    .text_ellipsis()
                                    .child(
                                        z.track_artist
                                            .clone()
                                            .unwrap_or_else(||if z.kind==ZoneKind::Local{z.name.clone()}else{l(locale,"此声区有自己的队列，与其他声区互不影响","This zone has its own independent queue").into()}),
                                    ),
                            ),
                    )
                    .when_some(z.transport_error.clone(),|card,error|card.child(div().text_size(px(12.)).text_color(rgb(0xf09880)).child(error)))
                    .child({ let (pos,duration)=z.transport_clock.unwrap_or((0.,0.));
                        div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(zone_audit(format!("zone-seek-{i}"),zone_visuals::Range::new(format!("zone-seek-sl-{i}"),pos,0.,duration.max(1.)).progress(z.playing)
                                    .step(0.1).disabled(!playable||duration<=0.)
                                    .on_change(move|value,committed,_,_|{if committed{b_seek.emit(&ZonesAction::SeekZone{zone_id:zid_seek.clone(),position:value});}})))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_between()
                                        .text_size(px(10.5))
                                        .text_color(pal.fg_muted)
                                        .child(if pos > 0. {
                                            format_duration_mmss(pos)
                                        } else {
                                            "0:00".into()
                                        })
                                        .child(if duration>0.{format_duration_mmss(duration)}else{"--:--".into()}),
                                )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(zone_audit(
                                format!("zone-prev-{i}"),
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "zone-prev-btn-{i}"
                                    ))))
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!playable, |b|b.opacity(0.32)).when(playable, |b|b.cursor_pointer())
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();if !playable{return;}
                                        b_prev.emit(&ZonesAction::ZonePrevious(zid_prev.clone()));
                                    })
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackPrevious)
                                            .size(px(14.0))
                                            .color(pal.fg_muted),
                                    ),
                            ))
                            .child(zone_audit(
                                format!("zone-pp-{i}"),
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "zone-pp-btn-{i}"
                                    ))))
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded_full()
                                    .bg(pal.fg)
                                    .hover(|s| s.opacity(0.86))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!playable, |b|b.opacity(0.32)).when(playable, |b|b.cursor_pointer())
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();if !playable{return;}
                                        b_pp.emit(&ZonesAction::ToggleZonePlayPause(
                                            zid_pp.clone(),
                                        ));
                                    })
                                    .child(
                                        ThemeIcon::new(if z.playing {
                                            ThemeIconSlot::PlaybackPause
                                        } else {
                                            ThemeIconSlot::PlaybackPlay
                                        })
                                        .size(px(15.0))
                                        .color(pal.card_bg),
                                    ),
                            ))
                            .child(zone_audit(
                                format!("zone-next-{i}"),
                                div()
                                    .id(ElementId::Name(SharedString::from(format!(
                                        "zone-next-btn-{i}"
                                    ))))
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .hover(|s| s.bg(pal.hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(!playable, |b|b.opacity(0.32)).when(playable, |b|b.cursor_pointer())
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();if !playable{return;}
                                        b_next.emit(&ZonesAction::ZoneNext(zid_next.clone()));
                                    })
                                    .child(
                                        ThemeIcon::new(ThemeIconSlot::PlaybackNext)
                                            .size(px(14.0))
                                            .color(pal.fg_muted),
                                    ),
                            ))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::PlaybackVolume)
                                    .size(px(13.0))
                                    .color(pal.fg_muted),
                            )
                            .child(
                                div().flex_1().min_w(px(40.0)).child(zone_audit(
                                    format!("zone-vol-{i}"),
                                    zone_visuals::Range::new(
                                        format!("zone-vol-sl-{i}"),
                                        f64::from(z.volume) * 100.0,
                                        0.0,
                                        100.0,
                                    )
                                    .step(1.0)
                                    .on_change(move |v, _, _, _| {
                                        b_vol.emit(&ZonesAction::SetZoneVolume {
                                            zone_id: zid_vol.clone(),
                                            volume: (v / 100.0) as f32,
                                        });
                                    }),
                                )),
                            )
                            .child(
                                div()
                                    .w(px(22.0))
                                    .text_size(px(11.0))
                                    .text_color(pal.fg_muted)
                                    .child(format!("{vol_pct}")),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(pal.card_border)
                            .text_size(px(10.5))
                            .text_color(pal.fg_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(chain_line),
                    )),
            ).flex());
        }

        if remaining_slots > 0 {
            zones_row = zones_row.child(zone_audit(
                "zone-add-dashed-card",
                div()
                    .id("zone-add-dashed-btn")
                    .w(px(slot)).h_full()
                    .min_h(px(260.0))
                    .p(px(24.0))
                    .rounded(px(20.0))
                    .border_1()
                    .border_dashed()
                    .border_color(pal.card_border)
                    .hover(move |s| s.bg(pal.hover_bg))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .on_click(move |_, _, _| {
                        b_new2.emit(&ZonesAction::OpenZoneDialog(ZoneDialogOpen::Create));
                    })
                    .child(
                        div()
                            .w(px(42.0))
                            .h(px(42.0))
                            .rounded_full()
                            .bg(pal.subtle_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                ThemeIcon::new(ThemeIconSlot::LibraryAdd)
                                    .size(px(16.0))
                                    .color(pal.fg),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(l(locale, "新建声区", "New Zone")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(if locale.is_en() {
                                format!(
                                    "{remaining_slots} more available; each zone connects to an output bridge"
                                )
                            } else {
                                format!(
                                    "还可新建 {remaining_slots} 个，每个声区连接一个输出桥"
                                )
                            }),
                    ),
            ).flex());
        }

        // 1. Render SyncGroup frames on the wall (`ZoneGroupFrame`)
        for (gi, grp) in self.model.sync_groups.iter().enumerate() {
            let is_sel = selected_group.as_ref().is_some_and(|g| g.id == grp.id);
            zones_row = zones_row.child(zone_group_card::render(
                locale,
                gi,
                grp,
                is_sel,
                &self.actions,
                &pal,
                (slot * grp.members.len() as f32 + 18. * grp.members.len().saturating_sub(1) as f32).min(available),
                window, cx,
            ));
        }

        // Detail section (either selected SyncGroup OR selected Zone)
        let selected_detail = if let Some(ref grp) = selected_group {
            Some(render_selected_group_detail(
                &self.model,
                grp,
                &self.actions,
                locale,
                window,
                cx,
                &pal,
            ))
        } else {
            selected_zone.as_ref().map(|z| {
                render_selected_zone_detail(
                    &self.model,
                    z,
                    &self.actions,
                    locale,
                    window,
                    cx,
                    &pal,
                )
            })
        };

        let bottom_grid = div()
            .grid()
            .grid_cols(if available < 820. { 1 } else { 2 })
            .gap(px(18.0))
            .child(render_bridge_host_card(
                &self.model,
                &self.actions,
                locale,
                window,
                cx,
                &pal,
            ))
            .child(render_remote_pairing_card(
                &self.model.remote,
                &self.actions,
                locale,
                &pal,
            ));

        let cast_card = render_cast_devices_card(&self.model, &self.actions, locale, &pal);

        let scroll = window.use_keyed_state("zones-page-scroll-handle", cx, |_, _| ScrollHandle::new()).read(cx).clone();
        div().relative().size_full()
            .on_children_prepainted(move |bounds, w, cx| {
                if let Some(b) = bounds.first() {
                    let width = b.size.width.as_f32();
                    if (*observed.read(cx) - width).abs() > 0.5 {
                        observed.update(cx, |v, _| *v = width); w.refresh();
                    }
                }
            })
            .child(div().id("zones-page-scroll").size_full().overflow_y_scroll().track_scroll(&scroll)
                .px(px(inset)).pt(px(self.caption_padding)).pb(px(132.))
                .child(div().w_full().max_w(px(1320.)).mx_auto().flex().flex_col().gap(px(32.))
                    .child(header)
                    .when_some(self.model.error.clone(), |d, e| d.child(hub_banner(e, true, &pal)))
                    .when_some(self.model.notice.clone(), |d, n| d.child(hub_banner(n, false, &pal)))
                    .child(zones_row)
                    .when_some(selected_detail, |d, e| d.child(e))
                    .child(bottom_grid).child(cast_card)))
            .child(div().absolute().top(px(8.)).bottom(px(8.)).right(px(2.))
                .child(OverlayScrollbar::from_scroll_handle("zones-page-scroll-bar", &scroll).near(true)))
            .into_any_element()
    }
}

#[derive(Clone, IntoElement)]
pub struct ZonesDialogOverlayView {
    pub model: ZonesPageModel,
    pub actions: ZonesActions,
}

impl ZonesDialogOverlayView {
    pub fn new(model: ZonesPageModel, actions: ZonesActions) -> Self {
        Self { model, actions }
    }
}

impl RenderOnce for ZonesDialogOverlayView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        render_zone_dialog_overlay(&self.model, &self.actions, window, cx, &pal)
            .unwrap_or_else(|| div().into_any_element())
    }
}
