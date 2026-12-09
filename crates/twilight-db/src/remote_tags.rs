use super::*;
use serde_json::{Value, json};
pub fn remote_operation(db: &TwilightDb, name: &str, p: &Value) -> DbResult<Value> {
    let id = |key: &str| {
        p[key]
            .as_str()
            .ok_or_else(|| DbError::invalid_arg("缺少标签对象"))
    };
    let rev = |key: &str| {
        p[key]
            .as_i64()
            .ok_or_else(|| DbError::invalid_arg("缺少标签修订"))
    };
    if matches!(
        name,
        "tags.create" | "tags.rename" | "tags.delete" | "tags.member.set"
    ) {
        return db.write(|tx|{let now=now_epoch_ms();let mut deleted=false;
            let key=if name=="tags.create"{
                same(rev("tagsRevision")?,token(tx)?.tags_revision)?;let(display,norm)=name_value(id("name")?)?;unique(tx,&norm,"")?;
                let key=format!("tag:{}",uuid::Uuid::new_v4());tx.execute("INSERT INTO personal_tags(id,display_name,normalized_name,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",params![key,display,norm,now])?;key
            }else{let key=id("tagId")?.to_owned();let old=tag(tx,&key)?;
                match name{
                    "tags.rename"=>{same(rev("nameRevision")?,old.name_revision)?;let(display,norm)=name_value(id("name")?)?;unique(tx,&norm,&key)?;if display!=old.name{tx.execute("UPDATE personal_tags SET display_name=?2,normalized_name=?3,updated_at=?4 WHERE id=?1",params![key,display,norm,now])?;}},
                    "tags.delete"=>{same(rev("nameRevision")?,old.name_revision)?;same(rev("membersRevision")?,old.members_revision)?;tx.execute("DELETE FROM personal_tags WHERE id=?",[&key])?;deleted=true;},
                    "tags.member.set"=>{same(rev("membersRevision")?,old.members_revision)?;let target=entity(tx,id("entityId")?)?;let changed=if p["present"]==true{tx.execute("INSERT OR IGNORE INTO personal_tag_assignments(tag_id,target_key,created_at,updated_at) VALUES(?1,?2,?3,?3)",params![key,target,now])?}else{tx.execute("DELETE FROM personal_tag_assignments WHERE tag_id=?1 AND target_key=?2",params![key,target])?};if changed>0{tx.execute("UPDATE personal_tags SET updated_at=?2 WHERE id=?1",params![key,now])?;tx.execute("INSERT INTO personal_tag_history(tag_id,target_key,action,changed_at) VALUES(?1,?2,?3,?4)",params![key,target,if p["present"]==true{"add"}else{"remove"},now])?;}},_=>unreachable!()}
                key
            };
            if deleted{Ok(json!({"token":token(tx)?,"deletedId":key}))}else{Ok(json!({"token":token(tx)?,"tag":tag(tx,&key)?}))}
        });
    }
    db.read(|c|{let tx=c.unchecked_transaction()?;let current=token(&tx)?;if let Some(v)=p.get("token"){fence(&serde_json::from_value(v.clone())?,&current)?;}
        let offset=p["offset"].as_u64().unwrap_or(0) as usize;let limit=p["limit"].as_u64().unwrap_or(50) as usize;
        match name{
            "tags.list"|"tags.entity"=>{let search=crate::focus_store::normalize_focus_name(p["search"].as_str().unwrap_or(""));
                let target=if name=="tags.entity"{Some(entity(&tx,id("entityId")?)?)}else{None};
                let from="FROM personal_tags t WHERE instr(t.normalized_name,?1)>0 AND (?2 IS NULL OR EXISTS(SELECT 1 FROM personal_tag_assignments m WHERE m.tag_id=t.id AND m.target_key=?2))";
                let total:i64=tx.query_row(&format!("SELECT count(*) {from}"),params![search,target],|r|r.get(0))?;
                let mut st=tx.prepare(&format!("SELECT {COLS} {from} ORDER BY t.normalized_name,t.id LIMIT ?3 OFFSET ?4"))?;
                let items=st.query_map(params![search,target,limit,offset],decode)?.collect::<rusqlite::Result<Vec<_>>>()?;
                let mut out=json!({"token":current,"offset":offset,"total":total,"items":items});if name=="tags.entity"{out["entityId"]=p["entityId"].clone()}Ok(out)
            },
            "tags.members"=>{let t=tag(&tx,id("tagId")?)?;let mut st=tx.prepare(include_str!("tag_members.sql"))?;
                let items=st.query_map(params![t.id,limit,offset],|r|{let count=r.get::<_,usize>(4)?;Ok(json!({"id":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,"artist":r.get::<_,String>(3)?,"sourceCount":count,"inLibrary":count>0}))})?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(json!({"token":current,"total":t.member_count,"tag":t,"offset":offset,"items":items}))
            },
            "tags.recordings"=>{let t=tag(&tx,id("tagId")?)?;let page=recordings(&tx,&t.id,offset,limit)?;Ok(json!({"token":current,"tag":t,"offset":offset,"total":page.total,"items":page.items}))},
            _=>Err(DbError::invalid_arg("未知标签操作"))
        }
    })
}
