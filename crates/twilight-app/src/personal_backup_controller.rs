use super::*;
use std::{rc::Rc, sync::Arc};
use twilight_core::personal_backup::{self as backup, Selection, Service};
use twilight_ui::workspaces::settings_workspace::personal_backup_view::{
    self as view, Command, Model,
};
use view::Mapping;
#[derive(Default)]
pub(super) struct State {
    service: Option<Arc<Service>>,
    id: Option<String>,
    pub(super) model: Model,
    serial: u64,
}
fn view_options(o: backup::Options) -> view::Options {
    view::Options {
        domains: o.domains,
        conflict: o.conflict,
        mappings: o
            .mappings
            .into_iter()
            .map(|m| Mapping {
                from: m.from,
                to: m.to,
            })
            .collect(),
    }
}
fn backend_options(o: &view::Options) -> backup::Options {
    backup::Options {
        domains: o.domains.clone(),
        conflict: o.conflict.clone(),
        mappings: o
            .mappings
            .iter()
            .map(|m| backup::Mapping {
                from: m.from.clone(),
                to: m.to.clone(),
            })
            .collect(),
    }
}
enum Done {
    Export(PathBuf),
    Preview(Selection),
    Folder(Mapping),
    Staged,
    Legacy {
        plugins: Vec<(String, String)>,
        id: String,
        page: Option<serde_json::Value>,
        notice: String,
        include: bool,
    },
}
fn toggle(list: &mut Vec<String>, k: String) {
    if let Some(i) = list.iter().position(|v| v == &k) {
        list.remove(i);
    } else {
        list.push(k);
    }
}
impl TwilightDesktopApp {
    fn backup_service(&mut self) -> Option<Arc<Service>> {
        let rt = self.runtime.as_ref()?;
        Some(
            self.settings_domain
                .personal
                .service
                .get_or_insert_with(|| {
                    Arc::new(Service::new(
                        &rt.app().paths().data_dir,
                        rt.app().db().clone(),
                    ))
                })
                .clone(),
        )
    }
    fn publish_backup(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.system.personal = self.settings_domain.personal.model.clone();
        }
        self.sync_shell_chrome(cx);
        cx.notify();
    }
    pub(super) fn backup_overlay(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let m = &self.settings_domain.personal.model;
        if m.preview.is_none() {
            return None;
        }
        let weak = cx.entity().downgrade();
        let bus = Rc::new(move |cmd, w: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |v, cx| v.handle_backup_command(cmd, w, cx));
        });
        Some(view::overlay(m, bus, w, cx))
    }
    fn run_backup(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<Done, String> + Send + 'static,
    ) {
        let serial = self.settings_domain.personal.serial.wrapping_add(1);
        self.settings_domain.personal.serial = serial;
        self.settings_domain.personal.model.busy = true;
        self.settings_domain.personal.model.error.clear();
        self.settings_domain.personal.model.notice.clear();
        self.publish_backup(cx);
        let job = cx.background_executor().spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |v, cx| {
                let state = &mut v.settings_domain.personal;
                if serial != state.serial {
                    return;
                }
                let m = &mut state.model;
                m.busy = false;
                match result {
                    Ok(Done::Export(path)) => {
                        m.notice = format!("个人数据备份已导出：{}", path.display())
                    }
                    Ok(Done::Legacy {
                        plugins,
                        id,
                        page,
                        notice,
                        include,
                    }) => {
                        m.experiences = plugins;
                        m.experience = id;
                        m.page = page;
                        m.legacy_notice = notice;
                        m.uncertain = false;
                        m.include_reviewed = include;
                    }
                    Ok(Done::Preview(p)) => {
                        m.stage_uncertain = false;
                        m.policy_open = false;
                        state.id = Some(p.id);
                        m.preview = Some(p.preview.view);
                        m.blocked = p.preview.conflict;
                        m.options = view_options(p.options);
                        m.confirmed = m.options.clone();
                    }
                    Ok(Done::Folder(mapping)) => {
                        m.options.mappings.retain(|x| x.from != mapping.from);
                        m.options.mappings.push(mapping);
                    }
                    Ok(Done::Staged) => {
                        m.preview = None;
                        m.staged = true;
                        m.review = false;
                        state.id = None;
                        m.notice = "已安排在下次启动时恢复。".into();
                    }
                    Err(e) => m.error = e,
                }
                v.publish_backup(cx);
            });
        })
        .detach();
    }
    /// File paths are supplied by a GPUI picker, or by the invisible isolated integration probe.
    pub(super) fn backup_file(&mut self, export: bool, path: PathBuf, cx: &mut Context<Self>) {
        let Some(service) = self.backup_service() else {
            return;
        };
        if self.settings_domain.personal.model.busy || self.settings_domain.personal.model.staged {
            return;
        }
        let domains = self.settings_domain.personal.model.export.clone();
        self.run_backup(cx, move || {
            if export {
                service
                    .export(&path, &domains)
                    .map(|_| Done::Export(path))
                    .map_err(|e| e.to_string())
            } else {
                service
                    .select(&path)
                    .map(Done::Preview)
                    .map_err(|e| e.to_string())
            }
        });
    }
    pub(super) fn handle_backup_command(
        &mut self,
        cmd: Command,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(svc) = self.backup_service() else {
            return;
        };
        let state = &mut self.settings_domain.personal;
        let m = &mut state.model;
        m.staged = svc.staged();
        m.review = svc.review_available();
        if m.busy {
            return;
        }
        match cmd {
            Command::Provenance => m.provenance_open = !m.provenance_open,
            Command::Load
            | Command::Plugin(_)
            | Command::IncludeReviewed
            | Command::Page(_)
            | Command::Read(_)
            | Command::Rights(_, _)
                if !m.staged =>
            {
                let rt = self.runtime.as_ref().unwrap().clone();
                let handle = gpui_tokio::Tokio::handle(cx);
                let id = if let Command::Plugin(id) = &cmd {
                    id.clone()
                } else {
                    m.experience.clone()
                };
                let include = if cmd == Command::IncludeReviewed {
                    !m.include_reviewed
                } else {
                    m.include_reviewed
                };
                let old = m.page.clone();
                let uncertain = m.uncertain;
                if matches!(cmd, Command::Rights(..) | Command::Read(_)) {
                    m.uncertain = true
                }
                self.run_backup(cx,move||{
                  let (plugins,exps)=handle.block_on(async{(rt.list_plugins().await,rt.plugin_manager().list_experiences().await)});
                  let mut eligible=std::collections::BTreeMap::new();for (id,e) in exps{if plugins.iter().any(|d|d.enabled&&d.manifest.id==id&&d.manifest.permissions.iter().any(|p|p.as_str()=="library:write")){eligible.insert(id,e.name);}}
                  let plugins=eligible.into_iter().collect::<Vec<_>>();
                  let id=if plugins.iter().any(|(p,_)|*p==id){id}else if matches!(cmd,Command::Load){plugins.first().map(|(p,_)|p.clone()).unwrap_or_default()}else{return Err("资料扩展已停用，请重新读取清单".into())};
                  if id.is_empty(){return Ok(Done::Legacy{plugins,id,page:None,include,notice:"没有已启用的音乐资料扩展。请先启用原资料扩展，再读取旧正文。".into()})}
                  let call=|op:&str,v:serde_json::Value|twilight_core::twilight_db::personal_backup::provenance(rt.app().db(),&id,op,v).map_err(|e|e.to_string());
                  let mut notice=String::new();
                  let offset=match cmd{Command::Page(n)=>n,Command::Rights(..)=>old.as_ref().and_then(|p|p["offset"].as_u64()).unwrap_or(0) as usize,_=>0};
                  let page=match &cmd{
                    Command::Read(i)=>{let mut page=old.ok_or("请重新读取清单")?;let item=&page["items"][*i];
                      let r=call("provenance.read",serde_json::json!({"albumId":item["albumId"],"snapshotRevision":item["snapshotRevision"]}))?;
                      if r["revision"]!=page["revision"]{return Err("资料已变化，请重新读取清单".into());}page["items"][*i]=r["item"].clone();page}
                    _=>{if let Command::Rights(i,disposition)=&cmd{
                       let page=old.as_ref().ok_or("请重新读取清单")?;let item=&page["items"][*i];if uncertain||item["truncated"]==true{return Err("请重新读取完整正文".into())}
                       call("provenance.review",serde_json::json!({"expectedRevision":page["revision"],"albumId":item["albumId"],"snapshotRevision":item["snapshotRevision"],"description":item["description"],"disposition":disposition}))?;
                       notice=if disposition=="manual"{"已确认该版本正文可随音乐整理迁移"}else{"已排除该版本正文，原资料仍保留在本机"}.into();
                    }call("provenance.list",serde_json::json!({"includeReviewed":include,"offset":offset,"limit":20}))?}
                  };Ok(Done::Legacy{plugins,id,page:Some(page),include,notice})
                });
                return;
            }
            Command::Expand => m.expanded = !m.expanded,
            Command::ExportDomain(k) if !m.staged => toggle(&mut m.export, k),
            Command::Export if !m.staged && !m.export.is_empty() => {
                let base = self
                    .runtime
                    .as_ref()
                    .unwrap()
                    .app()
                    .paths()
                    .data_dir
                    .clone();
                let picker = cx.prompt_for_new_path(&base, Some("Twilight-Echo-Personal.json"));
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(path))) = picker.await {
                        let _ = this.update(cx, |v, cx| v.backup_file(true, path, cx));
                    }
                })
                .detach();
                return;
            }
            Command::Select if !m.staged => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择个人数据备份".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let _ = this.update(cx, |v, cx| v.backup_file(false, path, cx));
                    }
                })
                .detach();
                return;
            }
            Command::Recover if !m.staged => {
                self.run_backup(cx, move || {
                    svc.select_review()
                        .map(Done::Preview)
                        .map_err(|e| e.to_string())
                });
                return;
            }
            Command::Cancel => {
                svc.cancel();
                state.id = None;
                m.preview = None;
                m.error.clear();
            }
            Command::Domain(k) => toggle(&mut m.options.domains, k),
            Command::Policy(policy) => {
                m.options.conflict = policy;
                m.policy_open = false;
            }
            Command::PolicyMenu(open) => m.policy_open = open,
            Command::Map(from) => {
                let Some(id) = state.id.clone() else { return };
                let p = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("选择此目录在本机的位置".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = p.await
                        && let Some(path) = paths.into_iter().next()
                    {
                        let _ = this.update(cx, |v, cx| {
                            if v.settings_domain.personal.id.as_ref() == Some(&id) {
                                v.run_backup(cx, move || {
                                    svc.permit_folder(&id, &path)
                                        .map(|to| Done::Folder(Mapping { from, to }))
                                        .map_err(|e| e.to_string())
                                });
                            }
                        });
                    }
                })
                .detach();
                return;
            }
            Command::Refresh | Command::Stage => {
                let Some(id) = state.id.clone() else { return };
                let options = backend_options(&m.options);
                let stage = cmd == Command::Stage;
                if stage && m.preview.as_ref().is_some_and(|p| p["version"] == 2) {
                    m.stage_uncertain = true;
                }
                self.run_backup(cx, move || {
                    if stage {
                        svc.stage(&id, &options)
                            .map(|_| Done::Staged)
                            .map_err(|e| e.to_string())
                    } else {
                        svc.repreview(&id, options)
                            .map(Done::Preview)
                            .map_err(|e| e.to_string())
                    }
                });
                return;
            }
            Command::Restart if svc.staged() => {
                push_event(
                    &self.event_queue,
                    AppEvent::SettingsDomainEvent(super::settings_controller::Event::Relaunch),
                );
                return;
            }
            _ => return,
        }
        self.publish_backup(cx);
    }
}
