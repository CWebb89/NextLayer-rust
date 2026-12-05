//! NextLayer-Rust — a standalone Rust desktop slicer.
//!
//! Stages 1–4B: the application shell, a wgpu viewport, a real model loaded through
//! HFW's mesh importer, selection, a translate gizmo, numeric transform fields and
//! undo. No slicing yet.
//!
//! Usage: `nextlayer-desktop [model.stl|.3mf|.obj | project.3mf]`
//!
//! A `.3mf` is read as a project first and as a mesh if that fails, so one command
//! line opens either.

mod app;
mod model;
mod preview;
mod shell;
mod slice_panel;
mod transform_panel;
mod viewport_view;

use std::path::PathBuf;

use gpui::{App, QuitMode};

fn main() {
    let mut model = std::env::args_os().skip(1).map(PathBuf::from).next();
    if let Some(path) = model.as_ref()
        && (path == "--help" || path == "-h")
    {
        println!("usage: nextlayer-desktop [model.stl|.3mf|.obj | project.3mf]");
        return;
    }

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            app::open_main_window(cx, model.take());
            cx.activate(true);
        });
}
