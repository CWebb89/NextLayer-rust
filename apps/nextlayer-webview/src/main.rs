// SPDX-License-Identifier: AGPL-3.0-or-later
//! The printer's page for the Device screen (D152, D153).
//!
//! Two ways to put a web page inside a window that is not GTK:
//!
//! - **embedded** (--embed WINDOW --left X --top Y): on X11 the GTK window holding the WebView
//!   is reparented into the application's own window. WebKit then paints straight onto those
//!   pixels and takes pointer and key input from the X server like any other widget: no frames
//!   to copy, no input to synthesise. This is the mode the application uses when it runs on the
//!   X11 backend, and it is the same arrangement a QtWebEngine view has inside the Qt
//!   application.
//! - **offscreen** (--frame PATH): a GTK offscreen window, snapshotted to a frame file, with
//!   pointer, wheel and key input sent back over a socket. This is the fallback for a Wayland
//!   client, which cannot host another client's surface - nothing on Wayland can, and that is a
//!   property of the protocol rather than of this program.
//!
//! Frames, in offscreen mode: uncompressed BGRA written to PATH.tmp and renamed, so a reader
//! never sees half a frame; the first 16 bytes are width, height and byte count, little endian.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use webkit2gtk::WebViewExt;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::ConnectionExt as _;

/// How often a frame is taken in offscreen mode. WebKit paints when it wants to; polling at this
/// rate keeps a scrolling page usable without burning a core (10 fps measured on this machine).
const FRAME_INTERVAL_MS: u64 = 40;

struct Args {
    socket: String,
    frame: String,
    width: i32,
    height: i32,
    url: String,
    /// The application's own X11 window, and where in it the page belongs.
    embed: Option<u32>,
    left: i32,
    top: i32,
}

fn parse_args() -> Args {
    let mut parsed = Args {
        socket: String::new(),
        frame: String::new(),
        width: 1024,
        height: 640,
        url: String::from("about:blank"),
        embed: None,
        left: 0,
        top: 0,
    };
    let mut rest = std::env::args().skip(1);
    while let Some(flag) = rest.next() {
        let value = rest.next().unwrap_or_default();
        match flag.as_str() {
            "--socket" => parsed.socket = value,
            "--frame" => parsed.frame = value,
            "--width" => parsed.width = value.parse().unwrap_or(1024),
            "--height" => parsed.height = value.parse().unwrap_or(640),
            "--url" => parsed.url = value,
            "--embed" => parsed.embed = value.parse().ok(),
            "--left" => parsed.left = value.parse().unwrap_or(0),
            "--top" => parsed.top = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    parsed
}

/// A millisecond clock for events, monotonic, as GDK fills it in: two events with the same stamp
/// are one gesture to WebKit, so a press and its release have to differ in time.
fn event_time() -> u32 {
    (gtk::glib::monotonic_time() / 1000) as u32
}

/// The device the seat owns: an event without one is an event WebKit cannot attribute to a
/// mouse, and it ignores it (measured: a press and release with no device changed a button's
/// hover shade and nothing else).
fn seat_pointer() -> Option<gtk::gdk::Device> {
    gtk::gdk::Display::default()?.default_seat()?.pointer()
}

/// Hands one event to GTK's dispatcher.
///
/// `gtk_main_do_event`, not `gtk_widget_event`: the former goes through GTK's own machinery -
/// grabs, the toplevel's key routing, the focused widget - which is the path WebKit's own test
/// harness and its WebDriver use. `gtk_widget_event` delivers to one widget directly and skips
/// all of that, so a press arrives but the click that needs a grab does not.
fn deliver(event: *mut gtk::gdk::ffi::GdkEvent) {
    unsafe { gtk::ffi::gtk_main_do_event(event) }
}

/// A pointer move, which WebKit hit-tests a press against: a press with no position behind it
/// lands nowhere.
fn motion(widget: &webkit2gtk::WebView, x: f64, y: f64) {
    let Some(gdk_window) = widget.window() else {
        return;
    };
    use gtk::glib::translate::ToGlibPtr;
    unsafe {
        let mut event: gtk::gdk::ffi::GdkEventMotion = std::mem::zeroed();
        event.type_ = gtk::gdk::ffi::GDK_MOTION_NOTIFY;
        event.window = gdk_window.to_glib_none().0;
        event.send_event = 1;
        event.time = event_time();
        event.x = x;
        event.y = y;
        event.x_root = x;
        event.y_root = y;
        if let Some(device) = seat_pointer() {
            event.device = device.to_glib_none().0;
        }
        deliver(&mut event as *mut _ as *mut gtk::gdk::ffi::GdkEvent);
    }
}

/// A pointer button, delivered the way GTK delivers one.
///
/// A MouseEvent dispatched from page script is untrusted, and a button whose handler turns the
/// page green proves it: from script the page stayed grey (measured). A real GdkEventButton, sent
/// through GTK's dispatcher, reaches WebKit's input vfunc and the DOM event is trusted.
fn pointer(widget: &webkit2gtk::WebView, x: f64, y: f64, press: bool) {
    let Some(gdk_window) = widget.window() else {
        return;
    };
    use gtk::glib::translate::ToGlibPtr;
    unsafe {
        let mut event: gtk::gdk::ffi::GdkEventButton = std::mem::zeroed();
        event.type_ = if press {
            gtk::gdk::ffi::GDK_BUTTON_PRESS
        } else {
            gtk::gdk::ffi::GDK_BUTTON_RELEASE
        };
        event.window = gdk_window.to_glib_none().0;
        event.send_event = 1;
        event.time = event_time();
        event.x = x;
        event.y = y;
        event.x_root = x;
        event.y_root = y;
        event.button = 1;
        event.state = if press {
            0
        } else {
            gtk::gdk::ffi::GDK_BUTTON1_MASK
        };
        if let Some(device) = seat_pointer() {
            event.device = device.to_glib_none().0;
        }
        deliver(&mut event as *mut _ as *mut gtk::gdk::ffi::GdkEvent);
    }
}

/// A wheel notch, as GTK would deliver it: WebKit scrolls the element under the pointer, which is
/// what a page with its own scroll containers needs.
fn wheel(widget: &webkit2gtk::WebView, x: f64, y: f64, down: bool) {
    let Some(gdk_window) = widget.window() else {
        return;
    };
    use gtk::glib::translate::ToGlibPtr;
    unsafe {
        let mut event: gtk::gdk::ffi::GdkEventScroll = std::mem::zeroed();
        event.type_ = gtk::gdk::ffi::GDK_SCROLL;
        event.window = gdk_window.to_glib_none().0;
        event.send_event = 1;
        event.time = event_time();
        event.x = x;
        event.y = y;
        event.x_root = x;
        event.y_root = y;
        event.direction = if down {
            gtk::gdk::ffi::GDK_SCROLL_DOWN
        } else {
            gtk::gdk::ffi::GDK_SCROLL_UP
        };
        deliver(&mut event as *mut _ as *mut gtk::gdk::ffi::GdkEvent);
    }
}

/// A key press and its release, for one key symbol.
fn key_event(widget: &webkit2gtk::WebView, key: gtk::gdk::keys::Key, press: bool) {
    let Some(gdk_window) = widget.window() else {
        return;
    };
    use gtk::glib::translate::ToGlibPtr;
    unsafe {
        let mut event: gtk::gdk::ffi::GdkEventKey = std::mem::zeroed();
        event.type_ = if press {
            gtk::gdk::ffi::GDK_KEY_PRESS
        } else {
            gtk::gdk::ffi::GDK_KEY_RELEASE
        };
        event.window = gdk_window.to_glib_none().0;
        event.send_event = 1;
        event.time = event_time();
        event.keyval = *key;
        deliver(&mut event as *mut _ as *mut gtk::gdk::ffi::GdkEvent);
    }
}

/// A key by the name the application uses for it: one character, or a named key.
fn named_key(name: &str) -> Option<gtk::gdk::keys::Key> {
    let named = [
        ("Backspace", "BackSpace"),
        ("Enter", "Return"),
        ("Escape", "Escape"),
        ("Tab", "Tab"),
        ("ArrowUp", "Up"),
        ("ArrowDown", "Down"),
        ("ArrowLeft", "Left"),
        ("ArrowRight", "Right"),
    ];
    if let Some((_, keyval)) = named.iter().find(|(label, _)| *label == name) {
        return Some(gtk::gdk::keys::Key::from_name(keyval));
    }
    let mut characters = name.chars();
    let character = characters.next()?;
    if characters.next().is_some() {
        return None;
    }
    Some(gtk::gdk::keys::Key::from_unicode(character))
}

/// The middle of the page: where a wheel notch goes when the caller names no point.
fn page_centre(widget: &webkit2gtk::WebView) -> (f64, f64) {
    (
        f64::from(widget.allocated_width()) / 2.0,
        f64::from(widget.allocated_height()) / 2.0,
    )
}

fn main() {
    // Software GL: the accelerated path wants a surface this process does not have, and it takes
    // the process down when it cannot get one.
    unsafe {
        std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
        std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
    }
    // Leave when the application leaves, however it leaves: a page left running is a WebKit
    // process tree with a printer's dashboard in it, and nothing on screen to explain it.
    unsafe {
        libc::prctl(
            libc::PR_SET_PDEATHSIG,
            libc::SIGTERM as libc::c_ulong,
            0,
            0,
            0,
        );
    }
    let args = parse_args();
    if args.socket.is_empty() {
        eprintln!("usage: nextlayer-webview --socket PATH --url URL [--embed WINDOW]");
        eprintln!("       nextlayer-webview --socket PATH --frame PATH [--width W] [--height H]");
        std::process::exit(2);
    }
    // Embedding is X11 by definition, so this process must be an X11 client even when the
    // session it was started in is Wayland (XWayland serves it).
    if args.embed.is_some() {
        unsafe { std::env::set_var("GDK_BACKEND", "x11") };
    }
    if gtk::init().is_err() {
        eprintln!("nextlayer-webview: no display backend for GTK");
        std::process::exit(1);
    }

    let web = webkit2gtk::WebView::new();
    let window: gtk::Window = match args.embed {
        Some(embed) => {
            let window = gtk::Window::new(gtk::WindowType::Toplevel);
            window.set_decorated(false);
            window.set_default_size(args.width, args.height);
            window.add(&web);
            // Realized but never mapped as a toplevel: a window that has been shown once comes
            // back as its own window when it is reparented (measured: it landed beside the
            // application instead of inside it).
            window.realize();
            // Override-redirect before it is mapped: a managed toplevel is adopted by the X
            // window manager and comes back as its own window, beside the application rather
            // than inside it (measured: Hyprland listed the page as a second window).
            if let Some(gdk_window) = window.window() {
                gdk_window.set_override_redirect(true);
                // Opaque: a child window with no opaque region is composited as translucent
                // (measured: the application's own panel showed through the page).
                let region = cairo::Region::create_rectangle(&cairo::RectangleInt::new(
                    0,
                    0,
                    gdk_window.width(),
                    gdk_window.height(),
                ));
                gdk_window.set_opaque_region(Some(&region));
            }
            pump();
            embed_in(&window, embed, &args);
            window.show_all();
            // GTK runs its own layout pass after a reparented window is shown, and that pass puts
            // the window back at its origin (measured). Placing it from a later loop pass is what
            // holds, so the page sits in the panel instead of over the application's header.
            place_later(
                window.clone().upcast::<gtk::Widget>(),
                args.left,
                args.top,
                args.width,
                args.height,
            );
            window
        }
        None => {
            let window = gtk::OffscreenWindow::new();
            window.add(&web);
            window.set_default_size(args.width, args.height);
            window.show_all();
            web.set_size_request(args.width, args.height);
            window.upcast::<gtk::Window>()
        }
    };

    // WebKit's load failures reach the application as a sidecar file beside the page's own
    // address file, and the engine's error page is suppressed: the screen draws its own
    // `cloud_off` panel over the page rectangle instead (D211). While the load has failed the
    // GTK window is unmapped, so the application's panel is what shows through.
    {
        let error_path = format!("{}.error", args.frame);
        let _ = std::fs::remove_file(&error_path);
        let failed_window = window.clone();
        let failed_path = error_path.clone();
        web.connect_load_failed(move |_web, _event, _uri, error| {
            let _ = std::fs::write(&failed_path, error.message());
            failed_window.hide();
            true
        });
        let changed_window = window.clone();
        let changed_path = error_path;
        let embed = args.embed.is_some();
        let (left, top, width, height) = (args.left, args.top, args.width, args.height);
        web.connect_load_changed(move |_web, event| {
            if event == webkit2gtk::LoadEvent::Started {
                let _ = std::fs::remove_file(&changed_path);
                if !changed_window.is_visible() {
                    changed_window.show_all();
                    if embed {
                        place_later(
                            changed_window.clone().upcast::<gtk::Widget>(),
                            left,
                            top,
                            width,
                            height,
                        );
                    }
                }
            }
        });
    }
    write_url(&web, &args);
    if args.embed.is_none() {
        write_frames(&web, &args);
    }
    web.load_uri(&args.url);
    serve_commands(&web, &window, &args);
    gtk::main();
}
/// Every event GTK has queued, now. An offscreen or reparented window takes a resize only on a
/// loop pass (measured: without this, a resize leaves the page at the size it first loaded at).
fn pump() {
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
}

/// Reparents the GTK window into the application's window, at the place the screen draws it.
fn embed_in(window: &gtk::Window, embed: u32, args: &Args) {
    let Some(child) = x11_window_id(window.upcast_ref::<gtk::Widget>()) else {
        eprintln!("nextlayer-webview: the window has no X11 counterpart");
        return;
    };
    let Ok((connection, _screen)) = x11rb::connect(None) else {
        eprintln!("nextlayer-webview: cannot reach the X server to embed the page");
        return;
    };
    let place = x11rb::protocol::xproto::ConfigureWindowAux::new()
        .width(args.width as u32)
        .height(args.height as u32);
    let _ = connection.reparent_window(child, embed, args.left as i16, args.top as i16);
    let _ = connection.configure_window(child, &place);
    let _ = connection.map_window(child);
    let _ = connection.flush();
}

unsafe extern "C" {
    /// GDK's X11 half, compiled into the libgdk-3 this process already links: the window id is
    /// the one number the reparenting needs, and the binding crate does not export it.
    fn gdk_x11_window_get_xid(window: *mut gtk::gdk::ffi::GdkWindow) -> u32;
}

/// The X window id of a GTK widget's window.
fn x11_window_id(window: &gtk::Widget) -> Option<u32> {
    use gtk::glib::translate::ToGlibPtr;
    let gdk_window = window.window()?;
    Some(unsafe { gdk_x11_window_get_xid(gdk_window.to_glib_none().0) })
}

/// Where the view is, for the application and for anyone driving it: a click that navigates is
/// proved by this file changing, not by a photograph that may not have repainted.
fn write_url(web: &webkit2gtk::WebView, args: &Args) {
    if args.frame.is_empty() {
        return;
    }
    let web = web.clone();
    let path = Rc::new(format!("{}.url", args.frame));
    let last: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
    gtk::glib::timeout_add_local(Duration::from_millis(500), move || {
        let uri = web.uri().unwrap_or_default().to_string();
        if *last.borrow() != uri {
            *last.borrow_mut() = uri.clone();
            let _ = std::fs::write(path.as_str(), uri);
        }
        gtk::glib::ControlFlow::Continue
    });
}

/// Frames: taken on a timer in offscreen mode, written only when the pixels differ.
fn write_frames(web: &webkit2gtk::WebView, args: &Args) {
    let web = web.clone();
    let path = Rc::new(args.frame.clone());
    let last: Rc<RefCell<Option<Vec<u8>>>> = Rc::new(RefCell::new(None));
    gtk::glib::timeout_add_local(Duration::from_millis(FRAME_INTERVAL_MS), move || {
        let web = web.clone();
        let path = path.clone();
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
                    frame.extend_from_slice(&data[y * stride..][..width * 4]);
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
}

/// The command loop: one thread reads the socket, the GTK loop runs what it read.
fn serve_commands(web: &webkit2gtk::WebView, window: &gtk::Window, args: &Args) {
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

    let web = web.clone();
    let window = window.clone();
    let frame = args.frame.clone();
    let embedded = args.embed.is_some();
    gtk::glib::timeout_add_local(Duration::from_millis(16), move || {
        while let Ok(line) = receiver.try_recv() {
            let mut parts = line.splitn(2, ' ');
            let command = parts.next().unwrap_or_default();
            let argument = parts.next().unwrap_or_default().trim();
            match command {
                "navigate" => web.load_uri(argument),
                "place" => {
                    // place LEFT TOP WIDTH HEIGHT: where in the application's window the page
                    // belongs. Sent whenever the panel moves or the window is resized.
                    let numbers: Vec<i32> = argument
                        .split_whitespace()
                        .filter_map(|number| number.parse().ok())
                        .collect();
                    if let [left, top, width, height] = numbers.as_slice() {
                        place_embedded(
                            window.upcast_ref::<gtk::Widget>(),
                            *left,
                            *top,
                            *width,
                            *height,
                        );
                    }
                }
                "resize" => {
                    let numbers: Vec<i32> = argument
                        .split_whitespace()
                        .filter_map(|number| number.parse().ok())
                        .collect();
                    if let [width, height] = numbers.as_slice() {
                        if embedded {
                            // A reparented window is sized by the X server, not by GTK.
                            size_embedded(window.upcast_ref::<gtk::Widget>(), *width, *height);
                        } else {
                            window.resize(*width, *height);
                            web.set_size_request(*width, *height);
                            window.queue_resize();
                            pump();
                        }
                    }
                }
                "type" => {
                    for character in argument.chars() {
                        let key = gtk::gdk::keys::Key::from_unicode(character);
                        if key == gtk::gdk::keys::Key::from_name("VoidSymbol") {
                            continue;
                        }
                        key_event(&web, key, true);
                        key_event(&web, key, false);
                    }
                }
                "key" => {
                    if let Some(key) = named_key(argument) {
                        key_event(&web, key, true);
                        key_event(&web, key, false);
                    }
                }
                "click" => {
                    let numbers: Vec<f64> = argument
                        .split_whitespace()
                        .filter_map(|number| number.parse().ok())
                        .collect();
                    if let [x, y] = numbers.as_slice() {
                        web.grab_focus();
                        motion(&web, *x, *y);
                        pointer(&web, *x, *y, true);
                        // The release is a separate pass: WebKit decides a click happened
                        // between the two, and two events inside one callback are one gesture
                        // with no click in it.
                        let web = web.clone();
                        let (x, y) = (*x, *y);
                        gtk::glib::timeout_add_local_once(Duration::from_millis(30), move || {
                            pointer(&web, x, y, false)
                        });
                    }
                }
                "scroll" => {
                    let Ok(delta) = argument.parse::<f64>() else {
                        continue;
                    };
                    let (x, y) = page_centre(&web);
                    let notches = (delta / 40.0).round().clamp(-10.0, 10.0);
                    for _ in 0..notches.abs() as usize {
                        wheel(&web, x, y, notches > 0.0);
                    }
                }
                "quit" => {
                    if !frame.is_empty() {
                        let _ = std::fs::remove_file(&frame);
                    }
                    gtk::main_quit();
                    return gtk::glib::ControlFlow::Break;
                }
                _ => {}
            }
        }
        gtk::glib::ControlFlow::Continue
    });
}

/// Sizes the reparented page, keeping its corner.
fn size_embedded(window: &gtk::Widget, width: i32, height: i32) {
    let Some(child) = x11_window_id(window) else {
        return;
    };
    let Ok((connection, _screen)) = x11rb::connect(None) else {
        return;
    };
    let size = x11rb::protocol::xproto::ConfigureWindowAux::new()
        .width(width.max(1) as u32)
        .height(height.max(1) as u32);
    let _ = connection.configure_window(child, &size);
    let _ = connection.flush();
}

/// Places the page once GTK has finished with it.
fn place_later(window: gtk::Widget, left: i32, top: i32, width: i32, height: i32) {
    gtk::glib::timeout_add_local_once(Duration::from_millis(60), move || {
        place_embedded(&window, left, top, width, height);
    });
}

/// Places the reparented page: the panel moved, or changed size.
fn place_embedded(window: &gtk::Widget, left: i32, top: i32, width: i32, height: i32) {
    let Some(child) = x11_window_id(window) else {
        return;
    };
    let Ok((connection, _screen)) = x11rb::connect(None) else {
        return;
    };
    let place = x11rb::protocol::xproto::ConfigureWindowAux::new()
        .x(left)
        .y(top)
        .width(width.max(1) as u32)
        .height(height.max(1) as u32);
    let _ = connection.configure_window(child, &place);
    let _ = connection.flush();
    // The opaque region is the size the window had when it was created; a page that grows
    // without it is composited as translucent where the new area is (measured: the panel
    // underneath showed through the page).
    if let Some(gdk_window) = window.window() {
        let region = cairo::Region::create_rectangle(&cairo::RectangleInt::new(
            0,
            0,
            width.max(1),
            height.max(1),
        ));
        gdk_window.set_opaque_region(Some(&region));
    }
}
