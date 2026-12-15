// SPDX-License-Identifier: AGPL-3.0-or-later
//! One read-only comparison of saved presets, or a review of the calling page's edits.

use super::*;
use crate::floating::{PopupId::PresetDiff, resize_grip};
use crate::settings_page::{ShowChanges, default_text};
use crate::text_field::{self, TextField, Typed};
use crate::theme::Palette;
use gpui::{FocusHandle, ScrollHandle};
use nextlayer_hfw::{layout, settings};
use std::collections::BTreeSet;

struct Row {
    label: String,
    before: String,
    after: String,
    // Only live edits have an undo target.
    reset: Option<&'static str>,
}

struct Comparison {
    kind: PresetKind,
    names: Vec<String>,
    pair: [String; 2],
    picker: Option<Picker>,
    rows: Result<Vec<Row>, String>,
}

struct Picker {
    side: usize,
    search: TextField,
    cursor: usize,
    scroll: ScrollHandle,
}

impl Comparison {
    fn new(slice: &SlicePanel, kind: PresetKind) -> Self {
        let names = slice.preset_names_for(kind);
        let current = slice.preset_name(kind);
        let other = names
            .iter()
            .find(|n| n.as_str() != current)
            .cloned()
            .unwrap_or_default();
        let mut comparison = Self {
            kind,
            names,
            pair: [current.to_owned(), other],
            picker: None,
            rows: Ok(Vec::new()),
        };
        comparison.rows = comparison.differences(slice);
        comparison
    }

    fn differences(&self, slice: &SlicePanel) -> Result<Vec<Row>, String> {
        let [left, right] = &self.pair;
        if left.is_empty() || right.is_empty() {
            return Err("No second preset available".to_owned());
        }
        let a = slice.saved_values(self.kind, left)?;
        let b = slice.saved_values(self.kind, right)?;
        let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
        let display = |value: Option<&String>| {
            value
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| "not set".to_owned())
        };
        Ok(keys
            .into_iter()
            .filter(|key| a.get(*key) != b.get(*key))
            .map(|key| Row {
                label: key.clone(),
                before: display(a.get(key)),
                after: display(b.get(key)),
                reset: None,
            })
            .collect())
    }

    fn matches(&self, picker: &Picker) -> Vec<&String> {
        let query = picker.search.text().trim().to_lowercase();
        self.names
            .iter()
            .filter(|name| name.to_lowercase().contains(&query))
            .collect()
    }

    fn toggle(&mut self, side: usize) {
        if self.picker.take().is_some_and(|p| p.side == side) {
            return;
        }
        let cursor = self
            .names
            .iter()
            .position(|n| *n == self.pair[side])
            .unwrap_or(0);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(cursor);
        self.picker = Some(Picker {
            side,
            search: TextField::default(),
            cursor,
            scroll,
        });
    }

    fn select(&mut self, name: String, slice: &SlicePanel) {
        if let Some(picker) = self.picker.take() {
            self.pair[picker.side] = name;
            self.rows = self.differences(slice);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, slice: &SlicePanel) {
        let Some(picker) = &self.picker else { return };
        let matches = self.matches(picker);
        let count = matches.len();
        let current = matches.get(picker.cursor).map(|name| (*name).clone());
        let Some(picker) = &mut self.picker else {
            return;
        };
        match text_field::typed(event) {
            Typed::Cancel => {
                self.picker = None;
                return;
            }
            Typed::Accept => {
                if let Some(name) = current {
                    self.select(name, slice);
                }
                return;
            }
            Typed::Character(ch) => {
                picker.search.push(ch, |_| true);
                picker.cursor = 0;
            }
            Typed::Backspace => {
                picker.search.backspace();
                picker.cursor = 0;
            }
            Typed::Other => match event.keystroke.key.as_str() {
                "up" => picker.cursor = picker.cursor.saturating_sub(1),
                "down" => picker.cursor = (picker.cursor + 1).min(count.saturating_sub(1)),
                _ => return,
            },
        }
        picker.scroll.scroll_to_item(picker.cursor);
    }
}

fn pending(page: &SettingsPage, slice: &SlicePanel, cx: &App) -> Vec<Row> {
    page.changed_in_tab(cx)
        .into_iter()
        .map(|name| {
            let row = settings::row(name);
            Row {
                label: row
                    .map(|row| row.label())
                    .unwrap_or_else(|| name.to_owned()),
                before: slice
                    .preset_value(name)
                    .map(str::to_owned)
                    .or_else(|| row.map(|r| default_text(&r.default)))
                    .unwrap_or_default(),
                after: slice.overrides().get(name).unwrap_or_default().to_owned(),
                reset: Some(name),
            }
        })
        .collect()
}

enum Mode {
    Saved(Comparison),
    Changes(Entity<SettingsPage>),
}

pub(super) struct Dialog {
    mode: Mode,
    focus: FocusHandle,
    needs_focus: bool,
    previous: Option<FocusHandle>,
}

impl Shell {
    pub(super) fn watch_changes(page: &Entity<SettingsPage>, cx: &mut Context<Self>) {
        cx.subscribe(page, |shell, page, _: &ShowChanges, cx| {
            shell.show_changes(page, cx)
        })
        .detach();
        cx.subscribe(
            page,
            |shell, _page, _: &crate::settings_page::ShowObjects, cx| {
                shell.toggle_object_list(cx);
            },
        )
        .detach();
    }

    pub(super) fn show_changes(&mut self, page: Entity<SettingsPage>, cx: &mut Context<Self>) {
        self.open_diff(Mode::Changes(page), cx);
    }

    pub(super) fn compare_presets(&mut self, cx: &mut Context<Self>) -> String {
        let Some(kind) = self.editor_kind(cx) else {
            return "error open a preset editor first".to_owned();
        };
        let comparison = Comparison::new(self.slice.read(cx), kind);
        self.open_diff(Mode::Saved(comparison), cx);
        "ok compare presets".to_owned()
    }

    fn open_diff(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.preset_delete_confirm = false;
        self.floating.reset(PresetDiff);
        self.preset_diff = Some(Dialog {
            mode,
            focus: cx.focus_handle(),
            needs_focus: true,
            previous: None,
        });
        cx.notify();
    }

    fn close_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.preset_diff.take() {
            if let Some(focus) = dialog.previous {
                window.focus(&focus, cx);
            }
            cx.notify();
        }
    }

    fn comparison_mut(&mut self) -> Option<&mut Comparison> {
        match &mut self.preset_diff.as_mut()?.mode {
            Mode::Saved(comparison) => Some(comparison),
            Mode::Changes(_) => None,
        }
    }

    fn diff_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let slice = self.slice.clone();
        if let Some(comparison) = self.comparison_mut()
            && comparison.picker.is_some()
        {
            comparison.key(event, slice.read(cx));
            cx.notify();
        } else if event.keystroke.key == "escape" {
            self.close_diff(window, cx);
        }
    }

    fn reset_diff(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        if let Some(Dialog {
            mode: Mode::Changes(page),
            ..
        }) = &self.preset_diff
        {
            page.update(cx, |page, cx| match name {
                Some(name) => page.revert(name, cx),
                None => page.revert_tab(cx),
            });
            cx.notify();
        }
    }

    pub(super) fn preset_diff_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(dialog) = &mut self.preset_diff else {
            return div().into_any_element();
        };
        if dialog.needs_focus && !self.close_guard_open {
            dialog.previous = window.focused(cx);
            window.focus(&dialog.focus, cx);
            dialog.needs_focus = false;
        }
        let focus = dialog.focus.clone();
        let palette = Theme::current(cx).palette;
        let edits;
        let (title, comparison, rows) = match &dialog.mode {
            Mode::Saved(saved) => {
                let title = match saved.kind {
                    PresetKind::Machine => "Compare machines",
                    PresetKind::Process => "Compare processes",
                    PresetKind::Filament => "Compare filaments",
                };
                (title, Some(saved), saved.rows.as_ref())
            }
            Mode::Changes(page) => {
                edits = pending(page.read(cx), self.slice.read(cx), cx);
                ("Changed settings", None, Ok(&edits))
            }
        };
        let count = rows.map_or(0, Vec::len);
        let summary = match rows {
            Err(message) => message.clone(),
            Ok(_) => match count {
                0 if comparison.is_some() => "identical".to_owned(),
                0 => "nothing changed".to_owned(),
                1 => "1 setting".to_owned(),
                n => format!("{n} settings"),
            },
        };
        let viewport = window.viewport_size();
        let (w, h) = (f32::from(viewport.width), f32::from(viewport.height));
        let (dx, dy) = self.floating.offset(PresetDiff);
        let initial = (860_f32.min(w - 32.), 680_f32.min(h - 32.));
        let size = self.floating.size(PresetDiff).unwrap_or(initial);
        let width = size.0.max(380.).min(w - 32.);
        let height = size.1.max(200.).min(h - 32.);
        let left = ((w - initial.0) / 2. + dx).clamp(0., w - width);
        let top = ((h - initial.1) / 2. + dy).clamp(0., h - height);
        let mut card =
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .flex()
                .flex_col()
                .rounded(px(Metrics::RADIUS_MEDIUM))
                .bg(rgb(palette.surface_low))
                .border_1()
                .border_color(rgb(palette.edge))
                .text_size(px(TypeScale::CAPTION))
                .text_color(rgb(palette.text))
                .track_focus(&focus)
                .on_key_down(cx.listener(Self::diff_key))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .p(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w(px(0.))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                        this.floating.grab_move(PresetDiff, event.position);
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .text_size(px(19.))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .truncate()
                                        .text_color(rgb(if rows.is_err() {
                                            palette.error
                                        } else {
                                            palette.text_muted
                                        }))
                                        .child(summary),
                                ),
                        )
                        .when(comparison.is_none(), |header| {
                            header.child(
                                crate::controls::action_button(
                                    "diff-reset-all",
                                    "Reset all",
                                    false,
                                    count > 0,
                                    palette,
                                )
                                .when(count > 0, |button| {
                                    button.cursor_pointer().on_click(
                                        cx.listener(|this, _, _, cx| this.reset_diff(None, cx)),
                                    )
                                }),
                            )
                        })
                        .child(icon_button("diff-close", "close", palette).on_click(
                            cx.listener(|this, _, window, cx| this.close_diff(window, cx)),
                        )),
                )
                .when_some(comparison, |card, saved| {
                    card.child(Self::diff_choices(saved, palette, cx))
                })
                .child(div().flex_none().h(px(1.)).bg(rgb(palette.edge)));
        if let Ok(rows) = rows {
            card = card.child(
                div()
                    .id("preset-differences")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .m(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(rows.iter().map(|row| Self::diff_row(row, palette, cx))),
            );
        }
        let mut layer = div()
            .id("preset-diff-modal")
            .absolute()
            .inset_0()
            .bg(gpui::hsla(0., 0., 0., 0.45))
            .occlude()
            .child(card.child(resize_grip(palette).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.floating
                        .grab_resize(PresetDiff, event.position, (width, height));
                    cx.notify();
                }),
            )));
        if let Some(saved) = comparison
            && let Some(picker) = &saved.picker
        {
            let combo_width = (width - 18. - 32.) / 2.;
            let x = left + 9. + picker.side as f32 * (combo_width + 32.);
            let y = top + 1. + 16. + Metrics::CONTROL_HEIGHT * 2. + 2.;
            layer = layer
                .child(div().absolute().inset_0().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if let Some(saved) = this.comparison_mut() {
                            saved.picker = None;
                        }
                        cx.notify();
                    }),
                ))
                .child(gpui::deferred(
                    gpui::anchored()
                        .position(gpui::point(px(x), px(y)))
                        .snap_to_window()
                        .child(
                            Self::diff_picker(saved, picker, palette, cx)
                                .w(px(combo_width.max(380.))),
                        ),
                ));
        }
        layer.into_any_element()
    }

    fn diff_choices(saved: &Comparison, palette: Palette, cx: &Context<Self>) -> impl IntoElement {
        let combo = |side: usize| {
            let active = saved.picker.as_ref().is_some_and(|p| p.side == side);
            div()
                .id(("diff-combo", side))
                .flex_1()
                .min_w(px(0.))
                .h(px(Metrics::CONTROL_HEIGHT))
                .flex()
                .items_center()
                .px(px(10.))
                .gap(px(6.))
                .rounded(px(Metrics::RADIUS_SMALL))
                .bg(rgb(palette.surface_container))
                .border_1()
                .border_color(rgb(if active {
                    palette.primary
                } else {
                    palette.edge
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .child(saved.pair[side].clone()),
                )
                .child(icons::icon("arrow_drop_down", 20., palette.text_muted))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(saved) = this.comparison_mut() {
                        saved.toggle(side);
                    }
                    cx.notify();
                }))
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .px(px(8.))
            .pb(px(8.))
            .child(combo(0))
            .child(
                div()
                    .w(px(32.))
                    .text_center()
                    .text_color(rgb(palette.text_muted))
                    .child("vs"),
            )
            .child(combo(1))
    }

    fn diff_picker(
        saved: &Comparison,
        picker: &Picker,
        palette: Palette,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let names = saved.matches(picker);
        let search = if picker.search.is_empty() {
            "Search".to_owned()
        } else {
            format!("{}▏", picker.search.text())
        };
        div()
            .flex()
            .flex_col()
            .occlude()
            .bg(rgb(palette.surface_high))
            .p(px(4.))
            .gap(px(4.))
            .border_1()
            .border_color(rgb(palette.edge_strong))
            .rounded(px(Metrics::RADIUS_MEDIUM))
            .text_size(px(TypeScale::CAPTION))
            .child(
                div()
                    .h(px(Metrics::CONTROL_HEIGHT))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .bg(rgb(palette.surface_low))
                    .rounded(px(Metrics::RADIUS_SMALL))
                    .child(search),
            )
            .child(
                div()
                    .relative()
                    .h(px(Metrics::ROW_HEIGHT * names.len().min(8) as f32))
                    .child(
                        div()
                            .id("diff-options")
                            .size_full()
                            .track_scroll(&picker.scroll)
                            .overflow_y_scroll()
                            .children(names.into_iter().enumerate().map(|(i, name)| {
                                let selected = *name == saved.pair[picker.side];
                                let target = name.clone();
                                div()
                                    .id(("diff-option", i))
                                    .flex()
                                    .items_center()
                                    .h(px(Metrics::ROW_HEIGHT))
                                    .px(px(8.))
                                    .when(i == picker.cursor, |row| {
                                        row.bg(rgb(palette.surface_container))
                                    })
                                    .text_color(rgb(if selected {
                                        palette.primary
                                    } else {
                                        palette.text
                                    }))
                                    .child(
                                        div().flex_1().min_w(px(0.)).truncate().child(name.clone()),
                                    )
                                    .when(selected, |row| {
                                        row.child(icons::icon("check", 16., palette.primary))
                                    })
                                    .hover(|style| style.bg(rgb(palette.surface_low)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let slice = this.slice.clone();
                                        if let Some(saved) = this.comparison_mut() {
                                            saved.select(target.clone(), slice.read(cx));
                                        }
                                        cx.notify();
                                    }))
                            })),
                    )
                    .child(crate::controls::scrollbar(
                        "preset-diff-picker-scroll",
                        &picker.scroll,
                        palette,
                    )),
            )
    }

    fn diff_row(row: &Row, palette: Palette, cx: &Context<Self>) -> impl IntoElement {
        let cell = |value: &str, colour| {
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_color(rgb(colour))
                .child(value.replace(['\r', '\n'], " "))
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .justify_center()
            .h(px(if row.reset.is_some() { 52. } else { 44. }))
            .px(px(6.))
            .rounded(px(Metrics::RADIUS_SMALL))
            .bg(rgb(palette.surface_container))
            .line_height(px(17.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(cell(&row.label, palette.text))
                    .when_some(row.reset.and_then(layout::place_of), |header, (page, _)| {
                        header.child(div().text_color(rgb(palette.text_muted)).child(page.title))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(cell(&row.before, palette.text_muted))
                    .child(div().text_color(rgb(palette.text_muted)).child("→"))
                    .child(cell(&row.after, palette.primary))
                    .when_some(row.reset, |line, name| {
                        line.child(icon_button(name, "undo", palette).size(px(24.)).on_click(
                            cx.listener(move |this, _, _, cx| this.reset_diff(Some(name), cx)),
                        ))
                    }),
            )
    }
}

fn icon_button(
    id: &'static str,
    icon: &'static str,
    palette: Palette,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(Metrics::CONTROL_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(Metrics::RADIUS_SMALL))
        .hover(move |style| style.bg(crate::controls::hover_fill(palette)))
        .cursor_pointer()
        .child(icons::icon(icon, 18., palette.text_dim))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestApp;
    use nextlayer_hfw::library::{Kind, write_preset};

    #[test]
    fn compare_saved_keys_and_search_without_applying_either_side() {
        let dir = crate::slice_panel::scratch_store("compare");
        write_preset(
            &dir,
            Kind::Process,
            "Thin",
            Some("Test 0.2"),
            &[
                ("brim_width".into(), "3".into()),
                ("layer_height".into(), "0.1".into()),
            ]
            .into(),
        )
        .unwrap();
        let root = dir.clone();
        let mut app = TestApp::new();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(root), cx, None, false));
        window.draw();
        window.update(|shell, _, cx| {
            let compare = || Command::parse("preset-compare").unwrap();
            assert!(shell.execute(compare(), cx).starts_with("error"));
            shell.open_preset_editor(PresetKind::Process, cx);
            shell.slice.update(cx, |slice, cx| {
                slice.set_override("layer_height", "0.28", cx).unwrap()
            });
            assert!(shell.execute(compare(), cx).starts_with("ok"));
            let saved = shell.comparison_mut().unwrap();
            assert_eq!(saved.pair, ["Test 0.2", "Thin"]);
            assert_eq!(saved.names.len(), 2);
            let rows = saved.rows.as_ref().unwrap();
            assert_eq!(
                rows.iter()
                    .map(|r| (r.label.as_str(), r.before.as_str(), r.after.as_str()))
                    .collect::<Vec<_>>(),
                [
                    ("brim_width", "not set", "3"),
                    ("layer_height", "0.2", "0.1"),
                    ("perimeters", "2", "not set")
                ]
            );
            assert!(rows.iter().all(|r| r.reset.is_none()));
        });
        window.draw();
        let left_combo = window.update(|_, window, _| {
            let bounds = window.viewport_size();
            gpui::point(
                bounds.width / 2. - px(100.),
                (bounds.height / 2. - px(340.)).max(px(16.)) + px(72.),
            )
        });
        window.simulate_click(left_combo, MouseButton::Left);
        window.draw();
        window.simulate_input("thin");
        window.simulate_keystroke("enter");
        window.update(|shell, _, cx| {
            let saved = shell.comparison_mut().unwrap();
            assert_eq!(saved.pair, ["Thin", "Thin"]);
            assert!(saved.rows.as_ref().unwrap().is_empty());
            let slice = shell.slice.read(cx);
            assert_eq!(slice.preset_name(PresetKind::Process), "Test 0.2");
            assert_eq!(slice.overrides().get("layer_height"), Some("0.28"));
        });
        window.draw();
        let right_combo = left_combo + gpui::point(px(200.), px(0.));
        window.simulate_click(right_combo, MouseButton::Left);
        window.draw();
        window.simulate_click(
            right_combo + gpui::point(px(0.), px(90.)),
            MouseButton::Left,
        );
        window.update(|shell, _, _| {
            let saved = shell.comparison_mut().unwrap();
            assert_eq!(saved.pair, ["Thin", "Test 0.2"]);
            assert!(saved.picker.is_none());
        });
        window.simulate_click(right_combo, MouseButton::Left);
        window.draw();
        window.simulate_keystroke("escape");
        assert!(window.read(|shell, _| shell.preset_diff.is_some()));
        window.simulate_keystroke("escape");
        assert!(window.read(|shell, _| shell.preset_diff.is_none()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changed_count_opens_live_rows_and_reset_preserves_other_scopes() {
        let dir = crate::slice_panel::scratch_store("review-edits");
        let root = dir.clone();
        let mut app = TestApp::new();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(root), cx, None, false));
        window.draw();
        window.update(|shell, _, cx| {
            shell.slice.update(cx, |slice, cx| {
                slice.set_override("layer_height", "0.28", cx).unwrap();
                slice.set_override("brim_width", "7", cx).unwrap();
                slice
                    .set_override("bed_shape", "0x0,180x0,180x180,0x180", cx)
                    .unwrap();
            });
            shell.settings.update(cx, |_, cx| cx.emit(ShowChanges));
        });
        window.draw();
        window.update(|shell, _, cx| {
            let Mode::Changes(page) = &shell.preset_diff.as_ref().unwrap().mode else {
                panic!("wrong mode")
            };
            let rows = pending(page.read(cx), shell.slice.read(cx), cx);
            assert_eq!(rows.len(), 2);
            let row = rows
                .iter()
                .find(|r| r.reset == Some("layer_height"))
                .unwrap();
            assert_eq!((&*row.before, &*row.after), ("0.2", "0.28"));
            shell.reset_diff(Some("layer_height"), cx);
            assert_eq!(shell.settings.read(cx).changed_count(cx), 1);
            shell.reset_diff(None, cx);
            assert_eq!(shell.settings.read(cx).changed_count(cx), 0);
            assert!(shell.slice.read(cx).overrides().is_set("bed_shape"));
            shell.open_preset_editor(PresetKind::Machine, cx);
            assert!(shell.preset_diff.is_none());
            shell.execute(Command::parse("preset-changes").unwrap(), cx);
            shell.reset_diff(None, cx);
            assert!(!shell.slice.read(cx).overrides().is_set("bed_shape"));
            shell.close_preset_editor(cx);
            assert!(shell.preset_diff.is_none());
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
