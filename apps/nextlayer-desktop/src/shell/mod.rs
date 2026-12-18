// SPDX-License-Identifier: AGPL-3.0-or-later
//! The application shell: header, side panels, 3D viewport, status bar.
//!
//! The shell owns the `Document` entity and hands it to the viewport and the
//! transform panel. Both observe it, so a command from either one updates the
//! other without the shell passing messages around.
//!
//! This file keeps the state and the behaviour — the struct, how it is built, the
//! slice-panel and control wiring, the preview sliders and `execute` — and the
//! drawing of each region lives in the module named after it. The split mirrors
//! the Qt application's `views/` and `components/` (WP-02).

mod catalogue;
mod close_guard;
mod device;
mod footer;
mod header;
mod home;
mod menus;
mod object_drawer;
mod object_settings;
mod paint;
mod plate_toolbar;
mod preferences;
mod preset_diff;
mod preset_files;
mod preset_machine;
mod preview_chrome;
mod shortcuts;
mod sidebar;
mod text_dialog;
mod tool_rail;
mod upload;

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathPromptOptions,
    Pixels, Point, Render, StatefulInteractiveElement, Styled, StyledImage, Subscription, Window,
    div, prelude::FluentBuilder, px, relative, rgb,
};

use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

use nextlayer_core::paint::{Brush, BrushShape, PaintChannel, PaintMode};
use nextlayer_core::{Document, LegendValue, ObjectId, PlateId};
use nextlayer_viewport::{Projection, ViewPreset};

use crate::control::{Command, ControlServer};
use crate::icons;
use crate::keymap::{self, Action};
use crate::name_prompt::{NamePrompt, NamePromptEvent};
use crate::preset_card::{PresetCard, PresetCardEvent};
use crate::preview::{LayerMode, ToolpathState};
use crate::settings_page::SettingsPage;
use crate::slice_panel::{PanelEvent, PresetKind, SlicePanel};
use crate::text_dialog::TextDialog;
use crate::transform_panel::{Tool, TransformPanel};
use crate::viewport_view::{PlateAction, ViewportEvent, ViewportView};
use upload::UploadJob;

use menus::{SplitMenu, chevron_pressed};
use plate_toolbar::plate_list_rows;

/// The window's own controls that carry a hint, by the element id they are drawn with: the camera
/// card (D94) and the tool rail. The plate's furniture is the viewport's and is named by its icon.
const WINDOW_TIPS: [&str; 12] = [
    "view-iso",
    "view-top",
    "view-front",
    "view-left",
    "view-right",
    "view-reset",
    "view-fit",
    "view-projection",
    // Qt's four transform tools, the whole of the rail (D181).
    "rail-move",
    "rail-rotate",
    "rail-scale",
    "rail-face",
];

/// Which of the layer slider's two handles a press is moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SliderHandle {
    /// The cut: everything below it is drawn up to this layer.
    Upper,
    /// The bottom of the range: everything below it is hidden.
    Lower,
}

/// A list the page opened over itself — a `<select>`'s options, a date picker — as the screen
/// draws it: the picture, and where it sits in the page's own pixel coordinates (D161).
type PagePopup = (std::sync::Arc<gpui::RenderImage>, ((i32, i32), (u32, u32)));

/// The window's GPU device and queue, taken from GPUI once the window exists.
///
/// Needed because the page is uploaded into a texture of this screen's own rather than handed to
/// GPUI as an image: see [`PageTexture`] and D169.
type PageGpu = (gpui_ce_wgpu::wgpu::Device, gpui_ce_wgpu::wgpu::Queue);

/// The page's pixels, as one texture the screen owns.
///
/// A browser page is a video, not a picture: writing it into a texture of its own costs one upload,
/// where handing GPUI a new `RenderImage` for every frame made it pack and upload the whole 6.7 MB
/// again into its atlas — measured at ~600 ms per frame, which is a window that appears frozen
/// (D169).
#[derive(Clone)]
struct PageTexture {
    texture: gpui_ce_wgpu::wgpu::Texture,
    size: (u32, u32),
}

/// The page's zoom as a usable factor: a stored zero or a nonsense value is 1.0.
fn page_zoom_now(zoom: &f32) -> f32 {
    if zoom.is_finite() && *zoom > 0.0 {
        *zoom
    } else {
        1.0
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
    /// Where each popup has been dragged and how far it has been resized (D196).
    pub(super) floating: crate::floating::Floating,
    /// Whether the `File` menu is open, and where the button that opens it sits.
    file_menu: bool,
    /// Whether the shortcuts window is open (`?`), which is drawn from the one key table
    /// (`keymap::SHORTCUTS`) the key handler also reads (D88).
    shortcuts_open: bool,
    /// Whether the Preferences card is up (File ▸ Preferences…, D184).
    preferences_open: bool,
    preferences_needs_focus: bool,
    preferences_release_focus: bool,
    preferences_focus: gpui::FocusHandle,
    preferences_scroll: gpui::ScrollHandle,
    preferences_bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    preferences_grip_hover: bool,
    /// The last import result shown in the dialog's status line.
    preferences_import: Option<String>,
    /// Which Preferences slider is being dragged.
    preference_drag: Option<preferences::SliderId>,
    preference_fov_track: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    preference_status_track: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    preference_units_combo: crate::controls::ComboBox,
    preference_units_focus: gpui::FocusHandle,
    preference_units_needs_focus: bool,
    preference_units_release_focus: bool,
    /// Whether the About card is up (File ▸ About NextLayer).
    about_open: bool,
    /// Whether the close guard is up — Qt's `closeGuardOpen`, the "Save this plate before
    /// closing?" card — and whether it has been given the keyboard yet. `render` is the only
    /// place with a `Window`, so opening it anywhere else sets the flag (D96).
    close_guard_open: bool,
    close_guard_needs_focus: bool,
    /// Set once the guard's answer is "let it close", so a second close request in flight does
    /// not ask the same question twice.
    close_allowed: bool,
    /// Set when "Save and close" had to open a file dialog: the window closes on the frame the
    /// document stops being modified, which is exactly what a completed save does (D96).
    close_when_saved: bool,
    /// Set by the control channel's `close-guard save`: the save dialog needs a `Window`, and
    /// `render` is the only place that has one.
    close_guard_wants_save: bool,
    /// The question is answered and the window is to go: `render` removes it. That is the path a
    /// real close takes, and it is the one that drops the shell — and with it the control
    /// server, whose socket would otherwise outlive the window (D96).
    close_now: bool,
    close_guard_focus: gpui::FocusHandle,
    /// `on_window_should_close` is installed once per window.
    close_guard_hooked: bool,
    /// Whether the window still needs the keyboard, the way `name_prompt_needs_focus` works:
    /// `render` is the only place with a `Window`.
    shortcuts_needs_focus: bool,
    /// Set when it shuts, so the keyboard goes back to the viewport on the next frame.
    shortcuts_release_focus: bool,
    shortcuts_focus: gpui::FocusHandle,
    /// The object settings dialog takes the keyboard while it is up, so `Escape` closes it
    /// rather than reaching the viewport, where it would clear the selection (D99) — the same
    /// rule the shortcut list follows.
    object_settings_focus: gpui::FocusHandle,
    object_settings_needs_focus: bool,
    object_settings_release_focus: bool,
    /// The shortcut list's own scroll, so a window shorter than the table scrolls instead of
    /// hiding its last rows.
    shortcuts_scroll: gpui::ScrollHandle,
    file_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// Qt's `textPrompt`, opened by `Rename plate…` and by nothing else yet.
    name_prompt: Entity<NamePrompt>,
    name_prompt_open: bool,
    /// Whether the prompt still needs the keyboard. `render` is the only place with a
    /// `Window`, so opening it anywhere else sets this and the next frame focuses it.
    name_prompt_needs_focus: bool,
    _name_prompt_events: Subscription,
    /// Qt's `textDialog`, as state; `shell/text_dialog.rs` draws it. The rail's `text`
    /// tool and nothing else opens it (D200).
    text_dialog: TextDialog,
    text_dialog_open: bool,
    /// The dialog takes the keyboard the frame after it opens, for the same reason the
    /// rename prompt does: only `render` has a `Window`.
    text_dialog_needs_focus: bool,
    text_dialog_focus: gpui::FocusHandle,
    /// Which split button's menu is open, if any: the chevron beside `Slice plate` or
    /// `Export G-code`. Qt keeps the same two menus in the window overlay, because a menu at
    /// the top of the strip has to be drawn over everything rather than cropped by it.
    split_menu: Option<SplitMenu>,
    /// Where each chevron is, separately: one shared cell would anchor both menus to
    /// whichever chevron painted last, and the Slice menu would open under Export.
    slice_anchor_menu: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// `Printer's page ▾` is open, and the button it opens under (D171).
    page_menu: bool,
    page_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    export_anchor_menu: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    plate_anchor_menu: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// The armed tool. Only `move` exists so far, and it is what draws the axis handles and
    /// the numeric card: selecting an object is not a tool.
    /// The armed tool (D100): the transform card shows its numbers, and the viewport draws axis
    /// handles for `Move` only, which is Qt's rule — rotate and scale have no handles.
    tool: Tool,
    preview: Entity<ToolpathState>,
    /// The last thing a dialog had to say: an open failure, or where a file came from.
    ///
    /// Written through `say`, which is what clears it again: Qt's toast lives for six seconds
    /// and then goes (`main.qml:1035`), and a sentence with no reason to stay is not a status.
    notice: Option<String>,
    /// How many messages have been said, so an old message's timer cannot clear a new one.
    notice_serial: u64,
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
    /// Whether the preset dialog's Delete is one press from removing the file.
    ///
    /// Qt asks twice - `Delete` becomes `Confirm delete` - because the file leaves the disk
    /// and there is no undo (PresetEditorDialog.qml, `confirmingDelete`). A bool here, in the
    /// shell, because the dialog is redrawn from it and nothing else holds the press.
    preset_delete_confirm: bool,
    /// The preset dialog's always-visible name field (Qt's `nameField`): the copy name it
    /// starts with, and what Save as and Rename write (D211).
    preset_name: crate::text_field::TextField,
    preset_name_focus: gpui::FocusHandle,
    preset_name_focused: bool,
    /// The preset dialog's row-2 `Preset` combo box (Qt's `PresetEditorDialog.qml`): the same
    /// choices the sidebar's row and preset list offer, searchable, switching the scope's preset.
    preset_combo: crate::controls::ComboBox,
    preset_combo_focus: gpui::FocusHandle,
    preset_combo_needs_focus: bool,
    /// Whether the pointer is over the preset dialog's resize grip (Qt's `ResizeGrip` turns
    /// the accent under the pointer).
    preset_dialog_grip_hover: bool,
    preset_file: Option<preset_files::FileState>,
    /// The preset-file report's own scroll, for the themed scrollbar (D214).
    preset_file_scroll: gpui::ScrollHandle,
    preset_diff: Option<preset_diff::Dialog>,
    add_printer: Option<preset_machine::Form>,
    _preset_card_events: Subscription,
    /// Keeps the viewport's plate-badge presses subscribed.
    _viewport_events: Subscription,
    /// Whether the preview legend is folded away. Qt gives the legend a chevron because the
    /// card sits over the toolpath it describes (D75).
    legend_collapsed: bool,
    /// Whether the legend's view picker is open: Qt's `ComboBox` list, under the header (D141).
    legend_view_open: bool,
    /// Whether the row list shows every line type or only the five that did the printing. Qt's
    /// legend spends 21 rows over the model; a card that size is a panel, so it starts folded and
    /// opens on the row that says how many are hidden (D147).
    legend_rows_expanded: bool,
    /// Whether the legend's `Options` fold is open: Qt keeps travel, wipe, the retractions and
    /// the seam behind it rather than in the list, and starts it shut (D182).
    legend_options_open: bool,
    /// Whether the machine catalogue is up (D143).
    catalogue_open: bool,
    /// Whether the Home screen is over the plate (D144), and the files it lists.
    home_open: bool,
    /// Whether the Device screen is over the plate instead (D148), what it is showing, and the
    /// keyboard when the address field has it.
    device_open: bool,
    /// Whether each Orca preset section (Printer, Filament, Process) is expanded.
    preset_sections_open: [bool; 3],
    /// Whether the settings sidebar is docked on the left (Qt's panelOnLeft).
    panel_on_left: bool,
    /// Its width in pixels, dragged and remembered (Qt's panelWidth).
    panel_width: f32,
    /// Where the grip's drag started: the pointer's x and the width at that moment.
    panel_drag: Option<(f32, f32)>,
    /// Whether the Device screen's Cancel is one press from abandoning the job.
    ///
    /// Qt asks twice for anything that throws work away (a preset delete, D177), and a print job
    /// costs more than a preset file (D180).
    device_cancel_confirm: bool,
    device: device::DeviceState,
    device_focused: bool,
    device_focus: gpui::FocusHandle,
    /// The five-second refresh loop is running, so a second one is not started.
    device_ticking: bool,
    /// A file on its way to the printer: its name, the byte counters, and whether it starts the
    /// print when it lands (D150).
    upload: Option<UploadJob>,
    /// The Device panel's own scroll: the printer can hold hundreds of files, and the screen shows
    /// a screenful at a time (D151).
    device_scroll: gpui::ScrollHandle,
    /// The printer's own page, embedded: the helper process, its last frame, and where that frame
    /// is drawn so a click can be turned into page coordinates (D152).
    /// The engine behind the page: Chromium through CEF when the `cef` feature is on, the WebKit
    /// helper's frames otherwise (D152, D155). The screen talks to `crate::page::Page` only.
    page: Option<crate::page::Page>,
    page_frame: Option<std::sync::Arc<gpui::RenderImage>>,
    /// The page's popup: its picture, and where it sits in page pixels (D161).
    page_popup: Option<PagePopup>,
    /// The page's pixels in a texture this screen owns, written once per frame (D169).
    page_texture: std::rc::Rc<std::cell::RefCell<Option<PageTexture>>>,
    /// GPUI's device and queue, taken the first time the page area is painted.
    page_gpu: std::rc::Rc<std::cell::RefCell<Option<PageGpu>>>,
    /// Whether the window is actually being shown (GPUI knows: a window fully behind another,
    /// minimised, or on a sleeping display is not). A page frame the compositor will not show
    /// costs a stalled present, measured at about a second, so it is not uploaded (D172).
    page_shown: std::rc::Rc<std::cell::Cell<bool>>,
    /// The subscription that keeps `page_shown` true; kept alive by being stored.
    page_shown_watch: std::rc::Rc<std::cell::RefCell<Option<gpui::Subscription>>>,
    /// The page's own load state, as the engine reports it: Qt's "loading" word is the first of
    /// these, and the other two are the sentences it puts on screen instead of a silent picture
    /// (D162).
    page_loading: bool,
    page_error: Option<String>,
    page_stopped: Option<String>,
    /// The page's content zoom, as `page zoom` or Control+wheel set it: 1.0 is the page's own size
    /// (D166). Saved with the printer config so it survives a restart.
    page_zoom: f32,
    /// The zoom already handed to the engine, so a ticking screen does not re-apply it 25 times a
    /// second.
    applied_zoom: f32,
    page_bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// The window's scale factor, measured where the page's bounds are: device pixels per CSS
    /// pixel, which is what the page is laid out with (D165).
    page_scale: std::rc::Rc<std::cell::Cell<f32>>,
    page_focus: gpui::FocusHandle,
    page_focused: bool,
    page_ticking: bool,
    /// The size the page has been asked for, and how many times. A page that takes a resize
    /// once is a page that has one; asking again every tick is asking the helper to re-lay-out
    /// a browser ten times a second.
    page_resize: Option<(u32, u32, u8)>,
    /// When the panel size last *changed*: a size has to hold still before the page is laid out
    /// for it, or a wobbling measurement keeps the engine relaying out (D169).
    page_resize_since: std::time::Instant,
    /// The rect an embedded page was last placed at, so a drag that does not move it costs no
    /// commands (D153).
    page_placed: Option<(i32, i32, u32, u32)>,
    /// This window's X11 id, when the application runs on the X11 backend. The page is embedded
    /// into it rather than delivered as frames (D153).
    window_x11: Option<u32>,
    recents: crate::recents::Recents,
    /// Where the layer slider's track is on screen, so a pointer position can become a layer.
    layer_track: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    /// Which handle a press on the track is dragging: the cut, or the bottom of the range.
    layer_drag: Option<SliderHandle>,
    /// The moves slider's track, for the same reason the layer track is measured (D77).
    moves_track: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    moves_drag: Option<SliderHandle>,
    /// The preview's right column height: the legend's list and the G-code card share it the
    /// way Qt's `rightStack` does (D211).
    preview_column_height: std::rc::Rc<std::cell::Cell<f32>>,
    /// Height of the G-code card's line area, measured so the card shows as many lines as fit.
    gcode_body_height: std::rc::Rc<std::cell::Cell<f32>>,
    /// Whether the preview's G-code window is folded away (D78).
    gcode_collapsed: bool,
    /// Whether Qt's object drawer is open (D98), the row being renamed, and the drawer's own
    /// scroll. `Ctrl+L` and the strip's `list` button toggle it.
    object_list_open: bool,
    renaming: Option<(ObjectId, crate::text_field::TextField)>,
    object_list_scroll: gpui::ScrollHandle,
    /// The legend's row list, which scrolls when every line type does not fit the viewport.
    legend_scroll: gpui::ScrollHandle,
    /// The text dialog's font list, which scrolls through every family this machine has (D211).
    font_scroll: gpui::ScrollHandle,
    /// Whether the pointer is on the legend card, which holds the wheel for its own list (D147).
    legend_hover: std::rc::Rc<std::cell::Cell<bool>>,
    /// The Home screen's own scroll, which is the page rather than one list in it (D145).
    home_scroll: gpui::ScrollHandle,
    /// The Home screen's right-hand column scroll (D211).
    home_aside_scroll: gpui::ScrollHandle,
    /// The object settings dialog's setting list scroll (D211).
    object_settings_scroll: gpui::ScrollHandle,
    /// The machine catalogue's list scroll (D211).
    catalogue_scroll: gpui::ScrollHandle,
    /// Qt's `ObjectSettingsDialog` (D99): what the selected object prints differently from the
    /// plate. Held by the shell because it is a few fields over the document, not a model.
    object_settings: object_settings::ObjectSettingsState,
    /// Which of the window's own controls has its hint up (D95): the camera card and the tool
    /// rail. The plate's furniture is drawn by the viewport, which keeps its own.
    tooltip: crate::tooltip::Tooltip,
    /// Support/seam brush settings, shared by the bar over the viewport and the
    /// brush (D221).
    paint: paint::PaintSettings,
    /// The object an armed brush paints; fixed when the tool is armed, as Qt's
    /// `paintObjectId`.
    paint_target: Option<ObjectId>,
    /// Bounds of the brush-size slider, so a pointer x becomes a radius.
    paint_track: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    paint_dragging: bool,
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

/// The left edge of a card that hangs beside the tool rail, in the viewport's own
/// coordinates.
///
/// The rail is 40 px of button inside 4 px of padding at 12 from the edge, so it reaches 60; a
/// card at 12 - which is where the transform card and the measure card were - is drawn *on* the
/// rail, covering the button it belongs to. Qt puts its rail inside the viewport and its cards
/// beside it (`Viewport.qml`, the tool column and the transform panel), so this does too (D199).
const CARD_BESIDE_RAIL: f32 = 12.0 + 52.0 + 8.0;

impl Shell {
    /// This window's X11 id, when it has one (D153).
    pub fn set_window_x11(&mut self, id: Option<u32>) {
        self.window_x11 = id;
    }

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
        // The legend card is drawn over the plate, so the camera must not take the wheel while
        // the pointer is on it: the card scrolls its own list (D147).
        let legend_hover: std::rc::Rc<std::cell::Cell<bool>> =
            std::rc::Rc::new(std::cell::Cell::new(false));
        let hover_for_viewport = legend_hover.clone();
        let viewport = cx.new(|cx| {
            ViewportView::new(cx, document.clone(), preview.clone())
                .with_chrome_wheel(hover_for_viewport)
        });

        let panel = cx.new(|cx| TransformPanel::new(cx, document.clone()));
        // A press on a plate's number badge asks for that plate; the window is what switches,
        // because the switch also moves the preview and the panel's result (D79, D80).
        let viewport_events = cx.subscribe(&viewport, |shell, _viewport, event, cx| match event {
            ViewportEvent::PlateSelected(id) => {
                shell.select_plate(*id, cx);
            }
            ViewportEvent::PlateRename(id) => {
                // The active plate's name on the bed is its rename control (Qt's
                // `plateRenameRequested`): select it first so a prompt opened from a stale
                // frame still names the right plate, then open the same prompt the menu row
                // opens.
                shell.select_plate(*id, cx);
                shell.open_rename_prompt(cx);
            }
            ViewportEvent::PlateAction(id, action) => {
                shell.plate_action(*id, *action, cx);
            }
            ViewportEvent::LaidOnFace(outcome) => {
                shell.say(
                    match outcome {
                        nextlayer_core::document::LaidOnFace::Placed => "laid that face on the bed",
                        nextlayer_core::document::LaidOnFace::AlreadyFlat => {
                            "that face is already on the bed"
                        }
                        nextlayer_core::document::LaidOnFace::NoFace => {
                            "that facet is too thin to lay flat"
                        }
                    }
                    .to_string(),
                    cx,
                );
                cx.notify();
            }
            ViewportEvent::Painted { facets } => {
                let said = if shell.paint.mode == PaintMode::Erase {
                    "erased paint".to_string()
                } else {
                    format!("painted {facets} facet(s)")
                };
                shell.say(said, cx);
                cx.notify();
            }
        });
        let slice = cx.new(|cx| SlicePanel::open(library, cx, document.clone(), preview.clone()));
        let settings = cx.new(|cx| SettingsPage::new(cx, slice.clone()));
        Self::watch_changes(&settings, cx);
        // A gear on a preset row asks for that scope's settings; a panel cannot open a page,
        // so it says so and the window does it.
        let panel_events = cx.subscribe(&slice, |shell, _slice, event, cx| {
            let scope = match event {
                PanelEvent::EditScope(scope) => scope.clone(),
                PanelEvent::Sliced(message) => {
                    shell.say(message.clone(), cx);
                    cx.notify();
                    return;
                }
            };
            // Printer and Filament open their settings dialogs; Process has no dialog
            // because its settings are the sidebar itself.
            match PresetKind::from_location(&scope) {
                Some(PresetKind::Process) => {
                    // Process settings live in the side panel; there is no process popup.
                    shell.settings_open = true;
                }
                Some(kind) => {
                    shell
                        .settings
                        .update(cx, |page, cx| page.show_location(&scope, cx));
                    shell.open_preset_editor(kind, cx);
                }
                None => {
                    shell
                        .settings
                        .update(cx, |page, cx| page.show_location(&scope, cx));
                    shell.settings_open = true;
                }
            }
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
                    shell.say(
                        if renamed {
                            format!("plate renamed to {name}")
                        } else {
                            "that plate is not there any more".to_string()
                        },
                        cx,
                    );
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
                        shell.say(format!("saved {}", path.display()), cx);
                    }
                    PresetCardEvent::Closed => shell.preset_card_open = false,
                }
                cx.notify();
            });

        // The bed and the profile came from this machine, not from a file, so the plate the
        // library just set up is not unsaved work. Everything after this point is: a model
        // imported onto it is a project nobody has written yet, which is the case the close
        // guard exists for (D96). A project opened below marks itself saved in `note_opened`.
        document.update(cx, |document, _| document.mark_saved());

        // The file is opened after the preset library has set the plate, so a model is
        // placed on the bed it will actually be printed on: a Voron 0.2 is 120 mm and the
        // default document plate is 220, so the other order put the model off the plate
        // before anyone had a chance to slice it.
        // The Home screen's list is loaded once, here, and a file opened by the launch argument
        // goes on it exactly as one opened from the dialog does (D144).
        let mut recents = crate::recents::Recents::load();
        let mut launch_notice: Option<String> = None;
        if let Some(path) = model {
            recents.record(&path);
            let _ = recents.save();
            viewport.update(cx, |viewport, cx| {
                if let Err(message) = viewport.load_model(&path, cx) {
                    // The viewport keeps the message for the status bar; the terminal
                    // gets it too, because a launch argument that silently fails is
                    // the worst kind of quiet.
                    eprintln!("nextlayer: {message}");
                }
            });
            // The project names the printer, process and filament it was laid out for
            // (D101), so the panel adopts them before `note_project`: choosing a preset
            // clears the panel's saved path and this file is where the work belongs.
            let mut opened = format!(
                "opened {}",
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            );
            if let Some(setup) = viewport.update(cx, |viewport, _| viewport.take_opened_setup()) {
                let said = slice.update(cx, |slice, cx| slice.adopt_print_setup(&setup, cx));
                opened = format!("{opened} — {said}");
            }
            launch_notice = Some(opened);
            // A project opened at launch is what the file on disk holds, and it is the file
            // "save and close" writes back to — the same rule as `open_path` (D96).
            if nextlayer_hfw::project::is_container(&path) {
                document.update(cx, |document, cx| {
                    document.mark_saved();
                    cx.notify();
                });
                slice.update(cx, |slice, _| slice.note_project(&path));
            }
        }

        let mut shell = Self {
            document,
            viewport,
            panel,
            slice,
            settings,
            preset_card,
            preset_card_open: false,
            preset_editor: None,
            preset_delete_confirm: false,
            preset_name: crate::text_field::TextField::default(),
            preset_name_focus: cx.focus_handle(),
            preset_name_focused: false,
            preset_combo: crate::controls::ComboBox::searchable(),
            preset_combo_focus: cx.focus_handle(),
            preset_combo_needs_focus: false,
            preset_dialog_grip_hover: false,
            preset_file: None,
            preset_file_scroll: gpui::ScrollHandle::new(),
            preset_diff: None,
            add_printer: None,
            _preset_card_events: preset_card_events,
            name_prompt,
            name_prompt_open: false,
            name_prompt_needs_focus: false,
            _name_prompt_events: name_prompt_events,
            text_dialog: TextDialog::new(),
            text_dialog_open: false,
            text_dialog_needs_focus: false,
            text_dialog_focus: cx.focus_handle(),
            _viewport_events: viewport_events,
            settings_open: true,
            floating: crate::floating::Floating::default(),
            file_menu: false,
            file_anchor: Default::default(),
            split_menu: None,
            slice_anchor_menu: Default::default(),
            page_menu: false,
            page_anchor: Default::default(),
            export_anchor_menu: Default::default(),
            plate_anchor_menu: Default::default(),
            _panel_events: panel_events,
            legend_collapsed: false,
            legend_view_open: false,
            legend_rows_expanded: false,
            legend_options_open: false,
            catalogue_open: false,
            home_open: false,
            device_open: false,
            preset_sections_open: [true; 3],
            panel_on_left: crate::theme::panel_on_left(),
            panel_width: crate::theme::panel_width(),
            panel_drag: None,
            device_cancel_confirm: false,
            device: device::DeviceState::default(),
            device_focused: false,
            device_focus: cx.focus_handle(),
            device_ticking: false,
            upload: None,
            device_scroll: gpui::ScrollHandle::new(),
            page: None,
            page_frame: None,
            page_popup: None,
            page_texture: std::rc::Rc::new(std::cell::RefCell::new(None)),
            page_gpu: std::rc::Rc::new(std::cell::RefCell::new(None)),
            page_shown: std::rc::Rc::new(std::cell::Cell::new(true)),
            page_shown_watch: std::rc::Rc::new(std::cell::RefCell::new(None)),
            page_loading: false,
            page_error: None,
            page_stopped: None,
            page_zoom: 1.0,
            // Not NAN: `(NAN - x).abs() > EPSILON` is *false*, so a NaN here meant "already applied"
            // and the first zoom was never sent (measured: D167).
            applied_zoom: f32::INFINITY,
            page_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
            page_scale: std::rc::Rc::new(std::cell::Cell::new(1.0)),
            page_focus: cx.focus_handle(),
            page_focused: false,
            page_ticking: false,
            page_resize: None,
            page_resize_since: std::time::Instant::now(),
            page_placed: None,
            window_x11: None,
            recents,
            layer_track: Default::default(),
            layer_drag: None,
            moves_track: Default::default(),
            preview_column_height: Default::default(),
            gcode_body_height: Default::default(),
            moves_drag: None,
            gcode_collapsed: false,
            close_guard_open: false,
            close_guard_needs_focus: false,
            close_allowed: false,
            close_when_saved: false,
            close_guard_wants_save: false,
            close_now: false,
            close_guard_focus: cx.focus_handle(),
            close_guard_hooked: false,
            shortcuts_open: false,
            preferences_open: false,
            preferences_needs_focus: false,
            preferences_release_focus: false,
            preferences_focus: cx.focus_handle(),
            preferences_scroll: gpui::ScrollHandle::new(),
            preferences_bounds: Default::default(),
            preferences_grip_hover: false,
            preferences_import: None,
            preference_drag: None,
            preference_fov_track: Default::default(),
            preference_status_track: Default::default(),
            preference_units_combo: crate::controls::ComboBox::default(),
            preference_units_focus: cx.focus_handle(),
            preference_units_needs_focus: false,
            preference_units_release_focus: false,
            about_open: false,
            shortcuts_needs_focus: false,
            shortcuts_release_focus: false,
            shortcuts_focus: cx.focus_handle(),
            object_settings_focus: cx.focus_handle(),
            object_settings_needs_focus: false,
            object_settings_release_focus: false,
            shortcuts_scroll: gpui::ScrollHandle::new(),
            object_list_open: false,
            renaming: None,
            object_list_scroll: gpui::ScrollHandle::new(),
            legend_scroll: gpui::ScrollHandle::new(),
            font_scroll: gpui::ScrollHandle::new(),
            legend_hover,
            home_scroll: gpui::ScrollHandle::new(),
            home_aside_scroll: gpui::ScrollHandle::new(),
            object_settings_scroll: gpui::ScrollHandle::new(),
            catalogue_scroll: gpui::ScrollHandle::new(),
            object_settings: object_settings::ObjectSettingsState::default(),
            tooltip: crate::tooltip::Tooltip::new(),
            paint: paint::PaintSettings::default(),
            paint_target: None,
            paint_track: std::rc::Rc::new(std::cell::Cell::new(None)),
            paint_dragging: false,
            control: None,
            control_polling: false,
            tool: Tool::None,
            preview,
            notice: None,
            notice_serial: 0,
            pending_saves: (None, None),
            pending_overrides: Vec::new(),
            pending_slice: slice_on_start,
        };
        if let Some(text) = launch_notice {
            shell.say(text, cx);
        }
        shell
    }

    /// `hover <control>`: the pointer's fill and the hint, without a pointer.
    ///
    /// Nothing on this machine can inject pointer input, and `hyprctl dispatch
    /// cursor.move` misses a 34 px button by 5–45 px (measured 2026-12-06), so a control's hover
    /// state — its fill *and* its 450 ms hint — is driven through this channel the way `menu` and
    /// `search` are (D94, D95). The hint appears through the same timer a real hover starts, so a
    /// capture before 450 ms shows nothing and one after shows the hint: the delay is photographed,
    /// not asserted.
    fn hover_control(&mut self, name: &str, cx: &mut Context<Self>) -> String {
        let plate = self.document.read(cx).plate_id();
        if name.eq_ignore_ascii_case("none") {
            self.viewport.update(cx, |viewport, cx| {
                viewport.set_hovered_chrome(plate, None, cx)
            });
            self.viewport
                .update(cx, |viewport, cx| viewport.clear_tooltip(cx));
            if self.tooltip.leave() {
                cx.notify();
            }
            return "ok hovering nothing".to_owned();
        }
        // Qt's own name for a plate button is its icon: `hover add` is the plate's `+`.
        if let Some(action) = PlateAction::ALL
            .into_iter()
            .find(|action| action.icon(false).eq_ignore_ascii_case(name))
        {
            self.viewport.update(cx, |viewport, cx| {
                viewport.set_hovered_chrome(plate, Some(action), cx);
                viewport.pin_tooltip(Some(action), cx);
            });
            return format!("ok hovering {}", action.icon(false));
        }
        // The window's own furniture: the camera card and the tool rail.
        if let Some(id) = WINDOW_TIPS.iter().find(|id| id.eq_ignore_ascii_case(name)) {
            self.tooltip.enter(id, cx);
            return format!("ok hovering {id}");
        }
        if name.eq_ignore_ascii_case("name") {
            // The active plate's own name: Qt renames on the active plate, switches on any other.
            self.viewport
                .update(cx, |viewport, cx| viewport.pin_tooltip(None, cx));
            return "ok hovering name".to_owned();
        }
        let mut names: Vec<&str> = PlateAction::ALL
            .iter()
            .map(|action| action.icon(false))
            .collect();
        names.extend(WINDOW_TIPS);
        names.push("name");
        format!("no button '{name}' (try {})", names.join(", "))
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
    /// Puts every popup away. A screen switch does this: an open menu over a screen takes its
    /// presses, and a menu row that opened a file dialog is how "Reload" looked broken (D151).
    pub(super) fn close_popups(&mut self, cx: &mut Context<Self>) {
        self.file_menu = false;
        self.page_menu = false;
        self.split_menu = None;
        self.legend_view_open = false;
        self.preset_card_open = false;
        // The sidebar's preset list, the preset dialog and its combo box are window-level
        // layers too: a screen switch must not leave any of them floating over Device or Home.
        self.slice
            .update(cx, |slice, cx| slice.close_preset_menu(cx));
        self.preset_combo.reset();
        self.preset_name_focused = false;
        self.close_preset_editor(cx);
        // A menu that was dragged off its control opens under that control again next time
        // rather than where it was abandoned (D196).
        for id in [
            crate::floating::PopupId::FileMenu,
            crate::floating::PopupId::SplitMenu,
            crate::floating::PopupId::PlateMenu,
            crate::floating::PopupId::PageMenu,
            crate::floating::PopupId::PresetCard,
            crate::floating::PopupId::ObjectSettings,
        ] {
            self.floating.reset(id);
        }
        cx.notify();
    }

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
                // `quit` used to end this loop, which dropped the server and unlinked its
                // socket. That was fine while quitting was unconditional; now it can open the
                // close guard instead, and a client that can no longer connect could not answer
                // the question it was just asked (D96). The loop lives as long as the window:
                // when the window goes, the shell — and with it this server — is dropped.
                // Where the time goes: a command runs on the window's thread, so a slow one is a
                // window that does not repaint while it runs. Timed because "the app froze" needs a
                // number, and this is the path a person's click lands on too (D168).
                let started = std::time::Instant::now();
                let answer = shell
                    .update(cx, |shell, cx| shell.execute(command.clone(), cx))
                    .unwrap_or_else(|_| "error the window is gone".to_owned());
                let took = started.elapsed();
                if took > std::time::Duration::from_millis(120)
                    && std::env::var_os("NEXTLAYER_TRACE").is_some()
                {
                    eprintln!("shell trace: {command:?} took {took:?} on the window's thread");
                }
                request.reply(answer);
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
                    self.say(format!("--set {name}={value}: {reason}"), cx);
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
                        shell.say(format!("the file dialog is not available: {error}"), cx);
                    }
                    Err(_) => {
                        shell.say("the file dialog closed unexpectedly".to_string(), cx);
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
    /// Answers a keystroke the shell owns, and says whether it did.
    ///
    /// The table is `keymap::SHORTCUTS`: this function looks an action up, it never decides
    /// what a key means. Everything the viewport owns is left alone — those keys arrive here
    /// too, on the way up from the focused element, and a false answer lets them pass (D88).
    fn handle_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A text field owns the keyboard: `?` is a character before it is a shortcut. The
        // modifier keys are not affected — Ctrl+S in a name prompt still saves.
        let typing = self.name_prompt_open
            || self.text_dialog_open
            || self.preset_card_open
            || self.preset_name_focused
            || self.device_focused;
        let Some(action) = keymap::action_for(&event.keystroke) else {
            return false;
        };
        if typing && action == Action::Shortcuts {
            return false;
        }
        self.run_shortcut(action, window, cx)
    }

    /// Does what one of the table's actions says, whichever way it was asked for.
    ///
    /// Returns whether the *shell* answers it: the viewport's rows come back false so the key
    /// travels on to the viewport's own handler, which reads the same table (D89).
    fn run_shortcut(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            Action::Open => self.open_file_dialog(window, cx),
            Action::SaveProject => {
                self.slice
                    .update(cx, |slice, cx| slice.save_project_dialog(window, cx));
            }
            Action::SaveGcode => {
                self.slice
                    .update(cx, |slice, cx| slice.save_gcode_dialog(window, cx));
            }
            Action::NewPlate => {
                self.add_plate(cx);
            }
            Action::Shortcuts => self.toggle_shortcuts(cx),
            Action::ObjectList => self.toggle_object_list(cx),
            Action::ObjectSettings => self.open_object_settings(cx),
            // Qt's `L`: arm the tool that takes its argument from the next click (`main.qml:288`).
            Action::LayFace => self.arm_tool(Tool::Face, cx),
            Action::Measure => self.arm_tool(Tool::Measure, cx),
            // Quitting is closing, so it asks the same question (`Command::Quit` too): a
            // script that quits a dirty window gets the card, not a silent loss (D96).
            Action::Quit => {
                if self.close_requested(cx) {
                    self.close_allowed = true;
                    self.close_now = true;
                }
            }
            // The viewport answers these, from the same table. The shell only has to not
            // swallow them.
            Action::Frame
            | Action::ResetCamera
            | Action::Projection
            | Action::Preview
            | Action::View(_)
            | Action::StepLayers(_)
            | Action::OnBed
            | Action::Undo
            | Action::Redo
            | Action::Duplicate
            | Action::Delete
            | Action::Nudge(..)
            | Action::SelectAll
            | Action::Escape => return false,
        }
        cx.notify();
        true
    }

    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self
            .viewport
            .update(cx, |viewport, cx| viewport.load_model(&path, cx));
        match result {
            Ok(_) => {
                // The project names the printer, process and filament it was laid out for
                // (D101). The presets are the slice panel's, so the panel adopts them and says
                // what it did — before `note_opened`, because choosing a preset clears the
                // panel's saved path and this file is where the work belongs.
                let setup = self
                    .viewport
                    .update(cx, |viewport, _| viewport.take_opened_setup());
                let mut message = format!(
                    "opened {}",
                    path.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string())
                );
                if let Some(setup) = setup {
                    let said = self
                        .slice
                        .update(cx, |slice, cx| slice.adopt_print_setup(&setup, cx));
                    message = format!("{message} — {said}");
                }
                // A file that opened is a file "recently opened": the Home screen's list is the
                // one place that fact is worth keeping, and it is written now rather than on exit,
                // so a crash costs nothing (D144).
                self.recents.record(&path);
                let _ = self.recents.save();
                self.note_opened(&path, cx);
                self.say(message, cx);
                Ok(())
            }
            Err(message) => {
                self.say(message.clone(), cx);
                Err(message)
            }
        }
    }

    /// The view buttons in the bottom-right corner, where the Qt application keeps its cube.
    ///
    /// Text labels rather than glyphs: the Qt cluster is a view cube (top, front, iso, a grid)
    /// and this application has no cube to draw yet, so naming the view is the honest version
    /// of the same control.
    /// Width of the legend's usage column: `874mm 121.10g` has to fit on one line, or the
    /// row wraps and the table stops lining up.
    const USAGE_WIDTH: f32 = 104.0;

    /// Width of the layer slider, and of its knob: Qt's `gaugeTrack` 5 and `gaugeKnob` 19 in a
    /// 132 px column, with 16 px of padding at each end of the travel.
    const SLIDER_WIDTH: f32 = 132.0;
    const SLIDER_TRACK: f32 = 5.0;
    const SLIDER_KNOB: f32 = 19.0;
    const SLIDER_PAD: f32 = 16.0;

    /// Qt's `MovesSlider` draws one tick per move only while the layer has at most this
    /// many (`tickCount > 0 && tickCount <= 240`); a denser track draws none.
    const SLIDER_TICK_LIMIT: usize = 240;
    /// A tick is `Metrics.hairline` wide and `Metrics.sm` tall, in `textTertiary` at 0.45.
    const SLIDER_TICK_WIDTH: f32 = 1.0;
    const SLIDER_TICK_HEIGHT: f32 = 6.0;

    /// The height of the moves slider's stack: its `Move a-b / n` label, the gap, the track.
    ///
    /// Qt gives this band to the slider and pushes the camera card above it
    /// (`viewport.bottomInset`, `main.qml:1823-1827`); the number is what this layout spends on
    /// it, and `preview_chrome` insets everything else by it.
    pub(super) const MOVES_SLIDER_HEIGHT: f32 = 38.0;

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

    /// One tick per move of the cut layer, where Qt draws them: `MovesSlider.qml` keeps
    /// its Repeater at `tickCount > 0 && tickCount <= 240`, so a dense layer has none.
    ///
    /// Each tick sits at `positionOf(index / (count - 1))` (at the right end for a single
    /// move, as Qt's guard does), under the accent span and the knobs.
    fn move_tick_positions(width: f32, count: usize) -> Vec<f32> {
        if count == 0 || count > Self::SLIDER_TICK_LIMIT {
            return Vec::new();
        }
        (0..count)
            .map(|index| {
                let progress = if count > 1 {
                    index as f32 / (count - 1) as f32
                } else {
                    1.0
                };
                Self::moves_x(width, progress)
            })
            .collect()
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
                    // The viewport orbits on a left drag. A press on the slider is the slider's, not
                    // the camera's: without this the layer handle turned the model and the layer did
                    // not move.
                    cx.stop_propagation();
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
                if event.pressed_button != Some(MouseButton::Left) || this.layer_drag.is_none() {
                    return;
                }
                // Same reason as the press: while a handle is held the drag is the slider's.
                cx.stop_propagation();
                this.drag_slider_handles(event.position, cx);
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

    /// Keeps a slider's handle under the pointer after the pointer leaves the track.
    ///
    /// Qt's `Slider` grabs the mouse for the length of a drag. Here each handle's own
    /// `on_mouse_move` only fires while the pointer is over the track — an event listener on an
    /// element is hit-tested — so a drag faster than the handle stopped scrubbing halfway, which
    /// is the glitch a press-and-drag on the layer slider showed. One window listener while a
    /// drag is live is the same rule the viewport uses for dragging an object.
    pub(super) fn drag_slider_handles(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(handle) = self.layer_drag
            && let Some(bounds) = self.layer_track.get()
        {
            let height = f32::from(bounds.size.height);
            let y = f32::from(position.y - bounds.top());
            let top = self
                .preview
                .read(cx)
                .toolpath()
                .map(|toolpath| toolpath.layer_count().saturating_sub(1))
                .unwrap_or(0);
            let layer = Self::layer_at(y, height, top);
            self.preview.update(cx, |preview, cx| {
                match handle {
                    SliderHandle::Upper => preview.set_last_layer(layer),
                    SliderHandle::Lower => preview.set_first_layer(layer),
                }
                cx.notify();
            });
            cx.notify();
        }
        if let Some(handle) = self.moves_drag
            && let Some(bounds) = self.moves_track.get()
        {
            let width = f32::from(bounds.size.width);
            let x = f32::from(position.x - bounds.left());
            let top = self.preview.read(cx).cut_layer_moves().saturating_sub(1);
            let index = Self::move_at(x, width, top);
            self.preview.update(cx, |preview, cx| {
                match handle {
                    SliderHandle::Upper => preview.set_last_move(index),
                    SliderHandle::Lower => preview.set_first_move(index),
                }
                cx.notify();
            });
            cx.notify();
        }
    }

    /// Ends a slider drag, wherever in the window the button came up.
    pub(super) fn end_slider_drags(&mut self, cx: &mut Context<Self>) {
        if self.layer_drag.take().is_none() && self.moves_drag.take().is_none() {
            return;
        }
        cx.notify();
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
                if event.pressed_button != Some(MouseButton::Left) || this.moves_drag.is_none() {
                    return;
                }
                this.drag_slider_handles(event.position, cx);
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
        let mut ticks = div().absolute().size_full();
        if let Some(width) = width {
            for x in Self::move_tick_positions(width, count) {
                ticks = ticks.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px((Self::SLIDER_KNOB - Self::SLIDER_TICK_HEIGHT) / 2.0))
                        .w(px(Self::SLIDER_TICK_WIDTH))
                        .h(px(Self::SLIDER_TICK_HEIGHT))
                        .bg(rgb(palette.text_tertiary))
                        .opacity(0.45),
                );
            }
        }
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
            .child(ticks)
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
                    .justify_center()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .child(label),
            )
            .child(track)
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending(cx);
        self.start_control(cx);
        // Qt's `CloseGuard` event filter (`src/main.cpp`): the platform asks before the window
        // goes, and the answer is the document's own `modified()` (D96). Installed once — gpui
        // sets the window's single close handler — and asked on every close request after.
        if !self.close_guard_hooked {
            self.close_guard_hooked = true;
            let shell = cx.weak_entity();
            window.on_window_should_close(cx, move |_window, app| {
                shell
                    .update(app, |shell, cx| shell.close_requested(cx))
                    .unwrap_or(true)
            });
        }
        if self.close_guard_open && self.close_guard_needs_focus {
            // The card takes the keyboard, or Escape would reach the viewport and clear the
            // selection instead of cancelling the question.
            self.close_guard_needs_focus = false;
            window.focus(&self.close_guard_focus, cx);
        }
        if self.close_guard_wants_save {
            self.close_guard_wants_save = false;
            self.save_and_close(window, cx);
        }
        if self.close_when_saved && !self.document.read(cx).modified() {
            // "Save and close" with nowhere to write: the dialog saved, so the question is
            // answered. Cancelled or failed saves leave the document modified and the window
            // up, which is what Qt does too.
            self.close_when_saved = false;
            self.close_now = true;
        }
        if self.close_now && !self.close_guard_open {
            self.close_now = false;
            window.remove_window();
        }
        // The prompt asks for the keyboard where a `Window` is in hand: everywhere else
        // (a menu row, a control verb) only sets the flag.
        if self.name_prompt_open && self.name_prompt_needs_focus {
            self.name_prompt_needs_focus = false;
            self.name_prompt
                .update(cx, |prompt, cx| prompt.focus(window, cx));
        }
        if self.text_dialog_open && self.text_dialog_needs_focus {
            self.text_dialog_needs_focus = false;
            window.focus(&self.text_dialog_focus, cx);
        }
        if self.preset_combo_needs_focus {
            self.preset_combo_needs_focus = false;
            window.focus(&self.preset_combo_focus, cx);
        }
        if self.shortcuts_open && self.shortcuts_needs_focus {
            // The window takes the keyboard so Escape closes it rather than reaching the
            // viewport, where it would clear the selection.
            self.shortcuts_needs_focus = false;
            window.focus(&self.shortcuts_focus, cx);
        }
        if self.preferences_open && self.preferences_needs_focus {
            self.preferences_needs_focus = false;
            window.focus(&self.preferences_focus, cx);
        }
        if self.preference_units_needs_focus {
            self.preference_units_needs_focus = false;
            window.focus(&self.preference_units_focus, cx);
        }
        if self.preference_units_release_focus {
            self.preference_units_release_focus = false;
            if self.preferences_open {
                window.focus(&self.preferences_focus, cx);
            }
        }
        if self.preferences_release_focus {
            self.preferences_release_focus = false;
            self.viewport
                .update(cx, |viewport, cx| viewport.take_focus(window, cx));
        }
        if self.object_settings_needs_focus {
            self.object_settings_needs_focus = false;
            window.focus(&self.object_settings_focus, cx);
        }
        if self.object_settings_release_focus {
            self.object_settings_release_focus = false;
            self.viewport
                .update(cx, |viewport, cx| viewport.take_focus(window, cx));
        }
        if self.shortcuts_release_focus {
            self.shortcuts_release_focus = false;
            self.viewport
                .update(cx, |viewport, cx| viewport.take_focus(window, cx));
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
            // Keys the shell owns are answered here, on the way up from whatever has the
            // keyboard. The viewport's own keys are answered below this and never reach the
            // table, which is why a false answer from `handle_shortcut` has to be a no-op.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_shortcut(event, window, cx) {
                    cx.notify();
                }
            }))
            // A popup drag begins as a pending press: only real pointer movement turns it into
            // a drag (and draws the shield above the menu). Without this a press on a menu row
            // briefly put the shield over the row, stole the mouse-up and no row could be
            // clicked (D227).
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && this.floating.pointer_moved(event.position)
                {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    if this.floating.release() {
                        cx.notify();
                    }
                }),
            )
            .child(self.header(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .flex()
                    .overflow_hidden()
                    // The settings sidebar is docked and permanent, the way the Qt application
                    // has it: a person editing numbers is the normal state of a slicer, not a
                    // mode to enter. Which side it docks on, and how wide it is, are the
                    // person's: Qt's `panelOnLeft` and `panelWidth`, dragged and remembered
                    // (D185).
                    .when(self.panel_on_left, |row| row.child(self.sidebar(cx)))
                    // The other side is the same row, reversed: the sidebar becomes the last
                    // column and the viewport keeps the space between the two (D185).
                    .when(!self.panel_on_left, |row| {
                        row.flex_row_reverse().child(self.sidebar(cx))
                    })
                    // While the grip is held the whole row takes the pointer. The grip moves
                    // *with* the boundary it is dragging, so a quick drag slides it out from
                    // under the pointer and the move events stop arriving - which is exactly
                    // what "resizes but very slowly and not properly" looked like (D185).
                    .when(self.panel_drag.is_some(), |row| {
                        row.child(
                            div()
                                .id("panel-drag-shield")
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .cursor_col_resize()
                                .on_mouse_move(cx.listener(
                                    |this, event: &MouseMoveEvent, _window, cx| {
                                        this.drag_panel_grip(f32::from(event.position.x), cx);
                                    },
                                ))
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                                        this.release_panel_grip(cx);
                                    }),
                                ),
                        )
                    })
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
                            .child(self.plate_toolbar(window, cx))
                            .child(self.tool_rail(window, cx))
                            .child(self.view_buttons(window, cx))
                            // Qt's `ObjectListPanel`: 386 px, beside the rail, under the strip
                            // and above the footer (D98).
                            .child(self.object_drawer(window, cx))
                            // Qt paints the selection card *over* the drawer: `z: 5` against
                            // the drawer's `z: 4` (`main.qml:1585` against 1513). The two share
                            // the viewport's bottom-left corner by design (D98).
                            .child(self.object_card(cx))
                            .child(self.measure_card(cx))
                            // The brush bar is the active surface while a brush is armed, so it
                            // sits above the selection card that shares the viewport's bottom
                            // edge (D221).
                            .when(matches!(self.tool, Tool::Support | Tool::Seam), |area| {
                                area.child(self.paint_bar(cx))
                            })
                            .when(self.preview.read(cx).show(), |area| {
                                area.child(self.preview_layer_slider(cx))
                                    .child(self.preview_moves_slider(cx))
                                    .child(self.preview_right_column(cx))
                            })
                            // A slider drag belongs to the 3D view, not to the 19 px track: while
                            // a handle is held, this layer takes the pointer, so a drag that
                            // outruns the handle keeps scrubbing instead of stopping where the
                            // track ends. Qt gets the same thing from a mouse-grabbing `Slider`;
                            // an element's own `on_mouse_move` is hit-tested, which is the whole
                            // difference the slider's glitch came from.
                            .when(
                                self.layer_drag.is_some() || self.moves_drag.is_some(),
                                |area| {
                                    area.child(
                                        div()
                                            .id("slider-drag-shield")
                                            .absolute()
                                            .top_0()
                                            .left_0()
                                            .size_full()
                                            .on_mouse_move(cx.listener(
                                                |this, event: &MouseMoveEvent, _window, cx| {
                                                    this.drag_slider_handles(event.position, cx);
                                                },
                                            ))
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(
                                                    |this, _: &MouseUpEvent, _window, cx| {
                                                        this.end_slider_drags(cx);
                                                    },
                                                ),
                                            ),
                                    )
                                },
                            )
                            .when(self.preset_card_open, |area| {
                                // Top-right, so it never covers the move card and never
                                // grows the workspace: a card over the viewport, not a
                                // fourth column.
                                // Qt fixes the card to the corner; the owner's rule is that a popup can
                                // be dragged and resized, so the corner is where it starts (D196).
                                let offset =
                                    self.floating.offset(crate::floating::PopupId::PresetCard);
                                area.child(
                                    div()
                                        .id("preset-card-frame")
                                        .absolute()
                                        .right(px(12.0 - offset.0))
                                        .top(px(Metrics::ROW_HEIGHT
                                            + Metrics::SPACING * 3.0
                                            + offset.1))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                |this, event: &MouseDownEvent, _window, cx| {
                                                    this.floating.grab_move(
                                                        crate::floating::PopupId::PresetCard,
                                                        event.position,
                                                    );
                                                    cx.notify();
                                                },
                                            ),
                                        )
                                        .child(self.preset_card.clone()),
                                )
                            })
                            // The card follows the tool's *fields*, not the tool: lay-on-face
                            // takes its argument from a click, so Qt shows no card for it (D138).
                            .when(!self.tool.fields().is_empty(), |area| {
                                area.child(
                                    div()
                                        .absolute()
                                        .left(px(CARD_BESIDE_RAIL))
                                        .top(px(Metrics::ROW_HEIGHT + Metrics::SPACING * 3.0))
                                        .child(self.panel.clone()),
                                )
                            }),
                    ),
            )
            .child(self.footer(cx))
            // The panel resize grip is painted in its own layer over the workspace (above the
            // sidebar and the 3D canvas, or the viewport would swallow the presses) but *under*
            // every overlay: it used to be a deferred priority-1 child of the row, which put its
            // 2 px hairline above the preset dialog, menus and cards (D215). It is not drawn
            // while Home or Device covers the workspace, or while the preset card is up: a
            // grip with nothing to resize was a loose hairline down a screen with no panel.
            .when(
                self.settings_open
                    && !self.home_open
                    && !self.device_open
                    && !self.preset_card_open,
                |root| {
                    root.child(
                        div()
                            .id("panel-grip-layer")
                            .absolute()
                            .top(px(Metrics::HEADER_HEIGHT))
                            .bottom(px(Metrics::FOOTER_HEIGHT))
                            .left_0()
                            .right_0()
                            .child(div().relative().size_full().child(self.panel_grip(cx))),
                    )
                },
            )
            // Everything floating sits over a shield, so a click beside a menu closes it instead of
            // turning the plate (D189).
            .child(self.modal_shield(cx))
            // The preset dialog is a window-level modal (Qt's Popup on Overlay.overlay with
            // `modal: true; dim: true`): its scrim covers the sidebar and the header too, and it
            // centres on the window rather than on the viewport column (D213).
            .child(self.preset_dialog(window, cx))
            .child(self.preset_combo_popup(cx))
            .child(self.preset_diff_dialog(window, cx))
            // (The popup drag shield sits above the popups below — see the end of this tree —
            // because the panels occlude the pointer, which is what stopped a menu click going
            // through to the button under it (D225).)
            // Qt's object settings popup is a window-level layer: centred over the window, with
            // no dim behind it (`dim: false`). Below the questions, above the workspace (D99).
            .child(self.machine_catalogue(cx))
            .child(self.home_screen(cx))
            .child(self.device_screen(cx))
            .child(self.object_settings_dialog(window, cx))
            .child(self.name_prompt_modal(cx))
            .child(self.text_dialog_modal(window, cx))
            .child(self.preset_popup(cx))
            .child(self.file_popup(cx))
            .child(self.page_popup(cx))
            .child(self.split_popup(cx))
            // While a popup is being dragged or resized its pointer events are taken by a shield
            // over the whole window: a menu is a small target and a drag that leaves it must keep
            // working (D196). Above the menus because they occlude the pointer (D225).
            .when(self.floating.dragging(), |root| {
                root.child(
                    gpui::deferred(
                        div()
                            .id("popup-drag-shield")
                            .occlude()
                            .absolute()
                            .inset_0()
                            .on_mouse_move(cx.listener(
                                |this, event: &MouseMoveEvent, _window, cx| {
                                    if this.floating.pointer_moved(event.position) {
                                        cx.notify();
                                    }
                                },
                            ))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                                    if this.floating.release() {
                                        cx.notify();
                                    }
                                }),
                            ),
                    )
                    .priority(1),
                )
            })
            // A window-level modal, as Qt's `ShortcutMapDialog` is: centred over the whole
            // window rather than over the viewport, which at a narrow size it would not fit.
            .child(self.shortcuts_window(cx))
            // Preferences is Qt's modal PreferencesDialog: centred, dim scrim, Done and a
            // resize grip (D232). About is the smaller centred card it always was.
            .child(self.preferences_card(window, cx))
            .child(self.modal_card(self.about_card(cx)))
            // Qt's close guard is a modal over everything, and the last thing in the tree for
            // the same reason the shortcut list is: nothing may paint over a question about
            // losing work (D96).
            .child(self.close_guard(cx))
    }
}

impl Shell {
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
                        // `*` is the primary, `+` another selected object (D87).
                        if Some(object.id) == selected {
                            "*"
                        } else if document.is_selected(object.id) {
                            "+"
                        } else {
                            ""
                        },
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
            Command::SelectMany(indices) => {
                let ids: Vec<ObjectId> = {
                    let document = self.document.read(cx);
                    indices
                        .iter()
                        .map(|index| {
                            document
                                .objects()
                                .get(index.saturating_sub(1))
                                .map(|object| object.id)
                                .ok_or_else(|| format!("there is no object {index}"))
                        })
                        .collect::<Result<Vec<ObjectId>, String>>()
                        .unwrap_or_default()
                };
                if ids.len() != indices.len() {
                    return "error there is no object with one of those numbers".to_owned();
                }
                self.document.update(cx, |document, cx| {
                    document.select(ids.first().copied());
                    for id in ids.iter().skip(1) {
                        document.toggle_selected(*id);
                    }
                    cx.notify();
                });
                format!("ok selected {}", indices.len())
            }
            Command::Shortcuts => {
                self.toggle_shortcuts(cx);
                if self.shortcuts_open {
                    "ok shortcuts open".to_owned()
                } else {
                    "ok shortcuts closed".to_owned()
                }
            }
            Command::SelectAll => {
                self.viewport.update(cx, |viewport, cx| {
                    viewport.select_everything(cx);
                });
                let count = self.document.read(cx).selections().len();
                format!("ok selected {count}")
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
            Command::Tool(name) => {
                let Some(tool) = Tool::from_id(&name) else {
                    return format!(
                        "tool takes move, rotate, scale, face, cut, measure, support, seam or none, not '{name}'"
                    );
                };
                if matches!(tool, Tool::Support | Tool::Seam) {
                    self.arm_tool(tool, cx);
                } else {
                    self.set_tool(tool, cx);
                }
                format!("ok {}", self.tool.id())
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
            Command::PresetWrite { kind } => match preset_kind(&kind) {
                Some(kind) => match self
                    .slice
                    .update(cx, |slice, cx| slice.save_preset(kind, cx))
                {
                    Ok(path) => format!("ok wrote {}", path.display()),
                    Err(reason) => format!("error {reason}"),
                },
                None => "error preset-write wants machine, process or filament".to_owned(),
            },
            Command::PresetRename { kind, to } => match preset_kind(&kind) {
                Some(kind) => match self
                    .slice
                    .update(cx, |slice, cx| slice.rename_preset(kind, &to, cx))
                {
                    Ok(path) => format!("ok renamed {}", path.display()),
                    Err(reason) => format!("error {reason}"),
                },
                None => "error preset-rename wants machine, process or filament".to_owned(),
            },
            Command::PresetDelete { kind } => match preset_kind(&kind) {
                Some(kind) => match self
                    .slice
                    .update(cx, |slice, cx| slice.delete_preset(kind, cx))
                {
                    Ok(path) => format!("ok removed {}", path.display()),
                    Err(reason) => format!("error {reason}"),
                },
                None => "error preset-delete wants machine, process or filament".to_owned(),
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
            Command::PresetCompare => self.compare_presets(cx),
            Command::PresetAddPrinter => self.toggle_add_printer(cx),
            Command::PresetChanges => {
                let page = self
                    .preset_editor
                    .as_ref()
                    .unwrap_or(&self.settings)
                    .clone();
                self.show_changes(page, cx);
                "ok changed settings".to_owned()
            }
            Command::PresetImport(path) => self.review_preset_file(Path::new(&path), cx),
            Command::PresetEditorClose => {
                self.close_preset_editor(cx);
                "ok preset editor closed".to_owned()
            }
            Command::PresetCombo(action) => match action.as_str() {
                "open" => {
                    if self.editor_kind(cx).is_none() {
                        "error open a preset editor first".to_owned()
                    } else {
                        self.open_preset_combo(cx);
                        "ok preset combo open".to_owned()
                    }
                }
                "close" => {
                    self.preset_combo.close();
                    cx.notify();
                    "ok preset combo closed".to_owned()
                }
                _ => "error preset-combo wants open or close".to_owned(),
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
            Command::Edit { name, value } => {
                self.settings_open = true;
                let opened = self.settings.update(cx, |page, cx| {
                    page.begin_edit(&name, cx);
                    let opened = page.editing_text().is_some();
                    if opened {
                        page.set_editing_text(&value);
                    }
                    opened
                });
                cx.notify();
                if opened {
                    format!("ok editing {name}")
                } else {
                    format!("error '{name}' is not an editable setting")
                }
            }
            Command::Step { name, direction } => {
                self.settings_open = true;
                self.settings
                    .update(cx, |page, cx| page.bump(&name, direction, cx));
                cx.notify();
                format!(
                    "ok {} {name}",
                    if direction > 0 {
                        "stepped up"
                    } else {
                        "stepped down"
                    }
                )
            }
            Command::Paint { x, y } => {
                let facets = self.viewport.update(cx, |viewport, cx| {
                    viewport.paint_at(gpui::point(px(x), px(y)), cx)
                });
                cx.notify();
                if facets == 0 {
                    "error nothing was painted there".to_owned()
                } else {
                    format!("ok painted {facets} facet(s)")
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
            Command::Orbit { dx, dy } => {
                self.viewport
                    .update(cx, |viewport, cx| viewport.orbit_by(dx, dy, cx));
                format!("ok orbited {dx} {dy}")
            }
            Command::Hover(name) => self.hover_control(&name, cx),
            Command::View(name) => {
                let Some(preset) = ViewPreset::ALL
                    .into_iter()
                    .find(|preset| preset.name().eq_ignore_ascii_case(&name))
                else {
                    let names: Vec<&str> = ViewPreset::ALL.iter().map(|p| p.name()).collect();
                    return format!("no view '{name}' (try {})", names.join(", "));
                };
                self.viewport
                    .update(cx, |viewport, cx| viewport.use_preset(preset, cx));
                format!("ok view {}", preset.name())
            }
            Command::Zoom(lines) => {
                self.viewport
                    .update(cx, |viewport, cx| viewport.zoom_by(lines, cx));
                format!("ok zoom {lines:+.1}")
            }
            Command::Pan { dx, dy } => {
                self.viewport
                    .update(cx, |viewport, cx| viewport.pan_by(dx, dy, cx));
                format!("ok panned {dx} {dy}")
            }
            Command::Camera => {
                let camera = self.viewport.read(cx).camera();
                let eye = camera.eye();
                let target = camera.target();
                format!(
                    "camera yaw {:.1} pitch {:.1} distance {:.1} target {:.1},{:.1},{:.1} eye {:.1},{:.1},{:.1}",
                    camera.yaw().to_degrees(),
                    camera.pitch().to_degrees(),
                    camera.distance(),
                    target.x,
                    target.y,
                    target.z,
                    eye.x,
                    eye.y,
                    eye.z
                )
            }
            Command::CameraReset => {
                self.viewport
                    .update(cx, |viewport, cx| viewport.reset_camera(cx));
                "ok camera reset".to_owned()
            }
            Command::PlaceOnBed => {
                let moved = self
                    .viewport
                    .update(cx, |viewport, cx| viewport.place_on_bed(cx));
                format!("ok {} objects moved", if moved { 1 } else { 0 })
            }
            Command::Theme(word) => {
                // No word reports the scheme; a word sets one. `next` cycles, which is what the
                // File menu's Theme row does, and a name selects a row of Preferences (D184).
                let Some(word) = word else {
                    return format!("theme {}", Theme::current(cx).scheme.label());
                };
                if word.eq_ignore_ascii_case("next") {
                    self.cycle_theme(cx);
                } else if let Some(scheme) = crate::theme::Scheme::from_slug(&word) {
                    self.use_scheme(scheme, cx);
                } else {
                    let names: Vec<&str> = crate::theme::Scheme::ALL
                        .iter()
                        .map(|scheme| scheme.slug())
                        .collect();
                    return format!("error unknown scheme '{word}' ({})", names.join(", "));
                }
                format!("theme {}", Theme::current(cx).scheme.label())
            }
            Command::Text => {
                self.open_text_dialog(cx);
                "ok text".to_owned()
            }
            Command::TextAdd(spec) => {
                // `SIZE THICKNESS TEXT...`: two numbers, then the line itself, so a script does
                // not have to quote the words it wants on the plate.
                let mut parts = spec.splitn(3, char::is_whitespace);
                let parsed = (|| {
                    let height = parts.next()?.trim().parse::<f32>().ok()?;
                    let thickness = parts.next()?.trim().parse::<f32>().ok()?;
                    let text = parts.next()?.trim().to_owned();
                    (!text.is_empty()).then_some((height, thickness, text))
                })();
                let Some((height_mm, thickness_mm, text)) = parsed else {
                    return "text-add wants SIZE THICKNESS TEXT".to_owned();
                };
                match nextlayer_hfw::text::text_object(&text, height_mm, thickness_mm, "") {
                    Ok((mesh, width, font)) => {
                        let added = self.add_text_object(text.clone(), mesh, cx);
                        match added {
                            Some(_) => format!("ok text {width:.1}mm {}", font.family),
                            None => "the plate is locked".to_owned(),
                        }
                    }
                    Err(error) => format!("text: {error}"),
                }
            }
            Command::Fuzzy => {
                self.open_fuzzy_skin(cx);
                "ok fuzzy".to_owned()
            }
            Command::Settings(location) => {
                self.settings_open = true;
                if let Some(location) = location {
                    self.settings
                        .update(cx, |page, cx| page.show_location(&location, cx));
                }
                cx.notify();
                "ok settings open".to_owned()
            }
            Command::SettingsPage(key) => {
                self.settings_open = true;
                let shown = self
                    .settings
                    .update(cx, |page, cx| page.show_page(&key, cx));
                cx.notify();
                if shown {
                    format!("ok settings page {key}")
                } else {
                    format!("error no settings page {key}")
                }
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
                // `menu file` is the header's own menu: it hangs under the `≡ File` button,
                // whose bounds `render` measures, so opening it by text works the same way
                // (nothing here can click it).
                if name == "file" {
                    self.split_menu = None;
                    self.file_menu = true;
                    cx.notify();
                    return "ok file menu".to_owned();
                }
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
                    let objects = self.document.read(cx).selections().len();
                    format!("ok duplicated {objects} {}", plural(objects))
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
            Command::Roles => {
                let preview = self.preview.read(cx);
                nextlayer_core::ToolpathRole::ALL
                    .into_iter()
                    .map(|role| {
                        format!(
                            "{} {}",
                            role.label(),
                            if preview.role_visible(role) {
                                "on"
                            } else {
                                "off"
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Command::Legend(name) => {
                if name.trim().is_empty() {
                    return "error legend wants a line type (try: roles)".to_owned();
                }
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
            Command::Option { kind, on } => {
                let Some(kind) = nextlayer_core::MoveKind::ALL
                    .into_iter()
                    .find(|entry| entry.id() == kind)
                else {
                    return format!(
                        "error unknown option '{kind}' (travel, wipe, retract, unretract, seam)"
                    );
                };
                self.preview.update(cx, |preview, cx| {
                    preview.set_kind_visible(kind, on);
                    cx.notify();
                });
                cx.notify();
                format!("ok option {} {}", kind.id(), if on { "on" } else { "off" })
            }
            Command::Kinds => {
                let preview = self.preview.read(cx);
                if preview.toolpath().is_none() {
                    return "error nothing sliced yet".to_owned();
                }
                preview
                    .kind_counts()
                    .into_iter()
                    .map(|(kind, count)| format!("{} {count}", kind.id()))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            Command::Home => {
                self.open_home(cx);
                "ok home".to_owned()
            }
            Command::Catalogue(state) => match state.as_str() {
                "open" => {
                    self.open_catalogue(cx);
                    "ok catalogue open".to_owned()
                }
                "close" | "shut" => {
                    self.close_catalogue(cx);
                    "ok catalogue shut".to_owned()
                }
                other => format!("catalogue takes open or close, not '{other}'"),
            },
            Command::PrinterSet(address) => {
                // The Connect button's model action, addressable without a pointer: a bare host
                // means the page on 80 and the API on 7125, exactly as the field's own normaliser
                // will decide (D148).
                let (host, port) = match address.rsplit_once(':') {
                    Some((host, port))
                        if !host.is_empty() && port.chars().all(|c| c.is_ascii_digit()) =>
                    {
                        (host.to_owned(), port.to_owned())
                    }
                    _ => (address.clone(), String::new()),
                };
                if host.trim().is_empty() {
                    return "error printer set wants an address".to_owned();
                }
                let mut config = crate::printer::Config::load();
                config.host = host.clone();
                config.port = port.clone();
                if config.kind.trim().is_empty() {
                    config.kind = "Moonraker".to_owned();
                }
                if let Err(error) = config.save() {
                    return format!("error could not store the printer: {error}");
                }
                cx.notify();
                format!("ok printer {}:{}", config.host, config.api_port())
            }

            Command::Screen(name) => match name.trim().to_lowercase().as_str() {
                "home" => {
                    self.open_home(cx);
                    "ok mode home".to_owned()
                }
                "device" => {
                    self.open_device(cx);
                    "ok mode device".to_owned()
                }
                other => format!("error mode has no screen '{other}'"),
            },
            Command::PageInput(command) => {
                let Some(page) = self.page.as_mut() else {
                    return "error the page is not open — press Device first".to_owned();
                };
                let mut parts = command.splitn(2, ' ');
                let verb = parts.next().unwrap_or_default();
                let argument = parts.next().unwrap_or_default().trim();
                match verb {
                    "info" => {
                        let bounds = self.page_bounds.get();
                        let laid_out = page.size();
                        let (paints, seconds) = page.paint_stats();
                        let rate = if seconds > 0.0 {
                            format!("{:.1} fps", paints as f64 / seconds)
                        } else {
                            "no frames yet".to_owned()
                        };
                        let popup = match page.popup_place() {
                            Some((at, size)) => {
                                format!("popup {}x{} at {},{}", size.0, size.1, at.0, at.1)
                            }
                            None => "no popup".to_owned(),
                        };
                        let state = format!(
                            "{}{}{}",
                            if page.loading() { "loading " } else { "" },
                            match page.load_error() {
                                Some(error) => format!("error \"{error}\" "),
                                None => String::new(),
                            },
                            page.stopped().unwrap_or_default(),
                        );
                        format!(
                            "page {}x{} at {} (scale {:.2}, zoom {:.2}), url {}, now {}, {} frame(s) in {:.1} s = {}, {}, {}",
                            laid_out.0,
                            laid_out.1,
                            match bounds {
                                Some(bounds) => format!(
                                    "{:.0}x{:.0}",
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height)
                                ),
                                None => "unmeasured".to_owned(),
                            },
                            page.scale(),
                            page.zoom(),
                            page.url(),
                            page.location().unwrap_or_else(|| "unknown".to_owned()),
                            paints,
                            seconds,
                            rate,
                            popup,
                            if state.trim().is_empty() {
                                "loaded".to_owned()
                            } else {
                                state.trim_end().to_owned()
                            },
                        )
                    }
                    "click" => {
                        let mut numbers = argument.split_whitespace();
                        match (numbers.next(), numbers.next()) {
                            (Some(x), Some(y)) => match (x.parse::<f32>(), y.parse::<f32>()) {
                                (Ok(x), Ok(y)) => {
                                    page.click(x, y);
                                    format!("ok page click {x} {y}")
                                }
                                _ => "error page click wants two numbers".to_owned(),
                            },
                            _ => "error page click wants X Y".to_owned(),
                        }
                    }
                    "scroll" => match argument.parse::<f32>() {
                        Ok(lines) => {
                            page.scroll(lines);
                            format!("ok page scroll {lines}")
                        }
                        Err(_) => "error page scroll wants a number".to_owned(),
                    },
                    "go" => {
                        page.navigate(argument);
                        format!("ok page go {argument}")
                    }
                    "reload" => {
                        page.reload();
                        "ok page reload".to_owned()
                    }
                    "zoom" => match argument.parse::<f32>() {
                        // `page zoom 0.8` is absolute; the wheel is relative. Both go through
                        // `zoom_page` so the value is stored once (D166).
                        Ok(factor) if factor > 0.0 => {
                            let step = factor / page_zoom_now(&self.page_zoom);
                            self.zoom_page(step, cx);
                            format!("ok page zoom {factor}")
                        }
                        _ => "error page zoom wants a factor, like 0.8".to_owned(),
                    },
                    "eval" => {
                        page.eval(argument);
                        // The answer arrives in the page's own address a moment later: `page info`
                        // prints it as the `now` field.
                        format!("ok page eval {argument}")
                    }
                    "type" => {
                        page.type_text(argument);
                        format!("ok page type {argument}")
                    }
                    "key" => {
                        page.key(argument);
                        format!("ok page key {argument}")
                    }
                    other => format!("error page wants click, scroll, type or key, not '{other}'"),
                }
            }
            Command::Page => {
                self.open_printer_page(cx);
                self.notice.clone().unwrap_or_else(|| "ok page".to_owned())
            }
            Command::Send(start_print) => {
                self.send_to_printer(start_print, cx);
                // The upload runs on the background executor; the answer says whether it started,
                // and presses while one is in flight are refused with their own notice.
                if self.upload.is_some() {
                    format!(
                        "ok sending{}",
                        if start_print { " and printing" } else { "" }
                    )
                } else {
                    format!(
                        "error {}",
                        self.notice
                            .clone()
                            .unwrap_or_else(|| "the upload did not start".to_owned())
                    )
                }
            }
            Command::Device(word) => match word.split_once(' ').map(|(a, b)| (a, b.trim())) {
                None if word.is_empty() || word == "open" => {
                    self.open_device(cx);
                    "ok device open".to_owned()
                }
                None if word == "close" => {
                    self.close_device(cx);
                    "ok device closed".to_owned()
                }
                None if word == "state" => {
                    // Synchronous, like the printer verb: a script asking what the panel says
                    // wants the answer now, not what the five-second ticker will leave behind.
                    let link = crate::printer::link();
                    let reach = link.reach();
                    let files = match link.files() {
                        Ok(files) => format!("{} file(s) in gcodes", files.len()),
                        Err(reason) => format!("files unavailable: {reason}"),
                    };
                    match reach.failure {
                        Some(reason) => format!(
                            "{}
{}
{files}",
                            reach.line, reason
                        ),
                        None => format!(
                            "{}
{files}",
                            reach.line
                        ),
                    }
                }
                Some(("connect", address)) => {
                    let before = crate::printer::Config::load();
                    self.device_connect(address.to_owned(), cx);
                    let after = crate::printer::Config::load();
                    if after == before && address.trim().is_empty() {
                        "error device connect wants an address".to_owned()
                    } else {
                        format!("ok device connect {}:{}", after.host, after.api_port())
                    }
                }
                // A control verb comes alone - `device pause` - so it matches before the
                // word is split, and the same arm covers `device pause extra` harmlessly.
                _ if crate::printer::Control::from_word(
                    word.split_whitespace().next().unwrap_or_default(),
                )
                .is_some() =>
                {
                    // Synchronous like `device state`: the press has to have happened by the
                    // time a script reads the answer, and a control POST is one small request
                    // (D180).
                    let verb = word.split_whitespace().next().unwrap_or_default();
                    let action = crate::printer::Control::from_word(verb).expect("checked above");
                    match crate::printer::link().control(action) {
                        Ok(()) => format!("ok {}", action.done()),
                        Err(reason) => format!("error {reason}"),
                    }
                }
                _ => format!(
                    "error device wants open, close, state, connect HOST, pause, resume or cancel, not '{word}'"
                ),
            },
            Command::Printer => {
                // One GET, on the caller's thread: the Device screen asks this every five
                // seconds while it is visible, and Qt's link is synchronous for the same reason
                // (D148). Two seconds of patience, then the reference's own sentence.
                crate::printer::link().status_line()
            }
            Command::LegendRows(word) => {
                // A look that depends on how many rows the legend shows cannot be reproduced
                // from a photograph, so the fold is addressable like the view is (D108, D147).
                let expanded = match word.trim().to_lowercase().as_str() {
                    "all" | "open" | "expanded" | "on" => true,
                    "folded" | "few" | "short" | "off" => false,
                    other => {
                        return format!("error legend-rows wants all or folded, not '{other}'");
                    }
                };
                self.legend_rows_expanded = expanded;
                cx.notify();
                format!("ok legend-rows {}", if expanded { "all" } else { "folded" })
            }
            Command::Panel(word) => {
                // The dock side and the width are a look, so both are addressable: a capture of
                // the panel on the right cannot be produced with a pointer this harness cannot
                // place (D185).
                let mut parts = word.split_whitespace();
                match parts.next().unwrap_or("") {
                    "left" => {
                        self.set_panel_on_left(true, cx);
                        "ok panel left".to_owned()
                    }
                    "right" => {
                        self.set_panel_on_left(false, cx);
                        "ok panel right".to_owned()
                    }
                    "width" => match parts.next().map(str::parse::<f32>) {
                        Some(Ok(width)) => {
                            self.panel_width = width.clamp(
                                crate::theme::PANEL_MIN_WIDTH,
                                crate::theme::PANEL_MAX_WIDTH,
                            );
                            crate::theme::set_panel_width(self.panel_width);
                            cx.notify();
                            format!("ok panel width {:.0}", self.panel_width)
                        }
                        Some(Err(_)) | None => "error panel width wants a number".to_owned(),
                    },
                    _ => format!("error panel wants left, right or width N, not '{word}'"),
                }
            }
            Command::Preferences(word) => {
                // The card is a look, so it is addressable: a capture of Preferences cannot be
                // produced without a pointer otherwise (D184).
                match word.trim().to_lowercase().as_str() {
                    "" | "open" => {
                        self.preferences_open = true;
                        self.preferences_needs_focus = true;
                        self.preferences_import = None;
                        self.about_open = false;
                        cx.notify();
                        "ok preferences open".to_owned()
                    }
                    "close" | "shut" => {
                        self.close_preferences(cx);
                        "ok preferences closed".to_owned()
                    }
                    other => format!("error preferences wants open or close, not '{other}'"),
                }
            }
            Command::About(word) => match word.trim().to_lowercase().as_str() {
                "" | "open" => {
                    self.about_open = true;
                    if self.preferences_open {
                        self.close_preferences(cx);
                    }
                    cx.notify();
                    "ok about open".to_owned()
                }
                "close" | "shut" => {
                    self.about_open = false;
                    cx.notify();
                    "ok about closed".to_owned()
                }
                other => format!("error about wants open or close, not '{other}'"),
            },
            Command::LegendOptions(word) => {
                // The Options fold changes how tall the card is, which is a look, so it is
                // addressable by name for the same reason the row fold is (D108, D182).
                let open = match word.trim().to_lowercase().as_str() {
                    "open" | "on" | "shown" | "all" => true,
                    "shut" | "closed" | "off" | "folded" => false,
                    other => {
                        return format!("error legend-options wants open or shut, not '{other}'");
                    }
                };
                self.legend_options_open = open;
                if open {
                    self.legend_scroll.scroll_to_bottom();
                }
                cx.notify();
                format!("ok legend-options {}", if open { "open" } else { "shut" })
            }
            Command::LegendView(name) => {
                let Some(view) = LegendValue::from_id(&name) else {
                    return format!(
                        "error unknown view '{name}' (feature, height, width, speed, fan, temperature, flow, time, time-log)"
                    );
                };
                self.preview.update(cx, |preview, cx| {
                    preview.set_legend_view(view);
                    cx.notify();
                });
                self.legend_view_open = false;
                cx.notify();
                format!("ok legend-view {} ({})", view.id(), view.label())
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
            Command::Mode(preview) => {
                self.home_open = false;
                self.close_device(cx);
                // Only the preview needs something sliced; switching back to the model (or
                // leaving Home before the first slice) is always allowed (D211).
                if preview && self.preview.read(cx).toolpath().is_none() {
                    return "error nothing sliced yet".to_owned();
                }
                if self.preview.read(cx).show() != preview {
                    self.viewport
                        .update(cx, |viewport, cx| viewport.toggle_preview(cx));
                }
                cx.notify();
                format!("ok {} shown", if preview { "preview" } else { "model" })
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
            Command::ObjectsPanel(state) => match state.to_ascii_lowercase().as_str() {
                "open" => {
                    self.set_object_list(true, cx);
                    "ok objects-panel open".to_owned()
                }
                "close" | "shut" => {
                    self.set_object_list(false, cx);
                    "ok objects-panel shut".to_owned()
                }
                "toggle" => {
                    self.toggle_object_list(cx);
                    format!(
                        "ok objects-panel {}",
                        if self.object_list_is_open() {
                            "open"
                        } else {
                            "shut"
                        }
                    )
                }
                other => format!("objects-panel takes open, close or toggle, not '{other}'"),
            },
            Command::Visible { index, on } => {
                let Some(id) = self.object_by_row(index, cx) else {
                    return format!("no object {index}");
                };
                self.set_object_visible(id, on, cx);
                format!("ok object {index} {}", if on { "shown" } else { "hidden" })
            }
            Command::RenameObject { index, name } => {
                let Some(id) = self.object_by_row(index, cx) else {
                    return format!("no object {index}");
                };
                let renamed = self.document.update(cx, |document, cx| {
                    let renamed = document.rename_object(id, &name);
                    if renamed {
                        cx.notify();
                    }
                    renamed
                });
                match renamed {
                    true => format!("ok object {index} named {name}"),
                    false => format!("error object {index} was already called that"),
                }
            }
            Command::Centre => {
                self.centre_selection(cx);
                "ok centred the selection".to_owned()
            }
            Command::Scale { factor } => {
                let Some(id) = self.document.read(cx).selection() else {
                    return "error nothing is selected".to_owned();
                };
                let Some(mut placement) = self
                    .document
                    .read(cx)
                    .object(id)
                    .map(|object| object.placement)
                else {
                    return "error nothing is selected".to_owned();
                };
                placement.scale = glam::Vec3::splat(factor);
                if !placement.is_valid() {
                    return "error a zero or negative scale cannot be applied".to_owned();
                }
                let changed = self.document.update(cx, |document, cx| {
                    let changed = document.set_placement(id, placement);
                    if changed {
                        cx.notify();
                    }
                    changed
                });
                if changed {
                    format!("ok scaled to {factor:.2}")
                } else {
                    "error nothing changed".to_owned()
                }
            }
            Command::ObjectSettings(state) => match state.to_ascii_lowercase().as_str() {
                "open" => {
                    self.open_object_settings(cx);
                    if self.object_settings_is_open() {
                        "ok object-settings open".to_owned()
                    } else {
                        "error no object is selected".to_owned()
                    }
                }
                "close" | "shut" => {
                    self.close_object_settings(cx);
                    "ok object-settings shut".to_owned()
                }
                "toggle" => {
                    if self.object_settings_is_open() {
                        self.close_object_settings(cx);
                    } else {
                        self.open_object_settings(cx);
                    }
                    if self.object_settings_is_open() {
                        "ok object-settings open".to_owned()
                    } else {
                        "error no object is selected".to_owned()
                    }
                }
                "layers" => {
                    self.open_object_layer_heights(cx);
                    if self.object_settings_is_open() {
                        "ok object-settings layers".to_owned()
                    } else {
                        "error no object is selected".to_owned()
                    }
                }
                other => {
                    format!("object-settings takes open, close, toggle or layers, not '{other}'")
                }
            },
            Command::ObjectSetting { key, value } => {
                let Some(id) = self.document.read(cx).selection() else {
                    return "error no object is selected".to_owned();
                };
                let mut checked = nextlayer_hfw::settings::Overrides::new();
                if let Err(reason) = checked.set(&key, &value) {
                    return format!("error {reason}");
                }
                let normalised = checked.get(&key).unwrap_or(&value).to_owned();
                if self.document.update(cx, |document, cx| {
                    let changed = document.set_object_setting(id, &key, &normalised);
                    if changed {
                        cx.notify();
                    }
                    changed
                }) {
                    format!("ok {key} = {normalised}")
                } else {
                    "error the plate is locked, or nothing changed".to_owned()
                }
            }
            Command::ObjectReset(key) => {
                let Some(id) = self.document.read(cx).selection() else {
                    return "error no object is selected".to_owned();
                };
                if self.document.update(cx, |document, cx| {
                    let changed = document.clear_object_setting(id, &key);
                    if changed {
                        cx.notify();
                    }
                    changed
                }) {
                    format!("ok {key} back to the plate's")
                } else {
                    format!("error {key} was not overridden")
                }
            }
            Command::ObjectBand { from, to, height } => {
                let Some(id) = self.document.read(cx).selection() else {
                    return "error no object is selected".to_owned();
                };
                let Some(base) = self.slice.read(cx).layer_height_mm() else {
                    return "error no profile is in force: there is no base layer height"
                        .to_owned();
                };
                let applied = self.document.update(cx, |document, cx| {
                    let applied = document.set_layer_height_band(id, from, to, height, base);
                    if applied {
                        cx.notify();
                    }
                    applied
                });
                if applied {
                    format!("ok band {from}–{to} mm at {height} mm")
                } else {
                    "error the band is empty or lies outside the object".to_owned()
                }
            }
            Command::ObjectUniform => {
                let Some(id) = self.document.read(cx).selection() else {
                    return "error no object is selected".to_owned();
                };
                let cleared = self.document.update(cx, |document, cx| {
                    let changed = document.set_layer_heights(id, Vec::new());
                    if changed {
                        cx.notify();
                    }
                    changed
                });
                if cleared {
                    "ok back to the printer's layer height".to_owned()
                } else {
                    "error this object has no profile of its own".to_owned()
                }
            }
            Command::CloseGuard(answer) => {
                if !self.close_guard_open {
                    return "error the close guard is not open".to_owned();
                }
                match answer.to_ascii_lowercase().as_str() {
                    "cancel" => {
                        self.cancel_close_guard(cx);
                        "ok cancelled".to_owned()
                    }
                    "discard" => {
                        self.discard_and_close(cx);
                        "ok discarded".to_owned()
                    }
                    "save" => {
                        // A known file is written here and now, so the answer means the file;
                        // with nowhere to write, the dialog needs a `Window` and the next frame
                        // opens it.
                        if self.slice.read(cx).saved_project().is_some() {
                            if self.save_project_and_close(cx) {
                                "ok saved and closing".to_owned()
                            } else {
                                "error could not save: see the status line".to_owned()
                            }
                        } else {
                            self.close_guard_wants_save = true;
                            cx.notify();
                            "ok opening the save dialog".to_owned()
                        }
                    }
                    other => format!("no close-guard answer '{other}' (try save, discard, cancel)"),
                }
            }
            Command::Quit => {
                if self.close_requested(cx) {
                    self.close_allowed = true;
                    self.close_now = true;
                    // The window goes on the next frame, where a `Window` is in hand — a
                    // command sent from the control task does not redraw by itself.
                    cx.notify();
                    return "ok quitting".to_owned();
                }
                "ok shown close guard".to_owned()
            }
        }
    }

    /// A file that opened: if it was a **project**, it is now what the file on disk holds, and it
    /// is the file "save and close" writes back to (D96).
    ///
    /// A model is not a project: importing a Benchy is unsaved work from the first frame, which is
    /// what the close guard is for.
    fn note_opened(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !nextlayer_hfw::project::is_container(path) {
            return;
        }
        self.document.update(cx, |document, cx| {
            document.mark_saved();
            cx.notify();
        });
        self.slice.update(cx, |slice, _| slice.note_project(path));
    }

    /// The object at a 1-based row of the drawer, for the control channel: the same order the
    /// rows are drawn in, so a script names what a person would point at.
    fn object_by_row(&self, row: usize, cx: &App) -> Option<ObjectId> {
        if row == 0 {
            return None;
        }
        self.document
            .read(cx)
            .objects()
            .get(row - 1)
            .map(|object| object.id)
    }

    /// The move tool's name, for the control channel.
    fn tool_move_name(&self) -> &'static str {
        self.tool.id()
    }

    /// One line per fact about the window, for `state`.
    fn state_text(&self, cx: &App) -> String {
        let document = self.document.read(cx);
        let slice = self.slice.read(cx);
        let bed = document.bed();
        format!(
            "theme {}\nmachine {}\nprocess {}\nfilament {}\nprofile {}\nplates {}\nplate {}\nactive {}\nobjects {}\nhidden {}\nselection {}\nbed {:.0}x{:.0}\nsettings {}\nlocation {}\ntool {}\ncard {}\nslice {}\noverrides {}\npreview {}\nlegend-view {}\nmodified {}\nclose-guard {}\nobjects-panel {}\nobject-settings {}\nobject-overrides {}\nlayer-bands {}\ntext-dialog {}\ncamera {}",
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
                .objects()
                .iter()
                .filter(|object| !object.visible)
                .count(),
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
            self.preview.read(cx).legend_view().id(),
            if document.modified() { "yes" } else { "no" },
            if self.close_guard_open {
                "open"
            } else {
                "shut"
            },
            if self.object_list_open {
                "open"
            } else {
                "shut"
            },
            if self.object_settings_is_open() {
                "open"
            } else {
                "shut"
            },
            document
                .selected()
                .map(|object| object.settings.override_count())
                .unwrap_or(0),
            document
                .selected()
                .map(|object| object.settings.layer_heights.len())
                .unwrap_or(0),
            if self.text_dialog_open {
                "open"
            } else {
                "shut"
            },
            {
                let camera = self.viewport.read(cx).camera();
                format!(
                    "yaw {:.1} pitch {:.1} distance {:.1}",
                    camera.yaw().to_degrees(),
                    camera.pitch().to_degrees(),
                    camera.distance()
                )
            },
        )
    }

    /// Arms a tool, or disarms it when it is already armed (D100).
    ///
    /// Qt's `runTool` does the same: `arming = root.activeTool !== id`, so pressing the tool that
    /// is already armed puts it away. The card follows the tool, and the viewport draws axis
    /// handles for the move tool only — `Viewport.qml:777` gates its gizmo on `moveEnabled`, and
    /// rotate and scale take numbers, not drags.
    pub fn arm_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        let next = if self.tool == tool { Tool::None } else { tool };
        if matches!(next, Tool::Support | Tool::Seam) {
            let Some(id) = self.document.read(cx).selection() else {
                self.say("select an object first".to_string(), cx);
                cx.notify();
                return;
            };
            self.paint_target = Some(id);
            let channel = if next == Tool::Support {
                PaintChannel::Support
            } else {
                PaintChannel::Seam
            };
            if self.paint.kind != channel {
                self.paint.kind = channel;
                self.paint.mode = PaintMode::Enforce;
            }
        }
        self.set_tool(next, cx);
    }

    /// Sets the armed tool outright, with no toggle, for the channel and the card's close button.
    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.tool == tool {
            return;
        }
        if !matches!(tool, Tool::Support | Tool::Seam) {
            self.paint_target = None;
        }
        self.tool = tool;
        self.panel.update(cx, |panel, cx| panel.set_tool(tool, cx));
        let measure_on = tool == Tool::Measure;
        let move_on = tool == Tool::Move;
        let face_on = tool == Tool::Face;
        self.viewport.update(cx, |viewport, cx| {
            viewport.set_move_tool(move_on, cx);
            viewport.set_face_tool(face_on, cx);
            viewport.set_measure_tool(measure_on, cx);
        });
        self.sync_paint(cx);
        let paint_name = self.paint_target.and_then(|id| {
            self.document
                .read(cx)
                .object(id)
                .map(|object| object.name.clone())
        });
        self.say(
            match tool {
                Tool::None => "tool off".to_string(),
                Tool::Move => "move tool: drag an axis handle, or drag the model".to_string(),
                Tool::Rotate => "rotate tool: type the angles, in degrees".to_string(),
                Tool::Scale => "scale tool: type the uniform factor".to_string(),
                // Qt's own status line while the tool is armed (main.qml:959).
                Tool::Face => "click a face to lay it on the bed".to_string(),
                Tool::Measure => {
                    "measure: click two points, on the model or on the bed".to_string()
                }
                // Qt's hint for the tool (main.qml:407).
                Tool::Cut => "cut the object at a Z plane".to_string(),
                Tool::Support => match paint_name {
                    Some(name) => format!("painting support — drag on {name}"),
                    None => "painting support — drag on the model".to_string(),
                },
                Tool::Seam => match paint_name {
                    Some(name) => format!("painting seam — drag on {name}"),
                    None => "painting seam — drag on the model".to_string(),
                },
            },
            cx,
        );
        cx.notify();
    }

    /// Arms or disarms the move tool: axis handles, the numeric card, and the accent.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn toggle_move_tool(&mut self, cx: &mut Context<Self>) {
        self.arm_tool(Tool::Move, cx);
    }

    /// Whether the move tool is armed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn move_tool(&self) -> bool {
        self.tool == Tool::Move
    }

    /// Opens a scope's settings dialog. Printer and Filament show it from their sidebar
    /// gear; Process does not, because in OrcaSlicer the side panel *is* the process page.
    pub fn open_preset_editor(&mut self, kind: PresetKind, cx: &mut Context<Self>) {
        let location = kind.location().to_owned();
        // A confirm is about the preset that was on screen when it was pressed.
        self.preset_delete_confirm = false;
        self.preset_file = None;
        self.preset_file_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.preset_diff = None;
        self.add_printer = None;
        self.preset_combo.reset();
        self.preset_dialog_grip_hover = false;
        // Qt's `openOn`: a preset this application wrote opens on its own name; one that
        // ships with the store opens on a free copy name, so saving needs no second dialog.
        self.preset_name_focused = false;
        let initial = {
            let slice = self.slice.read(cx);
            let current = slice.preset_name(kind).to_owned();
            if slice.preset_is_own(kind) {
                current
            } else {
                let taken = slice.preset_names_for(kind);
                let mut candidate = format!("{current} copy");
                let mut suffix = 2;
                while taken.iter().any(|name| name == &candidate) {
                    candidate = format!("{current} copy {suffix}");
                    suffix += 1;
                }
                candidate
            }
        };
        self.preset_name = crate::text_field::TextField::starting_from(initial);
        match self.preset_editor.clone() {
            Some(page) => page.update(cx, |page, cx| page.as_compact(&location, cx)),
            None => {
                let slice = self.slice.clone();
                let page = cx.new(|cx| {
                    let mut page = SettingsPage::new(cx, slice);
                    page.as_compact(&location, cx);
                    page
                });
                Self::watch_changes(&page, cx);
                self.preset_editor = Some(page);
            }
        }
        cx.notify();
    }

    /// Closes the preset dialog.
    pub fn close_preset_editor(&mut self, cx: &mut Context<Self>) {
        self.preset_name_focused = false;
        self.preset_file = None;
        self.preset_file_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        self.preset_diff = None;
        self.add_printer = None;
        self.preset_combo.reset();
        self.preset_dialog_grip_hover = false;
        if self.preset_editor.take().is_some() {
            cx.notify();
        }
    }

    /// Whether the preset dialog is showing.
    pub fn preset_editor_open(&self) -> bool {
        self.preset_editor.is_some()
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
                self.say(format!("'{location}' is not a preset scope"), cx);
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
    /// Docks the settings sidebar on the left or the right, and remembers it.
    ///
    /// Qt's `panelOnLeft` (`main.qml:23`), which its Preferences toggles and which survives a
    /// restart. The width is not touched: a docked-on-the-right panel keeps the width it was
    /// dragged to (D185).
    pub fn set_panel_on_left(&mut self, left: bool, cx: &mut Context<Self>) {
        self.panel_on_left = left;
        crate::theme::set_panel_on_left(left);
        self.say(
            if left {
                "the settings panel is docked on the left".to_owned()
            } else {
                "the settings panel is docked on the right".to_owned()
            },
            cx,
        );
        cx.notify();
    }
    /// Chooses one colour scheme by name, which is what the Preferences list does.
    ///
    /// The File menu's Theme entry cycles; this sets a particular one, because a list of seven
    /// with a checkmark beside the current is only honest if pressing a row selects that row.
    pub fn use_scheme(&mut self, scheme: crate::theme::Scheme, cx: &mut Context<Self>) {
        let theme = Theme::new(scheme);
        eprintln!("nextlayer: theme {}", theme.scheme.label());
        theme.save();
        cx.set_global(theme);
        cx.refresh_windows();
        cx.notify();
    }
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
/// "1 object" or "3 objects": the messages the control channel answers with name a count.
fn plural(count: usize) -> &'static str {
    if count == 1 { "object" } else { "objects" }
}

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
    use super::menus::{SendTo, split_entries, split_entries_with_host};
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
    fn the_orca_preset_sections_collapse_from_their_headers() {
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.panel_on_left = true;
            shell.panel_width = crate::theme::DEFAULT_PANEL_WIDTH;
            shell.settings_open = true;
            cx.notify();
        });
        window.draw();
        window.read(|shell, _| {
            assert_eq!(shell.preset_sections_open, [true; 3]);
        });
        // The first section header (Printer) sits below the 56 px header and 22 px padding.
        let header = gpui::point(px(100.), px(95.));
        window.simulate_click(header, MouseButton::Left);
        window.draw();
        window.read(|shell, _| {
            assert!(
                !shell.preset_sections_open[0],
                "a press on the Printer header did not collapse it"
            );
            assert!(shell.preset_sections_open[1], "Filament collapsed too");
            assert!(shell.preset_sections_open[2], "Process collapsed too");
        });
        window.simulate_click(header, MouseButton::Left);
        window.draw();
        window.read(|shell, _| {
            assert!(
                shell.preset_sections_open[0],
                "a second press did not expand it"
            );
        });
    }

    #[test]
    fn preferences_opens_as_qt_s_modal_and_escape_shuts_it() {
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::Preferences("open".to_owned()), cx),
                "ok preferences open"
            );
        });
        window.draw();
        window.draw();
        window.read(|shell, _| assert!(shell.preferences_open));
        window.simulate_keystroke("escape");
        window.draw();
        window.read(|shell, _| {
            assert!(
                !shell.preferences_open,
                "Escape did not close the Preferences dialog"
            );
        });
    }

    #[test]
    fn the_viewport_honours_the_bed_grid_and_field_of_view_preferences() {
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.viewport.update(cx, |viewport, cx| {
                viewport.set_show_bed(false, cx);
                viewport.set_show_grid(false, cx);
                viewport.set_field_of_view_deg(72.0, cx);
            });
        });
        window.read(|shell, cx| {
            let viewport = shell.viewport.read(cx);
            assert!(!viewport.shows_bed());
            assert!(!viewport.shows_grid());
            assert!((viewport.camera().fov_y_deg() - 72.0).abs() < 1e-4);
            let scene = viewport.scene_for_test(800.0, 600.0, cx);
            assert!(
                scene.grid.is_empty(),
                "the grid preference did not reach the scene"
            );
        });
    }

    #[test]
    fn the_model_screen_can_be_shown_before_anything_is_sliced() {
        // Only the preview needs a slice: leaving Home for the model before the first slice
        // used to answer "nothing sliced yet" and stay on Home (D211).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.home_open = true;
            assert_eq!(shell.execute(Command::Mode(false), cx), "ok model shown");
            assert!(!shell.home_open);
            assert!(
                shell
                    .execute(Command::Mode(true), cx)
                    .starts_with("error nothing sliced yet")
            );
        });
    }

    #[test]
    fn the_settings_strips_list_glyph_opens_the_object_drawer() {
        // Qt's third tail button on the settings strip is the object drawer (D211).
        let (_app, mut window) = open_shell();
        let emit = |window: &mut gpui::TestAppWindow<Shell>| {
            window.update(|shell, _window, cx| {
                let page = shell.settings.clone();
                page.update(cx, |_, cx| cx.emit(crate::settings_page::ShowObjects));
            });
            window.draw();
        };
        assert!(!window.read(|shell, _| shell.object_list_is_open()));
        emit(&mut window);
        assert!(window.read(|shell, _| shell.object_list_is_open()));
        emit(&mut window);
        assert!(!window.read(|shell, _| shell.object_list_is_open()));
    }

    #[test]
    fn the_send_rows_need_both_a_host_and_a_file() {
        // Qt's PrintHostDialog offers Send and Send-and-print. Here they are two rows, and both
        // are pressable only when there is a host to send to and a slice to send (D150).
        let no_host = split_entries_with_host(
            SplitMenu::Export,
            1,
            true,
            false,
            true,
            false,
            SendTo {
                host: "",
                can_send: false,
            },
        );
        assert_eq!(no_host[1].2, "no printer host yet");
        assert!(!no_host[1].3, "send was pressable with no host");
        assert!(!no_host[2].3, "send-and-print was pressable with no host");

        let nothing_sliced = split_entries_with_host(
            SplitMenu::Export,
            1,
            true,
            false,
            false,
            false,
            SendTo {
                host: "10.0.0.22",
                can_send: false,
            },
        );
        assert_eq!(nothing_sliced[1].2, "slice the plate first");
        assert!(!nothing_sliced[1].3);

        let ready = split_entries_with_host(
            SplitMenu::Export,
            1,
            true,
            false,
            true,
            false,
            SendTo {
                host: "10.0.0.22",
                can_send: true,
            },
        );
        assert_eq!(ready[1].0, "export-send");
        assert_eq!(ready[2].0, "export-send-print");
        assert!(
            ready[1].3 && ready[2].3,
            "the send rows were dead with a host and a file"
        );
        assert_eq!(ready[1].2, "the stored printer");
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
    fn the_moves_slider_ticks_are_qt_s_own_rule() {
        // Qt's `MovesSlider`: one tick per move at `positionOf(index / (count - 1))`, and
        // only while the layer has at most 240 moves (`tickCount <= 240`); 371 draws none.
        let width = 400.0;
        let left = Shell::moves_x(width, 0.0);
        let right = Shell::moves_x(width, 1.0);

        let few = Shell::move_tick_positions(width, 231);
        assert_eq!(few.len(), 231, "one tick per move under the limit");
        assert!(
            (few[0] - left).abs() < 1e-3,
            "first tick at the left handle"
        );
        assert!(
            (few[230] - right).abs() < 1e-3,
            "last tick at the right handle"
        );
        assert!(few.windows(2).all(|pair| pair[1] > pair[0]));

        assert_eq!(Shell::move_tick_positions(width, 240).len(), 240);
        assert!(Shell::move_tick_positions(width, 241).is_empty());
        assert!(Shell::move_tick_positions(width, 371).is_empty());
        assert!(Shell::move_tick_positions(width, 0).is_empty());

        // A one-move layer sits at the right end, as Qt's `tickCount > 1` fallback does.
        let one = Shell::move_tick_positions(width, 1);
        assert_eq!(one.len(), 1);
        assert!((one[0] - right).abs() < 1e-3);
    }

    /// Four layers of two beads, for the slider tests: enough to have a middle layer.
    fn short_toolpath() -> nextlayer_core::Toolpath {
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
    fn the_text_command_opens_the_dialog_and_adds_a_line_as_one_object() {
        // Qt: the rail's `text` tool opens `textDialog` (`main.qml:1023-1026`) and the dialog's
        // add puts a `text` object on the plate (`PlateDocument.cpp:548-566`). Nothing on this
        // machine can type into it, so the same two steps are named on the channel (D200).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            assert_eq!(shell.execute(Command::Text, cx), "ok text");
            assert!(shell.text_dialog_open, "the dialog is up");
            assert!(shell.text_dialog_needs_focus, "and asks for the keyboard");

            let said = shell.execute(Command::TextAdd("6 1.0 NL".to_owned()), cx);
            assert!(said.starts_with("ok text"), "{said}");
            let document = shell.document.read(cx);
            let object = document
                .objects()
                .iter()
                .find(|object| object.name.starts_with("text"))
                .expect("the line is on the plate");
            assert_eq!(object.name, "text: NL", "named and labelled as Qt does");
            let (low, high) = object.world_bounds();
            // 6 mm text with the machine's first font: a solid, standing on the bed, and inside
            // the plate's usable area because the placement centres it there.
            assert!((low.z).abs() < 0.001, "it stands on the bed: z = {}", low.z);
            assert!(
                high.z - low.z > 0.05,
                "an extruded line has thickness: {} mm",
                high.z - low.z
            );
            let bed = document.bed();
            assert!(
                low.x >= -0.001 && high.x <= bed.width_mm + 0.001,
                "inside the bed in X"
            );
            assert!(
                low.y >= -0.001 && high.y <= bed.depth_mm + 0.001,
                "inside the bed in Y"
            );
            assert_eq!(
                document.selection(),
                Some(object.id),
                "the new line is selected"
            );
        });
    }

    #[test]
    fn a_second_line_lands_beside_the_first_rather_than_on_top_of_it() {
        // Qt's `placeNext` (PlateDocument.cpp:1810-1832): an occupied plate puts the new object
        // to the right of everything, and starts a new row when that would leave the bed.
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.execute(Command::TextAdd("6 1.0 FIRST".to_owned()), cx);
            shell.execute(Command::TextAdd("6 1.0 SECOND".to_owned()), cx);
            let document = shell.document.read(cx);
            let lines: Vec<_> = document
                .objects()
                .iter()
                .filter(|object| object.name.starts_with("text"))
                .map(|object| object.world_bounds())
                .collect();
            assert_eq!(lines.len(), 2, "two lines on the plate");
            assert!(
                lines[1].0.x >= lines[0].1.x,
                "the second starts at or after the right edge of the first: {} then {}",
                lines[0].1.x,
                lines[1].0.x
            );
            assert!(
                lines[0].0.y < lines[0].1.y,
                "the first line has height on the plate, so the test is measuring something"
            );
        });
    }

    #[test]
    fn the_fuzzy_tool_opens_the_page_the_row_lives_on() {
        // Qt: `settingsPanel.showSubtab("process", "101")` and a status line saying where it
        // is (main.qml:1017-1022). The row is HFW's, so the page is derived from it rather than
        // hard-coded, and a build that lost the setting says so instead of opening nothing.
        let (_app, mut window) = open_shell();
        let row = nextlayer_hfw::settings::row("fuzzy_skin").expect("fuzzy_skin is a setting");
        let expected = row.location.clone();
        window.update(|shell, _window, cx| {
            assert_eq!(shell.execute(Command::Fuzzy, cx), "ok fuzzy");
            assert!(shell.settings_open, "the settings page opens");
            assert_eq!(
                shell.settings.read(cx).location(),
                expected,
                "the page the row lives on"
            );
        });
    }

    #[test]
    fn preview_closes_the_settings_page() {
        // D193 said a `settings-close` command shut this page. There is no such command: the
        // page opens on `settings` and closes on `preview` (D201). A session that could not
        // close it photographed a flat page and read it as a rendering fault three rounds
        // running, so the closing verb gets a test rather than a sentence.
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::Settings(None), cx),
                "ok settings open"
            );
            assert!(shell.settings_open, "the settings page opens");
            assert_eq!(shell.execute(Command::Preview, cx), "ok preview");
            assert!(!shell.settings_open, "preview closes the settings page");
        });
    }

    #[test]
    fn a_menu_can_be_dragged_off_its_button() {
        // The owner's rule: a popup can be moved and resized. The ruler's own
        // test proves the picking; this proves the drag the menus share (D196, D197).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.execute(crate::control::Command::Menu("file".to_owned()), cx);
        });
        window.draw();
        window.draw();
        let anchor = window
            .read(|shell, _| shell.file_anchor.get())
            .expect("the File button reports its bounds by the second frame");

        // A press inside the menu, not on a row: the menu's own surface starts the drag.
        let inside = gpui::point(anchor.left() + px(10.0), anchor.bottom() + px(40.0));
        window.simulate_mouse_down(inside, MouseButton::Left);
        assert!(
            !window.read(|shell, _| shell.floating.dragging()),
            "a press without movement is still a click, not a drag"
        );
        window.draw();

        let moved = gpui::point(inside.x + px(40.0), inside.y + px(25.0));
        window.simulate_event(MouseMoveEvent {
            position: moved,
            pressed_button: Some(MouseButton::Left),
            modifiers: gpui::Modifiers::default(),
        });
        assert!(
            window.read(|shell, _| shell.floating.dragging()),
            "pointer movement did not start the popup drag"
        );
        let offset =
            window.read(|shell, _| shell.floating.offset(crate::floating::PopupId::FileMenu));
        assert!(
            (offset.0 - 40.0).abs() < 1.0 && (offset.1 - 25.0).abs() < 1.0,
            "the menu moved by {offset:?}"
        );

        // Releasing ends the drag; the menu stays where it was put.
        window.simulate_mouse_up(moved, MouseButton::Left);
        assert!(!window.read(|shell, _| shell.floating.dragging()));
        let still =
            window.read(|shell, _| shell.floating.offset(crate::floating::PopupId::FileMenu));
        assert!((still.0 - 40.0).abs() < 1.0, "the release moved the menu");
    }

    #[test]
    fn a_layer_drag_keeps_scrubbing_once_the_pointer_leaves_the_track() {
        // Qt's `Slider` grabs the mouse for the length of a drag. GPUI's per-element
        // `on_mouse_move` is hit-tested, so before this the handle stopped following the pointer
        // the moment a fast drag left the 19 px track — the layer slider's own glitch.
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.preview.update(cx, |preview, cx| {
                // `set` already shows the preview, the state a slice leaves behind.
                preview.set(short_toolpath());
                cx.notify();
            });
            cx.notify();
        });
        // Two frames: the first one draws the slider (which registers the track's own canvas),
        // and the second measures it — the one-frame lag the handles are placed with.
        window.draw();
        window.draw();
        let track = window
            .read(|shell, _| shell.layer_track.get())
            .expect("the track is measured by the frame that drew it");
        let height = f32::from(track.size.height);
        let x = track.right() - px(Shell::SLIDER_KNOB / 2.0);
        let top = track.top() + px(Shell::handle_top(height, 1.0));

        // A press on the upper handle hands the drag to the slider and takes the top layer.
        window.simulate_mouse_down(gpui::point(x, top), MouseButton::Left);
        assert_eq!(
            window.read(|shell, _| shell.layer_drag),
            Some(SliderHandle::Upper),
            "the press did not grab a handle"
        );
        window.draw();
        assert_eq!(
            window.read(|shell, cx| shell.preview.read(cx).last_layer()),
            3
        );

        // The pointer leaves the track by 200 px and the handle still follows it.
        let away = gpui::point(x - px(200.0), track.top() + px(height * 0.5));
        window.simulate_event(MouseMoveEvent {
            position: away,
            pressed_button: Some(MouseButton::Left),
            modifiers: gpui::Modifiers::default(),
        });
        let midway = Shell::layer_at(height * 0.5, height, 3);
        assert_ne!(midway, 3, "the test's own point is the top layer");
        assert_eq!(
            window.read(|shell, cx| shell.preview.read(cx).last_layer()),
            midway,
            "the drag stopped when the pointer left the track"
        );

        // And a release anywhere ends it.
        window.simulate_mouse_up(away, MouseButton::Left);
        assert_eq!(window.read(|shell, _| shell.layer_drag), None);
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
            shell.say("added plate 2".to_string(), cx);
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
    fn clicking_the_active_plates_name_on_the_bed_opens_the_rename_prompt() {
        // The name on the plate is its rename control, as Qt's `plateRenameRequested` is: a
        // click on the active plate's name opens the rename prompt, while another plate's name
        // switches to it (D210).
        let (_app, mut window) = open_shell();
        window.draw();
        window.draw();
        let (x, y) = window.read(|shell, cx| {
            shell
                .viewport
                .read(cx)
                .plate_chrome_for_test(cx)
                .into_iter()
                .find(|(_, action, _, _, active)| action.is_none() && *active)
                .map(|(_, _, x, y, _)| (x, y))
                .expect("the active plate has a name on the bed")
        });
        // The viewport starts under the 56 px header and fills the left of the window.
        let at = gpui::point(px(x), px(y + Metrics::HEADER_HEIGHT));
        window.simulate_mouse_move(at);
        window.draw();
        window.draw();
        window.simulate_mouse_down(at, MouseButton::Left);
        window.simulate_mouse_up(at, MouseButton::Left);
        assert!(
            window.read(|shell, _| shell.name_prompt_open()),
            "clicking the plate name did not open the rename prompt"
        );
    }

    #[test]
    fn clicking_a_bed_control_acts_on_the_plate() {
        // The six controls painted on the plate are clicked through the viewport's press path
        // (D210): Add is the last one down the column.
        let (_app, mut window) = open_shell();
        window.draw();
        window.draw();
        let (x, y) = window.read(|shell, cx| {
            shell
                .viewport
                .read(cx)
                .plate_chrome_for_test(cx)
                .into_iter()
                .find(|(_, action, _, _, _)| *action == Some(PlateAction::Add))
                .map(|(_, _, x, y, _)| (x, y))
                .expect("the plate has its Add button on the bed")
        });
        let at = gpui::point(px(x), px(y + Metrics::HEADER_HEIGHT));
        window.simulate_mouse_down(at, MouseButton::Left);
        window.simulate_mouse_up(at, MouseButton::Left);
        window.read(|shell, cx| {
            assert_eq!(
                shell.document.read(cx).plates().len(),
                2,
                "the bed's Add button did not add a plate"
            );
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

    #[test]
    fn the_key_table_opens_and_shuts_the_help_window() {
        // One table, two readers: the key handler and this window. The control verb is the
        // third reader, and it exists because nothing here can press F1 (D88).
        let (_app, mut window) = open_shell();
        let answer = window.update(|shell, _window, cx| {
            assert!(!shell.shortcuts_is_open());
            shell.execute(Command::Shortcuts, cx)
        });
        assert_eq!(answer, "ok shortcuts open");
        assert!(window.read(|shell, _| shell.shortcuts_is_open()));

        let answer = window.update(|shell, _window, cx| shell.execute(Command::Shortcuts, cx));
        assert_eq!(answer, "ok shortcuts closed");
        assert!(!window.read(|shell, _| shell.shortcuts_is_open()));
    }

    #[test]
    fn f1_opens_the_help_window_and_escape_shuts_it() {
        // The binding itself, not the function behind it: a table nothing dispatches would
        // pass the test above and leave the keyboard dead.
        let (_app, mut window) = open_shell();
        window.simulate_keystroke("f1");
        assert!(
            window.read(|shell, _| shell.shortcuts_is_open()),
            "F1 did not reach the shell's key handler"
        );
        window.simulate_keystroke("escape");
        assert!(
            !window.read(|shell, _| shell.shortcuts_is_open()),
            "Escape did not shut the window"
        );

        // Closing gave the keyboard back to the viewport; that happens on the next frame.
        window.draw();

        // Back to the keyboard: the same key that opened it first must still work.
        window.simulate_keystroke("f1");
        assert!(
            window.read(|shell, _| shell.shortcuts_is_open()),
            "F1 stopped working once the window had been shut once"
        );
        window.simulate_keystroke("escape");
        window.draw();

        // `?` is the same action: Shift and the slash key, which is how Qt binds it too.
        window.simulate_keystroke("shift-/");
        assert!(
            window.read(|shell, _| shell.shortcuts_is_open()),
            "Shift+/ did not reach the shell's key handler"
        );
        window.simulate_keystroke("escape");

        // And the control verb spells it the way a script does.
        let parsed = Command::parse("shortcuts").expect("shortcuts parses");
        let answer = window.update(|shell, _window, cx| shell.execute(parsed, cx));
        assert_eq!(answer, "ok shortcuts open");
    }

    #[test]
    fn the_control_channel_can_select_several_objects_for_a_capture() {
        // Nothing here can inject pointer input, so the multi-selection the owner would make
        // with Shift-clicks has to be reachable by text for a screenshot to show it (D87).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell
                .open_path(project_fixture(), cx)
                .expect("the project should open");
        });
        // A second object: the project's own selection, copied.
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::Duplicate, cx),
                "ok duplicated 1 object"
            );
        });

        let many = Command::parse("select 1 2").expect("select 1 2 parses");
        let answer = window.update(|shell, _window, cx| shell.execute(many, cx));
        assert_eq!(answer, "ok selected 2");

        let rows = window.update(|shell, _window, cx| shell.execute(Command::Objects, cx));
        let total = rows.lines().count();
        let marked = rows
            .lines()
            .filter(|row| row.contains('*') || row.contains('+'))
            .count();
        assert_eq!(marked, 2, "only the two asked for are selected:\n{rows}");
        assert!(
            rows.lines().any(|row| row.contains('*')),
            "the last one selected is the primary, so it is marked `*`:\n{rows}"
        );

        let answer = window.update(|shell, _window, cx| shell.execute(Command::SelectAll, cx));
        assert_eq!(answer, format!("ok selected {total}"));
        let answer = window.update(|shell, _window, cx| {
            shell.execute(Command::parse("select all").expect("select all parses"), cx)
        });
        assert_eq!(answer, format!("ok selected {total}"));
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
    fn up_down_and_the_wheel_step_a_row_and_the_editor_follows() {
        // Qt's NumberField steps on Up/Down while its field is focused and on a wheel notch
        // over the field; both use its smallest increment, 10^-decimals (D220).
        let (_app, mut window) = open_shell();
        window.update(|shell, window, cx| {
            shell.panel_on_left = true;
            shell.panel_width = crate::theme::DEFAULT_PANEL_WIDTH;
            shell.settings_open = true;
            shell.settings.update(cx, |page, cx| {
                page.focus(window, cx);
                page.begin_edit("layer_height", cx);
                page.set_editing_text("");
            });
            cx.notify();
        });
        window.simulate_keystroke("up");
        window.read(|shell, cx| {
            let page = shell.settings.read(cx);
            assert_eq!(
                page.editing_text(),
                Some("0.21"),
                "Up did not step the field"
            );
            assert_eq!(
                shell.slice.read(cx).overrides().get("layer_height"),
                Some("0.21"),
                "Up did not write the stepped value"
            );
        });
        window.simulate_keystroke("down");
        window.read(|shell, cx| {
            assert_eq!(shell.settings.read(cx).editing_text(), Some("0.20"));
            assert_eq!(
                shell.slice.read(cx).overrides().get("layer_height"),
                Some("0.20")
            );
        });
        window.simulate_keystroke("escape");
        window.draw();
        window.read(|shell, cx| {
            assert!(
                shell.settings.read(cx).editing_text().is_none(),
                "Escape did not leave the field"
            );
        });
    }

    #[test]
    fn the_wheel_over_a_settings_field_steps_it_without_opening_an_editor() {
        // A fresh page (no changed count yet) puts Quality's first row, layer_height, at
        // y 478.5..518.5 inside the 514 px sidebar. A mouse move makes the field the
        // hovered target, as the pointer is when a person scrolls over it (D220).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.panel_on_left = true;
            shell.panel_width = crate::theme::DEFAULT_PANEL_WIDTH;
            shell.settings_open = true;
            cx.notify();
        });
        window.draw();
        let field = gpui::point(px(370.), px(498.));
        window.simulate_mouse_move(field);
        window.simulate_scroll(field, gpui::point(px(0.), px(40.)));
        window.draw();
        window.read(|shell, cx| {
            assert_eq!(
                shell.slice.read(cx).overrides().get("layer_height"),
                Some("0.21"),
                "a wheel notch up did not step layer_height"
            );
            assert!(
                shell.settings.read(cx).editing_text().is_none(),
                "the wheel opened an editor"
            );
        });
        // Reset first: an override adds `1 changed` to the top row, which wraps the page
        // strip and moves every row down 40 px.
        window.update(|shell, _window, cx| {
            shell.slice.update(cx, |slice, cx| {
                slice.reset_override("layer_height", cx);
            });
            cx.notify();
        });
        window.draw();
        window.simulate_mouse_move(field);
        window.simulate_scroll(field, gpui::point(px(0.), px(-40.)));
        window.draw();
        window.read(|shell, cx| {
            assert_eq!(
                shell.slice.read(cx).overrides().get("layer_height"),
                Some("0.19"),
                "a wheel notch down did not step layer_height down"
            );
        });
    }

    #[test]
    fn wheel_stepping_keeps_the_typed_unit_and_the_steppers_interval() {
        // The unit rule is the same one the buttons use: a share carries its %, a length
        // its decimals, and a whole number steps by one (D59, D220).
        assert_eq!(
            crate::settings_page::stepped("15%", nextlayer_hfw::settings::Kind::NumberOrPercent, 1)
                .as_deref(),
            Some("15.01%")
        );
        assert_eq!(
            crate::settings_page::stepped("0.24", nextlayer_hfw::settings::Kind::Number, 1)
                .as_deref(),
            Some("0.25")
        );
        assert_eq!(
            crate::settings_page::stepped("4", nextlayer_hfw::settings::Kind::Integer, 1)
                .as_deref(),
            Some("5")
        );
    }

    #[test]
    fn a_settings_row_commits_when_the_field_loses_focus_to_the_viewport() {
        // Typing then clicking the viewport takes the keyboard away from the settings page:
        // Qt's NumberField commits on activeFocusChanged (D220).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.panel_on_left = true;
            shell.panel_width = crate::theme::DEFAULT_PANEL_WIDTH;
            shell.settings_open = true;
            cx.notify();
        });
        window.draw();
        window.simulate_click(gpui::point(px(370.), px(498.)), MouseButton::Left);
        window.draw();
        window.read(|shell, cx| {
            assert!(
                shell.settings.read(cx).editing_text().is_some(),
                "a click on layer_height did not open its editor"
            );
        });
        window.update(|shell, _window, cx| {
            shell
                .settings
                .update(cx, |page, _| page.set_editing_text(""));
        });
        window.simulate_input("0.31");
        window.read(|shell, cx| {
            assert_eq!(shell.settings.read(cx).editing_text(), Some("0.31"));
        });
        // Move the pointer first: GPUI ignores a click's hover test while the last input was
        // the keyboard, and a real person moves the pointer to the viewport before clicking.
        let viewport = gpui::point(px(1000.), px(500.));
        window.simulate_mouse_move(viewport);
        window.simulate_click(viewport, MouseButton::Left);
        window.draw();
        window.read(|shell, cx| {
            assert!(
                shell.settings.read(cx).editing_text().is_none(),
                "the editor stayed open after the viewport took focus"
            );
            assert_eq!(
                shell.slice.read(cx).overrides().get("layer_height"),
                Some("0.31"),
                "focus loss did not write the typed value"
            );
        });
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
                shell
                    .execute(Command::Theme(None), cx)
                    .split_whitespace()
                    .count(),
                2
            );
            assert!(shell.execute(Command::Help, cx).contains("slice"));
        });
    }

    #[test]
    fn the_rail_arms_one_tool_at_a_time_and_only_move_draws_handles() {
        // D100. Qt's rule twice over: `arming = root.activeTool !== id` (pressing the armed tool
        // puts it away) and the gizmo node drawn only while the move tool is armed
        // (`Viewport.qml:777`) — rotate and scale take numbers, not drags.
        let (mut _app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::Tool("rotate".to_owned()), cx),
                "ok rotate"
            );
            assert_eq!(shell.panel.read(cx).tool(), Tool::Rotate);
            assert!(shell.panel.read(cx).visible(), "the card shows the tool");
            assert!(
                !shell.viewport.read(cx).move_tool(),
                "rotate draws no handles"
            );

            // Arming another tool replaces it; there is never a card for two tools.
            assert_eq!(
                shell.execute(Command::Tool("scale".to_owned()), cx),
                "ok scale"
            );
            assert_eq!(shell.panel.read(cx).tool(), Tool::Scale);

            // Move arms the handles.
            assert_eq!(
                shell.execute(Command::Tool("move".to_owned()), cx),
                "ok move"
            );
            assert!(shell.viewport.read(cx).move_tool(), "move draws the gizmo");

            // Pressing the armed tool puts it away, and the card goes with it.
            shell.arm_tool(Tool::Move, cx);
            assert_eq!(shell.panel.read(cx).tool(), Tool::None);
            assert!(!shell.viewport.read(cx).move_tool());

            // Lay on face arms like the other three; it takes its argument from a click, so
            // the viewport learns about it and the card stays shut (D138).
            assert_eq!(
                shell.execute(Command::Tool("face".to_owned()), cx),
                "ok face"
            );
            assert!(shell.viewport.read(cx).face_tool(), "the picker is armed");
            assert!(shell.panel.read(cx).fields().is_empty(), "no card for it");

            // Cut arms like the transforms, and its card carries the one field it needs (D198).
            assert_eq!(shell.execute(Command::Tool("cut".to_owned()), cx), "ok cut");
            assert_eq!(shell.panel.read(cx).tool(), Tool::Cut);
            assert_eq!(
                shell.panel.read(cx).fields(),
                &[crate::transform_panel::Field::CutHeight]
            );

            // A name that is not a tool is refused by name rather than silently ignored.
            let answer = shell.execute(Command::Tool("nonsense".to_owned()), cx);
            assert!(answer.starts_with("tool takes"), "{answer}");
        });
    }

    #[test]
    fn support_painting_arms_with_a_selection_and_done_puts_the_brush_away() {
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::Tool("support".to_owned()), cx),
                "ok none",
                "a brush cannot arm with nothing to paint"
            );
            assert!(
                shell
                    .notice
                    .as_deref()
                    .is_some_and(|said| said.contains("select an object first"))
            );
            let cube = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/models/cube_20mm_binary.stl");
            shell.open_path(cube, cx).expect("the cube opens");
            assert!(shell.document.read(cx).selection().is_some());
            assert_eq!(
                shell.execute(Command::Tool("support".to_owned()), cx),
                "ok support"
            );
            assert_eq!(shell.tool, Tool::Support);
            let target = shell
                .viewport
                .read(cx)
                .paint_tool()
                .expect("the brush is armed on the viewport");
            assert_eq!(target.channel, PaintChannel::Support);
            assert!(
                shell.panel.read(cx).fields().is_empty(),
                "no transform card"
            );
            shell.paint.mode = PaintMode::Block;
            shell.sync_paint(cx);
            assert_eq!(
                shell.viewport.read(cx).paint_tool().unwrap().mode,
                PaintMode::Block,
                "a brush control pushes the mode to the viewport"
            );
            shell.finish_painting(cx);
            assert_eq!(shell.tool, Tool::None);
            assert!(shell.viewport.read(cx).paint_tool().is_none());
        });
    }

    #[test]
    fn closing_asks_before_it_throws_away_unsaved_work() {
        // D96, and Qt's `CloseGuard` filter: a clean document closes; a document that differs
        // from its file raises the card and the window stays; a second request while the card is
        // up is the answer — discard — because a question only a pointer can answer is a question
        // a script cannot get past.
        let (mut _app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            assert!(
                !shell.document.read(cx).modified(),
                "an empty new document is not unsaved work"
            );
            assert!(shell.close_requested(cx), "nothing to lose: let it close");

            shell.document.update(cx, |document, _| {
                document.set_plate_name("work in progress");
            });
            assert!(shell.document.read(cx).modified());
            assert!(
                !shell.close_requested(cx),
                "unsaved work must not close silently"
            );
            assert!(shell.close_guard_is_open(), "the card should be up");

            // Cancelling leaves the work where it was, and asks again next time.
            shell.cancel_close_guard(cx);
            assert!(!shell.close_guard_is_open());
            assert!(
                !shell.close_requested(cx),
                "the question was cancelled, not answered"
            );

            // Asked again, and answered by the *same* request channel: discard.
            assert!(
                shell.close_requested(cx),
                "a second request while the card is up is an answer"
            );
            assert!(!shell.close_guard_is_open(), "the card is answered");
            assert!(shell.close_allowed, "the window may go");
        });
    }

    #[test]
    fn the_drawer_opens_from_the_channel_and_hides_a_row() {
        // D98. The drawer's toggle and its eye are two presses nothing on this machine can make,
        // so the channel names them: `objects-panel open`, `visible 1 off`. What is asserted is
        // the state a capture would have to be trusted for, and the 1-based row convention the
        // drawer and a script share.
        let (mut _app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.document.update(cx, |document, _| {
                document.add_placed(
                    "cube.stl",
                    nextlayer_core::ModelMesh {
                        positions: vec![[0.0, 0.0, 0.0]; 3],
                        normals: vec![[0.0, 0.0, 1.0]; 3],
                        min_mm: [0.0; 3],
                        max_mm: [10.0; 3],
                    },
                    nextlayer_core::Placement::IDENTITY,
                );
            });
            assert_eq!(
                shell.execute(Command::ObjectsPanel("toggle".to_owned()), cx),
                "ok objects-panel open"
            );
            assert!(shell.object_list_is_open());
            assert_eq!(
                shell.execute(Command::ObjectsPanel("open".to_owned()), cx),
                "ok objects-panel open",
                "opening twice is not an error"
            );
            assert_eq!(
                shell.execute(
                    Command::Visible {
                        index: 1,
                        on: false
                    },
                    cx
                ),
                "ok object 1 hidden"
            );
            let hidden = shell.execute(Command::State, cx);
            assert!(hidden.contains("hidden 1"), "{hidden}");
            assert_eq!(
                shell.execute(
                    Command::RenameObject {
                        index: 1,
                        name: "bracket".to_owned()
                    },
                    cx
                ),
                "ok object 1 named bracket"
            );
            assert_eq!(shell.document.read(cx).objects()[0].name, "bracket");
            assert_eq!(
                shell.execute(Command::Centre, cx),
                "ok centred the selection"
            );
            // A row that is not there says so rather than doing nothing.
            assert_eq!(
                shell.execute(Command::Visible { index: 9, on: true }, cx),
                "no object 9"
            );
            assert_eq!(
                shell.execute(Command::ObjectsPanel("close".to_owned()), cx),
                "ok objects-panel shut"
            );
            assert!(!shell.object_list_is_open());
        });
    }

    #[test]
    fn quitting_by_key_or_by_channel_meets_the_close_guard() {
        // A script's `quit` is a close: if it went straight to `cx.quit()` the card would be
        // something only a person with a pointer could ever see (D96).
        let (mut _app, mut window) = open_shell();
        let answer = window.update(|shell, _window, cx| {
            shell.document.update(cx, |document, _| {
                document.set_plate_name("unsaved");
            });
            shell.execute(Command::Quit, cx)
        });
        assert_eq!(answer, "ok shown close guard");
        assert!(window.read(|shell, _| shell.close_guard_is_open()));

        // The card's own answers are on the channel too, because nothing here can click a
        // dialog button or send it a key.
        let answer = window.update(|shell, _window, cx| {
            shell.execute(Command::CloseGuard("nonsense".to_owned()), cx)
        });
        assert!(answer.starts_with("no close-guard answer"), "{answer}");
        let answer = window.update(|shell, _window, cx| {
            shell.execute(Command::CloseGuard("cancel".to_owned()), cx)
        });
        assert_eq!(answer, "ok cancelled");
        let answer = window.update(|shell, _window, cx| {
            shell.execute(Command::CloseGuard("cancel".to_owned()), cx)
        });
        assert_eq!(answer, "error the close guard is not open");
    }

    #[test]
    fn saved_presets_are_restored_at_launch_and_on_interactive_open() {
        use nextlayer_hfw::library::{Kind, write_preset};
        use nextlayer_hfw::project::{PrintSetup, save_document};
        use nextlayer_hfw::slice::PresetLibrary;

        let dir = crate::slice_panel::scratch_store("shell-restore");
        for (kind, name, key, value) in [
            (Kind::Machine, "A printer", "nozzle_diameter", "0.4"),
            (Kind::Process, "A process", "layer_height", "0.3"),
            (Kind::Filament, "A filament", "filament_type", "PLA"),
        ] {
            write_preset(&dir, kind, name, None, &[(key.into(), value.into())].into()).unwrap();
        }
        let profile = PresetLibrary::discover(&dir)
            .unwrap()
            .resolve("Test 150", "Test 0.2", "Test PLA")
            .unwrap();
        let cube = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/models/cube_20mm_binary.stl");
        let mut document = Document::new();
        document.add("cube", nextlayer_hfw::load_model(cube).unwrap());

        for filament in ["Test PLA", "Missing PLA"] {
            let path = dir.join(format!("{filament}.3mf"));
            let setup = PrintSetup {
                printer: "Test 150".into(),
                process: "Test 0.2".into(),
                filament: filament.into(),
            };
            save_document(&document, profile.settings(), &path, Some(&setup)).unwrap();
            for launch in [false, true] {
                let mut app = TestApp::new();
                let library = dir.clone();
                let model = launch.then(|| path.clone());
                let mut window = app
                    .open_window(move |_, cx| Shell::with_library(Some(library), cx, model, false));
                window.update(|shell, _, cx| {
                    if !launch {
                        assert_eq!(shell.slice.read(cx).print_setup().process, "A process");
                        shell.open_path(path.clone(), cx).unwrap();
                    }
                    let slice = shell.slice.read(cx);
                    let restored = slice.print_setup();
                    assert_eq!(restored.process, setup.process, "launch={launch}");
                    assert_eq!(restored.printer, setup.printer);
                    assert_eq!(slice.effective_value("layer_height", ""), "0.2");
                    let notice = shell.notice.as_deref().unwrap();
                    if filament == "Missing PLA" {
                        assert_eq!(restored.filament, "A filament");
                        assert!(
                            notice.contains("this library has no Missing PLA"),
                            "{notice}"
                        );
                    } else {
                        assert_eq!(restored.filament, setup.filament);
                        assert!(notice.contains("set up for Test 150"), "{notice}");
                    }
                    assert_eq!(slice.saved_project(), Some(path.as_path()));
                    assert!(!shell.document.read(cx).modified());
                    shell.document.update(cx, |doc, _| doc.add_plate());
                    assert!(shell.document.read(cx).modified());
                });
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_imported_model_is_unsaved_work_from_the_first_frame() {
        // The other half of `note_opened`: a project that was opened *is* on disk and closes
        // quietly, but a model dropped onto the plate is not a project at all.
        let (mut _app, mut window) = open_shell();
        let path =
            std::env::temp_dir().join(format!("nextlayer-note-opened-{}.3mf", std::process::id()));
        // A path that is not a zip is not a container; `is_container` says so rather than the
        // extension, which is the same sniffing the open path does.
        std::fs::write(&path, b"not a zip").unwrap();
        window.update(|shell, _window, cx| {
            shell.note_opened(&path, cx);
            assert!(
                shell.slice.read(cx).saved_project().is_none(),
                "a model does not become the project to write back to"
            );
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_control_channel_puts_the_pointer_on_a_button_and_names_what_it_cannot() {
        // No pointer can be placed on a 34 px button here (`cursor.move` misses by 5–45 px), so
        // the hint is driven the way the hover fill is. What is asserted is the part a capture
        // cannot show: *which* control the state is keyed by, and that a name that matches nothing
        // is refused with the list instead of silently doing nothing (D95).
        let (mut _app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::Hover("view-top".to_owned()), cx),
                "ok hovering view-top"
            );
            assert_eq!(shell.tooltip.hovered().as_deref(), Some("view-top"));
            assert_eq!(
                shell.execute(Command::Hover("rail-rotate".to_owned()), cx),
                "ok hovering rail-rotate"
            );
            assert_eq!(shell.tooltip.hovered().as_deref(), Some("rail-rotate"));
            assert_eq!(
                shell.execute(Command::Hover("none".to_owned()), cx),
                "ok hovering nothing"
            );
            assert_eq!(shell.tooltip.hovered(), None);
            let refused = shell.execute(Command::Hover("nope".to_owned()), cx);
            assert!(refused.starts_with("no button 'nope'"), "{refused}");
            assert!(refused.contains("view-projection"), "{refused}");
            assert!(refused.contains("rail-move"), "{refused}");
        });
    }

    #[test]
    fn a_hint_names_this_application_s_own_keys() {
        // Qt's strings say `Orthographic (O)` and `Reset view (R)`. This application answers `P`
        // for the projection and has no key for a reset (OD-2), so the hint takes its bracket from
        // the key table: a hint that names a dead key is the thing D88 exists to prevent (D95).
        assert_eq!(keymap::hint("Isometric", Action::View(1)), "Isometric (1)");
        assert_eq!(keymap::hint("Top view", Action::View(2)), "Top view (2)");
        assert_eq!(
            keymap::hint("Right view", Action::View(7)),
            "Right view (7)"
        );
        assert_eq!(keymap::hint("Fit plate", Action::Frame), "Fit plate (F)");
        assert_eq!(
            keymap::hint("Orthographic", Action::Projection),
            "Orthographic (P)",
            "the projection key is P here, not Qt's O"
        );
        assert_eq!(
            keymap::hint("Show or hide the toolpath", Action::Preview),
            "Show or hide the toolpath (T)"
        );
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
    fn printer_and_filament_open_a_preset_window_and_process_does_not() {
        // OrcaSlicer has Printer Settings and Filament Settings dialogs, while its process
        // settings live in the side panel itself: no Process popup exists.
        let dir = crate::slice_panel::scratch_store("shell-gear");
        let mut app = TestApp::new();
        let library = dir.clone();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        for (scope, label) in [("Printer", "printer"), ("Filament", "filament")] {
            window.update(|shell, _window, cx| {
                shell.slice.update(cx, |slice, cx| {
                    cx.emit(crate::slice_panel::PanelEvent::EditScope(scope.to_owned()));
                    let _ = slice;
                });
                cx.notify();
            });
            window.draw();
            window.update(|shell, _window, cx| {
                assert!(
                    shell.preset_editor_open(),
                    "the {label} gear opened no preset window"
                );
                let page = shell.preset_editor.as_ref().expect("a page").clone();
                assert_eq!(
                    page.read(cx).location(),
                    scope,
                    "the {label} gear opened the wrong scope"
                );
                shell.close_preset_editor(cx);
            });
            window.draw();
        }
        window.update(|shell, _window, cx| {
            shell.slice.update(cx, |slice, cx| {
                cx.emit(crate::slice_panel::PanelEvent::EditScope(
                    "Print".to_owned(),
                ));
                let _ = slice;
            });
            cx.notify();
        });
        window.draw();
        window.update(|shell, _window, _cx| {
            assert!(
                !shell.preset_editor_open(),
                "Process settings must stay in the side panel, not a popup"
            );
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_preset_dialog_opens_and_a_shipped_preset_gates_its_three_verbs() {
        // The dialog is a picture, so its evidence is a capture (D177: the buttons' glyphs read 198
        // for a shipped preset and 226 for our own, while Save-as and Close do not move). What a
        // test can hold is the state behind it: the dialog opens on a scope, and the three verbs
        // refuse a preset this application did not write.
        let dir = crate::slice_panel::scratch_store("shell-dialog");
        let mut app = TestApp::new();
        let library = dir.clone();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::PresetEditor("process".to_owned()), cx),
                "ok preset editor open for process"
            );
            assert!(shell.preset_editor_open());
            assert_eq!(
                shell.execute(Command::PresetEditorClose, cx),
                "ok preset editor closed"
            );
            assert!(!shell.preset_editor_open());
        });
        // The fixture's presets live in the store's directory, so none is ours and all three
        // verbs are refused by name.
        window.update(|shell, _window, cx| {
            assert!(!shell.slice.read(cx).preset_is_own(PresetKind::Process));
            for answer in [
                shell.execute(
                    Command::PresetWrite {
                        kind: "process".to_owned(),
                    },
                    cx,
                ),
                shell.execute(
                    Command::PresetDelete {
                        kind: "process".to_owned(),
                    },
                    cx,
                ),
                shell.execute(
                    Command::PresetRename {
                        kind: "process".to_owned(),
                        to: "Anything".to_owned(),
                    },
                    cx,
                ),
            ] {
                assert!(answer.starts_with("error "), "{answer}");
                assert!(answer.contains("only a preset you saved"), "{answer}");
            }
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_preset_dialog_saves_a_shipped_preset_as_a_copy_and_leaves_rename_off() {
        // Qt's dialog reads its always-visible Name field: Save as writes the copy under that
        // name (which opens on a free copy name for a shipped preset) and Rename does nothing
        // for a preset this application did not write (D204, D211).
        let dir = crate::slice_panel::scratch_store("shell-dialog-save-as");
        let mut app = TestApp::new();
        let library = dir.clone();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        window.update(|shell, window, cx| {
            assert_eq!(
                shell.execute(Command::PresetEditor("process".to_owned()), cx),
                "ok preset editor open for process"
            );
            let original = shell
                .slice
                .read(cx)
                .preset_name(PresetKind::Process)
                .to_owned();
            assert!(
                !shell.slice.read(cx).preset_is_own(PresetKind::Process),
                "the fixture's presets ship with the store"
            );
            assert_eq!(
                shell.preset_name.text(),
                format!("{original} copy"),
                "a shipped preset opens on a free copy name"
            );
            // Rename is one of the three gated verbs: a press does nothing.
            shell.preset_dialog_rename(PresetKind::Process, window, cx);
            assert!(!shell.slice.read(cx).preset_is_own(PresetKind::Process));
            // Save as writes the copy under the Name field's text and selects it.
            shell.preset_dialog_save_as(PresetKind::Process, window, cx);
            assert!(
                shell.slice.read(cx).preset_is_own(PresetKind::Process),
                "Save as did not write a preset of its own"
            );
            assert_eq!(
                shell.slice.read(cx).preset_name(PresetKind::Process),
                format!("{original} copy")
            );
            assert!(
                shell.notice.clone().unwrap_or_default().contains("saved"),
                "the save said nothing"
            );
            // Now it is own: Rename takes the name field's text.
            shell.preset_name =
                crate::text_field::TextField::starting_from("Benchy 0.2".to_owned());
            shell.preset_dialog_rename(PresetKind::Process, window, cx);
            assert_eq!(
                shell.slice.read(cx).preset_name(PresetKind::Process),
                "Benchy 0.2"
            );
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_preset_dialog_combo_switches_presets_through_choose_preset() {
        // Qt's PresetEditorDialog row 2: a 300 px searchable Preset combo box whose onSelected
        // calls selectPreset, which reloads the scope's preset. Here it drives the same
        // SlicePanel::choose_preset the sidebar's list and the `preset` command use (D212).
        use nextlayer_hfw::library::{Kind, write_preset};
        let dir = crate::slice_panel::scratch_store("dialog-combo");
        write_preset(
            &dir,
            Kind::Process,
            "Thin",
            Some("Test 0.2"),
            &[("layer_height".into(), "0.1".into())].into(),
        )
        .unwrap();
        let mut app = TestApp::new();
        let library = dir.clone();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::PresetEditor("process".to_owned()), cx),
                "ok preset editor open for process"
            );
        });
        window.draw();
        let (anchor, names, original) = window.update(|shell, _window, cx| {
            let anchor = shell
                .preset_combo
                .anchor
                .get()
                .expect("the combo trigger painted no anchor");
            let slice = shell.slice.read(cx);
            (
                anchor,
                slice.preset_names_for(PresetKind::Process),
                slice.preset_name(PresetKind::Process).to_owned(),
            )
        });
        assert!(
            names.len() >= 2,
            "the fixture needs two process presets: {names:?}"
        );
        let target = names
            .iter()
            .find(|name| **name != original)
            .expect("a second process preset")
            .clone();
        let press = gpui::point(anchor.left() + px(40.), anchor.top() + px(19.));
        window.simulate_click(press, MouseButton::Left);
        window.draw();
        window.update(|shell, _window, _| {
            assert!(shell.preset_combo.open, "the press did not open the combo");
        });
        // Typing filters the list; Enter chooses the matching row through choose_preset, and
        // the Name field follows the chosen preset as Qt's selectPreset does.
        window.simulate_input(&target.to_lowercase());
        window.draw();
        window.simulate_keystroke("enter");
        window.draw();
        window.update(|shell, _window, cx| {
            let slice = shell.slice.read(cx);
            assert_eq!(slice.preset_name(PresetKind::Process), target);
            assert_eq!(shell.preset_name.text(), target);
            assert!(!shell.preset_combo.open, "Enter left the popup open");
        });
        // Escape closes only the popup; the chosen preset stays.
        window.simulate_click(press, MouseButton::Left);
        window.draw();
        window.simulate_keystroke("escape");
        window.draw();
        window.update(|shell, _window, cx| {
            assert!(!shell.preset_combo.open, "Escape left the popup open");
            assert_eq!(
                shell.slice.read(cx).preset_name(PresetKind::Process),
                target
            );
        });
        // Up/Down while closed step the preset in force, as ComboBox.step does.
        let before_step = window.read(|shell, cx| {
            shell
                .slice
                .read(cx)
                .preset_name(PresetKind::Process)
                .to_owned()
        });
        let index = names.iter().position(|name| *name == before_step).unwrap();
        window.simulate_keystroke("down");
        window.draw();
        let expected = names.get((index + 1).min(names.len() - 1)).unwrap().clone();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.slice.read(cx).preset_name(PresetKind::Process),
                expected
            );
        });
        // A press on a popup row picks it: row 0 is the first preset in the library's order.
        window.simulate_click(press, MouseButton::Left);
        window.draw();
        let row_press = gpui::point(
            anchor.left() + px(60.),
            anchor.bottom()
                + px(2.0)
                + px(4.0)
                + px(Metrics::CONTROL_HEIGHT)
                + px(4.0)
                + px(Metrics::ROW_HEIGHT * 0.5),
        );
        window.simulate_click(row_press, MouseButton::Left);
        window.draw();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.slice.read(cx).preset_name(PresetKind::Process),
                names[0]
            );
            assert!(!shell.preset_combo.open, "a row press left the popup open");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_preset_dialog_resize_grip_drags_its_own_size() {
        // Qt's PresetEditorDialog carries ResizeGrip.qml in its bottom-right corner: the
        // press grabs the dialog's current size, the pointer delta resizes it, and the
        // release ends the drag (D213).
        let dir = crate::slice_panel::scratch_store("dialog-grip");
        let mut app = TestApp::new();
        let library = dir.clone();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(library), cx, None, false));
        window.draw();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.execute(Command::PresetEditor("process".to_owned()), cx),
                "ok preset editor open for process"
            );
        });
        window.draw();
        let size = window.update(|_, window, _| window.viewport_size());
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let (width, height) = (
            (w - 96.0).clamp(400.0, 1180.0),
            (h - 96.0).clamp(320.0, 880.0),
        );
        // The dialog is centred over the window, and the 20 px grip hit area sits 4 px in
        // from its bottom-right corner.
        let grip = gpui::point(px((w + width) / 2.0 - 14.0), px((h + height) / 2.0 - 14.0));
        window.simulate_mouse_down(grip, MouseButton::Left);
        assert!(
            window.read(|shell, _| shell
                .floating
                .resizing(crate::floating::PopupId::PresetDialog)),
            "the grip press did not start a dialog resize"
        );
        window.draw();
        let moved = grip + gpui::point(px(80.0), px(60.0));
        window.simulate_event(MouseMoveEvent {
            position: moved,
            pressed_button: Some(MouseButton::Left),
            modifiers: gpui::Modifiers::default(),
        });
        let resized = window.read(|shell, _| {
            shell
                .floating
                .size(crate::floating::PopupId::PresetDialog)
                .expect("the drag recorded no size")
        });
        assert!(
            (resized.0 - (width + 80.0)).abs() < 1.0 && (resized.1 - (height + 60.0)).abs() < 1.0,
            "the dialog resized to {resized:?} from {width}x{height}"
        );
        window.simulate_mouse_up(moved, MouseButton::Left);
        assert!(!window.read(|shell, _| {
            shell
                .floating
                .resizing(crate::floating::PopupId::PresetDialog)
        }));
        window.draw();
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
    fn a_sentence_in_the_toast_is_replaced_and_its_old_clock_cannot_clear_the_new_one() {
        // Qt's toast is one property and one restarted timer (`main.qml:711`, `main.qml:1035`).
        // The serial is what makes the second half of that true here: the first message's clock
        // finds a different serial and leaves the second message alone (D182).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.say("first", cx);
            assert_eq!(shell.notice.as_deref(), Some("first"));
            let first = shell.notice_serial;
            shell.say("second", cx);
            assert_eq!(shell.notice.as_deref(), Some("second"));
            assert_eq!(
                shell.notice_serial,
                first + 1,
                "a new message is a new serial"
            );
        });
    }

    #[test]
    fn the_legends_options_fold_is_a_fold_and_not_a_list_that_is_always_out() {
        // Qt hides travel, wipe, the retractions and the seam behind `Options` and starts it
        // shut (`PreviewLegend.qml`, `optionsOpen: false`); the fold is addressable so a look
        // can be reproduced (D182).
        let (_app, mut window) = open_shell();
        assert!(!window.read(|shell, _| shell.legend_options_open));
        let opened = window.update(|shell, _window, cx| {
            shell.execute(Command::LegendOptions("open".to_owned()), cx)
        });
        assert_eq!(opened, "ok legend-options open");
        assert!(window.read(|shell, _| shell.legend_options_open));
        window.update(|shell, _window, cx| {
            shell.execute(Command::LegendOptions("shut".to_owned()), cx)
        });
        assert!(!window.read(|shell, _| shell.legend_options_open));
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
    #[test]
    fn the_legend_folds_to_five_rows_and_opens_on_a_word() {
        // The card starts folded so it is a legend beside the print rather than a panel over it,
        // and the fold is addressable over the channel for the same reason every other look is:
        // a photograph cannot say whether the row list was open when it was taken (D108, D147).
        let (_app, mut window) = open_shell();
        assert!(!window.read(|shell, _| shell.legend_rows_expanded));

        let opened = window
            .update(|shell, _window, cx| shell.execute(Command::LegendRows("all".to_owned()), cx));
        assert_eq!(opened, "ok legend-rows all");
        assert!(window.read(|shell, _| shell.legend_rows_expanded));
        window.draw();

        let folded = window.update(|shell, _window, cx| {
            shell.execute(Command::LegendRows("folded".to_owned()), cx)
        });
        assert_eq!(folded, "ok legend-rows folded");
        assert!(!window.read(|shell, _| shell.legend_rows_expanded));

        // A word that is neither is refused by name rather than quietly ignored.
        let refused = window.update(|shell, _window, cx| {
            shell.execute(Command::LegendRows("maybe".to_owned()), cx)
        });
        assert!(refused.starts_with("error"), "{refused}");
    }

    #[test]
    fn the_legend_s_view_is_a_picker_and_not_a_label() {
        // Qt's header is a ComboBox of view types (`PreviewLegend.qml:80-142`); this application
        // offers the seven entries it can answer from the plan it has (D141, D174), and the
        // control channel names them with the same ids the code uses.
        let (_app, mut window) = open_shell();
        let answer = window.update(|shell, _window, cx| {
            shell.preview.update(cx, |preview, cx| {
                preview.set(short_toolpath());
                cx.notify();
            });
            shell.execute(Command::LegendView("height".to_owned()), cx)
        });
        assert_eq!(answer, "ok legend-view height (Height)");
        window.draw();
        assert_eq!(
            window.read(|shell, cx| shell.preview.read(cx).legend_view()),
            LegendValue::Height
        );

        // The four printing values HR-5 brought are rows now, not refusals (D174): a speed
        // view is accepted, and the legend reads its bands from the plan.
        let accepted = window.update(|shell, _window, cx| {
            shell.execute(Command::LegendView("speed".to_owned()), cx)
        });
        assert_eq!(accepted, "ok legend-view speed (Speed)");
        assert_eq!(
            window.read(|shell, cx| shell.preview.read(cx).legend_view()),
            LegendValue::Speed
        );

        // A view this engine has no data for is refused by name rather than silently ignored:
        // Qt's `Actual speed` and `Actual flow` wait on post-limit numbers (HR-6).
        let refused = window.update(|shell, _window, cx| {
            shell.execute(Command::LegendView("actual-speed".to_owned()), cx)
        });
        assert!(refused.starts_with("error"), "{refused}");
        assert_eq!(
            window.read(|shell, cx| shell.preview.read(cx).legend_view()),
            LegendValue::Speed,
            "a refused view changed the one that was showing"
        );

        // The picker is the header's own press, and it lists what there is to choose.
        window.update(|shell, _window, cx| {
            shell.legend_view_open = true;
            cx.notify();
        });
        window.draw();
        assert!(window.read(|shell, _| shell.legend_view_open));
    }

    #[test]
    fn the_machine_catalogue_opens_from_the_channel_and_shuts_again() {
        // Qt's printer row carries a second button beside the gear — grid_view, "All machines"
        // (SettingsPanel.qml:356-372) — and it opens the machine catalogue (D143). The channel
        // drives the same card, so what the button does can be checked without a pointer.
        let (_app, mut window) = open_shell();
        let answer = window
            .update(|shell, _window, cx| shell.execute(Command::Catalogue("open".to_owned()), cx));
        assert_eq!(answer, "ok catalogue open");
        window.draw();
        assert!(window.read(|shell, _| shell.catalogue_is_open()));

        let machines =
            window.read(|shell, cx| shell.slice.read(cx).preset_names_for(PresetKind::Machine));
        assert!(!machines.is_empty(), "the fixture bundle ships machines");

        // Picking a machine is the same command the card's own row sends.
        let chosen = machines.last().expect("a machine").clone();
        let picked = window.update(|shell, _window, cx| {
            shell.execute(
                Command::Preset {
                    kind: "machine".to_owned(),
                    name: chosen.clone(),
                },
                cx,
            )
        });
        assert!(picked.starts_with("ok"), "{picked}");
        assert_eq!(
            window.read(|shell, cx| shell
                .slice
                .read(cx)
                .preset_name(PresetKind::Machine)
                .to_owned()),
            chosen
        );

        let shut = window
            .update(|shell, _window, cx| shell.execute(Command::Catalogue("close".to_owned()), cx));
        assert_eq!(shut, "ok catalogue shut");
        assert!(!window.read(|shell, _| shell.catalogue_is_open()));

        // And a word it does not know is refused by name rather than silently ignored.
        let refused = window.update(|shell, _window, cx| {
            shell.execute(Command::Catalogue("browse".to_owned()), cx)
        });
        assert!(refused.contains("not 'browse'"), "{refused}");
    }

    #[test]
    fn opening_the_device_screen_puts_the_menus_away() {
        // The owner pressed Reload and got a file dialog: an open Export menu was sitting over the
        // Device screen with a row at that height, and it took the press (D151). A screen change
        // closes every popup now.
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.file_menu = true;
            shell.split_menu = Some(SplitMenu::Export);
            shell.open_device(cx);
        });
        window.draw();
        assert!(window.read(|shell, _| !shell.file_menu));
        assert!(window.read(|shell, _| shell.split_menu.is_none()));
        assert!(window.read(|shell, _| shell.device_open));
    }

    #[test]
    fn the_sidebar_printer_list_selects_a_machine_and_screen_switches_put_it_away() {
        // The owner opened the Printer list, switched to Device, and the list stayed floating
        // over the Device screen, blocking its menus. The list must choose through a press
        // and a screen switch must close it (and the preset dialog's own combo popup).
        let (_app, mut window) = open_shell();
        window.draw();
        let (anchor, names, original) = window.update(|shell, _window, cx| {
            let slice = shell.slice.read(cx);
            (
                slice
                    .row_anchor(PresetKind::Machine)
                    .get()
                    .expect("the Printer row reports its bounds"),
                slice.preset_names_for(PresetKind::Machine),
                slice.preset_name(PresetKind::Machine).to_owned(),
            )
        });
        let target = names
            .iter()
            .find(|name| **name != original)
            .expect("the fixture offers a second machine")
            .clone();
        let row_press = gpui::point(anchor.left() + px(40.0), anchor.top() + px(19.0));
        window.simulate_click(row_press, MouseButton::Left);
        window.draw();
        assert!(
            window.read(|shell, cx| shell.slice.read(cx).preset_menu_open()),
            "the Printer row did not open its list"
        );
        let row_index = names.iter().position(|name| *name == target).unwrap();
        let option = gpui::point(
            anchor.left() + px(60.0),
            anchor.bottom() + px(4.0) + px(6.0 + 32.0 * row_index as f32 + 16.0),
        );
        // Real pointer input waits a frame between press and release; a press must stay a
        // click, not put the drag shield over the row before the release arrives (D227).
        window.simulate_mouse_down(option, MouseButton::Left);
        window.draw();
        assert!(
            !window.read(|shell, _| shell.floating.dragging()),
            "pressing a menu row started a drag shield over it"
        );
        window.simulate_mouse_up(option, MouseButton::Left);
        window.draw();
        window.update(|shell, _window, cx| {
            assert_eq!(
                shell.slice.read(cx).preset_name(PresetKind::Machine),
                target
            );
            assert!(
                !shell.slice.read(cx).preset_menu_open(),
                "choosing a printer left its list open"
            );
        });

        // Open the list again, then switch screens: no popup may survive over Device or Home.
        window.simulate_click(row_press, MouseButton::Left);
        window.draw();
        window.update(|shell, _window, cx| {
            assert!(shell.slice.read(cx).preset_menu_open());
            shell.open_device(cx);
        });
        assert!(
            !window.read(|shell, cx| shell.slice.read(cx).preset_menu_open()),
            "the printer list survived the switch to Device"
        );
        window.update(|shell, _window, cx| {
            shell.open_home(cx);
            shell.open_preset_editor(PresetKind::Machine, cx);
            shell.open_preset_combo(cx);
        });
        window.draw();
        assert!(window.read(|shell, _| shell.preset_editor_open() && shell.preset_combo.open));
        window.update(|shell, _window, cx| shell.open_device(cx));
        window.update(|shell, _window, _| {
            assert!(
                !shell.preset_editor_open(),
                "the preset dialog survived the switch to Device"
            );
            assert!(
                !shell.preset_combo.open,
                "the preset combo popup survived the switch to Device"
            );
        });
    }

    #[test]
    fn the_device_screen_is_a_mode_and_the_channel_owns_it() {
        // Device is a screen over the plate, as Home is: one replaces the other, and the channel
        // can open and close it without a pointer (D148).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.device_open = true;
            shell.home_open = false;
            cx.notify();
        });
        window.draw();

        let closed = window
            .update(|shell, _window, cx| shell.execute(Command::Device("close".to_owned()), cx));
        assert_eq!(closed, "ok device closed");
        assert!(!window.read(|shell, _| shell.device_open));

        // Opening Home leaves it, and the refusal names what the verb takes.
        window.update(|shell, _window, cx| {
            shell.device_open = true;
            shell.open_home(cx);
        });
        assert!(!window.read(|shell, _| shell.device_open));

        let refused = window
            .update(|shell, _window, cx| shell.execute(Command::Device("bogus".to_owned()), cx));
        assert!(refused.starts_with("error"), "{refused}");
        assert!(refused.contains("connect"), "{refused}");
    }

    #[test]
    fn the_home_screen_is_a_mode_and_playing_with_a_plate_leaves_it() {
        // Qt's header has Home beside Model and Preview, and Home is an overlay over the plate
        // (`HomeView.qml`, `z: 8`) rather than a screen the plate is rebuilt for (D144).
        let (_app, mut window) = open_shell();
        assert!(!window.read(|shell, _| shell.home_is_open()));
        assert_eq!(
            window.update(|shell, _window, cx| shell.execute(Command::Home, cx)),
            "ok home"
        );
        window.draw();
        assert!(window.read(|shell, _| shell.home_is_open()));

        // Choosing a plate mode puts Home away, the way a mode chip does.
        window.update(|shell, _window, cx| {
            shell.execute(Command::Mode(false), cx);
        });
        window.draw();
        assert!(
            !window.read(|shell, _| shell.home_is_open()),
            "Home stayed up over the model screen"
        );
    }
    #[test]
    fn the_grip_drags_the_panel_it_may_not_shrink_it_and_a_double_click_puts_it_back() {
        // Qt's `panelResizeHandle` (`main.qml:1640-1680`): dragging away from the docked
        // edge grows the panel, 320..680 is the range, and a double-click returns it to
        // `Metrics.settingsWidth` (D185).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.panel_on_left = true;
            shell.panel_width = crate::theme::DEFAULT_PANEL_WIDTH;
            shell.press_panel_grip(100.0, 1, cx);
            shell.drag_panel_grip(180.0, cx);
            assert_eq!(
                shell.panel_width,
                crate::theme::DEFAULT_PANEL_WIDTH + 80.0,
                "80 px to the right is 80 px wider"
            );
            // Past the maximum it stops at the maximum, not at the pointer.
            shell.drag_panel_grip(2000.0, cx);
            assert_eq!(shell.panel_width, crate::theme::PANEL_MAX_WIDTH);
            shell.drag_panel_grip(-2000.0, cx);
            assert_eq!(shell.panel_width, crate::theme::PANEL_MIN_WIDTH);
            // Docked on the right, dragging *left* grows it: the sign follows the side.
            shell.panel_on_left = false;
            shell.press_panel_grip(500.0, 1, cx);
            shell.drag_panel_grip(440.0, cx);
            assert_eq!(
                shell.panel_width,
                crate::theme::PANEL_MIN_WIDTH + 60.0,
                "60 px to the left is 60 px wider when the panel is on the right"
            );
            // And a double-click is Qt's reset.
            shell.press_panel_grip(500.0, 2, cx);
            assert_eq!(shell.panel_width, crate::theme::DEFAULT_PANEL_WIDTH);
            assert!(shell.panel_drag.is_none(), "a double-click ends the drag");
        });
    }
    #[test]
    fn the_panel_grip_stays_out_of_popups_but_still_drags_the_panel() {
        // The grip used to be a deferred priority-1 child of the middle row, so its hairline
        // painted over every popup. It now sits above the workspace and below the overlays
        // (D215): the pointer still drags it, and a press under the preset dialog's scrim is the
        // dialog's, not the panel's.
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.panel_on_left = true;
            shell.panel_width = crate::theme::DEFAULT_PANEL_WIDTH;
            cx.notify();
        });
        window.draw();
        let grip = gpui::point(px(crate::theme::DEFAULT_PANEL_WIDTH), px(400.0));
        window.simulate_mouse_down(grip, MouseButton::Left);
        assert!(
            window.read(|shell, _| shell.panel_drag.is_some()),
            "the press missed the panel grip"
        );
        window.draw();
        let moved = grip + gpui::point(px(40.0), px(0.0));
        window.simulate_event(MouseMoveEvent {
            position: moved,
            pressed_button: Some(MouseButton::Left),
            modifiers: gpui::Modifiers::default(),
        });
        window.simulate_mouse_up(moved, MouseButton::Left);
        assert_eq!(
            window.read(|shell, _| shell.panel_width),
            crate::theme::DEFAULT_PANEL_WIDTH + 40.0
        );

        let width_before = window.read(|shell, _| shell.panel_width);
        window.update(|shell, _window, cx| {
            shell.open_preset_editor(PresetKind::Process, cx);
        });
        window.draw();
        let grip_now = gpui::point(px(width_before), px(400.0));
        window.simulate_mouse_down(grip_now, MouseButton::Left);
        window.draw();
        window.simulate_mouse_up(grip_now, MouseButton::Left);
        window.draw();
        assert_eq!(
            window.read(|shell, _| shell.panel_width),
            width_before,
            "a press under the dialog resized the panel"
        );
        assert!(
            !window.read(|shell, _| shell.panel_drag.is_some()),
            "the panel grip took a press meant for the dialog"
        );

        window.update(|shell, _window, cx| shell.close_preset_editor(cx));
        window.draw();
        window.simulate_mouse_down(grip_now, MouseButton::Left);
        assert!(
            window.read(|shell, _| shell.panel_drag.is_some()),
            "the grip stopped taking presses after the dialog closed"
        );
        window.simulate_mouse_up(grip_now, MouseButton::Left);
    }

    /// The camera's position, as the viewport can print it.
    fn camera_angles(window: &gpui::TestAppWindow<Shell>) -> String {
        window.read(|shell, cx| format!("{:?}", shell.viewport.read(cx).camera()))
    }

    #[test]
    fn a_click_beside_an_open_menu_closes_it_instead_of_turning_the_plate() {
        // Qt's file menu is a full-window overlay with a `MouseArea` that closes it
        // (`main.qml:2286-2290`); without the same shield a press beside the menu reached the
        // viewport and the plate began to orbit with the menu still up (D189).
        let (_app, mut window) = open_shell();
        window.update(|shell, _window, cx| {
            shell.file_menu = true;
            cx.notify();
        });
        window.draw();
        // The camera's own numbers, as the viewport reports them: a press that reaches the
        // 3D view moves these.
        let before = camera_angles(&window);
        // Somewhere over the plate, well away from the menu's own rows.
        window.simulate_click(gpui::point(px(900.0), px(700.0)), MouseButton::Left);
        window.draw();
        assert!(
            window.read(|shell, _| !shell.file_menu),
            "the press beside the menu closed it"
        );
        assert_eq!(before, camera_angles(&window), "the camera did not move");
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

impl Shell {
    /// Says one sentence in the viewport's toast, and takes it away six seconds later.
    ///
    /// This is Qt's pair: `setStatus(text)` stores the sentence and restarts `statusTimer`, whose
    /// 6 000 ms interval clears it (`main.qml:711`, `main.qml:1035`). The timer carries a serial
    /// so a later message is not cleared early by an earlier one's clock — Qt's single
    /// `restart()` gets the same property from having one timer.
    /// A press on the grip: where the pointer was, and the width it started from.
    ///
    /// A second press within the double-click window puts the width back to Qt's
    /// `Metrics.settingsWidth`, which is what `onDoubleClicked` does there
    /// (`main.qml:1678`).
    pub(super) fn press_panel_grip(&mut self, x: f32, clicks: usize, cx: &mut Context<Self>) {
        if clicks >= 2 {
            self.panel_width = crate::theme::DEFAULT_PANEL_WIDTH;
            crate::theme::set_panel_width(self.panel_width);
            self.panel_drag = None;
            cx.notify();
            return;
        }
        self.panel_drag = Some((x, self.panel_width));
        cx.notify();
    }

    /// A move while the grip is held: the panel grows as the pointer moves away from its
    /// docked edge, clamped to the range Qt clamps to.
    pub(super) fn drag_panel_grip(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some((press_x, press_width)) = self.panel_drag else {
            return;
        };
        // Dragging *away* from the docked edge grows the panel: Qt's
        // `delta * (panelOnLeft ? 1 : -1)`.
        let delta = x - press_x;
        let grown = press_width + if self.panel_on_left { delta } else { -delta };
        let clamped = grown.clamp(crate::theme::PANEL_MIN_WIDTH, crate::theme::PANEL_MAX_WIDTH);
        if (self.panel_width - clamped).abs() > 0.01 {
            self.panel_width = clamped;
            cx.notify();
        }
    }

    /// Letting the grip go: the width is remembered once, on release, rather than on
    /// every pixel of a drag.
    pub(super) fn release_panel_grip(&mut self, cx: &mut Context<Self>) {
        if self.panel_drag.take().is_some() {
            crate::theme::set_panel_width(self.panel_width);
            cx.notify();
        }
    }
    /// The grip on the docked sidebar's inner edge.
    ///
    /// Qt's `panelResizeHandle` (`main.qml:1640-1680`): a 10 px strip whose 2 px line is
    /// `Colors.separator` until the pointer is on it, then `Colors.accent`; dragging away from
    /// the docked edge widens the panel, the width is clamped to 320..680, and a double-click
    /// puts it back to 514. The strip is drawn over the boundary rather than between the two
    /// columns, so it costs the viewport no width (D185).
    /// A full-window shield under every overlay, so a click meant for a menu never reaches the
    /// plate.
    ///
    /// Qt gets this from the overlay itself: its `fileMenu` is an `Item` covering the window
    /// with a `MouseArea { anchors.fill: parent; onClicked: root.fileMenuVisible = false }`
    /// (`main.qml:2286-2290`), and every other floating panel is a child of that overlay. This
    /// window draws its popups as separate layers, so without a shield a click beside the File
    /// menu went through to the viewport: the plate turned and the menu stayed open (D189).
    ///
    /// It is *under* the overlays (they are drawn after it) and *over* the workspace, and it
    /// closes the transient ones — the menus — while leaving a card up to be dismissed by its
    /// own button or Escape, which is what Qt's cards do.
    pub(super) fn modal_shield(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut shield: gpui::Stateful<gpui::Div> = div().id("modal-shield").absolute().inset_0();
        if self.overlay_is_modal(cx) {
            shield = shield.on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    // The press belongs to the overlay layer, not to what is under it.
                    cx.stop_propagation();
                    let mut closed = false;
                    if this.file_menu {
                        this.file_menu = false;
                        closed = true;
                    }
                    if this.split_menu.take().is_some() {
                        closed = true;
                    }
                    if this.page_menu {
                        this.page_menu = false;
                        closed = true;
                    }
                    if this.slice.read(cx).preset_menu_open() {
                        this.slice
                            .update(cx, |slice, cx| slice.close_preset_menu(cx));
                        closed = true;
                    }
                    if closed {
                        cx.notify();
                    }
                }),
            );
        }
        shield
    }

    /// Whether anything floating is up that a click must not pass through.
    fn overlay_is_modal(&self, cx: &Context<Self>) -> bool {
        // The preset list lives in the slice panel, so it has to be asked rather than read.
        let preset_menu = self.slice.read(cx).preset_menu_open();
        preset_menu
            || self.file_menu
            || self.split_menu.is_some()
            || self.page_menu
            || self.shortcuts_open
            || self.preferences_open
            || self.about_open
            || self.close_guard_open
            || self.name_prompt_open
            || self.catalogue_open
    }

    /// Opens Qt's text dialog, and gives it the keyboard on the next frame.
    pub(super) fn open_text_dialog(&mut self, cx: &mut Context<Self>) {
        self.text_dialog_open = true;
        self.text_dialog_needs_focus = true;
        self.text_dialog.open();
        cx.notify();
    }

    /// Builds a line of text into the plate as one object, and returns what was said about it.
    fn add_text_object(
        &mut self,
        label: String,
        mesh: nextlayer_core::ModelMesh,
        cx: &mut Context<Self>,
    ) -> Option<nextlayer_core::ObjectId> {
        // Qt names the object `text` and labels it with the line itself, cut to 24 characters
        // (`PlateDocument.cpp:562-563`); the drawer shows the name, so the label is what a
        // person reads there.
        let _ = &label;
        self.viewport.update(cx, |viewport, cx| {
            viewport.add_generated_object(format!("text: {label}"), mesh, cx)
        })
    }

    pub(super) fn panel_grip(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let on_left = self.panel_on_left;
        let width = self.panel_width;
        let dragging = self.panel_drag.is_some();
        // The strip straddles the boundary: half on the panel, half on the viewport.
        let offset = (width - 5.0).max(0.0);
        let place = move |element: gpui::Stateful<gpui::Div>| {
            if on_left {
                element.left(px(offset))
            } else {
                element.right(px(offset))
            }
        };
        place(
            div()
                .id("panel-grip")
                .absolute()
                .top_0()
                .h_full()
                .w(px(10.0))
                .flex()
                .justify_center()
                .cursor_col_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                        // A press that starts a resize is the grip's, not the viewport's: without
                        // this the camera orbits while the panel is being widened.
                        cx.stop_propagation();
                        this.press_panel_grip(f32::from(event.position.x), event.click_count, cx);
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        return;
                    }
                    let Some((press_x, press_width)) = this.panel_drag else {
                        return;
                    };
                    cx.stop_propagation();
                    let _ = (press_x, press_width);
                    this.drag_panel_grip(f32::from(event.position.x), cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                        this.release_panel_grip(cx);
                    }),
                )
                .child(div().w(px(2.0)).h_full().bg(rgb(if dragging {
                    palette.primary
                } else {
                    palette.edge
                }))),
        )
    }
    /// Puts a card in the middle of the window, over everything else.
    ///
    /// Qt centres its dialogs on the window rather than on the viewport: at a narrow size a
    /// card centred on the viewport would sit under the settings sidebar.
    fn modal_card(&self, card: impl IntoElement) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }
    pub(super) fn say(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.notice = Some(text.into());
        self.notice_serial = self.notice_serial.wrapping_add(1);
        let serial = self.notice_serial;
        // The interval is a preference, as it is in Qt: its Preferences has a slider for the
        // status message's seconds and this reads the same setting (D184).
        let seconds = crate::theme::status_seconds();
        cx.spawn(async move |shell: gpui::WeakEntity<Shell>, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs_f64(seconds))
                .await;
            let _ = shell.update(cx, |shell, cx| {
                if shell.notice_serial == serial && shell.notice.is_some() {
                    shell.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Shell {
    /// Qt's measure readout: a card at the viewport's bottom-left while the ruler is armed
    /// (`Viewport.qml:1304-1356`). Three lines - the distance, the three components, and the
    /// angle off vertical - and a sentence before the second point lands.
    pub(super) fn measure_card(&self, cx: &Context<Self>) -> gpui::AnyElement {
        if self.tool != Tool::Measure {
            return div().into_any_element();
        }
        let palette = Theme::current(cx).palette;
        let points = self.viewport.read(cx).measure_points();
        let mut card = div()
            .absolute()
            .left(px(CARD_BESIDE_RAIL))
            .bottom(px(Metrics::FOOTER_HEIGHT + Metrics::SPACING * 2.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(Metrics::SPACING * 2.0))
            .py(px(Metrics::SPACING))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.primary))
            .font_family(FONT_FAMILY);
        let (headline, components, angle) = match (points[0], points[1]) {
            (Some(a), Some(b)) => {
                let delta = b - a;
                let distance = delta.length();
                let from_vertical = if distance > 1.0e-6 {
                    (delta.z / distance).clamp(-1.0, 1.0).acos().to_degrees()
                } else {
                    0.0
                };
                (
                    format!("distance {distance:.2} mm"),
                    format!("dx {:.2}  dy {:.2}  dz {:.2} mm", delta.x, delta.y, delta.z),
                    format!("angle from vertical {from_vertical:.1}°"),
                )
            }
            (Some(_), None) => (
                "measure: click the second point".to_owned(),
                String::new(),
                String::new(),
            ),
            _ => (
                "measure: click two points, on the model or on the bed".to_owned(),
                String::new(),
                String::new(),
            ),
        };
        card = card.child(
            div()
                .text_size(px(TypeScale::CAPTION))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(palette.text))
                .child(headline),
        );
        for line in [components, angle] {
            if !line.is_empty() {
                card = card.child(
                    div()
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_dim))
                        .child(line),
                );
            }
        }
        card.into_any_element()
    }
}
