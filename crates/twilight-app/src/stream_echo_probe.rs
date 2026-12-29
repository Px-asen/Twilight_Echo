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

/// The stand-in with a signed-in library: a profile, a liked list, owned and saved playlists,
/// saved albums and artists, and the playlist management methods.
fn library_script() -> String {
    SCRIPT
        .replace(
            "async checkLogin(){return {loggedIn:true,profile:{userId:42,nickname:'暮色听众'}}},",
            "async checkLogin(){return {loggedIn:true,profile:{userId:42,nickname:'暮色听众',avatarUrl:cover(13),signature:'在城市的晚风里收集旋律，也收集散场后的安静。',follows:38,followeds:1264}}},",
        )
        .replace(
            "async fetchUserLibrary(){return {created:[],subscribed:[],playlists:[]}},",
            r"async fetchUserLibrary(){const mine=P.map((name,i)=>({id:900+i,name,cover:cover(i+3),coverSmall:cover(i+3),trackCount:[48,312,96,24,640,158,72,36,210,18,420,64,130,88][i],owned:i<6,creatorName:i<6?'暮色听众':['云上的鲸','听海人','阿夏'][i%3]}));
  return {playlists:mine,likedPlaylist:{id:800,name:'暮色听众喜欢的音乐',cover:cover(0),coverSmall:cover(0),trackCount:1286,owned:true}}},
 async fetchSavedAlbums(){const R=['专辑','EP','Single','专辑','专辑','EP','专辑','Single','专辑','EP','专辑','专辑'];
  return ['夜航','潮汐备忘录','一个人的海','北纬三十度','旧唱片','风的形状','白昼航线','纸月亮','山谷回声','玻璃城','慢车时刻表','冬眠计划'].map((name,i)=>({id:3000+i,name,artist:T[i%T.length][1],cover:cover((i*5+2)%16),releaseType:R[i]}))},
 async fetchSavedArtists(){return ['岛屿列车','夏川','暮色四重奏','林间小路','Neon Bloom','白鸽乐队','程野','苏晚','雾港','玻璃海'].map((name,i)=>({id:7100+i,name,picUrl:cover((i*7+1)%16)}))},
 async fetchArtistTopSongs(){return Array.from({length:30},(_,i)=>track(i,3,2))},
 async fetchArtistAlbums(){return Array.from({length:113},(_,i)=>({id:8100+i,name:T[i%T.length][0]+' · '+(i+1),cover:cover(i),releaseType:i%3?'专辑':'EP'}))},
 async fetchAlbumTracks(){return [track(1,3,2),track(2,3,2)]},
 async fetchArtistPlaylists(){return [lists[0]]},
 async fetchArtistIntro(){return '夏川，独立音乐人。'},
 async fetchArtistFollowState(){return true},
 async fetchIntelligenceList(){return []},
 async createPlaylist(){return {}},
 async deletePlaylist(){return {}},",
        )
}

fn init(dir: &Path, dark: bool, io: &tokio::runtime::Runtime) -> anyhow::Result<Arc<TwilightRuntime>> {
    init_with(dir, dark, SCRIPT, io)
}

fn init_with(dir: &Path, dark: bool, script: &str, io: &tokio::runtime::Runtime) -> anyhow::Result<Arc<TwilightRuntime>> {
    let bundled = dir.join("bundled");
    let plugin = bundled.join("ncm-provider");
    fs::create_dir_all(&plugin)?;
    fs::write(
        plugin.join("plugin.json"),
        json!({"id":PLUGIN,"name":"网易云音乐源","version":"1.0.0","description":"Echo 截图音源","author":"QA","license":"MIT","main":"index.mjs","type":["provider"],"permissions":["network","library:read"],"engines":{"twilightEcho":">=0.20.0"},"apiVersion":4}).to_string(),
    )?;
    fs::write(plugin.join("index.mjs"), script)?;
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
            .filter(|(k, _)| k.starts_with("disc-") || k.starts_with("legacy-") || k.starts_with("stream-") || k.starts_with("ncm-") || k.starts_with("recent-") || k.starts_with("settings-") || k.starts_with("od-"))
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

/// Opens the library page and waits for the home, the saved shelf and the covers.
async fn library_ready(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        app.navigate_page_root("library", true, cx);
    })?;
    for _ in 0..120 {
        frame(h, cx).await?;
        cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
        let state = h.update(cx, |app, _, cx| app.provider_library.read(cx).observed())?;
        if state["provider"] == "ncm" && state["busy"] == false && state["sections"]["savedBusy"] != true {
            for _ in 0..16 {
                frame(h, cx).await?;
            }
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            return frames(h, 8, cx).await;
        }
    }
    let state = h.update(cx, |app, _, cx| app.provider_library.read(cx).observed())?;
    anyhow::bail!("the library never settled: {state}")
}

async fn artist_click(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..40 {
        frame(h, cx).await?;
        let (rect, height) = h.update(cx, |_, w, cx| {
            let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
            (audit.elements.get(id).and_then(|v| v.first().copied()), w.viewport_size().height.as_f32())
        })?;
        if let Some([x, y, width, size]) = rect {
            let mid = y + size / 2.;
            if mid > 44. && mid < height - 92. {
                click_at(h, (x + width / 2., mid), cx)?;
                return frames(h, 6, cx).await;
            }
            scroll(h, (height * 0.5 - mid).clamp(-500., 500.), cx).await?;
        } else {
            cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
        }
    }
    let state = h.update(cx, |v, _, cx| v.provider_library.read(cx).observed())?;
    anyhow::bail!("could not reach {id}: {state}")
}

async fn artist_flow(h: H, out: &Path, tag: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let nova = tag != "lib-artist-classic";
    let check = |name: &str, cx: &mut AsyncApp| -> anyhow::Result<Value> {
        let view = shoot(h, out, &format!("{tag}-{name}"), cx)?;
        let controls = &view["controls"];
        anyhow::ensure!(controls["stream-echo-stage"].is_array() == nova, "{name}: wrong artist header");
        anyhow::ensure!(controls["ncm-stage-follow"].is_array(), "{name}: no follow action");
        Ok(view)
    };
    artist_click(h, "ncm-saved-Artists", cx).await?;
    artist_click(h, "ncm-artist-7101", cx).await?;
    for _ in 0..80 {
        let s = h.update(cx, |app, _, cx| app.provider_library.read(cx).observed())?;
        if s["sections"]["stage"]["rows"] == 113 && s["count"] == 30 { break; }
        cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
        frame(h, cx).await?;
    }
    check("songs", cx)?;
    artist_click(h, "ncm-artist-Albums", cx).await?;
    let top = check("albums", cx)?;
    let last = "ncm-album-8212";
    anyhow::ensure!(top["controls"][last][0][1].as_f64().unwrap_or_default() > 727., "missing long album grid");
    scroll(h, -12000., cx).await?;
    let end = shoot(h, out, &format!("{tag}-end"), cx)?;
    let at = centre(&end, last, 0).ok_or_else(|| anyhow::anyhow!("last album unreachable"))?;
    click_at(h, at, cx)?;
    frames(h, 6, cx).await?;
    h.update(cx, |app, _, cx| app.provider_library.update(cx, |lib, cx| {
        anyhow::ensure!(lib.observed()["sections"]["songs"] == "Album", "nested album did not open");
        anyhow::ensure!(lib.back(cx), "back failed");
        Ok::<_, anyhow::Error>(())
    }))??;
    frames(h, 5, cx).await?;
    let restored = shoot(h, out, &format!("{tag}-back"), cx)?;
    anyhow::ensure!(centre(&restored, last, 0) == Some(at), "album position changed on return");
    scroll(h, 12000., cx).await?;
    artist_click(h, "ncm-artist-Playlists", cx).await?;
    let lists = check("playlists", cx)?;
    anyhow::ensure!(lists["controls"]["ncm-playlist-900"].is_array(), "artist playlist missing");
    artist_click(h, "ncm-playlist-900", cx).await?;
    h.update(cx, |app, _, cx| app.provider_library.update(cx, |lib, cx| {
        anyhow::ensure!(lib.observed()["detail"] == 900, "nested playlist did not open");
        anyhow::ensure!(lib.back(cx), "playlist back failed");
        Ok::<_, anyhow::Error>(())
    }))??;
    frames(h, 5, cx).await?;
    let restored = check("playlists-back", cx)?;
    anyhow::ensure!(restored["controls"]["ncm-playlist-900"].is_array(), "lost artist playlist tab");
    artist_click(h, "ncm-artist-Songs", cx).await?;
    let songs = check("songs-back", cx)?;
    anyhow::ensure!(songs["controls"]["stream-filter"].is_array(), "song toolbar not restored");
    Ok(())
}

async fn library_flow(h: H, out: &Path, tag: &str, motion: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    if motion {
        h.update(cx, |app, _, cx| {
            app.set_active_tool(None, cx);
            app.navigate_page_root("library", true, cx);
        })?;
        let start = std::time::Instant::now();
        for i in 0..16 {
            shoot(h, out, &format!("{tag}-{i}"), cx)?;
            eprintln!("{tag}-{i} at {}ms", start.elapsed().as_millis());
            cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
        }
        for i in 0..4 {
            cx.background_executor().timer(std::time::Duration::from_millis(260)).await;
            fake_playback(h, true, cx)?;
            shoot(h, out, &format!("{tag}-live-{i}"), cx)?;
        }
        return Ok(());
    }
    library_ready(h, cx).await?;
    if tag.starts_with("lib-artist") {
        return artist_flow(h, out, tag, cx).await;
    }
    if tag == "lib-classic" {
        h.update(cx, |app, _, cx| {
            if !app.shell.read(cx).model.menu_open {
                push_event(&app.event_queue, AppEvent::Shell(ShellAction::ToggleMenu));
            }
        })?;
        frames(h, 6, cx).await?;
        scroll(h, -500., cx).await?;
        let all = shoot(h, out, "lib-classic-all", cx)?;
        let filter = centre(&all, "ncm-release-Single", 0).ok_or_else(|| anyhow::anyhow!("missing Single filter"))?;
        click_at(h, filter, cx)?;
        frames(h, 3, cx).await?;
        let saved = shoot(h, out, "lib-classic-singles", cx)?;
        anyhow::ensure!(saved["controls"]["ncm-album-3000"].is_null(), "album filter did not apply");
        let bounds = |key: String| serde_json::from_value::<[f32; 4]>(saved["controls"][key][0].clone());
        for id in [3002, 3007] {
            let [x, y, width, _] = bounds(format!("ncm-album-{id}"))?;
            let [left, top, w, h] = bounds(format!("stream-cover-image-{id}"))?;
            let inset = left - x;
            anyhow::ensure!(
                width >= 130. && (w - h).abs() <= 1. && inset > 0. && (top - y - inset).abs() <= 1.
                    && (x + width - left - w - inset).abs() <= 1.,
                "album {id}: {w}x{h} cover at {inset} in {width}px card"
            );
        }
        return Ok(());
    }
    let first = shoot(h, out, &format!("{tag}-0"), cx)?;
    for (id, name) in [("ncm-liked-card", "sleeve"), ("stream-library-stage", "skyline"), ("ncm-liked-play", "play")] {
        if let Some(at) = centre(&first, id, 0) {
            let at = if name == "skyline" { (at.0 * 0.7, at.1 + 120.) } else { at };
            hover_shot(h, out, &format!("{tag}-{name}"), at, cx).await?;
        }
    }
    if let Some(at) = centre(&first, "stream-library-source", 0) {
        click_at(h, at, cx)?;
        frames(h, 8, cx).await?;
        shoot(h, out, &format!("{tag}-source"), cx)?;
        click_at(h, at, cx)?;
        pointer(h, 70., 700., cx)?;
        frames(h, 4, cx).await?;
    }
    for i in 1..=6 {
        scroll(h, -420., cx).await?;
        cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
        frames(h, 6, cx).await?;
        let state = shoot(h, out, &format!("{tag}-{i}"), cx)?;
        for (id, name) in [("ncm-recent", "tile"), ("stream-card-901", "card"), ("ncm-album-3002", "album"), ("ncm-artist-7101", "artist")] {
            let name = format!("{tag}-{name}");
            if out.join(format!("{name}.png")).exists() {
                continue;
            }
            if let Some(at) = centre(&state, id, 0) {
                hover_shot(h, out, &name, at, cx).await?;
            }
        }
    }
    Ok(())
}

/// A week of listening, clustered the way people actually listen: the commute, lunch, the
/// evening, the odd sleepless night, then a thinning tail of older plays.
fn seed_history(rt: &TwilightRuntime) -> anyhow::Result<usize> {
    const SONGS: [(&str, &str, &str); 24] = [
        ("晚风信笺", "岛屿列车", "夜航"),
        ("雾港", "夏川", "潮汐备忘录"),
        ("玻璃海", "暮色四重奏", "一个人的海"),
        ("夏日留声", "林间小路", "北纬三十度"),
        ("慢车", "Neon Bloom", "慢车时刻表"),
        ("月台", "白鸽乐队", "旧唱片"),
        ("旧城散步", "程野 / 苏晚", "风的形状"),
        ("蓝色时刻", "夏川", "白昼航线"),
        ("雨后初晴", "岛屿列车", "夜航"),
        ("北方来信", "白鸽乐队", "旧唱片"),
        ("海盐汽水", "苏晚", "纸月亮"),
        ("白昼航线", "暮色四重奏", "白昼航线"),
        ("星期四的猫", "林间小路", "山谷回声"),
        ("失眠电台", "Neon Bloom", "玻璃城"),
        ("橘子灯", "程野", "冬眠计划"),
        ("鲸落", "岛屿列车", "一个人的海"),
        ("纸飞机", "苏晚 / 夏川", "纸月亮"),
        ("霓虹以南", "Neon Bloom", "玻璃城"),
        ("山谷回声", "暮色四重奏", "山谷回声"),
        ("第七个春天", "白鸽乐队", "风的形状"),
        ("潮汐备忘录", "夏川", "潮汐备忘录"),
        ("北纬三十度", "林间小路", "北纬三十度"),
        ("冬眠计划", "程野", "冬眠计划"),
        ("夜航", "岛屿列车", "夜航"),
    ];
    let days: [&[(u32, u32)]; 7] = [
        &[(0, 42), (8, 12), (8, 17), (8, 21), (12, 8), (12, 14), (13, 51), (14, 9), (14, 26)],
        &[(7, 55), (8, 3), (8, 9), (12, 30), (18, 40), (19, 5), (21, 30), (21, 36), (22, 50), (23, 40)],
        &[(9, 10), (13, 20), (20, 15), (20, 20), (22, 10)],
        &[(8, 10), (8, 16), (19, 45), (21, 0), (21, 5), (21, 9)],
        &[(1, 20), (10, 30), (15, 45), (16, 0), (22, 30)],
        &[(7, 50), (8, 5), (12, 40), (20, 30)],
        &[(11, 0), (11, 6), (16, 20), (23, 15)],
    ];
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-12T14:30:00+08:00")?;
    let midnight = now.date_naive().and_hms_opt(0, 0, 0).unwrap();
    let mut plays = Vec::new();
    for (back, slots) in days.iter().enumerate() {
        for &(h, m) in slots.iter() {
            let at = midnight - chrono::Duration::days(back as i64) + chrono::Duration::hours(h as i64) + chrono::Duration::minutes(m as i64);
            plays.push(at.and_local_timezone(*now.offset()).unwrap().timestamp_millis());
        }
    }
    for back in [9i64, 12, 20, 35, 60, 400] {
        let at = midnight - chrono::Duration::days(back) + chrono::Duration::hours(20) + chrono::Duration::minutes(back * 7 % 60);
        plays.push(at.and_local_timezone(*now.offset()).unwrap().timestamp_millis());
    }
    plays.sort_unstable_by(|a, b| b.cmp(a));
    let rows: Vec<(String, Value, i64)> = plays
        .iter()
        .enumerate()
        .map(|(i, &ms)| {
            let (title, artist, album) = SONGS[i % SONGS.len()];
            let local = i % 5 == 3;
            let id = if local { format!("local-hist-{i}") } else { format!("ncm:6{:04}", i) };
            let c = format!("cover://sx-{}.png", (i * 7 + 3) % 16);
            let artists: Vec<Value> = artist.split(" / ").enumerate().map(|(j, name)| json!({"id": 7000 + i * 3 + j, "name": name})).collect();
            let row = json!({
                "id": id, "title": title, "artist": artist, "album": album,
                "duration": 150 + (i * 37) % 140, "cover": c, "coverSmall": c,
                "source": if local { "local" } else { "ncm" },
                "artists": artists,
                "format": if local { "FLAC" } else { "MP3" },
            });
            (id, row, ms)
        })
        .collect();
    rt.app().db().write(|tx| {
        for (id, row, ms) in &rows {
            tx.execute(
                "INSERT INTO listening_track_stats(stat_key,track_snapshot_json,last_played_at,updated_at) VALUES(?1,?2,?3,1)",
                (id, row.to_string(), ms),
            )?;
        }
        Ok(())
    })?;
    Ok(rows.len())
}

/// Pretends a song from the seeded history is playing.
fn fake_history_playback(h: H, id: &str, playing: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.shell.update(cx, |s, cx| {
            s.model.playback.track_id = Some(id.into());
            s.model.playback.is_playing = playing;
            s.model.playback.position_sec = 71.;
            s.model.playback.duration_sec = 203.;
            cx.notify();
        });
    })
}

async fn recent_ready(h: H, total: usize, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..160 {
        frame(h, cx).await?;
        cx.background_executor().timer(std::time::Duration::from_millis(25)).await;
        let s = h.update(cx, |v, _, cx| v.provider_library.read(cx).observed())?;
        if s["busy"] == false && s["error"] == "" && s["filtered"] == total {
            for _ in 0..16 {
                frame(h, cx).await?;
            }
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            return frames(h, 8, cx).await;
        }
    }
    let s = h.update(cx, |v, _, cx| v.provider_library.read(cx).observed())?;
    anyhow::bail!("history never settled at {total}: {s}")
}

async fn recent_flow(h: H, out: &Path, tag: &str, total: usize, motion: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        app.navigate_page_root("recent", true, cx);
    })?;
    if motion {
        let start = std::time::Instant::now();
        for i in 0..16 {
            shoot(h, out, &format!("{tag}-{i}"), cx)?;
            eprintln!("{tag}-{i} at {}ms", start.elapsed().as_millis());
            cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
        }
        for i in 0..4 {
            cx.background_executor().timer(std::time::Duration::from_millis(260)).await;
            fake_history_playback(h, "ncm:60000", true, cx)?;
            shoot(h, out, &format!("{tag}-live-{i}"), cx)?;
        }
        return Ok(());
    }
    recent_ready(h, total, cx).await?;
    let first = shoot(h, out, &format!("{tag}-0"), cx)?;
    if let Some(b) = first["controls"]["recent-echo-dial"][0].as_array() {
        // The latest play, 14:26 today, sits on the outer ring just past the bottom.
        let v: Vec<f32> = b.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
        let rr = v[2] / 2.;
        let r = rr * 0.7 - 0.22 * rr * 0.34 / 6.;
        let a = -std::f32::consts::FRAC_PI_2 + (14. * 60. + 26.) / 1440. * std::f32::consts::TAU;
        hover_shot(h, out, &format!("{tag}-dial"), (v[0] + rr + r * a.cos(), v[1] + rr + r * a.sin()), cx).await?;
    }
    for (id, name) in [("recent-echo-cover", "cover"), ("stream-row-0", "row"), ("stream-play-all", "play")] {
        if let Some(at) = centre(&first, id, 0) {
            hover_shot(h, out, &format!("{tag}-{name}"), at, cx).await?;
        }
    }
    if let Some(at) = centre(&first, "recent-echo-day-1", 0) {
        hover_shot(h, out, &format!("{tag}-day"), at, cx).await?;
    }
    for (id, name) in [("ncm-recent-source", "source"), ("ncm-recent-filter", "filter")] {
        if let Some(at) = centre(&first, id, 0) {
            click_at(h, at, cx)?;
            frames(h, 8, cx).await?;
            pointer(h, 640., 60., cx)?;
            frames(h, 3, cx).await?;
            shoot(h, out, &format!("{tag}-{name}"), cx)?;
            // Away from the popup, so the click only dismisses it.
            click_at(h, (640., 60.), cx)?;
            pointer(h, 70., 700., cx)?;
            frames(h, 6, cx).await?;
        }
    }
    fake_history_playback(h, "ncm:60000", true, cx)?;
    frames(h, 4, cx).await?;
    shoot(h, out, &format!("{tag}-playing"), cx)?;
    for i in 1..=4 {
        scroll(h, -380., cx).await?;
        fake_history_playback(h, "ncm:60000", true, cx)?;
        frames(h, 2, cx).await?;
        shoot(h, out, &format!("{tag}-{i}"), cx)?;
    }
    Ok(())
}

/// The middle of an audited control, wherever it is in the window.
fn mid(state: &Value, id: &str) -> Option<(f32, f32)> {
    let b = state["controls"][id].as_array()?.last()?.as_array()?;
    let v: Vec<f32> = b.iter().filter_map(|n| n.as_f64().map(|n| n as f32)).collect();
    (v.len() == 4 && v[2] > 0.).then(|| (v[0] + v[2] / 2., v[1] + v[3] / 2.))
}

async fn glass_flow(h: H, out: &Path, tag: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let enabled = tag.ends_with("-enabled");
    let material = if enabled { twilight_theme::SurfaceMaterial::LiquidGlass } else { twilight_theme::SurfaceMaterial::Standard };
    h.update(cx, |v, _, cx| {
        let theme = cx.global::<twilight_ui::ActiveThemeState>();
        let glass = theme.liquid_glass;
        anyhow::ensure!(theme.surface_material == material, "wrong initial surface");
        anyhow::ensure!(glass.playbar_enabled == enabled && glass.navigation_enabled == enabled
            && glass.settings_navigation_enabled == enabled, "wrong initial optics");
        anyhow::ensure!(v.shell.read(cx).model.liquid_glass_chrome == enabled, "wrong playbar material");
        Ok::<_, anyhow::Error>(())
    })??;
    if !enabled {
        let first = shoot(h, out, tag, cx)?;
        let at = mid(&first, "settings-nav-appearance").ok_or_else(|| anyhow::anyhow!("appearance tab missing"))?;
        click_at(h, at, cx)?;
        frames(h, 10, cx).await?;
        let link = "settings-appearance-glass-link";
        for _ in 0..6 {
            let state = shoot(h, out, &format!("{tag}-link"), cx)?;
            if let Some(at) = centre(&state, link, 0) {
                click_at(h, at, cx)?;
                frames(h, 12, cx).await?;
                shoot(h, out, &format!("{tag}-editor"), cx)?;
                let editor = h.update(cx, |v, _, cx| {
                    let g = v.shared.lock().unwrap();
                    g.nova_studio_shown()
                        && g.nova_studio.as_ref().is_some_and(|studio| {
                            studio.read(cx).section() == crate::nova_studio::Section::LiquidGlass
                        })
                })?;
                anyhow::ensure!(editor, "glass link did not open the Nova liquid glass section");
                return Ok(());
            }
            scroll(h, -320., cx).await?;
        }
        anyhow::bail!("glass link unreachable");
    }
    h.update(cx, |v, w, cx| v.open_welcome(twilight_pages::welcome::WelcomeReason::Replay, w, cx))?;
    cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
    frames(h, 4, cx).await?;
    shoot(h, out, &format!("{tag}-welcome"), cx)?;
    h.update(cx, |v, _, _| {
        anyhow::ensure!(v.welcome_active(), "setup did not open");
        let saved = v.runtime.as_ref().unwrap().app().settings().snapshot();
        anyhow::ensure!(saved.surface_material == material && saved.liquid_glass.playbar_enabled, "setup changed saved optics");
        Ok::<_, anyhow::Error>(())
    })?
}

/// Walks every settings section through its rail, shooting the top of each and one screen
/// further down.
async fn settings_flow(h: H, out: &Path, tag: &str, motion: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |v, _, cx| {
        v.refresh_settings_projection();
        v.set_active_tool(Some(TitleBarTool::Settings), cx);
    })?;
    if tag.starts_with("settings-glass") {
        frames(h, 10, cx).await?;
        return glass_flow(h, out, tag, cx).await;
    }
    if motion {
        let start = std::time::Instant::now();
        for i in 0..10 {
            shoot(h, out, &format!("{tag}-{i}"), cx)?;
            eprintln!("{tag}-{i} at {}ms", start.elapsed().as_millis());
            cx.background_executor().timer(std::time::Duration::from_millis(110)).await;
        }
        let state = shoot(h, out, &format!("{tag}-ready"), cx)?;
        if let Some(at) = mid(&state, "settings-nav-playback") {
            click_at(h, at, cx)?;
            pointer(h, 640., 60., cx)?;
            for i in 0..8 {
                shoot(h, out, &format!("{tag}-switch-{i}"), cx)?;
                cx.background_executor().timer(std::time::Duration::from_millis(90)).await;
            }
        }
        return Ok(());
    }
    frames(h, 20, cx).await?;
    cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
    frames(h, 8, cx).await?;
    let first = shoot(h, out, &format!("{tag}-overview"), cx)?;
    if let Some(at) = mid(&first, "settings-nav-appearance") {
        hover_shot(h, out, &format!("{tag}-nav-hover"), at, cx).await?;
    }
    scroll(h, -420., cx).await?;
    shoot(h, out, &format!("{tag}-overview-1"), cx)?;
    for name in ["general", "appearance", "interface", "lyrics", "playback", "library", "storage", "connections", "hotkeys", "system", "updates"] {
        let state = shoot(h, out, "probe-scratch", cx)?;
        let at = mid(&state, &format!("settings-nav-{name}")).ok_or_else(|| anyhow::anyhow!("no rail entry for {name}"))?;
        click_at(h, at, cx)?;
        pointer(h, 640., 60., cx)?;
        frames(h, 16, cx).await?;
        cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
        frames(h, 6, cx).await?;
        shoot(h, out, &format!("{tag}-{name}"), cx)?;
        scroll(h, -420., cx).await?;
        shoot(h, out, &format!("{tag}-{name}-1"), cx)?;
    }
    let _ = fs::remove_file(out.join("probe-scratch.png"));
    let _ = fs::remove_file(out.join("probe-scratch.json"));
    Ok(())
}

/// The stand-in for the landing page: two more sources to choose from, and the ways a source can
/// fail to bring anything.
fn dash_script(stage: &str) -> String {
    let more = r"for(const [id,name,color] of [['ytm','YouTube Music','#ff0033'],['qq','QQ 音乐','#31c27c']])await ctx.twilight.providers.register({id,name,capabilities:['search'],ui:{icon:'pi pi-cloud',color},
 async checkLogin(){return {loggedIn:false}},async searchSongs(){return {tracks:[],total:0}}});
 await ctx.twilight.providers.register({id:'ncm',";
    let mut script = SCRIPT.replace("await ctx.twilight.providers.register({id:'ncm',", more);
    let songs = "async fetchRecommendSongs(){return ";
    if stage.contains("-login") {
        script = script.replace("return {loggedIn:true,profile:{userId:42,nickname:'暮色听众'}}", "return {loggedIn:false}");
    } else if stage.contains("-loading") {
        script = script.replace(songs, "async fetchRecommendSongs(){await new Promise(()=>{});return ");
    } else if stage.contains("-error") {
        script = script
            .replace(songs, "async fetchRecommendSongs(){throw new Error('网络连接超时，请检查网络后重试');return ")
            .replace("async fetchRecommendPlaylists(){return lists}", "async fetchRecommendPlaylists(){throw new Error('网络连接超时，请检查网络后重试')}")
            .replace("async fetchDiscoveryPlaylists(){", "async fetchDiscoveryPlaylists(){throw new Error('网络连接超时，请检查网络后重试');");
    } else if stage.contains("-en") {
        script = script
            .replace("['晚风信笺','岛屿列车']", "['Letters on the Wind','Island Line']")
            .replace("['雾港','夏川']", "['Harbour','Natsukawa']")
            .replace("['旧城散步','程野 / 苏晚']", "['Walking Home Through the Old Town (Live at Union Chapel)','Cheng Ye / Su Wan']");
    }
    script
}

/// Pretends a song shown on the landing page is playing.
fn fake_dash_playback(h: H, id: Option<&str>, playing: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.local_pages.update(cx, |p, cx| {
            p.model.active_track_id = id.map(Into::into);
            p.model.playback.is_playing = playing;
            p.model.playback.position_sec = 71.;
            p.model.playback.duration_sec = 203.;
            cx.notify();
        });
    })
}

async fn dash_flow(h: H, out: &Path, tag: &str, motion: bool, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |app, _, cx| {
        app.set_active_tool(None, cx);
        app.navigate_page_root("local-home", false, cx);
    })?;
    let clock = std::time::Instant::now();
    if motion {
        for i in 0..18 {
            shoot(h, out, &format!("{tag}-{i:02}"), cx)?;
            eprintln!("{tag}-{i:02} at {}ms", clock.elapsed().as_millis());
            cx.background_executor().timer(std::time::Duration::from_millis(if i < 12 { 60 } else { 160 })).await;
        }
        fake_dash_playback(h, None, false, cx)?;
        cx.background_executor().timer(std::time::Duration::from_millis(1800)).await;
        let state = shoot(h, out, &format!("{tag}-ready"), cx)?;
        // Turning the stage to the next song.
        if let Some(at) = mid(&state, "od-next") {
            click_at(h, at, cx)?;
            for i in 0..10 {
                shoot(h, out, &format!("{tag}-turn-{i:02}"), cx)?;
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            }
        }
        fake_dash_playback(h, Some("ncm:50008"), true, cx)?;
        for i in 0..4 {
            shoot(h, out, &format!("{tag}-live-{i}"), cx)?;
            cx.background_executor().timer(std::time::Duration::from_millis(220)).await;
        }
        let mut cost = Vec::new();
        for _ in 0..90 {
            cx.background_executor().timer(std::time::Duration::from_millis(12)).await;
            cost.push(cx.update_window(h.into(), |_, w, cx| {
                w.refresh();
                let at = std::time::Instant::now();
                w.draw(cx).clear(cx);
                at.elapsed().as_secs_f32() * 1000.
            })?);
        }
        cost.sort_by(f32::total_cmp);
        eprintln!("{tag} frame ms: median {:.2}, p95 {:.2}, worst {:.2}", cost[45], cost[85], cost[89]);
        for part in ["lists", "songs"] {
            scroll(h, -620., cx).await?;
            for i in 0..8 {
                shoot(h, out, &format!("{tag}-{part}-{i}"), cx)?;
                cx.background_executor().timer(std::time::Duration::from_millis(130)).await;
            }
        }        return Ok(());
    }
    for _ in 0..60 {
        frame(h, cx).await?;
        cx.background_executor().timer(std::time::Duration::from_millis(30)).await;
    }
    pointer(h, 70., 700., cx)?;
    frames(h, 4, cx).await?;
    let first = shoot(h, out, &format!("{tag}-0"), cx)?;
    fake_dash_playback(h, None, false, cx)?;
    frames(h, 12, cx).await?;
    let first = shoot(h, out, &format!("{tag}-idle"), cx)?;
    if let Some(at) = mid(&first, "od-next") {
        click_at(h, at, cx)?;
        frames(h, 6, cx).await?;
        shoot(h, out, &format!("{tag}-next"), cx)?;
    }    if tag.ends_with("-login") || tag.ends_with("-loading") || tag.ends_with("-error") || tag.ends_with("-none") {
        scroll(h, -600., cx).await?;
        shoot(h, out, &format!("{tag}-1"), cx)?;
        return Ok(());
    }
    if let Some(at) = mid(&first, "od-picker") {
        click_at(h, at, cx)?;
        frames(h, 6, cx).await?;
        let open = shoot(h, out, &format!("{tag}-picker"), cx)?;
        anyhow::ensure!(open["controls"]["od-select-ytm"].is_array(), "no source menu");
        click_at(h, (400., 420.), cx)?;
        frames(h, 4, cx).await?;
    }
    fake_dash_playback(h, Some(if tag.ends_with("-dark") { "ncm:60002" } else { "ncm:50003" }), true, cx)?;
    frames(h, 3, cx).await?;
    pointer(h, 70., 700., cx)?;
    shoot(h, out, &format!("{tag}-playing"), cx)?;
    for i in 1..=7 {
        scroll(h, -380., cx).await?;
        frames(h, 3, cx).await?;
        let state = shoot(h, out, &format!("{tag}-{i}"), cx)?;
        for (id, name) in [("od-song-7", "song"), ("od-recent-2", "recent"), ("od-list-3", "list"), ("od-disc", "disc"), ("od-radio", "door")] {
            let name = format!("{tag}-{name}");
            if out.join(format!("{name}.png")).exists() {
                continue;
            }
            if let Some(at) = centre(&state, id, 0) {
                hover_shot(h, out, &name, at, cx).await?;
            }
        }
    }
    Ok(())
}

pub(super) fn run(out: PathBuf, stage: &str) -> anyhow::Result<()> {
    // As with the song list, unoptimised discovery renders exceed the example's 1 MiB stack.
    let stage = stage.to_owned();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || capture(out, &stage))?
        .join()
        .map_err(|_| anyhow::anyhow!("stream capture panicked"))?
}

fn capture(out: PathBuf, stage: &str) -> anyhow::Result<()> {
    let list = stage.starts_with("stream-list");
    let library = stage.starts_with("stream-lib-") || stage == "stream-lib";
    let recent = stage.starts_with("stream-recent");
    let settings = stage.starts_with("stream-settings");
    let dash = stage.starts_with("stream-dash");
    let dark = stage.ends_with("-dark");
    let motion = stage.ends_with("-motion");
    let size = if stage.ends_with("-narrow") { (820., 760.) } else if stage.ends_with("-wide") { (1440., 860.) } else { (1264., 727.) };
    fs::create_dir_all(&out)?;
    let dir = tempfile::tempdir_in(&out)?;
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", dir.path());
        std::env::set_var("TWILIGHT_GPUI_VISUAL_DATE", "2026-12-12T14:30:00+08:00");
        if stage == "stream-lib-classic" {
            std::env::set_var("TWILIGHT_GPUI_LEGACY_SONG_LISTS", "1");
        }
        if motion {
            std::env::remove_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS");
        } else {
            std::env::set_var("TWILIGHT_GPUI_VISUAL_FRAME_SECONDS", "0");
        }
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE);
    }
    let io = tokio::runtime::Runtime::new()?;
    let rt = if library || recent || settings {
        init_with(dir.path(), dark, &library_script(), &io)?
    } else if dash {
        init_with(dir.path(), dark, &dash_script(stage), &io)?
    } else {
        init(dir.path(), dark, &io)?
    };
    if dash {
        rt.app().update_settings(|s| {
            s.home_page_mode = twilight_core::HomePageMode::Streaming;
            s.frontend_edition = twilight_core::FrontendEdition::Nova;
            if stage.contains("-en") {
                s.language = twilight_core::LanguagePreference::EnUs;
            }
        })?;
        if stage.contains("-none") {
            io.block_on(rt.set_plugin_enabled(PLUGIN, false))?;
        }
    }
    if stage.starts_with("stream-lib-artist") {
        rt.app().update_settings(|s| s.frontend_edition = if stage.ends_with("-classic") {
            twilight_core::FrontendEdition::Classic
        } else {
            twilight_core::FrontendEdition::Nova
        })?;
    }
    if stage == "stream-settings-glass-enabled" {
        rt.app().update_settings(|s| {
            s.surface_material = twilight_theme::SurfaceMaterial::LiquidGlass;
            s.liquid_glass.playbar_enabled = true;
            s.liquid_glass.navigation_enabled = true;
            s.liquid_glass.settings_navigation_enabled = true;
        })?;
    }
    let bare = ["-login", "-loading", "-error", "-none"].iter().any(|s| stage.contains(s));
    let seeded = if recent || dash && !bare { seed_history(&rt)? } else { 0 };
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
                if library {
                    pointer(h, 70., 700., cx)?;
                    let result = library_flow(h, &out, &tag, motion, cx).await;
                    cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move { rt.shutdown_async().await })).await??;
                    h.update(cx, |v, w, _| { v.runtime = None; w.remove_window(); })?;
                    return result;
                }
                if recent {
                    pointer(h, 70., 700., cx)?;
                    return recent_flow(h, &out, &tag, seeded, motion, cx).await;
                }
                if dash {
                    pointer(h, 70., 700., cx)?;
                    let result = dash_flow(h, &out, &tag, motion, cx).await;
                    if !tag.contains("-loading") {
                        cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move { rt.shutdown_async().await })).await??;
                    }
                    h.update(cx, |v, w, _| { v.runtime = None; w.remove_window(); })?;
                    return result;
                }
                if settings {
                    pointer(h, 640., 60., cx)?;
                    let result = settings_flow(h, &out, &tag, motion, cx).await;
                    cx.update(|cx| gpui_tokio::Tokio::spawn(cx, async move { rt.shutdown_async().await })).await??;
                    h.update(cx, |v, w, _| { v.runtime = None; w.remove_window(); })?;
                    return result;
                }
                if tag.starts_with("discover-") {
                    pointer(h, 70., 700., cx)?;
                    h.update(cx, |app, _, cx| app.navigate_page_root("discover", false, cx))?;
                    for _ in 0..40 {
                        frame(h, cx).await?;
                        let page = h.update(cx, |app, _, cx| app.discovery_pages.read(cx).observed())?;
                        if page["busy"] == false && page["items"] == 14 {
                            frames(h, 12, cx).await?;
                            let state = shoot(h, &out, &tag, cx)?;
                            let at = centre(&state, "disc-card-900", 0)
                                .ok_or_else(|| anyhow::anyhow!("missing discovery spotlight: {page}"))?;
                            return hover_shot(h, &out, &format!("{tag}-hover"), at, cx).await;
                        }
                    }
                    anyhow::bail!("discovery playlists never settled");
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
