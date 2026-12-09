use super::controls::choices;
use super::*;
impl RhineView {
    pub(super) fn settings_library(
        &self,
        w: f32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        if self.settings.genre_editor {
            return div()
                .pt(px(31.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("流派归并规则"),
                )
                .child(
                    self.settings_note(
                        "编辑流派、别名和专辑分类。保存后更新本地索引，不修改音乐文件标签。",
                    )
                    .mb(px(24.)),
                )
                .child(self.settings_input("genres", "本地流派规则", "", true, cx))
                .child(
                    div()
                        .mt(px(16.))
                        .flex()
                        .flex_wrap()
                        .gap(px(18.))
                        .child(
                            self.settings_button(
                                "rhine-settings-save-genres",
                                "保存并应用",
                                Action::SaveGenres,
                                cx,
                            )
                            .bg(p.ink)
                            .text_color(p.page)
                            .px(px(18.))
                            .py(px(11.))
                            .text_size(px(13.))
                            .line_height(px(20.8)),
                        )
                        .child(
                            self.settings_button(
                                "rhine-settings-back-genres",
                                "返回音乐库设置",
                                Action::BackGenres,
                                cx,
                            )
                            .text_color(p.accent),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.accent)
                        .child(self.settings.notice.clone()),
                )
                .children(
                    self.host_errors
                        .get("music.metadata.write")
                        .map(|e| self.settings_note(e.clone())),
                );
        }
        let pending = self.pending_requests.contains_key("music.scan");
        let scan_status = if pending || self.settings.scan.running {
            "正在扫描，已有曲库可以继续浏览…".to_owned()
        } else if let Some(e) = &self.settings.scan.error {
            e.clone()
        } else {
            let offline = self
                .settings
                .roots
                .iter()
                .filter(|r| r.status == "offline")
                .map(|r| format!("{} 暂时离线，原索引已保留。", r.path))
                .collect::<Vec<_>>()
                .join("\n");
            if !offline.is_empty() {
                offline
            } else if let Some(time) = &self.settings.scan.finished_at {
                format!("上次扫描 {time}")
            } else {
                "尚未扫描音乐目录。".into()
            }
        };
        let folders=self.settings_section("文件夹与扫描")
            .child(div().flex().justify_between().mb(px(8.)).child("音乐文件夹").child(div().text_size(px(11.)).text_color(p.muted).child("每行一个目录")))
            .child(self.settings_input("roots","","D:\\Music",true,cx))
            .child(div().mt(px(16.)).flex().flex_wrap().gap(px(18.)).child(self.settings_button("rhine-settings-scan","保存并扫描",Action::Scan(true),cx).px(px(18.)).py(px(11.)).text_size(px(13.)).line_height(px(20.8)).bg(p.ink).text_color(p.page).aria_disabled(pending||self.settings.scan.running).when(pending||self.settings.scan.running,|d|d.opacity(0.5)))
                .child(self.settings_button("rhine-settings-rescan","重新扫描",Action::Scan(false),cx).text_color(p.accent)))
            .child(self.settings_note(scan_status))
            .child(div().my(px(18.)).py(px(18.)).border_t_1().border_b_1().border_color(p.line).flex().children([
                (self.library_albums().len(),"专辑"),(self.catalog_track_count,"曲目"),(self.library_genres().iter().filter(|g|self.library_albums().iter().any(|a|a.genre_id==g.id)).count(),"流派")
            ].into_iter().map(|(count,label)|div().flex_1().min_w_0().flex().items_end().gap(px(12.)).child(div().text_size(px(if w<=430.{22.}else{26.})).line_height(px(32.)).child(count.to_string())).child(div().text_size(px(11.)).text_color(p.muted).child(label)))))
            .child(div().mt(px(22.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child("文件与封面说明"))
            .child(self.settings_note("根目录中的每首单曲单独显示，优先使用内嵌封面。子文件夹按专辑展示，优先使用文件夹封面。"))
            .child(self.settings_note("封面按原比例完整显示；缺少封面时使用专辑文字封面。"))
            .when(self.library_albums().is_empty(),|d|d.child(self.settings_button("rhine-settings-demo","查看演示封面",Action::Demo,cx).text_color(p.accent)));
        let arrangement=self.settings_section("排列与浏览")
            .child(self.settings_select_row("sort","排列方式","切换后自动刷新页面",match self.preferences.sort_mode{SortMode::Genre=>"genre",SortMode::Artist=>"artist",SortMode::Album=>"album"},choices(&[("genre","按流派"),("artist","按歌手"),("album","按专辑名")]),w,cx))
            .child(self.settings_note("按歌手排列时，同一歌手的专辑在同一列；按专辑名排列时，每 12 张一列。"))
            .child(self.settings_select_row("array","专辑列显示","",if self.preferences.array_mode==twilight_gpu_fx::rhine::ArrayMode::Filled{"filled"}else{"realistic"},choices(&[("filled","填充画面"),("realistic","真实专辑列")]),w,cx))
            .child(self.settings_note("填充画面：重复排列封面，铺满视野。真实专辑列：每张专辑只出现一次，各列独立居中，浏览到首尾时停止。"))
            .child(self.settings_checkbox("remember","保留每列浏览位置","开启后返回上次浏览的位置；关闭后选择该列当前位置附近的专辑",self.preferences.remember_column_position,w,cx));
        let missing = self
            .library_albums()
            .iter()
            .filter(|a| a.description.as_ref().is_none_or(|s| s.trim().is_empty()))
            .collect::<Vec<_>>();
        let mut intro = self
            .settings_section("专辑介绍")
            .child(self.settings_note("为专辑补充编辑导语与乐评，保留来源和署名。资料保存在本机。"))
            .child(self.settings_note(format!(
                "已有介绍 {} / {} 张 · 尚缺 {} 张",
                self.library_albums().len() - missing.len(),
                self.library_albums().len(),
                missing.len()
            )))
            .child(self.settings_disclosure(
                "intro-ai",
                "使用自己的 AI   导出任务 · 整理资料 · 导入结果",
                cx,
            ));
        if self.settings.folds.contains("intro-ai") {
            intro = intro.child(self.settings_introduction_ai(w, cx));
        }
        intro = intro.child(
            div()
                .mt(px(24.))
                .pt(px(16.))
                .border_t_1()
                .border_color(p.line)
                .child(self.settings_disclosure("intro-public", "公开百科查询", cx)),
        );
        if self.settings.folds.contains("intro-public") {
            intro = intro
                .child(
                    self.settings_note("查询专辑与歌手的百科介绍并附上来源，已导入的介绍会保留。"),
                )
                .child(
                    self.settings_button(
                        "rhine-settings-introductions",
                        "查询 / 更新专辑介绍",
                        Action::Query("introductions"),
                        cx,
                    )
                    .text_color(p.accent),
                )
                .child(self.settings_job(
                    "introductions",
                    "查询会核对专辑、歌手与年份；无法确认的结果不会覆盖已有介绍。",
                ));
        }
        if !missing.is_empty() {
            intro = intro.child(self.settings_disclosure(
                "intro-missing",
                &format!("查看尚缺介绍的 {} 张专辑", missing.len()),
                cx,
            ));
            if self.settings.folds.contains("intro-missing") {
                for a in missing {
                    intro = intro.child(self.settings_note(format!("{}\n{}", a.title, a.artist)));
                }
            }
        }
        let credits=self.settings_section("制作信息").child(self.settings_note("从 QQ 音乐补充曲目的制作人员并注明来源，保留本地标签与已有资料。"))
            .child(self.settings_note(format!("已有制作信息 {} / {} 张{}",self.library_albums().iter().filter(|a|!a.producers.is_empty()).count(),self.library_albums().len(),{let partial=self.library_albums().iter().filter(|a|a.credits_lookup.as_ref().is_some_and(|c|c["status"]=="partial")).count();if partial>0{format!(" · 其中 {partial} 张在线资料仅覆盖部分曲目")}else{String::new()}})))
            .child(self.settings_button("rhine-settings-credits","查询缺失的制作信息",Action::Query("credits"),cx).text_color(p.accent))
            .child(self.settings_job("credits","按需补充并缓存在本机；已有缓存不重复查询。重新核对单张专辑时，请使用详情中的重新查询。"));
        let mut metadata = self
            .settings_section("分类与资料来源")
            .child(self.settings_note("整理展示流派、别名和专辑分类，不修改音乐文件的标签。"))
            .child(
                self.settings_button(
                    "rhine-settings-edit-genres",
                    "编辑流派归并规则",
                    Action::EditGenres,
                    cx,
                )
                .text_color(p.accent),
            )
            .child(self.settings_disclosure("musicbrainz", "MusicBrainz 资料补全", cx));
        if self.settings.folds.contains("musicbrainz") {
            metadata=metadata.child(self.settings_note("使用专辑名和歌手名查询流派与制作人员，结果保存在本机；优先保留已有缓存和手动分类，音乐文件不会上传。"))
                .child(self.settings_button("rhine-settings-enrich","补充缺失的在线资料",Action::Query("enrich"),cx).text_color(p.accent))
                .child(div().my(px(12.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child("资料库连接"))
                .child(self.settings_input("metadata-contact","MusicBrainz 联系邮箱或项目网址","你的联系邮箱或公开项目网址",false,cx))
                .child(self.settings_note("用于向 MusicBrainz 标识资料查询请求，不会注册或订阅。"))
                .child(self.settings_checkbox("metadata-online","扫描后自动补充新专辑资料","已有缓存不重复查询；断网仍可浏览与播放",self.draft("metadata-online")=="true",w,cx))
                .child(self.settings_button("rhine-settings-save-config","保存资料库设置",Action::SaveConfig,cx).text_color(p.accent))
                .child(self.settings_note(if self.host_results.get("music.metadata.read").is_some_and(|v|v["value"]["config"]["musicBrainzContact"].as_str().is_some_and(|s|!s.is_empty())){"资料库请求标识已配置。"}else{"尚未配置；本地曲库和播放已可使用。"}));
        }
        div()
            .child(folders)
            .child(arrangement)
            .child(intro)
            .child(credits)
            .child(metadata)
            .children(
                self.host_errors
                    .iter()
                    .filter(|(m, _)| m.starts_with("music."))
                    .map(|(_, e)| self.settings_note(e.clone()).text_color(p.accent)),
            )
    }
    fn settings_job(&self, key: &str, fallback: &str) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let status = self
            .host_results
            .get("music.metadata.status")
            .map(|v| &v[key]);
        let mut body = div();
        if let Some(s) = status.filter(|s| s.is_object()) {
            let n = |key| s[key].as_u64().unwrap_or(0);
            if s["running"] == true {
                let ratio = n("completed") as f32 / n("total").max(1) as f32;
                body = body
                    .child(
                        div()
                            .w_full()
                            .h(px(8.))
                            .bg(p.line)
                            .child(div().w(relative(ratio)).h_full().bg(p.accent)),
                    )
                    .child(self.settings_note(format!(
                            "已处理 {} / {} 张 · 更新 {} 张{}",
                            n("completed"),
                            n("total"),
                            n("updated"),
                            s["currentAlbum"]
                                .as_str()
                                .map(|a| format!("\n正在查询：{a}"))
                                .unwrap_or_default()
                        )));
                if key == "credits" && n("trackTotal") > 0 {
                    body = body.child(self.settings_note(format!(
                        "当前专辑曲目 {} / {}",
                        n("trackCompleted"),
                        n("trackTotal")
                    )));
                }
            } else if let Some(e) = s["error"].as_str() {
                body = body.child(self.settings_note(format!("查询未完成：{e}")));
            } else if n("total") > 0 {
                body=body.child(self.settings_note(format!("上次查询：处理 {} / {} 张 · 更新 {} 张 · 未找到可靠资料 {} 张 · 查询失败 {} 张",n("completed"),n("total"),n("updated"),n("notFound"),n("failed"))));
            } else {
                body = body.child(self.settings_note(fallback));
            }
        } else {
            body = body.child(self.settings_note(fallback));
        }
        body
    }
    fn settings_introduction_ai(&self, w: f32, cx: &mut Context<Self>) -> Div {
        let p = Palette::from_tone(self.preferences.theme);
        let scope = self
            .drafts
            .get("intro-scope")
            .map_or("missing", String::as_str);
        let mut body=div().relative().child(div().id("rhine-settings-ai-anchor").absolute().top_0().left_0().size_0().anchor_scroll(Some(self.settings.ai_anchor.clone()))).mt(px(18.)).pt(px(18.)).border_t_1().border_color(p.line)
            .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child("从任务导出到介绍导入"))
            .child(self.settings_note("导出任务，交给能联网搜索的 AI，再导入结果。agent.md 已包含所选专辑清单和整理要求，无需另写提示词或配置接口。"))
            .child(div().mt(px(20.)).child("1. 导出任务"))
            .child(self.settings_note("选择要补充的专辑。任务包含专辑、歌手、年份、曲目和已有介绍，不含本地路径、音乐或封面文件。"))
            .child(self.settings_select_row("intro-scope","导出范围","",scope,choices(&[("missing","缺少介绍的专辑"),("selected","当前专辑"),("all","全部专辑")]),w,cx))
            .child(self.settings_checkbox("intro-batch","分批处理 · 实验","适合较大的曲库，刷新后关闭",self.draft("intro-batch")=="true",w,cx));
        if self.draft("intro-batch") == "true" {
            body=body.child(self.settings_select_row("intro-profile","AI 任务容量","",self.drafts.get("intro-profile").map_or("balanced",String::as_str),choices(&[("light","轻量 · 每批 5 张 · 建议并行 1 路"),("balanced","均衡 · 每批 10 张 · 建议并行 2 路"),("capable","充足 · 每批 20 张 · 建议并行 4 路")]),w,cx))
            .child(div().my(px(18.)).flex().items_center().gap(px(16.)).child(self.settings_label("本次批次","每次导出一批；曲库变化后回到第 1 批")).child(div().w(px(78.)).flex_shrink_0().child(self.settings_input("intro-batch-number","","1",false,cx))))
            .child(self.settings_note("按容量分批，建议 AI 并行检索并保存进度。处理速度取决于 AI 工具；每批都需核验来源与文本使用许可。"));
        }
        body=body.child(self.settings_button("rhine-settings-export-task","导出任务 · agent.md ↓",Action::ExportTask,cx).text_color(p.accent))
            .child(div().mt(px(24.)).child("2. 交给 AI"))
            .child(self.settings_note("将 agent.md 交给 AI，寻找 Apple Music 等平台的编辑导语与署名乐评，并保留作者和来源。有明确授权或你提供的文本可收录全文，其他内容使用短摘录并附原文链接。无法核实的资料留空；完成后取得 introductions-result.json。"))
            .child(div().mt(px(24.)).child("3. 导入并预览"))
            .child(self.settings_note("选择 AI 返回的 JSON 文件，或粘贴内容。核对介绍和来源后再导入，导入前会自动备份。"))
            .child(div().flex().child(self.settings_button("rhine-settings-choose-result","选择结果文件…",Action::ChooseResult,cx).px(px(10.)).border_1().border_color(p.line)))
            .child(div().mt(px(12.)).child(self.settings_input("metadata-json","","在这里粘贴 introductions-result.json 的内容",true,cx)))
            .child(self.settings_checkbox("metadata-replace","替换已有介绍","关闭时只补充缺失内容",self.draft("metadata-replace")=="true",w,cx))
            .child(self.settings_button("rhine-settings-preview-result","检查并预览",Action::PreviewResult,cx).text_color(p.accent).when(self.draft("metadata-json").trim().is_empty(),|d|d.opacity(0.45).tab_stop(false)))
            .child(self.settings_note(self.settings.notice.clone()));
        if let Some(preview) = self.host_results.get("music.metadata.preview") {
            let n = |key| preview["counts"][key].as_u64().unwrap_or(0);
            body = body.child(self.settings_note(format!(
                "新增 {} · 替换 {} · 跳过 {} · 冲突 {}",
                n("add"),
                n("replace"),
                n("skip"),
                n("conflict")
            )));
            for (index, entry) in preview["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let text = |key| entry[key].as_str().unwrap_or_default();
                let label = match text("action") {
                    "add" => "新增",
                    "replace" => "替换",
                    "conflict" => "需重新核对",
                    _ => "跳过",
                };
                let key = format!("intro-preview-{index}");
                let expanded = self.draft(&key) == "true";
                let mut item = div()
                    .py(px(12.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(
                        self.settings_button(
                            &format!("rhine-settings-preview-entry-{index}"),
                            &format!(
                                "{} {label}  {}",
                                if expanded { "▾" } else { "▸" },
                                text("title")
                            ),
                            Action::Draft(key, (!expanded).to_string()),
                            cx,
                        )
                        .px_0(),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(text("artist").to_owned()),
                    );
                if expanded {
                    item = item.child(self.settings_note(text("reason")));
                    if let Some(existing) = entry["existingDescription"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                    {
                        item = item.child(
                            div()
                                .my(px(16.))
                                .p(px(12.))
                                .bg(p.page)
                                .child(self.settings_note("当前已保存的介绍"))
                                .child(self.settings_note(existing)),
                        );
                    }
                    if entry["existingDescription"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty())
                    {
                        for (source_index, s) in entry["existingSources"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .enumerate()
                        {
                            if let Some(url) = s["url"]
                                .as_str()
                                .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                            {
                                item = item.child(
                                    self.settings_button(
                                        &format!(
                                            "rhine-settings-existing-source-{index}-{source_index}"
                                        ),
                                        &format!(
                                            "{} · 阅读原文 ↗",
                                            s["name"].as_str().unwrap_or("来源")
                                        ),
                                        Action::Link(url.into()),
                                        cx,
                                    )
                                    .text_color(p.accent),
                                );
                            }
                        }
                        item = item.child(self.settings_note("本次新介绍"));
                    }
                    item = item.child(self.settings_note(text("description")));
                    for (source_index, s) in entry["sources"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        if let Some(url) = s["url"].as_str().filter(|u| u.starts_with("https://")) {
                            item = item
                                .child(
                                    self.settings_button(
                                        &format!("rhine-settings-source-{index}-{source_index}"),
                                        &format!(
                                            "{} · 阅读原文 ↗",
                                            s["name"].as_str().unwrap_or("来源")
                                        ),
                                        Action::Link(url.into()),
                                        cx,
                                    )
                                    .text_color(p.accent),
                                )
                                .child(
                                    self.settings_note(
                                        [
                                            s["author"].as_str(),
                                            s["publishedAt"].as_str(),
                                            s["license"].as_str(),
                                        ]
                                        .into_iter()
                                        .flatten()
                                        .collect::<Vec<_>>()
                                        .join(" · "),
                                    ),
                                );
                        }
                    }
                }
                body = body.child(item);
            }
            if n("conflict") > 0 {
                body = body.child(
                    self.settings_button(
                        "rhine-settings-reconcile-result",
                        "核对旧结果的版本",
                        Action::ReconcileResult,
                        cx,
                    )
                    .text_color(p.accent),
                );
            }
            if preview["canApply"] == true {
                body = body.child(
                    div().flex().mt(px(18.)).child(
                        self.settings_button(
                            "rhine-settings-import-result",
                            &format!("导入 {} 张专辑介绍", n("add") + n("replace")),
                            Action::ImportResult,
                            cx,
                        )
                        .px(px(18.))
                        .py(px(11.))
                        .text_size(px(13.))
                        .line_height(px(20.8))
                        .bg(p.ink)
                        .text_color(p.page),
                    ),
                );
            }
        }
        body
    }
}
