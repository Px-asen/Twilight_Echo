//! Apple Music Fluid Cover Backdrop:
//! - Pure CPU `128x128` OkLab perceptual cover mastering (glare/bar suppression,
//!   32-bin p12/p88 auto-levels, 18-hue-bin diversity clustering, IDW hole fill,
//!   tanh jewel chroma, 5-tap Gaussian pre-blur, A0..A4 anchors, 12-entry LRU)
//! - Audio-reactive low-frequency phase integrator + `0-fps` idle gate + 1100ms crossfade
//! - 4-pass branch-free DX11 HLSL pipeline (256x256 packed OkLab sprites ->
//!   2x 37-fetch sigma=19 separable Gaussian -> viewport curl warp, caustics & IGN dither)

use crate::color::{MaterialTone, OkLab, oklab_distance, oklab_to_gamut_srgb, srgb_to_oklab};
#[cfg(windows)]
use crate::dx11::{
    CommonPipelineObjects, OffscreenTarget, UploadedTexture, clone_borrowed_com,
    compiled_shaders, content_mask_to_scissor, create_constant_buffer, create_pixel_shader,
    create_vertex_shader, draw_quad_pass, same_com_device, unbind_ps_srvs, update_constant_buffer,
};
use crate::cache::SmallLruCache;
#[cfg(windows)]
use anyhow::Context;
use anyhow::Result;
#[cfg(windows)]
use bytemuck::{Pod, Zeroable};
#[cfg(windows)]
use gpui::{CustomGpuSurface, Dx11SurfaceContext};
use image::imageops::FilterType;
use parking_lot::Mutex;
use std::f64::consts::PI;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
#[cfg(windows)]
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
};

pub const FLUID_COVER_SIZE: u32 = 128;
pub const FLUID_FBO_SIZE: u32 = 256;
pub const DEFAULT_TRANSITION_DURATION_MS: f32 = 1100.0;
const MAX_MASTERED_COVER_CACHE: usize = 12;
const PAUSED_BREATHING_FACTOR: f64 = 0.18;
const BASE_ANGULAR_SPEED: f64 = 0.36;
const MAX_DT_SECONDS: f64 = 0.1;

static COVER_REVISION_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_cover_revision() -> u64 {
    COVER_REVISION_SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Mastered `128x128` cover sprite and 5 perceptual OkLab palette anchors `[A0..A4]`.
#[derive(Debug, Clone, PartialEq)]
pub struct MasteredFluidCover {
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` sRGB RGBA8 bytes (`A = 255`).
    pub pixels: Arc<[u8]>,
    /// Five distinct OkLab anchors: `[0..3]` cover hues, `[4]` deep velvet shadow anchor.
    pub anchors_oklab: [OkLab; 5],
    pub is_chromatic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct HueCluster {
    x: f64,
    y: f64,
    l: f64,
    a: f64,
    b: f64,
    mass: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct HueBucket {
    x: f64,
    y: f64,
    l: f64,
    a: f64,
    b: f64,
    w: f64,
    mass: f64,
}

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let denom = edge1 - edge0;
    let t = if denom.abs() < 1e-12 {
        0.0
    } else {
        ((x - edge0) / denom).clamp(0.0, 1.0)
    };
    t * t * (3.0 - 2.0 * t)
}

fn parse_hex_rgb01(hex: &str) -> [f64; 3] {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        )
    {
        return [r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0];
    }
    [0.13, 0.34, 0.78]
}

fn boost_jewel_chroma(l: f64, ok_a: f64, ok_b: f64, min_chroma_floor: f64) -> [f64; 3] {
    let c = ok_a.hypot(ok_b);
    if c <= 1e-5 {
        return [l, ok_a, ok_b];
    }
    let raw_boost = c * 1.56 + 0.042 * smoothstep(0.014, 0.075, c);
    let target_c = (0.305 * (raw_boost / 0.305).tanh()).max(min_chroma_floor);
    let scale = target_c / c;
    [l, ok_a * scale, ok_b * scale]
}

fn build_pre_gaussian_kernel() -> [f64; 5] {
    let sigma = 1.25_f64;
    let inv_two_sigma_sq = 1.0 / (2.0 * sigma * sigma);
    let mut k = [0.0_f64; 5];
    let mut sum = 0.0;
    for (idx, offset) in (-2_i32..=2).enumerate() {
        let w = (-((offset * offset) as f64) * inv_two_sigma_sq).exp();
        k[idx] = w;
        sum += w;
    }
    for v in &mut k {
        *v /= sum;
    }
    k
}

fn blur_oklab_grid(l: &mut [f64], a: &mut [f64], b: &mut [f64], width: usize, height: usize) {
    let count = width * height;
    let mut tmp_l = vec![0.0; count];
    let mut tmp_a = vec![0.0; count];
    let mut tmp_b = vec![0.0; count];
    let k = build_pre_gaussian_kernel();

    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let mut sl = 0.0;
            let mut sa = 0.0;
            let mut sb = 0.0;
            for dx in -2_isize..=2 {
                let sx = (x as isize + dx).clamp(0, width as isize - 1) as usize;
                let w = k[(dx + 2) as usize];
                let idx = row + sx;
                sl += l[idx] * w;
                sa += a[idx] * w;
                sb += b[idx] * w;
            }
            tmp_l[row + x] = sl;
            tmp_a[row + x] = sa;
            tmp_b[row + x] = sb;
        }
    }

    for y in 0..height {
        for x in 0..width {
            let mut sl = 0.0;
            let mut sa = 0.0;
            let mut sb = 0.0;
            for dy in -2_isize..=2 {
                let sy = (y as isize + dy).clamp(0, height as isize - 1) as usize;
                let w = k[(dy + 2) as usize];
                let idx = sy * width + x;
                sl += tmp_l[idx] * w;
                sa += tmp_a[idx] * w;
                sb += tmp_b[idx] * w;
            }
            let out = y * width + x;
            l[out] = sl;
            a[out] = sa;
            b[out] = sb;
        }
    }
}

/// Center-crops and downsamples any arbitrary RGBA image into a `128x128` mastered Fluid cover.
pub fn master_fluid_cover_from_rgba_image(
    img: &image::RgbaImage,
    tone: MaterialTone,
) -> Result<MasteredFluidCover> {
    let sw = img.width().max(1);
    let sh = img.height().max(1);
    let crop = sw.min(sh);
    let sx = (sw - crop) / 2;
    let sy = (sh - crop) / 2;
    let cropped = image::imageops::crop_imm(img, sx, sy, crop, crop).to_image();
    let resized = if crop == FLUID_COVER_SIZE {
        cropped
    } else {
        image::imageops::resize(
            &cropped,
            FLUID_COVER_SIZE,
            FLUID_COVER_SIZE,
            FilterType::Triangle,
        )
    };
    master_fluid_cover_pixels(resized.as_raw(), FLUID_COVER_SIZE, FLUID_COVER_SIZE, tone)
}

/// Pure CPU perceptual mastering of raw RGBA cover pixels (1:1 port of `fluidCoverMastering.ts`).
pub fn master_fluid_cover_pixels(
    rgba: &[u8],
    width: u32,
    height: u32,
    tone: MaterialTone,
) -> Result<MasteredFluidCover> {
    let w = width as usize;
    let h = height as usize;
    let count = w * h;
    anyhow::ensure!(w > 0 && h > 0, "cover dimensions must be positive");
    anyhow::ensure!(
        rgba.len() >= count * 4,
        "cover RGBA buffer too short: expected {}, got {}",
        count * 4,
        rgba.len()
    );

    let mut grid_l = vec![0.0_f64; count];
    let mut grid_a = vec![0.0_f64; count];
    let mut grid_b = vec![0.0_f64; count];
    let mut chroma = vec![0.0_f64; count];
    let mut alpha_arr = vec![0.0_f64; count];

    const CHROMA_THRESHOLD: f64 = 0.032;
    const HUE_BINS: usize = 18;
    const HIST_BINS: usize = 32;
    let mut hue_buckets = [HueBucket::default(); HUE_BINS];
    let mut l_hist = [0u32; HIST_BINS];
    let mut valid_tone_count = 0usize;
    let mut chromatic_count = 0usize;
    let mut opaque_count = 0usize;

    for y in 0..h {
        let ny = (y as f64 + 0.5) / h as f64;
        for x in 0..w {
            let nx = (x as f64 + 0.5) / w as f64;
            let idx = y * w + x;
            let p = idx * 4;
            let alpha = rgba[p + 3] as f64 / 255.0;
            alpha_arr[idx] = alpha;

            let [l, ok_a, ok_b] = srgb_to_oklab(
                rgba[p] as f64 / 255.0,
                rgba[p + 1] as f64 / 255.0,
                rgba[p + 2] as f64 / 255.0,
            );
            let c = ok_a.hypot(ok_b);
            grid_l[idx] = l;
            grid_a[idx] = ok_a;
            grid_b[idx] = ok_b;
            chroma[idx] = c;

            if alpha >= 0.4 {
                opaque_count += 1;
                let is_white_or_glare = c < 0.072 && l > 0.82;
                let is_dead_black_bar = c < 0.022 && l < 0.055;
                if !is_white_or_glare && !is_dead_black_bar {
                    let h_bin = ((l * HIST_BINS as f64).floor() as isize)
                        .clamp(0, HIST_BINS as isize - 1) as usize;
                    l_hist[h_bin] += 1;
                    valid_tone_count += 1;
                }

                if c >= CHROMA_THRESHOLD && (0.06..=0.93).contains(&l) && !is_white_or_glare {
                    chromatic_count += 1;
                    let angle = ok_b.atan2(ok_a);
                    let raw_bin = (((angle + PI) / (PI * 2.0)) * HUE_BINS as f64).floor() as isize;
                    let bin_idx = raw_bin.rem_euclid(HUE_BINS as isize) as usize;
                    let purity_weight = c.powf(2.1)
                        * (0.35 + 0.65 * (l.clamp(0.08, 0.9) * PI).sin())
                        * (1.0 - smoothstep(0.8, 0.93, l))
                        * alpha;
                    let mass_weight =
                        c.powf(1.25) * (1.0 - 0.65 * smoothstep(0.8, 0.94, l)) * alpha;
                    let b = &mut hue_buckets[bin_idx];
                    b.x += nx * purity_weight;
                    b.y += ny * purity_weight;
                    b.l += l * purity_weight;
                    b.a += ok_a * purity_weight;
                    b.b += ok_b * purity_weight;
                    b.w += purity_weight;
                    b.mass += mass_weight;
                }
            }
        }
    }

    let is_chromatic = opaque_count > 0 && (chromatic_count as f64 / opaque_count as f64) >= 0.032;

    let mut p12 = 0.14_f64;
    let mut p88 = 0.86_f64;
    if valid_tone_count >= 16 {
        let mut acc = 0usize;
        let mut found_low = false;
        for (i, &bin_count) in l_hist.iter().enumerate() {
            acc += bin_count as usize;
            let frac = acc as f64 / valid_tone_count as f64;
            if !found_low && frac >= 0.12 {
                p12 = i as f64 / HIST_BINS as f64;
                found_low = true;
            }
            if frac >= 0.88 {
                p88 = (i + 1) as f64 / HIST_BINS as f64;
                break;
            }
        }
        if p88 - p12 < 0.22 {
            let mid = (p12 + p88) * 0.5;
            p12 = (mid - 0.14).clamp(0.04, 0.72);
            p88 = (mid + 0.14).clamp(p12 + 0.2, 0.96);
        }
    }

    let mut candidates = Vec::new();
    if is_chromatic {
        for b in &hue_buckets {
            if b.w > 1e-5 {
                candidates.push(HueCluster {
                    x: b.x / b.w,
                    y: b.y / b.w,
                    l: b.l / b.w,
                    a: b.a / b.w,
                    b: b.b / b.w,
                    mass: b.mass,
                });
            }
        }
        candidates.sort_by(|u, v| v.mass.total_cmp(&u.mass));
    }

    let mut selected_clusters: Vec<HueCluster> = Vec::with_capacity(4);
    if !candidates.is_empty() {
        selected_clusters.push(candidates[0]);
        let mut used = vec![false; candidates.len()];
        used[0] = true;
        while selected_clusters.len() < 4 && selected_clusters.len() < candidates.len() {
            let mut best_idx = None;
            let mut best_score = -1.0_f64;
            for (i, cand) in candidates.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let cand_lab = [cand.l as f32, cand.a as f32, cand.b as f32];
                let min_dist = selected_clusters
                    .iter()
                    .map(|sel| oklab_distance(cand_lab, [sel.l as f32, sel.a as f32, sel.b as f32]))
                    .fold(f64::INFINITY, f64::min);
                let score = cand.mass.powf(0.52) * (0.04 + min_dist.powf(1.45));
                if score > best_score {
                    best_score = score;
                    best_idx = Some(i);
                }
            }
            if let Some(i) = best_idx {
                used[i] = true;
                selected_clusters.push(candidates[i]);
            } else {
                break;
            }
        }
    }

    let is_light = tone == MaterialTone::Light;
    let min_l = if is_light { 0.21 } else { 0.135 };
    let base_max_l = if is_light { 0.57 } else { 0.465 };
    let chroma_max_allowance = if is_light { 0.125 } else { 0.095 };

    for y in 0..h {
        let ny = (y as f64 + 0.5) / h as f64;
        for x in 0..w {
            let nx = (x as f64 + 0.5) / w as f64;
            let idx = y * w + x;
            let mut l = grid_l[idx];
            let mut ok_a = grid_a[idx];
            let mut ok_b = grid_b[idx];
            let c = chroma[idx];
            let alpha = alpha_arr[idx];

            if is_chromatic && !selected_clusters.is_empty() {
                let white_glare = (1.0 - smoothstep(0.038, 0.078, c)) * smoothstep(0.79, 0.9, l);
                let gray_box =
                    (1.0 - smoothstep(0.016, 0.036, c)) * smoothstep(0.66, 0.8, l) * 0.85;
                let black_bar =
                    (1.0 - smoothstep(0.012, 0.028, c)) * (1.0 - smoothstep(0.03, 0.08, l)) * 0.78;
                let transparent = 1.0 - smoothstep(0.2, 0.85, alpha);
                let replace_factor = white_glare
                    .max(gray_box)
                    .max(black_bar)
                    .max(transparent)
                    .clamp(0.0, 1.0);

                if replace_factor > 0.01 {
                    let mut sum_w = 0.0;
                    let mut fill_l = 0.0;
                    let mut fill_a = 0.0;
                    let mut fill_b = 0.0;
                    for cl in &selected_clusters {
                        let dx = nx - cl.x;
                        let dy = ny - cl.y;
                        let dist_sq = dx * dx + dy * dy + 0.035;
                        let w_idw = 1.0 / (dist_sq * dist_sq * dist_sq.sqrt());
                        sum_w += w_idw;
                        fill_l += cl.l * w_idw;
                        fill_a += cl.a * w_idw;
                        fill_b += cl.b * w_idw;
                    }
                    if sum_w > 0.0 {
                        l = l * (1.0 - replace_factor) + (fill_l / sum_w) * replace_factor;
                        ok_a = ok_a * (1.0 - replace_factor) + (fill_a / sum_w) * replace_factor;
                        ok_b = ok_b * (1.0 - replace_factor) + (fill_b / sum_w) * replace_factor;
                    }
                }

                let boosted = boost_jewel_chroma(l, ok_a, ok_b, 0.0);
                ok_a = boosted[1];
                ok_b = boosted[2];
                let boosted_c = ok_a.hypot(ok_b);

                let adaptive_t = smoothstep(p12, p88, l);
                let global_t = smoothstep(0.05, 0.92, l);
                let contrast_t = adaptive_t * 0.68 + global_t * 0.32;
                let pixel_max_l =
                    base_max_l + chroma_max_allowance * smoothstep(0.045, 0.155, boosted_c);
                l = min_l + (pixel_max_l - min_l) * contrast_t;
            } else {
                let mono_min = if is_light { 0.22 } else { 0.13 };
                let mono_max = if is_light { 0.48 } else { 0.35 };
                l = mono_min + (mono_max - mono_min) * smoothstep(0.02, 0.98, l);
                if c > 0.032 {
                    let scale = 0.032 / c;
                    ok_a *= scale;
                    ok_b *= scale;
                }
            }

            grid_l[idx] = l;
            grid_a[idx] = ok_a;
            grid_b[idx] = ok_b;
        }
    }

    blur_oklab_grid(&mut grid_l, &mut grid_a, &mut grid_b, w, h);

    let mut anchors: [OkLab; 5] = [[0.0; 3]; 5];
    if is_chromatic && !selected_clusters.is_empty() {
        let anchor_floor_l = if is_light { 0.29 } else { 0.23 };
        let anchor_min_clamp = if is_light { 0.25 } else { 0.19 };
        let stagger_scale = if is_light { 1.0 } else { 0.85 };

        for (i, anchor) in anchors.iter_mut().take(4).enumerate() {
            let cl = selected_clusters[i % selected_clusters.len()];
            let boosted = boost_jewel_chroma(cl.l, cl.a, cl.b, 0.11);
            let bc = boosted[1].hypot(boosted[2]);
            let adaptive_t =
                smoothstep(p12, p88, cl.l) * 0.65 + smoothstep(0.06, 0.92, cl.l) * 0.35;
            let stagger = match i {
                0 => 0.03,
                1 => 0.055,
                2 => -0.04,
                _ => 0.01,
            } * stagger_scale;
            let max_allow = base_max_l + chroma_max_allowance * smoothstep(0.045, 0.155, bc);
            let target_l = (anchor_floor_l + (max_allow - anchor_floor_l) * adaptive_t + stagger)
                .clamp(anchor_min_clamp, max_allow);
            *anchor = [target_l as f32, boosted[1] as f32, boosted[2] as f32];
        }

        if selected_clusters.len() == 1 {
            let [pl, pa, pb] = [
                anchors[0][0] as f64,
                anchors[0][1] as f64,
                anchors[0][2] as f64,
            ];
            let c = pa.hypot(pb);
            let h_ang = pb.atan2(pa);
            let cap_hi = if is_light { 0.64 } else { 0.53 };
            let cap_mid = if is_light { 0.60 } else { 0.49 };
            anchors[1] = [
                (pl + 0.06).clamp(anchor_min_clamp, cap_hi) as f32,
                ((h_ang + 0.32).cos() * c * 0.94) as f32,
                ((h_ang + 0.32).sin() * c * 0.94) as f32,
            ];
            anchors[2] = [
                (pl - 0.07).clamp(if is_light { 0.21 } else { 0.16 }, cap_mid) as f32,
                ((h_ang - 0.28).cos() * c * 0.90) as f32,
                ((h_ang - 0.28).sin() * c * 0.90) as f32,
            ];
            anchors[3] = [
                (pl + 0.02).clamp(anchor_min_clamp, cap_mid) as f32,
                ((h_ang + 0.16).cos() * c) as f32,
                ((h_ang + 0.16).sin() * c) as f32,
            ];
        }

        let mut darkest = selected_clusters[0];
        for &cl in &selected_clusters {
            let cl_score = cl.l + if cl.b < 0.0 { -0.08 } else { 0.0 };
            let dark_score = darkest.l + if darkest.b < 0.0 { -0.08 } else { 0.0 };
            if cl_score < dark_score {
                darkest = cl;
            }
        }
        let shadow_angle = darkest.b.atan2(darkest.a);
        let shadow_chroma = (darkest.a.hypot(darkest.b) * 1.15).clamp(0.065, 0.145);
        let shadow_l = if is_light { 0.23 } else { 0.14 };
        anchors[4] = [
            shadow_l as f32,
            (shadow_angle.cos() * shadow_chroma) as f32,
            (shadow_angle.sin() * shadow_chroma) as f32,
        ];
    } else {
        let hi = if is_light { 0.45 } else { 0.34 };
        let mid = if is_light { 0.35 } else { 0.25 };
        let lo = if is_light { 0.23 } else { 0.14 };
        let tint_a = grid_a[count / 2] as f32;
        let tint_b = grid_b[count / 2] as f32;
        anchors[0] = [hi, tint_a, tint_b];
        anchors[1] = [mid + 0.04, tint_a, tint_b];
        anchors[2] = [mid - 0.03, tint_a, tint_b];
        anchors[3] = [hi - 0.03, tint_a, tint_b];
        anchors[4] = [lo, tint_a, tint_b];
    }

    let mut out_pixels = vec![255u8; count * 4];
    for i in 0..count {
        let [sr, sg, sb] = oklab_to_gamut_srgb(grid_l[i], grid_a[i], grid_b[i]);
        let p = i * 4;
        out_pixels[p] = (sr * 255.0).round().clamp(0.0, 255.0) as u8;
        out_pixels[p + 1] = (sg * 255.0).round().clamp(0.0, 255.0) as u8;
        out_pixels[p + 2] = (sb * 255.0).round().clamp(0.0, 255.0) as u8;
        out_pixels[p + 3] = 255;
    }

    Ok(MasteredFluidCover {
        revision: next_cover_revision(),
        width,
        height,
        pixels: out_pixels.into(),
        anchors_oklab: anchors,
        is_chromatic,
    })
}

/// Generates an ambient fallback `128x128` fluid palette & texture when no track cover is available.
pub fn create_fallback_fluid_cover(
    fallback_accent_hex: &str,
    tone: MaterialTone,
) -> MasteredFluidCover {
    let [ar, ag, ab] = parse_hex_rgb01(fallback_accent_hex);
    let [_, base_a, base_b] = srgb_to_oklab(ar, ag, ab);
    let c = base_a.hypot(base_b);
    let c = if c <= 1e-6 { 0.15 } else { c.clamp(0.11, 0.24) };
    let angle = if base_a == 0.0 && base_b == 0.0 {
        (-0.1_f64).atan2(-0.03_f64)
    } else {
        base_b.atan2(base_a)
    };
    let is_light = tone == MaterialTone::Light;
    let l_center: f64 = if is_light { 0.45 } else { 0.325 };
    let max_cap: f64 = if is_light { 0.58 } else { 0.46 };

    let a0: OkLab = [
        (l_center + 0.08).clamp(0.20, max_cap) as f32,
        (angle.cos() * c) as f32,
        (angle.sin() * c) as f32,
    ];
    let a1: OkLab = [
        (l_center + 0.03).clamp(0.19, max_cap - 0.02) as f32,
        ((angle + 0.62).cos() * c * 0.92) as f32,
        ((angle + 0.62).sin() * c * 0.92) as f32,
    ];
    let a2: OkLab = [
        (l_center - 0.04).clamp(0.16, max_cap - 0.06) as f32,
        ((angle - 0.58).cos() * c * 0.88) as f32,
        ((angle - 0.58).sin() * c * 0.88) as f32,
    ];
    let a3: OkLab = [
        (l_center + 0.05).clamp(0.19, max_cap - 0.01) as f32,
        ((angle + 1.15).cos() * c * 0.82) as f32,
        ((angle + 1.15).sin() * c * 0.82) as f32,
    ];
    let a4: OkLab = [
        if is_light { 0.23 } else { 0.14 },
        ((angle - 0.2).cos() * c * 0.55) as f32,
        ((angle - 0.2).sin() * c * 0.55) as f32,
    ];

    let size = FLUID_COVER_SIZE as usize;
    let mut pixels = vec![255u8; size * size * 4];
    for y in 0..size {
        let ty = y as f64 / (size - 1) as f64;
        for x in 0..size {
            let tx = x as f64 / (size - 1) as f64;
            let lerp = |u: f32, v: f32, t: f64| u as f64 * (1.0 - t) + v as f64 * t;
            let l = lerp(a0[0], a1[0], tx) * (1.0 - ty) + lerp(a2[0], a3[0], tx) * ty;
            let ok_a = lerp(a0[1], a1[1], tx) * (1.0 - ty) + lerp(a2[1], a3[1], tx) * ty;
            let ok_b = lerp(a0[2], a1[2], tx) * (1.0 - ty) + lerp(a2[2], a3[2], tx) * ty;
            let [sr, sg, sb] = oklab_to_gamut_srgb(l, ok_a, ok_b);
            let p = (y * size + x) * 4;
            pixels[p] = (sr * 255.0).round().clamp(0.0, 255.0) as u8;
            pixels[p + 1] = (sg * 255.0).round().clamp(0.0, 255.0) as u8;
            pixels[p + 2] = (sb * 255.0).round().clamp(0.0, 255.0) as u8;
            pixels[p + 3] = 255;
        }
    }

    MasteredFluidCover {
        revision: next_cover_revision(),
        width: FLUID_COVER_SIZE,
        height: FLUID_COVER_SIZE,
        pixels: pixels.into(),
        anchors_oklab: [a0, a1, a2, a3, a4],
        is_chromatic: true,
    }
}

fn cover_cache() -> &'static Mutex<SmallLruCache<String, Arc<MasteredFluidCover>>> {
    static CACHE: OnceLock<Mutex<SmallLruCache<String, Arc<MasteredFluidCover>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(SmallLruCache::new(MAX_MASTERED_COVER_CACHE)))
}

/// Decodes and masters a cover image buffer with the global 12-entry LRU cache.
pub fn master_fluid_cover_cached(
    cache_key: &str,
    encoded_or_raw: Option<&image::RgbaImage>,
    tone: MaterialTone,
    fallback_accent_hex: &str,
) -> Result<Arc<MasteredFluidCover>> {
    let tone_tag = match tone {
        MaterialTone::Light => "light",
        MaterialTone::Dark => "dark",
    };
    let full_key = format!("v5::{tone_tag}::{cache_key}");
    if let Some(hit) = cover_cache().lock().get(&full_key) {
        return Ok(hit);
    }
    let mastered = match encoded_or_raw {
        Some(img) => master_fluid_cover_from_rgba_image(img, tone)?,
        None => create_fallback_fluid_cover(fallback_accent_hex, tone),
    };
    let arc = Arc::new(mastered);
    cover_cache().lock().insert(full_key, arc.clone());
    Ok(arc)
}

pub fn clear_fluid_cover_cache() {
    cover_cache().lock().clear();
}

/// Extracts normalized low-frequency (20 Hz – 155 Hz) energy from an FFT spectrum slice.
pub fn extract_low_frequency_energy(spectrum: &[f32], sample_rate: u32) -> f32 {
    if spectrum.is_empty() {
        return 0.0;
    }
    let n = spectrum.len();
    let effective_rate = if sample_rate > 0 {
        sample_rate as f64
    } else {
        48_000.0
    };
    let nyquist = effective_rate * 0.5;
    let bin_hz = nyquist / n as f64;
    let max_bin = ((160.0 / bin_hz.max(1.0)).ceil() as usize)
        .max(1)
        .min(n - 1);

    let mut weighted_sum = 0.0_f64;
    let mut weight_total = 0.0_f64;
    for (i, &val) in spectrum.iter().take(max_bin + 1).enumerate() {
        if !val.is_finite() || val <= 0.0 {
            continue;
        }
        let center_hz = (i as f64 + 0.5) * bin_hz;
        let band_weight = if center_hz <= 110.0 {
            1.0
        } else if center_hz <= 240.0 {
            0.65
        } else {
            0.28
        };
        weighted_sum += (val as f64).clamp(0.0, 1.0) * band_weight;
        weight_total += band_weight;
    }
    if weight_total <= 0.0 {
        0.0
    } else {
        (weighted_sum / weight_total).clamp(0.0, 1.0) as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidPhaseStepInput {
    pub dt_seconds: f64,
    pub playing: bool,
    pub speed_multiplier: f64,
    pub tempo_multiplier: f64,
    pub low_freq_energy: f32,
    pub audio_reactive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidPhaseState {
    pub phase: f64,
    pub swell: f64,
    pub play_factor: f64,
}

/// Continuous angular phase integrator with asymmetric drum/bass transient tracking
/// and exponential pause damping (1:1 port of `fluidAudioReactivity.ts`).
#[derive(Debug, Clone, PartialEq)]
pub struct FluidPhaseIntegrator {
    phase: f64,
    play_factor: f64,
    bass_floor: f64,
    bass_envelope: f64,
}

impl FluidPhaseIntegrator {
    pub fn new(initial_phase: f64, initially_playing: bool) -> Self {
        Self {
            phase: initial_phase,
            play_factor: if initially_playing {
                1.0
            } else {
                PAUSED_BREATHING_FACTOR
            },
            bass_floor: 0.08,
            bass_envelope: 0.0,
        }
    }

    pub fn reset(&mut self, initial_phase: f64, initially_playing: bool) {
        self.phase = initial_phase;
        self.play_factor = if initially_playing {
            1.0
        } else {
            PAUSED_BREATHING_FACTOR
        };
        self.bass_floor = 0.08;
        self.bass_envelope = 0.0;
    }

    pub fn state(&self) -> FluidPhaseState {
        FluidPhaseState {
            phase: self.phase,
            swell: self.bass_envelope,
            play_factor: self.play_factor,
        }
    }

    pub fn step(&mut self, input: FluidPhaseStepInput) -> FluidPhaseState {
        let dt = if input.dt_seconds.is_finite() {
            input.dt_seconds.clamp(0.0, MAX_DT_SECONDS)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return self.state();
        }

        let target_play = if input.playing {
            1.0
        } else {
            PAUSED_BREATHING_FACTOR
        };
        let play_alpha = 1.0 - (-dt / 0.62).exp();
        self.play_factor += (target_play - self.play_factor) * play_alpha;

        let raw_bass = if input.playing && input.audio_reactive {
            (input.low_freq_energy as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let floor_tau = if raw_bass < self.bass_floor {
            0.28
        } else {
            1.85
        };
        self.bass_floor += (raw_bass - self.bass_floor) * (1.0 - (-dt / floor_tau).exp());
        let transient = ((raw_bass - self.bass_floor * 0.72) * 1.65).clamp(0.0, 1.0);

        let env_tau = if transient > self.bass_envelope {
            0.048
        } else {
            0.34
        };
        self.bass_envelope += (transient - self.bass_envelope) * (1.0 - (-dt / env_tau).exp());

        let user_speed = if input.speed_multiplier.is_finite() {
            input.speed_multiplier.clamp(0.25, 2.5)
        } else {
            1.0
        };
        let tempo_speed = if input.tempo_multiplier.is_finite() {
            input.tempo_multiplier.clamp(0.35, 3.0)
        } else {
            1.0
        };

        let velocity = BASE_ANGULAR_SPEED
            * user_speed
            * tempo_speed
            * (self.play_factor + 1.18 * self.bass_envelope);
        self.phase += velocity * dt;
        self.state()
    }

    /// True once paused breathing and swell have damped cleanly, allowing 0-fps idle gating.
    pub fn is_idle_settled(&self, playing: bool, is_transitioning: bool) -> bool {
        !playing && !is_transitioning && self.play_factor <= 0.20 && self.bass_envelope <= 0.01
    }
}

/// Track-cover cross-dissolve timer with sinusoidal ease (`1100ms` default).
#[derive(Debug, Clone)]
pub struct FluidCoverTransition {
    prev_cover: Arc<MasteredFluidCover>,
    curr_cover: Arc<MasteredFluidCover>,
    transition_duration_ms: f32,
    elapsed_ms: f32,
    progress: f32,
}

impl FluidCoverTransition {
    pub fn new(initial: Arc<MasteredFluidCover>) -> Self {
        Self {
            prev_cover: initial.clone(),
            curr_cover: initial,
            transition_duration_ms: DEFAULT_TRANSITION_DURATION_MS,
            elapsed_ms: 0.0,
            progress: 1.0,
        }
    }

    pub fn set_cover(&mut self, next: Arc<MasteredFluidCover>, immediate: bool) {
        if immediate || self.progress < 0.08 {
            self.prev_cover = next.clone();
            self.curr_cover = next;
            self.elapsed_ms = 0.0;
            self.progress = 1.0;
        } else {
            self.prev_cover = self.curr_cover.clone();
            self.curr_cover = next;
            self.elapsed_ms = 0.0;
            self.progress = 0.0;
        }
    }

    pub fn advance_ms(&mut self, dt_ms: f32) -> f32 {
        if self.progress >= 1.0 {
            return 1.0;
        }
        self.elapsed_ms += dt_ms.max(0.0);
        if self.transition_duration_ms <= 0.0 {
            self.progress = 1.0;
            return 1.0;
        }
        let raw = (self.elapsed_ms / self.transition_duration_ms).clamp(0.0, 1.0);
        self.progress = if raw >= 1.0 {
            1.0
        } else {
            -(((std::f32::consts::PI * raw).cos() - 1.0) * 0.5)
        };
        self.progress
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }

    pub fn is_transitioning(&self) -> bool {
        self.progress < 1.0
    }

    pub fn prev_cover(&self) -> &Arc<MasteredFluidCover> {
        &self.prev_cover
    }

    pub fn curr_cover(&self) -> &Arc<MasteredFluidCover> {
        &self.curr_cover
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct FluidSceneCBuffer {
    scene_params: [f32; 4],
    prev_anchors: [[f32; 4]; 5],
    curr_anchors: [[f32; 4]; 5],
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct FluidBlurCBuffer {
    blur_step: [f32; 2],
    pad: [f32; 2],
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct FluidPresentCBuffer {
    rect_px: [f32; 4],
    clip_px: [f32; 4],
    corner_radii: [f32; 4],
    view_phase_swell: [f32; 4],
    tone_params: [f32; 4],
    opacity_pad: [f32; 4],
}

/// Four-pass branch-free OkLab DX11 Fluid Cover Backdrop renderer.
#[cfg(windows)]
#[derive(Debug)]
pub struct Dx11FluidBackdropRenderer {
    device: ID3D11Device,
    common: CommonPipelineObjects,
    fbo_vs: ID3D11VertexShader,
    present_vs: ID3D11VertexShader,
    scene_ps: ID3D11PixelShader,
    blur_ps: ID3D11PixelShader,
    present_ps: ID3D11PixelShader,
    scene_cb: ID3D11Buffer,
    blur_cb: ID3D11Buffer,
    present_cb: ID3D11Buffer,
    fbo_a: Option<OffscreenTarget>,
    fbo_b: Option<OffscreenTarget>,
    prev_tex: Option<UploadedTexture>,
    curr_tex: Option<UploadedTexture>,
    prev_rev: u64,
    curr_rev: u64,
    test_output: Option<OffscreenTarget>,
}

#[cfg(windows)]
impl Dx11FluidBackdropRenderer {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            device: device.clone(),
            common: CommonPipelineObjects::new(device)?,
            fbo_vs: create_vertex_shader(device, compiled_shaders::FLUID_FBO_VS)?,
            present_vs: create_vertex_shader(device, compiled_shaders::FLUID_PRESENT_VS)?,
            scene_ps: create_pixel_shader(device, compiled_shaders::FLUID_SCENE_PS)?,
            blur_ps: create_pixel_shader(device, compiled_shaders::FLUID_BLUR_PS)?,
            present_ps: create_pixel_shader(device, compiled_shaders::FLUID_PRESENT_PS)?,
            scene_cb: create_constant_buffer::<FluidSceneCBuffer>(device)?,
            blur_cb: create_constant_buffer::<FluidBlurCBuffer>(device)?,
            present_cb: create_constant_buffer::<FluidPresentCBuffer>(device)?,
            fbo_a: None,
            fbo_b: None,
            prev_tex: None,
            curr_tex: None,
            prev_rev: 0,
            curr_rev: 0,
            test_output: None,
        })
    }

    fn ensure_covers_uploaded(
        &mut self,
        context: &ID3D11DeviceContext,
        prev: &MasteredFluidCover,
        curr: &MasteredFluidCover,
    ) -> Result<(ID3D11ShaderResourceView, ID3D11ShaderResourceView)> {
        if self.prev_tex.is_none() || self.prev_rev != prev.revision {
            UploadedTexture::upload(
                &mut self.prev_tex,
                &self.device,
                context,
                prev.width,
                prev.height,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                &prev.pixels,
                prev.width * 4,
            )?;
            self.prev_rev = prev.revision;
        }
        if self.curr_tex.is_none() || self.curr_rev != curr.revision {
            UploadedTexture::upload(
                &mut self.curr_tex,
                &self.device,
                context,
                curr.width,
                curr.height,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                &curr.pixels,
                curr.width * 4,
            )?;
            self.curr_rev = curr.revision;
        }
        Ok((
            self.prev_tex.as_ref().expect("prev tex").srv.clone(),
            self.curr_tex.as_ref().expect("curr tex").srv.clone(),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_to_rtv(
        &mut self,
        context: &ID3D11DeviceContext,
        target_rtv: &ID3D11RenderTargetView,
        ctx: &Dx11SurfaceContext,
        prev_cover: &MasteredFluidCover,
        curr_cover: &MasteredFluidCover,
        phase: f32,
        swell: f32,
        transition: f32,
        tone: MaterialTone,
        opacity: f32,
    ) -> Result<()> {
        let (prev_srv, curr_srv) = self.ensure_covers_uploaded(context, prev_cover, curr_cover)?;
        let fbo_a = OffscreenTarget::ensure(
            &mut self.fbo_a,
            &self.device,
            FLUID_FBO_SIZE,
            FLUID_FBO_SIZE,
            DXGI_FORMAT_R8G8B8A8_UNORM,
        )?
        .clone();
        let fbo_b = OffscreenTarget::ensure(
            &mut self.fbo_b,
            &self.device,
            FLUID_FBO_SIZE,
            FLUID_FBO_SIZE,
            DXGI_FORMAT_R8G8B8A8_UNORM,
        )?
        .clone();

        // Pass 1: 256x256 branch-free OkLab orbiting sprite scene
        let pack_anchors = |src: &[OkLab; 5]| -> [[f32; 4]; 5] {
            [
                [src[0][0], src[0][1], src[0][2], 0.0],
                [src[1][0], src[1][1], src[1][2], 0.0],
                [src[2][0], src[2][1], src[2][2], 0.0],
                [src[3][0], src[3][1], src[3][2], 0.0],
                [src[4][0], src[4][1], src[4][2], 0.0],
            ]
        };
        let scene_cb = FluidSceneCBuffer {
            scene_params: [phase, swell, transition.clamp(0.0, 1.0), 0.0],
            prev_anchors: pack_anchors(&prev_cover.anchors_oklab),
            curr_anchors: pack_anchors(&curr_cover.anchors_oklab),
        };
        update_constant_buffer(context, &self.scene_cb, &scene_cb)?;
        unbind_ps_srvs(context);
        draw_quad_pass(
            context,
            &self.fbo_vs,
            &self.scene_ps,
            &self.scene_cb,
            &[Some(prev_srv), Some(curr_srv)],
            &self.common.linear_clamp_sampler,
            &fbo_a.rtv,
            FLUID_FBO_SIZE,
            FLUID_FBO_SIZE,
            &self.common.blend_opaque,
            &self.common.depth_disabled,
            &self.common.rasterizer_none,
            None,
        );

        let inv_fbo = 1.0 / FLUID_FBO_SIZE as f32;
        // Pass 2: Horizontal 73-tap separable Gaussian blur in packed OkLab (fbo_a -> fbo_b)
        update_constant_buffer(
            context,
            &self.blur_cb,
            &FluidBlurCBuffer {
                blur_step: [inv_fbo, 0.0],
                pad: [0.0; 2],
            },
        )?;
        unbind_ps_srvs(context);
        draw_quad_pass(
            context,
            &self.fbo_vs,
            &self.blur_ps,
            &self.blur_cb,
            &[Some(fbo_a.srv.clone())],
            &self.common.linear_clamp_sampler,
            &fbo_b.rtv,
            FLUID_FBO_SIZE,
            FLUID_FBO_SIZE,
            &self.common.blend_opaque,
            &self.common.depth_disabled,
            &self.common.rasterizer_none,
            None,
        );

        // Pass 3: Vertical 73-tap separable Gaussian blur (fbo_b -> fbo_a)
        update_constant_buffer(
            context,
            &self.blur_cb,
            &FluidBlurCBuffer {
                blur_step: [0.0, inv_fbo],
                pad: [0.0; 2],
            },
        )?;
        unbind_ps_srvs(context);
        draw_quad_pass(
            context,
            &self.fbo_vs,
            &self.blur_ps,
            &self.blur_cb,
            &[Some(fbo_b.srv.clone())],
            &self.common.linear_clamp_sampler,
            &fbo_a.rtv,
            FLUID_FBO_SIZE,
            FLUID_FBO_SIZE,
            &self.common.blend_opaque,
            &self.common.depth_disabled,
            &self.common.rasterizer_none,
            None,
        );

        // Pass 4: Present viewport curl warp + chroma recovery + soft-knee + IGN dither
        let is_light = tone == MaterialTone::Light;
        let vp_w = ctx.viewport_width.max(1);
        let vp_h = ctx.viewport_height.max(1);
        let present_cb = FluidPresentCBuffer {
            rect_px: [
                ctx.bounds.origin.x.0,
                ctx.bounds.origin.y.0,
                ctx.bounds.size.width.0.max(1.0),
                ctx.bounds.size.height.0.max(1.0),
            ],
            clip_px: [
                ctx.content_mask.bounds.origin.x.0,
                ctx.content_mask.bounds.origin.y.0,
                ctx.content_mask.bounds.size.width.0,
                ctx.content_mask.bounds.size.height.0,
            ],
            corner_radii: [
                ctx.corner_radii.top_left.0,
                ctx.corner_radii.top_right.0,
                ctx.corner_radii.bottom_right.0,
                ctx.corner_radii.bottom_left.0,
            ],
            view_phase_swell: [vp_w as f32, vp_h as f32, phase, swell],
            tone_params: if is_light {
                [0.18, 0.565, 0.135, 1.0]
            } else {
                [0.115, 0.455, 0.095, 0.94]
            },
            opacity_pad: [opacity.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
        };
        update_constant_buffer(context, &self.present_cb, &present_cb)?;
        unbind_ps_srvs(context);

        let scissor = content_mask_to_scissor(&ctx.content_mask, vp_w, vp_h);
        draw_quad_pass(
            context,
            &self.present_vs,
            &self.present_ps,
            &self.present_cb,
            &[Some(fbo_a.srv)],
            &self.common.linear_clamp_sampler,
            target_rtv,
            vp_w,
            vp_h,
            &self.common.blend_alpha,
            &self.common.depth_disabled,
            &self.common.rasterizer_scissor,
            Some(scissor),
        );
        Ok(())
    }

    /// Headless render-to-texture helper for automated DX11 verification tests.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_offscreen(
        &mut self,
        context: &ID3D11DeviceContext,
        ctx: &Dx11SurfaceContext,
        prev_cover: &MasteredFluidCover,
        curr_cover: &MasteredFluidCover,
        phase: f32,
        swell: f32,
        transition: f32,
        tone: MaterialTone,
    ) -> Result<ID3D11Texture2D> {
        let dst = OffscreenTarget::ensure(
            &mut self.test_output,
            &self.device,
            ctx.viewport_width,
            ctx.viewport_height,
            DXGI_FORMAT_B8G8R8A8_UNORM,
        )?
        .clone();
        let clear = [0.0f32, 0.0, 0.0, 1.0];
        // SAFETY: Valid RTV created on `self.device`.
        unsafe { context.ClearRenderTargetView(&dst.rtv, &clear) };
        self.render_to_rtv(
            context, &dst.rtv, ctx, prev_cover, curr_cover, phase, swell, transition, tone, 1.0,
        )?;
        Ok(dst.texture)
    }
}

/// Frame parameters backing a [`FluidBackdropSurface`].
#[derive(Debug, Clone)]
pub struct FluidBackdropState {
    pub prev_cover: Arc<MasteredFluidCover>,
    pub curr_cover: Arc<MasteredFluidCover>,
    pub phase: f32,
    pub swell: f32,
    pub transition: f32,
    pub tone: MaterialTone,
    pub opacity: f32,
}

impl Default for FluidBackdropState {
    fn default() -> Self {
        let fallback = Arc::new(create_fallback_fluid_cover("#3567b5", MaterialTone::Dark));
        Self {
            prev_cover: fallback.clone(),
            curr_cover: fallback,
            phase: 0.0,
            swell: 0.0,
            transition: 1.0,
            tone: MaterialTone::Dark,
            opacity: 1.0,
        }
    }
}

/// GPUI [`CustomGpuSurface`] executing the 4-pass Apple Music Fluid Backdrop pipeline.
#[derive(Debug)]
pub struct FluidBackdropSurface {
    state: Mutex<FluidBackdropState>,
    #[cfg(windows)]
    renderer: Mutex<Option<Dx11FluidBackdropRenderer>>,
}

impl FluidBackdropSurface {
    pub fn new(state: FluidBackdropState) -> Self {
        Self {
            state: Mutex::new(state),
            #[cfg(windows)]
            renderer: Mutex::new(None),
        }
    }

    pub fn update_state(&self, state: FluidBackdropState) {
        *self.state.lock() = state;
    }
}

#[cfg(not(windows))]
impl gpui::CustomGpuSurface for FluidBackdropSurface {
    fn paint_gpui(&self, w: &mut gpui::Window, bounds: gpui::Bounds<gpui::Pixels>, corners: gpui::Corners<gpui::Pixels>) {
        use gpui::{Rgba, fill, linear_color_stop, linear_gradient};
        let s = self.state.lock();
        let color = |i: usize, a: f32| {
            let p = s.prev_cover.anchors_oklab[i];
            let q = s.curr_cover.anchors_oklab[i];
            let [l, x, y]: [f32; 3] = std::array::from_fn(|j| p[j] + (q[j] - p[j]) * s.transition);
            let [r, g, b] = oklab_to_gamut_srgb(l as f64, x as f64, y as f64);
            Rgba { r: r as f32, g: g as f32, b: b as f32, a: a * s.opacity }
        };
        let phase = s.phase.to_degrees();
        for (angle, from, to) in [
            (phase, color(0, 1.), color(1, 1.)),
            (125. - 0.73 * phase, color(2, 0.62 + 0.12 * s.swell), color(3, 0.05)),
            (215. + 0.43 * phase, color(3, 0.12), color(4, 0.58)),
        ] {
            w.paint_quad(fill(bounds, linear_gradient(angle.rem_euclid(360.),
                linear_color_stop(from, 0.), linear_color_stop(to, 1.))).corner_radii(corners));
        }
    }
}

#[cfg(windows)]
impl CustomGpuSurface for FluidBackdropSurface {
    fn needs_backdrop(&self) -> bool {
        false
    }

    fn paint_dx11(&self, ctx: &Dx11SurfaceContext) -> Result<()> {
        // SAFETY: `DirectXRenderer` passes valid borrowed COM pointers synchronously.
        let device: ID3D11Device = unsafe { clone_borrowed_com(ctx.device) }
            .context("FluidBackdropSurface requires ID3D11Device")?;
        // SAFETY: Valid borrowed ID3D11DeviceContext.
        let context: ID3D11DeviceContext = unsafe { clone_borrowed_com(ctx.device_context) }
            .context("FluidBackdropSurface requires ID3D11DeviceContext")?;
        // SAFETY: Valid borrowed ID3D11RenderTargetView.
        let rtv: ID3D11RenderTargetView = unsafe { clone_borrowed_com(ctx.render_target_view) }
            .context("FluidBackdropSurface requires active RTV")?;

        let st = self.state.lock().clone();
        let mut renderer_guard = self.renderer.lock();
        let recreate = renderer_guard
            .as_ref()
            .is_none_or(|r| !same_com_device(&r.device, ctx.device));
        if recreate {
            *renderer_guard = Some(Dx11FluidBackdropRenderer::new(&device)?);
        }
        renderer_guard
            .as_mut()
            .expect("fluid renderer initialized")
            .render_to_rtv(
                &context,
                &rtv,
                ctx,
                &st.prev_cover,
                &st.curr_cover,
                st.phase,
                st.swell,
                st.transition,
                st.tone,
                st.opacity,
            )
    }
}
