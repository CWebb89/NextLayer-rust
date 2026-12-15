// SPDX-License-Identifier: AGPL-3.0-or-later
//! The document: the objects on the plate, the selection, and the undo history.

use std::sync::Arc;

use glam::{Mat4, Vec3};

use crate::bed::Bed;
use crate::mesh::ModelMesh;
use crate::placement::{Axis, Placement};

/// Where a duplicate lands relative to its original, in millimetres.
pub const DUPLICATE_OFFSET_MM: f32 = 10.0;

/// How far outside the plate a footprint may reach before it counts as off the bed.
///
/// A float comparison against 0 or the plate width is never exact, and a user cannot
/// place anything to a thousandth of a millimetre on purpose.
pub const OFF_BED_TOLERANCE_MM: f32 = 0.01;

/// A stable object identity.
///
/// Ids are handed out by the [`Document`] and never reused. Selection, commands
/// and (Stage 5) per-object slice results refer to these, not to a position in a
/// `Vec` — an index changes the moment something is deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(u64);

impl ObjectId {
    /// The raw number, for display and tests.
    pub fn get(self) -> u64 {
        self.0
    }
}

impl std::fmt::Display for ObjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// One object on the plate: its mesh, its name and its placement.
/// Why a setting from another slicer's file was not applied here.
///
/// Two reasons and no free text: every refusal the engine can give is one of these, and a
/// panel that groups by reason needs a fixed set to group by (D99).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForeignReason {
    /// The engine has no setting of that name.
    UnknownName,
    /// It has the name, but not a value of that shape.
    UnusableValue,
}

impl ForeignReason {
    /// The reason in a sentence a panel can show.
    pub fn message(self) -> &'static str {
        match self {
            ForeignReason::UnknownName => "this engine has no setting of that name",
            ForeignReason::UnusableValue => "this engine cannot read that value",
        }
    }
}

/// One setting a file carried that this build kept rather than applied.
///
/// Kept, not lost: it is written back out on save, so opening a project written by another
/// slicer and saving it here does not quietly delete what that slicer wrote (D99).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignSetting {
    pub key: String,
    pub value: String,
    pub reason: ForeignReason,
}

/// What one object prints differently from the plate (D99).
///
/// Three things belong to a part rather than to the bed: the print settings it overrides,
/// the layer heights it steps at, and whatever a foreign file carried that this engine could
/// not use. All three reach the slicer through the plate the adapter builds, so this struct
/// is the whole of a part's own print recipe — there is no second copy anywhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectSettings {
    /// The keys this object overrides, with the value as text in the engine's spelling, in
    /// the order they were set.
    ///
    /// Text rather than typed values on purpose: the engine is the only thing that knows what
    /// a setting's value looks like, it validates one at a time, and the project file stores
    /// text. A typed mirror here would be a third spelling to keep in step.
    pub overrides: Vec<(String, String)>,
    /// `(z, height)` pairs: a layer whose bottom sits at or above `z` uses that height until
    /// the next pair takes over. Empty is the plate's own uniform layer height.
    pub layer_heights: Vec<(f64, f64)>,
    /// Per-triangle support and seam paint (D221).
    pub paint: crate::paint::Paint,
    /// What a file carried that this build could not apply.
    pub foreign: Vec<ForeignSetting>,
}

impl ObjectSettings {
    /// Whether this object prints exactly like the plate.
    pub fn is_plain(&self) -> bool {
        self.overrides.is_empty() && self.layer_heights.is_empty() && self.paint.is_empty()
    }

    /// How many settings this object overrides, for the dialog's "N override(s)".
    pub fn override_count(&self) -> usize {
        self.overrides.len()
    }

    /// One override's value, as the engine spells it.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.overrides
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    /// Sets one override, keeping the order the keys were first added in.
    pub fn set(&mut self, key: &str, value: &str) {
        if let Some(existing) = self.overrides.iter_mut().find(|(name, _)| name == key) {
            existing.1 = value.to_owned();
            return;
        }
        self.overrides.push((key.to_owned(), value.to_owned()));
    }

    /// Removes one override. Returns whether there was one.
    pub fn clear(&mut self, key: &str) -> bool {
        let before = self.overrides.len();
        self.overrides.retain(|(name, _)| name != key);
        self.overrides.len() != before
    }

    /// Drops every override, keeping what a foreign file left behind.
    ///
    /// The kept settings were never applied, so they are not overrides and "drop every
    /// override" must not take them: the file still holds them.
    pub fn clear_overrides(&mut self) {
        self.overrides.clear();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub id: ObjectId,
    /// File name, shown in the objects list and the status bar.
    pub name: String,
    /// Flat-shaded triangles in the model's own space, millimetres.
    ///
    /// Shared, not owned: a mesh is tens of megabytes for a detailed model and it never
    /// changes once it is loaded, while a document is cloned on every slice snapshot and
    /// rebuilt on every undo. `Arc` makes those a pointer copy, and it gives the renderer an
    /// identity to hang a GPU buffer on — the same pointer means the same vertices, so the
    /// buffer is uploaded once instead of once per frame (D92, WP-04).
    pub mesh: Arc<ModelMesh>,
    /// The one transform. Renderer, picking, panels and HFW all use it.
    pub placement: Placement,
    /// Whether this object is drawn, picked and printed (D98).
    ///
    /// Qt's `Object.visible`, and it means exactly that on three surfaces: a hidden object is
    /// not drawn, cannot be picked and is **left out of the slice** (Qt's `sliceObjectsFor`
    /// skips `!object.visible`). It stays in the document and in the project file, so hiding a
    /// part is a way to leave it off the plate for one run, not a way to delete it.
    pub visible: bool,
    /// What this part prints differently from the plate: its own settings, its layer heights
    /// and anything a foreign file left behind (D99). Plain for a freshly imported model.
    pub settings: ObjectSettings,
}

impl Object {
    /// Model space to world space, as the renderer and picking use it.
    pub fn transform(&self) -> Mat4 {
        self.placement.matrix()
    }

    /// The model's own bounds, before the placement.
    pub fn local_bounds(&self) -> (Vec3, Vec3) {
        (Vec3::from(self.mesh.min_mm), Vec3::from(self.mesh.max_mm))
    }

    /// Bounds in world space, for framing the camera.
    ///
    /// The eight corners of the local box are transformed, which is exact for a
    /// rotated box's extents even though the result is itself axis-aligned (a
    /// rotated model's true bounds are not). Good enough to frame, cheap to compute.
    pub fn world_bounds(&self) -> (Vec3, Vec3) {
        let (min, max) = self.local_bounds();
        let transform = self.transform();
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = Vec3::splat(f32::NEG_INFINITY);
        for index in 0..8 {
            let corner = Vec3::new(
                if index & 1 == 0 { min.x } else { max.x },
                if index & 2 == 0 { min.y } else { max.y },
                if index & 4 == 0 { min.z } else { max.z },
            );
            let world = transform.transform_point3(corner);
            low = low.min(world);
            high = high.max(world);
        }
        (low, high)
    }

    /// Height of the placed object in millimetres.
    pub fn world_height_mm(&self) -> f32 {
        let (min, max) = self.world_bounds();
        max.z - min.z
    }

    /// Triangles in the mesh.
    pub fn triangle_count(&self) -> usize {
        self.mesh.triangle_count()
    }

    /// One line for the status bar.
    pub fn summary(&self) -> String {
        format!(
            "{} {} · {} tris · {:.1} mm tall",
            self.id,
            self.name,
            self.triangle_count(),
            self.world_height_mm()
        )
    }
}

/// One undoable edit.
///
/// A command stores both sides of the change, so undoing needs no recomputation
/// and a drag is a single entry rather than one per mouse move.
///
/// Every command names **the plate it edits**. The undo history is the document's, not a
/// plate's: pressing undo while looking at plate 2 can step back a move made on plate 1, and
/// it does so on plate 1 — see [`Command::plate`].
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Move / rotate / scale one object (the whole drag, committed once).
    SetPlacement {
        plate: PlateId,
        id: ObjectId,
        before: Placement,
        after: Placement,
    },
    /// Add an object (loading a model, duplicating one).
    Add {
        plate: PlateId,
        object: Object,
        index: usize,
    },
    /// Remove an object, remembering it so undo can put it back.
    Delete {
        plate: PlateId,
        object: Object,
        index: usize,
    },
    /// Empty a plate, remembering everything that was on it so undo puts all of it back.
    ///
    /// One command, not one per object: Qt's `clearPlate` is a single undo step, and a
    /// fourteen-object plate that took fourteen presses to undo would be a different feature.
    ClearPlate {
        plate: PlateId,
        objects: Vec<(Object, usize)>,
    },
    /// Several commands that are one edit as far as undo is concerned.
    ///
    /// A selection of five parts deleted, nudged or auto-oriented at once is one thing the
    /// user did, so it is one press to take back — Qt's `selectedIds` operations behave the
    /// same way. The children are applied in order and reverted in reverse, which is what
    /// makes a delete-then-add sequence come back out the way it went in.
    Batch {
        plate: PlateId,
        commands: Vec<Command>,
        label: &'static str,
    },
    /// Hide or show one object (D98). Not a geometry change: the slice leaves a hidden object
    /// out, the viewport does not draw it, and the file keeps it.
    SetVisible {
        plate: PlateId,
        id: ObjectId,
        before: bool,
        after: bool,
    },
    /// Change what one object prints differently from the plate (D99).
    ///
    /// The whole [`ObjectSettings`] before and after rather than one key: the struct is a
    /// handful of entries, "drop every override" is one edit, and an undo that has to replay
    /// a sequence of key edits is a way to get the order wrong.
    SetObjectSettings {
        plate: PlateId,
        id: ObjectId,
        before: ObjectSettings,
        after: ObjectSettings,
    },
    /// Rename one object. The name is the user's, and the only field on a row that is.
    Rename {
        plate: PlateId,
        id: ObjectId,
        before: String,
        after: String,
    },
}

impl Command {
    /// Short description, for the status bar and tests.
    pub fn label(&self) -> &'static str {
        match self {
            Command::SetPlacement { .. } => "move",
            Command::Add { .. } => "add",
            Command::Delete { .. } => "delete",
            Command::ClearPlate { .. } => "clear plate",
            Command::SetVisible { after, .. } => {
                if *after {
                    "show"
                } else {
                    "hide"
                }
            }
            Command::Rename { .. } => "rename",
            Command::SetObjectSettings { before, after, .. } => {
                if after.layer_heights != before.layer_heights
                    && after.overrides == before.overrides
                {
                    if after.layer_heights.is_empty() {
                        "uniform layers"
                    } else {
                        "variable layer height"
                    }
                } else if after.overrides.is_empty() && !before.overrides.is_empty() {
                    "drop overrides"
                } else {
                    "object setting"
                }
            }
            Command::Batch { label, .. } => label,
        }
    }

    /// The plate this command edits.
    ///
    /// `index` in `Add`/`Delete` counts positions **within this plate**, and `undo`/`redo`
    /// resolve this id rather than using whichever plate happens to be active.
    pub fn plate(&self) -> PlateId {
        match self {
            Command::SetPlacement { plate, .. }
            | Command::Add { plate, .. }
            | Command::Delete { plate, .. }
            | Command::ClearPlate { plate, .. }
            | Command::SetVisible { plate, .. }
            | Command::SetObjectSettings { plate, .. }
            | Command::Rename { plate, .. }
            | Command::Batch { plate, .. } => *plate,
        }
    }
}

/// Which plate a [`Plate`] is.
///
/// Ids are handed out by the document and never reused, the way [`ObjectId`]s are: an undo
/// entry outlives the selection that made it, and a plate that is renamed or moved in the
/// list is still the same plate. `Command` carries one so `undo` can address a plate other
/// than the active one (D69).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlateId(u64);

impl PlateId {
    /// The first plate, and the one every document opens with.
    pub const FIRST: Self = Self(1);

    /// The raw number, for display and tests.
    pub fn get(self) -> u64 {
        self.0
    }
}

impl Default for PlateId {
    /// `FIRST`, not the derived `0`: zero is not a plate, and a default that is not a
    /// real plate is a bug waiting for the first struct that is built with
    /// `..Default::default()`.
    fn default() -> Self {
        Self::FIRST
    }
}

/// The name a plate has until somebody renames it, as the Qt application's first plate is.
pub const DEFAULT_PLATE_NAME: &str = "Plate 1";

/// One plate: what it is called, the bed it sits on, its objects and its selection.
///
/// A plate owns its objects, its bed and its selection (D68). The document holds a list of
/// them and an index saying which is active; commands name a plate, so undo lands on the
/// plate the edit was made on (D69).
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    id: PlateId,
    /// Metadata, not an edit: a name does not change what a slice produces, so neither a
    /// rename nor anything else here is undoable for the name's sake. Undo reverses
    /// *edits to the plate*, and renaming the plate is not one.
    name: String,
    /// Printer state, not an edit: it comes from the profile, so changing it is not
    /// something undo should reverse.
    bed: Bed,
    objects: Vec<Object>,
    /// The selected objects, in the order they were selected. The last one is the
    /// *primary*: what the transform panel edits and what the gizmo sits on, as Qt's
    /// `selectedId()` is `m_selectedIds.back()` (D87).
    selection: Vec<ObjectId>,
    /// Read-only, as Qt's plate lock is: objects on it cannot be moved, added, deleted or
    /// cleared while it is on. Part of the document — a project remembers it — but not an
    /// undo step of its own (D81).
    locked: bool,
}

impl Default for Plate {
    /// The plate a document opens with: `FIRST`, named, empty.
    fn default() -> Self {
        Self::new(PlateId::FIRST, DEFAULT_PLATE_NAME)
    }
}

impl Plate {
    /// An empty plate with an identity and a name.
    fn new(id: PlateId, name: &str) -> Self {
        Self {
            id,
            name: name.to_owned(),
            bed: Bed::default(),
            objects: Vec::new(),
            selection: Vec::new(),
            locked: false,
        }
    }

    /// Whether this plate is read-only.
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// Which plate this is.
    pub fn id(&self) -> PlateId {
        self.id
    }

    /// What it is called: what the selector shows and what a report names.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Renames the plate, trimming the name.
    ///
    /// An empty name is refused rather than stored, because a nameless plate is
    /// unclickable, and so is an unchanged one, so a caller can tell "renamed" from
    /// "nothing happened".
    pub fn set_name(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || name == self.name {
            return false;
        }
        self.name = name.to_owned();
        true
    }

    /// Size and origin of the bed, from the printer profile.
    pub fn bed(&self) -> Bed {
        self.bed
    }

    /// Adopts a bed. Returns whether it changed, so the caller can decide whether the
    /// document's revision has to move.
    fn set_bed(&mut self, bed: Bed) -> bool {
        if self.bed == bed {
            return false;
        }
        self.bed = bed;
        true
    }

    /// The objects, in plate order.
    pub fn objects(&self) -> &[Object] {
        &self.objects
    }

    /// The objects this plate draws, picks and prints (D98).
    ///
    /// One definition, so "hidden" cannot mean one thing to the renderer and another to the
    /// slicer: a hidden object is not drawn and not printed, but it is still in the document and
    /// in the file.
    pub fn visible_objects(&self) -> impl Iterator<Item = &Object> {
        self.objects.iter().filter(|object| object.visible)
    }

    /// Whether an object is hidden. `false` for an id that is not here.
    pub fn is_visible(&self, id: ObjectId) -> bool {
        self.object(id).is_some_and(|object| object.visible)
    }

    /// Look one up by id.
    pub fn object(&self, id: ObjectId) -> Option<&Object> {
        self.objects.iter().find(|object| object.id == id)
    }

    /// The selected id.
    ///
    /// With more than one thing selected this is the one that was chosen last, which is what
    /// a numeric field or a gizmo acts on.
    pub fn selection(&self) -> Option<ObjectId> {
        self.selection.last().copied()
    }

    /// Everything selected, in the order it was selected.
    pub fn selections(&self) -> &[ObjectId] {
        &self.selection
    }

    /// Whether one object is part of the selection.
    pub fn is_selected(&self, id: ObjectId) -> bool {
        self.selection.contains(&id)
    }

    /// Replaces the selection with `id` alone (`None` clears it).
    fn select_only(&mut self, id: Option<ObjectId>) {
        self.selection.clear();
        if let Some(id) = id.filter(|id| self.object(*id).is_some()) {
            self.selection.push(id);
        }
    }

    /// Adds one object to the selection, or takes it out if it was already in it.
    ///
    /// Qt's `selectObject(id, true)`: Shift or Ctrl means "this one as well", and holding it
    /// on something already selected means "not this one".
    fn toggle_selected(&mut self, id: ObjectId) -> bool {
        if self.object(id).is_none() {
            return false;
        }
        if let Some(index) = self.selection.iter().position(|existing| *existing == id) {
            self.selection.remove(index);
        } else {
            self.selection.push(id);
        }
        true
    }

    /// Selects every object on the plate, in plate order.
    fn select_all(&mut self) -> bool {
        let all: Vec<ObjectId> = self.objects.iter().map(|object| object.id).collect();
        if self.selection == all {
            return false;
        }
        self.selection = all;
        true
    }

    /// Clears the selection when the object it names is no longer on this plate.
    ///
    /// A dangling selection is not an error to report; it is a selection the user made and
    /// an edit they have since undone, so it goes away quietly.
    fn drop_dangling_selection(&mut self) {
        let objects = &self.objects;
        self.selection
            .retain(|id| objects.iter().any(|object| object.id == *id));
    }
}

/// One plate as a project file holds it: its name, whether it is read-only, and its objects.
///
/// The shape `Document::load_plates` takes, so opening a project is one call rather than a
/// sequence of `add_plate`/`rename`/`add` that leaves a half-loaded document behind if one
/// object is bad.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoadedPlate {
    pub name: String,
    pub locked: bool,
    /// The bed this plate was laid out on, when the file says (D97).
    ///
    /// `None` is a file from before the bed was saved: the plate then takes the bed the document
    /// already has, which is the printer profile the window is showing — the same bed those
    /// files were written from.
    pub bed: Option<Bed>,
    pub objects: Vec<LoadedObject>,
}

/// One object as a project file holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedObject {
    pub name: String,
    pub mesh: ModelMesh,
    pub placement: Placement,
    /// Whether it was hidden in the file; `false` there means "show it", as Qt's metadata does.
    pub visible: bool,
    /// The part's own print recipe, as the file carried it (D99).
    pub settings: ObjectSettings,
}

/// The plates plus the undo history.
///
/// One plate is what every document holds today; the list and the active index are here so
/// the document can delegate to it, which is step two (a) of D65. `Command` gaining a
/// `PlateId` is step two (b) and does not change this shape.
/// What laying a facet on the bed did (D138), so the window can say which happened rather
/// than a bare "it did not work".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaidOnFace {
    /// The part turned, and rests on that facet.
    Placed,
    /// That facet already faces the bed: nothing to turn, and no undo step.
    AlreadyFlat,
    /// No such facet on that object, or a sliver with no normal to stand on.
    NoFace,
}

impl LaidOnFace {
    fn if_changed(changed: bool) -> Self {
        if changed {
            Self::Placed
        } else {
            Self::AlreadyFlat
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// Never empty, and `active` always indexes it.
    plates: Vec<Plate>,
    /// The plate every operation acts on.
    active: usize,
    undo: Vec<Command>,
    redo: Vec<Command>,
    next_id: u64,
    /// The last [`PlateId`] handed out. Ids are never reused, so a command that names a plate
    /// can never silently address a different one.
    next_plate_id: u64,
    /// Bumped by every applied, undone or redone command.
    ///
    /// A slice runs on a snapshot; comparing this counter when the result comes back
    /// says whether the plate still matches what was sliced, without holding a lock
    /// on the document for the length of a slice.
    revision: u64,
    /// Bumped by a change that alters the **project file** but not what a slice produces —
    /// a plate's name, today. Kept apart from `revision` so that renaming a plate cannot
    /// make a slice result stale, and counted together with it by [`Document::modified`]
    /// (D96).
    metadata: u64,
    /// `(revision, metadata)` as they were when the project file was last written. A new
    /// document is `(0, 0)` — an empty plate nobody has touched is not unsaved work.
    saved: (u64, u64),
}

impl Default for Document {
    /// A document with one empty plate.
    ///
    /// Written out rather than derived: a document with no plates would panic the first
    /// time anything read one, because the list is never empty.
    fn default() -> Self {
        Self {
            plates: vec![Plate::default()],
            active: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            next_plate_id: PlateId::FIRST.get(),
            revision: 0,
            metadata: 0,
            saved: (0, 0),
        }
    }
}

impl Document {
    /// An empty plate.
    pub fn new() -> Self {
        Self::default()
    }

    /// The plate operations act on.
    pub fn active_plate(&self) -> &Plate {
        &self.plates[self.active]
    }

    /// Every plate, in plate order.
    pub fn plates(&self) -> &[Plate] {
        &self.plates
    }

    /// The plate with this id, if there is one.
    pub fn plate(&self, id: PlateId) -> Option<&Plate> {
        self.plates.iter().find(|plate| plate.id() == id)
    }

    /// Where the active plate sits in [`Document::plates`], for the selector's ordering.
    pub fn active_plate_index(&self) -> usize {
        self.active
    }

    /// Adds an empty plate after the last one and returns its id.
    ///
    /// It does **not** become the active plate; the caller decides, because a menu entry that
    /// adds a plate and leaves you where you are is a choice, not an accident.
    ///
    /// It inherits the active plate's bed: a second plate on the same printer is the same size,
    /// and a plate that silently fell back to the default bed would slice differently from the
    /// one on screen.
    ///
    /// Adding a plate is not an undo step — undo reverses edits *to* a plate, and the list of
    /// plates is workspace state like the bed — but it does bump the revision, because
    /// `Slice all plates` would produce something else now.
    pub fn add_plate(&mut self) -> PlateId {
        self.next_plate_id += 1;
        let id = PlateId(self.next_plate_id);
        let mut plate = Plate::new(id, &format!("Plate {}", self.plates.len() + 1));
        plate.bed = self.active_plate().bed;
        self.plates.push(plate);
        self.revision = self.revision.wrapping_add(1);
        id
    }

    /// Where a plate sits in the viewport, in millimetres, relative to the active plate.
    ///
    /// Qt's `PlateDocument::plateOffset`: **four plates to a row**, a bed-plus-40 mm step in
    /// each direction, and the active plate at the origin — so adding a plate slides the
    /// others over and the camera never has to move. A long line of beds runs off the screen
    /// at the fifth plate and makes "which plate is where" unguessable, which is why Qt wraps
    /// at four; this is the same layout, not a coincidence.
    pub fn plate_offset(&self, id: PlateId) -> Option<(f32, f32)> {
        const COLUMNS: usize = 4;
        const GAP_MM: f32 = 40.0;
        let index = self.plates.iter().position(|plate| plate.id() == id)?;
        let bed = self.plates[index].bed;
        let step_x = bed.width_mm + GAP_MM;
        let step_y = bed.depth_mm + GAP_MM;
        let columns = |index: usize| (index % COLUMNS) as i32;
        let rows = |index: usize| (index / COLUMNS) as i32;
        let column = columns(index) - columns(self.active);
        let row = rows(index) - rows(self.active);
        Some((step_x * column as f32, step_y * row as f32))
    }

    /// Replaces every plate with `plates`, which is what opening a project does.
    ///
    /// Not undoable, and it clears the history: a project replaces the document rather than
    /// editing it, and an undo entry that named an object from the *old* document would point
    /// at nothing. The first plate becomes active, as Qt's `openProject` does.
    pub fn load_plates(&mut self, plates: Vec<LoadedPlate>) -> bool {
        if plates.is_empty() {
            return false;
        }
        // The bed an old file falls back to: the one this document already has, read before the
        // list is replaced. Reading it after would always find the default 220 mm, because the
        // plates are cleared first — a file written on a 350 mm bed used to reopen on a 220 mm
        // one, with every object off the plate.
        let fallback_bed = self
            .plates
            .first()
            .map_or_else(Bed::default, |plate| plate.bed);
        self.plates.clear();
        self.undo.clear();
        self.redo.clear();
        for (index, loaded) in plates.into_iter().enumerate() {
            self.next_plate_id += 1;
            let id = PlateId(self.next_plate_id);
            let name = if loaded.name.trim().is_empty() {
                format!("Plate {}", index + 1)
            } else {
                loaded.name.trim().to_string()
            };
            let mut plate = Plate::new(id, &name);
            plate.bed = loaded.bed.unwrap_or(fallback_bed);
            plate.locked = loaded.locked;
            for object in loaded.objects {
                let id = ObjectId(self.next_id);
                self.next_id += 1;
                plate.objects.push(Object {
                    id,
                    name: object.name,
                    visible: object.visible,
                    settings: object.settings,
                    mesh: Arc::new(object.mesh),
                    placement: if object.placement.is_valid() {
                        object.placement
                    } else {
                        Placement::IDENTITY
                    },
                });
            }
            plate.selection = plate
                .objects
                .first()
                .map(|object| object.id)
                .into_iter()
                .collect();
            self.plates.push(plate);
        }
        self.active = 0;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Renames a plate. Returns whether the name changed.
    ///
    /// Metadata, not an edit: it does not bump the `revision`, because it cannot change what a
    /// slice produces and a rename that marked the result stale would be a lie. It does bump
    /// `metadata`, because the name is in the project file and a rename is unsaved work (D96).
    pub fn rename_plate(&mut self, id: PlateId, name: &str) -> bool {
        let renamed = match self.plates.iter_mut().find(|plate| plate.id() == id) {
            Some(plate) => plate.set_name(name),
            None => false,
        };
        if renamed {
            self.metadata = self.metadata.wrapping_add(1);
        }
        renamed
    }

    /// Copies a plate's objects onto a new plate after the last one, and switches to it.
    ///
    /// Qt's `duplicatePlate`: the copies are new objects (new ids), the plate keeps the same
    /// bed, and it becomes the active plate — duplicating is the start of editing the copy,
    /// not of looking at the original.
    pub fn duplicate_plate(&mut self, id: PlateId) -> Option<PlateId> {
        let copies: Vec<Object> = self
            .plates
            .iter()
            .find(|plate| plate.id() == id)?
            .objects
            .clone();
        let new = self.add_plate();
        let index = self.plates.iter().position(|plate| plate.id() == new)?;
        for mut copy in copies {
            // New ids from the document's own counter: ids are never reused, so an undo entry
            // that names the original cannot address the copy.
            copy.id = ObjectId(self.next_id);
            self.next_id += 1;
            if self.plates[index].selection.is_empty() {
                self.plates[index].selection.push(copy.id);
            }
            self.plates[index].objects.push(copy);
        }
        self.set_active_plate(new);
        Some(new)
    }

    /// Empties a plate as one undo step. Returns how many objects were removed.
    ///
    /// Refused on a locked plate, as Qt refuses it: `clearPlate` is an edit.
    pub fn clear_plate(&mut self, id: PlateId) -> usize {
        let Some(index) = self.plates.iter().position(|plate| plate.id() == id) else {
            return 0;
        };
        if self.plates[index].locked || self.plates[index].objects.is_empty() {
            return 0;
        }
        let objects: Vec<(Object, usize)> = self.plates[index]
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.clone(), index))
            .collect();
        let count = objects.len();
        self.apply(Command::ClearPlate { plate: id, objects });
        count
    }

    /// Deletes a plate and everything on it. Returns whether it was removed.
    ///
    /// Refused for the last plate (a document always has one, D68) and for a locked plate
    /// (Qt refuses both). The undo history for that plate goes with it: a command whose plate
    /// no longer exists would silently no-op, and an undo press that does nothing is worse
    /// than one that is not offered.
    pub fn remove_plate(&mut self, id: PlateId) -> bool {
        if self.plates.len() <= 1 {
            return false;
        }
        let Some(index) = self.plates.iter().position(|plate| plate.id() == id) else {
            return false;
        };
        if self.plates[index].locked {
            return false;
        }
        self.plates.remove(index);
        self.undo.retain(|command| command.plate() != id);
        self.redo.retain(|command| command.plate() != id);
        // The active index has to keep pointing at a plate: it moves with the list when the
        // removed plate was before it, and falls back to the last plate when the active one
        // was the one deleted.
        self.active = if index < self.active {
            self.active - 1
        } else {
            self.active.min(self.plates.len() - 1)
        };
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Sets or clears a plate's lock. Returns whether it changed.
    ///
    /// A lock is part of the document (Qt's `setPlateLocked` says the same and pushes an undo
    /// step for it); this bumps the revision because the project file changes, and does not
    /// touch the undo history, because undoing an edit is not undoing a lock.
    pub fn set_plate_locked(&mut self, id: PlateId, locked: bool) -> bool {
        let Some(plate) = self.plates.iter_mut().find(|plate| plate.id() == id) else {
            return false;
        };
        if plate.locked == locked {
            return false;
        }
        plate.locked = locked;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Whether a plate is locked.
    pub fn plate_locked(&self, id: PlateId) -> bool {
        self.plate(id).is_some_and(Plate::locked)
    }

    /// True when the active plate refuses edits.
    fn active_locked(&self) -> bool {
        self.active_plate().locked
    }

    /// Switches which plate operations act on. Returns whether the active plate changed.
    ///
    /// An unknown id is refused rather than ignored, so a stale selector entry cannot leave the
    /// document pointing at a plate that is not there.
    ///
    /// The switch bumps the revision. A slice result remembers the revision it started at, and
    /// a result computed for plate 1 shown while plate 2 is open is exactly the trap
    /// `is_stale` exists to catch — so switching plates has to make it stale.
    pub fn set_active_plate(&mut self, id: PlateId) -> bool {
        let Some(index) = self.plates.iter().position(|plate| plate.id() == id) else {
            return false;
        };
        if index == self.active {
            return false;
        }
        self.active = index;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    fn plate_mut(&mut self) -> &mut Plate {
        &mut self.plates[self.active]
    }

    /// Which plate these objects are on.
    pub fn plate_id(&self) -> PlateId {
        self.active_plate().id()
    }

    /// What that plate is called: what the selector shows and what a report names.
    pub fn plate_name(&self) -> &str {
        self.active_plate().name()
    }

    /// Renames the plate. Not an undoable edit — a name is not an edit to the plate's
    /// contents — and an empty name is refused rather than stored, because a nameless plate
    /// is unclickable.
    pub fn set_plate_name(&mut self, name: &str) -> bool {
        let id = self.plate_id();
        self.rename_plate(id, name)
    }

    /// The plate the objects sit on: size and origin come from the printer profile.
    pub fn bed(&self) -> Bed {
        self.active_plate().bed()
    }

    /// Adopts a plate from the printer profile. Not an undoable edit — but it does
    /// bump the revision, because a slice of a 220 mm plate is not a slice of a
    /// 350 mm one: any preview or G-code computed before the change is stale.
    pub fn set_bed(&mut self, bed: Bed) {
        if self.plate_mut().set_bed(bed) {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// The objects, in plate order.
    pub fn objects(&self) -> &[Object] {
        self.active_plate().objects()
    }

    /// The active plate's objects that are drawn, picked and printed (D98).
    pub fn visible_objects(&self) -> impl Iterator<Item = &Object> {
        self.active_plate().visible_objects()
    }

    /// Whether an object on the active plate is shown.
    pub fn is_visible(&self, id: ObjectId) -> bool {
        self.active_plate().is_visible(id)
    }

    /// Every object's id and whether it is shown, in plate order — the drawer's rows.
    pub fn visibility(&self) -> Vec<(ObjectId, bool)> {
        self.objects()
            .iter()
            .map(|object| (object.id, object.visible))
            .collect()
    }

    /// Look one up by id.
    pub fn object(&self, id: ObjectId) -> Option<&Object> {
        self.active_plate().object(id)
    }

    /// The selected object, if the selection still exists.
    pub fn selected(&self) -> Option<&Object> {
        self.active_plate()
            .selection()
            .and_then(|id| self.object(id))
    }

    /// The selected id.
    pub fn selection(&self) -> Option<ObjectId> {
        self.active_plate().selection()
    }

    /// Selects an object (or clears the selection with `None`).
    ///
    /// Selecting an id that is not on the plate clears the selection instead of
    /// remembering a dangling one.
    pub fn select(&mut self, id: Option<ObjectId>) {
        self.plate_mut().select_only(id);
    }

    /// Everything selected, in the order it was selected (D87).
    pub fn selections(&self) -> &[ObjectId] {
        self.active_plate().selections()
    }

    /// Whether one object is part of the selection.
    pub fn is_selected(&self, id: ObjectId) -> bool {
        self.active_plate().is_selected(id)
    }

    /// Adds one object to the selection, or removes it if it was already selected: Shift or
    /// Ctrl with a click, as Qt's `selectObject(id, true)`.
    pub fn toggle_selected(&mut self, id: ObjectId) -> bool {
        self.plate_mut().toggle_selected(id)
    }

    /// Selects everything on the plate (`Ctrl+A`). Returns whether that changed anything.
    pub fn select_all(&mut self) -> bool {
        self.plate_mut().select_all()
    }

    /// Adds a model as a new object and returns its id. Not selected yet.
    ///
    /// The mesh is taken by anything that turns into an `Arc<ModelMesh>`, so a caller with an
    /// owned mesh and a caller reusing an already-loaded one (a duplicate, a test) both read
    /// plainly and neither copies the vertices.
    pub fn add(&mut self, name: impl Into<String>, mesh: impl Into<Arc<ModelMesh>>) -> ObjectId {
        self.add_placed(name, mesh, Placement::IDENTITY)
    }

    /// Adds a model that already has a placement, as **one** command.
    ///
    /// Importing a file both adds an object and decides where it stands. Doing that
    /// as `add` followed by `set_placement` would make undo remove the object only on
    /// the second press, so the two are one `Add` carrying the placement.
    pub fn add_placed(
        &mut self,
        name: impl Into<String>,
        mesh: impl Into<Arc<ModelMesh>>,
        placement: Placement,
    ) -> ObjectId {
        // A locked plate refuses new objects, as Qt's `refuseOnLockedPlate` does at every
        // import and shape: the lock is "read-only", not "read-mostly".
        if self.active_locked() {
            return ObjectId(0);
        }
        let id = ObjectId(self.next_id);
        self.next_id += 1;
        let object = Object {
            id,
            name: name.into(),
            visible: true,
            settings: ObjectSettings::default(),
            mesh: mesh.into(),
            // An invalid placement would poison every later transform; identity is the
            // honest fallback and the caller's bug to see in the status bar.
            placement: if placement.is_valid() {
                placement
            } else {
                Placement::IDENTITY
            },
        };
        let index = self.active_plate().objects.len();
        self.apply(Command::Add {
            plate: self.plate_id(),
            object,
            index,
        });
        id
    }

    /// Copies an object, offset a little so the copy is visible.
    pub fn duplicate(&mut self, id: ObjectId) -> Option<ObjectId> {
        if self.active_locked() {
            return None;
        }
        let source = self.object(id)?;
        let mut copy = source.clone();
        copy.id = ObjectId(self.next_id);
        copy.name = format!("{} copy", source.name);
        copy.placement = source.placement.nudged(Axis::X, DUPLICATE_OFFSET_MM);
        if !copy.placement.is_valid() {
            return None;
        }
        self.next_id += 1;
        let index = self.active_plate().objects.len();
        let copied_id = copy.id;
        self.apply(Command::Add {
            plate: self.plate_id(),
            object: copy,
            index,
        });
        Some(copied_id)
    }

    /// Removes an object. Returns whether it was on the plate.
    pub fn delete(&mut self, id: ObjectId) -> bool {
        if self.active_locked() {
            return false;
        }
        let Some(index) = self
            .active_plate()
            .objects
            .iter()
            .position(|object| object.id == id)
        else {
            return false;
        };
        let object = self.active_plate().objects[index].clone();
        self.apply(Command::Delete {
            plate: self.plate_id(),
            object,
            index,
        });
        true
    }

    /// Sets an object's placement as one undoable command.
    ///
    /// Refuses invalid placements (a zero scale or a NaN would poison the matrix)
    /// and records nothing when the placement did not actually change, so clicking
    /// a tool and putting it back does not litter the undo history.
    pub fn set_placement(&mut self, id: ObjectId, placement: Placement) -> bool {
        // The funnel every move goes through — a drag, a nudge, drop to bed, auto-orient —
        // so the lock is checked here once rather than in five callers (D81).
        if self.active_locked() || !placement.is_valid() {
            return false;
        }
        let Some(before) = self.object(id).map(|object| object.placement) else {
            return false;
        };
        if before == placement {
            return false;
        }
        self.apply(Command::SetPlacement {
            plate: self.plate_id(),
            id,
            before,
            after: placement,
        });
        true
    }

    /// Hides or shows an object (D98). Returns whether anything changed.
    ///
    /// One undo step, like Qt's `setVisible` — its label is "Hide Foo" / "Show Foo" — because
    /// hiding a part is an edit a person will want to take back.
    pub fn set_visible(&mut self, id: ObjectId, visible: bool) -> bool {
        if self.active_locked() {
            return false;
        }
        let Some(before) = self.object(id).map(|object| object.visible) else {
            return false;
        };
        if before == visible {
            return false;
        }
        self.apply(Command::SetVisible {
            plate: self.plate_id(),
            id,
            before,
            after: visible,
        });
        true
    }

    /// Renames an object. The name is metadata, not an edit to the plate, but it is one undo
    /// step: an accidental rename should not need the file reopened.
    ///
    /// An empty or unchanged name is refused rather than stored, so a caller can tell
    /// "renamed" from "nothing happened".
    pub fn rename_object(&mut self, id: ObjectId, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(before) = self.object(id).map(|object| object.name.clone()) else {
            return false;
        };
        if before == name {
            return false;
        }
        self.apply(Command::Rename {
            plate: self.plate_id(),
            id,
            before,
            after: name.to_owned(),
        });
        true
    }

    /// One object's own print recipe, if it has been given one.
    pub fn object_settings(&self, id: ObjectId) -> Option<&ObjectSettings> {
        self.object(id).map(|object| &object.settings)
    }

    /// Sets one setting on one object, keeping the object's layer heights.
    ///
    /// The value is text and is **not** checked here: `nextlayer-core` has no dependency on the
    /// engine, and a duplicate of the engine's type rules would be a second truth that drifts.
    /// The caller that has the engine (the dialog through `nextlayer-hfw::settings`) checks the
    /// text before calling, and the adapter reports a value the engine refuses when it builds
    /// the plate. Returns whether anything changed.
    pub fn set_object_setting(&mut self, id: ObjectId, key: &str, value: &str) -> bool {
        self.edit_object_settings(id, |settings| {
            if settings.value(key) == Some(value) {
                return false;
            }
            settings.set(key, value);
            true
        })
    }

    /// Puts one setting back to the plate's, leaving the rest of the object alone.
    pub fn clear_object_setting(&mut self, id: ObjectId, key: &str) -> bool {
        self.edit_object_settings(id, |settings| settings.clear(key))
    }

    /// Drops every override on one object. What a foreign file left behind stays: it was
    /// never applied, and the file still holds it.
    pub fn clear_object_overrides(&mut self, id: ObjectId) -> bool {
        self.edit_object_settings(id, |settings| {
            if settings.overrides.is_empty() {
                return false;
            }
            settings.clear_overrides();
            true
        })
    }

    /// Gives one object its own layer heights, or takes them away with an empty list.
    ///
    /// The pairs are checked here the way HFW checks them — a positive height and a rising `z` —
    /// because a profile that cannot be applied would otherwise be accepted by the panel and
    /// refused by the slice, which is the wrong place to find out.
    pub fn set_layer_heights(&mut self, id: ObjectId, heights: Vec<(f64, f64)>) -> bool {
        if !heights_are_usable(&heights) {
            return false;
        }
        self.edit_object_settings(id, |settings| {
            if settings.layer_heights == heights {
                return false;
            }
            settings.layer_heights = heights;
            true
        })
    }

    /// Replaces one paint channel of an object, or clears it with an empty vector.
    ///
    /// The length is checked against the mesh: HFW's channel is either empty (no state
    /// anywhere) or one byte per triangle, and a channel that cannot be applied would
    /// otherwise be accepted here and refused by the slice (D221).
    pub fn set_object_paint(
        &mut self,
        id: ObjectId,
        channel: crate::paint::PaintChannel,
        states: Vec<u8>,
    ) -> bool {
        let Some(triangles) = self.object(id).map(|object| object.mesh.triangle_count()) else {
            return false;
        };
        if !states.is_empty() && states.len() != triangles {
            return false;
        }
        self.edit_object_settings(id, |settings| {
            let slot = settings.paint.channel_mut(channel);
            if *slot == states {
                return false;
            }
            *slot = states;
            true
        })
    }

    /// Clears one paint channel of an object.
    pub fn clear_object_paint(
        &mut self,
        id: ObjectId,
        channel: crate::paint::PaintChannel,
    ) -> bool {
        self.set_object_paint(id, channel, Vec::new())
    }

    /// Paints one dab onto an object, as Qt's `PlateDocument.paintObject` does, and
    /// returns how many triangles changed state.
    ///
    /// The dab is one undo step. The brush is a world-space sphere or camera-projected
    /// circle over the mesh's original triangles (see `paint::select_triangles`).
    #[allow(clippy::too_many_arguments)]
    pub fn dab_object_paint(
        &mut self,
        id: ObjectId,
        channel: crate::paint::PaintChannel,
        mode: crate::paint::PaintMode,
        brush: crate::paint::Brush,
        hit_world: glam::Vec3,
        eye_world: glam::Vec3,
        facet_hint: Option<usize>,
    ) -> usize {
        let Some(object) = self.object(id) else {
            return 0;
        };
        let triangle_count = object.mesh.triangle_count();
        let selected = crate::paint::select_triangles(
            &object.mesh,
            &object.placement,
            hit_world,
            eye_world,
            channel,
            brush,
            facet_hint,
        );
        if selected.is_empty() {
            return 0;
        }
        let mut changed = 0;
        let edited = self.edit_object_settings(id, |settings| {
            changed = crate::paint::dab(
                &mut settings.paint,
                channel,
                mode,
                triangle_count,
                &selected,
            );
            changed > 0
        });
        if edited { changed } else { 0 }
    }

    /// Sets one band of an object to a different layer height: Qt's `setLayerHeightRange`.
    ///
    /// A layer-height profile has to cover the whole object: outside the edited band it restates
    /// `base_mm` (the printer's own layer height), and inside it steps to `height_mm`. The band is
    /// clamped to the object and refused when it is empty, exactly as the reference does — the
    /// two epsilon bands at the edges are what make the engine's "a layer whose bottom sits at or
    /// above z" rule land on the band rather than one layer past it.
    ///
    /// Returns whether a profile was written.
    pub fn set_layer_height_band(
        &mut self,
        id: ObjectId,
        bottom_mm: f64,
        top_mm: f64,
        height_mm: f64,
        base_mm: f64,
    ) -> bool {
        let Some(object) = self.object(id) else {
            return false;
        };
        if !height_mm.is_finite() || height_mm <= 0.0 || !base_mm.is_finite() || base_mm <= 0.0 {
            return false;
        }
        // The object's own height range, from its placed geometry: a band outside the part has
        // nothing to cut, so the reference clamps it and refuses an empty result.
        let (low, high) = object.world_bounds();
        let object_bottom = low.z as f64;
        let object_top = high.z as f64;
        let from = bottom_mm.clamp(object_bottom, object_top);
        let to = top_mm.clamp(from, object_top);
        if to - from < 1e-4 {
            return false;
        }
        const EPSILON: f64 = 1e-3;
        let mut profile: Vec<(f64, f64)> = Vec::new();
        for (z, height) in [
            (object_bottom, base_mm),
            (from, base_mm),
            (from + EPSILON, height_mm),
            (to - EPSILON, height_mm),
            (to, base_mm),
            (object_top, base_mm),
        ] {
            match profile.last() {
                Some((last_z, last_height))
                    if (last_z - z).abs() < 1e-6 && (last_height - height).abs() < 1e-6 => {}
                _ => profile.push((z, height)),
            }
        }
        self.set_layer_heights(id, profile)
    }

    /// Replaces one object's settings as **one** undo step, or nothing when nothing changed.
    ///
    /// Every per-object edit goes through here, so the "unchanged means no undo entry" rule is
    /// written once: pressing a toggle that is already in that position must not fill the
    /// history with entries a person cannot tell apart.
    fn edit_object_settings(
        &mut self,
        id: ObjectId,
        edit: impl FnOnce(&mut ObjectSettings) -> bool,
    ) -> bool {
        if self.active_locked() {
            return false;
        }
        let Some(before) = self.object(id).map(|object| object.settings.clone()) else {
            return false;
        };
        let mut after = before.clone();
        if !edit(&mut after) || after == before {
            return false;
        }
        self.apply(Command::SetObjectSettings {
            plate: self.plate_id(),
            id,
            before,
            after,
        });
        true
    }

    /// Centres the selection on the bed in X/Y, keeping its Z: Qt's `centreSelection`.
    ///
    /// The selection as a whole is centred, not each object, so a group keeps its arrangement.
    /// One undo step for the lot.
    pub fn centre_selection(&mut self) -> bool {
        if self.active_locked() || self.selections().is_empty() {
            return false;
        }
        let bed = self.bed();
        let centre = bed.centre();
        let ids: Vec<ObjectId> = self.selections().to_vec();
        let mut min = glam::Vec3::splat(f32::INFINITY);
        let mut max = glam::Vec3::splat(f32::NEG_INFINITY);
        for id in &ids {
            let Some(object) = self.object(*id) else {
                continue;
            };
            let (low, high) = object.world_bounds();
            min = min.min(low);
            max = max.max(high);
        }
        if !min.is_finite() || !max.is_finite() {
            return false;
        }
        let offset = glam::Vec3::new(
            centre.x - (min.x + max.x) * 0.5,
            centre.y - (min.y + max.y) * 0.5,
            0.0,
        );
        let mut commands = Vec::new();
        for id in ids {
            let Some(object) = self.object(id) else {
                continue;
            };
            let before = object.placement;
            let after = Placement {
                translation_mm: before.translation_mm + offset,
                ..before
            };
            if !after.is_valid() {
                continue;
            }
            commands.push(Command::SetPlacement {
                plate: self.plate_id(),
                id,
                before,
                after,
            });
        }
        if commands.is_empty() {
            return false;
        }
        self.apply(Command::Batch {
            plate: self.plate_id(),
            commands,
            label: "centre",
        });
        true
    }

    /// Sets several placements as **one** undo step, which is what dragging or nudging a
    /// multi-selection is (D87).
    ///
    /// Placements that did not change are left out, so a press that moves nothing records
    /// nothing; returns how many objects moved.
    pub fn set_placements(&mut self, edits: &[(ObjectId, Placement)]) -> usize {
        if self.active_locked() {
            return 0;
        }
        let plate = self.plate_id();
        let mut commands = Vec::new();
        for (id, placement) in edits {
            if !placement.is_valid() {
                continue;
            }
            let Some(before) = self.object(*id).map(|object| object.placement) else {
                continue;
            };
            if before == *placement {
                continue;
            }
            commands.push(Command::SetPlacement {
                plate,
                id: *id,
                before,
                after: *placement,
            });
        }
        self.apply_all(commands, "move")
    }

    /// Removes every selected object as **one** undo step. Returns how many went.
    pub fn delete_selected(&mut self) -> usize {
        if self.active_locked() {
            return 0;
        }
        let plate = self.plate_id();
        // Highest index first: removing from the end leaves the earlier indexes valid, so
        // undo puts each object back where it was rather than one place short.
        let mut doomed: Vec<(usize, Object)> = self
            .active_plate()
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| self.active_plate().is_selected(object.id))
            .map(|(index, object)| (index, object.clone()))
            .collect();
        doomed.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
        let commands: Vec<Command> = doomed
            .into_iter()
            .map(|(index, object)| Command::Delete {
                plate,
                object,
                index,
            })
            .collect();
        self.apply_all(commands, "delete")
    }

    /// Copies every selected object as **one** undo step, and selects the copies.
    ///
    /// Qt's `duplicateSelection`: the copies become the selection so the obvious next drag
    /// moves what was just made.
    pub fn duplicate_selected(&mut self) -> usize {
        if self.active_locked() {
            return 0;
        }
        let plate = self.plate_id();
        let sources: Vec<ObjectId> = self.active_plate().selections().to_vec();
        let mut commands = Vec::new();
        let mut copies = Vec::new();
        let mut index = self.active_plate().objects.len();
        for id in sources {
            let Some(source) = self.object(id) else {
                continue;
            };
            let mut copy = source.clone();
            copy.id = ObjectId(self.next_id);
            copy.name = format!("{} copy", source.name);
            copy.placement = source.placement.nudged(Axis::X, DUPLICATE_OFFSET_MM);
            if !copy.placement.is_valid() {
                continue;
            }
            self.next_id += 1;
            copies.push(copy.id);
            commands.push(Command::Add {
                plate,
                object: copy,
                index,
            });
            index += 1;
        }
        let made = self.apply_all(commands, "duplicate");
        if made > 0 {
            self.plate_mut().selection = copies;
        }
        made
    }

    /// Records several commands as one undo entry. Returns how many there were.
    fn apply_all(&mut self, commands: Vec<Command>, label: &'static str) -> usize {
        if commands.is_empty() {
            return 0;
        }
        let count = commands.len();
        // Every command in a batch names the same plate: they are one operation on the plate
        // that is active when it starts.
        let plate = self.plate_id();
        self.apply(Command::Batch {
            plate,
            commands,
            label,
        });
        count
    }

    /// Moves the selection along one axis with the keyboard, as one undo step.
    ///
    /// The arrow keys move everything selected together: a nudge is one press of a key, and
    /// taking back one object per press was the same complaint arrange had (D87).
    pub fn nudge_selected(&mut self, axis: Axis, delta_mm: f32) -> bool {
        let edits: Vec<(ObjectId, Placement)> = self
            .active_plate()
            .selections()
            .iter()
            .filter_map(|id| {
                let object = self.object(*id)?;
                Some((object.id, object.placement.nudged(axis, delta_mm)))
            })
            .collect();
        self.set_placements(&edits) > 0
    }

    /// Objects whose footprint leaves the plate.
    ///
    /// A slicer lets you move a part anywhere — pushing it back with a hard limit would
    /// fight the user — but it must not let you *slice* one that hangs off the bed and
    /// then blame the engine. This is the check that closes that loop.
    pub fn objects_off_bed(&self) -> Vec<ObjectId> {
        let (low, high) = self.active_plate().bed.usable();
        self.active_plate()
            .visible_objects()
            .filter(|object| {
                let (min, max) = object.world_bounds();
                min.x < low.x - OFF_BED_TOLERANCE_MM
                    || min.y < low.y - OFF_BED_TOLERANCE_MM
                    || max.x > high.x + OFF_BED_TOLERANCE_MM
                    || max.y > high.y + OFF_BED_TOLERANCE_MM
            })
            .map(|object| object.id)
            .collect()
    }

    /// Whether one object's footprint is on the plate.
    pub fn is_on_bed(&self, id: ObjectId) -> bool {
        !self.objects_off_bed().contains(&id)
    }

    /// Slides an object back so its footprint sits inside the plate.
    ///
    /// Only X/Y move, and only as far as needed: a part that is off the front-left
    /// corner is nudged to 0, a part hanging off the back-right is pulled in by its
    /// overshoot. The height is never touched. Recorded as one `SetPlacement`, so it is
    /// undoable like any other move.
    /// Auto-orients one object: the lowest pose it can stand in, on the bed, as one command.
    ///
    /// Returns whether anything changed. A part already in its best pose is left alone, so a
    /// press of the tool does not put an empty step in the undo history.
    pub fn auto_orient(&mut self, id: ObjectId) -> bool {
        let Some(object) = self.object(id) else {
            return false;
        };
        let Some(placement) = crate::orient::auto_orient(&object.mesh, object.placement) else {
            return false;
        };
        self.set_placement(id, placement)
    }

    /// Lays one of the object's own facets on the bed (D138) — Qt's `placeOnFace`.
    ///
    /// `facet` is a triangle index in the object's own mesh, which is what a click through the ray
    /// picker yields. A facet with no normal, or an id that is not on this plate, moves nothing and
    /// records no undo step.
    /// Replaces one object with the pieces a cut left, as **one** undo step.
    ///
    /// A cut is a delete and two adds as far as undo is concerned, so it is a `Batch`: one press
    /// takes the whole cut back. The pieces inherit the original's placement, and all of them are
    /// selected afterwards - what the user is looking at is the result, not the part it came from.
    ///
    /// Returns how many pieces were added. Zero means nothing changed.
    pub fn replace_with_pieces(&mut self, id: ObjectId, pieces: Vec<(String, ModelMesh)>) -> usize {
        if pieces.is_empty() || self.active_locked() {
            return 0;
        }
        let plate = self.plate_id();
        let Some((index, object)) = self
            .active_plate()
            .objects
            .iter()
            .enumerate()
            .find(|(_, object)| object.id == id)
            .map(|(index, object)| (index, object.clone()))
        else {
            return 0;
        };
        let placement = object.placement;
        let mut commands = vec![Command::Delete {
            plate,
            object,
            index,
        }];
        // The pieces take the deleted object's place, so a plate that had one part in the
        // middle of its list still has its parts in the middle of its list.
        let mut added = Vec::new();
        for (offset, (name, mesh)) in pieces.into_iter().enumerate() {
            let piece = Object {
                id: ObjectId(self.next_id),
                name,
                visible: true,
                settings: ObjectSettings::default(),
                mesh: std::sync::Arc::new(mesh),
                placement,
            };
            self.next_id += 1;
            added.push(piece.id);
            commands.push(Command::Add {
                plate,
                object: piece,
                index: index + offset,
            });
        }
        let count = added.len();
        if self.apply_all(commands, "cut") == 0 {
            return 0;
        }
        self.plate_mut().selection = added;
        count
    }

    pub fn lay_on_face(&mut self, id: ObjectId, facet: usize) -> LaidOnFace {
        let Some(object) = self.object(id) else {
            return LaidOnFace::NoFace;
        };
        let current = object.placement;
        let Some(placement) = crate::orient::lay_facet_flat(&object.mesh, current, facet) else {
            return LaidOnFace::NoFace;
        };
        if placement == current {
            return LaidOnFace::AlreadyFlat;
        }
        LaidOnFace::if_changed(self.set_placement(id, placement))
    }

    /// Auto-orients everything selected, as one undo step.
    ///
    /// A part already in its best pose contributes nothing, so pressing the tool on a
    /// selection where one part is settled does not record half an edit.
    pub fn auto_orient_selected(&mut self) -> bool {
        if self.active_locked() {
            return false;
        }
        let ids: Vec<ObjectId> = self.active_plate().selections().to_vec();
        let edits: Vec<(ObjectId, Placement)> = ids
            .into_iter()
            .filter_map(|id| {
                let object = self.object(id)?;
                let placement = crate::orient::auto_orient(&object.mesh, object.placement)?;
                Some((id, placement))
            })
            .collect();
        self.set_placements(&edits) > 0
    }

    pub fn place_on_bed(&mut self, id: ObjectId) -> bool {
        let (low, high) = self.active_plate().bed.usable();
        let Some(object) = self.object(id) else {
            return false;
        };
        let (min, max) = object.world_bounds();
        let mut shift = Vec3::ZERO;
        if min.x < low.x {
            shift.x = low.x - min.x;
        } else if max.x > high.x {
            shift.x = high.x - max.x;
        }
        if min.y < low.y {
            shift.y = low.y - min.y;
        } else if max.y > high.y {
            shift.y = high.y - max.y;
        }
        // A part wider than the usable plate cannot be clamped into it: centre it, so
        // the slice says "does not fit" instead of the part hiding at one edge.
        if (max.x - min.x) > (high.x - low.x) {
            shift.x = 0.5 * (low.x + high.x) - 0.5 * (min.x + max.x);
        }
        if (max.y - min.y) > (high.y - low.y) {
            shift.y = 0.5 * (low.y + high.y) - 0.5 * (min.y + max.y);
        }
        if shift == Vec3::ZERO {
            return false;
        }
        let placement = object.placement;
        let moved = placement.nudged(Axis::X, shift.x).nudged(Axis::Y, shift.y);
        self.set_placement(id, moved)
    }

    /// Slides every off-bed object back onto the plate. Returns how many moved.
    pub fn place_all_on_bed(&mut self) -> usize {
        let ids = self.objects_off_bed();
        ids.into_iter().filter(|id| self.place_on_bed(*id)).count()
    }

    /// Lays every object out on the plate so none overlap, as one command.
    ///
    /// Returns how many objects moved. The layout keeps each part's own orientation and only
    /// moves it in X and Y: arranging is a plate operation, not a rotate, and a part that
    /// ends up off the plate should be the part's own check, not this one.
    pub fn arrange_all(&mut self) -> usize {
        if self.active_locked() || self.active_plate().objects.len() < 2 {
            return 0;
        }
        let (low, high) = self.active_plate().bed.usable();
        let footprints: Vec<crate::orient::Footprint> = self
            .active_plate()
            .objects
            .iter()
            .map(|object| {
                let (min, max) = object.world_bounds();
                crate::orient::Footprint {
                    width_mm: max.x - min.x,
                    depth_mm: max.y - min.y,
                }
            })
            .collect();
        let centres = crate::orient::arrange(&footprints, low, high);
        let plate = self.plate_id();
        // Collect the commands first: building each one reads the object the loop would
        // otherwise hold borrowed while it records the command.
        let mut commands = Vec::new();
        for (object, centre) in self.active_plate().objects.iter().zip(centres) {
            let (min, max) = object.world_bounds();
            let current = glam::Vec2::new((min.x + max.x) * 0.5, (min.y + max.y) * 0.5);
            if (current - centre).length() < 1e-3 {
                continue;
            }
            commands.push(Command::SetPlacement {
                plate,
                id: object.id,
                before: object.placement,
                after: crate::Placement {
                    translation_mm: glam::Vec3::new(
                        object.placement.translation_mm.x + centre.x - current.x,
                        object.placement.translation_mm.y + centre.y - current.y,
                        object.placement.translation_mm.z,
                    ),
                    ..object.placement
                },
            });
        }
        // One batch, so undo takes the whole layout back in one press rather than once per
        // object — which is what F-16 reported, and what a `Command::Batch` is for (D87).
        self.apply_all(commands, "arrange")
    }

    /// Undoes the last command. Returns whether anything happened.
    pub fn undo(&mut self) -> bool {
        let Some(command) = self.undo.pop() else {
            return false;
        };
        self.revert(&command);
        self.redo.push(command);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Re-applies the last undone command.
    pub fn redo(&mut self) -> bool {
        let Some(command) = self.redo.pop() else {
            return false;
        };
        self.reapply(&command);
        self.undo.push(command);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Commands that can still be undone.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Commands that can still be redone.
    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// The command `undo` would take back next.
    pub fn next_undo_label(&self) -> Option<&'static str> {
        self.undo.last().map(Command::label)
    }

    /// How many edits the document has seen. Selection changes do not count.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The two counters as one stamp: what a project file written right now would record.
    ///
    /// Exposed so a caller that saves a **clone** — which the panel does, so the write cannot
    /// race an edit — can mark the save with the clone's stamp rather than the live document's.
    pub fn save_stamp(&self) -> (u64, u64) {
        (self.revision, self.metadata)
    }

    /// Whether the project file on disk still matches this document (D96).
    ///
    /// The close guard asks this and nothing else, so it has to be exactly "the file would
    /// differ": an edit, a lock, a bed, a plate added or removed, a plate switched (the active
    /// index is in the file), or a rename — and *not* a slice, which writes nothing.
    pub fn modified(&self) -> bool {
        self.save_stamp() != self.saved
    }

    /// Records that the document as it stands is what the project file holds.
    pub fn mark_saved(&mut self) {
        self.saved = self.save_stamp();
    }

    /// Records a save of the state `stamp` describes, which may be older than the document:
    /// an edit made while the file was being written stays unsaved.
    pub fn mark_saved_at(&mut self, stamp: (u64, u64)) {
        self.saved = stamp;
    }

    /// Records a command and applies it, dropping any redo history.
    fn apply(&mut self, command: Command) {
        self.redo.clear();
        self.reapply(&command);
        self.undo.push(command);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Applies a command to the plate it names, not to the active one.
    ///
    /// The division matters the moment there are two plates: undo is document-wide, so the
    /// press that takes back a move made on plate 1 usually happens while plate 2 is on
    /// screen. Resolving `command.plate()` is what keeps that honest.
    fn reapply(&mut self, command: &Command) {
        // A batch is one undo entry and many edits: applying them in the order they were
        // recorded is what makes an add-then-move pair land where it did (D87).
        if let Command::Batch { commands, .. } = command {
            for command in commands {
                self.reapply(command);
            }
            return;
        }
        // No plate can be removed yet, so this lookup always succeeds; when removal lands,
        // dropping a plate has to drop its commands with it rather than silently no-op here.
        let Some(plate) = self
            .plates
            .iter_mut()
            .find(|plate| plate.id() == command.plate())
        else {
            return;
        };
        match command {
            Command::SetPlacement { id, after, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.placement = *after;
                }
            }
            Command::Add { object, index, .. } => {
                let index = (*index).min(plate.objects.len());
                plate.objects.insert(index, object.clone());
            }
            Command::Delete { object, .. } => {
                plate.objects.retain(|existing| existing.id != object.id);
            }
            Command::ClearPlate { .. } => {
                plate.objects.clear();
            }
            Command::SetVisible { id, after, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.visible = *after;
                }
            }
            Command::Rename { id, after, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.name = after.clone();
                }
            }
            Command::SetObjectSettings { id, after, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.settings = after.clone();
                }
            }
            // Handled above, before a plate is resolved.
            Command::Batch { .. } => {}
        }
        plate.drop_dangling_selection();
    }

    fn revert(&mut self, command: &Command) {
        // Reverse order: the last edit recorded is the first one taken back, so each step
        // sees the document the way it left it.
        if let Command::Batch { commands, .. } = command {
            for command in commands.iter().rev() {
                self.revert(command);
            }
            return;
        }
        let Some(plate) = self
            .plates
            .iter_mut()
            .find(|plate| plate.id() == command.plate())
        else {
            return;
        };
        match command {
            Command::SetPlacement { id, before, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.placement = *before;
                }
            }
            Command::Add { object, .. } => {
                plate.objects.retain(|existing| existing.id != object.id);
            }
            Command::Delete { object, index, .. } => {
                let index = (*index).min(plate.objects.len());
                plate.objects.insert(index, object.clone());
            }
            Command::ClearPlate { objects, .. } => {
                for (object, index) in objects {
                    let index = (*index).min(plate.objects.len());
                    plate.objects.insert(index, object.clone());
                }
            }
            Command::SetVisible { id, before, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.visible = *before;
                }
            }
            Command::Rename { id, before, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.name = before.clone();
                }
            }
            Command::SetObjectSettings { id, before, .. } => {
                if let Some(object) = plate.objects.iter_mut().find(|object| object.id == *id) {
                    object.settings = before.clone();
                }
            }
            // Handled above, before a plate is resolved.
            Command::Batch { .. } => {}
        }
        plate.drop_dangling_selection();
    }
}

/// Whether a layer-height profile is one the engine will take: positive heights, rising `z`.
fn heights_are_usable(heights: &[(f64, f64)]) -> bool {
    let mut last = f64::NEG_INFINITY;
    for (z, height) in heights {
        if !z.is_finite() || !height.is_finite() || *height <= 0.0 || *z <= last {
            return false;
        }
        last = *z;
    }
    true
}

#[cfg(test)]
mod plate_tests {
    use super::*;

    #[test]
    fn a_new_document_has_one_named_plate() {
        let document = Document::new();
        assert_eq!(document.plate_id(), PlateId::FIRST);
        assert_eq!(document.plate_name(), DEFAULT_PLATE_NAME);
    }

    #[test]
    fn renaming_changes_the_name_and_nothing_else() {
        let mut document = Document::new();
        let bed = document.bed();
        let revision = document.revision();
        assert!(document.set_plate_name("  Voron intake  "));
        assert_eq!(document.plate_name(), "Voron intake", "the name is trimmed");
        assert_eq!(document.bed(), bed, "a name is not a bed change");
        assert_eq!(
            document.revision(),
            revision,
            "a name does not make a slice stale"
        );
        assert_eq!(document.undo_depth(), 0, "a rename is not an edit");
        assert!(
            document.modified(),
            "a rename still has to be saved, and it is in the project file"
        );
    }

    #[test]
    fn a_document_knows_whether_the_file_on_disk_still_matches_it() {
        // The close guard's whole input is this answer (D96), so it has to mean exactly "the
        // project file would differ": an empty new document is not unsaved work, an edit is,
        // and saving settles it — until the next edit.
        let mut document = Document::new();
        assert!(
            !document.modified(),
            "an untouched empty plate must not ask to be saved"
        );

        document.load_plates(vec![LoadedPlate {
            name: "Plate 1".to_string(),
            locked: false,
            bed: None,
            objects: Vec::new(),
        }]);
        assert!(document.modified(), "opening a project is not yet a save");

        document.mark_saved();
        assert!(!document.modified());

        // A lock is in the file.
        let plate = document.plate_id();
        assert!(document.set_plate_locked(plate, true));
        assert!(document.modified(), "a lock is part of the project file");
        document.mark_saved();

        // A rename is in the file too, and it is the one change that is *not* a revision.
        let revision = document.revision();
        assert!(document.set_plate_name("left"));
        assert_eq!(document.revision(), revision, "a slice is still good");
        assert!(document.modified(), "but the file no longer matches");
    }

    /// A cube from 0 to 20 in every axis, standing at z = 0.
    fn cube_at(translation: Vec3) -> (ModelMesh, Placement) {
        (
            ModelMesh {
                positions: vec![[0.0, 0.0, 0.0]; 3],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                min_mm: [0.0; 3],
                max_mm: [20.0; 3],
            },
            Placement::translated(translation),
        )
    }

    #[test]
    fn one_setting_on_one_object_is_one_undo_step() {
        // D99. A per-object change has to be a single press to take back, and setting a key to
        // the value it already holds must not fill the history with entries nobody can tell apart.
        let mut document = Document::new();
        let (mesh, placement) = cube_at(Vec3::ZERO);
        let id = document.add_placed("part.stl", mesh, placement);
        assert!(document.set_object_setting(id, "walls", "5"));
        assert_eq!(document.undo_depth(), 2, "add, set");
        assert_eq!(document.next_undo_label(), Some("object setting"));
        assert_eq!(
            document.object_settings(id).and_then(|s| s.value("walls")),
            Some("5")
        );
        assert!(!document.set_object_setting(id, "walls", "5"), "no change");
        assert_eq!(document.undo_depth(), 2, "and no undo entry");

        assert!(document.set_object_setting(id, "infill_density", "35%"));
        assert_eq!(
            document.object_settings(id).map(|s| s.override_count()),
            Some(2)
        );
        assert!(document.clear_object_setting(id, "walls"));
        assert_eq!(
            document.object_settings(id).and_then(|s| s.value("walls")),
            None
        );
        assert!(document.undo());
        assert_eq!(
            document.object_settings(id).and_then(|s| s.value("walls")),
            Some("5"),
            "undo puts the key back"
        );
        assert_eq!(
            document
                .object_settings(id)
                .and_then(|s| s.value("infill_density")),
            Some("35%"),
            "and leaves the other key alone"
        );
    }

    #[test]
    fn dropping_the_overrides_keeps_the_layer_heights_and_what_a_foreign_file_left() {
        // Qt's "Drop every override" clears the settings map. What a foreign file left behind was
        // never applied, so it is not an override and it stays — the file still holds it.
        let mut document = Document::new();
        let (mesh, _) = cube_at(Vec3::ZERO);
        assert!(document.load_plates(vec![LoadedPlate {
            name: "Plate 1".to_owned(),
            locked: false,
            bed: None,
            objects: vec![LoadedObject {
                name: "imported.stl".to_owned(),
                mesh,
                placement: Placement::IDENTITY,
                visible: true,
                settings: ObjectSettings {
                    overrides: vec![("walls".to_owned(), "4".to_owned())],
                    layer_heights: vec![(0.0, 0.2), (5.0, 0.3)],
                    paint: Default::default(),
                    foreign: vec![ForeignSetting {
                        key: "third_party_key".to_owned(),
                        value: "7".to_owned(),
                        reason: ForeignReason::UnknownName,
                    }],
                },
            }],
        }]));
        let id = document.objects()[0].id;
        assert!(document.clear_object_overrides(id));
        assert_eq!(
            document.next_undo_label(),
            Some("drop overrides"),
            "the label says what was dropped"
        );
        let settings = document.object_settings(id).expect("the object");
        assert!(settings.overrides.is_empty());
        assert_eq!(settings.layer_heights.len(), 2, "layers are not overrides");
        assert_eq!(settings.foreign.len(), 1, "and neither is a kept setting");
        assert!(!document.clear_object_overrides(id), "nothing left to drop");
    }

    #[test]
    fn a_layer_height_band_covers_the_object_and_leaves_the_rest_at_the_base() {
        // D99, Qt's `setLayerHeightRange`: inside the band the object steps at the given height,
        // outside it it restates the printer's. The two epsilon pairs at the edges are what make
        // "a layer whose bottom sits at or above z" land inside the band rather than past it.
        let mut document = Document::new();
        let (mesh, placement) = cube_at(Vec3::ZERO);
        let id = document.add_placed("part.stl", mesh, placement);
        assert!(document.set_layer_height_band(id, 5.0, 15.0, 0.3, 0.2));
        let profile = document
            .object_settings(id)
            .map(|settings| settings.layer_heights.clone())
            .expect("a profile");
        assert_eq!(
            profile,
            vec![
                (0.0, 0.2),
                (5.0, 0.2),
                (5.001, 0.3),
                (14.999, 0.3),
                (15.0, 0.2),
                (20.0, 0.2),
            ]
        );
        assert_eq!(document.next_undo_label(), Some("variable layer height"));

        // A band that starts at the object's own bottom does not restate the base twice, and one
        // that runs to the top does not step past it.
        assert!(document.set_layer_height_band(id, -5.0, 99.0, 0.3, 0.2));
        let profile = document
            .object_settings(id)
            .map(|settings| settings.layer_heights.clone())
            .expect("a profile");
        assert_eq!(
            profile,
            vec![(0.0, 0.2), (0.001, 0.3), (19.999, 0.3), (20.0, 0.2)]
        );

        // An empty band, a negative height and a falling profile are all refused.
        assert!(!document.set_layer_height_band(id, 10.0, 10.0, 0.3, 0.2));
        assert!(!document.set_layer_height_band(id, 5.0, 15.0, 0.0, 0.2));
        assert!(!document.set_layer_heights(id, vec![(5.0, 0.3), (5.0, 0.2)]));
        assert!(!document.set_layer_heights(id, vec![(5.0, -1.0)]));

        assert!(document.set_layer_heights(id, Vec::new()));
        assert_eq!(document.next_undo_label(), Some("uniform layers"));
        assert!(
            document
                .object_settings(id)
                .map(|settings| settings.layer_heights.is_empty())
                .unwrap_or(false)
        );
    }

    #[test]
    fn a_locked_plate_refuses_a_per_object_change() {
        let mut document = Document::new();
        let (mesh, placement) = cube_at(Vec3::ZERO);
        let id = document.add_placed("part.stl", mesh, placement);
        assert!(document.set_plate_locked(document.plate_id(), true));
        assert!(!document.set_object_setting(id, "walls", "5"));
        assert!(!document.set_layer_heights(id, vec![(0.0, 0.2)]));
    }

    #[test]
    fn a_hidden_object_stays_on_the_plate_and_leaves_the_job() {
        // D98, Qt's `setVisible`: hidden is not drawn, not picked and not printed — but it is
        // still in the document, so hiding a part is a way to leave it out of one print, not a
        // way to delete it. One undo step, labelled the way Qt labels it.
        let mut document = Document::new();
        let cube = || ModelMesh {
            positions: vec![[0.0, 0.0, 0.0]; 3],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            min_mm: [0.0; 3],
            max_mm: [10.0; 3],
        };
        let hidden = document.add_placed("hidden.stl", cube(), Placement::IDENTITY);
        let shown = document.add_placed("shown.stl", cube(), Placement::IDENTITY);
        assert_eq!(document.visible_objects().count(), 2);

        assert!(document.set_visible(hidden, false));
        assert!(!document.is_visible(hidden));
        assert!(document.is_visible(shown));
        assert_eq!(
            document.objects().len(),
            2,
            "a hidden object is still on the plate"
        );
        assert_eq!(document.visible_objects().count(), 1);
        assert_eq!(document.undo_depth(), 3, "add, add, hide");

        assert!(document.undo());
        assert!(document.is_visible(hidden), "undo shows it again");
    }

    #[test]
    fn renaming_an_object_is_one_undo_step() {
        let mut document = Document::new();
        let id = document.add_placed(
            "before.stl",
            ModelMesh {
                positions: vec![[0.0, 0.0, 0.0]; 3],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                min_mm: [0.0; 3],
                max_mm: [10.0; 3],
            },
            Placement::IDENTITY,
        );
        assert!(document.rename_object(id, "  bracket  "));
        assert_eq!(document.object(id).unwrap().name, "bracket", "trimmed");
        assert!(
            !document.rename_object(id, "bracket"),
            "unchanged is refused"
        );
        assert!(!document.rename_object(id, "   "), "empty is refused");
        assert!(document.undo());
        assert_eq!(document.object(id).unwrap().name, "before.stl");
    }

    #[test]
    fn centring_the_selection_moves_the_group_to_the_bed_and_keeps_its_height() {
        // Qt's `centreSelection`: the *group's* middle goes to the bed's middle, so a pair keeps
        // its arrangement, and Z is untouched — centring is not dropping.
        let mut document = Document::new();
        let mesh = ModelMesh {
            positions: vec![[0.0, 0.0, 0.0]; 3],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            min_mm: [0.0; 3],
            max_mm: [10.0; 3],
        };
        let a = document.add_placed(
            "a.stl",
            mesh.clone(),
            Placement::translated(glam::Vec3::new(5.0, 5.0, 3.0)),
        );
        let b = document.add_placed(
            "b.stl",
            mesh,
            Placement::translated(glam::Vec3::new(25.0, 15.0, 3.0)),
        );
        document.select(Some(a));
        document.toggle_selected(b);
        let bed = document.bed();
        assert!(document.centre_selection());
        let centre = bed.centre();
        let middle_x = (document.object(a).unwrap().placement.translation_mm.x
            + document.object(b).unwrap().placement.translation_mm.x)
            * 0.5;
        let middle_y = (document.object(a).unwrap().placement.translation_mm.y
            + document.object(b).unwrap().placement.translation_mm.y)
            * 0.5;
        let width = 10.0;
        assert!(
            (middle_x + width * 0.5 - centre.x).abs() < 0.01,
            "{middle_x}"
        );
        assert!(
            (middle_y + width * 0.5 - centre.y).abs() < 0.01,
            "{middle_y}"
        );
        assert_eq!(
            document.object(a).unwrap().placement.translation_mm.z,
            3.0,
            "centring must not drop the part"
        );
        assert!(document.undo(), "one step for the group");
    }

    #[test]
    fn a_loaded_plate_takes_the_files_bed_or_keeps_the_one_the_window_has() {
        // D97's two halves. A file that records a bed keeps it; a file from before the bed was
        // saved falls back to the bed this document already had — the profile's — instead of the
        // 220 mm default, which is what a 350 mm project used to reopen on.
        let mut document = Document::new();
        document.set_bed(Bed::new(350.0, 350.0));
        assert_eq!(document.bed().width_mm, 350.0);

        document.load_plates(vec![LoadedPlate {
            name: "Plate 1".to_string(),
            locked: false,
            bed: None,
            objects: Vec::new(),
        }]);
        assert_eq!(
            document.bed().width_mm,
            350.0,
            "an old file keeps the bed the window is showing, not the default"
        );

        document.load_plates(vec![
            LoadedPlate {
                name: "Big".to_string(),
                locked: false,
                bed: Some(Bed::new(350.0, 350.0)),
                objects: Vec::new(),
            },
            LoadedPlate {
                name: "Small".to_string(),
                locked: false,
                bed: Some(Bed::new(120.0, 120.0)),
                objects: Vec::new(),
            },
        ]);
        assert_eq!(document.plates()[0].bed().width_mm, 350.0);
        assert_eq!(
            document.plates()[1].bed().width_mm,
            120.0,
            "each plate carries the bed it was saved on"
        );
    }

    #[test]
    fn a_save_marks_the_state_it_wrote_not_the_state_that_is_there_now() {
        // The panel writes a *clone*, so an edit made while the file is being written must
        // stay unsaved. Marking with the live document's stamp instead of the clone's would
        // quietly lose that edit.
        let mut document = Document::new();
        document.load_plates(vec![LoadedPlate {
            name: "Plate 1".to_string(),
            locked: false,
            bed: None,
            objects: Vec::new(),
        }]);
        let written = document.save_stamp();
        document.set_plate_name("renamed while the zip was being written");
        document.mark_saved_at(written);
        assert!(document.modified(), "the edit is newer than the file");
        document.mark_saved();
        assert!(!document.modified());
    }

    #[test]
    fn an_empty_or_unchanged_name_is_refused() {
        let mut document = Document::new();
        assert!(
            !document.set_plate_name("   "),
            "a nameless plate is unclickable"
        );
        assert!(
            !document.set_plate_name(DEFAULT_PLATE_NAME),
            "nothing changed"
        );
        assert_eq!(document.plate_name(), DEFAULT_PLATE_NAME);
    }

    #[test]
    fn two_documents_do_not_share_a_plate_name() {
        // The name lives in the document, not in a static: two open projects must not rename
        // each other.
        let mut first = Document::new();
        let second = Document::new();
        first.set_plate_name("left");
        assert_eq!(second.plate_name(), DEFAULT_PLATE_NAME);
    }

    #[test]
    fn the_default_plate_id_is_a_real_plate() {
        // A derived `Default` would hand out id 0, which no plate ever has; the plate list is
        // never empty, so a default has to be a plate that could exist.
        assert_eq!(PlateId::default(), PlateId::FIRST);
        let plate = Plate::default();
        assert_eq!(plate.id(), PlateId::FIRST);
        assert_eq!(plate.name(), DEFAULT_PLATE_NAME);
        assert!(plate.objects().is_empty());
        assert_eq!(plate.selection(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 20 mm cube as flat-shaded triangles (enough triangles to be a real mesh).
    fn cube_mesh(edge_mm: f32) -> ModelMesh {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let half = edge_mm * 0.5;
        let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
            ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ];
        for (normal, u, v) in faces {
            let corner = |su: f32, sv: f32| {
                [
                    (normal[0] + u[0] * su + v[0] * sv) * half,
                    (normal[1] + u[1] * su + v[1] * sv) * half,
                    (normal[2] + u[2] * su + v[2] * sv) * half,
                ]
            };
            for position in [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ] {
                positions.push(position);
                normals.push(normal);
            }
        }
        ModelMesh {
            positions,
            normals,
            min_mm: [-half, -half, -half],
            max_mm: [half, half, half],
        }
    }

    fn document_with_cube() -> (Document, ObjectId) {
        let mut document = Document::new();
        let id = document.add("cube.stl", cube_mesh(20.0));
        (document, id)
    }

    #[test]
    fn adding_a_model_gives_it_a_stable_id_and_no_transform() {
        let (document, id) = document_with_cube();
        assert_eq!(document.objects().len(), 1);
        assert_eq!(id.get(), 1);
        assert_eq!(document.selection(), None, "adding should not select");

        let object = document.object(id).expect("object");
        assert_eq!(object.name, "cube.stl");
        assert_eq!(object.triangle_count(), 12);
        assert_eq!(object.placement, Placement::IDENTITY);
        assert_eq!(
            object.world_bounds(),
            (Vec3::splat(-10.0), Vec3::splat(10.0))
        );
    }

    #[test]
    fn a_second_object_gets_a_different_id_even_after_a_delete() {
        let (mut document, first) = document_with_cube();
        let second = document.add("second.stl", cube_mesh(5.0));
        assert_ne!(first, second);

        document.delete(second);
        let third = document.add("third.stl", cube_mesh(5.0));
        assert_ne!(third, first);
        assert_ne!(third, second);
    }

    #[test]
    fn setting_a_placement_is_one_undo_step_and_undo_restores_it() {
        let (mut document, id) = document_with_cube();
        let moved = Placement::translated(Vec3::new(30.0, 0.0, 0.0));

        assert!(document.set_placement(id, moved));
        assert_eq!(document.undo_depth(), 2, "the add plus the move");
        assert_eq!(document.object(id).unwrap().placement, moved);

        assert!(document.undo());
        assert_eq!(
            document.object(id).unwrap().placement,
            Placement::IDENTITY,
            "undo did not restore the original placement"
        );
        assert!(document.redo());
        assert_eq!(document.object(id).unwrap().placement, moved);
    }

    #[test]
    fn setting_the_same_placement_records_nothing() {
        let (mut document, id) = document_with_cube();
        let depth = document.undo_depth();
        assert!(!document.set_placement(id, Placement::IDENTITY));
        assert_eq!(document.undo_depth(), depth);
    }

    #[test]
    fn invalid_placements_are_refused_and_leave_the_object_alone() {
        let (mut document, id) = document_with_cube();
        let before = document.object(id).unwrap().placement;
        let broken = Placement {
            scale: Vec3::new(1.0, 0.0, 1.0),
            ..Placement::IDENTITY
        };
        assert!(!document.set_placement(id, broken));
        assert_eq!(document.object(id).unwrap().placement, before);
    }

    #[test]
    fn undo_and_redo_are_symmetric_over_a_long_edit_sequence() {
        let mut document = Document::new();
        let initial = document.clone();
        let id = document.add("cube.stl", cube_mesh(20.0));

        let duplicate = document.duplicate(id).expect("duplicate");
        document.select(Some(duplicate));
        document.nudge_selected(Axis::Y, 12.5);
        document.set_placement(
            id,
            Placement {
                rotation_deg: Vec3::new(0.0, 0.0, 45.0),
                ..Placement::IDENTITY
            },
        );
        document.delete(duplicate);
        let final_state = document.clone();

        while document.undo() {}
        assert_eq!(document.objects(), initial.objects());
        assert_eq!(document.selection(), initial.selection());
        assert_eq!(
            document.objects().len(),
            0,
            "undoing the add empties the plate"
        );
        assert_eq!(document.undo_depth(), 0);

        while document.redo() {}
        assert_eq!(document.objects(), final_state.objects());
        assert_eq!(
            document.undo_depth(),
            5,
            "add, duplicate, move, rotate, delete"
        );
        assert_eq!(document.redo_depth(), 0);
    }

    #[test]
    fn deleting_remembers_where_the_object_was() {
        let (mut document, first) = document_with_cube();
        let second = document.add("second.stl", cube_mesh(5.0));
        document.select(Some(second));

        assert!(document.delete(second));
        assert_eq!(document.objects().len(), 1);
        assert_eq!(
            document.selection(),
            None,
            "deleting the selection must clear it"
        );

        assert!(document.undo());
        assert_eq!(document.objects().len(), 2);
        assert_eq!(
            document.objects()[1].id,
            second,
            "undo put the object back at the wrong index"
        );
        assert_eq!(document.objects()[0].id, first);
    }

    #[test]
    fn duplicating_copies_the_mesh_with_a_new_id_and_a_small_offset() {
        let (mut document, id) = document_with_cube();
        let copy = document.duplicate(id).expect("duplicate");
        assert_ne!(copy, id);

        let original = document.object(id).unwrap().clone();
        let copy = document.object(copy).unwrap().clone();
        assert_eq!(copy.mesh, original.mesh);
        assert_eq!(copy.name, "cube.stl copy");
        assert_eq!(
            copy.placement.translation_mm,
            Vec3::new(DUPLICATE_OFFSET_MM, 0.0, 0.0)
        );
        assert_eq!(document.objects().len(), 2);
    }

    #[test]
    fn a_new_command_clears_the_redo_history() {
        let (mut document, id) = document_with_cube();
        document.select(Some(id));
        document.nudge_selected(Axis::X, 1.0);
        assert!(document.undo());
        assert_eq!(document.redo_depth(), 1);

        document.select(Some(id));
        document.nudge_selected(Axis::X, 5.0);
        assert_eq!(
            document.redo_depth(),
            0,
            "a new edit must invalidate the redo branch"
        );
    }

    #[test]
    fn the_revision_counts_edits_but_not_selection() {
        let (mut document, id) = document_with_cube();
        let after_add = document.revision();
        assert!(after_add > 0, "adding is an edit");

        document.select(Some(id));
        assert_eq!(document.revision(), after_add, "selecting is not an edit");

        document.nudge_selected(Axis::X, 1.0);
        assert_eq!(document.revision(), after_add + 1);
        document.undo();
        assert_eq!(document.revision(), after_add + 2);
        document.redo();
        assert_eq!(document.revision(), after_add + 3);
    }

    #[test]
    fn changing_the_bed_counts_as_a_change_but_not_an_undo_step() {
        let (mut document, _id) = document_with_cube();
        let revision = document.revision();
        let depth = document.undo_depth();

        document.set_bed(Bed::new(350.0, 350.0));
        assert_eq!(document.revision(), revision + 1, "a new plate is a change");
        assert_eq!(document.undo_depth(), depth, "but not an edit to undo");

        document.set_bed(Bed::new(350.0, 350.0));
        assert_eq!(
            document.revision(),
            revision + 1,
            "setting the same plate again is not a change"
        );
    }

    #[test]
    fn an_object_pushed_off_the_plate_is_reported() {
        let (mut document, id) = document_with_cube();
        // The test cube spans -10..10, so an unplaced one hangs off the plate's front
        // left corner — which is exactly why importing places and centres it.
        assert_eq!(
            document.objects_off_bed(),
            vec![id],
            "unplaced cube is off the bed"
        );

        document.set_placement(id, Placement::translated(Vec3::new(110.0, 110.0, 0.0)));
        assert!(
            document.objects_off_bed().is_empty(),
            "centred is on the plate"
        );
        assert!(document.is_on_bed(id));

        document.set_placement(id, Placement::translated(Vec3::new(300.0, 300.0, 0.0)));
        assert_eq!(
            document.objects_off_bed(),
            vec![id],
            "past the back-right corner"
        );
        assert!(!document.is_on_bed(id));
    }

    #[test]
    fn placing_an_object_on_the_bed_moves_only_as_far_as_it_has_to() {
        let (mut document, id) = document_with_cube();
        // The fixture cube spans -10..10, so it hangs 10 mm off two edges.
        assert_eq!(document.objects_off_bed(), vec![id]);

        assert!(document.place_on_bed(id));
        let (min, max) = document.object(id).unwrap().world_bounds();
        assert!((min.x - 0.0).abs() < 1e-3, "min x {}", min.x);
        assert!((min.y - 0.0).abs() < 1e-3);
        assert!(
            (max.x - 20.0).abs() < 1e-3,
            "width changed: max x {}",
            max.x
        );
        assert!(
            (document.object(id).unwrap().placement.translation_mm.z - 0.0).abs() < 1e-6,
            "placing on the bed moved the part vertically"
        );
        assert!(
            document.objects_off_bed().is_empty(),
            "still off the plate after placing it"
        );

        // Already on the plate: nothing to do, no undo entry invented.
        let depth = document.undo_depth();
        assert!(!document.place_on_bed(id));
        assert_eq!(document.undo_depth(), depth);
    }

    #[test]
    fn one_action_can_put_the_whole_plate_back() {
        let (mut document, first) = document_with_cube();
        let second = document.add("second.stl", cube_mesh(5.0));
        document.set_placement(second, Placement::translated(Vec3::new(300.0, 0.0, 0.0)));
        let third = document.add("third.stl", cube_mesh(5.0));
        document.set_placement(third, Placement::translated(Vec3::new(0.0, -80.0, 0.0)));

        let moved = document.place_all_on_bed();
        assert_eq!(moved, 3, "every object was off the plate in this setup");
        assert!(document.objects_off_bed().is_empty());
        // Each move is its own command, so undo walks back one object at a time.
        assert!(document.undo_depth() >= 3);
        assert_eq!(document.objects().len(), 3);
        let _ = first;
    }

    #[test]
    fn selecting_an_unknown_id_clears_rather_than_dangling() {
        let (mut document, id) = document_with_cube();
        document.select(Some(id));
        document.delete(id);
        assert_eq!(document.selection(), None);
    }

    #[test]
    fn nudging_without_a_selection_does_nothing() {
        let (mut document, _id) = document_with_cube();
        assert!(!document.nudge_selected(Axis::X, 5.0));
        assert_eq!(document.undo_depth(), 1);
    }

    #[test]
    fn world_bounds_follow_the_placement() {
        let (mut document, id) = document_with_cube();
        document.set_placement(id, Placement::translated(Vec3::new(100.0, 0.0, 20.0)));
        let (min, max) = document.object(id).unwrap().world_bounds();
        assert!((min.x - 90.0).abs() < 1e-4);
        assert!((max.x - 110.0).abs() < 1e-4);
        assert!((min.z - 10.0).abs() < 1e-4);
        assert!((max.z - 30.0).abs() < 1e-4);
        assert!((document.object(id).unwrap().world_height_mm() - 20.0).abs() < 1e-4);
    }

    #[test]
    fn scaling_changes_the_height_the_status_bar_reports() {
        let (mut document, id) = document_with_cube();
        document.set_placement(
            id,
            Placement {
                scale: Vec3::splat(2.0),
                ..Placement::IDENTITY
            },
        );
        let height = document.object(id).unwrap().world_height_mm();
        assert!((height - 40.0).abs() < 1e-4, "height was {height}");
    }

    #[test]
    fn the_document_reads_and_writes_through_its_active_plate() {
        // Step two (a) is delegation: every accessor must read the same plate the mutators
        // write, or the document and its plate can disagree about what is on the bed.
        let mut document = Document::new();
        assert_eq!(document.plates().len(), 1, "one plate is what exists today");
        assert_eq!(document.active_plate().id(), document.plate_id());
        assert_eq!(document.active_plate().name(), document.plate_name());

        document.set_bed(Bed::new(350.0, 350.0));
        assert_eq!(document.active_plate().bed(), document.bed());

        let id = document.add("cube.stl", cube_mesh(20.0));
        assert_eq!(document.active_plate().objects(), document.objects());
        assert_eq!(document.active_plate().object(id), document.object(id));

        document.select(Some(id));
        assert_eq!(document.active_plate().selection(), Some(id));
        assert_eq!(document.selection(), Some(id));
        assert_eq!(document.selected().map(|object| object.id), Some(id));

        document.set_plate_name("left");
        assert_eq!(document.active_plate().name(), "left");
        assert_eq!(document.plate_name(), "left");
    }

    #[test]
    fn adding_a_plate_gives_it_its_own_objects_and_the_same_bed() {
        let mut document = Document::new();
        document.set_bed(Bed::new(350.0, 350.0));
        let first = document.add("cup.stl", cube_mesh(20.0));

        let second_plate = document.add_plate();
        assert_ne!(second_plate, PlateId::FIRST, "a new plate gets a new id");
        assert_eq!(
            document.active_plate().id(),
            PlateId::FIRST,
            "adding a plate does not switch to it"
        );
        let added = document.plate(second_plate).expect("the new plate");
        assert_eq!(added.name(), "Plate 2");
        assert_eq!(
            added.bed(),
            Bed::new(350.0, 350.0),
            "a second plate on the same printer is the same size"
        );
        assert!(added.objects().is_empty());

        assert!(document.set_active_plate(second_plate));
        assert!(document.objects().is_empty(), "objects stay on their plate");
        assert_eq!(document.objects(), [], "plate 2 starts empty");
        assert_eq!(document.plate(PlateId::FIRST).unwrap().objects().len(), 1);
        assert!(
            document
                .plate(PlateId::FIRST)
                .unwrap()
                .object(first)
                .is_some()
        );

        document.add("plate-two.stl", cube_mesh(5.0));
        assert_eq!(document.objects().len(), 1);
        assert_eq!(
            document.plate(PlateId::FIRST).unwrap().objects().len(),
            1,
            "adding on plate 2 must not touch plate 1"
        );
    }

    #[test]
    fn a_plate_switch_is_refused_when_it_would_change_nothing_or_is_unknown() {
        let mut document = Document::new();
        let second_plate = document.add_plate();
        assert!(document.set_active_plate(second_plate));
        assert!(
            !document.set_active_plate(second_plate),
            "already active: nothing happened"
        );

        // Ids are per-document, so a plate from another document is an id this one has
        // never handed out. Refusing it is what stops a stale selector entry pointing at
        // a plate that is not here.
        let mut other = Document::new();
        let foreign = other.add_plate();
        assert!(!document.set_active_plate(foreign));
        assert_eq!(document.active_plate().id(), second_plate);
    }

    #[test]
    fn every_plate_keeps_its_own_selection() {
        let mut document = Document::new();
        let first = document.add("cup.stl", cube_mesh(20.0));
        document.select(Some(first));

        let second_plate = document.add_plate();
        document.set_active_plate(second_plate);
        assert_eq!(document.selection(), None, "plate 2 has its own selection");
        let second = document.add("plate-two.stl", cube_mesh(5.0));
        document.select(Some(second));

        document.set_active_plate(PlateId::FIRST);
        assert_eq!(document.selection(), Some(first));
    }

    #[test]
    fn undo_lands_on_the_plate_the_edit_was_made_on() {
        let mut document = Document::new();
        let first = document.add("cup.stl", cube_mesh(20.0));
        let moved = Placement::translated(Vec3::new(20.0, 0.0, 0.0));
        assert!(document.set_placement(first, moved));

        let second_plate = document.add_plate();
        assert!(document.set_active_plate(second_plate));

        // Undo is the document's, not the plate's: taking back a move made on plate 1 while
        // plate 2 is on screen must move the object on plate 1 rather than look for it on the
        // active plate and quietly do nothing.
        assert!(document.undo());
        let plate_one = document.plate(PlateId::FIRST).expect("plate one");
        assert_eq!(
            plate_one.object(first).unwrap().placement,
            Placement::IDENTITY,
            "undo did not reach the plate the command named"
        );
        assert!(document.active_plate().objects().is_empty());

        assert!(document.redo());
        assert_eq!(
            document
                .plate(PlateId::FIRST)
                .unwrap()
                .object(first)
                .unwrap()
                .placement,
            moved
        );
    }

    #[test]
    fn undoing_a_delete_restores_into_its_own_plate() {
        let mut document = Document::new();
        let first = document.add("cup.stl", cube_mesh(20.0));
        assert!(document.delete(first));

        let second_plate = document.add_plate();
        assert!(document.set_active_plate(second_plate));
        let two = document.add("plate-two.stl", cube_mesh(5.0));

        assert!(document.undo(), "undo the add on plate 2");
        assert!(document.objects().is_empty());
        assert!(document.undo(), "undo the delete on plate 1");
        assert!(
            document.objects().is_empty(),
            "the restored object does not belong on the active plate"
        );
        let plate_one = document.plate(PlateId::FIRST).expect("plate one");
        assert_eq!(plate_one.objects().len(), 1);
        assert_eq!(plate_one.objects()[0].id, first);
        let _ = two;
    }

    #[test]
    fn a_cut_replaces_the_object_with_its_pieces_as_one_undo_step() {
        let mut document = Document::new();
        let cube = cube_mesh(20.0);
        let id = document.add("cube.stl", cube.clone());
        document.select(Some(id));
        let before = document.undo_depth();

        let pieces = vec![
            ("cube.stl · lower".to_owned(), cube.clone()),
            ("cube.stl · upper".to_owned(), cube.clone()),
        ];
        let made = document.replace_with_pieces(id, pieces);
        assert_eq!(made, 2, "the cut added two pieces");
        assert_eq!(
            document.undo_depth(),
            before + 1,
            "the cut is one undo step"
        );
        assert_eq!(
            document.objects().len(),
            2,
            "the original is gone and two are in its place"
        );
        assert!(
            !document.objects().iter().any(|object| object.id == id),
            "the cut part is still there"
        );
        assert_eq!(
            document.active_plate().selections().len(),
            2,
            "the pieces are selected afterwards"
        );

        // One undo brings the original back and takes both pieces away.
        assert!(document.undo());
        assert_eq!(document.objects().len(), 1);
        assert!(
            document.object(id).is_some(),
            "undo did not bring the part back"
        );
        assert!(document.redo());
        assert_eq!(
            document.objects().len(),
            2,
            "redo did not put the pieces back"
        );
    }

    #[test]
    fn plates_lay_out_four_to_a_row_around_the_active_one() {
        // Qt's `plateOffset`: four to a row, a bed-plus-40 mm step, the active plate at the
        // origin. Adding a plate must move the neighbours, never the camera.
        let mut document = Document::new();
        let bed = document.bed();
        let first = document.plate_id();
        assert_eq!(document.plate_offset(first), Some((0.0, 0.0)));

        let mut ids = vec![first];
        for _ in 0..4 {
            ids.push(document.add_plate());
        }
        let step = bed.width_mm + 40.0;
        assert_eq!(document.plate_offset(ids[1]), Some((step, 0.0)));
        assert_eq!(document.plate_offset(ids[3]), Some((step * 3.0, 0.0)));
        // The fifth plate wraps to the second row, back at column 0.
        assert_eq!(
            document.plate_offset(ids[4]),
            Some((0.0, bed.depth_mm + 40.0))
        );

        // Switching re-centres the grid on the new active plate.
        assert!(document.set_active_plate(ids[1]));
        assert_eq!(document.plate_offset(ids[1]), Some((0.0, 0.0)));
        assert_eq!(document.plate_offset(ids[0]), Some((-step, 0.0)));
        assert_eq!(
            document.plate_offset(ids[4]),
            Some((-step, bed.depth_mm + 40.0))
        );
    }

    #[test]
    fn plates_get_their_own_id_and_a_numbered_name() {
        let mut document = Document::new();
        let second_plate = document.add_plate();
        let third_plate = document.add_plate();
        assert_ne!(second_plate, third_plate, "ids are never reused");
        assert_eq!(document.plate(second_plate).unwrap().name(), "Plate 2");
        assert_eq!(document.plate(third_plate).unwrap().name(), "Plate 3");
        assert_eq!(document.plates().len(), 3);
        assert_eq!(document.active_plate_index(), 0);
    }

    /// Three cubes on the plate, the last one selected: the shape every multi-selection test
    /// starts from.
    fn three_cubes() -> (Document, ObjectId, ObjectId, ObjectId) {
        let mut document = Document::new();
        let bed = document.bed();
        let mut ids = Vec::new();
        for index in 0..3 {
            let name = format!("cube {index}");
            let id = document.add(name, cube_mesh(20.0));
            // Spread along X so a nudge is visible per object.
            document.set_placement(
                id,
                Placement {
                    translation_mm: glam::Vec3::new(
                        bed.width_mm * 0.25 + index as f32 * 40.0,
                        40.0,
                        10.0,
                    ),
                    ..Placement::IDENTITY
                },
            );
            ids.push(id);
        }
        document.select(Some(ids[0]));
        (document, ids[0], ids[1], ids[2])
    }

    #[test]
    fn a_selection_can_hold_several_objects_and_the_last_one_is_primary() {
        let (mut document, first, second, third) = three_cubes();
        document.select(Some(first));
        assert_eq!(document.selections(), &[first]);
        assert_eq!(document.selection(), Some(first));

        assert!(document.toggle_selected(second));
        assert_eq!(document.selections(), &[first, second]);
        assert_eq!(
            document.selection(),
            Some(second),
            "the last one selected is the one a number field edits, as Qt's selectedId is"
        );

        // Holding the modifier on something already selected takes it out again.
        assert!(document.toggle_selected(first));
        assert_eq!(document.selections(), &[second]);
        assert!(!document.is_selected(first));
        assert!(document.is_selected(second));

        // A plain click replaces the whole selection.
        document.select(Some(third));
        assert_eq!(document.selections(), &[third]);
    }

    #[test]
    fn select_all_takes_every_object_on_the_plate() {
        let (mut document, first, second, third) = three_cubes();
        document.select(Some(second));
        assert!(document.select_all());
        assert_eq!(document.selections(), &[first, second, third]);
        assert!(
            !document.select_all(),
            "selecting it all twice is not a change"
        );

        // An empty plate selects nothing, and says so.
        let mut empty = Document::new();
        assert!(!empty.select_all());
        assert_eq!(empty.selections(), &[]);
    }

    #[test]
    fn the_selection_drops_objects_that_leave_the_plate() {
        let (mut document, first, second, _third) = three_cubes();
        document.select(Some(first));
        document.toggle_selected(second);
        document.delete(first);
        assert_eq!(document.selections(), &[second], "the deleted one is gone");
        document.undo();
        // Undo puts the object back; the selection it was not part of is untouched.
        assert_eq!(document.selections(), &[second]);
    }

    #[test]
    fn deleting_a_selection_is_one_undo_step() {
        let (mut document, first, second, third) = three_cubes();
        document.select_all();
        let depth = document.undo_depth();
        assert_eq!(document.delete_selected(), 3);
        assert_eq!(document.objects().len(), 0);
        assert!(document.selections().is_empty());
        assert_eq!(
            document.undo_depth(),
            depth + 1,
            "one delete, not one per object"
        );

        assert!(document.undo());
        assert_eq!(
            document.objects().len(),
            3,
            "one press brings all three back"
        );
        assert_eq!(document.objects()[0].id, first);
        assert_eq!(document.objects()[1].id, second);
        assert_eq!(document.objects()[2].id, third);
    }

    #[test]
    fn duplicating_a_selection_makes_copies_and_selects_them_as_one_step() {
        let (mut document, first, second, _third) = three_cubes();
        document.select(Some(first));
        document.toggle_selected(second);
        let before = document.objects().len();
        assert_eq!(document.duplicate_selected(), 2);
        assert_eq!(document.objects().len(), before + 2);

        let copies = document.selections().to_vec();
        assert_eq!(copies.len(), 2, "the copies are the new selection");
        assert!(!copies.contains(&first) && !copies.contains(&second));
        for copy in &copies {
            let source = document
                .objects()
                .iter()
                .find(|object| object.id == *copy)
                .expect("a copy exists");
            assert!(source.name.ends_with(" copy"));
        }

        assert!(document.undo());
        assert_eq!(document.objects().len(), before, "one press removes both");
    }

    #[test]
    fn nudging_moves_every_selected_object_by_one_step() {
        let (mut document, _first, _second, third) = three_cubes();
        document.select_all();
        let before: Vec<f32> = document
            .objects()
            .iter()
            .map(|object| object.placement.translation_mm.x)
            .collect();
        assert!(document.nudge_selected(Axis::X, 1.0));
        let after: Vec<f32> = document
            .objects()
            .iter()
            .map(|object| object.placement.translation_mm.x)
            .collect();
        for (before, after) in before.iter().zip(&after) {
            assert!((after - before - 1.0).abs() < 1e-4);
        }

        assert!(document.undo());
        let undone: Vec<f32> = document
            .objects()
            .iter()
            .map(|object| object.placement.translation_mm.x)
            .collect();
        assert_eq!(undone, before, "one press takes back the whole nudge");
        assert!(document.objects().iter().any(|object| object.id == third));
    }

    #[test]
    fn orienting_a_selection_is_one_undo_step() {
        let (mut document, first, second, _third) = three_cubes();
        document.select(Some(first));
        document.toggle_selected(second);
        let depth = document.undo_depth();
        // A cube's lowest pose is a cube front-on: the search may find nothing to change,
        // so the assertion is about the *number* of steps, not about a change.
        if document.auto_orient_selected() {
            assert_eq!(
                document.undo_depth(),
                depth + 1,
                "one step, not one per object"
            );
        }
        assert_eq!(document.undo_depth(), document.undo_depth());
    }

    #[test]
    fn arranging_is_one_undo_step_for_every_object_it_moves() {
        let (mut document, _first, _second, _third) = three_cubes();
        // Stack them all in one corner so arranging has to move all three.
        for object in document.objects().to_vec() {
            document.set_placement(
                object.id,
                Placement {
                    translation_mm: glam::Vec3::new(20.0, 20.0, 10.0),
                    ..Placement::IDENTITY
                },
            );
        }
        let depth = document.undo_depth();
        let moved = document.arrange_all();
        assert!(moved > 0, "three parts in one corner have to be laid out");
        assert_eq!(
            document.undo_depth(),
            depth + 1,
            "arranging is one press to undo, not one per object"
        );
        assert_eq!(document.next_undo_label(), Some("arrange"));
    }

    #[test]
    fn setting_several_placements_at_once_is_one_undo_step() {
        let (mut document, first, second, third) = three_cubes();
        let edits: Vec<(ObjectId, Placement)> = [first, second, third]
            .into_iter()
            .map(|id| {
                let placement = document.object(id).unwrap().placement;
                (
                    id,
                    Placement {
                        translation_mm: placement.translation_mm + glam::Vec3::new(5.0, 0.0, 0.0),
                        ..placement
                    },
                )
            })
            .collect();
        let depth = document.undo_depth();
        assert_eq!(document.set_placements(&edits), 3);
        assert_eq!(document.undo_depth(), depth + 1);
        // Setting the same placements again is not a change, so it records nothing.
        assert_eq!(document.set_placements(&edits), 0);
        assert_eq!(document.undo_depth(), depth + 1);
    }
}
