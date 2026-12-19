use super::*;

pub(super) fn render_installed_plugins(
    model: &PluginPageModel,
    overlay: &PluginOverlayState,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let q = model.search_query.trim().to_ascii_lowercase();
    let list: Vec<&InstalledPluginItem> = model
        .installed
        .iter()
        .filter(|p| {
            q.is_empty()
                || p.name.to_ascii_lowercase().contains(&q)
                || p.author.to_ascii_lowercase().contains(&q)
                || p.id.to_ascii_lowercase().contains(&q)
        })
        .collect();

    if list.is_empty() {
        let cta = q.is_empty().then(|| {
            let b_go = actions.clone();
            BohrButton::new(
                "plug-empty-go-market",
                l(locale, "去发现插件", "Explore Plugins"),
            )
                .size(BohrButtonSize::Sm)
                .variant(BohrButtonVariant::Primary)
                .on_click(move |_, _, _| {
                    b_go.emit(&PluginAction::SelectTab(PluginTab::Market));
                })
        });
        return hub_empty_state(
            ThemeIconSlot::NavigationPlugin,
            if q.is_empty() {
                l(locale, "暂无已安装扩展", "No Extensions Installed")
            } else {
                l(locale, "没有匹配的已安装扩展", "No Matching Installed Extensions")
            },
            l(
                locale,
                "安装本地 .tep 包或前往发现市场浏览签名验证扩展",
                "Install a local .tep package or browse signed extensions in Discover Market",
            ),
            cta,
            pal,
        );
    }

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(16.0))
        .children(list.into_iter().enumerate().map(|(i, p)| {
            let pid_t = p.id.clone();
            let pid_s = p.id.clone();
            let pid_e = p.id.clone();
            let pid_l = p.id.clone();
            let pid_u = p.id.clone();
            let b_t = actions.clone();
            let b_s = actions.clone();
            let b_e = actions.clone();
            let b_l = actions.clone();
            let b_u = actions.clone();
            let is_ncm = p.id.contains("ncm") || p.name.contains("网易云");
            let extras = overlay.plugin_meta.get(&p.id);
            let show_experience = !pal.embedded && p.enabled
                && (p.has_experiences
                    || extras.is_some_and(|x| x.has_ui_pages)
                    || p.id == "com.twilightecho.experience.rhine-lab"
                    || p.id == "rhine-archive-ui");

            hub_card(pal)
                .when(pal.embedded, |d| d.w_full())
                .when(!pal.embedded, |d| d.w(px(460.0)))
                .p(px(20.0))
                .when(pal.embedded, |d| d.p(px(24.)))
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(14.0))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .w(px(48.0))
                                        .h(px(48.0))
                                        .rounded(px(12.0))
                                        .flex_shrink_0()
                                        .bg(if is_ncm { rgb(0xfee2e2) } else { rgb(0xe0e7ff) })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            ThemeIcon::new(if is_ncm {
                                                ThemeIconSlot::NavigationCloud
                                            } else {
                                                ThemeIconSlot::NavigationPlugin
                                            })
                                            .size(px(22.0))
                                            .color(
                                                if is_ncm { rgb(0xef4444) } else { rgb(0x4f46e5) },
                                            ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .text_size(px(15.0))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(pal.fg)
                                                        .child(p.name.clone()),
                                                )
                                                .child(hub_badge(
                                                    format!("v{}", p.version),
                                                    HubBadgeTone::Neutral,
                                                    pal,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(pal.fg_muted)
                                                .child(p.author.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(5.0))
                                                .children(p.types.iter().map(|t| {
                                                    hub_badge(
                                                        t.to_ascii_uppercase(),
                                                        HubBadgeTone::Accent,
                                                        pal,
                                                    )
                                                }))
                                                .when_some(
                                                    extras.and_then(|x| x.compatibility_badge.clone()),
                                                    |row, badge| {
                                                        row.child(hub_badge(
                                                            badge,
                                                            HubBadgeTone::Info,
                                                            pal,
                                                        ))
                                                    },
                                                ),
                                        ),
                                ),
                        )
                        .when(p.built_in, |this| {
                            this.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.fg_muted)
                                    .child(l(locale, "系统内置", "Built-in")),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.fg_muted)
                        .child(p.description.clone()),
                )
                .when_some(
                    extras.filter(|_| !pal.embedded).and_then(|x| x.compatibility_note.clone()),
                    |this, note| {
                        this.child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(pal.radius_sm)
                                .bg(pal.subtle_bg)
                                .text_size(px(11.5))
                                .text_color(pal.fg_muted)
                                .child(note),
                        )
                    },
                )
                .when_some(p.error.clone(), |this, err| {
                    this.child(hub_banner(err, true, pal))
                })
                .child(
                    div()
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(pal.card_border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(plugin_modals::record_plugin_audit(
                                    format!("plug-sw-{}", p.id),
                                    BohrSwitch::new(format!("plug-sw-{i}"), p.enabled).on_toggle(
                                        move |next, _, _| {
                                            b_t.emit(&PluginAction::TogglePluginEnabled {
                                                plugin_id: pid_t.clone(),
                                                enabled: next,
                                            });
                                        },
                                    ),
                                ))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(pal.fg_muted)
                                        .child(if p.status == "failed" {
                                            l(locale, "启动失败", "Failed to Start")
                                        } else if p.enabled {
                                            l(locale, "已启用", "Enabled")
                                        } else {
                                            l(locale, "已禁用", "Disabled")
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.0))
                                .when(show_experience, |this| {
                                    this.child(plugin_modals::record_plugin_audit(
                                        format!("plug-exp-{}", p.id),
                                        BohrButton::new(
                                            format!("plug-exp-{i}"),
                                            l(locale, "打开界面", "Open UI"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Soft)
                                            .on_click(move |_, _, _| {
                                                b_e.emit(&PluginAction::OpenPluginExperience(
                                                    pid_e.clone(),
                                                ));
                                            }),
                                    ))
                                })
                                .when(p.has_settings, |this| {
                                    this.child(plugin_modals::record_plugin_audit(
                                        format!("plug-set-{}", p.id),
                                        BohrButton::new(
                                            format!("plug-set-{i}"),
                                            l(locale, "设置", "Settings"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Secondary)
                                            .on_click(move |_, _, _| {
                                                b_s.emit(&PluginAction::OpenPluginSettings(
                                                    pid_s.clone(),
                                                 ));
                                            }),
                                    ))
                                })
                                .child(plugin_modals::record_plugin_audit(
                                    format!("plug-log-{}", p.id),
                                    BohrButton::new(
                                        format!("plug-log-{i}"),
                                        l(locale, "日志", "Logs"),
                                    )
                                        .size(BohrButtonSize::Sm)
                                        .variant(BohrButtonVariant::Ghost)
                                        .on_click(move |_, _, _| {
                                            b_l.emit(&PluginAction::OpenPluginLogs(pid_l.clone()));
                                        }),
                                ))
                                .when(!p.built_in, |this| {
                                    this.child(plugin_modals::record_plugin_audit(
                                        format!("plug-del-{}", p.id),
                                        BohrButton::new(
                                            format!("plug-del-{i}"),
                                            l(locale, "卸载", "Uninstall"),
                                        )
                                            .size(BohrButtonSize::Sm)
                                            .variant(BohrButtonVariant::Danger)
                                            .on_click(move |_, _, _| {
                                                b_u.emit(&PluginAction::UninstallPlugin(
                                                    pid_u.clone(),
                                                ));
                                            }),
                                    ))
                                }),
                        ),
                )
        }))
        .into_any_element()
}

pub(super) fn render_market_plugins(
    model: &PluginPageModel,
    overlay: &PluginOverlayState,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let entries = filter_market_plugins(model);
    let total_entries = entries.len();
    let visible_limit = overlay.visible_market_limit.max(1);
    let visible_entries: Vec<&MarketPluginItem> =
        entries.into_iter().take(visible_limit).collect();
    let has_more = total_entries > visible_entries.len();

    let cat_pills = div().flex().flex_wrap().gap(px(6.0)).children(
        PluginCategoryFilter::all()
            .into_iter()
            .enumerate()
            .map(|(i, cat)| {
                let active = model.category_filter == cat;
                let bus = actions.clone();
                BohrButton::new(format!("mkt-cat-{i}"), cat.label_for(locale))
                    .size(BohrButtonSize::Sm)
                    .variant(if active {
                        BohrButtonVariant::Primary
                    } else {
                        BohrButtonVariant::Secondary
                    })
                    .on_click(move |_, _, _| bus.emit(&PluginAction::SetCategory(cat)))
            }),
    );

    let mut authors = BTreeSet::new();
    for item in &model.market {
        if !item.author.trim().is_empty() {
            authors.insert(item.author.clone());
        }
    }
    let author_pills = (!authors.is_empty()).then(|| {
        let bus_all_a = actions.clone();
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(
                BohrButton::new("mkt-auth-all", l(locale, "全部作者", "All Authors"))
                    .size(BohrButtonSize::Sm)
                    .variant(if model.author_filter.is_empty() {
                        BohrButtonVariant::Soft
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .on_click(move |_, _, _| {
                        bus_all_a.emit(&PluginAction::SetAuthor(String::new()))
                    }),
            )
            .children(authors.into_iter().enumerate().map(|(ai, auth)| {
                let active = model.author_filter == auth;
                let a_val = auth.clone();
                let bus = actions.clone();
                BohrButton::new(format!("mkt-auth-{ai}"), auth)
                    .size(BohrButtonSize::Sm)
                    .variant(if active {
                        BohrButtonVariant::Soft
                    } else {
                        BohrButtonVariant::Ghost
                    })
                    .on_click(move |_, _, _| bus.emit(&PluginAction::SetAuthor(a_val.clone())))
            }))
    });

    let index_banner = model.index_status.as_ref().map(|idx| {
        hub_card(pal).p(px(12.0)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.fg)
                                .child(if locale.is_en() {
                                    format!("Index Source: {} ({})", idx.source_label, idx.source_url)
                                } else {
                                    format!("索引来源：{} ({})", idx.source_label, idx.source_url)
                                }),
                        )
                        .when_some(idx.last_fetched_at.clone(), |d, ts| {
                            d.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(pal.fg_muted)
                                    .child(if locale.is_en() {
                                        format!("Last synced: {ts}")
                                    } else {
                                        format!("最近同步：{ts}")
                                    }),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child({
                            let (badge_label, badge_tone) = if idx.origin_verified {
                                (
                                    l(locale, "官方来源已验证", "Official Verified Source"),
                                    HubBadgeTone::Success,
                                )
                            } else if idx.source_url.contains("127.0.0.1")
                                || idx.source_url.contains("localhost")
                                || idx.source_url.contains("[::1]")
                            {
                                (
                                    l(locale, "自定义测试索引", "Custom Test Index"),
                                    HubBadgeTone::Warning,
                                )
                            } else {
                                (l(locale, "自定义来源", "Custom Source"), HubBadgeTone::Warning)
                            };
                            hub_badge(badge_label, badge_tone, pal)
                        })
                        .when(idx.stale, |this| {
                            this.child(hub_badge(
                                l(locale, "回退缓存", "Cached Fallback"),
                                HubBadgeTone::Warning,
                                pal,
                            ))
                        })
                        .when(idx.expired, |this| {
                            this.child(hub_badge(
                                l(locale, "索引过期", "Index Expired"),
                                HubBadgeTone::Danger,
                                pal,
                            ))
                        }),
                ),
        )
    });

    let b_more = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .when_some(index_banner, |this, el| this.child(el))
        .child(cat_pills)
        .when_some(author_pills, |this, el| this.child(el))
        .child(if visible_entries.is_empty() {
            hub_empty_state(
                ThemeIconSlot::NavigationPlugin,
                l(
                    locale,
                    "没有符合筛选条件的扩展",
                    "No extensions match your filter",
                ),
                l(
                    locale,
                    "切换分类标签或调整搜索关键字再试",
                    "Try a different category or search keyword",
                ),
                None,
                pal,
            )
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .grid()
                        .grid_cols(if pal.embedded { 1 } else { 2 })
                        .gap(px(14.0))
                        .children(visible_entries.into_iter().enumerate().map(|(i, item)| {
                            render_market_plugin_card(
                                i,
                                item,
                                model.busy_ids.contains(&item.id),
                                actions,
                                locale,
                                pal,
                            )
                        })),
                )
                .when(has_more, |d| {
                    d.child(
                        div().flex().justify_center().child(
                            plugin_modals::record_plugin_audit(
                                "plug-market-load-more",
                                BohrButton::new(
                                    "plug-market-load-more-btn",
                                    if locale.is_en() {
                                        format!(
                                            "Load More (+40 · {} left)",
                                            total_entries.saturating_sub(visible_limit)
                                        )
                                    } else {
                                        format!(
                                            "加载更多 (+40 · 剩余 {} 项)",
                                            total_entries.saturating_sub(visible_limit)
                                        )
                                    },
                                )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .on_click(move |_, _, _| {
                                    b_more.emit(&PluginAction::LoadMoreMarket);
                                }),
                            ),
                        ),
                    )
                })
                .into_any_element()
        })
        .into_any_element()
}

fn render_market_plugin_card(
    i: usize,
    item: &MarketPluginItem,
    busy: bool,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    let trust_tone = match item.trust_tone {
        PluginTrustTone::Verified | PluginTrustTone::Pinned => HubBadgeTone::Success,
        PluginTrustTone::Community => HubBadgeTone::Info,
        PluginTrustTone::Unverified => HubBadgeTone::Warning,
    };
    let pid = item.id.clone();
    let bus = actions.clone();
    let fp_short = item
        .key_fingerprint_sha256
        .as_deref()
        .map(|s| s.chars().take(12).collect::<String>())
        .unwrap_or_else(|| l(locale, "无指纹", "No Fingerprint").to_string());

    let btn_label = match item.install_state.as_str() {
        "installed" => l(locale, "已安装", "Installed"),
        "built-in-blocked" => l(locale, "系统内置", "Built-in"),
        "update-available" => {
            if busy {
                l(locale, "更新中…", "Updating…")
            } else {
                l(locale, "更新", "Update")
            }
        }
        "incompatible" => l(locale, "不兼容", "Incompatible"),
        _ => {
            if busy {
                l(locale, "校验中…", "Verifying…")
            } else {
                l(locale, "获取", "Get")
            }
        }
    };
    let can_click = matches!(
        item.install_state.as_str(),
        "not-installed" | "available" | "update-available"
    ) && !busy;

    hub_card(pal)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(item.name.clone()),
                        )
                        .child(hub_badge(
                            format!("v{}", item.version),
                            HubBadgeTone::Neutral,
                            pal,
                        )),
                )
                .child(plugin_modals::record_plugin_audit(
                    format!("mkt-inst-{}", item.id),
                    BohrButton::new(format!("mkt-inst-{i}-{}", item.id), btn_label)
                        .size(BohrButtonSize::Sm)
                        .variant(if can_click {
                            BohrButtonVariant::Primary
                        } else {
                            BohrButtonVariant::Secondary
                        })
                        .disabled(!can_click)
                        .on_click(move |_, _, _| {
                            bus.emit(&PluginAction::InstallFromMarket(pid.clone()));
                        }),
                )),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.fg_muted)
                .child(item.description.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .child(hub_badge(
                    format!(
                        "{}{} · {fp_short}",
                        l(locale, "签名 ", "Signature "),
                        item.signature_status
                    ),
                    trust_tone,
                    pal,
                ))
                .children(
                    item.types
                        .iter()
                        .map(|t| hub_badge(t.clone(), HubBadgeTone::Accent, pal)),
                ),
        )
        .into_any_element()
}

pub(super) fn render_plugin_updates(
    updates: &[&MarketPluginItem],
    model: &PluginPageModel,
    actions: &PluginActions,
    locale: UiLocale,
    pal: &HubPalette,
) -> AnyElement {
    if updates.is_empty() {
        return hub_empty_state(
            ThemeIconSlot::LibrarySelected,
            l(locale, "所有扩展均为最新版本", "All Extensions Up to Date"),
            l(
                locale,
                "稍后可通过“刷新市场”重新检查签名更新",
                "Check again later by clicking \"Refresh Market\"",
            ),
            None,
            pal,
        );
    }
    let bus_all = actions.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            hub_card(pal).child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(if locale.is_en() {
                                format!("{} updates available", updates.len())
                            } else {
                                format!("发现 {} 个可用更新", updates.len())
                            }),
                    )
                    .child(
                        BohrButton::new("plug-upd-all", l(locale, "全部更新", "Update All"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Primary)
                            .on_click(move |_, _, _| bus_all.emit(&PluginAction::UpdateAllPlugins)),
                    ),
            ),
        )
        .child(
            div()
                .grid()
                .grid_cols(2)
                .gap(px(14.0))
                .children(updates.iter().enumerate().map(|(i, item)| {
                    render_market_plugin_card(
                        i,
                        item,
                        model.busy_ids.contains(&item.id),
                        actions,
                        locale,
                        pal,
                    )
                })),
        )
        .into_any_element()
}
