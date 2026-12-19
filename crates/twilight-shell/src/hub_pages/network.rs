use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NetworkProtocolKind {
    #[default]
    WebDav,
    Ftp,
    Ftps,
    Sftp,
    Scp,
    Smb,
    Nfs,
    Dlna,
}

impl NetworkProtocolKind {
    pub const fn all() -> [Self; 8] {
        [
            Self::WebDav,
            Self::Ftp,
            Self::Ftps,
            Self::Sftp,
            Self::Scp,
            Self::Smb,
            Self::Dlna,
            Self::Nfs,
        ]
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::WebDav => "WebDAV",
            Self::Ftp => "FTP",
            Self::Ftps => "FTPS",
            Self::Sftp => "SFTP",
            Self::Scp => "SCP",
            Self::Smb => "SMB",
            Self::Nfs => "NFS",
            Self::Dlna => "DLNA",
        }
    }

    /// Picker wording explains transport and platform limits without changing protocol identifiers.
    pub const fn choice_label(self) -> &'static str {
        self.choice_label_for(UiLocale::ZhCn)
    }

    pub const fn choice_label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Ftps, UiLocale::EnUs) => "FTPS (Explicit TLS)",
            (Self::Ftps, UiLocale::ZhCn) => "FTPS（显式 TLS）",
            (Self::Scp, UiLocale::EnUs) => "SCP (over SFTP)",
            (Self::Scp, UiLocale::ZhCn) => "SCP（SFTP 传输）",
            (Self::Smb, UiLocale::EnUs) => "SMB (OS Mount)",
            (Self::Smb, UiLocale::ZhCn) => "SMB（系统挂载）",
            (Self::Nfs, UiLocale::EnUs) => "NFS (Linux, root required)",
            (Self::Nfs, UiLocale::ZhCn) => "NFS（Linux，需 root）",
            (Self::Dlna, UiLocale::EnUs) => "DLNA (Media Server Browse)",
            (Self::Dlna, UiLocale::ZhCn) => "DLNA（媒体服务器浏览）",
            _ => self.label(),
        }
    }

    pub const fn default_port(self) -> u16 {
        match self {
            Self::WebDav => 80,
            Self::Ftp | Self::Ftps => 21,
            Self::Sftp | Self::Scp => 22,
            Self::Smb => 445,
            Self::Nfs => 2049,
            Self::Dlna => 1900,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NetworkAuthKind {
    #[default]
    Anonymous,
    Password,
    PrivateKey,
}

impl NetworkAuthKind {
    pub const fn all() -> [Self; 3] {
        [Self::Anonymous, Self::Password, Self::PrivateKey]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Anonymous, UiLocale::EnUs) => "Anonymous",
            (Self::Anonymous, UiLocale::ZhCn) => "匿名连接",
            (Self::Password, UiLocale::EnUs) => "Username + Password",
            (Self::Password, UiLocale::ZhCn) => "用户名 + 密码",
            (Self::PrivateKey, UiLocale::EnUs) => "SSH Private Key",
            (Self::PrivateKey, UiLocale::ZhCn) => "SSH 私钥",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NetworkViewMode {
    #[default]
    Profiles,
    Library,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NetworkEntryKind {
    Directory,
    Audio,
    #[default]
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProfileItem {
    pub id: String,
    pub name: String,
    pub protocol: NetworkProtocolKind,
    pub host: String,
    pub port: Option<u16>,
    pub root_path: String,
    pub credential_kind: NetworkAuthKind,
    pub bookmarks: Vec<String>,
    pub connected: bool,
    pub latency_ms: Option<u32>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDirEntryItem {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub name: String,
    pub path: String,
    pub kind: NetworkEntryKind,
    pub size_bytes: u64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration_sec: Option<f64>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCacheStatus {
    pub total_bytes: u64,
    pub entry_count: usize,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkProfileForm {
    pub show_create_form: bool,
    pub name: String,
    pub protocol: NetworkProtocolKind,
    pub host: String,
    pub port_input: String,
    pub root_path: String,
    pub auth_kind: NetworkAuthKind,
    pub username: String,
    #[serde(skip)]
    pub password: String,
    pub key_path: String,
    #[serde(skip)]
    pub passphrase: String,
}

impl Default for NetworkProfileForm {
    fn default() -> Self {
        Self {
            show_create_form: false,
            name: String::new(),
            protocol: NetworkProtocolKind::WebDav,
            host: String::new(),
            port_input: String::new(),
            root_path: "/".to_string(),
            auth_kind: NetworkAuthKind::Anonymous,
            username: String::new(),
            password: String::new(),
            key_path: String::new(),
            passphrase: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSourcesPageModel {
    #[serde(default)] pub confirmation: Option<NetworkConfirmation>,
    pub view_mode: NetworkViewMode,
    pub profiles: Vec<NetworkProfileItem>,
    pub browsing_profile_id: Option<String>,
    pub current_path: String,
    pub entries: Vec<NetworkDirEntryItem>,
    pub total_entries: usize,
    pub has_more_entries: bool,
    pub library_query: String,
    #[serde(default)]
    pub library_has_more: bool,
    #[serde(default)]
    pub library_total: usize,
    pub library_entries: Vec<NetworkDirEntryItem>,
    pub cache_status: NetworkCacheStatus,
    pub form: NetworkProfileForm,
    pub loading: bool,
    pub browsing_busy: bool,
    pub scanning_busy: bool,
    pub enriching_busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="camelCase")]
pub enum NetworkConfirmation {
    DeleteProfile { id:String, name:String },
    ClearCache,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkSourcesAction {
    ConfirmPending,
    CancelPending,
    SwitchView(NetworkViewMode),
    ToggleCreateForm,
    SelectProtocol(NetworkProtocolKind),
    SelectAuthKind(NetworkAuthKind),
    UpdateFormField { field: &'static str, value: String },
    RefreshProfiles,
    SaveProfile,
    TestProfile(String),
    DeleteProfile(String),
    EnterBrowse(String),
    LeaveBrowse,
    NavigatePath(String),
    LoadMoreEntries,
    ToggleBookmark(String),
    RemoveBookmark(String),
    PlayEntry(String),
    EnqueueEntry(String),
    PlayAllDirectory,
    ImportDirectoryToLibrary,
    UpdateLibraryQuery(String),
    LoadMoreLibrary,
    EnrichLibraryMetadata,
    RemoveLibraryEntry(String),
    ClearCache,
}

pub type NetworkSourcesActions = ActionBus<NetworkSourcesAction>;

/// Splits a remote POSIX path into clickable `(label, full_path)` breadcrumb segments.
pub fn normalize_breadcrumbs(path: &str) -> Vec<(String, String)> {
    let mut crumbs = vec![("/".to_string(), "/".to_string())];
    let mut acc = String::new();
    for seg in path.split('/').filter(|s| !s.is_empty() && *s != ".") {
        acc.push('/');
        acc.push_str(seg);
        crumbs.push((seg.to_string(), acc.clone()));
    }
    crumbs
}

/// Computes bounded `[0.0..=1.0]` cache storage utilization ratio.
pub fn network_cache_utilization(status: &NetworkCacheStatus) -> f32 {
    if status.max_bytes == 0 {
        return 0.0;
    }
    (status.total_bytes as f64 / status.max_bytes as f64).clamp(0.0, 1.0) as f32
}

#[derive(Clone, IntoElement)]
pub struct NetworkSourcesPageView {
    pub model: NetworkSourcesPageModel,
    pub actions: NetworkSourcesActions,
    pub caption_padding: f32,
}

impl NetworkSourcesPageView {
    pub fn new(model: NetworkSourcesPageModel, actions: NetworkSourcesActions) -> Self {
        Self { model, actions, caption_padding: 52. }
    }
}

impl RenderOnce for NetworkSourcesPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        network_view::render(self, window, cx)
    }
}

pub(super) fn network_confirmation(ask:NetworkConfirmation,actions:NetworkSourcesActions,locale:UiLocale,window:&mut Window,cx:&mut App,pal:&HubPalette)->impl IntoElement{
    let (title,message,accept)=match ask{
        NetworkConfirmation::DeleteProfile{name,..}=>(
            if locale.is_en(){format!("Delete \"{name}\"?")}else{format!("删除「{name}」？")},
            l(locale,"将移除此网络源的配置、凭据及已入库索引。不会删除远程文件。","Removes this network source profile, credentials, and library index. Remote files are untouched."),
            l(locale,"删除网络源","Delete Source"),
        ),
        NetworkConfirmation::ClearCache=>(
            l(locale,"清空网络源下载缓存？","Clear network download cache?").into(),
            l(locale,"已入库条目不受影响，下次播放会重新下载。当前播放和已预载的文件将保留。","Indexed library items are preserved and will re-download on next play. Active and preloaded files remain."),
            l(locale,"清空缓存","Clear Cache"),
        ),
    };
    let cancel=make_focus_handle("net-confirm-cancel",window,cx);
    let commit=make_focus_handle("net-confirm-commit",window,cx);
    if !cancel.is_focused(window) && !commit.is_focused(window){cancel.focus(window,cx);}
    let key_cancel=cancel.clone();let key_commit=commit.clone();let esc=actions.clone();let no=actions.clone();
    div().id("net-confirm-backdrop").absolute().inset_0().occlude().flex().items_center().justify_center().bg(rgba(0x080b1080))
        .capture_key_down(move|e,w,cx|match e.keystroke.key.as_str(){
            "escape"=>{w.prevent_default();cx.stop_propagation();esc.emit(&NetworkSourcesAction::CancelPending)},
            "tab"=>{w.prevent_default();cx.stop_propagation();if key_cancel.is_focused(w){key_commit.focus(w,cx)}else{key_cancel.focus(w,cx)}},
            _=>{}
        })
        .child(div().w(px(424.)).max_w_full().p(px(24.)).flex().flex_col().gap(px(14.)).rounded(px(18.)).border_1().border_color(pal.card_border).bg(pal.card_bg)
            .child(div().text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(pal.fg).child(title))
            .child(div().text_size(px(14.)).line_height(px(22.)).text_color(pal.fg_muted).child(message))
            .child(div().mt(px(6.)).flex().justify_end().gap(px(8.))
                .child(BohrButton::new("net-confirm-cancel",l(locale,"取消","Cancel")).track_focus(cancel).on_click(move|_,_,_|no.emit(&NetworkSourcesAction::CancelPending)))
                .child(BohrButton::new("net-confirm-commit",accept).track_focus(commit).variant(BohrButtonVariant::DangerSolid).on_click(move|_,_,_|actions.emit(&NetworkSourcesAction::ConfirmPending)))))
}
