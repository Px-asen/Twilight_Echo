//! AMLL Lyric Cascade Layout, Distance Blur Curve, Continuous Karaoke Sweep Mask,
//! 32-Keyframe Held-Word Per-Grapheme Emphasis, and DX11 Gaussian Blur / Karaoke Shaders.

use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, SmallLruCache, compiled_shaders,
    create_constant_buffer, create_pixel_shader, create_rgba_texture, create_vertex_shader,
    draw_quad_pass, unbind_ps_srvs, update_constant_buffer,
};
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use parking_lot::Mutex;
use std::collections::HashSet;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

// Lyric layout constants (1:1 parity with `lyricLineLayout.ts`)
pub const LYRIC_SCALE_ACTIVE: f64 = 104.0;
pub const LYRIC_SCALE_PRESENTED: f64 = 102.0;
pub const LYRIC_SCALE_INACTIVE: f64 = 100.0;
pub const LYRIC_SCALE_BACKGROUND: f64 = 75.0;
pub const LYRIC_SCALE_RANGE: f64 = LYRIC_SCALE_ACTIVE - LYRIC_SCALE_INACTIVE;
pub const LYRIC_PRESENTED_SCALE_RANGE: f64 = LYRIC_SCALE_PRESENTED - LYRIC_SCALE_INACTIVE;

pub const LYRIC_OPACITY_SINGING: f64 = 1.0;
pub const LYRIC_OPACITY_PRESENTED: f64 = 0.86;
pub const LYRIC_OPACITY_PAST: f64 = 0.68;
pub const LYRIC_OPACITY_FUTURE: f64 = 0.46;
pub const LYRIC_OPACITY_NON_DYNAMIC: f64 = LYRIC_OPACITY_FUTURE;
pub const LYRIC_OPACITY_HIDDEN: f64 = 0.000_01;

pub const LYRIC_BLUR_PER_INDEX: f64 = 0.35;
pub const LYRIC_BLUR_MAX: f64 = 4.0;
pub const LYRIC_NARROW_VIEWPORT_PX: f64 = 1024.0;
pub const LYRIC_NARROW_BLUR_SCALE: f64 = 0.8;

pub const LYRIC_CASCADE_BASE_DELAY: f64 = 0.08;
pub const LYRIC_CASCADE_DECAY: f64 = 1.05;
pub const LYRIC_CASCADE_MAX_DELAY: f64 = 0.4;
pub const LYRIC_ALIGN_POSITION: f64 = 0.5;
pub const LYRIC_INTERLUDE_DOTS_GAP_PX: f64 = 40.0;
pub const LYRIC_INTERLUDE_DOTS_OFFSET_PX: f64 = 10.0;

// Emphasis & karaoke constants (1:1 parity with `lyricEmphasis.ts`)
pub const EMPHASIS_FRAME_COUNT: usize = 32;
pub const EMPHASIS_MIN_DURATION_MS: f64 = 1200.0;
pub const EMPHASIS_MAX_LATIN_LENGTH: usize = 7;
pub const EMPHASIS_EASING_MID: f64 = 0.5;
pub const EMPHASIS_AMOUNT_CAP: f64 = 1.0;
pub const EMPHASIS_BLUR_CAP: f64 = 0.18;
pub const EMPHASIS_SCALE_GAIN: f64 = 0.025;
pub const EMPHASIS_LIFT_EM: f64 = 0.004;
pub const EMPHASIS_GLOW_ALPHA_CAP: f64 = 0.18;
pub const EMPHASIS_LAST_WORD_AMOUNT_GAIN: f64 = 1.6;
pub const EMPHASIS_LAST_WORD_BLUR_GAIN: f64 = 1.5;
pub const EMPHASIS_LAST_WORD_DURATION_GAIN: f64 = 1.2;
pub const FLOAT_RISE_EM: f64 = 0.012;
pub const FLOAT_SECONDARY_RISE_EM: f64 = 0.008;
pub const FLOAT_MIN_DURATION_MS: f64 = 1000.0;
pub const EMPHASIS_FLOAT_DURATION_GAIN: f64 = 1.4;
pub const EMPHASIS_FLOAT_LEAD_MS: f64 = 400.0;
pub const DEFAULT_WORD_FADE_WIDTH: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LyricAlignAnchor {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LyricDirection {
    #[default]
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LyricVoiceRole {
    #[default]
    Lead,
    Background,
    Harmony,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricLayoutLine {
    pub index: usize,
    pub height: f64,
    pub is_background: bool,
}

#[derive(Debug, Clone)]
pub struct LyricLayoutOptions<'a> {
    pub lines: &'a [LyricLayoutLine],
    pub scroll_to_index: usize,
    pub hot: Option<&'a HashSet<usize>>,
    pub buffered: &'a HashSet<usize>,
    pub viewport_height: f64,
    pub viewport_width: f64,
    pub align_position: f64,
    pub align_anchor: LyricAlignAnchor,
    pub scroll_offset: f64,
    pub bottom_reserved_px: f64,
    pub is_playing: bool,
    pub is_seeking: bool,
    pub enable_scale: bool,
    pub enable_blur: bool,
    pub hide_passed_lines: bool,
    pub is_non_dynamic: bool,
    pub focus_window: Option<&'a HashSet<usize>>,
    pub inactive_dim: f64,
    pub scale_intensity: f64,
    pub blur_intensity: f64,
    pub cascade_speed_factor: f64,
    pub interlude_after_index: Option<isize>,
    pub interlude_dots_height: f64,
}

impl<'a> LyricLayoutOptions<'a> {
    pub fn defaults(
        lines: &'a [LyricLayoutLine],
        buffered: &'a HashSet<usize>,
        viewport_height: f64,
    ) -> Self {
        Self {
            lines,
            scroll_to_index: 0,
            hot: None,
            buffered,
            viewport_height,
            viewport_width: f64::INFINITY,
            align_position: LYRIC_ALIGN_POSITION,
            align_anchor: LyricAlignAnchor::Center,
            scroll_offset: 0.0,
            bottom_reserved_px: 0.0,
            is_playing: true,
            is_seeking: false,
            enable_scale: true,
            enable_blur: true,
            hide_passed_lines: false,
            is_non_dynamic: false,
            focus_window: None,
            inactive_dim: 1.0,
            scale_intensity: 1.0,
            blur_intensity: 1.0,
            cascade_speed_factor: 1.0,
            interlude_after_index: None,
            interlude_dots_height: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricLineTarget {
    pub index: usize,
    pub top: f64,
    pub scale: f64,
    pub opacity: f64,
    pub blur: f64,
    pub delay: f64,
    pub presented: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LyricLayoutResult {
    pub lines: Vec<LyricLineTarget>,
    pub interlude_dots_top: Option<f64>,
    pub scroll_boundary: [f64; 2],
    pub content_bottom: f64,
}

/// Converts user slider `[0..100]` (`50` default) to cascade wave multiplier.
#[inline]
pub fn resolve_cascade_speed_factor(cascade_speed: f64) -> f64 {
    let val = if cascade_speed.is_finite() {
        cascade_speed.clamp(0.0, 100.0)
    } else {
        50.0
    };
    2.0_f64.powf((50.0 - val) / 50.0)
}

/// Exact per-line distance blur radius in CSS px (`0.0 ..= 4.0`).
#[inline]
pub fn blur_px_for_distance(distance: usize, viewport_width: f64, blur_intensity: f64) -> f64 {
    let narrow = if viewport_width <= LYRIC_NARROW_VIEWPORT_PX {
        LYRIC_NARROW_BLUR_SCALE
    } else {
        1.0
    };
    ((1.0 + distance as f64) * LYRIC_BLUR_PER_INDEX * narrow).clamp(0.0, LYRIC_BLUR_MAX)
        * blur_intensity.clamp(0.0, 1.0)
}

/// Exact AMLL per-line layout targets (position, scale %, opacity, depth blur px, cascade delay).
pub fn compute_lyric_layout(options: &LyricLayoutOptions<'_>) -> LyricLayoutResult {
    let visible_height = (options.viewport_height - options.bottom_reserved_px.max(0.0)).max(0.0);
    let hot = options.hot.unwrap_or(options.buffered);
    let dim = options.inactive_dim.clamp(0.0, 1.0);
    let scale_amount = options.scale_intensity.clamp(0.0, 1.0);
    let blur_amount = options.blur_intensity.clamp(0.0, 1.0);

    let is_focus_hidden = |line_index: usize| -> bool {
        options
            .focus_window
            .is_some_and(|w| options.is_playing && !w.contains(&line_index))
    };

    let mut anchor_pos = options
        .lines
        .iter()
        .position(|l| l.index == options.scroll_to_index);
    if anchor_pos.is_none() {
        anchor_pos = options
            .lines
            .iter()
            .position(|l| l.index >= options.scroll_to_index);
    }
    let anchor_pos = anchor_pos.unwrap_or_else(|| options.lines.len().saturating_sub(1));
    let scroll_to_index = options
        .lines
        .get(anchor_pos)
        .map_or(options.scroll_to_index, |l| l.index);

    let mut stacked_above = 0.0_f64;
    for line in options.lines.iter().take(anchor_pos) {
        if (line.is_background && options.is_playing) || is_focus_hidden(line.index) {
            continue;
        }
        stacked_above += line.height;
    }

    let mut cur_pos = -options.scroll_offset - stacked_above
        + visible_height * options.align_position.clamp(0.0, 1.0);
    if let Some(anchor_line) = options.lines.get(anchor_pos) {
        match options.align_anchor {
            LyricAlignAnchor::Center => cur_pos -= anchor_line.height * 0.5,
            LyricAlignAnchor::Bottom => cur_pos -= anchor_line.height,
            LyricAlignAnchor::Top => {}
        }
    }

    let scroll_boundary_min = -stacked_above;
    let latest_presented = options
        .buffered
        .iter()
        .copied()
        .max()
        .map_or(-1_isize, |v| v as isize);
    let singing_scale = if options.enable_scale {
        LYRIC_SCALE_INACTIVE + LYRIC_SCALE_RANGE * scale_amount
    } else {
        LYRIC_SCALE_INACTIVE
    };
    let presented_scale = if options.enable_scale {
        LYRIC_SCALE_INACTIVE + LYRIC_PRESENTED_SCALE_RANGE * scale_amount
    } else {
        LYRIC_SCALE_INACTIVE
    };

    let mut results = Vec::with_capacity(options.lines.len());
    let mut interlude_dots_top = None;
    let mut dots_placed = false;
    let mut delay = 0.0_f64;
    let mut base_delay = LYRIC_CASCADE_BASE_DELAY * options.cascade_speed_factor.max(0.0);

    for (position, line) in options.lines.iter().enumerate() {
        let line_index = line.index;
        let singing = hot.contains(&line_index);
        let presented = options.buffered.contains(&line_index);
        let focused = singing || presented;
        let focus_hidden = is_focus_hidden(line_index);

        if !dots_placed
            && let Some(after) = options.interlude_after_index
            && (line_index == scroll_to_index + 1 || (line_index == scroll_to_index && after < 0))
        {
            dots_placed = true;
            interlude_dots_top = Some(cur_pos + LYRIC_INTERLUDE_DOTS_OFFSET_PX);
            cur_pos += options.interlude_dots_height + LYRIC_INTERLUDE_DOTS_GAP_PX;
        }

        let opacity = if focus_hidden
            || (options.hide_passed_lines && options.is_playing && line_index < scroll_to_index)
        {
            LYRIC_OPACITY_HIDDEN
        } else if singing {
            LYRIC_OPACITY_SINGING
        } else if presented {
            LYRIC_OPACITY_PRESENTED
        } else if line_index < scroll_to_index {
            LYRIC_OPACITY_PAST * dim
        } else {
            (if options.is_non_dynamic {
                LYRIC_OPACITY_NON_DYNAMIC
            } else {
                LYRIC_OPACITY_FUTURE
            }) * dim
        };

        let blur = if options.enable_blur && !focused {
            let distance = if line_index < scroll_to_index {
                scroll_to_index.abs_diff(line_index) + 1
            } else {
                let bound = (scroll_to_index as isize).max(latest_presented) as usize;
                line_index.abs_diff(bound)
            };
            blur_px_for_distance(distance, options.viewport_width, blur_amount)
        } else {
            0.0
        };

        let mut scale = LYRIC_SCALE_INACTIVE;
        if options.is_playing {
            if singing {
                scale = singing_scale;
            } else if presented {
                scale = presented_scale;
            } else if line.is_background {
                scale = LYRIC_SCALE_BACKGROUND;
            }
        }

        results.push(LyricLineTarget {
            index: line_index,
            top: cur_pos,
            scale,
            opacity,
            blur,
            delay,
            presented,
        });

        if (!line.is_background || focused || !options.is_playing) && !focus_hidden {
            cur_pos += line.height;
        }

        if cur_pos >= 0.0 && !options.is_seeking && position >= anchor_pos {
            if !line.is_background && !focus_hidden {
                delay = (delay + base_delay).min(LYRIC_CASCADE_MAX_DELAY);
            }
            base_delay /= LYRIC_CASCADE_DECAY;
        }
    }

    LyricLayoutResult {
        lines: results,
        interlude_dots_top,
        scroll_boundary: [
            scroll_boundary_min,
            scroll_boundary_min.max(cur_pos + options.scroll_offset - visible_height * 0.5),
        ],
        content_bottom: cur_pos,
    }
}

/// Evaluates cubic-bezier timing curve (`p0=(0,0), p1=(x1,y1), p2=(x2,y2), p3=(1,1)`).
pub fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let curve = |a: f64, b: f64, t: f64| -> f64 {
        let inv = 1.0 - t;
        3.0 * inv * inv * t * a + 3.0 * inv * t * t * b + t * t * t
    };
    let slope = |a: f64, b: f64, t: f64| -> f64 {
        let inv = 1.0 - t;
        3.0 * inv * inv * a + 6.0 * inv * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };

    let mut t = x;
    for _ in 0..8 {
        let err = curve(x1, x2, t) - x;
        if err.abs() < 1e-6 {
            return curve(y1, y2, t);
        }
        let d = slope(x1, x2, t);
        if d.abs() < 1e-6 {
            break;
        }
        t -= err / d;
    }

    let mut low = 0.0;
    let mut high = 1.0;
    t = x;
    for _ in 0..24 {
        let val = curve(x1, x2, t);
        if (val - x).abs() < 1e-6 {
            break;
        }
        if val > x {
            high = t;
        } else {
            low = t;
        }
        t = (low + high) * 0.5;
    }
    curve(y1, y2, t)
}

/// Two-piece cubic-bezier rise/fall envelope for held-word character emphasis.
#[inline]
pub fn emphasis_easing(x: f64, mid: f64) -> f64 {
    let m = mid.clamp(1e-4, 1.0 - 1e-4);
    if x < m {
        cubic_bezier(0.2, 0.4, 0.58, 1.0, (x / m).clamp(0.0, 1.0))
    } else {
        1.0 - cubic_bezier(0.3, 0.0, 0.58, 1.0, ((x - m) / (1.0 - m)).clamp(0.0, 1.0))
    }
}

#[inline]
pub fn is_cjk(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch as u32,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3040..=0x30FF | 0xAC00..=0xD7AF
        )
    })
}

/// Determines whether a word is held long enough (`>= 1200ms`) for per-grapheme emphasis.
pub fn should_emphasize_word(text: &str, duration_sec: f64) -> bool {
    let duration_ms = duration_sec * 1000.0;
    if duration_ms < EMPHASIS_MIN_DURATION_MS {
        return false;
    }
    if is_cjk(text) {
        return true;
    }
    let count = text.trim().chars().count();
    count > 1 && count <= EMPHASIS_MAX_LATIN_LENGTH
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmphasisStrength {
    pub amount: f64,
    pub blur: f64,
    pub duration_ms: f64,
}

pub fn compute_emphasis_strength(duration_ms: f64, is_last_word: bool) -> EmphasisStrength {
    let mut duration = duration_ms.max(EMPHASIS_MIN_DURATION_MS);
    let shape = |v: f64| if v > 1.0 { v.sqrt() } else { v.powi(3) };
    let mut amount = shape(duration / 2000.0) * 0.6;
    let mut blur = shape(duration / 3000.0) * 0.5;
    if is_last_word {
        amount *= EMPHASIS_LAST_WORD_AMOUNT_GAIN;
        blur *= EMPHASIS_LAST_WORD_BLUR_GAIN;
        duration *= EMPHASIS_LAST_WORD_DURATION_GAIN;
    }
    EmphasisStrength {
        amount: amount.min(EMPHASIS_AMOUNT_CAP),
        blur: blur.min(EMPHASIS_BLUR_CAP),
        duration_ms: duration,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmphasisKeyframe {
    pub offset: f64,
    pub scale: f64,
    pub offset_x_em: f64,
    pub offset_y_em: f64,
    pub float_lift_em: f64,
    pub blur_em: f64,
    pub glow_alpha: f64,
}

/// Generates the exact 32-frame per-grapheme emphasis animation keyframes.
pub fn build_emphasis_keyframes(
    char_index: usize,
    char_count: usize,
    strength: EmphasisStrength,
    voice_role: LyricVoiceRole,
) -> Vec<EmphasisKeyframe> {
    if voice_role != LyricVoiceRole::Lead {
        return Vec::new();
    }
    let count = char_count.max(1) as f64;
    let mut frames = Vec::with_capacity(EMPHASIS_FRAME_COUNT);
    for frame in 0..EMPHASIS_FRAME_COUNT {
        let offset = (frame + 1) as f64 / EMPHASIS_FRAME_COUNT as f64;
        let env = emphasis_easing(offset, EMPHASIS_EASING_MID);
        let scale = 1.0 + env * EMPHASIS_SCALE_GAIN * strength.amount;
        let offset_x_em = -env * 0.012 * strength.amount * (count * 0.5 - char_index as f64);
        let offset_y_em = -env * EMPHASIS_LIFT_EM * strength.amount;
        let glow_alpha = (env * strength.blur).min(EMPHASIS_GLOW_ALPHA_CAP);
        let blur_em = (strength.blur * 0.3).min(0.3);
        let lift = (offset * std::f64::consts::PI).sin();
        frames.push(EmphasisKeyframe {
            offset,
            scale,
            offset_x_em,
            offset_y_em,
            float_lift_em: -lift * EMPHASIS_LIFT_EM,
            blur_em,
            glow_alpha,
        });
    }
    frames
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KaraokeWordTiming {
    pub time_sec: f64,
    pub end_time_sec: f64,
    pub width_px: f64,
    pub height_px: f64,
    pub padding_px: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KaraokeMaskKeyframe {
    pub offset: f64,
    pub mask_offset_px: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KaraokeMaskPlan {
    pub total_aspect: f64,
    pub fade_width_px: f64,
    pub full_width_px: f64,
    pub left_gradient_stop: f64,
    pub right_gradient_stop: f64,
    pub duration_ms: f64,
    pub direction: LyricDirection,
    pub keyframes: Vec<KaraokeMaskKeyframe>,
}

impl KaraokeMaskPlan {
    /// Evaluates the exact pixel X offset of the sweep mask at normalized timeline progress `t`.
    pub fn mask_offset_at_ms(&self, elapsed_ms: f64) -> f64 {
        if self.duration_ms <= 0.0 || self.keyframes.is_empty() {
            return 0.0;
        }
        let u = (elapsed_ms / self.duration_ms).clamp(0.0, 1.0);
        if u <= self.keyframes[0].offset {
            return self.keyframes[0].mask_offset_px;
        }
        for pair in self.keyframes.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if u <= b.offset {
                let span = (b.offset - a.offset).max(1e-9);
                let frac = (u - a.offset) / span;
                return a.mask_offset_px + (b.mask_offset_px - a.mask_offset_px) * frac;
            }
        }
        self.keyframes.last().map_or(0.0, |k| k.mask_offset_px)
    }
}

/// Computes `(bright_alpha, dark_alpha)` dimming as unfocused lines shrink away from 100%.
#[inline]
pub fn mask_alpha_for_scale(scale_percent: f64) -> (f64, f64) {
    let focus = ((scale_percent / 100.0 - 0.97) / 0.03).clamp(0.0, 1.0);
    (focus * 0.8 + 0.2, focus * 0.2 + 0.2)
}

/// Builds the line-coherent continuous linear-alpha karaoke mask timeline for `word_index`.
pub fn build_karaoke_mask_plan(
    words: &[KaraokeWordTiming],
    word_index: usize,
    line_start_sec: f64,
    line_end_sec: f64,
    direction: LyricDirection,
    fade_width_ratio: f64,
) -> Option<KaraokeMaskPlan> {
    let word = words.get(word_index)?;
    if word.width_px <= 0.0 {
        return None;
    }
    let last_word_end = words.iter().map(|w| w.end_time_sec).fold(0.0_f64, f64::max);
    let total_fade_duration = (last_word_end.max(line_end_sec) - line_start_sec) * 1000.0;
    if total_fade_duration <= 0.0 {
        return None;
    }

    let fade_width = word.height_px * fade_width_ratio;
    let full_width = word.width_px + word.padding_px * 2.0;
    let width_ratio = fade_width / full_width.max(1e-6);
    let total_aspect = 2.0 + width_ratio;
    let width_in_total = width_ratio / total_aspect;
    let left_pos = (1.0 - width_in_total) * 0.5;
    let right_pos = left_pos + width_in_total;

    let width_before_self: f64 = words
        .iter()
        .take(word_index)
        .map(|w| w.width_px)
        .sum::<f64>()
        + fade_width;
    let min_offset = -(full_width + fade_width);
    let clamp_offset = |v: f64| -> f64 {
        let clamped = v.min(0.0).max(min_offset);
        if direction == LyricDirection::Rtl {
            -clamped
        } else {
            clamped
        }
    };

    let mut cur_pos = -width_before_self - word.width_px - word.padding_px - fade_width;
    let mut last_pos = cur_pos;
    let mut time_offset = 0.0_f64;
    let mut last_time = 0.0_f64;
    let mut raw_frames = Vec::new();

    let push_frame = |frames: &mut Vec<KaraokeMaskKeyframe>,
                      cur_pos: f64,
                      last_pos: &mut f64,
                      time_offset: f64,
                      last_time: &mut f64| {
        let move_offset = cur_pos - *last_pos;
        let time = time_offset.clamp(0.0, 1.0);
        let duration = time - *last_time;
        let rate = if move_offset == 0.0 {
            0.0
        } else {
            (duration / move_offset).abs()
        };

        if cur_pos > min_offset && *last_pos < min_offset {
            frames.push(KaraokeMaskKeyframe {
                offset: *last_time + (*last_pos - min_offset).abs() * rate,
                mask_offset_px: clamp_offset(*last_pos),
            });
        }
        if cur_pos > 0.0 && *last_pos < 0.0 {
            frames.push(KaraokeMaskKeyframe {
                offset: *last_time + last_pos.abs() * rate,
                mask_offset_px: clamp_offset(cur_pos),
            });
        }
        frames.push(KaraokeMaskKeyframe {
            offset: time,
            mask_offset_px: clamp_offset(cur_pos),
        });
        *last_pos = cur_pos;
        *last_time = time;
    };

    push_frame(
        &mut raw_frames,
        cur_pos,
        &mut last_pos,
        time_offset,
        &mut last_time,
    );

    let mut last_timestamp = 0.0_f64;
    let n = words.len();
    for (idx, other) in words.iter().enumerate() {
        let start_stamp = (other.time_sec - line_start_sec) * 1000.0;
        let static_dur = start_stamp - last_timestamp;
        if static_dur > 0.0 {
            time_offset += static_dur / total_fade_duration;
            push_frame(
                &mut raw_frames,
                cur_pos,
                &mut last_pos,
                time_offset,
                &mut last_time,
            );
            last_timestamp = start_stamp;
        }
        let fade_dur = (other.end_time_sec - other.time_sec) * 1000.0;
        if fade_dur > 0.0 {
            time_offset += fade_dur / total_fade_duration;
            cur_pos += other.width_px;
            if idx == 0 {
                cur_pos += fade_width * 1.5;
            }
            if idx + 1 == n {
                cur_pos += fade_width * 0.5;
            }
            push_frame(
                &mut raw_frames,
                cur_pos,
                &mut last_pos,
                time_offset,
                &mut last_time,
            );
            last_timestamp += fade_dur;
        }
    }

    // Monotonic normalize
    let mut prev = 0.0_f64;
    for frame in &mut raw_frames {
        let clamped = frame.offset.max(prev).clamp(0.0, 1.0);
        frame.offset = clamped;
        prev = clamped;
    }
    if let Some(last) = raw_frames.last_mut() {
        if (last.offset - 1.0).abs() < 1e-9 {
            last.mask_offset_px = 0.0;
        } else {
            raw_frames.push(KaraokeMaskKeyframe {
                offset: 1.0,
                mask_offset_px: 0.0,
            });
        }
    }

    Some(KaraokeMaskPlan {
        total_aspect,
        fade_width_px: fade_width,
        full_width_px: full_width,
        left_gradient_stop: left_pos,
        right_gradient_stop: right_pos,
        duration_ms: total_fade_duration,
        direction,
        keyframes: raw_frames,
    })
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct LyricBlurCBuffer {
    texel_step: [f32; 2],
    sigma: f32,
    radius_px: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct LyricKaraokeCBuffer {
    rect_px: [f32; 4],
    clip_px: [f32; 4],
    viewport_px: [f32; 4],
    mask_metrics: [f32; 4],
    mask_alphas: [f32; 4],
    sung_color: [f32; 4],
    unsung_color: [f32; 4],
}

/// GPU Gaussian blur & continuous karaoke sweep shader renderer (with quantized blur cache).
#[derive(Debug)]
pub struct Dx11LyricFxRenderer {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    fullscreen_vs: ID3D11VertexShader,
    karaoke_vs: ID3D11VertexShader,
    blur_ps: ID3D11PixelShader,
    karaoke_ps: ID3D11PixelShader,
    blur_cb: ID3D11Buffer,
    karaoke_cb: ID3D11Buffer,
    ping_target: Option<OffscreenTarget>,
    blur_cache: Mutex<SmallLruCache<String, OffscreenTarget>>,
}

impl Dx11LyricFxRenderer {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            common: CommonPipelineObjects::new(device)?,
            fullscreen_vs: create_vertex_shader(device, compiled_shaders::LYRIC_FULLSCREEN_VS)?,
            karaoke_vs: create_vertex_shader(device, compiled_shaders::LYRIC_KARAOKE_VS)?,
            blur_ps: create_pixel_shader(device, compiled_shaders::LYRIC_BLUR_PS)?,
            karaoke_ps: create_pixel_shader(device, compiled_shaders::LYRIC_KARAOKE_PS)?,
            blur_cb: create_constant_buffer::<LyricBlurCBuffer>(device)?,
            karaoke_cb: create_constant_buffer::<LyricKaraokeCBuffer>(device)?,
            ping_target: None,
            blur_cache: Mutex::new(SmallLruCache::new(64)),
        })
    }

    /// Runs a separable 13-tap Gaussian blur pass over `src_rgba` at `blur_px` (`0..=4px`),
    /// caching the result by `(cache_key, width, height, quantized_blur_q100)`.
    pub fn blur_lyric_line_rgba(
        &mut self,
        context: &ID3D11DeviceContext,
        cache_key: &str,
        width: u32,
        height: u32,
        src_rgba: &[u8],
        blur_px: f32,
    ) -> Result<ID3D11Texture2D> {
        let w = width.max(1);
        let h = height.max(1);
        let q_blur = (blur_px.clamp(0.0, LYRIC_BLUR_MAX as f32) * 100.0).round() as u32;
        let full_key = format!("{cache_key}@{w}x{h}@b{q_blur}");
        if let Some(hit) = self.blur_cache.lock().get(&full_key) {
            return Ok(hit.texture);
        }

        let (_src_tex, src_srv) = create_rgba_texture(&self.device, w, h, src_rgba)?;
        let ping = OffscreenTarget::ensure(
            &mut self.ping_target,
            &self.device,
            w,
            h,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?
        .clone();
        let mut out_slot: Option<OffscreenTarget> = None;
        let out = OffscreenTarget::ensure(
            &mut out_slot,
            &self.device,
            w,
            h,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?
        .clone();

        let radius = blur_px.clamp(0.0, LYRIC_BLUR_MAX as f32);
        let sigma = (radius * 0.55).max(0.25);

        update_constant_buffer(
            context,
            &self.blur_cb,
            &LyricBlurCBuffer {
                texel_step: [1.0 / w as f32, 0.0],
                sigma,
                radius_px: radius,
            },
        )?;
        unbind_ps_srvs(context);
        draw_quad_pass(
            context,
            &self.fullscreen_vs,
            &self.blur_ps,
            &self.blur_cb,
            &[Some(src_srv)],
            &self.common.linear_clamp_sampler,
            &ping.rtv,
            w,
            h,
            &self.common.blend_opaque,
            &self.common.depth_disabled,
            &self.common.rasterizer_none,
            None,
        );

        update_constant_buffer(
            context,
            &self.blur_cb,
            &LyricBlurCBuffer {
                texel_step: [0.0, 1.0 / h as f32],
                sigma,
                radius_px: radius,
            },
        )?;
        unbind_ps_srvs(context);
        draw_quad_pass(
            context,
            &self.fullscreen_vs,
            &self.blur_ps,
            &self.blur_cb,
            &[Some(ping.srv)],
            &self.common.linear_clamp_sampler,
            &out.rtv,
            w,
            h,
            &self.common.blend_opaque,
            &self.common.depth_disabled,
            &self.common.rasterizer_none,
            None,
        );

        self.blur_cache.lock().insert(full_key, out.clone());
        Ok(out.texture)
    }

    /// Renders a continuous linear-alpha swept karaoke word texture onto `target_rtv`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_karaoke_word(
        &self,
        context: &ID3D11DeviceContext,
        target_rtv: &ID3D11RenderTargetView,
        word_srv: &ID3D11ShaderResourceView,
        vp_w: u32,
        vp_h: u32,
        rect_px: [f32; 4],
        plan: &KaraokeMaskPlan,
        elapsed_ms: f64,
        scale_percent: f64,
        sung_color: [f32; 4],
        unsung_color: [f32; 4],
        glow_alpha: f32,
    ) -> Result<()> {
        let (bright_a, dark_a) = mask_alpha_for_scale(scale_percent);
        let mask_offset = plan.mask_offset_at_ms(elapsed_ms) as f32;
        let cb = LyricKaraokeCBuffer {
            rect_px,
            clip_px: [0.0, 0.0, vp_w as f32, vp_h as f32],
            viewport_px: [
                vp_w.max(1) as f32,
                vp_h.max(1) as f32,
                if plan.direction == LyricDirection::Rtl {
                    1.0
                } else {
                    0.0
                },
                0.0,
            ],
            mask_metrics: [
                plan.full_width_px as f32,
                rect_px[3].max(1.0),
                mask_offset,
                DEFAULT_WORD_FADE_WIDTH as f32,
            ],
            mask_alphas: [bright_a as f32, dark_a as f32, glow_alpha, 0.0],
            sung_color,
            unsung_color,
        };
        update_constant_buffer(context, &self.karaoke_cb, &cb)?;
        unbind_ps_srvs(context);
        draw_quad_pass(
            context,
            &self.karaoke_vs,
            &self.karaoke_ps,
            &self.karaoke_cb,
            &[Some(word_srv.clone())],
            &self.common.linear_clamp_sampler,
            target_rtv,
            vp_w,
            vp_h,
            &self.common.blend_alpha,
            &self.common.depth_disabled,
            &self.common.rasterizer_none,
            None,
        );
        Ok(())
    }
}
