use super::*;
use gpui::{AsyncApp, Bounds, WindowBounds, WindowOptions, point, size};
use serde_json::json;
use twilight_core::twilight_db::playlist_shelf::create_aggregate;

#[test]
#[ignore = "requires a Windows graphics session; run alone"]
fn picker_retry_window() {
    let dir = tempfile::tempdir().unwrap();
    use std::fs;
    use twilight_core::TwilightRuntimeConfig;
    let plugins = dir.path().join("plugins");
    let plugin = "com.example.queue-picker";
    let folder = plugins.join(plugin);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plugin.json"),json!({"id":plugin,"version":"1.0.0","name":"Queue fixture","description":"Queue write fixture","author":"Twilight QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read","library:write"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string()).unwrap();
    fs::write(folder.join("index.mjs"),r#"
export async function activate(ctx){await ctx.twilight.providers.register({
 id:'queue-fixture',name:'云端测试',capabilities:['login','library','playlist'],
 async checkLogin(){return {loggedIn:true,profile:{id:'test'}}},
 async fetchUserLibrary(){return {playlists:['夜航','日落','晚风'].map((name,i)=>({id:i+1,name,owned:true}))}},
 async addTracksToPlaylist(){throw Error('unexpected write')},
 async fetchPlaylistTracks(id){
    if(id===3)throw Error('offline')
    return Array.from({length:id===1?5:12},(_,i)=>({id:'queue-fixture:'+i}))
 }
})}
"#).unwrap();
    let mut cfg = TwilightRuntimeConfig::isolated(dir.path().join("profile"), None);
    cfg.plugins_dir = Some(plugins);
    cfg.bundled_plugins_dir = Some(dir.path().join("absent"));
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg).unwrap();
    let io = tokio::runtime::Runtime::new().unwrap();
    io.block_on(rt.initialize_async()).unwrap();
    io.block_on(rt.set_plugin_enabled(plugin, true)).unwrap();
    let db = rt.app().db();
    let good = create_aggregate(db, "旅途", None).unwrap();
    let conflict = create_aggregate(db, "海边", None).unwrap();
    let rows=(0..12).map(|i|json!({"id":format!("queue-fixture:{i}"),"source":"queue-fixture","title":format!("落日 {i:02}"),"artist":"海边乐队","duration":208,"filePath":"","fileName":"sea.flac"})).collect();
    let status = Arc::new(std::sync::Mutex::new(None));
    let result = status.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        let mut theme = ActiveThemeState::default();
        theme.set_mode(twilight_theme::ThemeMode::Light, false);
        cx.set_global(theme);
        let h = cx
            .open_window_sync(
                WindowOptions {
                    kind: gpui::WindowKind::PopUp,
                    display_id: Some(cx.primary_display().unwrap().id()),
                    window_background: gpui::WindowBackgroundAppearance::Transparent,
                    titlebar: None,
                    is_movable: false,
                    is_resizable: false,
                    show: false,
                    focus: false,
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(720.), px(620.)),
                    ))),
                    ..Default::default()
                },
                |_, cx| Picker::open(rt.clone(), Input::Tracks(rows), cx),
            )
            .unwrap();
        cx.spawn(async move |cx| {
            let check = exercise(h, rt, good, conflict, cx).await;
            *result.lock().unwrap() = Some(check);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    status.lock().unwrap().take().unwrap().unwrap();
}

async fn exercise(
    h: gpui::WindowHandle<Picker>,
    rt: Arc<TwilightRuntime>,
    good: String,
    conflict: String,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let frame = |name: &str, cx: &mut AsyncApp| {
        cx.update(|cx| {
            cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                if !name.is_empty()
                    && let Some(dir) = std::env::var_os("TWILIGHT_PLAYLIST_SHOTS")
                {
                    w.render_to_image()
                        .unwrap()
                        .save(std::path::Path::new(&dir).join(format!("{name}.png")))
                        .unwrap();
                }
            })
        })
    };
    settle(h, cx).await?;
    for _ in 0..100 {
        frame("", cx)?;
        if h.update(cx, |s, _, _| {
            s.check_failed.len() + s.hits.keys().filter(|k| k.starts_with("remote:")).count() == 3
        })? {
            break;
        }
        cx.background_executor()
            .timer(std::time::Duration::from_millis(50))
            .await;
    }
    frame("preflight", cx)?;
    let state = h.update(cx, |s, _, _| {
        (
            s.checked.len(),
            s.cloud_note("remote:1", true),
            s.cloud_note("remote:2", true),
            s.cloud_note("remote:3", true),
            s.status.clone(),
        )
    })?;
    anyhow::ensure!(
        state.0 == 0 && state.1 == "已有 5 首" && state.2 == "已全部包含" && state.3 == "查重失败",
        "{state:?}"
    );
    h.update(cx, |s, _, cx| {
        s.toggle(good, cx);
        s.creating = true;
        s.name = "海边".into();
        s.confirm(cx);
    })?;
    frame("progress", cx)?;
    settle(h, cx).await?;
    frame("failed", cx)?;
    let state = h.update(cx, |s, _, _| {
        (
            s.added,
            s.total,
            s.progress.load(Ordering::Relaxed),
            s.problems.len(),
            s.status.clone(),
        )
    })?;
    anyhow::ensure!(
        state.0 == 12 && state.1 == 24 && state.2 == 24 && state.3 == 1,
        "{state:?}"
    );
    anyhow::ensure!(h.update(cx, |s, _, _| s.problems[0].0.rows[11]["title"] == "落日 11")?);
    h.update(cx, |s, _, cx| {
        s.name = "海边散步".into();
        s.confirm(cx);
    })?;
    settle(h, cx).await?;
    frame("finished", cx)?;
    let state = h.update(cx, |s, _, _| {
        (s.added, s.total, s.skipped, s.complete, s.problems.len())
    })?;
    anyhow::ensure!(state == (24, 12, 0, true, 0), "{state:?}");
    let lists = db::destinations(rt.app().db())?;
    anyhow::ensure!(lists.iter().any(|d| d.id == conflict && d.size == 0));
    anyhow::ensure!(lists.iter().any(|d| d.name == "海边散步" && d.size == 12));
    Ok(())
}

async fn settle(h: gpui::WindowHandle<Picker>, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..200 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(20))
            .await;
        if h.update(cx, |s, _, _| s.ready && !s.busy && !s.lists.is_empty())? {
            return Ok(());
        }
    }
    anyhow::bail!("picker timed out")
}
