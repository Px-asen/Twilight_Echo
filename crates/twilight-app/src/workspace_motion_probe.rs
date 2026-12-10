use super::*;

// Observe frames already presented by the real window. Force-drawing the
// complete Studio for each sample invalidates its unrelated preview caches.
async fn frames(
    h: H,
    out: &Path,
    name: &str,
    dest: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<Vec<Value>> {
    let start = Instant::now();
    let mut saved = vec![];
    let mut last = None;
    loop {
        let row = cx.update_window(h.into(), |_, w, cx| {
            anyhow::ensure!(
                w.is_visible()
                    && unsafe { GetForegroundWindow() }
                        != crate::capture::extract_window_hwnd(w).unwrap()
            );
            let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
            let raw = audit
                .values
                .get("main-route-motion")
                .ok_or_else(|| anyhow::anyhow!("main content not presented"))?;
            if last.as_ref() == Some(raw) {
                return Ok::<_, anyhow::Error>(None);
            }
            last = Some(raw.clone());
            let mut v: Value = serde_json::from_str(raw)?;
            v["ms"] = (start.elapsed().as_secs_f64() * 1000.).into();
            v["scale"] = w.scale_factor().into();
            Ok(Some((v, w.render_to_image()?)))
        })??;
        if let Some(row) = row {
            saved.push(row)
        }
        if (start.elapsed() > Duration::from_millis(200)
            && saved
                .last()
                .is_some_and(|(v, _)| v["page"] == dest && v["moving"] == false))
            || start.elapsed() > Duration::from_secs(3)
        {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    let mut records = vec![];
    for (i, (mut v, img)) in saved.into_iter().enumerate() {
        let f = format!("{name}-{i:02}.png");
        img.save(out.join(&f))?;
        v["file"] = f.into();
        records.push(v)
    }
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&records)?,
    )?;
    Ok(records)
}

pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    if std::env::var_os("TWILIGHT_GPUI_NAME_ENTRY_ONLY").is_some() {
        return entry::exercise(h, out, rt, cx).await;
    }
    click(h, "nav-item-search", cx)?;
    let pick = std::env::var("TWILIGHT_GPUI_WORKSPACE_CASES").ok();
    let wanted = |case: &str| {
        pick.as_ref()
            .is_none_or(|v| v.split(',').any(|s| s == case))
    };
    let mut gaps = vec![];
    if wanted("geometry") {
        let mut geometry = serde_json::Map::new();
        for width in [760, 1040, 1280, 1600] {
            resize(h, width as f32, 720., cx).await?;
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;
            let (rows, img) = cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
                let geometry = [
                    "native-search-header",
                    "native-search-tabs",
                    "native-search-input",
                    "native-search-body",
                    "native-search-kind-Songs",
                    "search-source-trigger",
                ]
                .into_iter()
                .filter_map(|key| Some((key, *a.get(key)?.first()?)))
                .collect::<std::collections::BTreeMap<_, _>>();
                Ok::<_, anyhow::Error>((json!(geometry), w.render_to_image()?))
            })??;
            anyhow::ensure!(rows["native-search-input"].is_array(), "{width}: {rows}");
            img.save(out.join(format!("workspace-search-{width}.png")))?;
            geometry.insert(width.to_string(), rows);
        }
        fs::write(
            out.join("workspace-search.json"),
            serde_json::to_vec_pretty(&geometry)?,
        )?;
    }
    resize(h, 1040., 720., cx).await?;
    for (name, open, id) in [
        ("settings", "tb-settings", "@settings"),
        ("appearance", "tb-appearance", "@appearance"),
        ("plugins", "tb-plugins", "@plugins"),
        ("login", "tb-login", "@login"),
    ] {
        if !wanted(name) {
            continue;
        }
        for (entering, button) in [(true, open), (false, "tb-back")] {
            let label = if entering {
                name.into()
            } else {
                format!("{name}-close")
            };
            click(h, button, cx)?;
            let dest = if entering { id } else { "search" };
            let a = frames(h, out, &label, dest, cx).await?;
            let end = a
                .last()
                .ok_or_else(|| anyhow::anyhow!("no presented frame: {label}"))?;
            anyhow::ensure!(
                end["page"] == dest && end["moving"] == false,
                "{label}: {end}"
            );
            let mid: Vec<_> = a
                .iter()
                .filter(|s| {
                    s["page"] == dest && s["moving"] == true && s["in"][2].as_f64().is_some_and(|v| v > 0.01 && v < 0.99)
                })
                .collect();
            if mid.is_empty() {
                gaps.push(format!("{label} missing an intermediate frame"));
                continue;
            }
            if entering && name == "appearance" {
                let start = Instant::now();
                loop {
                    let ready = cx.update_window(h.into(), |_, w, cx| {
                        let a = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
                        let stats = a.get("appearance-native-state").and_then(|v| v.first());
                        if let Some(&values) =
                            stats.filter(|v| v[0] > 0. && v[1] > 0. && v[3] == 1.)
                        {
                            return Ok::<_, anyhow::Error>(Some((values, w.render_to_image()?)));
                        }
                        Ok(None)
                    })??;
                    if let Some((v, img)) = ready {
                        img.save(out.join("appearance-ready.png"))?;
                        fs::write(
                            out.join("appearance-ready.json"),
                            serde_json::to_vec(
                                &json!({"draws":v[0],"revision":v[1],"generation":v[2],"childWindow":v[3]}),
                            )?,
                        )?;
                        break;
                    }
                    anyhow::ensure!(
                        start.elapsed() < Duration::from_secs(15),
                        "Studio entered but the cold preview never appeared"
                    );
                    cx.background_executor()
                        .timer(Duration::from_millis(22))
                        .await;
                }
            }
            if entering {
                if name == "login" {
                    anyhow::ensure!(
                        mid.iter()
                            .any(|s| s["in"][1].as_f64().unwrap_or_default() > 0.1),
                        "missing login displacement"
                    );
                } else {
                    anyhow::ensure!(
                        mid.iter().all(|s| s["in"][0] == 0. && s["in"][1] == 0.),
                        "tool must not move"
                    );
                }
            }
            anyhow::ensure!(
                a.iter().any(|s| s["out"].is_array()),
                "{label}: no departing scene"
            );
        }
    }
    for (preference, name) in [
        (twilight_core::MotionPreference::Reduced, "reduced"),
        (twilight_core::MotionPreference::Off, "off"),
    ] {
        if !wanted(name) {
            continue;
        }
        rt.app()
            .update_settings(|s| s.motion_preference = preference)?;
        h.update(cx, |v, _, cx| v.sync_shell_chrome(cx))?;
        for (btn, expected) in [("tb-login", "@login"), ("tb-back", "search")] {
            click(h, btn, cx)?;
            let a = frames(h, out, &format!("{name}-{btn}"), expected, cx).await?;
            anyhow::ensure!(
                a.last().unwrap()["page"] == expected,
                "{name}-{btn}: wrong endpoint"
            );
            if name == "off" {
                anyhow::ensure!(a.iter().all(|s| s["moving"] != true));
            } else {
                anyhow::ensure!(
                    a.iter().any(|s| s["moving"] == true)
                        && a.iter().all(|s| s["in"][0] == 0. && s["in"][1] == 0.)
                );
            }
        }
    }
    anyhow::ensure!(gaps.is_empty(), "{}", gaps.join("; "));
    Ok(())
}

#[path = "name_entry_motion_probe.rs"]
mod entry;
