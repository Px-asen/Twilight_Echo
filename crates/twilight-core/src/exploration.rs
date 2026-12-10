//! Music exploration graph, structured 12-role track credits, and multi-source picker domain
//! service wrapping `twilight_db::exploration_store`.

use twilight_db::TwilightDb;
pub use twilight_db::exploration_store::{
    CANONICAL_CREDIT_ROLES, ExplorationDetail, ExplorationEntity, ExplorationItem, ExplorationKind,
    ExplorationPage, ExplorationReference, ExplorationRelation, ExplorationRelationKind,
    ExplorationRelationsPage, ExplorationState, ExplorationToken, TrackCreditEntry,
    TrackSourceOption, credit_role_label, normalize_credit_role,
};
use twilight_db::exploration_store::{
    delete_performance, delete_track_credit, get_detail, get_state, list_participation,
    list_relations, list_track_credits, list_track_sources, lookup_reference, query_entities,
    save_performance, save_track_credit,
};

use crate::CoreResult;

#[derive(Clone)]
pub struct ExplorationService {
    db: TwilightDb,
}

impl ExplorationService {
    pub fn new(db: TwilightDb) -> Self {
        Self { db }
    }

    pub fn state(&self) -> CoreResult<ExplorationState> {
        Ok(get_state(&self.db)?)
    }

    pub fn query_entities(
        &self,
        kind: Option<ExplorationKind>,
        query: &str,
        library_only: bool,
        offset: usize,
        limit: usize,
    ) -> CoreResult<ExplorationPage> {
        Ok(query_entities(
            &self.db,
            kind,
            query,
            library_only,
            offset,
            limit,
        )?)
    }

    pub fn get_detail(&self, entity_id: &str) -> CoreResult<ExplorationDetail> {
        Ok(get_detail(&self.db, entity_id)?)
    }

    pub fn lookup_reference(
        &self,
        provider: &str,
        id_type: &str,
        value: &str,
    ) -> CoreResult<Option<ExplorationItem>> {
        Ok(lookup_reference(&self.db, provider, id_type, value)?)
    }

    pub fn list_relations(
        &self,
        entity_id: &str,
        direction: &str,
        kind: Option<ExplorationRelationKind>,
        role_filter: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> CoreResult<ExplorationRelationsPage> {
        Ok(list_relations(
            &self.db,
            entity_id,
            direction,
            kind,
            role_filter,
            offset,
            limit,
        )?)
    }

    pub fn list_participation(
        &self,
        entity_id: &str,
        offset: usize,
        limit: usize,
    ) -> CoreResult<ExplorationPage> {
        Ok(list_participation(&self.db, entity_id, offset, limit)?)
    }

    pub fn save_performance(
        &self,
        work_id: &str,
        performance_id: Option<&str>,
        title: &str,
        recording_ids: &[String],
    ) -> CoreResult<ExplorationItem> {
        Ok(save_performance(
            &self.db,
            work_id,
            performance_id,
            title,
            recording_ids,
        )?)
    }

    pub fn delete_performance(&self, performance_id: &str) -> CoreResult<bool> {
        Ok(delete_performance(&self.db, performance_id)?)
    }

    pub fn list_track_credits(&self, track_id: &str) -> CoreResult<Vec<TrackCreditEntry>> {
        Ok(list_track_credits(&self.db, track_id)?)
    }

    pub fn save_track_credit(
        &self,
        track_id: &str,
        role: &str,
        person_name: &str,
        attributes: &[String],
    ) -> CoreResult<TrackCreditEntry> {
        Ok(save_track_credit(
            &self.db,
            track_id,
            role,
            person_name,
            attributes,
        )?)
    }

    pub fn delete_track_credit(
        &self,
        track_id: &str,
        ord: i64,
        role: &str,
    ) -> CoreResult<bool> {
        Ok(delete_track_credit(&self.db, track_id, ord, role)?)
    }

    pub fn list_track_sources(&self, track_id: &str) -> CoreResult<Vec<TrackSourceOption>> {
        Ok(list_track_sources(&self.db, track_id)?)
    }
}
