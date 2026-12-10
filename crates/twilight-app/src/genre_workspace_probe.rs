//! Real hidden HWND, two live surfaces, SQLite-backed pager and scope-checked mutations.
use super::lyrics_settings_probe::{click, frame, hidden, key};
use super::*;
use gpui::{AsyncApp, WindowHandle};
use serde_json::{Value, json};
use twilight_core::twilight_db::{self, genre_store};
type H = WindowHandle<TwilightDesktopApp>;
fn seed(db: &twilight_db::TwilightDb) -> anyhow::Result<()> {
    let seed: Value = serde_json::from_str(include_str!(
        "../../../scripts/fixtures/genre-panel-data.json"
    ))?;
    for row in seed["genres"].as_array().unwrap() {
        let rev = twilight_db::library::get_browse_revision(db, "genres")?;
        genre_store::workspace_edit(
            db,
            &json!({"action":"create","revision":rev,"name":row[0],"nameEn":row[1],"parentId":null}),
        )?;
    }
    db.write(|tx|{for r in seed["evidence"].as_array().unwrap(){tx.execute("INSERT INTO music_genre_evidence VALUES('collection',?1,?2,?3,'source','fixture','{}',?4)",[r[0].as_str().unwrap(),r[1].as_str().unwrap(),r[2].as_str().unwrap(),&r[3].to_string()])?;}Ok(())})?;
    Ok(())
}
fn state(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    h.update(cx, |v, _, cx| {
        Ok::<_, anyhow::Error>(serde_json::to_value(
            &v.local_pages
                .read(cx)
                .genre_workspace
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("editor not attached"))?
                .read(cx)
                .state,
        )?)
    })?
}
async fn settled(h: H, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    for _ in 0..45 {
        frame(h, cx).await?;
        let s = state(h, cx)?;
        if s["busy"] == false && s["saving"] == false {
            return Ok(s);
        }
    }
    anyhow::bail!("workspace did not settle")
}
pub(super) async fn bring(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..16 {
        let ready = cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            let b = cx
                .global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|b| b.first())
                .copied()
                .ok_or_else(|| anyhow::anyhow!("not rendered: {id}"))?;
            let y = b[1] + b[3] / 2.;
            let height = w.viewport_size().height.as_f32();
            if y > 75. && y < height - 100. {
                return Ok::<_, anyhow::Error>(true);
            }
            let pos = gpui::point(px(b[0].clamp(380., 950.)), px(380.));
            w.dispatch_event(
                gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: pos,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: pos,
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px((height / 2. - y).clamp(-600., 600.)),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok(false)
        })??;
        if ready {
            return Ok(());
        }
        frame(h, cx).await?;
    }
    anyhow::bail!("could not reveal {id}")
}
async fn show_bottom(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx
            .global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|rows| rows.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
        let delta = w.viewport_size().height.as_f32() - 98. - b[1] - b[3];
        if delta < 0. {
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(800.), px(440.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                    ..Default::default()
                }),
                cx,
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
async fn press(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<Value> {
    bring(h, id, cx).await?;
    click(h, id, cx)?;
    settled(h, cx).await
}
pub(super) async fn text(h: H, id: &str, value: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    bring(h, id, cx).await?;
    click(h, id, cx)?;
    frame(h, cx).await?;
    key(h, "ctrl-a", cx)?;
    cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let mut key = gpui::Keystroke::parse("a")?;
        key.key_char = Some(value.to_owned());
        w.dispatch_keystroke(key, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    frame(h, cx).await
}
fn snap(h: H, cx: &mut AsyncApp, out: &std::path::Path, name: &str) -> anyhow::Result<()> {
    h.update(cx,|v,w,cx|{hidden(w)?;w.render_to_image()?.save(out.join(format!("gpui-{name}.png")))?;fs::write(out.join(format!("native-{name}.json")),serde_json::to_vec_pretty(&json!({"hidden":true,"workspace":if v.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::LibraryInbox){&v.dialogs_host.read(cx).genre_workspace.as_ref().unwrap().read(cx).state}else{&v.local_pages.read(cx).genre_workspace.as_ref().unwrap().read(cx).state},"elements":cx.global::<twilight_ui::audit::NativeUiAudit>().elements}))?)?;Ok::<_,anyhow::Error>(())})??;
    Ok(())
}
fn lookup(s: &Value, name: &str) -> anyhow::Result<String> {
    s["pages"]["tree"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["name"] == name)
        .and_then(|r| r["id"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| anyhow::anyhow!("missing node {name}: {}", s["pages"]["tree"]))
}
pub fn run(out: PathBuf) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let profile = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(&out)?
        .keep();
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &profile);
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_UNAWARE,
        );
    }
    let result = Arc::new(Mutex::new(None));
    let finished = result.clone();
    gpui_platform::application().run(move|cx|{gpui_tokio::init(cx);crate::fonts::register_bundled_fonts(cx).expect("fonts");cx.set_quit_mode(gpui::QuitMode::Explicit);cx.set_global(twilight_ui::audit::NativeUiAudit::default());
 cx.spawn(async move|cx|{let job=async{
  let cfg=||twilight_core::TwilightRuntimeConfig::isolated(&profile,None);let rt=TwilightRuntime::new(cfg())?;
  rt.app().update_settings(|s|{s.onboarding_completed=true;s.watch_library=false;s.smtc_enabled=false;s.online_lyrics_fallback=false;})?;let db=rt.app().db().clone();seed(&db)?;
  let h=cx.update(|cx|{let mut o=main_window_options(cx);o.show=false;o.focus=false;o.window_bounds=Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(gpui::point(px(0.),px(0.)),gpui::size(px(1280.),px(900.)))));cx.open_window_sync(o,|w,cx|cx.new(|cx|{let mut v=TwilightDesktopApp::new(None,w,cx);v.runtime=Some(rt.clone());v.navigate_to_page("genres",cx);v}))})?;
  frame(h,cx).await?;press(h,"genre-workspace-hierarchy",cx).await?;snap(h,cx,&out,"closed")?;
  let s=press(h,"genre-workspace-toggle",cx).await?;anyhow::ensure!(s["pages"]["tree"]["total"].as_i64().unwrap_or(0)>20,"{}",s["error"]);snap(h,cx,&out,"open")?;
  let s=press(h,"genre-tree-next",cx).await?;anyhow::ensure!(s["tree_offset"]==20);bring(h,"genre-tree-prev",cx).await?;snap(h,cx,&out,"paged")?;press(h,"genre-tree-prev",cx).await?;
  let s=press(h,"genre-raw-next",cx).await?;anyhow::ensure!(s["raw_offset"]==20);press(h,"genre-raw-prev",cx).await?;
  text(h,"genre-tree-search","Jazz",cx).await?;press(h,"genre-tree-find",cx).await?;text(h,"genre-raw-search","Night Jazz",cx).await?;let s=press(h,"genre-raw-find",cx).await?;anyhow::ensure!(s["pages"]["unmapped"]["total"]==2,"{}",s);
  let local=s["pages"]["unmapped"]["items"].as_array().unwrap().iter().position(|r|r["provider"]=="local").unwrap();
  press(h,&format!("genre-raw-{local}"),cx).await?;let s=press(h,"genre-target-genre:jazz",cx).await?;anyhow::ensure!(s["target"]["id"]=="genre:jazz");show_bottom(h,"genre-map",cx).await?;snap(h,cx,&out,"mapping")?;
  let s=press(h,"genre-map",cx).await?;anyhow::ensure!(s["pages"]["unmapped"]["total"]==1&&s["pages"]["unmapped"]["items"][0]["provider"]=="qq");
  press(h,"genre-raw-0",cx).await?;press(h,"genre-ignore",cx).await?;let s=press(h,"genre-raw-ignored",cx).await?;anyhow::ensure!(s["pages"]["unmapped"]["items"][0]["ignored"]==true);press(h,"genre-raw-0",cx).await?;snap(h,cx,&out,"ignored")?;press(h,"genre-ignore",cx).await?;
  press(h,"genre-raw-0",cx).await?;press(h,"genre-create-map",cx).await?;text(h,"genre-workspace-name","月夜爵士",cx).await?;text(h,"genre-workspace-name-en","Moonlit Jazz",cx).await?;
  press(h,"genre-workspace-override-parent",cx).await?;bring(h,"genre-parent-genre:jazz",cx).await?;snap(h,cx,&out,"picking")?;press(h,"genre-parent-genre:jazz",cx).await?;let s=press(h,"genre-save",cx).await?;anyhow::ensure!(s["draft"].is_null(),"{}",s["error"]);
  text(h,"genre-tree-search","Moonlit Jazz",cx).await?;let s=press(h,"genre-tree-find",cx).await?;let id=lookup(&s,"月夜爵士")?;press(h,&format!("genre-node-{id}"),cx).await?;snap(h,cx,&out,"edit")?;
  press(h,"genre-workspace-override-parent",cx).await?;let s=press(h,&format!("genre-parent-{id}"),cx).await?;anyhow::ensure!(s["draft"]["parent"]=="genre:jazz"&&s["picking"]==true,"self parent accepted");
  text(h,"genre-workspace-name","深夜爵士",cx).await?;press(h,"genre-parent-none",cx).await?;let s=press(h,"genre-save",cx).await?;anyhow::ensure!(s["draft"].is_null());press(h,&format!("genre-node-{id}"),cx).await?;text(h,"genre-workspace-name","保留的草稿",cx).await?;
  genre_store::workspace_edit(&db,&json!({"action":"create","revision":twilight_db::library::get_browse_revision(&db,"genres")?,"name":"新分类","nameEn":"New category"}))?;
  for _ in 0..12{if settled(h,cx).await?["blocked"]==true{break}}let s=state(h,cx)?;anyhow::ensure!(s["blocked"]==true&&s["draft"]["name"]=="保留的草稿");bring(h,"genre-workspace-refresh",cx).await?;snap(h,cx,&out,"stale")?;press(h,"genre-workspace-refresh",cx).await?;press(h,"genre-cancel",cx).await?;
  text(h,"genre-tree-search","Jazz",cx).await?;press(h,"genre-tree-find",cx).await?;let s=press(h,"genre-down-genre:jazz",cx).await?;anyhow::ensure!(s["crumbs"][0][0]=="genre:jazz");snap(h,cx,&out,"children")?;
  press(h,"genre-root",cx).await?;
  h.update(cx,|v,_,cx|{v.dialogs_host.update(cx,|dh,cx|{dh.model.active_dialog=Some(DialogKind::LibraryInbox);dh.model.maintenance.active_section="files".into();cx.notify();});v.sync_shell_chrome(cx);cx.notify();})?;frame(h,cx).await?;
  click(h,"library-inbox-tab-genres",cx)?;frame(h,cx).await?;click(h,"inbox-genre-workspace-toggle",cx)?;frame(h,cx).await?;anyhow::ensure!(h.update(cx,|v,_,cx|v.dialogs_host.read(cx).genre_workspace.as_ref().unwrap().read(cx).state.ready())?);snap(h,cx,&out,"inbox")?;
  h.update(cx,|v,_,cx|v.handle_dialog_action(DialogsAction::DismissModal,cx))?;frame(h,cx).await?;
  press(h,"genre-workspace-hierarchy",cx).await?;press(h,"genres-new-btn",cx).await?;text(h,"genre-custom-input","Night Shelf",cx).await?;key(h,"enter",cx)?;frame(h,cx).await?;
  anyhow::ensure!(h.update(cx,|v,_,cx|v.local_pages.read(cx).custom_genres.iter().any(|n|n=="Night Shelf"))?);
  snap(h,cx,&out,"custom")?;
  h.update(cx,|_,w,_|w.remove_window())?;drop(db);drop(rt);let second=TwilightRuntime::new(cfg())?;let read=genre_store::workspace_read(second.app().db(),&json!({"search":"Moonlit Jazz"}),&json!({"search":"Night Jazz","includeIgnored":true}))?;
  anyhow::ensure!(read["tree"]["items"][0]["name"]=="深夜爵士"&&read["tree"]["items"][0]["parentId"].is_null()&&read["unmapped"]["total"]==0);
  let aliases=second.app().db().read(|c|{let mut st=c.prepare("SELECT provider,genre_id FROM music_genre_scoped_aliases WHERE normalized='night jazz' ORDER BY provider")?;Ok(st.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<Result<Vec<_>,_>>()?)})?;
  anyhow::ensure!(aliases.len()==2&&aliases[0]==("local".into(),"genre:jazz".into())&&aliases[1]==("qq".into(),id.clone()));
  let shelf=twilight_db::personal::get_app_kv_domain(second.app().db(),"twilight-echo:user-custom-genres:v1")?.unwrap().1;anyhow::ensure!(shelf.contains("Night Shelf"));
  fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"passed":true,"hidden":true,"profile":profile,"providerAliases":aliases,"customShelf":shelf,"reopened":read}))?)?;
  Ok::<_,anyhow::Error>(())}.await;*finished.lock().unwrap()=Some(job);cx.update(|cx|cx.quit());}).detach();});
    result
        .lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("probe incomplete"))?
}
