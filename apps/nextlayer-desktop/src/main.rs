//! NextLayer-Rust — a standalone Rust desktop slicer.
//!
//! Stages 1–4B: the application shell, a wgpu viewport, a real model loaded through
//! HFW's mesh importer, selection, a translate gizmo, numeric transform fields and
//! undo. No slicing yet.
//!
//! Usage:
//! `nextlayer-desktop [--slice] [--save-gcode FILE] [--save-project FILE] [file]`
//!
//! A `.3mf` is read as a project first and as a mesh if that fails, so one command
//! line opens either.

mod app;
mod model;
mod picker;
mod preview;
mod shell;
mod slice_panel;
mod theme;
mod transform_panel;
mod viewport_view;

use std::path::PathBuf;

use gpui::{App, QuitMode};

fn main() {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!(
            "usage: nextlayer-desktop [--slice] [--save-gcode FILE] [--save-project FILE] [file]"
        );
        println!("  --slice              slice as soon as the file is open");
        println!("  --save-gcode FILE    write the G-code there when the slice finishes");
        println!("  --save-project FILE  write the plate as a project when the slice finishes");
        return;
    }
    let slice_on_start = arguments.iter().any(|argument| argument == "--slice");
    // `--flag VALUE` pairs, then whatever is left is the file to open.
    let value_of = |flag: &str| -> Option<PathBuf> {
        let index = arguments.iter().position(|argument| argument == flag)?;
        arguments.get(index + 1).cloned()
    };
    let save_gcode = value_of("--save-gcode");
    let save_project = value_of("--save-project");
    let mut model = arguments
        .iter()
        .enumerate()
        .filter(|(index, argument)| {
            !argument.to_string_lossy().starts_with('-')
                && arguments.get(index.wrapping_sub(1)).is_none_or(|previous| {
                    previous != "--save-gcode" && previous != "--save-project"
                })
                && *index != 0
        })
        .map(|(_, argument)| argument.clone())
        .next();

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            // The look is a global so every panel reads the same tokens without a chain
            // of parameters; the header's selector replaces it at run time.
            let theme = theme::Theme::load();
            eprintln!("nextlayer: theme {}", theme.scheme.label());
            cx.set_global(theme);
            app::open_main_window(cx, model.take(), slice_on_start, save_gcode, save_project);
            cx.activate(true);
        });
}
