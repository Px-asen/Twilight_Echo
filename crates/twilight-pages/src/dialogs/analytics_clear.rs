//! ListeningStatsClearDialog (`ListeningStatsClearDialog.vue` full parity).

use super::*;
use crate::dialogs::persistent_focus;
use std::collections::{HashMap, HashSet};
use twilight_core::{epoch_days_from_day_key, is_listening_stats_day, utc_day_key_from_epoch_ms};
use twilight_ui::{ActiveLocaleState, ActiveThemeState, UiLocale, l};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ClearPreset {
    Today,
    #[default]
    Days7,
    Days30,
    Days90,
    Custom,
    All,
}

impl ClearPreset {
    pub const ALL: &'static [ClearPreset] = &[
        ClearPreset::Today,
        ClearPreset::Days7,
        ClearPreset::Days30,
        ClearPreset::Days90,
        ClearPreset::Custom,
        ClearPreset::All,
    ];

    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Today => l(locale, "今天", "Today"),
            Self::Days7 => l(locale, "近 7 天", "Last 7 Days"),
            Self::Days30 => l(locale, "近 30 天", "Last 30 Days"),
            Self::Days90 => l(locale, "近 90 天", "Last 90 Days"),
            Self::Custom => l(locale, "自定义日期", "Custom Range"),
            Self::All => l(locale, "全部数据", "All Data"),
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Days7 => "7",
            Self::Days30 => "30",
            Self::Days90 => "90",
            Self::Custom => "custom",
            Self::All => "all",
        }
    }

    pub fn preset_days(self) -> Option<i64> {
        match self {
            Self::Today => Some(1),
            Self::Days7 => Some(7),
            Self::Days30 => Some(30),
            Self::Days90 => Some(90),
            Self::Custom | Self::All => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnalyticsClearAction {
    SelectPreset(ClearPreset),
    SetCustomStart(String),
    SetCustomEnd(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsClearModel {
    pub preset: ClearPreset,
    pub custom_start: String,
    pub custom_end: String,
    pub today_utc: String,
    #[serde(default)]
    pub revision: Option<i64>,
    /// `(day_key, seconds)` pairs loaded from SQLite `listening_daily_stats`.
    pub daily_totals: HashMap<String, f64>,
    /// `(day_key, stat_key)` pairs for exact distinct track counts per range.
    pub day_track_pairs: Vec<(String, String)>,
    pub total_seconds_all: f64,
    pub total_track_count: usize,
    pub has_undated_tracks: bool,
    pub busy: bool,
    pub error: String,
}

impl Default for AnalyticsClearModel {
    fn default() -> Self {
        let today = utc_day_key_from_epoch_ms(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
        );
        Self {
            preset: ClearPreset::Days7,
            custom_start: today.clone(),
            custom_end: today.clone(),
            today_utc: today,
            revision: None,
            daily_totals: HashMap::new(),
            day_track_pairs: Vec::new(),
            total_seconds_all: 0.0,
            total_track_count: 0,
            has_undated_tracks: false,
            busy: false,
            error: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClearPreviewSummary {
    pub start_day: Option<String>,
    pub end_day: Option<String>,
    pub day_count: usize,
    pub seconds: f64,
    pub track_count: usize,
    pub show_undated_warning: bool,
    pub validation_error: Option<String>,
}

impl ClearPreviewSummary {
    /// Returns whether the undated-tracks guidance banner should be rendered (including on undated-only DBs
    /// where the selected date range has zero dated records).
    pub fn should_render_undated_warning(&self) -> bool {
        self.validation_error.is_none() && self.show_undated_warning
    }
}

impl AnalyticsClearModel {
    pub fn resolved_range(&self) -> Result<(Option<String>, Option<String>), String> {
        self.resolved_range_for(UiLocale::ZhCn)
    }

    pub fn resolved_range_for(
        &self,
        locale: UiLocale,
    ) -> Result<(Option<String>, Option<String>), String> {
        if self.preset == ClearPreset::All {
            return Ok((None, None));
        }
        let today = if is_listening_stats_day(&self.today_utc) {
            self.today_utc.clone()
        } else {
            utc_day_key_from_epoch_ms(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0),
            )
        };
        if let Some(days) = self.preset.preset_days() {
            let today_epoch = epoch_days_from_day_key(&today).unwrap_or(0);
            let start_epoch = today_epoch - (days - 1);
            let start = utc_day_key_from_epoch_ms(start_epoch * 86_400 * 1000);
            return Ok((Some(start), Some(today)));
        }
        // Custom
        let s = self.custom_start.trim().to_string();
        let e = self.custom_end.trim().to_string();
        if !is_listening_stats_day(&s) || !is_listening_stats_day(&e) {
            return Err(l(
                locale,
                "请输入有效的起止日期（YYYY-MM-DD）",
                "Enter valid start and end dates (YYYY-MM-DD)",
            )
            .into());
        }
        if s > e {
            return Err(l(
                locale,
                "开始日期不能晚于结束日期",
                "Start date cannot be later than end date",
            )
            .into());
        }
        if e > today {
            return Err(if locale.is_en() {
                format!("End date cannot be later than today (UTC {today})")
            } else {
                format!("结束日期不能晚于今天（UTC {today}）")
            });
        }
        Ok((Some(s), Some(e)))
    }

    pub fn preview(&self) -> ClearPreviewSummary {
        self.preview_for(UiLocale::ZhCn)
    }

    pub fn preview_for(&self, locale: UiLocale) -> ClearPreviewSummary {
        let (start_day, end_day) = match self.resolved_range_for(locale) {
            Ok(pair) => pair,
            Err(err) => {
                return ClearPreviewSummary {
                    start_day: None,
                    end_day: None,
                    day_count: 0,
                    seconds: 0.0,
                    track_count: 0,
                    show_undated_warning: false,
                    validation_error: Some(err),
                };
            }
        };

        if start_day.is_none() && end_day.is_none() {
            let mut active_days: HashSet<&str> = self
                .daily_totals
                .iter()
                .filter(|(_, sec)| **sec > 0.0)
                .map(|(d, _)| d.as_str())
                .collect();
            for (day, _) in &self.day_track_pairs {
                active_days.insert(day.as_str());
            }
            return ClearPreviewSummary {
                start_day: None,
                end_day: None,
                day_count: active_days.len(),
                seconds: self.total_seconds_all,
                track_count: self.total_track_count,
                show_undated_warning: false,
                validation_error: None,
            };
        }

        let s = start_day.as_deref().unwrap_or("0000-01-01");
        let e = end_day.as_deref().unwrap_or("9999-12-31");
        let mut active_days: HashSet<&str> = HashSet::new();
        let mut seconds = 0.0f64;
        for (day, &sec) in &self.daily_totals {
            if day.as_str() >= s && day.as_str() <= e && sec > 0.0 {
                active_days.insert(day.as_str());
                seconds += sec;
            }
        }
        let mut track_keys = HashSet::new();
        for (day, key) in &self.day_track_pairs {
            if day.as_str() >= s && day.as_str() <= e {
                active_days.insert(day.as_str());
                track_keys.insert(key.as_str());
            }
        }
        ClearPreviewSummary {
            start_day,
            end_day,
            day_count: active_days.len(),
            seconds,
            track_count: track_keys.len(),
            show_undated_warning: self.has_undated_tracks,
            validation_error: None,
        }
    }

    pub fn can_clear(&self) -> bool {
        let p = self.preview();
        p.validation_error.is_none() && (p.day_count > 0 || p.track_count > 0 || p.seconds > 0.0)
    }

    pub fn scope_description(&self) -> String {
        self.scope_description_for(UiLocale::ZhCn)
    }

    pub fn scope_description_for(&self, locale: UiLocale) -> String {
        match self.preset {
            ClearPreset::Today => {
                if locale.is_en() {
                    format!(
                        "Clear listening duration and play records for today (UTC {})",
                        self.today_utc
                    )
                } else {
                    format!("清除今天（UTC {}）的听歌时长与播放记录", self.today_utc)
                }
            }
            ClearPreset::Days7 => l(
                locale,
                "清除最近 7 天（含今天，UTC）的听歌时长与曲目记录",
                "Clear listening duration and track records for the last 7 days (including today, UTC)",
            )
            .into(),
            ClearPreset::Days30 => l(
                locale,
                "清除最近 30 天（含今天，UTC）的听歌时长与曲目记录",
                "Clear listening duration and track records for the last 30 days (including today, UTC)",
            )
            .into(),
            ClearPreset::Days90 => l(
                locale,
                "清除最近 90 天（含今天，UTC）的听歌时长与曲目记录",
                "Clear listening duration and track records for the last 90 days (including today, UTC)",
            )
            .into(),
            ClearPreset::Custom => l(
                locale,
                "按指定的 UTC 起止日期范围清除每日时长并重新核算榜单",
                "Clear daily duration within the specified UTC date range and recalculate rankings",
            )
            .into(),
            ClearPreset::All => l(
                locale,
                "清空全部每日听歌记录、曲目播放次数与热力图足迹",
                "Clear all daily listening records, track play counts, and activity heatmap",
            )
            .into(),
        }
    }

    pub fn format_duration(seconds: f64) -> String {
        Self::format_duration_for(seconds, UiLocale::ZhCn)
    }

    pub fn format_duration_for(seconds: f64, locale: UiLocale) -> String {
        let rounded = if seconds.is_finite() && seconds > 0.0 {
            seconds.round() as u64
        } else {
            0
        };
        if rounded < 60 {
            return if locale.is_en() {
                format!("{rounded}s")
            } else {
                format!("{rounded}秒")
            };
        }
        let minutes = rounded / 60;
        if minutes < 60 {
            return if locale.is_en() {
                format!("{minutes}m")
            } else {
                format!("{minutes}分钟")
            };
        }
        let hours = minutes / 60;
        let rem = minutes % 60;
        if rem == 0 {
            if locale.is_en() {
                format!("{hours}h")
            } else {
                format!("{hours}小时")
            }
        } else if locale.is_en() {
            format!("{hours}h {rem}m")
        } else {
            format!("{hours}小时{rem}分钟")
        }
    }
}

pub(super) fn render(
    host: &DialogsHostView,
    window: &mut Window,
    cx: &mut Context<DialogsHostView>,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let m = &host.model.analytics_clear;
    let preview = m.preview_for(locale);
    let busy = m.busy;

    let mut chips = div().flex().flex_row().flex_wrap().gap(px(8.0));
    for preset in ClearPreset::ALL {
        let selected = m.preset == *preset;
        let p_val = *preset;
        chips = chips.child(
            div()
                .id(SharedString::from(format!("stats-clear-preset-{}", preset.id())))
                .px(px(12.0))
                .py(px(7.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(if selected { p.primary } else { p.card_border })
                .bg(if selected {
                    p.primary.opacity(0.14)
                } else {
                    p.subtle_bg
                })
                .text_size(px(12.5))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if selected { p.primary } else { p.neutral_900 })
                .when(!busy, |d| {
                    d.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            this.model.analytics_clear.preset = p_val;
                            this.model.analytics_clear.error.clear();
                            cx.notify();
                        }))
                })
                .child(preset.label_for(locale)),
        );
    }

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.neutral_500)
                .child(l(
                    locale,
                    "选择要清除的时间范围（按 UTC 日期统计）：",
                    "Choose the time range to clear (by UTC date):",
                )),
        )
        .child(chips)
        .child(
            div()
                .text_size(px(12.0))
                .text_color(p.neutral_500)
                .child(m.scope_description_for(locale)),
        );

    if m.preset == ClearPreset::Custom {
        let start_focus = persistent_focus("stats-clear-start-focus", window, cx);
        let end_focus = persistent_focus("stats-clear-end-focus", window, cx);
        let entity = cx.entity().clone();
        let entity_end = cx.entity().clone();
        col = col.child(
            div()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(p.neutral_500)
                                .child(l(
                                    locale,
                                    "开始日期 (YYYY-MM-DD)",
                                    "Start Date (YYYY-MM-DD)",
                                )),
                        )
                        .child(
                            BohrInput::new("stats-clear-start", m.custom_start.clone())
                                .placeholder("YYYY-MM-DD")
                                .track_focus(start_focus)
                                .on_change(move |val, _w, cx| {
                                    entity.update(cx, |this, cx| {
                                        this.model.analytics_clear.custom_start = val;
                                        this.model.analytics_clear.error.clear();
                                        cx.notify();
                                    });
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(p.neutral_500)
                                .child(l(
                                    locale,
                                    "结束日期 (YYYY-MM-DD)",
                                    "End Date (YYYY-MM-DD)",
                                )),
                        )
                        .child(
                            BohrInput::new("stats-clear-end", m.custom_end.clone())
                                .placeholder("YYYY-MM-DD")
                                .track_focus(end_focus)
                                .on_change(move |val, _w, cx| {
                                    entity_end.update(cx, |this, cx| {
                                        this.model.analytics_clear.custom_end = val;
                                        this.model.analytics_clear.error.clear();
                                        cx.notify();
                                    });
                                }),
                        ),
                ),
        );
    }

    if let Some(ref err) = preview.validation_error {
        col = col.child(
            div()
                .p(px(12.0))
                .rounded(px(12.0))
                .bg(p.danger.opacity(0.10))
                .border_1()
                .border_color(p.danger.opacity(0.35))
                .text_size(px(12.0))
                .text_color(p.danger)
                .child(err.clone()),
        );
    } else if preview.day_count == 0 && preview.track_count == 0 && preview.seconds <= 0.0 {
        col = col.child(
            div()
                .p(px(14.0))
                .rounded(px(12.0))
                .bg(p.subtle_bg)
                .border_1()
                .border_color(p.card_border)
                .text_size(px(12.5))
                .text_color(p.neutral_500)
                .child(l(
                    locale,
                    "此范围没有可清除的记录。",
                    "No records to clear in this range.",
                )),
        );
    } else {
        let range_label = match (&preview.start_day, &preview.end_day) {
            (Some(s), Some(e)) => {
                if locale.is_en() {
                    format!("{s} to {e} (UTC)")
                } else {
                    format!("{s} 至 {e}（UTC）")
                }
            }
            _ => l(locale, "全部历史记录", "All History").to_string(),
        };
        let preview_box = div()
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(p.subtle_bg)
            .border_1()
            .border_color(p.card_border)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .text_size(px(11.5))
                    .text_color(p.neutral_500)
                    .child(l(locale, "预计清除范围", "Estimated Clear Scope"))
                    .child(range_label),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(p.neutral_500)
                                    .child(l(locale, "涉及天数", "Days")),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(if locale.is_en() {
                                        format!(
                                            "{} {}",
                                            preview.day_count,
                                            if preview.day_count == 1 { "day" } else { "days" }
                                        )
                                    } else {
                                        format!("{} 天", preview.day_count)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(p.neutral_500)
                                    .child(l(locale, "聆听时长", "Listening Time")),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(AnalyticsClearModel::format_duration_for(
                                        preview.seconds,
                                        locale,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(p.neutral_500)
                                    .child(l(locale, "涉及曲目", "Tracks")),
                            )
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(if locale.is_en() {
                                        format!(
                                            "{} {}",
                                            preview.track_count,
                                            if preview.track_count == 1 {
                                                "track"
                                            } else {
                                                "tracks"
                                            }
                                        )
                                    } else {
                                        format!("{} 首", preview.track_count)
                                    }),
                            ),
                    ),
            );
        col = col.child(preview_box);
    }

    if preview.should_render_undated_warning() {
        col = col.child(
            div()
                .id("stats-clear-undated-warning")
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(p.warning.opacity(0.10))
                .border_1()
                .border_color(p.warning.opacity(0.32))
                .text_size(px(11.5))
                .text_color(p.warning)
                .child(l(
                    locale,
                    "注意：部分早期曲目记录缺少日期明细，仅按日期范围清除不会移除这些无日期累计数据；如需彻底清空请选择「全部数据」。",
                    "Note: some legacy track records lack date breakdowns and won't be removed by a date-range clear. Choose \"All Data\" to clear everything.",
                )),
        );
    }

    if !m.error.is_empty() {
        col = col.child(
            div()
                .text_size(px(12.0))
                .text_color(p.danger)
                .child(m.error.clone()),
        );
    }

    col.child(
        div()
            .text_size(px(11.5))
            .text_color(p.neutral_500)
            .child(l(
                locale,
                "仅清除本地听歌统计记录，不会删除本地音乐文件、歌单或收藏。",
                "Clears local listening stats only; local music files, playlists, and favorites are untouched.",
            )),
    )
    .into_any_element()
}
