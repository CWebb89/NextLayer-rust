# NextLayer-Rust

A standalone Rust desktop slicer, built on the HFW slicing engine, replacing the
Qt/QML NextLayer application over time.

Status: **Stages 1–8 complete** — the application shell, a
wgpu viewport with orbit/pan/zoom, named views, perspective/orthographic, a **real
STL/3MF/OBJ loaded through HFW's mesh importer** (dropped onto the middle of the
bed), click selection, a **translate gizmo with 1 mm snapping**, **drag-the-model
bed moves**, **numeric position/rotation/scale fields** and **undo/redo**. Slicing
works: the **Slice** button runs HFW on a worker thread, shows layers, filament and
print time, reports HFW's own verification of the G-code, saves it to
your XDG download folder (`~/downloads` here), and marks the result stale if the plate
changes. The preview draws the
**planned beads** as solid extrusions — real widths, real layer height, coloured by
role — with `T` switching
between toolpath and model and `[` / `]` moving the visible layer range. The profile is picked from a preset bundle (the one shipped in `fixtures/`, or
`NEXTLAYER_BUNDLE`): cycle the machine, process and filament rows and the plate
resizes to the printer you chose.

Every setting the engine understands is editable in a settings page built from HFW's own
settings surface (383 rows, grouped, searchable, with the engine's defaults and a mark on
anything it does not implement), and what the page shows is what slices.

Two tools live in `tools/`: `nl-build` (every build command, memory-capped) and `nl-cockpit`
which drives the running window over a text socket and photographs it — `state`, `open`,
`preset`, `set`, `slice`, `wait`, `save`, `shot`. Nothing on this machine can inject pointer
input, so that socket is how a change is checked.

The look follows the desktop: **matugen** palettes are read from
`~/.cache/matugen/nextlayer-colors.json` (template in `assets/matugen/`), and five schemes
ship in the binary — Catppuccin, Nord, Gruvbox, Dracula and Tokyo Night — chosen from the
header button and remembered in `~/.config/nextlayer-rust/ui.conf`. Metrics and the
typeface (JetBrains Mono Nerd Font Mono) are the Qt application's own.

Coordinates are the printer's: the bed spans `0..220 mm` with its origin at the
front-left corner, the same frame HFW and the G-code use.

- Brief: `NextLayer-Rust-Pi-Agent-Start.md` (the contract for this repo)
- `docs/ARCHITECTURE.md` — what exists, how data will flow
- `docs/DECISIONS.md` — choices, evidence, open questions
- `docs/DEVELOPMENT.md` — build/run/test commands for this machine
- `docs/LEARNING-GUIDE.md` — plain-language tour of the code and vocabulary

```fish
cd ~/dev/NextLayer-rust
./run.sh                                         # empty plate + test cube
./run.sh ~/dev/HFW/fixtures/cone.stl             # any stl, 3mf or obj
./run.sh fixtures/projects/plate-overrides.3mf   # a saved project
./run.sh --slice ~/dev/HFW/fixtures/cone.stl     # open and slice straight away
# slice and write the files, no clicks (about a minute for a benchy)
./run.sh --slice --save-gcode ~/downloads/benchy.gcode \
         --save-project ~/downloads/benchy.3mf ~/downloads/3DBenchy.stl
```

Controls: **middle-drag** orbits, **shift + middle-drag** pans, **wheel** zooms,
**1–7** select views (iso, top, bottom, front, back, left, right), **F** frames the
selection (or the plate), **P** toggles perspective/orthographic, **left click**
selects an object, **drag a gizmo handle** moves it along an axis or plane,
**drag the model body** slides it across the bed (hold **Alt** to disable the
1 mm snap), **Delete** removes, **Ctrl+D** duplicates, **Ctrl+Z**/**Ctrl+Shift+Z**
undo/redo, **Escape** cancels a drag or clears the selection. The right panel edits
position, rotation and scale numerically: click a value and type. The same view
actions are buttons in the toolbar at the top-left of the viewport.

## Layout

```
Cargo.toml                     workspace root
apps/nextlayer-desktop/        the GPUI-CE application
  src/main.rs                  entry point: opens one window
  src/app.rs                   window options and root view wiring
  src/model.rs                 loads a file through HFW
  src/shell.rs                 header, object list, viewport, transform panel, status
  src/transform_panel.rs       numeric position/rotation/scale fields
  src/viewport_view.rs         the 3D panel: GPU context, gizmo drag, compositing
crates/nextlayer-core/         document: objects, placement, mesh, commands, undo
crates/nextlayer-viewport/     camera maths, presets, picking, gizmo maths
crates/nextlayer-render/       wgpu pipelines, scene geometry, WGSL shaders
crates/nextlayer-hfw/          the only code that talks to HFW (import + slicing)
docs/                          architecture, decisions, development, learning
```

`nextlayer-project` (project files) is still missing on purpose: it is added when
project save/open is actually implemented, not as empty scaffolding.
