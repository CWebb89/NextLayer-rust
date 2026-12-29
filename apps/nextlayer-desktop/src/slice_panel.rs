// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Slice panel: plan the document with HFW, off the UI thread.
//!
//! Three rules from the brief shape this file:
//!
//! 1. **Never slice on the UI thread.** A 20 mm cone at 0.20 mm is ~20 s of CPU. The
//!    job runs on its own OS thread and reports back through a channel, so the
//!    window keeps drawing and the camera keeps orbiting while it works.
//! 2. **A slice works on a snapshot.** The document is cloned before the thread
//!    starts, so edits made while slicing cannot half-apply to the job. The
//!    document's revision counter is compared when the result arrives; if it moved,
//!    the result is marked stale rather than presented as if it described the plate
//!    on screen.
//! 3. **The verifier decides, not the writer.** The result carries HFW's own
//!    `VerifyReport`, and the panel shows its verdict. Saving writes exactly the
//!    text that was verified.
//!
//! Progress granularity is HFW's: one callback per object. With one object on the
//! plate there is nothing between "started" and "done" to report, so the panel shows
//! elapsed time instead of pretending to know how far along the planner is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gpui::{
    App, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Task, Window, div, px, rgb,
};
use nextlayer_core::{Bed, Document, PlateId};
use nextlayer_hfw::project::save_document;
use nextlayer_hfw::slice::{PresetLibrary, Profile, SliceResult, slice_document_with_progress};

use crate::picker::{download_dir, ensure_extension, suggested_name};
use crate::preview::ToolpathState;
use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};
use nextlayer_hfw::settings::{self, Overrides};

/// How often the running panel looks for a result, in milliseconds.
const TICK_MS: u64 = 120;

/// Preset names inside the bundle this application ships with.
pub const DEFAULT_MACHINE: &str = "Demo Klipper 220";
pub const DEFAULT_PROCESS: &str = "0.20mm Demo";
pub const DEFAULT_FILAMENT: &str = "Demo PLA";

/// Which of the three presets a selector row changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetKind {
    Machine,
    Process,
    Filament,
}

impl PresetKind {
    /// Row label.
    pub fn label(self) -> &'static str {
        match self {
            // The Qt application calls this row what a person calls the machine: Printer.
            // The preset kind stays `machine` because that is the store's own key.
            PresetKind::Machine => "Printer",
            PresetKind::Process => "Process",
            PresetKind::Filament => "Filament",
        }
    }

    /// The preset dialog's title, in OrcaSlicer's title case.
    pub fn settings_title(self) -> &'static str {
        match self {
            PresetKind::Process => "Process Settings",
            PresetKind::Filament => "Filament Settings",
            PresetKind::Machine => "Printer Settings",
        }
    }

    /// The library's own word for this kind of preset.
    pub fn library_kind(self) -> nextlayer_hfw::library::Kind {
        match self {
            PresetKind::Machine => nextlayer_hfw::library::Kind::Machine,
            PresetKind::Process => nextlayer_hfw::library::Kind::Process,
            PresetKind::Filament => nextlayer_hfw::library::Kind::Filament,
        }
    }

    /// The location HFW's settings surface files this kind's settings under.
    ///
    /// Printer, not Machine: the surface's four locations are `Print`, `Filament`, `Printer`
    /// and `Engine`, and a preset editor has to filter by the same word the rows carry.
    pub fn location(self) -> &'static str {
        match self {
            PresetKind::Machine => "Printer",
            PresetKind::Process => "Print",
            PresetKind::Filament => "Filament",
        }
    }

    /// The kind a settings location's rows belong to, when it is one a preset holds.
    ///
    /// `Engine` and the object-level locations are not preset scopes: no preset file holds
    /// them, and pretending one did would write a file that overwrites itself.
    pub fn from_location(location: &str) -> Option<PresetKind> {
        match location {
            "Printer" => Some(PresetKind::Machine),
            "Print" => Some(PresetKind::Process),
            "Filament" => Some(PresetKind::Filament),
            _ => None,
        }
    }
}

/// What the panel asks the window to do, because a panel cannot open a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelEvent {
    /// Edit the settings behind one preset row: `Printer`, `Print` or `Filament`.
    EditScope(String),
    /// A `Slice all plates` run finished: the shell puts the sentence in its toast, because
    /// the footer's one line already carries the summed cost (D79).
    Sliced(String),
}

/// A preset list the window draws: what it chooses, what it offers and where.
pub struct OpenMenu {
    pub kind: PresetKind,
    pub names: Vec<String>,
    pub current: String,
    pub anchor: Option<gpui::Bounds<gpui::Pixels>>,
}

/// One open preset list: which of the three it chooses, and where the row that opened it
/// sits, so the list lands under the row rather than in a corner of the window.
struct PresetMenu {
    kind: PresetKind,
    anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}

impl gpui::EventEmitter<PanelEvent> for SlicePanel {}

pub struct SlicePanel {
    document: Entity<Document>,
    /// Where a finished preview goes: the viewport draws it.
    preview: Entity<ToolpathState>,
    /// The directory the library was pinned to, when it was (tests, `NEXTLAYER_BUNDLE`);
    /// `None` means "discover this machine's own", which is what a reload repeats.
    library_root: Option<PathBuf>,
    /// The bundle the interface offers. Until a settings UI exists (Stage 7B) its
    /// three name lists are cycled with `‹ ›` next to the Slice button.
    library: Result<PresetLibrary, String>,
    /// Names of the three chosen presets, inside `library`.
    machine: String,
    process: String,
    filament: String,
    /// The profile to slice with, or why it could not be loaded.
    profile: Result<Profile, String>,
    /// What the three presets spell out, by dialect name: the settings panel shows these
    /// as the value of a row that has not been changed.
    values: BTreeMap<String, String>,
    /// The settings the person changed. Owned here because this is the one thing that
    /// slices: the panel edits these, and nothing else can disagree about what will be
    /// printed.
    overrides: Overrides,
    state: State,
    /// Which autoslice timer is current: a later edit supersedes an earlier one's timer.
    autoslice_serial: u64,
    /// Where the last result was written, if it was saved.
    saved_path: Option<PathBuf>,
    /// Where the plate was last saved as a project, if it was.
    saved_project: Option<PathBuf>,
    /// Paths to write as soon as a slice completes, for `--save-gcode` / `--save-project`.
    auto_gcode: Option<PathBuf>,
    auto_project: Option<PathBuf>,
    /// Why the last save failed, until the next attempt.
    save_error: Option<String>,
    /// Whether this panel remembers the preset choice in the config file. False for a panel
    /// built on an explicit library, which is how the tests stay hermetic.
    remember: bool,
    /// Something the bed change had to do, shown with the result.
    notice_bed: Option<String>,
    /// Whether a profile has ever set the plate. The first one is not a *change*: the model
    /// was placed for the plate the document started with, and moving it on the first frame
    /// would undo an import or a deliberate drag before the person has seen either.
    bed_adopted: bool,
    /// The preset list a click opened, if any.
    menu: Option<PresetMenu>,
    /// Where each row was last drawn, so its list opens under it.
    machine_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    process_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    filament_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}

enum State {
    Idle,
    Running(Running),
    /// Boxed: a result is a file's worth of G-code and the layer map, and an `Idle` panel has
    /// no business carrying its size around.
    Done(Box<Done>),
}

struct Running {
    progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    /// One message per run: every plate the job sliced, in plate order (D79).
    rx: Receiver<Vec<PlateSlice>>,
    started: Instant,
    started_revision: u64,
    /// Keeps the repaint ticker alive; dropping it stops the ticker.
    _ticker: Task<()>,
}

impl Running {
    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn objects(&self) -> (u32, u32) {
        (
            self.progress.planned.load(Ordering::Relaxed),
            self.progress.total.load(Ordering::Relaxed),
        )
    }

    /// How many plates the run has finished, out of how many it will slice.
    fn plates(&self) -> (u32, u32) {
        (
            self.progress.plates_done.load(Ordering::Relaxed),
            self.progress.plates.load(Ordering::Relaxed),
        )
    }
}

#[derive(Default)]
struct Progress {
    planned: AtomicU32,
    total: AtomicU32,
    /// Finished plates, out of the plates this run will slice.
    plates_done: AtomicU32,
    plates: AtomicU32,
}

/// One plate's slice: what `Slice all plates` collects, and what a single-plate run is a list
/// of one.
struct PlateSlice {
    plate: PlateId,
    name: String,
    result: Result<SliceResult, String>,
    /// The line index of each layer's `;LAYER_CHANGE`, in layer order, for the preview's
    /// G-code window (D77). Empty for a failed slice.
    layer_lines: Vec<usize>,
}

impl PlateSlice {
    fn new(plate: PlateId, name: String, result: Result<SliceResult, String>) -> Self {
        let layer_lines = match &result {
            Ok(slice) => layer_change_lines(&slice.gcode),
            Err(_) => Vec::new(),
        };
        Self {
            plate,
            name,
            result,
            layer_lines,
        }
    }

    fn ok(&self) -> Option<&SliceResult> {
        self.result.as_ref().ok()
    }
}

/// What a run covered, summed the way Qt's batch message sums it: layers, moves, grams and
/// seconds are totals across the plates that sliced, not the active plate's numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Totals {
    plates: usize,
    sliced: usize,
    layers: usize,
    moves: usize,
    grams: Option<f64>,
    seconds: f64,
    /// Wall time the plates took, summed: a batch's footer line reports the job, not its last
    /// plate.
    elapsed_ms: f64,
}

struct Done {
    /// Every plate the run produced, in plate order. A single-plate run has one entry.
    plates: Vec<PlateSlice>,
    /// Which entry the rest of the window reads: the plate that is active now.
    current: usize,
    totals: Totals,
    cancelled: bool,
    /// The document revision the slice was started from. Compared live, so a result
    /// turns stale the moment the plate changes, not only while the job ran.
    started_revision: u64,
}

impl Done {
    /// The entry the window is looking at.
    fn entry(&self) -> Option<&PlateSlice> {
        self.plates.get(self.current)
    }

    /// The entry's result: `Some` only when that plate sliced.
    fn slice(&self) -> Option<&SliceResult> {
        self.entry().and_then(PlateSlice::ok)
    }

    /// More than one plate was sliced: the footer's numbers are totals, not one plate's.
    fn is_batch(&self) -> bool {
        self.plates.len() > 1
    }

    /// True when every plate the run produced has a result.
    fn all_sliced(&self) -> bool {
        self.totals.sliced == self.plates.len() && !self.plates.is_empty()
    }
}

impl SlicePanel {
    /// Builds the panel from a named library directory instead of the machine's own.
    ///
    /// The tests use this: the panel otherwise reads whatever presets the person running the
    /// gate happens to have installed, which makes a test that asserts preset names a test
    /// of the machine rather than of the code.
    pub fn open(
        root: Option<PathBuf>,
        cx: &mut Context<Self>,
        document: Entity<Document>,
        preview: Entity<ToolpathState>,
    ) -> Self {
        // The presets this machine actually has: the Qt application's own store when it is
        // installed (real machines, real materials), otherwise the demo bundle this
        // repository ships, so a clone still slices.
        // An explicit library is a test's library: it neither reads nor writes the remembered
        // preset choice, so a test cannot pick up (or leave behind) the machine's own.
        let remember = root.is_none();
        let library_root = root.clone();
        let library = match root {
            Some(root) => PresetLibrary::discover(root).map_err(|error| error.to_string()),
            None => PresetLibrary::discover_default().map_err(|error| error.to_string()),
        };
        // What was sliced with last time, then the first of each list: a library is
        // somebody's, and guessing a name it does not contain would make the panel look
        // broken.
        let (machine, process, filament) = match &library {
            // The remembered name is a *preference*, so it goes through `pick` like any
            // other: a name from a library that is no longer installed must fall back to one
            // the library has, not leave the panel showing a profile that cannot resolve.
            Ok(library) => (
                pick(
                    &library.machines(),
                    &remembered(remember, "machine").unwrap_or_else(|| DEFAULT_MACHINE.to_owned()),
                ),
                pick(
                    &library.processes(),
                    &remembered(remember, "process").unwrap_or_else(|| DEFAULT_PROCESS.to_owned()),
                ),
                pick(
                    &library.filaments(),
                    &remembered(remember, "filament")
                        .unwrap_or_else(|| DEFAULT_FILAMENT.to_owned()),
                ),
            ),
            Err(_) => (
                DEFAULT_MACHINE.to_string(),
                DEFAULT_PROCESS.to_string(),
                DEFAULT_FILAMENT.to_string(),
            ),
        };
        let overrides = Overrides::new();
        let profile = library.as_ref().map_err(Clone::clone).and_then(|library| {
            library
                .resolve_with(&machine, &process, &filament, &overrides)
                .map_err(|error| error.to_string())
        });
        let values = library
            .as_ref()
            .ok()
            .and_then(|library| library.values(&machine, &process, &filament).ok())
            .unwrap_or_default();
        let mut panel = Self {
            document,
            preview,
            library_root,
            library,
            machine,
            process,
            filament,
            profile,
            values,
            overrides,
            state: State::Idle,
            autoslice_serial: 0,
            saved_path: None,
            saved_project: None,
            auto_gcode: None,
            auto_project: None,
            save_error: None,
            remember,
            notice_bed: None,
            bed_adopted: false,
            menu: None,
            machine_anchor: Default::default(),
            process_anchor: Default::default(),
            filament_anchor: Default::default(),
        };
        panel.adopt_bed(cx);
        panel
    }

    /// Puts the resolved profile's plate into the document.
    ///
    /// This is the loop D30 promised: the plate the viewport draws is the plate the
    /// profile prints on. A profile whose bed cannot be expressed is left unresolved
    /// rather than drawn in the wrong frame.
    fn adopt_bed(&mut self, cx: &mut Context<Self>) {
        let Ok(profile) = &self.profile else {
            return;
        };
        let (width, depth, margin) = match profile.bed_mm() {
            Ok((width, depth)) => (width, depth, profile.plate_margin_mm()),
            Err(error) => {
                self.profile = Err(error.to_string());
                return;
            }
        };
        let bed = Bed::new(width, depth).with_margin(margin);
        // The first plate a profile sets is not a *change*: whoever loaded the model placed
        // it for the plate the document started with, and moving it on the first frame would
        // undo an import before the person has seen it. A plate that changes later is a
        // machine switch, and a smaller machine leaves the model hanging off it — so it is
        // put back on, and the panel says it happened.
        let first = !self.bed_adopted;
        self.bed_adopted = true;
        let moved = self.document.update(cx, |document, cx| {
            if document.bed() == bed {
                0
            } else {
                document.set_bed(bed);
                if first {
                    return 0;
                }
                let off = document.objects_off_bed().len();
                if off > 0 {
                    document.place_all_on_bed();
                }
                cx.notify();
                off
            }
        });
        if moved > 0 {
            self.notice_bed = Some(if moved == 1 {
                "1 object moved onto the plate after the machine changed".to_string()
            } else {
                format!("{moved} objects moved onto the plate after the machine changed")
            });
        }
    }

    /// Moves one preset selection by `step` places, wrapping, and re-resolves.
    ///
    /// Re-resolving resizes the plate and drops the preview: a slice of the previous
    /// profile is not a slice of this one.
    /// Moves one selection by `step` places, wrapping.
    ///
    /// The rows open a list now; this stays for the keyboard (and for the tests that check
    /// wrapping), which is why it is not dead even when nothing draws it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn cycle_preset(&mut self, kind: PresetKind, step: i32, cx: &mut Context<Self>) {
        let Ok(library) = &self.library else {
            return;
        };
        let (names, current) = match kind {
            PresetKind::Machine => (library.machines(), self.machine.clone()),
            PresetKind::Process => (library.processes(), self.process.clone()),
            PresetKind::Filament => (library.filaments(), self.filament.clone()),
        };
        if names.is_empty() {
            return;
        }
        let index = names.iter().position(|name| *name == current).unwrap_or(0) as i32;
        let next = (index + step).rem_euclid(names.len() as i32) as usize;
        self.choose_preset(kind, &names[next].clone(), cx);
    }

    /// Takes the print setup a project file carried (D101), and says what it did.
    ///
    /// Qt's rule, from `main.qml`'s `onRememberedPrinterMissing`: use the presets the file names
    /// when this library has them, and say so plainly when it does not, rather than silently
    /// slicing someone else's plates on the machine that happens to be open. A name the library
    /// does not have is **not** forced onto the panel — `choose_preset` refuses those anyway, and
    /// a profile that resolves to nothing is worse than one that resolves to the wrong printer.
    pub fn adopt_print_setup(
        &mut self,
        setup: &nextlayer_hfw::project::PrintSetup,
        cx: &mut Context<Self>,
    ) -> String {
        let wanted = [
            (PresetKind::Machine, setup.printer.as_str()),
            (PresetKind::Process, setup.process.as_str()),
            (PresetKind::Filament, setup.filament.as_str()),
        ];
        let mut applied = Vec::new();
        let mut missing = Vec::new();
        for (kind, name) in wanted {
            if name.is_empty() {
                continue;
            }
            if !self
                .preset_names_for(kind)
                .iter()
                .any(|entry| entry == name)
            {
                missing.push(name.to_owned());
                continue;
            }
            if self.preset_name(kind) != name {
                self.choose_preset(kind, name, cx);
            }
            applied.push(name.to_owned());
        }
        if missing.is_empty() {
            if applied.is_empty() {
                "the project records no printer".to_string()
            } else {
                format!("set up for {}", applied.join(" · "))
            }
        } else {
            format!(
                "the project was set up for {}; this library has no {} — staying on {}",
                setup.description(),
                missing.join(", "),
                self.print_setup().description()
            )
        }
    }

    /// The three names in force, as the project file writes them.
    pub fn print_setup(&self) -> nextlayer_hfw::project::PrintSetup {
        nextlayer_hfw::project::PrintSetup {
            printer: self.machine.clone(),
            process: self.process.clone(),
            filament: self.filament.clone(),
        }
    }

    /// The names one selector row offers, in the bundle's order.
    pub fn preset_names_for(&self, kind: PresetKind) -> Vec<String> {
        match &self.library {
            Ok(library) => match kind {
                PresetKind::Machine => library.machines(),
                PresetKind::Process => library.processes(),
                PresetKind::Filament => library.filaments(),
            },
            Err(_) => Vec::new(),
        }
    }

    /// Where the presets came from, for a catalogue that names its own source.
    ///
    /// `None` when the library could not be read at all: a catalogue with no rows has to say
    /// that it has no rows rather than show an empty box.
    pub fn library_source(&self) -> Option<String> {
        self.library
            .as_ref()
            .ok()
            .map(|library| library.root().display().to_string())
    }

    /// The name in force for one row.
    pub fn preset_name(&self, kind: PresetKind) -> &str {
        match kind {
            PresetKind::Machine => &self.machine,
            PresetKind::Process => &self.process,
            PresetKind::Filament => &self.filament,
        }
    }

    /// Picks one preset by name and re-resolves everything that depends on it.
    ///
    /// The name is checked against the bundle: a list built from the bundle cannot offer a
    /// name the bundle does not have, but a saved choice or a stale click can, and resolving
    /// a name that is not there would leave the panel showing one profile and slicing
    /// another.
    pub fn choose_preset(&mut self, kind: PresetKind, name: &str, cx: &mut Context<Self>) {
        if !self
            .preset_names_for(kind)
            .iter()
            .any(|entry| entry == name)
        {
            return;
        }
        match kind {
            PresetKind::Machine => self.machine = name.to_owned(),
            PresetKind::Process => self.process = name.to_owned(),
            PresetKind::Filament => self.filament = name.to_owned(),
        }
        self.menu = None;
        if self.remember {
            crate::theme::config_set(
                match kind {
                    PresetKind::Machine => "machine",
                    PresetKind::Process => "process",
                    PresetKind::Filament => "filament",
                },
                name,
            );
        }

        if let Ok(library) = &self.library {
            self.profile = library
                .resolve_with(
                    &self.machine,
                    &self.process,
                    &self.filament,
                    &self.overrides,
                )
                .map_err(|error| error.to_string());
            self.values = library
                .values(&self.machine, &self.process, &self.filament)
                .unwrap_or_default();
        }
        self.saved_path = None;
        self.save_error = None;
        self.state = State::Idle;
        self.preview.update(cx, |preview, cx| {
            preview.clear();
            cx.notify();
        });
        self.adopt_bed(cx);
        cx.notify();
    }

    /// Opens the list for one row, remembering where the row sits.
    fn open_preset_menu(
        &mut self,
        kind: PresetKind,
        anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
        cx: &mut Context<Self>,
    ) {
        self.menu = Some(PresetMenu { kind, anchor });
        cx.notify();
    }

    /// The cell one row reports its screen rectangle into.
    ///
    /// The rows are drawn by the window now (they belong to the docked sidebar), and the list
    /// still opens under the row that asked for it, so the anchor cells stay here with the menu
    /// state that needs them.
    pub fn row_anchor(
        &self,
        kind: PresetKind,
    ) -> std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>> {
        match kind {
            PresetKind::Machine => self.machine_anchor.clone(),
            PresetKind::Process => self.process_anchor.clone(),
            PresetKind::Filament => self.filament_anchor.clone(),
        }
    }

    /// Opens the list for a row the window drew, with that row's rectangle.
    pub fn open_menu_for(
        &mut self,
        kind: PresetKind,
        anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
        cx: &mut Context<Self>,
    ) {
        self.open_preset_menu(kind, anchor, cx);
    }

    /// Closes the list without changing anything.
    pub fn close_preset_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Whether a preset list is open.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn preset_menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// The open list: what it chooses, the names it offers, the one in force, and the
    /// screen rectangle of the row it belongs under.
    ///
    /// The shell draws it, not this panel: a 300 px popup inside a 340 px column widened the
    /// whole workspace and pushed the settings panel off the right edge — a screenshot
    /// caught it. Popups belong to the window.
    pub fn open_menu(&self) -> Option<OpenMenu> {
        let menu = self.menu.as_ref()?;
        Some(OpenMenu {
            kind: menu.kind,
            names: self.preset_names_for(menu.kind),
            current: self.preset_name(menu.kind).to_owned(),
            anchor: menu.anchor.get(),
        })
    }

    /// The three chosen preset names. The panel renders the fields directly, so this
    /// accessor exists for the tests that check what a selector row moved to.
    #[cfg(test)]
    pub fn preset_names(&self) -> (String, String, String) {
        (
            self.machine.clone(),
            self.process.clone(),
            self.filament.clone(),
        )
    }

    /// The machine in force, for the settings page's own summary.
    pub fn machine_name(&self) -> &str {
        &self.machine
    }

    /// The process in force.
    pub fn process_name(&self) -> &str {
        &self.process
    }

    /// The material in force.
    pub fn filament_name(&self) -> &str {
        &self.filament
    }

    /// The settings the person has changed.
    /// The layer height the profile in force slices at, if one resolved.
    ///
    /// The object settings dialog needs it for a different reason than the panel does: a
    /// layer-height band restates this height outside the band it edits, so a band cannot be
    /// built without knowing what the rest of the object prints at (D99).
    pub fn layer_height_mm(&self) -> Option<f64> {
        self.profile
            .as_ref()
            .ok()
            .map(|profile| profile.layer_height_mm())
    }

    pub fn overrides(&self) -> &Overrides {
        &self.overrides
    }

    /// The value the three presets spell out for one setting, if they spell one.
    pub fn preset_value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// The settings one scope spells out right now: the presets' values with the person's
    /// changes on top, and nothing else.
    ///
    /// A row nobody has set is left out on purpose. It resolves to the engine's default
    /// either way, and writing every default into somebody's preset file would freeze today's
    /// defaults into a profile that is meant to inherit them.
    pub fn scope_values(&self, kind: PresetKind) -> BTreeMap<String, String> {
        let location = kind.location();
        let mut out = BTreeMap::new();
        for row in settings::rows() {
            // The nozzle lives under Tool in HFW but on the machine preset in Qt.
            let nozzle = kind == PresetKind::Machine && row.name == "nozzle_diameter";
            if row.location != location && !nozzle {
                continue;
            }
            if let Some(value) = self.overrides.get(&row.name) {
                out.insert(row.name.clone(), value.to_owned());
                continue;
            }
            // The presets spell a setting in whichever dialect wrote them; the file this
            // writes is in the surface's own spelling, the one the settings page shows.
            let from_preset = self.values.get(&row.name).cloned().or_else(|| {
                self.values
                    .iter()
                    .find(|(key, _)| settings::surface_name(key) == Some(row.name.as_str()))
                    .map(|(_, value)| value.clone())
            });
            if let Some(value) = from_preset {
                out.insert(row.name.clone(), value);
            }
        }
        out
    }

    /// Saves one scope's settings as a new preset and makes it the one in force.
    ///
    /// The file is this application's own (see `nextlayer_hfw::library::own_root`), never the
    /// Qt application's store. The changes that were folded into the file stop being changes:
    /// they are the preset's own numbers now.
    pub fn save_preset_as(
        &mut self,
        kind: PresetKind,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        self.save_new_preset(kind, name.trim(), self.scope_values(kind), cx)
    }

    /// Use the same resolved bed as the viewport, including unsaved machine edits.
    pub fn machine_dimensions(&self) -> [f64; 3] {
        let (x, y) = self
            .profile
            .as_ref()
            .ok()
            .and_then(|profile| profile.bed_mm().ok())
            .unwrap_or((250., 210.));
        let z = self
            .scope_values(PresetKind::Machine)
            .get("max_print_height")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|z| z.is_finite() && *z > 0.)
            .unwrap_or(250.);
        [x.into(), y.into(), z]
    }

    /// Build the rectangle in the copy, not through set_override: neither typing
    /// dimensions nor a refused save should move the current plate or its objects.
    pub fn create_machine(
        &mut self,
        name: &str,
        [x, y, z]: [f64; 3],
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        let name = name.trim();
        if name.contains(['/', '\\']) || !name.chars().any(char::is_alphanumeric) {
            return Err("A printer name needs a letter or digit and cannot contain a slash".into());
        }
        if !(50.0..=2000.).contains(&x)
            || !(50.0..=2000.).contains(&y)
            || !(20.0..=2000.).contains(&z)
        {
            return Err("Use 50–2000 mm for X and Y, and 20–2000 mm for Z".into());
        }
        let mut values = self.scope_values(PresetKind::Machine);
        values.insert("bed_shape".into(), format!("0x0,{x}x0,{x}x{y},0x{y}"));
        values.insert("max_print_height".into(), z.to_string());
        self.save_new_preset(PresetKind::Machine, name, values, cx)
    }

    fn save_new_preset(
        &mut self,
        kind: PresetKind,
        name: &str,
        values: BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        let path = {
            let library = self.library.as_ref().map_err(|reason| reason.clone())?;
            if values.is_empty() {
                return Err(format!(
                    "nothing to save: no {} settings are set",
                    kind.location().to_lowercase()
                ));
            }
            let based_on = self.preset_name(kind).to_owned();
            library
                .save_preset(kind.library_kind(), name, Some(&based_on), &values)
                .map_err(|error| error.to_string())?
        };
        self.select_saved_preset(kind, name, cx)?;
        Ok(path)
    }

    fn select_saved_preset(
        &mut self,
        kind: PresetKind,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.reload_library();
        self.library.as_ref().map_err(Clone::clone)?;
        if !self.preset_names_for(kind).iter().any(|n| n == name) {
            return Err(format!("Saved '{name}' but could not reload it"));
        }
        // Resolve once, without letting an old bed override mask the new rectangle.
        self.overrides.reset_location(kind.location());
        if kind == PresetKind::Machine {
            self.overrides.reset("nozzle_diameter");
        }
        self.choose_preset(kind, name, cx);
        Ok(())
    }

    /// Whether the preset in force for one scope is one this application wrote.
    ///
    /// The reference offers Save, Rename and Delete only for a preset a person saved
    /// (PresetEditorDialog.qml, `root.currentIsUser`), and so does this: a preset that ships with
    /// the store has no file here to rewrite, rename or remove.
    pub fn preset_is_own(&self, kind: PresetKind) -> bool {
        self.library
            .as_ref()
            .is_ok_and(|library| library.is_own(kind.library_kind(), self.preset_name(kind)))
    }

    /// Writes the changes made on top of the preset in force into that preset's own file.
    ///
    /// The reference's Save: it differs from Save-as in one way that matters - the preset keeps
    /// its name, so the changes stop being "changes" without a second copy appearing in the
    /// list. Refused for a preset this application did not write, rather than silently falling
    /// back to Save-as: a press that says Save must not create a file.
    pub fn save_preset(
        &mut self,
        kind: PresetKind,
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        let name = self.preset_name(kind).to_owned();
        let path = {
            let library = self.library.as_ref().map_err(|reason| reason.clone())?;
            let values = self.scope_values(kind);
            if values.is_empty() {
                return Err(format!(
                    "nothing to save: no {} settings are set",
                    kind.location().to_lowercase()
                ));
            }
            library
                .overwrite_preset(kind.library_kind(), &name, &values)
                .map_err(|error| error.to_string())?
        };
        self.select_saved_preset(kind, &name, cx)?;
        Ok(path)
    }

    /// Renames the preset in force, and stays on it under its new name.
    pub fn rename_preset(
        &mut self,
        kind: PresetKind,
        to: &str,
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        let from = self.preset_name(kind).to_owned();
        let to = to.trim().to_owned();
        let path = {
            let library = self.library.as_ref().map_err(|reason| reason.clone())?;
            library
                .rename_preset(kind.library_kind(), &from, &to)
                .map_err(|error| error.to_string())?
        };
        self.reload_library();
        // The old name is gone, so the panel has to be pointed at the new one explicitly:
        // `choose_preset` on a name the library no longer offers would leave the row empty.
        self.choose_preset(kind, &to, cx);
        Ok(path)
    }

    /// Deletes the preset in force and falls back to the first the library still offers.
    ///
    /// The fallback is the point: a deleted preset that stayed on screen would be a name with no
    /// file behind it, and the next slice would report a missing preset instead of just working.
    pub fn delete_preset(
        &mut self,
        kind: PresetKind,
        cx: &mut Context<Self>,
    ) -> Result<PathBuf, String> {
        let name = self.preset_name(kind).to_owned();
        let path = {
            let library = self.library.as_ref().map_err(|reason| reason.clone())?;
            library
                .delete_preset(kind.library_kind(), &name)
                .map_err(|error| error.to_string())?
        };
        // The overrides that belonged to the deleted preset go with it: they were changes made
        // on top of numbers that no longer exist, and keeping them would slice with a preset
        // nobody can see.
        if self.overrides.count_in(kind.location()) > 0 {
            let mut next = self.overrides.clone();
            next.reset_location(kind.location());
            self.apply_overrides(next, cx);
        }
        self.reload_library();
        if let Some(fallback) = self.preset_names_for(kind).first().cloned() {
            self.choose_preset(kind, &fallback, cx);
        }
        Ok(path)
    }
    /// Where a saved preset will be written, for the editor card to say.
    pub fn preset_save_dir(&self) -> Option<String> {
        self.library
            .as_ref()
            .ok()
            .and_then(|library| library.write_dir())
            .map(|dir| dir.display().to_string())
    }

    pub fn saved_values(
        &self,
        kind: PresetKind,
        name: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        self.library
            .as_ref()
            .map_err(Clone::clone)?
            .preset_values(kind.library_kind(), name)
    }

    pub fn shared_preset(&self, kind: PresetKind) -> Result<String, String> {
        self.library
            .as_ref()
            .map_err(Clone::clone)?
            .shared_preset(kind.library_kind(), self.preset_name(kind))
    }

    /// Add to the list without switching the active profile or losing unsaved changes.
    pub fn import_preset(
        &mut self,
        preset: &nextlayer_hfw::import::Imported,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.library
            .as_ref()
            .map_err(Clone::clone)?
            .save_preset(
                preset.kind,
                &preset.name,
                preset.based_on.as_deref(),
                &preset.values,
            )
            .map_err(|error| error.to_string())?;
        self.reload_library();
        cx.notify();
        self.library.as_ref().map_err(Clone::clone)?;
        Ok(())
    }

    fn reload_library(&mut self) {
        self.library = match &self.library_root {
            Some(root) => PresetLibrary::discover(root).map_err(|error| error.to_string()),
            None => PresetLibrary::discover_default().map_err(|error| error.to_string()),
        };
    }

    /// What will actually be used for one setting: the person's value when there is
    /// one, otherwise the presets'.
    pub fn effective_value<'a>(&'a self, name: &'a str, default: &'a str) -> &'a str {
        self.overrides
            .get(name)
            .or_else(|| self.preset_value(name))
            .unwrap_or(default)
    }

    /// Changes one setting, and re-resolves so the profile that slices carries it.
    ///
    /// The re-resolve is the point: a value kept for display would let the panel say one
    /// thing and the G-code another.
    pub fn set_override(
        &mut self,
        name: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let mut next = self.overrides.clone();
        next.set(name, value)?;
        self.apply_overrides(next, cx);
        Ok(())
    }

    /// Puts one setting back to its preset value.
    pub fn reset_override(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut next = self.overrides.clone();
        if next.reset(name) {
            self.apply_overrides(next, cx);
        }
    }

    fn apply_overrides(&mut self, next: Overrides, cx: &mut Context<Self>) {
        // Qt's autoslice preference: once a plate has been sliced, changing a setting
        // slices it again (after a short delay, so a run of edits is one job).
        let was_sliced = matches!(self.state, State::Done(_));
        // A job already running is a job of the *old* settings: stop it rather than let it
        // finish into a result nobody will keep. It was slicing numbers that are no longer
        // on screen.
        if let State::Running(running) = &self.state {
            running.cancel.store(true, Ordering::Relaxed);
        }
        self.overrides = next;
        if let Ok(library) = &self.library {
            self.profile = library
                .resolve_with(
                    &self.machine,
                    &self.process,
                    &self.filament,
                    &self.overrides,
                )
                .map_err(|error| error.to_string());
        }
        // The plate can move when a change touches the skirt or the bed, and a preview
        // describes a plan that no longer exists.
        self.adopt_bed(cx);
        self.saved_path = None;
        self.save_error = None;
        self.state = State::Idle;
        self.preview.update(cx, |preview, cx| {
            preview.clear();
            cx.notify();
        });
        if was_sliced && crate::theme::autoslice() {
            self.autoslice_serial = self.autoslice_serial.wrapping_add(1);
            let serial = self.autoslice_serial;
            // Qt's autosliceDelay is 900 ms; a burst of edits is one slice.
            cx.spawn(async move |panel: gpui::WeakEntity<SlicePanel>, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(900))
                    .await;
                let _ = panel.update(cx, |panel, cx| {
                    if panel.autoslice_serial == serial && crate::theme::autoslice() {
                        panel.start(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The profile the panel will slice with, for the panel and the status bar.
    pub fn profile_label(&self) -> String {
        match &self.profile {
            Ok(profile) => profile.label(),
            Err(error) => format!("no profile: {error}"),
        }
    }

    /// Starts a slice of the active plate.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.start_scope(cx, Scope::ActivePlate);
    }

    /// Starts `Slice all plates` (D79): every plate in the document, in order, on one thread.
    ///
    /// Qt's `SliceController::sliceAll` walks the plates in sequence, skips the empty ones and
    /// sums the results; a plate that cannot be sliced becomes its own row rather than failing
    /// the batch.
    pub fn start_all(&mut self, cx: &mut Context<Self>) {
        self.start_scope(cx, Scope::AllPlates);
    }

    fn start_scope(&mut self, cx: &mut Context<Self>, scope: Scope) {
        if self.is_running() {
            return;
        }
        let Ok(profile) = self.profile.clone() else {
            return;
        };
        // Every object hidden is a plate with nothing to print (D98). The engine says so —
        // "HFW refused the plate: every object on the plate is disabled" — but the person's own
        // word for it is "hidden", and the press is answered before a job is built.
        if self.document.read(cx).visible_objects().next().is_none()
            && !self.document.read(cx).objects().is_empty()
        {
            self.save_error = Some("every object on the plate is hidden".to_string());
            cx.notify();
            return;
        }

        // Everything is snapshotted on the UI thread: the job must describe the document as
        // it is now, and HFW slices whichever plate is active in the snapshot it is given, so
        // a batch is one snapshot per plate rather than one shared document.
        let (jobs, revision) = {
            let document = self.document.read(cx);
            let ids: Vec<PlateId> = match scope {
                Scope::ActivePlate => vec![document.plate_id()],
                Scope::AllPlates => document.plates().iter().map(|plate| plate.id()).collect(),
            };
            let jobs = ids
                .into_iter()
                .filter_map(|id| {
                    let plate = document.plate(id)?;
                    let mut snapshot = document.clone();
                    snapshot.set_active_plate(id);
                    let problem = if plate.objects().is_empty() {
                        Some("nothing to slice: the plate is empty".to_string())
                    } else {
                        // Slicing a part that hangs off the bed costs half a minute and comes
                        // back as a wall of engine text. Say it in one line, with the key that
                        // fixes it.
                        let off_bed = snapshot.objects_off_bed().len();
                        match off_bed {
                            0 => None,
                            1 => Some(
                                "1 object stands off the plate — press B in the viewport to put \
                                 them on the bed"
                                    .to_string(),
                            ),
                            count => Some(format!(
                                "{count} objects stand off the plate — press B in the viewport \
                                 to put them on the bed"
                            )),
                        }
                    };
                    Some(PlateJob {
                        plate: id,
                        name: plate.name().to_owned(),
                        snapshot: problem.is_none().then_some(snapshot),
                        problem,
                    })
                })
                .collect::<Vec<_>>();
            (jobs, document.revision())
        };

        let slice_count = jobs.iter().filter(|job| job.problem.is_none()).count();
        let answered = jobs;
        if slice_count == 0 {
            // Nothing can be sliced: the panel says why per plate, without a thread and
            // without pretending to start a job.
            let slices = answered
                .into_iter()
                .map(|job| {
                    PlateSlice::new(
                        job.plate,
                        job.name,
                        Err(job
                            .problem
                            .unwrap_or_else(|| "nothing to slice".to_string())),
                    )
                })
                .collect();
            let active = self.document.read(cx).plate_id();
            let done = done_from(slices, false, revision, active, self.filament_density());
            self.state = State::Done(Box::new(done));
            cx.notify();
            return;
        }

        // A new job invalidates the preview on screen: it describes the previous plan.
        self.preview.update(cx, |preview, cx| {
            preview.clear();
            cx.notify();
        });

        let (tx, rx) = mpsc::channel();
        let progress = Arc::new(Progress::default());
        progress.plates.store(slice_count as u32, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));

        {
            let progress = progress.clone();
            let cancel = cancel.clone();
            // A plain OS thread on purpose: this is CPU work with no async I/O, and
            // it must not be able to block the foreground executor.
            std::thread::Builder::new()
                .name("nextlayer-slice".to_string())
                .spawn(move || {
                    let mut slices = Vec::new();
                    // In plate order: a plate that cannot be sliced keeps its place in the
                    // list, so the panel's rows and the document's plates agree.
                    for job in answered {
                        if let Some(problem) = job.problem {
                            slices.push(PlateSlice::new(job.plate, job.name, Err(problem)));
                            continue;
                        }
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let Some(snapshot) = job.snapshot else {
                            continue;
                        };
                        progress.planned.store(0, Ordering::Relaxed);
                        progress.total.store(0, Ordering::Relaxed);
                        // The engine is a dependency, and a dependency can panic: HFW's
                        // support generator overflows a `usize` on some rotated plates (found
                        // 2026-12-06, `support/src/lib.rs:823`, Benchy turned 15/45 degrees
                        // with supports on). Catching it here turns "the slice thread died" —
                        // which says nothing — into the panic's own sentence, and keeps the
                        // thread alive so the remaining plates still slice (D100).
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            slice_document_with_progress(&snapshot, &profile, |planned, total| {
                                progress.planned.store(planned as u32, Ordering::Relaxed);
                                progress.total.store(total as u32, Ordering::Relaxed);
                                !cancel.load(Ordering::Relaxed)
                            })
                        }))
                        .map_err(engine_panicked)
                        .and_then(|result| result.map_err(|error| error.to_string()));
                        progress.plates_done.fetch_add(1, Ordering::Relaxed);
                        slices.push(PlateSlice::new(job.plate, job.name, result));
                    }
                    // The receiver is gone if the panel was closed; nothing to do then.
                    let _ = tx.send(slices);
                })
                .expect("spawning the slice thread");
        }

        // The ticker is the panel's only wake-up: nothing else notifies it when the
        // background thread finishes.
        let executor = cx.background_executor().clone();
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                executor.timer(Duration::from_millis(TICK_MS)).await;
                let finished = this
                    .update(cx, |panel, cx| {
                        let finished = panel.poll(cx);
                        cx.notify();
                        finished
                    })
                    .unwrap_or(true);
                if finished {
                    break;
                }
            }
        });

        self.saved_path = None;
        self.save_error = None;
        self.state = State::Running(Running {
            progress,
            cancel,
            rx,
            started: Instant::now(),
            started_revision: revision,
            _ticker: ticker,
        });
        cx.notify();
    }

    /// Asks the job to stop. It lands between objects, not mid-object (HFW's
    /// granularity), so the panel stays in `Running` until the job answers.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let State::Running(running) = &self.state {
            running.cancel.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    /// Collects the result if it has arrived. Returns whether the job is over.
    pub fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let State::Running(running) = &self.state else {
            return true;
        };
        let slices = match running.rx.try_recv() {
            Ok(slices) => slices,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                let revision = running.started_revision;
                self.state = State::Done(Box::new(Done {
                    plates: vec![PlateSlice::new(
                        PlateId::default(),
                        String::new(),
                        Err(
                            "the slice thread stopped without an answer; the log says why"
                                .to_string(),
                        ),
                    )],
                    current: 0,
                    totals: Totals::default(),
                    cancelled: false,
                    started_revision: revision,
                }));
                return true;
            }
        };
        let started_revision = running.started_revision;
        let cancelled = running.cancel.load(Ordering::Relaxed);
        let active = self.document.read(cx).plate_id();
        let succeeded = slices.first().is_some_and(|slice| slice.result.is_ok());
        // The state has to change before anything that reads the result runs: saves and
        // the preview both ask `result()`, and a result the panel does not hold yet is a
        // result nobody can write.
        let done = Box::new(done_from(
            slices,
            cancelled,
            started_revision,
            active,
            self.filament_density(),
        ));
        self.state = State::Done(done);

        if succeeded && let Some(result) = self.result() {
            // One slice, one truth: the preview and the files come from the same job.
            let toolpath = result.toolpath.clone();
            self.preview.update(cx, |preview, cx| {
                preview.set(toolpath);
                cx.notify();
            });
        }
        if let State::Done(done) = &self.state
            && done.is_batch()
        {
            // Qt puts its batch sentence in the footer; the footer's line here is the summed
            // cost, so the sentence goes to the toast instead of being unreadable nowhere.
            cx.emit(PanelEvent::Sliced(self.status_text(cx)));
        }
        if succeeded {
            // Command-line saves happen here, on a finished slice, so they cannot write
            // a partial file.
            let mut wrote = false;
            if let Some(path) = self.auto_gcode.take() {
                wrote = true;
                match self.save_gcode_path(&path, cx) {
                    // A headless run has no panel to look at, so the terminal gets the
                    // path as well.
                    Ok(path) => eprintln!("nextlayer: wrote {}", path.display()),
                    Err(message) => {
                        eprintln!("nextlayer: {message}");
                        self.save_error = Some(message);
                        // A scripted run that failed to write must not report success.
                        std::process::exit(1);
                    }
                }
            }
            if let Some(path) = self.auto_project.take() {
                wrote = true;
                match self.save_project_path(&path, cx) {
                    Ok(path) => eprintln!("nextlayer: wrote {}", path.display()),
                    Err(message) => {
                        eprintln!("nextlayer: {message}");
                        self.save_error = Some(message);
                        std::process::exit(1);
                    }
                }
            }
            if wrote {
                // A launch that names a file to write is a scripted run: it has done the
                // job it was asked for, so it returns instead of sitting in an event loop
                // nothing will ever close. Without this the process wrote a complete file
                // and then hung until timeout killed it, and a caller could not tell
                // success from failure.
                cx.quit();
            }
        }
        true
    }

    /// Points the result at a plate that a batch sliced, so switching plates shows that
    /// plate's numbers and toolpath instead of an empty preview.
    ///
    /// Returns whether the batch had anything for it.
    pub fn adopt_plate(&mut self, plate: PlateId, cx: &mut Context<Self>) -> bool {
        let State::Done(done) = &mut self.state else {
            return false;
        };
        let Some(index) = done.plates.iter().position(|slice| slice.plate == plate) else {
            return false;
        };
        if index == done.current {
            return true;
        }
        done.current = index;
        let toolpath = done.slice().map(|result| result.toolpath.clone());
        if let Some(toolpath) = toolpath {
            self.preview.update(cx, |preview, cx| {
                preview.set(toolpath);
                cx.notify();
            });
        }
        cx.notify();
        true
    }

    /// The footer's left-hand line, and whether it is an error.
    ///
    /// Qt's `FooterBar.statusText`, in its order: `Slicing…`, else the last error, else the
    /// cost line once a slice exists, else nothing at all — the footer is empty before the
    /// first slice, not absent (D57). Staleness is this application's own fact and is only
    /// ever a suffix, because a result that is real but no longer describes the plate is not
    /// a failure.
    pub fn footer_line(&self, cx: &App) -> (String, bool) {
        match &self.state {
            State::Idle => (String::new(), false),
            State::Running(_) => ("Slicing…".to_string(), false),
            State::Done(done) => match done.entry().map(|entry| &entry.result) {
                // A cancelled run that produced nothing at all.
                None => ("Slice cancelled".to_string(), true),
                Some(Err(_)) if done.cancelled => ("Slice cancelled".to_string(), true),
                Some(Err(error)) => {
                    // A batch that partly failed says so, with the plate's own line first.
                    let line = format!("Slice failed: {}", first_line(error));
                    if done.is_batch() {
                        (
                            format!(
                                "{line} ({sliced} of {plates} plates sliced)",
                                sliced = done.totals.sliced,
                                plates = done.totals.plates
                            ),
                            true,
                        )
                    } else {
                        (line, true)
                    }
                }
                Some(Ok(result)) => {
                    let line = if done.is_batch() {
                        // Qt sums a batch: layers, moves, grams and time are totals across the
                        // plates that sliced, and the active plate's own cost line would report
                        // a fifth of the job.
                        cost_line_totals(result, &done.totals)
                    } else {
                        cost_line(result, self.filament_grams(result))
                    };
                    if self.is_stale(cx) {
                        (format!("{line} — stale"), false)
                    } else {
                        (line, false)
                    }
                }
            },
        }
    }

    /// The material's density in grams per cubic centimetre, when the preset says.
    ///
    /// The legend turns the preview's volumes into grams with it, so the row it prints and the
    /// footer's cost line are the same arithmetic on the same number.
    pub fn filament_density(&self) -> Option<f64> {
        let density = self
            .overrides
            .get("filament_density")
            .or_else(|| self.values.get("filament_density").map(String::as_str))?
            .trim()
            .parse::<f64>()
            .ok()?;
        (density > 0.0).then_some(density)
    }

    /// Grams of filament the job uses, when the material says what it weighs per cubic
    /// centimetre.
    ///
    /// HFW's verifier reports the volume the file deposits; mass is that times the material's
    /// density, which is a setting the filament preset spells (`filament_density`). No density
    /// means no grams: guessing PLA's 1.24 would be wrong for every other material, and Qt's
    /// cost line is read as a fact.
    pub fn filament_grams(&self, result: &SliceResult) -> Option<f64> {
        self.filament_density()
            .map(|density| result.report.volume_mm3 / 1000.0 * density)
    }

    /// The result of the last slice, if it produced one.
    pub fn result(&self) -> Option<&SliceResult> {
        match &self.state {
            State::Done(done) => done.slice(),
            _ => None,
        }
    }

    /// The G-code's 0-based line index where a layer starts, for the preview's window.
    pub fn layer_line(&self, layer: usize) -> Option<usize> {
        match &self.state {
            State::Done(done) => done
                .entry()
                .and_then(|entry| entry.layer_lines.get(layer).copied()),
            _ => None,
        }
    }

    /// `count` numbered lines of the G-code from `from`, as `(1-based number, text)`.
    ///
    /// The window is a view of the text the verifier checked, not a re-render: what the panel
    /// shows is what will be written to the file.
    pub fn gcode_lines(&self, from: usize, count: usize) -> Vec<(usize, &str)> {
        let State::Done(done) = &self.state else {
            return Vec::new();
        };
        let Some(result) = done.slice() else {
            return Vec::new();
        };
        result
            .gcode
            .lines()
            .enumerate()
            .skip(from)
            .take(count)
            .map(|(index, line)| (index + 1, line))
            .collect()
    }

    /// How many lines the G-code has.
    pub fn gcode_line_count(&self) -> usize {
        match &self.state {
            State::Done(done) => done
                .slice()
                .map(|result| result.gcode.lines().count())
                .unwrap_or(0),
            _ => 0,
        }
    }

    /// True when a slice is running right now.
    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    /// True when the plate or its profile has changed since the last result.
    ///
    /// A slice describes a snapshot. Once the document moves on, the result is still
    /// real, but it is no longer the file this plate would print — and saying so is
    /// the difference between a tool and a trap.
    pub fn is_stale(&self, cx: &App) -> bool {
        match &self.state {
            State::Done(done) => self.document.read(cx).revision() != done.started_revision,
            _ => false,
        }
    }

    /// Writes the verified G-code to an exact path.
    ///
    /// The text written is exactly the text HFW's verifier accepted: no
    /// post-processing here, so the file on disk is the file that was checked.
    pub fn save_gcode_path(&mut self, path: &Path, cx: &App) -> Result<PathBuf, String> {
        let Some(result) = self.result() else {
            return Err("nothing to save: slice the plate first".to_string());
        };
        // The plate's picture, as comment blocks in the prologue (D179). Comments only, so the
        // file is still the file HFW verified - the test checks that removing the blocks gives
        // that text back character for character.
        let document = self.document.read(cx);
        let blocks = thumbnail_blocks(document);
        let gcode = nextlayer_render::thumbnail::insert(&result.gcode, &blocks);
        std::fs::write(path, &gcode).map_err(|error| write_error(path, &error))?;
        self.saved_path = Some(path.to_path_buf());
        self.save_error = None;
        Ok(path.to_path_buf())
    }

    /// Saves into a directory under the model's name, for the tests.
    #[cfg(test)]
    pub fn save_to(&mut self, dir: &Path, cx: &App) -> Result<PathBuf, String> {
        let stem = self.first_object_name(cx);
        let path = gcode_path(dir, &stem);
        self.save_gcode_path(&path, cx)
    }

    /// Writes these paths as soon as a slice finishes: the command-line equivalent of
    /// pressing the two Save buttons, so a headless run can produce files.
    pub fn save_after_slice(&mut self, gcode: Option<PathBuf>, project: Option<PathBuf>) {
        self.auto_gcode = gcode;
        self.auto_project = project;
    }

    /// Asks the desktop where to save the plate, then writes it there.
    ///
    /// The dialog is the portal's: this application links no toolkit to get one. A
    /// cancelled dialog changes nothing, and a portal that is not there is reported
    /// instead of silently writing somewhere the user did not choose.
    pub fn save_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = download_dir();
        let suggested = suggested_name(&self.first_object_name(cx), "3mf");
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let answer = receiver.await;
            this.update_in(cx, |panel, _window, cx| {
                match answer {
                    Ok(Ok(Some(path))) => {
                        let path = ensure_extension(path, "3mf");
                        if let Err(message) = panel.save_project_path(&path, cx) {
                            panel.save_error = Some(message);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        panel.save_error =
                            Some(format!("the file dialog is not available: {error}"));
                    }
                    Err(_) => {
                        panel.save_error = Some("the file dialog closed unexpectedly".to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks the desktop where to save the G-code, then writes it there.
    pub fn save_gcode_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.result().is_none() {
            self.save_error = Some("nothing to save: slice the plate first".to_string());
            cx.notify();
            return;
        }
        let directory = download_dir();
        let suggested = suggested_name(&self.first_object_name(cx), "gcode");
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let answer = receiver.await;
            this.update_in(cx, |panel, _window, cx| {
                match answer {
                    Ok(Ok(Some(path))) => {
                        let path = ensure_extension(path, "gcode");
                        if let Err(message) = panel.save_gcode_path(&path, cx) {
                            panel.save_error = Some(message);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        panel.save_error =
                            Some(format!("the file dialog is not available: {error}"));
                    }
                    Err(_) => {
                        panel.save_error = Some("the file dialog closed unexpectedly".to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The name a save dialog suggests: the first object's, or "design".
    pub fn first_object_name(&self, cx: &App) -> String {
        self.document
            .read(cx)
            .objects()
            .first()
            .map(|object| object.name.clone())
            .unwrap_or_else(|| "design".to_string())
    }

    /// Saves the plate to an exact path, which is what the dialog and the tests share.
    pub fn save_project_path(&mut self, path: &Path, cx: &mut App) -> Result<PathBuf, String> {
        let Ok(profile) = self.profile.clone() else {
            return Err("no profile: cannot write a project yet".to_string());
        };
        let document = self.document.read(cx).clone();
        let written = document.save_stamp();
        // Every plate goes into the file, with its name and its lock (D82): a project that
        // dropped the plates nobody was looking at would be a save that loses work.
        // The three names travel with the file (D101): a project laid out for one machine, opened
        // on another machine's profile, is a project that slices with the wrong everything.
        save_document(
            &document,
            profile.settings(),
            path,
            Some(&self.print_setup()),
        )
        .map_err(|error| error.to_string())?;
        // What was written is the clone's stamp, not the live document's: an edit made while
        // the zip was being written is still unsaved (D96).
        self.document
            .update(cx, |document, _| document.mark_saved_at(written));
        self.saved_project = Some(path.to_path_buf());
        self.save_error = None;
        Ok(path.to_path_buf())
    }

    /// Where this document was last written, for the close guard's question and the status
    /// line. `None` until it has been saved once, which is what makes "save and close" open a
    /// file dialog instead of writing over a file that does not exist (D96).
    pub fn saved_project(&self) -> Option<&Path> {
        self.saved_project.as_deref()
    }

    /// Notes a project that was *opened* rather than saved: the path the close guard and the
    /// status line name, so "save and close" writes back to the file it came from.
    pub fn note_project(&mut self, path: &Path) {
        self.saved_project = Some(path.to_path_buf());
    }

    /// Saves the plate into a directory under its model's name. The dialog supplies an
    /// exact path; this is the seam the tests use and the fallback when a caller has a
    /// directory rather than a file name.
    #[cfg(test)]
    pub fn save_project_to(&mut self, dir: &Path, cx: &mut App) -> Result<PathBuf, String> {
        let stem = self.first_object_name(cx);
        let path = project_path(dir, &stem);
        self.save_project_path(&path, cx)
    }

    /// One line for the shell's status bar.
    pub fn status_text(&self, cx: &App) -> String {
        match &self.state {
            State::Idle => "Ready to slice".to_string(),
            State::Running(running) => {
                let (planned, total) = running.objects();
                let (done, plates) = running.plates();
                let seconds = running.elapsed().as_secs_f32();
                // A batch names the plate it is on: `Slicing… plate 2/3` is Qt's own wording,
                // and with three plates the object counter alone says nothing.
                let where_ = if plates > 1 {
                    format!("plate {}/{plates} · ", (done + 1).min(plates))
                } else {
                    String::new()
                };
                if total > 1 {
                    format!("Slicing… {where_}object {planned}/{total} · {seconds:.0} s")
                } else {
                    format!("Slicing… {where_}{seconds:.0} s")
                }
            }
            State::Done(done) => match done.entry().map(|entry| &entry.result) {
                None => "Slice cancelled".to_string(),
                Some(Err(_)) if done.cancelled => "Slice cancelled".to_string(),
                Some(Err(_)) if done.is_batch() && done.totals.sliced == 0 => {
                    "Slice failed: every plate is empty".to_string()
                }
                Some(Err(error)) => format!("Slice failed: {}", first_line(error)),
                Some(Ok(result)) if done.is_batch() => batch_text(done, result),
                Some(Ok(result)) if self.is_stale(cx) => format!(
                    "{} — stale: the plate changed since this slice",
                    result.summary()
                ),
                Some(Ok(result)) => result.summary(),
            },
        }
    }
}

/// What a run covers: the plate in front of the person, or every plate (D79).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    ActivePlate,
    AllPlates,
}

/// One plate, snapshotted for the worker thread: a document positioned on that plate, or the
/// reason it will not be sliced.
struct PlateJob {
    plate: PlateId,
    name: String,
    snapshot: Option<Document>,
    problem: Option<String>,
}

/// Builds the panel's `Done` from one plate's worth of slices.
///
/// `active` chooses which entry the window reads: a batch lands on the plate that is in front
/// of the person, not on the first one in the list.
fn done_from(
    slices: Vec<PlateSlice>,
    cancelled: bool,
    started_revision: u64,
    active: PlateId,
    density: Option<f64>,
) -> Done {
    let current = slices
        .iter()
        .position(|slice| slice.plate == active)
        .unwrap_or(0);
    let mut totals = Totals {
        plates: slices.len(),
        ..Totals::default()
    };
    let mut volume_mm3 = 0.0;
    for slice in &slices {
        let Ok(slice) = &slice.result else {
            continue;
        };
        totals.sliced += 1;
        totals.layers += slice.layers;
        totals.moves += slice.report.moves;
        totals.seconds += slice.est_seconds;
        totals.elapsed_ms += slice.elapsed_ms;
        volume_mm3 += slice.report.volume_mm3;
    }
    totals.grams = density.map(|density| volume_mm3 / 1000.0 * density);
    Done {
        plates: slices,
        current,
        totals,
        cancelled,
        started_revision,
    }
}

/// The line index of each layer's `;LAYER_CHANGE`, in layer order.
///
/// The preview's G-code window needs to find "the line that produced this layer", and the
/// writer's own markers are the only map there is: HFW's result carries no move→line table.
fn layer_change_lines(gcode: &str) -> Vec<usize> {
    gcode
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim_start().starts_with(";LAYER_CHANGE"))
        .map(|(index, _)| index)
        .collect()
}

/// A batch's cost line: the totals across the plates that sliced, in the footer's order.
///
/// Qt's `sliceAll` sums layers, moves, grams and time and publishes that one figure; the
/// active plate's own line would describe a fraction of the job.
fn cost_line_totals(result: &SliceResult, totals: &Totals) -> String {
    let minutes = totals.seconds / 60.0;
    let estimate = if minutes >= 60.0 {
        format!("~{:.1} h", minutes / 60.0)
    } else {
        format!("~{minutes:.0} min")
    };
    let mut parts = vec![estimate];
    if let Some(grams) = totals.grams {
        parts.push(format!("{grams:.1} g"));
    }
    parts.push(format!("{} layers", totals.layers));
    parts.push(format!("{} moves", totals.moves));
    let _ = result;
    parts.push(format!("{:.0} ms", totals.elapsed_ms));
    parts.push(format!(
        "{sliced} of {plates} plates",
        sliced = totals.sliced,
        plates = totals.plates
    ));
    parts.join("  ·  ")
}

/// The status bar's sentence for a batch, in Qt's wording.
fn batch_text(done: &Done, result: &SliceResult) -> String {
    let totals = &done.totals;
    let _ = result;
    if done.all_sliced() {
        format!(
            "Sliced all {plates} plates: {layers} layers, {moves} moves, {grams:.1} g",
            plates = totals.plates,
            layers = totals.layers,
            moves = totals.moves,
            grams = totals.grams.unwrap_or(0.0)
        )
    } else {
        format!(
            "Sliced {sliced} of {plates} plates: {layers} layers, {moves} moves, {grams:.1} g",
            sliced = totals.sliced,
            plates = totals.plates,
            layers = totals.layers,
            moves = totals.moves,
            grams = totals.grams.unwrap_or(0.0)
        )
    }
}

/// The cost line the footer carries, in Qt's order and with Qt's separator.
///
/// "How long, how much plastic, and then the numbers that are only interesting when
/// something looks wrong" — `FooterBar.qml`'s own words for the sequence. The estimate keeps
/// the wording the toast has always used (`~44 min`, `~1.2 h`) rather than inventing a second
/// spelling of the same number.
fn cost_line(result: &SliceResult, grams: Option<f64>) -> String {
    let minutes = result.est_seconds / 60.0;
    let estimate = if minutes >= 60.0 {
        format!("~{:.1} h", minutes / 60.0)
    } else {
        format!("~{minutes:.0} min")
    };
    let mut parts = vec![estimate];
    if let Some(grams) = grams {
        parts.push(format!("{grams:.1} g"));
    }
    parts.push(format!("{} layers", result.layers));
    parts.push(format!("{} moves", result.report.moves));
    parts.push(format!("{:.0} ms", result.elapsed_ms));
    parts.join("  ·  ")
}

/// The file a plate is saved as: the model's stem with `.3mf`.
#[cfg(test)]
pub fn project_path(dir: &Path, name: &str) -> PathBuf {
    gcode_path(dir, name).with_extension("3mf")
}

/// The plate's picture for the file's `; thumbnail` blocks: the active plate's triangles,
/// placed, hidden objects left out.
///
/// Both sizes are the ones the reference writes (48x48 and 300x300), small first. A render that
/// fails gives no blocks rather than a broken file: a comment block is a nicety, the G-code is the
/// point.
fn thumbnail_blocks(document: &nextlayer_core::Document) -> String {
    let mut triangles = Vec::new();
    for object in document.visible_objects() {
        let transform = object.transform();
        for chunk in object.mesh.positions.chunks(3) {
            if chunk.len() < 3 {
                break;
            }
            triangles.push([
                transform.transform_point3(glam::Vec3::from(chunk[0])),
                transform.transform_point3(glam::Vec3::from(chunk[1])),
                transform.transform_point3(glam::Vec3::from(chunk[2])),
            ]);
        }
    }
    if triangles.is_empty() {
        return String::new();
    }
    let mut images = Vec::new();
    for size in [48u32, 300] {
        match nextlayer_render::thumbnail::png(&triangles, size) {
            Ok(png) => images.push((size, png)),
            Err(reason) => {
                eprintln!("nextlayer: no thumbnail at {size} px: {reason}");
                return String::new();
            }
        }
    }
    nextlayer_render::thumbnail::blocks(&images)
}

/// A scratch preset store for the tests: three presets, written by this application's own
/// writer, so a test of preset handling does not read (or depend on) the machine's store.
#[cfg(test)]
pub fn scratch_store(name: &str) -> PathBuf {
    use nextlayer_hfw::library::{Kind, write_preset};
    let dir = std::env::temp_dir().join(format!("nextlayer-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let values = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    };
    write_preset(
        &dir,
        Kind::Machine,
        "Test 150",
        None,
        &values(&[
            ("bed_shape", "0x0,150x0,150x150,0x150"),
            ("nozzle_diameter", "0.4"),
            ("gcode_flavor", "klipper"),
        ]),
    )
    .expect("machine preset");
    write_preset(
        &dir,
        Kind::Process,
        "Test 0.2",
        None,
        &values(&[("layer_height", "0.2"), ("perimeters", "2")]),
    )
    .expect("process preset");
    write_preset(
        &dir,
        Kind::Filament,
        "Test PLA",
        None,
        &values(&[
            ("nozzle_temperature", "210"),
            ("bed_temperature", "60"),
            ("filament_type", "PLA"),
            ("filament_density", "1.24"),
        ]),
    )
    .expect("filament preset");
    dir
}

/// The file a design is saved as: the model's stem with `.gcode`.
#[cfg(test)]
pub fn gcode_path(dir: &Path, name: &str) -> PathBuf {
    let stem = Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or_else(|| "design".to_string());
    dir.join(format!("{stem}.gcode"))
}

/// A write failure that names the folder when the folder is the problem.
fn write_error(path: &Path, error: &std::io::Error) -> String {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() && !parent.is_dir() => {
            format!("the folder {} does not exist", parent.display())
        }
        _ => format!("could not write {}: {error}", path.display()),
    }
}

/// The first line of an engine message, for a one-line status field.
///
/// HFW writes thorough errors; they belong in the panel's detail block, not repeated
/// inside the status bar where they cannot be read.
fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or(message)
}

/// The preset name used last time, if the config file has one.
///
/// It is only *preferred*: `pick` falls back to the first name when the library no longer
/// has it, because a regenerated library renames machines, and a panel that shows nothing
/// because of a stale remembered name is worse than one that shows what it has.
fn remembered(remember: bool, key: &str) -> Option<String> {
    if !remember {
        return None;
    }
    crate::theme::config_get(key).filter(|value| !value.trim().is_empty())
}

/// The preferred name if the bundle has it, else the first one it does have.
fn pick(names: &[String], preferred: &str) -> String {
    names
        .iter()
        .find(|name| name.as_str() == preferred)
        .or_else(|| names.first())
        .cloned()
        .unwrap_or_default()
}

/// One preset row: `Machine  [ Demo Klipper 220  ⌄ ]`.
///
/// The Qt application puts a searchable combo box here, because a bundle holds several
/// machines and the row is the answer to "what will this slice with". The list opens under
/// the row it belongs to.
fn preset_row(
    kind: PresetKind,
    name: &str,
    available: bool,
    palette: crate::theme::Palette,
    anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    is_open: bool,
    cx: &Context<SlicePanel>,
) -> impl IntoElement {
    let report = anchor.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(Metrics::SPACING))
        .child(
            div()
                .w(px(64.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_dim))
                .child(kind.label()),
        )
        .child(
            div()
                .id(("preset-row", kind as usize))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .flex_1()
                .min_w(px(0.0))
                .h(px(Metrics::CONTROL_HEIGHT))
                .px(px(10.0))
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(palette.surface_container))
                .border_1()
                .border_color(rgb(if is_open {
                    palette.primary
                } else {
                    palette.edge
                }))
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(if available {
                            palette.text
                        } else {
                            palette.error
                        }))
                        .child(name.to_string()),
                )
                .child(crate::icons::icon(
                    "arrow_drop_down",
                    20.0,
                    palette.text_muted,
                ))
                // The row reports where it is, so its list opens underneath rather than at
                // the window's top-left corner.
                .child(
                    gpui::canvas(
                        move |bounds, _window, _cx| report.set(Some(bounds)),
                        |_bounds, _prepared, _window, _cx| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    if this.menu.as_ref().is_some_and(|menu| menu.kind == kind) {
                        this.close_preset_menu(cx);
                        return;
                    }
                    this.open_preset_menu(kind, anchor.clone(), cx);
                })),
        )
        .child(gear(kind, palette, cx))
}

/// The gear beside a preset row: edit the settings that preset is made of.
///
/// The Qt application puts the same control in the same place and opens its own preset
/// window. The point is the same: the numbers behind *this* preset, not a mixed list of
/// every setting the engine has.
fn gear(
    kind: PresetKind,
    palette: crate::theme::Palette,
    cx: &Context<SlicePanel>,
) -> impl IntoElement {
    let scope = match kind {
        PresetKind::Machine => "Printer",
        PresetKind::Process => "Print",
        PresetKind::Filament => "Filament",
    };
    div()
        .id(("preset-gear", kind as usize))
        .w(px(Metrics::CONTROL_HEIGHT))
        .h(px(Metrics::CONTROL_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(Metrics::RADIUS_SMALL))
        .bg(rgb(palette.surface_container))
        .cursor_pointer()
        .hover(move |button| button.bg(rgb(palette.surface_high)))
        .child(crate::icons::icon("settings", 18.0, palette.text_dim))
        .on_click(cx.listener(move |_this, _: &ClickEvent, _window, cx| {
            cx.emit(PanelEvent::EditScope(scope.to_owned()));
        }))
}

impl Render for SlicePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let status = self.status_text(cx);
        let profile = self.profile_label();

        let heading = |text: &'static str| {
            div()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_dim))
                .child(text)
        };
        let mut column = div()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            .gap(px(Metrics::SPACING))
            .px(px(Metrics::PANEL_PADDING))
            .py(px(Metrics::PANEL_PADDING))
            .border_t_1()
            .border_color(rgb(palette.edge))
            .child(heading("PROFILE"))
            .child(preset_row(
                PresetKind::Machine,
                &self.machine,
                self.library.is_ok(),
                palette,
                self.machine_anchor.clone(),
                self.menu
                    .as_ref()
                    .is_some_and(|menu| menu.kind == PresetKind::Machine),
                cx,
            ))
            .child(preset_row(
                PresetKind::Process,
                &self.process,
                self.library.is_ok(),
                palette,
                self.process_anchor.clone(),
                self.menu
                    .as_ref()
                    .is_some_and(|menu| menu.kind == PresetKind::Process),
                cx,
            ))
            .child(preset_row(
                PresetKind::Filament,
                &self.filament,
                self.library.is_ok(),
                palette,
                self.filament_anchor.clone(),
                self.menu
                    .as_ref()
                    .is_some_and(|menu| menu.kind == PresetKind::Filament),
                cx,
            ))
            .child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(profile),
            )
            .child(heading("SLICE"))
            // The buttons are in the footer, next to the cost they produce; the panel
            // keeps the profile and what the last job said.
            .child(
                div()
                    .text_size(px(TypeScale::SMALL))
                    .text_color(rgb(palette.text))
                    .child(status),
            );

        if let Some(notice) = &self.notice_bed {
            column = column.child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.primary))
                    .child(notice.clone()),
            );
        }

        if let State::Done(done) = &self.state {
            match done.entry().map(|entry| &entry.result) {
                Some(Ok(result)) => {
                    column = column
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(if result.is_verified() {
                                    palette.success
                                } else {
                                    palette.error
                                }))
                                .child(result.verification()),
                        )
                        .child(
                            div()
                                .text_size(px(TypeScale::CAPTION))
                                .text_color(rgb(palette.text_muted))
                                .child(format!(
                                    "{:.1} m filament · ~{:.0} min · sliced in {:.0} ms",
                                    result.filament_mm / 1000.0,
                                    result.est_seconds / 60.0,
                                    result.elapsed_ms
                                )),
                        );
                }
                Some(Err(error)) => {
                    column = column.child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.error))
                            .child(if done.cancelled {
                                "cancelled — no file was written".to_string()
                            } else {
                                error.clone()
                            }),
                    );
                }
                None => {}
            }
            // A batch lists its plates: which ones sliced, and what each one costs. Qt
            // reports the batch in one status line; a row per plate is the same information
            // where it can be read instead of truncated.
            if done.is_batch() {
                column = column.child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child(format!(
                            "{} of {} plates · {:.0} min · {:.1} m filament",
                            done.totals.sliced,
                            done.totals.plates,
                            done.totals.seconds / 60.0,
                            done.plates
                                .iter()
                                .filter_map(PlateSlice::ok)
                                .map(|slice| slice.filament_mm)
                                .sum::<f64>()
                                / 1000.0
                        )),
                );
                for (index, entry) in done.plates.iter().enumerate() {
                    let here = index == done.current;
                    let (mark, text, colour) = match entry.ok() {
                        Some(slice) => (
                            if here { "▸" } else { " " },
                            format!(
                                "{name}: {layers} layers · {:.0} min",
                                slice.est_seconds / 60.0,
                                name = entry.name,
                                layers = slice.layers
                            ),
                            if here { palette.text } else { palette.text_dim },
                        ),
                        None => (
                            if here { "▸" } else { " " },
                            format!(
                                "{name}: {why}",
                                name = entry.name,
                                why = entry
                                    .result
                                    .as_ref()
                                    .err()
                                    .map(|error| first_line(error).to_string())
                                    .unwrap_or_default()
                            ),
                            palette.error,
                        ),
                    };
                    column = column.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(6.0))
                            .text_size(px(TypeScale::CAPTION - 1.0))
                            .text_color(rgb(colour))
                            .child(mark.to_string())
                            .child(text),
                    );
                }
            }
        }

        if let Some(path) = &self.saved_path {
            column = column.child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.success))
                    .child(format!("saved to {}", path.display())),
            );
        }
        if let Some(path) = &self.saved_project {
            column = column.child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.success))
                    .child(format!("project saved to {}", path.display())),
            );
        }
        if let Some(error) = &self.save_error {
            column = column.child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.error))
                    .child(error.clone()),
            );
        }

        column
    }
}

#[cfg(test)]
mod chooser_tests {
    use super::*;
    use crate::preview::ToolpathState;
    use gpui::{AppContext, TestAppContext};
    use nextlayer_core::Document;

    fn panel(cx: &mut TestAppContext) -> Entity<SlicePanel> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        cx.update(|cx| {
            let document = cx.new(|_| Document::new());
            let preview = cx.new(|_| ToolpathState::new());
            cx.new(|cx| SlicePanel::open(Some(root), cx, document, preview))
        })
    }

    #[test]
    fn a_row_offers_the_bundles_own_names() {
        let mut app = TestAppContext::single();
        let panel = panel(&mut app);
        app.update(|cx| {
            let panel = panel.read(cx);
            let machines = panel.preset_names_for(PresetKind::Machine);
            assert!(
                machines.iter().any(|name| name == DEFAULT_MACHINE),
                "the demo machine is not offered: {machines:?}"
            );
            assert_eq!(panel.preset_name(PresetKind::Machine), DEFAULT_MACHINE);
        });
    }

    #[test]
    fn choosing_a_name_changes_what_will_slice() {
        let mut app = TestAppContext::single();
        let panel = panel(&mut app);
        // A machine other than the one in force: the demo bundle offers two, and the
        // process and filament lists hold one each.
        let machine = app.update(|cx| {
            let panel = panel.read(cx);
            let current = panel.preset_name(PresetKind::Machine).to_owned();
            panel
                .preset_names_for(PresetKind::Machine)
                .into_iter()
                .find(|name| *name != current)
                .expect("the bundle offers two machines")
        });
        let before = app.update(|cx| panel.read(cx).profile_label());
        let plate_before = app.update(|cx| {
            let bed = panel.read(cx).document.read(cx).bed();
            (bed.width_mm, bed.depth_mm)
        });
        panel.update(&mut app, |panel, cx| {
            panel.choose_preset(PresetKind::Machine, &machine, cx);
            assert_eq!(panel.preset_name(PresetKind::Machine), machine);
            assert!(
                !panel.preset_menu_open(),
                "choosing a name should close the list"
            );
        });
        let after = app.update(|cx| panel.read(cx).profile_label());
        assert_ne!(before, after, "the profile did not follow the choice");
        assert!(
            after.contains(&machine),
            "the profile should name the machine it resolved: {after}"
        );
        // The plate follows the machine: the other demo machine is 350 mm wide.
        let plate_after = app.update(|cx| {
            let bed = panel.read(cx).document.read(cx).bed();
            (bed.width_mm, bed.depth_mm)
        });
        assert_ne!(
            plate_before, plate_after,
            "the plate did not follow the machine: {plate_before:?} → {plate_after:?}"
        );
    }

    #[test]
    fn a_remembered_name_the_library_lost_falls_back() {
        // The whole reason the remembered choice goes through `pick`: switching from a
        // library that had `Demo Orca 350` to one that does not must land on a machine the
        // library has, not on a profile that cannot resolve. The fixture library is the one
        // that does not have it.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        assert_eq!(
            pick(&["Voron 2.4 350".to_owned()], "Demo Orca 350"),
            "Voron 2.4 350"
        );
        let _ = root;
    }

    #[test]
    fn a_name_the_bundle_does_not_have_is_ignored() {
        let mut app = TestAppContext::single();
        let panel = panel(&mut app);
        let before = app.update(|cx| panel.read(cx).preset_name(PresetKind::Machine).to_owned());
        panel.update(&mut app, |panel, cx| {
            panel.choose_preset(PresetKind::Machine, "No Such Printer", cx);
        });
        let after = app.update(|cx| panel.read(cx).preset_name(PresetKind::Machine).to_owned());
        assert_eq!(before, after, "an unknown name changed the selection");
    }
}

/// Saving a scope as a preset of its own: the file it writes and the panel state after.
#[cfg(test)]
mod save_tests {
    use super::*;
    use crate::preview::ToolpathState;
    use gpui::{AppContext, TestAppContext};
    use nextlayer_core::Document;
    use nextlayer_hfw::library::{Kind, Store};

    /// A small but real YAML store, written by the same writer the panel saves with, so a
    /// test does not depend on this machine's presets.
    fn store_root(name: &str) -> PathBuf {
        super::scratch_store(name)
    }

    fn panel(cx: &mut TestAppContext, root: PathBuf) -> Entity<SlicePanel> {
        cx.update(|cx| {
            let document = cx.new(|_| Document::new());
            let preview = cx.new(|_| ToolpathState::new());
            cx.new(|cx| SlicePanel::open(Some(root), cx, document, preview))
        })
    }

    /// The layer height the profile in force will slice at.
    fn layer_height(panel: &SlicePanel) -> f64 {
        panel
            .profile
            .as_ref()
            .map(|profile| profile.layer_height_mm())
            .unwrap_or(-1.0)
    }

    #[test]
    fn save_rename_and_delete_touch_only_this_application_s_own_presets() {
        // Through the panel, because that is where the three verbs meet the overrides: Save has
        // to fold them into the preset, Delete has to take them with it, and Rename has to leave
        // the panel on the preset it renamed.
        let mut app = TestAppContext::single();
        let dir = scratch_store("preset-verbs");
        let panel = panel(&mut app, dir.clone());

        // The fixture's presets were written straight into the store's directory, which is the
        // Qt application's own, so none of them is ours to edit - the shipped-preset test below
        // checks exactly that. This one starts the way a person does: by saving a preset, which
        // is the file all three verbs are allowed to touch.
        let name = panel.update(&mut app, |panel, cx| {
            panel
                .save_preset_as(PresetKind::Process, "Test 0.24", cx)
                .expect("save the first copy");
            panel.preset_name(PresetKind::Process).to_owned()
        });
        assert_eq!(name, "Test 0.24", "Save-as did not select what it wrote");
        panel.update(&mut app, |panel, _cx| {
            assert!(
                panel.preset_is_own(PresetKind::Process),
                "a preset this application just wrote is not editable"
            );
        });

        // Save: the change stops being a change, and no second preset appears.
        let before = app.update(|cx| panel.read(cx).preset_names_for(PresetKind::Process).len());
        panel.update(&mut app, |panel, cx| {
            panel
                .set_override("layer_height", "0.28", cx)
                .expect("layer height");
            panel.save_preset(PresetKind::Process, cx).expect("save");
        });
        app.update(|cx| {
            let panel = panel.read(cx);
            assert_eq!(
                panel.preset_names_for(PresetKind::Process).len(),
                before,
                "Save added a preset to the list"
            );
            assert!(
                !panel.overrides().is_set("layer_height"),
                "the saved change is still a change"
            );
            assert_eq!(panel.preset_value("layer_height"), Some("0.28"));
        });
        let store = Store::discover(&dir).expect("the store reads back");
        let preset = store
            .find(Kind::Process, "Test 0.24")
            .expect("the saved preset is still there");
        assert_eq!(
            nextlayer_hfw::library::preset_pairs(preset)
                .get("layer_height")
                .map(String::as_str),
            Some("0.28"),
            "Save did not write the file"
        );
        // And the preset it was copied from is untouched: Save writes one file.
        let shipped = store.find(Kind::Process, "Test 0.2").expect("the original");
        assert_eq!(
            nextlayer_hfw::library::preset_pairs(shipped)
                .get("layer_height")
                .map(String::as_str),
            Some("0.2")
        );
        // Rename: one file, the new name, and the panel follows it.
        panel.update(&mut app, |panel, cx| {
            panel
                .rename_preset(PresetKind::Process, "Test 0.28", cx)
                .expect("rename");
        });
        app.update(|cx| {
            let panel = panel.read(cx);
            assert_eq!(panel.preset_name(PresetKind::Process), "Test 0.28");
            assert!(
                panel
                    .preset_names_for(PresetKind::Process)
                    .iter()
                    .any(|name| name == "Test 0.28")
            );
            assert!(
                !panel
                    .preset_names_for(PresetKind::Process)
                    .iter()
                    .any(|name| name == "Test 0.24"),
                "the name it was renamed from is still in the list"
            );
        });

        // Delete: the file goes, the panel falls back to what is left, and the changes made on
        // top of the deleted preset go with it.
        panel.update(&mut app, |panel, cx| {
            panel
                .set_override("perimeters", "4", cx)
                .expect("perimeters");
            panel
                .delete_preset(PresetKind::Process, cx)
                .expect("delete");
        });
        app.update(|cx| {
            let panel = panel.read(cx);
            assert!(
                !panel
                    .preset_names_for(PresetKind::Process)
                    .iter()
                    .any(|name| name == "Test 0.28")
            );
            assert!(
                !panel.preset_names_for(PresetKind::Machine).is_empty(),
                "deleting a Print preset took the machines with it"
            );
            assert!(
                !panel.overrides().is_set("perimeters"),
                "a deleted preset left its changes behind"
            );
        });
        assert!(
            !dir.join(nextlayer_hfw::library::OWN_DIR)
                .join(nextlayer_hfw::library::preset_file_name(
                    Kind::Process,
                    "Test 0.28"
                ))
                .exists()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preset_that_ships_with_the_store_cannot_be_rewritten_or_removed() {
        // The gate the reference puts on the three buttons (`currentIsUser`): a preset outside
        // this application's own directory is not ours to change, and the panel says so before
        // anything is written.
        let mut app = TestAppContext::single();
        let dir = scratch_store("preset-not-ours");
        // A preset beside the store, in the store's own directory, as a shipped one would be.
        nextlayer_hfw::library::write_preset(
            &dir,
            Kind::Process,
            "Shipped 0.16",
            None,
            &[("layer_height".to_owned(), "0.16".to_owned())]
                .into_iter()
                .collect(),
        )
        .expect("the shipped preset");
        let panel = panel(&mut app, dir.clone());
        let results = panel.update(&mut app, |panel, cx| {
            panel.choose_preset(PresetKind::Process, "Shipped 0.16", cx);
            (
                panel.preset_is_own(PresetKind::Process),
                panel.save_preset(PresetKind::Process, cx).is_err(),
                panel
                    .rename_preset(PresetKind::Process, "Nope", cx)
                    .is_err(),
                panel.delete_preset(PresetKind::Process, cx).is_err(),
            )
        });
        assert_eq!(
            results,
            (false, true, true, true),
            "a shipped preset was offered an edit, or an edit was allowed"
        );
        // And the file is still there, unchanged.
        let store = Store::discover(&dir).expect("the store reads");
        let shipped = store
            .find(Kind::Process, "Shipped 0.16")
            .expect("the shipped preset survived");
        assert_eq!(
            nextlayer_hfw::library::preset_pairs(shipped)
                .get("layer_height")
                .map(String::as_str),
            Some("0.16")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_three_presets_of_a_store_resolve() {
        // The fixture the other tests in this module stand on: a store this application
        // wrote itself must slice, or a "saved preset does not work" report is really a
        // broken fixture.
        let mut app = TestAppContext::single();
        let dir = store_root("save-resolve");
        let panel = panel(&mut app, dir.clone());
        app.update(|cx| {
            let panel = panel.read(cx);
            assert_eq!(
                panel.preset_names(),
                (
                    "Test 150".to_owned(),
                    "Test 0.2".to_owned(),
                    "Test PLA".to_owned()
                )
            );
            assert!(
                !panel.profile_label().starts_with("no profile"),
                "the store did not resolve: {}",
                panel.profile_label()
            );
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_a_scope_writes_a_preset_and_makes_it_the_one_in_force() {
        let mut app = TestAppContext::single();
        let dir = store_root("save-as");
        let panel = panel(&mut app, dir.clone());

        // A change to a Print setting, and one to a Printer setting, so the test can see the
        // file keep to its own scope.
        panel.update(&mut app, |panel, cx| {
            panel
                .set_override("layer_height", "0.24", cx)
                .expect("layer height");
            panel
                .set_override("bed_shape", "0x0,180x0,180x180,0x180", cx)
                .expect("bed shape");
        });

        let path = panel
            .update(&mut app, |panel, cx| {
                panel.save_preset_as(PresetKind::Process, "Test 0.24", cx)
            })
            .expect("saving a Print preset should work");
        assert_eq!(
            path.parent()
                .and_then(|parent| parent.file_name())
                .and_then(|name| name.to_str()),
            Some(nextlayer_hfw::library::OWN_DIR),
            "the file did not go into this application's own directory: {}",
            path.display()
        );

        app.update(|cx| {
            let panel = panel.read(cx);
            assert!(
                panel
                    .preset_names_for(PresetKind::Process)
                    .iter()
                    .any(|name| name == "Test 0.24"),
                "the new preset is not on the list: {:?}",
                panel.preset_names_for(PresetKind::Process)
            );
            assert_eq!(
                panel.preset_name(PresetKind::Process),
                "Test 0.24",
                "saving should select the preset it just wrote"
            );
            assert!(
                !panel.overrides().is_set("layer_height"),
                "the saved change is still listed as a change"
            );
            assert!(
                panel.overrides().is_set("bed_shape"),
                "saving a Print preset dropped a Printer change"
            );
        });

        // The file itself: the scope's values with the change folded in, and the preset it
        // came from recorded.
        let saved = Store::discover(&dir).expect("the store reads its new preset");
        let preset = saved
            .find(Kind::Process, "Test 0.24")
            .expect("the new preset is not in the store");
        let values = nextlayer_hfw::library::preset_pairs(preset);
        assert_eq!(values.get("layer_height").map(String::as_str), Some("0.24"));
        assert_eq!(values.get("perimeters").map(String::as_str), Some("2"));
        assert!(
            !values.contains_key("bed_shape"),
            "a Print preset was written with a Printer setting in it"
        );
        let text = std::fs::read_to_string(path).expect("read the preset");
        assert!(
            text.contains("from: 'Test 0.2'"),
            "no parent recorded:\n{text}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_preset_slices_with_the_number_that_was_saved() {
        let mut app = TestAppContext::single();
        let dir = store_root("save-slices");
        let panel = panel(&mut app, dir.clone());
        let before = app.update(|cx| layer_height(panel.read(cx)));
        panel.update(&mut app, |panel, cx| {
            panel
                .set_override("layer_height", "0.3", cx)
                .expect("layer height");
        });
        assert_eq!(
            app.update(|cx| layer_height(panel.read(cx))),
            0.3,
            "the change did not reach the profile"
        );
        assert_ne!(before, 0.3, "the fixture already slices at 0.3 mm");
        panel
            .update(&mut app, |panel, cx| {
                panel.save_preset_as(PresetKind::Process, "Test 0.3", cx)
            })
            .expect("save");
        // With the change no longer an override, the number can only come from the file.
        app.update(|cx| {
            let panel = panel.read(cx);
            assert!(panel.overrides().is_empty() || !panel.overrides().is_set("layer_height"));
            assert_eq!(layer_height(panel), 0.3);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bridge_and_support_overrides_survive_a_process_save() {
        let mut app = TestAppContext::single();
        let dir = store_root("bridge-support-save");
        nextlayer_hfw::library::write_preset(
            &dir,
            Kind::Process,
            "Native",
            None,
            &BTreeMap::from([
                ("support_object_first_layer_gap".into(), "0.75".into()),
                ("internal_bridge_flow".into(), "0.95".into()),
            ]),
        )
        .unwrap();
        let panel = panel(&mut app, dir.clone());
        panel.update(&mut app, |panel, cx| {
            panel.choose_preset(PresetKind::Process, "Native", cx);
            let gap = "orca_support_object_first_layer_gap";
            let flow = "orca_internal_bridge_flow";
            assert_eq!(panel.preset_value(gap), Some("0.75"));
            assert_eq!(panel.preset_value(flow), Some("0.95"));
            panel.set_override(gap, "0", cx).unwrap();
            panel.set_override(flow, "0.85", cx).unwrap();
            panel
                .save_preset_as(PresetKind::Process, "Edited", cx)
                .unwrap();
            assert!(panel.overrides().is_empty());
            assert_eq!(panel.preset_value(gap), Some("0"));
            let config = panel.profile.as_ref().unwrap().config();
            assert_eq!(config.support_object_first_layer_gap, Some(0.0));
            assert_eq!(config.internal_bridge_flow, Some(0.85));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_over_an_existing_name_is_refused() {
        let mut app = TestAppContext::single();
        let dir = store_root("save-clash");
        let panel = panel(&mut app, dir.clone());
        let reason = panel
            .update(&mut app, |panel, cx| {
                panel.save_preset_as(PresetKind::Process, "Test 0.2", cx)
            })
            .expect_err("a name the store already has must be refused");
        assert!(reason.contains("already exists"), "unhelpful: {reason}");
        // The store's own preset is untouched: one file, not two versions of one name.
        let files = std::fs::read_dir(&dir)
            .expect("read the store")
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains("test-0-2"))
            .count();
        assert_eq!(files, 1, "the refused save wrote a second file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `adopt_print_setup` on an entity, inside an `app.update` closure.
    fn panel_adopt(
        cx: &mut gpui::App,
        panel: &Entity<SlicePanel>,
        setup: &nextlayer_hfw::project::PrintSetup,
    ) -> String {
        panel.update(cx, |panel, cx| panel.adopt_print_setup(setup, cx))
    }

    #[test]
    fn a_projects_print_setup_is_adopted_and_a_missing_name_is_said_out_loud() {
        // D101. Qt's `onRememberedPrinterMissing`: use what the file names when the library has
        // it, and say so when it does not rather than slice on whatever machine is open.
        let mut app = TestAppContext::single();
        let dir = store_root("print-setup");
        let panel = panel(&mut app, dir.clone());
        app.update(|cx| {
            let (machine, process, filament) = panel.read(cx).preset_names();
            let said = panel_adopt(
                cx,
                &panel,
                &nextlayer_hfw::project::PrintSetup {
                    printer: machine.clone(),
                    process: process.clone(),
                    filament: filament.clone(),
                },
            );
            assert!(said.starts_with("set up for "), "{said}");
            assert!(said.contains(&machine), "{said}");
        });

        // A name the library does not have is reported, and the panel keeps what it had.
        let said = app.update(|cx| {
            let before = panel.read(cx).preset_names();
            let said = panel_adopt(
                cx,
                &panel,
                &nextlayer_hfw::project::PrintSetup {
                    printer: "A printer nobody has".to_owned(),
                    process: before.1.clone(),
                    filament: before.2.clone(),
                },
            );
            assert_eq!(
                panel.read(cx).preset_names(),
                before,
                "a missing name must not change the profile"
            );
            said
        });
        assert!(said.contains("this library has no"), "{said}");
        assert!(said.contains("staying on"), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_scope_holds_only_its_own_settings() {
        let mut app = TestAppContext::single();
        let dir = store_root("save-scope");
        let panel = panel(&mut app, dir.clone());
        panel.update(&mut app, |panel, cx| {
            panel
                .set_override("layer_height", "0.28", cx)
                .expect("print setting");
            panel
                .set_override("bed_shape", "0x0,200x0,200x200,0x200", cx)
                .expect("printer setting");
        });
        app.update(|cx| {
            let panel = panel.read(cx);
            let print = panel.scope_values(PresetKind::Process);
            assert_eq!(print.get("layer_height").map(String::as_str), Some("0.28"));
            assert_eq!(print.get("perimeters").map(String::as_str), Some("2"));
            assert!(
                !print.contains_key("bed_shape"),
                "Print took a Printer setting"
            );
            let printer = panel.scope_values(PresetKind::Machine);
            assert!(printer.contains_key("bed_shape"));
            // The file the printer scope would write is small and only printer data.
            assert!(
                printer.keys().all(|key| !key.starts_with("layer_")),
                "Printer took a Print setting: {:?}",
                printer.keys().collect::<Vec<_>>()
            );
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What to say when the engine panics mid-slice.
///
/// A panic payload is a `&str` or a `String`, and the default hook has already printed the file
/// and line to the log. Both are named here, because "the slice thread died" told a person
/// nothing about whether to change a setting, report a bug, or try again (D100).
fn engine_panicked(payload: Box<dyn std::any::Any + Send>) -> String {
    let detail = payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_string());
    format!(
        "the engine panicked while slicing ({detail}). That is a fault in HFW, not in a \
         setting: the log has the file and line, and the plate is unchanged"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestApp;
    use nextlayer_core::{ModelMesh, Placement};
    use std::time::Instant;

    /// This repository's fixtures directory.
    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    /// A 20 mm cube squashed to 5 mm: 25 layers at 0.20 mm is about a second of HFW,
    /// and the code path (plan, write, verify) is the same as a real model's.
    fn short_cube() -> ModelMesh {
        let mut mesh = nextlayer_hfw::load_model(fixtures().join("models/cube_20mm_binary.stl"))
            .expect("the cube fixture should load");
        for position in &mut mesh.positions {
            position[2] *= 0.25;
        }
        mesh.min_mm[2] *= 0.25;
        mesh.max_mm[2] *= 0.25;
        mesh
    }

    fn document_with_cube(app: &mut TestApp) -> Entity<Document> {
        let document = app.new_entity(|_| Document::new());
        app.update_entity(&document, |document, _| {
            let id = document.add("corner_cube.stl", short_cube());
            document.set_placement(id, Placement::translated(glam::Vec3::new(60.0, 60.0, 0.0)));
            document.select(Some(id));
        });
        document
    }

    /// Opens the panel in the given app; entities belong to one app, so the document
    /// has to come from the same one.
    fn open_panel(
        app: &mut TestApp,
        document: Entity<Document>,
    ) -> (gpui::TestAppWindow<SlicePanel>, Entity<ToolpathState>) {
        let preview = app.new_entity(|_| ToolpathState::new());
        let (for_window, for_panel) = (document, preview.clone());
        let root = Some(fixtures().join("bundle"));
        let mut window =
            app.open_window(move |_, cx| SlicePanel::open(root, cx, for_window, for_panel));
        window.draw();
        (window, preview)
    }

    /// Polls the panel until the job is over, the way the ticker would.
    fn wait_for_result(window: &mut gpui::TestAppWindow<SlicePanel>, limit: Duration) {
        let deadline = Instant::now() + limit;
        loop {
            let done = window.update(|panel, _window, cx| panel.poll(cx));
            if done {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the slice did not finish within {limit:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A document with two plates, each holding the same short cube.
    fn document_with_two_plates(app: &mut TestApp) -> Entity<Document> {
        let document = app.new_entity(|_| Document::new());
        app.update_entity(&document, |document, _| {
            let first = document.add("corner_cube.stl", short_cube());
            document.set_placement(
                first,
                Placement::translated(glam::Vec3::new(60.0, 60.0, 0.0)),
            );
            // `add_plate` does not switch on its own (D69): the second cube needs the
            // second plate to be the active one.
            let plate = document.add_plate();
            assert!(document.set_active_plate(plate));
            let second = document.add("corner_cube.stl", short_cube());
            document.set_placement(
                second,
                Placement::translated(glam::Vec3::new(70.0, 70.0, 0.0)),
            );
        });
        document
    }

    #[test]
    fn a_plate_whose_objects_are_all_hidden_refuses_to_slice_in_the_persons_words() {
        // D98. HFW would refuse it too ("every object on the plate is disabled"), but the engine's
        // word for it is not the one the drawer uses, and a press that starts a job destined to
        // fail is a press answered badly.
        let mut app = TestApp::new();
        let document = document_with_two_plates(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document.clone());
        let visible =
            app.update_entity(&document, |document, _| document.visible_objects().count());
        assert!(visible > 0, "the fixture has objects to hide");
        app.update_entity(&document, |document, cx| {
            for id in document
                .objects()
                .iter()
                .map(|object| object.id)
                .collect::<Vec<_>>()
            {
                assert!(document.set_visible(id, false));
            }
            cx.notify();
        });
        window.update(|panel, _window, cx| panel.start(cx));
        window.read(|panel, _| {
            assert!(!panel.is_running(), "no job should have started");
            assert_eq!(
                panel.save_error.as_deref(),
                Some("every object on the plate is hidden"),
                "the panel has to say what a person did, not what the engine did"
            );
        });
    }

    #[test]
    fn an_engine_panic_becomes_a_sentence_rather_than_a_dead_thread() {
        // D100. HFW's support generator can overflow a `usize` (found on a rotated Benchy), and
        // "the slice thread died" is not something a person can act on.
        let message = engine_panicked(Box::new("attempt to subtract with overflow"));
        assert!(
            message.contains("attempt to subtract with overflow"),
            "{message}"
        );
        assert!(
            message.contains("fault in HFW"),
            "it has to say whose bug it is: {message}"
        );
        let owned = engine_panicked(Box::new("owned message".to_string()));
        assert!(owned.contains("owned message"), "{owned}");
    }

    #[test]
    fn slice_all_plates_slices_every_plate_and_sums_them() {
        // Qt's `SliceController::sliceAll`: every plate in order, one result, and the numbers
        // in the message are totals across them (D79).
        let mut app = TestApp::new();
        let document = document_with_two_plates(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document.clone());
        window.update(|panel, _window, cx| panel.start_all(cx));
        wait_for_result(&mut window, Duration::from_secs(180));

        let (entries, totals, status, footer) = window.read(|panel, cx| {
            let (entries, totals) = match &panel.state {
                State::Done(done) => (
                    done.plates
                        .iter()
                        .map(|entry| (entry.name.clone(), entry.ok().map(|slice| slice.layers)))
                        .collect::<Vec<_>>(),
                    done.totals,
                ),
                _ => panic!("the run did not finish"),
            };
            (
                entries,
                totals,
                panel.status_text(cx),
                panel.footer_line(cx).0,
            )
        });
        assert_eq!(entries.len(), 2, "one entry per plate: {entries:?}");
        assert!(
            entries.iter().all(|(_, layers)| layers.is_some()),
            "a plate did not slice: {entries:?}"
        );
        assert_eq!(totals.plates, 2);
        assert_eq!(totals.sliced, 2);
        let one = entries[0].1.expect("the first plate sliced");
        assert_eq!(
            totals.layers,
            one + entries[1].1.expect("the second plate sliced"),
            "the total is the plates added up"
        );
        assert!(
            status.starts_with("Sliced all 2 plates:"),
            "status was {status}"
        );
        assert!(
            footer.contains("2 of 2 plates"),
            "the footer names the batch: {footer}"
        );

        // The window reads the plate that is active, and switching plate moves it.
        app.update_entity(&document, |document, _| {
            let second = document.plates()[1].id();
            document.set_active_plate(second);
        });
        let other = app.update_entity(&document, |document, _| document.plates()[1].id());
        let adopted = window.update(|panel, _window, cx| panel.adopt_plate(other, cx));
        assert!(adopted, "the batch had no entry for the second plate");
        let (current, layers) = window.read(|panel, _| {
            let State::Done(done) = &panel.state else {
                panic!("the run did not finish");
            };
            (
                done.current,
                done.slice().map(|slice| slice.layers).unwrap_or(0),
            )
        });
        assert_eq!(current, 1, "the window follows the active plate");
        assert_eq!(layers, entries[1].1.expect("sliced"));
    }

    #[test]
    fn a_batch_skips_an_empty_plate_and_says_which_one() {
        let mut app = TestApp::new();
        let document = document_with_two_plates(&mut app);
        // Empty the second plate: the first still slices, and the result says so per plate
        // rather than failing the batch.
        app.update_entity(&document, |document, _| {
            let second = document.plates()[1].id();
            document.set_active_plate(second);
            let ids = document
                .objects()
                .iter()
                .map(|object| object.id)
                .collect::<Vec<_>>();
            for id in ids {
                document.delete(id);
            }
            let first = document.plates()[0].id();
            document.set_active_plate(first);
        });
        let (mut window, _preview) = open_panel(&mut app, document);
        window.update(|panel, _window, cx| panel.start_all(cx));
        wait_for_result(&mut window, Duration::from_secs(180));

        let (totals, status, reasons) = window.read(|panel, cx| {
            let State::Done(done) = &panel.state else {
                panic!("the run did not finish");
            };
            let reasons = done
                .plates
                .iter()
                .map(|entry| entry.result.as_ref().err().cloned())
                .collect::<Vec<_>>();
            (done.totals, panel.status_text(cx), reasons)
        });
        assert_eq!(totals.sliced, 1, "one plate sliced: {totals:?}");
        assert_eq!(totals.plates, 2);
        assert!(
            reasons[1]
                .as_deref()
                .is_some_and(|why| why.contains("empty")),
            "the empty plate needs its reason: {reasons:?}"
        );
        assert!(
            status.starts_with("Sliced 1 of 2 plates:"),
            "status was {status}"
        );
    }

    #[test]
    fn a_batch_of_empty_plates_never_starts_a_thread() {
        let mut app = TestApp::new();
        let document = app.new_entity(|_| Document::new());
        app.update_entity(&document, |document, _| {
            document.add_plate();
        });
        let (mut window, _preview) = open_panel(&mut app, document);
        window.update(|panel, _window, cx| panel.start_all(cx));
        let (status, running) =
            window.read(|panel, cx| (panel.status_text(cx), panel.is_running()));
        assert!(!running, "an empty batch must not spawn a job");
        assert_eq!(status, "Slice failed: every plate is empty");
    }

    #[test]
    fn the_shipped_bundle_loads_a_profile() {
        let mut app = TestApp::new();
        let document = app.new_entity(|_| Document::new());
        let (window, _preview) = open_panel(&mut app, document);
        let label = window.read(|panel, _| panel.profile_label());
        assert!(label.contains("Demo Klipper 220"), "label was {label}");
        assert!(!label.contains("no profile"), "profile failed: {label}");
    }

    #[test]
    fn slicing_reports_layers_and_a_verified_file() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, preview) = open_panel(&mut app, document);

        window.update(|panel, _window, cx| panel.start(cx));
        assert!(
            window.read(|panel, _| panel.is_running()),
            "the job did not start"
        );
        wait_for_result(&mut window, Duration::from_secs(120));

        let (layers, verified, status) = window.read(|panel, cx| {
            let result = panel.result().expect("a result");
            (result.layers, result.is_verified(), panel.status_text(cx))
        });
        assert!(layers > 0, "no layers: {status}");
        assert!(verified, "HFW's verifier rejected the file: {status}");
        assert!(status.contains("layers"), "status was {status}");
        assert!(
            !window.read(|panel, _| panel.is_running()),
            "the panel is still running after a result"
        );

        // The preview the viewport draws comes from the same job as the file.
        app.update(|cx| {
            let state = preview.read(cx);
            let toolpath = state.toolpath().expect("the preview should be filled");
            assert_eq!(toolpath.layer_count(), layers, "preview layers differ");
            assert!(toolpath.move_count() > 0, "preview has no beads");
            assert!(state.show(), "a fresh preview should be shown");
        });
    }

    #[test]
    fn saving_writes_the_text_that_was_verified() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);
        window.update(|panel, _window, cx| panel.start(cx));
        wait_for_result(&mut window, Duration::from_secs(120));

        let dir = std::env::temp_dir().join(format!(
            "nextlayer-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let (path, verified) = window.update(|panel, _window, cx| {
            let expected = panel.result().expect("a result").gcode.clone();
            let path = panel.save_to(&dir, cx).expect("saving should work");
            (path, expected)
        });

        let written = std::fs::read_to_string(&path).expect("the file should exist");
        // The file is the verified text plus the plate's picture, and nothing else: taking the
        // thumbnail blocks out gives the verifier's own text back, character for character (D179).
        assert_eq!(
            nextlayer_render::thumbnail::strip(&written),
            verified,
            "the saved file is not the verified text"
        );
        assert!(
            written.len() > verified.len(),
            "no thumbnail blocks were written"
        );
        assert!(
            written.contains(";LAYER_CHANGE"),
            "no layer markers in the file"
        );
        assert!(
            path.file_name().unwrap().to_string_lossy() == "corner_cube.gcode",
            "unexpected file name: {}",
            path.display()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_file_carries_the_plates_picture_and_is_still_the_verified_text() {
        // The accept for stage 12d: a sliced file carries two thumbnail blocks a decoder can
        // read, and the G-code under them is unchanged. Removing the blocks gives HFW's verified
        // text back, which is what makes comments-only a fact rather than a hope.
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);
        window.update(|panel, _window, cx| panel.start(cx));
        wait_for_result(&mut window, Duration::from_secs(120));
        let dir = std::env::temp_dir().join(format!(
            "nextlayer-thumb-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, gcode) = window.update(|panel, _window, cx| {
            let expected = panel.result().expect("a result").gcode.clone();
            let path = panel.save_to(&dir, cx).expect("saving should work");
            (path, expected)
        });
        let text = std::fs::read_to_string(&path).expect("read the file");
        // Both blocks, in the reference's sizes and order.
        let sizes: Vec<&str> = text
            .lines()
            .filter_map(|line| line.strip_prefix("; thumbnail begin "))
            .map(|rest| rest.split(' ').next().unwrap_or_default())
            .collect();
        assert_eq!(
            sizes,
            ["48x48", "300x300"],
            "the blocks are not the reference's pair"
        );

        // Each one decodes, at its own size, with the plate in it.
        let mut blocks = Vec::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if !line.starts_with("; thumbnail begin ") {
                continue;
            }
            let size: u32 = line
                .split(' ')
                .nth(3)
                .and_then(|token| token.split('x').next())
                .and_then(|token| token.parse().ok())
                .expect("a size on the begin line");
            let mut payload = String::new();
            for body in lines.by_ref() {
                if body == "; thumbnail end" {
                    break;
                }
                payload.push_str(body.strip_prefix("; ").expect("a comment line"));
            }
            blocks.push((size, payload));
        }
        assert_eq!(blocks.len(), 2);
        for (size, payload) in &blocks {
            let png = base64_decode(payload);
            assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
            let image = image::load_from_memory(&png).expect("decode").to_rgba8();
            assert_eq!(image.dimensions(), (*size, *size));
            let inked = image.pixels().filter(|pixel| pixel[3] != 0).count();
            let coverage = inked as f32 / (size * size) as f32;
            assert!(
                coverage > 0.10 && coverage < 0.40,
                "{size}x{size} has {:.0} % of a part in it",
                coverage * 100.0
            );
        }

        // And the executable file is the verified one: the blocks are comments, and taking them
        // out gives HFW's own text back byte for byte.
        assert_eq!(
            nextlayer_render::thumbnail::strip(&text),
            gcode,
            "the file is not the verified text plus comments"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Standard base64 with padding, decoded - the file has to be readable, not just written.
    fn base64_decode(input: &str) -> Vec<u8> {
        let mut values = Vec::new();
        for byte in input.bytes() {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => continue,
            };
            values.push(value);
        }
        let mut out = Vec::new();
        for chunk in values.chunks(4) {
            let mut triple = 0u32;
            for (index, value) in chunk.iter().enumerate() {
                triple |= (*value as u32) << (18 - 6 * index);
            }
            out.push((triple >> 16) as u8);
            if chunk.len() > 2 {
                out.push((triple >> 8) as u8);
            }
            if chunk.len() > 3 {
                out.push(triple as u8);
            }
        }
        out
    }

    #[test]
    fn an_empty_plate_says_so_instead_of_starting_a_job() {
        let mut app = TestApp::new();
        let document = app.new_entity(|_| Document::new());
        let (mut window, _preview) = open_panel(&mut app, document);

        window.update(|panel, _window, cx| panel.start(cx));
        assert!(!window.read(|panel, _| panel.is_running()));
        let status = window.read(|panel, cx| panel.status_text(cx));
        assert!(status.contains("nothing to slice"), "status was {status}");
        assert!(window.read(|panel, _| panel.result().is_none()));
    }

    #[test]
    fn a_finished_slice_reports_the_cost_line_the_footer_carries() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document.clone());

        let (idle, idle_error) = window.read(|panel, cx| panel.footer_line(cx));
        assert!(
            idle.is_empty(),
            "the footer is empty before a slice, not absent"
        );
        assert!(!idle_error);

        window.update(|panel, _window, cx| panel.start(cx));
        wait_for_result(&mut window, Duration::from_secs(120));

        let (line, error) = window.read(|panel, cx| panel.footer_line(cx));
        assert!(!error, "a slice that worked is not an error: {line}");
        // Qt's order: time, then the plastic, then the numbers that only matter when
        // something looks wrong — five parts, joined with Qt's separator.
        assert_eq!(
            line.matches("  ·  ").count(),
            4,
            "not Qt's cost line: {line}"
        );
        assert!(line.starts_with('~'), "the estimate leads: {line}");
        assert!(
            line.contains(" g"),
            "the demo filament weighs 1.24 g/cm³: {line}"
        );
        assert!(line.contains(" layers"), "{line}");
        assert!(line.contains(" moves"), "{line}");
        assert!(line.ends_with(" ms"), "{line}");
    }

    #[test]
    fn the_g_code_window_finds_each_layer_s_own_line() {
        // The preview's window needs "the line that produced this layer", and the writer's own
        // `;LAYER_CHANGE` markers are the only map there is.
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);
        window.update(|panel, _window, cx| panel.start(cx));
        wait_for_result(&mut window, Duration::from_secs(120));

        let (first, second, lines, total) = window.read(|panel, _| {
            (
                panel.layer_line(0),
                panel.layer_line(1),
                panel
                    .gcode_lines(0, 2)
                    .into_iter()
                    .map(|(number, line)| (number, line.to_owned()))
                    .collect::<Vec<_>>(),
                panel.gcode_line_count(),
            )
        });
        let first = first.expect("the first layer has a line");
        let second = second.expect("a 5 mm cube at 0.2 mm has more than one layer");
        assert!(second > first, "the layers are not in file order");
        assert_eq!(
            (lines[0].0, lines[1].0),
            (1, 2),
            "the window numbers its lines from 1"
        );
        assert!(total > 10, "the file looks empty: {total} lines");

        // The line at the marker is the marker, whatever else the writer puts around it.
        let text = window.read(|panel, _| panel.gcode_lines(first, 1)[0].1.to_owned());
        assert!(
            text.trim_start().starts_with(";LAYER_CHANGE"),
            "line {} is not a layer marker: {text}",
            first + 1
        );
    }

    #[test]
    fn a_result_goes_stale_when_the_plate_changes_afterwards() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document.clone());
        window.update(|panel, _window, cx| panel.start(cx));
        wait_for_result(&mut window, Duration::from_secs(120));
        window.read(|panel, cx| {
            assert!(!panel.is_stale(cx), "a fresh result is not stale");
        });

        // Move the model after the slice: the file no longer describes this plate.
        app.update_entity(&document, |document, _| {
            let id = document.selection().expect("selected");
            document.nudge_selected(nextlayer_core::Axis::X, 5.0);
            assert_eq!(document.selection(), Some(id));
        });
        window.read(|panel, cx| {
            assert!(panel.is_stale(cx), "the result did not go stale");
            assert!(panel.status_text(cx).contains("stale"));
        });
    }

    #[test]
    fn cancelling_never_leaves_the_panel_stuck() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);
        window.update(|panel, _window, cx| {
            panel.start(cx);
            // Ask to stop immediately. HFW checks between objects, so this may land
            // after the single object is done; either way the job must end.
            panel.cancel(cx);
        });
        wait_for_result(&mut window, Duration::from_secs(120));
        let status = window.read(|panel, cx| panel.status_text(cx));
        assert!(
            !window.read(|panel, _| panel.is_running()),
            "still running: {status}"
        );
    }

    #[test]
    fn the_panel_starts_on_the_demo_presets_and_the_bed_they_print_on() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (window, _preview) = open_panel(&mut app, document.clone());

        let (names, bed, label) = window.read(|panel, cx| {
            (
                panel.preset_names(),
                document.read(cx).bed(),
                panel.profile_label(),
            )
        });
        assert_eq!(names.0, DEFAULT_MACHINE);
        assert_eq!(names.1, DEFAULT_PROCESS);
        assert_eq!(names.2, DEFAULT_FILAMENT);
        assert_eq!(
            (bed.width_mm, bed.depth_mm),
            (220.0, 220.0),
            "the plate has to come from the profile, not from a constant"
        );
        assert!(label.contains("Demo Klipper 220"), "label was {label}");
    }

    #[test]
    fn cycling_the_machine_resizes_the_plate_to_that_printer() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document.clone());

        window.update(|panel, _window, cx| {
            panel.cycle_preset(PresetKind::Machine, 1, cx);
        });

        let (machine, bed, label) = window.read(|panel, cx| {
            (
                panel.preset_names().0,
                document.read(cx).bed(),
                panel.profile_label(),
            )
        });
        assert_ne!(machine, DEFAULT_MACHINE, "the selector did not move");
        assert_eq!(machine, "Demo Orca 350");
        assert_eq!(
            (bed.width_mm, bed.depth_mm),
            (350.0, 350.0),
            "the plate did not follow the profile"
        );
        assert!(label.contains("Demo Orca 350"), "label was {label}");
    }

    #[test]
    fn cycling_drops_a_preview_because_it_belongs_to_the_old_profile() {
        use nextlayer_core::{MoveKind, Toolpath, ToolpathLayer, ToolpathMove, ToolpathRole};

        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, preview) = open_panel(&mut app, document.clone());

        app.update(|cx| {
            preview.update(cx, |preview, cx| {
                preview.set(Toolpath {
                    layers: vec![ToolpathLayer {
                        print_z: 0.2,
                        bottom_z: 0.0,
                        first_move: 0,
                        move_count: 1,

                        seconds: 0.0,
                    }],
                    moves: vec![ToolpathMove {
                        start: glam::Vec3::new(10.0, 10.0, 0.2),
                        end: glam::Vec3::new(20.0, 10.0, 0.2),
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
                });
                cx.notify();
            });
        });

        window.update(|panel, _window, cx| {
            panel.cycle_preset(PresetKind::Process, 1, cx);
        });
        app.update(|cx| {
            assert!(
                preview.read(cx).toolpath().is_none(),
                "the preview survived a profile change"
            );
        });
    }

    #[test]
    fn saving_a_project_writes_a_file_that_reopens_with_the_same_objects() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document.clone());

        let dir = std::env::temp_dir().join(format!(
            "nextlayer-project-panel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let path = window.update(|panel, _window, cx| {
            panel.save_project_to(&dir, cx).expect("saving should work")
        });
        assert!(path.exists(), "no project file at {}", path.display());
        assert_eq!(
            path.file_name().unwrap().to_string_lossy(),
            "corner_cube.3mf",
            "unexpected file name: {}",
            path.display()
        );

        // The file is a project that reads back, with the object still on it. It is a
        // container now (D82), so the reader is the one that handles both kinds.
        let objects = match nextlayer_hfw::project::open_any_default(&path).expect("reopen") {
            nextlayer_hfw::project::ProjectFile::Document(mut opened) => {
                assert_eq!(opened.plates.len(), 1);
                opened.plates.remove(0).objects
            }
            nextlayer_hfw::project::ProjectFile::Plate(objects) => objects,
        };
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].name, "corner_cube.stl");
        assert!(
            (objects[0].placement.translation_mm - glam::Vec3::new(60.0, 60.0, 0.0)).length()
                < 1e-3,
            "the placement did not survive: {:?}",
            objects[0].placement.translation_mm
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_part_off_the_plate_is_refused_before_the_slice_runs() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        // The cube helper sits at 60,60; push it past the back-right corner. This is the
        // state the viewport's B key fixes, and the slice must say so instead of
        // spending half a minute producing an engine error.
        app.update_entity(&document, |document, _| {
            let id = document.selection().unwrap();
            document.set_placement(
                id,
                Placement::translated(glam::Vec3::new(300.0, 300.0, 0.0)),
            );
        });
        let (mut window, _preview) = open_panel(&mut app, document);

        window.update(|panel, _window, cx| panel.start(cx));

        assert!(
            !window.read(|panel, _| panel.is_running()),
            "a job was started for a part off the plate"
        );
        let status = window.read(|panel, cx| panel.status_text(cx));
        assert!(status.contains("off the plate"), "status was {status}");
        assert!(status.contains('B'), "the fix was not named: {status}");
        assert!(
            window.read(|panel, _| panel.result().is_none()),
            "a refusal must not look like a slice"
        );
    }

    #[test]
    fn moving_the_part_back_on_the_bed_lets_the_slice_run() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        app.update_entity(&document, |document, _| {
            let id = document.selection().unwrap();
            document.set_placement(
                id,
                Placement::translated(glam::Vec3::new(300.0, 300.0, 0.0)),
            );
        });
        let (mut window, _preview) = open_panel(&mut app, document.clone());

        app.update_entity(&document, |document, _| {
            assert!(document.place_all_on_bed() > 0, "nothing was placed back");
        });
        window.update(|panel, _window, cx| panel.start(cx));
        wait_for_result(&mut window, Duration::from_secs(120));

        let (layers, status) = window.read(|panel, cx| {
            (
                panel.result().map(|result| result.layers),
                panel.status_text(cx),
            )
        });
        assert!(layers.is_some(), "the slice still refused: {status}");
        assert!(layers.unwrap() > 0);
    }

    #[test]
    fn the_save_project_button_writes_where_the_dialog_says() {
        // The dialog is the platform's; the harness answers it. What is under test is the
        // wiring: prompt, chosen path, file on disk, no path guessed behind the user's
        // back.
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);

        let dir = std::env::temp_dir().join(format!(
            "nextlayer-dialog-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let chosen = dir.join("chosen-name.3mf");

        window.update(|panel, window, cx| {
            panel.save_project_dialog(window, cx);
        });
        let chosen_for_dialog = chosen.clone();
        app.simulate_new_path_selection(move |_directory| Some(chosen_for_dialog.clone()));
        app.update(|_| {});

        assert!(chosen.exists(), "no file at {}", chosen.display());
        // A container now, so the reader is the container's (D82). A bare HFW project is
        // still readable, and `open_any_default` picks whichever the file is.
        let opened = match nextlayer_hfw::project::open_any_default(&chosen).expect("reopen") {
            nextlayer_hfw::project::ProjectFile::Document(opened) => opened,
            nextlayer_hfw::project::ProjectFile::Plate(objects) => {
                panic!("a save wrote a bare plate ({} objects)", objects.len())
            }
        };
        assert_eq!(opened.plates.len(), 1);
        assert_eq!(opened.plates[0].objects.len(), 1);
        assert_eq!(opened.plates[0].name, "Plate 1");
        // The file names the presets it was saved with (D101): this store's own three.
        let setup = opened.setup.expect("the save names its print setup");
        assert!(!setup.printer.is_empty(), "{setup:?}");
        assert!(!setup.process.is_empty(), "{setup:?}");
        assert!(!setup.filament.is_empty(), "{setup:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_settles_the_unsaved_work_the_close_guard_asks_about() {
        // D96's input, at the seam that writes the file: the document must stop being
        // "modified" once its own content is on disk, and go back to modified the moment
        // something that is in the file changes again.
        let mut app = TestApp::new();
        let document = document_with_two_plates(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document.clone());

        let dir = std::env::temp_dir().join(format!(
            "nextlayer-modified-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("modified.3mf");

        assert!(
            app.update_entity(&document, |document, _| document.modified()),
            "the fixture was never saved"
        );
        window.update(|panel, _window, cx| panel.save_project_path(&path, cx).expect("the save"));
        assert!(
            !app.update_entity(&document, |document, _| document.modified()),
            "the file holds exactly what the document says"
        );

        // A rename is not a revision, but it is in the file, so it is unsaved work again.
        app.update_entity(&document, |document, _| {
            document.set_plate_name("renamed after the save");
        });
        assert!(
            app.update_entity(&document, |document, _| document.modified()),
            "the name in the file is now the old one"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_plates_with_a_lock_survive_save_and_reopen() {
        // Stage 10's done-when (D82): a two-plate project saves, reopens with both plates and
        // their locks, and keeps each plate's objects on that plate.
        let mut app = TestApp::new();
        let document = document_with_two_plates(&mut app);
        let locked = app.update_entity(&document, |document, _| {
            let second = document.plates()[1].id();
            document.set_plate_locked(second, true);
            document.rename_plate(second, "Voron intake");
            second
        });
        let _ = locked;
        let (mut window, _preview) = open_panel(&mut app, document.clone());

        let dir = std::env::temp_dir().join(format!(
            "nextlayer-two-plates-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("two-plates.3mf");
        window.update(|panel, _window, cx| panel.save_project_path(&path, cx).expect("the save"));

        let opened = match nextlayer_hfw::project::open_any_default(&path).expect("reopen") {
            nextlayer_hfw::project::ProjectFile::Document(opened) => opened,
            nextlayer_hfw::project::ProjectFile::Plate(_) => panic!("not a container"),
        };
        assert_eq!(opened.plates.len(), 2, "both plates are in the file");
        assert_eq!(opened.plates[0].name, "Plate 1");
        assert_eq!(opened.plates[1].name, "Voron intake");
        assert!(!opened.plates[0].locked);
        assert!(opened.plates[1].locked, "the lock is part of the document");
        assert_eq!(opened.plates[0].objects.len(), 1);
        assert_eq!(opened.plates[1].objects.len(), 1);
        let plates = opened.plates;

        // And the same file made into a document: the plates come back with their names,
        // their locks and their own objects.
        let mut reopened = Document::new();
        let loaded = plates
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
            .collect();
        assert!(reopened.load_plates(loaded));
        assert_eq!(reopened.plates().len(), 2);
        assert_eq!(reopened.plate_name(), "Plate 1");
        assert!(!reopened.plates()[0].locked());
        assert!(reopened.plates()[1].locked());
        assert_eq!(reopened.plates()[1].name(), "Voron intake");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelling_the_save_dialog_writes_nothing() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);

        window.update(|panel, window, cx| panel.save_project_dialog(window, cx));
        app.simulate_new_path_selection(|_directory| None);
        app.update(|_| {});

        assert!(
            window.read(|panel, _| panel.saved_project.is_none()),
            "a cancelled dialog recorded a path"
        );
        assert!(
            window.read(|panel, _| panel.save_error.is_none()),
            "cancelling is not an error"
        );
    }

    #[test]
    fn saving_gcode_without_a_slice_says_so_and_opens_no_dialog() {
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);

        window.update(|panel, window, cx| panel.save_gcode_dialog(window, cx));
        assert!(
            !app.did_prompt_for_new_path(),
            "a dialog was opened for a file that cannot exist yet"
        );
        assert!(
            window
                .read(|panel, _| panel.save_error.clone())
                .unwrap_or_default()
                .contains("slice"),
            "the panel did not explain why nothing was saved"
        );
    }

    #[test]
    fn a_chosen_path_is_written_when_the_slice_finishes() {
        // `--save-gcode` / `--save-project` on the command line: the files appear when
        // the job completes, not before, and not half-written.
        let mut app = TestApp::new();
        let document = document_with_cube(&mut app);
        let (mut window, _preview) = open_panel(&mut app, document);

        let dir = std::env::temp_dir().join(format!(
            "nextlayer-auto-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let gcode = dir.join("named.gcode");
        let project = dir.join("named.3mf");

        window.update(|panel, _window, cx| {
            panel.save_after_slice(Some(gcode.clone()), Some(project.clone()));
            panel.start(cx);
        });
        assert!(
            !gcode.exists(),
            "a file was written before the slice finished"
        );
        wait_for_result(&mut window, Duration::from_secs(120));

        assert!(gcode.exists(), "no G-code at {}", gcode.display());
        assert!(project.exists(), "no project at {}", project.display());
        let text = std::fs::read_to_string(&gcode).unwrap();
        assert!(text.contains(";LAYER_CHANGE"), "the G-code looks empty");
        assert!(
            window.read(|panel, _| panel.save_error.is_none()),
            "a save reported an error"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_gcode_file_name_comes_from_the_model() {
        let dir = Path::new("/tmp/designs");
        assert_eq!(gcode_path(dir, "cone.stl"), dir.join("cone.gcode"));
        assert_eq!(
            gcode_path(dir, "no extension"),
            dir.join("no extension.gcode")
        );
        assert_eq!(gcode_path(dir, ""), dir.join("design.gcode"));
        assert_eq!(project_path(dir, "cone.stl"), dir.join("cone.3mf"));
    }
}
