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
