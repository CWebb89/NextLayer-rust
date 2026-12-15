//! One windowless browser, at the size the panel is, drawn into a buffer we own.
//!
//! The whole point (D153, D155): a browser that renders into memory cannot become a window, so the
//! Device screen can hold the printer's own page inside its own tab.
//!
//! Two settings are the arrangement, and both matter:
//!
//! - `windowless_rendering_enabled`, with `WindowInfo::set_as_windowless`: no window exists, and
//!   every frame arrives through `on_paint` as a bitmap.
//! - `multi_threaded_message_loop`: CEF runs the browser process's own UI thread, so this
//!   application does not pump a message loop and nothing here has to be called from GPUI's thread.
//!   The price is that every callback arrives on a CEF thread, which is why the handlers share
//!   [`PageState`] behind a mutex and create the browser asynchronously (`CreateBrowserSync` is
//!   only legal on the UI thread, which is now CEF's own).

use crate::{PANEL, PIXELS_PER_LINE, PageFrame, PageState, PageStatus};
use cef::*;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Initialise the page engine now, so the first Device screen does not pay for it.
///
/// `cef::initialize` must run on the process's main thread, and it takes about as long as a page
/// load: doing it inside the click that opens the Device tab froze the window for that long, which
/// reads as a hang rather than as work (D168). The window calls this once, at startup.
pub fn warm_up() -> Result<(), String> {
    initialise()
}
/// Initialise the engine once per process.
///
/// CEF is initialised for the life of the process: `cef::shutdown()` while a browser exists is
/// undefined, and initialising twice is refused. So the first Device screen initialises it and the
/// last one simply closes its browser; a later screen pays for its own browser and nothing else.
/// Initialise the engine, asking for GPU frames when `accelerated` is set.
fn initialise() -> Result<(), String> {
    static ONCE: OnceLock<Result<(), String>> = OnceLock::new();
    ONCE.get_or_init(|| {
        // The API version is *configured* by this call, and the library's C-to-C++ adapters
        // dispatch on it: before it, cef_api_version() answers -1 and the first object handed
        // across the boundary dies in a LOG(FATAL) that prints nothing at all (measured: D155).
        let _ = cef::api_hash(cef::sys::CEF_API_VERSION, 0);

        let cef_path = std::env::var("CEF_PATH").unwrap_or_default();
        if cef_path.is_empty() {
            return Err("CEF_PATH is not set, so the page engine has no resources to load".into());
        }
        // Machine paths never reach a tracked file; this one is only ever seen by the person
        // running it, in the message that says what is wrong.
        if !std::path::Path::new(&format!("{cef_path}/icudtl.dat")).exists() {
            return Err(format!(
                "CEF_PATH ({cef_path}) has no icudtl.dat in it: the engine installed there is \
                 incomplete"
            ));
        }

        let exe = std::env::current_exe()
            .map_err(|err| format!("cannot find this program's own path: {err}"))?;
        let cache = cache_dir();
        let settings = Settings {
            no_sandbox: 1,
            windowless_rendering_enabled: 1,
            // CEF pumps its own browser-process UI thread; see this file's header.
            multi_threaded_message_loop: 1,
            // Chromium's helpers are this same binary re-executed with --type=..., so
            // execute_process has to be the application's first statement (the probe does that).
            browser_subprocess_path: exe.to_string_lossy().as_ref().into(),
            resources_dir_path: cef_path.as_str().into(),
            locales_dir_path: format!("{cef_path}/locales").as_str().into(),
            root_cache_path: cache.as_str().into(),
            ..Default::default()
        };
        let args = cef::args::Args::new();
        if cef::initialize(
            Some(args.as_main_args()),
            Some(&settings),
            None,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err("CEF refused to initialise (its own log says why, on stderr)".into());
        }
        Ok(())
    })
    .clone()
}

/// Where this application's Chromium cache belongs. Two copies pointed at one cache collide on it,
/// which Chromium warns about itself at startup.
fn cache_dir() -> String {
    let base = std::env::var("XDG_CACHE_HOME").unwrap_or_else(|_| {
        format!(
            "{}/.cache",
            std::env::var("HOME").unwrap_or_else(|_| ".".into())
        )
    });
    let path = format!("{base}/nextlayer-rust/cef");
    let _ = std::fs::create_dir_all(&path);
    path
}

/// Time one call into the engine, and say so when it takes long enough to be felt.
///
/// CEF marshals calls from this thread onto its own UI thread, and a call that waits there holds the
/// window's thread for as long as the browser process is busy. That is the difference between a page
/// that is slow and a window that appears frozen (D168).
fn timed<T>(what: &str, call: impl FnOnce() -> T) -> T {
    let started = std::time::Instant::now();
    let answer = call();
    let took = started.elapsed();
    if took > std::time::Duration::from_millis(50) {
        eprintln!("page trace: {what} held this thread for {took:?}");
    }
    answer
}
/// Print what the engine says about a load, when `NEXTLAYER_PAGE_TRACE` is set.
///
/// Every load-state question this crate has answered was answered from this trace: which callback
/// fired, in which order, and which one never came. Cheap enough to keep (D162).
fn trace(what: &str) {
    if std::env::var_os("NEXTLAYER_PAGE_TRACE").is_some() {
        eprintln!("page trace: {what}");
    }
}

/// What the handlers share: the frame and load state, the browser once it exists, and the size the
/// page is laid out at.
#[derive(Clone)]
struct Shared {
    state: PageState,
    browser: Arc<Mutex<Option<Browser>>>,
    size: Arc<Mutex<(i32, i32)>>,
    /// Device pixels per CSS pixel, as the window's own scale factor reports it. Chromium lays the
    /// page out in CSS pixels from the view rectangle in device pixels, so this is what decides how
    /// much page fits in the panel — and, on a HiDPI seat, how sharp its text is (D165).
    scale: Arc<Mutex<f32>>,
    /// The page's content zoom, shared so the surface can report what it asked for (D167).
    zoom: Arc<Mutex<f32>>,
}

impl Shared {
    fn size(&self) -> (i32, i32) {
        *self
            .size
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn scale(&self) -> f32 {
        *self
            .scale
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

wrap_render_handler! {
    struct PageRenderHandler {
        shared: Shared,
    }

    impl RenderHandler {
        // The size the page is laid out at. CEF asks after a resize, and a view rect of zero is laid
        // out as zero.
        //
        // In **DIP**, not device pixels: `cef_render_handler.h` says "the view rectangle in screen
        // DIP coordinates", and `screen_info` separately says how many device pixels a DIP is worth.
        // The panel is measured in device pixels, so at scale 2 the page is laid out 928 CSS pixels
        // wide and Chromium paints 1856 device pixels of it — the same page, twice the detail (D165).
        // Returning the device size here as well asked Chromium for a 3712-wide buffer, which the
        // panel cannot show (measured: it kept the layout at 1856 CSS instead).
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let (width, height) = self.shared.size();
                let (css_width, css_height) = crate::layout_size(
                    (width.max(1) as u32, height.max(1) as u32),
                    self.shared.scale(),
                );
                rect.x = 0;
                rect.y = 0;
                rect.width = css_width as i32;
                rect.height = css_height as i32;
            }
        }

        // One physical pixel per CSS pixel. Without this Chromium assumes a scale factor the window
        // does not have and lays out a page of the wrong size (measured: D152, D155).
        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            info: Option<&mut ScreenInfo>,
        ) -> std::os::raw::c_int {
            let Some(info) = info else {
                return 0;
            };
            let (width, height) = self.shared.size();
            info.size = std::mem::size_of::<ScreenInfo>();
            // Not 1.0 any more: the window's own scale, so a 2x seat gets a page laid out in the
            // CSS pixels that seat would have in a browser, and text drawn with its 2x detail (D165).
            info.device_scale_factor = self.shared.scale();
            trace(&format!(
                "screen_info {}x{} at scale {}",
                width,
                height,
                info.device_scale_factor
            ));
            info.depth = 32;
            info.depth_per_component = 8;
            info.is_monochrome = 0;
            info.rect = Rect { x: 0, y: 0, width, height };
            info.available_rect = Rect { x: 0, y: 0, width, height };
            1
        }

        // The page wants a popup shown or hidden — a `<select>` opening or closing.
        fn on_popup_show(&self, _browser: Option<&mut Browser>, show: std::os::raw::c_int) {
            self.shared.state.set_popup_visible(show != 0);
        }

        // Where that popup sits, in view coordinates — the same space every click is sent in, so
        // the screen can place it without knowing anything about the page's layout.
        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            let Some(rect) = rect else {
                return;
            };
            self.shared.state.set_popup_rect(crate::PopupRect {
                x: rect.x,
                y: rect.y,
                width: rect.width.max(0) as u32,
                height: rect.height.max(0) as u32,
            });
        }

        // The GPU path: instead of pixels, Chromium hands over a buffer it composited on the
        // GPU — on Linux a DMA-BUF: file descriptors, strides, a format and a DRM modifier.
        // Recorded, not drawn, by this step; whether it arrives at all decides what comes next.
        fn on_accelerated_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            info: Option<&cef::AcceleratedPaintInfo>,
        ) {
            let Some(info) = info else {
                return;
            };
            if type_ != PaintElementType::VIEW {
                return;
            }
            let planes = info.plane_count.max(0) as usize;
            self.shared.state.note_accelerated(|| {
                let fds: Vec<String> = info
                    .planes
                    .iter()
                    .take(planes)
                    .map(|plane| {
                        format!(
                            "fd {} stride {} offset {}",
                            plane.fd, plane.stride, plane.offset
                        )
                    })
                    .collect();
                format!(
                    "{} plane(s) [{}], modifier {:#x}, format {:?}, {}x{}",
                    planes,
                    fds.join(", "),
                    info.modifier,
                    *info.format.as_ref(),
                    info.extra.coded_size.width,
                    info.extra.coded_size.height
                )
            });
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: std::os::raw::c_int,
            height: std::os::raw::c_int,
        ) {
            // Two surfaces arrive here: the view (the page) and the popup (a `<select>` opening,
            // a date picker). They are different sizes and different pictures, so they are kept
            // apart and drawn as two rectangles (D161).
            let (element, width, height) = (type_, width.max(0), height.max(0));
            let len = width as usize * height as usize * 4;
            if buffer.is_null() || len == 0 {
                return;
            }
            // SAFETY: CEF documents the buffer as width * height * 4 bytes of BGRA for the duration
            // of this call, and it is checked non-null and non-empty above.
            let bgra = unsafe { std::slice::from_raw_parts(buffer, len) };
            let size = (width as u32, height as u32);
            match element {
                PaintElementType::VIEW => self.shared.state.put_frame(size, bgra),
                PaintElementType::POPUP => self.shared.state.put_popup_frame(size, bgra),
                // Any other element is not one of the two this application draws.
                _ => {}
            }
        }
    }
}

wrap_load_handler! {
    struct PageLoadHandler {
        shared: Shared,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: std::os::raw::c_int,
            _can_go_back: std::os::raw::c_int,
            _can_go_forward: std::os::raw::c_int,
        ) {
            trace(&format!("loading_state_change {is_loading}"));
            if is_loading != 0 {
                self.shared.state.begin_load();
            } else {
                self.shared.state.finish_loading();
            }
        }

        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            http_status_code: std::os::raw::c_int,
        ) {
            trace(&format!("load_end http {http_status_code}"));
            self.shared.state.end_load(http_status_code);
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            // A cancelled load is not a failure. Every navigation aborts the one before it, and CEF
            // reports that as ERR_ABORTED against the address being left — so passing it on would put
            // an error line under a page that is loading perfectly well. Measured: without this, the
            // probe's self-test reported "ERR_ABORTED (b.html)" as the dead host's error, which is a
            // green tick that means nothing.
            let code: cef::sys::cef_errorcode_t = error_code.into();
            trace(&format!("load_error {code:?}"));
            if code == cef::sys::cef_errorcode_t::ERR_ABORTED {
                return;
            }
            // The engine's own words, once: CEF repeats the error name in `error_text`, and printing
            // both produced "ERR_CONNECTION_REFUSED ERR_CONNECTION_REFUSED (url)" (D162).
            let text = error_text
                .map(|text| text.to_string())
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| format!("{code:?}"));
            let url = failed_url.map(|url| url.to_string()).unwrap_or_default();
            self.shared.state.fail(format!("{text} ({url})"));
        }
    }
}

wrap_request_handler! {
    struct PageRequestHandler {
        shared: Shared,
    }

    impl RequestHandler {
        // The page's own process died: the picture on screen is the last one it drew, and nothing
        // else tells a person that. Qt puts a sentence in the status line rather than replacing the
        // page, and so does this (D162).
        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            status: TerminationStatus,
            error_code: std::os::raw::c_int,
            _error_string: Option<&CefString>,
        ) {
            let status: cef::sys::cef_termination_status_t = status.into();
            trace(&format!("terminated status {} code {error_code}", status as i32));
            self.shared
                .state
                .terminate(status as i32, error_code as i32);
        }
    }
}
wrap_life_span_handler! {
    struct PageLifeSpanHandler {
        shared: Shared,
    }

    impl LifeSpanHandler {
        // The browser is created asynchronously (multi-threaded message loop), so this is where the
        // handle appears — the surface needs it for every input event and for resize.
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else {
                return;
            };
            *self
                .shared
                .browser
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(browser.clone());
        }
    }
}

wrap_client! {
    struct PageClient {
        render_handler: RenderHandler,
        load_handler: LoadHandler,
        life_span_handler: LifeSpanHandler,
        request_handler: RequestHandler,
    }

    impl Client {
        // A field is only a constructor argument: these three are the client's own answers to "who
        // draws this?", "who hears about the load?" and "who owns the browser's lifetime?".
        // Windowless rendering refuses a client without the first of them, by name.
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render_handler.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load_handler.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span_handler.clone())
        }

        // Who hears that the page's render process died.
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.request_handler.clone())
        }
    }
}

/// One page: a windowless browser, at a size, showing a URL.
///
/// Created when the Device screen opens and dropped when it closes, so a page that is not on screen
/// is not rendering.
pub struct PageSurface {
    state: PageState,
    browser: Arc<Mutex<Option<Browser>>>,
    size: Arc<Mutex<(i32, i32)>>,
    url: String,
    // The client has to outlive the call that created the browser: CEF takes its own reference, but
    // the handlers are only reachable through it, and holding it costs one pointer.
    _client: Client,
    /// The last revision this surface handed out, so a caller that ticks does not convert the same
    /// five megabytes twice.
    seen: u64,
    /// The same, for the popup's own surface.
    popup_seen: u64,
    /// Device pixels per CSS pixel, shared with the handlers that answer `screen_info`.
    scale: Arc<Mutex<f32>>,
    /// The page's content zoom, shared so the surface can report what it asked for.
    zoom: Arc<Mutex<f32>>,
}

impl PageSurface {
    /// The panel's own size, for a caller that has no frame yet (D152).
    pub const PANEL: (u32, u32) = PANEL;

    /// Open a page at a size, which is the panel's own pixel size (D152). A size of zero is refused
    /// rather than laid out as nothing.
    pub fn open(url: impl Into<String>, size: (u32, u32)) -> Result<Self, String> {
        Self::open_with(url, size, false)
    }

    /// Open a page, asking the engine for GPU frames when `accelerated` is set.
    ///
    /// `accelerated` is a question, not a switch to leave on: with it set and no
    /// `on_accelerated_paint` that *draws*, the page never appears — `on_paint` is suppressed and
    /// nothing else fills the gap (measured: D160). The Device screen therefore asks for pixels,
    /// and only a caller that can consume a DMA-BUF passes true.
    pub fn open_with(
        url: impl Into<String>,
        size: (u32, u32),
        accelerated: bool,
    ) -> Result<Self, String> {
        let url = url.into();
        if size.0 == 0 || size.1 == 0 {
            return Err(format!("a page of {}x{} has no size", size.0, size.1));
        }
        let cache = std::path::PathBuf::from(cache_dir());
        if let Some(pid) = crate::profile_lock_owner(&cache, std::process::id()) {
            return Err(format!(
                "Chromium's profile is in use by another NextLayer-Rust window (process {pid}). \
                 Close that window, then press Try again."
            ));
        }
        initialise()?;

        let state = PageState::default();
        // Chromium's own default until a caller says otherwise: one device pixel per CSS pixel.
        let scale = 1.0;
        let shared = Shared {
            state: state.clone(),
            browser: Arc::new(Mutex::new(None)),
            size: Arc::new(Mutex::new((size.0 as i32, size.1 as i32))),
            scale: Arc::new(Mutex::new(scale)),
            zoom: Arc::new(Mutex::new(1.0)),
        };

        let render_handler = PageRenderHandler::new(shared.clone());
        let load_handler = PageLoadHandler::new(shared.clone());
        let life_span_handler = PageLifeSpanHandler::new(shared.clone());
        let request_handler = PageRequestHandler::new(shared.clone());
        let mut client = PageClient::new(
            render_handler,
            load_handler,
            life_span_handler,
            request_handler,
        );

        // Windowless: no window is created for the browser, and every frame arrives through
        // on_paint. The parent handle is 0 — there is no parent, and on Linux CEF only uses it for
        // dialogs and monitor info.
        let mut window_info = WindowInfo::default().set_as_windowless(0);
        // Ask for composited frames on the GPU instead of pixels: this is a field of the *window*
        // in this CEF version, not of the settings (`shared_texture_enabled` left `Settings` in
        // Chromium 158). With it set, `on_accelerated_paint` carries a DMA-BUF; without it,
        // `on_paint` carries pixels (D160).
        window_info.shared_texture_enabled = i32::from(accelerated);
        window_info.bounds = Rect {
            x: 0,
            y: 0,
            width: size.0 as i32,
            height: size.1 as i32,
        };
        let address: CefString = url.as_str().into();
        let browser_settings = BrowserSettings::default();
        let created = browser_host_create_browser(
            Some(&window_info),
            Some(&mut client),
            Some(&address),
            Some(&browser_settings),
            None,
            None,
        );
        if created == 0 {
            return Err(format!("CEF refused to create a browser for {url}"));
        }

        Ok(Self {
            state,
            browser: shared.browser,
            size: shared.size,
            scale: shared.scale,
            zoom: shared.zoom,
            url,
            _client: client,
            seen: 0,
            popup_seen: 0,
        })
    }

    /// The address the page was opened at.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The size the page is laid out at, in physical pixels: the size it was given.
    pub fn size(&self) -> (u32, u32) {
        let (width, height) = *self
            .size
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (width.max(0) as u32, height.max(0) as u32)
    }

    /// How many frames the page painted, and over how long (the engine's rate).
    pub fn paint_stats(&self) -> (u64, f64) {
        self.state.paint_stats()
    }

    /// Zoom the page's content, as a browser's own zoom does: 1.0 is the page's own size, 0.75 is
    /// three quarters of it, and the layout viewport grows to match so the page re-flows.
    ///
    /// This is the knob a person reaches for when a page looks too big, and it is the one Orca's
    /// device tab has and this application did not: `wxWebView::SetZoomFactor`. Chromium takes it in
    /// log2 steps, so the factor is converted rather than passed through (D166).
    /// Returns whether the engine took it: a zoom asked for before the browser exists has not been
    /// applied, and a caller that records it as applied would never ask again (measured: D167).
    pub fn set_zoom(&mut self, factor: f32) -> bool {
        if !(factor.is_finite() && factor > 0.1 && factor < 10.0) {
            return false;
        }
        let Some(host) = self.host() else {
            return false;
        };
        {
            // Chromium's zoom level is a logarithm in base **1.2** — one step is 20 %, which is why
            // its browser zoom goes 100, 120, 144 — not base 2. Measured: asking for 0.5 as log2
            // produced 0.83, and 0.8 produced 0.94 (D166).
            const PER_STEP: f64 = 1.2;
            timed("set_zoom_level", || {
                host.set_zoom_level(f64::from(factor).ln() / PER_STEP.ln());
            });
        }
        *self
            .zoom
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = factor;
        trace(&format!("set_zoom {factor}"));
        true
    }

    /// The zoom this surface last set.
    ///
    /// Remembered, not read back: `CefBrowserHost::zoom_level()` answers 0 in this build whatever was
    /// set, so a readback said "not zoomed" while the page really was (measured: D167 — the page laid
    /// out 2320 CSS pixels while `page info` printed 1.00).
    pub fn zoom(&self) -> f32 {
        *self
            .zoom
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Change the device scale factor: how many device pixels Chromium draws per CSS pixel.
    ///
    /// The page keeps its rectangle in device pixels and lays its CSS out again for the new factor,
    /// which is what makes a HiDPI seat show the same amount of page as a 1x one, only sharper. A
    /// caller that knows the window's scale calls this; `NEXTLAYER_PAGE_SCALE` is the test hook,
    /// because this machine's seat is 1x and a number nobody can produce is a number nobody knows
    /// (D165).
    pub fn set_scale(&mut self, scale: f32) {
        if !(scale.is_finite() && scale > 0.0) {
            return;
        }
        let mut current = self
            .scale
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if (*current - scale).abs() < f32::EPSILON {
            return;
        }
        trace(&format!("set_scale {scale} (was {})", *current));
        *current = scale;
        drop(current);
        // Chromium asks `screen_info` again only when it is told to.
        if let Some(host) = self.host() {
            timed("notify_screen_info_changed", || {
                host.notify_screen_info_changed()
            });
            timed("was_resized", || host.was_resized());
        }
    }

    /// The device scale factor the page is laid out with.
    pub fn scale(&self) -> f32 {
        *self
            .scale
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The popup the page opened over itself, if it has one: its rectangle in page coordinates,
    /// whether it is showing, and how many frames of it have arrived.
    pub fn popup(&self) -> (Option<crate::PopupRect>, bool, u64) {
        // In the page's CSS pixels, like every other point this crate reports; the screen converts
        // to device pixels where those exist (D167).
        (
            self.state.popup_rect(),
            self.state.popup_visible(),
            self.state.popup_frames(),
        )
    }

    /// The newest popup frame, or nothing when it has not painted since the last call.
    pub fn take_popup(&mut self) -> Option<PageFrame> {
        let frame = self.state.popup_since(self.popup_seen)?;
        self.popup_seen = frame.revision;
        Some(frame)
    }

    /// GPU frames the engine handed over, and the shape of the first.
    pub fn accelerated_frames(&self) -> crate::AcceleratedFrames {
        self.state.accelerated_frames()
    }

    /// What the page last said about itself.
    pub fn status(&self) -> PageStatus {
        self.state.status()
    }

    /// The newest frame, or nothing when the page has not painted since the last call.
    ///
    /// Cheap to call every tick: it compares a revision, and only a new frame costs a copy.
    pub fn take_frame(&mut self) -> Option<PageFrame> {
        let frame = self.state.frame_since(self.seen)?;
        self.seen = frame.revision;
        Some(frame)
    }

    /// Re-lay the page out at a new panel size. CEF asks for the view rect again afterwards, which is
    /// why the size is shared with the handlers rather than passed at creation only.
    pub fn resize(&mut self, size: (u32, u32)) {
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        *self
            .size
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = (size.0 as i32, size.1 as i32);
        if let Some(browser) = self.browser()
            && let Some(host) = browser.host()
        {
            timed("was_resized", || host.was_resized());
        }
    }

    /// Load a new address in this page, which is what Qt's address field does.
    pub fn navigate(&mut self, url: impl Into<String>) {
        self.url = url.into();
        self.state.begin_navigation();
        if let Some(browser) = self.browser()
            && let Some(frame) = browser.main_frame()
        {
            let address: CefString = self.url.as_str().into();
            frame.load_url(Some(&address));
        }
    }

    /// Run a JavaScript expression in the page and put its answer where this crate can see it: in
    /// the page's own `location.hash`, which [`Self::location`] reports.
    ///
    /// CEF's `execute_java_script` has no completion callback, and a message router needs handlers
    /// installed in the render process — plumbing far larger than the question. The hash needs
    /// nothing: the page sets it, `frame.url()` carries it back, and `page info` prints it (D164).
    /// The answer is a string, so an object or a list has to be `JSON.stringify`-ed by the caller.
    pub fn eval(&mut self, expression: &str) {
        let Some(browser) = self.browser() else {
            return;
        };
        let Some(frame) = browser.main_frame() else {
            return;
        };
        // The expression never touches the hash itself: it is spliced in as the value of `v`,
        // stringified and encoded, and any failure lands in the hash as `error: ...` rather than in a
        // console nobody is reading.
        //
        // It is **spliced, not `eval`-ed**: Mainsail ships a Content-Security-Policy without
        // `unsafe-eval`, so an `eval` here silently does nothing (measured: D164).
        let script = format!(
            "(function(){{try{{var v=({expression});\
             location.hash=encodeURIComponent(String(v));\
             }}catch(e){{location.hash=encodeURIComponent('error: '+e);}}}})()",
        );
        let code: CefString = script.as_str().into();
        frame.execute_java_script(Some(&code), Some(&CefString::from("nextlayer-eval")), 0);
    }

    /// The address the page is *showing*, which is not the address it was given: a link, a
    /// redirect or the page's own router can all take it somewhere else.
    pub fn location(&self) -> Option<String> {
        let browser = self.browser()?;
        let frame = browser.main_frame()?;
        // CEF hands the address back as an owned UTF-16 string, and the UTF-8 wrapper is what
        // implements Display, so it goes through both conversions.
        let url: CefStringUserfreeUtf16 = frame.url();
        let utf16 = CefStringUtf16::from(&url);
        Some(CefStringUtf8::from(&utf16).to_string())
    }

    /// Reload the page as it is.
    pub fn reload(&mut self) {
        self.state.begin_navigation();
        if let Some(browser) = self.browser() {
            browser.reload();
        }
    }

    /// A press at (x, y) in the page's **CSS** pixels — the space `getBoundingClientRect` reports.
    ///
    /// CEF's mouse events are in the *frame's* pixels, not the page's: at zoom 0.8 the frame's 1856
    /// px are 2320 CSS px, so a CSS point multiplied by the zoom is where the engine looks. Measured
    /// with `elementFromPoint`: a device point of 160 reads CSS 128 at zoom 0.8 — that is 160 × 0.8,
    /// and pressing CSS 180 means sending 144 (D167).
    ///
    /// The pointer is moved there first and the page is given focus: a page accepts a click only at
    /// a point it has seen the pointer reach, and an unfocused window's clicks are the sort of thing
    /// a browser drops on purpose.
    pub fn click(&mut self, x: f32, y: f32) {
        let Some(host) = self.host() else {
            return;
        };
        // CSS pixels in, frame pixels out: the zoom is the factor between them.
        let zoom = self.zoom();
        let event = MouseEvent {
            x: (x * zoom).round() as i32,
            y: (y * zoom).round() as i32,
            modifiers: 0,
        };
        timed("set_focus", || host.set_focus(1));
        timed("mouse_move", || host.send_mouse_move_event(Some(&event), 0));
        timed("mouse_down", || {
            host.send_mouse_click_event(Some(&event), MouseButtonType::LEFT, 0, 1);
        });
        timed("mouse_up", || {
            host.send_mouse_click_event(Some(&event), MouseButtonType::LEFT, 1, 1);
        });
    }

    /// A wheel turn in lines, positive for up — the direction a GPUI `delta.y` comes in.
    ///
    /// Chromium measures a wheel in pixels, and a line is the usual hundred pixels of scroll.
    /// Scroll the page by whole text lines. Positive scrolls up, negative down — Chromium's own
    /// sign, which is also the sign GPUI reports.
    ///
    /// CEF's wheel delta is in **pixels**, so a line is worth 40 of them: a wheel notch arrives as
    /// three lines and moves 120 px, which is what a browser moves for one notch. The old ×100 was
    /// this application's own invention, and it made every notch a 300 px jump (D167).
    pub fn scroll_lines(&mut self, lines: f32) {
        let Some(host) = self.host() else {
            return;
        };
        let event = MouseEvent {
            x: 0,
            y: 0,
            modifiers: 0,
        };
        timed("wheel", || {
            host.send_mouse_wheel_event(Some(&event), 0, (lines * PIXELS_PER_LINE).round() as i32);
        });
    }

    /// Typed text as a keyboard delivers it: key down, the character, key up, per character.
    ///
    /// A page that is given only the character refuses some fields (a search box that listens for
    /// the raw key), which is why CEF's own samples send all three.
    pub fn type_text(&mut self, text: &str) {
        let Some(host) = self.host() else {
            return;
        };
        for character in text.chars() {
            let unit = character as u32 as u16;
            let mut event = KeyEvent {
                type_: KeyEventType::RAWKEYDOWN,
                focus_on_editable_field: 1,
                ..Default::default()
            };
            host.send_key_event(Some(&event));
            event.type_ = KeyEventType::CHAR;
            event.character = unit;
            event.unmodified_character = unit;
            host.send_key_event(Some(&event));
            event.type_ = KeyEventType::KEYUP;
            event.character = 0;
            event.unmodified_character = 0;
            host.send_key_event(Some(&event));
        }
    }

    /// One named key: the three the Device screen sends. A page hears key down, then key up, and
    /// identifies the key by its Windows virtual key code.
    pub fn key(&mut self, key: &str) {
        let Some(host) = self.host() else {
            return;
        };
        let code = match key {
            "Backspace" => 0x08,
            "Enter" => 0x0d,
            "Escape" => 0x1b,
            _ => return,
        };
        for type_ in [KeyEventType::RAWKEYDOWN, KeyEventType::KEYUP] {
            let event = KeyEvent {
                type_,
                windows_key_code: code,
                focus_on_editable_field: 1,
                ..Default::default()
            };
            host.send_key_event(Some(&event));
        }
    }

    /// The browser, once CEF has created it. Nothing may be sent to it before that.
    fn host(&self) -> Option<BrowserHost> {
        self.browser()?.host()
    }

    /// The browser, once CEF has created it. Nothing may be sent to it before that.
    fn browser(&self) -> Option<Browser> {
        self.browser
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl Drop for PageSurface {
    /// Close the browser, and give CEF a moment to destroy it: the process keeps the engine
    /// initialised, so a browser left half-closed would keep painting into a dropped surface.
    fn drop(&mut self) {
        let Some(browser) = self.browser() else {
            return;
        };
        if let Some(host) = browser.host() {
            host.close_browser(1);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if browser.is_valid() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        *self
            .browser
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}

/// Shut the engine down. For a process that is exiting, nothing else.
///
/// Not called by [`PageSurface`]: CEF cannot be shut down while a browser exists, and a second
/// Device screen would then have no engine to start.
pub fn shutdown() {
    cef::shutdown();
}
