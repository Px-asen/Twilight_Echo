//! Apply the same platform/artwork permissions as album metadata, then expose only a local
//! bitmap or an opaque session cover handle. A display choice never changes a catalog identity.
use super::*;
use twilight_db::metadata_work::{self, Command};
use twilight_db::personal_artwork::Bitmap;
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistProfileQuery {
    pub collection: String,
    pub name: String,
    pub language: String,
    pub subject: Option<String>,
    pub offset: usize,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistProfileReceipt {
    pub entity_id: String,
    pub target_id: Option<String>,
    pub revision: i64,
}
#[derive(Clone, Debug)]
pub enum ArtistProfileChange {
    Write(String, String),
    HideText,
    ResetText,
    Source(Option<String>),
    Picture(Bitmap),
    HidePicture,
    ResetPicture,
}
impl ArtistProfileChange {
    fn dto(&self) -> Value {
        match self {
            Self::Write(value, language) => {
                json!({"type":"text","mode":"value","value":value,"language":language})
            }
            Self::HideText => json!({"type":"text","mode":"clear"}),
            Self::ResetText => json!({"type":"text","mode":"reset"}),
            Self::Source(provider) => json!({"type":"source","provider":provider}),
            Self::Picture(bitmap) => {
                json!({"type":"image","mode":"value","dataUrl":bitmap.data_url()})
            }
            Self::HidePicture => json!({"type":"image","mode":"clear"}),
            Self::ResetPicture => json!({"type":"image","mode":"reset"}),
        }
    }
}
#[derive(Clone, Debug)]
pub struct ArtistProfileDocument {
    pub data: Value,
    pub photo: Option<String>,
}
impl ArtistProfileDocument {
    pub fn receipt(&self) -> Option<ArtistProfileReceipt> {
        Some(ArtistProfileReceipt {
            entity_id: self.data["subject"].as_str()?.into(),
            target_id: self.data["targetId"].as_str().map(str::to_owned),
            revision: self.data["revision"].as_i64()?,
        })
    }
}
impl TwilightRuntime {
    async fn artist_document(
        &self,
        cmd: Command,
        args: Vec<Value>,
    ) -> CoreResult<ArtistProfileDocument> {
        let grants = self.effective_album_contexts().await?;
        let at = now_epoch_ms();
        let db = self.app.db().clone();
        let mut q = args;
        // Platform pictures are stored under `platform.<id>` while their text grants use `<id>`.
        let mut read = grants.clone();
        for (id, receipt) in &grants {
            if matches!(id.as_str(), "vocadb" | "theaudiodb" | "discogs" | "public-artwork")
                || id == twilight_db::music_identity::apple_artist::PROVIDER
                || id == twilight_db::music_identity::fanart_artist::PROVIDER
                || id.contains('.')
            {
                continue;
            }
            read.entry(format!("platform.{id}"))
                .or_insert_with(|| receipt.clone());
        }
        q.extend([json!(&read), json!(at)]);
        let mut data =
            tokio::task::spawn_blocking(move || metadata_work::execute(&db, cmd, Value::Array(q)))
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))??;
        if data["expiresAt"]
            .as_i64()
            .is_some_and(|t| t <= now_epoch_ms())
            || grants != self.effective_album_contexts().await?
        {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "资料授权或有效期已变化，请重新读取",
                    "Metadata authorization or expiration changed; please reload",
                )
                .into(),
            ));
        }
        let picture = data
            .get_mut("photo")
            .and_then(Value::as_object_mut)
            .and_then(|p| p.remove("resource"));
        let picture = match picture {
            Some(Value::String(url))
                if data["photo"]["origin"] == "public"
                    && !twilight_db::album_browse::collection_artwork::platform_portrait_shown(
                        data["photo"]["attribution"]["provider"].as_str().unwrap_or_default(),
                        &url,
                    ) =>
            {
                data["photo"] = Value::Null;
                None
            }
            picture => picture,
        };
        let photo = if let Some(Value::String(raw)) = picture {
            if data["photo"]["origin"] == "manual" {
                // Validate imported personal data before GPUI is allowed to decode it.
                match tokio::task::spawn_blocking(move || {
                    Bitmap::from_data_url(&raw).map(|b| b.data_url().to_owned())
                })
                .await
                .map_err(|e| CoreError::Conflict(e.to_string()))?
                {
                    Ok(image) => Some(image),
                    Err(error) => {
                        data["photoError"] = error.into();
                        None
                    }
                }
            } else {
                self.artwork.grant(&raw)
            }
        } else {
            None
        };
        if data["shared"] != true
            && let (Some(id), Some(target)) = (data["subject"].as_str(), data["targetId"].as_str())
        {
            let (db, id, target) = (self.app.db().clone(), id.to_owned(), target.to_owned());
            match tokio::task::spawn_blocking(move || {
                twilight_db::music_preferences::artist_profile::detail(&db, &id, &target)
            })
            .await
            {
                Ok(Ok(pref)) => data["preference"] = json!(pref),
                Ok(Err(e)) => data["preferenceError"] = e.to_string().into(),
                Err(e) => data["preferenceError"] = e.to_string().into(),
            }
        }
        Ok(ArtistProfileDocument { data, photo })
    }
    /// Changes to membership, identity, accepted usage and ongoing enrichment invalidate an open artist view.
    pub async fn artist_profile_version(
        &self,
    ) -> CoreResult<(
        Vec<(String, i64)>,
        std::collections::BTreeMap<String, String>,
    )> {
        let db = self.app.db().clone();
        let revisions=tokio::task::spawn_blocking(move||db.read(|c|{
            let mut st=c.prepare_cached("SELECT scope,revision FROM browse_revisions WHERE scope IN ('library','metadata','catalog','metadataTasks','ratings','preferences') ORDER BY scope")?;
            Ok(st.query_map([],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<Result<Vec<_>,_>>()?)
        })).await.map_err(|e|CoreError::Conflict(e.to_string()))??;
        Ok((revisions, self.effective_album_contexts().await?))
    }
    pub async fn artist_profile_shelf(
        &self,
        q: &ArtistProfileQuery,
        kind: &str,
        offset: usize,
    ) -> CoreResult<Value> {
        let ctx = self.effective_album_contexts().await?;
        let args = json!([q, kind, offset, &ctx, now_epoch_ms()]);
        let db = self.app.db().clone();
        let page = tokio::task::spawn_blocking(move || {
            metadata_work::execute(&db, Command::ArtistProfileShelf, args)
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        let locale = self.app.resolved_locale();
        if kind == "participation" && ctx != self.effective_album_contexts().await? {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "资料授权已经变化，请重新读取",
                    "Metadata authorization changed; please reload",
                )
                .into(),
            ));
        }
        Ok(page)
    }
    pub async fn update_artist_profile_metadata(
        &self,
        q: &ArtistProfileQuery,
        expected: &ArtistProfileReceipt,
    ) -> CoreResult<Value> {
        let document = self.read_artist_profile(q).await?;
        if document.receipt().as_ref() != Some(expected) || expected.target_id.is_none() {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    self.app.resolved_locale(),
                    "人物身份或资料已变化，请重新读取",
                    "Person identity or metadata changed; please reload",
                )
                .into(),
            ));
        }
        self.update_requested_metadata(&expected.entity_id, &q.language)
            .await
    }
    pub async fn read_artist_profile(
        &self,
        q: &ArtistProfileQuery,
    ) -> CoreResult<ArtistProfileDocument> {
        self.artist_document(Command::ArtistProfile, vec![json!(q)])
            .await
    }
    pub async fn change_artist_preference(
        &self,
        q: &ArtistProfileQuery,
        entity: &ArtistProfileReceipt,
        token: twilight_db::music_preferences::PreferenceToken,
        value: twilight_db::personal::PreferenceState,
    ) -> CoreResult<ArtistProfileDocument> {
        let locale = self.app.resolved_locale();
        let doc = self.read_artist_profile(q).await?;
        if doc.receipt().as_ref() != Some(entity) || doc.data["shared"] == true {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "人物资料已变化，请重新读取偏好",
                    "Artist profile changed; please reload preferences",
                )
                .into(),
            ));
        }
        let target = entity
            .target_id
            .clone()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "请先核对人物身份",
                    "Please verify artist identity first",
                ))
            })?;
        let db = self.app.db().clone();
        let id = entity.entity_id.clone();
        tokio::task::spawn_blocking(move || {
            twilight_db::music_preferences::artist_profile::set(
                &db,
                &id,
                &target,
                &token,
                value,
                now_epoch_ms(),
            )
        })
        .await
        .map_err(|e| CoreError::Conflict(e.to_string()))??;
        self.read_artist_profile(q).await
    }
    pub async fn write_artist_profile(
        &self,
        q: &ArtistProfileQuery,
        expected: &ArtistProfileReceipt,
        edit: ArtistProfileChange,
    ) -> CoreResult<ArtistProfileDocument> {
        self.artist_document(
            Command::ArtistProfileEdit,
            vec![json!(q), json!(expected), edit.dto()],
        )
        .await
    }
    pub async fn remember_artist_profile(
        &self,
        q: &ArtistProfileQuery,
        expected: Option<&ArtistProfileReceipt>,
    ) -> CoreResult<ArtistProfileDocument> {
        self.artist_document(
            Command::ArtistProfileChoice,
            vec![json!(q), json!(expected), json!(expected.is_none())],
        )
        .await
    }
}
