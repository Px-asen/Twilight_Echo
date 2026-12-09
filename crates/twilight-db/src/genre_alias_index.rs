use super::genre_store::normalize_genre_token;
use crate::DbResult;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq, Eq)]
enum Decision {
    Mapped(String),
    Ignored,
    Unmapped,
}
impl Decision {
    fn from(id: Option<String>, ignored: bool) -> Self {
        if ignored {
            Self::Ignored
        } else if let Some(id) = id {
            Self::Mapped(id)
        } else {
            Self::Unmapped
        }
    }
}
type Aliases = HashMap<String, Decision>;
/// Exact provider mapping → unambiguous imported bridge → wildcard dictionary.
/// A conflicting bridge suppresses the wildcard rather than guessing between imports.
pub(crate) struct GenreAliases {
    names: HashMap<String, String>,
    native_name_aliases: Aliases,
    global: Aliases,
    providers: HashMap<String, Aliases>,
    bridges: HashMap<String, Aliases>,
}
impl GenreAliases {
    pub(crate) fn load(c: &Connection) -> DbResult<Self> {
        let mut s = Self {
            names: HashMap::new(),
            native_name_aliases: HashMap::new(),
            global: HashMap::new(),
            providers: HashMap::new(),
            bridges: HashMap::new(),
        };
        let mut st =
            c.prepare("SELECT id,slug,name,name_en,dictionary_version FROM music_genres ORDER BY is_builtin DESC,id")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            // Before source-format IDs, create_genre also exposed its slug/name as a raw alias.
            // Keep that contract for earlier native nodes, not source-created genre:user:* nodes.
            let old_native =
                r.get::<_, i64>(4)? == 0 && id == format!("genre:{}", r.get::<_, String>(1)?);
            for col in 0..4 {
                let n = normalize_genre_token(&r.get::<_, String>(col)?);
                if !n.is_empty() {
                    if old_native {
                        s.native_name_aliases
                            .entry(n.clone())
                            .or_insert_with(|| Decision::Mapped(id.clone()));
                    }
                    s.names.entry(n).or_insert_with(|| id.clone());
                }
            }
        }
        // Earlier native builds used a second table as a mirror. Keep genuinely old global aliases, not source decisions.
        let mut st=c.prepare("SELECT alias,genre_id FROM music_genre_aliases a WHERE NOT EXISTS(SELECT 1 FROM music_genre_scoped_aliases s WHERE s.normalized=a.alias AND s.genre_id=a.genre_id)")?;
        for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (n, id) = row?;
            s.global
                .insert(normalize_genre_token(&n), Decision::Mapped(id));
        }
        let mut st = c.prepare(
            "SELECT provider,normalized,genre_id,ignored FROM music_genre_scoped_aliases",
        )?;
        for row in st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                Decision::from(r.get(2)?, r.get(3)?),
            ))
        })? {
            let (p, n, d) = row?;
            let table = if p == "*" {
                &mut s.global
            } else {
                s.providers.entry(p).or_default()
            };
            table.insert(n, d);
        }
        let mut st=c.prepare("SELECT b.value->>'$.provider',b.value->>'$.normalized',b.value->>'$.genre_id',b.value->>'$.ignored' FROM app_kv_domains d,json_each(d.payload_json,'$.music_genre_alias_bridges') b WHERE d.domain='backup:music-transport'")?;
        for row in st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                Decision::from(r.get(2)?, r.get(3)?),
            ))
        })? {
            let (p, n, d) = row?;
            s.bridges
                .entry(p)
                .or_default()
                .entry(n)
                .and_modify(|v| {
                    if *v != d {
                        *v = Decision::Unmapped
                    }
                })
                .or_insert(d);
        }
        Ok(s)
    }
    fn decision(&self, p: &str, n: &str) -> Option<&Decision> {
        let p = if p.is_empty() { "local" } else { p };
        if p == "*" {
            return self.global.get(n);
        }
        self.providers
            .get(p)
            .and_then(|m| m.get(n))
            .or_else(|| self.bridges.get(p).and_then(|m| m.get(n)))
            .or_else(|| self.global.get(n))
            .or_else(|| self.native_name_aliases.get(n))
    }
    pub(crate) fn mapped(&self, p: &str, n: &str) -> Option<&String> {
        if let Some(Decision::Mapped(id)) = self.decision(p, n) {
            Some(id)
        } else {
            None
        }
    }
    pub(crate) fn ignored(&self, p: &str, n: &str) -> bool {
        matches!(self.decision(p, n), Some(Decision::Ignored))
    }
    pub(crate) fn named(&self, n: &str) -> Option<&String> {
        self.names.get(n).or_else(|| self.mapped("*", n))
    }
}
pub(crate) fn matching_raw(
    c: &Connection,
    ids: &[String],
    unknown: &HashSet<String>,
) -> DbResult<Vec<(String, String)>> {
    let aliases = GenreAliases::load(c)?;
    let ids: HashSet<_> = ids.iter().collect();
    let mut matched = Vec::new();
    let mut st = c.prepare("SELECT DISTINCT source,genre FROM tracks WHERE genre<>''")?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (p, raw) = row?;
        if crate::identity::split_genre_values(&raw).iter().any(|v| {
            let n = normalize_genre_token(v);
            match aliases.decision(&p, &n) {
                Some(Decision::Mapped(id)) => ids.contains(id),
                Some(Decision::Ignored) => false,
                _ => unknown.contains(&n),
            }
        }) {
            matched.push((p, raw));
        }
    }
    Ok(matched)
}
