//! Post-process only an owned staging file; never overwrite a user's audio or lyrics.
use super::{ProviderDownloadQuality, ProviderDownloadTrackInfo, infer_quality_from_metadata};
use crate::CoreResult;
use serde_json::Value;
use std::{fs, path::Path};
use tempfile::TempPath;
use tokio::io::AsyncWriteExt;
use twilight_media::{
    tag_writer::{TagCoverUpdate, TagFieldUpdate, TagWriteInput, write_download_tags_direct},
    tags::read_audio_metadata,
};

pub(super) struct Sidecar {
    suffix: &'static str,
    text: String,
}

pub(super) fn lyric_files(raw: &Value) -> Vec<Sidecar> {
    [
        ("lyrics", "lrc"),
        ("translatedLyrics", "translated.lrc"),
        ("wordLyrics", "word.lrc"),
    ]
    .into_iter()
    .filter_map(|(key, suffix)| {
        let text = raw.get(key)?.as_str()?;
        if text.len() > 1024 * 1024 || text.trim().is_empty() {
            return None;
        }
        let suffix = if key == "wordLyrics" {
            let lower = text.to_ascii_lowercase();
            if lower.match_indices("<tt").any(|(pos, _)| {
                lower
                    .as_bytes()
                    .get(pos + 3)
                    .is_some_and(|b| *b == b'>' || b.is_ascii_whitespace())
            }) {
                "ttml"
            } else if text.lines().any(|l| {
                l.strip_prefix('[')
                    .and_then(|s| s.split_once(','))
                    .is_some_and(|(a, b)| {
                        !a.is_empty()
                            && a.bytes().all(|x| x.is_ascii_digit())
                            && b.split_once(']').is_some_and(|(v, _)| {
                                !v.is_empty() && v.bytes().all(|x| x.is_ascii_digit())
                            })
                    })
            }) {
                "yrc"
            } else {
                suffix
            }
        } else {
            suffix
        };
        Some(Sidecar {
            suffix,
            text: text.to_owned(),
        })
    })
    .collect()
}
pub(super) fn embedded_lyrics(rows: &[Sidecar]) -> Option<&str> {
    ["word.lrc", "lrc"].iter().find_map(|s| {
        rows.iter()
            .find(|r| r.suffix == *s)
            .map(|r| r.text.as_str())
    })
}
pub(super) fn prepare(
    raw: TempPath,
    target: &Path,
    track: &ProviderDownloadTrackInfo,
    embed: bool,
    cover: Option<(Vec<u8>, String)>,
    text: Option<&str>,
    locale: crate::i18n::AppLocale,
) -> CoreResult<(TempPath, Option<ProviderDownloadQuality>, Vec<String>)> {
    let mut warnings = Vec::new();
    let metadata = read_audio_metadata(&raw, embed);
    let quality = metadata.as_ref().ok().and_then(infer_quality_from_metadata);
    if metadata.is_err() {
        warnings.push(
            crate::i18n::pick(
                locale,
                "无法核验文件音质，显示音源报告值",
                "Could not verify file audio quality; showing provider-reported value",
            )
            .into(),
        )
    }
    if !embed {
        return Ok((raw, quality, warnings));
    }
    let had_cover = metadata
        .as_ref()
        .ok()
        .and_then(|m| m.cover.as_ref())
        .is_some();
    let tagged: CoreResult<(TempPath, bool)> = (|| {
        let suffix = format!(
            ".tags.{}",
            target.extension().and_then(|s| s.to_str()).unwrap_or("m4a")
        );
        let tagged = tempfile::Builder::new()
            .prefix(".twilight-")
            .suffix(&suffix)
            .tempfile_in(target.parent().expect("download root"))?
            .into_temp_path();
        fs::copy(&raw, &tagged)?;
        let input = TagWriteInput {
            title: TagFieldUpdate::Set(track.title.clone()),
            artists: TagFieldUpdate::Set(vec![track.artist.clone()]),
            album: track
                .album
                .clone()
                .map(TagFieldUpdate::Set)
                .unwrap_or_default(),
            cover: if had_cover {
                TagCoverUpdate::Keep
            } else {
                cover
                    .map(|(data, mime)| TagCoverUpdate::Replace {
                        data,
                        mime_type: Some(mime),
                    })
                    .unwrap_or_default()
            },
            ..Default::default()
        };
        let has_cover = write_download_tags_direct(&tagged, &input, text, had_cover)?;
        fs::OpenOptions::new()
            .write(true)
            .open(&tagged)?
            .sync_all()?;
        Ok((tagged, has_cover))
    })();
    match tagged {
        Ok((p, has_cover)) => {
            if !has_cover {
                warnings.push(
                    crate::i18n::pick(locale, "没有可内嵌的封面", "No cover art available to embed")
                        .into(),
                )
            };
            Ok((p, quality, warnings))
        }
        Err(_) => {
            warnings.push(
                crate::i18n::pick(
                    locale,
                    "此文件未能补写标签，已保留原始音频",
                    "Failed to write tags to this file; original audio preserved",
                )
                .into(),
            );
            Ok((raw, quality, warnings))
        }
    }
}
pub(super) async fn save_sidecars(
    audio: &Path,
    rows: &[Sidecar],
    locale: crate::i18n::AppLocale,
) -> Option<String> {
    for row in rows {
        let path = audio.with_extension(row.suffix);
        let write = async {
            let mut f = tokio::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)
                .await?;
            if let Err(err) = async {
                f.write_all(row.text.as_bytes()).await?;
                f.flush().await
            }
            .await
            {
                drop(f);
                let _ = tokio::fs::remove_file(&path).await;
                return Err(err);
            }
            Ok::<_, std::io::Error>(())
        }
        .await;
        if write.is_err() {
            return Some(
                crate::i18n::pick(
                    locale,
                    "部分歌词未保存（同名文件已存在或目录不可写），已有文件已保留",
                    "Some lyrics were not saved (file already exists or folder is read-only); existing files were kept",
                )
                .into(),
            );
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    const FLAC: &[u8] = &[
        102, 76, 97, 67, 128, 0, 0, 34, 16, 0, 16, 0, 0, 0, 0, 0, 0, 0, 11, 184, 1, 112, 0, 0, 16,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 248, 202, 12, 0, 124, 0, 0, 0, 16,
        39, 87,
    ];
    fn picture(color: [u8; 4]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba(color))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }
    fn staged(root: &Path, bytes: &[u8]) -> TempPath {
        let mut f = tempfile::NamedTempFile::new_in(root).unwrap();
        f.write_all(bytes).unwrap();
        f.into_temp_path()
    }
    #[test]
    fn fills_empty_art_preserves_existing_picture_and_never_damages_bad_audio() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("recording.flac");
        let t = ProviderDownloadTrackInfo {
            id: "test:1".into(),
            title: "海边".into(),
            artist: "夜曲".into(),
            album: Some("A".into()),
            cover: None,
        };
        let old = picture([254, 40, 0, 255]);
        let new = picture([0, 42, 200, 255]);
        let raw = staged(d.path(), FLAC);
        let (p, q, w) = prepare(
            raw,
            &target,
            &t,
            true,
            Some((old.clone(), "image/png".into())),
            Some("[00:01]原文"),
            crate::i18n::AppLocale::ZhCn,
        )
        .unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(q, Some(ProviderDownloadQuality::Lossless));
        let m = read_audio_metadata(&p, true).unwrap();
        assert_eq!(m.cover.unwrap().data, old);
        assert_eq!(m.embedded_lyrics.as_deref(), Some("[00:01]原文"));
        let (p, _, w) = prepare(
            p,
            &target,
            &t,
            true,
            Some((new, "image/png".into())),
            None,
            crate::i18n::AppLocale::ZhCn,
        )
        .unwrap();
        assert!(w.is_empty());
        assert_eq!(
            read_audio_metadata(&p, true).unwrap().cover.unwrap().data,
            old
        );
        let (p, q, w) = prepare(
            staged(d.path(), b"not an audio format"),
            &target,
            &t,
            true,
            None,
            None,
            crate::i18n::AppLocale::ZhCn,
        )
        .unwrap();
        assert_eq!(q, None);
        assert!(w.iter().any(|s| s.contains("已保留原始音频")));
        assert_eq!(fs::read(p).unwrap(), b"not an audio format");
    }
    #[test]
    fn names_word_formats_and_prefers_embeddable_timestamped_text() {
        let ttml = lyric_files(
            &serde_json::json!({"lyrics":"[00:01]a","translatedLyrics":"b","wordLyrics":"<tt xmlns='urn:ttml'></tt>"}),
        );
        assert_eq!(
            ttml.iter().map(|v| v.suffix).collect::<Vec<_>>(),
            ["lrc", "translated.lrc", "ttml"]
        );
        assert_eq!(embedded_lyrics(&ttml), Some("[00:01]a"));
        let rows = lyric_files(
            &serde_json::json!({"lyrics":"x".repeat(1024*1024+1),"wordLyrics":"[00:01]<00:01>a"}),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(embedded_lyrics(&rows), Some("[00:01]<00:01>a"));
    }
}
