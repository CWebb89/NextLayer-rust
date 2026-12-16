// SPDX-License-Identifier: AGPL-3.0-or-later
//! The web view: the printer's own page, inside the Device screen (D152).
//!
//! Qt embeds a `QtWebEngine` view in its Device tab. GPUI over wgpu has no web-view element and no
//! foreign surface to put a browser child into, so the page is rendered by the **`nextlayer-webview`
//! helper** — a GTK/WebKitGTK offscreen window — and delivered as frames:
//!
//! ```text
//! helper (GTK main loop, software GL)          this application (GPUI, wgpu)
//!   WebKitWebView, offscreen window
//!   snapshot every 40 ms  ──frame file──▶  poll, BGRA → RenderImage → img()
//!   run_javascript(click/scroll/type)  ◀──unix socket──  pointer and key events
//! ```
//!
//! The frame file is written to `PATH.tmp` and renamed, so a reader never sees half a frame: the
//! first 12 bytes are width, height and byte count, all little endian, then BGRA rows.
//!
//! Why a process: WebKitGTK wants a GTK main loop and, on this machine, software GL
//! (`LIBGL_ALWAYS_SOFTWARE`), because the accelerated path aborts the process when there is no
//! surface to bind to. None of that belongs in a window that must keep drawing at 60 fps.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use gpui::RenderImage;
use image::Frame;

/// A page that only ever grows: an offscreen GTK window takes a resize upwards reliably and
/// refuses one that shrinks it (measured: 1600x820 -> 1856x907 applied, -> 1400x700 ignored), so
/// the first size is deliberately smaller than any panel this application draws.
pub const PAGE_WIDTH: u32 = 1024;
pub const PAGE_HEIGHT: u32 = 640;

/// One live page: the helper, the socket commands go down, and the last frame that arrived.
pub struct WebView {
    child: Option<Child>,
    socket: Option<UnixStream>,
    frame_path: PathBuf,
    /// The page's own size in pixels, as the helper laid it out.
    pub size: (u32, u32),
    /// The last frame, ready to draw.
    pub page: Option<Arc<RenderImage>>,
    /// What the frame file looked like last time it was read, so an unchanged page costs nothing.
    last_stamp: Option<(u64, std::time::SystemTime)>,
    pub url: String,
    /// Set when the helper could not be started: the screen says so instead of showing a void.
    pub failure: Option<String>,
    /// True when the helper reparented its window into ours: the page is painted by WebKit onto
    /// this window, so the screen leaves that rectangle empty instead of drawing a frame (D153).
    pub embedded: bool,
    /// Frames received and when the helper opened, so `page info` reports a frame bridge's own
    /// rate (CEF's paint stats cover the same question for the other engine).
    started: std::time::Instant,
    frames: u64,
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.send("quit");
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_file(&self.frame_path);
        let _ = std::fs::remove_file(self.error_path());
        let _ = std::fs::remove_file(self.frame_path.with_extension("sock"));
    }
}

impl WebView {
    /// Start a page. The helper is looked for beside this executable first — `cargo build` puts it
    /// there — then on `PATH`.
    pub fn open(url: &str) -> Self {
        Self::open_with(url, None)
    }

    /// Run an embedded app through the same frame/input bridge: the Layer host (D225) speaks
    /// the nextlayer-webview protocol but renders Layer inside a private offscreen Wayland
    /// compositor. The command is the configured executable (a wrapper script that passes the
    /// Layer checkout path and any helper flags).
    pub fn open_layer(program: &str, size: (u32, u32)) -> Self {
        let size = if size.0 > 0 && size.1 > 0 {
            size
        } else {
            (PAGE_WIDTH, PAGE_HEIGHT)
        };
        Self::open_program(
            Some(PathBuf::from(program)),
            "nextlayer-layer",
            "layer",
            None,
            "the Layer host",
            size,
        )
    }

    /// Start a page inside this application's own X11 window: WebKit paints those pixels and
    /// takes input from the X server, so there is no frame to copy and nothing to synthesise
    /// (D153).
    pub fn open_embedded(
        xid: u32,
        left: i32,
        top: i32,
        width: u32,
        height: u32,
        url: &str,
    ) -> Self {
        Self::open_with(url, Some((xid, left, top, width, height)))
    }

    fn open_with(url: &str, embed: Option<(u32, i32, i32, u32, u32)>) -> Self {
        Self::open_program(
            None,
            "nextlayer-page",
            url,
            embed,
            "the page helper",
            (PAGE_WIDTH, PAGE_HEIGHT),
        )
    }

    fn open_program(
        program: Option<PathBuf>,
        prefix: &str,
        url: &str,
        embed: Option<(u32, i32, i32, u32, u32)>,
        label: &str,
        initial_size: (u32, u32),
    ) -> Self {
        let id = std::process::id();
        let frame_path = PathBuf::from(format!("/dev/shm/{prefix}-{id}.frame"));
        let socket_path = PathBuf::from(format!("/dev/shm/{prefix}-{id}.sock"));
        let mut view = Self {
            child: None,
            socket: None,
            frame_path,
            size: initial_size,
            page: None,
            last_stamp: None,
            url: url.to_owned(),
            failure: None,
            embedded: false,
            started: std::time::Instant::now(),
            frames: 0,
        };
        let explicit = program.is_some();
        let helper = match program {
            Some(program) => Some(program),
            None => helper_path(),
        };
        let Some(helper) = helper else {
            view.failure = Some(format!("{label} is not built (nextlayer-webview)"));
            return view;
        };
        if explicit && !crate::printer::command_on_path(&helper.to_string_lossy()) {
            view.failure = Some(format!(
                "{label} is not installed: {} — run Layer's ./install.sh to build and install it",
                helper.display()
            ));
            return view;
        }
        let mut command = Command::new(&helper);
        command
            .arg("--socket")
            .arg(&socket_path)
            .arg("--frame")
            .arg(&view.frame_path)
            .arg("--url")
            .arg(url);
        match embed {
            Some((xid, left, top, width, height)) => {
                command
                    .arg("--embed")
                    .arg(xid.to_string())
                    .arg("--left")
                    .arg(left.to_string())
                    .arg("--top")
                    .arg(top.to_string())
                    .arg("--width")
                    .arg(width.to_string())
                    .arg("--height")
                    .arg(height.to_string());
                view.embedded = true;
            }
            None => {
                command
                    .arg("--width")
                    .arg(initial_size.0.to_string())
                    .arg("--height")
                    .arg(initial_size.1.to_string());
            }
        }
        let spawned = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(child) => view.child = Some(child),
            Err(error) => {
                view.failure = Some(format!("{label} did not start: {error}"));
                return view;
            }
        }
        // The helper listens before it prints anything, so a few tries is enough.
        for _ in 0..100 {
            if let Ok(stream) = UnixStream::connect(&socket_path) {
                view.socket = Some(stream);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if view.socket.is_none() {
            view.failure = Some(format!("{label} never opened its socket"));
        }
        view
    }

    /// Where the embedded page sits in this window, in window pixels: the panel moved or the
    /// window was resized.
    pub fn place(&mut self, left: i32, top: i32, width: u32, height: u32) {
        self.send(&format!("place {left} {top} {width} {height}"));
    }

    /// One command down the socket. A dead helper stays dead: the screen keeps the last frame.
    pub fn send(&mut self, command: &str) {
        if let Some(stream) = self.socket.as_mut() {
            let mut line = String::with_capacity(command.len() + 1);
            line.push_str(command);
            line.push('\n');
            if stream.write_all(line.as_bytes()).is_err() {
                self.socket = None;
            }
        }
    }

    pub fn click(&mut self, x: f32, y: f32) {
        self.send(&format!("click {x:.1} {y:.1}"));
    }

    pub fn scroll(&mut self, lines: f32) {
        self.send(&format!("scroll {:.1}", lines * 40.0));
    }

    pub fn type_text(&mut self, text: &str) {
        self.send(&format!("type {text}"));
    }

    pub fn key(&mut self, key: &str) {
        self.send(&format!("key {key}"));
    }

    pub fn navigate(&mut self, url: &str) {
        self.url = url.to_owned();
        self.send(&format!("navigate {url}"));
    }

    /// Read the frame file if it changed. Returns whether a new frame is ready to draw.
    ///
    /// Called from the Device screen's ticker, not from `render`: a render method that touches the
    /// filesystem is a frame-time lottery.
    /// Why the last load failed, in WebKit's own words, from the helper's sidecar file.
    /// `None` when the page loaded (or has not failed).
    pub fn load_error(&self) -> Option<String> {
        let path = self.error_path();
        let text = std::fs::read_to_string(path).ok()?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// Frames received, and the seconds since the bridge opened.
    pub fn paint_stats(&self) -> (u64, f64) {
        (self.frames, self.started.elapsed().as_secs_f64())
    }

    /// The sidecar the helper writes a load failure into (D211).
    fn error_path(&self) -> PathBuf {
        PathBuf::from(format!("{}.error", self.frame_path.display()))
    }

    pub fn poll(&mut self) -> bool {
        let stamp = std::fs::metadata(&self.frame_path)
            .and_then(|meta| meta.modified().map(|time| (meta.len(), time)))
            .ok();
        let Some(stamp) = stamp else {
            return false;
        };
        if self.last_stamp == Some(stamp) {
            return false;
        }
        let Ok(mut file) = std::fs::File::open(&self.frame_path) else {
            return false;
        };
        let mut bytes = Vec::with_capacity(stamp.0 as usize);
        if file.read_to_end(&mut bytes).is_err() || bytes.len() < 16 {
            return false;
        }
        let width = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let height = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let length = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        if bytes.len() < 16 + length {
            return false;
        }
        // BGRA with alpha forced opaque: a page is not a cut-out, and premultiplied alpha would
        // darken every antialiased edge against this application's background.
        let mut pixels = bytes[16..16 + length].to_vec();
        for pixel in pixels.as_mut_slice().chunks_mut(4) {
            pixel[3] = 255;
        }
        self.size = (width, height);
        let buffer =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(width, height, pixels)
                .expect("the frame is exactly width * height * 4 bytes");
        self.page = Some(Arc::new(RenderImage::new(vec![Frame::new(buffer)])));
        self.last_stamp = Some(stamp);
        self.frames += 1;
        true
    }
}

/// The X11 window this application draws into, if it has one.
///
/// A native Wayland client has no X window and cannot host another client's surface (D153), so
/// this is `None` there and the page falls back to frames over a socket.
pub fn x11_window(window: &gpui::Window) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // gpui's own `window_handle` answers a gpui id, so the trait method is called by name.
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Xcb(xcb) => Some(xcb.window.get()),
        RawWindowHandle::Xlib(xlib) => Some(xlib.window as u32),
        _ => None,
    }
}

/// Where the helper is: beside this executable, else on `PATH`.
fn helper_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join("nextlayer-webview");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("nextlayer-webview"))
        .find(|candidate| candidate.is_file())
}
