//! Reproducible hidden-window draw workload, not foreground present timing.
use super::*;

const ROWS: usize = 320;

fn color(i: usize) -> image::Rgb<u8> {
    image::Rgb([24, 70 + (i % 16) as u8 * 10, 108 + (i / 16) as u8 * 7])
}

pub(super) fn seed(rt: &TwilightRuntime, dir: &Path) -> anyhow::Result<()> {
    let mut rows = Vec::with_capacity(ROWS);
    let covers = &rt.app().paths().cover_cache_dir;
    fs::create_dir_all(covers)?;
    for i in 0..ROWS {
        let name = format!("strip-{i:03}.png");
        image::RgbImage::from_pixel(128, 128, color(i)).save(covers.join(&name))?;
        rows.push(TrackInput {
            id: format!("strip-{i:03}"),
            title: format!("Strip {i:03}"),
            source: "local".into(),
            artist: "Album Study".into(),
            album: "Scroll".into(),
            file_path: dir
                .join(format!("{i:03}.wav"))
                .to_string_lossy()
                .into_owned(),
            cover_ref: Some(name),
            duration: 180.,
            ..Default::default()
        });
    }
    twilight_db::library::upsert_tracks(rt.app().db(), &rows)?;
    Ok(())
}

pub(super) async fn exercise(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    frame(h, cx).await?;
    let mut draws = Vec::new();
    for row in (0..ROWS).step_by(8).chain([ROWS - 1, 0]) {
        h.update(cx, |app, w, cx| {
            hidden(w)?;
            let page = app.local_pages.read(cx);
            anyhow::ensure!(page.library_rows.as_ref().is_some_and(|s| s.total == ROWS));
            page.table_scroll
                .scroll_to_item_strict(row, gpui::ScrollStrategy::Top);
            w.refresh();
            Ok::<_, anyhow::Error>(())
        })??;
        let elapsed = cx.update_window(h.into(), |_, w, cx| {
            w.simulate_next_frame(cx);
            let start = Instant::now();
            w.draw(cx).clear(cx);
            start.elapsed().as_micros() as u64
        })?;
        draws.push(elapsed);
        if row == ROWS - 1 || (row == 0 && draws.len() > 1) {
            let name = if row == 0 { "return" } else { "end" };
            frame(h, cx).await?;
            frame(h, cx).await?;
            h.update(cx, |app, w, cx| {
                hidden(w)?;
                anyhow::ensure!(w.was_view_rendered(app.local_pages.entity_id()));
                let offset = app
                    .local_pages
                    .read(cx)
                    .table_scroll
                    .0
                    .borrow()
                    .base_handle
                    .offset()
                    .y
                    .as_f32();
                let pixels = w.render_to_image()?;
                pixels.save(out.join(format!("{name}.png")))?;
                let mut colors = std::collections::HashMap::new();
                for p in pixels.pixels() {
                    let [r, g, b, _] = p.0;
                    if r.abs_diff(24) <= 2 && g >= 68 && b >= 106 {
                        *colors.entry((g, b)).or_insert(0usize) += 1;
                    }
                }
                // The first track sits below a variable-height header. Check
                // visible row identities, not the scroll offset of the page.
                let first = if row == 0 { 0 } else { ROWS - 8 };
                let loaded = (first..first + 8).filter(|&i| {
                    let [_, g, b] = color(i).0;
                    colors.iter().any(|(&(cg, cb), &n)| {
                        n >= 900 && g.abs_diff(cg) <= 2 && b.abs_diff(cb) <= 2
                    })
                }).count();
                eprintln!("{name}: offset {offset}, {loaded} distinct cover interiors");
                anyhow::ensure!(loaded == 8, "{name}: only {loaded} of 8 expected covers painted");
                Ok::<_, anyhow::Error>(())
            })??;
        }
        cx.background_executor()
            .timer(Duration::from_millis(16))
            .await;
    }
    let mut sorted = draws.clone();
    sorted.sort_unstable();
    let stats = json!({"rows": ROWS, "hidden":true, "drawUs":draws,
        "medianUs":sorted[sorted.len()/2], "p95Us": sorted[(sorted.len()*95).div_ceil(100)-1]});
    fs::write(out.join("draws.json"), serde_json::to_vec_pretty(&stats)?)?;
    Ok(())
}
