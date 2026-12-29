# Architecture

Written 2026-12-05. Facts marked **(verified)** were read from source, crates.io
metadata, or observed in a running build on this machine. Anything else is a plan.

## Three projects

| Project | Path | Relationship |
| --- | --- | --- |
| NextLayer-Rust (this) | `~/dev/NextLayer-rust` | new application |
| NextLayer (Qt/QML) | `~/dev/NextLayer` | the application being replaced; untouched |
| HFW (slicing engine) | `~/dev/HFW` | dependency; untouched |

This directory is a git repository (branch `main`) whose history starts at
`Initial commit` and continues with the Stage 1–5A work, pushed to
<https://github.com/CWebb89/NextLayer-rust>. HFW is consumed as a **pinned git
dependency**, so a clone builds on any machine (`DECISIONS.md` D31).

## What is built (Stages 1–4B)

```
apps/nextlayer-desktop        GPUI-CE application
├── main.rs                   entry point, quit-on-last-window
├── app.rs                    window options (title, app id, 1280x800 centred)
├── model.rs                  opens a model or a project (.3mf tried both ways)
├── picker.rs                 file dialogs through the platform, and path helpers
├── icons.rs                  Material Symbols glyphs, the font the Qt app draws with
├── keymap.rs                 the one table of shortcuts both dispatchers read (D88, D89)
├── control.rs                the text control channel: nl-cockpit's verbs and their parser
├── recents.rs                what was opened, and where this app's data lives (XDG)
├── tooltip.rs                the hint card behind a control the pointer rests on
├── name_prompt.rs            Qt's one-line textPrompt for a rename
├── chrome_atlas.rs           the plate's furniture glyphs, rasterised once
├── settings_page.rs          the settings page over HFW’s surface and extra Orca rows
├── preset_card.rs            the "save these settings as a preset" card (entity)
├── text_field.rs             the one text field every panel types into
├── theme.rs                  palette (matugen + 5 schemes), metrics, type scale
├── brand.rs                  the product mark: the owner's artwork as a mask, tinted (D183)
├── about.rs                  the engine revision and page engine the About card prints
├── slice_panel.rs            Slice / Cancel / Save, on a worker thread
├── preview.rs                the toolpath the panel produced, and which layers show
├── shell/                    the workspace's state and behaviour (mod.rs)
│   ├── mod.rs                struct Shell, how it is built, wiring, sliders, execute
│   ├── header.rs             the mark, title, File, Save preset, Home/Model/Preview/Device
│   ├── preferences.rs        the Preferences and About cards (D184)
│   ├── sidebar.rs            the settings sidebar, preset block, preset dialog
│   ├── plate_toolbar.rs      the strip over the viewport and its plate list
│   ├── tool_rail.rs          the tools down the left of the canvas
│   ├── preview_chrome.rs     legend (one list, folded) and its view picker, G-code window
│   ├── home.rs               the Home screen over the plate (D144, D145)
│   ├── object_drawer.rs      the object list and its per-row actions (D98)
│   ├── object_settings.rs    Qt's ObjectSettingsDialog: per-object overrides (D99)
│   ├── catalogue.rs          the machine catalogue (D143)
│   ├── close_guard.rs        "save before closing?" and the quit path
│   ├── shortcuts.rs          the ? window drawing keymap.rs
│   ├── menus.rs              File, split, preset and plate popups
│   └── footer.rs             the footer strip and the toast
├── page.rs                   the Device screen's page: Chromium through CEF, or the WebKit
│                             bridge, behind one API (D158)
├── printer.rs                Moonraker: the stored printer, its sentence, one GET, one upload
├── webview.rs                the WebKit frame bridge: helper process, socket, frame file (D152)
├── upload.rs                 the multipart send to Moonraker
├── transform_panel.rs        numeric position/rotation/scale fields (entity)
└── viewport_view.rs          the 3D panel: GPU context, gizmo drag, paint_surface

crates/nextlayer-core         document: objects, one Placement each, the mesh type,
                              the bed, selection, commands, undo, toolpath data
crates/nextlayer-viewport     camera, presets, projection, screen<->world, gizmo maths
crates/nextlayer-render       wgpu pipelines: bed, grid, axes, model mesh, toolpath
                              ribbons, overlay lines
└── src/shaders/*.wgsl        two small shaders (lit mesh, unlit lines)
crates/nextlayer-hfw          HFW adapter: import, slicing (plate -> G-code ->
                              verification) and project save/open
crates/nextlayer-page         the printer's own page: one windowless CEF browser, behind the
                              `cef` feature (D155, D156); the Device screen's only engine
├── src/lib.rs                PageState: the last frame + its revision, and the load's state —
                              no CEF types, so it is unit-tested with nothing installed
└── src/surface.rs            PageSurface: the browser, its handlers, resize, navigate
```

Ownership after Stage 4B: `nextlayer-core::Document` is the single source of truth
for what is on the plate. It lives in a GPUI entity created by the shell and is
shared with the viewport (drawing, picking, dragging) and the transform panel
(numbers). Both observe it, so a command from either one refreshes the other.

Dependencies (verified on crates.io, 2026-12-05):

| Cargo name | Package | Version | License | Why |
| --- | --- | --- | --- | --- |
| `gpui` | `gpui-ce` | 0.3.0 | Apache-2.0 | the UI framework |
| `gpui_platform` | `gpui_ce_platform` | 0.3.0 | Apache-2.0 | picks the Linux backend (Wayland/X11 + wgpu) |
| `gpui_ce_wgpu` | `gpui_ce_wgpu` | 0.3.0 | Apache-2.0 | GPUI's wgpu device + offscreen render target |
| `wgpu` | `wgpu` | 29.x (locked 29.0.4) | MIT/Apache-2.0 | our own rendering |
| `glam` | `glam` | 0.34 | MIT/Apache-2.0 | vectors/matrices for camera and projection |
| `bytemuck` | `bytemuck` | 1.x | Zlib/MIT/Apache-2.0 | casting vertex structs to bytes |
| `hfw-mesh` | `hfw-mesh` | path dep on `~/dev/HFW` | MIT OR Apache-2.0 | STL/3MF/OBJ import, topology diagnostics |

`gpui_ce_wgpu` 0.3.0 links wgpu `^29.0.3`, so `nextlayer-render` must stay on
**wgpu 29**: a different major version cannot share a `wgpu::Device`. Cargo
unifies both requirements to 29.0.4, which is why the `Arc<wgpu::Texture>` from
the render target can be handed to GPUI directly.

## Data flow of one frame

```
ViewportView::render            (called by GPUI when the panel needs a frame)
  └─ canvas(prepaint, paint)
       prepaint:
         WgpuContextHandle::from_window(window)     -> GPUI's device + queue
         WgpuRenderTarget::new/resize(ctx, size)    -> offscreen texture
         Renderer::new(ctx.device(), format, scene) -> pipelines, buffers (once)
         Renderer::render(device, queue, view,
                          w, h, camera.view_projection(aspect))
                └─ wgpu render pass into a 4x multisampled target: clear, meshes,
                   stage lines (depth-tested), then overlay lines with the depth
                   test off (the gizmo); resolved into the texture GPUI composites
         returns SurfaceSource::Texture { texture, size }
       paint:
         window.paint_surface(bounds, source)       -> GPUI composites it
         window.on_mouse_event(..)                  -> orbit/pan/zoom, gizmo drag
```

No pixels cross the CPU: the texture GPUI composites is the texture we rendered
into.

Camera state lives in `nextlayer-viewport`, is independent of GPUI and wgpu, and
never touches model placement: an orbit changes `Camera`, and the only thing that
changes a placement is a command on the document.

### A model, from disk to screen (Stage 4A)

```
argv path ──► model::load
                └─ nextlayer_hfw::load_model
                     └─ hfw_mesh::Mesh::load_model    (STL / 3MF / OBJ)
                        └─ Point3::to_mm()            (i64 nanometres -> f64 mm)
                     └─ flat-shade: 3 vertices per triangle, one face normal
                └─ ModelMesh { positions, normals, min_mm, max_mm }
              ──► placement_on_bed(mesh, bed)                (centred, resting on Z = 0)
              ──► Document::add_placed(name, mesh, placement) -> ObjectId
                                                             (one Add command)
              ──► Document::select(Some(id))
              ──► camera.frame_box(object.world_bounds())
              ──► every frame: scene.push_mesh(positions, normals, placement.matrix(), colour)
              ──► left click: camera.pixel_ray -> raycast_transformed(.., placement.matrix())

**The unit trap**: HFW keeps coordinates as `i64` nanometres (`1 mm = 1 000 000`).
A 20 mm cube is `20 000 000` units. Everything crosses into `f32` millimetres
exactly once, inside `nextlayer-hfw`, and there is a test that a 20 mm cube
measures 20 mm rather than 20 000 000.

**Why flat shading**: STL carries per-face normals and HFW's meshes are indexed.
Keeping the index buffer and averaging normals would round the corners of a cube.
A model is expanded to three vertices per triangle at load time, which costs
memory but gives correct faceted look; crease-aware smoothing is a later
optimisation, not a correctness fix.

### A transform, from mouse to document (Stage 4B)

```
left press
  ├─ a gizmo handle under the pointer?
  │    └─ Gizmo::pick(ray, camera, w, h)     screen-space hit test, 9 px tolerance
  │       └─ GizmoDrag::begin(..)            anchor on the handle's axis/plane
  └─ otherwise the object's body?
       ├─ select it, then
       └─ FreeDrag::begin(z, translation, ray)   anchor = ray ∩ horizontal plane
  │   (mouse move, button down)
  ├─ Handle/Body::translation(ray, snap_mm)  -> preview placement
  ├─ scene rebuild uses the preview          -> drawn immediately
  ├─ Escape -> preview dropped, nothing recorded
  └─ release -> Document::set_placement(id, preview)  -> exactly one command
```

Typed numbers and stepper buttons call the same `Document::set_placement`, so the
panel, the gizmo and (Stage 5) HFW's `Plate::set_placement` see one transform per
object and one undo entry per edit.

### Profiles, and the plate they print on

```
PresetLibrary::discover(fixtures/bundle | $NEXTLAYER_BUNDLE)
  ├─ machines() / processes() / filaments()      Bundle::names, for the selector rows
  └─ resolve(machine, process, filament)         Bundle::load -> PrinterConfig -> Profile
       └─ Profile::bed_mm()                      bed_x x bed_y from the profile
            └─ Document::set_bed(Bed::new(w, d)) the plate the viewport draws
```

The panel shows the three chosen names and cycles them with `‹ ›`. A profile with a
centred origin (`origin_center`) is refused with a message rather than sliced in a
frame the viewport cannot draw. Changing a preset clears the preview and bumps the
document revision, so a finished slice is marked stale.

### Projects: the plate as a file (Stage 7B)

```
Save project ──► project::save_project(&document, profile.settings(), path)
                   ├─ plate_from_document   the same conversion the slicer uses
                   └─ Plate::save_project   HFW's 3MF project, placement beside geometry

nextlayer-desktop project.3mf
  └─ model::open: .3mf -> Plate::open_project -> objects_from_plate
       ├─ from_mesh(object.mesh())            flat-shaded mm triangles
       └─ placement_from_hfw(object.placement())
     fallback: .3mf that is not a project -> the mesh importer
  └─ Document::add_placed(..) per object      one command each, first one selected
```

`Save project` and `Save G-code` ask the desktop where to write (the platform's file
dialog, via the portal — see `DECISIONS.md` D40) and `Open…` in the header asks for a
file to open. A command-line path still works, which is also how the gate runs. The
profile is not carried in the file — it belongs to the panel, and opening layers the
current settings onto the plate.

### Slicing from the panel (Stage 5B)

```
[Slice] ──► SlicePanel::start(cx)
              ├─ document.clone() + document.revision()      the snapshot
              ├─ std::thread("nextlayer-slice")
              │    └─ slice_document_with_progress(snapshot, profile, |n, total| !cancel)
              │         └─ mpsc::Sender<Result<SliceResult, String>>
              └─ cx.spawn: 120 ms ticker -> SlicePanel::poll -> panel shows the result
```

- **Off the UI thread.** The job is plain CPU work, so it runs on its own OS
  thread; the window keeps drawing while HFW plans.
- **Snapshot semantics.** The thread owns a clone of the document. The panel keeps
  the revision it started from and compares it live: any edit after the slice marks
  the result **stale** in the status bar instead of pretending it describes the
  plate on screen.
- **One wake-up.** Nothing notifies the panel when the thread finishes, so a
  foreground task ticks every 120 ms, polls the channel and repaints.
- **Progress is HFW's granularity**: one callback per object. With one object there
  is nothing to report between start and finish, so the panel shows elapsed seconds.
  Cancel takes effect between objects (see `DECISIONS.md` D32).
- **Saving writes exactly the verified text**: `Save G-code` writes
  into the XDG download folder (`$XDG_DOWNLOAD_DIR`, else `user-dirs.dirs`, else a
  `Downloads`/`downloads` that exists), the same bytes the report
  was computed from.

### Slicing, from the document to verified G-code (Stage 5A)

```
Profile::from_bundle(dir, machine, process, filament)
  └─ hfw_config::{Bundle::discover, Bundle::load}      -> PrinterConfig
     └─ Settings::new(wall_width, 2) + apply_printer   -> the plan settings
        └─ layer heights and print order come from the same PrinterConfig

plate_from_document(&Document, &Settings)
  └─ mesh_to_hfw(ModelMesh)          flat triangles (f32 mm) -> Mesh (i64 nm)
  └─ Plate::add_positioned(name, mesh)
  └─ Placement ──► MeshTransform     field copy; both document `T*Rz*Ry*Rx*S`
     (a test compares the two matrices entry by entry)

slice_document(&Document, &Profile)
  └─ Plate::slice_using(settings, first, layer, order)   -> Job { layers, … }
  └─ hfw_gcode::generate_with_extras(&job.layers, &config, name, &Extras{..})
     └─ config.keep_position = true    a plate prints where it sits
  └─ hfw_gcode::verify(&text, &config) -> VerifyReport { layers, moves, errors, … }
```

The writer's default is to centre the print on the bed. That is right for a
command-line tool slicing one loose model and wrong for a plate: two objects would
land on each other and one object would ignore the position the user dragged it to.
So the adapter sets `keep_position`; HFW then refuses an object that is off the bed
(`OutsideBedShape`) instead of quietly moving it — a test pins that down.

### The toolpath preview (Stage 6)

```
HFW Job.layers[].paths: Line { pts, width per vertex, kind, closed }
  │   nextlayer-hfw::toolpath::toolpath_from_job
  │     ├─ one bead per segment (closed paths include the closing segment)
  │     ├─ width kept per end, because HFW plans tapered beads
  │     └─ role from hfw_gcode::feature_of(kind)  — the writer's own classifier
  ▼
nextlayer_core::Toolpath { layers: [{print_z, first_move, move_count}], moves: [bead] }
  │   Toolpath::moves_in_layers(n)   the layer range a preview shows
  ▼
Scene::push_toolpath(&toolpath, visible_layers)
  │   one solid bead per move (top + two long sides, layer height deep), square-
  │   capped by half a width so bends have no notch, width honoured, colour by role
  │   (the palette lives in the renderer, not the engine)
  ▼
wgpu: the same mesh pipeline as models, so no new shader and no new pass
```

The preview is **not** part of the document: it is the plan of a slice, held by its
own `ToolpathState` entity, written by the slice panel and read by the viewport.
Showing it draws beads *instead of* the models, because the beads sit inside the
shell. `T` toggles it, `[` and `]` move the visible layer count, and the toolbar
chip says which state it is in.

HFW already publishes a renderer-shaped preview (`hfw-capi`'s 32-byte-per-move
buffer, `docs/PREVIEW-RENDERER.md` there). It is behind the C ABI, which this
application does not touch, and its data is a flattening of exactly the `Job` we
already hold — so the conversion is done here, from the same plan the G-code was
written from, with the same `feature_of` classifier. See `DECISIONS.md` D34.

## Camera surface (Stage 3)

| Need | API |
| --- | --- |
| named views | `Camera::preset(ViewPreset::{Isometric,Top,Bottom,Front,Back,Left,Right})` |
| projection | `Camera::{projection_mode,set_projection,toggle_projection}` + `Projection` |
| framing | `Camera::frame_box(min, max)`, driven by `F` over the selection or the whole plate |
| picking | `Camera::pixel_ray(x, y, w, h) -> Ray`, `raycast_transformed(ray, positions, matrix, max) -> Option<Hit>` |
| overlays/tests | `Camera::world_to_screen(p, w, h) -> Option<Vec2>` |

Two rules worth keeping:

- The up vector is derived from the pitch: world Z normally, +Y for a top view and
  -Y for a bottom one. Looking straight down Z is undefined otherwise, and a top
  view has to show +X right and +Y up.
- Orthographic is built to match the perspective view's size at the target
  distance, so toggling `P` does not jump.

The toolbar chips, the number keys and the later keyboard/menu entry points all
call the same methods, so there is one behaviour, not three.

## Coordinate system

Millimetres, **Z up**, right-handed, bed on `Z = 0`, **origin at the bed's
front-left corner**: the plate spans `0..width` x `0..depth` (220 x 220 mm from
this machine's printer profile). That is the printer's own convention — HFW's
`bed_shape` starts at `0x0` and so does the G-code — so a value that is right here
goes to HFW unchanged.

`nextlayer_core::Bed` holds the size and the width of the strip printing cannot use
(the skirt plus HFW's 2 mm safety margin), and is the only place the frame is stated;
`Camera::isometric_over_bed` puts the camera over its middle, and
`Scene::stage(width, depth)` draws it. The camera is an orbit camera (target,
distance, yaw, pitch).

The projection keeps the bed horizontally framed: below 1:1 aspect the vertical
field of view widens (`Camera::vertical_fov`), so a tall narrow panel shows the
whole 220 mm bed instead of cropping it.

## Scene contents (Stage 2)

- Bed outline: 220 mm square.
- Grid: 10 mm steps, every fifth line brighter, centre lines skipped (axes there).
- Axes: 60 mm from the origin — longer than the 30 mm test cube so they stay visible.
- Test cube: 30 mm, sitting exactly on `Z = 0`, lit by one directional light plus
  a sky term.

Deliberate Stage 2 limits: no backface culling (a wrong winding would hide faces
and be hard to diagnose), no MSAA, no picking, single static scene uploaded once.

## Planned direction (Stages 5+)

```
nextlayer-desktop (GPUI-CE)
       |
       +----> nextlayer-core        (document/workspace state, commands, undo)
       |          |
       |          +----> nextlayer-hfw ----> HFW Rust crates (pinned git rev)
       |          |
       |          +----> nextlayer-project
       |
       +----> nextlayer-viewport ----> camera, picking, gizmos
       |
       +----> nextlayer-render     ----> wgpu 29, scene snapshots only
```

Rules:

- **One source of truth.** `hfw_plate::Plate` is the candidate canonical document
  (objects, volumes, placements, per-object settings, project save/open).
  Application state is UI state: selection, camera, panels, drag previews.
- The renderer never owns model state; it receives a snapshot and draws it.
- A committed drag becomes exactly the transform HFW receives for slicing.
- No `hfw-capi`, no `extern "C"`, no subprocess scraping: HFW is a Rust dependency.

## HFW surface available to us (verified in `~/dev/HFW`, 0.8.0)

| Need | API |
| --- | --- |
| Load a model | `hfw_mesh::Mesh::load_model(path)`, `load_stl`, `load_3mf`, `from_stl_bytes`, `load_3mf_objects` |
| Mesh geometry for preview | `Mesh::vertices()`, `triangles()`, `xy_bounds_mm()`, `z_bounds()`, `transformed(MeshTransform)` |
| Plate/objects/volumes | `hfw_plate::{Plate, PlateObject, PlateVolume, ObjectId, VolumeId, Bed}`, `Plate::new(Settings)`, `add_on_bed`, `set_placement`, `set_enabled`, `add_volume`, `remove_volume` |
| Slicing | `Plate::slice()`, `hfw_plate::slice_placed`, `slice_placed_with_progress` (per-object progress, cancellable by returning `false`) |
| Planned toolpaths | `hfw_engine::Job { layers: Vec<PlannedLayer>, stats, volume, skipped }` |
| G-code | `hfw_gcode::writer::generate*`, `hfw_gcode::verify::verify(&str, &PrinterConfig) -> VerifyReport` |
| Profiles | `hfw_config::{Bundle, presets::resolved_config, audit}` |
| Project file | `Plate::to_project / from_project`, `save_project / open_project` (3MF part `Metadata/hfw_project.xml`, version 11) |
| Snapshot/undo base | `hfw_plate::PlateSnapshot` |

HFW forbids `unsafe` workspace-wide (`unsafe_code = "forbid"`); all of the above
is safe Rust.

## Verification today

- **207 tests** (`cargo test --workspace`): bed (usable strip), document, placement,
  undo and toolpath data (37), camera/presets/projection/picking/gizmo and bed-drag
  maths (45), scene, GPU layout, multisampling and solid-bead geometry (26), HFW import
  + slicing + preview conversion + preset library + project save/open +
  progress/cancellation + G-code verification (30), GPUI input, shortcuts, selection,
  gizmo drag, body drag, edit keys, import placement, numeric fields, off-plate
  handling, slice panel, dialogs, preset selection, project opening and preview
  state (69).
- Live run on this machine: window opens, renders, resizes, closes cleanly, no
  stderr output and no wgpu validation panic. A 1200x800 capture was checked
  against the camera maths: the cube's top face measured 83x42 px against a
  predicted 84x45 px at 500 mm and 40° field of view. HFW's own `cone.stl`
  fixture loads and replaces the test cube (verified: the cube's colour is absent,
  the cone's lit faces present, bed and grid untouched).
- Stage 5A (headless): HFW's `cone.stl` slices through
  `nextlayer_hfw::slice::slice_document` with the demo preset bundle, the written
  G-code passes HFW's own `verify`, and moving the object 40 mm on the plate moves
  the verified bounding box by 40 mm. The slice suite runs in ~20 s; most of that is
  HFW's wall generation (roughly triangles x layers).
- Stage 4B capture (948x1058 window at +9+13): clear `14,16,19`, grid `51,56,66`,
  major grid `76,84,97`, bed `106,114,127`, selected cone in three lit blue
  shades, and the gizmo overlay as red `227,76,82`, green `87,202,107` and amber
  `183,157,89` lines. Those overlay colours are the proof that the always-on-top
  pipeline runs, because no other element uses them.

## The look

`theme.rs` holds the palette, the metrics and the type scale, taken from the Qt
application's `theme/{Colors,Metrics,Type}.qml` (`DECISIONS.md` D43/D44). It is a GPUI
global: panels call `Theme::current(cx)`, and the header's selector cycles
`System (matugen) → Catppuccin → Nord → Gruvbox → Dracula → Tokyo Night`, saving the
choice to `~/.config/nextlayer-rust/ui.conf`. With matugen (`assets/matugen/`) the
application follows the desktop palette; without it, five schemes are compiled in.

## Open questions

1. GPUI Kit (widgets/docking) does not support GPUI-CE — `DECISIONS.md` D2.
2. Whether this repository gets a remote and first commit.
3. Hyprland tiles the window; a floating rule belongs in `dotfiles`.
4. Rotation/scale gizmo handles. Rotation and scale are edited numerically today;
   the rotate ring and scale boxes are their own stage when moving is settled.
5. **Coordinate frame (needs the owner's decision, Stage 5B).** The viewport's bed
   is 220 mm centred on the origin; HFW's bed comes from the profile and its origin
   is the front-left corner (the demo machine: 0..220). Objects therefore have to be
   moved by the bed centre to be on HFW's bed. Either the application adopts the
   profile's bed frame (recommended: one frame everywhere, bed drawn from the
   profile, matches Orca/PrusaSlicer) or the document keeps a centred frame and the
   adapter applies a documented offset to the whole plate. Doing both silently is
   exactly the second transform the brief forbids.
