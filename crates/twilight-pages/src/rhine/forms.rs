use super::{
    view::{Palette, UiAction},
    *,
};
use gpui::{prelude::*, *};
use twilight_ui::BohrInput;
impl RhineView {
    pub(super) fn draft(&self, key: &str) -> String {
        self.drafts.get(key).cloned().unwrap_or_default()
    }
    pub(super) fn field(
        &self,
        key: impl Into<String>,
        label: &str,
        placeholder: &str,
        multiline: bool,
        secret: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = key.into();
        let p = Palette::from_tone(self.preferences.theme);
        let weak = cx.entity().downgrade();
        let focus = w
            .use_keyed_state(format!("rhine-field-{key}"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let mut input = BohrInput::new(format!("rhine-input-{key}"), self.draft(&key))
            .w_full()
            .h(px(36.))
            .font_size(13.)
            .bg(p.page)
            .text_color(p.ink)
            .border_color(p.line)
            .placeholder(placeholder.to_owned())
            .masked(secret)
            .track_focus(focus)
            .on_change(move |value, _, cx| {
                let _ = weak.update(cx, |v, cx| {
                    if key == "metadata-json" {
                        v.host_results.remove("music.metadata.preview");
                        v.host_results.remove("music.metadata.reconcile");
                    }
                    v.drafts.insert(key.clone(), value);
                    cx.notify();
                });
            });
        if multiline {
            input = input.multiline(4).h(px(112.));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .mb(px(12.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(label.to_owned()),
            )
            .child(input)
    }
    pub(super) fn submit_form(&mut self, kind: &str, cx: &mut Context<Self>) {
        use serde_json::json;
        if kind == "online-search" {
            let id = self.draft("online-provider");
            if !self
                .host_results
                .get("online.providers")
                .and_then(Value::as_array)
                .is_some_and(|rows| rows.iter().any(|r| r["id"] == id))
            {
                self.host_errors.insert(
                    "online.search".into(),
                    "请选择已启用的音源，或等待音源列表加载。".into(),
                );
                cx.notify();
                return;
            }
        }
        let (method, args) = match kind {
            "theme" => (
                "themes.create",
                json!({"template":self.drafts.get("theme-template").map_or("minimal",String::as_str)}),
            ),
            "dsp" => (
                "dsp.create",
                json!({"template":self.drafts.get("dsp-template").map_or("transparent",String::as_str),"name":self.draft("dsp-name")}),
            ),
            "playlist" => (
                "library.createPlaylist",
                json!({"name":self.draft("playlist-name").trim()}),
            ),
            "radio" => (
                "radio.add",
                json!({"name":self.draft("radio-name"),"url":self.draft("radio-url"),"allowInsecureHttp":self.draft("radio-http")=="true"}),
            ),
            "radio-search" => ("radio.search", json!({"query":self.draft("radio-query")})),
            "radio-import" => (
                "radio.import",
                json!({"content":self.draft("radio-content"),"allowInsecureHttp":self.draft("radio-http")=="true"}),
            ),
            "podcast" => (
                "podcasts.subscribe",
                json!({"url":self.draft("podcast-url")}),
            ),
            "network" => {
                let auth = match self.draft("network-auth").as_str() {
                    "password" => {
                        json!({"kind":"password","password":self.draft("network-password")})
                    }
                    "privateKey" => {
                        json!({"kind":"privateKey","keyPath":self.draft("network-key")})
                    }
                    _ => json!({"kind":"anonymous"}),
                };
                (
                    "network.create",
                    json!({"profile":{"name":self.draft("network-name"),"protocol":self.drafts.get("network-protocol").map_or("webdav",String::as_str),"host":self.draft("network-host"),"rootPath":self.drafts.get("network-path").map_or("/",String::as_str),"port":self.draft("network-port").parse::<u16>().ok(),"username":self.draft("network-user"),"auth":auth}}),
                )
            }
            "online-search" => (
                "online.search",
                json!({"providerId":self.draft("online-provider"),"query":self.draft("online-query"),"offset":0}),
            ),
            "diagnostic" => (
                "diagnostics.mark",
                json!({"note":self.draft("diagnostic-note")}),
            ),
            "roots" => (
                "music.scan",
                json!({"roots":self.draft("roots").lines().map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>()}),
            ),
            "metadata-task" => (
                "music.metadata.operate",
                json!({"operation":"task","body":{"scope":self.drafts.get("metadata-scope").map_or("missing",String::as_str),"albumId":self.selected_album().map(|a|&a.id)}}),
            ),
            "metadata-preview" | "metadata-import" | "metadata-reconcile" => {
                let content = self.draft("metadata-json");
                let payload = match serde_json::from_str::<Value>(&content) {
                    Ok(v) => v,
                    Err(e) => {
                        self.host_errors.insert(
                            "music.metadata.operate".into(),
                            format!("介绍 JSON 无法解析：{e}"),
                        );
                        cx.notify();
                        return;
                    }
                };
                let body =
                    json!({"result":payload,"allowReplace":self.draft("metadata-replace")=="true"});
                if kind == "metadata-import"
                    && (self
                        .host_results
                        .get("music.metadata.preview")
                        .is_none_or(|v| v["canApply"] != true)
                        || self.host_results.get("music.metadata.previewInput") != Some(&body))
                {
                    self.host_errors.insert(
                        "music.metadata.operate".into(),
                        "内容已变化，请重新预览后导入。".into(),
                    );
                    cx.notify();
                    return;
                }
                (
                    "music.metadata.operate",
                    json!({"operation":kind.strip_prefix("metadata-").unwrap(),"body":body}),
                )
            }
            "metadata-config" => {
                let Some(mut doc) = self.host_results.get("music.metadata.read").cloned() else {
                    return;
                };
                if !doc["value"].is_object() {
                    doc["value"] = json!({});
                }
                if !doc["value"]["config"].is_object() {
                    doc["value"]["config"] = json!({});
                }
                doc["value"]["config"]["musicBrainzContact"] =
                    self.draft("metadata-contact").into();
                ("music.metadata.write", doc)
            }
            _ => return,
        };
        self.host(method, args, cx);
    }
    pub(super) fn service_form(
        &self,
        page: WorkspacePage,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let mut body = div().flex().flex_col().gap(px(8.));
        match page {
            WorkspacePage::Queue => {
                body = body
                    .child(self.field(
                        "queue-save-name",
                        "队列保存为歌单",
                        "新歌单名称",
                        false,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button("rhine-queue-save", "保存为歌单", UiAction::SaveQueue, cx))
                    .child(self.queue_save_status.clone());
            }
            WorkspacePage::Playlists => {
                body = body
                    .child(self.field(
                        "playlist-name",
                        "新歌单名称",
                        "歌单名称",
                        false,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "rhine-playlist-create",
                        "创建歌单",
                        UiAction::Submit("playlist"),
                        cx,
                    ));
            }
            WorkspacePage::Radio => {
                body = body
                    .child(div().text_size(px(17.)).child("添加电台 / ADD STATION"))
                    .child(self.field("radio-name", "电台名称", "", false, false, w, cx))
                    .child(self.field("radio-url", "流媒体地址", "https://", false, false, w, cx))
                    .child(
                        self.button(
                            "rhine-radio-http",
                            if self.draft("radio-http") == "true" {
                                "● 允许 HTTP 明文流"
                            } else {
                                "○ 允许 HTTP 明文流"
                            },
                            UiAction::Draft(
                                "radio-http",
                                if self.draft("radio-http") == "true" {
                                    "false"
                                } else {
                                    "true"
                                }
                                .into(),
                            ),
                            cx,
                        ),
                    )
                    .child(self.button(
                        "rhine-radio-add",
                        "添加电台",
                        UiAction::Submit("radio"),
                        cx,
                    ))
                    .child(self.field(
                        "radio-query",
                        "搜索电台目录",
                        "电台关键词",
                        false,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "rhine-radio-search",
                        "搜索电台",
                        UiAction::Submit("radio-search"),
                        cx,
                    ))
                    .child(self.field(
                        "radio-content",
                        "导入 M3U / PLS",
                        "粘贴播放列表内容",
                        true,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "rhine-radio-import",
                        "导入",
                        UiAction::Submit("radio-import"),
                        cx,
                    ));
            }
            WorkspacePage::Podcasts => {
                body = body
                    .child(self.field(
                        "podcast-url",
                        "播客订阅 / RSS 地址",
                        "https://",
                        false,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "rhine-podcast-subscribe",
                        "订阅",
                        UiAction::Submit("podcast"),
                        cx,
                    ));
            }
            WorkspacePage::Network => {
                body = body
                    .child(div().text_size(px(17.)).child("添加网络音乐源 / CONNECT"))
                    .child(self.field("network-name", "连接名称", "", false, false, w, cx))
                    .child(
                        div().flex().flex_wrap().children(
                            ["webdav", "ftp", "ftps", "sftp", "scp", "smb", "nfs", "dlna"]
                                .into_iter()
                                .map(|protocol| {
                                    self.button(
                                        format!("rhine-protocol-{protocol}"),
                                        protocol.to_uppercase(),
                                        UiAction::Draft("network-protocol", protocol.into()),
                                        cx,
                                    )
                                    .when(
                                        self.drafts
                                            .get("network-protocol")
                                            .map_or("webdav", String::as_str)
                                            == protocol,
                                        |d| d.text_color(p.accent),
                                    )
                                }),
                        ),
                    )
                    .child(self.field("network-host", "服务器地址", "", false, false, w, cx))
                    .child(self.field("network-path", "根目录", "/", false, false, w, cx))
                    .child(self.field(
                        "network-port",
                        "端口",
                        "留空使用默认值",
                        false,
                        false,
                        w,
                        cx,
                    ))
                    .child(
                        div().flex().children(
                            [
                                ("anonymous", "匿名"),
                                ("password", "用户名与密码"),
                                ("privateKey", "私钥"),
                            ]
                            .into_iter()
                            .map(|(auth, label)| {
                                self.button(
                                    format!("rhine-auth-{auth}"),
                                    label,
                                    UiAction::Draft("network-auth", auth.into()),
                                    cx,
                                )
                                .when(
                                    self.drafts
                                        .get("network-auth")
                                        .map_or("anonymous", String::as_str)
                                        == auth,
                                    |d| d.text_color(p.accent),
                                )
                            }),
                        ),
                    )
                    .child(self.field("network-user", "用户名", "", false, false, w, cx));
                if self.draft("network-auth") == "password" {
                    body =
                        body.child(self.field("network-password", "密码", "", false, true, w, cx));
                }
                if self.draft("network-auth") == "privateKey" {
                    body = body.child(self.field(
                        "network-key",
                        "私钥文件路径",
                        "",
                        false,
                        false,
                        w,
                        cx,
                    ));
                }
                body = body.child(self.button(
                    "rhine-network-create",
                    "保存连接",
                    UiAction::Submit("network"),
                    cx,
                ));
            }
            WorkspacePage::Online => {
                body = body
                    .child(div().text_color(p.muted).text_size(px(12.)).child(format!(
                            "当前音源：{}",
                            self.host_results
                                .get("online.providers")
                                .and_then(Value::as_array)
                                .and_then(|rows| rows
                                    .iter()
                                    .find(|r| r["id"] == self.draft("online-provider")))
                                .and_then(|r| r["name"].as_str())
                                .unwrap_or("正在读取音源…")
                        )))
                    .child(self.field(
                        "online-query",
                        "在线音乐搜索",
                        "歌曲、歌手或专辑",
                        false,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "rhine-online-search",
                        "搜索",
                        UiAction::Submit("online-search"),
                        cx,
                    ));
            }
            WorkspacePage::Plugins => {
                body = body.child(
                    div()
                        .flex()
                        .child(self.button(
                            "rhine-plugins-install",
                            "安装插件包",
                            UiAction::Host("plugins.install".into(), Value::Null),
                            cx,
                        ))
                        .child(self.button(
                            "rhine-plugins-catalog",
                            "浏览插件目录 / 检查更新",
                            UiAction::Host("plugins.catalog".into(), Value::Null),
                            cx,
                        )),
                );
            }
            WorkspacePage::Themes => {
                body = body.child(self.template_choices("themes.list", "theme-template", cx));
                body = body.child(
                    div()
                        .flex()
                        .child(self.button(
                            "rhine-theme-create",
                            "创建主题项目",
                            UiAction::Submit("theme"),
                            cx,
                        ))
                        .child(self.button(
                            "rhine-theme-import",
                            "导入主题项目",
                            UiAction::Host("themes.import".into(), Value::Null),
                            cx,
                        )),
                );
            }
            WorkspacePage::Dsp => {
                body = body
                    .child(self.template_choices("dsp.read", "dsp-template", cx))
                    .child(self.field(
                        "dsp-name",
                        "预设名称",
                        "留空使用模板名称",
                        false,
                        false,
                        w,
                        cx,
                    ));
                body = body.child(
                    div()
                        .flex()
                        .child(self.button(
                            "rhine-dsp-create",
                            "新建 DSP 预设",
                            UiAction::Submit("dsp"),
                            cx,
                        ))
                        .child(self.button(
                            "rhine-dsp-import",
                            "导入预设",
                            UiAction::Host("dsp.import".into(), Value::Null),
                            cx,
                        )),
                );
            }
            WorkspacePage::Diagnostics => {
                body = body
                    .child(self.field(
                        "diagnostic-note",
                        "问题描述",
                        "描述刚才发生的问题",
                        true,
                        false,
                        w,
                        cx,
                    ))
                    .child(self.button(
                        "rhine-diagnostic-mark",
                        "标记问题",
                        UiAction::Submit("diagnostic"),
                        cx,
                    ));
            }
            _ => {}
        }
        body.into_any_element()
    }
    fn template_choices(
        &self,
        method: &str,
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let default = if key == "theme-template" {
            "minimal"
        } else {
            "transparent"
        };
        let selected = self.drafts.get(key).map_or(default, String::as_str);
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(
                self.host_results
                    .get(method)
                    .and_then(|v| v["templates"].as_array())
                    .into_iter()
                    .flatten()
                    .map(|item| {
                        let id = item["id"].as_str().unwrap_or_default();
                        let name = item["name"].as_str().unwrap_or(id);
                        self.button(
                            format!("rhine-template-{key}-{id}"),
                            name,
                            UiAction::Draft(key, id.into()),
                            cx,
                        )
                        .when(selected == id, |d| d.bg(p.ink).text_color(p.page))
                    }),
            )
            .into_any_element()
    }
    pub(super) fn theme_editor(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let mut body = div().flex().flex_col().gap(px(12.));
        let Some(project) = self.host_results.get("themes.read") else {
            return body.into_any_element();
        };
        let tone = self
            .drafts
            .get("theme-tone")
            .map_or("pureWhite", String::as_str);
        body = body
            .child(
                div()
                    .text_size(px(20.))
                    .child(project["name"].as_str().unwrap_or("主题编辑").to_owned()),
            )
            .child(
                div()
                    .flex()
                    .children([("pureWhite", "浅色"), ("dark", "深色")].into_iter().map(
                        |(id, label)| {
                            self.button(
                                format!("rhine-theme-tone-{id}"),
                                label,
                                UiAction::Draft("theme-tone", id.into()),
                                cx,
                            )
                            .when(tone == id, |d| d.bg(p.ink).text_color(p.page))
                        },
                    )),
            );
        for control in project["controls"].as_array().into_iter().flatten() {
            let id = control["id"].as_str().unwrap_or_default();
            let label = control["label"]
                .as_str()
                .or_else(|| control["name"].as_str())
                .unwrap_or(id);
            let key = format!("theme-value-{id}");
            body = body.child(self.field(
                key.clone(),
                label,
                project["values"][tone][id].as_str().unwrap_or_default(),
                false,
                false,
                w,
                cx,
            ));
            if let Some(options) = control["options"].as_array() {
                let mut choices = div().flex().flex_wrap();
                for (index, option) in options.iter().enumerate() {
                    if let Some(value) = option.as_str() {
                        let value = value.to_owned();
                        let key = key.clone();
                        let weak = cx.entity().downgrade();
                        choices = choices.child(
                            div()
                                .id(SharedString::from(format!(
                                    "rhine-theme-option-{id}-{index}"
                                )))
                                .cursor_pointer()
                                .p(px(6.))
                                .child(value.clone())
                                .on_click(move |_, _, cx| {
                                    let _ = weak.update(cx, |v, cx| {
                                        v.drafts.insert(key.clone(), value.clone());
                                        cx.notify()
                                    });
                                }),
                        );
                    }
                }
                body = body.child(choices);
            }
            body = body.child(self.button(
                format!("rhine-theme-save-{id}"),
                "保存",
                UiAction::ThemeEdit(id.into()),
                cx,
            ));
        }
        body.into_any_element()
    }
    pub(super) fn service_results(
        &self,
        page: WorkspacePage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let mut body = div().flex().flex_col().gap(px(10.));
        let method = match page {
            WorkspacePage::Radio => "radio.search",
            WorkspacePage::Podcasts => "podcasts.episodes",
            WorkspacePage::Online => self.online_result_method.as_str(),
            WorkspacePage::Network => {
                if self
                    .request_params
                    .get("network.library")
                    .is_some_and(|_| self.host_results.contains_key("network.library"))
                {
                    "network.library"
                } else {
                    "network.browse"
                }
            }
            WorkspacePage::Plugins => "plugins.catalog",
            _ => return body.into_any_element(),
        };
        if let Some(value) = self.host_results.get(method) {
            let rows = value
                .as_array()
                .or_else(|| value["items"].as_array())
                .or_else(|| value["tracks"].as_array());
            for (i, row) in rows.into_iter().flatten().enumerate() {
                if page == WorkspacePage::Network
                    && !matches!(row["kind"].as_str(), Some("directory" | "audio"))
                {
                    continue;
                }
                let label = row["title"]
                    .as_str()
                    .or_else(|| row["name"].as_str())
                    .unwrap_or("未命名");
                let (action, args) = match page {
                    WorkspacePage::Radio => (
                        "radio.add",
                        serde_json::json!({"name":label,"url":row["urlResolved"].as_str().or_else(||row["url"].as_str()),"allowInsecureHttp":self.draft("radio-http")=="true"}),
                    ),
                    WorkspacePage::Podcasts => (
                        "podcasts.play",
                        serde_json::json!({"id":self.request_params.get("podcasts.episodes").map(|v|v["id"].clone()),"guid":row["guid"]}),
                    ),
                    WorkspacePage::Network => {
                        if row["kind"] == "directory" {
                            (
                                "network.browse",
                                serde_json::json!({"id":self.request_params.get(method).map(|v|v["id"].clone()),"path":row["path"]}),
                            )
                        } else {
                            ("network.play", serde_json::json!({"id":row["id"]}))
                        }
                    }
                    WorkspacePage::Plugins => {
                        ("plugins.update", serde_json::json!({"id":row["id"]}))
                    }
                    WorkspacePage::Online if method == "online.library" => (
                        "online.playlist",
                        serde_json::json!({"providerId":self.draft("online-provider"),"id":row["id"],"offset":0}),
                    ),
                    _ => (
                        "player.play",
                        serde_json::json!({"id":row["id"],"ids":rows.into_iter().flatten().map(|t|t["id"].clone()).collect::<Vec<_>>()}),
                    ),
                };
                body = body.child(
                    self.button(
                        format!("rhine-result-{method}-{i}"),
                        label,
                        UiAction::Host(action.into(), args),
                        cx,
                    )
                    .w_full()
                    .py(px(12.))
                    .border_b_1()
                    .border_color(p.line),
                );
                if page == WorkspacePage::Online && method != "online.library" {
                    body = body.child(
                        div().flex().children(
                            [
                                (
                                    "收藏",
                                    "library.favorite",
                                    serde_json::json!({"id":row["id"]}),
                                ),
                                (
                                    "设为播放队列",
                                    "player.setQueue",
                                    serde_json::json!({"ids":[row["id"]]}),
                                ),
                                (
                                    "下载",
                                    "downloads.create",
                                    serde_json::json!({"id":row["id"],"providerId":self.draft("online-provider"),"quality":"lossless"}),
                                ),
                            ]
                            .into_iter()
                            .map(|(label, method, args)| {
                                self.button(
                                    format!("rhine-result-action-{i}-{method}"),
                                    label,
                                    UiAction::Host(method.into(), args),
                                    cx,
                                )
                            }),
                        ),
                    );
                }
            }
            if page == WorkspacePage::Online {
                let offset = self
                    .request_params
                    .get(method)
                    .and_then(|p| p["offset"].as_u64())
                    .unwrap_or(0);
                let len = rows.map_or(0, Vec::len) as u64;
                let next = value["nextOffset"].as_u64().unwrap_or(offset + len);
                let more = value["hasMore"] == true
                    || value["total"].as_u64().is_some_and(|total| next < total);
                if more && len > 0 {
                    let mut params = self.request_params.get(method).cloned().unwrap_or_default();
                    params["offset"] = serde_json::json!(next);
                    body = body.child(self.button(
                        "rhine-online-next-page",
                        "下一页",
                        UiAction::Host(method.into(), params),
                        cx,
                    ));
                }
                if rows.is_some_and(Vec::is_empty) {
                    body = body.child("没有找到曲目");
                }
            }
        }
        body.into_any_element()
    }
    pub(super) fn online_account(&self, cx: &mut Context<Self>) -> AnyElement {
        let provider = self.draft("online-provider");
        let mut body = div().flex().flex_col().gap(px(10.));
        if let Some(login) = self.host_results.get("online.login") {
            if login["loggedIn"] == true {
                body = body
                    .child(format!(
                        "已登录 · {}",
                        login["nickname"].as_str().unwrap_or_default()
                    ))
                    .child(self.button(
                        "rhine-online-logout",
                        "退出登录",
                        UiAction::Host(
                            "online.logout".into(),
                            serde_json::json!({"providerId":provider}),
                        ),
                        cx,
                    ));
            } else {
                body = body.child("尚未登录");
                let qr_supported = self
                    .host_results
                    .get("online.providers")
                    .and_then(Value::as_array)
                    .and_then(|rows| rows.iter().find(|r| r["id"] == provider))
                    .and_then(|r| r["methods"].as_array())
                    .is_some_and(|methods| methods.iter().any(|m| m == "getQrLogin"));
                if qr_supported {
                    body = body.child(self.button(
                        "rhine-online-qr",
                        "扫码登录",
                        UiAction::Host(
                            "online.qr".into(),
                            serde_json::json!({"providerId":provider}),
                        ),
                        cx,
                    ));
                }
            }
        }
        if let Some(qr) = self.host_results.get("online.qr").filter(|v| !v.is_null()) {
            let image = qr["imageDataUrl"]
                .as_str()
                .filter(|s| s.starts_with("data:image/"))
                .map(str::to_owned)
                .or_else(|| {
                    qr["qrContent"].as_str().and_then(|text| {
                        twilight_core::twilight_plugins::ncm::crypto::render_qr_png_data_uri(
                            text, 6,
                        )
                        .ok()
                    })
                });
            if let Some(image) = image {
                body = body.child(
                    gpui::img(twilight_ui::icons::resolve_image_source(&image))
                        .size(px(192.))
                        .object_fit(ObjectFit::Contain),
                );
            }
            body = body.child(self.button(
                "rhine-online-qr-poll",
                "检查扫码状态",
                UiAction::Host(
                    "online.qrStatus".into(),
                    serde_json::json!({"providerId":provider,"key":qr["key"]}),
                ),
                cx,
            ));
        }
        if let Some(status) = self.host_results.get("online.qrStatus") {
            body = body.child(status["message"].as_str().unwrap_or("等待扫码").to_owned());
        }
        body.into_any_element()
    }
    pub(super) fn metadata_forms(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::from_tone(self.preferences.theme);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.field(
                "metadata-contact",
                "MusicBrainz 联系邮箱或项目网址",
                "",
                false,
                false,
                w,
                cx,
            ))
            .child(self.button(
                "rhine-metadata-config",
                "保存联系信息",
                UiAction::Submit("metadata-config"),
                cx,
            ))
            .child(self.button(
                "rhine-metadata-task",
                "导出 AI 介绍任务",
                UiAction::Submit("metadata-task"),
                cx,
            ));
        if let Some(task) = self.host_results.get("music.metadata.task") {
            let text = serde_json::to_string_pretty(task).unwrap_or_default();
            body = body
                .child(div().text_size(px(12.)).child(format!(
                    "任务包含 {} 张专辑",
                    task["albums"].as_array().map_or(0, Vec::len)
                )))
                .child(self.button(
                    "rhine-metadata-task-copy",
                    "复制任务 JSON",
                    UiAction::Copy(text),
                    cx,
                ));
        }
        body = body
            .child(self.field(
                "metadata-json",
                "导入整理好的介绍 JSON",
                "粘贴任务返回的 JSON",
                true,
                false,
                w,
                cx,
            ))
            .child(
                self.button(
                    "rhine-metadata-replace",
                    if self.draft("metadata-replace") == "true" {
                        "● 允许替换已有介绍"
                    } else {
                        "○ 保护已有介绍"
                    },
                    UiAction::Draft(
                        "metadata-replace",
                        if self.draft("metadata-replace") == "true" {
                            "false"
                        } else {
                            "true"
                        }
                        .into(),
                    ),
                    cx,
                ),
            )
            .child(
                div()
                    .flex()
                    .child(self.button(
                        "rhine-metadata-preview",
                        "预览导入",
                        UiAction::Submit("metadata-preview"),
                        cx,
                    ))
                    .child(self.button(
                        "rhine-metadata-reconcile",
                        "核对专辑版本",
                        UiAction::Submit("metadata-reconcile"),
                        cx,
                    )),
            );
        if let Some(result) = self.host_results.get("music.metadata.reconcile") {
            body = body.child(format!(
                "核对完成 · {} 项已重新关联",
                result["rebound"]
                    .as_u64()
                    .unwrap_or_else(|| result["rebound"].as_array().map_or(0, |r| r.len() as u64))
            ));
            for item in result["unresolved"].as_array().into_iter().flatten() {
                body = body.child(format!(
                    "{} · {}",
                    item["id"].as_str().unwrap_or_default(),
                    item["reason"].as_str().unwrap_or_default()
                ));
            }
            if result.get("result").is_some() {
                body = body.child(self.button(
                    "rhine-metadata-use-reconciled",
                    "使用核对后的结果并重新预览",
                    UiAction::MetadataUseReconciled,
                    cx,
                ));
            }
        }
        if let Some(preview) = self.host_results.get("music.metadata.preview") {
            for entry in preview["entries"].as_array().into_iter().flatten() {
                body = body.child(
                    div()
                        .border_b_1()
                        .border_color(p.line)
                        .py(px(8.))
                        .child(format!(
                            "{} · {}",
                            entry["title"]
                                .as_str()
                                .or_else(|| entry["id"].as_str())
                                .unwrap_or_default(),
                            entry["action"].as_str().unwrap_or_default()
                        ))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(entry["reason"].as_str().unwrap_or_default().to_owned()),
                        ),
                );
            }
            if preview["canApply"] == true {
                body = body.child(self.button(
                    "rhine-metadata-import",
                    "确认导入已预览的介绍",
                    UiAction::Submit("metadata-import"),
                    cx,
                ));
            }
        }
        if let Some(result) = self.host_results.get("music.metadata.import") {
            body = body.child(format!(
                "已导入 {} 张专辑 · 备份 {}",
                result["imported"],
                result["backup"].as_str().unwrap_or_default()
            ));
        }
        body.into_any_element()
    }
}
