//! Private provider contexts for album browsing. These are read permissions for
//! already-cached facts, not permission to fetch artwork or discover new sources.
use super::*;
use std::collections::BTreeMap;
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}
fn enabled(name: &str) -> bool {
    env(name).is_none_or(|s| s == "1")
}
fn rights(key: &str, locale: crate::i18n::AppLocale) -> CoreResult<BTreeMap<String, Value>> {
    let Some(raw) = env(key).filter(|v| !v.trim().is_empty()) else {
        return Ok(Default::default());
    };
    let values: BTreeMap<String, Value> = serde_json::from_str(&raw).map_err(|_| {
        CoreError::invalid_arg(match locale {
            crate::i18n::AppLocale::ZhCn => format!("{key} 的资料授权格式无效"),
            crate::i18n::AppLocale::EnUs => format!("Invalid metadata authorization format for {key}"),
        })
    })?;
    for (id, v) in &values {
        if id.is_empty()
            || !v.is_object()
            || !["display", "cache", "crossSource", "export"]
                .iter()
                .all(|k| v[*k].is_boolean())
            || v.as_object().unwrap().keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "display" | "cache" | "crossSource" | "export" | "expiresAt"
                )
            })
            || v.get("expiresAt")
                .is_some_and(|t| !t.as_i64().is_some_and(|n| n > 0))
        {
            return Err(CoreError::invalid_arg(match locale {
                crate::i18n::AppLocale::ZhCn => format!("{key} 的资料授权无效"),
                crate::i18n::AppLocale::EnUs => {
                    format!("Invalid metadata authorization for {key}")
                }
            }));
        }
    }
    Ok(values)
}
fn ncm_rights(usage: &mut BTreeMap<String, Value>) {
    let old = usage.get("ncm");
    let mut v = json!({"display":old.is_none_or(|v|v["display"]==true),"cache":old.is_none_or(|v|v["cache"]==true),"crossSource":old.is_none_or(|v|v["crossSource"]==true),"export":false});
    if let Some(exp) = old.and_then(|v| v.get("expiresAt")) {
        v["expiresAt"] = exp.clone()
    }
    usage.insert("ncm".into(), v);
}
fn approved(v: Option<&Value>, now: i64) -> bool {
    v.is_some_and(|v| {
        v["display"] == true
            && v["cache"] == true
            && v["expiresAt"].as_i64().is_none_or(|e| e > now)
    })
}
fn key_ok(key: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
impl TwilightRuntime {
    pub async fn sync_album_provider_contexts(&self) -> CoreResult<()> {
        let result = self.effective_album_contexts().await;
        // A malformed/withdrawn grant cannot leave the previous account's receipt usable.
        match result {
            Ok(ctx) => {
                self.app.album_browser().set_provider_contexts(ctx);
                Ok(())
            }
            Err(e) => {
                self.app
                    .album_browser()
                    .set_provider_contexts(BTreeMap::new());
                Err(e)
            }
        }
    }
    pub(super) async fn effective_album_contexts(&self) -> CoreResult<BTreeMap<String, String>> {
        let mut ctx = BTreeMap::new();
        let now = now_epoch_ms();
        let locale = self.app.resolved_locale();
        let public_art = rights("TWILIGHT_METADATA_PUBLIC_ARTWORK_USAGE", locale)?;
        let contact = env("TWILIGHT_METADATA_CONTACT")
            .unwrap_or_else(|| "https://github.com/Px-asen/Twilight_Echo".into());
        if enabled("TWILIGHT_METADATA_ENABLED") && !contact.trim().is_empty() {
            // The same receipt the public artwork adapter stamps on the Commons/CAA pictures it
            // stores, so artist photos found by MusicBrainz ID can be read back.
            let caa = match env("TWILIGHT_METADATA_CAA_USAGE").filter(|s| !s.is_empty()) {
                Some(raw) => serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null),
                None => Value::Null,
            };
            ctx.insert(
                "public-artwork".into(),
                json!([
                    "public-artwork-v2-commons-pd",
                    true,
                    enabled("TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED"),
                    contact,
                    enabled("TWILIGHT_METADATA_COMMONS_IMAGES"),
                    caa
                ])
                .to_string(),
            );
            ctx.insert(
                twilight_db::music_identity::apple_artist::PROVIDER.into(),
                twilight_db::music_identity::apple_artist::CONTEXT.into(),
            );
            // Withdrawn when the user turns fanart.tv off: its stored pictures stop showing.
            if self.fanart_allowed() {
                ctx.insert(
                    twilight_db::music_identity::fanart_artist::PROVIDER.into(),
                    twilight_db::music_identity::fanart_artist::CONTEXT.into(),
                );
            }
            for (p, flag) in [
                ("vocadb", "TWILIGHT_METADATA_VOCADB"),
                ("theaudiodb", "TWILIGHT_METADATA_THEAUDIODB"),
                ("discogs", "TWILIGHT_METADATA_DISCOGS"),
            ] {
                if env(flag).as_deref() == Some("0") {
                    continue;
                }
                let has_auth = match p {
                    "theaudiodb" => {
                        let key = env("TWILIGHT_METADATA_THEAUDIODB_KEY").unwrap_or_else(|| {
                            if env("NODE_ENV").as_deref() == Some("development") {
                                "123".into()
                            } else {
                                String::new()
                            }
                        });
                        if !key_ok(&key, 1, 128) {
                            continue;
                        }
                        true
                    }
                    "discogs" => {
                        let key = env("TWILIGHT_METADATA_DISCOGS_TOKEN").unwrap_or_default();
                        if !key.is_empty() && !key_ok(&key, 8, 256) {
                            continue;
                        }
                        !key.is_empty()
                    }
                    _ => true,
                };
                ctx.insert(
                    p.into(),
                    json!([
                        "public-music-v1-exact-candidates",
                        true,
                        true,
                        contact,
                        enabled("TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED"),
                        has_auth,
                        public_art.get(p)
                    ])
                    .to_string(),
                );
            }
        }
        let locale = self.app.resolved_locale();
        let mut text = rights("TWILIGHT_METADATA_PLATFORM_USAGE", locale)?;
        let mut art = rights("TWILIGHT_METADATA_PLATFORM_ARTWORK_USAGE", locale)?;
        if env("TWILIGHT_METADATA_NCM_LOCAL_FALLBACK").map_or(
            self.app
                .settings()
                .snapshot()
                .music_identification
                .ncm_local_fallback
                != Some(false),
            |s| s == "1",
        ) {
            ncm_rights(&mut text);
            ncm_rights(&mut art)
        }
        let owners = self.list_plugins().await;
        for p in self.list_providers().await {
            let Some(owner) = owners
                .iter()
                .find(|o| o.enabled && o.manifest.id == p.plugin_id)
            else {
                continue;
            };
            if p.health.as_ref().is_some_and(|h| h["available"] == false)
                || !p
                    .supported_methods
                    .iter()
                    .any(|m| matches!(m.as_str(), "fetchAlbumMetadata" | "fetchArtistMetadata"))
            {
                continue;
            }
            let ncm = p.id == "ncm";
            let usage = text.get(&p.id);
            let image = art.get(&p.id);
            if !approved(usage, now)
                && !(approved(image, now) && image.is_some_and(|v| v["crossSource"] == true))
            {
                continue;
            }
            let config = if ncm {
                "public-ncm-metadata-v3".into()
            } else {
                json!([
                    owner.manifest.id,
                    owner.manifest.version,
                    self.plugin_manager
                        .settings_repository()
                        .metadata_storage_epoch(&p.plugin_id)?
                ])
                .to_string()
            };
            let methods = if ncm {
                let has = |v: &str| p.supported_methods.iter().any(|s| s == v);
                let mut v = Vec::new();
                if has("fetchArtistMetadata") {
                    v.push("fetchArtistMetadata")
                } else if has("fetchArtistIntro") {
                    v.push("fetchArtistIntro")
                }
                if has("fetchAlbumMetadata") {
                    v.push("fetchAlbumMetadata")
                }
                json!(v)
            } else {
                json!(p.supported_methods)
            };
            let mut value = vec![json!(config), json!(true), methods, json!(usage)];
            if ncm || image.is_some() {
                value.extend([json!(image), json!(ncm.then_some("ncm-exact-link-v1"))])
            }
            ctx.insert(p.id, serde_json::to_string(&value)?);
        }
        Ok(ctx)
    }
}
