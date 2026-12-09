//! Original LibraryQuery selection for an explicitly targeted native playback session.
use crate::{
    DbError, DbResult, TwilightDb,
    library::{self, LibraryQuery, LibrarySort, TrackRecord},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
pub fn plan(
    db: &TwilightDb,
    q: &Value,
    selected: Option<&str>,
) -> DbResult<(Vec<(String, Value)>, usize)> {
    let revision = library::get_browse_revision(db, "library")?;
    if q["contentRevision"].as_i64().is_some_and(|r| r != revision) {
        return Err(DbError::StaleRevision {
            expected: q["contentRevision"].as_i64().unwrap(),
            actual: revision,
        });
    }
    if q.get("playlistView").is_some() || q.get("aggregate").is_some() {
        return Err(DbError::invalid_arg(
            "此原版临时歌单视图已过期，请重新打开歌单",
        ));
    }
    let search = q["search"].as_str().unwrap_or("");
    let literal = q["searchLiteral"] == true;
    let base = LibraryQuery {
        source: Some("local".into()),
        sort: LibrarySort::RowOrder,
        ..Default::default()
    };
    let snapshot = library::query_window_snapshot(db, &base)?;
    let reader = library::LibraryPagedReader::default();
    let mut tracks = vec![];
    while tracks.len() < snapshot.total {
        let page = reader.hydrate_window(db, &snapshot, tracks.len(), 200)?;
        if page.items.is_empty() {
            return Err(DbError::GenreBrowseChanged);
        }
        tracks.extend(page.items);
    }
    let ids = q["ids"]
        .as_array()
        .map(|v| v.iter().filter_map(Value::as_str).collect::<HashSet<_>>());
    let text = |k: &str| q[k].as_str().unwrap_or("");
    let filter = &q["filters"];
    let album = text("albumId");
    let albums=db.read(|c|{let mut keys=vec![album.to_owned()];if !album.is_empty(){let mut st=c.prepare("SELECT alias_key FROM album_key_aliases WHERE canonical_album_key=?1 UNION ALL SELECT canonical_album_key FROM album_key_aliases WHERE alias_key=?1")?;keys.extend(st.query_map([album],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);}Ok(keys)})?;
    let artist = text("artist");
    let artist_ids = if artist.is_empty() {
        None
    } else {
        Some(db.read(|c|{let mut st=c.prepare("SELECT DISTINCT c.track_id FROM track_artist_credits c JOIN artists a ON a.artist_key=c.artist_key WHERE a.name=?1 OR a.artist_key=?1")?;Ok(st.query_map([artist],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<HashSet<_>>>()?)})?)
    };
    let folder = crate::album_view::folder_key(text("folder"));
    let needle = search.trim().to_lowercase();
    let unified = q["sort"] == "unifiedSearch";
    let mut prepared = crate::search_relevance::Query::new(search);
    let filename = q["searchFileName"] == true;
    let fields = |t: &TrackRecord| {
        crate::search_relevance::Fields::new(&t.title, &t.artist, &t.album, &t.file_name)
    };
    let in_scope = |t: &TrackRecord| {
        if ids.as_ref().is_some_and(|ids| !ids.contains(t.id.as_str()))
            || !album.is_empty() && !albums.contains(&t.album_key)
            || artist_ids.as_ref().is_some_and(|ids| !ids.contains(&t.id))
        {
            return false;
        }
        if !folder.is_empty() {
            let dir = crate::album_view::folder_key(&t.dir_path);
            if dir != folder && !(q["recursive"] == true && dir.starts_with(&format!("{folder}/")))
            {
                return false;
            }
        }
        if !text("genre").is_empty()
            && !crate::identity::split_genre_values_with_separators(
                &t.genre,
                q["genreSeparators"].as_str().unwrap_or(";/"),
            )
            .iter()
            .any(|g| g.eq_ignore_ascii_case(text("genre")))
        {
            return false;
        }
        !(filter["lossless"] == true && !t.is_lossless
            || filter["dsd"] == true
                && !(t.bits_per_sample == Some(1)
                    || matches!(
                        t.codec.to_ascii_lowercase().as_str(),
                        "dsd" | "dsf" | "dff" | "sacd iso"
                    ))
            || filter["sampleRate"]
                .as_i64()
                .is_some_and(|v| t.sample_rate != Some(v))
            || filter["bitDepth"]
                .as_i64()
                .is_some_and(|v| t.bits_per_sample != Some(v))
            || filter["provider"].as_str().is_some_and(|v| v != "local")
            || filter["folder"].as_str().is_some_and(|v| {
                crate::album_view::folder_key(v) != crate::album_view::folder_key(&t.dir_path)
            }))
    };
    if unified
        && !literal
        && !prepared.full_normalized.is_empty()
        && !tracks
            .iter()
            .any(|t| in_scope(t) && fields(t).matches(&prepared, filename))
    {
        // The dictionary is library-wide, but a direct match suppresses correction
        // only when it belongs to the requested collection and filters.
        let mut index = crate::search_spelling::Index::default();
        for t in &tracks {
            index.add_track(&t.title, &t.artist, &t.album)
        }
        if let Some(c) = index.suggest(search) {
            prepared = crate::search_relevance::Query::new(&c.corrected_query);
            prepared.typo_penalty_factor = c.penalty_factor;
        }
    }
    tracks.retain(|t| {
        if !in_scope(t) {
            return false;
        }
        if literal {
            return needle.is_empty()
                || [&t.title, &t.artist, &t.album]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&needle));
        }
        if prepared.full_normalized.is_empty() {
            return true;
        }
        let f = fields(t);
        if unified {
            f.matches(&prepared, filename)
        } else {
            f.normalized[..if filename { 7 } else { 6 }]
                .iter()
                .any(|s| s.contains(&prepared.full_normalized))
        }
    });
    let sort = q["sort"].as_str().unwrap_or("title");
    let history = if sort == "lastPlayed" {
        db.read(crate::album_view::last_played)?
    } else {
        Default::default()
    };
    if let Some(expected) = q["historyRevision"].as_i64()
        && sort == "lastPlayed"
    {
        let actual = library::get_browse_revision(db, "albumHistory")?;
        if expected != actual {
            return Err(DbError::StaleRevision { expected, actual });
        }
    }
    if sort == "unifiedSearch" {
        let preferred = q["preferredSources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<HashSet<_>>();
        let ranking = db.read(|c| {
            tracks
                .iter()
                .map(|t| {
                    let data = crate::music_search::track_data(c, t)?;
                    let source = crate::playlist_migration::source_key(&data)?;
                    let priority = preferred.contains(source.as_str());
                    let score = crate::search_relevance::score(
                        &fields(t),
                        &prepared,
                        filename,
                        &crate::search_relevance::Signals::from_track(&data),
                    )
                    .total;
                    Ok((t.rowid_seq, (priority, score)))
                })
                .collect::<DbResult<HashMap<_, _>>>()
        })?;
        tracks.sort_by(|a, b| {
            let (a_preferred, a_score) = ranking[&a.rowid_seq];
            let (b_preferred, b_score) = ranking[&b.rowid_seq];
            let cmp = b_preferred
                .cmp(&a_preferred)
                .then_with(|| b_score.total_cmp(&a_score))
                .then(b.is_lossless.cmp(&a.is_lossless))
                .then_with(|| crate::logical_tracks::title_order(&a.title, &b.title))
                .then_with(|| crate::logical_tracks::title_order(&a.artist, &b.artist))
                .then_with(|| crate::logical_tracks::id_order(&a.id, &b.id));
            (if q["direction"] == "desc" {
                cmp.reverse()
            } else {
                cmp
            })
            .then(a.rowid_seq.cmp(&b.rowid_seq))
        });
    } else if sort == "playlist" && q["ids"].is_array() {
        let lookup = tracks
            .into_iter()
            .map(|t| (t.id.clone(), t))
            .collect::<std::collections::HashMap<_, _>>();
        tracks = q["ids"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| lookup.get(v.as_str()?).cloned())
            .collect();
    } else {
        let desc = q["direction"] == "desc" || sort == "recentlyAdded";
        tracks.sort_by(|a, b| {
            use crate::album_view::ValueOrder as V;
            let value = |t: &TrackRecord| match sort {
                "playlist" | "insertion" => V::Integer(t.rowid_seq),
                "artist" => V::Text(t.artist.clone()),
                "album" => V::Text(t.album.clone()),
                "format" => V::Text(t.codec.clone()),
                "trackNumber" => V::Track(
                    t.disc_number.filter(|n| *n > 0).unwrap_or(i64::MAX),
                    t.track_number.filter(|n| *n > 0).unwrap_or(i64::MAX),
                    t.file_name.clone(),
                    t.title.clone(),
                ),
                "duration" => V::Number(t.duration),
                "sampleRate" => V::Integer(t.sample_rate.unwrap_or(0)),
                "addedAt" | "recentlyAdded" => V::Integer(t.added_at),
                "lastPlayed" => V::Integer(*history.get(&t.id).unwrap_or(&0)),
                _ => V::Text(t.title.clone()),
            };
            let cmp = value(a).cmp(&value(b));
            let cmp = if desc && sort != "playlist" {
                cmp.reverse()
            } else {
                cmp
            };
            cmp.then_with(|| {
                if sort == "recentlyAdded" {
                    b.rowid_seq.cmp(&a.rowid_seq)
                } else {
                    a.rowid_seq.cmp(&b.rowid_seq)
                }
            })
        });
    }
    let index = if let Some(id) = selected {
        tracks
            .iter()
            .position(|t| t.id == id)
            .ok_or_else(|| DbError::NotFound("选择的歌曲已不在查询中".into()))?
    } else {
        0
    };
    let actual = library::get_browse_revision(db, "library")?;
    if actual != revision {
        return Err(DbError::StaleRevision {
            expected: revision,
            actual,
        });
    }
    let plan = db.read(|c| {
        tracks
            .iter()
            .map(|t| Ok((t.source.clone(), crate::music_search::track_data(c, t)?)))
            .collect::<DbResult<Vec<_>>>()
    })?;
    if tracks.is_empty() {
        return Err(DbError::NotFound("查询没有可播放的歌曲".into()));
    }
    Ok((plan, index))
}
