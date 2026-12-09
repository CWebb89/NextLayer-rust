//! The page probe: a windowless Chromium at the panel's size, painted into a buffer we own.
//!
//! This is the one question the CEF plan has to answer before any of it is wired into the Device
//! screen (docs/CEF-PLAN.md): **does a page render into memory here at all, at the size we ask
//! for, with nothing appearing on screen?** Everything else in the plan — the texture the screen
//! draws, the input it forwards, the status line it shows — is only worth building on a yes.
//!
//! It is a probe, not a feature: it opens one URL, pumps CEF's message loop for a few seconds,
//! writes what arrived as a PPM, and prints the numbers that separate "painted" from "blank". The
//! PPM is the check that a person makes with their eyes — P6 is 15 bytes of header, so the usual
//! viewers (and ffmpeg) read it with no dependency.
//!
//!     nextlayer-cef-page --url http://printer/ --out /tmp/page.ppm
//!     nextlayer-cef-page --url http://printer/ --out /tmp/page.ppm --size 1856x907 --seconds 15
//!
//! The default size is the Device panel's own, measured on this machine (D152, D154): a page laid
//! out at anything else is drawn magnified or squashed, which is the whole reason the panel is
//! measured before it is filled.
//!
//! No URL is compiled in. The printer's address is not a fact about this repository, and the
//! machine rules forbid machine addresses in tracked files.

use cef::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The Device panel's pixel size on this machine, as D152 measured it.
const PANEL: (i32, i32) = (1856, 907);

/// What the render handler has been given: the last frame, as Chromium hands it over.
///
/// Chromium paints BGRA with a stride of width * 4. The buffer is only valid for the duration of
/// on_paint, so it is copied here; the conversion to RGB happens once, when the PPM is written.
#[derive(Default)]
struct Painted {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    paints: u64,
}

impl Painted {
    /// The share of pixels that are not pure black, and the mean channel value. A page that never
    /// painted and a page that painted white are both "no error" to CEF, so the probe answers with
    /// a number instead of an exit code.
    fn summary(&self) -> (f64, [f64; 3]) {
        if self.bgra.len() < 4 {
            return (0.0, [0.0; 3]);
        }
        let pixels = self.bgra.len() / 4;
        let mut lit = 0usize;
        let mut sum = [0u64; 3];
        for px in self.bgra.as_chunks::<4>().0 {
            let [b, g, r, _] = *px;
            if r != 0 || g != 0 || b != 0 {
                lit += 1;
            }
            sum[0] += r as u64;
            sum[1] += g as u64;
            sum[2] += b as u64;
        }
        let n = pixels as f64;
        (
            lit as f64 / n,
            [sum[0] as f64 / n, sum[1] as f64 / n, sum[2] as f64 / n],
        )
    }

    /// A binary PPM (P6), colour, 8 bits per channel, top-down — the order Chromium paints in.
    fn ppm(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bgra.len() / 4 * 3 + 32);
        out.extend_from_slice(format!("P6\n{} {}\n255\n", self.width, self.height).as_bytes());
        for [b, g, r, _] in self.bgra.as_chunks::<4>().0.iter().copied() {
            out.push(r);
            out.push(g);
            out.push(b);
        }
        out
    }
}

/// Chromium's events, as the probe sees them. Both sides of the browser are reached from CEF's own
/// threads, so every shared field is behind a mutex.
#[derive(Clone, Default)]
struct Shared {
    painted: Arc<Mutex<Painted>>,
    loaded: Arc<Mutex<Option<i32>>>,
    failed: Arc<Mutex<Option<String>>>,
}

cef::wrap_render_handler! {
    struct ProbeRenderHandler {
        shared: Shared,
        size: (i32, i32),
    }

    impl RenderHandler {
        // The size the page is laid out at. Set here as well as in WindowInfo::bounds because this
        // is the call CEF makes after a resize, and a view rect of zero is laid out as zero.
        fn view_rect(&self, _browser: Option<&mut cef::Browser>, rect: Option<&mut cef::Rect>) {
            if let Some(rect) = rect {
                rect.x = 0;
                rect.y = 0;
                rect.width = self.size.0;
                rect.height = self.size.1;
            }
        }

        // One physical pixel per CSS pixel. Without this Chromium assumes a scale factor the window
        // does not have and lays out a page of the wrong size (measured: D152's sibling).
        fn screen_info(
            &self,
            _browser: Option<&mut cef::Browser>,
            info: Option<&mut cef::ScreenInfo>,
        ) -> std::os::raw::c_int {
            let Some(info) = info else {
                return 0;
            };
            info.size = std::mem::size_of::<cef::ScreenInfo>();
            info.device_scale_factor = 1.0;
            info.depth = 32;
            info.depth_per_component = 8;
            info.is_monochrome = 0;
            info.rect = cef::Rect { x: 0, y: 0, width: self.size.0, height: self.size.1 };
            info.available_rect =
                cef::Rect { x: 0, y: 0, width: self.size.0, height: self.size.1 };
            1
        }

        fn on_paint(
            &self,
            _browser: Option<&mut cef::Browser>,
            type_: cef::PaintElementType,
            _dirty_rects: Option<&[cef::Rect]>,
            buffer: *const u8,
            width: std::os::raw::c_int,
            height: std::os::raw::c_int,
        ) {
            // The popup view is the second surface CEF can paint (a select opening). The probe only
            // wants the page itself.
            if type_ != cef::PaintElementType::VIEW || buffer.is_null() {
                return;
            }
            let (width, height) = (width.max(0) as usize, height.max(0) as usize);
            let len = width * height * 4;
            if len == 0 {
                return;
            }
            // SAFETY: CEF documents buffer as width * height * 4 bytes of BGRA for the duration of
            // this call, and it is checked non-null and non-empty above.
            let bgra = unsafe { std::slice::from_raw_parts(buffer, len) };
            let mut painted = self.shared.painted.lock().unwrap_or_else(|e| e.into_inner());
            painted.width = width as u32;
            painted.height = height as u32;
            painted.bgra.clear();
            painted.bgra.extend_from_slice(bgra);
            painted.paints += 1;
        }
    }
}

cef::wrap_load_handler! {
    struct ProbeLoadHandler {
        shared: Shared,
    }

    impl LoadHandler {
        fn on_load_end(
            &self,
            _browser: Option<&mut cef::Browser>,
            _frame: Option<&mut cef::Frame>,
            http_status_code: std::os::raw::c_int,
        ) {
            *self.shared.loaded.lock().unwrap_or_else(|e| e.into_inner()) = Some(http_status_code);
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut cef::Browser>,
            _frame: Option<&mut cef::Frame>,
            error_code: Errorcode,
            error_text: Option<&cef::CefString>,
            failed_url: Option<&cef::CefString>,
        ) {
            let text = error_text.map(|t| t.to_string()).unwrap_or_default();
            let url = failed_url.map(|u| u.to_string()).unwrap_or_default();
            *self.shared.failed.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(format!("{error_code:?} {text} ({url})"));
        }
    }
}

cef::wrap_client! {
    struct ProbeClient {
        render_handler: cef::RenderHandler,
        load_handler: cef::LoadHandler,
    }

    impl Client {
        // A field alone reaches nothing: these two are the client's own answers to "who draws
        // this?" and "who hears about the load?", and windowless rendering refuses to create a
        // browser without the first of them ("Windowless rendering requires a
        // CefRenderHandler implementation", in the library's own words).
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render_handler.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load_handler.clone())
        }
    }
}

/// Where this application's Chromium cache belongs. Two copies pointed at one cache collide on it,
/// which Chromium warns about itself at startup (measured while writing the helper).
fn dirs_cache() -> String {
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

struct Args {
    url: String,
    out: String,
    size: (i32, i32),
    seconds: f64,
}

fn parse_args() -> Args {
    let mut args = Args {
        url: String::new(),
        out: String::new(),
        size: PANEL,
        seconds: 10.0,
    };
    let raw = std::env::args().skip(1).collect::<Vec<_>>();
    let mut i = 0;
    while i < raw.len() {
        let flag = raw[i].as_str();
        let value = raw.get(i + 1).cloned();
        match (flag, value) {
            ("--url", Some(v)) => {
                args.url = v;
                i += 2;
            }
            ("--out", Some(v)) => {
                args.out = v;
                i += 2;
            }
            ("--seconds", Some(v)) => {
                args.seconds = v.parse().unwrap_or(args.seconds);
                i += 2;
            }
            ("--size", Some(v)) => {
                if let Some((w, h)) = v.split_once('x')
                    && let (Ok(w), Ok(h)) = (w.parse(), h.parse())
                {
                    args.size = (w, h);
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    args
}

fn main() {
    // Chromium runs its renderer, GPU and utility processes by re-executing this program with
    // --type=..., so execute_process has to be the first thing that happens here: before argument
    // parsing, before the engine is initialised, before anything of ours runs at all.
    let main_args = cef::args::Args::new();
    let exit_code =
        cef::execute_process(Some(main_args.as_main_args()), None, std::ptr::null_mut());
    if exit_code >= 0 {
        std::process::exit(exit_code);
    }

    let args = parse_args();
    if args.url.is_empty() || args.out.is_empty() {
        eprintln!("usage: nextlayer-cef-page --url URL --out PATH [--size WxH] [--seconds N]");
        std::process::exit(2);
    }

    // Configure CEF's API version before anything else touches the library. Until the first
    // cef_api_hash call, cef_api_version() answers -1, and the library's own C-to-C++ adapters
    // dispatch on that number: the first object they are handed (the Client, in
    // browser_host_create_browser_sync) is fatal at -1. The check prints nothing — it is a
    // LOG(FATAL) into Chromium's log, which is off unless a log file or --enable-logging is set —
    // so the symptom is only "the process dies with SIGTRAP as the browser is created".
    // 999999 is the crate's "experimental, unversioned" API, which is how its bindings are
    // generated.
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION, 0);

    let cef_path = std::env::var("CEF_PATH").unwrap_or_default();
    let exe = std::env::current_exe().unwrap_or_default();
    let cache = dirs_cache();
    let settings = cef::Settings {
        no_sandbox: 1,
        windowless_rendering_enabled: 1,
        // The message loop is pumped by this process (do_message_loop_work below), not by CEF
        // running one of its own: this flag is what CEF documents for that arrangement.
        external_message_pump: 1,
        // This same binary is Chromium's helper: that is what makes execute_process above the
        // entry point rather than a formality.
        browser_subprocess_path: exe.to_string_lossy().as_ref().into(),
        resources_dir_path: cef_path.as_str().into(),
        locales_dir_path: format!("{cef_path}/locales").as_str().into(),
        root_cache_path: cache.as_str().into(),
        ..Default::default()
    };
    if cef::initialize(
        Some(main_args.as_main_args()),
        Some(&settings),
        None,
        std::ptr::null_mut(),
    ) == 0
    {
        eprintln!("nextlayer-cef-page: cef::initialize refused to start");
        std::process::exit(1);
    }

    let shared = Shared::default();
    let render_handler = ProbeRenderHandler::new(shared.clone(), args.size);
    let load_handler = ProbeLoadHandler::new(shared.clone());
    let mut client = ProbeClient::new(render_handler, load_handler);

    // Windowless: no window is created for the browser, and every frame arrives through on_paint.
    // The parent handle is 0 — there is no parent, and on Linux CEF only uses it for dialogs and
    // monitor info, neither of which this probe has.
    let mut window_info = cef::WindowInfo::default().set_as_windowless(0);
    window_info.bounds = cef::Rect {
        x: 0,
        y: 0,
        width: args.size.0,
        height: args.size.1,
    };
    let url: cef::CefString = args.url.as_str().into();
    let browser_settings = cef::BrowserSettings::default();
    let browser = cef::browser_host_create_browser_sync(
        Some(&window_info),
        Some(&mut client),
        Some(&url),
        Some(&browser_settings),
        None,
        None,
    );
    let Some(browser) = browser else {
        eprintln!("nextlayer-cef-page: CEF created no browser");
        cef::shutdown();
        std::process::exit(1);
    };
    eprintln!(
        "nextlayer-cef-page: {} at {}x{}, pumping for {} s",
        args.url, args.size.0, args.size.1, args.seconds
    );

    // CEF's message loop is pumped by hand: this process has no run_message_loop and no window to
    // deliver events for, so every callback above arrives from inside do_message_loop_work.
    let deadline = Instant::now() + Duration::from_secs_f64(args.seconds);
    while Instant::now() < deadline {
        cef::do_message_loop_work();
        std::thread::sleep(Duration::from_millis(5));
    }

    let (paints, width, height, lit, mean, ppm) = {
        let painted = shared.painted.lock().unwrap_or_else(|e| e.into_inner());
        let (lit, mean) = painted.summary();
        let ppm = if painted.bgra.is_empty() {
            None
        } else {
            Some(painted.ppm())
        };
        (
            painted.paints,
            painted.width,
            painted.height,
            lit,
            mean,
            ppm,
        )
    };
    let loaded = *shared.loaded.lock().unwrap_or_else(|e| e.into_inner());
    let failed = shared
        .failed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    eprintln!(
        "nextlayer-cef-page: {} paint(s), {}x{} px, lit {:.1} %, mean rgb {:.1}/{:.1}/{:.1}",
        paints,
        width,
        height,
        lit * 100.0,
        mean[0],
        mean[1],
        mean[2]
    );
    eprintln!(
        "nextlayer-cef-page: load {} — {}",
        match loaded {
            Some(code) => format!("ended, http {code}"),
            None => "never ended".to_string(),
        },
        match &failed {
            Some(why) => why.clone(),
            None => "no error".to_string(),
        }
    );

    match ppm {
        Some(ppm) => match std::fs::write(&args.out, &ppm) {
            Ok(()) => eprintln!(
                "nextlayer-cef-page: wrote {} ({} bytes)",
                args.out,
                ppm.len()
            ),
            Err(err) => eprintln!("nextlayer-cef-page: could not write {}: {err}", args.out),
        },
        None => eprintln!("nextlayer-cef-page: nothing was painted; no PPM written"),
    }

    // Closing is a message-loop step too: the browser has to be told, and it then asks its client
    // whether to close. Nothing holds it back here, so pumping once more is enough.
    if let Some(host) = browser.host() {
        host.close_browser(0);
    }
    let close_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < close_deadline && browser.is_valid() != 0 {
        cef::do_message_loop_work();
        std::thread::sleep(Duration::from_millis(5));
    }
    cef::shutdown();
}
