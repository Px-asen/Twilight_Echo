#[path="genre_workspace_controller.rs"]
mod genre_workspace_controller;
#[path="track_metadata_controller.rs"]
mod track_metadata_controller;
#[path="original_focus_controller.rs"] mod original_focus_controller;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::Event;
use crate::app_controller::*;
use twilight_core::exploration::{ExplorationItem, ExplorationKind, ExplorationService};
use twilight_core::focus::{
    FocusEntityKind, FocusNode, FocusQuery, FocusScope, FocusService, FocusSortField,
    FocusSourceFilter,
};
use twilight_core::genres::GenresService;
use twilight_core::maintenance::{TrackTagWriteRequest, write_track_tags};
use twilight_core::ratings::{PreferencesService, RatingsService};
use twilight_core::scanner::{
    clear_all_exclusions, restore_exclusion,
};
use twilight_core::tags::TagsService;
use twilight_core::twilight_db::library::{
    LIBRARY_MAX_PAGE_SIZE, LibraryQuery, TrackPatch, TrackRecord, get_track_by_id, patch_track,
};
use twilight_core::twilight_db::music_preferences::exclusions::list_exclusions;
use twilight_core::twilight_db::personal::{PreferenceState, toggle_track_favorites};
use twilight_core::twilight_db::version_catalog::Catalog;
use twilight_core::twilight_db::version_rules::{Operation, Scope};
use twilight_core::twilight_db::version_store;
use twilight_core::twilight_media::tag_writer::{TagFieldUpdate, TagWriteInput};
use twilight_core::{ScanJobSnapshot, ScanJobState};
use twilight_pages::dialogs::import_dialog::{
    ImportDialogCommand, ImportDialogModel, ImportExclusionItem,
};
use twilight_pages::dialogs::track_info::{
    CurationDialogAction, TAG_COLOR_SWATCHES, TrackInfoCommand, TrackInfoCreditItem,
    TrackInfoDialogModel, TrackInfoSourceItem, TrackInfoTagItem,
};
use twilight_pages::dialogs::TrackTagEditorModel;
use twilight_pages::local_pages::focus::{
    CurationExplorationDetail, CurationExplorationItem, CurationExplorationRelation,
    CurationFocusPresetItem, CurationFolderItem, CurationGenreNode, CurationGenreUnmapped,
    CurationPreferenceItem, CurationRatedItem, CurationTagItem, CurationVersionGroupItem,
    FocusRuleDraft, default_op_for_focus_kind,
};
use twilight_pages::local_pages::tags::next_tag_swatch_color;
use twilight_pages::local_pages::{
    CurationAction, LibraryRowsSource, LibraryTrackItem, LocalPagesViewModel,
};

/// Async/background domain events owned by M1b Curation (`Focus`, `Exploration`, `Genres`, `Tags`, `TrackInfo`, `Import`).
#[derive(Debug, Clone)]
pub enum CurationEvent {
    Noop,
    FoldersPicked(Vec<String>),
    ScanSnapshotUpdated(ScanJobSnapshot),
}

/// Controller-local state owned by M1b Curation (in-flight guards, scan poll cache, custom filtered tracks).
#[derive(Default)]
pub(super) struct CurationState {
    pub(super) track_info_epoch: u64,
    pub(super) import_epoch:u64,
    pub(super) pending_import:Option<u64>,
    #[cfg(feature="visual-tests")] pub(crate) import_fixture_pick:Option<Result<Option<Vec<String>>,String>>,
    next_focus_rule_id: u64,
    pub(super) original_focus_generation: u64,
    last_scan_poll: Option<Instant>,
    last_scan_snapshot: Option<ScanJobSnapshot>,
    custom_filtered_tracks: Vec<TrackRecord>,
    custom_view_active: bool,
    pub(crate) suppressed_import_confirms: usize,
    pub(crate) suppressed_track_info_confirms: usize,
    pub(crate) executed_import_commands: VecDeque<ImportDialogCommand>,
}

impl CurationState {
    pub(crate) fn reset_modal_guards(&mut self) {
        self.suppressed_import_confirms = 0;
        self.suppressed_track_info_confirms = 0;
        self.executed_import_commands.clear();
    }
}

/// Local structured non-primary credit preserved across `write_track_tags` / `patch_track`
/// (`upsert_tracks_tx` rebuilds `'primary'` rows in `track_artist_credits`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreservedLocalCredit {
    pub role: String,
    pub raw_role: String,
    pub person_name: String,
    pub attributes: Vec<String>,
}

/// Snapshots ONLY local non-primary rows from SQLite `track_artist_credits` (plus their
/// per-row `creditAttributes`/`m1bCreditsAttrs`/`creditRawRoles` from `track_ext.extra_tags_json`),
/// strictly excluding external `music_exploration_relations` and synthesized `tracks.composer` rows.
pub fn snapshot_local_non_primary_credits(
    db: &twilight_core::twilight_db::TwilightDb,
    track_id: &str,
) -> Vec<PreservedLocalCredit> {
    use twilight_core::exploration::normalize_credit_role;
    db.read(|conn| {
        let extra_raw: Option<String> = conn
            .query_row(
                "SELECT extra_tags_json FROM track_ext WHERE track_id = ?1",
                [track_id],
                |r| r.get(0),
            )
            .ok();
        let extra: serde_json::Value = extra_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| serde_json::json!({}));

        let mut attr_map: HashMap<String, Vec<String>> = HashMap::new();
        for key in ["creditAttributes", "m1bCreditsAttrs"] {
            if let Some(obj) = extra.get(key).and_then(|v| v.as_object()) {
                for (k, val) in obj {
                    if let Some(arr) = val.as_array() {
                        let list: Vec<String> = arr
                            .iter()
                            .filter_map(|x| x.as_str().map(str::trim))
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                        if !list.is_empty() {
                            attr_map.insert(k.clone(), list);
                        }
                    }
                }
            }
        }
        let mut raw_role_map: HashMap<String, String> = HashMap::new();
        if let Some(obj) = extra.get("creditRawRoles").and_then(|v| v.as_object()) {
            for (k, val) in obj {
                if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    raw_role_map.insert(k.clone(), s.to_owned());
                }
            }
        }

        let mut stmt = conn.prepare(
            "SELECT ord, artist_name, role
             FROM track_artist_credits
             WHERE track_id = ?1
             ORDER BY ord ASC, role ASC",
        )?;
        let mut out = Vec::new();
        for row in stmt.query_map([track_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (ord, person_name, db_role) = row?;
            let canonical_role = normalize_credit_role(&db_role).to_string();
            if db_role.eq_ignore_ascii_case("primary")
                || canonical_role.eq_ignore_ascii_case("primary_artist")
            {
                continue;
            }
            let comp_canonical = format!("{ord}:{canonical_role}");
            let comp_db = format!("{ord}:{db_role}");
            let attributes = attr_map
                .get(&comp_canonical)
                .or_else(|| attr_map.get(&comp_db))
                .cloned()
                .unwrap_or_default();
            let raw_role = raw_role_map
                .get(&comp_canonical)
                .or_else(|| raw_role_map.get(&comp_db))
                .cloned()
                .unwrap_or(db_role);
            out.push(PreservedLocalCredit {
                role: canonical_role,
                raw_role,
                person_name,
                attributes,
            });
        }
        Ok(out)
    })
    .unwrap_or_default()
}

/// Clears stale credit metadata maps in `track_ext.extra_tags_json` (preventing ord-shift
/// attribute/raw-role mis-attribution) and restores preserved local non-primary credits
/// with their exact `raw_role` and `attributes`.
pub fn restore_local_non_primary_credits(
    db: &twilight_core::twilight_db::TwilightDb,
    track_id: &str,
    credits: &[PreservedLocalCredit],
) {
    let _ = db.write(|tx| {
        let extra_raw: Option<String> = tx
            .query_row(
                "SELECT extra_tags_json FROM track_ext WHERE track_id = ?1",
                [track_id],
                |r| r.get(0),
            )
            .ok();
        if let Some(raw) = extra_raw
            && let Ok(mut extra) = serde_json::from_str::<serde_json::Value>(&raw)
            && let Some(obj) = extra.as_object_mut()
        {
            let mut dirty = false;
            for k in ["creditAttributes", "m1bCreditsAttrs", "creditRawRoles"] {
                if obj.remove(k).is_some() {
                    dirty = true;
                }
            }
            if dirty {
                let updated = extra.to_string();
                let _ = tx.execute(
                    "UPDATE track_ext SET extra_tags_json = ?2 WHERE track_id = ?1",
                    [track_id, updated.as_str()],
                );
            }
        }
        Ok(())
    });
    if credits.is_empty() {
        return;
    }
    let exp_svc = ExplorationService::new(db.clone());
    for credit in credits {
        let role_to_save = if !credit.raw_role.trim().is_empty() {
            credit.raw_role.as_str()
        } else {
            credit.role.as_str()
        };
        let _ = exp_svc.save_track_credit(
            track_id,
            role_to_save,
            &credit.person_name,
            &credit.attributes,
        );
    }
}

fn folder_basename(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

fn parse_rating_steps(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(n) = trimmed.parse::<i64>() {
        return (1..=10).contains(&n).then_some(n);
    }
    let f = trimmed.parse::<f64>().ok()?;
    if !f.is_finite() || f <= 0.0 {
        return None;
    }
    let steps = if f <= 5.0 {
        (f * 2.0).round() as i64
    } else {
        f.round() as i64
    };
    Some(steps.clamp(1, 10))
}

fn build_focus_leaf(rule: &FocusRuleDraft) -> Option<FocusNode> {
    let val = rule.value.trim();
    let leaf = match rule.kind.trim() {
        "genre" => {
            if val.is_empty() {
                return None;
            }
            FocusNode::Genre {
                genre_id: val.to_string(),
            }
        }
        "tag" => {
            if val.is_empty() {
                return None;
            }
            FocusNode::Tag {
                tag_id: val.to_string(),
            }
        }
        "rating" => match rule.op.trim() {
            "unrated" => FocusNode::Not {
                child: Box::new(FocusNode::Rating {
                    min_steps: Some(1),
                    max_steps: Some(10),
                }),
            },
            "lte" => FocusNode::Rating {
                min_steps: None,
                max_steps: Some(parse_rating_steps(val)?),
            },
            "eq" => {
                let s = parse_rating_steps(val)?;
                FocusNode::Rating {
                    min_steps: Some(s),
                    max_steps: Some(s),
                }
            }
            "between" => {
                let lo = parse_rating_steps(val);
                let hi = parse_rating_steps(&rule.value2);
                if lo.is_none() && hi.is_none() {
                    return None;
                }
                FocusNode::Rating {
                    min_steps: lo,
                    max_steps: hi,
                }
            }
            _ => FocusNode::Rating {
                min_steps: Some(parse_rating_steps(val)?),
                max_steps: None,
            },
        },
        "preference" => {
            if val.is_empty() {
                return None;
            }
            let lower = val.to_ascii_lowercase();
            let norm = match lower.as_str() {
                "fav" | "favorite" | "liked" | "喜欢" => "favorite",
                "ban" | "banned" | "禁播" => "ban",
                "none" | "neutral" | "无" => "none",
                other => other,
            };
            FocusNode::Preference {
                state: norm.to_string(),
            }
        }
        "auto_blocked" => {
            let blocked = !matches!(
                val.to_ascii_lowercase().as_str(),
                "false" | "0" | "no" | "否"
            );
            FocusNode::AutomaticPlaybackBlocked { blocked }
        }
        "year" => {
            let y1 = val.parse::<i32>().ok();
            let y2 = rule.value2.trim().parse::<i32>().ok();
            let (min, max) = match rule.op.trim() {
                "gte" => (Some(y1?), None),
                "lte" => (None, Some(y1?)),
                "eq" => {
                    let y = y1?;
                    (Some(y), Some(y))
                }
                _ => {
                    if y1.is_none() && y2.is_none() {
                        return None;
                    }
                    (y1, y2)
                }
            };
            FocusNode::Year { min, max }
        }
        "source" => {
            if val.is_empty() {
                return None;
            }
            let lc = val.to_ascii_lowercase();
            let filter = match lc.as_str() {
                "local" | "ncm" | "qq" | "webdav" | "subsonic" | "navidrome" | "streaming" => {
                    FocusSourceFilter {
                        provider: Some(lc),
                        ..Default::default()
                    }
                }
                "available" | "indexed" | "missing" | "unavailable" => FocusSourceFilter {
                    availability: Some(lc),
                    ..Default::default()
                },
                _ => FocusSourceFilter {
                    kind: Some(lc),
                    ..Default::default()
                },
            };
            FocusNode::Source { filter }
        }
        "last_played" => match rule.op.trim() {
            "never" => FocusNode::Not {
                child: Box::new(FocusNode::LastPlayed { days: 36_500 }),
            },
            "beforeDays" => FocusNode::NotPlayedWithinDays {
                days: val.parse::<u32>().ok()?,
            },
            _ => FocusNode::LastPlayed {
                days: val.parse::<u32>().ok()?,
            },
        },
        "not_played_within" => FocusNode::NotPlayedWithinDays {
            days: val.parse::<u32>().ok()?,
        },
        "classification" => {
            let (dim, v) = val.split_once(':').or_else(|| val.split_once('：'))?;
            let dim = dim.trim();
            let v = v.trim();
            if dim.is_empty() || v.is_empty() {
                return None;
            }
            FocusNode::Classification {
                dimension: dim.to_string(),
                value: v.to_string(),
            }
        }
        _ => {
            if val.is_empty() {
                return None;
            }
            FocusNode::Text {
                query: val.to_string(),
            }
        }
    };

    if rule.negated {
        Some(FocusNode::Not {
            child: Box::new(leaf),
        })
    } else {
        Some(leaf)
    }
}

fn combine_focus_nodes(combinator: &str, mut children: Vec<FocusNode>) -> Option<FocusNode> {
    if children.is_empty() {
        return None;
    }
    match combinator.trim().to_ascii_lowercase().as_str() {
        "any" => {
            if children.len() == 1 {
                children.pop()
            } else {
                Some(FocusNode::Any { children })
            }
        }
        "not" => {
            let inner = if children.len() == 1 {
                children.pop()?
            } else {
                FocusNode::All { children }
            };
            Some(FocusNode::Not {
                child: Box::new(inner),
            })
        }
        _ => {
            if children.len() == 1 {
                children.pop()
            } else {
                Some(FocusNode::All { children })
            }
        }
    }
}

/// Compiles UI `FocusRuleDraft` rows + root combinator into a `twilight_db::focus_store::FocusNode` AST.
pub fn build_focus_ast(combinator: &str, rules: &[FocusRuleDraft]) -> Option<FocusNode> {
    let mut root_children: Vec<FocusNode> = Vec::new();
    let mut grouped: Vec<(String, Vec<FocusNode>)> = Vec::new();

    for rule in rules {
        let Some(node) = build_focus_leaf(rule) else {
            continue;
        };
        if let Some(gc) = rule
            .group_combinator
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some((last_gc, nodes)) = grouped.last_mut()
                && last_gc == gc
            {
                nodes.push(node);
            } else {
                grouped.push((gc.to_string(), vec![node]));
            }
        } else {
            for (gc, nodes) in grouped.drain(..) {
                if let Some(g) = combine_focus_nodes(&gc, nodes) {
                    root_children.push(g);
                }
            }
            root_children.push(node);
        }
    }
    for (gc, nodes) in grouped.drain(..) {
        if let Some(g) = combine_focus_nodes(&gc, nodes) {
            root_children.push(g);
        }
    }

    combine_focus_nodes(combinator, root_children)
}

fn focus_rules_explicitly_target_blocked(rules: &[FocusRuleDraft]) -> bool {
    rules.iter().any(|r| {
        let kind = r.kind.trim();
        if kind == "auto_blocked" {
            return true;
        }
        if kind == "preference" {
            let lower = r.value.trim().to_ascii_lowercase();
            return matches!(lower.as_str(), "ban" | "banned" | "禁播");
        }
        false
    })
}

/// Builds the Focus playback AST, automatically excluding `AutomaticPlaybackBlocked` tracks
/// unless the user's rules explicitly target `ban` or `auto_blocked`.
fn build_focus_play_ast(combinator: &str, rules: &[FocusRuleDraft]) -> Option<FocusNode> {
    let base = build_focus_ast(combinator, rules);
    if focus_rules_explicitly_target_blocked(rules) {
        return base;
    }
    let exclude_blocked = FocusNode::AutomaticPlaybackBlocked { blocked: false };
    Some(match base {
        Some(node) => FocusNode::All {
            children: vec![node, exclude_blocked],
        },
        None => exclude_blocked,
    })
}

fn focus_node_to_draft(
    node: &FocusNode,
    next_id: &mut u64,
    group_combinator: Option<String>,
    negated: bool,
    out: &mut Vec<FocusRuleDraft>,
) {
    let mut alloc = || {
        *next_id = next_id.saturating_add(1);
        *next_id
    };
    match node {
        FocusNode::All { children } => {
            for child in children {
                focus_node_to_draft(child, next_id, Some("all".into()), false, out);
            }
        }
        FocusNode::Any { children } => {
            for child in children {
                focus_node_to_draft(child, next_id, Some("any".into()), false, out);
            }
        }
        FocusNode::Not { child } => match child.as_ref() {
            FocusNode::Rating {
                min_steps: Some(1),
                max_steps: Some(10),
            } if !negated => {
                out.push(FocusRuleDraft {
                    id: alloc(),
                    group_combinator,
                    negated: false,
                    kind: "rating".into(),
                    op: "unrated".into(),
                    value: String::new(),
                    value2: String::new(),
                });
            }
            FocusNode::LastPlayed { days } if *days >= 36_500 && !negated => {
                out.push(FocusRuleDraft {
                    id: alloc(),
                    group_combinator,
                    negated: false,
                    kind: "last_played".into(),
                    op: "never".into(),
                    value: String::new(),
                    value2: String::new(),
                });
            }
            FocusNode::All { children } => {
                for ch in children {
                    focus_node_to_draft(ch, next_id, Some("not".into()), false, out);
                }
            }
            other => focus_node_to_draft(other, next_id, group_combinator, !negated, out),
        },
        FocusNode::Genre { genre_id } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "genre".into(),
            op: "is".into(),
            value: genre_id.clone(),
            value2: String::new(),
        }),
        FocusNode::Tag { tag_id } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "tag".into(),
            op: "is".into(),
            value: tag_id.clone(),
            value2: String::new(),
        }),
        FocusNode::Rating {
            min_steps,
            max_steps,
        } => {
            let (op, value, value2) = match (min_steps, max_steps) {
                (Some(a), Some(b)) if a == b => ("eq", a.to_string(), String::new()),
                (Some(a), Some(b)) => ("between", a.to_string(), b.to_string()),
                (Some(a), None) => ("gte", a.to_string(), String::new()),
                (None, Some(b)) => ("lte", b.to_string(), String::new()),
                (None, None) => ("gte", "8".to_string(), String::new()),
            };
            out.push(FocusRuleDraft {
                id: alloc(),
                group_combinator,
                negated,
                kind: "rating".into(),
                op: op.into(),
                value,
                value2,
            });
        }
        FocusNode::Preference { state } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "preference".into(),
            op: "is".into(),
            value: state.clone(),
            value2: String::new(),
        }),
        FocusNode::AutomaticPlaybackBlocked { blocked } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "auto_blocked".into(),
            op: "is".into(),
            value: if *blocked { "true" } else { "false" }.into(),
            value2: String::new(),
        }),
        FocusNode::Year { min, max } => {
            let (op, value, value2) = match (min, max) {
                (Some(a), Some(b)) if a == b => ("eq", a.to_string(), String::new()),
                (Some(a), Some(b)) => ("between", a.to_string(), b.to_string()),
                (Some(a), None) => ("gte", a.to_string(), String::new()),
                (None, Some(b)) => ("lte", b.to_string(), String::new()),
                (None, None) => ("between", String::new(), String::new()),
            };
            out.push(FocusRuleDraft {
                id: alloc(),
                group_combinator,
                negated,
                kind: "year".into(),
                op: op.into(),
                value,
                value2,
            });
        }
        FocusNode::Source { filter } => {
            let value = filter
                .provider
                .clone()
                .or_else(|| filter.kind.clone())
                .or_else(|| filter.availability.clone())
                .or_else(|| filter.source_id.clone())
                .unwrap_or_default();
            out.push(FocusRuleDraft {
                id: alloc(),
                group_combinator,
                negated,
                kind: "source".into(),
                op: "is".into(),
                value,
                value2: String::new(),
            });
        }
        FocusNode::LastPlayed { days } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "last_played".into(),
            op: "withinDays".into(),
            value: days.to_string(),
            value2: String::new(),
        }),
        FocusNode::NotPlayedWithinDays { days } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "not_played_within".into(),
            op: "beforeDays".into(),
            value: days.to_string(),
            value2: String::new(),
        }),
        FocusNode::Classification { dimension, value } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "classification".into(),
            op: "is".into(),
            value: format!("{dimension}:{value}"),
            value2: String::new(),
        }),
        FocusNode::Text { query } => out.push(FocusRuleDraft {
            id: alloc(),
            group_combinator,
            negated,
            kind: "text".into(),
            op: "contains".into(),
            value: query.clone(),
            value2: String::new(),
        }),
    }
}

fn focus_ast_to_drafts(node: &FocusNode, next_id: &mut u64) -> (String, Vec<FocusRuleDraft>) {
    let mut rules = Vec::new();
    match node {
        FocusNode::All { children } => {
            for child in children {
                focus_node_to_draft(child, next_id, None, false, &mut rules);
            }
            ("all".into(), rules)
        }
        FocusNode::Any { children } => {
            for child in children {
                focus_node_to_draft(child, next_id, None, false, &mut rules);
            }
            ("any".into(), rules)
        }
        FocusNode::Not { child } => match child.as_ref() {
            FocusNode::All { children } => {
                for ch in children {
                    focus_node_to_draft(ch, next_id, None, false, &mut rules);
                }
                ("not".into(), rules)
            }
            other => {
                focus_node_to_draft(other, next_id, None, false, &mut rules);
                ("not".into(), rules)
            }
        },
        leaf => {
            focus_node_to_draft(leaf, next_id, None, false, &mut rules);
            ("all".into(), rules)
        }
    }
}

fn parse_focus_sort_field(sort: &str) -> FocusSortField {
    match sort.trim() {
        "title" => FocusSortField::Title,
        "added_at" => FocusSortField::AddedAt,
        "last_played" => FocusSortField::LastPlayed,
        "rating" => FocusSortField::Rating,
        "random" => FocusSortField::Random,
        _ => FocusSortField::Relevance,
    }
}

fn map_exploration_item(item: ExplorationItem) -> CurationExplorationItem {
    let meta: serde_json::Value =
        serde_json::from_str(&item.entity.metadata_json).unwrap_or(serde_json::Value::Null);
    let in_library = meta
        .get("inLibrary")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or_else(|| item.entity.target_key.starts_with("[\"entity\""));
    let source_count = meta
        .get("sourceCount")
        .or_else(|| meta.get("trackCount"))
        .and_then(serde_json::Value::as_u64)
        .map(|n| n as usize)
        .unwrap_or_else(|| usize::from(in_library));
    CurationExplorationItem {
        id: item.entity.id,
        kind: item.entity.kind.as_str().to_string(),
        title: item.entity.title,
        subtitle: item.entity.subtitle,
        in_library,
        source_count,
    }
}

fn load_versions_groups(
    db: &twilight_core::twilight_db::TwilightDb,
    scope_str: &str,
) -> Vec<CurationVersionGroupItem> {
    let scope = if scope_str == "albums" {
        Scope::Albums
    } else {
        Scope::Tracks
    };
    let Ok(catalog) = Catalog::load(db, scope, &AtomicBool::new(false)) else {
        return Vec::new();
    };
    catalog
        .page("", None, 0)
        .items
        .into_iter()
        .take(50)
        .map(|row| CurationVersionGroupItem {
            key: row.key,
            title: row.title,
            subtitle: row.artist,
            version_label: row.description.clone(),
            source_count: row.count.max(1),
            providers: if row.provider.trim().is_empty() {
                vec!["local".into()]
            } else {
                vec![row.provider]
            },
            is_preferred: row.description.contains("偏好"),
        })
        .collect()
}

fn load_genre_workspace_data(
    db: &twilight_core::twilight_db::TwilightDb,
    genre_summaries: &[twilight_pages::local_pages::GenreSummaryItem],
) -> (Vec<CurationGenreNode>, Vec<CurationGenreUnmapped>) {
    let svc = GenresService::new(db.clone());
    let mut tree = svc.tree().unwrap_or_default();
    if tree.is_empty() {
        let _ = svc.seed_builtins();
        tree = svc.tree().unwrap_or_default();
    }
    let mut count_by_name: HashMap<String, usize> = HashMap::with_capacity(genre_summaries.len());
    for g in genre_summaries {
        count_by_name.insert(g.name.trim().to_lowercase(), g.track_count);
    }
    let nodes = tree
        .into_iter()
        .map(|n| {
            let track_count = count_by_name
                .get(&n.name.trim().to_lowercase())
                .or_else(|| count_by_name.get(&n.name_en.trim().to_lowercase()))
                .or_else(|| count_by_name.get(&n.slug.trim().to_lowercase()))
                .copied()
                .unwrap_or(0);
            CurationGenreNode {
                id: n.id,
                slug: n.slug,
                name: n.name,
                name_en: n.name_en,
                is_builtin: n.is_builtin,
                description: n.description,
                parent_ids: n.parent_ids,
                child_ids: n.child_ids,
                track_count,
                user_modified: n.user_modified,
            }
        })
        .collect();
    let unmapped = svc
        .unmapped()
        .unwrap_or_default()
        .into_iter()
        .map(|u| CurationGenreUnmapped {
            provider: u.provider,
            normalized: u.normalized,
            raw_value: u.raw_value,
            ignored: u.ignored,
            occurrence_count: u.occurrence_count,
        })
        .collect();
    (nodes, unmapped)
}

fn load_rated_items(
    runtime: &TwilightRuntime,
    min_steps: Option<u8>,
    kind_filter: &str,
    sort: &str,
) -> Vec<CurationRatedItem> {
    let covers = CoverResolver::new(runtime);
    let kind_opt = (kind_filter != "all").then_some(kind_filter);
    RatingsService::new(runtime.app().db().clone())
        .list_rated_items(min_steps, kind_opt, sort, 0, 200)
        .map(|(_, items)| {
            items
                .into_iter()
                .map(|it| CurationRatedItem {
                    target_key: it.target_key,
                    entity_id: it.entity_id,
                    track_id: it.track_id,
                    kind: it.kind,
                    title: it.title,
                    artist: it.artist,
                    album: it.album,
                    cover_url: covers.resolve(it.cover_url.as_deref()).or(it.cover_url),
                    steps: it.steps.clamp(1, 10) as u8,
                    updated_at: it.updated_at,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn load_preference_items(
    runtime: &TwilightRuntime,
    state_filter: &str,
    kind_filter: &str,
) -> Vec<CurationPreferenceItem> {
    let covers = CoverResolver::new(runtime);
    let state_opt = match state_filter {
        "favorite" => Some(PreferenceState::Favorite),
        "ban" => Some(PreferenceState::Ban),
        _ => None,
    };
    let kind_opt = (kind_filter != "all").then_some(kind_filter);
    PreferencesService::new(runtime.app().db().clone())
        .list_preference_items(state_opt, kind_opt, 0, 200)
        .map(|(_, items)| {
            items
                .into_iter()
                .map(|it| CurationPreferenceItem {
                    target_key: it.target_key,
                    entity_id: it.entity_id,
                    track_id: it.track_id,
                    kind: it.kind,
                    title: it.title,
                    artist: it.artist,
                    album: it.album,
                    cover_url: covers.resolve(it.cover_url.as_deref()).or(it.cover_url),
                    state: it.state.as_str().to_string(),
                    updated_at: it.updated_at,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn load_exploration_results(
    db: &twilight_core::twilight_db::TwilightDb,
    kind_str: &str,
    query: &str,
    library_only: bool,
) -> Vec<CurationExplorationItem> {
    let kind_opt = (kind_str != "all").then(|| ExplorationKind::parse(kind_str));
    ExplorationService::new(db.clone())
        .query_entities(kind_opt, query, library_only, 0, 50)
        .map(|page| page.items.into_iter().map(map_exploration_item).collect())
        .unwrap_or_default()
}

fn load_exploration_detail(
    db: &twilight_core::twilight_db::TwilightDb,
    entity_id: &str,
    direction: &str,
    role_filter: &str,
) -> Option<CurationExplorationDetail> {
    let svc = ExplorationService::new(db.clone());
    let detail = svc.get_detail(entity_id).ok()?;
    let item = detail.item?;
    let resolved_id = item.entity.id.clone();
    let role_opt = (role_filter != "all" && !role_filter.is_empty()).then_some(role_filter);
    let rels_raw = svc
        .list_relations(&resolved_id, direction, None, role_opt, 0, 100)
        .map(|p| p.items)
        .unwrap_or(detail.relations);
    let relations = rels_raw
        .into_iter()
        .enumerate()
        .map(|(idx, rel)| {
            let is_outgoing = rel.source_id == resolved_id;
            let peer_id = if is_outgoing {
                rel.target_id.clone()
            } else {
                rel.source_id.clone()
            };
            let target_kind = if peer_id.starts_with("artist:") {
                "artist"
            } else if peer_id.starts_with("recording:") {
                "recording"
            } else if peer_id.starts_with("release:") {
                "release"
            } else if peer_id.starts_with("work:") {
                "work"
            } else if peer_id.starts_with("performance:") {
                "performance"
            } else {
                "artist"
            };
            CurationExplorationRelation {
                id: format!("rel-{idx}-{}", peer_id),
                relation_kind: rel.kind.as_str().to_string(),
                direction: if is_outgoing {
                    "outgoing".into()
                } else {
                    "incoming".into()
                },
                role: rel.role.clone(),
                raw_role: rel.role,
                target_id: peer_id,
                target_kind: target_kind.to_string(),
                target_title: rel.target_title,
                target_subtitle: rel.target_subtitle,
                attributes: Vec::new(),
                provider: "local".into(),
            }
        })
        .collect();
    let participation = svc
        .list_participation(&resolved_id, 0, 50)
        .map(|p| p.items.into_iter().map(map_exploration_item).collect())
        .unwrap_or_default();
    Some(CurationExplorationDetail {
        id: resolved_id,
        kind: item.entity.kind.as_str().to_string(),
        title: item.entity.title,
        subtitle: item.entity.subtitle,
        references: item
            .references
            .into_iter()
            .map(|r| (r.provider, r.value))
            .collect(),
        relations,
        participation,
        truncated: false,
    })
}

fn read_track_comment(db: &twilight_core::twilight_db::TwilightDb, track_id: &str) -> String {
    db.read(|conn| {
        let mut stmt =
            conn.prepare_cached("SELECT extra_tags_json FROM track_ext WHERE track_id = ?1")?;
        let raw: Option<String> = stmt.query_row([track_id], |r| r.get(0)).ok().flatten();
        Ok(raw)
    })
    .ok()
    .flatten()
    .and_then(|json_str| serde_json::from_str::<serde_json::Value>(&json_str).ok())
    .and_then(|val| {
        val.get("comment")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
    })
    .unwrap_or_default()
}

fn save_track_comment(
    db: &twilight_core::twilight_db::TwilightDb,
    track_id: &str,
    comment: &str,
) -> anyhow::Result<()> {
    let existing: Option<String> = db.read(|conn| {
        let mut stmt =
            conn.prepare_cached("SELECT extra_tags_json FROM track_ext WHERE track_id = ?1")?;
        Ok(stmt.query_row([track_id], |r| r.get(0)).ok().flatten())
    })?;
    let mut obj = existing
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let trimmed = comment.trim();
    if trimmed.is_empty() {
        obj.remove("comment");
    } else {
        obj.insert("comment".into(), serde_json::Value::String(trimmed.into()));
    }
    let serialized = if obj.is_empty() {
        None
    } else {
        Some(serde_json::Value::Object(obj).to_string())
    };
    db.write(|tx| {
        tx.execute(
            "INSERT INTO track_ext(track_id, extra_tags_json) VALUES (?1, ?2)
             ON CONFLICT(track_id) DO UPDATE SET extra_tags_json = excluded.extra_tags_json",
            (track_id, serialized.as_deref()),
        )?;
        Ok(())
    })?;
    Ok(())
}

fn apply_scan_snapshot_to_import_dialog(
    snap: &ScanJobSnapshot,
    total_library_tracks: usize,
    model: &mut ImportDialogModel,
) {
    model.scanning = snap.state.is_active();
    model.scan_phase=format!("{:?}",snap.progress.phase).to_ascii_lowercase();
    model.has_job=snap.job_id!=0; model.can_continue=!snap.roots.is_empty() && matches!(snap.state,ScanJobState::Paused|ScanJobState::PauseRequested|ScanJobState::Failed|ScanJobState::Interrupted|ScanJobState::Cancelled);
    model.scan_state = match snap.state {
        ScanJobState::Idle => "idle",
        ScanJobState::Running => "running",
        ScanJobState::PauseRequested | ScanJobState::Paused => "paused",
        ScanJobState::Cancelling | ScanJobState::Interrupting => "cancelling",
        ScanJobState::Interrupted | ScanJobState::Cancelled => "cancelled",
        ScanJobState::Completed => "completed",
        ScanJobState::Failed => "failed",
    }
    .to_string();
    model.checked_files = snap.progress.checked_files;
    model.parsed_files = snap.progress.parsed_files;
    model.indexed_tracks = total_library_tracks;
    model.failed_files = snap.progress.failed_files;
    model.current_path = snap.progress.current_path.clone();
    model.error = snap.error.clone();
    model.progress_percent = if snap.state == ScanJobState::Completed {
        100
    } else if snap.progress.total_files > 0 {
        ((snap.progress.checked_files.saturating_mul(100)) / snap.progress.total_files).min(100)
            as u8
    } else {
        0
    };
}

fn load_exclusion_items(
    db: &twilight_core::twilight_db::TwilightDb,
) -> Vec<ImportExclusionItem> {
    list_exclusions(db)
        .unwrap_or_default()
        .into_iter()
        .map(|rec| ImportExclusionItem {
            label: folder_basename(&rec.path),
            path: rec.path,
            reason: rec.reason,
            created_at: rec.created_at,
        })
        .collect()
}

pub(super) fn project_folders(runtime: &TwilightRuntime, model: &mut LocalPagesViewModel) -> anyhow::Result<()> {
    model.curation.folders = read_folders(runtime, &model.search_query)?;
    Ok(())
}

pub(super) fn read_folders(runtime: &TwilightRuntime, search: &str) -> anyhow::Result<Vec<CurationFolderItem>> {
    let covers = CoverResolver::new(runtime);
    let settings = runtime.app().settings().snapshot();
    let folders = twilight_core::twilight_db::folder_browse::summaries(runtime.app().db(), &settings.library_folders, search)?;
    Ok(folders
        .into_iter()
        .map(|summary| {
            let name = {
                let base = folder_basename(&summary.key);
                if base.is_empty() { summary.name } else { base }
            };
            let duration_ms =
                if summary.total_duration.is_finite() && summary.total_duration > 0.0 {
                    (summary.total_duration * 1000.0).round() as u64
                } else {
                    0
                };
            CurationFolderItem {
                path: summary.key,
                name,
                track_count: summary.track_count.max(0) as usize,
                duration_ms,
                cover_url: covers.resolve(summary.cover_ref.as_deref()),
            }
        })
        .collect())
}

/// Projects M1b curation summaries into `LocalPagesViewModel` during `library_projection::populate_library`.
pub(crate) fn populate_curation(
    runtime: &TwilightRuntime,
    model: &mut LocalPagesViewModel,
) -> anyhow::Result<()> {
    project_folders(runtime, model)?;
    populate_curation_summaries(runtime, model);
    let db = runtime.app().db();
    // 6. Personal Ratings & Personal Preferences browse lists
    let rated_kind = model.curation.effective_rated_kind_filter().to_string();
    let rated_sort = model.curation.effective_rated_sort().to_string();
    model.curation.rated_items = load_rated_items(
        runtime,
        model.curation.rated_min_steps,
        &rated_kind,
        &rated_sort,
    );

    let pref_state = model
        .curation
        .effective_preference_state_filter()
        .to_string();
    let pref_kind = model
        .curation
        .effective_preference_kind_filter()
        .to_string();
    model.curation.preference_items = load_preference_items(runtime, &pref_state, &pref_kind);

    // 7. Exploration results
    let exp_kind = model.curation.effective_exploration_kind().to_string();
    let exp_query = model.curation.exploration_query.clone();
    let exp_lib_only = model.curation.exploration_library_only;
    model.curation.exploration_results =
        load_exploration_results(db, &exp_kind, &exp_query, exp_lib_only);

    // 8. Inline MusicVersions summary
    let ver_scope = model.curation.effective_versions_scope().to_string();
    model.curation.versions_groups = load_versions_groups(db, &ver_scope);

    Ok(())
}

pub(super) fn populate_curation_summaries(runtime: &TwilightRuntime, model: &mut LocalPagesViewModel) {
    let db = runtime.app().db();
    // 2. A-Z + '#' index letter counts
    let letter_map = twilight_core::library_view::index_letter_counts(db).unwrap_or_default();
    let mut letter_counts = Vec::with_capacity(27);
    for ch in 'A'..='Z' {
        letter_counts.push((ch, letter_map.get(&ch).copied().unwrap_or(0)));
    }
    letter_counts.push(('#', letter_map.get(&'#').copied().unwrap_or(0)));
    model.curation.letter_counts = letter_counts;

    // 3. Personal Tags
    let all_tags = TagsService::new(db.clone())
        .list_all_tags()
        .unwrap_or_default();
    model.tags = all_tags
        .iter()
        .map(|t| (t.name.clone(), t.member_count))
        .collect();
    model.curation.tags = all_tags
        .into_iter()
        .map(|t| CurationTagItem {
            id: t.id,
            name: t.name,
            color: t.color,
            member_count: t.member_count,
            name_revision: t.name_revision,
            members_revision: t.members_revision,
        })
        .collect();
    model.curation.tags_count = model.curation.tags.len();

    // 4. Saved Focus Presets
    model.curation.focus_presets = FocusService::new(db.clone())
        .saved_list()
        .unwrap_or_default()
        .into_iter()
        .map(|p| CurationFocusPresetItem {
            id: p.id,
            name: p.name,
            description: p.description,
            ast_json: p.ast_json,
            is_pinned: p.is_pinned,
            name_revision: p.name_revision,
            query_revision: p.query_revision,
        })
        .collect();

    // 5. Genre Workspace Hierarchy + Unmapped (keep genres_count aligned with model.genres.len())
    let (genre_nodes, genre_unmapped) = load_genre_workspace_data(db, &model.genres);
    model.curation.genre_nodes = genre_nodes;
    model.curation.genre_unmapped = genre_unmapped;
    model.curation.genres_count = model.genres.len();
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum SectionRead {
    Ratings(Option<u8>, String, String),
    Preferences(String, String),
    Exploration(String, String, bool),
    Versions(String),
}

impl SectionRead {
    pub(super) fn active(model: &LocalPagesViewModel) -> Option<Self> {
        if model.route != LocalPageRoute::SongList {
            return None;
        }
        let curation = &model.curation;
        Some(match model.detail_section {
            LibraryDetailSection::PersonalRatings => Self::Ratings(
                curation.rated_min_steps,
                curation.effective_rated_kind_filter().to_owned(),
                curation.effective_rated_sort().to_owned(),
            ),
            LibraryDetailSection::PersonalPreferences => Self::Preferences(
                curation.effective_preference_state_filter().to_owned(),
                curation.effective_preference_kind_filter().to_owned(),
            ),
            LibraryDetailSection::MusicExploration => Self::Exploration(
                curation.effective_exploration_kind().to_owned(),
                curation.exploration_query.clone(),
                curation.exploration_library_only,
            ),
            LibraryDetailSection::MusicVersions => {
                Self::Versions(curation.effective_versions_scope().to_owned())
            }
            _ => return None,
        })
    }

    pub(super) fn populate(&self, rt: &TwilightRuntime, data: &mut LocalPagesViewModel) {
        let db = rt.app().db();
        match self {
            Self::Ratings(min_steps, kind, sort) => {
                data.curation.rated_items = load_rated_items(rt, *min_steps, kind, sort);
            }
            Self::Preferences(state, kind) => {
                data.curation.preference_items = load_preference_items(rt, state, kind);
            }
            Self::Exploration(kind, search, library_only) => {
                data.curation.exploration_results = load_exploration_results(db, kind, search, *library_only);
            }
            Self::Versions(scope) => data.curation.versions_groups = load_versions_groups(db, scope),
        }
    }

    pub(super) fn install(self, data: &mut LocalPagesViewModel, model: &mut LocalPagesViewModel) {
        if Self::active(model).as_ref() != Some(&self) {
            return;
        }
        match self {
            Self::Ratings(..) => model.curation.rated_items = std::mem::take(&mut data.curation.rated_items),
            Self::Preferences(..) => model.curation.preference_items = std::mem::take(&mut data.curation.preference_items),
            Self::Exploration(..) => model.curation.exploration_results = std::mem::take(&mut data.curation.exploration_results),
            Self::Versions(..) => model.curation.versions_groups = std::mem::take(&mut data.curation.versions_groups),
        }
    }
}

#[path="import_flow.rs"] mod import_flow;

fn picker_source_key(db: &twilight_core::twilight_db::TwilightDb, source: &TrackInfoSourceItem) -> Option<String> {
    crate::app_controller::versions_controller::canonical_track_source_key(db, &source.track_id)
        .or_else(|| serde_json::from_str::<Vec<serde_json::Value>>(&source.source_id).ok()
            .filter(|key| key.len() >= 2 && key[..2].iter().all(|part| part.as_str().is_some_and(|v| !v.is_empty())))
            .map(|_| source.source_id.clone()))
}

impl TwilightDesktopApp {
    fn show_track_sources(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = &self.runtime else { return };
        let db = runtime.app().db();
        let keys: Vec<_> = self.dialogs_host.read(cx).model.track_info.sources.iter().map(|row| picker_source_key(db,row)).collect();
        let choices = version_store::displayed_track_preferences(db, &keys.iter().flatten().cloned().collect::<Vec<_>>());
        self.dialogs_host.update(cx, |host, cx| {
            let info = &mut host.model.track_info;
            info.show_sources = true;
            if let Ok(choices) = choices {
                for (row,key) in info.sources.iter_mut().zip(keys) {
                    if let Some(preferred) = key.as_ref().and_then(|k| choices.get(k)) {
                        row.is_preferred = *preferred;
                    }
                }
            }
            cx.notify();
        });
    }
    pub(super) fn tick_curation_domain(&mut self) {
        let Some(rt) = &self.runtime else {
            return;
        };
        if self
            .local_domain
            .curation
            .last_scan_poll
            .is_some_and(|t| t.elapsed() < Duration::from_millis(200))
        {
            return;
        }
        self.local_domain.curation.last_scan_poll = Some(Instant::now());
        let snap = rt.app().scan_service().snapshot();
        if self.local_domain.curation.last_scan_snapshot.as_ref() != Some(&snap) {
            self.local_domain.curation.last_scan_snapshot = Some(snap.clone());
            push_event(
                &self.event_queue,
                AppEvent::LocalDomainEvent(Event::Curation(CurationEvent::ScanSnapshotUpdated(
                    snap,
                ))),
            );
        }
    }

    pub(crate) fn load_track_info_dialog(
        &mut self,
        track_id: &str,
        active_tab: u8,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(rt) = self.runtime.clone() else {
            return false;
        };
        let db = rt.app().db();
        let Ok(Some(track)) = get_track_by_id(db, track_id) else {
            return false;
        };
        let comment = read_track_comment(db, &track.id);
        let editor = TrackTagEditorModel {
            track_id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            album_artist: track.album_artist.clone(),
            year: track.year.map(|y| y.to_string()).unwrap_or_default(),
            track_number: track
                .track_number
                .map(|n| n.to_string())
                .unwrap_or_default(),
            genre: track.genre.clone(),
            comment,
            codec_summary: track.codec.to_ascii_uppercase(),
            sample_rate_hz: track.sample_rate.unwrap_or(0).max(0) as u32,
            bit_depth: track.bits_per_sample.unwrap_or(0).max(0) as u16,
        };

        let file_size_bytes = if !track.portable_path.trim().is_empty() {
            std::fs::metadata(&track.portable_path)
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            0
        };
        let duration_ms = if track.duration.is_finite() && track.duration > 0.0 {
            (track.duration * 1000.0).round() as u64
        } else {
            0
        };
        let covers = CoverResolver::new(&rt);
        let cover_url = covers.resolve(track.cover_ref.as_deref());

        let exp = ExplorationService::new(db.clone());
        let sources: Vec<TrackInfoSourceItem> = exp
            .list_track_sources(&track.id)
            .unwrap_or_default()
            .iter()
            .map(TrackInfoSourceItem::from)
            .collect();
        let credits: Vec<TrackInfoCreditItem> = exp
            .list_track_credits(&track.id)
            .unwrap_or_default()
            .iter()
            .map(TrackInfoCreditItem::from)
            .collect();

        let recording=twilight_core::recording_editor::RecordingEditor::open(db,&track.source,&track.id);
        let rating_steps=recording.saved();
        let preference_state = PreferencesService::new(db.clone())
            .get_track_preference(&track.id)
            .unwrap_or(PreferenceState::None)
            .as_str()
            .to_string();

        let tags_svc = TagsService::new(db.clone());
        let all_tags = tags_svc.list_all_tags().unwrap_or_default();
        let assigned_ids: HashSet<String> = tags_svc
            .list_tags_for_track(&track.id)
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.id)
            .collect();
        let available_tags: Vec<TrackInfoTagItem> = all_tags
            .into_iter()
            .map(|t| {
                let assigned = assigned_ids.contains(&t.id);
                TrackInfoTagItem {
                    id: t.id,
                    name: t.name,
                    color: t.color,
                    assigned,
                    member_count: t.member_count,
                }
            })
            .collect();

        let version_count = sources.len().max(1);
        let identity_summary = if !track.recording_key.trim().is_empty() {
            format!(
                "录音标识：{} · 来源：{}",
                track.recording_key.trim(),
                track.source
            )
        } else {
            format!("曲目来源：{}", track.source)
        };

        let info = TrackInfoDialogModel {
            version_source_key: crate::app_controller::versions_controller::canonical_track_source_key(db,&track.id),
            metadata: Default::default(),
            active_tab: active_tab.min(2),
            editing_tags:false,
            show_sources:false,
            managing_tags:false,
            personal_tags:None,
            personal_preference:None,
            original_tag_editor:None,
            saving: false,
            status_notice: None,
            error: String::new(),
            disc_number: track.disc_number.map(|n| n.to_string()).unwrap_or_default(),
            file_path: track.portable_path.clone(),
            file_size_bytes,
            duration_ms,
            bitrate_kbps: track.bitrate.unwrap_or(0).max(0) as u32,
            cover_url,
            sources,
            rating_steps,
            recording,
            rating_scope_note: String::new(),
            rating_conflict: None,
            preference_state,
            preference_scope_note: String::new(),
            available_tags,
            new_tag_name: String::new(),
            new_tag_color: None,
            tag_filter: String::new(),
            credits,
            credits_truncated: false,
            new_credit_role: String::new(),
            new_credit_person: String::new(),
            new_credit_attrs: String::new(),
            identity_summary,
            recording_key: track.recording_key,
            version_count,
            pending_commands: VecDeque::new(),
        };

        self.local_domain.curation.suppressed_track_info_confirms = 0;
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.track_editor = editor;
            dh.model.track_info = info;
            dh.model.active_dialog = Some(DialogKind::TrackInfo);
            cx.notify();
        });
        self.sync_recording_personal(cx);
        self.open_track_metadata(cx);
        true
    }

    pub(super) fn try_handle_curation_context_command(
        &mut self,
        command: &str,
        context: &crate::library_context::TrackContext,
        cx: &mut Context<Self>,
    ) -> bool {
        match command {
            "remove-from-library" | "move-to-trash" => {
                let mode=if command=="move-to-trash"{super::super::library_removal::Mode::Trash}else{super::super::library_removal::Mode::Library};
                self.start_library_removal(mode, &context.tracks, cx);
                true
            }
            "artist:" | "album-empty" => true,
            "track-info" | "source-picker" => {
                let opened=self.load_track_info_dialog(&context.clicked.id, 0, cx);
                if opened && command=="source-picker" {
                    self.show_track_sources(cx);
                }
                opened
            }
            "genre-evidence"=>{let id=context.clicked.id.clone();self.navigate_to_page("genres",cx);self.handle_curation_action(CurationAction::GenreInspectTarget{target_kind:"source".into(),target_id:id},cx);self.reload_genres_state(cx);true},
            "versions" => {
                self.open_track_versions(&context.clicked.id, &context.clicked.title, cx);
                true
            }
            "tags:manage" => {
                self.reload_tags_state(cx);
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::MusicTags;
                    cx.notify();
                });
                true
            }
            _ => false,
        }
    }

    pub(super) fn apply_curation_library_filter(
        &mut self,
        query: &mut LibraryQuery,
        cx: &mut Context<Self>,
    ) {
        let model = &self.local_pages.read(cx).model;
        if model.route != LocalPageRoute::SongList
            || model.detail_section == LibraryDetailSection::PlaylistDetail
        {
            return;
        }
        if let Some(ref folder) = model.curation.active_folder {
            query.dir_path = Some(folder.clone());
            query.folder_roots = self.runtime.as_ref().map(|rt| rt.app().settings().snapshot().library_folders);
        }
        if let Some(letter) = model.curation.active_letter {
            query.letter = Some(letter);
        }
    }

    pub(super) fn try_refresh_curation_view(&mut self, cx: &mut Context<Self>) -> bool {
        if self.local_pages.read(cx).model.curation.original_focus_query.is_some() && self.local_pages.read(cx).model.detail_section==LibraryDetailSection::MusicFocus{return true;}
        let Some(runtime) = self.runtime.clone() else {
            return false;
        };
        let (
            route,
            detail_section,
            focus_active,
            focus_combinator,
            focus_rules,
            focus_sort,
            focus_sort_desc,
            focus_random_seed,
            active_tag_filter_id,
            active_folder,
            active_letter,
            search_query,
            sort_label,
            facets_empty,
        ) = {
            let m = &self.local_pages.read(cx).model;
            (
                m.route,
                m.detail_section,
                m.curation.focus_active,
                m.curation.effective_focus_combinator().to_string(),
                m.curation.focus_rules.clone(),
                m.curation.effective_focus_sort().to_string(),
                m.curation.focus_sort_desc,
                m.curation.focus_random_seed.clone(),
                m.curation.active_tag_filter_id.clone(),
                m.curation.active_folder.clone(),
                m.curation.active_letter,
                m.search_query.clone(),
                m.sort_label.clone(),
                m.curation.focus_facets_genres.is_empty()
                    && m.curation.focus_facets_tags.is_empty()
                    && m.curation.focus_facets_providers.is_empty()
                    && m.curation.focus_facets_years.is_empty(),
            )
        };

        if route != LocalPageRoute::SongList
            || detail_section == LibraryDetailSection::PlaylistDetail
        {
            self.local_domain.curation.custom_view_active = false;
            self.local_domain.curation.custom_filtered_tracks.clear();
            return false;
        }

        let db = runtime.app().db();
        let focus_ast = if focus_active {
            self.local_pages.read(cx).model.curation.legacy_focus_ast.as_ref()
                .filter(|_|!self.local_pages.read(cx).model.curation.legacy_focus_editable)
                .and_then(|v|serde_json::from_value::<FocusNode>(v.clone()).ok())
                .or_else(||build_focus_ast(&focus_combinator, &focus_rules))
        } else {
            None
        };
        let focus_filtering = focus_active && focus_ast.is_some();

        if !focus_filtering && active_tag_filter_id.is_none() {
            self.local_domain.curation.custom_view_active = false;
            self.local_domain.curation.custom_filtered_tracks.clear();
            if detail_section == LibraryDetailSection::MusicFocus && facets_empty {
                self.recompute_focus_facets_only(&runtime, cx);
            }
            return false;
        }

        let mut candidate_ids: Option<Vec<String>> = None;

        if focus_filtering {
            let fq = FocusQuery {
                entity_kind: FocusEntityKind::Recording,
                scope: FocusScope::Library,
                root: focus_ast,
                sort: parse_focus_sort_field(&focus_sort),
                sort_desc: focus_sort_desc,
                random_seed: (!focus_random_seed.trim().is_empty())
                    .then(|| focus_random_seed.clone()),
                offset: 0,
                limit: 50_000,
            };
            let focus_svc = FocusService::new(db.clone());
            let matched = focus_svc.matching_track_ids(&fq).unwrap_or_default();
            let facets = focus_svc.facets(&fq).unwrap_or_default();
            let focus_total = matched.len();
            self.local_pages.update(cx, |lp, _| {
                lp.model.curation.focus_total = focus_total;
                lp.model.curation.focus_facets_genres = facets
                    .genres
                    .into_iter()
                    .map(|b| (b.key, b.label, b.count))
                    .collect();
                lp.model.curation.focus_facets_tags = facets
                    .tags
                    .into_iter()
                    .map(|b| (b.key, b.label, b.count))
                    .collect();
                lp.model.curation.focus_facets_providers = facets
                    .providers
                    .into_iter()
                    .map(|b| (b.key, b.label, b.count))
                    .collect();
                lp.model.curation.focus_facets_years = facets
                    .years
                    .into_iter()
                    .map(|b| (b.key, b.label, b.count))
                    .collect();
            });
            candidate_ids = Some(matched);
        }

        if let Some(ref tag_id) = active_tag_filter_id {
            let tag_ids = TagsService::new(db.clone())
                .list_track_ids_for_tag(tag_id)
                .unwrap_or_default();
            candidate_ids = Some(match candidate_ids {
                Some(prev) => {
                    let allowed: HashSet<String> = tag_ids.into_iter().collect();
                    prev.into_iter()
                        .filter(|id| allowed.contains(id))
                        .collect()
                }
                None => tag_ids,
            });
        }

        let ordered_ids = candidate_ids.unwrap_or_default();
        let mut records: Vec<TrackRecord> = Vec::with_capacity(ordered_ids.len());
        for id in &ordered_ids {
            if let Ok(Some(rec)) = get_track_by_id(db, id) {
                records.push(rec);
            }
        }

        // Apply active folder, initial letter, and search query filters cleanly.
        if let Some(ref folder) = active_folder {
            let scope = LibraryQuery { dir_path: Some(folder.clone()),
                folder_roots: Some(runtime.app().settings().snapshot().library_folders), ..Default::default() };
            match twilight_core::twilight_db::library::query_window_snapshot(db,&scope) {
                Ok(view) => { let ids: HashSet<_> = view.rowids.iter().copied().collect(); records.retain(|t|ids.contains(&t.rowid_seq)); }
                Err(err) => { self.report_error(format!("读取文件夹失败：{err}"),cx); return true; }
            }
        }
        if let Some(letter) = active_letter {
            let wanted = if letter.is_ascii_alphabetic() {
                letter.to_ascii_uppercase().to_string()
            } else {
                "#".to_string()
            };
            records.retain(|t| t.index_letter.eq_ignore_ascii_case(&wanted));
        }
        let q = search_query.trim().to_lowercase();
        if !q.is_empty() {
            records.retain(|t| {
                t.title.to_lowercase().contains(&q)
                    || t.artist.to_lowercase().contains(&q)
                    || t.album.to_lowercase().contains(&q)
                    || t.genre.to_lowercase().contains(&q)
                    || t.file_name.to_lowercase().contains(&q)
            });
        }

        // Apply SongList sort order when Focus custom sort is not explicitly overriding.
        if !focus_filtering {
            match sort_label.as_str() {
                "名称 Z-A" => records.sort_by(|a, b| b.title.cmp(&a.title)),
                "艺术家" => records.sort_by(|a, b| {
                    a.artist
                        .cmp(&b.artist)
                        .then_with(|| a.album.cmp(&b.album))
                        .then_with(|| a.title.cmp(&b.title))
                }),
                "时长" => records.sort_by(|a, b| {
                    b.duration
                        .partial_cmp(&a.duration)
                        .unwrap_or(std::cmp::Ordering::Equal)
                }),
                _ => records.sort_by(|a, b| a.title.cmp(&b.title)),
            }
        }

        let covers = CoverResolver::new(&runtime);
        let items: Vec<LibraryTrackItem> = records.iter().map(|r| covers.track(r)).collect();
        let total = items.len();
        let items_arc = Arc::new(items.clone());

        self.library_view = None;
        self.playlist_view = None;
        self.local_domain.curation.custom_filtered_tracks = records;
        self.local_domain.curation.custom_view_active = true;

        let source = LibraryRowsSource { sample: None, read_render: None,
            total,
            read: Arc::new(move |range| {
                let end = range.end.min(items_arc.len());
                if range.start >= end {
                    return Ok(Vec::new());
                }
                Ok((range.start..end)
                    .map(|idx| (idx, items_arc[idx].clone()))
                    .collect())
            }),
        };

        self.local_pages.update(cx, |page, cx| {
            page.model.tracks = items;
            if focus_filtering {
                page.model.curation.focus_total = total;
            }
            page.model.content_revision = page.model.content_revision.saturating_add(1);
            page.set_library_rows(source);
            cx.notify();
        });
        true
    }

    fn recompute_focus_facets_only(&mut self, runtime: &TwilightRuntime, cx: &mut Context<Self>) {
        let fq = FocusQuery {
            entity_kind: FocusEntityKind::Recording,
            scope: FocusScope::Library,
            root: None,
            ..Default::default()
        };
        let svc = FocusService::new(runtime.app().db().clone());
        let total = svc.matching_track_ids(&fq).map(|v| v.len()).unwrap_or(0);
        let facets = svc.facets(&fq).unwrap_or_default();
        self.local_pages.update(cx, |lp, cx| {
            lp.model.curation.focus_total = total;
            lp.model.curation.focus_facets_genres = facets
                .genres
                .into_iter()
                .map(|b| (b.key, b.label, b.count))
                .collect();
            lp.model.curation.focus_facets_tags = facets
                .tags
                .into_iter()
                .map(|b| (b.key, b.label, b.count))
                .collect();
            lp.model.curation.focus_facets_providers = facets
                .providers
                .into_iter()
                .map(|b| (b.key, b.label, b.count))
                .collect();
            lp.model.curation.focus_facets_years = facets
                .years
                .into_iter()
                .map(|b| (b.key, b.label, b.count))
                .collect();
            cx.notify();
        });
    }

    fn execute_import_command(&mut self, cmd: ImportDialogCommand, cx: &mut Context<Self>) {
        match cmd {
            ImportDialogCommand::PickFolder => self.pick_import_folder(cx),
            ImportDialogCommand::RemoveFolder(path) => self.remove_import_folder(&path,cx),
            ImportDialogCommand::PauseScan => {
                if let Some(rt) = self.runtime.clone() {
                    let snap = rt.app().scan_service().snapshot();
                    let res = rt.app().scan_service().pause(snap.job_id);
                    let updated = rt.app().scan_service().snapshot();
                    let total = self.local_pages.read(cx).model.total_library_tracks;
                    self.dialogs_host.update(cx, |dh, cx| {
                        apply_scan_snapshot_to_import_dialog(
                            &updated,
                            total,
                            &mut dh.model.import_dialog,
                        );
                        if let Err(err) = res {
                            dh.model.import_dialog.error = Some(err.to_string());
                        }
                        cx.notify();
                    });
                }
            }
            ImportDialogCommand::ResumeScan => {
                if let Some(rt) = self.runtime.clone() {
                    let snap = rt.app().scan_service().snapshot();
                    let res = rt.app().scan_service().resume_import(snap.job_id);
                    let updated = rt.app().scan_service().snapshot();
                    let total = self.local_pages.read(cx).model.total_library_tracks;
                    self.dialogs_host.update(cx, |dh, cx| {
                        apply_scan_snapshot_to_import_dialog(
                            &updated,
                            total,
                            &mut dh.model.import_dialog,
                        );
                        if let Err(err) = res {
                            dh.model.import_dialog.error = Some(err.to_string());
                        }
                        cx.notify();
                    });
                }
            }
            ImportDialogCommand::CancelScan => {
                if let Some(rt) = self.runtime.clone() {
                    let snap = rt.app().scan_service().snapshot();
                    let res = rt.app().scan_service().cancel(snap.job_id);
                    let updated = rt.app().scan_service().snapshot();
                    let total = self.local_pages.read(cx).model.total_library_tracks;
                    self.dialogs_host.update(cx, |dh, cx| {
                        apply_scan_snapshot_to_import_dialog(
                            &updated,
                            total,
                            &mut dh.model.import_dialog,
                        );
                        if let Err(err) = res {
                            dh.model.import_dialog.error = Some(err.to_string());
                        }
                        cx.notify();
                    });
                }
            }
            ImportDialogCommand::ToggleAutoEnrich(enabled) => {
                self.dialogs_host.update(cx,|h,cx|{let m=&mut h.model.import_dialog;
                    if !m.metadata_pending && !m.metadata_refreshing && !m.available_sources.is_empty() && !m.scanning && !m.choosing_folder {m.auto_enrich=enabled;cx.notify();}
                });
            }
            ImportDialogCommand::RefreshExclusions => {
                if let Some(rt) = self.runtime.clone() {
                    let items = load_exclusion_items(rt.app().db());
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.import_dialog.exclusion_count = items.len();
                        dh.model.import_dialog.exclusions = items;
                        cx.notify();
                    });
                }
            }
            ImportDialogCommand::RestoreExclusion(path) => {
                if let Some(rt) = self.runtime.clone() {
                    let res = restore_exclusion(rt.app().db(), Some(rt.app().watcher()), &path);
                    let items = load_exclusion_items(rt.app().db());
                    if let Some(parent) = Path::new(&path).parent()
                        && parent.is_dir()
                    {
                        let _ = rt
                            .app()
                            .scan_service()
                            .scan_roots(vec![parent.to_path_buf()], ScanMode::Incremental);
                    }
                    let snap = rt.app().scan_service().snapshot();
                    let total = self.local_pages.read(cx).model.total_library_tracks;
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.import_dialog.exclusion_count = items.len();
                        dh.model.import_dialog.exclusions = items;
                        apply_scan_snapshot_to_import_dialog(
                            &snap,
                            total,
                            &mut dh.model.import_dialog,
                        );
                        dh.model.import_dialog.status_notice = match res {
                            Ok(_) => Some(format!("已恢复排除项并重新扫描：{}", folder_basename(&path))),
                            Err(e) => Some(format!("恢复排除项失败：{e}")),
                        };
                        cx.notify();
                    });
                    self.refresh_library(cx);
                }
            }
            ImportDialogCommand::RestoreAllExclusions => {
                if let Some(rt) = self.runtime.clone() {
                    let res = clear_all_exclusions(rt.app().db(), Some(rt.app().watcher()));
                    let items = load_exclusion_items(rt.app().db());
                    let _ = rt
                        .app()
                        .scan_service()
                        .scan_configured(ScanMode::Incremental);
                    let snap = rt.app().scan_service().snapshot();
                    let total = self.local_pages.read(cx).model.total_library_tracks;
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.import_dialog.exclusion_count = items.len();
                        dh.model.import_dialog.exclusions = items;
                        apply_scan_snapshot_to_import_dialog(
                            &snap,
                            total,
                            &mut dh.model.import_dialog,
                        );
                        dh.model.import_dialog.status_notice = match res {
                            Ok(n) => Some(format!("已恢复全部 {n} 个排除项并启动增量扫描")),
                            Err(e) => Some(format!("恢复排除项失败：{e}")),
                        };
                        cx.notify();
                    });
                    self.refresh_library(cx);
                }
            }
            ImportDialogCommand::ClearExclusions => {
                if let Some(rt) = self.runtime.clone() {
                    let res = clear_all_exclusions(rt.app().db(), Some(rt.app().watcher()));
                    let items = load_exclusion_items(rt.app().db());
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.import_dialog.exclusion_count = items.len();
                        dh.model.import_dialog.exclusions = items;
                        dh.model.import_dialog.status_notice = match res {
                            Ok(n) => Some(format!("已清除 {n} 条排除记录")),
                            Err(e) => Some(format!("清除排除记录失败：{e}")),
                        };
                        cx.notify();
                    });
                }
            }
        }
    }

    fn execute_track_info_command(&mut self, cmd: TrackInfoCommand, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let db = rt.app().db();
        let (tid, title, file_path) = {
            let dm = &self.dialogs_host.read(cx).model;
            (
                dm.track_editor.track_id.clone(),
                dm.track_editor.title.clone(),
                dm.track_info.file_path.clone(),
            )
        };

        match cmd {
            TrackInfoCommand::SetRating(steps) => {
                let dh=&self.dialogs_host.read(cx).model.track_info.recording.selection;
                self.handle_curation_dialog_action(CurationDialogAction::Recording{
                    provider:dh.provider.clone(),track:dh.track.clone(),entity:dh.detail.as_ref().map(|d|d.entity_id.clone()),
                    edit:twilight_core::recording_editor::RecordingEdit::Set(steps)},cx);
            }
            TrackInfoCommand::SetPreference(state) => {
                let pref = PreferenceState::parse(&state);
                let res = PreferencesService::new(db.clone()).set_track_preference(
                    &tid,
                    pref,
                    now_epoch_ms(),
                );
                match res {
                    Ok(val) => {
                        let label = match val.state {
                            PreferenceState::Favorite => "已标记为喜欢",
                            PreferenceState::Ban => "已标记为禁播",
                            PreferenceState::None => "已清除偏好标记",
                        };
                        self.dialogs_host.update(cx, |dh, cx| {
                            dh.model.track_info.preference_state = val.state.as_str().to_string();
                            dh.model.track_info.error.clear();
                            dh.model.track_info.status_notice = Some(label.into());
                            cx.notify();
                        });
                        self.refresh_library_preserving_selection(cx);
                    }
                    Err(e) => {
                        self.dialogs_host.update(cx, |dh, cx| {
                            dh.model.track_info.error = format!("更新偏好失败：{e}");
                            cx.notify();
                        });
                    }
                }
            }
            TrackInfoCommand::ToggleTag { tag_id, present } => {
                let tags_svc = TagsService::new(db.clone());
                let res = tags_svc.assign_tracks(&tag_id, std::slice::from_ref(&tid), present);
                let all_tags = tags_svc.list_all_tags().unwrap_or_default();
                let assigned: HashSet<String> = tags_svc
                    .list_tags_for_track(&tid)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|t| t.id)
                    .collect();
                let available_tags: Vec<TrackInfoTagItem> = all_tags
                    .into_iter()
                    .map(|t| {
                        let is_assigned = assigned.contains(&t.id);
                        TrackInfoTagItem {
                            id: t.id,
                            name: t.name,
                            color: t.color,
                            assigned: is_assigned,
                            member_count: t.member_count,
                        }
                    })
                    .collect();
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.track_info.available_tags = available_tags;
                    match res {
                        Ok(_) => {
                            dh.model.track_info.error.clear();
                            dh.model.track_info.status_notice = Some(if present {
                                "已添加个人标签".into()
                            } else {
                                "已移除个人标签".into()
                            });
                        }
                        Err(e) => dh.model.track_info.error = format!("更新标签失败：{e}"),
                    }
                    cx.notify();
                });
                self.reload_tags_state(cx);
            }
            TrackInfoCommand::CreateTag { name, color } => {
                let tags_svc = TagsService::new(db.clone());
                let res = tags_svc.create_tag(&name, color.as_deref()).and_then(|tag| {
                    let _ = tags_svc.assign_tracks(&tag.id, std::slice::from_ref(&tid), true);
                    Ok(tag)
                });
                let all_tags = tags_svc.list_all_tags().unwrap_or_default();
                let assigned: HashSet<String> = tags_svc
                    .list_tags_for_track(&tid)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|t| t.id)
                    .collect();
                let available_tags: Vec<TrackInfoTagItem> = all_tags
                    .into_iter()
                    .map(|t| {
                        let is_assigned = assigned.contains(&t.id);
                        TrackInfoTagItem {
                            id: t.id,
                            name: t.name,
                            color: t.color,
                            assigned: is_assigned,
                            member_count: t.member_count,
                        }
                    })
                    .collect();
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.track_info.available_tags = available_tags;
                    dh.model.track_info.new_tag_name.clear();
                    match res {
                        Ok(tag) => {
                            dh.model.track_info.error.clear();
                            dh.model.track_info.status_notice =
                                Some(format!("已创建并标记标签「{}」", tag.name));
                        }
                        Err(e) => dh.model.track_info.error = format!("创建标签失败：{e}"),
                    }
                    cx.notify();
                });
                self.reload_tags_state(cx);
            }
            TrackInfoCommand::AddCredit {
                role,
                person_name,
                attributes,
            } => {
                let exp = ExplorationService::new(db.clone());
                let res = exp.save_track_credit(&tid, &role, &person_name, &attributes);
                let credits: Vec<TrackInfoCreditItem> = exp
                    .list_track_credits(&tid)
                    .unwrap_or_default()
                    .iter()
                    .map(TrackInfoCreditItem::from)
                    .collect();
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.track_info.credits = credits;
                    dh.model.track_info.new_credit_person.clear();
                    dh.model.track_info.new_credit_attrs.clear();
                    match res {
                        Ok(_) => {
                            dh.model.track_info.error.clear();
                            dh.model.track_info.status_notice =
                                Some(format!("已添加演职员：{person_name}"));
                        }
                        Err(e) => dh.model.track_info.error = format!("添加演职员失败：{e}"),
                    }
                    cx.notify();
                });
            }
            TrackInfoCommand::DeleteCredit { ord, role } => {
                let exp = ExplorationService::new(db.clone());
                let res = exp.delete_track_credit(&tid, ord, &role);
                let credits: Vec<TrackInfoCreditItem> = exp
                    .list_track_credits(&tid)
                    .unwrap_or_default()
                    .iter()
                    .map(TrackInfoCreditItem::from)
                    .collect();
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.track_info.credits = credits;
                    match res {
                        Ok(_) => {
                            dh.model.track_info.error.clear();
                            dh.model.track_info.status_notice = Some("已删除演职员记录".into());
                        }
                        Err(e) => dh.model.track_info.error = format!("删除演职员失败：{e}"),
                    }
                    cx.notify();
                });
            }
            TrackInfoCommand::OpenVersions => {
                self.open_track_info_versions(cx);
            }
            TrackInfoCommand::SelectSource(source_id) => {
                let target_tid = self
                    .dialogs_host
                    .read(cx)
                    .model
                    .track_info
                    .sources
                    .iter()
                    .find(|s| s.source_id == source_id)
                    .map(|s| s.track_id.clone())
                    .filter(|s| !s.is_empty());
                if let Some(next_tid) = target_tid {
                    let info = &self.dialogs_host.read(cx).model.track_info;
                    let (tab, show_sources) = (info.active_tab, info.show_sources);
                    if self.load_track_info_dialog(&next_tid, tab, cx) && show_sources {
                        self.show_track_sources(cx);
                    }
                }
            }
            TrackInfoCommand::PreferSource(source_id) => {
                let source = self
                    .dialogs_host
                    .read(cx)
                    .model
                    .track_info
                    .sources
                    .iter()
                    .find(|s| s.source_id == source_id && s.availability != "missing");
                let canonical_key = source.and_then(|s| picker_source_key(db, s));

                let persist_result: Result<(), String> = match canonical_key {
                    Some(key) => version_store::read(db)
                        .and_then(|snap| {
                            let preview = version_store::preview(
                                &snap,
                                Scope::Tracks,
                                Operation::PreferSource,
                                std::slice::from_ref(&key),
                                "",
                            )?;
                            version_store::confirm(db, &preview)?;
                            Ok(())
                        })
                        .map_err(|e| e.to_string()),
                    None => Err("无法解析该播放来源的规范标识，未保存偏好设置".to_string()),
                };

                match persist_result {
                    Ok(()) => {
                        self.dialogs_host.update(cx, |dh, cx| {
                            for src in &mut dh.model.track_info.sources {
                                src.is_preferred = src.source_id == source_id;
                            }
                            dh.model.track_info.error.clear();
                            dh.model.track_info.status_notice = Some("已设为偏好播放来源".into());
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        self.dialogs_host.update(cx, |dh, cx| {
                            dh.model.track_info.error = format!("设置偏好播放来源失败：{err}");
                            dh.model.track_info.status_notice = None;
                            cx.notify();
                        });
                    }
                }
            }
            TrackInfoCommand::RevealFile => {
                if !file_path.trim().is_empty() {
                    cx.reveal_path(Path::new(&file_path));
                }
            }
            TrackInfoCommand::OpenExploration(entity_id) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.active_dialog = None;
                    cx.notify();
                });
                let dir = self
                    .local_pages
                    .read(cx)
                    .model
                    .curation
                    .effective_exploration_direction()
                    .to_string();
                let role = self
                    .local_pages
                    .read(cx)
                    .model
                    .curation
                    .effective_exploration_role()
                    .to_string();
                let detail = load_exploration_detail(db, &entity_id, &dir, &role);
                let results = load_exploration_results(db, "all", "", false);
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.route = LocalPageRoute::SongList;
                    lp.model.song_display_mode = SongListDisplayMode::Table;
                    lp.model.detail_section = LibraryDetailSection::MusicExploration;
                    lp.model.curation.exploration_results = results;
                    lp.model.curation.exploration_selected = detail;
                    cx.notify();
                });
            }
        }
    }

    fn save_track_info_tags(&mut self, cx: &mut Context<Self>) {
        let dm = &self.dialogs_host.read(cx).model;
        if dm.track_info.saving {
            return;
        }
        let ed = dm.track_editor.clone();
        let disc_raw = dm.track_info.disc_number.trim().to_string();
        let file_path = dm.track_info.file_path.clone();
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.track_info.saving = true;
            cx.notify();
        });
        let parsed_year = ed.year.trim().parse::<i64>().ok();
        let parsed_track_no = ed.track_number.trim().parse::<i64>().ok();
        let parsed_disc_no = disc_raw.parse::<i64>().ok();

        if let Some(rt) = self.runtime.clone() {
            let db = rt.app().db();
            // Snapshot ONLY local non-primary rows from `track_artist_credits` (never external
            // `music_exploration_relations` or synthesized `tracks.composer`) before
            // `write_track_tags` / `patch_track` rebuild `'primary'` rows via `upsert_tracks_tx`.
            let preserved_credits = snapshot_local_non_primary_credits(db, &ed.track_id);

            // 1. Attempt real audio container tag write when backing file exists on disk.
            let disk_path = if !file_path.trim().is_empty() {
                Some(PathBuf::from(&file_path))
            } else {
                get_track_by_id(db, &ed.track_id)
                    .ok()
                    .flatten()
                    .map(|t| PathBuf::from(t.portable_path))
            };
            if let Some(path) = disk_path.filter(|p| !p.as_os_str().is_empty()) {
                if !path.is_file() {
                    self.dialogs_host.update(cx, |dh,cx| {
                        dh.model.track_info.saving=false;
                        dh.model.track_info.error="找不到原音频文件，标签未保存。".into();
                        dh.model.track_info.status_notice=None;
                        cx.notify();
                    });
                    return;
                }
                let mut tags = TagWriteInput::default();
                tags.title = if ed.title.trim().is_empty() {
                    TagFieldUpdate::Clear
                } else {
                    TagFieldUpdate::Set(ed.title.clone())
                };
                tags.artists = if ed.artist.trim().is_empty() {
                    TagFieldUpdate::Clear
                } else {
                    TagFieldUpdate::Set(vec![ed.artist.clone()])
                };
                tags.album = if ed.album.trim().is_empty() {
                    TagFieldUpdate::Clear
                } else {
                    TagFieldUpdate::Set(ed.album.clone())
                };
                tags.album_artists = if ed.album_artist.trim().is_empty() {
                    TagFieldUpdate::Clear
                } else {
                    TagFieldUpdate::Set(vec![ed.album_artist.clone()])
                };
                tags.genres = if ed.genre.trim().is_empty() {
                    TagFieldUpdate::Clear
                } else {
                    TagFieldUpdate::Set(vec![ed.genre.clone()])
                };
                tags.year = match parsed_year.and_then(|v| u32::try_from(v).ok()) {
                    Some(y) => TagFieldUpdate::Set(y),
                    None => TagFieldUpdate::Clear,
                };
                tags.track_number = match parsed_track_no.and_then(|v| u32::try_from(v).ok()) {
                    Some(n) => TagFieldUpdate::Set(n),
                    None => TagFieldUpdate::Clear,
                };
                tags.disc_number = match parsed_disc_no.and_then(|v| u32::try_from(v).ok()) {
                    Some(n) => TagFieldUpdate::Set(n),
                    None => TagFieldUpdate::Clear,
                };
                tags.comment = if ed.comment.trim().is_empty() {
                    TagFieldUpdate::Clear
                } else {
                    TagFieldUpdate::Set(ed.comment.clone())
                };
                let failure = match write_track_tags(
                    rt.app(),
                    TrackTagWriteRequest {
                        track_id: ed.track_id.clone(),
                        file_path: path,
                        tags,
                    },
                ) {
                    Ok(receipt) if !receipt.batch.rolled_back && matches!(
                        receipt.batch.results.as_slice(), [r] if r.status == twilight_core::twilight_media::tag_writer::TagOperationStatus::Success
                    ) => None,
                    Ok(receipt) => Some(receipt.batch.results.iter().find_map(|r|r.message.clone())
                        .unwrap_or_else(|| "文件标签未写入".into())),
                    Err(err) => Some(err.to_string()),
                };
                if let Some(reason) = failure {
                    self.dialogs_host.update(cx, |dh,cx| {
                        dh.model.track_info.saving=false;
                        dh.model.track_info.error=format!("保存文件标签失败：{reason}");
                        dh.model.track_info.status_notice=None;
                        cx.notify();
                    });
                    return;
                }
            }

            // Update the catalog only after the requested file write succeeds.
            let patch = TrackPatch {
                expected_version: None,
                title: Some(ed.title.clone()),
                artist: Some(ed.artist.clone()),
                album: Some(ed.album.clone()),
                album_artist: Some(ed.album_artist.clone()),
                genre: Some(ed.genre.clone()),
                year: Some(parsed_year),
                track_number: Some(parsed_track_no),
                disc_number: Some(parsed_disc_no),
                ..Default::default()
            };
            if let Err(err) = patch_track(db, &ed.track_id, &patch) {
                // Restore preserved local non-primary credits even if `patch_track` fails,
                // because `write_track_tags` above may have already resynced `track_artist_credits`.
                restore_local_non_primary_credits(db, &ed.track_id, &preserved_credits);
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.track_info.saving = false;
                    dh.model.track_info.error = format!("保存曲目标签失败：{err}");
                    cx.notify();
                });
                return;
            }
            let comment_result = save_track_comment(db, &ed.track_id, &ed.comment);
            // Restore structured local non-primary credits (preserving exact raw_role & attributes
            // and clearing stale extra_tags_json keys after `upsert_tracks_tx`).
            restore_local_non_primary_credits(db, &ed.track_id, &preserved_credits);
            if let Err(err) = comment_result {
                self.dialogs_host.update(cx, |dh,cx| {
                    dh.model.track_info.saving = false;
                    dh.model.track_info.error = format!("歌曲字段已更新，但曲库备注保存失败：{err}");
                    dh.model.track_info.status_notice = None;
                    cx.notify();
                });
                return;
            }
        } else {
            self.dialogs_host.update(cx, |dh,cx| {
                dh.model.track_info.saving=false;
                dh.model.track_info.error="曲库不可用，标签未保存。".into();
                cx.notify();
            });
            return;
        }

        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.track_info.saving = false;
            dh.model.track_info.error.clear();
            dh.model.active_dialog = None;
            cx.notify();
        });
        self.local_pages.update(cx, |lp, cx| {
            if let Some(tr) = lp.model.tracks.iter_mut().find(|t| t.id == ed.track_id) {
                tr.title = ed.title.clone();
                tr.artist = ed.artist.clone();
                tr.album = ed.album.clone();
            }
            cx.notify();
        });
        self.shell.update(cx, |sh, cx| {
            if sh.model.playback.track_id.as_deref() == Some(&ed.track_id) {
                sh.model.playback.title = ed.title.clone();
                sh.model.playback.artist = ed.artist.clone();
                sh.model.playback.album = ed.album.clone();
                cx.notify();
            }
        });
        self.refresh_library(cx);
    }

    pub(super) fn confirm_curation_modal(
        &mut self,
        kind: DialogKind,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dialogs_host.read(cx).model.active_dialog != Some(kind) {
            return matches!(kind, DialogKind::Import | DialogKind::TrackInfo);
        }
        match kind {
            DialogKind::Import => {
                if self.local_domain.curation.suppressed_import_confirms > 0 {
                    self.local_domain.curation.suppressed_import_confirms -= 1;
                    return true;
                }
                let cmd = self
                    .dialogs_host
                    .update(cx, |dh, _| dh.model.import_dialog.pop_pending_command());
                if let Some(cmd) = cmd {
                    self.local_domain
                        .curation
                        .executed_import_commands
                        .push_back(cmd.clone());
                    self.execute_import_command(cmd, cx);
                    return true;
                }

                self.start_import_scan(cx);
                true
            }
            DialogKind::TrackInfo => {
                if self.local_domain.curation.suppressed_track_info_confirms > 0 {
                    self.local_domain.curation.suppressed_track_info_confirms -= 1;
                    return true;
                }
                let cmd = self
                    .dialogs_host
                    .update(cx, |dh, _| dh.model.track_info.pop_pending_command());
                if let Some(cmd) = cmd {
                    self.execute_track_info_command(cmd, cx);
                    return true;
                }
                // Command notifications share this channel with the legacy editor's
                // explicit Save. A duplicate notification on a read-only view must
                // never rewrite the audio file or its database row.
                if self.dialogs_host.read(cx).model.track_info.editing_tags {
                    self.save_track_info_tags(cx);
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn handle_curation_event(&mut self, event: CurationEvent, cx: &mut Context<Self>) {
        match event {
            CurationEvent::Noop => {}
            CurationEvent::FoldersPicked(paths) => self.finish_import_pick(Ok(Some(paths)),cx),
            CurationEvent::ScanSnapshotUpdated(snap) => {
                self.settle_import_scan(&snap,cx);
                let total=self.import_committed_count(cx);
                let was_scanning = self.dialogs_host.read(cx).model.import_dialog.scanning;
                self.dialogs_host.update(cx, |dh, cx| {
                    apply_scan_snapshot_to_import_dialog(
                        &snap,
                        total,
                        &mut dh.model.import_dialog,
                    );
                    if dh.model.active_dialog == Some(DialogKind::Import) {
                        cx.notify();
                    }
                });
                if was_scanning && !snap.state.is_active() {
                    self.refresh_library(cx);
                }
            }
        }
    }

    pub(super) fn resolve_selected_tracks(&mut self, cx: &mut Context<Self>) -> Vec<TrackRecord> {
        let (ranges, detail_section) = {
            let lp = self.local_pages.read(cx);
            (lp.selection.selected_ranges.clone(), lp.model.detail_section)
        };
        if ranges.is_empty() {
            return Vec::new();
        }
        if detail_section == LibraryDetailSection::PlaylistDetail {
            let Some(rt) = &self.runtime else {
                return Vec::new();
            };
            let Some(view) = self.playlist_view.as_ref() else {
                return Vec::new();
            };
            let db = rt.app().db();
            let mut out = Vec::new();
            for (s, e) in ranges {
                let end = e.min(view.entry_ids.len());
                let mut pos = s;
                while pos < end {
                    let chunk_end = (pos + LIBRARY_MAX_PAGE_SIZE).min(end);
                    if let Ok(rows) = twilight_core::twilight_db::playlist_view::read_playlist_rows(
                        db,
                        view,
                        pos..chunk_end,
                    ) {
                        out.extend(rows.into_iter().filter_map(|(_, row)| row.track));
                    }
                    pos = chunk_end;
                }
            }
            return out;
        }
        if self.local_domain.curation.custom_view_active {
            let src = &self.local_domain.curation.custom_filtered_tracks;
            let mut out = Vec::new();
            for (s, e) in ranges {
                let end = e.min(src.len());
                if s < end {
                    out.extend(src[s..end].iter().cloned());
                }
            }
            return out;
        }
        if let Some(view) = self.library_view.clone() {
            return match view.lock().map_err(|_|"曲库视图不可用".to_string())
                .and_then(|view|view.selected_tracks(&ranges).map_err(|e|e.to_string())) {
                Ok(tracks)=>tracks,
                Err(error)=>{self.report_error(format!("选区已失效，请刷新后重试：{error}"),cx);vec![]}
            };
        }
        let Some(rt) = &self.runtime else {
            return Vec::new();
        };
        let tracks = &self.local_pages.read(cx).model.tracks;
        let mut out = Vec::new();
        for (s, e) in ranges {
            let end = e.min(tracks.len());
            for item in tracks.get(s..end).unwrap_or_default() {
                if let Ok(Some(rec)) = get_track_by_id(rt.app().db(), &item.id) {
                    out.push(rec);
                }
            }
        }
        out
    }

    fn reload_tags_state(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let all = TagsService::new(rt.app().db().clone())
            .list_all_tags()
            .unwrap_or_default();
        self.local_pages.update(cx, |lp, cx| {
            lp.model.tags = all
                .iter()
                .map(|t| (t.name.clone(), t.member_count))
                .collect();
            lp.model.curation.tags = all
                .into_iter()
                .map(|t| CurationTagItem {
                    id: t.id,
                    name: t.name,
                    color: t.color,
                    member_count: t.member_count,
                    name_revision: t.name_revision,
                    members_revision: t.members_revision,
                })
                .collect();
            lp.model.curation.tags_count = lp.model.curation.tags.len();
            cx.notify();
        });
    }

    pub(crate) fn reload_genres_state(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let summaries = self.local_pages.read(cx).model.genres.clone();
        let (nodes, unmapped) = load_genre_workspace_data(rt.app().db(), &summaries);
        self.local_pages.update(cx, |lp, cx| {
            lp.model.curation.genre_nodes = nodes;
            lp.model.curation.genre_unmapped = unmapped;
            lp.model.curation.genres_count = lp.model.genres.len();
            cx.notify();
        });
    }

    pub(crate) fn reload_focus_presets(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let presets = FocusService::new(rt.app().db().clone())
            .saved_list()
            .unwrap_or_default()
            .into_iter()
            .map(|p| CurationFocusPresetItem {
                id: p.id,
                name: p.name,
                description: p.description,
                ast_json: p.ast_json,
                is_pinned: p.is_pinned,
                name_revision: p.name_revision,
                query_revision: p.query_revision,
            })
            .collect();
        self.local_pages.update(cx, |lp, cx| {
            lp.model.curation.focus_presets = presets;
            cx.notify();
        });
    }

    fn reload_ratings_and_preferences(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let (min_steps, r_kind, r_sort, p_state, p_kind) = {
            let c = &self.local_pages.read(cx).model.curation;
            (
                c.rated_min_steps,
                c.effective_rated_kind_filter().to_string(),
                c.effective_rated_sort().to_string(),
                c.effective_preference_state_filter().to_string(),
                c.effective_preference_kind_filter().to_string(),
            )
        };
        let rated = load_rated_items(&rt, min_steps, &r_kind, &r_sort);
        let prefs = load_preference_items(&rt, &p_state, &p_kind);
        self.local_pages.update(cx, |lp, cx| {
            lp.model.curation.rated_items = rated;
            lp.model.curation.preference_items = prefs;
            cx.notify();
        });
    }

    fn reload_exploration(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let (kind, query, lib_only, selected_id, dir, role) = {
            let c = &self.local_pages.read(cx).model.curation;
            (
                c.effective_exploration_kind().to_string(),
                c.exploration_query.clone(),
                c.exploration_library_only,
                c.exploration_selected.as_ref().map(|d| d.id.clone()),
                c.effective_exploration_direction().to_string(),
                c.effective_exploration_role().to_string(),
            )
        };
        let db = rt.app().db();
        let results = load_exploration_results(db, &kind, &query, lib_only);
        let detail = selected_id.and_then(|id| load_exploration_detail(db, &id, &dir, &role));
        self.local_pages.update(cx, |lp, cx| {
            lp.model.curation.exploration_results = results;
            lp.model.curation.exploration_selected = detail;
            cx.notify();
        });
    }

    pub(crate) fn refresh_curation_section_data(&mut self, cx: &mut Context<Self>) {
        let section = self.local_pages.read(cx).model.detail_section;
        match section {
            LibraryDetailSection::PersonalRatings | LibraryDetailSection::PersonalPreferences => {
                self.reload_ratings_and_preferences(cx);
            }
            LibraryDetailSection::MusicVersions => {
                if let Some(rt) = self.runtime.clone() {
                    let scope = self
                        .local_pages
                        .read(cx)
                        .model
                        .curation
                        .effective_versions_scope()
                        .to_string();
                    let groups = load_versions_groups(rt.app().db(), &scope);
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.versions_groups = groups;
                        cx.notify();
                    });
                }
            }
            LibraryDetailSection::MusicExploration => self.reload_exploration(cx),
            LibraryDetailSection::MusicTags => self.reload_tags_state(cx),
            LibraryDetailSection::GenreBrowse | LibraryDetailSection::GenreWorkspace => {
                self.reload_genres_state(cx);
            }
            _ => {}
        }
    }

    fn alloc_focus_rule_id(&mut self, cx: &Context<Self>) -> u64 {
        let max_existing = self
            .local_pages
            .read(cx)
            .model
            .curation
            .focus_rules
            .iter()
            .map(|r| r.id)
            .max()
            .unwrap_or(0);
        let next = self
            .local_domain
            .curation
            .next_focus_rule_id
            .max(max_existing)
            .saturating_add(1);
        self.local_domain.curation.next_focus_rule_id = next;
        next
    }

    pub(super) fn handle_curation_action(&mut self, action: CurationAction, cx: &mut Context<Self>) {
        if self.local_pages.read(cx).model.curation.original_focus_query.is_some() && matches!(&action,CurationAction::FocusAddRule{..}|CurationAction::FocusAddGroup{..}|CurationAction::FocusSetCombinator(_)|CurationAction::FocusUpdateRule(_)|CurationAction::FocusSetSort{..}|CurationAction::FocusApplyFacet{..}|CurationAction::FocusSavePreset){
            self.local_pages.update(cx,|p,cx|{p.model.curation.focus_error=Some("此方案保留了完整查询条件，请在原创建端修改条件，或清除后新建方案。".into());cx.notify();});return;
        }
        match action {
            CurationAction::OriginalFocusPage(offset)=>self.read_original_focus_page(offset,cx),
            CurationAction::OriginalFocusPlaySource(id)=>self.play_original_focus(Some(id),cx),
            CurationAction::OpenSection(section) => {
                self.handle_local_action(LocalPagesAction::SetDetailSection(section), cx);
            }
            CurationAction::Refresh => self.refresh_library(cx),

            // =================================================================
            // FolderGrid, A-Z Rail, Multi-Select & Bulk Toolbar, Dialogs
            // =================================================================
            CurationAction::OpenFolder(path) => self.open_history_folder(path,true,cx),
            CurationAction::SetInitialLetter(opt_ch) => {
                self.cancel_library_command();
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.active_letter = opt_ch;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::ToggleSelectAll => {
                self.local_pages.update(cx, |lp, cx| {
                    let total = lp
                        .library_rows
                        .as_ref()
                        .map_or(lp.model.tracks.len(), |s| s.total);
                    lp.selection.total_items = total;
                    if total > 0 && lp.selection.selected_count() >= total {
                        lp.selection.clear();
                    } else {
                        lp.selection.select_all();
                    }
                    cx.notify();
                });
            }
            CurationAction::BulkQueueAdd => {
                let tracks = self.resolve_selected_tracks(cx);
                if let Some(rt) = self.runtime.clone()
                    && !tracks.is_empty()
                {
                    if let Err(err) = rt.app().playback().insert_library_tracks(&tracks, false) {
                        self.report_error(format!("添加到播放队列失败：{err}"), cx);
                    } else {
                        let _ = rt
                            .app()
                            .playback()
                            .save_playback_session(rt.app().settings().snapshot().playback_resume_mode);
                        self.local_pages.update(cx,|page,cx|{page.selection.clear();cx.notify();});
                        self.project_playback(&rt, &rt.app().playback().snapshot(), cx);
                    }
                }
            }
            CurationAction::BulkPlayNext => {
                let tracks = self.resolve_selected_tracks(cx);
                if let Some(rt) = self.runtime.clone()
                    && !tracks.is_empty()
                {
                    if let Err(err) = rt.app().playback().insert_library_tracks(&tracks, true) {
                        self.report_error(format!("插入下一首播放失败：{err}"), cx);
                    } else {
                        let _ = rt
                            .app()
                            .playback()
                            .save_playback_session(rt.app().settings().snapshot().playback_resume_mode);
                        self.project_playback(&rt, &rt.app().playback().snapshot(), cx);
                    }
                }
            }
            CurationAction::BulkFavorite => {
                let tracks = self.resolve_selected_tracks(cx);
                if let Some(rt) = self.runtime.clone()
                    && !tracks.is_empty()
                {
                    if let Err(err) = toggle_track_favorites(rt.app().db(), &tracks) {
                        self.report_error(format!("批量喜欢失败：{err}"), cx);
                    } else {
                        self.refresh_library_preserving_selection(cx);
                    }
                }
            }
            CurationAction::BulkBan => {
                let tracks = self.resolve_selected_tracks(cx);
                if let Some(rt) = self.runtime.clone()
                    && !tracks.is_empty()
                {
                    let svc = PreferencesService::new(rt.app().db().clone());
                    let now = now_epoch_ms();
                    for tr in &tracks {
                        let _ = svc.set_track_preference(&tr.id, PreferenceState::Ban, now);
                    }
                    self.refresh_library_preserving_selection(cx);
                }
            }
            CurationAction::BulkAddPlaylist => {
                let tracks = self.resolve_selected_tracks(cx);
                if !tracks.is_empty() {
                    self.playlist_edit_target = None;
                    self.playlist_create_tracks = tracks;
                    self.dialogs_host.update(cx, |host, cx| {
                        host.model.playlist_dialog_mode = PlaylistDialogMode::Create;
                        host.model.playlist_dialog_error.clear();
                        host.model.playlist_name_input.clear();
                        host.model.active_dialog = Some(DialogKind::PlaylistAction);
                        cx.notify();
                    });
                }
            }
            CurationAction::BulkRemoveFromLibrary | CurationAction::BulkMoveToTrash => {
                let mode=if matches!(action,CurationAction::BulkMoveToTrash){super::super::library_removal::Mode::Trash}else{super::super::library_removal::Mode::Library};
                let tracks=self.resolve_selected_tracks(cx);
                self.start_library_removal(mode,&tracks,cx);
            }
            CurationAction::OpenRemovedRecords => self.open_removed_records(cx),
            CurationAction::BulkClearSelection => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.selection.clear();
                    cx.notify();
                });
            }
            CurationAction::OpenImportDialog => {
                self.local_domain.curation.suppressed_import_confirms = 0;
                self.local_domain.curation.import_epoch=self.local_domain.curation.import_epoch.wrapping_add(1);
                let total = self.import_committed_count(cx);
                if let Some(rt) = self.runtime.clone() {
                    let settings = rt.app().settings().snapshot();
                    let snap = rt.app().scan_service().snapshot();
                    let exclusions = load_exclusion_items(rt.app().db());
                    let serial=self.local_domain.curation.import_epoch;
                    self.dialogs_host.update(cx, |dh, cx| {
                        // The source component retains its last good policy while revalidating.
                        // Keep capability labels separate from this opening's fresh folder/consent draft.
                        let prior=std::mem::take(&mut dh.model.import_dialog.available_sources);
                        dh.model.import_dialog=ImportDialogModel::default();
                        dh.model.import_dialog.opening_serial=serial;
                        dh.model.import_dialog.available_sources=prior;
                        dh.model.import_dialog.metadata_refreshing=true;
                        dh.model.import_dialog.metadata_pending=settings.music_identification.setup.as_deref()==Some("pending");
                        dh.model.import_folders = settings.library_folders.clone();
                        dh.model.import_dialog.selected_folders = settings.library_folders;
                        dh.model.import_dialog.folder_selection_initialized = true;
                        dh.model.import_dialog.auto_enrich =
                            settings.music_identification.new_imports;
                        dh.model.import_dialog.exclusion_count = exclusions.len();
                        dh.model.import_dialog.exclusions = exclusions;
                        dh.model.import_dialog.pending_commands.clear();
                        apply_scan_snapshot_to_import_dialog(
                            &snap,
                            total,
                            &mut dh.model.import_dialog,
                        );
                        dh.model.active_dialog = Some(DialogKind::Import);
                        cx.notify();
                    });
                } else {
                    self.dialogs_host.update(cx, |dh, cx| {
                        dh.model.import_dialog.pending_commands.clear();
                        dh.model.active_dialog = Some(DialogKind::Import);
                        cx.notify();
                    });
                }
                self.read_import_policy(cx);
            }
            CurationAction::OpenVersionsDialog => {
                let scope_str = self
                    .local_pages
                    .read(cx)
                    .model
                    .curation
                    .effective_versions_scope()
                    .to_string();
                let scope = if scope_str == "albums" {
                    Scope::Albums
                } else {
                    Scope::Tracks
                };
                self.open_versions_dialog(scope, cx);
            }

            // =================================================================
            // MusicFocusPanel (Boolean Tree, Facets, Presets)
            // =================================================================
            CurationAction::FocusSetCombinator(comb) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.focus_combinator = comb;
                    lp.model.curation.focus_active = !lp.model.curation.focus_rules.is_empty();
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusAddRule { kind } => {
                let id = self.alloc_focus_rule_id(cx);
                let op = default_op_for_focus_kind(&kind).to_string();
                let default_val = match kind.as_str() {
                    "rating" => "8".to_string(),
                    "preference" => "favorite".to_string(),
                    "auto_blocked" => "true".to_string(),
                    "last_played" | "not_played_within" => "30".to_string(),
                    _ => String::new(),
                };
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.detail_section = LibraryDetailSection::MusicFocus;
                    lp.model.curation.focus_rules.push(FocusRuleDraft {
                        id,
                        group_combinator: None,
                        negated: false,
                        kind,
                        op,
                        value: default_val,
                        value2: String::new(),
                    });
                    lp.model.curation.focus_active = true;
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusAddGroup { combinator } => {
                let id = self.alloc_focus_rule_id(cx);
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.detail_section = LibraryDetailSection::MusicFocus;
                    lp.model.curation.focus_rules.push(FocusRuleDraft {
                        id,
                        group_combinator: Some(combinator),
                        negated: false,
                        kind: "genre".into(),
                        op: "is".into(),
                        value: String::new(),
                        value2: String::new(),
                    });
                    lp.model.curation.focus_active = true;
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusUpdateRule(updated) => {
                self.local_pages.update(cx, |lp, cx| {
                    if let Some(slot) = lp
                        .model
                        .curation
                        .focus_rules
                        .iter_mut()
                        .find(|r| r.id == updated.id)
                    {
                        *slot = updated;
                    }
                    lp.model.curation.focus_active = !lp.model.curation.focus_rules.is_empty();
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusRemoveRule(rule_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.focus_rules.retain(|r| r.id != rule_id);
                    lp.model.curation.focus_active = !lp.model.curation.focus_rules.is_empty();
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusToggleRuleNegated(rule_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    if let Some(slot) = lp
                        .model
                        .curation
                        .focus_rules
                        .iter_mut()
                        .find(|r| r.id == rule_id)
                    {
                        slot.negated = !slot.negated;
                    }
                    lp.model.curation.focus_active = !lp.model.curation.focus_rules.is_empty();
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusClear => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.original_focus_query=None;
                    lp.model.curation.legacy_focus_ast=None;
                    lp.model.curation.legacy_focus_editable=false;
                    lp.model.curation.original_focus_page=serde_json::Value::Null;
                    lp.model.curation.original_focus_loading=false;
                    lp.model.curation.focus_rules.clear();
                    lp.model.curation.focus_combinator = "all".into();
                    lp.model.curation.focus_active = false;
                    lp.model.curation.active_focus_preset_id = None;
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusApplyFacet { kind, value } => {
                let id = self.alloc_focus_rule_id(cx);
                let op = if kind == "year" {
                    "eq".to_string()
                } else {
                    default_op_for_focus_kind(&kind).to_string()
                };
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.detail_section = LibraryDetailSection::MusicFocus;
                    lp.model.curation.focus_rules.push(FocusRuleDraft {
                        id,
                        group_combinator: None,
                        negated: false,
                        kind,
                        op,
                        value,
                        value2: String::new(),
                    });
                    lp.model.curation.focus_active = true;
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusSetSort { sort, desc } => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.focus_sort = sort;
                    lp.model.curation.focus_sort_desc = desc;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::FocusPlay => {
                if self.local_pages.read(cx).model.curation.original_focus_query.is_some(){self.play_original_focus(None,cx);return;}
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if rt.app().playback().native().is_none() {
                    self.report_error("音频引擎不可用，无法开始播放".into(), cx);
                    return;
                }
                let (comb, rules, sort, desc, seed) = {
                    let c = &self.local_pages.read(cx).model.curation;
                    (
                        c.effective_focus_combinator().to_string(),
                        c.focus_rules.clone(),
                        c.effective_focus_sort().to_string(),
                        c.focus_sort_desc,
                        c.focus_random_seed.clone(),
                    )
                };
                let fq = FocusQuery {
                    entity_kind: FocusEntityKind::Recording,
                    scope: FocusScope::Library,
                    root: self.local_pages.read(cx).model.curation.legacy_focus_ast.as_ref()
                        .filter(|_|!self.local_pages.read(cx).model.curation.legacy_focus_editable)
                        .and_then(|v|serde_json::from_value::<FocusNode>(v.clone()).ok())
                        .map(|node|if focus_rules_explicitly_target_blocked(&rules){node}else{FocusNode::All{children:vec![node,FocusNode::AutomaticPlaybackBlocked{blocked:false}]}})
                        .or_else(||build_focus_play_ast(&comb, &rules)),
                    sort: parse_focus_sort_field(&sort),
                    sort_desc: desc,
                    random_seed: (!seed.trim().is_empty()).then_some(seed),
                    offset: 0,
                    limit: 50_000,
                };
                let ids = FocusService::new(rt.app().db().clone())
                    .matching_track_ids(&fq)
                    .unwrap_or_default();
                if ids.is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.focus_error = Some("当前筛选没有匹配的歌曲".into());
                        cx.notify();
                    });
                    return;
                }
                let items: Vec<QueueInsertItem> = ids
                    .into_iter()
                    .map(|track_id| QueueInsertItem {
                        track_id,
                        snapshot_json: None,
                    })
                    .collect();
                match rt.app().playback().load_tracks(
                    &items,
                    0,
                    PlaybackOrderMode::Sequential,
                    "focus",
                    true,
                ) {
                    Ok(state) => self.project_playback(&rt, &state, cx),
                    Err(err) => self.report_error(format!("播放 Focus 筛选结果失败：{err}"), cx),
                }
            }
            CurationAction::FocusPresetNameDraft(draft) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.focus_preset_name_draft = draft;
                    lp.model.curation.focus_error = None;
                    cx.notify();
                });
            }
            CurationAction::FocusSavePreset => {
                let (name_raw, comb, rules) = {
                    let c = &self.local_pages.read(cx).model.curation;
                    (
                        c.focus_preset_name_draft.clone(),
                        c.effective_focus_combinator().to_string(),
                        c.focus_rules.clone(),
                    )
                };
                let trimmed = name_raw.trim();
                if trimmed.is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.focus_error = Some("请输入方案名称".into());
                        cx.notify();
                    });
                    return;
                }
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let ast = build_focus_ast(&comb, &rules)
                    .unwrap_or(FocusNode::All { children: vec![] });
                let ast_json = serde_json::to_string(&ast).unwrap_or_else(|_| "{}".into());
                let preset_id = format!("focus-{}", uuid::Uuid::new_v4());
                match FocusService::new(rt.app().db().clone()).saved_save(
                    &preset_id,
                    trimmed,
                    "",
                    &ast_json,
                    0,
                    false,
                    None,
                ) {
                    Ok(saved) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.curation.focus_preset_name_draft.clear();
                            lp.model.curation.active_focus_preset_id = Some(saved.id);
                            lp.model.curation.focus_error = None;
                            lp.model.curation.status_notice =
                                Some(format!("已保存 Focus 方案「{}」", saved.name));
                            cx.notify();
                        });
                        self.reload_focus_presets(cx);
                    }
                    Err(err) => {
                        self.local_pages.update(cx, |lp, cx| {
                            lp.model.curation.focus_error = Some(err.to_string());
                            cx.notify();
                        });
                    }
                }
            }
            CurationAction::FocusLoadPreset(preset_id) => {
                let found = self
                    .local_pages
                    .read(cx)
                    .model
                    .curation
                    .focus_presets
                    .iter()
                    .find(|p| p.id == preset_id)
                    .cloned();
                let Some(preset) = found else {
                    return;
                };
                if let Ok(query)=serde_json::from_str::<serde_json::Value>(&preset.ast_json) && query["version"]==1 && query.get("entity").is_some(){
                    self.local_pages.update(cx,|p,cx|{p.model.detail_section=LibraryDetailSection::MusicFocus;p.model.curation.original_focus_query=Some(query);p.model.curation.legacy_focus_ast=None;p.model.curation.original_focus_page=serde_json::Value::Null;p.model.curation.focus_active=false;p.model.curation.focus_rules.clear();p.model.curation.active_focus_preset_id=Some(preset.id);p.model.curation.focus_error=None;if let Some(panel)=&p.music_focus{panel.update(cx,|p,_|p.loaded=None);}cx.notify();});
                    return;
                }
                if let Ok(ast) = serde_json::from_str::<FocusNode>(&preset.ast_json) {
                    let mut next_id = self.local_domain.curation.next_focus_rule_id;
                    let (comb, rules) = focus_ast_to_drafts(&ast, &mut next_id);
                    self.local_domain.curation.next_focus_rule_id = next_id;
                    if let Some(rt) = &self.runtime {
                        let _ = FocusService::new(rt.app().db().clone())
                            .record_history(Some(&preset.id), &preset.ast_json);
                    }
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.original_focus_query = None;
                        lp.model.curation.legacy_focus_ast = serde_json::to_value(&ast).ok();
                        lp.model.curation.legacy_focus_editable=build_focus_ast(&comb,&rules).as_ref()==Some(&ast);
                        lp.model.curation.original_focus_page = serde_json::Value::Null;
                        lp.model.curation.original_focus_loading = false;
                        lp.model.detail_section = LibraryDetailSection::MusicFocus;
                        lp.model.curation.active_focus_preset_id = Some(preset.id);
                        lp.model.curation.focus_combinator = comb;
                        lp.model.curation.focus_rules = rules;
                        lp.model.curation.focus_active = true;
                        lp.model.curation.focus_error = None;
                        cx.notify();
                    });
                    self.refresh_library_view(cx);
                } else {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.focus_error = Some("方案查询定义解析失败".into());
                        cx.notify();
                    });
                }
            }
            CurationAction::FocusDeletePreset(preset_id) => {
                if let Some(rt) = self.runtime.clone() {
                    let revision=self.local_pages.read(cx).model.curation.focus_presets.iter().find(|p|p.id==preset_id).map(|p|p.query_revision);
                    if let Err(error)=FocusService::new(rt.app().db().clone()).saved_delete(&preset_id, revision){self.local_pages.update(cx,|p,cx|{p.model.curation.focus_error=Some(error.to_string());cx.notify();});return;}
                    self.local_pages.update(cx, |lp, cx| {
                        if lp.model.curation.active_focus_preset_id.as_deref()
                            == Some(preset_id.as_str())
                        {
                            lp.model.curation.active_focus_preset_id = None;
                            lp.model.curation.legacy_focus_ast=None;
                            lp.model.curation.legacy_focus_editable=false;
                            lp.model.curation.focus_active=false;
                            lp.model.curation.focus_rules.clear();
                        }
                        cx.notify();
                    });
                    self.reload_focus_presets(cx);
                    self.refresh_library_view(cx);
                }
            }

            // =================================================================
            // Personal Tags CRUD & Filter
            // =================================================================
            CurationAction::TagCreateNameDraft(draft) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.tag_create_name = draft;
                    cx.notify();
                });
            }
            CurationAction::TagCreateColorDraft(color) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.tag_create_color = color;
                    cx.notify();
                });
            }
            CurationAction::TagCreate => {
                let (name, color) = {
                    let c = &self.local_pages.read(cx).model.curation;
                    (c.tag_create_name.clone(), c.tag_create_color.clone())
                };
                if name.trim().is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.status_notice = Some("标签名称不能为空".into());
                        cx.notify();
                    });
                    return;
                }
                if let Some(rt) = self.runtime.clone() {
                    match TagsService::new(rt.app().db().clone())
                        .create_tag(&name, color.as_deref())
                    {
                        Ok(tag) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.tag_create_name.clear();
                                lp.model.curation.status_notice =
                                    Some(format!("已创建标签「{}」", tag.name));
                                cx.notify();
                            });
                            self.reload_tags_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.status_notice = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::TagBeginRename(opt_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    let initial_name = opt_id
                        .as_deref()
                        .and_then(|id| lp.model.curation.tags.iter().find(|t| t.id == id))
                        .map(|t| t.name.clone())
                        .unwrap_or_default();
                    lp.model.curation.tag_rename_id = opt_id;
                    lp.model.curation.tag_rename_name = initial_name;
                    cx.notify();
                });
            }
            CurationAction::TagRenameDraft(draft) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.tag_rename_name = draft;
                    cx.notify();
                });
            }
            CurationAction::TagCommitRename => {
                let (opt_id, next_name) = {
                    let c = &self.local_pages.read(cx).model.curation;
                    (c.tag_rename_id.clone(), c.tag_rename_name.clone())
                };
                let Some(tag_id) = opt_id else {
                    return;
                };
                if let Some(rt) = self.runtime.clone() {
                    match TagsService::new(rt.app().db().clone())
                        .rename_tag(&tag_id, &next_name, None)
                    {
                        Ok(tag) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.tag_rename_id = None;
                                lp.model.curation.tag_rename_name.clear();
                                lp.model.curation.status_notice =
                                    Some(format!("标签已重命名为「{}」", tag.name));
                                cx.notify();
                            });
                            self.reload_tags_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.status_notice = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::TagCycleColor(tag_id) => {
                let cur_color = self
                    .local_pages
                    .read(cx)
                    .model
                    .curation
                    .tags
                    .iter()
                    .find(|t| t.id == tag_id)
                    .and_then(|t| t.color.clone());
                let next_color = next_tag_swatch_color(cur_color.as_deref())
                    .or_else(|| Some(TAG_COLOR_SWATCHES[0].to_string()));
                if let Some(rt) = self.runtime.clone() {
                    let _ = TagsService::new(rt.app().db().clone())
                        .set_tag_color(&tag_id, next_color.as_deref());
                    self.reload_tags_state(cx);
                }
            }
            CurationAction::TagDeleteConfirm(opt_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.tag_delete_confirm_id = opt_id;
                    cx.notify();
                });
            }
            CurationAction::TagDeleteCommit(tag_id) => {
                if let Some(rt) = self.runtime.clone() {
                    match TagsService::new(rt.app().db().clone()).delete_tag(&tag_id) {
                        Ok(_) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.tag_delete_confirm_id = None;
                                if lp.model.curation.active_tag_filter_id.as_deref()
                                    == Some(tag_id.as_str())
                                {
                                    lp.model.curation.active_tag_filter_id = None;
                                }
                                lp.model.curation.status_notice = Some("已删除标签".into());
                                cx.notify();
                            });
                            self.reload_tags_state(cx);
                            self.refresh_library_view(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.status_notice = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::TagStartMerge(opt_src) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.tag_merge_source_id = opt_src;
                    cx.notify();
                });
            }
            CurationAction::TagCommitMerge {
                source_id,
                target_id,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    match TagsService::new(rt.app().db().clone())
                        .merge_tags(&source_id, &target_id)
                    {
                        Ok(target) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.tag_merge_source_id = None;
                                if lp.model.curation.active_tag_filter_id.as_deref()
                                    == Some(source_id.as_str())
                                {
                                    lp.model.curation.active_tag_filter_id =
                                        Some(target.id.clone());
                                }
                                lp.model.curation.status_notice =
                                    Some(format!("已合并标签至「{}」", target.name));
                                cx.notify();
                            });
                            self.reload_tags_state(cx);
                            self.refresh_library_view(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.status_notice = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::TagAssignSelected(opt_tag_id) => {
                let tracks = self.resolve_selected_tracks(cx);
                let target_tag_id = opt_tag_id.or_else(|| {
                    let c = &self.local_pages.read(cx).model.curation;
                    c.active_tag_filter_id
                        .clone()
                        .or_else(|| c.tags.first().map(|t| t.id.clone()))
                });
                let Some(tag_id) = target_tag_id else {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.detail_section = LibraryDetailSection::MusicTags;
                        lp.model.curation.status_notice = Some("请先创建一个个人标签".into());
                        cx.notify();
                    });
                    return;
                };
                if tracks.is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.status_notice =
                            Some("请先勾选或选择要打标签的歌曲".into());
                        cx.notify();
                    });
                    return;
                }
                if let Some(rt) = self.runtime.clone() {
                    let ids: Vec<String> = tracks.into_iter().map(|t| t.id).collect();
                    match TagsService::new(rt.app().db().clone()).assign_tracks(&tag_id, &ids, true)
                    {
                        Ok(n) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.status_notice =
                                    Some(format!("已为 {n} 首歌曲添加标签"));
                                cx.notify();
                            });
                            self.reload_tags_state(cx);
                            self.refresh_library_view(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.status_notice = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::TagToggleFilter(opt_tag_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.active_tag_filter_id = opt_tag_id;
                    cx.notify();
                });
                self.refresh_library_view(cx);
            }
            CurationAction::TagPlay(tag_id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if rt.app().playback().native().is_none() {
                    self.report_error("音频引擎不可用，无法开始播放".into(), cx);
                    return;
                }
                let ids = TagsService::new(rt.app().db().clone())
                    .list_track_ids_for_tag(&tag_id)
                    .unwrap_or_default();
                if ids.is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.status_notice = Some("该标签下暂无可播放歌曲".into());
                        cx.notify();
                    });
                    return;
                }
                let items: Vec<QueueInsertItem> = ids
                    .into_iter()
                    .map(|track_id| QueueInsertItem {
                        track_id,
                        snapshot_json: None,
                    })
                    .collect();
                match rt.app().playback().load_tracks(
                    &items,
                    0,
                    PlaybackOrderMode::Sequential,
                    "tag",
                    true,
                ) {
                    Ok(state) => self.project_playback(&rt, &state, cx),
                    Err(err) => self.report_error(format!("播放标签歌曲失败：{err}"), cx),
                }
            }

            // =================================================================
            // PersonalRatings & PersonalPreferences Browse
            // =================================================================
            CurationAction::RatingsSetMinSteps(min_steps) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.rated_min_steps = min_steps;
                    cx.notify();
                });
                self.reload_ratings_and_preferences(cx);
            }
            CurationAction::RatingsSetKindFilter(kind) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.rated_kind_filter = kind;
                    cx.notify();
                });
                self.reload_ratings_and_preferences(cx);
            }
            CurationAction::RatingsSetSort(sort) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.rated_sort = sort;
                    cx.notify();
                });
                self.reload_ratings_and_preferences(cx);
            }
            CurationAction::RatingsClearTarget {
                kind,
                entity_id,
                track_id,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    let svc = RatingsService::new(rt.app().db().clone());
                    let now = now_epoch_ms();
                    let res = if let Some(tid) = track_id {
                        svc.set_track_rating(&tid, None, None, now).map(|_| ())
                    } else if kind == "release" {
                        svc.release_detail(&entity_id)
                            .and_then(|d| svc.set_release_rating(&entity_id, &d.token, None, now))
                            .map(|_| ())
                    } else if kind == "recording" {
                        svc.recording_detail(&entity_id)
                            .and_then(|d| svc.set_recording_rating(&entity_id, &d.token, None, now))
                            .map(|_| ())
                    } else {
                        svc.set_track_rating(&entity_id, None, None, now).map(|_| ())
                    };
                    if let Err(err) = res {
                        self.report_error(format!("清除评分失败：{err}"), cx);
                    } else {
                        self.reload_ratings_and_preferences(cx);
                        self.refresh_library_preserving_selection(cx);
                    }
                }
            }
            CurationAction::PreferencesSetStateFilter(state) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.preference_state_filter = state;
                    cx.notify();
                });
                self.reload_ratings_and_preferences(cx);
            }
            CurationAction::PreferencesSetKindFilter(kind) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.preference_kind_filter = kind;
                    cx.notify();
                });
                self.reload_ratings_and_preferences(cx);
            }
            CurationAction::PreferencesToggleTrack {
                target_key,
                entity_id,
                kind,
                track_id,
                state,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    let svc = PreferencesService::new(rt.app().db().clone());
                    let pref = PreferenceState::parse(&state);
                    let now = now_epoch_ms();
                    let res = if let Some(tid) = track_id {
                        svc.set_track_preference(&tid, pref, now).map(|_| ())
                    } else if kind == "release" {
                        svc.detail(&entity_id)
                            .and_then(|d| svc.set(&entity_id, &d.token, pref, now))
                            .map(|_| ())
                    } else {
                        rt.app()
                            .db()
                            .write(|tx| {
                                tx.execute(
                                    "INSERT INTO personal_preference_values(target_key, state, updated_at, revision)
                                     VALUES (?1, ?2, ?3, 1)
                                     ON CONFLICT(target_key) DO UPDATE SET
                                         state = excluded.state,
                                         updated_at = excluded.updated_at,
                                         revision = personal_preference_values.revision + 1",
                                    (target_key.as_str(), pref.as_str(), now),
                                )?;
                                Ok(())
                            })
                            .map_err(twilight_core::CoreError::from)
                    };
                    if let Err(err) = res {
                        self.report_error(format!("更新偏好失败：{err}"), cx);
                    } else {
                        self.reload_ratings_and_preferences(cx);
                        self.refresh_library_preserving_selection(cx);
                    }
                }
            }
            CurationAction::PreferencesPlayAllFavorites => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if rt.app().playback().native().is_none() {
                    self.report_error("音频引擎不可用，无法开始播放".into(), cx);
                    return;
                }
                let ids: Vec<String> = rt
                    .app()
                    .db()
                    .read(|conn| {
                        let mut stmt = conn.prepare_cached(
                            "SELECT id FROM tracks WHERE is_favorite = 1 ORDER BY sort_title_blob ASC, rowid_seq ASC",
                        )?;
                        let rows = stmt
                            .query_map([], |r| r.get::<_, String>(0))?
                            .collect::<Result<Vec<_>, _>>()?;
                        Ok(rows)
                    })
                    .unwrap_or_default();
                if ids.is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.status_notice = Some("暂无已喜欢的歌曲".into());
                        cx.notify();
                    });
                    return;
                }
                let items: Vec<QueueInsertItem> = ids
                    .into_iter()
                    .map(|track_id| QueueInsertItem {
                        track_id,
                        snapshot_json: None,
                    })
                    .collect();
                match rt.app().playback().load_tracks(
                    &items,
                    0,
                    PlaybackOrderMode::Sequential,
                    "favorites",
                    true,
                ) {
                    Ok(state) => self.project_playback(&rt, &state, cx),
                    Err(err) => self.report_error(format!("播放喜欢歌曲失败：{err}"), cx),
                }
            }

            // =================================================================
            // MusicExplorationPanel
            // =================================================================
            CurationAction::ExplorationSetQuery(q) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.exploration_query = q;
                    cx.notify();
                });
                self.reload_exploration(cx);
            }
            CurationAction::ExplorationSetKind(kind) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.exploration_kind = kind;
                    cx.notify();
                });
                self.reload_exploration(cx);
            }
            CurationAction::ExplorationToggleScope => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.exploration_library_only =
                        !lp.model.curation.exploration_library_only;
                    cx.notify();
                });
                self.reload_exploration(cx);
            }
            CurationAction::ExplorationSelectEntity(entity_id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let (prev_id, dir, role) = {
                    let c = &self.local_pages.read(cx).model.curation;
                    (
                        c.exploration_selected.as_ref().map(|d| d.id.clone()),
                        c.effective_exploration_direction().to_string(),
                        c.effective_exploration_role().to_string(),
                    )
                };
                let detail = load_exploration_detail(rt.app().db(), &entity_id, &dir, &role);
                self.local_pages.update(cx, |lp, cx| {
                    if let Some(prev) = prev_id
                        && prev != entity_id
                    {
                        lp.model.curation.exploration_history.push(prev);
                    }
                    lp.model.curation.exploration_selected = detail;
                    cx.notify();
                });
            }
            CurationAction::ExplorationBack => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let (prev_id, dir, role) = self.local_pages.update(cx, |lp, _| {
                    (
                        lp.model.curation.exploration_history.pop(),
                        lp.model
                            .curation
                            .effective_exploration_direction()
                            .to_string(),
                        lp.model.curation.effective_exploration_role().to_string(),
                    )
                });
                let detail = prev_id
                    .and_then(|id| load_exploration_detail(rt.app().db(), &id, &dir, &role));
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.exploration_selected = detail;
                    cx.notify();
                });
            }
            CurationAction::ExplorationSetRelationDirection(dir) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.exploration_relation_direction = dir;
                    cx.notify();
                });
                self.reload_exploration(cx);
            }
            CurationAction::ExplorationSetRelationRole(role) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.exploration_relation_role = role;
                    cx.notify();
                });
                self.reload_exploration(cx);
            }
            CurationAction::ExplorationPerfTitleDraft(draft) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.exploration_perf_title_draft = draft;
                    cx.notify();
                });
            }
            CurationAction::ExplorationSavePerformance { work_id, title } => {
                let trimmed = title.trim();
                if trimmed.is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.status_notice = Some("请输入演绎场次名称".into());
                        cx.notify();
                    });
                    return;
                }
                if let Some(rt) = self.runtime.clone() {
                    match ExplorationService::new(rt.app().db().clone()).save_performance(
                        &work_id,
                        None,
                        trimmed,
                        &[],
                    ) {
                        Ok(_) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.exploration_perf_title_draft.clear();
                                lp.model.curation.status_notice =
                                    Some(format!("已保存演绎场次「{trimmed}」"));
                                cx.notify();
                            });
                            self.reload_exploration(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.status_notice = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::ExplorationDeletePerformance(perf_id) => {
                if let Some(rt) = self.runtime.clone() {
                    let _ = ExplorationService::new(rt.app().db().clone())
                        .delete_performance(&perf_id);
                    self.reload_exploration(cx);
                }
            }

            // =================================================================
            // GenreWorkspacePanel
            // =================================================================
            CurationAction::GenreToggleWorkspace => {
                self.local_pages.update(cx, |lp,cx| {lp.model.curation.genre_workspace_open=!lp.model.curation.genre_workspace_open;lp.model.curation.genre_error=None;
                    if !lp.model.curation.genre_workspace_open&&let Some(p)=&lp.genre_workspace{p.update(cx,|v,cx|v.unmount(cx));}cx.notify();});
            }
            CurationAction::GenreCustomToggle=>self.local_pages.update(cx,|lp,cx|{lp.genre_custom_open=!lp.genre_custom_open;cx.notify();}),
            CurationAction::GenreCustomDraft(v)=>self.local_pages.update(cx,|lp,cx|{lp.genre_custom_draft=v;cx.notify();}),
            CurationAction::GenreCustomAdd(name)=>{let close=name.is_none();let name=name.unwrap_or_else(||self.local_pages.read(cx).genre_custom_draft.clone());self.custom_genre(true,name,close,cx);}
            CurationAction::GenreCustomRemove(name)=>self.custom_genre(false,name,false,cx),
            CurationAction::GenreNewNameDraft(draft) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.genre_new_name = draft;
                    lp.model.curation.genre_error = None;
                    cx.notify();
                });
            }
            CurationAction::GenreNewNameEnDraft(draft) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.genre_new_name_en = draft;
                    cx.notify();
                });
            }
            CurationAction::GenreNewParentDraft(parent_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.genre_new_parent_id = parent_id;
                    cx.notify();
                });
            }
            CurationAction::GenreCreate => {
                let (name, name_en, parent_id) = {
                    let c = &self.local_pages.read(cx).model.curation;
                    (
                        c.genre_new_name.clone(),
                        c.genre_new_name_en.clone(),
                        c.genre_new_parent_id.clone(),
                    )
                };
                if name.trim().is_empty() {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.genre_error = Some("流派名称不能为空".into());
                        cx.notify();
                    });
                    return;
                }
                if let Some(rt) = self.runtime.clone() {
                    let parents: Vec<String> = parent_id.into_iter().collect();
                    match GenresService::new(rt.app().db().clone()).create_genre(
                        &name,
                        &name_en,
                        "",
                        &parents,
                    ) {
                        Ok(node) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_new_name.clear();
                                lp.model.curation.genre_new_name_en.clear();
                                lp.model.curation.genre_selected_id = Some(node.id);
                                lp.model.curation.genre_error = None;
                                lp.model.curation.genre_workspace_open = true;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::GenreSelectNode(opt_id) => {
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.genre_selected_id = opt_id;
                    lp.model.curation.genre_error = None;
                    cx.notify();
                });
            }
            CurationAction::GenreReparent {
                child_id,
                parent_id,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    match GenresService::new(rt.app().db().clone())
                        .set_genre_parent(&child_id, parent_id.as_deref())
                    {
                        Ok(_) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::GenreDelete { id, replacement_id } => {
                if let Some(rt) = self.runtime.clone() {
                    match GenresService::new(rt.app().db().clone())
                        .delete_genre(&id, replacement_id.as_deref())
                    {
                        Ok(_) => {
                            self.local_pages.update(cx, |lp, cx| {
                                if lp.model.curation.genre_selected_id.as_deref()
                                    == Some(id.as_str())
                                {
                                    lp.model.curation.genre_selected_id = None;
                                }
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::GenreMerge {
                source_id,
                target_id,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    match GenresService::new(rt.app().db().clone())
                        .merge_genres(&source_id, &target_id)
                    {
                        Ok(target) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_selected_id = Some(target.id);
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::GenreMapAlias {
                provider,
                raw_value,
                genre_id,
                ignored,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    match GenresService::new(rt.app().db().clone()).map_scoped_alias(
                        &provider,
                        &raw_value,
                        genre_id.as_deref(),
                        ignored,
                    ) {
                        Ok(_) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::GenreCreateAndMap {
                provider,
                raw_value,
                name,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    match GenresService::new(rt.app().db().clone())
                        .create_and_map_alias(&provider, &raw_value, &name, "", None)
                    {
                        Ok(node) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_selected_id = Some(node.id);
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::GenreInspectTarget {
                target_kind,
                target_id,
            } => {
                if let Some(rt) = self.runtime.clone() {
                    let db = rt.app().db();
                    let title = if target_kind == "source" {
                        get_track_by_id(db, &target_id)
                            .ok()
                            .flatten()
                            .map(|t| t.title)
                            .unwrap_or_else(|| target_id.clone())
                    } else {
                        target_id.clone()
                    };
                    match GenresService::new(db.clone())
                        .get_target_evidence(&target_kind, &target_id)
                    {
                        Ok((evidence, selection)) => {
                            let ev_rows = evidence
                                .into_iter()
                                .map(|e| (e.origin, e.provider, e.values_json))
                                .collect();
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_workspace_open = true;
                                lp.model.curation.genre_override_target_id = Some(target_id);
                                lp.model.curation.genre_override_target_title = title;
                                lp.model.curation.genre_override_evidence = ev_rows;
                                lp.model.curation.genre_override_selected_ids = selection.genre_ids;
                                lp.model.curation.genre_override_is_manual = selection.overridden;
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }
            CurationAction::GenreToggleOverrideGenre(genre_id) => {
                let (opt_target, mut next_ids) = {
                    let c = &self.local_pages.read(cx).model.curation;
                    (
                        c.genre_override_target_id.clone(),
                        c.genre_override_selected_ids.clone(),
                    )
                };
                if let Some(pos) = next_ids.iter().position(|id| id == &genre_id) {
                    next_ids.remove(pos);
                } else {
                    next_ids.push(genre_id);
                }
                if let Some(rt) = self.runtime.clone()
                    && let Some(target_id) = opt_target
                {
                    match GenresService::new(rt.app().db().clone()).set_target_override(
                        "source",
                        &target_id,
                        Some(&next_ids),
                    ) {
                        Ok(sel) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_override_selected_ids = sel.genre_ids;
                                lp.model.curation.genre_override_is_manual = sel.overridden;
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                } else {
                    self.local_pages.update(cx, |lp, cx| {
                        lp.model.curation.genre_override_selected_ids = next_ids;
                        cx.notify();
                    });
                }
            }
            CurationAction::GenreClearOverride => {
                let opt_target = self
                    .local_pages
                    .read(cx)
                    .model
                    .curation
                    .genre_override_target_id
                    .clone();
                if let Some(rt) = self.runtime.clone()
                    && let Some(target_id) = opt_target
                {
                    match GenresService::new(rt.app().db().clone()).set_target_override(
                        "source",
                        &target_id,
                        None,
                    ) {
                        Ok(sel) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_override_selected_ids = sel.genre_ids;
                                lp.model.curation.genre_override_is_manual = sel.overridden;
                                lp.model.curation.genre_error = None;
                                cx.notify();
                            });
                            self.reload_genres_state(cx);
                        }
                        Err(err) => {
                            self.local_pages.update(cx, |lp, cx| {
                                lp.model.curation.genre_error = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    }
                }
            }

            // =================================================================
            // Inline MusicVersions
            // =================================================================
            CurationAction::VersionsSetScope(scope) => {
                let groups = self
                    .runtime
                    .as_ref()
                    .map(|rt| load_versions_groups(rt.app().db(), &scope))
                    .unwrap_or_default();
                self.local_pages.update(cx, |lp, cx| {
                    lp.model.curation.versions_scope = scope;
                    lp.model.curation.versions_groups = groups;
                    cx.notify();
                });
            }
        }
    }

    fn dispatch_deduped_import_command(
        &mut self,
        cmd: ImportDialogCommand,
        cx: &mut Context<Self>,
    ) {
        let removed_pending = self.dialogs_host.update(cx, |dh, _| {
            if let Some(pos) = dh
                .model
                .import_dialog
                .pending_commands
                .iter()
                .position(|c| *c == cmd)
            {
                dh.model.import_dialog.pending_commands.remove(pos);
                true
            } else {
                false
            }
        });
        if removed_pending {
            self.local_domain.curation.suppressed_import_confirms = self
                .local_domain
                .curation
                .suppressed_import_confirms
                .saturating_add(1);
            self.execute_import_command(cmd, cx);
            return;
        }
        // If an earlier `ConfirmModal(Import)` in the same 50ms tick already stole & executed
        // this exact command from `pending_commands`, suppress the paired confirm and skip
        // duplicate execution cleanly.
        if let Some(pos) = self
            .local_domain
            .curation
            .executed_import_commands
            .iter()
            .position(|c| *c == cmd)
        {
            self.local_domain
                .curation
                .executed_import_commands
                .remove(pos);
            self.local_domain.curation.suppressed_import_confirms = self
                .local_domain
                .curation
                .suppressed_import_confirms
                .saturating_add(1);
            return;
        }
        self.execute_import_command(cmd, cx);
    }

    pub(super) fn handle_curation_dialog_action(
        &mut self,
        action: CurationDialogAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            CurationDialogAction::Metadata {provider,track,generation,edit} => {
                self.handle_track_metadata(provider,track,generation,edit,cx);
            }
            CurationDialogAction::Personal{provider,track,entity,edit}=>{
                self.handle_recording_personal(provider,track,entity,edit,cx);
            }
            CurationDialogAction::Recording{provider,track,entity,edit}=>{
                let Some(rt)=self.runtime.clone() else {return};
                let changed=self.dialogs_host.update(cx,|host,cx|{
                    if host.model.active_dialog!=Some(DialogKind::TrackInfo){return false}
                    let ti=&mut host.model.track_info;
                    let s=&ti.recording.selection;
                    if s.provider!=provider || s.track!=track || s.detail.as_ref().map(|d|&d.entity_id)!=entity.as_ref(){return false}
                    let wrote=ti.recording.apply(rt.app().db(),edit,now_epoch_ms());
                    ti.rating_steps=ti.recording.saved();
                    cx.notify();wrote
                });
                self.sync_recording_personal(cx);
                if changed {self.refresh_library_preserving_selection(cx);}
            }
            CurationDialogAction::SelectTab(tab) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.track_info.active_tab = tab.min(2);
                    cx.notify();
                });
            }
            CurationDialogAction::UpdateDraft(ed) => {
                self.dialogs_host.update(cx, |dh, cx| {
                    if dh.model.active_dialog != Some(DialogKind::TrackInfo) || dh.model.track_editor.track_id != ed.track_id {return;}
                    dh.model.track_editor = ed;
                    cx.notify();
                });
            }
            CurationDialogAction::SaveTrackTags(ed) => {
                let dm = &self.dialogs_host.read(cx).model;
                if dm.active_dialog != Some(DialogKind::TrackInfo) || dm.track_editor.track_id != ed.track_id {
                    return;
                }
                self.dialogs_host.update(cx, |dh, cx| {
                    dh.model.track_editor = ed;
                    dh.model.track_info.pending_commands.clear();
                    cx.notify();
                });
                self.save_track_info_tags(cx);
            }
            CurationDialogAction::ToggleFolderWatch(folder) => {
                let _ = folder;
                self.dialogs_host.update(cx, |_dh, cx| {
                    cx.notify();
                });
            }
            CurationDialogAction::PickImportFolder => {
                self.dispatch_deduped_import_command(ImportDialogCommand::PickFolder, cx);
            }
            CurationDialogAction::RemoveImportFolder(path) => {
                self.dispatch_deduped_import_command(ImportDialogCommand::RemoveFolder(path), cx);
            }
            CurationDialogAction::ToggleMetadataAutoEnrich(enabled) => {
                self.dispatch_deduped_import_command(
                    ImportDialogCommand::ToggleAutoEnrich(enabled),
                    cx,
                );
            }
            CurationDialogAction::RestoreExclusion(path) => {
                self.dispatch_deduped_import_command(
                    ImportDialogCommand::RestoreExclusion(path),
                    cx,
                );
            }
            CurationDialogAction::ClearExclusions => {
                self.dispatch_deduped_import_command(ImportDialogCommand::ClearExclusions, cx);
            }
        }
    }

    pub(super) fn handle_rate_track(
        &mut self,
        track_id: String,
        steps: Option<u8>,
        token: Option<twilight_core::twilight_db::music_ratings::RatingToken>,
        cx: &mut Context<Self>,
    ) {
        if let Some(s) = steps
            && !(1..=10).contains(&s)
        {
            self.report_error("评分必须为 0.5 到 5.0 星（1–10 步）".into(), cx);
            return;
        }
        if self.is_tour_mode {
            let stars = steps.map_or(0, |s| s / 2);
            self.local_pages.update(cx, |lp, cx| {
                for list in [
                    &mut lp.model.tracks,
                    &mut lp.model.recent_tracks,
                    &mut lp.model.added_tracks,
                ] {
                    if let Some(tr) = list.iter_mut().find(|t| t.id == track_id) {
                        tr.rating = stars;
                        tr.rating_steps = steps;
                    }
                }
                lp.model.content_revision = lp.model.content_revision.saturating_add(1);
                cx.notify();
            });
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            self.report_error("曲库服务尚未就绪".into(), cx);
            return;
        };
        let queue = self.event_queue.clone();
        let tid = track_id.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                RatingsService::new(runtime.app().db().clone()).set_track_rating(
                    &tid,
                    token.as_ref(),
                    steps,
                    now_epoch_ms(),
                )
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::TrackRated { track_id, result }),
            );
        })
        .detach();
    }

    pub(super) fn handle_metadata_setup_choice(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.is_tour_mode {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.active_dialog = None;
                cx.notify();
            });
            return;
        }
        let Some(runtime) = self.runtime.clone() else {
            self.dialogs_host.update(cx, |dh, cx| {
                dh.model.active_dialog = None;
                cx.notify();
            });
            return;
        };
        if self.dialogs_host.read(cx).model.metadata_consent.saving {
            return;
        }
        self.dialogs_host.update(cx, |dh, cx| {
            dh.model.metadata_consent.saving = true;
            dh.model.metadata_consent.error.clear();
            cx.notify();
        });
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = runtime
                .choose_metadata_setup(enabled)
                .await
                .map_err(|e| e.to_string());
            push_event(
                &queue,
                AppEvent::LocalDomainEvent(Event::MetadataSetupSaved(result)),
            );
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_focus_ast_handles_all_leaf_kinds_groups_and_negation() {
        let rules = vec![
            FocusRuleDraft {
                id: 1,
                group_combinator: None,
                negated: false,
                kind: "rating".into(),
                op: "gte".into(),
                value: "8".into(),
                value2: String::new(),
            },
            FocusRuleDraft {
                id: 2,
                group_combinator: None,
                negated: true,
                kind: "preference".into(),
                op: "is".into(),
                value: "ban".into(),
                value2: String::new(),
            },
            FocusRuleDraft {
                id: 3,
                group_combinator: Some("any".into()),
                negated: false,
                kind: "genre".into(),
                op: "is".into(),
                value: "Rock".into(),
                value2: String::new(),
            },
            FocusRuleDraft {
                id: 4,
                group_combinator: Some("any".into()),
                negated: false,
                kind: "genre".into(),
                op: "is".into(),
                value: "Electronic".into(),
                value2: String::new(),
            },
        ];
        let ast = build_focus_ast("all", &rules).expect("valid Focus AST");
        match &ast {
            FocusNode::All { children } => {
                assert_eq!(children.len(), 3);
                assert!(matches!(
                    children[0],
                    FocusNode::Rating {
                        min_steps: Some(8),
                        max_steps: None
                    }
                ));
                assert!(matches!(children[1], FocusNode::Not { .. }));
                assert!(matches!(children[2], FocusNode::Any { .. }));
            }
            other => panic!("expected All root, got {other:?}"),
        }

        // Roundtrip AST -> drafts -> AST preserves logical structure
        let mut next_id = 0;
        let (comb, roundtrip_rules) = focus_ast_to_drafts(&ast, &mut next_id);
        assert_eq!(comb, "all");
        assert_eq!(roundtrip_rules.len(), 4);
        let ast2 = build_focus_ast(&comb, &roundtrip_rules).expect("roundtrip AST");
        assert_eq!(ast, ast2);
    }

    #[test]
    fn build_focus_ast_handles_contradictory_rating_and_all_11_kinds() {
        let rules = vec![
            FocusRuleDraft {
                id: 1,
                kind: "genre".into(),
                op: "is".into(),
                value: "Rock".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 2,
                kind: "tag".into(),
                op: "is".into(),
                value: "tag-1".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 3,
                kind: "rating".into(),
                op: "between".into(),
                value: "9".into(),
                value2: "4".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 4,
                kind: "preference".into(),
                op: "is".into(),
                value: "favorite".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 5,
                kind: "auto_blocked".into(),
                op: "is".into(),
                value: "false".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 6,
                kind: "year".into(),
                op: "between".into(),
                value: "2020".into(),
                value2: "2025".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 7,
                kind: "source".into(),
                op: "is".into(),
                value: "flac".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 8,
                kind: "last_played".into(),
                op: "withinDays".into(),
                value: "14".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 9,
                kind: "not_played_within".into(),
                op: "beforeDays".into(),
                value: "30".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 10,
                kind: "classification".into(),
                op: "is".into(),
                value: "mood:calm".into(),
                ..Default::default()
            },
            FocusRuleDraft {
                id: 11,
                kind: "text".into(),
                op: "contains".into(),
                value: "echo".into(),
                ..Default::default()
            },
        ];
        let ast = build_focus_ast("all", &rules).expect("all 11 kinds compile");
        match ast {
            FocusNode::All { children } => assert_eq!(children.len(), 11),
            other => panic!("expected 11 children, got {other:?}"),
        }
    }

    #[test]
    fn build_focus_play_ast_auto_excludes_blocked_unless_explicitly_requested() {
        // Empty rules -> auto-exclude AutomaticPlaybackBlocked
        assert_eq!(
            build_focus_play_ast("all", &[]),
            Some(FocusNode::AutomaticPlaybackBlocked { blocked: false })
        );

        // Regular genre rule -> AND with AutomaticPlaybackBlocked { blocked: false }
        let normal = vec![FocusRuleDraft {
            id: 1,
            kind: "genre".into(),
            op: "is".into(),
            value: "Rock".into(),
            ..Default::default()
        }];
        assert_eq!(
            build_focus_play_ast("all", &normal),
            Some(FocusNode::All {
                children: vec![
                    FocusNode::Genre {
                        genre_id: "Rock".into()
                    },
                    FocusNode::AutomaticPlaybackBlocked { blocked: false },
                ],
            })
        );

        // Explicit `preference == "ban"` rule -> do NOT inject auto-exclusion
        let explicit_ban = vec![FocusRuleDraft {
            id: 2,
            kind: "preference".into(),
            op: "is".into(),
            value: "ban".into(),
            ..Default::default()
        }];
        assert_eq!(
            build_focus_play_ast("all", &explicit_ban),
            Some(FocusNode::Preference {
                state: "ban".into()
            })
        );

        // Explicit `auto_blocked` rule -> do NOT inject auto-exclusion
        let explicit_blocked = vec![FocusRuleDraft {
            id: 3,
            kind: "auto_blocked".into(),
            op: "is".into(),
            value: "true".into(),
            ..Default::default()
        }];
        assert_eq!(
            build_focus_play_ast("all", &explicit_blocked),
            Some(FocusNode::AutomaticPlaybackBlocked { blocked: true })
        );
    }
}
