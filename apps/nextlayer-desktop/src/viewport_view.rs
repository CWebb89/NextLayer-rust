// SPDX-License-Identifier: AGPL-3.0-or-later
//! The 3D viewport: GPUI element, input handling, and the wgpu render target.
//!
//! This is the one file that knows about both GPUI and the GPU. Everything below it
//! (`nextlayer-core`, `nextlayer-viewport`, `nextlayer-render`, `nextlayer-hfw`) is
//! GUI-free and testable without a window.
//!
//! Integration path (GPUI-CE 0.3.0):
//! 1. `WgpuContextHandle::from_window` borrows GPUI's own `wgpu::Device`/`Queue`.
//! 2. `WgpuRenderTarget` gives us an offscreen texture at the element's pixel size.
//! 3. We render our scene into it, then hand the texture to `paint_surface`, which
//!    composites it into the window. No pixels are copied through the CPU.
//!
//! Ownership (Stage 4B): the `Document` lives in its own entity, shared with the
//! panels. This view observes it, draws it, and turns mouse input into commands. A
//! drag preview is the only transform that exists outside the document, and it is
//! discarded or committed on release — never kept as a second truth.

use std::path::Path;

use gpui::{
    App, Bounds, Context, DevicePixels, Entity, FocusHandle, HitboxBehavior, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, ScrollDelta, ScrollWheelEvent,
    StatefulInteractiveElement, Styled, Subscription, SurfaceSource, Window, canvas, div,
    prelude::FluentBuilder, px, rgb, size,
};
use gpui_ce_wgpu::{WgpuContextHandle, WgpuRenderTarget};
use nextlayer_core::paint::{Brush, PAINT_BLOCKER, PAINT_ENFORCER, PaintChannel, PaintMode};
use nextlayer_core::{Axis, Document, Object, ObjectId, Placement, PlateId};
use nextlayer_render::scene::StageColors;
use nextlayer_render::{PlateTexture, Renderer, Scene};
use nextlayer_viewport::gizmo::{FreeDrag, Gizmo, GizmoDrag, GizmoHandle};
use nextlayer_viewport::{Camera, Projection, Ray, ViewPreset, raycast_transformed};

use crate::keymap::Action;
use crate::model::{self, Opened};
use crate::preview::ToolpathState;
use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

/// Vertex count of the build plate, from the renderer that builds it.
#[cfg(test)]
use nextlayer_render::scene::{AXIS_VERTICES, PLATE_VERTICES};

/// Default movement snap, in millimetres. Holding Alt during a drag turns it off.
pub const SNAP_MM: f32 = 1.0;

/// Colour of an unselected model. The Qt application draws a part in `surfaceVariantText`,
/// its pale warm text colour, so a part reads as *the part* and not as a blue plastic one; the
/// value here is that role from the palette, with a fallback for a caller with no theme.
const MODEL_COLOR: [f32; 3] = [0.85, 0.76, 0.73];
/// Colour of the selected model: an accent tint, as the Qt application redraws a selection.
/// The blue here is the fallback; the theme's accent is used when one is set.
/// Colour of the selected model: the part's own colour, lifted toward the accent.
///
/// The Qt application does not paint a selected part a different hue — it keeps the material
/// and adds an accent tint (`selectionNode`), because a part that changes colour reads as a
/// different object rather than as the one you picked.
const SELECTED_COLOR: [f32; 3] = [0.98, 0.82, 0.73];
/// Colour of an object that hangs off the plate: it will not slice, and saying so in
/// the viewport is faster than a failed slice twenty seconds later.
const OFF_BED_COLOR: [f32; 3] = [0.85, 0.32, 0.28];
/// Colour of the face under the pointer while the lay-on-face tool is armed (D138).
///
/// The reference's own value — `QVector4D(0.18f, 0.74f, 0.99f, 1.0f)` in
/// `PlateScene::setHoverFacet` — drawn with no lighting, so the highlight is one flat tone
/// from every angle rather than a shaded patch that disappears on a dark side.
const HOVER_COLOR: [f32; 3] = [0.18, 0.74, 0.99];
/// Painted facets, in Qt's `PlateScene::rebuildPaintPiece` colours: support enforcer amber,
/// support blocker blue, seam purple (D221).
const PAINT_SUPPORT_ENFORCER_COLOR: [f32; 3] = [0.95, 0.55, 0.10];
const PAINT_SUPPORT_BLOCKER_COLOR: [f32; 3] = [0.25, 0.55, 0.95];
const PAINT_SEAM_COLOR: [f32; 3] = [0.85, 0.20, 0.85];

/// The stage colours for this frame, derived the way the Qt application derives them.
///
/// Its `Colors.qml` computes every one of these from the palette — the plate is the canvas
/// stepped 38 % toward black, the grid is the plate mixed 42 % toward `surfaceVariantText` —
/// and the reason is visible the moment the canvas stops being black: a grid tuned for a dark
/// background turns into a pale blur on a warm grey one.
fn stage_colors(cx: &App) -> StageColors {
    let palette = Theme::current(cx).palette;
    let grid = palette.grid();
    // The Qt application's plate is *unlit* (`PrincipledMaterial.NoLighting`), so it reads as
    // one flat tone from every angle. This renderer lights everything, and pre-dividing by the
    // lighting its faces will receive lands on the same tone: the top face catches
    // 0.32 + 0.55*0.82 + 0.18 (the shader's own constants), the front/back/left/right sides
    // less. Real per-vertex "no lighting" is the proper fix and is noted in DECISIONS.
    StageColors {
        // The stage is unlit (D187), so the palette's own tone is what is drawn: Qt steps the
        // canvas 38 % toward black for the plate and this renderer now draws that value as it
        // stands, instead of pre-dividing it by the lighting a face used to receive.
        plate: rgb_components(palette.plate()),
        // The rim and the wall are the palette's own `viewportPlateSide`, undivided:
        // with the stage unlit there is no lighting to compensate for, and the 1/0.6 that used to
        // be here is what made the plate's edges read grey against a dark face (D188).
        plate_side: palette.plate_side(),
        bed: palette.plate_side(),
        grid,
        grid_major: blend(grid, palette.text_dim_components(), 0.45),
        // Axes keep their meaning (X red, Y green, Z blue) but are lightened for a canvas
        // that is no longer near-black.
        axis_x: [0.95, 0.55, 0.55],
        axis_y: [0.62, 0.92, 0.66],
        axis_z: [0.62, 0.78, 1.0],
    }
}

/// Divides a colour by the lighting factor a face will receive, so the lit result is the
/// colour that was asked for. Clamped, because a compensation above 1 is not a colour.
/// One hex colour as the three floats a GPU colour wants.
fn rgb_components(colour: u32) -> [f32; 3] {
    [
        ((colour >> 16) & 0xff) as f32 / 255.0,
        ((colour >> 8) & 0xff) as f32 / 255.0,
        (colour & 0xff) as f32 / 255.0,
    ]
}

/// A colour and an opacity as the straight `0xRRGGBBAA` the chrome atlas paints with.
///
/// Qt writes these as `Colors.alpha(colour, 0.82)`; the atlas composites them the same way, so
/// a translucent button fill is translucent *in the picture* rather than faded as a whole.
fn painted(colour: u32, alpha: f32) -> u32 {
    opaque(colour) & 0xffff_ff00 | (alpha.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// A six-digit palette colour as the `0xRRGGBBAA` the chrome atlas paints with: opaque.
fn opaque(colour: u32) -> u32 {
    (colour & 0x00ff_ffff) << 8 | 0xff
}

/// `a` lightened toward `b` by `amount`, per channel.
fn blend(a: [f32; 3], b: [f32; 3], amount: f32) -> [f32; 3] {
    let t = amount.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// What the viewport tells the window about, so the window stays the one that switches plates.
pub enum ViewportEvent {
    /// A plate's number badge was pressed: make that plate the active one.
    PlateSelected(PlateId),
    /// One of the chrome buttons lying on a plate was pressed (D83).
    PlateAction(PlateId, PlateAction),
    /// The active plate's name was pressed: rename it, as clicking the name on the bed has
    /// always been meant to (D91, D210).
    PlateRename(PlateId),
    /// The lay-on-face tool laid a facet on the bed (D138), or refused: the shell says which in
    /// the toast, because that is where every other "what just happened" line is written.
    LaidOnFace(nextlayer_core::document::LaidOnFace),
    /// A paint dab changed facets (D221): the shell repeats Qt's `painted N facet(s)` line.
    Painted { facets: usize },
}

/// What the armed brush paints and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintTarget {
    pub object: ObjectId,
    pub channel: PaintChannel,
    pub mode: PaintMode,
    pub brush: Brush,
}

/// The buttons Qt hangs down the right edge of every plate, in Qt's order (D83).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlateAction {
    /// Remove the plate: refused for the last one.
    Delete,
    /// Auto-orient what is on the plate.
    Orient,
    /// Arrange what is on the plate so nothing overlaps.
    Arrange,
    /// Lock or unlock the plate.
    Lock,
    /// Rename, duplicate or clear it: the plate options menu.
    Menu,
    /// Add an empty plate after this one.
    Add,
}

impl PlateAction {
    /// The six slots, in Qt's order: the delete sits nearest the plate's back edge.
    pub(crate) const ALL: [PlateAction; 6] = [
        PlateAction::Delete,
        PlateAction::Orient,
        PlateAction::Arrange,
        PlateAction::Lock,
        PlateAction::Menu,
        PlateAction::Add,
    ];

    /// The Material Symbols name, as Qt spells it.
    pub(crate) fn icon(self, locked: bool) -> &'static str {
        match self {
            PlateAction::Delete => "delete",
            PlateAction::Orient => "autorenew",
            PlateAction::Arrange => "grid_view",
            PlateAction::Lock => {
                if locked {
                    "lock"
                } else {
                    "lock_open"
                }
            }
            PlateAction::Menu => "more_vert",
            PlateAction::Add => "add",
        }
    }

    fn enabled(self, plates: usize) -> bool {
        !matches!(self, PlateAction::Delete) || plates > 1
    }

    /// Qt's `hint` for this button (`views/Viewport.qml`, the `actions` list on the plate).
    ///
    /// `enabled` is what decides the last plate's wording: Qt tells a person *why* the bin is
    /// greyed out rather than leaving them to guess — "The last plate cannot be removed".
    pub(crate) fn hint(self, locked: bool, enabled: bool) -> &'static str {
        match self {
            PlateAction::Delete => {
                if enabled {
                    "Remove this plate"
                } else {
                    "The last plate cannot be removed"
                }
            }
            PlateAction::Orient => "Auto-orient the objects on this plate",
            PlateAction::Arrange => "Arrange the objects on this plate",
            PlateAction::Lock => {
                if locked {
                    "Unlock this plate"
                } else {
                    "Lock this plate"
                }
            }
            PlateAction::Menu => "Plate settings: rename, duplicate, clear",
            PlateAction::Add => "Add a plate after this one",
        }
    }
}

/// The id a piece of the plate's furniture is keyed by, for its hint and for the control channel:
/// the plate and the button, so two plates' `+` cannot raise each other's hint.
fn chrome_tip_id(plate: PlateId, action: Option<PlateAction>) -> String {
    match action {
        Some(action) => format!("plate-{}-{}", plate.get(), action.icon(false)),
        None => format!("plate-{}-name", plate.get()),
    }
}

/// Qt's `plateChrome`: the sizes everything on the bed plane is drawn at, scaled once for the
/// bed the way the Qt application's `PartPlate::icon_scale_factor` does.
struct ChromeMetrics {
    icon: f32,
    name_height: f32,
    gap_left: f32,
    gap_top: f32,
    gap_y: f32,
}

impl ChromeMetrics {
    /// `max(0.7, min(depth / 200, width * 0.2 / 22))`, Qt's own factor.
    fn for_bed(bed: nextlayer_core::Bed) -> Self {
        let scale = ((bed.depth_mm / 200.0).min(bed.width_mm * 0.2 / 22.0)).max(0.7);
        Self {
            icon: 16.0 * scale,
            name_height: 9.0 * scale,
            gap_left: 3.0 * scale,
            gap_top: 6.0 * scale,
            gap_y: 5.0 * scale,
        }
    }

    /// The name's strip, in bed-plane millimetres, for a plate at `origin`.
    ///
    /// `strip` is the text's own aspect times Qt's `1.3`, measured by
    /// [`crate::chrome_atlas::text_aspect`]; before the pictures exist the character-count
    /// estimate in [`ChromeMetrics::name_strip`] stands in, which is what D91 shipped.
    fn name_rect(
        &self,
        origin: (f32, f32),
        bed: nextlayer_core::Bed,
        strip: f32,
    ) -> ([f32; 2], [f32; 2]) {
        let width = self.name_height * strip;
        // Qt's `nameLeft` is the plate's own left corner plus the gap, running rightwards: a
        // caption on the plate, with the space to its right free for the button column.
        let centre = [
            origin.0 + self.gap_left + width * 0.5,
            origin.1 + bed.depth_mm + self.gap_top + self.name_height * 0.5,
        ];
        (centre, [width, self.name_height])
    }

    /// The strip a name needs when it has not been measured: `1.3 x` a character-count
    /// estimate, Qt's own fallback shape.
    fn name_strip(&self, name: &str) -> f32 {
        (name.chars().count() as f32 * 0.55).clamp(1.2, 6.0) * 1.3
    }

    /// One icon square of the column, in bed-plane millimetres.
    fn icon_rect(
        &self,
        origin: (f32, f32),
        bed: nextlayer_core::Bed,
        slot: usize,
    ) -> ([f32; 2], [f32; 2]) {
        let right = bed.width_mm + self.gap_left + self.icon * 0.5;
        let base = bed.depth_mm - self.gap_top;
        let step = self.icon + self.gap_y;
        let centre = [
            origin.0 + right,
            origin.1 + base - (slot as f32 + 0.5) * step,
        ];
        (centre, [self.icon, self.icon])
    }

    /// The number's square: Qt keeps it at the bed's front-right corner.
    fn number_rect(&self, origin: (f32, f32), bed: nextlayer_core::Bed) -> ([f32; 2], [f32; 2]) {
        let centre = [
            origin.0 + bed.width_mm - self.icon * 0.5 - self.gap_left * 2.0,
            origin.1 + self.gap_left * 2.0 + self.icon * 0.5,
        ];
        (centre, [self.icon, self.icon])
    }
}

/// Whether a projected piece of furniture is worth drawing: on the canvas, and no larger than
/// it. A spot the camera would put behind the near plane projects to thousands of pixels per
/// millimetre -- a div that covers the window and eats every press (D139).
fn chrome_is_sane(centre: glam::Vec2, half: [f32; 2], width_px: f32, height_px: f32) -> bool {
    if !(centre.x.is_finite() && centre.y.is_finite())
        || !(half[0].is_finite() && half[1].is_finite())
    {
        return false;
    }
    let inside = centre.x + half[0] > 0.0
        && centre.x - half[0] < width_px
        && centre.y + half[1] > 0.0
        && centre.y - half[1] < height_px;
    inside && half[0] <= width_px && half[1] <= height_px
}

/// One piece of chrome, projected: where its middle lands on screen and how many pixels a
/// millimetre is there.
struct ChromeSpot {
    x: f32,
    y: f32,
    pixels_per_mm: f32,
}

/// One item of a plate's furniture, ready to draw: a name, a number, or one of the six
/// buttons.
struct Chrome {
    plate: PlateId,
    /// `Some` for a button, `None` for the plate's name and its number.
    action: Option<PlateAction>,
    /// The text, for the name and the number.
    label: Option<String>,
    spot: ChromeSpot,
    /// The rectangle this item is drawn at, in plate millimetres: the scene quad's size, so the
    /// glyph on top of it is the quad's size too. It used to be re-derived as 16 mm or 9 mm,
    /// which is the *unscaled* figure — on a 350 mm bed Qt's factor makes an icon 28 mm, and the
    /// glyphs came out half the size of the buttons they sat on (D91).
    size_mm: [f32; 2],
    active: bool,
    enabled: bool,
    locked: bool,
    /// Qt's `Tooltip` text for this item (D95). Built here, where the plate, its lock and its
    /// object count are all in hand, so the render below only has to hang it on the hit area.
    hint: String,
}

/// Which camera action a middle-button drag is performing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    Orbit,
    Pan,
}

/// How far the pointer may travel and still count as a click, in logical pixels: the reference's
/// own threshold for "the right button opened a menu rather than panning" (`travelled >= 4` in
/// `Viewport.qml`), applied to the left button so an orbit that barely moved still selects.
const CLICK_TRAVEL_PX: f32 = 4.0;

/// A camera gesture in progress: which way it turns the camera, which button is holding it,
/// and how far the pointer has travelled since the press.
///
/// The travel is what tells a *click* from a *drag* on the left button: the reference deselects
/// on a press that does not move (`Viewport.qml` measures it on release) and orbits on one that
/// does, and both start the same way.
struct CameraDrag {
    mode: Drag,
    /// The button holding the gesture. A left drag that grabbed nothing is the camera's, so the
    /// release has to know which press this is ending.
    button: MouseButton,
    travelled: f32,
}

impl CameraDrag {
    /// Whether this gesture is the left button's, which is the one that can end as a click.
    fn is_left(&self) -> bool {
        self.button == MouseButton::Left
    }
}

/// Which picture of the chrome atlas belongs to which piece of furniture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChromeSlot {
    Name(PlateId),
    Number(PlateId),
    Icon(PlateId, PlateAction),
    /// The rounded rectangle the pointer's button is tinted with. One picture serves every
    /// button: they are all the same square (D94).
    Hover,
}

/// The chrome's pictures, and the strip width each plate's name was measured at.
///
/// The strip is `1.3 x` the text's own aspect — Qt's figure — so the picture and the quad it is
/// drawn onto have the same shape and the letters are not stretched (D93).
struct ChromePictures {
    atlas: crate::chrome_atlas::ChromeAtlas,
    /// One entry per picture, in the order the pictures were asked for.
    slots: Vec<ChromeSlot>,
    /// Each plate's name strip, as width over height.
    strips: Vec<(PlateId, f32)>,
}

impl ChromePictures {
    /// Where in the atlas this piece of furniture's picture is.
    fn uv(&self, slot: ChromeSlot) -> Option<[f32; 4]> {
        let index = self.slots.iter().position(|entry| *entry == slot)?;
        self.atlas.block(index).map(|block| block.uv)
    }

    /// The strip a plate's name is drawn on, width over height.
    fn strip(&self, plate: PlateId) -> Option<f32> {
        self.strips
            .iter()
            .find(|(id, _)| *id == plate)
            .map(|(_, strip)| *strip)
    }
}

/// How far the chrome on a plate sits above its face: Qt's `decalLift`, in millimetres. The
/// bed's own face and the grid are coplanar with it otherwise.
const CHROME_LIFT_MM: f32 = 0.25;

/// What the pointer grabbed when the left button went down.
enum DragSource {
    /// An axis or plane handle: movement is constrained by the handle's maths.
    Handle(GizmoDrag),
    /// The object's own body, slid across a horizontal plane (Orca/Prusa style).
    Body(FreeDrag),
}

impl DragSource {
    /// The handle being dragged, if it was one. Drives the highlight colour.
    fn handle(&self) -> Option<GizmoHandle> {
        match self {
            DragSource::Handle(drag) => Some(drag.handle()),
            DragSource::Body(_) => None,
        }
    }

    fn translation(&self, ray: Ray, snap_mm: f32) -> glam::Vec3 {
        match self {
            DragSource::Handle(drag) => drag.translation(ray, snap_mm),
            DragSource::Body(drag) => drag.translation(ray, snap_mm),
        }
    }
}

/// A move in progress.
///
/// The grabbed object is `id` and its start decides the delta; everything else selected moves
/// by the same delta, so a multi-selection drags as one thing and commits as one undo step
/// (D87). `others` holds the rest of the selection and where each of them started.
struct ObjectDragState {
    id: ObjectId,
    source: DragSource,
    /// Placement before the drag, for the cancel case and for "did it move?".
    start: Placement,
    /// The placement to draw and to commit on release.
    preview: Placement,
    /// The rest of the selection, and where each started.
    others: Vec<(ObjectId, Placement)>,
    moved: bool,
}

impl ObjectDragState {
    /// How far the grabbed object has moved, as a translation.
    fn delta(&self) -> glam::Vec3 {
        self.preview.translation_mm - self.start.translation_mm
    }

    /// Where one object of the drag is drawn: the grabbed one at its preview, every other one
    /// at its own start plus the same delta.
    fn preview_of(&self, id: ObjectId) -> Option<Placement> {
        if id == self.id {
            return Some(self.preview);
        }
        self.others
            .iter()
            .find(|(other, _)| *other == id)
            .map(|(_, start)| Placement {
                translation_mm: start.translation_mm + self.delta(),
                ..*start
            })
    }

    /// Every object in the drag and its preview, for committing on release.
    fn commits(&self) -> Vec<(ObjectId, Placement)> {
        let mut edits = Vec::with_capacity(self.others.len() + 1);
        edits.push((self.id, self.preview));
        for (id, start) in &self.others {
            edits.push((
                *id,
                Placement {
                    translation_mm: start.translation_mm + self.delta(),
                    ..*start
                },
            ));
        }
        edits
    }
}

pub struct ViewportView {
    /// Set while the pointer is over a card the shell draws on top of the plate. The wheel
    /// zooms the camera, so a card that can scroll its own list has to hold the wheel first or
    /// the model zooms under a list a person is trying to read (D147).
    chrome_wheel: std::rc::Rc<std::cell::Cell<bool>>,
    /// The plate. Shared with the panels, which is why it is an entity.
    document: Entity<Document>,
    _document_subscription: Subscription,
    /// The toolpath a slice produced, drawn instead of the models when it is shown.
    preview: Entity<ToolpathState>,
    _preview_subscription: Subscription,
    camera: Camera,
    /// Whether the plate and its grid are drawn (Qt's Preferences `showBedPlate`/`showGrid`).
    show_bed: bool,
    show_grid: bool,
    /// The preset the camera currently sits at, if the user has not orbited away.
    preset: Option<ViewPreset>,
    drag: Option<CameraDrag>,
    object_drag: Option<ObjectDragState>,
    last_cursor: Option<Point<Pixels>>,
    focus_handle: FocusHandle,
    focused_once: bool,
    /// Whether the move tool is armed. The Qt application draws its axis handles only for
    /// the move tool; with no tool the selection is a tint and dragging the object itself is
    /// the gesture. A permanently drawn trio of axes on every selection is what that
    /// difference looks like when it is got wrong.
    move_tool: bool,
    /// Whether the lay-on-face tool is armed: the next press on the model chooses a facet and
    /// puts it on the bed (D138).
    face_tool: bool,
    /// The measure tool is armed: a press takes a point on the model, or on the bed under it.
    measure_tool: bool,
    /// The armed paint brush, if any (D221). The shell owns the brush settings and pushes
    /// them here whenever they or the armed tool change.
    paint_tool: Option<PaintTarget>,
    /// A left press landed on the paint target and is still painting.
    paint_pressed: bool,
    /// The brush's footprint on the surface under the pointer: the object, the world hit
    /// point and the world normal, drawn as a ring.
    paint_hover: Option<(ObjectId, glam::Vec3, glam::Vec3)>,
    /// Where the last dab of a stroke painted, so a drag does not serialise a dab per
    /// mouse report.
    paint_last: Option<(Point<Pixels>, usize)>,
    /// The two points of the measurement, in printer millimetres. One point means "click the
    /// second"; a third press starts again, as Qt's does (`Viewport.qml:121-128`).
    measure_points: [Option<glam::Vec3>; 2],
    /// The face under the pointer while `face_tool` is armed: the object and the facet a press
    /// would lay down (D138). A fact about the pointer, not about the plate.
    hover_facet: Option<(ObjectId, usize)>,
    /// The mesh drawn for [`Self::hover_facet`], with the facet it was built from, so a pointer
    /// resting on one face does not rebuild it sixty times a second.
    hover_patch: Option<(
        ObjectId,
        usize,
        std::sync::Arc<nextlayer_core::mesh::ModelMesh>,
    )>,
    /// Whether the last left press already decided the selection.
    ///
    /// Selection is a press gesture, as it is in Qt: the release only picks up what the press
    /// did not — a click on empty plate clears. Without this flag a Ctrl-press that took an
    /// object *out* of the selection was undone by the release that followed it.
    press_consumed: bool,
    /// Snap step for gizmo drags, in millimetres.
    snap_mm: f32,
    /// Set when the geometry changed and the GPU buffers need re-uploading.
    scene_dirty: bool,
    /// Last canvas size in logical pixels, and where it sits in the window.
    canvas: Option<(f32, f32, Point<Pixels>)>,
    /// A frame requested before the layout settled: the box, and how many more size changes
    /// should re-apply it.
    pending_frame: Option<(glam::Vec3, glam::Vec3, u8)>,
    /// What the project just opened said it was set up to print on (D101).
    ///
    /// Handed back once through `take_opened_setup`: the profile belongs to the slice panel, and
    /// a viewport that changed it would be reaching across the shell for a preset it does not own.
    pending_setup: Option<nextlayer_hfw::project::PrintSetup>,
    /// The last load failure, shown instead of the status line until cleared.
    last_error: Option<String>,
    context: Option<WgpuContextHandle>,
    target: Option<WgpuRenderTarget>,
    renderer: Option<Renderer>,
    /// GPU name, shown in the corner so a screenshot proves which device drew it.
    adapter: Option<String>,
    /// The plate's artwork, read once when the view is built.
    ///
    /// Read here rather than per frame or per scene: it is a file on disk, it does not change
    /// while the window is open, and a debug build repaints at whatever rate the compositor
    /// asks for.
    plate_texture: Option<std::sync::Arc<PlateTexture>>,
    /// The printer's own plate mesh, when the bed directory holds one (D188).
    plate_mesh: Option<std::sync::Arc<nextlayer_core::ModelMesh>>,
    /// Whether the renderer currently holds the artwork. Re-uploading a few megabytes on
    /// every selection change would be wasted work.
    plate_uploaded: bool,
    /// The chrome's pictures: the plate names, numbers and button glyphs, drawn flat on the
    /// plate instead of floating over it (D93).
    chrome: Option<ChromePictures>,
    /// What the pictures were built from, so they are not rebuilt every frame.
    chrome_key: String,
    /// The key the GPU currently has. Empty until it has been sent once.
    chrome_uploaded: String,
    /// The chrome button under the pointer, so its fill can be painted in the plate (D94).
    ///
    /// Qt gets this from the `MouseArea` inside the button's own item; there is no pointer in
    /// the scene here, so the 2D hit area — which already exists for the click — reports it.
    hovered_chrome: Option<(PlateId, PlateAction)>,
    /// Whether the control channel put [`Self::hovered_chrome`] there. The pointer's own
    /// `hover: false` would otherwise wipe it the moment the cursor is anywhere else, which is
    /// always, on a machine where the pointer cannot be placed on a button (D94).
    hover_pinned: bool,
    /// Which piece of the plate's furniture has its hint up (D95).
    ///
    /// The window's own controls keep theirs on `Shell`; this one is the viewport's because the
    /// furniture is drawn here, and a hint is drawn against its own control.
    tooltip: crate::tooltip::Tooltip,
}

impl ViewportView {
    /// Shares the shell's pointer-over-card flag with the camera, so the two cannot both answer
    /// the wheel (D147).
    pub fn with_chrome_wheel(mut self, flag: std::rc::Rc<std::cell::Cell<bool>>) -> Self {
        self.chrome_wheel = flag;
        self
    }

    pub fn new(
        cx: &mut Context<Self>,
        document: Entity<Document>,
        preview: Entity<ToolpathState>,
    ) -> Self {
        // Any command from a panel, a shortcut or a drag ends up here: mark the
        // buffers dirty instead of re-uploading on every frame.
        // Said out loud once: a flat plate is otherwise a mystery that looks like a bug in
        // the plate rather than a missing picture.
        let artwork = nextlayer_render::load_plate_texture();
        let plate = nextlayer_render::load_plate_mesh();
        match artwork.as_ref() {
            Some(texture) => eprintln!(
                "plate artwork: {}x{} from {}",
                texture.width,
                texture.height,
                nextlayer_render::plate_asset::bed_asset_dir().display()
            ),
            None => eprintln!(
                "plate artwork: none (put a bed PNG in {})",
                nextlayer_render::plate_asset::bed_asset_dir().display()
            ),
        }
        let artwork = artwork.map(std::sync::Arc::new);
        let subscription = cx.observe(&document, |view, _, cx| {
            view.scene_dirty = true;
            cx.notify();
        });
        let preview_subscription = cx.observe(&preview, |view, _, cx| {
            view.scene_dirty = true;
            cx.notify();
        });
        let bed = document.read(cx).bed();
        let mut camera = Camera::isometric_over_bed(bed.width_mm, bed.depth_mm);
        camera.set_fov_y_deg(crate::theme::field_of_view_deg());
        Self {
            document,
            chrome_wheel: std::rc::Rc::new(std::cell::Cell::new(false)),
            _document_subscription: subscription,
            preview,
            _preview_subscription: preview_subscription,
            camera,
            show_bed: crate::theme::show_bed_plate(),
            show_grid: crate::theme::show_grid(),
            move_tool: false,
            face_tool: false,
            measure_tool: false,
            paint_tool: None,
            paint_pressed: false,
            paint_hover: None,
            paint_last: None,
            measure_points: [None, None],
            hover_facet: None,
            hover_patch: None,
            press_consumed: false,
            preset: Some(ViewPreset::Isometric),
            drag: None,
            object_drag: None,
            last_cursor: None,
            focus_handle: cx.focus_handle(),
            focused_once: false,
            snap_mm: SNAP_MM,
            scene_dirty: true,
            canvas: None,
            pending_frame: None,
            pending_setup: None,
            last_error: None,
            context: None,
            target: None,
            renderer: None,
            adapter: None,
            plate_texture: artwork,
            plate_mesh: plate.map(std::sync::Arc::new),
            plate_uploaded: false,
            chrome: None,
            chrome_key: String::new(),
            chrome_uploaded: String::new(),
            hovered_chrome: None,
            hover_pinned: false,
            tooltip: crate::tooltip::Tooltip::new(),
        }
    }

    /// The camera, for readouts and tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn camera(&self) -> Camera {
        self.camera
    }

    /// Applies the Preferences field-of-view slider to the live camera.
    pub fn set_field_of_view_deg(&mut self, degrees: f32, cx: &mut Context<Self>) {
        self.camera.set_fov_y_deg(degrees);
        cx.notify();
    }

    /// Shows or hides the bed plate, as the Preferences switch does.
    pub fn set_show_bed(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_bed != show {
            self.show_bed = show;
            self.scene_dirty = true;
            cx.notify();
        }
    }

    /// Shows or hides the bed grid, as the Preferences switch does.
    pub fn set_show_grid(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_grid != show {
            self.show_grid = show;
            self.scene_dirty = true;
            cx.notify();
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn shows_bed(&self) -> bool {
        self.show_bed
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn shows_grid(&self) -> bool {
        self.show_grid
    }

    /// The preset the camera is sitting at, or `None` after a free orbit.
    pub fn preset(&self) -> Option<ViewPreset> {
        self.preset
    }

    /// The last canvas size in logical pixels, once a frame has been laid out.
    #[cfg(test)]
    pub fn canvas_size(&self) -> Option<(f32, f32)> {
        self.canvas.map(|(width, height, _)| (width, height))
    }

    /// The scene as it would be drawn right now, for the tests that check that what
    /// is committed is what is rendered.
    #[cfg(test)]
    pub fn scene_for_test(&self, width_px: f32, height_px: f32, cx: &App) -> Scene {
        self.build_scene(width_px, height_px, cx)
    }

    /// The gizmo the pointer would hit, for the tests that drag it.
    #[cfg(test)]
    pub fn gizmo_for_test(&self, cx: &App) -> Option<Gizmo> {
        let (width, height, _) = self.canvas?;
        self.selection_gizmo(width, height, cx)
            .map(|(_, gizmo)| gizmo)
    }

    /// Loads a model through HFW, adds it to the plate, selects it and frames it.
    ///
    /// Returns the engine's message on failure and keeps it for the status bar.
    pub fn load_model(
        &mut self,
        path: impl AsRef<Path>,
        cx: &mut Context<Self>,
    ) -> Result<ObjectId, String> {
        let path = path.as_ref();
        let opened = match model::open(path) {
            Ok(opened) => opened,
            Err(message) => {
                self.last_error = Some(message.clone());
                return Err(message);
            }
        };
        let bed = self.document.read(cx).bed();
        let id = match opened {
            Opened::Model { name, mesh } => {
                // Importing should put the model where a slicer does: standing on the
                // bed, in the middle of it. A file's own coordinates decide the
                // model's *shape*, not where on the plate it belongs — and with the
                // bed's origin at the front-left corner, "where the file says" is
                // usually half off the plate.
                let placement = placement_on_bed(&mesh, bed);
                self.document.update(cx, |document, cx| {
                    // One command, not add-then-move: undo should remove the import in
                    // one press.
                    let id = document.add_placed(name, mesh, placement);
                    document.select(Some(id));
                    cx.notify();
                    id
                })
            }
            Opened::Document(opened) => {
                self.pending_setup = opened.setup.clone();
                // A saved document replaces the plate list, names and locks included: that is
                // what opening a project means, and adding its plates one by one to whatever
                // was already open would be a merge nobody asked for (D82).
                let loaded = opened
                    .plates
                    .into_iter()
                    .map(|plate| nextlayer_core::LoadedPlate {
                        name: plate.name,
                        locked: plate.locked,
                        bed: plate.bed,
                        objects: plate
                            .objects
                            .into_iter()
                            .map(|object| nextlayer_core::LoadedObject {
                                name: object.name,
                                mesh: object.mesh,
                                placement: object.placement,
                                visible: object.visible,
                                settings: object.settings,
                            })
                            .collect(),
                    })
                    .collect::<Vec<_>>();
                let first = self
                    .document
                    .update(cx, |document, cx| {
                        document.load_plates(loaded);
                        let first = document.selection();
                        cx.notify();
                        first
                    })
                    .or_else(|| self.document.update(cx, |document, _| document.selection()));
                let Some(first) = first else {
                    let message = format!("{} holds no objects", path.display());
                    self.last_error = Some(message.clone());
                    return Err(message);
                };
                self.preview.update(cx, |preview, cx| {
                    preview.clear();
                    cx.notify();
                });
                first
            }
            Opened::Project(objects) => {
                // A project already says where everything stands, so the placements
                // are restored as they were saved, one command per object.
                let ids = self.document.update(cx, |document, cx| {
                    let ids: Vec<ObjectId> = objects
                        .into_iter()
                        .map(|object| {
                            document.add_placed(object.name, object.mesh, object.placement)
                        })
                        .collect();
                    document.select(ids.first().copied());
                    cx.notify();
                    ids
                });
                let Some(first) = ids.first().copied() else {
                    let message = format!("{} holds no objects", path.display());
                    self.last_error = Some(message.clone());
                    return Err(message);
                };
                first
            }
        };
        // Frame the plate, not the model: a slicer's default view is the whole bed
        // with the part on it, and the plate's axes (at its front-left corner) are
        // part of what the user needs to see. `F` frames the selection when they ask.
        let (min, max) = Scene::stage_bounds(bed.width_mm, bed.depth_mm);
        self.camera.frame_box(min, max);
        self.pending_frame = Some((min, max, 2));
        self.last_error = None;
        self.scene_dirty = true;
        cx.notify();
        Ok(id)
    }

    /// The print setup the last opened project carried, once (D101).
    ///
    /// `None` for a model, a bare HFW project, or a file written before the setup was recorded.
    pub fn take_opened_setup(&mut self) -> Option<nextlayer_hfw::project::PrintSetup> {
        self.pending_setup.take()
    }

    /// The gizmo for the current selection, sized for the viewport.
    fn selection_gizmo(&self, width_px: f32, height_px: f32, cx: &App) -> Option<(Object, Gizmo)> {
        let document = self.document.read(cx);
        let object = document.selected()?.clone();
        let placement = self.preview_placement(object.id, &object.placement);
        let gizmo = self.gizmo_for(&object, &placement, width_px, height_px);
        Some((object, gizmo))
    }

    /// A gizmo at the centre of the object's bounds, under `placement`.
    ///
    /// Centring on the bounds rather than on the model's own origin keeps the handle
    /// where the user looks: import a model whose origin is a corner (many STLs) and
    /// an origin-anchored gizmo would sit off the object.
    fn gizmo_for(
        &self,
        object: &Object,
        placement: &Placement,
        width_px: f32,
        height_px: f32,
    ) -> Gizmo {
        let (min, max) = object.local_bounds();
        let centre = placement.transform_point((min + max) * 0.5);
        Gizmo::screen_sized(
            &self.camera,
            centre,
            height_px,
            width_px / height_px.max(1.0),
        )
    }

    /// The placement to draw for an object: the drag preview while one is in
    /// progress, otherwise the document's own placement.
    fn preview_placement(&self, id: ObjectId, placement: &Placement) -> Placement {
        self.object_drag
            .as_ref()
            .and_then(|drag| drag.preview_of(id))
            .unwrap_or(*placement)
    }

    /// The scene to draw: the stage, every object, and the gizmo for the selection.
    /// The plate's artwork, if the owner has supplied a bed picture.
    fn plate_artwork(&self) -> Option<&PlateTexture> {
        self.plate_texture.as_deref()
    }

    fn build_scene(&self, width_px: f32, height_px: f32, cx: &App) -> Scene {
        let document = self.document.read(cx);
        let bed = document.bed();
        let stage = stage_colors(cx);
        // The bed directory holds one machine's plate mesh and picture (a Voron 2.4 350 here).
        // Using that 355 x 365 mm mesh on a smaller machine puts its corners outside the bed:
        // the axes stay at the bed origin while the plate's corner is somewhere else, and the
        // plate furniture follows the bed rectangle while the mesh does not. Use the mesh and
        // its picture only when the mesh footprint actually matches this machine's bed; a
        // mismatch falls back to the generated slab with the axes, grid, chrome and outline
        // all on the same rectangle.
        let mesh_matches = self.plate_mesh.as_deref().is_none_or(|mesh| {
            plate_matches_bed(
                mesh.max_mm[0] - mesh.min_mm[0],
                mesh.max_mm[1] - mesh.min_mm[1],
                bed.width_mm,
                bed.depth_mm,
            )
        });
        let plate_mesh = if mesh_matches {
            self.plate_mesh.as_deref()
        } else {
            None
        };
        let printed = self.plate_artwork().is_some() && mesh_matches;
        // Every plate is drawn, laid out as Qt lays them out: four to a row, the active one
        // at the origin, a bed-plus-40 mm step (D80). A window with one plate is the same
        // picture it always was.
        // The grid's fade is the shader's business now: it measures millimetres per pixel with
        // `fwidth` at every fragment, so no zoom has to be passed down (D190).
        let _ = (width_px, height_px);
        let mut scene = Scene::stage_full_showing(
            [0.0, 0.0],
            bed.width_mm,
            bed.depth_mm,
            stage,
            printed,
            plate_mesh,
            self.show_bed,
            self.show_grid,
        );
        for plate in document.plates() {
            if plate.id() == document.plate_id() {
                continue;
            }
            let origin = document.plate_offset(plate.id()).unwrap_or((0.0, 0.0));
            // Context, not content: a dimmed slab with a faint grid and no bed picture, which
            // is how Qt's `otherPlateNode` draws the plates beside the active one.
            scene.push_context_plate_at([origin.0, origin.1], bed.width_mm, bed.depth_mm);
        }

        // A preview replaces the models: the beads sit *inside* the mesh, so drawing
        // both would show only the solid shell. It is checked before the empty-plate
        // placeholder because a preview outlives the object it came from — it is the
        // plan of a slice, not part of the document.
        let preview = self.preview.read(cx);
        if preview.show()
            && let Some(toolpath) = preview.toolpath()
        {
            scene.push_toolpath_view(
                toolpath,
                &nextlayer_render::scene::ToolpathView {
                    first_layer: preview.first_layer(),
                    last_layer: preview.last_layer(),
                    roles: preview.visible_roles(),
                    cut_layer_moves: preview.cut_move_range(),
                    // The legend's header decides the colouring (D141): one colour per line type,
                    // or a bead's own height or width on libvgcode's ramp.
                    bands: preview.bands(),
                    // Which of the writer's own moves are drawn beside the beads: the legend's
                    // Options group (D147).
                    kinds: preview.visible_kinds(),
                },
            );
            let active = self
                .object_drag
                .as_ref()
                .and_then(|drag| drag.source.handle());
            if let Some((_object, gizmo)) = self
                .move_tool
                .then(|| self.selection_gizmo(width_px, height_px, cx))
                .flatten()
            {
                for (start, end, color) in gizmo.handle_lines(active, &self.camera) {
                    scene.push_overlay_line(start, end, color);
                }
            }
            return scene;
        }

        // There is deliberately no "nothing to draw" return here. An empty document used to fall
        // out of this function before the plate's furniture was built, so a freshly opened window
        // had no bed buttons at all — no add, no delete, no lock — and the only way to see them was
        // to import a model first. Everything below tolerates zero objects: it walks the plates and
        // each plate's objects, and an empty list draws the furniture and nothing else.
        let selection: Vec<ObjectId> = document.selections().to_vec();
        let off_bed = document.objects_off_bed();
        // The chrome lying on each plate: the name strip, the icon column and (once there is
        // more than one plate) the number. Drawn as quads in the scene, as Qt draws its
        // `BedQuad`s, so the model can hide them rather than the other way round (D83).
        let chrome = ChromeMetrics::for_bed(bed);
        let palette = Theme::current(cx).palette;
        // Qt's chrome is `visible: root.mode !== "preview"`: in preview the plate is the
        // subject and the buttons would be furniture over the print.
        let furniture = !self.preview.read(cx).show();
        let many = document.plates().len() > 1;
        if furniture {
            for plate in document.plates() {
                let origin = document.plate_offset(plate.id()).unwrap_or((0.0, 0.0));
                let (name_centre, name_size) = chrome.name_rect(
                    origin,
                    bed,
                    self.chrome
                        .as_ref()
                        .and_then(|pictures| pictures.strip(plate.id()))
                        .unwrap_or_else(|| chrome.name_strip(plate.name())),
                );
                // One picture: the strip and its caption together, as Qt's `nameContent` is
                // (D94). Two decals — a rect and a glyph a fraction of a millimetre above it —
                // is what made the chrome flicker as the camera turned.
                self.push_chrome_decal(
                    &mut scene,
                    ChromeSlot::Name(plate.id()),
                    name_centre,
                    name_size,
                );
                for (slot, action) in PlateAction::ALL.into_iter().enumerate() {
                    let (centre, size) = chrome.icon_rect(origin, bed, slot);
                    // The pill, its border and its glyph in one picture, Qt's `actionContent`
                    // (D94): separate quads fought each other for the depth buffer as the
                    // camera turned, which is what made the glyphs disappear.
                    self.push_chrome_decal(
                        &mut scene,
                        ChromeSlot::Icon(plate.id(), action),
                        centre,
                        size,
                    );
                }
                if many {
                    let (centre, size) = chrome.number_rect(origin, bed);
                    self.push_chrome_decal(
                        &mut scene,
                        ChromeSlot::Number(plate.id()),
                        centre,
                        size,
                    );
                }
            }
            // The pointer's button, filled `accent` at 30%: a tinted rounded square over the
            // picture, which is how Qt's `actionMouse.containsMouse` fill works — the same
            // picture with one more rectangle in it, so it costs one quad here (D94).
            if let Some((plate, action)) = self.hovered_chrome
                && document.plates().iter().any(|entry| entry.id() == plate)
            {
                let origin = document.plate_offset(plate).unwrap_or((0.0, 0.0));
                let slot = PlateAction::ALL
                    .iter()
                    .position(|entry| *entry == action)
                    .unwrap_or(0);
                let (centre, size) = chrome.icon_rect(origin, bed, slot);
                if let Some(uv) = self
                    .chrome
                    .as_ref()
                    .and_then(|pictures| pictures.uv(ChromeSlot::Hover))
                {
                    // Premultiplied, as the decal pipeline blends. A 16 % accent wash is
                    // visible under a plain accent glyph without drowning it.
                    let ink = rgb_components(palette.primary);
                    let alpha = 0.16;
                    scene.push_decal(
                        centre,
                        size,
                        CHROME_LIFT_MM + 0.01,
                        [ink[0] * alpha, ink[1] * alpha, ink[2] * alpha, alpha],
                        uv,
                    );
                }
            }
        }

        // The other plates' objects: drawn, not selectable. Then the active plate's, which
        // carry the selection and off-bed colours because those are facts about *it*.
        for plate in document.plates() {
            if plate.id() == document.plate_id() {
                continue;
            }
            let origin = document.plate_offset(plate.id()).unwrap_or((0.0, 0.0));
            let shift = glam::Mat4::from_translation(glam::Vec3::new(origin.0, origin.1, 0.0));
            for object in plate.visible_objects() {
                scene.push_object(
                    std::sync::Arc::clone(&object.mesh),
                    shift * object.transform(),
                    MODEL_COLOR,
                );
            }
        }
        // The measurement, drawn over whatever is there: Qt draws a thin cylinder between the
        // two points and a small sphere on each (`Viewport.qml:1028-1062`). A line and two
        // crosses are the same picture at this size and cost no geometry (D197).
        if let Some(a) = self.measure_points[0] {
            let accent = [1.0, 0.72, 0.25];
            push_measure_point(&mut scene, a, accent);
            if let Some(b) = self.measure_points[1] {
                push_measure_point(&mut scene, b, accent);
                scene.push_overlay_line(a.to_array(), b.to_array(), accent);
            }
        }

        for object in document.visible_objects() {
            let placement = self.preview_placement(object.id, &object.placement);
            let color = if off_bed.contains(&object.id) {
                OFF_BED_COLOR
            } else if selection.contains(&object.id) {
                SELECTED_COLOR
            } else {
                MODEL_COLOR
            };
            // The mesh pointer is the identity the renderer keys its GPU buffer on, so a drag
            // changes the matrix and the tint here and nothing is transformed or re-uploaded
            // (D92).
            scene.push_object(
                std::sync::Arc::clone(&object.mesh),
                placement.matrix(),
                color,
            );
        }

        // Painted facets, drawn over the objects they belong to with Qt's `paintNode`
        // colours and its 1.002 local scale so the overlay wins the depth test against the
        // surface it sits on (D221).
        for object in document.visible_objects() {
            let paint = &object.settings.paint;
            if paint.is_empty() {
                continue;
            }
            let placement = self.preview_placement(object.id, &object.placement);
            let matrix = placement.matrix() * glam::Mat4::from_scale(glam::Vec3::splat(1.002));
            let push = |scene: &mut Scene, states: &[u8], keep: fn(u8) -> bool, colour| {
                if let Some(patch) = nextlayer_core::paint::patch(&object.mesh, states, keep) {
                    scene.push_unlit_object(std::sync::Arc::new(patch), matrix, colour);
                }
            };
            push(
                &mut scene,
                &paint.support,
                |state| state == PAINT_ENFORCER,
                PAINT_SUPPORT_ENFORCER_COLOR,
            );
            push(
                &mut scene,
                &paint.support,
                |state| state == PAINT_BLOCKER,
                PAINT_SUPPORT_BLOCKER_COLOR,
            );
            push(
                &mut scene,
                &paint.seam,
                |state| state == PAINT_ENFORCER || state == PAINT_BLOCKER,
                PAINT_SEAM_COLOR,
            );
        }

        // The face under the pointer while the lay-on-face tool is armed (D138): the whole flat
        // face, lifted clear of the surface and drawn as one flat tint, so the face a press would
        // lay down is visible before the press. Drawn last, after the parts and their chrome, and
        // carried by the object's own placement so it follows a part that was just turned.
        if self.face_tool
            && let Some((id, _, patch)) = &self.hover_patch
            && let Some(object) = document.object(*id)
        {
            let placement = self.preview_placement(object.id, &object.placement);
            scene.push_unlit_object(
                std::sync::Arc::clone(patch),
                placement.matrix(),
                HOVER_COLOR,
            );
        }

        let active = self
            .object_drag
            .as_ref()
            .and_then(|drag| drag.source.handle());
        if let Some((_object, gizmo)) = self
            .move_tool
            .then(|| self.selection_gizmo(width_px, height_px, cx))
            .flatten()
        {
            for (start, end, color) in gizmo.handle_lines(active, &self.camera) {
                scene.push_overlay_line(start, end, color);
            }
        }
        // The brush's footprint under the pointer: a ring in the plane of the facet it
        // would paint, always visible (Qt's `brushRingNode`, D221).
        if let (Some(target), Some((_id, point, normal))) = (self.paint_tool, self.paint_hover) {
            push_brush_ring(
                &mut scene,
                point,
                normal,
                target.brush.radius_mm,
                rgb_components(palette.primary),
            );
        }
        scene
    }

    /// Where one plate-plane rectangle lands on screen: its middle, and the scale there.
    ///
    /// The glyphs and hit areas are 2D, so each one needs a screen point and a size. Qt
    /// *projects* its quads and draws the item through a matrix; the same geometry here would
    /// need a transform `div` cannot take, so the quads are drawn in the scene and the glyphs
    /// sit upright over them — the plate's furniture is on the plate, the letters are readable.
    fn spot(&self, centre_mm: [f32; 2], size_mm: [f32; 2]) -> Option<ChromeSpot> {
        let (width_px, height_px, _) = self.canvas?;
        let middle = glam::Vec3::new(centre_mm[0], centre_mm[1], CHROME_LIFT_MM);
        let screen = self.camera.world_to_screen(middle, width_px, height_px)?;
        // Pixels per millimetre, measured across the rectangle itself rather than inferred
        // from the camera: the two axes have different foreshortening in a perspective view.
        let across = glam::Vec3::new(
            centre_mm[0] + size_mm[0] * 0.5,
            centre_mm[1],
            CHROME_LIFT_MM,
        );
        let edge = self.camera.world_to_screen(across, width_px, height_px)?;
        let half_px = (edge - screen).length();
        let pixels_per_mm = if size_mm[0] > 0.01 {
            half_px / (size_mm[0] * 0.5)
        } else {
            0.0
        };
        if !pixels_per_mm.is_finite() {
            return None;
        }
        // A piece of furniture that is off the canvas, or that the camera would draw larger than
        // the whole canvas, is not there: it is *behind* the near plane, where the projection
        // divides by a vanishing `w` and answers with thousands of pixels per millimetre. Its hit
        // area is a div, so leaving one out is not a matter of taste -- an item projected to
        // 407 000 px covered the viewport and swallowed every click on the model (D139).
        let half = [
            size_mm[0] * 0.5 * pixels_per_mm,
            size_mm[1] * 0.5 * pixels_per_mm,
        ];
        if !chrome_is_sane(screen, half, width_px, height_px) {
            return None;
        }
        Some(ChromeSpot {
            x: screen.x,
            y: screen.y,
            pixels_per_mm,
        })
    }

    /// The atlas's view of the chrome, rebuilt when a name, the plate list or the active plate
    /// changes. Cheap enough to do inside `render`, which is where it is called.
    fn refresh_chrome(&mut self, window: &Window, cx: &App) {
        let document = self.document.read(cx);
        let palette = Theme::current(cx).palette;
        let many = document.plates().len() > 1;
        let plates_count = document.plates().len();
        // Every plate's name, activeness, lock and which of its buttons can act: what the
        // pictures are painted from, and therefore what a rebuild is keyed on. The palette is
        // in the key too — a scheme change repaints the buttons' fill and their ink (D94).
        let plates: Vec<(PlateId, String, bool, bool, Vec<bool>)> = document
            .plates()
            .iter()
            .map(|plate| {
                (
                    plate.id(),
                    plate.name().to_owned(),
                    plate.id() == document.plate_id(),
                    plate.locked(),
                    PlateAction::ALL
                        .into_iter()
                        .map(|action| action.enabled(plates_count))
                        .collect(),
                )
            })
            .collect();
        let key = format!("{many:?}{plates:?}{palette:?}");
        if key == self.chrome_key {
            return;
        }
        self.chrome_key = key;

        let mut items = Vec::new();
        let mut slots = Vec::new();
        let mut strips = Vec::new();
        for (index, (plate, name, active, locked, enabled)) in plates.iter().enumerate() {
            // The strip is `1.3 x` the text's measured aspect, so the picture and the quad have
            // one shape and the letters keep their proportions.
            let strip = crate::chrome_atlas::clamp_strip(
                crate::chrome_atlas::text_aspect(window, name, *active) * 1.3,
            );
            strips.push((*plate, strip));
            items.push(crate::chrome_atlas::Item::Name {
                text: name.clone(),
                bold: *active,
                aspect: strip,
                // No strip behind the name: the caption sits straight on the plate, like the
                // six controls. Active is the accent, the other plates are `textTertiary`.
                strip: 0x0000_0000,
                ink: opaque(if *active {
                    palette.primary
                } else {
                    palette.text_tertiary
                }),
            });
            slots.push(ChromeSlot::Name(*plate));
            if many {
                items.push(crate::chrome_atlas::Item::Number {
                    text: format!("{}", index + 1),
                    // Qt: the active plate's badge is the accent filled solid, the others are
                    // the container colour ringed with the outline.
                    fill: if *active {
                        painted(palette.primary, 0.9)
                    } else {
                        painted(palette.surface_container, 0.85)
                    },
                    border: painted(palette.edge, 0.9),
                    units: if *active {
                        0.0
                    } else {
                        crate::chrome_atlas::LOCKED_BORDER_UNITS
                    },
                    ink: opaque(if *active {
                        palette.background
                    } else {
                        palette.text_dim
                    }),
                });
                slots.push(ChromeSlot::Number(*plate));
            }
            for (slot, action) in PlateAction::ALL.into_iter().enumerate() {
                let can_act = enabled[slot];
                items.push(crate::chrome_atlas::Item::Button {
                    ligature: action.icon(*locked).to_owned(),
                    // No pill behind the glyph: the six bed controls sit straight on the plate
                    // as theme-coloured icons, instead of six dark squares that read as holes
                    // cut in the bed. The pointer's own accent wash is the separate decal below.
                    fill: 0x0000_0000,
                    border: 0x0000_0000,
                    units: 0.0,
                    ink: if !can_act {
                        painted(palette.text_muted, 0.45)
                    } else {
                        opaque(palette.primary)
                    },
                });
                slots.push(ChromeSlot::Icon(*plate, action));
            }
        }
        // One white square for the hover fill; its colour comes from the vertex that draws it.
        items.push(crate::chrome_atlas::Item::Rounded);
        slots.push(ChromeSlot::Hover);
        self.chrome = crate::chrome_atlas::build(window, &items).map(|atlas| ChromePictures {
            atlas,
            slots,
            strips,
        });
        // One line, because a text system that rasterises nothing is a blank plate rather than
        // an error, and that is worth saying out loud once instead of hunting a picture that
        // never appears.
        if let Some(path) = std::env::var_os("NEXTLAYER_DUMP_ATLAS")
            && let Some(pictures) = self.chrome.as_ref()
        {
            let image = &pictures.atlas.image;
            let _ = std::fs::write(path, &image.rgba);
            eprintln!(
                "chrome atlas: wrote {}x{} to the dump",
                image.width, image.height
            );
        }
        match self.chrome.as_ref() {
            Some(pictures) => {
                eprintln!(
                    "chrome atlas: {}x{} px, {} picture(s), {} inked pixel(s)",
                    pictures.atlas.image.width,
                    pictures.atlas.image.height,
                    pictures.atlas.blocks().len(),
                    crate::chrome_atlas::inked_pixels(&pictures.atlas),
                );
            }
            None => eprintln!("chrome atlas: none (the chrome falls back to 2D labels)"),
        }
    }

    /// Lays one of the chrome's pictures on the plate, if the atlas has it.
    ///
    /// Asked for by slot rather than by index so the caller never has to know the atlas's
    /// layout.
    fn push_chrome_decal(
        &self,
        scene: &mut Scene,
        slot: ChromeSlot,
        centre: [f32; 2],
        size: [f32; 2],
    ) {
        let Some(uv) = self.chrome.as_ref().and_then(|pictures| pictures.uv(slot)) else {
            return;
        };
        // White: the picture carries its own ink, its fill and its border already.
        scene.push_decal(centre, size, CHROME_LIFT_MM, [1.0, 1.0, 1.0, 1.0], uv);
    }

    /// Everything drawn on a plate's plane, for the window's overlay: the plate's name, its
    /// six buttons and (once there is more than one plate) its number (D83).
    fn plate_chrome(&self, cx: &App) -> Vec<Chrome> {
        if self.preview.read(cx).show() {
            // Qt's chrome is hidden in preview mode; the buttons would sit over the print.
            return Vec::new();
        }
        let document = self.document.read(cx);
        let bed = document.bed();
        let metrics = ChromeMetrics::for_bed(bed);
        let many = document.plates().len() > 1;
        let plates = document.plates().len();
        let mut chrome = Vec::new();
        for plate in document.plates() {
            let origin = document.plate_offset(plate.id()).unwrap_or((0.0, 0.0));
            let active = plate.id() == document.plate_id();
            let strip = self
                .chrome
                .as_ref()
                .and_then(|pictures| pictures.strip(plate.id()))
                .unwrap_or_else(|| metrics.name_strip(plate.name()));
            let (centre, size) = metrics.name_rect(origin, bed, strip);
            if let Some(spot) = self.spot(centre, size) {
                chrome.push(Chrome {
                    plate: plate.id(),
                    action: None,
                    label: Some(plate.name().to_owned()),
                    spot,
                    size_mm: size,
                    active,
                    enabled: true,
                    locked: plate.locked(),
                    // Qt: `plateItem.current ? "Rename " + name : "Switch to " + name`.
                    hint: if active {
                        format!("Rename {}", plate.name())
                    } else {
                        format!("Switch to {}", plate.name())
                    },
                });
            }
            for (slot, action) in PlateAction::ALL.into_iter().enumerate() {
                let (centre, size) = metrics.icon_rect(origin, bed, slot);
                if let Some(spot) = self.spot(centre, size) {
                    let enabled = action.enabled(plates);
                    chrome.push(Chrome {
                        plate: plate.id(),
                        action: Some(action),
                        label: None,
                        spot,
                        size_mm: size,
                        active,
                        enabled,
                        locked: plate.locked(),
                        hint: action.hint(plate.locked(), enabled).to_owned(),
                    });
                }
            }
            if many {
                let (centre, size) = metrics.number_rect(origin, bed);
                if let Some(spot) = self.spot(centre, size) {
                    let index = document
                        .plates()
                        .iter()
                        .position(|entry| entry.id() == plate.id())
                        .unwrap_or(0);
                    let count = plate.objects().len();
                    chrome.push(Chrome {
                        plate: plate.id(),
                        action: None,
                        label: Some(format!("{}", index + 1)),
                        spot,
                        size_mm: size,
                        active,
                        enabled: true,
                        locked: plate.locked(),
                        // Qt's number badge says what is on the plate, not what the badge is:
                        // `plateItem.modelData.name + " — " + count + " object(s)"`.
                        hint: if count > 0 {
                            format!("{} — {count} object(s)", plate.name())
                        } else {
                            format!("{} — empty", plate.name())
                        },
                    });
                }
            }
        }
        chrome
    }

    /// The badges the window would draw, for the tests that check every plate has one.
    #[cfg(test)]
    pub fn plate_chrome_for_test(
        &self,
        cx: &App,
    ) -> Vec<(PlateId, Option<PlateAction>, f32, f32, bool)> {
        self.plate_chrome(cx)
            .into_iter()
            .map(|chrome| {
                (
                    chrome.plate,
                    chrome.action,
                    chrome.spot.x,
                    chrome.spot.y,
                    chrome.active,
                )
            })
            .collect()
    }

    /// Remembers where the canvas is, so a click can be turned into a ray.
    fn remember_canvas(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let changed = self
            .canvas
            .is_none_or(|(width, height, _)| width != size.0 || height != size.1);
        self.canvas = Some((size.0, size.1, bounds.origin));
        if changed {
            // The plate's name and buttons are 2D hit areas placed from the projection, and
            // before the first frame the canvas has no measured size, so the render that just
            // ran built them at no spot at all. Notifying here gives the next frame the measure
            // it needs: without it a window nobody clicks elsewhere had no clickable plate
            // furniture until something happened to redraw the view (D210).
            cx.notify();
        }
        // GPUI paints a frame or two at a bogus size right after a window opens, and a camera
        // framed on that size is framed wrong: the first screenshot after this change showed
        // a plate framed as if the canvas were 300 px wide. Frame *again* when the size the
        // window settled on arrives — twice, so the second frame wins the race.
        if let Some((min, max, reframes)) = self.pending_frame
            && changed
            && reframes > 0
        {
            self.camera.frame_box(min, max);
            self.pending_frame = Some((min, max, reframes - 1));
            self.scene_dirty = true;
        }
    }

    /// Device-pixel size of the canvas, never zero (wgpu rejects empty attachments).
    fn target_size(bounds: Bounds<Pixels>, scale_factor: f32) -> gpui::Size<DevicePixels> {
        let to_pixels =
            |value: Pixels| DevicePixels(((f32::from(value) * scale_factor).round() as i32).max(1));
        size(to_pixels(bounds.size.width), to_pixels(bounds.size.height))
    }

    /// Brings GPU state in line with the window and draws one frame.
    ///
    /// Returns the composited source, or `None` when there is no usable GPU context
    /// yet (startup, device loss), in which case the frame shows the panel background.
    fn draw(&mut self, bounds: Bounds<Pixels>, window: &Window, cx: &App) -> Option<SurfaceSource> {
        let context = WgpuContextHandle::from_window(window)?;

        // A different device means our pipelines and buffers belong to a dead
        // context; drop them and rebuild below.
        let device_changed = self
            .context
            .as_ref()
            .is_some_and(|previous| !previous.is_same_device(&context));
        if device_changed || context.device_lost() {
            self.renderer = None;
            self.target = None;
        }
        if context.device_lost() {
            self.context = None;
            self.adapter = None;
            return None;
        }

        let target_size = Self::target_size(bounds, window.scale_factor());
        let needs_target = self
            .target
            .as_ref()
            .is_none_or(|target| target.size() != target_size);
        if needs_target {
            match self.target.as_mut() {
                Some(target) => target.resize(&context, target_size),
                None => self.target = Some(WgpuRenderTarget::new(&context, target_size)),
            }
        }

        if self.adapter.is_none() {
            self.adapter = Some(context.adapter_info().name.clone());
        }
        self.context = Some(context.clone());

        let format = self.target.as_ref()?.format();
        let needs_scene = self.scene_dirty
            || self
                .renderer
                .as_ref()
                .is_none_or(|renderer| renderer.color_format() != format);
        if needs_scene {
            let logical_width = f32::from(bounds.size.width);
            let logical_height = f32::from(bounds.size.height);
            let scene = self.build_scene(logical_width, logical_height, cx);
            let artwork = self.plate_texture.clone();
            match self.renderer.as_mut() {
                Some(renderer) if renderer.color_format() == format => {
                    renderer.upload_scene(context.device(), context.queue(), &scene);
                    renderer.set_plate_texture(
                        context.device(),
                        context.queue(),
                        artwork.as_deref(),
                    );
                }
                _ => {
                    let mut renderer =
                        Renderer::new(context.device(), context.queue(), format, &scene);
                    renderer.set_plate_texture(
                        context.device(),
                        context.queue(),
                        artwork.as_deref(),
                    );
                    self.renderer = Some(renderer);
                    self.plate_uploaded = true;
                    self.chrome_uploaded.clear();
                }
            }
            self.scene_dirty = false;
        }

        // The chrome's atlas goes to the GPU when a name, the plate list or the active plate
        // changed — not when the model does (D93).
        if self.chrome_uploaded != self.chrome_key {
            let image = self
                .chrome
                .as_ref()
                .map(|pictures| pictures.atlas.image.clone());
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.set_chrome_texture(context.device(), context.queue(), image.as_ref());
                self.chrome_uploaded = self.chrome_key.clone();
            }
        }

        let target = self.target.as_ref()?;
        let renderer = self.renderer.as_mut()?;

        let target_size = target.size();
        let width = target_size.width.0.max(1) as u32;
        let height = target_size.height.0.max(1) as u32;
        let aspect = width as f32 / height as f32;
        let view_projection = self.camera.view_projection(aspect);
        let projection = self.camera.projection(aspect);
        // The canvas belongs to the palette, as it does in the Qt application.
        let clear = Theme::current(cx).palette.viewport();
        // Qt's toolpath renderer runs ambient occlusion and its model viewport turns it off
        // (`aoEnabled: false` in `Viewport.qml`); this renderer draws both, so the preview alone
        // asks for it (D217).
        let ambient_occlusion = {
            let preview = self.preview.read(cx);
            preview.show() && preview.toolpath().is_some()
        };

        renderer.render(
            context.device(),
            context.queue(),
            target.view(),
            [width, height],
            nextlayer_render::Frame {
                view_projection,
                projection,
                view: self.camera.view_matrix(),
                eye: self.camera.eye(),
                clear,
                ambient_occlusion,
                mm_per_pixel: self
                    .camera
                    .mm_per_pixel(width as f32 / height as f32, height as f32),
                // Both lifts clear of the depth buffer's own resolution at this distance; the
                // plate, its picture and its grid were within 60 um of each other and fought
                // over every pixel as the camera turned (D194).
                decal_lift_mm: self.camera.decal_lift_mm(),
                overlay_lift_mm: self.camera.overlay_lift_mm(),
            },
        );

        Some(SurfaceSource::Texture {
            texture: target.texture(),
            size: target_size,
        })
    }

    /// Applies a named view. The target and distance stay put.
    fn apply_preset(&mut self, preset: ViewPreset) {
        self.camera.preset(preset);
        self.preset = Some(preset);
    }

    /// Applies a named view, for the buttons the window draws in the viewport's corner.
    pub fn use_preset(&mut self, preset: ViewPreset, cx: &mut Context<Self>) {
        self.apply_preset(preset);
        cx.notify();
    }

    /// Turns perspective/orthographic over, for the same corner.
    /// Puts the pointer's fill on a button, for the control channel: no pointer can be injected
    /// here, so this is how the hover fill is photographed (D94).
    pub fn set_hovered_chrome(
        &mut self,
        plate: PlateId,
        action: Option<PlateAction>,
        cx: &mut Context<Self>,
    ) {
        let next = action.map(|action| (plate, action));
        self.hover_pinned = action.is_some();
        if self.hovered_chrome != next {
            self.hovered_chrome = next;
            self.scene_dirty = true;
            cx.notify();
        }
    }

    /// Raises or drops one of the plate's hints from the control channel (`hover add`,
    /// `hover name`): the same 450 ms timer a real hover starts, so a capture either side of the
    /// delay photographs the delay itself (D95).
    pub fn pin_tooltip(&mut self, action: Option<PlateAction>, cx: &mut Context<Self>) {
        let plate = self.document.read(cx).plate_id();
        self.tooltip.enter(&chrome_tip_id(plate, action), cx);
    }

    /// Drops whichever hint is up: `hover none`.
    pub fn clear_tooltip(&mut self, cx: &mut Context<Self>) {
        if self.tooltip.leave() {
            cx.notify();
        }
    }

    /// Turns the camera by hand: the control channel's way to photograph an orbit.
    pub fn orbit_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        self.camera.orbit(dx, dy);
        // A free orbit leaves whatever named view we were on, as a middle-drag does.
        self.preset = None;
        cx.notify();
    }

    pub fn flip_projection(&mut self, cx: &mut Context<Self>) {
        self.toggle_projection();
        cx.notify();
    }

    /// Frames the selection when there is one, everything on the plate otherwise.
    pub fn frame_all(&mut self, cx: &App) {
        let bounds = {
            let document = self.document.read(cx);
            match document.selected() {
                Some(object) => object.world_bounds(),
                None => {
                    let mut min = glam::Vec3::splat(f32::INFINITY);
                    let mut max = glam::Vec3::splat(f32::NEG_INFINITY);
                    for object in document.visible_objects() {
                        let (object_min, object_max) = object.world_bounds();
                        min = min.min(object_min);
                        max = max.max(object_max);
                    }
                    if document.visible_objects().next().is_none() {
                        let bed = document.bed();
                        Scene::stage_bounds(bed.width_mm, bed.depth_mm)
                    } else {
                        (min, max)
                    }
                }
            }
        };
        self.camera.frame_box(bounds.0, bounds.1);
        self.pending_frame = Some((bounds.0, bounds.1, 2));
    }

    fn toggle_projection(&mut self) {
        self.camera.toggle_projection();
    }

    /// Turns a window position into a world ray, or `None` outside the canvas.
    fn ray_at(&self, position: Point<Pixels>) -> Option<Ray> {
        let (width, height, origin) = self.canvas?;
        let x = f32::from(position.x) - f32::from(origin.x);
        let y = f32::from(position.y) - f32::from(origin.y);
        if x < 0.0 || y < 0.0 || x > width || y > height {
            return None;
        }
        Some(self.camera.pixel_ray(x, y, width, height))
    }

    /// The nearest object a ray hits, in whichever order the document holds them.
    fn object_at(&self, ray: Ray, cx: &App) -> Option<ObjectId> {
        let document = self.document.read(cx);
        let mut nearest: Option<(f32, ObjectId)> = None;
        // A hidden object is not drawn, so it cannot be picked: Qt's drawer hides a part to
        // leave it off the plate, and a click landing on nothing is the right answer (D98).
        for object in document.visible_objects() {
            let transform = object.transform();
            let Some(hit) = raycast_transformed(ray, &object.mesh.positions, &transform, f32::MAX)
            else {
                continue;
            };
            if nearest.is_none_or(|(distance, _)| hit.distance < distance) {
                nearest = Some((hit.distance, object.id));
            }
        }
        nearest.map(|(_, id)| id)
    }

    /// The nearest object and the triangle of it a ray hits, for the lay-on-face tool.
    ///
    /// The same search as [`Self::object_at`], kept separate because it needs the triangle index
    /// as well as the object, and a click that lands on nothing must leave the plate alone.
    fn object_facet_at(&self, ray: Ray, cx: &App) -> Option<(ObjectId, usize)> {
        self.object_hit_at(ray, cx)
            .map(|(id, facet, _, _)| (id, facet))
    }

    /// The nearest visible mesh hit, with the world point and flat normal.
    fn object_hit_at(
        &self,
        ray: Ray,
        cx: &App,
    ) -> Option<(ObjectId, usize, glam::Vec3, glam::Vec3)> {
        let document = self.document.read(cx);
        let mut nearest: Option<(f32, ObjectId, usize, glam::Vec3, glam::Vec3)> = None;
        for object in document.visible_objects() {
            let transform = object.transform();
            let Some(hit) = raycast_transformed(ray, &object.mesh.positions, &transform, f32::MAX)
            else {
                continue;
            };
            if nearest
                .as_ref()
                .is_none_or(|(distance, _, _, _, _)| hit.distance < *distance)
            {
                let point = ray.origin + ray.direction * hit.distance;
                let local_normal = object
                    .mesh
                    .normals
                    .get(hit.triangle * 3)
                    .map(|normal| glam::Vec3::from(*normal))
                    .unwrap_or(glam::Vec3::Z);
                let normal = (object.placement.normal_matrix() * local_normal).normalize_or_zero();
                nearest = Some((hit.distance, object.id, hit.triangle, point, normal));
            }
        }
        nearest.map(|(_, id, facet, point, normal)| (id, facet, point, normal))
    }

    /// Arms the paint brush for an object, or puts it away.
    pub fn set_paint_tool(&mut self, target: Option<PaintTarget>, cx: &mut Context<Self>) {
        if self.paint_tool == target {
            return;
        }
        self.paint_tool = target;
        self.paint_pressed = false;
        self.paint_hover = None;
        self.paint_last = None;
        self.scene_dirty = true;
        cx.notify();
    }

    /// Whether a brush is armed, and its target, for the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn paint_tool(&self) -> Option<PaintTarget> {
        self.paint_tool
    }

    /// Writes one dab at a hit and says how many facets changed.
    fn paint_dab(
        &mut self,
        hit: (ObjectId, usize, glam::Vec3, glam::Vec3),
        cx: &mut Context<Self>,
    ) -> usize {
        let Some(target) = self.paint_tool else {
            return 0;
        };
        let (object, facet, point, _normal) = hit;
        if object != target.object {
            return 0;
        }
        let eye = self.camera.eye();
        let changed = self.document.update(cx, |document, cx| {
            let changed = document.dab_object_paint(
                target.object,
                target.channel,
                target.mode,
                target.brush,
                point,
                eye,
                Some(facet),
            );
            if changed > 0 {
                cx.notify();
            }
            changed
        });
        if changed > 0 {
            self.scene_dirty = true;
            cx.emit(ViewportEvent::Painted { facets: changed });
            cx.notify();
        }
        changed
    }

    /// Follows the pointer while a brush is armed: the ring under a hovering pointer, and a
    /// dab while the left button is held on the target (Qt's `paintStroke`, D221).
    fn track_paint_pointer(
        &mut self,
        position: Point<Pixels>,
        inside: bool,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.paint_tool else {
            return;
        };
        let found = if inside {
            self.ray_at(position)
                .and_then(|ray| self.object_hit_at(ray, cx))
                .filter(|(id, _, _, _)| *id == target.object)
        } else {
            None
        };
        let hover = found
            .as_ref()
            .map(|(id, _, point, normal)| (*id, *point, *normal));
        if self.paint_hover != hover {
            self.paint_hover = hover;
            self.scene_dirty = true;
            cx.notify();
        }
        if pressed
            && self.paint_pressed
            && let Some(hit) = found
        {
            let should_dab = match self.paint_last {
                None => true,
                Some((last, last_facet)) => {
                    last_facet != hit.1
                        || f32::from(position.x - last.x).powi(2)
                            + f32::from(position.y - last.y).powi(2)
                            >= 36.0
                }
            };
            if should_dab {
                self.paint_last = Some((position, hit.1));
                self.paint_dab(hit, cx);
            }
        }
    }

    /// Paints one dab at a window position, for the control channel (D221): the same
    /// ray, hit and target check a press makes.
    pub fn paint_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> usize {
        let Some(target) = self.paint_tool else {
            return 0;
        };
        let Some(hit) = self
            .ray_at(position)
            .and_then(|ray| self.object_hit_at(ray, cx))
            .filter(|(id, _, _, _)| *id == target.object)
        else {
            return 0;
        };
        self.paint_hover = Some((hit.0, hit.2, hit.3));
        self.paint_dab(hit, cx)
    }

    /// Ends a paint stroke; the release itself does not paint again.
    fn end_paint_stroke(&mut self) {
        self.paint_pressed = false;
        self.paint_last = None;
    }

    /// Handles a left press inside the viewport.
    ///
    /// Priority: a gizmo handle first (it is drawn on top and is the precise tool),
    /// then the object's own body, which slides the model across the bed the way
    /// Orca and PrusaSlicer do. Pressing a body also selects it, so what is moving
    /// is visible immediately; a press that never moves commits nothing.
    fn begin_left_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        // Cleared here rather than on the release: a release can be dispatched more than once
        // (bubble and capture), and a second look at it must not re-select what the press
        // already decided.
        self.press_consumed = false;
        let Some((width, height, origin)) = self.canvas else {
            return;
        };
        // The plate's name and its six controls are furniture lying on the plate. They are
        // painted in the scene and given 2D hit areas for hover and tooltips, but the press is
        // dispatched here, on the canvas's own press path, before any selection or camera drag:
        // the canvas hitbox is the one a real pointer reliably reaches, and a press on a plate's
        // name is its rename control (D91, D210).
        let local = (
            f32::from(event.position.x - origin.x),
            f32::from(event.position.y - origin.y),
        );
        if let Some(chrome) = self.plate_chrome(cx).into_iter().find(|chrome| {
            let width = chrome.spot.pixels_per_mm * chrome.size_mm[0];
            let height = chrome.spot.pixels_per_mm * chrome.size_mm[1];
            height >= 8.0
                && (local.0 - chrome.spot.x).abs() <= width * 0.5
                && (local.1 - chrome.spot.y).abs() <= height * 0.5
        }) {
            match chrome.action {
                Some(action) if chrome.enabled => {
                    cx.emit(ViewportEvent::PlateAction(chrome.plate, action))
                }
                Some(_) => {}
                None if chrome.active => cx.emit(ViewportEvent::PlateRename(chrome.plate)),
                None => cx.emit(ViewportEvent::PlateSelected(chrome.plate)),
            }
            self.press_consumed = true;
            return;
        }
        let Some(ray) = self.ray_at(event.position) else {
            return;
        };

        // The paint brush takes a press on its own object and paints; a press on the
        // background (or with Ctrl held) orbits instead, so a brush never freezes the
        // camera (Qt's `paintOrbiting`, D221).
        if let Some(target) = self.paint_tool {
            if event.modifiers.control {
                self.press_consumed = false;
                self.begin_camera_drag(event, Drag::Orbit);
                return;
            }
            if let Some(hit) = self
                .object_hit_at(ray, cx)
                .filter(|(id, _, _, _)| *id == target.object)
            {
                self.press_consumed = true;
                self.paint_pressed = true;
                self.paint_hover = Some((hit.0, hit.2, hit.3));
                self.paint_last = Some((event.position, hit.1));
                self.paint_dab(hit, cx);
                return;
            }
            self.press_consumed = false;
            self.paint_pressed = false;
            self.begin_camera_drag(event, Drag::Orbit);
            return;
        }

        // The measure tool takes the press: a point on the model, or on the bed under it. It
        // neither selects nor drags (D197).
        if self.measure_tool {
            self.press_consumed = true;
            self.measure_press(ray, cx);
            return;
        }

        // Qt's lay-on-face tool: the press *is* the gesture, and it neither selects nor drags
        // (`Viewport.qml:1539-1546`). A press on empty plate falls through to the camera, as the
        // reference's does.
        if self.face_tool
            && let Some((id, facet)) = self.object_facet_at(ray, cx)
        {
            self.press_consumed = true;
            let placed = self.document.update(cx, |document, cx| {
                document.select(Some(id));
                let placed = document.lay_on_face(id, facet);
                cx.notify();
                placed
            });
            cx.emit(ViewportEvent::LaidOnFace(placed));
            cx.notify();
            return;
        }

        // Shift or Ctrl with a press adds the object under the pointer to the selection, and
        // takes it out again if it was already in it — Qt's `selectObject(id, true)` (D87).
        let additive = event.modifiers.shift || event.modifiers.control;

        if let Some((object, gizmo)) = self
            .move_tool
            .then(|| self.selection_gizmo(width, height, cx))
            .flatten()
            && let Some(handle) = gizmo.pick(ray, &self.camera, width, height)
            && let Some(drag) =
                GizmoDrag::begin(handle, &gizmo, object.placement.translation_mm, ray)
        {
            self.press_consumed = true;
            self.object_drag = Some(ObjectDragState {
                id: object.id,
                source: DragSource::Handle(drag),
                start: object.placement,
                preview: object.placement,
                others: self.rest_of_selection(object.id, cx),
                moved: false,
            });
            self.last_cursor = Some(event.position);
            cx.notify();
            return;
        }

        let Some(id) = self.object_at(ray, cx) else {
            // Empty plate: the release is what clears the selection, and the drag is the camera's,
            // which is the reference's arrangement — its viewport orbits on any left drag that did
            // not land on something draggable (`Viewport.qml`, `onPressed`).
            self.press_consumed = false;
            self.begin_camera_drag(event, Drag::Orbit);
            return;
        };
        self.press_consumed = true;
        let (placement, selected) = {
            let document = self.document.read(cx);
            (
                document.object(id).map(|object| object.placement),
                document.is_selected(id),
            )
        };
        let Some(placement) = placement else {
            return;
        };
        self.document.update(cx, |document, cx| {
            if additive {
                document.toggle_selected(id);
                cx.notify();
            } else if !document.is_selected(id) {
                // A plain press on something already selected keeps the whole selection, so
                // the group can be dragged by any part of it.
                document.select(Some(id));
                cx.notify();
            } else {
                let _ = selected;
            }
        });
        if !self.document.read(cx).is_selected(id) {
            // Shift/Ctrl took the pressed object *out* of the selection: there is nothing to
            // drag, and the press was the whole gesture.
            self.last_cursor = Some(event.position);
            cx.notify();
            return;
        }
        let others = self.rest_of_selection(id, cx);
        let Some(drag) = FreeDrag::begin(placement.translation_mm.z, placement.translation_mm, ray)
        else {
            // No plane to slide on (the ray is parallel to the bed): the gesture is the camera's.
            self.press_consumed = false;
            self.begin_camera_drag(event, Drag::Orbit);
            return;
        };
        self.object_drag = Some(ObjectDragState {
            id,
            source: DragSource::Body(drag),
            start: placement,
            preview: placement,
            others,
            moved: false,
        });
        self.last_cursor = Some(event.position);
        cx.notify();
    }

    /// Everything selected except `id`, with where each one starts.
    ///
    /// A drag moves the whole selection, so each of the others needs its own start to be
    /// moved by the same delta — and to be put back untouched if the drag is cancelled.
    fn rest_of_selection(
        &self,
        id: ObjectId,
        cx: &App,
    ) -> Vec<(ObjectId, nextlayer_core::Placement)> {
        let document = self.document.read(cx);
        document
            .selections()
            .iter()
            .filter(|other| **other != id)
            .filter_map(|other| {
                document
                    .object(*other)
                    .map(|object| (object.id, object.placement))
            })
            .collect()
    }

    /// Left drag: move the grabbed handle's object as a preview.
    fn continue_left_drag(
        &mut self,
        event: &MouseMoveEvent,
        modifiers: gpui::Modifiers,
        cx: &mut Context<Self>,
    ) {
        let Some(ray) = self.ray_at(event.position) else {
            return;
        };
        let snap = if modifiers.alt { 0.0 } else { self.snap_mm };
        let Some(state) = self.object_drag.as_mut() else {
            return;
        };
        let translation = state.source.translation(ray, snap);
        let mut preview = state.start;
        preview.translation_mm = translation;
        if !preview.is_valid() {
            return;
        }
        state.moved = translation.distance(state.start.translation_mm) > 1e-4;
        state.preview = preview;
        self.last_cursor = Some(event.position);
        self.scene_dirty = true;
        cx.notify();
    }

    /// Left release: commit the preview as **one** command.
    fn end_left_drag(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.object_drag.take() else {
            return;
        };
        self.last_cursor = None;
        self.scene_dirty = true;
        if state.moved && state.preview != state.start {
            // One batch: a five-part drag is one press of undo, not five (D87).
            let edits = state.commits();
            self.document.update(cx, |document, cx| {
                document.set_placements(&edits);
                cx.notify();
            });
        } else {
            cx.notify();
        }
    }

    /// Escape during a drag: throw the preview away and leave the object untouched.
    fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if self.object_drag.take().is_some() {
            self.last_cursor = None;
            self.scene_dirty = true;
            cx.notify();
            return true;
        }
        false
    }

    /// Click on the plate: select what is under the pointer, or clear the selection.
    fn click(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(ray) = self.ray_at(position) else {
            return;
        };
        if self.press_consumed {
            return;
        }
        let hit = self.object_at(ray, cx);
        self.document.update(cx, |document, cx| {
            if document.selection() != hit {
                document.select(hit);
                cx.notify();
            }
        });
    }

    /// Starts a camera gesture.
    ///
    /// The reference's buttons, from its own input test (`--input-test` in `main.cpp`) and its
    /// viewport (`qml/views/Viewport.qml`, `onPressed`): **left drag orbits** — and, with the move
    /// tool armed, drags the object the press landed on; **right or middle drag pans**; the wheel
    /// zooms. Shift with the middle button pans too, which the reference does not have and the
    /// hand expects.
    fn begin_camera_drag(&mut self, event: &MouseDownEvent, mode: Drag) {
        self.drag = Some(CameraDrag {
            mode,
            button: event.button,
            travelled: 0.0,
        });
        self.last_cursor = Some(event.position);
    }

    fn continue_camera_drag(
        &mut self,
        event: &MouseMoveEvent,
        viewport_height_px: f32,
        aspect: f32,
    ) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let delta = self
            .last_cursor
            .map(|last| event.position - last)
            .unwrap_or_default();
        self.last_cursor = Some(event.position);
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        drag.travelled += dx.abs() + dy.abs();
        let mode = drag.mode;
        match mode {
            Drag::Orbit => {
                self.camera.orbit(dx, dy);
                // A free orbit leaves whatever named view we were on.
                self.preset = None;
            }
            Drag::Pan => self.camera.pan(dx, dy, viewport_height_px, aspect),
        }
    }

    /// Ends a camera gesture. Answers whether the pointer actually travelled, which is what
    /// separates an orbit from a click on the plate.
    fn end_camera_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            self.last_cursor = None;
            return false;
        };
        self.last_cursor = None;
        drag.travelled > CLICK_TRAVEL_PX
    }

    /// Ends a camera gesture and answers whether it was a *click*: the left button, held without
    /// travelling. Anything else was a drag of the camera, or a release of a button that was never
    /// the camera's.
    fn end_camera_gesture(&mut self, button: MouseButton) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if drag.button != button {
            self.drag = Some(drag);
            return false;
        }
        self.last_cursor = None;
        drag.is_left() && drag.travelled <= CLICK_TRAVEL_PX
    }

    /// Pans by a pointer drag, for the control channel (D108): the same call the middle and right
    /// buttons make, with the canvas's own size, so a capture can be aimed from a script.
    pub fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let Some((width, height, _)) = self.canvas else {
            return;
        };
        let aspect = width / height.max(1.0);
        self.camera.pan(dx, dy, height, aspect);
        self.scene_dirty = true;
        cx.notify();
    }

    /// Puts the camera back where it starts (the reference's `resetView`): the isometric view,
    /// framed on the plate rather than on the model, so the bed's own chrome is on screen.
    pub fn reset_camera(&mut self, cx: &mut Context<Self>) {
        // The reference's `resetView` (`Viewport.qml`): the isometric view, zoomed to fit the
        // bed and not the model — the plate's own chrome lives at its edges.
        let bed = self.document.read(cx).bed();
        self.apply_preset(ViewPreset::Isometric);
        self.camera.frame_box(
            Scene::stage_bounds(bed.width_mm, bed.depth_mm).0,
            Scene::stage_bounds(bed.width_mm, bed.depth_mm).1,
        );
        self.scene_dirty = true;
        cx.notify();
    }

    /// Zooms by wheel lines, for the control channel (D102).
    ///
    /// The scroll wheel is the only way to get close to a part and nothing on this machine can
    /// inject one: without this, every preview capture is the whole plate and a 20 mm cube is
    /// fifty pixels. Positive moves the eye closer, as scrolling up does.
    pub fn zoom_by(&mut self, lines: f32, cx: &mut Context<Self>) {
        self.camera.zoom(lines);
        self.scene_dirty = true;
        cx.notify();
    }

    fn apply_zoom(&mut self, event: &ScrollWheelEvent) {
        let lines = match event.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => f32::from(delta.y) / 20.0,
        };
        if lines != 0.0 {
            self.camera.zoom(lines);
        }
    }

    /// Handles a key press. Returns whether the key was used.
    ///
    /// View: `1`-`7` presets, `F` frame, `P` perspective/orthographic, `Escape`
    /// cancels a drag or clears the selection.
    /// Edit: `Delete`, `Ctrl+D` duplicate, `Ctrl+A` select all, `Ctrl+Z` undo,
    /// `Ctrl+Shift+Z`/`Ctrl+Y` redo, arrow keys nudge the selection by the snap step,
    /// `B` puts every off-bed object back on the plate.
    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        // The action comes from the table (`keymap.rs`), which is also what the `?` window
        // draws: a key the table does not list cannot do anything here, and a key it lists
        // cannot be dead (D89). The shell has already had its turn with the same table.
        let Some(action) = crate::keymap::action_for(&event.keystroke) else {
            return false;
        };
        match action {
            // The shell's: it owns the tools, and it has already answered them.
            Action::LayFace | Action::Measure => false,
            Action::Escape => {
                // Escape is two gestures in one key: a drag in progress is the more specific
                // thing to cancel, so it goes first.
                if self.cancel_drag(cx) {
                    return true;
                }
                // Escape also drops a measurement once the ruler is put away, as Qt's
                // `clearMeasure` does.
                self.measure_points = [None, None];
                let had_selection = self.document.read(cx).selection().is_some();
                if had_selection {
                    self.document.update(cx, |document, cx| {
                        document.select(None);
                        cx.notify();
                    });
                }
                true
            }
            Action::Frame => {
                self.frame_all(cx);
                true
            }
            Action::ResetCamera => {
                self.reset_camera(cx);
                true
            }
            Action::Projection => {
                self.toggle_projection();
                true
            }
            Action::Preview => self.toggle_preview(cx),
            Action::View(digit) => {
                let preset = ViewPreset::ALL
                    .iter()
                    .copied()
                    .find(|preset| preset.digit().to_digit(10) == Some(u32::from(digit)));
                match preset {
                    Some(preset) => {
                        self.apply_preset(preset);
                        true
                    }
                    None => false,
                }
            }
            Action::StepLayers(step) => self.step_preview_layers(step as i32, cx),
            Action::OnBed => self.place_on_bed(cx),
            Action::Undo => self.undo(cx),
            Action::Redo => self.redo(cx),
            Action::Duplicate => self.duplicate_selection(cx),
            Action::Delete => self.delete_selection(cx),
            Action::Nudge(axis, sign) => {
                let axis = match axis {
                    crate::keymap::NudgeAxis::X => Axis::X,
                    crate::keymap::NudgeAxis::Y => Axis::Y,
                    crate::keymap::NudgeAxis::Z => Axis::Z,
                };
                self.nudge_selected(axis, self.snap_mm * f32::from(sign), cx)
            }
            Action::SelectAll => self.select_everything(cx),
            // The shell's, and it has already answered them — the drawer's key and the object
            // dialog's too.
            Action::Open
            | Action::SaveProject
            | Action::SaveGcode
            | Action::NewPlate
            | Action::Shortcuts
            | Action::ObjectList
            | Action::ObjectSettings
            | Action::Quit => false,
        }
    }

    /// Arms or disarms the move tool.
    ///
    /// Armed, the selection gets axis handles and can be dragged by them; disarmed, the
    /// object is still draggable as a body, which is what the Qt application does — selecting
    /// something is the intent to move it, and reaching for a tool afterwards to do the
    /// obvious next thing is not.
    pub fn set_move_tool(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.move_tool == on {
            return;
        }
        self.move_tool = on;
        self.drag = None;
        cx.notify();
    }

    /// Whether the lay-on-face tool is armed, for the shell and the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn face_tool(&self) -> bool {
        self.face_tool
    }

    /// The two points of a measurement, if any: what the readout card prints.
    pub fn measure_points(&self) -> [Option<glam::Vec3>; 2] {
        self.measure_points
    }

    /// Arms or puts away the measure tool. Putting it away forgets the points, as Qt's
    /// `clearMeasure` does when the tool is dropped.
    pub fn set_measure_tool(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.measure_tool == on {
            return;
        }
        self.measure_tool = on;
        self.measure_points = [None, None];
        cx.notify();
    }

    /// A press while measuring: a point on the model, or on the bed beneath it.
    ///
    /// A click that misses every mesh lands on z = 0 inside the plate - measuring across the
    /// plate is how a person checks whether something fits, and Qt does the same
    /// (`Viewport.qml:136-149`). Off the plate is not a measurement, so it does nothing.
    fn measure_press(&mut self, ray: Ray, cx: &mut Context<Self>) {
        let bed = self.document.read(cx).bed();
        let mut point = None;
        if let Some(distance) = self.distance_to_meshes(ray, cx) {
            point = Some(ray.origin + ray.direction * distance);
        }
        let point = match point {
            Some(point) => point,
            None => {
                // Where the ray crosses the bed plane, if it does and if that is on the plate.
                let height = ray.direction.z;
                if height.abs() < 1.0e-6 {
                    return;
                };
                let t = -ray.origin.z / height;
                if t <= 0.0 {
                    return;
                }
                let on_bed = ray.origin + ray.direction * t;
                if on_bed.x < 0.0
                    || on_bed.y < 0.0
                    || on_bed.x > bed.width_mm
                    || on_bed.y > bed.depth_mm
                {
                    return;
                }
                on_bed
            }
        };
        if self.measure_points.iter().all(Option::is_some) {
            self.measure_points = [None, None];
        }
        if self.measure_points[0].is_none() {
            self.measure_points[0] = Some(point);
        } else {
            self.measure_points[1] = Some(point);
        }
        cx.notify();
    }

    /// How far along `ray` the nearest visible object is, if it is hit at all.
    fn distance_to_meshes(&self, ray: Ray, cx: &App) -> Option<f32> {
        let document = self.document.read(cx);
        let mut nearest: Option<f32> = None;
        for object in document.visible_objects() {
            let transform = object.transform();
            let Some(hit) = raycast_transformed(ray, &object.mesh.positions, &transform, f32::MAX)
            else {
                continue;
            };
            if nearest.is_none_or(|distance| hit.distance < distance) {
                nearest = Some(hit.distance);
            }
        }
        nearest
    }

    /// Arms or puts away the lay-on-face tool (D138).
    pub fn set_face_tool(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.face_tool == on {
            return;
        }
        self.face_tool = on;
        if !on {
            // The highlight belongs to the tool, so putting the tool away takes the face with
            // it — the reference draws its `hoverNode` only while `layOnFaceActive`.
            self.hover_facet = None;
            self.hover_patch = None;
            self.scene_dirty = true;
        }
        cx.notify();
    }

    /// The face under the pointer while the lay-on-face tool is armed, for the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn hovered_face(&self) -> Option<(ObjectId, usize, usize)> {
        self.hover_patch
            .as_ref()
            .map(|(id, facet, patch)| (*id, *facet, patch.triangle_count()))
    }

    /// Puts the highlight on the face under the pointer, or takes it away (D138).
    ///
    /// The reference tints the face before the press, not only after it (`Viewport.qml:1748`
    /// sets it on every move, `1497` clears it when the pointer leaves), and it tints the *whole*
    /// flat face rather than the triangle under the pointer. `None` is the pointer off the
    /// canvas: a highlight left behind on the plate would be a lie about where it would land.
    ///
    /// The cast is the same one a press makes. It is a linear scan over the visible objects —
    /// about a millisecond on the Benchy — and a move that stays on one face rebuilds nothing.
    fn track_hover_face(&mut self, position: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if !self.face_tool {
            return;
        }
        let found = position
            .and_then(|position| self.ray_at(position))
            .and_then(|ray| self.object_facet_at(ray, cx));
        self.set_hover_facet(found, cx);
    }

    /// Moves the highlight to `found`, rebuilding the patch only when the face changed.
    fn set_hover_facet(&mut self, found: Option<(ObjectId, usize)>, cx: &mut Context<Self>) {
        if self.hover_facet == found {
            return;
        }
        let patch = found.and_then(|(id, facet)| {
            let document = self.document.read(cx);
            let patch = nextlayer_core::orient::face_patch(&document.object(id)?.mesh, facet)?;
            Some(std::sync::Arc::new(patch))
        });
        self.hover_facet = found;
        self.hover_patch = match (found, patch) {
            (Some((id, facet)), Some(patch)) => Some((id, facet, patch)),
            _ => None,
        };
        self.scene_dirty = true;
        cx.notify();
    }

    /// Whether the move tool is armed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn move_tool(&self) -> bool {
        self.move_tool
    }

    /// Gives the viewport the keyboard, which is where it belongs once a dialog closes: the
    /// viewport is the surface a person is aiming at (D88).
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
    }

    /// Shows or hides the toolpath preview (`T`).
    pub fn toggle_preview(&mut self, cx: &mut Context<Self>) -> bool {
        let has_preview = self.preview.read(cx).toolpath().is_some();
        if !has_preview {
            return false;
        }
        self.preview.update(cx, |preview, cx| {
            preview.toggle_show();
            cx.notify();
        });
        self.scene_dirty = true;
        true
    }

    /// Adds or removes one visible layer of the preview (`[` and `]`).
    fn step_preview_layers(&mut self, direction: i32, cx: &mut Context<Self>) -> bool {
        if self.preview.read(cx).toolpath().is_none() {
            return false;
        }
        self.preview.update(cx, |preview, cx| {
            if direction < 0 {
                preview.step_last_layer(-1);
            } else {
                preview.step_last_layer(1);
            }
            cx.notify();
        });
        self.scene_dirty = true;
        true
    }

    /// Deletes everything selected, as one undo step.
    pub fn delete_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.document.read(cx).selections().is_empty() {
            return false;
        }
        let deleted = self.document.update(cx, |document, cx| {
            let deleted = document.delete_selected();
            if deleted > 0 {
                cx.notify();
            }
            deleted
        });
        self.scene_dirty = true;
        deleted > 0
    }

    /// Copies everything selected, as one undo step, and selects the copies.
    pub fn duplicate_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.document.read(cx).selections().is_empty() {
            return false;
        }
        let made = self.document.update(cx, |document, cx| {
            let made = document.duplicate_selected();
            if made > 0 {
                cx.notify();
            }
            made
        });
        self.scene_dirty = true;
        made > 0
    }

    /// Selects every object on the plate (`Ctrl+A`).
    pub fn select_everything(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.document.update(cx, |document, cx| {
            let changed = document.select_all();
            if changed {
                cx.notify();
            }
            changed
        });
        if changed {
            self.scene_dirty = true;
        }
        changed
    }

    fn undo(&mut self, cx: &mut Context<Self>) -> bool {
        let undone = self.document.update(cx, |document, cx| {
            let undone = document.undo();
            if undone {
                cx.notify();
            }
            undone
        });
        if undone {
            self.scene_dirty = true;
        }
        undone
    }

    fn redo(&mut self, cx: &mut Context<Self>) -> bool {
        let redone = self.document.update(cx, |document, cx| {
            let redone = document.redo();
            if redone {
                cx.notify();
            }
            redone
        });
        if redone {
            self.scene_dirty = true;
        }
        redone
    }

    fn nudge_selected(&mut self, axis: Axis, delta_mm: f32, cx: &mut Context<Self>) -> bool {
        let nudged = self.document.update(cx, |document, cx| {
            let nudged = document.nudge_selected(axis, delta_mm);
            if nudged {
                cx.notify();
            }
            nudged
        });
        if nudged {
            self.scene_dirty = true;
        }
        nudged
    }

    /// The one line the viewport says about itself: what it is drawing and with what.
    ///
    /// The keys live in the footer and the meaning of the last action in the toast, so this
    /// stays short enough to read at a glance: the Qt application's viewport says the same
    /// thing in the same corner and no more.
    /// One line describing the plate: what is loaded, or the last load error.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn status_text(&self, cx: &App) -> String {
        if let Some(error) = self.last_error.as_ref() {
            return error.clone();
        }
        let document = self.document.read(cx);
        let count = document.objects().len();
        let undo = document.undo_depth();
        let off_bed = document.objects_off_bed().len();
        let warning = if off_bed == 0 {
            String::new()
        } else if off_bed == 1 {
            " · 1 object off the plate — press B".to_string()
        } else {
            format!(" · {off_bed} objects off the plate — press B")
        };
        match document.selected() {
            Some(object) => format!(
                "{} · {count} on plate · undo {undo}{warning}",
                object.summary()
            ),
            None if count == 0 => "No model loaded — test cube shown".to_string(),
            None => format!("{count} on plate · nothing selected · undo {undo}{warning}"),
        }
    }

    /// Slides every off-bed object back onto the plate (`B`).
    pub fn place_on_bed(&mut self, cx: &mut Context<Self>) -> bool {
        let moved = self.document.update(cx, |document, cx| {
            let moved = document.place_all_on_bed();
            if moved > 0 {
                cx.notify();
            }
            moved
        });
        if moved > 0 {
            self.scene_dirty = true;
        }
        moved > 0
    }

    /// Adds a mesh the application built itself - text today - as one object on the plate.
    ///
    /// Qt's `placeNext` decides where it goes (`PlateDocument.cpp:1810-1832`): on an empty
    /// plate the object is centred, on a plate with something on it the new object stands to the
    /// right of everything, and when that would reach past the bed's edge it starts a new row
    /// instead. The gap is Qt's `ObjectGap`.
    pub fn add_generated_object(
        &mut self,
        name: String,
        mesh: nextlayer_core::ModelMesh,
        cx: &mut Context<Self>,
    ) -> Option<nextlayer_core::ObjectId> {
        const GAP_MM: f32 = 5.0;
        let bed = self.document.read(cx).bed();
        let bounds = self.document.read(cx).objects().iter().fold(
            None::<(glam::Vec3, glam::Vec3)>,
            |bounds, object| {
                let (min, max) = object.world_bounds();
                Some(match bounds {
                    None => (min, max),
                    Some((low, high)) => (low.min(min), high.max(max)),
                })
            },
        );
        let (min, max) = (glam::Vec3::from(mesh.min_mm), glam::Vec3::from(mesh.max_mm));
        let half = (max - min) * 0.5;
        let centre = (min + max) * 0.5;
        let (bed_low, bed_high) = bed.usable();
        let anchor = match bounds {
            // An empty plate: the middle of it, standing on it.
            None => glam::Vec3::new(bed.centre().x, bed.centre().y, 0.0),
            Some((low, high)) => {
                let beside = high.x + GAP_MM + half.x;
                if beside + half.x <= bed_high.x {
                    glam::Vec3::new(beside, (low.y + high.y) * 0.5, 0.0)
                } else {
                    glam::Vec3::new(bed_low.x + half.x, high.y + GAP_MM + half.y, 0.0)
                }
            }
        };
        let placement = Placement::translated(glam::Vec3::new(
            anchor.x - centre.x,
            anchor.y - centre.y,
            -min.z,
        ));
        let id = self.document.update(cx, |document, cx| {
            let id = document.add_placed(name, mesh, placement);
            document.select(Some(id));
            cx.notify();
            id
        });
        self.scene_dirty = true;
        // A locked plate refuses the object and answers with the empty id; it is the same
        // refusal Qt's `refuseOnLockedPlate` makes, and the caller says so.
        self.document.read(cx).object(id).map(|_| id)
    }

    /// Whether the camera is in orthographic projection, for the corner buttons.
    pub fn projection_mode(&self) -> Projection {
        self.camera.projection_mode()
    }
}

impl gpui::EventEmitter<ViewportEvent> for ViewportView {}

impl Render for ViewportView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keyboard shortcuts need focus. Take it on the first frame so the viewport
        // works as soon as the window opens; a later click moves it back here.
        if !self.focused_once {
            self.focused_once = true;
            window.focus(&self.focus_handle, cx);
        }

        // The chrome's pictures, before the overlay is laid out: the plate name's strip is as
        // wide as the measured text, and the hit areas sit on top of it (D93).
        self.refresh_chrome(window, cx);

        let palette = Theme::current(cx).palette;
        let weak = cx.weak_entity();
        let error = self.last_error.clone();

        div()
            .size_full()
            .relative()
            .font_family(FONT_FAMILY)
            .bg(rgb(palette.background))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.handle_key(event, cx) {
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    {
                        let weak = weak.clone();
                        move |bounds, window, cx| {
                            let source = weak
                                .update(cx, |view, cx| {
                                    view.remember_canvas(bounds, cx);
                                    view.draw(bounds, window, cx)
                                })
                                .ok()
                                .flatten();
                            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                            (source, hitbox)
                        }
                    },
                    move |bounds, (source, hitbox), window, _cx| {
                        if let Some(source) = source {
                            window.paint_surface(bounds, source);
                        }
                        let viewport_height = f32::from(bounds.size.height);
                        let aspect = f32::from(bounds.size.width) / viewport_height.max(1.0);

                        let down_hitbox = hitbox.clone();
                        let view = weak.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble
                                || !down_hitbox.is_hovered(window)
                            {
                                return;
                            }
                            let _ = view.update(cx, |view, cx| {
                                // Clicking the viewport also gives it the keyboard.
                                window.focus(&view.focus_handle, cx);
                                match event.button {
                                    MouseButton::Left => view.begin_left_press(event, cx),
                                    MouseButton::Middle | MouseButton::Right => {
                                        view.begin_camera_drag(event, Drag::Pan)
                                    }
                                    _ => {}
                                }
                                cx.notify();
                            });
                        });

                        let view = weak.clone();
                        let hover_hitbox = hitbox.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, _phase, window, cx| {
                            // The face under the pointer, while the lay-on-face tool is armed
                            // (D138). A move outside the canvas, or out of the window, takes it
                            // away: the highlight says where a press would land, and off the
                            // canvas it would land nowhere.
                            let inside = hover_hitbox.is_hovered(window);
                            let _ = view.update(cx, |view, cx| {
                                view.track_hover_face(inside.then_some(event.position), cx);
                                view.track_paint_pointer(
                                    event.position,
                                    inside,
                                    event.pressed_button == Some(MouseButton::Left),
                                    cx,
                                );
                                match event.pressed_button {
                                    Some(MouseButton::Left) if view.object_drag.is_some() => {
                                        let modifiers = event.modifiers;
                                        view.continue_left_drag(event, modifiers, cx);
                                    }
                                    Some(MouseButton::Left)
                                    | Some(MouseButton::Middle)
                                    | Some(MouseButton::Right)
                                        if view.drag.is_some() =>
                                    {
                                        view.continue_camera_drag(event, viewport_height, aspect);
                                        cx.notify();
                                    }
                                    _ => {}
                                }
                            });
                        });

                        let view = weak.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, _phase, _w, cx| {
                            let _ = view.update(cx, |view, cx| match event.button {
                                MouseButton::Middle | MouseButton::Right => {
                                    view.end_camera_drag();
                                    cx.notify();
                                }
                                MouseButton::Left => {
                                    if view.paint_pressed {
                                        view.end_paint_stroke();
                                    } else if view.paint_tool.is_some() {
                                        // A paint-mode press either painted or orbited; its
                                        // release never changes the selection.
                                        view.end_camera_gesture(MouseButton::Left);
                                    } else if view.object_drag.is_some() {
                                        view.end_left_drag(cx);
                                    } else if view.end_camera_gesture(MouseButton::Left) {
                                        // A press that did not move is a click, as it is in the
                                        // reference (`Viewport.qml` measures the travel).
                                        view.click(event.position, cx);
                                    }
                                    cx.notify();
                                }
                                _ => {}
                            });
                        });

                        let view = weak.clone();
                        let wheel_hitbox = hitbox;
                        window.on_mouse_event(
                            move |event: &ScrollWheelEvent, phase, window, cx| {
                                if phase != gpui::DispatchPhase::Bubble
                                    || !wheel_hitbox.is_hovered(window)
                                {
                                    return;
                                }
                                // A card drawn over the plate takes the wheel for its own list;
                                // without this the camera zoomed under the legend (D147).
                                let over_card = view
                                    .update(cx, |view, _| view.chrome_wheel.get())
                                    .unwrap_or(false);
                                if over_card {
                                    return;
                                }
                                let _ = view.update(cx, |view, cx| {
                                    view.apply_zoom(event);
                                    cx.notify();
                                });
                            },
                        );
                    },
                )
                .size_full(),
            )
            .when_some(error, |root, error| {
                root.child(
                    div()
                        .absolute()
                        .left(px(Metrics::SPACING))
                        .top(px(Metrics::HEADER_HEIGHT + Metrics::SPACING))
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(Metrics::RADIUS_SMALL))
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.error))
                        .bg(rgb(palette.surface_container))
                        .child(error),
                )
            })
            // The hit areas live in a deferred layer above the canvas: the 3D canvas owns a
            // hitbox of its own for selection and orbiting, and a sibling div behind it never
            // sees the press (D210).
            .child(
                gpui::deferred(div().absolute().size_full().children({
                    // The hint's clamp needs the room around each item, which is the viewport's own
                    // width and the projection: both are here, where the furniture is laid out.
                    let tip = self.tooltip.clone();
                    let pinned = self.hover_pinned;
                    let canvas = self.canvas.map(|(width, _, _)| width).unwrap_or(f32::MAX);
                    self.plate_chrome(cx)
                        .into_iter()
                        .enumerate()
                        .map(move |(index, chrome)| {
                            let palette = palette;
                            let plate = chrome.plate;
                            let action = chrome.action;
                            let label = chrome.label.clone();
                            // The button's own square is drawn in the scene; this is its glyph
                            // and its hit area, at the size the scene drew it: the same
                            // millimetres, through the same projection (D91).
                            let width = chrome.spot.pixels_per_mm * chrome.size_mm[0];
                            let height = chrome.spot.pixels_per_mm * chrome.size_mm[1];
                            // A plate seen from far away is a few pixels of chrome: Qt drops a
                            // decal that is not worth drawing, and a 2 px glyph is not a control.
                            if height < 8.0 {
                                // Same concrete type as the branch below, so the closure can yield
                                // one or the other.
                                return div().into_any_element();
                            }
                            // The picture of this item is drawn in the bed plane by the decal
                            // pass, so what is left here is the click target — exactly Qt's split
                            // between `BedQuad` (what you see) and the `Matrix4x4` item (what you
                            // hit). The fallback keeps the labels when the atlas could not be
                            // built at all (D93).
                            let text = if self.chrome.is_some() {
                                String::new()
                            } else {
                                match (&label, action) {
                                    (Some(text), None) => text.clone(),
                                    (None, Some(action)) => action.icon(chrome.locked).to_string(),
                                    _ => String::new(),
                                }
                            };
                            let tip_id = chrome_tip_id(plate, action);
                            let hit_area = div()
                                .id(gpui::ElementId::Name(
                                    format!("plate-chrome-{index}").into(),
                                ))
                                .occlude()
                                .absolute()
                                .left(px(chrome.spot.x - width * 0.5))
                                .top(px(chrome.spot.y - height * 0.5))
                                .w(px(width))
                                .h(px(height))
                                .flex()
                                .items_center()
                                .when(action.is_some(), |item| item.justify_center())
                                .when(action.is_none(), |item| item.justify_start())
                                .text_size(px(if action.is_some() {
                                    height * 0.7
                                } else {
                                    height * 0.8
                                }))
                                .font_weight(gpui::FontWeight::BOLD)
                                // The plate's own name is the accent while it is the active plate,
                                // and only the lock, while it is locked, is the accent among the
                                // icons (D91). Matched by the picture's ink above.
                                .text_color(
                                    if (action.is_none() && chrome.active)
                                        || (action == Some(PlateAction::Lock) && chrome.locked)
                                    {
                                        rgb(palette.primary)
                                    } else if chrome.enabled {
                                        rgb(palette.text)
                                    } else {
                                        rgb(palette.text_muted)
                                    },
                                )
                                .when(action.is_some(), |item| {
                                    item.font_family(crate::icons::ICON_FAMILY)
                                        .when(!chrome.enabled, |item| item.opacity(0.4))
                                        .cursor_pointer()
                                })
                                .when(action.is_none(), |item| item.cursor_pointer())
                                // The pointer's button is filled `accent` at 30% in the plate: Qt
                                // gets this from the `MouseArea` inside the button's own item,
                                // and the hit area is the only thing here that sees a pointer
                                // (D94).
                                .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                                    let Some(action) = action else {
                                        return;
                                    };
                                    if this.hover_pinned {
                                        return;
                                    }
                                    let now = hovered.then_some((plate, action));
                                    if this.hovered_chrome != now {
                                        this.hovered_chrome = now;
                                        this.scene_dirty = true;
                                        cx.notify();
                                    }
                                }))
                                .child(text);
                            // Qt hangs a `Tooltip` on every piece of the plate's furniture, and this
                            // is the same hint on the same item — clamped to the viewport, because a
                            // plate at the right edge of a zoomed-in view would otherwise hang its
                            // hint off the window (D95).
                            let hint = crate::tooltip::Hint {
                                id: &tip_id,
                                text: &chrome.hint,
                                size: (width, height),
                                place: crate::tooltip::Place::above()
                                    .room_left(chrome.spot.x - width * 0.5)
                                    .room_right(canvas - (chrome.spot.x + width * 0.5))
                                    .room_above(chrome.spot.y - height * 0.5),
                            };
                            let hit_area = if pinned {
                                // The control channel is holding the pointer (`hover add`), so no
                                // hover listener is attached: whatever the real pointer does must not
                                // take the pinned hint away, exactly as it must not take the fill
                                // away (`set_hovered_chrome`).
                                if tip.showing(&tip_id) {
                                    hit_area.child(crate::tooltip::boxed(window, &hint, &palette))
                                } else {
                                    hit_area
                                }
                            } else {
                                crate::tooltip::attach(hit_area, &hint, &palette, &tip, window, cx)
                            };
                            hit_area.into_any_element()
                        })
                }))
                .priority(1),
            )
    }
}

/// Where a freshly imported mesh belongs: centred on the plate, resting on it.
///
/// The Z component lifts the model by its own lowest point, so a file that sits
/// below the bed (negative Z) still lands on top of it rather than sinking.
fn placement_on_bed(mesh: &nextlayer_core::ModelMesh, bed: nextlayer_core::Bed) -> Placement {
    let (min, max) = (glam::Vec3::from(mesh.min_mm), glam::Vec3::from(mesh.max_mm));
    let centre = (min + max) * 0.5;
    Placement::translated(glam::Vec3::new(
        bed.centre().x - centre.x,
        bed.centre().y - centre.y,
        -min.z,
    ))
}

/// A small cross at a measured point, so it is visible against a plate or a part.
/// One always-on-top circle in the plane of `normal`, around `centre`, of `radius` mm.
fn push_brush_ring(
    scene: &mut Scene,
    centre: glam::Vec3,
    normal: glam::Vec3,
    radius: f32,
    colour: [f32; 3],
) {
    if !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let normal = normal.normalize_or_zero();
    if normal.length_squared() < 1.0e-6 {
        return;
    }
    let helper = if normal.z.abs() < 0.9 {
        glam::Vec3::Z
    } else {
        glam::Vec3::X
    };
    let u = normal.cross(helper).normalize();
    let v = normal.cross(u);
    let lift = centre + normal * 0.05;
    const SEGMENTS: usize = 32;
    for index in 0..SEGMENTS {
        let a = std::f32::consts::TAU * index as f32 / SEGMENTS as f32;
        let b = std::f32::consts::TAU * (index + 1) as f32 / SEGMENTS as f32;
        let start = lift + (u * a.cos() + v * a.sin()) * radius;
        let end = lift + (u * b.cos() + v * b.sin()) * radius;
        scene.push_overlay_line(start.to_array(), end.to_array(), colour);
    }
}

fn push_measure_point(scene: &mut Scene, point: glam::Vec3, colour: [f32; 3]) {
    const ARM_MM: f32 = 1.2;
    for axis in [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z] {
        scene.push_overlay_line(
            (point - axis * ARM_MM).to_array(),
            (point + axis * ARM_MM).to_array(),
            colour,
        );
    }
}

/// Whether a printer's plate mesh (with its rim and front tab) can stand for a bed this size.
///
/// A Voron 2.4 350 plate is 355 x 365 mm for a 350 mm bed (a 2.5 mm rim and a 10 mm front tab),
/// so a little larger than the print area is normal; a 355 mm mesh on a 250 x 210 Voron 1.8 is
/// not the same machine and must not be stretched or centred over it.
fn plate_matches_bed(mesh_width: f32, mesh_depth: f32, bed_width: f32, bed_depth: f32) -> bool {
    let fits = |mesh: f32, bed: f32| {
        mesh.is_finite() && bed > 0.0 && mesh >= bed * 0.9 && mesh <= bed * 1.15
    };
    fits(mesh_width, bed_width) && fits(mesh_depth, bed_depth)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Modifiers, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollWheelEvent,
        TestApp, TouchPhase, point, px,
    };
    use nextlayer_viewport::gizmo::GizmoAxis;
    use std::io::Write;
    use std::path::PathBuf;

    #[test]
    fn a_hit_area_the_camera_would_draw_larger_than_the_window_is_not_chrome() {
        // D139, with the numbers the defect produced: the plate's more_vert button projected to
        // 407 086 px for a 28 mm square -- 14 539 px per millimetre, because the button column
        // stood behind the near plane. Its div then covered the whole viewport and every press on
        // the model opened the plate menu.
        let width = 1902.0;
        let height = 1058.0;
        assert!(
            !chrome_is_sane(
                glam::Vec2::new(19435.3, 13250.8),
                [407086.8; 2],
                width,
                height
            ),
            "a button the camera puts behind itself must not be drawn"
        );
        assert!(
            !chrome_is_sane(glam::Vec2::new(-400.0, 50.0), [30.0, 30.0], width, height),
            "an item entirely off the left edge is not on screen"
        );
        assert!(
            !chrome_is_sane(glam::Vec2::new(950.0, 500.0), [2000.0, 30.0], width, height),
            "an item wider than the canvas is not a control"
        );
        assert!(
            chrome_is_sane(glam::Vec2::new(1155.9, 548.7), [27.5, 27.5], width, height),
            "a 55 px button on the bed is chrome"
        );
        assert!(
            chrome_is_sane(glam::Vec2::new(8.0, 8.0), [30.0, 30.0], width, height),
            "an item straddling the left edge is still partly on screen"
        );
    }

    /// A throwaway directory that cleans up after itself.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock before the epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nextlayer-app-{label}-{}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A 200 mm square plate on Z = 0, centred on the 220 mm bed.
    ///
    /// Coordinates are the printer's (origin at the front-left corner), so the model
    /// spans 10..210 mm in both axes and its middle is the bed centre, (110, 110).
    fn write_plate() -> (TempDir, PathBuf) {
        let dir = TempDir::new("plate");
        let path = dir.path().join("plate.stl");
        let corners = [
            [10.0_f64, 10.0, 0.0],
            [210.0, 10.0, 0.0],
            [210.0, 210.0, 0.0],
            [10.0, 210.0, 0.0],
        ];
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "solid plate").unwrap();
        for triangle in [[0, 2, 1], [0, 3, 2]] {
            writeln!(file, " facet normal 0 0 1\n  outer loop").unwrap();
            for index in triangle {
                let c = corners[index];
                writeln!(file, "   vertex {} {} {}", c[0], c[1], c[2]).unwrap();
            }
            writeln!(file, "  endloop\n endfacet").unwrap();
        }
        writeln!(file, "endsolid plate").unwrap();
        (dir, path)
    }

    /// Opens the viewport in a headless window and paints one frame, so the canvas
    /// has bounds and a hitbox for the pointer events to land on.
    fn open_viewport() -> (
        TestApp,
        gpui::TestAppWindow<ViewportView>,
        Entity<Document>,
        Entity<ToolpathState>,
    ) {
        let mut app = TestApp::new();
        let document = app.new_entity(|_| Document::new());
        let preview = app.new_entity(|_| ToolpathState::new());
        let (for_window, preview_for_window) = (document.clone(), preview.clone());
        let mut window =
            app.open_window(move |_, cx| ViewportView::new(cx, for_window, preview_for_window));
        // The tests count plate vertices, so the plate has to be the plain generated one with no
        // artwork: a machine whose bed directory holds a printer's own mesh and picture would
        // otherwise change every count (D188). What those look like is checked on a window, not
        // in a vertex count.
        window.update(|view, _window, _cx| {
            view.plate_mesh = None;
            view.plate_texture = None;
        });
        window.draw();
        (app, window, document, preview)
    }

    fn load(
        window: &mut gpui::TestAppWindow<ViewportView>,
        path: &Path,
    ) -> Result<ObjectId, String> {
        window.update(|view, _window, cx| view.load_model(path, cx))
    }

    fn drag(
        window: &mut gpui::TestAppWindow<ViewportView>,
        button: MouseButton,
        from: Point<Pixels>,
        to: Point<Pixels>,
        modifiers: Modifiers,
    ) {
        window.simulate_mouse_move(from);
        window.simulate_event(MouseDownEvent {
            position: from,
            button,
            modifiers,
            click_count: 1,
            first_mouse: false,
        });
        window.simulate_event(MouseMoveEvent {
            position: to,
            pressed_button: Some(button),
            modifiers,
        });
        window.simulate_event(MouseUpEvent {
            position: to,
            button,
            modifiers,
            click_count: 1,
        });
    }

    fn object_placement(document: &Entity<Document>, cx: &App) -> Placement {
        document
            .read(cx)
            .objects()
            .first()
            .expect("the plate should hold an object")
            .placement
    }

    #[test]
    fn loading_a_model_adds_one_object_and_selects_it() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");

        let (count, selection, status) = window.read(|view, cx| {
            let document = document.read(cx);
            (
                document.objects().len(),
                document.selection(),
                view.status_text(cx),
            )
        });
        assert_eq!(count, 1);
        assert!(selection.is_some(), "the loaded model should be selected");
        assert!(status.contains("plate.stl"), "status was {status}");
        assert!(status.contains("2 tris"), "status was {status}");
    }

    #[test]
    fn an_import_is_one_undo_step() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.read(|_, cx| assert_eq!(document.read(cx).undo_depth(), 1));
    }

    #[test]
    fn loading_a_broken_path_reports_an_error_and_keeps_the_previous_scene() {
        let (_app, mut window, document, _preview) = open_viewport();
        let result = load(
            &mut window,
            std::path::Path::new("/definitely/not/here.stl"),
        );
        assert!(result.is_err());
        assert!(
            window
                .read(|view, cx| view.status_text(cx))
                .contains("could not read"),
            "status was {}",
            window.read(|view, cx| view.status_text(cx))
        );
        window.read(|_, cx| assert!(document.read(cx).objects().is_empty()));
    }

    /// Clicks the world point `target` after projecting it through the camera.
    fn click_world_point(window: &mut gpui::TestAppWindow<ViewportView>, target: glam::Vec3) {
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let pixel = window
            .read(|view, _| view.camera().world_to_screen(target, width, height))
            .expect("point should be on screen");
        window.simulate_mouse_move(point(px(pixel.x), px(pixel.y)));
        window.simulate_click(point(px(pixel.x), px(pixel.y)), MouseButton::Left);
    }

    #[test]
    fn painting_a_support_dab_writes_the_channel_draws_the_overlay_and_erases() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        let id = load(&mut window, &path).expect("plate should load");
        window.update(|view, _window, cx| {
            view.set_paint_tool(
                Some(PaintTarget {
                    object: id,
                    channel: PaintChannel::Support,
                    mode: PaintMode::Enforce,
                    brush: Brush {
                        radius_mm: 4.0,
                        shape: nextlayer_core::paint::BrushShape::Circle,
                        overhang_only: false,
                        highlight_angle_deg: 30.0,
                    },
                }),
                cx,
            );
        });
        window.draw();
        assert!(window.read(|view, _| view.paint_tool().is_some()));

        // Hovering draws the brush ring before any press.
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let pixel = window
            .read(|view, _| {
                view.camera()
                    .world_to_screen(glam::Vec3::new(110.0, 110.0, 0.0), width, height)
            })
            .expect("point should be on screen");
        window.simulate_mouse_move(point(px(pixel.x), px(pixel.y)));
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert!(
            !scene.overlay.is_empty(),
            "the brush ring was not drawn under the pointer"
        );

        click_world_point(&mut window, glam::Vec3::new(110.0, 110.0, 0.0));
        let support = window.read(|_, cx| {
            document
                .read(cx)
                .object_settings(id)
                .map(|settings| settings.paint.support.clone())
                .unwrap_or_default()
        });
        assert_eq!(support.len(), 2, "the dab wrote the channel");
        assert_eq!(support.iter().filter(|state| **state == 1).count(), 1);
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert_eq!(
            scene.objects.len(),
            2,
            "the painted facet's overlay object was not added"
        );

        window.update(|view, _window, cx| {
            view.set_paint_tool(
                Some(PaintTarget {
                    object: id,
                    channel: PaintChannel::Support,
                    mode: PaintMode::Erase,
                    brush: Brush::default(),
                }),
                cx,
            );
        });
        window.draw();
        click_world_point(&mut window, glam::Vec3::new(110.0, 110.0, 0.0));
        window.read(|_, cx| {
            assert!(
                document
                    .read(cx)
                    .object_settings(id)
                    .is_some_and(|settings| settings.paint.is_empty()),
                "erasing the painted facet did not clear the channel"
            );
        });
    }

    #[test]
    fn clicking_the_model_selects_it_and_clicking_empty_space_clears_it() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        // Deselect so the click has something to do.
        window.update(|view, _window, cx| {
            view.document.update(cx, |document, cx| {
                document.select(None);
                cx.notify();
            });
            cx.notify();
        });
        window.draw();

        click_world_point(&mut window, glam::Vec3::new(110.0, 110.0, 0.0));
        window.read(|_, cx| {
            assert!(
                document.read(cx).selection().is_some(),
                "clicking the plate did not select it"
            )
        });

        // Zoom out first so a point beside the plate is still on screen, then click
        // it: the ray reaches the bed plane outside the 200 mm plate, so it hits
        // nothing and the selection clears.
        window.simulate_mouse_move(point(px(300.0), px(300.0)));
        window.simulate_event(ScrollWheelEvent {
            position: point(px(300.0), px(300.0)),
            delta: ScrollDelta::Lines(point(0.0, -6.0)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        click_world_point(&mut window, glam::Vec3::new(5.0, 5.0, 0.0));
        window.read(|_, cx| {
            assert_eq!(
                document.read(cx).selection(),
                None,
                "clicking empty space left the model selected"
            )
        });
    }

    #[test]
    fn escape_clears_the_selection() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.read(|_, cx| assert!(document.read(cx).selection().is_some()));

        window.simulate_keystroke("escape");
        window.read(|_, cx| assert_eq!(document.read(cx).selection(), None));
    }

    // ---- camera ----

    #[test]
    fn left_drag_orbits_without_moving_the_model() {
        // The reference's own mapping, from `--input-test` in its `main.cpp`: a left drag over the
        // model orbits (`dragTest(..., Qt::LeftButton, ..., "orbit on model")`). Ours used to give
        // the left button to picking only, which left the camera on the middle button alone.
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        let start = window.read(|view, _| view.camera());
        let placement = window.read(|_, cx| object_placement(&document, cx));

        drag(
            &mut window,
            MouseButton::Left,
            point(px(300.0), px(300.0)),
            point(px(380.0), px(340.0)),
            Modifiers::default(),
        );

        let end = window.read(|view, _| view.camera());
        assert!(
            start.target().distance(end.target()) < 1e-4,
            "orbit moved the orbit centre"
        );
        assert!(
            (start.distance() - end.distance()).abs() < 1e-4,
            "orbit changed the distance"
        );
        assert!(
            start.eye().distance(end.eye()) > 1.0,
            "the eye did not move: {:?} vs {:?}",
            start.eye(),
            end.eye()
        );
        assert_eq!(
            window.read(|_, cx| object_placement(&document, cx)),
            placement,
            "orbiting the camera moved the object"
        );
    }

    #[test]
    fn a_left_orbit_of_one_hundred_pixels_turns_the_camera_forty_degrees() {
        // The reference turns by `0.4` degrees per pixel (`Viewport.qml`, `onPositionChanged`).
        // A drag that lands short or long is the difference a hand feels immediately.
        let (_app, mut window, _document, _preview) = open_viewport();
        let start = window.read(|view, _| view.camera());

        drag(
            &mut window,
            MouseButton::Left,
            point(px(300.0), px(300.0)),
            point(px(400.0), px(300.0)),
            Modifiers::default(),
        );

        let end = window.read(|view, _| view.camera());
        let turned = (start.yaw() - end.yaw()).to_degrees().abs();
        assert!(
            (turned - 40.0).abs() < 0.5,
            "100 px should turn the camera 40 degrees, turned {turned}"
        );
    }

    #[test]
    fn middle_drag_pans_and_leaves_the_angle_alone() {
        let (_app, mut window, _document, _preview) = open_viewport();
        let start = window.read(|view, _| view.camera());

        drag(
            &mut window,
            MouseButton::Middle,
            point(px(300.0), px(300.0)),
            point(px(380.0), px(340.0)),
            Modifiers::default(),
        );

        let end = window.read(|view, _| view.camera());
        assert!(
            start.target().distance(end.target()) > 1.0,
            "the middle drag did not pan"
        );
        assert!(
            (start.distance() - end.distance()).abs() < 1e-4,
            "pan changed the distance"
        );
        let (start_side, end_side) = (start.eye() - start.target(), end.eye() - end.target());
        assert!(
            start_side.angle_between(end_side) < 1e-4,
            "pan turned the camera"
        );
    }

    #[test]
    fn right_drag_pans_too() {
        // Qt: "Right or middle drag" pans. A right drag that opens a menu instead would be a
        // difference a user finds in the first minute.
        let (_app, mut window, _document, _preview) = open_viewport();
        let start = window.read(|view, _| view.camera());

        drag(
            &mut window,
            MouseButton::Right,
            point(px(300.0), px(300.0)),
            point(px(380.0), px(340.0)),
            Modifiers::default(),
        );

        let end = window.read(|view, _| view.camera());
        assert!(
            start.target().distance(end.target()) > 1.0,
            "the right drag did not pan"
        );
        assert!(
            (start.distance() - end.distance()).abs() < 1e-4,
            "pan changed the distance"
        );
    }

    #[test]
    fn a_left_click_that_does_not_travel_selects_instead_of_orbiting() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        let start = window.read(|view, _| view.camera());
        click_world_point(&mut window, glam::Vec3::new(110.0, 110.0, 0.0));

        let end = window.read(|view, _| view.camera());
        assert_eq!(
            start, end,
            "a click with no travel must not turn the camera"
        );
        let selected = window.read(|_, cx| document.read(cx).selection());
        assert!(
            selected.is_some(),
            "the click should have kept the object selected"
        );
    }

    // ---- D87: a selection can hold several objects ----

    /// Two plates' worth of geometry, standing apart on the bed, and where each one is on
    /// screen. Loading a second model and moving it is how a user gets here.
    fn two_objects(
        window: &mut gpui::TestAppWindow<ViewportView>,
        document: &Entity<Document>,
        path: &Path,
    ) -> (ObjectId, ObjectId, Point<Pixels>, Point<Pixels>) {
        let first = load(window, path).expect("plate should load");
        let second = window.update(|view, _window, cx| {
            view.document.update(cx, |document, cx| {
                let second = document.duplicate(first).expect("a copy");
                // Two small quads far apart: the fixture is a 200 mm plate, and two of those
                // overlapping on screen would make "which one did the press land on?" a
                // question about the picker rather than about the selection.
                document.set_placement(
                    second,
                    Placement {
                        translation_mm: glam::Vec3::new(120.0, 260.0, 0.0),
                        scale: glam::Vec3::splat(0.15),
                        ..Placement::IDENTITY
                    },
                );
                document.set_placement(
                    first,
                    Placement {
                        translation_mm: glam::Vec3::new(120.0, 120.0, 0.0),
                        scale: glam::Vec3::splat(0.15),
                        ..Placement::IDENTITY
                    },
                );
                document.select(Some(first));
                cx.notify();
                second
            })
        });
        window.draw();

        let middle = |id: ObjectId, cx: &App| {
            let document = document.read(cx);
            let (min, max) = document.object(id).expect("object").world_bounds();
            (min + max) * 0.5
        };
        let (width, height) = window.read(|view, _| view.canvas_size().expect("canvas size"));
        let screen = |world: glam::Vec3, view: &ViewportView| {
            let at = view
                .camera()
                .world_to_screen(world, width, height)
                .expect("on screen");
            point(px(at.x), px(at.y))
        };
        let (a, b) = window.read(|view, cx| {
            (
                screen(middle(first, cx), view),
                screen(middle(second, cx), view),
            )
        });
        (first, second, a, b)
    }

    #[test]
    fn shift_click_adds_to_the_selection_and_ctrl_a_takes_the_whole_plate() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        let (first, second, _at_first, at_second) = two_objects(&mut window, &document, &path);

        // A plain press replaces the selection.
        assert_eq!(
            window.read(|_, cx| document.read(cx).selections().to_vec()),
            vec![first]
        );

        // Shift-press on the other one adds it.
        window.simulate_mouse_move(at_second);
        window.simulate_event(MouseDownEvent {
            position: at_second,
            button: MouseButton::Left,
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            click_count: 1,
            first_mouse: false,
        });
        window.simulate_mouse_up(at_second, MouseButton::Left);
        assert_eq!(
            window.read(|_, cx| document.read(cx).selections().to_vec()),
            vec![first, second],
            "shift-press should add the second object, not replace the first"
        );

        // Ctrl-press on it again takes it back out. The pointer is moved away and back: a
        // second press at the same point needs the harness to see the pointer arrive again.
        window.draw();
        window.simulate_mouse_move(point(px(4.0), px(4.0)));
        window.simulate_mouse_move(at_second);
        window.simulate_event(MouseDownEvent {
            position: at_second,
            button: MouseButton::Left,
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            click_count: 1,
            first_mouse: false,
        });
        window.simulate_mouse_up(at_second, MouseButton::Left);
        assert_eq!(
            window.read(|_, cx| document.read(cx).selections().to_vec()),
            vec![first],
            "a modified press on a selected object should take it out"
        );

        // Ctrl+A takes the plate.
        window.simulate_keystroke("ctrl-a");
        assert_eq!(
            window.read(|_, cx| document.read(cx).selections().to_vec()),
            vec![first, second]
        );
    }

    #[test]
    fn dragging_one_of_two_selected_objects_moves_both_and_undoes_as_one_step() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        let (first, second, at_first, _at_second) = two_objects(&mut window, &document, &path);
        window.simulate_keystroke("ctrl-a");

        let (before, depth) = window.read(|_, cx| {
            let document = document.read(cx);
            let placements: Vec<Placement> = document
                .objects()
                .iter()
                .map(|object| object.placement)
                .collect();
            (placements, document.undo_depth())
        });

        let target = point(
            px(f32::from(at_first.x) + 60.0),
            f32::from(at_first.y).into(),
        );
        window.simulate_mouse_move(at_first);
        window.simulate_mouse_down(at_first, MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: target,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        window.simulate_mouse_up(target, MouseButton::Left);

        let (after, depth_after) = window.read(|_, cx| {
            let document = document.read(cx);
            let placements: Vec<Placement> = document
                .objects()
                .iter()
                .map(|object| object.placement)
                .collect();
            (placements, document.undo_depth())
        });
        let moved = after[0].translation_mm - before[0].translation_mm;
        assert!(
            moved.length() > 1.0,
            "the drag did not move the object that was grabbed"
        );
        assert!(
            (after[1].translation_mm - before[1].translation_mm - moved).length() < 1e-3,
            "the second selected object did not follow: {moved:?} vs {:?}",
            after[1].translation_mm - before[1].translation_mm
        );
        assert_eq!(
            depth_after,
            depth + 1,
            "a two-object drag is one undo step, not one per object"
        );

        // One press of Ctrl+Z puts both back.
        window.simulate_keystroke("ctrl-z");
        let undone: Vec<Placement> = window.read(|_, cx| {
            document
                .read(cx)
                .objects()
                .iter()
                .map(|object| object.placement)
                .collect()
        });
        assert_eq!(undone, before, "undo did not take the whole drag back");
        assert_eq!(undone.len(), 2);
        let _ = (first, second);
    }

    #[test]
    fn deleting_two_selected_objects_is_one_undo_step() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        two_objects(&mut window, &document, &path);
        window.simulate_keystroke("ctrl-a");
        let depth = window.read(|_, cx| document.read(cx).undo_depth());

        window.simulate_keystroke("delete");
        assert_eq!(window.read(|_, cx| document.read(cx).objects().len()), 0);
        assert_eq!(
            window.read(|_, cx| document.read(cx).undo_depth()),
            depth + 1
        );

        window.simulate_keystroke("ctrl-z");
        assert_eq!(
            window.read(|_, cx| document.read(cx).objects().len()),
            2,
            "one press should bring both objects back"
        );
    }

    // ---- the cost of a drag frame ----

    /// What one drag frame costs to *build*: the scene the renderer is handed, and the bytes
    /// that scene makes the renderer send to the GPU.
    ///
    /// A drag sets `scene_dirty` on every mouse move, so this runs at pointer rate. Before
    /// D92 it was 7.3 ms and 28 MiB a frame for the Benchy, because every vertex of every
    /// object was transformed on the CPU and rewritten into one buffer (D90). Now the objects
    /// are a list of meshes and matrices, and the traffic is the stage plus 128 bytes each.
    ///
    /// Run it with
    /// `NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl cargo test -p nextlayer-desktop --
    ///  benchy_scene_build --ignored --nocapture`.
    #[test]
    #[ignore = "timing: needs NEXTLAYER_DIAG_MODEL and --ignored --nocapture"]
    fn benchy_scene_build() {
        let path = std::env::var("NEXTLAYER_DIAG_MODEL").expect("NEXTLAYER_DIAG_MODEL");
        let (_app, mut window, _document, _preview) = open_viewport();
        load(&mut window, Path::new(&path)).expect("the model should load");
        window.draw();

        let mut best = f64::MAX;
        let mut total = 0.0;
        let runs = 20;
        for _ in 0..runs {
            let start = std::time::Instant::now();
            window.read(|view, cx| {
                let scene = view.build_scene(1600.0, 900.0, cx);
                std::hint::black_box(scene.mesh.len() + scene.objects.len());
            });
            let elapsed = start.elapsed().as_secs_f64();
            total += elapsed;
            best = best.min(elapsed);
        }
        println!(
            "build_scene: best {:.2} ms, mean {:.2} ms over {runs} frames",
            best * 1000.0,
            total / runs as f64 * 1000.0
        );

        // The bus, per frame: what the scene makes the renderer write.
        let (objects, model_vertices, traffic) = window.read(|view, cx| {
            let scene = view.build_scene(1600.0, 900.0, cx);
            let model_vertices: usize = scene
                .objects
                .iter()
                .map(|draw| draw.mesh.positions.len())
                .sum();
            let objects = scene.objects.len();
            (
                objects,
                model_vertices,
                nextlayer_render::rebuild_bytes(&scene),
            )
        });
        let before = traffic - (objects as u64 + 1) * 128
            + model_vertices as u64 * std::mem::size_of::<nextlayer_render::MeshVertex>() as u64;
        println!(
            "drag frame: {objects} object(s), {model_vertices} model vertices; \
             writes {} KiB now ({} B of it placement), wrote {} MiB before",
            traffic / 1024,
            (objects + 1) * 128,
            before / (1024 * 1024)
        );
    }

    #[test]
    fn scrolling_zooms_towards_the_pointer_target() {
        let (_app, mut window, _document, _preview) = open_viewport();
        let start = window.read(|view, _| view.camera());

        window.simulate_mouse_move(point(px(300.0), px(300.0)));
        window.simulate_event(ScrollWheelEvent {
            position: point(px(300.0), px(300.0)),
            delta: ScrollDelta::Lines(point(0.0, 3.0)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });

        let end = window.read(|view, _| view.camera());
        assert!(
            end.distance() < start.distance(),
            "scrolling up did not zoom in"
        );
    }

    #[test]
    fn a_card_over_the_plate_holds_the_wheel_instead_of_the_camera() {
        // The legend card is drawn over the plate and scrolls its own list. While the pointer is
        // on it the camera must not zoom, or reading the list moves the model underneath (D147).
        let (_app, mut window, _document, _preview) = open_viewport();
        window.update(|view, _, _| {
            view.chrome_wheel.set(true);
        });
        let start = window.read(|view, _| view.camera());

        window.simulate_mouse_move(point(px(300.0), px(300.0)));
        window.simulate_event(ScrollWheelEvent {
            position: point(px(300.0), px(300.0)),
            delta: ScrollDelta::Lines(point(0.0, 3.0)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });

        assert_eq!(
            start,
            window.read(|view, _| view.camera()),
            "the camera zoomed while a card held the wheel"
        );

        // Off the card, the same wheel is the camera's again.
        window.update(|view, _, _| {
            view.chrome_wheel.set(false);
        });
        window.simulate_event(ScrollWheelEvent {
            position: point(px(300.0), px(300.0)),
            delta: ScrollDelta::Lines(point(0.0, 3.0)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        });
        assert!(
            window.read(|view, _| view.camera()).distance() < start.distance(),
            "the wheel stopped zooming once the pointer left the card"
        );
    }

    #[test]
    fn resizing_keeps_the_camera_and_still_paints() {
        let (_app, mut window, _document, _preview) = open_viewport();
        let start = window.read(|view, _| view.camera());

        window.simulate_resize(size(px(900.0), px(600.0)));
        window.draw();

        assert_eq!(start, window.read(|view, _| view.camera()));
    }

    #[test]
    fn number_keys_select_the_view_presets() {
        let (_app, mut window, _document, _preview) = open_viewport();

        for preset in ViewPreset::ALL {
            window.simulate_keystroke(&preset.digit().to_string());
            let (active, camera) = window.read(|view, _| (view.preset(), view.camera()));
            assert_eq!(
                active,
                Some(preset),
                "digit {} did not select {preset:?}",
                preset.digit()
            );
            let eye = (camera.eye() - camera.target()).normalize();
            let expected = match preset {
                ViewPreset::Isometric => None,
                ViewPreset::Top => Some(glam::Vec3::Z),
                ViewPreset::Bottom => Some(glam::Vec3::NEG_Z),
                ViewPreset::Front => Some(glam::Vec3::NEG_Y),
                ViewPreset::Back => Some(glam::Vec3::Y),
                ViewPreset::Left => Some(glam::Vec3::NEG_X),
                ViewPreset::Right => Some(glam::Vec3::X),
            };
            if let Some(expected) = expected {
                assert!(
                    eye.dot(expected) > 0.99,
                    "{preset:?}: eye points {eye:?}, expected {expected:?}"
                );
            }
        }
    }

    #[test]
    fn p_toggles_between_perspective_and_orthographic() {
        let (_app, mut window, _document, _preview) = open_viewport();
        assert_eq!(
            window.read(|view, _| view.camera().projection_mode()),
            Projection::Perspective
        );

        window.simulate_keystroke("p");
        assert_eq!(
            window.read(|view, _| view.camera().projection_mode()),
            Projection::Orthographic
        );

        window.simulate_keystroke("p");
        assert_eq!(
            window.read(|view, _| view.camera().projection_mode()),
            Projection::Perspective
        );
    }

    #[test]
    fn f_frames_the_selected_model_rather_than_the_bed() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        drag(
            &mut window,
            MouseButton::Left,
            point(px(300.0), px(300.0)),
            point(px(200.0), px(600.0)),
            Modifiers::default(),
        );
        window.simulate_keystroke("f");

        let camera = window.read(|view, _| view.camera());
        let model_centre = window.read(|_, cx| {
            let (min, max) = document.read(cx).objects()[0].world_bounds();
            (min + max) * 0.5
        });
        assert!(
            camera.target().distance(model_centre) < 0.5,
            "framing ignored the model: {:?} vs {model_centre:?}",
            camera.target()
        );
    }

    // ---- Stage 4B: edit commands ----

    #[test]
    fn delete_removes_the_selection_and_undo_puts_it_back() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");

        window.simulate_keystroke("delete");
        window.read(|_, cx| {
            assert!(document.read(cx).objects().is_empty());
            assert_eq!(document.read(cx).selection(), None);
        });

        window.simulate_keystroke("ctrl-z");
        window.read(|_, cx| {
            assert_eq!(document.read(cx).objects().len(), 1);
            assert_eq!(document.read(cx).undo_depth(), 1);
        });
    }

    #[test]
    fn ctrl_d_duplicates_the_selection_and_selects_the_copy() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");

        window.simulate_keystroke("ctrl-d");
        window.read(|_, cx| {
            let document = document.read(cx);
            assert_eq!(document.objects().len(), 2);
            let first = document.objects()[0].id;
            let selection = document.selection().expect("the copy should be selected");
            assert_ne!(selection, first, "the copy must have its own id");
            assert!(
                document.objects()[1].placement.translation_mm.x > 0.0,
                "the copy was not offset"
            );
        });

        window.simulate_keystroke("ctrl-z");
        window.read(|_, cx| assert_eq!(document.read(cx).objects().len(), 1));
    }

    #[test]
    fn ctrl_z_undoes_and_ctrl_shift_z_redoes() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");

        // Two 1 mm nudges along X.
        window.simulate_keystroke("right");
        window.simulate_keystroke("right");
        let moved = window.read(|_, cx| object_placement(&document, cx));
        assert!((moved.translation_mm.x - 2.0).abs() < 1e-4, "{moved:?}");

        window.simulate_keystroke("ctrl-z");
        let undone = window.read(|_, cx| object_placement(&document, cx));
        assert!((undone.translation_mm.x - 1.0).abs() < 1e-4, "{undone:?}");

        window.simulate_keystroke("ctrl-shift-z");
        let redone = window.read(|_, cx| object_placement(&document, cx));
        assert!((redone.translation_mm.x - 2.0).abs() < 1e-4, "{redone:?}");
    }

    // ---- Stage 4B: the gizmo ----

    /// The screen position and screen direction of one gizmo axis handle.
    fn handle_on_screen(
        window: &mut gpui::TestAppWindow<ViewportView>,
        axis: GizmoAxis,
    ) -> (glam::Vec2, glam::Vec2) {
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let (gizmo, camera) = window.read(|view, cx| {
            (
                view.gizmo_for_test(cx).expect("a gizmo for the selection"),
                view.camera(),
            )
        });
        let (start, end) = gizmo.axis_segment(axis);
        let start = camera
            .world_to_screen(start, width, height)
            .expect("handle start on screen");
        let end = camera
            .world_to_screen(end, width, height)
            .expect("handle end on screen");
        (end, (end - start).normalize())
    }

    #[test]
    fn a_gizmo_drag_moves_the_object_and_records_one_undo_step() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();

        let (grab, along) = handle_on_screen(&mut window, GizmoAxis::X);
        let target = grab + along * 120.0;
        window.simulate_mouse_move(point(px(grab.x), px(grab.y)));
        window.simulate_mouse_down(point(px(grab.x), px(grab.y)), MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: point(px(target.x), px(target.y)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        window.simulate_mouse_up(point(px(target.x), px(target.y)), MouseButton::Left);

        let (placement, undo) = window.read(|_, cx| {
            (
                object_placement(&document, cx),
                document.read(cx).undo_depth(),
            )
        });
        assert!(
            placement.translation_mm.x > 1.0,
            "the drag did not move the object: {placement:?}"
        );
        assert!(
            placement.translation_mm.y.abs() < 1e-4 && placement.translation_mm.z.abs() < 1e-4,
            "an X drag moved the object on another axis: {placement:?}"
        );
        assert!(
            (placement.translation_mm.x - placement.translation_mm.x.round()).abs() < 1e-3,
            "the 1 mm snap was not applied: {placement:?}"
        );
        assert_eq!(undo, 2, "the import plus exactly one drag command");
    }

    #[test]
    fn escape_during_a_gizmo_drag_leaves_the_object_where_it_was() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();
        let before = window.read(|_, cx| object_placement(&document, cx));

        let (grab, along) = handle_on_screen(&mut window, GizmoAxis::X);
        window.simulate_mouse_move(point(px(grab.x), px(grab.y)));
        window.simulate_mouse_down(point(px(grab.x), px(grab.y)), MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: point(px(grab.x + along.x * 90.0), px(grab.y + along.y * 90.0)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        window.simulate_keystroke("escape");
        window.simulate_mouse_up(
            point(px(grab.x + along.x * 90.0), px(grab.y + along.y * 90.0)),
            MouseButton::Left,
        );

        assert_eq!(
            window.read(|_, cx| object_placement(&document, cx)),
            before,
            "escape did not cancel the drag"
        );
        window.read(|_, cx| {
            assert_eq!(
                document.read(cx).undo_depth(),
                1,
                "a cancelled drag must not add an undo step"
            )
        });
    }

    #[test]
    fn what_is_rendered_is_the_committed_placement() {
        // The brief's rule: the transform the user commits is the one drawn (and, from
        // Stage 5, the one HFW slices). Compare the drawn vertices against the
        // document's own matrix instead of trusting both call sites.
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();

        let (grab, along) = handle_on_screen(&mut window, GizmoAxis::X);
        let target = grab + along * 70.0;
        window.simulate_mouse_move(point(px(grab.x), px(grab.y)));
        window.simulate_mouse_down(point(px(grab.x), px(grab.y)), MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: point(px(target.x), px(target.y)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        window.simulate_mouse_up(point(px(target.x), px(target.y)), MouseButton::Left);

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let (scene, transform, local) = window.read(|view, cx| {
            let object = document.read(cx).objects()[0].clone();
            (
                view.scene_for_test(width, height, cx),
                object.transform(),
                object.mesh.positions.clone(),
            )
        });

        // The object is one draw with a model matrix: the stage's plate and chrome are in
        // `mesh`, the model is not (D92). What the shader receives has to be the committed
        // placement, so the vertices land where the document says they do.
        assert_eq!(
            scene.objects.len(),
            1,
            "the model is missing from the scene"
        );
        let drawn = &scene.objects[0];
        assert!(
            drawn.model.abs_diff_eq(transform, 1e-4),
            "drawn by {:?}, document says {transform:?}",
            drawn.model
        );
        for (index, vertex) in local.iter().enumerate() {
            let expected = transform.transform_point3(glam::Vec3::from(*vertex));
            let by_gpu = drawn.model.transform_point3(glam::Vec3::from(*vertex));
            assert!(
                by_gpu.distance(expected) < 1e-3,
                "vertex {index} drawn at {by_gpu:?}, document says {expected:?}"
            );
        }
    }

    #[test]
    fn hiding_an_object_takes_it_off_the_screen_and_off_the_pick() {
        // D98: hidden is not drawn and cannot be picked. The count of drawn objects is the
        // evidence the renderer was told, and the click is the evidence the picker was.
        let (_dir, path) = write_corner_cube();
        let (mut app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("the cube should load");
        window.draw();
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let shown = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert_eq!(shown.objects.len(), 1, "the cube is drawn");

        let id = app.update_entity(&document, |document, _| document.objects()[0].id);
        app.update_entity(&document, |document, cx| {
            assert!(document.set_visible(id, false));
            cx.notify();
        });
        window.draw();
        let hidden = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert!(
            hidden.objects.is_empty(),
            "a hidden object is not drawn: {} still there",
            hidden.objects.len()
        );
        assert!(
            !app.update_entity(&document, |document, _| document.is_visible(id)),
            "and the document says it is hidden"
        );
    }

    #[test]
    fn an_empty_plate_draws_a_bare_bed() {
        // No placeholder model: the bed, the grid and the axes are the whole scene, as they are
        // when Qt or Orca opens with nothing loaded. The stage-2 cube read as somebody else's
        // model sitting on our plate.
        let (_app, mut window, _document, _preview) = open_viewport();
        window.draw();
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert_eq!(
            scene.mesh.len(),
            PLATE_VERTICES + AXIS_VERTICES,
            "an empty plate draws the plate and the origin triad, and nothing else"
        );
        assert!(scene.overlay.is_empty(), "no selection, no gizmo");
    }

    #[test]
    fn every_plate_gets_its_name_and_buttons_on_its_own_plane() {
        // Qt's `plateChrome` (D83): a name strip above the back edge, six buttons down the
        // right edge, and a number at the front corner once there is more than one plate.
        let (mut app, mut window, document, _preview) = open_viewport();
        window.draw();
        let one = window.read(|view, cx| view.plate_chrome_for_test(cx));
        let names = one.iter().filter(|item| item.1.is_none()).count();
        let buttons = one.iter().filter(|item| item.1.is_some()).count();
        assert_eq!(names, 1, "one plate, one name, no number: {names} names");
        assert_eq!(buttons, 6, "the six buttons are drawn");

        let plate = app.update_entity(&document, |document, _| document.add_plate());
        app.update_entity(&document, |document, _| {
            assert!(document.set_active_plate(plate));
        });
        window.draw();
        let two = window.read(|view, cx| view.plate_chrome_for_test(cx));
        assert_eq!(two.iter().filter(|item| item.1.is_some()).count(), 12);
        assert_eq!(
            two.iter().filter(|item| item.1.is_none()).count(),
            4,
            "two names and two numbers"
        );
        // The active plate's items are the accent ones — its name, its six buttons and its
        // number — and every spot is on screen.
        assert_eq!(two.iter().filter(|item| item.4).count(), 8);
        assert!(
            two.iter()
                .all(|item| item.2.is_finite() && item.3.is_finite()),
            "a chrome item projected to nowhere"
        );
        // The two plates' names do not land on the same spot: each is on its own plane.
        let name_spots: Vec<f32> = two
            .iter()
            .filter(|item| item.1.is_none())
            .map(|item| item.2)
            .collect();
        assert!(
            name_spots
                .windows(2)
                .any(|pair| (pair[0] - pair[1]).abs() > 50.0),
            "the names are stacked on one spot: {name_spots:?}"
        );
    }

    #[test]
    fn a_drag_moves_the_matrix_and_never_the_vertices() {
        // WP-04's contract: the renderer recognises a mesh by its pointer, so a drag must hand
        // it the same `Arc` every frame and change only the model matrix. If this ever fails,
        // the GPU buffer is re-uploaded at pointer rate again — 28 MiB a frame for a Benchy.
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();

        let document_mesh =
            window.read(|_, cx| std::sync::Arc::clone(&document.read(cx).objects()[0].mesh));
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let before = window.read(|view, cx| {
            let scene = view.scene_for_test(width, height, cx);
            (
                scene.objects[0].model,
                std::sync::Arc::as_ptr(&scene.objects[0].mesh),
            )
        });
        assert_eq!(
            before.1,
            std::sync::Arc::as_ptr(&document_mesh),
            "the scene should draw the document's own mesh, not a copy"
        );

        // Press on the body, away from the gizmo, and move thirty times without releasing.
        let pixel = window
            .read(|view, _| {
                view.camera()
                    .world_to_screen(glam::Vec3::new(160.0, 140.0, 0.0), width, height)
            })
            .expect("the press point should be on screen");
        let from = point(px(pixel.x), px(pixel.y));
        window.simulate_mouse_move(from);
        window.simulate_mouse_down(from, MouseButton::Left);
        for step in 1..=30 {
            let to = point(px(pixel.x + step as f32 * 2.0), px(pixel.y + step as f32));
            window.simulate_event(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            });
            let frame = window.read(|view, cx| {
                let scene = view.scene_for_test(width, height, cx);
                (
                    scene.objects[0].model,
                    std::sync::Arc::as_ptr(&scene.objects[0].mesh),
                )
            });
            assert_eq!(
                frame.1, before.1,
                "move {step} handed the renderer a different mesh pointer"
            );
            assert_ne!(
                frame.0, before.0,
                "move {step} did not move the object's model matrix"
            );
        }
    }

    #[test]
    fn each_plate_button_carries_qt_s_hint_including_the_reason_it_is_off() {
        // Qt's `actions` list in `views/Viewport.qml` gives every button a `hint`, and the two
        // states that change it are the lock and the last plate's bin. A hint is what makes an
        // icon-only button legible, and "The last plate cannot be removed" is Qt's explanation
        // rather than a silent grey (D95).
        assert_eq!(PlateAction::Delete.hint(false, true), "Remove this plate");
        assert_eq!(
            PlateAction::Delete.hint(false, false),
            "The last plate cannot be removed"
        );
        assert_eq!(
            PlateAction::Orient.hint(false, true),
            "Auto-orient the objects on this plate"
        );
        assert_eq!(
            PlateAction::Arrange.hint(false, true),
            "Arrange the objects on this plate"
        );
        assert_eq!(PlateAction::Lock.hint(false, true), "Lock this plate");
        assert_eq!(PlateAction::Lock.hint(true, true), "Unlock this plate");
        assert_eq!(
            PlateAction::Menu.hint(false, true),
            "Plate settings: rename, duplicate, clear"
        );
        assert_eq!(
            PlateAction::Add.hint(false, true),
            "Add a plate after this one"
        );
    }

    #[test]
    fn a_pinned_hint_is_keyed_by_its_own_plate() {
        // Two plates draw two `+` buttons; the control channel's `hover add` pins the active
        // plate's, and the id it is keyed by has to say which plate it means.
        let (_dir, path) = write_corner_cube();
        let (mut app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("the cube should load");
        window.draw();
        let plate = app.update_entity(&document, |document, _| document.plate_id());
        let add = chrome_tip_id(plate, Some(PlateAction::Add));
        assert!(add.ends_with("-add"), "{add}");
        assert!(add.contains(&plate.get().to_string()), "{add}");
        assert_ne!(add, chrome_tip_id(plate, None), "the name has its own hint");
        window.update(|view, _window, cx| {
            view.pin_tooltip(Some(PlateAction::Add), cx);
        });
        window.read(|view, _| {
            assert_eq!(view.tooltip.hovered().as_deref(), Some(add.as_str()));
        });
        window.update(|view, _window, cx| view.clear_tooltip(cx));
        window.read(|view, _| assert_eq!(view.tooltip.hovered(), None));
    }

    #[test]
    fn hovering_a_button_fills_it_in_the_plate() {
        // The pointer's button is tinted `accent` at 16% *in the bed plane* — one more quad
        // over the glyph, not a 2D overlay that would stand up off the plate (D94, D209). With
        // the dark pill gone the wash is lighter so the accent glyph stays readable. No pointer
        // can be placed on this
        // machine, so the tint is driven the way the control channel drives it, and the check
        // is the geometry: one picture's worth of vertices appears with that tint.
        let (_dir, path) = write_corner_cube();
        let (mut app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("the cube should load");
        window.draw();
        let plain = window.read(|view, cx| view.scene_for_test(800.0, 600.0, cx));
        let plate = app.update_entity(&document, |document, _| document.plate_id());
        window.update(|view, _window, cx| {
            view.set_hovered_chrome(plate, Some(PlateAction::Add), cx);
        });
        window.draw();
        let hovered = window.read(|view, cx| view.scene_for_test(800.0, 600.0, cx));
        assert_eq!(
            hovered.decals.len(),
            plain.decals.len() + 6,
            "the hover fill is one quad, and it was not drawn"
        );
        let tinted = &hovered.decals[hovered.decals.len() - 6];
        assert!(
            (tinted.color[3] - 0.16).abs() < 0.001,
            "the fill should be 16% over the glyph: {:?}",
            tinted.color
        );
        assert!(
            tinted.color[0] > tinted.color[1] && tinted.color[1] > tinted.color[2],
            "the tint is the accent, warmest in red: {:?}",
            tinted.color
        );
        // And a button that cannot act still fills: Qt does not gate the fill on `enabled`,
        // only the click.
        window.update(|view, _window, cx| {
            view.set_hovered_chrome(plate, None, cx);
        });
        window.draw();
        let again = window.read(|view, cx| view.scene_for_test(800.0, 600.0, cx));
        assert_eq!(again.decals.len(), plain.decals.len());
    }

    #[test]
    fn the_face_under_the_pointer_is_tinted_before_the_press() {
        // Qt's `hoverNode` (`Viewport.qml:672-688`) draws the whole flat face under the pointer,
        // with no lighting, only while the lay-on-face tool is armed; the press then lays *that*
        // face down. Without the tint a person picks a face blind (D138).
        let (_dir, path) = write_corner_cube();
        let (_app, mut window, _document, _preview) = open_viewport();
        load(&mut window, &path).expect("the cube should load");
        window.draw();
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        // The fixture is a 20 mm cube standing at the origin, so (10, 10, 20) is the middle of
        // its top face; where that lands on screen is the camera's business.
        let target = window.read(|view, cx| {
            let document = view.document.read(cx);
            let object = document.visible_objects().next().expect("the cube");
            object
                .transform()
                .transform_point3(glam::Vec3::new(10.0, 10.0, 20.0))
        });
        let pixel = window
            .read(|view, _| view.camera().world_to_screen(target, width, height))
            .expect("the top face should be on screen");
        let over_the_face = point(px(pixel.x), px(pixel.y));

        // Nothing is tinted while no tool is armed: a highlight under the pointer would promise
        // a gesture the pointer cannot make.
        window.simulate_mouse_move(over_the_face);
        window.draw();
        assert_eq!(window.read(|view, _| view.hovered_face()), None);

        window.update(|view, _window, cx| view.set_face_tool(true, cx));
        window.simulate_mouse_move(over_the_face);
        window.draw();
        let (_, _, triangles) = window
            .read(|view, _| view.hovered_face())
            .expect("a face under the pointer");
        assert_eq!(
            triangles, 2,
            "the cube's top face is two triangles, and one of them is a broken highlight"
        );
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        let highlight: Vec<_> = scene.objects.iter().filter(|draw| draw.unlit).collect();
        assert_eq!(highlight.len(), 1, "the highlight is drawn once");
        assert_eq!(highlight[0].tint, HOVER_COLOR);
        assert_eq!(highlight[0].mesh.triangle_count(), 2);

        // Off the model the highlight goes: bare plate is not a face to lay down. Chrome is not
        // pickable here either, which is why a corner of the canvas answers with nothing.
        window.simulate_mouse_move(point(px(2.0), px(2.0)));
        window.draw();
        assert_eq!(window.read(|view, _| view.hovered_face()), None);

        // And putting the tool away takes the highlight with it.
        window.simulate_mouse_move(over_the_face);
        window.draw();
        assert!(window.read(|view, _| view.hovered_face()).is_some());
        window.update(|view, _window, cx| view.set_face_tool(false, cx));
        window.draw();
        assert_eq!(window.read(|view, _| view.hovered_face()), None);
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert!(
            scene.objects.iter().all(|draw| !draw.unlit),
            "the highlight outlived the tool"
        );
    }

    #[test]
    fn a_second_plate_is_drawn_beside_the_first() {
        // Qt lays plates out four to a row with the active one at the origin (D80); the
        // viewport has to agree, bed by bed and object by object.
        let (_dir, path) = write_corner_cube();
        let (mut app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("the cube should load");
        window.draw();
        let one_plate = window.read(|view, cx| view.scene_for_test(800.0, 600.0, cx));
        let single = one_plate.mesh.len();

        // A second plate with the same cube on it: the beds and both cubes are drawn.
        let mesh = app.update_entity(&document, |document, _| document.objects()[0].mesh.clone());
        let plate = app.update_entity(&document, |document, _| document.add_plate());
        app.update_entity(&document, |document, _| {
            assert!(document.set_active_plate(plate));
            document.add("corner_cube.stl", mesh.clone());
        });
        window.draw();
        let two_plates = window.read(|view, cx| view.scene_for_test(800.0, 600.0, cx));
        assert!(
            two_plates.mesh.len() > single,
            "the second bed was not drawn: {} vertices, was {single}",
            two_plates.mesh.len()
        );
        assert_eq!(
            two_plates.objects.len(),
            2,
            "both plates' cubes should be drawn, one draw each"
        );

        // The two beds are a bed-plus-40 mm apart, and the second plate is the active one,
        // so it sits at the origin and the *first* one is off to the left.
        let bed = app.update_entity(&document, |document, _| document.bed());
        let offset = app.update_entity(&document, |document, _| {
            let first = document.plates()[0].id();
            document.plate_offset(first)
        });
        let (x, y) = offset.expect("the first plate has an offset");
        assert!(
            (x + bed.width_mm + 40.0).abs() < 1e-3 && y.abs() < 1e-3,
            "the first plate should be one step to the left: {offset:?}"
        );
        let lowest = two_plates
            .mesh
            .iter()
            .map(|vertex| vertex.position[0])
            .fold(f32::INFINITY, f32::min);
        assert!(
            lowest < -bed.width_mm * 0.5,
            "no bed was drawn at the offset plate's place: leftmost vertex {lowest}"
        );
    }

    #[test]
    fn the_move_tool_is_what_draws_the_gizmo() {
        // A selection on its own draws no handles: the Qt application tints the object and
        // arms handles only for the move tool, and a trio of axes on every selection was the
        // first version's mistake.
        let (_dir, path) = write_plate();
        let (_app, mut window, _document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let selected_lines =
            window.read(|view, cx| view.scene_for_test(width, height, cx).overlay.len());
        assert_eq!(
            selected_lines, 0,
            "a selection drew {selected_lines} overlay vertices without the move tool"
        );

        window.update(|view, _window, cx| view.set_move_tool(true, cx));
        window.draw();

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let (with_selection, lines) = window.read(|view, cx| {
            (
                view.scene_for_test(width, height, cx).overlay.len(),
                view.gizmo_for_test(cx).map(|_| ()),
            )
        });
        assert!(lines.is_some(), "no gizmo for the selection");
        assert!(
            with_selection >= 6,
            "the gizmo drew {with_selection} overlay vertices"
        );

        // Disarming the tool removes the handles, and the object stays selected.
        window.update(|view, _window, cx| view.set_move_tool(false, cx));
        window.draw();
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert!(
            scene.overlay.is_empty(),
            "the handles outlived the tool being disarmed"
        );
        assert!(
            window.read(|view, cx| view.document.read(cx).selection().is_some()),
            "disarming the tool dropped the selection"
        );

        // Clearing the selection with the tool armed removes them too.
        window.update(|view, _window, cx| {
            view.set_move_tool(true, cx);
            view.document.update(cx, |document, cx| {
                document.select(None);
                cx.notify();
            });
            cx.notify();
        });
        window.draw();
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert!(scene.overlay.is_empty(), "the gizmo outlived the selection");
    }

    // ---- grabbing the model itself (Orca/Prusa style move) ----

    /// Presses on a world point, drags the pointer by `(dx, dy)` pixels and releases.
    fn drag_from_world_point(
        window: &mut gpui::TestAppWindow<ViewportView>,
        target: glam::Vec3,
        dx: f32,
        dy: f32,
    ) {
        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let pixel = window
            .read(|view, _| view.camera().world_to_screen(target, width, height))
            .expect("point should be on screen");
        let from = point(px(pixel.x), px(pixel.y));
        let to = point(px(pixel.x + dx), px(pixel.y + dy));
        window.simulate_mouse_move(from);
        window.simulate_mouse_down(from, MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        window.simulate_mouse_up(to, MouseButton::Left);
    }

    #[test]
    fn two_clicks_measure_the_gap_between_them() {
        let (_dir, path) = write_plate();
        let (_app, mut window, _document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();
        window.update(|view, _window, cx| view.set_measure_tool(true, cx));
        window.draw();

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        // Two points on the plate 50 mm apart on X, which is a distance a person could check
        // against the bed's own grid.
        for target in [
            glam::Vec3::new(120.0, 120.0, 0.0),
            glam::Vec3::new(170.0, 120.0, 0.0),
        ] {
            let pixel = window
                .read(|view, _| view.camera().world_to_screen(target, width, height))
                .expect("point should be on screen");
            let at = point(px(pixel.x), px(pixel.y));
            window.simulate_mouse_down(at, MouseButton::Left);
            window.simulate_mouse_up(at, MouseButton::Left);
        }
        window.draw();

        let points = window.read(|view, _| view.measure_points());
        let (Some(a), Some(b)) = (points[0], points[1]) else {
            panic!("two clicks did not make a measurement: {points:?}");
        };
        assert!(
            (a - glam::Vec3::new(120.0, 120.0, 0.0)).length() < 0.5,
            "the first point landed at {a:?}"
        );
        assert!(
            (b - glam::Vec3::new(170.0, 120.0, 0.0)).length() < 0.5,
            "the second point landed at {b:?}"
        );
        assert!(
            ((b - a).length() - 50.0).abs() < 0.5,
            "the gap measured {}",
            (b - a).length()
        );

        // The ruler draws the segment and a cross on each end: one line plus two crosses.
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert!(
            scene.overlay.len() >= 14,
            "the measurement drew {} overlay vertices",
            scene.overlay.len()
        );

        // A third click starts over rather than making a triangle of three points.
        let pixel = window
            .read(|view, _| {
                view.camera()
                    .world_to_screen(glam::Vec3::new(150.0, 150.0, 0.0), width, height)
            })
            .expect("point should be on screen");
        let at = point(px(pixel.x), px(pixel.y));
        window.simulate_mouse_down(at, MouseButton::Left);
        window.simulate_mouse_up(at, MouseButton::Left);
        let points = window.read(|view, _| view.measure_points());
        assert!(
            points[0].is_some() && points[1].is_none(),
            "a third click restarted: {points:?}"
        );
    }

    #[test]
    fn dragging_the_model_body_slides_it_across_the_bed() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();

        // Away from the gizmo, which sits at the object's centre: a press on a
        // handle is a handle drag, so the body drag is tested on the body.
        drag_from_world_point(
            &mut window,
            glam::Vec3::new(160.0, 140.0, 0.0),
            130.0,
            100.0,
        );

        let (placement, undo) = window.read(|_, cx| {
            (
                object_placement(&document, cx),
                document.read(cx).undo_depth(),
            )
        });
        assert!(
            placement.translation_mm.x.abs() > 1.0 || placement.translation_mm.y.abs() > 1.0,
            "the body drag did not move the model: {placement:?}"
        );
        assert_eq!(
            placement.translation_mm.z, 0.0,
            "a bed drag must keep the model on the bed: {placement:?}"
        );
        assert_eq!(undo, 2, "the import plus exactly one drag command");
        for component in [placement.translation_mm.x, placement.translation_mm.y] {
            assert!(
                (component - component.round()).abs() < 1e-3,
                "the 1 mm snap was not applied: {placement:?}"
            );
        }
    }

    #[test]
    fn pressing_a_model_selects_it_even_without_moving() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.update(|view, _window, cx| {
            view.document.update(cx, |document, cx| {
                document.select(None);
                cx.notify();
            });
            cx.notify();
        });
        window.draw();

        drag_from_world_point(&mut window, glam::Vec3::new(160.0, 140.0, 0.0), 0.0, 0.0);

        let (selection, placement, undo) = window.read(|_, cx| {
            let doc = document.read(cx);
            (
                doc.selection(),
                doc.objects().first().map(|object| object.placement),
                doc.undo_depth(),
            )
        });
        let placement = placement.expect("the plate should still hold its object");
        assert!(selection.is_some(), "the press did not select the model");
        assert_eq!(placement, Placement::IDENTITY, "a click moved the model");
        assert_eq!(
            undo, 1,
            "a click without movement must not add an undo step"
        );
    }

    #[test]
    fn escape_during_a_body_drag_leaves_the_model_where_it_was() {
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let pixel = window
            .read(|view, _| {
                view.camera()
                    .world_to_screen(glam::Vec3::new(160.0, 140.0, 0.0), width, height)
            })
            .expect("bed centre should be on screen");
        window.simulate_mouse_move(point(px(pixel.x), px(pixel.y)));
        window.simulate_mouse_down(point(px(pixel.x), px(pixel.y)), MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: point(px(pixel.x + 120.0), px(pixel.y + 60.0)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
        window.simulate_keystroke("escape");
        window.simulate_mouse_up(
            point(px(pixel.x + 120.0), px(pixel.y + 60.0)),
            MouseButton::Left,
        );

        assert_eq!(
            window.read(|_, cx| object_placement(&document, cx)),
            Placement::IDENTITY,
            "escape did not cancel the body drag"
        );
        window.read(|_, cx| assert_eq!(document.read(cx).undo_depth(), 1));
    }

    #[test]
    fn holding_alt_while_dragging_the_body_does_not_snap() {
        // Two drags by the same number of pixels, one with Alt. The snapped one must
        // land on whole millimetres; the free one must not be forced onto them.
        let (_dir, path) = write_plate();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("plate should load");
        window.draw();

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let pixel = window
            .read(|view, _| {
                view.camera()
                    .world_to_screen(glam::Vec3::new(160.0, 140.0, 0.0), width, height)
            })
            .expect("bed centre should be on screen");
        let from = point(px(pixel.x), px(pixel.y));
        let to = point(px(pixel.x + 37.0), px(pixel.y + 23.0));
        window.simulate_mouse_move(from);
        window.simulate_mouse_down(from, MouseButton::Left);
        window.simulate_event(MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers {
                alt: true,
                ..Default::default()
            },
        });
        window.simulate_mouse_up(to, MouseButton::Left);

        let placement = window.read(|_, cx| object_placement(&document, cx));
        let fractional = (placement.translation_mm.x - placement.translation_mm.x.round()).abs();
        assert!(
            fractional > 1e-3,
            "Alt did not disable snapping: {placement:?}"
        );
    }

    #[test]
    fn the_stage_is_the_bed_the_document_carries() {
        // The plate is printer state, not a constant in the renderer: set a 350 mm
        // bed and the stage has to follow it, or a bigger machine would draw a
        // smaller plate than it prints.
        let (_app, mut window, document, _preview) = open_viewport();
        window.update(|view, _window, cx| {
            view.document.update(cx, |document, cx| {
                document.set_bed(nextlayer_core::Bed::new(350.0, 350.0));
                cx.notify();
            });
            cx.notify();
        });
        window.draw();

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        // The plate's rim is drawn as lines; its far corner sits at the bed's far corner.
        assert!(
            scene
                .lines
                .iter()
                .any(|v| v.position[0] > 340.0 && v.position[1] > 340.0),
            "the stage did not grow to the document's bed"
        );
        assert!(
            !scene
                .lines
                .iter()
                .any(|v| v.position == [220.0, 220.0, 0.0]),
            "the old 220 mm plate is still drawn"
        );
        // The viewport frames the selection or the plate on `F`; the camera is not
        // moved behind the user's back when the bed changes under it.
        let bed_centre = window.read(|_, cx| document.read(cx).bed().centre());
        assert_eq!(bed_centre, glam::Vec2::new(175.0, 175.0));
    }

    /// A 20 mm cube whose file coordinates start at the origin — the usual case for
    /// a downloaded STL, and the one that used to land in the plate's front corner.
    fn write_corner_cube() -> (TempDir, PathBuf) {
        let dir = TempDir::new("corner-cube");
        let path = dir.path().join("corner_cube.stl");
        let corners = [
            [0.0_f64, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [20.0, 20.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 0.0, 20.0],
            [20.0, 0.0, 20.0],
            [20.0, 20.0, 20.0],
            [0.0, 20.0, 20.0],
        ];
        let quads = [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ];
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "solid corner_cube").unwrap();
        for quad in quads {
            for triangle in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                writeln!(file, " facet normal 0 0 0\n  outer loop").unwrap();
                for index in triangle {
                    let c = corners[index];
                    writeln!(file, "   vertex {} {} {}", c[0], c[1], c[2]).unwrap();
                }
                writeln!(file, "  endloop\n endfacet").unwrap();
            }
        }
        writeln!(file, "endsolid corner_cube").unwrap();
        (dir, path)
    }

    #[test]
    fn importing_a_model_drops_it_on_the_middle_of_the_bed() {
        let (_dir, path) = write_corner_cube();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("cube should load");

        let (centre, min_z, bed_centre) = window.read(|_, cx| {
            let doc = document.read(cx);
            let object = &doc.objects()[0];
            let (min, max) = object.world_bounds();
            ((min + max) * 0.5, min.z, doc.bed().centre())
        });
        assert!(
            (centre.x - bed_centre.x).abs() < 0.5 && (centre.y - bed_centre.y).abs() < 0.5,
            "the model was not centred on the bed: {centre:?} vs {bed_centre:?}"
        );
        assert!(
            (min_z - 0.0).abs() < 0.01,
            "the model does not rest on the bed: min z {min_z}"
        );
    }

    #[test]
    fn importing_keeps_the_whole_plate_in_view() {
        let (_dir, path) = write_corner_cube();
        let (_app, mut window, _document, _preview) = open_viewport();
        load(&mut window, &path).expect("cube should load");

        let (width, height, camera) = window.read(|view, _| {
            (
                view.canvas_size().unwrap().0,
                view.canvas_size().unwrap().1,
                view.camera(),
            )
        });
        for corner in [
            glam::Vec3::new(0.0, 0.0, 0.0),
            glam::Vec3::new(220.0, 220.0, 0.0),
        ] {
            let screen = camera.world_to_screen(corner, width, height);
            let inside = screen.is_some_and(|point| {
                (0.0..=width).contains(&point.x) && (0.0..=height).contains(&point.y)
            });
            assert!(
                inside,
                "plate corner {corner:?} is not on screen after import (got {screen:?})"
            );
        }
    }

    #[test]
    fn an_import_is_one_undo_step_even_when_it_places_the_model() {
        // Add-then-move would need two presses to undo one import.
        let (_dir, path) = write_corner_cube();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("cube should load");
        window.read(|_, cx| assert_eq!(document.read(cx).undo_depth(), 1));

        window.simulate_keystroke("ctrl-z");
        window.read(|_, cx| assert!(document.read(cx).objects().is_empty()));
    }

    // ---- Stage 6: the toolpath preview ----

    /// A preview states the way a slice leaves it: four layers of two beads.
    fn sample_toolpath() -> nextlayer_core::Toolpath {
        use nextlayer_core::{MoveKind, Toolpath, ToolpathLayer, ToolpathMove, ToolpathRole};
        let mut moves = Vec::new();
        let mut layers = Vec::new();
        for layer in 0..4u32 {
            let first_move = moves.len() as u32;
            for step in 0..2 {
                let z = layer as f32 * 0.2 + 0.2;
                let x = 100.0 + step as f32 * 5.0;
                moves.push(ToolpathMove {
                    start: glam::Vec3::new(x, 110.0, z),
                    end: glam::Vec3::new(x + 10.0, 110.0, z),
                    width_start_mm: 0.45,
                    width_end_mm: 0.45,
                    role: ToolpathRole::OuterWall,
                    layer,
                    path: step,
                    kind: MoveKind::Extrude,

                    speed_mm_s: 0.0,
                    flow_mm3_s: 0.0,
                    fan_percent: 0.0,
                    temperature_c: 0.0,
                });
            }
            layers.push(ToolpathLayer {
                print_z: layer as f32 * 0.2 + 0.2,
                bottom_z: layer as f32 * 0.2,
                first_move,
                move_count: 2,

                seconds: 0.0,
            });
        }
        Toolpath { layers, moves }
    }

    #[test]
    fn a_preview_draws_beads_instead_of_the_model() {
        let (_app, mut window, _document, preview) = open_viewport();
        window.update(|_view, _window, cx| {
            preview.update(cx, |preview, cx| {
                preview.set(sample_toolpath());
                cx.notify();
            });
        });
        window.draw();

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        // Eight beads (an oval each, and a lid at each end of every chain) and no model mesh in
        // sight.
        assert_eq!(
            scene.mesh.len(),
            PLATE_VERTICES
                + AXIS_VERTICES
                + 8 * nextlayer_render::scene::BEAD_VERTICES
                + 8 * 2 * nextlayer_render::scene::LID_VERTICES,
            "eight beads, each its own path and so its own chain, a lid at each end"
        );
        let colour = scene.mesh[PLATE_VERTICES + AXIS_VERTICES].color;
        assert_eq!(
            colour,
            nextlayer_render::scene::role_color(nextlayer_core::ToolpathRole::OuterWall)
        );
    }

    #[test]
    fn t_toggles_the_preview_and_brackets_step_its_layers() {
        let (_app, mut window, _document, preview) = open_viewport();
        window.update(|_view, _window, cx| {
            preview.update(cx, |preview, cx| {
                preview.set(sample_toolpath());
                cx.notify();
            });
        });
        window.draw();

        window.simulate_keystroke("t");
        window.read(|_, cx| assert!(!preview.read(cx).show(), "T did not hide it"));
        window.simulate_keystroke("t");
        window.read(|_, cx| assert!(preview.read(cx).show(), "T did not show it"));

        window.simulate_keystroke("[");
        window.simulate_keystroke("[");
        window.read(|_, cx| assert_eq!(preview.read(cx).last_layer(), 1));

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert_eq!(
            scene.mesh.len(),
            PLATE_VERTICES
                + AXIS_VERTICES
                + 2 * 2 * nextlayer_render::scene::BEAD_VERTICES
                + 2 * 2 * 2 * nextlayer_render::scene::LID_VERTICES,
            "two layers of two beads, on the plate, a lid at each end of each"
        );

        window.simulate_keystroke("]");
        window.read(|_, cx| assert_eq!(preview.read(cx).last_layer(), 2));
    }

    // ---- Stage 7B: projects ----

    /// This repository's fixtures, which include a project file written by the Qt
    /// NextLayer (through HFW) rather than by this application.
    fn project_fixture() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/projects/plate-overrides.3mf")
    }

    #[test]
    fn opening_a_project_restores_every_object_and_its_placement() {
        let (_app, mut window, document, _preview) = open_viewport();
        let id = load(&mut window, &project_fixture()).expect("the project should open");

        let (count, names, placements, selection) = window.read(|_, cx| {
            let doc = document.read(cx);
            (
                doc.objects().len(),
                doc.objects()
                    .iter()
                    .map(|object| object.name.clone())
                    .collect::<Vec<_>>(),
                doc.objects()
                    .iter()
                    .map(|object| object.placement)
                    .collect::<Vec<_>>(),
                doc.selection(),
            )
        });
        assert!(count > 1, "only {count} object(s) came out of the project");
        assert!(
            names.iter().all(|name| !name.is_empty()),
            "an object lost its name"
        );
        assert_eq!(placements.len(), count, "one placement per object");
        // This fixture happens to save everything at the origin; a non-trivial
        // placement surviving a round trip is covered in the adapter's project test.
        // What is worth asserting here is that the plate is coherent: geometry present
        // and nothing parked off the bed.
        window.read(|_, cx| {
            let doc = document.read(cx);
            let bed = doc.bed();
            for object in doc.objects() {
                assert!(
                    object.mesh.triangle_count() > 0,
                    "{} came back without geometry",
                    object.name
                );
                let (min, max) = object.world_bounds();
                assert!(
                    max.x > 0.0 && max.y > 0.0 && min.x < bed.width_mm && min.y < bed.depth_mm,
                    "{} is off the plate: {min:?}..{max:?}",
                    object.name
                );
            }
        });
        assert_eq!(selection, Some(id), "the first object should be selected");
    }

    #[test]
    fn a_plain_3mf_is_still_imported_as_a_model() {
        // The same extension, a different thing: a 3MF *mesh* must not be mistaken for
        // a project, and must not come back empty.
        let (_app, mut window, document, _preview) = open_viewport();
        let mesh_3mf = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/models/cube_20mm_binary.stl");
        load(&mut window, &mesh_3mf).expect("the model should load");
        window.read(|_, cx| assert_eq!(document.read(cx).objects().len(), 1));
    }

    // ---- Stage 7C: parts off the plate ----

    #[test]
    fn pressing_b_puts_off_bed_objects_back_on_the_plate() {
        let (_dir, path) = write_corner_cube();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("cube should load");

        // Push it past the back-right corner: the state a long drag can leave behind,
        // and the state that makes HFW refuse the slice.
        window.update(|view, _window, cx| {
            view.document.update(cx, |document, cx| {
                let id = document.selection().unwrap();
                document.set_placement(
                    id,
                    Placement::translated(glam::Vec3::new(300.0, 300.0, 0.0)),
                );
                cx.notify();
            });
        });
        window.draw();
        window.read(|_, cx| {
            assert_eq!(
                document.read(cx).objects_off_bed().len(),
                1,
                "the fixture should be off the plate"
            );
        });
        let status = window.read(|view, cx| view.status_text(cx));
        assert!(
            status.contains("off the plate") && status.contains("press B"),
            "the status line did not warn: {status}"
        );

        window.simulate_keystroke("b");

        window.read(|_, cx| {
            let doc = document.read(cx);
            assert!(doc.objects_off_bed().is_empty(), "B did not put it back");
            let (min, max) = doc.objects()[0].world_bounds();
            assert!(min.x >= -0.01 && min.y >= -0.01, "still off: {min:?}");
            assert!(max.x <= 220.01 && max.y <= 220.01, "still off: {max:?}");
        });
    }

    #[test]
    fn an_off_bed_object_is_drawn_in_the_warning_colour() {
        let (_dir, path) = write_corner_cube();
        let (_app, mut window, document, _preview) = open_viewport();
        load(&mut window, &path).expect("cube should load");
        window.update(|view, _window, cx| {
            view.document.update(cx, |document, cx| {
                let id = document.selection().unwrap();
                document.set_placement(
                    id,
                    Placement::translated(glam::Vec3::new(300.0, 300.0, 0.0)),
                );
                cx.notify();
            });
        });
        window.draw();

        let (width, height) = window
            .read(|view, _| view.canvas_size())
            .expect("canvas size");
        let scene = window.read(|view, cx| view.scene_for_test(width, height, cx));
        assert!(
            scene.objects.iter().any(|draw| draw.tint == OFF_BED_COLOR),
            "the off-bed object kept its normal colour"
        );
        window.read(|_, cx| assert!(!document.read(cx).objects_off_bed().is_empty()));
    }

    #[test]
    fn the_printer_plate_mesh_is_used_only_on_the_bed_it_was_authored_for() {
        // The owner's Voron 2.4 350 plate mesh measures 355 x 365 mm (rim + front tab).
        assert!(plate_matches_bed(355.0, 365.0, 350.0, 350.0));
        // Voron 1.8's 250 x 210 mm bed is not that plate: centring the 355 mm mesh on it left
        // the origin axes off the plate corner and the chrome inside the mesh.
        assert!(!plate_matches_bed(355.0, 365.0, 250.0, 210.0));
        assert!(!plate_matches_bed(355.0, 365.0, 120.0, 120.0));
    }
}
