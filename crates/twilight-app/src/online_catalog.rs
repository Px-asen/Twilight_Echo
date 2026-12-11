use super::*;
use serde_json::Value;
use std::{
    cmp::Ordering as Cmp,
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};
use twilight_core::{
    SongSearchPage, SongSearchRequest,
    twilight_db::{
        album_view::{AlbumSort, AlbumViewState},
        logical_tracks::{Variant, title_order},
    },
};
use twilight_pages::local_pages::{LibraryRowsSource, LibraryTrackItem, online_catalog::Status};

#[derive(Default)]
pub(super) struct State {
    pub(super) query: String,
    search: Option<Arc<AtomicBool>>,
    play: Option<Arc<AtomicBool>>,
    pub(super) page: Option<Arc<SongSearchPage>>,
    keys: Vec<String>,
}
impl State {
    fn stop(&mut self) {
        for c in [&mut self.search, &mut self.play] {
            if let Some(c) = c.take() {
                c.store(true, Ordering::Release)
            }
        }
        self.query.clear();
        self.page = None;
        self.keys.clear();
    }
}
fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_owned()
}
fn number(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.)
}
fn folder(v: &Value) -> String {
    let dir = text(v, "dir");
    if !dir.is_empty() {
        return dir;
    }
    text(v, "filePath")
        .trim_end_matches(['\\', '/'])
        .rsplit_once(['\\', '/'])
        .map_or_else(String::new, |(p, _)| p.to_owned())
}
fn order(view: &AlbumViewState, items: &[Variant], page: &SongSearchPage) -> Vec<usize> {
    let f = &view.filters;
    let mut ids = (0..items.len())
        .filter(|&i| {
            let v = &items[i];
            let t = &v.track;
            (!f.lossless || v.lossless)
                && (!f.dsd
                    || matches!(
                        text(t, "format").to_ascii_lowercase().as_str(),
                        "dsf" | "dff" | "dsd" | "sacd iso"
                    ))
                && f.sample_rate
                    .is_none_or(|n| t["sampleRate"].as_i64() == Some(n))
                && f.bit_depth
                    .is_none_or(|n| t["bitDepth"].as_i64() == Some(n))
                && f.folder.as_ref().is_none_or(|d| folder(t) == *d)
                && f.provider.as_ref().is_none_or(|p| &v.source == p)
        })
        .collect::<Vec<_>>();
    ids.sort_by(|&a, &b| {
        let (a, b) = (&items[a].track, &items[b].track);
        let sort_index = |v: &Value, k: &str| {
            v[k].as_f64()
                .filter(|n| n.is_finite() && *n > 0.)
                .unwrap_or(f64::MAX)
        };
        let titles = || title_order(&text(a, "title"), &text(b, "title"));
        let by = match view.sort_key {
            AlbumSort::Playlist => Cmp::Equal,
            AlbumSort::Title => titles(),
            AlbumSort::Artist => title_order(&text(a, "artist"), &text(b, "artist")),
            AlbumSort::Album => title_order(&text(a, "album"), &text(b, "album")),
            AlbumSort::Format => title_order(&text(a, "format"), &text(b, "format")),
            AlbumSort::SampleRate => number(a, "sampleRate").total_cmp(&number(b, "sampleRate")),
            AlbumSort::Duration => number(a, "duration").total_cmp(&number(b, "duration")),
            AlbumSort::AddedAt => number(a, "addedAt").total_cmp(&number(b, "addedAt")),
            AlbumSort::LastPlayed => {
                let stamp = |v: &Value| {
                    page.local_records
                        .get(&text(v, "id"))
                        .map_or(0, |t| t.last_played_at)
                };
                stamp(a).cmp(&stamp(b))
            }
            AlbumSort::TrackNumber => (sort_index(a, "discNumber"), sort_index(a, "trackNumber"))
                .partial_cmp(&(sort_index(b, "discNumber"), sort_index(b, "trackNumber")))
                .unwrap_or(Cmp::Equal)
                .then_with(|| title_order(&text(a, "fileName"), &text(b, "fileName")))
                .then_with(titles),
        };
        if view.sort_direction == twilight_core::twilight_db::library::SortDirection::Desc {
            by.reverse()
        } else {
            by
        }
    });
    ids
}
fn projection(
    rt: &TwilightRuntime,
    page: &SongSearchPage,
    view: &AlbumViewState,
) -> anyhow::Result<(Status, Vec<LibraryTrackItem>)> {
    let covers = crate::library_projection::CoverResolver::new(rt);
    let mut labels = HashMap::new();
    let mut rows = vec![];
    for i in order(view, &page.items, page) {
        let v = &page.items[i];
        let t = &v.track;
        let id = SongSearchPage::row_key(t)?;
        if !v.local {
            labels.insert(id.clone(), v.source_name.clone());
        }
        rows.push(LibraryTrackItem {
            local_artist_links: page.local_records.get(&text(t, "id")).filter(|_| v.local).map(|r| r.local_artist_links.clone()).unwrap_or_default(),
            id,
            title: text(t, "title"),
            artist: text(t, "artist"),
            album: text(t, "album"),
            duration_sec: number(t, "duration"),
            cover_url: covers.search_reference(t),
            explicit: t["isExplicit"] == true,
            rating: 0,
            rating_steps: None,
            format_badge: text(t, "format").to_uppercase(),
            version_label: None,
            metadata_match_label: None,
            sample_rate_hz: t["sampleRate"].as_i64(),
            bit_depth: t["bitDepth"].as_i64(),
        });
    }
    let mut failed = 0;
    let health = page
        .health
        .values()
        .map(|h| {
            let (label, bad) = if let Some(plugin) =
                h.plugin_status.as_ref().filter(|v| v.as_str() != "enabled")
            {
                (format!("插件 {plugin}"), true)
            } else if !h.searchable {
                ("不支持搜索".into(), true)
            } else if let Some(err) = &h.last_error {
                (crate::search_page::format_failure(err), true)
            } else if !h.available {
                ("音源不可用".into(), true)
            } else if let Some(rate) = h.playback_url_success_rate.filter(|r| *r < 0.95) {
                (format!("播放 URL {:.0}%", rate * 100.), false)
            } else {
                (format!("{} 首", h.result_count), false)
            };
            if bad {
                failed += 1
            }
            let pct = |n: f64| format!("{:.0}%", 100. * n.clamp(0., 1.));
            let mut details = vec![
                h.provider_name.clone(),
                if h.available {
                    "可用".into()
                } else {
                    "不可用".into()
                },
                if h.searchable {
                    "支持搜索".into()
                } else {
                    "不支持搜索".into()
                },
            ];
            if let Some(rate) = h.success_rate {
                details.push(format!("调用成功率 {}", pct(rate)));
            }
            if let Some(rate) = h.playback_url_success_rate {
                details.push(format!("播放 URL 成功率 {}", pct(rate)));
            }
            details.push(format!("结果 {} 首", h.result_count));
            for (k, v) in [
                ("最近错误", &h.last_error),
                ("播放 URL 最近错误", &h.playback_url_last_error),
                ("最后检查", &h.last_checked_at),
            ] {
                if let Some(v) = v {
                    details.push(format!("{k} {v}"));
                }
            }
            twilight_pages::local_pages::online_catalog::Health {
                id: h.provider_id.clone(),
                name: h.provider_name.clone(),
                label,
                detail: details.join(" · "),
                error: bad,
                warning: !bad
                    && (h.success_rate.is_some_and(|n| n < 0.95)
                        || h.playback_url_success_rate.is_some_and(|n| n < 0.95)),
            }
        })
        .collect::<Vec<_>>();
    let n = rows.len();
    let total = health.len();
    let summary = if failed > 0 {
        format!("找到 {n} 首，{failed}/{total} 个在线音源不可用")
    } else {
        format!("找到 {n} 首，已合并本地库和 {total} 个在线音源")
    };
    Ok((
        Status {
            summary,
            health,
            labels,
            error: false,
        },
        rows,
    ))
}
impl TwilightDesktopApp {
    pub(super) fn clear_online_catalog(&mut self, cx: &mut Context<Self>) {
        self.online_catalog.stop();
        self.local_pages.update(cx, |p, cx| {
            if p.online_catalog.take().is_some() {
                p.library_rows = None;
                cx.notify();
            }
        });
    }
    fn publish_online_catalog(
        &mut self,
        status: Status,
        rows: Vec<LibraryTrackItem>,
        cx: &mut Context<Self>,
    ) {
        self.online_catalog.keys = rows.iter().map(|r| r.id.clone()).collect();
        let rows = Arc::new(rows);
        let len = rows.len();
        self.library_view = None;
        self.playlist_view = None;
        self.local_pages.update(cx, |p, cx| {
            p.online_catalog = Some(status);
            p.model.content_revision = p.model.content_revision.saturating_add(1);
            p.set_library_rows(LibraryRowsSource { sample: None, read_render: None,
                total: len,
                read: Arc::new(move |r| {
                    Ok((r.start.min(len)..r.end.min(len))
                        .map(|i| (i, rows[i].clone()))
                        .collect())
                }),
            });
            cx.notify()
        });
    }
    pub(super) fn update_online_catalog(&mut self, cx: &mut Context<Self>) -> bool {
        let m = &self.local_pages.read(cx).model;
        let q = m.search_query.trim().to_owned();
        let enabled = m.online_search_enabled
            && !q.is_empty()
            && m.route == LocalPageRoute::SongList
            && m.song_display_mode == SongListDisplayMode::Table
            && m.detail_section == LibraryDetailSection::Tracks
            && m.curation.active_folder.is_none()
            && self
                .shared
                .lock()
                .is_ok_and(|s| s.active_page_id == "allSongs");
        if !enabled {
            if !self.online_catalog.query.is_empty() {
                self.clear_online_catalog(cx)
            }
            return false;
        }
        let Some(rt) = self.runtime.clone() else {
            return false;
        };
        let prefs = m.catalog_view.clone();
        if self.online_catalog.query == q {
            if let Some(page) = &self.online_catalog.page {
                match projection(&rt, page, &prefs) {
                    Ok((s, r)) => self.publish_online_catalog(s, r, cx),
                    Err(e) => self.online_error(e.to_string(), cx),
                }
            }
            return true;
        }
        self.online_catalog.stop();
        self.online_catalog.query = q.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.online_catalog.search = Some(cancel.clone());
        let c = cancel.clone();
        self.publish_online_catalog(
            Status {
                summary: "正在同时搜索本地库和在线音源".into(),
                ..Default::default()
            },
            vec![],
            cx,
        );
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            rt.search_songs(
                SongSearchRequest {
                    query: q,
                    limit: 100,
                    offset: 0,
                    local_only: false,
                },
                c,
            )
            .await
        });
        cx.spawn(async move |this, cx| {
            let res = job.await;
            let _ = this.update(cx, |app, cx| {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                app.online_catalog.search = None;
                match res {
                    Ok(Ok(page)) => {
                        app.online_catalog.page = Some(Arc::new(page));
                        app.update_online_catalog(cx);
                    }
                    Ok(Err(e)) => app.online_error(e.to_string(), cx),
                    Err(e) => app.online_error(e.to_string(), cx),
                }
            });
        })
        .detach();
        true
    }
    fn online_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.local_pages.update(cx, |p, cx| {
            if let Some(s) = &mut p.online_catalog {
                s.error = true;
                s.summary = format!(
                    "统一搜索失败：{}",
                    crate::search_page::format_failure(&error)
                );
                cx.notify()
            }
        });
    }
    pub(super) fn online_play(
        &mut self,
        key: Option<&str>,
        shuffle: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.online_catalog.query.is_empty() {
            return false;
        }
        let (Some(page), Some(rt)) = (self.online_catalog.page.clone(), self.runtime.clone())
        else {
            return true;
        };
        let mut keys = self.online_catalog.keys.clone();
        if keys.is_empty() {
            return true;
        }
        let selected = key.map(str::to_owned).unwrap_or_else(|| {
            keys[if shuffle {
                (now_epoch_ms().unsigned_abs() as usize) % keys.len()
            } else {
                0
            }]
            .clone()
        });
        if !keys.contains(&selected) {
            return true;
        }
        if key.is_some() && page.row(&selected).is_some_and(|v| v.source == "network") {
            keys = vec![selected.clone()];
        }
        if let Some(c) = self.online_catalog.play.take() {
            c.store(true, Ordering::Release)
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.online_catalog.play = Some(cancel.clone());
        let c = cancel.clone();
        let mode = if shuffle {
            PlaybackOrderMode::Shuffle
        } else {
            rt.app().playback().snapshot().play_mode
        };
        let r = rt.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            r.play_visible_search_rows(page, keys, selected, mode, c)
                .await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |app, cx| {
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                app.online_catalog.play = None;
                match result {
                    Ok(Ok(state)) => app.project_playback(&rt, &state, cx),
                    Ok(Err(e)) => app.online_error(e.to_string(), cx),
                    Err(e) => app.online_error(e.to_string(), cx),
                }
            });
        })
        .detach();
        true
    }
}
