use super::*;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use twilight_core::{
    CollectionSearchPage, CollectionSearchRequest, SongSearchScope,
    twilight_db::{collection_search::Kind, search::normalize_search_text},
};

/// Same distinction as PlayerBar.vue: a station is live even if a finite test clip
/// has a decode length; local files, podcasts and NCM stay on demand while loading.
pub(super) fn is_radio_stream(id: &str, snapshot: Option<&Value>) -> bool {
    let source = snapshot
        .and_then(|v| v["source"].as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| id.split_once(':').map(|v| v.0))
        .unwrap_or("local");
    source == "radio" || snapshot.is_some_and(|v| v["radioStationId"].is_string())
}

pub(crate) fn live_stream(id: &str, local: bool, snapshot: Option<&Value>, engine_seconds: f64) -> bool {
    if is_radio_stream(id, snapshot) {
        return true;
    }
    let source = snapshot.and_then(|v| v["source"].as_str()).filter(|s| !s.is_empty())
        .or_else(|| id.split_once(':').map(|v| v.0)).unwrap_or("local");
    !local && !matches!(source, "local" | "ncm" | "podcast") && engine_seconds <= 0.
        && snapshot.and_then(|v| v["duration"].as_f64()) == Some(0.)
}

pub(super) fn artist_credits(
    snapshot: Option<&Value>,
    display: &str,
) -> Vec<(String, Option<Value>)> {
    let credits: Vec<_> = snapshot
        .and_then(|v| v.get("artists"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let name = v.get("name").and_then(Value::as_str)?.trim();
            (!name.is_empty()).then(|| {
                (
                    name.to_owned(),
                    v.get("id").filter(|id| !id.is_null()).cloned(),
                )
            })
        })
        .collect();
    if !credits.is_empty() {
        return credits;
    }
    let solo = snapshot
        .and_then(|v| v.get("artistId"))
        .filter(|id| !id.is_null())
        .cloned();
    // Vue's /\s+\/\s+/ credit boundary: AC/DC is one artist; an arbitrary
    // whitespace-delimited slash separates credits.
    let mut parts = Vec::new();
    let mut start = 0;
    for (at, _) in display.match_indices('/') {
        if display[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
            && display[at + 1..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
        {
            let name = display[start..at].trim();
            if !name.is_empty() {
                parts.push(name)
            }
            start = at + 1;
        }
    }
    let rest = display[start..].trim();
    if !rest.is_empty() {
        parts.push(rest)
    }
    parts
        .iter()
        .map(|n| {
            (
                (*n).to_owned(),
                if parts.len() == 1 { solo.clone() } else { None },
            )
        })
        .collect()
}
impl TwilightDesktopApp {
    pub(super) fn open_playbar_artist(
        &mut self,
        occurrence: String,
        name: String,
        native_id: Option<Value>,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let state = rt.app().playback().snapshot();
        let Some(current) = state.window.as_ref().and_then(|w| w.current.as_ref()) else {
            return;
        };
        if current.entry_id != occurrence || name.trim().is_empty() {
            return;
        }
        let source: Option<Value> = current
            .snapshot_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let provider = source
            .as_ref()
            .and_then(|v| v["providerId"].as_str().or_else(|| v["source"].as_str()))
            .or_else(|| current.track.as_ref().map(|t| t.source.as_str()))
            .unwrap_or("local")
            .trim();
        self.set_playing_page_open(false, cx);
        if provider.is_empty() || provider == "local" {
            self.open_artist_from_grid(
                format!("artist:{}", normalize_search_text(&name)),
                true,
                cx,
            );
            return;
        }
        let provider = provider.to_owned();
        self.navigate_to_page("search", cx);
        self.cancel_search_work();
        if let Ok(mut s) = self.shared.lock() {
            s.streaming.search_kind = twilight_shell::hub_pages::StreamingSearchKind::Artists;
            s.streaming.search_query = name.clone();
            s.streaming.search_loading = true;
            s.streaming.search_error = None;
        }
        let request = CollectionSearchRequest {
            query: name.clone(),
            kind: Kind::Artists,
            scope: SongSearchScope::Provider(provider.clone()),
            limit: 30,
            offset: 0,
        };
        if let Some(id) = native_id {
            let item = json!({"providerId":provider,"providerName":provider,"kind":"artists","id":id,"name":name});
            let key = twilight_core::collection_key(&item);
            self.search_collections = Some(Arc::new(CollectionSearchPage {
                request,
                items: vec![item],
                total: 1,
                has_more: false,
                warnings: vec![],
                sources: vec![],
                local: None,
            }));
            self.open_search_collection(&key, 0, cx);
            return;
        }
        // A display name is not a provider ID. Resolve it in the credited source only.
        let generation = self.search_request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        let query =
            gpui_tokio::Tokio::spawn(
                cx,
                async move { rt.search_collections(request, cancel).await },
            );
        cx.spawn(async move |this, cx| {
            let result = query.await;
            let _ = this.update(cx, |app, cx| {
                if app.search_request != generation
                    || app.shell.read(cx).model.active_page_id != "search"
                {
                    return;
                }
                let page = match result {
                    Ok(Ok(p)) => p,
                    Ok(Err(e)) => {
                        app.playbar_artist_error(e.to_string(), cx);
                        return;
                    }
                    Err(e) => {
                        app.playbar_artist_error(e.to_string(), cx);
                        return;
                    }
                };
                let mut exact = page.items.iter().filter(|v| {
                    v["providerId"] == provider
                        && v["name"].as_str().is_some_and(|n| {
                            normalize_search_text(n) == normalize_search_text(&name)
                        })
                });
                let key = exact.next().map(twilight_core::collection_key);
                if exact.next().is_some() || key.is_none() {
                    app.playbar_artist_error(
                        format!("无法在 {provider} 唯一确认这位艺人：{name}"),
                        cx,
                    );
                    return;
                }
                app.search_collections = Some(Arc::new(page));
                app.open_search_collection(&key.unwrap(), 0, cx)
            });
        })
        .detach();
    }
    fn playbar_artist_error(&mut self, msg: String, cx: &mut Context<Self>) {
        if let Ok(mut s) = self.shared.lock() {
            s.streaming.search_loading = false;
            s.streaming.search_error = Some(msg);
        }
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn player_bar_credit_identity_preserves_order_slashes_and_distinct_ids() {
        assert_eq!(
            artist_credits(None, "AC/DC \t/\u{2003} Guest"),
            vec![("AC/DC".into(), None), ("Guest".into(), None)]
        );
        assert_eq!(
            artist_credits(Some(&json!({"artistId":78})), "AC/DC"),
            vec![("AC/DC".into(), Some(json!(78)))]
        );
        assert_eq!(
            artist_credits(
                Some(&json!({"artists":[{"name":"M","id":7},{"name":"M","id":"other"}]})),
                "flattened"
            ),
            vec![
                ("M".into(), Some(json!(7))),
                ("M".into(), Some(json!("other")))
            ]
        );
    }
}

#[cfg(test)]
mod live_timeline_tests {
    use super::*;
    #[test]
    fn radio_and_zero_duration_provider_streams_are_not_on_demand() {
        assert!(live_stream("radio:42",false,Some(&json!({"source":"radio","duration":0})),24.));
        assert!(live_stream("sample:42",false,Some(&json!({"duration":0})),0.));
        for source in ["local","podcast","ncm"] {
            assert!(!live_stream("42",false,Some(&json!({"source":source,"duration":0})),0.));
        }
        assert!(!live_stream("sample:42",false,Some(&json!({"duration":0})),24.));
        assert!(!live_stream("sample:42",false,None,0.));
        assert!(is_radio_stream("radio:42", None));
        assert!(is_radio_stream("custom:42", Some(&json!({"radioStationId": "st-1"}))));
        assert!(!is_radio_stream("local:42", Some(&json!({"source": "local"}))));
    }
}
