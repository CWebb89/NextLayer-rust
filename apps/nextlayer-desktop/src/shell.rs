//! The application shell: header, side panels, 3D viewport, status bar.
//!
//! The shell owns the `Document` entity and hands it to the viewport and the
//! transform panel. Both observe it, so a command from either one updates the
//! other without the shell passing messages around.

use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px, relative, rgb,
};

use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

use nextlayer_core::{Document, ObjectId};
use nextlayer_viewport::{Projection, ViewPreset};

use crate::control::{Command, ControlServer};
use crate::icons;
use crate::preset_card::{PresetCard, PresetCardEvent};
use crate::preview::ToolpathState;
use crate::settings_page::SettingsPage;
use crate::slice_panel::{PanelEvent, PresetKind, SlicePanel};
use crate::transform_panel::TransformPanel;
use crate::viewport_view::ViewportView;

/// How many plates a session has.
///
/// One: `Document` holds a single bed and a single object list, so multi-plate is not built
/// (`docs/FEATURES.md`, brief stage 7 item 1). This constant exists so the menus can say so
/// out loud — `Slice all plates` is disabled *because of this number* — and so that the test
/// which pins the menus fails the day a second plate becomes possible.
pub const PLATE_COUNT: usize = 1;

/// The two split buttons over the viewport, and the menu under each chevron.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitMenu {
    /// `Slice plate ▾`: this plate, or every plate (which needs more than one to exist).
    Slice,
    /// `Export G-code ▾`: write the file, or send it to the printer.
    Export,
    /// `Plate 1 ▾`: the plate's own actions. With one bed there is a list of one, so this
    /// menu does the things a plate can have done to it today and says why the rest is off.
    Plate,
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
                    "every plate"
                } else {
                    "only one plate"
                },
                has_objects && !running && plates > 1,
            ),
        ],
        SplitMenu::Plate => vec![
            (
                "plate-drop",
                "Drop to bed",
                "every object on the plate",
                has_objects,
            ),
            (
                "plate-arrange",
                "Arrange",
                "no overlap",
                has_objects && plates >= 1,
            ),
            (
                "plate-add",
                "Add plate…",
                "multi-plate",
                // One bed per document: `PLATE_COUNT` is what says so, and the row is drawn
                // disabled rather than left out, so the menu names the gap instead of hiding
                // it. The day a second plate exists, `PLATE_COUNT` changes and this row opens.
                false,
            ),
        ],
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
        let slice = cx.new(|cx| SlicePanel::open(library, cx, document.clone(), preview.clone()));
        let settings = cx.new(|cx| SettingsPage::new(cx, slice.clone()));
        // A gear on a preset row asks for that scope's settings; a panel cannot open a page,
        // so it says so and the window does it.
        let panel_events = cx.subscribe(&slice, |shell, _slice, event, cx| {
            let PanelEvent::EditScope(scope) = event;
            let scope = scope.clone();
            shell
                .settings
                .update(cx, |page, cx| page.show_location(&scope, cx));
            shell.settings_open = true;
            cx.notify();
        });
        // Saving a preset is a card over the viewport; the window is what knows where it goes
        // and what to say about the file.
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
            settings_open: true,
            file_menu: false,
            file_anchor: Default::default(),
            split_menu: None,
            slice_anchor_menu: Default::default(),
            export_anchor_menu: Default::default(),
            plate_anchor_menu: Default::default(),
            _panel_events: panel_events,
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
            SplitMenu::Plate => self.plate_anchor_menu.clone(),
        }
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
        let entries = split_entries(
            menu,
            PLATE_COUNT,
            !self.document.read(cx).objects().is_empty(),
            self.slice.read(cx).is_running(),
            self.slice.read(cx).result().is_some(),
        );
        let mut list = div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_high))
            .border_1()
            .border_color(rgb(palette.edge))
            .py(px(4.0));
        if menu == SplitMenu::Plate {
            // The list of plates, which is a list of one: the name and what it measures. A
            // menu that showed a single tickable row and nothing else would be theatre; this
            // row is what a plate selector is *for*, and the actions under it are real.
            let (width, depth) = {
                let bed = self.document.read(cx).bed();
                (bed.width_mm, bed.depth_mm)
            };
            let (plate_name, plate_id) = {
                let document = self.document.read(cx);
                (document.plate_name().to_owned(), document.plate_id())
            };
            let _ = plate_id;
            list = list.child(
                div()
                    .h(px(Metrics::ROW_HEIGHT))
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .border_b_1()
                    .border_color(rgb(palette.edge))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.primary))
                    .child(format!("✓ {plate_name}"))
                    .child(
                        div()
                            .flex_1()
                            .text_align(gpui::TextAlign::Right)
                            .text_size(px(TypeScale::SMALL - 3.0))
                            .text_color(rgb(palette.text_muted))
                            .child(format!("{width:.0} × {depth:.0} mm")),
                    ),
            );
        }
        for (id, label, hint, enabled) in entries {
            list = list.child(
                div()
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
                    }))
                    .when(enabled, |row| {
                        row.cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.surface_container)))
                    })
                    .child(div().flex_none().child(label))
                    .child(
                        // One line, elided: a hint that wraps turns a row of three words into
                        // a paragraph and pushes the row below it out of the menu.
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
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if !enabled {
                            return;
                        }
                        this.split_menu = None;
                        match id {
                            "slice-plate" => {
                                this.slice.update(cx, |slice, cx| slice.start(cx));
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
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_file_dialog(window, cx);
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
    fn status_toast(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        // What just happened, or what the last slice cost. The footer that used to carry this
        // is gone (the Qt application has no footer in Model mode); the object card says what
        // is on the plate, so this is only the status line.
        let text = self
            .notice
            .clone()
            .or_else(|| Some(self.slice.read(cx).status_text(cx)));
        div()
            .absolute()
            .left(px(12.0))
            .bottom(px(96.0))
            .when_some(text, |toast, text| {
                toast
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .h(px(Metrics::ROW_HEIGHT))
                    .max_w(px(460.0))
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending(cx);
        self.start_control(cx);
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
            .child(self.preset_popup(cx))
            .child(self.file_popup(cx))
            .child(self.split_popup(cx))
    }
}

impl Shell {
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
            Command::Menu(name) => {
                self.file_menu = false;
                self.split_menu = match name.as_str() {
                    "plate" => Some(SplitMenu::Plate),
                    "slice" => Some(SplitMenu::Slice),
                    "export" => Some(SplitMenu::Export),
                    _ => None,
                };
                cx.notify();
                match self.split_menu {
                    Some(SplitMenu::Plate) => "ok plate menu".to_owned(),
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
            "theme {}\nmachine {}\nprocess {}\nfilament {}\nprofile {}\nobjects {}\nselection {}\nbed {:.0}x{:.0}\nsettings {}\nlocation {}\ntool {}\ncard {}\nslice {}\noverrides {}\npreview {}",
            Theme::current(cx).scheme.label(),
            slice.machine_name(),
            slice.process_name(),
            slice.filament_name(),
            slice.profile_label(),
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
        let with_a_plate = split_entries(SplitMenu::Slice, 1, true, false, false);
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

        let empty_plate = split_entries(SplitMenu::Slice, 1, false, false, false);
        assert!(!empty_plate[0].3, "an empty plate cannot be sliced");

        let running = split_entries(SplitMenu::Slice, 1, true, true, false);
        assert!(!running[0].3, "no second slice while one is running");

        // The day a second plate exists this test fails, which is the point: the menus have
        // to grow with the application instead of quietly staying wrong.
        let two_plates = split_entries(SplitMenu::Slice, 2, true, false, false);
        assert!(two_plates[1].3);

        let no_result = split_entries(SplitMenu::Export, 2, true, false, false);
        assert!(!no_result[0].3, "there is nothing to export before a slice");
        assert!(!no_result[1].3, "no printer host yet");
        assert_eq!(no_result[1].2, "no printer host yet");

        let sliced = split_entries(SplitMenu::Export, 2, true, false, true);
        assert!(sliced[0].3);

        // The plate menu: the plate's own actions are live, and the one this application
        // cannot do says why rather than disappearing.
        let plate = split_entries(SplitMenu::Plate, PLATE_COUNT, true, false, false);
        assert_eq!(plate[0].1, "Drop to bed");
        assert!(plate[0].3);
        assert_eq!(plate[1].1, "Arrange");
        assert!(plate[1].3);
        assert_eq!(plate[2].1, "Add plate…");
        assert!(
            !plate[2].3,
            "one bed per document: adding a plate is not built"
        );
        assert_eq!(plate[2].2, "multi-plate");
        let empty = split_entries(SplitMenu::Plate, PLATE_COUNT, false, false, false);
        assert!(!empty[0].3, "an empty plate has nothing to drop");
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
