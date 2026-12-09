//! Album metadata is attached to the displayed release or project, never its title or
//! the other edition selected in the source picker. Preferences rank authorized facts only.
use super::*;
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    pub provider: String,
    pub attribution: String,
    pub url: String,
    pub license: String,
    pub license_url: String,
    pub revision: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prose {
    pub value: String,
    pub language: String,
    pub origin: String,
    pub attribution: Option<Credit>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub field: String,
    pub value: String,
    pub language: String,
    pub attribution: Credit,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manual {
    pub mode: String,
    pub value: String,
    pub language: String,
    pub updated_at: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub entity: String,
    pub revision: i64,
    pub language: String,
    pub introduction: Option<Prose>,
    pub manual: Option<Manual>,
    pub hint: String,
    pub project_prose: bool,
    pub facts: Vec<Fact>,
    pub providers: Vec<String>,
    pub preferred: Option<String>,
    pub preferred_available: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edit {
    Value { value: String, language: String },
    Clear { language: String },
    Reset,
    Provider(Option<String>),
    Artwork(crate::personal_artwork::ArtworkEdit),
}

fn usage_key(v: &Value) -> Option<Value> {
    if v.is_null() {
        return Some(Value::Null);
    }
    let o = v.as_object()?;
    if o.keys()
        .any(|k| !["display", "cache", "crossSource", "export", "expiresAt"].contains(&k.as_str()))
    {
        return None;
    }
    let mut k = Vec::new();
    for n in ["display", "cache", "crossSource", "export"] {
        k.push(json!(v[n].as_bool()?))
    }
    k.push(match v.get("expiresAt") {
        Some(n) => json!(
            n.as_i64()
                .filter(|n| (1..=9_007_199_254_740_991).contains(n))?
        ),
        None => Value::Null,
    });
    Some(Value::Array(k))
}
fn public_ncm(s: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(s).ok()?;
    let a = v.as_array()?;
    if a.len() != 6 || a[5] != "ncm-exact-link-v1" {
        return None;
    }
    if a[0] != "public-ncm-metadata-v3" {
        let c: Value = serde_json::from_str(a[0].as_str()?).ok()?;
        if c.as_array()?.len() != 2 || c[0] != "public-metadata-v2" {
            return None;
        }
        let o: Value = serde_json::from_str(c[1].as_str()?).ok()?;
        if o.as_array()?.len() != 3
            || o[0] != "com.twilightecho.provider.ncm"
            || !o[1].is_string()
            || !o[2].is_string()
        {
            return None;
        }
    }
    let m = a[2].as_array()?;
    if m.iter().any(|v| !v.is_string()) {
        return None;
    }
    let has = |s: &str| m.iter().any(|v| v == s);
    let mut methods = Vec::new();
    if has("fetchArtistMetadata") {
        methods.push("fetchArtistMetadata")
    } else if has("fetchArtistIntro") {
        methods.push("fetchArtistIntro")
    }
    if has("fetchAlbumMetadata") {
        methods.push("fetchAlbumMetadata")
    }
    Some(json!([
        a[1].as_bool()?,
        methods,
        usage_key(&a[3])?,
        usage_key(&a[4])?,
        a[5]
    ]))
}
pub(crate) fn context_matches(p: &str, saved: Option<&str>, current: Option<&str>) -> bool {
    let (Some(a), Some(b)) = (
        saved.filter(|s| !s.is_empty()),
        current.filter(|s| !s.is_empty()),
    ) else {
        return false;
    };
    a == b
        || matches!(p, "ncm" | "platform.ncm")
            && public_ncm(a).is_some_and(|k| Some(k) == public_ncm(b))
}
fn valid_language(s: &str) -> bool {
    matches!(s, "zh-Hans" | "zh-Hant" | "en")
}
fn languages(l: &str) -> &'static [&'static str] {
    match l {
        "en" => &["en", "und", "ja"],
        "zh-Hant" => &["zh-Hant", "zh", "zh-Hans", "en", "und", "ja"],
        _ => &["zh-Hans", "zh", "zh-Hant", "en", "und", "ja"],
    }
}
fn family(l: &str) -> String {
    let l = l.to_ascii_lowercase();
    let mut bits = l.split('-');
    match (bits.next(), bits.next()) {
        (Some("zh"), Some("hans" | "cn" | "sg")) => "zh-Hans".into(),
        (Some("zh"), Some("hant" | "tw" | "hk" | "mo")) => "zh-Hant".into(),
        (Some("en"), _) => "en".into(),
        _ => l,
    }
}
fn subject(c: &Connection, id: &str) -> DbResult<(i64, Option<String>)> {
    c.query_row("SELECT coalesce(s.revision,0)+coalesce(l.revision,0),CASE WHEN l.state='confirmed' THEN l.target_id END
      FROM catalog_entities e LEFT JOIN metadata_subjects s ON s.id=e.id LEFT JOIN metadata_identity_links l ON l.entity_id=e.id AND l.kind=e.kind
      WHERE e.id=? AND e.kind IN ('release','album_project')",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.ok_or_else(stale)
}
fn project(c: &Connection, parent: &str) -> DbResult<Option<String>> {
    Ok(c.query_row(
        "SELECT project_id FROM catalog_release_projects WHERE release_id=?",
        [parent],
        |r| r.get(0),
    )
    .optional()?)
}
fn check_scope(c: &Connection, parent: &str, id: &str) -> DbResult<()> {
    if id != parent && project(c, parent)?.as_deref() != Some(id) {
        return Err(stale());
    }
    Ok(())
}
fn permitted(f: &Value, ctx: &Context, source: &str, now: i64) -> bool {
    if let Some(u) = f.get("usage")
        && (u["display"] != true
            || u["cache"] != true
            || u.get("expiresAt")
                .is_some_and(|e| e.as_i64().is_none_or(|e| e <= now)))
    {
        return false;
    }
    f["sourceProvider"].as_str().is_none_or(|p| {
        context_matches(
            p,
            f["providerContext"].as_str(),
            ctx.providers.get(p).map(String::as_str),
        ) && (f["usage"]["crossSource"] == true || p == source)
    })
}
fn fact(v: Value) -> Option<Fact> {
    let a = &v["attribution"];
    Some(Fact {
        field: v["field"].as_str()?.into(),
        value: v["value"].as_str()?.into(),
        language: text(&v, "language"),
        attribution: Credit {
            provider: a["provider"].as_str()?.into(),
            attribution: text(a, "attribution"),
            license: text(a, "license"),
            license_url: text(a, "licenseUrl"),
            revision: text(a, "revision"),
            url: text(a, "url"),
        },
    })
}
fn selected<'a>(facts: &'a [Fact], l: &str, ok: impl Fn(&Fact) -> bool) -> Option<&'a Fact> {
    for field in ["introduction", "description"] {
        for lang in languages(l) {
            if let Some(f) = facts
                .iter()
                .find(|f| f.field == field && family(&f.language) == *lang && ok(f))
            {
                return Some(f);
            }
        }
    }
    None
}
#[derive(Default)]
struct Historical {
    text: Option<String>,
    personal: bool,
    clear: bool,
    conflict: bool,
    has_material: bool,
}
fn historical(c: &Connection, id: &str) -> DbResult<Historical> {
    let mut st=c.prepare_cached("SELECT a.payload,a.disposition,
        (SELECT p.disposition FROM metadata_legacy_provenance p WHERE p.plugin_id=a.plugin_id AND p.legacy_id=a.legacy_id AND p.snapshot_revision=-1 AND p.field='description' AND p.value=json_quote(json_extract(a.payload,'$.description')))
        FROM metadata_legacy_bindings b JOIN metadata_legacy_albums a USING(plugin_id,legacy_id) JOIN metadata_legacy_documents d USING(plugin_id)
        WHERE b.entity_id=? AND d.state='published' ORDER BY a.plugin_id,a.legacy_id LIMIT 8")?;
    let mut h = Historical::default();
    let mut texts = Vec::new();
    let mut rows = st.query([id])?;
    while let Some(r) = rows.next()? {
        let v: Value = serde_json::from_str(&r.get::<_, String>(0)?)?;
        let raw = text(&v, "description");
        let mut units = 0;
        let s: String = raw
            .chars()
            .take_while(|ch| {
                units += ch.len_utf16();
                units <= 20000
            })
            .collect();
        let manual = r.get::<_, Option<String>>(2)?.as_deref() == Some("manual");
        let clear = manual && (v["description"].is_null() || v["description"] == "");
        let conflict = r.get::<_, String>(1)? == "conflict";
        h.has_material |= clear || !s.is_empty();
        h.clear |= clear;
        h.conflict |= conflict;
        if !conflict && (clear || !s.is_empty()) {
            texts.push((
                s,
                manual || v["descriptionSource"]["method"] == "external-ai",
            ));
        }
    }
    h.personal = texts.iter().any(|v| v.1);
    if h.personal {
        texts.retain(|v| v.1)
    }
    if let Some((v, _)) = texts.first()
        && !v.is_empty()
        && texts.iter().all(|p| p.0 == *v)
    {
        h.text = Some(v.clone())
    }
    Ok(h)
}
fn read(c: &Connection, id: &str, l: &str, ctx: &Context, now: i64) -> DbResult<(Detail, bool)> {
    let (revision, target) = subject(c, id)?;
    let source:String=c.query_row("SELECT CASE WHEN count(DISTINCT s.provider)=1 THEN min(s.provider) ELSE 'local' END FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id=b.source_id WHERE b.entity_id=?",[id],|r|r.get(0))?;
    let mut ranked = Vec::new();
    if let Some(t) = &target {
        let mut st=c.prepare_cached("SELECT payload FROM metadata_facts WHERE target_id=? AND field<>'artwork' ORDER BY provider,field,language LIMIT 32")?;
        let mut rows = st.query([t])?;
        while let Some(r) = rows.next()? {
            let v: Value = serde_json::from_str(&r.get::<_, String>(0)?)?;
            if !permitted(&v, ctx, &source, now) {
                continue;
            }
            let rank = if source != "local" && v["sourceProvider"] == source {
                0
            } else if v["attribution"]["provider"] == "wikipedia" {
                1
            } else if v["sourceProvider"].is_string() {
                3
            } else {
                2
            };
            if let Some(f) = fact(v) {
                ranked.push((rank, f))
            }
        }
    }
    ranked.sort_by_key(|p| p.0);
    let facts: Vec<_> = ranked.into_iter().map(|v| v.1).collect();
    let preferred: Option<String> = c
        .query_row(
            "SELECT provider FROM metadata_source_preferences WHERE entity_id=?",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let manual: Option<Manual> = c
        .query_row(
            "SELECT payload FROM metadata_overrides WHERE entity_id=?",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(|s| serde_json::from_str(&s))
        .transpose()?;
    let chosen = preferred
        .as_ref()
        .and_then(|p| selected(&facts, l, |f| &f.attribution.provider == p));
    let best = chosen
        .or_else(|| {
            if source == "local" {
                selected(&facts, l, |f| f.attribution.provider != "platform.ncm")
            } else {
                None
            }
        })
        .or_else(|| selected(&facts, l, |_| true));
    let h = if source == "local" {
        historical(c, id)?
    } else {
        Historical::default()
    };
    let intro = if let Some(m) = &manual {
        (m.mode == "value").then(|| Prose {
            value: m.value.clone(),
            language: m.language.clone(),
            origin: "manual".into(),
            attribution: None,
        })
    } else if h.clear {
        None
    } else if let Some(t) = &h.text
        && (h.personal
            || best.is_none()
            || chosen.is_none() && best.is_some_and(|f| f.attribution.provider == "platform.ncm"))
    {
        Some(Prose {
            value: t.clone(),
            language: "und".into(),
            origin: "imported".into(),
            attribution: None,
        })
    } else {
        best.map(|f| Prose {
            value: f.value.clone(),
            language: f.language.clone(),
            origin: "external".into(),
            attribution: Some(f.attribution.clone()),
        })
    };
    let hint = if manual.as_ref().is_some_and(|m| m.mode == "clear") {
        "已隐藏介绍"
    } else if h.clear && h.conflict {
        "历史手工介绍存在冲突，请核对后编辑介绍。"
    } else if h.clear {
        "已隐藏介绍"
    } else if target.is_some() {
        "身份已确认，暂无介绍"
    } else {
        "尚未确认身份，暂无介绍"
    };
    let options = facts
        .iter()
        .filter(|f| {
            matches!(f.field.as_str(), "introduction" | "description")
                && languages(l).contains(&family(&f.language).as_str())
        })
        .map(|f| f.attribution.provider.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let project_ok = intro.is_none() && manual.is_none() && !h.has_material;
    Ok((
        Detail {
            entity: id.into(),
            revision,
            language: l.into(),
            manual,
            hint: hint.into(),
            project_prose: false,
            introduction: intro,
            preferred_available: preferred.is_none() || chosen.is_some(),
            preferred,
            providers: options,
            facts,
        },
        project_ok,
    ))
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub count: usize,
    pub sample: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectPage {
    pub items: Vec<Subject>,
    pub total: usize,
    pub offset: usize,
    pub projects: usize,
    #[serde(skip)]
    pub date_ids: Vec<String>,
}
impl SubjectPage {
    pub fn select(&self, requested: Option<&str>) -> Option<&Subject> {
        self.items
            .iter()
            .find(|r| Some(r.id.as_str()) == requested)
            .or_else(|| (self.total == 1).then(|| self.items.first()).flatten())
    }
}
impl Browser {
    /// The album collection can contain several source identities, and a manual album version
    /// can replace a source identity for metadata without replacing its physical rating target.
    pub fn subjects(
        &self,
        members: &[String],
        project: bool,
        offset: usize,
        t: Option<&Token>,
    ) -> DbResult<(Token, SubjectPage)> {
        self.context_snapshot(t,|c,t,_|{
            let keys=serde_json::to_string(members)?;
            let mut st=c.prepare_cached("WITH selected AS (
                SELECT s.release AS id,count(*) n FROM json_each(?1) m JOIN catalog_native_bindings s ON s.provider='local' AND s.track_id=m.value
                WHERE s.release IS NOT NULL AND s.availability<>'missing' AND EXISTS(SELECT 1 FROM tracks t WHERE t.id=s.track_id)
                AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id)
                AND EXISTS(SELECT 1 FROM catalog_memberships b WHERE b.source_id=s.id) GROUP BY s.release
            ), refs AS (
                SELECT id,n,0 project FROM selected UNION ALL SELECT p.project_id,sum(s.n),1 FROM selected s JOIN catalog_release_projects p ON s.id=p.release_id GROUP BY p.project_id
            ) SELECT r.id,r.n,e.title,e.artist,r.project FROM refs r JOIN catalog_entities e ON e.id=r.id ORDER BY e.title COLLATE NOCASE,r.id")?;
            let rows=st.query_map([keys],|r|Ok((Subject{id:r.get(0)?,count:r.get(1)?,title:r.get(2)?,artist:r.get(3)?,sample:String::new()},r.get::<_,bool>(4)?)))?.collect::<Result<Vec<_>,_>>()?;
            let projects=rows.iter().filter(|(_,p)|*p).count();
            let date_ids=if rows.len()<=8{rows.iter().filter(|(_,p)|!*p).map(|(s,_)|s.id.clone()).collect()}else{Vec::new()};
            let subjects=rows.into_iter().filter(|(_,p)|*p==project).map(|(v,_)|v).collect::<Vec<_>>();
            let total=subjects.len();let offset=if offset<total{offset}else{0};
            let mut items=subjects.into_iter().skip(offset).take(6).collect::<Vec<_>>();
            if total>1{
                let mut sample=c.prepare_cached("SELECT s.payload,s.provider FROM catalog_native_entity_sources b JOIN catalog_sources s ON s.id=b.source_id WHERE b.entity_id=? ORDER BY s.id LIMIT 1")?;
                for row in &mut items{if let Some((raw,p))=sample.query_row([&row.id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?{
                    let v:Value=serde_json::from_str(&raw)?;row.sample=[display(&v,"title"),display(&v,"album"),p].into_iter().filter(|s|!s.is_empty()).collect::<Vec<_>>().join(" · ");
                }}
            }
            Ok((t,SubjectPage{items,total,offset,projects,date_ids}))
        })
    }
}
impl Browser {
    pub fn metadata(&self, parent: &str, id: &str, l: &str, t: &Token) -> DbResult<Detail> {
        self.metadata_view(parent, id, l, t, true)
    }
    pub fn metadata_view(
        &self,
        parent: &str,
        id: &str,
        l: &str,
        t: &Token,
        project_fallback: bool,
    ) -> DbResult<Detail> {
        if !valid_language(l) {
            return Err(DbError::invalid_arg("介绍语言无效"));
        }
        self.context_snapshot(Some(t), |c, _, ctx| {
            check_scope(c, parent, id)?;
            let now = now_epoch_ms();
            let (mut d, project_ok) = read(c, id, l, ctx, now)?;
            if project_fallback
                && project_ok
                && id == parent
                && let Some(pr) = project(c, parent)?
                && let Some(prose) = read(c, &pr, l, ctx, now)?.0.introduction
            {
                d.introduction = Some(prose);
                d.project_prose = true;
            }
            Ok(d)
        })
    }
    /// Only the curation editor needs the replacement/reset controls. Never load image bytes for a song list header.
    pub fn artwork_mode(&self, id: &str, token: &Token) -> DbResult<Option<String>> {
        self.context_snapshot(Some(token), |c, _, _| {
            subject(c, id)?;
            let raw: Option<String> = c
                .query_row(
                    "SELECT payload FROM metadata_artwork_overrides WHERE entity_id=?",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(raw.map(|raw| {
                let v: Value = serde_json::from_str(&raw).unwrap_or_default();
                if v["mode"] == "value"
                    && v["dataUrl"]
                        .as_str()
                        .is_some_and(crate::personal_artwork::valid_import)
                {
                    "value"
                } else if v["mode"] == "clear" {
                    "clear"
                } else {
                    "invalid"
                }
                .to_owned()
            }))
        })
    }
    pub fn change_metadata(
        &self,
        parent: &str,
        id: &str,
        t: &Token,
        revision: i64,
        edit: &Edit,
    ) -> DbResult<()> {
        self.db.write_raw(|conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let context = self.context.read();
            Self::token(&tx, &context, Some(t))?;
            check_scope(&tx, parent, id)?;
            let actual = subject(&tx, id)?.0;
            if actual != revision {
                return Err(DbError::StaleRevision {
                    expected: revision,
                    actual,
                });
            }
            let now = now_epoch_ms();
            tx.execute(
                "INSERT OR IGNORE INTO metadata_subjects(id) VALUES(?)",
                [id],
            )?;
            store_edit(&tx, id, edit, now)?;
            tx.execute(
                "UPDATE metadata_subjects SET revision=revision+1 WHERE id=?",
                [id],
            )?;
            crate::library::bump_browse_revision_tx(&tx, "metadata", now)?;
            if t.expires_at.is_some_and(|e| e <= now_epoch_ms()) {
                return Err(stale());
            }
            tx.commit()?;
            Ok(())
        })
    }
}

fn store_edit(tx: &Connection, id: &str, edit: &Edit, now: i64) -> DbResult<()> {
    match edit {
        Edit::Reset => {
            tx.execute("DELETE FROM metadata_overrides WHERE entity_id=?", [id])?;
        }
        Edit::Value { language, .. } | Edit::Clear { language } => {
            let (mode, value) = if let Edit::Value { value, .. } = edit {
                if value.trim().is_empty()
                    || value.contains('\0')
                    || value.encode_utf16().count() > 20_000
                {
                    return Err(DbError::invalid_arg("请输入有效介绍，最多 20,000 个字符"));
                }
                ("value", value.as_str())
            } else {
                ("clear", "")
            };
            if !valid_language(language) {
                return Err(DbError::invalid_arg("介绍语言无效"));
            }
            let override_ = Manual {
                mode: mode.into(),
                value: value.into(),
                language: language.clone(),
                updated_at: now,
            };
            tx.execute("INSERT INTO metadata_overrides VALUES(?,?) ON CONFLICT(entity_id) DO UPDATE SET payload=excluded.payload",params![id,serde_json::to_string(&override_)?])?;
        }
        Edit::Artwork(edit) => {
            use crate::personal_artwork::ArtworkEdit::*;
            let v = match edit {
                Value(Some(image)) => {
                    Some(json!({"mode":"value","dataUrl":image.data_url(),"updatedAt":now}))
                }
                Value(None) => return Err(DbError::invalid_arg("请选择有效图片")),
                Clear => Some(json!({"mode":"clear","updatedAt":now})),
                Reset => None,
            };
            if let Some(v) = v {
                tx.execute("INSERT INTO metadata_artwork_overrides VALUES(?,?) ON CONFLICT(entity_id) DO UPDATE SET payload=excluded.payload",params![id,v.to_string()])?;
            } else {
                tx.execute(
                    "DELETE FROM metadata_artwork_overrides WHERE entity_id=?",
                    [id],
                )?;
            }
        }
        Edit::Provider(provider) => {
            if provider.as_ref().is_some_and(|p| {
                p.is_empty()
                    || p.len() > 118
                    || !p.as_bytes()[0].is_ascii_alphanumeric()
                    || !p.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b)
                    })
            }) {
                return Err(DbError::invalid_arg("介绍资料源无效"));
            }
            tx.execute("INSERT INTO metadata_source_preferences VALUES(?,?,?) ON CONFLICT(entity_id) DO UPDATE SET provider=excluded.provider,updated_at=excluded.updated_at",params![id,provider,now])?;
        }
    }
    Ok(())
}
/// Returns a local calendar date without advancing it to another time zone.
pub fn calendar_date(raw: &str) -> Option<String> {
    fn digits(s: &str, n: usize) -> Option<u32> {
        (s.len() == n && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    }
    let s = raw.trim();
    let (date, clock) = s.split_once('T').map_or((s, None), |(d, t)| (d, Some(t)));
    let sep = if date.contains('/') { '/' } else { '-' };
    let mut parts = date.split(sep);
    let y = digits(parts.next()?, 4)?;
    if y == 0 {
        return None;
    }
    let month = parts.next().map(|m| digits(m, 2)).unwrap_or(Some(0))?;
    let day = parts.next().map(|d| digits(d, 2)).unwrap_or(Some(0))?;
    if parts.next().is_some()
        || month > 12
        || date.len() > 4 && month == 0
        || date.len() > 7 && day == 0
    {
        return None;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    if day > 0
        && day
            > [
                31,
                if leap { 29 } else { 28 },
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ][month as usize - 1]
    {
        return None;
    }
    if let Some(t) = clock {
        if day == 0 {
            return None;
        }
        let t = if let Some(t) = t.strip_suffix('Z') {
            t
        } else if let Some(at) = t.find(['+', '-']) {
            let z = &t[at + 1..];
            if !(z.len() == 4 || z.len() == 5 && z.as_bytes()[2] == b':')
                || digits(z.get(..2)?, 2)? > 23
                || digits(z.get(z.len() - 2..)?, 2)? > 59
            {
                return None;
            }
            &t[..at]
        } else {
            t
        };
        let mut p = t.split(':');
        if digits(p.next()?, 2)? > 23 || digits(p.next()?, 2)? > 59 {
            return None;
        }
        if let Some(s) = p.next() {
            let (sec, frac) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
            if digits(sec, 2)? > 59
                || frac.is_some_and(|s| s.is_empty() || !s.bytes().all(|n| n.is_ascii_digit()))
            {
                return None;
            }
        }
        if p.next().is_some() {
            return None;
        }
    }
    Some(date.replace('/', "-"))
}
pub fn date_label(raw: &str) -> Option<String> {
    let v = calendar_date(raw)?;
    let mut p = v.split('-');
    let mut s = format!("{}年", p.next()?);
    if let Some(m) = p.next() {
        s.push_str(&format!("{}月", m.parse::<u32>().ok()?));
    }
    if let Some(d) = p.next() {
        s.push_str(&format!("{}日", d.parse::<u32>().ok()?));
    }
    Some(s)
}
impl Browser {
    pub fn collection_date(&self, releases: &[String], t: &Token) -> DbResult<Option<Fact>> {
        if releases.is_empty() {
            return Ok(None);
        }
        self.context_snapshot(Some(t), |c, _, ctx| {
            let mut target = None;
            for id in releases {
                let Some(id) = subject(c, id)?.1 else {
                    return Ok(None);
                };
                if target.as_ref().is_some_and(|t| t != &id) {
                    return Ok(None);
                }
                target = Some(id)
            }
            let mut st = c.prepare_cached(
                "SELECT payload FROM metadata_facts WHERE target_id=? AND field='releaseDate'",
            )?;
            let mut row = st.query([target])?;
            let mut options = Vec::new();
            let now = now_epoch_ms();
            while let Some(r) = row.next()? {
                let v: Value = serde_json::from_str(&r.get::<_, String>(0)?)?;
                if !permitted(&v, ctx, "local", now) {
                    continue;
                }
                let rank = if v["attribution"]["provider"] == "musicbrainz" {
                    0
                } else if v["sourceProvider"].is_string() {
                    2
                } else {
                    1
                };
                if let Some(mut f) = fact(v)
                    && let Some(d) = calendar_date(&f.value)
                {
                    f.value = d;
                    options.push((rank, f));
                }
            }
            options.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| a.1.attribution.provider.cmp(&b.1.attribution.provider))
            });
            Ok(options.into_iter().next().map(|v| v.1))
        })
    }
}
