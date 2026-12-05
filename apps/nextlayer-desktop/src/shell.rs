// SPDX-License-Identifier: AGPL-3.0-or-later
//! The application shell: header, side panels, 3D viewport, status bar.
//!
//! The shell owns the `Document` entity and hands it to the viewport and the
//! transform panel. Both observe it, so a command from either one updates the
//! other without the shell passing messages around.

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathPromptOptions, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, px,
    relative, rgb,
};

use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

use nextlayer_core::{Document, ObjectId, PlateId};
use nextlayer_viewport::{Projection, ViewPreset};

use crate::control::{Command, ControlServer};
use crate::icons;
use crate::name_prompt::{NamePrompt, NamePromptEvent};
use crate::preset_card::{PresetCard, PresetCardEvent};
use crate::preview::{LayerMode, ToolpathState};
use crate::settings_page::SettingsPage;
use crate::slice_panel::{PanelEvent, PresetKind, SlicePanel};
use crate::transform_panel::TransformPanel;
use crate::viewport_view::{PlateAction, ViewportEvent, ViewportView};

/// The menus over the viewport, and the list under the plate selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitMenu {
    /// `Slice plate ▾`: this plate, or every plate.
    Slice,
    /// `Export G-code ▾`: write the file, or send it to the printer.
    Export,
    /// The selector's list: every plate, the active one marked. Qt's `plateList`, which is
    /// what keeps fourteen plates down to one control on the bar.
    PlateList,
    /// `Plate options…`, opened from the bottom of that list the way Qt opens it: the things
    /// done to a plate rather than to what is on it.
    Plate,
}

/// Which of the layer slider's two handles a press is moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SliderHandle {
    /// The cut: everything below it is drawn up to this layer.
    Upper,
    /// The bottom of the range: everything below it is hidden.
    Lower,
}

/// One row of the plate list.
///
/// Qt's `plateListEntries` is one row per plate (its name, `active` while it is the one you
/// are on, `locked` once locks exist) and then `Plate options…` under a rule. No object counts:
/// the list is for choosing a plate, and Qt does not turn it into a table.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PlateListRow {
    /// The plate this row switches to; `None` for the options row.
    plate: Option<PlateId>,
    label: String,
    hint: &'static str,
    /// The plate the window is working on, drawn with a tick.
    active: bool,
    /// A rule above this row: Qt puts one before `Plate options…`.
    separator: bool,
}

/// The rows the plate selector opens, built from the document so the list cannot disagree
/// with what the window is working on.
fn plate_list_rows(document: &Document) -> Vec<PlateListRow> {
    let active = document.plate_id();
    let mut rows: Vec<PlateListRow> = document
        .plates()
        .iter()
        .map(|plate| PlateListRow {
            plate: Some(plate.id()),
            label: plate.name().to_owned(),
            // `locked` before `active`: a read-only plate is the fact that changes what a
            // click does, and the hint is one elided line (D81).
            hint: if plate.locked() {
                "locked"
            } else if plate.id() == active {
                "active"
            } else {
                ""
            },
            active: plate.id() == active,
            separator: false,
        })
        .collect();
    rows.push(PlateListRow {
        plate: None,
        label: "Plate options…".to_owned(),
        hint: "",
        active: false,
        separator: true,
    });
    rows
}

/// A chevron press: open its menu, or shut it if it is already the one open.
///
/// One button cannot leave two menus open, and pressing the chevron that opened a menu is
/// how it is expected to close again.
fn chevron_pressed(current: Option<SplitMenu>, wanted: SplitMenu) -> Option<SplitMenu> {
    if current == Some(wanted) {
        None
    } else {
        Some(wanted)
    }
}

/// What a split menu offers: id, label, the hint beside it, and whether it can be pressed.
///
/// Qt's `sliceMenu` is `Slice plate` plus `Slice all plates` (disabled below two plates);
/// its `exportMenu` is `Export G-code…` plus `Send to printer…`. The second entry of each is
/// kept as a disabled row that names its reason, so the menu says what is missing instead of
/// quietly offering less.
fn split_entries(
    menu: SplitMenu,
    plates: usize,
    has_objects: bool,
    running: bool,
    can_save: bool,
    locked: bool,
) -> Vec<(&'static str, &'static str, &'static str, bool)> {
    match menu {
        SplitMenu::Slice => vec![
            (
                "slice-plate",
                "Slice plate",
                "the active plate",
                has_objects && !running,
            ),
            (
                "slice-all",
                "Slice all plates",
                if plates > 1 {
                    // Two words: "every plate, in order" came out elided as "every plate, i…".
                    "every plate"
                } else {
                    "only one plate"
                },
                plates > 1 && has_objects && !running,
            ),
        ],
        SplitMenu::Plate => {
            // Qt's `plateMenuEntries`, in Qt's order (D81): rename, duplicate, lock, clear,
            // rule, delete. `Delete plate` is refused at one plate, as Qt refuses it. The
            // three rows the old menu carried (drop to bed, arrange, add) follow a rule of
            // their own: they are plate actions too, but Qt keeps them on the rail and this
            // menu is where this application has always offered them.
            let rows = vec![
                ("plate-rename", "Rename plate…", "", true),
                ("plate-duplicate", "Duplicate plate", "keeps objects", true),
                (
                    "plate-lock",
                    if locked { "Unlock plate" } else { "Lock plate" },
                    "read-only",
                    true,
                ),
                (
                    "plate-clear",
                    "Clear the plate",
                    "keep it",
                    has_objects && !locked,
                ),
                ("sep", "", "", false),
                (
                    "plate-delete",
                    "Delete plate",
                    if plates > 1 { "" } else { "only one plate" },
                    plates > 1 && !locked,
                ),
                ("sep", "", "", false),
                (
                    "plate-drop",
                    "Drop to bed",
                    "the plate",
                    has_objects && !locked,
                ),
                (
                    "plate-arrange",
                    "Arrange",
                    "no overlap",
                    has_objects && !locked,
                ),
                ("plate-add", "Add plate…", "same bed", true),
            ];
            rows
        }
        // The list is built from the document, not from these rows: it is one row per plate.
        SplitMenu::PlateList => Vec::new(),
        SplitMenu::Export => vec![
            (
                "export-file",
                "Export G-code…",
                "choose where to write it",
                can_save,
            ),
            (
                "export-send",
                "Send to printer…",
                "no printer host yet",
                // Nothing to connect to yet: the brief puts print-host work after the core
                // workflow (stage 7 item 7), and `docs/FEATURES.md` records it as excluded.
                false,
            ),
        ],
    }
}

pub struct Shell {
    document: Entity<Document>,
    viewport: Entity<ViewportView>,
    panel: Entity<TransformPanel>,
    slice: Entity<SlicePanel>,
    settings: Entity<SettingsPage>,
    /// Whether the right-hand column is the settings page rather than the slice panel. The
    /// Qt application offers both from the same workspace.
    /// Whether the left settings sidebar is showing. It is part of the workspace, as the Qt
    /// application's is; this exists so `preview` on the control channel can hide it for a
    /// full-width screenshot.
    settings_open: bool,
    /// Whether the `File` menu is open, and where the button that opens it sits.
    file_menu: bool,
    file_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// Qt's `textPrompt`, opened by `Rename plate…` and by nothing else yet.
    name_prompt: Entity<NamePrompt>,
    name_prompt_open: bool,
    /// Whether the prompt still needs the keyboard. `render` is the only place with a
    /// `Window`, so opening it anywhere else sets this and the next frame focuses it.
    name_prompt_needs_focus: bool,
    _name_prompt_events: Subscription,
    /// Which split button's menu is open, if any: the chevron beside `Slice plate` or
    /// `Export G-code`. Qt keeps the same two menus in the window overlay, because a menu at
    /// the top of the strip has to be drawn over everything rather than cropped by it.
    split_menu: Option<SplitMenu>,
    /// Where each chevron is, separately: one shared cell would anchor both menus to
    /// whichever chevron painted last, and the Slice menu would open under Export.
    slice_anchor_menu: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    export_anchor_menu: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    plate_anchor_menu: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// The armed tool. Only `move` exists so far, and it is what draws the axis handles and
    /// the numeric card: selecting an object is not a tool.
    tool_move: bool,
    preview: Entity<ToolpathState>,
    /// The last thing a dialog had to say: an open failure, or where a file came from.
    notice: Option<String>,
    /// `--save-gcode` / `--save-project`, applied on the first frame.
    pending_saves: (Option<PathBuf>, Option<PathBuf>),
    /// The panel asks to edit the settings behind a preset row; this keeps that alive.
    _panel_events: Subscription,
    /// The preset dialog: the gear beside a preset row opens that scope's settings in a window
    /// of their own, as the Qt application's `PresetEditorDialog` does. A second settings page,
    /// so the sidebar keeps its own scroll and focus while the dialog is open.
    preset_editor: Option<Entity<SettingsPage>>,
    /// The "save these settings as a preset" card, and whether it is showing.
    preset_card: Entity<PresetCard>,
    preset_card_open: bool,
    _preset_card_events: Subscription,
    /// Keeps the viewport's plate-badge presses subscribed.
    _viewport_events: Subscription,
    /// Whether the preview legend is folded away. Qt gives the legend a chevron because the
    /// card sits over the toolpath it describes (D75).
    legend_collapsed: bool,
    /// Where the layer slider's track is on screen, so a pointer position can become a layer.
    layer_track: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// Which handle a press on the track is dragging: the cut, or the bottom of the range.
    layer_drag: Option<SliderHandle>,
    /// The moves slider's track, for the same reason the layer track is measured (D77).
    moves_track: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    moves_drag: Option<SliderHandle>,
    /// Whether the preview's G-code window is folded away (D78).
    gcode_collapsed: bool,
    /// The text control channel, when one was asked for.
    control: Option<ControlServer>,
    /// Whether the polling loop for the control channel has been started.
    control_polling: bool,
    /// `--set name=value`, applied on the first frame: the settings page's changes,
    /// without a pointer.
    pending_overrides: Vec<(String, String)>,
    /// `--slice`, started on the first frame *after* the overrides above. Starting it in
    /// `new` meant `--set` arrived after the job did, and applying a change cancels the
    /// job in flight — so `--slice --set …` sliced nothing at all.
    pending_slice: bool,
}

impl Shell {
    pub fn new(cx: &mut Context<Self>, model: Option<PathBuf>, slice_on_start: bool) -> Self {
        Self::with_library(None, cx, model, slice_on_start)
    }

    /// Builds the window on an explicit preset library, which is what the tests use: the
    /// default reads whatever presets the machine running the gate has installed, and a test
    /// that asserts a profile name would then be a test of the machine.
    pub fn with_library(
        library: Option<PathBuf>,
        cx: &mut Context<Self>,
        model: Option<PathBuf>,
        slice_on_start: bool,
    ) -> Self {
        let document = cx.new(|_| Document::new());
        let preview = cx.new(|_| ToolpathState::new());
        let viewport = cx.new(|cx| ViewportView::new(cx, document.clone(), preview.clone()));

        let panel = cx.new(|cx| TransformPanel::new(cx, document.clone()));
        // A press on a plate's number badge asks for that plate; the window is what switches,
        // because the switch also moves the preview and the panel's result (D79, D80).
        let viewport_events = cx.subscribe(&viewport, |shell, _viewport, event, cx| match event {
            ViewportEvent::PlateSelected(id) => {
                shell.select_plate(*id, cx);
            }
            ViewportEvent::PlateAction(id, action) => {
                shell.plate_action(*id, *action, cx);
            }
        });
        let slice = cx.new(|cx| SlicePanel::open(library, cx, document.clone(), preview.clone()));
        let settings = cx.new(|cx| SettingsPage::new(cx, slice.clone()));
        // A gear on a preset row asks for that scope's settings; a panel cannot open a page,
        // so it says so and the window does it.
        let panel_events = cx.subscribe(&slice, |shell, _slice, event, cx| {
            let scope = match event {
                PanelEvent::EditScope(scope) => scope.clone(),
                PanelEvent::Sliced(message) => {
                    shell.notice = Some(message.clone());
                    cx.notify();
                    return;
                }
            };
            shell
                .settings
                .update(cx, |page, cx| page.show_location(&scope, cx));
            shell.settings_open = true;
            cx.notify();
        });
        // Saving a preset is a card over the viewport; the window is what knows where it goes
        // and what to say about the file.
        let name_prompt = cx.new(NamePrompt::new);
        let name_prompt_events = cx.subscribe(&name_prompt, |shell, _prompt, event, cx| {
            shell.name_prompt_open = false;
            match event {
                NamePromptEvent::Accepted { plate, name } => {
                    let renamed = shell.document.update(cx, |document, cx| {
                        let renamed = document.rename_plate(*plate, name);
                        if renamed {
                            cx.notify();
                        }
                        renamed
                    });
                    shell.notice = Some(if renamed {
                        format!("plate renamed to {name}")
                    } else {
                        "that plate is not there any more".to_string()
                    });
                }
                NamePromptEvent::Cancelled => {}
            }
            cx.notify();
        });
        let preset_card = cx.new(|cx| PresetCard::new(cx, slice.clone()));
        let preset_card_events =
            cx.subscribe(&preset_card, |shell, _card, event: &PresetCardEvent, cx| {
                match event {
                    PresetCardEvent::Saved(path) => {
                        shell.preset_card_open = false;
                        shell.notice = Some(format!("saved {}", path.display()));
                    }
                    PresetCardEvent::Closed => shell.preset_card_open = false,
                }
                cx.notify();
            });

        // The file is opened after the preset library has set the plate, so a model is
        // placed on the bed it will actually be printed on: a Voron 0.2 is 120 mm and the
        // default document plate is 220, so the other order put the model off the plate
        // before anyone had a chance to slice it.
        if let Some(path) = model {
            viewport.update(cx, |viewport, cx| {
                if let Err(message) = viewport.load_model(&path, cx) {
                    // The viewport keeps the message for the status bar; the terminal
                    // gets it too, because a launch argument that silently fails is
                    // the worst kind of quiet.
                    eprintln!("nextlayer: {message}");
                }
            });
        }

        Self {
            document,
            viewport,
            panel,
            slice,
            settings,
            preset_card,
            preset_card_open: false,
            preset_editor: None,
            _preset_card_events: preset_card_events,
            name_prompt,
            name_prompt_open: false,
            name_prompt_needs_focus: false,
            _name_prompt_events: name_prompt_events,
            _viewport_events: viewport_events,
            settings_open: true,
            file_menu: false,
            file_anchor: Default::default(),
            split_menu: None,
            slice_anchor_menu: Default::default(),
            export_anchor_menu: Default::default(),
            plate_anchor_menu: Default::default(),
            _panel_events: panel_events,
            legend_collapsed: false,
            layer_track: Default::default(),
            layer_drag: None,
            moves_track: Default::default(),
            moves_drag: None,
            gcode_collapsed: false,
            control: None,
            control_polling: false,
            tool_move: false,
            preview,
            notice: None,
            pending_saves: (None, None),
            pending_overrides: Vec::new(),
            pending_slice: slice_on_start,
        }
    }

    /// Kept for the command line's `--settings`: the sidebar is part of the workspace now, so
    /// there is nothing to open — the flag only has to not close it.
    pub fn with_settings_open(mut self, _open: bool) -> Self {
        self.settings_open = true;
        self
    }

    /// Records paths to write when the slice finishes, for the command line.
    pub fn with_auto_saves(mut self, gcode: Option<PathBuf>, project: Option<PathBuf>) -> Self {
        // The panel owns the save machinery, and `Shell::new` has no context to reach it
        // with, so the paths are stashed and handed over on the first frame.
        self.pending_saves = (gcode, project);
        self
    }

    /// Listens for text commands on the control channel this server holds.
    pub fn with_control(mut self, control: Option<ControlServer>) -> Self {
        self.control = control;
        self
    }

    /// Starts the control loop, once, on the first frame.
    ///
    /// The loop is an ordinary GPUI task: it polls the channel, does the work on this thread
    /// (it touches entities), and answers the client. Polling rather than blocking because a
    /// `recv()` would park the UI thread.
    fn start_control(&mut self, cx: &mut Context<Self>) {
        if self.control_polling || self.control.is_none() {
            return;
        }
        self.control_polling = true;
        let server = self.control.take().expect("checked above");
        let path = server.path().to_path_buf();
        let requests = server;
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(40))
                    .await;
                let Some(request) = requests.try_recv() else {
                    continue;
                };
                let command = request.command.clone();
                if let Command::Wait(seconds) = command {
                    // Hold this reply and answer when the job is done. A task, not a sleep:
                    // the window keeps rendering, which is how the slice panel finds out it
                    // has a result.
                    let deadline = std::time::Instant::now()
                        + std::time::Duration::from_secs_f64(seconds.max(0.0));
                    let shell_weak = shell.clone();
                    cx.spawn(async move |cx| {
                        loop {
                            let running = shell_weak
                                .update(cx, |shell, cx| shell.slice.read(cx).is_running())
                                .unwrap_or(false);
                            if !running || std::time::Instant::now() >= deadline {
                                break;
                            }
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(100))
                                .await;
                        }
                        let answer = shell_weak
                            .update(cx, |shell, cx| shell.slice.read(cx).status_text(cx))
                            .unwrap_or_else(|_| "error the window is gone".to_owned());
                        request.reply(answer);
                    })
                    .detach();
                    continue;
                }
                let quit = command == Command::Quit;
                let answer = shell
                    .update(cx, |shell, cx| shell.execute(command, cx))
                    .unwrap_or_else(|_| "error the window is gone".to_owned());
                request.reply(answer);
                if quit {
                    return;
                }
            }
        })
        .detach();
        eprintln!("nextlayer: control on {}", path.display());
    }

    /// Records settings changes to apply on the first frame, for `--set name=value`.
    ///
    /// The same path the page's editors take, so a scripted run and a typed run cannot
    /// set a setting differently.
    pub fn with_overrides(mut self, overrides: Vec<(String, String)>) -> Self {
        self.pending_overrides = overrides;
        self
    }

    /// Starts the job a `--slice` launch asked for, after `--set` has landed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn start_pending_slice(&mut self, cx: &mut Context<Self>) {
        self.pending_slice = true;
        self.apply_pending(cx);
    }

    /// Applies [`Self::with_auto_saves`] and [`Self::with_overrides`] once the shell has a
    /// context.
    fn apply_pending(&mut self, cx: &mut Context<Self>) {
        if !self.pending_overrides.is_empty() {
            for (name, value) in std::mem::take(&mut self.pending_overrides) {
                let result = self
                    .slice
                    .update(cx, |slice, cx| slice.set_override(&name, &value, cx));
                if let Err(reason) = result {
                    // A launch argument that silently does nothing is the worst kind of
                    // quiet: say it in the status line as well as the terminal.
                    eprintln!("nextlayer: --set {name}={value}: {reason}");
                    self.notice = Some(format!("--set {name}={value}: {reason}"));
                }
            }
        }
        if std::mem::take(&mut self.pending_slice) {
            self.slice.update(cx, |slice, cx| slice.start(cx));
        }
        if self.pending_saves == (None, None) {
            return;
        }
        let (gcode, project) = std::mem::take(&mut self.pending_saves);
        self.slice
            .update(cx, |slice, _| slice.save_after_slice(gcode, project));
    }

    /// Asks the desktop for a file and opens it.
    ///
    /// The dialog belongs to the portal: this application links no toolkit to get one.
    /// A cancelled dialog changes nothing, and a portal that is missing is reported in
    /// the status bar instead of failing silently.
    pub fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open a model (STL, 3MF, OBJ) or a saved project".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = receiver.await;
            this.update_in(cx, |shell, _window, cx| {
                match answer {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            // The notice already carries any failure; the dialog closes
                            // either way.
                            let _ = shell.open_path(path.clone(), cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        shell.notice = Some(format!("the file dialog is not available: {error}"));
                    }
                    Err(_) => {
                        shell.notice = Some("the file dialog closed unexpectedly".to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opens one path as a model or a project. Returns the engine's message on failure
    /// and keeps it for the status bar.
    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self
            .viewport
            .update(cx, |viewport, cx| viewport.load_model(&path, cx));
        match result {
            Ok(_) => {
                self.notice = Some(format!(
                    "opened {}",
                    path.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string())
                ));
                Ok(())
            }
            Err(message) => {
                self.notice = Some(message.clone());
                Err(message)
            }
        }
    }

    /// The docked settings sidebar: the three presets at the top, then HFW's settings surface.
    ///
    /// The Qt application never hides this. A slicer's numbers *are* the interface — the
    /// profile rows say what the plate will print with, and the rows under them are what a
    /// person changes all day — so it is a column, not a page behind a toggle.
    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        div()
            .flex()
            .flex_col()
            .h_full()
            .w(px(Metrics::SETTINGS_WIDTH))
            .min_w(px(Metrics::SETTINGS_WIDTH))
            .bg(rgb(palette.surface_low))
            .border_r_1()
            .border_color(rgb(palette.edge))
            .when(!self.settings_open, |column| column.hidden())
            .child(self.preset_block(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.settings.clone()),
            )
    }

    /// The three preset rows, with the gear that opens the settings behind each one.
    ///
    /// Drawn by the window rather than by a panel because the sidebar is the window's: the
    /// list that opens under a row is a popup, and popups belong to the window (D48).
    fn preset_block(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let slice = self.slice.read(cx);
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(Metrics::PANEL_PADDING))
            .pt(px(Metrics::PANEL_PADDING))
            .pb(px(Metrics::SPACING));
        for kind in [
            PresetKind::Machine,
            PresetKind::Process,
            PresetKind::Filament,
        ] {
            let name = slice.preset_name(kind).to_owned();
            let available = slice.preset_names_for(kind).contains(&name);
            let anchor = slice.row_anchor(kind);
            let report = anchor.clone();
            let open = slice.open_menu().is_some_and(|menu| menu.kind == kind);
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .w(px(70.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(kind.label()),
                    )
                    .child(
                        div()
                            .id(("sidebar-preset", kind as usize))
                            .relative()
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
                            .border_color(rgb(if open { palette.primary } else { palette.edge }))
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
                                    .child(name),
                            )
                            .child(icons::icon("arrow_drop_down", 20.0, palette.text_muted))
                            .child(
                                gpui::canvas(
                                    move |bounds, _window, _cx| report.set(Some(bounds)),
                                    |_bounds, _prepared, _window, _cx| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let anchor = anchor.clone();
                                this.slice
                                    .update(cx, |slice, cx| slice.open_menu_for(kind, anchor, cx));
                            })),
                    )
                    .child(
                        // The gear beside a row opens the settings *behind that preset*: the
                        // Qt application's behaviour, and the reason a location is showing at
                        // all.
                        div()
                            .id(("sidebar-gear", kind as usize))
                            .w(px(Metrics::CONTROL_HEIGHT))
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.surface_container)))
                            .child(icons::icon("settings", 18.0, palette.text_dim))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.open_preset_editor(kind, cx);
                            })),
                    ),
            );
        }
        block.child(
            div()
                .pt(px(2.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(slice.profile_label()),
        )
    }

    /// The object card in the viewport's bottom-left corner: what is on the plate, how big it
    /// is, and where it sits. The Qt application has the same card.
    fn object_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let objects: Vec<(ObjectId, String, bool)> = {
            let document = self.document.read(cx);
            let selection = document.selection();
            document
                .objects()
                .iter()
                .map(|object| {
                    let size =
                        glam::Vec3::from(object.mesh.max_mm) - glam::Vec3::from(object.mesh.min_mm);
                    (
                        object.id,
                        format!(
                            "{}  ·  {:.0} × {:.0} × {:.0} mm",
                            object.name, size.x, size.y, size.z
                        ),
                        Some(object.id) == selection,
                    )
                })
                .collect()
        };
        let placement = self
            .document
            .read(cx)
            .selected()
            .map(|object| object.placement.translation_mm);

        let mut card = div()
            .absolute()
            .left(px(12.0))
            .bottom(px(12.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            // The corner buttons live on the same edge; on a narrow window a fixed 340 px card
            // grew into them, which the screenshot showed. A relative cap keeps them apart.
            .w(relative(0.42))
            .min_w(px(220.0))
            .max_w(px(340.0))
            .px(px(Metrics::PANEL_PADDING))
            .py(px(Metrics::SPACING))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_low))
            .border_1()
            .border_color(rgb(palette.edge));
        if objects.is_empty() {
            return card.child(
                div()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child("No objects on the plate"),
            );
        }
        for (id, label, selected) in objects {
            card = card.child(
                div()
                    .id(("object-card", id.get() as usize))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .cursor_pointer()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if selected {
                        palette.primary
                    } else {
                        palette.text_dim
                    }))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.document.update(cx, |document, cx| {
                            document.select(Some(id));
                            cx.notify();
                        });
                        cx.notify();
                    })),
            );
        }
        if let Some(at) = placement {
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(format!("X {:.1}", at.x))
                    .child(format!("Y {:.1}", at.y))
                    .child(format!("Z {:.1}", at.z)),
            );
        }
        card
    }

    /// The view buttons in the bottom-right corner, where the Qt application keeps its cube.
    ///
    /// Text labels rather than glyphs: the Qt cluster is a view cube (top, front, iso, a grid)
    /// and this application has no cube to draw yet, so naming the view is the honest version
    /// of the same control.
    /// Width of the legend's usage column: `874mm 121.10g` has to fit on one line, or the
    /// row wraps and the table stops lining up.
    const USAGE_WIDTH: f32 = 124.0;

    /// A duration as a legend prints it: `3h25m`, `44m12s`, `7s` — no spaces, because the
    /// time column is narrow (`PreviewLegend.qml`'s own `clock`).
    fn clock(seconds: f64) -> String {
        let total = seconds.max(0.0).round() as u64;
        let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
        if hours > 0 {
            format!("{hours}h{minutes}m")
        } else if minutes > 0 {
            format!("{minutes}m{secs}s")
        } else {
            format!("{secs}s")
        }
    }

    /// A length as a legend prints it: `273mm` under a metre, `1.24m` over it.
    fn legend_length(mm: f64) -> String {
        if mm < 1000.0 {
            format!("{mm:.0}mm")
        } else {
            format!("{:.2}m", mm / 1000.0)
        }
    }

    /// Width of the layer slider, and of its knob: Qt's `gaugeTrack` 5 and `gaugeKnob` 19 in a
    /// 132 px column, with 16 px of padding at each end of the travel.
    const SLIDER_WIDTH: f32 = 132.0;
    const SLIDER_TRACK: f32 = 5.0;
    const SLIDER_KNOB: f32 = 19.0;
    const SLIDER_PAD: f32 = 16.0;

    /// Where a handle sits in a track of `height` pixels, measured from the track's top.
    ///
    /// `progress` is 0 at the bed and 1 at the top layer, as Qt's `positionOf` has it. The
    /// travel stops half a knob short at each end so a handle never hangs out of the track.
    fn handle_top(height: f32, progress: f32) -> f32 {
        let travel = (height - Self::SLIDER_KNOB - 2.0 * Self::SLIDER_PAD).max(1.0);
        let progress = progress.clamp(0.0, 1.0);
        Self::SLIDER_PAD + Self::SLIDER_KNOB / 2.0 + travel * (1.0 - progress)
            - Self::SLIDER_KNOB / 2.0
    }

    /// The two handles as fractions of the track, 0 at the bed and 1 at the top layer.
    ///
    /// One layer (`top == 0`) puts both handles at the bottom rather than dividing by zero.
    fn progress_pair(first: usize, last: usize, top: usize) -> (f32, f32) {
        if top == 0 {
            return (0.0, 0.0);
        }
        (last as f32 / top as f32, first as f32 / top as f32)
    }

    /// Where a moves-slider handle sits across a track of `width` pixels: Qt's
    /// `MovesSlider.positionOf`, which stops half a knob short at each end.
    fn moves_x(width: f32, progress: f32) -> f32 {
        let usable = (width - Self::SLIDER_KNOB).max(1.0);
        Self::SLIDER_KNOB / 2.0 + usable * progress.clamp(0.0, 1.0)
    }

    /// The move a pointer at `x` is over, in the range `0..=top`.
    fn move_at(x: f32, width: f32, top: usize) -> usize {
        let usable = (width - Self::SLIDER_KNOB).max(1.0);
        let offset = (x - Self::SLIDER_KNOB / 2.0).clamp(0.0, usable);
        (offset / usable * top as f32)
            .round()
            .clamp(0.0, top as f32) as usize
    }

    /// Which moves-slider handle a press at `x` should move: the nearer one.
    fn moves_handle_at(x: f32, width: f32, first: usize, last: usize) -> SliderHandle {
        let top = last.max(first);
        let progress = |value: usize| {
            if top == 0 {
                0.0
            } else {
                value as f32 / top as f32
            }
        };
        let first_x = Self::moves_x(width, progress(first));
        let last_x = Self::moves_x(width, progress(last));
        if (x - last_x).abs() <= (x - first_x).abs() {
            SliderHandle::Upper
        } else {
            SliderHandle::Lower
        }
    }

    /// The layer a pointer at `y` (from the track's top) is over, in the range `0..=top`.
    fn layer_at(y: f32, height: f32, top: usize) -> usize {
        let travel = (height - Self::SLIDER_KNOB - 2.0 * Self::SLIDER_PAD).max(1.0);
        let offset = (y - Self::SLIDER_PAD).clamp(0.0, travel);
        let progress = 1.0 - offset / travel;
        (progress * top as f32).round().clamp(0.0, top as f32) as usize
    }

    /// Which handle a press at `y` should move: the nearer of the two.
    fn handle_at(y: f32, height: f32, first: usize, last: usize) -> SliderHandle {
        let total = last.max(first);
        let first_y = Self::handle_top(
            height,
            if total == 0 {
                0.0
            } else {
                first as f32 / total as f32
            },
        );
        let last_y = Self::handle_top(
            height,
            if total == 0 {
                0.0
            } else {
                last as f32 / total as f32
            },
        );
        if (y - last_y).abs() <= (y - first_y).abs() {
            SliderHandle::Upper
        } else {
            SliderHandle::Lower
        }
    }

    /// A mass as the legend's usage column prints it: `818mg` under a gram, `1.24g` over.
    fn legend_mass(grams: f64) -> String {
        if grams < 1.0 {
            format!("{:.0}mg", grams * 1000.0)
        } else {
            format!("{grams:.2}g")
        }
    }

    /// The preview legend: Qt's right-hand column card over the toolpath (D75).
    ///
    /// Rows are the line types this slice actually printed, with what each one contributes;
    /// a press hides that role and the viewport rebuilds its beads without it. The totals
    /// are the same numbers the footer's cost line is made from, so the card and the footer
    /// cannot disagree.
    fn preview_legend(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let preview = self.preview.read(cx);
        let slice = self.slice.read(cx);
        let collapsed = self.legend_collapsed;
        let stats = preview.role_stats();
        let density = slice.filament_density();
        // The share is of the filament each line type lays down: the legend's own volumes,
        // which are what is on screen, rather than the G-code's estimate of the same thing.
        let total_mass: f64 = stats
            .iter()
            .map(|entry| entry.volume_mm3 / 1000.0 * density.unwrap_or(0.0))
            .sum();
        let total_length: f64 = stats.iter().map(|entry| entry.length_mm).sum();
        // The same arithmetic the footer's cost line uses, from the same result: one number,
        // one place it is computed.
        let total_grams = slice
            .result()
            .and_then(|result| slice.filament_grams(result));
        let (filament_mm, seconds, elapsed_ms) = slice
            .result()
            .map(|result| (result.filament_mm, result.est_seconds, result.elapsed_ms))
            .unwrap_or((0.0, 0.0, 0.0));

        let caption = |text: String, colour: u32, bold: bool| {
            let cell = div()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(colour))
                .child(text);
            if bold {
                cell.font_weight(gpui::FontWeight::BOLD)
            } else {
                cell
            }
        };

        let mut card = div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .text_size(px(TypeScale::CAPTION));

        // Header: `</>`, the view type, and the chevron that folds the card away. The combo
        // has one entry — the toolpath has no speed/flow bands yet — so it is a label, not a
        // control that opens a list of one (D75).
        card = card.child(
            div()
                .id("legend-header")
                .h(px(Metrics::ROW_HEIGHT))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.legend_collapsed = !this.legend_collapsed;
                    cx.notify();
                }))
                .child(caption("</>".to_string(), palette.text_muted, false))
                .child(div().flex_1().child(caption(
                    "Feature type".to_string(),
                    palette.text,
                    false,
                )))
                .child(caption(
                    if collapsed {
                        "▸".to_string()
                    } else {
                        "▾".to_string()
                    },
                    palette.text_dim,
                    false,
                )),
        );

        if !collapsed {
            // Column headings, as Qt prints them: line type, share, usage.
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .pb(px(2.0))
                    .border_b_1()
                    .border_color(rgb(palette.edge))
                    .child(div().flex_1().child(caption(
                        "Line type".to_string(),
                        palette.text_muted,
                        true,
                    )))
                    .child(
                        div()
                            .w(px(44.0))
                            .text_align(gpui::TextAlign::Right)
                            .child(caption("%".to_string(), palette.text_muted, true)),
                    )
                    .child(
                        div()
                            .w(px(Self::USAGE_WIDTH))
                            .whitespace_nowrap()
                            .text_align(gpui::TextAlign::Right)
                            .child(caption("Usage".to_string(), palette.text_muted, true)),
                    ),
            );

            for entry in &stats {
                let colour = nextlayer_render::scene::role_color(entry.role);
                let rgb_colour = ((colour[0] * 255.0) as u32) << 16
                    | ((colour[1] * 255.0) as u32) << 8
                    | ((colour[2] * 255.0) as u32);
                let grams = entry.volume_mm3 / 1000.0 * density.unwrap_or(0.0);
                let share = if total_mass > 0.0 {
                    grams / total_mass * 100.0
                } else if total_length > 0.0 {
                    entry.length_mm / total_length * 100.0
                } else {
                    0.0
                };
                let usage = if density.is_some() {
                    format!(
                        "{} {}",
                        Self::legend_length(entry.length_mm),
                        Self::legend_mass(grams)
                    )
                } else {
                    Self::legend_length(entry.length_mm)
                };
                let role = entry.role;
                let label = role.label();
                card =
                    card.child(
                        div()
                            .id(format!("legend-role-{}", role.index()))
                            .h(px(Metrics::ROW_HEIGHT))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .opacity(if entry.visible { 1.0 } else { 0.42 })
                            .hover(|style| style.bg(rgb(palette.surface_high)))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let hidden = !this.preview.read(cx).role_visible(role);
                                this.preview.update(cx, |preview, cx| {
                                    preview.set_role_visible(role, hidden);
                                    cx.notify();
                                });
                                cx.notify();
                            }))
                            .child(div().flex_none().w(px(8.0)).h(px(8.0)).rounded(px(2.0)).bg(
                                rgb(if entry.visible {
                                    rgb_colour
                                } else {
                                    palette.text_muted
                                }),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(if entry.visible {
                                        palette.text
                                    } else {
                                        palette.text_muted
                                    }))
                                    .child(label),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(44.0))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_muted))
                                    .child(format!("{share:.1}%")),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(Self::USAGE_WIDTH))
                                    .whitespace_nowrap()
                                    .text_align(gpui::TextAlign::Right)
                                    .text_color(rgb(palette.text_muted))
                                    .child(usage),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(TypeScale::CAPTION))
                                    .text_align(gpui::TextAlign::Center)
                                    .text_color(rgb(if entry.visible {
                                        palette.primary
                                    } else {
                                        palette.text_muted
                                    }))
                                    .child(if entry.visible { "◉" } else { "○" }),
                            ),
                    );
            }

            // The totals, in Qt's rows. Cost is a dash because this application has no price
            // for a material; prepare time is the slice's own elapsed time, not a constant.
            card = card.child(
                div()
                    .pt(px(4.0))
                    .border_t_1()
                    .border_color(rgb(palette.edge))
                    .child(caption(
                        "Total estimation".to_string(),
                        palette.text_dim,
                        true,
                    )),
            );
            let rows = [
                (
                    "Total filament",
                    match total_grams {
                        Some(grams) => format!("{:.2} m   {grams:.2} g", filament_mm / 1000.0),
                        None => format!("{:.2} m", filament_mm / 1000.0),
                    },
                ),
                ("Cost", "—".to_string()),
                ("Prepare time", format!("{elapsed_ms:.0} ms")),
                ("Model printing time", Self::clock(seconds)),
                ("Total time", Self::clock(seconds + elapsed_ms / 1000.0)),
            ];
            for (label, value) in rows {
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().flex_1().child(caption(
                            label.to_string(),
                            palette.text_dim,
                            false,
                        )))
                        .child(caption(value, palette.text, true)),
                );
            }
        }

        card
    }

    /// The preview's layer slider: Qt's vertical track down the right edge of the viewport (D76).
    ///
    /// Two handles, the mode chip above them, and each handle carrying its layer number — the
    /// upper one with the height the model is cut at. A press on the track moves the nearer
    /// handle and a drag keeps moving it; the G-code marker ticks Qt draws are absent because
    /// this project has no layer-marker model yet.
    fn preview_layer_slider(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let preview = self.preview.read(cx);
        let total = preview
            .toolpath()
            .map(|toolpath| toolpath.layer_count())
            .unwrap_or(0);
        let first = preview.first_layer();
        let last = preview.last_layer();
        let mode = preview.layer_mode();
        let z = preview.top_layer_z().unwrap_or(0.0);
        let top = total.saturating_sub(1);

        let chip = div()
            .id("layer-mode")
            .w(px(74.0))
            .h(px(24.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(if mode == LayerMode::Range {
                palette.edge
            } else {
                palette.primary
            }))
            .text_size(px(TypeScale::CAPTION))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(rgb(if mode == LayerMode::Range {
                palette.text_dim
            } else {
                palette.primary
            }))
            .cursor_pointer()
            .child(mode.label())
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.preview.update(cx, |preview, cx| {
                    preview.cycle_layer_mode();
                    cx.notify();
                });
                cx.notify();
            }));

        // The track reports its own bounds: a pointer position arrives in window coordinates,
        // and a layer is a fraction of this box, so the box is measured rather than guessed.
        let bounds = self.layer_track.clone();
        let total_for_press = total;
        let mut track = div()
            .id("layer-track")
            .relative()
            .flex_1()
            .min_h(px(120.0))
            .w_full()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    let Some(bounds) = this.layer_track.get() else {
                        return;
                    };
                    let height = f32::from(bounds.size.height);
                    let y = f32::from(event.position.y - bounds.top());
                    let (first, last) = {
                        let preview = this.preview.read(cx);
                        (preview.first_layer(), preview.last_layer())
                    };
                    let handle = Self::handle_at(y, height, first, last);
                    this.layer_drag = Some(handle);
                    let layer = Self::layer_at(y, height, total_for_press.saturating_sub(1));
                    this.preview.update(cx, |preview, cx| {
                        match handle {
                            SliderHandle::Upper => preview.set_last_layer(layer),
                            SliderHandle::Lower => preview.set_first_layer(layer),
                        }
                        cx.notify();
                    });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let Some(handle) = this.layer_drag else {
                    return;
                };
                let Some(bounds) = this.layer_track.get() else {
                    return;
                };
                let height = f32::from(bounds.size.height);
                let y = f32::from(event.position.y - bounds.top());
                let top = this
                    .preview
                    .read(cx)
                    .toolpath()
                    .map(|toolpath| toolpath.layer_count().saturating_sub(1))
                    .unwrap_or(0);
                let layer = Self::layer_at(y, height, top);
                this.preview.update(cx, |preview, cx| {
                    match handle {
                        SliderHandle::Upper => preview.set_last_layer(layer),
                        SliderHandle::Lower => preview.set_first_layer(layer),
                    }
                    cx.notify();
                });
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    this.layer_drag = None;
                    cx.notify();
                }),
            )
            .child(
                gpui::canvas(
                    move |box_, _window, _cx| bounds.set(Some(box_)),
                    |_bounds, _prepared, _window, _cx| {},
                )
                .absolute()
                .size_full(),
            );
        track = track
            .child({
                let height = self
                    .layer_track
                    .get()
                    .map(|box_| f32::from(box_.size.height));
                let (upper_top, lower_top, range_height) = match height {
                    Some(height) => {
                        let (upper, lower) = Self::progress_pair(first, last, top);
                        let upper_top = Self::handle_top(height, upper);
                        let lower_top = Self::handle_top(height, lower);
                        (upper_top, lower_top, (lower_top - upper_top).max(0.0))
                    }
                    None => (Self::SLIDER_PAD, Self::SLIDER_PAD, 0.0),
                };
                let _ = lower_top;
                div()
                    .absolute()
                    .top(px(Self::SLIDER_PAD))
                    .right(px(6.0))
                    .w(px(Self::SLIDER_TRACK))
                    .h(px(match height {
                        Some(height) => (height - 2.0 * Self::SLIDER_PAD).max(1.0),
                        None => 200.0,
                    }))
                    .rounded(px(Self::SLIDER_TRACK / 2.0))
                    .bg(rgb(palette.surface_high))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.0))
                            .top(px((upper_top - Self::SLIDER_PAD).max(0.0)))
                            .w(px(Self::SLIDER_TRACK))
                            .h(px(range_height))
                            .rounded(px(Self::SLIDER_TRACK / 2.0))
                            .bg(rgb(palette.primary)),
                    )
            })
            .child({
                let height = self
                    .layer_track
                    .get()
                    .map(|box_| f32::from(box_.size.height));
                let (upper_progress, lower_progress) = Self::progress_pair(first, last, top);
                let (upper_top, lower_top) = match height {
                    Some(height) => (
                        Self::handle_top(height, upper_progress),
                        Self::handle_top(height, lower_progress),
                    ),
                    None => (Self::SLIDER_PAD, Self::SLIDER_PAD),
                };
                let knob = |id: &'static str, top: f32, filled: bool| {
                    div()
                        .id(id)
                        .absolute()
                        .top(px(top))
                        .right(px(0.0))
                        .w(px(Self::SLIDER_KNOB))
                        .h(px(Self::SLIDER_KNOB))
                        .rounded_full()
                        .bg(rgb(if filled {
                            palette.primary
                        } else {
                            palette.surface_high
                        }))
                        .border_2()
                        .border_color(rgb(palette.edge_strong))
                };
                div()
                    .absolute()
                    .size_full()
                    .child(knob("layer-knob-upper", upper_top, true))
                    .child(knob("layer-knob-lower", lower_top, false))
                    // Each handle carries its layer, the upper one with the cut height, so the
                    // control says where you are without looking at the footer.
                    // Both labels get a height: a text-only box inside an absolute parent
                    // measured to nothing, and the two lines drew on top of each other (caught
                    // in a capture).
                    .child(
                        div()
                            .absolute()
                            .top(px((upper_top - 14.0).max(0.0)))
                            .right(px(Self::SLIDER_KNOB + 6.0))
                            .w(px(92.0))
                            .h(px(40.0))
                            .flex()
                            .flex_col()
                            .items_end()
                            .child(
                                div()
                                    .flex_none()
                                    .h(px(17.0))
                                    .text_size(px(TypeScale::CAPTION))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(palette.text))
                                    .child(format!("Layer {}", last + 1)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .h(px(18.0))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text_dim))
                                    .child(format!("{z:.2} mm")),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px((lower_top - 8.0).max(0.0)))
                            .right(px(Self::SLIDER_KNOB + 6.0))
                            .w(px(92.0))
                            .h(px(17.0))
                            .flex()
                            .justify_end()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(format!("Layer {}", first + 1)),
                    )
            });

        div()
            .absolute()
            .right(px(4.0))
            .top(relative(0.10))
            .h(relative(0.80))
            .max_h(px(560.0))
            .w(px(Self::SLIDER_WIDTH))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(chip)
            .child(track)
    }

    /// The preview's moves slider: Qt's horizontal track along the bottom, scrubbing the moves
    /// of the cut layer (D77).
    ///
    /// The label above its right end reads `Move 40-120 / 555`; the track carries one tick per
    /// move while a layer has few enough to draw them, and the two handles bound what is drawn.
    fn preview_moves_slider(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let preview = self.preview.read(cx);
        let count = preview.cut_layer_moves();
        let (first, last) = preview.move_range();
        let top = count.saturating_sub(1);
        let bounds = self.moves_track.clone();
        let count_for_press = count;

        let mut track = div()
            .id("moves-track")
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .h(px(Self::SLIDER_KNOB))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    let Some(bounds) = this.moves_track.get() else {
                        return;
                    };
                    let width = f32::from(bounds.size.width);
                    let x = f32::from(event.position.x - bounds.left());
                    let (first, last) = this.preview.read(cx).move_range();
                    let handle = Self::moves_handle_at(x, width, first, last);
                    this.moves_drag = Some(handle);
                    let index = Self::move_at(x, width, count_for_press.saturating_sub(1));
                    this.preview.update(cx, |preview, cx| {
                        match handle {
                            SliderHandle::Upper => preview.set_last_move(index),
                            SliderHandle::Lower => preview.set_first_move(index),
                        }
                        cx.notify();
                    });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let Some(handle) = this.moves_drag else {
                    return;
                };
                let Some(bounds) = this.moves_track.get() else {
                    return;
                };
                let width = f32::from(bounds.size.width);
                let x = f32::from(event.position.x - bounds.left());
                let top = this.preview.read(cx).cut_layer_moves().saturating_sub(1);
                let index = Self::move_at(x, width, top);
                this.preview.update(cx, |preview, cx| {
                    match handle {
                        SliderHandle::Upper => preview.set_last_move(index),
                        SliderHandle::Lower => preview.set_first_move(index),
                    }
                    cx.notify();
                });
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    this.moves_drag = None;
                    cx.notify();
                }),
            )
            .child(
                gpui::canvas(
                    move |box_, _window, _cx| bounds.set(Some(box_)),
                    |_bounds, _prepared, _window, _cx| {},
                )
                .absolute()
                .size_full(),
            );

        // The track, measured so the handles can be placed; one frame of lag, as on the layer
        // slider.
        let width = self
            .moves_track
            .get()
            .map(|box_| f32::from(box_.size.width));
        let (first_progress, last_progress) = match top {
            0 => (0.0, 0.0),
            _ => (first as f32 / top as f32, last as f32 / top as f32),
        };
        let (first_x, last_x) = match width {
            Some(width) => (
                Self::moves_x(width, first_progress),
                Self::moves_x(width, last_progress),
            ),
            None => (Self::SLIDER_KNOB / 2.0, Self::SLIDER_KNOB / 2.0),
        };
        track = track
            .child(
                div()
                    .absolute()
                    .left(px(Self::SLIDER_KNOB / 2.0))
                    .right(px(Self::SLIDER_KNOB / 2.0))
                    .top(px((Self::SLIDER_KNOB - Self::SLIDER_TRACK) / 2.0))
                    .h(px(Self::SLIDER_TRACK))
                    .rounded(px(Self::SLIDER_TRACK / 2.0))
                    .bg(rgb(palette.surface_high))
                    .child(
                        div()
                            .absolute()
                            .left(px((first_x - Self::SLIDER_KNOB / 2.0).max(0.0)))
                            .top(px(0.0))
                            .w(px((last_x - first_x).max(0.0)))
                            .h(px(Self::SLIDER_TRACK))
                            .rounded(px(Self::SLIDER_TRACK / 2.0))
                            .bg(rgb(palette.primary)),
                    ),
            )
            .child({
                let knob = |id: &'static str, left: f32, filled: bool| {
                    div()
                        .id(id)
                        .absolute()
                        .left(px((left - (Self::SLIDER_KNOB - 4.0) / 2.0).max(0.0)))
                        .top(px(2.0))
                        .w(px(Self::SLIDER_KNOB - 4.0))
                        .h(px(Self::SLIDER_KNOB - 4.0))
                        .rounded_full()
                        .bg(rgb(if filled {
                            palette.primary
                        } else {
                            palette.surface_high
                        }))
                        .border_2()
                        .border_color(rgb(palette.edge_strong))
                };
                div()
                    .absolute()
                    .size_full()
                    .child(knob("moves-knob-lower", first_x, false))
                    .child(knob("moves-knob-upper", last_x, true))
            });

        let label = format!("Move {}-{} / {count}", first + 1, last + 1);
        div()
            .absolute()
            .left(px(Metrics::SPACING))
            .right(px(Self::SLIDER_WIDTH + Metrics::SPACING + 8.0))
            .bottom(px(Metrics::SPACING))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .child(label),
            )
            .child(track)
    }

    /// The preview's G-code window: Qt's 330 px card with numbered monospace lines and the
    /// line that starts the layer the model is cut at, boxed (D78).
    ///
    /// The text is the file the verifier accepted — the same bytes a save writes — and the
    /// box marks the `;LAYER_CHANGE` that begins the cut layer. HFW's result carries no
    /// move→line table, so "the line for this move" is not available; the layer's own marker
    /// is, and pretending otherwise would be a highlight with no source.
    fn preview_gcode_window(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let slice = self.slice.read(cx);
        let layer = self.preview.read(cx).last_layer();
        let marker = slice.layer_line(layer);
        let collapsed = self.gcode_collapsed;
        // Six lines: the marker and what follows it. A taller window pushed the card into the
        // camera cluster below, which a capture showed clipping it.
        let lines = 6;
        let from = marker.map(|line| line.saturating_sub(1)).unwrap_or(0);
        let numbered = slice.gcode_lines(from, lines);
        let total = slice.gcode_line_count();
        let mut card = div()
            .id("gcode-window")
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(8.0));
        card = card.child(
            div()
                .id("gcode-header")
                .h(px(28.0))
                .px(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.gcode_collapsed = !this.gcode_collapsed;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child("</>"),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(TypeScale::CAPTION))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(palette.text))
                        .child("G-code"),
                )
                .child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_dim))
                        .child(if collapsed { "▸" } else { "▾" }),
                ),
        );
        if !collapsed {
            card = card.child(div().px(px(12.0)).pt(px(4.0)).flex().flex_col().children(
                numbered.into_iter().map(|(number, line)| {
                    let is_marker = marker == Some(number - 1);
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .when(is_marker, |row| {
                            row.px(px(4.0))
                                .rounded(px(2.0))
                                .border_1()
                                .border_color(rgb(palette.edge_strong))
                        })
                        .child(
                            div()
                                .w(px(52.0))
                                .text_align(gpui::TextAlign::Right)
                                .text_size(px(TypeScale::CAPTION - 2.0))
                                .text_color(rgb(palette.text_muted))
                                .child(format!("{number}")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(TypeScale::CAPTION - 2.0))
                                .text_color(rgb(if is_marker {
                                    palette.primary
                                } else {
                                    palette.text_dim
                                }))
                                .child(line.to_owned()),
                        )
                }),
            ));
            card = card.child(
                div()
                    .px(px(12.0))
                    .pt(px(4.0))
                    .text_size(px(TypeScale::CAPTION - 3.0))
                    .text_color(rgb(palette.text_muted))
                    .child(match marker {
                        Some(line) => format!("layer {} · line {} of {total}", layer + 1, line + 1),
                        None => "no layer marker".to_string(),
                    }),
            );
        }
        card
    }

    /// Qt's `rightStack`: the legend and the G-code window stacked in one column at the
    /// viewport's right edge, clear of the layer slider and of the camera cluster (D75–D78).
    ///
    /// One column rather than two absolutes: the second card used to be placed against the
    /// window's bottom and disappeared behind the first, which is what a capture showed.
    fn preview_right_column(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .right(px(Self::SLIDER_WIDTH + 12.0))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            // Clear of the camera cluster at the bottom-right, which owns that corner.
            .bottom(px(130.0))
            .w(relative(0.46))
            .max_w(px(430.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.preview_legend(cx))
            .child(self.preview_gcode_window(cx))
    }

    fn view_buttons(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let viewport = self.viewport.read(cx);
        let current = viewport.preset();
        let orthographic = viewport.projection_mode() == Projection::Orthographic;
        let mut cluster = div()
            .absolute()
            .right(px(12.0))
            .bottom(px(12.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.0));

        let mut row: Vec<gpui::AnyElement> = Vec::new();
        for preset in ViewPreset::ALL {
            let active = current == Some(preset);
            row.push(
                div()
                    .id(format!("view-{}", preset.label()))
                    .flex_none()
                    .w(px(58.0))
                    .h(px(34.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(if active {
                        palette.primary
                    } else {
                        palette.surface_high
                    }))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if active {
                        palette.on_primary
                    } else {
                        palette.text_dim
                    }))
                    .cursor_pointer()
                    .child(preset.label())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.viewport
                            .update(cx, |viewport, cx| viewport.use_preset(preset, cx));
                    }))
                    .into_any_element(),
            );
            if row.len() == 4 {
                cluster = cluster.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .children(std::mem::take(&mut row)),
                );
            }
        }
        if !row.is_empty() {
            cluster = cluster.child(div().flex().flex_row().gap(px(6.0)).children(row));
        }

        cluster.child(
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .child(
                    div()
                        .id("view-projection")
                        .flex_none()
                        .h(px(32.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(rgb(palette.surface_high))
                        .border_1()
                        .border_color(rgb(palette.edge))
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_dim))
                        .cursor_pointer()
                        .child(if orthographic { "Ortho" } else { "Persp" })
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.flip_projection(cx));
                        })),
                )
                .child(
                    div()
                        .id("view-fit")
                        .flex_none()
                        .h(px(32.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(rgb(palette.surface_high))
                        .border_1()
                        .border_color(rgb(palette.edge))
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_dim))
                        .cursor_pointer()
                        .child("Fit")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.frame_all(cx));
                        })),
                ),
        )
    }

    /// The `File` menu: the actions that act on the document rather than on the plate.
    fn file_popup(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let mut popup = div();
        if !self.file_menu {
            return popup;
        }
        let Some(anchor) = self.file_anchor.get() else {
            return popup;
        };
        let theme_label = format!("Theme: {}", Theme::current(cx).scheme.label());
        let items: Vec<(&'static str, String)> = vec![
            ("file-open", "Open…".to_owned()),
            ("file-save-project", "Save project…".to_owned()),
            ("file-save-gcode", "Save G-code…".to_owned()),
            ("file-theme", theme_label),
            ("file-quit", "Quit".to_owned()),
        ];
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(240.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        for (id, label) in items {
            list = list.child(
                div()
                    .id(id)
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .flex()
                    .items_center()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text))
                    .hover(|style| style.bg(rgb(palette.surface_container)))
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.file_menu = false;
                        match id {
                            "file-open" => this.open_file_dialog(window, cx),
                            "file-save-project" => {
                                this.slice.update(cx, |slice, cx| {
                                    slice.save_project_dialog(window, cx);
                                });
                            }
                            "file-save-gcode" => {
                                this.slice.update(cx, |slice, cx| {
                                    slice.save_gcode_dialog(window, cx);
                                });
                            }
                            "file-theme" => this.cycle_theme(cx),
                            "file-quit" => cx.quit(),
                            _ => {}
                        }
                        cx.notify();
                    })),
            );
        }
        popup = popup.child(gpui::deferred(
            gpui::anchored()
                .position(gpui::point(anchor.left(), anchor.bottom() + px(4.0)))
                .snap_to_window()
                .child(list),
        ));
        popup
    }

    /// The cell a menu's chevron reports its bounds into.
    fn menu_anchor(
        &self,
        menu: SplitMenu,
    ) -> std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>> {
        match menu {
            SplitMenu::Slice => self.slice_anchor_menu.clone(),
            SplitMenu::Export => self.export_anchor_menu.clone(),
            // The list and the options menu both open under the selector: Qt anchors the
            // options menu at the point the list was opened from, for the same reason.
            SplitMenu::PlateList | SplitMenu::Plate => self.plate_anchor_menu.clone(),
        }
    }

    /// Runs one of the buttons lying on a plate (D83).
    ///
    /// Qt's own actions are scoped to the plate they are drawn on; this switches to that plate
    /// first, because everything a plate action means in this application — what the transform
    /// panel edits, what the preview shows, what the selector reads — is about the active
    /// plate. The switch is visible, which is the point: the person sees which plate answered.
    pub fn plate_action(&mut self, plate: PlateId, action: PlateAction, cx: &mut Context<Self>) {
        use crate::viewport_view::PlateAction;
        let known = self.document.read(cx).plate(plate).is_some();
        if !known {
            return;
        }
        if !matches!(
            action,
            PlateAction::Lock | PlateAction::Delete | PlateAction::Add | PlateAction::Menu
        ) {
            self.select_plate(plate, cx);
        }
        match action {
            PlateAction::Delete => {
                let removed = self.document.update(cx, |document, cx| {
                    let removed = document.remove_plate(plate);
                    if removed {
                        cx.notify();
                    }
                    removed
                });
                if removed {
                    let now = self.document.read(cx).plate_id();
                    self.select_plate(now, cx);
                    self.notice = Some("deleted the plate".to_string());
                } else {
                    self.notice = Some(
                        "cannot delete: the plate is locked or it is the last one".to_string(),
                    );
                }
            }
            PlateAction::Orient => {
                let oriented = self.document.update(cx, |document, cx| {
                    let selected = document.selection();
                    let oriented = match selected {
                        Some(id) => document.auto_orient(id),
                        None => document.auto_orient_selected(),
                    };
                    if oriented {
                        cx.notify();
                    }
                    oriented
                });
                self.notice = Some(if oriented {
                    "auto-oriented the plate".to_string()
                } else {
                    "nothing to orient: select an object first".to_string()
                });
            }
            PlateAction::Arrange => {
                let moved = self.document.update(cx, |document, cx| {
                    let moved = document.arrange_all();
                    if moved > 0 {
                        cx.notify();
                    }
                    moved
                });
                self.notice = Some(if moved > 0 {
                    format!("arranged {moved} objects")
                } else {
                    "nothing to arrange".to_string()
                });
            }
            PlateAction::Lock => {
                let locked = self.document.read(cx).plate_locked(plate);
                let changed = self.document.update(cx, |document, cx| {
                    let changed = document.set_plate_locked(plate, !locked);
                    if changed {
                        cx.notify();
                    }
                    changed
                });
                if changed {
                    self.notice = Some(if locked {
                        "plate unlocked".to_string()
                    } else {
                        "plate locked: it is read-only now".to_string()
                    });
                }
            }
            PlateAction::Menu => {
                self.select_plate(plate, cx);
                self.split_menu = Some(SplitMenu::Plate);
                let anchor = self.plate_anchor_menu.clone();
                cx.notify();
                let _ = anchor;
            }
            PlateAction::Add => {
                self.add_plate(cx);
            }
        }
        cx.notify();
    }

    /// Opens the rename prompt on the active plate, pre-filled with its name.
    pub fn open_rename_prompt(&mut self, cx: &mut Context<Self>) {
        let (plate, name) = {
            let document = self.document.read(cx);
            (document.plate_id(), document.plate_name().to_owned())
        };
        self.name_prompt.update(cx, |prompt, _| {
            prompt.open(plate, "Rename plate", &name, "Rename");
        });
        self.name_prompt_open = true;
        self.name_prompt_needs_focus = true;
        cx.notify();
    }

    /// Switches the plate the window is working on, and clears the preview.
    ///
    /// The toolpath on screen describes one plate's objects. Leaving it drawn while another
    /// plate is active is a picture of the wrong plate, and the slice panel's result goes
    /// stale on its own because the document's revision moves.
    pub fn select_plate(&mut self, id: PlateId, cx: &mut Context<Self>) -> bool {
        let switched = self.document.update(cx, |document, cx| {
            let switched = document.set_active_plate(id);
            if switched {
                cx.notify();
            }
            switched
        });
        if switched {
            // A batch that sliced this plate has a toolpath for it: show that instead of
            // clearing the viewport, which is what an unsliced plate gets (D79).
            let adopted = self.slice.update(cx, |slice, cx| slice.adopt_plate(id, cx));
            if !adopted {
                self.preview.update(cx, |preview, cx| {
                    preview.clear();
                    cx.notify();
                });
            }
            cx.notify();
        }
        switched
    }

    /// Adds an empty plate and switches to it, as Qt's `addPlate()` does.
    pub fn add_plate(&mut self, cx: &mut Context<Self>) -> PlateId {
        let id = self.document.update(cx, |document, cx| {
            let id = document.add_plate();
            cx.notify();
            id
        });
        self.select_plate(id, cx);
        self.notice = Some(format!(
            "added plate {}",
            self.document.read(cx).active_plate_index() + 1
        ));
        cx.notify();
        id
    }

    /// What the toast is saying: a transient notice, or nothing.
    fn toast_text(&self) -> Option<String> {
        self.notice.clone()
    }

    /// The Qt application's footer: 64 px in every mode, above a hairline, empty until there
    /// is something to say (D57).
    ///
    /// Left is the status or the last slice's cost, right is the layer the preview is showing.
    /// The slice button is not here: it lives in the strip over the viewport, where this
    /// application put it when it believed Qt had no footer (D55, corrected by D57).
    fn footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let (text, error) = self.slice.read(cx).footer_line(cx);
        let layer_z = self.preview.read(cx).top_layer_z();
        div()
            .flex_none()
            .w_full()
            .h(px(Metrics::FOOTER_HEIGHT))
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(Metrics::PANEL_PADDING))
            .bg(rgb(palette.surface))
            .border_t_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(TypeScale::CAPTION))
                    // Qt draws this line bold: it is the one sentence a person reads after a
                    // slice, at 14 px in a 64 px row.
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(if error {
                        palette.error
                    } else {
                        palette.text_dim
                    }))
                    .child(text),
            )
            .child(
                div()
                    .w(px(92.0))
                    .whitespace_nowrap()
                    .text_align(gpui::TextAlign::Right)
                    .text_size(px(TypeScale::CAPTION))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(palette.text))
                    // Only when there are layers: an empty cell says "no preview" better than
                    // `0.00 mm Z` does.
                    .when_some(layer_z, |cell, z| cell.child(format!("{z:.2} mm Z"))),
            )
    }

    /// The menu under a split button's chevron.
    ///
    /// Entries are Qt's, with the ones this application cannot yet honour disabled rather
    /// than absent: `Slice all plates` needs a second plate, and `Send to printer…` needs a
    /// host this application has not got. A disabled row that names its reason is honest; a
    /// missing row is a silent gap, and a working-looking row that does nothing is a lie.
    fn split_popup(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let mut popup = div();
        let Some(menu) = self.split_menu else {
            return popup;
        };
        let Some(anchor) = self.menu_anchor(menu).get() else {
            return popup;
        };
        let (entries, rows) = {
            let document = self.document.read(cx);
            (
                split_entries(
                    menu,
                    document.plates().len(),
                    !document.objects().is_empty(),
                    self.slice.read(cx).is_running(),
                    self.slice.read(cx).result().is_some(),
                    document.plate_locked(document.plate_id()),
                ),
                if menu == SplitMenu::PlateList {
                    plate_list_rows(document)
                } else {
                    Vec::new()
                },
            )
        };
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        // One row shape for both menus: label left, hint right, dimmed when it cannot be
        // pressed. Building it twice would let the plate list drift from the other menus
        // one padding at a time.
        let menu_row = move |id: String,
                             label: String,
                             hint: String,
                             enabled: bool,
                             separator: bool|
              -> gpui::Stateful<gpui::Div> {
            let mut row = div()
                .id(id)
                .h(px(Metrics::ROW_HEIGHT))
                .px(px(Metrics::CONTROL_PADDING_X))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if enabled {
                    palette.text
                } else {
                    palette.text_muted
                }));
            if separator {
                row = row.mt(px(4.0)).border_t_1().border_color(rgb(palette.edge));
            }
            if enabled {
                // The same hover in both menus: a row that lights up only in one of them
                // reads as two different widgets.
                row = row
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.surface_container)));
            }
            row.child(div().flex_none().child(label)).child(
                // One line, elided: a hint that wraps turns a row of three words into a
                // paragraph and pushes the row below it out of the menu.
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_align(gpui::TextAlign::Right)
                    .text_size(px(TypeScale::SMALL - 3.0))
                    .text_color(rgb(palette.text_muted))
                    .child(hint),
            )
        };
        for row in rows {
            let id = match row.plate {
                Some(plate) => format!("plate-go-{}", plate.get()),
                None => "plate-options".to_owned(),
            };
            // A tick on the active plate, and the same width of space on the others so the
            // names stay in one column.
            let label = if row.active {
                format!("✓ {}", row.label)
            } else {
                format!("   {}", row.label)
            };
            let element = menu_row(id, label, row.hint.to_owned(), true, row.separator);
            list = list.child(match row.plate {
                Some(plate) => {
                    element.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.split_menu = None;
                        this.select_plate(plate, cx);
                        cx.notify();
                    }))
                }
                None => element.on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.split_menu = Some(SplitMenu::Plate);
                    cx.notify();
                })),
            });
        }
        for (id, label, hint, enabled) in entries {
            list = list.child(
                menu_row(
                    id.to_owned(),
                    label.to_owned(),
                    hint.to_owned(),
                    enabled,
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if !enabled {
                        return;
                    }
                    this.split_menu = None;
                    match id {
                        "slice-plate" => {
                            this.slice.update(cx, |slice, cx| slice.start(cx));
                        }
                        "slice-all" => {
                            this.slice.update(cx, |slice, cx| slice.start_all(cx));
                        }
                        "plate-drop" => {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.place_on_bed(cx));
                        }
                        "plate-arrange" => {
                            this.document.update(cx, |document, cx| {
                                document.arrange_all();
                                cx.notify();
                            });
                        }
                        "plate-add" => {
                            this.add_plate(cx);
                        }
                        "plate-rename" => {
                            this.open_rename_prompt(cx);
                        }
                        "plate-duplicate" => {
                            let active = this.document.read(cx).plate_id();
                            let copied = this.document.update(cx, |document, cx| {
                                let copied = document.duplicate_plate(active);
                                if copied.is_some() {
                                    cx.notify();
                                }
                                copied
                            });
                            match copied {
                                Some(id) => {
                                    this.select_plate(id, cx);
                                    this.notice = Some("duplicated the plate".to_string());
                                }
                                None => {
                                    this.notice = Some("could not duplicate the plate".to_string())
                                }
                            }
                        }
                        "plate-lock" => {
                            let (plate, locked) = {
                                let document = this.document.read(cx);
                                (
                                    document.plate_id(),
                                    document.plate_locked(document.plate_id()),
                                )
                            };
                            let changed = this.document.update(cx, |document, cx| {
                                let changed = document.set_plate_locked(plate, !locked);
                                if changed {
                                    cx.notify();
                                }
                                changed
                            });
                            if changed {
                                this.notice = Some(if locked {
                                    "plate unlocked".to_string()
                                } else {
                                    "plate locked: it is read-only now".to_string()
                                });
                            }
                        }
                        "plate-clear" => {
                            let active = this.document.read(cx).plate_id();
                            let cleared = this.document.update(cx, |document, cx| {
                                let cleared = document.clear_plate(active);
                                if cleared > 0 {
                                    cx.notify();
                                }
                                cleared
                            });
                            if cleared > 0 {
                                this.preview.update(cx, |preview, cx| {
                                    preview.clear();
                                    cx.notify();
                                });
                                this.notice = Some(format!(
                                    "cleared the plate: {cleared} object{}",
                                    if cleared == 1 { "" } else { "s" }
                                ));
                            } else {
                                this.notice =
                                    Some("nothing to clear, or the plate is locked".to_string());
                            }
                        }
                        "plate-delete" => {
                            let active = this.document.read(cx).plate_id();
                            let removed = this.document.update(cx, |document, cx| {
                                let removed = document.remove_plate(active);
                                if removed {
                                    cx.notify();
                                }
                                removed
                            });
                            if removed {
                                let now = this.document.read(cx).plate_id();
                                this.select_plate(now, cx);
                                this.notice = Some("deleted the plate".to_string());
                            } else {
                                this.notice = Some(
                                    "cannot delete: the plate is locked or it is the last one"
                                        .to_string(),
                                );
                            }
                        }
                        "export-file" => {
                            this.slice.update(cx, |slice, cx| {
                                slice.save_gcode_dialog(window, cx);
                            });
                        }
                        _ => {}
                    }
                    cx.notify();
                })),
            );
        }
        popup = popup.child(gpui::deferred(
            gpui::anchored()
                .position(gpui::point(anchor.left(), anchor.bottom() + px(4.0)))
                .snap_to_window()
                .child(list),
        ));
        popup
    }

    /// One half of a split button: the action, or the chevron that opens its menu.
    ///
    /// Qt's `SplitButton` is one pill with a divider and two hit areas. The chevron reports
    /// its own bounds so the menu lands under it rather than in a corner of the window.
    fn split_half(
        &self,
        id: &'static str,
        label: &'static str,
        enabled: bool,
        menu: Option<SplitMenu>,
        colour: u32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let anchor = menu.map(|menu| self.menu_anchor(menu));
        let open = self.split_menu == menu && menu.is_some();
        div()
            .id(id)
            .flex_none()
            .h(px(Metrics::ROW_HEIGHT))
            .px(px(if menu.is_some() { 8.0 } else { 12.0 }))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(colour))
            .when(open, |half| half.bg(rgb(palette.surface_container)))
            .when(enabled, |half| {
                half.cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.surface_container)))
            })
            .child(label)
            .when_some(menu, |half, menu| {
                let report = anchor.clone();
                half.child(
                    gpui::canvas(
                        move |bounds, _window, _cx| {
                            if let Some(cell) = report.as_ref() {
                                cell.set(Some(bounds));
                            }
                        },
                        |_bounds, _prepared, _window, _cx| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.file_menu = false;
                    this.split_menu = chevron_pressed(this.split_menu, menu);
                    cx.notify();
                }))
            })
    }

    /// The strip across the viewport's top: the plate's name on the left, the slice and export
    /// actions on the right.
    ///
    /// The Qt application's `ViewportToolbar` is one row in a rounded panel —
    /// `Metrics.rowHeight + Metrics.md * 2` tall (56 px), `surfaceContainer` at 94 % alpha — with
    /// the plate selector at the left in the accent colour, a divider, the object actions, and
    /// `Slice plate` / `Export G-code` split pills at the right. This is that strip with the
    /// actions this application has: one plate, so the selector names it; add/clone/delete are
    /// the document's object actions, which is what those icons do in a one-plate session.
    fn plate_toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let slice = self.slice.read(cx);
        let running = slice.is_running();
        let can_slice = !self.document.read(cx).objects().is_empty() && !running;
        let can_save = slice.result().is_some();
        let has_objects = !self.document.read(cx).objects().is_empty();

        let icon_button = |id: &'static str, name: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex_none()
                .w(px(Metrics::ROW_HEIGHT))
                .h(px(Metrics::ROW_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .when(enabled, |button| {
                    button
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(palette.surface_high)))
                })
                .child(icons::icon(
                    name,
                    18.0,
                    if enabled {
                        palette.text_dim
                    } else {
                        palette.text_muted
                    },
                ))
        };

        div()
            .absolute()
            .left(px(Metrics::SPACING))
            .right(px(Metrics::SPACING))
            .top(px(Metrics::SPACING))
            .h(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 2.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(Metrics::SPACING))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            // Plate name, in the accent colour and bold, as the Qt selector draws it.
            .child({
                let report = self.plate_anchor_menu.clone();
                let plate_name = self.document.read(cx).plate_name().to_owned();
                div()
                    .id("plate-selector")
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(10.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(if self.split_menu == Some(SplitMenu::Plate) {
                        palette.surface_container
                    } else {
                        palette.surface_high
                    }))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.primary))
                    .cursor_pointer()
                    .child(format!("{}  ▾", plate_name))
                    .child(
                        gpui::canvas(
                            move |bounds, _window, _cx| report.set(Some(bounds)),
                            |_bounds, _prepared, _window, _cx| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.file_menu = false;
                        this.split_menu = chevron_pressed(this.split_menu, SplitMenu::Plate);
                        cx.notify();
                    }))
            })
            .child(
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(24.0))
                    .bg(rgb(palette.edge)),
            )
            .child(
                div()
                    .id("plate-add")
                    // Qt's plus in the plate cluster is "Add a build plate", not "open a
                    // file": opening a model is File ▸ Open, and it stays there.
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.add_plate(cx);
                    }))
                    .child(icon_button("plate-add", "add", true)),
            )
            .child(
                div()
                    .id("plate-duplicate")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.viewport.update(cx, |viewport, cx| {
                            viewport.duplicate_selection(cx);
                        });
                    }))
                    .child(icon_button("plate-duplicate", "content_copy", has_objects)),
            )
            .child(
                div()
                    .id("plate-delete")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.viewport.update(cx, |viewport, cx| {
                            viewport.delete_selection(cx);
                        });
                    }))
                    .child(icon_button("plate-delete", "delete", has_objects)),
            )
            .child(div().flex_1())
            // `Slice plate ▾`: the action on the left, the chevron on the right, one pill.
            // The chevron used to be part of the button and opened nothing, which is the
            // worst kind of control: it draws an affordance and then does not have one.
            .child(
                div()
                    .flex_none()
                    .h(px(Metrics::ROW_HEIGHT))
                    .flex()
                    .flex_row()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.primary))
                    .opacity(if can_slice { 1.0 } else { 0.5 })
                    .child(
                        div()
                            .id("plate-slice-main")
                            .when(can_slice, |area| {
                                area.cursor_pointer().on_click(cx.listener(
                                    |this, _: &ClickEvent, _window, cx| {
                                        this.slice.update(cx, |slice, cx| slice.start(cx));
                                    },
                                ))
                            })
                            .text_color(rgb(palette.on_primary))
                            .child(self.split_half(
                                "plate-slice",
                                if running { "Slicing…" } else { "Slice plate" },
                                can_slice,
                                None,
                                palette.on_primary,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .w(px(1.0))
                            .h(px(18.0))
                            .bg(rgb(palette.on_primary))
                            .opacity(0.35),
                    )
                    .child(
                        div()
                            .id("plate-slice-menu")
                            .text_color(rgb(palette.on_primary))
                            .child(self.split_half(
                                "plate-slice-chevron",
                                "▾",
                                can_slice,
                                Some(SplitMenu::Slice),
                                palette.on_primary,
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(Metrics::ROW_HEIGHT))
                    .flex()
                    .flex_row()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.surface_high))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .child(
                        div()
                            .id("plate-export-main")
                            .when(can_save, |area| {
                                area.cursor_pointer().on_click(cx.listener(
                                    |this, _: &ClickEvent, window, cx| {
                                        this.slice.update(cx, |slice, cx| {
                                            slice.save_gcode_dialog(window, cx)
                                        });
                                    },
                                ))
                            })
                            .child(self.split_half(
                                "plate-export",
                                "Export G-code",
                                can_save,
                                None,
                                if can_save {
                                    palette.text
                                } else {
                                    palette.text_muted
                                },
                                cx,
                            )),
                    )
                    .child(div().w(px(1.0)).h(px(18.0)).bg(rgb(palette.edge)))
                    .child(self.split_half(
                        "plate-export-chevron",
                        "▾",
                        can_save,
                        Some(SplitMenu::Export),
                        if can_save {
                            palette.text
                        } else {
                            palette.text_muted
                        },
                        cx,
                    )),
            )
    }

    /// The tools, as a column down the left edge of the viewport.
    ///
    /// The Qt application keeps fourteen tools here and none of them in the strip; this
    /// version draws the ones that work against the engine and the document today, because
    /// a button that does nothing is not a roadmap. Groups are separated the same way, and
    /// every button says what it did in the toast below it.
    fn tool_rail(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let has_objects = !self.document.read(cx).objects().is_empty();
        let has_preview = self.preview.read(cx).toolpath().is_some();
        let showing = self.preview.read(cx).show();
        let (surface, accent, on_accent, text) = (
            palette.surface_high,
            palette.primary,
            palette.on_primary,
            palette.text_dim,
        );

        let button = |id: &'static str, name: &'static str, active: bool| {
            icons::rail_button(id, name, active, surface, accent, on_accent, text)
        };
        let divider = || div().h(px(1.0)).mx(px(9.0)).bg(rgb(palette.edge));

        div()
            .absolute()
            .left(px(12.0))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(4.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_low))
            .border_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .id("rail-move")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.toggle_move_tool(cx);
                    }))
                    .child(button("rail-move", "open_with", self.tool_move)),
            )
            .child(divider())
            .child(
                div()
                    .id("rail-bed")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let moved = this
                            .viewport
                            .update(cx, |viewport, cx| viewport.place_on_bed(cx));
                        this.notice = Some(if moved {
                            "put every object back on the plate".to_string()
                        } else {
                            "every object already sits on the plate".to_string()
                        });
                        cx.notify();
                    }))
                    .child(button("rail-bed", "vertical_align_bottom", false)),
            )
            .when(has_objects, |rail| {
                // Qt's rail: `autorenew`, "Auto-orient the selection: lowest, least-supported
                // pose" (`Ctrl+R`). The search is nextlayer-core's `orient` module; a part
                // already in its best pose is left alone, so a press never adds an undo step
                // that appears to do nothing.
                rail.child(
                    div()
                        .id("rail-orient")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let oriented = this.document.update(cx, |document, cx| {
                                let changed = document.auto_orient_selected();
                                cx.notify();
                                changed
                            });
                            this.notice = Some(if oriented {
                                "auto-oriented the selection".to_string()
                            } else {
                                "nothing to orient".to_string()
                            });
                            cx.notify();
                        }))
                        .child(button("rail-orient", "autorenew", false)),
                )
            })
            .when(has_objects, |rail| {
                // Qt's rail tool is the same idea: lay the plate out so nothing overlaps.
                rail.child(
                    div()
                        .id("rail-arrange")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let moved = this.document.update(cx, |document, cx| {
                                let moved = document.arrange_all();
                                cx.notify();
                                moved
                            });
                            this.notice = Some(if moved == 0 {
                                "one object: nothing to arrange".to_string()
                            } else {
                                format!("arranged {moved} objects")
                            });
                            cx.notify();
                        }))
                        .child(button("rail-arrange", "grid_view", false)),
                )
            })
            .child(
                div()
                    .id("rail-copy")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let copied = this
                            .viewport
                            .update(cx, |viewport, cx| viewport.duplicate_selection(cx));
                        this.notice = Some(if copied {
                            "duplicated the selection".to_string()
                        } else {
                            "nothing is selected to duplicate".to_string()
                        });
                        cx.notify();
                    }))
                    .child(button("rail-copy", "content_copy", false)),
            )
            .child(
                div()
                    .id("rail-delete")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let deleted = this
                            .viewport
                            .update(cx, |viewport, cx| viewport.delete_selection(cx));
                        this.notice = Some(if deleted {
                            "deleted the selection".to_string()
                        } else {
                            "nothing is selected to delete".to_string()
                        });
                        cx.notify();
                    }))
                    .child(button("rail-delete", "delete", false)),
            )
            .when(has_objects, |rail| rail.child(divider()))
            .when(has_objects, |rail| {
                rail.child(
                    div()
                        .id("rail-fit")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.viewport.update(cx, |viewport, cx| {
                                viewport.frame_all(cx);
                            });
                            this.notice = Some("framed the plate".to_string());
                            cx.notify();
                        }))
                        .child(button("rail-fit", "center_focus_strong", false)),
                )
            })
            .when(has_preview, |rail| {
                rail.child(divider()).child(
                    div()
                        .id("rail-preview")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.viewport.update(cx, |viewport, cx| {
                                viewport.toggle_preview(cx);
                            });
                            cx.notify();
                        }))
                        .child(button("rail-preview", "layers", showing)),
                )
            })
    }

    /// The preset list a click opened, drawn at window level under the row it belongs to.
    ///
    /// `deferred` + `anchored` is GPUI's popover machinery: the list escapes its panel's
    /// bounds and lands under the row, and `snap_to_window` keeps it inside the window when
    /// the row is near the bottom.
    fn preset_popup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let open = self.slice.read(cx).open_menu();
        let mut popup = div();
        let Some(menu) = open else {
            return popup;
        };
        let Some(anchor) = menu.anchor else {
            return popup;
        };
        let kind = menu.kind;
        let current = menu.current.clone();
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        for name in menu.names {
            let selected = name == current;
            let target = name.clone();
            list = list.child(
                div()
                    .id(format!("preset-option-{}-{target}", kind as usize))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(10.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if selected {
                        palette.primary
                    } else {
                        palette.text
                    }))
                    .bg(rgb(if selected {
                        palette.surface_container
                    } else {
                        palette.surface_high
                    }))
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name.clone()),
                    )
                    .child(if selected {
                        icons::icon("check", 16.0, palette.primary).into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.slice
                            .update(cx, |slice, cx| slice.choose_preset(kind, &target, cx));
                        cx.notify();
                    })),
            );
        }
        popup = popup.child(gpui::deferred(
            gpui::anchored()
                .position(gpui::point(anchor.left(), anchor.bottom() + px(4.0)))
                .snap_to_window()
                .child(list),
        ));
        popup
    }

    /// What the last action did, in the corner the rail lives in.
    ///
    /// Transient messages only. The last *result* belongs in the footer, which is where a
    /// person looks for it after a slice — and showing the same cost line in both places is
    /// the duplication stage 9b exists to remove.
    fn status_toast(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let text = self.toast_text();
        let _ = cx;
        div()
            .absolute()
            .left(px(12.0))
            .bottom(px(96.0))
            .when_some(text, |toast, text| {
                toast
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .h(px(Metrics::ROW_HEIGHT))
                    // Wide enough for the batch sentence Qt puts in its footer
                    // (`Sliced all 2 plates: 322 layers, 108386 moves, 17.7 g`), which came
                    // out elided at 460 and read as a truncated number.
                    .max_w(px(560.0))
                    .flex()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.surface_low))
                    .border_1()
                    .border_color(rgb(palette.edge))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(text),
                    )
            })
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending(cx);
        self.start_control(cx);
        // The prompt asks for the keyboard where a `Window` is in hand: everywhere else
        // (a menu row, a control verb) only sets the flag.
        if self.name_prompt_open && self.name_prompt_needs_focus {
            self.name_prompt_needs_focus = false;
            self.name_prompt
                .update(cx, |prompt, cx| prompt.focus(window, cx));
        }
        let theme = Theme::current(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            .bg(rgb(theme.palette.background))
            .text_color(rgb(theme.palette.text))
            .text_size(px(TypeScale::SMALL))
            .child(self.header(cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    // The settings sidebar is docked and permanent, the way the Qt application
                    // has it: a person editing numbers is the normal state of a slicer, not a
                    // mode to enter. It sits on the left, 514 px, full height under the header.
                    .child(self.sidebar(cx))
                    // The viewport takes everything else. It needs an explicit `flex_1`
                    // wrapper: its own root is `size_full()`, which against a flex row means
                    // "100% of the row", not "what is left".
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .min_w(px(Metrics::VIEWPORT_MIN_WIDTH))
                            .overflow_hidden()
                            .child(self.viewport.clone())
                            // Chrome floats over the viewport, as the Qt application's does:
                            // the tool rail down the left edge, the object card bottom-left,
                            // the view buttons bottom-right.
                            .child(self.plate_toolbar(cx))
                            .child(self.tool_rail(cx))
                            .child(self.object_card(cx))
                            .child(self.view_buttons(cx))
                            .child(self.status_toast(cx))
                            .when(self.preview.read(cx).show(), |area| {
                                area.child(self.preview_layer_slider(cx))
                                    .child(self.preview_moves_slider(cx))
                                    .child(self.preview_right_column(cx))
                            })
                            .child(self.preset_dialog(cx))
                            .when(self.preset_card_open, |area| {
                                // Top-right, so it never covers the move card and never
                                // grows the workspace: a card over the viewport, not a
                                // fourth column.
                                area.child(
                                    div()
                                        .absolute()
                                        .right(px(12.0))
                                        .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
                                        .child(self.preset_card.clone()),
                                )
                            })
                            .when(self.tool_move, |area| {
                                area.child(
                                    div()
                                        .absolute()
                                        .left(px(12.0))
                                        .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
                                        .child(self.panel.clone()),
                                )
                            }),
                    ),
            )
            .child(self.footer(cx))
            .child(self.name_prompt_modal(cx))
            .child(self.preset_popup(cx))
            .child(self.file_popup(cx))
            .child(self.split_popup(cx))
    }
}

impl Shell {
    /// The rename prompt, over a dimmed window: Qt's `textPrompt` is modal and so is this.
    fn name_prompt_modal(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        div()
            .id("name-prompt-modal")
            .absolute()
            .inset_0()
            .when(self.name_prompt_open, |modal| {
                modal
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                    .child(self.name_prompt.clone())
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim)),
                    )
            })
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let chip = |id: &'static str, label: String, accent: bool| {
            div()
                .id(id)
                .px(px(Metrics::CONTROL_PADDING_X))
                .h(px(Metrics::CONTROL_HEIGHT))
                .flex()
                .items_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(if accent {
                    palette.primary
                } else {
                    palette.surface_container
                }))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if accent {
                    palette.on_primary
                } else {
                    palette.text
                }))
                .cursor_pointer()
                .child(label)
        };
        div()
            .h(px(Metrics::HEADER_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .px(px(Metrics::PANEL_PADDING))
            .bg(rgb(palette.surface))
            .border_b_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Metrics::SPACING * 2.0))
                    .child(
                        div()
                            .text_size(px(TypeScale::HEADING))
                            .text_color(rgb(palette.primary))
                            .child("NextLayer"),
                    )
                    // The Qt header carries the version as an outlined chip beside the logo.
                    .child(
                        div()
                            .px(px(8.0))
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .border_1()
                            .border_color(rgb(palette.edge_strong))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(self.file_button(palette, cx))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text))
                            .child(self.document_name(cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .id("save-preset")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.save_preset_here(window, cx);
                            }))
                            .child(chip("save-preset", "Save preset".to_string(), false)),
                    )
                    .child(self.mode_switch(cx)),
            )
    }

    /// The name of the file on the plate, as the Qt header shows it.
    fn document_name(&self, cx: &Context<Self>) -> String {
        let document = self.document.read(cx);
        match document.objects().first() {
            Some(object) if document.objects().len() == 1 => object.name.clone(),
            Some(_) => format!("{} objects", document.objects().len()),
            None => "Untitled".to_owned(),
        }
    }

    /// `≡ File`, which opens the menu of things that act on the document.
    fn file_button(&self, palette: crate::theme::Palette, cx: &Context<Self>) -> impl IntoElement {
        let report = self.file_anchor.clone();
        div()
            .id("file-menu")
            .h(px(Metrics::CONTROL_HEIGHT))
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(px(Metrics::RADIUS_SMALL))
            .border_1()
            .border_color(rgb(if self.file_menu {
                palette.primary
            } else {
                palette.edge_strong
            }))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(palette.text))
            .cursor_pointer()
            .child(icons::icon("menu", 18.0, palette.text_dim))
            .child("File")
            .child(
                gpui::canvas(
                    move |bounds, _window, _cx| report.set(Some(bounds)),
                    |_bounds, _prepared, _window, _cx| {},
                )
                .absolute()
                .size_full(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.file_menu = !this.file_menu;
                cx.notify();
            }))
    }

    /// `Model | Preview`: which of the two the viewport shows. The Qt header has four of these
    /// (Home, Model, Preview, Device); the two this application has are the two that do
    /// something, because a switch that does nothing is a lie about progress.
    fn mode_switch(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let has_preview = self.preview.read(cx).toolpath().is_some();
        let showing = self.preview.read(cx).show();
        let mut group = div()
            .flex()
            .flex_row()
            .items_center()
            .rounded(px(Metrics::RADIUS_SMALL))
            .border_1()
            .border_color(rgb(palette.edge));
        for (id, label, active, target) in [
            ("mode-model", "Model", has_preview && !showing, false),
            ("mode-preview", "Preview", has_preview && showing, true),
        ] {
            group = group.child(
                div()
                    .id(id)
                    .h(px(Metrics::CONTROL_HEIGHT))
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .flex()
                    .items_center()
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(if active {
                        palette.surface_high
                    } else {
                        palette.surface
                    }))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if active {
                        palette.text
                    } else {
                        palette.text_dim
                    }))
                    .when(has_preview, |button| button.cursor_pointer())
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        if this.preview.read(cx).toolpath().is_none() {
                            return;
                        }
                        if !target || this.preview.read(cx).show() {
                            this.viewport
                                .update(cx, |viewport, cx| viewport.toggle_preview(cx));
                            cx.notify();
                        }
                    })),
            );
        }
        group
    }

    /// Runs one control command and answers it.
    ///
    /// Every answer is plain text, one fact or one result per line, because a client may be a
    /// person with `nc`. An action that fails says `error …` and why — a control channel that
    /// answers "ok" to everything is a control channel nobody can script against.
    pub fn execute(&mut self, command: Command, cx: &mut Context<Self>) -> String {
        match command {
            Command::Help => Command::help(),
            Command::State => self.state_text(cx),
            Command::Open(path) => match self.open_path(PathBuf::from(&path), cx) {
                Ok(()) => format!(
                    "ok {} objects on the plate",
                    self.document.read(cx).objects().len()
                ),
                Err(reason) => format!("error {reason}"),
            },
            Command::Objects => {
                let document = self.document.read(cx);
                if document.objects().is_empty() {
                    return "no objects".to_owned();
                }
                let selected = document.selection();
                let mut out = String::new();
                for (index, object) in document.objects().iter().enumerate() {
                    out.push_str(&format!(
                        "{}{} {} {:.1}x{:.1}x{:.1} mm at {:.1},{:.1},{:.1}\n",
                        index + 1,
                        if Some(object.id) == selected { "*" } else { "" },
                        object.name,
                        object.mesh.max_mm[0] - object.mesh.min_mm[0],
                        object.mesh.max_mm[1] - object.mesh.min_mm[1],
                        object.mesh.max_mm[2] - object.mesh.min_mm[2],
                        object.placement.translation_mm.x,
                        object.placement.translation_mm.y,
                        object.placement.translation_mm.z,
                    ));
                }
                out.trim_end().to_owned()
            }
            Command::Select(index) => {
                let id = {
                    let document = self.document.read(cx);
                    document
                        .objects()
                        .get(index.saturating_sub(1))
                        .map(|object| object.id)
                };
                match id {
                    Some(id) => {
                        self.document.update(cx, |document, cx| {
                            document.select(Some(id));
                            cx.notify();
                        });
                        format!("ok selected {index}")
                    }
                    None => format!("error there is no object {index}"),
                }
            }
            Command::Placement { x, y, z } => {
                let id = self.document.read(cx).selection();
                match id {
                    Some(id) => {
                        self.document.update(cx, |document, cx| {
                            let mut placement = document
                                .selected()
                                .map(|object| object.placement)
                                .unwrap_or_default();
                            placement.translation_mm = glam::Vec3::new(x, y, z);
                            document.set_placement(id, placement);
                            cx.notify();
                        });
                        format!("ok moved to {x:.1},{y:.1},{z:.1}")
                    }
                    None => "error nothing is selected".to_owned(),
                }
            }
            Command::Tool(tool) => {
                if tool != self.tool_move_name() {
                    self.toggle_move_tool(cx);
                }
                format!("ok {}", self.tool_move_name())
            }
            Command::Tools => format!(
                "tool {}\nhandles {}",
                self.tool_move_name(),
                if self.viewport.read(cx).move_tool() {
                    "drawn"
                } else {
                    "hidden"
                }
            ),
            Command::Presets(kind) => match preset_kind(&kind) {
                Some(kind) => {
                    let names = self.slice.read(cx).preset_names_for(kind);
                    if names.is_empty() {
                        "error the library offers none".to_owned()
                    } else {
                        names.join("\n")
                    }
                }
                None => "error presets wants machine, process or filament".to_owned(),
            },
            Command::Preset { kind, name } => match preset_kind(&kind) {
                Some(kind) => {
                    if !self
                        .slice
                        .read(cx)
                        .preset_names_for(kind)
                        .iter()
                        .any(|entry| entry == &name)
                    {
                        return format!(
                            "error '{name}' is not one of the {} presets",
                            kind.label().to_lowercase()
                        );
                    }
                    self.slice
                        .update(cx, |slice, cx| slice.choose_preset(kind, &name, cx));
                    format!("ok {} {name}", kind.label().to_lowercase())
                }
                None => "error preset wants machine, process or filament".to_owned(),
            },
            Command::PresetSave { kind, name } => match preset_kind(&kind) {
                Some(kind) => match self
                    .slice
                    .update(cx, |slice, cx| slice.save_preset_as(kind, &name, cx))
                {
                    Ok(path) => {
                        // The card is a view of the settings that were just written down; it
                        // has nothing left to say once the file exists.
                        self.preset_card_open = false;
                        cx.notify();
                        format!("ok saved {}", path.display())
                    }
                    Err(reason) => format!("error {reason}"),
                },
                None => "error preset-save wants machine, process or filament".to_owned(),
            },
            Command::PresetEditor(kind) => match preset_kind(&kind) {
                Some(kind) => {
                    self.open_preset_editor(kind, cx);
                    format!(
                        "ok preset editor {} for {}",
                        if self.preset_editor_open() {
                            "open"
                        } else {
                            "closed"
                        },
                        kind.label().to_lowercase()
                    )
                }
                None => "error preset-editor wants machine, process or filament".to_owned(),
            },
            Command::PresetCard(kind) => match preset_kind(&kind) {
                Some(kind) => {
                    self.open_preset_card(kind, cx);
                    format!("ok card open for {}", kind.label().to_lowercase())
                }
                None => "error preset-card wants machine, process or filament".to_owned(),
            },
            Command::Set { name, value } => {
                match self
                    .slice
                    .update(cx, |slice, cx| slice.set_override(&name, &value, cx))
                {
                    Ok(()) => format!("ok {name}={value}"),
                    Err(reason) => format!("error {reason}"),
                }
            }
            Command::Reset(name) => {
                self.slice
                    .update(cx, |slice, cx| slice.reset_override(&name, cx));
                format!("ok reset {name}")
            }
            Command::Overrides => {
                let slice = self.slice.read(cx);
                if slice.overrides().is_empty() {
                    return "none".to_owned();
                }
                slice
                    .overrides()
                    .entries()
                    .map(|(name, value)| format!("{name}={value}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Command::Bed => {
                let bed = self.document.read(cx).bed();
                let (low, high) = bed.usable();
                format!(
                    "bed {:.0}x{:.0} mm usable {:.1}x{:.1} mm",
                    bed.width_mm,
                    bed.depth_mm,
                    high.x - low.x,
                    high.y - low.y
                )
            }
            Command::Frame => {
                self.viewport
                    .update(cx, |viewport, cx| viewport.frame_all(cx));
                "ok framed".to_owned()
            }
            Command::PlaceOnBed => {
                let moved = self
                    .viewport
                    .update(cx, |viewport, cx| viewport.place_on_bed(cx));
                format!("ok {} objects moved", if moved { 1 } else { 0 })
            }
            Command::Theme => format!("theme {}", Theme::current(cx).scheme.label()),
            Command::Settings(location) => {
                self.settings_open = true;
                if let Some(location) = location {
                    self.settings
                        .update(cx, |page, cx| page.show_location(&location, cx));
                }
                cx.notify();
                "ok settings open".to_owned()
            }
            Command::Rotate { x, y, z } => {
                let id = self.document.read(cx).selection();
                match id {
                    Some(id) => {
                        self.document.update(cx, |document, cx| {
                            let mut placement = document
                                .selected()
                                .map(|object| object.placement)
                                .unwrap_or_default();
                            placement.rotation_deg = glam::Vec3::new(x, y, z);
                            document.set_placement(id, placement);
                            cx.notify();
                        });
                        format!("ok rotated to {x:.1},{y:.1},{z:.1}")
                    }
                    None => "error nothing is selected".to_owned(),
                }
            }
            Command::RenamePrompt => {
                let name = self.document.read(cx).plate_name().to_owned();
                self.open_rename_prompt(cx);
                format!("ok rename prompt for {name}")
            }
            Command::PlateLock(spec) => {
                let (plate, locked) = {
                    let document = self.document.read(cx);
                    (
                        document.plate_id(),
                        document.plate_locked(document.plate_id()),
                    )
                };
                let next = match spec.trim() {
                    "on" => true,
                    "off" => false,
                    "toggle" => !locked,
                    other => {
                        return format!("error plate-lock wants on, off or toggle, not '{other}'");
                    }
                };
                let changed = self.document.update(cx, |document, cx| {
                    let changed = document.set_plate_locked(plate, next);
                    if changed {
                        cx.notify();
                    }
                    changed
                });
                cx.notify();
                if changed {
                    format!("ok plate {}", if next { "locked" } else { "unlocked" })
                } else {
                    "error the plate was already in that state".to_owned()
                }
            }
            Command::PlateDuplicate => {
                let active = self.document.read(cx).plate_id();
                let copied = self.document.update(cx, |document, cx| {
                    let copied = document.duplicate_plate(active);
                    if copied.is_some() {
                        cx.notify();
                    }
                    copied
                });
                match copied {
                    Some(id) => {
                        self.select_plate(id, cx);
                        cx.notify();
                        format!("ok duplicated onto {}", self.document.read(cx).plate_name())
                    }
                    None => "error the plate could not be duplicated".to_owned(),
                }
            }
            Command::PlateClear => {
                let active = self.document.read(cx).plate_id();
                let cleared = self.document.update(cx, |document, cx| {
                    let cleared = document.clear_plate(active);
                    if cleared > 0 {
                        cx.notify();
                    }
                    cleared
                });
                cx.notify();
                if cleared > 0 {
                    format!("ok cleared {cleared} objects")
                } else {
                    "error nothing to clear, or the plate is locked".to_owned()
                }
            }
            Command::PlateDelete => {
                let active = self.document.read(cx).plate_id();
                let removed = self.document.update(cx, |document, cx| {
                    let removed = document.remove_plate(active);
                    if removed {
                        cx.notify();
                    }
                    removed
                });
                if removed {
                    let now = self.document.read(cx).plate_id();
                    self.select_plate(now, cx);
                    cx.notify();
                    "ok plate deleted".to_owned()
                } else {
                    "error cannot delete the last plate, or it is locked".to_owned()
                }
            }
            Command::RenamePlate(name) => {
                let named = self.document.update(cx, |document, cx| {
                    let named = document.set_plate_name(&name);
                    cx.notify();
                    named
                });
                cx.notify();
                if named {
                    format!("ok plate renamed to {name}")
                } else {
                    "error that name is empty or unchanged".to_owned()
                }
            }
            Command::PlateAdd => {
                self.add_plate(cx);
                let index = self.document.read(cx).active_plate_index() + 1;
                cx.notify();
                format!(
                    "ok added plate {index} ({})",
                    self.document.read(cx).plate_name()
                )
            }
            Command::PlateSelect(index) => {
                let plate = if index == 0 {
                    None
                } else {
                    self.document
                        .read(cx)
                        .plates()
                        .get(index - 1)
                        .map(|plate| plate.id())
                };
                match plate {
                    Some(id) => {
                        self.select_plate(id, cx);
                        cx.notify();
                        format!("ok plate {index} active")
                    }
                    None => format!("error there is no plate {index}"),
                }
            }
            Command::Menu(name) => {
                self.file_menu = false;
                self.split_menu = match name.as_str() {
                    // The selector opens the list of plates; Qt's options menu hangs off its
                    // bottom row, which is why the list has that row at all.
                    "plate" => Some(SplitMenu::PlateList),
                    "plate-options" => Some(SplitMenu::Plate),
                    "slice" => Some(SplitMenu::Slice),
                    "export" => Some(SplitMenu::Export),
                    _ => None,
                };
                cx.notify();
                match self.split_menu {
                    Some(SplitMenu::PlateList) => "ok plate list".to_owned(),
                    Some(SplitMenu::Plate) => "ok plate options".to_owned(),
                    Some(SplitMenu::Slice) => "ok slice menu".to_owned(),
                    Some(SplitMenu::Export) => "ok export menu".to_owned(),
                    None => "ok menus closed".to_owned(),
                }
            }
            Command::Duplicate => {
                let copied = self
                    .viewport
                    .update(cx, |viewport, cx| viewport.duplicate_selection(cx));
                cx.notify();
                if copied {
                    "ok duplicated the selection".to_owned()
                } else {
                    "error nothing is selected to duplicate".to_owned()
                }
            }
            Command::Arrange => {
                let moved = self.document.update(cx, |document, cx| {
                    let moved = document.arrange_all();
                    cx.notify();
                    moved
                });
                cx.notify();
                format!("ok arranged {moved} objects")
            }
            Command::Orient => {
                let oriented = self.document.update(cx, |document, cx| {
                    let changed = document.auto_orient_selected();
                    cx.notify();
                    changed
                });
                cx.notify();
                if oriented {
                    "ok auto-oriented the selection".to_owned()
                } else {
                    "nothing to orient".to_owned()
                }
            }
            Command::Legend(name) => {
                // The legend's rows are labels a person reads (`Support interface`), so the
                // verb takes the label rather than an index nothing else in the interface
                // shows.
                let wanted = name.trim().to_lowercase();
                let role = nextlayer_core::ToolpathRole::ALL
                    .into_iter()
                    .find(|role| role.label().to_lowercase() == wanted);
                match role {
                    Some(role) => {
                        let hidden = !self.preview.read(cx).role_visible(role);
                        self.preview.update(cx, |preview, cx| {
                            preview.set_role_visible(role, hidden);
                            cx.notify();
                        });
                        cx.notify();
                        format!(
                            "ok {} {}",
                            role.label(),
                            if hidden { "shown" } else { "hidden" }
                        )
                    }
                    None => format!("error there is no line type called {name}"),
                }
            }
            Command::Layers(spec) => {
                let document = self.preview.read(cx);
                let top = document
                    .toolpath()
                    .map(|toolpath| toolpath.layer_count().saturating_sub(1))
                    .unwrap_or(0);
                let spec = spec.trim().to_lowercase();
                if spec == "all" {
                    self.preview.update(cx, |preview, cx| {
                        preview.set_first_layer(0);
                        preview.set_last_layer(top);
                        cx.notify();
                    });
                    cx.notify();
                    return format!("ok layers 1-{}", top + 1);
                }
                let Some((first, last)) = spec.split_once('-') else {
                    return "error layers wants A-B or all".to_owned();
                };
                let (Ok(first), Ok(last)) =
                    (first.trim().parse::<usize>(), last.trim().parse::<usize>())
                else {
                    return "error layers wants two numbers, A-B, counted from 1".to_owned();
                };
                if first == 0 || last < first {
                    return format!("error layers {first}-{last} is not a range");
                }
                let (first, last) = (first - 1, last - 1);
                if last > top {
                    return format!("error there are {} layers", top + 1);
                }
                self.preview.update(cx, |preview, cx| {
                    preview.set_last_layer(last);
                    preview.set_first_layer(first);
                    cx.notify();
                });
                cx.notify();
                format!("ok layers {}-{}", first + 1, last + 1)
            }
            Command::Moves(spec) => {
                let count = self.preview.read(cx).cut_layer_moves();
                let spec = spec.trim().to_lowercase();
                if spec == "all" {
                    self.preview.update(cx, |preview, cx| {
                        preview.set_first_move(0);
                        preview.set_last_move(count.saturating_sub(1));
                        cx.notify();
                    });
                    cx.notify();
                    return format!("ok moves 1-{count}");
                }
                let Some((first, last)) = spec.split_once('-') else {
                    return "error moves wants A-B or all".to_owned();
                };
                let (Ok(first), Ok(last)) =
                    (first.trim().parse::<usize>(), last.trim().parse::<usize>())
                else {
                    return "error moves wants two numbers, A-B, counted from 1".to_owned();
                };
                if first == 0 || last < first || last > count {
                    return format!("error moves {first}-{last} is not a range of {count}");
                }
                self.preview.update(cx, |preview, cx| {
                    preview.set_last_move(last - 1);
                    preview.set_first_move(first - 1);
                    cx.notify();
                });
                cx.notify();
                format!("ok moves {first}-{last} of {count}")
            }
            Command::Layer(index) => {
                let total = self
                    .preview
                    .read(cx)
                    .toolpath()
                    .map(|toolpath| toolpath.layer_count())
                    .unwrap_or(0);
                if index == 0 || index > total {
                    return format!("error there are {total} layers");
                }
                self.preview.update(cx, |preview, cx| {
                    preview.set_last_layer(index - 1);
                    cx.notify();
                });
                let moves = self.preview.read(cx).cut_layer_moves();
                cx.notify();
                format!(
                    "ok layer {index} ({moves} moves, {} mm)",
                    self.preview.read(cx).top_layer_z().unwrap_or(0.0)
                )
            }
            Command::LayerMode => {
                self.preview.update(cx, |preview, cx| {
                    preview.cycle_layer_mode();
                    cx.notify();
                });
                let mode = self.preview.read(cx).layer_mode();
                cx.notify();
                format!("ok {}", mode.label())
            }
            Command::Search(text) => {
                self.settings_open = true;
                self.settings.update(cx, |page, cx| {
                    page.search_for(&text, cx);
                });
                cx.notify();
                format!("ok search {text}")
            }
            Command::Preview => {
                self.settings_open = false;
                cx.notify();
                "ok preview".to_owned()
            }
            Command::Slice => {
                self.slice.update(cx, |slice, cx| slice.start(cx));
                "ok slicing".to_owned()
            }
            Command::SliceAll => {
                self.slice.update(cx, |slice, cx| slice.start_all(cx));
                format!(
                    "ok slicing {} plates",
                    self.document.read(cx).plates().len()
                )
            }
            Command::Cancel => {
                self.slice.update(cx, |slice, cx| slice.cancel(cx));
                "ok cancelled".to_owned()
            }
            Command::Wait(_) => {
                // Handled by the control loop, which can hold the answer without stopping the
                // window: polling here would freeze the very rendering the panel needs to
                // notice that its slice ended.
                "error wait is answered by the control loop".to_owned()
            }
            Command::Save(path) => {
                // The panel needs the app (it reads the plate for the plate's own name), and
                // an `update` closure has it; the shell's own borrows are what conflict.
                let slice = self.slice.downgrade();
                let written = slice
                    .update(cx, |slice, cx| slice.save_gcode_path(Path::new(&path), cx))
                    .map_err(|_| "the window is gone".to_owned())
                    .and_then(|result| result);
                match written {
                    Ok(path) => format!("ok wrote {}", path.display()),
                    Err(reason) => format!("error {reason}"),
                }
            }
            Command::SaveProject(path) => {
                match self.slice.update(cx, |slice, cx| {
                    slice.save_project_path(Path::new(&path), cx)
                }) {
                    Ok(path) => format!("ok wrote {}", path.display()),
                    Err(reason) => format!("error {reason}"),
                }
            }
            Command::Quit => {
                cx.quit();
                "ok quitting".to_owned()
            }
        }
    }

    /// The move tool's name, for the control channel.
    fn tool_move_name(&self) -> &'static str {
        if self.tool_move { "move" } else { "none" }
    }

    /// One line per fact about the window, for `state`.
    fn state_text(&self, cx: &App) -> String {
        let document = self.document.read(cx);
        let slice = self.slice.read(cx);
        let bed = document.bed();
        format!(
            "theme {}\nmachine {}\nprocess {}\nfilament {}\nprofile {}\nplates {}\nplate {}\nactive {}\nobjects {}\nselection {}\nbed {:.0}x{:.0}\nsettings {}\nlocation {}\ntool {}\ncard {}\nslice {}\noverrides {}\npreview {}",
            Theme::current(cx).scheme.label(),
            slice.machine_name(),
            slice.process_name(),
            slice.filament_name(),
            slice.profile_label(),
            document.plates().len(),
            document.plate_name(),
            document.active_plate_index() + 1,
            document.objects().len(),
            document
                .selected()
                .map(|object| object.name.clone())
                .unwrap_or_else(|| "none".to_owned()),
            bed.width_mm,
            bed.depth_mm,
            if self.settings_open { "open" } else { "closed" },
            self.settings.read(cx).location(),
            self.tool_move_name(),
            if self.preset_card_open {
                "open"
            } else {
                "closed"
            },
            slice.status_text(cx),
            slice.overrides().len(),
            self.preview
                .read(cx)
                .summary()
                .unwrap_or_else(|| "none".to_owned()),
        )
    }

    /// Arms or disarms the move tool: axis handles, the numeric card, and the accent.
    pub fn toggle_move_tool(&mut self, cx: &mut Context<Self>) {
        self.tool_move = !self.tool_move;
        let on = self.tool_move;
        self.viewport
            .update(cx, |viewport, cx| viewport.set_move_tool(on, cx));
        self.notice = Some(if on {
            "move tool: drag an axis handle, or drag the model".to_string()
        } else {
            "move tool off".to_string()
        });
        cx.notify();
    }

    /// Whether the move tool is armed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn move_tool(&self) -> bool {
        self.tool_move
    }

    /// Opens the preset dialog on one scope: the Qt application's gear behaviour.
    pub fn open_preset_editor(&mut self, kind: PresetKind, cx: &mut Context<Self>) {
        let location = kind.location().to_owned();
        match self.preset_editor.clone() {
            Some(page) => page.update(cx, |page, cx| page.as_compact(&location, cx)),
            None => {
                let slice = self.slice.clone();
                let page = cx.new(|cx| {
                    let mut page = SettingsPage::new(cx, slice);
                    page.as_compact(&location, cx);
                    page
                });
                self.preset_editor = Some(page);
            }
        }
        cx.notify();
    }

    /// Closes the preset dialog.
    pub fn close_preset_editor(&mut self, cx: &mut Context<Self>) {
        if self.preset_editor.take().is_some() {
            cx.notify();
        }
    }

    /// Whether the preset dialog is showing.
    pub fn preset_editor_open(&self) -> bool {
        self.preset_editor.is_some()
    }

    /// The dialog's frame: a header naming the scope and the preset, the editors, and the two
    /// actions that matter — save these numbers as a preset, or close.
    fn preset_dialog(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let Some(page) = self.preset_editor.clone() else {
            return div().into_any_element();
        };
        let slice = self.slice.read(cx);
        let location = page.read(cx).location().to_owned();
        let kind = PresetKind::from_location(&location).unwrap_or(PresetKind::Process);
        let name = slice.preset_name(kind).to_owned();
        div()
            .absolute()
            .left(px(0.0))
            .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
            .bottom(px(0.0))
            .right(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(900.0))
                    .h(px(680.0))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(Metrics::RADIUS_MEDIUM))
                    .bg(rgb(palette.surface_container))
                    .border_1()
                    .border_color(rgb(palette.edge_strong))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(Metrics::SPACING))
                            .px(px(Metrics::PANEL_PADDING))
                            .h(px(Metrics::HEADER_HEIGHT))
                            .border_b_1()
                            .border_color(rgb(palette.edge))
                            .child(
                                div()
                                    .text_size(px(TypeScale::SMALL))
                                    .text_color(rgb(palette.text))
                                    .child(format!("{} preset", kind.label())),
                            )
                            .child(
                                div()
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.primary))
                                    .child(name),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("preset-dialog-save-as")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(rgb(palette.primary))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.on_primary))
                                    .cursor_pointer()
                                    .child("Save as preset")
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, window, cx| {
                                            this.open_preset_card(kind, cx);
                                            this.preset_card
                                                .update(cx, |card, cx| card.focus(window, cx));
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("preset-dialog-close")
                                    .h(px(Metrics::CONTROL_HEIGHT))
                                    .px(px(Metrics::CONTROL_PADDING_X))
                                    .flex()
                                    .items_center()
                                    .rounded(px(Metrics::RADIUS_SMALL))
                                    .bg(rgb(palette.surface_high))
                                    .text_size(px(TypeScale::CAPTION))
                                    .text_color(rgb(palette.text))
                                    .cursor_pointer()
                                    .child("Close")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.close_preset_editor(cx);
                                    })),
                            ),
                    )
                    .child(div().flex_1().min_h(px(0.0)).child(page)),
            )
            .into_any_element()
    }

    /// Opens the save-as card for one scope.
    pub fn open_preset_card(&mut self, kind: PresetKind, cx: &mut Context<Self>) {
        self.preset_card.update(cx, |card, cx| card.open(kind, cx));
        self.preset_card_open = true;
        cx.notify();
    }

    /// Opens the save-as card for the scope the settings page is showing, which is where a
    /// person is when they decide to keep the numbers they just edited. Focus goes to the
    /// card, or the name field would take no keystroke until the window was clicked.
    pub fn save_preset_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let location = self.settings.read(cx).location().to_owned();
        match PresetKind::from_location(&location) {
            Some(kind) => {
                self.open_preset_card(kind, cx);
                self.preset_card
                    .update(cx, |card, cx| card.focus(window, cx));
            }
            None => {
                self.notice = Some(format!("'{location}' is not a preset scope"));
                cx.notify();
            }
        }
    }

    /// Whether the rename prompt is showing, for the tests that drive it.
    #[cfg(test)]
    pub fn name_prompt_open(&self) -> bool {
        self.name_prompt_open
    }

    /// Whether the save-as card is showing, for the tests that drive it.
    #[cfg(test)]
    pub fn preset_card_open(&self) -> bool {
        self.preset_card_open
    }

    /// Cycles the colour scheme and remembers it for the next run.
    ///
    /// The look is a global, so the whole window follows without threading a theme
    /// through every panel; `refresh_windows` redraws them all.
    pub fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let next = Theme::new(Theme::current(cx).scheme.next());
        eprintln!("nextlayer: theme {}", next.scheme.label());
        next.save();
        cx.set_global(next);
        cx.refresh_windows();
        cx.notify();
    }
}

/// A control channel's word for a preset list.
fn preset_kind(text: &str) -> Option<PresetKind> {
    match text {
        "machine" | "printer" => Some(PresetKind::Machine),
        "process" | "print" => Some(PresetKind::Process),
        "filament" | "material" => Some(PresetKind::Filament),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestApp;
    use std::path::Path;

    /// Three vertices: enough for an object to exist, not enough to draw anything worth
    /// looking at. The test is about the plate list, not the picture.
    fn cube_mesh() -> nextlayer_core::ModelMesh {
        nextlayer_core::ModelMesh {
            positions: vec![[0.0; 3]; 3],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            min_mm: [0.0; 3],
            max_mm: [10.0; 3],
        }
    }

    fn open_shell() -> (TestApp, gpui::TestAppWindow<Shell>) {
        let mut app = TestApp::new();
        let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        (app, window)
    }

    #[test]
    fn a_chevron_menu_offers_what_this_application_can_actually_do() {
        // The chevrons used to be painted and do nothing. Each menu is Qt's list with the
        // entries it cannot honour switched off and explained, so a screenshot of the menu is
        // a true statement about the application rather than a plan.
        let with_a_plate = split_entries(SplitMenu::Slice, 1, true, false, false, false);
        assert_eq!(with_a_plate[0].0, "slice-plate");
        assert!(
            with_a_plate[0].3,
            "a plate with a model on it can be sliced"
        );
        assert_eq!(with_a_plate[1].1, "Slice all plates");
        assert!(
            !with_a_plate[1].3,
            "one plate means nothing to slice all of"
        );
        assert_eq!(with_a_plate[1].2, "only one plate");

        let empty_plate = split_entries(SplitMenu::Slice, 1, false, false, false, false);
        assert!(!empty_plate[0].3, "an empty plate cannot be sliced");

        let running = split_entries(SplitMenu::Slice, 1, true, true, false, false);
        assert!(!running[0].3, "no second slice while one is running");

        // Two plates are real, and so is the batch (D79): the row is live and says what it
        // will do in the three words the hint has room for.
        let two_plates = split_entries(SplitMenu::Slice, 2, true, false, false, false);
        assert!(two_plates[1].3, "two plates can be sliced in one run");
        assert_eq!(two_plates[1].2, "every plate");
        let running_batch = split_entries(SplitMenu::Slice, 2, true, true, false, false);
        assert!(!running_batch[1].3, "no second batch while one is running");

        let no_result = split_entries(SplitMenu::Export, 2, true, false, false, false);
        assert!(!no_result[0].3, "there is nothing to export before a slice");
        assert!(!no_result[1].3, "no printer host yet");
        assert_eq!(no_result[1].2, "no printer host yet");

        let sliced = split_entries(SplitMenu::Export, 2, true, false, true, false);
        assert!(sliced[0].3);

        // The plate options are Qt's five, in Qt's order, then this application's three
        // (D81). The rules are drawn as rows with an empty label, which is how a separator
        // is spelled in a menu whose entries are a flat list.
        let plate = split_entries(SplitMenu::Plate, 1, true, false, false, false);
        let labels: Vec<&str> = plate.iter().map(|row| row.1).collect();
        assert_eq!(
            labels[..4],
            [
                "Rename plate…",
                "Duplicate plate",
                "Lock plate",
                "Clear the plate"
            ],
            "Qt's order: {labels:?}"
        );
        assert_eq!(labels[5], "Delete plate");
        assert_eq!(labels[7], "Drop to bed");
        assert_eq!(labels[9], "Add plate…");
        assert!(!plate[5].3, "one plate cannot be deleted");
        assert_eq!(plate[5].2, "only one plate");
        assert!(plate[9].3, "adding a plate is built");
        assert_eq!(plate[9].2, "same bed");

        // A locked plate: the label flips to `Unlock`, and every edit row goes dead while
        // the two that read the plate stay live.
        let locked = split_entries(SplitMenu::Plate, 2, true, false, false, true);
        assert_eq!(locked[2].1, "Unlock plate");
        assert!(locked[2].3, "the lock itself can always be changed");
        assert!(!locked[3].3, "a locked plate cannot be cleared");
        assert!(!locked[5].3, "a locked plate cannot be deleted");
        assert!(!locked[7].3, "a locked plate's objects cannot be dropped");
        assert!(!locked[8].3, "or arranged");

        let empty = split_entries(SplitMenu::Plate, 2, false, false, false, false);
        assert!(!empty[7].3, "an empty plate has nothing to drop");
        assert!(
            empty[9].3,
            "an empty document can still take a second plate"
        );
    }

    #[test]
    fn the_layer_slider_s_arms_line_up_with_their_labels() {
        // Qt's `LayerSlider` geometry: a knob of 19 in a track padded by 16 at each end. The
        // top handle sits at the padding, the bottom one a knob-and-padding short of the
        // track's height, and a press reads back as the layer under it.
        let height = 400.0;
        let top = Shell::handle_top(height, 1.0);
        let bottom = Shell::handle_top(height, 0.0);
        assert!(
            (top - Shell::SLIDER_PAD).abs() < 1e-3,
            "top handle at {top}"
        );
        assert!(bottom > top, "the bottom handle is below the top one");
        assert!(
            (bottom - (height - Shell::SLIDER_PAD - Shell::SLIDER_KNOB)).abs() < 1e-3,
            "bottom handle at {bottom}"
        );

        let top_layer = 160;
        assert_eq!(Shell::layer_at(top, height, top_layer), top_layer);
        assert_eq!(Shell::layer_at(bottom, height, top_layer), 0);
        assert_eq!(
            Shell::layer_at((top + bottom) / 2.0, height, top_layer),
            80,
            "halfway down the track is halfway up the print"
        );
        // Out of bounds clamps rather than wrapping, because a drag can leave the box.
        assert_eq!(Shell::layer_at(-50.0, height, top_layer), top_layer);
        assert_eq!(Shell::layer_at(height + 50.0, height, top_layer), 0);

        // A press near a handle moves that handle.
        assert_eq!(
            Shell::handle_at(top + 2.0, height, 0, top_layer),
            SliderHandle::Upper
        );
        assert_eq!(
            Shell::handle_at(bottom - 2.0, height, 0, top_layer),
            SliderHandle::Lower
        );

        assert_eq!(Shell::progress_pair(0, 160, 160), (1.0, 0.0));
        assert_eq!(
            Shell::progress_pair(0, 0, 0),
            (0.0, 0.0),
            "a one-layer toolpath must not divide by zero"
        );
    }

    #[test]
    fn the_moves_slider_s_arms_line_up_with_the_label() {
        // Qt's `MovesSlider`: a horizontal track whose handles stop half a knob short at each
        // end, the label reading the move indices inside the cut layer.
        let width = 400.0;
        let left = Shell::moves_x(width, 0.0);
        let right = Shell::moves_x(width, 1.0);
        assert!(
            (left - Shell::SLIDER_KNOB / 2.0).abs() < 1e-3,
            "left at {left}"
        );
        assert!(
            (right - (width - Shell::SLIDER_KNOB / 2.0)).abs() < 1e-3,
            "right at {right}"
        );

        let top_move = 554;
        assert_eq!(Shell::move_at(left, width, top_move), 0);
        assert_eq!(Shell::move_at(right, width, top_move), top_move);
        assert_eq!(
            Shell::move_at((left + right) / 2.0, width, top_move),
            277,
            "halfway across is halfway through the layer"
        );
        assert_eq!(
            Shell::move_at(-20.0, width, top_move),
            0,
            "clamped, not wrapped"
        );
        assert_eq!(Shell::move_at(width + 20.0, width, top_move), top_move);

        assert_eq!(
            Shell::moves_handle_at(right - 2.0, width, 0, top_move),
            SliderHandle::Upper
        );
        assert_eq!(
            Shell::moves_handle_at(left + 2.0, width, 0, top_move),
            SliderHandle::Lower
        );
    }

    #[test]
    fn a_legend_row_reads_as_qt_prints_it() {
        // `PreviewLegend.qml`'s own formatting: no spaces in a clock, `273mm` under a metre,
        // `818mg` under a gram. The columns are narrow and a stray space pushes the
        // percentage into the usage cell.
        assert_eq!(Shell::clock(0.0), "0s");
        assert_eq!(Shell::clock(7.4), "7s");
        assert_eq!(Shell::clock(44.0 * 60.0 + 12.0), "44m12s");
        assert_eq!(Shell::clock(3.0 * 3600.0 + 25.0 * 60.0), "3h25m");
        assert_eq!(Shell::legend_length(273.4), "273mm");
        assert_eq!(Shell::legend_length(1240.0), "1.24m");
        assert_eq!(Shell::legend_mass(0.818), "818mg");
        assert_eq!(Shell::legend_mass(1.24), "1.24g");
    }

    #[test]
    fn the_footer_is_present_and_empty_and_the_toast_only_says_what_just_happened() {
        // Stage 9b: Qt has a 64 px footer in every mode, empty before the first slice. The
        // toast is for transient messages, and the cost line belongs to the footer — showing
        // it in both places is the duplication this stage removes.
        let (_app, mut window) = open_shell();
        window.read(|shell, cx| {
            let (line, error) = shell.slice.read(cx).footer_line(cx);
            assert!(
                line.is_empty(),
                "the footer speaks before the first slice: {line}"
            );
            assert!(!error);
            assert!(shell.toast_text().is_none(), "the toast starts empty");
            assert_eq!(Metrics::FOOTER_HEIGHT, 64.0, "Metrics.footerHeight");
        });

        window.update(|shell, _window, cx| {
            shell.notice = Some("added plate 2".to_string());
            cx.notify();
        });
        window.draw();
        window.read(|shell, _| {
            assert_eq!(shell.toast_text().as_deref(), Some("added plate 2"));
        });
    }

    #[test]
    fn the_plate_list_lists_every_plate_and_marks_the_active_one() {
        // The selector opens Qt's plate list: one row per plate, the active one ticked and
        // saying so, then the options row under a rule. Built from the document, so the list
        // cannot disagree with what the window is working on.
        let mut document = Document::new();
        document.add_plate();
        document.add_plate();
        document.set_active_plate(document.plates()[1].id());

        let rows = plate_list_rows(&document);
        assert_eq!(rows.len(), 4, "three plates and the options row");
        assert_eq!(rows[0].label, "Plate 1");
        assert_eq!(rows[0].hint, "", "only the active plate says so");
        assert!(!rows[0].active);
        assert_eq!(rows[1].label, "Plate 2");
        assert_eq!(rows[1].hint, "active");
        assert!(rows[1].active);
        assert_eq!(rows[2].label, "Plate 3");
        assert!(!rows[2].active);
        assert_eq!(rows[3].label, "Plate options…");
        assert_eq!(rows[3].plate, None);
        assert!(rows[3].separator, "the options row sits under a rule");
        assert_eq!(rows[0].plate, Some(PlateId::FIRST));
    }

    #[test]
    fn adding_a_plate_switches_to_it_and_choosing_a_plate_switches_back() {
        // Qt's `addPlate()` adds and switches, and the list switches on a press. Both go
        // through the same two document calls, so this is what a click on either does.
        let (_app, mut window) = open_shell();
        let (first, second) = window.update(|shell, _window, cx| {
            let first = shell.document.read(cx).plate_id();
            let second = shell.add_plate(cx);
            (first, second)
        });
        window.read(|shell, cx| {
            let document = shell.document.read(cx);
            assert_eq!(document.plates().len(), 2);
            assert_eq!(
                document.plate_id(),
                second,
                "adding switches to the new plate"
            );
            assert_eq!(document.plate_name(), "Plate 2");
        });

        let switched = window.update(|shell, _window, cx| shell.select_plate(first, cx));
        assert!(switched);
        window.read(|shell, cx| assert_eq!(shell.document.read(cx).plate_id(), first));
    }

    #[test]
    fn the_plate_options_rename_duplicate_lock_and_delete() {
        // Qt's `plateMenuEntries` against a real document: a rename keeps the plate, a lock
        // makes it read-only, a duplicate is a new plate with copies of its objects, and a
        // delete refuses the last plate (D81).
        let (_app, mut window) = open_shell();
        let first = window.read(|shell, cx| shell.document.read(cx).plate_id());

        // Rename: what the prompt's accept does.
        let renamed = window.update(|shell, _window, cx| {
            shell.document.update(cx, |document, _| {
                document.rename_plate(first, "Voron intake")
            })
        });
        assert!(renamed, "the rename must land");
        window.read(|shell, cx| assert_eq!(shell.document.read(cx).plate_name(), "Voron intake"));

        // Lock: read-only means every object edit refuses, and the plate still switches.
        window.update(|shell, _window, cx| {
            shell
                .document
                .update(cx, |document, _| document.set_plate_locked(first, true));
            let id = shell.document.update(cx, |document, _| {
                document.add("cube", nextlayer_core::ModelMesh::default())
            });
            assert_eq!(id.get(), 0, "a locked plate refused an object");
        });
        window.read(|shell, cx| {
            let document = shell.document.read(cx);
            assert!(document.plate_locked(first), "the lock did not stick");
            assert_eq!(document.objects().len(), 0);
        });

        // Unlock, add an object, then duplicate: the copy is a new plate with copies.
        window.update(|shell, _window, cx| {
            shell
                .document
                .update(cx, |document, _| document.set_plate_locked(first, false));
            shell
                .document
                .update(cx, |document, _| document.add("cube", cube_mesh()));
        });
        let second = window.update(|shell, _window, cx| {
            shell
                .document
                .update(cx, |document, _| document.duplicate_plate(first))
                .expect("the plate should duplicate")
        });
        window.read(|shell, cx| {
            let document = shell.document.read(cx);
            assert_eq!(document.plates().len(), 2);
            assert_eq!(
                document.plate_id(),
                second,
                "duplicating switches to the copy, as Qt does"
            );
            assert_eq!(document.objects().len(), 1, "the copy has the object");
            assert_ne!(
                document.objects()[0].id.get(),
                document.plate(first).unwrap().objects()[0].id.get(),
                "the copy's object is a new object"
            );
        });

        // Delete refuses the last plate and a locked one, and removes a plain one.
        window.update(|shell, _window, cx| {
            let removed = shell
                .document
                .update(cx, |document, _| document.remove_plate(second));
            assert!(removed);
            let refused = shell
                .document
                .update(cx, |document, _| document.remove_plate(first));
            assert!(!refused, "the last plate cannot be deleted");
        });
        window.read(|shell, cx| {
            let document = shell.document.read(cx);
            assert_eq!(document.plates().len(), 1);
            assert_eq!(document.plate_name(), "Voron intake");
        });
    }

    #[test]
    fn the_buttons_lying_on_a_plate_act_on_that_plate() {
        // D83: the chrome on a plate is Qt's six buttons, and each one is about the plate it
        // is drawn on rather than about whatever happens to be active.
        let (_app, mut window) = open_shell();
        let second = window.update(|shell, _window, cx| shell.add_plate(cx));
        let first = window.read(|shell, cx| shell.document.read(cx).plates()[0].id());

        // Lock acts on its own plate and does not switch: the plate stays read-only.
        window.update(|shell, _window, cx| shell.plate_action(second, PlateAction::Lock, cx));
        window.read(|shell, cx| {
            let document = shell.document.read(cx);
            assert!(document.plate_locked(second), "the lock did not land");
            assert_eq!(
                document.plate_id(),
                second,
                "locking does not switch plates"
            );
        });

        // Locked: delete refuses and says so.
        window.update(|shell, _window, cx| shell.plate_action(second, PlateAction::Delete, cx));
        window.read(|shell, cx| {
            assert_eq!(shell.document.read(cx).plates().len(), 2);
            assert!(
                shell.toast_text().unwrap_or_default().contains("locked"),
                "the refusal says why: {:?}",
                shell.toast_text()
            );
        });

        // Unlocked, delete removes it and the window lands on the plate that is left.
        window.update(|shell, _window, cx| {
            shell.plate_action(second, PlateAction::Lock, cx);
            shell.plate_action(second, PlateAction::Delete, cx);
        });
        window.read(|shell, cx| {
            let document = shell.document.read(cx);
            assert_eq!(document.plates().len(), 1);
            assert_eq!(document.plate_id(), first, "the survivor is active");
        });

        // Add is live even with one plate, and it switches to the new one.
        window.update(|shell, _window, cx| shell.plate_action(first, PlateAction::Add, cx));
        window.read(|shell, cx| {
            let document = shell.document.read(cx);
            assert_eq!(document.plates().len(), 2);
            assert_ne!(
                document.plate_id(),
                first,
                "add switches, as the menu row does"
            );
        });
    }

    #[test]
    fn the_rename_prompt_renames_the_plate_it_was_opened_for() {
        // The whole path, because it crosses three owners: the shell opens the prompt, the
        // prompt emits, the shell's subscription renames. A prompt that edited the document
        // itself would need a cancel path that could fail.
        let (_app, mut window) = open_shell();
        let plate = window.read(|shell, cx| shell.document.read(cx).plate_id());
        window.update(|shell, _window, cx| shell.open_rename_prompt(cx));
        window.read(|shell, cx| {
            assert!(shell.name_prompt_open());
            let text = shell.name_prompt.read(cx).text().to_owned();
            assert_eq!(text, "Plate 1", "the prompt is pre-filled with the name");
        });
        window.update(|shell, _window, cx| {
            shell.name_prompt.update(cx, |prompt, cx| {
                prompt.type_text("Voron intake", cx);
                prompt.accept(cx);
            });
        });
        window.read(|shell, cx| {
            assert!(!shell.name_prompt_open(), "accepting closes the prompt");
            assert_eq!(shell.document.read(cx).plate_name(), "Voron intake");
            assert_eq!(shell.document.read(cx).plate_id(), plate, "same plate");
        });
    }

    #[test]
    fn the_chevrons_report_where_they_are_so_their_menus_can_land_under_them() {
        // A menu is anchored to the bounds the chevron reports from its own canvas. Without
        // that report the popup draws nothing at all, which looks exactly like a chevron that
        // does nothing -- so the plumbing is checked, not just the entries.
        let (_app, mut window) = open_shell();
        window.draw();
        let (slice_anchor, export_anchor) = window.read(|shell, _| {
            (
                shell.slice_anchor_menu.get(),
                shell.export_anchor_menu.get(),
            )
        });
        let slice_anchor = slice_anchor.expect("the slice chevron painted no canvas");
        let export_anchor = export_anchor.expect("the export chevron painted no canvas");
        assert!(
            slice_anchor.left() < export_anchor.left(),
            "each menu must anchor to its own chevron: slice {slice_anchor:?}, export {export_anchor:?}"
        );
        // And an open menu draws without panicking while it has an anchor.
        window.update(|shell, _window, cx| {
            shell.split_menu = Some(SplitMenu::Slice);
            cx.notify();
        });
        window.draw();
        window.update(|shell, _window, cx| {
            shell.split_menu = Some(SplitMenu::Export);
            cx.notify();
        });
        window.draw();
    }

    #[test]
    fn a_chevron_opens_its_menu_and_the_same_chevron_shuts_it() {
        // Two menus anchored at once would draw over each other; pressing the chevron that
        // opened one is how it is expected to close.
        assert_eq!(
            chevron_pressed(None, SplitMenu::Slice),
            Some(SplitMenu::Slice)
        );
        assert_eq!(
            chevron_pressed(Some(SplitMenu::Slice), SplitMenu::Slice),
            None
        );
        assert_eq!(
            chevron_pressed(Some(SplitMenu::Slice), SplitMenu::Export),
            Some(SplitMenu::Export),
            "the other chevron swaps the open menu rather than leaving both"
        );
    }

    fn project_fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/plate-overrides.3mf")
    }

    #[test]
    fn opening_a_path_loads_it_and_says_where_it_came_from() {
        let (_app, mut window) = open_shell();
        let result = window.update(|shell, _window, cx| shell.open_path(project_fixture(), cx));
        result.expect("the project should open");

        let (objects, notice) = window.read(|shell, cx| {
            (
                shell.document.read(cx).objects().len(),
                shell.notice.clone(),
            )
        });
        assert!(objects > 1, "only {objects} object(s) opened");
        assert!(
            notice.unwrap_or_default().contains("plate-overrides.3mf"),
            "the status line does not name the file"
        );
    }

    #[test]
    fn the_settings_page_types_into_the_profile_that_slices() {
        // The whole chain, in one test: a click on a row, characters on the keyboard, and
        // the profile the slice panel will use. If focus or the key routing is wrong this
        // fails, and no other test would notice.
        let (_app, mut window) = open_shell();
        // The sidebar is part of the workspace, so there is nothing to open.
        let before = window.read(|shell, cx| shell.slice.read(cx).profile_label());
        assert!(
            !before.starts_with("no profile"),
            "the demo bundle did not resolve: {before}"
        );

        window.update(|shell, window, cx| {
            shell.settings.update(cx, |page, cx| {
                page.focus(window, cx);
                page.begin_edit("layer_height", cx);
                page.set_editing_text("");
            });
        });
        window.simulate_input("0.31");
        window.read(|shell, cx| {
            let page = shell.settings.read(cx);
            assert_eq!(
                page.editing_text(),
                Some("0.31"),
                "the characters did not reach the field"
            );
        });
        window.simulate_keystroke("enter");

        let after = window.read(|shell, cx| shell.slice.read(cx).profile_label());
        assert_ne!(before, after, "typing did not reach the profile");
        assert!(after.contains("0.31"), "the profile says: {after}");
    }

    #[test]
    fn command_line_settings_reach_the_profile_before_the_first_frame() {
        // `--set` must take the same path the page's editors take, and it must have
        // happened by the time the window is drawn, or a scripted run slices with values
        // nobody asked for.
        let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let mut app = TestApp::new();
        let mut window = app.open_window(move |_, cx| {
            Shell::with_library(Some(library), cx, None, false).with_overrides(vec![
                ("layer_height".to_owned(), "0.3".to_owned()),
                // The OrcaSlicer spelling of a setting the surface calls `perimeters`.
                ("wall_loops".to_owned(), "4".to_owned()),
            ])
        });
        window.draw();
        window.read(|shell, cx| {
            let slice = shell.slice.read(cx);
            assert_eq!(
                slice.overrides().len(),
                2,
                "both settings should have been applied: {:?}",
                slice.overrides().entries().collect::<Vec<_>>()
            );
            assert!(slice.profile_label().contains("0.30 mm"));
        });
    }

    #[test]
    fn slice_on_start_runs_after_the_command_line_settings() {
        // Found by running it: `--slice --set …` applied the setting *after* the job had
        // started, and applying a setting cancels a running job, so the run sliced nothing
        // and waited two and a half minutes for a result it had thrown away.
        let mut app = TestApp::new();
        let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let mut window = app.open_window(move |_, cx| {
            Shell::with_library(Some(library), cx, None, false)
                .with_overrides(vec![("layer_height".to_owned(), "0.3".to_owned())])
        });
        // The model first, then the slice, the way the flags ask for it: a launch with
        // `--slice --set … file` has to have both by the time the window is drawn.
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/models/cone.stl");
        window
            .update(|shell, _window, cx| shell.open_path(model, cx))
            .expect("the cone fixture should open");
        window.update(|shell, _window, cx| shell.start_pending_slice(cx));
        window.draw();
        window.read(|shell, cx| {
            let slice = shell.slice.read(cx);
            assert_eq!(slice.overrides().len(), 1, "the setting was not applied");
            assert!(
                slice.is_running(),
                "the slice never started: {}",
                slice.status_text(cx)
            );
        });
    }

    #[test]
    fn the_control_channel_answers_what_it_was_asked() {
        // The commands are the interface a script uses, so they are tested as one: state
        // names the library's own preset, a setting is set and reported, and a name the
        // library does not have is refused with a reason rather than an "ok".
        let (_app, mut window) = open_shell();
        let state = window.update(|shell, _window, cx| shell.execute(Command::State, cx));
        assert!(
            state.contains("machine Demo Klipper 220"),
            "state was:\n{state}"
        );
        assert!(state.contains("objects 0"));
        assert!(state.contains("tool none"));

        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(
                    Command::Preset {
                        kind: "machine".to_owned(),
                        name: "No Such Printer".to_owned()
                    },
                    cx
                ),
                "error 'No Such Printer' is not one of the printer presets"
            );
            assert_eq!(
                shell.execute(
                    Command::Set {
                        name: "layer_height".to_owned(),
                        value: "0.3".to_owned()
                    },
                    cx
                ),
                "ok layer_height=0.3"
            );
            assert_eq!(shell.execute(Command::Overrides, cx), "layer_height=0.3");
            assert!(
                shell
                    .execute(
                        Command::Set {
                            name: "layer_height".to_owned(),
                            value: "thick".to_owned()
                        },
                        cx
                    )
                    .starts_with("error ")
            );
            assert!(
                shell.slice.read(cx).profile_label().contains("0.30 mm"),
                "the profile did not follow the setting"
            );
            assert_eq!(
                shell.execute(Command::Theme, cx).split_whitespace().count(),
                2
            );
            assert!(shell.execute(Command::Help, cx).contains("slice"));
        });
    }

    #[test]
    fn saving_a_preset_through_the_control_channel() {
        // The cockpit is how this is verified without a pointer: a setting, a save, and the
        // answer naming the file, with the panel now slicing from the preset it wrote.
        let dir = crate::slice_panel::scratch_store("shell-preset-save");
        let mut app = TestApp::new();
        let library = dir.clone();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(
                    Command::Set {
                        name: "layer_height".to_owned(),
                        value: "0.26".to_owned()
                    },
                    cx
                ),
                "ok layer_height=0.26"
            );
            let answer = shell.execute(
                Command::PresetSave {
                    kind: "process".to_owned(),
                    name: "Test 0.26".to_owned(),
                },
                cx,
            );
            assert!(answer.starts_with("ok saved "), "answer was: {answer}");
            assert!(
                answer.contains(nextlayer_hfw::library::OWN_DIR),
                "the answer should name this application's own directory: {answer}"
            );
            assert_eq!(
                shell
                    .slice
                    .read(cx)
                    .preset_name(crate::slice_panel::PresetKind::Process),
                "Test 0.26"
            );
            // A scope name that means nothing is refused before anything is written.
            let refused = shell.execute(
                Command::PresetSave {
                    kind: "nonsense".to_owned(),
                    name: "X".to_owned(),
                },
                cx,
            );
            assert!(refused.starts_with("error "), "{refused}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_save_as_card_opens_on_a_scope_and_closes_when_it_saves() {
        let dir = crate::slice_panel::scratch_store("shell-card");
        let mut app = TestApp::new();
        let library = dir.clone();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        window.update(|shell, _window, cx| {
            assert!(!shell.preset_card_open());
            assert_eq!(
                shell.execute(Command::PresetCard("process".to_owned()), cx),
                "ok card open for process"
            );
            assert!(shell.preset_card_open());
            // A scope that is not a preset is refused rather than opening an empty card.
            assert!(
                shell
                    .execute(Command::PresetCard("engine".to_owned()), cx)
                    .starts_with("error ")
            );
            // `state` reports the card, so a script can wait for it.
            assert!(
                shell.execute(Command::State, cx).contains("card open"),
                "state should say the card is open"
            );
        });
        // Saving *through the card* closes it and reports the file: the event, not the
        // command, is what a click on Save produces. `emit` is queued, so the window's
        // reaction lands after this update, which is why the assertions are in the next one.
        window.update(|shell, _window, cx| {
            shell
                .preset_card
                .update(cx, |card, cx| card.save(cx))
                .expect("the card should save the scope it was opened on");
        });
        window.update(|shell, _window, _cx| {
            assert!(
                !shell.preset_card_open(),
                "the card stayed open after saving"
            );
            let notice = shell.notice.clone().unwrap_or_default();
            assert!(notice.contains("saved"), "the window said: {notice}");
        });
        // The card's own close is driven by its event; what is checked here is the panel side:
        // the preset it wrote is the one in force.
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell
                    .slice
                    .read(cx)
                    .preset_name(crate::slice_panel::PresetKind::Process),
                "Test 0.2 (mine)",
                "the panel should be slicing from the preset the card wrote"
            );
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_move_tool_is_what_arms_the_handles() {
        // What the Qt application does and this version got wrong: a selection is a tint, and
        // the axis handles belong to the move tool. Arming it is a rail button, so the
        // document is untouched by arming and disarming.
        let (_app, mut window) = open_shell();
        assert!(!window.read(|shell, _| shell.move_tool()));
        assert!(!window.read(|shell, cx| shell.viewport.read(cx).move_tool()));
        window.update(|shell, _window, cx| shell.toggle_move_tool(cx));
        assert!(window.read(|shell, cx| shell.viewport.read(cx).move_tool()));
        window.update(|shell, _window, cx| shell.toggle_move_tool(cx));
        assert!(!window.read(|shell, cx| shell.viewport.read(cx).move_tool()));
    }

    #[test]
    fn opening_something_broken_reports_it_and_keeps_the_plate() {
        let (_app, mut window) = open_shell();
        let error = window
            .update(|shell, _window, cx| shell.open_path(PathBuf::from("/nope/missing.stl"), cx))
            .expect_err("a missing file must fail");
        window.read(|shell, cx| {
            assert!(
                shell.document.read(cx).objects().is_empty(),
                "the plate changed"
            );
            assert_eq!(shell.notice.as_deref(), Some(error.as_str()));
        });
    }
}

#[cfg(test)]
mod perf_probe {
    use super::*;
    use gpui::TestApp;
    use std::time::Instant;

    #[test]
    #[ignore = "timing probe, run by hand"]
    fn sidebar_repaint_cost() {
        let mut app = TestApp::new();
        let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/bundle");
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        for (label, open) in [("sidebar on", true), ("sidebar off", false)] {
            window.update(|shell, _window, _cx| shell.settings_open = open);
            window.draw();
            let start = Instant::now();
            for _ in 0..20 {
                window.draw();
            }
            eprintln!(
                "{label}: {:.2} ms/frame",
                start.elapsed().as_secs_f64() * 1000.0 / 20.0
            );
        }
    }
}
