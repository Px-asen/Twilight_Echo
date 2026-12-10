use super::*;
use crate::personal_backup::documents;
use rusqlite::Transaction;

fn keys(c: &Connection, t: &str) -> DbResult<Vec<String>> {
    let mut st = c.prepare("SELECT name FROM pragma_table_info(?) WHERE pk>0 ORDER BY pk")?;
    Ok(st.query_map([t], |r| r.get(0))?.collect::<Result<_, _>>()?)
}
fn bind(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(v) => Sql::Integer(i64::from(*v)),
        Value::String(v) => Sql::Text(v.clone()),
        Value::Number(n) => n
            .as_i64()
            .map(Sql::Integer)
            .unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.))),
        _ => Sql::Text(v.to_string()),
    }
}
fn put(c: &Connection, t: &str, row: &Map<String, Value>, remove: bool) -> DbResult<()> {
    let pk = keys(c, t)?;
    if pk.is_empty() || pk.iter().any(|k| !row.contains_key(k)) {
        return Err(DbError::invalid_arg(format!("缺少便携主键 {t}")));
    }
    if remove {
        let wh = pk
            .iter()
            .map(|f| format!("{} IS ?", quote(f)))
            .collect::<Vec<_>>()
            .join(" AND ");
        c.execute(
            &format!("DELETE FROM {} WHERE {wh}", quote(t)),
            params_from_iter(pk.iter().map(|k| bind(&row[k]))),
        )?;
        return Ok(());
    }
    let columns = row.keys().map(|k| quote(k)).collect::<Vec<_>>();
    let p = pk.iter().map(|k| quote(k)).collect::<Vec<_>>().join(",");
    let upd = row
        .keys()
        .filter(|k| !pk.contains(k))
        .map(|k| format!("{}=excluded.{}", quote(k), quote(k)))
        .collect::<Vec<_>>();
    let rule = if upd.is_empty() {
        "DO NOTHING".into()
    } else {
        format!("DO UPDATE SET {}", upd.join(","))
    };
    c.execute(
        &format!(
            "INSERT INTO {}({}) VALUES({}) ON CONFLICT({p}) {rule}",
            quote(t),
            columns.join(","),
            vec!["?"; columns.len()].join(",")
        ),
        params_from_iter(row.values().map(bind)),
    )?;
    Ok(())
}
impl Shadow {
    pub(in crate::personal_backup) fn baseline(&self) -> DbResult<()> {
        for (t, _) in EQUALS.iter().chain(PROJECT.iter()) {
            self.db.execute_batch(&format!(
                "CREATE TEMP TABLE {} AS SELECT * FROM {}",
                quote(&format!("before_{t}")),
                quote(t)
            ))?;
        }
        Ok(())
    }
    fn changes(&self, t: &str, removed: bool) -> DbResult<Vec<Value>> {
        let now = quote(t);
        let before = quote(&format!("before_{t}"));
        let q = if removed {
            let keys = keys(&self.db, t)?;
            let condition = keys
                .iter()
                .map(|k| format!("n.{} IS b.{}", quote(k), quote(k)))
                .collect::<Vec<_>>()
                .join(" AND ");
            format!(
                "SELECT b.* FROM {before} b WHERE NOT EXISTS(SELECT 1 FROM {now} n WHERE {condition})"
            )
        } else {
            format!("SELECT * FROM {now} EXCEPT SELECT * FROM {before}")
        };
        documents::list_rows(&self.db, &q)
    }
    pub(in crate::personal_backup) fn publish(
        self,
        tx: &Transaction<'_>,
        now: i64,
    ) -> DbResult<()> {
        tx.execute_batch("PRAGMA defer_foreign_keys=ON")?;
        for (source, target) in EQUALS {
            if *source == "catalog_sources" {
                continue;
            } // Portable offline sources never become scan members.
            let columns: BTreeSet<_> = cols(tx, target)?.into_iter().collect();
            for removed in [true, false] {
                for value in self.changes(source, removed)? {
                    let mut row = value.as_object().unwrap().clone();
                    row.retain(|k, _| columns.contains(k));
                    put(tx, target, &row, removed)?;
                }
            }
        }
        for (source, _) in PROJECT {
            for removed in [true, false] {
                for value in self.changes(source, removed)? {
                    let mut row = value.as_object().unwrap().clone();
                    row.remove("profile_id");
                    let rename = |r: &mut Map<String, Value>, from: &str, to: &str| {
                        if let Some(v) = r.remove(from) {
                            r.insert(to.into(), v);
                        }
                    };
                    let target = match *source {
                        "personal_rating_values" | "personal_preference_values" => {
                            row.remove("kind");
                            *source
                        }
                        "personal_rating_history" | "personal_preference_history" => {
                            row.remove("kind");
                            rename(&mut row, "seq", "id");
                            rename(&mut row, "updated_at", "changed_at");
                            row.insert("source".into(), "personal-backup".into());
                            *source
                        }
                        "personal_tags" => {
                            rename(&mut row, "name", "display_name");
                            let created = tx
                                .query_row(
                                    "SELECT created_at FROM personal_tags WHERE id=?",
                                    [row["id"].as_str()],
                                    |r| r.get::<_, i64>(0),
                                )
                                .optional()?
                                .unwrap_or(now);
                            row.insert("created_at".into(), created.into());
                            *source
                        }
                        "personal_tag_members" => {
                            let entity = row.remove("entity_id").unwrap();
                            let kind = self.db.query_row(
                                "SELECT kind FROM catalog_entities WHERE id=?",
                                [entity.as_str()],
                                |r| r.get::<_, String>(0),
                            )?;
                            row.insert(
                                "target_key".into(),
                                json!(["entity", kind, entity]).to_string().into(),
                            );
                            row.insert("created_at".into(), now.into());
                            row.insert("updated_at".into(), now.into());
                            "personal_tag_assignments"
                        }
                        "personal_focus_queries" => {
                            rename(&mut row, "query", "ast_json");
                            let created = tx
                                .query_row(
                                    "SELECT created_at FROM personal_focus_presets WHERE id=?",
                                    [row["id"].as_str()],
                                    |r| r.get::<_, i64>(0),
                                )
                                .optional()?
                                .unwrap_or(now);
                            row.insert("created_at".into(), created.into());
                            "personal_focus_presets"
                        }
                        "music_genres" => {
                            let parent = row.remove("parent_id");
                            let id = row["id"].as_str().unwrap_or("").to_owned();
                            let existing=tx.query_row("SELECT slug,is_builtin,created_at FROM music_genres WHERE id=?",[&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))).optional()?;
                            let (slug, builtin, created) =
                                existing.unwrap_or_else(|| (id.clone(), 0, now));
                            row.insert("slug".into(), slug.into());
                            row.insert("is_builtin".into(), builtin.into());
                            row.insert("created_at".into(), created.into());
                            row.insert("updated_at".into(), now.into());
                            tx.execute(
                                "DELETE FROM music_genre_edges WHERE child_genre_id=?",
                                [&id],
                            )?;
                            if !removed && let Some(Value::String(parent)) = parent {
                                tx.execute("INSERT INTO music_genre_edges(parent_genre_id,child_genre_id) VALUES(?,?)",params![parent,id])?;
                            }
                            *source
                        }
                        "music_genre_aliases" => {
                            rename(&mut row, "value", "raw_value");
                            "music_genre_scoped_aliases"
                        }
                        "music_genre_overrides" => {
                            rename(&mut row, "genre_ids", "genre_ids_json");
                            row.insert("updated_at".into(), now.into());
                            *source
                        }
                        _ => return Err(DbError::invalid_arg("未注册的备份映射")),
                    };
                    put(tx, target, &row, removed)?;
                    if !removed && *source == "personal_rating_values" {
                        crate::music_ratings::sync_recording_track_rating_mirror_tx(
                            tx,
                            row["target_key"].as_str().unwrap_or(""),
                            row["steps"].as_i64(),
                            now,
                        )?;
                    }
                }
            }
        }
        // The original owner retains deterministic mapping receipts and offline anchors in meta.
        // They are not playable sources and never authorize a path.
        let meta = documents::list_rows(
            &self.db,
            "SELECT key,value FROM meta WHERE key LIKE 'music_backup_%'",
        )?;
        let mut extra = json!({"meta":{}});
        for r in meta {
            extra["meta"][r["key"].as_str().unwrap()] = r["value"].clone();
        }
        for t in TRANSFER_ONLY {
            extra[*t] =
                documents::list_rows(&self.db, &format!("SELECT * FROM {}", quote(t)))?.into();
        }
        documents::kv(tx, "backup:music-transport", &extra, now)?;
        for row in documents::list_rows(
            &self.db,
            "SELECT key,value FROM catalog_state WHERE key LIKE 'membership_added:%'",
        )? {
            tx.execute(
                "INSERT OR REPLACE INTO catalog_state(key,value) VALUES(?,?)",
                params![row["key"].as_str(), row["value"].as_str()],
            )?;
        }
        if let Some((id, raw)) = self
            .db
            .query_row(
                "SELECT default_id,payload FROM personal_preference_playlists WHERE id=1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            let mut data = val(&raw)?;
            if !data
                .as_array()
                .is_some_and(|a| a.iter().any(|p| p["id"] == id))
            {
                return Err(DbError::invalid_arg("收藏清单无效"));
            }
            crate::playlist_migration::reconcile_favorites(
                &self.db,
                data.as_array_mut().unwrap(),
                &id,
            )?;
            let p = data
                .as_array()
                .and_then(|v| v.iter().find(|p| p["id"] == id))
                .ok_or_else(|| DbError::invalid_arg("收藏清单无效"))?;
            // Retain the local default view ID: other native surfaces may already hold it.
            let local = tx
                .query_row(
                    "SELECT id FROM playlists WHERE is_favorites_backing=1 LIMIT 1",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .unwrap_or(id);
            let mut doc = p.clone();
            doc["id"] = local.clone().into();
            doc["isDefault"] = true.into();
            crate::playlist_migration::write_document(tx, &doc, Some(&local), now)?;
            tx.execute("UPDATE tracks AS t SET is_favorite=EXISTS(SELECT 1 FROM playlist_items i WHERE i.playlist_id=?1 AND i.track_id=t.id AND (i.snapshot_json IS NULL OR coalesce(json_extract(i.snapshot_json,'$.source'),'local')=t.source))",[local])?;
        }
        for scope in [
            "catalog",
            "metadata",
            "playlists",
            "tags",
            "focus",
            "genres",
            "exploration",
        ] {
            crate::library::bump_browse_revision_tx(tx, scope, now)?;
        }
        Ok(())
    }
}
