//! Window creation and the root view wiring.

use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use std::path::PathBuf;

use crate::shell::Shell;

/// Wayland app id and X11 WM_CLASS. Hyprland window rules match on this.
pub const APP_ID: &str = "nextlayer-rust";

/// Centred 1280x800 window holding the application shell.
pub fn open_main_window(
    cx: &mut App,
    model: Option<PathBuf>,
    slice_on_start: bool,
    settings_on_start: bool,
    overrides: Vec<(String, String)>,
    save_gcode: Option<PathBuf>,
    save_project: Option<PathBuf>,
) -> gpui::WindowHandle<Shell> {
    let options = WindowOptions::new()
        // The Wayland app id / X11 WM_CLASS: what compositor rules match on.
        .app_id(Some(APP_ID.to_owned()))
        .titlebar(Some(TitlebarOptions {
            title: Some("NextLayer-Rust".into()),
            ..Default::default()
        }))
        .window_bounds(Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.0), px(800.0)),
            cx,
        ))));

    cx.open_window(options, |_window, cx| {
        cx.new(|cx| {
            Shell::new(cx, model, slice_on_start)
                .with_settings_open(settings_on_start)
                .with_overrides(overrides)
                .with_auto_saves(save_gcode, save_project)
        })
    })
    .expect("failed to open the main window")
}
