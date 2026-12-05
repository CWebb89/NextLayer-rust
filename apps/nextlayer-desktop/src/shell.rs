//! The application shell: header, side panels, 3D viewport, status bar.
//!
//! The shell owns the `Document` entity and hands it to the viewport and the
//! transform panel. Both observe it, so a command from either one updates the
//! other without the shell passing messages around.

use std::path::PathBuf;

use gpui::{
    AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px, rgb,
};

use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

use nextlayer_core::{Document, ObjectId};

use crate::preview::ToolpathState;
use crate::slice_panel::SlicePanel;
use crate::transform_panel::TransformPanel;
use crate::viewport_view::ViewportView;

pub struct Shell {
    document: Entity<Document>,
    viewport: Entity<ViewportView>,
    panel: Entity<TransformPanel>,
    slice: Entity<SlicePanel>,
    preview: Entity<ToolpathState>,
    /// The last thing a dialog had to say: an open failure, or where a file came from.
    notice: Option<String>,
    /// `--save-gcode` / `--save-project`, applied on the first frame.
    pending_saves: (Option<PathBuf>, Option<PathBuf>),
}

impl Shell {
    pub fn new(cx: &mut Context<Self>, model: Option<PathBuf>, slice_on_start: bool) -> Self {
        let document = cx.new(|_| Document::new());
        let preview = cx.new(|_| ToolpathState::new());
        let viewport = cx.new(|cx| ViewportView::new(cx, document.clone(), preview.clone()));

        // The file is opened before the slice panel exists, so `--slice` has something
        // to slice by the time it is asked.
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

        let panel = cx.new(|cx| TransformPanel::new(cx, document.clone()));
        let slice = cx.new(|cx| SlicePanel::new(cx, document.clone(), preview.clone()));
        if slice_on_start {
            slice.update(cx, |slice, cx| slice.start(cx));
        }

        Self {
            document,
            viewport,
            panel,
            slice,
            preview,
            notice: None,
            pending_saves: (None, None),
        }
    }

    /// Records paths to write when the slice finishes, for the command line.
    pub fn with_auto_saves(mut self, gcode: Option<PathBuf>, project: Option<PathBuf>) -> Self {
        // The panel owns the save machinery, and `Shell::new` has no context to reach it
        // with, so the paths are stashed and handed over on the first frame.
        self.pending_saves = (gcode, project);
        self
    }

    /// Applies [`Self::with_auto_saves`] once the shell has a context.
    fn apply_pending_saves(&mut self, cx: &mut Context<Self>) {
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
            .child(label)
            .child(
                div()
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

    fn status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let document = self.document.read(cx);
        let objects = document.objects().len();
        let undo = document.undo_depth();
        let redo = document.redo_depth();
        let next_undo = document
            .next_undo_label()
            .map(|label| format!("undo {label}"))
            .unwrap_or_else(|| "no history".to_string());
        let status = self.viewport.read(cx).status_text(cx);
        let slicing = self.slice.read(cx).status_text(cx);
        let preview = self.preview.read(cx).summary();
        let notice = self.notice.clone();
        div()
            .h(px(Metrics::STATUS_BAR_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .px(px(Metrics::PANEL_MARGIN))
            .bg(rgb(palette.surface_low))
            .border_t_1()
            .border_color(rgb(palette.edge))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(palette.text_dim))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .text_size(px(TypeScale::BODY))
                    .child(status)
                    .child(slicing)
                    .when_some(notice, |row, notice| row.child(notice))
                    .when_some(preview, |row, preview| row.child(preview))
                    .child(format!("Plate: {objects}"))
                    .child(format!("Undo: {undo} · Redo: {redo} ({next_undo})")),
            )
            .child("Del delete · Ctrl+D duplicate · Ctrl+Z undo · Ctrl+Shift+Z redo")
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending_saves(cx);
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
                    .child(self.objects_panel(cx))
                    // The viewport fills the space the two fixed panels leave. It needs
                    // an explicit `flex_1` wrapper: the viewport's own root is
                    // `size_full()`, which against a flex row means "100% of the row",
                    // not "what is left".
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .min_w(px(Metrics::VIEWPORT_MIN_WIDTH))
                            .overflow_hidden()
                            .child(self.viewport.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .h_full()
                            .w(px(Metrics::SIDE_PANEL_WIDTH))
                            .bg(rgb(theme.palette.surface_low))
                            .border_l_1()
                            .border_color(rgb(theme.palette.edge))
                            .child(self.panel.clone())
                            .child(self.slice.clone()),
                    ),
            )
            .child(self.status_bar(cx))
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
                            .child("Stage 8 — theme"),
                    ),
            )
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
        let mut window = app.open_window(|_, cx| Shell::new(cx, None, false));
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
