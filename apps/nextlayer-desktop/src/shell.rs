//! The application shell: header, side panels, 3D viewport, status bar.
//!
//! The shell owns the `Document` entity and hands it to the viewport and the
//! transform panel. Both observe it, so a command from either one updates the
//! other without the shell passing messages around.

use std::path::PathBuf;

use gpui::{
    AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px, rgb,
};

use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

use nextlayer_core::{Document, ObjectId};

use crate::icons;
use crate::preview::ToolpathState;
use crate::settings_page::SettingsPage;
use crate::slice_panel::{PanelEvent, SlicePanel};
use crate::transform_panel::TransformPanel;
use crate::viewport_view::ViewportView;

pub struct Shell {
    document: Entity<Document>,
    viewport: Entity<ViewportView>,
    panel: Entity<TransformPanel>,
    slice: Entity<SlicePanel>,
    settings: Entity<SettingsPage>,
    /// Whether the right-hand column is the settings page rather than the slice panel. The
    /// Qt application offers both from the same workspace.
    settings_open: bool,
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
            settings_open: false,
            _panel_events: panel_events,
            tool_move: false,
            preview,
            notice: None,
            pending_saves: (None, None),
            pending_overrides: Vec::new(),
            pending_slice: slice_on_start,
        }
    }

    /// Opens with the settings page showing, for `--settings` and for screenshots.
    pub fn with_settings_open(mut self, open: bool) -> Self {
        self.settings_open = open;
        self
    }

    /// Records paths to write when the slice finishes, for the command line.
    pub fn with_auto_saves(mut self, gcode: Option<PathBuf>, project: Option<PathBuf>) -> Self {
        // The panel owns the save machinery, and `Shell::new` has no context to reach it
        // with, so the paths are stashed and handed over on the first frame.
        self.pending_saves = (gcode, project);
        self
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

    /// One row in the objects list. Clicking it selects that object.
    fn object_row(
        id: ObjectId,
        label: String,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        div()
            .id(("object", id.get() as usize))
            .flex()
            .items_center()
            .justify_between()
            .px(px(Metrics::CONTROL_PADDING_X))
            .h(px(Metrics::ROW_HEIGHT))
            .rounded(px(Metrics::RADIUS_SMALL))
            .mx(px(Metrics::SPACING))
            .text_size(px(TypeScale::SMALL))
            .text_color(rgb(palette.text))
            .when(selected, |row| {
                row.bg(rgb(palette.primary))
                    .text_color(rgb(palette.on_primary))
            })
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(if selected {
                        palette.on_primary
                    } else {
                        palette.text_dim
                    }))
                    .child(id.to_string()),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.document.update(cx, |document, cx| {
                    document.select(Some(id));
                    cx.notify();
                });
                cx.notify();
            }))
    }

    fn objects_panel(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let rows: Vec<(ObjectId, String, bool)> = {
            let document = self.document.read(cx);
            let selection = document.selection();
            document
                .objects()
                .iter()
                .map(|object| {
                    (
                        object.id,
                        format!("{} · {} tris", object.name, object.triangle_count()),
                        Some(object.id) == selection,
                    )
                })
                .collect()
        };

        let mut panel = div()
            .flex()
            .flex_col()
            .h_full()
            .w(px(Metrics::OBJECTS_PANEL_WIDTH))
            .bg(rgb(palette.surface_low))
            .border_r_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::PANEL_PADDING))
                    .pb(px(Metrics::SPACING))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .child("OBJECTS"),
            );

        if rows.is_empty() {
            return panel.child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .py_1()
                    .text_size(px(TypeScale::SMALL))
                    .text_color(rgb(palette.text_muted))
                    .child("No objects loaded"),
            );
        }

        for (id, label, selected) in rows {
            panel = panel.child(Self::object_row(id, label, selected, cx));
        }
        panel
    }

    /// The footer: what the plate will cost on the left, the buttons on the right.
    ///
    /// The Qt application's footer is 64 px and carries the slice button; putting the one
    /// action that matters beside the numbers it produces means a person never has to look
    /// in two places to answer "what will this cost and how do I start it".
    fn footer(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let slice = self.slice.read(cx);
        let running = slice.is_running();
        let can_save = slice.result().is_some();
        let has_objects = !self.document.read(cx).objects().is_empty();
        let status = slice.status_text(cx);
        // The first line is the summary; this one is the numbers that only matter when
        // something looks wrong, which is the order the Qt footer prints them in.
        let cost = slice.result().map(|result| {
            format!(
                "{} moves  ·  {:.0} ms planning  ·  {}",
                result.report.moves,
                result.elapsed_ms,
                result.verification()
            )
        });
        let preview = self.preview.read(cx).summary();
        let notice = self.notice.clone();
        let objects = self.document.read(cx).objects().len();

        let button = |id: &'static str, label: String, primary: bool, enabled: bool| {
            div()
                .id(id)
                .px(px(Metrics::CONTROL_PADDING_X))
                .h(px(Metrics::CONTROL_HEIGHT))
                .flex()
                .items_center()
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(if primary && enabled {
                    palette.primary
                } else {
                    palette.surface_container
                }))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(if primary && enabled {
                    palette.on_primary
                } else if enabled {
                    palette.text
                } else {
                    palette.text_muted
                }))
                .when(enabled, |button| button.cursor_pointer())
                .child(label)
        };

        div()
            .h(px(Metrics::FOOTER_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .px(px(Metrics::PANEL_MARGIN))
            .gap(px(Metrics::SPACING))
            .bg(rgb(palette.surface))
            .border_t_1()
            .border_color(rgb(palette.edge))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_size(px(TypeScale::BODY))
                            .text_color(rgb(palette.text))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(status),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(
                                cost.or_else(|| preview.clone())
                                    .or_else(|| notice.clone())
                                    .unwrap_or_else(|| {
                                        format!("{objects} object(s) on the plate · ready to slice")
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .id("footer-save-gcode")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.slice.update(cx, |slice, cx| {
                                    slice.save_gcode_dialog(window, cx);
                                });
                            }))
                            .child(button(
                                "footer-save-gcode",
                                "Save G-code".into(),
                                false,
                                can_save,
                            )),
                    )
                    .child(
                        div()
                            .id("footer-save-project")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.slice.update(cx, |slice, cx| {
                                    slice.save_project_dialog(window, cx);
                                });
                            }))
                            .child(button(
                                "footer-save-project",
                                "Save project".into(),
                                false,
                                has_objects,
                            )),
                    )
                    .child(
                        div()
                            .id("footer-cancel")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.slice.update(cx, |slice, cx| slice.cancel(cx));
                            }))
                            .child(button("footer-cancel", "Cancel".into(), false, running)),
                    )
                    .child(
                        div()
                            .id("footer-slice")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.slice.update(cx, |slice, cx| slice.start(cx));
                            }))
                            .child(button("footer-slice", "Slice".into(), true, !running)),
                    ),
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
            .top(px(56.0))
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
        let text = self
            .notice
            .clone()
            .or_else(|| self.viewport.read(cx).status_text(cx).into());
        div()
            .absolute()
            .left(px(12.0))
            .bottom(px(12.0))
            .when_some(text, |toast, text| {
                toast
                    .px(px(Metrics::CONTROL_PADDING_X))
                    .h(px(Metrics::ROW_HEIGHT))
                    .right(px(12.0))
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
                    // The object list and the settings page are both 300–514 px of a
                    // tiled window: showing them at once leaves the viewport too narrow
                    // to be useful, so the settings page takes the list's place as well
                    // as the properties column's.
                    .when(!self.settings_open, |row| row.child(self.objects_panel(cx)))
                    // The viewport fills the space the two fixed panels leave. It needs
                    // an explicit `flex_1` wrapper: the viewport's own root is
                    // `size_full()`, which against a flex row means "100% of the row",
                    // not "what is left".
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .min_w(px(Metrics::VIEWPORT_MIN_WIDTH))
                            .overflow_hidden()
                            .child(self.viewport.clone())
                            // The chrome floats over the viewport, as the Qt
                            // application's does: the tool rail down the left edge and
                            // the status toast in the bottom-left corner.
                            .child(self.tool_rail(cx))
                            .child(self.status_toast(cx))
                            .when(self.tool_move, |area| {
                                area.child(
                                    div()
                                        .absolute()
                                        .left(px(12.0))
                                        .top(px(56.0))
                                        .child(self.panel.clone()),
                                )
                            }),
                    )
                    .when(self.settings_open, |row| row.child(self.settings.clone()))
                    .when(!self.settings_open, |row| {
                        row.child(
                            div()
                                .flex()
                                .flex_col()
                                .h_full()
                                .w(px(Metrics::SIDE_PANEL_WIDTH))
                                .bg(rgb(theme.palette.surface_low))
                                .border_l_1()
                                .border_color(rgb(theme.palette.edge))
                                .child(self.slice.clone()),
                        )
                    }),
            )
            .child(self.footer(cx))
            .child(self.preset_popup(cx))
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
                            .text_size(px(TypeScale::TITLE))
                            .text_color(rgb(palette.primary))
                            .child("NextLayer"),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text_dim))
                            .child("Rust"),
                    )
                    .child(
                        div()
                            .id("open-file")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_file_dialog(window, cx);
                            }))
                            .child(chip("open-file", "Open…".to_string(), false)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(Metrics::SPACING * 2.0))
                    .child(
                        div()
                            .id("settings-toggle")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.toggle_settings(cx);
                            }))
                            .child(chip(
                                "settings-toggle",
                                if self.settings_open {
                                    "Preview"
                                } else {
                                    "Settings"
                                }
                                .to_string(),
                                self.settings_open,
                            )),
                    )
                    .child(
                        div()
                            .id("theme")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.cycle_theme(cx);
                            }))
                            .child(chip("theme", theme.scheme.label().to_string(), false)),
                    )
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child("Stage 8 — settings"),
                    ),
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

    /// Shows or hides the settings page.
    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = !self.settings_open;
        cx.notify();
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
        window.update(|shell, _window, cx| shell.toggle_settings(cx));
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
