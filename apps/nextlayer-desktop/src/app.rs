// SPDX-License-Identifier: AGPL-3.0-or-later
//! Window creation and the root view wiring.

use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use std::path::PathBuf;

use crate::shell::Shell;

/// Wayland app id and X11 WM_CLASS. Hyprland window rules match on this.
pub const APP_ID: &str = "nextlayer-rust";

/// What a launch asks for, as one value: the window takes six of these and positional
/// arguments at that count are read wrong sooner or later.
#[derive(Default)]
pub struct Launch {
    pub model: Option<PathBuf>,
    pub slice_on_start: bool,
    pub settings_on_start: bool,
    pub control: Option<crate::control::ControlServer>,
    pub overrides: Vec<(String, String)>,
    pub save_gcode: Option<PathBuf>,
    pub save_project: Option<PathBuf>,
}

/// Centred 1280x800 window holding the application shell.
pub fn open_main_window(cx: &mut App, launch: Launch) -> gpui::WindowHandle<Shell> {
    let Launch {
        model,
        slice_on_start,
        settings_on_start,
        control,
        overrides,
        save_gcode,
        save_project,
    } = launch;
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

    let shell = cx
        .open_window(options, |_window, cx| {
            cx.new(|cx| {
                Shell::new(cx, model, slice_on_start)
                    .with_settings_open(settings_on_start)
                    .with_control(control)
                    .with_overrides(overrides)
                    .with_auto_saves(save_gcode, save_project)
            })
        })
        .expect("failed to open the main window");
    // The X11 window id, if this is an X11 window: the printer's page is reparented into it
    // rather than delivered as frames (D153). Read once, here, while the window is in hand.
    let x11 = shell
        .update(cx, |_shell, window, _cx| crate::webview::x11_window(window))
        .ok()
        .flatten();
    eprintln!("nextlayer: x11 window {x11:?}");
    let _ = shell.update(cx, |shell, _window, cx| {
        shell.set_window_x11(x11);
        cx.notify();
    });
    shell
}
