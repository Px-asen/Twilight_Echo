use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RhineMediaKind {
    #[default]
    VinylLp,
    OpticalCd,
    MagneticReel,
}

impl RhineMediaKind {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::VinylLp, UiLocale::EnUs) => "12\" Vinyl LP",
            (Self::VinylLp, UiLocale::ZhCn) => "12\" 黑胶 LP",
            (Self::OpticalCd, UiLocale::EnUs) => "12cm Audio CD",
            (Self::OpticalCd, UiLocale::ZhCn) => "12cm 激光 CD",
            (Self::MagneticReel, UiLocale::EnUs) => "Magnetic Reel Tape",
            (Self::MagneticReel, UiLocale::ZhCn) => "开盘母带 Reel",
        }
    }

    pub const fn rpm_spec(self) -> &'static str {
        match self {
            Self::VinylLp => "33⅓ RPM · STEREO",
            Self::OpticalCd => "CLV 1.2m/s · 16-BIT/44.1",
            Self::MagneticReel => "15 IPS · MASTER",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RhineTone {
    #[default]
    Day,
    Night,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum RhineMatchStatus {
    Matched,
    Uncertain,
    #[default]
    NotFound,
    Skipped,
    Error,
}

impl RhineMatchStatus {
    pub const fn label(self) -> &'static str {
        self.label_for(UiLocale::ZhCn)
    }

    pub const fn label_for(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Matched, UiLocale::EnUs) => "Verified Match",
            (Self::Matched, UiLocale::ZhCn) => "已核验匹配",
            (Self::Uncertain, UiLocale::EnUs) => "Multiple Candidates",
            (Self::Uncertain, UiLocale::ZhCn) => "候选不唯一",
            (Self::NotFound, UiLocale::EnUs) => "Not Found",
            (Self::NotFound, UiLocale::ZhCn) => "未检索到",
            (Self::Skipped, UiLocale::EnUs) => "Skipped",
            (Self::Skipped, UiLocale::ZhCn) => "已跳过",
            (Self::Error, UiLocale::EnUs) => "Lookup Error",
            (Self::Error, UiLocale::ZhCn) => "检索出错",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineCreditPerson {
    pub name: String,
    pub role: String,
    pub source: String,
    pub track_title: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineArchiveTrack {
    pub id: String,
    pub track_number: u32,
    pub title: String,
    pub artist: String,
    pub duration_sec: f64,
    pub format_badge: String,
    pub edition_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhineLabArchiveModel {
    pub album_title: String,
    pub artist: String,
    pub year: Option<u32>,
    pub label_company: Option<String>,
    pub catalog_number: Option<String>,
    pub cover_url: Option<String>,
    pub media_kind: RhineMediaKind,
    pub tone: RhineTone,
    pub playing: bool,
    pub progress_ratio: f32,
    pub spin_angle_rad: f32,
    pub yaw_deg: f32,
    pub tilt_deg: f32,
    pub tracks: Vec<RhineArchiveTrack>,
    pub active_track_id: Option<String>,
    pub musicbrainz_contact: String,
    pub mb_status: RhineMatchStatus,
    pub mb_release_id: Option<String>,
    pub mb_release_group_id: Option<String>,
    pub mb_source_url: Option<String>,
    pub wikidata_qid: Option<String>,
    pub wikipedia_title: Option<String>,
    pub wikipedia_url: Option<String>,
    pub wikipedia_license: Option<String>,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub edition_tags: Vec<String>,
    pub credits: Vec<RhineCreditPerson>,
    pub qq_status: RhineMatchStatus,
    pub checked_at: Option<String>,
    pub loading: bool,
    #[serde(default)]
    pub notice: Option<String>,
    pub error: Option<String>,
}

impl Default for RhineLabArchiveModel {
    fn default() -> Self {
        Self {
            album_title: "Rhine Lab Archive".to_string(),
            artist: "Twilight Echo".to_string(),
            year: None,
            label_company: None,
            catalog_number: None,
            cover_url: None,
            media_kind: RhineMediaKind::VinylLp,
            tone: RhineTone::Day,
            playing: false,
            progress_ratio: 0.25,
            spin_angle_rad: 0.35,
            yaw_deg: -14.0,
            tilt_deg: 28.0,
            tracks: Vec::new(),
            active_track_id: None,
            musicbrainz_contact: String::new(),
            mb_status: RhineMatchStatus::NotFound,
            mb_release_id: None,
            mb_release_group_id: None,
            mb_source_url: None,
            wikidata_qid: None,
            wikipedia_title: None,
            wikipedia_url: None,
            wikipedia_license: None,
            description: None,
            genres: Vec::new(),
            edition_tags: Vec::new(),
            credits: Vec::new(),
            qq_status: RhineMatchStatus::NotFound,
            checked_at: None,
            loading: false,
            notice: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RhineLabAction {
    ExitArchive,
    ToggleTone,
    SwitchMediaKind(RhineMediaKind),
    TogglePlayPause,
    CameraOrbit { yaw_deg: f32, tilt_deg: f32 },
    ResetCamera,
    SelectTrack(String),
    LookupMusicBrainz,
    LookupWikipedia,
    LookupQqCredits,
    RefreshAllMetadata,
    ToggleConsole,
    UpdateConsoleInput(String),
    RunConsoleCommand,
    ClearConsole,
}

pub type RhineLabActions = ActionBus<RhineLabAction>;

/// 3D perspective ellipse geometry projected onto 2D viewport for the physical disc stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlatterProjection {
    pub rx: f32,
    pub ry: f32,
    pub depth_offset_y: f32,
    pub specular_angle_rad: f32,
    pub scale_perspective: f32,
}

/// Projects a 3D circular platter of `radius` at camera `(yaw_deg, tilt_deg)` onto screen axes.
pub fn project_3d_platter_ellipse(radius: f32, yaw_deg: f32, tilt_deg: f32) -> PlatterProjection {
    let clamped_tilt = tilt_deg.clamp(5.0, 75.0).to_radians();
    let clamped_yaw = yaw_deg.clamp(-45.0, 45.0).to_radians();
    let cos_tilt = clamped_tilt.cos();
    let sin_tilt = clamped_tilt.sin();
    let rx = radius.max(12.0) * (1.0 - 0.08 * clamped_yaw.sin().abs());
    let ry = (radius.max(12.0) * cos_tilt).max(10.0);
    let depth_offset_y = (radius * 0.085 * sin_tilt).clamp(2.0, 14.0);
    PlatterProjection {
        rx,
        ry,
        depth_offset_y,
        specular_angle_rad: clamped_yaw * 1.4,
        scale_perspective: (1.0 - 0.04 * sin_tilt).clamp(0.85, 1.0),
    }
}

/// Computes tonearm sweep angle in radians (`-0.48 rad` parked, `-0.08..=+0.26 rad` playing).
pub fn resolve_tonearm_angle_rad(playing: bool, progress_ratio: f32) -> f32 {
    if !playing {
        -0.48
    } else {
        -0.08 + progress_ratio.clamp(0.0, 1.0) * 0.34
    }
}

fn ellipse_points(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    yaw_rad: f32,
    steps: usize,
) -> Vec<Point<Pixels>> {
    let (sy, cy_yaw) = yaw_rad.sin_cos();
    (0..steps)
        .map(|i| {
            let theta = (i as f32 / steps as f32) * std::f32::consts::TAU;
            let x0 = rx * theta.cos();
            let y0 = ry * theta.sin();
            let px_rot = cx + x0 * cy_yaw - y0 * sy * 0.25;
            let py_rot = cy + x0 * sy * 0.18 + y0;
            point(px(px_rot), px(py_rot))
        })
        .collect()
}

#[derive(Default)]
struct RhineOrbitDragState {
    dragging: bool,
    last_x: f32,
    last_y: f32,
    yaw_deg: f32,
    tilt_deg: f32,
}

#[derive(Clone, IntoElement)]
pub struct RhineLabArchiveView {
    pub model: RhineLabArchiveModel,
    pub actions: RhineLabActions,
    pub console: Option<ExperienceConsoleState>,
}

impl RhineLabArchiveView {
    pub fn new(model: RhineLabArchiveModel, actions: RhineLabActions) -> Self {
        Self {
            model,
            actions,
            console: None,
        }
    }

    pub fn with_console(mut self, console: ExperienceConsoleState) -> Self {
        self.console = Some(console);
        self
    }
}

impl RenderOnce for RhineLabArchiveView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = ActiveLocaleState::current(cx);
        let is_night = self.model.tone == RhineTone::Night;
        let bg: Hsla = if is_night {
            rgb(0x080f19).into()
        } else {
            rgb(0xefede7).into()
        };
        let card_bg: Hsla = if is_night {
            rgb(0x162234).into()
        } else {
            rgb(0xe8e5e1).into()
        };
        let fg: Hsla = if is_night {
            rgb(0xe8edf2).into()
        } else {
            rgb(0x232722).into()
        };
        let muted: Hsla = if is_night {
            rgb(0x94a3b8).into()
        } else {
            rgb(0x646860).into()
        };
        let accent: Hsla = if is_night {
            rgb(0xd9ad7d).into()
        } else {
            rgb(0xb56834).into()
        };
        let border_col: Hsla = if is_night {
            rgba(0xffffff22).into()
        } else {
            rgba(0x0000001e).into()
        };

        let orbit_entity = window.use_keyed_state(
            ElementId::Name(SharedString::from("rhine-3d-orbit")),
            cx,
            |_, _| RhineOrbitDragState {
                dragging: false,
                last_x: 0.0,
                last_y: 0.0,
                yaw_deg: self.model.yaw_deg,
                tilt_deg: self.model.tilt_deg,
            },
        );
        let cur_orbit = orbit_entity.read(cx);
        let yaw_deg = if cur_orbit.dragging {
            cur_orbit.yaw_deg
        } else {
            self.model.yaw_deg
        };
        let tilt_deg = if cur_orbit.dragging {
            cur_orbit.tilt_deg
        } else {
            self.model.tilt_deg
        };

        let b_exit = self.actions.clone();
        let b_tone = self.actions.clone();
        let b_console = self.actions.clone();
        let b_play = self.actions.clone();
        let b_reset = self.actions.clone();
        let b_mb = self.actions.clone();
        let b_wiki = self.actions.clone();
        let b_qq = self.actions.clone();
        let b_ref = self.actions.clone();
        let console_open = self.console.as_ref().is_some_and(|c| c.open);

        let top_chrome = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(20.0))
            .py(px(10.0))
            .bg(card_bg)
            .border_b_1()
            .border_color(border_col)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(plugin_modals::record_plugin_audit(
                        "rhine-exit",
                        BohrButton::new(
                            "rhine-exit",
                            l(locale, "返回 Twilight Echo", "Return to Twilight Echo"),
                        )
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .icon(ThemeIconSlot::NavigationBack)
                            .on_click(move |_, _, _| b_exit.emit(&RhineLabAction::ExitArchive)),
                    ))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child(l(
                                locale,
                                "RHINE LAB · 物理介质音频档案馆",
                                "RHINE LAB · Physical Media Audio Archive",
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .children(
                        [
                            RhineMediaKind::VinylLp,
                            RhineMediaKind::OpticalCd,
                            RhineMediaKind::MagneticReel,
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, mk)| {
                            let active = self.model.media_kind == mk;
                            let bus = self.actions.clone();
                            plugin_modals::record_plugin_audit(
                                format!("rhine-media-{i}"),
                                BohrButton::new(format!("rhine-media-{i}"), mk.label_for(locale))
                                    .size(BohrButtonSize::Sm)
                                    .variant(if active {
                                        BohrButtonVariant::Primary
                                    } else {
                                        BohrButtonVariant::Secondary
                                    })
                                    .on_click(move |_, _, _| {
                                        bus.emit(&RhineLabAction::SwitchMediaKind(mk))
                                    }),
                            )
                        }),
                    )
                    .child(plugin_modals::record_plugin_audit(
                        "rhine-tone-btn",
                        BohrButton::new(
                            "rhine-tone-btn",
                            if is_night {
                                l(locale, "昼间终端", "Day Terminal")
                            } else {
                                l(locale, "夜间终端", "Night Terminal")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, _, _| b_tone.emit(&RhineLabAction::ToggleTone)),
                    ))
                    .child(plugin_modals::record_plugin_audit(
                        "rhine-console-toggle",
                        BohrButton::new(
                            "rhine-console-toggle",
                            if console_open {
                                l(locale, "隐藏控制台", "Hide Console")
                            } else {
                                l(locale, "档案控制台", "Archive Console")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Secondary)
                        .on_click(move |_, _, _| b_console.emit(&RhineLabAction::ToggleConsole)),
                    )),
            );

        let orbit_down = orbit_entity.clone();
        let orbit_move = orbit_entity.clone();
        let orbit_up = orbit_entity.clone();
        let orbit_up_out = orbit_entity;
        let b_orbit_move = self.actions.clone();

        let media_kind = self.model.media_kind;
        let playing = self.model.playing;
        let spin_rad = self.model.spin_angle_rad;
        let progress_ratio = self.model.progress_ratio;

        let platter_canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, win, _| {
                let bw = f32::from(bounds.size.width).max(120.0);
                let bh = f32::from(bounds.size.height).max(120.0);
                let cx_pt = f32::from(bounds.origin.x) + bw * 0.46;
                let cy_pt = f32::from(bounds.origin.y) + bh * 0.52;
                let radius = bw.min(bh) * 0.36;
                let proj = project_3d_platter_ellipse(radius, yaw_deg, tilt_deg);
                let yaw_rad = yaw_deg.to_radians();

                // 1. Cast shadow under tilted disc.
                let mut shadow_pb = PathBuilder::fill();
                let sh_pts = ellipse_points(
                    cx_pt + 4.0,
                    cy_pt + proj.depth_offset_y + 10.0,
                    proj.rx * 1.03,
                    proj.ry * 1.03,
                    yaw_rad,
                    48,
                );
                shadow_pb.add_polygon(&sh_pts, true);
                if let Ok(path) = shadow_pb.build() {
                    win.paint_path(path, rgba(0x00000044));
                }

                // 2. Extruded 3D platter sidewall thickness strata.
                let side_col: Hsla = if media_kind == RhineMediaKind::OpticalCd {
                    rgb(0x64748b).into()
                } else {
                    rgb(0x18181b).into()
                };
                for layer in (1..=6).rev() {
                    let dy = proj.depth_offset_y * (layer as f32 / 6.0);
                    let mut pb = PathBuilder::fill();
                    let pts = ellipse_points(cx_pt, cy_pt + dy, proj.rx, proj.ry, yaw_rad, 48);
                    pb.add_polygon(&pts, true);
                    if let Ok(path) = pb.build() {
                        win.paint_path(path, side_col);
                    }
                }

                // 3. Disc top face (matte vinyl vs metallic polycarbonate CD).
                let disc_col: Hsla = match media_kind {
                    RhineMediaKind::VinylLp => rgb(0x1e2024).into(),
                    RhineMediaKind::OpticalCd => rgb(0xcbd5e1).into(),
                    RhineMediaKind::MagneticReel => rgb(0x334155).into(),
                };
                let mut disc_pb = PathBuilder::fill();
                let disc_pts = ellipse_points(cx_pt, cy_pt, proj.rx, proj.ry, yaw_rad, 64);
                disc_pb.add_polygon(&disc_pts, true);
                if let Ok(path) = disc_pb.build() {
                    win.paint_path(path, disc_col);
                }

                // 4. Concentric micro-grooves + optical specular wedge.
                for g in 1..=10 {
                    let frac = 0.36 + (g as f32 / 11.0) * 0.60;
                    let mut gpb = PathBuilder::stroke(px(0.8));
                    let gpts =
                        ellipse_points(cx_pt, cy_pt, proj.rx * frac, proj.ry * frac, yaw_rad, 48);
                    gpb.add_polygon(&gpts, true);
                    if let Ok(path) = gpb.build() {
                        let gcol: Hsla = if media_kind == RhineMediaKind::OpticalCd {
                            rgba(0x38bdf844).into()
                        } else {
                            rgba(0xffffff1a).into()
                        };
                        win.paint_path(path, gcol);
                    }
                }

                // Rotating radial specular beam across platter.
                let spec_a = spin_rad + proj.specular_angle_rad;
                let mut spec_pb = PathBuilder::stroke(px(14.0));
                spec_pb.move_to(point(px(cx_pt), px(cy_pt)));
                spec_pb.line_to(point(
                    px(cx_pt + proj.rx * 0.92 * spec_a.cos()),
                    px(cy_pt + proj.ry * 0.92 * spec_a.sin()),
                ));
                if let Ok(path) = spec_pb.build() {
                    win.paint_path(
                        path,
                        if media_kind == RhineMediaKind::OpticalCd {
                            rgba(0xa78bfa48)
                        } else {
                            rgba(0xffffff22)
                        },
                    );
                }

                // 5. Center artwork label & metallic spindle boss.
                let mut lbl_pb = PathBuilder::fill();
                let lbl_pts =
                    ellipse_points(cx_pt, cy_pt, proj.rx * 0.34, proj.ry * 0.34, yaw_rad, 36);
                lbl_pb.add_polygon(&lbl_pts, true);
                if let Ok(path) = lbl_pb.build() {
                    win.paint_path(path, accent);
                }
                let mut sp_pb = PathBuilder::fill();
                let sp_pts =
                    ellipse_points(cx_pt, cy_pt, proj.rx * 0.06, proj.ry * 0.06, yaw_rad, 24);
                sp_pb.add_polygon(&sp_pts, true);
                if let Ok(path) = sp_pb.build() {
                    win.paint_path(path, rgb(0xe2e8f0));
                }

                // 6. Articulated Tonearm sweeping across grooves from progress_ratio.
                let pivot_x = cx_pt + proj.rx * 1.16;
                let pivot_y = cy_pt - proj.ry * 0.72;
                let arm_angle = resolve_tonearm_angle_rad(playing, progress_ratio);
                let arm_len = proj.rx * 1.05;
                let tip_x = pivot_x - arm_len * arm_angle.cos();
                let tip_y = pivot_y + arm_len * (0.48 + arm_angle.sin());
                let mut arm_pb = PathBuilder::stroke(px(4.5));
                arm_pb.move_to(point(px(pivot_x), px(pivot_y)));
                arm_pb.line_to(point(px(tip_x), px(tip_y)));
                if let Ok(path) = arm_pb.build() {
                    win.paint_path(path, rgb(0x94a3b8));
                }
                win.paint_quad(gpui::fill(
                    Bounds::new(
                        point(px(tip_x - 6.0), px(tip_y - 4.0)),
                        size(px(12.0), px(8.0)),
                    ),
                    accent,
                ));
            },
        )
        .size_full();

        let platter_stage = div()
            .id("rhine-3d-stage")
            .relative()
            .w_full()
            .h(px(340.0))
            .rounded(px(18.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_col)
            .overflow_hidden()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, cx| {
                orbit_down.update(cx, |s, _| {
                    s.dragging = true;
                    s.last_x = f32::from(ev.position.x);
                    s.last_y = f32::from(ev.position.y);
                });
            })
            .on_mouse_move(move |ev: &MouseMoveEvent, win, cx| {
                let updated = orbit_move.update(cx, |s, _| {
                    if !s.dragging {
                        return None;
                    }
                    let nx = f32::from(ev.position.x);
                    let ny = f32::from(ev.position.y);
                    s.yaw_deg = (s.yaw_deg + (nx - s.last_x) * 0.35).clamp(-40.0, 40.0);
                    s.tilt_deg = (s.tilt_deg + (ny - s.last_y) * 0.25).clamp(10.0, 70.0);
                    s.last_x = nx;
                    s.last_y = ny;
                    Some((s.yaw_deg, s.tilt_deg))
                });
                if let Some((y, t)) = updated {
                    b_orbit_move.emit(&RhineLabAction::CameraOrbit {
                        yaw_deg: y,
                        tilt_deg: t,
                    });
                    win.refresh();
                }
            })
            .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, cx| {
                orbit_up.update(cx, |s, _| s.dragging = false);
            })
            .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, _, cx| {
                orbit_up_out.update(cx, |s, _| s.dragging = false);
            })
            .child(platter_canvas)
            .child(
                div()
                    .absolute()
                    .top(px(14.0))
                    .left(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(accent.opacity(0.18))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(accent)
                            .child(self.model.media_kind.rpm_spec()),
                    )
                    .child(div().text_size(px(11.0)).text_color(muted).child(
                        if locale.is_en() {
                            format!("Drag to orbit · Yaw {:.0}° / Tilt {:.0}°", yaw_deg, tilt_deg)
                        } else {
                            format!("拖拽旋转视角 · Yaw {:.0}° / Tilt {:.0}°", yaw_deg, tilt_deg)
                        },
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(14.0))
                    .right(px(16.0))
                    .flex()
                    .gap(px(8.0))
                    .child(
                        BohrButton::new("rhine-reset-cam", l(locale, "重置视角", "Reset Camera"))
                            .size(BohrButtonSize::Sm)
                            .variant(BohrButtonVariant::Secondary)
                            .on_click(move |_, _, _| b_reset.emit(&RhineLabAction::ResetCamera)),
                    )
                    .child(
                        BohrButton::new(
                            "rhine-play-toggle",
                            if self.model.playing {
                                l(locale, "暂停唱针", "Lift Tonearm")
                            } else {
                                l(locale, "落针播放", "Drop Needle")
                            },
                        )
                        .size(BohrButtonSize::Sm)
                        .variant(BohrButtonVariant::Primary)
                        .on_click(move |_, _, _| b_play.emit(&RhineLabAction::TogglePlayPause)),
                    ),
            );

        let provenance_panel = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .rounded(px(16.0))
            .bg(card_bg)
            .border_1()
            .border_color(border_col)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(CoverImg::new(self.model.cover_url.clone(), px(68.0), px(10.0)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(self.model.album_title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(muted)
                                            .child(format!(
                                                "{}{}{}",
                                                self.model.artist,
                                                self.model.year.map_or_else(String::new, |y| format!(" · {y}")),
                                                self.model
                                                    .catalog_number
                                                    .as_ref()
                                                    .map_or_else(String::new, |c| format!(" · CAT#{c}"))
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                BohrButton::new(
                                    "rhine-mb-fetch",
                                    l(locale, "检索 MusicBrainz", "Lookup MusicBrainz"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| b_mb.emit(&RhineLabAction::LookupMusicBrainz)),
                            )
                            .child(
                                BohrButton::new(
                                    "rhine-wiki-fetch",
                                    l(locale, "Wikidata / 维基百科", "Wikidata / Wikipedia"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| b_wiki.emit(&RhineLabAction::LookupWikipedia)),
                            )
                            .child(
                                BohrButton::new(
                                    "rhine-qq-fetch",
                                    l(locale, "QQ 制作人员", "QQ Credits"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, _, _| b_qq.emit(&RhineLabAction::LookupQqCredits)),
                            )
                            .child(
                                BohrButton::new(
                                    "rhine-all-fetch",
                                    l(locale, "全部核验", "Verify All"),
                                )
                                    .size(BohrButtonSize::Sm)
                                    .variant(BohrButtonVariant::Primary)
                                    .on_click(move |_, _, _| b_ref.emit(&RhineLabAction::RefreshAllMetadata)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .bg(accent.opacity(0.16))
                            .text_size(px(11.0))
                            .text_color(accent)
                            .child(format!(
                                "MusicBrainz: {}",
                                self.model.mb_status.label_for(locale)
                            )),
                    )
                    .when_some(self.model.mb_release_id.clone(), |d, id| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("MBID: {id}")),
                        )
                    })
                    .when_some(self.model.wikidata_qid.clone(), |d, qid| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(muted)
                                .child(format!("Wikidata: {qid}")),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(muted)
                            .child(format!("QQ Credits: {}", self.model.qq_status.label_for(locale))),
                    ),
            )
            .when(self.model.musicbrainz_contact.trim().is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(accent)
                        .child(l(
                            locale,
                            "提示：配置 MusicBrainz 联系邮箱或项目网址（User-Agent: RhineLocalMusic/0.1）后可在线核验发行版次与制作人员。",
                            "Tip: Configure a MusicBrainz contact email or URL (User-Agent: RhineLocalMusic/0.1) to verify releases and credits online.",
                        )),
                )
            })
            .when_some(self.model.description.clone(), |d, intro| {
                d.child(
                    div()
                        .p(px(12.0))
                        .rounded(px(10.0))
                        .bg(bg)
                        .border_1()
                        .border_color(border_col)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(div().text_size(px(13.0)).text_color(fg).child(intro))
                        .when_some(self.model.wikipedia_title.clone(), |inner, title| {
                            inner.child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(format!(
                                        "{}{} · {}",
                                        l(locale, "来源：", "Source: "),
                                        title,
                                        self.model
                                            .wikipedia_license
                                            .as_deref()
                                            .unwrap_or("CC BY-SA")
                                    )),
                            )
                        }),
                )
            });

        let credits_and_tracks = div()
            .grid()
            .grid_cols(2)
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(14.0))
                    .rounded(px(16.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_col)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child(format!(
                                "{} ({})",
                                l(locale, "制作人员档案", "Credits"),
                                self.model.credits.len()
                            )),
                    )
                    .children(self.model.credits.iter().map(|c| {
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(bg)
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(fg)
                                    .child(c.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child(format!("{} · {}", c.role, c.source)),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(14.0))
                    .rounded(px(16.0))
                    .bg(card_bg)
                    .border_1()
                    .border_color(border_col)
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(fg)
                            .child(format!(
                                "{} ({})",
                                l(locale, "收录音轨", "Tracklist"),
                                self.model.tracks.len()
                            )),
                    )
                    .children(self.model.tracks.iter().enumerate().map(|(ti, tr)| {
                        let active = self.model.active_track_id.as_deref() == Some(tr.id.as_str());
                        let tid = tr.id.clone();
                        let bus = self.actions.clone();
                        plugin_modals::record_plugin_audit(
                            format!("rhine-tr-{ti}"),
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "rhine-tr-{ti}-{}",
                                    tr.id
                                ))))
                                .flex()
                                .items_center()
                                .justify_between()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(if active { accent.opacity(0.18) } else { bg })
                                .cursor_pointer()
                                .on_click(move |_, _, _| {
                                    bus.emit(&RhineLabAction::SelectTrack(tid.clone()))
                                })
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(if active {
                                            FontWeight::BOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active { accent } else { fg })
                                        .child(format!("{:02}. {}", tr.track_number, tr.title)),
                                )
                                .child(div().text_size(px(11.0)).text_color(muted).child(format!(
                                    "{} · {}",
                                    tr.format_badge,
                                    format_duration_mmss(tr.duration_sec)
                                ))),
                        )
                    })),
            );

        let pal = HubPalette::resolve(cx);
        let rhine_console_panel = self.console.as_ref().filter(|c| c.open).map(|console| {
            let b_in = self.actions.clone();
            let b_run = self.actions.clone();
            let b_clr = self.actions.clone();
            plugin_modals::render_experience_console_panel(
                console,
                move |v| b_in.emit(&RhineLabAction::UpdateConsoleInput(v)),
                move || b_run.emit(&RhineLabAction::RunConsoleCommand),
                move || b_clr.emit(&RhineLabAction::ClearConsole),
                window,
                cx,
                &pal,
            )
        });

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(bg)
            .child(top_chrome)
            .child(scrollable_page_frame(
                "rhine-archive-scroll",
                window,
                cx,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .pb(px(120.0))
                    .when_some(self.model.error.clone(), |d, err| {
                        d.child(hub_banner(err, true, &pal))
                    })
                    .when_some(self.model.notice.clone(), |d, msg| {
                        d.child(hub_banner(msg, false, &pal))
                    })
                    .child(platter_stage)
                    .child(provenance_panel)
                    .child(credits_and_tracks)
                    .when_some(rhine_console_panel, |d, el| d.child(el)),
            ))
    }
}
