// SPDX-License-Identifier: AGPL-3.0-or-later
//! The transform panel: numeric position, rotation and scale for the selection.
//!
//! Every edit goes through `Document::set_placement`, so a typed number, a stepper
//! click and a gizmo drag all produce the same kind of undo step and the same
//! transform the renderer draws and HFW will slice.
//!
//! GPUI-CE has no text-input widget (checked in `gpui-ce` 0.3.0: keystrokes and IME
//! plumbing exist, a field does not), so this file has a small one: click a value,
//! type, Enter commits, Escape cancels. It is deliberately narrow — digits, a dot,
//! a minus sign — because a slicer's numeric fields do not need rich text.

use gpui::{
    App, ClickEvent, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px, rgb,
};

use nextlayer_core::{Axis, Document, Placement};

use crate::text_field::{self, TextField};
use crate::theme::{FONT_FAMILY, Metrics, Theme, TypeScale};

const TEXT: u32 = 0xe6e8ec;
const TEXT_DIM: u32 = 0x9aa2af;
const FIELD_BG: u32 = 0x23272f;
const FIELD_EDITING_BG: u32 = 0x35507a;

/// One editable number: a component of the position, the rotation or the scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Position(Axis),
    Rotation(Axis),
    Scale(Axis),
}

impl Field {
    /// Every field, in panel order.
    pub const ALL: [Field; 9] = [
        Field::Position(Axis::X),
        Field::Position(Axis::Y),
        Field::Position(Axis::Z),
        Field::Rotation(Axis::X),
        Field::Rotation(Axis::Y),
        Field::Rotation(Axis::Z),
        Field::Scale(Axis::X),
        Field::Scale(Axis::Y),
        Field::Scale(Axis::Z),
    ];

    /// The axis this field edits.
    pub fn axis(self) -> Axis {
        match self {
            Field::Position(axis) | Field::Rotation(axis) | Field::Scale(axis) => axis,
        }
    }

    /// Group heading this field belongs to.
    pub fn group(self) -> &'static str {
        match self {
            Field::Position(_) => "Position (mm)",
            Field::Rotation(_) => "Rotation (deg)",
            Field::Scale(_) => "Scale",
        }
    }

    /// Short label inside the row.
    pub fn label(self) -> &'static str {
        self.axis().label()
    }

    /// How much one stepper click changes, in the field's own unit.
    pub fn step(self) -> f32 {
        match self {
            Field::Position(_) => 1.0,
            Field::Rotation(_) => 15.0,
            Field::Scale(_) => 0.05,
        }
    }

    /// Current value, from a placement.
    pub fn value(self, placement: &Placement) -> f32 {
        match self {
            Field::Position(_) => self.axis().of(placement.translation_mm),
            Field::Rotation(_) => self.axis().of(placement.rotation_deg),
            Field::Scale(_) => self.axis().of(placement.scale),
        }
    }

    /// A copy of `placement` with this field replaced.
    pub fn set(self, mut placement: Placement, value: f32) -> Placement {
        match self {
            Field::Position(_) => {
                placement.translation_mm = self.axis().set(placement.translation_mm, value);
            }
            Field::Rotation(_) => {
                placement.rotation_deg = self.axis().set(placement.rotation_deg, value);
            }
            Field::Scale(_) => {
                placement.scale = self.axis().set(placement.scale, value);
            }
        }
        placement
    }

    /// How the value is written in the field and in the edit buffer.
    pub fn format(self, value: f32) -> String {
        // A zero that arrived from a subtraction prints as `-0.0`, which reads as a bug in
        // the transform rather than as zero.
        let value = if value == 0.0 { 0.0 } else { value };
        match self {
            Field::Position(_) => format!("{value:.1}"),
            Field::Rotation(_) => format!("{value:.1}"),
            Field::Scale(_) => format!("{value:.2}"),
        }
    }
}

/// A field being typed into.
struct Editing {
    field: Field,
    buffer: TextField,
}

pub struct TransformPanel {
    document: Entity<Document>,
    _document_subscription: Subscription,
    focus_handle: FocusHandle,
    editing: Option<Editing>,
    /// Last rejected input, so the user sees why nothing changed.
    error: Option<String>,
}

impl TransformPanel {
    pub fn new(cx: &mut Context<Self>, document: Entity<Document>) -> Self {
        let subscription = cx.observe(&document, |_, _, cx| cx.notify());
        Self {
            document,
            _document_subscription: subscription,
            focus_handle: cx.focus_handle(),
            editing: None,
            error: None,
        }
    }

    /// Starts typing into a field.
    pub fn begin_edit(&mut self, field: Field, cx: &mut Context<Self>) {
        let Some(placement) = self.selected_placement(cx) else {
            return;
        };
        let value = field.value(&placement);
        self.editing = Some(Editing {
            field,
            // The raw number, not the rounded display: typing "12.5" after "12.4"
            // means 12.5, not 12.45.
            buffer: TextField::starting_from(format_edit(value)),
        });
        self.error = None;
        cx.notify();
    }

    /// Cancels typing, leaving the document alone.
    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let had = self.editing.take().is_some();
        if had {
            cx.notify();
        }
        had
    }

    /// Parses the buffer and applies it as one command.
    pub fn commit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let text = editing.buffer.text().trim().to_owned();
        match text.parse::<f32>() {
            Ok(value) if value.is_finite() => {
                // `apply` sets its own message when the value cannot be used (a zero
                // scale), so it decides whether the error stays cleared.
                if self.apply(editing.field, value, cx) {
                    self.error = None;
                }
            }
            _ => {
                self.error = Some(format!("\"{text}\" is not a number"));
            }
        }
        cx.notify();
    }

    /// Adds (or subtracts) one step of a field.
    pub fn step_field(&mut self, field: Field, steps: f32, cx: &mut Context<Self>) {
        let Some(placement) = self.selected_placement(cx) else {
            return;
        };
        let value = field.value(&placement) + field.step() * steps;
        if self.apply(field, value, cx) {
            self.error = None;
        }
    }

    /// Writes one field into the selected object's placement. Returns whether the
    /// document changed.
    fn apply(&mut self, field: Field, value: f32, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.document.read(cx).selection() else {
            return false;
        };
        let Some(current) = self
            .document
            .read(cx)
            .object(id)
            .map(|object| object.placement)
        else {
            return false;
        };
        let next = field.set(current, value);
        if !next.is_valid() {
            self.error = Some("a zero or negative scale cannot be applied".to_string());
            return false;
        }
        self.document.update(cx, |document, cx| {
            let changed = document.set_placement(id, next);
            if changed {
                cx.notify();
            }
            changed
        })
    }

    fn selected_placement(&self, cx: &App) -> Option<Placement> {
        self.document
            .read(cx)
            .selected()
            .map(|object| object.placement)
    }

    /// Typed characters, backspace, Enter and Escape.
    fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.editing.is_none() {
            return false;
        }
        match text_field::typed(event) {
            text_field::Typed::Cancel => {
                self.cancel_edit(cx);
                true
            }
            text_field::Typed::Accept => {
                self.commit_edit(cx);
                true
            }
            text_field::Typed::Backspace => {
                if let Some(editing) = self.editing.as_mut() {
                    editing.buffer.backspace();
                    cx.notify();
                }
                true
            }
            text_field::Typed::Character(character) => {
                if !text_field::numeric(character) {
                    return false;
                }
                if let Some(editing) = self.editing.as_mut() {
                    // A field is one number: a second dot or a minus after a digit is a
                    // typo, not text.
                    if character == '.' && editing.buffer.text().contains('.') {
                        return true;
                    }
                    if character == '-'
                        && !editing.buffer.is_empty()
                        && !editing.buffer.text().starts_with('-')
                    {
                        return true;
                    }
                    if !editing.buffer.push(character, text_field::numeric) {
                        return true;
                    }
                    cx.notify();
                }
                true
            }
            text_field::Typed::Other => false,
        }
    }

    fn value_row(&self, field: Field, cx: &Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let editing = self
            .editing
            .as_ref()
            .filter(|editing| editing.field == field);
        let display = match editing {
            Some(editing) => format!("{}▏", editing.buffer.text()),
            None => self
                .selected_placement(cx)
                .map(|placement| field.format(field.value(&placement)))
                .unwrap_or_else(|| "—".to_string()),
        };
        let is_editing = editing.is_some();

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1()
            .px_3()
            .py_0p5()
            .child(
                div()
                    .w(px(14.0))
                    .text_xs()
                    .text_color(rgb(TEXT_DIM))
                    .child(field.label()),
            )
            .child(
                div()
                    .id((
                        "field",
                        Field::ALL.iter().position(|f| *f == field).unwrap_or(0),
                    ))
                    .flex_1()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .bg(rgb(if is_editing {
                        FIELD_EDITING_BG
                    } else {
                        FIELD_BG
                    }))
                    .text_color(rgb(if is_editing { TEXT } else { TEXT_DIM }))
                    .text_xs()
                    .cursor_pointer()
                    .child(display)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.begin_edit(field, cx);
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id((
                        "step-down",
                        Field::ALL.iter().position(|f| *f == field).unwrap_or(0),
                    ))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.surface_container))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .cursor_pointer()
                    .child("−")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.step_field(field, -1.0, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id((
                        "step-up",
                        Field::ALL.iter().position(|f| *f == field).unwrap_or(0),
                    ))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .bg(rgb(palette.surface_container))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .cursor_pointer()
                    .child("+")
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.step_field(field, 1.0, cx);
                        cx.notify();
                    })),
            )
    }
}

impl Render for TransformPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selection = self.document.read(cx).selected().cloned();

        let theme = Theme::current(cx);
        let palette = theme.palette;
        // The Qt application's `TransformPanel` shows the fields of the *active tool* — move
        // takes X/Y, rotate takes three angles, scale takes a factor. Only the move tool
        // exists here so far, so the card shows position; rotation and scale get their own
        // cards when their tools do, rather than nine fields under a heading that says Move.
        let fields: Vec<Field> = Field::ALL
            .into_iter()
            .filter(|field| matches!(field, Field::Position(_)))
            .collect();
        let mut column = div()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
            // A floating card over the viewport, 300 px wide like the Qt application's
            // `TransformPanel`: it shows only for a tool that takes numbers, and it is not a
            // docked column. A permanent numeric panel beside the model is a different
            // application's idea of how to move something.
            .w(px(300.0))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_container))
            .border_1()
            .border_color(rgb(palette.edge))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if this.handle_key(event, cx) {
                    cx.notify();
                }
            }))
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::PANEL_PADDING))
                    .pb(px(Metrics::SPACING))
                    .text_size(px(TypeScale::HEADING))
                    .text_color(rgb(palette.text))
                    .child("Move"),
            );

        let Some(selected) = selection else {
            return column.child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .py(px(TypeScale::CAPTION))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child("Select an object to move, rotate or scale it."),
            );
        };

        column = column.child(
            div()
                .px(px(Metrics::PANEL_PADDING))
                .pb(px(4.0))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.primary))
                .child(format!("{} {}", selected.id, selected.name)),
        );

        let mut group = "";
        for field in fields {
            if field.group() != group {
                group = field.group();
                column = column.child(
                    div()
                        .px(px(Metrics::PANEL_PADDING))
                        .pt(px(Metrics::SPACING))
                        .text_size(px(TypeScale::CAPTION))
                        .text_color(rgb(palette.text_muted))
                        .child(group),
                );
            }
            column = column.child(self.value_row(field, cx));
        }

        if let Some(error) = self.error.clone() {
            column = column.child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::SPACING))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.error))
                    .child(error),
            );
        }

        column.child(
            div()
                .px(px(Metrics::PANEL_PADDING))
                .pt(px(Metrics::SPACING))
                .pb(px(Metrics::SPACING))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child("Click a value to type. Drag the gizmo to move."),
        )
    }
}

/// The edit buffer for a value: as few characters as still mean the same number.
fn format_edit(value: f32) -> String {
    // `-0.0` is how f32 prints a zero that arrived from a subtraction; a field that says
    // `-0.0` looks like a bug in the transform, not like zero.
    let value = if value == 0.0 { 0.0 } else { value };
    let rounded = (value * 100.0).round() / 100.0;
    let text = format!("{rounded}");
    if text == "-0" { "0".to_string() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestApp;

    fn cube_mesh() -> nextlayer_core::ModelMesh {
        nextlayer_core::ModelMesh {
            positions: vec![[0.0, 0.0, 0.0], [20.0, 0.0, 0.0], [0.0, 20.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [20.0, 20.0, 20.0],
        }
    }

    /// A headless window holding the panel plus a document with one selected cube.
    fn open_panel() -> (
        TestApp,
        gpui::TestAppWindow<TransformPanel>,
        Entity<Document>,
    ) {
        let mut app = TestApp::new();
        let document = app.new_entity(|_| Document::new());
        app.update_entity(&document, |document, _| {
            let id = document.add("cube.stl", cube_mesh());
            document.select(Some(id));
        });
        let for_window = document.clone();
        let mut window = app.open_window(move |_, cx| TransformPanel::new(cx, for_window));
        window.draw();
        (app, window, document)
    }

    fn placement(app: &mut TestApp, document: &Entity<Document>) -> Placement {
        let mut placement = Placement::IDENTITY;
        app.update(|cx| {
            placement = document
                .read(cx)
                .selected()
                .expect("something should be selected")
                .placement;
        });
        placement
    }

    fn undo_depth(app: &mut TestApp, document: &Entity<Document>) -> usize {
        let mut depth = 0;
        app.update(|cx| depth = document.read(cx).undo_depth());
        depth
    }

    /// Focuses a field, replaces its contents with `text` and presses Enter.
    fn type_number(window: &mut gpui::TestAppWindow<TransformPanel>, field: Field, text: &str) {
        window.update(|panel, window, cx| {
            panel.begin_edit(field, cx);
            if let Some(editing) = panel.editing.as_mut() {
                editing.buffer.set("");
            }
            window.focus(&panel.focus_handle, cx);
            cx.notify();
        });
        window.simulate_input(text);
        window.simulate_keystroke("enter");
    }

    #[test]
    fn typing_a_number_moves_the_object_by_exactly_that_much() {
        let (mut app, mut window, document) = open_panel();
        type_number(&mut window, Field::Position(Axis::X), "42.5");

        let placement = placement(&mut app, &document);
        assert!(
            (placement.translation_mm.x - 42.5).abs() < 1e-4,
            "x is {}",
            placement.translation_mm.x
        );
        assert_eq!(
            undo_depth(&mut app, &document),
            2,
            "the add plus exactly one move"
        );
    }

    #[test]
    fn escape_during_typing_leaves_the_object_alone() {
        let (mut app, mut window, document) = open_panel();
        let before = placement(&mut app, &document);

        window.update(|panel, window, cx| {
            panel.begin_edit(Field::Position(Axis::Y), cx);
            window.focus(&panel.focus_handle, cx);
        });
        window.simulate_input("99");
        window.simulate_keystroke("escape");

        assert_eq!(placement(&mut app, &document), before);
        assert_eq!(undo_depth(&mut app, &document), 1);
    }

    #[test]
    fn text_that_is_not_a_number_shows_an_error_and_changes_nothing() {
        let (mut app, mut window, document) = open_panel();
        let before = placement(&mut app, &document);

        window.update(|panel, window, cx| {
            panel.begin_edit(Field::Position(Axis::Z), cx);
            if let Some(editing) = panel.editing.as_mut() {
                editing.buffer.set("-");
            }
            window.focus(&panel.focus_handle, cx);
        });
        window.simulate_keystroke("enter");

        assert_eq!(placement(&mut app, &document), before);
        assert!(
            window.read(|panel, _| panel.error.clone()).is_some(),
            "no error was reported"
        );
    }

    #[test]
    fn a_stepper_changes_one_field_by_its_step() {
        let (mut app, mut window, document) = open_panel();

        window.update(|panel, _window, cx| {
            panel.step_field(Field::Rotation(Axis::Z), 1.0, cx);
            panel.step_field(Field::Rotation(Axis::Z), 1.0, cx);
            panel.step_field(Field::Scale(Axis::X), -1.0, cx);
        });

        let placement = placement(&mut app, &document);
        assert!((placement.rotation_deg.z - 30.0).abs() < 1e-4);
        assert!((placement.scale.x - 0.95).abs() < 1e-4);
        assert_eq!(undo_depth(&mut app, &document), 4, "add plus three steps");
    }

    #[test]
    fn a_zero_scale_typed_in_is_refused() {
        let (mut app, mut window, document) = open_panel();
        let before = placement(&mut app, &document);

        type_number(&mut window, Field::Scale(Axis::Z), "0");

        assert_eq!(placement(&mut app, &document), before);
        assert!(
            window.read(|panel, _| panel.error.clone()).is_some(),
            "a zero scale should be refused with a message"
        );
    }

    #[test]
    fn nothing_can_be_edited_without_a_selection() {
        let mut app = TestApp::new();
        let document = app.new_entity(|_| Document::new());
        let for_window = document.clone();
        let mut window = app.open_window(move |_, cx| TransformPanel::new(cx, for_window));
        window.draw();

        window.update(|panel, _window, cx| {
            panel.begin_edit(Field::Position(Axis::X), cx);
            panel.step_field(Field::Position(Axis::X), 1.0, cx);
        });
        assert!(window.read(|panel, _| panel.editing.is_none()));
        app.update(|cx| assert!(document.read(cx).objects().is_empty()));
    }

    #[test]
    fn the_edit_buffer_starts_from_the_current_value() {
        let (mut app, mut window, document) = open_panel();
        app.update_entity(&document, |document, _| {
            let id = document.selection().unwrap();
            document.set_placement(
                id,
                Placement {
                    rotation_deg: glam::Vec3::new(0.0, 0.0, 45.0),
                    ..Placement::IDENTITY
                },
            );
        });
        window.update(|panel, _window, cx| panel.begin_edit(Field::Rotation(Axis::Z), cx));

        assert_eq!(
            window.read(|panel, _| {
                panel
                    .editing
                    .as_ref()
                    .map(|editing| editing.buffer.text().to_owned())
            }),
            Some("45".to_string())
        );
    }

    #[test]
    fn a_typed_scale_is_drawn_by_the_same_matrix_the_document_holds() {
        // The point of one placement: the number in the panel, the matrix the
        // renderer multiplies by, and the matrix picking uses must agree.
        let (mut app, mut window, document) = open_panel();
        type_number(&mut window, Field::Scale(Axis::X), "2");

        let mut placement = Placement::IDENTITY;
        let mut matrix = glam::Mat4::IDENTITY;
        app.update(|cx| {
            let object = document.read(cx).selected().unwrap().clone();
            placement = object.placement;
            matrix = object.transform();
        });
        assert!((placement.scale.x - 2.0).abs() < 1e-4);
        assert!((matrix.transform_point3(glam::Vec3::X).x - 2.0).abs() < 1e-4);
    }
}
