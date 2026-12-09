//! Measured pinned 0.2.9 portrait callout geometry, anchored above navigation.
pub(super) fn portrait_callout(height: f32) -> (f32, f32) {
    let bottom = 143.;
    let content = (height / 3.)
        .max(210.)
        .min((height - bottom - 150.).max(0.));
    (height - bottom - content, content)
}
pub(super) struct Callout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub content_width: f32,
    pub eyebrow: f32,
    pub eyebrow_height: f32,
    pub rule_font: f32,
    pub rule_line: f32,
    pub rule_top: f32,
    pub rule_bottom: f32,
    pub title_margin: f32,
    pub title_after: f32,
    pub artist_size: f32,
    pub artist_line: f32,
    pub artist_after: f32,
    pub meta_size: f32,
    pub meta_line: f32,
    pub open_margin: f32,
    pub open_top: f32,
    pub open_bottom: f32,
    pub base: f32,
    pub minimum: f32,
}
impl Callout {
    pub fn new(w: f32, h: f32, portrait: bool) -> Self {
        let small = w <= 700.;
        let compact = w <= 1100.;
        let large = w >= 1700.;
        let short = h <= 650. && !small;
        let edge = super::chrome::page_edge(w, portrait);
        let (portrait_top, portrait_height) = portrait_callout(h);
        let left = if portrait { edge - 12. } else { w * 0.68633333 };
        let width = if portrait {
            w - edge * 2. + 24.
        } else {
            w - edge - left
        };
        let top = if portrait {
            portrait_top
        } else if h <= 600. && small || short {
            125.
        } else if large {
            h * 0.32
        } else if compact {
            (h * 0.28).clamp(132., 240.)
        } else {
            (h * 0.3).clamp(155., 330.)
        };
        let bottom = if small {
            143.
        } else if compact {
            143.29688
        } else if large {
            182.29688
        } else {
            154.29688
        };
        let eyebrow = if small {
            7.
        } else if large {
            11.
        } else {
            9.
        };
        Self {
            left,
            top,
            width,
            height: if portrait {
                portrait_height
            } else {
                h - top - bottom
            },
            content_width: if portrait { width - 24. } else { width },
            eyebrow,
            eyebrow_height: eyebrow * 1.7,
            rule_font: if small {
                8.
            } else if large {
                12.
            } else {
                10.
            },
            rule_line: if small {
                12.
            } else if large {
                16.
            } else {
                13.
            },
            rule_top: if small {
                8.
            } else if short {
                7.
            } else {
                15.
            },
            rule_bottom: if small {
                8.
            } else if short {
                7.
            } else {
                12.
            },
            title_margin: if small {
                11.
            } else if short {
                10.
            } else {
                17.
            },
            title_after: if small { 9. } else { 13. },
            artist_size: if small {
                12.
            } else if compact {
                13.
            } else if large {
                19.
            } else {
                15.
            },
            artist_line: if small {
                19.2
            } else if compact {
                20.8
            } else if large {
                30.4
            } else {
                24.
            },
            artist_after: if small || short { 10. } else { 21. },
            meta_size: if small {
                9.
            } else if large {
                12.
            } else {
                10.
            },
            meta_line: if small {
                12.
            } else if large {
                16.
            } else {
                13.
            },
            open_margin: if small {
                13.
            } else if short {
                12.
            } else {
                22.
            },
            open_top: if short { 8. } else { 10. },
            open_bottom: if small {
                7.
            } else if short {
                8.
            } else {
                14.
            },
            base: if small {
                25.
            } else if compact {
                28.
            } else {
                (w * 0.027).clamp(26., 44.)
            },
            minimum: if small { 18. } else { 20. },
        }
    }
    pub fn title_height(&self, artist_height: f32, portrait: bool) -> f32 {
        (self.height
            - if portrait { 20. } else { 0. }
            - self.eyebrow_height
            - self.rule_top
            - self.rule_bottom
            - self.rule_line
            - 1.
            - self.title_margin
            - self.title_after
            - artist_height
            - self.artist_after
            - self.meta_line
            - self.open_margin
            - self.open_top
            - self.open_bottom
            - 25.)
            .max(28.)
    }
}
#[cfg(test)]
mod tests {
    use super::portrait_callout;
    #[test]
    fn portrait_callout_stays_above_navigation_with_header_clearance() {
        let (top, height) = portrait_callout(844.);
        assert!((top - 419.66666).abs() < 0.01);
        assert!((height - 281.33334).abs() < 0.01);
        let (top, height) = portrait_callout(390.);
        assert_eq!(top, 150.);
        assert_eq!(height, 97.);
    }
}
