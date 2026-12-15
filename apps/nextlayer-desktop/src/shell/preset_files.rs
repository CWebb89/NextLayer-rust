// SPDX-License-Identifier: AGPL-3.0-or-later
//! Local file exchange in the preset editor. Review holds the exact settings that will
//! be saved, so changing the source file after opening it cannot change the import.

use super::*;
use crate::picker::{download_dir, ensure_extension};
use nextlayer_hfw::{import, library};
use std::io::Write;

pub(super) enum FileState {
    Review(Box<import::Imported>),
    Message(Result<String, String>),
}

fn write_shared(path: PathBuf, yaml: &str) -> Result<String, String> {
    let path = ensure_extension(path, "yaml");
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"))
    {
        return Err("Choose a .yaml or .yml filename".to_owned());
    }
    std::fs::File::create_new(&path)
        .and_then(|mut file| file.write_all(yaml.as_bytes()))
        .map_err(|error| format!("Could not write {}: {error}", path.display()))?;
    Ok(format!("Wrote {}", path.display()))
}

impl Shell {
    pub(super) fn editor_kind(&self, cx: &App) -> Option<PresetKind> {
        PresetKind::from_location(self.preset_editor.as_ref()?.read(cx).location())
    }

    pub(super) fn review_preset_file(&mut self, path: &Path, cx: &mut Context<Self>) -> String {
        let Some(kind) = self.editor_kind(cx) else {
            return "error open a preset editor first".to_owned();
        };
        self.preset_delete_confirm = false;
        self.add_printer = None;
        self.preset_file_scroll
            .set_offset(gpui::point(px(0.0), px(0.0)));
        let review = import::read(path).and_then(|mut preset| {
            preset.name = preset.name.trim().to_owned();
            if preset.name.is_empty() || preset.name.chars().any(char::is_control) {
                return Err("A preset needs a valid name".to_owned());
            }
            if preset.kind != kind.library_kind() {
                return Err(format!(
                    "This is a {} preset. Open the corresponding editor to import it.",
                    preset.kind.store_word()
                ));
            }
            if preset.values.is_empty() {
                return Err(format!("No usable settings. {}", preset.summary()));
            }
            if self
                .slice
                .read(cx)
                .preset_names_for(kind)
                .contains(&preset.name)
            {
                return Err(format!("A preset named '{}' already exists", preset.name));
            }
            Ok(preset)
        });
        cx.notify();
        match review {
            Ok(preset) => {
                let answer = format!("ok review {}", preset.summary());
                self.preset_file = Some(FileState::Review(Box::new(preset)));
                answer
            }
            Err(error) => {
                let answer = format!("error {error}");
                self.preset_file = Some(FileState::Message(Err(error)));
                answer
            }
        }
    }

    fn confirm_preset_import(&mut self, cx: &mut Context<Self>) {
        let Some(FileState::Review(preset)) = &self.preset_file else {
            return;
        };
        if self.editor_kind(cx).map(PresetKind::library_kind) != Some(preset.kind) {
            return;
        }
        let result = self
            .slice
            .update(cx, |slice, cx| slice.import_preset(preset, cx))
            .map(|()| {
                format!(
                    "Imported {}. Select it from the preset list to use it.",
                    preset.name
                )
            });
        self.preset_file = Some(FileState::Message(result));
        cx.notify();
    }

    fn pick_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.preset_editor.clone();
        let kind = self.editor_kind(cx);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import a preset (YAML, JSON or INI)".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = receiver.await;
            this.update_in(cx, |shell, _, cx| {
                if shell.preset_editor != editor || shell.editor_kind(cx) != kind {
                    return;
                }
                let error = match answer {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            shell.review_preset_file(path, cx);
                        }
                        return;
                    }
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => format!("File dialog unavailable: {error}"),
                    Err(_) => "File dialog closed unexpectedly".to_owned(),
                };
                shell.preset_file = Some(FileState::Message(Err(error)));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pick_share(&mut self, kind: PresetKind, window: &mut Window, cx: &mut Context<Self>) {
        let slice = self.slice.read(cx);
        let Ok(yaml) = slice.shared_preset(kind) else {
            return;
        };
        let suggested = library::preset_file_name(kind.library_kind(), slice.preset_name(kind));
        let editor = self.preset_editor.clone();
        let receiver = cx.prompt_for_new_path(&download_dir(), Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let answer = receiver.await;
            this.update_in(cx, |shell, _, cx| {
                if shell.preset_editor != editor || shell.editor_kind(cx) != Some(kind) {
                    return;
                }
                let result = match answer {
                    Ok(Ok(Some(path))) => write_shared(path, &yaml),
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => Err(format!("File dialog unavailable: {error}")),
                    Err(_) => Err("File dialog closed unexpectedly".to_owned()),
                };
                shell.preset_file = Some(FileState::Message(result));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn preset_file_actions(
        &self,
        kind: PresetKind,
        own: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = Theme::current(cx).palette;
        let button = |id: &'static str, label: &'static str| {
            crate::controls::action_button(id, label, false, true, palette)
        };
        let row = div().flex().flex_wrap().gap(px(6.0));
        if matches!(self.preset_file, Some(FileState::Review(_))) {
            return row
                .child(
                    crate::controls::action_button(
                        "preset-import-confirm",
                        "Confirm import",
                        true,
                        true,
                        palette,
                    )
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_preset_import(cx))),
                )
                .child(
                    button("preset-import-cancel", "Cancel")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.preset_file = None;
                            cx.notify();
                        })),
                );
        }
        row.child(button("preset-dialog-share", "Share…").when(own, |button| {
            button
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| this.pick_share(kind, window, cx)))
        }))
        .child(
            button("preset-dialog-import", "Import…")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| this.pick_import(window, cx))),
        )
        .child(
            button("preset-dialog-compare", "Compare…")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.compare_presets(cx);
                })),
        )
        .when(kind == PresetKind::Machine, |row| {
            row.child(
                crate::controls::action_button(
                    "preset-dialog-add-printer",
                    "Add printer",
                    false,
                    true,
                    palette,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_add_printer(cx);
                    if let Some(form) = &this.add_printer {
                        window.focus(&form.focus, cx);
                    }
                })),
            )
        })
    }

    pub(super) fn preset_file_report(&self, cx: &Context<Self>) -> impl IntoElement {
        let Some(state) = &self.preset_file else {
            return div().into_any_element();
        };
        let palette = Theme::current(cx).palette;
        let report = div()
            .id("preset-file-report")
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .max_h(px(136.0))
            .overflow_y_scroll()
            .track_scroll(&self.preset_file_scroll)
            .px(px(12.0))
            .pb(px(6.0))
            .text_size(px(TypeScale::CAPTION))
            .text_color(rgb(palette.text));
        let inner = match state {
            FileState::Message(Ok(message)) => report.child(message.clone()),
            FileState::Message(Err(message)) => {
                report.text_color(rgb(palette.error)).child(message.clone())
            }
            FileState::Review(preset) => {
                let mut details = div().flex_none().flex().flex_col();
                for warning in &preset.warnings {
                    details = details.child(div().child(warning.clone()));
                }
                for (key, why) in &preset.gaps {
                    details = details.child(div().child(format!("Skipped {key}: {why}")));
                }
                report
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(palette.primary))
                            .child(preset.summary()),
                    )
                    .when(
                        !preset.warnings.is_empty() || !preset.gaps.is_empty(),
                        |report| report.child(details),
                    )
            }
        };
        div()
            .relative()
            .flex_none()
            .w_full()
            .max_h(px(136.0))
            .child(inner)
            .child(crate::controls::scrollbar(
                "preset-file-report-scroll",
                &self.preset_file_scroll,
                palette,
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestApp;
    use std::fs;

    #[test]
    fn review_is_scoped_and_only_confirmation_saves_the_reviewed_settings() {
        let dir = crate::slice_panel::scratch_store("import-review");
        let file = dir.join("Local draft.json");
        fs::write(
            &file,
            r#"{"name":"Local draft","type":"process","layer_height":"0.26","zaa_enabled":"1"}"#,
        )
        .unwrap();
        let command = || Command::parse(&format!("preset-import {}", file.display())).unwrap();
        let root = dir.clone();
        let mut app = TestApp::new();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(root), cx, None, false));
        window.draw();
        let kind = PresetKind::Process;
        window.update(|shell, _, cx| {
            assert!(shell.execute(command(), cx).starts_with("error"));
            shell.open_preset_editor(PresetKind::Machine, cx);
            assert!(shell.execute(command(), cx).starts_with("error"));
            shell.open_preset_editor(kind, cx);
            let response = shell.execute(command(), cx);
            assert!(response.starts_with("ok review"), "{response}");
            let Some(FileState::Review(review)) = &shell.preset_file else {
                panic!("no review")
            };
            assert_eq!(
                review.unknown, 1,
                "the preset type is not an unknown setting"
            );
            assert!(review.gaps.iter().any(|(key, _)| key == "zaa_enabled"));
            assert_eq!(shell.slice.read(cx).preset_names_for(kind).len(), 1);
            shell.close_preset_editor(cx);
            shell.open_preset_editor(kind, cx);
            assert!(shell.preset_file.is_none());
            shell.slice.update(cx, |slice, cx| {
                slice.set_override("layer_height", "0.28", cx).unwrap()
            });
            assert!(shell.execute(command(), cx).starts_with("ok review"));
        });
        window.draw();
        window.read(|shell, _| {
            let height = f32::from(shell.preset_file_scroll.bounds().size.height);
            assert!(
                height > 0.0,
                "the preset-file report has no tracked scroll handle: {height}"
            );
        });
        fs::write(&file, "not the file we saw").unwrap();
        window.update(|shell, _, cx| {
            shell.confirm_preset_import(cx);
            assert!(matches!(shell.preset_file, Some(FileState::Message(Ok(_)))));
            let slice = shell.slice.read(cx);
            assert_eq!(slice.preset_name(kind), "Test 0.2");
            assert!(slice.overrides().is_set("layer_height"));
            assert!(
                slice
                    .preset_names_for(kind)
                    .contains(&"Local draft".to_string())
            );
            assert!(shell.execute(command(), cx).starts_with("error"));
        });
        let store = library::Store::discover(&dir).unwrap();
        let draft = store.find(kind.library_kind(), "Local draft").unwrap();
        assert_eq!(library::preset_pairs(draft)["layer_height"], "0.26");
        assert!(!library::preset_pairs(draft).contains_key("zaa_enabled"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_long_review_report_scrolls_with_the_themed_handle() {
        // A review with sixteen skipped keys overflows the 136 px report: the themed handle
        // appears, and pressing the thumb sets the accent state until a release (D214).
        let dir = crate::slice_panel::scratch_store("long-review");
        let file = dir.join("Long.json");
        let gaps = (0..120)
            .map(|index| format!(r#""unknown_{index}":"{index}""#))
            .collect::<Vec<_>>()
            .join(",");
        fs::write(
            &file,
            format!(r#"{{"name":"Long","type":"process","layer_height":"0.26",{gaps}}}"#),
        )
        .unwrap();
        let root = dir.clone();
        let mut app = TestApp::new();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(root), cx, None, false));
        window.draw();
        window.update(|shell, _, cx| {
            shell.open_preset_editor(PresetKind::Process, cx);
            let answer = shell.review_preset_file(&file, cx);
            assert!(answer.starts_with("ok review"), "{answer}");
        });
        window.draw();
        window.draw();
        let (bounds, max) = window.read(|shell, _| {
            let handle = &shell.preset_file_scroll;
            (handle.bounds(), f32::from(handle.max_offset().y))
        });
        assert!(max > 0.0, "the long review did not overflow: max {max}");
        let view = f32::from(bounds.size.height);
        assert!(view > 0.0);
        let press = gpui::point(
            px(f32::from(bounds.origin.x) + f32::from(bounds.size.width) - 3.0),
            px(f32::from(bounds.origin.y) + 5.0),
        );
        window.simulate_mouse_down(press, MouseButton::Left);
        assert!(
            crate::controls::scrollbar_pressed("preset-file-report-scroll"),
            "a press on the thumb did not reach the scrollbar strip"
        );
        window.simulate_mouse_up(press, MouseButton::Left);
        assert!(!crate::controls::scrollbar_pressed(
            "preset-file-report-scroll"
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sharing_uses_saved_values_and_never_replaces_a_file_or_a_preset() {
        let dir = crate::slice_panel::scratch_store("share-yaml");
        let root = dir.clone();
        let mut app = TestApp::new();
        let mut window =
            app.open_window(move |_, cx| Shell::with_library(Some(root), cx, None, false));
        let kind = PresetKind::Process;
        window.update(|shell, _, cx| {
            shell.open_preset_editor(kind, cx);
            assert!(shell.slice.read(cx).shared_preset(kind).is_err());
            let yaml = shell.slice.update(cx, |slice, cx| {
                slice.save_preset_as(kind, "Anne's draft", cx).unwrap();
                slice.set_override("layer_height", "0.28", cx).unwrap();
                slice.shared_preset(kind).unwrap()
            });
            let path = dir.join("shared.yaml");
            write_shared(dir.join("shared"), &yaml).unwrap();
            assert!(write_shared(path.clone(), "replacement").is_err());
            let shared = import::read(&path).unwrap();
            assert_eq!(shared.name, "Anne's draft");
            assert_eq!(shared.based_on.as_deref(), Some("Test 0.2"));
            assert_eq!(shared.values["layer_height"], "0.2");
            assert!(
                shell
                    .review_preset_file(&path, cx)
                    .contains("already exists")
            );
            fs::write(&path, yaml.replace("Anne''s draft", "Test 0.2")).unwrap();
            assert!(
                shell
                    .review_preset_file(&path, cx)
                    .contains("already exists")
            );
            fs::write(&path, "kind: print\nname: empty\n").unwrap();
            assert!(shell.review_preset_file(&path, cx).starts_with("error"));
        });
        fs::remove_dir_all(dir).unwrap();
    }
}
