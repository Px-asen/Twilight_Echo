//! The selected artist uses the existing transactional identity-review owner.
use super::*;
use twilight_core::twilight_db::music_identity::{self as identity, IdentityLink, review::{self, Choices, Decision, Origin, Preview, Request}};
use twilight_pages::{album_rating::{IdentityIntent as I, ReleaseIntent}, artist_identity::ArtistIdentityModel as Model};

enum Work {
    Reload,
    History(usize),
    Preview(Request),
    Decide(Box<Preview>, Decision, Choices),
    Detach(IdentityLink, (i64, i64)),
    Identify,
}
fn finish(rt: &TwilightRuntime, mut model: Model, work: Work) -> anyhow::Result<Model> {
    let db = rt.app().db();
    match work {
        Work::Preview(request) => {
            let preview = review::preview(db, &request)?;
            model.review.identity_editor.preview = Some(Box::new(preview));
            model.review.identity_editor.focus("compare");
            model.review.busy = false;
            return Ok(model);
        }
        Work::History(offset) => {
            model.review.history = Some(identity::history(db, &model.review.scope_entity, offset, 6)?);
        }
        Work::Decide(preview, decision, choices) => {
            review::decide(db, &preview, decision, &choices, now_epoch_ms())?;
            model.review.identity_editor.close_comparison();
            model.review.identity_editor.focus(if matches!(preview.request.origin, Origin::History { .. }) { "history" } else { "read" });
            model.review.identity_editor.message = match decision {
                Decision::Reject => "候选已拒绝；可在“已拒绝”中重新复核",
                Decision::Attach => "已补充网易云引用，原身份与资料保留",
                Decision::Confirm if matches!(preview.request.origin, Origin::History { .. }) => "历史关联已恢复",
                Decision::Confirm => "身份关联已确认",
            }.into();
            model.stamp = None;
        }
        Work::Detach(link, stamp) => {
            identity::detach_reviewed(db, &link.id, link.revision, stamp, now_epoch_ms())?;
            model.review.identity_editor.close_comparison();
            model.review.identity_editor.focus("read");
            model.review.identity_editor.message = "已解除身份关联".into();
            model.detaching = false;
            model.stamp = None;
        }
        Work::Reload => {}
        Work::Identify => unreachable!("the async host owns network identification"),
    }
    crate::library_projection::artist_identities(rt, model)
}
impl TwilightDesktopApp {
    pub(super) fn artist_identity_intent(&mut self, generation: u64, intent: ReleaseIntent, cx: &mut Context<Self>) {
        let page = &self.local_pages.read(cx).model;
        let mut model = page.artist_identity.clone();
        if page.detail_section != LibraryDetailSection::ArtistIdentity || page.route != LocalPageRoute::SongList
            || !page.selected_artist.as_ref().is_some_and(|a| a.id == model.artist_id)
            || model.review.generation != generation || model.pending || model.review.busy { return; }
        let Some(rt) = self.runtime.clone() else { return };
        let Some(detail) = model.review.identity.clone().filter(|d| Some(&d.entity_id) == model.selected.as_ref()
            && model.review.identity_editor.entity == d.entity_id) else { return };
        let entity = detail.entity_id.clone();
        let revision = detail.link.as_ref().map_or(0, |link| link.revision);
        let mut work = None;
        match intent {
            ReleaseIntent::History(Some(offset)) => work = Some(Work::History(offset)),
            ReleaseIntent::History(None) => { model.review.history = None; model.history = None; }
            ReleaseIntent::Identity(intent) => {
                let ed = &mut model.review.identity_editor;
                match intent {
                    I::OpenReference(reference) => {
                        if (detail.references.contains(&reference) || ed.preview.as_ref().is_some_and(|p|
                            p.references.contains(&reference) || p.current.references.contains(&reference))
                            || model.review.history.as_ref().is_some_and(|h| h.items.iter().any(|i| i.references.contains(&reference))))
                            && let Some(url) = reference.public_url() { cx.open_url(&url); }
                        return;
                    }
                    I::Read => { ed.close_comparison(); ed.invalid = false; ed.focus("read"); work = Some(Work::Reload); }
                    I::Cancel => {
                        let history = ed.preview.as_ref().is_some_and(|p| matches!(p.request.origin, Origin::History { .. }));
                        ed.close_comparison(); ed.focus(if history { "history" } else { "read" });
                    }
                    _ if ed.invalid => return,
                    I::Identify => work = Some(Work::Identify),
                    I::Menu(open) => {
                        if open { ed.highlight = match ed.filter() { "rejected" => 1, "confirmed" => 2, _ => 0 }; }
                        ed.menu = open;
                    }
                    I::Highlight(index) if ed.menu && index < 3 => ed.highlight = index,
                    I::Filter(filter) if matches!(filter.as_str(), "candidate" | "confirmed" | "rejected") => {
                        ed.filter = filter; ed.offset = 0; ed.close_comparison(); work = Some(Work::Reload);
                    }
                    I::Page(offset) if model.review.candidates.as_ref().is_some_and(|p| offset < p.total) => {
                        ed.offset = offset; ed.close_comparison(); work = Some(Work::Reload);
                    }
                    I::Candidate(index) => {
                        let Some(candidate) = model.review.candidates.as_ref().and_then(|p| p.items.get(index)) else { return };
                        let (Some(id), Some(candidate_revision)) = (candidate["id"].as_str(), candidate["revision"].as_i64()) else { return };
                        let request = Request { entity, link_revision: revision, origin: Origin::Candidate { id: id.into(), revision: candidate_revision } };
                        ed.close_comparison(); ed.message.clear(); work = Some(Work::Preview(request));
                    }
                    I::Historical(seq) => {
                        let Some(history) = model.review.history.as_ref().filter(|h| h.items.iter().any(|i| i.seq == seq && i.has_snapshot)) else { return };
                        let request = Request { entity, link_revision: history.link_revision,
                            origin: Origin::History { seq, input_version: history.input_version.clone() } };
                        ed.close_comparison(); ed.message.clear(); work = Some(Work::Preview(request));
                    }
                    I::Choice(rating, value) => {
                        let Some(impact) = ed.preview.as_ref().and_then(|p| if rating { p.rating.as_ref() } else { p.preference.as_ref() }) else { return };
                        if !impact.conflict || !(matches!(value.as_str(), "current" | "target" | "clear")
                            || !rating && value.strip_prefix("related:").is_some_and(|id| impact.related.iter().any(|r| r.entity == id))) { return; }
                        if rating { ed.choices.rating = Some(value); } else { ed.choices.preference = Some(value); }
                    }
                    I::Detach if detail.link.as_ref().is_some_and(|l| l.state == "confirmed") => {
                        ed.close_comparison(); ed.detaching = true; ed.focus("detach");
                    }
                    I::DetachNow if ed.detaching => {
                        let (Some(link), Some(stamp)) = (detail.link, ed.personal_stamp) else { return };
                        work = Some(Work::Detach(link, stamp));
                    }
                    I::Commit(decision) => {
                        let Some(preview) = ed.preview.clone() else { return };
                        if !match decision { Decision::Confirm => ed.can_confirm(), Decision::Attach => preview.attach, Decision::Reject => preview.can_reject() } { return; }
                        let mut choices = Choices::default();
                        if decision == Decision::Confirm {
                            let choice = |impact: &Option<review::Impact>, value: &Option<String>| impact.as_ref().map(|i|
                                value.clone().unwrap_or_else(|| if i.action == "carry" { "current" } else { "target" }.into()));
                            choices.rating = choice(&preview.rating, &ed.choices.rating);
                            choices.preference = choice(&preview.preference, &ed.choices.preference);
                        }
                        work = Some(Work::Decide(preview, decision, choices));
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        let Some(work) = work else {
            self.local_pages.update(cx, |p, cx| { p.model.artist_identity = model; cx.notify(); });
            return;
        };
        model.request = model.request.wrapping_add(1);
        let request = model.request;
        let artist_id = model.artist_id.clone();
        model.review.busy = true;
        model.review.identity_editor.saving = matches!(work, Work::Decide(..) | Work::Detach(..) | Work::Identify);
        model.pending = matches!(work, Work::Reload);
        model.error.clear();
        self.local_pages.update(cx, |p, cx| { p.model.artist_identity = model.clone(); cx.notify(); });
        let events = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = if matches!(work, Work::Identify) {
                rt.identify_requested_entity(&model.review.scope_entity).await.map_err(|e| e.to_string())
                    .map(|_| { model.review.busy = false; model.review.identity_editor.saving = false;
                        model.review.identity_editor.message = "已提交后台识别；结果到达后可在此复核".into(); model })
            } else {
                tokio::task::spawn_blocking(move || finish(&rt, model, work)).await
                    .map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()))
            };
            push_event(&events, AppEvent::ArtistIdentityLoaded { artist_id, request, result });
        }).detach();
    }
}
