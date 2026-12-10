use super::LocalPagesView;
use super::types::*;
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, MouseButton, SharedString, Window, div, px, rgb, rgba,
};
use serde::{Deserialize, Serialize};
use twilight_ui::{ActiveLocaleState, BohrInput, UiLocale, l};

/// All 11 canonical MusicFocus leaf condition kinds and their Chinese display labels.
pub const FOCUS_RULE_KINDS: [(&str, &str); 11] = [
    ("genre", "流派"),
    ("tag", "标签"),
    ("rating", "评分"),
    ("preference", "偏好"),
    ("auto_blocked", "自动播放屏蔽"),
    ("year", "年份"),
    ("source", "来源/格式"),
    ("last_played", "最近播放"),
    ("not_played_within", "未播放天数"),
    ("classification", "分类维度"),
    ("text", "关键词"),
];

pub fn focus_rule_kind_label(kind: &str) -> &'static str {
    focus_rule_kind_label_for(kind, UiLocale::ZhCn)
}

pub fn focus_rule_kind_label_for(kind: &str, locale: UiLocale) -> &'static str {
    match kind {
        "genre" => l(locale, "流派", "Genre"),
        "tag" => l(locale, "标签", "Tag"),
        "rating" => l(locale, "评分", "Rating"),
        "preference" => l(locale, "偏好", "Preference"),
        "auto_blocked" => l(locale, "自动播放屏蔽", "Auto-Play Excluded"),
        "year" => l(locale, "年份", "Year"),
        "source" => l(locale, "来源/格式", "Source / Format"),
        "last_played" => l(locale, "最近播放", "Last Played"),
        "not_played_within" => l(locale, "未播放天数", "Not Played Within"),
        "classification" => l(locale, "分类维度", "Classification"),
        _ => l(locale, "关键词", "Keyword"),
    }
}

pub fn next_focus_rule_kind(current: &str) -> &'static str {
    let idx = FOCUS_RULE_KINDS
        .iter()
        .position(|(k, _)| *k == current)
        .unwrap_or(FOCUS_RULE_KINDS.len() - 1);
    FOCUS_RULE_KINDS[(idx + 1) % FOCUS_RULE_KINDS.len()].0
}

pub fn default_op_for_focus_kind(kind: &str) -> &'static str {
    match kind {
        "rating" => "gte",
        "year" => "between",
        "last_played" => "withinDays",
        "not_played_within" => "beforeDays",
        "text" => "contains",
        _ => "is",
    }
}

pub fn focus_op_label(op: &str) -> &'static str {
    focus_op_label_for(op, UiLocale::ZhCn)
}

pub fn focus_op_label_for(op: &str, locale: UiLocale) -> &'static str {
    match op {
        "gte" => "≥",
        "lte" => "≤",
        "eq" => "=",
        "unrated" => l(locale, "未评分", "Unrated"),
        "between" => l(locale, "区间", "Between"),
        "withinDays" => l(locale, "近 N 天", "Within N Days"),
        "beforeDays" => l(locale, "超过 N 天", "More Than N Days Ago"),
        "never" => l(locale, "从未播放", "Never Played"),
        "contains" => l(locale, "包含", "Contains"),
        _ => l(locale, "为", "Is"),
    }
}

pub fn next_op_for_focus_kind(kind: &str, current: &str) -> &'static str {
    let ops: &[&str] = match kind {
        "rating" => &["gte", "lte", "eq", "between", "unrated"],
        "year" => &["between", "gte", "lte", "eq"],
        "last_played" => &["withinDays", "beforeDays", "never"],
        "not_played_within" => &["beforeDays"],
        "text" => &["contains"],
        _ => &["is"],
    };
    let idx = ops
        .iter()
        .position(|o| *o == current)
        .unwrap_or(ops.len().saturating_sub(1));
    ops[(idx + 1) % ops.len()]
}

pub fn next_focus_combinator(current: &str) -> &'static str {
    match current {
        "all" | "" => "any",
        "any" => "not",
        _ => "all",
    }
}

pub fn focus_combinator_label(combinator: &str) -> &'static str {
    focus_combinator_label_for(combinator, UiLocale::ZhCn)
}

pub fn focus_combinator_label_for(combinator: &str, locale: UiLocale) -> &'static str {
    match combinator {
        "any" => l(locale, "满足任一 (OR)", "Match Any (OR)"),
        "not" => l(locale, "排除 (NOT)", "Exclude (NOT)"),
        _ => l(locale, "满足全部 (AND)", "Match All (AND)"),
    }
}

pub fn next_focus_sort(current: &str) -> &'static str {
    match current {
        "relevance" | "" => "title",
        "title" => "added_at",
        "added_at" => "last_played",
        "last_played" => "rating",
        "rating" => "random",
        _ => "relevance",
    }
}

pub fn focus_sort_label(sort: &str) -> &'static str {
    focus_sort_label_for(sort, UiLocale::ZhCn)
}

pub fn focus_sort_label_for(sort: &str, locale: UiLocale) -> &'static str {
    match sort {
        "title" => l(locale, "按标题", "By Title"),
        "added_at" => l(locale, "按添加时间", "By Date Added"),
        "last_played" => l(locale, "按最近播放", "By Last Played"),
        "rating" => l(locale, "按评分", "By Rating"),
        "random" => l(locale, "随机排序", "Random"),
        _ => l(locale, "按相关度", "By Relevance"),
    }
}

fn focus_value_placeholder(kind: &str, locale: UiLocale) -> &'static str {
    match kind {
        "genre" => l(locale, "流派名称或 ID", "Genre name or ID"),
        "tag" => l(locale, "标签名称或 ID", "Tag name or ID"),
        "rating" => l(locale, "步数 1–10 (如 8=4.0★)", "Steps 1–10 (e.g. 8=4.0★)"),
        "preference" => "favorite / ban / none",
        "auto_blocked" => "true / false",
        "year" => l(locale, "起始年份 (如 2020)", "Start year (e.g. 2020)"),
        "source" => "local / flac / dsd / ncm",
        "last_played" | "not_played_within" => l(locale, "天数 (如 30)", "Days (e.g. 30)"),
        "classification" => l(locale, "维度:值", "Dimension:Value"),
        _ => l(locale, "输入关键词…", "Enter keywords…"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationFolderItem {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub track_count: usize,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationTagItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub member_count: usize,
    #[serde(default)]
    pub name_revision: i64,
    #[serde(default)]
    pub members_revision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationRatedItem {
    #[serde(default)]
    pub target_key: String,
    #[serde(default)]
    pub entity_id: String,
    #[serde(default)]
    pub track_id: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub steps: u8,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationPreferenceItem {
    #[serde(default)]
    pub target_key: String,
    #[serde(default)]
    pub entity_id: String,
    #[serde(default)]
    pub track_id: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FocusRuleDraft {
    #[serde(default)]
    pub id: u64,
    #[serde(default)]
    pub group_combinator: Option<String>,
    #[serde(default)]
    pub negated: bool,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub op: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub value2: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationFocusPresetItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub ast_json: String,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub name_revision: i64,
    #[serde(default)]
    pub query_revision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationExplorationItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub in_library: bool,
    #[serde(default)]
    pub source_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationExplorationRelation {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub relation_kind: String,
    #[serde(default)]
    pub direction: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub raw_role: String,
    #[serde(default)]
    pub target_id: String,
    #[serde(default)]
    pub target_kind: String,
    #[serde(default)]
    pub target_title: String,
    #[serde(default)]
    pub target_subtitle: String,
    #[serde(default)]
    pub attributes: Vec<String>,
    #[serde(default)]
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationExplorationDetail {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub references: Vec<(String, String)>,
    #[serde(default)]
    pub relations: Vec<CurationExplorationRelation>,
    #[serde(default)]
    pub participation: Vec<CurationExplorationItem>,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationGenreNode {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub name_en: String,
    #[serde(default)]
    pub is_builtin: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parent_ids: Vec<String>,
    #[serde(default)]
    pub child_ids: Vec<String>,
    #[serde(default)]
    pub track_count: usize,
    #[serde(default)]
    pub user_modified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationGenreUnmapped {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub normalized: String,
    #[serde(default)]
    pub raw_value: String,
    #[serde(default)]
    pub ignored: bool,
    #[serde(default)]
    pub occurrence_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationVersionGroupItem {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub version_label: String,
    #[serde(default)]
    pub source_count: usize,
    #[serde(default)]
    pub providers: Vec<String>,
    #[serde(default)]
    pub is_preferred: bool,
}

/// Extensible M1b Curation domain view model (Focus, Exploration, Genres, Tags, Ratings, Preferences, Versions, Folders).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CurationModel {
    #[serde(default)]
    pub original_focus_query: Option<serde_json::Value>,
    /// Retain the complete legacy track AST; its old editor cannot represent every nested node.
    #[serde(default)]
    pub legacy_focus_ast: Option<serde_json::Value>,
    #[serde(default)]
    pub legacy_focus_editable: bool,
    #[serde(default)]
    pub original_focus_page: serde_json::Value,
    #[serde(default)]
    pub original_focus_loading: bool,
    pub active_focus_preset_id: Option<String>,
    pub focus_total: usize,
    pub tags_count: usize,
    pub genres_count: usize,
    pub status_notice: Option<String>,

    // F6 FolderGrid & A-Z Rail & Tag Filter Selection
    #[serde(default)]
    pub folders: Vec<CurationFolderItem>,
    #[serde(default)]
    pub active_folder: Option<String>,
    #[serde(default)]
    pub folder_view: twilight_core::twilight_db::album_view::AlbumViewState,
    #[serde(default)]
    pub folder_duration_ms: u64,
    #[serde(default)]
    pub active_letter: Option<char>,
    #[serde(default)]
    pub letter_counts: Vec<(char, usize)>,
    #[serde(default)]
    pub active_tag_filter_id: Option<String>,
    #[serde(default)]
    pub track_tag_map: Vec<(String, Vec<String>)>,

    // F7 Tags CRUD
    #[serde(default)]
    pub tags: Vec<CurationTagItem>,
    #[serde(default)]
    pub tag_create_name: String,
    #[serde(default)]
    pub tag_create_color: Option<String>,
    #[serde(default)]
    pub tag_rename_id: Option<String>,
    #[serde(default)]
    pub tag_rename_name: String,
    #[serde(default)]
    pub tag_delete_confirm_id: Option<String>,
    #[serde(default)]
    pub tag_merge_source_id: Option<String>,

    // F7 PersonalRatings & PersonalPreferences Browse
    #[serde(default)]
    pub rated_items: Vec<CurationRatedItem>,
    #[serde(default)]
    pub rated_min_steps: Option<u8>,
    #[serde(default)]
    pub rated_kind_filter: String,
    #[serde(default)]
    pub rated_sort: String,
    #[serde(default)]
    pub preference_items: Vec<CurationPreferenceItem>,
    #[serde(default)]
    pub preference_state_filter: String,
    #[serde(default)]
    pub preference_kind_filter: String,

    // F8 MusicFocusPanel (Boolean Tree, Facets, Presets)
    #[serde(default)]
    pub focus_combinator: String,
    #[serde(default)]
    pub focus_rules: Vec<FocusRuleDraft>,
    #[serde(default)]
    pub focus_sort: String,
    #[serde(default)]
    pub focus_sort_desc: bool,
    #[serde(default)]
    pub focus_random_seed: String,
    #[serde(default)]
    pub focus_facets_genres: Vec<(String, String, usize)>,
    #[serde(default)]
    pub focus_facets_tags: Vec<(String, String, usize)>,
    #[serde(default)]
    pub focus_facets_providers: Vec<(String, String, usize)>,
    #[serde(default)]
    pub focus_facets_years: Vec<(String, String, usize)>,
    #[serde(default)]
    pub focus_presets: Vec<CurationFocusPresetItem>,
    #[serde(default)]
    pub focus_preset_name_draft: String,
    #[serde(default)]
    pub focus_error: Option<String>,
    #[serde(default)]
    pub focus_active: bool,

    // F8 MusicExplorationPanel
    #[serde(default)]
    pub exploration_query: String,
    #[serde(default)]
    pub exploration_kind: String,
    #[serde(default)]
    pub exploration_library_only: bool,
    #[serde(default)]
    pub exploration_results: Vec<CurationExplorationItem>,
    #[serde(default)]
    pub exploration_selected: Option<CurationExplorationDetail>,
    #[serde(default)]
    pub exploration_history: Vec<String>,
    #[serde(default)]
    pub exploration_relation_direction: String,
    #[serde(default)]
    pub exploration_relation_role: String,
    #[serde(default)]
    pub exploration_perf_title_draft: String,

    // F8 GenreWorkspacePanel
    #[serde(default)]
    pub genre_workspace_open: bool,
    #[serde(default)]
    pub genre_nodes: Vec<CurationGenreNode>,
    #[serde(default)]
    pub genre_unmapped: Vec<CurationGenreUnmapped>,
    #[serde(default)]
    pub genre_selected_id: Option<String>,
    #[serde(default)]
    pub genre_new_name: String,
    #[serde(default)]
    pub genre_new_name_en: String,
    #[serde(default)]
    pub genre_new_parent_id: Option<String>,
    #[serde(default)]
    pub genre_override_target_id: Option<String>,
    #[serde(default)]
    pub genre_override_target_title: String,
    #[serde(default)]
    pub genre_override_evidence: Vec<(String, String, String)>,
    #[serde(default)]
    pub genre_override_selected_ids: Vec<String>,
    #[serde(default)]
    pub genre_override_is_manual: bool,
    #[serde(default)]
    pub genre_error: Option<String>,

    // F8 Inline MusicVersions
    #[serde(default)]
    pub versions_scope: String,
    #[serde(default)]
    pub versions_groups: Vec<CurationVersionGroupItem>,
}

impl CurationModel {
    pub fn effective_focus_combinator(&self) -> &str {
        if self.focus_combinator.is_empty() {
            "all"
        } else {
            self.focus_combinator.as_str()
        }
    }

    pub fn effective_focus_sort(&self) -> &str {
        if self.focus_sort.is_empty() {
            "relevance"
        } else {
            self.focus_sort.as_str()
        }
    }

    pub fn effective_rated_kind_filter(&self) -> &str {
        if self.rated_kind_filter.is_empty() {
            "all"
        } else {
            self.rated_kind_filter.as_str()
        }
    }

    pub fn effective_rated_sort(&self) -> &str {
        if self.rated_sort.is_empty() {
            "rating_desc"
        } else {
            self.rated_sort.as_str()
        }
    }

    pub fn effective_preference_state_filter(&self) -> &str {
        if self.preference_state_filter.is_empty() {
            "all"
        } else {
            self.preference_state_filter.as_str()
        }
    }

    pub fn effective_preference_kind_filter(&self) -> &str {
        if self.preference_kind_filter.is_empty() {
            "all"
        } else {
            self.preference_kind_filter.as_str()
        }
    }

    pub fn effective_exploration_kind(&self) -> &str {
        if self.exploration_kind.is_empty() {
            "all"
        } else {
            self.exploration_kind.as_str()
        }
    }

    pub fn effective_exploration_direction(&self) -> &str {
        if self.exploration_relation_direction.is_empty() {
            "both"
        } else {
            self.exploration_relation_direction.as_str()
        }
    }

    pub fn effective_exploration_role(&self) -> &str {
        if self.exploration_relation_role.is_empty() {
            "all"
        } else {
            self.exploration_relation_role.as_str()
        }
    }

    pub fn effective_versions_scope(&self) -> &str {
        if self.versions_scope.is_empty() {
            "tracks"
        } else {
            self.versions_scope.as_str()
        }
    }
}

/// Extensible M1b Curation domain actions dispatched from `LocalPagesView`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurationAction {
    OpenSection(LibraryDetailSection),
    Refresh,

    // FolderGrid, A-Z Rail, Multi-Select & Bulk Toolbar, Dialogs
    OpenFolder(Option<String>),
    SetInitialLetter(Option<char>),
    ToggleSelectAll,
    BulkQueueAdd,
    BulkPlayNext,
    BulkFavorite,
    BulkBan,
    BulkAddPlaylist,
    BulkRemoveFromLibrary,
    BulkMoveToTrash,
    OpenRemovedRecords,
    BulkClearSelection,
    OpenImportDialog,
    OpenVersionsDialog,

    // MusicFocusPanel
    FocusSetCombinator(String),
    FocusAddRule {
        kind: String,
    },
    FocusAddGroup {
        combinator: String,
    },
    FocusUpdateRule(FocusRuleDraft),
    FocusRemoveRule(u64),
    FocusToggleRuleNegated(u64),
    FocusClear,
    FocusApplyFacet {
        kind: String,
        value: String,
    },
    FocusSetSort {
        sort: String,
        desc: bool,
    },
    FocusPlay,
    OriginalFocusPage(usize),
    OriginalFocusPlaySource(String),
    FocusPresetNameDraft(String),
    FocusSavePreset,
    FocusLoadPreset(String),
    FocusDeletePreset(String),

    // Tags CRUD & Filter
    TagCreateNameDraft(String),
    TagCreateColorDraft(Option<String>),
    TagCreate,
    TagBeginRename(Option<String>),
    TagRenameDraft(String),
    TagCommitRename,
    TagCycleColor(String),
    TagDeleteConfirm(Option<String>),
    TagDeleteCommit(String),
    TagStartMerge(Option<String>),
    TagCommitMerge {
        source_id: String,
        target_id: String,
    },
    TagAssignSelected(Option<String>),
    TagToggleFilter(Option<String>),
    TagPlay(String),

    // PersonalRatings & PersonalPreferences Browse
    RatingsSetMinSteps(Option<u8>),
    RatingsSetKindFilter(String),
    RatingsSetSort(String),
    RatingsClearTarget {
        kind: String,
        entity_id: String,
        track_id: Option<String>,
    },
    PreferencesSetStateFilter(String),
    PreferencesSetKindFilter(String),
    PreferencesToggleTrack {
        target_key: String,
        entity_id: String,
        kind: String,
        track_id: Option<String>,
        state: String,
    },
    PreferencesPlayAllFavorites,

    // MusicExplorationPanel
    ExplorationSetQuery(String),
    ExplorationSetKind(String),
    ExplorationToggleScope,
    ExplorationSelectEntity(String),
    ExplorationBack,
    ExplorationSetRelationDirection(String),
    ExplorationSetRelationRole(String),
    ExplorationPerfTitleDraft(String),
    ExplorationSavePerformance {
        work_id: String,
        title: String,
    },
    ExplorationDeletePerformance(String),

    // GenreWorkspacePanel
    GenreToggleWorkspace,
    GenreCustomToggle,GenreCustomDraft(String),GenreCustomAdd(Option<String>),GenreCustomRemove(String),
    GenreNewNameDraft(String),
    GenreNewNameEnDraft(String),
    GenreNewParentDraft(Option<String>),
    GenreCreate,
    GenreSelectNode(Option<String>),
    GenreReparent {
        child_id: String,
        parent_id: Option<String>,
    },
    GenreDelete {
        id: String,
        replacement_id: Option<String>,
    },
    GenreMerge {
        source_id: String,
        target_id: String,
    },
    GenreMapAlias {
        provider: String,
        raw_value: String,
        genre_id: Option<String>,
        ignored: bool,
    },
    GenreCreateAndMap {
        provider: String,
        raw_value: String,
        name: String,
    },
    GenreInspectTarget {
        target_kind: String,
        target_id: String,
    },
    GenreToggleOverrideGenre(String),
    GenreClearOverride,

    // Inline MusicVersions
    VersionsSetScope(String),
}

impl LocalPagesView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_focus_utility_card(
        &self, _dark: bool, card_bg: gpui::Rgba, border_subtle: gpui::Rgba,
        pill_bg: gpui::Rgba, muted: gpui::Rgba, focus_open: bool,
        _window: &mut Window, cx: &mut Context<Self>,
    ) -> gpui::Div {
        let locale = ActiveLocaleState::current(cx);
        let actions = self.actions.clone();
        div().flex_1().min_w(px(300.)).p(px(16.)).rounded(px(12.))
            .bg(card_bg).border_1().border_color(border_subtle).flex().flex_col().gap(px(8.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Focus"))
            .child(div().text_color(muted).text_size(px(13.)).child(l(locale,
                "组合音乐库条件，或打开保存的查询。", "Combine library conditions or open a saved query.")))
            .child(div().on_children_prepainted(|bounds,_,cx|twilight_ui::audit::record("sl-toggle-focus".into(),bounds,cx))
                .id("sl-toggle-focus").px(px(10.)).py(px(6.)).rounded(px(8.)).bg(pill_bg).cursor_pointer()
                .on_click(move|_,_,_|actions.dispatch(&LocalPagesAction::SetDetailSection(if focus_open{LibraryDetailSection::Tracks}else{LibraryDetailSection::MusicFocus})))
                .child(l(locale,"打开 Focus","Open Focus")))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_focus_panel(
        &self,
        dark: bool,
        card_bg: gpui::Rgba,
        border_subtle: gpui::Rgba,
        pill_bg: gpui::Rgba,
        muted: gpui::Rgba,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(ast)=&self.model.curation.legacy_focus_ast {if !self.model.curation.legacy_focus_editable{return self.render_legacy_focus(ast,card_bg,border_subtle,muted,cx);}}
        else if let Some(panel)=&self.music_focus {return panel.clone().into_any_element();}
        if self.model.curation.original_focus_query.is_some() {
            return self.render_original_focus_panel(card_bg,border_subtle,pill_bg,muted,cx);
        }
        let locale = ActiveLocaleState::current(cx);
        let curation = &self.model.curation;
        let combinator = curation.effective_focus_combinator().to_string();
        let next_comb = next_focus_combinator(&combinator).to_string();
        let sort_key = curation.effective_focus_sort().to_string();
        let next_sort = next_focus_sort(&sort_key).to_string();
        let sort_desc = curation.focus_sort_desc;

        let act_comb = self.actions.clone();
        let act_add_group = self.actions.clone();
        let act_clear = self.actions.clone();
        let act_sort = self.actions.clone();
        let act_sort_dir = self.actions.clone();

        let accent_bg = if dark {
            rgba(0x2563eb2c)
        } else {
            rgba(0x2563eb18)
        };
        let accent_border = if dark {
            rgba(0x60a5fa55)
        } else {
            rgba(0x2563eb48)
        };
        let danger_bg = if dark {
            rgba(0xef444424)
        } else {
            rgba(0xef444414)
        };

        let toolbar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "focus-combinator-toggle".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("focus-combinator-toggle")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(accent_bg)
                            .border_1()
                            .border_color(accent_border)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_comb.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusSetCombinator(next_comb.clone()),
                                ));
                            })
                            .child(focus_combinator_label_for(&combinator, locale)),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "focus-add-group".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("focus-add-group")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_add_group.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusAddGroup {
                                        combinator: "any".to_string(),
                                    },
                                ));
                            })
                            .child(l(locale, "+ 添加分组", "+ Add Group")),
                    )
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record("focus-clear".to_string(), bounds, cx);
                            })
                            .id("focus-clear")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .text_color(muted)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_clear.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusClear,
                                ));
                            })
                            .child(l(locale, "清空条件", "Clear Rules")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "focus-sort-toggle".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("focus-sort-toggle")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_sort.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusSetSort {
                                        sort: next_sort.clone(),
                                        desc: sort_desc,
                                    },
                                ));
                            })
                            .child(focus_sort_label_for(&sort_key, locale)),
                    )
                    .child({
                        let sort_for_dir = sort_key.clone();
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                twilight_ui::audit::record(
                                    "focus-sort-dir".to_string(),
                                    bounds,
                                    cx,
                                );
                            })
                            .id("focus-sort-dir")
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(pill_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_sort_dir.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusSetSort {
                                        sort: sort_for_dir.clone(),
                                        desc: !sort_desc,
                                    },
                                ));
                            })
                            .child(if sort_desc {
                                l(locale, "降序 ↓", "Desc ↓")
                            } else {
                                l(locale, "升序 ↑", "Asc ↑")
                            })
                    })
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(if locale.is_en() {
                                format!(
                                    "{} matched · {} selected",
                                    curation.focus_total,
                                    self.selection.selected_count()
                                )
                            } else {
                                format!(
                                    "匹配 {} 首 · 已选 {} 首",
                                    curation.focus_total,
                                    self.selection.selected_count()
                                )
                            }),
                    ),
            );

        // Recursive/grouped rule list
        let mut rules_box = div().flex().flex_col().gap(px(6.0));
        if curation.focus_rules.is_empty() {
            rules_box = rules_box.child(
                div()
                    .py(px(8.0))
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(l(
                        locale,
                        "暂无 Focus 条件，点击「+ 添加条件」或下方分面标签快速构建布尔查询。",
                        "No Focus rules yet. Click \"+ Add Rule\" or a facet chip below to build a boolean query.",
                    )),
            );
        } else {
            for (idx, rule) in curation.focus_rules.iter().enumerate() {
                let row_audit = format!("focus-rule-{idx}");
                let not_audit = format!("focus-rule-not-{idx}");
                let kind_audit = format!("focus-rule-kind-{idx}");
                let op_audit = format!("focus-rule-op-{idx}");
                let val_audit = format!("focus-rule-val-{idx}");
                let val2_audit = format!("focus-rule-val2-{idx}");
                let rem_audit = format!("focus-rule-remove-{idx}");

                let rule_id = rule.id;
                let act_not = self.actions.clone();
                let act_kind = self.actions.clone();
                let act_op = self.actions.clone();
                let act_val = self.actions.clone();
                let act_val2 = self.actions.clone();
                let act_rem = self.actions.clone();

                let mut next_kind_draft = rule.clone();
                let nk = next_focus_rule_kind(&rule.kind);
                next_kind_draft.kind = nk.to_string();
                next_kind_draft.op = default_op_for_focus_kind(nk).to_string();

                let mut next_op_draft = rule.clone();
                next_op_draft.op = next_op_for_focus_kind(&rule.kind, &rule.op).to_string();

                let val_draft_base = rule.clone();
                let val2_draft_base = rule.clone();
                let show_val2 = rule.kind == "year"
                    || (rule.kind == "rating" && rule.op == "between");
                let show_val1 = rule.op != "unrated" && rule.op != "never";

                let val_focus = window
                    .use_keyed_state(
                        SharedString::from(format!("focus-rule-val-focus-{rule_id}")),
                        cx,
                        |_, app| app.focus_handle(),
                    )
                    .read(cx)
                    .clone();

                let mut row = div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(row_audit.clone(), bounds, cx);
                    })
                    .id(SharedString::from(format!("focus-rule-{idx}")))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .when(rule.group_combinator.is_some(), |d| d.ml(px(18.0)))
                    .rounded(px(8.0))
                    .bg(pill_bg)
                    .border_1()
                    .border_color(border_subtle);

                if let Some(group_comb) = &rule.group_combinator {
                    row = row.child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(accent_bg)
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if locale.is_en() {
                                format!("Group·{}", group_comb.to_uppercase())
                            } else {
                                format!("分组·{}", group_comb.to_uppercase())
                            }),
                    );
                }

                row = row
                    .child(
                        div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(not_audit.clone(), bounds, cx);
                            })
                            .id(SharedString::from(format!("focus-rule-not-{idx}")))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(if rule.negated { danger_bg } else { card_bg })
                            .border_1()
                            .border_color(if rule.negated {
                                rgba(0xef444466)
                            } else {
                                border_subtle
                            })
                            .text_size(px(11.0))
                            .text_color(if rule.negated {
                                rgb(0xf87171)
                            } else {
                                muted
                            })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_not.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusToggleRuleNegated(rule_id),
                                ));
                            })
                            .child(if rule.negated {
                                l(locale, "排除 NOT", "Exclude NOT")
                            } else {
                                l(locale, "包含", "Include")
                            }),
                    )
                    .child(
                        div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(kind_audit.clone(), bounds, cx);
                            })
                            .id(SharedString::from(format!("focus-rule-kind-{idx}")))
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_kind.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusUpdateRule(next_kind_draft.clone()),
                                ));
                            })
                            .child(format!("{} ▾", focus_rule_kind_label_for(&rule.kind, locale))),
                    )
                    .child(
                        div()
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(op_audit.clone(), bounds, cx);
                            })
                            .id(SharedString::from(format!("focus-rule-op-{idx}")))
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(card_bg)
                            .border_1()
                            .border_color(border_subtle)
                            .text_size(px(11.5))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                act_op.dispatch(&LocalPagesAction::Curation(
                                    CurationAction::FocusUpdateRule(next_op_draft.clone()),
                                ));
                            })
                            .child(focus_op_label_for(&rule.op, locale)),
                    );

                if show_val1 {
                    let val_audit_id = val_audit.clone();
                    row = row.child(
                        div()
                            .w(px(164.0))
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(val_audit_id.clone(), bounds, cx);
                            })
                            .child(
                                BohrInput::new(
                                    SharedString::from(val_audit),
                                    rule.value.clone(),
                                )
                                .placeholder(focus_value_placeholder(&rule.kind, locale))
                                .font_size(11.5)
                                .h(px(26.0))
                                .track_focus(val_focus)
                                .on_change(move |v, _, _| {
                                    let mut updated = val_draft_base.clone();
                                    updated.value = v;
                                    act_val.dispatch(&LocalPagesAction::Curation(
                                        CurationAction::FocusUpdateRule(updated),
                                    ));
                                }),
                            ),
                    );
                }

                if show_val2 {
                    let val2_focus = window
                        .use_keyed_state(
                            SharedString::from(format!("focus-rule-val2-focus-{rule_id}")),
                            cx,
                            |_, app| app.focus_handle(),
                        )
                        .read(cx)
                        .clone();
                    let val2_audit_id = val2_audit.clone();
                    row = row.child(
                        div()
                            .w(px(120.0))
                            .on_children_prepainted(move |bounds, _, cx| {
                                twilight_ui::audit::record(val2_audit_id.clone(), bounds, cx);
                            })
                            .child(
                                BohrInput::new(
                                    SharedString::from(val2_audit),
                                    rule.value2.clone(),
                                )
                                .placeholder(l(locale, "上限值", "Upper bound"))
                                .font_size(11.5)
                                .h(px(26.0))
                                .track_focus(val2_focus)
                                .on_change(move |v, _, _| {
                                    let mut updated = val2_draft_base.clone();
                                    updated.value2 = v;
                                    act_val2.dispatch(&LocalPagesAction::Curation(
                                        CurationAction::FocusUpdateRule(updated),
                                    ));
                                }),
                            ),
                    );
                }

                row = row.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(rem_audit.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("focus-rule-remove-{idx}")))
                        .ml_auto()
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(6.0))
                        .text_size(px(11.0))
                        .text_color(muted)
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_rem.dispatch(&LocalPagesAction::Curation(
                                CurationAction::FocusRemoveRule(rule_id),
                            ));
                        })
                        .child("✕"),
                );

                rules_box = rules_box.child(row);
            }
        }

        // Quick 11-leaf type launcher strip
        let mut kind_bar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(5.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(l(locale, "快速添加：", "Quick Add:")),
            );
        for (kind_key, _) in FOCUS_RULE_KINDS {
            let kind_label = focus_rule_kind_label_for(kind_key, locale);
            let act_k = self.actions.clone();
            let k_owned = kind_key.to_string();
            let audit_id = format!("focus-quick-kind-{kind_key}");
            kind_bar = kind_bar.child(
                div()
                    .on_children_prepainted(move |bounds, _, cx| {
                        twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                    })
                    .id(SharedString::from(format!("focus-quick-kind-{kind_key}")))
                    .px(px(7.0))
                    .py(px(2.5))
                    .rounded_full()
                    .bg(pill_bg)
                    .border_1()
                    .border_color(border_subtle)
                    .text_size(px(10.5))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        act_k.dispatch(&LocalPagesAction::Curation(
                            CurationAction::FocusAddRule {
                                kind: k_owned.clone(),
                            },
                        ));
                    })
                    .child(format!("+ {kind_label}")),
            );
        }

        // Facets strip
        let mut facets_section = div().flex().flex_col().gap(px(6.0));
        let facet_groups: [(&str, &str, &[(String, String, usize)]); 4] = [
            ("genre", l(locale, "流派分面", "Genre Facets"), &curation.focus_facets_genres),
            ("tag", l(locale, "标签分面", "Tag Facets"), &curation.focus_facets_tags),
            ("source", l(locale, "来源分面", "Source Facets"), &curation.focus_facets_providers),
            ("year", l(locale, "年份分面", "Year Facets"), &curation.focus_facets_years),
        ];
        let mut has_facets = false;
        for (group_key, group_label, items) in facet_groups {
            if items.is_empty() {
                continue;
            }
            has_facets = true;
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(muted)
                        .child(if locale.is_en() {
                            format!("{group_label}:")
                        } else {
                            format!("{group_label}：")
                        }),
                );
            for (idx, (val_key, label, count)) in items.iter().take(8).enumerate() {
                let audit_id = format!("focus-facet-{group_key}-{idx}");
                let act_f = self.actions.clone();
                let fk = group_key.to_string();
                let fv = val_key.clone();
                row = row.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            twilight_ui::audit::record(audit_id.clone(), bounds, cx);
                        })
                        .id(SharedString::from(format!("focus-facet-{group_key}-{idx}")))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded_full()
                        .bg(pill_bg)
                        .border_1()
                        .border_color(border_subtle)
                        .text_size(px(11.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            act_f.dispatch(&LocalPagesAction::Curation(
                                CurationAction::FocusApplyFacet {
                                    kind: fk.clone(),
                                    value: fv.clone(),
                                },
                            ));
                        })
                        .child(format!("{label} ({count})")),
                );
            }
            facets_section = facets_section.child(row);
        }

        // Saved presets bar
        let mut presets_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(l(locale, "已保存方案：", "Saved Presets:")),
            );
        if curation.focus_presets.is_empty() {
            presets_row = presets_row.child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(l(locale, "暂无已保存方案", "No saved presets")),
            );
        } else {
            for (idx, preset) in curation.focus_presets.iter().enumerate() {
                let active = curation.active_focus_preset_id.as_deref() == Some(preset.id.as_str());
                let load_audit = format!("focus-preset-load-{idx}");
                let del_audit = format!("focus-preset-delete-{idx}");
                let pid_load = preset.id.clone();
                let pid_del = preset.id.clone();
                let act_load = self.actions.clone();
                let act_del = self.actions.clone();
                presets_row = presets_row.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .rounded_full()
                        .bg(if active { accent_bg } else { pill_bg })
                        .border_1()
                        .border_color(if active { accent_border } else { border_subtle })
                        .overflow_hidden()
                        .child(
                            div()
                                .on_children_prepainted(move |bounds, _, cx| {
                                    twilight_ui::audit::record(load_audit.clone(), bounds, cx);
                                })
                                .id(SharedString::from(format!("focus-preset-load-{idx}")))
                                .px(px(9.0))
                                .py(px(3.0))
                                .text_size(px(11.5))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_load.dispatch(&LocalPagesAction::Curation(
                                        CurationAction::FocusLoadPreset(pid_load.clone()),
                                    ));
                                })
                                .child(preset.name.clone()),
                        )
                        .child(
                            div()
                                .on_children_prepainted(move |bounds, _, cx| {
                                    twilight_ui::audit::record(del_audit.clone(), bounds, cx);
                                })
                                .id(SharedString::from(format!("focus-preset-delete-{idx}")))
                                .px(px(6.0))
                                .py(px(3.0))
                                .border_l_1()
                                .border_color(border_subtle)
                                .text_size(px(10.5))
                                .text_color(muted)
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                                    act_del.dispatch(&LocalPagesAction::Curation(
                                        CurationAction::FocusDeletePreset(pid_del.clone()),
                                    ));
                                })
                                .child("✕"),
                        ),
                );
            }
        }

        let mut panel = div()
            .id("sl-focus-panel-scroll")
            .flex_shrink_0()
            .max_h(px(280.0))
            .overflow_y_scroll()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(toolbar)
            .child(rules_box)
            .child(kind_bar);

        if has_facets {
            panel = panel.child(facets_section);
        }
        panel = panel.child(presets_row);

        panel.into_any_element()
    }
}
