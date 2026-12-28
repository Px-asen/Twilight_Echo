//! RGB-only selection. Editors retain ownership of their draft, including alpha.
use gpui::{App, Task, Window};
use twilight_win32::Win32Locale;

type Selection = Result<Option<String>, String>;

pub fn pick(owner: &Window, seed: String, cx: &mut App) -> Task<Selection> {
    pick_for_locale(owner, seed, twilight_win32::locale::active_locale(), cx)
}

#[cfg(windows)]
pub fn pick_for_locale(owner: &Window, seed: String, locale: Win32Locale, cx: &mut App) -> Task<Selection> {
    let raw = crate::common::extract_win32_hwnd(owner).map(|hwnd| hwnd.0 as isize);
    cx.background_executor().spawn(async move {
        let raw = raw.ok_or_else(|| locale.l("找不到颜色选择器的所属窗口。", "Color picker owner not found.").to_owned())?;
        crate::common::choose_rgb_color_for_locale(raw, &seed, locale)
    })
}

#[cfg(unix)]
pub fn pick_for_locale(owner: &Window, seed: String, locale: Win32Locale, cx: &mut App) -> Task<Selection> {
    use gpui::{AppContext, Bounds, TitlebarOptions, WindowBounds, WindowKind, WindowOptions, px, size};
    let (tx, rx) = futures_channel::oneshot::channel();
    let options = WindowOptions {
        kind: WindowKind::Dialog,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered_at(owner.bounds().center(), size(px(376.), px(316.))))),
        titlebar: Some(TitlebarOptions { title: Some(locale.l("选择颜色", "Choose color").into()), ..Default::default() }),
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("twilight-echo".into()),
        ..Default::default()
    };
    let opened = cx.open_window_sync(options, |w, cx| {
        cx.new(|cx| dialog::Picker::new(&seed, locale, tx, w, cx))
    });
    cx.spawn(async move |_| {
        opened.map_err(|e| e.to_string())?;
        Ok(rx.await.ok())
    })
}

#[cfg(unix)]
mod dialog {
    use super::Win32Locale;
    use futures_channel::oneshot::Sender;
    use gpui::{prelude::*, Context, FocusHandle, KeyDownEvent, Rgba, Role, Window, black, div, px, rgb};
    use twilight_ui::{ActiveThemeState, BohrInput, BohrSlider};

    fn channels(seed: &str) -> [u8; 3] {
        let rgba = Rgba::from(twilight_ui::parse_css_color(seed).unwrap_or_else(black));
        [rgba.r, rgba.g, rgba.b].map(|v| (v * 255.).round() as u8)
    }

    fn hex([r, g, b]: [u8; 3]) -> String {
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    fn parse(value: &str) -> Option<[u8; 3]> {
        let digits = value.strip_prefix('#').unwrap_or(value);
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
        Some([r, g, b])
    }

    pub(super) struct Picker {
        locale: Win32Locale,
        original: [u8; 3],
        rgb: [u8; 3],
        text: String,
        result: Option<Sender<String>>,
        focus: FocusHandle,
    }

    impl Picker {
        pub(super) fn new(seed: &str, locale: Win32Locale, tx: Sender<String>, w: &mut Window, cx: &mut Context<Self>) -> Self {
            let rgb = channels(seed);
            let focus = cx.focus_handle();
            w.focus(&focus, cx);
            Self { locale, original: rgb, rgb, text: hex(rgb), result: Some(tx), focus }
        }

        fn accept(&mut self, w: &mut Window) {
            if let Some(value) = parse(&self.text) {
                if let Some(tx) = self.result.take() { let _ = tx.send(hex(value)); }
                w.remove_window();
            }
        }
    }

    impl Render for Picker {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = ActiveThemeState::try_global(cx).map(|t| t.palette.clone()).unwrap_or_else(|| ActiveThemeState::default().palette);
            let mut view = div().size_full().flex().flex_col().p(px(20.)).gap(px(13.))
                .track_focus(&self.focus).bg(p.app_bg).text_color(p.fg).text_size(px(14.))
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                    match e.keystroke.key.as_str() {
                        "escape" => w.remove_window(),
                        "enter" => this.accept(w),
                        _ => return,
                    }
                    cx.stop_propagation();
                }));
            let swatch = |[r, g, b]: [u8; 3]| div().flex_1().h_full().bg(twilight_ui::hsla_from_rgb_u8(r, g, b, 1.));
            view = view.child(div().w_full().h(px(60.)).rounded(px(8.)).overflow_hidden().flex()
                .border_1().border_color(p.card_border).child(swatch(self.original)).child(swatch(self.rgb)));
            for (i, (label, accent)) in [("R", 0xe04f52), ("G", 0x26a369), ("B", 0x4385f6)].into_iter().enumerate() {
                let weak = cx.entity().downgrade();
                let value = self.rgb[i];
                view = view.child(div().flex().w_full().items_center().h(px(28.)).gap(px(10.))
                    .child(div().w(px(18.)).child(label))
                    .child(div().flex_1().child(BohrSlider::new(label, value.into(), 0., 255.)
                        .colors(rgb(accent).into(), p.neutral_300, p.switch_thumb_bg)
                        .on_change(move |v, _, _, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                s.rgb[i] = v.round() as u8;
                                s.text = hex(s.rgb);
                                cx.notify();
                            });
                        })))
                    .child(div().w(px(32.)).text_right().child(value.to_string())));
            }
            let weak = cx.entity().downgrade();
            let valid = parse(&self.text).is_some();
            let button = |id: &'static str, label: &'static str| div().id(id).role(Role::Button)
                .flex().items_center().justify_center().h(px(34.)).px(px(14.)).rounded(px(7.)).cursor_pointer().child(label);
            view.child(div().flex_1()).child(div().flex().items_center().gap(px(8.))
                .child(div().w(px(112.)).rounded(px(7.)).border_1().border_color(if valid {p.card_border} else {p.danger})
                    .child(BohrInput::new("rgb-hex", self.text.clone()).max_length(7).h(px(32.)).w_full()
                        .on_change(move |v, _, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                if let Some(rgb) = parse(&v) { s.rgb = rgb; }
                                s.text = v;
                                cx.notify();
                            });
                        })))
                .child(div().flex_1())
                .child(button("cancel", self.locale.l("取消", "Cancel")).bg(p.subtle_bg).hover(|s| s.bg(p.hover_bg))
                    .on_click(|_, w, _| w.remove_window()))
                .child(button("apply", self.locale.l("确定", "Apply")).bg(p.primary).text_color(p.on_accent)
                    .when(!valid, |b| b.opacity(0.45).cursor_not_allowed())
                    .when(valid, |b| b.hover(|s| s.bg(p.primary_hover)).on_click(cx.listener(|s, _, w, _| s.accept(w))))))
        }
    }

    #[cfg(test)]
    #[test]
    fn input_preserves_rgb_and_rejects_partial_edits() {
        assert_eq!(hex(channels("rgba(17, 34, 255, 0.5)")), "#1122ff");
        assert_eq!(parse("#1122FF"), Some([17, 34, 255]));
        assert_eq!(parse("1122ff"), Some([17, 34, 255]));
        assert_eq!(parse("#1122"), None);
        assert_eq!(parse("11ffzz"), None);
    }
}
