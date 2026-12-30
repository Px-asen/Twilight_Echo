//! Compact sort/filter columns retain playlist occurrence identities and bounded hydration.
use crate::{
    DbResult, TwilightDb,
    album_view::{AlbumSort, AlbumViewState, ValueOrder},
    library::SortDirection,
    playlist_view::{PlaylistQuery, PlaylistSnapshot},
};
use std::collections::HashSet;

pub fn open_view(
    db: &TwilightDb,
    id: &str,
    query: &PlaylistQuery,
    state: &AlbumViewState,
) -> DbResult<PlaylistSnapshot> {
    let mut view = crate::playlist_view::open_playlist(
        db,
        id,
        &PlaylistQuery {
            search: query.search.clone(),
            ..Default::default()
        },
    )?;
    if view.aggregate.is_some() || !matches!(view.playlist.kind.as_str(), "manual" | "aggregate") {
        return crate::playlist_view::open_playlist(db, id, query);
    }
    let visible = view.entry_ids.iter().cloned().collect::<HashSet<_>>();
    let (ids,duration,providers,resolution)=db.read(|conn| {
        let tx=conn.unchecked_transaction()?;
        crate::playlist_view::validate_snapshot(&tx,&view)?;
        let history=if state.sort_key==AlbumSort::LastPlayed {crate::album_view::last_played(&tx)?}else{Default::default()};
        let resolution=crate::manual_resolution::resolve(&tx,id)?;
        let replacements=resolution.as_ref().map(|r|serde_json::to_string(&r.replacements)).transpose()?.unwrap_or_else(||"{}".into());
        let search=query.search.trim();
        let replacement_hits=if !search.is_empty() && resolution.as_ref().is_some_and(|r|!r.replacements.is_empty()) {
            crate::search::query_search_candidate_rowids(&tx,search,i64::MAX as usize)?.into_iter().collect::<HashSet<_>>()
        }else{HashSet::new()};
        let mut entries=Vec::new();
        let mut stmt=tx.prepare(r#"WITH resolved(entry,tid) AS MATERIALIZED (SELECT key,value FROM json_each(?2)) SELECT i.entry_id,i.track_id,i.position,
            coalesce(t.title,json_extract(i.snapshot_json,'$.title'),''),
            coalesce(t.artist,json_extract(i.snapshot_json,'$.artist'),''),
            coalesce(t.album,json_extract(i.snapshot_json,'$.album'),''),
            coalesce(nullif(t.codec,''),json_extract(i.snapshot_json,'$.format'),json_extract(i.snapshot_json,'$.codec'),''),
            coalesce(t.duration,json_extract(i.snapshot_json,'$.duration'),0),
            coalesce(t.sample_rate,json_extract(i.snapshot_json,'$.sampleRate'),0),
            coalesce(t.bits_per_sample,json_extract(i.snapshot_json,'$.bitDepth'),0),
            coalesce(t.added_at,json_extract(i.snapshot_json,'$.addedAt'),0),
            coalesce(t.disc_number,json_extract(i.snapshot_json,'$.discNumber'),0),
            coalesce(t.track_number,json_extract(i.snapshot_json,'$.trackNumber'),0),
            coalesce(t.file_name,json_extract(i.snapshot_json,'$.fileName'),''),
            coalesce(nullif(json_extract(e.source_payload_json,'$.dir'),''),nullif(t.dir_path,''),json_extract(i.snapshot_json,'$.dir'),''),
            coalesce(t.portable_path,i.portable_path),coalesce(t.source,i.source),t.rowid_seq
            FROM playlist_items i LEFT JOIN resolved ON resolved.entry=i.entry_id LEFT JOIN tracks t ON t.id=coalesce(resolved.tid,i.track_id) AND (resolved.tid IS NOT NULL OR (t.source=i.source
            AND (i.portable_path='' OR t.portable_path=i.portable_path) AND i.external_entry_json IS NULL
            AND json_extract(i.snapshot_json,'$.cueRange') IS NULL AND json_extract(i.snapshot_json,'$.subTrack') IS NULL))
            LEFT JOIN track_ext e ON e.track_id=t.id WHERE i.playlist_id=?1 ORDER BY i.position"#)?;
        let mut rows=stmt.query(rusqlite::params![id,replacements])?;
        while let Some(r)=rows.next()? {
            let entry:String=r.get(0)?;
            if resolution.as_ref().is_some_and(|v|v.hidden.contains(&entry)){continue;}
            let visible_entry=if resolution.as_ref().is_some_and(|v|v.replacements.contains_key(&entry)){search.is_empty() || r.get::<_,Option<i64>>(17)?.is_some_and(|row|replacement_hits.contains(&row))}else{visible.contains(&entry)};
            if !visible_entry {continue;}
            let tid:String=r.get(1)?; let position:i64=r.get(2)?;
            let title:String=r.get(3)?;let format:String=r.get(6)?;let duration:f64=r.get(7)?;
            let rate:i64=r.get(8)?;let depth:i64=r.get(9)?;let mut folder:String=r.get(14)?;
            let path:String=r.get(15)?;let source:String=r.get(16)?;
            if folder.is_empty(){folder=path.rsplit_once(['/', '\\']).map_or_else(String::new,|(p,_)|p.into());}
            let f=&state.filters;let fmt=format.trim().to_lowercase();
            if (f.lossless && depth<16 && !matches!(fmt.as_str(),"flac"|"alac"|"wav"|"wave"|"aiff"|"aif"|"ape"|"wv"|"dsf"|"dff"|"mqa"))
                || (f.dsd && !matches!(fmt.as_str(),"dsf"|"dff"|"dsd"|"sacd iso"))
                || f.sample_rate.is_some_and(|v|v!=rate) || f.bit_depth.is_some_and(|v|v!=depth)
                || f.provider.as_ref().is_some_and(|v|v!=&source)
                || f.folder.as_ref().is_some_and(|v|crate::album_view::folder_key(v)!=crate::album_view::folder_key(&folder)) {continue;}
            let positive=|n:i64|if n>0{n}else{i64::MAX};
            let value=match state.sort_key {
                AlbumSort::Playlist=>ValueOrder::Integer(position),
                AlbumSort::Title=>ValueOrder::Text(title),AlbumSort::Artist=>ValueOrder::Text(r.get(4)?),
                AlbumSort::Album=>ValueOrder::Text(r.get(5)?),AlbumSort::Format=>ValueOrder::Text(format),
                AlbumSort::Duration=>ValueOrder::Number(duration),AlbumSort::SampleRate=>ValueOrder::Integer(rate),
                AlbumSort::AddedAt=>ValueOrder::Integer(r.get(10)?),
                AlbumSort::LastPlayed=>ValueOrder::Integer(*history.get(&tid).unwrap_or(&0)),
                AlbumSort::TrackNumber=>ValueOrder::Track(positive(r.get(11)?),positive(r.get(12)?),r.get(13)?,title),
            };
            entries.push((entry,value,duration,source));
        }
        drop(rows);drop(stmt);
        entries.sort_by(|a,b|{let order=a.1.cmp(&b.1);if state.sort_key!=AlbumSort::Playlist && state.sort_direction==SortDirection::Desc {order.reverse()}else{order}});
        let duration=entries.iter().map(|r|r.2).sum();let providers=entries.iter().any(|r|!matches!(r.3.as_str(),""|"local"|"playlist-import"));
        let ids=entries.into_iter().map(|r|r.0).collect::<Vec<_>>();tx.commit()?;Ok((ids,duration,providers,resolution))
    })?;
    view.manual_resolution = resolution.map(std::sync::Arc::new);
    view.entry_ids = ids.into();
    view.total_duration = duration;
    view.has_provider_rows = providers;
    Ok(view)
}
