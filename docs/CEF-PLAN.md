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

## Next concrete step

Six things stand between this and "the printer's page, exactly as Qt has it". In the order they cost
a person something:

1. **The feature should not need remembering.** Either the CEF distribution is a documented
   prerequisite of the shipped build (`cef` on by default, with `CEF_PATH` checked once at startup
   and a sentence that names the fix) or it stays a developer flag — that is a decision, not a
   default. Today a person who builds without it gets the WebKit bridge and no hint why the page
   looks different.
2. **The window can go back to Wayland.** X11 is the default only because a Wayland client cannot
   host another client's surface (D153); a page made of pixels has no such need. One capture on
   `--wayland` decides it, and `GPUI_X11_SCALE_FACTOR`'s workaround goes with it.
3. **Popups.** `on_popup_show` / `on_popup_size` / `on_paint` with `PaintElementType::POPUP`: a
   `<select>` in Mainsail's settings is invisible today. Needs a second rectangle drawn over the page
   at the popup's own bounds — the Device screen has one image where it would need two.
4. **The page's own status.** `PageStatus` already carries `loading`/`http`/`error`; the screen still
   shows Moonraker's sentence for both. Plan step 5: the `"loading"` word Qt shows while a navigation
   runs, and the notice Qt prints when a render process dies
   (`on_render_process_terminated`).
5. **DPI.** `device_scale_factor` is 1.0. Ask the window for its scale and pass it, or the page is
   laid out at half size on a HiDPI seat.
6. **`Printer's page`** is a second view of the same page (D151's Chromium app window). Decide what
   Qt's third button should do now that the panel *is* the printer's page.

`accelerated_osr` stays last: software OSR has cost nothing measurable so far.
