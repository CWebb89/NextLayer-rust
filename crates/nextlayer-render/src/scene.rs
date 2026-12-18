// SPDX-License-Identifier: AGPL-3.0-or-later
//! Geometry for the first viewport: a build plate, a grid, world axes and a test
//! cube.
//!
//! Everything is generated here rather than shipped as an asset so the numbers are
//! visible and testable. Sizes are millimetres, Z is up, and the bed sits on Z = 0.

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3};
use nextlayer_core::{LegendValue, ModelMesh, MoveKind, Toolpath, ToolpathMove, ToolpathRole};

/// Grid spacing in millimetres. Every fifth line is drawn brighter.
pub const GRID_MM: f32 = 10.0;

/// Edge of the test cube, before it is replaced by an imported mesh (Stage 4).
pub const TEST_CUBE_MM: f32 = 30.0;

/// Length of the world axes. Must exceed the test cube, otherwise the cube hides
/// them and the viewport looks like it has no axes at all.
/// Qt's origin triad (`Viewport.qml:976-980`): 24 mm long, a 5 mm cone head, a 0.45 mm shaft
/// and a 1.5 mm head radius. Those are the reference's own numbers, and they are what makes the
/// triad read as an axis marker rather than as three coordinate lines.
pub const AXIS_LENGTH_MM: f32 = 24.0;
pub const AXIS_HEAD_MM: f32 = 5.0;
pub const AXIS_SHAFT_RADIUS_MM: f32 = 0.45;
pub const AXIS_HEAD_RADIUS_MM: f32 = 1.5;

/// The smallest overlap a bead keeps, in millimetres: a hair of vertical slack so two sections
/// that are meant to touch cannot open a sub-micron seam through rounding. One micron is above the
/// depth buffer's resolution at preview range (0.24 µm), so the hair cannot z-fight either.
const BEAD_CAP_MIN_MM: f32 = 0.001;

/// How many layers tall a bead's section is drawn, as a fraction of its layer (D106, D132).
///
/// Exactly one layer, as the reference draws it: consecutive boxes touch face to face and stack
/// into a wall with no gap and no overlap. The overlap used to be 6 % and then 2 %, to close a
/// groove that only existed because the section tapered; a box cannot leave that groove, and any
/// overlap at all makes two *exposed* faces coplanar over a sliver — which z-fights into a dotted
/// line along every layer seam (D132).
pub const BEAD_BULGE: f32 = 1.0;

/// How much wider than its extruded width a bead is drawn, as a fraction of that width, each side
/// (D105, D132).
///
/// **Zero**, and that is the reference's choice too: every bead tiles exactly with its neighbour —
/// measured on the Benchy's top surface, the perpendicular gap between adjacent beads of one role
/// is `-0.000` mm — and a box is full width down to its foot, so two neighbours meet along a
/// full-height face. There is no valley to seal, which is what this fraction was for while the
/// section was domed. Widening the bead instead put two *exposed* top faces in one plane over an
/// 8 µm strip, and that strip z-fights into a dotted line along every bead of a filled top.
pub const BEAD_OVERLAP_FRACTION: f32 = 0.0;

/// How sharp a turn a chain will mitre through: the cosine of the largest angle allowed between two
/// consecutive beads (D107). Below this the plan has doubled back, and a mitre would stand the
/// section up as a tooth — so the chain breaks and both ends get a flat lid instead.
pub const FOLD_COS: f32 = -0.17;

/// The corners of a bead's section: a diamond, four of them (D107, D132, D135).
///
/// It was ten — a rounded rectangle with a flat crest and arc corners — because the section was
/// believed to be where the roundness lived. Four is the reference's count, and a diamond is its
/// shape: `cross_section()` in libvgcode's `ObjExport.cpp` puts the four corners on the axes
/// (`v ± 0.5·width·right`, `v ± 0.5·height·up`), which is also the only silhouette its segment
/// shader can build from its table of sign pairs. Ten corners drew the same look with 2.5 times
/// the vertices: 84 000 beads on the Benchy is 5.0 M vertices at ten and 2.0 M at four.
pub const BEAD_CORNERS: usize = 4;

/// How close two bead ends must be to count as one joint, in millimetres. Fine enough that ends
/// meant to coincide always do, coarse enough that float noise in a G-code coordinate cannot split
/// a chain in two.
pub const JOIN_MM: f32 = 0.01;

/// How far one chain may **step over** to reach its next bead, in millimetres (D133).
///
/// Two things need it. The seam's reversal bead is dropped (`FOLD_SKIP_FRACTION`), and the material
/// either side of it is 0.02–0.05 mm apart rather than touching; and the plan itself leaves a
/// hairline between two beads of one path in places. A chain that refused every step at all split a
/// wall at its seam once a layer, and a split chain draws a flat lid at each end — which, on a seam
/// that is aligned, is a row of teeth standing out of a corner.
///
/// Half a bead's width: long enough to span a dropped reversal, short enough that two beads the plan
/// really did separate stay separate.
pub const BRIDGE_MM: f32 = 0.2;

/// How short a bead has to be, as a fraction of its own width, for a fold through it to be the plan
/// doubling back rather than a stroke turning around (D133).
///
/// The Benchy's seam reversals are 0.02–0.05 mm on a 0.4 mm bead; a fill stroke doubling back at the
/// end of a line is a bead or more. Below this the bead is dropped and the chain steps over it.
pub const FOLD_SKIP_FRACTION: f32 = 0.5;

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

/// One ring of a bead's section: a **diamond**, shaded as if it were round (D135).
///
/// Four corners on the axes — right, crest, left, foot — which is the reference's own section,
/// read out of the code rather than inferred. libvgcode builds it in
/// `src/Slic3r/App/libvgcode/ObjExport.cpp`, `cross_section()`: `v ± 0.5·width·right` and
/// `v ± 0.5·height·up`, four points, no corners between them; and its segment shader
/// (`resources/shaders/140/segments.vs`) places its vertices with a table of sign pairs that only
/// ever picks right, crest, foot, or the axis itself — the same diamond. Each of the four carries
/// the normal straight out along its own axis, which is what makes the crest a ridge and the flanks
/// fall away.
///
/// It was a rectangle until D135, on the belief — taken from the same file, but from the
/// `CrossSection` struct's field names rather than from the numbers — that the reference drew a
/// box. A rectangle has a flat crest, flat neighbours, and no valley between two beads, so a wall
/// read as planks and a top surface as a sheet of paper; the diamond puts a ridge down every bead
/// and a V between every pair, which is the "round line" the owner kept asking for.
///
/// The cost, which the reference pays too: consecutive layers meet ridge-into-V, so their flanks
/// never quite touch and fine horizontal grooves run through a wall. That is the look.
///
/// The foot is clamped to the bed so the first layer sits on it rather than in it.
fn section(center: Vec3, half: f32, along: Vec3, mid_z: f32, rise: f32) -> Vec<Corner> {
    let across = Vec3::new(-along.y, along.x, 0.0);
    let top = mid_z + rise;
    let bottom = (mid_z - rise).max(0.0);
    let place = |across_mm: f32, z: f32| {
        let position = Vec3::new(
            center.x + across.x * across_mm,
            center.y + across.y * across_mm,
            z,
        );
        // Out along the corner's own axis. On the diamond that is exactly the reference's normal
        // for the same corner: right gives `right`, the crest gives `up`, and the two faces
        // between them interpolate, which is the rounded line. Computed from the *unstretched*
        // offset, so a mitre moves the surface without changing its colour.
        let normal = (across * across_mm + Vec3::Z * (z - mid_z)).normalize_or_zero();
        Corner { position, normal }
    };
    // Right, crest, left, foot — a diamond, so every face slopes.
    vec![
        place(half, mid_z),
        place(0.0, top),
        place(-half, mid_z),
        place(0.0, bottom),
    ]
}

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

/// How far the plate's rim line floats above its top face, in millimetres.
///
/// Coplanar geometry flickers: the depth test resolves two primitives at the same depth by
/// whichever the rasteriser wrote last, and that changes as the camera moves (D191).
pub const RIM_LIFT_MM: f32 = 0.02;

/// How high the bed picture rides: 30 um above the plate mesh top face and 20 um below the
/// grid, so no two of the three surfaces z-fight at a grazing angle (D190).
pub const PLATE_ARTWORK_LIFT_MM: f32 = 0.0;

/// How many points the plate's outline is sampled at: four straight sides and four corners of
/// [`PLATE_CORNER_SEGMENTS`] each.
pub const PLATE_OUTLINE_POINTS: usize = 4 + 4 * PLATE_CORNER_SEGMENTS;
/// Vertices the origin triad adds: three axes, each a four-sided shaft (4 quads = 24 vertices)
/// and a four-sided head (4 triangles = 12), so 36 per axis.
pub const AXIS_VERTICES: usize = 3 * (4 * 6 + 4 * 6);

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
/// The colour the writer's own moves wear, in the legend and on the geometry (D147).
///
/// These are the ways a move *moves* rather than the plastic it leaves, so they were never in the
/// reference's role wheel: travel and wipe are cool greys, the two retractions a muted pair, and a
/// seam the warm hairline a person hunts for while tuning one.
pub fn kind_color(kind: MoveKind) -> [f32; 3] {
    match kind {
        MoveKind::Extrude => [0.85, 0.76, 0.73],
        MoveKind::Travel => [0.52, 0.60, 0.72],
        MoveKind::Wipe => [0.62, 0.68, 0.58],
        MoveKind::Retract => [0.72, 0.55, 0.55],
        MoveKind::Unretract => [0.55, 0.70, 0.62],
        MoveKind::Seam => [0.86, 0.72, 0.42],
    }
}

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
    /// 1 for extrusions (including end caps), 0 to use the draw's material.
    /// The bed and the preview share a draw, but not lighting or surface grain.
    pub is_toolpath: u32,
}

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
    /// Drawn as its own colour, with no light on it — Qt's `PrincipledMaterial.NoLighting`.
    ///
    /// The lay-on-face tool's hovered face is a flat tint by design: lit, the patch would take the
    /// part's own shading and stop reading as a highlight at the angles where a face is darkest
    /// (D138). One flag in the uniform rather than a second pipeline.
    pub unlit: bool,
}

impl ObjectDraw {
    pub fn new(mesh: impl Into<Arc<ModelMesh>>, model: Mat4, tint: [f32; 3]) -> Self {
        Self {
            mesh: mesh.into(),
            model,
            tint,
            unlit: false,
        }
    }

    /// The same draw, lit by nothing: a flat tint, for a highlight.
    pub fn unlit(mut self) -> Self {
        self.unlit = true;
        self
    }

    /// The matrix the normals are transformed by, in the shader.
    ///
    /// The inverse-transpose of the linear part: with a plain multiply, a non-uniformly
    /// scaled model is lit as if it were a different shape.
    pub fn normal_matrix(&self) -> Mat3 {
        normal_matrix(&self.model)
    }
}

/// The printer plate mesh's **top face**, as triangles in world coordinates.
///
/// The grid and the bed picture both lie on the plate's own top face. Its silhouette is not a
/// rectangle: the Voron 2.4 plate is a 355 x 355 rounded sheet with a 41 mm handle tab sticking
/// out of the front, so a rounded rectangle over its bounding box drew grid lines across the
/// empty canvas either side of the handle. Taking the flat upward triangles of the mesh itself
/// follows any printer's plate exactly - the tab, notches and corner radii included.
fn plate_top_triangles(mesh: &ModelMesh, model: Mat4) -> Vec<[Vec3; 3]> {
    let positions = mesh.positions.as_chunks::<3>().0;
    let top_z = positions
        .iter()
        .flatten()
        .map(|point| point[2])
        .fold(f32::NEG_INFINITY, f32::max);
    if !top_z.is_finite() {
        return Vec::new();
    }
    let mut triangles = Vec::with_capacity(positions.len());
    for triangle in positions {
        if triangle.iter().any(|point| (point[2] - top_z).abs() > 0.05) {
            continue;
        }
        let a = model.transform_point3(Vec3::from(triangle[0]));
        let b = model.transform_point3(Vec3::from(triangle[1]));
        let c = model.transform_point3(Vec3::from(triangle[2]));
        // Only the face seen from above: a flat side or a degenerate sliver is not the top.
        if (b - a).cross(c - a).z <= 1e-6 {
            continue;
        }
        triangles.push([a, b, c]);
    }
    triangles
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
    /// The bed picture, in the same vertex form as the chrome but sampled from the plate
    /// texture and drawn before it: a printer bed picture is mostly transparent, so it blends
    /// rather than covers (D190).
    pub artwork: Vec<DecalVertex>,
    /// The bed grid, as one quad the grid shader fills with a distance field: 10 mm lines
    /// with every fifth heavier, one pixel wide at any zoom, faded once its cells are small
    /// (D190).
    pub grid: Vec<DecalVertex>,
    /// The colours the stage (bed, grid, axes) is drawn with. Taken from the interface
    /// palette, so the canvas belongs to the same scheme as the panels beside it.
    colors: StageColors,
    /// Whether the plate's top face is drawn from an artwork image instead of one flat tone.
    /// Whether the plate carries a bed picture: it decides whether the artwork quad is drawn.
    ///
    /// The picture is its own blended quad now, not UVs on the plate's face (D190). A printer's
    /// bed picture is mostly transparent - the Voron one is 99.1 % - so sampling it from the plate
    /// made every transparent pixel black and the whole plate read as unlit charcoal.
    #[allow(dead_code)]
    printed: bool,
    /// Whether the plate itself (mesh/slab and its picture) is drawn — Qt's `showBedPlate`.
    show_bed: bool,
    /// Whether the bed grid is drawn — Qt's `showGrid`.
    show_grid: bool,
}

/// The colours of the stage under the model.
///
/// The Qt application derives all four from its palette — `viewportPlate` steps the canvas
/// toward black, `viewportGrid` mixes the plate with `surfaceVariantText` — because a grid
/// tuned for a black canvas disappears on a warm grey one. `DARK` is the fixed blue-grey set
/// The part of a toolpath a preview draws: a layer band, the line types that are on, and
/// the moves of the cut layer to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolpathView<'a> {
    pub first_layer: usize,
    pub last_layer: usize,
    /// One flag per role, indexed by [`ToolpathRole::index`]. A short slice reads as visible.
    pub roles: &'a [bool],
    /// The moves of the cut layer to draw, as 0-based inclusive offsets inside that layer;
    /// `None` draws the layer whole.
    pub cut_layer_moves: Option<(usize, usize)>,
    /// Which of the writer's own move kinds to draw, indexed by [`nextlayer_core::MoveKind::ALL`].
    /// A short slice reads as "none of them": the options are an addition to the beads.
    pub kinds: &'a [bool],
    /// The value the beads are coloured by, or `None` for the reference's per-role palette.
    ///
    /// The legend's own header decides this (D141): `Feature type` draws
    /// [`role_color`], and `Height` or `Line width` colour each bead by its place in
    /// [`BandScale`]'s range instead.
    pub bands: Option<BandScale>,
}

impl Default for ToolpathView<'_> {
    /// Everything: every layer, every line type, no move range.
    fn default() -> Self {
        Self {
            first_layer: 0,
            last_layer: usize::MAX,
            roles: &[],
            cut_layer_moves: None,
            kinds: &[],
            bands: None,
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
            artwork: Vec::new(),
            grid: Vec::new(),
            colors: StageColors::DARK,
            printed: false,
            show_bed: true,
            show_grid: true,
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
    /// `printed` adds the bed picture as a separate textured decal (D190).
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
        Self::stage_full(origin_mm, width_mm, depth_mm, colors, printed, None)
    }

    /// The whole stage: colours, artwork, and the printer's own plate mesh if there is one.
    pub fn stage_full(
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        colors: StageColors,
        printed: bool,
        plate: Option<&ModelMesh>,
    ) -> Self {
        Self::stage_full_showing(
            origin_mm, width_mm, depth_mm, colors, printed, plate, true, true,
        )
    }

    /// The whole stage with the Preferences visibility switches (Qt's `showBedPlate` and
    /// `showGrid`). The origin axes belong to the viewport, not the plate, and stay drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn stage_full_showing(
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        colors: StageColors,
        printed: bool,
        plate: Option<&ModelMesh>,
        show_bed: bool,
        show_grid: bool,
    ) -> Self {
        let mut scene = Scene {
            colors,
            printed,
            show_bed,
            show_grid,
            ..Scene::default()
        };
        scene.push_plate_at(origin_mm, width_mm, depth_mm, printed, plate);
        scene.push_axes_at(origin_mm, AXIS_LENGTH_MM);
        scene
    }

    /// One plate: the printer's mesh when there is one, the generated slab when there is not,
    /// the bed picture on top, and the grid over both.
    pub fn push_plate_at(
        &mut self,
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        printed: bool,
        plate: Option<&ModelMesh>,
    ) {
        match plate {
            Some(mesh) => {
                // The mesh is authored around its own origin and centred on the bed; the
                // scene is in printer coordinates with the plate's front-left corner at
                // `origin_mm`. Qt stands it 0.03 mm below the bed plane (`Viewport.qml:857`).
                let model = Mat4::from_translation(Vec3::new(
                    origin_mm[0] + width_mm * 0.5,
                    origin_mm[1] + depth_mm * 0.5,
                    PLATE_TOP_MM,
                ));
                let colour = self.colors.plate;
                if self.show_bed {
                    self.push_bed_mesh(mesh, model, colour);
                }
                // Both the picture and the grid lie on the plate's own top face rather than on
                // its bounding box: the Voron plate's handle tab and rounded corners are part of
                // its shape, and a grid laid over the box hangs in the air either side of the
                // tab (D208).
                let top = plate_top_triangles(mesh, model);
                if printed && self.show_bed {
                    self.push_plate_artwork_triangles(&top, origin_mm, width_mm, depth_mm);
                }
                if self.show_grid {
                    self.push_grid_triangles(&top);
                }
            }
            None => {
                if self.show_bed {
                    self.push_bed_at(origin_mm, width_mm, depth_mm);
                    if printed {
                        // The picture keeps the bed's own rectangle for its `uv` - that is where Qt
                        // puts it, and moving it would move the logo - but it is clipped to the
                        // plate's outline so no corner of it hangs over the canvas (D194).
                        self.push_plate_artwork_over(
                            width_mm, depth_mm, origin_mm, origin_mm, width_mm, depth_mm,
                        );
                    }
                }
                // Qt draws its grid whether or not the plate carries a printed picture
                // (`Viewport.qml:944-967`: `visible: root.showGrid`, with no branch on the
                // artwork).
                if self.show_grid {
                    self.push_grid_rect(origin_mm, width_mm, depth_mm, GRID_MM, PLATE_CORNER_MM);
                }
            }
        }
    }

    /// Adds one plate's bed (and its grid, unless the bed is a printed artwork) to a scene.
    pub fn push_stage_at(
        &mut self,
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        printed: bool,
    ) {
        self.push_plate_at(origin_mm, width_mm, depth_mm, printed, None);
    }

    /// Another plate in a multi-plate view, as Qt's `otherPlateNode` draws it: a generated
    /// slab dimmed to 1/1.45 of the active plate's tone, a faint grid (0.16 minor / 0.30 major
    /// against the active plate's 0.55 / 1.0), and no bed picture or printer plate mesh.
    ///
    /// A plate you are not on is context, not content (D80, D210).
    pub fn push_context_plate_at(&mut self, origin_mm: [f32; 2], width_mm: f32, depth_mm: f32) {
        let saved = self.colors;
        let dim = |colour: [f32; 3]| [colour[0] / 1.45, colour[1] / 1.45, colour[2] / 1.45];
        self.colors.plate = dim(saved.plate);
        self.colors.plate_side = dim(saved.plate_side);
        self.colors.bed = dim(saved.bed);
        if self.show_bed {
            self.push_bed_at(origin_mm, width_mm, depth_mm);
        }
        self.colors = saved;
        // 0.16 / 0.55 and 0.30 / 1.0 are both about 0.29: the shader multiplies its minor and
        // major coverage by this vertex alpha.
        if self.show_grid {
            self.push_grid_rect_alpha(
                origin_mm,
                width_mm,
                depth_mm,
                GRID_MM,
                PLATE_CORNER_MM,
                0.29,
            );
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
                is_toolpath: 0,
            });
        }
    }

    /// Adds an object to draw, without touching its vertices.    ///
    /// One `Arc` clone and one matrix per object per frame instead of one transform per
    /// vertex (D92).
    pub fn push_object(&mut self, mesh: impl Into<Arc<ModelMesh>>, model: Mat4, tint: [f32; 3]) {
        self.objects.push(ObjectDraw::new(mesh, model, tint));
    }

    /// Adds an object drawn in its own colour, with no lighting: Qt's `NoLighting` material.
    ///
    /// One use so far — the face under the pointer while the lay-on-face tool is armed, which has
    /// to stay the same tint whichever way it is turned (D138).
    pub fn push_unlit_object(
        &mut self,
        mesh: impl Into<Arc<ModelMesh>>,
        model: Mat4,
        tint: [f32; 3],
    ) {
        self.objects
            .push(ObjectDraw::new(mesh, model, tint).unlit());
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
    /// each bead is a drawn prism without end caps: crest, two sloping flanks and a fold
    /// underneath, from the layer's `bottom_z` up to its `print_z` (D135).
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
                // Only beads are swept. The writer's other moves have no width: they are drawn as
                // lines when their Options row is on, in `push_moves` below (D147).
                if !bead.kind.is_extrusion() {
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
        self.push_chains(toolpath, visible, view.bands);
        self.push_move_lines(toolpath, view);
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
                kinds: &[],
                bands: None,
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
                kinds: &[],
                bands: None,
            },
        );
    }

    /// The writer's own moves as lines: travel and wipe, each under its legend row (D147).
    ///
    /// A retract, unretract or seam does not move the nozzle, so it draws nothing; its row counts
    /// it, which is what a person reads there. Travel and wipe are real segments and are drawn
    /// thin, in one cool tone, under the beads.
    fn push_move_lines(&mut self, toolpath: &Toolpath, view: &ToolpathView) {
        let first = view.first_layer.min(view.last_layer);
        let last = view.last_layer;
        for (index, move_) in toolpath.moves.iter().enumerate() {
            if move_.kind.is_extrusion() {
                continue;
            }
            let layer = move_.layer as usize;
            if layer < first || layer > last {
                continue;
            }
            let shown = MoveKind::ALL
                .iter()
                .position(|kind| *kind == move_.kind)
                .and_then(|slot| view.kinds.get(slot).copied())
                .unwrap_or(false);
            if !shown {
                continue;
            }
            // The move slider narrows the cut layer only, as it does for the beads.
            if layer == last
                && let Some((from, to)) = view.cut_layer_moves
                && let Some(source) = toolpath.layer(move_.layer)
            {
                let offset = index.saturating_sub(source.first_move as usize);
                if offset < from || offset > to {
                    continue;
                }
            }
            if move_.start.distance(move_.end) < 1e-3 {
                continue;
            }
            for position in [move_.start, move_.end] {
                self.lines.push(LineVertex {
                    position: position.to_array(),
                    color: kind_color(move_.kind),
                });
            }
        }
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
        bands: Option<BandScale>,
    ) {
        // each bead with the colour the legend asked for, so a chain's wall can shade along its
        // length in a range view (D141) while a feature view keeps one colour per chain.
        let colored = beads.map(|bead| {
            let color = match bands {
                Some(scale) => scale.color_of(toolpath, bead),
                None => role_color(bead.role),
            };
            (bead, color)
        });
        let mut chain: Vec<(&ToolpathMove, [f32; 3])> = Vec::new();
        let diag = std::env::var_os("NEXTLAYER_DIAG_CHAINS").is_some();
        let mut stats = [0usize; 6];
        let mut lengths: Vec<usize> = Vec::new();
        for (bead, color) in colored {
            // A bead with no direction has no section to sweep: it would be a disc lying on the
            // plate, which is the black speck this used to draw.
            if direction(bead).is_none() {
                continue;
            }
            // A bead is **not** dropped for being short — only for being a fold, below. It used to
            // be: anything under a quarter of its width was skipped, which on a 0.4 mm bead is
            // anything under 0.1 mm, and that is 27 of the 186 outer-wall beads of one Benchy layer.
            // Those are real corner material: the plan rounds a bend with one or two 0.05–0.1 mm
            // chords (OrcaSlicer's own G-code has 18 of them on the same layer). Skipping one left a
            // hole straight through the wall and, because a chain could not step over it, a flat lid
            // on either side — one pair per layer, aligned with the seam's corner, which is the row
            // of teeth up the cabin's corners the owner photographed (D133).
            let mut skip = false;
            let continues =
                chain
                    .last()
                    .is_some_and(|(previous, _): &(&ToolpathMove, [f32; 3])| {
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
                        // A hairline is a step, not a break: see `BRIDGE_MM`.
                        if previous.end.distance(bead.start) >= BRIDGE_MM {
                            return false;
                        }
                        let (Some(before), Some(after)) = (direction(previous), direction(bead))
                        else {
                            return false;
                        };
                        // A fold is not a joint. Where the plan doubles back on itself — which it does at
                        // the seam, twice a layer on the Benchy — the bisector of the two directions is
                        // perpendicular to both, so mitring there turns the reversal into a tooth standing
                        // out of the wall. A reversal *stroke* (a fill line turning back at the end of a
                        // line) ends the chain and gets its flat lid. A reversal bead shorter than
                        // `FOLD_SKIP_FRACTION` of its width is not material at all: it is dropped and the
                        // chain steps over it, so the two real beads either side stay one tube.
                        if before.dot(after) <= FOLD_COS {
                            if (bead.end - bead.start).length()
                                <= FOLD_SKIP_FRACTION * bead.max_width_mm()
                            {
                                skip = true;
                            }
                            return false;
                        }
                        true
                    });
            if skip {
                if diag {
                    stats[5] += 1;
                }
                continue;
            }
            if diag {
                if continues {
                    stats[0] += 1;
                } else if let Some((previous, _)) = chain.last() {
                    let reason = if previous.role != bead.role {
                        1
                    } else if previous.layer != bead.layer {
                        2
                    } else if previous.path != bead.path {
                        3
                    } else if previous.end.distance(bead.start) >= BRIDGE_MM {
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
            chain.push((bead, color));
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
    /// 1. **A diamond section** [`BEAD_BULGE`] a hair taller than its layer (D105, D106, D135),
    ///    shaded with radial normals so it reads as a rounded bead. Diamond because that is the
    ///    reference's own section, and because a bead's ridge with a V between two neighbours is
    ///    what makes a ribbon read as a round line rather than as a plank.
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
    fn push_chain(&mut self, toolpath: &Toolpath, chain: &[(&ToolpathMove, [f32; 3])]) {
        let Some(first) = chain.first().map(|(bead, _)| *bead) else {
            return;
        };
        // One colour per bead, so a range view shades along a wall while a feature view gives the
        // whole chain the reference's role colour.
        let colors: Vec<[f32; 3]> = chain.iter().map(|(_, color)| *color).collect();
        let beads: Vec<&ToolpathMove> = chain.iter().map(|(bead, _)| *bead).collect();
        let beads = beads.as_slice();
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
        let count = beads.len();
        // A path is closed when its own last end meets its own first start; the plan has already
        // said which paths are loops, so this is a check rather than a guess. The tolerance is the
        // bridge's, not the joint's: HFW closes a perimeter with its last bead's end 0.02–0.05 mm
        // from its first bead's start, and calling that open drew two lids at the seam (D133).
        let closed = count > 2 && beads[0].start.distance(beads[count - 1].end) < BRIDGE_MM;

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
        for (span, pair) in rings.windows(2).enumerate() {
            let color = colors[span.min(count - 1)];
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
            self.push_lid(&head, -head_facing, colors[0]);
            self.push_lid(&tail, tail_facing, colors[count - 1]);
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
                    is_toolpath: 1,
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
                is_toolpath: 1,
            });
        }
    }

    /// Two unit vectors spanning the plane across `direction`.
    fn perpendiculars(direction: Vec3) -> (Vec3, Vec3) {
        let helper = if direction.z.abs() > 0.9 {
            Vec3::X
        } else {
            Vec3::Z
        };
        let u = direction.cross(helper).normalize_or_zero();
        let v = direction.cross(u).normalize_or_zero();
        (u, v)
    }
    /// Appends two triangles for a quad, with one normal for the whole face.
    fn push_quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, normal: [f32; 3], color: [f32; 3]) {
        for position in [a, b, c, a, c, d] {
            self.mesh.push(MeshVertex {
                position: position.to_array(),
                normal,
                color,
                is_toolpath: 0,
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
            // edge off the bottom of the window. The axes stand on the plate's own corner and
            // are solid now, so their head's radius reaches past it on both ground axes —
            // framing that stopped at the plate's edge would clip the triad (D187).
            Vec3::new(
                -AXIS_HEAD_RADIUS_MM,
                -AXIS_HEAD_RADIUS_MM,
                PLATE_TOP_MM - PLATE_THICKNESS_MM,
            ),
            Vec3::new(
                width_mm + AXIS_HEAD_RADIUS_MM,
                depth_mm + AXIS_HEAD_RADIUS_MM,
                AXIS_LENGTH_MM.max(TEST_CUBE_MM),
            ),
        )
    }

    /// The printer's own plate, as a mesh from the profile's bed directory.
    ///
    /// Qt loads the profile's `bed_model` (`Viewport.qml:850-880`) and draws it unlit: a real
    /// printed plate with its own rounded lip and thickness, not a generated slab. The file is
    /// the printer's, so it is read at run time from the same directory as the bed picture and
    /// never committed (D188).
    ///
    /// The triangles arrive in the mesh's own coordinates (the Voron plate is centred on its
    /// own origin); `model` puts them where the plate stands.
    pub fn push_bed_mesh(&mut self, mesh: &ModelMesh, model: Mat4, color: [f32; 3]) {
        let normal_matrix = normal_matrix(&model);
        for (positions, normals) in mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(mesh.normals.as_chunks::<3>().0.iter())
        {
            // A degenerate triangle draws nothing and would skew the bounds.
            let a = model.transform_point3(Vec3::from(positions[0]));
            let b = model.transform_point3(Vec3::from(positions[1]));
            let c = model.transform_point3(Vec3::from(positions[2]));
            let face = (b - a).cross(c - a);
            if face.length_squared() < 1e-9 {
                continue;
            }
            let normal = (normal_matrix * Vec3::from(normals[0])).normalize_or_zero();
            for position in [a, b, c] {
                self.mesh.push(MeshVertex {
                    position: position.to_array(),
                    normal: normal.to_array(),
                    color,
                    is_toolpath: 0,
                });
            }
        }
    }

    /// The bed picture, as a blended quad over the plate, the way Qt draws it.
    ///
    /// Qt draws the artwork as a rect over the plate mesh with `depthBias` and alpha blending
    /// (`Viewport.qml:925-943`). This is the same thing through the decal pass, which already
    /// knows how to composite a picture: **blended**, because the bed pictures a printer ships
    /// are mostly transparent - the Voron one is 99.1 % - and an opaque draw of it painted the
    /// whole plate black (D190).
    pub fn push_plate_artwork(&mut self, width_mm: f32, depth_mm: f32, origin_mm: [f32; 2]) {
        self.push_plate_artwork_over(width_mm, depth_mm, origin_mm, origin_mm, width_mm, depth_mm);
    }

    /// The bed picture, drawn over `plate` (an origin, a width and a depth) while its `uv` maps
    /// the `bed` rectangle, and clipped to the plate's rounded outline.
    ///
    /// Qt draws the artwork as a plain rectangle over its plate (`Viewport.qml:925-943`), which
    /// works there because its plate *is* the bed: a rectangle over a rounded plate whose corners
    /// are 5 mm inside it leaves the picture's corner hanging over the canvas, and as the camera
    /// turns that corner reads as the artwork being cut off. The fan is the plate's own outline,
    /// so nothing of the picture can be outside the plate it lies on (D194).
    #[allow(clippy::too_many_arguments)]
    pub fn push_plate_artwork_over(
        &mut self,
        plate_x_mm: f32,
        plate_y_mm: f32,
        plate_origin_mm: [f32; 2],
        bed_origin_mm: [f32; 2],
        bed_width_mm: f32,
        bed_depth_mm: f32,
    ) {
        let z = PLATE_TOP_MM + 0.01;
        let outline = rounded_outline(plate_x_mm, plate_y_mm, PLATE_CORNER_MM, 0.0, z);
        let [px, py] = plate_origin_mm;
        let [bx, by] = bed_origin_mm;
        // `u` runs with X and `v` from the back edge, which is how a bed picture is drawn
        // rather than how the bed is indexed. White leaves the picture as it was painted.
        let uv_of = |x: f32, y: f32| {
            [
                ((x - bx) / bed_width_mm.max(1.0e-3)).clamp(0.0, 1.0),
                1.0 - ((y - by) / bed_depth_mm.max(1.0e-3)).clamp(0.0, 1.0),
            ]
        };
        let centre = [px + plate_x_mm * 0.5, py + plate_y_mm * 0.5, z];
        let push = |artwork: &mut Vec<DecalVertex>, position: [f32; 3]| {
            artwork.push(DecalVertex {
                position,
                color: [1.0, 1.0, 1.0, 1.0],
                uv: uv_of(position[0], position[1]),
            });
        };
        for index in 0..outline.len() {
            let a = outline[index];
            let b = outline[(index + 1) % outline.len()];
            push(&mut self.artwork, centre);
            push(&mut self.artwork, [a.x + px, a.y + py, z]);
            push(&mut self.artwork, [b.x + px, b.y + py, z]);
        }
    }

    /// The bed picture over the plate mesh's own top face, so the picture follows the same
    /// shape the plate has (the handle tab included) rather than its bounding rectangle.
    ///
    /// `uv` maps the bed's print rectangle, the way `push_plate_artwork_over` does; the
    /// triangles come from the mesh, so nothing can hang over the canvas.
    fn push_plate_artwork_triangles(
        &mut self,
        triangles: &[[Vec3; 3]],
        bed_origin_mm: [f32; 2],
        bed_width_mm: f32,
        bed_depth_mm: f32,
    ) {
        let z = PLATE_TOP_MM + 0.01;
        let [bx, by] = bed_origin_mm;
        let uv_of = |x: f32, y: f32| {
            [
                ((x - bx) / bed_width_mm.max(1.0e-3)).clamp(0.0, 1.0),
                1.0 - ((y - by) / bed_depth_mm.max(1.0e-3)).clamp(0.0, 1.0),
            ]
        };
        for triangle in triangles {
            for point in triangle {
                self.artwork.push(DecalVertex {
                    position: [point.x, point.y, z],
                    color: [1.0, 1.0, 1.0, 1.0],
                    uv: uv_of(point.x, point.y),
                });
            }
        }
    }

    /// The grid over the plate mesh's own top face: one triangle per top-face triangle, with
    /// `uv` carrying plate millimetres so the distance-field shader is anchored on the print
    /// origin.
    ///
    /// The fan `push_grid_rect` draws for a generated slab is a rounded rectangle; a printer's
    /// plate is not one (the Voron has a front handle tab), so the mesh path uses the mesh's own
    /// triangles and the lines stop exactly where the plate stops (D208).
    fn push_grid_triangles(&mut self, triangles: &[[Vec3; 3]]) {
        let z = GRID_LIFT_MM;
        let colour = self.colors.grid;
        for triangle in triangles {
            for point in triangle {
                self.grid.push(DecalVertex {
                    position: [point.x, point.y, z],
                    color: [colour[0], colour[1], colour[2], 1.0],
                    uv: [point.x, point.y],
                });
            }
        }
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
                    is_toolpath: 0,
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
                    is_toolpath: 0,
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
        //
        // It sits 20 um above the plate's top face, not on it: a line exactly on a surface is two
        // primitives at the same depth, and the depth test resolves that per pixel and per frame -
        // which is the band of flickering specks the owner saw running round the bed whenever the
        // camera moved (D191).
        let rim = top + RIM_LIFT_MM;
        for index in 0..corners {
            let a = outer[index];
            let b = outer[(index + 1) % corners];
            self.push_line([a.x, a.y, rim], [b.x, b.y, rim], self.colors.bed);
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
        self.push_grid_rect([0.0, 0.0], width_mm, depth_mm, step_mm, PLATE_CORNER_MM);
    }

    /// The grid over one rectangle, rounded at the corners, as a fan the shader fills in.
    ///
    /// The fan is rounded because the plate is: a plain quad's corners hang in the air past the
    /// plate's own rounded corners, and the lines drawn there have nothing under them - the
    /// specks that appeared to slide round the bed as the camera turned (D191).
    ///
    /// `uv` carries plate millimetres, which is what the field is anchored on.
    pub fn push_grid_rect(
        &mut self,
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        step_mm: f32,
        corner_mm: f32,
    ) {
        self.push_grid_rect_alpha(origin_mm, width_mm, depth_mm, step_mm, corner_mm, 1.0);
    }

    /// The same fan with an overall alpha for a plate that is not the active one: the grid
    /// shader multiplies both its minor and major coverage by this, which is how Qt's
    /// `otherPlateNode` dims a background plate's grid (0.16 / 0.30 against 0.55 / 1.0).
    pub fn push_grid_rect_alpha(
        &mut self,
        origin_mm: [f32; 2],
        width_mm: f32,
        depth_mm: f32,
        step_mm: f32,
        corner_mm: f32,
        alpha: f32,
    ) {
        if !step_mm.is_finite() || step_mm <= 0.0 || width_mm <= 0.0 || depth_mm <= 0.0 {
            return;
        }
        let z = GRID_LIFT_MM;
        let colour = self.colors.grid;
        let outline = rounded_outline(width_mm, depth_mm, corner_mm, 0.0, z);
        let centre = [width_mm * 0.5, depth_mm * 0.5, z];
        let [ox, oy] = origin_mm;
        let mut push = |position: [f32; 3]| {
            let world = [position[0] + ox, position[1] + oy, position[2]];
            self.grid.push(DecalVertex {
                position: world,
                color: [colour[0], colour[1], colour[2], alpha],
                uv: [world[0], world[1]],
            });
        };
        for index in 0..outline.len() {
            let a = outline[index];
            let b = outline[(index + 1) % outline.len()];
            push(centre);
            push(a.to_array());
            push(b.to_array());
        }
    }
    /// X, Y and Z axes from the plate's origin corner, lifted clear of the bed.
    pub fn push_axes(&mut self, length_mm: f32) {
        self.push_axes_at([0.0, 0.0], length_mm);
    }

    /// The world axes, drawn from a plate's own origin, as Qt draws them.
    ///
    /// Qt's `originAxes` (`Viewport.qml:970-1010`) is not three lines: it is a `#Cylinder` shaft
    /// with a cone head on each, 24 mm long, head 5 mm, shaft radius 0.45 mm, head radius 1.5 mm,
    /// coloured `#ff4d4d`, `#4dff6a` and `#4d8cff`. Three bare 60 mm lines — which is what this
    /// drew before — read as a coordinate cross, not as the reference's tiny triad standing on the
    /// plate's corner (D187).
    pub fn push_axes_at(&mut self, origin_mm: [f32; 2], _length_mm: f32) {
        let [x, y] = origin_mm;
        let origin = Vec3::new(x, y, AXIS_LIFT_MM);
        // X and Y lie in the plate; Z stands up from it.
        self.push_axis(origin, Vec3::X, self.colors.axis_x);
        self.push_axis(origin, Vec3::Y, self.colors.axis_y);
        self.push_axis(origin, Vec3::Z, self.colors.axis_z);
    }

    /// One axis: a four-sided shaft and a pyramid head, along `direction`.
    fn push_axis(&mut self, origin: Vec3, direction: Vec3, color: [f32; 3]) {
        let shaft_end = AXIS_LENGTH_MM - AXIS_HEAD_MM;
        // Two vectors spanning the plane the shaft's section lies in.
        let (u, v) = Self::perpendiculars(direction);
        let ring = |centre: Vec3, radius: f32| {
            [
                centre + u * radius,
                centre + v * radius,
                centre - u * radius,
                centre - v * radius,
            ]
        };
        let bottom = ring(origin, AXIS_SHAFT_RADIUS_MM);
        let top = ring(origin + direction * shaft_end, AXIS_SHAFT_RADIUS_MM);
        for index in 0..4 {
            let next = (index + 1) % 4;
            let normal = (bottom[index] - origin)
                .normalize_or_zero()
                .lerp((bottom[next] - origin).normalize_or_zero(), 0.5)
                .normalize_or_zero();
            self.push_quad(
                bottom[index],
                bottom[next],
                top[next],
                top[index],
                normal.to_array(),
                color,
            );
        }
        // The head: a pyramid from the shaft's top out to a point.
        let base = ring(origin + direction * shaft_end, AXIS_HEAD_RADIUS_MM);
        let tip = origin + direction * AXIS_LENGTH_MM;
        for index in 0..4 {
            let next = (index + 1) % 4;
            let normal = (base[index] - tip)
                .cross(base[next] - tip)
                .normalize_or_zero();
            // Wound so the outward face is the visible one from either side: the stage is
            // drawn without culling, so the sign only decides which normal faces the light.
            self.push_quad(base[index], base[next], tip, tip, normal.to_array(), color);
        }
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
                is_toolpath: 0,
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

/// libvgcode's colour ramp for a range view: `DEFAULT_RANGES_COLORS`,
/// `ColorRange.hpp`, value for value (D141).
///
/// The comments are libvgcode's own names for the ends of the ramp. Qt renders every range view
/// with these eleven colours and no others, so a band's colour here is the colour the reference
/// draws for the same value.
pub const BAND_PALETTE: [[f32; 3]; 11] = [
    [0.043, 0.173, 0.478], // bluish
    [0.075, 0.349, 0.522],
    [0.110, 0.533, 0.569],
    [0.016, 0.839, 0.059],
    [0.667, 0.949, 0.000],
    [0.988, 0.976, 0.012],
    [0.961, 0.808, 0.039],
    [0.890, 0.533, 0.125],
    [0.820, 0.408, 0.188],
    [0.761, 0.322, 0.235],
    [0.580, 0.149, 0.086], // reddish
];

/// The colour a value takes, as `ColorRange::color_at` computes it.
///
/// `t` is the value's place in the range, `0..=1`: the palette is spread evenly across it and the
/// colour is interpolated between the two bins either side, which is what makes the reference's
/// ramp a gradient rather than eleven flat steps (`ColorRange.cpp`, `color_at`).
pub fn band_color(t: f32) -> [f32; 3] {
    let top = (BAND_PALETTE.len() - 1) as f32;
    let scaled = (t.clamp(0.0, 1.0) * top).min(top);
    let low = scaled.floor() as usize;
    let high = (low + 1).min(BAND_PALETTE.len() - 1);
    let between = scaled - low as f32;
    let (a, b) = (BAND_PALETTE[low], BAND_PALETTE[high]);
    [
        a[0] + (b[0] - a[0]) * between,
        a[1] + (b[1] - a[1]) * between,
        a[2] + (b[2] - a[2]) * between,
    ]
}

/// What a range view colours beads by, and over what span (D141).
///
/// `min` and `max` are the extremes the plan reports for this value; a bead's colour is its
/// position between them, so a print at a single layer height is one colour and a tapered wall
/// shades along its length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandScale {
    pub min: f32,
    pub max: f32,
    pub kind: LegendValue,
}

impl BandScale {
    /// Where a value sits in the range, `0..=1`. A flat range is drawn at the ramp foot rather
    /// than divided by zero.
    ///
    /// The log view logs both ends first, exactly as libvgcode's `ColorRange::color_at` does, so a
    /// print whose top layer takes 12 s and whose first takes 240 s spreads its layers across the
    /// whole ramp instead of stacking them at the bottom of it.
    pub fn position(&self, value: f32) -> f32 {
        if self.kind.is_log() {
            // libvgcode's ColorRange::color_at: ln(value / min) / ln(max / min). A zero or
            // negative minimum has no logarithm, and the reference leaves such a value at the
            // foot of the ramp; so does this.
            if self.min <= 1e-6 || self.max <= self.min {
                return 0.0;
            }
            let low = self.min.ln();
            let high = self.max.ln();
            return ((value.max(self.min).ln() - low) / (high - low)).clamp(0.0, 1.0);
        }
        let span = self.max - self.min;
        if span <= 1e-6 {
            0.0
        } else {
            ((value - self.min) / span).clamp(0.0, 1.0)
        }
    }

    /// The colour one bead is drawn in, or the reference's role colour for a feature view.
    pub fn color_of(&self, toolpath: &Toolpath, bead: &ToolpathMove) -> [f32; 3] {
        // The reference draws a travel, a wipe, a retract and a seam in the move-kind colour in
        // every range view except Speed, where a move's own feedrate is the number being shown
        // (FdmViewer::vertex_color: the is_wipe() guard and the Speed arm).
        if bead.kind != MoveKind::Extrude && self.kind != LegendValue::Speed {
            return kind_color(bead.kind);
        }
        match toolpath.legend_value(self.kind, bead) {
            Some(value) => band_color(self.position(value)),
            None => role_color(bead.role),
        }
    }

    /// The rows a range legend prints: one value and one colour per row.
    ///
    /// libvgcode's own rule (ColorRange::values, D141): **one** row when the print only ever has
    /// one value, **two** when it has exactly two, and otherwise one row per palette colour,
    /// evenly spread across the range. A print sliced at a single layer height is one colour, and
    /// a legend that printed eleven identical rows for it would be lying about the data.
    pub fn legend_rows(&self, toolpath: &Toolpath) -> Vec<(f32, [f32; 3])> {
        let values = match distinct_values(toolpath, self.kind) {
            0 | 1 => vec![self.min],
            2 => vec![self.min, self.max],
            _ if self.kind.is_log() && self.min > 1e-6 => {
                // Even steps in the log: libvgcode's
                // exp(ln(min) + i * ln(max / min) / (n - 1)). A zero minimum has no log, and the
                // linear spread below is what the reference does there too.
                let low = self.min.ln();
                let step = (self.max.ln() - low) / (BAND_PALETTE.len() as f32 - 1.0);
                (0..BAND_PALETTE.len())
                    .map(|index| (low + index as f32 * step).exp())
                    .collect()
            }
            _ => {
                let step = (self.max - self.min) / (BAND_PALETTE.len() as f32 - 1.0);
                (0..BAND_PALETTE.len())
                    .map(|index| self.min + index as f32 * step)
                    .collect()
            }
        };
        values
            .into_iter()
            .map(|value| (value, band_color(self.position(value))))
            .collect()
    }
}

/// How many different values the plan reports for a colour range, counting up to four.
///
/// The exact count does not matter past "one, two, or many" — that is all libvgcode's legend
/// rule asks — so this stops counting as soon as it knows, instead of hashing a hundred thousand
/// beads.
fn distinct_values(toolpath: &Toolpath, kind: LegendValue) -> usize {
    let mut seen: Vec<i32> = Vec::new();
    for bead in &toolpath.moves {
        let Some(value) = toolpath.legend_value(kind, bead) else {
            continue;
        };
        // Keyed at a micrometre: a layer height is `print_z - bottom_z` in f32, so the same
        // 0.2 mm layer comes out as 0.20000000298 on one layer and 0.19999998808 on the next, and
        // comparing bit patterns turned one value into eleven legend rows.
        let key = (value * 1000.0).round() as i32;
        if !seen.contains(&key) {
            seen.push(key);
            if seen.len() > 3 {
                return seen.len();
            }
        }
    }
    seen.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use nextlayer_core::{MoveKind, ToolpathLayer, ToolpathMove};

    /// The preview's palette is the reference's, value for value.
    ///
    /// These are not preferences: Qt's `src/qt/src/FeatureColors.hpp` sets one colour per role and
    /// D104 says mirror them, because a preview in a different palette is a preview of a different
    /// application. Nothing else in the crate pins the numbers — the other colour tests use
    /// `role_color` as their own oracle, so they prove the plumbing and not the palette. A single
    /// wrong row here is a bead the owner sees in the wrong colour.
    #[test]
    fn the_layer_time_log_view_spreads_the_layers_over_the_whole_ramp() {
        // libvgcode's two layer-time views are the same number on two scales. On 10 s and 250 s:
        // the geometric middle of the range (50 s) sits at a sixth of the ramp linearly and at
        // half of it logarithmically, which is the whole reason Qt offers the second view.
        let linear = BandScale {
            min: 10.0,
            max: 250.0,
            kind: LegendValue::LayerTime,
        };
        let log = BandScale {
            min: 10.0,
            max: 250.0,
            kind: LegendValue::LayerTimeLog,
        };
        let middle = (10.0f32 * 250.0).sqrt();
        assert!((middle - 50.0).abs() < 1e-3, "the test's own arithmetic");
        assert!((linear.position(middle) - (40.0 / 240.0)).abs() < 1e-4);
        assert!((log.position(middle) - 0.5).abs() < 1e-4);
        assert_eq!(linear.position(10.0), 0.0);
        assert_eq!(log.position(250.0), 1.0);
        // A range that cannot be logged - a layer with no time - is drawn at the foot, not NaN.
        let zero = BandScale {
            min: 0.0,
            max: 250.0,
            kind: LegendValue::LayerTimeLog,
        };
        assert_eq!(zero.position(10.0), 0.0);

        // Three layers, three times: the rows are evenly spaced in the linear view and geometric
        // in the log one, which is exp(ln(min) + i * ln(max / min) / (n - 1)).
        let mut moves = Vec::new();
        let mut layers = Vec::new();
        for (index, seconds) in [10.0f32, 50.0, 250.0].iter().enumerate() {
            let first_move = moves.len() as u32;
            let mut bead = straight(
                Vec3::new(0.0, index as f32, 0.2),
                Vec3::new(1.0, index as f32, 0.2),
            );
            bead.layer = index as u32;
            bead.kind = MoveKind::Extrude;
            moves.push(bead);
            layers.push(ToolpathLayer {
                print_z: 0.2 * index as f32,
                bottom_z: 0.0,
                first_move,
                move_count: 1,
                seconds: *seconds,
            });
        }
        let toolpath = Toolpath { moves, layers };
        let seconds: Vec<f32> = log
            .legend_rows(&toolpath)
            .into_iter()
            .map(|(value, _)| value)
            .collect();
        assert_eq!(seconds.len(), BAND_PALETTE.len());
        assert!((seconds[0] - 10.0).abs() < 1e-3);
        assert!((seconds[BAND_PALETTE.len() - 1] - 250.0).abs() < 1e-2);
        // Each step multiplies by the same ratio: log even on a linear axis.
        let ratio = seconds[1] / seconds[0];
        for pair in seconds.windows(2) {
            assert!(
                ((pair[1] / pair[0]) - ratio).abs() < 1e-3,
                "steps are not geometric: {pair:?}"
            );
        }
        // The linear view's own rows are the arithmetic spread of the same range.
        let linear_rows = linear.legend_rows(&toolpath);
        assert!((linear_rows[0].0 - 10.0).abs() < 1e-3);
        assert!((linear_rows[1].0 - 34.0).abs() < 1e-3);
    }

    #[test]
    fn a_travel_keeps_its_own_colour_in_every_range_view_but_speed() {
        // FdmViewer::vertex_color: Height, Width, Fan speed, Temperature, Flow and both layer-time
        // views paint a travel, wipe or retract with the move-kind colour; Speed paints it by its
        // feedrate, because the feedrate is the number that view is showing.
        let mut bead = straight(Vec3::new(0.0, 0.0, 0.2), Vec3::new(1.0, 0.0, 0.2));
        bead.kind = MoveKind::Travel;
        bead.speed_mm_s = 200.0;
        let toolpath = toolpath_of(vec![bead]);

        let speed = BandScale {
            min: 30.0,
            max: 200.0,
            kind: LegendValue::Speed,
        };
        assert_eq!(speed.color_of(&toolpath, &bead), band_color(1.0));
        for kind in [
            LegendValue::Height,
            LegendValue::LineWidth,
            LegendValue::FanSpeed,
            LegendValue::Temperature,
            LegendValue::Flow,
            LegendValue::LayerTime,
            LegendValue::LayerTimeLog,
        ] {
            let bands = BandScale {
                min: 0.0,
                max: 100.0,
                kind,
            };
            assert_eq!(
                bands.color_of(&toolpath, &bead),
                kind_color(MoveKind::Travel),
                "{kind:?} painted a travel as a band"
            );
        }
    }

    #[test]
    fn a_speed_view_makes_bands_out_of_the_writers_numbers() {
        // Two speeds, two bands: the legend rule is libvgcode's (one value, one row; two values,
        // two; otherwise one per palette colour, D141), and the value comes from the plan (D174).
        let mut slow = straight(Vec3::new(0.0, 0.0, 0.2), Vec3::new(1.0, 0.0, 0.2));
        slow.speed_mm_s = 30.0;
        let mut fast = straight(Vec3::new(0.0, 1.0, 0.2), Vec3::new(1.0, 1.0, 0.2));
        fast.speed_mm_s = 120.0;
        let toolpath = toolpath_of(vec![slow, fast]);
        let bands = BandScale {
            min: 30.0,
            max: 120.0,
            kind: LegendValue::Speed,
        };
        let rows = bands.legend_rows(&toolpath);
        assert_eq!(rows.len(), 2, "two speeds are two rows");
        assert!((rows[0].0 - 30.0).abs() < 1e-4);
        assert!((rows[1].0 - 120.0).abs() < 1e-4);
        // And the bead wears the band's colour, not a role colour.
        assert_eq!(
            bands.color_of(&toolpath, &toolpath.moves[0]),
            band_color(0.0)
        );
        assert_eq!(
            bands.color_of(&toolpath, &toolpath.moves[1]),
            band_color(1.0)
        );
    }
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
        let stage = Scene::stage(220.0, 220.0);
        assert_eq!(
            scene.mesh.len() - stage.mesh.len(),
            36,
            "the cube's 6 faces x 2 triangles, drawn over the stage"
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
    fn the_grid_is_one_quad_over_the_plate_and_the_shader_draws_its_lines() {
        // The grid stopped being geometry on D190: a 1-pixel line grid over a 350 mm plate
        // turns into floating moire bands the moment the camera moves, so it is a distance
        // field over one quad now - the reference shader approach. What a test can still check
        // is that the quad lies in the plate plane, covers the whole plate, and carries plate
        // millimetres in its uv so the field is anchored on the origin.
        let mut scene = Scene::default();
        scene.push_grid(200.0, 200.0, 10.0);
        assert!(
            scene.lines.is_empty(),
            "the grid is not line geometry any more"
        );
        // A fan round the plate's rounded outline: one triangle per outline segment.
        assert_eq!(
            scene.grid.len(),
            PLATE_OUTLINE_POINTS * 3,
            "one triangle per outline segment of the rounded plate"
        );
        for vertex in &scene.grid {
            assert!(
                (vertex.position[2] - GRID_LIFT_MM).abs() < 1e-6,
                "the grid floats just above the plate face"
            );
            let [x, y] = [vertex.position[0], vertex.position[1]];
            assert!(
                (0.0..=200.0 + 1e-4).contains(&x),
                "grid left the plate at {x}"
            );
            assert!(
                (0.0..=200.0 + 1e-4).contains(&y),
                "grid left the plate at {y}"
            );
            // Millimetres, not 0..1: the field is drawn from plate coordinates.
            assert_eq!(vertex.uv, [x, y], "the grid shader reads plate millimetres");
        }
        // The corners really are the corners.
        let max_x = scene.grid.iter().map(|v| v.uv[0]).fold(f32::MIN, f32::max);
        let min_x = scene.grid.iter().map(|v| v.uv[0]).fold(f32::MAX, f32::min);
        assert_eq!(max_x, 200.0);
        assert_eq!(min_x, 0.0);
    }

    #[test]
    fn the_grid_follows_a_plate_mesh_including_its_front_tab() {
        // The Voron plate is a sheet with a handle tab at the front, not a rectangle. The grid
        // and the bed picture are taken from the mesh's own top face, so neither can hang out in
        // the empty corners either side of the tab.
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut normals: Vec<[f32; 3]> = Vec::new();
        let mut top = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
            positions.extend([a, b, c]);
            normals.extend([[0.0, 0.0, 1.0]; 3]);
        };
        // Body: local x -50..50, y -50..50. Tab: x -10..10, y -60..-50.
        top([-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0]);
        top([-50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]);
        top([-10.0, -60.0, 0.0], [10.0, -60.0, 0.0], [10.0, -50.0, 0.0]);
        top([-10.0, -60.0, 0.0], [10.0, -50.0, 0.0], [-10.0, -50.0, 0.0]);
        let mesh = ModelMesh {
            positions,
            normals,
            min_mm: [-50.0, -60.0, 0.0],
            max_mm: [50.0, 50.0, 0.0],
        };
        let scene = Scene::stage_full(
            [0.0, 0.0],
            100.0,
            100.0,
            StageColors::DARK,
            true,
            Some(&mesh),
        );
        // Four top-face triangles: three vertices each, for the grid and the picture alike.
        assert_eq!(scene.grid.len(), 12, "the grid is the 4 top-face triangles");
        assert_eq!(
            scene.artwork.len(),
            12,
            "the picture is clipped to the same face"
        );
        for vertex in &scene.grid {
            let (x, y) = (vertex.position[0], vertex.position[1]);
            let on_body = (0.0..=100.0).contains(&x) && (0.0..=100.0).contains(&y);
            let on_tab = (40.0..=60.0).contains(&x) && (-10.0..0.0).contains(&y);
            assert!(
                on_body || on_tab,
                "the grid left the plate at ({x}, {y}): the empty corners beside the tab are not bed"
            );
        }
        // The tab really is covered: the grid is not simply the 100 x 100 body.
        assert!(
            scene.grid.iter().any(|v| v.position[1] < -1.0),
            "the grid did not reach the plate's handle tab"
        );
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
        // The stage is the plate and the origin triad — no model geometry at all. The triad is
        // Qt's solid axis marker now, not three lines (D187).
        assert_eq!(
            scene.mesh.len(),
            PLATE_VERTICES + AXIS_VERTICES,
            "the stage is the plate and the triad, and nothing else"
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
        assert_eq!(scene.mesh.len(), PLATE_VERTICES + AXIS_VERTICES + 6);
        let start = PLATE_VERTICES + AXIS_VERTICES;
        assert_eq!(scene.mesh[start + 3].position, [50.0, 0.0, 0.0]);
        assert_eq!(scene.mesh[start + 3].color, [0.0, 1.0, 0.0]);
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
        assert_eq!(
            cpu.mesh.len(),
            PLATE_VERTICES + AXIS_VERTICES + positions.len()
        );
        assert_eq!(gpu.objects.len(), 1);

        let draw = &gpu.objects[0];
        let normal_matrix = draw.normal_matrix();
        for (index, (position, normal)) in positions.iter().zip(&normals).enumerate() {
            let expected = cpu.mesh[PLATE_VERTICES + AXIS_VERTICES + index];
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
            seconds: 5.0,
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
            speed_mm_s: 40.0,
            flow_mm3_s: 4.0,
            fan_percent: 100.0,
            temperature_c: 210.0,
            role: ToolpathRole::TopSolid,
            layer: 0,
            path: 0,
            kind: MoveKind::Extrude,
        }
    }

    /// The width at a height, over the vertices that sit there: the measurement that says whether
    /// a face is a full-width flat or a taper.
    fn width_at(vertices: &[MeshVertex], z: f32) -> (f32, f32) {
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for vertex in vertices.iter().filter(|v| (v.position[2] - z).abs() < 1e-4) {
            low = low.min(vertex.position[1]);
            high = high.max(vertex.position[1]);
        }
        (low, high)
    }

    #[test]
    fn preview_walls_and_caps_do_not_inherit_the_beds_material() {
        let mut scene = Scene::stage(200.0, 200.0);
        let stage_end = scene.mesh.len();
        assert!(stage_end > 0);
        let path = toolpath_of(vec![straight(
            Vec3::new(10.0, 10.0, 0.2),
            Vec3::new(30.0, 10.0, 0.2),
        )]);
        scene.push_toolpath(&path, 1);
        let (stage, bead) = scene.mesh.split_at(stage_end);
        assert!(stage.iter().all(|v| v.is_toolpath == 0));
        assert_eq!(bead.len(), BEAD_VERTICES + 2 * LID_VERTICES);
        assert!(bead.iter().all(|v| v.is_toolpath == 1));
    }

    #[test]
    fn a_bead_is_a_diamond_whose_normals_make_it_shade_round() {
        // D132 said the section was a rectangle; D135 found the reference's and it is a diamond.
        //
        // The **shape** is four corners on the axes — right, crest, left, foot — which is
        // libvgcode's own `cross_section()` (`v ± 0.5·width·right`, `v ± 0.5·height·up`) and
        // the silhouette its segment shader builds from its table of sign pairs. The crest is a
        // ridge and the foot a V, so two beads side by side leave a valley and two layers leave a
        // groove: that is the "round line" a rectangle cannot draw.
        //
        // The **shading** comes free from the same four corners: each normal points out along its
        // own axis, so a face between two of them interpolates and the bead reads as a tube.
        // The bead runs along X, so its width is spread in Y and `width_at` measures it.
        let toolpath = toolpath_of(vec![straight(
            Vec3::new(0.0, 0.0, 0.2),
            Vec3::new(10.0, 0.0, 0.2),
        )]);
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 1);
        let bead: Vec<MeshVertex> = scene.mesh.clone();
        assert_eq!(
            bead.len(),
            BEAD_VERTICES + 2 * LID_VERTICES,
            "one quad per side of the box, plus a lid at each end of the chain"
        );

        let half = 0.4 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);
        let foot = bead
            .iter()
            .map(|vertex| vertex.position[2])
            .fold(f32::INFINITY, f32::min);
        assert!(
            foot.abs() < 1e-6,
            "a first layer's foot must sit on the bed, not below it or above it: {foot}"
        );
        // The foot is a V: one point, on the bead's axis.
        let (foot_low, foot_high) = width_at(&bead, foot);
        assert!(
            foot_low.abs() < 1e-4 && foot_high.abs() < 1e-4,
            "the foot must come to a point on the axis, or the diamond is a box again: \
             {foot_low}..{foot_high}"
        );
        let crest = bead
            .iter()
            .map(|vertex| vertex.position[2])
            .fold(f32::NEG_INFINITY, f32::max);
        let height = 0.2 + BEAD_CAP_MIN_MM;
        let expected_top = 0.2 - 0.5 * height + 0.5 * height * BEAD_BULGE;
        assert!(
            (crest - expected_top).abs() < 1e-5,
            "the crest clears the layer top by the bulge: {crest} vs {expected_top}"
        );
        let (crest_low, crest_high) = width_at(&bead, crest);
        assert!(
            crest_low.abs() < 1e-4 && crest_high.abs() < 1e-4,
            "the crest must be a ridge on the axis: {crest_low}..{crest_high}"
        );

        // The bead is at its widest at mid height, and only there: that is the line where two
        // neighbours touch and the valley between them opens out either side.
        let mut widest: Vec<f32> = bead
            .iter()
            .filter(|vertex| (vertex.position[1].abs() - half).abs() < 1e-4)
            .map(|vertex| vertex.position[2])
            .collect();
        widest.sort_by(f32::total_cmp);
        widest.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        assert_eq!(
            widest.len(),
            1,
            "the widest points must all sit at one height, not along a band: {widest:?}"
        );
        // The foot is clamped to the bed on the first layer, so the mid is the unclamped one.
        let mid = 0.2 - 0.5 * height;
        assert!(
            (widest[0] - mid).abs() < 1e-4,
            "the widest point must sit on the bead's axis, half a height below the layer top: \
             {} vs {mid}",
            widest[0]
        );

        // And the shading: every corner's normal is the radial direction out from the bead's axis,
        // which on a diamond is its own axis — right, crest, left, foot — and is exactly the
        // reference's normal for the same corner.
        let axis_z = 0.2 - 0.5 * height;
        for vertex in &bead[..BEAD_VERTICES] {
            let offset = Vec3::new(0.0, vertex.position[1], vertex.position[2] - axis_z);
            let radial = offset.normalize_or_zero();
            let normal = Vec3::from(vertex.normal);
            assert!(
                normal.distance(radial) < 1e-3,
                "every corner's normal must point out from the bead's axis: {normal:?} vs {radial:?}"
            );
        }
        let axes: Vec<Vec3> = vec![Vec3::Y, Vec3::Z, -Vec3::Y, -Vec3::Z];
        for axis in axes {
            assert!(
                bead[..BEAD_VERTICES]
                    .iter()
                    .any(|vertex| Vec3::from(vertex.normal).distance(axis) < 1e-3),
                "no corner carries the normal {axis:?}, so the diamond lost a face"
            );
        }
    }

    #[test]
    fn two_layers_meet_ridge_into_v() {
        // A diamond cannot be full width at its own boundary — that is the shape's whole trade —
        // so what has to hold is that the layers still *touch*: the upper foot reaches below the
        // lower crest by a hair (the height carries `BEAD_CAP_MIN_MM` of slack) rather than
        // resting exactly on it, because two faces at the same depth z-fight. What is left between
        // them either side is the groove the reference shows as its layer lines (D135).
        let extents = |z: f32| {
            let toolpath = toolpath_of(vec![straight(
                Vec3::new(0.0, 0.0, z),
                Vec3::new(10.0, 0.0, z),
            )]);
            let mut scene = Scene::default();
            scene.push_toolpath(&toolpath, 1);
            let vertices: Vec<MeshVertex> = scene.mesh.clone();
            let foot = vertices
                .iter()
                .map(|vertex| vertex.position[2])
                .fold(f32::INFINITY, f32::min);
            let top = vertices
                .iter()
                .map(|vertex| vertex.position[2])
                .fold(f32::NEG_INFINITY, f32::max);
            (vertices, foot, top)
        };
        let (below, below_foot, below_top) = extents(0.2);
        let (_, above_foot, _) = extents(0.4);
        assert!(below_foot < below_top, "a bead is taller than its layer");
        assert!(
            above_foot < below_top - 1e-4,
            "the layer above's foot ({above_foot}) must reach into the layer below, whose crest is \
             {below_top}, or the two meet along a plane of no depth"
        );
        assert!(
            above_foot > below_top - 0.02,
            "the overlap is a hair, not a squash: {above_foot} vs {below_top}"
        );
        // The crest the upper foot lands on is a ridge: the two layers touch along a line and part
        // either side of it, which is the groove.
        let half = 0.4 * 0.5 * (1.0 + BEAD_OVERLAP_FRACTION);
        let (low, high) = width_at(&below, below_top);
        assert!(
            low.abs() < 1e-4 && high.abs() < 1e-4,
            "the crest must be a ridge, so the layer above lands on a line: {low}..{high}"
        );
        // ...and the flanks flare out below it, which is the groove the reference draws: a layer of
        // diamonds is not flush, so the width at mid height is the bead's own.
        let (mid_low, mid_high) = width_at(&below, below_top - 0.5 * (0.2 + BEAD_CAP_MIN_MM));
        assert!(
            (mid_low + half).abs() < 1e-3 && (mid_high - half).abs() < 1e-3,
            "the widest points must be a layer's half height below its crest: {mid_low}..{mid_high}"
        );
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
    fn the_axes_are_the_references_triad_and_not_three_long_lines() {
        // Qt draws them as a 24 mm shaft with a 5 mm cone head (`Viewport.qml:976-1010`), so
        // the test asks for the geometry that implies: a vertex at the tip of each axis and a
        // head wider than the shaft around it (D187).
        const { assert!(AXIS_LENGTH_MM > TEST_CUBE_MM * 0.5) };
        let scene = Scene::reference(220.0, 220.0);
        for axis in 0..3 {
            let mut tip = [0.0_f32; 3];
            tip[axis] = AXIS_LENGTH_MM;
            // The triad stands a hair above the plate, so its tips do too.
            tip[2] = if axis == 2 {
                AXIS_LIFT_MM + AXIS_LENGTH_MM
            } else {
                AXIS_LIFT_MM
            };
            assert!(
                scene.mesh.iter().any(|v| v.position == tip),
                "axis {axis} has no vertex at its tip {tip:?}"
            );
            // The head is wider than the shaft: a vertex further from the axis line than the
            // shaft radius, and no further than the head radius. Only the axis' own vertices are
            // weighed: the plate is 220 mm across and would win any such comparison.
            let colour = match axis {
                0 => scene.colors.axis_x,
                1 => scene.colors.axis_y,
                _ => scene.colors.axis_z,
            };
            let mut widest: f32 = 0.0;
            for vertex in scene.mesh.iter().filter(|v| v.color == colour) {
                let mut offset = Vec3::from(vertex.position);
                offset[axis] = 0.0;
                offset[2] = 0.0;
                widest = widest.max(offset.length());
            }
            assert!(
                (AXIS_HEAD_RADIUS_MM - 0.01..=AXIS_HEAD_RADIUS_MM + 0.01).contains(&widest),
                "axis {axis} is {widest} mm wide, not a {AXIS_HEAD_RADIUS_MM} mm head"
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
            // Just above the plate's top face, not on it: a rim line exactly on the surface
            // flickers against it as the camera moves (D191).
            assert_eq!(vertex.position[2], PLATE_TOP_MM + RIM_LIFT_MM);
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
        // Past the plate and the triad: this is about where the placeholder cube sits.
        for vertex in &scene.mesh[PLATE_VERTICES + AXIS_VERTICES..] {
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

                seconds: 0.0,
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
                    kind: MoveKind::Extrude,

                    speed_mm_s: 0.0,
                    flow_mm3_s: 0.0,
                    fan_percent: 0.0,
                    temperature_c: 0.0,
                },
                ToolpathMove {
                    start: Vec3::new(10.0, 20.0, 0.2),
                    end: Vec3::new(20.0, 20.0, 0.2),
                    width_start_mm: 0.8,
                    width_end_mm: 0.8,
                    role: ToolpathRole::Sparse,
                    layer: 0,
                    path: 0,
                    kind: MoveKind::Extrude,

                    speed_mm_s: 0.0,
                    flow_mm3_s: 0.0,
                    fan_percent: 0.0,
                    temperature_c: 0.0,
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
            kind: MoveKind::Extrude,

            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        };
        let layer = ToolpathLayer {
            print_z: 0.2,
            bottom_z: 0.0,
            first_move: 0,
            move_count: 2,

            seconds: 0.0,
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
    fn a_beads_section_is_one_layer_tall_and_lands_on_the_layer_below() {
        // The reason the preview is opaque (D106, D132): the section is exactly its layer tall,
        // plus a micron of slack, so a stack of them has no gap to see through and no overlap to
        // z-fight. The bulge it used to carry was there to close a groove a *tapered* section left;
        // a box leaves none.
        let mut scene = Scene::default();
        let toolpath = Toolpath {
            layers: vec![ToolpathLayer {
                print_z: 0.4,
                bottom_z: 0.2,
                first_move: 0,
                move_count: 1,

                seconds: 0.0,
            }],
            moves: vec![ToolpathMove {
                start: Vec3::new(10.0, 10.0, 0.4),
                end: Vec3::new(20.0, 10.0, 0.4),
                width_start_mm: 0.45,
                width_end_mm: 0.45,
                role: ToolpathRole::OuterWall,
                layer: 0,
                path: 0,
                kind: MoveKind::Extrude,

                speed_mm_s: 0.0,
                flow_mm3_s: 0.0,
                fan_percent: 0.0,
                temperature_c: 0.0,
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
        assert!(
            (low - (mid - rise)).abs() < 1e-5,
            "the foot must clear the layer bottom by the same hair: {low}"
        );
        assert!(
            low <= 0.2 + 1e-4 && high >= 0.4 - 1e-4,
            "the section must span its whole layer, or two layers leave a gap: {low}..{high}"
        );
        assert!(
            ((high - low) - (0.2 + BEAD_CAP_MIN_MM)).abs() < 1e-5,
            "the section is one layer tall plus the micron of slack: {}",
            high - low
        );
        // The four corners carry the four axis normals — the reference's own (`right`, `up`,
        // `-right`, `-up`) — so each face between two of them interpolates and the bead shades
        // as a tube.
        let normals: Vec<Vec3> = scene.mesh.iter().map(|v| Vec3::from(v.normal)).collect();
        for axis in [Vec3::Y, Vec3::Z, -Vec3::Y, -Vec3::Z] {
            assert!(
                normals.iter().any(|normal| normal.distance(axis) < 1e-3),
                "the section is missing its {axis:?} corner, so it is not a diamond"
            );
        }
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
                    kind: MoveKind::Extrude,

                    speed_mm_s: 0.0,
                    flow_mm3_s: 0.0,
                    fan_percent: 0.0,
                    temperature_c: 0.0,
                });
            }
            Toolpath {
                layers: vec![nextlayer_core::ToolpathLayer {
                    print_z: 0.2,
                    bottom_z: 0.0,
                    first_move: 0,
                    move_count: 2,

                    seconds: 0.0,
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
    fn a_short_corner_chord_is_drawn_rather_than_left_as_a_hole() {
        // D133. The plan rounds a bend with one or two chords 0.05–0.1 mm long — one Benchy layer
        // has 27 of them on its outer wall, and OrcaSlicer's own G-code 18 — and this renderer used
        // to skip anything under a quarter of the bead's width. Each skip left a hole through the
        // wall with a flat lid either side, one pair per layer at the aligned seam's corner: the row
        // of teeth up the cabin the owner photographed.
        //
        // The measurement: three beads, the middle one a 0.05 mm chord through a 90° bend, drawn as
        // **one** chain — 4 rings, no lid — so the wall's surface runs through the corner.
        let bend = |start: Vec3, end: Vec3| ToolpathMove {
            start,
            end,
            width_start_mm: 0.4,
            width_end_mm: 0.4,
            role: ToolpathRole::OuterWall,
            layer: 0,
            path: 0,
            kind: MoveKind::Extrude,

            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        };
        let toolpath = toolpath_of(vec![
            bend(Vec3::new(0.0, 0.0, 0.2), Vec3::new(5.0, 0.0, 0.2)),
            bend(Vec3::new(5.0, 0.0, 0.2), Vec3::new(5.05, 0.05, 0.2)),
            bend(Vec3::new(5.05, 0.05, 0.2), Vec3::new(5.05, 5.0, 0.2)),
        ]);
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 1);
        assert_eq!(
            scene.mesh.len(),
            3 * BEAD_VERTICES + 2 * LID_VERTICES,
            "three beads swept as one chain — one lid at each end of it, and none between them, \
             so the corner is material rather than a cap"
        );
    }

    #[test]
    fn the_seams_own_reversal_is_stepped_over_instead_of_capping_the_wall() {
        // D133. HFW closes a perimeter by sending the bead back along itself for 0.02–0.05 mm at the
        // seam (HFW `docs/BUGS.md`, "A perimeter can reverse direction at the seam"). Swept, that
        // reversal is a tooth standing out of the wall; capped, the two ends either side of it are
        // two flat lids 0.02 mm apart. So it is dropped and the chain steps over it.
        let bead = |start: Vec3, end: Vec3| ToolpathMove {
            start,
            end,
            width_start_mm: 0.4,
            width_end_mm: 0.4,
            role: ToolpathRole::OuterWall,
            layer: 0,
            path: 0,
            kind: MoveKind::Extrude,

            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        };
        let toolpath = toolpath_of(vec![
            bead(Vec3::new(0.0, 0.0, 0.2), Vec3::new(5.0, 0.0, 0.2)),
            // the reversal: 0.03 mm back along the wall
            bead(Vec3::new(5.0, 0.0, 0.2), Vec3::new(4.97, 0.0, 0.2)),
            // and on again, 0.03 mm from where the reversal ended
            bead(Vec3::new(4.97, 0.0, 0.2), Vec3::new(9.0, 0.0, 0.2)),
        ]);
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 1);
        assert_eq!(
            scene.mesh.len(),
            2 * BEAD_VERTICES + 2 * LID_VERTICES,
            "the reversal is dropped and the two real beads are one chain: one lid at each end of \
             it, and none across the seam"
        );
        // And the tube spans the whole wall, including the 0.03 mm the reversal covered.
        let xs: Vec<f32> = scene.mesh.iter().map(|v| v.position[0]).collect();
        let high = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (high - 9.0).abs() < 1e-4,
            "the chain must reach the far bead's end, not stop at the seam: {high}"
        );
    }

    #[test]
    fn a_real_reversal_breaks_the_chain_so_a_fill_stroke_can_turn_around() {
        // A fill line that turns back on itself is a bead or more long, and it is material: the chain
        // ends, each stroke gets its own lid, and the two strokes are separate tubes (D133). This is
        // the case the seam rule must not swallow.
        let bead = |start: Vec3, end: Vec3| ToolpathMove {
            start,
            end,
            width_start_mm: 0.4,
            width_end_mm: 0.4,
            role: ToolpathRole::Sparse,
            layer: 0,
            path: 0,
            kind: MoveKind::Extrude,

            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        };
        let toolpath = toolpath_of(vec![
            bead(Vec3::new(0.0, 0.0, 0.2), Vec3::new(10.0, 0.0, 0.2)),
            bead(Vec3::new(10.0, 0.0, 0.2), Vec3::new(0.0, 0.5, 0.2)),
        ]);
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 1);
        assert_eq!(
            scene.mesh.len(),
            2 * BEAD_VERTICES + 4 * LID_VERTICES,
            "two strokes at a real reversal are two chains, so two lids each"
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

                seconds: 0.0,
            }],
            moves: vec![ToolpathMove {
                start: Vec3::ZERO,
                end: Vec3::ZERO,
                width_start_mm: 0.4,
                width_end_mm: 0.4,
                role: ToolpathRole::Solid,
                layer: 0,
                path: 0,
                kind: MoveKind::Extrude,

                speed_mm_s: 0.0,
                flow_mm3_s: 0.0,
                fan_percent: 0.0,
                temperature_c: 0.0,
            }],
        };
        let mut scene = Scene::default();
        scene.push_toolpath(&toolpath, 10);
        assert!(scene.mesh.is_empty());
    }

    #[test]
    fn vertex_structs_match_the_gpu_layout() {
        // The stride is checked with the pipeline; check the individual attributes here.
        assert_eq!(std::mem::offset_of!(MeshVertex, position), 0);
        assert_eq!(std::mem::offset_of!(MeshVertex, normal), 12);
        assert_eq!(std::mem::offset_of!(MeshVertex, color), 24);
        assert_eq!(std::mem::offset_of!(MeshVertex, is_toolpath), 36);
        assert_eq!(std::mem::size_of::<LineVertex>(), 24);
    }

    #[test]
    fn the_range_palette_is_libvgcodes_value_for_value() {
        // libvgcode's DEFAULT_RANGES_COLORS, both ends and a middle bin (D141). A range view in a
        // different palette is a preview of a different application.
        assert_eq!(BAND_PALETTE[0], [0.043, 0.173, 0.478], "bluish");
        assert_eq!(BAND_PALETTE[5], [0.988, 0.976, 0.012]);
        assert_eq!(BAND_PALETTE[10], [0.580, 0.149, 0.086], "reddish");
        assert_eq!(band_color(0.0), BAND_PALETTE[0]);
        assert_eq!(band_color(1.0), BAND_PALETTE[10]);
        // Between two bins the colour is interpolated, which is what makes the ramp a gradient.
        let between = band_color(0.05);
        for axis in 0..3 {
            let want =
                BAND_PALETTE[0][axis] + (BAND_PALETTE[1][axis] - BAND_PALETTE[0][axis]) * 0.5;
            assert!(
                (between[axis] - want).abs() < 1e-6,
                "{between:?} against {want:?} on axis {axis}"
            );
        }
        // Out of range clamps to the ends rather than wrapping.
        assert_eq!(band_color(-1.0), BAND_PALETTE[0]);
        assert_eq!(band_color(2.0), BAND_PALETTE[10]);
    }

    #[test]
    fn a_range_view_colours_each_bead_by_its_own_value() {
        // Two beads on one layer, 0.4 and 0.8 mm wide: in a Line width view they must not be the
        // same colour, or the view says nothing about the widths it is colouring.
        let toolpath = two_beads();
        let scale = BandScale {
            min: 0.4,
            max: 0.8,
            kind: LegendValue::LineWidth,
        };
        let mut scene = Scene::default();
        scene.push_toolpath_view(
            &toolpath,
            &ToolpathView {
                bands: Some(scale),
                ..ToolpathView::default()
            },
        );
        assert!(
            scene
                .mesh
                .iter()
                .any(|vertex| vertex.color == band_color(0.0)),
            "the 0.4 mm bead did not take the ramp's foot"
        );
        assert!(
            scene
                .mesh
                .iter()
                .any(|vertex| vertex.color == band_color(1.0)),
            "the 0.8 mm bead did not take the ramp's head"
        );

        // A feature view still paints the reference's role colours.
        let mut plain = Scene::default();
        plain.push_toolpath_view(&toolpath, &ToolpathView::default());
        assert!(
            plain
                .mesh
                .iter()
                .any(|vertex| vertex.color == role_color(ToolpathRole::Sparse)),
            "the feature view lost its palette"
        );
    }

    #[test]
    fn a_legend_prints_one_row_per_value_it_actually_has() {
        // libvgcode's rule: one value is one row, two are two, many are the palette's eleven.
        let beads = two_beads();
        let widths = BandScale {
            min: 0.4,
            max: 0.8,
            kind: LegendValue::LineWidth,
        };
        assert_eq!(widths.legend_rows(&beads).len(), 2, "two widths, two rows");

        let heights = BandScale {
            min: 0.2,
            max: 0.2,
            kind: LegendValue::Height,
        };
        let rows = heights.legend_rows(&beads);
        assert_eq!(rows.len(), 1, "one layer height is one row");
        assert!((rows[0].0 - 0.2).abs() < 1e-6);

        let wide = toolpath_of(vec![
            ToolpathMove {
                width_start_mm: 0.2,
                width_end_mm: 0.2,
                ..straight(Vec3::new(0.0, 0.0, 0.2), Vec3::new(1.0, 0.0, 0.2))
            },
            ToolpathMove {
                width_start_mm: 0.5,
                width_end_mm: 0.5,
                ..straight(Vec3::new(0.0, 1.0, 0.2), Vec3::new(1.0, 1.0, 0.2))
            },
            ToolpathMove {
                width_start_mm: 0.9,
                width_end_mm: 0.9,
                ..straight(Vec3::new(0.0, 2.0, 0.2), Vec3::new(1.0, 2.0, 0.2))
            },
        ]);
        let measured = BandScale {
            min: 0.2,
            max: 0.9,
            kind: LegendValue::LineWidth,
        };
        assert_eq!(
            measured.legend_rows(&wide).len(),
            11,
            "more than two values, one row per palette colour"
        );
    }

    #[test]
    fn the_writer_s_own_moves_are_drawn_only_when_their_row_is_on() {
        // Travel and wipe are real segments; retract, unretract and seam do not move the nozzle and
        // draw nothing. The row for each counts it instead (D147).
        use nextlayer_core::{MoveKind, ToolpathMove, ToolpathRole};
        let bead = |kind: MoveKind, start: [f32; 3], end: [f32; 3], width: f32| ToolpathMove {
            start: Vec3::from(start),
            end: Vec3::from(end),
            width_start_mm: width,
            width_end_mm: width,
            role: ToolpathRole::OuterWall,
            layer: 0,
            kind,
            path: 0,

            speed_mm_s: 0.0,
            flow_mm3_s: 0.0,
            fan_percent: 0.0,
            temperature_c: 0.0,
        };
        let toolpath = toolpath_of(vec![
            bead(MoveKind::Extrude, [0.0, 0.0, 0.2], [10.0, 0.0, 0.2], 0.45),
            bead(MoveKind::Travel, [10.0, 0.0, 0.2], [10.0, 10.0, 0.2], 0.0),
            bead(MoveKind::Retract, [10.0, 10.0, 0.2], [10.0, 10.0, 0.2], 0.0),
        ]);

        let mut off = Scene::default();
        off.push_toolpath_view(&toolpath, &ToolpathView::default());
        assert!(
            off.lines.is_empty(),
            "a travel move was drawn with its row off"
        );

        // The flag sits at MoveKind::ALL's own index.
        let travel = MoveKind::ALL
            .iter()
            .position(|kind| *kind == MoveKind::Travel)
            .expect("travel is a kind");
        let mut flags = [false; MoveKind::ALL.len()];
        flags[travel] = true;
        let mut on = Scene::default();
        on.push_toolpath_view(
            &toolpath,
            &ToolpathView {
                kinds: &flags,
                ..ToolpathView::default()
            },
        );
        assert_eq!(
            on.lines.len(),
            2,
            "one travel segment is two line vertices, and the retract draws nothing"
        );
        assert!((on.lines[0].position[1] - 0.0).abs() < 1e-4);
        assert!((on.lines[1].position[1] - 10.0).abs() < 1e-4);
    }
}
