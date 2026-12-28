//! Project the same moving cases used by ArchiveFrame::pick into GPUI's atlas.
use super::{
    asset::CaseAsset,
    scene::{ArchiveFrame, ArchiveTone, CoverBitmap},
};
use crate::portable::texture;
use glam::{Mat4, Vec3, Vec4};
use gpui::{
    Bounds, Corners, CustomGpuSurface, Pixels, RenderImage, Window, fill, point, px, rgb, size,
};
use image::{Rgba, RgbaImage};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

#[derive(Default, Clone, Debug)]
pub struct ArchiveGpuCache(Arc<Mutex<Atlas>>);

#[derive(Debug)]
pub struct ArchiveSurface {
    pub asset: Arc<CaseAsset>,
    pub frame: ArchiveFrame,
    pub cache: ArchiveGpuCache,
}

#[derive(Debug)]
struct Print {
    source: Weak<RgbaImage>,
    revision: u64,
    image: Arc<RenderImage>,
    bytes: usize,
    used: u64,
    ready: f32,
}

#[derive(Default, Debug)]
struct Atlas {
    prints: HashMap<usize, Print>,
    tick: u64,
    bytes: usize,
    shell: Option<(ArchiveTone, Arc<RenderImage>, Arc<RenderImage>)>,
}

impl Atlas {
    fn print(&mut self, cover: &CoverBitmap, elapsed: f32) -> (Arc<RenderImage>, f32) {
        self.tick += 1;
        let id = Arc::as_ptr(&cover.pixels) as usize;
        if let Some(entry) = self.prints.get_mut(&id)
            && entry.revision == cover.revision
            && entry.source.ptr_eq(&Arc::downgrade(&cover.pixels))
        {
            entry.used = self.tick;
            return (entry.image.clone(), entry.ready);
        }
        if let Some(old) = self.prints.remove(&id) {
            self.bytes -= old.bytes;
        }
        let bytes = cover.pixels.as_raw().len();
        while self.bytes + bytes > 96 * 1024 * 1024 || self.prints.len() >= 768 {
            let Some((&key, _)) = self.prints.iter().min_by_key(|(_, entry)| entry.used) else {
                break;
            };
            self.bytes -= self.prints.remove(&key).unwrap().bytes;
        }
        let image = texture((*cover.pixels).clone());
        self.bytes += bytes;
        self.prints.insert(
            id,
            Print {
                source: Arc::downgrade(&cover.pixels),
                revision: cover.revision,
                image: image.clone(),
                bytes,
                used: self.tick,
                ready: elapsed,
            },
        );
        (image, elapsed)
    }

    fn shell(&mut self, tone: ArchiveTone) -> (Arc<RenderImage>, Arc<RenderImage>) {
        if let Some((key, face, edge)) = &self.shell
            && *key == tone
        {
            return (face.clone(), edge.clone());
        }
        let base = match tone {
            ArchiveTone::Day => [183., 178., 170.],
            ArchiveTone::Night => [46., 57., 70.],
            ArchiveTone::Dusk => [134., 151., 159.],
        };
        let tint = |light: f32| {
            let [r, g, b] = base.map(|v| (v + light).clamp(0., 255.) as u8);
            Rgba([r, g, b, 255])
        };
        let face = texture(RgbaImage::from_fn(400, 336, |x, y| {
            let rim = x.min(399 - x).min(y.min(335 - y));
            let relief = match rim {
                0..=1 => -58.,
                2..=3 => 74.,
                4..=6 => -15.,
                _ if x < 53 => {
                    if x % 4 == 0 {
                        -72.
                    } else {
                        -40.
                    }
                }
                _ if x < 59 => 56.,
                _ => 14. - y as f32 * 0.09,
            };
            tint(relief)
        }));
        let edge = texture(RgbaImage::from_fn(16, 8, |x, _| {
            tint(match x {
                0 | 15 => -66.,
                1 | 13 => 65.,
                7..=9 => -55.,
                _ => -19.,
            })
        }));
        self.shell = Some((tone, face.clone(), edge.clone()));
        (face, edge)
    }
}

type Quad = [[f32; 3]; 4];

fn project(matrix: Mat4, viewport: Bounds<Pixels>, points: Quad) -> Quad {
    points.map(|p| {
        let clip = matrix * Vec3::from_array(p).extend(1.);
        [
            viewport.origin.x.as_f32()
                + (0.5 + 0.5 * clip.x / clip.w) * viewport.size.width.as_f32(),
            viewport.origin.y.as_f32()
                + (0.5 - 0.5 * clip.y / clip.w) * viewport.size.height.as_f32(),
            clip.w,
        ]
    })
}

fn draw(w: &mut Window, quad: Quad, image: Arc<RenderImage>, alpha: f32) {
    if alpha <= 0. {
        return;
    }
    let length = |i: usize| px((quad[i][0] - quad[0][0]).hypot(quad[i][1] - quad[0][1]));
    let uv = Bounds::new(point(0., 0.), size(1., 1.));
    w.with_element_opacity(Some(alpha), |w| {
        if let Err(error) = w.paint_projected_image(
            quad,
            size(length(1), length(2)),
            uv,
            Corners::default(),
            image,
            0,
        ) {
            tracing::warn!(%error, "archive texture upload failed");
        }
    });
}

const FACE: Quad = [
    [-1.998, 3.525, 0.07],
    [1.998, 3.525, 0.07],
    [-1.998, 0.175, 0.07],
    [1.998, 0.175, 0.07],
];
const PAPER: Quad = [
    [-1.35, 3.34, 0.027],
    [1.63, 3.34, 0.027],
    [-1.35, 0.36, 0.027],
    [1.63, 0.36, 0.027],
];

impl CustomGpuSurface for ArchiveSurface {
    fn paint_gpui(&self, w: &mut Window, bounds: Bounds<Pixels>, corners: Corners<Pixels>) {
        let f = &self.frame;
        let background = match f.tone {
            ArchiveTone::Day => 0xeae5e1,
            ArchiveTone::Night => 0x07111f,
            ArchiveTone::Dusk => 0xb9c7cc,
        };
        w.paint_quad(fill(bounds, rgb(background)).corner_radii(corners));
        let camera = f
            .camera
            .view_projection(bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let mut cases = Vec::with_capacity(f.visible_cells());
        for instance in f.instances.iter().filter(|i| i.extent > 0.001) {
            let model = instance.model();
            let matrix = camera * model;
            let depth = (matrix * Vec4::new(0., 1.85, 0., 1.)).w;
            if depth <= 0. {
                continue;
            }
            let face = project(matrix, bounds, FACE);
            if face.iter().all(|v| v[0] < bounds.left().as_f32() - 8.)
                || face.iter().all(|v| v[0] > bounds.right().as_f32() + 8.)
                || face.iter().all(|v| v[1] < bounds.top().as_f32() - 8.)
                || face.iter().all(|v| v[1] > bounds.bottom().as_f32() + 8.)
            {
                continue;
            }
            cases.push((depth, instance, matrix, face));
        }
        cases.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut atlas = self.cache.0.lock();
        let (shell, edge) = atlas.shell(f.tone);
        for (_, i, matrix, face) in cases {
            let eye = i
                .model()
                .inverse()
                .transform_point3(Vec3::from_array(f.camera.position));
            let x = 1.998 * eye.x.signum();
            let side = [
                [x, 3.525, -0.07],
                [x, 3.525, 0.07],
                [x, 0.175, -0.07],
                [x, 0.175, 0.07],
            ];
            let top = [
                [-1.998, 3.525, -0.07],
                [-1.998, 3.525, 0.07],
                [1.998, 3.525, -0.07],
                [1.998, 3.525, 0.07],
            ];
            draw(w, project(matrix, bounds, side), edge.clone(), 1.);
            draw(w, project(matrix, bounds, top), edge.clone(), 1.);
            draw(w, face, shell.clone(), 1.);
            let paper = project(matrix, bounds, PAPER);
            let full = i
                .print_reveal
                .and_then(|r| f.selected_covers.get(&i.album).map(|c| (c, r)));
            if let Some(bitmap) = f.cover_for(&i.album) {
                draw(w, paper, atlas.print(bitmap, f.elapsed).0, 1.);
            }
            if let Some((bitmap, reveal)) = full {
                let (image, ready) = atlas.print(bitmap, f.elapsed);
                let ease = |p: f32| {
                    let t = p.clamp(0., 1.);
                    t * t * (3. - 2. * t)
                };
                let alpha = if f.default_cover.is_some() {
                    ease((reveal - 0.04) / 0.58) * ease((f.elapsed - ready) / 0.24)
                } else {
                    1.
                };
                draw(w, paper, image, alpha);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhine::{ArchiveColumn, ArchiveScene};

    #[test]
    fn cover_upload_is_reused_until_revision_or_source_changes() {
        let mut cache = Atlas::default();
        let mut cover = CoverBitmap {
            revision: 8,
            pixels: Arc::new(RgbaImage::from_pixel(2, 2, Rgba([255, 88, 9, 255]))),
        };
        let first = cache.print(&cover, 0.).0;
        assert_eq!(&first.as_bytes(0).unwrap()[..4], &[9, 88, 255, 255]);
        assert!(Arc::ptr_eq(&first, &cache.print(&cover, 1.).0));
        cover.revision += 1;
        assert!(!Arc::ptr_eq(&first, &cache.print(&cover, 2.).0));
        assert_eq!(cache.bytes, 16);
    }

    #[test]
    fn lifted_print_matches_the_click_target_after_navigation() {
        let mut scene = ArchiveScene::default();
        scene.reduced_motion = true;
        scene.detail = true;
        scene.columns = vec![ArchiveColumn {
            id: "a".into(),
            name: "A".into(),
            albums: vec!["a".into(), "b".into()],
        }];
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(800.)));
        for _ in 0..2 {
            let frame = scene.frame(1200., 800., 0.);
            let selected = frame.instances.iter().find(|i| i.selected).unwrap();
            let matrix = frame.camera.view_projection(1200., 800.) * selected.model();
            let p = project(matrix, viewport, PAPER);
            assert_eq!(
                frame.pick(
                    (p[0][0] + p[3][0]) * 0.5,
                    (p[0][1] + p[3][1]) * 0.5,
                    1200.,
                    800.
                ),
                Some(selected.cell)
            );
            scene.navigate(0, 1);
        }
    }
}
