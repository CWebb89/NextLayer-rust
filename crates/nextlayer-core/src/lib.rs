// SPDX-License-Identifier: AGPL-3.0-or-later
//! Application document state.
//!
//! This crate owns what the user is working on: which objects are on the plate,
//! where each one sits, what is selected, and the undo history. It knows nothing
//! about GPUI, wgpu or the screen.
//!
//! The rule that shapes the whole crate: an object has **one** placement. The
//! renderer draws that placement, picking uses it, the numeric fields edit it and
//! (Stage 5) HFW will slice it. There is never a display transform beside a
//! slicing transform.

#![forbid(unsafe_code)]

pub mod bed;
pub mod document;
pub mod mesh;
pub mod orient;
pub mod paint;
pub mod placement;
pub mod toolpath;

pub use bed::Bed;
pub use document::{
    Command, Document, ForeignReason, ForeignSetting, LoadedObject, LoadedPlate, Object, ObjectId,
    ObjectSettings, Plate, PlateId,
};
pub use mesh::ModelMesh;
pub use placement::{Axis, Placement};
pub use toolpath::{LegendValue, MoveKind, Toolpath, ToolpathLayer, ToolpathMove, ToolpathRole};
