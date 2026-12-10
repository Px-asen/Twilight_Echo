//! End-to-end check through the same Windows media broker that taskbar widgets query.
use std::time::{Duration, Instant};

use twilight_win32::{
    app_identity::set_current_process_aumid,
    smtc::{SmtcUpdate, WindowsSmtcService},
};
use windows::{
    Graphics::Imaging::BitmapDecoder,
    Media::Control::GlobalSystemMediaTransportControlsSessionManager as SessionManager,
};

fn wait_for_artwork(manager: &SessionManager, aumid: &str, title: &str, expect_image: bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        for session in manager.GetSessions().unwrap() {
            if session.SourceAppUserModelId().unwrap() != aumid {
                continue;
            }
            let properties = session
                .TryGetMediaPropertiesAsync()
                .unwrap()
                .join()
                .unwrap();
            if properties.Title().unwrap() != title {
                continue;
            }
            match properties.Thumbnail() {
                Ok(reference) if expect_image => {
                    let stream = reference
                        .OpenReadAsync()
                        .unwrap()
                        .join()
                        .expect("GSMTC image stream");
                    let decoder = BitmapDecoder::CreateAsync(&stream).unwrap().join().unwrap();
                    let pixels = decoder.GetPixelDataAsync().unwrap().join().unwrap();
                    assert!(!pixels.DetachPixelData().unwrap().is_empty());
                    return;
                }
                // windows-rs maps a successful nullable WinRT result to an empty Error.
                Err(e) if e.code().is_ok() && !expect_image => return,
                Err(e) if e.code().is_err() => panic!("reading GSMTC thumbnail: {e}"),
                _ => {}
            }
        }
        assert!(
            Instant::now() < deadline,
            "timed out observing {title} (image: {expect_image})"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "requires an interactive Windows session with the media broker"]
fn windows_media_session_publishes_late_cached_artwork_and_clears_it() {
    let aumid = format!("com.TwilightEcho.ArtworkTest.{}", std::process::id());
    set_current_process_aumid(&aumid).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("封面 #1%.png");
    std::fs::write(&path, include_bytes!("../../../resources/icon.png")).unwrap();

    let manager = SessionManager::RequestAsync().unwrap().join().unwrap();
    let publisher = WindowsSmtcService::new(&aumid);
    publisher.start(None).unwrap();
    let mut update = SmtcUpdate {
        has_track: true,
        is_playing: true,
        title: "Pending artwork".into(),
        artist: "Fixture".into(),
        ..Default::default()
    };
    assert!(publisher.update(update.clone()));
    wait_for_artwork(&manager, &aumid, &update.title, false);

    // The broker may finish fetching the image after the title was already published.
    update.cover_uri = url::Url::from_file_path(&path).unwrap().to_string();
    assert!(publisher.update(update.clone()));
    wait_for_artwork(&manager, &aumid, &update.title, true);

    update.title = "Next track without artwork".into();
    update.cover_uri.clear();
    assert!(publisher.update(update.clone()));
    wait_for_artwork(&manager, &aumid, &update.title, false);
}
