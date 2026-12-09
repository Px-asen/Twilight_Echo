use super::*;
use crate::album_rating::IdentityIntent as I;
use twilight_core::twilight_db::music_identity::{
    self as id,
    review::{self, Choices, Decision, Origin, Request},
};

fn refresh(rt: &TwilightRuntime, m: &mut ReleaseModel) -> Result<(), String> {
    let db = rt.app().db();
    m.identity = Some(id::detail(db, &m.scope_entity).map_err(|e| e.to_string())?);
    m.candidates = Some(
        id::candidates(
            db,
            &m.scope_entity,
            Some(m.identity_editor.filter()),
            m.identity_editor.offset,
            6,
        )
        .map_err(|e| e.to_string())?,
    );
    m.identity_editor.entity = m.scope_entity.clone();
    m.identity_editor.personal_stamp = Some(review::personal_stamp(db).map_err(|e| e.to_string())?);
    m.identity_editor.invalid = false;
    Ok(())
}
impl Panel {
    pub(super) fn load_identity(&mut self, entity: String, cx: &mut Context<Self>) {
        self.identity_entity = Some(entity.clone());
        self.identity = ReleaseModel {
            scope_entity: entity.clone(),
            generation: self.identity.generation + 1,
            ..Default::default()
        };
        self.handle_identity(ReleaseIntent::Identity(I::Read), cx);
    }
    pub(super) fn handle_identity(&mut self, intent: ReleaseIntent, cx: &mut Context<Self>) {
        if self.identity.busy {
            return;
        }
        let mut m = self.identity.clone();
        let entity = m.scope_entity.clone();
        if entity.is_empty() {
            return;
        }
        let rt = self.rt.clone();
        match &intent {
            ReleaseIntent::Identity(I::OpenReference(reference)) => {
                if let Some(url) = reference.public_url() {
                    cx.open_url(&url);
                }
                return;
            }
            ReleaseIntent::Identity(I::Menu(open)) => {
                self.identity.identity_editor.menu = *open;
                cx.notify();
                return;
            }
            ReleaseIntent::Identity(I::Highlight(index)) => {
                self.identity.identity_editor.highlight = *index;
                cx.notify();
                return;
            }
            ReleaseIntent::Identity(I::Choice(rating, value)) => {
                if *rating {
                    self.identity.identity_editor.choices.rating = Some(value.clone());
                } else {
                    self.identity.identity_editor.choices.preference = Some(value.clone());
                }
                cx.notify();
                return;
            }
            ReleaseIntent::Identity(I::Cancel) => {
                self.identity.identity_editor.close_comparison();
                cx.notify();
                return;
            }
            ReleaseIntent::Identity(I::Detach) => {
                self.identity.identity_editor.close_comparison();
                self.identity.identity_editor.detaching = true;
                cx.notify();
                return;
            }
            _ => {}
        }
        self.identity.busy = true;
        self.identity.error.clear();
        let generation = self.identity.generation;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            let db = rt.app().db();
            let revision = m
                .identity
                .as_ref()
                .and_then(|v| v.link.as_ref())
                .map_or(0, |l| l.revision);
            match intent {
                ReleaseIntent::History(Some(offset)) => {
                    m.history =
                        Some(id::history(db, &entity, offset, 6).map_err(|e| e.to_string())?)
                }
                ReleaseIntent::History(None) => m.history = None,
                ReleaseIntent::Identity(I::Filter(filter)) => {
                    m.identity_editor.filter = filter;
                    m.identity_editor.offset = 0;
                    m.identity_editor.close_comparison();
                }
                ReleaseIntent::Identity(I::Page(offset)) => {
                    m.identity_editor.offset = offset;
                    m.identity_editor.close_comparison();
                }
                ReleaseIntent::Identity(I::Candidate(index)) => {
                    let candidate = m
                        .candidates
                        .as_ref()
                        .and_then(|p| p.items.get(index))
                        .ok_or("候选已变化")?;
                    let request = Request {
                        entity: entity.clone(),
                        link_revision: revision,
                        origin: Origin::Candidate {
                            id: candidate["id"].as_str().ok_or("候选已变化")?.into(),
                            revision: candidate["revision"].as_i64().ok_or("候选已变化")?,
                        },
                    };
                    m.identity_editor.preview = Some(Box::new(
                        review::preview(db, &request).map_err(|e| e.to_string())?,
                    ));
                    m.identity_editor.focus("compare");
                }
                ReleaseIntent::Identity(I::Historical(seq)) => {
                    let history = m.history.as_ref().ok_or("历史已变化")?;
                    let request = Request {
                        entity: entity.clone(),
                        link_revision: history.link_revision,
                        origin: Origin::History {
                            seq,
                            input_version: history.input_version.clone(),
                        },
                    };
                    m.identity_editor.preview = Some(Box::new(
                        review::preview(db, &request).map_err(|e| e.to_string())?,
                    ));
                    m.identity_editor.focus("compare");
                }
                ReleaseIntent::Identity(I::Commit(decision)) => {
                    let p = m.identity_editor.preview.as_ref().ok_or("请先核对候选")?;
                    if decision == Decision::Confirm && !m.identity_editor.can_confirm() {
                        return Err("请先处理个人资料选择".into());
                    }
                    let mut choices = Choices::default();
                    if decision == Decision::Confirm {
                        let choose = |impact: &Option<review::Impact>, value: &Option<String>| {
                            impact.as_ref().map(|i| {
                                value.clone().unwrap_or_else(|| {
                                    if i.action == "carry" {
                                        "current"
                                    } else {
                                        "target"
                                    }
                                    .into()
                                })
                            })
                        };
                        choices.rating = choose(&p.rating, &m.identity_editor.choices.rating);
                        choices.preference =
                            choose(&p.preference, &m.identity_editor.choices.preference);
                    }
                    review::decide(
                        db,
                        p,
                        decision,
                        &choices,
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .map_err(|e| e.to_string())?;
                    m.identity_editor.close_comparison();
                    m.identity_editor.message = match decision {
                        Decision::Reject => "候选已拒绝；可在“已拒绝”中重新复核",
                        Decision::Attach => "已补充网易云引用，原身份与资料保留",
                        Decision::Confirm => "身份关联已确认",
                    }
                    .into();
                }
                ReleaseIntent::Identity(I::DetachNow) => {
                    let link = m
                        .identity
                        .as_ref()
                        .and_then(|v| v.link.as_ref())
                        .ok_or("身份关联已变化")?;
                    id::detach_reviewed(
                        db,
                        &link.id,
                        link.revision,
                        m.identity_editor.personal_stamp.ok_or("资料已变化")?,
                        chrono::Utc::now().timestamp_millis(),
                    )
                    .map_err(|e| e.to_string())?;
                    m.identity_editor.close_comparison();
                    m.identity_editor.message = "已解除身份关联".into();
                }
                ReleaseIntent::Identity(I::Identify) => {
                    rt.identify_requested_entity(&entity)
                        .await
                        .map_err(|e| e.to_string())?;
                    m.identity_editor.message = "已提交身份查询".into();
                }
                ReleaseIntent::Identity(I::UpdateMetadata) => {
                    rt.update_requested_metadata(&entity, "zh-Hans")
                        .await
                        .map_err(|e| e.to_string())?;
                }
                _ => {}
            }
            refresh(&rt, &mut m)?;
            m.busy = false;
            Ok::<_, String>(m)
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if generation != s.identity.generation {
                    return;
                }
                s.identity.busy = false;
                match r {
                    Ok(m) => {
                        s.identity = m;
                        s.read_inbox(cx);
                        if !s.selected.is_null() {
                            s.read_detail(cx);
                        }
                    }
                    Err(e) => s.identity.error = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
