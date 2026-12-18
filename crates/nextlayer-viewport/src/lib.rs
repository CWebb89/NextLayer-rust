// SPDX-License-Identifier: AGPL-3.0-or-later
//! Camera state, view presets, projection modes, screen/world conversion and the
//! translate gizmo.
//!
//! Coordinate system: **Z up**, millimetres, right-handed. That is the printer's
//! own convention (the bed is the XY plane, height is Z), so a transform here can
//! go to HFW unchanged.
//!
//! Units are millimetres throughout. Pixels only appear where a drag or a screen
//! coordinate has to be converted, and those conversions take the viewport size in
//! pixels as an argument.

#![forbid(unsafe_code)]

pub mod gizmo;

use glam::camera::rh::proj::directx as proj;
use glam::camera::rh::view;
use glam::{Mat4, Vec2, Vec3, Vec4};

/// Vertical field of view for a viewport at least as wide as it is tall. Slicers
/// favour a long lens; a wide one makes the bed look warped at the edges.
pub const DEFAULT_FOV_Y_DEG: f32 = 40.0;

/// Near/far planes in millimetres. The far plane has to clear a full 350 mm tall
/// print seen from a 3 m orbit.
pub const DEFAULT_NEAR_MM: f32 = 1.0;
pub const DEFAULT_FAR_MM: f32 = 10_000.0;

/// Orbit speed: radians of rotation per pixel dragged.
///
/// The reference turns the camera by `0.4` degrees for every pixel dragged
/// (`qml/views/Viewport.qml`, `onPositionChanged`: `root.yaw += dx * 0.4`,
/// `root.pitch = clamp(-89, 89, pitch + dy * 0.4)`). Matching the number rather than an
/// approximation keeps a drag of the same length landing on the same view in both
/// applications, which is the only way to compare two screenshots of a turned model.
const ORBIT_RAD_PER_PX: f32 = 0.4 * std::f32::consts::PI / 180.0;

/// Zoom per wheel line. Multiplicative so each notch feels the same at any distance.
const ZOOM_PER_LINE: f32 = 0.88;

/// Distance limits in millimetres: closer than this and the near plane clips the
/// bed; further and the print becomes a speck.
const MIN_DISTANCE_MM: f32 = 20.0;
const MAX_DISTANCE_MM: f32 = 3_000.0;

/// Pitch limit for a *drag*: the reference's own clamp (`Math.max(-89, Math.min(89, ...))`).
/// A hair under a quarter turn, so `look_at` never becomes parallel to the world up axis.
const MAX_DRAG_PITCH_DEG: f32 = 89.0;

/// A named axis-aligned view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewPreset {
    Isometric,
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
}

impl ViewPreset {
    /// Every preset in the order the toolbar and the number keys use.
    pub const ALL: [ViewPreset; 7] = [
        ViewPreset::Isometric,
        ViewPreset::Top,
        ViewPreset::Bottom,
        ViewPreset::Front,
        ViewPreset::Back,
        ViewPreset::Left,
        ViewPreset::Right,
    ];

    /// Short label for buttons and status text.
    pub fn label(self) -> &'static str {
        match self {
            ViewPreset::Isometric => "Iso",
            ViewPreset::Top => "Top",
            ViewPreset::Bottom => "Bottom",
            ViewPreset::Front => "Front",
            ViewPreset::Back => "Back",
            ViewPreset::Left => "Left",
            ViewPreset::Right => "Right",
        }
    }

    /// The preset's name as the control channel and Qt spell it: `iso`, `top`, `bottom`,
    /// `front`, `back`, `left`, `right` (Qt calls the last two `rear` and `left`, but its own
    /// keyboard list is `iso, top, bottom, front, rear, left, right`; ours matches D93's
    /// spelling).
    pub fn name(self) -> &'static str {
        match self {
            ViewPreset::Isometric => "iso",
            ViewPreset::Top => "top",
            ViewPreset::Bottom => "bottom",
            ViewPreset::Front => "front",
            ViewPreset::Back => "back",
            ViewPreset::Left => "left",
            ViewPreset::Right => "right",
        }
    }

    /// Material Symbols ligature for the view, as Qt's camera cluster names them.
    ///
    /// Its card offers five views; the rest are reachable by their number key, which is why
    /// this returns an icon for the ones that have a button and `None` for the others.
    pub fn icon(self) -> Option<&'static str> {
        match self {
            ViewPreset::Isometric => Some("view_in_ar"),
            ViewPreset::Top => Some("vertical_align_top"),
            ViewPreset::Front => Some("crop_square"),
            ViewPreset::Left => Some("border_left"),
            ViewPreset::Right => Some("border_right"),
            ViewPreset::Bottom | ViewPreset::Back => None,
        }
    }

    /// Number-key shortcut digit, matching `ALL`'s order.
    pub fn digit(self) -> char {
        match self {
            ViewPreset::Isometric => '1',
            ViewPreset::Top => '2',
            ViewPreset::Bottom => '3',
            ViewPreset::Front => '4',
            ViewPreset::Back => '5',
            ViewPreset::Left => '6',
            ViewPreset::Right => '7',
        }
    }

    /// Yaw and pitch in degrees. Vertical views are exact; the camera supplies the
    /// matching up vector.
    fn angles(self) -> (f32, f32) {
        match self {
            // Qt's `viewPresets.iso` is `[45, -45]` in a Y-up scene with scene z = -printer y,
            // which puts its camera at printer **(+x, -y)** — the operator's front-right side.
            // Ours was 45 too, and in a Z-up frame that is (+x, +y): the *back* of the machine.
            // From behind, the plate's furniture reads mirrored, which is how D93 found it — a
            // name on the bed can only read one way round. The pitch stays at this app's 32°;
            // only the side is Qt's.
            ViewPreset::Isometric => (-45.0, 32.0),
            ViewPreset::Top => (0.0, 90.0),
            ViewPreset::Bottom => (0.0, -90.0),
            ViewPreset::Front => (-90.0, 0.0),
            ViewPreset::Back => (90.0, 0.0),
            ViewPreset::Left => (180.0, 0.0),
            ViewPreset::Right => (0.0, 0.0),
        }
    }
}

/// How the scene is projected onto the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Projection {
    /// Nearer geometry looks larger, as the eye sees it.
    #[default]
    Perspective,
    /// Size does not change with depth: measuring and checking alignment.
    Orthographic,
}

impl Projection {
    pub fn label(self) -> &'static str {
        match self {
            Projection::Perspective => "Perspective",
            Projection::Orthographic => "Orthographic",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Projection::Perspective => Projection::Orthographic,
            Projection::Orthographic => Projection::Perspective,
        }
    }
}

/// A ray through a pixel, for picking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    /// Unit length.
    pub direction: Vec3,
}

/// Where a ray met a triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Index of the triangle in the caller's list.
    pub triangle: usize,
    /// Distance along the ray, in millimetres.
    pub distance: f32,
}

/// The nearest triangle a ray meets, or `None`.
///
/// `positions` holds three vertices per triangle, so triangle `n` uses entries
/// `3n`, `3n + 1` and `3n + 2`. Both faces count: a slicer must select a model
/// from either side, and imported meshes are not always wound consistently.
pub fn raycast_triangles(ray: Ray, positions: &[[f32; 3]], max_distance: f32) -> Option<Hit> {
    let mut nearest: Option<Hit> = None;
    let (triangles, _remainder) = positions.as_chunks::<3>();
    for (triangle, corners) in triangles.iter().enumerate() {
        let a = Vec3::from(corners[0]);
        let b = Vec3::from(corners[1]);
        let c = Vec3::from(corners[2]);
        let Some(distance) = ray_triangle(ray, a, b, c) else {
            continue;
        };
        if distance > max_distance {
            continue;
        }
        if nearest.is_none_or(|hit| distance < hit.distance) {
            nearest = Some(Hit { triangle, distance });
        }
    }
    nearest
}

/// The nearest triangle of a **placed** mesh a ray meets, or `None`.
///
/// `transform` is the object's one placement matrix — the same one the renderer
/// uses — so a moved model is picked where it is drawn, not where its file left it.
/// The mesh is transformed per triangle; at this size a click costs about a
/// millisecond, and a BVH can replace it later without changing this signature.
pub fn raycast_transformed(
    ray: Ray,
    positions: &[[f32; 3]],
    transform: &Mat4,
    max_distance: f32,
) -> Option<Hit> {
    let mut nearest: Option<Hit> = None;
    let (triangles, _remainder) = positions.as_chunks::<3>();
    for (triangle, corners) in triangles.iter().enumerate() {
        let a = transform.transform_point3(Vec3::from(corners[0]));
        let b = transform.transform_point3(Vec3::from(corners[1]));
        let c = transform.transform_point3(Vec3::from(corners[2]));
        let Some(distance) = ray_triangle(ray, a, b, c) else {
            continue;
        };
        if distance > max_distance {
            continue;
        }
        if nearest.is_none_or(|hit| distance < hit.distance) {
            nearest = Some(Hit { triangle, distance });
        }
    }
    nearest
}

/// Möller–Trumbore intersection. Returns the distance along the ray.
fn ray_triangle(ray: Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    const EPSILON: f32 = 1e-6;

    let edge1 = b - a;
    let edge2 = c - a;
    let pvec = ray.direction.cross(edge2);
    let determinant = edge1.dot(pvec);
    // Near-zero determinant: the ray is parallel to the triangle's plane.
    if determinant.abs() < EPSILON {
        return None;
    }
    let inverse = 1.0 / determinant;

    let tvec = ray.origin - a;
    let u = tvec.dot(pvec) * inverse;
    if !(-EPSILON..=1.0 + EPSILON).contains(&u) {
        return None;
    }

    let qvec = tvec.cross(edge1);
    let v = ray.direction.dot(qvec) * inverse;
    if v < -EPSILON || u + v > 1.0 + EPSILON {
        return None;
    }

    let distance = edge2.dot(qvec) * inverse;
    if distance > EPSILON {
        Some(distance)
    } else {
        None
    }
}

/// An orbit camera looking at a point on (or above) the bed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// The point the camera orbits around, in millimetres.
    target: Vec3,
    /// How far the eye sits from the target, in millimetres.
    distance: f32,
    /// Rotation around the world Z axis, radians.
    yaw: f32,
    /// Elevation above the XY plane, radians.
    pitch: f32,
    projection: Projection,
    fov_y_deg: f32,
    near: f32,
    far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self::isometric()
    }
}

impl Camera {
    /// The default three-quarter view of a 220 mm bed.
    ///
    /// The distance leaves roughly 10 % margin: a rotated square occupies its
    /// diagonal on screen, and at narrow aspect ratios an orthographic view does not
    /// shrink distant corners the way a perspective one does.
    pub fn isometric() -> Self {
        let mut camera = Self {
            target: Vec3::new(0.0, 0.0, 25.0),
            distance: 500.0,
            yaw: 0.0,
            pitch: 0.0,
            projection: Projection::Perspective,
            fov_y_deg: DEFAULT_FOV_Y_DEG,
            near: DEFAULT_NEAR_MM,
            far: DEFAULT_FAR_MM,
        };
        camera.preset(ViewPreset::Isometric);
        camera
    }

    /// The default three-quarter view of a plate whose origin is the front-left
    /// corner, looking at the middle of it.
    ///
    /// The frame convention lives here as well as in the document so that the app
    /// and its tests cannot disagree about where a plate sits.
    pub fn isometric_over_bed(width_mm: f32, depth_mm: f32) -> Self {
        let mut camera = Self::isometric();
        camera.look_at_point(Vec3::new(width_mm * 0.5, depth_mm * 0.5, 25.0));
        camera
    }

    /// Points the camera from a named direction, keeping target and distance.
    pub fn preset(&mut self, preset: ViewPreset) {
        let (yaw_deg, pitch_deg) = preset.angles();
        self.yaw = yaw_deg.to_radians();
        self.pitch = pitch_deg.to_radians();
    }

    pub fn projection_mode(&self) -> Projection {
        self.projection
    }

    /// The configured field of view, in degrees (Qt's `fieldOfView`, 20–80).
    pub fn fov_y_deg(&self) -> f32 {
        self.fov_y_deg
    }

    /// Changes the field of view within the Preferences slider's range.
    pub fn set_fov_y_deg(&mut self, degrees: f32) {
        if degrees.is_finite() {
            self.fov_y_deg = degrees.clamp(20.0, 80.0);
        }
    }

    pub fn set_projection(&mut self, projection: Projection) {
        self.projection = projection;
    }

    pub fn toggle_projection(&mut self) {
        self.projection = self.projection.toggled();
    }

    /// Position of the eye, in millimetres.
    pub fn eye(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        self.target
            + Vec3::new(
                self.distance * cos_pitch * cos_yaw,
                self.distance * cos_pitch * sin_yaw,
                self.distance * sin_pitch,
            )
    }

    pub fn target(&self) -> Vec3 {
        self.target
    }

    /// The camera's heading, in radians: what a drag changes first.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// The camera's tilt, in radians. Positive looks down at the bed.
    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    pub fn distance(&self) -> f32 {
        self.distance
    }

    /// How far a picture lying on the plate has to stand above it to win the depth test, in
    /// millimetres.
    ///
    /// A 32-bit float depth buffer spends its precision on the near half of its range: the
    /// depth of a fragment at distance `z` is `1 - near/z`, so neighbouring depths differ by
    /// about `z^2 * 1e-7 / near` millimetres - 0.05 mm at the 687 mm this view starts from,
    /// and 0.4 mm at 2000 mm. The bed's pictures used to stand 0.01 mm above the plate, which is
    /// *below that resolution*: the plate and the picture resolved to the same depth and the
    /// winner changed per pixel and per camera angle, so the Voron logo flickered and lost halves
    /// of itself while the camera turned (D194).
    ///
    /// Six times the resolution is the margin, floored at a fifth of a millimetre (a third of a
    /// pixel at the closest zoom this camera allows) and capped at four (the whole plate is a few
    /// hundred pixels wide by then, and 4 mm of parallax on a flat decal is still nothing).
    pub fn decal_lift_mm(&self) -> f32 {
        let resolution = self.distance * self.distance * 1.0e-7 / self.near.max(1.0e-3);
        (resolution * 6.0).clamp(0.2, 4.0)
    }

    /// How far the grid and the plate's rim stand above the bed's pictures.
    ///
    /// The same margin again, so the grid is above the picture by more than the depth buffer can
    /// confuse, rather than 10 um above it.
    pub fn overlay_lift_mm(&self) -> f32 {
        let resolution = self.distance * self.distance * 1.0e-7 / self.near.max(1.0e-3);
        (resolution * 8.0).clamp(0.3, 5.0)
    }

    /// How many millimetres one screen pixel spans at the target's depth.
    ///
    /// This is the width of a one-pixel line drawn on the bed, and the only number the grid
    /// shader needs from the camera: a perspective view makes the same line wider in
    /// millimetres at the near edge of the plate than at the far one, but a single figure
    /// measured at the orbit target is what both references pass, and it changes smoothly with
    /// the camera where a per-fragment derivative does not (D192).
    pub fn mm_per_pixel(&self, aspect: f32, viewport_height_px: f32) -> f32 {
        let half_height = self.distance * (self.vertical_fov(aspect) * 0.5).tan();
        let height = viewport_height_px.max(1.0);
        (2.0 * half_height / height).max(1.0e-4)
    }

    /// World-space direction the camera looks along (unit length).
    pub fn forward(&self) -> Vec3 {
        (self.target - self.eye()).normalize()
    }

    /// The up vector this camera uses.
    ///
    /// Normally world Z. Straight-down and straight-up views cannot use Z (the
    /// view direction would be parallel to it and the matrix undefined), so they
    /// use the bed plane instead: +Y for a top view, -Y for a bottom view. That is
    /// what makes a top view show +X right and +Y up on screen.
    pub fn up(&self) -> Vec3 {
        let limit = MAX_DRAG_PITCH_DEG.to_radians();
        if self.pitch > limit {
            Vec3::Y
        } else if self.pitch < -limit {
            -Vec3::Y
        } else {
            Vec3::Z
        }
    }

    /// View matrix (world -> camera).
    pub fn view_matrix(&self) -> Mat4 {
        view::look_at_mat4(self.eye(), self.target, self.up())
    }

    /// Projection matrix for a viewport of the given aspect ratio (width/height).
    pub fn projection(&self, aspect: f32) -> Mat4 {
        let aspect = sanitise_aspect(aspect);
        // glam 0.34 spells the API-specific conventions as modules; `directx` is
        // the one wgpu needs (clip depth 0..1, Y up).
        match self.projection {
            Projection::Perspective => {
                proj::perspective(self.vertical_fov(aspect), aspect, self.near, self.far)
            }
            Projection::Orthographic => {
                // Same apparent size as the perspective view at the target's
                // depth, so toggling modes does not jump.
                let half_height = self.distance * (0.5 * self.vertical_fov(aspect)).tan();
                let half_width = half_height * aspect;
                proj::orthographic(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    self.near,
                    self.far,
                )
            }
        }
    }

    /// Combined matrix the vertex shader multiplies positions by.
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view_matrix()
    }

    /// Vertical field of view actually used for a viewport of this aspect.
    ///
    /// The configured field of view applies to the *wider* dimension: in a narrow
    /// panel the vertical angle widens so the bed keeps the same horizontal
    /// framing. Without this, a tall narrow layout crops the 220 mm bed.
    pub fn vertical_fov(&self, aspect: f32) -> f32 {
        let aspect = sanitise_aspect(aspect);
        let configured = self.fov_y_deg.to_radians();
        if aspect >= 1.0 {
            configured
        } else {
            2.0 * (0.5 * configured).tan().atan2(aspect)
        }
    }

    /// Orbits by a pointer drag, in logical pixels.
    pub fn orbit(&mut self, delta_x_px: f32, delta_y_px: f32) {
        self.yaw -= delta_x_px * ORBIT_RAD_PER_PX;
        // Dragging down tips the camera up, which is what most slicers do.
        self.pitch += delta_y_px * ORBIT_RAD_PER_PX;

        let limit = MAX_DRAG_PITCH_DEG.to_radians();
        self.pitch = self.pitch.clamp(-limit, limit);
    }

    /// Slides the orbit target across the view plane, following the pointer.
    ///
    /// `viewport_height_px` turns pixels into millimetres at the target's depth; a
    /// shorter viewport therefore pans further per pixel.
    pub fn pan(&mut self, delta_x_px: f32, delta_y_px: f32, viewport_height_px: f32, aspect: f32) {
        if !viewport_height_px.is_finite() || viewport_height_px <= 0.0 {
            return;
        }
        let world_per_px = self.world_per_px(viewport_height_px, aspect);
        let forward = self.forward();
        let up = self.up();
        let right = forward.cross(up).normalize_or_zero();
        let screen_up = right.cross(forward).normalize_or_zero();

        // Content follows the pointer: dragging right moves the target left.
        self.target += (-right * delta_x_px + screen_up * delta_y_px) * world_per_px;
    }

    /// Zooms by wheel lines; positive scroll moves the eye closer.
    pub fn zoom(&mut self, lines: f32) {
        let factor = ZOOM_PER_LINE.powf(lines);
        self.distance = (self.distance * factor).clamp(MIN_DISTANCE_MM, MAX_DISTANCE_MM);
    }

    /// Height of the view plane in millimetres per logical pixel, at the target.
    pub fn world_per_px(&self, viewport_height_px: f32, aspect: f32) -> f32 {
        let half_fov = 0.5 * self.vertical_fov(aspect);
        (2.0 * self.distance * half_fov.tan() / viewport_height_px).max(f32::MIN_POSITIVE)
    }

    /// Points the camera at a new target without changing the viewing angle.
    pub fn look_at_point(&mut self, target: Vec3) {
        self.target = target;
    }

    /// Frames a bounding box: centres the target on it and backs off far enough
    /// for the whole box to fit the vertical field of view.
    pub fn frame_box(&mut self, min: Vec3, max: Vec3) {
        self.target = (min + max) * 0.5;
        let radius = ((max - min).length() * 0.5).max(1.0);
        let half_fov = 0.5 * self.fov_y_deg.to_radians();
        self.distance = (radius / half_fov.tan()).clamp(MIN_DISTANCE_MM, MAX_DISTANCE_MM);
    }

    /// The ray through a pixel, in world space.
    ///
    /// `x_px`/`y_px` are logical pixels from the viewport's top-left corner, with
    /// y pointing down. Both projection modes are handled, so picking does not
    /// care which one is active.
    pub fn pixel_ray(&self, x_px: f32, y_px: f32, width_px: f32, height_px: f32) -> Ray {
        let aspect = width_px / height_px.max(1.0);
        let inverse = self.view_projection(aspect).inverse();

        // NDC: x and y from -1 to 1 (y up), z from 0 (near) to 1 (far).
        let ndc_x = 2.0 * (x_px / width_px.max(1.0)) - 1.0;
        let ndc_y = 1.0 - 2.0 * (y_px / height_px.max(1.0));

        let near = unproject(&inverse, Vec3::new(ndc_x, ndc_y, 0.0));
        let far = unproject(&inverse, Vec3::new(ndc_x, ndc_y, 1.0));
        let direction = (far - near).normalize_or_zero();

        Ray {
            origin: near,
            direction,
        }
    }

    /// Where a world point lands on screen, in logical pixels from the top-left.
    ///
    /// `None` when the point is behind the camera (perspective only: in an
    /// orthographic view nothing is behind it).
    pub fn world_to_screen(&self, world: Vec3, width_px: f32, height_px: f32) -> Option<Vec2> {
        let aspect = width_px / height_px.max(1.0);
        let clip = self.view_projection(aspect) * world.extend(1.0);
        if clip.w <= f32::EPSILON {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if !ndc.is_finite() {
            return None;
        }
        Some(Vec2::new(
            (ndc.x * 0.5 + 0.5) * width_px,
            (0.5 - ndc.y * 0.5) * height_px,
        ))
    }
}

/// Unprojects an NDC point back to world space through an inverse view-projection.
fn unproject(inverse: &Mat4, ndc: Vec3) -> Vec3 {
    let clip = Vec4::new(ndc.x, ndc.y, ndc.z, 1.0);
    let world = *inverse * clip;
    if world.w.abs() <= f32::EPSILON {
        return Vec3::ZERO;
    }
    world.truncate() / world.w
}

/// Clamps an aspect ratio to something the projection can use.
fn sanitise_aspect(aspect: f32) -> f32 {
    if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;

    #[test]
    fn the_camera_card_has_an_icon_for_the_views_it_offers() {
        // Qt's `cameraBar` carries five of the seven views and leaves bottom and rear to the
        // number keys; a card that named a view with no glyph would draw the word instead
        // (D94).
        let with_icons: Vec<&str> = ViewPreset::ALL
            .into_iter()
            .filter_map(|preset| preset.icon())
            .collect();
        assert_eq!(
            with_icons,
            vec![
                "view_in_ar",
                "vertical_align_top",
                "crop_square",
                "border_left",
                "border_right"
            ]
        );
        assert_eq!(ViewPreset::Bottom.icon(), None);
        assert_eq!(ViewPreset::Back.icon(), None);
        for preset in ViewPreset::ALL {
            assert!(!preset.name().is_empty() && !preset.name().contains(' '));
        }
    }

    const ASPECT: f32 = 16.0 / 9.0;
    const W: f32 = 1600.0;
    const H: f32 = 900.0;

    fn ndc_at(camera: &Camera, point: Vec3, aspect: f32) -> Vec3 {
        let clip = camera.view_projection(aspect) * point.extend(1.0);
        assert!(clip.w != 0.0, "point projected onto the camera plane");
        let ndc = Vec4::new(clip.x, clip.y, clip.z, clip.w) / clip.w;
        ndc.truncate()
    }

    fn ndc(camera: &Camera, point: Vec3) -> Vec3 {
        ndc_at(camera, point, ASPECT)
    }

    #[test]
    fn target_lands_in_the_centre_of_the_screen() {
        let camera = Camera::isometric();
        let centre = ndc(&camera, camera.target());
        assert!(centre.x.abs() < 1e-4, "x = {}", centre.x);
        assert!(centre.y.abs() < 1e-4, "y = {}", centre.y);
        // wgpu clip space keeps visible depth in 0..1.
        assert!((0.0..=1.0).contains(&centre.z), "z = {}", centre.z);
    }

    #[test]
    fn a_point_above_the_target_projects_upward() {
        let camera = Camera::isometric();
        let above = ndc(&camera, camera.target() + Vec3::Z * 20.0);
        assert!(
            above.y > 0.0,
            "screen y grows upward in NDC, got {}",
            above.y
        );
    }

    #[test]
    fn orbit_keeps_the_target_and_distance() {
        let mut camera = Camera::isometric();
        let before = (camera.target(), camera.distance());
        camera.orbit(120.0, -40.0);
        assert_eq!(before, (camera.target(), camera.distance()));
        assert!(camera.eye().is_finite());
    }

    #[test]
    fn pitch_is_clamped_so_the_camera_never_looks_straight_down_the_up_axis() {
        let mut camera = Camera::isometric();
        camera.orbit(0.0, 100_000.0);
        assert!(camera.pitch <= MAX_DRAG_PITCH_DEG.to_radians() + 1e-4);
        camera.orbit(0.0, -200_000.0);
        assert!(camera.pitch >= -MAX_DRAG_PITCH_DEG.to_radians() - 1e-4);
        assert!(camera.view_matrix().is_finite());
    }

    #[test]
    fn panning_moves_the_target_across_the_view_plane_only() {
        let mut camera = Camera::isometric();
        let forward = camera.forward();
        let before = camera.target();
        camera.pan(50.0, -30.0, 800.0, ASPECT);
        let moved = camera.target() - before;
        assert!(moved.length() > 0.0);
        assert!(
            moved.dot(forward).abs() < moved.length() * 1e-3,
            "pan drifted along the view direction"
        );
    }

    #[test]
    fn panning_scales_with_distance_and_viewport_height() {
        let mut near = Camera::isometric();
        let mut far = Camera::isometric();
        far.zoom(-10.0);
        near.pan(10.0, 0.0, 800.0, ASPECT);
        far.pan(10.0, 0.0, 800.0, ASPECT);
        let near_move = (near.target() - Camera::isometric().target()).length();
        let far_move = (far.target() - Camera::isometric().target()).length();
        assert!(
            far_move > near_move * 1.5,
            "distant orbit should pan further"
        );

        let mut tall = Camera::isometric();
        let mut short = Camera::isometric();
        tall.pan(10.0, 0.0, 1600.0, ASPECT);
        short.pan(10.0, 0.0, 400.0, ASPECT);
        let tall_move = (tall.target() - Camera::isometric().target()).length();
        let short_move = (short.target() - Camera::isometric().target()).length();
        assert!(short_move > tall_move * 3.0);
    }

    #[test]
    fn zoom_is_monotonic_and_clamped() {
        let mut camera = Camera::isometric();
        let start = camera.distance();
        camera.zoom(1.0);
        assert!(camera.distance() < start);
        camera.zoom(-1.0);
        assert!((camera.distance() - start).abs() < 1e-3);

        camera.zoom(1_000.0);
        assert_eq!(camera.distance(), MIN_DISTANCE_MM);
        camera.zoom(-1_000.0);
        assert_eq!(camera.distance(), MAX_DISTANCE_MM);
    }

    #[test]
    fn projection_survives_degenerate_aspect_ratios() {
        for projection in [Projection::Perspective, Projection::Orthographic] {
            let mut camera = Camera::isometric();
            camera.set_projection(projection);
            for aspect in [0.0, -3.0, f32::NAN, f32::INFINITY] {
                assert!(camera.projection(aspect).is_finite());
            }
        }
    }

    #[test]
    fn the_whole_bed_stays_visible_at_every_window_shape() {
        // The bed from a 220 mm printer profile: origin at the front-left corner.
        let corners = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(220.0, 0.0, 0.0),
            Vec3::new(220.0, 220.0, 0.0),
            Vec3::new(0.0, 220.0, 0.0),
        ];
        for projection in [Projection::Perspective, Projection::Orthographic] {
            for aspect in [0.3, 0.49, 1.0, 16.0 / 9.0, 2.4] {
                let mut camera = Camera::isometric_over_bed(220.0, 220.0);
                camera.set_projection(projection);
                for corner in corners {
                    let projected = ndc_at(&camera, corner, aspect);
                    assert!(
                        projected.x.abs() <= 1.0 && projected.y.abs() <= 1.0,
                        "{projection:?} bed corner {corner:?} outside the screen at aspect {aspect}: {projected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_narrow_viewport_widens_the_vertical_field_of_view_only() {
        let camera = Camera::isometric();
        let wide = camera.vertical_fov(2.0);
        let square = camera.vertical_fov(1.0);
        let narrow = camera.vertical_fov(0.5);
        assert!((square - wide).abs() < 1e-6);
        assert!(narrow > square + 0.1, "narrow {narrow} vs square {square}");
        assert!(narrow < std::f32::consts::PI);
    }

    #[test]
    fn framing_a_box_puts_it_in_view() {
        let mut camera = Camera::isometric();
        camera.frame_box(Vec3::new(-40.0, -40.0, 0.0), Vec3::new(40.0, 40.0, 90.0));
        let centre = ndc(&camera, camera.target());
        assert!(centre.x.abs() < 1e-4 && centre.y.abs() < 1e-4);
        let top = ndc(&camera, Vec3::new(0.0, 0.0, 90.0));
        assert!(top.y < 1.0, "top of the box is clipped: {}", top.y);
    }

    // ---- Stage 3: presets, projection, coordinate conversion ----

    #[test]
    fn every_preset_looks_from_the_direction_its_name_says() {
        let cases = [
            (ViewPreset::Front, Vec3::NEG_Y),
            (ViewPreset::Back, Vec3::Y),
            (ViewPreset::Left, Vec3::NEG_X),
            (ViewPreset::Right, Vec3::X),
            (ViewPreset::Top, Vec3::Z),
            (ViewPreset::Bottom, Vec3::NEG_Z),
        ];
        for (preset, expected_eye_direction) in cases {
            let mut camera = Camera::isometric();
            camera.preset(preset);
            let eye_direction = (camera.eye() - camera.target()).normalize();
            assert!(
                eye_direction.dot(expected_eye_direction) > 0.99,
                "{preset:?}: eye is at {eye_direction:?}, expected {expected_eye_direction:?}"
            );
            assert!(camera.view_matrix().is_finite());
        }
    }

    #[test]
    fn presets_put_the_expected_axes_on_screen() {
        // (preset, world offset, expected NDC x sign, expected NDC y sign).
        // A 0 means that component has no side: the offset projects to the centre.
        let cases: &[(ViewPreset, Vec3, f32, f32)] = &[
            (ViewPreset::Top, Vec3::X * 10.0, 1.0, 0.0),
            (ViewPreset::Top, Vec3::Y * 10.0, 0.0, 1.0),
            (ViewPreset::Bottom, Vec3::X * 10.0, 1.0, 0.0),
            (ViewPreset::Bottom, Vec3::Y * 10.0, 0.0, -1.0),
            (ViewPreset::Front, Vec3::X * 10.0, 1.0, 0.0),
            (ViewPreset::Front, Vec3::Z * 10.0, 0.0, 1.0),
            (ViewPreset::Back, Vec3::X * 10.0, -1.0, 0.0),
            (ViewPreset::Back, Vec3::Z * 10.0, 0.0, 1.0),
            (ViewPreset::Left, Vec3::Y * 10.0, -1.0, 0.0),
            (ViewPreset::Left, Vec3::Z * 10.0, 0.0, 1.0),
            (ViewPreset::Right, Vec3::Y * 10.0, 1.0, 0.0),
            (ViewPreset::Right, Vec3::Z * 10.0, 0.0, 1.0),
            (ViewPreset::Isometric, Vec3::Z * 10.0, 0.0, 1.0),
        ];

        for (preset, offset, x_sign, y_sign) in cases {
            let mut camera = Camera::isometric();
            camera.preset(*preset);
            let projected = ndc(&camera, camera.target() + *offset);

            for (actual, expected, axis) in
                [(projected.x, *x_sign, "x"), (projected.y, *y_sign, "y")]
            {
                if expected == 0.0 {
                    assert!(
                        actual.abs() < 0.05,
                        "{preset:?} {offset:?}: expected to sit on the {axis} centre, got {actual}"
                    );
                } else {
                    assert_eq!(
                        actual.signum(),
                        expected,
                        "{preset:?} {offset:?}: expected {axis} sign {expected}, got {actual}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_preset_keeps_the_target_and_distance() {
        let mut camera = Camera::isometric();
        camera.zoom(2.0);
        camera.pan(15.0, 5.0, 600.0, ASPECT);
        let before = (camera.target(), camera.distance());
        for preset in ViewPreset::ALL {
            camera.preset(preset);
            assert_eq!(before, (camera.target(), camera.distance()));
        }
    }

    #[test]
    fn dragging_away_from_a_top_view_returns_to_a_normal_up_vector() {
        let mut camera = Camera::isometric();
        camera.preset(ViewPreset::Top);
        assert_eq!(camera.up(), Vec3::Y);
        camera.orbit(0.0, -30.0 * 1.0 / ORBIT_RAD_PER_PX * 0.01);
        assert!(camera.pitch < MAX_DRAG_PITCH_DEG.to_radians());
        assert_eq!(camera.up(), Vec3::Z);
    }

    #[test]
    fn toggling_projection_keeps_the_scene_the_same_size() {
        let mut camera = Camera::isometric();
        let target = camera.target() + Vec3::X * 50.0;
        let perspective = ndc(&camera, target);
        camera.toggle_projection();
        assert_eq!(camera.projection_mode(), Projection::Orthographic);
        let orthographic = ndc(&camera, target);
        assert!(
            (perspective.x - orthographic.x).abs() < 0.02
                && (perspective.y - orthographic.y).abs() < 0.02,
            "the view jumped when switching projection: {perspective:?} vs {orthographic:?}"
        );
        camera.toggle_projection();
        assert_eq!(camera.projection_mode(), Projection::Perspective);
    }

    #[test]
    fn orthographic_loses_depth_scaling_but_keeps_depth_order() {
        let mut camera = Camera::isometric();
        camera.set_projection(Projection::Orthographic);
        // `forward` points from the eye towards the target, so subtracting it moves
        // the point closer to the camera.
        let near_point = camera.target() - camera.forward() * 50.0 + Vec3::X * 30.0;
        let far_point = camera.target() + camera.forward() * 50.0 + Vec3::X * 30.0;

        let near = ndc(&camera, near_point);
        let far = ndc(&camera, far_point);
        // Same x: an orthographic view does not shrink with distance.
        assert!((near.x - far.x).abs() < 1e-4, "{} vs {}", near.x, far.x);
        assert!(
            near.z < far.z,
            "depth order broken: {} vs {}",
            near.z,
            far.z
        );
    }

    #[test]
    fn the_centre_pixel_ray_points_at_the_target_in_both_projections() {
        for projection in [Projection::Perspective, Projection::Orthographic] {
            let mut camera = Camera::isometric();
            camera.set_projection(projection);
            let ray = camera.pixel_ray(W / 2.0, H / 2.0, W, H);

            assert!(
                ray.direction.dot(camera.forward()) > 0.999,
                "{projection:?}: ray direction {:?} is not the view direction {:?}",
                ray.direction,
                camera.forward()
            );
            let to_target = camera.target() - ray.origin;
            let along = to_target.dot(ray.direction);
            let perpendicular = (to_target - ray.direction * along).length();
            assert!(
                perpendicular < 0.5,
                "{projection:?}: centre ray misses the target by {perpendicular} mm"
            );
        }
    }

    #[test]
    fn a_corner_pixel_ray_misses_the_target_sideways() {
        let camera = Camera::isometric();
        let ray = camera.pixel_ray(0.0, 0.0, W, H);
        let to_target = camera.target() - ray.origin;
        let perpendicular = (to_target - ray.direction * to_target.dot(ray.direction)).length();
        assert!(
            perpendicular > 100.0,
            "a corner ray should not pass near the target: {perpendicular} mm"
        );
    }

    #[test]
    fn world_to_screen_and_pixel_ray_round_trip() {
        for projection in [Projection::Perspective, Projection::Orthographic] {
            let mut camera = Camera::isometric();
            camera.set_projection(projection);
            for offset in [
                Vec3::ZERO,
                Vec3::new(60.0, -40.0, 20.0),
                Vec3::new(-90.0, 90.0, 0.0),
            ] {
                let point = camera.target() + offset;
                let pixel = camera
                    .world_to_screen(point, W, H)
                    .expect("point should be on screen");
                let ray = camera.pixel_ray(pixel.x, pixel.y, W, H);
                let along = (point - ray.origin).dot(ray.direction);
                let perpendicular = (point - ray.origin - ray.direction * along).length();
                assert!(
                    perpendicular < 0.05,
                    "{projection:?}: round trip missed by {perpendicular} mm at {offset:?}"
                );
            }
        }
    }

    #[test]
    fn the_screen_centre_maps_back_to_the_target() {
        let camera = Camera::isometric();
        let pixel = camera.world_to_screen(camera.target(), W, H).unwrap();
        assert!((pixel.x - W / 2.0).abs() < 0.5, "x = {}", pixel.x);
        assert!((pixel.y - H / 2.0).abs() < 0.5, "y = {}", pixel.y);
    }

    #[test]
    fn points_behind_the_camera_do_not_map_to_screen() {
        let camera = Camera::isometric();
        let behind = camera.eye() + (camera.eye() - camera.target()) * 2.0;
        assert!(camera.world_to_screen(behind, W, H).is_none());
    }

    // ---- picking ----

    /// One triangle in the z = 10 plane, 20 mm on a side.
    fn plane_triangle() -> Vec<[f32; 3]> {
        vec![[0.0, 0.0, 10.0], [20.0, 0.0, 10.0], [0.0, 20.0, 10.0]]
    }

    fn ray_from(origin: Vec3, direction: Vec3) -> Ray {
        Ray {
            origin,
            direction: direction.normalize(),
        }
    }

    #[test]
    fn a_ray_through_a_triangle_reports_the_distance() {
        let ray = ray_from(Vec3::new(5.0, 5.0, 30.0), Vec3::NEG_Z);
        let hit = raycast_triangles(ray, &plane_triangle(), 1000.0).expect("should hit");
        assert_eq!(hit.triangle, 0);
        assert!(
            (hit.distance - 20.0).abs() < 1e-4,
            "distance {}",
            hit.distance
        );
    }

    #[test]
    fn a_ray_beside_a_triangle_misses() {
        let ray = ray_from(Vec3::new(50.0, 50.0, 30.0), Vec3::NEG_Z);
        assert!(raycast_triangles(ray, &plane_triangle(), 1000.0).is_none());
    }

    #[test]
    fn a_ray_parallel_to_the_plane_misses() {
        let ray = ray_from(Vec3::new(-10.0, 5.0, 10.0), Vec3::X);
        assert!(raycast_triangles(ray, &plane_triangle(), 1000.0).is_none());
    }

    #[test]
    fn a_triangle_behind_the_ray_is_not_hit() {
        // Looking away from the plane: the maths would otherwise find a negative
        // distance and report a hit behind the camera.
        let ray = ray_from(Vec3::new(5.0, 5.0, 30.0), Vec3::Z);
        assert!(raycast_triangles(ray, &plane_triangle(), 1000.0).is_none());
    }

    #[test]
    fn a_triangle_further_than_the_limit_is_ignored() {
        let ray = ray_from(Vec3::new(5.0, 5.0, 30.0), Vec3::NEG_Z);
        assert!(raycast_triangles(ray, &plane_triangle(), 10.0).is_none());
    }

    #[test]
    fn the_nearest_triangle_wins() {
        let mut positions = plane_triangle();
        // A second triangle above the first, so the ray meets it first.
        positions.extend([[0.0, 0.0, 20.0], [20.0, 0.0, 20.0], [0.0, 20.0, 20.0]]);
        let ray = ray_from(Vec3::new(5.0, 5.0, 30.0), Vec3::NEG_Z);
        let hit = raycast_triangles(ray, &positions, 1000.0).unwrap();
        assert_eq!(hit.triangle, 1);
        assert!((hit.distance - 10.0).abs() < 1e-4);
    }

    #[test]
    fn a_placed_mesh_is_picked_where_it_is_drawn() {
        // Same triangle, moved 100 mm along X by its placement matrix. A ray at the
        // new position hits; a ray at the old one misses. This is the test that stops
        // display and picking from using different transforms.
        let moved = Mat4::from_translation(Vec3::new(100.0, 0.0, 0.0));
        let at_new = ray_from(Vec3::new(105.0, 5.0, 30.0), Vec3::NEG_Z);
        let at_old = ray_from(Vec3::new(5.0, 5.0, 30.0), Vec3::NEG_Z);

        assert!(
            raycast_transformed(at_new, &plane_triangle(), &moved, 1000.0).is_some(),
            "the moved mesh was not picked at its drawn position"
        );
        assert!(
            raycast_transformed(at_old, &plane_triangle(), &moved, 1000.0).is_none(),
            "the moved mesh was still picked where its file left it"
        );
    }

    #[test]
    fn a_scaled_and_rotated_mesh_is_picked_where_it_is_drawn() {
        // 2x scale and 90 deg about Z turns the 20 mm triangle into one lying along Y.
        let placement =
            Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2) * Mat4::from_scale(Vec3::splat(2.0));
        let ray = ray_from(Vec3::new(-5.0, 35.0, 40.0), Vec3::NEG_Z);
        assert!(
            raycast_transformed(ray, &plane_triangle(), &placement, 1000.0).is_some(),
            "a rotated, scaled mesh was missed"
        );
    }

    #[test]
    fn both_faces_of_a_triangle_are_pickable() {
        let down = ray_from(Vec3::new(5.0, 5.0, 30.0), Vec3::NEG_Z);
        let up = ray_from(Vec3::new(5.0, 5.0, -10.0), Vec3::Z);
        assert!(raycast_triangles(down, &plane_triangle(), 1000.0).is_some());
        assert!(raycast_triangles(up, &plane_triangle(), 1000.0).is_some());
    }

    #[test]
    fn the_viewport_centre_picks_what_is_at_the_target() {
        // End to end: a triangle sitting at the orbit target is picked by the centre
        // pixel of the viewport.
        let camera = Camera::isometric();
        let target = camera.target();
        let positions = vec![
            [target.x - 50.0, target.y - 50.0, target.z],
            [target.x + 50.0, target.y - 50.0, target.z],
            [target.x - 50.0, target.y + 50.0, target.z],
        ];
        let ray = camera.pixel_ray(W / 2.0, H / 2.0, W, H);
        let hit = raycast_triangles(ray, &positions, 10_000.0);
        assert!(
            hit.is_some(),
            "centre pixel did not hit the target triangle"
        );
    }

    #[test]
    fn a_picture_on_the_plate_stands_clear_of_the_depth_buffer() {
        // A 32-bit float depth buffer resolves about `z^2 * 1e-7 / near` millimetres at distance
        // `z`. The bed's pictures stood 0.01 mm above the plate, which is *less* than that at any
        // usable zoom - so the plate and the picture resolved to one depth and the winner changed
        // per pixel and per camera angle, which is the Voron logo flickering and losing halves of
        // itself while the plate turned (D194).
        for distance in [200.0_f32, 687.0, 1200.0, 2500.0] {
            let camera = Camera {
                distance,
                ..Camera::default()
            };
            let resolution = distance * distance * 1.0e-7 / camera.near.max(1.0e-3);
            let lift = camera.decal_lift_mm();
            assert!(
                lift > resolution * 4.0,
                "{lift} mm of lift has to clear {resolution} mm of depth resolution at {distance} mm"
            );
            assert!(
                camera.overlay_lift_mm() > lift,
                "the grid and the rim stay above the bed's pictures"
            );
        }
        // And the lift stays small enough to be invisible: at the default distance it is well
        // under a tenth of a millimetre of parallax on a flat decal.
        assert!(Camera::default().decal_lift_mm() < 0.5);
    }

    #[test]
    fn preset_digits_are_unique_and_cover_every_preset() {
        let digits: Vec<char> = ViewPreset::ALL.iter().map(|p| p.digit()).collect();
        for digit in '1'..='7' {
            assert_eq!(
                digits.iter().filter(|d| **d == digit).count(),
                1,
                "digit {digit} is not used exactly once"
            );
        }
    }
}
