//! The original health service uses the existing native library and catalog owners.
use super::*;
use twilight_db::{catalog, library};

impl TwilightRuntime {
    pub async fn library_health(&self, action: &str, query: Value) -> CoreResult<Value> {
        if !matches!(
            action,
            "status" | "start" | "repair" | "page" | "detail" | "edit"
        ) {
            return Err(CoreError::invalid_arg("未知音乐库整理操作"));
        }
        Ok(self
            .metadata_owner()
            .await?
            .act(&format!("health-{action}"), query)
            .await?)
    }

    pub(super) async fn health_inventory(&self, request: Value) -> CoreResult<Value> {
        let db = self.app.db().clone();
        let ready = matches!(
            self.app.catalog_index_status(),
            crate::catalog_index::CatalogIndexStatus::Ready
        );
        tokio::task::spawn_blocking(move || -> CoreResult<Value> {
            let q = &request["query"];
            match request["operation"].as_str() {
                Some("revision") => Ok(json!({"revision":library::get_browse_revision(&db,"library")?})),
                Some("catalog-status") => {
                    let dirty:i64=db.read(|conn|Ok(conn.query_row("SELECT count(*) FROM catalog_pending",[],|r|r.get(0))?))?;
                    Ok(json!({"revision":library::get_browse_revision(&db,"catalog")?,"localPending":!ready || dirty>0,"dirtySources":dirty}))
                },
                Some("catalog") => {
                    let kind:catalog::CatalogKind=serde_json::from_value(q["kind"].clone())?;
                    let mut query=catalog::CatalogQuery::new(kind);
                    query.revision=q["revision"].as_i64();
                    query.offset=q["offset"].as_u64().unwrap_or(0) as usize;
                    query.limit=q["limit"].as_u64().unwrap_or(200) as usize;
                    Ok(serde_json::to_value(catalog::query(&db,&query)?)?)
                },
                Some("tracks") => {
                    let snapshot=library::query_window_snapshot(&db,&library::LibraryQuery{
                        source:Some("local".into()),sort:library::LibrarySort::RowOrder,..Default::default()
                    })?;
                    if q["contentRevision"].as_i64()!=Some(snapshot.library_revision){
                        return Err(CoreError::Conflict("曲库已更新，请重新检查".into()));
                    }
                    let page=library::LibraryPagedReader::new(4).hydrate_window(&db,&snapshot,
                        q["offset"].as_u64().unwrap_or(0) as usize,q["limit"].as_u64().unwrap_or(200) as usize)?;
                    let tracks=db.read(|conn|page.items.iter().map(|track|twilight_db::music_search::track_data(conn,track)).collect::<twilight_db::DbResult<Vec<_>>>())?;
                    Ok(json!({"tracks":tracks,"total":page.total}))
                },
                _=>Err(CoreError::invalid_arg("未知音乐库整理读取")),
            }
        }).await.map_err(CoreError::invalid_arg)?
    }
}
