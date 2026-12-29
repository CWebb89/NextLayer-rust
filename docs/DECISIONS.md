# Decisions

Each entry: the decision, the evidence it rests on, what was rejected, and what
it costs. Evidence is dated so it can be re-checked.

**How to read this file.** `D<n>` is one numbered decision, in the order they were made; the
numbers are permanent, so `D114` means the same thing in every document that cites it. A
decision that changes gets a **new** number that says what it supersedes — an old entry is never
rewritten, because the reason for the old answer is usually the reason the new one is shaped the
way it is. `docs/INDEX.md` lists every `D` with its line number, so the way in is always
`grep -n 'D114' docs/INDEX.md` then `sed -n 'START,ENDp'` — never reading this file whole.

The `D` prefix is only used here. `F-nn` are findings, `OD-n` owner decisions still open,
`WP-nn` work packages, `HR-n` requests to the engine (`docs/HFW-REQUESTS.md`), `B-n` bugs.

## D1 — UI framework: GPUI-CE 0.3.0 (accepted, 2026-12-05)

Use the community fork published as `gpui-ce` (imported as `gpui`) plus
`gpui_ce_platform`.

Evidence (primary sources, 2026-12-05):

- crates.io: `gpui-ce` 0.3.0, Apache-2.0, published 2026-10-20,
  `rust-version = 1.95`; repo `github.com/gpui-ce/gpui-ce`, not archived,
  last push 2026-12-03.
- `docs/platforms.md` in the crate: Linux = Wayland or X11, **wgpu over Vulkan
  or OpenGL**, Swash glyph rasterization.
- Dependency graph: `gpui_ce_platform` → `gpui_ce_linux` → optional
  `gpui_ce_wgpu` (wgpu ^29.0.3).
- Local toolchain 1.100.1 ≥ 1.95; Arch has wayland 1.26, xkbcommon 1.13, x11,
  xcb, fontconfig, Mesa 26.3 with `vulkan-intel` on this Intel CometLake GPU.
- `cargo check` + `cargo build` + running the binary worked here (see D5).

Rejected: egui/Slint/Tauri (owner excluded them); Zed's own `gpui`/`gpui-pre`
(see D2 — no custom-GPU path, blade renderer).

Cost: young project (first published 2025-12), small API churn risk, one
maintainer group. Mitigation: versions are pinned in `Cargo.toml`, and the
application code only touches GPUI at the widget/shell edge.

**Zed ancestry, stated accurately:** GPUI originated in Zed and GPUI-CE is a
fork of it. There is Zed code lineage. A standalone app needs no Zed editor, Zed
account or Zed runtime, but a "zero Zed lineage" requirement would not be met by
GPUI-CE.

## D2 — GPUI Kit is *not* compatible with GPUI-CE 0.3.0 (blocker, needs owner decision)

The brief pairs GPUI-CE with GPUI Kit (`gpui-component`). Current releases do
not support that pairing. Evidence from crates.io dependency metadata:

| GPUI Kit | depends on | renderer on Linux |
| --- | --- | --- |
| `gpui-component` 0.12.0 / 0.11.0 / 0.10.0 (also aggregate crate `gpui-kit` 0.12.0) | `gpui-base` + **`gpui-pre` 0.3.1x** (Zed's published gpui) or **`gpui-fast`** (longbridge fork) | blade → Vulkan (not wgpu) |
| `gpui-component` 0.5.0 / 0.4.0 | `gpui` 0.2.2 (Zed's gpui) | blade → Vulkan (not wgpu) |
| none | `gpui-ce` | — |

Cargo treats `gpui-ce` and `gpui-pre` as different crates, so "both" would mean
two frameworks and two windows-worth of state in one process. GPUI Kit's
`gpui-pre` stack has no `WgpuContextHandle`/device sharing, so a wgpu viewport
would have to be rendered offscreen and copied through CPU memory each frame —
not acceptable for a slicer preview.

Consequences:

- Stage 2's viewport is only proven on GPUI-CE, so that is the base chosen.
- Widgets/docking: build the handful we need on GPUI-CE for now; re-evaluate
  GPUI Kit if it gains a GPUI-CE backend (`gpui-base` is already an abstraction
  layer, so this is plausible but not promised).
- **The owner should confirm this split**, because it means "GPUI-CE + GPUI Kit"
  becomes "GPUI-CE now, Kit later if it catches up".

## D3 — wgpu is pinned to 29.x (confirmed in Stage 2)

`gpui_ce_wgpu` 0.3.0 depends on `wgpu ^29.0.3`; latest wgpu on crates.io is
31.0.1. A different wgpu major cannot share the `wgpu::Device`. Cargo resolved
both requirements to 29.0.4, and `Arc<wgpu::Texture>` from `WgpuRenderTarget`
type-checks as the `SurfaceSource::Texture` GPUI paints — so the sharing works
with no conversion layer. Upgrade wgpu only when GPUI-CE moves.

## D4 — Viewport integration: GPUI's device + offscreen texture (built and verified)

Verified by building it: the cube, bed, grid and axes render on this machine's
Intel UHD (Vulkan) inside the GPUI window, with zero stderr output and no wgpu
validation panic. The API used, from `gpui_ce_wgpu` 0.3.0:

- `WgpuContextHandle::from_window(&Window) -> Option<Self>` (Linux: no feature flag)
- `.device()`, `.queue()`, `.texture_format()`, `.adapter_info()`, `.device_lost()`,
  `.is_same_device()`
- `WgpuRenderTarget::new(&ctx, Size<DevicePixels>)`, `.resize()`, `.view()`,
  `.texture()`, `.size()`, `.format()`
- `gpui::Window::paint_surface(bounds, SurfaceSource::Texture { texture, size })`

Chosen path (also documented in GPUI-CE's own example
`crates/gpui_wgpu/examples/custom_gpu.rs`):

1. `WgpuContextHandle::from_window(window)` — borrow GPUI's device/queue.
2. `WgpuRenderTarget::new(context, size)` — our own colour texture, at
   `viewport_size * scale_factor`.
3. Render the scene into it; hand `target.surface()` to GPUI as a child element.
4. Recreate target on size change, drop derived resources on device loss.

Rejected: owning a second `wgpu::Instance` and surface (two devices, two Vulkan
contexts, no compositing path inside GPUI); CPU readback into a `RenderImage`
(slow, no depth buffer sharing, defeats the point).

Cost: everything we draw lives in an offscreen pass, so GPUI's own clipping,
blending and HiDPI scaling apply to the composited texture only. That is the
same trade-off Zed's own editor viewport makes.

Notes from the build:

- We use a `canvas(prepaint, paint)` element rather than the `Surface` child
  element, because prepaint is where the final bounds are known and the render
  target must be sized to them.
- The target is sized `bounds * scale_factor`, clamped to at least 1 pixel: GPUI
  can ask for a 0-pixel panel while one is collapsing, and wgpu rejects a
  zero-sized attachment.
- Device loss and context replacement drop the pipelines and target rather than
  trying to reuse them.
- glam 0.34 moved `look_at_rh`/`perspective_rh` into modules:
  `glam::camera::rh::view::look_at_mat4` and
  `glam::camera::rh::proj::directx::perspective` (directx = clip depth 0..1, Y up,
  which is what wgpu expects).
- wgpu 29 made `depth_write_enabled` and `depth_compare` `Option<...>`.

## D5 — Stage 1 gate result (2026-12-05)

Commands, from `~/dev/NextLayer-rust`:

```
systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo check --workspace   # ok, 5m36s
systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo build -p nextlayer-desktop  # ok, 8m37s
./target/debug/nextlayer-desktop
```

Observed: window titled `NextLayer-Rust` mapped after ~4 s; layout verified from
a screenshot histogram (background `#14161a`, panels `#1b1e24`, border
`#2b2f38`, accent text pixels present); resizing to 900x600 reflows (fixed
240 px side panels, viewport absorbs the rest); closing the window ends the
process (`QuitMode::LastWindowClosed`); no output on stderr.

Known gap: until the app id was set, the window's Wayland app id was empty and
Hyprland ignored the requested 1280x800 centred size. `WindowOptions::app_id`
is now `nextlayer-rust` (verified: `hyprctl clients` reports `class=
"nextlayer-rust"`). Hyprland still tiles the window because no floating rule
exists for that class; adding one is a `dotfiles`/Hyprland change, not an
application change, so it is left to the owner.

## D6 — HFW is a dependency, never a copied fork

`~/dev/HFW` (version 0.8.0, `unsafe_code = "forbid"`) is consumed as a Cargo
dependency — a path while developing, a pinned git revision since the first commit
(D31). No HFW source is copied here (only test *data*, D31), and no HFW change is
made until an existing public API is proven insufficient — in which case the
smallest addition is proposed in the HFW repo, not patched around here.

## D7 — Ownership split for the document model

`hfw_plate::Plate` (objects, volumes, placements, per-object settings, plate
metadata, project read/write) is the intended canonical model; NextLayer-Rust
holds UI/workspace state only. Revisit if the application needs a document
concept HFW's plate cannot express — with a written mapping, never a second
transform for display.

## D8 — The projection keeps the bed horizontally framed

In a tiled, narrow window (this machine put the app in a 948x1022 slot) a fixed
vertical field of view crops the 220 mm bed. Measured before the fix: the bed
edges were outside the viewport. So `Camera::vertical_fov` widens the vertical
angle whenever the viewport is narrower than 1:1, keeping the *horizontal*
framing constant.

Rejected: auto-fitting the camera to the bed on every resize (fights the user's
zoom) and locking the vertical angle (crops the bed). Tests assert the four bed
corners stay on screen at aspects 0.3, 0.49, 1.0, 1.78 and 2.4.

## D9 — Viewport input is tested through GPUI's headless harness

No pointer-injection tool exists on this machine (`ydotool`, `wtype`, `xdotool`
are not installed), so a scripted real middle-drag is not possible. Instead
`apps/nextlayer-desktop` has `gpui` as a dev-dependency with `test-support` and
five tests that open a headless window, paint one frame (so the canvas has a
hitbox), and dispatch real `MouseDownEvent`/`MouseMoveEvent`/`MouseUpEvent`/
`ScrollWheelEvent` through GPUI's own dispatch path.

That covers the wiring (hitbox, listeners, entity updates, `cx.notify`) but not
the GPU: a headless window has no wgpu context, so `draw()` returns `None` there.
GPU correctness is verified by running the binary and checking the screenshot's
pixels (see D10).

## D10 — How a GPU frame is verified without vision

The default session model cannot see images, so a capture is checked
numerically: crop the window from a `shot full` screenshot, histogram the
viewport region, and look for the exact expected colours.

| Element | Expected RGB | Where it comes from |
| --- | --- | --- |
| clear colour | `14,16,19` | clear value 0.055/0.063/0.075 |
| grid | `51,56,66` | `GRID_COLOR` (unlit line shader passes it through) |
| major grid | `76,84,97` | `GRID_MAJOR_COLOR` |
| bed outline | `106,114,127` | `BED_COLOR` |
| cube | three faces, e.g. `216,149,63` / `150,103,44` / `93,65,27` | `CUBE_COLOR` times three different light terms |
| axes | `217,64,64` / `76,191,89` / `76,127,242` | axis colours |

Three distinct cube shades plus a working depth buffer is the evidence that
geometry, normals, lighting and depth are all correct. A mis-wound cube, a
missing light or a broken depth test all show up as missing or identical shades.

## D11 — Named views are angles plus a derived up vector

`ViewPreset` stores yaw/pitch pairs in degrees; the camera derives its up vector
from the pitch (world Z normally, +Y at a top view, -Y at a bottom view).

Rejected: clamping the top view to 89.9° so world Z stays usable. It looks almost
right, but "almost axis-aligned" is wrong for measuring, and it would put the
plate 0.1° off in every top-view screenshot.

A drag clamps pitch to ±89.9°, so orbiting away from a vertical preset leaves the
singular zone immediately and the up vector returns to Z. Tested: presets put the
expected axes on screen for all seven views, and dragging out of a top view
restores the normal up vector.

## D12 — Orthographic matches the perspective framing

The orthographic box is sized from the current distance and field of view
(`half_height = distance * tan(fov / 2)`), so switching projection keeps the scene
the same size and only removes depth scaling. Rejected: a fixed orthographic size
(the view jumps on toggle) and a separate zoom for the two modes (two states to
keep in sync).

Near/far stay 1 mm / 10 000 mm in both modes. Orthographic depth is linear, so
precision is not a concern, and the same planes mean the same clipping rules.

## D13 — Screen/world conversion landed with Stage 3, not Stage 4

`Camera::pixel_ray` and `Camera::world_to_screen` are needed for Stage 4 picking,
but they are pure maths and testable now, so they were written and tested with the
other camera work: centre pixel → view direction, corner pixel misses the target,
round-trip world → screen → ray misses by less than 0.05 mm, points behind the
camera return `None`. Stage 4 only has to intersect the ray with a mesh.

## D14 — Two layout lessons from Stage 3 live testing

1. `size_full()` on a child of a flex row means "100 % of the row", not "what is
   left". The viewport therefore lives inside a `flex_1()` wrapper in
   `shell.rs`. Symptom when it is missing: the canvas is wider than the panel and
   the scene is drawn at the wrong aspect ratio before being clipped.
2. GPUI can render one or two frames at a transient window size while the
   compositor finishes a resize (observed: a 1904x1024 frame for a 948x1022
   window). It self-corrects, but it makes an immediate screenshot misleading —
   wait ~2 s before capturing, or a numeric pixel check will be measuring the
   wrong rectangle.

## D15 — HFW is consumed now, as a path dependency

Stage 4 depends on `hfw-mesh` only. Checked 2026-12-05: HFW is at 0.8.0 on
`master`, clean, with its own gate ("86 sections, all passing",
`fish scripts/test-hfw.fish`) and 309/372 settings coverage. Nothing had to be
built or changed first; a throwaway crate loaded a real STL through it in 222 µs
and `cargo` cached the compile in seconds.

Neither HFW nor the old NextLayer is a prerequisite in the "must be finished"
sense:

- HFW needs to be *good at slicing* by Stage 5, and it already is for one
  extruder/material. Stage 4 needs only its mesh importer.
- NextLayer is a behaviour reference for Stage 7/8. It already slices with HFW,
  which is useful evidence that HFW's API is honest.

What this cost: a path dependency is **not portable** — `~/dev/HFW` had to exist on
any machine that built the repository, and `Cargo.lock` alone did not pin the
engine. **Resolved before the first commit** (D31) by pinning HFW by revision.
The form that was planned:

```toml
hfw-mesh = { git = "https://github.com/CWebb89/HFW", rev = "<commit>" }
```

That change was made in `crates/nextlayer-hfw/Cargo.toml` (five crates, one rev)
and verified by cloning the public repository into an empty directory and running
the full suite there.

## D16 — Models are flat-shaded at load time

`nextlayer-hfw` expands an indexed HFW mesh into three vertices per triangle with
one face normal, instead of keeping the index buffer and averaging vertex
normals.

Rejected: smooth normals — they round the corners of a cube, which is wrong for a
slicer (walls and flats are the geometry that matters). Smooth shading belongs
behind a crease angle later, if at all.

Cost: three times the vertex memory of an indexed upload (a 100k-triangle model
is ~10 MB of GPU buffer instead of ~4 MB). Acceptable until a real print-sized
model says otherwise; the fix is angle-based normals, not a redesign.

## D17 — Units cross exactly once, in the adapter

HFW stores coordinates as `i64` nanometres (`Coord`, 1 mm = 1 000 000). The
renderer works in `f32` millimetres. The conversion happens only in
`nextlayer-hfw` (`Point3::to_mm()`), and a test asserts a 20 mm cube measures
20.0 mm rather than 20 000 000.

Rejected: keeping nanometres in the renderer (f32 cannot represent 20 000 000 mm
precisely, and every shader constant would need rescaling).

## D18 — Picking is a CPU ray against triangles, not an AABB

`Camera::pixel_ray` builds a world-space ray; `raycast_triangles` runs
Möller–Trumbore over the model's triangles and returns the nearest hit; both faces
count, because imported meshes are not always wound consistently and a slicer must
select a part from either side.

Rejected: a bounding-box test (selects a model when you click the empty corner of
its box — wrong on a diagonally placed part), and GPU ID picking (more moving
parts than the problem needs at this size).

Cost: O(triangles) per click on the CPU, single-threaded. A 100k-triangle model is
about a millisecond; a BVH is the fix if a real model makes it visible.

## D19 — Selection is a colour, not a second pass

The selected model is re-uploaded with a highlight colour. No outline pass, no
silhouette shader.

Cost: selecting re-uploads the mesh buffer (a few MB, once per click). Rejected
for now because an outline needs a second pipeline, a widened mesh and depth
tricks — worth it when the visual is judged, not when selection first works.

## D20 — One `Placement` per object, owned by `nextlayer-core`

`nextlayer-core::Placement { translation_mm, rotation_deg, scale }` is the only
transform in the application. The renderer multiplies the mesh by
`Placement::matrix()`, picking transforms triangles by the same matrix, the panel
edits its components, and Stage 5 will convert it to HFW's `Plate::set_placement`.

Rotation order is explicit and tested: scale first, then rotation about world X,
then Y, then Z, then the translation (right-to-left matrix product
`T * Rz * Ry * Rx * S`). Rejected: glam's `EulerRot` enum as the public
convention — it hides the order behind a three-letter name, and the order is
exactly the thing a user notices when two rotation fields are non-zero.

Cost: `nextlayer-core` depends on `nextlayer-hfw` for the mesh type. Accepted
because "a loaded model" must have one definition; the adapter stays the only
crate that touches HFW's API.

## D21 — Undo stores both sides of every edit

`Command::{SetPlacement, Add, Delete}` carries `before`/`after` (or the object and
its index). `Document` keeps the live objects, the selection, an undo stack and a
redo stack; only `Document` mutates objects, so a change without an undo entry is
impossible by construction.

Consequences that matter:

- A drag moves a **preview** outside the document and commits once on release, so
  one drag is one undo step, not one per mouse move (test:
  `a_gizmo_drag_moves_the_object_and_records_one_undo_step`).
- `set_placement` refuses invalid placements (zero scale, NaN) and records nothing
  when the value did not change.
- A new command clears the redo branch; undo/redo over a five-command sequence is
  tested to return exactly the initial and final documents.
- Deleting the selection clears the selection; undoing the delete restores the
  object at its old index.

## D22 — The gizmo is screen-sized and picked in screen space

`Gizmo::screen_sized(camera, origin, viewport_height, aspect)` sets the handle
length to `camera.world_per_px(..) * 80`, so the gizmo is about the same size on
screen at any zoom. Picking projects the handles and measures distance from the
pointer: 9 px from a line for axes, inside the projected quad for planes.

Rejected: a fixed world-space radius (a speck when zoomed out, swallowing the
model when zoomed in) and GPU ID picking (more moving parts than a three-handle
problem needs).

Plane handles whose normal points away from the eye by more than ~81° are neither
drawn nor picked: seen edge-on a quad is a one-pixel line that steals clicks from
the axis behind it.

The gizmo hangs at the **centre of the object's bounds**, not at the model's own
origin: many STLs have their origin in a corner, and an origin-anchored gizmo
would float off the object.

Translate only, for now. Rotation and scale are typed this stage; a rotate ring
needs its own angle-drag maths and is better judged once moving is settled.

## D23 — The gizmo is drawn by an always-on-top line pipeline

`nextlayer-render` has a third pipeline: the same line shader and vertex layout,
but `depth_compare: Always` and `depth_write_enabled: false`, fed from
`Scene::overlay`. The gizmo sits inside the object it moves; a depth-tested gizmo
is invisible exactly when it is needed.

Cost: one more pipeline and one more buffer. Rejected: offsetting the handles
along the view direction (a magic number that breaks at grazing angles) and
drawing the gizmo as a second render pass (a second pass clears or reloads the
depth buffer for no benefit).

## D24 — Snapping: 1 mm, Alt to disable, arrows to nudge

Gizmo drags snap the **movement** (not the absolute position) to 1 mm. Holding
Alt during the drag disables snapping. Arrow keys nudge the selection 1 mm in X/Y,
PageUp/PageDown in Z. `snap(0.0)` and `snap(NaN)` mean "no snapping", so the same
code path serves both.

Rejected for now: a snapping UI setting and modifier combos for 0.1/10 mm. One
predictable step beats a matrix of shortcuts; the setting belongs with the
settings panel in a later stage.

## D25 — Numeric fields are hand-rolled, because GPUI-CE has no text input

Checked in `gpui-ce` 0.3.0: keystrokes, IME plumbing and `TextInputConfiguration`
exist as platform machinery, but there is no `TextInput` element and no editable
text buffer. Stage 4B therefore has a small one in `transform_panel.rs`: click a
value, digits/dot/minus are appended, Backspace deletes, Enter commits, Escape
cancels, `−`/`+` step the value.

Deliberate limits: one number per field (a second dot or minus is ignored), no
caret movement, no selection, no clipboard. Enough for "type 42.5" without
pretending to be a text editor.

The character source is `Keystroke::key_char` when the platform supplies it, with
a single printable key name as fallback — GPUI's test harness sends keys without
`key_char`, and a field that cannot be typed into in a test is a field whose
typing path is untested.

## D26 — Duplicate offsets the copy by 10 mm and names it "… copy"

`Document::duplicate` copies mesh and placement, gives the copy a fresh id, moves
it `DUPLICATE_OFFSET_MM = 10` mm along X and names it `<original> copy`, then
selects it. It is recorded as one `Add` command.

Rejected: placing the copy exactly on top (invisible result, and the click picks
whichever happens to be first) and auto-arranging copies on the bed (a packing
problem, not a duplicate command).

## D27 — The model body itself is draggable (bed-plane move)

Pressing on an object's body and dragging slides it across the bed, exactly the
move behaviour of Orca and PrusaSlicer. Priority on a left press: gizmo handle
first (it is drawn on top and is the precise tool), then the body. Pressing a body
also selects that object immediately, so what is moving is visible; a press that
never moves commits nothing.

The drag plane is the **horizontal plane through the object's own base**
(`z = translation.z`), not `z = 0`: a lifted model still follows the pointer
exactly, and a model on the bed gets the bed plane for free. Only X and Y are
taken from the plane hit; Z is untouched, so a careless drag can never leave a
model floating (lifting stays on the Z handle, the panel, or PageUp/PageDown).

`FreeDrag::begin` returns `None` when the press ray is parallel to the plane (a
perfectly horizontal view, i.e. the horizon of a flat side view), where sliding
has no defined answer; such a press degrades to selection only.

Rejected: constraining the body drag to the bed outline (the document does not
know the bed size yet — that belongs with settings validation in a later stage),
and a separate "move tool" mode (Orca has one, but with a single tool available a
mode switch is one more state to explain; when rotate/scale tools exist, the
gizmo mode selector arrives with them).

## D28 — The mesh type lives in the document crate, not the adapter

`ModelMesh` moved from `nextlayer-hfw` to `nextlayer-core`. Import produces it, the
document stores it, the renderer draws it, and the adapter converts it back into
HFW's indexed nanometre mesh when a slice needs a plate.

Why the move: slicing needs the *document* (objects plus placements) to build an
HFW plate, and `Placement` is `nextlayer-core`'s type. If the adapter depended on
the document while the document depended on the adapter for `ModelMesh`, Cargo
would see a cycle. Moving the mesh out breaks it and leaves `nextlayer-core` with
one dependency (`glam`), which also makes its 21 tests run instantly.

Dependency direction is now: `desktop → {core, viewport, render, hfw}`,
`hfw → core`, `core → glam`. The brief's suggested `core → hfw` arrow is not
possible with a document-level slice API, and it is the API that matters.

## D29 — Stage 5A slicing: profile, plate, writer, verifier

`nextlayer_hfw::slice` has four public pieces: `Profile::from_bundle`,
`plate_from_document`, `slice_document` and `SliceResult` (layers, G-code text,
HFW's `VerifyReport`, filament, time, elapsed ms).

Deliberate choices:

- **Three HFW crates, one adapter.** `hfw-config` resolves presets,
  `hfw-plate`/`hfw-engine` plan, `hfw-gcode` writes and verifies. No geometry,
  infill or G-code logic is written here; that is the engine's job.
- **`Settings::apply_printer` is the only bridge from profile to plan.** It is the
  reader HFW's own CLI and C ABI use, so a key that reaches one front end reaches
  this one.
- **`keep_position = true` when writing.** HFW's default recentres the print on the
  bed. On a plate that is wrong twice over: several objects would collapse onto one
  another, and moving one object would not change the G-code. With
  `keep_position`, an off-bed object is an `OutsideBedShape` error — loud, which is
  what the brief asks for.
- **Verification is part of the result, not a separate step.** `slice_document`
  returns HFW's `VerifyReport` next to the text; `SliceResult::is_verified()` is
  what the interface will show. A writer that returns Ok is not evidence.
- **The placement reaches HFW as a field copy.** Both documents document the same
  order (`T * Rz * Ry * Rx * S`), and
  `the_placement_and_hfws_transform_are_the_same_matrix` compares the two 4x4
  matrices entry by entry, so the claim cannot drift silently.

Cost: slicing a 20 mm cone at 0.20 mm takes ~20 s of CPU in HFW. That is why the
UI wiring (Stage 5B) must run it off the UI thread with progress and cancellation,
and why the tests slice squashed models.

## D30 — The bed frame is the printer's frame, everywhere

Adopted after Stage 5A exposed the mismatch: the viewport drew a bed centred on
`(0, 0)` while HFW's bed comes from the profile with its origin at the front-left
corner, so an object in the middle of the screen was off the plate as far as the
engine was concerned.

Now: `nextlayer_core::Bed { width_mm, depth_mm }`, origin at the front-left corner,
default 220 x 220 (this machine's profile). `Document` carries it,
`Camera::isometric_over_bed` looks at its middle, `Scene::stage(width, depth)`
draws it, the axes start at its corner, and the grid covers `0..width` by
`0..depth`. The document's `set_bed` is printer state, not an undoable edit.

Rejected: keeping a centred display frame and offsetting the plate in the adapter
(one more transform between "what you see" and "what slices", and two frames to
get wrong), and keeping the bed out of the document (the viewport would need the
profile, which is the shell's job in Stage 5B).

Cost: every coordinate in the tests moved by the bed centre, and the default camera
target is no longer the world origin. That is a one-time cost; the alternative is a
permanent one.

## D31 — HFW pinned by revision, fixtures copied in

Before the first commit, `crates/nextlayer-hfw` switched from path dependencies to
HFW pinned at
`rev = 5502f460682cc33f7c560e0c44f5fa3eb4052a45`
(`https://github.com/CWebb89/HFW`, MIT OR Apache-2.0). A path dependency would have
made the repository buildable only on this machine — the D15 risk, now retired.

The slicing tests also need a model and a preset bundle, so `fixtures/` holds copies
of HFW's `cone.stl`, `cube_20mm_binary.stl` and the three `demo` presets, with a
README naming their origin and licence. They are data, not code: no HFW source is
vendored, and the copies keep the gate runnable on a clone.

Cost: two places to update if HFW's fixtures change deliberately, and a rev bump is
a deliberate act (`cargo update` plus the full gate) rather than automatic.

## D32 — The Slice button: a thread, a snapshot, and a verifier's verdict

`SlicePanel` owns the interaction. `start` clones the document, records
`Document::revision()`, and spawns `std::thread::Builder::new().name("nextlayer-slice")`
running `slice_document_with_progress`. The result comes back on an `mpsc` channel;
a foreground task ticks every 120 ms, polls it and repaints.

Why a plain thread rather than `background_executor().spawn`: the work is CPU with
no async I/O, it must not be able to starve the foreground executor, and a channel
means the UI never holds a reference to anything the thread owns.

Why the revision: a result describes a snapshot. `is_stale(cx)` compares the
document's revision *now* with the one the job started from, so moving an object
after a slice marks the file stale immediately (not only when the edit happened
mid-job). The status bar says "stale: the plate changed since this slice".

Cancellation is honest about its granularity: HFW calls the progress callback once
per object, so a cancel lands **between objects**. With one object on the plate the
button cannot interrupt the planning it is watching; it stops the job before G-code
is written (HFW returns `Cancelled`, no partial file). Finer cancellation needs a
hook inside HFW's planner — a change to that repository, not something to fake here.
Tested both ways: HFW-level (`cancelling_stops_the_job_and_returns_no_gcode`) and
panel-level (`cancelling_never_leaves_the_panel_stuck`).

Saving: `Save G-code` writes `$XDG_DOWNLOAD_DIR/<stem>.gcode`, else
the XDG download folder, and shows the path. No file dialog yet (that is a platform picker and
belongs with project files, Stage 7); the write is a pure function of the verified
text, which is why the test compares the file byte-for-byte with the result.

The profile is the bundle shipped under `fixtures/bundle`, resolved at startup
(`NEXTLAYER_BUNDLE` overrides the directory). Real profile selection needs the
settings UI; the panel shows which profile a slice used, and the result carries its
numbers, so a file can still be explained after the fact.

## D33 — The axes are drawn 0.05 mm above the bed

With the bed frame adopted (D30) the axes start at the plate's origin corner, which
is exactly where the bed outline's two edges meet and where the X/Y axes run. At the
same depth the outline wins the depth test and the axes disappear: the pixels showed
the bed, the grid and the model, and not one axis vertex, while the geometry was
provably right.

`AXIS_LIFT_MM = 0.05` lifts them clear. Invisible at bed scale, and a test asserts
every axis vertex is above the bed plane, so the fix cannot be undone by a tidy-up
that "removes a magic number".

Cost: the axes are no longer coplanar with the plate, which matters if something
later does exact plane maths on them. Nothing does.

## D34 — The preview is built from the plan, not from HFW's C preview buffer

HFW has a renderer-shaped preview: a flat buffer, 32 bytes per move, endpoints in mm,
bead width per end in µm, role index and a layer table
(`crates/capi/src/preview.rs`, documented in HFW's `docs/PREVIEW-RENDERER.md`). It is
published through `hfw-capi` only, and this application does not touch the C ABI.

Stage 6 therefore converts HFW's **planned job** (`hfw_engine::Job` → `PlannedLayer`
→ `Path { pts, width, kind, closed }`) into our own
`nextlayer_core::Toolpath`:

- one bead per segment, per-vertex widths kept, closed paths closing the loop;
- the role comes from `hfw_gcode::feature_of(kind)` — the function the writer itself
  uses to label a bead, so a colour and a `;TYPE:` comment cannot disagree;
- the layer table keeps `print_z`, `first_move` and `move_count`, which is what a
  layer range needs.

Why not the C buffer: using it would mean linking `hfw-capi` (forbidden by the brief
and by `nextlayer-hfw`'s own rule) or asking HFW for a moved module. Neither is
needed: the buffer is a flattening of the job we already hold, and the classification
we need is a public function. If a future preview needs data the plan does not carry
(travel, seams, speed ramps), the honest move is to propose the smallest Rust API
addition in HFW — not to reach through the C ABI.

Rejected: drawing a bead as a line. HFW plans *variable* width, and a line throws away
the difference between a 0.4 mm wall and a 0.8 mm gap fill.

What is drawn: the bead's **top face** as a ribbon (two triangles), at its layer's
print Z. Its vertical sides are not drawn — at a slicer's viewing angles the top face
is what reads as a printed layer, and it halves the geometry. Devanning a bead into a
box is a later visual improvement, not a correctness fix.

Colours live in the renderer (`role_color`), not in the engine: HFW says *what* a bead
is, the application decides what that looks like. The palette puts outer walls first,
then inner walls, then skin, then infill, and desaturates scaffolding.

Layer range: `[` and `]` move it and the default is every layer. A whole print as
ribbons is a solid block, so the range is how a user sees inside — the same idea as
PrusaSlicer's layer slider, without the slider widget yet.

Cost: the preview is rebuilt on every slice (no incremental update), and a large print
(500k beads) becomes 3M vertices — fine for wgpu, but the scene is re-uploaded when
the layer range changes. The fix, if it ever matters, is a vertex buffer per layer
range or an index range, not a new design.

## D35 — The profile comes from a bundle, and the plate follows it

`nextlayer_hfw::slice::PresetLibrary` wraps `hfw_config::Bundle`: it lists the
machines, processes and filaments the bundle holds (`Bundle::names`) and resolves one
of each into a `Profile` (`Bundle::load`). The slice panel starts on the demo preset if
the bundle has it, else on the first name in each list, and three `‹ name ›` rows
cycle the lists.

Two behaviours matter more than the widget:

- **The plate follows the profile.** `Profile::bed_mm()` reads `bed_x`/`bed_y` from
  the resolved `PrinterConfig`, and the panel pushes it into
  `Document::set_bed`. This closes the loop D30 opened: before this, nothing set the
  document's bed from a profile, so the drawn plate and the sliced plate agreed only
  by both being 220 mm. A test changes the machine to `Demo Orca 350` and asserts the
  document's plate becomes 350 x 350.
- **A profile whose frame cannot be drawn is refused, not approximated.**
  `origin_center` (a bed whose origin is its middle) is a legal profile and an
  illegal plate for this viewport, so `bed_mm()` returns an error naming the machine
  and the panel shows it instead of drawing the wrong frame.

Changing a preset also clears the preview (it belongs to the previous plan and plate)
and, because `Document::set_bed` bumps the revision, turns a finished slice stale.

Rejected for now: dropdowns and a search box. A bundle has two or three names; cycling
is honest, keyboard-free and testable. A real settings UI (Stage 7B) replaces it, and
`PresetLibrary` is the surface it will use.

Cost: the shipped bundle is still the demo one — the panel now *can* choose, but the
names come from whatever `NEXTLAYER_BUNDLE` (or the checked-in `fixtures/bundle`)
holds. Pointing it at a real preset library is a run-time matter, not a code change.

## D36 — Projects use HFW's 3MF project file, and `.3mf` is sniffed twice

Saving builds a plate from the document with the same `plate_from_document` the
slicer uses, then calls `Plate::save_project`. Opening calls `Plate::open_project`
and maps each object back to a name, a flat-shaded millimetre mesh and a
`Placement`. HFW stores geometry in the object's own frame with the placement beside
it, which is exactly this application's model — a reopened file keeps the transform a
panel edits instead of coming back already rotated with a zero transform.

Two details worth stating:

- **`.3mf` is two things.** A project is a 3MF archive, and so is a plain 3MF mesh.
  `model::open` tries the project reader first for a `.3mf`, and falls back to the mesh
  importer if that fails, so one command line opens either. A test loads a project
  fixture and another loads a 3MF mesh to prove both paths.
- **Opening does not resurrect the profile.** The printer/process/filament selection is
  the application's, not the file's: `open_project` takes the settings the panel
  currently holds. HFW's file carries the plate's settings block, which is why the call
  wants settings as a layer rather than inventing them. Making the file own its profile
  is the settings UI's job (7C), not a guess here.

An empty plate is refused when saving: a project file with nothing in it is a file the
user opens expecting their work. There is still **no file dialog** — `Save project`
writes `<download dir>/<stem>.3mf` and shows the path, and
opening is a command-line argument. That is the smallest honest step; a platform picker
is its own piece of work, not something to half-do with a guessed path.

Cost: object ids are reassigned on open (they are the document's, not the file's), so
nothing outside one session can refer to an id. Selection is restored to the first
object rather than to what was selected when saving — HFW's project format does not
carry a selection, and inventing one would be the application writing state it cannot
read back for other tools.

## D37 — The plate has a usable strip, and an off-plate part says so before slicing

Found by using the application: a part dragged past the edge looked fine, and half a
minute later HFW refused the file —

> part plus skirt is 27.6 x 27.6 mm and does not sit inside the bed outline:
> 0x0,220x0,220x220,0x220 (2 mm safety margin)

The size was fine; the *position* was not. The writer will not let a plate whose skirt
leaves the outline, and it wants a 2 mm strip on top of the skirt. So "on the plate"
means something narrower than the outline, and the application has to know it.

Three changes, one idea:

- **`Bed::margin_mm`.** The plate carries the width of its unusable strip, and
  `Bed::usable()` is the rectangle printing may use. `Profile::plate_margin_mm()`
  computes it from the profile (skirt or brim width + HFW's 2 mm), and the panel puts it
  on the bed when it resolves a profile. The drawn outline keeps its real size; only
  the rule for what fits moves inwards.
- **A part off the plate is visible immediately.** `Document::objects_off_bed()` uses
  the usable rectangle; the viewport draws those objects in a warning red and the status
  line says `2 objects off the plate — press B`. `B` calls `Document::place_all_on_bed`,
  which slides each one just far enough to fit (one undoable command per object).
- **The slice refuses early, in one line.** `SlicePanel::start` checks the plate before
  spawning anything and answers
  `2 objects stand off the plate — press B in the viewport to put them on the bed`
  instead of a 30-second engine failure. When the engine does fail, its text appears
  once in full; the status bar shows only its first line.

Rejected: clamping the drag so a part cannot leave the plate. Slicers let you put a part
where you like — sometimes deliberately half off while you think — and a hard stop that
fights the mouse is worse than a red highlight plus a key that fixes it. Also rejected:
auto-placing everything back on every edit, which would undo the user's placement.

Cost: the margin is HFW's rule mirrored in our adapter (HFW keeps `skirt_margin`
private); if the writer's rule changes, this constant drifts. It is one function with a
comment saying so, and the slice still has the final word.

## D38 — Beads are solids, and the layer range is a height

The preview shipped with beads as flat top faces (D34's "halves the geometry"
shortcut). Using it made the cost obvious: from the side a stack of top faces is a
Venetian blind, and you look straight through a wall into the infill behind it.

`push_toolpath` now builds a box without end caps per bead — top face plus the two
long sides, from the layer's `bottom_z` up to its `print_z`. `ToolpathLayer` carries
both heights (HFW's `PlannedLayer` has them, so the adapter was throwing one away).
One normal per face, so the lit side and the shaded side read as a wall, which is what
makes a stack look like a print instead of a sparkle.

Cost: 18 vertices per bead instead of 6. A two-cube plate at 0.2 mm (8.5k beads) is
153k vertices, ~5.5 MB, uploaded when the layer range changes. The alternative — a
geometry shader or instanced quads — is a bigger change for a smaller win at these
sizes.

The same change fixed a **layer-range bug** found while wiring it: a plate is sliced
object by object, so two 20 mm cubes give a **200-entry** layer table whose heights
climb to 20 mm twice (HFW's own docs count a two-cube plate as 200 layers). Selecting
"the first N entries" therefore showed one cube and hid the other. `visible_moves(n)`
now selects by **height**: everything printed up to the height of the `n`th entry. That
is what a layer slider means, and it is why `[` and `]` now reveal both objects a layer
at a time.

## D39 — Multisampled preview, and joints that reach a hair past their end

Reported from a real slice: "little dots in the model". Two causes, both visible only
in pixels:

- **Aliasing.** A bead is a fraction of a millimetre wide and each one is a box whose
  faces meet at edges far finer than a pixel. At one sample per pixel those edges break
  into speckles that read as holes. The offscreen target is now **4x MSAA**: the scene
  draws into a multisampled colour texture, resolves into the texture GPUI composites,
  and the depth attachment is multisampled to match (`SAMPLE_COUNT` in
  `nextlayer-render`, with a `const` assertion so a tidy-up cannot silently drop it).
- **Hairline cracks at joints.** Beads are butt-jointed — one ends where the next
  begins — so a bend leaves a notch on the outside of the corner, and through it you see
  the wall behind. Each bead now reaches `BEAD_JOINT_OVERLAP_MM = 0.001` mm past each
  end and that much below its layer floor. The overlap is a thousandth of a millimetre:
  far below a pixel, so it closes the crack without producing a visible band, and the
  coplanar faces it creates cannot fight visibly at that size.

Rejected: per-bead end caps (they would make two coplanar faces at every joint, which is
a worse z-fighting problem than the crack), and a second pipeline with back-face culling
(models arrive with inconsistent winding from STL, so culling has to stay off for them).

Verified by building both variants and capturing the same slice with `--slice`; the
remaining judgement is visual, and the person with eyes on it is the owner.

**`--slice` exists because of this.** `nextlayer-desktop --slice model.stl` slices as
soon as the file is open. It is not test scaffolding: a command-line slice is useful on
its own, and it is the only way to see a preview without clicking a button, which is
what a headless capture needs.

## D40 — File dialogs come from the platform, not from a toolkit we link

`Open…` in the header, and both Save buttons in the panel, now use GPUI-CE's
`App::prompt_for_paths` / `prompt_for_new_path`. On Linux that backend speaks to
`org.freedesktop.portal.FileChooser` over D-Bus, so the dialog is the desktop's own
(GTK or Hyprland backend here) and this application adds **no toolkit dependency** to
get one — no GTK, no Qt, no rfd-with-tokio.

The mechanics matter as much as the widget:

- **Asynchronous by construction.** `prompt_for_*` returns a oneshot receiver and the
  answer is awaited in a `cx.spawn_in` foreground task, so the frame loop keeps running
  while the dialog is up. A modal `wait()` on the UI thread would freeze the window.
- **Cancel changes nothing.** `Ok(None)` is not an error and writes no file; a test
  asserts that a cancelled save leaves no path and no message.
- **A missing portal is reported, not hidden.** `Ok(Err(..))` becomes
  "the file dialog is not available: …" in the panel or status bar. The command line
  (`./run.sh model.stl`, `--slice`) keeps working on a machine with no portal, which is
  also how the gate runs headlessly.
- **Paths are the user's.** A save dialog's path is used as given; `ensure_extension`
  appends `.3mf`/`.gcode` only when the chosen name has no extension, and never
  overwrites a different one.

What is tested and what is not, stated plainly: the *wiring* is tested — the panel's
save dialog is answered through GPUI's harness (`simulate_new_path_selection`) and the
file on disk is then reopened, and a cancelled dialog is asserted to write nothing. The
**dialog itself** (its window, its buttons) is the portal's, and verifying it needs a
human and a desktop session; the assistant cannot click on this machine.

Deliberately not done yet: `Ctrl+O` / `Ctrl+S` shortcuts (the viewport owns the keyboard
and routing an app-level action to the shell needs a keymap action rather than a key
handler), and a "you have unsaved work" prompt. Both belong with the workspace/titlebar
work, not smuggled into the dialog change.

## D41 — "Blocky compared to Prusa" was the renderer's bead joins, not the engine

Measured on the owner's file (`~/downloads/3DBenchy.stl`, 225,706 triangles, demo
profile) with the diagnostic in `nextlayer-hfw`'s toolpath tests
(`NEXTLAYER_DIAG_MODEL=… cargo test -p nextlayer-hfw diagnose_benchy -- --ignored
--nocapture`):

| what | value |
| --- | --- |
| plan | 240 layers, 77,492 beads, 8 roles |
| bead width | **0.400 mm for every role** (min = median = max) |
| wall loops on a cube | centres at 0.2 / 0.6 / 1.0 mm from the face, i.e. **0.4 mm spacing with 0.4 mm beads — they touch** |
| G-code | 90,452 moves, verified, one warning |

So HFW's plan tiles: it is not the engine leaving stripes, and the profile is not
producing a sparse fill. The gaps in the picture were ours.

**Cause.** A bead was a rectangle per *polyline segment* with butt ends. Polylines turn,
and a butt joint at a bend leaves a square notch whose depth is
`(width/2)·tan(bend/2)` on the outside of the corner: for a 0.4 mm bead that is up to
0.2 mm, several pixels at the zoomes a user inspects a hull at, and repeated at every
vertex of a curved wall. That is the sawtooth. Every other slicer's preview strokes a
path with **square caps**, so it never shows one.

**Fix.** `BEAD_CAP_FRACTION = 0.5`: each bead is drawn half a width past each end, so
consecutive beads overlap and the notch is filled. The overlap is between surfaces of
the same colour and the same normal, so the depth fight it introduces is invisible. The
1 µm vertical overlap stays, for the same reason between layers.

What this does **not** change: 0.2 mm layer steps stay visible at close zoom, because
they are what a print looks like; Prusa shows them too. What is gone is the ragged edge
that came from disjoint rectangles.

Honest note on evidence: the A/B screenshots I tried to compare were invalid — the
"before" capture happened before its slice had finished, so it showed the model rather
than beads. The geometric argument above is what the change rests on, plus the owner's
eyes. A measured before/after needs two captures of a finished preview, which is a
minute of slicing each and cannot be driven by the assistant (no pointer injection).

## D42 — The download folder is read, not guessed

A save failed with `could not write ~/Downloads/object 1.gcode: No such file
or directory`. The folder was never called `Downloads`: this machine's
`~/.config/user-dirs.dirs` says

```
XDG_DOWNLOAD_DIR="$HOME/downloads"
```

`picker::download_dir()` now resolves in the standard order, and every candidate has to
be a directory that exists: `$XDG_DOWNLOAD_DIR`, then `XDG_DOWNLOAD_DIR` from
`user-dirs.dirs` (parsed by `user_dir`, which understands `$HOME/…`), then `~/Downloads`
or `~/downloads` **if one exists**, then `$HOME` itself. A save that silently targets a
non-existent folder is the failure mode this replaces; if a chosen path's parent is
missing, the message now names the folder rather than reporting `os error 2`.

Tested with the file format `xdg-user-dirs-update` writes, with a temp home that has
only the lower-case folder, and with an assertion that whatever this machine's answer is,
it is a directory.

## D43 — Adopt NextLayer's own design system, starting now

The owner wants this application to look like the Qt/QML NextLayer. That app already
has a design system, and re-deriving it would be both slower and worse:

| Where | What it holds |
| --- | --- |
| `~/dev/NextLayer/src/qt/qml/theme/Colors.qml` | a matugen **MD3** palette: 36 role colours, plus derived tokens (`textSecondary`/`textTertiary`/`textMuted`, `edge`/`edgeStrong`, `selectedFill`/`hoverFill`/`pressedFill`, `separator`, `accentDim`, `success`) |
| `theme/Metrics.qml` | spacing 8, panel padding 22 / margin 20, radii 8/13/17, control height 38, row height 40, header 56, footer 64, settings panel 514, drawer 386 |
| `theme/Type.qml` | **JetBrainsMono Nerd Font Mono**, sizes 14/16/18/19/22/27/33/38, icon cell 14/18/22 |

Key numbers to start from (dark scheme): `background`/`surface` `#1a110e`,
`surfaceContainerLow` `#231a16`, `surfaceContainer` `#271e1a`,
`surfaceContainerHigh` `#322824`, `surfaceContainerHighest` `#3d322e`,
`surfaceText` `#f1dfd9`, `surfaceVariantText` `#d8c2ba`, `outlineVariant` `#53433e`,
`outline` `#a08d86`, `primary` `#ffb597`, `success` `#4ade80`. So this application's
current ad-hoc greys (`0x14161a`, `0x1b1e24`, `0x2b2f38`) are *not* it: the real scheme
is a warm brown-black with a peach accent.

**When to do it: now, before the settings panel, not after.** The settings UI is the
first panel with real content and it is the largest piece of chrome in the window; a
`theme.rs` with these tokens costs a day and means every later panel is built in the
final language instead of being restyled. The font is already installed on this machine
(`JetBrainsMono Nerd Font Mono`), so nothing is missing to match the type.

Sequence: tokens and a `theme.rs`; restyle the shell (header 56, footer 64, side panel
514, radii and separators) and the existing panels; then the settings panel; then the
workspace chrome (menus, tabs, cards) that parity needs.

**Licence, stated rather than assumed:** the Qt NextLayer is AGPL-3.0-or-later and this
repository is not. The palette is a *matugen/MD3 scheme* (generated numbers), so
mirroring the values is low risk, and the owner holds the copyright on both projects.
Copying QML files across is a different matter and is not what this plan does — this
application draws its own UI in GPUI and only takes the tokens.

## D44 — A theme system: matugen when it is there, five schemes when it is not

The look is a **global** (`theme::Theme`, a GPUI `Global`), not a parameter chain:
every panel reads `Theme::current(cx)` and the header's selector replaces the global and
calls `refresh_windows`, so the whole window follows in one click.

Choices, in the order `Theme::load` makes them:

1. `NEXTLAYER_THEME=<slug>` — one run, for a screenshot or a bug report.
2. `~/.config/nextlayer-rust/ui.conf` (`theme=<slug>`) — what the header's selector saves.
3. **matugen**, if a palette for us exists at `~/.cache/matugen/nextlayer-colors.json`
   (or `$NEXTLAYER_PALETTE`). The owner themes the whole desktop with it, so the
   application follows the wallpaper like everything else. `assets/matugen/` ships the
   template and a three-line config snippet; twelve MD3 roles are read out of the JSON.
4. **Catppuccin** (Mocha) as the built-in default, so a machine that has never heard of
   matugen gets a finished look rather than the Qt application's warm default.

Five schemes ship in the binary: **Catppuccin, Nord, Gruvbox, Dracula, Tokyo Night**,
plus `System (matugen)`, which falls back to the Qt application's MD3 defaults when no
generated palette is present. Each built-in is defined by three anchors — background,
text, accent — and the rest (surfaces, edges, dimmed text) is derived by `Palette::new`,
so five schemes cannot drift apart in structure. A test asserts every scheme is readable
(WCAG contrast: text ≥ 7:1, dimmed text ≥ 4.5:1, accent ≥ 3:1 against the background) and
that they are not the same palette five times.

Metrics and the type scale come from the Qt application (`theme/{Metrics,Type}.qml`):
56 px header, 44 px status bar (the Qt footer is 64 px because it carries controls; ours
is a line of text — the one deliberate difference), radii 8/13/17, control height 38, row
height 40, **JetBrainsMono Nerd Font Mono** at 14/16/18/19/22. The font is installed on
this machine, so the type matches rather than approximating.

Panel widths are *not* copied: the Qt settings page is 514 px wide and holds a list of
controls, while our properties panel is a column of numbers. 514 + 280 beside a 948 px
tiled window leaves no viewport at all (measured the hard way: two 514 px panels filled
the window and the 3D canvas vanished). Objects list 280 px, properties 340 px, viewport
never below 240 px; the 514 px figure arrives with the settings page it belongs to.

The 3D canvas keeps its own dark clear colour rather than following the palette: it is a
rendered surface, not a panel, and the bed/grid colours are tuned against that neutral
background. Worth revisiting when the toolpath colours get a legend.

Parsing matugen's JSON needed no dependency: the file is a flat object of
`"key": "#rrggbb"`, and a twenty-line reader plus a test is cheaper to keep than serde.

## D45 — The settings surface is HFW's document, and the values live in the slice panel

A settings page is where an application is most tempted to grow a second copy of the
engine's configuration. This one does not, on three counts.

**One row per setting, from HFW itself.** `hfw_config::surface::json()` publishes 383
settings with the value type, the engine's default, the unit, where a panel files them,
the sub-category each belongs to and — the part that matters most — whether this engine
honours the setting (`applied`, `partial`, `missing`, `n/a`). `nextlayer-hfw::settings`
reads that document rather than `surface_table::ROWS`, because the constants carry no
default and no sub-category, and a page of 383 rows without sections is unusable. Rows
HFW reports as `missing` or `n/a` are shown, dimmed, marked *not implemented* and refuse
to open an editor: hiding them would make the page look complete, and offering them would
make it lie.

**One name for one setting.** The surface calls it `perimeters`, OrcaSlicer presets write
`wall_loops`, and this engine's own key is `walls`. `settings::surface_name` translates all
three to the surface's name, so the panel shows one row, reads a preset written in any
spelling, and hands the engine a name it resolves. Without it, `--set wall_loops=4` was
refused as unknown while the preset it came from was loaded happily — found by running it,
not by reading the code.

**One owner of the value.** `SlicePanel` holds the `Overrides` and re-resolves the profile
on every change, so a number typed in the page is the number that slices. A test drives the
whole chain: a click (focus), characters, Enter, and the profile label. `--set NAME=VALUE`
takes the same path, so a scripted run and a typed run cannot disagree.

Values are the *preset's own spelling*, not a filled-in table: the demo bundle sets 27
keys, so most rows show the engine's default in a dimmer colour and an editor that starts
from it. That is honest — a row that has no preset value has none — and it is why
`default_text` exists: HFW prints defaults as debug spellings (`5.`,
`ArcFittingType::Disabled`, `FloatOrPercentage(Percentage{100.})`), which it turns into
`5`, `Disabled` and `100%`, or nothing at all when the default is only a type name.

**The flags compose.** `--slice` starts on the first frame *after* `--set` has been
applied, because applying a setting cancels a running job — a job of the old numbers is not
a job of the new ones. Starting the slice in `new` meant `--slice --set …` sliced nothing
and left a two-and-a-half-minute job running into a result it had already thrown away.
Found by running it; the test that pins it opens a model, starts the job and asserts it is
running with the setting applied.

Two smaller decisions, both from looking at the page:

* Sections sort by location, then sub-category, then name. Sorted by name alone,
  `arc_fitting` (Precision slicing) is followed by `automatic_extrusion_widths` (Extrusion
  retraction) and the next Precision-slicing row sits a hundred rows down: one section
  scattered across the page.
* The surface's two dustbins, `Hidden` and `Uncategorised`, sort last in their location
  instead of heading it: nine Print settings nobody browses for, above *Bed adhesion*.

The page is 514 px wide — the Qt application's settings width, finally used for the panel
it was measured for — and it takes the objects list's space as well as the properties
column's, because 280 + 514 in a tiled 948 px window leaves no viewport.

## D46 — The workspace chrome is a footer and things floating over the viewport

The Qt application's chrome, read out of `main.qml`, in the order it sits on screen:

| where | what | size |
| --- | --- | --- |
| top | header: title, Open, file name, mode tabs, Settings | 56 px |
| top of the viewport, floating | `ViewportToolbar`: plate selector, object actions, Slice, Export | 40 + padding |
| left of the viewport, floating | `ToolRail`: fourteen tools in five groups, dividers between | 40 + padding |
| right of the viewport, floating | `PreviewLegend` + `GcodeWindow`, and a vertical `LayerSlider` at the edge | 430 / 132 |
| bottom-left of the viewport, floating | the status toast: what the last action did | 40 |
| left or right, docked | `SettingsPanel`, 514 px, draggable to either side (`panelOnLeft`) | 514 |
| right of the viewport, only on request | `ObjectListPanel` drawer | 386 |
| bottom | footer: cost line left, Slice + Export right | 64 |

This stage builds the footer, the tool rail and the status toast, because they are what
every later panel reads from: the footer owns the one action that matters and the numbers
it produces, the rail is where tools will accumulate, and the toast is where every action
reports. Two deviations, both deliberate:

* **The rail carries only tools that work.** Qt draws fourteen and routes each to a tool
  handler; this version has place-on-bed, duplicate, delete, frame and the toolpath toggle,
  and draws those. A button that does nothing is not a roadmap — the same rule the settings
  page applies to settings the engine does not implement.
* **Icons come from the same font.** `Material Symbols Outlined` is installed system-wide,
  so `icon("content_copy")` draws the identical glyph the Qt application draws, through the
  same ligature table. In GPUI that needs the line box pinned to the glyph's own size:
  Material Symbols reports a line height of nearly twice its point size and the first
  attempt pushed every glyph out of its button and into the one above it.

The status bar that used to carry the slice state, the undo depth and a key legend is gone.
The key legend was a paragraph in a 44 px strip; the footer says what the plate will cost
and the toast says what just happened, which is what a person reads.

## What is left for parity, in the order it matters

1. **Preset scopes.** The Qt application edits the machine, the filament and the process as
   three presets, each with its own settings window, because they are three different files
   with three different lifetimes: the process describes *this print*, the filament outlives
   it, and the machine outlives both. Its settings panel therefore shows **process** settings
   only, with printer and filament settings behind the gears beside their rows. This version
   has one page with four locations and no per-scope editing, and the slice panel still
   cycles preset names with `‹ ›` instead of a combo box. That is the largest remaining
   functional difference, and the next stage.
2. **The viewport's right-hand stack**: role legend, G-code window, vertical layer slider
   with its RANGE/ALL/1 LAYER mode chip. Needs the toolpath roles surfaced from
   `ToolpathState` (they are already there) and a slider widget.
3. **Plates**: the Qt strip selects between plates in one project; this version has one
   plate.
4. **The object drawer** at 386 px with the chip-collapse behaviour, replacing the fixed
   280 px list.
5. **Menus** (File/Edit/View), the title bar naming the open file, and the keymap with
   `Ctrl+O`/`Ctrl+S` and an unsaved-changes prompt.

## D47 — The engine is compiled optimised, even in a dev build

"Isn't slicing a Benchy supposed to be quicker?" It is. Measured with
`cargo test -p nextlayer-hfw time_benchy -- --ignored --nocapture`, which prints every
phase of a real slice of `3DBenchy.stl` at 0.2 mm (240 layers, 90 296 G-code moves,
2.7 MB of G-code):

| phase | dev build | release | dev + optimised dependencies |
| --- | --- | --- | --- |
| plate build | 71 ms | 15 ms | 36 ms |
| **plan** (HFW's kernel) | **43.3 s** | **5.43 s** | **7.09 s** |
| write (HFW's writer) | 5.41 s | 0.74 s | 0.84 s |
| verify (HFW's checker) | 340 ms | 30 ms | 44 ms |
| preview toolpath | 6 ms | 2 ms | 7 ms |
| **total** | **≈49 s** | **≈6.2 s** | **≈8 s** |

Eight times the time, and every second of the difference is in HFW: this application's own
work is the 7 ms preview conversion. The cause is that a `dev` build compiles *dependencies*
unoptimised too, and HFW is a dependency here — 225 706 triangles × 240 layers of planner is
exactly the code that cannot afford to be unoptimised.

So `Cargo.toml` sets `[profile.dev.package."*"] opt-level = 3`: dependencies are optimised,
this repository's own crates stay at `opt-level = 0` and stay fast to rebuild. A dev-build
slice of the Benchy then takes 8 s, and the application end to end — launch, load the model,
slice, write 2.7 MB — 9.5 s wall clock (measured with `date +%s%3N` around `--slice
--save-gcode`). The gate's own slicing drops from 30.6 s to 6.7 s for the same reason.

Two things this does not explain away: 5–7 s of planner for a Benchy is slower than the
reference slicers, and that number belongs to HFW, not to this application. If it is worth
chasing, it is worth chasing there, with the same phase timing.

## D48 — A preset row opens a list, and popups belong to the window

The Qt application puts a searchable combo box on each of its three preset rows; this
version cycled with `‹ ›`. That is a placeholder, not a design: a bundle holds several
machines and the row is the answer to "what will this slice with", so it opens the bundle's
own list, with the name in force marked.

Two things worth writing down:

* **The list is drawn by the window, not by the panel.** The first attempt put
  `deferred(anchored(…))` inside the slice panel's own tree. It rendered — and widened the
  whole workspace by its 300 px, pushing the settings panel off the right edge of a 948 px
  window. A popover must not be a layout child of the thing it pops out of: `Shell::preset_popup`
  draws it, `SlicePanel` only says which row is open and where that row is on screen.
* **The row reports its own rectangle.** A `canvas` in each row's field records its bounds;
  the popup anchors to that row's bottom edge and `snap_to_window` keeps it inside the
  window. Guessing the position from the panel's width would have been wrong the moment the
  window is tiled, the panel moves, or a row wraps.

Selecting a name re-resolves the profile, refreshes the values the settings page shows,
clears the preview (a slice of the old profile is not a slice of this one), and resizes the
plate: choosing `Demo Orca 350` beside `Demo Klipper 220` moves the plate from 220 to 350 mm,
which is what the test asserts.

Still missing for the three-scope parity D46 describes: the printer and filament settings
have no editor of their own yet — the settings page shows all four locations in one list.

## D49 — A tool owns its numbers, and a selection is a tint

Three things the Qt application does that this version did not, all of them visible the
moment both are on screen:

1. **`TransformPanel` is a 300 × 220 floating card over the viewport, not a docked column.**
   It appears only for a tool that takes numbers (`rotate`, `scale`, `move`, `cut`,
   `duplicate`), and it shows *that tool's* fields: move takes X/Y, rotate three angles,
   scale a factor. This version had a permanent numeric panel welded beside the properties,
   showing all nine fields whatever was going on. It is now the same card, floating at the
   viewport's top-left, shown only while the move tool is armed, and drawing position only —
   rotation and scale get their own cards when they become tools.
2. **The move tool is a rail button, and it is what draws the axis handles.** This version
   drew a red/green/blue trio of axes with squares on *every* selection, which reads as
   debug drawing once you have seen the application without it. Qt tints the selected object
   and arms handles for the move tool. `ViewportView::move_tool` now gates both the handle
   geometry and handle picking, and a test asserts a selection draws zero overlay vertices
   until the tool is armed.
3. **Dragging the selection does not need a tool.** Qt lets a selected object be dragged
   without arming move ("selecting it is the intent"); the tool exists for the axis handles
   and for grabbing an unselected object. That is what this version already did, so body
   drag stayed, and only the handles and the card follow the tool.

Escape disarms nothing on its own yet; clicking the rail button again does.

## D50 — The application reads this machine's own presets, and a gear edits one scope

"Before we were using my Voron 2.4 presets" was the right question. This application read
exactly one library, the demo bundle it ships in `fixtures/bundle`, so every list on screen
said *Demo*. The Qt NextLayer keeps its presets in a YAML store of its own —
`~/.local/share/next-layer/presets/local/…` — and that is where a person's real profiles are:
four Voron machines, six processes, thirty-five materials. HFW's `Bundle` reads Orca/Prusa
JSON/INI and finds nothing in a YAML store, so the store needed a reader
(`nextlayer-hfw::library`).

What it reads: `kind:` (`printer` / `print` / `filament`), `name:`, and the `values:` map.
YAML lists become the comma-separated form HFW's own preset reader parses (`bed_shape:
0x0,350x0,…`), single quotes are literal, double quotes keep their escapes so G-code arrives
with its newlines, and everything else in the file (`id`, `condition`, vendor catalogue
structure) is not a setting and is skipped. A vendor catalogue parses to *nothing* rather
than to an empty preset, which is why the reader takes the `kind` it finds rather than a
directory name.

`PresetLibrary` now has two backends behind one face: HFW's bundle and this store, so the
panel cannot tell them apart. Discovery order: `NEXTLAYER_BUNDLE` → the Qt store
(`next-layer-custom`, then `vendor-catalog`, then `user`) → the demo bundle, so a clone on a
machine with no profiles still slices. The last choice is remembered in
`~/.config/nextlayer-rust/ui.conf` (`machine=`, `process=`, `filament=`), and a remembered
name the library no longer has falls back to one it does — a regenerated library renames
machines, and a panel showing nothing because of a stale name is worse than one showing what
it has.

Measured, on this machine, with the Voron presets: `--slice --save-gcode` writes 161 layers
at 0.30 mm, 250 °C / 90 °C bed, 3 337 mm of ABS filament, in **4 s** wall clock.

Two things this exposed, both now fixed:

* **The model was placed before the plate existed.** The shell loaded the file and only then
  built the slice panel, which is what sets the bed from the profile. A 60 mm Benchy centred
  on a 220 mm default plate lands off a 120 mm Voron 0.2, and the slice refused with "press
  B" — the application asking a person to undo its own change. The panel is now built first.
* **A machine switch shrinks the plate under the model.** A bed that changes *after* the
  first one puts anything hanging off it back on, and the panel says so. The first plate is
  not a change: whoever loaded the model placed it deliberately.

**Scopes.** Each preset row now has the Qt application's gear, and it opens the settings page
on that scope: `Printer`, `Print` or `Filament` — the numbers behind *that* preset, not a
mixed list of everything the engine has. A panel cannot open a page, so it emits
`PanelEvent::EditScope` and the window does it. What is still missing from full Qt parity is
the *separate* window per scope, with its own save-as into the store.

## D51 — A saved preset is this application's own file, never the Qt store's

The gear edits a scope; until now those edits lived for the session and were lost on exit.
Keeping them is one step — write a preset file — but *where* is the decision, because two
writers over one directory drift.

The Qt application's store (`next-layer-custom`) keeps its own indexes (`vendor.yaml`,
`printers.json`) and reads them. Writing a preset into it from here would add a file the Qt
app's indexes do not know about, and the first time those indexes are regenerated the two
applications would disagree about what exists. So saved presets go to a **sibling directory
this application owns** —
`~/.local/share/next-layer/presets/local/nextlayer-rust/` (`NEXTLAYER_PRESET_WRITE_DIR`
overrides it for a scratch run) — with the same layout the store reader already understands:
`kind`, `name`, an optional `from:` naming the preset it was copied from, and the flat
`values:` map. No `id`, no `condition`: this application has no indexes to keep in step.

**Reading merges the two.** The first store that yields presets is read as before (the
person's own store; the vendor catalogue holds thousands of presets and is deliberately not
merged in), and the application's own directory is laid *over* it by name
(`Store::prepend`): a saved variant of `2.4` appears under its own name and wins where the
names collide. `Store::append` is the other order, for tests of the rule.

**What a file holds** is the scope's settings — the ones the preset spells out or the person
changed, never the engine's defaults — with the changes folded in, written in HFW's surface
spelling (`perimeters`, not `wall_loops`). A row nobody set resolves to the engine default
either way; writing 383 defaults into somebody's profile would freeze today's defaults into
it. After a save the changes in that scope stop being changes: they are the preset's own
numbers, and the settings page says "every value is the preset's".

**A name that exists is refused, not overwritten.** A save that replaced somebody's preset
would be the one failure here that costs work.

The card that names the file (`PresetCard`) floats over the viewport like the move card, and
is opened from the *Save as…* button in the header while the settings page is showing. It
lists exactly what will be written, so the file is never a surprise, and it is driven
headlessly too: `preset-card <scope>` shows it, `preset-save <scope> <name>` does what its
Save button does, and `state` reports `card open|closed`.

## D52 — The default look is NextLayer's, and the canvas belongs to the palette

The owner: "the UI of nextlayer-rust doesn't look like nextlayer at all, why doesn't it?"
Measured against the Qt application itself — `QT_QPA_PLATFORM=eglfs
build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl --smoke --shot FILE`
renders the real thing headlessly, which is now the reference for every look change — two
causes, both of them ours:

* **The default scheme was Catppuccin.** NextLayer's palette (`theme/Colors.qml`, warm
  brown-black with a `#ffb597` peach accent) had been ported as `Palette::nextlayer_default`
  and then used only as the *fallback for missing matugen keys*. On a machine with no
  matugen template, which is this one, the application fell through to Catppuccin: measured
  header `(30,30,46)` and accent `(136,179,248)` against the Qt app's `(30,16,11)` and
  `#ffb597`. Same layout, different program.
* **The 3D canvas was black.** Qt paints `viewportBackground = mix(surfaceVariant, outline,
  0.25)` — measured `(105,85,79)`, a warm grey — and derives the plate (`→ 38 % black`) and
  the grid (`plate → 42 % surfaceVariantText`) from it. Ours was a hardcoded near-black
  `(14,16,19)` with a blue-grey grid, which is why simply switching the palette made the
  grid disappear.

Both are now one thing: `Scheme::NextLayer` is a scheme of its own (`nextlayer`, the first in
`Scheme::ALL`, and the fallback in `Theme::default`/`Theme::load`), and `Palette` exposes
`viewport()`, `plate()`, `plate_side()`, `grid()` with the Qt ratios. `Renderer::render` takes
the clear colour as an argument, and `Scene` carries `StageColors` (bed, grid, grid major,
axes) instead of constants, derived from the palette in `viewport_view::stage_colors`.
Catppuccin, Nord, Gruvbox, Dracula and Tokyo Night stay as explicit choices.

What this does **not** fix, and the next look work is: the *structure*. The Qt application is
a docked ~500 px settings sidebar + a large viewport, with a plate toolbar across the
viewport's top, an object card bottom-left, a view-cube cluster bottom-right, and a header
carrying `File`, the document name and the Home/Model/Preview/Device switches. This one is
objects list | viewport | slice panel with the settings page behind a toggle. Colours were
one afternoon; that is a stage of its own.

## D53 — The settings sidebar is the workspace, and the header is the Qt header

Stage 1 of look parity, done after looking at the Qt application *live* on an empty workspace
(a full-size 1902×1022 window, not a half-tiled one) rather than only at the headless smoke
shot. What the comparison showed and what changed:

* **The Qt application's main screen is settings + viewport.** Its `SettingsPanel` is docked
  left, 514 px (`Metrics.settingsWidth`), always: the three preset rows from the top, a tab
  strip, then HFW's rows. Ours had an objects list (280 px) on the left, the viewport in the
  middle and a slice panel (340 px) on the right, with the settings page behind a *Settings*
  toggle — three columns of chrome around a narrow canvas. Now: `Shell::sidebar` (514 px)
  holds `PresetKind` rows (label, combo, gear), the resolved profile line, and
  `SettingsPage`; the viewport takes the rest. The objects list is gone as a column and comes
  back as the Qt application's **object card** (name, `60 × 31 × 48 mm`, `X Y Z`) floating in
  the viewport's bottom-left corner.
* **The header is the Qt header.** Logo, version chip (`v0.1.0` from the crate version,
  outlined), `≡ File` (a real menu: Open…, Save project…, Save G-code…, Theme, Quit),
  the document name, then `Save preset` and a segmented `Model | Preview`. The theme selector
  and the settings toggle left the header because neither belongs on a screen where the
  sidebar is permanent. `Home` and `Device` are *not* faked: those screens do not exist yet.
* **The camera chips left the viewport's top-left corner** (a row of eight pills, the least
  Qt-looking thing on screen) for a bottom-right cluster of view buttons, where the Qt
  application keeps its view cube, plus `Persp/Ortho` and `Fit`. Circles at 40 px could not
  hold "Front" and the shot showed the labels spilling out of them, so they are 58×34 pills;
  the real cube is stage 2.
* **The selection is a tint, not a new colour.** The imported part was rendered bright blue
  because it is selected — the Qt application keeps the material and adds an accent tint.
  `SELECTED_COLOR` is now the part's pale warm colour lifted toward the accent.
* **A duplicate status line went away**: the viewport's own caption and the object card were
  stacked in the same corner saying the same thing; the card is built from that text, and the
  toast is now only for what just happened.

Gate: **269 tests**, fmt + clippy clean. Verified by a live full-size capture of both
applications with the same model (`~/downloads/3DBenchy.stl`).

Not done, and next: the **bed is still a grid, not a plate**. The Qt application draws a real
3D plate — a dark PEI top surface stepped 38 % toward black from the canvas, a bevel/skirt in
`viewportPlateSide`, a printed Voron logo and a `Plate 1` label — and the plate toolbar
(`Plate 1 · + copy delete · Slice plate · Export G-code`) across the viewport's top. Then the
settings rows get Qt's `− value unit +` steppers (the panel already validates and normalises),
and the footer's buttons move into that toolbar.

## D54 — The bed is a plate, and the sidebar draws only the rows on screen

Two things the owner reported in one message, both real.

**"Very slow now, camera rotate and stuff."** The window repaints its whole element tree, and
the sidebar had made that tree carry 200 rows of settings text on every frame — each row with
a hover, a two-line clamp and a value field. The Qt application builds only its visible
delegates, which is why it stays smooth. `SettingsPage` now builds the lines that fit
(`LINE_HEIGHT` per row and per section heading, spacers standing in for the rest, the list
measuring itself through a canvas). Measured with the ignored probe
`cargo test -p nextlayer-desktop sidebar_repaint_cost -- --ignored --nocapture`: layout
**0.44 ms → 0.20 ms** per frame with the sidebar shown, and it no longer scales with the
number of settings. The paint saving is larger than the layout saving and does not show up in
a headless test.

**"The build plate is an actual plate in next-layer like orca."** It is, and ours was four
lines. `Scene::push_bed` now pushes a slab: the face at Z = 0 (where a model rests), four
outward-facing sides `PLATE_THICKNESS_MM = 1.6` below it, and the outline on top for a crisp
edge. `StageColors` gained `plate` and `plate_side`, so the face is the Qt application's
`viewportPlate` (canvas stepped 38 % toward black, measured `(65,52,48)` on this palette) and
the sides are `viewportPlateSide`. The grid floats `GRID_LIFT_MM = 0.02` above the face — two
coplanar surfaces shimmer — and `Scene::stage_bounds` starts at the plate's underside, so
framing no longer cuts its edge off.

Also fixed while looking: `set_model` used to clear the mesh, which would have deleted the
plate; it now truncates to the plate's vertices. And a camera framed on one of GPUI's bogus
first frames looked zoomed into the model — `ViewportView::pending_frame` re-applies the frame
twice as the canvas settles.

Gate: **269 tests**, fmt + clippy clean. Not done, and next: the **plate toolbar** across the
viewport's top (`Plate 1 · + copy delete · Slice plate · Export G-code`) with the footer's
buttons moving into it, then the settings rows' `− value unit +` steppers, then the plate's
printed logo and `Plate 1` label (they need a texture, which this renderer does not have yet).

## D55 — The strip over the viewport, and the gear opens a window

Two more items from using the application beside the Qt one.

**The plate toolbar.** `ViewportToolbar.qml` is one row in a rounded panel, `rowHeight + md*2`
= 56 px, `surfaceContainer` at 94 % alpha, with the plate selector at the left in the accent
colour (a lock glyph and `Plate N ▾`) and `Slice plate` / `Export G-code` split pills at the
right. `Shell::plate_toolbar` is that strip: `Plate 1 ▾`, a divider, add (opens a file),
duplicate and delete (the document's object actions, which is what those icons do with one
plate), then the two actions at the right. The **footer is gone** — it carried Save G-code,
Save project, Cancel and Slice, and the Qt application has no footer in Model mode. The one
line it showed (what the last slice cost, or what is happening) moved to the toast above the
object card. `Metrics::{FOOTER_HEIGHT, PANEL_MARGIN}` and `TypeScale::BODY` went with it.

> **Corrected by D57.** The Qt application *does* have a footer, 64 px, in every mode. It
> was empty in the frame this was read from, which is why it looked absent. Restoring it is
> stage 9b of `docs/PARITY-PLAN.md`.

**The gear opens the preset window, not the sidebar.** The Qt application's gear opens
`PresetEditorDialog` (a 1180×880 popup with the preset's own toolbar, its settings and typed
editors, edits applied live). Ours switched the *sidebar* to that location, which is not the
same thing. Now the gear opens `Shell::preset_dialog`: a 900×680 card over the viewport with
the scope and preset in its header, `Save as preset` and `Close`, and a **second
`SettingsPage`** in `compact` mode as its body (its own scroll and focus, so the sidebar keeps
its state). `preset-editor <scope>` drives it headlessly.

**The plate is 4 mm thick, not 1.6**, and its top face sits `PLATE_TOP_MM = -0.03` below the
bed plane — both read out of `Viewport.qml`, where the slab is `4.0/100` tall with its top at
`-0.03` so the grid just above Z = 0 is not covered. The Qt plate is also **unlit**
(`NoLighting`) and therefore one flat tone; this renderer lights everything, so `stage_colors`
pre-divides each face by the lighting it receives (0.951 on the top face) to land on the same
tone. A per-vertex "no lighting" flag is the honest fix and is left for the stage that adds
the plate's printed artwork, which needs a texture anyway.

## D56 — The Qt NextLayer is the reference, not the destination

**Decision.** `~/dev/NextLayer` is frozen as the thing this application is compared
against. No more of its C++ is ported to Rust. What is taken from it from now on is
**data, artwork and its own freestanding Rust** — never QML, never C++ — and it is taken
through the inventory in `docs/HARVEST.md`. `docs/QT-PARITY-SPEC.md` is the contract
this application is measured against; `docs/PARITY-PLAN.md` is the order of work.

**Why this had to be decided out loud.** That repository carries a plan
(`docs/rust-engine-plan.md`) whose goal is to stop linking a 605,785-line C++ engine by
moving its 39 remaining backend modules to Rust. It reads like progress toward this
application, and it is not: it ends with the **same QML front end** (71 files, 20,205
lines) and the same toolkit, i.e. exactly what this project exists to replace. Finishing
it would be a second full application written to a different target — the definition of
doing more work than necessary.

**What the port already produced that is worth having.** Measured, not assumed: 24 Rust
files, 15,500 lines, of which four are worth lifting —
`Orient.rs` (an auto-orient pose scorer HFW does not have), `PlateThumbnail.rs` (the
textual `; thumbnail` block writer a host reads, which HFW's `bgcode` does not cover),
`PresetImport.rs` (foreign-slicer install discovery, the two file formats and the
report), and `ConfigBoxJson.rs`/`SettingsModel.rs`'s value-shape rules. Its dialect
tables are **already in HFW** — `crates/config/assets/dialect.json` names
`ForeignSettings.rs` and `PresetImport.rs` as its sources — so re-porting them would be
work done twice in the other direction.

**What it still owns that this side should not rebuild from scratch.** The curated
settings pages (`src/qt/assets/settings-layout.json`: 219 / 68 / 65 settings in 8 / 8 / 7
pages named after the print rather than the engine's data model), the 29-material
filament library, and the brand artwork. Those are data, and data copies cleanly.

**Consequences.**

- `docs/FEATURES.md` may name a Qt file as the evidence for *what* a feature is; it may
  never name one as the place a feature will come from.
- Two facts were inherited from that repository and are now wrong or imprecise, and both
  are corrected here rather than silently: the footer (D57), and the belief that the Qt
  palette on this machine is the literals in `Colors.qml` (it is matugen's — compare
  roles, never hex).
- The Qt application stays runnable and stays the source of the two reference frames;
  the commands that produce them are in `QT-PARITY-SPEC.md`, and a look claim without one
  of them beside our own capture is not a measurement.

## D57 — What the reference frame actually measures: a footer, and pages named after the print

Two corrections, both from the same 1920 × 1080 frame, both recorded because a wrong
fact in a look decision gets read alone later.

**The footer exists.** D55 removed ours on the reading that "the Qt application has no
footer in Model mode". The frame says otherwise, and it is measurable rather than
arguable: the viewport's `(105,85,79)` stops at y = 1015, a hairline `(56,40,35)` sits at
y = 1016, and `(30,16,11)` — the window background — fills y = 1016…1079, which is
exactly `Metrics.footerHeight` = 64. In the preview frame its right-hand cell reads
`19.80 mm Z`, which is `FooterBar.qml`'s `Toolpath.layerZ` label, drawn when layers
exist. So: a 64 px footer with a hairline above it, in **every** mode, carrying the
status/cost line on the left and the layer Z on the right, and **empty** — not absent —
before the first slice. That is why a screenshot of an unsliced window looked footerless.

Ours goes back (stage 9b), with the toast keeping only transient messages: the footer
carries the last *result*, which is the thing a person looks for after a slice and
currently has to find in a toast that has already faded.

**The settings pages are the app's, not the engine's.** HFW's surface groups settings by
its own data model — `Print_LayersSurfaces`, `Print_Infill`, `Filament_Cooling` — because
that is the shape of its parser. The Qt application shows the same 352 settings in
8 / 8 / 7 pages named after the print (`Surface`, `Structure`, `Motion`, `Support`,
`Adhesion`, `Multi-tool`, `Output`, `Advanced`), with sections inside them, and the mapping
is a checked-in document (`settings-layout.json`) whose keys are already HFW names.
Sorting by the engine's category is not neutral: it is what makes our page a list of 383
rows rather than a panel, and it is the single largest look-and-feel difference left on
the screen the owner uses most.

So the page topology comes from that document, consumed from
`crates/nextlayer-hfw/assets/settings-layout.json`, with the same gate the Qt side runs:
every visible setting appears in exactly one section, and a setting the engine has that
the layout does not name fails the build instead of vanishing. HFW's location and
category stay in the row (they are what `search` labels and what the override rules are
decided from); they stop being the *layout*.

## D58 — The plate's artwork is a file the owner supplies, not an asset we ship

**The gap.** The Qt application's plate is not a bare surface: it loads the
printer profile's own bed picture (`src/qt/assets/bed/voron24_350_bed.png`) and
paints it on the plate's top face — the grid, the manufacturer's mark and the
`Plate 1` label are *in the picture*. Ours drew the grid as lines over a flat
tone, which is why the plate never looked like theirs no matter how its shape was
adjusted. This is the renderer's first texture, and it is what closed that gap.

**What was built.**

- `MeshVertex` gained a `uv` pair (44-byte stride). The plate's top face carries
  real coordinates; everything else carries `NO_UV = [-1, -1]`, which the shader
  reads as "no artwork" from the sign of `u`. One signed flag instead of a second
  vertex attribute and a second pipeline.
- Bind group 1 holds the texture and a filtering sampler, bound for every mesh
  draw. Without artwork it holds a 1x1 white image, so the binding is always
  valid and no second shader variant exists.
- `nextlayer-render::plate_asset` decodes the PNG (`image`, png feature only —
  already in the dependency graph through GPUI, so no new compilation) and looks
  for it in `$NEXTLAYER_BED_DIR`, else `~/.local/share/nextlayer-rust/bed/`.
- With artwork present the line grid is dropped (`Scene::stage_printed`) and the
  plate face samples the picture instead. Without it, everything is as before.

**Why an untracked file, when the Qt application has the same picture in its repo.**
That picture is licensed with that application (AGPL) and this repository is
public. Copying it in would import somebody else's artwork under our license —
and the picture is the *printer's*, not the application's: a Voron's bed art
belongs to Voron, a Prusa's to Prusa. Making it a runtime input keeps the
repository free of third-party images and lets one installation serve several
machines. The owner copies a picture into the directory; nothing local is
tracked (`git check-ignore -v` on it before it ever could be).

**Verified.** `NEXTLAYER_BED_DIR=<dir with a 4-quadrant PNG> tools/nl-cockpit
start` renders each colour on its designed corner: image top-left at the plate's
back-left, `u` running with +X and `v` = 1 − y/depth, which is how a top-down bed
picture is drawn. Unit tests cover decode, the "not a PNG" error, the name
preference and an empty directory. Gate: 273 tests.

**Consequence, stated plainly.** With no file in that directory the plate is flat
with the generated grid — every earlier screenshot. The renderer is honest about
it: the window logs `plate artwork: none (put a bed PNG in …)` once at startup.

## D59 — A number is a stepper, and its increment is the precision it shows

**The gap.** Qt's `components/NumberField.qml` is `− value unit +`: two 20 px press
targets (`Metrics.xxl`) in the field's own box, the number right-aligned between
them, the unit beside it, hover in the accent colour. Ours was one flat field with
the unit after the text and no way to nudge a value, so changing a layer height
from 0.2 to 0.19 meant selecting the text and typing all of it.

**What was built.** `stepped(text, kind, direction)` computes the next value,
`SettingsPage::bump` writes it, and the row draws `−`/`+` around the value for
kinds that can be stepped.

- **Increment = the decimals shown**, floored at two: `0.24` steps by 0.01
  (→ 0.25), a whole-number row steps by 1, and a row typed with more places steps
  finer (up to four). Qt derives this from each setting's metadata `decimals`; HFW's
  surface does not publish that number, so it is read from the value on screen —
  which is the precision the person is looking at.
- **The unit is part of the number, as Qt treats it.** `50%` keeps its `%` through
  a step, `12 mm/s` keeps its unit, and a bare `0.1` stays bare. The unit column is
  what names the field, exactly as `NumberField.qml` describes.
- **A press is a committed, validated write** — the same path as typing, so a value
  the engine refuses produces the same message beside the row and no silent clamp.
- **Only steppable kinds get buttons**: toggles, choices and text (including
  G-code) keep the plain field rather than growing two buttons that cannot do
  anything.
- A press calls `cx.stop_propagation()` so the row's own click does not also open
  the text editor: on a stepper the number is nudged, not selected.

**Not done, on purpose.** Qt's field also commits on focus loss and Return, and
steps on Up/Down and the mouse wheel. Ours already commits on Return; focus-loss
commit and wheel stepping are not implemented, and rather than guess which is
wanted they are named here.

**Verified.** Unit tests: `0.1 → 0.11`, `0.24 → 0.25`, `4 → 5`, `15% → 15.01%`,
`100% → 99.99%`, a choice/text/empty value has no step, and a press lands as one
override (`brim_separation` moves and `overrides().is_set` is true). Photographed
at full size on workspace 9: numeric rows show `− 0.1 mm +`, `− 5 mm +`,
`− 4 layers +`; `Brim type`, `Draft shield` and `Custom parameters print` stay
plain. Gate: 278 tests.

## D60 — A chevron that opens a menu, and entries that say when they cannot

**The gap.** `Slice plate ▾` and `Export G-code ▾` were one pill each with the
chevron drawn into the same click target as the action: the affordance was painted
and had no effect. In Qt those are `SplitButton`s — an action half and a chevron
half with a divider between them — and the menus they open live in the window
overlay, because a menu at the top of the strip cannot be cropped by the strip.

**What was built.** A real split pill: action half, 1 px divider, chevron half.
The chevron reports its own bounds from a canvas and opens a menu anchored under
it, using the same `deferred(anchored(…))` mechanism as the File menu. Opening a
chevron menu closes the File menu and pressing the same chevron again closes it.
The two chevrons keep **separate** anchor cells.

**The entries are Qt's, with the impossible ones disabled and explained.**

| Menu | Entry | State |
| --- | --- | --- |
| Slice | `Slice plate` — the active plate | enabled with a model on the plate, not while slicing |
| Slice | `Slice all plates` — only one plate | **disabled**: `Document` holds one bed |
| Export | `Export G-code…` — choose where to write it | enabled once a slice exists |
| Export | `Send to printer…` — no printer host yet | **disabled**: sheet 7 item 7 defers the host |

A disabled row that names its reason is honest; a missing row is a silent gap; a
row that looks live and does nothing is a lie. `PLATE_COUNT` (`1`) is a named
constant so the menus can say *why* `Slice all plates` is off, and a test pins it:
the day a second plate becomes possible that test fails, which is the reminder this
file exists for.

**A bug the test caught.** Both chevrons first wrote into one shared anchor cell,
so whichever painted last won and the Slice menu would have opened under Export.
The test now asserts each menu anchors to its own chevron (`slice.left() <
export.left()`), and it also asserts the canvas reports bounds at all — a popup
with no anchor draws *nothing*, which is indistinguishable from the original bug.

**Verified.** Three tests: the entries and their enabled state across
empty/running/one-plate/export cases, `chevron_pressed` toggling, and the anchors
existing and being ordered. Photographed full size: `Slice plate | ▾` in
on-primary text on the accent pill, `Export G-code | ▾` bordered and muted until a
slice exists. Gate: 281 tests.

## D61 — Every settings row says whether the engine honours it

**The gap.** HFW's settings surface publishes a status per setting — `applied`
(the engine reads it), `partial` (it reads it, not everywhere), `missing` (the name
exists, the engine does not implement it), `n/a` (no such setting here). The page
drew `applied` and `partial` identically, so six rows that the engine only partly
honours looked exactly like the 309 it honours, and every unimplemented row said the
same flat "not implemented". Brief stage 7 item 4 asks for exactly this to be clear.

**What was built.** `capability_badge(status)` and `unavailable_text(status)`:

| Status | Row | Evidence today |
| --- | --- | --- |
| `applied` | value, editable | 309 rows |
| `partial` | value, editable, small `partial` tag after the label | 6 rows (`fill_pattern`, `avoid_crossing_perimeters`, `max_volumetric_extrusion_rate_slope_*`, `support_material_style`, `ensure_vertical_shell_thickness`) |
| `missing` | field reads **not in this engine** | 57 rows |
| `n/a` | field reads **not applicable here** | 11 rows |

The counts come from an ignored test kept for the purpose:
`cargo test -p nextlayer-desktop how_many_rows -- --ignored --nocapture`.

`partial` rows stay editable: the engine does read them, so refusing the edit would
be the opposite error. The tag is quiet (caption minus two, `text_dim` on
`surface_high`) and deliberately has no colour of its own — this theme has no
warning tone, and inventing one would make the tag mean something the rest of the
interface does not.

**A guard, because the list is data from another crate.** A test asserts every row's
status is one of those four spellings, so a new status arriving from HFW fails the
gate instead of being silently drawn as "not implemented" for ever.

**Also added:** a `search TEXT` command on the control channel (`tools/nl-cockpit
cmd "search toolchange"`). Marking a row is only verifiable by looking at *that*
row, and a pointer cannot be injected here; typing into the search box is how the
photographs above were taken.

**Verified.** Tests: the four statuses map to their badge and text, unknown
statuses are caught, and the ignored count test prints the distribution (383 rows:
309 applied, 57 missing, 11 n/a, 6 partial). Photographed full size: `Fill pattern
[partial]` with its value; `Retract length toolchange` reading "not in this engine".
Gate: 281 tests.

## D62 — Auto-orient: score the overhangs, then the height

**The gap.** The rail had six buttons against Qt's many. Its `autorenew` tool —
"Auto-orient the selection: lowest, least-supported pose" — was the cheapest real one to
build, because it needs no engine call: the mesh's own faces say everything.

**The rule, and why it is not "lay it on its largest face".** A slicer's auto-orient
exists to save support material. So a pose is scored by **the area that would need
support**, and only then by **height**:

- A face needs support when its world normal points down more steeply than 45° from the
  bed — the printable overhang limit every profile states.
- The face the part stands on is excluded; resting on a face is not an overhang.
- Support and height are compared in that order, never added: they are different
  quantities (mm² and mm).

That ordering matters on the owner's own fixture. Tipped 90° onto its side, the Benchy is
**31 mm tall** instead of 48 — a height-only rule would call that better and leave it
lying down, and the hull's whole side becomes unsupported. On support area, upright wins,
which is the pose somebody printing a Benchy wants.

Candidates are the model's distinct face directions, grouped at 2.6° and cut to the 24
largest by area: the rest are cylinder walls and fillets that cannot carry a part. A part
already in its best pose returns `None`, so pressing the tool does not add an undo step
that appears to do nothing.

**The trap found while building it.** The first version laid the Benchy on its side
because it scored height alone — and a test of a *wedge* passed, because for a wedge
height alone happens to be right. The fixture that exposed it was the real model through
the window, not the unit tests.

**Second trap.** The fixture box was wound inconsistently (both of its Z faces came out
pointing +Z), so the face search found three faces where a box has six. `candidates` now
prefers `mesh.normals` — what the renderer shades with, so "up" means what it looks like —
and falls back to the cross product only when normals are missing.

**Angles are not glam's Euler order.** `Placement` rebuilds its rotation as
`Rz·Ry·Rx`; `Quat::to_euler(EulerRot::XYZ)` is not that, and using it drew the part in
one pose and sliced it in another. `orient::euler_degrees` inverts our own product by
hand, with a test that every rotation round-trips.

**Verified.** Seven unit tests (face grouping, a slab laid down, a part left alone, a
wedge, empty mesh, the support rule, the Euler round-trip) and, through the window:
`rotate 90 0 0` then `orient` puts the Benchy back upright, standing on the plate,
photographed full size. Two control commands were added to make that checkable:
`orient` and `rotate X Y Z`. Gate: 290 tests.

## D63 — Arrange: shelves, not an optimiser

**The gap.** Two parts on a plate had to be dragged apart by hand, and the plate's own
check then refused the slice for overlapping or for being off the plate. `FEATURES.md` had
this as a notch on the brief's stage 7 ("auto-arrange: not started").

**The layout.** Shelf packing, which is what every slicer's arrange does in practice: sort
by depth (deepest first), fill a row from the plate's front-left usable corner, start a new
row when the next part does not fit beside the last. Not optimal — genuinely packed layouts
are a research problem — but predictable, never overlapping, and it recovers the layout a
person would draw. A 2 mm gap is left between parts: a skirt or brim grows outward, and
parts placed exactly touching fail the engine's bed check with a part-plus-skirt message.

**What it does not do.** It does not rotate parts to fit (that is the auto-orient
question, and doing both at once makes neither explainable), and it does not refuse a part
that is too large for the plate — it gives it a corner and lets the plate's own check say
"does not fit", which is a better message than an arrange that hides it.

**Undo.** Each moved object records the same `SetPlacement` command a drag does, and
`arrange_all` returns how many moved, so "nothing to arrange" is not an undo step. One
honest limit: pressing undo after arranging takes back **one object per press**, because
the command type is per-object. A plate-wide command would be better; it is not worth a new
command variant until something else needs grouping.

**Verified.** Four unit tests: rows without touching (pairwise overlap check plus every part
inside the usable plate), a row that fills starting a new one, the caller's order preserved
although the rows are sorted, and an oversized part still getting a position. Through the
window: load the Benchy, `duplicate`, move the copy to 300,300 (`placement`), `arrange` →
"ok arranged 2 objects", photographed side by side at the front-left corner. Control
channel gains `arrange` and `duplicate`, which is how that was driven. Gate: 294 tests.

## D64 — The plate selector opens a plate menu, and it says what multi-plate is not

**What the selector did.** `Plate 1 ▾` was a static label: a chevron on a control that
opened nothing, the same lie the split pills told before D60.

**What it opens.** A menu with the plate's identity and its actions:

| Row | Hint | State |
| --- | --- | --- |
| `✓ Plate 1` | `350 × 350 mm` | the plate that exists, from the document's bed |
| `Drop to bed` | all objects | live; `place_all_on_bed` |
| `Arrange` | no overlap | live; D63 |
| `Add plate…` | multi-plate | **disabled**: `PLATE_COUNT` is 1 |

**Why not a list of plates.** A list computed from `PLATE_COUNT = 1` is a list of one, and
a tickable row that cannot change is theatre. So the menu offers the things a plate can
have done to it *today* — both of which existed and neither of which was reachable from the
selector — and keeps the row that names the gap. `Document` holds one `Bed`, so
multi-plate is a core change (a plate id on every object plus a plate list in the slice
request), not a menu change; `FEATURES.md` says so.

**The tooling this needed.** Menus are the one part of this interface a screenshot cannot
otherwise reach: nothing here can inject a pointer, so a menu could only be *trusted*, not
seen. The control channel gained `menu plate|slice|export|none`, which is how the menu above
was photographed. Three layout bugs were found by doing it: hints wrapping to two lines,
the list 40 px too narrow for its row, and the plate menu silently sharing the split pill's
width. The hint column is now `whitespace_nowrap` + ellipsis, so a long hint can never push
a row out of its own menu again.

**Verified.** The entries test extended: the plate menu's three rows, which are live, and
why `Add plate…` is not; plus the empty-plate case. A second test asserts the plate
selector reports bounds from its own canvas (a menu with no anchor draws nothing). Gate:
294 tests.

## D65 — Multi-plate, step one: a plate has an id and a name

**What "multi-plate" costs, stated first.** Qt's project holds many plates; each has its own
bed, its own objects, a name, and a lock, and the slice request names which plate it means.
Our `Document` holds *one* `Vec<Object>`, one `selection` and one `Bed`, and forty-nine places
in the core read those fields. So the work is not "a list in a menu": it is a document model
change, and starting it by building a selector over a list of one would be theatre.

**This step.** A plate is now an entity with an identity and a name before it is a list:

- `PlateId::FIRST` (1), `Document::plate_id()`, `Document::plate_name()`,
  `Document::set_plate_name()`.
- The name is metadata: renaming does not bump `revision` (a name does not make a slice
  stale) and is not an undo step (undo reverses edits to the plate, and a name is not one).
  An empty name is refused — a nameless plate is unclickable — and so is an unchanged one, so
  a caller can tell "renamed" from "nothing happened".
- The selector and the plate menu show the name instead of the literal `Plate 1`, which is
  what made the string worth introducing: the name is now shown in two places and would have
  been wrong in both.
- `rename-plate NAME` on the control channel drives it, because a text dialog cannot be
  clicked here. Photographed: the selector reading `Voron intake ▾` and the menu's header
  `✓ Voron intake · 350 × 350 mm`.

**What step two is, so it is not rediscovered later.** Move `objects`, `selection` and `bed`
into `struct Plate { id, name, bed, objects, selection }`, keep `plates: Vec<Plate>` and an
active index, and make the forty-nine call sites delegate to the active plate. `Command`
then carries a `PlateId` so undo stays correct across plates. Then the menu's `Add plate…`
becomes live, `Slice all plates` becomes live (the request names the plate), and `PLATE_COUNT`
becomes `document.plates().len()` — the constant exists precisely so that change breaks the
menus' tests and forces them to grow honestly.

**Verified.** Four tests: a new document has one named plate; renaming trims, leaves the bed
and revision alone and adds no undo step; an empty or unchanged name is refused; two
documents do not share a name. Gate: 298 tests.

## D66 — The docked sidebar is the process page, and the machine is a printed "Printer"

**The owner's report, and what the reference actually says.** "The process settings are the
only changeable settings there; the filament and machine settings are in the gear icon
popups. This is how next-layer does it?" — it is, and `SettingsPanel.qml` states the reason
in its header:

> Process only, as the reference slicers have it. A filament and a machine are edited in
> their own window, because they are their own presets: they carry settings a process does
> not have, they outlive the process in use, and three sets of tabs in one 490 px column
> made every one of them a cramped half-page. The gears beside the Filament and Printer rows
> open those windows.

Its own `activeTab` is the literal `"process"`, and its rows are **Printer**, **Process**,
**Filament** in that order.

**What was wrong here.** The docked page carried a Print / Filament / Printer location strip
and could show any of the three, so the same settings existed twice — once docked, once in
the gear window — and the sidebar read as three half-pages rather than one. The first row was
labelled "Machine", which is the *store's* word, not the one a person uses.

**What changed.**

- The docked page is the process page, always: `show_location` pins it to `Print` unless the
  page is the compact one inside a gear window. The location strip is deleted, not hidden —
  a control with one option is furniture.
- The gear windows keep working as they were: `as_compact(location)` opens that scope's own
  settings, which is where filament and printer belong.
- The first row reads **Printer**. The preset kind stays `machine` (the store's own key, and
  what `presets machine` on the control channel means); only the label a person reads
  changed, and so did the one message that quoted it.

**Verified.** Sidebar photographed at full size: `Printer / Process / Filament` with a gear
each, one description line, search and Reset, then process rows only — no location strip.
Gate: 298 tests.

**What is still not Qt's.** Qt's process page has a strip of process *categories*
(`Print_Infill`, `Print_Supports`, …) above the rows, with a dot on any category holding a
changed setting; ours uses section headings inside the one scroll. That strip is the next
visible difference in this panel, and it needs the category list the page already computes.

## D67 — The process categories, as a strip over the rows

The last visible difference in the docked panel (D66 said so): Qt's process page carries a
strip of the process categories above the rows, with a dot on any category that holds a
changed setting.

- Categories come from the rows the page is already showing, in row order, so the strip and
  the sections inside the scroll can never disagree.
- A chip is `short_group(...)`: `Print_Infill` reads `Infill`, because the location is the
  page; a spaced group (`Bed Adhesion`) is kept whole.
- A **press scrolls** to that section, using the same `LINE_HEIGHT` the windowing already
  depends on — it does not filter. Filtering would change what the page means, and the
  sections are already in one scroll.
- The category the scroll is currently inside is drawn on `surface_high`, the changed ones in
  the accent colour with a dot, so the strip answers "where am I" and "what have I changed"
  without opening anything.

Verified by photograph with `brim_width` changed: `Bed Adhesion •` first and in the accent
colour, the rest in dim text. Gate: 298 tests.

## D68 — Multi-plate, step two (a): the document holds a plate and delegates to it

D65 wrote the rest of the work down: move `objects`, `selection` and `bed` into
`struct Plate`, keep `plates` plus an active index, so the forty-nine call sites in
`document.rs` read the plate instead of the document. This is stage (a) of that: the shape
changes and nothing visible does.

**What changed.**

- `struct Plate { id, name, bed, objects, selection }` with its own `id()`, `name()`,
  `set_name()`, `bed()`, `objects()`, `object()` and `selection()`. A plate is now
  something a document can have several of, not a set of loose fields.
- `Document { plates: Vec<Plate>, active: usize, … }`. Every existing accessor
  (`objects`, `object`, `selected`, `selection`, `select`, `bed`, `set_bed`, `plate_id`,
  `plate_name`, `set_plate_name`) delegates to the active plate; the command apply/revert
  path writes to `plates[active]` directly, and every public signature is unchanged.
- New reads, unused today and needed by the next two stages: `Document::plates()` and
  `Document::active_plate()`.
- `Default` for `Document` is written out rather than derived, because a document with an
  empty `plates` vec would panic on its first read. `Plate::default()` is `FIRST`, named,
  empty — and `PlateId`'s derived `Default` (id 0, which no plate ever has) is replaced with
  `FIRST` for the same reason.
- The invariant is stated where it can be read: `plates` is never empty and `active` always
  indexes it. No `PlateId` in `Command` yet, and no way to add a plate, so nothing can
  actually break it.

**What is deliberately not here.** Stage (b) — `Command` carrying a `PlateId` so undo is
correct across plates — and stage (c) — `PLATE_COUNT` becoming `document.plates().len()`,
`Add plate…` and `Slice all plates` going live. Both are separate stages because each breaks
tests on purpose, and mixing them with a shape change hides which one a failure belongs to.

**Verified.** Every pre-existing test passes untouched; two added:
`the_default_plate_id_is_a_real_plate` and
`the_document_reads_and_writes_through_its_active_plate` (the second asserts each accessor
reads the same plate the mutators write). Gate: 301 passed, 6 ignored — note the count
recorded under D66/D67 (298) was one short of the tree it described; 305 `#[test]` functions
minus 6 ignored is 299 at D67's commit.

## D69 — Multi-plate, step two (b): a command names the plate it edits

D68 made the document hold plates and delegate. This stage is the half that makes undo
correct once there is more than one: **every `Command` now carries the `PlateId` it edits**,
and undo/redo resolve that id instead of using the active plate.

- `Command::SetPlacement/Add/Delete` each gain `plate: PlateId`; `Command::plate()` returns
  it. `index` in `Add`/`Delete` counts positions **within that plate**.
- `reapply`/`revert` look the plate up by id and write to it. Undo is the document's history,
  not a plate's, so the press that takes back a move made on plate 1 usually happens while
  plate 2 is on screen — resolving the id is what makes that land on plate 1 rather than
  quietly doing nothing. Dangling selections are now cleared per plate, by the plate that
  owns them.
- Stage (b) needed something to test against, so the document grew the two operations a
  second plate needs, with no UI attached yet:
  - `Document::add_plate()` — appends an empty plate, hands it a never-reused `PlateId`, names
    it `Plate N`, and **inherits the active plate's bed** (a second plate on the same printer
    is the same size; a plate that fell back to the default bed would slice differently from
    the one on screen). It does not switch the active plate: the caller decides.
  - `Document::set_active_plate(id)` — refuses an unknown id (per-document ids, so a stale
    selector entry cannot point at a plate that is not here) and reports `false` when nothing
    changed.
  - `Document::plate(id)`, `Document::active_plate_index()`.
- **Both bump the revision**, and both are outside undo. The revision is what
  `SlicePanel::is_stale` compares: a result computed for plate 1 shown while plate 2 is open
  is exactly the trap that check exists to catch, so switching plates has to make it stale;
  adding a plate changes what `Slice all plates` would produce. Undo reverses edits *to* a
  plate, and neither a plate's existence nor which one is on screen is one. This is why no
  plate removal exists yet: dropping a plate would have to drop its commands with it, and
  that is a separate decision.

**Verified.** Six added tests: a new plate gets its own objects and the same bed; a switch is
refused when it changes nothing or names an unknown plate; each plate keeps its own
selection; undo of a move made on plate 1 lands on plate 1 while plate 2 is active (and redo
returns it); undoing a delete restores into its own plate rather than the active one; ids are
unique and names numbered. Every pre-existing test passes unchanged. Gate: 307 passed, 6
ignored. Driven live on the fixture (`tools/nl-cockpit`, Benchy): open, move, drop to bed,
slice → `161 layers · 3.32 m filament`, arrange, duplicate, and the panel reports the slice
stale after the duplicate. Two *plates* is still model-level only — no menu can add one until
stage (c).

## D70 — Multi-plate, step two (c): the plate list, and `PLATE_COUNT` is gone

D65's step two ended with the menus. The constant existed so that this stage would break its
tests rather than pass quietly, and it did its job; it is now deleted and both menus read
`document.plates().len()`.

**The selector opens a list, not a menu.** Qt's `plateSelector` opens `plateList`: one row per
plate (`name`, hint `active`/`locked`, the active one marked), then a rule and
`Plate options…`. That is what keeps fourteen plates down to one control on the bar. Ours
matched the shape but not the content — the old menu drew a single header row for a list of one
— so:

- `PlateListRow` / `plate_list_rows(document)` build the list **from the document**, the way
  the process category strip is built from the visible rows (D67): the list cannot disagree
  with what the window is working on. There are no object counts in it: Qt's list is for
  choosing a plate, not a table.
- Pressing a plate calls `Document::set_active_plate`, which refuses an unknown id and bumps
  the revision (D69). The window also clears the preview, because a toolpath belongs to the
  plate it was sliced for. Qt clears its selection, measure and paint modes on a switch for the
  same reason; ours keeps a per-plate selection instead (D68) and does not need to.
- `Plate options…` opens the plate's own actions, anchored where the list was, as Qt does.
- `Add plate…` is **live**: `Document::add_plate` + switch, which is Qt's `addPlate()` —
  "added plate N". Adding an empty plate to an empty document is allowed; the row is not
  gated on there being objects.
- The toolbar's `+` in the plate cluster now adds a plate, which is what Qt's `add` button
  means ("Add a build plate"). It used to open the file dialog; opening a model is File ▸
  Open, and it stays there.
- The options menu's old header row (`✓ name · W × D mm`) is deleted: the list above it says
  the name better, and Qt's options menu has no header.

**`Slice all plates` is still disabled, and now says so honestly.** The count is real, so its
reason changed from "only one plate" to **"not built yet"** when there are two or more. Qt
slices every plate in one run and keeps a G-code path per plate (`SliceController::m_plateGcodes`),
reporting a combined total; this panel holds one result, one preview and one save path. That is
the next stage, not a row to switch on.

**Verified by photograph** (`tools/nl-cockpit`, full size, empty workspace, Benchy on plate 1):
`plate add` ×2 → the selector reads `Plate 3 ▾`, the list shows `Plate 1`, `Plate 2`,
`✓ Plate 3  active`, `Plate options…`; the options menu shows `Drop to bed`, `Arrange`,
`Add plate…` with `+` live. Switching back with `plate 1` puts the Benchy, its title and the
tool rail back and the status line reads `3DBenchy.stl · 60 × 31 × 48 mm`; the empty plate
shows the long-standing placeholder cube and "No objects on the plate". Control channel gained
`plate add`, `plate N` and `menu plate-options`, and `state` gained `plates`, `plate` and
`active`. Two UI fixes from the captures: hints elided mid-sentence at 300 px ("every object
on the…", "batch slicing…"), so they are three words each now.

**Verified by test.** Two added: the list is every plate, the active one marked, then the
options row under a rule; adding switches and choosing back switches again. The menu test now
pins the new reasons, and the control tests pin the two new verbs. Gate: 309 passed, 6 ignored.

**What is still not Qt's, in the order it should be fixed.** (1) `Slice all plates` needs
per-plate results and files — its own stage. (2) The options menu is still ours (drop to bed,
arrange, add) rather than Qt's (rename, duplicate plate, lock, clear, delete); rename needs a
text prompt, delete needs the plate removal D69 postponed, and lock touches every edit path.
(3) The toolbar cluster's copy/delete icons act on the selected object while Qt's act on the
plate (clone, lock, delete); until (2) lands they stay as they are, and this note says so.

## D71 — The footer comes back, and it carries the result rather than the toast

D57 corrected D55's reading of the reference frame: the Qt application has a 64 px footer in
every mode, above a hairline, empty until there is something to say. This is stage 9b putting
ours back, in `FooterBar.qml`'s shape.

**What is there.** A 64 px row under the sidebar and the viewport, full width, with a hairline
above it, `Metrics::FOOTER_HEIGHT = 64` (the token file had the number but no constant — its doc
comment had drifted onto the sidebar width). Left, in Qt's order: `Slicing…`, else the last
error in the error colour, else the cost line, else nothing. Right: `48.00 mm Z`, only when the
preview has layers, right-aligned in Qt's 92 px cell.

- The cost line is `~44 min  ·  8.9 g  ·  161 layers  ·  54193 moves  ·  6152 ms` — Qt's parts
  and Qt's separator. The estimate keeps the wording the panel already used (`~44 min`,
  `~1.2 h`) instead of inventing a second spelling of the same number.
- **Grams are computed, not guessed.** HFW's verifier reports the deposited volume; mass is
  volume × the material's density, which the filament preset spells as `filament_density`
  (the overrides win over the preset). No density, no grams part: assuming PLA's 1.24 would be
  wrong for every other material, and this is a number a person reads as a fact.
- **The toast is transient messages only.** It used to fall back to the slice panel's status
  line, which meant the cost appeared in the toast *and* the panel — stage 9b's own "once, not
  twice" test. `status_toast` now shows `notice` and nothing else; the panel's own row keeps
  its summary, which is a different surface.
- Qt draws this line bold at caption size; so does this, and the layer Z is bold in the text
  colour while the status is dim (Qt: `textSecondary`).
- Staleness is ours, not Qt's, and it is a suffix (`… — stale`) in the normal colour: a result
  that is real but no longer describes the plate is not a failure. An error and a cancellation
  are, and they take the error colour.

**Verified by photograph.** Full size, empty workspace: the 64 px row with its hairline, empty
before the first slice; after slicing the Benchy, `~44 min · 8.9 g · 161 layers · 54193 moves ·
6152 ms` on the left and `48.00 mm Z` on the right, the cost line appearing once. **Verified by
test.** Two added: the footer is empty and the toast has nothing to say before a slice (and the
toast says exactly the notice after one), and a real slice produces Qt's five-part cost line
with the demo filament's density. Gate: 311 passed, 6 ignored.

**One thing the frame cannot settle, stated rather than guessed.** Qt's `estimatedTime` string
comes from its own controller; this application's estimate is HFW's report, so the two numbers
will not be identical for the same model. Same shape, same units, different estimator — that is
a property of the engine, not of the footer.

## D72 — Stage 9c, part one: the pages are Qt's, from `settings-layout.json`

The panel used to sort 383 rows by HFW's location, then HFW's category, then name — the
engine's own data model (`Print_Infill`, `Filament_Cooling`). Qt shows 352 of them in 8 / 8 / 7
pages named after the part being printed (`Surface`, `Structure`, `Motion`, …) with sections
inside them. That mapping is a data file, so it is copied, not re-derived (`docs/HARVEST.md`):
`~/dev/NextLayer/src/qt/assets/settings-layout.json` → `crates/nextlayer-hfw/assets/settings-layout.json`.

- **`nextlayer_hfw::layout`** parses it once, leaks the result, and hands out `&'static`
  `Page`/`Section` with the layout's own order. `layout::pages("process")` is the strip;
  `layout::place_of(name)` is the page and section a setting is drawn in;
  `layout::tab_for_location("Print")` is `process`.
- **The layout decides, not the location.** Ten settings HFW files under `Engine` and one
  under `Printer` are drawn on process pages — `elefant_foot_compensation` is
  `Surface › Precision` — so the panel asks the layout, never the row's own location.
- **The strip over the rows is the page row now.** D67 drew HFW's categories there and made a
  press scroll the page, because there were no pages to switch to. The layout is what changed
  that: the entries are the eight pages, a press switches page and starts it at the top, and a
  page holding a changed setting carries the accent dot. That is Qt's `TabStrip` +
  `categoryEntries()`.
- **Sections are the layout's**, drawn caption-bold over a hairline, and the page builds its
  lines from the page's sections, so the order on screen is the order in the file.
- **Search still reaches everything**, including the thirty-one settings the layout places on
  no page (`Engine only`, per-object and per-volume rows, `nozzle_diameter`): a search result's
  heading is the path (`Surface › Layer height`), and a setting with no page names its surface
  location instead. Qt's own filter searches the whole tab; this keeps a setting from becoming
  unreachable when the layout files it nowhere.
- **The gate is the file's own check**, in Rust: every name the layout publishes exists in the
  engine's surface (352), no setting is drawn on two pages, and the settings the layout places
  nowhere are **named one by one** in a test — so a setting added to the engine fails the gate
  instead of vanishing from every page. Counts are pinned: 8 / 219, 8 / 68, 7 / 65.

Verified by photograph: the strip reads `Surface Structure Motion Support Adhesion Multi-tool /
Output Advanced`, the scroll opens on `Layer height` with `First layer height 0.24 mm or %`, and
after `set brim_width=7` the Adhesion chip is drawn in the accent colour with its dot. Gate: 319.

## D73 — Stage 9c, part two: the row is Qt's 227 × 38 cell

- The control is one bordered **227 × 38** cell (measured in the reference frame; it was a
  216-wide, 30-tall field before), `− value unit +` inside it, value right-aligned, unit in the
  muted tone, border `edgeStrong` while the row is being typed into.
- **A boolean is a checkbox**, 20 px square, accent-filled with a tick when set, and a press is
  the whole edit — a `bool` row no longer opens a text editor at all. Qt draws that with
  `Toggle`; the square is the shape the spec measures.
- **A `FloatOrPercentage` row names both units**: the suffix reads `mm or %` (Qt's `unitPair`),
  because the number itself says which one it is — `120%` is a share, `0.42` a quantity.
- **The label is bold caption with `line_clamp(2)`**, as Qt's `SettingsTree` draws it: some names
  are a sentence and cutting them at the ellipsis makes two settings look alike. Rows keep the
  fixed 40 px pitch, so two lines fit inside one line of the list — that is what lets the page
  build only the rows on screen.
- **A value is the text colour, or the accent once it differs from the preset.** It used to be
  dimmed when the preset did not spell the setting out; that signal is this application's own,
  and it made an ordinary row look disabled beside its neighbour.
- **Known gap, recorded rather than faked:** Qt draws an enum as a combo with `▾`. HFW's
  surface publishes no vocabulary for one, so a combo would open an empty list; those rows stay
  a text cell until the engine can enumerate the choices.

Verified by photograph at full size (the rows above, and the accent dot on the Adhesion chip
after a change), and the chain to the G-code measured in two halves: `a_press_writes_the_new_
value_as_an_override` proves the stepper and the checkbox write an override, and a headless run
`--set layer_height=0.3 --slice --save-gcode` writes a file whose Z values step 0.240, 0.540,
0.840 … (161 layer changes, 162 distinct Z heights — the first layer is the profile's own).
Gate: 319 passed, 6 ignored.

## D74 — Stage 9c, part three: the page row is one row, as Qt's is

The last difference inside the settings panel's chrome. Qt's `categoryRow` is **one** row: the
page strip, or the search field while searching, and a tail at the right end holding `N changed`
and the glyph buttons (revert, search, list). This panel had the search field permanently above
the strip and a "Reset" chip beside it, plus a bar under the scroll saying
`every value is the preset's · applies to the next slice` with a second reset chip.

- **One row now.** `SettingsPage::top_row`: the strip (`flex_1`, still wrapping to two lines for
  the eight process pages) or the search field in its place, then the tail.
- **The magnifier swaps the field in and out** instead of the panel paying a line for it all the
  time. Escape puts the strip back and clears the query, which is Qt's
  `Keys.onEscapePressed`. `search TEXT` on the control channel opens it too — that channel is
  how this panel is photographed, so it must reach the same visible state as a press.
- **`N changed` and the revert glyph describe the same set**: the settings the layout draws on
  this scope's pages (`changed_in_tab`), which is Qt's `modifiedCount(tab)` / `resetTab(tab)`.
  Resetting by *location* would be a different set — ten engine-located settings are drawn on
  process pages — and resetting *everything* would silently undo a filament change made in a
  gear window. There is a test for exactly that.
- **The panel's bottom bar is deleted.** Qt has no such line and no second reset; the count in
  the row is what tells you something changed. `SettingsPage::revert_all`,
  `revert_location` and `SlicePanel::{reset_all_overrides, reset_location}` went with it rather
  than sit unused.
- **The tail's third button is left out.** Qt's `list` glyph opens the object drawer, which is
  stage 11 and does not exist here; a glyph that opens nothing is the sort of control this
  project keeps refusing to draw.

**Verified by photograph** at full size: the strip on one row with the tail at its right; after
`set brim_width=7`, `1 changed` in the accent colour with the revert glyph enabled beside it and
`Adhesion` carrying its dot; after `search brim`, the field in the row's place and the results
headed `Adhesion › Brim` with the changed row in the accent colour. **Verified by test**: the
magnifier opens and closes the field (query cleared, focus back on the rows), and the count plus
the revert glyph cover the same set — a change on an unplaced setting survives a revert. Gate:
321 passed, 6 ignored.

**Process note, recorded because it costs real time.** This stage was iterated with plain
`cargo check/test -p nextlayer-desktop` and measured once with `tools/nl-build gate`; the project
rules now say that is how to work. The memory-capped scope is for heavy builds, not for the edit
loop, and the gate is a once-per-change measurement rather than a compile step.

## D75 — Stage 9d, part one: the preview legend, and hiding a line type reaches the beads

9d is four pieces of chrome (legend, layer slider, moves slider, G-code window). This is the
legend, because it is the one that changes what the picture *means*: Qt's card is how a person
asks "what is this colour, and what did it cost".

- **Placement and width** follow the spec's `rightStack`: `min(430, 0.46 × viewport)`. A fixed
  430 px covered a half-tiled window completely — caught by the first capture, where the card
  was as wide as the viewport it sits over.
- **Rows are the line types the slice actually printed** (`ToolpathState::role_stats`), in the
  role order the rest of the application uses: swatch, name, `%`, `Usage` (`21.29m 2.80g`),
  and a filled/hollow dot for shown/hidden. Volume is the **beads' own geometry** — length ×
  width × layer height — so the row and the geometry cannot disagree about what is on screen;
  mass is that volume × the filament preset's density, the same arithmetic as the footer.
- **Hiding a row changes the picture.** The legend sets a flag per role; the viewport passes
  those flags down and `Scene::push_toolpath_roles` skips the beads of a hidden role. The two
  draw paths share one `push_bead`, so the filter cannot drift from the plain path. Verified in
  the window, not only in the model: hiding `Outer wall` and `Inner wall` turned the Benchy
  from orange to the blue of its top surface and the green of its sparse infill.
- **Totals** are Qt's rows: Total filament (`3.35 m   8.85 g`, the panel's own grams — the
  legend printed `3.68 g` until the missing `/1000` between mm³ and cm³ was caught in a capture),
  Cost (`—`: this application has no price for a material), Prepare time (the slice's own
  `elapsed_ms`, where Qt prints a constant `<1s`), Model printing time and Total time from the
  verifier's estimate.
- **A control verb was added to photograph the press**: `legend "Sparse infill"` toggles a role
  by its label, because nothing here can inject a pointer and a legend whose press cannot be
  seen working is a claim, not a result.

**What is deliberately not here, and why it is a stage of its own.**

- **No colour-mode combo.** Qt's combo offers `Feature type` and further modes whose rows are
  numeric bands (speed, flow, layer time). The toolpath carries no per-move speed, flow or time,
  so every other mode would be an empty list. The header prints `Feature type` as a label rather
  than drawing a control that opens a list of one.
- **No `Time` column.** Qt's legend has one; HFW's toolpath has no per-move time, and the total
  comes from the verifier's estimate. A time column would have to invent a distribution. `%` is
  the share of filament (mass, or length when the material has no density), stated here so the
  number is not read as a time share.
- **The layer slider (range, markers), the moves slider and the G-code window** need state the
  preview does not have yet: a layer *range* with two handles and the G-code's markers, a
  current move index with a "show from here" rule, and the numbered G-code text. Each is its own
  piece of the same stage.

**Verified.** Legend photographed at full size (`Bridge 1.2% 874mm 121mg` … `Total filament
3.35 m 8.85 g`, `Prepare time 6372 ms`), and the hide-in-the-window capture above. Tests:
`role_stats` reports each role's length, volume and bead count in role order; hiding keeps the
numbers and marks the row; `a_hidden_line_type_is_not_drawn` proves the geometry filter; the
legend's `clock`/`length`/`mass` formatting is pinned to `PreviewLegend.qml`'s own rules
(`3h25m`, `273mm`, `818mg`). Gate: 325 passed, 6 ignored (core 60, desktop 134, hfw 55,
render 31, viewport 45).

## D76 — Stage 9d, part two: the layer slider, and a range the renderer honours

Qt's `LayerSlider` is a vertical track with two handles on the viewport's right edge, a
`RANGE / ALL / 1 LAYER` chip above it, and each handle carrying its layer. This is that, with
the range reaching the geometry.

- **State** — `ToolpathState` holds `first_layer`, `last_layer` (0-based) and a `LayerMode`.
  `set_first_layer` stops at the upper handle, `set_last_layer` stops at the lower one and at
  the last layer there is, and either move makes the mode `RANGE`, because the chip is a
  shorthand for where the handles are and cannot keep saying `ALL` once they have left the
  ends. `cycle_layer_mode` walks `RANGE → ALL → 1 LAYER → RANGE` as Qt's chip does, and `ALL`
  puts the handles back at the ends while `1 LAYER` collapses them.
- **The renderer draws a band, not a prefix.** `Scene::push_toolpath_roles(toolpath, first,
  last, roles)` skips beads below the lower handle as well as hidden line types, so the picture
  is the part between the handles — the 20–40 capture shows that slab of the Benchy alone.
- **The status line follows**: `Toolpath: 20-40 of 161 layers · 44k beads · … · top 11.94 mm`,
  and the footer's `mm Z` is the cut, so the two cannot disagree.
- **The control** is a 132 px column at the right edge, `top: 10%`, `height: 80%` capped at 560:
  the 74 × 24 chip (accent for `ALL`/`1 LAYER`, plain for `RANGE`, as Qt colours it), a 5 px
  track with the accent segment between the handles, two 19 px knobs, `Layer N` beside each —
  the upper one with `29.94 mm` under it. The legend moved left by the slider's width, which is
  what Qt's `rightInset` does.
- **A press on the track moves the nearer handle, and a drag keeps moving it** (the mouse-move
  handler only acts while a button is held). This is the one path in the stage the gate cannot
  exercise — nothing on this machine can inject a pointer — so it is stated as untested rather
  than photographed, and everything it calls (`set_first_layer`/`set_last_layer`) is tested.
- **Verbs, because a press cannot be simulated**: `layers 20-40`, `layers all`, `layer-mode`
  (cycles the chip). The slots between them and the UI are the same setters.
- **Two fixes the captures found, recorded because both were invisible in the model**: the two
  label lines were drawn on top of each other (text-only boxes inside an absolutely positioned
  parent measured to nothing — they need explicit heights), and the `29.94 mm` detail was drawn
  at 12 px in `text_muted`, which is unreadable over the viewport; it is 14 px `text_dim` now.

**What is still missing from 9d, and why.** No marker ticks on the track: this project has no
layer-marker model (Qt's come from `PlateDocument.layerGcodeMarkers`, the custom G-code, pause
and tool-change markers), so there is nothing to draw. The **moves slider** (`Move 1-555 / 555`)
needs a current-move index and a "show moves up to N" rule in `push_bead`. The **G-code window**
(330 px, numbered lines, current line boxed) needs the slice's G-code text in the panel and the
move→line map. Both are separate pieces of the same stage.

**Verified.** Slider photographed at full size in `ALL` (Layer 161 · 48.00 mm) and after
`layers 60-100` / `layers 20-40` (RANGE chip, accent segment between the handles, the band alone
in the viewport, `top 11.94 mm` in the status line). Tests: the range clamps at both handles and
at both ends; the chip cycles as Qt's does; `handle_top`/`layer_at`/`handle_at`/`progress_pair`
pin the geometry (a press at the midpoint of a 400 px track is layer 80 of 160, out-of-bounds
presses clamp, a one-layer toolpath does not divide by zero). Gate: 328 passed, 6 ignored
(core 60, desktop 137, hfw 55, render 31, viewport 45).

## D77 — Stage 9d, part three: the moves slider, scrubbing a layer one extrusion at a time

Qt's `MovesSlider` sits along the bottom of the viewport and walks the moves *inside the cut
layer*, which is what the layer slider cannot do: one layer of a Benchy is 371 moves, and "which
extrusion went where" is a question about one of them.

- **State** — `ToolpathState` gains `first_move`/`last_move`, 0-based offsets inside the cut
  layer. A layer change resets them: another layer has its own moves, and keeping the old
  indices would restrict the new layer by luck. `cut_move_range()` returns `None` while the range
  covers the whole layer, so "all of it" is the absence of a restriction rather than a range that
  happens to span it.
- **The renderer draws it** through the same `ToolpathView` as the layer band: a bead is skipped
  when it is on the cut layer and outside the move range. Layers below the cut are drawn whole —
  they are the print so far.
- **The control** is a horizontal track along the bottom, from the viewport's left margin to the
  layer slider's edge: 5 px track, accent segment, two 15 px knobs, and `Move 40-120 / 371` above
  its right end. A press moves the nearer handle, a drag keeps moving it — the same code path as
  the layer slider, and the same caveat: a pointer cannot be injected here, so the drag is
  untested and the setters it calls are.
- **Verbs**: `moves 40-120`, `moves all`, and `layer 60` (cut at a layer directly — dragging the
  upper handle's equivalent, and what the G-code window needed to be photographable).
- **No ticks per move.** Qt draws one hairline per move on the track; with 371 moves across
  ~1200 px that is a texture rather than information, and the accent segment already says which
  span is drawn. Recorded as a deliberate difference, not an omission.

## D78 — Stage 9d, part four: the G-code window

330 px, header `</> G-code` with a chevron, numbered monospace lines, and the line that starts
the cut layer boxed — Qt's `GcodeWindow`, over the file the verifier accepted.

- **The text is the result's own G-code**, so what the card shows is what a save writes; it is
  not re-rendered from the toolpath.
- **The map is the writer's `;LAYER_CHANGE` markers**: `SlicePanel` records their line indices
  once, when a result arrives (`layer_change_lines`), and `layer_line(n)` answers "where does
  this layer start". HFW's result carries no move→line table, so **the box marks the layer's
  marker, not the current move** — Qt's window can box the move because its controller keeps
  that map. Saying "this is the line for this move" without one would be a highlight with no
  source, which is the sort of thing this project keeps refusing.
- **Six lines from the marker**, with a footer reading `layer 60 · line 35683 of 70939`. The
  first draft showed fourteen and pushed the card into the camera cluster below, clipped — a
  capture, not a review.
- **One column with the legend**, as Qt's `rightStack` is: the card used to be placed against the
  window's bottom on its own and disappeared behind the legend. The column is `min(430, 0.46 w)`
  wide and stops 130 px above the bottom, which is where the camera cluster lives.

**Verified.** Photographs at full size: the moves slider at `Move 40-120 / 371` with the cut at
layer 60 (`17.94 mm`) drawing only that span of that layer; the G-code window with `35683
;LAYER_CHANGE` boxed and its footer naming the line. Tests: the move range clamps to the cut
layer and resets when the layer changes; the slider's geometry (`moves_x`, `move_at`,
`moves_handle_at`) is pinned like the layer slider's; after a real slice the first and second
layer markers are in file order and the line at a marker reads `;LAYER_CHANGE`. Gate: 331
passed, 6 ignored (core 60, desktop 140, hfw 55, render 31, viewport 45).

**What is left of 9d**: the per-move box in the G-code window (needs a move→line map that HFW
does not produce), and the marker ticks on the layer track (needs a layer-marker model that this
project does not have). Both are recorded here and in `docs/FEATURES.md` rather than drawn
disabled.

## D79 — Stage 10, part one: `Slice all plates`

The row has been in the `Slice plate ▾` menu since D55, disabled with the reason "not built
yet". It is live now, and the panel is no longer one result wide.

- **The panel holds a list.** `Done { plates: Vec<PlateSlice>, current, totals, .. }`: one entry
  per plate of the run, in plate order, each with its own result and its own `;LAYER_CHANGE`
  map. `current` indexes the plate the window reads, and `result()`/`layer_line()`/`gcode_lines()`
  go through it — so everything that read "the result" kept working while gaining a plate axis.
- **A batch is one snapshot per plate, sliced in sequence on one thread.** HFW slices whichever
  plate is active in the document it is handed, so `start_all` clones the document, sets each
  plate active in its own copy, and the worker walks them in order. Sequential on purpose: two
  Benchys at once on this machine is two planners competing for the same cores, and the second
  one's progress would make the first one's look stuck.
- **Empty and off-bed plates keep their row.** Qt skips an empty plate silently inside `sliceAll`
  and counts it out; a row that says "nothing to slice: the plate is empty" is a better answer to
  "why is plate 2 missing from my file". A batch where *nothing* can be sliced never starts a
  thread and reports `Slice failed: every plate is empty`, which is Qt's wording.
- **The numbers are totals.** `Totals` sums layers, moves, grams and seconds across the plates
  that sliced, and the footer's cost line switches to the totals form for a batch, ending
  `· 4875 ms · 2 of 2 plates`. The single-plate footer line is unchanged.
- **The sentence goes to the toast.** Qt prints `Sliced all 2 plates: 322 layers, 108386 moves,
  17.7 g` in its footer; this application's footer line is the cost, so the sentence is emitted as
  `PanelEvent::Sliced` and the window puts it in the toast — where "opened 3DBenchy.stl" already
  lives. The toast's 460 px cap elided it at `17…`, which is a number nobody can read, so it is
  560 px now.
- **Switching plates adopts a batch's entry** (`SlicePanel::adopt_plate`): the preview shows that
  plate's toolpath and the footer its numbers, instead of the cleared viewport an unsliced plate
  gets. `select_plate` only clears when the batch has nothing for the plate you switched to.
- **Control verbs**: `slice-all`; `state` reports the batch's summed sentence.

**Verified.** Two plates, a Benchy on each, full size on workspace 3: the menu offers
`Slice all plates — every plate`, the run reports `Sliced all 2 plates: 322 layers, 108386 moves,
17.7 g` in the toast, the footer reads `~1.5 h · 17.7 g · 322 layers · 108386 moves · 4875 ms ·
2 of 2 plates`, and switching to plate 1 keeps a 161-layer preview instead of emptying it.
Tests: two plates both slice and the totals are their sum; an empty second plate is skipped with
its reason while the first slices (`Sliced 1 of 2 plates`); two empty plates start no thread; the
window follows `adopt_plate`. Gate: 334 passed, 6 ignored.

**Still open in stage 10**: the plate options menu (rename, duplicate, lock, clear, delete — Qt's
four, of which this menu has drop/arrange/add), and the unsaved-changes guard plus the shortcut
map.

## D80 — The viewport draws every plate, four to a row

A second plate used to be invisible: the viewport drew the active plate's bed and the active
plate's objects, so `+` added a plate nobody could see. Qt draws them all — `PlateDocument::
plateOffset` lays plates out **four to a row**, a bed-plus-40 mm step, with the active plate at
the origin so the camera never moves when a plate is added — and the owner's report was exactly
that difference.

- **`Document::plate_offset`** is Qt's function, ported with its comment: `(bed + 40) * (column
  difference, row difference)`, four columns. A long line of beds runs off screen at the fifth.
- **The renderer gained an origin**: `Scene::stage_at`, `push_stage_at`, `push_bed_at`,
  `push_grid_at`, `push_axes_at`. The bed and grid are generated at the origin and translated,
  so the existing geometry (rounded outline, bevel, UVs for a printed bed) is untouched.
- **The viewport draws the active plate's stage (with axes) and one stage per other plate**, then
  every plate's objects: the active plate's with the selection and off-bed colours, the others
  plain. Only the active plate's objects are pickable — Qt's rule too; its gesture for another
  plate is a double-click on the bed, and pressing the number badge, both of which switch plates.
- **A number badge per plate**, drawn in the window over the projected corner nearest the viewer
  (Qt writes `1`, `2`, … onto the bed with a matrix; ours is 2D over the same spot, which needs
  no text in the 3D pipeline). The active badge is accent, the others surface; a press emits
  `ViewportEvent::PlateSelected` and the window switches, so the preview and the slice panel's
  per-plate result follow (D79). No badges for a single plate: a number that only ever reads "1"
  is chrome.
- **Not done**: Qt's per-plate action decals (duplicate/lock/delete drawn on each bed's corner)
  and its double-click-a-bed switch. The menu and the badge do both jobs; recorded rather than
  faked.

**Verified.** Two plates, a Benchy on each, full size: both beds with their grid, plate 2 at the
origin, badges `1` and `2` at the front corners with 2 accent. Test: the document's offsets are
four-to-a-row with the active plate at the origin and re-centre when the active plate changes; the
viewport's scene grows a bed and draws a bed at the negative offset, and the active plate's
objects at the origin.

## D81 — The plate options menu, Qt's five, and the lock

The menu carried drop / arrange / add. Qt's `plateMenuEntries` is `Rename plate…`,
`Duplicate plate` ("keeps objects"), `Lock plate`/`Unlock plate` ("read-only"),
`Clear the plate` ("keep it"), a rule, `Delete plate` (disabled at one plate). Those five come
first now, in that order, with a rule before this application's three.

- **Core first**, because a menu row over a missing operation is a lie: `rename_plate`,
  `duplicate_plate`, `clear_plate`, `remove_plate`, `set_plate_locked`, `plate_locked`.
  - `duplicate_plate` copies the objects with **new ids** and switches to the copy — Qt's
    `duplicatePlate` does both, and duplicating is the start of editing the copy.
  - `clear_plate` is **one** `Command::ClearPlate` carrying the objects and their indices, so
    undo puts all of them back in one press; Qt pushes one undo step for the same reason.
  - `remove_plate` refuses the last plate (a document always has one) and a locked plate, and
    **drops that plate's undo entries**: a command naming a plate that no longer exists would
    silently no-op, and an undo press that does nothing is worse than one not offered. The
    revision moves, because `Slice all plates` would produce something else now.
  - Plate-list changes are **not** undoable in this model (adding one never was, D68); edits
    *to* a plate are.
- **The lock is the document's**, not the window's: `Plate::locked` and a guard at the funnel
  every edit goes through — `set_placement` — plus `add_placed`, `delete`, `duplicate`,
  `arrange_all`, `clear_plate`, `remove_plate`. Qt's `refuseOnLockedPlate` sits at the same
  places (import, add shape, move, remove, centre, drop, clear, remove plate). A lock bumps the
  revision because the project file changes; it is not an undo step, because undoing an edit is
  not undoing a lock.
- **The prompt**: Qt's `textPrompt` is a modal card with a text field. Ours is `NamePrompt`, a
  new entity with the same field rules as everything else (`text_field::typed`: Enter accepts,
  Escape cancels, an empty name is refused with a reason), rendered centred over a dimmed window
  and focused on the next frame — `render` is the only place with a `Window`, so opening the
  prompt from a control verb sets a flag rather than pretending it has one.
- **The plate list row says `locked`** instead of `active` when both are true: the hint is one
  elided line and a read-only plate is the fact that changes what a click does.
- **Control verbs**: `plate-lock on|off|toggle`, `plate-duplicate`, `plate-clear`, `plate-delete`,
  `rename-prompt`, and `state` reports the name the document holds.

**Verified.** Full-size: the options menu in Qt's order with Qt's hints; the rename prompt
pre-filled `Plate 2` with Cancel/Rename. Tests: the menu's rows and their disabled states
(including a locked plate's), the four operations against a real document (rename sticks, a
locked plate refuses an object, duplicate makes a new plate with new ids and switches to it,
delete refuses the last plate), and the prompt path end to end — the shell opens it, it emits,
the subscription renames the plate it was opened for.

**Still open in stage 10**: a project file that holds **several plates and their locks** — today
`save_project` writes one HFW plate, so `reopens with both plates and their locks` cannot be
true yet — the unsaved-changes guard, and the `?` shortcut table.

## D82 — A project holds every plate, its name and its lock

Stage 10's done-when is "a two-plate project saves, reopens with both plates and their locks".
`save_project` wrote **one** HFW plate, so that sentence could not be true, whatever the UI said.

- **The container is a zip**: `meta.json` (version, active index, one entry per plate with its
  name and lock) plus **one HFW project per plate** in `plate-1.3mf`, `plate-2.3mf`, … Each
  plate's payload is still HFW's own format — nothing about a single plate is invented here, and
  HFW can read any one of them — so this adds only the list around them and needs no change in
  HFW. That is why the change lives in `nextlayer-hfw::project` rather than in the application:
  it is about the file format, not about the window.
- **An empty plate keeps its row** with no payload: Qt saves empty plates too, and a project that
  silently dropped one would renumber the plates after it.
- **Opening decides by content, not by name**: both this container and a bare HFW project are
  `.3mf` zips, so `open_any` looks for the manifest. A bare project still opens (every save
  before today is one), and a plain 3MF mesh still falls through to the importer.
- **Opening a container replaces the plate list** (`Document::load_plates`): names, locks,
  placements and the per-plate grouping, with the history cleared, because an undo entry that
  named an object from the old document would point at nothing. Adding the plates one by one to
  whatever was open would be a merge nobody asked for.
- **Still one bed per file, not per plate**: the bed comes from the profile, and a reopened
  project takes the profile's bed on the first adoption, not the bed it was saved on. Qt stores
  the bed with the plate; that is the next gap in this area and it is recorded rather than
  papered over.

**Verified.** Two Benchy plates, the second renamed `Voron intake` and locked, saved from a
running window: `meta.json` carries both names and the lock, `plate-1.3mf` and `plate-2.3mf` are
there, and reopening the file in the app comes back with two plates and both Benchys. Test: save
two plates with a lock, reopen, and check names, locks, counts and that `load_plates` restores
them.

## D83 — The plates' furniture lies on the bed, as Qt's does

The owner's report: in the Qt application each plate carries **its name above the back edge and a
column of buttons down its right edge**, all lying flat in the bed's plane; here a plate had only
a number badge, upright, over a corner. This is that difference, closed.

- **Qt's geometry, in Qt's numbers** (`plateChrome` in `Viewport.qml`): `iconScale =
  max(0.7, min(depth/200, width*0.2/22))`, `iconSize = 16 * scale`, `nameHeight = 9 * scale`,
  `gapLeft = 3`, `gapTop = 6`, `gapY = 5` (all scaled), the six buttons hanging from the back-right
  corner one icon plus a gap apart, the number at the front-right, and the decals lifted
  `0.25 mm` off the bed so they are not coplanar with it.
- **The quads are in the scene, not over it**: `Scene::push_plane_rect` writes a rounded rectangle
  into the ground plane, so the model can stand in front of the furniture instead of the furniture
  always being on top — Qt's `BedQuad`s are in the scene for the same reason. The fill is the
  bed's own colour lifted 10%: a flat white plate over a dark bed read as six holes, which the
  first capture showed.
- **The buttons are Qt's six, in Qt's order**: delete, auto-orient, arrange, lock/unlock, the plate
  menu, add. `Delete` is drawn dimmed at one plate ("the last plate cannot be removed"), the lock
  glyph flips to `lock_open`, and each acts on **the plate it is drawn on** — `lock`, `delete` and
  `add` directly; `orient` and `arrange` switch to that plate first, because everything they mean
  here is about the active plate and the switch makes that visible.
- **The name is the plate's control**: pressing it switches to that plate (pressing the active
  plate's name is where a rename will hang; today the menu row opens the prompt).
- **Glyphs are upright, the quads are flat.** Qt maps a rendered item onto its quad with a
  matrix; GPUI's `div` takes no transform and its `TransformationMatrix` is only reachable from
  `Svg` and `paint_svg`, so text *in* the plane is not available here. The furniture lies on the
  bed and the letters stand on it — the picture reads as Qt's, and the difference is this
  sentence rather than a surprise.
- **Hidden in preview mode**, as Qt hides its chrome (`visible: root.mode !== "preview"`).

**Verified.** Full size, two plates, one renamed: each bed carries its name strip and its six
buttons on the plate's plane in the plate's own tone, the active plate's name is accent, numbers
sit at the front corners, and the whole furniture disappears in preview mode. Tests: a
single-plate document has one name and six buttons and no number; two plates have two names, two
numbers, twelve buttons, exactly one plate's worth accented and no two names on one spot; and the
six buttons act on their own plate (lock, refuse-delete-when-locked, delete, add).

## D84 — Hygiene: no machine paths, a generated docs index, and CI

WP-01 of `docs/archive/NEXT-PHASE.md`. Three things that were wrong in the repository rather than in the
application:

- **Machine paths are gone** (F-02). A tracked file named `/home/<user>/…` in five places — a
  test opening a personal Benchy, a comment quoting a failed save, the Qt reference-frame command
  — which is exactly what `AGENTS.md` forbids in a public repository. Tests that want a real
  model read `NEXTLAYER_TEST_BENCHY` / `NEXTLAYER_DIAG_MODEL` and **return early with an
  `eprintln!` explaining why** when it is unset, so a clone's `cargo test` neither fails nor
  pretends it ran something it did not. `git grep -nE '/home/[a-z]+'` is now empty.
- **`docs/INDEX.md`** is generated by `tools/docs-index`: `D<n> | title | line` for every decision
  and `file:line | heading` for every other document. `DECISIONS.md` is 140 KB and the docs are
  300 KB; reading them whole is how an agent loses the task. `--check` fails when the index is
  stale, and CI runs it.
- **CI** (`.github/workflows/ci.yml`) runs the same three things the local gate does: fmt, clippy
  with `-D warnings`, and the tests. The four library crates are a job of their own so a red run
  always names something real; `nextlayer-desktop` is a second job that installs the packages
  GPUI's test support asks for, and its failures are therefore obviously about the toolkit rather
  than about the model.

`README.md` was rewritten to the current state (it still said "Stages 1–8 complete") from
`docs/FEATURES.md`, with the controls, the build commands and the layout, in 76 lines.

**Still open from WP-01**: OD-1, the licence. The repository has no `LICENSE` and no `license`
field, and choosing one is the owner's decision, not this agent's.

## D85 — OD-1 answered: AGPL-3.0-or-later, and .rs/.wgsl/.sh files carry its SPDX line

The repository had no licence at all — no `LICENSE`, no `license` field in any `Cargo.toml` — while
being public and depending on a git URL. OD-1 is the owner's decision and the owner has made it:

- **NextLayer-rust is AGPL-3.0-or-later.** The same licence Orca and PrusaSlicer ship under, and
  the one the Qt application this replaces is under: a slicer's users are entitled to the source
  of the slicer they run, including anything reachable over a network. `LICENSE` is the FSF's
  verbatim text (copied from the Qt repository's own copy rather than retyped), every source file
  carries `SPDX-License-Identifier: AGPL-3.0-or-later`, and every crate declares
  `license.workspace = true` with `license = "AGPL-3.0-or-later"` under `[workspace.package]`.
- **HFW is not covered by this licence and is not part of this repository.** It stays the owner's
  own engine, pinned here as a git dependency; `README.md` says so, and says that building this
  application therefore needs access to that repository. Two consequences worth stating plainly
  rather than discovering later: (1) a *distributed binary* of this application combines AGPL code
  with HFW, and the owner — as HFW's copyright holder — is the only one who can decide what terms
  that combination ships under; (2) CI as written has no credentials, so **if HFW's repository
  becomes private, `.github/workflows/ci.yml` stops building** and needs a token or a vendored
  copy. That is a decision for when HFW's visibility changes, not before.
- Each file's SPDX line is the first line, above the module doc: `//` in Rust and WGSL, `#` under
  the shebang in `tools/*` and `run.sh`.

**Verified.** `cargo metadata --no-deps` reports `AGPL-3.0-or-later` for all five packages;
`git grep -L SPDX-License-Identifier -- '*.rs' '*.wgsl'` is empty; `wc -l README.md` is 80.

## D86 — The shell is a directory, and one file draws one region

WP-02 asks for `shell.rs` (4,478 lines when the work package was written; 5,088 by the time it was
done) to become the modules the Qt application already has. It is too large a move to make in one
session without losing a working window, so it goes in tranches; this is the first.

- **What moved, verbatim: nothing was rewritten on the way.** Seven files, each drawn by the same
  `Shell` methods, each opening with `use super::*;` so the code reads as it did in one file:
  `header.rs`, `sidebar.rs`, `plate_toolbar.rs`, `tool_rail.rs`, `preview_chrome.rs`, `menus.rs`,
  `footer.rs`. The child modules reach `Shell`'s fields because Rust's privacy is module *and
  descendants* — no field became `pub`, and no wrapper type was invented to avoid one.
- **What stayed in `mod.rs`, and why:** the struct and its constructors, the control-channel and
  slice-panel wiring, the two preview sliders with their maths, `execute`, the preset-editor
  accessors and the tests. The sliders are the next tranche (a `RangeSlider` with one set of
  maths, F-07) and `execute` is the one after that (F-06); moving them now would mix a move with a
  rewrite, and a move is the only thing this change is allowed to be.
- **Tests did not move, and kept their names.** They stay in `mod.rs` beside the code they still
  reach; `cargo test --workspace` prints the same 343 passed / 6 ignored before and after, and the
  function names are byte-identical to the pre-split file. Moving each test beside its code is a
  later tranche, where the diff can be read as a move.
- **Visibility grew by `pub(super)` and nothing else.** That is what the split costs: `SplitMenu`,
  `PlateListRow` and its fields, `chevron_pressed`, `split_entries` and `plate_list_rows` are now
  visible to the sibling modules that use them. Nothing outside `shell` is public that was not
  public before (`app.rs` still knows only `shell::Shell`).

**Verified.** `cargo test --workspace` — 343 passed, 6 ignored, identical to `d7eab06`, and the
test function names are byte-identical to the pre-split file. `tools/nl-cockpit shot` on the
Benchy, Model mode, cursor parked with `hl.dsp.cursor.move({x=5,y=5})`: byte-identical before and
after (`md5sum` `36eeb9f077695be63a557e7017a4d387` in both). Preview mode differs only in the
measured slice time — three text bands, 309 pixels of 968,856, at rows 650–659 (legend
`Prepare time`), 704–713 and 986–995 (footer), because a slice of the same model took 2962 ms on
one run and 2991 ms on the other. `wc -l apps/nextlayer-desktop/src/shell/*.rs` — largest file
2,694 lines (`mod.rs`), every region file under 620; 2,376 of the 5,088 lines moved out.

## D87 — A selection holds several objects, and one edit is one undo step

The Qt application's selection is a list with a primary: `m_selectedIds`, where `selectedId()` is
`back()` — the object chosen last is the one a numeric field or a gizmo edits. This side held
`Option<ObjectId>`, so arranging six parts was six presses of a tool and six presses to take
back. F-13, and WP-07.

- **`Plate::selection` is a `Vec<ObjectId>` and `selection()` is still `Option<ObjectId>`**, the
  *last* one selected. That is deliberate: sixty call sites read "the selected object" and none
  of them had to change, because with one thing selected the two questions have the same answer.
  `selections()` and `is_selected()` are the new questions.
- **Shift and Ctrl with a left press add or remove**, exactly as Qt's `selectObject(id, true)`
  toggles; a plain press on something already selected keeps the whole selection, so a group can
  be dragged by any part of it. `Ctrl+A` selects the plate. The same modifier on a row of the
  object card does the same thing.
- **A drag moves every selected object by the one delta** the grabbed one gets, and commits as
  one command; each other object keeps its own start, so Escape during the drag puts them all
  back.
- **`Command::Batch` is the new undo primitive**: several commands, applied in order and reverted
  in reverse, recorded as one entry with one label. Group delete, duplicate, nudge, auto-orient
  and drag all build one. Arranging had been pushing one `SetPlacement` per object and its own
  comment claimed a single press took it back — it did not; F-16 is fixed by the same primitive,
  and `next_undo_label()` now says `arrange`.
- **Selection is a press gesture.** A release only clears the selection when the press landed on
  empty plate. The first version let the release decide again, so a Ctrl-press that removed an
  object was immediately undone by the release that followed it — which a test caught, not a
  reading.
- **The object card says `N objects selected`** above its list while more than one is selected,
  Qt's wording from `ObjectListPanel`, and every selected row is drawn in the accent colour.

**Still differs.** Qt also has a **selection rectangle** (Shift-drag on empty plate, `banding` in
`Viewport.qml`) and a **range select** in the object list (`selectRange`, Shift-click on a row).
Neither exists here; Shift on empty plate still does nothing but release. And the gizmo still
belongs to the primary alone, where Qt's move tool draws one trio for the whole selection.

**Verified.** `cargo test --workspace` — 356 passed, 6 ignored (343 before; the 13 new tests are the
nine in `document.rs` and four in the desktop crate). Cockpit, two Benchys (Benchy + `duplicate`),
`select 1 2`: `/tmp/wp07-two-selected.png` shows both parts in the selected colour, the card
reading `2 objects selected` over two accent rows and `X 250.0 Y 175.0 Z 0.0`;
`/tmp/wp07-one-selected.png` at the same size shows the count line gone, one part tinted and the
other neutral — the tint is the selection, not the object.

## D88 — One table of shortcuts, and the window drawn from it

F-14: key handling was a hard-coded `match` with no list a person could read, and the list and
the keys were free to disagree. Qt solves this with one `shortcutList` that drives both its key
dispatch and its `ShortcutMapDialog`. This is the shell's half of that.

- **`apps/nextlayer-desktop/src/keymap.rs` is the table.** A row is a keystroke, a sentence
  saying what it does, and an action when the shell is the one answering. Three readers and no
  fourth: `Shell::handle_shortcut` (dispatch), the `File` menu (each row's key on the right, as
  Qt's `fileMenu` does — `keymap::keys_for`), and the `?` window (`keymap::groups`).
- **The shell answers exactly six keys**: `Ctrl+O` open, `Ctrl+S` save the project, `Ctrl+E`
  save the G-code, `Ctrl+N` new plate, `Ctrl+Q` quit, `?`/`F1` this list. They were only
  reachable through the `File` menu before; the menu and the keystroke now go through the same
  `run_shortcut`, so they cannot diverge.
- **What is deliberately not here: the viewport's keys.** `f`, `p`, `1`–`7`, `[`/`]`, `b`, the
  arrows, `Ctrl+Z`/`Ctrl+Y`/`Ctrl+D`, `Delete`, `Escape` stay a `match` in `viewport_view.rs`,
  because several of them are stateful (Escape cancels a drag *before* it clears a selection;
  the arrows need the snap step). They are listed in the table — so the window is complete —
  with no action, and the shell stays out of their way: a row with an action is dispatched, a
  row without one is documentation and `handle_shortcut` returns false for it. Folding them in
  is the rest of WP-06.
- **Matching is on the spelling both sides produce, not on the struct.** A real keystroke
  carries `key_char` (the character it would type) and a parsed row does not, so comparing the
  structs made every letter key miss. `?` is Shift and the slash key on this keyboard and the
  character itself from a harness, so the one row accepts both spellings.
- **The window is a modal and takes the keyboard** while it is open — Escape must close it, not
  reach the viewport and clear the selection — and gives it back to the viewport when it shuts,
  or the second `?` would arrive nowhere. Closing it from a text field's key is not possible
  for the same reason Qt binds `F1` as well: `?` is a character first.
- **It is one column of 22 px rows, not two columns.** Two columns were tried and photographed
  and the labels crowded into the keys; one column at 22 px fits all 31 rows in a 1080-high
  window, which is the point of the window — seeing every key at once.

**Still differs.** Qt's dialog is **filterable** (a search field over the same table) and it
sorts by group; there is no filter here. And Qt binds `O` for orthographic and `Space` for the
preview where this side has `P` and `T` — the table lists what this side actually does, and
changing those two is the owner's call, the same kind of call as OD-2 and OD-3, not the agent's.

**Verified.** `cargo test --workspace` — 364 passed, 6 ignored (356 before; the eight new tests
are six in `keymap.rs` and two in `shell/mod.rs`, one of which drives `F1`, Shift+`/` and
`Escape` as keys through the harness).
`tools/nl-cockpit cmd shortcuts` then `shot`: `/tmp/wp06-shortcuts.png` — the window centred over
the whole window, `File` (4 rows), `Plate`, `View` (13), `Edit` (10), `Select` (2), `Help` (`?`,
`f1`), every row visible, no ellipsis. `tools/nl-cockpit cmd "menu file"` then `shot`:
`/tmp/wp06-file-menu.png` — `Open… Ctrl+O`, `Save project… Ctrl+S`, `Save G-code… Ctrl+E`,
`Keyboard shortcuts ?`, `Theme: System (matugen)`, `Quit Ctrl+Q`. `F1` and `Escape` are tested
through the harness as keys, not through the functions behind them.

## D89 — Both dispatchers read the one table

D88 gave the shell its keys from `keymap.rs` and left the viewport's on its own `match`, listed in
the table as documentation. That is a list that can drift, which is what F-14 complained about in
the first place. This closes it.

- **`Action` now carries the viewport's verbs too** — `Frame`, `Projection`, `Preview`,
  `View(digit)`, `StepLayers(±1)`, `OnBed`, `Undo`, `Redo`, `Duplicate`, `Delete`,
  `Nudge(axis, sign)`, `SelectAll`, `Escape` — and `ViewportView::handle_key` is a lookup plus a
  `match` on the action, no key string anywhere. A key the table does not list cannot do anything;
  a key it lists cannot be dead.
- **The two dispatchers split by variant, and say so.** `Shell::run_shortcut` returns whether the
  *shell* answered; the viewport's rows come back `false` and the key travels on. A unit test
  asserts the two sets are disjoint and that every row is claimed by one of them.
- **Escape is still two gestures in one key**, and stays that way: a drag in progress is cancelled
  before the selection is cleared. The row has the action; the viewport decides the order.
- Behaviour is unchanged, which the viewport's own tests prove: they drive `p`, `f`, the digits,
  the arrows, `Delete` and `Ctrl+Z` through the window and pass without being touched.

**Verified.** `cargo test --workspace` — 365 passed, 6 ignored (364 before; one new test, the
disjointness check). No capture: nothing about the window's look changed, and the `?` window's
rows are the same rows it drew before.

## D90 — A drag frame: measured, and cheaper

The owner reported that dragging a model is slow, twice. This is what was actually running.

- **The measurement.** `nextlayer-render::Scene::push_mesh` transforms every vertex of every
  object on the CPU, and a drag sets `scene_dirty` on every mouse move, so it ran at pointer rate.
  `cargo test -p nextlayer-render -- one_benchy --ignored --nocapture` prints **62.0 ms** for the
  Benchy's 677,118 vertices (28 MiB) in a `dev` build; the same test with `--release` prints
  **7.6 ms**. The difference was not the scene: it was `opt-level`.
- **`[profile.dev.package."*"] opt-level = 3` does not cover this workspace's own members.** It
  covers dependencies, so HFW was optimised (D47) while `nextlayer-render` and `nextlayer-core` —
  where the per-vertex loop lives — were compiled at zero. They are now named explicitly, and only
  they: the application crate stays at `opt-level = 0`, because it is the crate being edited.
  After the change the same dev-build test prints **7.3 ms**, and the whole frame —
  `NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl cargo test -p nextlayer-desktop --
  benchy_scene_build --ignored --nocapture` — prints **best 7.5 ms, mean 8.2 ms**.
- **The buffers are reused instead of rebuilt.** `Renderer::upload_scene` used to create three
  fresh wgpu buffers per frame — 28 MiB for the Benchy, 43 MiB more once a toolpath is in — and a
  drag did that at pointer rate, so the driver was allocating and freeing tens of megabytes per
  mouse move. `VertexBuffer` keeps the buffer and writes into it, growing to the next power of two
  only when the geometry outgrows it.
- **Not measured here: the upload half.** Tests have no GPU device, so what the reuse buys is
  stated as a mechanism, not a number. The number to watch is the felt one, and the owner is the
  instrument for that.

**Still open — this is the real fix, not this one.** WP-04: transform on the GPU. The 7.5 ms that
remain are the CPU transform of the whole model plus the 28 MiB write per frame; a persistent
per-object vertex buffer and a model matrix in a uniform drops the drag frame to updating a few
hundred bytes. That is a renderer change (shader, pipeline layout, per-object draws) and it is the
next thing in this area, not a footnote.

## D91 — The buttons on the bed: what was wrong, and what a capture showed

The owner's report: the icons on the bed "look completely broken and don't function like
NextLayer's". Looked at with `nl-cockpit shot --crop`: three separate faults, all in the chrome
`D83` landed.

- **The glyph was half the size of the button it sat on.** The scene quad is `16 * iconScale` mm —
  28 mm on a 350 mm bed, Qt's own factor — but the overlay that draws the glyph re-derived its
  size as a hard-coded 16 mm. The glyphs were floating in the middle of buttons twice their size.
  `Chrome` now carries the rectangle it was given in millimetres, and the glyph is drawn at exactly
  that size through the same projection.
- **The buttons were painted as pale pills.** The fill was the bed's own colour lifted 10% toward
  white. Qt fills a button `surfaceContainerHighest` at 82% with a border, at a 16-of-100 corner
  radius; that is what it is now, and the buttons read as buttons instead of blobs.
- **Every glyph was in the accent colour.** Qt paints an icon `textPrimary` and only the lock,
  while it is locked, in `accent`. Six salmon glyphs read as six selected things.
- **The plate's name was in the middle of the back edge.** Qt's `nameLeft` is the plate's left
  corner plus the gap, running rightwards; ours was centred.
- A plate seen from far enough away now drops its chrome below 8 px, as Qt drops a decal that is not
  worth drawing, instead of drawing a smear.

**Still differs.** Qt maps its chrome into the bed plane *as a decal* — a texture on a quad with a
projective matrix — so the icons foreshorten with the bed. A GPUI `div` cannot take a projective
transform, so these are upright glyphs over scene-drawn quads at the same rectangle: right place,
right size, right colour, not the same perspective. And the column's exact order and orientation
have not been checked against Qt's own reference frames, because producing them needs the Qt
application built (`QT-PARITY-SPEC.md` "How to produce the reference frames"), which is not set up
on this machine. That check is the next thing for this surface, before any more tweaking.

**Verified.** `nl-cockpit shot /tmp/bed-after3.png` at 1595x1022: six dark rounded buttons with
light glyphs in a column beside the plate, `Plate 1` in accent on its strip at the corner; the
before frame is `/tmp/bed-now.png`. Gate: 365 passed, 8 skipped.

## D92 — WP-04: the objects move on the GPU, and a drag frame is a matrix

D90 made a drag frame cheaper and said plainly that it was not the fix. This is the fix: the
transform leaves the CPU, and the vertices cross the bus once per mesh instead of once per frame.

**What changed.**

- `Object.mesh` is `Arc<ModelMesh>`. A mesh is tens of megabytes and never changes after it is
  loaded, while a document is cloned for every slice snapshot; sharing it makes the clone a pointer
  copy and gives the renderer an *identity* to hang a GPU buffer on. `Document::add`/`add_placed`
  take `impl Into<Arc<ModelMesh>>`, so a caller with an owned mesh and a caller reusing a loaded one
  (a duplicate, a test) both read plainly.
- The objects left `Scene::mesh`. `Scene::objects` is a `Vec<ObjectDraw { mesh, model, tint }>`:
  one `Arc` clone and one matrix per object per rebuild, and no vertex is touched. `Scene::mesh`
  still holds the stage — plate, grid, chrome, toolpath beads — whose world positions are baked in
  and whose model matrix is the identity.
- `Renderer` keeps one vertex buffer per mesh, keyed by the `Arc`'s address. `MeshCache::plan`
  decides reuse-or-upload and counts uploads; the entry holds the `Arc`, so the address cannot be
  handed to a *different* mesh while it is cached and `Arc::ptr_eq` really does mean "the same
  vertices". A slot whose mesh nothing else references is freed — `strong_count == 1` means the
  document dropped it — and the next new mesh reuses that buffer.
- The placement and colour go in a uniform: `model: mat4x4`, `normal: mat3x3` (inverse-transpose,
  three 16-byte columns) and `tint: vec4`, 128 bytes. Objects are uploaded **white**, so the
  selection and off-bed tints change the uniform and never a vertex buffer.

**Two uniforms, one bind group, dynamic offsets — not a storage buffer indexed by instance.**
Both work; the dynamic offset was chosen because it is the smaller change to a renderer that
already had one bind group per concern, it needs no `BINDING_ARRAY`/storage-limit check on the
devices this runs on, and it keeps the per-object record in `uniform` address space, which is where
a matrix belongs. `min_uniform_buffer_offset_alignment` is 256 on these devices, so 128-byte
records are padded to 256 and the buffer grows by powers of two (8 slots minimum = 2 KiB).

**Measured** (`NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl cargo test -p nextlayer-desktop --
benchy_scene_build --ignored --nocapture`, median of three runs, and the same command on the
previous commit for the "before" column. At 0.01 ms the run-to-run spread of six runs was
0.01–0.02 ms, which is timer noise; the before column was 7.2–7.5 ms best, 8.0–8.2 ms mean):

| | before D92 | after D92 |
| --- | --- | --- |
| `build_scene`, best / mean | 7.5 / 8.2 ms | **0.01 / 0.01 ms** |
| model vertices transformed per frame | 677,118 | **0** |
| written per rebuild | 28 MiB | **59 KiB** (stage) + 256 B (placement) |
| `push_mesh` (the CPU path, kept as the reference) | 7.3 ms | 7.3 ms, unused by the viewport |

The 59 KiB is the stage geometry — plate, grid, axes, chrome — re-sent because the scene is rebuilt
as a whole; it is unchanged between drag frames, so caching it would take the write to 256 B. Not
done here: the same `upload_scene` carries a preview's 42 MB of beads, and a byte comparison
cheap for the stage would be a 42 MB `memcmp` per slider tick. Left as a named follow-up rather
than a guess.

**Verified.** `the_gpu_path_puts_every_vertex_where_the_cpu_path_does` mirrors the shader on the
CPU and compares it against `push_mesh` for a rotation and a non-uniform scale; `thirty_drag_frames
_upload_one_mesh_once` drives the cache for 30 frames and requires one upload; `a_drag_moves_the
_matrix_and_never_the_vertices` presses on the body and checks 30 mouse moves hand the renderer the
same mesh pointer with a different matrix. A live capture across the change: the old code and the
new code, same model, same window, parked pointer — `md5sum` gives **one hash for both files**
(`42f0f5f0…`), and `ffmpeg -filter_complex "[0:v][1:v]psnr"` reports `average:inf`: the two frames
are pixel-identical, not merely close. (A later restart of the same code differs from that frame in
1069 samples of 5.83 M, each by 1 of 255 — dither, 85.5 dB — which is why the across-the-change pair
is the one worth quoting.) Then `placement 250 250 0` and
`rotate 0 0 30` through `nl-cockpit`: the model moves and turns, shading intact, and the preview
after `slice` still draws every role colour; three duplicates at three X positions draw as three
Benchys from one shared buffer. Gate: 374 passed, 8 skipped.

**Still open (WP-04b, its own session).** Vertices are still three-per-triangle at 44 bytes with a
flat normal per vertex. Indexed positions plus `u32` indices, and the flat normal from
`cross(dpdx(world_pos), dpdy(world_pos))` in the fragment shader, would cut the Benchy's GPU memory
from 29.8 MB to ~8 MB and remove a vertex attribute. It needs a handedness test against the current
lit result, which is why it was not folded in here.

## D93 — The buttons on the bed, again: the pictures are in the plane now

The owner's report, the second time: "the bed button icons are still completely broken… they are
standing up, not flat. Again look how next-layer/orca does it." D91 had got the *rectangles* right
and left the glyphs upright over them, which is exactly what a sticker lying on a table looks like
when the glyph is drawn by the window compositor instead of the scene. Looked at through a 6× crop:
the pills were parallelograms in the bed plane and the glyph in each was upright on screen.

**How the Qt application does it.** `components/BedQuad.qml`: every piece of chrome — the name, the
number, each button — is a `Model { source: "#Rectangle" }` with a `Texture { sourceItem: … }`, i.e.
the QML item rendered into a texture and mapped onto a quad **inside the bed plane**, `NoLighting`,
blended, depth tested, `decalLift` 0.25 mm. What stays in the 2D overlay is only the hit area (a
`Matrix4x4` with Heckbert's unit-square-to-quad homography). PrusaSlicer/Orca do the same thing with
an embedded bitmap font.

**Why not the cheap routes.** GPUI has no way to render an element into a texture, and
`paint_glyph` takes no transform, so a 2D label cannot be sheared onto the plane; an
element-transform is a 2×2 affine (`TransformationMatrix`) and a label still needs the glyphs. So
the pictures are built from the font's own coverage masks — the same two faces the 2D labels used,
the interface font for text and `Material Symbols Outlined` for the icons — by
`apps/nextlayer-desktop/src/chrome_atlas.rs` (shaping through `WindowTextSystem::layout_line`,
rasterising through `TextSystem::rasterize_glyph`), and the renderer draws them as quads in the
plane (`Scene::push_decal`, `shaders/decal.wgsl`, a fourth pipeline: unlit, alpha blended, depth
tested, **no depth write** so a glyph's transparent pixels cannot punch a hole in what is behind
it).

- **One atlas, one upload.** Each item is a block of 96 px (the name as wide as its strip's aspect,
  so the letters are never stretched); blocks shelf-pack into one RGBA image, white with coverage
  in alpha, which the decal shader tints with the vertex colour — the ink. Rebuilt when a name, the
  plate list or the active plate changes, not when the model moves: `chrome uploaded` is compared
  by key, like the bed artwork.
- **The name's strip is measured, not guessed.** `text_aspect` shapes the name and returns
  width/height; the strip is `1.3 ×` that (Qt's figure) and the picture is drawn at the strip's
  shape. A very long name is clamped to the widest strip and the *quad* takes the clamped value
  too, which is what keeps the two from disagreeing.
- **The picture's top edge sits at the back.** `(u0, v0)` lands at the rectangle's larger `y`. That
  is not a detail: with it the other way round the plate name came out mirrored, and with a
  further flip upside down. `a_decal_lies_in_the_plane_the_right_way_up` pins all four corners.

**A camera finding fell out of this, and it is the bigger one.** The plate's name could not be made
to read left to right from the viewport's default camera, because that camera was on the **back**
of the machine. Qt's `viewPresets.iso` is `[45, -45]` in a Y-up scene whose `z` is `-printer y`,
which puts its eye at printer `(+x, -y)` — the operator's front-right. Ours was `(45°, 32°)` in a
Z-up frame, i.e. `(+x, +y)`: behind the plate. `ViewPreset::Isometric` is now `(-45°, 32°)`, the
pitch untouched, so the picture is the same *shape* as D56 measured and only its side changed. From
the front the chrome reads the way Qt's does, the button column hangs on the right of the plate as
it does there, and the glyphs are unmirrored.

**Also fixed, found while looking.** `build_scene` returned the Stage-2 placeholder cube whenever the
*active* plate had no objects, which with a second plate dropped that plate's bed, its objects and
all of the chrome. It now asks whether *every* plate is empty.

**Verified, by looking.** `tools/nl-cockpit shot` at 1902×1022 and 6× crops of the column and the
name: `Plate 1` reads left to right lying on its strip, foreshortened with the plate; the six
buttons are a plus, three dots, an open lock, four squares, two arrows and a bin, each flat in its
pill, the bin dimmed because it cannot act on a one-plate document; with a second plate named
`Voron intake` both plates carry their own name, column and number (`1` and `2`, the active one in
accent), all depth tested. The startup line reports the atlas —
`chrome atlas: 330x296 px, 7 picture(s), 10812 inked pixel(s)` — and
`NEXTLAYER_DUMP_ATLAS=/tmp/atlas.raw` writes the pixels out for inspection. Gate: 379 passed,
8 skipped (10 new: 4 atlas, 2 decal/scene, 1 decal stride, plus the tests the camera and the
placeholder fix moved).

**Still differs from Qt.** No hover state: Qt fills a button `accent` at 30% under the pointer and
shows a tooltip after 500 ms; ours only changes the cursor. No border: Qt draws `edge` at 90%, and
4 units of `accent` around a *locked* plate's lock. The atlas is rasterised at one size (96 px per
item), so zooming well past the fit view softens the glyphs where Qt renders its items at 3× their
layout size. The name's non-active ink is `textTertiary` in Qt and `text_muted` here — the same role
under this palette, but not measured against it.

## D94 — The buttons' glyphs vanished when the camera turned, and the camera card is Qt's

Two reports in one: "when I rotate camera the button glyphs disappear", and "in the 3d viewport, the
bottom right buttons like iso, top, bottom etc. — this is not how nextlayer is, it has a small panel
with clickable options on it."

### The disappearing glyphs were a depth fight between a pill and its own ink

D93 drew each button as **two quads**: the pill, a mesh rectangle at 0.25 mm, and the glyph, a decal
0.02 mm above it. The pill writes depth; the decal only tests against it. Two hundredths of a
millimetre is below what a 24-bit depth buffer can resolve at this camera's near plane, so which of
the two won was decided per pixel by rounding — and the glyphs lost on the far side of the plate
where depth precision is worst. Reproduced before changing anything: `tools/nl-cockpit cmd "orbit
150 10"` and a 4× crop showed six pills with no glyphs in them.

Qt never had this bug because **a button is one picture**: `views/Viewport.qml`'s `actionContent` is
a `Rectangle` *and* an `Icon` in one `Item`, rendered into one texture and mapped onto one quad. So:

- `chrome_atlas.rs` paints each item in colour — fill, border, glyph — premultiplied, composited in
  linear space and stored sRGB-encoded, because the atlas texture is `Rgba8UnormSrgb` and a
  premultiplied byte in an sRGB texture is decoded as though the *result* were a colour of its own
  (a translucent fill came out too bright, and reading a six-digit colour as `0xRRGGBBAA` painted
  the ink cyan).
- `Item` now says what the picture *is*: `Button { ligature, fill, border, units, ink }`,
  `Number { … }`, `Name { text, strip, ink, … }`, and `Rounded` — a white rounded square the caller
  tints, which is the hover fill.
- The decal pass blends **premultiplied** and takes a `vec4` tint (`DecalVertex.color`), so one
  shader serves a picture that carries its own colours (white tint) and a coverage block that does
  not (`accent` at 30%).
- The palette is in the atlas's key, so a scheme change repaints the fill and the ink.

Colours are Qt's, from `actionContent` / `numberContent` / `nameContent`: button
`surfaceContainerHighest` 82%, disabled `viewportBackground` 55%, border `edge` 90% at 1 unit of
100 (4, accent, round the lock of a locked plate), ink `textPrimary` / `textSecondary` 40% disabled
/ `accent` locked; number `accent` 90% with the background as its ink when active and
`surfaceContainer` 85% ringed with `outlineVariant` otherwise; name `accent` when active,
`textTertiary` otherwise, both on the `surfaceContainerHighest` strip.

**The hover fill** is one tinted quad pushed after the pictures (`Item::Rounded`), because a rebuild
of the atlas on every pointer move would be absurd. The hit areas — which exist for the click
already — report the hover, and `hovered_chrome` is pinned by the control channel's `hover` command
so the fill can be photographed on a machine where the pointer cannot be placed on a button. Pixel
evidence rather than a claim: the add button's pill reads `43 36 33` at rest and `63 53 50` hovered,
and `hovering_a_button_fills_it_in_the_plate` pins the quad, its 30% alpha and its warm tint.

### The camera cluster is a card now, as Qt's is

`views/Viewport.qml`'s `cameraBar`: a rounded card (`surfaceContainer` 92%, `edge` border, radius 8)
holding five icon `ToolButton`s — iso `view_in_ar`, top `vertical_align_top`, front `crop_square`,
left `border_left`, right `border_right` — then a vertical divider, then reset `restart_alt`, fit
`zoom_out_map` and the projection toggle `camera`. 34 px each (`rowHeight - sm`). Bottom and back
are not on the card; they stay on numbers 3 and 5, which is what Qt does. The old row of text
buttons (`Iso Top Bottom Front Back Left Right | Persp Fit`) is gone — Qt has no labels there at
all.

Also new, and needed to check any of this: `view <name>`, `orbit DX DY` and `hover <action>` on the
control channel. Without an orbit command the disappearing glyphs could not have been reproduced;
without `hover` the fill could not have been seen.

**Still differs from Qt.** No tooltips anywhere in the application yet — Qt's `ToolButton` shows the
label, the shortcut and the reason after 450 ms, and its bed chrome does the same; the app has no
tooltip component at all, which is a gap wider than this panel. The hover fill does not follow
`danger` (Qt's bin turns `error` red under the pointer), and the lock's glyph is not `filled` when
the plate is locked. The card is opaque where Qt's is 92% translucent. Reset here is "isometric, then
frame" — Qt's `resetView` also resets pan and zoom to the plate fit, which has no separate control
in this application yet.

## D95 — Tooltips: Qt's `Tooltip.qml`, one state for the window and a box each control hangs

D94 made this load-bearing. The camera cluster is icon-only, the plate's furniture is a picture in
the bed plane, and the rail is glyphs: after D94 a view's *name* existed nowhere on screen. Qt puts
the name, the shortcut and — for a disabled control — the reason in a tooltip on every `ToolButton`.
This application had no tooltip component at all.

### What Qt does (read first, then mirrored)

`~/dev/NextLayer/src/qt/qml/components/Tooltip.qml`, 93 lines:

- **An `Item` in the window's overlay, not a popup window.** Qt's own comment says why: a popup
  that sits over a control swallows the press meant for it, so hovering a settings row and then
  clicking the field under the hint did nothing until the hint was dismissed. `enabled: false` and
  `visible: false` by default, `z: 1e6`.
- `delay: 450`, a `Timer` restarted whenever `shown` changes, and the label only revealed if
  `shown && text.length > 0 && target !== null` when it fires.
- The box: `width: min(320, label.implicitWidth + Metrics.md * 2)`, `height: label.implicitHeight +
  Metrics.sm * 2`, radius `Metrics.radiusSmall` (8), fill `Colors.surfaceContainerHighest`, border
  `Metrics.borderWidth` (1) in `Colors.edgeStrong`, text `Type.sizeCaption` (14 px) in
  `Colors.textPrimary`, `wrapMode: Text.WordWrap`.
- Placement: centred on the target, `y` = above it by `Metrics.sm` (6), clamped into the overlay by
  `Metrics.xs` (4) on both axes, flipped below when there is no room above.
- `components/ToolButton.qml` binds `shown: mouse.containsMouse && root.enabled && root.hint !== ""`
  and carries the hint from the caller. `views/Viewport.qml` overrides the delay twice — 400 ms on
  the plate's name, 500 ms on its bed buttons.

### What this built

`apps/nextlayer-desktop/src/tooltip.rs`, and **no popup anywhere**. GPUI's built-in `Div::tooltip`
opens a managed popup view, which is the thing Qt's comment warns about, so this mirrors Qt instead:
a plain painted `div` with no id, no listener and no `occlude`, which therefore registers no hitbox
and lets a press through to the control underneath.

- **The state is only `{id, shown}`**, one per entity, in an `Rc<RefCell<…>>` so the timer task can
  set it without a borrow of the entity. `Shell` holds the window's (camera card and tool rail);
  `ViewportView` holds the plate furniture's, because that is where the furniture is drawn.
- `Tooltip::enter` starts Qt's 450 ms timer on `cx.background_executor()`; `reveal` only fires if
  that control is still the hovered one. `left(id)` is the guard Qt gets for free from having one
  `Tooltip` *per control*: one state for the whole window would lose the hint whenever GPUI reports
  the new control's enter before the old one's leave.
- **The box is a child of its own control**, absolutely placed against it. Qt does the same
  arithmetic against the target's bounds; a child means there is no second copy of the layout to
  drift, and `attach` therefore never touches the control's own placement (`absolute`, `flex_none`).
  The text is measured with the same text system the atlas uses, `maxWidth` 320 with wrapping past
  it, and the box's own two border pixels are paid for — without them "Top view (2)" broke after
  "Top view", which is what the first capture showed.
- **Clamping.** `Place` carries the room left, right and above the control *where layout knows it*
  (`None` where it does not, rather than a guess). The plate chrome has all three from its
  projection; the camera card knows its right side exactly (`Metrics::SPACING` + `px(6)` + its
  border + every button to the right of this one, `CARD_ROW`); the rail hangs its hints to the
  right, so it needs none. Measured before the clamp: the projection button's "Orthographic" box
  ended at x ≈ 1947 in a 1902 px window (`hyprctl clients`) — 45 px past the edge.
- **Wiring is three places, not thirty.** `icons::rail_button` (8 rail buttons, hints to the right),
  `Shell::view_buttons` (8 camera-card buttons), and the plate-chrome hit areas in `viewport_view`
  (6 buttons, the plate's name and — with several plates — its number badge). A one-plate window
  carries 23 hints from those three places, and a hint is a value (`Hint { id, text, size, place }`)
  that each control hands to `attach`.

### The hints are Qt's strings, except the key in the bracket

Qt writes `"Top view (2)"`, `"Fit plate (F)"`, `"Orthographic (O)"`, `"Reset view (R)"` — the key is
part of the literal. This application answers `P` for the projection (Qt's `O` is OD-2, still the
owner's call), `T` for the toolpath where Qt uses Space (OD-3), and has no reset key at all, so
copying Qt's bracket would print a shortcut that does nothing — exactly what D88 exists to prevent.
`keymap::hint(label, action)` therefore takes the bracket from the one key table. Everything else is
Qt's wording verbatim, from `views/Viewport.qml`'s `actions` list and its `cameraBar`:
"Remove this plate" / "The last plate cannot be removed", "Auto-orient the objects on this plate",
"Arrange the objects on this plate", "Lock this plate" / "Unlock this plate", "Plate settings:
rename, duplicate, clear", "Add a plate after this one", "Rename Plate 1" / "Switch to Plate 2", and
the number badge's "Plate 1 — 1 object(s)" / "… — empty". The rail's eight carry Qt's own rail and
strip hints where the action matches ("Move — drag the model on the bed, or centre it at X/Y",
"Drop the object onto the bed", "Duplicate the selected object", "Delete the selected object").

### Verification, because a pointer cannot be placed here

`hyprctl dispatch 'hl.dsp.cursor.move({x=…,y=…})'` misses a 34 px button by 5–45 px (measured
2026-12-06), so a tooltip cannot be raised by pointing at it. The control channel's `hover` verb —
which already pinned the bed chrome's hover fill — now names any control and raises its hint through
the *same* 450 ms timer a real hover starts:

```fish
tools/nl-cockpit cmd "hover view-fit"      # a camera-card button
tools/nl-cockpit shot /tmp/before.png      # 0.15 s later: no hint
tools/nl-cockpit shot /tmp/after.png       # 1 s later: "Fit plate (F)"
tools/nl-cockpit cmd "hover add"           # a plate button: "Add a plate after this one"
tools/nl-cockpit cmd "hover name"          # "Rename Plate 1"
tools/nl-cockpit cmd "hover rail-move"     # the rail, hint to the right of the button
tools/nl-cockpit cmd "hover delete"        # "The last plate cannot be removed"
tools/nl-cockpit cmd "hover none"
```

`hover nope` answers with every name it knows. Captures from this session:
`/tmp/screenshot-2026-12-06_tip-before-delay.png` (the camera card, no hint 150 ms after the
command), `…_tip-after-delay.png` ("Fit plate (F)" above the fit button, right-clamped inside the
window), `/tmp/tip-plate.png` ("The last plate cannot be removed" over the plate, left-clamped),
`/tmp/tip-rail.png` ("Move — drag the model on the bed, or centre it at X/Y", wrapped to two lines
at 320 px, level with the move button's top), `/tmp/tip-name.png` ("Rename Plate 1" above the
plate's name), `/tmp/tip-add.png` ("Add a plate after this one" above the highlighted `+`).

Seven new tests (`tooltip::tests::*`, `the_control_channel_puts_the_pointer_on_a_button_and_names_
what_it_cannot`, `a_hint_names_this_application_s_own_keys`, `each_plate_button_carries_qt_s_hint_
including_the_reason_it_is_off`, `a_pinned_hint_is_keyed_by_its_own_plate`) — gate **390 passed,
8 skipped** (`tools/nl-build gate`), up from 383.

### Still differs from Qt

- **The delay is 450 ms everywhere.** Qt raises the plate's name at 400 ms and its bed buttons at
  500 ms (`views/Viewport.qml`). One constant here, and it is the component's own default.
- **A clamped hint is clamped only where the room is known.** Qt clamps into the window overlay on
  every target; the rail's very long hint (320 px wide, hanging right from the window's left edge)
  is inside the window by luck of the sidebar's width, and would be clipped by the viewport's
  `overflow_hidden` rather than slid left if the viewport were narrow. The camera card's left side
  is not clamped for the same reason (`Place::room_left` is `None` there).
- **A wrapped hint's height is estimated** (lines = measured width ÷ available) and is used only to
  decide whether to flip a hint below its control. Qt measures the wrapped text.
- **Qt's `Tooltip` is also hung on the settings rows** — every row control there. This application's
  settings rows carry visible labels, so only the icon-only controls (rail, camera card, plate
  furniture) have hints. The plate toolbar and the menus have none either.
- **A disabled control's hint explains why** in Qt ("The last plate cannot be removed"); here that
  is the case for the plate's bin, but a rail button that cannot act is not drawn at all
  (`when(has_objects)`), so it has no hint to show.
- Out of scope and still open, as recorded here rather than folded in: the `danger` hover (Qt's bin
  turns `error` red under the pointer), the `filled` lock glyph while a plate is locked, a second
  atlas rasterisation size, and the tool rail proper (9e).

## D96 — The close guard: the application asks before it throws work away

The gap was the worst kind: nothing in this application knew whether the document matched its file.
`grep -rn "dirty\|unsaved" apps/nextlayer-desktop/src` found nothing but `scene_dirty` (a GPU
buffer), `Command::Quit` called `cx.quit()` outright, `Ctrl+Q` did the same, and the compositor's
close went straight through. Opening a Benchy, editing it and closing the window lost the work
without a word.

Qt asks. Read from the reference before writing anything:

- `PlateDocument.modified` is the flag (`unsavedChanges` in `qml/main.qml:115`).
- `src/main.cpp:140–172` is a `CloseGuard` event filter on the window: if `allowClose` is set the
  close goes through; if the document is not modified it goes through; **a second close request
  while the question is on screen is an answer — discard** ("without this a window with unsaved
  work could only be closed by a pointer on the right pixel, which no script has").
- `qml/main.qml:2415–2530` is the card: "Save this plate before closing?", the object count and the
  file it would be written to, "Nothing is saved until you say so. Closing without saving loses
  this plate.", and **Save and close `S` / Discard `D` / Cancel `Esc`**. Its keys are handled by the
  card itself (`main.qml:1077–1125`), not by the shortcut table.
- `saveThenClose` writes to the project's own path, or opens the save dialog first when there is
  none, and closes only if the save succeeded.

### What this built

- **`Document::{save_stamp, modified, mark_saved, mark_saved_at}`.** `modified()` is exactly "the
  project file would differ", which needed a second counter: a rename changes the file but must not
  make a slice result stale, so `metadata` moves for a rename while `revision` keeps its meaning
  (D82's staleness rule). `mark_saved_at(stamp)` exists because the panel saves a **clone** of the
  document — an edit made while the zip is being written stays unsaved, which
  `a_save_marks_the_state_it_wrote_not_the_state_that_is_there_now` pins.
- **`SlicePanel::save_project_path` marks the save** with the clone's stamp, exposes
  `saved_project()` and takes `note_project(path)` for a project that was *opened*. It now takes
  `&mut App`, because marking is a write to the document.
- **`Shell::close_requested`**, installed once per window through
  `Window::on_window_should_close` (gpui-ce 0.3.0, `src/window.rs:8742`; the Wayland backend turns
  `xdg_toplevel::Event::Close` into that callback and keeps the window when it answers `false` —
  `gpui_ce_linux-0.3.0/src/linux/wayland/window.rs:1353`). Answers: allowed → let it go; the card
  is up → that is the discard; the document is clean → let it go; otherwise raise the card and
  return `false`.
- **`apps/nextlayer-desktop/src/shell/close_guard.rs`** — the card, its own `S`/`D`/`Esc` handler,
  and the three answers. It is the last child of the window's tree, takes the keyboard while it is
  up (or `Esc` would reach the viewport and only clear the selection), and hands it back on cancel.
- **`close_now` → `window.remove_window()`** rather than `cx.quit()`: removing the window is the
  path a real close takes, it quits by `QuitMode::LastWindowClosed`, and it drops the shell — and
  with it the control server.
- **Quitting is closing.** `Ctrl+Q` and the channel's `quit` both call `close_requested`, so a
  script that quits a dirty window meets the card instead of a silent loss.
- **What starts unsaved.** The bed and profile come from this machine, so the plate the preset
  library sets up is marked saved before any file is opened; an **imported model** is unsaved work
  from the first frame; a **project** opened at launch or through `open` is marked saved
  (`note_opened`, gated on `nextlayer_hfw::project::is_container` so a bare 3MF mesh is not
  mistaken for one).
- **The channel:** `close-guard save|discard|cancel`, `state` gains `modified yes|no` and
  `close-guard open|shut`, and `quit` answers `ok shown close guard` when there is a question.

### Two bugs the verification caught, both in the harness rather than the card

1. **`quit` destroyed the channel it was answered on.** The control loop used to `return` after a
   `quit`, which dropped `ControlServer` and unlinked its socket; with a guard in the way the app
   then sat there, card on screen, and every later command answered `error the window is not
   listening (nl-cockpit start)` — measured. The loop now lives as long as the window.
2. **A control command does not redraw by itself.** `close_now` was set and never acted on: the
   frame that removes the window never happened, so a clean `quit` answered `ok quitting` and left
   the window up. Measured, then fixed with `cx.notify()` on that path.

### Verification (`tools/nl-cockpit` + the compositor)

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl     # an import: already unsaved
tools/nl-cockpit cmd quit                                  # → ok shown close guard
tools/nl-cockpit state                                     # modified yes / close-guard open
tools/nl-cockpit cmd "close-guard cancel"                  # → ok cancelled, close-guard shut
hyprctl dispatch 'hl.dsp.focus({window="^(nextlayer-rust)$"})'
hyprctl dispatch 'hl.dsp.window.close()'                   # the platform path, not the channel
tools/nl-cockpit state                                     # close-guard open, window still up
tools/nl-cockpit cmd "close-guard discard"                 # → ok discarded, process gone
```

- The compositor's close really does reach the guard: after `hl.dsp.window.close()` the window was
  still there with `close-guard open`, and `/tmp/screenshot-2026-12-06_close-guard.png` is the card
  over the dimmed window.
- **Save and close**, with a file: `save-project /tmp/guard-test.3mf` → `modified no`; a rotate →
  `modified yes`; `quit` → card reading "1 object on the plate, last saved to /tmp/guard-test.3mf."
  (`/tmp/screenshot-2026-12-06_close-guard-saved-path.png`); `close-guard save` → `ok saved and
  closing`, the file's mtime moved `02:53:18 → 02:53:20`, and the process was gone
  (`nl-cockpit status` → not running).
- A **project** opened at launch is clean: `start --file /tmp/guard-test.3mf` → `modified no`, and
  `quit` closed without a card.
- A clean, empty window: `quit` → `ok quitting`, process gone.
- Gate **396 passed, 8 skipped** (was 390): `modified()`/`mark_saved_at` in the core, the panel's
  save-stamp test, the guard's own three shell tests.

### Still differs from Qt

- **The card's keys are wired but not photographed.** `S`, `D` and `Escape` are handled by the card
  (as Qt's are), but nothing on this machine can inject a keystroke into a running window, so the
  tested path is the control channel's `close-guard`. The keys are covered by the same three
  answers the channel calls.
- **"Save and close" with no file yet** opens the native save dialog and closes on the frame the
  save lands (`close_when_saved`). That path cannot be driven headlessly — the dialog is GTK's —
  so it is reasoned from the code plus the known-path run above, and is the one part of this
  decision without a capture.
- Qt's card is a `Popup` with `dim: true` and a `ResizeGrip`; this is a full-window overlay at 50%
  black with a fixed 560 px card. Qt also puts a tooltip on its three buttons; D95's hints are
  attached to the rail, the camera card and the plate, not to this card, which prints the key in
  the label instead (`Save and close  S`).
- Qt's `PlateDocument.modified` is set by hand in its C++; this derives it from two counters, so a
  future edit that changes the file without moving either counter would be missed. The counters are
  the seam to extend, and the bed (still not in the project file) is the next one that will need it.

## D97 — The bed is in the project file

D96 gave the application a way to ask "would the file differ?". It could not see the bed: the
manifest held `{name, locked}` per plate and nothing else, so a project saved on a 350 mm printer
reopened onto whatever bed the **current profile** had. Open the file after choosing a Voron 0.2 and
every object from the 350 bed was outside a 120 mm plate — silently, and with `modified()` reporting
`no`, so the close guard would not even warn.

There was also a latent bug underneath: `Document::load_plates` cleared the plate list and *then*
read `self.plates.first()` for the bed to copy, which is always `None` after the clear — so every
opened project took `Bed::default()`, 220 mm, whatever profile the window showed.

### What changed

- **Manifest version 2** (`crates/nextlayer-hfw/src/project.rs`): each `ManifestPlate` gains
  `bed { width_mm, depth_mm, margin_mm }` — the whole of `nextlayer_core::Bed`, because a plate that
  came back 2 mm wider would move the "on the plate" line the drags and the placement maths use.
  `version` is now read rather than ignored: a file with a higher version than this build knows is
  refused with the two numbers in the message instead of opening halfway.
- **Version 1 still opens.** `bed` is `#[serde(default)]`, so an old file says `None` — "the file
  never recorded a bed" — and the document falls back to the bed it already had, which is the
  printer profile the window is showing. That is exactly the behaviour version 1 files were written
  under, so nothing is guessed.
- **`ProjectPlate` and `LoadedPlate` carry `Option<Bed>`.** A bare HFW project (`open_project`, what
  every save before D82 wrote) has no bed either, and says `None` rather than inventing one.
- **`load_plates` reads the fallback bed before it clears the list**, which is the fix for the
  220 mm bug: an old project now reopens on the profile's bed, not the default.

### The payoff, with D96

The bed is now part of "the file would differ": switching the printer on a saved project reports
`modified yes`, and saving settles it. Measured with the cockpit on a project saved on a 350 mm bed:

```
tools/nl-cockpit cmd "preset machine Voron 0.2"      # the profile is now a 120 mm machine
tools/nl-cockpit state                               # bed 120x120
tools/nl-cockpit cmd "open /tmp/bed-350.3mf"
tools/nl-cockpit state                               # machine Voron 0.2 · bed 350x350 · modified no
```

and the capture `/tmp/screenshot-2026-12-06_bed-from-file.png` is that state: the sidebar says
**Voron 0.2**, the plate on screen is the 350 mm one the file recorded, with its Benchy on it. Then

```
tools/nl-cockpit cmd "preset machine Voron 1.8"      # bed 250x250 → modified yes
tools/nl-cockpit cmd "save-project /tmp/bed-350.3mf" # → modified no
```

Four new tests: `every_plate_keeps_its_own_bed_across_save_and_reopen` (two plates on different
beds, reopened against a *different* profile, both beds come from the file),
`a_version_1_manifest_still_opens_and_has_no_bed_to_offer` (a hand-rewritten v1 manifest),
`a_manifest_from_the_future_is_refused_by_version`, and
`a_loaded_plate_takes_the_files_bed_or_keeps_the_one_the_window_has`. Gate **400 passed, 8 skipped**
(was 396).

### Still differs from Qt

- **The bed is per plate, and Qt's is per printer.** Qt's `PlateDocument::documentMetadata`
  (`~/dev/NextLayer/src/qt/src/PlateDocument.cpp:3323–3337`) writes the plate list as
  `{name, locked}` — no bed, exactly like our version 1 — because Qt takes a plate's size from the
  printer profile. This application keeps one `Bed` per plate in the document (D83's chrome metrics
  read it, D91's `Chrome` carries it), so what goes in the file is what the document has. A project
  written by Qt therefore still takes the profile's bed here, which is right for it.
- **The printer, process and filament are still not in our file, and in Qt's they are** — the same
  function writes a `print_setup` block of the three names, so a Qt project reopens on the machine
  it was set up for even if the panel is showing another. Ours carries the *beds* but not the
  names, so opening a project on a different profile keeps the plates and slices with the wrong
  printer. That is the next gap, and a bigger one than a number: the panel's three selections, not
  one field.

## D98 — The object drawer, and hiding a part

The last Qt surface missing from the Model screen was the object list. This application had a
floating card in the viewport's corner with one row per object, which is a **substitute** for Qt's
drawer rather than the drawer — and it could not do the one thing the drawer is for: nothing in the
document could hide a part, so the only way to leave something off the plate was to delete it.

### What Qt has (read first, and one reference frame)

- `views/ObjectListPanel.qml`, 413 lines: a **386 px** drawer (`Metrics.drawerWidth`) beside the
  settings panel, from under the strip to the window's footer. Title row `Objects` + the count +
  collapse-to-chip + close; rows **56 px** each (plus 26 per volume) with a visibility `ToolButton`
  (`visibility` / `visibility_off`, hints "Hide this object" / "Show this object"), the name at
  `Type.sizeSmall` with double-click inline rename (`TextInput`, `Return` commits, `Escape` gives
  up), and a muted `W x D x H mm   at X, Y` line; nested volume rows; a footer with the selection
  line and four `ToolButton`s (`Centre`, `Drop`, `Duplicate`, `Delete`) — `danger` on the last.
- Selection: plain click replaces, `Ctrl` toggles one row, `Shift` extends a *range*.
- **Its toggle is in the strip, not the rail**: `main.qml:213` (`icon: "list"`,
  `hint: "Show the objects on this plate (Ctrl+L)"`, `enabled: hasModel`) and `Ctrl+L` in the
  shortcut table (`main.qml:282`). The component's own comment says "the rail's third entry", which
  the code contradicts — the comment is stale in the reference.
- `components/SelectionCard.qml`: 300 px, `deployed_code` icon + name + an "N selected" badge,
  then the size, then `x … y … z …`, in the viewport's bottom-left corner, **`z: 5`** against the
  drawer's `z: 4`.
- **`visible` means three things at once**: Qt's `sliceObjectsFor` and `projectObjects` both skip
  `!object.visible`, so a hidden part is not printed — and not even written to the project. The
  toggle is an undo step labelled "Hide Foo" / "Show Foo" (`PlateDocument::setVisible`).
- The Model reference frame (`--smoke --shot /tmp/qt-model.png`, spec §"How to produce the reference
  frames") settles the layout questions the source leaves open: the settings panel is docked
  **left**, the strip carries eleven object actions between the plate cluster and `Slice plate`
  (the list first among them), the rail carries the thirteen tools, and the selection card reads
  `x 175.0   y 175.0   z 0.0`.

### What this built

- **`Object.visible`** (default `true`) and one definition of what it means: `Document::visible_objects`
  / `Plate::visible_objects`. The scene, the picker, `objects_off_bed` and `frame_all` all read that
  one function, so "hidden" cannot mean one thing to the renderer and another to the slicer.
- **`Document::set_visible`** as an undo step (`Command::SetVisible`, labels "hide"/"show"), and
  **`rename_object`** (`Command::Rename`), because the name is the one field on a row that is the
  user's.
- **`Document::centre_selection`**: the *group's* middle to the bed's middle, Z untouched, one
  `Command::Batch` — Qt's `centreSelection`.
- **HFW carries it both ways**: `plate_from_objects` sets `set_enabled(object.visible)` (the engine
  skips a disabled object — `hfw_plate` filters on it), and the project writer keeps a hidden
  object with `enabled = false` instead of dropping it as Qt does. So hiding here is **reversible
  across a save**, which is one deliberate improvement on the reference, recorded as such.
- **`ProjectObject.visible`**, `LoadedObject.visible`, and the mapping in `objects_from_plate`.
- **`SlicePanel` answers in the person's words**: hiding everything and pressing Slice used to
  reach the engine, which replied "HFW refused the plate: every object on the plate is disabled";
  it now says `every object on the plate is hidden` and starts nothing.
- **The drawer** (`apps/nextlayer-desktop/src/shell/object_drawer.rs`): Qt's geometry and anatomy —
  386 px beside the rail, 44 px title row (`Objects` + count + close), 56 px rows with the eye, the
  name at `sizeSmall` with double-click rename, the muted size-and-position line, a footer with the
  selection line and `Centre` / `Drop` / `Duplicate` / `Delete`. Its buttons carry hints through
  D95's component.
- **The strip's `list` button**, first among the object actions as the reference frame shows, and
  **`Ctrl+L`** as a real keymap row (`Action::ObjectList`) — which also closes one of F-14's gaps.
- **The corner card is Qt's `SelectionCard` now**, not a list: icon, name, "N selected" badge, the
  size, the `x … y … z …` line, hidden when nothing is selected, and painted *over* the drawer
  (`z: 5` vs 4 — the render tree's order, not a z-index, because GPUI has none).
- **The channel** (`objects-panel open|close|toggle`, `visible N on|off`, `rename-object N NAME`,
  `centre`) and `state` (`hidden N`, `objects-panel open|shut`), because a drawer whose toggle and
  whose eye both need a pointer would be unverifiable here.

### Verification

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "objects-panel open"      # → ok objects-panel open
tools/nl-cockpit state | tail -3               # objects-panel open
tools/nl-cockpit shot /tmp/screenshot-2026-12-06_object-drawer.png
tools/nl-cockpit cmd "visible 1 off"           # → ok object 1 hidden
tools/nl-cockpit state | grep hidden           # hidden 1
tools/nl-cockpit cmd slice                     # → the panel says every object is hidden
```

- The capture shows the drawer beside the rail, `Objects 1`, the row with the eye and the bold
  accent name (selected), the muted `60.0 × 31.0 × 48.0 mm   at 124.2, 125.0` line, and the
  selection card over its footer — **which is Qt's own z-order** (card `z: 5`, drawer `z: 4`), and
  the reason the drawer's four footer buttons are unusable while something is selected. Mirrored as
  it stands; if the owner wants them reachable, that is a decision about Qt's layout, not a silent
  deviation.
- Seven new tests: `a_hidden_object_stays_on_the_plate_and_leaves_the_job`,
  `renaming_an_object_is_one_undo_step`,
  `centring_the_selection_moves_the_group_to_the_bed_and_keeps_its_height`,
  `a_hidden_object_survives_save_and_reopen_and_is_not_printed`,
  `hiding_an_object_takes_it_off_the_screen_and_off_the_pick`,
  `the_drawer_opens_from_the_channel_and_hides_a_row`,
  `a_plate_whose_objects_are_all_hidden_refuses_to_slice_in_the_persons_words`. Gate **407 passed,
  8 skipped** (was 400).

### Still differs from Qt

- **Volume rows** — this application has no volume concept at all, so the drawer shows objects only.
- **The tool badge** (`T1`, cycled per object): a single-extruder printer never shows it in Qt either.
- **The collapse-to-chip** (`unfold_less` + `FloatingChip` with a remembered drag position) is not
  built; the drawer has `close` only.
- **The row context menu** (right-click → Qt's `objectMenu` actions) is not built.
- **`Shift` toggles rather than extending a range** — the document has no range selection, the same
  gap as the marquee (F-13).
- **`Drop`** does what this application's drop does (`place_on_bed` clamps X/Y for every object);
  Qt's `dropSelection` sets Z so the part rests on the bed, which is a separate behaviour and not
  built.
- **The drawer itself cannot be photographed in Qt**: there is no CLI flag that opens it, so its
  look is compared against `ObjectListPanel.qml`'s numbers and the Model reference frame's layout,
  not against a frame of the drawer. That is a smaller claim than D93's, and it is the honest one.
- **Per-object settings are still not in the document or the file.** The drawer is the door to
  stage 11's override dialog; until it exists, opening a project written by the Qt application still
  drops `settingsJson`, `layerHeights`, paint, volumes and the tool — the largest remaining silent
  loss in this application, and the next work package.

## D99 — A part's own print recipe, and the dialog that edits it

Stage 11's second tranche. This was the last place the application **silently destroyed another
slicer's data**: `objects_from_plate` kept a name, a mesh, a placement and a visibility, while the
Qt application's writer sends per-object `settingsJson`, `layerHeights`, three paint channels,
volumes, foreign settings and the tool. The engine underneath had carried all of it for versions —
`Plate::set_object_setting`, `Settings::per_object_keys()` (54 published keys), `set_layer_heights`,
`record_foreign`, and HFW's own project part stores each of them — so what was missing was this
application: the document, the adapter and the dialog.

### What Qt has

- `views/ObjectSettingsDialog.qml`, 865 lines: `min(720, w − 32) × min(680, h − 32)`, `modal: false`,
  `dim: false`, dragged by its header, closable with `Escape`. Header: the object's name, `N
  override(s)`, collapse-to-chip, close. A two-tab row — `Settings` / `Layer height` — with **Drop
  every override** at its right end.
- The settings list is `SettingsModel.objectSettingDefs("")`: one row per setting the engine allows an
  object to override, each 44 px (76 when overridden, tinted `alpha(accent, 0.10)`), with the label,
  the state in words (`from the preset` / `this object`) and a `Toggle`. The editor appears only once
  the row is the object's, and its first value is the value the plate already had — Qt's
  `setOverride(name, current ?? true)`, which is also the engine's rule ("the object takes the
  plate's settings the first time an override reaches it").
- The list's footer is Qt's own honesty about foreign files: "N setting(s) from this object's file are
  not used here. They are kept and written back when the project is saved."
- The layer-height page: a band (`from`, `to`, `layer height`), **Apply to the band**, **Back to
  uniform**, and the count of bands the object has.
- Its doors: `Ctrl+Shift+P` (`main.qml:294`), the row's context menu (`objSettings`) and the rail's
  `layers` tool, which opens it on the layer-height page.

### What this built

- **`nextlayer_core::ObjectSettings`**: `overrides: Vec<(key, text)>`, `layer_heights: Vec<(z,
  height)>`, `foreign: Vec<ForeignSetting { key, value, reason }>`, on `Object` and on `LoadedObject`.
  Text rather than typed values on purpose: the engine is the only thing that knows what a setting's
  value looks like, it validates one at a time, and the file stores text. A typed mirror would be a
  third spelling to keep in step.
- **One command per edit**: `Command::SetObjectSettings { before, after }`, because the struct is a
  handful of entries, "drop every override" is one press, and replaying key-by-key is a way to get
  the order wrong. The label is derived (`object setting`, `drop overrides`, `variable layer height`,
  `uniform layers`), and an edit that changes nothing adds no history.
- **`Document::{set_object_setting, clear_object_setting, clear_object_overrides, set_layer_heights,
  set_layer_height_band}`**, all through one `edit_object_settings` (locked plate refused, unchanged
  value refused). `set_layer_height_band` is Qt's `setLayerHeightRange` exactly: clamp the band to the
  object, refuse an empty one, and write `[(bottom, base), (from, base), (from+0.001, height),
  (to−0.001, height), (to, base), (top, base)]` with consecutive duplicates dropped — the epsilon
  pairs are what make the engine's "a layer whose bottom sits at or above z" land *inside* the band.
  A profile with a falling `z` or a non-positive height is refused here, not at slice time.
- **The adapter carries it both ways**: `plate_from_objects` applies the overrides with
  `Plate::set_object_setting`, records the kept foreign settings (so a save writes them back out),
  and sets the layer heights; `objects_from_plate` reads them back, rebuilding each override's text
  through `Settings::key_value` — the engine's own inverse of `apply_key`. **The project format did
  not change**: HFW's part already stored `<setting>`, `<layer>`, `<foreign>`, so the file needed no
  new version, no manifest bump and no migration.
- **The dialog** (`apps/nextlayer-desktop/src/shell/object_settings.rs`): 720 × 680, centred over the
  window, no dim, the header (`name`, `N override(s)`, close), the two tabs with **Drop every
  override**, the settings list in engine surface order (54 rows, the overridden ones tinted with
  their editor under them), Qt's foreign-settings footer, and the layer-height page with the band.
  It takes the keyboard while it is up — the same pending-focus rule the `?` window follows — so
  `Escape` closes the dialog instead of clearing the selection and a character belongs to the field.
- **Validation is the settings page's**: a value goes through `nextlayer_hfw::settings::Overrides`
  before it reaches the document, so the same words come back for the same mistake and the same
  spelling is stored.
- **The channel**: `object-settings open|close|toggle|layers`, `object-setting KEY=VALUE`,
  `object-reset KEY`, `object-band FROM TO HEIGHT`, `object-uniform`, and `state` gained
  `object-settings`, `object-overrides N` and `layer-bands N`.
- **`Ctrl+Shift+P`** as a real keymap row (`Action::ObjectSettings`), and a `tune` button in the
  drawer's **title** row as the visible door — an extra door to a control Qt has, because the row
  context menu is not built (D98) and the drawer's footer is exactly where the selection card paints
  over it.

### Verification — the stage's done-when, measured on the owner's Benchy

```
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "select 1"
tools/nl-cockpit cmd "slice"                     → 161 layers · 3.33 m filament · ~44 min
tools/nl-cockpit cmd "object-band 5 20 0.12"
tools/nl-cockpit cmd "slice"                     → 234 layers · 3.12 m filament · ~58 min
tools/nl-cockpit cmd "object-band 5 20 0.40"
tools/nl-cockpit cmd "slice"                     → 158 layers · 3.34 m filament · ~44 min
tools/nl-cockpit cmd "object-uniform"            → back to the printer's 0.30 mm
tools/nl-cockpit cmd "object-setting infill_density=60"
tools/nl-cockpit cmd "slice"                     → 161 layers · 6.66 m filament · ~1.0 h
tools/nl-cockpit cmd "object-reset infill_density"
tools/nl-cockpit cmd "slice"                     → 161 layers · 3.33 m filament · ~44 min
```

The band moved the layer count in **both** directions around the profile's own 0.30 mm height, and a
per-object infill density doubled the filament without moving a plate-level setting. (Qt's own table
proves 125 → 84 on a cube at 0.20 → 0.30; the direction is the same claim.)

The band is also the first time this application produced **thin** layers: 0.12 mm inside the band
against a 0.30 mm profile, which is HFW's `min_layer_height` doing its job.

**Round trip through the real app**: `object-setting walls=5` + a six-band profile, `save-project
/tmp/object-settings.3mf`, `open` it, and `state` reports `object-overrides 1` and `layer-bands 6`.
**Gate 417 passed, 8 skipped** (was 407). New tests: four in `nextlayer-core` (one undo step per
edit and no entry for an unchanged value; dropping the overrides keeps layers and foreign settings; a
band covers the object and refuses empty/negative/falling ones; a locked plate refuses), one in
`nextlayer-hfw` (a part's recipe survives save → open, and all three reach the engine's plate), and
five shell tests (opens on a selection and refuses on nothing; a value at the channel is normalised
and resets; a refused value says why and writes nothing; the band writes a covering profile;
`Escape` closes the dialog and a typed value lands on the object).

### Still differs from Qt

- **Painting** — the dialog's third block (brush kind, radius, shape, overhang-only, the three paint
  modes) is not built, because this document has no paint channels at all. That is a feature of its
  own, not a row of this dialog.
- **Per-volume overrides** — no volume concept here (D98).
- **The collapse-to-chip** and Qt's dragged position.
- **The row's context menu** (right-click → `objSettings`, `objSettingsReset`, …).
- **`Shift` range-select** in the list, as in the drawer (F-13).
- The list is **not hoisted** to show overrides first, and is not scrolled to one on open: Qt does
  neither, and the tint plus the count is its way of answering "what is different".
- Qt's dialog has the row's value with a stepper; this one is a text field, the same control the
  settings page gives every kind. `Kind::validate` still refuses what the engine would refuse.

## D100 — The rotate and scale cards, and the handles they need (none)

Stage 11's last three items. The plan's wording was "transform cards for rotate and scale (the move
card exists), and the gizmo handles they need — Qt draws no handles on a bare selection, so they stay
gated on the tool". Read against the reference, both halves turned out to be different from what
that sentence implies.

### What Qt has

- **One card, not three.** `views/TransformPanel.qml`, 300 × 220: `visible: root.hasFields`, a title
  that *is* the tool's name (`rotate → "Rotate"`), a close button that disarms the tool
  (`onDismissed: root.activeTool = ""`), and one `Field` block per tool —
  `X / Y / Z degrees` (three `NumberField`s, `(width − xs*2)/3` each, unit `°`),
  `Uniform factor` (one, full width), `Centre on X / Y` (two, units `x`/`y`) — with `centre` (move
  only) and `drop` (move and rotate) in a footer row. Values are **absolute**, seeded from the
  object when the tool is armed (`main.qml:929-945` `seedTransformPanel`, whose own comment is about
  the bug of opening on leftover 125/110 defaults), and every edit commits as it is typed:
  `rotateSelected → PlateDocument.setRotation`, `scaleSelected → setScale(vec3(f,f,f))`,
  `moveObjectTo → setPosition(x, y, keep z)`.
- **The gizmo is move-only, and only in Model mode**: `Viewport.qml:774-787`, `visible:
  root.mode !== "preview" && root.moveEnabled && PlateScene.hasGizmo`, drawn `NeverDepth`. There is
  no rotate or scale handle anywhere in the reference — those tools take numbers.
- The rail's first group is `move, rotate, scale, face` (`main.qml:399-404`), icons `open_with`,
  `rotate_right`, `open_in_full`, and pressing the armed tool puts it away
  (`arming = root.activeTool !== id`).
- `NumberField.qml` puts a `−` stepper at the left, the value right-aligned, the unit beside it
  **only when the field is wide enough** (`visible: width >= 130 + units.width`), and `+` at the
  right — which is why the three rotate fields carry no `°` and the caption names the order.

### What this built

- `transform_panel::Tool` — `None`, `Move`, `Rotate`, `Scale` — carrying each tool's title, fields,
  caption, and which footer buttons it has. `visible()` is Qt's `hasFields`: no tool, no card.
- **The card is rewritten to Qt's anatomy**: title + close, the object's name, one caption and one
  row of Qt's compact `− value [unit] +` cells (three for rotate, two with `x`/`y` for move, one
  full-width for scale), and the `centre`/`drop` footer. The scale field writes all three axes
  (`setScale(vec3(f,f,f))`), which is the one place a field is not its own axis.
- **Arming** replaces the old `tool_move: bool`: `Shell::arm_tool` toggles, `set_tool` sets, one tool
  at a time, and the viewport's gizmo flag is `tool == Move` — the same gate Qt's `moveEnabled` is.
  `Command::Tool` takes `move|rotate|scale|none` and refuses anything else **by name** (`face` is not
  built, so it is not accepted).
- **The rail** gains `rotate_right` and `open_in_full` in Qt's group and order, with Qt's hints.
- **`scale F`** on the channel, because a card whose one field cannot be typed into from a script is
  a card that cannot be verified here — the same reason `rotate X Y Z` exists.
- Arming another tool **drops a half-typed number** rather than committing it onto a card that is no
  longer showing it.

### The engine panic this found, and what the app now says

Rotating the Benchy 15°/45° with supports on makes **HFW panic**: `attempt to subtract with
overflow` at `crates/support/src/lib.rs:823` in `hfw-support` (unsigned `(cx - x0)` where `x0` is a
`(usize, usize)` minimum — it can only underflow if the members are not the pairs the code assumes).
It is the engine's fault, not a setting's: the same plate slices with `support=off` (259 layers).
The app used to report `the slice thread died`, which told a person nothing; the per-plate slice now
runs under `catch_unwind` and reports the panic's own sentence plus whose bug it is, and the
remaining plates still slice. **This is a report for the HFW repository**, and a workaround (per-object
`support=off`) is available in the object settings dialog.

### Verification

```
tools/nl-cockpit cmd "select 1"; tools/nl-cockpit cmd "tool rotate"
tools/nl-cockpit cmd "rotate 0 0 45"      → ok rotated to 0.0,0.0,45.0; the card reads 45.0
tools/nl-cockpit cmd "tool scale"; tools/nl-cockpit cmd "scale 1.5"
                                          → ok scaled to 1.50; the card reads 1.50
tools/nl-cockpit cmd "tool move"          → the axis gizmo appears; `tools` says `handles drawn`
```

Captures: `/tmp/screenshot-2026-12-06_rotate-card.png` (three fields `− 0.0 +` under `X / Y / Z
degrees`, `drop`), `..._move-card.png` (`Centre on X / Y`, two fields with `x`/`y`, `centre` +
`drop`), `..._scale-card.png` (`Uniform factor`, one field reading 1.50), `..._move-gizmo.png` (the
three axes and two plane handles over the Benchy). **Gate 423 passed, 8 skipped** (was 417). New
tests: four in `transform_panel` (the card's fields per tool and `from_id`; a typed angle turns the
object and is one undo step; a typed factor scales every axis; arming another tool drops a
half-typed number) and one shell test (one tool at a time, only move draws handles, an unbuilt tool
name is refused), plus the panic-message test in `slice_panel`.

### Still differs from Qt

- **`face`, `cut`, `measure`, `text`, `duplicate`** cards stay unbuilt; each needs its tool.
- Qt's card has **no object-name line**; ours shows the selected object's name because the card can
  be open while the selection changes underneath it (a second title is cheaper than a wrong number).
- Qt's move card has **no Z field**, and neither does ours: Z is `drop`'s business, exactly as in
  the reference. The channel still has `placement X Y Z`.
- Qt's card is dragged by nothing (it has no drag) and sits at the viewport's top-left, over the
  rail's top buttons — mirrored as it stands.
- The gizmo's look (line colours, plane squares) is our own: Qt draws `gizmoGeometry` with vertex
  colours and **arrows** at the handle ends. Ours is lines and plane quads; D94's chrome work did not
  touch it, and Qt's frame cannot be reproduced for the gizmo (it needs a selection at capture time).

## D101 — The project remembers its printer

The last item on the thread D97 started. A project held every plate, its lock, its objects and (since
D97) each plate's bed — but not the three names it was set up with, so opening a project on another
profile silently sliced someone else's plates with the wrong machine, the wrong process and the wrong
filament. Everything on the plate was right and the print was wrong, which is the worst shape a data
loss can take.

### What Qt has

`PlateDocument::documentMetadata` writes `print_setup { printer, process, filament }`
(`PlateDocument.cpp:3326-3331`) beside the plate list and the tool colours; `setPrintSetup` keeps the
three names in the document, and the reader takes them back (`:3444-3446`). Opening then either
resolves them or refuses: `main.qml`'s `onRememberedPrinterMissing` says "the printer last used, X, is
no longer in the profile list" rather than carrying on with whatever was open. Names, not values — the
values are the presets, which are the user's.

### What this built

- **`nextlayer_hfw::project::PrintSetup { printer, process, filament }`**, written into the manifest
  as `print_setup` (**manifest version 3**; a version 1 or 2 file reads back `None`, never an invented
  name, and a bare HFW project has none at all). `is_empty` and `description` are there so a caller
  cannot mistake "three empty strings" for a setup and so a panel has one sentence to show.
- **`save_document` takes the setup** (`Option<&PrintSetup>`), and `SlicePanel::save_project_path`
  passes the three names in force, so every save from now on carries them.
- **`open_document` returns `OpenedProject { plates, setup }`** — one struct instead of a bare
  `Vec<ProjectPlate>`, so the file's own facts travel together. `ProjectFile::Document` carries it;
  `model::Opened::Document` carries it; the viewport hands it back once through `take_opened_setup`.
- **`SlicePanel::adopt_print_setup`** is Qt's rule: each name the library has is chosen, a name it
  does not have is reported by name, and **nothing is forced** — a profile that resolves to nothing
  is worse than one that resolves to the wrong printer. The status line says which happened:
  `opened setup-test.3mf — set up for Voron 2.4 350 · voron 2.4 · 2.4 ABS` or
  `… this library has no X — staying on …`.
- The adoption happens **before** `note_opened`, because choosing a preset clears the panel's saved
  path: the file that was just opened is where the work belongs.

### Verification

```
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "preset machine Voron 2.4 350"      # the project is set up for this one
tools/nl-cockpit cmd "save-project /tmp/setup-test.3mf"
tools/nl-cockpit cmd "preset machine Voron 0.2"          # the wrong one is now in force
tools/nl-cockpit cmd "open /tmp/setup-test.3mf"
tools/nl-cockpit state | grep ^machine                   # → Voron 2.4 350
```

The toast reads `opened setup-test.3mf — set up for Voron 2.4 350 · voron 2.4 …`
(`/tmp/screenshot-2026-12-06_setup-adopted.png`), and `modified no` afterwards, which is the check
that adoption did not cost the saved path. Two adapter tests (a setup survives save → open; a
hand-built **version 2** manifest opens with `setup: None`) and one app test (the file's own presets
are adopted and reported; a name the library lacks changes nothing and is named). Gate
**426 passed, 8 skipped** (was 423).

### Still differs from Qt

- Qt keeps the three names **in its document** and re-applies them on every save; here they are the
  slice panel's, read at save time. One source, not two — but it means a save made after switching
  presets records the new ones, which is what Qt's `setPrintSetup` does too when the panel changes.
- Qt's view also carries `tool_colours`, the brush radius and shape, and per-object `source` paths in
  the same metadata block; none of those exist here yet.

## D102 — The toolpath reads as lines, not as slabs

Reported from the app, with three captures: our preview at layer 161 looked **blocky**, "not like
layer lines like other slicers", and the blue top surface was "very bad". D98–D101 were about what
the application *knows*; this is about what it *shows*, and the report was right.

### What was measured first

The question the diagnostic exists for — is the blockiness the engine's plan or the renderer's
drawing? — is answered by `crates/nextlayer-hfw/src/toolpath.rs`'s `do_beads_tile`:

```
NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl cargo test -p nextlayer-hfw do_beads_tile -- --ignored --nocapture
Top surface  n=  2191 gap min -0.000 median -0.000 max +21.600
Solid infill n=  2247 gap min -0.000 median -0.000 max +18.400
```

Adjacent solid-fill beads are **exactly one width apart**; the plan is right. So a renderer that
draws every bead at its printed width, all tops coplanar and all the same colour, produces one
**flat slab** — which is what the top surface was. Nothing was wrong with the slice.

### What the reference does, and what it cannot show here

OrcaSlicer's preview (the owner's capture) shows individual lines on solid surfaces, and the Qt
application's preview is `libvgcode` — the same instanced-ribbon renderer, one vertex per segment
expanded to a quad in the shader. So the reference draws ribbons too; what differs is that its
ribbons read as lines.

The Qt application's preview **cannot be photographed on this machine**: the spec's
`--preview … --smoke --shot` command renders the chrome (legend, G-code window, sliders, footer) and
prints `smoke: GcodeView never initialized` — the GL item does not come up headless, so the 3D half
of that frame is empty. That is a limit of the check, not of the app; recorded here so nobody
re-runs it expecting a picture.

### What was built

**A bead is a truncated prism, not a box** (`crates/nextlayer-render/src/scene.rs`, `push_bead`): the
top face is inset by `BEAD_SEAM_MM` (0.06 mm, with a floor at a quarter of the width) and the flanks
slope out to the printed width at the base. Two beads that tile exactly then touch at their bases and
leave a shallow V-groove between their tops; the groove's flanks face sideways, the shader's sky term
darkens them, and the surface reads as lines. The same groove runs between consecutive layers, so a
wall reads as layer lines too.

The first attempt was to draw every bead *narrower*, which is a one-line change and looked right on
the roof — but it opens a slot straight through the layer, and what shows through it is whatever bead
is underneath (on a thin top surface, a perimeter loop of the layer below **in its own colour** —
orange lines among the blue). A groove that never breaks the surface cannot do that. Both attempts
were photographed; the groove is the one that survived.

**`zoom LINES` on the channel** (`zoom 20` to get close, `zoom -20` back out): the scroll wheel is the
only way to get near a part and nothing on this machine can inject one, so before this every preview
capture was the whole plate and a 20 mm cube was fifty pixels. It is how the captures below were made.

### Verification

```
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd slice; tools/nl-cockpit cmd "wait 400"
tools/nl-cockpit cmd "select 1"; tools/nl-cockpit cmd "zoom 20"
tools/nl-cockpit shot /tmp/pv-final.png
```

`/tmp/pv-final-crop.png`: the deck's top surface shows fine parallel lines; the cabin's sloped walls
show layer lines; the hull's curves read as printed layers. `/tmp/cube-zoom2-crop.png` is the same
change on the 20 mm cube — a solid blue top with visible line structure.

**Gate 427 passed, 9 skipped** (was 426; one new render test asserts the top face is
`width − BEAD_SEAM_MM` across and the base is the printed width).

### Still differs from Orca, honestly

- Orca shades each line with its own ambient occlusion and draws a darker edge; ours has one
  directional light plus a sky term, so the seams are softer than the reference's.
- Orca's colours are its own theme; ours are `role_color`'s, and the Qt application's own palette for
  the toolpath is a different set again. That is a comparison nobody has made yet.
- The seam is a *rendering* number (0.06 mm), not a print number: no setting changes it, and it is
  deliberately not in the settings surface.

## D103 — The HFW pin moves to the support fix

HFW `c5a3bf4` is pushed to `origin/master` and `crates/nextlayer-hfw/Cargo.toml` pins it (it pinned
`5502f46`). The rev carries exactly one change — the `contact_nodes` underflow that panicked the
slice thread on rotated plates with supports on (`docs/BUGS.md` in HFW, reported from here) — and the
same plate that panicked now slices on the pinned dependency: Benchy turned 15°/45° with supports on,
`259 layers · 3.24 m filament · ~57 min`. Gate re-run after the bump: 427 passed, 9 skipped.

Bumping a pin is deliberate, not routine: the app must be gated against the new engine, and the
engine's own gate must have run (it did — HFW's test suite plus its 83 end-to-end sections; the four
`hfw-engine::closing` tests that need a model this machine lacks fail exactly as they did before the
change).

## D104 — The preview in the reference's palette, and what the bead is not yet

Reported again after D102, with the owner's own captures of this application, of OrcaSlicer and of
the older Qt prototype: "it still doesn't look right… this looks square, I think Orca's 3D view is a
round bead… the blue top layer overlaps the perimeters." Three separate claims, and only two of them
could be settled here.

### The references, and which of them can be photographed

- **The Qt application's preview can be captured after all — live, not headless.** The spec's
  `--preview … --smoke --shot` under `QT_QPA_PLATFORM=eglfs` prints `smoke: GcodeView never
  initialized` and renders the chrome only; run the *same* command with the ordinary Wayland
  platform, on an empty workspace so the window is full width, and it prints `gcode view: 3 frames`
  and writes the toolpath. That is the reference picture now: `/tmp/qt-ref.png`, 1902×1058.
  **`--view yaw,pitch,zoom` does not survive the load** — the QML frames the plate after the property
  is set — so the model is always ~150 px wide and the capture has to be cropped and upscaled to
  read the texture.
- **OrcaSlicer cannot be driven here.** It launches and loads a file from the command line, but
  switching to Preview is a click and this machine cannot inject one (`hl.dsp` has no keystroke or
  scroll dispatch, and neither `wtype` nor `ydotool` is installed). Its CLI refuses to slice with the
  profile it has: `Relative extruder addressing requires resetting the extruder position at each
  layer… run found error, return -51`. So Orca is represented by the owner's capture, and the Qt
  application — the same `libvgcode` renderer — stands in for it.

### The palette, mirrored

`src/qt/src/FeatureColors.hpp` is one table with a reason written above it: "the types a printed
part actually shows are far apart — walls warm (orange, amber), fill cool (violet, orchid), the
visible top surface bright mint, bridges cyan, supports green". `role_color` now carries those
values, role for role:

| role | reference | ours now |
| --- | --- | --- |
| Outer wall / external perimeter | `#ff6a00` | same |
| Inner wall / perimeter | `#ffd400` | same (and `Thin`, which the reference has no row for) |
| Sparse infill / internal infill | `#7b4bff` | same |
| Solid infill | `#c04bff` | same |
| Top surface / top solid infill | `#00e6a8` | same |
| Bridge | `#00c2d1` | same |
| Support / support interface | `#3bb143` / `#a4de4a` | same |
| Skirt / brim | `#6d8bff` | same |
| Ironing | `#b6e600` | same |
| Custom | `#dcdcdc` | same |

Before this, the top surface was a saturated **blue** and the walls orange-amber; the owner's "the blue
top layer looks very bad" is answered by the mint the reference uses, and the legend's dots follow the
same function, so the panel and the picture cannot disagree.

### The caps: only a bend reaches past a bead end

`BEAD_CAP_FRACTION` used to reach half a width past *both* ends of every bead, on the argument that a
bend needs the overlap to hide its notch. At the end of a chain there is no bend: a fill line that
stops at a perimeter had its ribbon lying 0.2 mm over the wall — "the top layer overlaps the
perimeters". `Joints` now counts bead ends per layer by role on a 0.01 mm grid, and a bead reaches past
an end only where another bead of its role also ends there. Two tests pin it: a lone bead starts and
ends exactly where it says, and two beads meeting at a corner reach past the joint but not past their
far ends.

### The round bead: two designs tried, neither landed

The owner's hypothesis — "Orca's 3D view is a round bead" — was implemented twice and photographed:

1. **A half-ellipse cross-section, four facets, base at the layer bottom.** Round, and wrong: a dome
   that reaches the layer bottom leaves a valley the full height of the layer between neighbours, so
   you look straight down into the layer below, and what is down there is a perimeter loop *in its own
   colour* — orange bars across a mint top surface.
2. **A printed body with a shallow domed cap** (crest at the layer top, shoulders 45 % of the height
   below, body at the printed width underneath). The bars were still there, which is the useful
   finding: **the bars are not caused by the cross-section.**

Both were reverted; the gated shape is D102's trapezoid (printed base, inset crest, two flanks), and
the seam went back to 0.06 mm. The bars are therefore an open question, and `toolpath.rs` gained the
diagnostic that answers it: `roles_on_the_top_layer` prints what the plan holds for the topmost layer.
On the Benchy that layer is the chimney's ring — 90 outer and 90 inner wall beads, **no fill at all** —
which is correct for a chimney, and means the bars on a *deck* have to be looked at on the layer that
deck lives on, not on the last one.

### Verification

- **Gate 427 passed, 10 skipped** after the palette, the caps and the reverted cross-section; the ten
  skipped are the by-hand diagnostics, `roles_on_the_top_layer` included.
- Captures: `/tmp/qt-ref.png` + `/tmp/qt-ref-tight.png` (the reference), `/tmp/ours-final2.png`
  (ours, same model, same layer, palette mirrored), `/tmp/compare-qt-vs-ours.png` (the two stacked).
- The one that failed is kept as a record: `/tmp/ours-v3.png` (dome) and `/tmp/ours-v4.png` (shallow
  cap) both show the orange bars, which is what moved this out of the renderer's column and into the
  plan's.

### Still open

1. **The wall-coloured bars over filled surfaces.** Data first: `roles_on_the_top_layer`, and the same
   dump for the layer a deck lives on. If the plan holds walls there, HFW's layer plan is the owner of
   the defect; if it does not, the renderer is drawing the layer below through something.
2. **The bead's cross-section.** Once (1) is answered, the rounded profile is a small change with a
   measured cost (four facets instead of three faces is 4/3 of the toolpath geometry: 54,193 beads is
   31 MB now and 42 MB then).
3. **Orca as a reference needs a person**: either a saved `.3mf` with the sliced plate, or a capture
   taken by hand. There is no headless route on this machine.

## D105 — The bead is a lidded barrel, and the reference was measured, not guessed

The owner supplied what D104 could not produce: **three captures of OrcaSlicer's own preview** of the
Benchy, plus the G-code Orca wrote for it. That file settles the geometry numerically, and the
captures settle the look. This entry replaces D104's open question with an answer, and reverts D104's
`BEAD_SEAM_MM` argument with a measured one.

### What the reference is, measured from its own G-code

`~/downloads/3DBenchy_PLA_39m45s.gcode`, written by OrcaSlicer 2.5.3 for "Voron 2.4 350", process
"0.20mm Standard@Voron", filament "Generic PLA":

| | reference | ours, before this entry |
| --- | --- | --- |
| layer height | 0.2 mm, **240 layers** | 0.2 mm profile gives 240 too — but the app was *slicing at 0.3 mm* (see below) |
| extrusion width | 0.400 mm median, every wall role | 0.40 mm |
| sparse infill width | 0.450 mm | 0.45 mm |
| filament | 3.88 m | 3.51 m |
| print time | 39 m 44 s | 56 m |

The widths agree exactly, so **spacing equals width in the reference too** — beads touch edge to edge
(`;WIDTH:` on 20 963 moves, `;TYPE:` on 11 roles). D104's premise, that the cross-section is what makes
a line read, is right; what was wrong was the section.

**The profile was the other half of the complaint.** The application was slicing at **0.3 mm**
("Voron 2.4 350 · 0.30 mm layers", 161 layers) while the reference was 0.2 mm — a 0.4 × 0.3 bead is
nearly square, which is what "blocky" looks like. The "Voron 0.2" process preset gives 240 layers and
the same 0.2/0.4 proportion as the reference; that is the profile any comparison must use.

### The section: an ellipse spanning the layer, not a dome on it

Read off the reference's extreme close-up (2 mm across, `screenshot` #2): each layer's line is a barrel
— widest at **mid-height**, tapering to a line at the layer's top and bottom edges, with a dark crease
where two layers meet. Two earlier attempts failed against that:

- D102's **trapezoid**: crest inset by 0.06 mm, flanks 0.06 mm wide against a 0.2 mm layer — a rounding
  error at preview scale, so the bead read as a box.
- D104's **half-ellipse**: round, but its widest point was the layer's *bottom*, so a wall read as a
  stack of upward cones with the sharp edge at the bottom of every layer.

`push_bead` now draws the full ellipse, `FACETS = 4` quads round it (24 vertices), **plus a lid at each
end** (2 triangles, 12 vertices). The lids are the part that is not obvious: the section tapers to a
line at the layer's top and bottom, so an end left open is a **lens-shaped hole**, and a row of them
along a chain end is a visible line of dark wedges — which is exactly what the first capture with the
barrel showed. With the lids the same capture shows orange planes and no holes.

The bead is also drawn `BEAD_OVERLAP_FRACTION = 0.01` wider than its extrusion each side (4 µm on a
0.4 mm bead): two neighbours of a layer then overlap along their widest lines, sealing the groove
between them at the height where it would otherwise open onto the layer below. That, not the seam, is
what stops the "orange bars across a mint top surface" of D104 — the bars were the layer below seen
through an open groove, and the groove is now closed.

### Cost, measured

74 144 beads on the Benchy at 0.2 mm (`nl-cockpit state`: "240 of 240 layers · 74k beads"). At 36
vertices × 44 bytes (`MeshVertex` is position, normal, colour, UV as 11 `f32`) that is **117 MB of
preview geometry**, against 58 MB for the 18-vertex bead of D102. It builds and draws fine on this
machine; it is the largest single allocation in the application, and it is the number that makes
D100's instanced toolpath (F-10 in the plan) worth doing rather than theoretical.

### Verification

- **Gate 427 passed, 10 skipped.** New and rewritten tests: the bead's crest is a line on the axis at
  the layer top, its widest line is at *mid-height* and not at either boundary, its foot faces
  straight down into the layer below, and it is wider than its extrusion; the union of a wall's beads
  is opaque (the notch test).
- Captures, all at 0.2 mm, same model, same layer range: `/tmp/ours-02-lid.png` (whole superstructure),
  `/tmp/ours-02-lidzoom.png` (the 2 mm close-up that matches the reference's #2), and
  `/tmp/ours-02-lidzoom-crop.png` — no holes, ribbed walls, mint top-surface ribbons in grooves.
- The failing intermediate is kept: `/tmp/ours-v5.png` is the barrel **before** the lids, and the row
  of dark wedges down the seam is what a missing lid looks like.

### Still open

1. **Ambient occlusion.** The reference darkens its creases; we rely on the section's own shading. A
   depth-only pass would close the remaining gap in mood, and it is the last look difference worth
   naming.
2. **Seam markers** (`Seams` is a row in the reference's legend; 744 of them, 0.9 m). We have no seam
   role, so our aligned seam shows as bare lids.
3. **The 56 minutes against the reference's 40**: a slicing-side difference (speeds, infill pattern),
   not a look one, and out of scope here.

## D106 — The section is taller than its layer, and a bead stops at its own ends

The owner photographed two more defects in D105's preview and named both precisely: "where the cabin
of the benchy is, the bottom of it is floating and looks like it's missing a layer", and "at the front
of the boat on the curves it looks like little bumps in the outer walls". Both were the drawing, and
both are fixed here.

### The section was exactly one layer tall, which is one layer too short

D105's ellipse spanned `[layer bottom, layer top]` and tapered to a line at both boundaries. Two
beads of consecutive layers therefore met along a **line**, and a line has no width:

- along the foot of every wall there was a groove whose floor was the layer below,
- and where a wall starts on a horizontal surface — the cabin on the deck — the groove was open on
  both sides, so the surface simply stopped one taper above the deck.

That reads as "the bottom of the cabin is floating", and no amount of shading hides it, because there
is nothing there to shade. A printed bead is *taller* than its layer — the nozzle presses it into the
one below — so the section now is ([`BEAD_BULGE`] = 1.4):

- centred on the layer's mid-height,
- rising `0.2 × layer height` above the layer's top and the same below its bottom,
- so consecutive layers **interpenetrate** and meet in a concave crease instead of along a line.

Cost: nothing. The vertex count is unchanged (24 + 12 per bead), because the section is the same
ellipse, only taller.

### A bead no longer reaches past its own ends

`BEAD_CAP_FRACTION = 0.5` made every bead at a bend reach half a width past the vertex, to hide the
notch two *rectangles* leave on the outside of a turn. With a lidded elliptical section the notch is
closed by the lid, and the extension had no job left — it only ever showed as a tab sticking out of
the outside of a curve, which is what the owner saw on the bow. Where the chords are shortest the tabs
came closest together, which is why a smooth hull read as a beaded edge.

So the extension, `Joints`, and their test are gone; a test now asserts that a bead's widest line
reaches past its own end only by its own half width.

### What the plan was doing, checked rather than assumed

The bumps could have been the plan, so it was measured before the drawing was blamed:

```fish
NEXTLAYER_DIAG_MODEL=~/downloads/3DBenchy.stl NEXTLAYER_DIAG_LAYER=46 \
    cargo test -p nextlayer-hfw how_loops_close -- --ignored --nocapture
```

- **Every wall chain closes exactly** — gap `0.000 mm` from a chain's last end back to its first
  start, on all six of layer 46's chains.
- **Two beads reverse**, both at `x ≈ 71.8`, the stern's own face: an 8.6 mm bead down the side
  followed by a 0.22 mm bead back up it (165° and 158°). That is a seam-closing overlap, and it is
  recorded in HFW's `docs/BUGS.md` rather than papered over here — a preview draws it as a bump, and
  it is material in the wrong place.
- `beads_per_layer` finds no empty layer: the median is 274 beads and the smallest layers are the
  chimney's, so "a missing layer" was never a hole in the plan.

### Verification

- **Gate 427 passed, 13 skipped** (three are the by-hand diagnostics added for this).
- Captures, 0.2 mm, whole model, all layers: `/tmp/check-frame.png` (framed) and
  `/tmp/check-cabin2.png` — the cabin's foot meets the deck without a groove; the hull's bow curve is
  smooth. `/tmp/fix-layer46-crop.png` is the single-layer view, where a wall's foot and the fill
  beside it are now flush.
- The before is `/tmp/ours-02-lid.png` from D105: the same view, with a dark line under the cabin and
  a beaded edge on the bow.

### Still open

1. **The seam's reversal at the stern** (HFW `docs/BUGS.md`, "A perimeter can reverse direction at the
   seam"): two beads per layer, once per layer, in one place.
2. **The step along the top of a wall** where it meets a lower fill — visible at the deck's rim in
   `/tmp/check-cabin2.png`. That is the top solid's own height difference, not the section.
3. **Ambient occlusion**, still the last difference in mood from the reference.

## D108 — The camera takes the reference's buttons, and the cockpit gets a workspace

The owner's report was about the *loop* rather than the model: "make it so you can open and control
all of next-layer rust so you can really see what you are doing, also you always open it on the
workspace with pi open, it should always open in empty workspace so nothing is cut off or squished.
Then camera controls need to be different, middle should rotate, left click should pan, look how
next-layers viewport controls are and make rust version the same."

### The camera: what the reference actually does

The buttons were **read out of the reference**, not chosen, because its own input test asserts them:
`~/dev/NextLayer/src/qt/src/main.cpp`, `--input-test`:

```
dragTest(window, viewport, Qt::LeftButton,   QPoint(700, 420), QPoint(90, 40), "orbit background");
dragTest(window, viewport, Qt::LeftButton,   QPoint(1100, 620), QPoint(60, -30), "orbit on model");
dragTest(window, viewport, Qt::RightButton,  QPoint(900, 500), QPoint(80, 40),  "pan right");
dragTest(window, viewport, Qt::MiddleButton, QPoint(900, 500), QPoint(-60, -20),"pan middle");
…wheel… "zoom after wheel up"
```

and its viewport (`qml/views/Viewport.qml`): `onPressed` sets `panning = button is Right or Middle`;
`onPositionChanged` pans while `panning`, drags the object when the left press landed on one, and
otherwise `yaw += dx * 0.4; pitch = clamp(-89, 89, pitch + dy * 0.4)`; `onWheel` multiplies zoom by
`0.88^steps`.

So the reference is **left = orbit, right or middle = pan, wheel = zoom**, and the request's "middle
should rotate, left click should pan" is the other way round. This entry follows the reference: the
standing rule is that the application behaves exactly like the Qt one, and a mapping that disagrees
with it would be a difference a user finds in the first minute. If the owner wants the middle
button on orbit instead, `begin_camera_drag(event, Drag::Orbit)` in the middle/right arm of the press
handler is the one line.

What changed here:

- **Left drag orbits**, over the plate *and* over the model — the reference's `orbit on model` row.
  A press that lands on an object still selects it and still drags its body (the reference does the
  same while `dragSelectedEnabled`, which is "in model mode"), and a press on empty plate orbits
  instead of doing nothing.
- **Right drag pans**, as the middle already did. `Drag` became `CameraDrag { mode, button,
  travelled }`, because the release has to know which press it is ending and how far it went.
- **A left press that does not travel is a click**: `CLICK_TRAVEL_PX = 4`, the reference's own
  threshold, so an orbit that barely moved does not clear the selection and a click does.
- **`R` resets the camera**, in the keymap table beside `F` and `P`, so the reference's key works
  and `?` lists it (`Action::ResetCamera` → the same `reset_camera` the channel calls).
- **The numbers are the reference's**: `ORBIT_RAD_PER_PX` = 0.4°/px (was 0.573°/px, an
  approximation nobody had measured) and the pitch clamp is ±89° (was 89.9°). `ZOOM_PER_LINE` was
  already 0.88.
- **`?` lists the gestures**, in the reference's `Camera` group, beside the keys: a camera nobody
  can find is the same failure as a key that does nothing (D89). `keymap::GESTURES` holds them, and
  a test asserts each row names a button or the wheel.

### The cockpit: a workspace of its own, and a shutter that waits for it

Every capture in the last three sessions was taken by hand around the tool: move the terminal off
the workspace, focus the app, `grim`, move back — and three of them came back as photographs of the
terminal, because a tiled window beside it is squashed and `grim` photographs whatever is on top.

`tools/nl-cockpit` now owns that:

- **`start`** picks a free workspace on the focused monitor (the *highest* free one, so the low
  numbers stay for the person at the keyboard), focuses it, launches there, waits for the socket,
  and puts the desktop back where it was. The pair is remembered in
  `$XDG_RUNTIME_DIR/nextlayer-rust/cockpit.json`, so **`stop`** returns the desktop too.
- **`shot`** raises the window's workspace, waits 0.45 s for a frame (a capture in the same tick as
  the switch photographs the desktop's own animation), photographs the window by its geometry, and
  restores the previous workspace — so a capture can be taken while the terminal has focus.
  `--no-raise` still exists for a case where the desktop must not move.
- **The camera is on the channel**, so a view can be aimed from a script and checked:
  `camera` (yaw, pitch, distance, target, eye), `camera reset` (the reference's `resetView`: iso,
  framed on the bed), `pan DX DY` (a drag in pixels, the same call the right button makes),
  alongside the `orbit`, `zoom`, `view` and `frame` that were already there. `state` gained a
  `camera` line.
- The client's verbs mirror them (`nl-cockpit orbit|pan|zoom|view|frame|reset|camera`), so a look
  is one command rather than three.

`orbit`/`pan` take **pixels**, not degrees: they are the pointer's own units, which is what makes a
scripted drag reproduce a hand's drag exactly. The old `orbit` help text said degrees and was wrong.

### Verification

- **Gate 430 passed, 14 skipped.**
- New tests: a left drag orbits and turns 40° per 100 px (the reference's number, to half a degree);
  a middle drag pans without turning; a right drag pans; a left click that does not travel selects
  and leaves the camera alone; every gesture row names a button or the wheel.
- Driven end to end through the new cockpit, from a terminal on workspace 1:
  `start` → "workspace 10 (desktop left on 1)" → `cmd slice` → 240 layers → `select 1` → `view iso`
  → `zoom 8` → `shot /tmp/look-iso.png` (1902×1058, the window and not the terminal) → `camera`
  reporting `yaw -45.0 pitch 32.0 distance 685.6`. `orbit 100 0` moved the yaw by exactly 40°.

### What the loop found about the perimeters

The same session used the new surface on the owner's "dots and little bumps in the perimeters", and
the answer is not in the renderer (HFW `docs/BUGS.md` has both halves of it):

- **The plan's wall contours arrive staircased.** On the Benchy at 0.2 mm the outer wall of layer 54
  has **31 joints that turn by more than 60°** (and twelve more by 20-60°); layer 100, the round
  hull, has **52**. A chorded curve at 0.4 mm steps turns by a couple of degrees a joint, so these
  are right angles at bead scale: the contour walks a staircase, and stacked over 240 layers the
  steps line up into the bumps a reader sees. `how_sharply_the_walls_turn` is the measurement.
- **Two beads per layer reverse at the seam** (an 8.6 mm bead down the stern, then a 0.22 mm bead
  back up it) — recorded earlier, and the same family.

Neither is the renderer's to fix: a preview that smoothed those contours would be drawing a print
the engine does not plan. The bead itself is a swept tube now (D107), so what is drawn is exactly what
the planner emitted.

### Still open

- **Smooth the contours in HFW** (its own bug entry), with `how_sharply_the_walls_turn` as the
  before-number: the target is "no joint turns more than 20° on a curved wall".
- **A left drag cannot be injected.** The channel drives the camera the way a drag does, but a real
  press-move-release sequence is only exercised by the tests; there is no pointer injection on this
  machine (D95's reason too).

## D109 — Every line type the reference lists, and two it cannot

The owner asked for the reference's feature list in the legend: "the feature types on next-layer have
way more options than this rust version, add them". Qt's list is the engine's own
`GCodeExtrusionRole`, seventeen entries, and the colours are `FeatureColors.hpp`'s. Ours had thirteen.

`ToolpathRole` now has sixteen, in the reference's order (which is also its legend's order):

| reference name | ours | where it comes from |
| --- | --- | --- |
| Skirt / Brim | `Skirt`, `Brim` | HFW's two adhesion kinds |
| Bridge infill / Bridge | `Bridge` | `Kind::Bridge`, `Kind::BridgeAnchor` |
| Internal bridge infill / Internal bridge | `InternalBridge` | **never emitted** — see below |
| Support material / Support | `Support` | `Kind::Support` |
| Support material interface / Support interface | `SupportInterface` | `Kind::SupportInterface` |
| External perimeter / Outer wall | `OuterWall` | `Kind::Side(0)` |
| Perimeter / Inner wall | `InnerWall` | `Kind::Side(n)`, n > 0 |
| **Overhang perimeter / Overhang wall** | `Overhang` | `Kind::Side(0)` whose measured `overhang` share is ≥ 0.5 |
| Gap fill / Gap infill | `GapFill` | `Kind::Middle` — HFW has always written its G-code label as `Gap infill` |
| Solid infill / Internal solid infill | `Solid` | `Kind::Solid` |
| **Bottom surface** | `BottomSurface` | `Kind::Solid` on the profile's first `bottom_layers` layers |
| Top solid infill / Top surface | `TopSolid` | `Kind::TopSolid` |
| Internal infill / Sparse infill | `Sparse` | `Kind::Infill` |
| Ironing | `Ironing` | `Kind::Ironing` |
| Wipe tower / Prime tower | `Custom` | **never emitted** — HFW has no wipe tower |
| Custom | `Custom` | the plate's own strokes |

Two are new information rather than a rename, and both come from data the plan already carried:

- **Overhang wall** is `Line::overhang` — the share of a path the engine measured as unsupported —
  which until now only fed speeds and fans. Half or more makes it the reference's overhang perimeter.
- **Bottom surface** needed the profile's own `bottom_layers` (widened by
  `bottom_solid_min_thickness`, as HFW's infill pass does), passed into `toolpath_from_job`.

Two rows are **deliberately not emitted**, because a legend entry that can never light up is a lie:
`Internal bridge` (HFW does not tell a bridge over infill from a bridge over air) and a wipe tower
(HFW has none). They keep their variants so a stored table or a future planner has the name, and the
legend lists only the roles the slice used (`roles_used`), which is what the reference does too.

Also renamed, to stop the labels disagreeing with the G-code: `Thin wall` → `Gap fill` (HFW writes
`Gap infill`), `Solid infill` → `Internal solid infill` (the reference's own wording).

The colours are `FeatureColors.hpp`'s, one per row: overhang `#ff3ea5`, gap fill `#ffb3c1`, bottom
surface `#2f6bff`, internal bridge `#7fd8e0`.

## D110 — The preview carries path identity, so it cannot mitre two loops together

Two different loops can share a point — the Benchy's stern does exactly that at 0.2 mm — and the
renderer used to decide "these two beads are one path" from geometry alone: if one ended where the
next began, they were joined and mitred. A 165° mitre across a coincidence of two *unrelated* loops
draws a flat plate standing out of the wall, and on an aligned seam that plate appears in the same
place on every layer, which reads as a column of blocks.

`ToolpathMove` now carries `path: u32` — which of its layer's paths the bead belongs to, filled by the
converter from HFW's own path list. A chain is swept per path, and a path is closed when *its own*
ends meet. Four bytes a bead; the guessing (a 0.01 mm joint grid, and the fold test) stays only as a
belt-and-braces check.

## D111 — The bead's section gets a flat foot

The ellipse of D105 tapered to a *point* at both ends of the layer. Where a wall stands on a
horizontal surface — the cabin on the deck — that leaves a wedge of air along the wall's whole foot,
and the wall reads as floating above the surface: "the bottom of the cabin is floating, like it is
missing a layer".

The section is now a rounded rectangle: a **flat foot** at the layer's bottom, vertical sides, and a
crown that takes [`CROWN_FRACTION`] of the height with a flat top [`CROWN_WIDTH_FRACTION`] of the
bead's half-width. Six corners, so 36 vertices a bead instead of 24. The layers either side still
interpenetrate it (`BEAD_BULGE`), so the crease between layers is kept; what is gone is the point.

**What was measured before the drawing was blamed**, with `wall_loops_per_layer` (a new by-hand
diagnostic) on layers 39-46: the deck's `Top surface` lies *inside* the cabin's footprint on layers
39, 40 and 41 (87, 85 and 84 beads), and from layer 42 the cabin is walls only — a hollow interior,
which is what the Benchy's cabin is. **There is no missing layer in the plan**; the crevice was the
section's pointed foot.

### What is still wrong, and what has been ruled out

The wall's *bumps* are not contour noise and not the seam reversal:

- `resolution` raised to 0.12 mm and then 0.25 mm changes nothing — the stubs stay (measured: three
  slices, `/tmp/res012-zoom.png`, `/tmp/res025-zoom.png`), so they are not Douglas-Peucker-scale
  wobble in the contour.
- HFW's collapsed-ring and sliver passes (`bcf9850`) remove 0.10 m of filament and leave the stubs.
- With only `Outer wall` visible the stubs are still there, one per bead, along the wall's crest, and
  they are *orange* — so they are outer-wall geometry, not a neighbour poking through.

The next step is the one experiment that has not been run: dump one layer's outer-wall vertices around
a single stub (the diagnostic that prints a path's points is in `crates/nextlayer-hfw/src/toolpath.rs`)
and look at the local shape. That will say whether the plan has a per-bead excursion or whether the
sweep's ring orientation is wrong at a joint — and it is now cheap, because the cockpit can aim the
camera and the legend can isolate the role.

## D112 — The preview's mesh is the next piece of work, and it is the only one

The owner's words: "the renderer of the model does not look good at all… this needs to be fixed before
anything… the model needs to look as good, if not better than orca/prusa when sliced." Two captures
carry the evidence (`~/pictures/screenshots/`, layer 54 and layer 240 of the Benchy at 0.2 mm, 240
layers, all roles on): the beads read as **flat plates with square ends**, the ends stand *out* of the
wall like tabs, and the whole surface has a stepped, plate-like look rather than stacked rounded rope.

That is the whole remaining task. Everything else in this repository is behind it.

### What has been established, so the next session does not repeat it

Measured, not guessed:

- **The plan's contours are not the cause.** `resolution` raised to 0.12 mm and then 0.25 mm changes
  nothing (`/tmp/res012-zoom.png`, `/tmp/res025-zoom.png`).
- **The seam reversal is not the cause of the tabs.** HFW's `bcf9850` drops out-and-back slivers and
  collapsed rings (0.10 m of filament on the Benchy); the tabs remain.
- **Lids are not obviously the cause**, but the test that says so is suspect: the no-lid build was
  pixel-identical, which is more likely a *failed* test than a real null result — `nl-cockpit start`
  spawns the app itself, and an env var passed to the tool may not reach it. **Re-run it with the lid
  emission compiled out**, not gated on `std::env::var`.
- **Two different loops that share a point are handled now** (D110): chains are swept per plan path, so
  a 165° mitre across a coincidence of unrelated loops cannot happen.
- **The section is a rounded rectangle with a flat foot** (D111), which fixed the wedge of air under a
  wall that stands on a surface (the cabin's "missing layer").
- **The cabin's floor is in the plan**: `wall_loops_per_layer` shows the deck's top surface inside the
  cabin's footprint on layers 39-41 and the cabin hollow above, which is what the Benchy's cabin is.

### The shape of the fix

The reference renderer builds a **quad strip per extrusion with a mitred cap at each end**, and its
beads read as rope because the strip follows the path *continuously* — there is no per-bead geometry at
all. Ours sweeps a section per *path*, which is close, but the four things to get right are:

1. **One tube per path, mitred, no per-bead ends.** Already D107/D110; verify no lid survives inside a
   path, and that a lid is drawn only at a true chain end.
2. **The crossing direction must be the bisector at a joint and the perpendicular at an end**, with the
   section *stretched* by `1/cos(θ/2)` so a mitre does not narrow the bead.
3. **A section with enough facets to read as round** — six corners is a rounded rectangle; eight to ten
   is rope. Measure the vertex cost before choosing (74 k beads × 6 quads × 44 B was 117 MB).
4. **Shading**: per-vertex normals across the section (D105) plus ambient occlusion along the creases.
   The reference's preview is mostly AO: it is what makes stacked layers read as material.

### How to look at it, now that the camera is scriptable

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "preset process Voron 0.2"
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd "select 1"
tools/nl-cockpit view top && tools/nl-cockpit frame && tools/nl-cockpit pan -368 0   # centre the bow
tools/nl-cockpit view iso && tools/nl-cockpit zoom 9
tools/nl-cockpit camera            # yaw -45 pitch 32 distance …
tools/nl-cockpit cmd roles         # which line types are on
tools/nl-cockpit shot /tmp/look.png
```

**A pointer is available now** (`ydotool`, DEVELOPMENT.md), and it found its first defect within
minutes: a real click on a legend row does nothing, while the channel's `legend NAME` toggles the same
role. `docs/BUGS.md` carries it.

`tools/nl-cockpit camera` + `cmd roles` are what make a view *reproducible*: a capture without them
cannot be compared with the next one. `ydotool` (DEVELOPMENT.md) is what makes a *pointer* available —
a click, a scroll, a drag — when the text channel is not enough; it is in `extra` and `/dev/uinput` is
already writable on this machine.

## D113 — The bead is an oval with real normals, mitred without narrowing, under the reference's light

D112 named this as the one task. The owner's evidence: at 0.2 mm the beads read as "flat plates with
square ends" standing out of the wall, and the whole surface as stacked plates rather than rope. Three
things were wrong, and each was fixed against a measurement or a picture, not a guess.

### The section had three flat faces, and they were all a reader ever saw

`BEAD_CORNERS` was 6: a flat top 1.2 mm wide, a straight chamfer each side, and vertical sides below.
A 0.4 × 0.2 mm bead is 26 × 9 pixels at preview range, so three flat faces with three normals *is* the
bead — a plate with a highlight. The **outline was right and its facets were wrong**: the reference's
own bead is a flattened profile too. The section is now that rounded rectangle in **ten points**
(`BEAD_CORNERS = 10`) — a flat foot, vertical sides, two interior points on each corner arc and the
flat crest — with a real arc normal at every corner, `(cos φ / rx, sin φ / ry)` normalised, so the
shading sweeps across the bead instead of stepping between faces.

Two attempts at an *oval* were made and thrown away, and the second one shipped as a regression the
owner found within minutes: **an oval has no flat foot.** Its bottom is a point, so every wall that
starts on a surface — the cabin on the deck — has a wedge of air along its whole foot, and the wall
reads as floating in mid air (`~/pictures/screenshots/screenshot-2026-12-06_13-32-27.png`). The flat
foot is not a detail; it is the one part of the section a reader sees where a wall meets a surface, and
it was D111's whole point. There is now a test that measures it — every vertex on the section's bottom
line spans the bead's whole width — because "the foot is flat" was asserted by prose and not by
geometry for one build.

`BEAD_BULGE` went from 1.4 to **1.06**. 1.4 was D106's answer to a groove that opened onto the layer
below, but it also buried the top 40 % of every bead inside the one above: what stayed visible was the
part of each section that was widest, which is a band of *side*, not of crown. At 1.06 consecutive
sections still interpenetrate — the crest clears the layer top by 0.006 mm and the foot reaches as far
below its bottom — and what shows is the bead's own profile: flat crest, chamfered shoulder, straight
side. The upper bead's flat foot then sinks into the lower bead's crest, so the groove between two
layers is a *thin re-entrant line* rather than a V that dives to the centreline (which is what an oval
draws, and it reads as a stack of cones — D104's failure, repeated by D113's first attempt).

### A mitre narrowed the bead, so every turn pinched the wall

The ring at a joint lies across the **bisector** of the two beads, so a ring of the bead's own width
projects onto each bead's own direction at `half · cos(θ/2)`. Every joint was therefore narrower than
the bead by that much; on a contour of hundreds of short segments it is a row of notches. The section
is now stretched by `1 / cos(θ/2)`, capped at `MITRE_STRETCH_MAX = 2.5` (a sharper turn than that is a
fold, and a fold breaks the chain instead). Two tests pin it: at a 90° joint the bead is still exactly
its own width across its own direction, and the ring reaches `half·√2` along the bisector.

### The light rig was ours; the reference's was in the Qt application all along

`src/qt/src/GcodeView.cpp` `toolpathLights()` is the reference's own rig: a key from
`(-0.30, 0.22, -0.93)` with ambient 0.45, diffuse 0.48, specular 0.05 and shininess 20, and a fill
from `(0.62, 0.30, -0.72)` at diffuse 0.18. Ours was one light from `(0.45, -0.35, 0.82)` plus
`0.32 + 0.55·N·L + 0.18·sky`. The numbers are the owner's, not libvgcode's, so nothing here is copied
from AGPL source. `Globals` gained the eye and `mesh.wgsl` a Phong term, which is what gives a crest its
highlight; `Frame { view_projection, eye, clear }` is how the camera reaches the renderer.

### The lids are not the tabs — measured, by compiling them out

`NEXTLAYER_DIAG_CHAINS` was the other half of that question: on the Benchy at 0.2 mm the renderer
draws **72 086 beads in 10 656 chains**, and 6 141 of the 10 655 breaks are path boundaries (correct,
D110), 2 531 folds and 1 238 gaps. The suspect test D112 left open was "the tabs are the lids"; it was
re-run with the lid emission **compiled out**, not gated on an environment variable, and the two frames
differ only in one bead: `psnr average 44.03 dB` over the wall crop. The lids stay (they cost 24
vertices a piece and `cull_mode: None` makes them invisible until culling is turned on), but they are
not the defect and never were.

### Cost, measured

`BEAD_CORNERS 6 → 10` with the lids kept: 72 086 × 60 vertices × 44 B plus 10 656 × 2 × 24 × 44 B is
**213 MB of toolpath geometry**, against 126 MB before (×1.70). The application's resident set is
**243 MiB** with the Benchy sliced and drawn. The way to get it back is the indexed draw already named
in D92 (WP-04b): a tube's rings are shared between neighbouring quads, and 4 vertices + 6 indices per
quad is a third of 6 vertices. Not done here.

### Verification

- **Gate 431 passed, 16 skipped.** New: `a_bead_has_a_flat_foot_so_a_wall_does_not_float` (the foot's
  every vertex spans the bead's whole width and reaches below the layer's bottom; the crest is a flat
  `TOP_FLAT_FRACTION` of the half-width above the layer's top; the widest extent is a *band*, not a
  line; normals up, sideways and down) and `a_mitre_does_not_narrow_the_bead` (the joint ring's width
  across each bead and along the bisector). Rewritten: every vertex count in the renderer's tests,
  which were written for six corners.
- Captures, 0.2 mm, all roles, `tools/nl-cockpit camera` quoted beside each:
  - `/tmp/final-iso36.png` — `yaw -45 pitch 32 distance 36 target 207.5,175,24`, whole print.
  - `/tmp/final-close20b.png` — the same camera at `distance 20`, the bow at 0.015 mm/pixel.
  - **The cabin's foot, layers 1-86**: `/tmp/cabin-after.png` and `/tmp/cabin-after36.png`
    (`yaw -45 pitch 32 distance 36 target 207.5,175,24`, `layers 1-86`), against the owner's
    `/tmp/cabin-before2.png` cropped from `screenshot-2026-12-06_13-32-27.png`: the wall's foot now
    meets the deck's surface with a crease, where before there was a dark void under the whole wall.
  - `/tmp/cmp2.png` — ours above, the Qt application's renderer drawing **the same G-code** below, at a
    comparable scale and crop. The two now read as the same kind of image: bands with thin dark creases.
  - `/tmp/base-zoom2.png` is the before: flat plates with a bright edge and a hard dark line.
  - `/tmp/final-model.png` — the Model screen, because the rig is shared; the model still looks right.
- The control channel gained `mode model|preview`, because the header's switch is a click and nothing
  here can inject one: a capture of the preview could not be made reproducible without it.

### Still differs, and whose bug each one is

1. **The staircase.** HFW's wall contours arrive with sharp steps (HFW `docs/BUGS.md`, "Wall contours
   arrive staircased"; the reviewer's C-06 counts 52 joints over 60° on layer 100). Our tubes turn at
   each step and the turn rounds, which shows as a rounded tooth where the reference draws a flat facet.
   The renderer is drawing the plan it was given; the contour is the engine's.
2. **A plate per layer at the seam.** HFW's seam reversal (C-07, HFW `docs/BUGS.md`) puts a 0.22 mm
   out-and-back bead on every layer at the same place. Drawn honestly it is a pancake, and a column of
   them reads as teeth up the hull.
3. **No ambient occlusion.** The reference's crease is a contact shadow; ours is the shading's own
   falloff. A screen-space pass is the honest way, and it is not this session's work.

## D114 — The bar is libslic3r, and here is the first place HFW loses to it

**The owner's standard, stated plainly:** HFW must be better than **libslic3r** — the engine behind
PrusaSlicer and OrcaSlicer — and NextLayer-Rust must be better than the applications around it. Not
"comparable", not "good enough for a preview": better. Everything below is measured against that, and
a place where the reference engine does the right thing and HFW does not is a defect, not a design
choice, not a decision to defer.

### What moved this session: HFW `ea3505c` is the pin, and no bead is laid where there is no material

`/tmp` forensics are in HFW `docs/BUGS.md`; in one paragraph: a **fold** is a run of a layer's ring
that leaves a point and comes back to it with nothing between, and one 3.12 mm long was in the plan of
every layer — the run `(-6.0628,-6.1133) -> (-2.9444,-6.2866) -> (-6.0619,-6.1127)`, its two ends
**1.1 µm** apart. It appeared at exactly one loop offset (`-0.99` and `-1.01` mm are clean), which is
what a collapse landing on the shape's own scale looks like. `without_spikes` could only see a fold one
vertex deep; `without_folds` removes a run whose ends land within `MIN_SEGMENT_MM` and whose strip is
thinner than that on average (`2 · |area| / length`) — a property, so a notch, a slit or a tapering
spike survives and a fold does not.

Measured, Benchy at 0.2 mm, 240 layers, `profiles/voron_klipper.cfg`: filament **3439.3 → 3433.4 mm**,
the feather gone from the plan, slice CPU **8.94 → 9.36 s** (median of 5 `getrusage` runs, +4.7 %).

The brief this session ran on said the planner "amplifies corners 3.4×", 24 in the section against 82
in the plan. **It does not.** The plan is *three loops* of that section: 29 + 34 + 14 = 77 after the
fix, and every one of those is the model's own corner moved out by its loop's offset, which
`where_the_corners_are` prints with coordinates. Three loops of a section with 24 drawable corners is
~72 corners by construction. That is the fourth time a turn count has been read as a defect in this
project; a count of corners without their places cannot tell a planner's bug from a Benchy's cabin.

### What is left, and it is not a decision: a thin wall gets its beads like libslic3r does

The remaining 180° turns in the plan (loop 2, at `(-6.0628,-6.1133)` and `(-6.0618,6.1123)`) are the
ends of a *tapering* spike of the eroded region — real geometry, 0.42 mm wide where it starts — so the
fold rule must leave them. But they point at the real gap between HFW and libslic3r:

| | a 2.0 mm wall, three perimeters requested |
| --- | --- |
| PrusaSlicer | **five** centre lines across it, ~0.42 mm apart (`prusa-slicer --export-gcode --perimeters 3 --layer-height 0.2 ~/downloads/3DBenchy.stl`; crossings of `y=109.304` on its `Z=10.8` layer at `x` = 70.238, 70.655, 71.089, 71.499, 71.938) |
| HFW | **six**, with the third loop from each side on the same line — one bead of material printed twice, in the middle of the wall |

libslic3r decides how many beads a wall holds and spreads them; HFW's ladder asks for a fixed 0.2,
0.6, 1.0 mm and emits the collapse. By the standard at the top of this entry that is HFW's defect, and
the next session's work: **a loop that has no room is not a perimeter — the ladder stops and the strip
becomes a gap.** The instruments are already in HFW (`crates/engine/tests/wall_turns.rs`:
`a_wall_that_is_exactly_twice_the_offset_has_no_room` prints each eroded ring's strip width,
`a_fold_is_a_coincidence_of_one_offset` shows the knife edge, `where_the_corners_are` says where every
sharp turn is), and `~/dev/HFW/docs/BUGS.md` carries both entries.

## D115 — A thin wall gets the beads PrusaSlicer gives it, and the ladder says so where it cannot

D114 set the bar: HFW better than libslic3r, and this repository better than the applications around it.
This is the first piece of work done to that bar, and it landed in **HFW `4a22916`**, which this
application is now pinned to.

**The defect.** The Benchy's hull is a shell **exactly 2.000 mm** thick. The wall ladder asks for loops
at 0.2, 0.6 and **1.0** mm from each surface, and the third loop from one side and the third from the
other are the same line: the erosion at 1.0 mm returns a strip **1.2 µm wide over 107 mm** of the hull's
perimeter, so the loop path runs out along one side of it and back along the other, and the bead in the
middle of the wall is **printed twice**. PrusaSlicer, asked for three perimeters on the same model, puts
**five** centre lines across that wall (measured: the crossings of `y=109.304` on its `Z=10.8` layer sit
~0.42 mm apart); HFW put **six**.

**The fix**, all in HFW: the ladder runs each loop's path through the kernel's fold rule with the *bead's*
width as the distance, so a loop whose two sides are closer than an eighth of its bead is not emitted and
its strip goes to the gap pass; the band a bead covers is computed as the difference between the path
grown and shrunk by half its width, with every ring wound the same way, which is right on the inside of a
hole as well as the outside of a shape; and the gap pass's ray reaches one step past the widest bead so a
strip *exactly* one bead wide — precisely what dropping a loop leaves — is found. HFW `docs/BUGS.md` has
the measurement, the commands and the numbers.

**What it did to this application**: nothing in its code, and a better plan underneath it. The Benchy's
filament went **3439.3 → 3615.5 mm** (+5.1 %) because strips the old bookkeeping claimed but never
printed are printed now; the slice's CPU went **8.94 → 8.54 s**; the app's own prepare time reads
**5202 ms → 3691 ms**. The material ratios re-measured: cube 1.0070, sphere 1.0041 → **1.0037**, torus
1.0107 → **1.0151** (the torus moves the other way for the same reason — a filled strip is not an
over-extrusion but the ratio cannot tell them apart, and a hole in a wall is worse).

Captures, 0.2 mm, Voron 2.4 350, `tools/nl-cockpit camera` quoted: `/tmp/thin-wall-close.png`,
`yaw -45 pitch 32 distance 20 target 175,175,24` — the beads read as rope, unchanged in character from
D113's frame, which is what a wall-placement change should look like at that distance.

**What is still not parity, and it is the next work.** A bar a *whole* number of beads thick now comes
out right, but one between those widths does not: at 1.4 mm the ladder keeps two loops where three beads
fit and covers 14 % more than the bar holds, because its offsets are fixed at `0.5 w + k·w` and cannot be
re-spaced, while libslic3r chooses the bead count from the measured thickness and spreads them. HFW's
`Mode::Field` — beads traced from a distance field, variable width — already covers every bar from 0.46
to 2.4 mm within 1 % (`crates/walls/tests/field_beads.rs`, `what_each_mode_covers_on_a_bar`). Making it
the engine's wall mode, and measuring the slice time and the preview it produces, is the work that
follows. It is not a decision to take: it is the next thing the standard asks for.

## D116 — The next wall step is not a mode switch, and the measurement says why

D115 named the next work: a wall *between* whole-bead widths, where the ladder cannot re-space. The
plan of record was to make HFW's medial-axis generator (`--mode field`) the engine's wall mode, because
it covers every bar from 0.46 to 2.4 mm within 1 % where the ladder does not. **Measured, that plan is
wrong, and this decision records why** — it is a decision not to do a thing, which is the kind that has
to be written down or it gets attempted again.

| | ladder + gap pass (`hfw`, the engine's mode) | medial axis (`field`) |
| --- | --- | --- |
| material ratio cube / sphere / torus | 1.0070 / 1.0037 / 1.0151 | **1.0062 / 1.0022 / 1.0027** |
| Benchy filament, 240 layers at 0.2 mm | 3613.7 mm | 3371.5 mm (−6.7 %) |
| slice CPU, median of 5 runs | **8.50 s** | 9.26 s |
| a 1.0 mm bar, which holds 40.0 mm² | 32.2 mm² (81 %) | 45.1 mm² (113 %) |
| path vertices on the Benchy's z = 10.8 layer | **526** | 757 |

The ratios favour the field generator and one bar out of eleven favours it strongly. Its **paths** do
not: they are iso-lines of a distance field sampled on a 0.2 mm grid, so on the Benchy's tapered bow the
outer wall is a chain of 0.1–0.2 mm steps with slivers of nothing between them, where an offset of the
true polygon is smooth (rendered side by side at 6× from the same layer: `/tmp/layer-hfw.png`,
`/tmp/layer-field.png`, bow crops `/tmp/bow-hfw.png`, `/tmp/bow-field.png`). The −6.7 % of filament is
those slivers, not economy. Setting every cell's width to the nominal one does not remove the steps, so
the grid is the cause, not the width bookkeeping.

**So `Mode::Hfw` stays the engine's wall mode.** What the field generator measures — how wide a section
is, and therefore how many beads it holds — is still the right input, and the step that is missing is an
exact medial-axis decomposition with polygon offsets per branch (Arachne's own construction). That is a
piece of work in its own right, not a mode switch, and it is what `docs/archive/NEXT-SESSION.md` asked for
(today: `docs/STATE.md` → "The next piece of work").

**What landed instead**, in HFW `5757356`, is the defect the bar table found while measuring: a wall
exactly three beads wide leaves a strip one bead wide on its midline, and the gap pass walked it from
both sides and laid the same strand twice — 158 % of the bar's material, 99.6 % now. The Benchy barely
notices (3613.7 mm), which is the point: it was a narrow defect, found by measuring, fixed and pinned by a
test that fails without the fix.

Captured for this decision: `/tmp/wall-l108b.png` (layer 108 from above, camera `yaw 0 pitch 90
distance 20`, over the bow) — the hull's bead lines and the cabin's walls are countable, and the app's
prepare time reads 3713 ms.

## D117 — A wall between whole beads is beads, not the same bead twice (HFW)

The defect D116 left: a bar a *whole* number of beads thick was right, a bar *between* those widths was
not — 1.4 mm covered 113.7 % of itself, 0.46 mm 172 %, and a 1.0 mm wall left 20 % of itself unprinted.
It was not a missing generator, it was a line: `poly::ladder` dropped a loop where the eroded strip came
back narrower than `w/8`, which is right for a fold and wrong for a wall (two beads whose centres are
`s` apart overlap by `w - s`). The line is now the arithmetic of the case — a dropped loop leaves a
middle `strip + w` wide and one strand covers at most `w_max`, so the loop is dropped under
`w_max - w` and kept where dropping it would leave a middle too wide for one strand — and the gap pass
reaches down to half a bead.

Bars (covered / own area, `cargo test --release -p hfw-walls --test field_beads -- --ignored --nocapture
what_each_mode_covers_on_a_bar`): 0.46 **98.8 %**, 1.0 **99.9 %**, 1.4 **99.2 %**, the other five 99.6–100.0 %.
Benchy 240 layers at 0.2 mm: filament 3613.7 → **3614.6 mm**, slice CPU median of 5 (`getrusage`) 8.41 →
**7.32 s**. Ratios cube 1.0070 / sphere 1.0037 / torus 1.0151 and the cube total 1138.6 mm unchanged.
`fish scripts/test-hfw.fish` → **ALL HFW ENGINE CHECKS PASSED**. HFW `e0d9e0c` (and `3e3d8d0`, a
diagnostic) are **committed locally and not pushed**, so the five `rev =` pins still name `5757356`;
verified through this app with a temporary `[patch."https://github.com/CWebb89/HFW"]`: gate **431 passed**,
Benchy **240 layers, 3.42 m, 71k beads**. Pushing HFW and moving the five pins to `3e3d8d0` is the one
step left, and it needs an explicit go-ahead.

## D118 — The bead's foot sinks through the chamfer below it, so a wall does not float

Reported: "the gap at the bottom of the cabin is still there". Measured where it lives before changing
anything — the plan or the drawing:

```fish
cd ~/dev/HFW
HFW_CABIN_MODEL=~/downloads/3DBenchy.stl HFW_CABIN_Z=9.2 \
    cargo test --release -p hfw-engine --test cabin_base -- --ignored --nocapture
```

At z = 9.2 the plan covers its walls and leaves 0.09 mm slivers at most (`uncovered: 232.8 mm² of
1895.3 mm²`, in pieces 1.82 and 1.00 mm² that are **0.091 and 0.092 mm wide** — below a bead), and the
deck's top surface at layers 37–41 is `TopSolid` 508–594 mm². **The plan has no hole.** The gap was the
*drawn section*: a bead is 0.34 of a layer tall with a chamfered crest (`RIM_FRACTION`), so the bead
underneath is only full width up to `layer bottom − 0.34 · height`. The foot above stopped at the layer's
own bottom — `BEAD_BULGE` alone, six thousandths of a millimetre — and hung over that chamfer, leaving a
wedge of air **0.062 mm deep and 0.09 mm wide** all round the foot of every wall. Invisible at plate
scale; a dark line round the cabin at the zoom a reader uses.

The fix is one number in `nextlayer-render`'s `section()`: the foot sinks by exactly the chamfer's depth,
clamped at the bed for the first layer (`bottom = (mid_z - rise - height · RIM_FRACTION).max(0.0)`). Two
sections now overlap in their full-width bands and meet in a concave crease instead of enclosing air; the
crest is untouched, so the layer lines and the grooves between adjacent beads are exactly as they were.

Measured, same window, same camera (`yaw -45 pitch 32 distance 20 target 175,175,24`), `git stash` of
`scene.rs` between the two captures, `layers 33-48`: `/tmp/seam-before.png` and `/tmp/seam-after.png`,
**26,084 of 2,012,316 pixels differ** (1.3 %), all of them on the junctions — the torn dark band where the
deck's top surface met the wall band is filled. Pinned by
`two_layers_meet_with_a_crease_and_no_air_between_them`, which asserts the layer above's foot reaches the
layer below's shoulder, so a section that stops at its own layer fails the test.

`tools/nl-build gate`: **432 passed, 16 skipped**.


## D119 — The legend is the reference's table of line types, and the plan carries the ones it was missing

Reported: *"the feature type legend doesn't show as many features in the model as next-layer or orca"*.
Measured first, on the Benchy at Voron 0.2: the card listed **8** rows while the plan had beads in 8 roles; the
reference's legend is a fixed table of line types — Qt's `kRoleNames`, one row per `GCodeExtrusionRole`, 16 of
them (`~/dev/NextLayer/src/qt/src/PreviewData.cpp`) — so a row that only appears once a feature is used makes
the plan look poorer than the same model elsewhere. Two of those rows could never appear at all:

- **Overhang wall.** `role_of` colours a perimeter as an overhang when HFW measured half its length over air,
  but `Settings::apply_printer` only asks for that measurement when the profile sets *both*
  `overhangs` and a dynamic overhang or fan speed (`crates/engine/src/lib.rs:268`). The Voron 0.2 preset sets
  neither, so `Line::overhang` was 0 on every path and the row stayed empty. The slice now sets
  `measure_overhang = true` whatever the profile does with the number: it is one coverage test per layer, and
  the plan needs it to say what hangs over air. Measured: **Overhang wall 0.3 %, 338 mm, 30 mg** on the Benchy.
- **Skirt.** The skirt was generated *by the G-code writer* (`skirt_paths`) from the profile and never reached
  the plan, so the preview could not draw it. HFW `d47f68e` makes that function public and this application
  calls the same one the writer calls (`toolpath_from_job_with_skirt`), so the picture and the file cannot
  disagree. On the Voron 0.2 preset the row still reads 0 mm — that preset sets `skirts: 0` and
  `brim_type: no_brim`, and so does Orca; on a profile with a skirt the row fills.

The card now renders **every** role in `ToolpathRole::ALL` — the reference's own order — with the unused ones
dimmed and still pressable, which is what Qt's and Orca's legends do. `/tmp/roles3-full.png`, camera
`yaw -45 pitch 32 distance 20` framed at Voron 0.2, 0.2 mm: 16 rows, 9 of them carrying bead, totals 3.42 m
and 9.06 g. `the_legend_lists_what_each_line_type_lays_down` now asserts one row per role in that order.

**What is still short of the reference, named rather than hidden.** `Internal bridge` has a row and no
producer: HFW does not tell a bridge over infill from a bridge over air, so the row stays empty until it
classifies them. `Wipe tower` is not in the table at all — this engine has no wipe tower, and a row for a
feature the engine cannot print is a legend entry that lies. `Support`, `Support interface`, `Ironing` and
`Brim` are rows that fill when the profile asks for them; the Voron 0.2 preset asks for none of the four.

`tools/nl-build gate`: **432 passed, 16 skipped**. HFW pin moved to `d47f68e`.


## D120 — An empty plate is a bare bed, and the application has a command

Two reports in one message: `./run.sh` opens with a cube on the bed, and "the Qt one I can just type
`next-layer`". Both were true.

**The cube.** `Scene::reference_printed` was a stage-2 stand-in — the bed, grid and axes with a 30 mm
test cube at the plate's centre — and the viewport returned it whenever no plate had an object. To a
reader that is not a placeholder, it is somebody else's model sitting on our plate; Qt opens an empty
plate and so does Orca. The empty-document path now returns `Scene::stage_printed` (bed, grid, axes,
nothing else), and `an_empty_plate_draws_a_bare_bed` asserts the mesh is exactly `PLATE_VERTICES`.
Photographed at launch: `/tmp/empty-bed.png` — `Untitled`, empty 350 x 350 bed, no cube.

**The command.** `tools/nl-run` builds what has changed and then `exec`s
`target/{debug,release}/nextlayer-desktop` — the binary directly, not through `cargo run`, so the
window's process *is* the application and Ctrl+C or `kill` reaches it. `--release` picks the release
build. `~/.local/bin/next-layer-rust` is a three-line shim onto it, and `~/.local/bin` is on PATH, so
typing `next-layer-rust` from anywhere launches this checkout.

**And the last engine report was my own mistake, not a defect.** I said the deck's rim was wrongly
tagged `Overhang wall`. The diagnostic that settles it (HFW `cabin_base`, `HFW_CABIN_OVERHANG=1`,
which re-asks the engine's overhang question against the *exact* region of the layer below rather than
its raster mask) reports:

```
  Side(0)  1.00 overhang, 0/10 of its samples on material, len 64.70, x -17.53..-2.10, y -7.42..7.42
  7 wall paths say they hang over air; 0 of them sit on material
```

— and the exact sections agree: at z = 10.5 the layer is a 535 mm² shell with a 733 mm² cavity, and at
z = 10.7 five separate rings appear *inside that cavity* (raw slice: `10.50: 3 rings, 535.73 mm²`,
`10.70: 5 rings, 614.40 mm²`). The walls really do start over air there. So the engine's measurement is
right and the magenta band is that feature being drawn in the reference's overhang colour. What it is
in the model — a rim that begins above the cavity rather than on the deck — is the next question, and it
is asked of the geometry, not of the renderer.

`tools/nl-build gate`: **432 passed, 17 skipped**.


## D121 — One document is the state; the rest are references

**The problem, measured 2026-12-06.** Four documents each claimed to describe the present:
`docs/STATE.md`, `docs/NEXT-SESSION.md`, `docs/SESSION-STARTER.md` and the status table in
`docs/NEXT-PHASE.md`. Three of them quoted a *different* gate count for the same tree — 432, 427
and 407 passed, against an actual `tools/nl-build gate` run of **432 passed, 17 skipped**.
`NEXT-PHASE.md`'s work packages were all landed or superseded, but it still read as the plan to do
next. The owner's report was "I don't know where we are", and the documents caused it: each was
written by a session that could not see the others, and none had the job of being the only one.

**The decision.** Exactly one document describes the present — `docs/STATE.md` — and its first
section is the map of what every other document is for. The division is now:

| file | role | may it say "now"? |
| --- | --- | --- |
| `docs/STATE.md` | the present: what works, what is broken, the next piece of work and its acceptance numbers | **only this** |
| `docs/FEATURES.md` | a table of features with the command or test that proves each | no |
| `docs/PARITY-PLAN.md` | the order to close the gap against Qt | no |
| `docs/QT-PARITY-SPEC.md`, `docs/HARVEST.md` | the frozen target, and what may be lifted from it | no |
| `docs/DECISIONS.md` | numbered decisions, append-only | no |
| `docs/ARCHITECTURE.md`, `DEVELOPMENT.md`, `LEARNING-GUIDE.md` | how the code works, how to build, how to look | no |
| `docs/archive/` | superseded plans, kept because `DECISIONS.md` cites their findings | no |
| `docs/BUGS.md` | live defects with reproductions | it lists defects, not state |

**A gate count appears once in the repository.** `FEATURES.md`'s "Last reviewed … gate: 407
passed" line is deleted; a row there is true as long as its evidence command still passes. A number
is re-run, not copied.

**What moved.** `NEXT-SESSION.md` and `NEXT-PHASE.md` → `docs/archive/` with an archived banner.
`SESSION-STARTER.md` is a paste-ready prompt and nothing else. `tools/docs-index` now indexes
`STATE.md` and `BUGS.md`, since both are read before the specs.

**And the reframe that made the mess look worse than it is.** This repository is an *application*
on an engine in another repository. Against the **Qt NextLayer** it runs the same engine, so the
G-code is the same and a difference can only be interface — checkable against the spec and two
captures. Against **OrcaSlicer / PrusaSlicer** the difference is libslic3r, i.e. fifteen years of
engine work, and no application change closes it. Two different claims that were being felt as one.
Recorded here because it is the reason a working 41 679-line application, 432 passing tests and a
photographed window was being described as a rewrite candidate.


## D122 — HFW is the only engine; the reference slicers are measuring instruments

**The decision, in the owner's words (2026-12-06):** "I don't want to use libslic3r at all in
NextLayer-rust. The entire point of this project is to own my own slicing engine and slicer."

So, permanently:

- **libslic3r is never a dependency of this repository.** Not linked, not shelled out to, not
  vendored, not used as a fallback when a slice fails. If HFW cannot slice it, the answer is
  "HFW cannot slice it", printed to the user, not a second engine.
- **PrusaSlicer and OrcaSlicer appear only as oracles** — programs run to produce a *number to
  compare against*, in the engine's own repository (`~/dev/HFW/scripts/oracle.py`) and in
  measurements written into documents. A measurement leaves no code behind.
- **The Qt NextLayer is not an engine either.** It runs HFW through `hfw-cli`
  (`NEXT_LAYER_HFW`, no fallback, by design). Measured 2026-12-06: every reference frame prints
  `engine hfw: 175 settings not offered`. The 175 is a settings-coverage number, not a second
  engine. Both applications therefore slice identically, which is why "is the Rust version as
  good as the Qt one" is a question about the interface and nothing else.

**What it replaces.** `docs/archive/NEXT-PHASE.md`'s OD-1, and the framing in HFW's own
`docs/START-HERE.md` §10 and `docs/ROADMAP.md` "What this project is for", which still describe
the mission as retiring libslic3r *from the Qt application* by porting its C++ to Rust. That
plan is dead under D56: it ends at a QML front end this project exists to replace. HFW is the
engine, this repository is the slicer, and there is nothing else in the pipeline.

**What it costs.** The engine race is ours alone: libslic3r's wall, support, seam and infill work
is 15 years deep, and no amount of application work closes a millimetre of it. Accepted.

## D123 — "Better than libslic3r" is measured one defect at a time, against a pin

D114 set the standard ("HFW must be better than libslic3r"). This says how a session is allowed
to claim progress against it, because the standard is otherwise a mood:

1. **One defect per session**, named before the edit with the command that shows it and the
   number it currently produces.
2. **The comparison is a measurement, not an impression** — a ratio of deposited plastic, a
   vertex count, a slice time, a count of strands. `~/dev/HFW/scripts/oracle.py` and
   `hfw-cli --z N --svg` are the instruments.
3. **The acceptance numbers are written down before the work starts** (STATE.md → "The next
   piece of work" carries four for the medial-axis wall), so the session cannot drift into
   something that looks better without being better.
4. **Every pinned number that moves is re-measured in the same commit** — the cube's total
   filament, the three fixture ratios, the Benchy's filament, determinism single- and
   multi-threaded.
5. **If the change cannot beat the reference on its own number, it does not land**, and the
   measurement that rejected it stays in `~/dev/HFW/docs/BUGS.md` so the next session does not
   repeat it. The 25.5× disc overrun and the reverted per-vertex width rule in
   `docs/WALLS-SKELETON.md` phase 3 are what this looks like when it works.

## D124 — The next wall step is a bead width, not the medial axis

**What this supersedes.** `docs/archive/NEXT-SESSION.md` and the previous `STATE.md` named an
exact medial-axis decomposition (skeleton branches offset as polygons) as the one piece of work,
on the strength of D116's measurement that `Mode::Field` has better material ratios. Its
acceptance list even said the ladder "misses 1.4 mm by +14 % and 0.46 mm by +73 %". **That was
stale**: both bars were fixed by the thin-wall rule before the brief was written, and
`every_bar_is_covered_by_its_own_beads` passes today.

**The measurement that reorders it** (2026-12-06, HFW `docs/BUGS.md`, "The bar table was too
coarse…"):

- Eight pinned bar widths → all within 1.2 %. Twenty width-swept → **four mis-fill**: 1.5 mm
  +6.4 %, 1.7 mm −5.6 %, 2.2 mm +8.5 %, 3.2 mm −6.3 %. The test was pinned to the widths that had
  been fixed, so the rule behind it was never swept.
- Against libslic3r, walls are already level: cube −0.4 %, torus +5.0 %, sphere +2.0 %.
- `Mode::Field`'s better material ratios are its slivers, which are holes: 757 vertices against
  526 on the Benchy's z = 10.8 layer, 0.1–0.2 mm steps.

Writing an exact medial-axis generator would re-do the *paths*, which already agree with
libslic3r, while the **widths** are wrong on four of twenty ordinary wall thicknesses.

**The decision.** The next engine change is a per-vertex bead width: the innermost loop on each
side takes `(w + h) / 2`, where `h` is the eroded strip's width at that vertex; the gap pass
accepts two lanes down to `w_max`; and a loop is dropped where `h < w`. All three land together
or not at all — the third alone was implemented, measured and reverted (it fixed 2.2 mm and broke
0.8, 1.5, 1.6 and 2.4 mm, because the gap pass cannot pick up the strips it leaves).

**What it costs.** `h` must be measured per vertex, which is the expensive part; the ring-level
version was tried and reverted because a ring's narrowest point is not its width. This is the same
missing piece `~/dev/HFW/docs/WALLS-SKELETON.md` phase 4 names (Arachne's `Distributed` strategy)
— the difference is that it is now reachable from a defect with a number, not from a design
document, which is the shape D123 asks for.

**Not withdrawn:** D114's standard. HFW must still be better than libslic3r on walls; it is level
on three fixtures and −10.7 % on a sphere's solid shell. The medial-axis rewrite is not deleted,
it is moved behind this one, because this one has a failing measurement and that one does not.

## D125 — The bead width rule landed, and the pin is waiting on a push

**What landed**, HFW `f0f1ff3` (local commit, engine repository), `DECISION-17` there:

- `poly::bead_widths` measures the eroded strip at **every vertex** of every offset ring, on the
  edges (an offset ring's vertices are its corners, and a corner has no strip across it), and gives
  the bead `(w + h) / 2` wherever the strip is narrower than the gap pass can print. Two beads
  facing each other then meet exactly instead of overlapping.
- the gap pass keeps a width measurement up to two beads rather than capping it at one, so a
  0.6–0.8 mm remainder is filled by two lanes instead of one strand that is too narrow.
- a ring whose whole strip is below the printable floor is left to the gap pass.

**Measured**: all 28 swept wall widths (0.46–3.2 mm, 0.1 mm steps) within 1.2 % of their own area,
worst 98.8 %. Before: 1.5 mm 106.4 %, 1.7 mm 94.4 %, 2.2 mm 108.5 %, 3.2 mm 93.7 %. Nothing
pinned moved — Benchy 3614.6 mm, cube 1138.6 mm, the three oracle totals, the Benchy z = 10.8 plan
(504 vertices, 7 strands) — and slice CPU is +2.0 % (7.465 s median of five against 7.32 s).

**The engine's suite is 705 passed, 1 failed.** The failure
(`hfw-capi --test abi::text_crosses_the_abi_and_engraving_removes_material`, 0.6 mm of filament
removed where 1.0 is required) reproduces with this change stashed, so it is pre-existing and is
recorded as its own bug rather than fixed here. **This is the first time in this project's record
that the engine's own suite is not green**, and it was already the case before the session started:
`STATE.md` and HFW's `STATUS.md` both claimed a passing gate, and neither named a failing test.

**The pin is deliberately not bumped.** `crates/nextlayer-hfw/Cargo.toml` pins HFW by `rev` against
its GitHub URL, so this application keeps building `4851491` until HFW is pushed and the five
`rev =` lines move to `f0f1ff3`. Pushing is an explicit-request action on this machine, so the
application-side half is left undone and named in `STATE.md` rather than done silently.

**What this teaches about the bar table.** The old test listed eight widths and passed; the rule
behind it was wrong on four of twenty. A pinned table is only as good as its coverage, and the
coverage that matters is the *domain the rule applies to*, not the cases that were fixed last time.
The sweep is now the test.

## D126 — The sphere's gap is a declared setting, and the torus is now the defect to chase

**What was measured** (2026-12-06, HFW `docs/BUGS.md` "ensure_vertical_shell_thickness = enabled
prints the partial result"): the sphere's −10.7 % against libslic3r is not a solid-shell bug. Per
layer, HFW and PrusaSlicer agree to 0.1 % on the sphere's middle; the whole deficit is on layers
where PrusaSlicer prints `solid infill` and HFW prints sparse — the rule
`ensure_vertical_shell_thickness = enabled`, which HFW accepts and implements as `partial`.

Proven by one toggle: on `fixtures/sphere.stl` at the oracle's settings, PrusaSlicer gives
**2074.72 mm** as `enabled` and **1854.62 mm** as `partial`; HFW gives **1842.00 mm**. So HFW's
`enabled` is 11.2 % light against `enabled` and **0.7 % light against `partial`** — the semantics it
actually implements.

**Why this is recorded as a decision and not just a bug.** Two of the project's documents treated
the sphere's number as evidence that the engine's solid layers were wrong ("the missing 535 mm is
in the solid top/bottom shell"). It is not: the engine's solid layers match libslic3r to 0.1 % when
both are asked the same question. What is wrong is that a setting value is accepted and a
different value's behaviour is produced — which `ENGINE-PARITY.md` §1 names as a failure in its
own right ("a setting that is silently accepted and ignored fails this check"). The surface does
declare the row `partial`, so it is not silent; the missing piece was the number, and it exists now.

**The consequence for the order of work.** Against the semantics HFW implements, the **torus is
9.4 % heavy** (939.5 mm against 858.95 mm) — this engine puts more plastic into a thin curved
section than the reference. That is now the largest measured deviation in the project, so it
replaces the sphere as the next engine defect. `ensure_vertical_shell_thickness = enabled` is the
one after it: a real feature (the layers above decide, not just the next one), with its acceptance
number already measured at 11.2 % on a sphere.

**What would have hidden this.** The oracle reports per-class volumes and marks them ungated, so
the cheap reading — "skin is short" — was available and wrong. The measurement that settled it was
per *layer*, then a single setting toggled on the reference. That is the shape D123 asks for, and
it cost twenty minutes.

## D127 — Printing is deferred until the measurements are quiet, and the torus is infill

**Two owner decisions and one measurement, 2026-12-06.**

**1. No physical print tests yet** (owner: "I will print this very later when I know the engine and
nextlayer-rust is good"). `~/dev/HFW/docs/PRINT-TESTS.md` stays an empty sheet deliberately. It is
not a gap in the plan and no session should propose it as a next step, list it as an open item, or
treat its emptiness as unfinished work. The sheet is a gate that opens when the measured defects
below are quiet — not a task that competes with them. What replaces it, until then, is comparison
against libslic3r at the same settings, which is what every number in `STATE.md` already is.

**2. The torus's +9.4 % is sparse infill, not walls.** Isolated by class over the whole model, same
settings, PrusaSlicer at the `partial` semantics this engine implements:

| class | HFW | PrusaSlicer | |
| --- | --- | --- | --- |
| walls | 556.7 mm | 537.4 mm | +3.6 % |
| solid | 98.4 | 108.5 | −9.3 % |
| **sparse infill** | **275.3** | **213.0** | **+29.2 %** |

The control is the cube, a wide region: sparse infill 440.5 against 485.2, **−9.2 %**, total −1.2 %.
So the infill rule is right on a large region and wrong on one only a few spacings wide — the
torus's infill band is 6.5 mm against a 2.67 mm spacing (2.4 spacings).

**3. Ruled out, so the next session does not re-measure it:** the region (the layer reports
`2 contours` and `Wall loops 3, gap strands 0`), the wall clipping (`--walls 0` moves the infill
from 10.22 to 14.65 mm, so clipping happens), the density setting, and the pattern direction (both
fill at 135° on that layer). The remaining suspect is how a span shorter than a few spacings is
anchored, in `crates/infill`.

**Why the order is now 1–5 and not what it was.** D126 put the torus first and the sphere's setting
second; that still holds, but the torus is *not* done — it is isolated to a class and a region
width, which is one step short of named. So the next session finishes it (one synthetic bar,
6.5 × 40 mm, no walls, 15 % rectilinear, one layer, count the lines), and only then does
`ensure_vertical_shell_thickness` start. Claiming the torus "being worked on" while moving to the
next item is how four defects become none finished.

## D128 — Before a defect, check the settings are equal; three "defects" this session were not

**Measured 2026-12-06.** The torus's +9.4 % against libslic3r was chased for three turns and it is
one setting the comparison was not holding equal:

| `fixtures/torus.stl`, 3 walls, 15 % | filament |
| --- | --- |
| HFW, `infill_anchor` at its default | 939.5 mm |
| HFW, `infill_anchor = 0` | **789.7 mm** |
| PrusaSlicer, `--infill-anchor 0` | **858.95 mm** |
| PrusaSlicer, its own default | 858.95 mm (unchanged) |

The anchor is 149.8 mm, 16 % of the model's plastic. With anchoring equalised at 0 this engine is
**−8.1 %** on a torus and **−2.7 %** on a 13 mm bar.

**Correction, same day, before this entry was a day old.** A follow-up measurement read the
reference's own header and found `infill_anchor = 600%` and `infill_anchor_max = 50` — **the same
defaults this engine carries**. So the two runs were already holding the anchor equal, and the torus
is not a comparison artefact after all:

| torus, shell rule at `partial` on both sides | filament | anchor costs |
| --- | --- | --- |
| HFW, anchor 600 % / 50 mm | 939.5 mm | |
| HFW, anchor 0 | 789.7 mm | **149.8 mm** |
| PrusaSlicer, anchor 600 % / 50 mm | 858.95 mm | |
| PrusaSlicer, anchor 0 | 858.95 mm | **0 mm** |

This engine's anchor deposits 149.8 mm on a torus; the reference's, at the same value, deposits
nothing. That is a behavioural difference and it is a genuine open defect — arithmetically it is
4 499 mm of path, 54 % on top of the infill it anchors, ~47 mm per line, which is far more than a
2.4 mm stub per end. The suspect is `link_zigzag`'s joining path being charged to the anchor.
HFW `docs/BUGS.md` carries the numbers.

**The rule below stands, and it was applied to itself** — the settings *were* diffed, and the diff
came back equal, which is what turned "comparison artefact" into "engine defect". Two of the three
examples that follow were artefacts; the third was not.

**Three comparisons this session were invalid for the same reason**, and each time the apparent
defect shrank or vanished once the settings were actually equal:

1. A 6.5 mm bar compared HFW-with-the-profile's-skirt against PrusaSlicer-with-`--skirts 0`: +48 %
   that became +9.4 %.
2. The torus compared an anchoring engine against an un-anchoring one: +9.4 % that is −8.1 %.
3. The sphere's "solid shell is short" was a per-class artefact; per layer, the middle of the
   sphere agrees to 0.1 %.

So the rule, and it sits above D123's measured-first rule because it comes before the measurement:

- **Before a number becomes a defect, list the settings each side was given and diff them.** The
  oracle's held-equal set is that record; anything not in it is a candidate explanation and gets
  checked before a line of engine code is read.
- A held-equal set that is *silent* about a setting is not a neutral default — the two slicers'
  defaults are different products. `infill_anchor`, `infill_anchor_max` and the skin inset are not
  in `scripts/oracle.py`'s set today, and they go in.
- The anchor itself stays: it is a deliberate feature, and an infill line that is not anchored curls
  up at the wall. What was wrong was the comparison, not the engine.

**What this cost.** Three turns of measurement, one built-and-reverted experiment and one fixture
written — all correct work, all avoidable by diffing two settings lists first. That is the cheapest
lesson in this file.

## D129 — a command-line save ends the process, and reports whether it worked

**Options**: (a) leave `--slice --save-gcode` sitting in the event loop, as it did; (b) quit after
the requested files are written; (c) require a `--quit` flag.
**Choice**: (b) for `--save-gcode` and `--save-project` only — a launch that names a file to write
is a scripted run.
**Reason**: the documented headless path wrote a complete 4 100 916-byte G-code and then never
returned, so every caller needed `timeout` and could not tell success from failure. A write error
now exits 1 with the message on stderr, and a successful write exits 0. Interactive launches, the
control socket and every menu path are untouched: they name no file, so nothing is taken from them.
**Measured after**: `timeout 180 ./target/debug/nextlayer-desktop --slice --save-gcode /tmp/b2.gcode
~/downloads/3DBenchy.stl` returns **0 in 4.65 s** and writes the same 4 100 916 bytes; it previously
exited only on the timeout's signal.
**How to reverse**: the `if wrote { cx.quit(); }` block in `slice_panel.rs`; deleting it restores the
old behaviour, which no other code depends on.

## D130 — A diagnostic becomes a gate when its question has a number with a right answer

This repository carried **fourteen** `#[ignore]` tests, ten of them with no reason on the attribute.
A test nobody runs is not evidence, and an `#[ignore]` with no reason is a defect nobody wrote down:
the next reader cannot tell "this cannot run here" from "this was too slow" from "this failed once".

**The rule, applied one test at a time.** A diagnostic stays a diagnostic while its output is a table
a human reads — "the spacings between wall loops", "the beads shorter than a bead is wide". It becomes
a gate the moment its question has a number with a right answer, because then the answer can be
asserted, and the assertion is what a change has to survive.

**Gated in this change (two):**

| test | the invariant it now asserts |
| --- | --- |
| `roles_on_the_top_layer` | a solid box's top layer is top surface (61 beads) inside both walls, holds no sparse fill and calls itself no bridge, and has exactly **4** outer-wall beads — one per side. The role is the preview's colour, so this is also the only test that ties a bead's role to what the plan planned. |
| `how_loops_close` | every wall chain closes to within **0.01 mm** of its own start (the renderer's join threshold), and no two consecutive beads reverse by more than **100°**. A close that overshoots draws a tab; a reversal is a fold. |

**Named instead (twelve).** Each now carries its reason on the attribute: the eight printing
diagnostics in `nextlayer-hfw::toolpath` (wall-loop offsets, bead tiling, beads per layer, short
beads, loops per layer, turn per joint, one layer's heights and chains, a plan's shape), the preset
store reader (reads this machine's `~/.local/share/next-layer/presets`), the real-model slicer, the
cabin-roles dump, and the renderer's timing harness. None of them can be gated as it stands: they
either need an environment (`NEXTLAYER_DIAG_MODEL`, a layer index), read a store that only exists
on this machine, or measure a duration.

**The palette is asserted too**, because it had no test either: `the_preview_palette_is_the_references_value_for_value`
pins all sixteen rows of `role_color` against Qt's `FeatureColors.hpp` hex for hex. The renderer's
other colour tests use `role_color` as their own oracle, so they proved the plumbing and not the
palette — a single wrong row would have been a bead in the wrong colour, in every window.

**Evidence.** App gate after this change: **434 passed, 15 skipped** (was 432 and 17: the two gated
tests moved from skipped to passing, none were added). Every remaining `#[ignore]` in the workspace
carries a reason — `grep -rn '#\[ignore' crates/` returns fourteen lines and two of them are the
module comment.

**What this change also found, and fixed first.** `docs/DECISIONS.md` was **949 lines** and its
preamble promised that `D114` means the same thing everywhere it is cited, while 71 numbers cited by
code and documents — D47 to D128 — had no entry at all. The cause is in the history: commit
`fbd42b0` (2026-12-07, "A command-line save ends the process") replaced the file with a
*truncated read of itself* plus one new entry — 3 990 deleted lines and a literal
`[Showing lines 1-931 of 4906 …]` marker left in the text. The record is restored from
`c30133e:docs/DECISIONS.md` (4 905 lines, D1–D128), that commit's own entry is kept and numbered
**D129**, and this entry is D130. `docs/INDEX.md` is regenerated with it. The lesson is the same one
this entry is about: a document is evidence only while something checks it — `tools/docs-index`
checks the index, nothing checked that a cited `D` existed, and now nothing needs to.

## D131 — `;WIDTH:` names the bead's width, and the deposited section is not a rectangle

An open question in this repository's record — the review's §7b, carried into `nextlayer-rust-claude.md`
as "§5.8" — said three counters disagree by 13–34 % on the same slice: path length × the file's
`;WIDTH:` × `;HEIGHT:`, the net `E` of the file, and the header's "filament used". Nobody knew which
was right, so nobody knew whether the application's footer, legend masses and header could be trusted.

**They are all right, and they are not the same quantity.** In order:

1. **`;WIDTH:` is the bead's nominal width** for that move — the number the writer multiplies into the
   bead's cross-section to get `E`, not a promise that the section is `width × height`.
2. **A perimeter's section loses its four corners.** `hfw_toolpath::bead_area` subtracts
   `h²(1 − π/4)`, which is **10.7 %** of 0.4 × 0.2; both reference slicers subtract the same term,
   and a profile calibrated without it over-extrudes by exactly that much. Skin and infill beads keep
   the rectangle, because their corners belong to their neighbours.
3. **Every move carries a per-vertex flow of at most 1** — the scarf that lets the nozzle land and
   lift on a continuous bead — and bridges are thinned further by `bridge_span_flow` so a long span
   does not sag.
4. **The comment is only re-emitted when the width moves by more than 0.02 mm**, so a move's own width
   can be up to that far from the last note.

So `path × ;WIDTH: × ;HEIGHT:` is an **upper bound**, and the `E` values are the plastic. The header's
filament is the file's net `E` exactly (§7a), its mass is that volume × the filament density, and the
application's footer reads that header — so **the application's figures are the deposited plastic and
are consistent**. What is wrong is only the assumption behind the third number.

**Measured** (`scripts/oracle.py`'s parsing, `G1` moves only, arcs excluded), on this machine:

| file | path × W × H | net `E` → mm³ | ratio |
| --- | ---: | ---: | ---: |
| `fixtures/cube.stl`, `profiles/voron_klipper.cfg` | 3 083.5 | 2 738.3 | 1.126 |
| `~/downloads/3DBenchy.stl`, same profile | 13 697.1 | 9 924 | 1.380 |

Those are the review's +13 % and +34 % reproduced, and per class the excess is where the model says it
should be: walls 1.17–1.21 (the corner term plus scarves), solids and top surfaces 1.05 (the note's own
0.02 mm quantisation), sparse 1.10, bridges 1.11–1.26 (the span thinning).

**The tests, so this cannot be reopened by a reader who multiplies.** `crates/gcode/tests/gcode.rs`
has `the_width_comment_names_the_bead_the_e_values_deposit`: it writes a job, reads the finished file
back, and requires that no move deposits more bead than its note declares, and that **every class
except a bridge reaches its declared width somewhere** — a note the `E` values never approach would be
a comment carrying a number the writer does not use. Bridges are exempt in writing, with the measured
0.360 mm against a 0.400 mm note, because `bridge_span_flow` is supposed to thin them.
`crates/toolpath/src/metrics.rs` has `a_wall_bead_loses_its_corners_and_a_skin_bead_does_not`: the
10.7 % term, `bead_width` inverting `bead_area`, and a solid bead keeping the rectangle.

**What was actually wrong, then, was the record and not the numbers**: §7b listed three candidate
causes, all of which are true, and neither the section model nor the delta was written down next to
the comment that a reader multiplies. Both are now — here, in `docs/DEVELOPMENT.md`, and in the two
tests above.

## D132 — The bead's roundness is in its normals, not its section

The owner, twice in one session: *"it looks blocky and not like round lines"*, *"the nextlayer qt
version looked a lot better than this rust version … make this look as good as orca"*. OrcaSlicer's
preview and the Qt application both draw beads that read as rounded ribbons; this application's read
as a stack of planks. The difference is not the palette, the light or the camera — the light rig was
already the Qt application's own numbers (D113) — and it is not the *shape* either, which was rounder
than the reference's.

**It is the normals, and the reference's shape is a box.** The Qt application renders its toolpath
with libvgcode (~/dev/NextLayer/upstream/src/libvgcode, reached from its GcodeView.cpp), whose
segment shader builds each extrusion as an **eight-corner box** — half width either side of the path,
half height above and below — and gives every corner the normal **from the segment's centre line out
to that corner**. A shaded box with radial normals *is* a tube: across the top face the normal sweeps
from 63° left to 63° right, and down a side it sweeps from 27° above horizontal to 27° below, so the
surface reads as a curve even though the silhouette is square. Mirror that file's own numbers:
`cross_section()` in `ObjExport.cpp` places right/top/left/bottom at ±½·width·right and
±½·height·up, and `segments.vs` computes `eye_normal = normalize(view_normal_matrix * (pos -
endpoint_pos))`.

This application had it exactly the wrong way round. `Scene::section` drew a **ten-point rounded
rectangle** — a flat crest over 55 % of the half-width, straight sides, two interior points per corner
arc — with **true surface normals**: straight up on the crest, sideways on the sides, and a hard
crease between them in one or two facets. A 0.4 × 0.2 mm bead is about 14 pixels wide at the zoom a
reader uses, so that crease is a visible edge and the flat crest is a bright plank with a dark side
below it. Ten corners bought no roundness at all; they bought 2.5× the vertices (5.0 M instead of
2.0 M on the Benchy's 84 000 beads).

**What changed, in `crates/nextlayer-render/src/scene.rs`:**

1. **The section is a four-corner box** — flat foot, flat crest, full width from one to the other —
   with each corner's normal radial from the bead's axis, computed from the *unstretched* offset so a
   mitre moves the surface without changing its colour. That is this decision in one sentence.
2. **`BEAD_BULGE` 1.06 → 1.0 and `BEAD_OVERLAP_FRACTION` 0.01 → 0.0.** Both existed to close a
   groove a *tapered* section left: consecutive layers interpenetrated so their rounded feet could not
   open air, and side-by-side beads overlapped so their valley floor was sealed. A box leaves neither
   groove — neighbours meet along a full-height face and layers along a full-width one — and any
   overlap at all puts two **exposed** faces in the same plane over a sliver, which z-fights. That was
   not theory: at 1.02 / 0.01 the walls and top surfaces carried a dotted seam along every bead and
   every layer, plainly visible at 10× (/tmp/nl-z2-wallzoom.png). With the overlap gone the dither is
   gone (/tmp/nl-v3-wall.png, /tmp/nl-v3-px.png). The only slack left is `BEAD_CAP_MIN_MM`, one
   micron, which is above the depth buffer's resolution at preview range.
3. **The shader stops clamping the light before the highlight.** `mesh.wgsl` computed
   `min(ambient + diffuse, 1.0) + specular`; the reference multiplies by `ambient + diffuse +
   specular` and lets the framebuffer clip. The clamp flattened every surface steeper than it into one
   colour — on a bead, the whole crest, the one part of it that has to read as a curve.

**The captures.** Before: /tmp/nl-prev1.png (the owner's framing, iso) and /tmp/nl-front.png (front,
20 mm from the target) — flat bright crests, near-black sides, a stair of planks on every sloped
surface. After: /tmp/nl-v3-mid.png (same framing) and its 4× crops /tmp/nl-v3-wall.png and
/tmp/nl-v3-px.png — the walls now read as stacked rounded ribbons with a soft crest line, which is
what the Qt application's own preview and OrcaSlicer 2.5.3's show (/tmp/orca-1.png, its 5× crops
/tmp/orca-z-hull.png and /tmp/orca-z-roof.png; Orca's are from its own libslic3r slice of the same
Benchy, `python3 ~/dev/HFW/scripts/oracle.py ~/downloads/3DBenchy.stl --keep`).

**The tests, so a later section cannot drift back.**
`a_bead_is_a_box_whose_normals_make_it_shade_round` requires the foot and the crest each to be one
flat face of the bead's whole width, and every body normal to equal the radial direction from the
bead's axis and to be neither straight up nor straight sideways — the two directions a flat face has,
which is the look this replaces. `two_layers_share_material_without_air_or_a_coplanar_face`
requires the upper foot to reach into the layer below by a hair and no more, landing on a crest that is
still full width. `a_beads_section_is_one_layer_tall_and_lands_on_the_layer_below` pins the height at
one layer plus the micron, and `a_mitre_does_not_narrow_the_bead` still holds the mitre stretch.

D113's section and D112's ten corners are history, not a description: the section is the reference's
box now, and the roundness those decisions looked for in geometry is where the reference puts it — in
the normals.

## D133 — A short bead is a corner, not a speck: the walls were being punched and capped

The owner, after D132: *"This looks better but not good enough at all … look at the corners of the
cabin, it looks very bad"*, and the question that has to be answerable: *"is this the renderer or
HFW?"* Both, and the corners were the renderer's.

**What the corners were.** `Scene::push_chains` dropped every bead shorter than a quarter of its own
width, and then — because a chain may not step over a gap — capped the material either side of the
hole with a flat lid. On the Benchy at 0.2 mm / 0.4 mm that rule threw away **3 360 of the 65 315
wall beads, 5.1 %**, and the worst layer lost 143 of them (`python3 /tmp/count_short.py`, parsing
`/tmp/nb2.gcode`, the file `--slice --save-gcode` writes). Those beads are not specks. HFW rounds a
bend with three to five chords of 0.05–0.17 mm — one outer-wall path of layer 160 is
`(-7.718,3.313) → (-7.418,-3.324) → … → (-7.394,-7.225) → (-7.291,-7.355) → (-7.232,-7.387) →
(-7.119,-7.412) → (-1.515,-7.723)` — and OrcaSlicer's own G-code for the same layer carries 18 beads
under 0.1 mm on its outer wall. So each dropped bead left a hole straight through the wall with a
flat plate on each side, one pair per layer, aligned with the seam's corner: the column of teeth the
owner photographed.

**Three changes, all in `push_chains`/`push_chain`:**

1. **A bead is dropped only for being a fold, never for being short.** `FOLD_SKIP_FRACTION` (half a
   width) decides: a reversal through a bead that short is the plan doubling back at the seam (HFW's
   own `docs/BUGS.md`, "A perimeter can reverse direction at the seam") and is not material; a
   reversal through a longer bead is a fill stroke turning around, which ends the chain and gets its
   lid. Everything else is swept, however short.
2. **A chain may step over `BRIDGE_MM` = 0.2 mm.** The seam's reversal is dropped, so the material
   either side of it is 0.02–0.05 mm apart rather than touching; refusing every gap above
   `JOIN_MM` (0.01 mm) split a wall at its seam once a layer. The loop-closure test uses the same
   tolerance, because HFW closes a perimeter 0.02–0.05 mm short of where it started.
3. Nothing else. The mitre, the lids and the radial normals (D132) are unchanged.

**A new diagnostic answers "plan or renderer?" in a number.** `crates/nextlayer-hfw/tests/path_contiguity.rs`
slices the Benchy and prints, per layer and per role, how many beads there are, how many paths the
plan grouped them into, whether a path's beads are contiguous, and how many are short:

```
NEXTLAYER_CABIN_MODEL=~/downloads/3DBenchy.stl NEXTLAYER_CABIN_LAYER=100 \
    cargo test -p nextlayer-hfw --test path_contiguity -- --ignored --nocapture
=== 3DBenchy.stl layer 100: 613 beads ===
  Outer wall             beads  182  paths    5  gaps-in-path   0  short<0.25w  12  tiny<0.1mm  23
  Inner wall             beads  258  paths   20  gaps-in-path   0  short<0.25w   6  tiny<0.1mm  10
  Gap fill               beads  143  paths   32  gaps-in-path   0  short<0.25w   1  tiny<0.1mm  10
  Top surface            beads   25  paths   25  gaps-in-path   0  short<0.25w   0  tiny<0.1mm   0
```

So the plan is sound where it matters for this defect: an outer wall is **one path of 44–186
contiguous beads**, not a scatter, and the short beads in it are corner chords.

**Where the engine does make the renderer's job harder, measured on the same layer:** HFW's
top-surface and solid-infill strokes are **0.8–1.6 mm** where OrcaSlicer's are **6.1–6.9 mm**, and
each is its own path in both; HFW closes its perimeter with a 0.30 mm jog where Orca uses a 0.38 mm
chord. Draw those honestly and a wall shows more joints than Orca's does — but joints, not holes.
The renderer's job is to make a joint invisible, and a dropped bead is not a joint.

**The captures.** `/tmp/nl-fix2.png` (iso, whole cabin), `/tmp/nl-look-a.png` (shallow angle on the
cabin's side wall, layers about 10 px apart), `/tmp/nl-top160.png` (top view at layer 160 with the
range set to `1-160`), and their crops `/tmp/nl-fix2-corner.png`, `/tmp/nl-top160-wall.png`. The
teeth are gone and the walls read as continuous stacked ribbons; the arch's staircase is the model's
own 45° overhang.

**The tests.** `a_short_corner_chord_is_drawn_rather_than_left_as_a_hole` sweeps a 0.05 mm chord
through a 90° bend and requires one chain — no lid in the corner.
`the_seams_own_reversal_is_stepped_over_instead_of_capping_the_wall` requires a 0.03 mm reversal to
be dropped while the two real beads either side stay one tube.
`a_real_reversal_breaks_the_chain_so_a_fill_stroke_can_turn_around` is the case the seam rule must
not swallow: a full-length reversal is material, so it ends the chain.

## D134 — The oracle for "is the render good?" is Orca opened on our own file

The owner asked for a way to drive OrcaSlicer's camera. It turned out to need no privilege:
`/dev/uinput` on this machine already carries an ACL for the logged-in user
(`getfacl /dev/uinput` → `user:cwebb:rw-`), so `nohup ydotoold &` is the whole setup, and
`ydotool mousemove/click` then zoom and orbit Orca's preview. Earlier sessions recorded "Orca's
camera cannot be driven here" as a limitation; it was a missing daemon, not a missing permission.

**Why this matters more than a nicer screenshot.** Opened on a Benchy written by *this* engine —
`orca-slicer /tmp/nb2.gcode`, which lands straight in Preview — Orca draws the plan as smooth
shells: rounded bows, continuous ribbons, no teeth. That is a second renderer reading the same
beads, and it splits every "our preview looks bad" into two answerable halves:

- **the renderer's**, when Orca is clean and we are not (D133 was exactly this: 3 360 wall beads
  under 0.1 mm were being dropped and capped);
- **the plan's**, when both draw the same artefact, which is then a `HR-<n>` in
  `docs/HFW-REQUESTS.md` and nothing in this repository.

**The two commands**, and they are the standard from here:

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl   # slice, then save the G-code
orca-slicer /tmp/nb2.gcode                                 # same beads, the reference renderer
```

The pointer recipe (canvas needs one click before the wheel, the wheel's sign is not reliable, the
wheel over Orca's right-hand slider scrubs layers instead of zooming) is in `docs/DEVELOPMENT.md`,
"The same plan, drawn by OrcaSlicer".

**What it did not settle.** Two plan-side differences are on record as **HR-2**: five 0.300 mm
beads on layer 160's outer wall that move the wall sideways by one line width rather than
travelling between parallel segments (`(-7.718,-3.313) -> (-7.418,-3.324)` and four more), and a
3–5 chord budget per bend where libslic3r uses 2. Both are small enough that Orca's own render of
the same file looks clean at the zooms that matter, so neither is claimed as the reason anything
looks worse — the claim is only that they are the plan's, not ours, and that "buttery" is a
property of the path before it is a property of the shader.


## D135 — The bead's section is a diamond, because the reference's is

D132 replaced a ten-corner rounded rectangle with a four-corner **box** and put the roundness in the
normals. The normals were right. The shape was wrong, and the owner saw it at once: *"the green top
layer looks like it's overlapping the perimeters … it looks blocky, not round lines"* — a box has a
flat crest and flat neighbours, so two beads meet along a full-height face with no valley and a wall
reads as planks.

**The reference's section, read out of its source this time, not inferred from a field name.** The Qt
application renders toolpaths with libvgcode, which builds its segments in
`src/Slic3r/App/libvgcode/ObjExport.cpp`:

```cpp
Vec3f w_shift = 0.5f * width * right;
Vec3f h_shift = 0.5f * height * up;
ret.right.position = v + w_shift;   ret.right.normal = right;
ret.top.position   = v + h_shift;   ret.top.normal   = up;
ret.left.position  = v - w_shift;   ret.left.normal  = -right;
ret.bottom.position = v - h_shift;  ret.bottom.normal = -up;
```

Four corners on the axes — **a diamond**, not a box — and a normal straight out along each one.
`resources/shaders/140/segments.vs` agrees: its vertex placement picks a horizontal sign and a
vertical sign from a table of pairs, and for a horizontal bead those pairs are `(1,0)`, `(0,1)`,
`(0,-1)` and `(0,0)` — right, crest, foot, and the axis itself. There is no `(1,1)`: no corner.
D132 read `CrossSection`'s field names (`right`, `top`, `left`, `bottom`) as the faces of a box
when they are the four points of a rhombus.

**The change**, in `Scene::section`: `place(half, mid)`, `place(0, top)`, `place(-half, mid)`,
`place(0, bottom)`, with the same radial normal as before — which on a diamond is exactly the
reference's four axis normals. `BEAD_CORNERS` stays 4, so the vertex count and the 2.0 M vertices it
costs on the Benchy do not move.

**What it buys.** A ridge down every bead and a V between every pair: a wall of stacked beads now
reads as ribbed round lines, and a top surface as parallel tubes with valleys, which is what
`/tmp/crop-orca.png` (OrcaSlicer's own slice of the Benchy) shows and what
`/tmp/crop-diamond.png` (ours, same model, same view) now shows too.

**What it costs**, and the reference pays it as well: consecutive layers meet ridge-into-V, so their
flanks cannot touch and a fine groove runs between them. D111/D113 worried that this "wedge of air"
would make the cabin look like it floats on the deck; at 0.2 mm layers it reads as a layer line, and
it is what the reference draws.

**Not changed**: the light rig. Qt's `GcodeView.cpp` deliberately moves libvgcode's two lights from
camera space to world space ("the shading is fixed in the model, so a face keeps its value from every
angle"), and `mesh.wgsl` mirrors those numbers. OrcaSlicer keeps them camera-relative, which is why
the same geometry looks softer there; that is a look decision for the owner, not a bug.


## D136 — The toolpath's lights follow the camera, as OrcaSlicer's do

The owner, after D135: *"I want it to be like orcas."*

D113 put the Qt application's toolpath rig into `mesh.wgsl` — two lights, ambient 0.45 and diffuse
0.48 on the key, 0.18 on the fill — and Qt's `GcodeView.cpp` deliberately re-references both of them
to the **world** ("the shading is fixed in the model, so a face keeps its value from every angle, the
way the model view's own rig does"). We mirrored that exactly. OrcaSlicer does not: it leaves the two
lights where libvgcode declares them, in **camera space**.

**What changed**: the rig is now libvgcode's `Lights.hpp` `DEFAULT_LIGHTS`, value for value, and
lit in view space —

| | travel (view space) | ambient | diffuse | specular | shininess |
| --- | --- | --- | --- | --- | --- |
| key | `(0.4574957, -0.4574957, -0.7624929)` | 0.45 | 0.48 | 0.075 | 20 |
| fill | `(-0.70014, -0.140028, -0.70014)` | 0.0 | 0.18 | 0.0 | 0.01 |

with `ambient + diffuse·N·L + specular·(V·reflect(travel, N))^shininess` per light, summed and
multiplied by the colour, clipped only at the end. To light a face in the camera's space the shader
needs the view matrix on its own, so `Frame` and the uniform block now carry it
(`Globals` 96 → 144 bytes); `lines.wgsl` and `decal.wgsl` declare only the projection, which is a
smaller struct over the same buffer and stays legal.

**Why this is the right deviation from Qt.** Qt's own comment is kept in the shader beside the
numbers, because it states the trade honestly: with the lights pinned to the camera, orbiting sweeps
the shading across the part as if a shadow were moving, and a face does *not* keep its value. With
them fixed in the world, a wall can go flat and crease-less when the camera meets the light
head-on — which is exactly the "not as buttery as Orca" the owner has been looking at. The owner's
standing instruction is OrcaSlicer's look, so the rig follows the camera; a single re-reference puts
it back, and the numbers do not move.

**Photographed**: `/tmp/compare-lights.png` — OrcaSlicer's own slice (left), this renderer with the
world rig (middle), this renderer with the camera rig (right), same model and view. The ribs on the
right are soft and evenly lit from any angle; the middle's go hard and dark on one flank.


## D137 — A switch sets its mode; and the legend's dead click could not recur

Found 2026-12-09 by giving `tools/nl-cockpit` a `click X Y` verb and pointing it at the header. The
owner asked for the legend's dead row to be fixed first; chasing it with a real click found a bigger
defect behind it and then found that the legend was already well.

**The header's `Preview` switch did nothing from the Model screen.** `shell/header.rs` asked the
wrong question:

```rust
if !target || this.preview.read(cx).show() { /* toggle */ }
```

For `Model` (`target == false`) that always toggles, which is why pressing Model from the preview
worked. For `Preview` (`target == true`) it toggles only when the toolpath is *already* showing —
so the one way into the preview was the Model button, and the Preview button only ever *hid* it.
A switch sets the mode; it does not toggle. It is now
`fn mode_wants_switch(showing_preview, target) -> bool { showing_preview != target }`, a pure
function with all four combinations pinned by a test, so the shape cannot come back.

Verified by click, which is the only way this defect was ever visible: from the Model screen,
`tools/nl-cockpit click 1826 27` on `Preview` leaves `state` reporting `shown`, and
`click 1718 27` on `Model` reports `hidden`. `cmd "mode preview"` passed throughout, which is why
no test caught it: **the channel and the pointer are two different inputs, and a control has to
answer both.**

**The legend's rows could not recur.** `docs/BUGS.md` has carried "the legend's rows do not answer
a click" since 2026-12-06, blamed on the card's `overflow_y_scroll` swallowing it. Clicking
"Outer wall" at window `1460,376` now reports `Outer wall off` from `cmd roles`, the row dims in the
capture, and the model redraws without its walls (`/tmp/legend-row-clicked.png`); three clicks in a
row toggle it on, off, on. Whatever the 12-06 build did, today's row carries a unique `id`, an
`on_click` and a `cursor_pointer`, and the scroll container passes the click through. The entry
moves here rather than staying in the bug list, because a defect that cannot be reproduced is not
a plan item.

**The instrument**, which is the real deliverable: `tools/nl-cockpit click X Y` / `move X Y` take
**window** coordinates, read the geometry from `hyprctl clients`, raise the window's workspace,
measure `ydotool`'s absolute space against `hyprctl cursorpos` (2× the screen on this machine, and
assuming 1× is what turns a click into a silent miss), land within two pixels, click `0xC0`, and put
the desktop back. `DEVELOPMENT.md`'s "nothing on this machine can inject pointer input" is corrected
in the same commit — it stopped being true the moment `ydotoold` was started.


## D138 — Lay on face: Qt's fourth tool of the first group

The rail drew three of Qt's tools (move, rotate, scale) and said why: `face` was not built (D100).
It is built now, and it is Qt's tool rather than a substitute for it — armed by the rail's fourth
button (icon `layers`, its own hint from `main.qml:405`, key `L` from `main.qml:288`), and its
argument is a click, which is why its card stays shut (`Tool::has_fields` is empty, Qt's
`visible: root.hasFields`).

**The maths is the reference's own, not an approximation.** Qt's `PlateDocument::placeOnFace`
calls `next_layer::layFacetFlat(mesh, pose, facet)` and then `dropToBed(id)`; the freestanding
Rust behind that (`src/app/src/Orient.rs`, `lay_facet_flat`) turns the facet's normal onto
straight down along the shortest arc and leaves the pose's translation for the drop. `nextlayer_core
::orient::lay_facet_flat` does the same two steps in one answer:

- the facet's normal is taken **in the mesh's own frame** (`facet_normal`, three vertices of a
  triangle soup), turned by the object's current rotation, then `Quat::from_rotation_arc(down, -Z)`
  is composed on the left of that rotation — so the chosen facet lies flat whichever way the part
  was already standing;
- the footprint's centre stays where it was, so a turn does not walk the part across the plate;
- the lowest vertex lands on Z = 0 exactly, which is Qt's own self-test ("place-on-face: facet N
  laid flat, base at Z 0.00", refusing anything over 0.05 mm).

`Document::lay_on_face` records one undo step and answers `LaidOnFace::{Placed, AlreadyFlat,
NoFace}`, so the toast says which happened: a facet already down is not an edit, and a sliver with
no normal is refused rather than guessed at (`Orient.cpp` returns the pose unchanged for the same
reason).

**Where it lives**: `Tool::Face` in `transform_panel.rs` (no fields, so no card); the rail's fourth
button; `ViewportShow::face_tool` and `object_facet_at` in `viewport_view.rs` (the picker answers an
object *and* a triangle, where `object_at` answers only the object); `Action::LayFace` bound to
`L` in `keymap.rs`, in a new `Tools` group of the `?` window.

**Photographed by clicking**, not by a command: armed with `tool face` (Qt's status line "click a
face to lay it on the bed" in the toast), a click on the hull's side laid the boat on that face —
`/tmp/face-done.png` — and the slice that followed reports **157 layers** against the upright
model's 240, because the part is now 31 mm tall instead of 48. The engine accepted the new pose, so
the part really is resting on the bed.

**Not done, and named rather than faked**: Qt tints the facet under the pointer before the click
(`hoverNode`, `Viewport.qml:670-687`). That needs the renderer to draw one tinted triangle, which
this repository has no path for yet; the tool works without it, and `docs/STATE.md` lists it as a
look gap rather than pretending it is done.

## D139 — A piece of plate furniture behind the camera ate every press in the viewport

Found while trying to click a facet: **every press inside the viewport opened the plate's
`⋮` menu**, with the face tool armed or not — so it predated D138.

The plate's six buttons and its two labels are GPUI divs positioned at a screen point the camera
projects (`ChromeSpot`), and the projection was trusted implicitly. With the camera framed close on
the model, the button column stands *behind* the near plane, where `world_to_screen` divides by a
vanishing `w` and answers with 14 539 px per millimetre instead of 3. The `more_vert` hit area came
out **407 086 px wide** — a div over the whole window, above the canvas, so it took every press.
Measured from the app's own log with a temporary `eprintln!` while the camera sat at
`yaw -45 pitch 32 distance 113.8`:

```
chrome Some("delete")    spot 3873.2,973.2   size 918.6x918.6     mm 28.00x28.00
chrome Some("more_vert") spot 19435.3,13250.8 size 407086.8x407086.8 mm 28.00x28.00
```

**The rule now**: an item is chrome only while it is on the canvas and no larger than it
(`chrome_is_sane`, one pure function, five cases pinned — including those exact numbers). Off-screen
furniture is not drawn and cannot be clicked, which is what Qt's decals do by being clipped with the
plate.

**How it was found is the point**: a command could not have. `plate_action Menu` works over the
channel; the defect was that a *pointer* press was delivered to the wrong element, and only
`tools/nl-cockpit click` (D137) could see it. Two of the three defects this instrument has found so
far are of that kind.


## D140 — The face under the pointer is tinted before the press, and the sliders own their bands

Three gaps closed in one pass, all of them found by comparing this application against the Qt
reference frame rather than by reading its code first.

**1. The lay-on-face hover (STATE item 8).** Qt's `hoverNode` (`Viewport.qml:672-688`) draws the
face under the pointer while the tool is armed, and `PlateScene::setHoverFacet`
(`PlateScene.cpp:176-262`) decides *which* face: the seed triangle, then a flood fill through
shared vertices that keeps only facets whose normal agrees with the seed's to `dot >= 0.9995` and
which lie within 0.05 mm of its plane. It draws them in `QVector4D(0.18, 0.74, 0.99, 1)` with
`NoLighting` and `NoCulling`, lifted `centre + (v - centre) * 1.004` — a scale about the model's
own centre, because a stored triangle's winding may point either way and a normal-shaped lift
would sink inside the model exactly when it does.

Here: `nextlayer_core::orient::face_facets` and `face_patch` are that rule, over the triangle soup
this mesh actually is — "shared vertex" means "the same point at a micrometre", and degenerate
facets are refused exactly as `facet_normal` refuses them. `ObjectDraw` grew an `unlit` flag that
lands in the uniform's spare `tint.w`; the shader returns the flat colour when it is set, so no
second pipeline was needed. The viewport tracks the pointer only while the tool is armed
(`track_hover_face`), rebuilds the patch only when the facet changes, and puts it away when the
tool is disarmed. Photographed on the Benchy: the cabin's roof is one flat cyan face, two
triangles, before the click.

**2. The moves slider was drawn through the camera cluster.** Qt gives each slider a band and
insets everything else by it (`main.qml:1682-1827`: the right column's bottom margin is
`md + bottomInset + cameraBarHeight + md`, and the camera card rides `bottomInset` above the moves
slider). This layout put the camera cluster at the viewport's bottom edge and the moves track
behind it, so the track's right end and its `Move 1-217 / 217` label were drawn through the icons.
`MOVES_BAND` is now that band: the camera cluster sits above it, and the right column ends above
both. The layer slider keeps the right edge, and the column starts left of it, as Qt's
`rightInset` does.

**3. A layer drag stopped when it outran the handle.** Qt's `Slider` grabs the mouse; GPUI's
per-element `on_mouse_move` is hit-tested, so a drag faster than the 19 px track stopped scrubbing
the moment the pointer left it. While a handle is held, a transparent shield over the 3D view now
takes the pointer and keeps scrubbing. The test proves both directions: with the shield the layer
under a pointer 200 px off the track is the layer at that height, and with the shield removed the
same test fails on the layer the press had set.

**Still missing from the legend, measured rather than guessed**: Qt's legend header is a view-type
picker with thirteen entries and its Options group has nine toggles; this one offers
`Feature type` and no options. Height and Line width are computable from what the plan already
carries; the other eleven view types and every option need engine data, and are asked for as
HR-4 and HR-5 rather than faked.

## D141 — The legend's header is a picker, and two of Qt's thirteen views are real

The owner compared the two preview legends side by side: *"the top legend in the nextlayer-qt 3d
viewport, it has way more clickable options than the rust version has."* Measured, Qt's header is
a `ComboBox` of **thirteen** view types and its Options group has **nine** toggles
(`GcodeView.cpp`, `VIEW_TYPE_ENTRIES` and `OPTION_TYPE_ENTRIES`); ours was a label reading
`Feature type` and had no options at all.

**What is now real.** `nextlayer_core::LegendValue` has the three entries this engine can answer
from the plan it already carries — `Feature type`, `Height` (a layer's `height_mm`), `Line width`
(`ToolpathMove`'s wider end) — and `Toolpath::legend_value` reads them from the plan rather than
recomputing anything. The header is a picker with Qt's two hit areas: the name opens the list,
the chevron folds the card, and one press does not do both (`PreviewLegend.qml:80-142`).

**The colours are libvgcode's.** `BAND_PALETTE` is `DEFAULT_RANGES_COLORS`,
`ColorRange.hpp`, value for value — eleven stops from bluish to reddish — and `band_color`
interpolates between two bins the way `ColorRange::color_at` does, so a range view is a gradient
rather than eleven flat steps. The legend's rows follow `ColorRange::values`: **one** row when the
print has a single value, **two** when it has exactly two, otherwise one row per palette colour.
Values are compared at a micrometre, because `print_z - bottom_z` in f32 gives the same 0.2 mm
layer as 0.20000000298 on one layer and 0.19999998808 on the next — comparing bit patterns turned
one value into eleven identical legend rows, which is how that bug was found.

**Beads are coloured per bead, not per chain.** The wall of a chain already took one colour; a
width view needs each span to take its own, so `push_chain` carries a colour per bead and the lids
take their own end's. The control channel names the same three ids: `legend-view feature|height|
width`, and `state` reports which one is showing.

**Photographed** on the Benchy at Voron 0.2 (`tools/nl-cockpit start --file
~/downloads/3DBenchy.stl`, `cmd slice`, `cmd preview`): `Line width` lists eleven bands from
0.14 mm to 0.60 mm and paints the hull's wide beads red-orange and the chimney's narrow ones
blue; `Height` lists the one row `0.20 mm` the print actually has; the picker's open list shows
`Feature type`, `Height`, ✓ `Line width`.

**What still waits, and is asked for rather than faked**: the Options group (travel, wipe, retract,
unretract, seam…) needs non-extruding moves the plan never carries (HR-4), and the other eleven
view types — speed, flow, fan, temperature, layer time, tool, filament — need per-move printing
values (HR-5). Qt's `Time` column is in the same request: the plan carries no per-role time. A
`legend-view speed` is refused by name today, not silently ignored.

## D142 — The strip over the viewport is Qt's, control for control

The owner's words: *"the top legend in the 3d viewport still doesnt have as many clickable
options as nextlayer. You need to actually open next layer and look at it."* So it was opened:
`~/.local/bin/next-layer ~/downloads/3DBenchy.stl` on a workspace of its own, then a capture of
the window (`/tmp/qt-live.png`) cropped to the strip (`/tmp/qt-toolbar-left.png`), and the same
file read afterwards — `ViewportToolbar.qml` for the row, `main.qml:206-229` for the action list,
which is where Qt keeps the names, icons, hints and enabled rules.

**Qt's row**, left to right: the plate selector (`Plate 1 ▾`, accent, with a lock glyph while the
plate is locked), then the plate cluster — `add`, `content_copy` (clone), `lock`/`lock_open`,
`delete` (disabled at one plate), `more_vert` (the plate menu) — a divider, `add_box`, a divider,
then ten object actions: `folder_open` (add model), `undo`, `redo`, `list` (the object drawer),
`delete` (danger), `content_copy` (duplicate), `filter_center_focus` (centre),
`vertical_align_bottom` (drop to bed), `grid_view` (arrange), `autorenew` (auto-orient) — then the
`Slice plate ▾` and `Export G-code ▾` split pills.

This bar had five of those controls and drew duplicate before delete, so the two bars did not line
up. It now draws them in Qt's order with Qt's icons and Qt's hints, and every one of them drives
something: clone and delete a plate, lock and unlock, the plate menu, add a model, undo, redo, the
object drawer, delete, duplicate, centre, drop, arrange, orient.

**One control is deliberately absent**: Qt's `add_box` ("Add a shape or modifier volume"). This
application has no primitive shapes and no modifier volumes, and a button that opens nothing is a
lie — the tool rail's own rule (`QT-PARITY-SPEC.md:242`: a tool the engine cannot drive is left
out, not drawn greyed) applies to the strip as well. It goes in when the shapes do.

**Measured against the reference frame**: Qt draws **16** controls between the selector and the
pills; this one now draws **15** — the 16th being `add_box`.

**Not done, and named rather than faked**: Qt's header carries four mode chips (`Home`, `Model`,
`Preview`, `Device`) against this application's two, because Home and Device are screens that do
not exist yet (stage 13 of `docs/PARITY-PLAN.md`); and the tool rail's remaining nine icons —
`cut`, `measure`, `text`, `fuzzy`, `support`, `seam`, `colour`, `layers`, `calibrate` — need engine
work the plan does not carry (HR-4/HR-5 and beyond), which is why the rail draws Qt's first group
of four and stops. The printer row's second button in Qt (`grid_view`, "All machines") opens a
machine catalogue; this application has no catalogue surface, so that button waits for it rather
than duplicating the row's own list.

## D143 — The machine catalogue, and the printer row's second button

STATE's parity row 3 named it and never closed it: *"The preset rows carry one button (a gear);
Qt carries a second icon per row."* Read from the reference, the second icon is on the **printer**
row only — `grid_view`, hint "All machines (the catalogue and your own)"
(`SettingsPanel.qml:356-372`) — and it does not open a second list beside the combo: it reopens
the printer step of Qt's setup flow, which is a browsable catalogue of machines.

So the button is real only when there is a catalogue to open. `shell/catalogue.rs` is that
surface: a card over the window with Qt's anatomy — a title, the count, a scrolling list of the
store's machines with the one in force ticked, and a footer naming the directory they came from.
A press applies that machine through the same `choose_preset` the row's list uses, so there is one
path to "this is the printer now". It opens from the new `grid_view` button on the printer row and
from `catalogue open|close` on the channel.

**Photographed**: `cmd catalogue open` on the Benchy — `Machines`, `4 machines`, `Voron 0.2`,
`Voron 1.8`, `✓ Voron 2.4 350`, `Voron 2.4 350 (0.6 nozzle)`, `from
~/.local/share/next-layer/presets/local/next-layer-custom`.

## D144 — Home is a mode, and the plate the window remembers

Qt's header carries four chips — `Home`, `Model`, `Preview`, `Device` — and this application drew
two. The third is now drawn and works: `Home` is an overlay over the plate (`HomeView.qml`, `z: 8`),
so leaving it is a mode change and nothing is rebuilt, and it carries Qt's own sections — a one-
line pitch, **Start** with its action cards, **Recently opened** with a "Clear all" and an empty
state that says `Nothing opened yet`.

**Recently opened is stored**, not remembered in memory: `src/recents.rs` keeps eight paths, newest
first, deduplicated, **one path per line** in `~/.local/share/nextlayer-rust/recent.txt`, written
the moment a file opens and by the launch argument too. One path per line rather than JSON because
the contents are paths and nothing else, and a format that cannot fail to parse cannot leave the
list unreadable after a crash mid-write. A missing file is an empty list, not an error.

**What is deliberately different, and why:**

- **The window still starts on the plate, not on Home.** Qt lands on Home; changing that here would
  put an overlay in front of the viewport for every existing test and every `nl-cockpit` capture
  that begins with `--file`. It is a one-line change once the capture loop is taught to close it,
  and it is recorded rather than smuggled in.
- **Two Start cards, not three.** Qt has `New project`, `Open project` and `Open model`; this has
  one `Open a model or project` because its open dialog takes both, and two cards that do the same
  thing is a worse lie than one card that says what it does. `New project` clears the active plate.
- **No `Device` chip.** Qt's Device tab is an embedded Chromium view of the printer's own front end
  (`DeviceView.qml`), with an editable address. This application has no web engine and no printer
  host, so the chip is left out rather than drawn dead — the same rule the tool rail and D142's
  `add_box` follow.

## D145 — Home is Qt's page, section for section, and it says when a file was opened

The first Home pass was a stack of cards: no pitch, no rules, no machine block, no stamps. The
owner's words: *"it looks nothing like nextlayer-qt's."* So the reference was opened and its Home
captured — a click could not drive the Qt window from this machine, so the frame came from its own
headless path with a copy of `main.qml` whose starting mode is `homeMode`:

```fish
sed 's|property string mode: .*|property string mode: root.homeMode|' \
    src/qt/qml/main.qml > src/qt/qml/main-capture.qml      # deleted afterwards
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt \
    --qml ../src/qt/qml/main-capture.qml --smoke --shot /tmp/qt-home-capture.png
```

**What the frame shows, and what this now draws**: the pitch (eyebrow in the accent, a 38 px
headline, a paragraph, three promise chips); **Start** with its rule-headed cards, each an icon in
its own well, a title, a subtitle and a chevron; **Recently opened** with `Clear all` and one row
per file — the name, `model · /path`, and when; **This machine**, three rows and the count of what
the library holds; and the version line. Qt's own wide two-column form is drawn only when it has
hero artwork (`wide: width >= 1240 && root.heroSource !== ""`), which this application has not, so
it draws Qt's *narrow* column, centred, at 720 px — the layout the reference itself falls back to.

**Stamps are stored now.** `recents.txt` holds `path<TAB>unix-seconds`; an entry written by the
previous build has no tab and simply shows no stamp. The stamp is **relative** ("just now",
"3h ago") rather than Qt's absolute `2026-12-09 11:34`, because an absolute one needs the local
time zone and this application has no time-zone source it can trust; a relative one is exact
without one. That is the one visible difference on the page, and it is deliberate.

**Photographed**: `/tmp/home-new.png` and `/tmp/home-stamps.png` — the pitch, both action cards, the
recents rows with `just now` on the file opened this session, `This machine` resolved to `Voron 2.4
350 / Voron 0.2 / 2.4 ABS`, and `4 printers · 6 processes · 35 filaments available`.

### What D145 got wrong the first time, and the correction

The owner asked for Home to be *exact*: *"it looks nothing like nextlayer-qt's … it needs to be
the exact same."* The first pass drew Qt's **narrow** column on the argument that this
application has no hero artwork (`wide` in Qt needs one). That argument was wrong in its premise:
the artwork exists in the reference and AGENTS allows its data and artwork to be taken — only its
QML and C++ are off limits. `src/qt/assets/brand/next-layer-printer.png` is now
`apps/nextlayer-desktop/assets/brand/`, and Home draws Qt's **wide** form: the plate of actions at
70 px in from the left edge, a 35 px gutter, then the aside card — artwork, pitch, chips, a rule,
**The rest of the stack** and two product cards — with a 70 px margin on the right. `Start` has
Qt's three cards (`New project`, `Open project`, `Open model`), every card an icon well, a title, a
subtitle and a chevron. Measured against the reference frame: left column 570 px, aside from
675 px to 1830 px, both now matching.

The relative stamp stands (see above); everything else on the page is Qt's, and the aside says what
the two other projects in the stack are instead of Qt's three-way pitch, because they are what sits
beside this application on this machine.

## D146 — The preview reads the writer's own move plan, on HFW `4e6534e`

HR-4 and HR-5 are answered by the engine: `hfw_gcode::Gcode::moves` is a `MovePlan` of **every**
move the file writes — the beads with their feature, and the travel, wipe, retract, unretract and
seam moves with their geometry, per move speed, flow, fan and temperature, and per layer the
seconds it takes. It is recorded where each command is written, so a preview built from it cannot
disagree with the G-code beside it.

The pin moves `084874f → 4e6534e` and `crates/nextlayer-hfw/src/slice.rs` stops generating preview
geometry of its own: `toolpath_from_moves(&written.moves, bottom_layers)` maps the plan one move to
one move. **The skirt is not added again** — the plan already carries skirt, brim, raft and the
in-layer strokes, and the old `toolpath_from_job_with_skirt` path (which took paths from
`hfw_gcode::skirt_paths`) is gone, so drawing the skirt twice cannot come back by habit.

Roles still come from `feature_of`, through `role_of_feature`, and keep the one refinement the plan
cannot express: solid skin on the lowest layers is the reference's `Bottom surface` (D109). The
`Overhang wall` refinement is **not** preserved — the plan carries a feature, not the share of a
path that hangs over air — so an overhang wall now reports `Outer wall` / `Inner wall` until the
plan can say. That is a regression against D109 and it is recorded here rather than hidden.

`ToolpathMove` gains `kind: MoveKind` (`Extrude, Travel, Wipe, Retract, Unretract, Seam`). A path
id is no longer carried by the plan, so it is recovered from where the writer stops extruding — a
travel, a wipe, a retraction or a seam — which is exactly where one loop ends and the next begins.
Two loops that meet at a point therefore stay two paths, because the file travels between them.

Measured on the Benchy at Voron 0.2 (`cmd kinds`): `extrude 83812 · travel 15232 · wipe 0 ·
retract 2457 · unretract 2457 · seam 1803`.

## D147 — The legend's Options group is real, with counts instead of times

Qt's legend carries an **Options** group under the line types — Travel, Wipe, Retract, Unretract,
Seam, and four more — each row a colour dot, a name, a time and a show/hide dot
(`PreviewLegend.qml`'s `optionRows`; `GcodeView.cpp`, `OPTION_TYPE_ENTRIES`). Five of them are now
real: `preview.option_rows()` reports each kind with its count and its switch, the legend draws the
rows in Qt's order, a press toggles that kind, and `option travel|wipe|… on|off` drives the same
rows from the control channel.

Travel and wipe are real segments and are drawn as hairlines under the beads; retract, unretract
and seam do not move the nozzle, so their rows count them and draw nothing. **Qt prints a time per
row; this prints a count**, because the plan carries seconds per *layer*, not per kind — a number
this application can attribute, where a time would have to be invented.

**One deliberate difference**: the options start **off** here. Qt's start on, and a preview that
has never drawn a travel move would fill with fifteen thousand hairlines the first time it is
opened. The default is one line in `ToolpathState::new`, and flipping it is the whole change.

## D148 — The pin moves to HFW `e488ff5`, where skin fill stops landing on the walls

HR-3 is answered by the engine (HFW `docs/BUGS.md` B-10): the dialect's `infill_anchor` is a
*sparse-fill* setting, and the engine had applied it to every solid skin family, so each skin line
reached 0.15–0.2 mm into the shell. The pin moves `4e6534e → e488ff5` and **no application source
changes**: the adapter already reads the plan, and the plan is now built without the skin anchor,
with the sparse anchor capped at half a bead and the overlap at the reference's 15 % (stored as a
ratio, so it follows a width change).

Measured on the Benchy (`role_overlap`, same environment), internal solid infill goes **16.0 /
16.6 → 14.1 / 13.7 %** of its area over the wall band — the 15 % the reference laps by — sparse
**0.4 %** (the 0.000 mm centre-line pair is gone), and bead-level over-wall **48.3 → 6.5 %**, against
OrcaSlicer's 12.0 % and PrusaSlicer's 50.1 %. Gap fill over the wall band moved the other way (8.6 →
38.5 % on layer 120, 10.6 → 55.6 % on 165): the band the anchored skin ends used to cover is now a
real gap and the gap pass fills it, abutting the wall by construction. The total is 1.8 % under the
reference mean and inside the references' own 6 % spread, so this is a role difference at the line
ends, not extra plastic.

The pin also closes a determinism defect the old finish arithmetic hid: the threaded job and the
synchronous slice differed by 0.025 mm on every infill line. HFW derives the finish in one function
now (B-10), and the adapter needed nothing.

Gate: `tools/nl-build gate` — fmt, clippy, 467 tests, 17 skipped — passes at the new pin.

**Reverses** by moving the five `rev =` lines back; the diagnostic to watch is `role_overlap`'s
solid row, which returns to Prusa-like over-wall if the anchor comes back.

Photographed with travel on (`/tmp/options-on.png`): the rows read `Travel 15232 ◉`, `Wipe 0 ○`,
`Retract 2457 ○`, `Unretract 2457 ○`, `Seam 1803 ○`, and the viewport draws the travel hairlines.

### D147, corrected: the writer's moves are rows under Feature type, not an Options group

The first pass gave them a heading of their own — **Options** — because Qt's `PreviewLegend.qml`
has one (`optionsOpen`, a row that expands into `optionRows`). The owner's answer was the rule
this project actually follows: *"That stuff in orca is not under options, it still under feature
type. Again this needs to be the same as nextlayer as it's based off orca."* Orca's legend is one
list — the extrusion roles and then travel, wipe, retract, unretract and seam — and Qt's own
heading is a packaging difference on top of libvgcode's feature legend.

So the five rows are now the last rows of the **Line type** list, with the same anatomy as the
roles: an 8 px swatch, the name in bold, the two numeric columns and the same show/hide dot. Their
swatches are the colours they are drawn in (`kind_color`), the `%` column is a dash because a
non-extruding move deposits nothing, and the `Usage` column carries the count. The list's bound
moved from 300 px to 430 px so the longer list is the list a person sees, and it still scrolls
for a window too short to hold it, as the reference's does — at 560 px it holds all sixteen line
types and the five rows on a 1058 px window, and the G-code card below it gives up the space, which
is the same tension the reference's right-hand column has.

`/tmp/legend-merged3.png`: the row list after the change — Skirt, Brim, … Custom, and the five
kinds below them in the same table.

### D147, second pass: the legend folds to five rows, and it keeps the wheel

Two things were wrong with the 21-row list. It was a panel over the print rather than a legend
beside it, and the wheel over it reached the camera, so reading the list zoomed the model.

- **Folded by default.** The list shows the five line types that laid down the most plastic, in
  the table's own order, and a last row reading `Show all 21 ▾`. Pressing it opens every line
  type plus the writer's five kinds and prints `Show fewer ▴`; the row is only drawn when there
  is something hidden. Folded height 168 px, open 560 px.
- **The card holds the wheel.** `ViewportView::with_chrome_wheel` takes the shell's
  pointer-on-the-card flag (`Rc<Cell<bool>>`, set by the card's own hover listener) and the
  camera's wheel listener returns while it is true. The list under the pointer scrolls; the
  model behind it does not zoom.
- **The fold is addressable**: `legend-rows all|folded` over the control channel, because a
  photograph cannot say whether the list was open when it was taken (D108).

Tests that hold this: `shell::tests::the_legend_folds_to_five_rows_and_opens_on_a_word`
(the verb and its refusal) and
`viewport_view::tests::a_card_over_the_plate_holds_the_wheel_instead_of_the_camera` (cameras
must not zoom under the card, and must zoom again once the pointer leaves it). Pointer input
cannot be injected on this machine, so the wheel half is proven by that test and by the flag,
not by a photograph.

`/tmp/folded-final.png` (five rows and `Show all 21 ▾`) and `/tmp/expanded-final.png` (all 21).
### D148 — the Device screen is a native Moonraker surface, not the printer's own web page

Qt's Device tab (`~/dev/NextLayer/src/qt/qml/views/DeviceView.qml`, 327 lines) is an **embedded
web view**: an address field that accepts `10.0.0.22`, `Connect`, `Reload`, `Printer's page`, a
status dot and `PrinterLink::printerState()`'s one line, over a QtWebEngine page pointed at the
printer's front end (Mainsail or Fluid on port 80). Uploads go to Moonraker on 7125 instead, through
libslic3r's `PrintHost`.

This application cannot draw that page: `gpui-ce 0.3` has no web-view element, and no `wry` is in
the tree. Adding one is not a control — it is a browser, a compositing path and a dependency the
toolkit does not own.

**Decision**: the Device screen is built native — Qt's chrome (address field, Connect, Reload, the
status dot and line, and the error card with its reason and *Try again* in this application's own
colours) over a panel carrying the same four facts the status line reads, plus the file job list.
State is `GET /printer/objects/query?print_stats&virtual_sdcard&heater_bed&extruder`; sending is a
multipart `POST /server/files/upload`. `ureq` + `serde_json`, behind a trait, tested against a
stub server.

**What this loses, stated rather than hidden**: the printer's own UI inside this window, its camera
stream and its console. If the owner wants those, it is a web-view decision of its own (wry, or a
sibling window that is not GPUI), and it gets its own entry then. Recorded because the standing rule
is "mirror the Qt control, and say what is missing" — not "substitute silently" (D56's family).

**Also decided here**: the four steps and their acceptance tests are written into `docs/STATE.md`
so the next session has a reachable target instead of an opinion, and the previous STATE's dated
records moved whole to `docs/archive/STATE-2026-12-09.md` — that file was carrying six months of
history under a heading that says "the present", and the gate count in it had already gone stale
twice.

### D149 — what the Device screen keeps from Qt, and the three things it does differently

D148 decided the panel would be native. Built and photographed (`/tmp/device-live.png`,
`/tmp/device-error.png`), here is the ledger, because a screen that quietly reshapes the reference
is the thing the owner keeps catching:

**Kept, control for control** (`DeviceView.qml`): the address field with `10.0.0.22` as its
placeholder, `Connect`, `Reload`, the small round dot, the status sentence word for word, the
`cloud_off` + reason + `Try again` card, and the "did not answer"/"unreachable" colour rule.

**Different, and why**:

1. **`Printer's page` is not drawn.** In Qt it re-points the web view at the printer's own front
   end; here there is no page to point, and a button whose effect is "nothing" is the one thing the
   project's rules forbid. The address field accepts the same string, so a person who types
   `voron.local` gets the same host stored.
2. **The empty state does not offer `Mainsail` / `Fluid`.** Those two buttons navigate the web
   view; here they would be labels. The sentence says what this window does instead: state,
   temperatures and files.
3. **The panel's contents are ours.** Qt's page carries whatever Mainsail draws; this shows the
   four facts the status line reads as tiles, a progress bar, and the gcodes list with sizes, read
   from `/server/files/list?root=gcodes`. More useful for the two things a person does here (is it
   printing, what is on it), less capable than a full front end by everything else Mainsail has.

**Also recorded**: the refresh runs on GPUI's background executor every five seconds while the
screen is visible, and a failed refresh keeps the last numbers on screen with the failure sentence
above them — the same way Qt's page keeps its last render rather than going white. Qt's five-second
`Timer` calls its (synchronous) link; ours must not block the frame thread, because this
application draws the whole window on it.

### D150 — sending to the printer: two menu rows instead of a dialog, and the file that arrives is the file that was checked

Step (c) of D148. Qt's path is `Export G-code ▾ ▸ Send to printer…` → `PrintHostDialog` (host,
kind, API key, Test, Send, Send-and-print) → libslic3r's `PrintHost`. Here the address is already
stored — the Device screen's `Connect` writes it — so the dialog has nothing left to ask. The two
actions become **two rows**: `Send to printer…` and `Send and print`.

**What is sent** is `slice.result().gcode`: the text HFW's verifier accepted and the same string
`--save-gcode` writes. It goes as Moonraker's `POST /server/files/upload`, a hand-built multipart
body (`printer::upload_body`) — one `file` part and one `print` field — because the bytes are then
a value a test can compare, and because a helper's boundary choice would be a hidden variable.

**The acceptance is a hash, and it was taken against the owner's real Voron 2.4**, not a stub:

```
./target/debug/nextlayer-desktop --slice --save-gcode /tmp/nb-verify.gcode ~/downloads/3DBenchy.stl
curl -o /tmp/nb-from-printer.gcode .../server/files/gcodes/3DBenchy.gcode
sha256sum /tmp/nb-verify.gcode /tmp/nb-from-printer.gcode
fb593f9...  both
```

4 300 162 bytes each way. The printer's own file count went 88 → 89, and the app's Device screen
listed it without a reload.

**Progress** is `(sent, total)` from a `Read` wrapper ureq pulls through, so the footer's bar
reports what has actually gone down the wire rather than a timer's guess; the body is sent chunked
because its length is not known to the transport until it is done. The footer shows
`sending 3DBenchy.gcode — 2.1 / 4.1 MiB` with a bar, and the toast reports the stored name the
printer answered with.

**Not tested, and said so**: `Send and print` sends `print=true` and was not run against the real
machine — starting a 1 h 10 m job is the owner's press, not a test's. The field is in the body, the
stub test asserts `print: false` goes out for `Send to printer…`, and the value is one argument.

**Also in this change**, because the Device screen exposed them:

- The header's four chips laid out into a second row when `Device` was added — the new chip was
  appended inside the Preview chip's wrapper instead of beside it, and the groups had no
  `flex_none`, so the row overflowed the 40 px bar. Now one row, one accented chip per screen:
  captured in all four modes.
- The Device screen's five-second refresh loop used to exit when the screen closed while its
  "running" flag could still be set; reopening it a moment later then left a screen that never
  refreshed. One loop now lives for the window's life and does nothing while the screen is shut.
- `mode home|device` joins `mode model|preview`, and `send [print]` drives both new rows, so a
  capture or a script can reach every screen and the send without a pointer (D108).

### D151 — the printer's own page opens in its own window, and why it cannot be inside the Device screen

The owner's words after using step (b): *"The device tab doesn't show full mainsail … I want it to. Also the
reload button opens a file picker window?"* Both were real. The second was a bug; the first is a
limit, and it gets answered as far as this toolkit allows rather than refused.

**The file picker.** An open popup keeps painting over whatever screen is up, and the Export menu's
rows sit at the same height as the Device screen's control row. A press meant for `Reload` landed on
`Export G-code…`, which opens the portal's save dialog. A screen change now closes every popup
(`Shell::close_popups`), and the test `opening_the_device_screen_puts_the_menus_away` pins it.
Two more defects of the same family were found on the way: the `Connect` and `Reload` chips shared
a widget id with their own wrappers (GPUI routes by id, so a duplicate is a coin toss), and the panel
clipped its list instead of scrolling, so a printer with 88 files showed a screenful with no way to
see the rest.

**Full Mainsail.** Qt embeds the printer's page in a `QtWebEngine` view inside the Device tab. This
application draws with GPUI over wgpu; `gpui-ce 0.3` has no web-view element and no foreign-surface
path, so a page cannot be composited into this window at all. What it can do — and now does — is
open that page in **Chromium's app window**: `chromium --app=<page>`, which has no address bar, no
tabs and no menu, is titled with the printer, and shows the whole front end. `Printer's page` (Qt's
third button) and `cmd page` open it, from the stored address, with `xdg-open` as the fallback.

**What that costs, said out loud**: it is a second window, not a tab; it does not follow the app's
theme; and closing the app does not close it. What it gains: the real Mainsail — job queue,
temperatures, toolhead, macros, console, gcode preview — which no native panel in this repository
was ever going to match, and which is what the owner asked for.

`/tmp/mainsail3.png` is the real page against the owner's Voron: `Voron 2.4 R2`, Standby, the job
queue with the `3DBenchy.gcode` this application had just uploaded, Toolhead and Extruder.
`/tmp/device-scrolled.png` is the native panel scrolling its full file list.

**If it must be inside the window**, that is a web-view decision with its own bill: a GTK/WebKit
child surface composited into a wgpu window, or a toolkit that has one. It is not a control, and it
is not scheduled here.

### D152 — a web view of our own: WebKitGTK offscreen, frames into GPUI

The owner's requirement, twice stated: *"I want mainsail and or layer inside of nextlayer-rust, not
its own window."* D151 answered that with a Chromium app window because `gpui-ce` has no web-view
element. That was not enough, and it should not have been: the toolkit has no element, but the
application can own one.

**The shape**: a second binary, `apps/nextlayer-webview`, runs a GTK `OffscreenWindow` with a
`WebKitWebView` — the system's own web engine, version 2.54 here, the same engine the Qt
application links as QtWebEngine. It snapshots the page every 40 ms into a frame file
(`/dev/shm/nextlayer-page-<pid>.frame`, header + BGRA rows, written `.tmp` and renamed so a reader
never sees half a frame) and takes commands on a Unix socket: `navigate`, `resize`, `click X Y`,
`move X Y`, `scroll N`, `type TEXT`, `key NAME`, `quit`. `apps/nextlayer-desktop/src/webview.rs`
spawns it, polls the frame file on a 40 ms ticker, and turns each frame into a
`gpui::RenderImage`; `shell/device.rs` draws it with `img(ImageSource::Render(..))`, captures the
canvas bounds so a window click becomes page coordinates, and forwards typed characters and the
scroll wheel.

**Why a process**: WebKitGTK wants a GTK main loop and, on this machine, software GL — the
accelerated path aborts the process when there is no surface to bind to (`LIBGL_ALWAYS_SOFTWARE=1`
and `WEBKIT_DISABLE_COMPOSITING_MODE=1` are set inside the helper). None of that belongs in a window
that must keep drawing at 60 fps.

**Measured before it was built**, in a throwaway probe, because a plan that cannot render is not a
plan: 10 fps of 900 × 700 snapshots with software GL; a JS click at a point reached the page
(`document.elementFromPoint(100,60).click()` flipped a listener's state); the page rendered is the
real Mainsail, temperatures and job list live.

**What works now** (`/tmp/device-page.png`): the Device screen shows the printer's own front end —
Mainsail's header with Upload & Print and Emergency Stop, the Standby job list with
`3DBenchy.gcode`, and Temperatures with live readings — inside this window, with Qt's address row
and status line above it.

**What does not work yet, said plainly**:

1. **Scrolling the page.** `page scroll N` and the wheel reach the helper, but Mainsail scrolls an
   inner element that the script's walk-up has not found; the screen does not move. Next step is to
   scroll the element under the pointer, and to fall back to synthesising a wheel event.
2. **The page is laid out at a fixed 1100 × 1200 and stretched to the panel** (`ObjectFit::Fill`), so
   its text is squashed. The `resize` command and the bounds plumbing exist; the frame has not yet
   come back at the new size, so this is unfinished rather than working.
3. **Clicks** go through the same path as the probe's successful click, but a click on the embedded
   page has not been photographed changing the page. The verbs exist: `page click X Y`.
4. **Typing** into a page input is wired (characters and Backspace/Enter/Escape) and unverified.

**Kept from D151**: `Printer's page` still opens the page in a Chromium app window. It costs nothing,
it is a second view on the same printer, and until (1)–(4) are done it is the only one whose input
is known to work.

### D152, second pass: the page was laid out at 1100 x 1200 and then stretched — that was the whole of "the UI looks big"

Measured, not guessed: while the Device screen was up, the frame the helper wrote was **1100 x 1200**
(`/dev/shm/nextlayer-page-<pid>.frame`, first 12 bytes), and the panel it was drawn into is about
1848 x 880. The screen drew that frame with `ObjectFit::Fill`, so the page was magnified 1.68x
horizontally and squashed vertically — "the UI looks big and you cannot use it" is exactly what that
produces. It also explains why scrolling did nothing: a 1200 px page laid out 1200 px tall has
nothing to scroll.

**The resize never reached the view.** The app sends `resize W H` from the canvas bounds it captures,
and the helper called `set_default_size()`, which an offscreen window that is never shown again does
not honour. The helper now calls `resize()` and pumps the loop, and it is measured working:
`./target/debug/nextlayer-webview --width 1600 --height 820` writes a **1600 x 820** frame.

So the page should now be laid out at the panel's own size — right-sized text, and real content
below the fold for the scroll path to move. That path is the next thing to verify end to end; the
verbs to do it are already there (`page click X Y`, `page scroll N`, `page type TEXT`, `page key NAME`).

**On "is there a Rust package for this"**: there is no crate that puts a browser inside a wgpu
window. `wry` on Linux is GTK+WebKitGTK and always makes its own window; Servo's embedding API is
not ready for this; CEF offscreen rendering is the real alternative and it is a ~1 GB binary
distribution plus a compositor of its own. What this repository has — WebKitGTK offscreen, frames
over shared memory, input over a socket — is the same technique most embedders use when the host
renderer is not GTK, and it is now inside the window rather than beside it.
### D152, third pass: the page is laid out at 1600 x 820 — the right size, and it scrolls

The layout size was the whole of "the UI looks big": the page was laid out at **1100 x 1200** and then
drawn with `ObjectFit::Fill` into a panel about 1848 x 880, which magnifies it 1.68x horizontally and
squashes it. The helper now takes the size it is asked for (`resize()`, measured: 1600 x 820 in the
frame header), and the page is opened at **1600 x 820** — close to the panel's aspect, so the stretch
is about 7% rather than 68%.

`/tmp/page-size.png` is the result: Mainsail's own sidebar (PRINTERS, DASHBOARD, CONSOLE, HEIGHTMAP,
G-CODE FILES, G-CODE VIEWER, HISTORY, MACHINE) with the job list and Temperatures at readable size,
and a scrollbar inside the job list — the page has real content below the fold now, which it did not
at 1200 px tall.

**Still open, and this is the honest list:**

1. **The panel's exact size never reaches the helper.** The canvas that measures the drawn bounds
   reports `unmeasured` (`page info`), so `resize` is never sent with the panel's own numbers and the
   page sits at the 1600 x 820 default. 7% of horizontal stretch remains. The measurement is the bug,
   not the plumbing.
2. **Clicks do not land.** `page click 80 300` on Mainsail's CONSOLE row changes nothing, while the
   same script in the probe flipped a listener on a plain page. Mainsail's navigation is a router
   link, and a synthetic `MouseEvent` + `click()` is not always enough. The next attempt is a real
   `GdkEvent` through `gtk_widget_event` — the one path WebKit treats as trusted input — which was
   skipped earlier because gtk-rs does not expose the field setters; it is reachable with the C
   structs directly, and it is the correct fix rather than more JavaScript.
3. **Typing** was never verified for the same reason.

**On packages**: there is no Rust crate that embeds a browser into a wgpu window. `wry` is GTK +
WebKitGTK on Linux and always makes its own window; Servo's embedding API is not ready; CEF offscreen
would work and costs a 1 GB binary distribution and its own compositor. The frame-and-input bridge in
this repository is the standard technique for a non-GTK host, and the remaining defects are inside it,
not a reason to change approach.
## D150 — The pin moves to HFW `6c4205a`, where a shell band is filled along its ring

The engine's B-11: on a part whose surface is not vertical, the solid band just inside the
perimeters (the `ensure_vertical_shell_thickness` ring) was filled with the layer's rectilinear
skin pattern, and every chord of that pattern left its curved end gap unprinted. The band is now
filled by exact offsets of the part's own contour, clipped to the band's cells. Measured on the
engine's own panel: sphere skin -18.0 % -> -13.4 %, torus -10.6 % -> -6.7 %, twelve-model median
-1.5 % -> -1.3 %.

The pin moves `e488ff5 -> 6c4205a` and **no application source changes**: five `rev =` lines and the
lock file. Verified with the gate's own parts: `cargo fmt --check` fails on an uncommitted
`device.rs` that belongs to another session and not on this commit, `tools/nl-build clippy` is
clean, and `tools/nl-build test` runs **490 tests, 490 passed, 17 skipped**. The slice figures in
`docs/STATE.md` (240 layers, 3.69 m, 9.75 g) were read on `e488ff5` and are recorded there as such;
re-reading them on this pin is a `tools/nl-build bench-slice` run in the cockpit loop, not a number
to be guessed.

### D153: the page is a child window on X11, and the frame bridge is the Wayland fallback

**The problem this answers.** D152 delivered the printer's page as frames over a socket and faked
input with script-dispatched DOM events. Mainsail ignored those events, and no amount of tuning
would have helped: a `MouseEvent` created by page script has `isTrusted === false`, and every
framework router checks it.

**What Qt and Orca do**, read from the Qt application in `~/dev/NextLayer`: the Device tab is a
`WebEngineView` in a `Loader` — Chromium composited by Qt's scene graph, with **Qt input events fed
to Chromium's input pipeline**. Orca does the same thing through wxWidgets' web view. In both cases
the toolkit owns the web view and hands it events; nothing is dispatched from page script. That is
the whole trick.

**What Rust has**, checked rather than guessed:

- `wry` is not a candidate: its Linux path is `build_gtk(&container)` — WebKit in a widget of *your
  GTK window*. Its `build_as_child` is X11 only and takes a raw X window. Neither reaches a wgpu
  application that owns its own window.
- `cef` (tauri-apps/cef-rs) **is** the QtWebEngine equivalent: offscreen rendering into textures and
  `send_mouse_click_event` / `send_key_event` straight into Chromium's input pipeline. The cost is a
  ~1 GB Chromium distribution, a helper process model, and `CEF_PATH` plumbing on every machine.
- WebKitGTK's offscreen path has no input API of its own, but GTK does: `gtk_main_do_event` with a
  real `GdkEvent`, aimed at the view's `GdkWindow`, is the path WebKit's own test harness and its
  WebDriver use.

**What is now in the tree.**

1. **X11 embedding.** With the X11 backend the application hands its window id
   (`raw_window_handle` → `XcbWindowHandle`) to the helper, which realizes its GTK window, sets
   **override-redirect** (a managed toplevel is adopted by the X window manager and comes back as a
   second window beside the application — measured), reparents it into our window and places it on
   the Device panel. Measured result: Mainsail drawn inside the window at the panel's rect,
   `/tmp/emb-opaque.png`. Two defects of the first attempt were measured and fixed: the child was
   composited **translucent** (no opaque region, so our own panel showed through), and it was placed
   at its first size only (the region has to follow the placement).
2. **`gtk_main_do_event` instead of `gtk_widget_event`** for the bridge's input, which is the
   documented trusted-input path.
3. **`--x11`** selects the backend; the default stays Wayland, where the frame bridge remains the
   only option — a Wayland client cannot host another client's surface, and that is a property of
   the protocol rather than of any particular library.

**Measured, and not yet measured.** Rendering inside the window, at the panel's rectangle, opaque,
with Mainsail's own navigation and job list: **yes**. A synthesised X11 click (`XTestFake*` through
libXtst) on Mainsail's sidebar did **not** navigate, so input through the embedded window is **not
yet proven**; a real pointer has not been tried, and that is the next thing to try before any claim
is made about the Device tab being usable.

### D153, second pass: measured, and one defect left

**Input works.** With the real X pointer path (XTest through libXtst, aimed at the window), the
embedded page responds: the hamburger opened Mainsail's own navigation drawer, and a click on
**CONSOLE navigated the page** — `http://10.0.0.22/` became `http://10.0.0.22/console`. That is a
router change driven by a trusted input event; no script dispatched anything.

**The page fills the panel.** `/tmp/device-final2.png`: Mainsail's drawer (PRINTERS, DASHBOARD,
CONSOLE, HEIGHTMAP, G-CODE FILES, G-CODE VIEWER, HISTORY, MACHINE), the job list with its thumbs, the
Temperatures table and the temperature graph, at the window's own size, drawn by WebKit.

**Still wrong: the child keeps the corner it was created at.** The size follows the panel (a resize
takes), the origin does not: the page sits at the window's top-left instead of below the address row,
so it covers this application's header and leaves its own native panel visible along the bottom. The
placement sends `place LEFT TOP WIDTH HEIGHT`; GTK's `resize()` on a reparented window is followed by
its own layout pass, and that pass is what puts it back at 0,0. The fix is to place the window *after*
GTK has finished with it (an `idle_add` after the resize), not in the same call.

**Backend choice.** The application now runs on the X11 backend by default, because this is the only
way a Wayland session can host a real web view inside the window; `--wayland` keeps the native
backend with the frame bridge. The X11 backend reports a scale factor of 2 on this machine for a
1:1 monitor, so the scale is set to 1 before the platform is created unless the environment says
otherwise.

### D153, third pass: the child window is a window, and that is the end of this road

Tried the remaining fix for the reparent path: place the page from a later loop pass, after GTK's
own layout, so it holds its corner. Measured, with the page up and nothing else changed:

```
hyprctl clients | grep -i nextlayer
nextlayer-rust      [9,13]   1902x1058      <- the application
Nextlayer-webview   [67,186] 1856x907       <- the printer's page, a window of its own
```

The geometry is right — `(67,186)` inside our window, `1856x907` is the panel — and the compositor
still lists the page as **a second window**, because an XWayland client's child surface is presented
as its own surface. That is what a user sees as Mainsail popping out of the Device tab, and no
amount of X11 geometry work changes it: the compositor, not the geometry, decides.

So the child-window path is closed for a Wayland session. The two facts that remain:

- WebKitGTK renders and accepts trusted input (D153 second pass: a click navigated the page), so the
  engine is not the problem — the window is.
- CEF is the only Rust path that renders a browser into **our** texture and takes input through the
  browser's own event API, so there is no second window to be adopted: the arrangement QtWebEngine
  and Orca use, done the way a GPU application has to do it.

The frame bridge stays as it is (Wayland fallback, page visible in the panel, input synthesised);
the next work is CEF, not more X11.

Sizes measured on this machine, since the choice is a packaging one: `orca-slicer-bin` installs
**623.66 MiB** (`pacman -Qi`), this application's release binary is **48.4 MB**, and CEF adds its
own Chromium — roughly a 200-300 MB build download and a 150-250 MB shipped library.
## D154 — The pin moves to HFW `3480362`, where a solid surface reaches into the shell by its own overlap

Two engine fixes since the last pin, both measured against **the model's own volume** rather than
against another slicer, because the two references disagree with each other by 1-8 % in total and up
to 20 % by class on the same models:

- The solid fill used the *sparse* fill's wall overlap (15 %) where the dialect states a separate
  `top_bottom_infill_wall_overlap` of 25 %. That cost 0.055 mm of fill width on every side of every
  solid surface. At 100 % density the engine went from **1.1-1.7 % under the model to 0.2-0.7 % under
  it** on five fixtures (cube −1.38 → −0.71 %, sphere −1.17 → −0.61 %, torus −1.69 → −0.42 %), which
  is closer to the truth than OrcaSlicer on two of them.
- The wall bead's rounded corners were re-tested and **kept**: switching to the full rectangle takes
  the deposit to +1.71 % (cube) and +3.69 % (torus), above both references, because this engine's
  wall paths run ~10 % longer than the nominal perimeter and the corner term is the matching half.

The pin moves `6c4205a -> 3480362` and **no application source changes**: five `rev =` lines and the
lock file. Gate: **`cargo fmt --check`, clippy and 491 tests all pass** (`tools/nl-build gate`).

The slice figures in `docs/STATE.md` (240 layers, 3.69 m, 9.75 g) were read on `e488ff5` and are still
labelled that way; two engine changes have moved them since, so re-reading them is a `bench-slice` run
rather than a number to be guessed.

## D155 — A windowless Chromium renders into memory we own: the probe, and the three facts it cost

The question the CEF plan had to settle before any of the Device screen could depend on it
(`docs/CEF-PLAN.md`): **does a page render offscreen here, at the panel's own size, with no window
appearing?** `crates/nextlayer-page/src/bin/nextlayer-cef-page.rs` answers it — windowless browser,
`on_paint` into a `Vec<u8>`, `do_message_loop_work` in a loop, last frame out as a PPM.

**What changed.** The probe exists and prints the numbers that distinguish a render from a blank:
paints, size, lit share, mean colour, and the load's HTTP status. Measured: a local page came back
**1856x907, mean rgb 19.9/53.3/86.0** against a `#123456` background — byte-identical PPMs from two
runs — and the owner's Mainsail came back **217 paints, 1856x907, http 200**, in its own dark palette
(`#121212` is the page's `theme-color`), 2 988 distinct colours in the frame. Nothing was opened on
the compositor: no window, no X11 handle, no reparent.

Three things cost the session and are now written into the plan rather than rediscovered:

1. `cef::api_hash(CEF_API_VERSION, 0)` must be the first call into the library. It *configures* the
   API version; before it, `cef_api_version()` answers `-1`, and the library's C-to-C++ adapters
   dispatch on that number — the first `Client` handed across the boundary dies in a `LOG(FATAL)`
   that prints **nothing**, so the symptom is "SIGTRAP in the middle of browser creation" and nothing
   else. Reading the library's own wrapper sources (`~/.local/share/cef/libcef_dll/ctocpp/`) is what
   made it a five-minute fix instead of a guess.
2. A field in `wrap_client!` is a constructor argument and nothing more. `get_render_handler`
   answers from the `fn render_handler(&self)` declared *inside the impl block*; without it the
   client has no render handler, and the library refuses to create the windowless browser by name.
   The plan's earlier note ("the field named `render_handler` is what `get_render_handler`
   returns") was wrong and is corrected there.
3. `view_rect` + `screen_info` are what make the page the size it was asked for, with
   `device_scale_factor = 1.0`; the panel's size is not implied by `WindowInfo::bounds`.

**What still differs.** CEF is not in the application. `PageSurface` is still a stub with a URL and
a size; there is no texture, no input forwarding, no loading-state line, and the Device screen still
draws the frame bridge (D152) / opens the printer's own page in a Chromium app window (D151). This
pass also used **software** OSR: the frame is a bitmap copied through memory, and `accelerated_osr`
(`on_accelerated_paint` plus `osr_texture_import`) has not been exercised at all — it is the second
pass, and only if a copy measures badly.

## D156 — The page is one windowless browser, handed out by revision

D155 proved a windowless Chromium renders into our memory. This is the shape that carries it into
the application, and the two settings that make the shape possible.

**What changed.** `crates/nextlayer-page` is a real crate in two halves. `lib.rs` has no CEF in it:
`PageState` holds the last frame, its revision and the load's state (`loading`, `http`, `error`), and
`PageFrame::rgba()` does the BGRA→opaque-RGBA conversion an image view needs. `surface.rs`, behind the
`cef` feature, is the driver: one browser per Device screen, `open(url, size)`, `take_frame()`,
`status()`, `resize()`, `navigate()`, `reload()`, dropped when the screen closes.

The two settings are not preferences:

- `multi_threaded_message_loop = 1`. CEF runs the browser process's own UI thread, so this
  application pumps nothing and no CEF call has to happen on GPUI's thread. The alternatives both
  fit badly: `CefRunMessageLoop` would own the thread GPUI owns, and `CefDoMessageLoopWork` from a
  frame callback puts an unbounded amount of browser work inside a frame budget. The price is that
  every callback arrives on a CEF thread — all shared state is behind one mutex — and that
  `CreateBrowserSync` is no longer legal, so the browser is created asynchronously and its handle
  arrives through `LifeSpanHandler::on_after_created`.
- `take_frame()` answers by revision: a tick that finds the same frame costs an integer compare, and
  only a genuinely new frame is copied or converted.

The engine is initialised once per process and never shut down while a browser exists — so a second
Device screen pays for its browser and nothing else. `shutdown()` is exposed for a process that is
exiting, and nothing else calls it.

**What still differs.** The Device screen does not draw any of this yet: it still holds the `WebView`
frame bridge (D152). There is no input forwarding (`send_mouse_click_event` etc.), no `on_popup_*`
handling — a `select` opening would paint into an "other popup" surface that is dropped on the floor —
and `accelerated_osr` is untouched, so every frame is a bitmap copied through memory. The desktop
crate has no `cef` feature yet, and its `main()` does not call `execute_process`, which it must before
a browser can be created inside the application rather than beside it.

**Measured.** Five unit tests in `PageState` pass with and without the feature (`cargo test -p
nextlayer-page`). The probe, rewritten as a client of `PageSurface`, writes a PPM byte-identical to
the pre-surface probe's for the local test page, and 20 s of the owner's Mainsail gave **190 frames
taken, 1856x907, http 200**. A missing `CEF_PATH` answers its own sentence instead of trapping.


## D157 — A verb is proved by its effect, and a cancelled load is not an error

The surface's four verbs were written and compiled, then the owner asked the fair question — "have
you actually tested this works?" — and the answer was no: nothing had exercised `resize`, `navigate`
or `reload` at all. Writing the check found two defects in code that had passed its gate.

**What changed.** `nextlayer-cef-page --selftest` drives one browser through open → resize → navigate
→ reload → dead host, and prints one PASS/FAIL per verb, checked by *effect* rather than by return
value: the frame comes back at the new size, the pixels at that size change, the second request
really leaves the machine, a dead host names itself. `tools/page-fixture` serves the three pages that
make those checks meaningful — a fixed page, and one whose colour changes per request, so a reload
cannot pass on a cached frame. The fixture's own log is the independent half of the reload check.

Two defects the check found, both invisible to a compile and a green gate:

- **`ERR_ABORTED` is not a failure.** Every navigation aborts the one before it, and CEF reports that
  against the address being left. Passed through, the Device screen would show an error line under a
  page that is loading fine — and the selftest's dead-host check passed on exactly that, i.e. a green
  tick with no meaning. `on_load_error` now drops it.
- **`http://127.0.0.1:1/` fails as `ERR_UNSAFE_PORT`**, so the "dead host" check was testing
  Chromium's port policy, not a connection failure. The dead host is now a high port (`18099`).

**What still differs.** This says the engine works, not that the application uses it: no Device
screen draws a CEF frame yet, there is no input forwarding, and the window shows the same Device
screen it showed before this work began. The selftest is a diagnostic, not a feature.

**Measured.** `tools/page-fixture 18080` + the selftest command in `docs/CEF-PLAN.md`: open painted
1856x907 in 80 ms; resize repainted at 1000x600; navigate changed mean rgb 20/54/87 → 111/31/141;
reload repainted again 111/31/141 → 151/31/111 with two `GET /tick.html` in the fixture log;
`ERR_CONNECTION_REFUSED (http://127.0.0.1:18099/)`; exit 0, six checks, none failed.

## D158 — The Device tab is a Chromium page drawn in our own window

D155 proved a windowless browser renders into memory; D156 made it a surface; D157 checked its verbs.
This puts it in the application, which is the point of the whole exercise: Qt's Device tab contains
the printer's own front end, and until now this one could not.

**What changed.**

- `apps/nextlayer-desktop` has a `cef` feature (off by default, forwarding to `nextlayer-page/cef`),
  and `main()` now calls `nextlayer_page::run_as_helper()` **before it reads argv**: Chromium's
  helpers are this binary re-executed with `--type=…`, and a helper that gets as far as the window is
  a second application. Without the feature the line is not compiled.
- `apps/nextlayer-desktop/src/page.rs` is the screen's one page API: `open`, `poll`, `size`,
  `location`, `resize`, `navigate`, `click`, `scroll`, `type_text`, `key`, `place`, `embedded`,
  `failure`. Two engines behind it — Chromium (CEF) and the WebKit frame bridge (D152) — so the
  Device screen stopped knowing which one it has.
- Input goes through CEF's own event API: `send_focus_event`/`set_focus`, `send_mouse_move_event`,
  `send_mouse_click_event` (down then up), `send_mouse_wheel_event`, `send_key_event` (raw key down,
  character, key up — a page that is given only the character refuses some fields).
- `page info` reports `now`, the address the page is *showing* (`frame.url()`), not the address it was
  given: a link, a redirect or the page's own router can move it, and without that number a click
  could not be checked at all.
- `tools/nl-cockpit start --features LIST` and `tools/nl-build build <args>` now pass a crate's
  features through, so the capture loop is the same tool for both builds; the whole-workspace
  feature build it used to do was both wrong and 19 minutes long.

**What still differs.**

- `Printer's page` still opens the same page in a Chromium app window (D151). Qt's third button
  re-points the embedded view; here the view is already the printer's page, so the button is a second
  view of the same thing until someone decides what it should be. Not silently changed.
- Popups are dropped: a `select` opening paints into CEF's "other popup" surface, which `on_paint`
  ignores, so a dropdown is invisible.
- `device_scale_factor` is fixed at `1.0`. A HiDPI seat would lay the page out at the wrong size;
  untested, and this machine is at scale 1.
- Software OSR only: every frame is a bitmap copied through memory (`accelerated_osr` untouched).
- The window still asks for the X11 backend by default, which existed only because a Wayland client
  cannot host another client's surface (D153). With CEF that reason is gone, so the default should
  go back to Wayland — its own change, its own capture.
- Nothing draws the page's own `loading` word or an `on_render_process_terminated` notice (plan
  step 5).

**Measured, on the owner's Voron 2.4.** `tools/nl-cockpit start --features cef`, `cmd device`,
`cmd "page info"` → `page 1856x907 at 1856x907, url http://HOST/, now http://HOST/` — the page laid
out at the panel's own size. `cmd "page click 27 178"` → `now http://HOST/console`: a press through
CEF's event API, Mainsail's router moved to the console. `hyprctl clients` while it ran listed
`nextlayer-rust` and no window owned by it — the page is pixels in this window, which is exactly what
D153 said the X11 child surface could not be. Two captures of the same screen differ by **19.65 dB**
(`ffmpeg -filter_complex psnr`; identical frames answer `inf`), i.e. the panel really repainted.
Captures: `/tmp/screenshot-2026-12-09_cef-console-2.png`, `/tmp/cef-device2.png`.

## D159 — The engine is chosen by what the machine has, and Wayland is measured before it is chosen

Two questions came out of D158: a build without the CEF feature silently keeps the WebKit bridge,
and the window still asks for X11 for a reason that no longer exists. The first was decided; the
second was measured, and the measurement said no.

**What changed.**

- **The engine follows the machine, not a flag.** `tools/nl-run` and `tools/nl-cockpit start` add
  `--features cef` when `CEF_PATH` names a directory that exists, so `next-layer-rust` and every
  capture get Chromium on a machine with the distribution and the WebKit bridge on one without.
  `--bridge` forces the bridge anyway. The gate is untouched: it still builds and tests without the
  feature, so CI and a clone need no CEF.
- **The application says which engine it got**, one line at startup:
  `nextlayer: page engine chromium (CEF, drawn into this window)`. The two look identical until
  something is missing, and a capture that does not say which one it is, is a capture nobody can
  compare.
- **The frame path lost a copy.** `PageFrame::into_rgba` takes the frame and swaps the channels in
  the buffer Chromium painted into; `frame_since` hands the frame over instead of cloning it, so the
  consuming caller is the only holder. Measured effect on the numbers below: **none** — the copy was
  never the cost. Kept because it is strictly less work, not because it was the fix.

**The Wayland measurement, which is why the default did not move.** Same page (Mainsail's dashboard,
1856x907), same paint rate, same window, X11 versus Wayland, `/proc/<pid>/stat` over 10 s:

| | paints | CPU |
| --- | --- | --- |
| X11 (`GPUI_X11_SCALE_FACTOR=1`) | 8.9 fps | **9.8 % of one core** |
| Wayland (native, `xwayland False`) | 9.0 fps | **38.6 % of one core** |
| X11, Device screen closed | — | 0.6 % |
| Wayland, Device screen closed | — | 0.4 % |

So the 29-point difference appears only while a 6.7 MB frame is being replaced eight times a second:
it is the cost of presenting a constantly changing image on GPUI's Wayland path, not of Wayland, and
not of the page. X11 stays the default until that is understood; `--wayland` remains available and
now prints the number beside its flag. The old reason for X11 (hosting another client's surface,
D153) is gone — a page rendered into our own buffer needs no surface — so this is a performance
choice, recorded as one, and it is the only thing standing between the application and a native
Wayland window.

**What is slow, in the owner's words, and what it is.** Mainsail in the Device tab paints **7-13
frames a second**, and that is Chromium rasterising a 1856x907 page in software (CEF's windowless
renderer, `accelerated_osr` untested). Our plumbing is not the bottleneck: a click reaches the page
and the page's router answers in **82-200 ms** on the console and file pages, and **~2 s** when the
click leaves Mainsail's dashboard, which is a 2-second DOM teardown inside CEF. The fix for the rate
is accelerated OSR — Chromium compositing on the GPU and handing us a shared texture — which D155
deferred for want of a measurement. This is that measurement.

**What still differs.** Unchanged from D158: popups unpainted, `device_scale_factor` fixed at 1,
`Printer's page` a second view, software OSR only, the page's own `loading` word and the
`on_render_process_terminated` notice not drawn.

## D160 — Accelerated OSR: it works on Linux, it cannot be drawn here, and it was not the win

The last step of D159 named **accelerated OSR** as the one thing that would change the Device screen's
rate, on the strength of "7-13 frames a second". That number was measured again, from the other side,
and it means something else than it looked: **it is the page's own update rate, not the rasteriser's
ceiling.** The work below was done to settle that, and it stops before importing anything, because
the frames cannot be drawn by this application — and because they would not have helped.

**CEF on Linux does hand over GPU frames, and its own header is wrong about it.** `internal/cef_types_linux.h`
still says `shared_texture_enabled` is "only supported on Windows (D3D11)". Measured: it is not.

    $ ./target/debug/nextlayer-cef-page --url <page> --size 1856x907 --seconds 10 \
          --accelerated --ozone-platform=x11
    nextlayer-cef-page: accelerated 141 frame(s), first: 1 plane(s)
        [fd 140 stride 7680 offset 0], modifier 0x100000000000001,
        format CEF_COLOR_TYPE_BGRA_8888, 1856x907

A single-plane DMA-BUF, BGRA, at the panel's size, from a **i915 X_TILED** modifier
(`0x0100000000000001`, matching the CometLake-U this runs on) and a 7680-byte stride — 1856 × 4 rounded
up to the tiling alignment, which is what confirms the buffer is real.

**Two traps found on the way, both silent:**

- `shared_texture_enabled = 1` **without** `--ozone-platform=x11` delivers *nothing*: `on_paint` is
  suppressed because CEF believes it is in shared-texture mode, and `on_accelerated_paint` never
  fires, because CEF's default ozone platform inside a Wayland session is Wayland and that path
  cannot produce the buffer. The page is simply blank, with no error anywhere. Measured: 0 frames of
  either kind, 8 s, on a page that paints instantly in software.
- The `shared_texture_enabled` field moved from `Settings` to `WindowInfo` in this CEF version. The
  old spelling does not compile, which is the good news; the bad news is that setting it on the
  window is what silently kills the software path.

**It cannot be drawn here.** Importing that buffer needs `VK_EXT_image_drm_format_modifier` on the
Vulkan device (the buffer is a DRM-modifier-tiled image, not a linear one). Facts checked in the
vendored sources, not assumed:

- wgpu-hal 29 enables `VK_EXT_external_memory_dma_buf` unconditionally, but **not**
  `VK_EXT_image_drm_format_modifier`; `wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF` exists only in
  **wgpu-types 30**.
- GPUI-CE 0.3.0 pins **wgpu 29.0.3**, and wgpu 29's `create_texture_from_hal` takes no initial-state
  argument, so the ownership/layout dance the CEF crate performs for wgpu 30 has nowhere to land.
- The `cef` crate's own `osr_texture_import` is written against wgpu 30 — the right code, one major
  version past what the window is drawn with.

So the blocking need is upstream and is named as such: **GPUI-CE would have to move to wgpu 30 (or
expose extra Vulkan device extensions) before an accelerated frame can reach the screen.** That is a
request, not a workaround to invent here.

**And the measurement that settles the premise.** Same page, same size, same 10 seconds:

| path | frames | rate |
| --- | --- | --- |
| accelerated (`--ozone-platform=x11`) | 141 | 14.1 fps |
| software | 158 | 15.8 fps |

Accelerated is *not faster* on this page: both are delivering what Mainsail repaints. Mainsail's
dashboard changes about a dozen times a second when it is idle, and Chromium's software OSR is nowhere
near its limit at this size — measured through the application, five seconds of continuous scrolling
moved the page from **12.5 fps idle to 28.0 fps**, i.e. software compositing at 1856x907 sustains
~30 fps when the content asks for it. What the owner feels as slow is therefore Mainsail's own cost
(a dashboard navigation tears down and rebuilds the view in ~2 s; ordinary pages answer a press in
82-450 ms, measured in D159), not the frame path this project owns.

**What was kept.** `PageSurface::open_with(url, size, accelerated)` and the probe's `--accelerated`
verb, which record how many GPU frames arrived and the shape of the first one — the two commands above
reproduce every number in this entry. The Device screen keeps asking for pixels: with shared textures
requested and no importer, the page disappears, and a blank tab is worse than a slow one.

**What this changes in the plan.** The rate is not the lever, so the ordering in `docs/CEF-PLAN.md`
changed: popups, the page's own status, DPI and the duplicate `Printer's page` come first, and
accelerated OSR waits for a wgpu 30 in GPUI-CE with its measurement already written down.

## D161 — A popup is a second surface, and the page is what says where it goes

A `<select>` in the printer's page was invisible in the Device tab: CEF paints a popup into its own
surface, and this application dropped every paint that was not the view. It is now drawn, at the
position the page gives, and a press inside it reaches the list.

**What says what.** Three CEF calls, each with one job, and none of them needing to know anything
about the page's layout:

- `on_popup_show(browser, show)` — the list opened or closed.
- `on_popup_size(browser, rect)` — where it is, in **view coordinates**. That is the same space every
  click is sent in, which is why the screen can place it with no conversion at all.
- `on_paint(type = POPUP, …)` — its own picture, at its own size, which is not the page's size.

So the engine keeps two surfaces instead of one: `PageState` grew `popup`/`popup_rect`/`popup_visible`
with the same take-once contract as the page (`popup_since`), and `PageSurface` grew `popup()` and
`take_popup()`. A popup frame is only handed out while `popup_visible` is true — a closed list must
not leave its pixels on the screen — and closing it clears the picture in the screen.

**What the screen does.** `Shell::page_popup` holds the picture and its rectangle; the Device screen
draws it as one absolutely positioned image inside the page's own container, after the page image so
it sits on top, and inside `overflow_hidden` so it cannot spill out of the tab.

**Checked by its effect, not by its presence.** `tools/page-popup-check` serves
`fixtures/pages/select.html` — a `<select>` whose `onchange` sets `location.hash` — and drives
it through the window's control channel, so the check lives in the repository rather than in a
session. The run below is that tool's own output:

    page go http://127.0.0.1:18089/popup/select.html
    page click 160 100   →  ... now http://…/select.html, popup 320x95 at 20,119
    page click 160 190   →  ... now http://…/select.html#gamma, no popup

The second press is *inside the popup*, and the page's own hash changed to `gamma`: the popup took the
click. And it is drawn: the difference between a capture with the list open and one with it closed is
a **322x138** region whose mean colour goes from 97/97/97 (page) to 224/201/184 (list) — 322 px wide
against the 320 px CEF reported, at screen (42, 218), which is the page's origin plus the reported
(20, 119) offset. Captures: `/tmp/screenshot-2026-12-10_popup-open.png` and `…-popup-chosen.png`.

**What still differs.** The popup has no shadow and no rounded corners of its own (Chromium draws
both *inside* the surface, so this is only true of the rectangle we place). A popup that extends past
the page's edge is clipped by the tab rather than shown over the window, which matches Qt's own OSR
behaviour but is worth knowing. Everything else in `docs/CEF-PLAN.md`'s next step is unchanged.

## D162 — The page says what it is doing: loading, failed, or dead

Qt's Device tab has three sentences the Rust one did not, and using them turned up two bugs in
the load state that had been there since the page first worked.

**The "loading" word was watching the wrong thing.** Qt's `root.loading` is set by the *page*
(`DeviceWebView.qml:24-27`: `LoadStartedStatus`, cleared on load end). This application was
setting its word from the Moonraker refresh — a different event entirely, which is why it could
say "loading" while the page was idle and nothing while a page was fetching. `Shell::page_loading`
now comes from `PageSurface::status().loading` on every tick, and the Moonraker flag stays
internal to the refresh.

**A failed load now replaces the page, as Qt does.** `DeviceView.qml:245-293` hides the web view
and centres a panel in the same rectangle: the `cloud_off` mark, "<address> did not answer", the
engine's reason, and **Try again**, which presses the *page*, not the printer. `page_failure_panel`
in `device.rs` mirrors it, used both when a page is up and when it never painted at all, and
`Shell::retry_page` reloads.

**A dead render process gets Qt's sentence.** `DeviceView.qml:240` writes "the device page stopped
(status N, code M)" into the status line, keeping the page's last picture. That is now
`PageStatus::terminated` (fed by a `wrap_request_handler!` and `on_render_process_terminated`), and
`Shell::page_stopped` puts the sentence where the printer's sentence was.

**The two bugs the trace found.** `NEXTLAYER_PAGE_TRACE=1` prints every load callback, and the
trace of a refused connection read:

    loading_state_change 1 / load_error ERR_CONNECTION_REFUSED / load_end http 0 / loading_state_change 0

- `begin_load` used to clear the error. Chromium fires `on_loading_state_change` again around a
  failed load and again as its own error page commits, so the reason was wiped before the screen
  could show it — measured: forty seconds of "loading" and never a word about the failure.
  Clearing moved to `begin_navigation` (a caller asking for an address) and to a load that ends
  with a real status.
- `end_load` cleared the error unconditionally. A failed navigation *ends* with `http 0` —
  Chromium's error page committing — so the sentence was wiped a second time. It is now kept when
  the load already reported a failure, and cleared when it ended with an HTTP status (`> 0`) or
  had no failure to report (a `file://` page, which has no status either).

Both are covered by tests that read as the trace does:
`an_error_describes_the_page_until_a_new_address_is_asked_for`, `a_successful_load_clears_the_error`,
`a_terminated_page_says_so_until_a_reload`.

**Checked in the window**, one command per state and `page info` as the witness:

| what | `page info` |
| --- | --- |
| a page that answers after 4 s | `loading`, then `loaded` |
| nothing listening on 45871 | `error "ERR_CONNECTION_REFUSED (http://127.0.0.1:45871/)"` |
| Try again / a new address | `loaded` |
| `chrome://crash` | `the device page stopped (status 2, code 139)` |
| Mainsail | `loaded` |

Captures: `/tmp/screenshot-2026-12-10_loading.png`, `…-page-failed.png`, `…-page-stopped.png`.
The state is text and the panel is pixels: the failure capture's page area is flat and its centre
holds a saturated control (4457 saturated pixels against 1279 on the live page), i.e. the panel is
drawn and the page is not.

**What still differs from Qt.** After the render process dies, Chromium's surface comes back blank
and this application draws that blank (white) rectangle, where Qt keeps the page's last frame.
Nothing is lost that a reload would not fetch, but it is a visible difference and is recorded as
one.

## D163 — A dead page keeps its last picture

D162 recorded a wart it did not fix: after the render process died, Chromium's surface came back
blank and the tab drew that blank rectangle — a white 1856x907 field — where Qt keeps the page's
last frame. Measured before the fix: the page area's mean colour went from 35.8/35.1/36.1 to
**249.7/249.1/248.9** the moment the renderer died.

**The rule, and where it lives.** In the engine, not the screen: a caller that already holds a
frame keeps drawing it, so nothing that arrives after the process died may replace it.

- `PageState::terminate` now drops the pending frame and the popup (`popup_visible` false — a list
  cannot outlive the page that opened it);
- `PageState::put_frame` ignores paints while `terminated` is set, because a dead renderer is still
  asked to paint and answers with background;
- `begin_navigation` clears `terminated`, so frames flow again the moment a person asks for the
  page once more. That is the only way out, which is correct: the picture is stale by definition.

A screen that never had a frame still shows nothing, and the sentence says why.

**Checked in the window.** Mainsail, then `page go chrome://crash`: the status line reads
`the device page stopped (status 2, code 139)` **and the page area's mean stays 35.8/35.1/36.1** —
the last good frame, not the blank one. A new address returns `loaded` and paints again (245 frames
at the crash, 363 after). Captures: `/tmp/screenshot-2026-12-10_page-stopped.png`,
`/tmp/crash-before.png`, `/tmp/crash-revived.png`.

The unit test says the same in the engine's own vocabulary:
`a_dead_render_process_does_not_replace_the_last_picture` — a blank paint after `terminate` is not
handed out, the page's list is gone, and a reload's frames are.

## D164 — Mainsail has no native `<select>`, and `page eval` is how that was settled

The last open question from D161 was whether a `<select>` in *Mainsail's own settings* draws and
takes a press. It cannot be answered by looking, because Mainsail's settings are a dialog reached
through toolbar icons with no accessible names, and clicking at guesses is how a check becomes a
story. So the page was asked, and the answer is that the question had no subject.

**`page eval`.** `CefFrame::execute_java_script` has no completion callback, and a
`CefMessageRouter` needs handlers installed in the render process — plumbing far larger than the
question. The page's own `location.hash` is the return channel it already has: `page eval`
splices an expression into a small script, stringifies the result into the hash, and `page info`
prints it as `now`.

    page eval "document.title"                          -> now http://…/#95%25%20Printing…
    page eval "document.querySelectorAll('select').length"

**It must splice, not `eval`.** The first version wrapped the expression in `eval(...)` and
silently did nothing: Mainsail ships a Content-Security-Policy without `unsafe-eval`. The
expression is now spliced in as the value of `v` and a throw lands in the hash as `error: …`,
so a broken expression says so instead of leaving a stale address.

**What the page said** (the owner's Voron, Mainsail), native `<select>` elements per page:

| page | `<select>` | Vuetify selects | overlays |
| --- | --- | --- | --- |
| `/` | 0 | 0 | 29 |
| `/console` | 0 | 0 | 5 |
| `/files` | 0 | 1 | 56 |
| `/history` | 0 | 1 | 16 |
| `/heightmap` | 0 | 0 | 4 |
| `/config` | 0 | 0 | 2 |
| the fixture | **1** | 0 | 0 |

So there is no native select in Mainsail to open, and there never was one that failed to appear:
its dropdowns are Vue components painted into the page, which is why they worked all along. What
D161 fixed is the other mechanism — the separate popup surface CEF paints for a *native* control,
and for Chromium's own UI (autofill, a date picker). `fixtures/pages/select.html` stays the test
for it because it is the only place this project can produce one on demand.

**What this changes.** Nothing in the code, and one item fewer in the plan: "a select in
Mainsail's own settings" is struck out as a question that assumed a page it does not have. The
check that replaced it is `page eval`, which also answers what a page is laid out as — `document.
querySelectorAll('button,a')` with their rectangles is how the toolbar was counted above, with no
picture read and no click guessed.

## D165 — The page is laid out in CSS pixels, and the scale factor is the window's

`screen_info` answered `device_scale_factor = 1.0` by hand, with a comment saying a HiDPI seat
would lay the page out at the wrong size. It is now the window's own scale, and getting there
turned up the trap that made the first attempt do nothing at all.

**CEF's contract, from its own header.** `GetViewRect` is "the view rectangle in **screen DIP**
coordinates", and `GetScreenInfo` separately carries the device scale factor. So the view rect is
*CSS* pixels, and the factor says how many device pixels each one is worth. The panel is measured
in device pixels, so:

    view rect = panel / scale        (CSS pixels — what the page lays itself out in)
    painted   = panel                (device pixels — what the screen has to draw)

The first attempt sent the *device* width as the view rect and only changed the factor, which
asked Chromium for a 3712-wide buffer the panel cannot show; it kept the layout at 1856 CSS
pixels and reported `devicePixelRatio` 1. Measured. The rule is now one tested function,
`nextlayer_page::layout_size((u32, u32), f32) -> (u32, u32)` — rounding, a minimum of one pixel,
and a nonsensical factor falling back to 1 rather than to zero.

**Where the number comes from.** The window's scale is measured by the same canvas closure that
measures the page's bounds (`window.scale_factor()`), stored in `Shell::page_scale`, and applied by
the page ticker whenever it changes — so moving the window to another monitor re-lays the page out
without a reload. `notify_screen_info_changed()` plus `was_resized()` is what makes Chromium ask
again; without them the answer never changes.

**Checked by forcing the factor**, because this seat is 1x: `NEXTLAYER_PAGE_SCALE` overrides the
measured scale (a test hook on the application side, not the engine's — the engine's
`PageSurface::set_scale` has no environment in it).

| | frame | CSS width | `devicePixelRatio` |
| --- | --- | --- | --- |
| scale 1 | 1856x907 | 1856 | 1 |
| scale 2 | 1856x907 | **928** | **1** |

The page fits the panel either way and lays out half as many CSS pixels at 2x — the numbers agree
with the contract. `page info` now prints `(scale N.NN)` so a capture says which it was.
Captures: `/tmp/scale-1.png`, `/tmp/scale-2.png`.

**What is not established.** `devicePixelRatio` still answers 1 at scale 2, so a page that picks
images by density will pick its 1x ones on a 2x seat — Chromium takes the factor for the surface
size but does not pass it on to the page's own JS here. Whether the raster is genuinely 2x detail
or a 1x raster stretched is also unproven: the antialiased-pixel share moves from 3.6 % to 4.3 %
between the two captures, which is neither the ~7 % a crisp 2x render would predict nor the ~14 %
an upscale would. Both are recorded as open rather than claimed.

**Qt note.** QtWebEngine inherits the scale from the QML window, so Qt never had this gap; the
difference was this application's hardcoded 1.0, not a difference in approach.

## D166 — The page has a zoom, and the scale was never the problem

The complaint was "scale seems too big, it must be exactly like Orca's device tab". Three things
were true, and only one of them was a bug in this application.

**The page was not zoomed.** Measured against a browser showing the same page in a window of the
same size: Mainsail's navigation ends at x≈235 in this application and x≈244 in Chromium — the
page's own density, 1:1, in both. `page info` agrees: `page 1856x907 at 1856x907 (scale 1.00)`.
The seat is 1x (Hyprland reports `scale 1`, no Qt scaling in the environment), so 1:1 is also what
Qt's own DeviceView would give.

**What was missing is the knob.** Orca's device tab is a `wxWebView` and exposes
`SetZoomFactor`; Qt's DeviceView is a `WebEngineView` with `zoomFactor`; this application had no
zoom at all, so a page that reads too large had no answer short of a code change. There is one now:

- `Control` (or `Command`) + wheel zooms the page — the gesture every browser and webview has —
  in 1.1 steps, clamped to 0.25-4.0;
- `page zoom 0.8` on the control socket for a script or a check;
- the value is stored in `printer.json` beside the address (`page_zoom`) and applied when the page
  opens, so it survives a restart. It is a property of the person's eyes and this panel, not of
  the page.

**Chromium's zoom level is a logarithm in base 1.2**, not base 2 — one step is 20 %, which is why
browser zoom goes 100, 120, 144. Passing `log2(factor)` produced 0.94 for a requested 0.8 and 0.83
for 0.5, silently: measured `innerWidth` 1968 and 2227 where 2320 and 3712 were asked for. With the
right base, `page zoom 0.8` gives `innerWidth` 2320 and `page zoom 1.25` gives 1485, as it should.

**A measurement bug of my own, found while checking this.** The helper that read answers out of
the page's `location.hash` returned a *stale* hash when one was already there, so a question asked
twice could answer with the first answer. It now stamps every answer with a nonce and waits for the
hash to change. Re-checked with the fixed helper, the numbers D164 and D165 reported are unchanged:
`innerWidth` 928 at scale 2, and **0** native selects on every Mainsail page against **1** on the
fixture.

**What is not established.** No capture of Orca's own device tab was obtained — its tab bar did not
answer scripted clicks and its window kept being captured behind another — so the zoom value that
matches it is the owner's to set, not one this record can claim. Once it is set, `printer.json`
holds it and the question is answered for good.

## D167 — The wheel was backwards, a notch was 300 px, and the page's scale was measured, not guessed

Three complaints, one of them mine:

**The wheel was backwards.** GPUI's X11 backend sends `ScrollDelta::Lines` with **three lines per
notch, negative for a notch down** (`gpui_ce_linux`'s `SCROLL_LINES = 3.0`, and `old - new` for the
delta). This application negated it before sending, so a notch down asked Chromium to scroll *up*.
At the top of a page that is a no-op, which is why it also felt like the page would not move.
Measured: `page scroll -3` moved `window.scrollY` from 0 to 120, and `page scroll 3` back to 0.

**A notch was 300 px.** The engine multiplied lines by 100 — a number this project invented — so
one notch jumped 300 px. A line is worth 40 px (a text line), so a three-line notch is 120, which
is what Chromium itself scrolls. `PIXELS_PER_LINE` is now a named constant with a test, and a
Wayland touchpad's pixel deltas are divided by the same 40 instead of by a second invented 20.

**The scale was never the page's fault, and is now proven so.** Against Chromium showing the same
page in a window of the same size, Mainsail's navigation ends at x≈235 here and x≈244 there — the
page's own density, 1:1. A device tab that draws the same page *smaller* is zooming out on purpose.
So `DEFAULT_PAGE_ZOOM = 1.0` — the page's own size — and the value is a decision, not a guess: the
knob exists (`page zoom 0.8`, stored in `printer.json`), Chromium's zoom level is a logarithm in base
1.2 rather than 2, and `page info` now prints it (`(scale 1.00, zoom 1.00)`).

**Three bugs found while making the zoom honest**, all of which had silently disabled it:

- `zoom_level()` answers 0 in this build whatever is set, so a readback said "not zoomed" while the
  page laid out 2320 CSS pixels. The surface now remembers the zoom it asked for;
- `(f32::NAN - x).abs() > EPSILON` is *false*, so a NaN "already applied" marker meant the first zoom
  was never sent;
- a zoom sent before the first navigation is accepted and ignored, so the value is re-applied while
  it does not hold.

**One space for points.** `page click` takes the page's **CSS** pixels — the space
`getBoundingClientRect` and `elementFromPoint` answer in — and CEF's mouse events are in the *frame's*
pixels, which is CSS × zoom. Measured with `elementFromPoint`: a frame point of 160 reads CSS 128 at
zoom 0.8. The engine converts, the screen converts the popup's rectangle for drawing, and no caller
multiplies by a zoom it cannot see. `fixtures/pages/select.html` now pins its select to CSS
(20, 80) 320×40 — a flow layout moved it when the viewport changed, which made the check press the
wrong place the moment the zoom was not 1.

**Known and recorded, not hidden:** at zoom ≠ 1 `tools/page-popup-check` opens the list but a press
*inside the open list* does not reach it. At zoom 1 it passes end to end. The default is 1.0, so this
is a limitation of a path nobody is using, and it is the first thing to fix if a zoom is ever chosen.

## D168 — The pin moves to HFW `3a39f07`, where fill rows are joined and the seam has one anchor

**What changed under the app.** Two engine defects the first printed Benchy exposed, both measured on
the model rather than on a fixture:

- HFW `DECISION-37`: a solid fill row used to be its own stroke, so every row boundary was a travel
  under the 1.5 mm retraction threshold — 7 022 such hops on the Benchy against 2 805 for OrcaSlicer.
  `hfw_toolpath::connect_open_fills` joins consecutive open fill rows whose ends meet within 1.5 line
  widths, in the *plan* stage so the reported volume still describes the file. Travel 27 948 ->
  24 170 mm, crossings 1 196 -> 929, unretracted hops 7 022 -> 4 017.
- HFW `DECISION-36` (already in the pin this replaces): a layer is ordered by island, each island
  printed to completion in rank order.
- HFW `seam = aligned` now puts every loop of an object at the vertex nearest one anchor measured over
  the whole stack. The hull seam used to alternate between 172.9 and 178.5 mm on the Benchy; over
  layers 42-53 it now sits between 174.4 and 175.5 mm.

**Cost, kept and named.** At 100 % density the deposit over the model moves from 0.9929 to 1.0028 on a
cube, +0.28 % at worst across five fixtures, because a join lays one bead in a corner the two rows
already cover. At 15 % on the Benchy it costs nothing: 4 043 mm of filament against 4 055.

**The pin moves `3480362 -> 3a39f07` and no application source changes**: five `rev =` lines and
`Cargo.lock`. `cargo check --workspace --lib --bins` is green on the new pin. The workspace gate could
not be run in the same session: an untracked working file, `crates/nextlayer-page/examples/
warm-up-time.rs`, does not compile (`cannot find crate cef`), so `cargo check --all-targets` stops on
an example this pin has nothing to do with. Run `tools/nl-build gate` after that file is finished or
removed.

**Reverses** by moving the five `rev =` lines back to `3480362` and `cargo update -p hfw-engine`.

## D169 — "It froze": the Device tab repaints the window once a second

Reported: `nextlayer-rust` in a terminal, then the window would not take a click — "froze or
something". Nothing is hung. Measured on the running window, with the control socket as the probe:

| what | a command costs |
| --- | --- |
| Device tab closed (Model) | **16-32 ms** |
| Device tab open, page painting | **700-1000 ms** |
| Device tab open, static page | **23-33 ms** |

So the window answers, at about one frame a second, and every press lands in a queue behind that
frame. A person calls that frozen, and they are right. The cost is per **new page image**: a static
page is fast, Mainsail painting 25 times a second is not, and the price does not fall when the
ticker slows down (measured at 250 ms a tick: still ~600 ms a command), which points at the image
path rather than at the rate.

**What this commit fixes, and what it does not.** Fixed: a regression of mine — the page ticker
read and parsed `printer.json` *every tick* to find the zoom, so thirty file reads a second ran on
the window's thread; `Config::load` is now cached against the file's modification time. Also fixed:
a `NAN` "already applied" marker made the first zoom never apply, because `(NAN - x).abs() >`
`EPSILON` is false.

Added, because a freeze must leave evidence: the page ticker logs when it was not allowed to run
for more than 250 ms (`shell trace: the window's thread was held for ...`), and the control loop
logs any command that takes more than 120 ms on the window's thread. The numbers above are what
those two lines produced.

**The fix, and what it measures now.** The page no longer goes through GPUI-CE's atlas: the Device
screen owns one `wgpu::Texture`, writes each frame into it with `queue.write_texture` and draws it with
`gpui::surface(SurfaceSource::Texture)`. Two more things came out of the hunt: the page was being
*resized* on every wobble of the panel measurement (430 and 475 px alternating), which set off a CEF
relayout that produced the next measurement — a loop; a size now has to hold still for 200 ms and
differ by more than 8 px. And the per-tick `printer.json` read is gone (see above).

Measured with a page that repaints every animation frame (`fixtures/pages/animated.html`, 60 fps),
window **in front**, `state` through the control socket:

| | before | after |
| --- | --- | --- |
| idle page | 700-1000 ms | **1 ms** |
| 60 fps page | 700-1000 ms | **88-100 ms** |

**A measurement trap worth recording.** Every timing above 700 ms was taken with the window on a
workspace that was not visible: `tools/nl-cockpit start` puts it on workspace 10 and leaves the desktop
on 1, so GPUI was presenting to a window nobody could see and each frame stalled there. The same run
on a visible window is the 88-100 ms above. Any future measurement of this screen has to say whether
the window was in front.

The printer's own Mainsail, the same way (window in front, panel 1856x493, the page at **11.5 fps** by
its own counter in `page info`): a `state` command answers in a **median of 53 ms**, worst 98 ms,
over ten commands. That is the figure that matters: it is three frames of a page that repaints eleven
times a second, and a person pressing a tab notices nothing.

Two more things were settled in the same session, both by measurement rather than by reading code:

- Presses are **exact**. `fixtures/pages/press.html` writes the coordinates it received into its own
  title; `page click 100 200` makes it say `100,200`, at (400,300) and (40,40) too. An apparent
  48-pixel offset against Mainsail was my own selector matching a duplicate link in a hidden drawer,
  not the conversion.
- `tools/nl-cockpit` was manufacturing the stall it was used to measure: `start` launches on a
  workspace of its own and leaves the desktop where it was, so every `cmd` timing was taken against a
  window the compositor was not showing. `cmd` and `state` now raise that workspace first (no
  capture sleep — that is `shot`'s job), which is also what a person measuring by hand is looking at.

Still open: 53 ms median during an 11.5 fps page is three frames of lag, where an idle page answers in
1 ms; the remaining cost is uploading and compositing a 6.7 MB image at animation rate.

**A regression in the same change, and what it looked like.** The screen whose page is drawn from a
texture stopped setting `page_frame`, and the printer's own panel was still drawn on the condition
`"no page frame"` — so a page showed the page *and* the panel: the page was squeezed to 493 of the 907
pixel height, and the panel, drawn over it, took the presses. In the owner's words: "the device tab is
now showing 2 different things" and "I still cant click on anything in Mainsail". One condition now
decides it — a picture exists when either path has produced one — and the page is back to 1856x907 with
a **real mouse press** moving Mainsail from `/` to `/console` (`tools/nl-cockpit click`, which drives
ydotool; the press path itself was verified exact against `fixtures/pages/press.html`).

A note on measuring that, because it fooled me twice: `page eval` returns its answer through the
page's own hash, so reading the hash *before* asking again shows the previous answer. Pressing, then
reading without re-evaluating, reports the coordinates of the *last* press and looks like a press that
did nothing.

**Also seen, and not a bug in this application:** a launch with another window on the same
workspace opens half-tiled at 948 px, and the Device tab is then squeezed; and a launch with
`CEF_PATH` unset builds without the CEF feature and runs the WebKit bridge instead (the fish
config exports `CEF_PATH`, so that is only a hazard for a shell that does not).

## D170 — The pin moves to HFW `28e967f`, where the shell band is sub-bead and the rate cap ramps

**What changed under the app.** Three engine changes, all measured in HFW:

- HFW `DECISION-38`: the vertical-shell band is laid while it is still narrower than one bead.
  `band_for` floored the band to whole beads, so a boundary receding less than a bead over the skin
  window earned no ring at all — nine layers of a sphere, every layer where the recession never
  reached 0.4 mm. The threshold was measured, not guessed: cones whose slope makes the band exact, read
  back from OrcaSlicer's own "Internal solid infill" ring (`scripts/band-sweep.py`), put the last
  dropped band at 0.77 of the line width. Sphere skin 716.1 -> 787.0 mm3 (-8.5 -> +0.6 % of
  OrcaSlicer), total 4830.1 -> 4897.4 (-1.0 -> +0.4 %). Only the curved models move: sphere +67.3,
  torus +34.1, the Benchy +27.9 mm3 at 15 %; every other fixture is unchanged to 0.1 mm3. At 100 %
  density nothing moves, because the band lies inside solid fill there.
- HFW `DECISION-39`: the volumetric-rate slope cap is solved on the move being written and ramped,
  instead of once per bead path against its widest section. Two ledger rows went `partial` ->
  `applied` (312 -> 314 of 374). Default output is unchanged — the cap is 0 in every shipped profile.
- The crossing counter no longer counts a wipe as a travel crossing a printed perimeter, nor a move
  that begins on the segment it has not crossed (HFW `BUGS.md`, "The crossing count counted wipes").
  A profile with `wipe` on read 2 208 crossings against 931 for the same slice without it; it now
  reads 1 240 against 933, the remainder being wipes that leave the nozzle 0.13 mm off a curved bead.

**What the app sees.** Nothing in the API moves: this pin adds no field and removes none. Two things
the app should notice:

- A slice's deposit on a curved model is now 0.4-1.4 % higher at low density. The `STATE` slice
  figures in this repository are labelled with an older engine rev (`e488ff5`) and are not restated
  here; they must be re-measured before they are quoted again.
- The preview's move plan gains nothing structurally, but a profile that sets either slope now emits
  `F` words inside a bead, so the per-move speeds in the plan vary where they used to be constant.

**The pin moves `3a39f07 -> 28e967f` and no application source changes**: five `rev =` lines and
`Cargo.lock`. `tools/nl-build gate` is green on the new pin: fmt, clippy, **505 tests run, 505
passed, 17 skipped**, and the doc tests after them.

**Reverses** by moving the five `rev =` lines back to `3a39f07` and `cargo update -p hfw-engine`.


## D171 — `Printer's page` is a list of front ends, and no second window exists

Qt's Device tab has a third button that re-points its embedded web view. This application had
turned it into "open the printer's page in a Chromium window of its own", which was never what the
panel was for: the page is already in the tab (D158), and the owner's first sight of the button was
a Chromium new-tab window and an empty Device panel.

**What it does now.** The button is `Printer's page ▾`: a list of the front ends the printer can serve,
each row showing the address it will use, with a tick on the one being shown. Choosing a row
**navigates the page already in the tab**, stores the choice in `printer.json` as `page_path`, and
touches no window. The list is data — `nextlayer_hfw`-free, one constant in `printer.rs` —
because "which front ends a printer runs" is a property of the printer, not of this application.

    const FRONT_ENDS: [(&str, &str); 2] = [("Mainsail", "/"), ("Layer", "/layer/")];

**Measured.** Fresh launch on a workspace of its own, Device open: `page 1856x907 … 26.6 fps, loaded`
with **zero** chromium processes. Opening the list and pressing its second row stored
`"page_path": "/layer/"` and moved the page to `http://10.0.0.22/layer/`; pressing the first stored
`"/"` and moved it back; a restart came up on the stored one. (A first pass stored `/layer/` and
built `http://10.0.0.22/layer//` — the slash either way is now trimmed, and the test above reads the
address back.)

**Layer is not a page, and the Qt application never had one.** The owner remembered Layer working
in the Qt app, so the reference was read: `DeviceView.qml`'s empty-state row offers exactly two
chips, `Mainsail` and `Fluid` (`root.normalized(host)` and `root.normalized(host + "/?_fl=fluid")`), and
`grep -ri layer src/qt` finds only slicing vocabulary — layers, layer height, a layer-marker menu —
never a front end. `~/dev/layer` is a **Quickshell/QML desktop application** (its README badges:
Quickshell 0.3.1, Qt 6 QML, eight views) with no HTTP server in it, so there is no page for a printer
to serve. The printer agrees: `/ `, `/layer/ `, `/fluidd/ `, `/mainsail/ ` and `/?_fl=fluid`
are byte-identical (same md5) — Mainsail's router claims every path, on port 80; no other port answers.

So the list is **Qt's two**, `Mainsail` and `Fluid`, and a test pins the addresses they build —
`http://10.0.0.22/` and `http://10.0.0.22/?_fl=fluid` (the query keeps the slash in front of it, not
after it).

**The scale question, measured.** Qt's `DeviceWebView.qml` is 32 lines: a `WebEngineView` with no
`zoomFactor`, so the reference draws the printer's page at **1.0**. Ours does too, and the number
that proves it is the page's own: at zoom 1.0 `page eval window.innerWidth` answers **1856** in a
1856-pixel panel (at 0.9 it answers 2062 = 1856/0.9), and Mainsail lays out at `16px`. Orca is not
comparable and the screenshot shows why: its Device tab is **native Qt widgets** — Printers, Dashboard,
Console, Toolhead, Temperatures — with no web page anywhere, and its nav labels measure an **11-pixel**
cap height in a live capture, against Mainsail's 16-pixel text. Matching *that* means zooming the page
to about 0.875 (14/16), which is a decision for the owner and not a bug: it would make this panel
differ from both Chromium at the same width and the Qt reference.

**What the empty panel actually was.** The owner's broken run had the page area blank and the
printer's panel under it. That is what the screen draws when the page has no picture, and the page
had none because a **second instance** — left running by this session — held CEF's user-data directory,
so the engine never started. With no other instance: the tab loads Mainsail by itself, 26.6 fps.
Left as it is, the failure is silent: the screen should say the profile is in use rather than draw an
empty box, and that is named as the next piece of work.
**The zoom is 1.0, decided.** The owner, after seeing both: "1.0 is good". The page keeps laying out
one CSS pixel per device pixel, which is what Qt's `WebEngineView` and Chromium at the same width do.

**Any page can be shown, which is how Layer got into the Qt application.** Qt's Device tab is a
browser: `DeviceView.connect(text)` runs the typed text through `normalized()`, stores the whole
address in `PrinterLink.deviceUrl`, and gives it to the web view. Nothing in the reference is
Layer-specific, and nothing here is either — so a Layer (or a camera, or a local server) that has an
address can be shown in this tab by typing that address and pressing Connect. What was missing was
that this panel **dropped the path**: a typed `10.0.0.22/layer/` became the host alone. It now keeps
it, as Qt does, with the host and port stored separately for the API — which is the one place this
is *better* than the reference: Qt's `bare.lastIndexOf(":")` leaves `10.0.0.22/layer` as the host, so
its API calls go to a host that does not exist. Measured through the control channel:

| typed | the page loads |
| --- | --- |
| `127.0.0.1:18093` | `http://127.0.0.1:18093/` |
| `10.0.0.22/layer/` | `http://10.0.0.22/layer/` |
| `10.0.0.22` | `http://10.0.0.22/` |

A chosen front end does not follow the person to another printer: connecting to a new host starts at
its root unless the typed address carries a path. And the reference's one papercut is mirrored
on purpose: `normalized()` appends a slash, so a typed *file* address gains one.

## D172 — One button, two front ends, no status row, and a window nobody is looking at

Four things the owner found by using the window, and one measurement that explains a log he pasted.

**The button was one control pretending to be two.** `Printer's page` and its chevron were a label and
an icon inside a wrapper with **no size of its own**; the wrapper held the press handler, so its press
region was laid out by its children while the button's own box sat somewhere else — the owner's
"it opens upload file" is a press landing on a control behind it. It is now one control: the label and
the arrow in the same 38-pixel box, on the same border, the arrow inside the hit area, and the border
lights when the list is open. Verified with a calibrated press: `tools/nl-cockpit click 1830 84` hits
the button (one trace line), and the list is drawn at rows 108-192 under it.

**The list is the owner's two, not Qt's.** Qt offered `Mainsail` and `Fluid`; he has never used Fluid,
and asked for `Mainsail` and `Layer`. `Fluid` is gone. `Layer` points at a path stored as
`page_layer_path` (default `/layer/`), so the day the real address turns up it is one config line, not
a rebuild. It is still true that `10.0.0.22/layer/` answers with Mainsail: the printer serves one front
end, and no other port answers.

**The status row is gone.** A green dot, the printer's sentence and a `loading` word sat over a page
that already says all three in its own words. Qt's Device tab has no such row. The panel below still
carries the state for a screen with no page to show, and `is_failure` went with the row (its own test
too). The page is 31 pixels taller for it: 1856x938 where it was 1856x907.

**The terminal is quiet, and the stall it used to print has a cause.** The `shell trace:` lines
(one a second, "the window's thread was held for ~1 s") are now behind `NEXTLAYER_TRACE=1`. They were
telling the truth, though:

| where the window was | stalls |
| --- | --- |
| in front, Device open, Mainsail painting | **0 in 12 s** |
| behind another window, same page | **13 in 14 s** |

GPUI's `Window::is_visible()` documents exactly this case, so the ticker now asks it and does not
upload a page frame for a window nobody can see — and it did not help, because the compositor does not
tell an **X11** client it is occluded, so the answer stays true. What is measured instead is the cost:
a gap far longer than the 40 ms tick means the last frame was expensive, so the next eight ticks are
skipped (`"backstop by measurement"`). That took it from 13 stalls in 14 s to 11 in 14: it does not fix
the present itself, it stops asking so often. The honest statement is that a hidden window still costs
about a second per present; it is recorded as open rather than solved.

**Also measured, and worth keeping:** `tools/nl-cockpit click X Y` is calibrated for this seat's
ydotool absolute space (it reported "clicked 1839,97 (screen)" for a window-relative 1830,84); raw
`ydotool mousemove --absolute` is not, and lands elsewhere. A press that "does nothing" was the tool,
not the button — again.
## D173 — Layer cannot be a page, and what "show Layer" can honestly mean

The owner asked how Layer could be put into the Device tab the way Mainsail is, believing it once
worked inside the Qt application. It was investigated all the way down, and the answer is that Layer
is **not a page**: it is a desktop application, and nothing on the printer serves it.

**Layer is a Quickshell/QML application.** `~/dev/layer/README.md`'s own badges are "Quickshell 0.3.1,
Qt 6 QML, 8 views"; `launch.sh` is one line, `exec quickshell -n -p "$REPO"`; `install.sh` writes
per-user config and nothing else. There is no HTTP server anywhere in the tree — the only `.js` files
are unit tests of QML parsing (`test-parse.js`, `settings-logic.js`).

**Quickshell cannot be rendered offscreen.** `quickshell --help` offers `-p`, `-c`, `-n`, `-d`,
logging and a QML debugger; there is no screenshot, no offscreen surface, no pixel export. CEF can be
embedded in this window because it hands over a buffer of pixels (D155–D169); Quickshell hands over a
Wayland layer surface, which this application has already measured it cannot host (D153).

**The printer serves exactly one front end.** Moonraker's own update manager
(`/machine/update/status`) lists `mainsail` with `configured_type: web` and `klipper`, and no Layer.
Every path on port 80 returns byte-identical Mainsail (`/`, `/layer/`, `/fluidd/`, `/mainsail/`,
`/?_fl=fluid`), and no other port answers. So `10.0.0.22/layer/` cannot be Layer today.

**The Qt reference has nothing Layer-specific.** `DeviceWebView.qml` is a `WebEngineView` fed by
`DeviceView.connect(text)`; `grep -ri layer src/qt` finds only slicing vocabulary. What the owner
remembered was a **served** page loaded from an address — or Layer running as its own desktop shell
alongside. Nothing in the reference embeds a QML application.

**So the list has two kinds of row, and says which is which.**

    pub enum FrontEnd {
        Page { label: &'static str, path: String },
        App  { label: &'static str, command: String, installed: bool },
    }

`Mainsail` is a **Page** (navigates the tab). `Layer` is an **App**: the row starts it, and
`command_on_path` decides whether it can — a row whose program is missing is disabled and says
`not installed: <command>` rather than looking live. The command is config (`layer_command`, `layer`
on PATH by default; this machine uses `/home/cwebb/dev/layer/launch.sh`), because a machine path may
not be written into a public repository. Pressing it while Layer already runs says so: the launcher
passes `quickshell -n`, so the child exits at once, and the child is watched for 700 ms — a child that
has gone is reported as already running rather than as opened.

**What would make Layer a row like Mainsail:** something serving it — a web build on the printer, or
any host — and then it is a **Page** row with that path. The address field already shows any address
whole (D171), so no code is needed for it; only an address that exists.
## D174 — The preview carries the file's own printing values, and a test ties them to the file

HR-5 closed with HFW `4e6534e`: every planned move carries the speed, flow, fan duty and nozzle
temperature it is printed at, and every layer the seconds it takes. The preview did not use them —
`ToolpathMove` had no such field, and `LegendValue::ALL` is three of Qt's thirteen entries — so this
is the first step of putting ten more view types in the legend header.

**Carried, not recomputed.** `toolpath_from_moves` reads HFW's `Gcode::moves`, and each `PlannedMove`
already holds those four numbers: they are what the writer *writes*, so a legend colour and an `F` word
in the file cannot disagree. `ToolpathMove` gains `speed_mm_s`, `flow_mm3_s`, `fan_percent`,
`temperature_c` and `ToolpathLayer` gains `seconds`, filled straight from the plan — no second
calculation of a speed from a profile, which is how a preview starts disagreeing with its own G-code.

**What the test proves** (`the_preview_carries_the_printing_values_the_file_writes`, in `slice.rs`): it
slices the checked-in cube with the demo bundle, writes the G-code, reads the *file's own* words (`F`
divided by 60 is the speed in mm/s, `M106 S` scaled by 255/100 is the fan duty, `M104 S`/`M109 S` are
the nozzle targets), converts the plan into the toolpath the preview draws, and asserts:

- one preview move per planned move, and every extruding move has a positive speed and flow;
- every speed the preview carries is a feed the file writes, and every temperature a temperature the
  file sets — the check that would catch a unit slip (mm/min against mm/s) or a second calculation;
- a non-extruding move deposits nothing (`flow == 0`);
- the layer times sum to the file's own estimate within 5 %.

**The other converter says so.** `toolpath_from_job_with_skirt` builds geometry from the engine's `Job`,
which has no printing values at all; its moves get zeros with a comment saying zero means "not known
here". A silent zero is the one thing that would let a band palette colour everything the same and look
plausible, so the two paths are not allowed to be confused: `toolpath_from_moves` is what the
application slices through (`slice_document`).

**Next, in this ladder:** Speed, Fan speed, Temperature and Flow as bands (palette + legend rows +
`legend-view <id>`), then Actual speed and Actual flow — which need post-limit numbers the plan does not
compute, so they are an HR-6 rather than a row that shows a planned value under a name that says
"actual" — then Tool and Filament, which are 0 for every move in a single-extruder engine.
## D175 — Four more view types: speed, fan, temperature and flow are bands now

Qt's legend header is a picker of thirteen view types. This application offered three — `Feature
type`, `Height`, `Line width` — because the plan carried no printing value; HR-5 closed that and D174
carried the writer's numbers into the preview. The four that follow directly from those numbers are
now rows: **Speed**, **Fan speed**, **Temperature**, **Flow**.

Seven of thirteen, in Qt's order, which is the order `LegendValue::ALL` holds:

    feature, height, width, speed, fan, temperature, flow

Each is a range view, so the machinery that already existed for height and line width does the work:
the extremes are the plan's own values, the bands are libvgcode's rule (one value, one row; two
values, two; otherwise one per palette colour), and a bead wears its band's colour. What is new is
which number each view reads, and what a row prints —

| view | the number | a row reads |
| --- | --- | --- |
| Speed | `speed_mm_s` (an `F` word ÷ 60) | `30.0 mm/s` |
| Fan speed | `fan_percent` (an `M106` duty) | `100 %` |
| Temperature | `temperature_c` (an `M104` target) | `210 °C` |
| Flow | `flow_mm3_s` (the file's own `E` volume) | `7.25 mm³/s` |

**Precision is a decision, not a format string.** `100.00 %` and `210.00 °C` read as measurements to
four significant figures that the machine never had, so `LegendValue::decimals` gives a flow cents, a
speed one decimal, and a fan duty or a temperature none. The units are printed, which the Qt legend
does not do in range mode — its header has a `%` column for the *role* list instead. That is a
difference kept on purpose: a band labelled `100` means nothing without knowing of what.

**What proves it.** Three tests, one per layer of the thing:

- `every_range_view_reads_its_own_number_from_the_bead` (core) — each view reads its own field, `ALL`
  is Qt's order, and every id round-trips through `from_id`;
- `a_speed_view_makes_bands_out_of_the_writers_numbers` (render) — two speeds make two rows and each
  bead wears its band's colour, not a role colour;
- `every_range_view_prints_its_own_unit_and_precision` (app) — the row strings are exactly
  `30.0 mm/s`, `0 %`, `210 °C`, `3.50 mm³/s`, and the feature view has no band rows at all.

And a capture: the same sliced Benchy in five views, with the viewport palette measured to differ
between them (feature/speed/fan/temperature/flow are five different sets of colours, not one palette
under five labels).

**What is left of Qt's thirteen** is written down rather than faked: `Actual speed` and `Actual flow`
need post-limit numbers — the plan records what the file *asks* for, not what the machine reaches
after acceleration — so they are **HR-6**; `Layer time` and `Layer time (log)` have their number
(`ToolpathLayer::seconds`) but not yet their two colour scales; `Tool` and `Filament` are 0 for every
move in a single-extruder engine.
## D176 — Layer time and Layer time (log): 9 of 13, and two corrections D175 needed

`ToolpathLayer::seconds` has been in the plan since D174, so the last two views the engine can answer
needed no new number — only a scale. Both are rows now, in Qt's order:

    feature, height, width, speed, fan, temperature, flow, time, time-log

**A layer time is the layer's number, not the bead's.** Every move in one layer shares the layer's
seconds, which is why a slow bottom layer is one band and a fast top layer another; the view reads
`ToolpathLayer::seconds` through the bead's `layer`, and a bead on a layer the plan does not have has
no value rather than a made-up zero.

**Two things D175 got wrong, corrected here.** D175 is not rewritten (a decision that changes gets a
new entry), so this is the entry that supersedes those two lines:

- **Precision.** D175 trimmed band values to fit the number (`100 %`, `210 °C`, `30.0 mm/s`). The
  reference does not trim: `GcodeView::Impl::rangeLegend` builds every row as
  `arg(value, 0, 'f', 2)`, so Qt prints `100.00 %` and `210.00 °C`. `LegendValue::decimals` now returns
  2 for every view. Mirroring the reference wins over my preference for fewer digits — that is the
  project's rule, and I had broken it in a small way for a reason the rule does not admit.
- **Travels keep their own colour.** `FdmViewer::vertex_color` paints a travel, wipe, retract or seam
  with the move-kind colour in **every** range view *except* `Speed`, where a move's own feedrate is
  the number being shown. `BandScale::color_of` did not know this, so a shown travel took the band's
  colour in Height, Width, Fan, Temperature, Flow and both time views. It is `kind_color(bead.kind)`
  now in those six, and still the band colour in Speed.

**The log view is a real second scale, not a relabelling.** libvgcode's `ColorRange::color_at` takes
`ln(value / min) / ln(max / min)` and its `values()` steps geometrically:
`exp(ln(min) + i * ln(max / min) / (n - 1))`. Both are implemented as such, with the reference's own
degenerate case — a minimum of zero has no logarithm, and the value sits at the foot of the ramp
rather than dividing by zero. On a Benchy whose layers run from a slow first layer to a fast last,
the linear view stacks every layer in the lower third of the ramp and the log view uses all eleven
colours; the two captures' viewports measure as 463 against 461 distinct colours with different sets,
so it is visibly a different picture and not the same one under a new name.

**Proved by**: `the_two_layer_time_views_read_the_layers_own_seconds` (core: same number, `is_log`
only for the log view, no value for a layer that does not exist),
`the_layer_time_log_view_spreads_the_layers_over_the_whole_ramp` (render: 50 s of a 10-250 s range
sits at 40/240 linearly and 0.5 logarithmically, the eleven rows multiply by one constant ratio, and a
zero minimum stays at the foot), `a_travel_keeps_its_own_colour_in_every_range_view_but_speed` (the
reference's guard, six views plus Speed), and the app test whose row strings are now `30.00 mm/s`,
`0.00 %`, `210.00 °C`, `3.50 mm³/s`, `4.00 s`.

**What is left of Qt's thirteen** is three entries: `Actual speed` and `Actual flow` (**HR-6** — the
plan holds what the file asks for, not what the machine reaches after acceleration), and
`Tool`/`Filament`, which are 0 for every move in a single-extruder engine. Every view type this
engine can answer is now offered.

## D177 — A preset can be saved into, renamed and deleted, and only one this application wrote

The preset lifecycle had Save-as and a per-scope editor; what it lacked was the three verbs Qt puts
beside them. `PresetEditorDialog.qml` has `Save` (`visible: root.currentIsUser`), `Rename` and
`Delete` (with a second, confirming press), and this has the same three, on the same gate.

**The gate is a file's directory, not a flag.** A preset is *ours* when its file sits in the
directory this application writes into (`nextlayer-rust/` inside the store, or
`NEXTLAYER_PRESET_WRITE_DIR`), which is `library::is_own`. So a preset copied into that directory by
hand is editable, and one that ships with the store never is, whatever the panel remembers. Save,
Rename and Delete each refuse a preset that is not ours with a sentence that says so, and the
dialog's three buttons do nothing at all in that state — Qt disables them, and a press whose only
outcome is a refusal is worse than a press that does nothing.

**What each one does to the files**:

| verb | the file |
| --- | --- |
| Save | rewrites the preset's own file in place, keeping its name and its `from:` line |
| Rename | writes the file under the new name, then removes the old one — and only then |
| Delete | removes the file, after a second press |

Rename's order matters: removing first would lose the preset if the write failed. A taken name is
refused rather than replaced, and `Preset` gained a `based_on` field so a rewrite cannot quietly
detach a preset from the one it was copied from — that line is the only record of where its numbers
came from.

**In the panel**, each verb also fixes up what the panel is showing, because a list that disagrees
with the disk is how a person slices with a preset that no longer exists: Save folds the scope's
changes into the preset and clears them, Rename re-selects the new name, and Delete clears the
changes made on top of the deleted preset and falls back to the first name the library still
offers.

**Proved by** `a_preset_this_application_wrote_can_be_rewritten_renamed_and_removed` (the three
verbs on a real directory, plus all three refusal messages, plus "a refused rename removed the file
it was renaming"), `save_rename_and_delete_touch_only_this_application_s_own_presets` and
`a_preset_that_ships_with_the_store_cannot_be_rewritten_or_removed` (through the panel: the gate
reports false, all three verbs fail, and the shipped file is unchanged on disk).

**And by a measurement, because a button is a picture**: `preset-editor-close` was added so a capture
can show the window with and without the dialog (opening it changes 900 x 680 pixels of the frame —
the card's own size), and the three buttons' glyphs were measured in two captures of the same dialog:

| button | shipped preset | own preset |
| --- | --- | --- |
| Save as preset | 199 | 199 |
| Save | 198 | **226** |
| Rename | 198 | **226** |
| Delete | 198 | **226** |
| Close | 226 | 226 |

(peak luminance of the button's glyph pixels, `/tmp/dlg-shipped.png` against `/tmp/dlg-ours.png`; the
shipped state is the dim one). The two controls that are always available do not move, so the
difference is the gate and not the theme.

**Not done, and listed rather than hidden**: Qt's `Share…`, `Import…` and `Compare…` are not here,
and neither is the per-printer creation Qt's `Add printer` does. They are the next three rows of the
same dialog, not a different feature.

## D178 — Every gear opens that scope's preset window, and the window has the categories Qt's has

**The defect the owner reported**: the Process row's gear did nothing, while the Printer and Filament
ones visibly did something. The cause was one line of routing. A gear emitted
`PanelEvent::EditScope("Print"|"Printer"|"Filament")`, the shell answered it by re-pointing the
**docked** settings page, and `SettingsPage::show_location` forces `Print` whenever the page is not
in compact mode — the docked page is process-only by design. So the Process gear asked the docked
page to show what it was already showing: for the other two scopes the column switched (visible, if
not what the reference does) and for Process there was no change at all.

**What the reference does**, read rather than guessed:

- `SettingsPanel.qml` carries three preset rows and three gears, and each one calls
  `openPresetEditor(...)` — `:371` printer, `:410` process, `:459` filament. The Process row's gear
  is not special, and the docked panel itself stays process-only (the file says so at the top: *"a
  filament and a machine are edited in their own window, because they are their own presets"*).
- `PresetEditorDialog.qml` is one window for all three scopes, chosen by `root.tab`. Its body is a
  category strip (`presetPages`, `:697`), a search box (`searchBox`, `:719`) and a `SettingsTree`
  (`:751`) — the scope's own categories, not a fourth copy of the sidebar.
- NextLayer Qt is a fork of the OrcaSlicer framework, and that is where the shape comes from: each
  slicer tab (Printer, Filament, Process) owns a preset combo box and a gear that opens the settings
  dialog for that tab's configuration bundle. The vendored tree here has Orca's widget GUI trimmed
  (`src/slic3r/GUI` carries dialogs but no `Tab.cpp`), so the citation for the geometry is Qt's own
  QML, which mirrors it — stated rather than pretended.

**What changed, in two parts:**

1. `PanelEvent::EditScope` now resolves the scope to a `PresetKind` and calls
   `open_preset_editor(kind)`: the dialog, for all three. A scope that is not a preset kind still
   falls back to the old behaviour (show the location), because `Engine` rows are not a preset.
2. The dialog now draws the **category row** — `top_row`, which was previously skipped in compact
   mode. That is Qt's `presetPages` + `searchBox`: the scope's categories, the change count, the
   revert glyph and the search field, over the scope's rows. Without it, 219 process settings were
   one undifferentiated scroll, which is exactly what the dialog exists to avoid.

**Proved by** `every_preset_gear_opens_that_scope_s_preset_window`: for each of the three scopes it
emits the gear event, draws, and asserts both that a preset window is open and that it is showing
**that** scope's location — the Process case is the one that used to fail.

**And photographed, twice:**

- opening the preset window changes a 900 x 680 px rectangle of the frame for **each** of the three
  scopes (`(758, 217) - (1658, 897)`), which is the card's own size, so all three really draw one;
- adding the category row changes the dialog's inside from `(23, 70)` down within the card, pushing
  the rows down by the strip's height — `/tmp/process-dialog.png` against the capture before it.

**Still differing from Qt's window, listed rather than hidden**: the name field is replaced by Rename
(D177) rather than always present; `Share…`, `Import…`, `Compare…` and `Add printer` are not built;
the per-tool filament row for a multi-tool machine is not drawn (this engine slices with one
filament); the resize grip is not there.

## D179 — A saved file carries the plate's picture, in OrcaSlicer's own blocks

The last piece of the send-to-printer flow: a sliced file had no thumbnail, so the printer's own
front end drew an empty card where the print should be. Stage 12d is closed.

**The format was measured, not remembered.** `~/downloads/3DBenchy_PLA_39m45s.gcode` is a file
OrcaSlicer 2.5.3 wrote, so it is the oracle a consumer has been written against. It holds two
blocks, 48x48 then 300x300, and each one is:

    ; THUMBNAIL_BLOCK_START
    <blank>
    ;
    ; thumbnail begin 300x300 19068
    ; <base64, 78 characters a line, prefixed '; '>
    ; ==   (the padding ends its own line)
    ; thumbnail end
    ; THUMBNAIL_BLOCK_END
    <blank>

and the number on the `begin` line is the payload's length, which is what the test checks against
the payload itself. Its 300x300 image is **RGBA with a transparent background** (corner pixel
`(0,0,0,0)`), the part in the slicer's teal (`(20,88,82)` to `(36,155,144)`), and the Benchy filling
a **183 x 198 px** box of the square. Those three numbers are why the renderer looks the way it
does: a light-grey background and a sphere-fitted camera were both wrong, and both were caught by
measuring rather than by taste.

**The renderer is a software rasteriser**, in `crates/nextlayer-render/src/thumbnail.rs`.

- It runs in a save path, which has no window, no surface and no reason to own a GPU context; the
  viewport's renderer draws into a texture somebody else owns. A z-buffered triangle fill is
  deterministic, testable with no GPU, and fast: the Benchy's 225 706 triangles fill 300x300 in
  milliseconds.
- The camera is the reference's isometric angle; the fit is a **projected-box fit** (the part's
  longer side at 0.66 of the square), because a bounding sphere left the Benchy at 13 % coverage
  against the reference's 22 %. Our coverage now measures **22.6 %**, Orca's 22.2 %.

**Comments only, and the tests prove it.** `insert` puts the blocks after the prologue's comments
and before the first command; `strip` is its inverse. Two tests hold that: the renderer's, on
fixture text, and the panel's, on a real slice - `strip(saved) == result.gcode`, so the file on
disk is still the file HFW's verifier accepted, plus comments. The panel test also decodes both
blocks out of the written file, checks their declared lengths, their PNG dimensions, and that each
has a plate in it.

**Done end to end, by the application rather than by the example:**
`cargo run -p nextlayer-desktop --features cef -- --slice --save-gcode /tmp/thumb-demo.gcode
--open ~/downloads/3DBenchy.stl` wrote a 2 684 588-byte file whose blocks declare 1588 and 23 424
base64 characters, decode to 48x48 and 300x300 PNGs, and cover 22.4 % and 22.6 % of their frames
(`/tmp/from-file-300.png`).

**Not done**: the thumbnail is the plate's models, not the sliced toolpath, and it does not carry
the filament's colour (this engine slices one filament and has no per-plate colour to read). Orca
draws the toolpath in some of its sizes; matching that is a second picture, not this one.

## D180 — Pause, Resume and Cancel, so a print can be run from the window that sent it

The Device screen could show a printer's job and send a file to it, but could not touch the job -
pause, resume and cancel were Mainsail's buttons, in the page beside the panel. This closes the last
of the four items that section of STATE listed.

**The verbs are Moonraker's own**, which are the ones Klipper exposes and the ones Mainsail presses:

| control | request | the machine does |
| --- | --- | --- |
| Pause | `POST /printer/print/pause` | Klipper's `PAUSE`, where it stands |
| Resume | `POST /printer/print/resume` | carries on from there |
| Cancel | `POST /printer/print/cancel` | abandons the job, keeps the part |

so a press here and a press in the page ask the printer the same thing. A printer that refuses -
Klipper answers `{"error": {"message": "Not printing"}}` - is quoted in its own words, because
"Not printing" tells a person what is wrong and "failed" does not.

**What the panel does with them:**

- **Pause** is drawn while the job is `printing`, **Resume** while it is `paused`, and each one only
  then: a button whose only answer is a refusal is worse than no button (the rule D177 already
  follows for preset deletes).
- **Cancel** asks twice, because it throws the job away and nothing here can take that back; the
  second press is red, which is Qt's own idiom for the same thing.
- The press runs on the **background executor**, like the five-second refresh: a printer that stops
  answering mid-request must not stop the window. One press at a time - a second Pause while the
  first is in flight would be two PAUSE calls and two sentences about one job.
- After the answer the screen **refreshes**, because a press changes the job and the numbers above it
  are stale by definition.

**The control channel gained the three verbs** - `device pause`, `device resume`, `device cancel` -
which is how the press was proved without a pointer.

**Proved three ways:**

- `a_press_asks_the_printer_to_pause_resume_or_cancel`: each verb over a real socket against a stub
  Moonraker, asserting the request line (`POST /printer/print/pause` and the other two) and the JSON
  content type.
- `a_printer_that_refuses_a_press_is_believed_in_its_own_words`: the stub answers Klipper's refusal
  and the error is that sentence; with nothing configured no socket is opened at all.
- Driven through a running window against the stub: `device pause`, `device resume`, `device cancel`
  answered `ok paused`, `ok resumed`, `ok cancelled`, and the stub's own log holds exactly
  `["/printer/print/pause", "/printer/print/resume", "/printer/print/cancel"]`.

**And photographed**, because a button is a picture: two captures of the same screen against two
stubs, one `printing` and one `paused` - the control row changes (`/tmp/ctrl-row-printing.png`,
`/tmp/ctrl-row-paused.png`), so the buttons follow the printer rather than being drawn once.

**Not here**: no `Emergency stop` (Klipper's `M112`, which cuts power to the heaters and is not a
button to put beside Pause), no job queue, no start-from-the-list, and no second set of controls while
the printer's page is on screen - Mainsail's own buttons stay the ones in the page.

## D181 — The rail is Qt's tool groups, and nothing else

The owner looked at the viewport and saw **two trash cans**: one in the rail down the left of the
view, one in the object drawer's footer row beside it. He was right, and the count was worse than
two — drop, duplicate, delete, centre, arrange, auto-orient and fit were each drawn in two or three
places at once, because each was added where it was convenient rather than where Qt puts it.

**Qt's rail is its tool table and only its tool table** (`main.qml:399-427`, grouped at
`main.qml:432-458`): move, rotate, scale, face | cut, measure | text, fuzzy | support, seam,
colour | layers, calibrate — fourteen entries, thirteen of them `ready`. Everything else the owner
was seeing twice lives somewhere else in the reference, and this application already has each of
those places:

| control | Qt's home | ours |
| --- | --- | --- |
| drop, duplicate, delete, centre | object drawer footer row (`ObjectListPanel.qml:110-141`) | the same row, already drawn |
| arrange, auto-orient | the strip's action buttons (`ViewportToolbar.qml:207-222`, `main.qml:225-227`) | the same buttons, already drawn |
| fit | camera card (`Viewport.qml:1440-1449`) | `view-fit`, already drawn |
| preview | the header's mode tabs | the header, already there |
| bed (drop every object) | the drawer's `Drop`, per selection | the drawer |

So the rail now draws **four buttons** — the four transforms this application has built — and the
duplicates are gone. The ids the rail no longer owns left `WINDOW_TIPS` and the tooltip test with
them; `hover rail-move…rail-face` is what the control channel documents now.

**What this is not**: a roadmap of the nine missing tools. Qt's `cut`, `measure`, `text`, `support`,
`seam`, `colour`, `fuzzy`, `layers` and `calibrate` are not drawn as dead buttons — the rule from
D100 stands — they are listed as missing in `STATE.md` with what each needs from the engine.

## D182 — The legend's Time column, its Options fold, and a toast that goes away

Three differences from the reference's preview, all shown by putting the two frames side by side
(`QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt … --preview … --smoke --shot`
against `tools/nl-cockpit shot`):

1. **The legend was missing Qt's Time column.** The reference prints `Line type | Time | % | Usage`
   with the time column 66 px wide (`PreviewLegend.qml:320-390`); this legend printed three columns
   because the engine carried no per-move time. **D179 changed that** — every planned move now
   carries the speed the writer emits — so the column is `length ÷ speed`, summed per line type.
   Copied from the plan, never recomputed from a feed-rate guess: the legend and the file's `F`
   words cannot disagree.
2. **The Options rows were inline.** D147 put travel, wipe, the retractions and the seam straight
   into the list under Feature type; the reference keeps them behind an `Options` header with a
   chevron, shut to begin with (`PreviewLegend.qml`, `optionsOpen: false`). The fold is back, and
   `legend-options open|shut` drives it so a look can be reproduced.
3. **The bottom-left sentence never went away.** Qt's toast is `setStatus(text)` plus a
   `Timer { interval: 6000 }` that clears it (`main.qml:711`, `main.qml:1035`). Ours was written
   straight into `notice` by fifty call sites and cleared by none, so "opened 3DBenchy.stl" sat in
   the corner for the life of the window — the thing the owner said "does not need to be there".
   The writes now go through `Shell::say(text, cx)`, which starts a six-second timer carrying a
   **serial**: an older message's clock finds a different serial and leaves the newer message
   alone, which is what Qt's single restarted timer gets for free.

**Proved:**

- `a_line_types_time_is_the_plans_own_speeds_and_sums_to_the_toolpaths_time` — twelve 10 mm beads
  at 50 mm/s are 2.4 s in the row and 2.4 s in the layer table; the two views of one file agree.
- `the_legends_options_fold_is_a_fold_and_not_a_list_that_is_always_out` — shut at start, open and
  shut by the command.
- `a_sentence_in_the_toast_is_replaced_and_its_old_clock_cannot_clear_the_new_one` — the serial
  moves, so the first clock cannot clear the second message.
- Captures: `/tmp/l2-rail.png` (four tools, no trash), `/tmp/l2-legend-big.png` (Time column
  filled), `/tmp/l2-opts-big.png` (the fold open), `/tmp/l2-bl.png` (the corner, empty twenty
  seconds after loading — the same corner that used to hold "opened 3DBenchy.stl").

**Still different from the reference**, and listed rather than hidden: the legend's view picker is a
text row rather than Qt's `ComboBox` field, and the eleven view types that need printing values the
plan does not carry are still HR-5.

## D183 — The product mark: the owner's artwork, one ink, the theme's colour

The header had a wordmark and no mark. The owner drew one (`~/downloads/nextlayer.png`, 1536x1024,
line art on near-black) and asked for two things: put it in the top-left corner the way Qt's
`Header.qml` puts its own, and have it use his matugen colours.

**The artwork is not the asset.** It is 1.1 MB, it carries its own background, and its ink is a
fixed blue. Qt's equivalent is an SVG mark drawn at `Type.iconStandalone * 2` = 44 px beside a
22 px heading, in the theme's own colours (`Header.qml:49-55`). So:

**`tools/brand`** turns the drawing into a **mask**: it finds the art's bounding box (1031x713 at
260,136), crops to it, scales the long edge to 128 px (four times the drawn size), and writes
alpha = the artwork's own luminance between two measured levels — the background measures 0.01–0.02,
the strokes 0.97–1.0. That is 4 KB instead of 1.1 MB, with no background and no colour of its own.

**`brand.rs`** embeds the mask (`include_bytes!`), decodes it once, and tints it with the palette's
`primary`: every pixel carries the accent's colour and the artwork's alpha. One ink, the way a
logotype is, and which ink is the theme's decision — under `Scheme::Matugen` the accent is the
wallpaper's, so the mark follows the desktop with no regeneration. Tinted images are cached per
accent colour; the cache is a `OnceLock<Mutex<…>>` rather than a GPUI global because the header
draws from `&Context<Self>`, which cannot hand out `&mut App`.

**The lesson this cost**: the first capture drew the mark **blue** where the theme's accent was
peach. `RenderImage` takes its bytes in **BGRA** — GPUI's own test paints `#38BDF8` and expects
`[F8, BD, 38, FF]` — and a buffer written RGBA draws every channel where the next one belongs.
The test now asserts the order: `the_mark_is_one_ink_in_bgra_so_the_accent_is_the_colour_that_draws`.

**Proved by measurement, not by eye**: under Gruvbox the mark's ink is `(213,152,33)` — `0xd79921`,
the scheme's own primary — and under `NextLayer` it is `(253,180,150)`. Two captures,
`/tmp/l5-gruvbox.png` and `/tmp/l5-matugen.png`; the second is the peach default because **this
machine has no `nextlayer-colors.json`**: matugen writes `layer`, `klipshell`, `klip-tui` and
`freecad` palettes, not one for this application, so `Scheme::Matugen` falls back as designed.

**Not done**: no monochrome-mark fallback for a build whose mask is missing (the startup line says
so and the mark is absent rather than wrong), and the window icon and the taskbar entry still use
the platform default.

## D184 — The File menu learns the rest of Qt's entries, and two of them open a card

The owner: *"The file button at the top needs more too as next layer qt has more like preference
ect."* Qt's `fileMenu` has twenty-three rows (`main.qml:2252-2273`); this one had six. The rule
that decides what was added is the one the rail's cleanup used (D181): **a row is added when it
does something**, and the ones that cannot are named in `STATE.md` rather than drawn disabled.

| Qt entry | here | what it does |
| --- | --- | --- |
| New plate | added | the strip's own add-plate, from the menu |
| Home | added | the Home screen |
| Open… | kept | the file dialog |
| Save project… / Export G-code… | kept | Qt's own two names |
| Send to printer… | added | `send_to_printer`, refusing in words when there is nothing to send |
| Printer setup… | added | the machine catalogue |
| Preferences… | **new card** | theme, and the status message's seconds |
| Keyboard shortcuts | kept | `F1` |
| Theme | kept | cycles the seven schemes |
| About NextLayer | **new card** | version, engine pin, page engine, theme, licence, profile |
| Calibration…, Load/Export configuration, Export preset bundle, Save for another slicer | **not drawn** | nothing behind them yet |

**Preferences** is Qt's card with the settings this application actually has: the seven schemes as
a list with a checkmark (Qt's is a combo; a list is what this window can draw honestly today) and
the status message's seconds as five buttons — 2, 4, 6, 8, 12 — which is the toast's own interval
(`main.qml:1035`, default 6). The value is stored in `ui.conf` beside the theme and read by
`Theme::status_seconds`, so `Shell::say` obeys it: the toast got a knob, not a hard-coded 6.

**About** prints only facts the window already knows — `about.rs` reads the HFW `0.8.0 (28e967f)`
pin out of `Cargo.lock`, the page engine out of `cfg!(feature = "cef")`, the profile out of
`debug_assertions` — so the card cannot drift from the build it describes.

**For the captures**, two control verbs were added rather than photographing a pointer that cannot
be placed: `preferences [open|close]`, `about [open|close]`, and `theme [NAME|next]`, which names a
scheme instead of only reporting the current one.

**Proved**: `about.rs`'s two tests (the revision is read from the lock and is seven characters; the
page-engine line matches the feature), captures of both cards, and the mark changing colour with
the scheme (D183). Flakiness found while doing this: the stub Moonraker left unread request bodies
in its socket and closed on them, which a client reports as `Connection reset`/`Broken pipe`
instead of the refusal the test was about — the stub now drains the body and waits for the client
to hang up.

## D185 — The settings panel drags and switches sides, as Qt's does

The owner: *"the left setting panel in nextlayer qt is resizable by dragging the side and you can
switch it from left to right side"*. Qt has both, and both are cheap because the panel is a column
with a width and an anchor rather than a layout mode:

| Qt | here |
| --- | --- |
| `panelWidth: Metrics.settingsWidth` (`main.qml:24`) | `Theme::panel_width()`, default 514, stored as `panel_width` in `ui.conf` |
| `minPanelWidth: 320`, `maxPanelWidth: 680` (`main.qml:25-26`) | `PANEL_MIN_WIDTH` / `PANEL_MAX_WIDTH`, the same two numbers |
| `panelResizeHandle`: a 10 px strip on the inner edge, a 2 px line, accent on hover, `SizeHorCursor` | `Shell::panel_grip`, the same anatomy |
| drag away from the anchored edge grows it; `pressWidth + delta * (panelOnLeft ? 1 : -1)` | `drag_panel_grip`, the same sign rule |
| `onDoubleClicked: panelWidth = Metrics.settingsWidth` | `press_panel_grip` with `click_count >= 2` |
| `panelOnLeft: false`, remembered in `Settings` | `panel_on_left`, remembered, and Qt's own Preferences row for it |
| `Behavior on x { NumberAnimation 180 ms }` | none: a dock side is a state, not a motion here |

**Where the switch lives**: Qt's Preferences has exactly this row — "Settings panel on the left",
with "Off docks it on the right" underneath (`PreferencesDialog.qml`) — so this application's
Preferences card has the same row with the same two sentences. The side also docks live: the row
is built as `sidebar, viewport` or reversed (`flex_row_reverse`), so the viewport keeps the space
between the two columns either way.

**Why a grip and not a split handle**: Qt's is invisible until the pointer is on it, and it costs
the viewport no width because it straddles the boundary. Ours is a 10 px absolutely-placed strip
drawn in a **later layer** than the viewport it covers — the 3D panel fills its column and would
otherwise swallow the presses.

**Proved**: `the_grip_drags_the_panel_it_may_not_shrink_it_and_a_double_click_puts_it_back` — 80 px
right is 80 px wider on the left, the clamps hold at both ends, 60 px *left* is 60 px wider when
docked right, and a double-click returns 514. Captures: `/tmp/p2-left.png`, `/tmp/p2-right.png`.

## D186 — The fonts were already the same; the wordmark was not

The owner asked whether the two applications use the same fonts. **They do**: Qt's `Type.qml` names
`JetBrainsMono Nerd Font Mono` and so does `theme.rs:28`, and the three sizes this application uses
(14 caption, 16 small, 22 heading) are Qt's own three. The polish gap was not the family.

What was different, and is now matched:

- **The wordmark is bold in Qt**, with `letterSpacing: 0.2` (`Header.qml:67-74`); this one drew it
  in the regular weight. It is now `FontWeight::BOLD` at `letter_spacing(0.2)`.
- **The version chip is accent-tinted**, not grey: Qt fills it with the accent at 14 % alpha, its
  border is the accent at 55 % and its text is the accent (`Header.qml:79-101`). Ours was a grey
  outline with muted text.

**What still differs and cannot be fixed from here**: Qt rasterises text through Qt's own stack and
this window through GPUI's (`swash`/`cosmic-text`), so identical text is hinted and gamma-corrected
differently. That is a renderer, not a font, and swapping it is not a settings change.

## D187 — The plate is Qt's plate: unlit, the reference's triad, the printer's own artwork

*"The plate doesn't look the same as nextlayer-qt or orca, look very deeply how they do the print
bed."* What Qt actually draws, read out of `Viewport.qml:850-1010` and `shaders/bedgrid.frag`:

| Qt | this renderer, before | now |
| --- | --- | --- |
| plate and slab **unlit** (`PrincipledMaterial.NoLighting`) | lit, pre-divided by the lighting a face would receive | unlit: the stage's uniform entry carries the no-lighting flag |
| tone `viewportPlate` = canvas stepped 38 % toward black | the same value re-brightened by 1/0.951 | the palette's value, as it stands |
| origin triad: `#Cylinder` shaft + cone head, **24 mm**, head 5 mm, shaft r 0.45 mm, head r 1.5 mm, `#ff4d4d`/`#4dff6a`/`#4d8cff` | three bare **60 mm** lines, no heads | the reference's numbers, as four-sided prisms and pyramids |
| grid: distance field, 10 mm minor at α .55, 50 mm major at α 1.0, one pixel wide at any zoom, fading once a cell is under 2–5 px | line geometry, always drawn | the fade implemented where the grid is built, from the camera's measured mm-per-pixel |
| grid drawn over the bed picture too | dropped when artwork was present | drawn, as Qt draws it |
| bed picture from the printer profile (`voron24_350_bed.png`) | looked for in `~/.local/share/nextlayer-rust/bed/` | the same, and the owner's Voron picture is now in that directory |

**The measurement that decided it**: a lit plate is not one colour. Qt's own comment says so — *"a
shaded bed is not one colour… the reference bed is one flat tone from every angle (measured on its
own capture: 52 to 56 on the top, 52 to 53 on the rim)"* — so the stage is drawn through the
no-lighting path that already existed for the hovered facet.

**Proved**: `the_axes_are_the_references_triad_and_not_three_long_lines` (a vertex at each tip and
a head exactly 1.5 mm wide), `stage_bounds_contain_every_vertex` (framing covers the triad), and
the plate's vertex-count tests updated to count the triad. Captures side by side: Qt's bed and ours
with the same artwork, the same unlit tone and the same triad.

**Still different, and why**:

- Qt's grid is antialiased in a shader; ours is 1-px line geometry, so a diagonal edge is harder.
  The fade is discrete (a spacing is in or out) rather than the shader's smooth ramp.
- Qt loads the printer's **plate mesh** (`voron24_350_plate.stl`, a bevelled solid) when the profile
  has one; this generates a rounded, chamfered slab. The silhouettes are close, not identical.
- The bed picture belongs to the printer and is licensed with the Qt application, so it is **not in
  this repository**: the application reads it from `~/.local/share/nextlayer-rust/bed/` (or
  `$NEXTLAYER_BED_DIR`), which is where it now is on this machine.

## D188 — The plate is the printer's own mesh, and the canvas uses the right roles

The owner, second round: *"the plate does not look good at all nor the same as orca or nextlayer-qt,
the shape doesn't look the same and the sides are still grey."* Two separate faults, both found by
reading the references rather than adjusting numbers:

**1. The shape was generated, not the printer's.** Qt loads the profile's `bed_model` mesh
(`Viewport.qml:850-880`) — for this machine `voron24_350_plate.stl` — and draws it unlit. That mesh
measures x −177.5…177.5, y −187.5…177.5, z −11.75…0: a 355 × 365 mm plate with its own rounded lip,
**2.5 mm proud of the 350 mm printable area on each side**, standing 11.75 mm deep. A generated
slab of exactly the bed size with a 6 mm corner can never match that silhouette, and it did not.

`Scene::push_plate_at` now draws the mesh when the bed directory holds one
(`plate_asset::plate_mesh_path`, an `*.stl` preferring a name containing `plate`), placed at the bed
centre 0.03 mm below the plane, exactly as Qt places its own. Without a mesh it falls back to the
generated slab, which is what a fresh clone sees.

The **bed picture is a separate quad** now, as it is in Qt (`Viewport.qml:925-943`): a
`#Rectangle` at the bed size with 20 µm of `depthBias`, not UVs baked into the plate's top face.
That is what lets a printer's mesh and its picture be swapped independently.

**2. The canvas was built from the wrong roles.** Qt's `viewportBackground` is
`mix(surfaceVariant, outline, 0.25)` (`Colors.qml:94`) — a *surface* mixed with a *border*. This
window mixed `edge` with `edge_strong`: two borders, both light, which produced a canvas **lighter
than the plate standing on it**, the opposite of the reference. That is the grey wash. It is
`mix(surface_low, edge, 0.25)` now.

**And the grey sides themselves**: the rim and wall were `brighten(theme.plate_side(), 0.60)`, a
1/0.6 pre-division left over from when the stage was lit. With the stage unlit (D187) that made the
plate's edges a third brighter than its face. The stage colours are the palette's own values now,
and `brighten` is gone.

**Measured, not eyeballed** (OrcaSlicer on this machine, `/tmp/orca-plate.png`): Orca's plate face
is `(36,36,40)` on a `(1,0,1)` canvas — the plate sits ~35 levels *above* the canvas. Ours was
`(95,88,78)` canvas with a `(60,56,49)` plate: brighter canvas, darker plate, the exact inverse.
After the change the canvas is `(46,45,42)`-ish with the plate above it, matching the ordering both
references share.

**Proved**: `the_stage_is_the_bed_the_document_carries` and the plate-count tests still hold (they
pin the *generated* plate: a test that counts vertices must not depend on which mesh this machine
happens to have). Captures: `/tmp/c2-meshonly.png` (the printer's mesh alone, no picture — the
silhouette Qt has), `/tmp/d1-plate.png` (mesh + picture + canvas).

**Still different**: Orca's textured bed has a noise surface; ours is the flat picture. Orca also
paints a thin contour line around the plate that this renderer does not.

## D189 — A shield under every overlay, so a click never reaches the plate

The owner: *"when I open a popup, click seems to go through the popups and I can still rotate the
plate."* Exactly that: the popups were separate layers with nothing between them and the workspace,
so a press beside the File menu hit the 3D view.

Qt does not have the bug because its overlay *is* the window: `fileMenu` is an `Item` covering
everything with a `MouseArea { anchors.fill: parent; onClicked: root.fileMenuVisible = false }`
(`main.qml:2286-2290`), and every other floating panel is a child of that overlay.

This window now has `Shell::modal_shield`: a full-window element between the workspace and every
overlay, present while anything is floating, that on a press stops propagation and closes the
transient ones (File menu, both split menus, the printer's page menu). A *card* is left up to be
dismissed by its own button or Escape, which is what Qt's cards do.

**Proved**: `a_click_beside_an_open_menu_closes_it_instead_of_turning_the_plate` — with the File
menu open, a press at (900, 700) over the plate closes it and the camera's numbers are unchanged.

## D185 (amended) — The drag shield

Resizing "worked but was very slow and didn't work properly". The grip moves *with* the boundary it
is dragging, so a quick drag slid the pointer off the 10 px strip and the move events stopped — the
panel lagged and then stopped following. While a drag is in flight the whole workspace row now
takes the pointer (`panel-drag-shield`), the same pattern the layer slider uses, so the drag follows
the pointer however fast it moves.

## D190 — The bed picture blends, and the grid is a shader field

Two rendering faults behind "the plate doesn't look right":

**The bed picture was painted opaque.** The Voron `bed.png` is 99.1 % transparent - it is a logo
and a sheet edge on nothing - and it was sampled *by the plate's own lit material*, which returns
alpha 1: every transparent pixel became `(0,0,0)`, so the whole plate rendered black. That is what
"the background is very dark" was. The picture is now its own pass: a quad through the decal
pipeline, which blends, does not write depth, and samples the picture's own texture.

**The grid was line geometry.** A thousand 1-px lines over a 350 mm plate turn into floating moire
the moment the camera moves, because at a grazing angle the lines crowd far faster than their own
width. It is now one fan of triangles with a *distance-field* shader ported from the reference's
`bedgrid.frag`: 10 mm minor at alpha .55, 50 mm major at 1.0, one pixel wide measured with `fwidth`
at every fragment, and a spacing faded out (`smoothstep(2, 5, cell)`) once its cells get small.

**Pass order** is picture, then grid, then chrome - the order Qt composites them in, and the order
that matters because none of the three writes depth.

## D191 — Nothing on the bed is coplanar, and the bias is constant

"Weird artefacts on the bed when rotating" is z-fighting, and there were three sources:

1. **The rim line sat exactly on the plate's top face.** A line and a surface at the same depth is
   resolved per pixel by whichever the rasteriser wrote last, so the plate's outline flickered.
   The rim is now `RIM_LIFT_MM` (20 um) above it.
2. **The picture quad was 10 um above the plate** - below the depth resolution of a perspective
   camera 500 mm away (about 15 um per unit at this near/far). It is at 10 um *and* carries a
   constant depth bias now, the way Qt's `depthBias: -64` lifts its own.
3. **A slope-scaled bias made it worse**: `slope_scale: -1.0` grows with how steeply a triangle is
   seen, so at a grazing angle the quad bled through the plate in dark bands. The bias is constant
   on the picture, grid and line passes, with the reasoning written in the source.

**The grid hangs off the plate no more**: it is drawn as a fan rounded to the plate's own outline,
over the *plate's* footprint (the Voron mesh is 355 x 365 mm round a 350 mm bed), so no lines hang
in the air past a rounded corner and none stop short of the edge.

**Measured**: two frames 0.15 degrees apart, per-pixel temporal standard deviation on a flat plate
patch: mean 0.75, max 7.7 levels. Before, the black quad's z-fight speckled the whole plate.

## D192 — The viewport is OrcaSlicer's colour, and the grid's width is one number per frame

Two faults, both found by looking at a live OrcaSlicer window through a capture the agent can
take itself (`pi-shot`, and the `shot` tool built on it).

**The three tones were measured from the wrong state.** The constants held `(36,36,40)` for the
canvas, `(38,37,41)` for the plate, `(74,73,81)` for the grid - a capture of Orca showing its
*preview* canvas, not its plate canvas. A fresh OrcaSlicer window measures **canvas
`(84,84,90)`, bed `(53,53,59)`, grid `(64,64,72)`**. The relationship matters as much as the
values: Orca's bed is *darker* than its canvas. A plate lighter than its background is what made
this viewport read as a slab on a hole, three attempts running.

**The grid's line width came from `fwidth`.** A derivative is resolved per 2x2 fragment quad and
per triangle; the grid is a fan of triangles over the plate, so the width stepped at every seam
and changed as the camera turned. That is the crawling, shimmering grid - measured as up to 7.7
levels of frame-to-frame change on a flat patch. Both references pass one number per frame
(`bedgrid.frag`'s `pixelSize`), so this does too: `Frame::mm_per_pixel`, from the camera's own
distance and field of view. Measured after: **0.26 mean, 3.6 max** over six frames 0.15 degrees
apart, with the canvas at 0.00.

**Note for the next session**: `Frame` gained a field, so `Globals` in `lib.rs` and in
`grid.wgsl` is now 160 bytes and the layout test says so. A shader that disagrees with the Rust
struct does not fail loudly here - the surface simply stops being drawn, with no error in the
log - so change the two together and photograph the window.

## D193 — The cockpit can shut the settings page

`settings` opened the page and nothing closed it. A session that opened it then photographed a
flat page and read it as a rendering fault, three rounds running. `settings-close` shuts the page
and answers `ok plate shown`.

## D194 — The bed's pictures were nearer than the depth buffer can see, and sampled from one level

Two faults under "the Voron image flickers and gets cut off when rotating", and one under "the
camera still looks bad while turning".

**The picture stood 10 um above the plate.** A 32-bit float depth buffer spends its precision on
the near half of its range: the depth of a fragment at distance `z` is `1 - near/z`, so
neighbouring depths differ by about `z² * 1e-7 / near` millimetres - **0.05 mm at the 687 mm this
view starts from**. Ten micrometres is eight times finer than that, so the plate and the picture
resolved to the same depth and the winner changed per pixel and per camera angle: halves of the
logo vanished and reappeared. The grid was 50 um up, which is the same fault one order of
magnitude out.

Every pass that lies on the plate is now lifted by a per-frame distance computed from the camera
itself (`decal_lift_mm`, `overlay_lift_mm`): six times the depth resolution, floored at 0.2 mm and
capped at 4. That is 0.28 mm at the default distance - a quarter of a pixel of parallax on a flat
decal, and it holds from 200 mm to 2.5 m.

**The picture was sampled from level 0 of a 2048-square texture.** A plate is a few hundred pixels
wide on screen, so the bed picture is minified about ten times, and minification changes with
every camera move: the logo's line art aliased, and the aliasing crawled. The picture now uploads
a full mip chain (**premultiplied before the average**, or every edge gains a dark halo), the
sampler filters between levels, and it is anisotropic by 8 - a print bed is a grazing surface.

**The picture was a rectangle on a rounded plate.** Its corners hung over the canvas past the
plate's own rounded corners, which reads as the artwork being cut off as the camera swings. It is
a fan over the plate's outline now, keeping the bed rectangle for its `uv` so the logo stays where
the printer put it.

**Measured**, 12 frames at 0.1-degree steps with the model on the plate: mean frame-to-frame
change over the window **0.051 levels**; pixels that *alternate* rather than move monotonically
(the shape real flicker has) **769 of 2.0 million, 0.04 %**, and those sit on the silhouette. A
static camera: **0** pixels change at all. The logo's share of the plate holds at 0.0076 / 0.0079 /
0.0081 across 60 degrees of orbit, where before it lost half of itself.

## D195 — The buttons are Qt's `Button.qml`, and the settings panel was never meant to close

**Buttons.** Beside the Qt window, this application's action buttons read as *chips*: filled with
`surfaceContainer`, unbolded, set solid. Qt's `components/Button.qml` is the other way round, and
every part of it is visible at 14 px:

| Qt | this application, before |
| --- | --- |
| plain button is **transparent** with a 1 px `edge` outline | filled `surfaceContainer` |
| label **bold**, `letterSpacing: 0.8` | regular weight, no tracking |
| hover: `hoverFill` (text at 8 %) and `edgeStrong` border | nothing |
| press: `pressedFill` (text at 22 %) and the whole control at 0.96 | nothing |
| primary: accent wash, accent border at 40 % / 80 % hovered, accent ink | a solid accent chip |

All of it is now one function, `controls::action_button`, used by `File` and by the Home / Model /
Preview switch (`Header.qml:200-227` passes `primary: mode === ...` to the same component).
GPUI's refinement has no scale transform, so the press is the 22 % fill alone - noted here rather
than faked by moving neighbours.

**The missing side panel was a command of mine.** D193 added `settings-close` because a capture of
a page was being read as a dead renderer. The "page" was the settings panel itself, which is the
left side of the window: shutting it removes the panel, and every capture that used the command
took a screenshot of a window the owner does not have. The command is withdrawn and the panel is
back on launch; the lesson is in the memory file - a capture of a window with no panel is a
capture of a window that has been told to hide it.

## D196 — Popups move and resize, and the bed is a sheet rather than a swatch

**Popups.** Qt anchors a menu under the control that opened it and centres its cards; there they
stay. The owner's rule is that any popup can be moved and resized, so that is what happens now:
a press anywhere on a popup starts a drag, and a grip in its bottom-right corner resizes it. A
press that does not move is still a click, so the rows keep working.

`floating.rs` holds one offset and one optional size per popup plus the drag in flight; the shell
keeps one of them. While a drag is running a shield over the window takes the moves, because a
menu is a small target and a drag that leaves it has to keep working. Sizes clamp to 180 x 96 ..
900 x 820, and closing every popup puts each one back where it opened rather than where it was
abandoned.

The geometry is testable, which is what the three `floating` tests do: a drag moves by the
pointer's delta, a resize clamps at both ends, and a released drag ignores the pointer.
**What cannot be tested here is the pointer itself** - nothing on this machine can inject one -
so the handlers are wired and the state machine is proved, and the first person to drag a menu
is the owner.

**The bed surface.** OrcaSlicer tiles a picture of its PEI sheet over the plate
(`resources/images/bed_pei.png`, 80 x 80, mean (187,166,131), sigma 32) - the grain is what makes
a bed read as a surface. This draws the same idea as a field: a hash of the plate-millimetre cell
at two scales (0.42 mm and 1.7 mm), taken from world coordinates so it stays put as the camera
turns, and applied to the stage's own entry through a new `surface` flag on `ModelUniform`.
No picture of somebody else's bed goes into this repository.

Measured on the plate, before and after: local standard deviation in a 40 px patch went from
**2.4-2.6 levels to 4.6-12.2**, against Orca's own picture whose grain is 17 % of its mean.

`ModelUniform` grew 128 -> 144 bytes, which the layout test pins; a dynamic offset is padded to
the device's alignment, so the stride is unchanged.

## D197 — The ruler: two clicks, a distance, and a correction about pointer input

Qt's measure tool (`U`, rail group `cut, measure`) is now this application's: arm it, click two
points on the model or on the bed, and the readout card at the viewport's bottom-left prints
`distance N.NN mm`, `dx dy dz` and the angle off vertical (`Viewport.qml:1304-1356`). A press
takes a point on a visible object, or the bed plane `z = 0` inside the plate - measuring across
the plate is how a person checks whether something fits (`Viewport.qml:136-149`). A third press
starts over, and Escape clears the points.

The measurement is drawn as a line between the points with a small cross on each. Qt draws a thin
cylinder and two spheres; at the size these are seen, a line and a cross are the same picture and
cost no geometry.

**A correction to D196.** It said the pointer could not be tested. That was true of the *running*
application, not of the test harness: `TestAppWindow::simulate_mouse_down/move/up` exist and the
shell's slider tests already use them. Both of this turn's features are therefore proven with
simulated pointer input, not merely argued:

- `two_clicks_measure_the_gap_between_them` - two clicks 50 mm apart on the bed measure 50.0 mm,
  the points land within half a millimetre of where they were aimed, the overlay carries the
  segment and both crosses, and a third click restarts;
- `a_menu_can_be_dragged_off_its_button` - a press inside the open File menu starts a popup drag,
  moving 40 x 25 logical pixels moves the menu by exactly that, and the release leaves it there.

Two limits worth naming: the measurement is drawn over the toolpath preview only by Qt (this
draws it in the model view, where measuring a part is the usual reason to reach for it), and the
ruler does not snap to vertices or the grid - Qt's does not either.

## D198 — Cut: a Z plane, HFW's clipper, and one undo step

Qt's `cut` tool is a Z plane through the selection: the rail arms it, the transform card's own
field carries the height (seeded to half the part's height, `main.qml:944`), and applying it leaves
both halves as separate objects (`PlateDocument.cutAtZ`). That is what this now does, on HFW's
clipper rather than a new one.

- `nextlayer_hfw::cut_at_z(mesh, z)` calls `hfw_mesh::Mesh::cut` with a horizontal `CutPlane`:
  Sutherland-Hodgman per triangle, both halves capped, empty halves returned as `None`.
- `Document::replace_with_pieces` turns the cut into **one** `Batch` (delete the part, add the
  pieces at its index), so undo takes the whole thing back in one press; the pieces are selected
  afterwards.
- `Field::CutHeight` is a `Tool::Cut` field, so the card is Qt's card: one row, `Cut height Z`, with
  the same click-to-type and steppers as the transform rows.

Proved by `a_cut_through_the_middle_leaves_two_closed_halves` (a 10 mm cube cut at 5 mm: both
halves meet the plane within 0.01 mm and both are capped, i.e. more triangles than the open shell),
`a_plane_below_the_part_leaves_nothing_to_keep`, and
`a_cut_replaces_the_object_with_its_pieces_as_one_undo_step` (two pieces added, one undo step, one
undo restores the original, redo re-cuts).

**Not yet**: Qt cuts along X and Y too, and can keep only one half. This cuts along Z and keeps
both - the case the rail's hint names.

## D199 — Fuzzy skin is a door, and cards sit beside the rail

**Fuzzy skin.** Qt's `fuzzy` rail tool draws nothing of its own: it opens the settings panel on
`Process › Walls & Perimeters` and says so in the status line (`main.qml:1017-1022`). The row is
HFW's already (`fuzzy_skin`, `fuzzy_skin_thickness`, `fuzzy_skin_point_dist` in `hfw-config`), so
this finds the row by name and opens the page **it** reports - not a page number copied from Qt,
which would drift the moment the surface changed - and answers with the location and category.

Rail group three (`text, fuzzy`) therefore carries one button that opens something instead of
arming something, and it is not in the armed-tool table. Proved by
`the_fuzzy_tool_opens_the_page_the_row_lives_on`, which reads the expected location out of the
surface rather than asserting a literal.

**Cards beside the rail.** The transform card and the measure card were both placed at 12 px from
the viewport's left edge, which is where the tool rail starts: the card covered the very buttons
it belongs to. The rail is 40 px of button inside 4 px of padding, so it reaches 60; every card
that hangs off it now starts at `CARD_BESIDE_RAIL` (68), and the object drawer - which was at 64
and therefore overlapped the rail's own edge by 4 px - uses the same constant.

## D200 — Text as an object: HFW's font, prism and mesh, and the dialog that had to stop being an entity

**Text.** Qt's `text` rail tool opens `TextObjectDialog`, and its `add` puts a `text` object on the
plate (`main.qml:1023-1026`, `PlateDocument.cpp:548-566`). Every piece of that already exists in HFW:
`hfw-font` reads a TrueType/OpenType face's glyph outlines in millimetres, `hfw-text`'s
`text_prism` caps each ring at the bottom and the top and walls it between, and `hfw-mesh` hands back the
indexed `Mesh` the rest of this application converts with `from_mesh`. `crates/nextlayer-hfw/src/text.rs` is
the adapter: `fonts()` (fontdb, i.e. fontconfig, which is what Qt's `textFonts()` reads too),
`text_mesh(text, size, thickness, font)` and `text_object(text, size, thickness, family)`.

Proved by `a_line_of_text_comes_back_as_a_closed_solid_of_the_height_asked_for`: a 10 mm line at 1.2 mm
thickness measures 1.2 mm tall in Z (the extrusion), reaches at most 10 mm of glyph height, and has more
triangles than a single flat face would. `empty_text_and_impossible_numbers_are_refused_by_name` covers the
three refusals, and records what was measured rather than assumed: a character no font draws comes back as an
empty prism (`EmptyMesh`), not as a `FontError`.

**The dialog is not an entity.** The first version was a `TextObject` entity held by the shell, the way
`NamePrompt` and `PresetCard` are. It never painted: measured, the modal's dim and the card were both
absent, while a plain coloured `div()` in the same slot painted, and an entity's *minimal* render
(one sized box) also stayed invisible. The cause of that first disappearance is not the entity at all: the
card was centred with `items_center`/`justify_center` inside the dim, and an absolutely positioned layer with
no size gives that container nothing to centre in - the card was laid out at zero size, which is why neither
the card nor its background appeared.

Two things follow, and both are now the rule for a window-level card:

1. **Place it by its own coordinates.** `text_dialog_modal(window, cx)` reads `window.viewport_size()` and
   sets `left`/`top`/`w`/`h` in pixels, exactly as `object_settings.rs` does for Qt's object
   settings dialog. A capture with the card's background forced to magenta showed the quad at
   (724, 220)-(1180, 836): 480 x 620, centred, drawn.
2. **Keep the state out of the entity.** `text_dialog::TextDialog` is plain data (the four fields, the chosen
   font, the filter) with the decisions in one place (`request()`), and `shell/text_dialog.rs` draws it and
   folds keystrokes into it. The same state is what the tests drive, so the button and the test cannot
   disagree about what was asked for.

**Not yet, and recorded as such:** the font list shows the first six of the filtered list without a scroller
(a scroller inside the card needs a bounded parent that this renderer is happy with; the dialog therefore
draws a fixed window onto the list rather than scrolling it). Qt's list scrolls; this one shows
the filter as the way to narrow it. The engine-side font enumeration and the mesh are unaffected by that.

**Proved on the plate**, from the channel: `text` opens the dialog (`text-dialog open` in `state`),
`text-add 6 1.0 NL` answers `ok text 9.6mm Adwaita Mono` and leaves `selection text: NL` with two objects on
the plate - the line stands on the bed (`low.z` 0) inside the bed's usable area, and a second line lands
beside the first rather than on top of it (Qt's `placeNext`).

## D201 — The settings page closes on `preview`, and D193 named a command that does not exist

**What D193 got wrong.** D193 says "`settings-close` shuts the page and answers `ok plate shown`".
No such command is parsed: `apps/nextlayer-desktop/src/control.rs` has `settings` (open, optionally
on a location), `search` (open and search), `preset-editor-close` and `close-guard` — and nothing
named `settings-close`, in any spelling. The page it was written to close still cannot be closed by
the name it gives, which is the same trap it was written to prevent: a session opens the page, cannot
shut it, photographs a flat page and reads a rendering fault (three rounds, all recorded in D193).

**What actually closes it.** `preview` (`control.rs:505` → `Command::Preview`): the arm sets
`settings_open = false` and answers `ok preview` (`shell/mod.rs:3068`). That is the closing verb, and
it is the one a capture should use. Nothing else in the shell sets `settings_open = false`; every
other assignment is `true`.

**Why the record is not rewritten.** Decisions are append-only, so D193 stands as the history of the
discovery — a settings page that could not be shut was real, and the answer it quotes is what the
command was *meant* to say. This entry corrects the name and carries the capability forward.

**Proved, not asserted.** `preview_closes_the_settings_page` in `shell/mod.rs` opens the page through
`Command::Settings(None)`, then asserts `Command::Preview` answers `ok preview` and leaves
`settings_open` false. Both strings are the ones a cockpit session reads back, so a rename in either
place fails a test instead of an eye.

## D202 — Filament shares a draw with the bed, not the bed's material

**What changed.** The walls and end caps of a preview extrusion now use the camera lights
from D136. The stage draw contains both the bed and those extrusions. Making that draw unlit
(D187) and adding bed grain (D196) had bypassed the lighting calculation for every bead.
Sampling the same patch of grain at the same XY on successive layers painted vertical stripes
up the Benchy's cabin and chimney.

The mesh carries a flat toolpath flag in place of the obsolete artwork coordinates. Artwork
already has its own decal pass (D190), so the mesh no longer uploads a second copy of the
picture. The shader interpolates normals at a covered point in the pixel (MSAA centroid),
so a narrow facet doesn't borrow a normal from beyond its edge. The stage stays unlit and
the selection highlight still uses the object's own material.

**What still differs.** This restores lighting, not OrcaSlicer's paths or colour scheme.
The legend keeps NextLayer's feature colours, and contour steps and seams in HFW's plan
remain visible. No bead was moved, widened or hidden to smooth the image.

**Check.** `tools/nl-build gate` includes
`preview_walls_and_caps_do_not_inherit_the_beds_material`. For the visual check, use
`tools/nl-cockpit start --file ~/downloads/3DBenchy.stl`, `tools/nl-cockpit cmd slice`,
then `tools/nl-cockpit cmd preview`, `tools/nl-cockpit frame` and `tools/nl-cockpit zoom -2.5`.
Inspect the chimney and both sides of the cabin, then the plate alongside them.

## D203 — The pin moves to HFW `cab7f1f`, where walls share their overlap and solid skin laps

**What changed under the app.** The pin moves `28e967f -> cab7f1f` (through `b0c0fd2`, which had no
entry of its own) and **no application source changes**: five `rev =` lines and `Cargo.lock`.

- The width model (`~/dev/HFW/docs/WIDTH-MODEL.md`): opposing beads share the groove overlap
  `D = layer_height * (1 - pi/4)` with `w = (T + D) / 2` and `s = (T - D) / 2`, and a bead narrower
  than `w_min` is dropped instead of emitted; inner straight pairs are sized by their full span and
  no longer gain a middle bead. `taper_wall` moves towards the model's volume.
- Zero solid-skin overlap is the default: solid rows get the same groove overlap as walls
  (`InfillParams::solid_spacing`, `section_area`), which fixes the gaps on the Benchy's deck.
- The small-island cutoff moves 64.75 -> 66.14, the text wall count 12 -> 20, and the torus crossing
  bar is re-based. HFW `c4a8065` keeps pressure advance when `--preset` repeats.
- HFW's parity panel (`python3 scripts/oracle.py ... --markdown`, 2026-12-14): median **1.5 %** from
  OrcaSlicer on the eleven two-reference rows; Benchy 10 540.3 mm3 against OrcaSlicer 9 913.7
  (+6.3 %, between OrcaSlicer and PrusaSlicer 10 547.2); deposit against the model -0.08 to
  +0.56 % on the five fixtures.

**What the app sees.** No API moves. Measured in the window against `~/downloads/3DBenchy.stl`
with the `Voron 2.4 350` / `voron 2.4` (0.20 mm) / `2.4 ABS` presets
(`tools/nl-cockpit cmd slice` + `cmd "wait 900"`): **240 layers, 3.91 m, 10.34 g, 110 533 moves,
12 roles**, top 48.00 mm, prepare 12 407 ms. On `e488ff5` the same presets read 240 layers, 3.69 m,
9.75 g, ~105 000 beads, 10 roles. The preview was photographed (`preview`, `frame`):
beads are lit without the bed's grain (D202), the layer rings read round, and the plate keeps its
grain. Captures: `/tmp/pin-benchy-020.png` and a close-up at `/tmp/pin-benchy-close.png`.

**Gate.** The pin commit's full sweep read **560 passed, 17 skipped** (fmt and clippy clean). On
2026-12-14 the re-run read fmt ok, clippy ok and **556 passed, 22 skipped** with the five loopback
printer tests skipped: IPv4 loopback connections time out on this machine (a listener on
`127.0.0.1:0` is never reached, while `::1` connects), so only the socket stub tests could not run.

**Reverses** by moving the five `rev =` lines back to `28e967f` and `cargo update -p hfw-engine`.

## D204 — Save as opens for a shipped preset, and Rename still does nothing for one

**The defect.** `preset_dialog`'s `Save as preset` press carried the same `preset_is_own` gate
that D177 put on Save, so on a shipped preset — the one a person starts from — the press opened no
card at all. Qt's `PresetEditorDialog.qml` gates only Save, Rename and Delete on
`currentIsUser`; its Save as is enabled for any preset (`enabled: root.currentIsUser ||
root.modified > 0`), and D177's own capture read the button at 199 on both. `Rename` was the
mirror image: the press opened a card that then refused on save, though its label was dimmed for
a shipped preset. One guard was on the wrong button and one was missing.

**The fix.** `preset_dialog_save_as` and `preset_dialog_rename` in `shell/sidebar.rs` are the two
presses. Save-as opens the card for any preset (the card pre-fills "<name> (mine)" and writes a
new file); Rename returns before opening anything unless the preset is ours. No file format, no
panel verb and no gate in `library` changed.

**Proved by** `the_preset_dialog_offers_save_as_on_a_shipped_preset_and_rename_does_nothing` (a
shipped process preset: Rename leaves the card shut, Save-as opens it on the process scope) and by
a real pointer in the window: `preset-editor process` -> click `Save as preset`
(`tools/nl-cockpit click 710 234`) -> `card open` -> click the card's `Save` -> the file
`preset-print-2-4-mine.yaml` was written into `NEXTLAYER_PRESET_WRITE_DIR`, the panel selected
`2.4 (mine)`, and the card closed. Captures: `/tmp/dialog-before.png`, `/tmp/card-before.png`.
**Gate:** `tools/nl-build gate` -> fmt ok, clippy ok, **562 passed, 17 skipped**, doc tests green
(run inside a fresh network namespace because host IPv4 loopback is blocked, D203).

## D205 — Share and review a local preset file in the scope editor

**Changed.** The editor follows the wrapping action row in `PresetEditorDialog.qml`:
Rename, Delete, Share…, Import…. Share writes the selected user preset's saved values
to a new YAML file, never pending edits. Import accepts a shared NextLayer YAML or a
single OrcaSlicer/PrusaSlicer JSON or INI. It rejects the wrong scope, empty results
and duplicate names. Confirmation saves the reviewed values without re-reading the
source, changing the selection or clearing edits. Closing the editor discards the review.

**Differences.** The Qt shared-file dialog accepts YAML directly. Here the extra review
step shows what the foreign reader skipped or only partially understood. This does not
search other installations or resolve parents. Compare, Add printer, the name field,
per-tool filament row and resize grip remain open.

**Checked.** `cargo test -p nextlayer-desktop preset_files::` exercises review and file
exchange in scratch stores. With `tools/nl-cockpit start --features gpui/default`,
`cmd preset-editor process` and `cmd preset-import PATH` on a JSON process file,
the photographed row changed from Share/Import to Confirm import/Cancel and the report
named the unknown setting without counting the preset type as a dropped key. The native
file chooser and the live Qt comparison were not exercised.

## D206 — Compare saved presets and review pending edits separately

**Changed.** Compare… opens the scope editor's counterpart to Qt's `PresetDiffDialog.qml`.
Both searchable selectors stay within the editor's scope. Changing either selector
reads a saved preset without selecting it for slicing. The list compares the union of
the keys written in the YAML files, not the composed plate profile. It shows “not set”
for a missing value and “identical” only after a successful comparison.

The sidebar and editor's “N changed” open the same dialog on that page's edits. The
count, list and Reset all use the same layout pages; an individual reset goes through
the page's existing revert action. The settings cell now shows the override ahead of
the saved value, so it agrees with the review. Escape closes the picker first, then
the dialog.

**Differences.** HFW's fallback bundle API resolves a single named preset, so a vendor
bundle can include inherited keys. The ordinary YAML store compares explicit keys only.
The comparison has a resize grip; the surrounding editor still lacks its own. No live
Qt comparison or physical pointer check was made.

**Checked.** `cargo test -p nextlayer-desktop preset_diff::` exercises simulated picker
clicks, search, Escape, saved values independent of edits, and scope-preserving resets.
`cargo test -p nextlayer-hfw saved_bundle_values` checks the fallback. With
`tools/nl-cockpit start --features gpui/default`, `cmd preset-editor process`,
`cmd "set layer_height=0.24"`, `cmd "set brim_width=7"` and `cmd preset-changes`, the
captures showed the edited layer height in the cell and both changes under Surface and
Adhesion. Reopening the editor and running `cmd preset-compare` showed the saved values
in separate columns, including a key missing on the right.

## D207 — Add printer creates a local machine preset

**Changed.** In the Printer editor, Add printer toggles the inline name and X/Y/Z
row from Qt's `PresetEditorDialog.qml`. The draft starts with the resolved bed and
current build height. Create machine writes a front-left-origin rectangle and the
height into a copy of the current machine settings. Only after the new preset is
available does the editor clear the saved edits, select it and resize the plate.
Invalid dimensions and duplicate names leave the draft and original plate intact.

Machine saves include the nozzle diameter. HFW files it under Tool, not Printer,
so filtering by Printer alone silently dropped it even though Qt stores it with
the machine. Save and Save as share the same reload and selection path as Create.

**Differences.** Qt creates a vendor bundle and selects Standard and Generic.
This application writes only its own machine YAML and keeps the current process,
filament and their pending edits. It does not change retraction defaults or set up
a connection. Invalid typed sizes are reported rather than silently clamped.
The name field in this row is for creation, not the editor's permanent name field.

**Checked.** `cargo test -p nextlayer-desktop preset_machine::` uses a scratch
store, simulated button presses and keyboard input, including a later Save. With
`tools/nl-cockpit start --features gpui/default --file ~/downloads/3DBenchy.stl`,
`cmd preset-editor machine` and `cmd preset-add-printer`, the capture showed the
Voron dimensions (350.00 × 350.00 × 325.00) and Create machine. Switching with
`cmd preset-editor process` removed both the button and row. No live Qt comparison
or physical pointer check was made.

## D208 — Buttons, tabs and every highlight are Qt's components over the whole window

**Changed.** The look pass after the message that the buttons were not as good as
Qt's, and that highlighting was off. One set of primitives in `controls.rs`
now carries Qt's own anatomy and the surfaces use them instead of hand-rolled
chips:

- **Buttons.** `action_button` now alpha-blends the accent border at 40 %
  (80 % hovered) and the 8 % / 22 % washes, as `Button.qml` does; a plain button
  is transparent with an `edge` outline. `split_button` is `SplitButton.qml`:
  `Slice plate` is the accent wash with an accent border and accent ink, never the
  solid accent fill it had, and `Export G-code` is the plain pill. The header's
  `File` is the one button Qt draws itself (a `surfaceContainer` fill, 18 px
  `≡`, body-size word) and the mode switch is one segmented capsule holding
  four 34 px buttons. Every modal (preset editor, Save-as card, Close guard,
  Preferences, Rename prompt, Object settings, Device, Home, preset file
  actions, the transform card) uses the same components.
- **Highlights.** `tool_button` is `ToolButton.qml`: selected is a `selectedFill`
  wash with the accent glyph, hover is `hoverFill` with a brighter glyph, danger
  turns the glyph `error`. The tool rail and the camera card had solid accent
  chips; the rail is now Qt's 52 px `surfaceContainer` at 92 % with 40 px buttons
  and the three groups separated. The plate toolbar's icon buttons, the settings
  gear buttons, the object drawer and the catalogue share that component. Row
  hovers use `hoverFill` alpha rather than an opaque step, selected rows in the
  object drawer, font list and machine catalogue carry `selectedFill` and a 3 px
  accent bar, and the Preferences theme list tints its chosen scheme.
- **Tabs.** The settings page's category strip was filled chips at 12 px. It is
  now `TabStrip.qml`: flat 14 px captions 12 px apart, the active one bold in
  `textPrimary` with a 2 px accent underline, a 4 px accent dot when modified,
  hover in `textSecondary`. The object-settings tabs use the same builder.
- **Settings rows.** `Toggle.qml`'s 18 px checkbox replaces the 20 px bespoke
  square; `NumberField.qml`'s bold 18 px steppers sit on the cell edges in
  `textSecondary`; the revert arrow is `textTertiary` `⟲`; section headings use
  the 12 % text separator. The preset rows use Qt's `ComboBox` (`surfaceContainerHigh`,
  16 px label, caption chevron). `File`, `preferences` and `slice` rows follow.
- **Preview.** The legend and G-code cards are Qt's `Card` (radius 17, 2 px frame,
  `panelPadding` 22); the legend header is the `ComboBox` over a popup-styled list;
  legend rows are 28 px with Qt's column widths; the G-code window highlights the
  layer's line in the accent wash and outline. The camera bar is 34 px buttons at
  92 % with `textSecondary` glyphs. The Home action cards take the accent card
  variant and hover treatment from `ActionCard.qml`, and `Clear all` is a normal
  button.
- **Device.** The page frame and the panel no longer draw at once while a page has
  not painted (two screens were stacked); margins, the address field, the failure
  panel typography and the buttons are `DeviceView.qml`'s. The resize grip is not
  drawn over Home or Device.

**Differences.** GPUI has no scale transform on a div, so the press is the 22 %
fill without Qt's 0.96 scale or its 90–100 ms colour animation. Button 40 % / 80 %
borders are alpha over the surface, which is what Qt's `Qt.rgba` does; the
plain-button rest fill is transparent rather than `surface`. `Printer's page`
keeps a chevron because its list is this application's; `add_box` and the
object-settings row menu remain unbuilt (D99). The legend still boxes the layer
marker rather than the current move (HFW carries no move→line table).

**Checked.** The gate: `tools/nl-build gate` — fmt, clippy `-D warnings`, and
the nextest suite plus doc tests. Captures at 1902 × 1022 after
`tools/nl-cockpit start --file ~/downloads/3DBenchy.stl`: the model screen with
the settings sidebar, `cmd mode preview` after a Benchy slice, `cmd home`,
`cmd device`, `cmd object-settings open`, `cmd preferences open`, `cmd shortcuts`,
`cmd preset-card process`, `cmd catalogue open`, `cmd text`, and `cmd menu file`;
the Qt references `--smoke --shot` frames from `~/dev/NextLayer/upstream` were
compared beside them. No live Qt window capture was made.

## D209 — The bed controls lose their dark pills, and the grid follows the plate's own shape

**Changed.**

- **Bed plate buttons.** The six controls on a plate were `chrome_atlas` `Button`
  pictures with a `surfaceContainerHighest` 82 % pill, an `edge` ring and `textPrimary`
  ink, which rendered as six near-black squares. The pill and ring are gone and the glyph
  is painted in the palette's accent (`primary`); a disabled control keeps its muted ink.
  The pointer's hover decal is the accent at 16 % instead of 30 %, so a plain accent glyph
  stays readable over it. This is a deliberate departure from Qt's `Viewport.qml`
  `actionContent`, whose dark pill the owner rejected.
- **The grid follows the plate.** The grid and the bed picture were a rounded rectangle
  over the plate mesh's *bounding box* (355 × 365 mm for the Voron 2.4 plate). The Voron
  plate is a 355 mm rounded sheet with a 41 mm handle tab at the front; the bounding box
  covers the empty canvas either side of that tab, so grid lines ran off the plate there.
  `plate_top_triangles` now takes the flat upward triangles of the printer plate mesh
  itself, and both the grid fan and the clipped bed picture are built from those triangles
  (`push_grid_triangles`, `push_plate_artwork_triangles`). A generated slab, which really
  is a rounded rectangle, keeps the existing fan. A unit test with a tabbed sheet pins
  that no grid vertex lands in the empty corners and that the tab is covered.
- **Plate tone and grain.** The plate was rendered at a mean several levels above its base
  colour because the bed grain was ±15 % over half-millimetre cells, which aliased into a
  visible lattice, and the grid lines lifted the region mean further. `ORCA_PLATE` is now
  `0x2f2f35` (one step below the sampled `0x35353b`, noted in `theme.rs`), and the grain
  is 12 % over 0.75 mm / 2.5 mm cells. Measured on a clean plate patch of the
  `3DBenchy.stl` capture (520,470 160 × 120): median **49, 48, 54** against the sampled
  Orca face **53, 53, 59**. The canvas stays `0x54545a` (84, 84, 90).

**Differences.** The generated-slab fallback still draws a rounded rectangle (6 mm corners)
because that is the shape it generates. The accent glyphs cannot turn `error` under the
pointer while hovered, because the glyph is baked into the chrome picture; only the wash
changes on hover. The plate name strip keeps its `surfaceContainerHighest` 82 % background,
which was not part of the complaint.

**Checked.** `tools/nl-build gate` — fmt, clippy `-D warnings`, nextest + doc tests
(570 tests, **570 passed, 17 skipped**). Captured `tools/nl-cockpit start --file
~/downloads/3DBenchy.stl` at 1902 × 1022; the plate's front handle tab, the grid stopping
at the plate edge and the six accent glyphs with no pill are visible in the capture and its
crops. No OrcaSlicer window was captured in this pass; the reference face value is D192's.

## D210 — Plates appear beside each other, and the plate's name is a bare clickable caption

**Changed.**

- **Plates beside each other.** Adding a plate did nothing visible: two wgpu validation
  errors had been waiting for the first frame that drew a line. The line pipeline asked for
  `bias: -64` with a `LineList` topology, which wgpu rejects ("Depth bias is not
  compatible with non-triangle topology"), so the pipeline was invalid from creation; and the
  line and overlay draws bound their pipeline without setting bind group 1, so the stale
  decal bind group made the command buffer invalid. A Voron plate (mesh, no rim line) never
  touched the line pass; the first generated slab — the second plate, or the fallback bed —
  did, and the rejected frame left the viewport frozen. Bias is now default (lines are lifted
  geometrically by `RIM_LIFT_MM` as before) and both line draws set the model bind group.
  Other plates are drawn as Qt's `otherPlateNode` draws them: a dimmed generated slab
  (1/1.45 tone), a faint grid (vertex alpha 0.29 ≈ 0.16 minor / 0.30 major) and no bed
  picture, while the active plate keeps its plate mesh, artwork and full grid
  (`Scene::push_context_plate_at`, `push_grid_rect_alpha`).
- **The plate name has no strip.** The chrome atlas painted a `surfaceContainerHighest`
  82 % pill behind the name; it is now transparent, accent ink on the active plate and
  `textTertiary` on the others.
- **The name is a control that renames.** A press on any chrome piece now goes through the
  viewport's press path (`begin_left_press`): the canvas hitbox is the one a real pointer
  reliably reaches, and the 2D hit areas are only for hover and tooltips. On the active plate
  the name emits `ViewportEvent::PlateRename`, which the window turns into the same rename
  prompt the menu row opens; on another plate it still switches. `remember_canvas` now
  notifies when the canvas is first measured, so the furniture's 2D spots exist on the second
  frame rather than waiting for some other redraw. `clicking_the_active_plates_name_on_the_bed_opens_the_rename_prompt`
  and `clicking_a_bed_control_acts_on_the_plate` pin both paths.

**Differences.** Another plate has no printer plate mesh or bed picture (Qt's pointer is a
`#Cube` slab too). Locked non-active plates are not tinted with the error colour. The
inactive number badge keeps its dark badge; only the plate's name and six controls are bare.

**Checked.** `tools/nl-build gate` — fmt, clippy `-D warnings`, nextest + doc tests
(572 tests, **572 passed, 17 skipped**). Captures at 1902 × 1022 after
`tools/nl-cockpit start --file ~/downloads/3DBenchy.stl`, `cmd theme nextlayer`,
`cmd plate add`, `cmd plate 1`: two plates side by side (the active one with its Voron
plate and logo, the other a dimmer slab with a faint grid, the Benchy on it), no background
behind either plate's name, and the active plate's number badge in the accent.

## D211 — The preview cards share the column, the legend's folds show, and the numbers print at Qt's decimals

**Changed.**

- **Preview cards.** The legend's fold rows sit outside the scrolling list, so the folded
  legend shows five line types, `Show all 21 ▾` and `Options ▸`; opening Options scrolls the
  writer's rows into view. The row list is bounded by the right column's measured height
  (`LEGEND_FOLDED_HEIGHT` 168 → 156, five 28 px rows with 4 px gaps, and the rest of the card
  estimated in `LEGEND_CHROME_HEIGHT`): folded it is the five rows, expanded and range views
  scroll, and the G-code card takes the remaining height (never below 150 px) and draws as
  many 20 px lines as its measured body holds instead of a fixed six. Its header carries the
  layer/line sentence so the body keeps the space.
- **Legend chip and moves label.** A new preview starts in `RANGE`, as Qt's `m_layerMode = 0`
  does; the moves label is centred over its track.
- **Viewport hint and cards.** A transient notice is the footer's left sentence, after Qt's
  `FooterBar.statusText`, instead of a toast box drawn over the selection card. The selection
  card is hidden in Preview and while the object drawer is open (Qt's `visible:` is model
  mode only), the drawer's row subtitle is ellipsized inside the panel, and the card prints
  `0.0` instead of `-0.0`.
- **Numbers.** Settings rows, the preset card, the text dialog and object settings print
  through `settings_page::display_text`: integers with none, quantities with two decimals
  (`0.30`, `0.00`), and shares with trailing zeros trimmed (`15%`), as `NumberField.qml`
  formats them. The preset card carries the row's unit suffix. The text dialog's Height and
  Thickness print one decimal, its filter field has the `filter by family` placeholder, and
  its font list scrolls every family instead of the first six.
- **Themed scrollbar.** `controls::scrollbar` draws `ThemedScrollBar.qml`'s 6 px rounded
  handle (8 % minimum, no track, separator colour) from the scroll handle's own bounds at
  paint time — a div built from the previous frame's values stayed hidden until the first
  scroll. Wired into the settings rows, both legend lists, the font list, Home's two columns,
  shortcuts, the object drawer, catalogue, object settings, the preset card and the compare
  picker. The shortcuts window is a definite 900 px so the list is what scrolls inside it.
- **Preset dialog.** `min(1180, w−96)` by `min(880, h−96)`, centred over the window with a
  scrim; titled `Print settings` / `Filament settings` / `Printer settings`; header carries
  `N changed`, the revert glyph and a close icon; an always-visible 200 px Name field (opening
  on `<name> copy` for a shipped preset, as `freeCopyName` does) drives Save as and Rename;
  the category strip has an always-visible 220 px `search every page` field; `Save` appears
  only for a preset this application wrote, and `Save as my preset` / `Save as` is gated on
  own or changed.
- **Settings strip and rail.** The strip's tail gains Qt's `list` button (opens the object
  drawer through a `ShowObjects` event) and keeps the revert glyph dimmed at zero changes.
  The rail's text tool uses Material's `text_fields` (TT).
- **Device fallback.** The WebKit helper writes a `<frame>.error` sidecar and hides its GTK
  window when a load fails, suppressing WebKit's own error page; `Page::load_error` reads the
  sidecar so the screen draws its `cloud_off` panel. Removed the per-frame `/dev/shm/render.txt`
  write and the unconditional texture-timing log.
- **Control command.** `mode model` no longer answers `nothing sliced yet`; only switching to
  the preview needs a slice.

**Differences.** The preset dialog has no in-dialog `Preset` combo box yet, so choosing
another preset still goes through the sidebar or the control command; the per-tool filament
row and the editor resize grip remain unbuilt. The scroll handle does not change colour on
hover or press (Qt's turns accent under the pointer), and the device panel and preset-file
report scrollers have no handle. The 1180 px dialog needs a window wider than 1290 px to reach
its full Qt width. The WebKit fallback's load-failure path was compiled but not photographed
here, because it needs a printer address to refuse.

**Checked.** `cargo fmt --check`, `tools/nl-build clippy` (`-D warnings`, desktop and the
WebKit helper), and the offline filtered run `tools/nl-build test -E 'not (test(printer::) or
test(device) or test(upload) or test(moonraker) or test(webview) or test(loopback))'` with
`CARGO_NET_OFFLINE=true` → **545 passed, 47 skipped**, doc tests clean. Captures at 1902 × 1022
after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl --features gpui/default`: the
model screen's decimals and strip tail, Preview folded (`Show all 21 ▾`, `Options ▸`, chip
`RANGE`, seven G-code lines), expanded legend, range legend, the Options fold scrolled to its
rows, the preset dialog, the text dialog, Home, the object drawer, shortcuts, the catalogue
and the preset card; Qt reference frames from `~/dev/NextLayer/upstream` compared beside them.

## D212 — The preset dialog has Qt's searchable Preset combo box

**Changed.**

- **Generic `controls::ComboBox`.** `components/ComboBox.qml` is now a reusable control in
  `controls.rs`: a caller-driven trigger (300 px here, `surfaceContainerHigh` fill, `edge`
  outline turning `edgeStrong` while focused or open, 16 px label, caption chevron turning the
  accent under the pointer), a searchable popup at `max(trigger, 420)` px with
  `surfaceContainerHigh`, a 2 px `edgeStrong` frame, radius medium and 4 px padding, a
  `Search` field, up to eight 40 px `ListRow` rows (selected fill, 2 px accent bar, accent
  ink), a themed scroll handle, and a press-outside backdrop with no dim. Keys follow the QML:
  typing filters by label case-insensitively, Up/Down move the cursor, Enter picks the filtered
  row, Escape closes; closed, Space/Return open and Up/Down step the selection.
- **PresetEditorDialog row 2.** Qt's Flow row now starts with the 56 px `Preset` (`Machine` on
  the printer scope) caption and the 300 px combo, then the existing Rename/Delete/Share/Import/
  Compare/Add-printer controls. Choices come from `SlicePanel::preset_names_for(kind)`, the
  same list the sidebar row and the preset list offer; choosing a row calls
  `SlicePanel::choose_preset`, the same path as the sidebar and the `preset` command, updates
  the always-visible Name field for process and filament (not for a machine, as Qt's
  `selectPreset` does) and cancels an armed Delete confirm.
- **Control verb.** `preset-combo open|close` opens or shuts the dialog's combo popup so a
  capture can show it without a pointer.
- **Tests.** `controls::combo_tests` covers filtering, stepping, choosing, Escape and an empty
  match list; `the_preset_dialog_combo_switches_presets_through_choose_preset` clicks the
  trigger, types a search and presses Enter, reopens and picks a row, checks the Name field and
  closed-state Up/Down stepping. The Add-printer click test's button moved 368 px right
  (56 + 300 + two 6 px gaps).

**Differences.** The trigger still elides the label on the right (`text_ellipsis`), where Qt's
`ComboBox` defaults to `Text.ElideLeft` so preset names keep their distinguishing tail; the
truncated-value hover tooltip is not drawn, and the 100 ms fill/border colour animation is not
animated. The per-tool filament row and the editor resize grip remain unbuilt.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the
filtered run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **547 passed, 47 skipped**, doc tests
clean. Captured at 1902 × 1022 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
--features gpui/default`, `cmd "preset-editor process"`: `/tmp/preset-combo-dialog.png`
(trigger reads `2.4`, row reads `Preset`), `/tmp/preset-combo-open.png` (popup under the
trigger: `Search`, seven rows, `2.4` selected with accent bar and wash) and
`/tmp/preset-combo-switched.png` after `cmd "preset process Voron 0.2"` (trigger follows the
new preset; restored to `2.4` before stopping), beside the Qt reference frame
`/tmp/qt-preset-dialog.png` from `cd ~/dev/NextLayer/upstream &&
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl
--preset-dialog process --smoke --shot /tmp/qt-preset-dialog.png` (`covered 90.08%`).

## D213 — The preset dialog is a window modal with Qt's resize grip

**Changed.**

- **Window-level modal.** `Shell::preset_dialog` moved out of the viewport column and is rendered at
  the window root above `modal_shield`, where Qt's `Popup` sits on `Overlay.overlay` with
  `modal: true; dim: true`. Its 45 % scrim now covers the header, footer and docked sidebar as
  well as the viewport, and the dialog centres on the window — before, with the sidebar docked,
  it centred on the viewport column (D211 called it window-centred, which was only true with the
  sidebar hidden).
- **Resize grip.** `floating::PopupId::PresetDialog` carries the resized size across frames and
  `shell::preset_dialog_grip` mirrors `components/ResizeGrip.qml`: a 20 px hit area 4 px in
  from the bottom-right corner, a 16 px filled triangle with two 1.6 px `surfaceContainer` ribs
  and a 2 px corner dot, `textTertiary` at 28 % at rest, 80 % under the pointer and 95 % while
  pressed, turning the accent on hover or press, with the diagonal-resize cursor. A press calls
  `Floating::grab_resize_within` with the dialog's current size and the window less Qt's 8 px
  margin; the existing whole-window drag shield follows the pointer and ends the drag. It floors
  at Qt's `minWidth: 420`/`minHeight: 260` (not the cards' smaller floor), and the size persists
  across close and reopen because Qt breaks the `width` binding on the first drag.
- **Tests.** `floating::tests::the_preset_dialog_resizes_to_its_own_bounds` checks its own floor,
  its window ceiling and that `resizing()` is only true for the active resize;
  `shell::tests::the_preset_dialog_resize_grip_drags_its_own_size` presses the grip at the
  window-centred corner, moves the pointer and checks the recorded size.
- **Per-tool filament row.** Recorded as **HR-7** rather than faked: HFW's profile has one
  `filament_*` block and no tool count, and the application resolves one filament, so Qt's row
  (shown only when a machine has more than one tool) has no engine to drive it.
- **Features table.** `docs/FEATURES.md`'s preset-window row no longer lists the name field,
  combo box or resize grip as missing.

**Differences.** The per-tool filament row is not drawn until HR-7 lands. The grip's drag stops at
the window less 8 px during the drag as Qt's does, but the dialog stays centred while resizing (Qt
recomputes `x`/`y` from the bound `width`/`height`, so the same). Still left from D211: the
device panel and preset-file report scrollers have no `ScrollHandle` for the themed scrollbar,
the scroll handle does not turn accent on hover or press, and the WebKit fallback's load-failure
path has not been photographed because it needs a printer address to refuse.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or test(moonraker)
or test(webview) or test(loopback))'` → **549 passed, 47 skipped**, doc tests clean. Captured at
1902 × 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl --features gpui/default`
and `cmd "preset-editor process"`: `/tmp/preset-dialog-grip.png` (dialog centred over the whole
window with the sidebar inside the scrim) and the 3× corner crop
`/tmp/pi-shots/pi-2026-12-15_204247-preset-grip2.png` (grip wedge at the bottom-right) beside
`/tmp/qt-preset-dialog.png` from `cd ~/dev/NextLayer/upstream && QT_QPA_PLATFORM=eglfs
build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl --preset-dialog process
--smoke --shot /tmp/qt-preset-dialog.png` (`covered 90.08%`).

## D214 — The themed scrollbar has hover and press states, and the device panel and preset-file report use it

**Changed.**

- **Generic scrollbar states.** `controls::scrollbar` now takes a stable `id` and behaves as
  `components/ThemedScrollBar.qml` does: `separator` at rest, `textTertiary` while the pointer
  is over the 6 px scrollbar strip, `accent` while the handle is pressed. A 6 px hit strip at
  the right edge of the scroll area tracks hover (the listener asks for a repaint and the paint
  pass reads `window.mouse_position()`) and records the pressed handle's id thread-locally
  from a press on the thumb until any left release. Every scroll area now passes a unique id;
  the handle is still painted from the `ScrollHandle`'s own bounds at paint time.
- **Device panel.** The scrolling `device-panel` (its canvas bounds, padding, rounded border
  and `device_scroll` track) moved into a relative `flex_1` wrapper with the scrollbar as its
  sibling, so the printer's file list and state draw the themed handle.
- **Preset-file report.** `Shell::preset_file_scroll` tracks the 136 px review/message report,
  the report is wrapped in a relative box with its scrollbar, and the review's skipped-key
  lines are one child div per line instead of one multi-line string — the same list, with a
  height that does not depend on how the text system measures newlines. Its offset resets when
  the editor opens/closes or a new review starts.
- **Tests.** `scrollbar_tests::the_scroll_handle_turns_tertiary_on_hover_and_accent_when_pressed`
  checks the three colour roles; `preset_files::tests::a_long_review_report_scrolls_with_the_themed_handle`
  reviews a 120-gap file, asserts the report overflowed and its handle's press sets/clears the
  accent state, and the existing review test asserts the report's scroll handle has bounds.

**Differences.** The handle's press turns the accent, but dragging the thumb to scroll is still
not built — the lists scroll by wheel as before (Qt's `ScrollBar` can drag). The device panel's
handle was not photographed: showing that panel needs a configured printer and a connection,
which this offline pass does not make. The WebKit fallback's load-failure panel remains compiled
but unphotographed for the same reason (no printer address that refuses is contacted).

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or test(moonraker)
or test(webview) or test(loopback))'` → **551 passed, 47 skipped**, doc tests clean. Captured at
1902 × 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl --features gpui/default`,
`cmd "preset-editor process"`, `cmd "preset-import /tmp/nl-long-review.json"` (16 skipped keys,
a file written for the check): `/tmp/preset-report-rest.png` (report scrollbar at rest, pixel
`(65, 53, 49)` at 1535,265) and `/tmp/preset-report-hover.png` after
`tools/nl-cockpit move 1536 270` (the same pixel `(178, 165, 159)`, `textTertiary`); `ydotoold`
was started for the pointer and killed afterwards. The Qt reference is `ThemedScrollBar.qml`
itself; no Qt frame was produced for the import report because the report is this application's
own.

## D215 — The panel resize grip sits under the popups, not over them

**Changed.**

- The docked sidebar's resize grip (`panel_grip`) was a `gpui::deferred(...).priority(1)` child
  of the workspace row. Deferred priority 1 paints after the normal tree and after the other
  deferred layers, so its 2 px `edge` line painted straight through the preset dialog, menus
  and cards wherever they crossed the sidebar's edge. It is now a normal root-layer child in an
  absolute wrapper covering the middle row (`HEADER_HEIGHT` to `FOOTER_HEIGHT`, full width,
  with a relative inner box so the grip still straddles the panel edge): above the sidebar and
  the 3D canvas, below `modal_shield` and every root overlay, and below deferred popups. It is
  still hidden while Home or Device covers the workspace, and now also while the preset card is
  up.
- Added `the_panel_grip_stays_out_of_popups_but_still_drags_the_panel`: it drags the grip
  40 px to widen the left panel, opens the preset dialog, asserts a press at the grip's new
  position neither resizes the panel nor starts `panel_drag`, then closes the dialog and checks
  the grip takes presses again.

**Differences.** None known; the grip is still a 10 px hit strip with a 2 px `edge` line that
turns `accent` while dragging, as before (D185).

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or test(moonraker)
or test(webview) or test(loopback))'` → **552 passed, 47 skipped**, doc tests clean. Captured at
1902 × 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl --features gpui/default`,
`cmd "preset-editor process"` and `cmd "panel left"` (width 554): `/tmp/panel-grip-dialog-left.png`
has no hairline in the dialog at the panel edge (pixels at x=551..557 are the dialog surface),
and `/tmp/panel-grip-outside.png` after `cmd "panel right"` and `preset-editor-close` still has
the 2 px edge line at the right panel's boundary (x=1347..1348), so the grip was not deleted,
only layered below the popups. The panel was restored to the right at its remembered 554 px.

## D216 — The moves slider draws Qt's per-move ticks, up to 240 moves

**Changed.**

- **Per-move ticks on the moves slider.** `MovesSlider.qml` draws one tick per move of the cut
  layer from a Repeater gated at `tickCount > 0 && tickCount <= 240`: a `Metrics.hairline` ×
  `Metrics.sm` (1 × 6 px) rectangle in `textTertiary` at 0.45 opacity, at
  `positionOf(index / (tickCount - 1))` (the right end for a single move), under the accent span
  and the two knobs. `Shell::move_tick_positions` carries the rule and `preview_moves_slider`
  draws the ticks between the track background and the knobs; the doc comment that said the
  track carried one tick per move "while a layer has few enough" now names Qt's 240-move bound.
  Proved by `the_moves_slider_ticks_are_qt_s_own_rule`: 231 moves give 231 ticks whose first and
  last sit on the two handle positions, 240 gives 240, and 0, 241 and 371 give none.
- **Correction to the feature table.** The row said "No per-move ticks (a texture at 371 moves)".
  Qt draws none at 371: its own rule is `tickCount <= 240`. The cube reference frame at layer 100
  (`Move 1-555 / 555`) and at layer 1 (`Move 1-459 / 459`) draw a bare track;
  `sphere_r12.stl` at `--layer 240` (`Move 1-93 / 93`) draws the notches.

**Differences.** Ticks are individual divs rather than a texture; the rule, geometry and colours
are Qt's. Still open from the preview-polish list: ambient occlusion, seam markers and the
top/bottom view legend.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **553 passed, 47 skipped**, doc tests
clean. Captured at 1902 × 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
--features gpui/default`, `cmd slice`, `cmd "wait 900"`, `cmd preview`, `cmd "moves all"`:
`/tmp/ticks-231.png` (layer 161, 231 moves — ticks across the track, between the handles) and its
crop `/tmp/ticks-231-slider.crop.png`, and `/tmp/ticks-dense.png` (layer 100, 254 moves — bare
track). Beside Qt reference frames from `cd ~/dev/NextLayer/upstream && QT_QPA_PLATFORM=eglfs
build/src/next-layer-qt/next-layer-qt ../oracle/models/<model>.stl --preview
../oracle/baseline/gcode/<gcode>.gcode --layer N --smoke --shot /tmp/qt-ticks.png`:
`cube_20.stl` + `cube_default.gcode` at layers 1 and 100 (no ticks), and `sphere_r12.stl` +
`sphere_default.gcode` at layer 240 (ticks, cropped in `/tmp/qt-ticks-slider2.png`).

## D217 — Ambient occlusion in the preview, from the reference's own settings

**Changed.**

- **The reference's AO, mirrored.** The Qt toolpath preview is libvgcode over the shared scene
  renderer, whose default `ShadingType` is `PBR` — past `Shadows`, so `ao_enabled()` is true —
  with `GraphicsSettings.hpp`'s `AmbientOcclusion` defaults: 32 kernel samples, a 4 × 4 rotation
  noise, radius 30 mm, bias 1.5, z threshold 5 mm, intensity 1.0, a 5-tap horizontal then vertical
  box blur, and the AO map at half the viewport's resolution (`ao_texture.fs`, `ao_hblur.fs`,
  `ao_vblur.fs`; `Scene.cpp`). `REFERENCE_AO` / `AoSettings` in `nextlayer-render` carry those
  numbers, pinned by `the_ambient_occlusion_is_the_reference_s_own_settings`.
- **The passes.** In `crates/nextlayer-render`: a non-MSAA geometry pass
  (`gbuffer_pipeline`, entry `fs_gbuffer` in `mesh.wgsl`) draws the same stage and object
  vertices with the same model matrices into `Rgba16Float` eye-space normals and a fresh
  `Depth32Float`; `ao.wgsl` computes the half-resolution `R16Float` occlusion map from depth and
  normals (inverse projection reconstruction, hemisphere kernel and tangent-plane noise built in
  the shader, the reference's range check and `pow(1 - occlusion / n, intensity)`);
  `ao_blur.wgsl` runs the two box passes; `mesh.wgsl` samples the final map with a linear filter
  and multiplies only the ambient term: `(key ambient + fill ambient) * ao + diffuse + specular`,
  the formula `ao_lighting.fs` uses. All AO resources resize with the viewport
  (`Renderer::ensure_ao`).
- **Preview only.** `Frame` gains `projection` and `ambient_occlusion`;
  `viewport_view` asks for AO when `preview.show() && preview.toolpath().is_some()`, matching
  Qt's two renderers (its model viewport sets `aoEnabled: false`). When the frame is not the
  preview the AO passes are skipped and a 1 × 1 white texture is bound as the AO map, so the
  Model screen's shading is bit-for-bit what it was before.

**Differences.** Travel and wipe lines are drawn unlit by `lines.wgsl` and do not enter the
geometry pass, so they take no AO (the reference's option segments do); the rotation noise is a
deterministic per-pixel hash on the same 4 × 4 cell grid rather than a CPU-generated 4 × 4
texture, and the kernel samples are generated in the shader with the same distribution and
scale curve. Qt shades its toolpath with `ShadingType::PBR` (`pbr_intensity` 20, ambient
0.25, tonemapped); this preview keeps the Phong key/fill rig measured earlier (D133, D136) and
applies AO to its ambient term exactly as the reference's lighting formula does — the PBR
shading model itself is a separate, pre-existing difference. Still open from the preview-polish
list: seam markers and the top/bottom view legend.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **554 passed, 47 skipped**, doc tests
clean. Captured at 1902 × 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
--features gpui/default`, `cmd slice`, `cmd "wait 900"`, `cmd preview`, `cmd "moves all"`, and
zoomed with `nl-cockpit zoom 45` twice: `/tmp/ao-preview2.png` (same camera and layer as the
pre-AO `/tmp/ticks-231.png`: hull pixel 950,530 goes 219,114,1 → 195,101,1 and a top surface
960,480 goes 1,216,158 → 1,197,144, with the creases and grooves between beads darker in
`/tmp/ao-closer.png`); nothing wgpu-invalid in `/run/user/1000/nextlayer-rust/app.log`. A live
Qt window was opened with `--preview ../oracle/baseline/gcode/cube_default.gcode` and
photographed (`/tmp/pi-shots/pi-2026-12-15_212224-qt-ao.png`), but it landed half-tiled so it
served only as a sanity check of the chrome, not a pixel comparison; the AO parameters come from
the reference's source, not a frame.

## D218 — Seam markers are waiting on HFW's seam size (HR-8), not approximated here

**Changed.**

- **Recorded HR-8 instead of drawing a marker.** The reference draws a seam as a zero-length
  segment of the pen's width × height (`ProcessorImpl.cpp` `store_move`: a `MoveType::Seam` vertex
  with `m_width`/`m_height`; `segments.vs` renders a zero-length segment as a
  `width × height` box; `GCodeView.cpp` leaves the `Seam` option on with colour 0.90/0.90/0.90).
  HFW's `MovePlan` does emit seam moves, and `toolpath_from_moves` already maps them to
  `MoveKind::Seam` and counts them in the legend's Options row, but the writer records them with
  `width_start = width_end = 0.0` (`writer.rs`'s `record(..., MoveKind::Seam, None, 0.0, 0.0,
  0.0)`), and a zero-length move draws nothing (`push_move_lines` skips
  `start.distance(end) < 1e-3`). Sizing the marker from the following bead's width would be an
  application-side guess at an engine value the plan does not carry, so `docs/HFW-REQUESTS.md`
  HR-8 asks for the width and height on the seam move and no marker is drawn until it lands.
- **Feature table.** The bead row's remaining differences now names HR-8 for seam markers.

**Differences.** Seam markers are absent: the legend's Seam row carries its count (the plan's own
seam moves), but the preview draws no seam geometry. The top/bottom view legend is the last
preview-polish item.

**Checked.** Documentation only — no code changed, so no gate was run; `tools/docs-index --check`
is clean.

## D219 — The "top/bottom view legend" is the legend and the layer slider's own labels, and both are already Qt's

**Changed.**

- **Checked the row against the reference, and found no separate feature.** The open list carried
  "the top/bottom view legend" from `docs/FEATURES.md`'s first inventory (Dec 5, evidence column
  "—") through `docs/STATE.md`. Read against the frozen Qt application, there is no separate
  legend there: what sits at the top and the bottom of the preview viewport is the
  `PreviewLegend` card in the right-hand `rightStack` (`main.qml`, top-right, with its
  `</>` + view-type combo header and `Total estimation` block) and, on the layer slider,
  `Layer N` + its cut height at the upper handle and `Layer 1` at the lower one
  (`LayerSlider.qml`'s two label Columns, and the `RANGE / ALL / 1 LAYER` chip above them).
  Both are built here and were photographed against Qt's own frame at the same scale: the top
  legend card and its folds/rows in D147/D211, and the right-edge slider in D76. Crops of the
  slider at 150 × 900 (`/tmp/qt-slider.png` from `/tmp/qt-preview.png`; `/tmp/our-slider.png`
  from `/tmp/ao-preview2.png`, both 1902/1920-wide preview windows) show the same chip, the same
  `Layer 100 / 19.80 mm` against `Layer 161 / 48.00 mm` layout and the same `Layer 1` lower
  label.
- **Feature table.** The row is recorded as verified against the reference rather than
  "not started", with the two components it actually names. No code changed.
- **The preview-polish item is closed.** Per-move ticks (D216), ambient occlusion (D217), seam
  markers (waiting on **HR-8**, D218) and this row are all accounted for; the open work moves to
  the D211 leftovers.

**Differences.** None in this respect: the legend card and the layer slider's labels are present
and match the Qt frames. (The layer slider's marker ticks for custom G-code/pause are a separate
row and still have no marker model, as D78 recorded; this decision is about the view legend, not
those ticks.)

**Checked.** Documentation only — no code changed, so no gate was run; `tools/docs-index --check`
is clean. Captures listed above.

## D220 — The settings stepper takes the wheel and Up/Down, and commits on focus loss

**Changed.**

- **Wheel stepping.** `NumberField.qml` puts a `WheelHandler` on the field:
  `angleDelta.y > 0 ? 1 : -1`, accepted so the page does not scroll. The row's control cell (only
  for applied `Integer`/`Number`/`NumberOrPercent` rows) now listens on the scroll wheel, takes
  the sign from GPUI's `ScrollDelta` (both lines and pixels; positive is a notch up), stops
  propagation and calls `bump` with ±1; the rule is `wheel_step`. The D59 step rule (increment
  from the shown decimals floored at two, unit carried) is untouched.
- **Up/Down stepping.** While a row editor holds `Focus::Row`, Up steps +1 and Down −1 through
  `bump`, matching `Keys.onUpPressed` / `onDownPressed`. `bump` also writes the stepped value
  back into the open editor's buffer, as Qt's `bump` sets `input.text`, so the field and the
  profile agree.
- **Commit on focus loss.** Qt's `NumberField.commit()` runs on `activeFocusChanged` (and Return
  and a stepper) and reverts text it cannot parse. The settings page now notices its focus handle
  leaving on the frame it renders (it held the keyboard last frame and does not now) and runs
  `commit_focus_loss`: a valid value for the row's kind goes through the same validated
  `set_override` as Return; empty or unparseable text closes the field on the value in force with
  no error, as `NumberField` reverts. Internal moves that take focus from the field — clicking
  another row, the search field, a page tab, a gear/location, revert — call the same commit first.
  Clicking the row already being edited keeps the typed buffer instead of resetting it.
- **Diagnostic channel.** `edit NAME=VALUE` opens one row's editor with typed text and leaves the
  commit to the next focus change; `step NAME up|down` steps one setting. Both are in `help`. The
  D59 `− value unit +` cell, `mm or %` typing, `⟲` and the Return refusal behaviour are
  unchanged.
- **Tests.** `the_wheel_steps_up_on_a_positive_notch_and_down_on_a_negative_one`,
  `leaving_a_row_commits_a_valid_value_and_reverts_an_invalid_one`,
  `up_down_and_the_wheel_step_a_row_and_the_editor_follows`,
  `the_wheel_over_a_settings_field_steps_it_without_opening_an_editor`,
  `wheel_stepping_keeps_the_typed_unit_and_the_steppers_interval`, and
  `a_settings_row_commits_when_the_field_loses_focus_to_the_viewport` (which clicks a row, types
  `0.31` and clicks the viewport).

**Differences.** `NumberField.qml` clamps to the setting's `[from, to]` and quantises typed
values to metadata `decimals`; HFW's settings surface publishes neither, so steps still come from
the displayed value (D59) and a numeric value outside a range is accepted, not clamped. Return on
a refused value still keeps the editor open with the reason (D59), where Qt's Return reverts;
focus loss mirrors Qt's revert. A row whose displayed value is not a parseable number (HFW's debug
default spelling) has no step, as in D59. The wheel sign is read per event like Qt's
`angleDelta.y > 0`, so notch magnitude is ignored.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **560 passed, 47 skipped**, doc tests
clean. Captured at 1902 × 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
--features gpui/default`, `cmd settings`, `cmd "search layer_height"`, `cmd "edit
layer_height=0.24"`: `/tmp/stepper-typing.png` shows the field mid-edit with `0.24▏` in the cell
and the footer still `0.30 mm`; the next `cmd "search layer_height"` moves focus to the search
box and `overrides` answers `layer_height=0.24`, `/tmp/stepper-committed.png` and its crop
`/tmp/stepper-row.crop.crop.png` show the row accented with `0.24 mm`, the steppers and `⟲`, the
changed count `1 changed`, and the footer `0.24 mm layers`.

## D221 — Support and seam painting, with the variable layer height rail tool

**Changed.**

- **Paint is part of the object's recipe.** `nextlayer_core::paint` defines the two channels HFW's
  `Paint` carries at pin `cab7f1f` (`support`, `seam`; states 0 none, 1 enforcer, 2 blocker),
  the brush (radius in world millimetres, circle or sphere, supports-only overhang filter with
  Qt's `highlightAngle` 30°), and the triangle selection. `ObjectSettings` carries
  `paint: Paint`, so undo, the project file and the slice read one copy. `Document` gains
  `set_object_paint`, `clear_object_paint` and `dab_object_paint`; a dab is one undo step through
  the existing `SetObjectSettings` command and a locked plate refuses it. `nextlayer-hfw` sends
  both channels to `PlateObject::set_paint` when the plate is built and reads them back in
  `settings_from_object`, so they survive save/reopen and reach HFW's support generator and seam
  planner.
- **The brush geometry is core's, not the viewport's.** `select_triangles` works in world space
  over the mesh's original triangles: the circle brush selects camera-facing triangle centres
  within the radius of the ray from the eye through the hit point, the sphere brush selects
  centres within the radius of the hit point, and the clicked facet is always included. The
  overhang filter keeps supports whose normal points down within `highlight_angle_deg` of
  straight down. `dab` writes the chosen state and shrinks a channel to empty when the last
  state is erased, matching HFW's "a short channel means no state".
- **Viewport painting.** `ViewportView` gains a `PaintTarget` (object, channel, mode, brush),
  world hit + normal from the same raycast `lay on face` uses, and the press/drag/release
  gesture: a left press on the target paints and drags paint more dabs when the facet changes or
  the pointer travels 6 px; a press on the background or with Ctrl held orbits instead (Qt's
  `paintOrbiting`); a paint-mode release never changes selection. Painted triangles are drawn as
  unlit overlay meshes at Qt's `PlateScene::rebuildPaintPiece` colours — support enforcer
  amber (0.95, 0.55, 0.10), support blocker blue (0.25, 0.55, 0.95), seam purple
  (0.85, 0.20, 0.85) — scaled 1.002 about the object's own origin like Qt's `paintNode`. The brush
  footprint is a 32-segment ring in the facet plane in `Scene::overlay`, and each dab emits
  `ViewportEvent::Painted { facets }`.
- **Rail and brush bar.** `Tool::Support` and `Tool::Seam` join the tool table; the rail draws
  Qt's fourth group's `brush` and `gesture` buttons with Qt's hints and requires a selected
  object ("select an object first", as Qt's `runTool` says). The brush bar mirrors Qt's
  `brushBar` (`Viewport.qml:1133`): Support/Seam kind buttons, the 130 px 5 px-track/19 px-knob
  Slider from 0.5 to 20 mm in 0.5 mm steps with its `X.X mm` readout, Enforce / Block / Erase
  (`Enforce seam` / `Block seam` for seams), `Overhangs only` for supports, and Done. It sits
  above the selection card so its controls stay reachable. The status line repeats Qt's
  `painted N facet(s)` / `erased paint`, and Done clears the status. The rail also gains Qt's
  `height` button for Variable layer height, which opens the existing `ObjectSettingsDialog`
  on its layer-height page, as Qt's `runTool("layers")` does.
- **Control channel.** `tool support|seam` arms a brush (against a selection) and `paint X Y`
  makes one dab at a window pixel through the same ray and target check as a press, so a capture
  of a painted part is reproducible without a pointer.
- **Tests.** Core: a dab paints the clicked facet and erase clears the channel; the circle brush
  skips back faces and the overhang filter keeps supports; a dab is one undo step and clear
  removes the channel. Viewport: hovering draws the ring, clicking paints the channel and adds
  the overlay object, erasing clears it. HFW adapter: the object-settings project roundtrip now
  carries a support channel through save/reopen and into `PlateObject::paint`. Shell: arming
  requires a selection, pushes the brush to the viewport and Done puts it away.

**Differences.** Colour painting is not built: HFW's `Paint` is support and seam only and has no
per-triangle tool channel, recorded as **HR-9** (with **HR-7**'s multi-tool list), so the rail
and brush bar omit Qt's Colour button and swatches rather than showing a control that cannot
reach G-code. `ObjectSettingsDialog`'s Painting block (brush type Circle/Sphere, highlight
overhang angle slider, per-tool swatches, Start painting / Done / Erase all, and the bar's More
button) is not built yet; the bar's brush type is the default Circle and the angle is 30°.
HFW's paint is one byte per original triangle, where Qt's `TriangleSelector` splits facets, so a
coarse face paints whole when the clicked facet is included and brush edges follow triangle
centres rather than sub-facet cuts. The brush-size slider stops tracking if the pointer leaves
its 130 px track while held (no drag shield yet). Painted overlay patches are separate unlit
objects per channel rather than one vertex-coloured mesh, and a triangle painted in both channels
shows the support colour because support is drawn first. Support and seam painting are drawn in
the rail before the variable layer height button; calibration remains its own ordered item.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **565 passed, 47 skipped**, doc tests
clean. Captured at 1902 × 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
--features gpui/default`: `/tmp/paint-support.png` after `cmd "tool support"` and
`cmd "paint 660 490"` shows the amber support patch on the Benchy, the Support button active and
the status `painted 2973 facet(s)`; `/tmp/paint-final.png` after `cmd "tool seam"` and
`cmd "paint 640 510"` shows the purple seam patch beside it, Seam active, `Enforce seam` /
`Block seam`, the Support-only `Overhangs only` checkbox gone, the new brush/gesture/height rail
icons, and `painted 8263 facet(s)`. (The pointer route was exercised through GPUI's simulated
click in `painting_a_support_dab_writes_the_channel_draws_the_overlay_and_erases`; `ydotoold` is
not running on this seat, so the cockpit used the `paint` verb.)

## D222 — Home's recent rows have icons, not thumbnails; the row tokens now match

**What the reference does.** The ordered item said Qt's `HomeView.qml` draws a plate picture
beside each recent file. Read from the frozen reference
(`~/dev/NextLayer/src/qt/qml/views/HomeView.qml:228-326`), it does not: the recent-row delegate
has one `Icon` (`folder_special` for a project, `deployed_code` for a model, 18 px
`Type.iconLead`, `textTertiary` at rest and `accent` under the pointer, lines 254-259), the
name (18 px `sizeBody`, middle-elided, `textSecondary`/`textPrimary`), a second line
(`project`, or `model  ·  <path>`, 16 px `sizeSmall`, `textMuted`, line 279), the stamp
(16 px `sizeSmall`, `textMuted`), and a hover-only 38 px `close` ToolButton with hint
`Forget this file` (lines 297-308). `grep -n 'Image\|Icon\|thumbnail'
~/dev/NextLayer/src/qt/qml/views/HomeView.qml` finds its only `Image` at line 526, the hero
artwork in the aside; the recent delegate has none. The Qt app's `; thumbnail` machinery is the
G-code block writer (`PlateThumbnail.cpp`, `SliceController::capturePlateThumbnail`), not a
Home picture. So no thumbnail was invented: the item was a misreading of the reference.

**Changed — the row's real gaps.** `recents.rs` now names the row's glyph (`Entry::icon`) and
second line (`Entry::subtitle`), and has `Recents::forget(path)`. `shell/home.rs` draws the
row at Qt's 46 px (`Metrics.rowHeight + Metrics.sm`), 6 px lead and 4 px trail with an 8 px
gap, `surfaceContainerHigh` hover, an 18 px `textTertiary` icon turning `accent` with the
row hover, an 18 px name at `textSecondary` turning `textPrimary`, 16 px second line and
stamp at `textMuted`, and the 38 px `close` `ToolButton` that appears on hover and removes
just that entry and saves the list. The old row drew one `deployed_code` glyph for both kinds,
a bold 16 px name, a `model · path` line for projects too, an 8 % hover tint, and no per-row
forget. The two text lines carry 22/19 px line heights so they fit the 46 px row without
overflowing.

**Still differs.** The stamp is relative rather than Qt's absolute `yyyy-MM-dd HH:mm` (D145), the
name and path elide at the end rather than in the middle, there is no hover path `Tooltip`,
and Home draws all eight stored recents rather than Qt's `recentShown` slice of six (four when
the aside is compact). No thumbnail difference remains because the reference has none.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy` and the
filtered run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **567 passed, 47 skipped**, doc tests
clean; the two new tests are `forgetting_one_file_leaves_the_rest_in_order` and
`a_row_picks_qt_s_icon_and_second_line`. Captured at 1902 × 1058 after `tools/nl-cockpit start
--file ~/downloads/3DBenchy.stl`, `cmd home`: `/tmp/home-recent-rows.png` and
`/tmp/home-recent-rows.crop.png` show the four real entries in the local recents list
(`3DBenchy.stl`, `plate-overrides.3mf`, `cube_20mm_binary.stl`, `cone.stl`) with the
model glyph, the `model  ·  path` line, the stamp, and — with the pointer over `cone.stl` —
the hover fill and the `close` button. No file was staged for the capture and no local path
was added to a tracked file. No thumbnail capture exists because the reference draws none.

## D223 — A second window says Chromium's profile is in use, and the WebKit fallback's failure panel is photographed

**Changed.**

- **The profile lock is read before CEF initialises.** `nextlayer_page::profile_lock_owner(dir,
  me)` reads Chromium's `SingletonLock` symlink (`<host>-<pid>`), ignores this process, ignores a
  dead pid and a live pid whose `/proc/<pid>/comm` is another program, and returns the live
  window's pid otherwise. `PageSurface::open_with` checks the cache directory before
  `initialise()` and refuses with: *"Chromium's profile is in use by another NextLayer-Rust window
  (process N). Close that window, then press Try again."* A stale lock left by a crashed run is not
  reported; Chromium replaces it itself.
- **An open failure keeps its panel.** `Page::load_error` now includes `Chromium::failure` (the
  reason a page never opened, when `surface` is `None`), so the page ticker no longer clears it on
  its first tick. `Shell::start_page` puts that reason in `page_error` and clears the previous
  load/stopped state; `close_device` clears the same; `retry_page` calls `start_page` again when
  the page has no surface instead of doing nothing, so closing the other window and pressing Try
  again recovers without leaving Device. The failure panel now takes a headline: a load failure
  keeps Qt's `<address> did not answer`, while a page that never opened says `the printer's page
  could not open`.
- **The WebKit fallback** already wrote its `<frame>.error` sidecar and hid the GTK window on a
  failed load (D211); no helper code changed. It is now photographed offline.

**Tests.** `a_profile_lock_names_the_other_window_holding_it` and
`a_stale_or_unrelated_profile_lock_is_not_another_window` in `nextlayer-page` cover the live,
self, stale and malformed lock cases.

**Still differs.** None in this respect. The existing Device differences stand: Software OSR
copies every frame through memory and an occluded X11 window still stalls a present (D172); the
WebKit fallback is a fallback, not the reference engine.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy`, the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **569 passed, 47 skipped**, doc tests
clean, and the CEF line
`CARGO_NET_OFFLINE=true systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo
clippy -p nextlayer-desktop --features cef --all-targets -- -D warnings` clean.

Captured at 1902 × 1058. The local `printer.json` was temporarily set to the deliberately invalid
`host` / `device_url` `bad[host` / `http://bad[host/`, so both the API refresh and the page URL
failed at URL parsing without any network call or loopback probe, then restored from its backup.
- **CEF, second instance.** `tools/nl-cockpit start --features cef`, `cmd device` (pid 3775368
  held the profile lock), then a second window launched directly on workspace 9 and sent
  `device`: `/tmp/pi-shots/pi-2026-12-15_233842-profile-in-use.png` shows the Device screen and
  the panel `the printer's page could not open` / `Chromium's profile is in use by another
  NextLayer-Rust window (process 3775368). Close that window, then press Try again.` / `Try
  again`; `page info` answered the same error text.
- **WebKit fallback.** `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl --bridge`,
  `cmd device`: `/tmp/webkit-page-failure.png` shows `bad[host did not answer`, `The URL can't
  be shown` and `Try again` over the page rectangle, with `page info` reporting the sidecar
  error.

## D224 — The Device screen switches between Mainsail, Fluid and Layer, and matches Qt's chrome

**Changed.**

- **Three front ends.** `printer::front_ends` now returns `Mainsail` (`/`), `Fluid`
  (`/?_fl=fluid`) and `Layer` (the App row from D173). D172 removed Fluid because the owner had
  not used it; the owner asked for whichever front end a printer serves, plus Layer.
- **Switching works after a typed address.** `Config::url_for_page(path)` builds the address a
  row opens while ignoring a one-off `device_url`; `show_front_end` clears `device_url` before
  saving and navigating, so a path/query typed earlier no longer overrides the row. The menu tick
  follows `page_url() == url_for_page(path)`, so a typed address does not tick Mainsail by
  default. Selecting a row while the page has no surface (a profile conflict) reopens it through
  `start_page` instead of navigating nothing.
- **Qt's status row is back.** D172 removed it saying Qt had none, but `DeviceView.qml:143-179`
  draws it: a 4 px dot (urgent on failure), the printer's sentence and the page's `loading`
  word, hidden while `pageError` is non-empty. It is drawn between the address row and the page
  again, using the shell's `device.line` and `page_loading`.
- **Reload reloads the page.** The button called `device_refresh` (the Moonraker state GET)
  instead of pressing the page; it now calls `retry_page`, which reloads a live surface and
  reopens one that never opened.
- **Empty state and placeholder.** The no-printer state says Mainsail, Fluid or any host page
  loads here and carries Qt's disabled `Mainsail` / `Fluid` buttons; the address placeholder
  is Qt's `10.0.0.22  ·  printer hostname, Mainsail, Fluid, or any page`. `device_connect`
  also reopens a page that has no surface.
- **Layer stays an App row, not an embedded view.** It is Quickshell/QML with no HTTP surface
  (D173), so choosing `Layer` starts it in its own window; the row's hint is now the short
  `opens the app` rather than a long command path.

**Tests.** `shell::menus::tests::the_front_end_list_offers_mainsail_fluid_and_layer` and
`shell::menus::tests::choosing_a_front_end_ignores_a_typed_address`.

**Still differs.** Layer is launched in its own window rather than drawn in the tab (D173: it is
not a page and Quickshell cannot render offscreen); a Layer already running reports itself
rather than being focused. The existing Device differences stand: software OSR copies frames
through memory and an occluded X11 window stalls presents (D172).

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy`, the filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **571 passed, 47 skipped**, doc tests
clean, and the CEF line
`CARGO_NET_OFFLINE=true systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo
clippy -p nextlayer-desktop --features cef --all-targets -- -D warnings` clean. Captured at 1902
× 1058 after `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl --features cef`:
`/tmp/device-front-ends.png` shows the restored status row, the address row and the `Printer's
page` list with `Mainsail`, `✓ Fluid` and `Layer — opens the app`; `/tmp/device-empty.png`
shows the no-printer status row, placeholder, sentence and disabled Mainsail/Fluid buttons. The
local `printer.json` was temporarily set to an invalid host or an empty host for those captures
and restored afterwards; no network or loopback probe ran.

## D225 — Layer opens inside the Device tab through its own offscreen compositor host

**What the owner asked.** Layer must open **in NextLayer-Rust like Mainsail does**, not in a
separate window, and adding what Layer needs for that was allowed. The previous App row (D173)
launched `layer` as its own Quickshell window; selecting it also showed menu clicks going through
to the control behind the popup.

**How Layer is embedded.** The Layer repo gains `embed/main.cpp` (built by `embed/build.sh` into
`embed/build/layer-host`, launched by `tools/layer-embed.sh`). It is a small Qt 6
`WaylandCompositor` + `XdgShell` + `WaylandOutput` + `ShellSurfaceItem` running
`QT_QPA_PLATFORM=offscreen`, spawning `quickshell -n -p <layer>` with a private
`XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY` so it never touches the desktop's own Quickshell
instances. It grabs the compositor item at ~12 fps, writes the same 16-byte-header RGBA frame
file `nextlayer-webview` writes, and reads the same socket verbs (`click`, `scroll`, `type`,
`key`, `resize`, `quit`), forwarding pointer and keyboard through `QWaylandSeat`. A failure
writes `<frame>.error` so the Device failure panel says why instead of showing a void.

**NextLayer-Rust changes.** `Config` gains `page_layer` and `layer_embed_command`
(`layer-embed` by default); `printer::FrontEnd` gains `Embedded { label, command, installed }`
and `front_ends` prefers it when the host is installed, keeping the old `App` row only as a
fallback when the host is missing. `WebView::open_program` / `WebView::open_layer` and
`Page::open_layer` reuse the frame/input bridge for Layer. `Shell` gains
`drop_page`/`restart_page`; `start_page` opens Layer when `page_layer` is set, `show_layer`
selects it, `show_front_end`/`device_connect` rebuild the page when leaving Layer, `retry_page`
restarts Layer, and the page ticker calls `page.poll()` for frame-bridge pages so WebKit and
Layer frames reach `page_frame` (CEF's texture path had skipped that call). `device_screen`'s
`Printer's page` control is enabled when either a printer or a Layer host is available.

**Click-through fixed.** Menu surfaces now carry `.occlude()` (`menu_panel` and
`floating_popup`), so a press on a row no longer also reaches the control behind the menu; the
popup drag shield was moved to a priority-1 deferred layer above the menus so dragging a menu
still works after that change (`a_menu_can_be_dragged_off_its_button` stays green).

**Tests.** `shell::menus::tests::the_front_end_list_offers_mainsail_fluid_and_layer` now expects
the Embedded row when the host is installed, and
`shell::menus::tests::layer_falls_back_to_its_own_window_only_when_the_host_is_missing` pins the
fallback and the disabled state.

**Still differs.** `layer-host` lives in the Layer repo and needs a one-time Qt 6 build
(`embed/build.sh`); `layer-embed` is not on PATH until installed, so this machine's local
`printer.json` points `layer_embed_command` at `~/dev/layer/tools/layer-embed.sh`.
If the host is absent the row still falls back to launching Layer in its own window (D173). The
capture rate is the helper's ~12 fps grab loop, and Layer's own child keeps its own Moonraker
polling; Layer's popups are created as compositor popup items but only the main window capture
was photographed. The existing Device differences stand (software OSR, occluded-window present
stall).

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy`, filtered
run `tools/nl-build test -E 'not (test(printer::) or test(device) or test(upload) or
test(moonraker) or test(webview) or test(loopback))'` → **572 passed, 47 skipped**, doc tests
clean, and the CEF clippy line clean. Layer repo commit `f8609a0` adds only
`embed/main.cpp`, `embed/build.sh`, `embed/README.md`, `tools/layer-embed.sh` and the
`/embed/build/` ignore; the owner's existing Layer working-tree changes were left untouched.
Captured at 1902 × 1058 with a copy of Layer at `/tmp/layer-copy` whose `printers.json` is
empty so no printer request could run: `/tmp/device-layer.png` shows the Device tab with the
Layer dashboard inside the page area below the status row; `/tmp/device-layer-console.png`
after `cmd "page click 50 78"` shows CONSOLE selected, proving the click bridge; and
`/tmp/device-layer-menu.png` shows the `Printer's page` list with `✓ Layer`. Local
`printer.json` was restored (with `layer_embed_command` pointing at this machine's Layer
checkout) after the capture; no network or loopback probe ran.

## D226 — Layer's host installs with Layer, never opens a second window, and streams on frame changes

**What changed in the Layer repo.**

- `install.sh` now builds `embed/layer-host` (via `embed/build.sh` when the source or build
  script is newer than the binary) and installs the binary to `${PREFIX:-$HOME/.local}/lib/layer/`
  plus a generated `layer-embed` launcher in `${PREFIX:-$HOME/.local}/bin/`. The launcher records
  the checkout path at install time; nothing machine-specific is tracked. If `g++`, `pkg-config`
  or the Qt 6 development packages are missing, `install.sh` says so and skips the host instead of
  failing the standalone install. `tools/layer-embed.sh` still runs a checkout-configured build;
  both launchers honour `LAYER_HOST_BIN` and `LAYER_DIR` overrides. `embed/README.md` and the
  README install section now describe this.
- `embed/main.cpp` captures change-driven from `QQuickWindow::frameSwapped` with
  `QQuickWindow::grabWindow()` into RGBA, coalescing queued frames and writing only changed pixels,
  instead of a fixed 80 ms `grabToImage()` timer. It waits for the client surface before the first
  capture (no white first frame). Measured under forced view switches at 1200x700 (5 s, views every
  50 ms): 80 ms `grabToImage` **9.8 fps**, 16 ms `grabToImage` **25.8 fps**, 16 ms
  `grabWindow` **28.2 fps**, `frameSwapped` + `grabWindow` **31.0–35.6 fps** across runs. At the
  Device tab's 1856x907 with the populated demo fixtures a G-code Files scroll loop ran at
  **6.5 fps through the Device tab** (41 new frames in 6.3 s) against **7.6–8.6 fps** at the host's
  frame file; that workload is bounded by Layer's own full-window repaint and the Device ticker's
  40 ms poll (25 fps ceiling), not by the old grab timer.
- `type` now sends each character as the keycode + Shift a US layout uses via
  `QWaylandSeat::sendFullKeyEvent` (press and release). The previous
  `sendUnicodeKeyPressEvent` writes through Wayland's text-input protocol, which quickshell does
  not implement, so `page type` produced no `QKeyEvent::text` at all; `key` special keys
  (Backspace, Enter, Escape, Tab, arrows) already worked through `sendKeyEvent`. Scroll already
  matched the bridge sign (`page scroll -3` scrolls down/right; verified on Layer's G-code Files
  table).

**What changed in NextLayer-Rust.** `printer::FrontEnd::App` and `Config.layer_command` are
gone; `front_ends` always returns the `Embedded` Layer row, disabled when `layer-embed` is not
on PATH, and `menus.rs` no longer has `launch_program`. `device.rs` counts only the embedded
host for the `Printer's page` button, enables `Reload` while Layer is selected, and a missing
host produces the `Layer could not open` failure panel with `Try again` (the reason comes from
`WebView::open_program` and names `layer`'s `install.sh`). `webview.rs` now counts bridge
frames and `page.rs` passes them to `page info`, which reports frame-bridge rate alongside CEF's.
Tests renamed to `layer_is_always_embedded_and_disabled_when_its_host_is_missing`; the
front-end list test still expects Mainsail, Fluid and an embedded Layer.

**Verified.** Installed the host with Layer's `install.sh` into a temporary prefix and then the
real `~/.local/bin/layer-embed`; with `layer_embed_command` left empty, NextLayer found
`layer-embed` on PATH and embedded Layer in the Device tab. Offline captures at 1902x1058 used a
Layer copy at `/tmp/layer-demo` whose built-in demo fixtures were seeded with network probes
disabled (no network, loopback or listener ran) and local `printer.json` had an empty host; it was
restored afterwards. Captured: `/tmp/nl-device-layer-demo.png` (Device tab + Layer dashboard),
`/tmp/nl-layer-console.png` (page click selecting CONSOLE), `/tmp/nl-layer-typed.png` (`page
type G28 X`), `/tmp/nl-layer-backspace.png`, `/tmp/nl-layer-enter.png` (transcript took G28),
`/tmp/nl-layer-escape.png` (Dashboard), `/tmp/nl-layer-arrowdown.png`, `/tmp/nl-layer-files.png`
and `/tmp/nl-layer-scrolled.png` (`page scroll -3` shifted G-code Files' columns),
`/tmp/nl-layer-missing-host.png` and `/tmp/nl-layer-missing-menu.png` (missing host: failure
panel and disabled Layer row). `page info` reported the bridge's frames: 17 frames in 4.6 s on
open, and the scroll loop above measured 6.5 fps.

**Still differs / untested.** Layer's own modal SettingsPopup uses bare Flickables without a
`WheelHandler`, so it does not wheel-scroll under `page scroll` (the G-code Files, G-code Viewer
and Heightmap views have explicit handlers and do). Layer's popups are still compositor popup items
rather than captured into the main frame, and the existing Device differences stand (software OSR,
occluded-window present stall). The embedded Device ticker still polls at 40 ms, so displayed
updates cap at 25 fps even when the host writes faster. Layer's `tools/verify.sh` was run:
qmllint, shell syntax, gcode parser, settings logic and transport passed; the icon-glyph check
failed because the Nerd Font file at `~/.local/share/fonts/JetBrainsMonoNerdFont-Regular.ttf` is
absent on this machine (pre-existing, unrelated to these edits).

## D227 — Menu rows click again, popups close on a screen switch, and a plate mesh must match its bed

**What the owner reported.** Starting on Voron 1.8 left the bed's plate buttons and the origin
axes off the plate corners; the Printer list was floating over the Device screen; a different
printer could not be selected; Layer could not be selected from `Printer's page`; and the
JetBrains Nerd Font was missing from the path Layer's checker reads.

**Causes and fixes.**

- **Rows were not clickable after D225.** `floating_popup` called `grab_move` on mouse-down, so
  the root drag shield (moved above the menus in D225) was drawn before the mouse-up and stole
  it; `menu_row.on_click` never fired. `Floating` now keeps a pending press (`moved: false`)
  and `dragging()` stays false until `pointer_moved()` sees actual movement; the popup's own
  hitbox receives that move (the root is occluded by the popup) and only then draws the shield.
  A press with no movement stays a click, as D196 always claimed. Tests:
  `a_menu_can_be_dragged_off_its_button` (now asserts a pending press is not a drag) and
  `the_sidebar_printer_list_selects_a_machine_and_screen_switches_put_it_away` (press, draw,
  release a row to choose Demo Orca 350).
- **Popups survived a screen switch.** `close_popups` did not close the sidebar's preset list,
  the preset dialog or its combo popup; `open_home` did not call `close_popups` at all, and
  `overlay_is_modal` had a hard-coded `false` for the preset list. The Device/Home screens are
  drawn over the preset dialog in the layer tree, so the dialog's combo could float over a
  screen with no dialog behind it. `close_popups` now closes the preset list, dialog and combo;
  `open_home` calls it; `overlay_is_modal` asks `SlicePanel::preset_menu_open()` and the
  shield closes the printer list like any other menu. The same test opens the list, switches to
  Device and Home, and asserts no popup survives.
- **Voron 1.8 used the Voron 2.4 350 plate mesh.** `~/.local/share/nextlayer-rust/bed` holds
  `voron24_350_plate.stl` (355 x 365 mm with rim and front tab) and its 2048 px picture.
  `viewport_view::build_scene` passed that mesh to `Scene::stage_full` for every machine, so on
  Voron 1.8's 250 x 210 bed the mesh was centred at the bed's middle and extended far past its
  edges while the axes stayed at (0, 0) and the chrome followed the 250 x 210 rectangle — the
  corner problem. `plate_matches_bed` now accepts a mesh within 90–115 % of the bed's width and
  depth; a mismatch uses the generated slab and omits the paired picture, so the outline, grid,
  axes and plate furniture all land on the same rectangle. Test:
  `the_printer_plate_mesh_is_used_only_on_the_bed_it_was_authored_for`. The stored
  `ui.conf` machine was restored to `Voron 2.4 350` (its process `2.4` and filament
  `2.4 ABS` unchanged); captures `/tmp/fix-model-2-4.png` and `/tmp/fix-model-1-8.png`
  show both machines' axes and buttons on the plate corners.
- **Font.** The JetBrains Mono Nerd Font files were already system-installed under
  `/usr/share/fonts/TTF`; Layer's `tools/check-icons.py` looks in
  `~/.local/share/fonts/JetBrainsMonoNerdFont-Regular.ttf`, which did not exist. Symlinked that
  file (plus Bold, SemiBold and Nerd Font Mono Regular) into `~/.local/share/fonts` and ran
  `fc-cache`; `python3 tools/check-icons.py` now prints `checked 63 icons, 0 problem(s)` and
  Layer's full `./tools/verify.sh` passes.

**Checked.** `cargo fmt --check`, `CARGO_NET_OFFLINE=true tools/nl-build clippy`, filtered
offline run **574 passed, 47 skipped**, doc tests clean, CEF clippy line clean, Layer
`tools/verify.sh` OK, `tools/docs-index --check` up to date. Captures use the restored
Voron 2.4 350 default and a separate Voron 1.8 check; no network or loopback probe ran.

## D228 — The pin moves to HFW `a8d314b`, where solid skin keeps the groove overlap and the thin class is measured

**What changed under the app.** The pin moves `cab7f1f -> a8d314b` (through `8ae8134`,
`d12925f`, `ca7110a` and `a8d314b`, all pushed to HFW `origin/master`; the owner's uncommitted
HFW work was left untouched). **No application source changes**: seven `rev =` lines in
`crates/nextlayer-hfw/Cargo.toml` (the five original crates plus `hfw-font` and `hfw-text`)
and `Cargo.lock`. HFW keeps the solid-skin groove overlap, withdraws the seam pin, and records
that the Benchy thin class moved into wall beads in the width model. There are no API moves.

**Measured in the window** against `~/downloads/3DBenchy.stl` with the
`Voron 2.4 350` / `voron 2.4` (0.20 mm) / `2.4 ABS` presets (`cmd slice` + `cmd "wait 900"`):
**240 layers, 3.92 m, 10.37 g, 112 551 moves, 12 roles**, top 48.00 mm, prepare **10 047 ms**.
On `cab7f1f` the same presets read 240 layers, 3.91 m, 10.34 g, 110 533 moves, 12 roles and
prepare 12 407 ms. Captures: `/tmp/pin-a8d314b-benchy-020.png` (0.20 mm presets) and
`/tmp/pin-a8d314b-benchy.png` (the owner's saved `2.4` / 0.30 mm process: 161 layers, 10.69 g,
76 486 moves, prepare 8 110 ms).

**Gate.** `tools/nl-build gate` → fmt ok, clippy ok, **604 passed, 17 skipped**, doc tests clean;
the filtered offline run still reads **574 passed, 47 skipped**, and the CEF clippy line is clean.
`docs/HFW-REQUESTS.md` now names the pin for the open `Paint` request.

## D229 — Resolve inherited wall width before building the planner

**The mismatch.** With HFW's bundled Voron profile, a zero wall width means
use the line width. The adapter instead seeded the planner at its fallback
minimum. Applying the profile corrected the nominal width but not the bead
limits or brim pitch. On the cube, changing just the upper limit in a diagnostic
restored the CLI export. Both files had passed verification: a valid file is
not necessarily the requested job.

**Decision.** Start `Settings::new` with the explicit wall width when set,
otherwise the line width. Keep the existing minimum guard and the original
profile, including its inheritance marker. No pin, preset or overhang-preview
change. Test both kinds of width and compare the cube export and preview with
the equivalent explicit setting.

**Offline comparison.** From the application root with a local HFW checkout,
cached Cargo dependencies and Python 3.11 or newer, run:

```sh
systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- \
    tools/compare-hfw ../HFW "$BENCHY_STL"
```

Set `BENCHY_STL` to the local model or omit that argument for the built-in
fixtures. The developer tool builds the adapter in a scratch workspace against
the same sources as the CLI. The application still links HFW directly. Retain
the output directory and the console log, including both working trees and
input hashes. The checked-in pin alone does not include HFW's local R9 fixes.

The comparison uses `profiles/voron_klipper.cfg` unchanged. It checks the
export and preview across a native save/reopen, CLI replay of the inner
`plate-1.3mf`, loose STL determinism and standalone verification. A mismatch
with the saved plate fails the comparison. The cube, thin wall, tapered wall,
sphere, bridge and island in a hole must also match the loose STL. Extra
models report the loose comparison separately: the CLI arranges the STL
before slicing and recentres its output; a document preserves its pose.
The profile is reapplied, not restored from a preset selection. This does
not test the desktop, rendered preview or print quality.

**Result on the R9 working tree.** The command above with 3DBenchy gave
identical app, reopened and CLI plate exports on all models. The cube used
1158.4 mm of filament. Only Benchy differed as a loose STL: `app.check` and
`loose.check` in its result directory report 4257.7 and 4254.9 mm respectively.

**Placement control.** In a copy of Benchy's inner `plate.3mf`, change only
the X translation in `Metadata/hfw_project.xml` from the document's
`174.17550659179688` to `174.1755` (bed centre minus the midpoint of the
STL's nanometre-rounded X bounds). From the HFW root with `$case` set to the
Benchy result directory, run:

```sh
target/release/hfw-cli --plate "$case/exact.3mf" --place \
    --profile profiles/voron_klipper.cfg --gcode "$case/exact-place.gcode"
cmp "$case/exact-place.gcode" "$case/loose.gcode"
```

That matched byte for byte. Using `--place` alone on the unmodified plate
did not. This isolates a sensitivity to placement, not another width
override. Keep document placement authoritative; do not snap user positions
to force a loose-file match.
## D230 — Settings are OrcaSlicer's tabs, and Process has no popup

**The mismatch.** The settings layout was Qt NextLayer's own eight-page grouping
(`Surface`, `Structure`, `Motion`, …). OrcaSlicer 2.5's process sidebar instead has six
tabs — `Quality`, `Strength`, `Speed`, `Support`, `Multimaterial`, `Others` — and its
Printer Settings and Filament Settings dialogs have their own page and section sets. The
Printer and Filament gears opened a generic Qt-style editor, and the Process gear opened a
popup too, where Orca has none because its side panel *is* the process page.

**Decision.** `crates/nextlayer-hfw/assets/settings-layout.json` now carries OrcaSlicer 2.5's
pages, sections, setting order and short row labels: 6 process pages holding 202 settings,
5 Filament Settings pages holding 68, and 6 Printer Settings pages holding 86. A `labels` map
overrides HFW's longer surface titles where Orca uses short ones under a section heading
(`Default` under `Line width`). The sidebar keeps only the Process row's preset combo and no
gear; `PanelEvent::EditScope("Print")` keeps the sidebar open instead of opening a dialog.
Printer and Filament keep their gear and open their settings dialogs with the new pages.
The 18 HFW settings Orca 2.5 does not expose are listed in `layout.rs`'s `NOT_PLACED` test
rather than silently dropped; they remain reachable through search. Extracted from the
installed OrcaSlicer 2.5.3 binary's `TabPrint`, `TabFilament` and `TabPrinter` build
functions.

**Checked.** `cargo test -p nextlayer-hfw layout`, the settings-page and shell suites, and
captures of the process sidebar and both settings dialogs (`tools/nl-cockpit`).

## D231 — OrcaSlicer's full process row set, with unimplemented rows disabled

**The gap.** D230 gave the process sidebar Orca's page titles but only the 202 rows that
mapped to an HFW surface setting. OrcaSlicer 2.5's Quality, Strength, Speed, Support,
Multimaterial and Others pages hold 380 rows, and the Support tab was visibly a different
shape: Orca has sections for Support, Raft, Filament for Supports, Support ironing, Advanced
and Tree supports, with rows this engine does not implement (support_ironing,
support_critical_regions_only, max_bridge_length, tree_support_wall_count, …).
The profile summary line above the tabs did not exist in Orca either.

**Decision.** The process layout is now the complete OrcaSlicer 2.5.3 row list extracted from
TabPrint::build in the installed binary: 6 pages, 380 rows, Orca's row order and labels.
169 rows map to HFW surface settings (editable). The other 211 have no HFW setting and live
in crates/nextlayer-hfw/assets/orca-extra.json; settings::rows() appends them with location
Orca, status missing and label from the layout, and the panel draws them in their Orca
section and position as disabled "not in this engine" rows. HFW's 51 settings Orca 2.5 does
not expose are listed in layout.rs's NOT_PLACED test and stay searchable rather than
padding the Orca pages. The Support tab now has all 49 Orca rows in Orca's six sections. The
profile summary line is removed from the sidebar; the N changed count sits at the right of
the page-tab row, and the Process row keeps only the preset combo plus the revert/search/
objects action column.

**Checked.** cargo test -p nextlayer-hfw, the desktop settings-page/shell suites, the
filtered offline test run, clippy, fmt, and a capture of the process sidebar showing the
Orca row density and disabled rows.

## D232 — Every applied setting is on a side-panel page, and Preferences is Qt's dialog

**Side-panel coverage.** D231 left 51 engine settings in `layout.rs`'s `NOT_PLACED` list
and 43 applied ones reachable only through search. The process layout now places all 45
Print/Engine settings Orca 2.5 has no row for — the 43 applied and the two `missing` Print
rows — on their nearest Orca pages and sections (first-layer speeds under First layer speed,
scarf settings under Seam, combine-infill rows under Strength ▸ Advanced, support rows
under Support, wipe-tower acceleration under Prime tower, `print_sequence` and
`gantry_height` under Special mode, and so on). Process pages now hold 425 rows: 214
engine settings (169 from Orca's own row list plus 45 placed here) and the 211 disabled
Orca-only rows. Only the six `n/a` rows (per-object, project and engine bookkeeping) stay
unplaced; the layout test names those six one by one and the settings-page test now requires
zero applied settings unplaced instead of allowing 50.

**Preferences against NextLayer-Qt.** The old Preferences card was the settings this
application happened to have (seven themes, five status buttons) rather than Qt's dialog.
`PreferencesDialog.qml` has Viewport (build plate, grid, panel side, field of view),
Behaviour (re-slice on edit, status message, units), Presets from another slicer and
Updates, inside a 620-px modal with a scroll area, Done and a resize grip. The card now
follows it: a dim modal layer, header at sizeTitle 19 bold, the same groups and row copy,
Qt's 220/200 px sliders with 5 px track and 19 px knob, the `mm`/`inch` combo box, Done,
Escape to close and `ResizeGrip.qml`'s 16 px triangle over the floating-popup bounds.
Every control writes a real preference the moment it changes: `show_bed`, `show_grid`,
`field_of_view` (20–80°, default 45) reach `ViewportView`; `autoslice` makes
`SlicePanel` re-slice 900 ms after an edit once a plate has been sliced once, as Qt's
`autosliceDelay` does; `status_seconds` keeps its 2–20 s slider range; `units` converts
millimetre-valued settings rows and the transform card's move/cut fields at the editor
boundary while the engine, presets and projects stay millimetres; `panel_left` still
docks the panel live. "From a file…" and "From an install…" use the existing dialect
reader (`nextlayer_hfw::import::read` and the new `read_folder`, which walks a
configuration directory and reports each file it refuses) and report counts in the
dialog's own status line. The theme list and "Saved in …" footer are gone because Qt's
dialog has neither (File ▸ Theme remains). **Not built:** the Updates section — this build
has no updater and no update channel, and the machine is offline, so no button that cannot
work is drawn.

**Checked.** `cargo test -p nextlayer-hfw --lib`, `cargo test -p nextlayer-desktop`
(including the new inches, transform-unit, preferences-open/Escape and viewport-preference
tests), the filtered offline run, clippy, fmt; captures `/tmp/sidebar-support.png` (the
Support page with its added engine rows) and `/tmp/preferences-open3.png` (the reworked
dialog). The Qt dialog itself was compared against `PreferencesDialog.qml` and its
components, not a live Qt frame (no pointer can open it on this machine).

## D233 — OrcaSlicer's process panel: full editable row set and collapsible preset sections

**The correction.** D231 listed the 211 Orca-only rows but drew them as disabled
`not in this engine` placeholders, and D232 added 45 engine settings the same way: on
screen every page still read as a fraction of OrcaSlicer's panel. The owner asked for the
process sections to be Orca's and for every Orca setting to be present and usable. The
preset block was also still the Qt NextLayer order (Printer, Process, Filament) with flat
rows, where OrcaSlicer puts Printer, Filament, Process as three separate collapsible
sections.

**Settings coverage.** `assets/settings-layout.json` now places 32 more OrcaSlicer 2.5.3
rows found in the installed binary and its exported settings (`first_layer_print_sequence`,
`other_layers_print_sequence`, `has_scarf_joint_seam`, `start_end_points`,
`preferred_orientation`, `scan_first_layer`, the new prime-tower/wipe-tower switches,
support flush/bed/filter rows, G-code remap rows), on the pages Orca draws them. The process
layout is **457 rows**: 214 HFW surface rows (181 applied, 3 partial, 25 missing, 5 n/a) and
243 Orca-only rows (`assets/orca-extra.json`, now carrying each row's label, default, kind
and unit from the installed OrcaSlicer export). `SettingRow::is_editable` treats `missing`
and the new `orca` status as editable, so every row except the five `n/a` rows has the
panel's normal `− value unit +` / checkbox editor, shows Orca's default, and can be changed,
reverted and saved with its preset (`layout::tab_of` files Orca-only rows under Print /
Filament / Printer so `scope_values` includes them). HFW still ignores keys its own surface
does not know — its 374-setting surface is unchanged — so these are stored preset values
until HFW grows the corresponding behaviour; the panel no longer hides them behind
`not in this engine`.

**Sidebar.** `preset_block` now draws OrcaSlicer's three sections in Orca's order:
**Printer**, **Filament**, **Process**. Each has an icon-and-title header with a chevron and
its own action glyphs; pressing the header collapses or expands its body
(`Shell::preset_sections_open`). The bodies follow Orca: Printer is the printer combo with
a `Variant` cell for the nozzle diameter; Filament is the colour swatch, filament combo and
edit button; Process is the process combo with revert, search and object-list actions. The
three section headers are separate rounded cards over the sidebar's `surfaceContainer`,
matching the measured Orca capture `/tmp/orca-left.png`.

**Checked.** `cargo test -p nextlayer-hfw --lib` (layout counts, statuses, overrides),
`cargo test -p nextlayer-desktop --bin nextlayer-desktop` (316 passed, 3 ignored: settings
row editors for missing/orca rows, sidebar collapse click, stepper coordinates moved down
by the taller preset block), the filtered offline run, clippy and fmt; captures
`/tmp/nl-quality-v3.png`, `/tmp/nl-multi-v3.png`. Orca was inspected from its installed
binary, the exported settings and the existing sidebar capture; it was not opened again on
the owner's workspace.

## D234 — Internal bridge flow is a ratio, not a count

Use the existing decimal editor for `orca_internal_bridge_flow`. The integer
editor rejected fractional overrides and rounded their display. The row keeps
its unitless default and Process scope. The regression test types a fraction,
nudges it, checks the Process save values and rejects invalid text:
`cargo test --offline -p nextlayer-desktop internal_bridge_flow_keeps_fractional_process_overrides`.

This changes the editor, not the engine pin. A stored override does not prove
that the pinned engine applies separate internal bridge flow.

## D235 — Pin HFW f0eba23 and keep one editor per bridge or support setting

All seven direct HFW dependencies move together from `a8d314b` to `f0eba23`. Check the
resolved revision with `cargo tree --offline --locked -p nextlayer-desktop -i hfw-engine`.
The engine publishes `support_object_first_layer_gap` as free text under Engine. The existing
Process row has the numeric editor and the key used by saved presets. Keep that row and
take capability information from the engine rather than showing two controls.

Use HFW's explicit `native_for` mappings, not a general rule stripping `orca_`. They cover
bridge width and density, internal angle, flow and thickness, maximum bridge length,
normal support expansion, first-layer clearance and bottom interface spacing. Internal
bridge **density** is still preset-only. Expansion and maximum length accept decimals.
Layer YAML overrides with HFW's `with_base`, as for bundles, so a parent using another
spelling cannot silently win. The surface test counts distinct editors reached from
published names, since some applied aliases lack their own surface entry.

Checks: `cargo test --offline -p nextlayer-hfw --lib -- settings:: layout::` checks the
surface, the placement of each row and the resolved profile, including inherited bottom
depth. `cargo test --offline -p nextlayer-desktop bridge_and_support_overrides_survive_a_process_save`
exercises the Process save and reload with native keys, a fractional ratio and explicit zero.

For the offline run, Cargo's Git cache lacked the new revision. A temporary Cargo
directory source used the crates from `git archive f0eba23`, checked against the commit
rather than the adjacent working tree. No local source path is in the pin. Clippy also
required dropping a redundant slice conversion in the desktop frame reader.

A headless adapter check used HFW's `fixtures/overhang_span.stl` and the internal-flow
and clearance controls from its `scripts/test-hfw.fish`. Compare positive extrusion moves
under `;TYPE:Bridge` and `;TYPE:Internal bridge` with shared flow 0.9, then internal flow
0.8: only internal extrusion scaled (0.8/0.9). With XY spacing 1.5 mm and first-layer
expansion 2 mm, setting the first-layer gap to zero moved the support endpoints between
the posts outward by 1.5 mm on that layer only. The adapter verifier reported no errors
or warnings. YAML save/reload, `-1` resets against their controls and `HFW_THREADS=1`
versus `8` matched byte for byte. These checks did not exercise the live window.
