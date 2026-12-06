# Learning guide

Plain-language tour of what exists today and the words that come with it. It
grows with the code; if it disagrees with the code, the code is right.

## What the program does right now

One Rust binary. It asks the operating system for a window, draws a frame around
a 3D panel, and inside that panel draws a build plate, a grid, world axes and a
lit cube with wgpu — the same GPU connection GPUI uses for its own widgets. The
left panel lists what is on the plate, the right panel edits the selected object's
numbers, and the status bar reports the plate and the undo history.

The camera has named views (`1`–`7`), framing (`f`) and a perspective/orthographic
toggle (`p`), plus mouse orbit/pan/zoom, and the same actions as buttons in the
toolbar.

Give it a model path and it loads the file **through HFW's mesh importer**, puts it
on the plate instead of the test cube, frames it, and lets you click it to select.
That click is a real ray through the pixel you pointed at, tested against the
model's triangles.

A selected object shows a **gizmo**: three coloured arrows and three flat plane
handles. Dragging one slides the object along that axis or plane in 1 mm steps and
records **one** undo step for the whole drag. Dragging the model's **body** (away
from the gizmo) slides it across the bed the way Orca and PrusaSlicer do,
height unchanged. `Delete`, `Ctrl+D`, `Ctrl+Z` and
`Ctrl+Shift+Z` work as they do in any editor, and the transform panel lets you type
exact position, rotation and scale values.

Rough order of events when you run `cargo run -p nextlayer-desktop`:

1. `main()` calls `gpui_platform::application()`. That starts GPUI-CE's event
   loop and picks the platform backend (on this machine: Wayland, drawing with
   wgpu over Vulkan).
2. `.run(|cx| ...)` hands you an `App`, the object that owns windows, entities
   and tasks.
3. `app::open_main_window(cx)` builds `WindowOptions` (title, size, app id) and
   calls `cx.open_window(options, ...)`.
4. The closure `cx.new(Shell::new)` creates a **`Shell` entity** and makes it the
   window's root view.
5. GPUI calls `Shell::render` whenever the window needs a frame. `render`
   returns an element tree: a column with a header, a middle row (three
   children), and a status bar.
6. Closing the window makes the last window disappear, and
   `QuitMode::LastWindowClosed` ends the process.

## Files and their jobs

| File | Job |
| --- | --- |
| `Cargo.toml` (root) | workspace: one place for edition, version, Rust version |
| `apps/nextlayer-desktop/Cargo.toml` | this app's two dependencies |
| `src/main.rs` | entry point, quit behaviour |
| `src/app.rs` | window creation; the `APP_ID` constant |
| `src/model.rs` | loading a file through HFW; nothing else |
| `src/shell/` | the workspace's state and behaviour (`mod.rs`), and one file per region: `header.rs`, `sidebar.rs`, `plate_toolbar.rs`, `tool_rail.rs`, `preview_chrome.rs`, `menus.rs`, `footer.rs` |
| `src/transform_panel.rs` | the numeric fields; a tiny text field of its own |
| `src/viewport_view.rs` | the 3D panel; the only file that knows both GPUI and wgpu |
| `crates/nextlayer-core` | the document: objects, placement, selection, undo |
| `crates/nextlayer-viewport` | camera maths and the gizmo's geometry and picking |
| `crates/nextlayer-render` | pipelines and geometry: how the scene becomes pixels |

## Vocabulary

- **crate** — a Rust compilation unit and package. `gpui-ce` is a crate; the
  name inside `use` statements can differ (`use gpui::...`) because our
  `Cargo.toml` renames it: `gpui = { package = "gpui-ce", version = "0.3.0" }`.
- **workspace** — several crates built together from one `Cargo.toml`. We start
  with one member; `crates/nextlayer-core`, `nextlayer-hfw` and friends join
  when they have real work to do.
- **entity / `Context<Self>`** — GPUI's unit of state. A `Shell` value lives
  inside an `Entity<Shell>`; `Context<Self>` is the handle used to mutate it and
  to ask GPUI to redraw (`cx.notify()`).
- **`Render`** — the trait that turns your state into an element tree, once per
  frame. Widgets are just elements; there is no retained widget tree to keep in
  sync by hand.
- **element / `div()`** — the building block of the tree. Styling is
  Tailwind-like method chaining: `.size_full()`, `.flex()`, `.p_4()`, `.bg(rgb(...))`.
  `px(48.0)` is a length; `px` here is GPUI's pixel constructor, not the CSS unit
  in the table of style suffixes.
- **wgpu** — the Rust GPU abstraction GPUI-CE uses on Linux. We borrow GPUI's
  `wgpu::Device`/`Queue` and render our scene into a texture, which GPUI paints as
  part of the window. Both must use the *same* wgpu version (29) or the types are
  incompatible — that is why the version is pinned.
- **render pipeline / shader** — a pipeline is the compiled recipe (vertex layout,
  shaders, depth rules) the GPU runs for one kind of geometry. We have two: one
  for lit triangles, one for unlit lines. The shaders are WGSL source files.
- **depth buffer** — per-pixel depth the GPU keeps while drawing, so a nearer
  surface hides a further one. Without it the cube's back faces would draw over
  its front faces.
- **orbit camera** — a camera that always looks at a target point and moves on a
  sphere around it. `distance` is the sphere's radius, `yaw`/`pitch` the angles.
- **clip space / NDC** — the coordinate space after projection, where x and y run
  -1..1. wgpu wants z in 0..1 with y pointing up, which is the "directx"
  convention in glam; OpenGL-style (z -1..1) would render nothing.
- **HFW** — the Rust slicing engine in `~/dev/HFW`. Stage 5 will depend on its
  crates directly (`hfw-mesh`, `hfw-plate`, `hfw-engine`, `hfw-gcode`,
  `hfw-config`). It is *not* a C library: it forbids `unsafe` workspace-wide.
- **C ABI / FFI** — the old NextLayer app talked to HFW through a C-style
  function boundary (`hfw-capi`, `extern "C"`, opaque pointers). We do not do
  that here; Rust-to-Rust calls need no such glue.
- **app id** — the string a Wayland app publishes so the compositor can match
  window rules. It is `nextlayer-rust`; on X11 it becomes `WM_CLASS`.
- **one source of truth** — model placement must exist once. The renderer draws
  a copy for display; the plate transform HFW slices must be the same value, not
  a parallel one. In the code that is `nextlayer_core::Placement`, and
  `Placement::matrix()` is the only way it becomes geometry.
- **bed frame** — where `(0, 0)` is on the plate. It is the front-left corner, so the
  plate spans `0..220` in X and Y. That is the printer's frame, the one HFW and the
  G-code use; a viewport that centred the plate on the origin would put the middle
  of the screen off the bed as far as the engine is concerned.
- **placement** — an object's translation + rotation + scale. Four numbers' worth
  of state (`Vec3` each), plus a documented order: scale, then rotate X→Y→Z, then
  move.
- **command / undo stack** — a command is one edit that stores what changed on both
  sides (`before`, `after`). The document keeps a stack of applied commands and a
  stack of undone ones. Undo pops one stack and pushes to the other; that is the
  whole idea.
- **gizmo** — the coloured handles drawn on a selected object. Ours are three
  axis arrows and three plane squares; dragging one is a "translate drag".
- **drag preview vs commit** — while the mouse button is down, the new placement
  lives in the viewport (the preview) and the document is untouched. Releasing
  sends one command, so undo has one step. `Escape` drops the preview.
- **usable plate** — the plate minus a strip around its edge. A skirt is printed around
  the part and the G-code writer keeps 2 mm clear of the outline, so "fits on the bed"
  means "fits inside the plate less that strip". An object outside it is drawn red and
  the slice refuses in one line; `B` slides it back in.
- **snapping** — rounding an edit to a step (here 1 mm) so numbers stay round.
  Ours snaps the *movement*, not the absolute coordinate.
- **screen-space picking** — deciding what the pointer is over by comparing
  positions in pixels rather than in millimetres. The gizmo uses it because a
  handle is drawn 1 pixel wide at every zoom level.
- **plane projection** — turning a pointer ray into a point on a plane (here the
  horizontal plane through the object's base). The body drag is just "where does
  the ray meet the plane now, minus where it met it when I pressed".

## How one viewport frame happens

1. GPUI calls `ViewportView::render` because the panel needs a frame.
2. `render` returns a `canvas` element: a pair of closures, "prepaint" (measure
   and prepare) and "paint" (draw).
3. Prepaint asks GPUI for its GPU device (`WgpuContextHandle::from_window`),
   makes sure the offscreen texture matches the panel size, uploads the scene the
   first time, and records one render pass into that texture.
4. Prepaint returns the texture as a `SurfaceSource`, which paint hands to
   `window.paint_surface`. GPUI composites it like any other element.
5. Mouse listeners registered in paint turn drags into `camera.orbit` /
   `camera.pan` / `camera.zoom`, then ask for another frame (`cx.notify`).

Because the camera is a small plain struct with no GPU or UI dependency, it is
unit-tested: "orbiting keeps the distance", "panning never drifts along the view
direction", "the bed stays visible at every window shape".

## Named views and why the "up" vector is fiddly

An orbit camera is `target + distance + yaw + pitch`. The view matrix also needs an
"up" direction, normally world Z. But a top view looks *along* Z, and then "up" is
parallel to the view direction: the maths is undefined and the picture flips.

The fix is to choose up based on pitch: Z when looking from the side, +Y when
looking straight down (so the top view shows +X right and +Y up), -Y when looking
straight up. A drag is clamped just short of vertical, so orbiting away from a
preset immediately leaves that special case.

## Perspective vs orthographic

Perspective divides by depth, so far things look small — how eyes work.
Orthographic skips the division: a 30 mm cube is the same size at any distance,
which is what you want when measuring or checking alignment. We size the
orthographic box from the current distance and field of view, so pressing `P`
changes the *kind* of projection without changing the framing.

## How a model gets on screen

1. `nextlayer-desktop model.stl` → `OpenModel::load`.
2. `nextlayer-hfw` calls `hfw_mesh::Mesh::load_model` (HFW's importer, not ours).
3. HFW hands back vertices as **integer nanometres** and indexed triangles. The
   adapter converts each vertex with `to_mm()` and expands the mesh so every
   triangle owns three vertices with one facing normal.
4. The viewport frames the model's bounds and asks the renderer to re-upload its
   vertex buffer. No file format code, no parser and no geometry maths is written
   by us.

## How moving works

Every object has exactly one `Placement` (translation, rotation, scale) in
`nextlayer-core`. Nothing else stores a second copy of where it is:

- the renderer multiplies the mesh by `Placement::matrix()`,
- picking transforms triangles by the same matrix,
- the panel edits the three components,
- Stage 5 will hand the same numbers to HFW so it slices what you see.

A drag does not touch the document while the button is down. It keeps a
**preview** placement in the viewport, draws that, and on release sends one
`set_placement` command. `Command` stores both the old and the new value, which is
why undo is a straight swap and why one drag is one undo step rather than a
hundred. `Escape` throws the preview away.

The gizmo's handles are sized from the camera so they look the same at any zoom,
and picking compares screen pixels (9 px from a line), which is why a handle is
equally easy to grab when you are zoomed out.

## How a file gets in and out

The Open and Save buttons ask the *desktop* for a file through the XDG desktop portal —
a D-Bus service every modern desktop runs. That is how this app gets a native file
dialog without linking GTK or Qt: the dialog belongs to the desktop, the answer comes
back as a path. The request is asynchronous, so the window keeps drawing while it is up,
and cancelling simply returns "nothing chosen".

## Where a print's settings come from

A slicer does not invent numbers: a **preset bundle** is a directory of machine,
process and material presets, and resolving one of each gives a `PrinterConfig`. The
application asks HFW for the list of names, resolves the three chosen ones, and takes
the plate size from the result — so the bed on screen is the bed the G-code is
written for. Changing the machine to a 350 mm printer grows the plate.

The profile is resolved once per selection and handed to the slice worker as a
snapshot: changing presets while a job runs cannot change the job.

## How the toolpath preview is drawn

A finished slice leaves two things: a G-code file, and a **plan** —
`Job.layers[].paths`, each path a polyline with a width at every vertex and a `kind`
(outer wall, infill, support…). The preview is that plan turned into geometry:

1. `nextlayer-hfw` walks the plan and emits one **bead** per segment, keeping the
   width at each end (beads taper) and the role the writer would label it with.
2. `nextlayer_core::Toolpath` stores them as plain data with a layer table, so the
   renderer can draw "the first N layers" without sorting anything.
3. `Scene::push_toolpath` turns each bead into a small box — as wide as the extrusion,
   as tall as the layer — with its top and two long sides, and colours it by role. The
   sides are why a stack of beads looks like a printed wall rather than a screen you can
   see through.

That is why a preview shows a thin wall as thin and an infill line as fat: the width
is real data from the engine, not a line style. The model is hidden while the preview
shows because beads sit *inside* the shell; `T` switches back.

## How clicking works

`Camera::pixel_ray` turns the pixel you clicked into a line through the 3D scene —
the same line for a perspective and an orthographic view. `raycast_triangles`
walks the model's triangles and finds the nearest one the line crosses
(Möller–Trumbore). A hit selects, a miss clears. Because it is pure maths on the
CPU, it is tested without a window; a bounding-box shortcut was rejected because
it selects a part when you click the empty corner of its box.

## Where the next stages touch this code

- Stages 1–4B (done): shell, viewport, camera, import, selection, translate
  gizmo, numeric fields, snapping, undo/redo.
- Stage 5A (done, headless): `nextlayer-hfw::slice` resolves a preset bundle into a
  `PrinterConfig`, builds an HFW `Plate` from the document, slices, writes G-code
  with `keep_position` (a plate prints where it sits) and checks it with HFW's own
  `verify`. Nine tests slice real fixtures.
- Stage 5B: the Slice button. The work must run off the UI thread with progress and
  cancellation — a 20 mm cone at 0.20 mm is ~20 s of CPU — and the status bar shows
  what `slice_using_with_progress` reports.
- Stage 6: render the preview buffer HFW produces (widths, heights, feature
  roles) instead of guessing the beads.
- Stage 7: real panels, settings, project files, rotation/scale gizmo handles.

## Reading order for a newcomer

1. `src/main.rs` (15 lines) — the whole control flow.
2. `crates/nextlayer-core/src/placement.rs` — the one transform, in 200 lines.
3. `crates/nextlayer-core/src/document.rs` — objects, selection, commands, undo.
4. `src/app.rs` — the only place that talks to the window system.
5. `src/shell/mod.rs` — the state and what it does; the regions it draws are beside it.
6. `crates/nextlayer-viewport/src/lib.rs` — the camera; `gizmo.rs` next door for
   the handles.
7. `src/viewport_view.rs` — the GPU/UI seam: drawing, picking, dragging.
8. `docs/ARCHITECTURE.md` — where it is going, and the rules that keep it sane.
