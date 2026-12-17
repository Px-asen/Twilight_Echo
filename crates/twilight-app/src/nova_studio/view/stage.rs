//! 播放页与歌词: the now-playing backdrop, the cover on stage and how the lyrics are set.

use super::*;
use crate::nova_studio::{scope_pair, set_lyric_align, set_lyric_leading, set_lyric_size, set_lyric_weight, set_translation_size};
use twilight_core::NowPlayingBackground;
use twilight_pages::playing_music::{LyricsAlign, LyricsAppearanceSettings};
use twilight_theme::{AppBackgroundKind, AppBackgroundPage};

type Ly = LyricsAppearanceSettings;

const LINES: [&str; 5] = ["风吹过旧街口的灯", "你说夜还很长", "我们把歌唱到天亮", "回声落在窗台上", "像一封没寄出的信"];

impl NovaStudio {
    pub(super) fn stage_section(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let st = self.stage.clone();
        let l = &st.lyrics;
        let d = Ly::default();
        let ly = |f: fn(&mut Ly, f32)| -> Rc<dyn Fn(&mut Snap, f32)> { Rc::new(move |x: &mut Snap, v: f32| f(&mut x.stage.lyrics, v)) };
        let flag = |f: fn(&mut Ly, bool)| -> Rc<dyn Fn(&mut Snap, bool)> { Rc::new(move |x: &mut Snap, v: bool| f(&mut x.stage.lyrics, v)) };
        let px_fmt = |v: f32| format!("{v:.0}px");
        let pct_fmt = |v: f32| format!("{v:.0}%");

        // The stage behind the lyrics.
        let (player_bg, follows) = scope_pair(&self.bg, Some(AppBackgroundPage::Player));
        let taken_over = (player_bg.kind == AppBackgroundKind::Image && !player_bg.image.is_empty()) || (!follows && player_bg.kind == AppBackgroundKind::Color);
        let backdrop = self.segmented(
            "np-bg",
            p,
            st.backdrop,
            &[(NowPlayingBackground::Fluid, "流光"), (NowPlayingBackground::Blur, "模糊封面"), (NowPlayingBackground::Solid, "纯色")],
            Rc::new(|s: &mut NovaStudio, v: NowPlayingBackground, cx: &mut Context<NovaStudio>| s.edit_all(true, |x| x.stage.backdrop = v, cx)),
            cx,
        );
        let mut stage_rows = vec![row(p, "背景样式", "流光会随封面颜色缓缓流动；模糊封面更安静；纯色最省电。", backdrop).into_any_element()];
        if st.backdrop == NowPlayingBackground::Fluid {
            stage_rows.push(
                row(
                    p,
                    "流光速度",
                    "颜色流动的快慢。",
                    self.knob(
                        "np-speed",
                        p,
                        st.fluid.speed as f32,
                        (0.25, 2.5),
                        1.,
                        0.05,
                        |v| format!("{v:.2}×"),
                        false,
                        Rc::new(|x: &mut Snap, v: f32| x.stage.fluid.speed = v as f64),
                        compact,
                        window,
                        cx,
                    ),
                )
                .into_any_element(),
            );
            stage_rows.push(
                row(
                    p,
                    "随音乐律动",
                    "低音重的时候流光会跟着鼓点涌动。",
                    self.toggle("np-react", p, st.fluid.audio_reactive, Rc::new(|x: &mut Snap, v: bool| x.stage.fluid.audio_reactive = v), cx),
                )
                .into_any_element(),
            );
        }
        if taken_over {
            let go = pill("np-go-bg", p, true).child(prime_icon("image", px(12.), p.ink)).child("去看看").on_click(cx.listener(|s, _: &ClickEvent, _, cx| {
                s.section = Section::Backdrop;
                s.bg_scope = Some(AppBackgroundPage::Player);
                cx.notify()
            }));
            stage_rows.push(row(p, "背景已被接管", "「背景与壁纸」里给播放页设了图片或颜色，它会替代上面的样式。", go).into_any_element());
        }

        // Lyrics.
        let weight = self.segmented(
            "ly-weight",
            p,
            l.styles.normal.font_weight,
            &[(400u16, "常规"), (500, "中等"), (600, "半粗"), (700, "粗"), (800, "特粗")],
            Rc::new(|s: &mut NovaStudio, v: u16, cx: &mut Context<NovaStudio>| s.edit_all(true, |x| set_lyric_weight(&mut x.stage.lyrics, v), cx)),
            cx,
        );
        let align = self.segmented(
            "ly-align",
            p,
            l.align,
            &[(LyricsAlign::Left, "靠左"), (LyricsAlign::Center, "居中"), (LyricsAlign::Right, "靠右")],
            Rc::new(|s: &mut NovaStudio, v: LyricsAlign, cx: &mut Context<NovaStudio>| s.edit_all(true, |x| set_lyric_align(&mut x.stage.lyrics, v), cx)),
            cx,
        );
        let text_rows = vec![
            row(
                p,
                "歌词字号",
                "每一行歌词的大小。",
                self.knob("ly-size", p, l.styles.normal.font_size as f32, (16., 48.), d.styles.normal.font_size as f32, 1., px_fmt, false, ly(|l, v| set_lyric_size(l, v as f64)), compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "翻译字号",
                "翻译和音译跟在原文下面的大小。",
                self.knob(
                    "ly-trans",
                    p,
                    l.styles.translation.font_size as f32,
                    (12., 36.),
                    d.styles.translation.font_size as f32,
                    1.,
                    px_fmt,
                    false,
                    ly(|l, v| set_translation_size(l, v as f64)),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(p, "字重", "歌词笔画的粗细。", weight).into_any_element(),
            row(
                p,
                "行高",
                "相邻两行歌词之间的距离。",
                self.knob(
                    "ly-leading",
                    p,
                    l.styles.normal.line_height as f32,
                    (1.1, 2.8),
                    d.styles.normal.line_height as f32,
                    0.05,
                    |v| format!("{v:.2}"),
                    false,
                    ly(|l, v| set_lyric_leading(l, v as f64)),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(p, "对齐", "歌词靠哪一边排。", align).into_any_element(),
        ];
        let place_rows = vec![
            row(
                p,
                "非当前行透明度",
                "没在唱的那些行有多淡。",
                self.knob("ly-dim", p, l.inactive_opacity as f32, (10., 100.), d.inactive_opacity as f32, 1., pct_fmt, false, ly(|l, v| l.inactive_opacity = v as f64), compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "当前行位置",
                "正在唱的那一行停在屏幕的哪个高度。",
                self.knob(
                    "ly-anchor",
                    p,
                    l.anchor_position as f32,
                    (0.15, 0.85),
                    d.anchor_position as f32,
                    0.01,
                    |v| format!("{:.0}%", v * 100.),
                    false,
                    ly(|l, v| l.anchor_position = v as f64),
                    compact,
                    window,
                    cx,
                ),
            )
            .into_any_element(),
            row(
                p,
                "歌词栏宽度",
                "一行歌词最多铺多宽，太长会自动折行。",
                self.knob("ly-width", p, l.lyrics_max_width as f32, (420., 1200.), d.lyrics_max_width as f32, 10., px_fmt, false, ly(|l, v| l.lyrics_max_width = v as f64), compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "封面大小",
                "播放页左侧封面的大小。",
                self.knob("ly-cover", p, l.cover_size as f32, (60., 110.), d.cover_size as f32, 1., pct_fmt, false, ly(|l, v| l.cover_size = v as f64), compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "封面圆角",
                "0 是直角，往右越来越圆。",
                self.knob("ly-radius", p, l.cover_radius as f32, (0., 64.), d.cover_radius as f32, 1., px_fmt, false, ly(|l, v| l.cover_radius = v as f64), compact, window, cx),
            )
            .into_any_element(),
        ];
        let motion_rows = vec![
            row(
                p,
                "缩放效果",
                "当前行放大、其他行缩小的幅度。",
                self.knob("ly-scale", p, l.scale_intensity as f32, (0., 100.), d.scale_intensity as f32, 1., pct_fmt, false, ly(|l, v| l.scale_intensity = v as f64), compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "景深模糊",
                "离当前行越远越模糊，0% 时全部清晰。",
                self.knob("ly-blur", p, l.blur_intensity as f32, (0., 100.), d.blur_intensity as f32, 1., pct_fmt, false, ly(|l, v| l.blur_intensity = v as f64), compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "滚动节奏",
                "换行时各行依次跟上的快慢，越大越干脆。",
                self.knob("ly-cascade", p, l.cascade_speed as f32, (0., 100.), d.cascade_speed as f32, 1., |v| format!("{v:.0}"), false, ly(|l, v| l.cascade_speed = v as f64), compact, window, cx),
            )
            .into_any_element(),
            row(p, "逐字高亮", "有逐字歌词时，唱到哪个字亮到哪个字。", self.toggle("ly-karaoke", p, l.karaoke_enabled, flag(|l, v| l.karaoke_enabled = v), cx)).into_any_element(),
            row(p, "隐藏已唱过的行", "唱完的歌词淡出，画面更干净。", self.toggle("ly-hide", p, l.hide_passed_lines, flag(|l, v| l.hide_passed_lines = v), cx)).into_any_element(),
        ];

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.stage_proof(p, compact))
            .child(group_label(p, "播放页背景"))
            .child(stack(p, stage_rows))
            .child(group_label(p, "歌词文字"))
            .child(stack(p, text_rows))
            .child(group_label(p, "位置与封面"))
            .child(stack(p, place_rows))
            .child(group_label(p, "动效"))
            .child(stack(p, motion_rows))
            .into_any_element()
    }

    /// A small now-playing screen set with the current lyric settings.
    fn stage_proof(&self, p: &Pal, compact: bool) -> AnyElement {
        let st = &self.stage;
        let l = &st.lyrics;
        let h = if compact { 250. } else { 300. };
        let k = if compact { 0.5 } else { 0.6 };
        let night = hex(0x0d0d12);
        let ground: gpui::Background = match st.backdrop {
            NowPlayingBackground::Fluid => linear_gradient(
                135.,
                linear_color_stop(mix(p.accent, night, 0.35), 0.),
                linear_color_stop(mix(mix(p.accent, hex(0x6a3cff), 0.5), night, 0.72), 1.),
            ),
            NowPlayingBackground::Blur => mix(p.accent, night, 0.68).into(),
            NowPlayingBackground::Solid => mix(p.page, night, 0.86).into(),
        };

        let size = l.styles.normal.font_size as f32 * k;
        let lh = l.styles.normal.line_height as f32;
        let shrink = 1. - 0.08 * (l.scale_intensity as f32 / 100.);
        let dim = 0.5 * (l.inactive_opacity as f32 / 100.);
        let weight = FontWeight(l.styles.normal.font_weight as f32);
        let trans = l.styles.translation.font_size as f32 * k;
        let width = l.lyrics_max_width as f32 * k;
        let line_box = size * lh;
        let cover = if compact { 0. } else { 190. * (l.cover_size as f32 / 100.) };
        // Lines above the current one, so the current one lands on the anchor.
        let top = h * l.anchor_position as f32 - line_box * 2.5;

        let text = |s: &'static str, sz: f32, alpha: f32| {
            div()
                .font_family(nova::hei())
                .text_size(px(sz))
                .line_height(px(sz * lh))
                .font_weight(weight)
                .text_color(white().opacity(alpha))
                .max_w(px(width))
                .child(s)
        };
        let mut lines = div().absolute().left_0().right_0().top(px(top)).flex().flex_col();
        lines = match l.align {
            LyricsAlign::Left => lines.items_start(),
            LyricsAlign::Center => lines.items_center(),
            LyricsAlign::Right => lines.items_end(),
        };
        for (i, s) in LINES.into_iter().enumerate() {
            if i == 2 {
                let sung = if l.karaoke_enabled { "我们把歌" } else { s };
                let rest = if l.karaoke_enabled { "唱到天亮" } else { "" };
                lines = lines.child(
                    div()
                        .flex()
                        .font_family(nova::hei())
                        .text_size(px(size))
                        .line_height(px(line_box))
                        .font_weight(weight)
                        .child(div().text_color(white()).child(sung))
                        .when(!rest.is_empty(), |d| d.child(div().text_color(white().opacity(0.45)).child(rest))),
                );
                lines = lines.child(
                    div()
                        .font_family(nova::hei())
                        .text_size(px(trans))
                        .line_height(px(trans * 1.4))
                        .text_color(white().opacity(0.72))
                        .mb(px(size * 0.4))
                        .child("We sang until the morning light"),
                );
            } else {
                let alpha = if i < 2 && l.hide_passed_lines { 0. } else { dim };
                lines = lines.child(text(s, size * shrink, alpha).h(px(line_box)).flex().items_center());
            }
        }
        let lyric_area = div().relative().flex_1().h_full().overflow_hidden().child(lines);

        let mut screen = div()
            .relative()
            .w_full()
            .h(px(h))
            .rounded(nova::rad(22.))
            .overflow_hidden()
            .bg(ground)
            .flex()
            .items_center()
            .gap(px(28.))
            .px(px(28.));
        if !compact {
            screen = screen.child(
                div()
                    .flex_shrink_0()
                    .size(px(cover))
                    .rounded(px(l.cover_radius as f32 * k))
                    .bg(linear_gradient(160., linear_color_stop(mix(p.accent, white(), 0.25), 0.), linear_color_stop(mix(p.accent, night, 0.45), 1.)))
                    .shadow(vec![BoxShadow {
                        color: hex(0x000000).opacity(0.35),
                        offset: point(px(0.), px(8.)),
                        blur_radius: px(24.),
                        spread_radius: px(0.),
                        inset: false,
                    }]),
            );
        }
        screen
            .child(lyric_area)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(h * l.anchor_position as f32))
                    .h(px(1.))
                    .bg(white().opacity(0.08)),
            )
            .into_any_element()
    }
}
