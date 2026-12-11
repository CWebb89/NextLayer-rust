// SPDX-License-Identifier: AGPL-3.0-or-later
//! The keyboard: one table, read by the key handler and by the `?` window.
//!
//! Two things read this table and nothing else may disagree with it: the shell's key handler
//! (`Shell::handle_shortcut`) decides what a keystroke *does*, and the shortcuts window draws
//! what the table *says*. A row here is a claim, so a key that does nothing does not get one.
//!
//! What is **not** here yet: the viewport's own keys are still a `match` in
//! `viewport_view.rs` — `f`, `p`, the view presets, the arrow keys. Moving those into this
//! table is the rest of WP-06, because several of them are stateful (Escape has to cancel a
//! drag before it clears a selection, arrows need the snap step). They are listed here so the
//! window is complete, and `docs/DECISIONS.md` D88 records the split.

use gpui::Keystroke;

/// Which axis a nudge moves along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NudgeAxis {
    X,
    Y,
    Z,
}

/// What a shortcut does.
///
/// Two dispatchers read this: the shell answers its own variants and returns false for the
/// viewport's, and the viewport does the reverse. Neither decides what a key means — the row
/// does (D89).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The `File` menu's `Open…`: a model or a project.
    Open,
    /// The `File` menu's `Save project…`.
    SaveProject,
    /// The `File` menu's `Save G-code…`.
    SaveGcode,
    /// A new plate on the plate list.
    NewPlate,
    /// The shortcuts window itself.
    Shortcuts,
    /// The object list drawer (D98): Qt's `objects` action, `Ctrl+L`.
    ObjectList,
    /// What one object prints differently from the plate (D99): Qt's `objectPanel`,
    /// `Ctrl+Shift+P` (`main.qml:294`). Qt reaches the same dialog from the row's context menu,
    /// which this application does not have yet.
    ObjectSettings,
    /// Quit.
    Quit,
    // --- the viewport
    /// Frame the selection, or the plate when nothing is selected.
    Frame,
    /// Put the camera back where it starts: the reference's `R`.
    ResetCamera,
    /// Perspective or orthographic.
    Projection,
    /// Show or hide the toolpath.
    Preview,
    /// One of the seven named views, by the digit that asks for it.
    View(u8),
    /// One layer less (`-1`) or more (`1`) in the preview.
    StepLayers(i8),
    /// Put every off-bed object back on the plate.
    OnBed,
    /// Undo the last edit.
    Undo,
    /// Redo it.
    Redo,
    /// Copy the selection.
    Duplicate,
    /// Remove the selection.
    Delete,
    /// Move the selection one snap step.
    Nudge(NudgeAxis, i8),
    /// Select everything on the plate.
    SelectAll,
    /// Cancel a drag, or clear the selection.
    Escape,
    /// Arm the lay-on-face tool: Qt's `L` (`main.qml:288`).
    LayFace,
    /// Arm the ruler: Qt's `U` (`main.qml` shortcut table).
    Measure,
}

/// One row of the table.
#[derive(Clone, Copy, Debug)]
pub struct Shortcut {
    /// The keystroke, in the framework's own notation so the handler and this table cannot
    /// drift: `ctrl-o`, `shift-1`, `f`.
    pub keys: &'static str,
    /// What it does, in the words the menu and the help window use.
    pub label: &'static str,
    /// The action, when the shell is the one answering. `None` for a key a panel answers —
    /// `Shell::handle_shortcut` never sees those, so the row is documentation and nothing else.
    pub action: Option<Action>,
}

/// Every shortcut the application has.
///
/// Order is the order the window draws: a group per `label` heading, in the order a person
/// learns them — file, plate, view, edit, select, help.
pub const SHORTCUTS: &[Shortcut] = &[
    // --- the shell: the menu actions, which is what a keyboard is for
    Shortcut {
        keys: "ctrl-o",
        label: "Open a model or a project",
        action: Some(Action::Open),
    },
    Shortcut {
        keys: "ctrl-s",
        label: "Save the project",
        action: Some(Action::SaveProject),
    },
    Shortcut {
        keys: "ctrl-e",
        label: "Save the G-code",
        action: Some(Action::SaveGcode),
    },
    Shortcut {
        keys: "ctrl-n",
        label: "New plate",
        action: Some(Action::NewPlate),
    },
    Shortcut {
        keys: "ctrl-l",
        label: "Object list",
        action: Some(Action::ObjectList),
    },
    Shortcut {
        keys: "ctrl-shift-p",
        label: "Object settings",
        action: Some(Action::ObjectSettings),
    },
    Shortcut {
        keys: "ctrl-q",
        label: "Quit",
        action: Some(Action::Quit),
    },
    // --- the viewport
    Shortcut {
        keys: "f",
        label: "Frame the selection",
        action: Some(Action::Frame),
    },
    Shortcut {
        keys: "r",
        label: "Reset the camera",
        action: Some(Action::ResetCamera),
    },
    Shortcut {
        keys: "p",
        label: "Perspective or orthographic",
        action: Some(Action::Projection),
    },
    Shortcut {
        keys: "t",
        label: "Show or hide the toolpath",
        action: Some(Action::Preview),
    },
    Shortcut {
        keys: "1",
        label: "Isometric view",
        action: Some(Action::View(1)),
    },
    Shortcut {
        keys: "2",
        label: "Top view",
        action: Some(Action::View(2)),
    },
    Shortcut {
        keys: "3",
        label: "Bottom view",
        action: Some(Action::View(3)),
    },
    Shortcut {
        keys: "4",
        label: "Front view",
        action: Some(Action::View(4)),
    },
    Shortcut {
        keys: "5",
        label: "Back view",
        action: Some(Action::View(5)),
    },
    Shortcut {
        keys: "6",
        label: "Left view",
        action: Some(Action::View(6)),
    },
    Shortcut {
        keys: "7",
        label: "Right view",
        action: Some(Action::View(7)),
    },
    Shortcut {
        keys: "[",
        label: "One layer less in the preview",
        action: Some(Action::StepLayers(-1)),
    },
    Shortcut {
        keys: "]",
        label: "One layer more in the preview",
        action: Some(Action::StepLayers(1)),
    },
    Shortcut {
        keys: "b",
        label: "Put off-bed objects back on the plate",
        action: Some(Action::OnBed),
    },
    // --- tools
    Shortcut {
        keys: "l",
        label: "Lay on face",
        action: Some(Action::LayFace),
    },
    Shortcut {
        keys: "u",
        label: "Measure",
        action: Some(Action::Measure),
    },
    // --- editing
    Shortcut {
        keys: "ctrl-z",
        label: "Undo",
        action: Some(Action::Undo),
    },
    Shortcut {
        keys: "ctrl-shift-z",
        label: "Redo",
        action: Some(Action::Redo),
    },
    Shortcut {
        keys: "ctrl-d",
        label: "Duplicate the selection",
        action: Some(Action::Duplicate),
    },
    Shortcut {
        keys: "delete",
        label: "Delete the selection",
        action: Some(Action::Delete),
    },
    Shortcut {
        keys: "left",
        label: "Move the selection −X",
        action: Some(Action::Nudge(NudgeAxis::X, -1)),
    },
    Shortcut {
        keys: "right",
        label: "Move the selection +X",
        action: Some(Action::Nudge(NudgeAxis::X, 1)),
    },
    Shortcut {
        keys: "up",
        label: "Move the selection +Y",
        action: Some(Action::Nudge(NudgeAxis::Y, 1)),
    },
    Shortcut {
        keys: "down",
        label: "Move the selection −Y",
        action: Some(Action::Nudge(NudgeAxis::Y, -1)),
    },
    Shortcut {
        keys: "pageup",
        label: "Move the selection +Z",
        action: Some(Action::Nudge(NudgeAxis::Z, 1)),
    },
    Shortcut {
        keys: "pagedown",
        label: "Move the selection −Z",
        action: Some(Action::Nudge(NudgeAxis::Z, -1)),
    },
    // --- selecting
    Shortcut {
        keys: "ctrl-a",
        label: "Select everything on the plate",
        action: Some(Action::SelectAll),
    },
    Shortcut {
        keys: "escape",
        label: "Cancel a drag, or clear the selection",
        action: Some(Action::Escape),
    },
    // --- help, last because that is where a person looks for it
    Shortcut {
        keys: "shift-/",
        label: "This list",
        action: Some(Action::Shortcuts),
    },
    // Qt binds F1 to its shortcut map as well as `?`, because a shifted key can be eaten by
    // whatever has the keyboard — and a text field owns `?` as a character.
    Shortcut {
        keys: "f1",
        label: "This list",
        action: Some(Action::Shortcuts),
    },
];

/// The action a keystroke asks the shell for, if any.
///
/// Matching is by parsed keystroke, not by its spelling: the framework writes `ctrl-o` as
/// `ctrl-O`, and a layout may deliver `?` as Shift and the slash key or as the character
/// itself. Both spellings of that one row mean "this list".
pub fn action_for(keystroke: &Keystroke) -> Option<Action> {
    if keystroke.key == "?" {
        return Some(Action::Shortcuts);
    }
    SHORTCUTS
        .iter()
        .find(|shortcut| matches_keys(shortcut.keys, keystroke))
        .and_then(|shortcut| shortcut.action)
}

/// Whether one row's written keystroke is the one that arrived.
///
/// Comparison is on the *spelling* both sides produce, not on the struct: a keystroke carries
/// the character it would type (`key_char`), which a real press sets and a parsed row does not,
/// and comparing the structs would make every letter key miss.
fn matches_keys(keys: &str, keystroke: &Keystroke) -> bool {
    Keystroke::parse(keys)
        .map(|parsed| parsed.unparse().eq_ignore_ascii_case(&keystroke.unparse()))
        .unwrap_or(false)
}

/// How a keystroke is written for a person: `ctrl-shift-z` is `Ctrl+Shift+Z`.
pub fn display(keys: &str) -> String {
    // The one row whose key is a character rather than a name.
    if keys == "shift-/" {
        return "?".to_owned();
    }
    let mut out = String::new();
    for part in keys.split('-') {
        let word = match part {
            "ctrl" => "Ctrl",
            "shift" => "Shift",
            "alt" => "Alt",
            "escape" => "Esc",
            "delete" => "Del",
            "pageup" => "PgUp",
            "pagedown" => "PgDn",
            "left" => "←",
            "right" => "→",
            "up" => "↑",
            "down" => "↓",
            other => other,
        };
        if !out.is_empty() {
            out.push('+');
        }
        // A single letter is capitalised: `f` reads as a key, not as a word.
        if word.chars().count() == 1 {
            out.push_str(&word.to_uppercase());
        } else {
            out.push_str(word);
        }
    }
    out
}

/// The key a menu row shows for an action, already written for a person.
///
/// The menu and the key handler read the same table, so a menu cannot offer a shortcut that
/// does not work (`File` shows `Ctrl+S` because that is what `action_for` answers).
pub fn keys_for(action: Action) -> Option<&'static str> {
    SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.action == Some(action))
        .map(|shortcut| shortcut.keys)
}

/// A control's tooltip: Qt's own wording for the control, with the shortcut read out of *this*
/// table rather than copied from Qt's string.
///
/// The Qt application hard-codes its hints — `"Orthographic (O)"`, `"Reset view (R)"` — and this
/// application answers `P` for the projection (OD-2, still the owner's call) and has no reset key
/// at all. Taking the key from the table is what keeps a hint from naming a key that does nothing
/// (D88's rule, applied to the hints D95 added).
pub fn hint(label: &str, action: Action) -> String {
    match keys_for(action) {
        Some(keys) => format!("{label} ({})", keys.to_uppercase()),
        None => label.to_owned(),
    }
}

/// The shortcuts window's rows, grouped: a `&'static str` heading and the rows under it.
///
/// Grouping is by what a person is trying to do, in the order the table lists them, because
/// the table's order is the order this draws.
pub fn groups() -> Vec<(&'static str, Vec<&'static Shortcut>)> {
    let mut out: Vec<(&'static str, Vec<&'static Shortcut>)> = Vec::new();
    for shortcut in SHORTCUTS {
        let heading = match shortcut.action {
            Some(Action::Open | Action::SaveProject | Action::SaveGcode | Action::Quit) => "File",
            Some(Action::NewPlate) => "Plate",
            Some(Action::Shortcuts) => "Help",
            Some(Action::ObjectList | Action::ObjectSettings) => "View",
            Some(Action::LayFace | Action::Measure) => "Tools",
            Some(Action::Frame | Action::ResetCamera | Action::Projection | Action::Preview) => {
                "View"
            }
            Some(Action::View(_)) => "View",
            Some(Action::StepLayers(_) | Action::OnBed) => "View",
            Some(
                Action::Undo
                | Action::Redo
                | Action::Duplicate
                | Action::Delete
                | Action::Nudge(..),
            ) => "Edit",
            Some(Action::SelectAll | Action::Escape) => "Select",
            None => "All",
        };
        match out.iter_mut().find(|(existing, _)| *existing == heading) {
            Some((_, rows)) => rows.push(shortcut),
            None => out.push((heading, vec![shortcut])),
        }
    }
    out
}

/// The `?` window's own title, so the button that opens it and the window agree.
/// The camera's gestures, drawn by the same window as the keys (D108).
///
/// A gesture is not a keystroke, so it cannot be dispatched from this table the way a key can —
/// the viewport's own `match` on `MouseButton` is what runs it. The reference's shortcut window
/// lists them anyway (`Viewport.qml`'s `Camera` group: "Left drag", "Right or middle drag",
/// "Wheel"), and a camera nobody can find is the same failure as a key that does nothing.
pub const GESTURES: &[(&str, &str)] = &[
    ("left drag", "Orbit; drag an object to move it"),
    ("right or middle drag", "Pan the camera"),
    ("wheel", "Zoom"),
];

pub const TITLE: &str = "Keyboard shortcuts";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_rows_claim_the_same_key() {
        // Two rows for one key means one of them is a lie about what the key does.
        let mut seen: Vec<&'static str> = Vec::new();
        for shortcut in SHORTCUTS {
            assert!(
                !seen.contains(&shortcut.keys),
                "'{}' is listed twice",
                shortcut.keys
            );
            seen.push(shortcut.keys);
        }
    }

    #[test]
    fn every_row_says_what_it_does_and_who_answers_it() {
        for shortcut in SHORTCUTS {
            assert!(!shortcut.label.trim().is_empty(), "{shortcut:?}");
            let keystroke = Keystroke::parse(shortcut.keys)
                .unwrap_or_else(|_| panic!("'{}' is not a keystroke", shortcut.keys));
            // The table finds every row by the very keystroke it is written with: no row may be
            // a key the lookup cannot produce, which is how a documented key becomes a dead one.
            assert_eq!(action_for(&keystroke), shortcut.action, "{}", shortcut.keys);
        }
    }

    #[test]
    fn the_shell_answers_exactly_the_six_keys_it_claims() {
        let parse = |text: &str| Keystroke::parse(text).expect("a keystroke");
        assert_eq!(action_for(&parse("ctrl-o")), Some(Action::Open));
        assert_eq!(action_for(&parse("ctrl-s")), Some(Action::SaveProject));
        assert_eq!(action_for(&parse("ctrl-e")), Some(Action::SaveGcode));
        assert_eq!(action_for(&parse("ctrl-n")), Some(Action::NewPlate));
        assert_eq!(action_for(&parse("ctrl-q")), Some(Action::Quit));
        assert_eq!(action_for(&parse("shift-/")), Some(Action::Shortcuts));
        assert_eq!(action_for(&parse("?")), Some(Action::Shortcuts));
        // A viewport key is not the shell's business — the shell ignores it — but the table
        // still answers it, because the window that lists it is drawn from the table.
        assert_eq!(action_for(&parse("f")), Some(Action::Frame));
        assert_eq!(action_for(&parse("r")), Some(Action::ResetCamera));
        assert_eq!(action_for(&parse("ctrl-shift-k")), None);
    }

    #[test]
    fn a_menu_row_finds_its_key_in_the_same_table() {
        assert_eq!(keys_for(Action::Open), Some("ctrl-o"));
        assert_eq!(keys_for(Action::SaveProject), Some("ctrl-s"));
        assert_eq!(keys_for(Action::SaveGcode), Some("ctrl-e"));
        assert_eq!(keys_for(Action::NewPlate), Some("ctrl-n"));
        assert_eq!(keys_for(Action::Quit), Some("ctrl-q"));
        // F1 and `?` are the same action; the menu names the one that always works.
        assert_eq!(keys_for(Action::Shortcuts), Some("shift-/"));
    }

    #[test]
    fn a_keystroke_reads_the_way_a_person_writes_it() {
        assert_eq!(display("ctrl-o"), "Ctrl+O");
        assert_eq!(display("ctrl-shift-z"), "Ctrl+Shift+Z");
        assert_eq!(display("escape"), "Esc");
        assert_eq!(display("delete"), "Del");
        assert_eq!(display("pageup"), "PgUp");
        assert_eq!(display("left"), "←");
        assert_eq!(display("shift-/"), "?");
        assert_eq!(display("shift-1"), "Shift+1");
        assert_eq!(display("f"), "F");
        assert_eq!(display("["), "[");
    }

    #[test]
    fn the_two_dispatchers_never_claim_the_same_action() {
        // The shell answers its variants, the viewport answers the rest; a key that both
        // thought was theirs would act twice (D89).
        let shell = [
            Action::Open,
            Action::SaveProject,
            Action::SaveGcode,
            Action::NewPlate,
            Action::Shortcuts,
            Action::ObjectList,
            Action::ObjectSettings,
            Action::LayFace,
            Action::Measure,
            Action::Quit,
        ];
        let viewport = [
            Action::Frame,
            Action::ResetCamera,
            Action::Projection,
            Action::Preview,
            Action::View(1),
            Action::StepLayers(-1),
            Action::OnBed,
            Action::Undo,
            Action::Redo,
            Action::Duplicate,
            Action::Delete,
            Action::Nudge(NudgeAxis::X, 1),
            Action::SelectAll,
            Action::Escape,
        ];
        for action in &shell {
            assert!(!viewport.contains(action), "{action:?} is claimed twice");
        }
        // Every row has one owner or the other, and no row is orphaned.
        for shortcut in SHORTCUTS {
            let action = shortcut.action.expect("every row has an action now");
            let theirs = shell.contains(&action)
                || viewport.iter().any(|other| {
                    // The digits are one variant with seven values, and `StepLayers` two.
                    std::mem::discriminant(other) == std::mem::discriminant(&action)
                });
            assert!(theirs, "{action:?} belongs to nobody");
        }
    }

    #[test]
    fn every_gesture_names_a_button_or_the_wheel() {
        // The rows are documentation, so the test that matters is that they are honest: each one
        // names a control the viewport handles, and none of them is empty.
        for (gesture, label) in GESTURES {
            assert!(!gesture.is_empty() && !label.is_empty(), "an empty row");
            assert!(
                ["left", "right", "middle", "wheel"]
                    .iter()
                    .any(|control| gesture.contains(control)),
                "'{gesture}' names no button"
            );
        }
    }

    #[test]
    fn the_window_draws_every_row_under_a_heading() {
        let grouped = groups();
        let drawn: usize = grouped.iter().map(|(_, rows)| rows.len()).sum();
        assert_eq!(drawn, SHORTCUTS.len(), "a row went missing");
        assert!(
            grouped
                .iter()
                .all(|(heading, rows)| !heading.is_empty() && !rows.is_empty())
        );
        // One section per heading, File first and help last, whatever order the rows are in.
        let headings: Vec<&str> = grouped.iter().map(|(heading, _)| *heading).collect();
        assert_eq!(headings.first().copied(), Some("File"));
        assert_eq!(headings.last().copied(), Some("Help"));
        let mut unique = headings.clone();
        unique.dedup();
        assert_eq!(unique, headings, "a heading is drawn twice: {headings:?}");
    }
}
