# CEF plan (D154)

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
- `cef::initialize(Some(&MainArgs), Some(&mut Settings), Option<&mut App>, *mut u8) -> i32`,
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
- `cef::wrap_client! { struct C { render_handler: RenderHandler } impl Client {} }` — the field
  named `render_handler` is what `get_render_handler` returns.

## Next concrete step

`crates/nextlayer-page/src/bin/nextlayer-cef-page.rs` (probe, `required-features = ["cef"]`):
windowless browser at 1856x907, `on_paint` writes the buffer into a `Vec<u8>`, loop
`do_message_loop_work` for N seconds, dump PPM (`P6`, RGB) to a path. Verify with Mainsail's URL:
the PPM must show the Mainsail UI. Only then move the buffer into `PageSurface` and the Device
screen.

