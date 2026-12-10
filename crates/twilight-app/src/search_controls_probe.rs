//! Runs the default player's Search controls with a fresh, plugin-free catalog.
#[path = "search_detail_probe.rs"]
mod detail;
pub use detail::run as run_detail;
use super::*;
use crate::desktop_session::SessionContext;
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
type H = WindowHandle<TwilightDesktopApp>;
async fn settle(c: &mut AsyncApp, ms: u64) {
    c.background_executor()
        .timer(Duration::from_millis(ms))
        .await
}
fn draw(h: H, c: &mut AsyncApp) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    })?;
    Ok(())
}
fn clock(c: &mut AsyncApp, ms: u64) {
    c.update(|cx| { cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert("control-transition-clock-ms".into(),ms.to_string()); });
}
fn rect(h: H, id: &str, c: &mut AsyncApp) -> anyhow::Result<[f32; 4]> {
    draw(h, c)?;
    c.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(id)
            .and_then(|s| s.first())
            .copied()
            .ok_or_else(|| anyhow::anyhow!("missing {id}"))
    })
}
fn pointer(h: H, id: &str, click: bool, c: &mut AsyncApp) -> anyhow::Result<()> {
    let [x, y, w, ht] = rect(h, id, c)?;
    let p = point(px(x + w * 0.5), px(y + ht * 0.5));
    if click {
        return super::drawer_motion_probe::input(h, p, c);
    }
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: p,
                ..Default::default()
            }),
            cx,
        );
    })?;
    Ok(())
}
fn key(h: H, k: &'static str, c: &mut AsyncApp) -> anyhow::Result<()> {
    let k = Keystroke::parse(k)?;
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_keystroke(k.clone(), cx);
        w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), cx);
    })?;
    Ok(())
}
fn info(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(c,|a,w,cx|{
    let m=&a.shared.lock().unwrap().streaming;
    let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
    json!({"open":m.search_status.source_open,"source":m.search_source_filter,"kind":format!("{:?}",m.search_kind),
     "available":m.search_status.sources,"focus":audit.values.get("search-source-focus"),"scale":w.scale_factor(),"input":audit.elements.get("native-search-input"),
     "controls":audit.values.iter().filter(|(k,_)|k.contains(":search-transition-")).map(|(k,v)|(k.split(":search-transition-").last().unwrap().to_string(),serde_json::from_str::<Value>(v).unwrap())).collect::<std::collections::BTreeMap<_,_>>(),
     "bounds":audit.elements.iter().filter(|(k,_)|k.starts_with("native-search-kind-")||k.starts_with("search-source-")).collect::<std::collections::BTreeMap<_,_>>()})
})?)
}
async fn expect(
    h: H,
    c: &mut AsyncApp,
    label: &str,
    f: impl Fn(&Value) -> bool,
) -> anyhow::Result<()> {
    for _ in 0..65 {
        draw(h, c)?;
        if f(&info(h, c)?) {
            return Ok(());
        }
        settle(c, 50).await
    }
    anyhow::bail!("{label}: {}", info(h, c)?)
}
fn snap(h: H, c: &mut AsyncApp, out: &Path, id: &str) -> anyhow::Result<()> {
    draw(h, c)?;
    c.update_window(h.into(), |_, w, _| {
        w.render_to_image()?
            .save(out.join(format!("{id}.png")))
            .map_err(anyhow::Error::from)
    })??;
    fs::write(
        out.join(format!("{id}.json")),
        serde_json::to_vec_pretty(&info(h, c)?)?,
    )?;
    Ok(())
}
async fn desktop_snap(h: H, c: &mut AsyncApp, out: &Path, id: &str) -> anyhow::Result<()> {
    let raw = c.update_window(h.into(), |_, w, _| crate::capture::extract_window_hwnd(w).unwrap().0 as usize)?;
    let path = out.join(format!("{id}-desktop.png"));
    c.background_executor().spawn(async move {
        use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext};
        let hwnd = windows::Win32::Foundation::HWND(raw as *mut _);
        let previous = unsafe { SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)) };
        let result = crate::capture::capture_client_to_png(hwnd, &path);
        unsafe { SetThreadDpiAwarenessContext(previous); }
        result
    }).await?;
    Ok(())
}
async fn palette_feedback(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    let mut receipt=vec![];
    for pref in ["full","reduced","off"] {
        h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(super::appearance_controller::Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetMotionPreference(pref.into())))))?;
        settle(c,180).await;
        pointer(h,"native-search-input",true,c)?;key(h,"ctrl-k",c)?;settle(c,180).await;
        let [x,y,width,height]=rect(h,"cmd-hit-page:zones",c)?;
        let at=point(px(x+width/2.),px(y+height/2.));
        c.update_window(h.into(),|_,w,cx|{
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:at,..Default::default()}),cx);
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent{position:at,button:MouseButton::Left,click_count:1,..Default::default()}),cx);
        })?;
        draw(h,c)?;settle(c,45).await;draw(h,c)?;
        let state=|c:&mut AsyncApp|c.update(|cx|serde_json::from_str::<Value>(&cx.global::<twilight_ui::audit::NativeUiAudit>().values["cmd-press-cmd-hit-page:zones"]).unwrap());
        let middle=state(c);
        anyhow::ensure!((middle["duration"].as_f64().unwrap()-match pref{"full"=>0.16,"reduced"=>0.12,_=>0.}).abs()<0.001,"palette press tier: {middle}");
        anyhow::ensure!(middle["pressed"]==true && middle["opacity"].as_f64().unwrap()<0.999,"palette has no press feedback: {middle}");
        snap(h,c,out,&format!("palette-press-{pref}-mid"))?;
        settle(c,180).await;draw(h,c)?;let held=state(c);
        anyhow::ensure!((held["opacity"].as_f64().unwrap()-0.8).abs()<0.001,"palette held: {held}");
        snap(h,c,out,&format!("palette-press-{pref}-held"))?;
        let [x,y,width,height]=rect(h,"cmd-hit-undo-queue",c)?;
        let away=point(px(x+width/2.),px(y+height/2.));
        c.update_window(h.into(),|_,w,cx|{
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent{position:away,..Default::default()}),cx);
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent{position:away,button:MouseButton::Left,click_count:1,..Default::default()}),cx);
        })?;
        draw(h,c)?;settle(c,200).await;draw(h,c)?;let released=state(c);
        anyhow::ensure!(released["pressed"]==false&&(released["opacity"].as_f64().unwrap()-1.).abs()<0.001,"palette release: {released}");
        let open=h.update(c,|a,_,cx|a.dialogs_host.read(cx).model.active_dialog==Some(DialogKind::CommandPalette))?;
        anyhow::ensure!(open,"releasing on another row executed a command");
        receipt.push(json!({"preference":pref,"middle":middle,"held":held,"released":released}));
        key(h,"escape",c)?;settle(c,150).await;
    }
    fs::write(out.join("palette-press-result.json"),serde_json::to_vec_pretty(&receipt)?)?;
    h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(super::appearance_controller::Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetMotionPreference("full".into())))))?;
    settle(c,160).await;
    Ok(())
}
async fn palette(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    palette_feedback(h,c,out).await?;
    palette_composition(h,c,out).await?;
    pointer(h, "native-search-input", true, c)?;
    settle(c, 100).await;
    let opener = c
        .update_window(h.into(), |_, w, cx| w.focused(cx))?
        .ok_or_else(|| anyhow::anyhow!("search input not focused"))?;
    let mut states = vec![];
    let check = |h: H, c: &mut AsyncApp| {
        h.update(c,|a,w,cx|{let host=a.dialogs_host.read(cx);let m=&host.model.command_palette;json!({"open":host.model.active_dialog==Some(DialogKind::CommandPalette),"page":a.shell.read(cx).model.active_page_id,"zones":a.shell.read(cx).model.active_tool==Some(TitleBarTool::Zones),"openerFocused":opener.is_focused(w),"searchFocus":cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("native-input-focus:cmd-search"),"selected":m.selected,"selectedId":m.rows.get(m.selected).map(|r|&r.id)})})
    };
    key(h, "ctrl-k", c)?;
    settle(c, 260).await;
    draw(h, c)?;
    let opened = check(h, c)?;fs::write(out.join("palette-state-open.json"),opened.to_string())?;
    anyhow::ensure!(opened["open"] == true, "palette shortcut: {opened}");
    states.push(opened);
    snap(h, c, out, "palette-open")?;
    desktop_snap(h,c,out,"palette-open").await?;
    let [x, y, w, t] = rect(h, "cmd-hit-page:zones", c)?;
    let start = point(px(x + w / 2.), px(y + t / 2.));
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: start,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: start,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    settle(c, 100).await;
    let down = check(h, c)?;
    fs::write(out.join("palette-state-down.json"),down.to_string())?;
    anyhow::ensure!(
        down["open"] == true && down["page"] == "search" && down["zones"] == false,
        "row ran on press: {down}"
    );
    anyhow::ensure!(down["searchFocus"].as_str().is_some_and(|s| s.contains("\"focused\":true")), "row press lost input focus: {down}");
    states.push(down);
    let away = point(px(15.), px(20.));
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: away,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: away,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    settle(c, 120).await;
    let cancelled = check(h, c)?;fs::write(out.join("palette-state-cancel.json"),cancelled.to_string())?;
    anyhow::ensure!(
        cancelled["page"] == "search" && cancelled["open"] == false && cancelled["zones"] == false,
        "drag-away should dismiss without running: {cancelled}"
    );
    states.push(cancelled.clone());
    if cancelled["open"] != true {
        pointer(h, "native-search-input", true, c)?;
        key(h, "ctrl-k", c)?;
        settle(c, 180).await;
    }
    let enabled=h.update(c,|a,_,cx|{
        let host=a.dialogs_host.read(cx);
        host.model.command_palette.rows.iter().enumerate().filter(|(_,r)|r.disabled.is_none())
          .map(|(i,r)|(i,r.id.clone())).collect::<Vec<_>>()
    })?;
    let current=check(h,c)?;
    let at=enabled.iter().position(|(_,id)|current["selectedId"].as_str()==Some(id.as_str()))
        .ok_or_else(||anyhow::anyhow!("no enabled selection: {current}"))?;
    let mut scrolled=false;
    for step in 1..=enabled.len() {
        let (index,id)=&enabled[(at+step)%enabled.len()];
        key(h,"down",c)?;settle(c,70).await;draw(h,c)?;
        let state=check(h,c)?;
        fs::write(out.join(format!("palette-arrow-{step}.json")),state.to_string())?;
        anyhow::ensure!(state["selectedId"].as_str()==Some(id.as_str()),"ArrowDown expected {id}, got {state}");
        if *index>=6 {scrolled=true;break;}
    }
    anyhow::ensure!(scrolled,"no enabled row below the viewport");
    snap(h, c, out, "palette-scroll")?;
    desktop_snap(h,c,out,"palette-scroll").await?;
    let moved = check(h, c)?;
    states.push(moved);
    key(h, "shift-tab", c)?;
    settle(c, 70).await;
    snap(h,c,out,"palette-keyboard-focus")?;
    let focus = c.update(|cx|cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("command-palette-focus").cloned()).unwrap_or_default();
    fs::write(out.join("palette-focus-close.json"),&focus)?;
    anyhow::ensure!(focus.contains("\"close\":true"),"Shift-Tab must reach close: {focus}");
    key(h, "escape", c)?;
    settle(c, 160).await;
    draw(h, c)?;
    let esc = check(h, c)?;
    anyhow::ensure!(
        esc["open"] == false && esc["openerFocused"] == true,
        "Escape should restore search focus: {esc}"
    );
    states.push(esc);
    key(h, "ctrl-k", c)?;
    settle(c, 220).await;
    pointer(h, "cmd-hit-page:zones", true, c)?;
    settle(c, 280).await;
    let executed = check(h, c)?;
    anyhow::ensure!(
        executed["zones"] == true && executed["open"] == false,
        "released click should open Zones: {executed}"
    );
    states.push(executed);
    fs::write(
        out.join("palette-result.json"),
        serde_json::to_vec_pretty(&states)?,
    )?;
    Ok(())
}
fn palette_state(h: H, c: &mut AsyncApp) -> anyhow::Result<Value> {
    Ok(h.update(c, |a, w, cx| {
        let native = cx.global::<twilight_ui::audit::NativeUiAudit>()
            .text_inputs.get("cmd-search").and_then(|input|input.upgrade())
            .map(|editor|editor.update(cx,|editor,cx| {
                let length=editor.text_length_utf16(w,cx).unwrap_or(0);
                let text=editor.text_for_range(0..length,&mut None,w,cx);
                let marked=editor.marked_text_range(w,cx);
                let marked_length=marked.as_ref().map_or(0,|range|range.end-range.start);
                json!({"text":text,"marked":marked,"markedLength":marked_length,"focused":editor.focus_handle().is_focused(w)})
            }));
        let host = a.dialogs_host.read(cx);
        let m = &host.model.command_palette;
        let submit_count = cx.global::<twilight_ui::audit::NativeUiAudit>().values
            .get("command-palette-submit-count").and_then(|count|count.parse::<u64>().ok()).unwrap_or(0);
        json!({"open":host.model.active_dialog == Some(DialogKind::CommandPalette),
            "native":native,"submitCount":submit_count,
            "query":host.model.command_query,"composing":m.composing,"loading":m.loading,
            "request":a.palette_request,"media":m.media.iter().map(|r|&r.id).collect::<Vec<_>>(),
            "rows":m.rows.iter().map(|r|&r.id).collect::<Vec<_>>(),
            "localPlaylistCount":m.local_playlists.len(),"hasMore":m.has_more,"offset":m.offset,
            "error":m.error,"selected":m.selected,"zones":a.shell.read(cx).model.active_tool == Some(TitleBarTool::Zones)})
    })?)
}
fn palette_candidate_key(h: H, c: &mut AsyncApp, key: &'static str) -> anyhow::Result<Value> {
    let keystroke=Keystroke::parse(key)?;
    Ok(c.update_window(h.into(),|_,w,cx| {
        // dispatch_keystroke simulates a character commit for Enter/Space. The
        // native IME owns that separate text-service callback during composition.
        let down=w.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
            keystroke:keystroke.clone(),is_held:false,prefer_character_input:false,
        }),cx);
        let up=w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent {keystroke}),cx);
        json!({"downPropagates":down.propagate,"downDefaultPrevented":down.default_prevented,
            "upPropagates":up.propagate,"upDefaultPrevented":up.default_prevented})
    })?)
}
async fn palette_expect(
    h: H, c: &mut AsyncApp, label: &str, condition: impl Fn(&Value) -> bool,
) -> anyhow::Result<Value> {
    for _ in 0..80 {
        draw(h,c)?;
        let state = palette_state(h,c)?;
        if condition(&state) { return Ok(state); }
        settle(c,10).await;
    }
    anyhow::bail!("{label}: {}",palette_state(h,c)?)
}
// Exercise the same native text-service callbacks used by the Windows IME.
// Key events alone cannot create marked text or its commit/unmark ordering.
fn palette_text(
    h: H, c: &mut AsyncApp, text: Option<&str>, marked: bool, replace_all: bool,
) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let editor = cx.global::<twilight_ui::audit::NativeUiAudit>()
            .text_inputs.get("cmd-search").and_then(|input|input.upgrade())
            .ok_or_else(||anyhow::anyhow!("missing command palette native editor"))?;
        editor.update(cx, |editor,cx| {
            let range = replace_all.then(||0..editor.text_length_utf16(w,cx).unwrap());
            if let Some(text) = text {
                if marked {
                    editor.replace_and_mark_text_in_range(range,text,None,w,cx);
                } else {
                    editor.replace_text_in_range(range,text,w,cx);
                }
            } else {
                editor.unmark_text(w,cx);
            }
        });
        Ok::<_,anyhow::Error>(())
    })??;
    Ok(())
}
async fn palette_composition(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    pointer(h,"native-search-input",true,c)?;
    key(h,"ctrl-k",c)?;
    let initial = palette_expect(h,c,"load complete local playlist index",|s|s["open"]==true && s["localPlaylistCount"].as_u64().unwrap_or(0)>=27).await?;
    anyhow::ensure!(initial["hasMore"]==false && !initial["rows"].as_array().unwrap().iter().any(|id|id.as_str().is_some_and(|id|id.starts_with("playlist:"))),"empty query should show commands only: {initial}");
    let command_row = h.update(c,|a,_,cx| {
        a.dialogs_host.read(cx).model.command_palette.rows.iter()
            .find(|row|row.id=="page:zones").cloned()
    })?.ok_or_else(||anyhow::anyhow!("opened palette is missing its Zones command: {initial}"))?;
    palette_text(h,c,Some("歌"),false,true)?;
    let paged = palette_expect(h,c,"first local playlist page",|s|s["query"]=="歌" && s["hasMore"]==true).await?;
    anyhow::ensure!(!paged["rows"].as_array().unwrap().iter().any(|id|id=="playlist:ime-target"),"target must start outside the first matching playlist page: {paged}");
    palette_text(h,c,Some("zz-ime-old"),false,true)?;
    let pending = palette_expect(h,c,"schedule previous query",|s|s["query"]=="zz-ime-old" && s["loading"]==true).await?;
    let old_request = pending["request"].as_u64().unwrap();
    let cancelled = h.update(c,|a,_,_|a.palette_cancel.clone())?
        .ok_or_else(||anyhow::anyhow!("old query has no cancellation token"))?;
    // A previous page is visible while a provider completion may still be queued.
    let (stale_row, local_query) = h.update(c,|a,_,cx| {
        let mut row = command_row;
        let local_query = row.title.clone();
        row.id="song:ime-old".into();row.title="旧搜索结果".into();row.group="歌曲".into();
        a.dialogs_host.update(cx,|host,_|host.model.command_palette.media=vec![row.clone()]);
        a.refresh_palette(cx);
        (row, local_query)
    })?;
    palette_text(h,c,Some(&local_query),true,true)?;
    let started = palette_expect(h,c,"composition filters local commands",|s|s["composing"]==true && s["query"].as_str()==Some(local_query.as_str())).await?;
    anyhow::ensure!(cancelled.load(std::sync::atomic::Ordering::Acquire),"composition did not cancel the old query");
    anyhow::ensure!(started["request"]==old_request+1 && started["loading"]==false && started["media"].as_array().unwrap().is_empty(),"old query was not cleared: {started}");
    anyhow::ensure!(started["rows"].as_array().unwrap().iter().any(|id|id=="page:zones"),"preedit did not filter local commands: {started}");
    snap(h,c,out,"palette-ime-local-filter")?;
    palette_text(h,c,Some("中文歌曲"),true,false)?;
    let playlist = palette_expect(h,c,"preedit filters complete local playlists",|s|s["query"]=="中文歌曲" && s["rows"].as_array().unwrap().iter().any(|id|id=="playlist:ime-target")).await?;
    anyhow::ensure!(playlist["request"]==started["request"] && playlist["composing"]==true && playlist["loading"]==false && playlist["hasMore"]==false,"local preedit performed a song query: {playlist}");
    snap(h,c,out,"palette-ime-playlist-filter")?;
    palette_text(h,c,Some("zhong"),true,false)?;
    let updated = palette_expect(h,c,"preedit updates without searching",|s|s["query"]=="zhong" && s["rows"].as_array().unwrap().is_empty()).await?;
    anyhow::ensure!(updated["request"]==started["request"] && updated["composing"]==true,"preedit scheduled a search or lost marked text: {updated}");
    fs::write(out.join("palette-ime-before-keys.json"),serde_json::to_vec_pretty(&updated)?)?;
    anyhow::ensure!(updated["native"]["text"]=="zhong" && updated["native"]["markedLength"].as_u64().unwrap_or(0)>0 && updated["native"]["focused"]==true,"preedit native state lost before keys: {updated}");
    let mut candidate_keys=vec![];
    for key in ["enter","escape","down"] {
        let dispatch=palette_candidate_key(h,c,key)?;
        settle(c,70).await;draw(h,c)?;
        let mut state=palette_state(h,c)?;
        state["dispatch"]=dispatch;
        fs::write(out.join(format!("palette-ime-key-{key}.json")),serde_json::to_vec_pretty(&state)?)?;
        anyhow::ensure!(state["open"]==true && state["composing"]==true && state["request"]==started["request"] && state["selected"]==updated["selected"]
            && state["submitCount"]==updated["submitCount"]
            && state["native"]["text"]=="zhong" && state["native"]["markedLength"].as_u64().unwrap_or(0)>0 && state["native"]["focused"]==true,
            "IME {key} escaped or changed preedit: {state}");
        candidate_keys.push(json!({"key":key,"state":state}));
    }
    h.update(c,|a,_,cx|a.handle_window_dialog_action(DialogsAction::ExecuteCommand("page:zones".into()),cx))?;
    settle(c,70).await;
    let keys = palette_state(h,c)?;
    anyhow::ensure!(keys["open"]==true && keys["composing"]==true && keys["zones"]==false && keys["request"]==started["request"] && keys["selected"]==started["selected"],"IME candidate keys escaped: {keys}");
    // Deliver a completion after cancellation at the real asynchronous result boundary.
    h.update(c,|a,_,_| {
        push_event(&a.event_queue,AppEvent::PaletteSearchFinished(old_request,Ok(crate::command_palette::SearchPage {
            rows:vec![stale_row], ..Default::default()
        })));
        push_event(&a.event_queue,AppEvent::PaletteSearchFinished(old_request,Err("stale IME query result".into())));
    })?;
    settle(c,300).await;
    let late = palette_state(h,c)?;
    anyhow::ensure!(late["error"].is_null() && late["media"].as_array().unwrap().is_empty() && late["loading"]==false && late["request"]==started["request"],"cancelled result repopulated the palette: {late}");
    snap(h,c,out,"palette-ime-composing")?;
    desktop_snap(h,c,out,"palette-ime-composing").await?;
    palette_text(h,c,Some("中文"),false,false)?;
    palette_text(h,c,None,false,false)?;
    palette_text(h,c,None,false,false)?;
    let committed = palette_expect(h,c,"commit final text",|s|s["composing"]==false && s["query"]=="中文").await?;
    anyhow::ensure!(committed["request"].as_u64()==Some(old_request+2),"final text scheduled multiple queries: {committed}");
    settle(c,300).await;
    let complete = palette_expect(h,c,"final query completes",|s|s["loading"]==false).await?;
    anyhow::ensure!(complete["request"]==committed["request"],"unmark repeated the committed search: {complete}");
    snap(h,c,out,"palette-ime-committed")?;
    // Some IMEs commit by unmarking, without a final replacement callback.
    palette_text(h,c,Some("中文歌曲"),true,true)?;
    let unmark_start = palette_expect(h,c,"unmark composition starts",|s|s["composing"]==true).await?;
    palette_text(h,c,None,false,false)?;
    let unmark_end = palette_expect(h,c,"unmark publishes final text",|s|s["composing"]==false && s["query"]=="中文歌曲").await?;
    anyhow::ensure!(unmark_end["request"].as_u64()==unmark_start["request"].as_u64().map(|n|n+1),"unmark did not search once: {unmark_end}");
    // Cancelling composition can leave the previous committed text unchanged.
    palette_text(h,c,Some("中文歌曲"),true,true)?;
    let unchanged_start = palette_expect(h,c,"unchanged composition starts",|s|s["composing"]==true).await?;
    palette_text(h,c,Some("中文歌曲"),false,false)?;
    let unchanged_end = palette_expect(h,c,"unchanged text resumes search",|s|s["composing"]==false).await?;
    anyhow::ensure!(unchanged_end["request"].as_u64()==unchanged_start["request"].as_u64().map(|n|n+1),"unchanged final text did not resume search once: {unchanged_end}");
    key(h,"escape",c)?;
    palette_expect(h,c,"close after composition",|s|s["open"]==false).await?;
    fs::write(out.join("palette-ime-result.json"),serde_json::to_vec_pretty(&json!({
        "inputRoute":"EntityInputHandler", "candidateKeyRoute":"PlatformInput without synthetic character commit", "candidateKeys":candidate_keys,
        "oldQueryCancelled":true,"lateCompletionIgnored":true,
        "preeditFiltersLocalCommands":true,"preeditFiltersFullLocalPlaylists":true,"candidateKeysSuppressed":true,"committedOnce":true,"unmarkCommittedOnce":true,"unchangedTextResumedOnce":true,
        "states":[initial,paged,pending,started,playlist,updated,keys,late,committed,complete,unmark_start,unmark_end,unchanged_start,unchanged_end]
    }))?)?;
    Ok(())
}
pub fn run(out: PathBuf, command_palette: bool) -> anyhow::Result<()> {
    fs::create_dir_all(&out)?;
    let data = out.join("profile");
    unsafe {
        std::env::set_var("TWILIGHT_GPUI_PROFILE", &data);
    }
    let mut cfg = twilight_core::TwilightRuntimeConfig::isolated(&data, None);
    let empty = out.join("bundled");
    fs::create_dir_all(&empty)?;
    cfg.bundled_plugins_dir = Some(empty);
    cfg.auto_activate_bundled_providers = false;
    let rt = TwilightRuntime::new(cfg)?;
    if command_palette {
        use twilight_core::twilight_db::personal::upsert_playlist;
        for i in 0..26 {
            upsert_playlist(rt.app().db(),&format!("ime-other-{i}"),&format!("其他歌单 {i}"),"manual","",None,false,None,None,&[])?;
        }
        upsert_playlist(rt.app().db(),"ime-target","中文歌曲·组词验证","manual","",None,false,None,None,&[])?;
        rt.app().db().write(|tx| {
            tx.execute("UPDATE playlists SET updated_at=0 WHERE id='ime-target'",[])?;
            Ok(())
        })?;
    }
    let io = tokio::runtime::Runtime::new()?;
    io.block_on(rt.choose_metadata_setup(false))?;
    rt.app().update_settings(|s| {
        s.onboarding_completed = true;
        s.watch_library = false;
        s.smtc_enabled = false;
        s.theme = if std::env::var_os("TWILIGHT_GPUI_SEARCH_DARK").is_some() {
            twilight_theme::ThemeMode::Dark
        } else {
            twilight_theme::ThemeMode::Light
        };
    })?;
    let result = Arc::new(Mutex::new(None));
    let ret = result.clone();
    let shutdown = rt.clone();
    gpui_platform::application().run(move|cx|{
        gpui_tokio::init(cx);cx.set_quit_mode(QuitMode::Explicit);crate::fonts::register_bundled_fonts(cx).unwrap();
        cx.set_global(twilight_ui::audit::NativeUiAudit::default());SessionContext::new(Some(rt),None,Default::default()).publish_initialized_registry(cx);
        cx.spawn(async move|c|{let done=async{
            let h=c.update(|cx|{let mut opt=main_window_options(cx);opt.show=false;opt.focus=false;cx.open_window_sync(opt,|w,cx|cx.new(|cx|TwilightDesktopApp::new(None,w,cx)))})?;
            h.update(c,|a,w,cx|{crate::capture::present_motion_fixture(w,1100.,720.)?;a.navigate_to_page("search",cx);Ok::<_,anyhow::Error>(())})??;
            super::navigation_motion_probe::resize(h,1100.,720.,c).await?;
            expect(h,c,"default local search",|s|s["available"].as_array().is_some_and(|v|v.len()>=2)).await?;
            if command_palette{return palette(h,c,&out).await;}
            clock(c,0);
            let trigger="search-source-trigger";let input="native-search-input";let album="native-search-kind-Albums";
            settle(c,320).await;snap(h,c,&out,"rest")?;
            pointer(h,album,false,c)?;settle(c,40).await;draw(h,c)?;clock(c,40);snap(h,c,&out,"kind-mid")?;clock(c,260);snap(h,c,&out,"kind-hover")?;
            pointer(h,trigger,true,c)?;expect(h,c,"open",|s|s["open"]==true).await?;pointer(h,"search-source-opt-1",false,c)?;settle(c,220).await;draw(h,c)?;clock(c,520);snap(h,c,&out,"option")?;desktop_snap(h,c,&out,"option").await?;
            pointer(h,input,true,c)?;expect(h,c,"outside click dismisses without changing source",|s|s["open"]==false && s["source"]!="local").await?;
            pointer(h,trigger,true,c)?;expect(h,c,"second open",|s|s["open"]==true).await?;
            for (i,k) in ["tab","tab","enter"].into_iter().enumerate(){key(h,k,c)?;settle(c,70).await;draw(h,c)?;fs::write(out.join(format!("focus-{i}.json")),info(h,c)?.to_string())?;}
            expect(h,c,"keyboard selects local",|s|s["open"]==false && s["source"]=="local").await?;snap(h,c,&out,"local")?;
            pointer(h,trigger,true,c)?;expect(h,c,"third open",|s|s["open"]==true).await?;key(h,"escape",c)?;expect(h,c,"Escape retains local",|s|s["open"]==false && s["source"]=="local").await?;
            pointer(h,trigger,true,c)?;expect(h,c,"fourth open",|s|s["open"]==true).await?;key(h,"shift-tab",c)?;expect(h,c,"Tab out closes",|s|s["open"]==false).await?;
            pointer(h,trigger,true,c)?;expect(h,c,"final open",|s|s["open"]==true).await?;pointer(h,"search-source-opt-0",true,c)?;expect(h,c,"restore all",|s|s["open"]==false && s["source"]=="all").await?;
            pointer(h,album,true,c)?;expect(h,c,"activate albums",|s|s["kind"]=="Albums").await?;snap(h,c,&out,"albums")?;
            for (i,pref) in ["reduced","off"].into_iter().enumerate() {
                h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(super::appearance_controller::Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetMotionPreference(pref.into())))))?;
                settle(c,200).await;draw(h,c)?;clock(c,1000+i as u64*1000);pointer(h,"native-search-kind-Artists",false,c)?;settle(c,50).await;draw(h,c)?;
                clock(c,1060+i as u64*1000);snap(h,c,&out,if i==0{"reduced-mid"}else{"off"})?;
                let state=info(h,c)?;let item=&state["controls"]["native-search-kind-Artists"];
                anyhow::ensure!((item["backgroundDuration"].as_f64().unwrap()-if i==0{0.12}else{0.}).abs()<0.001,"motion preference: {item}");
                pointer(h,input,false,c)?;settle(c,30).await;draw(h,c)?;
            }
            fs::write(out.join("result.json"),serde_json::to_vec_pretty(&json!({"outside":true,"keyboardLocal":true,"escRetainsSource":true,"tabOut":true,"pointerAll":true,"switchedToAlbums":true}))?)?;
            Ok::<_,anyhow::Error>(())
        }.await;if let Err(e)=&done{let _=fs::write(out.join("failure.txt"),format!("{e:#}"));}*result.lock().unwrap()=Some(done);c.update(|cx|cx.quit());}).detach();
    });
    io.block_on(shutdown.shutdown_async())?;
    ret.lock()
        .unwrap()
        .take()
        .ok_or_else(|| anyhow::anyhow!("missing search result"))?
}
