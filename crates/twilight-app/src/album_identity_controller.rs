//! All writes are issued by an explicit action against the exact preview the user saw.
use super::*;
use identity::review::{self, Choices, Decision, Origin, Request};
use twilight_pages::album_rating::IdentityIntent as A;
impl TwilightDesktopApp {
    pub(super) fn identity_intent(&mut self, i: A, cx: &mut Context<Self>) {
        self.identity_in_surface(false, i, cx)
    }
    pub(in crate::app_controller) fn identity_in_surface(
        &mut self,
        archive: bool,
        i: A,
        cx: &mut Context<Self>,
    ) {
        let event = move |e| {
            if archive {
                AppEvent::ArchiveIdentity(e)
            } else {
                AppEvent::Release(e)
            }
        };
        let surface = if archive {
            &mut self.archive.review
        } else {
            &mut self.release
        };
        let m = &mut surface.model;
        let Some(d) = &m.identity else { return };
        if m.tab != Tab::Curation && m.review_title.is_none() {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let ed = &mut m.identity_editor;
        if ed.entity != d.entity_id {
            return;
        }
        let link_revision = d.link.as_ref().map_or(0, |l| l.revision);
        let entity = d.entity_id.clone();
        match i {
            A::OpenReference(r) => {
                if (d.references.contains(&r)
                    || ed.preview.as_ref().is_some_and(|p| {
                        p.references.contains(&r) || p.current.references.contains(&r)
                    })
                    || m.history
                        .as_ref()
                        .is_some_and(|h| h.items.iter().any(|i| i.references.contains(&r))))
                    && let Some(url) = r.public_url()
                {
                    cx.open_url(&url)
                }
                return;
            }
            A::Read => {
                if ed.invalid {
                    ed.message.clear();
                }
                ed.invalid = false;
                ed.focus("read");
                if archive {
                    self.read_archive_identity(cx);
                } else {
                    let q = self.release_query(true);
                    self.read_release(q, cx);
                }
                return;
            }
            A::Cancel => {
                let history = ed
                    .preview
                    .as_ref()
                    .is_some_and(|p| matches!(p.request.origin, Origin::History { .. }));
                ed.close_comparison();
                ed.focus(if history { "history" } else { "read" })
            }
            A::Identify | A::UpdateMetadata => {
                let update = i == A::UpdateMetadata;
                if m.busy || m.blocked || (!update && ed.invalid) {
                    return;
                }
                if update
                    && !m.requested_metadata.as_ref().is_some_and(|v| {
                        v["entity"] == m.scope_entity
                            && v["confirmed"] == true
                            && v["providers"].as_array().is_some_and(|p| !p.is_empty())
                    })
                {
                    return;
                }
                let target = if update {
                    m.scope_entity.clone()
                } else {
                    entity
                };
                ed.saving = true;
                m.busy = true;
                let job = surface.advance();
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let r = if update {
                        rt.update_requested_metadata(&target, &metadata_language(&rt))
                            .await
                            .map(|v| {
                                (
                                    v["notice"].as_str().unwrap_or("").to_owned(),
                                    v["error"].as_str().unwrap_or("").to_owned(),
                                )
                            })
                    } else {
                        rt.identify_requested_entity(&target)
                            .await
                            .map(|_| ("已提交后台识别；结果到达后可在此复核".into(), String::new()))
                    };
                    push_event(
                        &events,
                        event(Box::new(Event::Requested(
                            job,
                            update,
                            r.map_err(|e| e.to_string()),
                        ))),
                    );
                })
                .detach();
            }
            _ if ed.invalid => return,
            A::Menu(open) => {
                if open {
                    ed.highlight = match ed.filter() {
                        "rejected" => 1,
                        "confirmed" => 2,
                        _ => 0,
                    };
                }
                ed.menu = open;
            }
            A::Highlight(n) if ed.menu && n < 3 => ed.highlight = n,
            A::Filter(filter)
                if matches!(filter.as_str(), "candidate" | "confirmed" | "rejected") =>
            {
                ed.filter = filter;
                ed.offset = 0;
                if archive {
                    self.read_archive_identity(cx);
                } else {
                    let q = self.release_query(false);
                    self.read_release(q, cx);
                }
                return;
            }
            A::Page(n) if m.candidates.as_ref().is_some_and(|c| n < c.total) => {
                ed.offset = n;
                if archive {
                    self.read_archive_identity(cx);
                } else {
                    let q = self.release_query(false);
                    self.read_release(q, cx);
                }
                return;
            }
            A::Candidate(_) | A::Historical(_) => {
                let (origin, revision) = match i {
                    A::Candidate(index) => {
                        let Some(c) = m.candidates.as_ref().and_then(|c| c.items.get(index)) else {
                            return;
                        };
                        let (Some(id), Some(revision)) = (c["id"].as_str(), c["revision"].as_i64())
                        else {
                            return;
                        };
                        (
                            Origin::Candidate {
                                id: id.into(),
                                revision,
                            },
                            link_revision,
                        )
                    }
                    A::Historical(seq) => {
                        let Some(h) = &m.history else { return };
                        if !h.items.iter().any(|i| i.seq == seq && i.has_snapshot) {
                            return;
                        }
                        (
                            Origin::History {
                                seq,
                                input_version: h.input_version.clone(),
                            },
                            h.link_revision,
                        )
                    }
                    _ => return,
                };
                ed.close_comparison();
                ed.message.clear();
                m.busy = true;
                let request = Request {
                    entity,
                    link_revision: revision,
                    origin,
                };
                let job = surface.advance();
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let r = tokio::task::spawn_blocking(move || {
                        review::preview(rt.app().db(), &request)
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|v| v.map(Box::new).map_err(|e| e.to_string()));
                    push_event(&events, event(Box::new(Event::IdentityPreview(job, r))));
                })
                .detach();
            }
            A::Choice(rating, ch) => {
                let Some(p) = &ed.preview else { return };
                let Some(impact) = (if rating { &p.rating } else { &p.preference }) else {
                    return;
                };
                if !impact.conflict
                    || !(matches!(ch.as_str(), "current" | "target" | "clear")
                        || !rating
                            && ch
                                .strip_prefix("related:")
                                .is_some_and(|id| impact.related.iter().any(|r| r.entity == id)))
                {
                    return;
                }
                if rating {
                    ed.choices.rating = Some(ch)
                } else {
                    ed.choices.preference = Some(ch)
                }
            }
            A::Detach if d.link.as_ref().is_some_and(|l| l.state == "confirmed") => {
                ed.close_comparison();
                ed.detaching = true;
                ed.focus("detach");
            }
            A::DetachNow | A::Commit(_) => {
                let task = match i {
                    A::DetachNow if ed.detaching => {
                        let (Some(link), Some(stamp)) = (&d.link, ed.personal_stamp) else {
                            return;
                        };
                        let link = link.clone();
                        Box::new(move || {
                            identity::detach_reviewed(
                                rt.app().db(),
                                &link.id,
                                link.revision,
                                stamp,
                                now_epoch_ms(),
                            )?;
                            Ok("已解除身份关联".to_owned())
                        })
                            as Box<
                                dyn FnOnce() -> twilight_core::twilight_db::DbResult<String> + Send,
                            >
                    }
                    A::Commit(dec) => {
                        let Some(p) = ed.preview.clone() else { return };
                        if !(match dec {
                            Decision::Confirm => ed.can_confirm(),
                            Decision::Attach => p.attach,
                            Decision::Reject => p.can_reject(),
                        }) {
                            return;
                        }
                        let mut choices = Choices::default();
                        if dec == Decision::Confirm {
                            let ch = |i: &Option<review::Impact>, v: &Option<String>| {
                                i.as_ref().map(|i| {
                                    v.clone().unwrap_or_else(|| {
                                        if i.action == "carry" {
                                            "current"
                                        } else {
                                            "target"
                                        }
                                        .into()
                                    })
                                })
                            };
                            choices.rating = ch(&p.rating, &ed.choices.rating);
                            choices.preference = ch(&p.preference, &ed.choices.preference);
                        }
                        Box::new(move || {
                            review::decide(rt.app().db(), &p, dec, &choices, now_epoch_ms())?;
                            Ok(match dec {
                                Decision::Reject => "候选已拒绝；可在“已拒绝”中重新复核",
                                Decision::Attach => "已补充网易云引用，原身份与资料保留",
                                Decision::Confirm
                                    if matches!(p.request.origin, Origin::History { .. }) =>
                                {
                                    "历史关联已恢复"
                                }
                                Decision::Confirm => "身份关联已确认",
                            }
                            .into())
                        })
                    }
                    _ => return,
                };
                ed.saving = true;
                m.busy = true;
                let job = surface.advance();
                let events = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let r = tokio::task::spawn_blocking(task)
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|v| v.map_err(|e| e.to_string()));
                    push_event(&events, event(Box::new(Event::IdentityWritten(job, r))));
                })
                .detach();
            }
            _ => return,
        }
        if archive {
            self.publish_archive(cx)
        } else {
            self.publish_release(cx)
        }
    }
}
