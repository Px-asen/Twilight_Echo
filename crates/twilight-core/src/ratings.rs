//! Half-star track/recording/release rating service wrapping `twilight_db::music_ratings`
//! and personal preferences service wrapping `twilight_db::music_preferences`.

use twilight_db::music_preferences::{
    self as db_prefs, PersonalPreferenceItem, PreferenceDetail, PreferenceHistoryPage,
    PreferenceToken, PreferenceValue,
};
use twilight_db::music_ratings::{
    PersonalRatedItem, RatingDetail, RatingHistoryPage, RatingToken, ReleaseTarget,
    album_release_targets, detail, history, history_at, list_rated_items, local_track_detail,
    recording_detail, recording_history, set, set_for_album, set_local_track_rating, set_recording,
    set_track_rating, track_detail, track_history,
};
use twilight_db::{PreferenceState, TwilightDb};

use crate::CoreResult;

#[derive(Clone)]
pub struct RatingsService {
    db: TwilightDb,
}

impl RatingsService {
    pub fn new(db: TwilightDb) -> Self {
        Self { db }
    }

    pub fn track_detail(&self, track_id: &str) -> CoreResult<RatingDetail> {
        Ok(track_detail(&self.db, track_id)?)
    }

    pub fn local_track_detail(&self, track_id: &str) -> CoreResult<RatingDetail> {
        Ok(local_track_detail(&self.db, track_id)?)
    }

    pub fn set_track_rating(
        &self,
        track_id: &str,
        expected_token: Option<&RatingToken>,
        steps: Option<u8>,
        now_ms: i64,
    ) -> CoreResult<RatingDetail> {
        Ok(set_track_rating(
            &self.db,
            track_id,
            expected_token,
            steps.map(i64::from),
            now_ms,
        )?)
    }

    pub fn set_local_track_rating(
        &self,
        track_id: &str,
        expected_token: Option<&RatingToken>,
        steps: Option<u8>,
        now_ms: i64,
    ) -> CoreResult<RatingDetail> {
        Ok(set_local_track_rating(
            &self.db,
            track_id,
            expected_token,
            steps.map(i64::from),
            now_ms,
        )?)
    }

    pub fn list_rated_items(
        &self,
        min_steps: Option<u8>,
        kind_filter: Option<&str>,
        sort: &str,
        offset: usize,
        limit: usize,
    ) -> CoreResult<(usize, Vec<PersonalRatedItem>)> {
        Ok(list_rated_items(
            &self.db,
            min_steps.map(i64::from),
            kind_filter,
            sort,
            offset,
            limit,
        )?)
    }

    pub fn track_history(
        &self,
        track_id: &str,
        token: Option<&RatingToken>,
        offset: usize,
        limit: usize,
    ) -> CoreResult<RatingHistoryPage> {
        Ok(track_history(&self.db, track_id, token, offset, limit)?)
    }

    pub fn recording_detail(&self, recording_id: &str) -> CoreResult<RatingDetail> {
        Ok(recording_detail(&self.db, recording_id)?)
    }

    pub fn set_recording_rating(
        &self,
        recording_id: &str,
        token: &RatingToken,
        steps: Option<u8>,
        now_ms: i64,
    ) -> CoreResult<RatingDetail> {
        Ok(set_recording(
            &self.db,
            recording_id,
            token,
            steps.map(i64::from),
            now_ms,
        )?)
    }

    pub fn recording_history(
        &self,
        recording_id: &str,
        token: Option<&RatingToken>,
        offset: usize,
        limit: usize,
    ) -> CoreResult<RatingHistoryPage> {
        Ok(recording_history(
            &self.db,
            recording_id,
            token,
            offset,
            limit,
        )?)
    }

    pub fn release_detail(&self, release_id: &str) -> CoreResult<RatingDetail> {
        Ok(detail(&self.db, release_id)?)
    }

    pub fn set_release_rating(
        &self,
        release_id: &str,
        token: &RatingToken,
        steps: Option<u8>,
        now_ms: i64,
    ) -> CoreResult<RatingDetail> {
        Ok(set(&self.db, release_id, token, steps.map(i64::from), now_ms)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_album_release_rating(
        &self,
        release_id: &str,
        token: &RatingToken,
        steps: Option<u8>,
        now_ms: i64,
        expected_library_revision: i64,
        expected_catalog_revision: i64,
    ) -> CoreResult<RatingDetail> {
        Ok(set_for_album(
            &self.db,
            release_id,
            token,
            steps.map(i64::from),
            now_ms,
            expected_library_revision,
            expected_catalog_revision,
        )?)
    }

    pub fn album_release_targets(&self, local_member_ids: &[String]) -> CoreResult<Vec<ReleaseTarget>> {
        Ok(album_release_targets(&self.db, local_member_ids)?)
    }

    pub fn release_history(
        &self,
        release_id: &str,
        offset: usize,
        limit: usize,
    ) -> CoreResult<RatingHistoryPage> {
        Ok(history(&self.db, release_id, offset, limit)?)
    }

    pub fn release_history_at(
        &self,
        release_id: &str,
        token: &RatingToken,
        offset: usize,
        limit: usize,
    ) -> CoreResult<RatingHistoryPage> {
        Ok(history_at(&self.db, release_id, token, offset, limit)?)
    }
}

/// Personal preferences domain service wrapping track and release Favorite/Ban persistence.
#[derive(Clone)]
pub struct PreferencesService {
    db: TwilightDb,
}

impl PreferencesService {
    pub fn new(db: TwilightDb) -> Self {
        Self { db }
    }

    pub fn get_track_preference(&self, track_id: &str) -> CoreResult<PreferenceState> {
        Ok(db_prefs::get_track_preference(&self.db, track_id)?)
    }

    pub fn set_track_preference(
        &self,
        track_id: &str,
        state: PreferenceState,
        now_ms: i64,
    ) -> CoreResult<PreferenceValue> {
        Ok(db_prefs::set_track_preference(
            &self.db, track_id, state, now_ms,
        )?)
    }

    pub fn list_preference_items(
        &self,
        state_filter: Option<PreferenceState>,
        kind_filter: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> CoreResult<(usize, Vec<PersonalPreferenceItem>)> {
        Ok(db_prefs::list_preference_items(
            &self.db,
            state_filter,
            kind_filter,
            offset,
            limit,
        )?)
    }

    pub fn detail(&self, release_id: &str) -> CoreResult<PreferenceDetail> {
        Ok(db_prefs::detail(&self.db, release_id)?)
    }

    pub fn set(
        &self,
        release_id: &str,
        token: &PreferenceToken,
        state: PreferenceState,
        now_ms: i64,
    ) -> CoreResult<PreferenceDetail> {
        Ok(db_prefs::set(&self.db, release_id, token, state, now_ms)?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_for_album(
        &self,
        release_id: &str,
        token: &PreferenceToken,
        state: PreferenceState,
        now_ms: i64,
        expected_library_revision: i64,
        expected_catalog_revision: i64,
    ) -> CoreResult<PreferenceDetail> {
        Ok(db_prefs::set_for_album(
            &self.db,
            release_id,
            token,
            state,
            now_ms,
            expected_library_revision,
            expected_catalog_revision,
        )?)
    }

    pub fn history(
        &self,
        release_id: &str,
        offset: usize,
        limit: usize,
    ) -> CoreResult<PreferenceHistoryPage> {
        Ok(db_prefs::history(&self.db, release_id, offset, limit)?)
    }

    pub fn history_at(
        &self,
        release_id: &str,
        token: &PreferenceToken,
        offset: usize,
        limit: usize,
    ) -> CoreResult<PreferenceHistoryPage> {
        Ok(db_prefs::history_at(
            &self.db, release_id, token, offset, limit,
        )?)
    }
}
