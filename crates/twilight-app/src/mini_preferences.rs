//! Merge only the companion controls that were edited. Geometry and appearance share one portable document.
use super::*;
use serde_json::Value;
use twilight_core::{AppSettings, CoreError, CoreResult, onboarding::effective_mini};
use twilight_windows::mini_player::MiniPlayerReceipt;
fn equivalent(a: &Value, b: &Value) -> bool {
    a == b || a.as_f64().zip(b.as_f64()).is_some_and(|(x, y)| x == y)
}
fn patch(current: &mut Value, base: &Value, next: &Value) -> CoreResult<()> {
    if equivalent(next, base) {
        return Ok(());
    }
    if let (Some(n), Some(b)) = (next.as_object(), base.as_object()) {
        for (k, v) in n {
            let old = b.get(k).unwrap_or(&Value::Null);
            if !equivalent(v, old) {
                patch(&mut current[k], old, v)?;
            }
        }
        return Ok(());
    }
    if !equivalent(current, base) && !equivalent(current, next) {
        return Err(CoreError::Conflict(
            "迷你播放器设置已变化，请重新选择".into(),
        ));
    }
    *current = next.clone();
    Ok(())
}
pub(crate) fn parsed(s: &AppSettings) -> CoreResult<MiniPlayerSettings> {
    Ok(serde_json::from_value::<MiniPlayerSettings>(effective_mini(s))?.normalized())
}
pub(super) fn editor_callbacks(
    runtime: Option<Arc<TwilightRuntime>>,
    events: SharedEventQueue,
) -> MiniPlayerCallbacks {
    let Some(rt) = runtime else {
        return MiniPlayerCallbacks::default();
    };
    let r = rt.clone();
    let files = rt.clone();
    MiniPlayerCallbacks {
        import_image: Some(Arc::new(move |path| {
            super::background_assets::import_picture(&files, path).map_err(|e| e.to_string())
        })),
        resolve_image: Some(Arc::new(move |uri| {
            super::background_assets::pref_path(&r, uri)
        })),
        persist: Some(Arc::new(move |base, next| {
            let receipt = commit(&rt, base, next);
            push_event(&events, AppEvent::MiniPreferencesChanged);
            receipt
        })),
        ..Default::default()
    }
}
pub(super) fn commit(
    rt: &TwilightRuntime,
    base: &MiniPlayerSettings,
    next: &MiniPlayerSettings,
) -> MiniPlayerReceipt {
    if base == next
        && let Ok(current) = parsed(&rt.app().settings().snapshot())
    {
        return MiniPlayerReceipt {
            current,
            error: None,
        };
    }
    let write = rt.app().try_update_settings(|settings| {
        let mut v = effective_mini(settings);
        patch(
            &mut v,
            &serde_json::to_value(base)?,
            &serde_json::to_value(next.clone().normalized())?,
        )?;
        settings.mini_player = Some(v);
        Ok(())
    });
    match write.and_then(|s| parsed(&s)) {
        Ok(s) => MiniPlayerReceipt {
            current: s,
            error: None,
        },
        Err(e) => MiniPlayerReceipt {
            current: parsed(&rt.app().settings().snapshot()).unwrap_or_else(|_| base.clone()),
            error: Some(format!("未能保存：{e}")),
        },
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use twilight_windows::MiniPlayerLayoutPreference;

    #[test]
    fn portable_window_profile_reaches_the_companion_without_a_size_reset() {
        let mut v = effective_mini(&Default::default());
        v["profiles"]["aurora-glass"]["layout"]["preference"] = json!("poster");
        v["windowWidth"] = json!(714);
        v["windowHeight"] = json!(401);
        let native: MiniPlayerSettings = serde_json::from_value(v).unwrap();
        assert_eq!(native.window_width, 714);
        assert_eq!(native.window_height, 401);
        assert_eq!(
            native.profiles["aurora-glass"].layout_preference,
            MiniPlayerLayoutPreference::Poster
        );
        let wire = serde_json::to_value(native).unwrap();
        assert_eq!(
            wire["profiles"]["aurora-glass"]["layout"]["preference"],
            "poster"
        );
    }

    #[test]
    fn merge_form_without_overwriting_unrelated_changes() {
        let b = json!({"width":440.0,"pinned":false,"skin":{"opacity":62.0}});
        let n = json!({"width":640,"pinned":false,"skin":{"opacity":62.0}});
        let mut v =
            json!({"width":440,"pinned":true,"skin":{"opacity":12,"extra":9},"future":"kept"});
        patch(&mut v, &b, &n).unwrap();
        assert_eq!(
            v,
            json!({"width":640,"pinned":true,"skin":{"opacity":12,"extra":9},"future":"kept"})
        );
        let mut conflict = json!({"width":380,"pinned":true});
        assert!(patch(&mut conflict, &b, &n).is_err());
        assert_eq!(conflict["width"], 380);
    }
}
