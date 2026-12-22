use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

pub const COLUMN_SPACING: f32 = 4.746;
pub const ROW_SPACING: f32 = 0.62;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArchiveTone {
    #[default]
    Day,
    Night,
    Dusk,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArrayMode {
    #[default]
    Filled,
    Realistic,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RenderQuality {
    pub scale: f32,
    pub pixel_ratio: f32,
    pub antialias: String,
    pub transmission: f32,
    pub anisotropy: u32,
    pub ao_samples: u32,
    pub ao_resolution: f32,
    #[serde(rename = "shadows")]
    pub shadow_size: u32,
    pub depth_of_field: f32,
}
impl Default for RenderQuality {
    fn default() -> Self {
        Self {
            scale: 100.,
            pixel_ratio: 1.5,
            antialias: "off".into(),
            transmission: 1.,
            anisotropy: 16,
            ao_samples: 32,
            ao_resolution: 1.,
            shadow_size: 2048,
            depth_of_field: 100.,
        }
    }
}
#[derive(Clone, Debug)]
pub struct CoverBitmap {
    pub revision: u64,
    pub pixels: Arc<image::RgbaImage>,
}
impl CoverBitmap {
    pub fn thumbnail(&self, size: u32) -> Self {
        Self {
            revision: self.revision,
            pixels: Arc::new(image::imageops::thumbnail(self.pixels.as_ref(), size, size)),
        }
    }
    pub fn load(path: &std::path::Path, revision: u64) -> anyhow::Result<Self> {
        Ok(Self {
            revision,
            pixels: Arc::new(image::open(path)?.to_rgba8()),
        })
    }
}
#[derive(Clone, Debug)]
pub struct ArchiveColumn {
    pub id: String,
    pub name: String,
    pub albums: Vec<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ArchiveCell {
    pub lane: i32,
    pub row: i32,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ArchiveCamera {
    pub position: [f32; 3],
    pub aim: [f32; 3],
    pub span: f32,
    pub fov: f32,
}
impl ArchiveCamera {
    pub fn view_projection(self, width: f32, height: f32) -> Mat4 {
        Mat4::perspective_rh(self.fov.to_radians(), width / height.max(1.), 5., 300.)
            * Mat4::look_at_rh(
                Vec3::from_array(self.position),
                Vec3::from_array(self.aim),
                Vec3::Y,
            )
    }
    pub fn project(self, point: [f32; 3], width: f32, height: f32) -> Option<[f32; 2]> {
        let clip = self.view_projection(width, height) * Vec3::from_array(point).extend(1.);
        (clip.w > 0.).then(|| {
            [
                (clip.x / clip.w * 0.5 + 0.5) * width,
                (0.5 - clip.y / clip.w * 0.5) * height,
            ]
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Instance {
    pub album: String,
    pub cell: ArchiveCell,
    pub position: [f32; 3],
    pub rotation: f32,
    pub yaw: f32,
    pub selected: bool,
    pub print_reveal: Option<f32>,
    pub extent: f32,
}
impl Instance {
    pub(super) fn model(&self) -> Mat4 {
        Mat4::from_translation(Vec3::from_array(self.position))
            * Mat4::from_rotation_y(self.yaw)
            * Mat4::from_rotation_x(self.rotation)
            * Mat4::from_translation(Vec3::new(0., 0.175 * (1. - self.extent), 0.))
            * Mat4::from_scale(Vec3::new(1., self.extent, 1.))
    }
}
#[derive(Clone, Debug)]
pub struct ArchiveOverviewColumn {
    pub lane: i32,
    pub physical_lane: i32,
    pub name: String,
    pub count: usize,
    pub x: f32,
    pub y: f32,
    pub selected: bool,
    pub extent: f32,
    pub copy_clearance: f32,
}
#[derive(Clone, Debug)]
pub struct ArchiveFrame {
    pub camera: ArchiveCamera,
    pub logical_size: [f32; 2],
    pub tone: ArchiveTone,
    pub quality: RenderQuality,
    pub detail: f32,
    pub overview: f32,
    pub overview_columns: Vec<ArchiveOverviewColumn>,
    pub elapsed: f32,
    pub covers: Arc<HashMap<String, CoverBitmap>>,
    pub selected_covers: Arc<HashMap<String, CoverBitmap>>,
    pub default_cover: Option<CoverBitmap>,
    pub(super) light_anchor: Vec3,
    pub(super) light_column: Vec3,
    pub lighting: super::Lighting,
    pub(super) row_column: Vec3,
    pub(super) instances: Arc<[Instance]>,
    pub(super) idle_wave: bool,
}
impl ArchiveFrame {
    pub fn visible_cells(&self) -> usize {
        self.instances.len()
    }
    pub fn visible_albums(&self) -> impl Iterator<Item = &str> {
        self.instances
            .iter()
            .map(|instance| instance.album.as_str())
    }
    pub fn cover_for(&self, album: &str) -> Option<&CoverBitmap> {
        self.covers.get(album).or_else(|| self.default_cover.as_ref())
    }
    /// Raycast the actual authored case bounds in each instance's local space.
    pub fn pick(&self, x: f32, y: f32, width: f32, height: f32) -> Option<ArchiveCell> {
        let inverse = self.camera.view_projection(width, height).inverse();
        let near = inverse.project_point3(Vec3::new(x / width * 2. - 1., 1. - y / height * 2., 0.));
        let far = inverse.project_point3(Vec3::new(x / width * 2. - 1., 1. - y / height * 2., 1.));
        let direction = (far - near).normalize();
        self.instances
            .iter()
            .filter(|instance| instance.extent >= 0.12)
            .filter_map(|instance| {
                let inverse = instance.model().inverse();
                let origin = inverse.transform_point3(near);
                let direction = inverse.transform_vector3(direction);
                let min = Vec3::new(-1.998, 0.175, -0.07);
                let max = Vec3::new(1.998, 3.525, 0.07);
                let mut enter = 0.0f32;
                let mut exit = f32::INFINITY;
                for axis in 0..3 {
                    if direction[axis].abs() < 1e-7 {
                        if origin[axis] < min[axis] || origin[axis] > max[axis] {
                            return None;
                        }
                    } else {
                        let a = (min[axis] - origin[axis]) / direction[axis];
                        let b = (max[axis] - origin[axis]) / direction[axis];
                        enter = enter.max(a.min(b));
                        exit = exit.min(a.max(b));
                    }
                }
                (enter <= exit && exit >= 0.).then_some((enter, instance.cell))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, cell)| cell)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Spring {
    pub(super) value: f32,
    pub(super) velocity: f32,
}
#[derive(Clone, Copy, Debug, Default)]
struct Placement {
    value: f32,
    velocity: f32,
    acceleration: f32,
    target: f32,
    elapsed: f32,
    coefficients: [f32; 6],
}
impl Placement {
    fn step(&mut self, target: f32, dt: f32, reduced: bool) {
        const DURATION: f32 = 1.45 / 1.05;
        if reduced {
            self.value = target;
            self.target = target;
            self.velocity = 0.;
            self.acceleration = 0.;
            self.elapsed = DURATION;
            return;
        }
        if self.target != target {
            self.target = target;
            self.elapsed = 0.;
            let t = DURATION;
            let d = target - self.value - self.velocity * t - self.acceleration * t * t / 2.;
            let v = -self.velocity - self.acceleration * t;
            let a = -self.acceleration;
            self.coefficients = [
                self.value,
                self.velocity,
                self.acceleration / 2.,
                (10. * d - 4. * v * t + a * t * t / 2.) / t.powi(3),
                (-15. * d + 7. * v * t - a * t * t) / t.powi(4),
                (6. * d - 3. * v * t + a * t * t / 2.) / t.powi(5),
            ];
        }
        self.elapsed = (self.elapsed + dt.max(0.)).min(DURATION);
        if self.elapsed >= DURATION {
            self.value = self.target;
            self.velocity = 0.;
            self.acceleration = 0.;
            return;
        }
        let [a, b, c, d, e, f] = self.coefficients;
        let t = self.elapsed;
        self.value = a + b * t + c * t * t + d * t.powi(3) + e * t.powi(4) + f * t.powi(5);
        self.velocity = b + 2. * c * t + 3. * d * t * t + 4. * e * t.powi(3) + 5. * f * t.powi(4);
        self.acceleration = 2. * c + 6. * d * t + 12. * e * t * t + 20. * f * t.powi(3);
    }
}
impl Spring {
    pub(super) fn step(&mut self, target: f32, rate: f32, dt: f32, reduced: bool) {
        if reduced {
            self.value = target;
            self.velocity = 0.;
            return;
        }
        let delta = self.value - target;
        let impulse = self.velocity + rate * delta;
        let decay = (-rate * dt).exp();
        self.value = target + (delta + impulse * dt) * decay;
        self.velocity = (self.velocity - rate * impulse * dt) * decay;
    }
}
/// One owner for the rail, camera and extraction; album and lyric reading use
/// the same detail progress. Input may retarget any spring while it is moving.
pub struct ArchiveScene {
    pub columns: Vec<ArchiveColumn>,
    pub selected: ArchiveCell,
    pub tone: ArchiveTone,
    pub array: ArrayMode,
    pub quality: RenderQuality,
    pub detail: bool,
    pub lyrics: bool,
    pub overview: bool,
    pub reduced_motion: bool,
    pub motion_speed: f32,
    pub lighting: super::Lighting,
    pub covers: Arc<HashMap<String, CoverBitmap>>,
    pub selected_covers: Arc<HashMap<String, CoverBitmap>>,
    pub default_cover: Option<CoverBitmap>,
    pub display_album: Option<String>,
    pub inspection_rotation: f32,
    /// Seconds into the separately gated 5.2-second authored shelf entrance.
    pub intro: Option<f32>,
    column: Spring,
    row: Spring,
    extraction: Placement,
    overview_motion: Spring,
    overview_copies: HashMap<i32, i32>,
    camera: Option<ArchiveCamera>,
    elapsed: f32,
    rotation: Spring,
    transfers: super::transfers::Transfers,
    light_follow: Option<([Spring; 3], [Spring; 3])>,
    row_follow: Option<[super::lighting::RibbonMotion; 2]>,
    row_basis: Option<(f32, i32, bool)>,
    row_intro: bool,
}
impl Default for ArchiveScene {
    fn default() -> Self {
        Self {
            columns: Vec::new(),
            selected: ArchiveCell { lane: 0, row: 12 },
            tone: ArchiveTone::Day,
            array: ArrayMode::Filled,
            quality: RenderQuality::default(),
            detail: false,
            lyrics: false,
            overview: false,
            reduced_motion: false,
            motion_speed: 1.,
            lighting: super::Lighting::baseline(),
            covers: Arc::new(HashMap::new()),
            selected_covers: Arc::new(HashMap::new()),
            default_cover: None,
            display_album: None,
            inspection_rotation: 0.,
            intro: None,
            column: Spring::default(),
            row: Spring {
                value: 12.,
                velocity: 0.,
            },
            extraction: Placement::default(),
            overview_motion: Spring::default(),
            overview_copies: HashMap::new(),
            camera: None,
            elapsed: 0.,
            rotation: Spring::default(),
            transfers: Default::default(),
            light_follow: None,
            row_follow: None,
            row_basis: None,
            row_intro: false,
        }
    }
}
impl ArchiveScene {
    pub fn album_at(&self, cell: ArchiveCell) -> Option<&str> {
        if self.columns.is_empty() {
            return None;
        }
        if self.array == ArrayMode::Realistic
            && (cell.lane < 0 || cell.lane as usize >= self.columns.len())
        {
            return None;
        }
        let col = &self.columns[cell.lane.rem_euclid(self.columns.len() as i32) as usize];
        if col.albums.is_empty() {
            return None;
        }
        let row = cell.row - 12;
        if self.array == ArrayMode::Realistic && (row < 0 || row as usize >= col.albums.len()) {
            return None;
        }
        Some(&col.albums[row.rem_euclid(col.albums.len() as i32) as usize])
    }
    pub fn select_album(&mut self, id: &str) -> bool {
        for (lane, column) in self.columns.iter().enumerate() {
            if let Some(row) = column.albums.iter().position(|a| a == id) {
                self.selected = ArchiveCell {
                    lane: lane as i32,
                    row: row as i32 + 12,
                };
                return true;
            }
        }
        false
    }
    pub fn navigate(&mut self, lane: i32, row: i32) {
        let next = ArchiveCell {
            lane: self.selected.lane + lane,
            row: self.selected.row + row,
        };
        if self.album_at(next).is_some() {
            self.selected = next;
        }
    }
    pub fn browsing_row(&self, lane: i32) -> f32 {
        if self.array != ArrayMode::Realistic {
            return self.row.value;
        }
        let Some(column) = self.columns.get(lane as usize) else {
            return 12.;
        };
        let midpoint = 12. + (column.albums.len() as f32 - 1.) / 2.;
        if lane == self.selected.lane {
            lerp(
                self.row.value,
                midpoint,
                self.overview_motion.value.clamp(0., 1.),
            )
        } else {
            midpoint
        }
    }
    pub fn select_column(&mut self, lane: i32, row: i32) {
        let Some(column) = self.columns.get(lane as usize) else {
            return;
        };
        if column.albums.is_empty() {
            return;
        }
        let count = self.columns.len() as i32;
        self.selected = ArchiveCell {
            lane: if self.array == ArrayMode::Realistic {
                lane
            } else {
                lane + js_round((self.column.value - lane as f32) / count as f32) * count
            },
            row: if self.array == ArrayMode::Realistic {
                row.clamp(12, 11 + column.albums.len() as i32)
            } else {
                row
            },
        };
    }
    pub fn reset_returning_discs(&mut self) {
        self.transfers.reset();
    }
    pub fn reset_overview(&mut self) {
        self.overview_copies.clear();
    }
    pub fn highest_returning_lift(&self) -> f32 {
        self.transfers.highest_return()
    }
    pub fn returning_discs(&self) -> usize {
        self.transfers.returning_count()
    }
    pub fn handoff_settled(&self) -> bool {
        !self.transfers.moving()
    }
    pub fn frame(&mut self, width: f32, height: f32, dt: f32) -> ArchiveFrame {
        self.elapsed += dt.max(0.);
        let dt = dt.clamp(0., 0.1) * self.motion_speed.clamp(0.25, 3.);
        // Ordinary browsing is deliberately slower. Keep the inspection camera
        // placed while both rails and discs follow the detail switch's rate.
        let changing = self.transfers.changing_cell(self.selected);
        let rail_rate = if self.detail && (changing || self.transfers.moving()) {
            9.
        } else {
            3.7
        };
        if changing {
            self.rotation = Spring::default();
        }
        self.column.step(
            self.selected.lane as f32,
            rail_rate,
            dt,
            self.reduced_motion,
        );
        self.row
            .step(self.selected.row as f32, rail_rate, dt, self.reduced_motion);
        self.extraction
            .step(if self.detail { 1. } else { 0. }, dt, self.reduced_motion);
        self.overview_motion.step(
            if self.overview { 1. } else { 0. },
            6.5,
            dt,
            self.reduced_motion,
        );
        let detail = self.extraction.value.clamp(0., 1.);
        self.rotation.step(
            if self.detail {
                self.inspection_rotation.clamp(-0.8, 0.8)
            } else {
                0.
            },
            9.,
            dt,
            self.reduced_motion,
        );
        let overview = self.overview_motion.value.clamp(0., 1.);
        let owner = self
            .display_album
            .as_deref()
            .or_else(|| self.album_at(self.selected))
            .map(str::to_owned);
        if let Some(album) = owner {
            self.transfers.step(
                self.selected,
                &album,
                lerp(0.9, 3.47, detail) * (1. - overview),
                self.rotation.value,
                dt,
                self.reduced_motion,
                self.detail,
            );
        } else {
            self.transfers.reset();
        }
        let camera_target = self
            .intro
            .map(|t| intro_camera(width, height, t))
            .unwrap_or_else(|| camera(width, height, detail, overview, self.lyrics));
        let camera = if let Some(old) = self
            .camera
            .filter(|_| !self.reduced_motion && self.intro.is_none())
        {
            let t = 1. - (-9. * dt).exp();
            let position =
                Vec3::from_array(old.position).lerp(Vec3::from_array(camera_target.position), t);
            let aim = Vec3::from_array(old.aim).lerp(Vec3::from_array(camera_target.aim), t);
            let span = lerp(old.span, camera_target.span, t);
            ArchiveCamera {
                position: position.to_array(),
                aim: aim.to_array(),
                span,
                fov: (2. * (span / (2. * position.distance(aim))).atan()).to_degrees(),
            }
        } else {
            camera_target
        };
        self.camera = Some(camera);
        let center_lane = self.column.value.round() as i32;
        let center_row = self.row.value.round() as i32;
        let mut instances = Vec::with_capacity(612);
        for lane in center_lane - 4..=center_lane + 4 {
            if self.columns.is_empty() {
                break;
            }
            let column_count = self.columns[lane.rem_euclid(self.columns.len() as i32) as usize]
                .albums
                .len();
            let midpoint = 12. + (column_count as f32 - 1.) / 2.;
            let row_center = if self.array == ArrayMode::Realistic {
                if lane == self.selected.lane {
                    lerp(self.row.value, midpoint, overview)
                } else {
                    midpoint
                }
            } else {
                self.row.value
            };
            let pool_center = if self.array == ArrayMode::Realistic {
                row_center.round() as i32
            } else {
                center_row
            };
            for row in pool_center - 34..pool_center + 34 {
                let cell = ArchiveCell { lane, row };
                let Some(album) = self.album_at(cell) else {
                    continue;
                };
                let selected = cell == self.selected;
                let field = |r: f32| {
                    let activity = if self.array == ArrayMode::Realistic {
                        if lane == self.selected.lane { 1. } else { 0. }
                    } else {
                        column_strength(lane as f32 - self.column.value)
                    };
                    let resting = settling_wave(r - row_center) * activity
                        + if self.reduced_motion || detail > 0.01 {
                            0.
                        } else {
                            idle_wave(r, lane as f32, self.elapsed)
                        };
                    if let Some(t) = self.intro {
                        let f = 1. + t * 25. + (lane - self.selected.lane) as f32 * 4.;
                        lerp(
                            intro_wave(r - self.row.value, f),
                            resting,
                            smooth((f - 76.) / 28.),
                        )
                    } else {
                        resting
                    }
                };
                let display = if selected {
                    self.display_album.as_deref().unwrap_or(album)
                } else {
                    album
                };
                let pose = self.transfers.pose(cell, display);
                let lift = if selected && self.intro.is_some() {
                    0.9 * smooth((1. + self.intro.unwrap() * 25. - 89.) / 31.)
                } else {
                    pose.map_or(0., |p| p.0)
                };
                instances.push(Instance {
                    album: display.to_owned(),
                    cell,
                    position: [
                        (lane as f32 - self.column.value) * COLUMN_SPACING,
                        -4.6 + field(row as f32) + lift,
                        (row as f32 - row_center) * ROW_SPACING - 2.17,
                    ],
                    rotation: (field(row as f32 + 0.5) - field(row as f32 - 0.5))
                        * 0.024
                        * (1. - detail),
                    yaw: pose.map_or(0., |p| p.1),
                    selected,
                    print_reveal: pose.map(|_| ((lift - 0.9) / (3.47 - 0.9)).clamp(0., 1.)),
                    extent: if self.array == ArrayMode::Filled {
                        overview_extent(lane as f32, self.column.value, overview)
                    } else {
                        1.
                    },
                });
            }
        }
        if instances.is_empty() {
            if let Some(album) = &self.display_album {
                instances.push(Instance {
                    album: album.clone(),
                    cell: self.selected,
                    position: [
                        0.,
                        -4.6 + settling_wave(0.) + lerp(0.9, 3.47, detail),
                        -2.17,
                    ],
                    rotation: 0.,
                    yaw: self.rotation.value,
                    selected: true,
                    print_reveal: Some(detail),
                    extent: 1.,
                });
            }
        }
        let mut overview_columns = Vec::new();
        let count = self.columns.len() as i32;
        for lane in 0..count {
            let column = &self.columns[lane as usize];
            if column.albums.is_empty() {
                continue;
            }
            let nearest = if self.array == ArrayMode::Realistic {
                lane
            } else {
                lane + js_round((self.column.value - lane as f32) / count as f32) * count
            };
            let previous = self.overview_copies.get(&lane).copied();
            let physical = previous
                .filter(|previous| {
                    self.array == ArrayMode::Filled
                        && (*previous as f32 - self.column.value).abs()
                            - (nearest as f32 - self.column.value).abs()
                            <= 0.3 + 1e-6
                })
                .unwrap_or(nearest);
            self.overview_copies.insert(lane, physical);
            if (physical as f32 - self.column.value).abs() > 4.5 {
                continue;
            }
            let row_center = self.browsing_row(lane);
            let anchor = if self.array == ArrayMode::Realistic {
                row_center.clamp(12., 11. + column.albums.len() as f32)
            } else {
                row_center
            };
            let extent = if self.array == ArrayMode::Filled {
                overview_extent(physical as f32, self.column.value, overview)
            } else {
                1.
            };
            if let Some([x, y]) = camera.project(
                [
                    (physical as f32 - self.column.value) * COLUMN_SPACING,
                    -4.6 + 0.175 + (3.35 + 0.65) * extent,
                    (anchor - row_center) * ROW_SPACING - 2.17,
                ],
                width,
                height,
            ) {
                overview_columns.push(ArchiveOverviewColumn {
                    lane,
                    physical_lane: physical,
                    name: column.name.clone(),
                    count: column.albums.len(),
                    x,
                    y,
                    selected: self.selected.lane.rem_euclid(count) == lane,
                    extent,
                    copy_clearance: if self.array == ArrayMode::Filled {
                        count as f32 / 2. + 0.15 - (physical as f32 - self.column.value).abs()
                    } else {
                        f32::INFINITY
                    },
                });
            }
        }
        // The original key follows the model and its current print column with
        // two independent critically damped vectors. Snapping the light cone to
        // the incoming CD darkens the outgoing print in the middle of a switch.
        let selected = instances.iter().find(|i| i.selected);
        let origin = selected.map_or(Vec3::new(0., -1.58, -2.17), |i| {
            Vec3::from_array(i.position)
        });
        let rotation = selected.map_or(Mat4::IDENTITY, |i| {
            Mat4::from_rotation_y(i.yaw) * Mat4::from_rotation_x(i.rotation)
        });
        let aim = origin + rotation.transform_vector3(Vec3::new(-1.858, 2.252, 0.));
        let snap = self.light_follow.is_none() || self.reduced_motion || self.intro.is_some();
        let (anchor, column) = self.light_follow.get_or_insert_with(Default::default);
        for i in 0..3 {
            anchor[i].step(aim[i], 5., dt, snap);
            column[i].step(origin[i], 5., dt, snap);
        }
        let ribbon_snap = self.row_follow.is_none() || self.reduced_motion || self.row_intro;
        let ribbon = self.row_follow.get_or_insert_with(Default::default);
        let independent = self.array == ArrayMode::Realistic;
        let basis = origin.z - self.selected.row as f32 * ROW_SPACING;
        if !ribbon_snap && let Some((previous, lane, was_independent)) = self.row_basis {
            if independent != was_independent || (independent && lane != self.selected.lane) {
                ribbon[0].value += (previous - basis) / ROW_SPACING;
            }
        }
        ribbon[0].step(
            self.selected.row as f32,
            dt,
            self.lighting.transition_duration,
            ribbon_snap,
        );
        ribbon[1].step(
            self.selected.lane as f32,
            dt,
            self.lighting.transition_duration,
            ribbon_snap,
        );
        if let Some(time) = self.intro.filter(|_| !self.reduced_motion) {
            let f = 1. + time * 25.;
            let forward = ((f - 24.) * 1.2).max(-26.);
            let returning = lerp(31., 0., smooth((f - 44.) / 40.));
            ribbon[0].value = self.selected.row as f32
                + lerp(forward, returning, smooth((f - 35.) / 12.))
                    * (1. - smooth((f - 76.) / 28.));
        }
        self.row_basis = Some((basis, self.selected.lane, independent));
        self.row_intro = self.intro.is_some() && !self.reduced_motion;
        let row_column = origin
            + Vec3::new(
                (ribbon[1].value - self.selected.lane as f32) * COLUMN_SPACING,
                0.,
                (ribbon[0].value - self.selected.row as f32) * ROW_SPACING,
            );
        ArchiveFrame {
            light_anchor: Vec3::from_array(anchor.map(|s| s.value)),
            light_column: Vec3::from_array(column.map(|s| s.value)),
            lighting: self.lighting.clone(),
            row_column,
            camera,
            logical_size: [width, height],
            tone: self.tone,
            quality: self.quality.clone(),
            detail,
            overview,
            overview_columns,
            elapsed: self.elapsed,
            covers: self.covers.clone(),
            selected_covers: self.selected_covers.clone(),
            default_cover: self.default_cover.clone(),
            instances: instances.into(),
            idle_wave: !self.reduced_motion && detail <= 0.01,
        }
    }
}
// Original Math.round chooses the positive neighbor at a repeated-column midpoint.
fn js_round(value: f32) -> i32 {
    (value + 0.5).floor() as i32
}
fn overview_extent(lane: f32, center: f32, overview: f32) -> f32 {
    fn smoother(value: f32) -> f32 {
        let t = value.clamp(0., 1.);
        t * t * t * (t * (t * 6. - 15.) + 10.)
    }
    1. - smoother(overview / 0.65) * (1. - smoother(4.5 - (lane - center).abs()))
}
fn track(frame: f32, keys: &[(f32, f32)]) -> f32 {
    if frame <= keys[0].0 {
        return keys[0].1;
    }
    for pair in keys.windows(2) {
        if frame <= pair[1].0 {
            return lerp(
                pair[0].1,
                pair[1].1,
                smooth((frame - pair[0].0) / (pair[1].0 - pair[0].0)),
            );
        }
    }
    keys.last().unwrap().1
}
fn intro_camera(width: f32, height: f32, time: f32) -> ArchiveCamera {
    let f = 1. + time * 25.;
    let yaw = track(f, &[(1., 89.), (44., 85.), (80., 59.)]).to_radians();
    let elevation = track(f, &[(1., 36.), (45., 40.), (80., 25.)]).to_radians();
    let mut span = track(f, &[(1., 10.8), (44., 10.3), (80., 7.33)]);
    let aspect = width / height.max(1.);
    span = if aspect < 1.05 {
        span.max(8.4 / aspect)
    } else {
        span.max(span * (16. / 9.) / aspect)
    };
    let distance = track(f, &[(1., 38.), (44., 42.), (88., 140.)]);
    let mut aim = Vec3::new(
        -1.091,
        track(f, &[(1., -2.55), (44., -1.7), (112., -0.045)]),
        track(
            f,
            &[(1., 22.), (15., 2.), (32., 4.), (76., 2.), (112., 0.481)],
        ),
    );
    let resting = camera(width, height, 0., 0., false);
    aim = aim.lerp(Vec3::from_array(resting.aim), smooth((f - 76.) / 36.));
    let direction = Vec3::new(
        -yaw.sin() * elevation.cos(),
        elevation.sin(),
        yaw.cos() * elevation.cos(),
    );
    ArchiveCamera {
        position: (aim + direction * distance).to_array(),
        aim: aim.to_array(),
        span,
        fov: (2. * (span / (2. * distance)).atan()).to_degrees(),
    }
}
fn intro_wave(row: f32, f: f32) -> f32 {
    let bell = |x: f32, w: f32| (-0.5 * (x / w).powi(2)).exp();
    let forward = (f - 24.) * 1.2;
    let forward_gain = smooth((f - 10.) / 9.) * (1. - smooth((f - 29.) / 14.));
    let returning = lerp(31., 0., smooth((f - 44.) / 40.));
    let return_gain = 0.76 * smooth((f - 43.) / 10.) * (1. - smooth((f - 69.) / 20.));
    (2.2 * bell(row - forward, 5.) - 0.3 * bell(row - forward + 7., 4.4)) * forward_gain
        + (2.2 * bell(row - returning, 5.) - 0.3 * bell(row - returning - 7., 4.4)) * return_gain
}
pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * t * (t * (t * 6. - 15.) + 10.)
}
fn settling_wave(distance: f32) -> f32 {
    let age = 26.56 - 25.05 - distance.abs() * 0.065;
    let envelope = (2.15 - 0.17 * ((distance * distance + 1.).sqrt() - 1.)).max(-0.42);
    let ring = if age > 0. {
        (age * 5.1).sin() * (-age * 1.3).exp()
    } else {
        0.
    };
    envelope * (smooth(age / 0.62) + 0.18 * ring * smooth(age / 0.16))
}
fn column_strength(distance: f32) -> f32 {
    0.25 + 0.75 * (-0.5 * (distance / 0.55).powi(2)).exp()
}
fn idle_wave(row: f32, lane: f32, time: f32) -> f32 {
    0.075 * (time * std::f32::consts::TAU / 8. + row * 0.3 - lane * 0.45).sin()
        + 0.027 * (time * std::f32::consts::TAU / 13. - row * 0.17 + lane * 0.3).sin()
}
fn camera(width: f32, height: f32, detail: f32, overview: f32, lyrics: bool) -> ArchiveCamera {
    let aspect = width.max(1.) / height.max(1.);
    let portrait = aspect < 1.05;
    let compact = portrait || width < 1100.;
    let base = lerp(7.33, 5.9, detail);
    let portrait_detail = (6.3 / aspect).max(3.7 * height / (0.54 * height - 156.).max(100.));
    let mut span = if portrait {
        base.max(lerp(8.4 / aspect, portrait_detail, detail))
    } else {
        base.max(base * (16. / 9.) / aspect)
    };
    if portrait && lyrics {
        span = lerp(span, span.max(18.5), detail);
    }
    let yaw = lerp(59., 8., detail).to_radians();
    let elevation = lerp(25., 20., detail).to_radians();
    let mut direction = Vec3::new(
        -yaw.sin() * elevation.cos(),
        elevation.sin(),
        yaw.cos() * elevation.cos(),
    );
    let right = Vec3::Y.cross(direction).normalize();
    let up = direction.cross(right).normalize();
    let mut aim = Vec3::new(-1.091, -0.045, 0.481);
    if portrait {
        aim = Vec3::new(0., -4.6 + settling_wave(0.) + 0.4 + 1.85, -2.17)
            + up * ((0.36 - 0.5) * span);
    } else {
        let wide = smooth((aspect - 16. / 9.) / (21. / 9. - 16. / 9.));
        aim += right * (0.035 * wide * span * aspect) + up * ((0.08 + 0.02 * wide) * span);
    }
    let detail_x = if portrait {
        0.5
    } else if lyrics {
        0.21
    } else {
        0.25
    };
    let detail_y = if portrait && lyrics {
        0.205
    } else if portrait {
        0.27 + 34. / height
    } else if compact {
        0.49
    } else {
        560. / 1080.
    };
    let detail_aim = Vec3::new(0., -4.6 + settling_wave(0.) + 3.47 + 1.85, -2.17)
        + right * ((0.5 - detail_x) * span * aspect)
        + up * ((detail_y - 0.5) * span);
    aim = aim.lerp(detail_aim, detail);
    let oy = 28_f32.to_radians();
    let oe = 43_f32.to_radians();
    direction = direction
        .lerp(
            Vec3::new(-oy.sin() * oe.cos(), oe.sin(), oy.cos() * oe.cos()),
            overview,
        )
        .normalize();
    aim = aim.lerp(Vec3::new(COLUMN_SPACING, -1.8, -1.5), overview);
    span = lerp(span, 16.8_f32.max(18.5 / aspect), overview);
    let distance = lerp(lerp(140., 72., detail), 172., overview);
    ArchiveCamera {
        position: (aim + direction * distance).to_array(),
        aim: aim.to_array(),
        span,
        fov: (2. * (span / (2. * distance)).atan()).to_degrees(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_light_keeps_momentum_and_reduced_motion_snaps_to_the_new_disc() {
        let mut scene = ArchiveScene::default();
        scene.columns = vec![ArchiveColumn {
            id: "g".into(),
            name: "Ambient".into(),
            albums: vec!["a".into(), "b".into()],
        }];
        scene.detail = true;
        scene.reduced_motion = true;
        let before = scene.frame(1440., 960., 0.);
        scene.reduced_motion = false;
        scene.navigate(0, 1);
        let switch = scene.frame(1440., 960., 0.05);
        let target = Vec3::from_array(
            switch
                .instances
                .iter()
                .find(|i| i.selected)
                .unwrap()
                .position,
        );
        assert!(
            (switch.light_column - before.light_column).length()
                < (target - before.light_column).length() * 0.1
        );
        assert!((switch.light_column - target).length() > 0.5);
        scene.reduced_motion = true;
        let reduced = scene.frame(1440., 960., 0.);
        let selected = reduced.instances.iter().find(|i| i.selected).unwrap();
        assert_eq!(reduced.light_column, Vec3::from_array(selected.position));
    }
    #[test]
    fn original_long_lens_camera_and_portrait_anchor() {
        let browse = camera(1440., 960., 0., 0., false);
        for (actual, expected) in browse
            .position
            .into_iter()
            .zip([-109.5993, 59.7514, 65.6793])
        {
            assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
        }
        assert!((browse.fov - 3.5542297).abs() < 0.001);
        let detail = camera(1440., 960., 1., 0., false);
        let selected = [0., -4.6 + settling_wave(0.) + 3.47 + 1.85, -2.17];
        let projected = detail.project(selected, 1440., 960.).unwrap();
        assert!((projected[0] - 360.).abs() < 0.01);
        let portrait = camera(390., 844., 1., 0., true);
        let projected = portrait.project(selected, 390., 844.).unwrap();
        assert!((projected[0] - 195.).abs() < 0.01);
        assert!((projected[1] - 844. * 0.205).abs() < 0.01);
    }
    #[test]
    fn repeated_overview_midpoint_keeps_the_original_positive_copy() {
        for (value, expected) in [(-2.5, -2), (-1.5, -1), (-0.5, 0), (0.5, 1), (1.5, 2)] {
            assert_eq!(js_round(value), expected);
        }
        let mut scene = ArchiveScene::default();
        scene.reduced_motion = true;
        scene.overview = true;
        scene.columns = (0..4)
            .map(|lane| ArchiveColumn {
                id: lane.to_string(),
                name: lane.to_string(),
                albums: vec![format!("album-{lane}")],
            })
            .collect();
        let frame = scene.frame(1440., 960., 0.);
        assert_eq!(
            frame
                .overview_columns
                .iter()
                .find(|c| c.lane == 2)
                .unwrap()
                .physical_lane,
            2
        );
        scene.select_column(2, 12);
        assert_eq!(scene.selected.lane, 2);
    }
    #[test]
    fn realistic_overview_contains_unique_real_albums_and_filled_wraps() {
        let mut scene = ArchiveScene::default();
        scene.reduced_motion = true;
        scene.array = ArrayMode::Realistic;
        scene.overview = true;
        scene.columns = (0..4)
            .map(|lane| ArchiveColumn {
                id: lane.to_string(),
                name: lane.to_string(),
                albums: (0..250).map(|row| format!("{lane}-{row}")).collect(),
            })
            .collect();
        let frame = scene.frame(1440., 960., 0.);
        let ids = frame
            .instances
            .iter()
            .map(|i| &i.album)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(frame.visible_cells(), 272);
        assert_eq!(ids.len(), 272);
        assert!(scene.album_at(ArchiveCell { lane: -1, row: 12 }).is_none());
        scene.array = ArrayMode::Filled;
        scene.overview = false;
        assert_eq!(scene.frame(1440., 960., 0.).visible_cells(), 612);
        assert_eq!(
            scene.album_at(ArchiveCell { lane: -1, row: 11 }),
            Some("3-249")
        );
    }
    #[test]
    fn interrupted_placement_preserves_position_velocity_and_acceleration() {
        let mut motion = Placement::default();
        motion.step(1., 0.6, false);
        let before = (motion.value, motion.velocity, motion.acceleration);
        motion.step(0., 0., false);
        assert!((motion.value - before.0).abs() < 1e-6);
        assert!((motion.velocity - before.1).abs() < 1e-6);
        assert!((motion.acceleration - before.2).abs() < 1e-6);
        motion.step(0., 2., false);
        assert_eq!(motion.value, 0.);
        assert_eq!(motion.velocity, 0.);
    }
    #[test]
    fn external_playback_keeps_catalog_empty_and_rotated_case_is_pickable() {
        let mut scene = ArchiveScene::default();
        scene.reduced_motion = true;
        scene.detail = true;
        scene.lyrics = true;
        scene.display_album = Some("playback:remote".into());
        scene.inspection_rotation = 0.7;
        let frame = scene.frame(1440., 960., 0.);
        assert!(scene.columns.is_empty());
        assert_eq!(frame.visible_cells(), 1);
        let item = &frame.instances[0];
        assert_eq!(item.album, "playback:remote");
        let p = frame
            .camera
            .project(
                [item.position[0], item.position[1] + 1.85, item.position[2]],
                1440.,
                960.,
            )
            .unwrap();
        assert_eq!(frame.pick(p[0], p[1], 1440., 960.), Some(scene.selected));
        assert_eq!(frame.pick(1439., 959., 1440., 960.), None);
        scene.display_album = None;
        assert_eq!(scene.frame(1440., 960., 0.).visible_cells(), 0);
    }
}
