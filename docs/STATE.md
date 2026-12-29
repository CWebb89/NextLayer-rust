# STATE — where this project is

Rewritten 2026-12-09. **This is the only document that describes the present.** Everything else
is a reference, a record or an archive:

| file | what it is | describes "now"? |
| --- | --- | --- |
| `docs/STATE.md` | this file | **yes, and only this file** |
| `docs/QT-PARITY-SPEC.md` | what the Qt application *is*, measured | no — the target |
| `docs/PARITY-PLAN.md` | the order to close the gap in | no — the route |
| `docs/FEATURES.md` | every feature with the command that proves it | no — a table |
| `docs/DECISIONS.md` | append-only numbered decisions | no — history |
| `docs/HFW-REQUESTS.md` | needs this repo cannot meet alone | no — an outbox |
| `docs/BUGS.md` | the defects that are still live | yes, for defects only |
| `docs/ARCHITECTURE.md` `DEVELOPMENT.md` `LEARNING-GUIDE.md` `HARVEST.md` | how the code works, how to build and look, what to take from Qt | no |
| `docs/archive/` | superseded plans and the previous STATE | no |

If one of them contradicts this file, this file is corrected in the same commit or the other file
is the bug. A gate number appears here once; repeating it elsewhere is how four documents came to
quote three different counts.

## Two layers

NextLayer-Rust uses HFW **pinned at `f0eba23`** (D235; verify with
`cargo tree --offline --locked -p nextlayer-desktop -i hfw-engine`). It recognizes nine
bridge and support panel keys and publishes the first-layer support gap.
The preceding pin `a8d314b` (D228) added the solid-skin groove
overlap kept by HFW (`8ae8134`), withdrew the seam pin, and recorded the Benchy thin class moved
into wall beads in the width model; no API moves. It also carries the wall-width model and skin
overlap changes from `cab7f1f`, as well as the
sub-bead shell band (a wall narrower than one bead is laid while it still is one), a volumetric-rate
cap solved on the move it is written on, a crossing counter that no longer counts a wipe as one, and everything
the pins before it carried: HFW's skin-anchor fix (HR-3), B-11 (the solid band inside the
perimeters is filled along its own ring), island-ordered layers, fill rows joined end to end, and an
aligned seam that is one anchor per object.
On a 3-wall, 15 % Benchy the join and seam changes took travel from 34 288 to 24 170 mm, crossings
from 1 263 to 929, and unretracted hops under 1.5 mm from 7 022 to 4 017.

- **Against the Qt NextLayer** the engine is the *same*, so every remaining difference is an
  interface claim, and every interface claim is checked against `docs/QT-PARITY-SPEC.md` and two
  captures. The app is at parity on the Model screen and behind on a finite, listed set below.
- **Against OrcaSlicer / PrusaSlicer** the gap is the engine, not this repository. Those two are
  *oracles* — programs run to produce a number to compare against — never a dependency or a
  fallback (D122). No amount of application work closes an engine gap, and none of the work below
  is chosen to try.

## Run it, gate it, look at it

```fish
next-layer-rust                  # shim -> tools/nl-run
tools/nl-build gate              # fmt --check, clippy -D warnings, workspace tests
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd slice ; tools/nl-cockpit cmd "wait 900"
tools/nl-cockpit shot /tmp/look.png ; tools/nl-cockpit stop
```

Batch edits before verification. Do not rebuild the desktop or run tests after every
edit. Use a focused test to investigate a failure; otherwise run the offline checks
once at the end of a code change. Launch the app when the UI is ready to photograph.
Do not repeat a completed check just because a new session starts.

Offline preset verification (D207): `cargo fmt --check`, `tools/nl-build clippy` and
`tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or test(moonraker) or test(webview) or test(loopback))'`
with `CARGO_NET_OFFLINE=true` on `f0eba23` (D235): fmt and Clippy clean. With the default
left sidebar **588 passed, 2 failed, 47 skipped**. The plate Add and rename click tests
also failed on the unchanged `a8d314b` baseline. With only `panel_left=0` in an isolated
`$XDG_CONFIG_HOME/nextlayer-rust/ui.conf`, **590 passed, 47 skipped**, doc tests clean.
This is a filtered run, not a full gate. Do not run network or listener tests.

Last unfiltered run (2026-12-17, on HFW `a8d314b`): `tools/nl-build gate` →
**fmt ok, clippy ok, 617 passed, 17 skipped**, doc tests clean. The five loopback printer
tests did not run in a fresh network namespace here; host IPv4 loopback is blocked (D203).
The CEF code is behind `--features cef` and is not in that sweep; it has its own line —
`cargo clippy -p nextlayer-desktop --features cef --all-targets -- -D warnings` — which is clean.
The engine's own gate is `fish scripts/test-hfw.fish` in `~/dev/HFW` (15+ min); its last
recorded run passed everything, and it is re-run before any engine claim, never quoted from here.

A test proves the model. A capture proves the look. A change that was not photographed was not
checked. Two reference frames come from the Qt application, headless:

```fish
cd ~/dev/NextLayer/upstream
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl \
    --smoke --shot /tmp/qt-model.png
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl \
    --preview ../oracle/baseline/gcode/cube_default.gcode --smoke --shot /tmp/qt-preview.png
```

## What works, and what proves it

Per feature, with its command: `docs/FEATURES.md`. In one paragraph each:

- **Model workspace.** STL/3MF/OBJ import through HFW, click selection, move gizmo with snapping,
  body drag, numeric transform cards, undo/redo, the object drawer with visibility and rename,
  per-object settings and layer heights, multi-plate, arrange, orient, bed-boundary warnings.
- **Offline plate comparison (D229).** `tools/compare-hfw ../HFW` builds the adapter and CLI
  against one local HFW checkout, separate from the pin. It uses the bundled Voron profile,
  not desktop presets. Inherited wall widths now seed the planner from the line width.
  The fixtures matched the CLI. Benchy matched replay of the saved plate, but not
  automatic placement of the loose STL; see D229 for the placement control.
- **Slicing** the Benchy (desktop measurement before D229):
  **240 layers, 3.92 m, 10.37 g, 112 551 moves, 12 roles** on the
  `Voron 2.4 350 · 0.20 mm` / `2.4 ABS` presets, read from the window's own legend and footer
  after `cmd slice` + `cmd "wait 900"` on HFW `a8d314b` (2026-12-16; 3.91 m, 10.34 g and
  110 533 moves on `cab7f1f`, and 3.69 m and 9.75 g on `e488ff5` before the width model and
  zero skin overlap). Background slicing with progress, cancel
  and a stale-by-revision guard; `--slice --save-gcode` writes a file HFW's own verifier accepts.
- **Preview.** Beads drawn as the reference draws them — a diamond section one layer tall with
  normals radial from its centre line, every bead however short, lights carried into view space
  without inheriting the bed's grain or unlit material (D132, D133, D135, D136, D202).
  Legend, layer slider with its band, moves slider, G-code window.
- **The legend is Orca's table.** One list: the sixteen line types, then the writer's own moves —
  `travel`, `wipe`, `retract`, `unretract`, `seam` — each with a count and a show/hide dot
  (D147). It folds to the five line types that printed the most, plus `Show all 21 ▾`, so it is a
  legend beside the print rather than a panel over it. The card holds the wheel; the camera
  behind it does not zoom while the pointer is on it.
- **Preview view types.** `Feature type`, `Height`, `Line width` (D141), then `Speed`, `Fan speed`,
  `Temperature`, `Flow` (D175), then `Layer time` and `Layer time (log)` (D176) - **9 of Qt's 13**,
  in Qt's order, which is every view type this engine can answer. The numbers are the writer's own
  (D174); the log view is libvgcode's logarithmic scale and not a relabelling, and a row prints two
  decimals and its unit exactly as the reference does (`30.00 mm/s`, `210.00 °C`, `4.00 s`). What is
  left is `Actual speed` and `Actual flow` (**HR-6**: the plan holds what the file asks for, not what
  the machine reaches after acceleration) and `Tool`/`Filament`, which are 0 for every move in a
  single-extruder engine.
- **Settings.** OrcaSlicer's pages: the process sidebar (`Quality`, `Strength`, `Speed`,
  `Support`, `Multimaterial`, `Others`) holds 457 rows: 190 applied, 3 partial,
  25 missing, 5 n/a and 234 preset-only Orca rows. The Printer Settings and Filament Settings
  dialogs hold 86 and 68 rows (D230–D233). Only `n/a` is read-only. HFW publishes 375
  settings across all scopes; it also accepts eight additional bridge and support controls
  via aliases. First-layer support gap has one editor despite appearing in both sources
  (D235). `− value unit +` cells stepped by the wheel and Up/Down, typed values
  committed on Return and focus loss (D220), per-row revert, overrides that reach the G-code
  where the engine knows the key.
- **Preset sidebar (D233).** OrcaSlicer's separate collapsible sections in Orca's order —
  Printer (combo + Variant), Filament (colour swatch, combo, edit), Process (combo + revert,
  search, object list). Each header has an icon, title, chevron and its own actions; a press
  collapses or expands its card.
- **Preferences (D232).** Qt's `PreferencesDialog` card: Viewport (build plate, grid, panel
  side, field of view), Behaviour (re-slice after an edit once sliced, status message 2–20 s,
  units mm/inch), Presets from another slicer (From an install… and From a file…, reporting
  into the dialog), Done, Escape and a resize grip; stored in `ui.conf`. The Updates section
  is not drawn: this build has no update channel.
- **Files.** Project save/open (HFW 3MF, manifest v3, plate beds, print setup), G-code export, the
  unsaved-changes guard.
- **Home** (D144, D145, D222). Hero copy, `Start` (New project / Open project / Open model),
  `Recently opened` (a row per file with Qt's `folder_special`/`deployed_code` icon, the
  `project` or `model  ·  path` line, the stamp, and a hover close button), `This machine`
  (printer · process · filament), and `The rest of the stack` — the HFW and `layer` cards, each
  opening its repository. The reference's recent rows draw no thumbnails (D222).

## What is broken, or differs and is not yet closed

Live defects are in `docs/BUGS.md`; this is the list that decides the next work.

**Engine-side, measured, waiting on the owner or on HFW** (none of it blocks the application):

1. **HR-3 — closed by this pass's pin `e488ff5`; kept here for its numbers.** A fill bead's centre
   line landed on a wall bead's: layer 33, 56 of 60 fill beads overlapped a wall bead by more than
   0.05 mm, clearance `-0.400` mm, where the reference laps by 15 % of a width (0.06 mm). The cause
   was HFW anchoring solid skin into the shell (it is a sparse-fill setting); `role_overlap` at the
   new pin measures internal solid fill **14.1 / 13.7 %** of its area over the wall band (the 15 % it
   asks for) and sparse **0.4 %**, against 16.0 / 16.6 % and the 0.000 mm centre-line pair.
   `docs/HFW-REQUESTS.md` HR-3 has the before and after tables.
2. **A curved wall shows a rounded tooth per contour step, and an aligned seam shows a column of
   them.** Both are the plan's (HFW's staircased contours, its seam reversal), drawn honestly —
   not renderer defects. HFW `docs/BUGS.md` B-7.
3. **The thin/gap class is unsettled**: Benchy 502.6 mm³ against 565.0 and 632.4, taper_wall 19.0
   against 59.3 and 65.2, torus 19.1 against 4.5 and 7.0 — errors in opposite directions, so one
   number cannot tune it (HFW B-6).

**Application-side, in the order they cost a person something:**

4. **A sliced file reaches a printer, and its page is drawn in the tab — closed by D223.**
   `Send to printer…` posts the file to Moonraker (the real Voron 2.4 took a 4 300 162-byte file
   whose sha256 matched the local one), the Device screen exists (D148) with the printer's own page
   inside it through CEF (D158-D178), and a sliced file carries **both thumbnail blocks** in
   OrcaSlicer's own format - 48x48 and 300x300, transparent background, the plate's teal, 22.6 %
   coverage against the reference's 22.2 % (D179) - so Mainsail draws the print instead of an empty
   card. **Job control landed** (D180): Pause while the job prints, Resume while it is paused,
   Cancel behind a second press - Moonraker's own three verbs, proved against a stub Moonraker and
   photographed in both states. D223 closed the last two pieces: a second window now says
   Chromium's profile is in use instead of leaving the page empty, and the WebKit fallback's
   load-failure panel is photographed (D211, D214). Nothing remains open on this item.
### What calibration needs, measured rather than guessed

Qt's `Calibration.cpp` is 1 038 lines and eight tests: temperature, pressure advance, flow
ratio, max flowrate, retraction, first-layer squish, VFA and input shaping. HFW already carries
the channel a calibration print needs - `toolpath::InLayerPolyline` (a stroke the model does not
describe, with its own width, height, speed and a verbatim G-code `prefix`) and `Marker`
(`MarkerKind::Custom` writes G-code at a Z, which is exactly `M104 S225` before a band) - so a
**temperature tower** is buildable today with no engine work: procedural tower, one marker per
band, one label stroke per band. The other seven tests need **per-band process overrides** (a
region printed at a different `extrusion_multiplier`, flow or retraction) that HFW does not have:
that is an HR, not a workaround, and it is what makes the tower the right first slice.
5. **The tool rail draws 11 of Qt's 13 ready tools** — move, rotate, scale, face, cut,
   measure, text, fuzzy skin, support painting, seam painting, and the variable layer height
   button — and no longer draws the second copies of the strip's, drawer's and camera card's
   buttons (D181). Support and seam painting landed on HFW's two paint channels (D221): the rail
   buttons arm a brush bar (kind, size, Enforce/Block/Erase, Overhangs only, Done), a dab is one
   undo step, painted facets overlay in Qt's amber/blue/purple, and the channels reach the slice
   and project file. Variable layer height opens the existing ObjectSettingsDialog layer page
   (D99). Missing: **colour painting**, which needs a per-triangle tool channel HFW's `Paint`
   does not carry (**HR-9**, with multi-tool **HR-7**), and **calibration**, its own ordered item.
   `ObjectSettingsDialog`'s Painting block (brush type Circle/Sphere, highlight angle, swatches,
   More) is not built yet (D221). Measure, cut, fuzzy skin and text landed earlier (D197, D198,
   D199, D200).
6. **The preset window.** Save as preset, Save, Rename and Delete are built (D177), with
   Save as offered on a shipped preset as Qt's is (D204) and Rename, Save and Delete gated on
   one this application wrote. Share writes local YAML; Import reviews a single YAML, JSON
   or INI before adding it to the library (D205). Compare… shows saved values side by
   side; “N changed” reviews and resets pending edits in just that scope (D206).
   Add printer creates and selects a local machine from the current settings and
   the entered bed dimensions, leaving process and filament selections alone (D207).
7. **Preview polish — closed except seam markers.** Per-move ticks on the moves slider landed
   (D216: Qt's `MovesSlider.qml` draws them only up to 240 moves, not as a texture at 371),
   ambient occlusion landed with the reference's own settings (D217), and the "top/bottom view
   legend" was verified as the already-built preview legend plus the layer slider's top/bottom
   labels (D219). Seam markers wait on **HR-8** (HFW's seam moves carry no width; D218) rather
   than a guessed marker.
8. **Home recent rows** — D222 verified `HomeView.qml` draws icons, not thumbnails; the row
   icon, second line and hover forget now match. Still differs: relative stamp (D145), end not
   middle ellipsis, no path tooltip, and eight entries rather than Qt's six/four.

9. **The preset window is Qt's window in shape, not yet in full.** All three gears open it
    for their own scope (before D178 only Printer and Filament changed anything) and it now
    carries the scope's category strip, the inline `search every page` field, Qt's title, size
    and always-visible Name field (D211), Qt's row-2 `Preset` searchable combo box (D212), the
    window-level scrim and Qt's resize grip (D213). Still missing from it: the per-tool filament
    row, which needs multi-tool support in HFW (HR-7).

## The Device screen: landed, and what it cost to get right

**Why it was chosen.** It was the largest untouched surface, the only feature whose result leaves
this machine, and both halves of it are small: an HTTP GET to read state and a multipart POST to send
a file. It is here rather than in a dated section because the decisions it produced (D148-D173) are
the most recent thing this project learned, and the four open items at the end of this section are
what it still owes.

**What Qt does, exactly** (`~/dev/NextLayer/src/qt/qml/views/DeviceView.qml`, 327 lines):
an address field (`10.0.0.22` is accepted, scheme and port filled in), `Connect`, `Reload`,
`Printer's page`, a status dot plus `PrinterLink::printerState()`'s line, and — filling the body —
**an embedded web view of the printer's own front end** (Mainsail or Fluid, served on port 80).
Upload goes to Moonraker on 7125, not to that page. `PrinterLink.cpp` is the state line:
`GET /printer/objects/query?print_stats&virtual_sdcard&heater_bed&extruder` → `printing 42% - f.gcode | bed 60 C, nozzle 210 C`, refreshed every 5 s while visible.

**What is missing for the Qt shape.** `gpui-ce 0.3` has no web-view element and the workspace has
no `wry`; embedding a browser would be a project of its own, in a toolkit this app does not own.
So the page area becomes a **native Moonraker panel** — the same four facts the status line reads,
plus the file list — and the difference is recorded as a decision, not hidden as a substitute.

**The order, each step with its own accept:**

a. **`printer` module — landed 2026-12-09.** `apps/nextlayer-desktop/src/printer.rs`:
   `Config` (host, port, kind, API key, page address) stored in
   `$XDG_DATA_HOME/nextlayer-rust/printer.json` at `0600`; `Status::line()`, which is Qt's
   `printerState()` character for character (`printing 42 % - 3DBenchy.gcode  |  bed 60 C, nozzle 209 C`
   — the space before the percent sign is the reference's own); `Transport`/`Http` over `ureq`
   behind a trait, so the screen holds no socket and the tests hold a real HTTP client pointed at a
   stub server on `127.0.0.1:0`. Ten tests in `printer::tests`, `cargo test -p nextlayer-desktop printer::`.
   Driven from the channel: `cmd "printer set 127.0.0.1:17125"` then `cmd printer` answered
   `printing 42 % - 3DBenchy.gcode  |  bed 60 C, nozzle 209 C` through the window against a stub
   Moonraker, and the stored file listed `-rw-------`; with the stub stopped the same command
   answered `127.0.0.1 did not answer`. Next: (b).
b. **The Device screen — landed 2026-12-09.** `shell/device.rs` and the header's fourth chip:
   the address field (Enter connects, Escape restores the stored host), `Connect`, `Reload`, the
   dot and Qt's status sentence, and the panel behind them — state, bed, nozzle, file, a progress
   bar, and the printer's gcodes with their sizes. Nothing configured draws Qt's informational
   column, not an error; a host that stops draws `cloud_off`, the sentence, the transport's own
   reason and `Try again`, and keeps the numbers it last had. The refresh runs on the background
   executor every five seconds while the screen is open, so the window never waits on a socket.
   Checked through the window against a stub Moonraker (`/tmp/device-live.png`: `printing 42 % -
   3DBenchy.gcode` with three files; `/tmp/device-error.png`: the same host with the stub stopped);
   `cmd device`, `device connect HOST`, `device state`, `device close` drive it. The Qt
   application's own Device frame was **not** produced this session — the comparison is against
   `DeviceView.qml`'s anatomy, control for control, and the two captures above. Next: (c).
   **Amended by D151**: the panel scrolls its whole file list, a screen change closes every popup
   (an open Export menu was taking the presses meant for `Reload`), and `Printer's page` opened the
   printer's own front end in a Chromium app window of its own, because `gpui-ce` has no web-view
   element — **superseded**: D155-D173 put the page inside the tab and removed the window entirely,
   so nothing in this list describes a second window any more.
c. **`Send to printer…` — landed 2026-12-09.** Two rows where Qt has a dialog: `Send to
   printer…` and `Send and print` (the address is already stored, so the dialog had nothing to
   ask). Multipart `POST /server/files/upload`, `print=true|false`, API key honoured, progress in
   the footer from the bytes actually sent. **The acceptance was taken against the owner's Voron
   2.4**, not only a stub: `--slice --save-gcode` and the file fetched back from the printer are
   the same 4 300 162 bytes, sha256 `fb593f9…`. `Send and print` was **not** run against the real
   machine — starting a job is the owner's press — and the stub test asserts `print: false` for the
   plain send. Next: (d).
d. **Thumbnails** (the other half of stage 12): 512 × 512 and 32 × 32 `; thumbnail begin` blocks
   captured from the viewport at slice time, padded square, replaced on re-embed. Accept: a sliced
   file carries two blocks a decoder can read, and Mainsail shows the picture.

e. **The printer's own page inside this window — in progress, and it is what the next session is
   on.** D151 put Mainsail in a Chromium app window of its own, and D153's third pass measured why it
   could not be embedded the other way: an X11 child surface is presented by the compositor as a
   window. The road out is CEF (D155): Chromium renders into a texture this application owns, so no
   second window can exist. **The probe renders**: `crates/nextlayer-page/src/bin/nextlayer-cef-page.rs`
   drew Mainsail at 1856x907 into a buffer, 217 paints, http 200, nothing on screen.
   **The Device tab now draws that page itself** (D158): build with `--features cef`, open Device,
   and Chromium's frames are inside the tab — `cmd "page info"` answers `page 1856x907 … now
   http://HOST/`, and `cmd "page click 27 178"` moves Mainsail's own router to `/console`. No window
   of ours appears on the desktop while it runs. Captures:
   `/tmp/cef-device2.png`, `/tmp/screenshot-2026-12-09_cef-console-2.png`. The engine is chosen by
   the machine (D159): `tools/nl-run` and `nl-cockpit start` add `--features cef` when `CEF_PATH`
   exists, `--bridge` forces the WebKit fallback, and the window prints `page engine …` so a capture
   is never ambiguous. Since D161 a `<select>` the page opens is drawn over it and takes the press
   (`page click` on one prints `popup 320x95 at 20,119`, a second press picks an option, checked by
   `tools/page-popup-check`), and since D162 the page's own state is on screen: Qt's `loading` word is
   driven by the page rather than by the Moonraker refresh, a failed load replaces the page with the
   `cloud_off` panel and a working **Try again**, and a dead render process writes
   `the device page stopped (status N, code M)` into the status line, with the page's last good frame
   still drawn beside it (D163: the blank surface Chromium hands back after a crash never reaches the
   screen — the page area's mean colour holds at 35.8 through a killed renderer). The tab also
   answers while it paints: the page image is one texture of the Device screen's own, written per
   frame (D169), so with Mainsail at **11.5 fps** in a 1856x493 panel a `state` command answers in a
   **median of 53 ms** (worst 98) where it used to take 700-1000 (ten commands over the control
   socket, window in front). `Printer's page ▾` is **one control** — label and arrow in one box, one hit
   area — that lists `Mainsail`, `Fluid` and `Layer` (D224) and navigates the page in the tab
   (D172): no Chromium window exists at all, and the choice is kept as `page_path` in
   `printer.json`. Choosing a page clears a one-off typed `device_url`, so a path/query typed
   earlier does not keep winning, and the tick follows the page actually shown. `Layer` cannot be
   a web page (D173), so since D225 it is an **Embedded** row: `layer_embed_command`
   (`layer-embed` on PATH by default) runs `layer-host`, a small offscreen Qt Wayland
   compositor added to the Layer repo that renders Layer's own window through the same frame/input
   bridge as the WebKit fallback, so Layer opens inside the Device tab like Mainsail. Layer's
   `install.sh` now builds the host and installs the binary plus a generated `layer-embed`
   launcher on PATH (D226), so a fresh clone needs no machine-specific config path. There is no
   separate-window fallback: when the host is missing the Layer row is disabled with the reason,
   and a Device tab set to Layer shows the `Layer could not open` panel with `Try again` (D226).
   The sidebar's Printer list, the preset dialog and its combo box are closed by a screen
   switch, and a press in any floating popup is a click until the pointer actually moves: the
   drag shield no longer appears on mouse-down over a row, so menu rows (the Printer list and
   `Printer's page`'s Layer) work again (D227). A stored plate mesh/picture is used only when
   its footprint matches the selected bed: a smaller machine (Voron 1.8, 250x210) gets the
   generated slab with axes, chrome and outline on the same corners instead of the Voron 2.4
   350 mesh centred over it (D227).
   Clicking a front-end row no longer reaches the button behind the menu: menu panels occlude the
   pointer and the drag shield is a priority-1 deferred layer above
   them (D225). The status row of Qt's Device tab is drawn again (D224): a dot, the printer's
   sentence and the page's `loading` word, standing down while the page's own failure panel is up;
   the empty screen also carries Qt's disabled Mainsail/Fluid buttons, and `Reload` reloads the
   page (or restarts Layer) rather than only the status refresh. Frame-bridge pages (WebKit
   fallback and Layer) now actually poll their frames into `page_frame` (D225), which the CEF
   texture path had bypassed; `page info` reports their frame count/rate too. `layer-host`
   captures change-driven on Qt Quick's `frameSwapped` with `grabWindow()` instead of an 80 ms
   `grabToImage()` timer: under forced view switches at 1200x700 that took the capture path from
   **9.8 fps to 35.6 fps** (D226). Text injection goes through keycodes plus Shift so the client's
   xkb keymap produces `QKeyEvent::text`; the old `sendUnicodeKeyPressEvent` path did nothing
   because quickshell implements no Wayland text-input protocol. Verified through the Device tab's
   `page click/scroll/type/key`: Console selection and typing/Backspace/Enter, Escape back to
   Dashboard, ArrowDown switching views, and G-code Files horizontal scroll all changed the
   photographed page (/tmp/nl-layer-*.png; D226). The page's scale is the reference's:
   `window.innerWidth` answers **1856** in a 1856-pixel panel at zoom 1.0, which is what Qt's
   `WebEngineView` (no `zoomFactor`) and Chromium at that width both do. Orca's device tab is native
   widgets, not a page, so it is not the same measurement. **Open:** a window that is hidden behind
   another still stalls about a second per present (0 stalls in 12 s in front, 11 in 14 s hidden) —
   the compositor does not tell an X11 client it is occluded, so `is_visible()` stays true and the
   ticker backs off by measured cost rather than avoiding the present. Two instances cannot share
   one CEF profile: since D223 the second window says so in the page-failure panel instead of
   drawing an empty area, and pressing Try again reopens the page once the other window is closed.
   Presses are exact: a page that reports where it was pressed says
`clicked (100, 200) -> page saw 100,200` (`fixtures/pages/press.html`). Timing this screen
   requires the window to be *in front* — a window on a workspace nobody is looking at stalls GPUI
   on presentation and reports 700 ms whatever the application does, which is why
`nl-cockpit cmd` now raises the app's workspace first. `page eval` asks the
   page a question and returns the answer through its own hash (D164) — it is how "does Mainsail have a
   native select?" was settled: it does not, on any page, so what D161 fixed is the *native* control
   and Chromium's own UI, tested by `fixtures/pages/select.html`. The page is laid out in CSS pixels
   at the window's own scale (D165: 928 CSS pixels in a 1856-pixel panel at 2x, measured by forcing
   `NEXTLAYER_PAGE_SCALE=2`), so a HiDPI seat fits the same amount of page, only finer. Still
   differing: `devicePixelRatio` answers 1 at 2x. `Printer's page` is not a second view any more: it
   is a list of front ends that navigates the page in the tab (D171, D172, D224, D225), and its
   last row is Layer, embedded through its Layer-repo host rather than a served page (D173, D225).
   X11 is
   still the window's backend because Wayland measured **38.6 %** of one
   core against **9.8 %** for the same page (D159). Accelerated OSR was measured and is **not the
   lever** (D160): CEF 158 does hand over DMA-BUF frames on Linux, but they need
   `VK_EXT_image_drm_format_modifier`, which wgpu 29 — what GPUI-CE draws with — does not enable; and
   the accelerated path is no faster anyway (141 frames against 158 in ten seconds), because Mainsail
   repaints about a dozen times a second and software OSR reaches **28 fps** while scrolling. What the
   owner feels as slow is Mainsail's own cost: a dashboard navigation rebuilds the view in ~2 s.

**Not in scope, deliberately:** the camera stream, Klipper console, accounts or cloud. Mainsail/Fluid
inside this window was listed here until D155 proved a windowless browser renders into our own
memory; it is now work in progress under (e), not a web-view decision deferred.

## Then, in order (biggest visible difference per hour)

7. **Calibration** (ten tests) - only if the owner wants it; it is a stage of its own.

The tool rail's remaining item, **colour painting**, waits on HFW's per-triangle tool channel
(**HR-9**, with **HR-7**'s multi-tool list); the preset dialog's per-tool filament row also waits
on HR-7. Import review, saved comparison, pending edits and Add printer were photographed, while
the native file picker and live Qt comparison remain unchecked.

**Closed from this list:** *the remaining view types* (it was item 7 here). D175 and D176 took the
legend to 9 of Qt's 13 - every view type the engine can answer - so what is left of that item is
HR-6 (post-limit numbers) and nothing this repository can do alone. **The stepper parity details**
(D59) closed by D220: wheel and Up/Down step the shown increment, and focus loss commits a valid
typed value or reverts one that is not a number. The old D211-leftovers item was stale: the
scroll handles and scrollbar accent landed in D214, and D223 photographed the WebKit fallback's
load-failure panel offline with an invalid URL, closing that leftover too. Preview polish landed
and closed (D216–D219), with seam markers waiting on HR-8. **Support and seam painting** and the
variable layer height rail button closed by D221; colour painting waits on HR-9. **Home
thumbnails** closed by D222: the reference's recent rows draw no plate picture (icons only), so
the item was corrected instead of inventing one.
**Printing is not on this list.** D127: no test prints until the engine and the application are
judged good on their own. `~/dev/HFW/docs/PRINT-TESTS.md` stays an empty sheet on purpose.

## Rules for the next session

- One change at a time: its gate, its capture, its commit. No "while I am here".
- A number in a document names the command that produced it; a gate count lives here only.
- When a report is about a *picture*, measure the plan before the renderer, and the renderer
  before the engine. Three of the last five "engine bugs" were one of those.
- When HFW moves: bump the five `rev =` lines, `cargo metadata`, the gate, then photograph.
- Qt is the reference and not the destination (D56). A control Qt has and this cannot build yet is
  recorded in `docs/DECISIONS.md` — never quietly replaced by one it does not have.
- Every diagnostic that answered a question stays in the tree.

## Where the history went

The dated "Done 2026-12-xx" sections, the engine oracle table at HFW `cec8ff0`, and the notes
that withdrew HR-2 are in `docs/archive/STATE-2026-12-09.md`, whole. The reasoning behind any
change is a numbered entry in `docs/DECISIONS.md`; the index to those is `docs/INDEX.md`.
