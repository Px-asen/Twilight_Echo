use super::*;
use twilight_core::twilight_db::personal_artwork::Bitmap;

pub(super) struct Draft {
    pub operation: &'static str,
    pub mode: &'static str,
    pub value: String,
    pub language: String,
    pub revision: i64,
    pub entity: String,
    pub provider: Option<String>,
    pub image: Option<Bitmap>,
    pub preview: Option<Arc<gpui::Image>>,
    pub saving: bool,
}
impl Panel {
    pub(super) fn begin(
        &mut self,
        operation: &'static str,
        mode: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(entity) = self.detail["entityId"].as_str() else {
            return;
        };
        self.draft = Some(Draft {
            operation,
            mode,
            value: if mode == "value" && self.detail["override"]["mode"] == "value" {
                self.detail["override"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .into()
            } else {
                String::new()
            },
            language: self.detail["override"]["language"]
                .as_str()
                .or(self.snapshot["report"]["language"].as_str())
                .unwrap_or("zh-Hans")
                .into(),
            revision: self.detail["revision"].as_i64().unwrap_or(0),
            entity: entity.into(),
            provider: self.detail["sourcePreference"]["provider"]
                .as_str()
                .map(str::to_owned),
            image: None,
            preview: None,
            saving: false,
        });
        self.notice.clear();
        self.detail_error.clear();
        cx.notify();
    }
    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &mut self.draft else { return };
        if d.saving {
            return;
        }
        let mut request = json!({"entityId":d.entity,"revision":d.revision,"language":d.language});
        if d.operation == "source" {
            request["provider"] = json!(d.provider);
        } else {
            request["mode"] = json!(d.mode);
            if d.mode == "value" {
                if d.operation == "text" {
                    if d.value.trim().is_empty() || d.value.encode_utf16().count() > 20_000 {
                        return;
                    }
                    request["value"] = json!(d.value);
                } else {
                    let Some(image) = &d.image else { return };
                    request["dataUrl"] = json!(image.data_url());
                }
            }
        }
        let q = json!({"operation":d.operation,"request":request});
        d.saving = true;
        let rt = self.rt.clone();
        let generation = self.detail_request;
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            rt.library_health("edit", q)
                .await
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let r = job.await.map_err(|e| e.to_string()).and_then(|v| v);
            let _ = this.update(cx, |s, cx| {
                if generation != s.detail_request {
                    return;
                }
                match r {
                    Ok(v) => {
                        s.detail = v;
                        s.snapshot["outdated"] = json!(true);
                        s.draft = None;
                        s.notice = "个人资料已保存".into();
                    }
                    Err(e) => {
                        if let Some(d) = &mut s.draft {
                            d.saving = false;
                        }
                        s.read_detail(cx);
                        s.detail_error = e;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn pick_image(&mut self, cx: &mut Context<Self>) {
        self.begin("artwork", "value", cx);
        let Some(d) = &mut self.draft else { return };
        d.saving = true;
        let generation = self.detail_request;
        let picker = cx.prompt_for_filtered_paths(
            gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("打开".into()),
            },
            (
                "静态图片 (PNG、JPEG、WebP)",
                "*.png;*.jpg;*.jpeg;*.jfif;*.jpe;*.webp",
            ),
        );
        cx.spawn(async move |this, cx| {
            let result = async {
                let paths = picker
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let Some(path) = paths.and_then(|mut p| p.pop()) else {
                    return Ok(None);
                };
                let mime = match path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase()
                    .as_str()
                {
                    "png" => "image/png",
                    "jpg" | "jpeg" | "jfif" | "jpe" => "image/jpeg",
                    "webp" => "image/webp",
                    _ => return Err("请选择静态 PNG、JPEG、WebP 图片".into()),
                };
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                let bitmap = Bitmap::decode(&bytes, mime).map_err(str::to_owned)?;
                Ok::<_, String>(Some(bitmap))
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.detail_request {
                    return;
                }
                match result {
                    Ok(Some(image)) => {
                        if let Some(d) = &mut s.draft {
                            d.preview = Some(Arc::new(gpui::Image::from_bytes(
                                gpui::ImageFormat::Png,
                                image.thumbnail().to_vec(),
                            )));
                            d.image = Some(image);
                            d.saving = false;
                        }
                    }
                    Ok(None) => s.draft = None,
                    Err(e) => {
                        s.draft = None;
                        s.detail_error = e;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
