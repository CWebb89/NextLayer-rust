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

**This file is the table, not the status.** Where the project is, what is broken and what is
next is `docs/STATE.md` — the gate number lives there and nowhere else, because repeating it here
is how two documents came to disagree. A row below is true as long as its evidence command still
passes; re-run the command rather than trusting the row.

**These three are the target and the route:**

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
| GPUI-CE shell: header, panels, footer, status | implemented | `tools/nl-cockpit start`, screenshot. Footer is Qt's 64 px row with the hairline, empty until a slice, then `~44 min · 8.9 g · 161 layers · … · ms` on the left and layer Z on the right (D71) |
| wgpu viewport on GPUI's own device | implemented | `crates/nextlayer-render`, no second device; `viewport_view::tests` |
| Orbit / pan / zoom | implemented | the reference's own buttons (`Viewport.qml`, and its `--input-test`): **left drag orbits** — over the plate or the model, and an object drags instead when the press lands on one — **right or middle drag pans**, **wheel zooms** at 0.88 a line; a left press that does not travel is a click. Orbit turns 0.4° a pixel, the reference's number, with its ±89° pitch clamp. `?` lists the gestures beside the keys (D108) |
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
| Preset lifecycle: save-as, save, rename, delete | implemented for own presets | Save-as writes a new YAML into `next-layer/presets/local/nextlayer-rust/` (never the Qt store, which keeps its own indexes); Save rewrites the preset in force in place, keeping its `from:` line; Rename writes the new file before removing the old; Delete removes it behind a second, confirming press. All four are refused for a preset this application did not write, and the dialog's Save/Rename/Delete do nothing in that state, as Qt disables them (`enabled: root.currentIsUser`). Proved by `a_preset_this_application_wrote_can_be_rewritten_renamed_and_removed`, `save_rename_and_delete_touch_only_this_application_s_own_presets`, `a_preset_that_ships_with_the_store_cannot_be_rewritten_or_removed`, and by the buttons' own pixels (D177). Not here: Share, Import, Compare, Add printer |
| Preset window: one per scope, from any gear | implemented | Each preset row's gear opens the settings window for *that* scope (Qt's openPresetEditor: SettingsPanel.qml:371/410/459): the scope's category strip with a dot per changed category, the change count and revert, a search field, and the scope's rows — Qt's presetPages + searchBox + SettingsTree. The docked column stays process-only, as Qt's does. Before D178 the Process gear re-pointed that process-only column and so did nothing. Proved by every_preset_gear_opens_that_scope_s_preset_window and by two captures (900x680 px of frame changes for each scope; the category row shifts the rows by its own height). Not yet: name field, Share, Import, Compare, Add printer, per-tool filaments, resize grip |
| G-code thumbnail: 48x48 and 300x300 blocks in OrcaSlicer's format | implemented | Written by the application when a plate is saved (`--slice --save-gcode` and the Save dialog): `; THUMBNAIL_BLOCK_START`, `; thumbnail begin WxH <payload bytes>`, base64 at 78 characters a line, `; ==`, `; thumbnail end`, `; THUMBNAIL_BLOCK_END` — byte for byte the shape of a file OrcaSlicer 2.5.3 wrote. The picture is RGBA with a transparent background, the plate's teal, the part fitted to 0.66 of the square; measured against that reference: 22.6 % coverage against its 22.2 %, 180x198 px box against its 183x198. Rendered by a software rasteriser in `nextlayer-render::thumbnail`, so the save path owns no GPU context. Comments only: `strip(saved) == result.gcode` holds in a test, so the file is still the text HFW's verifier accepted (D179). Not here: the toolpath instead of the models, and the filament's colour |
| Device: job control (pause, resume, cancel) | implemented | The Device panel's own three presses, off the window's thread like the refresh: `POST /printer/print/pause|resume|cancel` — Moonraker's verbs, the same ones Mainsail presses. Pause is drawn while the printer reports `printing`, Resume while it reports `paused`, and Cancel asks twice with a red second press because the job cannot be recovered. A printer that refuses is quoted in its own words (`Not printing` from Klipper) rather than reported as a failure; after any press the screen refreshes, because the numbers above it are stale by definition. `device pause|resume|cancel` drives the same path from the control channel. Proved by two tests against a stub Moonraker (the request line and the JSON content type; the refusal sentence; no socket when unconfigured) and by two captures, `printing` and `paused`, whose control rows differ (D180). Not here: emergency stop (Klipper `M112`), a job queue, start-from-the-list |
| Preview legend: Qt's columns and folds | implemented | The reference's card, column for column (`PreviewLegend.qml`): `</>` and the view picker at the head, `Line type | Time | % | Usage` (the time column 66 px, as Qt's is), one row per line type with a swatch, a hide/show press and an eye, `Options` as a fold holding travel, wipe, the retractions and the seam, and `Total estimation` under all of it. The Time column is each line type's own beads at the plan's own speeds — the numbers the file's `F` words carry (D179), summed, so the card and the G-code cannot disagree. `legend-options open|shut` drives the fold (D182) |
| Header: the product mark and the File menu's full set | implemented | The owner's artwork as the window's mark, left of the wordmark where Qt's lockup puts it: `tools/brand` reduces the 1536x1024 drawing to a 128x89 alpha mask (4 KB), and `brand.rs` tints it with the palette's `primary`, so the mark is one ink and that ink is the theme's — matugen included (D183). The File menu carries Qt's rows that do something: New plate, Home, Open, Save project, Export G-code, Send to printer, Printer setup, Preferences, Keyboard shortcuts, Theme, About, Quit; the ones with nothing behind them are listed in STATE rather than drawn disabled. Preferences is a real card (seven schemes, the toast's seconds, stored in ui.conf) and About prints the HFW pin read out of Cargo.lock (D184) |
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
| Settings page row: pages, change count, revert, search | implemented | one row as Qt's (`categoryRow`): the strip or the search field, then `N changed` + ⟲ + 🔍 (D74). The `list` glyph waits for the object drawer (stage 11) |
| Settings pages named after the print | implemented | `nextlayer_hfw::layout` reads `assets/settings-layout.json` (D72): 8 / 8 / 7 pages, 219 / 68 / 65 settings; the strip over the rows is the page row with a change dot per page |
| Row anatomy `− value unit +`, checkbox, `⟲` | implemented | Qt's 227 × 38 cell (D73): steppers for numbers, `mm or %` for unit-or-percentage, a 20 px square checkbox for booleans, `⟲` on any changed row. Enum rows stay text cells: HFW publishes no vocabulary |
| Applied / partial / missing marking per setting | implemented | `capability_badge` + `unavailable_text` (D61): `partial` tagged after the label and still editable, `missing`/`n/a` say "not in this engine" / "not applicable here". 309 / 6 / 57 / 11 rows; counts from an ignored test |
| Tool rail: Qt's full tool set | in progress | Qt's first group is complete — move, rotate, scale, face, each with its own transform card (D100, D140) — plus drop-to-bed, auto-orient, arrange, duplicate, delete, frame and preview. Still missing from Qt's thirteen: face, cut, measure, text, fuzzy, and the three paint brushes and the layer-height and calibration entries |
| Auto-orient (`autorenew`) | implemented | `nextlayer-core::orient` (D62): scores the overhang area then the height; 7 tests, and the Benchy tipped on its side comes back upright through the window |
| `Slice plate ⌄` / `Export G-code ⌄` chevrons | implemented | split pills with a divider; menus open under their own chevron (D60). `Slice all plates` is live (D79); `Send to printer…` is drawn disabled with its reason |
| Printer host: `Send to printer…` | intentionally excluded for now | brief stage 7 item 7; the menu entry says "no printer host yet" |
| Plate selector opens a plate menu | implemented | `✓ Plate 1 · size`, `Drop to bed`, `Arrange` live; `Add plate…` disabled with its reason (D64). Photographed with `cmd "menu plate"` |
| Every plate drawn in the viewport | implemented | four to a row, a bed-plus-40 mm step, the active plate at the origin and a number badge on each (D80). Qt's per-plate action decals and its double-click-a-bed switch are not drawn — the badge and the menu do both jobs |
| Plate furniture on its plane | implemented, look unverified | every plate carries its name above its back edge and Qt's six buttons in a column beside it, at Qt's `iconScale` sizes and `surfaceContainerHighest` fill (D83, D91). They are one picture per button in the plane (D94). Geometry compared against the Model reference frame (`/tmp/qt-model.png`): the six icons sit in a column down the plate's right edge and the name above the back edge in both. The **artwork** (Qt's `voron24_350_bed.png`) is the owner's to supply; until then the plate is flat |
| A project holds every plate, its lock and its bed | implemented | a zip of HFW projects with a `meta.json` plate list (D82); manifest version 2 adds each plate's bed (D97), and a version 1 file falls back to the printer profile. A bare single-plate project still opens |
| Plate options: rename / duplicate / lock / clear / delete | implemented | Qt's five rows in Qt's order (D81), with the lock enforced in the document and the rename in Qt's `textPrompt`. Every plate's name, lock and objects survive save and reopen (D82), and so does each plate's bed (D97) |
| Plate selector lists *plates* | implemented | the selector opens Qt's plate list — one row per plate, active marked, `Plate options…` under a rule (D70); `Add plate…` is live and switches to the new plate. `Slice all plates` runs every plate and the panel keeps a result per plate (D79) |
| Preview legend: one list, line types then the writer's moves | implemented | right column card, `min(430, 0.46 w)` (D75, D147): the sixteen line types in the reference's order and palette (`FeatureColors.hpp`), each row with `%`, `Usage` and a show/hide dot that redraws the beads without it; then the writer's own moves as the same kind of row — `travel`, `wipe`, `retract`, `unretract`, `seam` — with their count and dot. **Orca's table, not an Options group**: Qt's `PreviewLegend.qml` packages the same rows under a heading, Orca does not. Folded by default to the five line types that printed the most plus `Show all 21 ▾`; `legend-rows all|folded` addresses the fold. Totals are the footer's numbers. Overhang wall comes from the plan's measured overhang share, bottom surface from the profile's bottom layers; a wipe tower is never emitted (HFW has none) |
| Preview legend: view-type picker | implemented for 9 of 13 | `Feature type`, `Height`, `Line width` (D141), `Speed`, `Fan speed`, `Temperature`, `Flow` (D175), `Layer time`, `Layer time (log)` (D176) of Qt's 13 - every view type this engine can answer - on libvgcode's eleven-colour ramp, with a row per value the print has, two decimals and a unit exactly as the reference prints them (`30.00 mm/s`, `210.00 °C`, `4.00 s`), the log view on libvgcode's logarithmic scale, and a travel keeping the move-kind colour in every view but `Speed`. Values come from the writer's own plan (D174), so a band and the file's `F`/`M106`/`M104` words cannot disagree. Remaining: `Actual speed` and `Actual flow` are **HR-6** (post-limit numbers the plan does not compute), `Tool`/`Filament` are 0 for every move in a single-extruder engine |
| Layer slider: range, mode chip, two handles | implemented | right-edge 132 px column (D76): `RANGE / ALL / 1 LAYER` chip, accent segment between the handles, `Layer N` + cut height beside the upper knob; the renderer draws the band. No marker ticks: there is no layer-marker model yet |
| Moves slider: the cut layer's moves | implemented | bottom track `Move 40-120 / 371` (D77): two handles over the cut layer's moves, press or drag the nearer one; the renderer draws only that span of that layer. No per-move ticks (a texture at 371 moves) |
| G-code window | implemented | 330 px card under the legend (D78): numbered lines from the cut layer's `;LAYER_CHANGE`, boxed, footer `layer 60 · line 35683 of 70939`. The box marks the layer's marker, not the current move — HFW's result has no move→line map |
| Keyboard: one table, the keys, and the list of them | implemented | `keymap.rs` is the table: `Ctrl+O/S/E/N/Q`, `?`/`F1`, and the `File` menu shows each key from it; the `?` window draws it whole (D88). Both dispatchers read that table: the shell's keys and the viewport's (`D89`). No filter field yet (Qt's dialog has one) |
| Top/bottom view legend | not started | — |
| Home screen | implemented | D144/D145: hero copy, `Start` (New project / Open project / Open model), `Recently opened`, `This machine` (printer · process · filament), and `The rest of the stack` — a card for HFW and one for `layer`, each opening its repository. Still missing against Qt's `HomeView.qml`: a picture per recent file |
| Device screen | implemented, native | D148: Qt's chrome — address field, `Connect`, `Reload`, status dot and `PrinterLink`'s sentence — over the native panel (state, bed, nozzle, file, progress bar, the gcodes list with sizes). Empty state, error card with the transport's reason and `Try again`, five-second refresh on the background executor while visible. `cmd device`, `device connect HOST`, `device state`, `device close`. **The printer's own page is drawn inside the tab** by Chromium through CEF since D158 — build with `--features cef`, which needs the CEF distribution on the machine (`CEF_PATH`); without it the WebKit frame bridge (D152) is what runs. Proved by: `tools/nl-cockpit start --features cef`, `cmd device`, `cmd "page click 27 178"`, `cmd "page info"` → `now http://HOST/console` (a press delivered through CEF's own event API, Mainsail's router moved); captures `/tmp/screenshot-2026-12-09_cef-console-2.png`, `/tmp/cef-device2.png`. Since D161 a `select` the page opens is drawn over it and takes the press; since D169 the frame goes into one texture of the screen's own (a `state` command answers in 53 ms median with Mainsail at 11.5 fps); since D171/D172 `Printer's page` is one control that lists the front ends and navigates the page in the tab — no Chromium window exists; since D173 its second row is Layer, an **application** row, because Layer is Quickshell and cannot be a page. Still differs: `accelerated_osr` is not used — every frame is a bitmap copied through memory — and a window hidden behind another stalls about a second per present, which the ticker backs off on rather than avoids (D172). |

## Application behaviour (brief stage 7)

| Feature | State | Evidence / gap |
| --- | --- | --- |
| Multiple objects in one project | implemented | import adds; `document.add_placed`, `duplicate` |
| Object list as Qt's drawer | implemented | Qt's object drawer (D98): 386 px, toggled from the strip's `list` and `Ctrl+L`, rows with visibility, inline rename, size and position, and `Centre`/`Drop`/`Duplicate`/`Delete`; the corner card is Qt's `SelectionCard`. The selection is a set — Shift/Ctrl-click, `Ctrl+A`, and a drag, delete, duplicate, nudge or auto-orient acts on all of it as one undo step (D87) |
| Per-object settings and layer heights | implemented | Qt's `ObjectSettingsDialog` (D99) at 720 × 680: two tabs, a row per setting this engine lets an object override (54 keys from `Settings::per_object_keys`), the inherit/override toggle, "Drop every override", the kept-foreign-settings footer, and the layer-height band. It edits `ObjectSettings` in the document, which reaches HFW's plate and HFW's own project part — so a part's recipe survives save and reopen, and a Qt project's per-object data is no longer dropped. Still open: painting, per-volume overrides, the collapse chip and the row context menu |
| The project remembers its printer | implemented | `print_setup { printer, process, filament }` in the project's manifest (D101), as Qt's `PlateDocument` records it. Every save writes the names in force; opening chooses the presets the library has, names the ones it does not, and leaves the profile alone rather than slicing on a guess |
| Preview: beads read as printed lines | implemented | each bead is a **box** the width of its extrusion and exactly one layer tall, shaded with normals radial from its centre line — the reference's own construction (libvgcode's segment shader), and why a ribbon of 0.4 × 0.2 mm beads reads as a rounded line rather than as a stack of planks; one flat foot and one flat crest, so layers stack with no groove and no air, one lid where a chain really ends, and every bead drawn however short it is — a 0.05 mm corner chord is corner material, not a speck, and dropping it punched a hole with a cap either side at every corner of every layer (**D132**, **D133**). Chains step over the seam's own 0.02–0.05 mm reversal rather than capping it. Colour comes from the reference's own `FeatureColors.hpp`, and the light rig from its `toolpathLights()` (D113). Compared against OrcaSlicer 2.5.3's preview, sliced by libslic3r, at the same 0.2 mm/0.4 mm proportion — captures in D132. Still differs: no ambient occlusion, no seam markers |
| Zoom on the control channel | implemented | `zoom LINES` (D102). The scroll wheel is the only way near a part and nothing here can inject one, so every preview capture was the whole plate before this |
| Transform cards | implemented | Qt's `TransformPanel` (D100): one 300 px card, titled with the armed tool, showing rotate's three angles, scale's uniform factor or move's centre in X and Y, with `centre`/`drop` in its footer and Qt's `− value +` cells. Values come from the object, as Qt seeds them. The gizmo is drawn for the move tool only, which is Qt's own gate. Still missing: the cards for face, cut, measure, text and duplicate |
| Multiple plates | implemented | `Plate` owns its objects and its bed (D83/D91); the selector, the chrome on every plate, `Slice all plates`, per-plate results (D79) and per-plate beds in the file (D97) all follow from it |
| **Auto-arrange** | implemented | `nextlayer-core::orient::arrange` (D63): shelf packing, 2 mm gap, 4 tests; rail button + `arrange` command. One undo step for the lot (`Command::Batch`, D87) |
| Bed-boundary checks / off-bed warning | implemented | `objects_off_bed`, warning colour, `B` |
| Capability handling for unsupported settings | implemented | `nextlayer-hfw` settings surface reports what HFW honours |
| Project recovery from invalid files | in progress | typed errors; no recovery UI |
| Printer-host connectivity (Moonraker) | implemented, upload untested for print | steps (a)–(c) landed 2026-12-09: **send works against the owner's Voron 2.4** (4 300 162 bytes, sha256 equal both ways), with `Send to printer…` and `Send and print` as two export-menu rows, progress in the footer. Still to come: thumbnails (step d), and `Send and print` has never started a real job. Step (a): `printer.rs` stores host/port/kind/key at `0600` and reads Qt's status line verbatim over `ureq`, behind a `Transport` trait; ten tests, one of them against a stub server on `127.0.0.1:0`. `cmd "printer set HOST[:PORT]"` and `cmd printer` drive it. Still to come (b–d in `docs/STATE.md`): the Device screen, `Send to printer…` as a multipart upload, and G-code thumbnails |
| Multi-monitor / high-DPI / Windows / macOS | not started | brief stage 8, after Linux is proven |

## What this inventory says to do next

Not this file's job — `docs/STATE.md` holds the next piece of work and its acceptance. What the
table says is where the holes are, in its own words: **a sliced file reaches a printer and its page
is drawn in the tab** (D148, D158-D173), but the file carries **no G-code thumbnail** and the window
has **no job control**; the **tool rail draws 4 of Qt's 13**; **presets are read-only**; and the
legend offers **9 of Qt's 13 view types** - feature type, height, line width, speed, fan speed,
temperature, flow, layer time and layer time (log) (D141, D175, D176) - which is every one this
engine can answer; the other four are HR-6 (Actual speed, Actual flow) or constant in a
single-extruder engine. On the engine side every request this application made is closed (HR-1 to HR-5); what
HFW still knows about is its own `docs/BUGS.md`, and none of it is application work.
