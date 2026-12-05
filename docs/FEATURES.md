# Feature inventory

`NextLayer-Rust-Pi-Agent-Start.md` §9 asks for a feature inventory: every feature
marked **implemented**, **in progress**, **not started**, **blocked** or
**intentionally excluded**, with evidence. This is that inventory. It also serves
as the opening half of Stage 8 ("replacement readiness"), which the brief gates on
a feature-by-feature comparison with the Qt application.

Rules for this file:

- A row earns **implemented** only if it was run and seen, not merely compiled.
  Where a test proves it, the test is named; where a screenshot proves it, the
  cockpit command is named.
- Evidence is a command or a path. "It works" is not evidence.
- Update a row when the truth changes, and say what changed in `DECISIONS.md`.
- Anything that is a *substitute* for what the Qt application has is called out in
  its row. The owner's requirement is parity, not an equivalent.

Last reviewed: 2026-12-05. Gate that day: `tools/nl-build gate` — fmt, clippy
`-D warnings`, **269 tests passing** (core 37, desktop 111, hfw 50, render 26,
viewport 45), measured with `cargo test --workspace`.

## Foundations (brief stages 0–6)

| Feature | State | Evidence |
| --- | --- | --- |
| Repository, workspace layout, docs | implemented | `crates/{nextlayer-core,hfw,render,viewport}`, `apps/nextlayer-desktop`, `docs/*.md` |
| GPUI-CE shell: header, panels, status | implemented | `tools/nl-cockpit start`, screenshot |
| wgpu viewport on GPUI's own device | implemented | `crates/nextlayer-render`, no second device; `viewport_view::tests` |
| Orbit / pan / zoom | implemented | middle drag, middle+shift drag, wheel (`viewport_view.rs`) |
| View presets, `F` frame, `P` projection | implemented | `nextlayer-viewport::camera` tests + toolbar chips |
| Import STL / 3MF / OBJ through HFW | implemented | `3DBenchy.stl` — 225 706 triangles, centred and dropped to Z = 0 |
| Selection by click, empty-click clears | implemented | `viewport_view::tests::an_import_is_one_undo_step` and picking rays |
| Move gizmo + grab-the-body drag | implemented | `viewport::gizmo::FreeDrag` |
| Numeric transform entry, snap | implemented | `transform_panel::tests` |
| Undo / redo, one step per command or drag | implemented | `document::tests`, `undo_depth` |
| Slice through HFW's Rust API, G-code verified | implemented | `nextlayer_hfw::slice`, 50 tests in `nextlayer-hfw` |
| Background slicing, progress, cancel, stale-by-revision | implemented | `slice_panel` ticker + `slice_...` tests |
| Toolpath preview: beads with HFW's widths, roles, layer range | implemented | `T`, `[`, `]`; preview tests |
| Presets: printer / process / filament from the Qt store | implemented | `~/.local/share/next-layer/presets/local/...` via `nextlayer-hfw::library` |
| Settings page over HFW's settings surface | implemented | 383 rows, search, locations, overrides reach the G-code |
| Project save / open (HFW 3MF) | implemented | `project.rs`, `.3mf` sniffed project-then-mesh |
| G-code export | implemented | file menu and panel, XDG portal |
| Bed frame (origin front-left, Z up) | implemented | D30 |

## Look and feel (owner's requirement: exactly like the Qt application)

| Feature | State | Evidence / gap |
| --- | --- | --- |
| Palette, type scale, metrics from Qt's tokens | implemented | `theme.rs` mirrors `Theme.qml` values |
| Docked sidebar: preset selectors, gear windows, settings page | implemented | screenshot, full size, workspace 8 |
| Plate toolbar over the viewport | implemented | `Plate 1 ⌄ · + copy delete · Slice plate ⌄ · Export G-code` |
| Build plate: rounded, chamfered, 4 mm, unlit top | implemented | `scene::push_bed`, `PLATE_*`; screenshot |
| **Plate artwork: grid texture, VORON logo, `Plate 1` label** | **not started** | needs the renderer's first texture path (UVs + sampler + WGSL branch + PNG decode). The Qt app loads `assets/bed/voron24_350_bed.png` and `voron24_350_plate.stl`; ours generates the shape and prints nothing |
| Settings rows as `− value unit +` steppers | not started | today they are text fields; Qt has steppers with the unit after the value |
| Applied / partial / missing marking per setting | not started | brief stage 7 item 4: the page lists everything HFW's surface exposes, but does not say which of them HFW honours or partly honours |
| Tool rail: Qt's full tool set | in progress | 6 buttons: move, drop-to-bed, duplicate, delete, frame, preview — Qt's rail carries far more (lay flat, orient, scale, supports, cut, colour, …) |
| `Slice plate ⌄` / `Export G-code ⌄` chevrons | in progress | the chevron draws; the menu behind it is not built |
| Plate selector lists plates | not started | one plate exists, so nothing to list |
| Top/bottom view legend | not started | — |
| Home and Device screens | intentionally excluded for now | they exist in Qt; not scheduled until the Model screen is at parity |

## Application behaviour (brief stage 7)

| Feature | State | Evidence / gap |
| --- | --- | --- |
| Multiple objects in one project | implemented | import adds; `document.add_placed`, `duplicate` |
| Object list, select, delete, duplicate | implemented | floating object card |
| **Multiple plates** | **not started** | `Document` holds one `Bed` and one object list; brief stage 7 item 1 |
| **Auto-arrange** | **not started** | `place_all_on_bed` drops them onto the bed but does not lay them out |
| Bed-boundary checks / off-bed warning | implemented | `objects_off_bed`, warning colour, `B` |
| Capability handling for unsupported settings | implemented | `nextlayer-hfw` settings surface reports what HFW honours |
| Project recovery from invalid files | in progress | typed errors; no recovery UI |
| Printer-host connectivity (Moonraker) | intentionally excluded for now | brief says "only after the core workflow is dependable" |
| Multi-monitor / high-DPI / Windows / macOS | not started | brief stage 8, after Linux is proven |

## What this inventory says to do next

The two largest holes are both inside the *Model screen*, which is what the owner
looks at every session:

1. **The plate prints nothing.** This is the single biggest visual difference from
   the Qt application and it is a renderer capability, not a layout tweak. It is
   also a prerequisite for every later texture: plate labels, object thumbnails on
   a Home screen, printed bed logos.
2. **Settings rows are text fields where Qt has steppers.** Smaller, but the
   settings page is the second-most-seen surface.

Everything else in the list is either a placeholder we already name honestly
(chevrons, plate list), a feature the brief deliberately defers (multi-plate is
stage 7 but the owner has asked for parity first, host connectivity, other
platforms), or large enough to deserve its own stage (Stage 8 comparison and
performance work, which this file has now started).
