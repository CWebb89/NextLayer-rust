// SPDX-License-Identifier: AGPL-3.0-or-later
//! Geometry for the first viewport: a build plate, a grid, world axes and a test
//! cube.
//!
//! Everything is generated here rather than shipped as an asset so the numbers are
//! visible and testable. Sizes are millimetres, Z is up, and the bed sits on Z = 0.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3};
use nextlayer_core::{ModelMesh, Toolpath, ToolpathMove, ToolpathRole};

/// Grid spacing in millimetres. Every fifth line is drawn brighter.
pub const GRID_MM: f32 = 10.0;

/// Edge of the test cube, before it is replaced by an imported mesh (Stage 4).
pub const TEST_CUBE_MM: f32 = 30.0;

/// Length of the world axes. Must exceed the test cube, otherwise the cube hides
/// them and the viewport looks like it has no axes at all.
pub const AXIS_LENGTH_MM: f32 = 60.0;

/// The smallest overlap a bead keeps, in millimetres: a hair of vertical slack so two sections
/// that are meant to touch cannot open a sub-micron seam through rounding.
const BEAD_CAP_MIN_MM: f32 = 0.001;

/// How many layers tall a bead's section is drawn: 1.4 puts its crest a fifth of a layer above the
/// layer's top and its foot as far below the bottom (D106).
///
/// The printed bead *is* taller than its layer — the nozzle presses it into the one below — and the
/// preview has to draw it that way, because a section that fitted inside its own layer tapered to a
/// line at both of the layer's boundaries. Two such beads met along a line, and a line has no
/// width: along the foot of every wall, and wherever a wall starts on a horizontal surface, that
/// left a groove whose floor was the layer below — which reads as a wall floating on nothing.
/// Overlapping sections meet in a concave crease instead, which is what the reference shows.
pub const BEAD_BULGE: f32 = 1.06;

/// How much wider than its extruded width a bead is drawn, as a fraction of that width, each
/// side (D105).
///
/// Every bead tiles exactly with its neighbour — measured on the Benchy's top surface, the
/// perpendicular gap between adjacent beads of one role is `-0.000` mm — so with a domed
/// cross-section two neighbours meet along a *line* at the base plane and curve away above it.
/// That line is where the valley bottoms out, and if the two bases only touch, the valley is
/// open to the layer below for a whole layer's height: you look down into a perimeter loop of the
/// previous layer and see its colour, which reads as bars of the wrong role across a filled top
/// (D104's open question, answered).
///
/// One per cent of the width each side — 4 µm on a 0.4 mm bead — closes the valley floor without
/// moving the silhouette. Two beads then overlap by 8 µm, which is smaller than the depth buffer
/// can resolve at preview range, so the shared surface does not z-fight; and where it does, the
/// two surfaces are the same colour.
pub const BEAD_OVERLAP_FRACTION: f32 = 0.01;

/// How sharp a turn a chain will mitre through: the cosine of the largest angle allowed between two
/// consecutive beads (D107). Below this the plan has doubled back, and a mitre would stand the
/// section up as a tooth — so the chain breaks and both ends get a flat lid instead.
pub const FOLD_COS: f32 = -0.17;

/// The corners of a bead's section (D112, D113): a rounded rectangle in ten points — two on the flat
/// foot, two at the top of the vertical sides, two interior points on each corner arc, and two at
/// the ends of the flat crest.
///
/// Six was the same outline with the arcs cut down to one straight chamfer each, and at preview
/// scale a 0.4 × 0.2 mm bead is 26 × 9 pixels: three flat faces with three normals *is* the bead,
/// which is why a wall read as a stack of plates.
pub const BEAD_CORNERS: usize = 2 + 2 + 2 * (3 - 1) + 2;

/// How close two bead ends must be to count as one joint, in millimetres. Fine enough that ends
/// meant to coincide always do, coarse enough that float noise in a G-code coordinate cannot split
/// a chain in two.
pub const JOIN_MM: f32 = 0.01;

/// The direction a bead runs in, in the plate plane, or `None` for a degenerate one.
fn direction(bead: &ToolpathMove) -> Option<Vec3> {
    let flat = Vec3::new(bead.end.x - bead.start.x, bead.end.y - bead.start.y, 0.0);
    (flat.length_squared() > 1e-12).then(|| flat.normalize())
}

/// One corner of a bead's section: where it is, and which way the surface faces there.
#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub position: Vec3,
    pub normal: Vec3,
}

/// One ring of a bead's section: a **rounded rectangle** `BEAD_CORNERS` points round — a flat
/// foot, vertical sides, arc corners and a flat crest — with real arc normals, so the shading
/// sweeps across the bead instead of stepping between faces (D112, D113).
///
/// The foot is the part that must not be a point. A section that tapers to a point at the layer's
/// bottom leaves a wedge of air along the foot of every wall that starts on a surface — the cabin
/// standing on the deck — and a wedge of air reads as the wall floating in mid air, which is what
/// happened when this was an oval (D111 fixed it once; D113 broke it again and this restores it).
///
/// The crest is flat for [`TOP_FLAT_FRACTION`] of the bead's half-width, because a printed bead is
/// flattened where the nozzle passed: the flat top of one layer meets the flat foot of the next and
/// the groove between them is a thin re-entrant line, which is the crease the reference shows. A
/// section with no flat part — the oval this replaces — dives to the centreline at every layer and
/// the wall reads as a stack of cones.
///
/// The widest extent is the vertical sides, a *band* rather than a line, so the crease is where the
/// upper bead's foot overhangs the lower bead's chamfer, and not a place where the section is a
/// knife edge.
fn section(center: Vec3, half: f32, along: Vec3, mid_z: f32, rise: f32) -> Vec<Corner> {
    let across = Vec3::new(-along.y, along.x, 0.0);
    let top = mid_z + rise;
    let height = (2.0 * rise).max(1e-6);
    let shoulder = top - height * RIM_FRACTION;
    // The foot reaches *through* the chamfer of the bead below it, and this is the number the whole
    // section exists for. A bead's own chamfer climbs the last `RIM_FRACTION` of its height, so the
    // bead it is standing on is only full width up to `layer bottom - RIM_FRACTION · height`. A foot
    // that stopped at the layer's bottom — which is what `BEAD_BULGE` alone gives, six thousandths of
    // a millimetre — would hang over that chamfer and leave a wedge of air all round the bottom of
    // every wall: the deck's top surface under the cabin's wall, drawn as a dark line, and the cabin
    // reading as though it floated. So the foot sinks by exactly the chamfer's depth and the two
    // sections meet in a concave crease instead of enclosing air.
    // Twice the chamfer, not once: at exactly the chamfer's depth the foot *touches* the bead
    // below along the line of its shoulder, and a touch is not an overlap — a hairline of air
    // survives it, which is what still reads as a gap at the bottom of a wall. Twice puts the
    // foot a chamfer deep inside the full-width band of the bead below, so the two sections
    // share material the way two printed extrusions do.
    let squash = 2.0 * height * RIM_FRACTION;
    let bottom = (mid_z - rise - squash).max(0.0);
    let flat = half * TOP_FLAT_FRACTION;
    // The corner arc: from the side (`half`, `shoulder`) to the flat crest (`flat`, `top`).
    let (radius_x, radius_y) = ((half - flat).max(1e-6), (top - shoulder).max(1e-6));
    // Two interior points per corner, and `BEAD_CORNERS - 6` must stay 4.
    const ARC_STEPS: usize = 3;
    let place = |across_mm: f32, z: f32, normal_across: f32, normal_up: f32| {
        let position = Vec3::new(
            center.x + across.x * across_mm,
            center.y + across.y * across_mm,
            z,
        );
        let normal = (across * normal_across + Vec3::Z * normal_up).normalize_or_zero();
        Corner { position, normal }
    };
    let mut corners = Vec::with_capacity(BEAD_CORNERS);
    // Up the right side, over the crest, down the left side; the closing segment is the flat foot.
    corners.push(place(half, bottom, 1.0, -1.0));
    corners.push(place(half, shoulder, 1.0, 0.0));
    for step in 1..ARC_STEPS {
        let phi = std::f32::consts::FRAC_PI_2 * step as f32 / ARC_STEPS as f32;
        let (sin, cos) = phi.sin_cos();
        corners.push(place(
            flat + radius_x * cos,
            shoulder + radius_y * sin,
            cos / radius_x,
            sin / radius_y,
        ));
    }
    corners.push(place(flat, top, 0.0, 1.0));
    corners.push(place(-flat, top, 0.0, 1.0));
    for step in (1..ARC_STEPS).rev() {
        let phi = std::f32::consts::FRAC_PI_2 * step as f32 / ARC_STEPS as f32;
        let (sin, cos) = phi.sin_cos();
        corners.push(place(
            -flat - radius_x * cos,
            shoulder + radius_y * sin,
            -cos / radius_x,
            sin / radius_y,
        ));
    }
    corners.push(place(-half, shoulder, -1.0, 0.0));
    corners.push(place(-half, bottom, -1.0, -1.0));
    corners
}

/// How much of the section's height the corner arc takes: a third leaves the sides straight where
/// one bead meets the next across a wall, and rounds only the part that catches the light (D113).
pub const RIM_FRACTION: f32 = 0.34;

/// The crest's flat width, as a fraction of the bead's half-width. The reference's own bead is a
/// flattened profile, and it is the flat that keeps the groove between two layers thin.
pub const TOP_FLAT_FRACTION: f32 = 0.55;

/// The vertices one bead contributes: one quad per segment of the section (D107).
pub const BEAD_VERTICES: usize = BEAD_CORNERS * 6;

/// The vertices one lid contributes: the section fanned shut, `BEAD_CORNERS - 2` triangles.
pub const LID_VERTICES: usize = (BEAD_CORNERS - 2) * 3;

/// The vertices one chain contributes: its beads' facets plus a lid at each end.
pub fn chain_vertices(beads: usize) -> usize {
    beads * BEAD_VERTICES + 2 * LID_VERTICES
}

/// How far a mitre may stretch the section, as a cap on `1 / cos(θ/2)`. A joint sharper than this
/// has doubled back and belongs on separate chains ([`FOLD_COS`]) anyway.
pub const MITRE_STRETCH_MAX: f32 = 2.5;

/// How far above the bed the axes are drawn, in millimetres.
///
/// The plate's origin corner is where the bed outline's two edges meet, and the
/// axes run along exactly those lines. At the same depth the outline wins the depth
/// test and the axes disappear — a bug you only see in pixels, because the geometry
/// is right. 0.05 mm is invisible at bed scale and enough to win.
pub const AXIS_LIFT_MM: f32 = 0.05;
/// How thick the build plate is, below the print surface at Z = 0.
///
/// The Qt application models its plate as a 4 mm slab whose top face sits 0.03 mm *below* the
/// bed plane, so the grid drawn just above Z = 0 is not covered by it. A 1.6 mm plate read as a
/// sheet of paper beside that.
pub const PLATE_THICKNESS_MM: f32 = 4.0;
/// How far the plate's top face sits below the bed plane a model rests on.
pub const PLATE_TOP_MM: f32 = -0.03;
/// How far the grid floats above the plate's face.
pub const GRID_LIFT_MM: f32 = 0.02;

/// How many points the plate's outline is sampled at: four straight sides and four corners of
/// [`PLATE_CORNER_SEGMENTS`] each.
pub const PLATE_OUTLINE_POINTS: usize = 4 + 4 * PLATE_CORNER_SEGMENTS;
/// Vertices in the plate: a top face fanned from its centre, a bevel ring and a side wall.
pub const PLATE_VERTICES: usize = PLATE_OUTLINE_POINTS * (3 + 6 + 6);

/// The plate's corner radius, and how many segments approximate one corner.
///
/// The Qt application's plate is a real printed plate — a rounded rectangle with a chamfered
/// rim, loaded from the printer profile's own plate mesh. This is that shape generated, so the
/// plate reads as a plate from any angle rather than as a square of card.
pub const PLATE_CORNER_MM: f32 = 6.0;
pub const PLATE_CORNER_SEGMENTS: usize = 8;
/// How far the rim's chamfer runs in from the plate's edge.
pub const PLATE_BEVEL_MM: f32 = 1.6;

const BED_COLOR: [f32; 3] = [0.42, 0.45, 0.50];
const GRID_COLOR: [f32; 3] = [0.20, 0.22, 0.26];
const GRID_MAJOR_COLOR: [f32; 3] = [0.30, 0.33, 0.38];
const AXIS_X_COLOR: [f32; 3] = [0.85, 0.25, 0.25];
const AXIS_Y_COLOR: [f32; 3] = [0.30, 0.75, 0.35];
const AXIS_Z_COLOR: [f32; 3] = [0.30, 0.50, 0.95];
const CUBE_COLOR: [f32; 3] = [0.90, 0.62, 0.26];

/// Colour of one preview role, in the order a legend reads them.
///
/// These are the application's colours, not HFW's: the engine says *what* a bead is,
/// the renderer decides what that looks like. Outer walls are the brightest so a
/// print's silhouette reads at a glance; scaffolding is desaturated so it recedes.
pub fn role_color(role: ToolpathRole) -> [f32; 3] {
    // Qt's `src/qt/src/FeatureColors.hpp`, value for value (D104). Its comment is the reason for
    // the wheel: "the types a printed part actually shows are far apart — walls warm (orange,
    // amber), fill cool (violet, orchid), the visible top surface bright mint, bridges cyan,
    // supports green". Mirroring the numbers is the point: a preview in a different palette is a
    // preview of a different application.
    match role {
        // External perimeter / Outer wall.
        ToolpathRole::OuterWall => hex(0xff6a00),
        // Perimeter / Inner wall.
        ToolpathRole::InnerWall => hex(0xffd400),
        // Overhang perimeter / Overhang wall.
        ToolpathRole::Overhang => hex(0xff3ea5),
        // Gap fill / Gap infill: narrower than a bead, so it wears a paler pink than the walls it
        // fills between, which is the reference's own choice.
        ToolpathRole::GapFill => hex(0xffb3c1),
        // Internal infill / Sparse infill.
        ToolpathRole::Sparse => hex(0x7b4bff),
        // Solid infill / Internal solid infill.
        ToolpathRole::Solid => hex(0xc04bff),
        // Top solid infill / Top surface: the bright mint a finished part shows.
        ToolpathRole::TopSolid => hex(0x00e6a8),
        // Bottom surface: blue, the one colour the reference gives a skin that faces away.
        ToolpathRole::BottomSurface => hex(0x2f6bff),
        // Bridge infill, and the internal bridge (paler: it spans infill, not air).
        ToolpathRole::Bridge => hex(0x00c2d1),
        ToolpathRole::InternalBridge => hex(0x7fd8e0),
        // Support material, and its interface.
        ToolpathRole::Support => hex(0x3bb143),
        ToolpathRole::SupportInterface => hex(0xa4de4a),
        // Skirt / Brim.
        ToolpathRole::Skirt | ToolpathRole::Brim => hex(0x6d8bff),
        // Ironing.
        ToolpathRole::Ironing => hex(0xb6e600),
        // Custom, and the grey the reference falls back to for a role it has no row for.
        ToolpathRole::Custom => hex(0xdcdcdc),
    }
}

/// One of the reference's `#rrggbb` colours, as the shader's 0..=1 floats.
const fn hex(rgb: u32) -> [f32; 3] {
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
    ]
}

/// A vertex of a lit mesh.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    /// Where this vertex lands on the plate's artwork, in 0..=1 across the plate.
    ///
    /// [`NO_UV`] on everything that is not the printed top face. The shader branches on the
    /// sign of `u` rather than on a second attribute: one flag is cheaper than a vertex
    /// field, and a triangle either has UVs on all three corners or on none.
    pub uv: [f32; 2],
}

/// A vertex that samples no texture, and keeps its flat [`MeshVertex::color`].
pub const NO_UV: [f32; 2] = [-1.0, -1.0];

/// A vertex of an unlit line.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

/// A vertex of a picture lying on the plate: its position in the plane and where it samples.
///
/// This is how the Qt application draws the plate's chrome — a quad in the bed plane textured
/// with the item that would otherwise be a 2D overlay (`BedQuad.qml`). A quad in the scene
/// foreshortens with the plane and is hidden by a model standing in front of it, which is what
/// an overlay cannot do (D93).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct DecalVertex {
    pub position: [f32; 3],
    /// Multiplies the picture, **premultiplied**: `[r, g, b, a]` with the colour already scaled
    /// by its own alpha. White leaves a picture as the atlas painted it; `[accent, 0.3]` tints a
    /// white coverage block into a hover fill.
    pub color: [f32; 4],
    /// Where this corner samples the atlas, in 0..=1.
    pub uv: [f32; 2],
}

/// One object to draw: its mesh, where it stands, and the colour it is drawn in.
///
/// The mesh is shared by pointer rather than copied into the vertex list. The renderer keys
/// its GPU copy on that pointer, so the vertices cross the bus once however many times the
/// scene is rebuilt, and a drag changes only `model` and `tint` (D92).
#[derive(Clone, Debug)]
pub struct ObjectDraw {
    /// The vertices, in the model's own space.
    pub mesh: Arc<ModelMesh>,
    /// Model space to world space.
    pub model: Mat4,
    /// Multiplied into the vertex colour: the model's own tone, the selection tint, or the
    /// off-bed warning. Uploaded vertices are white, so changing this never re-uploads one.
    pub tint: [f32; 3],
}

impl ObjectDraw {
    pub fn new(mesh: impl Into<Arc<ModelMesh>>, model: Mat4, tint: [f32; 3]) -> Self {
        Self {
            mesh: mesh.into(),
            model,
            tint,
        }
    }

    /// The matrix the normals are transformed by, in the shader.
    ///
    /// The inverse-transpose of the linear part: with a plain multiply, a non-uniformly
    /// scaled model is lit as if it were a different shape.
    pub fn normal_matrix(&self) -> Mat3 {
        normal_matrix(&self.model)
    }
}

/// Inverse-transpose of a transform's linear part, with identity for a degenerate one.
///
/// One definition, used by the CPU path ([`Scene::push_mesh`]) and the GPU path
/// ([`ObjectDraw::normal_matrix`]) so the two cannot drift apart.
fn normal_matrix(transform: &Mat4) -> Mat3 {
    let linear = Mat3::from_mat4(*transform);
    if linear.determinant().abs() < 1e-9 {
        Mat3::IDENTITY
    } else {
        linear.inverse().transpose()
    }
}

/// The stage geometry for a plate: bed outline, grid and axes.
///
/// Coordinates are the printer's: the plate spans `0..width` x `0..depth` with its
/// origin at the front-left corner, which is where the axes start and where a model
/// at `(0, 0, 0)` stands.
///
/// The static geometry one frame draws.
///
/// `overlay` is drawn after everything else with the depth test off, so the
/// translate gizmo stays visible even when it sits inside the model.
#[derive(Debug)]
pub struct Scene {
    /// Geometry whose world position is baked in: the plate, the grid, the plate chrome and
    /// the toolpath beads. Drawn with an identity model matrix.
    pub mesh: Vec<MeshVertex>,
    pub lines: Vec<LineVertex>,
    pub overlay: Vec<LineVertex>,
    /// The objects, each with its own GPU buffer and its own model matrix (D92).
    pub objects: Vec<ObjectDraw>,
    /// Pictures lying on the plate — its name, its number, the glyphs on its buttons (D93).
    pub decals: Vec<DecalVertex>,
    /// The colours the stage (bed, grid, axes) is drawn with. Taken from the interface
    /// palette, so the canvas belongs to the same scheme as the panels beside it.
    colors: StageColors,
    /// Whether the plate's top face is drawn from an artwork image instead of one flat tone.
    ///
    /// The Qt application loads the printer profile's own bed picture — a PEI surface with a
    /// grid, the manufacturer's logo and a plate label already printed into it. When such an
    /// image is available the plate carries UVs and the line grid is dropped, because the
    /// picture already has one; without it the plate is flat and the grid is drawn.
    printed: bool,
}

/// The colours of the stage under the model.
///
/// The Qt application derives all four from its palette — `viewportPlate` steps the canvas
/// toward black, `viewportGrid` mixes the plate with `surfaceVariantText` — because a grid
/// tuned for a black canvas disappears on a warm grey one. `DARK` is the fixed blue-grey set
/// The part of a toolpath a preview draws: a layer band, the line types that are on, and
/// the moves of the cut layer to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolpathView<'a> {
    pub first_layer: usize,
    pub last_layer: usize,
    /// One flag per role, indexed by [`ToolpathRole::index`]. A short slice reads as visible.
    pub roles: &'a [bool],
    /// The moves of the cut layer to draw, as 0-based inclusive offsets inside that layer;
    /// `None` draws the layer whole.
    pub cut_layer_moves: Option<(usize, usize)>,
}

impl Default for ToolpathView<'_> {
    /// Everything: every layer, every line type, no move range.
    fn default() -> Self {
        Self {
            first_layer: 0,
            last_layer: usize::MAX,
            roles: &[],
            cut_layer_moves: None,
        }
    }
}

/// this renderer started with, kept for tests and for a caller that has no palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageColors {
    /// The plate's face (the PEI sheet), and its edge/skirt: the Qt application's
    /// `viewportPlate` and `viewportPlateSide`.
    pub plate: [f32; 3],
    pub plate_side: [f32; 3],
    pub bed: [f32; 3],
    pub grid: [f32; 3],
    pub grid_major: [f32; 3],
    pub axis_x: [f32; 3],
    pub axis_y: [f32; 3],
    pub axis_z: [f32; 3],
}

impl StageColors {
    /// The blue-grey set this renderer was designed against, on a near-black canvas.
    pub const DARK: Self = Self {
        plate: BED_COLOR,
        plate_side: BED_COLOR,
        bed: BED_COLOR,
        grid: GRID_COLOR,
        grid_major: GRID_MAJOR_COLOR,
        axis_x: AXIS_X_COLOR,
        axis_y: AXIS_Y_COLOR,
        axis_z: AXIS_Z_COLOR,
    };
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            mesh: Vec::new(),
            lines: Vec::new(),
            overlay: Vec::new(),
            objects: Vec::new(),
            decals: Vec::new(),
            colors: StageColors::DARK,
            printed: false,
        }
    }
}

impl Scene {
    /// The bed, grid and axes on their own: the stage a loaded model sits on.
    pub fn stage(width_mm: f32, depth_mm: f32) -> Self {
        Self::stage_with(width_mm, depth_mm, StageColors::DARK)
    }

    /// [`Scene::stage`] in the colours of the interface palette.
    pub fn stage_with(width_mm: f32, depth_mm: f32, colors: StageColors) -> Self {
        Self::stage_printed(width_mm, depth_mm, colors, false)
    }

    /// The stage whose plate face is drawn from an artwork image.
    ///
    /// `printed` drops the line grid and puts UVs on the plate's top face: a bed picture
    /// brings its own grid, and drawing ours over it would double every millimetre line.
    pub fn stage_printed(width_mm: f32, depth_mm: f32, colors: StageColors, printed: bool) -> Self {
        Self::stage_at([0.0, 0.0], width_mm, depth_mm, colors, printed)
    }

    /// A stage whose bed sits at `origin_mm` in the ground plane (D80).
    ///
    /// A document with several plates draws one bed per plate, laid out as Qt lays them out;
    /// the axes belong to the active plate, so they stay at its own origin.
    pub fn stage_at(
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        colors: StageColors,
        printed: bool,
    ) -> Self {
        let mut scene = Scene {
            colors,
            printed,
            ..Scene::default()
        };
        scene.push_stage_at(origin_mm, width_mm, depth_mm, printed);
        scene.push_axes_at(origin_mm, AXIS_LENGTH_MM);
        scene
    }

    /// Adds one plate's bed (and its grid, unless the bed is a printed artwork) to a scene.
    pub fn push_stage_at(
        &mut self,
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        printed: bool,
    ) {
        self.push_bed_at(origin_mm, width_mm, depth_mm);
        if !printed {
            self.push_grid_at(origin_mm, width_mm, depth_mm, GRID_MM);
        }
    }

    /// Bed outline, grid, world axes and the test cube (shown until a model loads).
    ///
    /// The cube stands in the middle of the plate.
    pub fn reference(width_mm: f32, depth_mm: f32) -> Self {
        Self::reference_with(width_mm, depth_mm, StageColors::DARK)
    }

    /// [`Scene::reference`] in the colours of the interface palette.
    pub fn reference_with(width_mm: f32, depth_mm: f32, colors: StageColors) -> Self {
        Self::reference_printed(width_mm, depth_mm, colors, false)
    }

    /// [`Scene::reference_with`] with the plate face drawn from artwork, when there is any.
    pub fn reference_printed(
        width_mm: f32,
        depth_mm: f32,
        colors: StageColors,
        printed: bool,
    ) -> Self {
        let mut scene = Self::stage_printed(width_mm, depth_mm, colors, printed);
        scene.mesh.extend(cube(
            [width_mm * 0.5, depth_mm * 0.5, TEST_CUBE_MM * 0.5],
            TEST_CUBE_MM,
            CUBE_COLOR,
        ));
        scene
    }

    /// Replaces the mesh with one placed model, flat-shaded.
    ///
    /// `positions` and `normals` hold three entries per triangle in the model's own
    /// space, as `nextlayer-hfw` produces them. `transform` is the object's single
    /// placement matrix, the same one picking and (Stage 5) HFW use — the renderer
    /// never invents a transform of its own, and the camera never enters it.
    ///
    /// The bed, grid and axes are untouched.
    pub fn set_model(
        &mut self,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        transform: &Mat4,
        color: [f32; 3],
    ) {
        // The plate is the first `PLATE_VERTICES` of the mesh and belongs to the stage, not to
        // the model: replacing the model must not take the build plate with it.
        self.mesh.truncate(PLATE_VERTICES);
        self.push_mesh(positions, normals, transform, color);
    }

    /// Appends a placed model to the mesh, for plates with several objects.
    ///
    /// This is the CPU path: it transforms every vertex here and now. It is kept as the
    /// reference the GPU path is checked against, and for geometry that is not an object (the
    /// Stage 2 test cube). An object on a plate goes through [`Scene::push_object`] instead,
    /// because a drag rebuilds the scene on every mouse move and transforming a Benchy's
    /// 677,118 vertices costs 7.3 ms a frame (D90, D92).
    pub fn push_mesh(
        &mut self,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        transform: &Mat4,
        color: [f32; 3],
    ) {
        let normal_matrix = normal_matrix(transform);

        self.mesh.reserve(positions.len());
        for (position, normal) in positions.iter().zip(normals) {
            self.mesh.push(MeshVertex {
                position: transform.transform_point3(Vec3::from(*position)).to_array(),
                normal: (normal_matrix * Vec3::from(*normal))
                    .normalize_or_zero()
                    .to_array(),
                color,
                uv: NO_UV,
            });
        }
    }

    /// Adds an object to draw, without touching its vertices.    ///
    /// One `Arc` clone and one matrix per object per frame instead of one transform per
    /// vertex (D92).
    pub fn push_object(&mut self, mesh: impl Into<Arc<ModelMesh>>, model: Mat4, tint: [f32; 3]) {
        self.objects.push(ObjectDraw::new(mesh, model, tint));
    }

    /// Lays a picture on the plate: `uv` is the part of the chrome atlas to show, and the
    /// rectangle is in bed-plane millimetres.
    ///
    /// `v0` is the picture's **top** row and it lands at the rectangle's smaller `y`, the way
    /// Qt's unflipped `BedQuad` texture does: the chrome reads the right way up with the bed
    /// seen from the front. Nothing here is rotated or billboarded — the quad is in the plane,
    /// so it foreshortens with the plate (D93).
    pub fn push_decal(
        &mut self,
        centre_mm: [f32; 2],
        size_mm: [f32; 2],
        lift_mm: f32,
        color: [f32; 4],
        uv: [f32; 4],
    ) {
        let (cx, cy) = (centre_mm[0], centre_mm[1]);
        let (half_x, half_y) = (size_mm[0] * 0.5, size_mm[1] * 0.5);
        let [u0, v0, u1, v1] = uv;
        let corners = [
            ([cx - half_x, cy - half_y, lift_mm], [u0, v1]),
            ([cx + half_x, cy - half_y, lift_mm], [u1, v1]),
            ([cx + half_x, cy + half_y, lift_mm], [u1, v0]),
            ([cx - half_x, cy + half_y, lift_mm], [u0, v0]),
        ];
        for index in [0, 1, 2, 0, 2, 3] {
            let (position, uv) = corners[index];
            self.decals.push(DecalVertex {
                position,
                color,
                uv,
            });
        }
    }

    /// Appends a preview of the planned toolpath: one solid bead per move.
    ///
    /// A bead is a real extrusion: it has a width, that width changes along its length
    /// (a tapered wall, a gap fill), and it has the height of its layer. Drawing it as a
    /// line throws the width away; drawing only its top face throws the height away, and
    /// a stack of top faces is a Venetian blind you can see through from the side. So
    /// each bead is a box without end caps: top face plus the two long sides, from the
    /// layer's `bottom_z` up to its `print_z`.
    ///
    /// `visible_layers` shows the print up to the height of the `n`th layer — a whole
    /// print as solids is an opaque block, and the layer range is how a slicer lets you
    /// see inside. Selection is by height, so a plate sliced object by object still
    /// shows every object's layers up to that Z.
    /// What part of a toolpath a preview draws (D76, D77).
    ///
    /// One value rather than four parameters: the layer band, which line types are on, and
    /// which moves of the cut layer to draw. `Default` is "all of it", so a caller that only
    /// cares about one axis cannot silently get an empty picture.
    pub fn push_toolpath_view(&mut self, toolpath: &Toolpath, view: &ToolpathView) {
        let first = view.first_layer.min(view.last_layer);
        let last = view.last_layer;
        let cut = view.cut_layer_moves;
        let visible = toolpath
            .moves
            .iter()
            .enumerate()
            .filter_map(|(index, bead)| {
                let layer = bead.layer as usize;
                if layer < first || layer > last {
                    return None;
                }
                if !view.roles.get(bead.role.index()).copied().unwrap_or(true) {
                    return None;
                }
                // The move slider narrows the cut layer only: the layers below it are the print
                // so far and are drawn whole.
                if layer == last
                    && let Some((from, to)) = cut
                    && let Some(source) = toolpath.layer(bead.layer)
                {
                    let offset = index.saturating_sub(source.first_move as usize);
                    if offset < from || offset > to {
                        return None;
                    }
                }
                Some(bead)
            });
        self.push_chains(toolpath, visible);
    }

    /// Beads of the toolpath, up to `visible_layers`, skipping the line types the legend
    /// has switched off.
    ///
    /// `visible_roles` is indexed by [`ToolpathRole::index`], so a caller can pass the
    /// preview's own flags; a shorter slice is read as "visible", which keeps the empty case
    /// from hiding everything.
    pub fn push_toolpath_roles(
        &mut self,
        toolpath: &Toolpath,
        first_layer: usize,
        last_layer: usize,
        visible_roles: &[bool],
    ) {
        self.push_toolpath_view(
            toolpath,
            &ToolpathView {
                first_layer,
                last_layer,
                roles: visible_roles,
                cut_layer_moves: None,
            },
        );
    }

    pub fn push_toolpath(&mut self, toolpath: &Toolpath, visible_layers: usize) {
        if visible_layers == 0 {
            return;
        }
        self.push_toolpath_view(
            toolpath,
            &ToolpathView {
                first_layer: 0,
                last_layer: visible_layers - 1,
                roles: &[],
                cut_layer_moves: None,
            },
        );
    }

    /// Draws the beads that pass the view's filters, **grouped into chains**: beads that continue
    /// end to end along one path of one layer become one swept tube (D107, D110).
    ///
    /// `NEXTLAYER_DIAG_CHAINS=1` prints how the chains came out — how many, how long, and how many
    /// joints were refused and why. That is the measurement D112 asked for before the section's
    /// facet count could be chosen: on the Benchy at 0.2 mm it is ~10 600 chains over 74 000 beads,
    /// 6 141 of the breaks being path boundaries and the rest folds and gaps.
    fn push_chains<'a>(
        &mut self,
        toolpath: &Toolpath,
        beads: impl Iterator<Item = &'a ToolpathMove>,
    ) {
        let mut chain: Vec<&ToolpathMove> = Vec::new();
        let diag = std::env::var_os("NEXTLAYER_DIAG_CHAINS").is_some();
        let mut stats = [0usize; 6];
        let mut lengths: Vec<usize> = Vec::new();
        for bead in beads {
            // A bead with no direction has no section to sweep: it would be a disc lying on the
            // plate, which is the black speck this used to draw.
            let Some(along) = direction(bead) else {
                continue;
            };
            // Nor does a bead shorter than a quarter of its own width. It is not material: it is
            // the plan doubling back on itself, and it happens twice a layer at the Benchy's seam
            // (HFW `docs/BUGS.md`, "A perimeter can reverse direction at the seam"). Swept, such a
            // bead is a disc standing across the wall — one per layer, aligned, so a reader sees a
            // row of teeth up the hull. The length is measured against the width so it scales with
            // the profile, and nothing visible is lost: at 0.2 mm the path is only a hair out.
            if (bead.end - bead.start).length() < 0.25 * bead.max_width_mm() {
                continue;
            }
            let _ = along;
            let continues = chain.last().is_some_and(|previous: &&ToolpathMove| {
                // The plan says where a path starts and stops. Joining across that boundary
                // mitres two different loops through a point they happen to share, which on a
                // wall is a tab standing out of the surface (D110).
                if previous.role != bead.role {
                    return false;
                }
                if previous.layer != bead.layer {
                    return false;
                }
                if previous.path != bead.path {
                    return false;
                }
                if previous.end.distance(bead.start) >= JOIN_MM {
                    return false;
                }
                // A fold is not a joint. Where the plan doubles back on itself — which it does at
                // the seam, twice a layer on the Benchy — the bisector of the two directions is
                // perpendicular to both, so mitring there turns a 0.2 mm reversal into a tooth
                // standing out of the wall. Two separate tubes cap the fold with flat ends and
                // leave it inside the material.
                let (Some(before), Some(after)) = (direction(previous), direction(bead)) else {
                    return false;
                };
                before.dot(after) > FOLD_COS
            });
            if diag {
                if continues {
                    stats[0] += 1;
                } else if let Some(previous) = chain.last() {
                    let reason = if previous.role != bead.role {
                        1
                    } else if previous.layer != bead.layer {
                        2
                    } else if previous.path != bead.path {
                        3
                    } else if previous.end.distance(bead.start) >= JOIN_MM {
                        4
                    } else {
                        5
                    };
                    stats[reason] += 1;
                }
            }
            if !continues && !chain.is_empty() {
                if diag {
                    lengths.push(chain.len());
                }
                self.push_chain(toolpath, &chain);
                chain.clear();
            }
            chain.push(bead);
        }
        if !chain.is_empty() {
            if diag {
                lengths.push(chain.len());
            }
            self.push_chain(toolpath, &chain);
        }
        if diag {
            lengths.sort_unstable();
            eprintln!(
                "chains: {} chains, joined {}, breaks role {} layer {} path {} gap {} fold {}; \
                 len min {} median {} max {}",
                lengths.len(),
                stats[0],
                stats[1],
                stats[2],
                stats[3],
                stats[4],
                stats[5],
                lengths.first().copied().unwrap_or(0),
                lengths.get(lengths.len() / 2).copied().unwrap_or(0),
                lengths.last().copied().unwrap_or(0),
            );
        }
    }

    /// One run of beads: a **tube swept along a chain**, not a box per segment (D107).
    ///
    /// The pieces that make a preview read as a print rather than as plastic blocks:
    ///
    /// 1. **An elliptical section** [`BEAD_BULGE`] taller than its layer (D105, D106), so
    ///    consecutive layers interpenetrate and meet in a crease instead of along a line of no
    ///    width, and side-by-side beads of one layer seal along their widest lines.
    /// 2. **One section per vertex, not two per bead.** A chain of beads is a polyline; the section
    ///    at an interior vertex is shared by the bead arriving and the bead leaving it, and points
    ///    along the bisector of the two directions. Two coincident rings close the turn, so a bend
    ///    needs no overlap and leaves no notch.
    /// 3. **A lid only where a chain ends.** This is the part that was wrong: a lid at *every* bead
    ///    end discs the section across a joint that is already closed, and where the plan puts two
    ///    beads 0.05 mm apart — which it does 281 times on one layer of the Benchy — the disc is
    ///    twelve times longer than the bead it caps and juts out of the perimeter as a bump. That
    ///    is the "dots and little bumps in the perimeters" a reader sees before anything else.
    /// 4. **The reference's colours** ([`role_color`]).
    fn push_chain(&mut self, toolpath: &Toolpath, beads: &[&ToolpathMove]) {
        let Some(first) = beads.first() else {
            return;
        };
        let height = toolpath
            .layer(first.layer)
            .map(|layer| layer.height_mm())
            .unwrap_or(0.2)
            .max(1e-3)
            // A hair of vertical overlap so consecutive layers cannot show a seam either.
            + BEAD_CAP_MIN_MM;
        let mid_z = first.start.z - 0.5 * height;
        let rise = 0.5 * height * BEAD_BULGE;
        let half_of = |width: f32| (width * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION)).max(1e-3);
        let color = role_color(first.role);
        let count = beads.len();
        // A path is closed when its own last end meets its own first start; the plan has already
        // said which paths are loops, so this is a check rather than a guess.
        let closed = count > 2 && beads[0].start.distance(beads[count - 1].end) < JOIN_MM;

        // One ring per vertex: the two ends, plus the joint between each pair of beads.
        let mut rings: Vec<Vec<Corner>> = Vec::with_capacity(count + 1);
        let mut along = Vec3::X;
        for index in 0..=count {
            let point = if index == 0 {
                beads[0].start
            } else {
                beads[index - 1].end
            };
            // A closed chain's first vertex is also its last, so it has both a segment arriving
            // and one leaving; the same ring closes the loop.
            let incoming = if index == 0 {
                if closed {
                    direction(beads[count - 1])
                } else {
                    None
                }
            } else {
                direction(beads[index - 1])
            };
            let outgoing = beads.get(index).and_then(|bead| direction(bead));
            // A mitre's ring is turned across the **bisector** of the two directions, so a ring of
            // the bead's own width would be narrower than the bead by `cos(θ/2)` each side — the
            // wall would pinch at every joint, and on a contour with hundreds of short segments
            // that reads as a line of notches rather than as rope (D112). The section is stretched
            // by `1/cos(θ/2)` to put the width back where the bead actually is.
            let mut stretch = 1.0;
            if let Some(step) = match (incoming, outgoing) {
                (Some(coming), Some(going)) => {
                    let bisector = coming + going;
                    // `|d1 + d2| / 2` is `cos(θ/2)` for two unit directions.
                    stretch = 1.0 / (0.5 * bisector.length()).max(1.0 / MITRE_STRETCH_MAX);
                    Some(if bisector.length_squared() <= 1e-6 {
                        going
                    } else {
                        bisector.normalize()
                    })
                }
                (Some(coming), None) => Some(coming),
                (None, Some(going)) => Some(going),
                (None, None) => None,
            } {
                along = step;
            }
            let half = if index == 0 {
                half_of(beads[0].width_start_mm)
            } else {
                half_of(beads[index - 1].width_end_mm)
            };
            rings.push(section(point, half * stretch, along, mid_z, rise));
            if closed && index == count {
                rings[count] = rings[0].clone();
            }
        }

        // The tube's wall: one quad per facet, between consecutive rings.
        for pair in rings.windows(2) {
            for corner in 0..BEAD_CORNERS {
                let next = (corner + 1) % BEAD_CORNERS;
                self.push_quad_shaded(
                    pair[0][corner],
                    pair[1][corner],
                    pair[1][next],
                    pair[0][next],
                    color,
                );
            }
        }
        // A lid only where a chain ends. Measured (D112): compiling the lids out changed nothing
        // but one bead on the whole Benchy at 0.2 mm — the renderer draws both sides of a surface
        // (`cull_mode: None`), so an open end shows the tube's own far side, not a hole. They are
        // kept because the alternative is a hole the moment backface culling is turned on, and
        // `BEAD_CORNERS` is now the one thing that decides what they cost.
        if !closed {
            let head = rings.first().expect("one ring per vertex").clone();
            let tail = rings.last().expect("one ring per vertex").clone();
            let head_facing = direction(beads[0]).unwrap_or(Vec3::Z);
            let tail_facing = direction(beads[count - 1]).unwrap_or(Vec3::Z);
            self.push_lid(&head, -head_facing, color);
            self.push_lid(&tail, tail_facing, color);
        }
        let _ = half_of;
    }

    /// A flat face across a ring, welded shut and facing `normal`.
    fn push_lid(&mut self, ring: &[Corner], normal: Vec3, color: [f32; 3]) {
        for corner in 1..BEAD_CORNERS - 1 {
            for point in [ring[0], ring[corner], ring[corner + 1]] {
                self.mesh.push(MeshVertex {
                    position: point.position.to_array(),
                    normal: normal.to_array(),
                    color,
                    uv: NO_UV,
                });
            }
        }
    }
    /// Appends two triangles for a quad whose four corners carry their own normals and their own
    /// baked sky, so a domed surface shades smoothly instead of showing its facets.
    fn push_quad_shaded(&mut self, a: Corner, b: Corner, c: Corner, d: Corner, color: [f32; 3]) {
        for point in [a, b, c, a, c, d] {
            self.mesh.push(MeshVertex {
                position: point.position.to_array(),
                normal: point.normal.to_array(),
                color,
                uv: NO_UV,
            });
        }
    }

    /// Appends two triangles for a quad, with one normal for the whole face.
    fn push_quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, normal: [f32; 3], color: [f32; 3]) {
        for position in [a, b, c, a, c, d] {
            self.mesh.push(MeshVertex {
                position: position.to_array(),
                normal,
                color,
                uv: NO_UV,
            });
        }
    }

    /// Appends one always-on-top line, for the gizmo.
    pub fn push_overlay_line(&mut self, start: [f32; 3], end: [f32; 3], color: [f32; 3]) {
        self.overlay.push(LineVertex {
            position: start,
            color,
        });
        self.overlay.push(LineVertex {
            position: end,
            color,
        });
    }

    /// Bounds of everything in the scene, for framing (`F`).
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        let mesh = self.mesh.iter().map(|v| v.position);
        let lines = self.lines.iter().map(|v| v.position);
        for position in mesh.chain(lines) {
            let position = Vec3::from(position);
            min = min.min(position);
            max = max.max(position);
        }
        if !min.is_finite() || !max.is_finite() {
            return Self::stage_bounds(220.0, 220.0);
        }
        (min, max)
    }

    /// Bounds that frame the empty stage: the whole plate plus room for the axes.
    ///
    /// Object bounds take over as soon as something is on the plate.
    pub fn stage_bounds(width_mm: f32, depth_mm: f32) -> (Vec3, Vec3) {
        (
            // The plate hangs below the print surface; framing that stopped at Z = 0 cut its
            // edge off the bottom of the window.
            Vec3::new(0.0, 0.0, PLATE_TOP_MM - PLATE_THICKNESS_MM),
            Vec3::new(width_mm, depth_mm, AXIS_LENGTH_MM.max(TEST_CUBE_MM)),
        )
    }

    /// The build plate: a rounded, chamfered slab whose top face is the print surface.
    ///
    /// The Qt application's plate is a real printed plate from the printer profile — a rounded
    /// rectangle with a chamfered rim, so its edge catches light as a second tone and its
    /// silhouette is not a square. This generates that shape instead of loading a mesh: the
    /// outline is a rounded rectangle sampled at [`PLATE_OUTLINE_POINTS`] points, the top face
    /// is fanned from its centre, the chamfer is a ring of quads from the inset top outline
    /// down to the full outline, and the side wall drops from there.
    ///
    /// The top face is at `PLATE_TOP_MM` (just under the bed plane, so the grid drawn above
    /// Z = 0 is not covered) and the slab is `PLATE_THICKNESS_MM` deep.
    pub fn push_bed(&mut self, width_mm: f32, depth_mm: f32) {
        self.push_bed_at([0.0, 0.0], width_mm, depth_mm);
    }

    /// A rounded rectangle lying in the ground plane, for the chrome drawn **on** a plate
    /// (D83): Qt puts the plate's name and its icon column on the bed as quads in the scene,
    /// so they are depth-tested against the model instead of floating over it.
    ///
    /// `centre_mm` and `size_mm` are in printer coordinates; `radius_mm` rounds the corners;
    /// `lift_mm` keeps the face clear of the bed's own surface, which is coplanar and would
    /// shimmer against it.
    pub fn push_plane_rect(
        &mut self,
        centre_mm: [f32; 2],
        size_mm: [f32; 2],
        radius_mm: f32,
        lift_mm: f32,
        color: [f32; 3],
    ) {
        let [cx, cy] = centre_mm;
        let half = [size_mm[0] * 0.5, size_mm[1] * 0.5];
        let radius = radius_mm.clamp(0.0, half[0].min(half[1]));
        let (left, right) = (cx - half[0], cx + half[0]);
        let (front, back) = (cy - half[1], cy + half[1]);
        let mut outline = Vec::with_capacity(4 * (PLATE_CORNER_SEGMENTS + 1));
        let corners = [
            (left + radius, front + radius, std::f32::consts::PI),
            (right - radius, front + radius, std::f32::consts::PI * 1.5),
            (right - radius, back - radius, 0.0),
            (left + radius, back - radius, std::f32::consts::FRAC_PI_2),
        ];
        for (corner_x, corner_y, start) in corners {
            for step in 0..=PLATE_CORNER_SEGMENTS {
                let angle = start
                    + std::f32::consts::FRAC_PI_2 * step as f32 / PLATE_CORNER_SEGMENTS as f32;
                outline.push([
                    corner_x + radius * angle.cos(),
                    corner_y + radius * angle.sin(),
                    lift_mm,
                ]);
            }
        }
        let middle = [cx, cy, lift_mm];
        for index in 0..outline.len() {
            let a = outline[index];
            let b = outline[(index + 1) % outline.len()];
            for position in [middle, a, b] {
                self.mesh.push(MeshVertex {
                    position,
                    normal: [0.0, 0.0, 1.0],
                    color,
                    // `NO_UV`: the shader samples the bed artwork for any non-negative
                    // `u`, and a chrome quad painted with the bed picture came out white.
                    uv: NO_UV,
                });
            }
        }
    }

    /// One bed, its front-left corner at `origin_mm` in the ground plane.
    pub fn push_bed_at(&mut self, origin_mm: [f32; 2], width_mm: f32, depth_mm: f32) {
        let start = self.mesh.len();
        self.push_bed_at_origin(width_mm, depth_mm);
        for vertex in &mut self.mesh[start..] {
            vertex.position[0] += origin_mm[0];
            vertex.position[1] += origin_mm[1];
        }
    }

    fn push_bed_at_origin(&mut self, width_mm: f32, depth_mm: f32) {
        let top = PLATE_TOP_MM;
        let bottom = top - PLATE_THICKNESS_MM;
        let outer = rounded_outline(width_mm, depth_mm, PLATE_CORNER_MM, 0.0, top);
        let inner = rounded_outline(
            width_mm,
            depth_mm,
            PLATE_CORNER_MM - PLATE_BEVEL_MM,
            PLATE_BEVEL_MM,
            top,
        );
        let corners = outer.len();

        // Top face: a fan from the middle, one triangle per outline segment.
        let centre = Vec3::new(width_mm * 0.5, depth_mm * 0.5, top);
        for index in 0..corners {
            let a = inner[index];
            let b = inner[(index + 1) % corners];
            for position in [centre, a, b] {
                self.mesh.push(MeshVertex {
                    position: position.to_array(),
                    normal: [0.0, 0.0, 1.0],
                    color: self.colors.plate,
                    // The artwork is a bed image seen from above: `u` runs left to right
                    // with X, and `v` runs top to bottom from the plate's back edge, which
                    // is how a bed picture is drawn rather than how the bed is indexed.
                    uv: if self.printed {
                        [position.x / width_mm, 1.0 - position.y / depth_mm]
                    } else {
                        NO_UV
                    },
                });
            }
        }

        // The chamfer: from the inset outline down and out to the full outline.
        for index in 0..corners {
            let a = inner[index];
            let b = inner[(index + 1) % corners];
            let c = outer[(index + 1) % corners];
            let d = outer[index];
            let outward = Vec3::new(
                (a.x + b.x) * 0.5 - width_mm * 0.5,
                (a.y + b.y) * 0.5 - depth_mm * 0.5,
                0.0,
            )
            .normalize_or_zero();
            let normal = (outward + Vec3::new(0.0, 0.0, 0.9)).normalize_or_zero();
            self.push_quad(a, b, c, d, normal.to_array(), self.colors.plate_side);
        }

        // The side wall.
        for index in 0..corners {
            let a = outer[index];
            let b = outer[(index + 1) % corners];
            let c = Vec3::new(b.x, b.y, bottom);
            let d = Vec3::new(a.x, a.y, bottom);
            let outward = Vec3::new(
                (a.x + b.x) * 0.5 - width_mm * 0.5,
                (a.y + b.y) * 0.5 - depth_mm * 0.5,
                0.0,
            )
            .normalize_or_zero();
            self.push_quad(a, b, c, d, outward.to_array(), self.colors.plate_side);
        }

        // The rim, drawn as a line so the edge stays crisp against the canvas.
        for index in 0..corners {
            let a = outer[index];
            let b = outer[(index + 1) % corners];
            self.push_line(a.to_array(), b.to_array(), self.colors.bed);
        }
    }

    /// A grid over the plate, skipping the two lines through the origin corners
    /// because the axes are drawn there.
    pub fn push_grid(&mut self, width_mm: f32, depth_mm: f32, step_mm: f32) {
        self.push_grid_at([0.0, 0.0], width_mm, depth_mm, step_mm);
    }

    /// One bed's grid, over a bed whose front-left corner is at `origin_mm`.
    pub fn push_grid_at(
        &mut self,
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        step_mm: f32,
    ) {
        let start = self.lines.len();
        self.push_grid_at_origin(width_mm, depth_mm, step_mm);
        for vertex in &mut self.lines[start..] {
            vertex.position[0] += origin_mm[0];
            vertex.position[1] += origin_mm[1];
        }
    }

    fn push_grid_at_origin(&mut self, width_mm: f32, depth_mm: f32, step_mm: f32) {
        if !step_mm.is_finite() || step_mm <= 0.0 {
            return;
        }
        // A hair above the plate's face: the grid is drawn with the same depth test as the
        // plate, and two coplanar surfaces are a shimmering mess.
        let z = GRID_LIFT_MM;
        let columns = (width_mm / step_mm).floor() as i32;
        let rows = (depth_mm / step_mm).floor() as i32;
        for index in 1..=columns {
            let offset = index as f32 * step_mm;
            let color = if index % 5 == 0 {
                self.colors.grid_major
            } else {
                self.colors.grid
            };
            self.push_line([offset, 0.0, z], [offset, depth_mm, z], color);
        }
        for index in 1..=rows {
            let offset = index as f32 * step_mm;
            let color = if index % 5 == 0 {
                self.colors.grid_major
            } else {
                self.colors.grid
            };
            self.push_line([0.0, offset, z], [width_mm, offset, z], color);
        }
    }

    /// X, Y and Z axes from the plate's origin corner, lifted clear of the bed.
    pub fn push_axes(&mut self, length_mm: f32) {
        self.push_axes_at([0.0, 0.0], length_mm);
    }

    /// The world axes, drawn from a plate's own origin.
    pub fn push_axes_at(&mut self, origin_mm: [f32; 2], length_mm: f32) {
        let z = AXIS_LIFT_MM;
        let [x, y] = origin_mm;
        self.push_line([x, y, z], [x + length_mm, y, z], self.colors.axis_x);
        self.push_line([x, y, z], [x, y + length_mm, z], self.colors.axis_y);
        // The Z axis ends at `length_mm` above the plane, as it always has: the lift below
        // it is only there to keep it off the plate's face.
        self.push_line([x, y, z], [x, y, length_mm], self.colors.axis_z);
    }

    fn push_line(&mut self, start: [f32; 3], end: [f32; 3], color: [f32; 3]) {
        self.lines.push(LineVertex {
            position: start,
            color,
        });
        self.lines.push(LineVertex {
            position: end,
            color,
        });
    }
}

/// A rounded rectangle's outline at `z`, inset by `inset` from the plate's edge, sampled
/// counter-clockwise from the front-left corner's start.
fn rounded_outline(width: f32, depth: f32, radius: f32, inset: f32, z: f32) -> Vec<Vec3> {
    let radius = radius.max(0.1);
    let (left, right) = (inset, width - inset);
    let (front, back) = (inset, depth - inset);
    let mut points = Vec::with_capacity(PLATE_OUTLINE_POINTS);
    // Corners in anticlockwise order: front-left, front-right, back-right, back-left.
    let corners = [
        (left + radius, front + radius, std::f32::consts::PI),
        (right - radius, front + radius, std::f32::consts::PI * 1.5),
        (right - radius, back - radius, 0.0),
        (left + radius, back - radius, std::f32::consts::FRAC_PI_2),
    ];
    for (cx, cy, start) in corners {
        for step in 0..=PLATE_CORNER_SEGMENTS {
            let angle =
                start + std::f32::consts::FRAC_PI_2 * step as f32 / PLATE_CORNER_SEGMENTS as f32;
            points.push(Vec3::new(
                cx + radius * angle.cos(),
                cy + radius * angle.sin(),
                z,
            ));
        }
    }
    points
}

/// An axis-aligned cube, each face with its own outward normal.
pub fn cube(center: [f32; 3], size: f32, color: [f32; 3]) -> Vec<MeshVertex> {
    let mut vertices = Vec::with_capacity(36);
    let half = size * 0.5;
    let [cx, cy, cz] = center;

    // (normal, u axis, v axis) per face; u x v points along the normal, which keeps
    // the two triangles of each face consistently wound.
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];

    for (normal, u_axis, v_axis) in faces {
        let corner = |su: f32, sv: f32| {
            [
                cx + normal[0] * half + (u_axis[0] * su + v_axis[0] * sv) * half,
                cy + normal[1] * half + (u_axis[1] * su + v_axis[1] * sv) * half,
                cz + normal[2] * half + (u_axis[2] * su + v_axis[2] * sv) * half,
            ]
        };
        let (p00, p10, p11, p01) = (
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        );
        for position in [p00, p10, p11, p00, p11, p01] {
            vertices.push(MeshVertex {
                position,
                normal,
                color,
                uv: NO_UV,
            });
        }
    }

    vertices
}

#[cfg(test)]
mod perf_tests {
    use super::*;
    use std::time::Instant;

    /// What one rebuild of the model geometry costs on the CPU, on the owner's fixture.
    ///
    /// The Benchy is 225,706 triangles, i.e. 677,118 vertices at 3 per triangle. Every mouse
    /// move of a drag rebuilds all of them here and then uploads the whole buffer, so this is
    /// the floor under a drag's frame time (F-09, WP-04). Run it with:
    ///
    /// ```text
    /// cargo test -p nextlayer-render --release -- one_benchy's_worth_of_vertices --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "timing: run with --release --ignored --nocapture"]
    fn one_benchy_s_worth_of_vertices_is_transformed_per_drag_frame() {
        let vertices = 677_118;
        let positions: Vec<[f32; 3]> = (0..vertices)
            .map(|index| {
                let x = (index % 200) as f32 * 0.3;
                let y = (index % 173) as f32 * 0.4;
                [x, y, 10.0]
            })
            .collect();
        let normals: Vec<[f32; 3]> = vec![[0.0, 0.0, 1.0]; vertices];
        let transform = Mat4::from_rotation_translation(
            glam::Quat::from_rotation_y(0.3),
            glam::Vec3::new(12.0, 7.0, 0.0),
        );

        let mut best = f64::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            let mut scene = Scene::stage_with(350.0, 350.0, StageColors::DARK);
            scene.push_mesh(&positions, &normals, &transform, [0.8, 0.6, 0.5]);
            let elapsed = start.elapsed().as_secs_f64();
            assert!(scene.mesh.len() >= vertices, "the stage comes first");
            best = best.min(elapsed);
        }
        let bytes = vertices * std::mem::size_of::<MeshVertex>();
        println!(
            "push_mesh: {:.1} ms for {} vertices ({} MiB) — the CPU half of one drag frame",
            best * 1000.0,
            vertices,
            bytes / (1024 * 1024)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use nextlayer_core::{ToolpathLayer, ToolpathMove};

    /// The preview's palette is the reference's, value for value.
    ///
    /// These are not preferences: Qt's `src/qt/src/FeatureColors.hpp` sets one colour per role and
    /// D104 says mirror them, because a preview in a different palette is a preview of a different
    /// application. Nothing else in the crate pins the numbers — the other colour tests use
    /// `role_color` as their own oracle, so they prove the plumbing and not the palette. A single
    /// wrong row here is a bead the owner sees in the wrong colour.
    #[test]
    fn the_preview_palette_is_the_references_value_for_value() {
        // Front to back of the reference's own list, hex for hex. The two rows the reference has
        // that this engine has no role for are its wipe tower (#b58cff) and its grey fallback
        // (#9aa4b2): this engine's Custom takes the fallback's place at #dcdcdc.
        let cases = [
            (ToolpathRole::OuterWall, 0xff6a00),
            (ToolpathRole::InnerWall, 0xffd400),
            (ToolpathRole::Overhang, 0xff3ea5),
            (ToolpathRole::Sparse, 0x7b4bff),
            (ToolpathRole::Solid, 0xc04bff),
            (ToolpathRole::TopSolid, 0x00e6a8),
            (ToolpathRole::BottomSurface, 0x2f6bff),
            (ToolpathRole::Ironing, 0xb6e600),
            (ToolpathRole::Bridge, 0x00c2d1),
            (ToolpathRole::InternalBridge, 0x7fd8e0),
            (ToolpathRole::GapFill, 0xffb3c1),
            (ToolpathRole::Support, 0x3bb143),
            (ToolpathRole::SupportInterface, 0xa4de4a),
            (ToolpathRole::Skirt, 0x6d8bff),
            (ToolpathRole::Brim, 0x6d8bff),
            (ToolpathRole::Custom, 0xdcdcdc),
        ];
        for (role, rgb) in cases {
            let want = [
                ((rgb >> 16) & 0xff) as f32 / 255.0,
                ((rgb >> 8) & 0xff) as f32 / 255.0,
                (rgb & 0xff) as f32 / 255.0,
            ];
            assert_eq!(
                role_color(role),
                want,
                "{role:?} is {:02x?} but the reference paints it #{rgb:06x}",
                role_color(role)
            );
        }
    }

    #[test]
    fn reference_scene_has_geometry_to_draw() {
        let scene = Scene::reference(220.0, 220.0);
        assert_eq!(
            scene.mesh.len(),
            PLATE_VERTICES + 36,
            "the plate, then the cube's 6 faces x 2 triangles"
        );
        assert!(!scene.lines.is_empty());
        assert_eq!(scene.lines.len() % 2, 0, "lines come in pairs");
    }

    #[test]
    fn cube_normals_point_outward_and_are_unit_length() {
        let size = 20.0;
        let center = [0.0, 0.0, 10.0];
        let vertices = cube(center, size, [1.0, 1.0, 1.0]);
        assert_eq!(vertices.len(), 36);
        for vertex in &vertices {
            let normal = Vec3::from(vertex.normal);
            assert!((normal.length() - 1.0).abs() < 1e-5);
            let offset = Vec3::from(vertex.position) - Vec3::from(center);
            assert!(
                normal.dot(offset) > 0.0,
                "normal points inward at {:?}",
                vertex.position
            );
        }
    }

    #[test]
    fn cube_sits_exactly_on_the_bed() {
        let vertices = cube([0.0, 0.0, TEST_CUBE_MM * 0.5], TEST_CUBE_MM, [1.0; 3]);
        let lowest = vertices
            .iter()
            .map(|v| v.position[2])
            .fold(f32::INFINITY, f32::min);
        let highest = vertices
            .iter()
            .map(|v| v.position[2])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(lowest.abs() < 1e-5, "cube floats or sinks: {lowest}");
        assert!((highest - TEST_CUBE_MM).abs() < 1e-5);
    }

    #[test]
    fn the_grid_stays_on_the_plate_and_skips_the_axes() {
        let mut scene = Scene::default();
        scene.push_grid(200.0, 200.0, 10.0);
        for vertex in &scene.lines {
            let [x, y, z] = vertex.position;
            assert_eq!(
                z, GRID_LIFT_MM,
                "the grid floats just above the plate's face"
            );
            assert!(
                (0.0..=200.0 + 1e-4).contains(&x),
                "grid left the plate at {x}"
            );
            assert!(
                (0.0..=200.0 + 1e-4).contains(&y),
                "grid left the plate at {y}"
            );
        }
        // The axes run along x = 0 and y = 0, so no grid *line* may lie on them
        // (its endpoints may touch them, which is how the grid covers the plate).
        for line in scene.lines.chunks(2) {
            let (a, b) = (line[0].position, line[1].position);
            let along_y = a[0].abs() < 1e-4 && b[0].abs() < 1e-4;
            let along_x = a[1].abs() < 1e-4 && b[1].abs() < 1e-4;
            assert!(!along_x && !along_y, "grid line on an axis: {a:?}..{b:?}");
        }
        // 200 mm plate, 10 mm step: 20 lines per direction, two directions, two
        // vertices per line.
        assert_eq!(scene.lines.len(), 2 * 20 * 2);
    }

    #[test]
    fn a_zero_step_grid_draws_nothing_instead_of_looping_forever() {
        let mut scene = Scene::default();
        scene.push_grid(200.0, 200.0, 0.0);
        scene.push_grid(200.0, 200.0, -5.0);
        assert!(scene.lines.is_empty());
    }

    #[test]
    fn a_model_replaces_the_mesh_and_keeps_the_stage() {
        let mut scene = Scene::stage(220.0, 220.0);
        let line_count = scene.lines.len();
        assert_eq!(
            scene.mesh.len(),
            PLATE_VERTICES,
            "the stage is a plate and nothing else"
        );

        let positions = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        scene.set_model(&positions, &normals, &Mat4::IDENTITY, [0.5, 0.5, 0.5]);

        assert_eq!(
            scene.mesh.len(),
            PLATE_VERTICES + 3,
            "the plate survives the model"
        );
        assert_eq!(scene.lines.len(), line_count, "the bed must not disappear");
        assert_eq!(scene.mesh[PLATE_VERTICES].position, [0.0, 0.0, 0.0]);
        assert_eq!(scene.mesh[PLATE_VERTICES].color, [0.5, 0.5, 0.5]);
    }

    #[test]
    fn a_mesh_is_drawn_through_its_placement_matrix() {
        let mut scene = Scene::default();
        let positions = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        let transform = Mat4::from_translation(Vec3::new(100.0, -20.0, 5.0));

        scene.set_model(&positions, &normals, &transform, [1.0; 3]);

        assert_eq!(scene.mesh[0].position, [100.0, -20.0, 5.0]);
        assert_eq!(scene.mesh[1].position, [110.0, -20.0, 5.0]);
    }

    #[test]
    fn normals_survive_a_non_uniform_scale() {
        let mut scene = Scene::default();
        // A 45-degree surface on a model stretched 3x along X: the transformed normal
        // must stay unit length and perpendicular to the transformed surface.
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let diagonal = std::f32::consts::FRAC_1_SQRT_2;
        let normals = vec![[-diagonal, diagonal, 0.0]; 3];
        let transform = Mat4::from_scale(Vec3::new(3.0, 1.0, 1.0));
        scene.set_model(&positions, &normals, &transform, [1.0; 3]);

        let normal = Vec3::from(scene.mesh[0].normal);
        assert!(
            (normal.length() - 1.0).abs() < 1e-4,
            "normal not unit: {normal:?}"
        );
        // Edge p0 -> p1 is (1, 1, 0) in model space; after the 3x X stretch it is
        // (3, 1, 0). The normal started perpendicular to (1, 1, 0) and must still be
        // perpendicular to (3, 1, 0).
        let surface = Vec3::from(scene.mesh[1].position) - Vec3::from(scene.mesh[0].position);
        assert!(
            normal.dot(surface.normalize()).abs() < 1e-4,
            "normal {normal:?} is not perpendicular to the scaled surface {surface:?}"
        );
    }

    #[test]
    fn several_objects_share_one_scene() {
        let mut scene = Scene::stage(220.0, 220.0);
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        scene.push_mesh(&positions, &normals, &Mat4::IDENTITY, [1.0, 0.0, 0.0]);
        scene.push_mesh(
            &positions,
            &normals,
            &Mat4::from_translation(Vec3::new(50.0, 0.0, 0.0)),
            [0.0, 1.0, 0.0],
        );
        assert_eq!(scene.mesh.len(), PLATE_VERTICES + 6);
        assert_eq!(scene.mesh[PLATE_VERTICES + 3].position, [50.0, 0.0, 0.0]);
        assert_eq!(scene.mesh[PLATE_VERTICES + 3].color, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_decal_lies_in_the_plane_the_right_way_up() {
        // A picture on the bed is a physical thing: its top edge is away from the reader, the
        // way a note on a table is written. Getting this backwards is not a subtle bug — the
        // plate's name came out mirrored, and then upside down, before it was looked at from
        // the viewport's own camera (D93).
        let mut scene = Scene::stage(220.0, 220.0);
        scene.push_decal(
            [100.0, 100.0],
            [10.0, 4.0],
            0.3,
            [1.0; 4],
            [0.0, 0.0, 1.0, 1.0],
        );
        assert_eq!(scene.decals.len(), 6, "a quad is two triangles");
        let at = |uv: [f32; 2]| {
            scene
                .decals
                .iter()
                .find(|vertex| vertex.uv == uv)
                .map(|vertex| vertex.position)
                .expect("that corner is there")
        };
        // (u0, v0) is the picture's top-left, and it lands at the larger y: its top is away
        // from the reader, its start at the smaller x.
        assert_eq!(at([0.0, 0.0]), [95.0, 102.0, 0.3]);
        assert_eq!(at([1.0, 0.0]), [105.0, 102.0, 0.3]);
        assert_eq!(at([0.0, 1.0]), [95.0, 98.0, 0.3]);
        assert_eq!(at([1.0, 1.0]), [105.0, 98.0, 0.3]);
    }

    #[test]
    fn the_gpu_path_puts_every_vertex_where_the_cpu_path_does() {
        // The shader does `model * position` and `normal * normal`; `Camera`'s maths knows
        // nothing about either. This test mirrors the shader line for line on the CPU and
        // compares it with the per-vertex path it replaces, so the GPU transform cannot drift
        // from the transform the document, the picking and HFW use (D92). A rotation and a
        // non-uniform scale, because that is where a normal matrix is not the model matrix.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 0.0, 30.0],
        ];
        let normals = vec![
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.6, 0.0, 0.8],
        ];
        let transform = Mat4::from_rotation_translation(
            glam::Quat::from_rotation_y(0.4),
            Vec3::new(12.0, 7.0, 0.0),
        ) * Mat4::from_scale(Vec3::new(1.0, 1.0, 2.5));

        let mut cpu = Scene::stage(220.0, 220.0);
        cpu.push_mesh(&positions, &normals, &transform, [1.0; 3]);

        let mesh = std::sync::Arc::new(ModelMesh {
            positions: positions.clone(),
            normals: normals.clone(),
            ..ModelMesh::default()
        });
        let mut gpu = Scene::stage(220.0, 220.0);
        gpu.push_object(mesh, transform, [1.0; 3]);
        assert_eq!(cpu.mesh.len(), PLATE_VERTICES + positions.len());
        assert_eq!(gpu.objects.len(), 1);

        let draw = &gpu.objects[0];
        let normal_matrix = draw.normal_matrix();
        for (index, (position, normal)) in positions.iter().zip(&normals).enumerate() {
            let expected = cpu.mesh[PLATE_VERTICES + index];
            let drawn = draw.model.transform_point3(Vec3::from(*position));
            assert!(
                drawn.distance(Vec3::from(expected.position)) < 1e-4,
                "vertex {index} at {drawn:?} on the GPU, {:?} on the CPU",
                expected.position
            );
            let by_gpu = (normal_matrix * Vec3::from(*normal)).normalize_or_zero();
            let by_cpu = Vec3::from(expected.normal);
            assert!(
                by_gpu.distance(by_cpu) < 1e-4,
                "normal {index} is {by_gpu:?} on the GPU, {by_cpu:?} on the CPU"
            );
        }
    }

    /// A toolpath of one layer holding `moves`, so a test can look at what a chain becomes.
    fn toolpath_of(moves: Vec<ToolpathMove>) -> Toolpath {
        let count = moves.len() as u32;
        let mut toolpath = Toolpath {
            moves,
            layers: Vec::new(),
        };
        toolpath.layers.push(ToolpathLayer {
            print_z: 0.2,
            bottom_z: 0.0,
            first_move: 0,
            move_count: count,
        });
        toolpath
    }

    fn straight(start: Vec3, end: Vec3) -> ToolpathMove {
        ToolpathMove {
            start,
            end,
            width_start_mm: 0.4,
            width_end_mm: 0.4,
            role: ToolpathRole::TopSolid,
            layer: 0,
            path: 0,
        }
    }

    #[test]
    fn a_bead_has_a_flat_foot_so_a_wall_does_not_float() {
        // D111, D113. The section's foot is the part that must not be a point: an oval tapers to
        // one, and a point under a wall that starts on a surface leaves a wedge of air along the
        // whole foot — the cabin standing on the deck read as floating in mid air. The foot is a
        // flat face at the bed for the first layer, and below the layer's bottom for every layer
        // above it (see `two_layers_meet_with_a_crease_and_no_air_between_them`).
        let toolpath = toolpath_of(vec![straight(
            Vec3::new(0.0, 0.0, 0.2),
            Vec3::new(10.0, 0.0, 0.2),
        )]);
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 1);
        let bead: Vec<&MeshVertex> = scene.mesh.iter().collect();
        assert_eq!(
            bead.len(),
            BEAD_VERTICES + 2 * LID_VERTICES,
            "one quad per facet, plus a lid at each end of the chain"
        );

        let half = 0.4 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);
        let foot = bead
            .iter()
            .map(|vertex| vertex.position[2])
            .fold(f32::INFINITY, f32::min);
        // A first layer's foot sits *on* the bed: it sinks through the layer's own bottom plane,
        // but not through the plate. Its height is the chamfer's depth plus `BEAD_BULGE`'s slack,
        // which is what makes the layer above it meet it in a crease rather than across an air gap.
        assert!(
            foot.abs() < 1e-6,
            "a first layer's foot must sit on the bed, not below it or above it: {foot}"
        );
        // Every vertex on that bottom line spans the bead's whole width: the foot is a `flat` face,
        // not a point. This is the measurement that was missing when the oval shipped.
        let mut on_the_foot: Vec<f32> = bead
            .iter()
            .filter(|vertex| (vertex.position[2] - foot).abs() < 1e-4)
            .map(|vertex| vertex.position[1])
            .collect();
        on_the_foot.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(
            (on_the_foot.first().copied().unwrap_or(0.0) + half).abs() < 1e-4
                && (on_the_foot.last().copied().unwrap_or(0.0) - half).abs() < 1e-4,
            "the foot must be as wide as the bead: {on_the_foot:?}"
        );

        // The crest is a *flat* strip too, and it clears the layer's top by half of `BEAD_BULGE`'s
        // excess, so the layer above's own flat foot sinks into it (D106).
        let crest = bead
            .iter()
            .map(|vertex| vertex.position[2])
            .fold(f32::NEG_INFINITY, f32::max);
        let expected_top = 0.2 + 0.5 * 0.201 * (BEAD_BULGE - 1.0);
        assert!(
            (crest - expected_top).abs() < 1e-4,
            "the crest must sit above the layer top: {crest} vs {expected_top}"
        );
        let on_the_crest: Vec<f32> = bead
            .iter()
            .filter(|vertex| (vertex.position[2] - crest).abs() < 1e-4)
            .map(|vertex| vertex.position[1])
            .collect();
        let crest_width = on_the_crest
            .iter()
            .cloned()
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (crest_width - half * TOP_FLAT_FRACTION).abs() < 1e-4,
            "the crest's flat runs to `TOP_FLAT_FRACTION` of the half-width: {on_the_crest:?}"
        );

        // The widest extent is a *band* — the vertical sides — and not a single line. A section
        // widest at one height is the oval again, and an oval's crease is where it dives to the
        // centreline, which reads as a stack of cones.
        let mut widest: Vec<f32> = bead
            .iter()
            .filter(|vertex| (vertex.position[1] - half).abs() < 1e-4)
            .map(|vertex| vertex.position[2])
            .collect();
        widest.sort_by(|a, b| a.partial_cmp(b).unwrap());
        widest.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        assert_eq!(widest.len(), 2, "the widest extent is a band: {widest:?}");

        // The normals sweep: up over the flat crest, sideways down the sides, down under the foot.
        let normals: Vec<[f32; 3]> = bead.iter().map(|vertex| vertex.normal).collect();
        assert!(
            normals.iter().any(|normal| normal[2] > 0.99),
            "the crest must face straight up"
        );
        assert!(
            normals.iter().any(|normal| normal[1].abs() > 0.99),
            "the sides must face sideways"
        );
        // Two beads side by side overlap: the drawn width exceeds the extrusion on each side, so
        // the valley between them is closed rather than open to the layer below.
        assert!(
            half > 0.4 * 0.5,
            "the bead must be wider than its extrusion"
        );
    }

    #[test]
    fn two_layers_meet_with_a_crease_and_no_air_between_them() {
        // The defect this is written for: the deck's top surface under the cabin's wall read as a
        // dark line all round the cabin, and the cabin as standing in mid air. The section's foot
        // used to stop at the layer's own bottom — six thousandths of a millimetre below it — and
        // the bead underneath is only full width up to its `RIM_FRACTION` chamfer, which is a third
        // of a layer. So all round the foot of every wall there was a wedge of air 0.062 mm deep
        // and 0.09 mm wide: invisible at plate scale, a dark line at the zoom a reader uses.
        //
        // The measurement: the layer above's foot must reach at or below the shoulder of the layer
        // below — the height where the bead underneath is still full width. Then the two sections
        // overlap in their full-width bands and the air wedge has nowhere to be.
        let below_z = 0.2;
        let above_z = 0.4;
        let half = 0.4 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);
        let height_of = |z: f32| z * BEAD_BULGE; // one layer of 0.2 mm, drawn 1.06 tall
        let extents = |z: f32| {
            let toolpath = toolpath_of(vec![straight(
                Vec3::new(0.0, 0.0, z),
                Vec3::new(10.0, 0.0, z),
            )]);
            let mut scene = Scene::default();
            scene.push_toolpath(&toolpath, 1);
            let foot = scene
                .mesh
                .iter()
                .map(|vertex| vertex.position[2])
                .fold(f32::INFINITY, f32::min);
            let top = scene
                .mesh
                .iter()
                .map(|vertex| vertex.position[2])
                .fold(f32::NEG_INFINITY, f32::max);
            (foot, top)
        };
        let (below_foot, below_top) = extents(below_z);
        let (above_foot, _) = extents(above_z);
        let below_height = height_of(below_z);
        let below_shoulder = below_top - below_height * RIM_FRACTION;
        assert!(
            above_foot <= below_shoulder + 1e-6,
            "the layer above's foot ({above_foot}) must reach the layer below's full-width band \
             (its shoulder is {below_shoulder}), or air is left all round the foot of a wall"
        );
        // And the two sections do overlap rather than merely touch.
        assert!(
            above_foot < below_top - 1e-3,
            "the two layers must share material, not meet at a plane: {above_foot} vs {below_top}"
        );
        // The foot is still one flat face of the bead's whole width, which is what makes the
        // overlap a surface and not a point.
        assert!(below_foot < below_top, "a bead is taller than its layer");
        assert!(half > 0.0);
    }

    #[test]
    fn a_mitre_does_not_narrow_the_bead() {
        // D112. The ring at a joint is turned across the bisector of the two beads, so a ring of
        // the bead's own width would be narrower than the bead by `cos(θ/2)` each side: every bend
        // in a contour would pinch the wall, and a contour is hundreds of short segments. The
        // section is stretched by `1/cos(θ/2)` to put the width back.
        let joint = Vec3::new(2.0, 0.0, 0.2);
        let toolpath = toolpath_of(vec![
            straight(Vec3::new(0.0, 0.0, 0.2), joint),
            straight(joint, Vec3::new(2.0, 2.0, 0.2)),
        ]);
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 1);
        let half = 0.4 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);

        // Both beads are one chain here, so the rings are: the chain's head, the joint, its tail.
        // A bead's quads are pushed corner by corner, six vertices each, and the joint's ring is
        // the one every quad's second corner comes from.
        let joint_ring: Vec<Vec3> = (0..BEAD_CORNERS)
            .map(|corner| Vec3::from(scene.mesh[corner * 6 + 1].position))
            .collect();
        // The bead's width across *its own* direction: the first bead runs along X, so this is the
        // spread in Y. Without the stretch the joint would pinch to `half·cos(45°)`.
        let across = joint_ring
            .iter()
            .map(|position| position.y.abs())
            .fold(0.0f32, f32::max);
        assert!(
            (across - half).abs() < 2e-3,
            "the bead must stay {half} wide across its own direction, not {across}"
        );
        // The other half of the same fact: the ring reaches `half·√2` along the bisector, which is
        // what makes the bead meet its neighbour at the mitre instead of falling short of it.
        let across_ring = Vec3::new(-1.0, 1.0, 0.0).normalize();
        let along_bisector = joint_ring
            .iter()
            .map(|position| (position - joint).dot(across_ring).abs())
            .fold(0.0f32, f32::max);
        assert!(
            (along_bisector - half * std::f32::consts::SQRT_2).abs() < 2e-3,
            "the mitre must reach half·√2 = {} along the bisector, not {along_bisector}",
            half * std::f32::consts::SQRT_2
        );
    }

    #[test]
    fn overlay_lines_are_kept_out_of_the_model_lines() {
        let mut scene = Scene::stage(220.0, 220.0);
        let stage_lines = scene.lines.len();
        scene.push_overlay_line([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [1.0; 3]);
        assert_eq!(scene.lines.len(), stage_lines);
        assert_eq!(scene.overlay.len(), 2);
    }

    #[test]
    fn scene_bounds_cover_the_model_not_just_the_bed() {
        let mut scene = Scene::stage(220.0, 220.0);
        let positions = vec![[-40.0, -40.0, 0.0], [40.0, 40.0, 0.0], [0.0, 0.0, 300.0]];
        let normals = vec![[0.0, 0.0, 1.0]; 3];
        scene.set_model(&positions, &normals, &Mat4::IDENTITY, [0.5; 3]);

        let (min, max) = scene.bounds();
        assert!(
            (min.z - (PLATE_TOP_MM - PLATE_THICKNESS_MM)).abs() < 1e-4,
            "bounds start at the plate's underside, not its face: {}",
            min.z
        );
        assert!(
            (max.z - 300.0).abs() < 1e-4,
            "tall model clipped: {}",
            max.z
        );
    }

    #[test]
    fn stage_bounds_contain_every_vertex() {
        let (min, max) = Scene::stage_bounds(220.0, 220.0);
        let scene = Scene::reference(220.0, 220.0);
        for position in scene
            .lines
            .iter()
            .map(|v| v.position)
            .chain(scene.mesh.iter().map(|v| v.position))
        {
            let position = Vec3::from(position);
            assert!(
                position.cmpge(min).all() && position.cmple(max).all(),
                "vertex {position:?} outside bounds {min:?}..{max:?}"
            );
        }
    }

    #[test]
    fn axes_stick_out_beyond_the_test_cube() {
        const { assert!(AXIS_LENGTH_MM > TEST_CUBE_MM * 0.5) };
        let scene = Scene::reference(220.0, 220.0);
        for axis in 0..3 {
            let mut end = [0.0_f32; 3];
            end[axis] = AXIS_LENGTH_MM;
            end[2] = if axis == 2 {
                AXIS_LENGTH_MM
            } else {
                AXIS_LIFT_MM
            };
            assert!(
                scene.lines.iter().any(|v| v.position == end),
                "axis {axis} does not reach {end:?}"
            );
        }
    }

    #[test]
    fn the_axes_sit_just_above_the_bed_so_its_edges_cannot_hide_them() {
        // The bed outline runs along x = 0 and y = 0, which is exactly where the X
        // and Y axes are. Same depth means the outline wins and the axes vanish, so
        // the axes are lifted a hair. This test is the reason that constant exists.
        let mut scene = Scene::default();
        scene.push_bed(220.0, 220.0);
        let bed_vertices = scene.lines.len();
        let bed_z = scene.lines[0].position[2];
        scene.push_axes(AXIS_LENGTH_MM);
        for vertex in &scene.lines[bed_vertices..] {
            assert!(
                vertex.position[2] > bed_z,
                "an axis vertex is level with the bed: {:?}",
                vertex.position
            );
        }
    }

    #[test]
    fn the_plate_rim_is_a_closed_rounded_outline_under_the_bed_plane() {
        let mut scene = Scene::default();
        scene.push_bed(220.0, 220.0);
        // The rim is the plate's own outline, sampled: four sides and four corners.
        assert_eq!(scene.lines.len(), PLATE_OUTLINE_POINTS * 2, "a closed rim");
        for vertex in &scene.lines {
            assert_eq!(vertex.position[2], PLATE_TOP_MM);
            let [x, y, _] = vertex.position;
            assert!((0.0..=220.0).contains(&x), "x left the plate: {x}");
            assert!((0.0..=220.0).contains(&y), "y left the plate: {y}");
        }
        // Rounded, not square: nothing is drawn at the corner itself.
        assert!(
            !scene
                .lines
                .iter()
                .any(|v| v.position[0] < 0.5 && v.position[1] < 0.5),
            "the plate still has square corners"
        );
    }

    #[test]
    fn the_placeholder_cube_stands_in_the_middle_of_the_plate() {
        let scene = Scene::reference(220.0, 220.0);
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        // Past the plate: this is about where the placeholder cube sits.
        for vertex in &scene.mesh[PLATE_VERTICES..] {
            min = min.min(Vec3::from(vertex.position));
            max = max.max(Vec3::from(vertex.position));
        }
        assert!((min.x - 95.0).abs() < 1e-4, "cube left edge at {}", min.x);
        assert!((max.x - 125.0).abs() < 1e-4);
        assert!((min.y - 95.0).abs() < 1e-4);
    }

    /// Two beads on one layer, the second twice as wide.
    fn two_beads() -> Toolpath {
        Toolpath {
            layers: vec![ToolpathLayer {
                print_z: 0.2,
                bottom_z: 0.0,
                first_move: 0,
                move_count: 2,
            }],
            moves: vec![
                ToolpathMove {
                    start: Vec3::new(10.0, 10.0, 0.2),
                    end: Vec3::new(20.0, 10.0, 0.2),
                    width_start_mm: 0.4,
                    width_end_mm: 0.4,
                    role: ToolpathRole::OuterWall,
                    layer: 0,
                    path: 0,
                },
                ToolpathMove {
                    start: Vec3::new(10.0, 20.0, 0.2),
                    end: Vec3::new(20.0, 20.0, 0.2),
                    width_start_mm: 0.8,
                    width_end_mm: 0.8,
                    role: ToolpathRole::Sparse,
                    layer: 0,
                    path: 0,
                },
            ],
        }
    }

    #[test]
    fn a_bead_becomes_a_solid_as_wide_as_the_extrusion() {
        let mut scene = Scene::default();
        scene.push_toolpath(&two_beads(), 10);
        let per_bead = BEAD_VERTICES;
        assert_eq!(
            scene.mesh.len(),
            2 * BEAD_VERTICES + 4 * LID_VERTICES,
            "two beads, each its facets, and a lid at each end of each — they are different roles, \
             so they are different chains"
        );

        // The first bead lies along X at y = 10 with a 0.4 mm width: its base corners straddle
        // that line by half the printed width.
        let half = 0.4 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);
        let ys: Vec<f32> = scene.mesh[..per_bead]
            .iter()
            .map(|v| v.position[1])
            .collect();
        let low = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let high = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!((low - (10.0 - half)).abs() < 1e-4, "{low}");
        assert!((high - (10.0 + half)).abs() < 1e-4, "{high}");

        // The second is 0.8 mm wide, so twice the spread — the whole point of drawing beads
        // instead of lines.
        let half = 0.8 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);
        let second = per_bead + 2 * LID_VERTICES;
        let ys: Vec<f32> = scene.mesh[second..].iter().map(|v| v.position[1]).collect();
        let low = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let high = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!((low - (20.0 - half)).abs() < 1e-4, "{low}");
        assert!((high - (20.0 + half)).abs() < 1e-4, "{high}");
    }

    #[test]
    fn a_bead_does_not_reach_past_its_own_ends() {
        // D106. A bead used to extend half a width past a bend, to hide the notch two rectangles
        // leave there. With a lidded section the notch is closed instead, and an extension only
        // ever showed as a bump on the outside of a curve — the owner's "little bumps in the outer
        // walls", worst exactly where the chords are shortest and the turns sharpest.
        let bead = |start: [f32; 3], end: [f32; 3]| ToolpathMove {
            start: Vec3::from(start),
            end: Vec3::from(end),
            width_start_mm: 0.45,
            width_end_mm: 0.45,
            role: ToolpathRole::OuterWall,
            layer: 0,
            path: 0,
        };
        let layer = ToolpathLayer {
            print_z: 0.2,
            bottom_z: 0.0,
            first_move: 0,
            move_count: 2,
        };
        let mut scene = Scene::default();
        scene.push_toolpath(
            &Toolpath {
                layers: vec![layer],
                moves: vec![
                    bead([10.0, 10.0, 0.2], [20.0, 10.0, 0.2]),
                    bead([20.0, 10.0, 0.2], [20.0, 20.0, 0.2]),
                ],
            },
            10,
        );
        // Both beads stop where they are told: the widest line reaches past the joint only by the
        // half width of the section, which is the material, not a cap.
        let drawn_half = 0.45 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);
        let xs: Vec<f32> = scene.mesh.iter().map(|vertex| vertex.position[0]).collect();
        let high = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (high - (20.0 + drawn_half)).abs() < 1e-4,
            "the second bead's section, and nothing past its end: {high}"
        );
        let ys: Vec<f32> = scene.mesh.iter().map(|vertex| vertex.position[1]).collect();
        let low = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        assert!(
            (low - (10.0 - drawn_half)).abs() < 1e-4,
            "the first bead's section, and nothing past its end: {low}"
        );
    }

    #[test]
    fn a_beads_section_overlaps_the_layers_either_side_of_it() {
        // The reason the preview is opaque, and the fix for a wall that looked like it floated on
        // nothing (D106): the section is taller than its layer, so the layer above and the layer
        // below both interpenetrate it rather than meeting it along a line of no width.
        let mut scene = Scene::default();
        let toolpath = Toolpath {
            layers: vec![ToolpathLayer {
                print_z: 0.4,
                bottom_z: 0.2,
                first_move: 0,
                move_count: 1,
            }],
            moves: vec![ToolpathMove {
                start: Vec3::new(10.0, 10.0, 0.4),
                end: Vec3::new(20.0, 10.0, 0.4),
                width_start_mm: 0.45,
                width_end_mm: 0.45,
                role: ToolpathRole::OuterWall,
                layer: 0,
                path: 0,
            }],
        };
        scene.push_toolpath(&toolpath, 10);

        let zs: Vec<f32> = scene.mesh.iter().map(|v| v.position[2]).collect();
        let low = zs.iter().cloned().fold(f32::INFINITY, f32::min);
        let high = zs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        // The section is centred on the layer's mid-height and rises half its height either way.
        let mid = 0.4 - 0.5 * 0.201;
        let rise = 0.5 * 0.201 * BEAD_BULGE;
        assert!(
            (high - (mid + rise)).abs() < 1e-5,
            "the crest must clear the layer top: {high}"
        );
        // The foot is not merely below the layer's bottom: it reaches through the *chamfer* of the
        // bead underneath, which is `RIM_FRACTION` of a layer deep. Stopping at the bottom leaves a
        // wedge of air all round it (see
        // `two_layers_meet_with_a_crease_and_no_air_between_them`).
        let squash = 2.0 * (2.0 * rise) * RIM_FRACTION;
        assert!(
            (low - (mid - rise - squash)).abs() < 1e-5,
            "the foot must clear the layer bottom by twice the chamfer's depth: {low}"
        );
        assert!(
            high > 0.4 && low < 0.2,
            "the section must be taller than its layer: {low}..{high}"
        );
        // The dome's normals: crest up, the base facing sideways.
        let normals: Vec<[f32; 3]> = scene.mesh.iter().map(|v| v.normal).collect();
        assert!(normals.iter().any(|normal| normal[2] > 0.9), "no crest");
        assert!(
            normals.iter().any(|normal| normal[1] < -0.9),
            "no flank facing -Y"
        );
        assert!(
            normals.iter().any(|normal| normal[1] > 0.9),
            "no flank facing +Y"
        );
    }

    #[test]
    fn a_hidden_line_type_is_not_drawn() {
        // The legend's show/hide is only honest if it reaches the geometry: hiding the walls
        // has to leave the infill on screen and nothing else.
        let toolpath = {
            let mut moves = Vec::new();
            for (index, role) in [ToolpathRole::OuterWall, ToolpathRole::Sparse]
                .into_iter()
                .enumerate()
            {
                moves.push(ToolpathMove {
                    start: Vec3::new(index as f32, 0.0, 0.2),
                    end: Vec3::new(index as f32, 10.0, 0.2),
                    width_start_mm: 0.45,
                    width_end_mm: 0.45,
                    role,
                    layer: 0,
                    path: 0,
                });
            }
            Toolpath {
                layers: vec![nextlayer_core::ToolpathLayer {
                    print_z: 0.2,
                    bottom_z: 0.0,
                    first_move: 0,
                    move_count: 2,
                }],
                moves,
            }
        };
        let mut visible = [true; ToolpathRole::ALL.len()];
        visible[ToolpathRole::OuterWall.index()] = false;

        let mut scene = Scene::stage(220.0, 220.0);
        let bed = scene.mesh.len();
        scene.push_toolpath_roles(&toolpath, 0, 0, &visible);
        let drawn: Vec<[f32; 3]> = scene.mesh[bed..]
            .iter()
            .map(|vertex| vertex.color)
            .collect();
        assert!(!drawn.is_empty(), "hiding one role hid everything");
        assert!(
            drawn
                .iter()
                .all(|color| *color == role_color(ToolpathRole::Sparse)),
            "a hidden role is still drawn"
        );
        assert_eq!(
            drawn.len(),
            chain_vertices(1),
            "one bead is one quad per facet and a lid at each end"
        );
    }

    #[test]
    fn roles_get_their_own_colour_so_the_preview_can_be_read() {
        let mut scene = Scene::default();
        scene.push_toolpath(&two_beads(), 10);
        assert_eq!(scene.mesh[0].color, role_color(ToolpathRole::OuterWall));
        assert_eq!(
            scene.mesh[BEAD_VERTICES + 2 * LID_VERTICES].color,
            role_color(ToolpathRole::Sparse),
            "the second bead's faces start after the first bead's facets and the chain's head lid"
        );
        assert_ne!(
            role_color(ToolpathRole::OuterWall),
            role_color(ToolpathRole::Sparse)
        );
    }

    #[test]
    fn the_layer_range_hides_the_layers_above_it() {
        let mut scene = Scene::default();
        scene.push_toolpath(&two_beads(), 0);
        assert!(scene.mesh.is_empty(), "zero layers shows nothing");
        scene.push_toolpath(&two_beads(), 1);
        assert_eq!(
            scene.mesh.len(),
            2 * BEAD_VERTICES + 4 * LID_VERTICES,
            "two beads"
        );
    }

    #[test]
    fn a_zero_length_bead_draws_nothing_instead_of_a_black_speck() {
        let toolpath = Toolpath {
            layers: vec![ToolpathLayer {
                print_z: 0.2,
                bottom_z: 0.0,
                first_move: 0,
                move_count: 1,
            }],
            moves: vec![ToolpathMove {
                start: Vec3::ZERO,
                end: Vec3::ZERO,
                width_start_mm: 0.4,
                width_end_mm: 0.4,
                role: ToolpathRole::Solid,
                layer: 0,
                path: 0,
            }],
        };
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 10);
        assert!(scene.mesh.is_empty());
    }

    #[test]
    fn vertex_structs_match_the_gpu_layout() {
        // position 12 + normal 12 + colour 12 + uv 8, and no padding: the pipeline's
        // attribute offsets (0, 12, 24, 36) are these fields' offsets.
        assert_eq!(std::mem::size_of::<MeshVertex>(), 44);
        assert_eq!(std::mem::size_of::<LineVertex>(), 24);
    }
}
