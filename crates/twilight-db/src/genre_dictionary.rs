use crate::{DbError, DbResult};
use rusqlite::{Transaction, params};
use serde::Deserialize;

#[derive(Deserialize)]
struct Node<'a> {
    id: &'a str,
    name: &'a str,
    english: &'a str,
    parent: Option<&'a str>,
    version: i64,
    aliases: Vec<&'a str>,
}

/// Install the shipped Electron dictionary without taking ownership of user edits or
/// deleting entries created by an earlier native build. Parents precede children in the source seed.
pub(crate) fn install(tx: &Transaction<'_>) -> DbResult<()> {
    let nodes: Vec<Node<'_>> =
        serde_json::from_str(include_str!("../assets/genre_dictionary_v1.json"))
            .map_err(DbError::invalid_arg)?;
    let now = crate::library::now_epoch_ms();
    let mut writes = 0;
    for n in nodes {
        let base = n.id.trim_start_matches("genre:");
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM music_genres WHERE id=?)",
            [n.id],
            |r| r.get(0),
        )?;
        let changed = if !exists {
            // The wire id is canonical, while the native-only slug may already belong to a custom node.
            let mut slug = base.to_owned();
            let mut suffix = 1;
            while tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM music_genres WHERE slug=?)",
                [&slug],
                |r| r.get::<_, bool>(0),
            )? {
                slug = format!("{base}-{suffix}");
                suffix += 1;
            }
            tx.execute("INSERT INTO music_genres(id,slug,name,name_en,is_builtin,dictionary_version,created_at,updated_at) VALUES(?1,?2,?3,?4,1,?5,?6,?6)",params![n.id,slug,n.name,n.english,n.version,now])?
        } else {
            // Only repair a row bearing the exact untouched, English-only native seed shape.
            tx.execute("UPDATE music_genres SET name=?2,name_en=?3,dictionary_version=?4,updated_at=?5 WHERE id=?1 AND slug=?6 AND is_builtin=1 AND user_modified=0 AND dictionary_version=0 AND name=?3 AND name_en='' AND description=''", params![n.id,n.name,n.english,n.version,now,base])?
        };
        writes += changed;
        if let Some(parent) = n.parent
            && changed != 0
            && !crate::genre_store::is_genre_reachable_conn(tx, n.id, parent)?
        {
            writes += tx.execute("INSERT INTO music_genre_edges(parent_genre_id,child_genre_id) SELECT ?1,?2 WHERE NOT EXISTS(SELECT 1 FROM music_genre_edges WHERE child_genre_id=?2)", params![parent,n.id])?;
        }
        for value in n.aliases {
            writes += tx.execute("INSERT OR IGNORE INTO music_genre_scoped_aliases(provider,normalized,raw_value,genre_id,ignored,normalization_version,user_modified) VALUES('*',?1,?2,?3,0,1,0)", params![crate::genre_store::normalize_genre_token(value),value,n.id])?;
        }
    }
    if writes != 0 {
        crate::library::bump_browse_revision_tx(tx, "genres", now)?;
    }
    Ok(())
}
