# Development

Machine: Arch Linux + Hyprland (Wayland), Intel CometLake UHD graphics (Mesa,
`vulkan-intel`), Rust 1.100.1, fish shell.

## Prerequisites (already present on this machine)

Build libraries GPUI needs: `wayland`, `libxkbcommon`, `libx11`, `libxcb`,
`fontconfig`, `pkgconf`. Runtime: a Wayland or X11 session plus a Vulkan or GL
driver (`mesa`, `vulkan-intel`).

```fish
pkg-config --modversion wayland-client xkbcommon x11 xcb fontconfig
```

## Build and run

Heavy builds are memory-capped on this machine (16 GB, zram swap only):

```fish
cd ~/dev/NextLayer-rust
# with a model (STL, 3MF or OBJ — HFW's own fixtures are handy)
./run.sh ~/dev/HFW/fixtures/cone.stl
# first build only (heavy: memory-capped)
systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo build -p nextlayer-desktop
# every day: run it
./run.sh
```

First build ≈ 6–9 min (~420 crates). Incremental builds are seconds.

## Checks that belong to every change

```fish
tools/nl-build gate      # fmt --check, clippy -D warnings, then the workspace tests
tools/nl-build test      # tests alone: cargo nextest, every failure in one run, then doc tests
```

While iterating, plain cargo on the crate that changed:

```fish
cargo check -p nextlayer-desktop --all-targets
cargo test -p nextlayer-desktop legend
cargo fmt -p nextlayer-desktop
```

The gate's own count lives in docs/STATE.md and nowhere else — repeating it in two places is how
this file came to promise 207 tests while the tree ran 467. The memory cap is for heavy builds (a
release build, a cold workspace build); incremental check/test of one crate is not heavy.

The nextlayer-hfw suite takes ~20 s because six of its tests really slice: HFW's cost is roughly
triangles x layers. They use this repository's fixtures/ (checked in from HFW, see
fixtures/README.md), so the gate needs no neighbouring checkout — only the pinned HFW revision,
which Cargo fetches from GitHub.

## Slicing by hand

1. `./run.sh ~/dev/HFW/fixtures/cone.stl` — the cone lands centred on the bed.
2. Right panel, **Slice**: the status bar counts seconds. The window keeps
   responding (orbit works while it runs — that is the point of the thread).
3. When it finishes the panel shows `N layers · X.XX m filament · ~M min`, HFW's
   verdict (`verified: … layers, … moves, … warnings`), and the slice time.
4. **Save G-code** writes `~/downloads/cone.gcode` on this machine (the XDG download
   folder; the dialog offers it, and "Save as…" can override) and the
   panel prints the path. `head -20` on that file shows HFW's header.
5. The viewport now shows **beads, not the model**: solid extruded beads, 0.4 mm and up
   wide and one layer high, one per planned move. `T` shows the model again; `[` / `]`
   hide or reveal a layer of height (both objects at once) and the status bar reads
   `Toolpath: 12 of 25 layers · 1250 beads · 4 roles · shown · top 2.60 mm`.
6. Move the object after slicing: the status bar says
   `… — stale: the plate changed since this slice`. That is the intended behaviour,
   not a bug.
7. **Cancel** stops the job between objects. With one object it cannot interrupt
   that object's planning (HFW's progress granularity); it prevents the file being
   written.

The profile comes from the bundle in `fixtures/bundle` (`Demo Klipper 220` /
`0.20mm Demo` / `Demo PLA`). Point `NEXTLAYER_BUNDLE` at another bundle directory to
slice with different presets.

**Choosing a profile:** the three rows above the Slice button cycle the bundle's
machines, processes and filaments with `‹ ›`. Change the machine to `Demo Orca 350`
and the plate grows to 350 x 350 mm in the viewport — the plate comes from the
profile, not from a constant. Changing a preset drops the preview and marks a
finished slice stale.

## The look, and matugen

The header's right-hand button cycles the colour scheme: `System (matugen)`,
Catppuccin, Nord, Gruvbox, Dracula, Tokyo Night. The choice is saved in
`~/.config/nextlayer-rust/ui.conf`, and `NEXTLAYER_THEME=<slug>` overrides it for one run
(`slug` is one of `matugen`, `catppuccin`, `nord`, `gruvbox`, `dracula`, `tokyo-night`).

To make the application follow your matugen wallpaper:

```fish
cp assets/matugen/nextlayer-colors.json ~/.config/matugen/templates/
```
```toml
# ~/.config/matugen/config.toml
[templates.nextlayer]
input_path = '~/.config/matugen/templates/nextlayer-colors.json'
output_path = '~/.cache/matugen/nextlayer-colors.json'
```

Then re-run matugen and start the application: with no saved choice it picks `System
(matugen)` by itself. Check it with the first line on stderr (`nextlayer: theme …`).

## Driving the window, and photographing it

Two tools, and they are how a change gets checked rather than assumed.

`tools/nl-build` is every build command, memory-capped (16 GB machine, zram-only swap):

```fish
tools/nl-build check            # cargo check, workspace, all targets
tools/nl-build gate             # fmt --check, clippy -D warnings, the tests
tools/nl-build bench-slice ~/downloads/3DBenchy.stl   # time a real slice
```

`tools/nl-cockpit` drives the running window through the control socket (`--control SOCKET`)
and captures it:

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit status                      # pid, socket, and the workspace it took
tools/nl-cockpit state                       # every fact, one per line
tools/nl-cockpit cmd presets machine
tools/nl-cockpit cmd "preset machine Voron 2.4 350"
tools/nl-cockpit cmd "set layer_height=0.24"
tools/nl-cockpit cmd "preset-save process Benchy 0.24"   # save the edits as a new preset
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd "wait 300"              # holds the connection until the slice ends
tools/nl-cockpit cmd "save /tmp/t.gcode"
tools/nl-cockpit shot /tmp/look.png          # just this window, by geometry
tools/nl-cockpit shot /tmp/rows.png --crop 610,600,347,400   # a region of it
tools/nl-cockpit run tools/cockpit-demo.conf # a whole session
tools/nl-cockpit stop
```

Two checks drive the Device tab's Chromium page rather than the plate, and both decide on the
*page's* own reaction instead of on a rectangle appearing:

```fish
tools/page-popup-check                      # a select's option list: opens, draws, takes a press
tools/page-popup-check --shot /tmp/shots     # the same, with captures either side
```

It serves `fixtures/pages/select.html`, presses the `<select>`, then presses an option, and
passes only if `page info` shows the URL hash the option set (D161).

**Asking a page a question** is the other half, and it needs no picture and no guessed click (D164):

```fish
tools/nl-cockpit cmd "page eval document.title"
tools/nl-cockpit cmd "page eval document.querySelectorAll('select').length"
tools/nl-cockpit cmd "page eval JSON.stringify([...document.querySelectorAll('button')].map(b => b.textContent.trim()))"
tools/nl-cockpit cmd "page info"   # the answer is the `now` field, URL-encoded
```

The expression is spliced into a script — never `eval`-ed, which a Content-Security-Policy without
`unsafe-eval` silently blocks — and the result is written into the page's own `location.hash`,
which `page info` reports. A throw lands there as `error: …`.

The camera is part of that surface, because a capture is only as good as the view it was taken
from (`DECISIONS.md` D108):

```fish
tools/nl-cockpit camera                      # yaw, pitch, distance, target, eye
tools/nl-cockpit view iso|top|bottom|front|back|left|right
tools/nl-cockpit orbit 100 0                 # a left drag of 100 x 0 pixels: 40 degrees
tools/nl-cockpit pan 40 0                    # a right or middle drag, in pixels
tools/nl-cockpit zoom 12                     # wheel lines; positive moves the eye closer
tools/nl-cockpit frame                       # frame the selection, or the plate
tools/nl-cockpit reset                       # the reference's R
```

`orbit` and `pan` take **pixels**, not degrees, so a script can reproduce a gesture exactly as a
hand would make it — `camera` after the drag is what turns that into an assertion.

**Pointer injection, for the things a text channel cannot do.** `ydotool` is in `extra` and
`/dev/uinput` is already writable by the user here, so a click or a scroll can be real:

```fish
sudo pacman -S ydotool              # once; there is no daemon package to enable
ydotoold &                          # or a user service: it creates the uinput device
ydotool mousemove --absolute -x 480 -y 260   # absolute move; its space is 2× the screen here
ydotool click 0xC0                  # 0xC0 left, 0xC1 right, 0xC2 middle
ydotool click 0xC0:1                # hold left (":1" down, ":0" up) — a drag is move, down, move, up
ydotool mousemove -w 40 0           # relative move
ydotool scroll 0 -1                 # one notch down
```

`wtype` types text (`wtype "hello"`) and does no pointer; `dotool` is an AUR alternative that needs
no daemon. Hyprland's own bridge has no pointer dispatch in this build, so an injector is the way.

**The window gets a workspace of its own.** Tiling squashes it beside the terminal and `grim`
photographs whatever is on top, so `start` picks a free workspace on the focused monitor, launches
there and puts the desktop back; `shot` raises that workspace, captures and restores. Nothing else
has to know which workspace the app is on. `shot --no-raise` takes a picture where the window
already is, for a case where the desktop must not move at all.

Why it exists: the socket is a pointer that never misses, and the screenshot is the eyes.
`cmd state` is what turns "it looks right" into an assertion.

**...and the pointer is the second opinion.** Since 2026-12-09 a click *can* be injected, so a
control that a command reaches and a click does not is a defect the channel cannot see. Two verbs
do that:

```fish
tools/nl-cockpit click 1460 376     # a real left click, in **window** coordinates
tools/nl-cockpit move 1460 376      # just put the pointer there, to photograph a hover
```

Both read the window's geometry, raise its workspace, calibrate `ydotool`'s absolute space
against `hyprctl cursorpos` (it is 2× the screen on this machine — a constant that silently turns
a click into a miss), land within two pixels, click, then put the desktop back. This is how the
header's `Preview` switch was found doing nothing (D137) while `cmd "mode preview"` worked.

The protocol: **one command per connection**, plain text, one fact or result per line; a
failure starts with `error` and says why. `nc -U /run/user/$UID/nextlayer-rust/control.sock`
talks to it too. `wait` is the one command that keeps its connection open, because "slice,
then tell me when it is done" is the point of the channel; it answers with the panel's status
line.

Capture policy: `shot` takes one known window by its geometry from `hyprctl clients`, with
`grim -g`, and crops with `ffmpeg`. It switches to the window's own workspace for the shutter and
switches back afterwards, which is the only way a capture can be taken while the terminal has
focus — the window is never beside the terminal, because `start` put it on a workspace of its own.
(The machine's own `shot` is for a person's captures; this is for the agent loop, and both are
geometry-based.)

## Timing a slice

Where a slice's time actually goes, phase by phase, on a real model:

```fish
NEXTLAYER_DIAG_MODEL=$HOME/downloads/3DBenchy.stl \
    cargo test -p nextlayer-hfw time_benchy -- --ignored --nocapture
```

It prints the plate build, HFW's planner, the G-code writer, HFW's verifier and the preview
conversion. On this machine, a dev build takes ~8 s of which the planner is ~7 s; a release
build takes ~6 s. If slicing ever feels slow, this is the measurement to run first — it is
how the debug-versus-release difference was found (`DECISIONS.md` D47).

## What `;WIDTH:` means, and why path × width × height does not equal the filament figure

`;WIDTH:` is a bead's **nominal width** for the move below it, and the writer turns it into `E`
through the bead's own cross-section — which is not always `width × height`:

- a **perimeter** bead is a rectangle less the four corners it does not fill, `h²(1 − π/4)`:
  **10.7 %** of 0.4 × 0.2. Both reference slicers subtract the same term;
- a **skin or infill** bead keeps the rectangle, because its corners belong to its neighbours;
- every move also carries a per-vertex `flow` of at most 1 (the scarf at a bead's ends), and a bridge
  is thinned further by `bridge_span_flow` so a long span does not sag;
- the comment is re-emitted only when the width moves by more than 0.02 mm.

So `path length × ;WIDTH: × ;HEIGHT:` is an **upper bound** on the plastic, and the `E` values are the
plastic. Measured on this machine (`G1` moves, arcs excluded): the cube's `fixtures/cube.stl` at
`profiles/voron_klipper.cfg` reads 3 083.5 mm³ of rectangle against 2 738.3 mm³ of `E` (**1.13**), the
Benchy 13 697.1 against 9 924 (**1.38**). The header's "filament used", the legend's masses and the
window's footer all come from the `E` side, and they agree with each other and with the file exactly.

If you need to check one against the other, use the comments rather than inventing the relation:

```fish
grep -cE '^G1 E-' /tmp/job.gcode    # retractions: net E excludes them, a positive-only sum does not
grep -m3 'filament used' /tmp/job.gcode
```

`DECISIONS.md` D131 has the derivation, and the HFW tests `the_width_comment_names_the_bead_the_e_values_deposit`
and `a_wall_bead_loses_its_corners_and_a_skin_bead_does_not` pin both halves of it.

## Where the presets come from

### Looking at the application this one replaces

The Qt NextLayer renders itself headlessly, which is the reference for any look change:

```fish
cd ~/dev/NextLayer/upstream
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt \
    ../oracle/models/cube_20.stl --smoke --shot /tmp/qt.png
```

1920x1080, one frame, no compositor. `--settings-tab process/surface` opens a named page,
`--panel-left` docks the panel on the left. Capture this application at the same content
(`tools/nl-cockpit start --file ~/dev/NextLayer/oracle/models/cube_20.stl` + `shot`) and put
the two images side by side before claiming a panel looks like theirs. `theme/Colors.qml` and
`theme/Metrics.qml` hold every number that both applications are supposed to share.

The application reads, in order: `NEXTLAYER_BUNDLE` (any directory), then this machine's own
store — `~/.local/share/next-layer/presets/local/next-layer-custom`, then `vendor-catalog`,
then `user` — then the demo bundle in `fixtures/bundle`. The machine's store is YAML
(`kind: printer | print | filament`, a `values:` map); HFW's bundle format is Orca/Prusa
JSON/INI. Both are read.

Your last choice of machine, process and material is remembered in
`~/.config/nextlayer-rust/ui.conf`. To see what a store holds without opening the window:

```fish
cargo test -p nextlayer-hfw probe_store -- --ignored --nocapture
```

The gear beside each preset row opens the settings page on that scope (Printer, Print,
Filament).

### Saving your own preset

While the settings page is showing, **Save as…** in the header opens a card listing exactly
what will be written: that scope's settings, with the changes you have made folded in. Give it
a name and press Save (or Enter); Escape closes the card.

The file goes to this application's own directory, never the Qt store's:

```fish
~/.local/share/next-layer/presets/local/nextlayer-rust/preset-<kind>-<slug>.yaml
```

It is read back on the next launch, merged over the store it was copied from, and selected —
so `machine`/`process`/`filament` in `~/.config/nextlayer-rust/ui.conf` can name it. A name
that already exists is refused rather than overwritten. `NEXTLAYER_PRESET_WRITE_DIR` points
the writer somewhere else, which is how the tests and a scratch run keep their files out of
your store.

The same two steps without a pointer:

```fish
tools/nl-cockpit cmd "set layer_height=0.24"
tools/nl-cockpit cmd "preset-save process Benchy 0.24"   # writes and selects it
tools/nl-cockpit cmd "preset-card process"               # the card, for a screenshot
```

## Moving a model

Drag the model on the bed — that works as soon as it is selected, no tool needed, because
selecting it is the intent. The **move tool** (the first button in the rail down the left of
the viewport) arms the axis handles and the floating 300 px *Move* card, which is where the
numbers are typed. It is not a docked panel: the Qt application shows the same card over the
viewport, only for a tool that takes numbers.

## Where things are on screen

Header (56 px) → workspace → footer (64 px). The **footer** holds the slice action and what
the plate costs; the **rail** down the left of the viewport floats over it, as does the
status toast in its bottom-left corner. The **Settings** button in the header reveals the
514 px settings page in place of the object list and properties column.

## Changing a setting

The **Settings** button in the header opens the settings page (`--settings` opens with it
showing). Pick a location, or type in the search box to filter all of them; click a row's
value, type, Enter. `⟲` on a changed row puts it back, `Reset this tab` and `Reset` clear
more. Row counts in the location strip say how many settings in each have been changed.

The same thing from the terminal, which is also how a headless run is verified:

```fish
./run.sh --settings --set layer_height=0.3 --set wall_loops=4 ~/downloads/3DBenchy.stl
```

`--set` takes either spelling (`wall_loops` is the OrcaSlicer name, `perimeters` the
surface's) and refuses a value the engine would reject, saying why. Settings that HFW
reports as `missing` or `n/a` can be neither typed nor set: the page marks them *not
implemented*.

A headless run proves the whole chain, because the G-code carries the number:

```fish
./run.sh --slice --set layer_height=0.3 \
    --save-gcode /tmp/benchy-03.gcode ~/downloads/3DBenchy.stl
```

Z steps of 0.3 mm in the file (first layer 0.2, the profile's own first-layer height),
162 layers instead of 240, 63 140 lines instead of 90 452.

## Opening and saving from the window

- **Open…** in the header opens the desktop's file dialog (the XDG portal: no toolkit
  is linked for it). Pick an STL, 3MF or a saved project.
- **Save project** / **Save G-code** in the right panel open the desktop's *save*
  dialog, pre-filled with the model's name. Cancelling writes nothing.
- The dialogs need `xdg-desktop-portal` plus a backend; this machine has
  `xdg-desktop-portal-gtk` and `xdg-desktop-portal-hyprland`. Without a portal the app
  reports "the file dialog is not available" and the command line keeps working.

## The object drawer

Qt's object list is a 386 px drawer beside the rail, toggled by the strip's `list` button and
`Ctrl+L` (D98). Each row has a visibility eye, the name (double-click to rename), and the object's
size and position; the footer acts on the selection. Hiding a part is a real edit, not a view
option: a hidden object is not drawn, not picked and not printed, and it stays in the file.

Nothing here can press a toggle or an eye, so both are on the control channel:

```fish
tools/nl-cockpit cmd "objects-panel open"     # open | close | toggle
tools/nl-cockpit cmd "visible 1 off"          # object 1 (1-based, as the drawer draws them)
tools/nl-cockpit cmd "rename-object 1 bracket"
tools/nl-cockpit cmd "centre"                 # the selection, X/Y, as the drawer's button does
tools/nl-cockpit state | grep -E "hidden|objects-panel"
```

Hiding everything and slicing is answered in the person's words — `every object on the plate is
hidden` — rather than by the engine's ("every object on the plate is disabled").

## Looking at a slice

A preview is the only way to judge what the engine planned, and getting close to a part needs the
scroll wheel, which nothing here can inject. Both are on the channel:

```fish
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd "wait 400"
tools/nl-cockpit cmd "layers 100-161"     # a band, or `layers all`
tools/nl-cockpit cmd "legend Sparse infill"   # one line type off, as the legend's eye does
tools/nl-cockpit cmd "select 1"
tools/nl-cockpit cmd "zoom 20"            # wheel lines: positive closer (D102)
tools/nl-cockpit shot /tmp/preview.png
```

Each bead is drawn as a **lidded barrel** — an ellipse centred on the layer's mid-height and 40 %
taller than the layer, widest at mid-height, `1 %` wider than its extrusion each side, lidded at both
ends, and stopping exactly where the plan says (D105, D106) — in the reference's own palette. If a preview looks like plastic blocks rather than lines, that is the number to check first:
`cargo test -p nextlayer-hfw do_beads_tile -- --ignored --nocapture` reports the gaps per role, and
`roles_on_the_top_layer` prints what one layer's plan actually holds — a bar drawn across a filled
surface is either a wall in the plan or the layer below showing through. When a *preview* looks wrong,
the order that settles it is: does the plan hold the geometry (`roles_on_the_top_layer`,
`how_loops_close`, `beads_per_layer`), and only then is it the drawing. Both of D106's defects turned
out to be the drawing, but that was measured first.

The **reference picture** for the preview is the Qt application, captured live (the headless `--smoke
--shot` under eglfs does not initialise its G-code view; the same command on Wayland does):

```fish
hyprctl dispatch 'hl.dsp.focus({workspace=9})'      # an empty workspace, so the window is full width
cd ~/dev/NextLayer/upstream
build/src/next-layer-qt/next-layer-qt ~/downloads/3DBenchy.stl --preview ~/downloads/benchy.gcode \
    --smoke --shot /tmp/qt-ref.png                  # prints "gcode view: N frames"
```

**OrcaSlicer is the reference for the *model*, and its G-code is readable even though its UI cannot be
driven here** (switching it to Preview is a click; its CLI refuses to slice with this machine's
profile — `Relative extruder addressing requires resetting the extruder position`). The owner's sliced
file is `~/downloads/3DBenchy_PLA_39m45s.gcode`, and it answers questions about the look that a
photograph cannot:

```fish
grep -c ';TYPE:' ~/downloads/3DBenchy_PLA_39m45s.gcode                      # roles
grep -m1 '; total layer number' ~/downloads/3DBenchy_PLA_39m45s.gcode      # 240
# extrusion widths per role: pair each ;WIDTH: with the following G1 move
```

**Compare at the same layer height.** Orca's reference is 0.2 mm; the default process preset here is
0.3 mm, and a 0.4 × 0.3 bead is nearly square — "blocky" is mostly the profile, not the renderer:

```fish
tools/nl-cockpit cmd "preset process Voron 0.2"
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd "zoom 100"        # about 2 mm across, where the section is visible
```

## The transform card and its tools

Qt has one numeric card, shown while a tool that takes numbers is armed (D100):

```fish
tools/nl-cockpit cmd "select 1"
tools/nl-cockpit cmd "tool rotate"        # move | rotate | scale | none
tools/nl-cockpit cmd "rotate 0 0 45"      # the card's three angles, absolute
tools/nl-cockpit cmd "tool scale"
tools/nl-cockpit cmd "scale 1.5"          # uniform, as the card's one field
tools/nl-cockpit cmd "tool move"          # the axis gizmo appears; `tools` says handles drawn
tools/nl-cockpit cmd "placement 120 110 0"
```

A typed number in the card is one undo step and goes through `Document::set_placement`, so it is the
same transform the renderer draws and HFW slices. Only the move tool has handles — Qt gates its gizmo
on `moveEnabled` and gives rotate and scale numbers instead.

One warning worth knowing: HFW's support generator **panics** (`attempt to subtract with overflow`,
`support/src/lib.rs:823`) on some rotated plates — the Benchy turned 15°/45° is one. The panel
reports the panic's own sentence, names it as an HFW fault, and keeps the other plates slicing; the
workaround is `object-setting support=off` on that object.

## What a project remembers

A project is a zip holding `meta.json` (the plate list, the active index, each plate's bed, and the
print setup) plus one HFW project per plate. The **print setup** is the three preset names the
document was saved with (D101); opening adopts them when this library has them and says so when it
does not, rather than slicing on whatever machine happens to be open:

```fish
tools/nl-cockpit cmd "preset machine Voron 2.4 350"
tools/nl-cockpit cmd "save-project /tmp/setup-test.3mf"
tools/nl-cockpit cmd "preset machine Voron 0.2"
tools/nl-cockpit cmd "open /tmp/setup-test.3mf"
tools/nl-cockpit state | grep ^machine      # back to Voron 2.4 350
```

The manifest is at version 3: 1 had no beds, 2 added them, 3 the setup. Older files open, with the
missing facts read as `None` (the bed falls back to the profile in force; the setup is simply not
there). A newer file is refused by number rather than half-read.

## What one object prints differently

A part can carry its own print settings, its own layer heights, and settings a foreign file held
that this engine cannot use (D99). All three live in `nextlayer_core::ObjectSettings` on the object,
reach HFW's plate when the slice snapshot is built, and come back out of HFW's own project part — so
they survive save and reopen, and opening a project written by the Qt application no longer drops
them.

Qt's `ObjectSettingsDialog` is here as the object settings dialog: 720 × 680 over the window, two
tabs, one row per setting the engine lets an object override, an inherit/override toggle, "Drop
every override", the kept-foreign footer, and the layer-height band. `Ctrl+Shift+P` opens it for the
selection, and the drawer's title row has a `tune` button while the selection card covers the
footer.

Nothing here can click a toggle or type into a field either, so the channel carries both:

```fish
tools/nl-cockpit cmd "select 1"
tools/nl-cockpit cmd "object-settings open"          # open | close | toggle | layers
tools/nl-cockpit cmd "object-setting walls=5"        # one setting, checked before it is stored
tools/nl-cockpit cmd "object-reset walls"            # back to the plate's
tools/nl-cockpit cmd "object-band 5 20 0.12"         # a layer-height band, as Apply does
tools/nl-cockpit cmd "object-uniform"                # back to the printer's layer height
tools/nl-cockpit state | grep -E "object-overrides|layer-bands"
```

A band restates the profile's own layer height outside itself and steps to the band's height inside,
which is Qt's `setLayerHeightRange`; the measured effect on the Benchy at a 0.30 mm profile is 161
layers plain, 234 with a 0.12 mm band from 5 to 20 mm, and 158 with a 0.40 mm one.

## Unsaved work: the close guard

Closing the window — its close button, the compositor, `Ctrl+Q`, or a script's `quit` — asks first
when the document differs from its file, because on this machine a question is the cheapest thing
there is and a lost plate is not (D96). The card is Qt's: **Save and close `S`**, **Discard `D`**,
**Cancel `Esc`**, and asking a second time while the card is up is itself an answer — discard.

Nothing here can press a button or send a keystroke, so the card is answered through the control
channel:

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl   # an import is unsaved work at once
tools/nl-cockpit cmd quit                                # ok shown close guard
tools/nl-cockpit state | grep -E "modified|close-guard"   # modified yes / close-guard open
tools/nl-cockpit cmd "close-guard cancel"                # back to work
tools/nl-cockpit cmd "close-guard save"                  # writes the project's own file, then closes
tools/nl-cockpit cmd "close-guard discard"               # throws it away and closes
```

The compositor's close is a *different* path and worth checking separately, because it is the one a
person actually uses — it goes through `Window::on_window_should_close`, not through a command:

```fish
hyprctl dispatch 'hl.dsp.focus({window="^(nextlayer-rust)$"})'
hyprctl dispatch 'hl.dsp.window.close()'
tools/nl-cockpit state | grep close-guard                # open, and the window is still there
```

`modified yes|no` in `state` is `Document::modified()`: the file would differ. A fresh window is
`no` (the bed came from the profile, not from a file); an imported model is `yes`; a project opened
from disk is `no`.

## Saving and reopening a plate

1. Import something and move it: `./run.sh ~/dev/HFW/fixtures/cone.stl`, drag it, rotate
   it in the panel.
2. Right panel → **Save project**: choose where, and the panel prints
   `project saved to /path/you/chose/cone.3mf`.
3. Quit, then open that file: `./run.sh ~/downloads/cone.3mf`. The objects come back
   with the placements they were saved with, and the first is selected.
4. A file written by the Qt NextLayer also opens:
   `./run.sh fixtures/projects/plate-overrides.3mf` — that fixture is a *project*, which
   is why it was used to test reopening; any STL works the same way
   (`./run.sh model.stl`).

HFW's project format keeps geometry in the object's own frame and the placement
beside it, so a reopened object is still editable rather than baked.

A project also carries **each plate's bed** (D97): a file saved on a 350 mm printer reopens on
350 mm even if the panel is showing a Voron 0.2, and switching the printer afterwards counts as
unsaved work. Files written before D97 have no bed and take the profile's, which is what they
were saved from.

```fish
python3 -c "import zipfile,json;print(json.loads(zipfile.ZipFile('/tmp/p.3mf').read('meta.json')))"
# {'version': 2, 'active': 0, 'plates': [{'name': 'Plate 1', 'locked': False,
#   'bed': {'width_mm': 350.0, 'depth_mm': 350.0, 'margin_mm': 2.0}}]}
```

Headless alternative, for the same code path without the window:

```fish
cargo test -p nextlayer-hfw slice:: -- --nocapture
cargo test -p nextlayer-desktop slice_panel
```

## Manual verification (what "it works" looks like)

1. Start the binary from a terminal: no output, window appears within a few
   seconds (first frames take ~4 s while shaders compile).
2. Header reads "NextLayer / Rust" left, "Stage 4B — import, select, transform"
   right.
3. Centre panel shows a 220 mm bed outline with its origin at the front-left
   corner (where the red/green/blue axes start), a 10 mm grid, and a lit orange cube
   standing in the middle of the plate (the placeholder used when the plate is
   empty). Bottom-left of the viewport shows the GPU name (e.g.
   `Intel(R) UHD Graphics (CML GT2)`), the projection, the orbit distance and the
   snap step.
4. **Middle-drag** orbits, **shift + middle-drag** pans, **wheel** zooms. The cube
   must not move relative to the bed — only the camera moves.
5. Resize the window: the bed stays fully visible at any shape (the vertical field
   of view widens in narrow panels), no flicker, no stale pixels.
6. Press `2` (top view), `4` (front), `1` (iso), `p` (orthographic), `f` (frame).
   The toolbar chip highlight follows the number keys.
7. Start it with a model path: the test cube is replaced by the model, dropped onto
   the middle of the bed with its lowest point on `Z = 0`, selected automatically, and the status bar shows
   `#1 name · N tris · H mm tall · 1 on plate · undo 1`. The left panel lists it;
   clicking a row selects it.
8. With a selection the viewport draws the translate gizmo over the object: red X,
   green Y, blue Z arrows plus three amber/teal/violet plane squares. Drag an
   arrow: the object slides along that axis in 1 mm steps, and releasing leaves
   **one** undo step (`Undo: N` in the status bar goes up by one for the whole
   drag). Hold Alt while dragging: no snapping.
8b. **Grab the model itself** anywhere away from the gizmo and drag: it slides
   across the bed like Orca/PrusaSlicer's move tool, keeping its height, in 1 mm
   steps, one undo step. Pressing the body also selects it. Pressing a handle
   still wins over the body.
9. Press `Escape` mid-drag: the object returns to where it was and the status bar
   does not gain an undo step.
10. Right panel: click a value, type a number, Enter. The object moves by exactly
    that much and the drawn position matches. `−`/`+` step the value. Typing a
    zero scale shows a refusal instead of collapsing the model.
11. `Del` removes the selection, `Ctrl+D` duplicates it (offset 10 mm, named
    `… copy`) and selects the copy, `Ctrl+Z` undoes, `Ctrl+Shift+Z` redoes.
12. Close the window: the process exits (`pgrep -f debug/nextlayer-desktop$` empty).

### Controls

| Input | Action |
| --- | --- |
| middle-drag | orbit |
| shift + middle-drag | pan |
| wheel | zoom |
| `1` | isometric (default) |
| `2` / `3` | top / bottom |
| `4` / `5` | front / back |
| `6` / `7` | left / right |
| `F` | frame the selection, or the whole plate when nothing is selected |
| `P` | perspective ↔ orthographic |
| left click | select the object under the pointer / clear the selection |
| drag a gizmo handle | move the selection along that axis or plane (1 mm snap) |
| drag the model body | slide the model across the bed, height unchanged (1 mm snap) |
| Alt (held while dragging) | no snapping |
| arrows / PageUp / PageDown | nudge the selection 1 mm in X·Y / Z |
| `Delete` | delete the selection |
| `Ctrl+D` | duplicate the selection |
| `Ctrl+Z` | undo |
| `Ctrl+Shift+Z` or `Ctrl+Y` | redo |
| `B` | slide every off-bed object back onto the usable plate |
| `Escape` | cancel a drag, else clear the selection |
| click a value in the panel | type a number (Enter commits, Escape cancels) |

The toolbar in the top-left of the viewport does the same things with the mouse.
A click inside the viewport gives it keyboard focus.

## Machine-specific traps

- **Screenshots of an unfocused window are colour-shifted.** `decorations.lua`
  sets `inactive_opacity = 0.75`, so an unfocused app is blended 25 % with the
  wallpaper. Numbers looked like `29,33,43` instead of `27,30,36`. Focus the
  window before capturing (`hyprctl dispatch focuswindow …`, or just launch it
  and don't steal focus), otherwise numeric pixel checks are meaningless.
- **Hyprland tiles the window** at 948x1022 instead of honouring the requested
  1280x800: there is no floating rule for class `nextlayer-rust`. That rule
  belongs in `dotfiles`, not in this repo.
- `shot app <out> -- <cmd>` captures too early for this app (the first frame takes
  ~4 s), so it produced a wallpaper-only image. Use `shot full` after `sleep 9`,
  then crop to the window rectangle from `hyprctl clients -j`.
- **After a resize, wait ~2 s before capturing.** GPUI can render one or two
  frames at a transient window size (observed: a 1904x1024 frame for a 948x1022
  window), so a screenshot taken immediately shows a wrongly-scaled scene.
- Never `hyprctl dispatch 'hl.dsp.window.move(...)'` to reach the app window: it
  acts on whatever is focused, which may be the terminal you are typing in. If a
  window must be focused, launch it and capture immediately, before anything else
  takes focus.
- lean-ctx's shell allowlist blocks `lspci`/`vulkaninfo`; use the native bash tool
  for hardware probing.
- **Model colours are lit, so exact-colour checks need the light term.** A model
  vertex of `0.62, 0.67, 0.75` appears as roughly `146,158,177` on an upward face
  and darker on the sides. Check for a *cluster* of bright pixels, not one value.

## Capturing for review

```fish
hyprctl dispatch 'hl.dsp.window.center()'
shot full ~/pictures/screenshots/screenshot-(date +%Y-%m-%d)_stage2-viewport.png
```

Then either look at it, or check it numerically (see `DECISIONS.md` D10):

```fish
python3 - <<'EOF'
from PIL import Image
from collections import Counter
# Any capture of the window; `shot full` writes the PNG and prints its path.
im = Image.open("screenshot-YYYY-MM-DD_label.png").convert("RGB")
vp = im.crop((240, 48, 720, 1010))          # inside the window, left panel excluded
c = Counter(vp.get_flattened_data())
print("grid", c[(51, 56, 66)], "bed", c[(106, 114, 127)], "cube", c[(216, 149, 63)])
EOF
```

## Is a bad-looking preview the plan or the renderer?

Ask the adapter, not the screen:

```fish
NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl \
  cargo test -p nextlayer-hfw diagnose_benchy -- --ignored --nocapture
```

It prints the beads per role, their widths, and the spacings between wall loops. If
widths are uniform and loop spacing equals the width, the plan tiles and the picture is
the renderer's problem (joins, layer steps, colour); if beads are thinner than their
spacing, the profile is asking for a sparse fill.

For one layer's grouping into paths — whether a break in a drawn wall is the plan's or the
renderer's — use the contiguity dump, which also prints the widest path bead by bead:

```fish
NEXTLAYER_CABIN_MODEL=~/downloads/3DBenchy.stl NEXTLAYER_CABIN_LAYER=160 \
  cargo test -p nextlayer-hfw --test path_contiguity -- --ignored --nocapture
```

`gaps-in-path 0` means every bead of a path starts where the last ended, so the plan is
contiguous and nothing is being dropped. Measured on layer 160: outer wall 44 beads in 1
path, inner wall 50 in 4, gap fill 92 in 28.

### The same plan, drawn by OrcaSlicer

The reference application is the second opinion, and it will draw this engine's own file —
which is the cleanest way to separate the plan from the renderer:

```fish
orca-slicer /tmp/nb2.gcode     # opens straight into Preview
```

Pointer input works on this machine (`/dev/uinput` carries an ACL for the logged-in user,
so `nohup ydotoold &` is enough; no root and no group change). Three things cost a session to
learn:

- **Absolute coordinates are half the screen.** `ydotool mousemove --absolute -x 806 -y 50` puts
  the pointer at screen `1612, 100`; check with `hyprctl cursorpos` rather than trusting the sum.
- **`ydotool click 0x00` is not a click** — it selects the left button and does nothing else.
  A click is `0xC0`; a drag is `0x40` (down), a run of `ydotool mousemove -x -5 -y -2`, then
  `0x80` (up).
- **The canvas needs one click before it takes the wheel**, and the wheel's sign is not reliable,
  so capture between steps. Zoom is `ydotool mousemove --wheel -x 0 -y 1`; over Orca's
  right-hand slider the wheel scrubs layers instead.

Focus the workspace with `hyprctl dispatch 'hl.dsp.focus({workspace=8})'` first and restore it
afterwards — the owner works on workspace 1, and a capture of the wrong workspace photographs
their terminal.

## Speckles on the toolpath

The preview is 4x multisampled and beads overlap their joints by a micrometre. If
speckles still show at a grazing angle, the next suspects are the bead end caps (not
drawn) and the missing overlap *between* beads that touch side to side; report the camera
angle and the file, and the fix is geometric rather than a smudge.

## Saving fails with "No such file or directory"

The folder a save needs does not exist. The application resolves the XDG download folder
from `$XDG_DOWNLOAD_DIR` and `~/.config/user-dirs.dirs`, and only picks a name that is a
real directory (`DECISIONS.md` D42), so this should not happen from the UI; if it does,
the message names the folder, and the save dialog can be pointed anywhere.

## "part plus skirt … does not sit inside the bed outline"

That is HFW refusing a plate, not a bug in the slice: the part is too close to the
edge once the skirt and the writer's 2 mm strip are added. The application now flags it
before slicing (`2 objects stand off the plate — press B …`) and paints the parts red.
Press `B` in the viewport, or drag the part inwards, and slice again.

## Troubleshooting

| Symptom | Likely cause |
| --- | --- |
| Window never appears, process alive | GPU/EGL init problem; add `RUST_LOG=info` and `env_logger::init()` |
| Viewport panel is empty, no error | no `WgpuContextHandle` (headless/test window, or device lost) — `draw()` returns `None` by design |
| `wgpu` validation panic in the log | zero-sized render target or a pipeline/attachment format mismatch; check the clamp in `ViewportView::target_size` |
| `error: failed to run custom build command for … wayland/x11` | missing `pkg-config` development package |
| Linker OOM during build | the build was not run under `systemd-run … MemoryMax=6G` |

## Known state

Where the project is, what is broken and what is next is docs/STATE.md, and only there. What
belongs *here* is the handful of facts about the build and the machine that outlive a stage:

- Cancel stops between objects, not mid-object (HFW's progress granularity).
- Cargo.lock is kept (binary workspace): versions are deliberate.
- The repository is public at <https://github.com/CWebb89/NextLayer-rust>. HFW is pinned by git
  revision, so a clone needs no neighbouring checkout; the slicing fixtures are checked in.
- This app's own data lives under `$XDG_DATA_HOME/nextlayer-rust` (else `~/.local/share/nextlayer-rust`):
  `recent.txt` today, and the printer's address and key when the Device screen lands (owner-read/write).

## The plate's artwork (a bed picture)

The plate's top face is drawn from a PNG if one is there: the grid, the maker's
mark and the plate label all come from that picture, as they do in the Qt
application.

```fish
set dir ~/.local/share/nextlayer-rust/bed     # or set NEXTLAYER_BED_DIR
mkdir -p $dir
cp ~/dev/NextLayer/src/qt/assets/bed/voron24_350_bed.png $dir/   # your own copy
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
grep "plate artwork" /run/user/1000/nextlayer-rust/app.log
```

- Any `*.png` in the directory works; a name containing `bed` wins over others.
- `NEXTLAYER_BED_DIR=/somewhere tools/nl-cockpit start` points one run at another
  picture without moving files.
- The Qt application's bed image is licensed with that project (AGPL), so it is
  **not** in this repository and must not be committed to it. Copying it to your
  own machine is fine; the directory is outside the repo.
- No file means a flat plate and the generated 10 mm line grid. The log line says
  which of the two you are looking at.

## Stepping a number

Numeric settings are `− value unit +`. A press steps by the value's own precision:
`0.24` → `0.25`, a whole number → the next one, `15%` → `15.01%`. Every press is a
normal, validated override, so `tools/nl-cockpit override` and **Reset** treat it
like a typed change, and `Undo` is not involved (settings are not document edits).

```fish
tools/nl-cockpit cmd overrides        # what a few presses have changed
tools/nl-cockpit cmd "reset brim_separation"
```

There is no key that steps a row yet (Qt also steps on the wheel and on Up/Down):
that is named as unfinished in `DECISIONS.md` D59.

## Reading one setting without a pointer

The settings page filters as you type, and the control channel can type for you:

```fish
tools/nl-cockpit cmd "search toolchange"   # filter the page to matching rows
tools/nl-cockpit cmd search ""             # clear it
tools/nl-cockpit shot /tmp/rows.png --crop 0,290,520,300
```

Each row says what the engine makes of it: a small `partial` tag means HFW reads the
setting but not everywhere; "not in this engine" means the name exists in the surface
and HFW does not implement it. Counts, from an ignored test:

```fish
cargo test -p nextlayer-desktop how_many_rows -- --ignored --nocapture
```

## Auto-orienting a part

The rail's `autorenew` button (and the control channel) puts a part in the pose that needs
the least support, then the lowest one, and drops it on the bed:

```fish
tools/nl-cockpit cmd "rotate 90 0 0"   # tip the selection onto its side
tools/nl-cockpit cmd orient            # "ok auto-oriented the selection"
tools/nl-cockpit shot /tmp/upright.png --crop 700,180,1200,860
```

It reports `nothing to orient` when the part is already in its best pose — that is not a
failure, it is why pressing the button does not add an empty undo step. The score is the
overhang area (faces pointing down past 45°, minus the one it stands on), then the height;
`DECISIONS.md` D62 says why height alone is the wrong rule.

## Is a drag slow? Measure it, do not guess

A drag rebuilds the scene on every mouse move. Since D92 the objects are not transformed there at
all — each one is a mesh on the GPU and a model matrix in a uniform — so the frame is the stage plus
one 128-byte write per object. Before changing anything, run the two commands below: the first says
what the per-vertex CPU path still costs (it is kept as the reference the GPU path is tested
against), the second says whether the *scene build* is the problem at all.

```fish
# the per-vertex loop on the owner's fixture: dev build, then release
cargo test -p nextlayer-render -- one_benchy --ignored --nocapture
cargo test -p nextlayer-render --release -- one_benchy --ignored --nocapture

# the frame the renderer is handed, all of it: the stage, the plate's furniture and the objects
NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl \
    cargo test -p nextlayer-desktop -- benchy_scene_build --ignored --nocapture
```

`push_mesh` was 62.0 ms in a `dev` build and 7.6 ms in `--release` — the difference was
`opt-level`, because `[profile.dev.package."*"]` covers dependencies and not this workspace's own
libraries. `D90` names the two crates that are now optimised in a dev build too. After D92 the same
test prints **7.3 ms** (it measures a function the viewport no longer calls) while `build_scene`
prints **best 0.01 ms, mean 0.01 ms** and reports what one rebuild writes — 59 KiB of stage and 256
bytes of placement, against 28 MiB before.

If a drag gets slow again, those two numbers say where: tens of milliseconds in `build_scene` means
geometry is being rebuilt, a growing `mesh_uploads` count means the renderer is losing a mesh's
identity (`Renderer::mesh_uploads`, and `MeshCache::plan` decides it).

## The buttons on the bed

The plate's chrome is drawn **in the plate plane**, as the Qt application draws it: the name, the
number and the six button glyphs are rasterised into one atlas (`apps/nextlayer-desktop/src/
chrome_atlas.rs`) and laid on the bed as textured quads, so they foreshorten with the plate and a
model standing in front of them hides them (D93).

```fish
tools/nl-cockpit cmd "plate add"            # a second plate brings its number too
tools/nl-cockpit cmd "rename-plate Voron intake"
tools/nl-cockpit shot /tmp/bed.png --crop 1400,540,260,260   # the button column
ffmpeg -i /tmp/bed.png -vf "crop=260:260:1400:540,scale=1040:1040" -y /tmp/bed-6x.png
```

The startup log says what the pictures cost — `chrome atlas: <w>x<h> px, <n> picture(s), <k> inked
pixel(s)` — and a zero there means the text system rasterised nothing, which is a blank plate
rather than an error. `NEXTLAYER_DUMP_ATLAS=/tmp/atlas.raw tools/nl-cockpit start …` writes the
pixels out; `ffmpeg -f rawvideo -pix_fmt rgba -s <w>x<h> -i /tmp/atlas.raw -vf
"alphaextract,negate" atlas.png` shows them, and is how the block order was last checked.

The picture's **top edge is at the back** of the plate: a caption on a table is written with its
top away from the reader. That is what `a_decal_lies_in_the_plane_the_right_way_up` pins, and what
the name reading backwards looked like when it was the other way round.

## Turning the camera, the chrome's hover, and the hints

Nothing here can inject a pointer — `hyprctl dispatch 'hl.dsp.cursor.move({x=…,y=…})'` lands 5–45 px
off a 34 px button — so the camera, the bed chrome's hover state and every tooltip are driven from
the control channel:

```fish
tools/nl-cockpit cmd "view top"          # iso|top|bottom|front|back|left|right
tools/nl-cockpit cmd "orbit 150 10"      # degrees, as a middle-drag
tools/nl-cockpit cmd "hover add"         # the pointer's fill and hint on one of the plate's buttons
tools/nl-cockpit cmd "hover name"        # the plate's own name: "Rename Plate 1"
tools/nl-cockpit cmd "hover view-top"    # a camera-card button: "Top view (2)"
tools/nl-cockpit cmd "hover rail-move"   # a tool-rail button
tools/nl-cockpit cmd "hover none"
```

A hint appears through the same 450 ms timer a real hover starts, so the delay is photographed
rather than asserted: shoot immediately and there is nothing, wait a second and there is the hint.
`hover nope` answers with every name it does know.

`orbit` is how the bug in D94 was found: at `orbit 150 10` the far side of the plate lost every
button glyph, because each button was then two quads a fiftieth of a millimetre apart and the depth
buffer decided which survived. **Turn the camera before believing a decal**, and photograph the far
side as well as the near one.

`hover` pins the state instead of waiting for a pointer, and `hover none` releases it. A screenshot
straight after a command can still be the *previous* frame — take two, or wait a second. The
tooltip itself is `apps/nextlayer-desktop/src/tooltip.rs`: Qt's `components/Tooltip.qml` as one
state for the window plus a box a control hangs beside itself (D95).

## The keyboard, and the list of it

Every shortcut the application has is one row in `apps/nextlayer-desktop/src/keymap.rs`. The
shell's key handler looks its action up there, the `File` menu shows each row's key from there,
and the `?` window draws the whole table from there — so the menu cannot offer a key that does
nothing, and the help cannot describe a key that does not exist:

```fish
tools/nl-cockpit cmd shortcuts          # the window, as `?` and F1 open it
tools/nl-cockpit shot /tmp/keys.png --crop 520,40,560,620
tools/nl-cockpit cmd "menu file"        # the header's File menu, with its keys
tools/nl-cockpit shot /tmp/file.png --crop 230,30,420,400
```

`Ctrl+O`, `Ctrl+S`, `Ctrl+E`, `Ctrl+N` and `Ctrl+Q` are the shell's; `f`, `p`, `1`–`7`, the
arrows, `Ctrl+Z` and the rest are the viewport's. Both read the same table (D88, D89) — adding a
key means adding a row, and nothing else.

`?` is a shifted key, so a text field owns it as a character while one has the keyboard —
`F1` is the same action and always works, which is why Qt binds both.

## Selecting more than one object

A selection holds several objects, as Qt's does: **Shift or Ctrl** with a left press adds the
object under the pointer, and pressing it again takes it out. **Ctrl+A** selects the plate.
Everything selected moves together (one drag, one undo step), and Delete, duplicate,
auto-orient and the arrow keys act on the whole selection.

Nothing here can inject a pointer, so the control channel makes the same selection by number —
the last one named becomes the primary, the object a numeric field or the gizmo acts on:

```fish
tools/nl-cockpit cmd "select 1 2"     # two objects, the second primary
tools/nl-cockpit cmd "select all"     # Ctrl+A
tools/nl-cockpit cmd objects          # `+` is another selected object, `*` the primary
tools/nl-cockpit shot /tmp/two.png --crop 300,700,700,220
```

`select N` still selects one. In `objects`, `+` marks a selected object and `*` the primary.

## Opening a menu without a pointer

Menus cannot be clicked here, so the control channel opens them:

```fish
tools/nl-cockpit cmd "menu plate"    # the plate selector's menu
tools/nl-cockpit cmd "menu slice"    # Slice plate's chevron
tools/nl-cockpit cmd "menu export"   # Export G-code's chevron
tools/nl-cockpit cmd "menu none"     # close
tools/nl-cockpit shot /tmp/menu.png --crop 500,40,620,210
```

A menu is a claim about what the application can do; a screenshot of it is the only way to
check the claim is true rather than trusting the code that builds it.

## Reaching a printer — planned, and what it will call

The Device screen is the next piece of work (docs/STATE.md), and it is the first part of this
application that talks to another machine. Three facts keep it small:

- **State is one GET.** `http://HOST:7125/printer/objects/query?print_stats&virtual_sdcard&heater_bed&extruder`
  returns `result.status` with `print_stats.state` and `.filename`, `virtual_sdcard.progress`
  (0..1), `heater_bed.temperature` and `extruder.temperature`. Qt's status line is that JSON
  formatted as `printing 42% - f.gcode  |  bed 60 C, nozzle 210 C`, and matching that string is a
  test, not a judgement call.
- **A file is one multipart POST** to `/server/files/upload`, field `file`, with `print=true` to
  start it; an API key is `X-Api-Key`, and is only needed when the host asks for one.
- **The page is not the API.** Mainsail and Fluid are served on port 80; the API listens on 7125.
  A host typed without a port means the page; uploads still go to 7125.

`ureq` (cached in this machine's cargo registry, so it resolves offline) plus `serde_json` is the
whole dependency story. The client lives behind a trait so the screen holds no socket, and its
tests run against a stub server on `127.0.0.1:0` that answers canned Moonraker bodies — the same
way `control.rs`'s verbs are tested without a window.

**Written 2026-12-09: `apps/nextlayer-desktop/src/printer.rs` and `shell/device.rs`.** The
config, the state line, the file list, and the three sentences a failed call answers with
(`no printer is configured`, `HOST did not answer`, `HOST is unreachable`) — Qt's words. Drive the
whole screen with no printer on the network:

```fish
python3 /tmp/stub_moonraker.py 17125 &      # status query + gcodes list, canned
XDG_DATA_HOME=/tmp/nl-dev tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd device                 # the screen, on its empty state
tools/nl-cockpit cmd "device connect 127.0.0.1:17125"
tools/nl-cockpit cmd device state           # printing 42 % - 3DBenchy.gcode  |  bed 60 C, ...
tools/nl-cockpit shot /tmp/device.png
tools/nl-cockpit cmd "device close"
```

The overwritten `XDG_DATA_HOME` is deliberate: a stub address must never land in the owner's real
config. `Connect` stores the host in `printer.json` at `0600` and refreshes at once; the screen
repeats the read every five seconds while it is visible, on the background executor, so a host
that hangs cannot stall the window.
