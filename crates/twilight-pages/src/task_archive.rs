//! The notification popover's durable music metadata archive. Every row/action is derived
//! from one bounded database snapshot; expansion is per job, not per list position.
use super::*;
use crate::album_rating::{ReleaseIntent, ReleaseModel};
use gpui::{App, Div};
use serde_json::Value;
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, BohrPalette, UiLocale, l};
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Filter(String),
    Records,
    Refresh,
    Page(usize),
    Technical(String),
    Demands(String),
    DemandPage(usize),
    Batch(Option<String>),
    Cancel(String, String),
    Retry(String),
    Requery(String),
    Sources(String, usize),
    SelectSource(String, String),
    Submit(String),
    Scan(u64, ScanAction),
    Review(String),
    Identity(u64, ReleaseIntent),
    StopAllEnrichment,
    ToggleAutoNewImports,
    ToggleAutoHistory,
    ToggleIdentityInbox,
    IdentityInboxKind(String),
    ToggleIdentityInboxUnresolved,
    IdentityInboxPage(usize),
    IdentityInboxReview(String),
    OpenLibrary,
    RefreshDownloads,
    DownloadCancel(String),
    DownloadRetry(String),
    DownloadPlay(String),
    DownloadReveal(String),
    DownloadAddToLibrary(String),
    CancelLoudness(String),
    CancelEnrichment,
    UpdaterCancel,
    UpdaterRetry,
    UpdaterInstall,
    NoticeAction(String),
    Close,
    Dnd,
    Clear,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityInboxEntry {
    pub entity_id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub link_state: Option<String>,
    #[serde(default)]
    pub candidate_count: usize,
    #[serde(default)]
    pub sample_provider: String,
    #[serde(default)]
    pub sample_title: String,
    #[serde(default)]
    pub sample_album: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanAction {
    Library,
    Pause,
    Resume,
    Cancel,
    Retry,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanCard {
    pub id: u64,
    pub label: String,
    pub detail: String,
    pub current: usize,
    pub total: usize,
    pub active: bool,
    pub attention: bool,
    pub pause: bool,
    pub resume: bool,
    pub cancel: bool,
    pub retry: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichmentJobCard {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub completed: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub skipped: usize,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub cleared: bool,
}

impl EnrichmentJobCard {
    pub fn effective_state(&self) -> &str {
        if self.state == "completed" && self.failed > 0 {
            "failed"
        } else if self.state.is_empty() {
            "idle"
        } else {
            &self.state
        }
    }

    pub fn is_active(&self) -> bool {
        is_active_state(self.effective_state())
    }

    pub fn is_terminal(&self) -> bool {
        is_terminal_state(self.effective_state())
    }

    pub fn is_visible(&self, filter: &str) -> bool {
        let state = self.effective_state();
        state != "idle"
            && !(self.is_terminal() && self.cleared)
            && state_matches_filter(state, false, filter)
    }

    pub fn detail_text(&self) -> String {
        self.detail_text_for(UiLocale::ZhCn)
    }

    pub fn detail_text_for(&self, locale: UiLocale) -> String {
        if !self.error.is_empty() {
            self.error.clone()
        } else if locale.is_en() {
            format!(
                "Done {}, failed {}, skipped {} / {}",
                self.completed, self.failed, self.skipped, self.total
            )
        } else {
            format!(
                "完成 {}，失败 {}，跳过 {} / {}",
                self.completed, self.failed, self.skipped, self.total
            )
        }
    }

    pub fn progress_ratio(&self) -> Option<f32> {
        (self.total > 0).then(|| {
            let done = self
                .completed
                .saturating_add(self.failed)
                .saturating_add(self.skipped);
            (done as f32 / self.total as f32).clamp(0.0, 1.0)
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessJobCard {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub processed: usize,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub current_title: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub cleared: bool,
}

impl LoudnessJobCard {
    pub fn effective_state(&self) -> &str {
        if self.state == "completed" && self.failed > 0 {
            "failed"
        } else if self.state.is_empty() {
            "idle"
        } else {
            &self.state
        }
    }

    pub fn is_active(&self) -> bool {
        is_active_state(self.effective_state())
    }

    pub fn is_terminal(&self) -> bool {
        is_terminal_state(self.effective_state())
    }

    pub fn is_visible(&self, filter: &str) -> bool {
        let state = self.effective_state();
        state != "idle"
            && !(self.is_terminal() && self.cleared)
            && state_matches_filter(state, false, filter)
    }

    pub fn detail_text(&self) -> String {
        self.detail_text_for(UiLocale::ZhCn)
    }

    pub fn detail_text_for(&self, locale: UiLocale) -> String {
        if !self.error.is_empty() {
            self.error.clone()
        } else if self.current_title.trim().is_empty() {
            if locale.is_en() {
                format!("{} / {}, failed {}", self.processed, self.total, self.failed)
            } else {
                format!("{} / {}，失败 {}", self.processed, self.total, self.failed)
            }
        } else if locale.is_en() {
            format!(
                "{} / {}, failed {} · {}",
                self.processed,
                self.total,
                self.failed,
                self.current_title.trim()
            )
        } else {
            format!(
                "{} / {}，失败 {} {}",
                self.processed,
                self.total,
                self.failed,
                self.current_title.trim()
            )
        }
    }

    pub fn progress_ratio(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.processed as f32 / self.total as f32).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdaterPhase {
    #[default]
    Idle,
    Resolving,
    Downloading,
    Retrying,
    Cancelling,
    Cancelled,
    Verifying,
    Ready,
    Installing,
    Error,
}

impl UpdaterPhase {
    pub const fn as_state_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Resolving => "resolving",
            Self::Downloading => "downloading",
            Self::Retrying => "retrying",
            Self::Cancelling => "cancelling",
            Self::Cancelled => "cancelled",
            Self::Verifying => "verifying",
            Self::Ready => "ready",
            Self::Installing => "installing",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterJobCard {
    #[serde(default)]
    pub checking: bool,
    #[serde(default)]
    pub phase: UpdaterPhase,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub received_bytes: u64,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub pending: bool,
}

impl UpdaterJobCard {
    pub const fn effective_state(&self) -> &'static str {
        if self.checking {
            "running"
        } else {
            self.phase.as_state_str()
        }
    }

    pub fn is_active(&self) -> bool {
        self.checking || is_active_state(self.effective_state())
    }

    pub fn is_visible(&self, filter: &str) -> bool {
        (self.checking || self.phase != UpdaterPhase::Idle)
            && state_matches_filter(self.effective_state(), false, filter)
    }

    pub fn can_cancel(&self) -> bool {
        matches!(
            self.phase,
            UpdaterPhase::Resolving
                | UpdaterPhase::Downloading
                | UpdaterPhase::Retrying
                | UpdaterPhase::Verifying
        )
    }

    pub fn can_retry(&self) -> bool {
        matches!(self.phase, UpdaterPhase::Error | UpdaterPhase::Cancelled)
    }

    pub fn can_install(&self) -> bool {
        !self.checking && self.phase == UpdaterPhase::Ready
    }

    pub fn detail_text(&self) -> String {
        self.detail_text_for(UiLocale::ZhCn)
    }

    pub fn detail_text_for(&self, locale: UiLocale) -> String {
        if !self.error.is_empty() {
            self.error.clone()
        } else if !self.message.is_empty() {
            self.message.clone()
        } else if self.checking {
            l(locale, "正在检查更新", "Checking for updates").to_string()
        } else {
            self.version.clone()
        }
    }

    pub fn progress_ratio(&self) -> Option<f32> {
        (self.total_bytes > 0)
            .then(|| (self.received_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadStatus {
    #[default]
    Queued,
    Preparing,
    Downloading,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub const fn as_state_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Preparing => "preparing",
            Self::Downloading => "downloading",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadIndexState {
    #[default]
    Unknown,
    Checking,
    Indexed,
    Missing,
    Submitted,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTaskCard {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub provider_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub quality_label: String,
    #[serde(default)]
    pub status: DownloadStatus,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub queue_position: Option<u64>,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub warning: String,
    #[serde(default)]
    pub index_state: DownloadIndexState,
    #[serde(default)]
    pub index_error: String,
    #[serde(default)]
    pub action_error: String,
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub cleared: bool,
}

impl DownloadTaskCard {
    pub fn is_active(&self) -> bool {
        is_active_state(self.status.as_state_str())
    }

    pub fn is_terminal(&self) -> bool {
        is_terminal_state(self.status.as_state_str())
    }

    pub fn is_visible(&self, filter: &str) -> bool {
        !(self.is_terminal() && self.cleared)
            && state_matches_filter(self.status.as_state_str(), false, filter)
    }

    pub fn status_label(&self) -> String {
        self.status_label_for(UiLocale::ZhCn)
    }

    pub fn status_label_for(&self, locale: UiLocale) -> String {
        match self.status {
            DownloadStatus::Queued => match self.queue_position {
                Some(pos) => {
                    if locale.is_en() {
                        format!("Queued #{pos}")
                    } else {
                        format!("排队中 #{pos}")
                    }
                }
                None => l(locale, "排队中", "Queued").to_string(),
            },
            DownloadStatus::Preparing => l(locale, "准备中", "Preparing").to_string(),
            DownloadStatus::Downloading => {
                let pct = (self.progress.clamp(0.0, 1.0) * 100.0).round() as u32;
                if locale.is_en() {
                    format!("Downloading {pct}%")
                } else {
                    format!("下载中 {pct}%")
                }
            }
            DownloadStatus::Completed => l(locale, "已完成", "Completed").to_string(),
            DownloadStatus::Failed => l(locale, "失败", "Failed").to_string(),
            DownloadStatus::Cancelled => l(locale, "已取消", "Cancelled").to_string(),
        }
    }

    pub const fn index_label(&self) -> &'static str {
        self.index_label_for(UiLocale::ZhCn)
    }

    pub const fn index_label_for(&self, locale: UiLocale) -> &'static str {
        match self.index_state {
            DownloadIndexState::Checking => l(locale, "正在检查曲库…", "Checking library…"),
            DownloadIndexState::Indexed => l(locale, "已在曲库", "In Library"),
            DownloadIndexState::Missing => l(locale, "尚未在曲库索引中", "Not yet indexed in library"),
            DownloadIndexState::Submitted => l(
                locale,
                "已提交索引；稍后可在曲库查看",
                "Submitted for indexing; check Library shortly",
            ),
            DownloadIndexState::Unknown | DownloadIndexState::Error => {
                l(locale, "无法确认曲库状态", "Unable to verify library status")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskNoticeRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub dedupe_key: String,
    #[serde(default)]
    pub kind: NoticeKind,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub time_label: String,
    #[serde(default)]
    pub action_label: Option<String>,
    #[serde(default)]
    pub action_pending: bool,
    #[serde(default)]
    pub download_task_id: Option<String>,
    #[serde(default)]
    pub attention: bool,
    #[serde(default)]
    pub unread: bool,
}

impl TaskNoticeRecord {
    pub fn matches_filter(&self, filter: &str) -> bool {
        match filter {
            "active" => false,
            "attention" => {
                self.attention
                    || self.action_label.is_some()
                    || matches!(self.kind, NoticeKind::Error | NoticeKind::Warning)
            }
            _ => true,
        }
    }
}

pub(crate) fn is_active_state(state: &str) -> bool {
    matches!(
        state,
        "queued"
            | "preparing"
            | "downloading"
            | "running"
            | "enriching"
            | "paused"
            | "cancelling"
            | "resolving"
            | "retrying"
            | "verifying"
            | "installing"
    )
}

pub(crate) fn is_terminal_state(state: &str) -> bool {
    matches!(state, "completed" | "failed" | "cancelled" | "error")
}

pub(crate) fn is_attention_state(state: &str) -> bool {
    matches!(state, "failed" | "error" | "ready" | "interrupted" | "attention")
}

pub(crate) fn state_matches_filter(state: &str, attention: bool, filter: &str) -> bool {
    match filter {
        "active" => is_active_state(state),
        "attention" => attention || is_attention_state(state),
        _ => true,
    }
}

pub(crate) fn state_label(state: &str, locale: UiLocale) -> &str {
    match state {
        "idle" => l(locale, "待命", "Idle"),
        "enriching" => l(locale, "信息补全中", "Enriching"),
        "running" => l(locale, "进行中", "Running"),
        "paused" => l(locale, "已暂停", "Paused"),
        "completed" => l(locale, "已完成", "Completed"),
        "cancelled" => l(locale, "已取消", "Cancelled"),
        "failed" => l(locale, "失败", "Failed"),
        "cancelling" => l(locale, "正在取消", "Cancelling"),
        "resolving" => l(locale, "准备更新", "Preparing Update"),
        "downloading" => l(locale, "正在下载", "Downloading"),
        "retrying" => l(locale, "正在重试", "Retrying"),
        "verifying" => l(locale, "校验中", "Verifying"),
        "ready" => l(locale, "可以安装", "Ready to Install"),
        "installing" => l(locale, "正在安装", "Installing"),
        "error" => l(locale, "失败", "Failed"),
        "interrupted" => l(locale, "已中断", "Interrupted"),
        other => other,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub scan: Option<ScanCard>,
    pub scan_notice: Option<ScanCard>,
    pub scan_notice_time: String,
    pub scan_error: String,
    pub generation: u64,
    pub loading: bool,
    pub writing: bool,
    pub error: String,
    pub message: String,
    pub filter: String,
    pub batch: Option<String>,
    pub offset: usize,
    pub records: bool,
    pub data: Value,
    pub technical: BTreeSet<String>,
    pub demands: String,
    pub demand_offset: usize,
    pub requery: String,
    pub source_offset: usize,
    pub choosing: bool,
    pub selected: Option<Value>,
    pub review: String,
    pub identity: Option<Box<ReleaseModel>>,
    #[serde(default)]
    pub auto_new_imports: bool,
    #[serde(default)]
    pub auto_history: bool,
    #[serde(default)]
    pub stopping_all: bool,
    #[serde(default)]
    pub identity_inbox_open: bool,
    #[serde(default)]
    pub identity_inbox_kind: String,
    #[serde(default)]
    pub identity_inbox_unresolved_only: bool,
    #[serde(default)]
    pub identity_inbox_offset: usize,
    #[serde(default)]
    pub identity_inbox_total: usize,
    #[serde(default)]
    pub identity_inbox_loading: bool,
    #[serde(default)]
    pub identity_inbox_items: Vec<IdentityInboxEntry>,
    #[serde(default)]
    pub enrichment: Option<EnrichmentJobCard>,
    #[serde(default)]
    pub loudness: Option<LoudnessJobCard>,
    #[serde(default)]
    pub updater: Option<UpdaterJobCard>,
    #[serde(default)]
    pub downloads: Vec<DownloadTaskCard>,
    #[serde(default)]
    pub downloads_error: String,
    #[serde(default)]
    pub notices: Vec<TaskNoticeRecord>,
    #[serde(default)]
    pub action_error: String,
}
impl Model {
    pub fn filter(&self) -> &str {
        if self.filter.is_empty() {
            "all"
        } else {
            &self.filter
        }
    }
    pub fn identity_inbox_kind(&self) -> &str {
        if self.identity_inbox_kind.is_empty() {
            "all"
        } else {
            &self.identity_inbox_kind
        }
    }
    pub fn row(&self, id: &str) -> Option<&Value> {
        self.data["items"]
            .as_array()?
            .iter()
            .find(|v| v["id"] == id)
    }

    pub fn active_job_count(&self) -> usize {
        let meta_active = ["queued", "running", "retry_wait"]
            .iter()
            .map(|key| n(&self.data["counts"], key))
            .sum::<usize>();
        let scan_active = usize::from(self.scan.as_ref().is_some_and(|s| s.active));
        let enrich_active = usize::from(self.enrichment.as_ref().is_some_and(|e| e.is_active()));
        let loudness_active = usize::from(self.loudness.as_ref().is_some_and(|l| l.is_active()));
        let updater_active = usize::from(self.updater.as_ref().is_some_and(|u| u.is_active()));
        let downloads_active = self.downloads.iter().filter(|d| d.is_active()).count();
        meta_active
            + scan_active
            + enrich_active
            + loudness_active
            + updater_active
            + downloads_active
    }

    /// Tombstones terminal non-update cards and clears notice history (`Action::Clear` parity).
    pub fn clear_completed(&mut self) {
        if let Some(enrichment) = self.enrichment.as_mut()
            && enrichment.is_terminal()
        {
            enrichment.cleared = true;
        }
        if let Some(loudness) = self.loudness.as_mut()
            && loudness.is_terminal()
        {
            loudness.cleared = true;
        }
        for download in &mut self.downloads {
            if download.is_terminal() {
                download.cleared = true;
            }
        }
        // Updater card is never cleared by `Action::Clear` (`TaskCenter.vue:156`).
        self.notices.clear();
        self.scan_notice = None;
    }
}
fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}
fn col() -> Div {
    div().min_w_0().flex().flex_col()
}
fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_owned()
}
fn n(v: &Value, k: &str) -> usize {
    v[k].as_u64().unwrap_or(0) as usize
}
struct Ui<'a> {
    m: &'a Model,
    p: &'a BohrPalette,
    bus: DialogsActions,
    order: Rc<RefCell<Vec<FocusHandle>>>,
    locale: UiLocale,
}
/// The staging page displays the same durable records without the notification shell.
pub(crate) fn embedded_records(m:&Model,bus:DialogsActions,scroll:&gpui::ScrollHandle,w:&mut Window,cx:&mut App)->AnyElement{
    if m.data["total"].as_u64().unwrap_or(0) == 0 && !(m.data.is_null() && m.loading) && m.error.is_empty() && m.batch.is_none() {
        return div().into_any_element();
    }
    let p=cx.global::<ActiveThemeState>().palette.clone();
    let u=Ui{m,p:&p,bus,order:Rc::new(RefCell::new(vec![])),locale:ActiveLocaleState::current(cx)};
    let mut body=col().text_size(px(13.)).line_height(px(20.15)).text_color(p.neutral_500)
        .child(row().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.neutral_900).child("音乐资料"))
            .child(u.button("refresh","刷新状态",Action::Refresh,!m.loading&&!m.writing,"action",w,cx)));
    if !m.error.is_empty(){body=body.child(div().text_color(p.danger).child(m.error.clone()));}
    if !m.data.is_null() {
        let active = ["queued", "running", "retry_wait"].iter().map(|key| n(&m.data["counts"], key)).sum::<usize>();
        let blocked = n(&m.data["counts"], "blocked");
        let mut summary = if active == 0 {
            l(u.locale, "后台空闲", "Background Idle").to_owned()
        } else if u.locale.is_en() {
            format!("{active} background queries")
        } else {
            format!("后台查询 {active} 条")
        };
        if blocked > 0 {
            summary.push_str(&if u.locale.is_en() {format!(" · {blocked} source-blocked")} else {format!(" · {blocked} 条查询的资料源受阻")});
        }
        body = body.child(div().my(px(6.)).child(summary));
    }
    if !m.message.is_empty(){body=body.child(m.message.clone());}
    if let Some(batch)=&m.batch{body=body.child(format!("当前需求批次：{batch}")).child(u.button("batch-clear","查看全部批次",Action::Batch(None),!m.writing,"action",w,cx));}
    for(i,t)in m.data["items"].as_array().into_iter().flatten().enumerate(){body=body.child(u.task(t,i,scroll,w,cx));}
    body.child(u.pager("任务","任务","Tasks",&m.data,10,Action::Page,w,cx)).into_any_element()
}
impl Ui<'_> {
    fn raw_button(
        &self,
        key: String,
        label: &str,
        action: Action,
        on: bool,
        style: &str,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let p = self.p;
        let audit = key.clone();
        let g = self.m.generation;
        let bus = self.bus.clone();
        let icon = matches!(key.as_str(), "tc-close" | "tc-dnd");
        let quiet = style == "switch-on";
        let open = style == "selected";
        let danger = style == "danger";
        let plain = matches!(style, "plain" | "summary" | "tab");
        let record_intent=match style{"record-success"=>Some(p.success),"record-error"=>Some(p.danger),"record-warning"=>Some(p.warning),"record-info"=>Some(p.primary),_=>None};
        let color = if record_intent.is_some(){p.neutral_900}else if danger {
            p.danger
        } else if style == "summary" {
            p.neutral_500
        } else {
            p.neutral_900
        };
        let mut b = div()
            .id(key.clone())
            .accessibility_id(key.clone())
            .role(if key == "tc-dnd" {
                gpui::Role::Switch
            } else {
                gpui::Role::Button
            })
            .aria_label(label.to_owned())
            .when(key == "tc-dnd", |e| e.aria_toggled(quiet.into()))
            .text_color(color)
            .text_size(px(if style == "summary" { 13. } else { 12. }))
            .line_height(px(if key == "tc-clear" { 16.5 } else { 19.8 }))
            .rounded(px(7.))
            .when(danger, |e| e.bg(p.danger.opacity(0.12)))
            .when(!plain && !icon && !danger, |e| {
                e.bg(record_intent.unwrap_or(p.primary).opacity(if open { 0.16 } else { 0.10 }))
            })
            .when(style != "summary" && !icon, |e| {
                if key == "tc-clear" {
                    e.text_size(px(11.)).px(px(7.)).py(px(5.)).min_h(px(28.))
                } else {
                    e.px(px(10.)).py(px(6.))
                }
            })
            .when(open, |e| e.font_weight(FontWeight::SEMIBOLD))
            .when(icon, |e| {
                e.size(px(32.)).flex().items_center().justify_center()
            })
            .when(style == "summary", |e| e.py(px(2.)))
            .when(matches!(style, "selected" | "tab"), |e| {
                e.aria_toggled(open.into())
            })
            .when(!icon, |e| e.child(label.to_owned()))
            .when(record_intent.is_some(),|e|e.flex().items_center().gap(px(6.)).font_weight(FontWeight::SEMIBOLD)
                .child(twilight_ui::icons::prime_icon("arrow-right",px(10.),p.neutral_900)))
            .when(icon, |e| {
                e.child(twilight_ui::icons::prime_icon(
                    if key == "tc-close" { "times" } else { "moon" },
                    px(14.),
                    if quiet { p.primary } else { color },
                ))
            });
        if on {
            let f = w
                .use_keyed_state(format!("{key}-focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            self.order.borrow_mut().push(f.clone());
            let click = f.clone();
            let cmd = action.clone();
            let target=key.clone();
            let keys = bus.clone();
            let accent = p.primary;
            b = b
                .track_focus(&f)
                .tab_stop(true)
                .cursor_pointer()
                .focus_visible(move |s| s.border_1().border_color(accent))
                .hover(|s| s.bg(p.hover_bg))
                .on_click(move |_, w, cx| {
                    click.focus(w,cx);if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some(){cx.update_global::<twilight_ui::audit::NativeUiAudit,_>(|a,_|{a.values.insert("tc-click".into(),format!("{target}:{g}"));});}
                    bus.dispatch(&DialogsAction::Archive(g,cmd.clone()));
                })
                .on_key_down(move |e, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                        keys.dispatch(&DialogsAction::Archive(g, action.clone()));
                        w.prevent_default();
                        cx.stop_propagation();
                    }
                });
        } else {
            b = b.opacity(0.45)
        }
        div()
            .flex()
            .on_children_prepainted(move |bounds, _, cx| {
                twilight_ui::audit::record(audit.clone(), bounds, cx)
            })
            .child(b)
            .into_any_element()
    }
    fn button(
        &self,
        key: &str,
        label: &str,
        action: Action,
        on: bool,
        style: &str,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.raw_button(format!("tc-{key}"), label, action, on, style, w, cx)
    }
    fn progress_bar(&self, ratio: Option<f32>) -> AnyElement {
        // Chromium's native 5px progress control paints a 3px track in its content box.
        let mut bar = div().w_full().h(px(3.)).mt(px(4.)).mb(px(6.)).rounded(px(2.))
            .border_1().border_color(gpui::rgb(0xa6a6a6)).bg(gpui::rgb(0xe0e0e0)).overflow_hidden();
        if let Some(r) = ratio {
            bar = bar.child(
                div()
                    .h_full()
                    .w(gpui::relative(r.clamp(0., 1.)))
                    .rounded(px(3.))
                    .bg(self.p.primary),
            );
        } else {
            bar = bar.child(
                div()
                    .h_full()
                    .w(gpui::relative(0.35))
                    .rounded(px(3.))
                    .bg(self.p.primary.opacity(0.65)),
            );
        }
        bar.into_any_element()
    }
    fn download_result_actions(
        &self,
        prefix: &str,
        task: &DownloadTaskCard,
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let locale = self.locale;
        let p = self.p;
        let busy = task.pending || self.m.writing;
        let mut actions = row()
            .gap(px(6.))
            .mt(px(4.))
            .child(self.button(
                &format!("{prefix}-play"),
                l(locale, "播放本地文件", "Play Local File"),
                Action::DownloadPlay(task.id.clone()),
                !busy,
                "action",
                w,
                cx,
            ))
            .child(self.button(
                &format!("{prefix}-reveal"),
                l(locale, "打开目录", "Open Folder"),
                Action::DownloadReveal(task.id.clone()),
                !busy,
                "action",
                w,
                cx,
            ));
        if matches!(
            task.index_state,
            DownloadIndexState::Missing | DownloadIndexState::Submitted
        ) {
            let add_label = if task.index_state == DownloadIndexState::Submitted {
                l(locale, "重新索引", "Re-index")
            } else {
                l(locale, "加入曲库（复制）", "Add to Library (Copy)")
            };
            actions = actions.child(self.button(
                &format!("{prefix}-add"),
                add_label,
                Action::DownloadAddToLibrary(task.id.clone()),
                !busy,
                "action",
                w,
                cx,
            ));
        }
        let mut block = col()
            .gap(px(6.))
            .mt(px(4.))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.neutral_500)
                    .child(task.index_label_for(locale)),
            );
        if !task.index_error.is_empty() {
            block = block.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.danger)
                    .child(task.index_error.clone()),
            );
        }
        block = block.child(actions);
        if !task.action_error.is_empty() {
            block = block.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.danger)
                    .child(task.action_error.clone()),
            );
        }
        block
    }
    fn identity_inbox(
        &self,
        scroll: &gpui::ScrollHandle,
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let locale = self.locale;
        let m = self.m;
        let p = self.p;
        let active_kind = m.identity_inbox_kind();
        let can = !m.writing && !m.identity_inbox_loading;
        let mut kinds = row().gap(px(4.));
        for (k, label) in [
            ("all", l(locale, "全部", "All")),
            ("album_project", l(locale, "专辑", "Album")),
            ("release", l(locale, "发行版", "Release")),
            ("artist", l(locale, "艺术家", "Artist")),
            ("recording", l(locale, "录音", "Recording")),
        ] {
            kinds = kinds.child(self.raw_button(
                format!("identity-review-inbox-kind-{k}"),
                label,
                Action::IdentityInboxKind(k.into()),
                !m.writing,
                if active_kind == k { "selected" } else { "tab" },
                w,
                cx,
            ));
        }
        let mut section = col()
            .flex_shrink_0()
            .pt(px(12.))
            .gap(px(8.))
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.neutral_900)
                            .child(if locale.is_en() {
                                format!("Identity Review Inbox ({})", m.identity_inbox_total)
                            } else {
                                format!("身份复核收件箱（{}）", m.identity_inbox_total)
                            }),
                    )
                    .child(self.raw_button(
                        "identity-review-inbox-unresolved".into(),
                        if m.identity_inbox_unresolved_only {
                            l(locale, "☑ 仅看未解决", "☑ Unresolved Only")
                        } else {
                            l(locale, "☐ 仅看未解决", "☐ Unresolved Only")
                        },
                        Action::ToggleIdentityInboxUnresolved,
                        !m.writing,
                        if m.identity_inbox_unresolved_only {
                            "selected"
                        } else {
                            "action"
                        },
                        w,
                        cx,
                    )),
            )
            .child(kinds);
        if m.identity_inbox_loading {
            section = section.child(l(
                locale,
                "正在读取待复核身份…",
                "Loading pending identity reviews…",
            ));
        } else if m.identity_inbox_items.is_empty() {
            section = section.child(l(
                locale,
                "当前筛选条件下没有待复核的身份候选。",
                "No pending identity candidates under this filter.",
            ));
        } else {
            for (i, item) in m.identity_inbox_items.iter().enumerate() {
                let kind_label = match item.kind.as_str() {
                    "album_project" => l(locale, "专辑", "Album"),
                    "release" => l(locale, "发行版", "Release"),
                    "artist" => l(locale, "艺术家", "Artist"),
                    "recording" => l(locale, "录音", "Recording"),
                    other => other,
                };
                let sample = if !item.sample_provider.is_empty() || !item.sample_title.is_empty() {
                    format!(
                        "{} · {}{}",
                        item.sample_provider,
                        item.sample_title,
                        if item.sample_album.is_empty() {
                            String::new()
                        } else {
                            format!(" ({})", item.sample_album)
                        }
                    )
                } else {
                    String::new()
                };
                let is_open = m.review == item.entity_id;
                let mut card = col()
                    .flex_shrink_0()
                    .gap(px(4.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(
                        row()
                            .justify_between()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.neutral_900)
                                    .child(format!("{} · {}", kind_label, item.name)),
                            )
                            .child(self.raw_button(
                                format!("identity-review-inbox-row-{i}"),
                                if is_open {
                                    l(locale, "收起核对", "Hide Review")
                                } else {
                                    l(locale, "核对身份", "Review Identity")
                                },
                                Action::IdentityInboxReview(item.entity_id.clone()),
                                can,
                                if is_open { "selected" } else { "action" },
                                w,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(p.neutral_500)
                            .child(if locale.is_en() {
                                format!(
                                    "{} {}{}",
                                    item.candidate_count,
                                    if item.candidate_count == 1 {
                                        "candidate"
                                    } else {
                                        "candidates"
                                    },
                                    if item.subtitle.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · {}", item.subtitle)
                                    }
                                )
                            } else {
                                format!(
                                    "{} 个候选{}",
                                    item.candidate_count,
                                    if item.subtitle.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · {}", item.subtitle)
                                    }
                                )
                            }),
                    );
                if !sample.is_empty() {
                    card = card.child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.neutral_500)
                            .child(if locale.is_en() {
                                format!("Sample: {sample}")
                            } else {
                                format!("示例：{sample}")
                            }),
                    );
                }
                if is_open
                    && let Some(model) = &m.identity
                {
                    if model.identity.is_some() {
                        card = card.child(crate::album_rating::task_identity(
                            model,
                            m.generation,
                            self.bus.clone(),
                            self.order.clone(),
                            scroll,
                            w,
                            cx,
                        ));
                    } else if model.busy {
                        card = card.child(l(
                            locale,
                            "正在读取当前身份…",
                            "Loading current identity…",
                        ));
                    } else if !model.error.is_empty() {
                        card = card.child(model.error.clone());
                    }
                }
                section = section.child(card);
            }
            const STEP: usize = 10;
            let off = m.identity_inbox_offset;
            let tot = m.identity_inbox_total;
            let len = m.identity_inbox_items.len();
            if tot > STEP {
                section = section.child(
                    row()
                        .justify_between()
                        .child(self.raw_button(
                            "identity-review-inbox-prev".into(),
                            l(locale, "上一页", "Previous"),
                            Action::IdentityInboxPage(off.saturating_sub(STEP)),
                            off > 0 && can,
                            "action",
                            w,
                            cx,
                        ))
                        .child(format!("{}–{} / {}", off + 1, off + len, tot))
                        .child(self.raw_button(
                            "identity-review-inbox-next".into(),
                            l(locale, "下一页", "Next"),
                            Action::IdentityInboxPage(off + STEP),
                            off + len < tot && can,
                            "action",
                            w,
                            cx,
                        )),
                );
            }
        }
        section
    }
    fn pager(
        &self,
        id_prefix: &str,
        zh_label: &str,
        en_label: &str,
        v: &Value,
        step: usize,
        action: impl Fn(usize) -> Action,
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let locale = self.locale;
        let off = n(v, "offset");
        let tot = n(v, "total");
        let len = v["items"].as_array().map_or(0, Vec::len);
        let prev_text = if locale.is_en() {
            format!("Previous {en_label}")
        } else {
            format!("上一页{zh_label}")
        };
        let next_text = if locale.is_en() {
            format!("Next {en_label}")
        } else {
            format!("下一页{zh_label}")
        };
        row()
            .flex_shrink_0()
            .justify_between()
            .when(tot > step, |r| {
                r.child(self.button(
                    &format!("{id_prefix}-prev"),
                    &prev_text,
                    action(off.saturating_sub(step)),
                    off > 0 && !self.m.writing,
                    "action",
                    w,
                    cx,
                ))
                .child(format!("{}–{} / {}", off + 1, off + len, tot))
                .child(self.button(
                    &format!("{id_prefix}-next"),
                    &next_text,
                    action(off + step),
                    off + len < tot && !self.m.writing,
                    "action",
                    w,
                    cx,
                ))
            })
    }
    fn task(
        &self,
        t: &Value,
        idx: usize,
        scroll: &gpui::ScrollHandle,
        w: &mut Window,
        cx: &mut App,
    ) -> Div {
        let locale = self.locale;
        let id = text(t, "id");
        let m = self.m;
        let p = self.p;
        let can = !m.loading && !m.writing && m.error.is_empty();
        let b = |key: &str, label: &str, intent: Action, w: &mut Window, cx: &mut App| {
            self.button(
                &format!("job-{idx}-{key}"),
                label,
                intent,
                can,
                "action",
                w,
                cx,
            )
        };
        let manage = |label: &str, w: &mut Window, cx: &mut App| {
            b(
                "review",
                if m.review == id {
                    l(locale, "关闭身份复核", "Close Review")
                } else {
                    label
                },
                Action::Review(id.clone()),
                w,
                cx,
            )
        };
        let mut record = col()
            .flex_shrink_0()
            .gap(px(6.))
            .py(px(16.))
            .border_b_1()
            .border_color(p.card_border)
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.neutral_900)
                            .child(text(t, "title")),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(p.neutral_500.opacity(0.08))
                            .text_size(px(11.))
                            .child(text(t, "stateLabel")),
                    ),
            );
        if !t["reason"].is_null() && matches!(t["state"].as_str(), Some("failed" | "blocked")) {
            record = record.child(text(t, "reasonLabel"));
        }
        if t["state"] == "retry_wait" {
            let time =
                chrono::DateTime::from_timestamp_millis(t["nextAttemptAt"].as_i64().unwrap_or(0))
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%Y/%m/%d %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_default();
            let attempts = n(t, "attempts");
            record = record.child(if locale.is_en() {
                format!("Next retry: {time} · {attempts} attempts")
            } else {
                format!("下次重试：{time} · 已尝试 {attempts} 次")
            });
        }
        if t["state"] == "blocked" {
            record = record.child(l(
                locale,
                "请先恢复资料源的登录、权限或可用性，再从对应条目重新查询。",
                "Restore sign-in, permissions, or availability for this metadata source, then re-query from the item.",
            ));
        }
        if t["type"] == "legacy" {
            record = record.child(l(
                locale,
                "在原专辑资料入口查看结果、取消批次或重新查询。",
                "View results, cancel batches, or re-query in the legacy album metadata view.",
            ));
        }
        let mut actions = row().justify_end();
        if t["entity"].is_object() && t["state"] == "needs_review" {
            actions = actions.child(manage(l(locale, "核对身份", "Review Identity"), w, cx));
        }
        if t["restart"] == true {
            actions = actions.child(b(
                "retry",
                l(locale, "重新查询", "Re-query"),
                Action::Retry(id.clone()),
                w,
                cx,
            ));
        }
        if t["requery"] == true {
            actions = actions.child(b(
                "requery",
                if m.requery == id {
                    l(locale, "收起重新查询", "Hide Re-query")
                } else {
                    l(locale, "重新查询", "Re-query")
                },
                Action::Requery(id.clone()),
                w,
                cx,
            ));
        }
        record = record.child(actions);
        if m.requery == id && t["requery"] == true {
            let mut section = col()
                .p(px(12.))
                .gap(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.primary.opacity(0.04))
                .child(l(locale, "重新查询资料", "Re-query Metadata"))
                .child(l(
                    locale,
                    "选择当前仍在库、身份已确认的条目作为查询来源；这会联网补资料，不会覆盖手动内容。",
                    "Select a confirmed in-library item as the query source; fetches online metadata without overwriting manual edits.",
                ));
            if m.batch.is_some() {
                section = section.child(l(
                    locale,
                    "仅处理此批次当前页中明确选中的任务；已取消的旧需求不会恢复。",
                    "Processes only tasks explicitly selected on the current page of this batch; cancelled demands stay cancelled.",
                ));
            }
            section = section.child(row().justify_between().child(text(t, "title")).child(b(
                "sources",
                l(locale, "选择库内条目", "Choose Library Item"),
                Action::Sources(id.clone(), 0),
                w,
                cx,
            )));
            let s = &m.data["sources"];
            if s["jobId"] == id {
                if n(s, "total") == 0 {
                    section = section.child(l(
                        locale,
                        "没有有效的库内关联，请从条目资料页重新核对身份。",
                        "No valid library link found; re-verify identity from the item's metadata page.",
                    ));
                }
                for (i, item) in s["items"].as_array().into_iter().flatten().enumerate() {
                    let ent = text(&item["entity"], "id");
                    let label = format!(
                        "{} · {} · {}",
                        text(&item["entity"], "title"),
                        providers(item),
                        ent.chars().take(8).collect::<String>()
                    );
                    section = section.child(
                        self.button(
                            &format!("source-{i}"),
                            &label,
                            Action::SelectSource(id.clone(), ent.clone()),
                            can,
                            if m.selected
                                .as_ref()
                                .is_some_and(|v| v["entity"]["id"] == ent)
                            {
                                "selected"
                            } else {
                                "action"
                            },
                            w,
                            cx,
                        ),
                    );
                }
                section = section.child(self.pager(
                    "来源",
                    "来源",
                    "Sources",
                    s,
                    6,
                    |n| Action::Sources(id.clone(), n),
                    w,
                    cx,
                ));
            }
            if let Some(s) = &m.selected {
                section = section.child(if locale.is_en() {
                    format!("Selected: {} · {}", text(&s["entity"], "title"), providers(s))
                } else {
                    format!("已选择：{} · {}", text(&s["entity"], "title"), providers(s))
                });
            }
            let sel_count = usize::from(m.selected.is_some());
            let submit_label = if locale.is_en() {
                format!("Re-query Selected Online ({sel_count})")
            } else {
                format!("联网重新查询所选（{sel_count}）")
            };
            section = section.child(self.button(
                "requery-submit",
                &submit_label,
                Action::Submit(id.clone()),
                can && m.selected.is_some(),
                "action",
                w,
                cx,
            ));
            record = record.child(section);
        }
        let expanded = m.technical.contains(&id);
        record = record.child(self.button(
            &format!("job-{idx}-technical"),
            if expanded {
                l(locale, "▾ 技术详情与任务控制", "▾ Technical Details & Controls")
            } else {
                l(locale, "▸ 技术详情与任务控制", "▸ Technical Details & Controls")
            },
            Action::Technical(id.clone()),
            !m.writing,
            "summary",
            w,
            cx,
        ));
        if expanded {
            record = record.child(
                [
                    text(t, "kindLabel"),
                    text(t, "typeLabel"),
                    text(t, "provider"),
                    text(t, "language"),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            );
            for k in ["outcomeLabel", "reasonLabel"] {
                if !text(t, k).is_empty() {
                    record = record.child(text(t, k));
                }
            }
            let mut controls = row().justify_end();
            if t["entity"].is_object() && t["state"] != "needs_review" {
                controls = controls.child(manage(l(locale, "管理身份", "Manage Identity"), w, cx));
            }
            record = record.child(controls.child(b(
                "demands",
                &(if m.demands == id {
                    l(locale, "收起当前需求", "Hide Active Demands").into()
                } else if locale.is_en() {
                    format!("Active Demands ({})", n(t, "demandCount"))
                } else {
                    format!("当前需求（{}）", n(t, "demandCount"))
                }),
                Action::Demands(id.clone()),
                w,
                cx,
            )));
            let d = &m.data["demands"];
            if m.demands == id && d["jobId"] == id {
                if n(d, "total") == 0 {
                    record = record.child(l(
                        locale,
                        "没有当前需求。任务记录仍保留。",
                        "No active demands. Task history is preserved.",
                    ));
                } else if t["type"] != "legacy" {
                    record = record.child(l(
                        locale,
                        "取消仅移除此任务的一项需求；其他需求仍会继续，已保存资料保留。",
                        "Cancelling removes only one demand for this task; other demands and saved metadata stay.",
                    ));
                }
                for (i, a) in d["items"].as_array().into_iter().flatten().enumerate() {
                    let batch = text(a, "batchId");
                    let name = if a["automatic"] != true {
                        l(locale, "显式需求", "Manual Demand")
                    } else if a["origin"] == "new" {
                        l(locale, "新入库自动需求", "Auto Demand (New Import)")
                    } else {
                        l(locale, "历史自动需求", "Auto Demand (History)")
                    };
                    let mut r = row().justify_end().child(b(
                        &format!("batch-{i}"),
                        l(locale, "查看此批次任务", "View Batch Tasks"),
                        Action::Batch(Some(batch.clone())),
                        w,
                        cx,
                    ));
                    if a["canCancel"] == true {
                        r = r.child(b(
                            &format!("cancel-{i}"),
                            l(locale, "取消此项需求", "Cancel Demand"),
                            Action::Cancel(id.clone(), batch.clone()),
                            w,
                            cx,
                        ));
                    }
                    record = record.child(format!("{name} · {batch}")).child(r);
                }
                record = record.child(self.pager(
                    "需求",
                    "需求",
                    "Demands",
                    d,
                    6,
                    Action::DemandPage,
                    w,
                    cx,
                ));
            }
        }
        if m.review == id
            && let Some(model) = &m.identity
        {
            if model.identity.is_some() {
                record = record.child(crate::album_rating::task_identity(
                    model,
                    m.generation,
                    self.bus.clone(),
                    self.order.clone(),
                    scroll,
                    w,
                    cx,
                ));
            } else if model.busy {
                record = record.child(l(
                    locale,
                    "正在读取当前身份…",
                    "Loading current identity…",
                ));
            } else if !model.error.is_empty() {
                record = record.child(model.error.clone()).child(b(
                    "read-again",
                    l(locale, "读取最新身份", "Reload Identity"),
                    Action::Identity(
                        model.generation,
                        ReleaseIntent::Identity(crate::album_rating::IdentityIntent::Read),
                    ),
                    w,
                    cx,
                ));
            }
        }
        record
    }
}
fn providers(s: &Value) -> String {
    s["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" / ")
}
pub(super) fn panel(
    h: &DialogsHostView,
    w: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let m = &h.model.task_archive;
    let theme=ActiveThemeState::for_window(w,cx);
    let mut p=cx.global::<ActiveThemeState>().palette.clone();
    let css=|name:&str|theme.and_then(|t|t.runtime.css_variables.get(name)).and_then(|c|twilight_ui::parse_css_color(c));
    let surface=css("--te-surface").or_else(||css("--te-app-bg")).unwrap_or(p.app_bg).opacity(0.96);
    p.card_border=css("--te-border").unwrap_or_else(||rgb(0x9ca3af).into()).opacity(0.28);
    p.neutral_900=css("--te-text").or_else(||css("--color-text")).unwrap_or(p.neutral_900);
    p.neutral_500=css("--te-settings-text-muted").or_else(||css("--te-text-secondary")).unwrap_or(p.neutral_500);
    p.primary=css("--te-primary-500").unwrap_or(p.primary);p.success=css("--te-success-500").unwrap_or(p.success);p.danger=css("--te-danger-500").unwrap_or(p.danger);
    let warning=css("--te-warning-500").unwrap_or_else(||rgb(0xf59e0b).into());p.warning=warning;
    let order = Rc::new(RefCell::new(vec![]));
    let u = Ui {
        m,
        p: &p,
        bus: h.actions.clone(),
        order: order.clone(),
        locale,
    };
    let max = (w.viewport_size().height.as_f32() - 68.).clamp(130., 620.);
    let width = (w.viewport_size().width.as_f32() - 32.).clamp(160., 392.);
    let handle = w
        .use_keyed_state("task-archive-scroll", cx, |_, _| gpui::ScrollHandle::new())
        .read(cx)
        .clone();
    let active = ["queued", "running", "retry_wait"]
        .iter()
        .map(|key| n(&m.data["counts"], key))
        .sum::<usize>();
    let mut title = col().gap(px(7.)).child(
        div()
            .text_size(px(16.))
            .line_height(px(18.88))
            .font_weight(FontWeight(650.))
            .child(l(locale, "任务与通知", "Tasks & Notifications")),
    );
    let all_active = m.active_job_count();
    if all_active > 0 {
        title = title.child(
            div()
                .text_size(px(11.))
                .text_color(p.neutral_500)
                .line_height(px(13.75))
                .child(if locale.is_en() {
                    format!(
                        "{all_active} active {}",
                        if all_active == 1 { "task" } else { "tasks" }
                    )
                } else {
                    format!("{all_active} 项任务进行中")
                }),
        );
    }
    let header = row()
        .flex_shrink_0()
        .justify_between()
        .px(px(20.))
        .py(px(16.))
        .border_b_1()
        .border_color(p.card_border)
        .child(title)
        .child(
            row()
                .child(u.button(
                    "dnd",
                    l(locale, "勿扰模式", "Do Not Disturb"),
                    Action::Dnd,
                    true,
                    if h.model.do_not_disturb {
                        "switch-on"
                    } else {
                        "switch-off"
                    },
                    w,
                    cx,
                ))
                .child(u.button(
                    "close",
                    l(locale, "关闭任务与通知", "Close Tasks & Notifications"),
                    Action::Close,
                    true,
                    "plain",
                    w,
                    cx,
                )),
        );
    let mut tabs = row()
        .gap(px(6.))
        .flex_shrink_0()
        .px(px(20.))
        .py(px(12.))
        .border_b_1()
        .border_color(p.card_border);
    for (key, label) in [
        ("all", l(locale, "全部", "All")),
        ("active", l(locale, "进行中", "Active")),
        ("attention", l(locale, "需处理", "Attention")),
    ] {
        tabs = tabs.child(u.button(
            &format!("filter-{key}"),
            label,
            Action::Filter(key.into()),
            !m.writing,
            if !m.identity_inbox_open && m.filter() == key {
                "selected"
            } else {
                "tab"
            },
            w,
            cx,
        ));
    }
    let metadata_total = n(&m.data,"total");
    if m.identity_inbox_open || m.identity_inbox_total>0 || metadata_total>0 {
    let inbox_btn_label = if m.identity_inbox_total > 0 {
        if locale.is_en() {
            format!("Identity Inbox ({})", m.identity_inbox_total)
        } else {
            format!("身份复核收件箱 ({})", m.identity_inbox_total)
        }
    } else {
        l(locale, "身份复核收件箱", "Identity Inbox").to_string()
    };
    tabs = tabs.child(u.button(
        "identity-inbox-toggle",
        &inbox_btn_label,
        Action::ToggleIdentityInbox,
        !m.writing,
        if m.identity_inbox_open {
            "selected"
        } else {
            "tab"
        },
        w,
        cx,
    ));
    }
    let has_active_enrichment = active > 0
        || n(&m.data["counts"], "active") > 0
        || m.stopping_all
        || m.enrichment.as_ref().is_some_and(EnrichmentJobCard::is_active);
    // Scheduling controls belong to metadata work. They must not insert a toolbar
    // ahead of an unrelated scan, update or download in an otherwise empty center.
    let scheduler_strip=(has_active_enrichment || metadata_total>0 || m.identity_inbox_open).then(||{
    let mut scheduler_strip = row()
        .gap(px(6.))
        .flex_shrink_0()
        .px(px(20.))
        .py(px(8.))
        .border_b_1()
        .border_color(p.card_border)
        .child(u.button(
            "auto-enrichment-new",
            if m.auto_new_imports {
                l(locale, "新入库自动补全: 开", "Auto-enrich New Imports: On")
            } else {
                l(locale, "新入库自动补全: 关", "Auto-enrich New Imports: Off")
            },
            Action::ToggleAutoNewImports,
            !m.writing,
            if m.auto_new_imports {
                "selected"
            } else {
                "plain"
            },
            w,
            cx,
        ))
        .child(u.button(
            "auto-enrichment-history",
            if m.auto_history {
                l(locale, "历史曲库补全: 开", "Backfill Library: On")
            } else {
                l(locale, "历史曲库补全: 关", "Backfill Library: Off")
            },
            Action::ToggleAutoHistory,
            !m.writing,
            if m.auto_history { "selected" } else { "plain" },
            w,
            cx,
        ));
    if has_active_enrichment {
        scheduler_strip = scheduler_strip.child(u.button(
            "stop-all-enrichment",
            if m.stopping_all {
                l(locale, "正在停止补全…", "Stopping Enrichment…")
            } else {
                l(locale, "停止全部补全", "Stop All Enrichment")
            },
            Action::StopAllEnrichment,
            !m.writing && !m.stopping_all,
            "danger",
            w,
            cx,
        ));
    }
        scheduler_strip
    });
    let tot = metadata_total;
    let blocked = n(&m.data["counts"], "blocked");
    let show = tot > 0 || m.batch.is_some() || !m.error.is_empty() || m.loading && m.data.is_null();
    let scrolling = handle.max_offset().y > px(0.);
    let mut content = col()
        .id("tc-body")
        .track_scroll(&handle)
        .overflow_y_scroll()
        .min_h_0()
        .max_h(px(max))
        .pb(px(16.))
        .pl(px(20.))
        .pr(px(if scrolling { 30. } else { 20. }))
        .text_size(px(13.))
        .line_height(px(20.8))
        .text_color(p.neutral_500);
    let scan = m.scan.as_ref().filter(|s| {
        m.filter() == "all"
            || m.filter() == "active" && s.active
            || m.filter() == "attention" && s.attention
    });
    let enrichment = m.enrichment.as_ref().filter(|e| e.is_visible(m.filter()));
    let loudness = m.loudness.as_ref().filter(|l| l.is_visible(m.filter()));
    let updater = m.updater.as_ref().filter(|u| u.is_visible(m.filter()));
    let downloads: Vec<_> = m
        .downloads
        .iter()
        .filter(|d| d.is_visible(m.filter()))
        .collect();
    let has_bg_jobs = scan.is_some()
        || enrichment.is_some()
        || loudness.is_some()
        || updater.is_some()
        || !downloads.is_empty()
        || !m.downloads_error.is_empty()
        || !m.action_error.is_empty();
    let notice_current = m.scan.is_none();
    let notification = m.scan_notice.as_ref().filter(|n| {
        m.filter() == "all" || m.filter() == "attention" && (notice_current || n.attention)
    });
    let notice_records: Vec<_> = m
        .notices
        .iter()
        .filter(|nr| nr.matches_filter(m.filter()))
        .collect();
    if m.identity_inbox_open {
        content = content.child(u.identity_inbox(&handle, w, cx));
    } else {
        if has_bg_jobs {
            content = content.child(
                div()
                    .pt(px(16.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(l(locale, "后台任务", "Background Tasks")),
            );
            if !m.action_error.is_empty() {
                content = content.child(
                    div()
                        .mt(px(8.))
                        .text_size(px(12.))
                        .text_color(p.danger)
                        .child(m.action_error.clone()),
                );
            }
            if !m.downloads_error.is_empty() {
                content = content.child(
                    col()
                        .mt(px(8.))
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.danger)
                                .child(m.downloads_error.clone()),
                        )
                        .child(row().justify_end().child(u.button(
                            "downloads-refresh",
                            l(locale, "重新读取", "Reload"),
                            Action::RefreshDownloads,
                            !m.writing,
                            "action",
                            w,
                            cx,
                        ))),
                );
            }
        }
        if let Some(scan) = scan {
            let mut job = col()
                .gap(px(6.))
                .py(px(14.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.neutral_900)
                                .child(l(locale, "曲库扫描", "Library Scan")),
                        )
                        .child(div().text_size(px(11.)).child(scan.label.clone())),
                )
                .child(div().text_size(px(12.)).child(scan.detail.clone()));
            if scan.active {
                let ratio = (scan.total > 0)
                    .then(|| (scan.current as f32 / scan.total as f32).clamp(0., 1.));
                job = job.child(u.progress_bar(ratio));
            }
            let mut actions = row().justify_end();
            for (key, label, action, on) in [
                ("library", l(locale, "查看曲库", "View Library"), ScanAction::Library, true),
                ("pause", l(locale, "暂停", "Pause"), ScanAction::Pause, scan.pause),
                ("resume", l(locale, "继续", "Resume"), ScanAction::Resume, scan.resume),
                ("cancel", l(locale, "取消", "Cancel"), ScanAction::Cancel, scan.cancel),
                ("retry", l(locale, "重试", "Retry"), ScanAction::Retry, scan.retry),
            ] {
                if on {
                    actions = actions.child(u.button(
                        &format!("scan-{key}"),
                        label,
                        Action::Scan(scan.id, action),
                        true,
                        "action",
                        w,
                        cx,
                    ));
                }
            }
            content = content.child(job.child(actions));
        }
        if !m.scan_error.is_empty() {
            content = content.child(div().text_color(p.danger).child(m.scan_error.clone()));
        }
        if let Some(enrich) = enrichment {
            let eff = enrich.effective_state();
            let mut job = col()
                .gap(px(6.))
                .py(px(14.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.neutral_900)
                                .child(l(locale, "曲目信息补全", "Track Metadata Enrichment")),
                        )
                        .child(div().text_size(px(11.)).child(state_label(eff, locale).to_owned())),
                )
                .child(div().text_size(px(12.)).child(enrich.detail_text_for(locale)));
            if enrich.is_active() {
                job = job.child(u.progress_bar(enrich.progress_ratio()));
            }
            let mut actions = row().justify_end().child(u.button(
                "enrichment-library",
                l(locale, "查看曲库", "View Library"),
                Action::OpenLibrary,
                !m.writing,
                "action",
                w,
                cx,
            ));
            if eff == "enriching" {
                actions = actions.child(u.button(
                    "enrichment-cancel",
                    l(locale, "取消", "Cancel"),
                    Action::CancelEnrichment,
                    !m.writing,
                    "action",
                    w,
                    cx,
                ));
            }
            content = content.child(job.child(actions));
        }
        if let Some(loud) = loudness {
            let eff = loud.effective_state();
            let mut job = col()
                .gap(px(6.))
                .py(px(14.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.neutral_900)
                                .child(l(locale, "响度分析", "Loudness Analysis")),
                        )
                        .child(div().text_size(px(11.)).child(state_label(eff, locale).to_owned())),
                )
                .child(div().text_size(px(12.)).child(loud.detail_text_for(locale)));
            if loud.is_active() {
                job = job.child(u.progress_bar(loud.progress_ratio()));
            }
            let mut actions = row().justify_end().child(u.button(
                "loudness-library",
                l(locale, "查看曲库", "View Library"),
                Action::OpenLibrary,
                !m.writing,
                "action",
                w,
                cx,
            ));
            if eff == "running" {
                actions = actions.child(u.button(
                    "loudness-cancel",
                    l(locale, "取消", "Cancel"),
                    Action::CancelLoudness(loud.id.clone()),
                    !m.writing,
                    "action",
                    w,
                    cx,
                ));
            }
            content = content.child(job.child(actions));
        }
        if let Some(upd) = updater {
            let eff = upd.effective_state();
            let mut job = col()
                .gap(px(6.))
                .py(px(14.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.neutral_900)
                                .child(l(locale, "应用更新", "App Update")),
                        )
                        .child(div().text_size(px(11.)).child(state_label(eff, locale).to_owned())),
                )
                .child(div().text_size(px(12.)).child(upd.detail_text_for(locale)));
            if upd.is_active() {
                job = job.child(u.progress_bar(upd.progress_ratio()));
            }
            let mut actions = row().justify_end();
            let can_upd = !upd.pending && !m.writing;
            if upd.can_cancel() {
                actions = actions.child(u.button(
                    "updater-cancel",
                    l(locale, "取消", "Cancel"),
                    Action::UpdaterCancel,
                    can_upd,
                    "action",
                    w,
                    cx,
                ));
            }
            if upd.can_retry() {
                actions = actions.child(u.button(
                    "updater-retry",
                    l(locale, "重试", "Retry"),
                    Action::UpdaterRetry,
                    can_upd,
                    "action",
                    w,
                    cx,
                ));
            }
            if upd.can_install() {
                actions = actions.child(u.button(
                    "updater-install",
                    l(locale, "安装更新", "Install Update"),
                    Action::UpdaterInstall,
                    can_upd,
                    "selected",
                    w,
                    cx,
                ));
            }
            content = content.child(job.child(actions));
        }
        for (idx, task) in downloads.iter().enumerate() {
            let mut card = col()
                .gap(px(6.))
                .py(px(14.))
                .border_b_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.neutral_900)
                                .child(task.title.clone()),
                        )
                        .child(div().text_size(px(11.)).child(task.status_label_for(locale))),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .child(if task.quality_label.is_empty() {
                            task.artist.clone()
                        } else if task.artist.is_empty() {
                            task.quality_label.clone()
                        } else {
                            format!("{} · {}", task.artist, task.quality_label)
                        }),
                );
            if task.is_active() {
                let ratio = (task.status == DownloadStatus::Downloading && task.progress.is_finite())
                    .then_some(task.progress.clamp(0.0, 1.0) as f32);
                card = card.child(u.progress_bar(ratio));
            }
            if !task.error.is_empty() {
                card = card.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.danger)
                        .child(task.error.clone()),
                );
            } else if !task.warning.is_empty() {
                card = card.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0xf59e0b))
                        .child(task.warning.clone()),
                );
            }
            if task.status == DownloadStatus::Completed {
                card = card.child(u.download_result_actions(&format!("dl-{idx}"), task, w, cx));
            }
            let can_dl = !task.pending && !m.writing;
            let mut dl_actions = row().justify_end();
            if task.is_active() {
                dl_actions = dl_actions.child(u.button(
                    &format!("dl-{idx}-cancel"),
                    l(locale, "取消", "Cancel"),
                    Action::DownloadCancel(task.id.clone()),
                    can_dl,
                    "action",
                    w,
                    cx,
                ));
            }
            if matches!(
                task.status,
                DownloadStatus::Failed | DownloadStatus::Cancelled
            ) {
                dl_actions = dl_actions.child(u.button(
                    &format!("dl-{idx}-retry"),
                    l(locale, "重新下载", "Retry Download"),
                    Action::DownloadRetry(task.id.clone()),
                    can_dl,
                    "action",
                    w,
                    cx,
                ));
            }
            if task.is_active()
                || matches!(
                    task.status,
                    DownloadStatus::Failed | DownloadStatus::Cancelled
                )
            {
                card = card.child(dl_actions);
            }
            content = content.child(card);
        }
    if show {
        content = content.child(
            col()
                .mt(px(16.))
                .pt(px(8.))
                .gap(px(6.))
                .border_t_1()
                .border_color(p.card_border)
                .child(
                    row()
                        .justify_between()
                        .child(
                            div()
                                .text_color(p.neutral_900)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(14.))
                                .child(l(locale, "音乐资料", "Music Metadata")),
                        )
                        .child(u.button(
                            "refresh",
                            l(locale, "刷新状态", "Refresh"),
                            Action::Refresh,
                            !m.loading && !m.writing,
                            "action",
                            w,
                            cx,
                        )),
                ),
        );
        if m.loading && m.data.is_null() {
            content = content.child(l(
                locale,
                "正在读取资料任务…",
                "Loading metadata tasks…",
            ));
        }
        if !m.error.is_empty() {
            content = content.child(div().text_color(p.danger).child(m.error.clone()));
        }
        if !m.data.is_null() {
            let mut summary = if active == 0 {
                l(locale, "后台空闲", "Background Idle").into()
            } else if locale.is_en() {
                format!("{active} background queries")
            } else {
                format!("后台查询 {active} 条")
            };
            if blocked > 0 {
                if locale.is_en() {
                    summary.push_str(&format!(" · {blocked} source-blocked"));
                } else {
                    summary.push_str(&format!(" · {blocked} 条查询的资料源受阻"));
                }
            }
            content = content.child(div().my(px(6.)).child(summary));
        }
        if !m.message.is_empty() {
            content = content.child(m.message.clone());
        }
        let records_label = if locale.is_en() {
            format!(
                "{} Task Records · {tot} queries",
                if m.records { "▾" } else { "▸" }
            )
        } else {
            format!(
                "{} 处理记录 · {tot} 条查询",
                if m.records { "▾" } else { "▸" }
            )
        };
        content = content.child(u.button(
            "records",
            &records_label,
            Action::Records,
            !m.writing,
            "summary",
            w,
            cx,
        ));
        if m.records {
            if let Some(batch) = &m.batch {
                content = content
                    .child(if locale.is_en() {
                        format!("Current demand batch: {batch}")
                    } else {
                        format!("当前需求批次：{batch}")
                    })
                    .child(u.button(
                        "batch-clear",
                        l(locale, "查看全部批次", "View All Batches"),
                        Action::Batch(None),
                        !m.writing,
                        "action",
                        w,
                        cx,
                    ));
            }
            for (i, t) in m.data["items"].as_array().into_iter().flatten().enumerate() {
                content = content.child(u.task(t, i, &handle, w, cx));
            }
            content = content.child(u.pager(
                "任务",
                "任务",
                "Tasks",
                &m.data,
                10,
                Action::Page,
                w,
                cx,
            ));
        }
    }
    let notices: Vec<_> = h
        .model
        .tasks
        .iter()
        .filter(|t| {
            m.filter() == "all"
                || m.filter() == "active" && t.progress_percent.is_some_and(|v| v < 100)
        })
        .collect();
    // Source notice-records is a labelled list, not an extra visible group heading.
    if !show && !has_bg_jobs && (!notice_records.is_empty() || !notices.is_empty() || notification.is_some()) {
        content=content.pb_0();
    }
    if let Some(n) = notification {
        let (key, label, action) = if n.retry {
            ("retry", l(locale, "重试", "Retry"), ScanAction::Retry)
        } else {
            ("library", l(locale, "查看曲库", "View Library"), ScanAction::Library)
        };
        let (intent, symbol, color) = if n.attention {
            (l(locale, "需要处理", "Attention"), ui_svgs::INFO_CIRCLE, p.danger)
        } else if n.retry {
            (l(locale, "提示", "Info"), ui_svgs::INFO_CIRCLE, p.primary)
        } else {
            (l(locale, "已完成", "Done"), ui_svgs::CHECK_CIRCLE, p.success)
        };
        let icon = div()
            .size(px(32.))
            .flex_none()
            .rounded(px(10.))
            .bg(color.opacity(0.11))
            .flex()
            .items_center()
            .justify_center()
            .child(ui_svg_icon(symbol, px(16.), color));
        let body = col()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.neutral_900)
                            .child(intent),
                    )
                    .child(div().text_size(px(10.)).child(m.scan_notice_time.clone())),
            )
            .child(
                div()
                    .text_color(p.neutral_900)
                    .child(if locale.is_en() {
                        format!("Library Scan: {} · {}", n.label, n.detail)
                    } else {
                        format!("曲库扫描：{} · {}", n.label, n.detail)
                    }),
            )
            .when(notice_current, |el| {
                el.child(u.button(
                    &format!("scan-notice-{key}"),
                    label,
                    Action::Scan(n.id, action),
                    true,
                    "action",
                    w,
                    cx,
                ))
            });
        content = content.child(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .py(px(16.))
                .border_b_1()
                .border_color(p.card_border)
                .child(icon)
                .child(body),
        );
    }
    let mut record_elements=Vec::new();
    for (idx, nr) in notice_records.iter().enumerate() {
        let (intent, symbol, color) = match nr.kind {
            NoticeKind::Error => (l(locale, "需要处理", "Attention"), "exclamation-circle", p.danger),
            NoticeKind::Warning => (l(locale, "请留意", "Notice"), "exclamation-triangle", warning),
            NoticeKind::Success => (l(locale, "已完成", "Done"), "check-circle", p.success),
            NoticeKind::Info => (l(locale, "提示", "Info"), "info-circle", p.primary),
        };
        let icon = div()
            .size(px(32.))
            .flex_none()
            .rounded(px(10.))
            .bg(color.opacity(0.11))
            .flex()
            .items_center()
            .justify_center()
            .child(twilight_ui::icons::prime_icon(symbol, px(16.), color));
        let mut meta = row().justify_between().line_height(px(19.8)).child(
            row()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.neutral_900)
                        .child(intent),
                )
                .when(nr.unread, |r| {
                    r.child(div().size(px(6.)).rounded_full().bg(p.primary))
                }),
        );
        if !nr.time_label.is_empty() {
            meta = meta.child(div().text_size(px(10.)).line_height(px(16.5)).text_color(p.neutral_500).child(nr.time_label.clone()));
        }
        let mut body = col().flex_1().min_w_0().gap(px(4.)).child(meta);
        let message = match (nr.title.is_empty(),nr.message.is_empty()){
            (true,_)=>nr.message.clone(),(_,true)=>nr.title.clone(),_=>format!("{} · {}",nr.title,nr.message),
        };
        if !message.is_empty(){
            body=body.child(div().text_color(p.neutral_900).line_height(px(21.45)).child(message));
        }
        if let Some(action_label) = &nr.action_label {
            body = body.child(row().mt(px(6.)).child(u.button(
                &format!("notice-{idx}-action"),
                action_label,
                Action::NoticeAction(nr.id.clone()),
                !nr.action_pending && !m.writing,
                match nr.kind{NoticeKind::Success=>"record-success",NoticeKind::Warning=>"record-warning",NoticeKind::Error=>"record-error",NoticeKind::Info=>"record-info"},
                w,
                cx,
            )));
        }
        if let Some(dl_id) = &nr.download_task_id
            && let Some(dl) = m
                .downloads
                .iter()
                .find(|d| d.id == *dl_id && d.status == DownloadStatus::Completed)
        {
            body = body.child(u.download_result_actions(
                &format!("notice-{idx}-dl"),
                dl,
                w,
                cx,
            ));
        }
        record_elements.push((nr.id.clone(),
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .py(px(18.)).px(px(8.))
                .when(idx+1<notice_records.len(),|e|e.border_b_1())
                .border_color(p.card_border)
                .child(icon)
                .child(body).into_any_element(),
        ));
    }
    let mut empty_body=None;
    if !notices.is_empty() {
        for t in notices {
            let active_pct = t.progress_percent.filter(|pct| *pct < 100);
            let (intent, symbol, color) = if active_pct.is_some() {
                (l(locale, "进行中", "Active"), ui_svgs::INFO_CIRCLE, p.primary)
            } else {
                (l(locale, "已完成", "Done"), ui_svgs::CHECK_CIRCLE, p.success)
            };
            let icon = div()
                .size(px(32.))
                .flex_none()
                .rounded(px(10.))
                .bg(color.opacity(0.11))
                .flex()
                .items_center()
                .justify_center()
                .child(ui_svg_icon(symbol, px(16.), color));
            let mut body = col()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(
                    row()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.neutral_900)
                                .child(intent),
                        )
                        .when(t.unread, |r| {
                            r.child(div().size(px(6.)).rounded_full().bg(p.primary))
                        }),
                )
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.neutral_900)
                        .child(t.title.clone()),
                )
                .child(div().text_size(px(12.)).child(t.detail.clone()));
            if let Some(pct) = t.progress_percent {
                body = body.child(u.progress_bar(Some(f32::from(pct.min(100)) / 100.0)));
            }
            content = content.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .py(px(14.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(icon)
                    .child(body),
            );
        }
    } else if !show && !has_bg_jobs && notification.is_none() && notice_records.is_empty() {
        let label = match m.filter() {
            "active" => l(locale, "暂无进行中的任务", "No active tasks"),
            "attention" => l(locale, "暂无需要处理的内容", "Nothing needs attention"),
            _ => l(locale, "暂无任务和通知", "No tasks or notifications"),
        };
        empty_body=Some(
            col()
                .min_h(px(240.))
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(58.))
                        .rounded(px(20.))
                        .bg(p.primary.opacity(0.07))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui_svg_icon(ui_svgs::BELL_OUTLINE, px(23.), p.primary)),
                )
                .child(
                    div()
                        .mt(px(18.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.neutral_900)
                        .child(label),
                )
                .when(m.filter() == "all", |d| {
                    d.child(
                        div()
                            .mt(px(8.))
                            .text_size(px(12.))
                            .child(l(
                                locale,
                                "新的通知会出现在这里",
                                "New notifications will appear here",
                            )),
                    )
                }).into_any_element(),
        );
    }
    let slot=twilight_ui::presence_motion::Presence::keyed("task-center-empty",w,cx);
    let effect=twilight_ui::presence_motion::Effect::Disclosure;
    let timing=twilight_ui::presence_motion::Timing::new(h.motion_tier,effect,w,cx);
    let is_empty=empty_body.is_some();
    if let Some(el)=slot.render("task-center-empty",empty_body,effect,timing,None,None,w,cx){
        let el=if is_empty {el} else { div().absolute().left(px(20.)).right(px(20.)).child(el).into_any_element() };
        content=content.child(el);
    }
    content=content.child(super::task_center_motion::records(record_elements,h.motion_tier,w,cx));
    }
    let has_clearable = !h.model.tasks.is_empty() || !m.notices.is_empty() || notification.is_some()
        || show || scan.is_some() || enrichment.is_some() || loudness.is_some() || updater.is_some()
        || m.downloads.iter().any(|d|d.is_visible(m.filter()));
    let footer = row()
        .flex_shrink_0()
        .justify_between()
        .px(px(20.))
        .py(px(12.))
        .border_t_1()
        .border_color(p.card_border)
        .text_size(px(10.))
        .text_color(p.neutral_500)
        .child(l(
            locale,
            "最近 50 条 · 待处理记录保留",
            "Last 50 · Pending kept",
        ))
        .child(u.button(
            "clear",
            l(locale, "清空记录", "Clear"),
            Action::Clear,
            has_clearable,
            "plain",
            w,
            cx,
        ));
    let m_gen = m.generation;
    let outside = h.actions.clone();
    let outside_focus=h.center_motion.clone();
    let bus = h.actions.clone();
    let (focus, previous) = w
        .use_keyed_state("task-archive-focus", cx, |w, cx| {
            let previous = w.focused(cx);
            let f = cx.focus_handle();
            f.focus(w, cx);
            (f, previous)
        })
        .read(cx)
        .clone();
    div()
        .id("task-center-popover")
        .occlude()
        .track_focus(&focus)
        .role(gpui::Role::Dialog)
        .aria_label(l(locale, "任务与通知", "Tasks & Notifications"))
        .w(px(width))
        .max_h(px(max))
        .rounded(px(18.)).relative()
        .border_1().border_color(gpui::transparent_black())
        .shadow(vec![
            gpui::BoxShadow{color:gpui::Hsla::from(rgb(0)).opacity(0.13),offset:gpui::point(px(0.),px(24.)),blur_radius:px(70.),spread_radius:px(0.),inset:false},
            gpui::BoxShadow{color:gpui::Hsla::from(rgb(0)).opacity(0.04),offset:gpui::point(px(0.),px(4.)),blur_radius:px(14.),spread_radius:px(0.),inset:false}])
        .overflow_hidden()
        .child(twilight_ui::BackdropBlur::new("task-history-glass",px(28.)).rounded_filter(px(18.),1.))
        .child(div().absolute().inset_0().rounded(px(18.)).bg(surface).border_1().border_color(p.card_border))
        .flex()
        .flex_col()
        .text_color(p.neutral_900)
        .on_key_down(move |e, w, cx| match e.keystroke.key.as_str() {
            "escape" => {
                if let Some(f) = &previous {
                    f.focus(w, cx)
                }
                bus.dispatch(&DialogsAction::ToggleTaskCenter);
                w.prevent_default();
                cx.stop_propagation();
            }
            "tab" => {
                let stops = order.borrow();
                if !stops.is_empty() {
                    let idx = w
                        .focused(cx)
                        .and_then(|f| stops.iter().position(|h| *h == f));
                    let next = if e.keystroke.modifiers.shift {
                        idx.map_or(stops.len() - 1, |i| (i + stops.len() - 1) % stops.len())
                    } else {
                        idx.map_or(0, |i| (i + 1) % stops.len())
                    };
                    stops[next].focus(w, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
            }
            _ => {}
        })
        .on_mouse_down_out(move |e, _, _| {
            if e.position.y > px(40.) {
                outside_focus.close_outside();
                outside.dispatch(&DialogsAction::Archive(m_gen, Action::Close));
            }
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(header)
        .child(tabs)
        .children(scheduler_strip)
        .child(
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .overflow_hidden()
                .on_children_prepainted(|b, _, cx| {
                    twilight_ui::audit::record(
                        "tc-viewport".into(),
                        b.into_iter().take(1).collect(),
                        cx,
                    )
                })
                .relative()
                .child(content)
                .when(scrolling, |view| {
                    view.child(
                        div().absolute().right_0().top_0().bottom_0().child(
                            twilight_ui::OverlayScrollbar::from_scroll_handle(
                                "task-center-scrollbar",
                                &handle,
                            )
                            .active(true),
                        ),
                    )
                }),
        )
        .child(footer)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn task_archive_active_count_filters_and_clear_completed_match_electron() {
        let mut model = Model {
            scan: Some(ScanCard {
                id: 1,
                label: "正在扫描".into(),
                detail: "10 / 20 个文件".into(),
                current: 10,
                total: 20,
                active: true,
                attention: false,
                pause: true,
                resume: false,
                cancel: true,
                retry: false,
            }),
            data: json!({ "counts": { "queued": 1, "running": 2, "retry_wait": 1 } }),
            enrichment: Some(EnrichmentJobCard {
                state: "completed".into(),
                total: 10,
                completed: 8,
                failed: 2,
                skipped: 0,
                error: String::new(),
                cleared: false,
            }),
            loudness: Some(LoudnessJobCard {
                id: "plan-1".into(),
                state: "running".into(),
                processed: 4,
                total: 12,
                failed: 0,
                current_title: "Echoes".into(),
                error: String::new(),
                cleared: false,
            }),
            updater: Some(UpdaterJobCard {
                checking: false,
                phase: UpdaterPhase::Ready,
                version: "2.1.0".into(),
                received_bytes: 100,
                total_bytes: 100,
                message: "已就绪".into(),
                error: String::new(),
                pending: false,
            }),
            downloads: vec![
                DownloadTaskCard {
                    id: "dl-1".into(),
                    title: "Track A".into(),
                    artist: "Artist A".into(),
                    status: DownloadStatus::Downloading,
                    progress: 0.42,
                    ..Default::default()
                },
                DownloadTaskCard {
                    id: "dl-2".into(),
                    title: "Track B".into(),
                    artist: "Artist B".into(),
                    status: DownloadStatus::Completed,
                    index_state: DownloadIndexState::Missing,
                    ..Default::default()
                },
                DownloadTaskCard {
                    id: "dl-3".into(),
                    title: "Track C".into(),
                    artist: "Artist C".into(),
                    status: DownloadStatus::Failed,
                    error: "网络超时".into(),
                    ..Default::default()
                },
            ],
            notices: vec![
                TaskNoticeRecord {
                    id: "n-1".into(),
                    kind: NoticeKind::Info,
                    message: "同步完成".into(),
                    ..Default::default()
                },
                TaskNoticeRecord {
                    id: "n-2".into(),
                    kind: NoticeKind::Error,
                    message: "下载失败".into(),
                    attention: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        // meta(4) + scan(1) + loudness(1) + dl-1(1) = 7 (enrichment is failed, updater is ready)
        assert_eq!(model.active_job_count(), 7);

        // Attention filter matches failed enrichment, ready updater, failed download, error notice
        assert!(model.enrichment.as_ref().unwrap().is_visible("attention"));
        assert!(!model.enrichment.as_ref().unwrap().is_visible("active"));
        assert!(model.loudness.as_ref().unwrap().is_visible("active"));
        assert!(!model.loudness.as_ref().unwrap().is_visible("attention"));
        assert!(model.updater.as_ref().unwrap().is_visible("attention"));
        assert!(!model.updater.as_ref().unwrap().is_visible("active"));
        assert!(model.downloads[0].is_visible("active"));
        assert!(!model.downloads[1].is_visible("active"));
        assert!(model.downloads[2].is_visible("attention"));
        assert!(!model.notices[0].matches_filter("attention"));
        assert!(model.notices[1].matches_filter("attention"));

        // Clear tombstones terminal non-update cards & clears notices, keeping active & updater
        model.clear_completed();
        assert!(model.enrichment.as_ref().unwrap().cleared);
        assert!(!model.enrichment.as_ref().unwrap().is_visible("all"));
        assert!(!model.loudness.as_ref().unwrap().cleared);
        assert!(model.loudness.as_ref().unwrap().is_visible("all"));
        assert!(model.updater.as_ref().unwrap().is_visible("all"));
        assert!(!model.downloads[0].cleared);
        assert!(model.downloads[1].cleared);
        assert!(model.downloads[2].cleared);
        assert!(model.notices.is_empty());
    }

    #[test]
    fn download_labels_and_legacy_model_deserialization() {
        let queued = DownloadTaskCard {
            status: DownloadStatus::Queued,
            queue_position: Some(3),
            ..Default::default()
        };
        assert_eq!(queued.status_label(), "排队中 #3");

        let downloading = DownloadTaskCard {
            status: DownloadStatus::Downloading,
            progress: 0.676,
            ..Default::default()
        };
        assert_eq!(downloading.status_label(), "下载中 68%");

        let mut completed = DownloadTaskCard {
            status: DownloadStatus::Completed,
            index_state: DownloadIndexState::Checking,
            ..Default::default()
        };
        assert_eq!(completed.index_label(), "正在检查曲库…");
        completed.index_state = DownloadIndexState::Indexed;
        assert_eq!(completed.index_label(), "已在曲库");
        completed.index_state = DownloadIndexState::Missing;
        assert_eq!(completed.index_label(), "尚未在曲库索引中");
        completed.index_state = DownloadIndexState::Submitted;
        assert_eq!(completed.index_label(), "已提交索引；稍后可在曲库查看");

        let minimal_json = r#"{
            "scan": null,
            "scan_notice": null,
            "scan_notice_time": "",
            "scan_error": "",
            "generation": 1,
            "loading": false,
            "writing": false,
            "error": "",
            "message": "",
            "filter": "all",
            "batch": null,
            "offset": 0,
            "records": false,
            "data": null,
            "technical": [],
            "demands": "",
            "demand_offset": 0,
            "requery": "",
            "source_offset": 0,
            "choosing": false,
            "selected": null,
            "review": "",
            "identity": null
        }"#;
        let parsed: Model = serde_json::from_str(minimal_json).expect("legacy json");
        assert!(parsed.enrichment.is_none());
        assert!(parsed.loudness.is_none());
        assert!(parsed.updater.is_none());
        assert!(parsed.downloads.is_empty());
        assert!(parsed.notices.is_empty());
        assert!(parsed.downloads_error.is_empty());
        assert!(parsed.action_error.is_empty());
    }
}
