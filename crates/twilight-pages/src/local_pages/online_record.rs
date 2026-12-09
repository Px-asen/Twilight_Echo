//! Theme-coloured record grooves and rotated sleeve. Cache the decorative image across transport ticks.
use gpui::{prelude::*, *};
use std::cell::RefCell;
thread_local! {static LAST:RefCell<Option<(String,SharedString)>>=const{RefCell::new(None)};}
fn css(c: Hsla) -> String {
    let c = c.to_rgb();
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.r * 255.).round() as u8,
        (c.g * 255.).round() as u8,
        (c.b * 255.).round() as u8
    )
}
const HEADPHONES:&str="M186 412Q219 406 241.0 380.5Q263 355 263 321V155Q263 109 226.0 81.5Q189 54 145 66L67 89Q37 97 18.5 121.5Q0 146 0 177V289Q0 315 13.5 337.0Q27 359 51 371L106 399Q107 408 108.0 419.5Q109 431 111 445Q116 476 126.0 516.5Q136 557 154 600Q173 642 202.5 684.0Q232 726 276 760Q320 793 378.5 813.0Q437 833 512 833Q587 833 645.5 813.0Q704 793 748 760Q792 726 821.5 684.0Q851 642 870 600Q888 557 898.0 516.5Q908 476 913 445Q915 431 916.0 419.5Q917 408 918 399L973 371Q997 359 1010.5 337.0Q1024 315 1024 289V177Q1024 146 1005.5 121.5Q987 97 957 89L879 66Q835 54 798.0 81.5Q761 109 761 155V321Q761 355 783.0 380.5Q805 406 838 412Q837 417 836.5 422.5Q836 428 835 434Q831 462 822.0 497.0Q813 532 798 568Q782 604 758.0 637.5Q734 671 701 697Q667 722 621.0 738.5Q575 755 512 755Q449 755 403.0 738.5Q357 722 323 697Q290 671 266.0 637.5Q242 604 226 568Q211 532 202.0 497.0Q193 462 189 434Q188 428 187.5 422.5Q187 417 186 412ZM870 334H853Q848 334 844.0 330.5Q840 327 840 321V155Q840 148 845.5 144.0Q851 140 857 142L936 165Q940 166 942.5 169.5Q945 173 945 177V289Q945 293 943.0 296.0Q941 299 938 301ZM154 334 86 301Q83 299 81.0 296.0Q79 293 79 289V177Q79 173 81.5 169.5Q84 166 88 165L167 142Q173 140 178.5 144.0Q184 148 184 155V321Q184 327 180.0 330.5Q176 334 171 334H154Z";

pub fn stage(
    width: f32,
    art: Option<String>,
    has_track: bool,
    card: Hsla,
    sleeve_paper: Option<Hsla>,
    ink: Hsla,
    accent: Hsla,
    muted: Hsla,
) -> AnyElement {
    let w = width.round() as i32;
    let x = w as f32 * 0.20 + 120.;
    let left = w as f32 * 0.01;
    let sw = if has_track { 220. } else { 202. };
    let paper = css(card);
    let jacket=sleeve_paper.map(css);
    let jacket_tint=sleeve_paper.map(|color|css(color.blend(accent.opacity(0.28))));
    let rim = css(ink.blend(card.opacity(0.14)));
    let fg = css(ink);
    let blue = css(accent);
    let key = format!(
        "{w}:{has_track}:{}:{paper}:{jacket:?}:{jacket_tint:?}:{rim}:{fg}:{blue}",
        art.is_some()
    );
    let image=LAST.with(|last|{
    if let Some((old,img))=&*last.borrow() && old==&key{return img.clone()}
    let circles=(1..30).map(|i|format!("<circle cx='{x}' cy='158' r='{}' fill='none' stroke='{rim}' stroke-width='1.25'/>",i*4)).collect::<String>();
    // appearance.css makes the sleeve transparent when --te-card-bg-solid is
    // unbound. The jacket must not obscure the grooves or the record's centre.
    let empty_fill=if jacket.is_some(){"url(#jacket)"}else{"none"};
    let jacket_start=if has_track{&blue}else{jacket_tint.as_deref().unwrap_or(&blue)};
    let stop_alpha=if has_track{0.45}else{1.};
    let jacket_end=if has_track{&paper}else{jacket.as_deref().unwrap_or(&paper)};
    let sleeve=if art.is_some(){String::new()}else{
      // PrimeIcons U+EA39 from the bundled OFL font (1024 units per em).
      let printed=if has_track{String::new()}else{format!("<g transform='translate(26 111.625) scale(.037109375 -.037109375)' fill='{fg}'><path d='{HEADPHONES}'/></g><g fill='{fg}' font-family='sans-serif' font-size='20' font-weight='750' letter-spacing='-.8'><text x='26' y='213'>TWILIGHT</text><text x='26' y='239'>ECHO</text></g>")};
      let fill=if has_track{"url(#jacket)"}else{empty_fill};
      format!("<g transform='translate({left} 0) rotate(-8 {} 160)'><rect x='0.5' y='50.5' width='{}' height='219' rx='7' fill='{fill}' fill-opacity='{}' stroke='{fg}' stroke-opacity='0.1'/>{printed}</g>",if has_track{108.}else{sw/2.},sw-1.,if has_track{0.06}else{1.})
    };
    let svg=format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='310'><defs><linearGradient id='jacket' x1='0.2' y1='0' x2='0.8' y2='1'><stop stop-color='{jacket_start}' stop-opacity='{stop_alpha}'/><stop offset='1' stop-color='{jacket_end}'/></linearGradient></defs><circle cx='{x}' cy='158' r='120' fill='{fg}'/>{circles}<circle cx='{x}' cy='158' r='33' fill='{blue}'/><circle cx='{x}' cy='158' r='33' fill='{paper}' opacity='0.3'/><circle cx='{x}' cy='158' r='13' fill='{blue}'/>{sleeve}</svg>");
    let data=SharedString::from(svg);*last.borrow_mut()=Some((key,data.clone()));data
 });
    let mut stage = div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(310.))
        .overflow_hidden()
        .child(twilight_ui::workshop_decoration::GeneratedSvg("dashboard-record",image));
    if let Some(a) = art {
        stage = stage.child(
            div()
                .absolute()
                .left(px(left))
                .top(px(50.))
                .child(twilight_ui::CoverImg::new(Some(a), px(220.), px(7.))),
        )
    }
    stage
        .child(
            div()
                .absolute()
                .left(px(width * 0.12))
                .bottom(px(23.))
                .text_size(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child("T W I L I G H T  E C H O  /  P R E S S  P L A Y"),
        )
        .into_any_element()
}
