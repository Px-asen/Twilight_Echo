use crate::{CoreError, CoreResult, eq_settings::HeadphoneCompensation};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
pub const CATALOG_URL: &str = "https://opra.roonlabs.net/database_v1.jsonl";
pub const ATTRIBUTION: &str = "https://github.com/opra-project/OPRA";
#[derive(Clone, Debug)]
pub struct Profile {
    pub correction: HeadphoneCompensation,
    pub unsupported: Vec<String>,
    search_key: String,
}
impl Profile {
    pub fn applicable(&self) -> bool {
        self.unsupported.is_empty() && !self.correction.bands.is_empty()
    }
}
#[derive(Default, Debug)]
pub struct Catalog {
    rows: Vec<Profile>,
    by_id: HashMap<String, usize>,
}
fn label(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").trim().into()
}
fn normalize(s: &str) -> String {
    s.nfkd()
        .filter(|&c| !is_combining_mark(c))
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect()
}
impl Catalog {
    pub fn parse(text: &str) -> Self {
        let mut vendors = HashMap::new();
        let mut products = HashMap::new();
        let mut raw = Vec::new();
        let mut indexes = HashMap::new();
        for l in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(l) else {
                continue;
            };
            let id = label(&v, "id");
            let d = &v["data"];
            if id.is_empty() || !d.is_object() {
                continue;
            }
            match v["type"].as_str() {
                Some("vendor") => {
                    let name = label(d, "name");
                    vendors.insert(id.clone(), if name.is_empty() { id } else { name });
                }
                Some("product") => {
                    let name = label(d, "name");
                    products.insert(
                        id.clone(),
                        (
                            if name.is_empty() { id } else { name },
                            label(d, "vendor_id"),
                        ),
                    );
                }
                Some("eq") => {
                    if let Some(&i) = indexes.get(&id) {
                        raw[i] = (id, d.clone());
                    } else {
                        indexes.insert(id.clone(), raw.len());
                        raw.push((id, d.clone()));
                    }
                }
                _ => {}
            }
        }
        let mut out = Self::default();
        for (id, d) in raw {
            let product_id = label(&d, "product_id");
            let (name, vendor_id) = products
                .get(&product_id)
                .cloned()
                .unwrap_or_else(|| (product_id.clone(), String::new()));
            let vendor = vendors.get(&vendor_id).cloned().unwrap_or(vendor_id);
            let author = label(&d, "author");
            let details = label(&d, "details");
            let link = label(&d, "link");
            let mut unsupported = BTreeSet::new();
            let mut bands = Vec::new();
            for b in d["parameters"]["bands"].as_array().into_iter().flatten() {
                let t = label(b, "type");
                let ft = match t.as_str() {
                    "peak_dip" => "peak",
                    "low_shelf" => "lowShelf",
                    "high_shelf" => "highShelf",
                    _ => {
                        if !t.is_empty() {
                            unsupported.insert(t);
                        }
                        continue;
                    }
                };
                if let (Some(frequency), Some(gain), Some(q)) = (
                    b["frequency"].as_f64(),
                    b["gain_db"].as_f64(),
                    b["q"].as_f64(),
                ) {
                    bands.push(tae::EqBand {
                        frequency: frequency.clamp(10., 96000.),
                        gain: gain.clamp(-24., 24.),
                        q: q.clamp(0.1, 20.),
                        filter_type: ft.into(),
                        enabled: true,
                        channel_mask: Some(u32::MAX),
                    });
                }
            }
            let key = normalize(&format!("{vendor} {name} {author} {details}"));
            let correction = HeadphoneCompensation {
                enabled: true,
                product_id,
                product_name: name,
                vendor_name: vendor,
                eq_id: id.clone(),
                author: if author.is_empty() {
                    "Unknown".into()
                } else {
                    author
                },
                details,
                link: if link.is_empty() {
                    ATTRIBUTION.into()
                } else {
                    link
                },
                preamp_db: d["parameters"]["gain_db"]
                    .as_f64()
                    .unwrap_or(0.)
                    .clamp(-24., 24.),
                bands,
            };
            out.by_id.insert(id, out.rows.len());
            out.rows.push(Profile {
                correction,
                unsupported: unsupported.into_iter().collect(),
                search_key: key,
            });
        }
        out
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.by_id.get(id).map(|i| &self.rows[*i])
    }
    pub fn search(&self, query: &str) -> Vec<&Profile> {
        let q = normalize(query);
        let terms: Vec<_> = q.split_whitespace().collect();
        if terms.is_empty() {
            return vec![];
        };
        self.rows
            .iter()
            .filter(|p| terms.iter().all(|t| p.search_key.contains(t)))
            .take(30)
            .collect()
    }
    pub fn read(path: &Path) -> CoreResult<Self> {
        let text = std::fs::read_to_string(path)?;
        Ok(Self::parse(&text))
    }
    pub fn cache(text: &str, path: &Path) -> CoreResult<Self> {
        Self::cache_for(text, path, crate::i18n::AppLocale::ZhCn)
    }
    pub fn cache_for(
        text: &str,
        path: &Path,
        locale: crate::i18n::AppLocale,
    ) -> CoreResult<Self> {
        let catalog = Self::parse(text);
        if catalog.rows.is_empty() {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "OPRA 数据库没有可用的 EQ 条目",
                "OPRA database has no usable EQ entries",
            )));
        }
        let dir = path
            .parent()
            .ok_or_else(|| {
                CoreError::invalid_arg(crate::i18n::pick(
                    locale,
                    "OPRA 缓存目录不可用",
                    "OPRA cache directory is unavailable",
                ))
            })?;
        std::fs::create_dir_all(dir)?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        use std::io::Write as _;
        f.write_all(text.as_bytes())?;
        f.as_file().sync_all()?;
        f.persist(path).map_err(|e| e.error)?;
        Ok(catalog)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joins_records_searches_and_keeps_last_valid_cache() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("opra/database_v1.jsonl");
        let t = r#"{"id":"e","type":"eq","data":{"product_id":"p","parameters":{"gain_db":-3.5,"bands":[{"type":"peak_dip","frequency":100,"gain_db":-4,"q":1}]}}}
{"id":"p","type":"product","data":{"name":"Référence 100","vendor_id":"v"}}
{"id":"v","type":"vendor","data":{"name":"Test Manufacturer"}}
{"id":"u","type":"eq","data":{"product_id":"p","parameters":{"bands":[{"type":"not_supported","frequency":44,"q":1,"gain_db":3}]}}}"#;
        let c = Catalog::cache(t, &p).unwrap();
        assert_eq!(c.search("MANU refer").len(), 2);
        assert!(c.search("").is_empty());
        assert!(c.get("e").unwrap().applicable());
        assert!(!c.get("u").unwrap().applicable());
        assert!(Catalog::cache("garbage", &p).is_err());
        assert_eq!(
            Catalog::read(&p)
                .unwrap()
                .get("e")
                .unwrap()
                .correction
                .preamp_db,
            -3.5
        );
    }
}
