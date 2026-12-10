# The plan from here — closing the gap to the Qt NextLayer

`docs/FEATURES.md` says what exists; `docs/QT-PARITY-SPEC.md` says what the target is;
`docs/HARVEST.md` says what can be taken rather than rebuilt. This file is the order to
do it in, and why that order.

Two things about the shape of this work:

- **Everything here is measured against one reference**, so every stage ends with the
  same proof: the Qt application and this one, side by side, at full size, in the state
  the stage touched. A stage that ends in a test but no capture is unfinished.
- **The order is "biggest visible difference per hour of work", not "easiest
  first".** The owner looks at the Model screen every session; a correct plate, correct
  settings rows and correct preview chrome change what every session feels like, while
  a correct Device screen changes almost nothing.

Sizes are relative: **S** ≈ one sitting, **M** ≈ a handful, **L** ≈ its own stage with
sub-stages. The gate for every stage is `tools/nl-build gate` plus a cockpit capture.

---

## Stage 9 — The look of the workspace (finish what stage 8 started)

The work already in flight (`plate_asset.rs`, uncommitted): the plate's printed
artwork. This stage finishes that column of the screen, then the other two.

### 9a · Plate artwork — **landed** (185a701, D58)

Goal: a bed that reads as a Voron PEI sheet, not a dark rectangle.

- The renderer's first texture: `MeshVertex.uv`, a `NO_UV` sentinel the shader reads as
  "no artwork", bind group 1 with a filtering sampler and a 1×1 white fallback, and the
  PNG decoded from `$NEXTLAYER_BED_DIR` (else `~/.local/share/nextlayer-rust/bed/`) —
  the runtime-directory policy, because a bed picture belongs to the printer and the
  Qt app's own copy is AGPL.
- Still to come here: the plate's **`Plate N ✎` label** and the **column of round icon
  buttons standing on the bed** (delete, auto-orient, arrange, lock, `⋯`, `✕`), both
  decals in the bed plane and depth-tested against the model. Qt's own bug worth
  avoiding: the name's texture is unflipped on both axes, because "a half turn and a
  mirror look identical on a symmetric glyph and read as gibberish on a word".
- Done when: the capture shows the picture on the plate, the label reading
  left-to-right from the front, and the icon column.

### 9b · The footer — **landed** (D71)

The reference frame measured the Qt footer at y = 1016…1079 with a hairline above it
(`QT-PARITY-SPEC.md`, "Footer"): 64 px, in every mode, empty until there is something
to say. D55 removed ours on a reading of a frame whose footer happened to be empty;
D56/D57 correct that.

- Left: `Slicing…` / the error / the cost line (`3h25m · 4.3 g · 200 layers ·
  90452 moves · 812 ms`). Right: the layer Z in preview (`19.80 mm Z`).
- The toast keeps transient messages; the footer carries the last *result*.
- Done when: the capture has the 64 px row with the hairline, and the cost line
  appears once — not twice — after a slice.

Landed: 64 px, full width under the sidebar as Qt's is, empty before the first slice;
left reads `~44 min · 8.9 g · 161 layers · 54193 moves · 6152 ms` after a Benchy slice,
right reads `48.00 mm Z`. The grams come from HFW's deposited volume and the filament
preset's `filament_density`; with no density there is no grams part rather than a guess.

### 9c · Settings rows as Qt draws them — **landed** (D72, D73), the highest-value row in this plan

Three separate things, worth doing together because they are one screen:

1. **`− value unit +` steppers** — one bordered 227 × 38 cell, `−`/`+` glyph buttons at
   the ends, the value centred, the unit right after it in `textMuted`, a `mm / %`
   two-state switch inside the same cell for `FloatOrPercentage`, a square checkbox for
   booleans, `⟲` on any row that differs from the preset. The backend already has
   `Kind::normalize` / `set_override`.
2. **Pages named after the print** — consume `settings-layout.json` (219 / 68 / 65
   settings in 8 / 8 / 7 pages) instead of grouping by HFW's location + category. This
   is the difference between 383 rows in the engine's vocabulary and the Qt panel.
   `HARVEST.md` has the loader, the gate and the licence note.
3. **Section headings and the category row** — headings in caption type, and the row
   above the search field naming the page you are in with a dot on the pages that are
   not at their preset value.

Done when: a capture of Process › Surface shows `Layer height / First layer height
0.24 mm or %` with a stepper, the same rows in the same order as the reference, and
`gate` still passing; and one stepper changed by clicking `+` reaches the G-code
(`--slice --save-gcode`, count the Z levels as stage 8B did).

Landed (D72, D73, D74): the pages and sections come from `settings-layout.json`
(`nextlayer_hfw::layout`, gate 352 placed / 31 named-not-placed), the strip is the page row
with a dot per changed page, and the row is Qt's 227 × 38 cell — steppers, a square checkbox
for booleans, `mm or %` for unit-or-percentage, bold two-line labels. Still different: enums
have no vocabulary to choose from in HFW's surface, so they stay text cells; rows keep a fixed
40 px pitch where Qt's grow; the page row carries Qts `N changed`, revert and search glyphs but
not the `list` glyph, whose object drawer is stage 11.

### 9d · Preview chrome — **landed** (D75–D78); see FEATURES.md for the two remaining details

Today: `T` and `[`/`]`. Qt: a right column, a slider at the edge, a strip at the
bottom, and a G-code window.

- **`PreviewLegend`** in a `min(430, 0.46 w)` column: the colour-mode combo, the
  Line type / Time / % / Usage table with per-row show/hide, and the Total estimation
  block. Its totals must agree with the sliced file's own footer.
- **`GcodeWindow`** (330 px): numbered monospace lines, the producing line boxed.
- **Layer slider** 132 px at the right edge, two handles, markers as ticks, the
  `RANGE`/`ALL`/`1 LAYER` 74 × 24 chip above it.
- **Moves slider** along the bottom with `Move a-b / n`.
- Done when: a capture after `slice` + `wait` shows all four, and scrubbing the moves
  slider changes the boxed G-code line.

### 9e · The tool rail at Qt's 13 tools — **S** for the layout, **L** for the tools — 4 of 13 drawn

Five groups with dividers: `move, rotate, scale, face` · `cut, measure` · `text,
fuzzy` · `support, seam, colour` · `layers, calibrate`. Draw the ones that work and
leave the rest out — Qt's own rule is that a button that does nothing is not a roadmap.
`HARVEST.md` tabulates what HFW already exposes behind each (paint, volumes, layer
heights, duplicate/rotate/mirror, `Mesh::cut`, `hfw_text::text_prism`), and which two
tools need HFW work first (split/merge needs a connected-component split; measure needs
only rays, which we have).

---

## Stage 10 — Multi-plate and the workspace state that survives a restart

- **Multiple plates** in the document: per-plate objects, name, lock, its own toolpath,
  the plate selector listing them with object counts, `Slice all plates`.
- The toolbar's `⋮`, `Slice plate ▾` and `Export G-code ▾` chevrons opening real menus.
- **Arrange** (HFW's shelf layout — a documented behaviour difference from Qt's NFP
  packer, which needs its own decision, not a port) and **auto-orient** (lift
  `Orient.rs`; HFW has no pose chooser).
- **Unsaved-changes guard** and the shortcut map: `Ctrl+O`/`Ctrl+S` as real keymap
  actions, `?` opening a filterable table that is generated from the same table the
  key handling reads. The full list is in `QT-PARITY-SPEC.md`.
- Done when: a two-plate project saves, reopens with both plates and their locks,
  slices per plate and in one run, and closing it unsaved asks first.

## Stage 11 — The object drawer and per-object editing

- **Object drawer** 386 px: rows with name, visibility, X/Y, and per-row centre / drop /
  duplicate / delete; nests volumes; double-click renames. **Done (D98)** — without the volume
  rows, the collapse chip and the row context menu, which D98 records.
- **Per-object override dialog** 720 × 680: every overridable print setting with an
  inherit/override switch, the layer-height band, per-volume overrides, and the paint
  summary. **Done for settings and layer heights (D99)**; per-volume overrides have no
  volume concept to hang on, and the paint block is a feature of its own (the document has no
  paint channels).
- Done when: a per-object layer height moves the layer count in a real slice (the Qt side
  proves 125 → 84 that way). **Done (D99)**: the Benchy went 161 → 234 layers at 0.12 mm
  inside a band, and 158 at 0.40 mm, against a 0.30 mm profile.
- **Transform cards** for rotate and scale, and the handles they need. **Done (D100)**, and
  the handles turned out to be none: the reference has one mutable card for every numeric tool
  (`TransformPanel.qml`) and draws its gizmo only for Move, in Model mode only
  (`Viewport.qml:774-787`). So the card is now Qt's single 300 px card with the armed tool's
  fields, `centre`/`drop` in its footer, and the rail's first group is `move, rotate, scale`.
  Stage 11 is complete.

## Stage 12 — What a host needs before it will show the print nicely

**Status 2026-12-10: the upload landed (D148, step c) and the thumbnail did not.** A sliced file
reaches a printer today — the real Voron 2.4 took 4 300 162 bytes with a sha256 equal to the local
file — so the first bullet below is the whole of what is left in this stage, and it is the smallest
visible thing this project owes the printer flow: Mainsail shows a blank card where the print should
be.

- **G-code thumbnails**: capture the viewport when the slice is asked for, embed
  512 × 512 and 32 × 32 `; thumbnail begin` blocks at the top of the file, streamed,
  padded square, replaced rather than appended on a re-embed. `PlateThumbnail.rs` is
  the writer; the capture is ours.
- **Print host upload** (Moonraker first): host, kind, API key kept owner-read/write,
  test, send, send-and-print; host offsets written as Klipper's
  `SET_GCODE_OFFSET X= Y= Z=` immediately before the first extrusion, applied by both
  export and upload so the file on disk and the file the machine receives are the same.
- Done when: a sliced file carries two readable thumbnails and a stand-in Moonraker
  receives a file whose bytes equal the exported one.

## Stage 13 — Home, Welcome, Device, and the presets' full lifecycle

**Status 2026-12-10: Home landed (D144, D145) and Device is at Qt's shape** — and the page area is
*not* a native substitute any more: CEF draws the printer's own front end inside the tab (D155-D173),
which is what Qt's `WebEngineView` does. What is untouched here is Welcome, the setup flow, the
per-scope preset editors, the preset lifecycle (still read-only) and the foreign preset import.

- **Home** (three action cards, recently opened), **Welcome** (first run), **Setup
  flow** (machine → material → quality → review, keyboard navigable), **Device**.
- **Per-scope preset editor windows** (1180 × 880) with page strip, combo, revert,
  Save / Save as / Rename / Delete / Add printer / Compare…, refusing a vendor preset
  and saying why.
- **Foreign preset import** (lift `PresetImport.rs`'s discovery, formats and report) and
  the **printer catalogue** run over the vendor presets.
- Done when: a preset edited on the Printer tab saves, selects, survives a restart, and
  a real Orca export imports with a report naming what was taken and what was refused.

## Stage 14 — Calibration (only if the owner wants it)

Ten tests (temperature, pressure advance, flow, max flowrate, retraction, VFA,
cornering, input shaping ×2, first-layer squish), each built from primitives plus the
plate's in-layer strokes — HFW carries them (`hfw_plate_set_in_layer` /
`set_markers`), and the band command is chosen by the printer's own `gcode_flavor`.
Large, self-contained, and worth its own decision rather than a slot in this list.

---

## Deliberately not on this plan

Carried over from the Qt application's own scope decisions, so nobody re-opens them by
accident: **SLA**, **MMU / single-nozzle colour mixing**, **cloud and accounts**,
**STEP import** (needs an OCCT-class kernel), **text/hollow/cut with connectors beyond
what HFW's mesh offers**, the **nesting arranger** (shelf layout ships), the
**engine's wx plater render module** (the reason its tool rail's gizmos could never be
reused), and **preset visibility modes** (every setting is shown from the first launch
by decision, made navigable by pages and search instead).

## The one thing to stop doing

Porting `~/dev/NextLayer`'s C++ to Rust. Its own plan (`docs/rust-engine-plan.md`)
exists so that application stops linking a 605,785-line C++ engine; it was never a
route to this application. Finishing it would leave the QML front end (20,205 lines) as
the interface and Qt as the toolkit, which is the outcome this project exists to
replace. Its reusable Rust is already inventoried in `HARVEST.md`; everything else it
still owns is either deleted-not-ported by its own rule, or is behaviour this side
should express through HFW's API. See `DECISIONS.md` D56.
