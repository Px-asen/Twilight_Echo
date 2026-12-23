//! A library folder may be a whole drive. `E:` without its slash names that drive's current
//! directory, so every later scan has to open `E:/` to find the files it indexed before.
#![cfg(windows)]
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};
use twilight_core::{AppCore, AppCorePaths, ScanMode};
use twilight_db::library::{
    PhysicalFileInput, TrackInput, commit_scanned_library_replacing, remove_tracks,
};

/// Maps a folder to a spare drive letter for the duration of the test.
struct Drive {
    name: String,
    cwd: PathBuf,
}
impl Drive {
    fn map(folder: &Path) -> Self {
        let name = ('G'..='Z')
            .rev()
            .map(|c| format!("{c}:"))
            .find(|name| {
                fs::metadata(format!("{name}\\")).is_err()
                    && Command::new("subst")
                        .arg(name)
                        .arg(folder)
                        .status()
                        .is_ok_and(|s| s.success())
            })
            .expect("a spare drive letter");
        Self {
            name,
            cwd: std::env::current_dir().unwrap(),
        }
    }
}
impl Drop for Drive {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.cwd);
        let _ = Command::new("subst").args([&self.name, "/D"]).status();
    }
}

fn finish(core: &AppCore) {
    let end = Instant::now() + Duration::from_secs(20);
    while core.scan_service().snapshot().state.is_active() {
        assert!(Instant::now() < end, "scan did not finish");
        thread::sleep(Duration::from_millis(8));
    }
}

fn wav(path: &Path) {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(68u32.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(32u32.to_le_bytes());
    bytes.extend([0; 32]);
    fs::write(path, bytes).unwrap()
}

fn tracks(core: &AppCore) -> Vec<(String, String)> {
    core.db()
        .read(|c| {
            Ok(
                c.prepare("SELECT id, portable_path FROM tracks ORDER BY portable_path")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?,
            )
        })
        .unwrap()
}

#[test]
fn rescanning_a_whole_drive_keeps_the_tracks_it_imported() {
    let temp = tempfile::tempdir().unwrap();
    let disk = temp.path().join("disk");
    fs::create_dir_all(disk.join("Music")).unwrap();
    fs::create_dir_all(disk.join("Elsewhere")).unwrap();
    wav(&disk.join("Music").join("First.wav"));
    wav(&disk.join("Second.wav"));
    let drive = Drive::map(&disk);
    let letter = drive.name.to_ascii_lowercase();
    let profile = temp.path().join("profile");
    let open = || AppCore::bootstrap(AppCorePaths::isolated(&profile), None, false).unwrap();

    let core = open();
    core.update_settings(|s| s.watch_library = false).unwrap();
    core.scan_service()
        .import_roots(vec![PathBuf::from(format!("{}\\", drive.name))])
        .unwrap();
    finish(&core);
    let imported = tracks(&core);
    assert_eq!(
        imported.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(),
        [
            format!("{letter}/Music/First.wav"),
            format!("{letter}/Second.wav")
        ]
    );
    drop(core);

    // The drive's current directory must not decide what a saved folder means.
    std::env::set_current_dir(format!("{}\\Elsewhere", drive.name)).unwrap();
    let core = open();
    core.scan_service().scan_configured(ScanMode::Full).unwrap();
    finish(&core);
    assert_eq!(tracks(&core), imported);
    assert_eq!(
        core.settings().snapshot().library_folders,
        [format!("{letter}/")]
    );

    // The 1.0.0 rescan replaced those rows with `e:Music/First.wav`. The next scan undoes that.
    let stale: Vec<_> = ["Music/First.wav", "Second.wav"]
        .iter()
        .map(|name| format!("{letter}{name}"))
        .collect();
    let files: Vec<_> = stale
        .iter()
        .map(|path| PhysicalFileInput {
            file_key: format!("stale:{path}"),
            abs_path: path.clone(),
            size: 76,
            mtime_ms: 1,
            ..Default::default()
        })
        .collect();
    let rows: Vec<_> = stale
        .iter()
        .map(|path| TrackInput {
            id: format!("local:stale:{path}"),
            file_key: format!("stale:{path}"),
            file_path: path.clone(),
            source: "local".into(),
            title: path.clone(),
            ..Default::default()
        })
        .collect();
    commit_scanned_library_replacing(core.db(), &files, &[], &rows, &[]).unwrap();
    let good: Vec<_> = imported.iter().map(|t| t.0.clone()).collect();
    assert_eq!(remove_tracks(core.db(), &good).unwrap(), 2);
    assert_eq!(
        tracks(&core).into_iter().map(|t| t.1).collect::<Vec<_>>(),
        stale
    );
    core.scan_service()
        .scan_configured(ScanMode::Incremental)
        .unwrap();
    finish(&core);
    assert_eq!(tracks(&core), imported);
}
