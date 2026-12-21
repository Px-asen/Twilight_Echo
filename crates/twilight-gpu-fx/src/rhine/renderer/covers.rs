//! GPU-resident prints and stable shelf slots. Selected art and grid art can
//! share a library revision without sharing pixels.
use super::*;
use std::{
    hash::{Hash, Hasher},
    sync::Weak,
};

const TILE: u32 = 256;
const SIDE: usize = 8;
const CAPACITY: usize = SIDE * SIDE;
const PAGE: u32 = TILE * SIDE as u32;
const PRINT: u32 = 1024;

#[derive(Debug, Clone)]
pub(super) struct CoverKey(u64, Weak<image::RgbaImage>);
impl From<&CoverBitmap> for CoverKey {
    fn from(cover: &CoverBitmap) -> Self {
        Self(cover.revision, Arc::downgrade(&cover.pixels))
    }
}
impl PartialEq for CoverKey {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 && self.1.ptr_eq(&other.1)
    }
}
impl Eq for CoverKey {}
impl Hash for CoverKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
        self.1.as_ptr().hash(state);
    }
}

#[derive(Default, Debug)]
pub(super) struct Atlas {
    slots: HashMap<CoverKey, usize>,
    pub(super) pages: Vec<Page>,
}
#[derive(Debug)]
pub(super) struct Page {
    pub(super) texture: OffscreenTarget,
    pub(super) instances: Vec<InstanceData>,
}
#[derive(Debug)]
pub(super) struct PrintTextures {
    key: Option<CoverKey>,
    pub(super) ready_since: f32,
    pub(super) actual: Option<OffscreenTarget>,
}

#[derive(Debug)]
pub(super) struct CoverScaler {
    shader: ID3D11PixelShader,
    source: Option<UploadedTexture>,
    vertical: Option<OffscreenTarget>,
    pub(super) jacket: Option<(CoverKey, OffscreenTarget)>,
}
impl CoverScaler {
    pub(super) fn new(device: &ID3D11Device) -> Result<Self> {
        Ok(Self {
            shader: dx11::create_pixel_shader(device, dx11::compiled_shaders::RHINE_COVER_PS)?,
            source: None,
            vertical: None,
            jacket: None,
        })
    }
}

fn target(device: &ID3D11Device, size: u32) -> Result<OffscreenTarget> {
    let mut slot = None;
    OffscreenTarget::ensure(&mut slot, device, size, size, DXGI_FORMAT_R8G8B8A8_UNORM)?;
    Ok(slot.unwrap())
}

impl Dx11ArchiveRenderer {
    fn paint_tile(
        &mut self,
        ctx: &ID3D11DeviceContext,
        cover: &CoverBitmap,
        dst: &OffscreenTarget,
        x: u32,
        y: u32,
        size: u32,
    ) -> Result<()> {
        use bytemuck::Zeroable;
        let (sw, sh) = cover.pixels.dimensions();
        let scale = (size - 2 * (size / 64)) as f32 / sw.max(sh).max(1) as f32;
        let w = ((sw as f32 * scale).round() as u32).max(1);
        let h = ((sh as f32 * scale).round() as u32).max(1);
        let source = UploadedTexture::upload(
            &mut self.scaler.source,
            &self.device,
            ctx,
            sw,
            sh,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            cover.pixels.as_raw(),
            sw * 4,
        )?;
        // Keep one grow-only scratch surface for mixed-aspect albums. Negative
        // Lanczos lobes must survive the intermediate pass without clamping.
        let (bw, bh) = self
            .scaler
            .vertical
            .as_ref()
            .map_or((sw, h), |t| (t.width.max(sw), t.height.max(h)));
        let scratch = OffscreenTarget::ensure(
            &mut self.scaler.vertical,
            &self.device,
            bw,
            bh,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
        )?
        .clone();
        let mut p = Params::zeroed();
        p.optical[0] = 1.;
        p.viewport = [sw as f32, sh as f32, bw as f32, bh as f32];
        p.region = [0., 0., sw as f32, h as f32];
        p.material = p.region;
        self.quad(
            ctx,
            &self.scaler.shader,
            &p,
            &[Some(source)],
            &scratch.rtv,
            bw,
            bh,
            None,
        )?;
        p.optical[0] = 0.;
        p.viewport = [sw as f32, h as f32, dst.width as f32, dst.height as f32];
        p.region = [x as f32, y as f32, size as f32, size as f32];
        p.material = [
            ((size - w) / 2) as f32,
            ((size - h) / 2) as f32,
            w as f32,
            h as f32,
        ];
        self.quad(
            ctx,
            &self.scaler.shader,
            &p,
            &[Some(scratch.srv)],
            &dst.rtv,
            dst.width,
            dst.height,
            None,
        )
    }

    pub(super) fn update_covers(
        &mut self,
        ctx: &ID3D11DeviceContext,
        frame: &ArchiveFrame,
    ) -> Result<()> {
        let mut groups = HashMap::new();
        for instance in frame.instances.iter().filter(|i| i.print_reveal.is_none()) {
            if let Some(cover) = frame
                .default_cover
                .as_ref()
                .or_else(|| frame.covers.get(&instance.album))
            {
                groups.entry(CoverKey::from(cover)).or_insert(cover);
            }
        }
        // Recycle only slots outside this frame. Compact the tail when whole
        // pages fall out of use; ordinary scrolling never shifts adjacent tiles.
        let page_count = groups.len().div_ceil(CAPACITY);
        self.atlas.pages.truncate(page_count);
        while self.atlas.pages.len() < page_count {
            self.atlas.pages.push(Page {
                texture: target(&self.device, PAGE)?,
                instances: Vec::new(),
            });
        }
        for page in &mut self.atlas.pages {
            page.instances.clear();
        }
        let mut used = vec![false; page_count * CAPACITY];
        self.atlas.slots.retain(|key, slot| {
            let keep = *slot < used.len() && groups.contains_key(key);
            if keep {
                used[*slot] = true;
            }
            keep
        });
        let mut free = used
            .iter()
            .enumerate()
            .filter_map(|(n, used)| (!used).then_some(n));
        for (key, cover) in groups {
            if self.atlas.slots.contains_key(&key) {
                continue;
            }
            let index = free.next().expect("one slot per distinct cover");
            let dst = self.atlas.pages[index / CAPACITY].texture.clone();
            self.paint_tile(
                ctx,
                cover,
                &dst,
                (index % SIDE) as u32 * TILE,
                (index % CAPACITY / SIDE) as u32 * TILE,
                TILE,
            )?;
            self.atlas.slots.insert(key, index);
        }
        for instance in frame.instances.iter().filter(|i| i.print_reveal.is_none()) {
            let Some(cover) = frame
                .default_cover
                .as_ref()
                .or_else(|| frame.covers.get(&instance.album))
            else {
                continue;
            };
            let index = self.atlas.slots[&CoverKey::from(cover)];
            let step = 1. / SIDE as f32;
            let uv = [
                (index % SIDE) as f32 * step,
                (index % CAPACITY / SIDE) as f32 * step,
                step,
                step,
            ];
            self.atlas.pages[index / CAPACITY]
                .instances
                .push(InstanceData::from_instance(instance, uv));
        }

        // One jacket per theme, never one duplicate 1024² copy per returning CD.
        if let Some(cover) = &frame.default_cover {
            let key = CoverKey::from(cover);
            if self
                .scaler
                .jacket
                .as_ref()
                .is_none_or(|(old, _)| *old != key)
            {
                let dst = target(&self.device, PRINT)?;
                self.paint_tile(ctx, cover, &dst, 0, 0, PRINT)?;
                self.scaler.jacket = Some((key, dst));
            }
        } else {
            self.scaler.jacket = None;
        }
        self.prints.retain(|album, _| {
            frame
                .instances
                .iter()
                .any(|i| i.print_reveal.is_some() && i.album == *album)
        });
        for instance in frame.instances.iter().filter(|i| i.print_reveal.is_some()) {
            let id = &instance.album;
            let cover = frame
                .selected_covers
                .get(id)
                .or_else(|| frame.covers.get(id));
            let key = cover.map(CoverKey::from);
            // Returning CDs keep their print if the UI evicts it from the high-res LRU.
            if self
                .prints
                .get(id)
                .is_some_and(|p| !instance.selected || p.key == key)
            {
                continue;
            }
            let actual = if let Some(cover) = cover {
                let dst = target(&self.device, PRINT)?;
                self.paint_tile(ctx, cover, &dst, 0, 0, PRINT)?;
                Some(dst)
            } else {
                None
            };
            self.prints.insert(
                id.clone(),
                PrintTextures {
                    key,
                    ready_since: frame.elapsed,
                    actual,
                },
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhine::{ArchiveColumn, ArchiveScene};

    fn renderer(dx: &dx11::Dx11Context) -> Result<Dx11ArchiveRenderer> {
        let asset = CaseAsset {
            materials: vec![],
            meshes: vec![],
            vertex_count: 0,
            triangle_count: 0,
        };
        Dx11ArchiveRenderer::new(&dx.device, Arc::new(asset))
    }

    fn art(w: u32, h: u32) -> CoverBitmap {
        CoverBitmap {
            revision: 7,
            pixels: Arc::new(image::RgbaImage::from_fn(w, h, |x, y| {
                image::Rgba([
                    (x * 13) as u8,
                    (y * 7) as u8,
                    (x + y) as u8,
                    (x * 5 + y * 3) as u8,
                ])
            })),
        }
    }

    #[test]
    fn lanczos_keeps_padding_and_does_not_write_the_neighbor_tile() -> Result<()> {
        let dx = dx11::Dx11Context::new_headless()?;
        let mut renderer = renderer(&dx)?;
        let dst = target(&dx.device, 512)?;
        unsafe {
            dx.context.ClearRenderTargetView(&dst.rtv, &[1.; 4]);
        }
        for cover in [art(256, 256), art(326, 155), art(31, 87)] {
            renderer.paint_tile(&dx.context, &cover, &dst, 256, 256, TILE)?;
            let pixels = dx.readback_rgba(&dst.texture)?;
            let reference = paint_cover(Some(&cover.pixels), TILE);
            for (x, y, expected) in reference.enumerate_pixels() {
                let actual = pixels.get_pixel(256 + x, 256 + y);
                assert!(
                    actual
                        .0
                        .iter()
                        .zip(expected.0)
                        .all(|(a, b)| a.abs_diff(b) <= 1),
                    "({x}, {y}): {actual:?} vs {expected:?}"
                );
            }
            assert_eq!(pixels.get_pixel(255, 330).0, [255; 4]);
            assert_eq!(pixels.get_pixel(330, 255).0, [255; 4]);
        }
        Ok(())
    }

    #[test]
    fn unchanged_tiles_stay_put_and_same_revision_art_is_replaced() -> Result<()> {
        let dx = dx11::Dx11Context::new_headless()?;
        let mut renderer = renderer(&dx)?;
        let mut scene = ArchiveScene::default();
        scene.reduced_motion = true;
        scene.columns.push(ArchiveColumn {
            id: "lane".into(),
            name: "lane".into(),
            albums: (0..66).map(|i| i.to_string()).collect(),
        });
        for id in &scene.columns[0].albums {
            Arc::make_mut(&mut scene.covers).insert(id.clone(), art(16, 16));
        }
        let mut frame = scene.frame(360., 240., 0.);
        renderer.update_covers(&dx.context, &frame)?;
        assert_eq!(renderer.atlas.pages.len(), 2);
        let old = renderer.atlas.slots.clone();
        let removed = CoverKey::from(&frame.covers["4"]);
        let replacement = art(16, 9);
        let new_key = CoverKey::from(&replacement);
        Arc::make_mut(&mut frame.covers).insert("4".into(), replacement);
        renderer.update_covers(&dx.context, &frame)?;
        assert!(!renderer.atlas.slots.contains_key(&removed));
        assert!(renderer.atlas.slots.contains_key(&new_key));
        for (key, index) in old {
            if key != removed {
                assert_eq!(renderer.atlas.slots[&key], index);
            }
        }
        frame.default_cover = Some(art(64, 64));
        renderer.update_covers(&dx.context, &frame)?;
        assert_eq!(renderer.atlas.slots.len(), 1);
        assert_eq!(renderer.atlas.pages.len(), 1);
        Ok(())
    }

    #[test]
    fn still_excludes_reveals_and_invalidates_on_art_camera_or_quality_change() -> Result<()> {
        let dx = dx11::Dx11Context::new_headless()?;
        let mut renderer = renderer(&dx)?;
        let mut scene = ArchiveScene::default();
        scene.reduced_motion = true;
        scene.detail = true;
        scene.display_album = Some("track".into());
        scene.default_cover = Some(art(64, 64));
        scene.quality.shadow_size = 256;
        let mut frame = scene.frame(360., 240., 0.);
        renderer.render_image(&dx.context, &frame, 360, 240)?;
        assert!(renderer.still.is_none());
        frame.elapsed += 0.25;
        let settled = renderer.render_image(&dx.context, &frame, 360, 240)?;
        let cached = renderer.render_image(&dx.context, &frame, 360, 240)?;
        assert_eq!(cached.as_raw(), settled.as_raw());
        let still = renderer.still.as_ref().unwrap();
        let matches = |f: &ArchiveFrame| still.matches(f, &parameters(f, 360, 240, 256), 360, 240);
        assert!(matches(&frame));
        let mut changed = frame.clone();
        changed.camera.aim[0] += 1.;
        assert!(!matches(&changed));
        let mut changed = frame.clone();
        changed.quality.antialias = "smaa".into();
        assert!(!matches(&changed));
        let mut changed = frame.clone();
        changed.default_cover = Some(art(64, 32));
        assert!(!matches(&changed));
        Arc::make_mut(&mut frame.selected_covers).insert("track".into(), art(80, 40));
        assert!(!matches(&frame));
        renderer.render_image(&dx.context, &frame, 360, 240)?;
        assert!(renderer.still.is_none());
        Ok(())
    }
}
