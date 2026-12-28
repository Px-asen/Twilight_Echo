//! The Apple Music style playing page: cover and transport on the left, a window-high lyric
//! column on the right, and the cover's own colours drifting behind both. It shares the model
//! and actions of the classic page, which stays as it is; `PlayingStage::layout` picks one.
use super::*;
use std::time::{Duration, Instant};
use twilight_core::NowPlayingLayout;
use twilight_gpu_fx::cover_drift::{CoverDriftSurface, DriftCover, DriftMotion};

mod column;
mod icons;
mod panel;

/// Reads a cover for the backdrop; `None` asks for the artwork of a track without one.
pub type DriftLoader = Arc<dyn Fn(Option<&str>) -> Option<DriftCover> + Send + Sync>;

/// Pace of a page on which nothing but the backdrop and the progress bar moves.
const IDLE_FRAME: Duration = Duration::from_millis(33);

#[derive(Default)]
pub(super) struct ApplePage {
    column: column::Column,
    panel: panel::Panel,
    clock: singing_words::WordClock,
    last: Option<Instant>,
    position: Option<f64>,
    drift: Option<DriftMotion>,
    surface: Option<Arc<CoverDriftSurface>>,
    /// Cover whose colours the backdrop shows or is fading to.
    drift_art: Option<Option<String>>,
    drift_busy: bool,
    wake: Option<gpui::Task<()>>,
}

impl ApplePage {
    pub fn load_lyrics(&mut self, lines: &[LyricLineModel], timeline: &[LyricTimelineEntry]) {
        self.column.load(lines, timeline);
    }
    /// Something other than the clock changed how tall the lines are.
    pub fn remeasure(&mut self) {
        self.column.remeasure();
    }
    pub fn close_popover(&mut self) -> bool {
        self.panel.close()
    }
    /// The next frame starts from where the song is instead of travelling there.
    pub fn rest(&mut self) {
        (self.last, self.position) = (None, None);
        self.panel = Default::default();
    }
}

impl PlayingMusicView {
    /// Lyric styling is edited against the classic page, so the editor brings that one back.
    pub fn shows_apple_page(&self) -> bool {
        self.stage.layout == NowPlayingLayout::AppleMusic && !self.model.customizer_open
    }

    fn load_drift(&mut self, still: bool, cx: &mut Context<Self>) {
        let want = self.model.cover_url.clone();
        if self.apple.drift_busy || self.apple.drift_art.as_ref() == Some(&want) {
            return;
        }
        let Some(load) = self.stage.drift_loader.clone() else { return };
        self.apple.drift_busy = true;
        let fallback = self.stage.fallback_color;
        cx.spawn(async move |this, cx| {
            let url = want.clone();
            let cover = cx
                .background_executor()
                .spawn(async move { load(url.as_deref()).unwrap_or_else(|| DriftCover::solid(fallback)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.apple.drift_busy = false;
                if v.model.cover_url == want {
                    match &mut v.apple.drift {
                        Some(motion) => motion.set_cover(cover, still),
                        None => v.apple.drift = Some(DriftMotion::new(cover)),
                    }
                    v.apple.drift_art = Some(want);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_apple(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let viewport = window.viewport_size();
        let (w, h) = (viewport.width.as_f32(), viewport.height.as_f32());
        let still = !self.stage.full_motion || self.stage.motion_off || cx.reduce_motion();
        let playing = self.model.is_playing;
        self.load_drift(still, cx);

        let page = &mut self.apple;
        let dt = page.last.replace(now).map_or(0., |last| (now - last).as_secs_f64());
        let song = page.clock.at(self.model.position_sec, playing, self.stage.playback_rate, now);
        let jumped = page
            .position
            .replace(self.model.position_sec)
            .is_none_or(|old| (self.model.position_sec - old).abs() > dt + 0.35);
        // A long pause between frames means the page was hidden; nothing should replay it.
        let step = dt.min(0.1);
        let time = song + self.model.lyric_offset_seconds;

        let mut moving = page.panel.tick(&self.model, &self.stage.lyrics, !page.column.is_empty(), step, still, now);
        let layout = panel::Layout::resolve(w, h, page.panel.centred());
        moving |= page.column.tick(
            column::Tick { time, dt: step, playing, still, jumped, now },
            column::Metrics { width: layout.lyric_width, em: layout.em, anchor: layout.anchor, height: h },
        );
        moving |= playing && !still && page.panel.lyrics_shown() && page.column.is_singing(time);
        let mut drifting = false;
        if let Some(motion) = &mut page.drift {
            motion.advance(step, playing && !still);
            drifting = motion.is_moving();
            page.surface
                .get_or_insert_with(|| Arc::new(CoverDriftSurface::new(motion.clone())))
                .update(motion);
        }
        if moving {
            window.request_animation_frame();
        } else if (drifting || playing) && page.wake.is_none() {
            page.wake = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(IDLE_FRAME).await;
                let _ = this.update(cx, |v, cx| {
                    v.apple.wake = None;
                    cx.notify();
                });
            }));
        }

        let shown = self.apple.panel.lyrics_alpha();
        let lyrics = (shown > 0.).then(|| {
            div().absolute().inset_0().size_full().opacity(shown).child(self.apple_column(layout.lyric_left, time, still, cx))
        });
        let backdrop = self.apple.surface.clone().map(|surface| {
            div().absolute().inset_0().child(gpui::surface(surface as Arc<dyn gpui::CustomGpuSurface>).size_full())
        });
        div()
            .id("apple-playing-page")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x1c1c1e))
            .text_color(Hsla::white())
            .children(backdrop)
            .child(panel::drag_strip(&layout))
            .children(lyrics)
            .child(self.apple_panel(&layout, song, window, cx))
            .on_mouse_down(MouseButton::Right, cx.listener(|view, _, _, cx| {
                view.apple.panel.open(panel::Popover::More);
                cx.stop_propagation();
                cx.notify();
            }))
            .into_any_element()
    }
}
