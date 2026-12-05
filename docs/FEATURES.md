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
`-D warnings`, **298 tests passing** (core 52, desktop 121, hfw 50, render 30,
viewport 45), measured with `cargo test --workspace`.

**This file is the state. These three are the target and the route:**

- `docs/QT-PARITY-SPEC.md` — what the Qt NextLayer *is*, exactly: measured geometry,
  token values, control anatomy, behaviour per surface, the full shortcut table, and
  the commands that produce the two reference frames.
- `docs/HARVEST.md` — what is worth taking out of the Qt repository (data, artwork, its
  own freestanding Rust) and what is not, with what HFW already covers.
- `docs/PARITY-PLAN.md` — the order to close the gap in, by visible difference per hour.

The Qt application is the reference, not the destination — `DECISIONS.md` D56.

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
| Docked sidebar: Printer / Process / Filament rows, a gear each | implemented | D66; the row is labelled "Printer", the store's kind stays `machine` |
| Docked page is **process only**; filament and printer live in the gear windows | implemented | D66; the location strip was deleted, matching `SettingsPanel.qml` |
| Process category strip above the rows, dot per changed category | implemented | `category_strip` (D67): chips from the visible rows, a press scrolls to the section, the current one is highlighted |
| Plate toolbar over the viewport | implemented | `Plate 1 ⌄ · + copy delete · Slice plate ⌄ · Export G-code` |
| Build plate: rounded, chamfered, 4 mm, unlit top | implemented | `scene::push_bed`, `PLATE_*`; screenshot |
| Plate artwork: a bed picture on the plate's top face | implemented | `plate_asset.rs` + UVs + `mesh.wgsl` sampling; drop a PNG in `~/.local/share/nextlayer-rust/bed/` (D58). Verified with a 4-quadrant image: each colour on its designed corner |
| The artwork image itself (grid, VORON mark, `Plate 1` label) | not started | not ours to ship: the Qt app's `voron24_350_bed.png` is AGPL. The owner copies a picture in; until then the plate is flat |
| Settings rows as `− value unit +` steppers | implemented | `stepped()` + `SettingsPage::bump` + `step_button` (D59); increment = decimals shown, floored at 2; unit kept through a step; only steppable kinds get buttons |
| Stepper parity detail: wheel / Up-Down stepping, commit on focus loss | not started | D59 names them; Return already commits |
| Applied / partial / missing marking per setting | implemented | `capability_badge` + `unavailable_text` (D61): `partial` tagged after the label and still editable, `missing`/`n/a` say "not in this engine" / "not applicable here". 309 / 6 / 57 / 11 rows; counts from an ignored test |
| Tool rail: Qt's full tool set | in progress | 8 buttons: move, drop-to-bed, auto-orient, arrange, duplicate, delete, frame, preview — Qt's rail carries more (scale, supports, cut, colour, …) |
| Auto-orient (`autorenew`) | implemented | `nextlayer-core::orient` (D62): scores the overhang area then the height; 7 tests, and the Benchy tipped on its side comes back upright through the window |
| `Slice plate ⌄` / `Export G-code ⌄` chevrons | implemented | split pills with a divider; menus open under their own chevron (D60). `Slice all plates` and `Send to printer…` are drawn disabled with their reason |
| Printer host: `Send to printer…` | intentionally excluded for now | brief stage 7 item 7; the menu entry says "no printer host yet" |
| Plate selector opens a plate menu | implemented | `✓ Plate 1 · size`, `Drop to bed`, `Arrange` live; `Add plate…` disabled with its reason (D64). Photographed with `cmd "menu plate"` |
| Plate selector lists *plates* | not started | one bed per document: the list would be a list of one. Multi-plate is a core change, not a menu change |
| Top/bottom view legend | not started | — |
| Home and Device screens | intentionally excluded for now | they exist in Qt; not scheduled until the Model screen is at parity |

## Application behaviour (brief stage 7)

| Feature | State | Evidence / gap |
| --- | --- | --- |
| Multiple objects in one project | implemented | import adds; `document.add_placed`, `duplicate` |
| Object list, select, delete, duplicate | implemented | floating object card |
| Multiple plates | in progress | step one is in (D65): `PlateId`, `plate_name`, rename, shown by the selector and the menu. Step two is moving `objects`/`bed` into `struct Plate` — a document-model change, not a menu change |
| **Auto-arrange** | implemented | `nextlayer-core::orient::arrange` (D63): shelf packing, 2 mm gap, 4 tests; rail button + `arrange` command. Undo takes back one object per press |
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
   a Home screen, printed bed logos. In flight (`plate_asset.rs`); stage 9a.
2. **Settings rows are text fields where Qt has steppers**, and the page topology is
   the engine's categories where Qt has 8 / 8 / 7 pages named after the print. The
   settings page is the second-most-seen surface and this is its whole look; stage 9c.

A third, found by measuring the reference frame rather than reading it: **the Qt
application has a 64 px footer in every mode** and we removed ours on a misreading.
Stage 9b, `DECISIONS.md` D57.

Everything else in the list is either a placeholder we already name honestly
(chevrons, plate list), a feature the brief deliberately defers (multi-plate is
stage 7 but the owner has asked for parity first, host connectivity, other
platforms), or large enough to deserve its own stage. `docs/PARITY-PLAN.md` is where
the remaining rows turn into stages 9–14.
