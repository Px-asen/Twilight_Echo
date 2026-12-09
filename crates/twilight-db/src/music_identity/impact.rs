//! Resolve personal data before changing the identity link. Local rows survive detaching;
//! only the explicitly chosen value is written into the shared identity's slot.
use super::*;
use crate::{
    library::get_browse_revision_conn, personal::build_target_key, personal_target::resolve,
};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Related {
    pub entity: String,
    pub title: String,
    pub value: Value,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Impact {
    pub revision: i64,
    pub current: Option<Value>,
    pub target: Option<Value>,
    pub related: Vec<Related>,
    pub action: String,
    pub conflict: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Domain {
    Rating,
    Preference,
}
impl Domain {
    fn field(self) -> &'static str {
        if self == Self::Rating {
            "steps"
        } else {
            "state"
        }
    }
    fn fetch(self, c: &Connection, key: &str) -> DbResult<Option<Value>> {
        let sql = if self == Self::Rating {
            "SELECT steps,revision,updated_at FROM personal_rating_values WHERE target_key=?"
        } else {
            "SELECT state,revision,updated_at FROM personal_preference_values WHERE target_key=?"
        };
        Ok(c.query_row(sql,[key],|r|Ok(json!({(self.field()):if self==Self::Rating{json!(r.get::<_,Option<i64>>(0)?)}else{json!(r.get::<_,String>(0)?)},
       "revision":r.get::<_,i64>(1)?,"updatedAt":r.get::<_,i64>(2)?}))).optional()?)
    }
    pub(crate) fn impact(
        self,
        c: &Connection,
        id: &str,
        kind: CatalogKind,
        target: Option<&str>,
        refs: &[ExternalReference],
    ) -> DbResult<Option<Impact>> {
        if kind == CatalogKind::AlbumProject
            || self == Self::Rating && kind == CatalogKind::Artist
            || !c.query_row(
                "SELECT identity='source' FROM catalog_entities WHERE id=?",
                [id],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Ok(None);
        }
        let k = kind.as_str();
        let from = resolve(c, id, k)?;
        let own = self.fetch(c, &from.key)?;
        let next = target.map(|v| build_target_key("identity", k, v));
        let to = next
            .as_ref()
            .map(|s| self.fetch(c, s))
            .transpose()?
            .flatten();
        let mut related = Vec::new();
        if kind == CatalogKind::Artist {
            let mut st=c.prepare("WITH refs(provider,kind,id_type,value) AS (SELECT provider,kind,id_type,value FROM metadata_identity_refs WHERE target_id=?1 AND kind='artist' UNION SELECT json_extract(value,'$.provider'),json_extract(value,'$.kind'),json_extract(value,'$.idType'),json_extract(value,'$.value') FROM json_each(?2)) SELECT DISTINCT e.id,e.title FROM refs JOIN music_exploration_refs er USING(provider,kind,id_type,value) JOIN catalog_entities e ON e.id=er.entity_id WHERE e.kind='artist' AND e.identity='source' AND e.id<>?3 ORDER BY e.id")?;
            let mut r = st.query(params![target, serde_json::to_string(refs)?, id])?;
            while let Some(row) = r.next()? {
                let entity: String = row.get(0)?;
                let t = resolve(c, &entity, k)?;
                if t.scope == "entity"
                    && let Some(v) = self.fetch(c, &t.key)?
                {
                    related.push(Related {
                        entity,
                        title: row.get(1)?,
                        value: v,
                    });
                }
            }
            related.sort_by(|a, b| {
                b.value["updatedAt"]
                    .as_i64()
                    .cmp(&a.value["updatedAt"].as_i64())
                    .then_with(|| a.entity.cmp(&b.entity))
            });
        }
        let current = own.or_else(|| related.first().map(|s| s.value.clone()));
        let mut values = current
            .iter()
            .chain(related.iter().map(|r| &r.value))
            .chain(to.iter())
            .map(|s| &s[self.field()]);
        let conflict = values.next().is_some_and(|v| values.any(|w| w != v));
        let action = if conflict {
            "choose"
        } else if next.as_deref() == Some(&from.key) {
            "keep"
        } else if to.is_some() {
            "share"
        } else if current.is_some() {
            "carry"
        } else {
            "keep"
        };
        let revision = get_browse_revision_conn(
            c,
            if self == Self::Rating {
                "ratings"
            } else {
                "preferences"
            },
        )?;
        Ok(Some(Impact {
            revision,
            current,
            target: to,
            related,
            conflict,
            action: action.into(),
        }))
    }
    pub(crate) fn apply(
        self,
        c: &Connection,
        kind: CatalogKind,
        target: &str,
        impact: Option<&Impact>,
        choice: Option<&str>,
        now: i64,
    ) -> DbResult<()> {
        let Some(i) = impact else {
            if choice.is_some() {
                return Err(DbError::invalid_arg("此对象不支持该个人选择"));
            }
            return Ok(());
        };
        let field = self.field();
        let chosen = match choice {
            None if i.conflict => {
                return Err(DbError::invalid_arg("请分别处理个人评分与喜欢／禁播冲突"));
            }
            Some("target") => return Ok(()),
            Some("clear") => Some((
                if self == Self::Rating {
                    Value::Null
                } else {
                    json!("none")
                },
                "identity_clear",
            )),
            Some("current") => Some((
                i.current
                    .as_ref()
                    .ok_or_else(|| DbError::invalid_arg("没有可保留的当前值"))?[field]
                    .clone(),
                "identity_current",
            )),
            Some(s) if self == Self::Preference && s.starts_with("related:") => {
                let v = i
                    .related
                    .iter()
                    .find(|v| v.entity == s[8..])
                    .ok_or_else(|| DbError::invalid_arg("人物偏好来源已变化"))?;
                Some((v.value[field].clone(), "identity_current"))
            }
            Some(_) => return Err(DbError::invalid_arg("未知个人选择")),
            None if i.target.is_none() => i
                .current
                .as_ref()
                .map(|v| (v[field].clone(), "identity_carry")),
            None => None,
        };
        let Some((value, reason)) = chosen else {
            return Ok(());
        };
        if reason != "identity_clear" && i.target.as_ref().is_some_and(|v| v[field] == value) {
            return Ok(());
        }
        let key = build_target_key("identity", kind.as_str(), target);
        if self == Self::Rating {
            crate::music_ratings::store_value(c, &key, value.as_i64(), reason, now)
        } else {
            let state = value
                .as_str()
                .filter(|s| matches!(*s, "favorite" | "ban" | "none"))
                .ok_or_else(|| DbError::invalid_arg("无效偏好"))?;
            crate::music_preferences::store_value(
                c,
                &key,
                crate::PreferenceState::parse(state),
                reason,
                now,
            )
        }
    }
}
