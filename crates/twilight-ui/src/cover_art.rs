//! Procedural anti-aliased `-6deg` tilted album sleeve & grooved vinyl deck renderer.
//!
//! Produces cached full-RGBA PNG `gpui::Image` assets with zero external image-encoding
//! dependencies (pure-Rust stored-DEFLATE PNG writer) so hero decks across Home, Empty Home,
//! Appearance Preview, and Theme Presets match Electron's exact CSS `-6deg` rotated sleeves,
//! soft drop shadows, and concentric vinyl grooves.

use gpui::{Image, ImageFormat, ImageSource};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

/// Visual composition variant for [`hero_deck_image_source`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HeroDeckVariant {
    /// Standard local-home hero: `-6deg` tilted colored cover sleeve IN FRONT of grooved white vinyl.
    TrackCover {
        /// Base RGB color (`0xRRGGBB`) matching the active track's procedural cover palette.
        accent_rgb: u32,
        /// Whether the surrounding surface is dark (`true`) or light (`false`) for shadow tuning.
        dark: bool,
    },
    /// The local dashboard's missing cover: a tone-matched, matte record jacket.
    LocalFallback { dark:bool },
    /// Empty home / Appearance Adjust & Studio hero: grooved white vinyl IN FRONT of `-6deg` dark sleeve.
    EmptyOnlineSleeve { dark: bool },
    /// Theme Workshop hero (`14_theme_workshop`): `-6deg` charcoal sleeve IN FRONT of white vinyl.
    WorkshopDarkSleeve { dark: bool },
    /// Obsidian preset hero (`23_preset_obsidian`): `-6deg` deep-blue sleeve IN FRONT of black grooved vinyl.
    ObsidianDarkVinyl { accent_rgb: u32 },
}

static HERO_DECK_CACHE: LazyLock<Mutex<HashMap<HeroDeckVariant, Arc<Image>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Returns a cached full-RGBA PNG [`ImageSource`] for the requested hero vinyl deck variant.
pub fn hero_deck_image_source(variant: HeroDeckVariant) -> ImageSource {
    let mut guard = HERO_DECK_CACHE.lock();
    let img = guard
        .entry(variant)
        .or_insert_with(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Png,
                render_deck_png(variant),
            ))
        })
        .clone();
    ImageSource::Image(img)
}

fn render_deck_png(variant: HeroDeckVariant) -> Vec<u8> {
    let w: usize = 360;
    let h: usize = 276;
    let mut buf = vec![0u8; w * h * 4];

    match variant {
        HeroDeckVariant::TrackCover { accent_rgb, dark } => {
            draw_vinyl_disc(&mut buf, w, h, 232.0, 138.0, 102.0, !dark, accent_rgb, dark);
            draw_tilted_sleeve(
                &mut buf,
                w,
                h,
                134.0,
                138.0,
                104.0,
                14.0,
                -6.0_f32.to_radians(),
                SleeveFill::TrackRings(accent_rgb),
                dark,
            );
        }
        HeroDeckVariant::LocalFallback{dark}=>{
            draw_vinyl_disc(&mut buf,w,h,232.,138.,102.,!dark,0x2563eb,dark);
            draw_tilted_sleeve(&mut buf,w,h,134.,138.,104.,8.,-6_f32.to_radians(),
                if dark{SleeveFill::CharcoalMatte}else{SleeveFill::PaperMatte},dark);
        }
        HeroDeckVariant::EmptyOnlineSleeve { dark } => {
            draw_tilted_sleeve(
                &mut buf,
                w,
                h,
                122.0,
                142.0,
                96.0,
                12.0,
                -7.5_f32.to_radians(),
                SleeveFill::DarkMatte,
                dark,
            );
            draw_vinyl_disc(&mut buf, w, h, 224.0, 134.0, 106.0, false, 0x2563eb, dark);
        }
        HeroDeckVariant::WorkshopDarkSleeve { dark } => {
            draw_vinyl_disc(&mut buf, w, h, 236.0, 138.0, 96.0, false, 0x2563eb, dark);
            draw_tilted_sleeve(
                &mut buf,
                w,
                h,
                144.0,
                138.0,
                100.0,
                14.0,
                -6.0_f32.to_radians(),
                SleeveFill::CharcoalMatte,
                dark,
            );
        }
        HeroDeckVariant::ObsidianDarkVinyl { accent_rgb } => {
            draw_vinyl_disc(&mut buf, w, h, 234.0, 138.0, 100.0, true, accent_rgb, true);
            draw_tilted_sleeve(
                &mut buf,
                w,
                h,
                132.0,
                138.0,
                102.0,
                14.0,
                -6.0_f32.to_radians(),
                SleeveFill::ObsidianEditorial(accent_rgb),
                true,
            );
        }
    }

    encode_rgba_png(&buf, w as u32, h as u32)
}

#[derive(Clone, Copy)]
enum SleeveFill {
    PaperMatte,
    TrackRings(u32),
    DarkMatte,
    CharcoalMatte,
    ObsidianEditorial(u32),
}

#[allow(clippy::too_many_arguments)]
fn draw_vinyl_disc(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    radius: f32,
    black_vinyl: bool,
    label_rgb: u32,
    dark_bg: bool,
) {
    let lr = ((label_rgb >> 16) & 0xff) as f32;
    let lg = ((label_rgb >> 8) & 0xff) as f32;
    let lb = (label_rgb & 0xff) as f32;

    for py in 0..h {
        let dy = py as f32 + 0.5 - cy;
        for px in 0..w {
            let dx = px as f32 + 0.5 - cx;
            let dist = dx.hypot(dy);

            // Soft drop shadow / glow around the vinyl
            let sh_dx = dx - 2.0;
            let sh_dy = dy - 6.0;
            let sh_dist = sh_dx.hypot(sh_dy);
            if sh_dist < radius + 24.0 && dist > radius - 1.5 {
                let t = ((sh_dist - radius) / 24.0).clamp(0.0, 1.0);
                let falloff = (1.0 - t) * (1.0 - t);
                let alpha = if dark_bg {
                    if black_vinyl {
                        falloff * 0.45
                    } else {
                        falloff * 0.28
                    }
                } else {
                    falloff * 0.18
                };
                let (sr, sg, sb) = if !black_vinyl && dark_bg {
                    (226.0, 232.0, 240.0)
                } else {
                    (0.0, 0.0, 0.0)
                };
                blend_pixel(buf, (py * w + px) * 4, sr, sg, sb, alpha);
            }

            if dist > radius + 1.2 {
                continue;
            }
            let edge_alpha = (radius + 0.6 - dist).clamp(0.0, 1.0);
            let angle = dy.atan2(dx);
            let diag_sheen = ((angle * 2.0 + 1.1).cos() * 0.5 + 0.5).powi(3);

            let (mut r, mut g, mut b) = if black_vinyl {
                let groove = ((dist * 1.45).sin() * 0.5 + 0.5) * 9.0;
                let base = 18.0 + groove + diag_sheen * 26.0;
                (base, base + 1.0, base + 4.0)
            } else {
                // Crisp ivory-white grooved vinyl matching Electron's `.vinyl-record`
                let groove_wave = (dist * 1.35).sin();
                let groove = if groove_wave > 0.65 { -13.0 } else { 0.0 };
                let radial_shade = ((dist / radius) * 10.0).min(10.0);
                let base = 242.0 - radial_shade + groove + diag_sheen * 11.0;
                (
                    base.clamp(210.0, 255.0),
                    (base + 1.0).clamp(212.0, 255.0),
                    (base + 3.0).clamp(216.0, 255.0),
                )
            };

            // Outer rim bevel
            if dist > radius - 2.2 {
                if black_vinyl {
                    r += 16.0;
                    g += 18.0;
                    b += 24.0;
                } else {
                    r -= 16.0;
                    g -= 15.0;
                    b -= 12.0;
                }
            }

            // Center colored label (33% of vinyl radius)
            let label_r = radius * 0.34;
            if dist < label_r + 0.8 {
                let la = (label_r + 0.4 - dist).clamp(0.0, 1.0);
                let inner_r = label_r * 0.44;
                let (cr, cg, cb) = if dist < inner_r {
                    (
                        (lr + 48.0).min(255.0),
                        (lg + 56.0).min(255.0),
                        (lb + 64.0).min(255.0),
                    )
                } else {
                    (lr, lg, lb)
                };
                r = r * (1.0 - la) + cr * la;
                g = g * (1.0 - la) + cg * la;
                b = b * (1.0 - la) + cb * la;
            }

            // Center spindle hole
            let hole_r = radius * 0.065;
            if dist < hole_r + 0.6 {
                let ha = (hole_r + 0.3 - dist).clamp(0.0, 1.0);
                let (hr, hg, hb) = if dark_bg {
                    (16.0, 19.0, 26.0)
                } else {
                    (226.0, 232.0, 240.0)
                };
                r = r * (1.0 - ha) + hr * ha;
                g = g * (1.0 - ha) + hg * ha;
                b = b * (1.0 - ha) + hb * ha;
            }

            blend_pixel(buf, (py * w + px) * 4, r, g, b, edge_alpha);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tilted_sleeve(
    buf: &mut [u8],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    half: f32,
    corner_r: f32,
    angle_rad: f32,
    fill: SleeveFill,
    dark_bg: bool,
) {
    let cos_a = angle_rad.cos();
    let sin_a = angle_rad.sin();

    // Pre-pass: soft rotated drop shadow
    let sh_cx = cx + 6.0;
    let sh_cy = cy + 10.0;
    for py in 0..h {
        let dy = py as f32 + 0.5 - sh_cy;
        for px in 0..w {
            let dx = px as f32 + 0.5 - sh_cx;
            let lx = dx * cos_a + dy * sin_a;
            let ly = -dx * sin_a + dy * cos_a;
            let sd = sdf_rounded_box(lx, ly, half, half, corner_r);
            if sd < 22.0 {
                let t = ((sd + 4.0) / 26.0).clamp(0.0, 1.0);
                let alpha = (1.0 - t) * (1.0 - t) * if dark_bg { 0.52 } else { 0.24 };
                blend_pixel(buf, (py * w + px) * 4, 2.0, 6.0, 16.0, alpha);
            }
        }
    }

    // Foreground tilted sleeve with analytical anti-aliasing
    for py in 0..h {
        let dy = py as f32 + 0.5 - cy;
        for px in 0..w {
            let dx = px as f32 + 0.5 - cx;
            let lx = dx * cos_a + dy * sin_a;
            let ly = -dx * sin_a + dy * cos_a;
            let sd = sdf_rounded_box(lx, ly, half, half, corner_r);
            if sd > 1.0 {
                continue;
            }
            let cov = (0.5 - sd).clamp(0.0, 1.0);
            let u = ((lx + half) / (2.0 * half)).clamp(0.0, 1.0);
            let v = ((ly + half) / (2.0 * half)).clamp(0.0, 1.0);
            let (mut r, mut g, mut b) = sample_sleeve_fill(fill, u, v);

            // Subtle 1px inner rim highlight matching Electron's glass card border
            if sd > -1.35 {
                let rim = ((sd + 1.35) / 1.35).clamp(0.0, 1.0) * 0.16;
                r = r * (1.0 - rim) + 255.0 * rim;
                g = g * (1.0 - rim) + 255.0 * rim;
                b = b * (1.0 - rim) + 255.0 * rim;
            }

            blend_pixel(buf, (py * w + px) * 4, r, g, b, cov);
        }
    }
}

fn sample_sleeve_fill(fill: SleeveFill, u: f32, v: f32) -> (f32, f32, f32) {
    match fill {
        SleeveFill::TrackRings(hex) => {
            let br = ((hex >> 16) & 0xff) as f32;
            let bg = ((hex >> 8) & 0xff) as f32;
            let bb = (hex & 0xff) as f32;
            // Smooth diagonal base gradient
            let grad = (u * 0.55 + v * 0.45).clamp(0.0, 1.0);
            let mut r = br * (1.08 - grad * 0.28);
            let mut g = bg * (1.08 - grad * 0.28);
            let mut b = bb * (1.08 - grad * 0.24);

            // Crisp concentric disc rings matching twilight cover motif
            let dist = (u - 0.5).hypot(v - 0.5);
            let ring_mix = if dist < 0.085 {
                // Bright center dot
                0.85
            } else if (0.19..=0.315).contains(&dist) {
                // Mid lighter ring
                let edge_in = ((dist - 0.19) / 0.015).clamp(0.0, 1.0);
                let edge_out = ((0.315 - dist) / 0.015).clamp(0.0, 1.0);
                0.38 * edge_in.min(edge_out)
            } else if dist < 0.19 {
                // Inner darker ring
                -0.16
            } else {
                0.0
            };

            if ring_mix > 0.0 {
                let target_r = if dist < 0.085 {
                    248.0
                } else {
                    (br + 125.0).min(255.0)
                };
                let target_g = if dist < 0.085 {
                    250.0
                } else {
                    (bg + 125.0).min(255.0)
                };
                let target_b = if dist < 0.085 {
                    255.0
                } else {
                    (bb + 135.0).min(255.0)
                };
                r = r * (1.0 - ring_mix) + target_r * ring_mix;
                g = g * (1.0 - ring_mix) + target_g * ring_mix;
                b = b * (1.0 - ring_mix) + target_b * ring_mix;
            } else if ring_mix < 0.0 {
                let k = 1.0 + ring_mix;
                r *= k;
                g *= k;
                b *= k;
            }
            (
                r.clamp(0.0, 255.0),
                g.clamp(0.0, 255.0),
                b.clamp(0.0, 255.0),
            )
        }
        SleeveFill::PaperMatte => {let l=245.-(u*0.6+v*0.4)*10.;(l,l,l)}
        SleeveFill::DarkMatte => {
            let t = (u * 0.5 + v * 0.5).clamp(0.0, 1.0);
            let r = 24.0 - t * 6.0;
            let g = 28.0 - t * 7.0;
            let b = 38.0 - t * 8.0;
            (r, g, b)
        }
        SleeveFill::CharcoalMatte => {
            let t = (u * 0.4 + v * 0.6).clamp(0.0, 1.0);
            let r = 42.0 - t * 10.0;
            let g = 45.0 - t * 10.0;
            let b = 52.0 - t * 10.0;
            (r, g, b)
        }
        SleeveFill::ObsidianEditorial(hex) => {
            let br = ((hex >> 16) & 0xff) as f32;
            let bg = ((hex >> 8) & 0xff) as f32;
            let bb = (hex & 0xff) as f32;
            let grad = (u * 0.4 + v * 0.6).clamp(0.0, 1.0);
            let mut r = br * (1.12 - grad * 0.34);
            let mut g = bg * (1.10 - grad * 0.34);
            let mut b = bb * (1.08 - grad * 0.25);

            // Subtle concentric thin editorial arcs matching Obsidian (`23_preset_obsidian.png`)
            let dist = (u - 0.5).hypot(v - 0.5);
            for rad in [0.22_f32, 0.34_f32, 0.45_f32] {
                let ring = (1.0 - ((dist - rad).abs() / 0.008)).clamp(0.0, 1.0);
                if ring > 0.0 {
                    let a = ring * 0.22;
                    r = r * (1.0 - a) + 255.0 * a;
                    g = g * (1.0 - a) + 255.0 * a;
                    b = b * (1.0 - a) + 255.0 * a;
                }
            }
            (
                r.clamp(0.0, 255.0),
                g.clamp(0.0, 255.0),
                b.clamp(0.0, 255.0),
            )
        }
    }
}

#[inline]
fn sdf_rounded_box(x: f32, y: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = x.abs() - (hx - r);
    let qy = y.abs() - (hy - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline]
fn blend_pixel(buf: &mut [u8], idx: usize, sr: f32, sg: f32, sb: f32, sa: f32) {
    if sa <= 0.0005 {
        return;
    }
    let da = buf[idx + 3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0005 {
        return;
    }
    let dr = buf[idx] as f32;
    let dg = buf[idx + 1] as f32;
    let db = buf[idx + 2] as f32;
    let inv = 1.0 / out_a;
    buf[idx] = ((sr * sa + dr * da * (1.0 - sa)) * inv).clamp(0.0, 255.0) as u8;
    buf[idx + 1] = ((sg * sa + dg * da * (1.0 - sa)) * inv).clamp(0.0, 255.0) as u8;
    buf[idx + 2] = ((sb * sa + db * da * (1.0 - sa)) * inv).clamp(0.0, 255.0) as u8;
    buf[idx + 3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
}

/// Pure-Rust RGBA -> PNG encoder using uncompressed RFC 1950/1951 stored blocks.
fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let row_bytes = width as usize * 4;
    let mut raw = Vec::with_capacity(height as usize * (row_bytes + 1));
    for y in 0..height as usize {
        raw.push(0u8); // filter type 0 (None)
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Wrap raw scanlines in zlib stored blocks (max 65535 bytes per block)
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let remaining = raw.len() - offset;
        let block_len = remaining.min(65_535);
        let is_final = offset + block_len >= raw.len();
        zlib.push(if is_final { 0x01 } else { 0x00 });
        let len_u16 = block_len as u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + block_len]);
        offset += block_len;
    }
    let adler = adler32(&raw);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 96);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = crc32_update(0xffff_ffff, chunk_type);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in bytes {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}
