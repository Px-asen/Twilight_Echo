use super::*;
use twilight_win32::window_ops::{AssociatedFileEntry, AssociatedFileKind};

fn silent_wav(path: &std::path::Path) {
    let data = 224 * 8000 * 2u32;
    let mut b = Vec::from(&b"RIFF"[..]);
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(8000u32.to_le_bytes());
    b.extend(16000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    b.resize(44 + data as usize, 0);
    fs::write(path, b).unwrap();
}

#[test]
fn builds_queue_items_for_associated_audio_and_cue_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let flac_path = dir.path().join("demo.wav");
    silent_wav(&flac_path);

    let cue_path = dir.path().join("disc.cue");
    let cue_body = concat!(
        "TITLE \"Sample Disc\"\n",
        "PERFORMER \"Sample Artist\"\n",
        "FILE \"demo.wav\" WAVE\n",
        "  TRACK 01 AUDIO\n",
        "    TITLE \"Opening\"\n",
        "    INDEX 01 00:00:00\n",
        "  TRACK 02 AUDIO\n",
        "    TITLE \"Finale\"\n",
        "    INDEX 01 03:20:00\n",
    );
    fs::write(&cue_path, cue_body).unwrap();

    let items = build_associated_queue_items(&[
        AssociatedFileEntry {
            path: flac_path.clone(),
            kind: AssociatedFileKind::Audio,
        },
        AssociatedFileEntry {
            path: cue_path.clone(),
            kind: AssociatedFileKind::Cue,
        },
    ])
    .expect("build queue items");

    assert_eq!(items.len(), 3);
    let audio_snap: serde_json::Value =
        serde_json::from_str(items[0].snapshot_json.as_deref().unwrap()).unwrap();
    assert_eq!(audio_snap["title"], "demo");
    assert_eq!(audio_snap["filePath"], flac_path.to_string_lossy().as_ref());

    let cue1_snap: serde_json::Value =
        serde_json::from_str(items[1].snapshot_json.as_deref().unwrap()).unwrap();
    assert_eq!(cue1_snap["title"], "Opening");
    assert_eq!(cue1_snap["cueRange"]["startSeconds"], 0.0);
    assert_eq!(cue1_snap["cueRange"]["endSeconds"], 200.0);
}

#[test]
fn build_associated_queue_items_rejects_cue_with_missing_audio_and_preserves_valid_siblings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let flac_path = dir.path().join("valid.wav");
    silent_wav(&flac_path);

    let broken_cue = dir.path().join("broken.cue");
    fs::write(
        &broken_cue,
        concat!(
            "TITLE \"Broken Disc\"\n",
            "FILE \"nonexistent_audio.flac\" WAVE\n",
            "  TRACK 01 AUDIO\n",
            "    TITLE \"Ghost Track\"\n",
            "    INDEX 01 00:00:00\n",
        ),
    )
    .unwrap();

    let err = build_associated_queue_items(&[AssociatedFileEntry {
        path: broken_cue.clone(),
        kind: AssociatedFileKind::Cue,
    }])
    .expect_err("cue referencing non-existent audio must be rejected");
    assert!(err.contains("nonexistent_audio.flac"));

    let (items, errors) = build_associated_queue_items_with_errors(&[
        AssociatedFileEntry {
            path: broken_cue,
            kind: AssociatedFileKind::Cue,
        },
        AssociatedFileEntry {
            path: flac_path,
            kind: AssociatedFileKind::Audio,
        },
    ]);
    assert_eq!(errors.len(), 1);
    assert_eq!(items.len(), 1);
    assert!(items[0].track_id.ends_with("valid.wav"));
}

#[test]
fn bug4_atomic_audit_write_retries_transient_sharing_violations_and_cleans_tmp_on_failure() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dst = dir.path().join("audit.json");
    let tmp = dst.with_extension("frame.tmp");

    let mut attempts = 0usize;
    write_audit_file_atomic_with(&dst, &tmp, "{\"ok\":1}", |t, d, body| {
        attempts += 1;
        fs::write(t, body)?;
        if attempts < 3 {
            return Err(std::io::Error::from_raw_os_error(32));
        }
        fs::rename(t, d)
    })
    .expect("should recover on 3rd attempt");
    assert_eq!(attempts, 3);
    assert_eq!(fs::read_to_string(&dst).unwrap(), "{\"ok\":1}");
    assert!(!tmp.exists());

    let mut fail_attempts = 0usize;
    let err = write_audit_file_atomic_with(&dst, &tmp, "{\"ok\":2}", |t, _d, body| {
        fail_attempts += 1;
        fs::write(t, body)?;
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "locked",
        ))
    })
    .expect_err("must fail after 4 total attempts");
    assert_eq!(fail_attempts, 4);
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(
        !tmp.exists(),
        ".tmp must be removed after exhausted retries"
    );
}
