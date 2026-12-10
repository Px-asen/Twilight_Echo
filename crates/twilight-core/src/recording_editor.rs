use crate::twilight_db::{
    DbError, DbResult, TwilightDb,
    music_ratings::{RatingHistoryPage, RecordingSelection, recording_history},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingEdit {
    Refresh,
    Targets(usize),
    Select(String),
    Draft(u8),
    Discard,
    Save,
    Set(Option<u8>),
    History(Option<usize>),
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingEditor {
    pub selection: RecordingSelection,
    pub draft: Option<u8>,
    pub clear_draft: bool,
    pub history: Option<RatingHistoryPage>,
    pub error: Option<String>,
    pub notice: Option<String>,
}
impl RecordingEditor {
    pub fn open(db: &TwilightDb, provider: &str, track: &str) -> Self {
        Self::open_for(db, provider, track, crate::i18n::AppLocale::ZhCn)
    }
    pub fn open_for(
        db: &TwilightDb,
        provider: &str,
        track: &str,
        locale: crate::i18n::AppLocale,
    ) -> Self {
        let mut state = Self {
            selection: RecordingSelection {
                provider: provider.into(),
                track: track.into(),
                ..Default::default()
            },
            ..Default::default()
        };
        state.apply_for(db, RecordingEdit::Refresh, 0, locale);
        state
    }
    pub fn saved(&self) -> Option<u8> {
        self.selection
            .detail
            .as_ref()?
            .value
            .as_ref()?
            .steps?
            .try_into()
            .ok()
    }
    pub fn ready(&self) -> bool {
        self.error.is_none() && self.selection.detail.is_some()
    }
    pub fn apply(&mut self, db: &TwilightDb, edit: RecordingEdit, now: i64) -> bool {
        self.apply_for(db, edit, now, crate::i18n::AppLocale::ZhCn)
    }
    pub fn apply_for(
        &mut self,
        db: &TwilightDb,
        edit: RecordingEdit,
        now: i64,
        locale: crate::i18n::AppLocale,
    ) -> bool {
        let res = self.try_apply(db, edit, now, locale);
        match res {
            Ok(wrote) => wrote,
            Err(e) => {
                self.error = Some(match locale {
                    crate::i18n::AppLocale::ZhCn => format!("{e}。请重新读取评分。"),
                    crate::i18n::AppLocale::EnUs => format!("{e}. Please reload the rating."),
                });
                self.notice = None;
                self.history = None;
                false
            }
        }
    }
    fn try_apply(
        &mut self,
        db: &TwilightDb,
        edit: RecordingEdit,
        now: i64,
        locale: crate::i18n::AppLocale,
    ) -> DbResult<bool> {
        use RecordingEdit::*;
        let scope = &self.selection;
        let selected = scope.detail.as_ref().map(|d| d.entity_id.clone());
        if matches!(edit, Refresh | Targets(_) | Select(_)) {
            let (pos, id) = match &edit {
                Targets(p) => (*p, None),
                Select(id) if scope.items.iter().any(|v| &v.entity_id == id) => {
                    (scope.offset, Some(id.clone()))
                }
                Select(_) => {
                    return Err(DbError::invalid_arg(crate::i18n::pick(
                        locale,
                        "录音已不在此页",
                        "Recording is no longer on this page",
                    )));
                }
                _ => (scope.offset, selected.clone()),
            };
            let new =
                RecordingSelection::read(db, &scope.provider, &scope.track, pos, id.as_deref())?;
            let same = selected.is_some()
                && new.detail.as_ref().map(|d| &d.entity_id) == selected.as_ref();
            if !same {
                self.draft = None;
                self.clear_draft = false;
            }
            self.selection = new;
            self.history = None;
            self.error = None;
            self.notice = None;
            return Ok(false);
        }
        if matches!(edit, Discard) {
            self.draft = None;
            self.clear_draft = false;
            return Ok(false);
        }
        if !self.ready() {
            return Ok(false);
        }
        match edit {
            Draft(n) if (1..=10).contains(&n) => {
                self.draft = Some(n);
                self.clear_draft = false;
                self.notice = None;
            }
            Set(_) | Save => {
                let next = match edit {
                    Set(n) => n,
                    Save if self.draft.is_some() || self.clear_draft => self.draft,
                    _ => return Ok(false),
                };
                if next == self.saved() {
                    return Ok(false);
                }
                self.draft = next;
                self.clear_draft = next.is_none();
                let receipt = self.selection.save(db, next.map(i64::from), now)?;
                self.draft = None;
                self.clear_draft = false;
                self.selection = RecordingSelection::read(
                    db,
                    &scope.provider,
                    &scope.track,
                    scope.offset,
                    Some(&receipt.entity_id),
                )?;
                self.notice = Some(
                    if next.is_some() {
                        crate::i18n::pick(locale, "评分已保存", "Rating saved")
                    } else {
                        crate::i18n::pick(locale, "评分已清除", "Rating cleared")
                    }
                    .into(),
                );
                if self.history.is_some() {
                    self.load_history(db, 0, locale)?;
                }
                return Ok(true);
            }
            History(Some(p)) => self.load_history(db, p, locale)?,
            History(None) => {
                self.history = None;
            }
            _ => {}
        }
        Ok(false)
    }
    fn load_history(
        &mut self,
        db: &TwilightDb,
        offset: usize,
        locale: crate::i18n::AppLocale,
    ) -> DbResult<()> {
        let d = self
            .selection
            .detail
            .as_ref()
            .ok_or_else(|| {
                DbError::invalid_arg(crate::i18n::pick(
                    locale,
                    "请选择具体录音",
                    "Please select a specific recording",
                ))
            })?;
        self.history = Some(recording_history(
            db,
            &d.entity_id,
            Some(&d.token),
            offset,
            6,
        )?);
        Ok(())
    }
}
