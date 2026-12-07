# STATE — where this project is, and the only file that says so

Rewritten 2026-12-06. **This is the only document in the repository that describes the
present.** Everything else is a reference, a record or an archive:

| file | what it is | does it describe "now"? |
| --- | --- | --- |
| `docs/STATE.md` | this file | **yes, and only this file** |
| `docs/QT-PARITY-SPEC.md` | what the Qt application *is*, measured | no — the target, frozen |
| `docs/FEATURES.md` | inventory of features with their evidence | no — a table, not a status |
| `docs/PARITY-PLAN.md` | the order to close the gap in | no — the route |
| `docs/DECISIONS.md` | append-only numbered decisions | no — history |
| `docs/ARCHITECTURE.md` `DEVELOPMENT.md` `LEARNING-GUIDE.md` | how the code works, how to build and look | no |
| `docs/archive/` | superseded plans, kept for the reasoning | no |

If any of them contradicts this file, this file is corrected **in the same commit** or the
other file is the bug. A gate number appears here once; repeating it elsewhere is how the
last four disagreeing counts happened.

## Two layers, and why "it is not as good as X" means two different things

This project is **an application** (`~/dev/NextLayer-rust`, this repo) on **an engine**
(`~/dev/HFW`, a separate repo, pinned by git revision). Keeping them apart answers most of
the confusion:

- **Against the Qt NextLayer**: it is the *same engine*. Both applications call HFW; the
  Benchy gives the same G-code from either. So "the Rust version is worse than NextLayer" can
  only ever be a **interface** claim, and every interface claim is checkable against
  `docs/QT-PARITY-SPEC.md` and two captures. The app is at parity on most surfaces and
  behind on a listed, finite set (below).
- **Against OrcaSlicer / PrusaSlicer**: that is the **engine**, i.e. libslic3r — 15 years and
  a large team. HFW is 69 523 lines of Rust by one person. It is behind on wall quality, gap
  fill, supports, seams, variable layer height, tree supports and paint-on supports. None of
  that is an application defect, and no amount of application work closes it.
  `docs/DECISIONS.md` D114 is the standard the owner set ("HFW must be better than
  libslic3r"), and `docs/NEXT-SESSION`'s successor work — the medial-axis wall — is the
  current step of it.

**Nothing in this repository is a rewrite candidate.** 41 679 lines of Rust, 432 passing
tests, a window that slices a Benchy and draws its toolpath. What was messy was the record of
it, not the code.

## Run it, gate it, look at it

```fish
next-layer-rust                  # shim -> tools/nl-run; prints the binary and its build time
tools/nl-build gate              # fmt --check, clippy -D warnings, workspace tests
fish scripts/test-hfw.fish       # the engine, in ~/dev/HFW (15+ min)
```

Last run, 2026-12-06: `tools/nl-build gate` → **432 passed, 17 skipped**. Re-run it before
quoting it; do not copy this line into another document.

A test proves the model. A capture proves the look. A change that was not photographed was
not checked.

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "preset process Voron 0.2"
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd "wait 900"
tools/nl-cockpit cmd "mode preview"
tools/nl-cockpit view iso && tools/nl-cockpit frame
tools/nl-cockpit camera                # quote it beside the capture
tools/nl-cockpit shot /tmp/look.png
tools/nl-cockpit stop
```

Both reference frames are produced headless, and the agent can run both (the shell policy
allowlist carries `next-layer-qt` and `hfw-cli` as of 2026-12-06 — `lean-ctx allow <cmd>`):

```fish
cd ~/dev/NextLayer/upstream
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl \
    --smoke --shot /tmp/qt-model.png
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl \
    --preview ../oracle/baseline/gcode/cube_default.gcode --smoke --shot /tmp/qt-preview.png
```

Both print `frame 1920x1080, covered NN.NN%` (90.08% and 90.10% on 2026-12-06) and `engine hfw:
175 settings not offered`. That second line is the proof that the Qt application runs **our**
engine, so the two applications differ only above the G-code.

## What works — verified by a measurement or a capture

Details, per feature, with the test or command that proves it: `docs/FEATURES.md`.

- **Slicing** the Benchy through the engine: 240 layers at 0.2 mm, 3.44 m filament, 9.10 g,
  81 294 moves, HFW's own verifier accepting the file.
- **Model workspace**: import STL/3MF/OBJ, the plate and its bed chrome on every plate,
  click selection, move gizmo with snapping, body drag, numeric transform cards, undo/redo,
  object drawer with visibility and rename, per-object settings and layer bands, multi-plate,
  arrange, orient, bed-boundary warnings.
- **Preview**: role-coloured beads drawn as real extrusions, the Feature type card, the layer
  slider, the moves slider, the G-code window, zoom on the control channel.
- **Settings**: 383 of HFW's settings in Qt's pages, `− value unit +` cells, per-row revert,
  overrides that reach the G-code.
- **Files**: project save/open (HFW 3MF, manifest v3, plate beds and print setup), G-code
  export, the unsaved-changes guard.

## What is broken — the list that has to empty before new features

1. **A wall's foot reads as a gap at some junctions.** Photographed closed at the deck's rim;
   a capture at 20 mm on the Benchy still shows a dark band under the cabin's rim.
   Not diagnosed. Renderer, not engine, until measured otherwise.
2. **Walls that start above a cavity are painted as overhang.** HFW measures it correctly
   (`cabin_base`: `7 wall paths say they hang over air; 0 of them sit on material`); the open
   question is whether the *plan* should bridge that cavity instead of starting walls in air.
3. **Gap fill is 3.8 % of the Benchy's material** where the reference prints walls. The
   ladder drops a loop and the pass fills it; whether that looks right is unresolved.
4. **`Internal bridge` has a row and no producer** — HFW cannot yet tell a bridge over infill
   from a bridge over air.
5. **No skirt** on the Voron 0.2 preset (it sets `skirts: 0`), so the row reads 0 mm —
   correct for the preset, unverified against one that asks for a skirt.
6. **A click on a legend row does nothing** (`docs/BUGS.md` has the `ydotool` reproduction);
   the channel command that toggles the same row works, so it is a hitbox or scroll-container
   defect in the card, not the injection path.

## Measured against the Qt reference frame, 2026-12-06

`/tmp/qt-model.png` (the reference) beside `/tmp/nl-model.png` (ours, Benchy, iso, whole plate).
This is the current application-parity list, most visible first. It is *not* an engine list.

| # | difference | where it is fixed |
| --- | --- | --- |
| 1 | **Settings row labels are the engine's keys, not the reference's titles.** Qt reads `Max`, `Min`, `Default extrusion width`, `Perimeters`, `External perimeters`, `Infill`, `Solid infill`, `Support material`; we draw `Max layer height`, `Min layer height`, `Extrusion width`, `Perimeter extrusion width`, … — every row on the screen is longer than the reference's. | the engine: HFW's settings surface carries no display label (`docs/HFW-REQUESTS.md` HR-1). The panel must not invent one. |
| 2 | No **Home / Preview / Device** in the header; Qt has four mode buttons, we have two. | stage 13 (`PARITY-PLAN.md`) |
| 3 | The preset rows carry one button (a gear); Qt carries a **second icon** per row. | sidebar row anatomy |
| 4 | The category strip **wraps to two lines** (`Surface … Adhesion` then `Multi-tool Output Advanced`); Qt fits one row and ends with a chevron. | `shell/sidebar.rs` |
| 5 | The tool rail draws **3 tools in 2 groups with no dividers**; Qt draws 11 in 5 groups. | stage 9e |
| 6 | The plate toolbar carries 7 controls; Qt carries ~16 (lock, `⋮`, framing, arrange, orient…). | `shell/plate_toolbar.rs` |
| 7 | The bed is a bare grid with no **VORON artwork** and no `Plate 1` label printed on it. | D58 — the Qt artwork is AGPL; the owner supplies a PNG |
| 8 | The badge reads `v0.1.0`; Qt reads `0.1.2`. | `Cargo.toml` |

Rows 1–6 are interface work, and row 1 is the cheapest large visible difference on the screen.

Uncommitted in `~/dev/HFW`: `crates/engine/tests/cabin_base.rs` is modified
(`git status` there). Unexplained work is preserved, never reset.

## Where the engine stands against libslic3r, measured 2026-12-06

Run today on this machine, not quoted from a document:

```fish
cd ~/dev/HFW
python3 scripts/oracle.py fixtures/cube.stl fixtures/torus.stl fixtures/sphere.stl
cd ~/dev/NextLayer-rust && tools/nl-build gate
```

| | HFW | PrusaSlicer (libslic3r) | deviation |
| --- | --- | --- | --- |
| cube, deposited volume | 3251.0 mm³ | 3307.6 mm³ | **−1.7 %** ✓ |
| torus, deposited volume | 2252.2 mm³ | 2328.1 mm³ | **−3.3 %** ✓ |
| sphere, deposited volume | 4454.9 mm³ | 4990.3 mm³ | **−10.7 %** ✗ (gate is 10 %) |

Walls specifically: cube −0.4 %, torus +5.0 %, sphere +2.0 %. **On walls HFW is level with
libslic3r.** OrcaSlicer's column is empty because 2.5.1 refuses the standalone presets; the number
above is libslic3r alone. (The oracle's `total` is deposited **volume**, not filament length:
HFW's own 3269 mm³ for the cube is the same measurement in mm of filament × 2.405.)

**The sphere is explained, 2026-12-06, and it is one setting.** Per layer, HFW and PrusaSlicer
agree to 0.1 % on the sphere's middle (layer 12.00: 15.92 mm against 15.90 mm); the whole deficit
is on the layers where PrusaSlicer prints a class HFW never prints, `solid infill` on a layer that
is not a top surface — `ensure_vertical_shell_thickness`. Measured on the sphere:

| slice | filament |
| --- | --- |
| PrusaSlicer, the setting `enabled` (its default) | 2074.72 mm |
| PrusaSlicer, the setting `partial` | **1854.62 mm** |
| HFW, the setting left at its default (`enabled`) | **1842.00 mm** |

HFW's `enabled` is 11.2 % light against the reference's `enabled` and **0.7 % light against the
reference's `partial`** — the semantics it actually implements, because `VerticalShell::Partial`
and `Enabled` both return `(top_layers, bottom_layers)` from `window()` and only `Disabled` differs.
The engine's surface already declares the row `partial` and its roadmap already lists it. So this
is a declared gap with a number now attached, not a hidden defect.

**And the same run exposes a larger one.** Against the `partial` semantics HFW implements, the
**torus is 9.4 % heavy** (939.5 mm against 858.95), i.e. a thin curved section is over-filled. That
is now the biggest deviation in the comparison. HFW `docs/BUGS.md` has both, with the repro.

## Done 2026-12-06: a wall's bead width comes from the strip it runs along

HFW commit **f0f1ff3** (local; see "the pin" below). D124 named it, D125 records it.

Before: four wall thicknesses mis-filled — 1.5 mm laid 106.4 % of its own area, 1.7 mm 94.4 %,
2.2 mm 108.5 %, 3.2 mm 93.7 %. After: **all 28 swept widths from 0.46 to 3.2 mm are within 1.2 %**
of their own area, worst 98.8 %. The pinned test is now the sweep, not a table of eight.

Nothing that carries a pinned number moved: Benchy 3614.6 mm, cube 1138.6 mm, the three oracle
totals (−1.7 % / −3.3 % / −10.7 % against PrusaSlicer), the Benchy's z = 10.8 plan at 504 wall
vertices and 7 gap strands. Slice CPU **not measured** — see the note below.

**Slice CPU cannot be measured on this machine while it is loaded, and no number is claimed.** The
attempt on 2026-12-06: a five-run median of 9.09 s looked like +22 % against the 7.465 s recorded
for the previous build; an A/B against the parent commit then gave **12.96 s for the parent** against
9.09 s for the change, i.e. the opposite; and three minutes later the *same* current binary measured
**16.07–16.41 s**. Identical binaries, an 80 % spread, load average moving between 1.2 and 6.25 with
a stray `orcaslicer_main` and a WebKit process running. **Only a same-minute A/B on an idle machine
means anything here; take the minimum of five.** Every absolute CPU figure in this file's history is
unverifiable, including the 7.465 s.

The engine's own suite is **705 passed, 1 failed**; the one failure is
`hfw-capi --test abi::text_crosses_the_abi_and_engraving_removes_material`, which reproduces with
this change stashed. It is its own open defect (HFW `docs/BUGS.md`).

**Pushed and pinned.** HFW `master` is at `f0f1ff3` on `origin`, and the five `rev =` lines in
`crates/nextlayer-hfw/Cargo.toml` now name it, so the application slices with the new rule. Gate
after the bump: **432 passed, 17 skipped**. Photographed at yaw −45, pitch 32, distance 113.8:
240 layers, 3.44 m, 9.10 g, 81 294 moves, 9 roles — the same totals as the previous engine, which is
what the measurement predicted, because the Benchy's hull is exactly 2.000 mm (five 0.4 mm beads)
and that case was already right.

## The plan, in order — and printing is not on it yet

**The owner's decision, 2026-12-06 (D127): no test prints until the engine and this application are
judged good on their own.** `~/dev/HFW/docs/PRINT-TESTS.md` stays an empty sheet on purpose. It is
not a gap to close and no session should propose printing as the next step; it is a gate that opens
when the measurements below are quiet.

The order below is by measured defect size, which is what D123 asks for:

1. **The infill anchor deposits 150 mm on a torus where the reference deposits nothing — at the
   same setting.** This replaced "the torus was a comparison artefact" within the hour, and the
   correction is the more useful result: `infill_anchor = 600%` and `infill_anchor_max = 50` are
   the defaults on **both** sides, so the comparison was already equal.

   | `fixtures/torus.stl`, 3 walls, 15 % | filament |
   | --- | --- |
   | HFW, `infill_anchor` at its default | 939.5 mm |
   | HFW, `infill_anchor = 0` | **789.7 mm** |
   | PrusaSlicer, `--infill-anchor 0` | **858.95 mm** |
   | PrusaSlicer, its own default | 858.95 mm (unchanged) |

   The reference's anchor costs it **0 mm** at the same value; ours costs **149.8 mm** — 16 % of
   the model's plastic. Arithmetically that is 4 499 mm of path, 54 % on top of the infill it
   anchors, about 47 mm per infill line, which a 2.4 mm stub at each end cannot explain. **So the
   suspect is the join, not the stub:** `link_zigzag` in `crates/infill/src/lib.rs` (reach
   `1.6 * spacing`, gated on `anchor_length()`) charges the whole path between consecutive infill
   lines to the anchor, and switching the anchor off removes it.

   Ruled out on the way, all by measurement: the fill region (2 contours), the wall clipping, the
   density, the pattern direction, the **spacing** (2.666 mm measured on an axis-aligned fill, which
   is `0.4 / 0.15` to the micrometre), the **flow** (the 12 % difference is real, and applying the
   rounded bead to sparse infill was built and measured: torus +6.1 %, cube −4.6 %, sphere −5.4 %,
   reverted), and the **line count** (driven by the anchor).

   **Measured on one layer, and it is a coupling, not a length.** At z = 4.0 of the torus:

   | | line segments | join segments |
   | --- | --- | --- |
   | `infill_anchor = 600 %` (the default, and the reference's) | 49, 180.8 mm | **130, 126.5 mm — 41 % of the infill path** |
   | `infill_anchor = 0` | 18, 148.8 mm | 0, 0.0 mm |

   `link_zigzag` is gated on `anchor_length()`, so **setting the anchor also turns on "connect every
   infill line to the next with an extruded zigzag"** — 130 extruded links a layer, 126.5 mm, which
   the reference does not lay at the same `infill_anchor = 600 %`. Upstream keeps the two apart.

   **Next step is a decision, not a patch** (HFW `docs/BUGS.md` has the three shapes): give the
   zigzag its own setting defaulting off, or take it out until it is measured, or keep it and name
   it in the settings surface. With the links off this engine is −8.1 % on a torus and −2.7 % on a
   13 mm bar. **And `infill_anchor` / `infill_anchor_max` go into `scripts/oracle.py`'s
   held-equal set anyway** — not because they differ today (600 % / 50 mm on both sides) but because
   a held-equal set that is silent about a setting is how three comparisons this session went wrong.
2. **`ensure_vertical_shell_thickness = enabled` is `partial` under another name.** Measured
   on the sphere: HFW **1803.1 / 1842.0 / 1842.0** at `disabled` / `partial` / `enabled`;
   PrusaSlicer **1854.62 / 2074.72** at `partial` / `enabled`. So `partial` is −0.7 % (level) and
   `enabled` is −11.2 %, and the reference charges **220.1 mm** for the difference. That is the
   whole of the remaining oracle gap.
   **The rule is now recovered** (HFW `docs/BUGS.md`, "measured, rule recovered"). Grouping the
   reference's `;TYPE:Solid infill` segments by radius per layer shows the solid is **concentric
   rings just inside the perimeters**, not a filled dome, and the count is
   `floor(top_layers · layer_height · |dr/dz| / extrusion_width)`: two rings at z=4, one at z=8,
   one at z=9.6, **then none from z=10.0 to 19.0** — exactly where that ratio crosses 1.0, which is
   a free check on the formula — resuming at 19.2 and reaching five rings at z=28.8.

   **The trap:** `SkinGrid::solid_bits` already does the column test and `partial` is already
   level, so tightening it breaks a fixture that is right; and the obvious dilate-and-subtract
   operator predicts *zero* solid at z=8, where the reference lays a ring. The band is a distance
   from the layer boundary, so it wants `hfw_walls::offset_region`, not a column test.
   Acceptance: sphere `enabled` within 3 % of 2074.72; sphere `partial` unchanged at 1842.0;
   cube and torus unchanged; the surface's row flips `partial` → `applied` in the same commit.
3. **The engraving bug.** `text_crosses_the_abi_and_engraving_removes_material`: engraving a cube's
   top removes 0.6 mm of filament where the test wants 1.0. The one failing test in the engine's
   suite (705 passed, 1 failed), so the gate cannot be called green until it moves.
4. **HR-1, the settings labels.** Engine work (HFW's surface publishes no display label) and the
   largest visible difference on the settings page. Cheapest item on this list.
5. **The application's own interface list** — the 8 measured differences above, of which rows 2–6
   are the visible ones (Home/Preview/Device buttons, the preset row's second icon, the category
   strip wrapping, the tool rail's 3-of-13 tools, the plate toolbar's 7-of-16 controls).

### Why the comparison is a panel of shapes and not one model

The cube is not enough and the Benchy is not enough, measured today:

- The **cube** passed at −1.7 % while the torus was +9.4 %. A cube is a wide, flat, axis-aligned
  region: it exercises walls and nothing else. It cannot see a narrow-region infill rule, a curved
  section, or a dome's shell.
- The **Benchy** is the opposite problem. It exercises everything at once, so a difference on it
  cannot be attributed to one rule — which is exactly how "the sphere's skin is short" became a
  wrong answer for a whole session. A number that cannot be attributed cannot be fixed.

So the corpus is a panel, one shape per rule, and each row names the rule it isolates:

| shape | rule it isolates | today |
| --- | --- | --- |
| cube | straight walls, corners | −1.7 % ✓ |
| 6.5 / 13 mm bar, no walls | narrow-region infill density | +9.4 % ✗ |
| torus | a wall on both sides of a hole | +9.4 % ✗ |
| sphere | shell thickness on a dome | −10.7 % (the `ensure_vertical_shell_thickness` row) |
| taper wall, thin wall | sub-bead widths | inside the 25 % tolerance they carry on purpose |
| **the Benchy** | nothing in particular — the integration number | 3614.6 mm, and **not yet compared** |

The Benchy belongs in the panel as the last row: a single number that must stay in band once each
attributable row is right, used as a *check* rather than as a lead. Adding it means one more
PrusaSlicer run at matched settings and one more row in `scripts/oracle.py`'s corpus — worth doing,
and it will not tell anyone which rule is wrong.

The wider engine gaps, generated and therefore never stale: `~/dev/HFW/docs/PARITY-BACKLOG.md`
(internal bridges, a tiled field, nesting, AMF, text shaping). They are real work and none of them
is a defect on a shape this machine has measured, which is why they sit behind the five above.

## Application-side gaps, in the order `docs/PARITY-PLAN.md` closes them

The tool rail draws 3 of Qt's 13 tools; **Home / Welcome / Device / the setup flow** and the
**per-scope preset editors** are not started; **Save-as for presets** is the next library
step; **G-code thumbnails** and **Moonraker upload** are stage 12; **calibration** is stage 14.

## Rules for the next session, to stop the churn

- One change at a time, its gate, its capture, its commit. No "while I am here".
- A number in a document names the command that produced it.
- When a report is about a *picture*, measure the plan before touching the renderer, and the
  renderer before touching the engine. Three of the last five "engine bugs" were one of those.
- Every diagnostic that answered a question stays in the tree.
- When something moves in HFW, bump the five `rev =` pins in
  `crates/nextlayer-hfw/Cargo.toml`, `cargo metadata`, the gate, then photograph the preview.

## How this file was made, and what it replaced

Four documents each claimed to describe the present (`STATE.md`, `NEXT-SESSION.md`,
`SESSION-STARTER.md`, and `NEXT-PHASE.md`'s status table), and three of them quoted a
different gate count. The process failure that produced the mess is in `DECISIONS.md` D121:
each was written by a session that could not see the others, and none was given the job of
being the only one.
