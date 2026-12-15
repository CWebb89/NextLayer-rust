//! The printer's page, rendered by a browser engine we own.
//!
//! Why this crate exists at all: D153 measured that an X11 child surface is presented by the
//! compositor as a window of its own, so a reparented WebKitGTK window pops out of the Device tab no
//! matter where it is placed. CEF renders Chromium into a buffer we own and takes input through its
//! own event API, so no second window can exist (D155).
//!
//! The crate is in two halves, on purpose:
//!
//! - [`PageState`] is what the browser *produced* — the latest frame, its revision, and the last
//!   thing the load said. It holds no CEF types, so a test can drive it with nothing installed
//!   (there is no GPU in this workspace's tests and no CEF in CI: D92's lesson, keep the decision
//!   and the driver call in separate types).
//! - [`PageSurface`] is the driver: one windowless browser, behind the `cef` feature, alive only
//!   while the Device screen is open.
//!
//! Nothing here knows about printers, Moonraker or GPUI. A URL and a size go in; frames and a load
//! state come out.

use std::path::Path;
use std::sync::{Arc, Mutex};

/// The Device panel's pixel size on this machine, as D152 measured it.
///
/// A page laid out at anything else is drawn magnified or squashed, which is why the panel is
/// measured before it is filled.
pub const PANEL: (u32, u32) = (1856, 907);

/// The pid of another live process holding Chromium's profile lock in `dir`, if there is one.
///
/// Chromium's ProcessSingleton writes `SingletonLock` as a symlink to `<hostname>-<pid>`. Two
/// windows sharing one user-data directory collide on it: the second one never starts the engine
/// and used to draw an empty page (D172). Reading the symlink and checking that the pid is alive
/// (and, when `/proc` names it, that it is this same program) turns that into a sentence instead.
/// A stale lock left by a crashed run is not reported: Chromium replaces it itself.
pub fn profile_lock_owner(dir: &Path, me: u32) -> Option<u32> {
    let target = std::fs::read_link(dir.join("SingletonLock")).ok()?;
    let target = target.to_string_lossy();
    let pid: u32 = target.rsplit_once('-')?.1.parse().ok()?;
    if pid == me || pid == 0 {
        return None;
    }
    let proc_dir = Path::new("/proc").join(pid.to_string());
    if !proc_dir.exists() {
        return None;
    }
    // A recycled pid belongs to some other program, not to the window that took the profile.
    // If either comm cannot be read, a live pid in the lock is still the safer answer.
    if let (Ok(owner), Ok(mine)) = (
        std::fs::read_to_string(proc_dir.join("comm")),
        std::fs::read_to_string("/proc/self/comm"),
    ) && owner.trim() != mine.trim()
    {
        return None;
    }
    Some(pid)
}

/// One frame, as Chromium painted it.
#[derive(Clone, Debug)]
pub struct PageFrame {
    /// The page's size in physical pixels — the size it was laid out at, not the panel's.
    pub size: (u32, u32),
    /// BGRA, row-major, stride `width * 4`: the order Chromium hands a windowless browser's paint
    /// to. Kept as an `Arc` because a caller that draws the same frame twice should pay for it once.
    pub bgra: Arc<Vec<u8>>,
    /// Ascends by one on every paint. A caller compares it with what it last drew, so "the same
    /// frame again" costs an integer compare rather than five megabytes of memcmp.
    pub revision: u64,
}

impl PageFrame {
    /// The same frame as RGBA with an opaque alpha, which is what an image view wants.
    ///
    /// Chromium's alpha is not wanted here: a page is not a cut-out, and premultiplied alpha would
    /// darken every antialiased edge against this application's background (measured in the frame
    /// bridge, D152).
    /// This frame as RGBA with an opaque alpha — consuming it, and **in place** when it is the
    /// last reference.
    ///
    /// Taking the frame rather than borrowing it is the point: the caller holds the only copy, so
    /// the channel swap rewrites the buffer it was handed instead of allocating a second 6.7 MB for
    /// every frame the page paints. Mainsail paints 7-13 frames a second at this panel's size, and
    /// that second pass used to run on the window's own thread.
    pub fn into_rgba(self) -> Vec<u8> {
        let mut bytes = match Arc::try_unwrap(self.bgra) {
            Ok(bytes) => bytes,
            // Someone still holds the pixels; only possible if a caller kept a clone.
            Err(shared) => (*shared).clone(),
        };
        for pixel in bytes.as_chunks_mut::<4>().0.iter_mut() {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        bytes
    }
}

/// What the page last said about itself, as the Device screen shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageStatus {
    /// A navigation is under way. Qt's screen shows the word "loading" for exactly this.
    pub loading: bool,
    /// The HTTP status of the last completed load, when there was one.
    pub http: Option<i32>,
    /// Why the last load failed, in the engine's own words. Cleared when a load starts.
    pub error: Option<String>,
    /// The page's own process died, and this is what the engine said about it: the termination
    /// status and the platform's error code. It is not a load failure — the address is fine, the
    /// program that was drawing it is gone — so it is kept apart from `error` (D162).
    pub terminated: Option<Termination>,
}

/// How the page's render process ended, as the engine reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Termination {
    /// CEF's termination status (0 completed, 1 crashed, 2 killed, … — `cef_termination_status_t`).
    pub status: i32,
    /// The platform's own exit code, when there is one.
    pub code: i32,
}

/// The browser's output, and the one place it is kept.
///
/// Cloned cheaply and shared with the CEF handlers, which run on CEF's own threads: every field
/// lives behind one mutex, and nothing here blocks (a paint copies a buffer and returns).
#[derive(Clone, Default)]
pub struct PageState {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    frame: Option<PageFrame>,
    status: PageStatus,
    /// How many frames Chromium has painted, and when the first one landed. A page's own animation
    /// rate is the first thing to measure when a screen holding it feels slow, and it is not a
    /// number a caller can infer from the frames it happens to take.
    paints: u64,
    first_paint: Option<std::time::Instant>,
    /// The last revision handed out, kept apart from the frame: a frame is moved out when a caller
    /// takes it, and counting revisions off the frame present would restart them at every take.
    revision: u64,
    /// Whether the load in flight has already reported a failure. Chromium ends a failed navigation
    /// with `on_load_end(http 0)` — the error page it drew — and that must not read as a success and
    /// wipe the reason it just gave (measured: D162).
    failed_this_load: bool,
    /// What Chromium handed over when it was asked for GPU frames instead of pixels.
    accelerated: AcceleratedFrames,
    /// The popup the page opened over itself: a `<select>`'s list, a date picker. It is a second
    /// surface CEF paints separately, positioned in *view* coordinates.
    popup: Option<PageFrame>,
    popup_revision: u64,
    popup_rect: Option<PopupRect>,
    popup_visible: bool,
    /// How many popup frames arrived, so "the list is drawn" is checkable rather than assumed.
    popup_frames: u64,
}

/// How many device pixels one text line is worth when a wheel event is sent to Chromium.
///
/// A wheel notch arrives as three lines, so a notch is 120 px — Chromium's own default. Measured in
/// D167: a notch of 300 px (this application's old ×100 per line) jumps a page; 120 is what a
/// browser does.
pub const PIXELS_PER_LINE: f32 = 40.0;

/// The size Chromium lays a page out at, given the panel in device pixels and the device scale
/// factor.
///
/// CEF asks for the view rectangle in **DIP** — CSS pixels — and takes the device scale factor
/// separately, so a 1856-pixel-wide panel on a 2x seat is a 928-CSS-pixel page painted at twice the
/// detail. Both numbers here are integers to at least one pixel of the panel.
pub fn layout_size(device: (u32, u32), scale: f32) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let divide = |pixels: u32| ((pixels as f32 / scale).round() as u32).max(1);
    (divide(device.0), divide(device.1))
}
/// A popup the page opened over itself, in the page's own coordinates.
///
/// CEF reports the rectangle in *view* coordinates (`cef_render_handler.h`: "the new location and
/// size in view coordinates"), which is exactly the space this application's clicks are in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopupRect {
    /// Left edge, in page pixels.
    pub x: i32,
    /// Top edge, in page pixels.
    pub y: i32,
    /// Width of the popup's own surface.
    pub width: u32,
    /// Height of the popup's own surface.
    pub height: u32,
}

/// GPU frames Chromium handed over, and the shape of the first one.
///
/// A count of zero is the answer "this engine on this machine renders in software", which is a fact
/// worth having: it decides whether the accelerated path is worth any code at all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AcceleratedFrames {
    /// How many accelerated frames arrived.
    pub count: u64,
    /// The first frame's shape in words: planes, modifier, format, size.
    pub shape: Option<String>,
}

impl std::fmt::Debug for PageState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.lock();
        f.debug_struct("PageState")
            .field("size", &inner.frame.as_ref().map(|frame| frame.size))
            .field(
                "revision",
                &inner.frame.as_ref().map(|frame| frame.revision),
            )
            .field("status", &inner.status)
            .finish()
    }
}

impl PageState {
    /// A frame was painted. `bgra` must be exactly `size.0 * size.1 * 4` bytes — anything else is
    /// not a frame, and storing it would hand a caller a picture whose stride is a lie.
    pub fn put_frame(&self, size: (u32, u32), bgra: &[u8]) {
        let (width, height) = (size.0 as usize, size.1 as usize);
        if width == 0 || height == 0 || bgra.len() != width * height * 4 {
            return;
        }
        let mut inner = self.lock();
        // A dead render process still gets asked to paint, and answers with nothing but background.
        // Drawing that would replace a real picture with a blank one (D163).
        if inner.status.terminated.is_some() {
            return;
        }
        inner.revision = inner.revision.saturating_add(1);
        let revision = inner.revision;
        inner.paints += 1;
        inner
            .first_paint
            .get_or_insert_with(std::time::Instant::now);
        inner.frame = Some(PageFrame {
            size,
            bgra: Arc::new(bgra.to_vec()),
            revision,
        });
    }

    /// Store a popup frame. Same contract as `put_frame`, on the second surface CEF paints.
    pub fn put_popup_frame(&self, size: (u32, u32), bgra: &[u8]) {
        let (width, height) = (size.0 as usize, size.1 as usize);
        if width == 0 || height == 0 || bgra.len() != width * height * 4 {
            return;
        }
        let mut inner = self.lock();
        inner.popup_revision = inner.popup_revision.saturating_add(1);
        let revision = inner.popup_revision;
        inner.popup_frames += 1;
        inner.popup = Some(PageFrame {
            size,
            bgra: Arc::new(bgra.to_vec()),
            revision,
        });
    }

    /// Show or hide the popup.
    pub fn set_popup_visible(&self, visible: bool) {
        self.lock().popup_visible = visible;
    }

    /// Move the popup, in view coordinates.
    pub fn set_popup_rect(&self, rect: PopupRect) {
        self.lock().popup_rect = Some(rect);
    }

    /// Where the popup is, when the page has one.
    pub fn popup_rect(&self) -> Option<PopupRect> {
        self.lock().popup_rect
    }

    /// Whether the page says the popup is showing.
    pub fn popup_visible(&self) -> bool {
        self.lock().popup_visible
    }

    /// How many popup frames arrived.
    pub fn popup_frames(&self) -> u64 {
        self.lock().popup_frames
    }

    /// The newest popup frame, handed over, if it is newer than what the caller has drawn.
    pub fn popup_since(&self, seen: u64) -> Option<PageFrame> {
        let mut inner = self.lock();
        if inner.popup_revision <= seen || !inner.popup_visible {
            return None;
        }
        inner.popup.take()
    }

    /// The newest frame, handed over rather than borrowed, if it is newer than the revision the
    /// caller has already drawn.
    ///
    /// It is *taken*: the caller becomes the only holder, which is what lets an image view convert
    /// in place instead of copying. A frame nobody draws is a frame lost, and that is the right
    /// trade for a screen that draws every frame it is given — a page paints again.
    pub fn frame_since(&self, seen: u64) -> Option<PageFrame> {
        let mut inner = self.lock();
        if inner.revision <= seen {
            return None;
        }
        inner.frame.take()
    }

    /// The size the browser is painting at, once it has painted at all.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.lock().frame.as_ref().map(|frame| frame.size)
    }

    /// Record one accelerated frame, and the shape of the first.
    pub fn note_accelerated(&self, shape: impl FnOnce() -> String) {
        let mut inner = self.lock();
        inner.accelerated.count += 1;
        if inner.accelerated.shape.is_none() {
            inner.accelerated.shape = Some(shape());
        }
    }

    /// What the engine handed over on the GPU path, if it was asked for it.
    pub fn accelerated_frames(&self) -> AcceleratedFrames {
        self.lock().accelerated.clone()
    }

    /// How many frames were painted, and over how long: the page's own rate, not the rate a
    /// caller drew at.
    pub fn paint_stats(&self) -> (u64, f64) {
        let inner = self.lock();
        let seconds = inner
            .first_paint
            .map(|first| first.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        (inner.paints, seconds)
    }

    /// The load's own state: loading, HTTP status, error.
    pub fn status(&self) -> PageStatus {
        self.lock().status.clone()
    }

    /// A navigation started.
    ///
    /// It does **not** clear an error: Chromium fires this more than once around a failed load (and
    /// again as the error page itself commits), so clearing here wiped the reason before the screen
    /// could show it — measured: a refused connection stayed "loading" for forty seconds with no
    /// sentence (D162). The error is cleared where it belongs: by a caller asking for a new address
    /// (`navigate`, `reload`) and by a load that ends successfully.
    pub fn begin_load(&self) {
        let mut inner = self.lock();
        inner.status.loading = true;
        // A person who asks again after a crash is asking the engine to start again: the notice
        // belongs to the process that died, and the next load is a new one.
        inner.status.terminated = None;
    }

    /// The engine is no longer loading anything. It is not a success and not a failure: a refused
    /// connection ends its load this way, with no `on_load_end` and no error of its own (measured:
    /// D162), so the word "loading" has to stop here or it never stops.
    pub fn finish_loading(&self) {
        self.lock().status.loading = false;
    }

    /// A load finished, with the status the server answered (0 when CEF has none to give).
    pub fn end_load(&self, http: i32) {
        let mut inner = self.lock();
        inner.status.loading = false;
        inner.status.http = Some(http);
        inner.status.terminated = None;
        // A load that ended after reporting a failure ended *as* the error page Chromium drew for
        // it, and keeping that sentence is the whole point of showing one. A load that ended with a
        // real HTTP status ended well and does clear it — that is the one case Qt clears on too
        // (`DeviceView.qml:236`), and it is what a reload that works looks like.
        if http > 0 || !inner.failed_this_load {
            inner.status.error = None;
        }
        inner.failed_this_load = false;
    }

    /// The page's render process died. Its frames stop arriving, so the failure is recorded where
    /// the screen can say so instead of leaving a still picture that looks alive.
    pub fn terminate(&self, status: i32, code: i32) {
        let mut inner = self.lock();
        inner.status.loading = false;
        inner.status.terminated = Some(Termination { status, code });
        // The process that was drawing is gone, and what Chromium hands back afterwards is an empty
        // surface. A caller that already holds a frame must keep drawing it: a blank rectangle is
        // less informative than the last real picture beside a sentence that says why it stopped
        // (D163). A reload clears this, and frames flow again.
        inner.frame = None;
        // A list cannot outlive the page that opened it.
        inner.popup = None;
        inner.popup_visible = false;
    }

    /// The render process is alive again (a reload started, or the engine restarted it).
    pub fn revive(&self) {
        self.lock().status.terminated = None;
    }

    /// A caller asked for a new address: whatever the last load said no longer describes the screen.
    pub fn begin_navigation(&self) {
        let mut inner = self.lock();
        inner.status.error = None;
        inner.status.terminated = None;
        inner.failed_this_load = false;
    }

    /// A load failed. The engine's sentence is kept as it came.
    pub fn fail(&self, why: impl Into<String>) {
        let mut inner = self.lock();
        inner.status.loading = false;
        inner.status.error = Some(why.into());
        inner.failed_this_load = true;
    }

    /// A mutex poisoned by a panicking handler still holds the last good frame: taking the frame is
    /// worth more than the panic, and the panic has already been reported where it happened.
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(feature = "cef")]
mod surface;

#[cfg(feature = "cef")]
pub use surface::{PageSurface, shutdown, warm_up};

/// Is this process one of Chromium's helpers, and if so what does it exit with?
///
/// Call this **first thing** in main, before argument parsing, logging or any window: Chromium's
/// renderer, GPU and utility processes are this same binary re-executed with --type=..., and a
/// helper that becomes a second copy of the application is the mistake D153 already paid for once.
/// Nothing back means "carry on, you are the application".
#[cfg(feature = "cef")]
pub fn run_as_helper() -> Option<i32> {
    let args = cef::args::Args::new();
    let code = cef::execute_process(Some(args.as_main_args()), None, std::ptr::null_mut());
    (code >= 0).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame's bytes, counted out so a test can tell one pixel from another.
    fn bytes_for(size: (u32, u32)) -> Vec<u8> {
        (0..size.0 * size.1 * 4).map(|byte| byte as u8).collect()
    }

    #[test]
    fn a_wheel_notch_is_three_lines_and_a_hundred_and_twenty_pixels() {
        // GPUI's X11 backend sends three lines per notch; Chromium wants pixels.
        assert_eq!(3.0 * crate::PIXELS_PER_LINE, 120.0);
        // The sign is the same in both spaces: a notch down arrives negative from GPUI, and a
        // negative wheel delta scrolls down in Chromium — so nothing negates it on the way.
        let notch_down_lines: f32 = -3.0;
        assert_eq!(notch_down_lines * crate::PIXELS_PER_LINE, -120.0);
    }

    #[test]
    fn a_page_is_laid_out_in_css_pixels_not_device_pixels() {
        // The panel is measured in device pixels; CEF wants DIP (D165).
        assert_eq!(crate::layout_size((1856, 907), 1.0), (1856, 907));
        assert_eq!(crate::layout_size((1856, 907), 2.0), (928, 454));
        assert_eq!(crate::layout_size((1856, 907), 1.5), (1237, 605));
        // A panel too small to divide still has a pixel of page in it.
        assert_eq!(crate::layout_size((1, 1), 2.0), (1, 1));
        // A nonsensical scale is not a reason to lay a page out at zero.
        assert_eq!(crate::layout_size((800, 600), 0.0), (800, 600));
        assert_eq!(crate::layout_size((800, 600), f32::NAN), (800, 600));
    }

    #[test]
    fn a_dead_render_process_does_not_replace_the_last_picture() {
        let state = PageState::default();
        state.put_frame((2, 1), &[1, 2, 3, 4, 5, 6, 7, 8]);
        let drawn = state.frame_since(0).expect("a picture to draw");
        state.set_popup_visible(true);
        state.put_popup_frame((2, 1), &[9, 9, 9, 9, 9, 9, 9, 9]);

        state.terminate(2, 139);
        assert!(!state.popup_visible(), "a list cannot outlive its page");
        assert!(
            state.popup_since(0).is_none(),
            "nor be handed out after the page died"
        );

        // What Chromium paints next is an empty surface. It must not reach the screen.
        state.put_frame((2, 1), &[1, 1, 1, 255, 1, 1, 1, 255]);
        assert!(
            state.frame_since(drawn.revision).is_none(),
            "a blank surface is not a new picture"
        );

        // A reload is a new page, and paints count again.
        state.begin_navigation();
        state.put_frame((2, 1), &[1, 1, 1, 255, 1, 1, 1, 255]);
        assert!(
            state.frame_since(drawn.revision).is_some(),
            "the page after a reload paints again"
        );
    }

    #[test]
    fn a_popup_is_only_handed_out_while_it_is_showing() {
        let state = PageState::default();
        state.set_popup_rect(PopupRect {
            x: 20,
            y: 119,
            width: 320,
            height: 95,
        });
        state.put_popup_frame((2, 1), &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(
            state.popup_since(0).is_none(),
            "a list nobody opened is not drawn"
        );
        assert_eq!(
            state.popup_rect(),
            Some(PopupRect {
                x: 20,
                y: 119,
                width: 320,
                height: 95
            }),
            "the rectangle is in page coordinates"
        );

        state.set_popup_visible(true);
        let frame = state.popup_since(0).expect("the list, once shown");
        assert_eq!(frame.size, (2, 1));
        assert_eq!(state.popup_frames(), 1);
        assert!(
            state.popup_since(frame.revision).is_none(),
            "a popup frame is handed out once"
        );

        state.set_popup_visible(false);
        state.put_popup_frame((2, 1), &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(
            state.popup_since(0).is_none(),
            "a closed list paints nothing"
        );
    }

    #[test]
    fn accelerated_frames_count_and_keep_the_first_shape() {
        let state = PageState::default();
        assert_eq!(
            state.accelerated_frames().count,
            0,
            "nothing handed over yet"
        );
        state.note_accelerated(|| "1 plane, modifier 0x1".to_owned());
        state.note_accelerated(|| "should not replace the first".to_owned());
        let frames = state.accelerated_frames();
        assert_eq!(frames.count, 2);
        assert_eq!(frames.shape.as_deref(), Some("1 plane, modifier 0x1"));
    }

    #[test]
    fn a_frame_is_handed_out_once_per_revision() {
        let state = PageState::default();
        assert!(state.frame_since(0).is_none(), "nothing painted yet");

        state.put_frame((2, 1), &bytes_for((2, 1)));
        let first = state.frame_since(0).expect("the first frame");
        assert_eq!(first.revision, 1);
        assert_eq!(first.size, (2, 1));
        assert!(state.frame_since(0).is_none(), "a frame is handed out once");

        state.put_frame((2, 1), &bytes_for((2, 1)));
        let second = state.frame_since(1).expect("the second frame");
        assert_eq!(second.revision, 2);
    }

    #[test]
    fn a_frame_of_the_wrong_length_is_not_a_frame() {
        let state = PageState::default();
        state.put_frame((2, 2), &[0; 15]);
        state.put_frame((0, 4), &[]);
        assert!(state.frame_since(0).is_none());
        assert_eq!(state.size(), None);
    }

    #[test]
    fn rgba_is_bgra_with_an_opaque_alpha() {
        let state = PageState::default();
        // Two pixels: (b, g, r, a) = (1, 2, 3, 4) and (5, 6, 7, 8).
        state.put_frame((2, 1), &[1, 2, 3, 4, 5, 6, 7, 8]);
        let frame = state.frame_since(0).expect("a frame");
        assert_eq!(frame.into_rgba(), vec![3, 2, 1, 255, 7, 6, 5, 255]);
    }

    #[test]
    fn a_load_that_ends_clears_loading_and_keeps_the_status() {
        let state = PageState::default();
        state.begin_load();
        assert!(state.status().loading);
        state.end_load(200);
        let status = state.status();
        assert!(!status.loading);
        assert_eq!(status.http, Some(200));
        assert_eq!(status.error, None);
    }

    #[test]
    fn an_error_describes_the_page_until_a_new_address_is_asked_for() {
        let state = PageState::default();
        state.begin_load();
        state.fail("ERR_NAME_NOT_RESOLVED host did not resolve");
        let failed = state.status();
        assert!(!failed.loading);
        assert_eq!(
            failed.error.as_deref(),
            Some("ERR_NAME_NOT_RESOLVED host did not resolve")
        );

        // Chromium fires `on_loading_state_change` again around a failed load, and again as its own
        // error page commits. Clearing the reason there wiped it before the screen could show it
        // (measured: D162), so a load *starting* is not what clears an error.
        state.begin_load();
        assert_eq!(
            state.status().error.as_deref(),
            Some("ERR_NAME_NOT_RESOLVED host did not resolve"),
            "a load starting is not a new address"
        );

        // Nor does the end of that load: CEF ends a failed navigation with http 0 (its error page).
        state.end_load(0);
        assert_eq!(
            state.status().error.as_deref(),
            Some("ERR_NAME_NOT_RESOLVED host did not resolve"),
            "an error page ending is not a success"
        );

        // Asking for an address is.
        state.begin_navigation();
        assert_eq!(
            state.status().error,
            None,
            "a new address is not the old failure"
        );
    }

    #[test]
    fn a_successful_load_clears_the_error() {
        let state = PageState::default();
        state.fail("ERR_CONNECTION_REFUSED (http://127.0.0.1:1/)");
        state.begin_load();
        state.end_load(200);
        assert_eq!(state.status().error, None);
        assert_eq!(state.status().http, Some(200));
    }

    fn lock_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nextlayer-page-lock-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("a temp dir");
        dir
    }

    #[test]
    fn a_profile_lock_names_the_other_window_holding_it() {
        let dir = lock_dir("live");
        let me = std::process::id();
        std::os::unix::fs::symlink(format!("host-{me}"), dir.join("SingletonLock"))
            .expect("the lock symlink");
        // This process is alive and is this program: from another window it is the owner.
        assert_eq!(crate::profile_lock_owner(&dir, 0), Some(me));
        // This window itself is not "another" window.
        assert_eq!(crate::profile_lock_owner(&dir, me), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_or_unrelated_profile_lock_is_not_another_window() {
        let dir = lock_dir("stale");
        std::os::unix::fs::symlink("my-host-4294967295", dir.join("SingletonLock"))
            .expect("the lock symlink");
        assert_eq!(crate::profile_lock_owner(&dir, 0), None);
        let _ = std::fs::remove_file(dir.join("SingletonLock"));
        std::os::unix::fs::symlink("no-pid-here", dir.join("SingletonLock"))
            .expect("the lock symlink");
        assert_eq!(crate::profile_lock_owner(&dir, 0), None);
        assert_eq!(
            crate::profile_lock_owner(&lock_dir("missing"), 0),
            None,
            "no lock file is no other window"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_terminated_page_says_so_until_a_reload() {
        let state = PageState::default();
        state.terminate(2, 139);
        let status = state.status();
        assert_eq!(
            status.terminated.map(|end| (end.status, end.code)),
            Some((2, 139))
        );
        assert!(!status.loading, "a dead process is not loading");
        state.begin_navigation();
        assert_eq!(
            state.status().terminated,
            None,
            "a reload starts a new page"
        );
    }
}
