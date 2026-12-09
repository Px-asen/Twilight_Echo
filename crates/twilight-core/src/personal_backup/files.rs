use super::*;
const NAMES: [(&str, &str); 4] = [
    ("playback", "playback-session.json"),
    ("lyrics", "lyrics-management.json"),
    ("radio", "radio-stations.json"),
    ("podcasts", "podcast-subscriptions.json"),
];
fn exchange(v: &mut Value, from: &str, to: &str) {
    if let Some(o) = v.as_object_mut()
        && let Some(x) = o.remove(from)
    {
        o.insert(to.into(), x);
    }
}
fn net_portable(
    domain: &str,
    doc: &mut Value,
    when: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    let field = if domain == "radio" {
        "stations"
    } else {
        "subscriptions"
    };
    let rows = doc[field]
        .as_array_mut()
        .ok_or_else(|| {
            CoreError::invalid_arg(match locale {
                crate::i18n::AppLocale::ZhCn => format!("{domain} 当前数据无效"),
                crate::i18n::AppLocale::EnUs => format!("Invalid current data for {domain}"),
            })
        })?;
    for row in rows {
        if domain == "radio" {
            exchange(row, "url", "streamUrl");
            exchange(row, "homepageUrl", "homepage");
            exchange(row, "faviconUrl", "favicon");
            exchange(row, "addedAt", "createdAt");
        } else {
            for (a, b) in [
                ("imageUrl", "coverUrl"),
                ("link", "homepage"),
                ("etag", "feedEtag"),
                ("lastModified", "feedLastModified"),
            ] {
                exchange(row, a, b)
            }
            for e in row["episodes"]
                .as_array_mut()
                .ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "播客单集无效",
                        "Invalid podcast episode",
                    ))
                })?
            {
                exchange(e, "audioUrl", "mediaUrl");
                let exact = e["durationSeconds"]
                    .as_f64()
                    .filter(|n| e["durationSecs"].as_u64() == Some(n.round() as u64));
                exchange(e, "durationSecs", "durationSeconds");
                if let Some(exact) = exact {
                    e["durationSeconds"] = json!(exact);
                }
                if let Some(o) = e.as_object_mut() {
                    o.remove("id");
                }
                exchange(e, "progressSecs", "progressSeconds");
                exchange(e, "imageUrl", "coverUrl");
                if e["durationSeconds"].is_null() {
                    e["durationSeconds"] = 0.into();
                }
            }
        }
        if row["createdAt"].is_null() {
            row["createdAt"] = row["lastRefreshedAt"].as_str().unwrap_or(when).into();
        }
        if row["updatedAt"].is_null() {
            row["updatedAt"] = row["lastRefreshedAt"]
                .as_str()
                .or(row["lastPlayedAt"].as_str())
                .unwrap_or_else(|| row["createdAt"].as_str().unwrap_or(when))
                .into();
        }
    }
    Ok(())
}
fn net_native(domain: &str, doc: &mut Value, locale: crate::i18n::AppLocale) -> CoreResult<()> {
    let field = if domain == "radio" {
        "stations"
    } else {
        "subscriptions"
    };
    let rows = doc[field]
        .as_array_mut()
        .ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "网络资料结构无效",
                "Invalid network profile structure",
            ))
        })?;
    for row in rows {
        if domain == "radio" {
            exchange(row, "streamUrl", "url");
            exchange(row, "homepage", "homepageUrl");
            exchange(row, "favicon", "faviconUrl");
            row["addedAt"] = row["createdAt"].clone();
        } else {
            for (a, b) in [
                ("coverUrl", "imageUrl"),
                ("homepage", "link"),
                ("feedEtag", "etag"),
                ("feedLastModified", "lastModified"),
            ] {
                exchange(row, a, b)
            }
            let sub = row["id"]
                .as_str()
                .ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "播客缺少订阅标识",
                        "Podcast is missing subscription identifier",
                    ))
                })?
                .to_owned();
            for e in row["episodes"]
                .as_array_mut()
                .ok_or_else(|| {
                    CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "播客单集无效",
                        "Invalid podcast episode",
                    ))
                })?
            {
                exchange(e, "mediaUrl", "audioUrl");
                e["durationSecs"] = e["durationSeconds"].clone();
                exchange(e, "progressSeconds", "progressSecs");
                exchange(e, "coverUrl", "imageUrl");
                if e["id"].is_null() {
                    e["id"] = twilight_network::podcasts::build_podcast_track_id(
                        &sub,
                        e["guid"].as_str().unwrap_or(""),
                    )
                    .into();
                }
                if let Some(n) = e["durationSecs"].as_f64() {
                    e["durationSecs"] = json!(n.round().max(0.) as u64);
                }
            }
        }
    }
    if domain == "radio" {
        serde_json::from_value::<twilight_network::radio::RadioStationsDocument>(doc.clone())
            .map_err(CoreError::invalid_arg)?;
    } else {
        serde_json::from_value::<twilight_network::podcasts::PodcastSubscriptionsDocument>(
            doc.clone(),
        )
        .map_err(CoreError::invalid_arg)?;
    }
    Ok(())
}
pub(super) fn read(root: &Path, keys: &[String]) -> CoreResult<Map<String, Value>> {
    read_for(root, keys, crate::i18n::AppLocale::ZhCn)
}
pub(super) fn read_for(
    root: &Path,
    keys: &[String],
    locale: crate::i18n::AppLocale,
) -> CoreResult<Map<String, Value>> {
    let mut out = Map::new();
    for (k, name) in NAMES {
        if !keys.iter().any(|s| s == k) {
            continue;
        }
        let file = root.join(name);
        if !file.try_exists()? {
            continue;
        }
        let raw = super::read_json_for(&file, LIMIT, locale)?;
        let wrapped = raw["version"] == 2 && raw.get("data").is_some();
        let mut doc = if wrapped {
            raw["data"].clone()
        } else {
            raw.clone()
        };
        if k == "radio" || k == "podcasts" {
            net_portable(k, &mut doc, raw["savedAt"].as_str().unwrap_or(""), locale)?;
        }
        out.insert(k.into(), doc);
    }
    Ok(out)
}
pub(super) fn prepare(
    raw: Map<String, Value>,
    root: &Path,
    now: &str,
) -> CoreResult<Map<String, Value>> {
    prepare_for(raw, root, now, crate::i18n::AppLocale::ZhCn)
}
pub(super) fn prepare_for(
    raw: Map<String, Value>,
    root: &Path,
    now: &str,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Map<String, Value>> {
    let mut writes = Map::new();
    for (k, mut doc) in raw {
        match k.as_str() {
            "authorizedLibraryFolders" => {
                // Validate before committing SQLite. Journal only approved folders.
                settings_with_folders(root, &doc, locale)?;
            }
            "playback" if !doc.is_null() => {
                serde_json::from_value::<crate::playback::PlaybackSessionDocument>(doc.clone())
                    .map_err(CoreError::invalid_arg)?;
            }
            "lyrics" => {
                let d: twilight_media::lyrics::resolver::LyricsManagementDocument =
                    serde_json::from_value(doc.clone()).map_err(CoreError::invalid_arg)?;
                if !twilight_media::lyrics::resolver::is_valid_lyrics_management_document(&d) {
                    return Err(CoreError::invalid_arg(crate::i18n::pick(
                        locale,
                        "歌词数据无法被播放器读取",
                        "Lyrics data cannot be read by the player",
                    )));
                }
            }
            "radio" | "podcasts" => {
                net_native(&k, &mut doc, locale)?;
                let n = NAMES.iter().find(|x| x.0 == k).unwrap().1;
                let file = root.join(n);
                let rev = if file.try_exists()? {
                    super::read_json_for(&file, LIMIT, locale)?["revision"]
                        .as_u64()
                        .unwrap_or(0)
                } else {
                    0
                };
                doc = json!({"version":2,"revision":rev.checked_add(1).ok_or_else(||CoreError::invalid_arg(crate::i18n::pick(locale, "资料修订号溢出", "Profile revision overflow")))?,"savedAt":now,"data":doc});
            }
            "playback" => {}
            _ => {
                return Err(CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "未知个人数据文件",
                    "Unknown personal data file",
                )));
            }
        }
        writes.insert(k, doc);
    }
    Ok(writes)
}
fn settings_with_folders(
    root: &Path,
    delta: &Value,
    locale: crate::i18n::AppLocale,
) -> CoreResult<Value> {
    let file = root.join("settings.json");
    let mut settings = if file.try_exists()? {
        super::read_json_for(&file, 16 * 1024 * 1024, locale)?
    } else {
        json!({})
    };
    if !settings.is_object() {
        return Err(CoreError::invalid_arg(crate::i18n::pick(
            locale,
            "当前设置文件无效",
            "Current settings file is invalid",
        )));
    }
    let mut folders = match settings.get("libraryFolders") {
        None => vec![],
        Some(v) => v
            .as_array()
            .cloned()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "当前目录列表无效",
                    "Current folder list is invalid",
                ))
            })?,
    };
    for folder in delta
        .as_array()
        .ok_or_else(|| {
            CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "授权目录无效",
                "Invalid authorized folder",
            ))
        })?
    {
        if !folder.is_string() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "授权目录无效",
                "Invalid authorized folder",
            )));
        }
        if !folders.contains(folder) {
            folders.push(folder.clone())
        }
    }
    settings["libraryFolders"] = folders.into();
    Ok(settings)
}
/// Retain the original SQLite and selected JSON owners before publishing the new profile.
pub(super) fn snapshot(
    root: &Path,
    db: &TwilightDb,
    id: &str,
    options: &Options,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    Uuid::parse_str(id).map_err(CoreError::invalid_arg)?;
    let base = root.join("personal-recovery");
    fs::create_dir_all(&base)?;
    let dir = base.join(id);
    if dir.is_dir() {
        return Ok(());
    }
    let temp = tempfile::Builder::new()
        .prefix(".snapshot-")
        .tempdir_in(&base)?;
    db.backup_to(temp.path().join("library.sqlite"))?;
    let mut presence = Map::new();
    for (key, name) in NAMES.into_iter().chain([("library", "settings.json")]) {
        if !options.domains.iter().any(|d| d == key) {
            continue;
        }
        let present = root.join(name).try_exists()?;
        if present {
            fs::copy(root.join(name), temp.path().join(name))?;
        }
        presence.insert(name.into(), present.into());
    }
    super::write_json(
        &temp.path().join("manifest.json"),
        &json!({"version":1,"restoreId":id,"database":db.path().and_then(|p|p.file_name()).and_then(|s|s.to_str()),"databaseSnapshot":"library.sqlite","originalFiles":presence}),
        1024 * 1024,
        false,
        locale,
    )?;
    fs::rename(temp.path(), dir)?;
    Ok(())
}
pub(super) fn publish(
    root: &Path,
    writes: &Map<String, Value>,
    locale: crate::i18n::AppLocale,
) -> CoreResult<()> {
    for (k, name) in NAMES
        .into_iter()
        .chain([("authorizedLibraryFolders", "settings.json")])
    {
        if let Some(v) = writes.get(k) {
            let path = root.join(name);
            if k == "playback" && v.is_null() {
                if path.try_exists()? {
                    std::fs::remove_file(&path)?;
                }
                let bak = path.with_extension("json.bak");
                if bak.try_exists()? {
                    std::fs::remove_file(bak)?;
                }
                continue;
            }
            let settings;
            let v = if k == "authorizedLibraryFolders" {
                settings = settings_with_folders(root, v, locale)?;
                &settings
            } else {
                v
            };
            twilight_media::atomic_json::write_json_value_atomic(
                &path,
                v,
                twilight_media::atomic_json::JsonFileOptions {
                    label: "personal restore",
                    max_bytes: LIMIT,
                },
                |_| true,
            )?;
        }
    }
    Ok(())
}
