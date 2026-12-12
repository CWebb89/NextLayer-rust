// SPDX-License-Identifier: AGPL-3.0-or-later
//! NextLayer-Rust — a standalone Rust desktop slicer.
//!
//! Stages 1–4B: the application shell, a wgpu viewport, a real model loaded through
//! HFW's mesh importer, selection, a translate gizmo, numeric transform fields and
//! undo. No slicing yet.
//!
//! Usage:
//! `nextlayer-desktop [--slice] [--settings] [--control SOCKET] [--save-gcode FILE]
//! [--save-project FILE] [file]`
//!
//! A `.3mf` is read as a project first and as a mesh if that fails, so one command
//! line opens either.

mod about;
mod app;
mod brand;
mod chrome_atlas;
mod control;
mod controls;
mod floating;
mod icons;
mod keymap;
mod model;
mod name_prompt;
mod page;
mod picker;
mod preset_card;
mod preview;
mod printer;
mod recents;
mod settings_page;
mod shell;
mod slice_panel;
mod text_dialog;
mod text_field;
mod theme;
mod tooltip;
mod transform_panel;
mod viewport_view;
// The WebKit frame bridge (D152). With `cef` on it is not constructed — Chromium renders the page
// instead — but it stays compiled, because it is what a build without the CEF distribution runs.
#[cfg_attr(feature = "cef", allow(dead_code))]
mod webview;

use std::path::PathBuf;

use gpui::{App, QuitMode};

fn main() {
    // FIRST, before anything else reads argv or opens a window. Chromium runs its renderer, GPU and
    // utility processes by re-executing this same binary with --type=...; if that re-executed copy
    // gets any further than this line it starts a second application (the mistake D153 paid for in
    // the WebKit path). Without the cef feature this is not compiled at all.
    #[cfg(feature = "cef")]
    if let Some(code) = nextlayer_page::run_as_helper() {
        std::process::exit(code);
    }

    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!(
            "usage: nextlayer-desktop [--slice] [--settings] [--control SOCKET] \
             [--set NAME=VALUE] [--save-gcode FILE] [--save-project FILE] [file]"
        );
        println!("  --slice              slice as soon as the file is open");
        println!("  --settings           open with the settings page showing");
        println!("  --set NAME=VALUE     change one setting, as the settings page does");
        println!("  --control SOCKET     listen for text commands on a Unix socket");
        println!(
            "  --wayland            run as a native Wayland client; measured 4x the CPU while a
                       page is painting (D159)"
        );
        println!("  --save-gcode FILE    write the G-code there when the slice finishes");
        println!("  --save-project FILE  write the plate as a project when the slice finishes");
        return;
    }
    // Which display server the window asks for. Wayland is the default; X11 is here because a
    // native Wayland client cannot host another client's surface, and the printer's page was a
    // WebKit window that had to live inside ours (the Device screen).
    // X11 stays the default, no longer for the reason D153 gave. Measured on this machine, with a
    // Device page painting 9 frames a second: **9.8 %** of one core on X11, **38.6 %** on
    // Wayland — same page, same rate, same window, and both backends idle under 1 % with the page
    // closed. The cost is in presenting a 6.7 MB frame that keeps changing, on GPUI's Wayland path,
    // so the slower backend is not made the default until that is understood (D159). A page
    // rendered into our own buffer needs no surface, so X11 is not *required* any more — it is
    // simply cheaper here today, where D153 needed it.
    let x11_backend = !arguments.iter().any(|argument| argument == "--wayland");
    let slice_on_start = arguments.iter().any(|argument| argument == "--slice");
    let settings_on_start = arguments.iter().any(|argument| argument == "--settings");
    // `--flag VALUE` pairs, then whatever is left is the file to open.
    let value_of = |flag: &str| -> Option<PathBuf> {
        let index = arguments.iter().position(|argument| argument == flag)?;
        arguments.get(index + 1).cloned()
    };
    // `--set name=value`, repeatable: the settings page's own path, from the terminal.
    let mut overrides: Vec<(String, String)> = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        if arguments[index].to_string_lossy() == "--set"
            && let Some(pair) = arguments.get(index + 1)
        {
            let text = pair.to_string_lossy().to_string();
            match text.split_once('=') {
                Some((name, value)) if !name.is_empty() => {
                    overrides.push((name.to_owned(), value.to_owned()));
                }
                _ => eprintln!("nextlayer: --set wants name=value, not '{text}'"),
            }
        }
        index += 1;
    }
    let control =
        value_of("--control").and_then(|path| match control::ControlServer::start(&path) {
            Ok(server) => {
                eprintln!("nextlayer: control on {}", server.path().display());
                Some(server)
            }
            Err(reason) => {
                eprintln!("nextlayer: {reason}");
                None
            }
        });
    let save_gcode = value_of("--save-gcode");
    let save_project = value_of("--save-project");
    let mut model = arguments
        .iter()
        .enumerate()
        .filter(|(index, argument)| {
            !argument.to_string_lossy().starts_with('-')
                && arguments.get(index.wrapping_sub(1)).is_none_or(|previous| {
                    previous != "--save-gcode"
                        && previous != "--save-project"
                        && previous != "--set"
                        && previous != "--control"
                })
        })
        .map(|(_, argument)| argument.clone())
        .next();

    if x11_backend {
        // The X11 backend takes the scale from the X resources, and this machine's answer is 2
        // while the monitor is 1: the window then draws at half its size (measured: 1902 px of
        // content in a 948 px window). A HiDPI X11 setup sets this itself.
        if std::env::var_os("GPUI_X11_SCALE_FACTOR").is_none() {
            unsafe { std::env::set_var("GPUI_X11_SCALE_FACTOR", "1") };
        }
    }
    let platform = if x11_backend {
        gpui_platform::linux(gpui::WindowingModes::X11)
    } else {
        gpui_platform::application()
    };
    platform
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            // Which engine draws the Device screen's page. Said out loud because the two look the
            // same until something is missing: a build without the feature silently keeps the
            // WebKit bridge, and a person comparing captures deserves to know which one they got.
            eprintln!("nextlayer: page engine {}", page_engine());
            // The look is a global so every panel reads the same tokens without a chain
            // of parameters; the header's selector replaces it at run time.
            let theme = theme::Theme::load();
            eprintln!("nextlayer: theme {}", theme.scheme.label());
            if !brand::available() {
                eprintln!(
                    "nextlayer: the embedded product mark did not decode; the header has none"
                );
            }
            if !icons::available() {
                eprintln!(
                    "nextlayer: '{}' is not installed; the tool icons will draw as words",
                    icons::ICON_FAMILY
                );
            }
            cx.set_global(theme);
            app::open_main_window(
                cx,
                app::Launch {
                    model: model.take(),
                    slice_on_start,
                    settings_on_start,
                    control,
                    overrides,
                    save_gcode,
                    save_project,
                },
            );
            cx.activate(true);
        });
}

/// Which engine this build gives the Device screen, in one sentence.
fn page_engine() -> &'static str {
    #[cfg(feature = "cef")]
    {
        "chromium (CEF, drawn into this window)"
    }
    #[cfg(not(feature = "cef"))]
    {
        "the webkit frame bridge (built without --features cef)"
    }
}
