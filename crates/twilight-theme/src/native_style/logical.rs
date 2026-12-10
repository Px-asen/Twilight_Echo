//! Map flow-relative longhands before comparing them with physical declarations.
use indexmap::IndexMap;

#[derive(Clone, Copy)]
pub(super) struct Flow {
    block: [&'static str; 2],
    inline: [&'static str; 2],
    vertical: bool,
}

impl Flow {
    pub(super) fn from_properties(values: &IndexMap<String, String>) -> Self {
        let mode = values.get("writing-mode").map(String::as_str).unwrap_or("horizontal-tb");
        let vertical = mode != "horizontal-tb";
        let block = match mode {
            "vertical-rl" | "sideways-rl" => ["right", "left"],
            "vertical-lr" | "sideways-lr" => ["left", "right"],
            _ => ["top", "bottom"],
        };
        let mut inline = match mode {
            "sideways-lr" => ["bottom", "top"],
            "vertical-rl" | "vertical-lr" | "sideways-rl" => ["top", "bottom"],
            _ => ["left", "right"],
        };
        let upright = matches!(mode, "vertical-rl" | "vertical-lr")
            && values.get("text-orientation").is_some_and(|v| v == "upright");
        if !upright && values.get("direction").is_some_and(|v| v == "rtl") {
            inline.swap(0, 1);
        }
        Self { block, inline, vertical }
    }

    pub(super) fn physical(self, name: &str) -> Option<String> {
        if !supported(name) { return None; }
        for (prefix, axis) in [("", "inline-size"), ("min-", "inline-size"), ("max-", "inline-size"),
            ("", "block-size"), ("min-", "block-size"), ("max-", "block-size")] {
            if name == format!("{prefix}{axis}") {
                let width = (axis == "inline-size") != self.vertical;
                return Some(format!("{prefix}{}", if width { "width" } else { "height" }));
            }
        }
        for (axis, sides) in [("block", self.block), ("inline", self.inline)] {
            for (edge, side) in [("start", sides[0]), ("end", sides[1])] {
                for family in ["padding", "margin", "inset"] {
                    if name == format!("{family}-{axis}-{edge}") {
                        return Some(if family == "inset" { side.into() } else { format!("{family}-{side}") });
                    }
                }
                for part in ["width", "style", "color"] {
                    if name == format!("border-{axis}-{edge}-{part}") {
                        return Some(format!("border-{side}-{part}"));
                    }
                }
            }
        }
        for (block, bside) in [("start", self.block[0]), ("end", self.block[1])] {
            for (inline, iside) in [("start", self.inline[0]), ("end", self.inline[1])] {
                if name == format!("border-{block}-{inline}-radius") {
                    let (top_bottom, left_right) = if self.vertical { (iside, bside) } else { (bside, iside) };
                    return Some(format!("border-{top_bottom}-{left_right}-radius"));
                }
            }
        }
        None
    }
}

pub(super) fn supported(name: &str) -> bool {
    if matches!(name, "inline-size" | "block-size" | "min-inline-size" | "min-block-size"
        | "max-inline-size" | "max-block-size" | "border-start-start-radius"
        | "border-start-end-radius" | "border-end-start-radius" | "border-end-end-radius") {
        return true;
    }
    for family in ["padding-", "margin-", "inset-"] {
        if name.strip_prefix(family).is_some_and(|edge| matches!(edge,
            "inline-start" | "inline-end" | "block-start" | "block-end")) { return true; }
    }
    let Some(border) = name.strip_prefix("border-") else { return false };
    ["-width", "-style", "-color"].iter().any(|part| border.strip_suffix(part).is_some_and(|edge|
        matches!(edge, "inline-start" | "inline-end" | "block-start" | "block-end")))
}
