//! A confirmed metadata identity groups related releases, not files or manual playback rules.
//! Browsing existing membership never starts identification or adds catalog sources.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{get_browse_revision_conn, now_epoch_ms},
};
use parking_lot::RwLock;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub genres_revision: i64,
    pub content_revision: i64,
    pub catalog_revision: i64,
    pub metadata_revision: i64,
    pub as_of: i64,
    pub expires_at: Option<i64>,
    pub context_key: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: String,
    pub entity_id: String,
    pub title: String,
    pub artist: String,
    pub current: bool,
    pub identity: String,
    pub metadata_target_id: Option<String>,
    pub source_count: usize,
    pub playback_version_count: usize,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub entity_id: String,
    pub title: String,
    pub artist: String,
    pub identity: String,
    pub metadata_target_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Releases {
    pub token: Token,
    pub project: Option<Project>,
    pub project_count: usize,
    pub current_release: Option<Release>,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<Release>,
    pub external_catalog: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackVersion {
    pub id: String,
    pub entity_id: String,
    pub label: String,
    pub family_id: Option<String>,
    pub preferred_version_id: Option<String>,
    pub metadata_target_id: Option<String>,
    pub project_metadata_target_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub source_id: String,
    pub provider: String,
    pub recording_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub availability: String,
    pub preferred: bool,
    pub playback_version: Option<PlaybackVersion>,
    pub identity_conflict: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sources {
    pub token: Token,
    pub release: Option<Release>,
    pub total: usize,
    pub offset: usize,
    pub items: Vec<Source>,
    pub providers: Vec<String>,
    pub provider_count: usize,
}
struct Context {
    providers: BTreeMap<String, String>,
    nonce: String,
}
pub struct Browser {
    db: TwilightDb,
    context: RwLock<Arc<Context>>,
}
fn stale() -> DbError {
    DbError::invalid_arg("专辑、版本或资料已变化，请重新读取")
}
fn valid(id: &str, max: usize) -> DbResult<()> {
    if id.trim().is_empty() || id.contains('\0') || id.encode_utf16().count() > max {
        Err(DbError::invalid_arg("专辑浏览参数无效"))
    } else {
        Ok(())
    }
}
fn range(offset: usize, limit: usize) -> DbResult<()> {
    if !(1..=200).contains(&limit) || offset as u64 > 9_007_199_254_740_991 {
        Err(DbError::invalid_arg("专辑分页无效"))
    } else {
        Ok(())
    }
}
fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}
fn display(v: &Value, k: &str) -> String {
    let mut n = 0;
    v[k].as_str()
        .unwrap_or_default()
        .chars()
        .take_while(|c| {
            n += c.len_utf16();
            n <= 32768
        })
        .collect()
}
fn opt(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().map(str::to_owned)
}
fn identity(v: &Value, k: &str) -> String {
    if v[k].is_null() {
        "unidentified"
    } else {
        "confirmed"
    }
    .into()
}
fn release(v: Value) -> Release {
    Release {
        id: text(&v, "id"),
        entity_id: text(&v, "entity_id"),
        title: display(&v, "title"),
        artist: display(&v, "artist"),
        current: v["current"].as_i64() == Some(1),
        identity: identity(&v, "metadata_target"),
        metadata_target_id: opt(&v, "metadata_target"),
        source_count: v["source_count"].as_u64().unwrap_or_default() as usize,
        playback_version_count: v["playback_version_count"].as_u64().unwrap_or_default() as usize,
    }
}
fn source(v: Value) -> Source {
    let conflict = |a: &str, b: &str| !v[a].is_null() && !v[b].is_null() && v[a] != v[b];
    Source {
        source_id: text(&v, "id"),
        provider: text(&v, "provider"),
        recording_id: text(&v, "recording"),
        title: display(&v, "title"),
        artist: display(&v, "artist"),
        album: display(&v, "album"),
        availability: text(&v, "availability"),
        preferred: v["preferred_release"].as_i64() == Some(1),
        playback_version: (!v["version_id"].is_null()).then(|| PlaybackVersion {
            id: text(&v, "version_id"),
            entity_id: text(&v, "version_entity"),
            label: display(&v, "version_label"),
            family_id: opt(&v, "family_id"),
            preferred_version_id: opt(&v, "preferred_version"),
            metadata_target_id: opt(&v, "version_target"),
            project_metadata_target_id: opt(&v, "version_project_target"),
        }),
        identity_conflict: conflict("release_target", "version_target")
            || conflict("project_target", "version_project_target"),
    }
}
const GRAPH: &str = include_str!("album_release_graph.sql");
fn sql(query: &str) -> String {
    format!("WITH {GRAPH} {query}")
}
const EXPIRY:&str="SELECT min(json_extract(f.payload,'$.usage.expiresAt')) FROM metadata_facts f
     WHERE json_extract(f.payload,'$.usage.expiresAt')>? AND (json_type(f.payload,'$.usage') IS NULL OR (json_extract(f.payload,'$.usage.display')=1 AND json_extract(f.payload,'$.usage.cache')=1))
     AND EXISTS(SELECT 1 FROM catalog_sources s WHERE json_extract(f.payload,'$.sourceProvider') IS NULL OR
     (EXISTS(SELECT 1 FROM json_each(?2) pc WHERE pc.key=json_extract(f.payload,'$.sourceProvider') AND metadata_context_matches(pc.key,json_extract(f.payload,'$.providerContext'),pc.value)) AND (json_extract(f.payload,'$.usage.crossSource')=1 OR json_extract(f.payload,'$.sourceProvider')=s.provider)))";
#[path = "album_metadata.rs"]
pub mod metadata;
#[path = "collection_artwork.rs"]
pub mod collection_artwork;
impl Browser {
    pub fn new(db: TwilightDb) -> Self {
        Self {
            db,
            context: RwLock::new(Arc::new(Context {
                providers: Default::default(),
                nonce: Uuid::new_v4().to_string(),
            })),
        }
    }
    /// Core owns policy/account context. It is not part of a public browse request.
    pub fn set_provider_contexts(&self, mut providers: BTreeMap<String, String>) {
        providers.retain(|p, c| !p.is_empty() && !c.is_empty());
        let mut state = self.context.write();
        if state.providers != providers {
            *state = Arc::new(Context {
                providers,
                nonce: Uuid::new_v4().to_string(),
            });
        }
    }
    fn snapshot<T: Send>(
        &self,
        expected: Option<&Token>,
        run: impl FnOnce(&Connection, Token) -> DbResult<T> + Send,
    ) -> DbResult<T> {
        self.context_snapshot(expected, |c, t, _| run(c, t))
    }
    fn context_snapshot<T: Send>(
        &self,
        expected: Option<&Token>,
        run: impl FnOnce(&Connection, Token, &Context) -> DbResult<T> + Send,
    ) -> DbResult<T> {
        let ctx = self.context.read().clone();
        self.db.read(|c| {
            let tx = c.unchecked_transaction()?;
            let token = Self::token(&tx, &ctx, expected)?;
            let expires = token.expires_at;
            let result = run(&tx, token, &ctx)?;
            if expires.is_some_and(|e| e <= now_epoch_ms())
                || self.context.read().nonce != ctx.nonce
            {
                return Err(stale());
            }
            tx.commit()?;
            Ok(result)
        })
    }
    fn token(c: &Connection, ctx: &Context, expected: Option<&Token>) -> DbResult<Token> {
        let now = now_epoch_ms();
        let expires: Option<i64> = c.query_row(
            EXPIRY,
            params![now, serde_json::to_string(&ctx.providers)?],
            |r| r.get(0),
        )?;
        let t = Token {
            genres_revision: c.query_row(
                "SELECT coalesce((SELECT revision FROM browse_revisions WHERE scope='genres'),0)",
                [],
                |r| r.get(0),
            )?,
            content_revision: get_browse_revision_conn(c, "library")?,
            catalog_revision: get_browse_revision_conn(c, "catalog")?,
            metadata_revision: get_browse_revision_conn(c, "metadata")?,
            as_of: expected.map_or(now, |t| t.as_of),
            expires_at: expires,
            context_key: ctx.nonce.clone(),
        };
        if expected.is_some_and(|e| {
            e != &t || e.as_of < 0 || e.as_of > now || e.expires_at.is_some_and(|x| x <= now)
        }) {
            return Err(stale());
        }
        Ok(t)
    }
    pub fn project_for_release(&self, id: &str) -> DbResult<Option<String>> {
        valid(id, 128)?;
        self.db.read(|c| {
            Ok(c.query_row(
                "SELECT project_id FROM catalog_release_projects WHERE release_id=?",
                [id],
                |r| r.get(0),
            )
            .optional()?)
        })
    }
    /// Poll a previously displayed receipt without scanning the metadata-fact cache on the UI heartbeat.
    /// All reads and mutations still validate a full token inside their own SQLite transaction.
    pub fn observe_display(&self, t: &Token) -> DbResult<()> {
        let now = now_epoch_ms();
        if t.expires_at.is_some_and(|e| e <= now) || t.context_key != self.context.read().nonce {
            return Err(stale());
        }
        self.db.read(|c| {
            let revisions = c.query_row(
                "SELECT coalesce(max(CASE WHEN scope='library' THEN revision END),1),
                coalesce(max(CASE WHEN scope='metadata' THEN revision END),1),
                coalesce(max(CASE WHEN scope='catalog' THEN revision END),1),
                coalesce(max(CASE WHEN scope='genres' THEN revision END),0)
                FROM browse_revisions WHERE scope IN('library','metadata','catalog','genres')",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )?;
            if revisions
                != (
                    t.content_revision,
                    t.metadata_revision,
                    t.catalog_revision,
                    t.genres_revision,
                )
            {
                return Err(stale());
            }
            Ok(())
        })
    }
    pub fn check(&self, token: &Token) -> DbResult<()> {
        self.snapshot(Some(token), |_, _| Ok(()))
    }
    pub fn browse(
        &self,
        entity: &str,
        offset: usize,
        limit: usize,
        expected: Option<&Token>,
    ) -> DbResult<Releases> {
        valid(entity, 128)?;
        range(offset, limit)?;
        self.snapshot(expected, |c, token| {
            let (project_count, total, current, proj, items): (
                usize,
                usize,
                Option<String>,
                Option<String>,
                String,
            ) = c
                .prepare_cached(&sql(include_str!("album_release_page.sql")))?
                .query_row(params![entity, limit, offset], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?;
            let project = proj
                .map(|s| serde_json::from_str::<Value>(&s))
                .transpose()?
                .map(|p| Project {
                    entity_id: text(&p, "id"),
                    title: display(&p, "title"),
                    artist: display(&p, "artist"),
                    identity: identity(&p, "project_target"),
                    metadata_target_id: opt(&p, "project_target"),
                });
            let current_release = current
                .map(|s| serde_json::from_str(&s))
                .transpose()?
                .map(release);
            let items = serde_json::from_str::<Vec<Value>>(&items)?
                .into_iter()
                .map(release)
                .collect();
            Ok(Releases {
                token,
                project,
                current_release,
                project_count,
                total,
                offset,
                items,
                external_catalog: "unavailable".into(),
            })
        })
    }
    pub fn sources(
        &self,
        entity: &str,
        release_id: &str,
        offset: usize,
        limit: usize,
        expected: &Token,
    ) -> DbResult<Sources> {
        valid(entity, 128)?;
        valid(release_id, 256)?;
        range(offset, limit)?;
        self.snapshot(Some(expected), |c, token| {
            let (r, n, p, items): (Option<String>, usize, String, String) = c
                .prepare_cached(&sql(include_str!("album_source_page.sql")))?
                .query_row(params![entity, release_id, limit, offset], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;
            let release = r
                .map(|s| serde_json::from_str(&s))
                .transpose()?
                .map(release);
            let total = release.as_ref().map_or(0, |r| r.source_count);
            let items = serde_json::from_str::<Vec<Value>>(&items)?
                .into_iter()
                .map(source)
                .collect();
            Ok(Sources {
                token,
                release,
                total,
                items,
                offset,
                provider_count: n,
                providers: serde_json::from_str(&p)?,
            })
        })
    }
    pub fn contains_source(
        &self,
        entity: &str,
        release_id: &str,
        source: &str,
        expected: &Token,
    ) -> DbResult<bool> {
        valid(entity, 128)?;
        valid(release_id, 256)?;
        valid(source, 128)?;
        self.snapshot(Some(expected), |c, _| {
            Ok(c.prepare_cached(&sql(
                "SELECT 1 FROM album_project_sources WHERE release_group=? AND id=? LIMIT 1",
            ))?
            .query_row(params![entity, release_id, source], |_| Ok(()))
            .optional()?
            .is_some())
        })
    }
}

#[path = "album_source_playback.rs"]
mod playback;
pub use playback::{Candidate, Plan, Scope};
