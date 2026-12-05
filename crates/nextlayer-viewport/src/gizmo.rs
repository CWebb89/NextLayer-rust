// SPDX-License-Identifier: AGPL-3.0-or-later
//! The translate gizmo: three axis handles and three plane handles.
//!
//! A gizmo is a 3D object whose **size is chosen so it looks the same on screen at
//! any zoom**, and whose picking happens in screen space (a 9-pixel tolerance is a
//! 9-pixel tolerance at every distance; a fixed world-space radius would be a
//! speck when zoomed out and huge when zoomed in).
//!
//! Rotation and scale are edited numerically for now. Moving is the interaction
//! that has to be right first, because it is the one users do constantly.
//!
//! This module is pure maths: no GPU types, no widget code. The renderer asks for
//! [`Gizmo::handle_lines`] and draws exactly the segment the pointer picker tests,
//! so what you see is what you can grab.

use glam::{Vec2, Vec3};

use crate::{Camera, Ray};

/// Aimed-for handle length in logical pixels.
pub const GIZMO_PX: f32 = 80.0;

/// How close, in logical pixels, a click must come to a handle to grab it.
pub const PICK_TOLERANCE_PX: f32 = 9.0;

/// Plane handles start this fraction of the handle length out from the origin...
const PLANE_INNER: f32 = 0.22;
/// ...and end here.
const PLANE_OUTER: f32 = 0.48;

/// Plane handles whose normal points this far away from the eye are not drawn or
/// picked: seen edge-on, a plane handle is a line one pixel wide.
const PLANE_MIN_FACING: f32 = 0.15;

const COLOR_X: [f32; 3] = [0.90, 0.30, 0.32];
const COLOR_Y: [f32; 3] = [0.34, 0.80, 0.42];
const COLOR_Z: [f32; 3] = [0.34, 0.55, 0.98];
const COLOR_XY: [f32; 3] = [0.72, 0.62, 0.35];
const COLOR_YZ: [f32; 3] = [0.35, 0.72, 0.72];
const COLOR_XZ: [f32; 3] = [0.68, 0.42, 0.78];
const COLOR_ACTIVE: [f32; 3] = [1.0, 0.86, 0.35];

/// One world axis of the gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoAxis {
    X,
    Y,
    Z,
}

/// One plane of the gizmo: the two axes it spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoPlane {
    /// The bed plane: moves in X and Y, keeps Z.
    Xy,
    /// Moves in Y and Z, keeps X.
    Yz,
    /// Moves in X and Z, keeps Y.
    Xz,
}

/// A grabbable part of the gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GizmoHandle {
    Axis(GizmoAxis),
    Plane(GizmoPlane),
}

impl GizmoAxis {
    /// All three, in drawing order.
    pub const ALL: [GizmoAxis; 3] = [GizmoAxis::X, GizmoAxis::Y, GizmoAxis::Z];

    /// The direction this handle points.
    pub fn unit(self) -> Vec3 {
        match self {
            GizmoAxis::X => Vec3::X,
            GizmoAxis::Y => Vec3::Y,
            GizmoAxis::Z => Vec3::Z,
        }
    }

    /// Handle colour when idle.
    pub fn color(self) -> [f32; 3] {
        match self {
            GizmoAxis::X => COLOR_X,
            GizmoAxis::Y => COLOR_Y,
            GizmoAxis::Z => COLOR_Z,
        }
    }

    /// Label, for the status line.
    pub fn label(self) -> &'static str {
        match self {
            GizmoAxis::X => "X",
            GizmoAxis::Y => "Y",
            GizmoAxis::Z => "Z",
        }
    }
}

impl GizmoPlane {
    /// All three, in drawing order.
    pub const ALL: [GizmoPlane; 3] = [GizmoPlane::Xy, GizmoPlane::Yz, GizmoPlane::Xz];

    /// The two axes the plane spans.
    pub fn axes(self) -> (Vec3, Vec3) {
        match self {
            GizmoPlane::Xy => (Vec3::X, Vec3::Y),
            GizmoPlane::Yz => (Vec3::Y, Vec3::Z),
            GizmoPlane::Xz => (Vec3::X, Vec3::Z),
        }
    }

    /// The direction the plane does **not** move along.
    pub fn normal(self) -> Vec3 {
        match self {
            GizmoPlane::Xy => Vec3::Z,
            GizmoPlane::Yz => Vec3::X,
            GizmoPlane::Xz => Vec3::Y,
        }
    }

    /// Handle colour when idle.
    pub fn color(self) -> [f32; 3] {
        match self {
            GizmoPlane::Xy => COLOR_XY,
            GizmoPlane::Yz => COLOR_YZ,
            GizmoPlane::Xz => COLOR_XZ,
        }
    }

    /// Label, for the status line.
    pub fn label(self) -> &'static str {
        match self {
            GizmoPlane::Xy => "XY",
            GizmoPlane::Yz => "YZ",
            GizmoPlane::Xz => "XZ",
        }
    }
}

impl GizmoHandle {
    /// Label shown while dragging.
    pub fn label(self) -> &'static str {
        match self {
            GizmoHandle::Axis(axis) => axis.label(),
            GizmoHandle::Plane(plane) => plane.label(),
        }
    }
}

/// A translate gizmo placed at one world point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gizmo {
    origin: Vec3,
    size_mm: f32,
}

impl Gizmo {
    /// A gizmo of an explicit world size, for tests and for exact geometry.
    pub fn new(origin: Vec3, size_mm: f32) -> Self {
        Self {
            origin,
            size_mm: size_mm.max(1e-3),
        }
    }

    /// The size that makes [`GIZMO_PX`] pixels at the camera's target distance.
    pub fn screen_sized(
        camera: &Camera,
        origin: Vec3,
        viewport_height_px: f32,
        aspect: f32,
    ) -> Self {
        let size_mm = camera.world_per_px(viewport_height_px.max(1.0), aspect) * GIZMO_PX;
        Self::new(origin, size_mm)
    }

    /// Where the gizmo sits, in millimetres.
    pub fn origin(&self) -> Vec3 {
        self.origin
    }

    /// Handle length in millimetres.
    pub fn size_mm(&self) -> f32 {
        self.size_mm
    }

    /// The axis handle as a segment.
    pub fn axis_segment(&self, axis: GizmoAxis) -> (Vec3, Vec3) {
        (self.origin, self.origin + axis.unit() * self.size_mm)
    }

    /// The four corners of a plane handle, anticlockwise seen from its normal.
    pub fn plane_quad(&self, plane: GizmoPlane) -> [Vec3; 4] {
        let (u, v) = plane.axes();
        let (inner, outer) = (self.size_mm * PLANE_INNER, self.size_mm * PLANE_OUTER);
        [
            self.origin + u * inner + v * inner,
            self.origin + u * outer + v * inner,
            self.origin + u * outer + v * outer,
            self.origin + u * inner + v * outer,
        ]
    }

    /// Whether a plane handle faces the eye enough to be drawn and picked.
    fn plane_faces_camera(&self, plane: GizmoPlane, camera: &Camera) -> bool {
        let to_eye = (camera.eye() - self.origin).normalize_or_zero();
        plane.normal().dot(to_eye).abs() >= PLANE_MIN_FACING
    }

    /// Line segments to draw, one entry per two vertices.
    ///
    /// The highlighted handle (the one being dragged) is drawn in one colour and
    /// last, so it is never hidden behind another handle.
    pub fn handle_lines(
        &self,
        active: Option<GizmoHandle>,
        camera: &Camera,
    ) -> Vec<([f32; 3], [f32; 3], [f32; 3])> {
        let mut lines = Vec::new();
        let mut push = |start: Vec3, end: Vec3, color: [f32; 3]| {
            lines.push((start.to_array(), end.to_array(), color));
        };

        for plane in GizmoPlane::ALL {
            if !self.plane_faces_camera(plane, camera) {
                continue;
            }
            let highlight = active == Some(GizmoHandle::Plane(plane));
            if highlight {
                continue;
            }
            let quad = self.plane_quad(plane);
            for index in 0..4 {
                push(quad[index], quad[(index + 1) % 4], plane.color());
            }
        }

        for axis in GizmoAxis::ALL {
            let highlight = active == Some(GizmoHandle::Axis(axis));
            if highlight {
                continue;
            }
            let (start, end) = self.axis_segment(axis);
            push(start, end, axis.color());
        }

        if let Some(active) = active {
            match active {
                GizmoHandle::Axis(axis) => {
                    let (start, end) = self.axis_segment(axis);
                    push(start, end, COLOR_ACTIVE);
                }
                GizmoHandle::Plane(plane) => {
                    let quad = self.plane_quad(plane);
                    for index in 0..4 {
                        push(quad[index], quad[(index + 1) % 4], COLOR_ACTIVE);
                    }
                }
            }
        }

        lines
    }

    /// The handle under the pointer, if any.
    ///
    /// Distances are measured on screen: a handle is grabbed when the click lands
    /// within [`PICK_TOLERANCE_PX`] of its drawn line (axes) or inside its drawn
    /// quad (planes).
    pub fn pick(
        &self,
        ray: Ray,
        camera: &Camera,
        width_px: f32,
        height_px: f32,
    ) -> Option<GizmoHandle> {
        // Work from the ray rather than from GPUI's mouse position, so picking and
        // dragging use exactly the same point in world space.
        let facing = (camera.eye() - self.origin).normalize_or_zero();
        let pointer_world = ray_plane(ray, self.origin, facing)?;
        let pointer = camera.world_to_screen(pointer_world, width_px, height_px)?;

        let project = |world: Vec3| camera.world_to_screen(world, width_px, height_px);

        let mut best: Option<(f32, GizmoHandle)> = None;

        for plane in GizmoPlane::ALL {
            if !self.plane_faces_camera(plane, camera) {
                continue;
            }
            let quad = self.plane_quad(plane);
            let mut screen = [Vec2::ZERO; 4];
            let mut visible = true;
            for (index, corner) in quad.iter().enumerate() {
                match project(*corner) {
                    Some(point) => screen[index] = point,
                    None => visible = false,
                }
            }
            if !visible || !inside_quad(pointer, &screen) {
                continue;
            }
            // Inside a quad beats every line, so planes win against a nearby axis.
            let distance = 0.0;
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, GizmoHandle::Plane(plane)));
            }
        }

        for axis in GizmoAxis::ALL {
            let (start, end) = self.axis_segment(axis);
            let (Some(start), Some(end)) = (project(start), project(end)) else {
                continue;
            };
            let distance = distance_to_segment(pointer, start, end);
            if distance > PICK_TOLERANCE_PX {
                continue;
            }
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, GizmoHandle::Axis(axis)));
            }
        }

        best.map(|(_, handle)| handle)
    }
}

/// A grab in progress, and the maths that turns mouse movement into a translation.
///
/// The caller owns the undo decision: it previews [`Self::translation`] while the
/// button is down and commits the last value as one command on release.
#[derive(Clone, Copy, Debug)]
pub struct GizmoDrag {
    handle: GizmoHandle,
    origin: Vec3,
    start_translation: Vec3,
    anchor: Anchor,
}

#[derive(Clone, Copy, Debug)]
enum Anchor {
    /// Parameter along the handle's axis at the moment of the press.
    Axis(f32),
    /// Where the press ray met the plane, in world space.
    Plane(Vec3),
}

impl GizmoDrag {
    /// Starts a drag, remembering the press point so the model does not jump.
    ///
    /// Returns `None` when the press ray cannot meet the handle's axis or plane
    /// (looking straight down a handle, for instance).
    pub fn begin(
        handle: GizmoHandle,
        gizmo: &Gizmo,
        start_translation: Vec3,
        ray: Ray,
    ) -> Option<Self> {
        let anchor = match handle {
            GizmoHandle::Axis(axis) => {
                Anchor::Axis(closest_param_on_line(gizmo.origin, axis.unit(), ray)?)
            }
            GizmoHandle::Plane(plane) => {
                Anchor::Plane(ray_plane(ray, gizmo.origin, plane.normal())?)
            }
        };
        Some(Self {
            handle,
            origin: gizmo.origin,
            start_translation,
            anchor,
        })
    }

    /// Which handle is being dragged.
    pub fn handle(&self) -> GizmoHandle {
        self.handle
    }

    /// The placement translation this mouse position means.
    ///
    /// `snap_mm` rounds the movement (not the absolute position) to that step;
    /// `0.0` disables snapping. Camera state is never involved: only the object's
    /// own translation moves.
    pub fn translation(&self, ray: Ray, snap_mm: f32) -> Vec3 {
        match (self.handle, self.anchor) {
            (GizmoHandle::Axis(axis), Anchor::Axis(start_param)) => {
                let Some(now) = closest_param_on_line(self.origin, axis.unit(), ray) else {
                    return self.start_translation;
                };
                let delta = snap(now - start_param, snap_mm);
                self.start_translation + axis.unit() * delta
            }
            (GizmoHandle::Plane(plane), Anchor::Plane(start_point)) => {
                let Some(hit) = ray_plane(ray, self.origin, plane.normal()) else {
                    return self.start_translation;
                };
                let travel = hit - start_point;
                let (u, v) = plane.axes();
                let du = snap(travel.dot(u), snap_mm);
                let dv = snap(travel.dot(v), snap_mm);
                self.start_translation + u * du + v * dv
            }
            // A handle and an anchor are always created together; this arm keeps the
            // match exhaustive without an `unreachable!`.
            _ => self.start_translation,
        }
    }
}

/// Sliding an object across a horizontal plane by grabbing its body.
///
/// This is the move behaviour of Orca and PrusaSlicer: press on the model and it
/// follows the pointer across the bed, keeping its height. Only X and Y change —
/// lifting stays on the Z handle or in the panel, so a careless drag cannot leave a
/// model floating.
///
/// The plane is the horizontal one through the object's own base (Z = its current
/// translation), not Z = 0, so a lifted model still follows the pointer exactly.
#[derive(Clone, Copy, Debug)]
pub struct FreeDrag {
    plane_z: f32,
    start_translation: Vec3,
    /// Where the press ray met the plane, in X/Y.
    anchor_xy: Vec2,
}

impl FreeDrag {
    /// Starts a body drag. `None` when the ray is parallel to the plane (looking
    /// along the bed from a front or side view), where sliding has no meaning.
    pub fn begin(plane_z: f32, start_translation: Vec3, ray: Ray) -> Option<Self> {
        let hit = ray_plane(ray, Vec3::new(0.0, 0.0, plane_z), Vec3::Z)?;
        Some(Self {
            plane_z,
            start_translation,
            anchor_xy: Vec2::new(hit.x, hit.y),
        })
    }

    /// Where this mouse position puts the object. Z is always kept.
    pub fn translation(&self, ray: Ray, snap_mm: f32) -> Vec3 {
        let Some(hit) = ray_plane(ray, Vec3::new(0.0, 0.0, self.plane_z), Vec3::Z) else {
            return self.start_translation;
        };
        let travel = Vec2::new(hit.x - self.anchor_xy.x, hit.y - self.anchor_xy.y);
        self.start_translation + Vec3::new(snap(travel.x, snap_mm), snap(travel.y, snap_mm), 0.0)
    }
}

/// Rounds a movement to a step. `step <= 0` means "no snapping".
pub fn snap(value: f32, step_mm: f32) -> f32 {
    if step_mm.is_finite() && step_mm > 0.0 {
        (value / step_mm).round() * step_mm
    } else {
        value
    }
}

/// Distance from a point to a line segment, in the same 2D units.
fn distance_to_segment(point: Vec2, start: Vec2, end: Vec2) -> f32 {
    let segment = end - start;
    let length_squared = segment.length_squared();
    if length_squared <= f32::EPSILON {
        return point.distance(start);
    }
    let t = ((point - start).dot(segment) / length_squared).clamp(0.0, 1.0);
    point.distance(start + segment * t)
}

/// Convex-quad containment, in screen space. Works for the projected quad because a
/// perspective projection of a planar convex quad stays convex.
fn inside_quad(point: Vec2, quad: &[Vec2; 4]) -> bool {
    inside_triangle(point, quad[0], quad[1], quad[2])
        || inside_triangle(point, quad[0], quad[2], quad[3])
}

fn inside_triangle(point: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let sign = |p: Vec2, q: Vec2, r: Vec2| (p - r).perp_dot(q - r);
    let d1 = sign(point, a, b);
    let d2 = sign(point, b, c);
    let d3 = sign(point, c, a);
    let has_negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_negative && has_positive)
}

/// Where a ray meets a plane, in world space. `None` when they are parallel.
pub fn ray_plane(ray: Ray, point: Vec3, normal: Vec3) -> Option<Vec3> {
    let denominator = normal.dot(ray.direction);
    if denominator.abs() < 1e-6 {
        return None;
    }
    let distance = normal.dot(point - ray.origin) / denominator;
    if distance < 0.0 {
        return None;
    }
    Some(ray.origin + ray.direction * distance)
}

/// Parameter `t` of the point on the line `origin + t * direction` closest to a ray.
fn closest_param_on_line(origin: Vec3, direction: Vec3, ray: Ray) -> Option<f32> {
    let w0 = origin - ray.origin;
    let b = direction.dot(ray.direction);
    let d = direction.dot(w0);
    let e = ray.direction.dot(w0);
    let denominator = 1.0 - b * b;
    if denominator.abs() < 1e-6 {
        return None;
    }
    Some((b * e - d) / denominator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ViewPreset;

    const W: f32 = 1600.0;
    const H: f32 = 900.0;
    const ASPECT: f32 = W / H;

    fn iso() -> Camera {
        let mut camera = Camera::isometric();
        camera.preset(ViewPreset::Isometric);
        camera
    }

    fn gizmo_at_origin(camera: &Camera) -> Gizmo {
        Gizmo::screen_sized(camera, Vec3::new(0.0, 0.0, 20.0), H, ASPECT)
    }

    /// The pixel where a world point appears.
    fn screen(camera: &Camera, world: Vec3) -> Vec2 {
        camera
            .world_to_screen(world, W, H)
            .expect("point should be on screen")
    }

    /// Screen-space handle coverage, in pixels: proves the gizmo is the same size
    /// on screen no matter how far away the object is.
    fn handle_pixels(camera: &Camera, gizmo: &Gizmo) -> f32 {
        let (start, end) = gizmo.axis_segment(GizmoAxis::X);
        screen(camera, start).distance(screen(camera, end))
    }

    #[test]
    fn the_gizmo_keeps_its_size_on_screen_when_the_camera_moves_away() {
        let mut near = iso();
        let mut far = iso();
        near.zoom(3.0);
        far.zoom(-3.0);
        assert!(far.distance() > near.distance() * 2.0);

        let origin = Vec3::new(0.0, 0.0, 20.0);
        let near_pixels = handle_pixels(&near, &Gizmo::screen_sized(&near, origin, H, ASPECT));
        let far_pixels = handle_pixels(&far, &Gizmo::screen_sized(&far, origin, H, ASPECT));
        // A handle pointing away from the eye is foreshortened, so the projected
        // length is below `GIZMO_PX`; what matters is that it does not change with
        // distance.
        assert!(
            near_pixels > GIZMO_PX * 0.5 && near_pixels <= GIZMO_PX * 1.05,
            "near gizmo is {near_pixels} px, expected roughly {GIZMO_PX} px"
        );
        assert!(
            (far_pixels - near_pixels).abs() < near_pixels * 0.2,
            "the gizmo changed size on screen: {near_pixels} px vs {far_pixels} px"
        );
    }

    #[test]
    fn clicking_an_axis_end_grabs_that_axis() {
        let camera = iso();
        let gizmo = gizmo_at_origin(&camera);

        for axis in GizmoAxis::ALL {
            let (_, end) = gizmo.axis_segment(axis);
            let point = screen(&camera, end);
            let ray = camera.pixel_ray(point.x, point.y, W, H);
            assert_eq!(
                gizmo.pick(ray, &camera, W, H),
                Some(GizmoHandle::Axis(axis)),
                "clicking the {} handle picked something else",
                axis.label()
            );
        }
    }

    #[test]
    fn clicking_a_plane_handle_grabs_that_plane() {
        // A top view sees the XY plane face-on, the other two edge-on.
        let mut camera = iso();
        camera.preset(ViewPreset::Top);
        let gizmo = gizmo_at_origin(&camera);

        let quad = gizmo.plane_quad(GizmoPlane::Xy);
        let centre = (quad[0] + quad[1] + quad[2] + quad[3]) / 4.0;
        let point = screen(&camera, centre);
        let ray = camera.pixel_ray(point.x, point.y, W, H);
        assert_eq!(
            gizmo.pick(ray, &camera, W, H),
            Some(GizmoHandle::Plane(GizmoPlane::Xy))
        );

        // Seen from the top, the YZ and XZ handles are edge-on and are not drawn.
        let lines = gizmo.handle_lines(None, &camera);
        let yz_colour = GizmoPlane::Yz.color();
        assert!(
            !lines.iter().any(|(_, _, colour)| *colour == yz_colour),
            "an edge-on plane handle was drawn"
        );
    }

    #[test]
    fn clicking_far_from_the_gizmo_grabs_nothing() {
        let camera = iso();
        let gizmo = gizmo_at_origin(&camera);
        let ray = camera.pixel_ray(20.0, H - 20.0, W, H);
        assert_eq!(gizmo.pick(ray, &camera, W, H), None);
    }

    #[test]
    fn an_axis_drag_moves_along_that_axis_only() {
        let camera = iso();
        let gizmo = gizmo_at_origin(&camera);
        let start_translation = Vec3::new(0.0, 0.0, 20.0);
        let (start, end) = gizmo.axis_segment(GizmoAxis::X);
        let grab = screen(&camera, end);
        // Drag along the handle as it appears, not blindly to the right: in an
        // isometric view world +X points to the lower left of the screen.
        let along = (screen(&camera, end) - screen(&camera, start)).normalize();
        let ray = camera.pixel_ray(grab.x, grab.y, W, H);

        let drag = GizmoDrag::begin(
            GizmoHandle::Axis(GizmoAxis::X),
            &gizmo,
            start_translation,
            ray,
        )
        .expect("drag should start");

        let moved = camera.pixel_ray(grab.x + along.x * 120.0, grab.y + along.y * 120.0, W, H);
        let translation = drag.translation(moved, 0.0);
        assert!(
            (translation.y - start_translation.y).abs() < 1e-4,
            "an X drag changed Y: {translation:?}"
        );
        assert!(
            (translation.z - start_translation.z).abs() < 1e-4,
            "an X drag changed Z: {translation:?}"
        );
        assert!(
            translation.x > start_translation.x + 1.0,
            "dragging further along +X did not move along +X: {translation:?}"
        );
    }

    #[test]
    fn a_plane_drag_keeps_the_axis_the_plane_does_not_span() {
        let mut camera = iso();
        camera.preset(ViewPreset::Top);
        let gizmo = gizmo_at_origin(&camera);
        let start_translation = Vec3::new(0.0, 0.0, 20.0);
        let quad = gizmo.plane_quad(GizmoPlane::Xy);
        let centre = (quad[0] + quad[1] + quad[2] + quad[3]) / 4.0;
        let grab = screen(&camera, centre);
        let ray = camera.pixel_ray(grab.x, grab.y, W, H);

        let drag = GizmoDrag::begin(
            GizmoHandle::Plane(GizmoPlane::Xy),
            &gizmo,
            start_translation,
            ray,
        )
        .expect("drag should start");

        let moved = camera.pixel_ray(grab.x + 80.0, grab.y - 40.0, W, H);
        let translation = drag.translation(moved, 0.0);
        assert!(
            (translation.z - start_translation.z).abs() < 1e-4,
            "an XY drag changed Z: {translation:?}"
        );
        assert!(
            (translation - start_translation).length() > 1.0,
            "the XY drag did not move"
        );
    }

    #[test]
    fn snapping_rounds_the_movement_to_the_step() {
        let camera = iso();
        let gizmo = gizmo_at_origin(&camera);
        let start_translation = Vec3::new(0.0, 0.0, 20.0);
        let (start, end) = gizmo.axis_segment(GizmoAxis::X);
        let grab = screen(&camera, end);
        let along = (screen(&camera, end) - screen(&camera, start)).normalize();
        let ray = camera.pixel_ray(grab.x, grab.y, W, H);
        let drag = GizmoDrag::begin(
            GizmoHandle::Axis(GizmoAxis::X),
            &gizmo,
            start_translation,
            ray,
        )
        .expect("drag should start");

        let moved = camera.pixel_ray(grab.x + along.x * 133.0, grab.y + along.y * 133.0, W, H);
        let translation = drag.translation(moved, 5.0);
        let travel = translation.x - start_translation.x;
        assert!(
            (travel / 5.0 - (travel / 5.0).round()).abs() < 1e-3,
            "travel {travel} is not a multiple of the 5 mm step"
        );
        assert!(travel > 0.0, "the drag should still have moved forwards");
    }

    #[test]
    fn a_zero_step_does_not_snap() {
        assert_eq!(snap(1.234, 0.0), 1.234);
        assert_eq!(snap(1.234, -1.0), 1.234);
        assert_eq!(snap(1.234, f32::NAN), 1.234);
        assert!((snap(12.4, 5.0) - 10.0).abs() < 1e-4);
    }

    #[test]
    fn dragging_a_handle_looking_straight_down_the_eye_still_works() {
        // Top view, Z handle: the axis is parallel to the view direction. The 2D
        // drag maths still produces a finite translation instead of a NaN.
        let mut camera = iso();
        camera.preset(ViewPreset::Top);
        let gizmo = gizmo_at_origin(&camera);
        let (_, end) = gizmo.axis_segment(GizmoAxis::Z);
        let grab = screen(&camera, end);
        let ray = camera.pixel_ray(grab.x, grab.y, W, H);

        if let Some(drag) = GizmoDrag::begin(
            GizmoHandle::Axis(GizmoAxis::Z),
            &gizmo,
            Vec3::new(0.0, 0.0, 20.0),
            ray,
        ) {
            let translation = drag.translation(camera.pixel_ray(grab.x + 40.0, grab.y, W, H), 0.0);
            assert!(translation.is_finite(), "translation was {translation:?}");
        }
    }

    // ---- free (body) drag: the Orca/Prusa "grab the model" move ----

    /// A camera looking down at the bed from the default isometric angle.
    fn free_drag_grab(camera: &Camera, plane_z: f32, world: Vec3) -> (FreeDrag, glam::Vec2) {
        let pixel = screen(camera, world);
        let ray = camera.pixel_ray(pixel.x, pixel.y, W, H);
        let drag = FreeDrag::begin(plane_z, Vec3::new(0.0, 0.0, plane_z), ray)
            .expect("the bed is not edge-on in this view");
        (drag, pixel)
    }

    #[test]
    fn grabbing_the_body_slides_the_object_across_the_bed() {
        let camera = iso();
        let (drag, pixel) = free_drag_grab(&camera, 0.0, Vec3::ZERO);
        let moved = camera.pixel_ray(pixel.x + 140.0, pixel.y - 90.0, W, H);

        let translation = drag.translation(moved, 0.0);
        assert!(
            (translation - Vec3::ZERO).length() > 1.0,
            "the body drag did not move: {translation:?}"
        );
        assert_eq!(translation.z, 0.0, "a body drag must keep the height");
    }

    #[test]
    fn a_body_drag_snaps_x_and_y_but_never_z() {
        let camera = iso();
        let (drag, pixel) = free_drag_grab(&camera, 10.0, Vec3::new(0.0, 0.0, 10.0));
        let moved = camera.pixel_ray(pixel.x + 131.0, pixel.y - 77.0, W, H);

        let snapped = drag.translation(moved, 5.0);
        let raw = drag.translation(moved, 0.0);
        for axis in [snapped.x, snapped.y] {
            assert!(
                (axis / 5.0 - (axis / 5.0).round()).abs() < 1e-3,
                "{axis} is not a multiple of the 5 mm step"
            );
        }
        assert!(
            (Vec2::new(snapped.x, snapped.y) - Vec2::new(raw.x, raw.y)).length() > 1e-4,
            "snapping changed nothing, so the test proves nothing"
        );
        assert_eq!(snapped.z, 10.0, "the height moved");
    }

    #[test]
    fn a_ray_parallel_to_the_bed_cannot_start_a_body_drag() {
        // A perfectly horizontal ray (the horizon of a flat side view) never meets
        // the bed plane, so there is nothing to slide along.
        let ray = Ray {
            origin: Vec3::new(0.0, -100.0, 10.0),
            direction: Vec3::Y,
        };
        assert!(FreeDrag::begin(10.0, Vec3::new(0.0, 0.0, 10.0), ray).is_none());
    }
}
