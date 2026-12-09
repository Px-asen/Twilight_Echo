#![cfg(feature = "full")]
use twilight_core::{
    CommandPaletteContext,
    twilight_db::{TwilightDb, library::*},
};
use twilight_pages::command_palette::{Model, Target, actions, move_selection, rebuild};
#[test]
fn command_targets_availability_and_keyboard_selection_follow_live_context() {
    let mut model = Model::default();
    let context = CommandPaletteContext::default();
    rebuild(&mut model, &context, "");
    assert_eq!(model.rows.len(), 13);
    assert_eq!(model.rows[model.selected].id, "page:zones");
    move_selection(&mut model, 1);
    assert_eq!(model.rows[model.selected].id, "equalizer");
    assert!(
        actions(&context)
            .into_iter()
            .find(|row| row.id == "playback-order")
            .is_some_and(|row| row.target == Target::History)
    );
    let mut live = context;
    live.has_current_track = true;
    live.queue_len = 5;
    live.can_undo_queue = true;
    live.undo_label = Some("清空队列".into());
    rebuild(&mut model, &live, ">撤销");
    assert_eq!(model.rows.len(), 1);
    assert!(model.rows[0].disabled.is_none());
    live.can_undo_queue = false;
    rebuild(&mut model, &live, ">撤销");
    assert!(model.rows[0].disabled.is_some());
    rebuild(&mut model, &live, ">language");
    assert!(!model.rows.is_empty());
    assert!(
        model
            .rows
            .iter()
            .all(|row| matches!(row.target, Target::Settings { .. }))
    );
}
#[test]
fn palette_database_pages_cover_tracks_beyond_500_and_preserve_track_fences() {
    let db = TwilightDb::open_in_memory().unwrap();
    let input = (0..1207)
        .map(|i| TrackInput {
            id: format!("track-{i:04}"),
            title: format!("Needle {i:04}"),
            source: "local".into(),
            file_path: format!("D:/test/{i}.wav"),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    upsert_tracks(&db, &input).unwrap();
    let mut ids = std::collections::HashSet::new();
    for offset in (0..1220).step_by(20) {
        let page = twilight_app::command_palette::search(&db, "Needle", offset).unwrap();
        assert_eq!(page.has_more, offset + 20 < 1207);
        for row in page.rows {
            if let Target::Track(track) = row.target {
                assert!(ids.insert(track.id));
            }
        }
    }
    assert_eq!(ids.len(), 1207);
    assert!(ids.contains("track-1206"));
    assert!(
        twilight_app::command_palette::search(&db, ">Needle", 0)
            .unwrap()
            .rows
            .is_empty()
    );
}

#[test]
fn palette_preedit_filters_the_full_local_playlist_index_without_song_results() {
    use twilight_core::twilight_db::personal::upsert_playlist;
    let db = TwilightDb::open_in_memory().unwrap();
    for i in 0..26 {
        upsert_playlist(&db,&format!("other-{i}"),&format!("其他歌单 {i}"),"manual","",None,false,None,None,&[]).unwrap();
    }
    upsert_playlist(&db,"target","中文目标歌单","aggregate","",None,false,None,None,&[]).unwrap();
    db.write(|tx| {
        tx.execute("UPDATE playlists SET updated_at=0 WHERE id='target'",[])?;
        Ok(())
    }).unwrap();
    let mut model = Model {
        local_playlists: twilight_app::command_palette::local_playlists(&db).unwrap(),
        composing: true,
        ..Default::default()
    };
    let context = CommandPaletteContext::default();
    rebuild(&mut model,&context,"");
    assert!(!model.has_more);
    assert!(!model.rows.iter().any(|r|matches!(r.target,Target::Playlist(_))));
    rebuild(&mut model,&context,"歌");
    assert!(model.has_more);
    assert_eq!(model.rows.iter().filter(|r|matches!(r.target,Target::Playlist(_))).count(),20);
    assert!(!model.rows.iter().any(|r|r.id=="playlist:target"));
    model.offset=20;
    rebuild(&mut model,&context,"歌");
    assert!(!model.has_more);
    assert!(model.rows.iter().any(|r|r.id=="playlist:target"));
    model.offset=0;
    rebuild(&mut model,&context,"中文目标");
    assert!(model.media.is_empty());
    assert_eq!(model.rows.len(),1);
    assert_eq!(model.rows[0].target,Target::Playlist("target".into()));
    assert!(model.rows[0].description.contains("聚合歌单"));
    assert!(!model.has_more);
    model.media_has_more=true;
    rebuild(&mut model,&context,"中文目标");
    assert!(model.has_more,"song pagination must survive a short local playlist page");
    rebuild(&mut model,&context,">中文目标");
    assert!(model.rows.is_empty());
    assert!(!model.has_more);
    let legacy_page=twilight_app::command_palette::search(&db,"中文目标",0).unwrap();
    assert_eq!(legacy_page.rows.len(),1,"database search keeps its existing playlist contract");
}
