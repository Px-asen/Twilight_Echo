use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
use twilight_db::{
    TwilightDb,
    catalog::{self, CatalogKind, CatalogQuery},
    music_identity,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() != 2 {
        return Err("usage: catalog_query_audit <copied-target.sqlite> <new-output.json>".into());
    }
    let output = PathBuf::from(&args[1]);
    if output.exists() {
        return Err("audit output already exists".into());
    }
    let db = TwilightDb::open(&args[0])?;
    let mut pages = BTreeMap::new();
    let mut chosen = BTreeSet::new();
    for kind in [
        CatalogKind::Recording,
        CatalogKind::Release,
        CatalogKind::Artist,
        CatalogKind::AlbumProject,
    ] {
        for all in [false, true] {
            let mut query = CatalogQuery::new(kind);
            query.all = all;
            let mut items = Vec::new();
            loop {
                let page = catalog::query(&db, &query)?;
                let count = page.items.len();
                query.offset += count;
                items.extend(page.items);
                if query.offset >= page.total || count == 0 {
                    break;
                }
            }
            chosen.extend(items.iter().take(4).map(|e| e.id.clone()));
            pages.insert(
                format!("{}:{}", kind.as_str(), if all { "all" } else { "library" }),
                items,
            );
        }
    }
    let mut details = BTreeMap::new();
    let mut sources = BTreeMap::new();
    for id in chosen {
        details.insert(id.clone(), catalog::detail(&db, &id, None)?);
        sources.insert(id.clone(), catalog::sources(&db, &id, None, 0, 200)?);
    }
    let ids = db.read(|conn| {
        let mut stmt = conn.prepare("SELECT id FROM catalog_entities ORDER BY id")?;
        Ok(stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?)
    })?;
    let mut identities = BTreeMap::new();
    let mut candidates = BTreeMap::new();
    for id in ids {
        let identity = music_identity::detail(&db, &id)?;
        if identity.link.is_some() {
            identities.insert(id.clone(), identity);
        }
        let page = music_identity::candidates(&db, &id, None, 0, 50)?;
        if page.total > 0 {
            candidates.insert(id, page);
        }
    }
    std::fs::write(
        output,
        serde_json::to_vec(
            &serde_json::json!({"pages":pages,"details":details,"sources":sources,"identities":identities,"candidates":candidates}),
        )?,
    )?;
    Ok(())
}
