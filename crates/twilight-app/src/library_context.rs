//! A context menu owns stable track targets, independently of subsequent UI sorting/selection.
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use twilight_core::twilight_db::{
    exploration_store::list_track_sources,
    library::{TrackRecord, get_track_by_id},
    music_preferences::{get_track_preference, set_track_preference},
    music_ratings::{local_track_detail, set_track_rating},
    music_tags::{assign_tracks_to_tag, list_all_tags, list_tags_for_track, list_track_ids_for_tag},
    personal::{PreferenceState, build_target_key, toggle_track_favorites},
};
use twilight_core::{AppCore, library_view::LibraryView};
use twilight_ui::{ContextMenuEntry, UiLocale, l};

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Debug,Clone)]
pub(crate) struct LibraryMenu {
    pub view:twilight_core::twilight_db::library::QueryWindowSnapshot,
    pub fence:twilight_core::twilight_db::library::QueryFence,
    pub index:usize,
    pub aggregates:Vec<(String,String)>,
    pub matched:bool,
    pub bookmark:Option<twilight_core::playback::PlaybackBookmark>,
}
#[derive(Debug, Clone)]
pub struct TrackContext {
    pub(crate) library:Option<LibraryMenu>,
    pub clicked: TrackRecord,
    pub tracks: Vec<TrackRecord>,
    pub uses_selection: bool,
    pub all_favorite: bool,
    pub all_banned: bool,
    pub current_rating_steps: Option<u8>,
    pub available_tags: Vec<(String, String, bool)>,
    pub source_count: usize,
    pub playlists: Vec<(String, String)>,
    pub artists: Vec<(String, String)>,
    pub playlist_id: Option<String>,
    /// Preserve the clicked occurrence (including duplicates) for play-from-this-row commands.
    pub playlist_play_row:
        Option<(twilight_core::twilight_db::playlist_view::PlaylistSnapshot, usize)>,
}

impl TrackContext {
    pub fn capture(
        core: &AppCore,
        view: Option<&LibraryView>,
        track_id: &str,
        ranges: &[(usize, usize)],
    ) -> anyhow::Result<Self> {
        Self::capture_at(core,view,None,track_id,ranges)
    }
    pub fn capture_at(core:&AppCore,view:Option<&LibraryView>,row_index:Option<usize>,track_id:&str,ranges:&[(usize,usize)])->anyhow::Result<Self>{
        let clicked = get_track_by_id(core.db(), track_id)?
            .ok_or_else(|| anyhow::anyhow!("歌曲已不在音乐库中"))?;
        let (index, tracks, uses_selection) = if let Some(view) = view {
            let index=row_index.or_else(||view.query_window().rowids.iter().position(|r|*r==clicked.rowid_seq))
                .ok_or_else(||anyhow::anyhow!("曲目已不在当前视图"))?;
            anyhow::ensure!(view.query_window().rowids.get(index)==Some(&clicked.rowid_seq),"曲目位置已变化，请重新选择");
            let (tracks,selected)=view.context_tracks_at(index,ranges)?;
            (index,tracks,selected)
        } else { (0,vec![clicked.clone()],false) };
        let mut captured=Self::from_tracks(core,clicked,tracks,uses_selection)?;
        if let Some(v)=view{
            let single=captured.tracks.len()==1;
            let matched=if single&&captured.clicked.source=="local" {
                twilight_core::twilight_db::library::metadata_match::read(core.db(),&captured.clicked.id,captured.clicked.version)?["metadataMatch"].is_object()
            }else{false};
            let bookmark=if single {core.playback().preferred_library_bookmark(&captured.clicked)?}else{None};
            let aggregates=twilight_core::twilight_db::personal::list_playlists(core.db())?.into_iter().filter(|p|p.kind=="aggregate"&&p.external_source_path.is_none()).map(|p|(p.id,p.name)).collect();
            captured.library=Some(LibraryMenu{view:v.query_window().clone(),fence:v.query_fence(),index,aggregates,matched,bookmark});
        }
        Ok(captured)
    }

    pub fn capture_playlist(
        core: &AppCore,
        view: &twilight_core::twilight_db::playlist_view::PlaylistSnapshot,
        index: usize,
        track_id: &str,
        ranges: &[(usize, usize)],
    ) -> anyhow::Result<Self> {
        let clicked = twilight_core::twilight_db::playlist_view::read_playlist_rows(
            core.db(),
            view,
            index..index + 1,
        )?
        .pop()
        .ok_or_else(|| anyhow::anyhow!("歌曲已不在歌单中"))?
        .1;
        anyhow::ensure!(
            clicked.item.track_id == track_id,
            "歌单条目已变化，请刷新后重试"
        );
        let clicked = clicked
            .track
            .ok_or_else(|| anyhow::anyhow!("这首歌曲的来源尚未接通，无法执行曲库操作"))?;
        let (rows, uses_selection) = twilight_core::twilight_db::playlist_view::context_rows(
            core.db(),
            view,
            index,
            ranges,
        )?;
        let tracks = rows
            .into_iter()
            .map(|row| {
                row.track
                    .ok_or_else(|| anyhow::anyhow!("选择中包含未接通来源的歌曲，请调整选择后重试"))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let mut context = Self::from_tracks(core, clicked, tracks, uses_selection)?;
        context.playlist_play_row = Some((view.clone(), index));
        if view.playlist.kind == "manual" && view.playlist.external_source_path.is_none() {
            context.playlist_id = Some(view.playlist.id.clone());
        }
        Ok(context)
    }

    fn from_tracks(
        core: &AppCore,
        clicked: TrackRecord,
        tracks: Vec<TrackRecord>,
        uses_selection: bool,
    ) -> anyhow::Result<Self> {
        let clicked_pref =
            get_track_preference(core.db(), &clicked.id).unwrap_or(PreferenceState::None);
        let all_favorite = !uses_selection && clicked_pref == PreferenceState::Favorite;
        let all_banned = if !uses_selection {
            clicked_pref == PreferenceState::Ban
        } else if tracks.is_empty() {
            false
        } else {
            let ids: Vec<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
            core.db()
                .read(|conn| {
                    let mut stmt = conn.prepare_cached(
                        "SELECT state FROM personal_preference_values WHERE target_key = ?1",
                    )?;
                    for tid in &ids {
                        let key = build_target_key("entity", "track", tid);
                        let state: Option<String> = stmt.query_row([&key], |r| r.get(0)).ok();
                        if state.as_deref() != Some("ban") {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                })
                .unwrap_or(false)
        };

        let current_rating_steps = local_track_detail(core.db(), &clicked.id)
            .ok()
            .and_then(|detail| detail.value.and_then(|v| v.steps))
            .and_then(|s| u8::try_from(s).ok())
            .filter(|s| (1..=10).contains(s))
            .or_else(|| {
                clicked
                    .rating_steps
                    .and_then(|s| u8::try_from(s).ok())
                    .filter(|s| (1..=10).contains(s))
            });

        let available_tags = {
            let all = list_all_tags(core.db()).unwrap_or_default();
            let assigned: HashSet<String> = list_tags_for_track(core.db(), &clicked.id)
                .unwrap_or_default()
                .into_iter()
                .map(|tag| tag.id)
                .collect();
            all.into_iter()
                .map(|tag| {
                    let is_assigned = assigned.contains(&tag.id);
                    (tag.id, tag.name, is_assigned)
                })
                .collect()
        };

        let source_count = list_track_sources(core.db(), &clicked.id)
            .map(|sources| sources.len())
            .unwrap_or(1)
            .max(1);

        let artists = core.db().read(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT artist_key,artist_name FROM track_artist_credits WHERE track_id=?1 ORDER BY ord",
            )?;
            Ok(stmt
                .query_map([&clicked.id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        Ok(Self {
            library:None,
            playlist_id: None,
            playlist_play_row: None,
            artists,
            clicked,
            tracks,
            uses_selection,
            all_favorite,
            all_banned,
            current_rating_steps,
            available_tags,
            source_count,
            playlists: twilight_core::twilight_db::personal::list_playlists(core.db())?
                .into_iter()
                .filter(|playlist| {
                    playlist.kind == "manual" && playlist.external_source_path.is_none()
                })
                .map(|playlist| (playlist.id, playlist.name))
                .collect(),
        })
    }

    pub fn entries(&self) -> Vec<ContextMenuEntry> {
        self.entries_for(UiLocale::ZhCn)
    }

    pub fn entries_for(&self, locale: UiLocale) -> Vec<ContextMenuEntry> {
        let count = self.tracks.len();
        let suffix = if count > 1 {
            format!(" ({count})")
        } else {
            String::new()
        };

        // Indices 0..=6 (single) and 0..=2 (multi) are locked by E2E contracts (`F07-T1-03`, `T3-03`).
        let mut entries = vec![ContextMenuEntry::action(
            "append",
            format!("{}{suffix}", l(locale, "添加到播放队列", "Add to Queue")),
        )];
        if count == 1 {
            entries.push(ContextMenuEntry::action("next", l(locale, "下一首播放", "Play Next")));
            let mv_entry = ContextMenuEntry::action("play-movie", l(locale, "播放 MV", "Play Music Video"));
            entries.push(
                if matches!(self.clicked.source.as_str(), "radio" | "podcast") {
                    mv_entry.disabled(true)
                } else {
                    mv_entry
                },
            );
        }
        entries.push(ContextMenuEntry::action(
            "copy",
            format!("{}{suffix}", l(locale, "复制歌曲名-作者", "Copy Title and Artist")),
        ));
        if count == 1 {
            let artist_label = l(locale, "查看歌手", "View Artist");
            let album_label = l(locale, "查看专辑", "View Album");
            if let [(id, _)] = self.artists.as_slice() {
                entries.push(ContextMenuEntry::action(format!("artist:{id}"), artist_label));
            } else if self.artists.len() > 1 {
                entries.push(ContextMenuEntry::Submenu {
                    id: "artists".into(),
                    label: artist_label.into(),
                    entries: self
                        .artists
                        .iter()
                        .map(|(id, name)| {
                            ContextMenuEntry::action(format!("artist:{id}"), name.clone())
                        })
                        .collect(),
                });
            } else {
                entries.push(ContextMenuEntry::action("artist:", artist_label).disabled(true));
            }
            if !self.clicked.album.trim().is_empty() {
                entries.push(ContextMenuEntry::action("album", album_label));
            } else {
                entries.push(ContextMenuEntry::action("album-empty", album_label).disabled(true));
            }
        }

        let favorite = if self.uses_selection {
            l(locale, "切换应用收藏", "Toggle Favorite")
        } else if self.all_favorite {
            l(locale, "移出应用收藏", "Remove from Favorites")
        } else {
            l(locale, "加入应用收藏", "Add to Favorites")
        };
        entries.push(ContextMenuEntry::action(
            "favorite",
            format!("{favorite}{suffix}"),
        ));

        if count == 1 {
            // Index 7 (single): ban toggle.
            entries.push(ContextMenuEntry::action(
                "ban",
                if self.all_banned { l(locale, "取消禁播", "Unblock Track") } else { l(locale, "禁播", "Block Track") },
            ));
            // Index 8 (single): exact fallback index for `F06-T1-05` & `F06-T2-04`.
            entries.push(ContextMenuEntry::action("track-info", l(locale, "歌曲信息", "Track Info")));
            // Index 9 (single): versions manager.
            entries.push(ContextMenuEntry::action("versions", l(locale, "歌曲与专辑版本", "Track and Album Versions")));
            if self.source_count > 1 {
                entries.push(ContextMenuEntry::action("source-picker", l(locale, "切换播放来源…", "Switch Playback Source…")));
            }
            if self.clicked.source == "local" {
                entries.push(ContextMenuEntry::action("reveal", l(locale, "打开文件所在位置", "Show in Folder")));
            }
            if self.clicked.source == "local" && !self.clicked.portable_path.is_empty() {
                entries.push(ContextMenuEntry::action("remove-from-library", l(locale, "从音乐库移除", "Remove from Library")));
                entries.push(ContextMenuEntry::action("move-to-trash", l(locale, "移到回收站", "Move to Recycle Bin")).danger(true));
            }
            entries.push(ContextMenuEntry::action("genre-evidence", l(locale, "查看流派证据与人工覆写", "Genre Sources and Overrides")));

            let mut rate_entries = Vec::with_capacity(11);
            for step in (1u8..=10).rev() {
                let unit = l(locale, "星", if step == 2 { "star" } else { "stars" });
                let text = format!("{:.1} {unit}", f32::from(step) / 2.0);
                let label = if self.current_rating_steps == Some(step) {
                    format!("✓ {text}")
                } else {
                    text
                };
                rate_entries.push(ContextMenuEntry::action(format!("rate:{step}"), label));
            }
            rate_entries.push(ContextMenuEntry::action("rate:clear", l(locale, "清除评分", "Clear Rating")));
            entries.push(ContextMenuEntry::Submenu {
                id: "rate".into(),
                label: l(locale, "个人评分", "My Rating").into(),
                entries: rate_entries,
            });

            let mut tag_entries: Vec<ContextMenuEntry> = self
                .available_tags
                .iter()
                .map(|(id, name, assigned)| {
                    ContextMenuEntry::action(
                        format!("tags:toggle:{id}"),
                        if *assigned {
                            format!("✓ {name}")
                        } else {
                            name.clone()
                        },
                    )
                })
                .collect();
            tag_entries.push(ContextMenuEntry::action("tags:manage", l(locale, "管理标签…", "Manage Tags…")));
            entries.push(ContextMenuEntry::Submenu {
                id: "tags".into(),
                label: l(locale, "个人标签", "My Tags").into(),
                entries: tag_entries,
            });
        } else {
            // Multi-track: indices 3+.
            entries.push(ContextMenuEntry::action(
                "ban",
                if self.all_banned {
                    format!("{}{suffix}", l(locale, "批量取消禁播", "Unblock Tracks"))
                } else {
                    format!("{}{suffix}", l(locale, "批量禁播", "Block Tracks"))
                },
            ));
            let local=self.tracks.iter().filter(|t|t.source=="local" && !t.portable_path.is_empty()).count();
            if local>0 {
                let suffix=if local>1{format!(" ({local})")}else{String::new()};
                entries.push(ContextMenuEntry::action("remove-from-library", format!("{}{suffix}", l(locale, "从音乐库移除", "Remove from Library"))));
                entries.push(
                    ContextMenuEntry::action("move-to-trash", format!("{}{suffix}", l(locale, "移到回收站", "Move to Recycle Bin")))
                        .danger(true),
                );
            }

            let mut tag_entries: Vec<ContextMenuEntry> = self
                .available_tags
                .iter()
                .map(|(id, name, _)| {
                    ContextMenuEntry::action(format!("tags:toggle:{id}"), name.clone())
                })
                .collect();
            tag_entries.push(ContextMenuEntry::action("tags:manage", l(locale, "管理标签…", "Manage Tags…")));
            entries.push(ContextMenuEntry::Submenu {
                id: "tags".into(),
                label: l(locale, "批量标签", "Tag Selected Tracks").into(),
                entries: tag_entries,
            });
        }

        if let Some(library)=&self.library{
            if count==1&&self.clicked.source=="local"{
                entries.push(ContextMenuEntry::action("library:rematch", l(locale, "重新匹配流媒体元数据", "Rematch Streaming Metadata")));
                if library.matched{entries.push(ContextMenuEntry::action("library:clear-match", l(locale, "取消流媒体匹配", "Remove Streaming Match")));}
            }
            if library.bookmark.is_some(){entries.push(ContextMenuEntry::action("library:bookmark", l(locale, "从书签继续", "Resume from Bookmark")));}
            let mut targets=vec![ContextMenuEntry::action("library:aggregate-create", l(locale, "新建聚合歌单…", "New Combined Playlist…"))];
            targets.extend(library.aggregates.iter().map(|(id,name)|ContextMenuEntry::action(format!("library:aggregate:{id}"),name.clone())));
            if library.aggregates.is_empty(){targets.push(ContextMenuEntry::action("library:aggregate-empty", l(locale, "暂无聚合歌单", "No combined playlists")).disabled(true));}
            entries.push(ContextMenuEntry::Submenu{id:"library:aggregate-targets".into(),label:format!("{}{suffix}", l(locale, "添加到聚合歌单", "Add to Combined Playlist")).into(),entries:targets});
        }
        // `playlists` MUST remain the LAST submenu (locked by `addRowToPlaylistViaContext`).
        let mut playlists = vec![ContextMenuEntry::action("playlist-create", l(locale, "创建新歌单...", "New Playlist…"))];
        playlists.extend(self.playlists.iter().map(|(id, name)| {
            ContextMenuEntry::action(format!("playlist-add:{id}"), name.clone())
        }));
        entries.push(ContextMenuEntry::Submenu {
            id: "playlists".into(),
            label: format!("{}{suffix}", l(locale, "加入到歌单", "Add to Playlist")).into(),
            entries: playlists,
        });
        if self.playlist_id.is_some() {
            entries.push(ContextMenuEntry::action(
                "playlist-remove",
                format!("{}{suffix}", l(locale, "从当前歌单移除", "Remove from This Playlist")),
            ));
        }
        entries
    }

    pub fn copy_text(&self) -> String {
        self.tracks
            .iter()
            .map(|track| {
                [track.title.trim(), track.artist.trim()]
                    .into_iter()
                    .filter(|value| !value.is_empty())
                    .collect::<Vec<_>>()
                    .join(" - ")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn run(&self, core: &AppCore, command: &str) -> anyhow::Result<()> {
        if let Some(scope)=&self.library {core.db().read(|c|scope.fence.check(c))?;}
        if let Some(id) = command.strip_prefix("playlist-add:") {
            twilight_core::twilight_db::personal::append_tracks_to_manual_playlist(
                core.db(),
                Some(id),
                "",
                &self.tracks,
            )?;
            return Ok(());
        }
        if let Some(rate_arg) = command.strip_prefix("rate:") {
            let steps = if rate_arg == "clear" {
                None
            } else {
                let parsed: i64 = rate_arg
                    .parse()
                    .map_err(|_| anyhow::anyhow!("无效的评分档位：{rate_arg}"))?;
                anyhow::ensure!(
                    (1..=10).contains(&parsed),
                    "评分必须为 0.5 到 5.0 星（1–10 步）"
                );
                Some(parsed)
            };
            let now = now_epoch_ms();
            let mut seen = HashSet::new();
            for track in &self.tracks {
                if seen.insert(track.id.as_str()) {
                    set_track_rating(core.db(), &track.id, None, steps, now)?;
                }
            }
            return Ok(());
        }
        if let Some(tag_id) = command.strip_prefix("tags:toggle:") {
            let ids: Vec<String> = self.tracks.iter().map(|t| t.id.clone()).collect();
            let present = if self.tracks.len() == 1 {
                !self
                    .available_tags
                    .iter()
                    .any(|(id, _, assigned)| id == tag_id && *assigned)
            } else {
                let tagged: HashSet<String> = list_track_ids_for_tag(core.db(), tag_id)?
                    .into_iter()
                    .collect();
                !ids.iter().all(|id| tagged.contains(id))
            };
            assign_tracks_to_tag(core.db(), tag_id, &ids, present)?;
            return Ok(());
        }
        match command {
            "playlist-remove" => {
                let id = self
                    .playlist_id
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("当前不是可编辑歌单"))?;
                twilight_core::twilight_db::personal::remove_tracks_from_manual_playlist(
                    core.db(),
                    id,
                    &self.tracks,
                )?;
            }
            "favorite" => {
                toggle_track_favorites(core.db(), &self.tracks)?;
            }
            "ban" => {
                let target_state = if self.all_banned {
                    PreferenceState::None
                } else {
                    PreferenceState::Ban
                };
                let now = now_epoch_ms();
                let mut seen = HashSet::new();
                for track in &self.tracks {
                    if seen.insert(track.id.as_str()) {
                        set_track_preference(core.db(), &track.id, target_state, now)?;
                    }
                }
            }
            "remove-from-library" | "move-to-trash" => anyhow::bail!("移除需要先确认所选本地文件"),
            "append" | "next" => {
                core.playback()
                    .insert_library_tracks(&self.tracks, command == "next")?;
                core.playback()
                    .save_playback_session(core.settings().snapshot().playback_resume_mode)?;
            }
            _ => anyhow::bail!("未知歌曲菜单操作：{command}"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_core::twilight_db::{
        library::{LibraryQuery, TrackInput, upsert_tracks},
        music_preferences::exclusions::list_exclusions,
        music_tags::create_tag_local,
    };
    use twilight_core::{AppCore, AppCorePaths, library_view::LibraryView};

    fn action_id(entry: &ContextMenuEntry) -> Option<&str> {
        match entry {
            ContextMenuEntry::Action { id, .. } => Some(id.as_ref()),
            _ => None,
        }
    }

    fn submenu_id(entry: &ContextMenuEntry) -> Option<&str> {
        match entry {
            ContextMenuEntry::Submenu { id, .. } => Some(id.as_ref()),
            _ => None,
        }
    }

    fn is_disabled_action(entry: &ContextMenuEntry) -> bool {
        matches!(entry, ContextMenuEntry::Action { disabled: true, .. })
    }

    #[test]
    fn context_menu_enforces_e2e_index_locks_and_executes_curation_commands() {
        let dir = tempfile::tempdir().unwrap();
        let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();

        upsert_tracks(
            core.db(),
            &[
                TrackInput {
                    id: "t1".into(),
                    title: "Track One".into(),
                    artist: "Solo Artist".into(),
                    album: "Album One".into(),
                    source: "local".into(),
                    file_path: "D:/music/track1.flac".into(),
                    duration: 180.0,
                    ..Default::default()
                },
                TrackInput {
                    id: "t2".into(),
                    title: "Track Two".into(),
                    artist: "Solo Artist".into(),
                    album: "Album One".into(),
                    source: "local".into(),
                    file_path: "D:/music/track2.flac".into(),
                    duration: 200.0,
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        let tag = create_tag_local(core.db(), "Late Night", Some("#3b82f6")).unwrap();
        let view = LibraryView::open(core.db().clone(), &LibraryQuery::default()).unwrap();

        // Single-track menu index locks (0..=9 + playlists LAST submenu).
        let single = TrackContext::capture(&core, Some(&view), "t1", &[]).unwrap();
        let entries = single.entries();
        assert_eq!(action_id(&entries[0]), Some("append"));
        assert_eq!(action_id(&entries[1]), Some("next"));
        assert_eq!(action_id(&entries[2]), Some("play-movie"));
        assert_eq!(action_id(&entries[3]), Some("copy"));
        assert!(action_id(&entries[4]).is_some_and(|id| id.starts_with("artist:")));
        assert_eq!(action_id(&entries[5]), Some("album"));
        assert_eq!(action_id(&entries[6]), Some("favorite"));
        assert_eq!(action_id(&entries[7]), Some("ban"));
        assert_eq!(action_id(&entries[8]), Some("track-info"));
        assert_eq!(action_id(&entries[9]), Some("versions"));
        assert!(entries.iter().all(|e| action_id(e) != Some("source-picker")));

        let submenus: Vec<&str> = entries.iter().filter_map(submenu_id).collect();
        assert_eq!(
            submenus,
            vec!["rate", "tags", "library:aggregate-targets", "playlists"]
        );

        // Multi-source track exposes `source-picker`.
        let mut multi_source = single.clone();
        multi_source.source_count = 2;
        assert!(
            multi_source
                .entries()
                .iter()
                .any(|e| action_id(e) == Some("source-picker"))
        );

        // Multi-track menu index locks (0..=4 + playlists LAST submenu).
        let batch = TrackContext::capture(&core, Some(&view), "t1", &[(0, 2)]).unwrap();
        let batch_entries = batch.entries();
        assert_eq!(action_id(&batch_entries[0]), Some("append"));
        assert_eq!(action_id(&batch_entries[1]), Some("copy"));
        assert_eq!(action_id(&batch_entries[2]), Some("favorite"));
        assert_eq!(action_id(&batch_entries[3]), Some("ban"));
        assert_eq!(action_id(&batch_entries[4]), Some("remove-from-library"));
        let batch_submenus: Vec<&str> = batch_entries.iter().filter_map(submenu_id).collect();
        assert_eq!(batch_submenus, vec!["tags", "library:aggregate-targets", "playlists"]);

        // Execute Ban toggle (None -> Ban -> None).
        single.run(&core, "ban").unwrap();
        assert_eq!(
            get_track_preference(core.db(), "t1").unwrap(),
            PreferenceState::Ban
        );
        let recaptured = TrackContext::capture(&core, None, "t1", &[]).unwrap();
        assert!(recaptured.all_banned);
        recaptured.run(&core, "ban").unwrap();
        assert_eq!(
            get_track_preference(core.db(), "t1").unwrap(),
            PreferenceState::None
        );

        // Execute half-star rating & clear.
        let unrated = TrackContext::capture(&core, None, "t1", &[]).unwrap();
        unrated.run(&core, "rate:7").unwrap();
        let rated = TrackContext::capture(&core, None, "t1", &[]).unwrap();
        assert_eq!(rated.current_rating_steps, Some(7));
        rated.run(&core, "rate:clear").unwrap();
        let cleared = TrackContext::capture(&core, None, "t1", &[]).unwrap();
        assert_eq!(cleared.current_rating_steps, None);

        // Execute tag assign & unassign.
        let toggle_cmd = format!("tags:toggle:{}", tag.id);
        cleared.run(&core, &toggle_cmd).unwrap();
        let tagged = TrackContext::capture(&core, None, "t1", &[]).unwrap();
        assert!(
            tagged
                .available_tags
                .iter()
                .any(|(id, _, assigned)| id == &tag.id && *assigned)
        );
        tagged.run(&core, &toggle_cmd).unwrap();
        let untagged = TrackContext::capture(&core, None, "t1", &[]).unwrap();
        assert!(
            untagged
                .available_tags
                .iter()
                .any(|(id, _, assigned)| id == &tag.id && !*assigned)
        );

        // Context-menu commands cannot bypass the confirmation and file-identity lease.
        assert!(untagged.run(&core, "remove-from-library").is_err());
        assert!(untagged.run(&core, "move-to-trash").is_err());
        assert!(get_track_by_id(core.db(), "t1").unwrap().is_some());
        assert!(list_exclusions(core.db()).unwrap().is_empty());

        core.shutdown().unwrap();
    }

    #[test]
    fn context_menu_preserves_index_locks_on_empty_metadata_and_radio_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let core = AppCore::bootstrap(AppCorePaths::isolated(dir.path()), None, false).unwrap();

        upsert_tracks(
            core.db(),
            &[
                TrackInput {
                    id: "t-empty".into(),
                    title: "Untagged Demo".into(),
                    artist: String::new(),
                    album: String::new(),
                    source: "local".into(),
                    file_path: "D:/music/untagged.wav".into(),
                    duration: 120.0,
                    ..Default::default()
                },
                TrackInput {
                    id: "t-radio".into(),
                    title: "Radio Stream".into(),
                    artist: String::new(),
                    album: String::new(),
                    source: "radio".into(),
                    file_path: String::new(),
                    duration: 0.0,
                    ..Default::default()
                },
            ],
        )
        .unwrap();

        // Cleared-metadata local track: empty artist & album MUST NOT shift favorite (6) or track-info (8).
        let empty_ctx = TrackContext::capture(&core, None, "t-empty", &[]).unwrap();
        assert!(empty_ctx.artists.is_empty());
        assert!(empty_ctx.clicked.album.trim().is_empty());
        let entries = empty_ctx.entries();
        assert_eq!(action_id(&entries[0]), Some("append"));
        assert_eq!(action_id(&entries[1]), Some("next"));
        assert_eq!(action_id(&entries[2]), Some("play-movie"));
        assert!(!is_disabled_action(&entries[2]));
        assert_eq!(action_id(&entries[3]), Some("copy"));
        assert_eq!(action_id(&entries[4]), Some("artist:"));
        assert!(is_disabled_action(&entries[4]));
        assert_eq!(action_id(&entries[5]), Some("album-empty"));
        assert!(is_disabled_action(&entries[5]));
        assert_eq!(action_id(&entries[6]), Some("favorite"));
        assert_eq!(action_id(&entries[7]), Some("ban"));
        assert_eq!(action_id(&entries[8]), Some("track-info"));
        assert_eq!(action_id(&entries[9]), Some("versions"));
        assert_eq!(action_id(&entries[10]), Some("reveal"));
        assert_eq!(action_id(&entries[11]), Some("remove-from-library"));
        assert_eq!(
            submenu_id(entries.last().unwrap()),
            Some("playlists"),
            "playlists submenu must remain LAST even on empty-metadata tracks"
        );

        // Radio track with empty metadata keeps index 2 disabled and indices 6/8 locked.
        let radio_ctx = TrackContext::capture(&core, None, "t-radio", &[]).unwrap();
        let radio_entries = radio_ctx.entries();
        assert_eq!(action_id(&radio_entries[2]), Some("play-movie"));
        assert!(is_disabled_action(&radio_entries[2]));
        assert_eq!(action_id(&radio_entries[4]), Some("artist:"));
        assert!(is_disabled_action(&radio_entries[4]));
        assert_eq!(action_id(&radio_entries[5]), Some("album-empty"));
        assert!(is_disabled_action(&radio_entries[5]));
        assert_eq!(action_id(&radio_entries[6]), Some("favorite"));
        assert_eq!(action_id(&radio_entries[8]), Some("track-info"));
        assert_eq!(action_id(&radio_entries[9]), Some("versions"));
        assert_eq!(submenu_id(radio_entries.last().unwrap()), Some("playlists"));

        core.shutdown().unwrap();
    }
}
