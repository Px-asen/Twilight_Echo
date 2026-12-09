use super::*;
use gpui::{RenderOnce, Role};
use twilight_pages::local_pages::artist_style as css;
use twilight_theme::native_style::Element as Node;

pub(super) fn credit(value: &Value, id: &str, _: &BohrPalette) -> Div {
    div().child(Credit { value: value.clone(), id: id.to_owned() })
}
#[derive(gpui::IntoElement)]
struct Credit { value: Value, id: String }
impl RenderOnce for Credit {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let provider = label(val(&self.value, "provider")).to_owned();
        let mut content = row().flex_wrap();
        for (index, (title, url)) in [(provider.clone(), val(&self.value, "url").to_owned()),
            (val(&self.value, "license").to_owned(), val(&self.value, "licenseUrl").to_owned())].into_iter().enumerate() {
            if index == 1 {
                let attribution = val(&self.value, "attribution");
                if !attribution.is_empty() && attribution != provider {
                    content = content.child(css::node(div().child(format!(" · {attribution}")),
                        Node::new("span", &[]).attribute(css::ATTRIBUTION, "")));
                }
                if !title.is_empty() { content = content.child(" · "); }
            }
            if title.is_empty() { continue; }
            if let Ok(safe) = twilight_core::twilight_network::adapters::validate_http_url(&url, true) {
                let node = Node::new("a", &[]).attribute(css::ATTRIBUTION, "").attribute("href", safe.as_str());
                content = content.child(css::button(div().id(SharedString::from(format!("artist-credit-{}-{index}", self.id)))
                    .role(Role::Link).aria_label(title.clone()).cursor_pointer().child(title)
                    .on_click(move |_, _, cx| cx.open_url(safe.as_str())), node));
            } else {
                content = content.child(css::node(div().child(title), Node::new("span", &[]).attribute(css::ATTRIBUTION, "")));
            }
        }
        let revision = self.value["revision"].as_str().map(str::to_owned)
            .or_else(|| self.value["revision"].as_i64().map(|v| v.to_string())).unwrap_or_default();
        if !revision.is_empty() && revision != "0" { content = content.child(format!(" · 版本 {revision}")); }
        css::node(content, Node::new("span", &["metadata-source"]).attribute(css::ATTRIBUTION, ""))
    }
}
