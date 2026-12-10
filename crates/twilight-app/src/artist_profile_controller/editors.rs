//! Independent drafts, each bound to the exact artist and metadata receipt.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Introduction,
    Personal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Text,
    HideText,
    ResetText,
    Picture,
    HidePicture,
    ResetPicture,
    Source,
}
impl Mode {
    pub fn kind(self) -> Kind {
        match self {
            Self::Text | Self::HideText | Self::ResetText => Kind::Introduction,
            _ => Kind::Personal,
        }
    }
    pub fn saved_notice(self) -> &'static str {
        match self {
            Self::Text => "介绍已保存",
            Self::HideText => "已清空介绍",
            Self::ResetText => "已恢复自动资料",
            Self::Picture => "资料图片已保存",
            Self::HidePicture => "已隐藏资料图片",
            Self::ResetPicture => "已恢复自动图片",
            Self::Source => "资料源首选已保存",
        }
    }
}

pub(super) struct Draft {
    pub mode: Mode,
    pub receipt: Receipt,
    pub value: String,
    pub language: String,
    pub image: Option<Bitmap>,
    pub preview: Option<gpui::ImageSource>,
    pub provider: Option<String>,
    pub error: String,
    pub review: bool,
}
impl Draft {
    pub fn from_document(mode: Mode, doc: &Doc) -> Option<Self> {
        if doc.data["editor"].is_null() {
            return None;
        }
        Some(Self {
            mode,
            receipt: doc.receipt()?,
            // Public/imported prose retains its attribution; it is never silently
            // copied into a new personal override.
            value: if mode == Mode::Text && doc.data["editor"]["override"]["mode"] == "value" {
                doc.data["editor"]["override"]["value"].as_str().unwrap_or_default().into()
            } else {
                String::new()
            },
            language: doc.data["editor"]["override"]["language"].as_str()
                .or(doc.data["language"].as_str()).unwrap_or("zh-Hans").into(),
            provider: doc.data["editor"]["sourcePreference"]["provider"].as_str().map(str::to_owned),
            image: None,
            preview: None,
            error: String::new(),
            review: false,
        })
    }
    pub fn valid_text(&self) -> bool {
        !self.value.trim().is_empty()
            && self.value.encode_utf16().count() <= 20_000
            && !self.value.contains('\0')
            && matches!(self.language.as_str(), "zh-Hans" | "zh-Hant" | "en")
    }
    pub fn change(&self) -> Option<Change> {
        Some(match self.mode {
            Mode::Text if self.valid_text() => Change::Write(self.value.clone(), self.language.clone()),
            Mode::Text => return None,
            Mode::HideText => Change::HideText,
            Mode::ResetText => Change::ResetText,
            Mode::Picture => Change::Picture(self.image.clone()?),
            Mode::HidePicture => Change::HidePicture,
            Mode::ResetPicture => Change::ResetPicture,
            Mode::Source => Change::Source(self.provider.clone()),
        })
    }
    pub fn attached(&self, latest: Option<&Receipt>) -> bool {
        latest.is_some_and(|r| r.entity_id == self.receipt.entity_id && r.target_id == self.receipt.target_id)
    }
    pub fn needs_review(&self, latest: Option<&Receipt>) -> bool {
        self.review || latest != Some(&self.receipt)
    }
}

#[derive(Default)]
pub(super) struct Editor {
    pub generation: u64,
    pub draft: Option<Draft>,
    pub saving: bool,
    pub reading: bool,
    pub notice: String,
}
impl Editor {
    pub fn begin(&mut self, mode: Mode, doc: &Doc) -> bool {
        if self.saving || self.reading {
            return false;
        }
        let Some(draft) = Draft::from_document(mode, doc) else { return false };
        self.generation += 1;
        self.draft = Some(draft);
        self.notice.clear();
        true
    }
    pub fn reset(&mut self) {
        self.generation += 1;
        self.draft = None;
        self.saving = false;
        self.reading = false;
        self.notice.clear();
    }
    pub fn cancel(&mut self) -> bool {
        if self.saving { return false; }
        self.reset();
        true
    }
    pub fn accept(&mut self, latest: Option<Receipt>) {
        if self.saving || self.reading { return; }
        if let (Some(draft), Some(latest)) = (&mut self.draft, latest)
            && draft.attached(Some(&latest))
        {
            draft.receipt = latest;
            draft.review = false;
            draft.error.clear();
        }
    }
    pub fn saved(&mut self, mode: Mode) {
        self.draft = None;
        self.saving = false;
        self.notice = mode.saved_notice().into();
    }
    pub fn failed(&mut self, error: String) {
        self.saving = false;
        if let Some(draft) = &mut self.draft {
            draft.error = format!("保存结果未确认，草稿已保留：{error}");
            // An unknown receipt may follow a committed write. Reconcile rather
            // than offering a blind retry, even if the reread revision is equal.
            draft.review = true;
        }
    }
}

#[derive(Default)]
pub(super) struct Editors {
    pub introduction: Editor,
    pub personal: Editor,
    pub last: Option<Kind>,
    pub focus: Option<String>,
    pub language_open: bool,
    pub source_open: bool,
}
impl Editors {
    pub fn get(&self, kind: Kind) -> &Editor {
        match kind { Kind::Introduction => &self.introduction, Kind::Personal => &self.personal }
    }
    pub fn get_mut(&mut self, kind: Kind) -> &mut Editor {
        match kind { Kind::Introduction => &mut self.introduction, Kind::Personal => &mut self.personal }
    }
    pub fn saving(&self) -> bool { self.introduction.saving || self.personal.saving }
    pub fn reset(&mut self) {
        self.introduction.reset();
        self.personal.reset();
        self.last = None;
        self.focus = None;
        self.language_open = false;
        self.source_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc(revision: i64) -> Doc {
        Doc { photo: None, data: json!({"subject":"artist-a","targetId":"target-a","revision":revision,
            "language":"zh-Hans","introduction":{"value":"Attributed public text"},
            "editor":{"override":null,"sourcePreference":{"provider":"wikipedia"}}}) }
    }
    #[test]
    fn opening_and_cancelling_text_does_not_cancel_an_image_read_or_its_draft() {
        let mut editors = Editors::default();
        assert!(editors.personal.begin(Mode::Picture, &doc(1)));
        editors.personal.reading = true;
        let token = editors.personal.generation;
        assert!(editors.introduction.begin(Mode::Text, &doc(1)));
        assert!(editors.introduction.cancel());
        assert_eq!(editors.personal.generation, token);
        assert!(editors.personal.reading);
        assert_eq!(editors.personal.draft.as_ref().unwrap().mode, Mode::Picture);
    }
    #[test]
    fn saving_one_editor_keeps_the_other_draft_stale_until_explicit_review() {
        let mut editors = Editors::default();
        editors.introduction.begin(Mode::Text, &doc(1));
        editors.personal.begin(Mode::Source, &doc(1));
        editors.introduction.saving = true;
        // Only the editor doing the write prevents its own cancellation.
        assert!(!editors.introduction.cancel());
        assert!(editors.personal.cancel());
        editors.personal.begin(Mode::Source, &doc(1));
        editors.introduction.saved(Mode::Text);
        let latest = doc(2).receipt();
        assert!(editors.personal.draft.as_ref().unwrap().needs_review(latest.as_ref()));
        assert_eq!(editors.personal.draft.as_ref().unwrap().provider.as_deref(), Some("wikipedia"));
        editors.personal.accept(latest.clone());
        assert!(!editors.personal.draft.as_ref().unwrap().needs_review(latest.as_ref()));
    }
    #[test]
    fn unconfirmed_save_and_identity_changes_never_silently_rebase_a_draft() {
        let mut editor = Editor::default();
        editor.begin(Mode::Text, &doc(1));
        editor.failed("receipt lost".into());
        assert!(editor.draft.as_ref().unwrap().needs_review(doc(1).receipt().as_ref()));
        let mut different = doc(2);
        different.data["targetId"] = "different-target".into();
        editor.accept(different.receipt());
        assert_eq!(editor.draft.as_ref().unwrap().receipt.target_id.as_deref(), Some("target-a"));
        assert!(editor.draft.as_ref().unwrap().review);
        editor.accept(doc(1).receipt());
        assert!(!editor.draft.as_ref().unwrap().review);
    }
    #[test]
    fn new_personal_prose_is_empty_and_validation_uses_utf16_without_trimming() {
        let mut draft = Draft::from_document(Mode::Text, &doc(1)).unwrap();
        assert!(draft.value.is_empty());
        draft.value = "  Personal text\n".into();
        assert!(matches!(draft.change(), Some(Change::Write(v, _)) if v == "  Personal text\n"));
        draft.value = "😀".repeat(10_000);
        assert!(draft.valid_text());
        draft.value.push('x');
        assert!(!draft.valid_text());
        draft.value = "text\0".into();
        assert!(!draft.valid_text());
        let mut manual = doc(1);
        manual.data["editor"]["override"] = json!({"mode":"value","value":"My existing note","language":"en"});
        let draft = Draft::from_document(Mode::Text, &manual).unwrap();
        assert_eq!(draft.value, "My existing note");
        assert_eq!(draft.language, "en");
    }
    #[test]
    fn leaving_the_subject_invalidates_both_editor_io_generations() {
        let mut editors = Editors::default();
        editors.introduction.begin(Mode::Text, &doc(1));
        editors.personal.begin(Mode::Picture, &doc(1));
        let generations = (editors.introduction.generation, editors.personal.generation);
        editors.reset();
        assert!(editors.introduction.generation > generations.0);
        assert!(editors.personal.generation > generations.1);
        assert!(editors.introduction.draft.is_none() && editors.personal.draft.is_none());
    }
}
