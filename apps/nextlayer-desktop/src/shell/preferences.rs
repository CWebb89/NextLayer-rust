// SPDX-License-Identifier: AGPL-3.0-or-later
//! The Preferences and About cards, both opened from the File menu.
//!
//! Preferences follows the Qt application's `PreferencesDialog.qml`: Viewport (the build
//! plate, the grid, the panel side, the field of view), Behaviour (slice again on edit, the
//! status message, units) and Presets from another slicer. The updater is not drawn: this
//! build has no update channel and the machine is offline. About prints facts the window
//! already knows.

use super::*;
use crate::theme::LengthUnit;
use gpui::ScrollWheelEvent;

/// Which Preferences slider a drag or wheel event belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SliderId {
    FieldOfView,
    StatusMessage,
}

impl SliderId {
    /// The Qt slider's own bounds and step.
    fn range(self) -> (f64, f64) {
        match self {
            SliderId::FieldOfView => (20.0, 80.0),
            SliderId::StatusMessage => (2.0, 20.0),
        }
    }
}

/// The track and knob from Qt's `Metrics.qml` (`gaugeTrack` 5, `gaugeKnob` 19).
const GAUGE_TRACK: f32 = 5.0;
const GAUGE_KNOB: f32 = 19.0;

impl Shell {
    /// Qt's `PreferencesDialog`, centred on the window with a dim scrim, a scrollable body,
    /// a Done button and a resize grip. Every control changes a real setting the moment it is
    /// written to `ui.conf`; the updater section is omitted because this build has no update
    /// channel (see D232).
    pub(super) fn preferences_card(&self, window: &Window, cx: &Context<Self>) -> gpui::AnyElement {
        let palette = Theme::current(cx).palette;
        if !self.preferences_open {
            return div().into_any_element();
        }
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let default_width = (vw - 32.0).clamp(320.0, 620.0);
        let max_height = (vh - 32.0).max(260.0);
        let resized = self.floating.size(crate::floating::PopupId::Preferences);
        // Qt's dialog is as tall as its content, capped by the window. The rows below are
        // built at a fixed pitch, so the natural height is this; a resize replaces it.
        let natural_height = 630.0_f32.min(max_height);
        let (width, height) = match resized {
            Some((w, h)) => (
                w.clamp(420.0, (vw - 8.0).max(420.0)),
                h.clamp(260.0, (vh - 8.0).max(260.0)),
            ),
            None => (default_width, natural_height),
        };

        let unit = crate::theme::units();
        let show_bed = crate::theme::show_bed_plate();
        let show_grid = crate::theme::show_grid();
        let on_left = self.panel_on_left;
        let autoslice = crate::theme::autoslice();
        let seconds = crate::theme::status_seconds();
        let fov = crate::theme::field_of_view_deg() as f64;

        let separator = || {
            div()
                .flex_none()
                .w_full()
                .h(px(1.0))
                .bg(crate::controls::separator(palette))
        };
        let group = |text: &'static str| {
            div()
                .flex_none()
                .text_size(px(TypeScale::CAPTION))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(palette.text_muted))
                .child(text)
        };
        let section = |text: &'static str| {
            div()
                .flex_1()
                .text_size(px(TypeScale::SMALL))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(palette.text_dim))
                .child(text)
        };
        // ---- Viewport ----
        let body = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(Metrics::SPACING))
            .p(px(Metrics::SPACING))
            .child(group("Viewport"))
            .child(preference_toggle(
                cx,
                palette,
                "preferences-show-bed",
                "Show the build plate",
                None,
                show_bed,
                move |this, cx| {
                    let next = !show_bed;
                    crate::theme::set_show_bed_plate(next);
                    this.viewport.update(cx, |viewport, cx| {
                        viewport.set_show_bed(next, cx);
                    });
                    cx.notify();
                },
            ))
            .child(preference_toggle(
                cx,
                palette,
                "preferences-show-grid",
                "Show the grid",
                None,
                show_grid,
                move |this, cx| {
                    let next = !show_grid;
                    crate::theme::set_show_grid(next);
                    this.viewport.update(cx, |viewport, cx| {
                        viewport.set_show_grid(next, cx);
                    });
                    cx.notify();
                },
            ))
            .child(preference_toggle(
                cx,
                palette,
                "preferences-panel-side",
                "Settings panel on the left",
                Some(if on_left {
                    "Off docks it on the right"
                } else {
                    "On docks it on the left"
                }),
                on_left,
                move |this, cx| {
                    this.set_panel_on_left(!on_left, cx);
                },
            ))
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::BODY))
                            .text_color(rgb(palette.text))
                            .child("Field of view"),
                    )
                    .child(self.preferences_slider(
                        "preferences-fov-slider",
                        SliderId::FieldOfView,
                        220.0,
                        fov,
                        palette,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_none()
                            .w(px(44.0))
                            .text_align(gpui::TextAlign::Right)
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(format!("{fov:.0}°")),
                    ),
            )
            .child(separator())
            // ---- Behaviour ----
            .child(group("Behaviour"))
            .child(preference_toggle(
                cx,
                palette,
                "preferences-autoslice",
                "Slice again when a setting changes",
                Some("Runs the slicer after every edit once a plate has been sliced once."),
                autoslice,
                move |_this, cx| {
                    crate::theme::set_autoslice(!autoslice);
                    cx.notify();
                },
            ))
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::BODY))
                            .text_color(rgb(palette.text))
                            .child("Status message"),
                    )
                    .child(self.preferences_slider(
                        "preferences-status-slider",
                        SliderId::StatusMessage,
                        200.0,
                        seconds,
                        palette,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_none()
                            .w(px(44.0))
                            .text_align(gpui::TextAlign::Right)
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(format!("{seconds:.0} s")),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::BODY))
                            .text_color(rgb(palette.text))
                            .child("Units"),
                    )
                    .child(
                        div().flex_none().w(px(160.0)).child(
                            self.preference_units_combo
                                .trigger(
                                    "preferences-units",
                                    unit.label(),
                                    palette,
                                    self.preference_units_focus.is_focused(window),
                                )
                                .track_focus(&self.preference_units_focus)
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.toggle_units_combo(cx);
                                }))
                                .on_key_down(cx.listener(
                                    |this, event: &KeyDownEvent, _window, cx| {
                                        this.preference_units_key(event, cx);
                                    },
                                )),
                        ),
                    ),
            )
            .child(separator())
            // ---- Presets from another slicer ----
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(section("Presets from another slicer"))
                    .child(
                        crate::controls::action_button(
                            "preferences-import-install",
                            "From an install…",
                            false,
                            true,
                            palette,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.pick_import_install(window, cx);
                        })),
                    )
                    .child(
                        crate::controls::action_button(
                            "preferences-import-file",
                            "From a file…",
                            false,
                            true,
                            palette,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.pick_import_file(window, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .text_size(px(TypeScale::CAPTION))
                    .text_color(rgb(palette.text_muted))
                    .child(
                        "Reads Orca, Bambu, Prusa or SuperSlicer presets -- a whole configuration directory, or one .json/.ini file -- and writes what this engine can express into your own bundle under their names.",
                    ),
            )
            .when_some(self.preferences_import.clone(), |body, status| {
                body.child(
                    div()
                        .flex_none()
                        .w_full()
                        .text_size(px(TypeScale::SMALL))
                        .text_color(rgb(palette.text_dim))
                        .child(status),
                )
            });

        let card = div()
            .id("preferences-card")
            .relative()
            .w(px(width))
            .h(px(height))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .bg(rgb(palette.surface_low))
            .border_1()
            .border_color(rgb(palette.edge))
            .track_focus(&self.preferences_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key.as_str() == "escape" {
                    cx.stop_propagation();
                    this.close_preferences(cx);
                }
            }))
            // Header: Qt's RowLayout margins md (8), a title at sizeTitle (19) and close.
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .p(px(Metrics::SPACING))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::TITLE))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(palette.text))
                            .child("Preferences"),
                    )
                    .child(
                        crate::controls::tool_button(
                            "preferences-close",
                            "close",
                            Metrics::CONTROL_HEIGHT,
                            18.0,
                            false,
                            false,
                            true,
                            palette,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.close_preferences(cx);
                            },
                        )),
                    ),
            )
            .child(separator())
            // Scrolling body; the scrollbar is the themed one.
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .child(
                        div()
                            .id("preferences-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.preferences_scroll)
                            .child(body),
                    )
                    .child(crate::controls::scrollbar(
                        "preferences-scrollbar",
                        &self.preferences_scroll,
                        palette,
                    )),
            )
            .child(separator())
            // Footer: Done on the right, Qt's primary Button.
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .p(px(Metrics::SPACING))
                    .child(
                        crate::controls::action_button(
                            "preferences-done",
                            "Done",
                            true,
                            true,
                            palette,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.close_preferences(cx);
                            },
                        )),
                    ),
            )
            // Keep the measured card bounds for the first resize drag, and draw the grip.
            .child(
                gpui::canvas(
                    {
                        let bounds = self.preferences_bounds.clone();
                        move |b, _window, _cx| bounds.set(Some(b))
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );

        // The units combo popup, drawn above the dialog (Qt's ComboBox popup).
        let choices: Vec<crate::controls::ComboChoice> = LengthUnit::ALL
            .iter()
            .map(|unit| crate::controls::ComboChoice::named(unit.label()))
            .collect();
        let mut layer = div()
            .id("preferences-layer")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
            .occlude()
            .child(card.child(self.preferences_grip(width, height, (vw, vh), palette, cx)));
        if self.preference_units_combo.open
            && let Some(anchor) = self.preference_units_combo.anchor.get()
        {
            let shell = cx.weak_entity();
            let panel = self.preference_units_combo.popup(
                "preferences-units-popup",
                &choices,
                unit.label(),
                160.0,
                palette,
                move |value, _event, _window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        let next = LengthUnit::from_slug(&value).unwrap_or(LengthUnit::Millimetres);
                        shell.set_preferences_units(next, cx);
                    });
                },
            );
            layer = layer
                .child(
                    div()
                        .id("preferences-units-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                                cx.stop_propagation();
                                this.preference_units_combo.close();
                                this.preference_units_release_focus = true;
                                cx.notify();
                            }),
                        ),
                )
                .child(gpui::deferred(
                    gpui::anchored()
                        .position(gpui::point(anchor.left(), anchor.bottom() + px(2.0)))
                        .snap_to_window()
                        .child(panel),
                ));
        }
        layer.into_any_element()
    }

    fn preferences_slider(
        &self,
        id: &'static str,
        kind: SliderId,
        width: f32,
        value: f64,
        palette: crate::theme::Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let (min, max) = kind.range();
        let height = GAUGE_KNOB + Metrics::SPACING;
        let progress = ((value - min) / (max - min)).clamp(0.0, 1.0) as f32;
        let knob_x = GAUGE_KNOB / 2.0 + (width - GAUGE_KNOB) * progress;
        let anchor = match kind {
            SliderId::FieldOfView => self.preference_fov_track.clone(),
            SliderId::StatusMessage => self.preference_status_track.clone(),
        };
        div()
            .id(id)
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.preference_drag = Some(kind);
                    this.set_preference_slider_from_x(kind, event.position.x, cx);
                }),
            )
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                    if this.preference_drag == Some(kind)
                        && event.pressed_button == Some(MouseButton::Left)
                    {
                        cx.stop_propagation();
                        this.set_preference_slider_from_x(kind, event.position.x, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                    if this.preference_drag.take() == Some(kind) {
                        cx.notify();
                    }
                }),
            )
            .on_scroll_wheel(
                cx.listener(move |this, event: &ScrollWheelEvent, _window, cx| {
                    if let Some(direction) = crate::settings_page::wheel_step(event.delta) {
                        cx.stop_propagation();
                        this.step_preference_slider(kind, direction, cx);
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(GAUGE_KNOB / 2.0))
                    .right(px(GAUGE_KNOB / 2.0))
                    .top(px((height - GAUGE_TRACK) / 2.0))
                    .h(px(GAUGE_TRACK))
                    .rounded(px(GAUGE_TRACK / 2.0))
                    .bg(crate::controls::selected_fill(palette)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(GAUGE_KNOB / 2.0))
                    .top(px((height - GAUGE_TRACK) / 2.0))
                    .w(px((width - GAUGE_KNOB) * progress))
                    .h(px(GAUGE_TRACK))
                    .rounded(px(GAUGE_TRACK / 2.0))
                    .bg(rgb(palette.primary)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(knob_x - GAUGE_KNOB / 2.0))
                    .top(px((height - GAUGE_KNOB) / 2.0))
                    .w(px(GAUGE_KNOB))
                    .h(px(GAUGE_KNOB))
                    .rounded_full()
                    .bg(rgb(palette.primary))
                    .border_2()
                    .border_color(rgb(palette.surface_high)),
            )
            .child(
                gpui::canvas(
                    move |bounds, _window, _cx| anchor.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
    }

    fn set_preference_slider_from_x(
        &mut self,
        kind: SliderId,
        x: gpui::Pixels,
        cx: &mut Context<Self>,
    ) {
        let track = match kind {
            SliderId::FieldOfView => self.preference_fov_track.get(),
            SliderId::StatusMessage => self.preference_status_track.get(),
        };
        let Some(bounds) = track else {
            return;
        };
        let (min, max) = kind.range();
        let usable = f32::from(bounds.size.width) - GAUGE_KNOB;
        if usable <= 0.0 {
            return;
        }
        let offset = (f32::from(x - bounds.left()) - GAUGE_KNOB / 2.0).clamp(0.0, usable);
        let raw = min + f64::from(offset / usable) * (max - min);
        self.set_preference_slider(kind, raw, cx);
    }

    fn step_preference_slider(&mut self, kind: SliderId, direction: i32, cx: &mut Context<Self>) {
        let current = match kind {
            SliderId::FieldOfView => f64::from(crate::theme::field_of_view_deg()),
            SliderId::StatusMessage => crate::theme::status_seconds(),
        };
        self.set_preference_slider(kind, current + f64::from(direction), cx);
    }

    fn set_preference_slider(&mut self, kind: SliderId, value: f64, cx: &mut Context<Self>) {
        match kind {
            SliderId::FieldOfView => {
                let degrees = (value.round() as f32).clamp(20.0, 80.0);
                crate::theme::set_field_of_view_deg(degrees);
                self.viewport.update(cx, |viewport, cx| {
                    viewport.set_field_of_view_deg(degrees, cx);
                });
            }
            SliderId::StatusMessage => {
                let seconds = value.round().clamp(2.0, 20.0);
                crate::theme::set_status_seconds(seconds);
            }
        }
        cx.notify();
    }

    fn toggle_units_combo(&mut self, cx: &mut Context<Self>) {
        if self.preference_units_combo.open {
            self.preference_units_combo.close();
            self.preference_units_release_focus = true;
        } else {
            let choices: Vec<crate::controls::ComboChoice> = LengthUnit::ALL
                .iter()
                .map(|unit| crate::controls::ComboChoice::named(unit.label()))
                .collect();
            let current = crate::theme::units().label();
            self.preference_units_combo.open_on(&choices, current);
            self.preference_units_needs_focus = true;
        }
        cx.notify();
    }

    fn preference_units_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let choices: Vec<crate::controls::ComboChoice> = LengthUnit::ALL
            .iter()
            .map(|unit| crate::controls::ComboChoice::named(unit.label()))
            .collect();
        if !self.preference_units_combo.open {
            if matches!(event.keystroke.key.as_str(), "space" | "return" | "enter") {
                cx.stop_propagation();
                self.toggle_units_combo(cx);
            }
            return;
        }
        cx.stop_propagation();
        let reply = if matches!(event.keystroke.key.as_str(), "escape") {
            self.preference_units_combo.close();
            self.preference_units_release_focus = true;
            crate::controls::ComboKey::Closed
        } else {
            let matches = self.preference_units_combo.matches(&choices);
            self.preference_units_combo.key(event, &matches)
        };
        match reply {
            crate::controls::ComboKey::Picked(value) => {
                if let Some(next) = LengthUnit::from_slug(&value) {
                    self.set_preferences_units(next, cx);
                } else {
                    self.preference_units_combo.close();
                    self.preference_units_release_focus = true;
                }
            }
            crate::controls::ComboKey::Closed | crate::controls::ComboKey::None => {}
        }
        cx.notify();
    }

    fn set_preferences_units(&mut self, unit: LengthUnit, cx: &mut Context<Self>) {
        crate::theme::set_units(unit);
        self.preference_units_combo.close();
        self.preference_units_release_focus = true;
        // The settings rows and the transform card read the display unit at draw time;
        // notify them so a visible panel repaints with inches instead of keeping millimetres.
        self.settings.update(cx, |_, cx| cx.notify());
        self.panel.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(super) fn close_preferences(&mut self, cx: &mut Context<Self>) {
        self.preferences_open = false;
        self.preferences_import = None;
        self.preference_drag = None;
        self.preference_units_combo.close();
        self.floating.reset(crate::floating::PopupId::Preferences);
        self.preferences_release_focus = true;
        cx.notify();
    }

    fn pick_import_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("A preset file from another slicer".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = receiver.await;
            this.update_in(cx, |shell, _window, cx| {
                let path = match answer {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => {
                        shell.preferences_import =
                            Some(format!("File dialog unavailable: {error}"));
                        cx.notify();
                        return;
                    }
                    Err(_) => {
                        shell.preferences_import =
                            Some("File dialog closed unexpectedly".to_owned());
                        cx.notify();
                        return;
                    }
                };
                let Some(path) = path else { return };
                shell.preferences_import = Some(match nextlayer_hfw::import::read(&path) {
                    Ok(preset) => {
                        let kind = preset.kind;
                        shell
                            .slice
                            .update(cx, |slice, cx| slice.import_preset(&preset, cx))
                            .map(|()| import_report(kind, 1, &[], &[]))
                            .unwrap_or_else(|error| format!("import failed: {error}"))
                    }
                    Err(error) => format!("import failed: {error}"),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pick_import_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("The other slicer's configuration folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = receiver.await;
            this.update_in(cx, |shell, _window, cx| {
                let path = match answer {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => {
                        shell.preferences_import =
                            Some(format!("Folder dialog unavailable: {error}"));
                        cx.notify();
                        return;
                    }
                    Err(_) => {
                        shell.preferences_import =
                            Some("Folder dialog closed unexpectedly".to_owned());
                        cx.notify();
                        return;
                    }
                };
                let Some(path) = path else { return };
                let (imported, refused) = nextlayer_hfw::import::read_folder(&path);
                let mut counts = [0usize; 3];
                let mut failed: Vec<String> = refused;
                for preset in &imported {
                    match shell
                        .slice
                        .update(cx, |slice, cx| slice.import_preset(preset, cx))
                    {
                        Ok(()) => {
                            counts[kind_index(preset.kind)] += 1;
                        }
                        Err(error) => failed.push(format!("{}: {error}", preset.name)),
                    }
                }
                let total: usize = counts.iter().sum();
                shell.preferences_import = Some(if total == 0 {
                    if failed.is_empty() {
                        "nothing in there this engine can express".to_owned()
                    } else {
                        format!("import failed: {}", failed.join("; "))
                    }
                } else {
                    import_report_counts(counts, &failed, &[])
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Qt's `ResizeGrip.qml` in the Preferences dialog's bottom-right corner.
    fn preferences_grip(
        &self,
        width: f32,
        height: f32,
        window_size: (f32, f32),
        palette: crate::theme::Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let hovering = self.preferences_grip_hover;
        let pressing = self
            .floating
            .resizing(crate::floating::PopupId::Preferences);
        let tint = if hovering || pressing {
            palette.primary
        } else {
            palette.text_tertiary
        };
        let opacity = if pressing {
            0.95
        } else if hovering {
            0.8
        } else {
            0.28
        };
        div()
            .id("preferences-resize-grip")
            .absolute()
            .right(px(4.0))
            .bottom(px(4.0))
            .w(px(20.0))
            .h(px(20.0))
            .cursor_se_resize()
            .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                if this.preferences_grip_hover != *hovered {
                    this.preferences_grip_hover = *hovered;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    let (current_width, current_height) = this
                        .floating
                        .size(crate::floating::PopupId::Preferences)
                        .unwrap_or((width, height));
                    this.floating.grab_resize_within(
                        crate::floating::PopupId::Preferences,
                        event.position,
                        (current_width, current_height),
                        (window_size.0 - 8.0, window_size.1 - 8.0),
                    );
                    cx.notify();
                }),
            )
            .child(
                gpui::canvas(
                    move |_bounds, _window, _cx| (),
                    move |bounds, _prepared, window, _cx| {
                        let size = 16.0_f32;
                        let right = f32::from(bounds.origin.x) + f32::from(bounds.size.width);
                        let bottom = f32::from(bounds.origin.y) + f32::from(bounds.size.height);
                        let mut triangle = gpui::PathBuilder::fill();
                        triangle.move_to(gpui::point(px(right), px(bottom - size)));
                        triangle.line_to(gpui::point(px(right), px(bottom)));
                        triangle.line_to(gpui::point(px(right - size), px(bottom)));
                        triangle.close();
                        if let Ok(path) = triangle.build() {
                            window.paint_path(path, crate::controls::alpha(tint, opacity));
                        }
                        let mut ribs = gpui::PathBuilder::stroke(px(1.6));
                        for step in 1..=2 {
                            let offset = step as f32 * (size / 3.2);
                            ribs.move_to(gpui::point(px(right - offset), px(bottom)));
                            ribs.line_to(gpui::point(px(right), px(bottom - offset)));
                        }
                        if let Ok(path) = ribs.build() {
                            window.paint_path(path, rgb(palette.surface_container));
                        }
                        window.paint_quad(
                            gpui::PaintQuad::new(gpui::bounds(
                                gpui::point(px(right - 2.0), px(bottom - 2.0)),
                                gpui::size(px(2.0), px(2.0)),
                            ))
                            .corner_radii(px(1.0))
                            .background(crate::controls::alpha(tint, 0.8)),
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
    }

    /// About NextLayer: what this is, which engine plans its paths, and which page engine is in
    /// the build. Every line here is a fact the window already knows.
    pub(super) fn about_card(&self, cx: &Context<Self>) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        if !self.about_open {
            return div().into_any_element();
        }
        let rows: [(&str, String); 6] = [
            ("Version", env!("CARGO_PKG_VERSION").to_owned()),
            ("Engine", crate::about::engine()),
            ("Printer's page", crate::about::page_engine().to_owned()),
            ("Theme", Theme::current(cx).scheme.label().to_owned()),
            ("Licence", "AGPL-3.0-or-later".to_owned()),
            ("Built", crate::about::build_profile().to_owned()),
        ];
        let mut rows_element = div().flex().flex_col().gap(px(4.0));
        for (label, value) in rows {
            rows_element = rows_element.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(Metrics::SPACING))
                    .child(
                        div()
                            .w(px(140.0))
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_dim))
                            .child(label.to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text))
                            .child(value),
                    ),
            );
        }
        div()
            .w(px(520.0))
            .max_w(relative(0.92))
            .flex()
            .flex_col()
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
                        gpui::img(crate::brand::mark(&palette))
                            .object_fit(gpui::ObjectFit::Contain)
                            .w(px(24.0))
                            .h(px(24.0)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(TypeScale::SMALL))
                            .text_color(rgb(palette.text))
                            .child("NextLayer"),
                    )
                    .child(
                        div()
                            .id("about-close")
                            .w(px(Metrics::CONTROL_HEIGHT))
                            .h(px(Metrics::CONTROL_HEIGHT))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(Metrics::RADIUS_SMALL))
                            .cursor_pointer()
                            .hover(move |style| style.bg(crate::controls::hover_fill(palette)))
                            .child(icons::icon("close", 18.0, palette.text_dim))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.about_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(Metrics::SPACING * 2.0))
                    .p(px(Metrics::PANEL_PADDING))
                    .child(rows_element)
                    .child(
                        div()
                            .text_size(px(TypeScale::CAPTION))
                            .text_color(rgb(palette.text_muted))
                            .child(
                                "A slicer for this machine's own engine: HFW plans the paths,                                  and this window is the plate, the legends and the printer.",
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn preference_toggle(
    cx: &Context<Shell>,
    palette: crate::theme::Palette,
    id: &'static str,
    label: &'static str,
    description: Option<&'static str>,
    checked: bool,
    on_toggle: impl Fn(&mut Shell, &mut Context<Shell>) + 'static,
) -> impl IntoElement {
    let mut text = div().flex_1().flex().flex_col().gap(px(0.0)).child(
        div()
            .text_size(px(TypeScale::BODY))
            .text_color(rgb(palette.text))
            .child(label),
    );
    if let Some(description) = description {
        text = text.child(
            div()
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text_muted))
                .child(description),
        );
    }
    div()
        .id(id)
        .flex_none()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(text)
        .child(
            crate::controls::checkbox(format!("{id}-box"), checked, palette).on_click(cx.listener(
                move |this, _: &ClickEvent, _window, cx| {
                    on_toggle(this, cx);
                    cx.notify();
                },
            )),
        )
}

fn kind_index(kind: nextlayer_hfw::library::Kind) -> usize {
    match kind {
        nextlayer_hfw::library::Kind::Machine => 0,
        nextlayer_hfw::library::Kind::Process => 1,
        nextlayer_hfw::library::Kind::Filament => 2,
    }
}

fn import_report(
    kind: nextlayer_hfw::library::Kind,
    count: usize,
    refused: &[String],
    notes: &[String],
) -> String {
    let mut counts = [0usize; 3];
    counts[kind_index(kind)] = count;
    import_report_counts(counts, refused, notes)
}

fn import_report_counts(counts: [usize; 3], refused: &[String], notes: &[String]) -> String {
    let mut line = format!(
        "took {} printers, {} processes and {} filaments",
        counts[0], counts[1], counts[2]
    );
    if !refused.is_empty() {
        line.push_str("; left out ");
        line.push_str(
            &refused
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("; "),
        );
    }
    if !notes.is_empty() {
        line.push_str("; ");
        line.push_str(&notes.join("; "));
    }
    line
}
