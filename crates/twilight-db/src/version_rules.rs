//! Source/version relationships are manual, non-destructive rules. A preview computes
//! a new graph; it never changes files, playlist entries or the durable graph.
use crate::{DbError, DbResult};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Tracks,
    Albums,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    Sources,
    Family,
    Split,
    Reset,
    Label,
    PreferSource,
    PreferVersion,
    ClearPreference,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: String,
    pub label: String,
    pub sources: Vec<String>,
    pub preferred_source: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Family {
    pub id: String,
    pub versions: Vec<String>,
    pub preferred_version: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Domain {
    pub versions: Vec<Version>,
    pub families: Vec<Family>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    pub tracks: Domain,
    pub albums: Domain,
}
const MAX_UNITS: usize = 8 * 1024 * 1024;
fn check(ok: bool, message: &str) -> DbResult<()> {
    if ok {
        Ok(())
    } else {
        Err(DbError::invalid_arg(message))
    }
}
fn units(v: &str) -> usize {
    v.encode_utf16().count()
}
fn unique<T: Clone + std::hash::Hash + Eq>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|i| seen.insert(i.clone()))
        .collect()
}
impl Graph {
    pub fn domain(&self, scope: Scope) -> &Domain {
        match scope {
            Scope::Tracks => &self.tracks,
            Scope::Albums => &self.albums,
        }
    }
    fn domain_mut(&mut self, scope: Scope) -> &mut Domain {
        match scope {
            Scope::Tracks => &mut self.tracks,
            Scope::Albums => &mut self.albums,
        }
    }
    /// Electron's core_state rows, flattened by the existing read-only importer.
    pub fn from_rows(raw: &str) -> DbResult<Self> {
        let rows: serde_json::Map<String, serde_json::Value> = serde_json::from_str(raw)?;
        let mut g = Self::default();
        for (key, value) in rows {
            let mut fields = key.splitn(3, ':');
            let scope = match fields.next() {
                Some("tracks") => Scope::Tracks,
                Some("albums") => Scope::Albums,
                _ => continue,
            };
            let kind = fields.next();
            if fields.next().is_none() {
                continue;
            }
            let d = g.domain_mut(scope);
            match kind {
                Some("versions") => d.versions.push(serde_json::from_value(value)?),
                Some("families") => d.families.push(serde_json::from_value(value)?),
                _ => {}
            }
        }
        g.tracks.validate()?;
        g.albums.validate()?;
        g.check_size()?;
        Ok(g)
    }
    pub fn preview(
        &self,
        scope: Scope,
        op: Operation,
        keys: &[String],
        label: &str,
        mut new_id: impl FnMut() -> String,
    ) -> DbResult<Self> {
        let keys = unique(keys.iter().cloned());
        check(!keys.is_empty(), "请先选择来源")?;
        let label =
            label.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
        check(units(label) <= 100, "版本标签最多 100 字")?;
        if matches!(op, Operation::Sources | Operation::Family) {
            check(keys.len() >= 2, "请至少选择两个来源或版本")?
        }
        if matches!(
            op,
            Operation::Label
                | Operation::PreferSource
                | Operation::PreferVersion
                | Operation::ClearPreference
        ) {
            check(keys.len() == 1, "此操作只选择一个来源")?
        }
        let mut next = self.clone();
        let d = next.domain_mut(scope);
        let selected: HashSet<_> = keys.iter().collect();
        if matches!(op, Operation::Split | Operation::Reset) {
            for v in &mut d.versions {
                v.sources.retain(|s| !selected.contains(s));
                if v.preferred_source
                    .as_ref()
                    .is_some_and(|s| selected.contains(s))
                {
                    v.preferred_source = None
                }
            }
            if op == Operation::Split {
                for k in &keys {
                    d.versions.push(Version::single(new_id(), label, k));
                }
            }
        } else {
            let mut by_source: HashMap<String, usize> = d
                .versions
                .iter()
                .enumerate()
                .flat_map(|(i, v)| v.sources.iter().cloned().map(move |s| (s, i)))
                .collect();
            let indices = unique(keys.iter().map(|k| {
                *by_source.entry(k.clone()).or_insert_with(|| {
                    let i = d.versions.len();
                    d.versions.push(Version::single(new_id(), label, k));
                    i
                })
            }));
            let first = indices[0];
            let target = d.versions[first].id.clone();
            match op {
                Operation::Sources => {
                    let ids: HashSet<_> =
                        indices.iter().map(|&i| d.versions[i].id.clone()).collect();
                    let sources = indices
                        .iter()
                        .flat_map(|&i| std::mem::take(&mut d.versions[i].sources))
                        .collect();
                    d.versions[first].sources = sources;
                    if !label.is_empty() {
                        d.versions[first].label = label.to_owned()
                    }
                    for f in &mut d.families {
                        f.versions = unique(
                            std::mem::take(&mut f.versions)
                                .into_iter()
                                .map(|v| if ids.contains(&v) { target.clone() } else { v }),
                        );
                        if f.preferred_version
                            .as_ref()
                            .is_some_and(|v| ids.contains(v))
                        {
                            f.preferred_version = Some(target.clone())
                        }
                    }
                    let mut merged = Vec::new();
                    let mut owner = None;
                    for f in &d.families {
                        if f.versions.contains(&target) {
                            owner.get_or_insert(f.id.clone());
                            merged.extend(f.versions.iter().cloned());
                        }
                    }
                    if let Some(owner) = owner {
                        d.families
                            .retain(|f| f.id == owner || !f.versions.contains(&target));
                        d.families
                            .iter_mut()
                            .find(|f| f.id == owner)
                            .unwrap()
                            .versions = unique(merged);
                    }
                }
                Operation::Family => {
                    let mut ids = indices
                        .iter()
                        .map(|&i| d.versions[i].id.clone())
                        .collect::<Vec<_>>();
                    let chosen: HashSet<_> = ids.iter().cloned().collect();
                    let mut first_family = None;
                    d.families.retain(|f| {
                        if f.versions.iter().any(|id| chosen.contains(id)) {
                            first_family.get_or_insert((f.id.clone(), f.preferred_version.clone()));
                            ids.extend(f.versions.iter().cloned());
                            false
                        } else {
                            true
                        }
                    });
                    let versions = unique(ids);
                    check(versions.len() >= 2, "所选来源已属于同一版本，请先拆分")?;
                    let (id, preferred_version) = first_family.unwrap_or_else(|| (new_id(), None));
                    d.families.push(Family {
                        id,
                        versions,
                        preferred_version,
                    });
                }
                Operation::Label => {
                    check(!label.is_empty(), "请输入版本标签")?;
                    d.versions[first].label = label.to_owned();
                }
                Operation::PreferSource => {
                    d.versions[first].preferred_source = Some(keys[0].clone())
                }
                Operation::PreferVersion | Operation::ClearPreference => {
                    let family = d.families.iter_mut().find(|f| f.versions.contains(&target));
                    if op == Operation::PreferVersion {
                        family
                            .ok_or_else(|| DbError::invalid_arg("请先关联不同版本"))?
                            .preferred_version = Some(target);
                    } else {
                        d.versions[first].preferred_source = None;
                        if let Some(f) = family {
                            f.preferred_version = None
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        d.versions.retain(|v| !v.sources.is_empty());
        let ids: HashSet<_> = d.versions.iter().map(|v| &v.id).collect();
        for f in &mut d.families {
            f.versions.retain(|id| ids.contains(id));
            if f.preferred_version
                .as_ref()
                .is_some_and(|v| !ids.contains(v))
            {
                f.preferred_version = None
            }
        }
        d.families.retain(|f| f.versions.len() >= 2);
        d.validate()?;
        next.check_size()?;
        Ok(next)
    }
    fn check_size(&self) -> DbResult<()> {
        #[derive(Serialize)]
        struct Document<'a> {
            version: u8,
            tracks: &'a Domain,
            albums: &'a Domain,
        }
        check(
            units(&serde_json::to_string(&Document {
                version: 1,
                tracks: &self.tracks,
                albums: &self.albums,
            })?) <= MAX_UNITS,
            "版本记录超过 8 MiB",
        )
    }
}
impl Version {
    fn single(id: String, label: &str, key: &str) -> Self {
        Self {
            id,
            label: if label.is_empty() {
                "未命名版本"
            } else {
                label
            }
            .into(),
            sources: vec![key.into()],
            preferred_source: None,
        }
    }
}
impl Domain {
    fn validate(&self) -> DbResult<()> {
        let (mut ids, mut sources, mut family_ids, mut assigned) = (
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
        );
        for v in &self.versions {
            check(
                !v.id.is_empty()
                    && ids.insert(&v.id)
                    && units(&v.label) <= 100
                    && !v.sources.is_empty(),
                "版本信息无效",
            )?;
            for s in &v.sources {
                check(
                    !s.is_empty() && units(s) <= 8192 && sources.insert(s),
                    "来源身份重复或无效",
                )?;
            }
            check(
                v.preferred_source
                    .as_ref()
                    .is_none_or(|s| v.sources.contains(s)),
                "偏好来源不属于该版本",
            )?;
        }
        check(
            ids.len() <= 20_000 && sources.len() <= 40_000,
            "版本记录超过上限",
        )?;
        for f in &self.families {
            check(
                !f.id.is_empty() && family_ids.insert(&f.id) && f.versions.len() >= 2,
                "版本集合无效",
            )?;
            for id in &f.versions {
                check(ids.contains(id) && assigned.insert(id), "版本集合引用无效")?;
            }
            check(
                f.preferred_version
                    .as_ref()
                    .is_none_or(|id| f.versions.contains(id)),
                "偏好版本不属于该集合",
            )?;
        }
        Ok(())
    }
    pub fn preferred<'a>(&'a self, key: &'a str) -> DbResult<&'a str> {
        let Some(current) = self
            .versions
            .iter()
            .find(|v| v.sources.iter().any(|s| s == key))
        else {
            return Ok(key);
        };
        let version = self
            .families
            .iter()
            .find(|f| f.versions.contains(&current.id))
            .and_then(|f| f.preferred_version.as_ref())
            .and_then(|id| self.versions.iter().find(|v| &v.id == id))
            .unwrap_or(current);
        if let Some(s) = &version.preferred_source {
            Ok(s)
        } else if version.sources.iter().any(|s| s == key) {
            Ok(key)
        } else if version.sources.len() == 1 {
            Ok(&version.sources[0])
        } else {
            Err(DbError::invalid_arg(
                "该版本有多个来源，请先明确选择偏好来源",
            ))
        }
    }
}
