// SPDX-License-Identifier: AGPL-3.0-or-later
//! The transform card: Qt's `TransformPanel`, one card that shows the armed tool's numbers.
//!
//! Qt has **one** panel for every numeric tool (`views/TransformPanel.qml`, 300 × 220,
//! floating over the viewport's top-left while Move/Rotate/Scale/Cut/Duplicate is armed):
//! `visible: root.hasFields`, a title that is the tool's name, and one `Field` block per
//! tool — `X / Y / Z degrees` for rotate, `Uniform factor` for scale, `Centre on X / Y` for
//! move — each committing as it is typed, because "the field you just edited is the thing you
//! meant". The values are the object's own, seeded from it when the tool is armed
//! (`main.qml:929-945`, whose comment is about the bug of opening on leftover defaults).
//!
//! Rotate and scale have **no handles**: Qt's gizmo node is drawn only while the move tool is
//! armed (`Viewport.qml:774-787`), and Qt's rail says why in one line — "Qt draws no axis
//! handles on a bare selection; handles belong to the Move tool" (`QT-PARITY-SPEC.md` §434).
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
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window,
    div, px, rgb,
};

use nextlayer_core::{Axis, Document, Placement};

use crate::text_field::{self, TextField};
use crate::theme::{FONT_FAMILY, LengthUnit, Metrics, Theme, TypeScale};

/// The tool whose numbers the card is showing.
///
/// Qt carries this as a string (`root.activeTool`) because its rail is a list of strings; here
/// it is an enum, because the card's fields, title and buttons are a function of it and a typo
/// in a string would be a card with no fields. `Cut`, `Measure`, `Text` and `Duplicate` are not
/// built (D100), so they are not here either. `Face` has no fields of its own — the facet is the
/// argument, and it comes from a click (D138) — so the card stays shut for it, as Qt's does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// No tool armed: the card is not drawn at all, as Qt's `visible: hasFields` decides.
    #[default]
    None,
    /// Drag the model or its axis handles; type its centre.
    Move,
    /// Turn the object about the three axes.
    Rotate,
    /// Scale it uniformly.
    Scale,
    /// Lay one of the object's own facets on the bed: armed, then clicked (D138).
    Face,
    /// Qt's ruler: two clicks, and the distance between them (D197).
    Measure,
    /// A Z plane through the selection, and both halves kept (D198).
    Cut,
    /// Support painting: brush facets as an enforcer or a blocker (D221).
    Support,
    /// Seam painting: brush where the seam should run (D221).
    Seam,
}

impl Tool {
    /// The name the channel and the rail use.
    pub fn id(self) -> &'static str {
        match self {
            Tool::None => "none",
            Tool::Move => "move",
            Tool::Rotate => "rotate",
            Tool::Scale => "scale",
            Tool::Face => "face",
            Tool::Measure => "measure",
            Tool::Cut => "cut",
            Tool::Support => "support",
            Tool::Seam => "seam",
        }
    }

    /// The card's title: Qt's `tool === "rotate" ? "Rotate" : …` chain, start to finish.
    pub fn title(self) -> &'static str {
        match self {
            Tool::None => "",
            Tool::Move => "Move",
            Tool::Rotate => "Rotate",
            Tool::Scale => "Scale",
            Tool::Face => "Lay on face",
            Tool::Measure => "Measure",
            Tool::Cut => "Cut",
            Tool::Support => "Support painting",
            Tool::Seam => "Seam painting",
        }
    }

    /// A tool by the name the channel uses.
    pub fn from_id(id: &str) -> Option<Tool> {
        match id.trim().to_ascii_lowercase().as_str() {
            "none" | "off" | "" => Some(Tool::None),
            "move" => Some(Tool::Move),
            "rotate" => Some(Tool::Rotate),
            "scale" => Some(Tool::Scale),
            "face" => Some(Tool::Face),
            "measure" | "ruler" => Some(Tool::Measure),
            "cut" => Some(Tool::Cut),
            "support" | "supports" => Some(Tool::Support),
            "seam" => Some(Tool::Seam),
            _ => None,
        }
    }

    /// The fields this tool shows, in Qt's order.
    pub fn fields(self) -> &'static [Field] {
        match self {
            Tool::None => &[],
            Tool::Move => &[Field::Position(Axis::X), Field::Position(Axis::Y)],
            Tool::Rotate => &[
                Field::Rotation(Axis::X),
                Field::Rotation(Axis::Y),
                Field::Rotation(Axis::Z),
            ],
            Tool::Scale => &[Field::Scale(Axis::X)],
            // The facet is the argument, and it arrives as a click: Qt shows no fields for it.
            Tool::Face => &[],
            // The measurement is its own readout, not a card of fields.
            Tool::Measure => &[],
            // Qt puts the cut height in the same card as the transforms (`main.qml:944`).
            Tool::Cut => &[Field::CutHeight],
            // The brush lives in its bar over the viewport, not in a transform card.
            Tool::Support | Tool::Seam => &[],
        }
    }

    /// Whether the card has anything to draw for this tool: Qt's `hasFields`.
    pub fn has_fields(self) -> bool {
        !self.fields().is_empty()
    }

    /// Qt's label above the fields.
    pub fn field_label(self) -> &'static str {
        match self {
            Tool::None => "",
            Tool::Move => "Centre on X / Y",
            Tool::Rotate => "X / Y / Z degrees",
            Tool::Scale => "Uniform factor",
            Tool::Face => "",
            Tool::Measure => "",
            Tool::Cut => "Cut height Z",
            Tool::Support | Tool::Seam => "",
        }
    }

    /// Whether the footer carries Qt's `centre` button (move only).
    pub fn has_centre(self) -> bool {
        self == Tool::Move
    }

    /// Whether the footer carries Qt's `drop` button (move and rotate).
    pub fn has_drop(self) -> bool {
        matches!(self, Tool::Move | Tool::Rotate)
    }
}

/// One editable number: a component of the position, the rotation or the scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Position(Axis),
    Rotation(Axis),
    Scale(Axis),
    /// The Z a cut runs at. Not part of a placement: it is a value the panel holds, seeded from
    /// the part's own height when the tool is armed, as Qt's `seedTransformPanel` does.
    CutHeight,
}

impl Field {
    /// Every field, in panel order.
    pub const ALL: [Field; 10] = [
        Field::Position(Axis::X),
        Field::Position(Axis::Y),
        Field::Position(Axis::Z),
        Field::Rotation(Axis::X),
        Field::Rotation(Axis::Y),
        Field::Rotation(Axis::Z),
        Field::Scale(Axis::X),
        Field::Scale(Axis::Y),
        Field::Scale(Axis::Z),
        Field::CutHeight,
    ];

    /// The axis this field edits.
    pub fn axis(self) -> Axis {
        match self {
            Field::Position(axis) | Field::Rotation(axis) | Field::Scale(axis) => axis,
            Field::CutHeight => Axis::Z,
        }
    }

    /// How much one stepper click changes, in the field's own unit.
    pub fn step(self) -> f32 {
        match self {
            Field::Position(_) => 1.0,
            Field::Rotation(_) => 15.0,
            Field::Scale(_) => 0.05,
            // A millimetre a click: the cut is placed by eye first and typed to finish.
            Field::CutHeight => 1.0,
        }
    }

    /// Current value, from a placement.
    pub fn value(self, placement: &Placement) -> f32 {
        match self {
            Field::Position(_) => self.axis().of(placement.translation_mm),
            Field::Rotation(_) => self.axis().of(placement.rotation_deg),
            Field::Scale(_) => self.axis().of(placement.scale),
            // Not in the placement: the panel holds it. See `TransformPanel::cut_height`.
            Field::CutHeight => 0.0,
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
            // A cut changes the mesh, not the placement: `apply` handles it before this is
            // reached, and a placement is returned untouched so a caller cannot make one up.
            Field::CutHeight => {}
        }
        placement
    }

    /// Whether the field is a length in millimetres (Qt's NumberField `isLength`).
    pub fn is_length(self) -> bool {
        matches!(self, Field::Position(_) | Field::CutHeight)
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
            Field::CutHeight => format!("{value:.1}"),
        }
    }

    /// The field's text in the chosen display unit: lengths convert to inches and show
    /// Qt's four places; angles and factors are unchanged.
    pub fn format_in(self, value: f32, unit: LengthUnit) -> String {
        if !self.is_length() || unit == LengthUnit::Millimetres {
            return self.format(value);
        }
        let shown = unit.to_display(value as f64);
        let shown = if shown == 0.0 { 0.0 } else { shown };
        format!("{shown:.4}")
    }

    /// The edit buffer's starting text in the chosen display unit.
    pub fn edit_in(self, value: f32, unit: LengthUnit) -> String {
        if !self.is_length() || unit == LengthUnit::Millimetres {
            return format_edit(value);
        }
        let shown = unit.to_display(value as f64);
        let rounded = (shown * 10_000.0).round() / 10_000.0;
        format!("{rounded}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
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
    /// The Z the cut runs at. Seeded to half the part's height when the tool is armed, which is
    /// where Qt starts it (`main.qml:944`).
    cut_height: f32,
    /// Which tool's card this is. `None` means the card is not drawn.
    tool: Tool,
    /// Last rejected input, so the user sees why nothing changed.
    error: Option<String>,
    /// What the last `centre` or `drop` did, said in the card rather than only in the toast:
    /// the card is where the person is looking.
    notice: Option<String>,
}

impl TransformPanel {
    pub fn new(cx: &mut Context<Self>, document: Entity<Document>) -> Self {
        let subscription = cx.observe(&document, |_, _, cx| cx.notify());
        Self {
            document,
            _document_subscription: subscription,
            focus_handle: cx.focus_handle(),
            editing: None,
            tool: Tool::None,
            cut_height: 1.0,
            error: None,
            notice: None,
        }
    }

    /// Arms a tool: the card draws that tool's fields, or nothing at all.
    ///
    /// An armed tool's edit buffer and message are dropped, so a half-typed number cannot be
    /// committed onto a card that is no longer showing it.
    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.tool == tool {
            return;
        }
        self.tool = tool;
        self.editing = None;
        self.error = None;
        self.notice = None;
        if tool == Tool::Cut {
            // Qt seeds the field to half the part's height when the tool is armed
            // (`main.qml:944`), so the first press has something sensible in it.
            if let Some(height) = self
                .document
                .read(cx)
                .selected()
                .map(|object| object.world_bounds())
                .map(|(min, max)| max.z - min.z)
            {
                self.cut_height = (height * 0.5).max(0.1);
            }
        }
        cx.notify();
    }

    /// The tool whose numbers are on the card, for the shell and the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Whether the card is drawn: Qt's `visible: root.hasFields`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn visible(&self) -> bool {
        self.tool.has_fields()
    }

    /// The fields on the card, for the shell and the tests.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn fields(&self) -> &'static [Field] {
        self.tool.fields()
    }

    /// Starts typing into a field.
    pub fn begin_edit(&mut self, field: Field, cx: &mut Context<Self>) {
        let Some(placement) = self.selected_placement(cx) else {
            return;
        };
        let value = field.value(&placement);
        let unit = crate::theme::units();
        self.editing = Some(Editing {
            field,
            // The raw number, not the rounded display: typing "12.5" after "12.4"
            // means 12.5, not 12.45.
            buffer: TextField::starting_from(field.edit_in(value, unit)),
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
                let unit = crate::theme::units();
                let value = if editing.field.is_length() && unit != LengthUnit::Millimetres {
                    unit.to_millimetres(value as f64) as f32
                } else {
                    value
                };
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
        let unit = crate::theme::units();
        let value = if field.is_length() && unit != LengthUnit::Millimetres {
            let shown = unit.to_display(field.value(&placement) as f64);
            let decimals = unit.decimals();
            let increment = 10f64.powi(-(decimals as i32));
            let next = shown + f64::from(steps) * increment;
            let scale = 10f64.powi(decimals as i32);
            let next = (next * scale).round() / scale;
            unit.to_millimetres(next) as f32
        } else {
            field.value(&placement) + field.step() * steps
        };
        if self.apply(field, value, cx) {
            self.error = None;
        }
    }

    /// Cuts the selection at `z` and replaces it with the pieces that come back.
    ///
    /// The cut itself is HFW's (`nextlayer_hfw::cut_at_z`): each triangle is clipped against the
    /// plane and both halves are capped, so a closed part comes back as two closed parts. A plane
    /// that leaves one piece says so instead of quietly deleting the part (D198).
    fn cut_selected(
        &mut self,
        id: nextlayer_core::ObjectId,
        z: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((name, mesh)) = self
            .document
            .read(cx)
            .object(id)
            .map(|object| (object.name.clone(), object.mesh.clone()))
        else {
            return false;
        };
        let (below, above) = match nextlayer_hfw::cut_at_z(&mesh, z) {
            Ok(pieces) => pieces,
            Err(error) => {
                self.error = Some(format!("{error}"));
                return false;
            }
        };
        let mut pieces = Vec::new();
        if let Some(below) = below {
            pieces.push((format!("{name} · lower"), below));
        }
        if let Some(above) = above {
            pieces.push((format!("{name} · upper"), above));
        }
        if pieces.len() < 2 {
            self.error = Some("nothing to cut there".to_string());
            return false;
        }
        let made = self.document.update(cx, |document, cx| {
            let made = document.replace_with_pieces(id, pieces);
            if made > 0 {
                cx.notify();
            }
            made
        });
        made > 1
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
        // The cut is not a placement: it changes the mesh, so it is handled before the rest.
        if field == Field::CutHeight {
            self.cut_height = value;
            let ok = self.cut_selected(id, value, cx);
            if !ok && self.error.is_none() {
                self.error = Some("nothing to cut there".to_string());
            }
            return ok;
        }

        // The scale card is one number for three axes: Qt's `scaleSelected` is
        // `setScale(vec3(f, f, f))`, so a uniform factor is uniform whatever the object's scale
        // was. Every other field writes its own axis.
        let next = match (self.tool, field) {
            (Tool::Scale, Field::Scale(_)) => {
                let mut placement = current;
                placement.scale = glam::Vec3::splat(value);
                placement
            }
            _ => field.set(current, value),
        };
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

    /// One field as Qt's `NumberField` draws it: `−` stepper, the value right-aligned, the unit
    /// beside it when there is room, `+` stepper. Three of these fit a rotate row, two a move row,
    /// one the whole scale row — Qt's `(parent.width − xs*2)/3` arithmetic, which is why the unit
    /// suffix disappears on the narrow ones (`visible: width >= 130 + units.width`).
    fn field_cell(&self, field: Field, unit: &'static str, cx: &Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let palette = theme.palette;
        let index = Field::ALL.iter().position(|f| *f == field).unwrap_or(0);
        let editing = self
            .editing
            .as_ref()
            .filter(|editing| editing.field == field);
        let length_unit = crate::theme::units();
        let display = match editing {
            Some(editing) => format!("{}▏", editing.buffer.text()),
            // The cut height lives in the card, not in the placement.
            None if field == Field::CutHeight => field.format_in(self.cut_height, length_unit),
            None => self
                .selected_placement(cx)
                .map(|placement| field.format_in(field.value(&placement), length_unit))
                .unwrap_or_else(|| "—".to_string()),
        };
        let is_editing = editing.is_some();
        let stepper = |id: (&'static str, usize), label: &'static str, steps: f32| {
            div()
                .id(id)
                .w(px(22.0))
                .h(px(Metrics::CONTROL_HEIGHT))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_dim))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.step_field(field, steps, cx);
                    cx.notify();
                }))
                .child(label)
        };

        let mut cell = div()
            .flex_1()
            .min_w(px(60.0))
            .flex()
            .flex_row()
            .items_center()
            .h(px(Metrics::CONTROL_HEIGHT))
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(if is_editing {
                palette.surface_high
            } else {
                palette.surface_low
            }))
            .border_1()
            .border_color(rgb(if is_editing {
                palette.primary
            } else {
                palette.edge
            }))
            .child(stepper(("step-down", index), "−", -1.0))
            .child(
                div()
                    .id(("field", index))
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(px(2.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text))
                    .cursor_pointer()
                    .child(display)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.begin_edit(field, cx);
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    })),
            )
            .child(stepper(("step-up", index), "+", 1.0));
        if !unit.is_empty() {
            // The unit sits between the value and the `+`, as Qt's `unitsText` does.
            cell = cell.child(
                div()
                    .flex_none()
                    .pr(px(2.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_dim))
                    .child(unit),
            );
        }
        cell.into_any_element()
    }

    /// The tool's row of fields: Qt's `Row` of `widow/3` fields for rotate, two for move, one
    /// full-width for scale.
    fn field_row(&self, cx: &Context<Self>) -> AnyElement {
        let units: &[&'static str] = match self.tool {
            // Qt hides a unit suffix at this width, and its caption names the order instead.
            Tool::Rotate => &["", "", ""],
            Tool::Move => &["x", "y"],
            Tool::Scale => &[""],
            Tool::Face | Tool::Measure | Tool::Cut | Tool::Support | Tool::Seam | Tool::None => &[],
        };
        let mut row = div().flex().flex_row().items_center().gap(px(4.0));
        for (field, unit) in self.tool.fields().iter().zip(units.iter()) {
            row = row.child(self.field_cell(*field, unit, cx));
        }
        row.into_any_element()
    }
}

impl Render for TransformPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selection = self.document.read(cx).selected().cloned();
        let theme = Theme::current(cx);
        let palette = theme.palette;

        // Qt's card: 300 px, floating, only for a tool that takes numbers (`visible:
        // root.hasFields`). No tool armed means no card — an empty panel with a dead Apply
        // button for a tool that takes no numbers is worse than showing nothing.
        let mut column = div()
            .flex()
            .flex_col()
            .font_family(FONT_FAMILY)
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
            }));

        // The title row: the tool's name and Qt's close button, which disarms the tool
        // (`onDismissed: root.activeTool = ""`).
        column = column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(Metrics::PANEL_PADDING))
                .pt(px(Metrics::PANEL_PADDING))
                .pb(px(Metrics::SPACING))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(TypeScale::SMALL))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(palette.text))
                        .child(self.tool.title()),
                )
                .child(
                    div()
                        .id("transform-close")
                        .w(px(Metrics::CONTROL_HEIGHT))
                        .h(px(Metrics::CONTROL_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(Metrics::RADIUS_SMALL))
                        .cursor_pointer()
                        .hover(move |style| style.bg(crate::controls::hover_fill(palette)))
                        .child(crate::icons::icon("close", 18.0, palette.text_dim))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.set_tool(Tool::None, cx);
                        })),
                ),
        );

        let Some(selected) = selection else {
            return column.child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pb(px(Metrics::PANEL_PADDING))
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
                .child(selected.name.clone()),
        );

        // Qt's `Field` block: one caption above the row of numbers.
        column = column
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::SPACING))
                    .pb(px(2.0))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(self.tool.field_label()),
            )
            .child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .child(self.field_row(cx)),
            );

        // Qt's footer row: `centre` for move, `drop` for move and rotate, one undo step each.
        if self.tool.has_centre() || self.tool.has_drop() {
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(Metrics::SPACING))
                .px(px(Metrics::PANEL_PADDING))
                .pt(px(Metrics::SPACING));
            if self.tool.has_centre() {
                row = row.child(
                    crate::controls::action_button(
                        "transform-centre",
                        "centre",
                        false,
                        true,
                        palette,
                    )
                    .cursor_pointer()
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, _window, cx| {
                            let moved = this.document.update(cx, |document, cx| {
                                let moved = document.centre_selection();
                                if moved {
                                    cx.notify();
                                }
                                moved
                            });
                            this.notice = Some(if moved {
                                "centred on the bed".to_string()
                            } else {
                                "nothing to centre".to_string()
                            });
                            cx.notify();
                        },
                    )),
                );
            }
            if self.tool.has_drop() {
                row = row.child(
                    crate::controls::action_button("transform-drop", "drop", false, true, palette)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let dropped = this.document.update(cx, |document, cx| {
                                // Qt's `dropToBed`: the selection's lowest point onto z = 0,
                                // which is the one Z control the reference has.
                                let changed = document
                                    .selection()
                                    .map(|id| document.place_on_bed(id))
                                    .unwrap_or(false);
                                if changed {
                                    cx.notify();
                                }
                                changed
                            });
                            this.notice = Some(if dropped {
                                "dropped onto the bed".to_string()
                            } else {
                                "nothing to drop".to_string()
                            });
                            cx.notify();
                        })),
                );
            }
            column = column.child(row);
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
        if let Some(notice) = self.notice.clone() {
            column = column.child(
                div()
                    .px(px(Metrics::PANEL_PADDING))
                    .pt(px(Metrics::SPACING))
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(notice),
            );
        }

        column.child(
            div()
                .px(px(Metrics::PANEL_PADDING))
                .pt(px(Metrics::SPACING))
                .pb(px(Metrics::SPACING))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(match self.tool {
                    Tool::Move => "Click a value to type. Drag the gizmo to move.",
                    Tool::Rotate => "Click a value to type its angle in degrees.",
                    Tool::Scale => "Click the factor to type. 1 is unchanged.",
                    Tool::Face
                    | Tool::Measure
                    | Tool::Cut
                    | Tool::Support
                    | Tool::Seam
                    | Tool::None => "",
                }),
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

    #[test]
    fn transform_lengths_show_and_accept_inches_in_the_chosen_unit() {
        assert_eq!(
            Field::Position(Axis::X).format_in(25.4, LengthUnit::Inches),
            "1.0000"
        );
        assert_eq!(
            Field::Position(Axis::X).edit_in(25.4, LengthUnit::Inches),
            "1"
        );
        assert_eq!(
            Field::Rotation(Axis::X).format_in(90.0, LengthUnit::Inches),
            "90.0",
            "angles do not convert"
        );
        assert_eq!(
            Field::CutHeight.format_in(12.7, LengthUnit::Inches),
            "0.5000"
        );
        assert_eq!(
            Field::Position(Axis::X).format_in(25.4, LengthUnit::Millimetres),
            "25.4"
        );
    }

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

    #[test]
    fn the_card_draws_the_armed_tools_fields_and_nothing_for_no_tool() {
        // Qt's `visible: root.hasFields`, and its `Field` blocks: rotate is the three angles,
        // scale is one uniform factor, move is the centre in X and Y (D100).
        let (_app, mut window, _document) = open_panel();
        window.update(|panel, _window, cx| {
            assert!(!panel.visible(), "no tool, no card");
            panel.set_tool(Tool::Rotate, cx);
            assert!(panel.visible());
            assert_eq!(panel.tool(), Tool::Rotate);
        });
        assert_eq!(
            Tool::Rotate.fields(),
            &[
                Field::Rotation(Axis::X),
                Field::Rotation(Axis::Y),
                Field::Rotation(Axis::Z),
            ]
        );
        assert_eq!(Tool::Scale.fields(), &[Field::Scale(Axis::X)]);
        assert_eq!(
            Tool::Move.fields(),
            &[Field::Position(Axis::X), Field::Position(Axis::Y)],
            "Qt's move card is the centre in X and Y; Z is `drop`'s business"
        );
        assert!(Tool::Rotate.has_drop() && Tool::Move.has_drop());
        assert!(!Tool::Scale.has_drop(), "scale has no drop in Qt's footer");
        assert!(Tool::Move.has_centre() && !Tool::Rotate.has_centre());
        assert_eq!(Tool::from_id("rotate"), Some(Tool::Rotate));
        assert_eq!(Tool::from_id("none"), Some(Tool::None));
        // Lay on face is built (D138) and takes its argument from a click, so it has no fields
        // and therefore no card: Qt's `visible: root.hasFields` shuts the same way.
        assert_eq!(Tool::from_id("face"), Some(Tool::Face));
        assert!(Tool::Face.fields().is_empty());
        assert!(!Tool::Face.has_fields());
        // Cut is built (D198): one field, the Z the plane sits at.
        assert_eq!(Tool::from_id("cut"), Some(Tool::Cut));
        assert_eq!(Tool::Cut.fields(), &[Field::CutHeight]);
        assert_eq!(
            Tool::from_id("nonsense"),
            None,
            "an unknown tool is still refused"
        );
    }

    #[test]
    fn a_typed_angle_turns_the_object_about_that_axis_and_is_one_undo_step() {
        // The rotate card's three fields are the object's own angles, as Qt seeds them from
        // `objectInfo` — not a rotation delta from wherever the part happens to be.
        let (mut app, mut window, document) = open_panel();
        window.update(|panel, _window, cx| panel.set_tool(Tool::Rotate, cx));
        let depth = undo_depth(&mut app, &document);
        type_number(&mut window, Field::Rotation(Axis::Z), "45");
        let turned = placement(&mut app, &document);
        assert!(
            (turned.rotation_deg.z - 45.0).abs() < 1e-4,
            "the angle did not land: {turned:?}"
        );
        assert_eq!(
            undo_depth(&mut app, &document),
            depth + 1,
            "one edit is one press to take back"
        );

        type_number(&mut window, Field::Rotation(Axis::X), "90");
        let turned = placement(&mut app, &document);
        assert!((turned.rotation_deg.x - 90.0).abs() < 1e-4);
        assert!(
            (turned.rotation_deg.z - 45.0).abs() < 1e-4,
            "one axis at a time leaves the others alone"
        );
    }

    #[test]
    fn a_typed_factor_scales_every_axis_uniformly() {
        // Qt's `scaleSelected(factor)` is `setScale(vec3(factor, factor, factor))`: a uniform
        // factor, whatever the object's scale was.
        let (mut app, mut window, document) = open_panel();
        window.update(|panel, _window, cx| panel.set_tool(Tool::Scale, cx));
        type_number(&mut window, Field::Scale(Axis::X), "1.5");
        let scaled = placement(&mut app, &document);
        assert!((scaled.scale.x - 1.5).abs() < 1e-4);
        assert!(
            (scaled.scale.y - 1.5).abs() < 1e-4 && (scaled.scale.z - 1.5).abs() < 1e-4,
            "a uniform factor is uniform: {scaled:?}"
        );
    }

    #[test]
    fn arming_another_tool_drops_a_half_typed_number() {
        // A number typed into the rotate card must not commit onto the scale card it is no
        // longer showing (D100).
        let (mut app, mut window, document) = open_panel();
        window.update(|panel, _window, cx| {
            panel.set_tool(Tool::Rotate, cx);
            panel.begin_edit(Field::Rotation(Axis::Y), cx);
            if let Some(editing) = panel.editing.as_mut() {
                editing.buffer.set("12");
            }
            panel.set_tool(Tool::Scale, cx);
            panel.commit_edit(cx);
        });
        let unchanged = placement(&mut app, &document);
        assert!(
            (unchanged.rotation_deg.y).abs() < 1e-4,
            "the abandoned edit was committed: {unchanged:?}"
        );
    }
}
