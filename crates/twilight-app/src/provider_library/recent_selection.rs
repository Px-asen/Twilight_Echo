//! Selection actions on the recent-history query, including rows outside the rendered window.
use super::*;
use super::recent_motion::{self,Part};
use gpui::{ClickEvent, Div, FontWeight, KeyDownEvent, Role, Window, div, rgb};
use twilight_ui::{BohrPalette, icons::prime_icon};
use super::view::{audit, col, row};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RecentLocalAction { Loudness, Tags, Remove, Trash }
#[derive(Clone, Debug, PartialEq)]
pub struct RecentTicket { scope: String, version: u64 }
#[derive(Clone, Copy)]
pub(super) enum Action { All, Append, Favorite, Local(RecentLocalAction), Cancel }
enum Outcome { Appended(usize), Favorite(bool,usize), Local(RecentLocalAction,i64,Vec<twilight_core::twilight_db::library::TrackRecord>) }

impl Library {
    pub(crate) fn set_recent_link_notice(&mut self, message:String, cx:&mut Context<Self>) {
        self.commands.recent_status=message;
        cx.notify();
    }
    fn recent_ticket(&self)->Option<RecentTicket>{
        let d=self.detail.as_ref()?;
        if d.selection.len()==0||!matches!(self.sections.songs,Some(twilight_core::NcmSongs::Recent(_))){return None;}
        Some(RecentTicket{scope:d.scope.as_ref()?.scope.id.clone(),version:d.selection.version})
    }
    pub(crate) fn has_recent_selection(&self,ticket:&RecentTicket)->bool{self.recent_ticket().as_ref()==Some(ticket)}
    pub(crate) fn clear_recent_selection(&mut self,ticket:&RecentTicket,cx:&mut Context<Self>){
        if self.has_recent_selection(ticket) && let Some(d)=&mut self.detail {d.selection=Default::default();cx.notify();}
    }
    pub(crate) fn finish_recent_removal(&mut self,ticket:&RecentTicket,message:String,clear:bool,cx:&mut Context<Self>){
        if !self.has_recent_selection(ticket){return}
        if clear{self.clear_recent_selection(ticket,cx);}
        self.commands.recent_status=message;cx.notify();
    }
    pub(super) fn cancel_changed_recent_job(&mut self){
        if self.commands.recent_job.as_ref().is_some_and(|(t,_)|!self.has_recent_selection(t)){
            if let Some((_,f))=self.commands.recent_job.take(){f.store(true,Ordering::Release);}
        }
    }
    pub(super) fn selection_action(&mut self,action:Action,cx:&mut Context<Self>){
        if let Some(d)=&mut self.detail {
            match action {
                Action::All=>{d.selection.all(d.total);cx.notify();return}
                Action::Cancel=>{d.selection=Default::default();cx.notify();return}
                _=>{}
            }
        }
        self.cancel_changed_recent_job();
        if self.commands.recent_job.is_some(){return}
        let Some(ticket)=self.recent_ticket() else{return};
        let Some((scope,sel))=self.batch_selection() else {
            if let Some(i)=self.detail.as_ref().and_then(|d|d.selection.ranges().first()).map(|r|r.start){self.fetch(i,false,cx);}
            self.commands.recent_status="正在读取选中的歌曲，请稍后重试".into();cx.notify();return;
        };
        let Some(rt)=self.rt.clone() else{return};
        let cancel=flag();self.commands.recent_job=Some((ticket.clone(),cancel.clone()));
        let stale=cancel.clone();
        let job=gpui_tokio::Tokio::spawn(cx,async move{
            let outcome=match action {
                Action::Append=>Outcome::Appended(rt.append_recent_selection(&scope,&sel,cancel).await?),
                Action::Favorite=>{let (enabled,count)=rt.favorite_recent_selection(&scope,&sel,cancel).await?;Outcome::Favorite(enabled,count)}
                Action::Local(action)=>{
                    let rows=rt.collect_browse_tracks(&scope,&sel,&cancel).await?;
                    let db=rt.app().db().clone();
                    let (revision,tracks)=tokio::task::spawn_blocking(move||{
                        use twilight_core::twilight_db::{self as db, library};
                        let revision=library::get_browse_revision(&db,"library")?;
                        let mut tracks=Vec::new();let mut seen=BTreeSet::new();
                        for dto in rows {
                            if cancel.load(Ordering::Acquire){return Err(db::DbError::invalid_arg("选择已变化"));}
                            if dto["source"].as_str().unwrap_or("local")!="local"{continue}
                            if let Some(id)=dto["id"].as_str() && seen.insert(id.to_owned())
                                && let Some(record)=library::get_track_by_id(&db,id)?
                                && record.source=="local"&&!record.portable_path.is_empty(){tracks.push(record);}
                        }
                        let actual=library::get_browse_revision(&db,"library")?;
                        if revision!=actual{return Err(db::DbError::StaleRevision{expected:revision,actual});}
                        Ok((revision,tracks))
                    }).await.map_err(|e|twilight_core::CoreError::Conflict(e.to_string()))??;
                    Outcome::Local(action,revision,tracks)
                }
                Action::All|Action::Cancel=>unreachable!(),
            };
            Ok::<_,twilight_core::CoreError>(outcome)
        });
        cx.spawn(async move |this,cx|{
            let result=job.await;
            let _=this.update(cx,|s,cx|{
                if stale.load(Ordering::Acquire) || !s.has_recent_selection(&ticket){return}
                s.commands.recent_job=None;
                match result.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string())){
                    Ok(Outcome::Appended(n))=>{s.clear_recent_selection(&ticket,cx);s.commands.recent_status=format!("已添加 {n} 首到播放队列");}
                    Ok(Outcome::Favorite(on,n))=>s.commands.recent_status=format!("已{}应用收藏 {n} 首",if on{"加入"}else{"移出"}),
                    Ok(Outcome::Local(_,_,rows)) if rows.is_empty()=>s.commands.recent_status="所选歌曲中没有可操作的本地文件".into(),
                    Ok(Outcome::Local(action,revision,rows))=>(s.signal)(Signal::RecentEdit{action,ticket,rows,revision}),
                    Err(e)=>s.commands.recent_status=e,
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }
    pub(super) fn recent_selection_toolbar(&self,p:&BohrPalette,w:&mut Window,cx:&mut Context<Self>)->Div {
        let selected=self.detail.as_ref().map_or(0,|d|d.selection.len());
        let busy=self.commands.recent_job.is_some();
        let mut buttons=row().flex_wrap().justify_end().gap(px(8.));
        use RecentLocalAction as L;
        for (id,label,icon,action) in [
            ("all","选中全部查询结果","",Action::All),("append","添加到播放队列","list",Action::Append),
            ("loudness","响度分析","chart-bar",Action::Local(L::Loudness)),("favorite","切换应用收藏","heart",Action::Favorite),
            ("tags","编辑标签","tag",Action::Local(L::Tags)),("remove","从音乐库移除","minus-circle",Action::Local(L::Remove)),
            ("trash","移到回收站","trash",Action::Local(L::Trash)),("clear","取消","times",Action::Cancel),
        ]{
            let key=format!("recent-selection-{id}");
            let disabled=busy&&!matches!(action,Action::Cancel|Action::All);
            let motion=recent_motion::resolve(&key,Part::Button(id),p,w,cx);
            let ink=match id {"trash"=>rgb(0xb91c1c).into(),"clear"=>p.fg_muted,_=>p.fg};
            let button=row().id(key.clone()).role(Role::Button).aria_label(label).aria_disabled(disabled)
                .focusable().tab_stop(!disabled).gap(px(8.)).px(px(10.)).h(px(28.)).rounded(px(8.))
                .text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(ink)
                .bg(motion.paint.fill)
                .when(!icon.is_empty(),|d|d.child(prime_icon(icon,px(12.),ink))).child(label)
                .focus_visible(|s|s.border_1().border_color(p.primary)).when(disabled,|d|d.opacity(0.55))
                .when(!disabled,|d|d.cursor_pointer().on_click(cx.listener(move|lib,_,_,cx|{cx.stop_propagation();lib.selection_action(action,cx);})));
            buttons=buttons.child(audit(&key,motion.observe(button)));
        }
        let theme=twilight_ui::ActiveThemeState::for_window(w,cx).unwrap_or_else(||cx.global::<twilight_ui::ActiveThemeState>());
        let bar_bg=theme.tokens.color("library.actionSurface");
        let bar_edge=theme.tokens.color("library.selection.indicator").opacity(0.32);
        let bar=row().id("recent-toolbar").w_full().flex_wrap().justify_between().gap(px(12.)).px(px(14.)).py(px(10.))
            .rounded(px(12.)).border_1().border_color(bar_edge).bg(bar_bg)
            .role(Role::Toolbar).aria_label("批量操作").child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(format!("已选择 {selected} 首"))).child(buttons);
        col().mx(px(26.)).mb(px(10.)).child(div().relative()
            .child(twilight_ui::BackdropBlur::new("recent-selection-backdrop",px(12.)).rounded_filter(px(12.),1.4))
            .child(audit("recent-selection-toolbar",bar)))
    }
    pub(super) fn recent_checkbox(&self,i:usize,checked:bool,p:&BohrPalette,w:&mut Window,cx:&mut Context<Self>)->Div {
        let set=move |lib:&mut Library,cx:&mut Context<Library>|{
            if let Some(d)=&mut lib.detail {d.selection.click(i,true,false);cx.notify();}
        };
        let id=format!("recent-check-{i}");let ink=p.primary;
        let motion=recent_motion::resolve(&id,Part::Checkbox(checked),p,w,cx);
        let square=row().size(px(16.)).justify_center().rounded(px(4.)).border(px(1.5))
            .border_color(motion.paint.edge).bg(motion.paint.fill).shadow(motion.paint.shadow.clone())
            .when(checked,|d|d.child(prime_icon("check",px(9.),rgb(0xffffff))));
        let checkbox=row().id(id.clone()).role(Role::CheckBox).aria_toggled(checked.into())
            .aria_label(if checked{"取消选中"}else{"选中歌曲"}).focusable().tab_stop(true).cursor_pointer()
            .size(px(18.)).flex_shrink_0().justify_center().rounded(px(4.))
            .focus_visible(move|d|d.border_2().border_color(ink)).child(square)
            .on_key_down(cx.listener(move |lib,e:&KeyDownEvent,w,cx|{
                if matches!(e.keystroke.key.as_str(),"enter"|"space"|" "){
                    w.prevent_default(); cx.stop_propagation();
                    if e.keystroke.key!="enter"&&!e.is_held{set(lib,cx);}
                }
            }))
            .on_click(cx.listener(move |lib,e:&ClickEvent,_,cx|{cx.stop_propagation();if !matches!(e,ClickEvent::Keyboard(_)){set(lib,cx);}}));
        audit(&id,motion.observe(checkbox))
    }
}
