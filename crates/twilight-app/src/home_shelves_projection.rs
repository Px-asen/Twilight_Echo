//! Versioned, bounded original home reads. Titles are display data, never playback targets.
use super::*;
use twilight_pages::local_pages::{HomeRank, HomeShelves};
pub fn stamp(rt: &TwilightRuntime) -> anyhow::Result<(i64, i64)> {
    Ok(rt.app().db().read(|c|Ok(c.query_row("SELECT (SELECT revision FROM browse_revisions WHERE scope='library'),(SELECT revision FROM browse_revisions WHERE scope='statistics')",[],|r|Ok((r.get(0)?,r.get(1)?)))?))?)
}
pub fn read(rt: &TwilightRuntime) -> anyhow::Result<HomeShelves> {
    let db = rt.app().db();
    let (library_revision, statistics_revision) = stamp(rt)?;
    let covers = CoverResolver::new(rt);
    let mut rank = Vec::new();
    let rows = rt.app().stats().ranked_tracks_projected(false, 6)?;
    let recorded = !rows.is_empty();
    for p in rows {
        let r = &p.record;
        let local = p
            .resolved_track_id
            .as_deref()
            .map(|id| get_track_by_id(db, id))
            .transpose()?
            .flatten();
        let json = p
            .snapshot_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        let snap = json.as_ref().map(|v| v.get("track").unwrap_or(v));
        let title = local
            .as_ref()
            .map(|t| t.title.clone())
            .or_else(|| snap.and_then(|s| s["title"].as_str()).map(str::to_owned))
            .unwrap_or_else(|| r.title.clone());
        let artist = local
            .as_ref()
            .map(|t| t.artist.clone())
            .or_else(|| snap.and_then(|s| s["artist"].as_str()).map(str::to_owned))
            .unwrap_or_else(|| r.artist.clone());
        rank.push(HomeRank {
            key: r.stat_key.clone(),
            track_id: p.resolved_track_id,
            remote: p.source != "local",
            title,
            artist,
            cover: local
                .as_ref()
                .and_then(|t| covers.track(t).cover_url)
                .or_else(|| {
                    resolve_analytics_cover(
                        &covers,
                        r.cover.as_deref(),
                        r.cover_source.as_deref(),
                        p.snapshot_json.as_deref(),
                    )
                }),
            seconds: r.seconds,
            plays: r.plays,
        });
    }
    if !recorded {
        let mut first = LibraryView::open(
            db.clone(),
            &LibraryQuery {
                sort: LibrarySort::RowOrder,
                ..Default::default()
            },
        )?;
        for (_, track) in first.rows(0..6)? {
            let t = covers.track(&track);
            rank.push(HomeRank {
                key: t.id.clone(),
                track_id: Some(t.id),
                title: t.title,
                artist: t.artist,
                cover: t.cover_url,
                ..Default::default()
            });
        }
    }
    let albums=db.read(|c|{let mut st=c.prepare("SELECT album_key,title,album_artist,track_count,cover_ref FROM albums ORDER BY track_count DESC,sort_title_blob ASC,album_key ASC LIMIT 5")?;Ok(st.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,usize>(3)?,r.get::<_,Option<String>>(4)?)))?.collect::<Result<Vec<_>,_>>()?)})?.into_iter().map(|(id,title,artist,track_count,cover)|AlbumSummaryItem{ compilation: false,id,title,artist,track_count,cover_url:covers.resolve(cover.as_deref()),release_date:None,genre:None,rating:0}).collect();
    let (album_count, artist_count) = db.read(|c| {
        Ok(c.query_row(
            "SELECT (SELECT COUNT(*) FROM albums a
                     WHERE EXISTS (SELECT 1 FROM tracks t WHERE t.album_key = a.album_key)),
                    (SELECT COUNT(*) FROM artists a
                     WHERE EXISTS (SELECT 1 FROM track_artist_credits r
                                   JOIN tracks t ON t.id = r.track_id
                                   WHERE r.artist_key = a.artist_key))",
            [],
            |r| Ok((r.get::<_, i64>(0)?.max(0) as usize, r.get::<_, i64>(1)?.max(0) as usize)),
        )?)
    })?;
    let days = rt
        .app()
        .stats()
        .daily_series("0001-01-01", "9999-12-31")?
        .into_iter()
        .map(|d| (d.day_key, d.seconds))
        .collect();
    anyhow::ensure!(
        stamp(rt)? == (library_revision, statistics_revision),
        "曲库或聆听统计已变化，请重新读取首页"
    );
    Ok(HomeShelves {
        error: None,
        library_revision,
        statistics_revision,
        rank,
        albums,
        days,
        recorded,
        album_count,
        artist_count,
    })
}

pub fn reported(rt: &TwilightRuntime) -> HomeShelves {
    read(rt).unwrap_or_else(|e| HomeShelves {
        error: Some(e.to_string()),
        library_revision: -1,
        statistics_revision: -1,
        ..Default::default()
    })
}
