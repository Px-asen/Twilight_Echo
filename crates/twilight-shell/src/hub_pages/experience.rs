use super::*;

mod schema;
pub use schema::*;

/// Parses an arbitrary JSON `Value` or binds `$item.<field>` keys cleanly.
fn resolve_bound_text(
    template: &str,
    bind_key: Option<&str>,
    state: &BTreeMap<String, Value>,
) -> String {
    if let Some(key) = bind_key
        && let Some(val) = lookup_state_path(state, key)
    {
        return json_scalar_string(val);
    }
    template.to_string()
}

fn lookup_state_path<'a>(state: &'a BTreeMap<String, Value>, path: &str) -> Option<&'a Value> {
    let mut parts = path.split('.');
    let first = parts.next()?;
    let mut current = state.get(first)?;
    for part in parts {
        current = current.get(part)?;
    }
    Some(current)
}

fn json_scalar_string(val: &Value) -> String {
    match val {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => val.to_string(),
    }
}

fn map_experience_icon(name: &str) -> ThemeIconSlot {
    match name.trim() {
        "navigation.home" | "home" => ThemeIconSlot::NavigationHome,
        "navigation.songs" | "music" => ThemeIconSlot::NavigationSongs,
        "navigation.artists" | "artist" => ThemeIconSlot::NavigationArtists,
        "navigation.albums" | "album" => ThemeIconSlot::NavigationAlbums,
        "navigation.playlists" | "playlist" => ThemeIconSlot::NavigationPlaylists,
        "navigation.radio" | "radio" => ThemeIconSlot::NavigationRadio,
        "navigation.plugin" | "plugin" => ThemeIconSlot::NavigationPlugin,
        "navigation.settings" | "settings" => ThemeIconSlot::NavigationSettings,
        "navigation.search" | "search" => ThemeIconSlot::NavigationSearch,
        "navigation.refresh" | "refresh" => ThemeIconSlot::NavigationRefresh,
        "playback.play" | "play" => ThemeIconSlot::PlaybackPlay,
        "playback.pause" | "pause" => ThemeIconSlot::PlaybackPause,
        "playback.next" | "next" => ThemeIconSlot::PlaybackNext,
        "playback.previous" | "previous" => ThemeIconSlot::PlaybackPrevious,
        "playback.favorite" | "favorite" => ThemeIconSlot::PlaybackFavorite,
        "library.add" | "add" => ThemeIconSlot::LibraryAdd,
        _ => ThemeIconSlot::NavigationPlugin,
    }
}

fn map_experience_tone(tone: &Option<ExperienceWidgetTone>) -> HubBadgeTone {
    match tone.as_ref().unwrap_or(&ExperienceWidgetTone::Default) {
        ExperienceWidgetTone::Default | ExperienceWidgetTone::Muted => HubBadgeTone::Neutral,
        ExperienceWidgetTone::Accent => HubBadgeTone::Accent,
        ExperienceWidgetTone::Success => HubBadgeTone::Success,
        ExperienceWidgetTone::Warning => HubBadgeTone::Warning,
        ExperienceWidgetTone::Danger => HubBadgeTone::Danger,
    }
}

fn apply_axis_alignment(
    mut d: gpui::Div,
    align: &Option<ExperienceAxisAlign>,
    justify: &Option<ExperienceAxisJustify>,
) -> gpui::Div {
    if let Some(a) = align {
        d = match a {
            ExperienceAxisAlign::Start => d.items_start(),
            ExperienceAxisAlign::Center => d.items_center(),
            ExperienceAxisAlign::End => d.items_end(),
            ExperienceAxisAlign::Stretch => d.items_stretch(),
        };
    }
    if let Some(j) = justify {
        d = match j {
            ExperienceAxisJustify::Start => d.justify_start(),
            ExperienceAxisJustify::Center => d.justify_center(),
            ExperienceAxisJustify::End => d.justify_end(),
            ExperienceAxisJustify::SpaceBetween => d.justify_between(),
        };
    }
    d
}

/// Resolves virtual list item slice from `doc.state[bind_items]`, capping at `max_items`.
pub fn resolve_virtual_list_items<'a>(
    state: &'a BTreeMap<String, Value>,
    bind_items: &str,
    max_items: Option<u32>,
) -> Vec<&'a Value> {
    let Some(Value::Array(arr)) = lookup_state_path(state, bind_items) else {
        return Vec::new();
    };
    let cap = max_items.unwrap_or(500) as usize;
    arr.iter().take(cap).collect()
}

/// Renders an [`ExperienceUiDocument`] (`ExperienceUiSchema` v1) natively in GPUI without WebView2.
#[derive(Clone, IntoElement)]
pub struct DeclarativeExperienceRenderer {
    pub plugin_id: String,
    pub document: Option<ExperienceUiDocument>,
    pub raw_error: Option<String>,
    pub actions: ExperienceUiActions,
}

impl DeclarativeExperienceRenderer {
    pub fn from_document(
        plugin_id: impl Into<String>,
        document: ExperienceUiDocument,
        actions: ExperienceUiActions,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            document: Some(document),
            raw_error: None,
            actions,
        }
    }

    pub fn from_json(
        plugin_id: impl Into<String>,
        json: &Value,
        actions: ExperienceUiActions,
    ) -> Self {
        match ExperienceUiDocument::from_json(json) {
            Ok(doc) => Self::from_document(plugin_id, doc, actions),
            Err(err) => Self {
                plugin_id: plugin_id.into(),
                document: None,
                raw_error: Some(err),
                actions,
            },
        }
    }
}

impl RenderOnce for DeclarativeExperienceRenderer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = HubPalette::resolve(cx);
        let locale = ActiveLocaleState::current(cx);
        if let Some(err) = self.raw_error {
            return hub_banner(
                if locale.is_en() {
                    format!("Unable to render extension declarative UI: {err}")
                } else {
                    format!("无法渲染扩展声明式界面：{err}")
                },
                true,
                &pal,
            );
        }
        let Some(doc) = self.document else {
            return hub_empty_state(
                ThemeIconSlot::NavigationPlugin,
                l(locale, "扩展尚未提供界面树", "Extension Has Not Provided a UI Tree"),
                l(
                    locale,
                    "请在插件激活状态 emit ExperienceUiSchema v1 JSON",
                    "Emit ExperienceUiSchema v1 JSON while the plugin is active",
                ),
                None,
                &pal,
            );
        };
        if let Err(err) = doc.validate() {
            return hub_banner(
                if locale.is_en() {
                    format!("UI tree validation failed: {err}")
                } else {
                    format!("界面树校验失败：{err}")
                },
                true,
                &pal,
            );
        }
        let mut node_counter = 0usize;
        let rendered = render_experience_node(
            &doc.root,
            &doc.state,
            &self.plugin_id,
            &mut node_counter,
            &self.actions,
            window,
            cx,
            &pal,
        );

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w_full()
            .when_some(doc.title, |this, title| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(pal.fg)
                                .child(title),
                        )
                        .child(hub_badge(
                            "Native GPUI Schema v1",
                            HubBadgeTone::Accent,
                            &pal,
                        )),
                )
            })
            .child(rendered)
            .into_any_element()
    }
}

fn render_experience_node(
    widget: &ExperienceUiWidget,
    state: &BTreeMap<String, Value>,
    ns: &str,
    counter: &mut usize,
    actions: &ExperienceUiActions,
    window: &mut Window,
    cx: &mut App,
    pal: &HubPalette,
) -> AnyElement {
    let idx = *counter;
    *counter += 1;

    match widget {
        ExperienceUiWidget::Column {
            gap,
            padding,
            align,
            justify,
            children,
            ..
        } => {
            let mut box_div = div()
                .flex()
                .flex_col()
                .gap(px(f32::from(gap.unwrap_or(8))))
                .when_some(*padding, |d, p| d.p(px(f32::from(p))));
            box_div = apply_axis_alignment(box_div, align, justify);
            box_div
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Row {
            gap,
            padding,
            align,
            justify,
            wrap,
            children,
            ..
        } => {
            let mut box_div = div()
                .flex()
                .gap(px(f32::from(gap.unwrap_or(8))))
                .when(*wrap, |d| d.flex_wrap())
                .when_some(*padding, |d, p| d.p(px(f32::from(p))));
            box_div = apply_axis_alignment(box_div, align, justify);
            box_div
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Grid {
            columns,
            gap,
            padding,
            children,
            ..
        } => {
            div()
                .grid()
                .grid_cols((*columns).clamp(1, 8))
                .gap(px(f32::from(gap.unwrap_or(10))))
                .when_some(*padding, |d, p| d.p(px(f32::from(p))))
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Stack {
            padding, children, ..
        } => {
            div()
                .relative()
                .when_some(*padding, |d, p| d.p(px(f32::from(p))))
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::Card {
            title,
            subtitle,
            padding,
            tone,
            children,
            ..
        } => {
            let border = match map_experience_tone(tone) {
                HubBadgeTone::Accent => pal.primary_line,
                HubBadgeTone::Danger => pal.danger.opacity(0.35),
                HubBadgeTone::Success => pal.success.opacity(0.35),
                _ => pal.card_border,
            };
            hub_card(pal)
                .p(px(f32::from(padding.unwrap_or(14))))
                .border_color(border)
                .when_some(title.clone(), |d, t| {
                    d.child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(pal.fg)
                            .child(t),
                    )
                })
                .when_some(subtitle.clone(), |d, s| {
                    d.child(div().text_size(px(12.0)).text_color(pal.fg_muted).child(s))
                })
                .children(children.iter().map(|c| {
                    render_experience_node(c, state, ns, counter, actions, window, cx, pal)
                }))
                .into_any_element()
        }
        ExperienceUiWidget::ScrollView {
            max_height, child, ..
        } => {
            let handle_ent = window.use_keyed_state(
                ElementId::Name(SharedString::from(format!("exp-sv-{ns}-{idx}"))),
                cx,
                |_, _| ScrollHandle::new(),
            );
            let h = handle_ent.read(cx).clone();
            let inner = render_experience_node(child, state, ns, counter, actions, window, cx, pal);
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "exp-sv-box-{ns}-{idx}"
                ))))
                .w_full()
                .when_some(*max_height, |d, mh| d.max_h(px(f32::from(mh))))
                .overflow_y_scroll()
                .track_scroll(&h)
                .child(inner)
                .into_any_element()
        }
        ExperienceUiWidget::VirtualList {
            bind_items,
            max_items,
            empty_text,
            item_template,
            ..
        } => {
            let locale = ActiveLocaleState::current(cx);
            let items = resolve_virtual_list_items(state, bind_items, *max_items);
            if items.is_empty() {
                return div()
                    .text_size(px(12.0))
                    .text_color(pal.fg_muted)
                    .child(
                        empty_text
                            .clone()
                            .unwrap_or_else(|| l(locale, "暂无项目", "No items").to_string()),
                    )
                    .into_any_element();
            }
            let mut col = div().flex().flex_col().gap(px(6.0));
            for item_val in items {
                let mut row_state = state.clone();
                row_state.insert("$item".to_string(), item_val.clone());
                col = col.child(render_experience_node(
                    item_template,
                    &row_state,
                    ns,
                    counter,
                    actions,
                    window,
                    cx,
                    pal,
                ));
            }
            col.into_any_element()
        }
        ExperienceUiWidget::Text {
            value,
            bind_key,
            size: font_px,
            bold,
            tone,
            truncate,
            ..
        } => {
            let text = resolve_bound_text(value, bind_key.as_deref(), state);
            let color = match tone.as_ref().unwrap_or(&ExperienceWidgetTone::Default) {
                ExperienceWidgetTone::Muted => pal.fg_muted,
                ExperienceWidgetTone::Accent => pal.primary,
                ExperienceWidgetTone::Success => pal.success,
                ExperienceWidgetTone::Warning => pal.warning,
                ExperienceWidgetTone::Danger => pal.danger,
                ExperienceWidgetTone::Default => pal.fg,
            };
            div()
                .text_size(px(f32::from(font_px.unwrap_or(13))))
                .font_weight(if *bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(color)
                .when(*truncate, |d| d.text_ellipsis())
                .child(text)
                .into_any_element()
        }
        ExperienceUiWidget::Icon {
            name,
            size: sz,
            tone,
            ..
        } => {
            let (_, color, _) = pal.tone_color(map_experience_tone(tone));
            ThemeIcon::new(map_experience_icon(name))
                .size(px(f32::from(sz.unwrap_or(16))))
                .color(if tone.is_some() { color } else { pal.fg })
                .into_any_element()
        }
        ExperienceUiWidget::Badge { label, tone, .. } => {
            hub_badge(label.clone(), map_experience_tone(tone), pal)
        }
        ExperienceUiWidget::CoverImage {
            src,
            bind_key,
            width,
            height,
            radius,
            ..
        } => {
            let url = bind_key
                .as_deref()
                .and_then(|k| lookup_state_path(state, k))
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .or_else(|| src.clone());
            let side = f32::from(width.or(*height).unwrap_or(48));
            CoverImg::new(url, px(side), px(f32::from(radius.unwrap_or(8)))).into_any_element()
        }
        ExperienceUiWidget::Button {
            label,
            action_id,
            icon,
            tone,
            disabled,
            payload,
            ..
        } => {
            let variant = match tone.as_ref().unwrap_or(&ExperienceWidgetTone::Default) {
                ExperienceWidgetTone::Accent => BohrButtonVariant::Primary,
                ExperienceWidgetTone::Danger => BohrButtonVariant::Danger,
                _ => BohrButtonVariant::Secondary,
            };
            let aid = action_id.clone();
            let pl = payload.clone();
            let bus = actions.clone();
            let mut btn = BohrButton::new(format!("exp-btn-{ns}-{idx}"), label.clone())
                .size(BohrButtonSize::Sm)
                .variant(variant)
                .disabled(*disabled)
                .on_click(move |_, _, _| {
                    bus.emit(&ExperienceUiEvent::Action {
                        action_id: aid.clone(),
                        payload: pl.clone(),
                    });
                });
            if let Some(ic) = icon {
                btn = btn.icon(map_experience_icon(ic));
            }
            btn.into_any_element()
        }
        ExperienceUiWidget::Toggle {
            label,
            bind_key,
            action_id,
            checked,
            disabled,
            ..
        } => {
            let val = lookup_state_path(state, bind_key)
                .and_then(Value::as_bool)
                .unwrap_or(*checked);
            let bk = bind_key.clone();
            let aid = action_id.clone();
            let bus = actions.clone();
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(pal.fg)
                        .child(label.clone()),
                )
                .child(
                    BohrSwitch::new(format!("exp-sw-{ns}-{idx}"), val)
                        .disabled(*disabled)
                        .on_toggle(move |next, _, _| {
                            bus.emit(&ExperienceUiEvent::StateChange {
                                bind_key: bk.clone(),
                                value: Value::Bool(next),
                                action_id: aid.clone(),
                            });
                        }),
                )
                .into_any_element()
        }
        ExperienceUiWidget::Slider {
            label,
            bind_key,
            action_id,
            min,
            max,
            step,
            value,
            disabled,
            ..
        } => {
            let cur = lookup_state_path(state, bind_key)
                .and_then(Value::as_f64)
                .unwrap_or(*value);
            let bk = bind_key.clone();
            let aid = action_id.clone();
            let bus = actions.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl)
                            .child(format!("{cur:.1}")),
                    )
                })
                .child(
                    BohrSlider::new(format!("exp-sl-{ns}-{idx}"), cur, *min, *max)
                        .step(step.unwrap_or(1.0))
                        .disabled(*disabled)
                        .on_change(move |v, _, _, _| {
                            bus.emit(&ExperienceUiEvent::StateChange {
                                bind_key: bk.clone(),
                                value: Value::from(v),
                                action_id: aid.clone(),
                            });
                        }),
                )
                .into_any_element()
        }
        ExperienceUiWidget::TextInput {
            label,
            placeholder,
            bind_key,
            submit_action_id,
            secret,
            disabled,
            ..
        } => {
            let raw_val = lookup_state_path(state, bind_key)
                .map(json_scalar_string)
                .unwrap_or_default();
            let focus = make_focus_handle(&format!("exp-ti-{ns}-{idx}"), window, cx);
            let bk_c = bind_key.clone();
            let bk_s = bind_key.clone();
            let aid_s = submit_action_id.clone();
            let bus_c = actions.clone();
            let bus_s = actions.clone();
            let field_el: AnyElement = if *secret {
                let submit_cb: Option<Arc<dyn Fn(&str, &mut Window, &mut App)>> =
                    Some(Arc::new(move |next: &str, _, _| {
                        bus_s.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_s.clone(),
                            value: Value::String(next.to_string()),
                            action_id: aid_s.clone(),
                        });
                    }));
                render_secret_input(
                    format!("exp-in-{ns}-{idx}"),
                    raw_val,
                    placeholder.clone().unwrap_or_default(),
                    *disabled,
                    focus,
                    pal,
                    window,
                    move |next, win, _| {
                        bus_c.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_c.clone(),
                            value: Value::String(next),
                            action_id: None,
                        });
                        win.refresh();
                    },
                    submit_cb,
                )
            } else {
                BohrInput::new(format!("exp-in-{ns}-{idx}"), raw_val)
                    .placeholder(placeholder.clone().unwrap_or_default())
                    .disabled(*disabled)
                    .track_focus(focus)
                    .on_change(move |next, win, _| {
                        bus_c.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_c.clone(),
                            value: Value::String(next),
                            action_id: None,
                        });
                        win.refresh();
                    })
                    .on_submit(move |next, _, _| {
                        bus_s.emit(&ExperienceUiEvent::StateChange {
                            bind_key: bk_s.clone(),
                            value: Value::String(next.to_string()),
                            action_id: aid_s.clone(),
                        });
                    })
                    .into_any_element()
            };
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl),
                    )
                })
                .child(field_el)
                .into_any_element()
        }
        ExperienceUiWidget::Select {
            label,
            bind_key,
            action_id,
            options,
            disabled,
            ..
        } => {
            let active_val = lookup_state_path(state, bind_key)
                .map(json_scalar_string)
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl),
                    )
                })
                .child(div().flex().flex_wrap().gap(px(6.0)).children(
                    options.iter().enumerate().map(|(oi, opt)| {
                        let active = opt.value == active_val;
                        let bk = bind_key.clone();
                        let val = opt.value.clone();
                        let aid = action_id.clone();
                        let bus = actions.clone();
                        BohrButton::new(format!("exp-opt-{ns}-{idx}-{oi}"), opt.label.clone())
                            .size(BohrButtonSize::Sm)
                            .variant(if active {
                                BohrButtonVariant::Primary
                            } else {
                                BohrButtonVariant::Secondary
                            })
                            .disabled(*disabled)
                            .on_click(move |_, _, _| {
                                bus.emit(&ExperienceUiEvent::StateChange {
                                    bind_key: bk.clone(),
                                    value: Value::String(val.clone()),
                                    action_id: aid.clone(),
                                });
                            })
                    }),
                ))
                .into_any_element()
        }
        ExperienceUiWidget::Tabs {
            bind_key,
            action_id,
            tabs,
            ..
        } => {
            let active_tab_id = lookup_state_path(state, bind_key)
                .map(json_scalar_string)
                .filter(|s| !s.is_empty())
                .or_else(|| tabs.first().map(|t| t.id.clone()))
                .unwrap_or_default();
            let active_pane = tabs
                .iter()
                .find(|t| t.id == active_tab_id)
                .or_else(|| tabs.first());
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(tabs.iter().enumerate().map(|(ti, pane)| {
                            let active = pane.id == active_tab_id;
                            let bk = bind_key.clone();
                            let tid = pane.id.clone();
                            let aid = action_id.clone();
                            let bus = actions.clone();
                            BohrButton::new(format!("exp-tab-{ns}-{idx}-{ti}"), pane.label.clone())
                                .size(BohrButtonSize::Sm)
                                .variant(if active {
                                    BohrButtonVariant::Primary
                                } else {
                                    BohrButtonVariant::Ghost
                                })
                                .on_click(move |_, _, _| {
                                    bus.emit(&ExperienceUiEvent::StateChange {
                                        bind_key: bk.clone(),
                                        value: Value::String(tid.clone()),
                                        action_id: aid.clone(),
                                    });
                                })
                        })),
                )
                .when_some(active_pane, |this, pane| {
                    this.child(render_experience_node(
                        &pane.content,
                        state,
                        ns,
                        counter,
                        actions,
                        window,
                        cx,
                        pal,
                    ))
                })
                .into_any_element()
        }
        ExperienceUiWidget::Progress {
            value,
            max,
            bind_key,
            label,
            ..
        } => {
            let cur = bind_key
                .as_deref()
                .and_then(|k| lookup_state_path(state, k))
                .and_then(Value::as_f64)
                .unwrap_or(*value);
            let denom = max.unwrap_or(100.0).max(1e-6);
            let pct = ((cur / denom) * 100.0).clamp(0.0, 100.0);
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when_some(label.clone(), |d, lbl| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.fg_muted)
                            .child(lbl),
                    )
                })
                .child(ProgressScrubBar::new(format!("exp-pr-{ns}-{idx}"), pct).disabled(true))
                .into_any_element()
        }
        ExperienceUiWidget::Spacer { size: sz, flex } => {
            let mut s = div();
            if *flex {
                s = s.flex_1();
            } else {
                s = s.size(px(f32::from(sz.unwrap_or(10))));
            }
            s.into_any_element()
        }
        ExperienceUiWidget::Divider { vertical } => {
            if *vertical {
                div()
                    .w(px(1.0))
                    .h_full()
                    .bg(pal.card_border)
                    .into_any_element()
            } else {
                div()
                    .h(px(1.0))
                    .w_full()
                    .bg(pal.card_border)
                    .into_any_element()
            }
        }
        ExperienceUiWidget::ShaderSlot {
            effect_id,
            width,
            height,
            ..
        } => {
            let w = f32::from(width.unwrap_or(280));
            let h = f32::from(height.unwrap_or(140));
            if effect_id.contains("fluid") {
                div()
                    .w(px(w))
                    .h(px(h))
                    .rounded(pal.radius_md)
                    .overflow_hidden()
                    .child(FluidBackdropView::new().corner_radius(pal.radius_md))
                    .into_any_element()
            } else {
                LiquidGlassBox::new()
                    .id(format!("exp-shader-{ns}-{idx}"))
                    .corner_radius(pal.radius_md)
                    .w(px(w))
                    .h(px(h))
                    .into_any_element()
            }
        }
    }
}
