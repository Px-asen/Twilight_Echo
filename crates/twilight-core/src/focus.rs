//! Focus query & preset domain service wrapping `twilight_db::focus_store`.

use twilight_db::TwilightDb;
pub use twilight_db::focus_store::{
    FocusEntityKind, FocusFacetBucket, FocusFacetsPage, FocusNode, FocusNumberFilter, FocusPage,
    FocusPageItem, FocusQuery, FocusSavedPreset, FocusScope, FocusSortField, FocusSourceFilter,
    FocusToken, normalize_focus_name,
};
use twilight_db::focus_store::{
    compute_focus_facets, delete_preset, evaluate_focus_query, evaluate_focus_track_ids,
    get_focus_state, list_presets, record_focus_history, rename_preset, save_preset_checked,
};

use crate::CoreResult;

#[derive(Clone)]
pub struct FocusService {
    db: TwilightDb,
}

impl FocusService {
    pub fn new(db: TwilightDb) -> Self {
        Self { db }
    }

    pub fn state(&self) -> CoreResult<FocusToken> {
        Ok(get_focus_state(&self.db)?)
    }

    pub fn query(&self, query: &FocusQuery) -> CoreResult<FocusPage> {
        Ok(evaluate_focus_query(&self.db, query)?)
    }

    pub fn matching_track_ids(&self, query: &FocusQuery) -> CoreResult<Vec<String>> {
        Ok(evaluate_focus_track_ids(&self.db, query)?)
    }

    pub fn facets(&self, query: &FocusQuery) -> CoreResult<FocusFacetsPage> {
        Ok(compute_focus_facets(&self.db, query)?)
    }

    pub fn record_history(&self, preset_id: Option<&str>, ast_json: &str) -> CoreResult<()> {
        Ok(record_focus_history(&self.db, preset_id, ast_json)?)
    }

    pub fn saved_list(&self) -> CoreResult<Vec<FocusSavedPreset>> {
        Ok(list_presets(&self.db)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn saved_save(
        &self,
        id: &str,
        name: &str,
        description: &str,
        ast_json: &str,
        sort_order: i64,
        is_pinned: bool,
        expected_query_revision: Option<i64>,
    ) -> CoreResult<FocusSavedPreset> {
        Ok(save_preset_checked(
            &self.db,
            id,
            name,
            description,
            ast_json,
            sort_order,
            is_pinned,
            expected_query_revision,
        )?)
    }

    pub fn saved_rename(
        &self,
        id: &str,
        new_name: &str,
        expected_name_revision: i64,
    ) -> CoreResult<FocusSavedPreset> {
        Ok(rename_preset(&self.db, id, new_name, expected_name_revision)?)
    }

    pub fn saved_delete(&self, id: &str, expected_query_revision: Option<i64>) -> CoreResult<bool> {
        Ok(delete_preset(&self.db, id, expected_query_revision)?)
    }
}
