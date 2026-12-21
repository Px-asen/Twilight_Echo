use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PlaylistDialogMode {
    #[default]
    Create,
    CreateLibrary,
    CreateAlbum,
    CreateAggregateMembers,
    Move,
    Rename,
    Copy,
    Delete,
}

impl PlaylistDialogMode {
    pub fn title(self) -> &'static str {
        self.localized_title(UiLocale::ZhCn)
    }
    pub fn localized_title(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Create | Self::CreateAlbum => l(locale, "创建歌单", "Create Playlist"),
            Self::CreateLibrary => l(locale, "新建歌单", "New Playlist"),
            Self::CreateAggregateMembers => l(locale, "新建聚合歌单", "New Aggregate Playlist"),
            Self::Move => l(locale, "移动到其他歌单", "Move to Another Playlist"),
            Self::Rename => l(locale, "重命名歌单", "Rename Playlist"),
            Self::Copy => l(locale, "复制歌单", "Duplicate Playlist"),
            Self::Delete => l(locale, "删除歌单", "Delete Playlist"),
        }
    }
    pub fn confirm(self) -> &'static str {
        self.localized_confirm(UiLocale::ZhCn)
    }
    pub fn localized_confirm(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Create
            | Self::CreateLibrary
            | Self::CreateAlbum
            | Self::CreateAggregateMembers => l(locale, "创建", "Create"),
            Self::Move => l(locale, "移动歌曲", "Move Tracks"),
            Self::Rename => l(locale, "保存", "Save"),
            Self::Copy => l(locale, "创建副本", "Create Copy"),
            Self::Delete => l(locale, "删除", "Delete"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueLocalPlaylistRow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub track_count: usize,
    #[serde(default)]
    pub contains: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueProviderPlaylistRow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub track_count: Option<usize>,
    #[serde(default)]
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueAddToPlaylistProviderView {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub writable: bool,
    #[serde(default)]
    pub can_create: bool,
    #[serde(default)]
    pub playlists: Vec<QueueProviderPlaylistRow>,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueAddToPlaylistModel {
    #[serde(default)]
    pub target_label: String,
    #[serde(default)]
    pub local_playlists: Vec<QueueLocalPlaylistRow>,
    #[serde(default)]
    pub provider: Option<QueueAddToPlaylistProviderView>,
    #[serde(default)]
    pub create_scope: Option<String>,
    #[serde(default)]
    pub new_playlist_name: String,
    #[serde(default)]
    pub busy_target: Option<String>,
    #[serde(default)]
    pub error_message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueAddToPlaylistAction {
    UpdateNewName(String),
    StartCreate(String),
    CancelCreate,
    ConfirmCreate,
    ReloadProvider,
    AddLocal(String),
    AddProvider(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum NcmPlaylistMode {
    Create,
    #[default]
    Add,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NcmOwnedPlaylistItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub track_count: Option<usize>,
    #[serde(default)]
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NcmPlaylistDialogModel {
    #[serde(default)]
    pub mode: NcmPlaylistMode,
    #[serde(default)]
    pub new_name: String,
    #[serde(default)]
    pub create_busy: bool,
    #[serde(default)]
    pub create_completed: bool,
    #[serde(default)]
    pub create_error: String,
    #[serde(default)]
    pub add_busy: bool,
    #[serde(default)]
    pub add_error: String,
    #[serde(default)]
    pub add_count: usize,
    #[serde(default)]
    pub owned_playlists: Vec<NcmOwnedPlaylistItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NcmPlaylistAction {
    UpdateName(String),
    ConfirmCreate,
    SwitchToCreate,
    SelectPlaylist(String),
}
