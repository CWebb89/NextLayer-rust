// SPDX-License-Identifier: AGPL-3.0-or-later
//! The printer editor's inline New machine row. A draft is not a plate edit.

use super::*;
use crate::text_field::{self, TextField, Typed};

pub(super) struct Form {
    pub(super) focus: gpui::FocusHandle,
    // In tab order: name, bed width, bed depth, build height.
    fields: [TextField; 4],
    active: usize,
    replace: bool,
    error: Option<String>,
}

impl Form {
    fn new(slice: &SlicePanel, cx: &Context<Shell>) -> Self {
        let [x, y, z] = slice
            .machine_dimensions()
            .map(|value| TextField::starting_from(format!("{value:.2}")));
        Self {
            focus: cx.focus_handle(),
            fields: [TextField::default(), x, y, z],
            active: 0,
            replace: false,
            error: None,
        }
    }

    fn select(&mut self, index: usize) {
        self.active = index;
        self.replace = index != 0;
    }

    fn step(&mut self, index: usize, direction: f64) {
        if let Ok(value) = self.fields[index].text().parse::<f64>() {
            let min = if index == 3 { 20. } else { 50. };
            let value = (value + direction * 0.01).clamp(min, 2000.);
            self.fields[index].set(format!("{value:.2}"));
            self.error = None;
        }
    }

    fn key(&mut self, event: &KeyDownEvent) {
        let i = self.active;
        self.error = None;
        match event.keystroke.key.as_str() {
            "tab" => {
                let step = if event.keystroke.modifiers.shift {
                    3
                } else {
                    1
                };
                self.select((i + step) % self.fields.len());
            }
            "up" if i != 0 => self.step(i, 1.),
            "down" if i != 0 => self.step(i, -1.),
            _ => match text_field::typed(event) {
                Typed::Character(ch) if i == 0 || text_field::numeric(ch) => {
                    if self.replace {
                        self.fields[i].set("");
                        self.replace = false;
                    }
                    self.fields[i].push(ch, |_| true);
                }
                Typed::Backspace => {
                    self.replace = false;
                    self.fields[i].backspace();
                }
                Typed::Accept => self.select((i + 1) % 4),
                _ => {}
            },
        }
    }

    fn dimensions(&self) -> Result<[f64; 3], String> {
        let read = |i: usize| {
            self.fields[i]
                .text()
                .parse::<f64>()
                .map(|v| (v * 100.).round() / 100.)
                .map_err(|_| "Enter a number for each dimension".to_owned())
        };
        Ok([read(1)?, read(2)?, read(3)?])
    }
}

impl Shell {
    pub(super) fn toggle_add_printer(&mut self, cx: &mut Context<Self>) -> String {
        if self.editor_kind(cx) != Some(PresetKind::Machine)
            || matches!(self.preset_file, Some(preset_files::FileState::Review(_)))
        {
            return "error open the printer editor first".into();
        }
        self.preset_delete_confirm = false;
        self.preset_file = None;
        cx.notify();
        if self.add_printer.take().is_some() {
            return "ok closed add printer".into();
        }
        self.add_printer = Some(Form::new(self.slice.read(cx), cx));
        "ok add printer".into()
    }

    fn submit_machine(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.add_printer else {
            return;
        };
        let result = form.dimensions().and_then(|dimensions| {
            self.slice.update(cx, |slice, cx| {
                slice.create_machine(form.fields[0].text(), dimensions, cx)
            })
        });
        match result {
            Ok(_) => {
                self.preset_delete_confirm = false;
                self.add_printer = None;
            }
            Err(message) => form.error = Some(message),
        }
        cx.notify();
    }

    pub(super) fn add_printer_row(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let Some(form) = &self.add_printer else {
            return div().into_any_element();
        };
        let p = Theme::current(cx).palette;
        let focused = form.focus.is_focused(window);
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .track_focus(&form.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                if event.keystroke.key == "escape" {
                    this.add_printer = None;
                } else if let Some(form) = &mut this.add_printer {
                    form.key(event);
                }
                cx.notify();
            }));
        for (i, field) in form.fields.iter().enumerate() {
            let active = focused && form.active == i;
            let placeholder = i == 0 && field.is_empty();
            let mut cell = div()
                .id(("machine-input", i))
                .w(px(if i == 0 { 220. } else { 130. }))
                .h(px(Metrics::CONTROL_HEIGHT))
                .flex()
                .items_center()
                .bg(rgb(if i == 0 {
                    p.surface_container
                } else {
                    p.surface_high
                }))
                .rounded(px(Metrics::RADIUS_SMALL))
                .border_1()
                .border_color(rgb(if active { p.primary } else { p.edge }))
                .text_size(px(TypeScale::SMALL))
                .text_color(rgb(if placeholder { p.text_muted } else { p.text }))
                .cursor_text()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(form) = &mut this.add_printer {
                        form.select(i);
                        window.focus(&form.focus, cx);
                        cx.notify();
                    }
                }));
            let value = div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .when(i != 0, |v| v.text_right())
                .child(if placeholder {
                    "printer name".to_owned()
                } else {
                    field.text().to_owned()
                });
            if i == 0 {
                cell = cell.px(px(8.)).child(value);
            } else {
                let step = |glyph: &'static str, direction| {
                    div()
                        .id((glyph, i))
                        .w(px(20.))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(rgb(p.text_muted))
                        .hover(move |style| style.text_color(rgb(p.primary)))
                        .child(glyph)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(form) = &mut this.add_printer {
                                form.step(i, direction);
                                cx.notify();
                            }
                        }))
                };
                cell = cell
                    .child(step("−", -1.))
                    .child(value)
                    .child(
                        div()
                            .ml(px(3.))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(p.text_muted))
                            .child(["", "x", "y", "z"][i]),
                    )
                    .child(step("+", 1.))
                    .on_scroll_wheel(cx.listener(
                        move |this, event: &gpui::ScrollWheelEvent, _, cx| {
                            cx.stop_propagation();
                            let y = match event.delta {
                                gpui::ScrollDelta::Lines(d) => d.y,
                                gpui::ScrollDelta::Pixels(d) => f32::from(d.y),
                            };
                            if y != 0.
                                && let Some(form) = &mut this.add_printer
                            {
                                form.step(i, y.signum().into());
                                cx.notify();
                            }
                        },
                    ));
            }
            row = row.child(cell);
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(12.))
            .pb(px(6.))
            .child(
                row.child(
                    crate::controls::action_button(
                        "create-machine",
                        "Create machine",
                        true,
                        true,
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.submit_machine(cx))),
                ),
            )
            .when_some(form.error.clone(), |panel, error| {
                panel.child(
                    div()
                        .text_color(rgb(p.error))
                        .text_size(px(TypeScale::CAPTION))
                        .child(error),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestApp;

    #[test]
    fn create_from_edits_selects_the_new_bed_and_preserves_other_scopes() {
        let dir = crate::slice_panel::scratch_store("create-machine");
        let root = dir.clone();
        let mut app = TestApp::new();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(root), cx, None, false));
        window.draw();
        let top_left = window.update(|shell, window, cx| {
            shell.settings_open = false;
            shell.open_preset_editor(PresetKind::Machine, cx);
            shell.slice.update(cx, |slice, cx| {
                slice
                    .set_override("bed_shape", "0x0,180x0,180x170,0x170", cx)
                    .unwrap();
                slice.set_override("max_print_height", "260", cx).unwrap();
                slice.set_override("nozzle_diameter", "0.6", cx).unwrap();
                slice.set_override("layer_height", "0.28", cx).unwrap();
            });
            assert!(
                shell
                    .execute(Command::parse("preset-add-printer").unwrap(), cx)
                    .starts_with("ok")
            );
            assert_eq!(
                shell.add_printer.as_ref().unwrap().dimensions().unwrap(),
                [180., 170., 260.]
            );
            // The editor is centred on the window at Qt's `min(1180, w-96)` by
            // `min(880, h-96)` (D211).
            let size = window.viewport_size();
            let width = (f32::from(size.width) - 96.0).clamp(400.0, 1180.0);
            let height = (f32::from(size.height) - 96.0).clamp(320.0, 880.0);
            gpui::point(
                (size.width - px(width)) / 2.0,
                (size.height - px(height)) / 2.0,
            )
        });
        window.draw();
        // Toggle the draft off and on with the real button. Opening focuses the name.
        // Header 56 + Name row 50 puts the preset-action row's 38 px button at 112..150, and
        // the dialog's Preset label (56) + combo (300) + two gaps (12) push the buttons 368
        // px to the right (D212).
        let add = top_left + gpui::point(px(535. + 368.), px(131.));
        window.simulate_click(add, MouseButton::Left);
        window.draw();
        window.update(|shell, _, _| assert!(shell.add_printer.is_none()));
        window.simulate_click(add, MouseButton::Left);
        window.draw();
        // The draft form hangs under the preset row: 56 + 50 + 50 puts the 38 px row at
        // 156..194.
        let row = top_left + gpui::point(px(13.), px(175.));
        window.simulate_input("workshop");
        window.simulate_keystroke("tab");
        window.simulate_input("220");
        window.simulate_keystroke("up");
        window.simulate_keystroke("tab");
        window.simulate_input("195");
        window.simulate_keystroke("tab");
        window.simulate_input("310");
        window.draw();
        window.update(|shell, _, cx| {
            let draft = shell.add_printer.as_ref().unwrap();
            assert_eq!(draft.fields[0].text(), "workshop");
            assert_eq!(draft.dimensions().unwrap(), [220.01, 195., 310.]);
            assert_eq!(shell.document.read(cx).bed().width_mm, 180.);
        });
        window.simulate_click(row + gpui::point(px(690.), px(0.)), MouseButton::Left);
        window.draw();
        window.update(|shell, _, cx| {
            assert!(shell.add_printer.is_none());
            shell.slice.update(cx, |slice, cx| {
                assert_eq!(slice.preset_value("nozzle_diameter"), Some("0.6"));
                assert!(!slice.overrides().is_set("nozzle_diameter"));
                slice.save_preset(PresetKind::Machine, cx).unwrap();
            });
            let slice = shell.slice.read(cx);
            assert_eq!(
                slice.preset_names(),
                ("workshop".into(), "Test 0.2".into(), "Test PLA".into())
            );
            assert!(slice.preset_is_own(PresetKind::Machine));
            assert_eq!(slice.preset_value("max_print_height"), Some("310"));
            assert_eq!(slice.preset_value("nozzle_diameter"), Some("0.6"));
            assert_eq!(slice.overrides().count_in("Printer"), 0);
            assert_eq!(slice.overrides().get("layer_height"), Some("0.28"));
            let bed = shell.document.read(cx).bed();
            assert_eq!((bed.width_mm, bed.depth_mm), (220.01, 195.));
        });
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_or_duplicate_drafts_leave_the_original_and_its_edits_alone() {
        let dir = crate::slice_panel::scratch_store("refuse-machine");
        let root = dir.clone();
        let mut app = TestApp::new();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(root), cx, None, false));
        window.update(|shell, _, cx| {
            for kind in [PresetKind::Process, PresetKind::Filament] {
                shell.open_preset_editor(kind, cx);
                assert!(shell.toggle_add_printer(cx).starts_with("error"));
            }
            shell.open_preset_editor(PresetKind::Machine, cx);
            shell.slice.update(cx, |slice, cx| {
                slice.set_override("max_print_height", "320", cx).unwrap()
            });
            shell.toggle_add_printer(cx);
            for (name, x, y, z) in [
                ("", "150", "150", "250"),
                ("bad/name", "150", "150", "250"),
                ("copy", "49", "150", "250"),
                ("copy", "150", "2001", "250"),
                ("copy", "150", "150", "19"),
                ("copy", "150", "150", "NaN"),
                ("copy", "150", "150", "1..2"),
                (" Test 150 ", "220", "210", "280"),
            ] {
                let draft = shell.add_printer.as_mut().unwrap();
                draft.fields = [name, x, y, z].map(TextField::starting_from);
                shell.submit_machine(cx);
                let draft = shell.add_printer.as_ref().unwrap();
                assert!(draft.error.is_some());
                assert_eq!(draft.fields[0].text(), name);
            }
            let slice = shell.slice.read(cx);
            assert_eq!(slice.machine_name(), "Test 150");
            assert_eq!(slice.preset_names_for(PresetKind::Machine), ["Test 150"]);
            assert_eq!(slice.overrides().get("max_print_height"), Some("320"));
            assert_eq!(shell.document.read(cx).bed().width_mm, 150.);
            shell.close_preset_editor(cx);
            assert!(shell.add_printer.is_none());
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
