use std::collections::HashMap;

use crate::{
    DbResult, TwilightDb,
    library::LibraryCollectionSummary,
    pinyin::{build_zh_sort_key, collection_index_letter, get_pinyin_initials},
    search::normalize_search_text,
};
use rusqlite::{Connection, functions::FunctionFlags};

fn path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if matches!(c, '/' | '\\') {
            if !out.ends_with('/') {
                out.push('/');
            }
        } else {
            out.push(c);
        }
    }
    out.truncate(out.trim_end_matches('/').len());
    out
}
fn contains(root: &str, p: &str) -> bool {
    p == root
        || p.strip_prefix(root)
            .is_some_and(|tail| tail.starts_with('/'))
}

struct Roots(Vec<(String, String)>);
impl Roots {
    fn new(roots: &[String]) -> Self {
        Self(
            roots
                .iter()
                .map(|s| (path(s).to_lowercase(), s.clone()))
                .collect(),
        )
    }
    fn directory(&self, file: &str, metadata: Option<&str>) -> String {
        let file = path(file);
        let parent = file.rsplit_once('/').map_or("", |(dir, _)| dir);
        let dir = path(
            metadata
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .unwrap_or(parent),
        );
        if self.0.is_empty() {
            return dir;
        }
        let fk = file.to_lowercase();
        let dk = dir.to_lowercase();
        let mut in_root = false;
        for (r, _) in &self.0 {
            if contains(r, &fk) {
                in_root = true;
                if !contains(r, &dk) {
                    return parent.to_owned();
                }
            }
        }
        if in_root { dir } else { String::new() }
    }
}
pub(crate) fn register(c: &Connection) -> DbResult<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    c.create_scalar_function("te_folder_directory", 3, flags, |ctx| {
        let roots = ctx.get_or_create_aux(
            2,
            |v| -> Result<_, Box<dyn std::error::Error + Send + Sync>> {
                Ok(Roots::new(&serde_json::from_str::<Vec<String>>(
                    v.as_str()?,
                )?))
            },
        )?;
        Ok(roots.directory(
            &ctx.get::<String>(0)?,
            ctx.get::<Option<String>>(1)?.as_deref(),
        ))
    })?;
    c.create_scalar_function("te_folder_member", 3, flags, |ctx| {
        let dir = ctx.get::<String>(0)?.to_lowercase();
        let selected = ctx.get::<String>(1)?;
        Ok(!dir.is_empty()
            && (dir == selected || (ctx.get::<bool>(2)? && contains(&selected, &dir))))
    })?;
    c.create_scalar_function("te_folder_search_key", 1, flags, |ctx| {
        Ok(normalize_search_text(&ctx.get::<String>(0)?))
    })?;
    Ok(())
}
pub(crate) fn key(p: &str) -> String {
    path(p).to_lowercase()
}

/// Aggregate direct members once in SQLite; each bucket contributes to every containing
/// directory through its outermost configured scan root. Unrooted libraries have direct buckets only.
pub fn summaries(
    db: &TwilightDb,
    roots: &[String],
    search: &str,
) -> DbResult<Vec<LibraryCollectionSummary>> {
    let roots_json = serde_json::json!(roots).to_string();
    let roots = Roots::new(roots);
    let search = normalize_search_text(search);
    db.read(|c|{
        let mut stmt=c.prepare_cached("WITH dirs AS (
            SELECT te_folder_directory(t.portable_path,json_extract(e.source_payload_json,'$.dir'),?1) AS dir,
                t.rowid_seq AS seq,t.duration,t.cover_ref,t.cover_source,
                CASE WHEN ?2='' THEN 1 ELSE instr(t.search_norm_text,?2)>0 OR instr(te_folder_search_key(t.portable_path),?2)>0 END AS hit
            FROM tracks t LEFT JOIN track_ext e ON e.track_id=t.id
        ), groups AS (
            SELECT dir,count(*) AS n,sum(max(0,duration)) AS dur,min(CASE WHEN cover_ref<>'' THEN seq END) AS art,
                min(CASE WHEN cover_source<>'' THEN seq END) AS fallback,max(hit) AS hit,min(seq) AS first
            FROM dirs WHERE dir<>'' GROUP BY dir
        ) SELECT g.dir,g.n,g.dur,g.art,g.fallback,t.cover_ref,t.cover_source,g.hit
          FROM groups g LEFT JOIN tracks t ON t.rowid_seq=coalesce(g.art,g.fallback) ORDER BY g.first")?;
        let mut rows=stmt.query(rusqlite::params![roots_json,search])?;
        let mut groups=HashMap::<String,(LibraryCollectionSummary,bool,(bool,i64))>::new();
        while let Some(row)=rows.next()?{
            let dir:String=row.get(0)?;
            let count:i64=row.get(1)?;
            let duration:f64=row.get(2)?;
            let art:Option<i64>=row.get(3)?;
            let fallback:Option<i64>=row.get(4)?;
            let cover=row.get::<_,Option<String>>(5)?.filter(|x|!x.is_empty()).or(row.get(6)?);
            let rank=(art.is_none(),art.or(fallback).unwrap_or(i64::MAX));
            let hit:bool=row.get(7)?;
            let dir_key=dir.to_lowercase();
            let outer=roots.0.iter().filter(|(r,_)|contains(r,&dir_key)).min_by_key(|(r,_)|r.len());
            let mut current=dir.as_str();
            loop {
                let key=current.to_lowercase();
                let (s,matched,first)=groups.entry(key.clone()).or_insert_with(||{
                    let display=roots.0.iter().find(|(r,_)|r==&key).map_or(current,|(_,raw)|raw);
                    let name=current.rsplit('/').next().unwrap_or(current).to_owned();
                    (LibraryCollectionSummary{key:display.to_owned(),subtitle:display.to_owned(),index_letter:collection_index_letter(&name).to_string(),name,track_count:0,album_count:0,total_duration:0.,cover_ref:None},false,(true,i64::MAX))
                });
                s.track_count+=count; s.total_duration+=duration; *matched|=hit;
                if cover.is_some() && rank < *first {*first=rank; s.cover_ref=cover.clone();}
                if outer.is_none_or(|(r,_)|r==&key){break;}
                let Some((p,_))=current.rsplit_once('/') else {break};
                if p.is_empty(){break;}
                current=p;
            }
        }
        let mut rows=groups.into_values().filter(|(s,hit,_)|*hit || [&s.key,&s.name].iter().any(|v|normalize_search_text(v).contains(&search)||get_pinyin_initials(v).contains(&search))).map(|(s,_,_)|s).collect::<Vec<_>>();
        rows.sort_by_cached_key(|s|(build_zh_sort_key(&s.name),build_zh_sort_key(&s.key)));
        Ok(rows)
    })
}
