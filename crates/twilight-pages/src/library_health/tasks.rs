use super::*;
use crate::dialogs::task_archive::Action;
impl Panel {
    pub(super) fn read_archive(&mut self, cx: &mut Context<Self>) {
        let db = self.rt.app().db().clone();
        let m = &mut self.archive;
        m.loading = true;
        let q = json!({"filter":"all","offset":m.offset,"batch":m.batch,"demands":m.demands,"demandOffset":m.demand_offset,"sources":if m.choosing{&m.requery}else{""},"sourceOffset":m.source_offset});
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            twilight_core::twilight_db::metadata_work::execute(
                &db,
                twilight_core::twilight_db::metadata_work::Command::Archive,
                json!([q]),
            )
            .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                s.archive.loading = false;
                match r {
                    Ok(v) => {
                        s.archive.data = v;
                        s.archive.error.clear();
                    }
                    Err(e) => s.archive.error = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn change_archive(&mut self, action: &'static str, q: Value, cx: &mut Context<Self>) {
        self.archive.writing = true;
        let rt = self.rt.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.change_metadata_task(action, q)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                s.archive.writing = false;
                match r {
                    Ok(v) => {
                        s.archive.message = v;
                        s.read_archive(cx);
                    }
                    Err(e) => s.archive.error = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub fn archive_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let m = &mut self.archive;
        if m.writing {
            return;
        }
        let read = match action {
            Action::Refresh => true,
            Action::Page(offset) => {
                m.offset = offset;
                m.review.clear();
                m.demands.clear();
                m.requery.clear();
                true
            }
            Action::Technical(id) => {
                if !m.technical.remove(&id) {
                    m.technical.insert(id);
                }
                false
            }
            Action::Demands(id) => {
                m.demands = if m.demands == id { String::new() } else { id };
                m.demand_offset = 0;
                true
            }
            Action::DemandPage(offset) => {
                m.demand_offset = offset;
                true
            }
            Action::Batch(batch) => {
                m.batch = batch;
                m.offset = 0;
                m.review.clear();
                m.demands.clear();
                m.requery.clear();
                true
            }
            Action::Retry(id) => {
                let Some(t) = m.row(&id).filter(|t| t["restart"] == true) else {
                    return;
                };
                let q = json!({"entityId":t["entity"]["id"]});
                self.change_archive("retry", q, cx);
                return;
            }
            Action::Cancel(id, batch) => {
                let Some(t) = m.row(&id) else { return };
                let q = json!({"jobId":id,"generation":t["generation"],"batchId":batch});
                self.change_archive("cancel", q, cx);
                return;
            }
            Action::Requery(id) => {
                m.requery = if m.requery == id { String::new() } else { id };
                m.choosing = false;
                m.selected = None;
                false
            }
            Action::Sources(id, offset) if id == m.requery => {
                m.choosing = true;
                m.source_offset = offset;
                true
            }
            Action::SelectSource(id, entity) if id == m.requery => {
                let selected = m.data["sources"]["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|v| v["entity"]["id"] == entity)
                    .cloned();
                m.selected = if m
                    .selected
                    .as_ref()
                    .is_some_and(|v| v["entity"]["id"] == entity)
                {
                    None
                } else {
                    selected
                };
                false
            }
            Action::Submit(id) => {
                let Some(t) = m.row(&id).filter(|t| t["requery"] == true) else {
                    return;
                };
                let Some(source) = &m.selected else { return };
                let mut q = json!({"items":[{"jobId":id,"generation":t["generation"],"entityId":source["entity"]["id"],"linkRevision":source["linkRevision"],"inputVersion":source["inputVersion"]}]});
                if let Some(batch) = &m.batch {
                    q["batchId"] = json!(batch);
                }
                self.change_archive("requery", q, cx);
                return;
            }
            Action::Review(id) => {
                if m.review == id {
                    m.review.clear();
                    m.identity = None;
                } else {
                    let Some(entity) = m
                        .row(&id)
                        .and_then(|v| v["entity"]["id"].as_str())
                        .map(str::to_owned)
                    else {
                        return;
                    };
                    m.review = id;
                    self.load_identity(entity, cx);
                }
                false
            }
            Action::Identity(_, intent) => {
                self.handle_identity(intent, cx);
                return;
            }
            _ => false,
        };
        if read {
            self.read_archive(cx);
        }
        cx.notify();
    }
}
