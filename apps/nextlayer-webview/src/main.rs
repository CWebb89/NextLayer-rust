// SPDX-License-Identifier: AGPL-3.0-or-later
//! The printer's page, rendered offscreen for the Device screen (D152).
//!
//! Qt puts a QtWebEngine view inside its Device tab. This application draws with GPUI over wgpu,
//! which has no web-view element and no foreign-surface path, so the page is rendered by this
//! helper - a GTK/WebKitGTK offscreen window - and handed over as pixels: the app draws each frame
//! as an image and sends clicks, wheel and text back as commands.
//!
//! It is a separate process on purpose: WebKitGTK wants a GTK main loop, and neither that nor a
//! display backend belongs inside a wgpu application that has to keep drawing at 60 fps.
//!
//! Protocol, line based over a Unix socket the helper listens on: navigate URL, resize W H,
//! click X Y, move X Y, scroll DY, type TEXT, key NAME, quit.
//!
//! Frames: an uncompressed BGRA frame is written to --frame PATH whenever the page paints
//! something new, by writing PATH.tmp and renaming it, so a reader never sees half a frame. The
//! first 16 bytes are width, height and byte count, little endian.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use webkit2gtk::WebViewExt;

/// How often a frame is taken. WebKit paints when it wants to; polling at this rate keeps a
/// scrolling page usable without burning a core (10 fps measured on this machine).
const FRAME_INTERVAL_MS: u64 = 40;

struct Args {
    socket: String,
    frame: String,
    width: i32,
    height: i32,
    url: String,
}

fn parse_args() -> Args {
    let mut parsed = Args {
        socket: String::new(),
        frame: String::new(),
        width: 900,
        height: 1000,
        url: String::from("about:blank"),
    };
    let mut rest = std::env::args().skip(1);
    while let Some(flag) = rest.next() {
        let value = rest.next().unwrap_or_default();
        match flag.as_str() {
            "--socket" => parsed.socket = value,
            "--frame" => parsed.frame = value,
            "--width" => parsed.width = value.parse().unwrap_or(900),
            "--height" => parsed.height = value.parse().unwrap_or(1000),
            "--url" => parsed.url = value,
            _ => {}
        }
    }
    parsed
}

/// One piece of JavaScript that clicks whatever sits at a point.
fn click_script(x: f64, y: f64) -> String {
    format!(
        "(function(){{const e=document.elementFromPoint({x},{y});if(!e)return 0;         e.dispatchEvent(new MouseEvent('mousedown',{{bubbles:true,clientX:{x},clientY:{y}}}));         e.dispatchEvent(new MouseEvent('mouseup',{{bubbles:true,clientX:{x},clientY:{y}}}));         e.click();return 1;}})()"
    )
}

fn move_script(x: f64, y: f64) -> String {
    format!(
        "(function(){{const e=document.elementFromPoint({x},{y});if(e)         e.dispatchEvent(new MouseEvent('mousemove',{{bubbles:true,clientX:{x},clientY:{y}}}));}})()"
    )
}

fn type_script(text: &str) -> String {
    let quoted = serde_json::to_string(text).unwrap_or_else(|_| String::from("\"\""));
    format!(
        "(function(){{const a=document.activeElement;if(!a)return 0;         if('value' in a){{a.value += {quoted};}}         a.dispatchEvent(new InputEvent('input',{{bubbles:true,data:{quoted}}}));return 1;}})()"
    )
}

fn backspace_script() -> String {
    String::from(
        "(function(){const a=document.activeElement;if(!a||!('value' in a))return 0;         a.value=a.value.slice(0,-1);         a.dispatchEvent(new InputEvent('input',{bubbles:true}));return 1;})()",
    )
}

fn key_script(key: &str) -> String {
    format!(
        "(function(){{const a=document.activeElement;if(a)         a.dispatchEvent(new KeyboardEvent('keydown',{{key:{:?},bubbles:true}}));}})()",
        key
    )
}

fn main() {
    // Software GL: the accelerated path wants a surface this process does not have, and it takes
    // the process down when it cannot get one.
    unsafe {
        std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
        std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    }
    let args = parse_args();
    if args.socket.is_empty() || args.frame.is_empty() {
        eprintln!(
            "usage: nextlayer-webview --socket PATH --frame PATH [--width W] [--height H] [--url URL]"
        );
        std::process::exit(2);
    }
    if gtk::init().is_err() {
        eprintln!("nextlayer-webview: no display backend for GTK");
        std::process::exit(1);
    }

    let web = webkit2gtk::WebView::new();
    let window = gtk::OffscreenWindow::new();
    window.add(&web);
    window.set_default_size(args.width, args.height);
    window.show_all();
    web.set_size_request(args.width, args.height);
    web.load_uri(&args.url);

    // Frames: taken on a timer, written only when the pixels differ from the last frame.
    let last: Rc<RefCell<Option<Vec<u8>>>> = Rc::new(RefCell::new(None));
    let web_for_frames = web.clone();
    let frame_path = Rc::new(args.frame.clone());
    gtk::glib::timeout_add_local(Duration::from_millis(FRAME_INTERVAL_MS), move || {
        let web = web_for_frames.clone();
        let path = frame_path.clone();
        let last = last.clone();
        web.snapshot(
            webkit2gtk::SnapshotRegion::Visible,
            webkit2gtk::SnapshotOptions::NONE,
            None::<&gtk::gio::Cancellable>,
            move |surface| {
                let Ok(surface) = surface else { return };
                let Ok(mut image) = cairo::ImageSurface::try_from(surface) else {
                    return;
                };
                let width = image.width() as usize;
                let height = image.height() as usize;
                let stride = image.stride() as usize;
                let Ok(data) = image.data() else { return };
                let mut frame = Vec::with_capacity(width * height * 4);
                for y in 0..height {
                    let row = &data[y * stride..][..width * 4];
                    frame.extend_from_slice(row);
                }
                {
                    let mut last = last.borrow_mut();
                    if last.as_deref() == Some(frame.as_slice()) {
                        return;
                    }
                    *last = Some(frame.clone());
                }
                let temporary = format!("{}.tmp", path.as_str());
                if let Ok(mut file) = std::fs::File::create(&temporary) {
                    let mut header = [0u8; 16];
                    header[0..4].copy_from_slice(&(width as u32).to_le_bytes());
                    header[4..8].copy_from_slice(&(height as u32).to_le_bytes());
                    header[8..12].copy_from_slice(&(frame.len() as u32).to_le_bytes());
                    if file.write_all(&header).is_ok() && file.write_all(&frame).is_ok() {
                        let _ = std::fs::rename(&temporary, path.as_str());
                    }
                }
            },
        );
        gtk::glib::ControlFlow::Continue
    });

    // Commands: one thread reads the socket and posts each line to the GTK loop.
    let socket_path = args.socket.clone();
    let _ = std::fs::remove_file(&socket_path);
    let listener = match UnixListener::bind(&socket_path) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("nextlayer-webview: cannot listen on {socket_path}: {error}");
            std::process::exit(1);
        }
    };
    let (commands, receiver) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            let reader = BufReader::new(stream);
            for line in reader.lines().map_while(Result::ok) {
                if commands.send(line).is_err() {
                    break;
                }
            }
        }
    });

    let web_for_commands = web.clone();
    let window_for_commands = window.clone();
    let frame_for_quit = args.frame.clone();
    gtk::glib::timeout_add_local(Duration::from_millis(16), move || {
        while let Ok(line) = receiver.try_recv() {
            let mut parts = line.splitn(2, ' ');
            let command = parts.next().unwrap_or_default();
            let argument = parts.next().unwrap_or_default().trim();
            let script = match command {
                "navigate" => {
                    web_for_commands.load_uri(argument);
                    continue;
                }
                "resize" => {
                    let mut numbers = argument.split_whitespace();
                    if let (Some(w), Some(h)) = (numbers.next(), numbers.next())
                        && let (Ok(w), Ok(h)) = (w.parse::<i32>(), h.parse::<i32>())
                    {
                        // resize(), not set_default_size(): an offscreen window that is never
                        // shown again keeps its old allocation otherwise, and the page stays at
                        // the size it first loaded at (measured: a resize that changed nothing).
                        window_for_commands.resize(w, h);
                        web_for_commands.set_size_request(w, h);
                        while gtk::events_pending() {
                            gtk::main_iteration_do(false);
                        }
                    }
                    continue;
                }
                "click" => {
                    let mut numbers = argument.split_whitespace();
                    match (numbers.next(), numbers.next()) {
                        (Some(x), Some(y)) => match (x.parse::<f64>(), y.parse::<f64>()) {
                            (Ok(x), Ok(y)) => click_script(x, y),
                            _ => continue,
                        },
                        _ => continue,
                    }
                }
                "move" => {
                    let mut numbers = argument.split_whitespace();
                    match (numbers.next(), numbers.next()) {
                        (Some(x), Some(y)) => match (x.parse::<f64>(), y.parse::<f64>()) {
                            (Ok(x), Ok(y)) => move_script(x, y),
                            _ => continue,
                        },
                        _ => continue,
                    }
                }
                "scroll" => {
                    let Ok(delta) = argument.parse::<f64>() else {
                        continue;
                    };
                    format!(
                        "window.scrollBy(0, {delta}); document.documentElement.scrollTop += {delta};"
                    )
                }
                "type" => type_script(argument),
                "key" => match argument {
                    "Backspace" => backspace_script(),
                    "Enter" | "Escape" | "Tab" | "ArrowUp" | "ArrowDown" | "ArrowLeft"
                    | "ArrowRight" => key_script(argument),
                    _ => continue,
                },
                "quit" => {
                    let _ = std::fs::remove_file(&frame_for_quit);
                    gtk::main_quit();
                    return gtk::glib::ControlFlow::Break;
                }
                _ => continue,
            };
            web_for_commands.run_javascript(&script, None::<&gtk::gio::Cancellable>, |_| {});
        }
        gtk::glib::ControlFlow::Continue
    });

    gtk::main();
}
