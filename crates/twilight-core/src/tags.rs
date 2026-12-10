//! Personal tags domain service wrapping `twilight_db::music_tags`.

use std::collections::HashMap;

use twilight_db::TwilightDb;
use twilight_db::music_tags::{
    Mutation, Query, Snapshot, Tag, Token, apply, apply_for_view, assign_tracks_to_tag,
    create_tag_local, current_token, delete_tag_local, list_all_tags, list_tags_for_track,
    list_track_ids_for_tag, list_track_tag_ids_map, merge_tags, rename_tag_local, set_tag_color,
    snapshot, snapshot_for_album,
};

use crate::CoreResult;

#[derive(Clone)]
pub struct TagsService {
    db: TwilightDb,
}

impl TagsService {
    pub fn new(db: TwilightDb) -> Self {
        Self { db }
    }

    pub fn token(&self) -> CoreResult<Token> {
        Ok(current_token(&self.db)?)
    }

    pub fn snapshot(
        &self,
        entity_id: &str,
        query: &Query,
        expected: Option<&Token>,
    ) -> CoreResult<Snapshot> {
        Ok(snapshot(&self.db, entity_id, query, expected)?)
    }

    pub fn snapshot_for_album(
        &self,
        entity_id: &str,
        query: &Query,
        expected: Option<&Token>,
        members: &[String],
        library_revision: i64,
    ) -> CoreResult<Snapshot> {
        Ok(snapshot_for_album(
            &self.db,
            entity_id,
            query,
            expected,
            members,
            library_revision,
        )?)
    }

    pub fn apply(&self, entity_id: &str, mutation: &Mutation) -> CoreResult<Option<Tag>> {
        Ok(apply(&self.db, entity_id, mutation)?)
    }

    pub fn apply_for_view(
        &self,
        entity_id: &str,
        mutation: &Mutation,
        observed: Option<Token>,
    ) -> CoreResult<Option<Tag>> {
        Ok(apply_for_view(&self.db, entity_id, mutation, observed)?)
    }

    pub fn list_all_tags(&self) -> CoreResult<Vec<Tag>> {
        Ok(list_all_tags(&self.db)?)
    }

    pub fn create_tag(&self, name: &str, color: Option<&str>) -> CoreResult<Tag> {
        Ok(create_tag_local(&self.db, name, color)?)
    }

    pub fn rename_tag(
        &self,
        id: &str,
        name: &str,
        expected_name_revision: Option<i64>,
    ) -> CoreResult<Tag> {
        Ok(rename_tag_local(&self.db, id, name, expected_name_revision)?)
    }

    pub fn set_tag_color(&self, id: &str, color: Option<&str>) -> CoreResult<Tag> {
        Ok(set_tag_color(&self.db, id, color)?)
    }

    pub fn delete_tag(&self, id: &str) -> CoreResult<bool> {
        Ok(delete_tag_local(&self.db, id)?)
    }

    pub fn merge_tags(&self, source_id: &str, target_id: &str) -> CoreResult<Tag> {
        Ok(merge_tags(&self.db, source_id, target_id)?)
    }

    pub fn assign_tracks(
        &self,
        tag_id: &str,
        track_ids: &[String],
        present: bool,
    ) -> CoreResult<usize> {
        Ok(assign_tracks_to_tag(&self.db, tag_id, track_ids, present)?)
    }

    pub fn list_track_ids_for_tag(&self, tag_id: &str) -> CoreResult<Vec<String>> {
        Ok(list_track_ids_for_tag(&self.db, tag_id)?)
    }

    pub fn list_tags_for_track(&self, track_id: &str) -> CoreResult<Vec<Tag>> {
        Ok(list_tags_for_track(&self.db, track_id)?)
    }

    pub fn list_track_tag_ids_map(
        &self,
        track_ids: &[String],
    ) -> CoreResult<HashMap<String, Vec<String>>> {
        Ok(list_track_tag_ids_map(&self.db, track_ids)?)
    }
}
