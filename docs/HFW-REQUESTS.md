# Requests to the engine

An application need this repository cannot satisfy itself. HFW owns its own surface; adding a
field here and reading it there would fork one truth into two, so a need that belongs to the
engine is written down and asked for, never worked around.

Rules: one entry per need, `HR-<n>`, with the exact shape wanted, who calls it, and what the
application does today instead. An entry is closed by a pin bump and a line saying where it
landed — not by deletion.

## HR-1 — a display label on every setting of the settings surface  **done 2026-12-07**

Closed by HFW `c651608`. `surface::json()` version 4 carries `label` and `full_label` per
setting, extracted by `tools/external_inputs.py` from the same `def->label = L("...")` /`def->full_label`
lines the ledger already reads, so nothing is typed by hand: 313 of 374 rows carry a label and 18
carry a full_label upstream. `max_layer_height` is `"Max"`, `perimeters` is `"Perimeters"`.

`nextlayer_hfw::settings::SettingRow` parses both fields, `label()` prefers the reference's title
and falls back to the derived one, and `full_label()` is there for a tooltip or a search result.
Photographed: the Layer height section draws `First layer height`, `Layer height`, `Max`, `Min`,
and ten rows fit where eight did.

**Wanted**, on `hfw_config::surface::json()`, one field per setting:

```json
{ "name": "max_layer_height", "label": "Max", "full_label": "Max layer height", ... }
```

`full_label` is the unambiguous name; `label` is what a panel draws when the section heading
already carries the context. libslic3r publishes exactly this pair (`ConfigOptionDef::label`
and `::full_label`), which is why the reference application's rows read `Max` and `Min` under
the heading `Layer height`, and `Default`, `Perimeters`, `External perimeters` under
`Line width`.

**Who calls it**: `apps/nextlayer-desktop/src/settings_page.rs`, through
`nextlayer_hfw::settings::SettingRow` — every one of the 383 rows on the Process page.

**What happens today**: `SettingRow::label()` calls `prettify(&self.name)`, so
`max_layer_height` draws as `Max layer height`. Measured 2026-12-06 against the reference frame
(`QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl
--smoke --shot /tmp/qt-model.png` in `~/dev/NextLayer/upstream`): Qt shows 11 rows where we show
8 in the same height, and every label is longer. The surface's own doc comment
(`crates/config/src/surface.rs`) lists the fields it carries; none is a label.

**Why it belongs here**: the label is a property of the setting, not of the panel. The dialect
table already renames reference keys onto engine keys (`dialect_table.rs`), so it is the same
table that knows the reference's own titles. A panel that guesses from the key will drift from
the reference the first time a key is renamed.

## HR-2 — a wall path that steps sideways one line width, and how short a corner chord may be  **withdrawn 2026-12-09: the reference does the same thing**

Written 2026-12-09 after the viewport stopped looking blocky. **The blockiness was not the plan**:
OrcaSlicer, opened on *this engine's own* G-code (`orca-slicer /tmp/nb2.gcode`), draws the same
plan as smooth shells with no teeth — so the corner artefacts chased all day were the renderer's
(D133 in `docs/DECISIONS.md`), and the engine is not being blamed for them here. What follows is
what is left over, measured, and offered as a question rather than a demand.

**Measured**, one Benchy layer at a time:

```fish
NEXTLAYER_CABIN_MODEL=$HOME/downloads/3DBenchy.stl NEXTLAYER_CABIN_LAYER=160 \
    cargo test -p nextlayer-hfw --test path_contiguity -- --ignored --nocapture
```

`layer 100: 613 beads` — outer wall 182 beads in 5 paths, inner wall 258 in 20, gap fill 143 in 32,
internal solid infill 5 in 5, top surface 25 in 25; gaps inside a path 0 everywhere; 23 beads
under 0.1 mm on the outer wall, 12 under a quarter of their width.
`layer 160: 186 beads` — outer wall 44 beads in 1 path, inner wall 50 in 4, gap fill 92 in 28;
19 gap-fill beads under 0.1 mm.

Two things in those numbers are properties of the plan that a renderer cannot fix by drawing
better:

1. **A path that moves sideways by exactly one line width.** Layer 160's single outer-wall path
   contains five beads of 0.300 mm that turn the path perpendicular to itself:
   `(-7.718,-3.313) -> (-7.418,-3.324)`, `(-1.515,-7.723) -> (-1.522,-8.024)`,
   `(5.615,-8.420) -> (5.642,-8.121)`, `(12.658,-6.550) -> (12.958,-6.550)`,
   `(12.657,6.550) -> (12.958,6.550)`. Each one is one extrusion width, so it reads as the wall
   stepping half a bead to the side and carrying on — the transition between two parallel wall
   segments is being printed instead of travelled. libslic3r keeps each perimeter its own path
   and travels between them, which is why the reference's wall is one clean ribbon per loop.
   **Wanted**: either the transition as a travel between two paths, or a bead that continues the
   wall rather than crossing it.

2. **The chord budget at a bend.** HFW rounds a corner with 3–5 chords between 0.05 and 0.17 mm
   (layer 160, the bow: 0.109, 0.166, 0.067, 0.115 along one bend). A renderer draws those as
   five quads angled a few degrees apart, and the shorter they are the more the ribbon's own
   outline shows. The reference uses 2 chords for the same fillet. **Wanted**: a coarser chord
   budget, or a stated tolerance a caller can pass, because 23 sub-0.1 mm beads on one layer is a
   lot of geometry for a 0.4 mm nozzle.

**Who calls it**: `nextlayer_render`'s ribbon builder in `crates/nextlayer-render/src/scene.rs`,
which has to decide what to do with a bead shorter than a pixel (`push_chains`), and
`docs/DEVELOPMENT.md`'s "Is a bad-looking preview the plan or the renderer?" section, which this
entry answers for the next person.

**What happens today**: the renderer draws every bead, including these, because dropping them left
flat lids on both sides of the hole (the 5.1 % of wall beads under 0.1 mm that made the corner look
cut). Nothing is worked around; the application is honest about what the plan contains and the
difference is visible on a close-up.

**Status**: open and unproven-by-eye. Both items are small enough that Orca's own render of the
same file looks clean at the zooms that matter, so neither is urgent — but a wall that is one path
without a sideways step is what "buttery" means, and it belongs to the plan.

**Answer, measured 2026-12-09.** Both items are properties of libslic3r's own output, not of this
engine's plan. Read from **PrusaSlicer's** G-code for the same model, layer 160, external perimeter:

| | this engine | PrusaSlicer |
| --- | --- | --- |
| the sideways move | `(-7.718,-3.313) -> (-7.418,-3.324)`, **0.300 mm** | `(112.13, 106.55) -> (111.83, 106.55)`, **0.300 mm** |
| chords at the bow bend | 0.109, 0.166, 0.067, 0.115 mm | 0.10, 0.06, 0.12 mm |

The 0.300 mm move is the hull's own ledge: the outline steps one line width there because the part
does, and libslic3r prints the step rather than travelling it. The sub-0.1 mm chords are the source
outline's own vertices - raising this engine's arc tolerance from 0.02 to 0.05 changed neither the
bead count nor the chord lengths on that layer, so they are not an arc-fitting artefact.

What made either look wrong was the renderer, which no longer drops beads (D133). HFW's
`docs/BUGS.md` B-7 carries the same table on the engine side.

## HR-3 — a fill bead lands on the perimeter, where the reference only overlaps it by 15 %  **done 2026-12-09**

Measured 2026-12-09 after the owner compared the preview against **OrcaSlicer's own slice of the
same STL** (`orca-slicer ~/downloads/3DBenchy.stl`, Voron 2.4 350, `0.20mm Standard @Voron`,
Generic PLA — sliced by libslic3r, not by this engine). The owner's words: *"the green top layer
looks like it's overlapping the perimeters, in orca it doesn't look like this at all."* Two
instruments, both in this repository, say he is describing the plan.

**Area of a fill role lying inside the wall band**, rasterised at 0.05 mm from this engine's own
G-code (`python3 /tmp/roleover.py /tmp/nb2.gcode 33,120,165,200`):

| layer | role | area | over a wall bead |
| --- | --- | --- | --- |
| 33 | sparse infill | 105.95 mm² | 1.17 mm² (1.1 %) |
| 120 | top surface | 11.31 mm² | 0.81 mm² (**7.1 %**) |
| 120 | gap infill | 42.40 mm² | 3.65 mm² (8.6 %) |
| 165 | gap infill | 29.60 mm² | 3.12 mm² (10.6 %) |

and from the plan directly, one bead at a time
(`NEXTLAYER_CABIN_MODEL=$HOME/downloads/3DBenchy.stl NEXTLAYER_CABIN_LAYERS=33,34,120,165,200
cargo test -p nextlayer-hfw --test role_overlap -- --ignored --nocapture`): internal solid infill
is **16.0 % / 16.6 %** over a wall on layers 33 and 34, gap fill **32.8 %** on layer 120 and
**54.1 %** on layer 165.

**Bead to bead**, the worst pair on the layer (`python3 /tmp/clearance.py /tmp/nb2.gcode
33,120,165,200`): on layer 33 the centre line of a sparse-infill bead lies **0.000 mm** from the
centre line of an outer-wall bead — clearance `-0.400` mm, i.e. the fill's material sits across
the whole wall bead — and 56 of that layer's 60 fill beads overlap a wall bead by more than
0.05 mm. Layer 165 is worse in kind: a 0.72 mm gap-fill bead against a 0.38 mm inner wall at
0.032 mm centre to centre, clearance `-0.520` mm.

**What the reference does**: libslic3r deliberately overlaps solid fill into the perimeter by
`infill_overlap`, 15 % of the extrusion width by default — 0.06 mm on a 0.4 mm bead, a fifth of
what this engine does at its worst — and its preview shows the fill bounded by a continuous
inner-wall ring, which is what the owner is looking at.

**Wanted**: fill regions clipped to the inside of the *inner* wall, overlapping it by the width the
profile's `infill_overlap` asks for (default 15 %), instead of a bead being emitted with its centre
line on the wall's.

**Also seen, not claimed as a defect**: this engine's preview ledger puts **15.9 %** of the print in
solid + top surface against the reference's **8.5 %** on the same model, which is either a
top-shell-layer difference between the two profiles or a region that is being labelled solid when
it is not. Worth checking before the words "too much top surface" are used.

**Who calls it**: `crates/nextlayer-render` draws a bead at the width the plan gives it, and the
application's legend counts what the plan says — nothing in this repository can inset a region.

**Closed by HFW `e488ff5` (2026-12-09).** The engine applied the dialect's `infill_anchor` — a
*sparse-fill* setting — to every solid skin family, so each skin line reached 0.15–0.2 mm into the
shell (up to two bead widths at a shallow angle). Skin is now built unanchored, the sparse anchor is
capped at half a bead, the overlap default is the reference's **15 %** kept as a ratio, and the
arithmetic that derives overlap/skin-resolution/step from the width is one function (a threaded job
and the synchronous slice of the same plate used to differ by 0.025 mm per infill line).

Same command, new pin: internal solid infill **14.1 / 13.7 %** of its area over the wall band, which
is the 15 % the reference laps by — not the 16.0 / 16.6 % of before — and sparse **0.4 %** (the
0.000 mm centre-line pair is gone). Bead to bead, HFW measured solid-fill beads overlapping a wall by
more than 0.06 mm at **48.3 → 6.5 %**, median clearance −0.050 → −0.013 mm, against OrcaSlicer's
12.0 % and PrusaSlicer's 50.1 % on the same model. The Benchy's total sits between the references
(10050.2 mm³; Orca 9913.7, Prusa 10547.2).

One row moved the other way: **gap fill over the wall band, 8.6 → 38.5 %** on layer 120 and
**10.6 → 55.6 %** on layer 165. That band is what the anchored skin ends used to cover; without the
anchor it is a real gap, and the gap pass fills it — a gap bead abuts the wall by construction. The
total is 1.8 % under the reference mean and inside the references' own 6 % spread, so this is a
role difference at the line ends, not extra plastic. If the preview should paint those ends solid, it is a role question for HFW, not a pin
question.


## HR-4 — the moves that do not extrude: travel, wipe, retract, unretract, seam  **done 2026-12-09**

Measured 2026-12-09 against the Qt reference while comparing the two preview legends side by side:
Qt's legend carries an **Options** group of nine toggles — Travel, Wipe, Retract, Unretract, Seam,
Filament change, Color change, Pause print, Custom G-code (`GcodeView.cpp`, `OPTION_TYPE_ENTRIES`) —
and this application has none of them, because `Toolpath` carries nothing but extruded beads.

`crates/nextlayer-core/src/toolpath.rs`, `ToolpathMove`: `start`, `end`, `width_start_mm`,
`width_end_mm`, `role`, `layer`, `path`. Every one of them is a bead. There is no move with no
extrusion and no per-move flag that could say "this one travels".

**Wanted**: on each layer, the non-extruding moves with the same shape —

```json
{ "start": [...], "end": [...], "kind": "travel" | "wipe" | "retract" | "unretract" | "seam" }
```

— or a per-move `kind` on the existing list, so one list stays one list. A count per kind is
enough for the legend's toggle to be honest ("2 338 travels, 4m 12s") but the geometry is what the
preview draws, so geometry is what is asked for.

**Who calls it**: `apps/nextlayer-desktop/src/shell/preview_chrome.rs` (`preview_legend`), and
`crates/nextlayer-render` to draw them; the control channel gains their toggles.

**What happens today**: the legend shows only the ten extruding roles, and the preview cannot draw
a travel move, so the Options group that the reference puts under its rows has nothing to open.

## HR-5 — what a move is printed at: speed, volumetric flow, fan, temperature  **done 2026-12-09**

Closed by HFW `4e6534e`: `Gcode::moves` carries per move the speed, the volumetric flow, the fan
duty and the nozzle temperature, and per layer the seconds it takes. Consumed in D146/D147 (the pin
and the Options group); the view types that read those numbers are the next step, the data is in.

Same comparison, same session: Qt's legend header is a view-type picker with **thirteen** entries —
Feature type, Height, Line width, Speed, Actual speed, Fan speed, Temperature, Flow, Actual flow,
Layer time, Layer time (log), Tool, Filament (`GcodeView.cpp`, `VIEW_TYPE_ENTRIES`, each a
libvgcode `ViewType`) — and it colours the beads by the chosen value and lists colour bands with
the value each band stands for. This application offers one entry, `Feature type`.

Two of the thirteen can already be built from what `ToolpathMove` carries: **Height** (the layer's
own `height_mm`) and **Line width** (`width_start_mm`/`width_end_mm`). The other eleven cannot,
because the plan carries no printing value: no `speed`, no `flow`, no `fan`, no `temperature`.

**Wanted**: per move, the speed it is printed at (mm/s), the volumetric flow it produces (mm³/s),
the fan duty (0-100 %) and the nozzle temperature (°C) — as the plan's own numbers, not recomputed
here; plus the tool index and the filament index for the last two view types. Per layer, the
estimated time of the layer, which is what "Layer time" colouring needs.

**Who calls it**: `preview_legend`'s header (a picker today a label), the band palette, and
`crates/nextlayer-render` for a per-bead colour instead of a per-role colour.

**What happens today**: the header draws `Feature type` as text with the comment that the
toolpath has no speed or flow bands yet. Height and Line width are buildable now and are the honest next step;
everything past them waits for this.

## HR-6 — the speed and flow a move actually reaches, not the ones it asks for  **open**

Qt's legend offers thirteen view types; two of them, `Actual speed` and `Actual flow`, colour by what
the machine *reaches* rather than what the file requests. libvgcode computes those from the printed
G-code plus the acceleration and jerk limits, which is why its `Actual speed` on a 0.4 mm wall is a
ramp, not a number.

**Wanted**: per move, the speed the toolhead actually attains (mm/s) and the flow that follows from it
(mm³/s), given the profile's acceleration, square-corner velocity, minimum cruise rate and the
extrusion width. HFW already has every input: it plans the moves, it knows the limits, and its time
estimator must be using them to produce the per-layer seconds this application now reads (D174).

**Who calls it**: `LegendValue::Speed` and `LegendValue::Flow` would gain their `Actual` twins as two
more palette rows and two more picker entries — the band machinery needs nothing new (D175).

**What happens today**: neither row is offered. Showing the planned value under a name that says
"actual" would be a legend that lies about what it colours, which is worse than a missing row.
## HR-7 — a tool list and one filament preset per tool  **open**

Qt's `PresetEditorDialog` draws a `Tools` row under its actions when the machine has more than one
tool: one `T1`..`Tn` picker per tool (visible when `PresetStore.filaments.length > 1`), each
choosing a filament profile, and `setFilamentForTool(tool, name)` feeds the slice's filament list.
This engine slices one filament: `hfw_config::PrinterConfig` has a single `filament_*` block (no
tool count, no per-tool material or temperature), `nextlayer_hfw::slice::PresetLibrary::resolve_with`
takes one `filament: &str`, and `SlicePanel` holds one `filament: String`. There is also no
surface setting that reports how many tools a machine has, which is the row's own visibility rule.

**Wanted**: a tool count on the resolved profile (or `PrinterConfig`), per-tool filament selection
in bundle/profile resolution (`resolve_with` taking a list, or a `filaments: &[String]`), and the
per-tool filament values reaching the G-code writer (tool changes, per-tool temperature, cooling and
filament density). With no tool changer the list is one entry, which is today's behaviour.

**Who calls it**: `apps/nextlayer-desktop/src/shell/sidebar.rs` (the preset dialog's Tools row),
`crates/nextlayer-hfw/src/slice.rs` (`resolve_with`, `values`),
`apps/nextlayer-desktop/src/slice_panel.rs` (`filament`, `profile`), and the G-code writer's
tool-change path.

**What happens today**: the dialog draws no Tools row and resolves exactly one filament preset. No
picker is shown whose choice could not reach the slice.

## HR-8 — the width and height a seam marker is drawn at  **open**

The reference draws every seam as a small diamond marker: libpgcode stores a zero-length
`MoveType::Seam` vertex carrying the pen width and height in force at that point
(`ProcessorImpl.cpp` `store_move`, `m_width` / `m_height` of the extrusion that starts there;
`GCodeView.cpp` leaves the `Seam` option visible, colour 0.90/0.90/0.90), and libvgcode's
`segments.vs` renders a zero-length segment as a `width × height` box — for a 0.45 mm wall at
0.20 mm layers, a 0.45 × 0.20 mm marker. This application already gets the seam's position and
count from HFW (`MovePlan` `kind: "seam"`, `writer.rs`'s `record(pts[0], pts[0], z, z,
MoveKind::Seam, None, 0.0, 0.0, 0.0)`), and the preview legend lists the Seam row with its count,
but the move carries `width_start = width_end = 0.0` — so the renderer draws nothing (a zero-length
move has no geometry, and there is no width to give a marker).

**Wanted**: on a `MoveKind::Seam` entry in the move plan, the extrusion width and height in force
at that seam (the same values the following extrusion's `width_start` and the layer's height
carry) — or a dedicated marker size — so the renderer can draw the reference's seam marker without
inventing its size from the surrounding beads.

**Who calls it**: `crates/nextlayer-hfw/src/toolpath.rs` (`toolpath_from_moves` passes the width
through), `crates/nextlayer-render/src/scene.rs` (`push_move_lines` draws the marker when
`MoveKind::Seam` is shown).

**What happens today**: seam moves are counted in the Options legend and drawn as nothing; the
only way to size a marker here would be to copy the neighbouring bead's width, which is how the
resolution was refused in D218.

## HR-9 — a per-triangle tool channel the planner and writer consume  **open**

Qt's colour brush paints a facet to another tool of the changer (`PaintKind::Tool`, state =
tool index 1..n; the brush bar labels it `Colour`, and the object panel draws one swatch per
tool). HFW's `hfw_mesh::Paint` at pin `a8d314b` carries only `support` and `seam`; its own
comment says the tool channel is added when something consumes it. Multi-tool slicing is already
HR-7 (tool list, per-tool filament, tool changes); without a per-triangle tool state and a
planner/writer that prints each painted region with its tool, a colour brush would be a panel
writing a field no slice reads.

**Wanted**: a `tool: Vec<u8>` channel on `hfw_mesh::Paint` (0 = the object's own tool, 1..n =
changer tool), validated against the triangle count, saved and read by HFW's project format,
carried through `hfw_plate::PlateObject::paint` / `set_paint` and the C ABI, and consumed by the
planner and G-code writer so a painted facet prints with the chosen tool (with HR-7's tool
changes).

**Who calls it**: `crates/nextlayer-core/src/paint.rs` (`Paint::tool`),
`apps/nextlayer-desktop/src/viewport_view.rs` (colour overlay),
`apps/nextlayer-desktop/src/shell/paint.rs` (kind and swatch controls),
`crates/nextlayer-hfw/src/slice.rs` and `project.rs`, and HFW's planner and writer.

**What happens today**: the rail draws Support and Seam painting and omits Colour; no swatch row
or tool-channel brush is shown, because the engine has nowhere to carry the state (D221).
