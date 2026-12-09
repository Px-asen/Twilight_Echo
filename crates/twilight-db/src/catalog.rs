//! Native catalog queries preserve recordings, releases, album projects, artists and exact sources.
use crate::{DbError, DbResult, TwilightDb};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value as SqlValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogKind {
    Recording,
    Release,
    Artist,
    AlbumProject,
}
impl CatalogKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Release => "release",
            Self::Artist => "artist",
            Self::AlbumProject => "album_project",
        }
    }
    pub(crate) fn parse(value: &str) -> DbResult<Self> {
        match value {
            "recording" => Ok(Self::Recording),
            "release" => Ok(Self::Release),
            "artist" => Ok(Self::Artist),
            "album_project" => Ok(Self::AlbumProject),
            _ => Err(DbError::invalid_arg("未知目录实体类型")),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntity {
    pub id: String,
    pub kind: CatalogKind,
    pub title: String,
    pub artist: String,
    pub identity: String,
    pub source_count: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CatalogContext {
    Track { provider: String, id: String },
    Native { provider: String, id: String },
    Collection { collection: String, id: String },
}
#[derive(Debug, Clone)]
pub struct CatalogQuery {
    pub kind: CatalogKind,
    pub all: bool,
    pub source: Option<String>,
    pub search: String,
    pub artist_name: Option<String>,
    pub revision: Option<i64>,
    pub offset: usize,
    pub limit: usize,
    pub context: Option<CatalogContext>,
}
impl CatalogQuery {
    pub fn new(kind: CatalogKind) -> Self {
        Self {
            kind,
            all: false,
            source: None,
            search: String::new(),
            artist_name: None,
            revision: None,
            offset: 0,
            limit: 200,
            context: None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogPage {
    pub revision: i64,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<CatalogEntity>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogFact {
    pub source_id: String,
    pub field: String,
    pub value: String,
    pub origin: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDetail {
    pub revision: i64,
    pub entity: Option<CatalogEntity>,
    pub facts: Vec<CatalogFact>,
    pub facts_truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSource {
    pub id: String,
    pub provider: String,
    pub recording_id: String,
    pub release_id: Option<String>,
    pub availability: String,
    pub in_library: bool,
    pub preferred: bool,
    pub track: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogSourcePage {
    pub revision: i64,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<CatalogSource>,
}

fn revision(conn: &Connection, expected: Option<i64>) -> DbResult<i64> {
    let current = crate::library::get_browse_revision_conn(conn, "catalog")?;
    if let Some(expected) = expected
        && expected != current
    {
        return Err(DbError::StaleRevision {
            expected,
            actual: current,
        });
    }
    Ok(current)
}
fn page(offset: usize, limit: usize) -> DbResult<()> {
    if !(1..=200).contains(&limit) || offset > i64::MAX as usize {
        return Err(DbError::invalid_arg("目录分页无效"));
    }
    Ok(())
}
fn entity(row: &rusqlite::Row<'_>) -> DbResult<CatalogEntity> {
    Ok(CatalogEntity {
        id: row.get(0)?,
        kind: CatalogKind::parse(&row.get::<_, String>(1)?)?,
        title: row.get(2)?,
        artist: row.get(3)?,
        identity: row.get(4)?,
        source_count: row.get::<_, i64>(5)? as usize,
    })
}

pub fn query(db: &TwilightDb, query: &CatalogQuery) -> DbResult<CatalogPage> {
    page(query.offset, query.limit)?;
    if query.search.encode_utf16().count() > 512
        || query.search.contains('\0')
        || query.artist_name.is_some() && query.kind != CatalogKind::Artist
    {
        return Err(DbError::invalid_arg("目录搜索条件无效"));
    }
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;
        let revision=revision(&tx,query.revision)?;
        let mut conditions=vec!["e.kind=?1".to_owned()];
        let mut params:Vec<SqlValue>=vec![query.kind.as_str().to_owned().into()];
        if !query.all {conditions.push("EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id)".into());}
        if let Some(provider)=&query.source{conditions.push("s.provider=?".into());params.push(provider.clone().into());}
        if !query.search.is_empty(){conditions.push("instr(lower(e.title||' '||e.artist),lower(?))>0".into());params.push(query.search.clone().into());}
        if let Some(name)=&query.artist_name {conditions.push("trim(e.title)=?".into());params.push(name.trim().to_owned().into());}
        if let Some(context)=&query.context {
            conditions.push("s.availability<>'missing' AND (s.provider<>'local' OR (EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id) AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id)))".into());
            match context {
                CatalogContext::Track{provider,id}=>{conditions.push("s.provider=? AND s.track_id=?".into());params.extend([provider.clone().into(),id.clone().into()]);}
                CatalogContext::Collection{collection,id}=>{
                    let clause=match collection.as_str(){"albums"=>"t.album_key=?","artists"=>"EXISTS(SELECT 1 FROM track_artist_credits c WHERE c.track_id=t.id AND c.artist_key=?)",_=>return Err(DbError::invalid_arg("未知曲库集合"))};
                    conditions.push(format!("s.provider='local' AND s.track_id IN (SELECT t.id FROM tracks t WHERE {clause})"));params.push(id.clone().into());
                }
                CatalogContext::Native{provider,id}=>{
                    if provider=="local"||query.kind==CatalogKind::Recording{return Err(DbError::invalid_arg("平台实体上下文无效"));}
                    conditions.push("s.provider=?".into());params.push(provider.clone().into());
                    if query.kind==CatalogKind::Artist {
                        conditions.push("e.id IN (SELECT entity_id FROM catalog_aliases WHERE namespace='source.artist' AND key=?)".into());
                        params.push(serde_json::json!([provider,id]).to_string().into());
                    }else{
                        conditions.push("s.release_id IN (SELECT entity_id FROM catalog_aliases WHERE namespace='source.release' AND key=?)".into());
                        params.push(serde_json::json!(["album",provider,format!("id:{id}")]).to_string().into());
                    }
                }
            }
        }
        let from=format!("FROM catalog_entities e JOIN catalog_native_entity_sources b ON b.entity_id=e.id JOIN catalog_sources s ON s.id=b.source_id WHERE {} GROUP BY e.id",conditions.join(" AND "));
        let total=tx.query_row(&format!("SELECT COUNT(*) FROM (SELECT e.id {from})"),params_from_iter(params.iter()),|r|r.get::<_,i64>(0))? as usize;
        let mut stmt=tx.prepare(&format!("SELECT e.id,e.kind,e.title,e.artist,e.identity,COUNT(*) {from} ORDER BY e.title COLLATE NOCASE,e.id LIMIT ? OFFSET ?"))?;
        params.extend([(query.limit as i64).into(),(query.offset as i64).into()]);
        let mut rows=stmt.query(params_from_iter(params))?;let mut items=Vec::new();
        while let Some(row)=rows.next()?{items.push(entity(row)?);}
        drop(rows);drop(stmt);tx.commit()?;
        Ok(CatalogPage{revision,offset:query.offset,total,items})
    })
}

pub fn detail(db: &TwilightDb, id: &str, expected: Option<i64>) -> DbResult<CatalogDetail> {
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;let revision=revision(&tx,expected)?;
        let mut stmt=tx.prepare("SELECT e.id,e.kind,e.title,e.artist,e.identity,(SELECT COUNT(*) FROM catalog_native_entity_sources b WHERE b.entity_id=e.id) FROM catalog_entities e WHERE e.id=?1")?;
        let mut rows=stmt.query([id])?;let entity=rows.next()?.map(entity).transpose()?;drop(rows);drop(stmt);
        let projection=match entity.as_ref().map(|e|e.kind){Some(CatalogKind::Recording)=>Some("recording_id"),Some(CatalogKind::Release|CatalogKind::AlbumProject)=>Some("release_id"),_=>None};
        let union=projection.map(|mapped|format!("UNION ALL SELECT f.source_id,f.field,f.value,f.origin FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id=b.source_id JOIN catalog_facts f ON f.source_id=s.id AND f.entity_id=s.{mapped} WHERE b.entity_id=?1 AND f.entity_id<>?1")).unwrap_or_default();
        let mut stmt=tx.prepare(&format!("SELECT source_id,field,value,origin FROM catalog_facts WHERE entity_id=?1 {union} ORDER BY source_id,field LIMIT 201"))?;
        let mut facts=stmt.query_map([id],|r|Ok(CatalogFact{source_id:r.get(0)?,field:r.get(1)?,value:r.get(2)?,origin:r.get(3)?}))?.collect::<Result<Vec<_>,_>>()?;
        let facts_truncated=facts.len()>200;facts.truncate(200);drop(stmt);tx.commit()?;
        Ok(CatalogDetail{revision,entity,facts,facts_truncated})
    })
}

pub fn sources(
    db: &TwilightDb,
    id: &str,
    expected: Option<i64>,
    offset: usize,
    limit: usize,
) -> DbResult<CatalogSourcePage> {
    page(offset, limit)?;
    db.read(|conn|{
        let tx=conn.unchecked_transaction()?;let revision=revision(&tx,expected)?;
        let from="FROM catalog_native_entity_sources b JOIN catalog_native_bindings s ON s.id=b.source_id WHERE b.entity_id=?1";
        let total=tx.query_row(&format!("SELECT COUNT(*) {from}"),[id],|r|r.get::<_,i64>(0))? as usize;
        let mut stmt=tx.prepare(&format!("SELECT s.id,s.provider,s.recording,s.release,s.availability,EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id),CASE WHEN b.entity_id=s.recording THEN s.preferred_recording WHEN b.entity_id=s.release THEN s.preferred_release ELSE 0 END,s.payload {from} ORDER BY s.id LIMIT ?2 OFFSET ?3"))?;
        let mut rows=stmt.query(params![id,limit as i64,offset as i64])?;let mut items=Vec::new();
        while let Some(row)=rows.next()? {
            let payload:Value=serde_json::from_str(&row.get::<_,String>(7)?)?;
            items.push(CatalogSource{id:row.get(0)?,provider:row.get(1)?,recording_id:row.get(2)?,release_id:row.get(3)?,availability:row.get(4)?,in_library:row.get(5)?,preferred:row.get(6)?,track:display_track(&payload)});
        }
        drop(rows);drop(stmt);tx.commit()?;Ok(CatalogSourcePage{revision,offset,total,items})
    })
}

fn bounded(value: &str, limit: usize) -> String {
    let mut count = 0;
    value
        .chars()
        .take_while(|c| {
            count += c.len_utf16();
            count <= limit
        })
        .collect()
}
fn display_track(payload: &Value) -> Value {
    let mut display = serde_json::Map::new();
    let filename = payload["fileName"]
        .as_str()
        .or_else(|| {
            payload["filePath"]
                .as_str()
                .and_then(|path| path.rsplit(['/', '\\']).next())
        })
        .unwrap_or_else(|| payload["id"].as_str().unwrap_or(""));
    for (key, fallback) in [
        ("title", filename),
        ("artist", "未知艺术家"),
        ("album", "未知专辑"),
    ] {
        display.insert(
            key.into(),
            bounded(payload[key].as_str().unwrap_or(fallback), 32768).into(),
        );
    }
    for key in [
        "albumId",
        "format",
        "releaseDate",
        "albumArtist",
        "isrc",
        "genre",
    ] {
        if let Some(value) = payload[key].as_str() {
            display.insert(key.into(), bounded(value, 32768).into());
        }
    }
    if payload.get("genre") == Some(&Value::Null) {
        display.insert("genre".into(), Value::Null);
    }
    display.insert(
        "source".into(),
        payload["source"]
            .as_str()
            .unwrap_or("local")
            .trim()
            .to_lowercase()
            .into(),
    );
    for key in ["duration", "size"] {
        display.insert(key.into(), payload[key].as_f64().unwrap_or(0.).into());
    }
    for key in [
        "ncmSongId",
        "sampleRate",
        "bitrate",
        "bitDepth",
        "discNumber",
        "trackNumber",
        "addedAt",
        "bpm",
    ] {
        if payload[key].is_number() {
            display.insert(key.into(), payload[key].clone());
        }
    }
    if let Some(value) = payload["mvId"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        display.insert("mvId".into(), bounded(value, 128).into());
    }
    let artists = payload["artists"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|v| v["name"].as_str().is_some_and(|s| !s.trim().is_empty()))
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let artists = if artists.is_empty() {
        crate::identity::library_artist_credits(payload["artist"].as_str().unwrap_or(""))
            .into_iter()
            .map(|name| serde_json::json!({"name":name}))
            .collect()
    } else {
        artists
    };
    if !artists.is_empty() {
        display.insert(
            "artists".into(),
            artists
                .into_iter()
                .take(128)
                .map(|artist| {
                    let mut value =
                        serde_json::json!({"name":bounded(artist["name"].as_str().unwrap(),32768)});
                    if artist["id"].is_number() {
                        value["id"] = artist["id"].clone();
                    } else if let Some(id) = artist["id"].as_str() {
                        value["id"] = bounded(id, 32768).into();
                    }
                    value
                })
                .collect::<Vec<_>>()
                .into(),
        );
    }
    if let (Some(start), Some(end)) = (
        payload["cueRange"]["startSeconds"].as_f64(),
        payload["cueRange"]["endSeconds"].as_f64(),
    ) && start >= 0.
        && end > start
    {
        let range = &payload["cueRange"];
        let pregap = range["pregapSeconds"].as_f64().unwrap_or(0.);
        let virtual_gap = range["virtualPregapSeconds"].as_f64().unwrap_or(0.);
        let source_gap = range["sourcePregapSeconds"].as_f64().unwrap_or(0.);
        if pregap >= 0. && virtual_gap >= 0. && source_gap >= 0. && source_gap <= start {
            display.insert("cueRange".into(),serde_json::json!({"startSeconds":start,"endSeconds":end,"pregapSeconds":pregap,"virtualPregapSeconds":virtual_gap,"sourcePregapSeconds":source_gap}));
        }
    }
    let part = &payload["mediaPart"];
    if ["groupId", "groupTitle", "title"]
        .iter()
        .all(|k| part[*k].is_string())
        && part["index"].is_number()
        && part["count"].is_number()
    {
        display.insert("mediaPart".into(),serde_json::json!({"groupId":bounded(part["groupId"].as_str().unwrap(),32768),"groupTitle":bounded(part["groupTitle"].as_str().unwrap(),32768),"title":bounded(part["title"].as_str().unwrap(),32768),"index":part["index"],"count":part["count"]}));
    }
    let bpm = &payload["bpmAnalysis"];
    if ["bpm", "confidence", "algorithmVersion"]
        .iter()
        .all(|k| bpm[*k].is_number())
        && bpm["analyzedAt"].is_string()
    {
        let mut value = serde_json::json!({"bpm":bpm["bpm"],"confidence":bpm["confidence"],"algorithmVersion":bpm["algorithmVersion"],"source":"analyzed","analyzedAt":bounded(bpm["analyzedAt"].as_str().unwrap(),128)});
        if bpm["variableTempo"].is_boolean() {
            value["variableTempo"] = bpm["variableTempo"].clone();
        }
        if let Some(range) = bpm["bpmRange"].as_array()
            && range.len() >= 2
            && range[0].is_number()
            && range[1].is_number()
        {
            value["bpmRange"] = range[..2].to_vec().into();
        }
        display.insert("bpmAnalysis".into(), value);
    }
    display.into()
}

/// Explicit source playback retains source identity even when two providers reuse a track ID.
pub fn resolve_source(db: &TwilightDb, id: &str, expected: i64) -> DbResult<Option<Value>> {
    db.read(|conn| {
        let tx = conn.unchecked_transaction()?;
        revision(&tx, Some(expected))?;
        resolve_source_conn(&tx, id)
    })
}

pub(crate) fn resolve_source_conn(conn: &Connection, id: &str) -> DbResult<Option<Value>> {
    let source: Option<(String, String, String, String)> = conn
        .query_row(
            "SELECT provider,track_id,source_key,payload FROM catalog_sources WHERE id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((provider, track_id, source_key, raw)) = source else {
        return Ok(None);
    };
    if provider != "local" {
        return Ok(Some(serde_json::from_str(&raw)?));
    }
    let Some(track) = crate::library::get_track_by_id_conn(conn, &track_id)? else {
        return Ok(None);
    };
    if track.source != "local" {
        return Ok(None);
    }
    let raw: Option<String> = conn
        .query_row(
            "SELECT source_payload_json FROM track_ext WHERE track_id=?1",
            [&track_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let mut value: Value = raw
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_else(|| serde_json::json!({}));
    value["id"] = track.id.into();
    value["source"] = "local".into();
    value["filePath"] = track.portable_path.into();
    value["title"] = track.title.into();
    value["artist"] = track.artist.into();
    value["album"] = track.album.into();
    value["duration"] = track.duration.into();
    if crate::playlist_migration::source_key(&value)? != source_key {
        return Ok(None);
    }
    Ok(Some(value))
}
