use super::dsp_workspace_controller::Event;
use super::*;
use twilight_core::{eq_settings::HeadphoneCompensation, opra_catalog::Catalog};
use twilight_ui::workspaces::OpraProfileItem;
impl TwilightDesktopApp {
    pub(super) fn project_opra_search(&mut self) {
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let m = &mut s.dsp_workspace;
        let rows = self
            .dsp_domain
            .opra_catalog
            .as_ref()
            .map(|cat| {
                cat.search(&m.opra_query)
                    .into_iter()
                    .map(|p| {
                        let c = &p.correction;
                        OpraProfileItem {
                            id: c.eq_id.clone(),
                            vendor: c.vendor_name.clone(),
                            model: c.product_name.clone(),
                            target: c.details.clone(),
                            source: c.author.clone(),
                            band_count: c.bands.len(),
                            notes: if p.applicable() {
                                c.link.clone()
                            } else {
                                format!("不支持的滤波器：{}", p.unsupported.join(", "))
                            },
                            applicable: p.applicable(),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        m.opra_profiles = rows;
    }
    pub(super) fn load_opra(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.dsp_domain.opra_loading {
            return;
        }
        if !refresh && self.dsp_domain.opra_catalog.is_some() {
            self.project_opra_search();
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let path = rt.app().paths().data_dir.join("opra/database_v1.jsonl");
        let legacy = rt
            .app()
            .paths()
            .legacy_userdata_dir
            .as_ref()
            .map(|p| p.join("opra/database_v1.jsonl"));
        let q = self.event_queue.clone();
        self.dsp_domain.opra_loading = true;
        self.dsp_domain.opra_network = refresh;
        {
            let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            s.dsp_workspace.opra_status = if refresh {
                "正在更新 OPRA 数据库…"
            } else {
                "正在读取 OPRA 缓存… "
            }
            .into();
        }
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = async {
                let text = if refresh {
                    Some(twilight_core::twilight_network::opra::fetch_catalog_text().await?)
                } else {
                    None
                };
                tokio::task::spawn_blocking(move || {
                    if let Some(text) = text {
                        Catalog::cache(&text, &path).map_err(|e| e.to_string())
                    } else {
                        let read = if path.is_file() {
                            Some(path)
                        } else {
                            legacy.filter(|p| p.is_file())
                        };
                        match read {
                            Some(path) => Catalog::read(&path).map_err(|e| e.to_string()),
                            None => Ok(Catalog::default()),
                        }
                    }
                })
                .await
                .map_err(|e| e.to_string())?
            }
            .await
            .map(Arc::new);
            push_event(&q, AppEvent::DspDomainEvent(Event::OpraLoaded(result)));
        })
        .detach();
        cx.notify();
    }
    pub(super) fn apply_headphone(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        let run = (|| -> anyhow::Result<_> {
            let rt = self
                .runtime
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("音频引擎不可用"))?;
            anyhow::ensure!(
                !self.dsp_draft.as_ref().is_some_and(|d| d.dirty()),
                "请先应用或还原当前效果链草稿"
            );
            let native = rt
                .app()
                .playback()
                .native()
                .ok_or_else(|| anyhow::anyhow!("音频引擎不可用"))?;
            let correction = if let Some(key) = key {
                let p = self
                    .dsp_domain
                    .opra_catalog
                    .as_ref()
                    .and_then(|c| c.get(&key))
                    .ok_or_else(|| anyhow::anyhow!("找不到此 OPRA 配置，请刷新数据库"))?;
                anyhow::ensure!(p.applicable(), "该配置包含不支持的滤波器或无可用频段");
                let mut c = p.correction.clone();
                c.bands.truncate(32);
                c
            } else {
                HeadphoneCompensation {
                    enabled: false,
                    ..rt.app().settings().snapshot().headphone_compensation
                }
            };
            let base = native.dsp.rack_state();
            Ok(rt
                .app()
                .save_eq_rack(&base, base.clone(), None, Some(correction))?)
        })();
        match run {
            Ok((state, ack)) => self.load_confirmed_rack(state, ack),
            Err(err) => {
                let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                s.dsp_workspace.opra_status = err.to_string();
                s.dsp_workspace.status_message = err.to_string();
            }
        };
        cx.notify();
    }
}
