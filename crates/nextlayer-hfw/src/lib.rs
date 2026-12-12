// SPDX-License-Identifier: AGPL-3.0-or-later
//! The one place that talks to HFW.
//!
//! HFW is the slicing engine. This crate is a thin adapter: it calls HFW's **Rust**
//! API and converts what comes back into the shapes the rest of the application
//! uses. It never touches `hfw-capi`, never declares `extern "C"`, and never loads
//! a shared library.
//!
//! Two conversions matter and are easy to get wrong:
//!
//! 1. **Units.** HFW stores geometry as integer nanometres (`Coord = i64`,
//!    1 mm = 1 000 000). The renderer works in `f32` millimetres. Every coordinate
//!    passes through `Point3::to_mm()`; nothing takes the raw integers.
//! 2. **Triangles.** HFW's meshes are indexed. The renderer wants flat-shaded
//!    triangles with per-face normals, so a model is expanded to three vertices
//!    per triangle here, once, at load time.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Path, PathBuf};

use crate::slice::mesh_to_hfw;
use hfw_mesh::Mesh;
pub mod import;
pub mod layout;
pub mod library;
pub mod project;
pub mod settings;
pub mod slice;
pub mod text;
pub mod toolpath;

pub use nextlayer_core::ModelMesh;

/// File extensions HFW can open. Checked here so the application can refuse a file
/// with a useful message instead of a parser error.
pub const SUPPORTED_EXTENSIONS: [&str; 3] = ["stl", "3mf", "obj"];

/// Why a model could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    /// The extension is not one HFW reads.
    UnsupportedExtension { path: PathBuf },
    /// HFW refused the file.
    Engine {
        path: PathBuf,
        source: hfw_mesh::MeshError,
    },
    /// The file parsed but holds no triangles.
    NoGeometry { path: PathBuf },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::UnsupportedExtension { path } => write!(
                f,
                "{} is not a model file this application opens (try {})",
                path.display(),
                SUPPORTED_EXTENSIONS.join(", ")
            ),
            LoadError::Engine { path, source } => {
                write!(f, "HFW could not read {}: {source}", path.display())
            }
            LoadError::NoGeometry { path } => {
                write!(f, "{} contains no triangles", path.display())
            }
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Engine { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Loads a model through HFW's mesh importer.
pub fn load_model(path: impl AsRef<Path>) -> Result<ModelMesh, LoadError> {
    let path = path.as_ref();
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !SUPPORTED_EXTENSIONS.contains(&extension.as_str()) {
        return Err(LoadError::UnsupportedExtension {
            path: path.to_path_buf(),
        });
    }

    let mesh = Mesh::load_model(path).map_err(|source| LoadError::Engine {
        path: path.to_path_buf(),
        source,
    })?;
    from_mesh(&mesh).ok_or_else(|| LoadError::NoGeometry {
        path: path.to_path_buf(),
    })
}

/// The two halves a horizontal plane leaves of a mesh, at `z` millimetres in the mesh's own
/// coordinates.
///
/// The cut is HFW's (`Mesh::cut`): each triangle is clipped against the plane and both halves
/// are capped, so a closed part comes back as two closed parts. Empty halves are `None` - a
/// plane under the part leaves nothing below it - and the caller decides what to do about that
/// rather than being handed an empty object.
pub fn cut_at_z(
    mesh: &ModelMesh,
    z_mm: f32,
) -> Result<(Option<ModelMesh>, Option<ModelMesh>), CutError> {
    let hfw = mesh_to_hfw(mesh).map_err(CutError::Mesh)?;
    let plane = hfw_mesh::cut::CutPlane::through([0.0, 0.0, 1.0], [0.0, 0.0, f64::from(z_mm)])
        .map_err(CutError::Mesh)?;
    let cut = hfw.cut(plane).map_err(CutError::Mesh)?;
    Ok((from_mesh(&cut.below), from_mesh(&cut.above)))
}

/// Why a cut did nothing: the engine's own reason, or a plane that leaves one piece.
#[derive(Debug)]
pub enum CutError {
    Mesh(hfw_mesh::MeshError),
}

impl std::fmt::Display for CutError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CutError::Mesh(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for CutError {}

/// Converts an HFW mesh into flat-shaded millimetre triangles.
///
/// Returns `None` for an empty mesh.
pub fn from_mesh(mesh: &Mesh) -> Option<ModelMesh> {
    if mesh.triangle_count() == 0 || mesh.vertex_count() == 0 {
        return None;
    }

    let mut positions = Vec::with_capacity(mesh.triangle_count() * 3);
    let mut normals = Vec::with_capacity(mesh.triangle_count() * 3);

    for triangle in mesh.triangles() {
        let corners = triangle
            .0
            .map(|index| mesh.vertices()[index as usize].to_mm());
        // Flat shading: one normal for the whole face, from the triangle's winding.
        let normal = face_normal(corners);
        for corner in corners {
            positions.push([corner[0] as f32, corner[1] as f32, corner[2] as f32]);
            normals.push(normal);
        }
    }

    let (min_mm, max_mm) = bounds(&positions);
    Some(ModelMesh {
        positions,
        normals,
        min_mm,
        max_mm,
    })
}

/// Unit normal of a triangle in millimetres. Zero for a degenerate triangle.
fn face_normal(corners: [[f64; 3]; 3]) -> [f32; 3] {
    let a = corners[0];
    let b = corners[1];
    let c = corners[2];
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cross = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    let length = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    if length <= f64::EPSILON {
        [0.0, 0.0, 1.0]
    } else {
        [
            (cross[0] / length) as f32,
            (cross[1] / length) as f32,
            (cross[2] / length) as f32,
        ]
    }
}

/// Axis-aligned bounds of a position list.
fn bounds(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for position in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(position[axis]);
            max[axis] = max[axis].max(position[axis]);
        }
    }
    (min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A throwaway directory that removes itself, so the tests need no dev-dependency.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock before the epoch")
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("nextlayer-{label}-{}-{nanos}", std::process::id()));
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

    /// A 20 mm cube on the bed, as an ASCII STL, in a fresh temp directory.
    fn write_cube() -> (TempDir, PathBuf) {
        let dir = TempDir::new("hfw");
        let path = dir.path().join("cube.stl");
        let corners: [[f64; 3]; 8] = [
            [0.0, 0.0, 0.0],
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
        writeln!(file, "solid cube").unwrap();
        for quad in quads {
            for triangle in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                writeln!(file, " facet normal 0 0 0").unwrap();
                writeln!(file, "  outer loop").unwrap();
                for index in triangle {
                    let c = corners[index];
                    writeln!(file, "   vertex {} {} {}", c[0], c[1], c[2]).unwrap();
                }
                writeln!(file, "  endloop").unwrap();
                writeln!(file, " endfacet").unwrap();
            }
        }
        writeln!(file, "endsolid cube").unwrap();
        (dir, path)
    }

    #[test]
    fn a_real_stl_loads_through_hfw_in_millimetres() {
        let (_dir, path) = write_cube();
        let model = load_model(&path).expect("cube should load");

        assert_eq!(model.triangle_count(), 12);
        assert_eq!(model.positions.len(), 36, "three vertices per triangle");

        // The unit conversion is the thing under test: HFW holds nanometres, and a
        // missed conversion would show up as 20_000_000 here.
        assert_eq!(model.min_mm, [0.0, 0.0, 0.0]);
        assert_eq!(model.max_mm, [20.0, 20.0, 20.0]);
        assert!((model.height_mm() - 20.0).abs() < 1e-4);
    }

    #[test]
    fn every_triangle_carries_an_outward_unit_normal() {
        let (_dir, path) = write_cube();
        let model = load_model(&path).unwrap();

        for triangle in 0..model.triangle_count() {
            let normal = model.normals[triangle * 3];
            let length =
                (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            assert!((length - 1.0).abs() < 1e-4, "normal {triangle} is not unit");

            // The cube spans 0..20 mm, so its centre is (10, 10, 10): an outward
            // normal points away from it.
            let corner = model.positions[triangle * 3];
            let outward = [corner[0] - 10.0, corner[1] - 10.0, corner[2] - 10.0];
            assert!(
                normal[0] * outward[0] + normal[1] * outward[1] + normal[2] * outward[2] > 0.0,
                "triangle {triangle} has an inward normal"
            );
        }
    }

    #[test]
    fn a_non_model_extension_is_refused_with_a_readable_message() {
        let dir = TempDir::new("hfw");
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "not a model").unwrap();

        let error = load_model(&path).unwrap_err();
        assert!(matches!(error, LoadError::UnsupportedExtension { .. }));
        assert!(error.to_string().contains("not a model file"));
        assert!(error.to_string().contains("stl"));
    }

    #[test]
    fn a_missing_file_reports_the_path_and_the_engine_error() {
        let dir = TempDir::new("hfw");
        let path = dir.path().join("ghost.stl");

        let error = load_model(&path).unwrap_err();
        assert!(matches!(error, LoadError::Engine { .. }));
        let message = error.to_string();
        assert!(message.contains("ghost.stl"), "message was {message}");
    }

    #[test]
    fn a_degenerate_triangle_still_gets_a_usable_normal() {
        let normal = face_normal([[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]]);
        assert_eq!(normal, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn bounds_of_nothing_are_empty_rather_than_wrong() {
        let (min, max) = bounds(&[]);
        assert!(min[0].is_infinite() && max[0].is_infinite());
    }
}

#[cfg(test)]
mod cut_tests {
    use super::*;

    /// A closed box, 10 mm a side, sitting on z = 0.
    fn cube() -> ModelMesh {
        let mut positions = Vec::new();
        let corners = [
            [0.0_f32, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 0.0, 10.0],
            [10.0, 0.0, 10.0],
            [10.0, 10.0, 10.0],
            [0.0, 10.0, 10.0],
        ];
        let faces = [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        for face in faces {
            for index in face {
                positions.push(corners[index]);
            }
        }
        let (min_mm, max_mm) = ([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        ModelMesh {
            normals: vec![[0.0, 0.0, 1.0]; positions.len()],
            positions,
            min_mm,
            max_mm,
        }
    }

    #[test]
    fn a_cut_through_the_middle_leaves_two_closed_halves() {
        let (below, above) = cut_at_z(&cube(), 5.0).expect("the cube should cut");
        let below = below.expect("the lower half exists");
        let above = above.expect("the upper half exists");
        assert!(
            (below.max_mm[2] - 5.0).abs() < 0.01,
            "the lower half ends at the plane: {:?}",
            below.max_mm
        );
        assert!(
            (above.min_mm[2] - 5.0).abs() < 0.01,
            "the upper half starts at the plane: {:?}",
            above.min_mm
        );
        // Capped: each half is a closed box, so its surface has to be more than the open
        // shell the cut removed - the cap adds the missing face.
        assert!(
            below.triangle_count() > 10 && above.triangle_count() > 10,
            "a capped half has a lid: {} and {}",
            below.triangle_count(),
            above.triangle_count()
        );
    }

    #[test]
    fn a_plane_below_the_part_leaves_nothing_to_keep() {
        let (below, above) = cut_at_z(&cube(), -5.0).expect("the plane misses the part");
        assert!(below.is_none(), "nothing is below a plane under the part");
        assert!(above.is_some(), "the whole part is above it");
    }
}
