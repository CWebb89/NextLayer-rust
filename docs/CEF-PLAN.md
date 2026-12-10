# CEF plan (D153's conclusion; D155 is the probe that proves it renders)

Why: D153's third pass measured that an X11 child surface is presented by the
compositor as its own window, so the Device page pops out of the tab. CEF renders
into a texture we own and takes input through its own event API: no second window
can exist.

Steps, in order:

1. Pin the crate. `cef = "143" ` (tauri-apps/cef-rs), features `accelerated_osr`.
   The crate needs a CEF distribution; `cargo run -p export-cef-dir -- --force
   $HOME/.local/share/cef` lays it out once, and `CEF_PATH`, `LD_LIBRARY_PATH`
   and `PATH` point at it. Add all three to `~/.config/fish/config.fish` so a
   fresh shell builds without ceremony.

2. New crate `crates/nextlayer-page` (not an app: the Device screen is its only
   client). It owns: the CEF subprocess (a `cdylib` helper target, required by
   the sandbox), one browser per Device screen, a wgpu texture the size of the
   panel, and the input entry points.

3. Device screen: draw the texture exactly where D152 draws the frame image
   (`gpui::img(gpui::ImageSource::Render(...))` already works, and the canvas
   that measures the panel already exists). Delete the X11 reparent path and the
   `--x11` default; the frame bridge stays only as the no-CEF fallback.

4. Input: pointer down/up/move -> `browser_host.send_mouse_click_event` /
   `send_mouse_move_event`, wheel -> `send_scroll_event`, keys ->
   `send_key_event`, and focus -> `send_focus_event`. The Device screen already
   receives these events and maps window pixels to panel pixels.

5. Status: `on_loading_state_change` -> the same "loading" word and error line
   the screen already shows; `on_render_process_terminated` -> the notice Qt
   prints for the same event.

6. Verify: `tools/nl-cockpit start`, `mode device`, photograph, then click
   CONSOLE in Mainsail's drawer and confirm the page navigates to /console —
   the same test D153 used, so the two engines are compared on one measurement.

Sizes, measured on this machine: orca-slicer-bin installs 623.66 MiB; our release
binary is 48.4 MB; CEF adds a 200-300 MB build download and a 150-250 MB shipped
library, which a package would carry the way Orca carries wxWidgets.

## API facts found in cef-158.1.0+158.0.7 (do not re-derive)

Signatures read out of the crate's own bindings:

- `cef::execute_process(Option<&MainArgs>, Option<&mut App>, *mut u8) -> i32`
  — `-1` (or < 0) means "not a subprocess, continue"; `>= 0` is the helper's exit code.
- `cef::args::Args::new()` then `.as_main_args()`; `MainArgs` itself is private.
- `cef::initialize(Some(&MainArgs), Some(&Settings), Option<&mut App>, *mut u8) -> i32`
  (the settings are read, not written: a plain `&Settings` is what the signature takes),
  `0` = refused. Settings fields used: `no_sandbox`, `windowless_rendering_enabled`,
  `browser_subprocess_path`, `resources_dir_path`, `locales_dir_path`, `root_cache_path`
  (all required on Linux; missing resources fails silently).
- `cef::browser_host_create_browser_sync(Option<&WindowInfo>, Option<&mut Client>,
  Option<&CefString /*url*/>, Option<&BrowserSettings>, Option<&mut DictionaryValue>,
  Option<&mut RequestContext>) -> Browser`.
- `WindowInfo::default().set_as_windowless(parent_handle)` sets
  `windowless_rendering_enabled = 1` and `runtime_style = ALLOY`; `bounds: Rect { x, y, width,
  height }` carries the view size.
- `cef::wrap_render_handler! { struct R { <fields> } impl RenderHandler { ... } }` — the macro
  takes only `struct Name { fields } impl Trait { fns }`, fields become constructor arguments,
  and the generated `R::new(field, ...)` returns a `cef::RenderHandler`. Handler methods override
  the `Impl<X>` trait methods, which are named with an `on_`/`view_rect` spelling in
  `src/bindings/x86_64_unknown_linux_gnu.rs` (search `impl_cef_render_handler_t`), NOT in
  `src/render_handler.rs` (that file does not exist).
- `ImplRenderHandler::on_paint(&self, browser, type_: PaintElementType, dirty_rects: Option<&[Rect]>,
  buffer: *const u8, width: i32, height: i32)` — BGRA, stride `width * 4`.
- `cef::do_message_loop_work()` pumps one iteration; call it in a loop.
- `cef::wrap_client! { struct C { render_handler: RenderHandler } impl Client { ... } }` — a
  field is only a constructor argument. `get_render_handler` answers from the `fn
  render_handler(&self) -> Option<RenderHandler>` declared **inside the impl block**; a client
  that declares no such method is a client with no render handler, and windowless rendering
  refuses it by name ("Windowless rendering requires a CefRenderHandler implementation"). The
  same holds for every other handler.
- `cef::api_hash(cef::sys::CEF_API_VERSION, 0)` must be the first call into the library, before
  `initialize`. It is what *configures* the API version; until it happens `cef_api_version()`
  answers `-1`, and the library's C-to-C++ adapters dispatch on that number. The first object
  handed across the boundary (the `Client`, inside `browser_host_create_browser_sync`) then dies
  in a `LOG(FATAL)` that prints nothing — no message, no log line, only SIGTRAP in the middle of
  browser creation. `CEF_API_VERSION` is `999999` in this crate (its bindings are the unversioned
  ones), which is above every numbered struct version, so the current layouts are used.
- `ImplRenderHandler::view_rect` and `screen_info` are what make the page the size it was asked
  for: write `rect.width/height` from the desired size and answer `device_scale_factor = 1.0`
  (set `ScreenInfo.size` to `size_of::<ScreenInfo>()`). Measured: 1856x907 in, 1856x907 painted
  out, byte-identical across two runs.

## Step 0: the probe renders — landed 2026-12-09

`crates/nextlayer-page/src/bin/nextlayer-cef-page.rs` (probe, `required-features = ["cef"]`):
windowless browser at 1856x907, `on_paint` copies the buffer, `do_message_loop_work` in a loop for
N seconds, the last frame written as PPM (`P6`, RGB). It reports paints, size, lit share, the mean
colour and the load's HTTP status, because "CEF said nothing" is also what a blank page says.

Measured on this machine, two runs:

- a local test page: **1 paint, 1856x907, mean rgb 19.9/53.3/86.0** against a `#123456` background
  (18/52/86) — the exact page, byte-identical PPM across two runs;
- `http://<the owner's Voron>/` (Mainsail, dark theme): **217 paints, 1856x907, load ended http 200**,
  the dominant colours `#1e1e1e` / `#272727` / `#121212` (`#121212` is the page's own
  `theme-color`) and 2 988 distinct colours in the frame. Capture:
  `/tmp/screenshot-2026-12-09_cef-mainsail.png`; nothing was opened on screen — the compositor was
  not asked for a window.

So the question this step existed to answer is answered yes: a page renders into memory we own, at
the panel's own size, with no second window.

The CEF code is behind `--features cef`, so `tools/nl-build gate` does not compile it. The command
that does, and what a change to it must pass:

```fish
set -x CEF_PATH $HOME/.local/share/cef
cargo clippy -p nextlayer-page --features cef --all-targets -- -D warnings
cargo run  -p nextlayer-page --features cef --bin nextlayer-cef-page -- \
    --url http://127.0.0.1:8080/ --out /tmp/page.ppm --seconds 6
```

## Step 1: the surface owns the browser — landed 2026-12-09

`crates/nextlayer-page/src/lib.rs` is the half with no CEF in it: `PageState` keeps the last frame,
its `revision` and the load's state (`loading`, `http`, `error`), and `PageFrame::rgba()` turns
Chromium's BGRA into the opaque RGBA an image view wants. `src/surface.rs` (behind `cef`) is the
driver: `PageSurface::open(url, size)`, `take_frame()`, `status()`, `resize()`, `navigate()`,
`reload()`.

Two settings are the arrangement:

- **`multi_threaded_message_loop`**. CEF runs the browser process's own UI thread, so this
  application never pumps a message loop and nothing here has to be called from GPUI's thread —
  which matters, because a GUI's frame callback is the wrong place to hand CEF its work. The price
  is that callbacks arrive on CEF threads (all shared state is behind one mutex) and that
  `CreateBrowserSync` is no longer legal: the browser is created asynchronously and its handle
  arrives through `LifeSpanHandler::on_after_created`.
- **`take_frame()` answers by revision.** A tick that finds the same frame costs an integer compare;
  only a genuinely new frame allocates.

Accept, measured: five unit tests on `PageState` (the revision handoff, a wrong-length buffer is not
a frame, BGRA→RGBA, a finished load, an error that outlives nothing) pass **with and without** the
feature; the probe is now this API and writes the **same PPM bytes** as the pre-surface probe for the
local page; 20 s of Mainsail gave **190 frames taken, 1856x907, http 200**; and a missing `CEF_PATH`
answers "CEF_PATH is not set, so the page engine has no resources to load" rather than crashing.

## Step 1b: the verbs, checked by their effect — landed 2026-12-09

A library that compiles is not a library that works, so `--selftest` drives every verb of
`PageSurface` against the real browser and prints one verdict per verb. `tools/page-fixture` serves
the three pages the checks need (a fixed blue one, and one whose colour changes on every request, so
a second request cannot be mistaken for the first one's frame):

    tools/page-fixture 18080 &
    cargo run -p nextlayer-page --features cef --bin nextlayer-cef-page -- \
        --selftest --url http://127.0.0.1:18080/a.html \
        --then http://127.0.0.1:18080/tick.html --out /tmp/page.ppm

     PASS open — 1856x907 painted after 80 ms
     PASS resize — repainted at 1000x600
     PASS navigate — http Some(200), no error
     PASS navigate — the picture changed at 1000x600: mean rgb 20/54/87 → 111/31/141
     PASS reload — settled (http Some(200), no error)
          reload — repainted: mean rgb 111/31/141 → 151/31/111
     PASS error — ERR_CONNECTION_REFUSED (http://127.0.0.1:18099/)

The fixture's own log shows **two** `GET /tick.html` lines, which is the independent half of the
reload check: the second request left the machine.

Two things this found, which is the point of writing it:

- **A cancelled load is not an error.** Every navigation aborts the one before it and CEF reports
  that as `ERR_ABORTED` *against the address being left*. Passed on, the Device screen would paint an
  error line under a page that is loading perfectly well; here it made the dead-host check pass on the
  wrong failure — a green tick that meant nothing. `on_load_error` now drops `ERR_ABORTED`.
- **`http://127.0.0.1:1/` fails as `ERR_UNSAFE_PORT`**, not as a connection failure, so the check
  would have passed while testing a different rule. The dead host is now a high port
  (`18099`) that Chromium will happily try.

## Step 2: the page is drawn in the Device tab — landed 2026-12-09 (D158)

`apps/nextlayer-desktop` gained the `cef` feature, `main()` calls `run_as_helper()` before it reads
argv, `apps/nextlayer-desktop/src/page.rs` became the screen's one page API over two engines, and
input went through CEF's own event API (focus, move, click, wheel, keys). `page info` reports `now`,
the address the page is showing.

Proved on the owner's Voron 2.4: `tools/nl-cockpit start --features cef`, `cmd device`,
`cmd "page info"` → `page 1856x907 at 1856x907 … now http://HOST/`; `cmd "page click 27 178"` →
`now http://HOST/console` — Mainsail's own router moved after a press through CEF. `hyprctl
clients` listed no window of ours while it ran. Captures: `/tmp/cef-device2.png` (the dashboard) and
`/tmp/screenshot-2026-12-09_cef-console-2.png` (the console); their PSNR is 19.65 dB.

## Step 3: the engine follows the machine — landed 2026-12-09 (D159)

`tools/nl-run` and `tools/nl-cockpit start` add `--features cef` when `CEF_PATH` exists, `--bridge`
forces the WebKit bridge, and the application prints `page engine …` at startup so a capture says
which one it is. The gate still builds without the feature (CI and a clone need no CEF).

Wayland was the other half of this step and the measurement refused it: with Mainsail's dashboard
painting ~9 frames a second, X11 costs **9.8 %** of one core and Wayland **38.6 %**, both idle under
1 % with the page closed. X11 stays the default, `--wayland` stays available, and the reason is
recorded as performance rather than as a surface that must be hosted (D159).

**The rate is the real complaint.** 7-13 frames a second is Chromium rasterising 1856x907 in
software; our plumbing answers a click in 82-200 ms on ordinary pages. That makes accelerated OSR the
next piece of work rather than a deferred optimisation.

## Step 4: accelerated OSR, measured — 2026-12-09 (D160)

**The frames exist, and they cannot be drawn here.** With `WindowInfo::shared_texture_enabled = 1`
and `--ozone-platform=x11`, CEF 158 hands over a DMA-BUF on this machine (one plane, BGRA8888,
1856x907, stride 7680, modifier `0x0100000000000001` = i915 X_TILED). Without the ozone switch it
hands over nothing at all, and suppresses `on_paint` while it does — a blank page and no error.
Importing that buffer needs `VK_EXT_image_drm_format_modifier`, which wgpu-hal 29 does not enable;
the `VULKAN_EXTERNAL_MEMORY_DMA_BUF` feature exists only in wgpu-types 30, and GPUI-CE 0.3.0 pins wgpu
29.0.3. Blocked upstream, and recorded rather than worked around.

**It was not the win anyway.** Same page, same size, ten seconds: accelerated **141 frames**, software
**158**. Both deliver what Mainsail repaints. Through the window, five seconds of continuous scrolling
moved the page from **12.5 fps idle to 28.0 fps** — software OSR at 1856x907 is good for ~30 fps when
the content asks for it. So the "7-13 fps" of D159 is the page's own update rate, and what the owner
feels as slow is Mainsail's cost, not this project's frame path.

Reproduce the frame shape:

    set -x CEF_PATH $HOME/.local/share/cef
    set -x LD_LIBRARY_PATH $CEF_PATH $CEF_PATH/lib
    cargo run -p nextlayer-page --features cef --bin nextlayer-cef-page -- \
        --url http://printer/ --size 1856x907 --seconds 10 --accelerated --ozone-platform=x11

**Unblocking condition, if it is ever wanted:** a GPUI-CE that draws with wgpu 30, or one that lets an
application add Vulkan device extensions. Then `osr_texture_import` is usable as written.

## Step 5: popups — landed 2026-12-10 (D161)

A `<select>` in the printer's page was invisible: CEF paints it into its own surface and the screen
dropped every paint that was not the view. `on_popup_show`/`on_popup_size`/`type = POPUP` now feed a
second surface in the engine (`PageSurface::popup()`, `take_popup()`) and a second rectangle in the
screen, at the page's own coordinates.

Proven by the page's own reaction, not by a rectangle appearing:

    page go http://127.0.0.1:18089/popup/select.html
    page click 160 100   ->  popup 320x95 at 20,119
    page click 160 190   ->  now …/select.html#gamma, no popup   (the press went into the list)

and by the capture: open-versus-closed differs in a 322x138 region at screen (42, 218) whose mean
colour goes 97/97/97 -> 224/201/184. Script: `/tmp/popup-test.sh`, page: a local `<select>` whose
`onchange` sets `location.hash` so the choice is checkable from `page info` alone.

Not yet seen: a select from Mainsail's own settings screen — same code path, but nobody has opened one.

## Step 6: the page's own state — landed 2026-12-10 (D162)

Three of Qt's sentences now exist, and two bugs in the load state fell out of writing them:

- the **loading** word is the *page's* load (`PageSurface::status().loading`), not the Moonraker
  refresh it had been watching;
- a **failed load** replaces the page with Qt's centred panel (`cloud_off`, "<address> did not
  answer", the engine's reason, Try again), in `page_failure_panel` / `Shell::retry_page`;
- a **dead render process** writes "the device page stopped (status N, code M)" into the status line
  (`PageStatus::terminated`, `on_render_process_terminated`).

The bugs: `begin_load` cleared the error (Chromium re-fires it around a failed load, so the reason
was wiped — forty seconds of "loading" with no word about the failure), and `end_load` cleared it too
(a failed navigation ends with `http 0` as the error page commits). Both are fixed and tested;
`NEXTLAYER_PAGE_TRACE=1` is what found them and stays in the crate.

```fish
set -x NEXTLAYER_PAGE_TRACE 1
tools/nl-cockpit cmd "page go http://127.0.0.1:45871/"   # nothing listening
tools/nl-cockpit cmd "page info"                          # error "ERR_CONNECTION_REFUSED (…)"
tools/nl-cockpit cmd "page go chrome://crash"
tools/nl-cockpit cmd "page info"                          # the device page stopped (status 2, code 139)
```

Known difference: after a crash Chromium's surface comes back blank and this draws that blank
rectangle, where Qt keeps the last frame.

## Step 7: a dead page keeps its last picture — landed 2026-12-10 (D163)

The blank-white rectangle after a crash is gone. The rule lives in the engine: `terminate` drops the
pending frame and the popup, `put_frame` ignores paints while terminated (a dead renderer is still
asked to paint, and answers with background), and `begin_navigation` clears it so frames flow again
when a person asks for the page once more.

Measured with Mainsail up and `page go chrome://crash`: the page area's mean colour stays
**35.8/35.1/36.1** through the crash, against **249.7/249.1/248.9** before the fix — the last good
frame beside a status line that says `the device page stopped (status 2, code 139)`.

## Step 8: is a select in Mainsail's settings visible? — answered 2026-12-10 (D164)

There is no such select. Asked through a new control verb rather than by clicking at guesses:

    page eval "document.querySelectorAll('select').length"    -> 0 on /, /console, /files,
                                                                    /history, /heightmap, /config
    page eval "document.querySelectorAll('.v-select').length"  -> 1 on /files and /history

Mainsail's dropdowns are Vue components painted into the page — they were never invisible, and the
popup surface of D161 is not the mechanism they use. What D161 fixed is the *native* control (and
Chromium's own UI), which is why `fixtures/pages/select.html` stays the test for it: it is the only
place this project can produce one on demand.

`page eval` splices an expression (it must not use `eval`: Mainsail's CSP has no
`unsafe-eval`), writes the result into the page's `location.hash`, and `page info` prints it. It is how
the button table in D164 was counted — no picture read, no click guessed.

## Step 9: the device scale factor — landed 2026-12-10 (D165)

`screen_info` no longer answers 1.0 by hand. CEF wants the view rectangle in **DIP** (CSS pixels) and
the scale factor separately, so the panel's device pixels are divided by the window's scale for the
layout and painted back at full size. The rule is one tested function,
`nextlayer_page::layout_size`.

The window's scale is measured where the page's bounds are measured (`window.scale_factor()`) and
applied by the page ticker when it changes, with `notify_screen_info_changed()` + `was_resized()` to
make Chromium ask again.

Checked by forcing it, since this seat is 1x:

    NEXTLAYER_PAGE_SCALE=2 tools/nl-cockpit start
    page info   ->  page 1856x907 at 1856x907 (scale 2.00) …
    page eval "window.innerWidth"  ->  928        (1856 at scale 1)

Open, and recorded as open: `devicePixelRatio` still answers 1 at scale 2, so density-based image
choices stay 1x on a HiDPI seat; and whether the raster is true 2x detail or a stretched 1x one is
not proven by the antialiasing numbers (3.6 % -> 4.3 %, where a crisp 2x would predict ~7 %).

## Step 10: the page's zoom — landed 2026-12-10 (D166)

Orca (wxWebView `SetZoomFactor`) and Qt (`zoomFactor`) both have a zoom knob; this
application had none. There is one now:

- **Control + wheel** zooms the page, 1.1 per step, clamped to 0.25-4.0;
- `page zoom 0.8` from the control socket;
- the value is saved in `printer.json` as `page_zoom` and applied when the page opens.

Chromium's zoom level is a logarithm in **base 1.2** (one step is 20 %), not base 2 — the first
attempt was silently wrong (0.94 for a requested 0.8).

Measured, and the reason the page was not the problem: at scale 1 the page lays out 1856 CSS pixels in
a 1856-pixel panel, and Mainsail's navigation ends at x≈235 here against x≈244 in Chromium at the same
window size. The page is at its own density; what was missing was the ability to change it.

## Step 11: the wheel, the notch, and the scale — landed 2026-12-10 (D167)

- **The wheel was backwards**: GPUI sends three lines per notch, negative for a notch down, and this
  application negated it. The sign now passes through.
- **A notch was 300 px**: lines were multiplied by 100; a line is 40 px, so a notch is 120 — Chromium's
  own distance. `PIXELS_PER_LINE` is a tested constant.
- **The scale**: measured against Chromium at the same window size, the page lays out identically (nav
  edge x≈235 here, x≈244 there). The page is at its own density; `DEFAULT_PAGE_ZOOM = 1.0`.

Measured: one notch moves `window.scrollY` by 120 px down, and 120 px back up.

Bugs found while making the zoom honest: `zoom_level()` answers 0 whatever is set (remember the value,
do not read it back); `(NAN - x).abs() > EPSILON` is false, so a NaN marker skipped the first
application; a zoom sent before the first navigation is ignored. Points are **CSS pixels** everywhere in
the API, with the conversion to the frame's pixels inside the engine.

Known: at zoom ≠ 1 a press *inside an open popup list* misses (the list opens; the choice does not
land). At zoom 1 the whole check passes. First thing to fix if a zoom is ever chosen.

## Step 12: "it froze" — measured 2026-12-10 (D169)

Nothing is hung, and the window is answering at about one frame a second. Measured with the control
socket as the probe:

| what | a command costs |
| --- | --- |
| Device tab closed (Model) | **16-32 ms** |
| Device tab open, page painting | **700-1000 ms** |
| Device tab open, a static page | **23-33 ms** |

So the cost is per **new page image**, not per command and not per tick (at 250 ms a tick it was still
600 ms a command). Fixed on the way: the ticker parsed `printer.json` every tick (a file read
thirty times a second on the window's thread — now cached against mtime), and a `NAN` marker meant
the first zoom was never applied. Added: the ticker logs when it is kept waiting more than 250 ms, and
the control loop logs any command that costs more than 120 ms — those two lines produced the table.

**Next piece of work, named:** the page image goes through GPUI-CE's atlas with a new image id every
frame, so every frame packs and uploads 6.7 MB again. The fix is one `wgpu::Texture` owned by the
screen, written per frame, drawn with `gpui::surface` (`SurfaceSource::Texture`) — the path GPUI-CE
provides for exactly this.

## Step 13: the page stops going through the atlas — landed 2026-12-10 (D169)

The Device screen owns one `wgpu::Texture`, writes each frame into it and draws it with
`gpui::surface(SurfaceSource::Texture)`. Two more fixes came out of the same hunt: the page was
resized on every wobble of the panel measurement (430 and 475 px alternating), setting off the relayout
that produced the next measurement — a size now has to hold still 200 ms and differ by 8 px; and the
ticker no longer parses `printer.json` every tick.

Measured with `fixtures/pages/animated.html` (repaints every animation frame), window in front,
`state` over the control socket:

| | before | after |
| --- | --- | --- |
| idle page | 700-1000 ms | **1 ms** |
| 60 fps page | 700-1000 ms | **88-100 ms** |

**Measurement trap, recorded:** every reading above 700 ms was taken with the window on workspace 10
while the desktop showed workspace 1 — an invisible window, where GPUI stalls on presentation. Timings
of this screen must say whether the window was in front.

Still open: 88-100 ms per command during a 60 fps page is a few frames of lag; the remaining cost is
uploading and compositing 6.7 MB at animation rate. Not a freeze.

## Next concrete step

1. **Answered — the scale is 1.0** (D171): `window.innerWidth` answers 1856 in a 1856-pixel panel,
   which is what Qt's `WebEngineView` (no `zoomFactor`) and Chromium at that width both do. Orca's
   device tab is native widgets, so it is not the same measurement.
2. **Answered — `Printer's page` is a list** (D171, D172, D173): one control, Mainsail as a page,
   Layer as an application row. No Chromium window exists.
3. **A hidden window still stalls** about a second per present (D172): the compositor never tells an
   X11 client it is occluded, so `Window::is_visible()` stays true and the ticker backs off on measured
   cost. The next lever is a signal that survives occlusion — focus, or the frame's own cost trend —
   and it is the one item here that a person feels as "frozen".
4. **A press inside an open list at zoom != 1** (D167).
5. **The GPUI Wayland question** (D159) and **accelerated OSR** (D160), both parked on upstream.
