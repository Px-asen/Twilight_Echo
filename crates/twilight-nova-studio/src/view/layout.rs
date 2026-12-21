//! 排版: how wide the page column runs and how much air sits around and between things.

use super::*;
use twilight_theme::{NOVA_FULL_WIDTH, NOVA_STOCK_WIDTH};

/// Quick picks for the column width.
const WIDTHS: [(i32, &str); 4] = [(1200, "窄"), (1440, "标准"), (1800, "宽"), (2400, "满宽")];

impl NovaStudio {
    pub(super) fn layout(&mut self, p: &Pal, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let l = self.look.clone();
        let d = NovaLook::default();
        let pct = |v: f32| format!("{:.0}%", v * 100.);

        let width_fmt = |v: f32| if v >= NOVA_FULL_WIDTH - 0.5 { "满宽".to_string() } else { format!("{v:.0}") };
        let width = self.knob(
            "content-width",
            p,
            l.content_width,
            r::CONTENT_WIDTH,
            NOVA_STOCK_WIDTH,
            20.,
            width_fmt,
            false,
            Rc::new(|x: &mut Snap, v: f32| x.look.content_width = v),
            compact,
            window,
            cx,
        );
        let presets = self.segmented(
            "content-width-pick",
            p,
            l.content_width.round() as i32,
            &WIDTHS,
            Rc::new(|s: &mut NovaStudio, v: i32, cx: &mut Context<NovaStudio>| s.edit(true, |l| l.content_width = v as f32, cx)),
            cx,
        );
        let column = vec![
            row(p, "内容宽度", "大屏上页面内容最多铺多宽，超出的部分留白居中。", width).into_any_element(),
            row(p, "快速选择", "满宽时内容跟着窗口一起变宽。", presets).into_any_element(),
            row(
                p,
                "页边距",
                "页面内容和窗口左右边缘之间的距离。",
                self.slider("margin", p, l.margin, r::MARGIN, d.margin, pct, false, |l, v| l.margin = v, compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "侧边栏宽度",
                "左侧导航栏的宽窄。",
                self.slider("sidebar-width", p, l.sidebar_width, r::SIDEBAR_WIDTH, d.sidebar_width, pct, false, |l, v| l.sidebar_width = v, compact, window, cx),
            )
            .into_any_element(),
        ];
        let rhythm = vec![
            row(
                p,
                "区块间距",
                "标题、卡片行和列表这些大块之间空多少。",
                self.slider("spacing", p, l.spacing, r::SPACING, d.spacing, pct, false, |l, v| l.spacing = v, compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "列表行高",
                "歌曲列表每一行的高度，调小一屏能放下更多歌。",
                self.slider("row-height", p, l.row_height, r::ROW_HEIGHT, d.row_height, pct, false, |l, v| l.row_height = v, compact, window, cx),
            )
            .into_any_element(),
            row(
                p,
                "封面尺寸",
                "专辑、歌单和歌手卡片的封面大小。",
                self.slider("cover-scale", p, l.cover_scale, r::COVER_SCALE, d.cover_scale, pct, false, |l, v| l.cover_scale = v, compact, window, cx),
            )
            .into_any_element(),
        ];
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.page_diagram(p, compact))
            .child(group_label(p, "版心"))
            .child(stack(p, column))
            .child(group_label(p, "节奏"))
            .child(stack(p, rhythm))
            .into_any_element()
    }

    /// A 1920px-wide window drawn to scale: sidebar, the centred column, its margins, a row of
    /// covers and a few list rows, all following the knobs above.
    fn page_diagram(&self, p: &Pal, compact: bool) -> AnyElement {
        let l = &self.look;
        let w = if compact { 360. } else { 540. };
        let k = w / 1920.;
        let side = 232. * l.sidebar_width * k;
        let main = w - side;
        let full = l.content_width >= NOVA_FULL_WIDTH - 0.5;
        let col = if full { main } else { (l.content_width * k).min(main) };
        let pad = (44. * l.margin * k).max(3.);
        let gap = (34. * l.spacing * k).max(4.);
        let tile = 168. * l.cover_scale * k;
        let tile_gap = (20. * l.spacing * k).max(3.);
        let rowh = 56. * l.row_height * k;
        let inner = (col - pad * 2.).max(0.);
        let tiles = (((inner + tile_gap) / (tile + tile_gap)).floor() as usize).clamp(1, 10);
        let line = |w: f32, o: f32| div().h(px(4.)).w(px(w)).rounded(nova::rad(2.)).bg(p.ink.opacity(o));

        let mut list = div().w_full().flex().flex_col();
        for i in 0..5 {
            list = list.child(
                div()
                    .h(px(rowh))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .when(i > 0, |d| d.border_t_1().border_color(p.hair))
                    .child(div().size(px((rowh * 0.62).max(4.))).rounded(nova::rad(2.)).bg(mix(p.field, p.ink, 0.12)))
                    .child(line((inner * 0.32).min(90.), 0.22))
                    .child(div().flex_1())
                    .child(line(12., 0.14)),
            );
        }
        let column = div()
            .h_full()
            .w(px(col))
            .px(px(pad))
            .pt(px(gap))
            .flex()
            .flex_col()
            .gap(px(gap))
            .bg(nova::paper(p.page))
            .when(!full, |d| d.border_l_1().border_r_1().border_color(p.hair))
            .child(div().h(px(nova::title(10.))).w(px((inner * 0.36).min(120.))).rounded(nova::rad(3.)).bg(p.ink.opacity(0.75)))
            .child(
                div()
                    .flex()
                    .gap(px(tile_gap))
                    .overflow_hidden()
                    .children((0..tiles).map(|i| div().flex_shrink_0().size(px(tile)).rounded(nova::rad(6.)).bg(mix(p.accent, p.page, 0.12 + (i % 4) as f32 * 0.2)))),
            )
            .child(list);
        let sidebar = div()
            .h_full()
            .w(px(side))
            .flex_shrink_0()
            .pt(px(14.))
            .px(px((side * 0.12).max(4.)))
            .flex()
            .flex_col()
            .gap(px(7.))
            .border_r_1()
            .border_color(p.hair)
            .child(div().h(px(14.)).w_full().rounded(nova::rad(7.)).bg(p.ink.opacity(0.85)))
            .children((0..6).map(|i| div().h(px(4.)).w(gpui::relative(if i % 2 == 0 { 0.78 } else { 0.6 })).rounded(nova::rad(2.)).bg(p.ink.opacity(0.28))));
        let window_mock = div()
            .w(px(w))
            .h(px(if compact { 210. } else { 280. }))
            .flex_shrink_0()
            .flex()
            .overflow_hidden()
            .rounded(nova::rad(14.))
            .border_1()
            .border_color(p.hair)
            .bg(mix(p.page, p.ink, 0.05))
            .child(sidebar)
            .child(div().flex_1().h_full().flex().justify_center().child(column));
        let label = format!(
            "{} · 页边距 {:.0}% · 间距 {:.0}% · 行高 {:.0}% · 封面 {:.0}%",
            if full { "满宽".to_string() } else { format!("{:.0}px", l.content_width) },
            l.margin * 100.,
            l.spacing * 100.,
            l.row_height * 100.,
            l.cover_scale * 100.
        );
        card(p)
            .p(px(16.))
            .gap(px(10.))
            .items_center()
            .overflow_hidden()
            .child(window_mock)
            .child(num(11.5).text_color(p.mute).child(label))
            .into_any_element()
    }
}
