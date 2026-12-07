# ARCHIVED — NEXT-PHASE: the work packages of 2026-12-05

> **Archived.** Every work package here is landed or superseded; what is still open moved to
> `docs/PARITY-PLAN.md`, and what is true *now* is `docs/STATE.md`. Kept because the findings
> (`F-nn`) and the owner decisions (`OD-n`) are cited from `DECISIONS.md`.

# NEXT-PHASE — work packages for NextLayer-Rust

Drop at `docs/NEXT-PHASE.md`. Static review of `main` (HFW pin `5502f46`) against the Qt tree `CWebb89/NextLayer`. Not built or run by the reviewer: every claim below is from reading source, so each WP starts by re-checking its own evidence.

Grep keys: `WP-nn` work package · `F-nn` finding · `OD-n` owner decision · `HR-n` HFW request.

## Session prompt (paste into Pi, change only the WP id)

```
Read AGENTS.md, then docs/NEXT-PHASE.md.
Do exactly one work package: WP-01. Nothing else.
Follow "Rules for every WP". Re-check the WP's evidence in the source before editing.
Read big files with grep -n and sed -n ranges. Never cat shell.rs, slice_panel.rs,
viewport_view.rs or docs/DECISIONS.md whole.
Finish with tools/nl-build gate, a cockpit capture if any UI changed, and the report format below.
Stop when Done-when passes. Do not start the next WP. Do not commit or push.
```

## Status — what of this document has landed

Written 2026-12-05 as a static review; updated as work packages land. `docs/DECISIONS.md` is the
record of *why*; this is the record of *what*.

| WP | state | where |
| --- | --- | --- |
| WP-01 Hygiene | **landed** | D84 (no machine paths, `tools/docs-index`, CI, README), D85 (AGPL-3.0-or-later) |
| WP-02 Split `shell.rs` | **part landed**: the file is a directory | D86 — `shell/` with one file per region. Remaining: `components/range_slider.rs` (F-07), `commands.rs` for `execute` (F-06), `components/anchor.rs` (F-08), tests beside their code |
| WP-03 `tools/nl-parity` | not started | — |
| WP-04 Persistent GPU meshes | **landed** (D92); WP-04b open | objects are an `Arc<ModelMesh>` per object plus a 128-byte uniform, uploaded once: `build_scene` 7.5 → 0.01 ms and 28 MiB → 59 KiB + 256 B per drag frame. Left: indexed vertices and the normal from screen-space derivatives (WP-04b), and caching the stage geometry so a rebuild writes 256 B and not 59 KiB |
| WP-05 Instanced toolpath | not started | F-10 |
| WP-06 One keymap | **landed** | D88 (the table, the shell's keys, the `?` window), D89 (the viewport reads the same table). F-14's "hard-coded match" is gone; the two *key choices* (`P` vs Qt's `O`, `T` vs `Space`) are still the owner's call, as OD-2/OD-3 are |
| WP-07 Multi-selection | **landed**, minus the rectangle | D87 (F-13, and F-16 by the same `Command::Batch`) |
| WP-08 Undo granularity and slice cancel | F-16 landed with WP-07; **F-17 is blocked on the engine** | HFW's `slice_using_with_progress` cancels between objects only, so a one-object plate cannot be cancelled mid-slice — that needs an HR-n, not app work |
| WP-09 Parity stages | 9a–9d landed; 9e (tool rail) not started | most of Qt's 13 tools cannot be driven yet. The bed chrome is one picture per button now (D94: fill, border and glyph in one quad, hover fill tinted in the plane) and the camera cluster is Qt's corner card. Still open there: a `danger` hover, the `filled` lock glyph, and one rasterisation size. The hints are D95 |
| WP-10 Beyond Qt | not started | — |
| WP-11 Tooltips | **landed** | D95 — `apps/nextlayer-desktop/src/tooltip.rs` is Qt's `components/Tooltip.qml`: one `{control, shown}` state per entity, a 450 ms timer off the background executor, and the box drawn as a child of its own control (no popup, no hitbox, so a press goes through it). 23 hints on a one-plate window from three attach points — `icons::rail_button`, the camera card, the plate chrome. Hints are Qt's strings with the shortcut read from `keymap`, so the bracket says `P` and `T` (OD-2, OD-3), and `Reset view` has none. `hover <control>` on the control channel raises a hint through the same timer a real hover starts, which is how the delay and the placement were photographed. Still differs: 450 ms everywhere (Qt overrides 400 on the plate's name, 500 on its buttons), a wrapped hint's height is estimated, clamping only where layout knows the room, and no hints on the settings rows (they carry visible labels) |
| WP-12 The close guard | **landed** | D96 — `Document::modified()` from two counters (a rename moves `metadata`, not `revision`), Qt's card in `shell/close_guard.rs`, and `Window::on_window_should_close` as Qt's `CloseGuard` filter: a clean document closes, a dirty one asks, and a second close request while the card is up is the discard. Quitting — `Ctrl+Q` and the channel's `quit` — asks too. `close-guard save|discard|cancel` and `modified`/`close-guard` in `state` are how it is answered without a pointer. Still differs: the card's `S`/`D`/`Esc` are wired but unphotographable here, and "Save and close" with no file yet opens the native dialog, which cannot be driven headlessly |
| WP-13 The bed in the project file | **landed** | D97 — manifest version 2 writes each plate's `{width_mm, depth_mm, margin_mm}`; version 1 files still open and fall back to the printer profile (which is what they were written from), and a higher version is refused by number. Also fixed the latent fallback: `load_plates` read the bed *after* clearing the plate list, so every opened project used to take 220 mm whatever the profile said. With D96 the bed is now part of "the file would differ". Still differs from Qt: Qt writes no bed (its plates take the printer profile) but it does write the printer/process/filament names, which our file does not — that is the next gap |
| WP-14 The object drawer | **landed** | D98 — Qt's `ObjectListPanel` at 386 px beside the rail, toggled from the strip's `list` button and `Ctrl+L`, with `Object.visible` under it (`Document::set_visible`, HFW's `enabled`, so a hidden part is not drawn, not picked and not printed — and *is* kept in the file, unlike Qt which drops it). Also `rename_object`, `centre_selection`, and the corner card turned back into Qt's 300 px `SelectionCard`. Verified with `objects-panel`/`visible`/`rename-object`/`centre` on the channel. Still open there: volume rows, the collapse chip, the row context menu, Shift range-select, and per-object settings — which is the next WP and the last place the app silently drops a Qt project's data |
| WP-15 A part's own print recipe | **landed** | D99 — `nextlayer_core::ObjectSettings` (overrides, layer heights, kept foreign settings) on every object and on `LoadedObject`, one `Command::SetObjectSettings` per edit, `Document::set_layer_height_band` mirroring Qt's `setLayerHeightRange`, and the adapter applying all three to HFW's plate and reading them back through `key_value`. **The project format did not change** — HFW's own part already stored `<setting>`, `<layer>` and `<foreign>`, so a Qt project's per-object data now survives a save here instead of being dropped. Qt's `ObjectSettingsDialog` at 720 × 680 with its two tabs, the inherit/override toggle, "Drop every override", the foreign-settings footer and the band; `Ctrl+Shift+P`, a `tune` button in the drawer's title row, and `object-settings`/`object-setting`/`object-reset`/`object-band`/`object-uniform` on the channel. Done-when measured on the Benchy: 161 → 234 layers at 0.12 mm in a band, 158 at 0.40 mm, and 3.33 → 6.66 m filament for a per-object infill density |
| WP-17 The project remembers its printer | **landed** | D101 — `PrintSetup { printer, process, filament }` in the manifest (version 3; older files read back `None`), written by every save, read back with the plates as `OpenedProject`, and adopted on open by the slice panel: a preset the library has is chosen, one it does not is named on the status line and nothing is forced. Measured by saving on one machine, switching to another and reopening: the file's machine comes back, the toast says `set up for …`, and the document is still unmodified |

## Rules for every WP

- R1 One WP per session. Smaller than asked is fine; larger is not.
- R2 First commands: `git status`, `git branch --show-current`. Preserve uncommitted work.
- R3 No stubs, no placeholder buttons, no menu entries that do nothing. A feature that cannot be finished is left out and recorded in `docs/DECISIONS.md` (new `D` entry, never a rewrite of an old one).
- R4 Iterate with plain `cargo check/test -p <crate>`. Run `tools/nl-build gate` once at the end.
- R5 A UI change is not done until `tools/nl-cockpit shot` was taken and described from what is in the image.
- R6 Every number quoted in a report or doc names the command that produced it.
- R7 Qt is the reference, not a source. Never copy QML or C++ (AGPL). Mirror token values and structure only.
- R8 Never edit HFW from here. Missing engine API → append an `HR-n` entry to `docs/HFW-REQUESTS.md` with the exact signature wanted, who calls it, and the current workaround.
- R9 No new dependency without a one-line reason in the commit message and a check that it matches wgpu 29 / gpui-ce 0.3.0.
- R10 Report format: `Changed` (files) · `Evidence` (commands + outputs) · `Still differs` · `Decisions recorded` (D-numbers).

## Findings (evidence the WPs act on)

| id | finding | where |
| --- | --- | --- |
| F-01 | No `LICENSE` file, no `license` field in any `Cargo.toml`, public repo | repo root |
| F-02 | Machine paths in tracked files, against AGENTS.md's own hygiene rule | `apps/nextlayer-desktop/src/control.rs:449,451` · `crates/nextlayer-hfw/src/toolpath.rs:336` · `picker.rs:241` · `docs/DECISIONS.md:865` · `docs/QT-PARITY-SPEC.md:41` |
| F-03 | README says "Stages 1–8 complete"; `FEATURES.md` says 9a–9d landed | `README.md` vs `docs/FEATURES.md` |
| F-04 | `docs/DECISIONS.md` is 144 KB, docs total 312 KB; a small-context agent cannot load them | `docs/` |
| F-05 | No CI | no `.github/` |
| F-06 | `shell.rs` is 4,478 lines (Qt's `main.qml` is 2,763); `Shell::execute` is ~510 lines with 43 command arms (3067–3580); `slice_panel.rs` 3,078; `viewport_view.rs` 2,565 | `apps/nextlayer-desktop/src/` |
| F-07 | Layer slider and moves slider are two hand-written copies of the same widget: `layer_at/handle_at/handle_top/progress_pair` vs `moves_x/move_at/moves_handle_at`, `preview_layer_slider` ~265 lines, `preview_moves_slider` ~165 lines. Qt has one `RangeSlider.qml` | `shell.rs:819–905, 1184–1616` |
| F-08 | Six `Rc<Cell<Option<Bounds>>>` anchor cells hand-wired on `Shell` | `shell.rs:177–243` |
| F-09 | Every object is re-transformed on the CPU into a fresh vertex list on every scene rebuild. A body drag sets `scene_dirty` on every mouse move (`continue_left_drag`), so a Benchy (225,706 triangles = 677,118 vertices × 44 B ≈ 29.8 MB) is rewritten and re-uploaded per mouse event | `viewport_view.rs:414–494, 767–792` · `scene.rs:305–335` |
| F-10 | A toolpath bead is 3 quads × 6 vertices × 44 B = 792 B on CPU and GPU. Benchy's 54,193 moves ≈ 42.9 MB rebuilt and re-uploaded on every layer-slider tick, moves-slider tick and legend toggle. A 1M-move print ≈ 792 MB | `scene.rs:353–383` (`push_toolpath_view`, `push_bead`, `push_quad`) |
| F-11 | `Object.mesh: ModelMesh` is owned, not `Arc`; `Document` has no `Arc`/`Rc`. A slice snapshot (`document.clone()`) copies every mesh | `nextlayer-core/src/document.rs:41–49` · `mesh.rs` |
| F-12 | Meshes are stored as 3 vertices per triangle with a normal per vertex; HFW's mesh is indexed | `nextlayer-core/src/mesh.rs` |
| F-13 | Selection is `Option<ObjectId>`; Qt has Ctrl/Shift/marquee multi-select and `Ctrl+A` | `document.rs:209` vs QT-PARITY-SPEC "multi-select" |
| F-14 | Key handling is a hard-coded `match`; Qt's table drives both keys and the `?` window. Deviations from the spec: ortho is `P` (Qt `O`), preview toggle is `T` (Qt `Space`), arrow keys nudge the object (Qt: `↑`/`↓` step a layer), no `R`, `Return`, `Ctrl+N/O/S/E/A` | `viewport_view.rs:896–975` vs spec "The full shortcut table" |
| F-15 | Behaviour contract says left drag orbits always, moves an object only with Move armed, middle/right pans. Code does the opposite: body drag moves, middle orbits, shift+middle pans | `viewport_view.rs:706–880` vs spec "Behaviour contract › Viewport" |
| F-16 | Arrange undo takes back one object per press (FEATURES "Auto-arrange") | `FEATURES.md`, D63 |
| F-18 | Nothing tracked whether the document matched its file: `Command::Quit` and `Ctrl+Q` quit outright, and the compositor's close went straight through, so edits could be lost without a word. **Closed by D96** | no dirty flag anywhere in `apps/nextlayer-desktop/src` |
| F-17 | Slice cancel only acts between objects: a single-object plate cannot be cancelled for the whole slice (6 s release, 49 s unoptimised per Cargo.toml note) | `slice_panel.rs:908–960`, D32 |
| F-18 | Enum settings are text cells because HFW's surface carries no vocabulary | `FEATURES.md` row "Settings rows as Qt draws them" |
| F-19 | G-code window boxes the layer marker, not the current move: HFW's result has no move→line map | `FEATURES.md` "G-code window" |
| F-20 | Tool rail has 8 buttons; Qt has 13 in 5 groups | `FEATURES.md`, spec "Tool rail" |
| F-21 | Plate artwork absent by design (AGPL image); plate renders flat until the owner copies a PNG | D58 |

## Owner decisions (agent must ask, not choose)

- OD-1 Licence for this repo. HFW is `MIT OR Apache-2.0`; the Qt repo is AGPL-3.0-or-later. F-01.
- OD-2 Left-drag semantics. Spec (Qt): orbit always, move only with Move armed. Current: drag moves the body. F-15. Whichever is chosen goes into `DECISIONS.md` and the spec in one entry.
- OD-3 Arrow keys: spec says layer step in preview. Keep object nudge only while Move is armed in model mode? F-14.

## WP-01 Hygiene — S

Goal: a clone is publishable and an agent can navigate the docs without loading them.

1. Ask OD-1. Then add `LICENSE`, `license = "…"` under `[workspace.package]`, `license.workspace = true` in each crate.
2. Remove every F-02 path. Tests that need the Benchy read `NEXTLAYER_TEST_BENCHY`; unset → test returns early with an `eprintln!` saying why. Docs use `$HOME`.
3. `.github/workflows/ci.yml`: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`. Start with the four library crates; add `nextlayer-desktop` only if `gpui-ce` `test-support` builds on `ubuntu-latest` after installing the packages it asks for. If it does not, the workflow says so in a comment-free `name:` and the gate stays local for that crate.
4. Rewrite `README.md` to ≤ 80 lines from `FEATURES.md` (current stage, controls, build, layout). Delete the stage-by-stage prose.
5. `tools/docs-index`: prints `D<n> | <title> | <line>` for every `## D<n>` in `DECISIONS.md` plus every `##` heading of the other docs to `docs/INDEX.md`. Add to AGENTS.md: "grep docs/INDEX.md, then `sed -n` the range; do not read DECISIONS.md whole."

Done-when: `git grep -nE '/home/[a-z]+' -- . ':!Cargo.lock'` is empty; `cargo metadata` shows a licence on every package; CI green on a pushed branch (owner pushes); `docs/INDEX.md` lists every `D` number and `wc -l README.md` ≤ 80.

## WP-02 Split `shell.rs`, extract a component kit — M, pure refactor

Goal: no behaviour change; the file layout mirrors Qt's `views/` and `components/`.

- `apps/nextlayer-desktop/src/shell/` with `mod.rs` (struct, `new`, `Render`), `header.rs`, `sidebar.rs`, `plate_toolbar.rs`, `tool_rail.rs`, `preview_chrome.rs` (legend, gcode window, right column), `menus.rs` (file, split, preset, plate popups), `footer.rs`, `commands.rs` (`execute`, grouped into `plate_`, `preset_`, `slice_`, `view_` handlers; the match arms only dispatch).
- `components/range_slider.rs`: one two-handle slider parameterised by orientation, used by both the layer and moves sliders. The pure maths (`layer_at`, `handle_at`, `progress_pair`, `moves_x`, `move_at`) moves with its tests. Match Qt's `RangeSlider.qml` anatomy; values from `QT-PARITY-SPEC.md` "Measured geometry".
- `components/anchor.rs`: one `Anchor` type replacing the six `Rc<Cell<Option<Bounds>>>` fields.
- Move each test next to the code it tests. Test names stay identical so `cargo test` diff is a pure move.
- One file per step; `cargo check` after each.

Done-when: test count before = after (`cargo test --workspace 2>&1 | grep 'test result'`, numbers equal to the count in FEATURES.md); `tools/nl-cockpit shot` before/after byte-identical on the same model and preset; no file in `shell/` over 900 lines; `execute` ≤ 60 lines.

## WP-03 `tools/nl-parity` — M

Goal: "looks the same" becomes a number, not an opinion.

- One command renders the Qt reference frame (the two commands in `QT-PARITY-SPEC.md` "How to produce the reference frames") and the Rust frame for the same model, preset and mode, same pixel size, and writes `/tmp/parity/{qt,rust,side,diff}.png`.
- Region report from the "Measured geometry" table: header, sidebar, tool rail, toolbar, viewport, right column, footer. Per region: mean absolute difference and the bounding box of pixels differing by more than a threshold. Output is one line per region, sorted worst first.
- If the Rust app has no offscreen shot, add `--smoke --shot <png>` to `nextlayer-desktop` (Qt has it). Investigate whether `gpui-ce` can render a window to an image headlessly; if not, record that in `DECISIONS.md` and capture the live window at the same size as Qt's.
- Region thresholds live in a data file, not in code.

Done-when: running it on Model and Preview mode prints the region table; a deliberately moved element (change a metric by 8 px) shows up in the right region.

## WP-04 Persistent GPU meshes — M (F-09, F-11, F-12)

Goal: dragging a Benchy does no per-vertex CPU work.

- `nextlayer-core`: `Object.mesh: Arc<ModelMesh>`. Fix call sites. `Document::clone` becomes cheap; the slice snapshot stops copying meshes.
- `nextlayer-render`: per-object GPU vertex buffer uploaded once per object (keyed by `ObjectId` plus mesh pointer identity). Per draw: a uniform with `model: mat4x4`, `normal_matrix` (mat3 padded to 3×vec4) and `tint: vec3`. Dynamic-offset uniform buffer or storage buffer indexed by instance; pick one and record why in `DECISIONS.md`.
- `Scene` keeps stage, grid, axes, bed (static) and overlay lines (gizmo). Objects leave `Scene::mesh`.
- Placement preview during a drag and the selection/off-bed tint change the uniform only. `scene_dirty` is not set for them.
- Add a counter on `Renderer` (`mesh_uploads`) and a test: after loading one object, 30 simulated drag moves leave `mesh_uploads` at 1.
- Add an ignored timing test, same style as `time_benchy` in `nextlayer-hfw`, printing the old path's cost (`push_mesh` over the Benchy) so the before number is on record.
- Follow-up WP-04b, separate session: store indexed positions plus `u32` indices and compute the flat normal in the fragment shader from `cross(dpdx(world_pos), dpdy(world_pos))`. Removes the normal attribute and shares vertices. Needs a handedness test against the current lit result.

Done-when: `build_scene` no longer calls `push_mesh` for objects; the counter test passes; a body drag capture through `nl-cockpit` looks identical to before (WP-03 diff, objects region); gate green.

## WP-05 Instanced toolpath renderer — L (F-10)

Goal: scrubbing a slider, toggling a legend row or moving the cut layer writes a uniform, never rebuilds geometry.

- Instance record per move, ~48 B: `start: vec3`, `end: vec3`, `width_start`, `width_end`, `height`, `role: u32`, `layer: u32`, `move_in_layer: u32`. Built once when a slice result arrives (`Toolpath` changes), not per frame.
- Vertex shader reconstructs the same 3 quads as `push_bead` from `vertex_index` (0..18). `push_bead` stays as the CPU reference.
- Rust function `bead_vertex(instance, index) -> MeshVertex` mirrors the WGSL line for line; a test compares it to `push_bead` for tapered, closed and zero-length beads. The WGSL is checked by review against that function.
- Uniforms: `first_layer`, `last_layer`, `role_mask: u32`, `cut_from`, `cut_to`, `has_cut`. A culled instance emits a position outside clip space. Semantics identical to `push_toolpath_view` (layer by index range, role mask, cut applies only to the last layer).
- `ToolpathView` keeps its fields; the viewport writes them into the uniform.
- Remove `push_toolpath*` only after the equivalence test is green. Keep `push_bead` under `#[cfg(test)]`.

Done-when: Benchy preview memory drops from ~42.9 MB to ~2.6 MB (measure with a counter on the instance buffer length, quote the command); the equivalence test passes; layer-slider drag does not call `upload_scene` (counter test); preview captures before/after match in the WP-03 diff.

## WP-06 One keymap — M (F-14, F-15; needs OD-2, OD-3)

- `keymap.rs`: a static table `Binding { keystroke, action, group, label, modes }` with the Qt contents from "The full shortcut table", restricted to actions that exist today (R3). Bind with GPUI-CE's keymap/actions instead of the hand-written `match` in `handle_key`.
- The `?` window is generated from the same table, filterable by text.
- Tests: every table row dispatches to a handler; every handler reachable by key appears in the table; no two rows share a keystroke in the same mode.
- Apply the spec's keys: `O` ortho, `R` reset camera, `Space` model↔preview, `↑/↓` layer step in preview, `Ctrl+A`, `Ctrl+N/O/S/Shift+S/E` where the action exists, `Return` slice (not while a text field has focus).
- Apply OD-2 and OD-3 as decided, update the spec and `README` controls in one `D` entry.

Done-when: `?` lists every binding; a test enumerates the table; `nl-cockpit` exercises each key (the spec's own Definition-of-done step 4) and the report lists any key still missing.

## WP-07 Multi-selection — M (F-13)

- `Document.selection` → ordered set plus anchor id. Keep `selection() -> Option<ObjectId>` as "primary" so existing callers compile; add `selected() -> &[ObjectId]`.
- `Ctrl`-click toggles, `Shift`-click extends from anchor, marquee on empty space (after OD-2), `Ctrl+A`.
- A drag moves every selected object by one delta; commit is one command.
- Object card shows the count badge (spec "Object card"); transform panel shows `—` for fields that differ.
- Delete, duplicate, arrange act on the set.

Done-when: tests for each gesture; one `Ctrl+Z` undoes a group move; capture of three selected objects.

## WP-08 Undo granularity and slice cancel — S/M (F-16, F-17)

- `Command::Batch(Vec<Command>)`; arrange, group move, duplicate-selection use it. One undo step each. Test: arrange 4 objects, one undo restores all four.
- `HR-1` to HFW: progress and cancellation callback inside one object's pipeline (per layer, or per stage with a fraction), so a single-object slice can be cancelled and report real progress. Until then the panel keeps elapsed seconds and the Cancel button says why it waits (a visible label, not a tooltip).

Done-when: arrange test passes; `docs/HFW-REQUESTS.md` contains HR-1 with the signature.

## WP-09 Parity stages, in `docs/PARITY-PLAN.md` order — L, one sub-stage per session

Order: 9e tool rail (draw only tools that work, 5 groups with dividers) → 10 multi-plate (`struct Plate`, per-plate objects/lock/toolpath, unsaved-changes guard, `Ctrl+O/S` as keymap actions) → 11 object drawer (D98), per-object override dialog (D99), rotate/scale cards → 12 G-code thumbnails and Moonraker upload → 13 Home, Welcome, preset editor windows, foreign preset import → 14 calibration (only on the owner's word).

Each sub-stage: read the matching `QT-PARITY-SPEC.md` section and the QML named in it, build with the WP-02 components, capture with WP-03, record what differs in `DECISIONS.md`.

## WP-10 Beyond Qt — pick one per session, in this order

1. Preview colour modes: feature type (exists), speed, flow, width, layer height, layer time, fan, temperature, with a scale legend. Per-move values come from HFW's `Job`; add them to the instance record from WP-05. Missing fields → `HR-2`.
2. `HR-3`: move→G-code-line map in the slice result; the G-code window then boxes the current move (F-19).
3. `HR-4`: closed vocabularies (`allowed_values`) in HFW's settings surface; enum rows become combos (F-18).
4. Stepper wheel and `↑/↓` stepping, commit on focus loss (`FEATURES.md` "not started").
5. Settings rows grow with their label instead of a fixed 40 px pitch (`FEATURES.md` 9c "Still different").
6. Per-phase slice progress and ETA once HR-1 lands.
7. Project recovery UI for invalid files (`FEATURES.md` "in progress").
8. BVH over each mesh for picking, then hover highlight and the measure tool (needs only rays).
9. Headless golden-image tests from WP-03 run in CI.
10. HiDPI, multi-monitor, then Windows and macOS CI jobs (brief stage 8).

## HFW requests index

`docs/HFW-REQUESTS.md`, one block per request: `HR-n` · wanted signature · caller · workaround today · evidence.
HR-1 in-object progress/cancel · HR-2 per-move speed/flow/fan/temp in `Job` · HR-3 move→line map · HR-4 setting vocabularies.
