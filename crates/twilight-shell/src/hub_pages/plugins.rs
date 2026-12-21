use super::*;

mod lists;
use lists::{render_installed_plugins, render_market_plugins, render_plugin_updates};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PluginTab {
    #[default]
    Installed,
    Market,
    Updates,
}

impl PluginTab {
    pub const fn all() -> [Self; 3] {
        [Self::Installed, Self::Market, Self::Updates]
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Installed, UiLocale::EnUs) => "Installed",
            (Self::Installed, UiLocale::ZhCn) => "已安装",
            (Self::Market, UiLocale::EnUs) => "Discover Market",
            (Self::Market, UiLocale::ZhCn) => "发现市场",
            (Self::Updates, UiLocale::EnUs) => "Updates",
            (Self::Updates, UiLocale::ZhCn) => "可用更新",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PluginCategoryFilter {
    #[default]
    All,
    Provider,
    Tool,
    Ui,
    Theme,
    Dsp,
}

impl PluginCategoryFilter {
    pub const fn all() -> [Self; 6] {
        [
            Self::All,
            Self::Provider,
            Self::Tool,
            Self::Ui,
            Self::Theme,
            Self::Dsp,
        ]
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Provider => "provider",
            Self::Tool => "tool",
            Self::Ui => "ui",
            Self::Theme => "theme",
            Self::Dsp => "dsp",
        }
    }

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::All, UiLocale::EnUs) => "All Types",
            (Self::All, UiLocale::ZhCn) => "全部类型",
            (Self::Provider, UiLocale::EnUs) => "Audio Providers",
            (Self::Provider, UiLocale::ZhCn) => "音源 Provider",
            (Self::Tool, UiLocale::EnUs) => "Utilities",
            (Self::Tool, UiLocale::ZhCn) => "效率工具",
            (Self::Ui, UiLocale::EnUs) => "Experiences",
            (Self::Ui, UiLocale::ZhCn) => "界面体验",
            (Self::Theme, UiLocale::EnUs) => "Themes",
            (Self::Theme, UiLocale::ZhCn) => "主题视觉",
            (Self::Dsp, UiLocale::EnUs) => "Audio DSP",
            (Self::Dsp, UiLocale::ZhCn) => "音频 DSP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PluginTrustTone {
    Verified,
    Pinned,
    Community,
    #[default]
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPluginItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub types: Vec<String>,
    pub built_in: bool,
    pub enabled: bool,
    pub status: String,
    pub has_settings: bool,
    pub has_experiences: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketPluginItem {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub types: Vec<String>,
    pub tags: Vec<String>,
    pub repository: Option<String>,
    pub install_state: String,
    pub signature_status: String,
    pub key_fingerprint_sha256: Option<String>,
    pub trust_tone: PluginTrustTone,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginIndexStatusBanner {
    pub source_label: String,
    pub source_url: String,
    pub last_fetched_at: Option<String>,
    pub expires_at: Option<String>,
    pub stale: bool,
    pub expired: bool,
    pub origin_verified: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginPageModel {
    pub active_tab: PluginTab,
    pub search_query: String,
    pub category_filter: PluginCategoryFilter,
    pub author_filter: String,
    pub dev_mode: bool,
    pub installed: Vec<InstalledPluginItem>,
    pub market: Vec<MarketPluginItem>,
    pub index_status: Option<PluginIndexStatusBanner>,
    pub busy_ids: BTreeSet<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginAction {
    SelectTab(PluginTab),
    UpdateSearch(String),
    SetCategory(PluginCategoryFilter),
    SetAuthor(String),
    TogglePluginEnabled { plugin_id: String, enabled: bool },
    OpenPluginSettings(String),
    OpenPluginLogs(String),
    OpenPluginExperience(String),
    UninstallPlugin(String),
    InstallTepPackage,
    InstallDevDirectory,
    ToggleDevMode(bool),
    RefreshMarket,
    InstallFromMarket(String),
    UpdateAllPlugins,
    LoadMoreMarket,
    ClosePluginModal,
    UpdateInstallPathInput(String),
    BrowseInstallPathNative(String),
    SubmitInstallPath { kind: String, path: String },
    ConfirmInstallPreview,
    UpdateSettingField { key: String, value_json: String },
    SavePluginSettings,
    ResetPluginSettings,
    RunSettingsPanelCommand { plugin_id: String, command: String },
    RunSettingsFormAction { plugin_id: String, key: String },
    RefreshPluginLogs(String),
    ClearPluginLogs(String),
    CopyPluginLogPath(String),
    ToggleUninstallRemoveData(bool),
    ConfirmUninstallPlugin,
    ClosePluginExperience,
    DispatchExperienceAction {
        plugin_id: String,
        experience_id: String,
        action_id: String,
        bind_key: Option<String>,
        value_json: Option<String>,
    },
    RefreshExtensionPage,
    ToggleExperienceConsole,
    UpdateConsoleInput(String),
    RunExperienceConsoleCommand,
    ClearExperienceConsole,
}

pub type PluginActions = ActionBus<PluginAction>;

/// Filters market entries by category (`provider|tool|ui|theme|dsp`), author, and search text.
pub fn filter_market_plugins(model: &PluginPageModel) -> Vec<&MarketPluginItem> {
    let q = model.search_query.trim().to_ascii_lowercase();
    let cat_key = model.category_filter.key();
    model
        .market
        .iter()
        .filter(|m| {
            let cat_ok = cat_key.is_empty() || m.types.iter().any(|t| t == cat_key);
            let auth_ok = model.author_filter.is_empty() || m.author == model.author_filter;
            let q_ok = q.is_empty()
                || m.name.to_ascii_lowercase().contains(&q)
                || m.author.to_ascii_lowercase().contains(&q)
                || m.description.to_ascii_lowercase().contains(&q)
                || m.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q));
            cat_ok && auth_ok && q_ok
        })
        .collect()
}

/// Returns plugins whose `install_state == "update-available"`.
pub fn plugin_updates(model: &PluginPageModel) -> Vec<&MarketPluginItem> {
    model
        .market
        .iter()
        .filter(|m| m.install_state == "update-available")
        .collect()
}

#[derive(Clone, IntoElement)]
pub struct PluginPageView {
    pub model: PluginPageModel,
    pub actions: PluginActions,
    pub overlay: PluginOverlayState,
    embedded_console: bool,
}

impl PluginPageView {
    pub fn new(model: PluginPageModel, actions: PluginActions) -> Self {
        Self {
            model,
            actions,
            overlay: PluginOverlayState::default(),
            embedded_console: false,
        }
    }

    pub fn with_overlay(mut self, overlay: PluginOverlayState) -> Self {
        self.overlay = overlay;
        self
    }

    pub fn embedded_console(mut self, embedded: bool) -> Self {
        self.embedded_console = embedded;
        self
    }
}

impl RenderOnce for PluginPageView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let mut pal = HubPalette::from_theme(ActiveThemeState::for_window(window, cx));
        pal.embedded = self.embedded_console;
        let confirmed = ActiveThemeState::try_global(cx).map(|t| &t.palette);
        let content_bg = confirmed.filter(|p| p.is_dark).map_or(rgb(0xfafaf9).into(), |p| p.app_bg);
        if pal.embedded {
            // PluginPage uses the confirmed theme's primary-600, not the terminal's primary-500.
            if let Some(p) = confirmed { pal.primary = p.primary; }
            pal.primary_soft = rgba(0x6366f11a).into();
        }
        let updates = plugin_updates(&self.model);
        let update_count = updates.len();

        let b_tep = self.actions.clone();
        let b_dir = self.actions.clone();
        let b_ref = self.actions.clone();
        let b_dev = self.actions.clone();
        let b_q = self.actions.clone();
        let b_clr = self.actions.clone();
        let q_focus = make_focus_handle("plugin-search", window, cx);

        // Left fixed 236px sidebar (`扩展中心` + `已安装`/`发现市场`/`更新` + bottom `开发者模式`).
        let left_rail = div()
            .w(px(236.0))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(pal.card_border)
            .flex()
            .flex_col()
            .justify_between()
            .pb(px(108.0))
            .when(self.embedded_console, |d| d.w(px(240.)).pb_0())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .p(px(16.0))
                    .when(self.embedded_console, |d| d.pt(px(56.)).gap(px(24.)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(9.0))
                            .px(px(6.0))
                            .py(px(4.0))
                            .child(
                                ThemeIcon::new(ThemeIconSlot::NavigationPlugin)
                                    .size(px(18.0))
                                    .color(pal.fg),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .child(l(locale, "扩展中心", "Extensions")),
                            ),
                    )
                    .child(div().flex().flex_col().gap(px(6.0)).children(
                        PluginTab::all().into_iter().enumerate().map(|(i, tab)| {
                            let active = self.model.active_tab == tab;
                            let bus = self.actions.clone();
                            let icon_svg = match tab {
                                PluginTab::Installed => ui_svgs::CHECK_CIRCLE,
                                PluginTab::Market => ui_svgs::COMPASS,
                                PluginTab::Updates => ui_svgs::CLOUD_DOWNLOAD,
                            };
                            let base_lbl = match tab {
                                PluginTab::Updates => l(locale, "更新", "Updates"),
                                _ => tab.label_for(locale),
                            };
                            let label = if tab == PluginTab::Updates && update_count > 0 {
                                format!("{base_lbl} ({update_count})")
                            } else {
                                base_lbl.to_string()
                            };
                            let tab_id = format!("plug-tab-{i}");
                            plugin_modals::record_plugin_audit(
                                tab_id.clone(),
                                div()
                                    .id(ElementId::Name(SharedString::from(tab_id)))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .px(px(14.0))
                                    .h(px(40.0))
                                    .rounded(px(12.0))
                                    .bg(if active {
                                        pal.primary_soft
                                    } else {
                                        Hsla::transparent_black()
                                    })
                                    .hover(move |s| if active { s } else { s.bg(pal.hover_bg) })
                                    .cursor_pointer()
                                    .on_click(move |_, _, _| bus.emit(&PluginAction::SelectTab(tab)))
                                    .child(ui_svg_icon(
                                        icon_svg,
                                        px(15.5),
                                        if active { pal.primary } else { pal.fg_muted },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(if active {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .text_color(if active { pal.primary } else { pal.fg_muted })
                                            .child(label),
                                    ),
                            )
                        }),
                    )),
            )
            .child(
                div()
                    .px(px(18.0))
                    .py(px(16.0))
                    .border_t_1()
                    .border_color(pal.card_border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(pal.fg_muted)
                            .child(l(locale, "开发者模式", "Developer Mode")),
                    )
                    .child(plugin_modals::record_plugin_audit(
                        "plug-dev-sw",
                        BohrSwitch::new("plug-dev-sw", self.model.dev_mode).on_toggle(
                            move |next, _, _| {
                                b_dev.emit(&PluginAction::ToggleDevMode(next));
                            },
                        ),
                    )),
            );

        let search_placeholder = match self.model.active_tab {
            PluginTab::Installed => l(
                locale,
                "搜索已安装插件名称或作者...",
                "Search installed plugin name or author...",
            ),
            PluginTab::Market => l(
                locale,
                "搜索名称、开发者、描述或标签...",
                "Search name, developer, description, or tags...",
            ),
            PluginTab::Updates => l(
                locale,
                "在可用更新中搜索...",
                "Search available updates...",
            ),
        };
        let top_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .when(self.embedded_console, |d| d.h(px(104.)).pt(px(32.)).flex_shrink_0())
            .child(
                SearchField::new("plug-search-in", self.model.search_query.clone())
                    .placeholder(search_placeholder)
                    .track_focus(q_focus)
                    .on_change(move |v, win, _| {
                        b_q.emit(&PluginAction::UpdateSearch(v));
                        win.refresh();
                    })
                    .on_clear(move |win, _| {
                        b_clr.emit(&PluginAction::UpdateSearch(String::new()));
                        win.refresh();
                    })
                    .w(px(300.0)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .when(self.model.active_tab == PluginTab::Market, |this| {
                        this.child(plugin_modals::record_plugin_audit(
                            "plug-refresh-market",
                            BohrButton::new(
                                "plug-refresh-market",
                                if self.model.loading {
                                    l(locale, "刷新中…", "Refreshing…")
                                } else {
                                    l(locale, "刷新市场", "Refresh Market")
                                },
                            )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .disabled(self.model.loading)
                            .on_click(move |_, _, _| b_ref.emit(&PluginAction::RefreshMarket)),
                        ))
                    })
                    .when(self.model.active_tab == PluginTab::Installed, |this| {
                        this.child(plugin_modals::record_plugin_audit(
                            "plug-install-tep",
                            BohrButton::new(
                                "plug-install-tep",
                                l(locale, "从本地安装包 (.tep)", "Install from .tep Package"),
                            )
                                .size(BohrButtonSize::Sm)
                                .variant(BohrButtonVariant::Secondary)
                                .icon(ThemeIconSlot::LibraryFolder)
                                .on_click(move |_, _, _| {
                                    b_tep.emit(&PluginAction::InstallTepPackage)
                                }),
                        ))
                        .when(self.model.dev_mode, |inner| {
                            inner.child(plugin_modals::record_plugin_audit(
                                "plug-install-dir",
                                BohrButton::new(
                                    "plug-install-dir",
                                    l(locale, "加载开发目录", "Load Dev Directory"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Soft)
                                    .on_click(move |_, _, _| {
                                        b_dir.emit(&PluginAction::InstallDevDirectory);
                                    }),
                            ))
                        })
                    }),
            );

        let section_title = match self.model.active_tab {
            PluginTab::Installed => (
                l(locale, "已安装扩展", "Installed Extensions"),
                self.model.installed.len(),
            ),
            PluginTab::Market => (
                l(locale, "发现市场", "Discover Market"),
                self.model.market.len(),
            ),
            PluginTab::Updates => (l(locale, "可用更新", "Available Updates"), update_count),
        };

        let body: AnyElement = match self.model.active_tab {
            PluginTab::Installed => {
                render_installed_plugins(&self.model, &self.overlay, &self.actions, locale, &pal)
            }
            PluginTab::Market => {
                render_market_plugins(&self.model, &self.overlay, &self.actions, locale, &pal)
            }
            PluginTab::Updates => {
                render_plugin_updates(&updates, &self.model, &self.actions, locale, &pal)
            }
        };

        let overlay_layers =
            plugin_modals::render_plugin_overlays(&self.overlay, &self.actions, window, cx, &pal);

        div()
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .overflow_hidden()
            .when(self.embedded_console, |d| d.py(px(24.)))
            .child(left_rail)
            .child(
                div()
                    .id("plugins-page-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .pt(px(18.0))
                    .pb(px(if self.embedded_console { 24. } else { 120. }))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .when(self.embedded_console, |d| d.bg(content_bg).px(px(32.)).pt_0().gap(px(28.)))
                    .child(top_bar)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(24.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(pal.fg)
                                    .child(section_title.0),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .bg(pal.subtle_bg)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(pal.fg_muted)
                                    .child(format!("{}", section_title.1)),
                            ),
                    )
                    .when_some(self.model.error.clone(), |this, e| {
                        this.child(hub_banner(e, true, &pal))
                    })
                    .when_some(self.model.warning.clone(), |this, w| {
                        this.child(hub_banner(w, false, &pal))
                    })
                    .when_some(self.overlay.notice.clone(), |this, n| {
                        this.child(hub_banner(n, false, &pal))
                    })
                    .child(body),
            )
            .children(overlay_layers)
            .into_any_element()
    }
}
