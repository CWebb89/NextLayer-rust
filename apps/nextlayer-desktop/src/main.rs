//! NextLayer-Rust — a standalone Rust desktop slicer.
//!
//! Stages 1–4B: the application shell, a wgpu viewport, a real model loaded through
//! HFW's mesh importer, selection, a translate gizmo, numeric transform fields and
//! undo. No slicing yet.
//!
//! Usage: `nextlayer-desktop [--slice] [model.stl|.3mf|.obj | project.3mf]`
//!
//! A `.3mf` is read as a project first and as a mesh if that fails, so one command
//! line opens either.

mod app;
mod model;
mod picker;
mod preview;
mod shell;
mod slice_panel;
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
        println!("usage: nextlayer-desktop [--slice] [model.stl|.3mf|.obj | project.3mf]");
        println!("  --slice  slice as soon as the file is open, instead of waiting for the button");
        return;
    }
    let slice_on_start = arguments.iter().any(|argument| argument == "--slice");
    let mut model = arguments
        .iter()
        .find(|argument| !argument.to_string_lossy().starts_with('-'))
        .cloned();

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            app::open_main_window(cx, model.take(), slice_on_start);
            cx.activate(true);
        });
}
