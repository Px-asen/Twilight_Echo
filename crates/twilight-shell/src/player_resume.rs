//! The source puts the offer below standard controls, but beside compact controls.
use super::*;

#[derive(IntoElement)]
pub(super) struct PlayerResume {
    pub locale: twilight_core::AppLocale,
    pub track: String,
    pub accent: Hsla,
    pub controls: AnyElement,
    pub compact: bool,
    pub glass: bool,
}

impl RenderOnce for PlayerResume {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let Some(bridge) = cx.try_global::<HifiToolsBridge>() else {
            return self.controls;
        };
        let Some(offer) = bridge.bookmarks.resume_offer.as_ref().filter(|o| {
            o.track_id == self.track
                && Some(o.occurrence_id.as_str()) == bridge.bookmarks.occurrence_id.as_deref()
        }) else {
            return self.controls;
        };
        let Some(send) = bridge.on_action.clone() else {
            return self.controls;
        };
        let accent = self.accent;
        let button = |id: &'static str, label: &'static str, action: HifiToolsAction| {
            let (click, key) = (send.clone(), send.clone());
            let keyboard = action.clone();
            let primary = matches!(action, HifiToolsAction::AcceptResumeOffer);
            let color = match (self.glass, primary) {
                (true, true) => gpui::white(),
                (true, false) => gpui::white().opacity(0.7),
                (false, true) => accent,
                (false, false) => rgb(0x888888).into(),
            };
            div()
                .flex()
                .on_children_prepainted(move |bounds, _, cx| {
                    twilight_ui::audit::record(id.into(), bounds, cx)
                })
                .child(
                    div()
                        .id(id)
                        .role(gpui::Role::Button)
                        .focusable()
                        .tab_stop(true)
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(color)
                        .font_weight(if primary {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .hover(move |s| s.bg(accent.opacity(0.12)))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .focus_visible(move |s| s.border_color(accent))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            click(action.clone(), cx);
                        })
                        .on_key_down(move |ev, w, cx| {
                            if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                w.prevent_default();
                                cx.stop_propagation();
                                key(keyboard.clone(), cx);
                            }
                        })
                        .child(label),
                )
        };
        let banner = div()
            .id("pb-resume-offer")
            .role(gpui::Role::Status)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .mb(px(2.))
            .max_w(px(360.))
            .px(px(10.))
            .py(px(2.))
            .rounded_full()
            .bg(if self.glass {
                gpui::white().opacity(0.12)
            } else {
                accent.opacity(0.12)
            })
            .text_color(if self.glass {
                gpui::white().opacity(0.9)
            } else {
                rgb(0x555555).into()
            })
            .text_size(px(11.))
            .line_height(px(13.2))
            .child(match self.locale {
                twilight_core::AppLocale::EnUs => {
                    format!("Resume from {}", format_mm_ss(offer.position_seconds))
                }
                twilight_core::AppLocale::ZhCn => {
                    format!("从 {} 继续", format_mm_ss(offer.position_seconds))
                }
            })
            .child(button(
                "pb-resume-accept",
                match self.locale {
                    twilight_core::AppLocale::EnUs => "Resume",
                    twilight_core::AppLocale::ZhCn => "继续",
                },
                HifiToolsAction::AcceptResumeOffer,
            ))
            .child(button(
                "pb-resume-dismiss",
                match self.locale {
                    twilight_core::AppLocale::EnUs => "Dismiss",
                    twilight_core::AppLocale::ZhCn => "忽略",
                },
                HifiToolsAction::DismissResumeOffer,
            ))
            .into_any_element();
        div()
            .flex()
            .items_center()
            .when(self.compact, |v| v.flex_row().gap(px(10.)))
            .when(!self.compact, |v| v.flex_col())
            .child(self.controls)
            .child(banner)
            .into_any_element()
    }
}
