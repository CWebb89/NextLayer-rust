// SPDX-License-Identifier: AGPL-3.0-or-later
//! A text control channel, so this application can be driven without a pointer.
//!
//! A screenshot of a window tells you what it looks like but not what it did. (A pointer can be
//! injected on this machine since 2026-12-09, and `tools/nl-cockpit click` uses it to test the
//! controls the channel cannot see; this file stays the way a *script* drives the window, because
//! a sentence does not miss its target.) So the window listens on a Unix socket and takes
//! commands as text: open a file, pick a preset, change a setting, slice, wait, save, report
//! its state. `tools/nl-cockpit` is the client, and the same channel is what a script or a
//! test uses to prove that a change reached the thing it was supposed to reach.
//!
//! Shape, chosen for scriptability over cleverness: **one command per connection**, the
//! answer written back, then the socket closed. `nc -U` can talk to it; nothing has to be
//! framed; a client that dies mid-command cannot desynchronise it.
//!
//! The socket is served on its own thread because accepting a connection blocks, and command
//! *execution* happens on the UI thread because it touches entities. The two meet at a
//! channel: the thread reads a line, parses it, sends the request with a reply slot, and
//! blocks on that slot while the window does the work. `wait` is the one command that holds
//! its connection open on purpose, because "slice, then tell me when it is done" is the whole
//! point of a control channel.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// One thing a client asked for, with the slot its answer goes back through.
pub struct Request {
    pub command: Command,
    reply: Sender<String>,
}

impl Request {
    /// Answers the client. A client that hung up is not an error worth reporting: the
    /// command still ran.
    pub fn reply(self, text: String) {
        let _ = self.reply.send(text);
    }
}

/// What a client can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// One line describing everything that matters.
    State,
    /// Open a model or a project.
    Open(String),
    /// Write the last slice's G-code.
    Save(String),
    /// Write the plate as a project.
    SaveProject(String),
    /// Start a slice.
    Slice,
    /// Start a slice of every plate (D79).
    SliceAll,
    /// Stop a running slice.
    Cancel,
    /// Wait for the running slice, up to a number of seconds.
    Wait(f64),
    /// The names one preset list offers.
    Presets(String),
    /// Choose a preset: `preset machine NAME`.
    Preset {
        kind: String,
        name: String,
    },
    /// Save one scope's settings as a new preset and select it.
    PresetSave {
        kind: String,
        name: String,
    },
    /// Write the changes made on top of the preset in force into that preset itself.
    PresetWrite {
        kind: String,
    },
    /// Rename the preset in force.
    PresetRename {
        kind: String,
        to: String,
    },
    /// Delete the preset in force.
    PresetDelete {
        kind: String,
    },
    /// Show the save-as card for one scope, for a screenshot without a pointer.
    PresetCard(String),
    /// Show the preset dialog (what the gear beside a preset row opens) for one scope.
    PresetEditor(String),
    /// Close it again, so a capture can show the window with and without it.
    PresetEditorClose,
    /// Open or close the preset dialog's Preset combo box (Qt's searchable ComboBox).
    PresetCombo(String),
    /// Stage a file for review in the open editor. Never writes a preset.
    PresetImport(String),
    PresetCompare,
    PresetAddPrinter,
    PresetChanges,
    /// Show the settings sidebar on one layout page (`quality`, `support`, …).
    SettingsPage(String),
    /// Change one setting, as the settings page does.
    Set {
        name: String,
        value: String,
    },
    /// Put typed text in one settings row's editor, leaving the commit to the next focus
    /// change, as a person typing and then clicking elsewhere does (D220).
    Edit {
        name: String,
        value: String,
    },
    /// Step one setting up or down, as a wheel notch or Up/Down does (D220).
    Step {
        name: String,
        direction: i32,
    },
    /// Paint one dab at a window position, with the armed brush (D221).
    Paint {
        x: f32,
        y: f32,
    },
    /// Put one setting back to its preset value.
    Reset(String),
    /// Every setting that has been changed.
    Overrides,
    /// The objects on the plate.
    Objects,
    /// Select one object by index (1-based, as the object list numbers them).
    Select(usize),
    /// Select several objects at once, 1-based, space separated: `select 1 3`. The last one
    /// is the primary, as a run of Ctrl-clicks would leave it (D87).
    SelectMany(Vec<usize>),
    /// Select everything on the plate, as `Ctrl+A` does.
    SelectAll,
    /// Move the selection, in the printer's millimetres.
    Placement {
        x: f32,
        y: f32,
        z: f32,
    },
    /// Arm a tool: `move`, or `none`.
    Tool(String),
    /// Qt's fuzzy rail tool: open the settings page at fuzzy skin.
    Fuzzy,
    /// Qt's `text` rail tool: open the text dialog.
    Text,
    /// `SIZE THICKNESS TEXT...`: add a line now, with this machine's first font.
    TextAdd(String),
    /// Show the settings page, optionally on one location.
    Settings(Option<String>),

    /// Auto-orients the selection, as the rail's `autorenew` button does.
    Orient,
    /// Lays the plate out so no two objects overlap.
    Arrange,
    /// Copies the selection, as the rail's copy button does.
    Duplicate,
    /// Opens the rename prompt, as `Rename plate…` in the plate options does.
    RenamePrompt,
    /// Opens or shuts the shortcuts window, as `?` and `F1` do (D88).
    Shortcuts,
    /// Locks or unlocks the active plate: `plate-lock on|off|toggle`.
    PlateLock(String),
    /// Copies the active plate (its objects included) onto a new one.
    PlateDuplicate,
    /// Empties the active plate.
    PlateClear,
    /// Deletes the active plate.
    PlateDelete,
    /// Renames the plate.
    RenamePlate(String),
    /// Adds an empty plate and switches to it, as the plate cluster's `+` does.
    PlateAdd,
    /// Switches to plate N (1-based, the number the list draws).
    PlateSelect(usize),
    /// Opens one of the strip's menus (`plate`, `slice`, `export`) or closes them (`none`).
    ///
    /// Menus are the one part of the interface a screenshot cannot otherwise reach here: no
    /// pointer can be injected, so without this a menu could only be trusted, not seen.
    Menu(String),
    /// Turns the selection, in degrees about X, Y and Z.
    Rotate {
        x: f32,
        y: f32,
        z: f32,
    },
    /// Scales the selection uniformly, as the scale card's one field does (D100).
    Scale {
        factor: f32,
    },
    /// Puts text in the settings page's search box: the way to photograph or read a
    /// particular row without a pointer.
    Search(String),
    /// Opens or shuts the object drawer: `objects-panel open|close|toggle` (D98).
    ///
    /// The drawer is a control with a toggle in the strip, and nothing here can press it.
    ObjectsPanel(String),
    /// Hides or shows an object: `visible N on|off`, N being the 1-based row the drawer draws.
    Visible {
        index: usize,
        on: bool,
    },
    /// Renames an object: `rename-object N NAME`.
    RenameObject {
        index: usize,
        name: String,
    },
    /// Centres the selection on the bed in X/Y, as the drawer's `Centre` does.
    Centre,
    /// Opens or shuts Qt's object settings dialog: `object-settings open|close|toggle` (D99).
    ///
    /// Its rows are toggles with a value under them; without this, a value could only be typed.
    ObjectSettings(String),
    /// Sets one setting on one object: `object-setting walls=4` (D99).
    ObjectSetting {
        key: String,
        value: String,
    },
    /// Puts one setting back to the plate's: `object-reset walls`.
    ObjectReset(String),
    /// Sets the layer-height band of one object: `object-band FROM TO HEIGHT` (D99).
    ObjectBand {
        from: f64,
        to: f64,
        height: f64,
    },
    /// Gives one object the plate's uniform layer height.
    ObjectUniform,
    /// Answers the close guard the way its own keys do: `close-guard save|discard|cancel`.
    ///
    /// The card is the one question a person meets because a *script* or the compositor asked the
    /// window to close, and a button that can only be hit with a pointer cannot be answered from
    /// here — the same reason `hover` and `menu` exist (D96).
    CloseGuard(String),
    /// Back to the model.
    Preview,
    /// Which of the two the viewport shows: `true` for the toolpath, `false` for the models.
    ///
    /// The header's `Model | Preview` switch is a click, and nothing on this machine can inject
    /// one, so a capture of the preview could not be reproduced by a script (D113).
    Mode(bool),
    /// Frame everything on the plate.
    Frame,
    /// Puts the pointer on a control: its fill *and* its tooltip, after Qt's 450 ms delay.
    ///
    /// `hover add` names one of the active plate's buttons by its icon, `hover name` its name
    /// plate, `hover view-top` one of the window's own (the camera card, the tool rail). No
    /// pointer can be injected on this machine — `hl.dsp.cursor.move` misses a 34 px button by
    /// 5–45 px — so without this neither the fill nor the hint could be seen (D94, D95).
    Hover(String),
    /// Turns the camera: `orbit DX DY` in degrees, as a middle-drag does. The only way to
    /// photograph an orbit on this machine — nothing here can inject a pointer.
    Orbit {
        dx: f32,
        dy: f32,
    },
    /// Sits the camera at a named view: `view iso|top|bottom|front|back|left|right`.
    View(String),
    /// Zooms by wheel lines: `zoom 5` moves the eye closer, `zoom -5` further away (D102).
    Zoom(f32),
    /// Pan the camera by a drag of `dx dy` pixels, as a middle or right drag does.
    Pan {
        dx: f32,
        dy: f32,
    },
    /// Report the camera: heading, tilt, distance and what it is looking at.
    Camera,
    /// Report every line type and whether it is drawn.
    Roles,
    /// Put the camera back where it starts: the isometric view, framed on the bed.
    CameraReset,
    /// Put every object back on the plate.
    PlaceOnBed,
    /// Shows or hides one line type in the preview legend, by its label.
    Legend(String),
    /// The machine catalogue: Qt's second button on the printer row (D143).
    Catalogue(String),
    /// The Home screen (D144).
    Home,
    /// How many moves of each kind the plan holds: beads, travel, wipe, retract, unretract, seam
    /// (D146).
    Kinds,
    /// printer: the Device screen's status line, read from the configured host (D148).
    Printer,
    /// printer set HOST[:PORT]: what the address field will write when Connect is pressed.
    PrinterSet(String),
    /// device [open|close|state|connect HOST]: the Device screen and what it shows (D148).
    Device(String),
    /// mode home|device: the two screens over the plate, which are modes of the window too.
    Screen(String),
    /// send [print]: the export menu's Send to printer... / Send and print (D150).
    Send(bool),
    /// page: the printer's own front end (D151), and the embedded page's own input (D152).
    Page,
    /// page <click X Y | scroll N | type TEXT | key NAME>: drive the embedded page.
    PageInput(String),
    /// One row of the legend's Options group: the kind and whether it is drawn (D147).
    Option {
        kind: String,
        on: bool,
    },
    /// What the preview legend colours beads by: `feature`, `height` or `width` (D141).
    ///
    /// Qt's header is a `ComboBox` of thirteen view types; these are the three this engine can
    /// answer from the plan it already has.
    LegendView(String),
    /// legend-rows all|folded: whether the row list shows every line type or the five busiest.
    LegendRows(String),
    /// legend-options open|shut: the fold Qt keeps travel, wipe, the retractions and the seam in.
    /// panel left|right, panel width N: which side the settings sidebar docks on, and how wide.
    Panel(String),
    /// preferences [open|close]: the Preferences card the File menu opens.
    Preferences(String),
    /// about [open|close]: the About card.
    About(String),
    LegendOptions(String),
    /// The layer range the preview draws: `layers 20-40`, or `layers all`.
    Layers(String),
    /// Cycles the layer slider's chip: `RANGE`, `ALL`, `1 LAYER`.
    LayerMode,
    /// The moves of the cut layer the preview draws: `moves 40-120`, or `moves all`.
    Moves(String),
    /// Cuts the model at layer N (1-based), as dragging the upper handle does.
    Layer(usize),
    /// The plate the profile prints on.
    Bed,
    /// theme [NAME|next]: a colour scheme by name, or the next one; no word reports it.
    Theme(Option<String>),
    /// The gizmo/handle state, which is what a screenshot of a selection depends on.
    Tools,
    /// Help, in one line per command.
    Help,
    /// Close the window.
    Quit,
}

impl Command {
    /// Reads one line.
    ///
    /// Arguments are taken from the rest of the line verbatim, so a path with a space needs no
    /// quoting and a G-code setting keeps its spaces.
    pub fn parse(line: &str) -> Result<Command, String> {
        let line = line.trim();
        if line.is_empty() {
            return Err("empty command".to_owned());
        }
        let (verb, rest) = match line.split_once(char::is_whitespace) {
            Some((verb, rest)) => (verb, rest.trim()),
            None => (line, ""),
        };
        let need = |what: &str| -> Result<String, String> {
            if rest.is_empty() {
                Err(format!("{what} needs an argument"))
            } else {
                Ok(rest.to_owned())
            }
        };
        let command = match verb {
            "help" => Command::Help,
            "state" => Command::State,
            "open" => Command::Open(need("open")?),
            "save" => Command::Save(need("save")?),
            "save-project" => Command::SaveProject(need("save-project")?),
            "slice" => Command::Slice,
            "slice-all" => Command::SliceAll,
            "cancel" => Command::Cancel,
            "wait" => {
                let seconds = if rest.is_empty() {
                    120.0
                } else {
                    rest.parse::<f64>()
                        .map_err(|_| format!("wait wants seconds, not '{rest}'"))?
                };
                Command::Wait(seconds)
            }
            "presets" => Command::Presets(need("presets")?),
            "preset" => {
                let (kind, name) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| "preset wants <machine|process|filament> <name>".to_owned())?;
                Command::Preset {
                    kind: kind.to_owned(),
                    name: name.trim().to_owned(),
                }
            }
            "preset-save" => {
                let (kind, name) = rest.split_once(char::is_whitespace).ok_or_else(|| {
                    "preset-save wants <machine|process|filament> <name>".to_owned()
                })?;
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return Err("preset-save needs a name after the scope".to_owned());
                }
                Command::PresetSave {
                    kind: kind.to_owned(),
                    name,
                }
            }
            "preset-write" => Command::PresetWrite {
                kind: rest.trim().to_owned(),
            },
            "preset-rename" => {
                let (kind, to) = rest.split_once(' ').ok_or_else(|| {
                    "preset-rename wants <machine|process|filament> <new name>".to_owned()
                })?;
                let to = to.trim().to_owned();
                if to.is_empty() {
                    return Err("preset-rename needs a new name".to_owned());
                }
                Command::PresetRename {
                    kind: kind.to_owned(),
                    to,
                }
            }
            "preset-delete" => Command::PresetDelete {
                kind: rest.trim().to_owned(),
            },
            "set" => {
                let (name, value) = rest.split_once('=').ok_or_else(|| {
                    "set wants NAME=VALUE, as the settings page's rows do".to_owned()
                })?;
                Command::Set {
                    name: name.trim().to_owned(),
                    value: value.to_owned(),
                }
            }
            "edit" => {
                let (name, value) = rest.split_once('=').ok_or_else(|| {
                    "edit wants NAME=VALUE, as the settings page's rows do".to_owned()
                })?;
                Command::Edit {
                    name: name.trim().to_owned(),
                    value: value.to_owned(),
                }
            }
            "step" => {
                let (name, direction) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| "step wants NAME up|down".to_owned())?;
                let direction = match direction.trim() {
                    "up" | "+1" => 1,
                    "down" | "-1" => -1,
                    other => {
                        return Err(format!("step wants up or down, not '{other}'"));
                    }
                };
                Command::Step {
                    name: name.trim().to_owned(),
                    direction,
                }
            }
            "paint" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() != 2 {
                    return Err("paint wants X Y in window pixels".to_owned());
                }
                let number = |text: &str| {
                    text.parse::<f32>()
                        .map_err(|_| format!("'{text}' is not a number"))
                };
                Command::Paint {
                    x: number(parts[0])?,
                    y: number(parts[1])?,
                }
            }
            "reset" => Command::Reset(need("reset")?),
            "preset-card" => Command::PresetCard(need("preset-card")?),
            "preset-editor" => Command::PresetEditor(need("preset-editor")?),
            "preset-editor-close" => Command::PresetEditorClose,
            "preset-combo" => Command::PresetCombo(need("preset-combo")?),
            "preset-compare" => Command::PresetCompare,
            "preset-add-printer" => Command::PresetAddPrinter,
            "preset-changes" => Command::PresetChanges,
            "preset-import" => Command::PresetImport(need("preset-import")?),
            "overrides" => Command::Overrides,
            "shortcuts" => Command::Shortcuts,
            "objects" => Command::Objects,
            "select" => {
                if rest == "all" {
                    return Ok(Command::SelectAll);
                }
                let numbers = rest
                    .split_whitespace()
                    .map(|part| {
                        part.parse::<usize>()
                            .map_err(|_| format!("select wants an object number, not '{part}'"))
                    })
                    .collect::<Result<Vec<usize>, String>>()?;
                match numbers.len() {
                    0 => return Err("select wants an object number, or 'all'".to_owned()),
                    1 => Command::Select(numbers[0]),
                    _ => Command::SelectMany(numbers),
                }
            }
            "placement" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() != 3 {
                    return Err("placement wants X Y Z in millimetres".to_owned());
                }
                let number = |text: &str| {
                    text.parse::<f32>()
                        .map_err(|_| format!("'{text}' is not a number"))
                };
                Command::Placement {
                    x: number(parts[0])?,
                    y: number(parts[1])?,
                    z: number(parts[2])?,
                }
            }
            "tool" => Command::Tool(need("tool")?),
            // The ruler's own name, so `cmd measure` arms it without knowing the tool table.
            "measure" => Command::Tool("measure".to_owned()),
            "fuzzy" => Command::Fuzzy,
            // `text` opens Qt's text dialog; `text-add SIZE THICKNESS TEXT...`
            // adds a line with this machine's first font, which is what a capture needs.
            "text" => {
                if rest.is_empty() {
                    Command::Text
                } else {
                    Command::TextAdd(rest.to_owned())
                }
            }
            "text-add" => Command::TextAdd(need("text-add")?),
            "settings" => Command::Settings(if rest.is_empty() {
                None
            } else {
                Some(rest.to_owned())
            }),
            "settings-page" => Command::SettingsPage(need("settings-page")?),
            "search" => Command::Search(need("search")?),
            "orient" => Command::Orient,
            "arrange" => Command::Arrange,
            "duplicate" => Command::Duplicate,
            "menu" => Command::Menu(need("menu")?),
            "panel" => Command::Panel(need("panel")?),
            "preferences" => Command::Preferences(rest.trim().to_owned()),
            "about" => Command::About(rest.trim().to_owned()),
            "rename-prompt" => Command::RenamePrompt,
            "plate-lock" => Command::PlateLock(need("plate-lock")?),
            "plate-duplicate" => Command::PlateDuplicate,
            "plate-clear" => Command::PlateClear,
            "plate-delete" => Command::PlateDelete,
            "rename-plate" => Command::RenamePlate(need("rename-plate")?),
            "plate" => {
                if rest == "add" {
                    Command::PlateAdd
                } else {
                    let index = rest.parse::<usize>().map_err(|_| {
                        format!("plate wants 'add' or a plate number, not '{rest}'")
                    })?;
                    Command::PlateSelect(index)
                }
            }
            "rotate" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() != 3 {
                    return Err("rotate wants X Y Z in degrees".to_owned());
                }
                let number = |text: &str| {
                    text.parse::<f32>()
                        .map_err(|_| format!("'{text}' is not a number"))
                };
                Command::Rotate {
                    x: number(parts[0])?,
                    y: number(parts[1])?,
                    z: number(parts[2])?,
                }
            }
            "scale" => {
                let factor = rest
                    .parse::<f32>()
                    .map_err(|_| format!("scale wants a factor, not '{rest}'"))?;
                Command::Scale { factor }
            }
            "preview" => Command::Preview,
            "mode" => match rest {
                "model" => Command::Mode(false),
                "preview" => Command::Mode(true),
                // The two screens over the plate are modes of the window as well, so the same
                // verb reaches them (D108).
                "home" => Command::Screen("home".to_owned()),
                "device" => Command::Screen("device".to_owned()),
                other => {
                    return Err(format!(
                        "mode wants 'model', 'preview', 'home' or 'device', not '{other}'"
                    ));
                }
            },
            "page" => {
                let rest = rest.trim();
                if rest.is_empty() {
                    Command::Page
                } else {
                    Command::PageInput(rest.to_owned())
                }
            }
            "send" => match rest {
                "" => Command::Send(false),
                "print" => Command::Send(true),
                other => return Err(format!("send wants nothing or 'print', not '{other}'")),
            },
            "frame" => Command::Frame,
            "orbit" => {
                let (dx, dy) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| "orbit wants <dx> <dy> in pixels".to_owned())?;
                let parse = |text: &str, which: &str| {
                    text.trim()
                        .parse::<f32>()
                        .map_err(|_| format!("orbit wants {which} in pixels, not '{text}'"))
                };
                Command::Orbit {
                    dx: parse(dx, "dx")?,
                    dy: parse(dy, "dy")?,
                }
            }
            "view" => Command::View(need("view")?),
            "zoom" => {
                let lines = rest
                    .parse::<f32>()
                    .map_err(|_| format!("zoom wants wheel lines, not '{rest}'"))?;
                Command::Zoom(lines)
            }
            // The camera, as the mouse moves it: a drag of `dx dy` pixels is exactly what a
            // middle-button pan or a left-button orbit sends, so a capture can be aimed — and an
            // assertion can check what the gesture did (D108).
            "pan" => {
                let (dx, dy) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| "pan wants <dx> <dy> in pixels".to_owned())?;
                let parse = |text: &str, which: &str| {
                    text.trim()
                        .parse::<f32>()
                        .map_err(|_| format!("pan wants {which} in pixels, not '{text}'"))
                };
                Command::Pan {
                    dx: parse(dx, "dx")?,
                    dy: parse(dy, "dy")?,
                }
            }
            "camera" => match rest.trim() {
                "" => Command::Camera,
                "reset" => Command::CameraReset,
                other => {
                    return Err(format!(
                        "camera takes nothing or 'reset', not '{other}' (for the rest use pan, orbit, zoom, view)"
                    ));
                }
            },
            "hover" => Command::Hover(need("hover")?),
            "close-guard" => Command::CloseGuard(need("close-guard")?),
            "objects-panel" => Command::ObjectsPanel(need("objects-panel")?),
            "visible" => {
                let (number, on) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| "visible wants <object> on|off".to_owned())?;
                let index = number
                    .parse::<usize>()
                    .map_err(|_| format!("visible wants an object number, not '{number}'"))?;
                let on = match on.trim().to_ascii_lowercase().as_str() {
                    "on" | "show" | "true" => true,
                    "off" | "hide" | "false" => false,
                    other => return Err(format!("visible takes on or off, not '{other}'")),
                };
                Command::Visible { index, on }
            }
            "rename-object" => {
                let (number, name) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| "rename-object wants <object> <name>".to_owned())?;
                let index = number
                    .parse::<usize>()
                    .map_err(|_| format!("rename-object wants an object number, not '{number}'"))?;
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return Err("rename-object needs a name".to_owned());
                }
                Command::RenameObject { index, name }
            }
            "centre" | "center" => Command::Centre,
            "object-settings" => Command::ObjectSettings(need("object-settings")?),
            "object-setting" => {
                let (key, value) = rest.split_once('=').ok_or_else(|| {
                    "object-setting wants KEY=VALUE, as the settings page's rows do".to_owned()
                })?;
                Command::ObjectSetting {
                    key: key.trim().to_owned(),
                    value: value.to_owned(),
                }
            }
            "object-reset" => Command::ObjectReset(need("object-reset")?),
            "object-band" => {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() != 3 {
                    return Err("object-band wants FROM TO HEIGHT in millimetres".to_owned());
                }
                let number = |text: &str| {
                    text.parse::<f64>()
                        .map_err(|_| format!("'{text}' is not a number"))
                };
                Command::ObjectBand {
                    from: number(parts[0])?,
                    to: number(parts[1])?,
                    height: number(parts[2])?,
                }
            }
            "object-uniform" => Command::ObjectUniform,
            "place-on-bed" => Command::PlaceOnBed,
            "legend" => Command::Legend(rest.trim().to_owned()),
            "legend-view" => Command::LegendView(need("legend-view")?),
            "legend-rows" => Command::LegendRows(need("legend-rows")?),
            "legend-options" => Command::LegendOptions(need("legend-options")?),
            "home" => Command::Home,
            "kinds" => Command::Kinds,
            "printer" => {
                let rest = rest.trim();
                match rest.strip_prefix("set ") {
                    Some(address) => Command::PrinterSet(address.trim().to_owned()),
                    None if rest.is_empty() => Command::Printer,
                    None => {
                        return Err(format!(
                            "printer wants no argument or 'set HOST[:PORT]', not '{rest}'"
                        ));
                    }
                }
            }
            "option" => {
                let (kind, state) = rest
                    .split_once(char::is_whitespace)
                    .ok_or_else(|| "option wants KIND on|off".to_owned())?;
                let on = match state.trim() {
                    "on" | "show" | "shown" => true,
                    "off" | "hide" | "hidden" => false,
                    other => return Err(format!("option wants on or off, not '{other}'")),
                };
                Command::Option {
                    kind: kind.trim().to_lowercase(),
                    on,
                }
            }
            "device" => Command::Device(rest.trim().to_owned()),
            "catalogue" => Command::Catalogue(if rest.trim().is_empty() {
                "open".to_owned()
            } else {
                rest.trim().to_lowercase()
            }),
            // `roles` is the legend's state as data: a look that depends on which line types are
            // showing cannot be reproduced without it (D108).
            "roles" => Command::Roles,
            "layers" => Command::Layers(need("layers")?),
            "layer-mode" => Command::LayerMode,
            "moves" => Command::Moves(need("moves")?),
            "layer" => {
                let index = rest
                    .parse::<usize>()
                    .map_err(|_| format!("layer wants a number, not '{rest}'"))?;
                Command::Layer(index)
            }
            "bed" => Command::Bed,
            "theme" => Command::Theme(if rest.trim().is_empty() {
                None
            } else {
                Some(rest.trim().to_owned())
            }),
            "tools" => Command::Tools,
            "quit" => Command::Quit,
            other => return Err(format!("unknown command '{other}' (try help)")),
        };
        Ok(command)
    }

    /// The one-line usage list, for `help`.
    pub fn help() -> String {
        [
            "state                     one line per fact about the window",
            "open PATH                 open a model or a project",
            "shortcuts                 open or shut the keyboard shortcut list",
            "objects                   the objects on the plate, one per line",
            "select N                  select object N (1-based)",
            "select N M …              select several: the last one is the primary",
            "select all                select every object, as Ctrl+A does",
            "placement X Y Z           move the selection",
            "tool move|rotate|scale|face|cut|measure|support|seam|none   arm or disarm a tool",
            "measure                   arm or disarm the ruler (Qt's U)",
            "presets machine|process|filament   the names the library offers",
            "preset machine|process|filament NAME   choose one",
            "preset-save machine|process|filament NAME   save these settings as a new preset",
            "preset-card machine|process|filament   show the save-as card",
            "preset-editor machine|process|filament   what the gear opens: that scope's settings",
            "preset-editor-close                      close that dialog",
            "preset-combo open|close                   open or close the dialog's Preset combo box",
            "preset-compare                          compare saved presets in the open editor",
            "preset-add-printer                      toggle local machine creation in the printer editor",
            "preset-changes                          review edits in the editor or sidebar",
            "preset-import PATH                       review a file in the open preset editor",
            "set NAME=VALUE            change a setting, as the page does",
            "edit NAME=VALUE           type into one row's editor; the next focus change commits it",
            "step NAME up|down         step one setting, as a wheel notch or Up/Down does",
            "paint X Y                 paint one dab with the armed brush at window pixels",
            "reset NAME                put one setting back",
            "overrides                 every changed setting",
            "slice                     start slicing",
            "slice-all                 slice every plate in one run",
            "plate-lock on|off|toggle  lock the active plate (read-only)",
            "plate-duplicate           copy the active plate onto a new one",
            "plate-clear               empty the active plate",
            "plate-delete              delete the active plate",
            "rename-prompt             open the rename prompt",
            "wait [SECONDS]            wait for the running slice",
            "cancel                    stop the running slice",
            "save PATH                 write the G-code there",
            "save-project PATH         write the plate there",
            "settings [LOCATION]       show the settings page",
            "search TEXT               type into the settings page's search box",
            "orient                    auto-orient the selection: its lowest pose",
            "rotate X Y Z              turn the selection, in degrees",
            "scale F                   scale the selection uniformly, as the card does",
            "arrange                   lay the plate out so nothing overlaps",
            "duplicate                 copy the selection",
            "menu file                 the header's File menu",
            "menu plate|slice|export|none   open a menu of the strip over the viewport",
            "menu plate-options        the plate's own actions",
            "rename-plate NAME         rename the plate",
            "plate add                 add an empty plate and switch to it",
            "plate N                   switch to plate N (1-based)",
            "preview                   back to the model",
            "mode model|preview        which of the two the viewport draws",
            "frame                     frame the plate",
            "view iso|top|bottom|front|back|left|right   sit the camera at a named view",
            "zoom LINES                wheel lines: positive moves the eye closer",
            "orbit DX DY               turn the camera, in degrees, as a middle-drag does",
            concat!(
                "hover NAME|none           the fill and the hint on a control: a plate button ",
                "by its icon (add, delete, lock…), `name`, view-iso…view-projection, ",
                "rail-move…rail-face",
            ),
            "place-on-bed              put every object on the plate",
            "roles                     every line type, and whether it is drawn",
            "legend ROLE               show or hide one line type in the preview legend",
            "legend-view feature|height|width   what the legend colours beads by",
            "legend-rows all|folded              every line type, or the five that printed",
            "legend-options open|shut            the Options fold: travel, wipe, retractions, seam",
            "theme [NAME|next]                  a colour scheme by name, or the next one",
            "panel left|right                   which side the settings sidebar docks on",
            "panel width N                      its width in pixels, 320-680",
            "preferences [open|close]           the Preferences card",
            "about [open|close]                 the About card",
            "printer                            the printer's state line, or why there is none",
            "printer set HOST[:PORT]             store the printer's address and key it there",
            "device [open|close]                 the Device screen",
            "mode home|model|preview|device      which screen the window shows",
            "send [print]                       send the slice to the printer, optionally starting it",
            "page                              the printer's front-end list for the Device tab",
            "page click X Y | scroll N | type TEXT | key NAME   drive the embedded page",
            "page info                         the page's own size and where it is drawn",
            "device connect HOST[:PORT]          the address field's Connect, without a pointer",
            "device state                       the panel's line, temperatures and file count",
            "catalogue [open|close]     the machine catalogue, as the printer row's grid button does",
            "home                      the Home screen: start, recently opened",
            "kinds                     moves per kind: beads, travel, wipe, retract, unretract, seam",
            "option travel|wipe|retract|unretract|seam on|off   one Options row in the legend",
            "layers A-B|all            the layer range the preview draws",
            "layer-mode                cycle RANGE / ALL / 1 LAYER",
            "layer N                   cut the model at layer N (1-based)",
            "moves A-B|all             the moves of the cut layer the preview draws",
            "bed                       the plate's size",
            "theme                     the colour scheme",
            "close-guard save|discard|cancel   answer the \"save before closing?\" card",
            "objects-panel open|close|toggle  Qt's object drawer",
            "object-settings open|close|toggle  Qt's object settings dialog (Ctrl+Shift+P)",
            "object-setting KEY=VALUE  set one print setting on the selected object",
            "object-reset KEY          give one setting back to the plate",
            "object-band FROM TO HEIGHT  a layer-height band, as the dialog's Apply does",
            "object-uniform            back to the printer's layer height",
            "visible N on|off          hide or show object N (1-based), as the drawer's eye does",
            "rename-object N NAME      rename object N",
            "centre                    centre the selection on the bed",
            "quit                      close the window (asks first when there is unsaved work)",
        ]
        .join("\n")
    }
}

/// The listening end of the channel.
pub struct ControlServer {
    path: PathBuf,
    requests: Receiver<Request>,
}

impl ControlServer {
    /// Binds `path` and starts reading.
    ///
    /// An existing socket file is removed first: a crashed run leaves one behind, and a
    /// stale file that cannot be bound is the kind of failure that looks like "the app is not
    /// listening" when it is.
    pub fn start(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)
            .map_err(|error| format!("cannot listen on {}: {error}", path.display()))?;
        let (sender, requests) = channel();
        std::thread::Builder::new()
            .name("nextlayer-control".to_owned())
            .spawn(move || serve(listener, sender))
            .map_err(|error| format!("cannot start the control thread: {error}"))?;
        Ok(Self { path, requests })
    }

    /// The socket a client connects to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The next request, if a client is waiting.
    pub fn try_recv(&self) -> Option<Request> {
        self.requests.try_recv().ok()
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn serve(listener: UnixListener, sender: Sender<Request>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let sender = sender.clone();
        // One thread per connection: a client may hold its connection open waiting for a
        // slice, and the next client must not queue behind it.
        let _ = std::thread::Builder::new()
            .name("nextlayer-control-client".to_owned())
            .spawn(move || answer(stream, sender));
    }
}

fn answer(stream: UnixStream, sender: Sender<Request>) {
    let mut writer = match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let text = match Command::parse(&line) {
        Ok(command) => command,
        Err(reason) => {
            let _ = writeln!(writer, "error {reason}");
            return;
        }
    };
    let (reply, answer) = channel();
    if sender
        .send(Request {
            command: text,
            reply,
        })
        .is_err()
    {
        let _ = writeln!(writer, "error the window is gone");
        return;
    }
    match answer.recv() {
        Ok(text) => {
            let _ = writer.write_all(text.as_bytes());
            if !text.ends_with('\n') {
                let _ = writer.write_all(b"\n");
            }
        }
        Err(_) => {
            let _ = writeln!(writer, "error the window did not answer");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verbs_parse_with_their_arguments() {
        assert_eq!(Command::parse("slice"), Ok(Command::Slice));
        // Which of the two the viewport draws: the header's switch is a click, and a capture of
        // the preview has to be reproducible from a script (D113).
        assert_eq!(Command::parse("mode preview"), Ok(Command::Mode(true)));
        assert_eq!(Command::parse("mode model"), Ok(Command::Mode(false)));
        assert!(
            Command::parse("mode both")
                .unwrap_err()
                .contains("mode wants")
        );
        assert_eq!(
            Command::parse("open /tmp/parts/3DBenchy.stl"),
            Ok(Command::Open("/tmp/parts/3DBenchy.stl".to_owned()))
        );
        // The rest of the line is the argument, so spaces need no quoting.
        assert_eq!(
            Command::parse("save /tmp/my parts/benchy.gcode"),
            Ok(Command::Save("/tmp/my parts/benchy.gcode".to_owned()))
        );
        assert_eq!(
            Command::parse("set start_gcode=M104 S200 ; warm up"),
            Ok(Command::Set {
                name: "start_gcode".to_owned(),
                value: "M104 S200 ; warm up".to_owned()
            })
        );
        assert_eq!(
            Command::parse("edit layer_height=0.31"),
            Ok(Command::Edit {
                name: "layer_height".to_owned(),
                value: "0.31".to_owned()
            })
        );
        assert_eq!(
            Command::parse("step layer_height up"),
            Ok(Command::Step {
                name: "layer_height".to_owned(),
                direction: 1
            })
        );
        assert_eq!(
            Command::parse("step layer_height down"),
            Ok(Command::Step {
                name: "layer_height".to_owned(),
                direction: -1
            })
        );
        assert_eq!(
            Command::parse("paint 660 490"),
            Ok(Command::Paint { x: 660.0, y: 490.0 })
        );
        assert_eq!(
            Command::parse("preset machine Voron 2.4 350"),
            Ok(Command::Preset {
                kind: "machine".to_owned(),
                name: "Voron 2.4 350".to_owned()
            })
        );
        assert_eq!(
            Command::parse("placement 100 100 0.2"),
            Ok(Command::Placement {
                x: 100.0,
                y: 100.0,
                z: 0.2
            })
        );
        assert_eq!(
            Command::parse("preset-save process 2.4 0.24"),
            Ok(Command::PresetSave {
                kind: "process".to_owned(),
                name: "2.4 0.24".to_owned()
            })
        );
        assert_eq!(Command::parse("wait"), Ok(Command::Wait(120.0)));
        assert_eq!(Command::parse("wait 5"), Ok(Command::Wait(5.0)));
        assert_eq!(
            Command::parse("settings Filament"),
            Ok(Command::Settings(Some("Filament".to_owned())))
        );
        assert_eq!(Command::parse("settings"), Ok(Command::Settings(None)));
        // The plate list cannot be clicked here, so adding and choosing plates are verbs.
        assert_eq!(Command::parse("plate add"), Ok(Command::PlateAdd));
        assert_eq!(Command::parse("plate 2"), Ok(Command::PlateSelect(2)));
        assert_eq!(
            Command::parse("legend Support interface"),
            Ok(Command::Legend("Support interface".to_owned()))
        );
        // The legend's header is a picker of colour views, and the channel names it with the
        // same three ids the code uses (D141).
        assert_eq!(
            Command::parse("legend-view height"),
            Ok(Command::LegendView("height".to_owned()))
        );
        // The Options group's rows, one verb each (D147).
        assert_eq!(
            Command::parse("option travel on"),
            Ok(Command::Option {
                kind: "travel".to_owned(),
                on: true
            })
        );
        assert!(Command::parse("option travel sideways").is_err());
        assert_eq!(
            Command::parse("menu plate"),
            Ok(Command::Menu("plate".to_owned()))
        );
    }

    #[test]
    fn a_command_that_makes_no_sense_says_why() {
        assert!(Command::parse("").is_err());
        assert!(
            Command::parse("fly away")
                .unwrap_err()
                .contains("unknown command")
        );
        assert!(
            Command::parse("open")
                .unwrap_err()
                .contains("needs an argument")
        );
        assert!(
            Command::parse("set layer_height")
                .unwrap_err()
                .contains("NAME=VALUE")
        );
        assert!(
            Command::parse("placement 1 2")
                .unwrap_err()
                .contains("X Y Z")
        );
        assert!(
            Command::parse("select")
                .unwrap_err()
                .contains("object number")
        );
        assert!(
            Command::parse("preset-save process")
                .unwrap_err()
                .contains("preset-save wants")
        );
        assert!(Command::parse("plate").unwrap_err().contains("plate wants"));
        assert!(
            Command::parse("plate second")
                .unwrap_err()
                .contains("plate wants")
        );
    }

    #[test]
    fn help_lists_every_verb_a_person_would_reach_for() {
        let help = Command::help();
        for verb in [
            "state",
            "open",
            "slice",
            "slice-all",
            "wait",
            "save",
            "preset",
            "set",
            "settings",
            "search",
            "shot",
        ] {
            if verb == "shot" {
                // `shot` is the client's job: the window cannot capture a screen it is not
                // allowed to look at. The help is the window's own verbs.
                continue;
            }
            assert!(help.contains(verb), "help does not mention {verb}");
        }
    }
}
