//! Echo streaming home: an isolated NetEase stand-in with flat generated jackets, captured top
//! to bottom with hover states. `stream-motion` keeps real-time animation on and samples the
//! entrance and a running radio.
use super::*;
use gpui::{PlatformInput, ScrollDelta, ScrollEvent};

const PLUGIN: &str = "com.twilightecho.provider.ncm";

/// Flat abstract jackets, each with one clear dominant hue.
fn jacket(path: &Path, style: usize) -> anyhow::Result<()> {
    let n = 480u32;
    let img = image::RgbImage::from_fn(n, n, |x, y| {
        let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
        let d = |cx: f32, cy: f32| ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
        let band = |k: f32| ((fy * k).floor() as i32) % 2 == 0;
        image::Rgb(match style % 16 {
            0 => {
                if d(0.2, 0.22) < 0.09 {
                    [236, 104, 64]
                } else if d(0.66, 0.7) < 0.3 {
                    [242, 230, 206]
                } else {
                    [34, 64, 176]
                }
            }
            1 => {
                if fy > 0.58 && ((fx * 10.).floor() as i32) % 2 == 0 {
                    [34, 34, 38]
                } else {
                    [238, 186, 52]
                }
            }
            2 => {
                let r = d(0.0, 1.0);
                if (0.42..0.5).contains(&r) || (0.62..0.7).contains(&r) || (0.82..0.9).contains(&r) { [236, 226, 204] } else { [32, 104, 84] }
            }
            3 => {
                if d(0.5, 1.0) < 0.42 { [28, 40, 92] } else { [244, 132, 120] }
            }
            4 => {
                let (gx, gy) = ((fx * 8.).fract() - 0.5, (fy * 8.).fract() - 0.5);
                if (gx * gx + gy * gy).sqrt() < 0.2 { [200, 236, 90] } else { [96, 52, 178] }
            }
            5 => {
                if fx + fy > 1.1 && fx + fy < 1.35 { [250, 140, 40] } else if fx + fy >= 1.35 { [240, 226, 200] } else { [20, 118, 122] }
            }
            6 => {
                let r = d(0.5, 0.5);
                if (0.24..0.33).contains(&r) { [226, 46, 42] } else { [22, 22, 26] }
            }
            7 => {
                if d(0.72, 0.28) < 0.13 {
                    [252, 212, 70]
                } else if fy > 0.62 && band(28.) {
                    [246, 248, 252]
                } else {
                    [96, 170, 232]
                }
            }
            8 => {
                let r = d(0.5, 0.55);
                if ((r * 14.).floor() as i32) % 2 == 0 && r < 0.45 { [244, 160, 186] } else { [118, 24, 52] }
            }
            9 => {
                if fy > 0.5 && d(0.5, 0.5) < 0.36 { [238, 228, 196] } else { [104, 112, 40] }
            }
            10 => {
                if (fx - fy).abs() < 0.12 { [236, 64, 150] } else { [24, 30, 70] }
            }
            11 => {
                if d(0.38, 0.6) < 0.26 { [30, 80, 200] } else { [246, 118, 34] }
            }
            12 => {
                if band(9.) && fx > 0.2 { [22, 92, 66] } else { [170, 226, 196] }
            }
            13 => {
                if d(0.3, 0.68) < 0.11 { [222, 40, 54] } else { [204, 186, 238] }
            }
            14 => {
                let r = d(1.0, 1.0);
                if ((r * 9.).floor() as i32) % 2 == 0 { [120, 74, 44] } else { [232, 206, 160] }
            }
            _ => {
                if ((fx * 6.).floor() as i32 + (fy * 6.).floor() as i32) % 2 == 0 { [16, 40, 84] } else { [60, 200, 220] }
            }
        })
    });
    img.save(path)?;
    Ok(())
}

const SCRIPT: &str = r#"
const T=[['晚风信笺','岛屿列车'],['雾港','夏川'],['玻璃海','暮色四重奏'],['夏日留声','林间小路'],['慢车','Neon Bloom'],['月台','白鸽乐队'],
['旧城散步','程野 / 苏晚'],['蓝色时刻','夏川'],['雨后初晴','岛屿列车'],['北方来信','白鸽乐队'],['海盐汽水','苏晚'],['白昼航线','暮色四重奏'],
['星期四的猫','林间小路'],['失眠电台','Neon Bloom'],['橘子灯','程野'],['鲸落','岛屿列车'],['纸飞机','苏晚 / 夏川'],['霓虹以南','Neon Bloom'],
['山谷回声','暮色四重奏'],['第七个春天','白鸽乐队']];
const cover=n=>'cover://sx-'+(n%16)+'.png';
function track(i,sec,shift){const [title,artist]=T[i%T.length];const c=(i+shift)%16;
 return {id:'ncm:'+(50000+sec*100+i),title,artist,album:'回声集',duration:150+((i*37)%140),cover:cover(c),coverSmall:cover(c),source:'ncm',
 artists:artist.split(' / ').map((name,j)=>({id:7000+i*3+j,name}))}}
const P=['深夜通勤的城市流行','在雨天听的爵士钢琴','适合写代码的电子氛围','周末早晨的咖啡馆','一个人的海边公路','九十年代华语金曲','温柔的民谣午后',
'跑步时的节拍','睡前十分钟','后摇与长镜头','旧唱片里的老上海','独立乐队新声','给夏天的情书','冬夜围炉'];
const D=['把晚高峰、车窗外的霓虹和耳机里的旋律，收进同一张歌单。下班路上，让城市慢一点。','雨落在窗上的时候，适合一架安静的钢琴。'];
const lists=P.map((name,i)=>({id:900+i,name,description:D[i%2],cover:cover(i+3),coverSmall:cover(i+3),trackCount:30+i*7,playCount:[1284000,96300,5420000,331000,78000,12500000,640000,2100000,45000,870000,3300000,152000,990000,410000][i],creatorName:['暮色电台','云上的鲸','听海人','阿夏','某个周三'][i%5]}));
const charts=[[19723756,'飙升榜',11],[3779629,'新歌榜',4],[2884035,'原创榜',13],[3778678,'热歌榜',6],[991319590,'说唱榜',10],[71384707,'古典榜',9]].map(([id,name,c],i)=>({id,name,cover:cover(c),coverSmall:cover(c),trackCount:100+i*50,updateFrequency:['每天更新','每天更新','每周四更新','每周四更新','每周五更新','每周四更新'][i],featured:i<4,
 previewTracks:[0,1,2].map(j=>({title:T[(i*3+j*5)%T.length][0],artist:T[(i*3+j*5)%T.length][1]}))}));
export async function activate(ctx){await ctx.twilight.providers.register({id:'ncm',name:'NetEase Cloud Music',
 capabilities:['search','playbackUrl','cover','playlist','library','login'],
 ui:{icon:'pi pi-cloud',color:'#c20c0c',streamingSections:[{id:'daily',title:'每日推荐',icon:'pi pi-calendar',method:'fetchRecommendSongs'},
  {id:'fm',title:'私人漫游',icon:'pi pi-compass',method:'fetchPersonalFm'},{id:'radar',title:'私人雷达',icon:'pi pi-send',method:'fetchPrivateContent'}]},
 async checkLogin(){return {loggedIn:true,profile:{userId:42,nickname:'暮色听众'}}},
 async fetchRecommendSongs(){return Array.from({length:20},(_,i)=>track(i,0,0))},
 async fetchPersonalFm(){return Array.from({length:6},(_,i)=>track(i+3,1,5))},
 async fetchPrivateContent(){return Array.from({length:6},(_,i)=>track(i+9,2,9))},
 async fetchRecommendPlaylists(){return lists},
 async fetchToplists(){return charts},
 async fetchPlaylistCategories(){return {hotTags:['华语','流行'],groups:[]}},
 async fetchDiscoveryPlaylists(){return {items:lists,hasMore:false,total:lists.length}},
 async fetchPlaylistTracks(){return Array.from({length:30},(_,i)=>track(i,3,2))},
 async fetchUserLibrary(){return {created:[],subscribed:[],playlists:[]}},
 async getPlaybackUrl(){return null},
 async searchSongs(){return {tracks:[],total:0}}});}
"#;

fn init(dir: &Path, dark: bool, io: &tokio::runtime::Runtime) -> anyhow::Result<Arc<TwilightRuntime>> {
    let bundled = dir.join("bundled");
    let plugin = bundled.join("ncm-provider");
    fs::create_dir_all(&plugin)?;
    fs::write(
        plugin.join("plugin.json"),
        json!({"id":PLUGIN,"name":"网易云音乐源","version":"1.0.0","description":"Echo 截图音源","author":"QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string(),
    )?;
    fs::write(plugin.join("index.mjs"), SCRIPT)?;
    let tone = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    let rt = super::super::builtins_probe::init_with(dir, tone, false, io, |cfg| {
        cfg.bundled_plugins_dir = Some(bundled.clone());
        Ok(())
    })?;
    io.block_on(async {
        rt.plugin_manager().discover_plugins().await?;
        rt.set_plugin_enabled(PLUGIN, true).await?;
        rt.plugin_manager().ensure_plugin_active(PLUGIN).await?;
        Ok::<_, anyhow::Error>(())
    })?;
    rt.app().update_settings(|s| {
        s.streaming_active_provider = "ncm".into();
        s.navigation_pages.order = twilight_core::navigation::builtin_navigation_pages().into_iter().map(|p| p.id).collect();
        s.navigation_pages.hidden.clear();
    })?;
    let root = rt.app().paths().cover_cache_dir.clone();
    fs::create_dir_all(&root)?;
    for i in 0..16 {
        jacket(&root.join(format!("sx-{i}.png")), i)?;
    }
    Ok(rt)
}

fn shoot(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    cx.update_window(h.into(), |_, window, cx| {
        hidden(window)?;
        window.refresh();
        window.draw(cx).clear(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    h.update(cx, |v, w, cx| {
        hidden(w)?;
        let controls = cx.global::<twilight_ui::audit::NativeUiAudit>().elements.clone();
        let ours = controls
            .iter()
            .filter(|(k, _)| k.starts_with("disc-") || k.starts_with("legacy-") || k.starts_with("stream-"))
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect::<serde_json::Map<_, _>>();
        let state = json!({
            "discovery": v.discovery_pages.read(cx).observed(),
            "controls": ours,
            "viewport": [w.viewport_size().width.as_f32(), w.viewport_size().height.as_f32()],
        });
        fs::write(out.join(format!("{name}.json")), serde_json::to_vec_pretty(&state)?)?;
        w.render_to_image()?.save(out.join(format!("{name}.png")))?;
        Ok(state)
    })?
}

fn pointer(h: H, x: f32, y: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: gpui::point(px(x), px(y)), ..Default::default() }), cx);
        Ok::<_, anyhow::Error>(())
    })?
}

async fn scroll(h: H, dy: f32, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: gpui::point(px(640.), px(400.)),
                delta: ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })??;
    pointer(h, 70., 700., cx)?;
    for _ in 0..3 {
        frame(h, cx).await?;
    }
    Ok(())
}

fn centre(state: &Value, id: &str, index: usize) -> Option<(f32, f32)> {
    let b = state["controls"][id].as_array()?.get(index)?.as_array()?;
    let v: Vec<f32> = b.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
    let (x, y) = (v[0] + v[2] / 2., v[1] + v[3] / 2.);
    let vp = state["viewport"].as_array()?;
    (y > 40. && y < vp[1].as_f64()? as f32 - 90. && v[2] > 0.).then_some((x, y))
}

async fn hover_shot(h: H, out: &Path, name: &str, at: (f32, f32), cx: &mut AsyncApp) -> anyhow::Result<()> {
    pointer(h, at.0, at.1, cx)?;
    for _ in 0..3 {
        frame(h, cx).await?;
    }
    shoot(h, out, name, cx)?;
    pointer(h, 70., 700., cx)?;
    frame(h, cx).await
}

async fn ready(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..40 {
        frame(h, cx).await?;
        let state = h.update(cx, |app, _, cx| app.discovery_pages.read(cx).observed())?;
        if state["busy"] == false && state["sections"] == 3 {
            // Covers decode off the main thread; give them a few frames to land.
            for _ in 0..12 {
                frame(h, cx).await?;
            }
            return Ok(());
        }
    }
    let state = h.update(cx, |app, _, cx| app.discovery_pages.read(cx).observed())?;
    anyhow::bail!("streaming home never settled: {state}")
}

async fn route(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        app.navigate_page_root("streaming-home", false, cx);
    })?;
    frame(h, cx).await
}

fn click_at(h: H, at: (f32, f32), cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let position = gpui::point(px(at.0), px(at.1));
        w.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position, ..Default::default() }), cx);
        w.dispatch_event(
            PlatformInput::MouseDown(gpui::MouseDownEvent { position, button: gpui::MouseButton::Left, click_count: 1, ..Default::default() }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(gpui::MouseUpEvent { position, button: gpui::MouseButton::Left, click_count: 1, ..Default::default() }),
            cx,
        );
        Ok::<_, anyhow::Error>(())
    })?
}

async fn frames(h: H, n: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..n {
        frame(h, cx).await?;
    }
    Ok(())
}

/// Pretends the third song of the open list is playing, as the transport would report it.
fn fake_playback(h: H, playing: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.shell.update(cx, |s, cx| {
            s.model.playback.track_id = Some("ncm:50302".into());
            s.model.playback.is_playing = playing;
            s.model.playback.position_sec = 96.;
            s.model.playback.duration_sec = 224.;
            cx.notify();
        });
        app.discovery_pages.update(cx, |d, cx| d.playback(Some(("ncm:50302", 2)), cx));
    })
}

/// Opens the first recommended playlist from the streaming home.
async fn open_list(h: H, out: &Path, tag: &str, settle: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    ready(h, cx).await?;
    for _ in 0..8 {
        let state = shoot(h, out, &format!("{tag}-home"), cx)?;
        if let Some(at) = centre(&state, "disc-card-900", 0) {
            click_at(h, at, cx)?;
            pointer(h, 70., 700., cx)?;
            let _ = fs::remove_file(out.join(format!("{tag}-home.png")));
            let _ = fs::remove_file(out.join(format!("{tag}-home.json")));
            if !settle {
                // Motion runs shoot straight after the click so the entrance is on film.
                return Ok(());
            }
            for _ in 0..60 {
                frame(h, cx).await?;
                let open = h.update(cx, |app, _, cx| !app.discovery_pages.read(cx).observed_detail(cx).is_null())?;
                if open {
                    if settle {
                        cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                        frames(h, 16, cx).await?;
                    }
                    let _ = fs::remove_file(out.join(format!("{tag}-home.png")));
                    let _ = fs::remove_file(out.join(format!("{tag}-home.json")));
                    return Ok(());
                }
            }
            anyhow::bail!("the playlist never opened");
        }
        scroll(h, -380., cx).await?;
    }
    anyhow::bail!("no playlist card on the streaming home")
}

async fn list_flow(h: H, out: &Path, tag: &str, motion: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    open_list(h, out, tag, !motion, cx).await?;
    if motion {
        let start = std::time::Instant::now();
        for i in 0..14 {
            shoot(h, out, &format!("{tag}-{i}"), cx)?;
            eprintln!("{tag}-{i} at {}ms", start.elapsed().as_millis());
            cx.background_executor().timer(std::time::Duration::from_millis(40)).await;
        }
        frames(h, 8, cx).await?;
        for i in 0..6 {
            cx.background_executor().timer(std::time::Duration::from_millis(260)).await;
            fake_playback(h, true, cx)?;
            shoot(h, out, &format!("{tag}-live-{i}"), cx)?;
        }
        return Ok(());
    }
    let first = shoot(h, out, &format!("{tag}-0"), cx)?;
    for (id, name) in [("stream-row-0", "row"), ("stream-echo-cover", "cover"), ("stream-play-all", "play"), ("stream-row-title-0", "title")] {
        if let Some(at) = centre(&first, id, 0) {
            hover_shot(h, out, &format!("{tag}-{name}"), at, cx).await?;
        }
    }
    if let Some(at) = centre(&first, "stream-detail-sort", 0) {
        click_at(h, at, cx)?;
        frames(h, 6, cx).await?;
        shoot(h, out, &format!("{tag}-sort"), cx)?;
        click_at(h, at, cx)?;
        pointer(h, 70., 700., cx)?;
        frames(h, 4, cx).await?;
    }
    // The controller re-projects the real (empty) transport on its own ticks, so the pretend
    // song is set right before each capture.
    fake_playback(h, true, cx)?;
    shoot(h, out, &format!("{tag}-playing"), cx)?;
    scroll(h, -240., cx).await?;
    fake_playback(h, true, cx)?;
    shoot(h, out, &format!("{tag}-playing-row"), cx)?;
    fake_playback(h, false, cx)?;
    shoot(h, out, &format!("{tag}-paused-row"), cx)?;
    for i in 1..=3 {
        scroll(h, -380., cx).await?;
        shoot(h, out, &format!("{tag}-{i}"), cx)?;
    }
    Ok(())
}

pub(super) fn run(out: PathBuf, stage: &str) -> anyhow::Result<()> {
    let list = stage.starts_with("stream-list");
    let dark = stage.ends_with("-dark");
    let motion = stage.ends_with("-motion");
    let size = if stage.ends_with("-narrow") { (820., 760.) } else { (1264., 727.) };
    fs::create_dir_all(&out)?;
    let dir = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", dir.path());
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-12-12T14:30:00+08:00");
        if motion {
            std::env::remove_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS");
        } else {
            std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        }
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE);
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = init(dir.path(), dark, &io)?;
    let tag = stage.trim_start_matches("stream-").to_string();
    let ret = Arc::new(Mutex::new(None));
    let done = ret.clone();
    gpui_platform::application().run(move |cx| {
        gpui_tokio::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());
        SessionContext::new(Some(rt.clone()), None, Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move |cx| {
            let job = async {
                let h = cx.update(|cx| {
                    let mut o = main_window_options(cx);
                    o.window_min_size = Some(gpui::size(px(470.), px(500.)));
                    o.show = false;
                    o.focus = false;
                    o.window_bounds = Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        gpui::size(px(size.0), px(size.1)),
                    )));
                    cx.open_window_sync(o, |w, cx| cx.new(|cx| TwilightDesktopApp::new(None, w, cx)))
                })?;
                frame(h, cx).await?;
                if size.0 != 1264. {
                    super::super::navigation_motion_probe::resize(h, size.0, size.1, cx).await?;
                }
                route(h, cx).await?;
                pointer(h, 70., 700., cx)?;
                if list {
                    return list_flow(h, &out, &tag, motion, cx).await;
                }
                if motion {
                    // The entrance as it plays, then a radio running under the pointer.
                    for i in 0..10 {
                        cx.update_window(h.into(), |_, w, cx| {
                            hidden(w)?;
                            w.refresh();
                            w.draw(cx).clear(cx);
                            Ok::<_, anyhow::Error>(())
                        })??;
                        shoot(h, &out, &format!("{tag}-{i}"), cx)?;
                        cx.background_executor().timer(std::time::Duration::from_millis(240)).await;
                    }
                    ready(h, cx).await?;
                    let state = shoot(h, &out, &format!("{tag}-ready"), cx)?;
                    if let Some(at) = centre(&state, "disc-station-0", 0) {
                        pointer(h, at.0, at.1, cx)?;
                        for i in 0..5 {
                            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                            shoot(h, &out, &format!("{tag}-fm-{i}"), cx)?;
                        }
                    }
                    return Ok(());
                }
                ready(h, cx).await?;
                pointer(h, 70., 700., cx)?;
                frame(h, cx).await?;
                let first = shoot(h, &out, &format!("{tag}-0"), cx)?;
                for (id, name) in [("legacy-stage-open", "stage"), ("disc-hero-play", "play")] {
                    if let Some(at) = centre(&first, id, 0) {
                        hover_shot(h, &out, &format!("{tag}-0-{name}"), at, cx).await?;
                    }
                }
                for i in 1..=8 {
                    scroll(h, -380., cx).await?;
                    let state = shoot(h, &out, &format!("{tag}-{i}"), cx)?;
                    for (id, name) in [
                        ("disc-station-0", "fm"),
                        ("disc-station-1", "radar"),
                        ("disc-quick-2", "row"),
                        ("disc-card-902", "card"),
                        ("disc-chart-3779629", "chart"),
                    ] {
                        let name = format!("{tag}-{name}");
                        if out.join(format!("{name}.png")).exists() {
                            continue;
                        }
                        if let Some(at) = centre(&state, id, 0) {
                            hover_shot(h, &out, &name, at, cx).await?;
                        }
                    }
                }
                Ok::<_, anyhow::Error>(())
            }
            .await;
            *done.lock().unwrap() = Some(job);
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    ret.lock().unwrap().take().ok_or_else(|| anyhow::anyhow!("incomplete streaming capture"))?
}
