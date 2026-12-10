use twilight_core::HomePageMode;
use twilight_pages::dialogs::DialogKind;
use twilight_pages::local_pages::{
    AnalyticsV2Model, HomeVariant, NcmToplistCard, resolve_home_variant,
};
use twilight_theme::presets::BuiltInThemePresetId;

#[test]
fn dialog_kind_track_info_title_matches_e2e_contract() {
    assert_eq!(
        DialogKind::TrackInfo.title(),
        "歌曲信息",
        "F06-T1-05 & F06-T2-04 require DialogKind::TrackInfo.title() == \"歌曲信息\""
    );
    assert_eq!(DialogKind::Import.title(), "导入本地音乐");
    assert_eq!(DialogKind::LibraryInbox.title(), "曲库暂存箱");
    assert_eq!(DialogKind::LibraryLoudness.title(), "ReplayGain 响度分析");
    assert_eq!(DialogKind::ListeningStatsClear.title(), "清除听歌统计");
}

#[test]
fn analytics_v2_model_default_and_legacy_deserialization_are_safe() {
    let model = AnalyticsV2Model::default();
    assert_eq!(model.rhythm_hourly.len(), 24);
    assert_eq!(model.rhythm_weekday.len(), 7);
    assert!(model.rhythm_hourly.iter().all(|&v| v == 0.0));
    assert!(model.rhythm_weekday.iter().all(|&v| v == 0.0));

    // Legacy payloads without rhythmHourly / rhythmWeekday deserialize cleanly via #[serde(default)].
    let legacy_json = r#"{
        "utcYear": 2024,
        "utcMonth": 6,
        "utcDay": 15,
        "todayKey": "2024-06-15",
        "totalSeconds": 120.5,
        "totalPlays": 3,
        "distinctTracks": 2,
        "favoriteTrack": null,
        "formats": [],
        "rhythmRangeDays": 30,
        "rhythmSummary": null,
        "footprintDays": [],
        "footprintActiveDays": 1,
        "footprintLongestStreak": 1,
        "footprintBestDay": null,
        "rankingsTab": "tracks",
        "rankingsSort": "seconds",
        "rankedTracks": [],
        "rankedArtists": [],
        "clearNotice": null
    }"#;
    let parsed: AnalyticsV2Model = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(parsed.utc_year, 2024);
    assert_eq!(parsed.today_key, "2024-06-15");
    assert_eq!(parsed.total_plays, 3);
    assert!(parsed.rhythm_hourly.is_empty());
    assert!(parsed.rhythm_weekday.is_empty());
}

#[test]
fn home_variant_resolution_and_ncm_toplist_card_roundtrip() {
    assert_eq!(
        resolve_home_variant(HomePageMode::Streaming, 10, BuiltInThemePresetId::TwilightEchoDefault),
        HomeVariant::OnlineHome
    );
    assert_eq!(
        resolve_home_variant(HomePageMode::Auto, 0, BuiltInThemePresetId::TwilightEchoDefault),
        HomeVariant::OnlineHome
    );
    assert_eq!(
        resolve_home_variant(HomePageMode::Local, 1, BuiltInThemePresetId::TwilightEchoDefault),
        HomeVariant::LocalHome
    );
    assert_eq!(
        resolve_home_variant(HomePageMode::Local, 1, BuiltInThemePresetId::AuroraReference),
        HomeVariant::ArchiveHome
    );
    assert_eq!(
        resolve_home_variant(HomePageMode::Local, 1, BuiltInThemePresetId::ObsidianGlass),
        HomeVariant::NightHarborHome
    );
    assert_eq!(
        resolve_home_variant(HomePageMode::Local, 1, BuiltInThemePresetId::PaperLight),
        HomeVariant::SoundFieldHome
    );

    let card = NcmToplistCard {
        id: "19723756".into(),
        name: "飙升榜".into(),
        cover_url: Some("https://example.invalid/soar.jpg".into()),
        cover_origin: Some("https://example.invalid/soar.jpg".into()),
        update_frequency: "每天更新".into(),
        track_count: 100,
        tracks_preview: vec![("Track A".into(), "Artist A".into())],
    };
    let json = serde_json::to_string(&card).unwrap();
    let roundtrip: NcmToplistCard = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtrip, card);
}
