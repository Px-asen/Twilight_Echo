//! Genre hierarchy, mapping, evidence & override domain service wrapping `twilight_db::genre_store`.

use twilight_db::TwilightDb;
pub use twilight_db::genre_store::{
    GenreEvidenceItem, GenreNode, GenrePage, GenreSelection, GenreTarget, GenreUnmappedItem,
};
use twilight_db::genre_store::{
    create_and_map_alias, create_genre, delete_genre, get_target_evidence, list_tree,
    list_unmapped, map_scoped_alias, merge_genres, resolve_track_ids_for_genre, set_genre_parent,
    set_target_override, update_genre,
};
use twilight_db::personal::{add_genre_edge, resolve_genre_descendants, seed_builtin_genres};

use crate::CoreResult;

#[derive(Clone)]
pub struct GenresService {
    db: TwilightDb,
}

impl GenresService {
    pub fn new(db: TwilightDb) -> Self {
        Self { db }
    }

    pub fn seed_builtins(&self) -> CoreResult<()> {
        Ok(seed_builtin_genres(&self.db)?)
    }

    pub fn tree(&self) -> CoreResult<Vec<GenreNode>> {
        Ok(list_tree(&self.db)?)
    }

    pub fn unmapped(&self) -> CoreResult<Vec<GenreUnmappedItem>> {
        Ok(list_unmapped(&self.db)?)
    }

    pub fn add_edge(&self, parent_genre_id: &str, child_genre_id: &str) -> CoreResult<()> {
        Ok(add_genre_edge(&self.db, parent_genre_id, child_genre_id)?)
    }

    pub fn descendants(&self, genre_id: &str) -> CoreResult<Vec<String>> {
        Ok(resolve_genre_descendants(&self.db, genre_id)?)
    }

    pub fn create_genre(
        &self,
        name: &str,
        name_en: &str,
        description: &str,
        parent_ids: &[String],
    ) -> CoreResult<GenreNode> {
        Ok(create_genre(&self.db, name, name_en, description, parent_ids)?)
    }

    pub fn update_genre(
        &self,
        id: &str,
        name: &str,
        name_en: &str,
        description: &str,
        parent_ids: Option<&[String]>,
    ) -> CoreResult<GenreNode> {
        Ok(update_genre(
            &self.db,
            id,
            name,
            name_en,
            description,
            parent_ids,
        )?)
    }

    pub fn set_genre_parent(
        &self,
        child_id: &str,
        parent_id: Option<&str>,
    ) -> CoreResult<GenreNode> {
        Ok(set_genre_parent(&self.db, child_id, parent_id)?)
    }

    pub fn delete_genre(&self, id: &str, replacement_id: Option<&str>) -> CoreResult<bool> {
        Ok(delete_genre(&self.db, id, replacement_id)?)
    }

    pub fn merge_genres(&self, source_id: &str, target_id: &str) -> CoreResult<GenreNode> {
        Ok(merge_genres(&self.db, source_id, target_id)?)
    }

    pub fn map_scoped_alias(
        &self,
        provider: &str,
        raw_value: &str,
        genre_id: Option<&str>,
        ignored: bool,
    ) -> CoreResult<GenreUnmappedItem> {
        Ok(map_scoped_alias(
            &self.db,
            provider,
            raw_value,
            genre_id,
            ignored,
        )?)
    }

    pub fn create_and_map_alias(
        &self,
        provider: &str,
        raw_value: &str,
        name: &str,
        name_en: &str,
        parent_id: Option<&str>,
    ) -> CoreResult<GenreNode> {
        Ok(create_and_map_alias(
            &self.db,
            provider,
            raw_value,
            name,
            name_en,
            parent_id,
        )?)
    }

    pub fn get_target_evidence(
        &self,
        target_kind: &str,
        target_id: &str,
    ) -> CoreResult<(Vec<GenreEvidenceItem>, GenreSelection)> {
        Ok(get_target_evidence(&self.db, target_kind, target_id)?)
    }

    pub fn set_target_override(
        &self,
        target_kind: &str,
        target_id: &str,
        genre_ids: Option<&[String]>,
    ) -> CoreResult<GenreSelection> {
        Ok(set_target_override(&self.db, target_kind, target_id, genre_ids)?)
    }

    pub fn resolve_track_ids_for_genre(
        &self,
        genre_id_or_name: &str,
        include_descendants: bool,
    ) -> CoreResult<Vec<String>> {
        Ok(resolve_track_ids_for_genre(
            &self.db,
            genre_id_or_name,
            include_descendants,
        )?)
    }
}
