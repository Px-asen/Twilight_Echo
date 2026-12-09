//! Album content contracts from the pinned Rhine bundle (kh, d_, Au, H1, Bh).
use super::Album;
use chrono::{DateTime, Local, Utc};
use serde_json::Value;
use twilight_core::twilight_db::rhine_library::Producer;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug)]
pub(super) struct Reference {
    pub name: String,
    pub url: String,
    pub metadata: String,
    pub license: String,
}
#[derive(Clone, Debug)]
pub(super) struct CreditTrack {
    pub key: String,
    pub title: String,
    pub roles: Vec<String>,
    pub entries: Vec<Producer>,
}
#[derive(Clone, Debug)]
pub(super) struct CreditGroup {
    pub key: String,
    pub person: Producer,
    pub entries: Vec<Producer>,
    pub roles: Vec<String>,
    pub unscoped: Vec<String>,
    pub tracks: Vec<CreditTrack>,
}
fn append(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|v| v == value) {
        values.push(value.into());
    }
}
fn folded(value: &str) -> String {
    value.nfkc().collect::<String>().to_lowercase()
}
pub(super) fn has_artist_peer(album: &Album, albums: &[Album]) -> bool {
    let key = |value: &str| {
        folded(value)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let artist = key(&album.artist);
    albums
        .iter()
        .any(|other| other.id != album.id && key(&other.artist) == artist)
}
pub(super) fn groups(album: &Album) -> Vec<CreditGroup> {
    let mut groups = Vec::<CreditGroup>::new();
    for entry in &album.producers {
        let key = serde_json::json!([folded(entry.name.trim()), entry.source]).to_string();
        let index = groups.iter().position(|g| g.key == key).unwrap_or_else(|| {
            groups.push(CreditGroup {
                key: key.clone(),
                person: entry.clone(),
                entries: vec![],
                roles: vec![],
                unscoped: vec![],
                tracks: vec![],
            });
            groups.len() - 1
        });
        let group = &mut groups[index];
        group.entries.push(entry.clone());
        append(&mut group.roles, &entry.role);
        let exact = entry
            .track_id
            .as_ref()
            .and_then(|id| album.tracks.iter().find(|t| &t.id == id));
        let by_title = entry
            .track_title
            .as_ref()
            .map(|title| {
                album
                    .tracks
                    .iter()
                    .filter(|t| &t.title == title)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let track = exact.or_else(|| (by_title.len() == 1).then(|| by_title[0]));
        let title = exact
            .map(|t| t.title.as_str())
            .or(entry.track_title.as_deref())
            .filter(|s| !s.is_empty());
        if let Some(title) = title {
            let key = track
                .map(|t| t.id.clone())
                .unwrap_or_else(|| format!("title:{title}"));
            let i = group
                .tracks
                .iter()
                .position(|t| t.key == key)
                .unwrap_or_else(|| {
                    group.tracks.push(CreditTrack {
                        key,
                        title: title.into(),
                        roles: vec![],
                        entries: vec![],
                    });
                    group.tracks.len() - 1
                });
            append(&mut group.tracks[i].roles, &entry.role);
            group.tracks[i].entries.push(entry.clone());
        } else {
            append(&mut group.unscoped, &entry.role);
        }
    }
    groups
}
pub(super) fn overview(groups: &[CreditGroup]) -> String {
    let people = groups
        .iter()
        .map(|g| folded(&g.person.name))
        .collect::<std::collections::HashSet<_>>()
        .len();
    let tracks = groups
        .iter()
        .flat_map(|g| g.tracks.iter().map(|t| &t.key))
        .collect::<std::collections::HashSet<_>>()
        .len();
    format!(
        "{people} 位参与人员{}",
        if tracks > 0 {
            format!(" · 涉及 {tracks} 首曲目")
        } else {
            String::new()
        }
    )
}
pub(super) fn external_ai(album: &Album) -> bool {
    album
        .description_source
        .as_ref()
        .is_some_and(|v| v["method"] == "external-ai")
}
pub(super) fn has_description(album: &Album) -> bool {
    album.description.as_ref().is_some_and(|v| !v.is_empty())
}
pub(super) fn references(album: &Album) -> Vec<Reference> {
    let Some(source) = &album.description_source else {
        return vec![];
    };
    let refs = source["references"]
        .as_array()
        .filter(|a| !a.is_empty())
        .map(|a| a.iter().collect::<Vec<_>>())
        .unwrap_or_else(|| vec![source]);
    refs.into_iter()
        .filter_map(|v| {
            let u = url::Url::parse(text(v, "url")).ok()?;
            if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
                return None;
            }
            let kind = match text(v, "kind") {
                "official" => "官方资料",
                "editorial" => "编辑 / 乐评",
                "reference" => "参考资料",
                _ => "",
            };
            Some(Reference {
                name: text(v, "name").into(),
                url: u.to_string(),
                metadata: [kind, text(v, "author"), text(v, "publishedAt")]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
                license: text(v, "license").into(),
            })
        })
        .collect()
}
pub(super) fn credit_source(entry: &Producer, album: &Album) -> (String, Option<String>) {
    let label = match entry.source.as_str() {
        "QQ Music" => "QQ 音乐",
        "local" => "本地标签",
        "manual" => "手动补充",
        other => other,
    }
    .to_owned();
    let url = entry
        .url
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            (entry.source == "MusicBrainz")
                .then(|| album.online.as_ref().and_then(|v| v["sourceUrl"].as_str()))
                .flatten()
        })
        .and_then(|s| url::Url::parse(s).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https"))
        .map(|u| u.to_string());
    (label, url)
}
pub(super) fn group_source(group: &CreditGroup) -> Producer {
    let mut urls = vec![];
    for entry in &group.entries {
        if let Some(url) = entry.url.as_deref().filter(|s| !s.is_empty()) {
            append(&mut urls, url);
        }
    }
    let mut person = group.person.clone();
    person.url = (urls.len() == 1).then(|| urls[0].clone());
    person
}
pub(super) fn track_sources(track: &CreditTrack) -> Vec<Producer> {
    let mut values = Vec::<(String, Producer)>::new();
    for e in &track.entries {
        let key = e
            .url
            .as_ref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&e.source)
            .clone();
        if let Some(v) = values.iter_mut().find(|v| v.0 == key) {
            v.1 = e.clone();
        } else {
            values.push((key, e.clone()));
        }
    }
    values.into_iter().map(|v| v.1).collect()
}
pub(super) fn retry_at(album: &Album) -> Option<DateTime<chrono::FixedOffset>> {
    album
        .credits_lookup
        .as_ref()
        .and_then(|v| v["retryAt"].as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
}
pub(super) fn cooldown(album: &Album) -> bool {
    retry_at(album).is_some_and(|at| at > Utc::now())
}
pub(super) fn introduction_feedback(album: &Album, busy: bool) -> String {
    if busy {
        return "正在查询专辑介绍，已有资料仍可阅读。".into();
    }
    let has = has_description(album);
    if has && external_ai(album) {
        return "导入的介绍已保存在本机，可离线阅读；百科查询不会覆盖。".into();
    }
    let intro = album.introduction.as_ref().unwrap_or(&Value::Null);
    match text(intro, "status") {
        "error" => format!(
            "介绍查询失败：{}{}",
            error(intro),
            if has {
                " 已有介绍仍然保留。"
            } else {
                ""
            }
        ),
        "uncertain" => format!(
            "找到可能的同名专辑，尚无法可靠确认，暂未采用介绍。{}",
            if has { " 已保留原有介绍。" } else { "" }
        ),
        "not-found" => if has {
            "本次未找到可靠更新，已保留原有介绍。"
        } else {
            "未找到可核实的专辑介绍，可以稍后重试。"
        }
        .into(),
        _ => if has {
            "介绍已保存在本机，可离线阅读。"
        } else {
            "尚未查询专辑介绍。"
        }
        .into(),
    }
}
pub(super) fn credits_feedback(
    album: &Album,
    connected: bool,
    busy: bool,
    submission: Option<&str>,
) -> String {
    if !connected {
        return "本地音乐服务尚未连接，已有制作信息仍可阅读。".into();
    }
    if let Some(e) = submission {
        return format!("无法开始查询：{e}。已有制作信息仍然保留。");
    }
    if busy {
        return "正在查询制作信息，已有资料仍可阅读，完成后自动更新。".into();
    }
    let lookup = album.credits_lookup.as_ref().unwrap_or(&Value::Null);
    let kept = if album.producers.is_empty() {
        ""
    } else {
        " 已有制作信息仍然保留。"
    };
    let retry = retry_at(album)
        .filter(|at| *at > Utc::now())
        .map(|at| {
            let local = at.with_timezone(&Local);
            format!(" 可在 {} 后重新查询。", local.format("%Y/%-m/%-d %H:%M:%S"))
        })
        .unwrap_or_default();
    let matched = lookup["matchedTracks"].as_u64().unwrap_or(0);
    let total = lookup["totalTracks"].as_u64().unwrap_or(0);
    match text(lookup, "status") {
        "partial" => format!(
            "已取得 {matched} / {} 首曲目的参与人员，尚未覆盖整张专辑。{}{retry}",
            if total > 0 {
                total
            } else {
                album.tracks.len() as u64
            },
            if text(lookup, "error").is_empty() {
                String::new()
            } else {
                format!(" {}", text(lookup, "error"))
            }
        ),
        "matched" => format!(
            "制作信息已保存在本机，可离线阅读。{}{retry}",
            if total > 0 {
                format!(" 已核对 {matched} / {total} 首曲目。")
            } else {
                String::new()
            }
        ),
        "uncertain" => format!("尚无法可靠确认对应曲目，未采用存疑的参与人员。{kept}{retry}"),
        "not-found" => format!("本次未找到可核实的制作信息。{kept}{retry}"),
        "error" => format!("制作信息查询失败：{}{kept}{retry}", error(lookup)),
        _ => "在线制作信息尚未查询。按曲目核对参与人员，本地标签和已有资料会保留。".into(),
    }
}
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}
fn error(v: &Value) -> &str {
    let e = text(v, "error");
    if e.is_empty() {
        "资料来源暂时无法访问，请稍后重试。"
    } else {
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn detail_navigation_requires_another_album_by_the_normalized_artist() {
        let a: Album =
            serde_json::from_value(json!({"id":"a","artist":" ＳＹＮＴＨＥＴＩＣ   Ensemble "}))
                .unwrap();
        let b: Album =
            serde_json::from_value(json!({"id":"b","artist":"synthetic\tENSEMBLE"})).unwrap();
        let c: Album = serde_json::from_value(json!({"id":"c","artist":"Other"})).unwrap();
        assert!(!has_artist_peer(&a, &[a.clone(), c.clone()]));
        assert!(has_artist_peer(&a, &[a.clone(), b, c]));
    }
    #[test]
    fn compatibility_names_group_by_source_and_ambiguous_titles_stay_unresolved() {
        let album:Album=serde_json::from_value(json!({"tracks":[{"id":"1","title":"Twin"},{"id":"2","title":"Twin"},{"id":"3","title":"Only"}],"producers":[{"name":"Ａｌｅｘ","source":"local","role":"作曲","trackId":"1"},{"name":" alex ","source":"local","role":"编曲","trackTitle":"Twin"},{"name":"Alex","source":"local","role":"编曲","trackTitle":"Only"},{"name":"Alex","source":"manual","role":"监制"}]})).unwrap();
        let g = groups(&album);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].person.name, "Ａｌｅｘ");
        assert_eq!(g[0].roles, vec!["作曲", "编曲"]);
        assert_eq!(
            g[0].tracks
                .iter()
                .map(|t| t.key.as_str())
                .collect::<Vec<_>>(),
            vec!["1", "title:Twin", "3"]
        );
        assert_eq!(overview(&g), "1 位参与人员 · 涉及 3 首曲目");
    }
    #[test]
    fn references_require_https_without_credentials_but_credits_allow_http() {
        let a:Album=serde_json::from_value(json!({"descriptionSource":{"references":[{"name":"ok","url":"https://example.org","kind":"official","author":"A"},{"name":"http","url":"http://example.org"},{"name":"credentials","url":"https://u:p@example.org"},{"name":"script","url":"javascript:alert(1)"}]}})).unwrap();
        let refs = references(&a);
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].metadata, "官方资料 · A");
        assert_eq!(
            credit_source(
                &Producer {
                    source: "QQ Music".into(),
                    url: Some("http://example.org".into()),
                    ..Default::default()
                },
                &a
            ),
            ("QQ 音乐".into(), Some("http://example.org/".into()))
        );
    }
    #[test]
    fn feedback_retains_imported_text_and_partial_coverage() {
        let a:Album=serde_json::from_value(json!({"description":"Saved","descriptionSource":{"method":"external-ai"},"introduction":{"status":"error"},"creditsLookup":{"status":"partial","matchedTracks":1,"totalTracks":3,"error":"Still checking"}})).unwrap();
        assert_eq!(
            introduction_feedback(&a, false),
            "导入的介绍已保存在本机，可离线阅读；百科查询不会覆盖。"
        );
        assert_eq!(
            credits_feedback(&a, true, false, None),
            "已取得 1 / 3 首曲目的参与人员，尚未覆盖整张专辑。 Still checking"
        );
    }
}
