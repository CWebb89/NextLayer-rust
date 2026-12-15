# What to lift out of the Qt NextLayer, and what not to

The Qt NextLayer (`~/dev/NextLayer`) is frozen as the reference implementation. It is
not being ported any further, and nothing here is a plan to resume that port (see
`DECISIONS.md` D56). What it still owns is **knowledge and data** this application
would otherwise have to rediscover: curated setting pages, a foreign preset importer,
an auto-orient scorer, a G-code thumbnail writer, artwork and a fixture corpus.

This file is the inventory. Each row says what it is, what it costs, and whether HFW
already covers it — because HFW has quietly absorbed some of it already, and the
cheapest mistake available is re-writing something that exists in an engine crate.

The rule for every row: **lift the Rust, never the QML, never the C++.** QML in that
repository is AGPL-3.0-or-later and this one is not; its C++ is deleted rather than
translated by that project's own rule, and translating it here would be the same
double-write by a different door.

## Data — drop-in, no code to port

| asset | at | what it is | HFW covers it? |
| --- | --- | --- | --- |
| **`settings-layout.json`** | `src/qt/assets/settings-layout.json` (23 KB) | 3 scopes → 8 / 8 / 7 pages → 36 / 20 / 14 sections → **219 / 68 / 65 settings**, keys are HFW's own setting names | **no** — and this is the highest-value row in the file |
| filament library | `src/qt/assets/filaments/*.yaml` (29) | Generic PLA/PLA Matte/Silk/High-Speed/CF, PETG/PETG HF/CF, ABS, ASA, PC, PCTG, PA, PA-CF, PP/PP-CF/PP-GF, PPA-CF/PPA-GF, PE/PE-CF, PHA, SBS, CoPE, EVA, HIPS, PVA, BVOH, TPU with temperatures, cooling, flow, density | partly — HFW ships a demo bundle; this is the curated 29 |
| base config | `src/qt/assets/base-config.json` (34 KB) | the app's seed values under the presets | no — we seed from the resolved preset instead |
| dialect table | `src/app/src/ForeignSettings.rs` + `PresetImport.rs` tables | 109 Orca/Bambu renames + value maps | **yes** — `hfw_config::dialect_table` is generated from exactly these two files (`crates/config/assets/dialect.json` names them as its sources). Do not port them |
| oracle models | `oracle/models/*.stl` | 12 models used by the baseline corpus (cube, bridge, cone…) | n/a — handy fixtures; we already keep our own |

### Why `settings-layout.json` is the best single item on this list

The Qt application shows 352 settings in pages named after **the print** (`Surface`,
`Structure`, `Motion`, `Support`, `Adhesion`, `Multi-tool`, `Output`, `Advanced`),
while HFW's surface — which our settings page reads — groups them by **the data model**
(`Print_LayersSurfaces`, `Print_Infill`, `Filament_Cooling`, …). Our page therefore
sorts by HFW's location, then HFW's category, then name, and produces 383 rows in the
engine's vocabulary.

The JSON is already the translation: page title, section title, and the settings in
each, in display order, keyed by HFW names. Consuming it is:

1. copy the file to `crates/nextlayer-hfw/assets/settings-layout.json` (it is data, not
   QML — no licence problem, and it is the owner's own file) — **done, D72**;
2. a loader that returns `Vec<Page { key, title, sections: Vec<Section { title,
   settings }> }>` per scope;
3. a gate: every HFW setting the layout names must exist in the surface, and every
   visible setting must appear in exactly one section — the same check
   `tools/settings_layout.py` runs on the Qt side, so a new engine setting cannot
   silently vanish from the panel.

The settings page then draws Qt's topology instead of the engine's, which is the
difference between "a list of 383 rows" and "the Qt settings panel".

## Artwork — check the licence before copying a byte

| asset | at | note |
| --- | --- | --- |
| bed picture | `src/qt/assets/bed/voron24_350_bed.png` (50 KB) | a Voron Design bed with the **manufacturer's logo and grid** printed into it |
| bed logo | `src/qt/assets/bed/voron24_350_logo.svg` (3 KB) | the same mark as vectors |
| bed plate mesh | `src/qt/assets/bed/voron24_350_plate.stl` (17 KB) | the plate's own shape |
| brand mark / hero / printer | `src/qt/assets/brand/` (532 KB) | our own product identity — this one is ours to copy |
| icon font | `src/qt/assets/fonts/MaterialSymbolsOutlined.ttf` (11 MB) | Apache-2.0, and already installed system-wide here, so do not vendor it |

`crates/nextlayer-render/src/plate_asset.rs` already settled the policy for the bed
picture: the artwork belongs to the **printer**, not the application, so it is loaded
at runtime from `$NEXTLAYER_BED_DIR` (else `~/.local/share/nextlayer-rust/bed/`) rather
than trusted into this repository. That stays. The brand assets are ours and may be
vendored when the Home and Welcome screens land.

## Rust modules — real code, in this repository's language

All under `src/app/src/`, 24 files, 15,500 lines. They were written against HFW's C ABI
and cxx-qt, so most need their edges re-cut; the bodies are what is worth taking.

| module | lines | verdict | why |
| --- | --- | --- | --- |
| **`Orient.rs`** | 402 | **lift** | auto-orient: every distinct face normal tried as a resting surface, scored `height + 0.35·overhang − 0.05·contact`, candidates deduped at `dot > 0.9995` and cut to 64 by descending area. HFW has `mesh::cut` but **no pose chooser**. Measured on the Qt side: 33.32 → 27.43 mm printed height. Only import is `crate::mesh::Mesh`, which is `vertices`+`faces` — our `ModelMesh` is the same shape |
| **`PlateThumbnail.rs`** | 215 | **lift** | writes `; thumbnail begin …` PNG blocks (512×512 for the host preview, 32×32 for its list icon) into a G-code file, **streamed** — a day-long print is hundreds of MB and holding it twice is how a machine runs out of RAM; it pads onto a square canvas because a host trusts the declared size; it replaces an existing block rather than appending. HFW's `bgcode` reads/writes thumbnail *blocks* in binary G-code, not the textual `; thumbnail` form Klipper/Moonraker/Mainsail read. Also: the app must **capture** its own viewport at the moment the slice is asked for — that is the renderer's side of the same feature |
| **`PresetImport.rs`** | 1,755 | **lift, trimmed** | discovers every Orca/Bambu/Prusa/SuperSlicer/Slic3r install under the config home, reads their flat JSON and PrusaSlicer INI, merges `inherits` chains, translates the vocabulary (~200 rows, 14 enum tables, bed-shape and percent conversions), settles G-code templates against the machine's E mode, and returns a **report** of taken / refused / other-scope / unknown. HFW's `Bundle` already resolves `inherits` inside a bundle and `dialect_table` already carries the renames, so what is genuinely missing is the *foreign install discovery, the two file formats and the report*. Trim the tables that HFW owns; keep the flow |
| `SettingsModel.rs` | 2,359 | **partly** | the entry table, its sort, the layout merge, the base-config seed, the eight value shapes and their assignment rules. Our `nextlayer-hfw::settings` + `settings_page` already cover most of it; the gap is the *value-shape* rules (which of the 8 kinds a setting is, and how text becomes that kind). Compare before copying |
| `ConfigBoxJson.rs` | 530 | **partly** | value shapes and "is this setting overridable at this location", taken from the definition's `location` and `overrides_in` and never from a name. Our surface rows carry `per_object`; the rest is worth a look |
| `mesh.rs` | 360 | **check first** | bounds, volume, surface area, transform, append, shell split, subset by face. HFW's `hfw-mesh` covers transform/volume/bounds but **not** a connected-component split — that is what the rail's Assemble ("split into parts", "merge") needs |
| `ThreeMfProject.rs` | 1,535 | **skip** | a zip reader (central directory, zip64, deflate, CRC), an XML scanner and the five project records. HFW's `mesh::threemf` owns the format on our side. Its one unique asset is reading the *Bambu/Orca dialect* of `Metadata/model_settings.config`, translated through the dialect table — worth knowing it exists if a foreign project ever opens wrong |
| `ProjectFile.rs` | 715 | **skip** | the Qt app's `.nextproj` format. HFW's 3MF project is ours |
| `HfwEngine.rs`, `bridge.rs`, `hfw.rs` | 4,167 | **skip** | the C ABI declarations and the cxx boundary. This repository uses HFW's Rust API by design |
| `SettingsModel` adapters, `Palette.rs`, `base64.rs`, `Scratch.rs`, `Session.rs`, `Host.rs`, `Resources.rs`, `GcodeBrand.rs` | ~1,200 | **case by case** | small utilities. `GcodeBrand.rs` (272) is the G-code header brand block with a sha256 — quick to re-derive and useful once the export header should match Qt's |

### How to lift a module without dragging Qt along

1. Copy the file into the crate that should own it (`nextlayer-core` for geometry and
   document types, `nextlayer-hfw` for anything that speaks presets or the engine).
2. Delete every `use crate::bridge::…` line and any `#[cxx::bridge]`. Each such line is
   a type that crossed the cxx boundary — `MeshGeometryFrame`, `QString`-shaped
   vectors, settings as `BTreeMap<String, String>` — and in this repository that data
   is a plain struct. Re-cut the signature around the type that already exists here;
   do not invent a second representation of a mesh or a placement.
3. Keep its tests. They are the specification, and most are pure maths.
4. Note the provenance in the file's header comment and in `DECISIONS.md`, with the
   source path, so a later reader can diff the two implementations instead of
   guessing which is authoritative.
5. Add it to the gate the same day. A lifted module that no test drives is a liability
   with a licence header.

## What is deliberately not lifted

- **The QML** (71 files, 20,205 lines). AGPL, and a different UI toolkit. Its *token
  values* and *structure* are mirrored instead — see `QT-PARITY-SPEC.md`.
- **The C++** (20 `.cpp`, 26,550 lines). The rule in that repository is that C++ leaves
  and never arrives, and its own plan says the largest files are **deleted rather than
  translated**: `SceneSelftest.cpp` (2,527 lines) and `SliceRuntime.cpp` (987) exist
  only to drive features that are out of scope here, and the tool rail's gizmos
  (`Cut.cpp`, `Paint.cpp`, `Text.cpp`, `Hollow.cpp`, the `Plater` module) are engine
  behaviours this side has to express through HFW's own API.
- **The oracle harness.** `oracle/oracle.py` verifies the app against frozen baselines
  produced by the reference engine. Our `nextlayer_hfw::slice` runs HFW's own `verify`
  on every slice, which is the same promise made at the source.

## The engine already has more than the Qt app used

Worth knowing before writing any of the rail's tools, because three of them are
already reachable from HFW's Rust API:

| feature | in HFW | what is missing |
| --- | --- | --- |
| paint channels per triangle | `plate::PlateObject::set_paint` / `paint()` — **support and seam only** (D221); no tool channel (**HR-9**) | the brush UI, picking and overlay are built for support/seam (D221); colour painting waits on HR-9/HR-7 |
| per-object settings | `PlateObject::set_settings` | the override editor |
| per-object layer heights | `PlateObject::set_layer_heights(Vec<(f64,f64)>)` | the band widget |
| volumes (part/negative/blocker/enforcer/modifier) | `PlateObject::add_volume[_placed]` | the panel and the gizmo |
| duplicate / rotate / mirror / arrange | `Plate::{duplicate, rotate, mirror, arrange, arrange_bed}` | the buttons |
| cut at a plane | `mesh::Mesh::cut(CutPlane)` | the dialog, the cap tangency cases |
| text as geometry | `hfw_text::text_prism` | the dialog, the font picker |
| project save/open | `Plate::{save_project, open_project, to_project, from_project}` | already used |
| G-code verification | `hfw_gcode::verify` | already used |

Two rail tools have nothing behind them yet and are real HFW work, not UI work:
**split into parts / merge** (needs a connected-component split in `hfw-mesh`) and
**measure** (needs only rays against the mesh, which this side already has).
