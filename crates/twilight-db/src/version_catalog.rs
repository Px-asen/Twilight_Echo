//! The version picker uses source identity, not physical catalog entity ID or display title.
//! Keep membership order and key metadata; hydrate local recordings for the requested page.
use crate::{
    DbError, DbResult, TwilightDb,
    collection_search::{self, Kind},
    library::{self, get_browse_revision_conn},
    logical_tracks::title_order,
    music_search,
    pinyin::get_pinyin_initials,
    playlist_migration::{source_key, track_source},
    search_relevance::normalize,
    version_rules::{Domain, Scope},
    version_store::{self, Snapshot},
};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
#[derive(Clone, Debug)]
enum Member {
    Library(String),
    Cached(Arc<Value>),
}
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct Row {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub provider: String,
    pub count: usize,
    pub description: String,
}
#[derive(Clone, Debug)]
struct Item {
    row: Row,
    search: String,
    members: Vec<Member>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Token {
    library: i64,
    playlists: i64,
}
fn token(c: &Connection) -> DbResult<Token> {
    Ok(Token {
        library: get_browse_revision_conn(c, "library")?,
        playlists: get_browse_revision_conn(c, "playlists")?,
    })
}
#[derive(Clone, Debug)]
pub struct Catalog {
    pub scope: Scope,
    pub rules: Snapshot,
    stamp: Token,
    items: Arc<[Item]>,
    lookup: Arc<HashMap<String, usize>>,
    descriptions: Arc<HashMap<String, String>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct DetailRow {
    pub id: String,
    pub title: String,
    pub source: String,
    pub disc: Option<i64>,
    pub number: Option<i64>,
    pub duration: f64,
    pub format: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct Page<T> {
    pub offset: usize,
    pub total: usize,
    pub items: Vec<T>,
}
fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn owner(v: &Value) -> &str {
    let s = field(v, "albumArtist");
    if s.is_empty() { field(v, "artist") } else { s }
}
fn blob(v: &Value) -> String {
    let fields = ["title", "artist", "album"].map(|k| field(v, k));
    fields
        .iter()
        .map(|s| normalize(s))
        .chain(fields.iter().map(|s| get_pinyin_initials(s)))
        .collect::<Vec<_>>()
        .join("\0")
}
fn check(c: &AtomicBool) -> DbResult<()> {
    if c.load(Ordering::Acquire) {
        return Err(DbError::invalid_arg("已取消读取版本来源"));
    }
    Ok(())
}
fn descriptors(d: &Domain) -> HashMap<String, String> {
    let fam: HashMap<_, _> = d
        .families
        .iter()
        .flat_map(|f| f.versions.iter().map(move |v| (v, f)))
        .collect();
    let mut out = HashMap::new();
    for v in &d.versions {
        for s in &v.sources {
            let mut text = format!("{} · {} 个来源", v.label, v.sources.len());
            if let Some(f) = fam.get(&v.id) {
                text += &format!(" · {} 个关联版本", f.versions.len())
            }
            if v.preferred_source.as_ref() == Some(s) {
                text += " · 偏好来源"
            }
            if fam
                .get(&v.id)
                .is_some_and(|f| f.preferred_version.as_ref() == Some(&v.id))
            {
                text += " · 偏好版本"
            }
            out.insert(s.clone(), text);
        }
    }
    out
}
pub fn related(d: &Domain, key: &str) -> HashSet<String> {
    let Some(v) = d
        .versions
        .iter()
        .find(|v| v.sources.iter().any(|s| s == key))
    else {
        return HashSet::from([key.into()]);
    };
    if let Some(f) = d.families.iter().find(|f| f.versions.contains(&v.id)) {
        let ids: HashSet<_> = f.versions.iter().collect();
        return d
            .versions
            .iter()
            .filter(|v| ids.contains(&v.id))
            .flat_map(|v| v.sources.iter().cloned())
            .collect();
    }
    v.sources.iter().cloned().collect()
}
pub fn changes(
    scope: Scope,
    before: &crate::version_rules::Graph,
    after: &crate::version_rules::Graph,
    selected: &[String],
) -> Vec<(String, String, String)> {
    let a = descriptors(before.domain(scope));
    let b = descriptors(after.domain(scope));
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let selected_set: HashSet<_> = selected.iter().collect();
    for key in before
        .domain(scope)
        .versions
        .iter()
        .chain(after.domain(scope).versions.iter())
        .flat_map(|v| v.sources.iter())
        .chain(selected.iter())
    {
        if !seen.insert(key) {
            continue;
        }
        let from = a.get(key).map_or("自动匹配 · 无人工覆盖", String::as_str);
        let to = b.get(key).map_or("自动匹配 · 无人工覆盖", String::as_str);
        if from != to || selected_set.contains(key) {
            result.push((key.clone(), from.into(), to.into()));
        }
    }
    result
}
impl Catalog {
    pub fn load(db: &TwilightDb, scope: Scope, cancel: &AtomicBool) -> DbResult<Self> {
        db.read(|c|{
   let tx=c.unchecked_transaction()?;let stamp=token(&tx)?;let rules=version_store::read_conn(&tx,db)?;
   let mut items=Vec::new();let mut lookup=HashMap::new();let mut sources=HashSet::new();
   let mut add=|key:String,title:String,artist:String,provider:String,search:String,members:Vec<Member>|{
      let count=members.len();lookup.insert(key.clone(),items.len());items.push(Item{row:Row{key,title,artist,provider,count,description:String::new()},search,members});
   };
   if scope==Scope::Albums{
      let mut groups=collection_search::groups(&tx,Kind::Albums,Some(cancel))?;
      groups.sort_by(|a,b|title_order(field(&a.summary,"name"),field(&b.summary,"name")).then_with(||title_order(field(&a.summary,"id"),field(&b.summary,"id"))));
      for group in groups{check(cancel)?;let s=group.summary;let title=field(&s,"name");let artist=field(&s,"artist");let key=json!(["album","local",s["id"]]).to_string();
       add(key,title.into(),artist.into(),"local".into(),normalize(&format!("{title} {artist}")),group.members.into_iter().map(Member::Library).collect());
      }
   }else{
      let sql=format!("{},x.source_payload_json AS raw_payload FROM tracks t LEFT JOIN track_ext x ON x.track_id=t.id ORDER BY t.rowid_seq", library::TRACK_SELECT_COLS);
      let mut st=tx.prepare(&sql)?;let mut rows=st.query([])?;while let Some(r)=rows.next()?{check(cancel)?;
         let t=library::row_to_track_record(r)?;let v=music_search::track_data_with_payload(&t,r.get::<_,Option<String>>("raw_payload")?.as_deref())?;let key=source_key(&v)?;
         if sources.insert(key.clone()){add(key,t.title,owner(&v).into(),t.source,blob(&v),vec![Member::Library(t.id)])}
      }
   }
   drop(add);
   // Per playlist the committed snapshot map precedes imported entries' manual binding
   // and resolution. Those two sources may be distinct even when their public IDs match.
   let sql=include_str!("version_playlist_sources.sql");
   let mut st=tx.prepare(sql)?;let mut rows=st.query([])?;while let Some(r)=rows.next()?{check(cancel)?;
       let v:Value=serde_json::from_str(&r.get::<_,String>(0)?)?;let key=source_key(&v)?;if !sources.insert(key.clone()){continue}
       let provider=track_source(field(&v,"id"),&v);
       let (key,title)=if scope==Scope::Albums{if provider=="local"{continue} (json!(["album",provider,collection_search::album_key(&v)]).to_string(),field(&v,"album"))}else{(key,field(&v,"title"))};
       if let Some(index)=lookup.get(&key){let item=&mut items[*index];item.members.push(Member::Cached(Arc::new(v)));item.row.count=item.members.len();}
       else{lookup.insert(key.clone(),items.len());items.push(Item{row:Row{key,title:title.into(),artist:owner(&v).into(),provider,count:1,description:String::new()},search:blob(&v),members:vec![Member::Cached(Arc::new(v))]})}
   }
   drop(rows);drop(st);tx.commit()?;let descriptions=Arc::new(descriptors(rules.graph.domain(scope)));Ok(Self{scope,rules,stamp,items:items.into(),lookup:Arc::new(lookup),descriptions})
 })
    }
    pub fn reload(&self, db: &TwilightDb, cancel: &AtomicBool) -> DbResult<Self> {
        let new_rules = db.read(|c| {
            let tx = c.unchecked_transaction()?;
            if token(&tx)? != self.stamp {
                return Ok(None);
            }
            let s = version_store::read_conn(&tx, db)?;
            tx.commit()?;
            Ok(Some(s))
        })?;
        match new_rules {
            Some(rules) => {
                let descriptions = Arc::new(descriptors(rules.graph.domain(self.scope)));
                Ok(Self {
                    rules,
                    descriptions,
                    ..self.clone()
                })
            }
            None => Self::load(db, self.scope, cancel),
        }
    }
    pub fn check_current(&self, db: &TwilightDb) -> DbResult<()> {
        db.read(|c| {
            let tx = c.unchecked_transaction()?;
            self.fence(&tx)?;
            tx.commit()?;
            Ok(())
        })
    }
    fn fence(&self, c: &Connection) -> DbResult<()> {
        if token(c)? != self.stamp {
            return Err(DbError::invalid_arg("曲库或歌单已变化，请重新读取版本来源"));
        }
        version_store::fence(c, &self.rules)
    }
    pub fn page(&self, query: &str, only: Option<&HashSet<String>>, requested: usize) -> Page<Row> {
        let q = normalize(query);
        let raw = query.trim().to_lowercase();
        let descriptions = &self.descriptions;
        let mut offset = requested;
        let mut total = 0;
        let mut rows = Vec::new();
        for item in self.items.iter() {
            let k = &item.row.key;
            let desc = descriptions.get(k);
            if only.is_some_and(|s| !s.contains(k))
                || (!item.search.contains(&q)
                    && !desc.is_some_and(|d| format!("{d} {k}").to_lowercase().contains(&raw)))
            {
                continue;
            }
            if total >= offset && rows.len() < 50 {
                let mut r = item.row.clone();
                r.description = desc
                    .cloned()
                    .unwrap_or_else(|| "自动匹配 · 无人工覆盖".into());
                rows.push(r);
            }
            total += 1;
        }
        for v in &self.rules.graph.domain(self.scope).versions {
            for k in &v.sources {
                if self.lookup.contains_key(k) || only.is_some_and(|s| !s.contains(k)) {
                    continue;
                }
                let desc = descriptions.get(k).cloned().unwrap_or_default();
                let local = if self.scope == Scope::Albums {
                    k.starts_with("[\"album\",\"local\",")
                } else {
                    k.starts_with("[\"local\",")
                };
                if local && only.is_none() && raw.is_empty() {
                    continue;
                }
                if !format!("{desc} {k}").to_lowercase().contains(&raw) {
                    continue;
                }
                if total >= offset && rows.len() < 50 {
                    rows.push(Row {
                        key: k.clone(),
                        title: v.label.clone(),
                        artist: "此来源未载入".into(),
                        provider: k.clone(),
                        count: 0,
                        description: desc,
                    });
                }
                total += 1;
            }
        }
        if offset >= total && offset > 0 {
            offset = total.saturating_sub(1) / 50 * 50;
            return self.page(query, only, offset);
        }
        Page {
            offset,
            total,
            items: rows,
        }
    }
    fn track(c: &Connection, m: &Member) -> DbResult<Value> {
        match m {
            Member::Cached(v) => Ok(v.as_ref().clone()),
            Member::Library(id) => {
                let t = library::get_track_by_id_conn(c, id)?
                    .ok_or_else(|| DbError::NotFound("曲目已移除".into()))?;
                let mut v = music_search::track_data(c, &t)?;
                v["trackNumber"] = json!(t.track_number);
                v["discNumber"] = json!(t.disc_number);
                Ok(v)
            }
        }
    }
    pub fn details(&self, db: &TwilightDb, key: &str, offset: usize) -> DbResult<Page<DetailRow>> {
        db.read(|c| {
            let tx = c.unchecked_transaction()?;
            self.fence(&tx)?;
            let members = self
                .lookup
                .get(key)
                .map_or(&[][..], |&i| self.items[i].members.as_slice());
            let mut items = Vec::new();
            for m in members.iter().skip(offset).take(50) {
                let v = Self::track(&tx, m)?;
                items.push(DetailRow {
                    id: field(&v, "id").into(),
                    title: field(&v, "title").into(),
                    source: track_source(field(&v, "id"), &v),
                    disc: v["discNumber"].as_i64(),
                    number: v["trackNumber"].as_i64(),
                    duration: v["duration"].as_f64().unwrap_or_default(),
                    format: field(&v, "format").into(),
                });
            }
            tx.commit()?;
            Ok(Page {
                offset,
                total: members.len(),
                items,
            })
        })
    }
    pub fn playback_plan(
        &self,
        db: &TwilightDb,
        key: &str,
        cancel: &AtomicBool,
    ) -> DbResult<Vec<(String, Value)>> {
        let key = self.rules.graph.domain(self.scope).preferred(key)?;
        let i = self.lookup.get(key).ok_or_else(|| {
            DbError::invalid_arg("偏好来源已不在曲库中，关系仍保留，可重新关联其他来源")
        })?;
        db.read(|c| {
            let tx = c.unchecked_transaction()?;
            self.fence(&tx)?;
            let mut items = Vec::new();
            for m in &self.items[*i].members {
                check(cancel)?;
                let v = Self::track(&tx, m)?;
                let provider = track_source(field(&v, "id"), &v);
                if provider == "local" && matches!(m, Member::Cached(_)) {
                    // A playlist may retain an old physical source after its ID was reused.
                    let active = library::get_track_by_id_conn(&tx, field(&v, "id"))?
                        .ok_or_else(|| DbError::NotFound("偏好本地来源已不在曲库中".into()))?;
                    if source_key(&music_search::track_data(&tx, &active)?)? != source_key(&v)? {
                        return Err(DbError::invalid_arg(
                            "曲目 ID 已指向另一个来源，未更换播放队列",
                        ));
                    }
                }
                items.push((provider, v));
            }
            tx.commit()?;
            Ok(items)
        })
    }
    pub fn create_queue(
        &self,
        db: &TwilightDb,
        key: &str,
        items: &[crate::queue::QueueInsertItem],
        cancel: &AtomicBool,
    ) -> DbResult<crate::queue::LibraryQueueSnapshot> {
        db.write(|tx| {
            self.fence(tx)?;
            check(cancel)?;
            let resolved = self.rules.graph.domain(self.scope).preferred(key)?;
            let members = &self.items[*self
                .lookup
                .get(resolved)
                .ok_or_else(|| DbError::NotFound("偏好来源已不在曲库中".into()))?]
            .members;
            if items.len() != members.len()
                || !items.iter().zip(members).all(|(item, m)| {
                    item.track_id
                        == match m {
                            Member::Library(id) => id.as_str(),
                            Member::Cached(v) => field(v, "id"),
                        }
                })
            {
                return Err(DbError::invalid_arg("准备的播放队列与所选版本不一致"));
            }
            let q = crate::queue::create_queue_tx(
                tx,
                None,
                items,
                crate::queue::QueueOrder::Original,
                Some(crate::queue::QueuePlayMode::Sequential),
                Some(0),
                "version",
                Some(&json!({"key":key}).to_string()),
            )?;
            check(cancel)?;
            Ok(q)
        })
    }
}
