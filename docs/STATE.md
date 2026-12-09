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

**Nothing in this repository is a rewrite candidate.** 41 679 lines of Rust, 436 passing
tests, a window that slices a Benchy and draws its toolpath. What was messy was the record of
it, not the code — and one piece of that record was not merely messy: `docs/DECISIONS.md` had lost
71 of its entries to a truncated write in `fbd42b0`, and they are restored (D130).

## The comparison that settled it, 2026-12-09

The owner's standing bar is *"as buttery as Orca"*, and there are **two different questions**
behind it. Both are answered with Orca, and they are not the same measurement:

1. **"Is the plan good?"** Give Orca *this engine's own* file. `orca-slicer /tmp/nb2.gcode` opens
   straight into Preview, and it draws that plan as smooth shells — rounded bows, continuous
   ribbons, no teeth. That is what proved the "planks and flat lids" were the renderer's
   (`push_chains` dropped every bead under a quarter of its width and capped the hole; fixed,
   D133) and **not** the engine's.
2. **"How should it look?"** Let Orca slice it *itself*: `orca-slicer ~/downloads/3DBenchy.stl`,
   then Slice plate. Drifting between the two is a mistake that cost a session: the first
   comparison says the plan is fine, the second says where it is not, and only the second is a
   reference for appearance.

Pointer input is available on this machine now: `/dev/uinput` already carries an ACL for the
logged-in user, so `nohup ydotoold &` is the whole setup — no root, no group change. With it
Orca's camera zooms and orbits, and a reference view can be chosen instead of borrowed from a
staged screenshot. The recipe is in `docs/DEVELOPMENT.md`, "The same plan, drawn by OrcaSlicer".

**The beads are round now** (D135). They were planks because the section was a box — flat crest,
flat flanks, no valley between two neighbours. The reference's section is a **diamond** (four corners
on the axes, one normal out along each), read this time out of libvgcode's own `cross_section()`
and its `segments.vs` sign table rather than inferred. With a ridge down every bead and a V between
every pair, a wall reads as ribbed round lines and a top surface as parallel tubes:
`/tmp/crop-diamond.png` beside `/tmp/crop-orca.png`, same model at the same scale. Vertex count is
unchanged at four corners.

What it costs, and the reference pays it too: consecutive layers meet ridge-into-V, so a fine groove
runs between them instead of a flush face.

**The lighting follows the camera now** (D136), because OrcaSlicer's does: libvgcode's two lights,
value for value, carried into view space so a bead's crest always catches the key and its far flank
always falls away. The Qt application deliberately pinned the same two lights to the world, and that
is why a wall went flat and crease-less whenever the camera met the light head-on — the "not as
buttery" the owner kept seeing. `/tmp/compare-lights.png` puts Orca's own slice beside both rigs.

What is still the plan's own is written down as **HR-2** and **HR-3** in
`docs/HFW-REQUESTS.md`:

- **HR-2**: five 0.300 mm beads on layer 160's outer wall that step the wall sideways by one line
  width instead of travelling (~`(-7.718,-3.313) -> (-7.418,-3.324)`), and a corner chord budget
  of 3–5 chords where the reference uses 2.
- **HR-3**, the one a reader sees first: a fill bead's centre line lands **on** a perimeter's —
  layer 33, 0.000 mm apart, clearance `-0.400` mm, 56 of 60 fill beads overlapping a wall bead by
  more than 0.05 mm; layer 120's top surface is 7.1 % over the wall band by area. libslic3r
  overlaps the fill into the perimeter deliberately, but by 15 % of a width (0.06 mm), so its
  preview shows the fill bounded by a continuous inner-wall ring instead of the fill's colour
  reaching the outer wall.

**Do not change the engine on the strength of the look alone** — re-run the commands in the two
entries and say which of them the difference is.

## Run it, gate it, look at it

```fish
next-layer-rust                  # shim -> tools/nl-run; prints the binary and its build time
tools/nl-build gate              # fmt --check, clippy -D warnings, workspace tests
fish scripts/test-hfw.fish       # the engine, in ~/dev/HFW (15+ min)
```

Last run, 2026-12-08 (D130, which gated two diagnostics): `tools/nl-build gate` → **436 passed,
15 skipped**, fmt and clippy clean. The engine's own gate, last run 14:52 the same day:
`fish scripts/test-hfw.fish` → **ALL HFW ENGINE CHECKS PASSED**, 733 tests (733 passed, 13
skipped), 0 failures, `corpus PASS` over six jobs — exit 0, and it was run six times that day.
Re-run both before quoting it; do not copy this line into another document.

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

- **Slicing** the Benchy through the engine: **240 layers at 0.2 mm, 3.78 m of filament, 10.01 g,
  103 667 moves** — measured 2026-12-08 with `tools/nl-cockpit start --file ~/downloads/3DBenchy.stl`
  then `cmd slice`, reading the window's own footer, and cross-checked against what
  `./target/debug/nextlayer-desktop --slice --save-gcode /tmp/nb2.gcode ~/downloads/3DBenchy.stl`
  wrote: 4 269 646 bytes, 240 `;LAYER_CHANGE`, header `filament used = 3782.7 mm (10.01 g, 9098 mm3)`.
  It was 3.70 m and 9.80 g on HFW `f6ccb67`; the difference is the stern hatch rim that
  `region_from_contours` used to drop (HFW `06a6f5a`, defect 1 below).
  **The footer's metres and grams are that header line, not a sum of E.** The file's 2 464 unretract
  primes of +0.8 mm restore 2 464 retractions of -0.8 mm, so adding every positive E reads
  5 753.9 mm and is wrong by exactly those 1 971.2 mm. `--slice` exits 0 now; the bug that needed
  `timeout` is closed. HFW's own verifier accepts the file.
- **Model workspace**: import STL/3MF/OBJ, the plate and its bed chrome on every plate,
  click selection, move gizmo with snapping, body drag, numeric transform cards, undo/redo,
  object drawer with visibility and rename, per-object settings and layer bands, multi-plate,
  arrange, orient, bed-boundary warnings.
- **Preview**: role-coloured beads drawn as real extrusions — a box per bead one layer tall with
  normals radial from its centre line, which is exactly how the reference draws them, so a wall reads
  as stacked rounded ribbons rather than as planks (D132); every bead is drawn however short, so a
  corner is corner material and not a hole with a cap either side (D133) — the Feature type card, the
  layer slider, the moves slider, the G-code window, zoom on the control channel.
- **Settings**: 383 of HFW's settings in Qt's pages, `− value unit +` cells, per-row revert,
  overrides that reach the G-code.
- **Files**: project save/open (HFW 3MF, manifest v3, plate beds and print setup), G-code
  export, the unsaved-changes guard.

## What is broken — the list that has to empty before new features

1. ~~**A wall's foot reads as a gap at some junctions.**~~ **Closed 2026-12-08 — and the 2026-12-07
   note that said "the geometry is not missing" was wrong.** The geometry *was* missing: HFW's
   `region_from_contours` partitioned a layer's contours by winding and unioned each group, which
   cannot express a solid island inside a hole. The Benchy's stern hatch rim is that shape, so it
   was absent from every layer between z = 8.6 and z = 10.6 and the walls above it began 2 mm in the
   air. Fixed in HFW `6754b07` (`hfw_kernel::resolve_rings`, one winding-resolved overlay). The
   captures: `screenshot-2026-12-08_fixed_layer43-z8.6-rim-present.png` against
   `screenshot-2026-12-08_layer43-z8.6-no-rim.png`; the plan itself, drawn beside OrcaSlicer's and
   the mesh's own cross-section, is `screenshot-2026-12-08_plan-z9.0-model-vs-hfw-vs-orca.png`.
2. ~~**Walls that start above a cavity are painted as overhang.**~~ **Closed by the same fix**: the
   walls were painted overhang because the engine was right that nothing sat under them. With the rim
   planned the Benchy's overhang wall reads 0.2 % / 234 mm where it read 0.4 % / 456 mm.
3. ~~**Gap fill is 3.8 % of the Benchy's material where the reference prints walls.**~~
   **Refuted 2026-12-07, by measurement, before any code was written against it**: gap infill is
   6 213 mm of path against OrcaSlicer's 6 158 (**+0.9 %**) and 5.0 % of the model's plastic
   against its 5.7 %, and the outer wall matches to 1.3 %. What differs is the *names*: this
   engine calls 11 977 mm "top surface" where Orca calls 3 661, and 8 175 mm of "internal
   bridge" where Orca reports 2 511 - with skin-classed path totalling 35 484 against Prusa's
   35 538 and Orca's 28 425, i.e. the two references disagree with each other by more than
   either differs from this engine. HFW `docs/BUGS.md` has the table and the method note.
4. ~~**`Internal bridge` has a row and no producer.**~~ Closed 2026-12-06: HFW grew the class
   (HFW `d0503bd`, DECISION-21) and the row now reads 9.2 % on the Benchy and 2.0 % on the cube.
   The *speed* keys exist as of HFW `4eb72a5` (DECISION-22) but default to the external bridge's
   value, because the two references disagree and OrcaSlicer could not be measured on this machine to be
   measured against.
5. **No skirt** on the Voron 0.2 preset (it sets `skirts: 0`), so the row reads 0 mm —
   correct for the preset, unverified against one that asks for a skirt.
6. ~~**A click on a legend row does nothing**~~ **Closed 2026-12-09, and it could not be
   reproduced**: a real click on `Outer wall` now reports `Outer wall off` from `cmd roles`, dims
   the row and redraws the model without its walls. Chasing it with a click found a *real* defect
   behind it — the header's `Preview` switch did nothing from the Model screen, because the handler
   asked "is the toolpath showing?" and only acted when it was — fixed, with the four combinations
   tested (D137). The instrument is the new `tools/nl-cockpit click X Y`.
7. ~~**Every press in the viewport opened the plate's `⋮` menu**~~ **Closed 2026-12-09** (D139).
   The plate's furniture is positioned at a camera-projected point, and a button that stands behind
   the near plane projected to 407 086 px wide: its div covered the window and took every press,
   with no tool armed. `chrome_is_sane` now drops an item that is off the canvas or larger than it,
   and five cases pin the rule including that number. Found by clicking a facet, not by a command.
8. ~~**The facet under the pointer is not tinted while `face` is armed**~~ **Closed
   2026-12-09** (D140). Qt's `hoverNode` tints the whole *flat* face — its normal within
   `dot >= 0.9995` of the seed's and its plane within 0.05 mm — lifted `1.004` about the model's
   centre and drawn with `NoLighting`. `orient::face_facets`/`face_patch` are that rule over this
   triangle soup, the renderer grew an `unlit` draw for it (the uniform's spare `tint.w`, so no
   second pipeline), and the viewport tracks the pointer only while the tool is armed.
   Photographed on the Benchy: the cabin's roof, two triangles, one flat cyan face.
9. ~~**The moves slider was drawn through the camera cluster, and a fast layer drag stopped.**~~
   **Closed 2026-12-09** (D140). Qt gives each slider a band and insets everything else by it
   (`main.qml:1682-1827`); `MOVES_BAND` is that band here, the camera cluster sits above it and the
   right column ends above both. A drag now hands the pointer to a shield over the 3D view while a
   handle is held, so it keeps scrubbing after it has outrun the 19 px track — the test fails with
   the shield removed.

## Measured against the Qt reference frame, 2026-12-06

`/tmp/qt-model.png` (the reference) beside `/tmp/nl-model.png` (ours, Benchy, iso, whole plate).
This is the current application-parity list, most visible first. It is *not* an engine list.

| # | difference | where it is fixed |
| --- | --- | --- |
| 1 | ~~Settings row labels are the engine's keys, not the reference's titles.~~ **Fixed 2026-12-07** (HFW `c651608`, HR-1): the surface carries `label` and `full_label` per setting, read from the reference's own definition table, and the Layer height section now draws `First layer height`, `Layer height`, `Max`, `Min` — the reference's rows. Confirmed in `/tmp/labels.png`. | done |
| 2 | ~~No **Home / Preview / Device** in the header.~~ **Partly fixed 2026-12-09** (D144, and D145 for the page itself): the header draws **Home / Model / Preview**, and Home is now Qt's page section for section — pitch, Start cards, Recently opened with stamps, This machine, version line (Qt's narrow form, which is what the reference falls back to without hero artwork). **Device** is still absent — Qt's is an embedded Chromium view of the printer's front end and there is no web engine here. | Device: stage 12/13 (`PARITY-PLAN.md`) |
| 3 | ~~The preset rows carry one button (a gear); Qt carries a **second icon** on the printer row.~~ **Fixed 2026-12-09** (D143): the printer row's `grid_view` opens the machine catalogue — a card of the store's own machines, the one in force ticked, its source directory named. | done |
| 4 | The category strip **wraps to two lines** (`Surface … Adhesion` then `Multi-tool Output Advanced`); Qt fits one row and ends with a chevron. | `shell/sidebar.rs` |
| 5 | The tool rail draws **3 tools in 2 groups with no dividers**; Qt draws 11 in 5 groups. | stage 9e |
| 6 | ~~The plate toolbar carries 7 controls; Qt carries ~16.~~ **Fixed 2026-12-09** (D142): Qt's row was opened and measured — the bar now draws 15 of Qt's 16, in Qt's order with Qt's hints; the missing one is `add_box` (no primitive shapes or modifier volumes yet). | done |
| 7 | The bed is a bare grid with no **VORON artwork** and no `Plate 1` label printed on it. | D58 — the Qt artwork is AGPL; the owner supplies a PNG |
| 8 | The badge reads `v0.1.0`; Qt reads `0.1.2`. | `Cargo.toml` |

Row 1 is done. Rows 2-6 are interface work, in the order listed: the header modes (stage 13),
the preset row second icon, the category strip wrapping to two lines (the cheapest of the
five), the tool rail 3 tools in 2 groups against Qt 11 in 5, and the plate toolbar 7
controls against ~16.

`~/dev/HFW` is clean at `9b99523`, one documentation commit past the pin; the app pins `084874f`, whose
gate is the one that passed after the gap-fill clamp. **The table below is measured at `084874f`**, so there is no "at the pin it reads something else" note any more: the gap
it once described (cone 3351.4, the island-in-hole corpus job +10.3 %) came from measuring a working
tree ahead of the pin, and those commits are the pin now.

## Where the engine stands against libslic3r, re-measured per change

The table is re-measured whenever a change can move it; the last sitting was at engine revision
`cec8ff0`. One log carries the fixture hashes, the engine revision and the slicer builds:

```fish
cd ~/dev/HFW
git rev-parse --short=9 HEAD   # cec8ff0a5, the revision every number below is from
sha256sum fixtures/*.stl ~/downloads/3DBenchy.stl
python3 scripts/oracle.py fixtures/cube.stl fixtures/sphere.stl fixtures/torus.stl \
    fixtures/cone.stl fixtures/bridge30.stl fixtures/overhang.stl fixtures/overhang_span.stl \
    fixtures/overhang_tall.stl fixtures/stress_gear.stl fixtures/taper_wall.stl \
    fixtures/thin_wall.stl ~/downloads/3DBenchy.stl --markdown
python3 scripts/oracle.py fixtures/cube.stl fixtures/sphere.stl fixtures/torus.stl --plate --markdown
python3 scripts/oracle.py fixtures/overhang_tall.stl --support --markdown
```

| fixture | HFW | Orca | Prusa | vs mean | references agree to | between the two references? |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| cube | 3220.5 | 3274.7 | 3307.6 | -2.1 % | 1.0 % | below both |
| sphere | 4875.7 | 4878.0 | 4990.9 | -1.2 % | 2.3 % | below both |
| torus | 2281.0 | 2244.1 | 2328.3 | -0.2 % | 3.6 % | between |
| cone | 3331.5 | 3152.1 | 3355.9 | +2.4 % | 6.1 % | between |
| bridge30 | 2273.3 | 2257.1 | 2391.3 | -2.2 % | 5.6 % | between |
| overhang | 2453.5 | 2451.7 | 2527.2 | -1.4 % | 3.0 % | between |
| overhang_span | 4859.9 | 4637.9 | 4769.2 | +3.3 % | 2.8 % | above both |
| overhang_tall | 4554.5 | 4599.4 | 4696.8 | -2.0 % | 2.1 % | below both |
| stress_gear | 4448.5 | 4537.3 | 4603.1 | -2.7 % | 1.4 % | below both |
| taper_wall | 539.6 | 543.1 | 585.8 | -4.4 % | 7.3 % | below both |
| thin_wall | 89.0 | — | 90.0 | -1.1 % | one reference | one reference |
| **the Benchy** (the integration row) | 10191.1 | 9913.7 | 10547.2 | **-0.4 %** | **6.0 %** | **between** |
| **plate** (cube+sphere+torus) | 10364.3 | 10396.8 | 10626.7 | **-1.4 %** | 2.2 % | below both |
| overhang_tall **with supports** | 7301.4 | 8299.5 | 7509.4 | -7.6 % | 9.5 % | below both |

**Two questions, and they are not the same.** The oracle gates on `|total − mean| / mean ≤ tolerance`
(10 % unless a fixture names its own tolerance), which is a symmetric band around the mean; "between
the two references" is the stricter question of whether this engine's number lies inside the interval
they bound. Both are printed now. Of the 13 rows with two references, **5 are between, 7 are below
both and 1 is above both** (`overhang_span`, by 90.7 mm³ = 1.9 % over PrusaSlicer); the median gap is **−1.40 %** and the mean **−1.53 %**. That is not
noise around the references — it is a systematic under-deposit, and it is the engine's main open
parity question after the defect closed today.

**Every row above is HFW `cec8ff0`, which is what the app pins** (five `rev =` lines in
`crates/nextlayer-hfw/Cargo.toml`) and what the remote carries. The pin was verified end to end: a build
against the local crates (`cargo --config` patches) and a build against the pin write byte-identical
G-code for the Benchy — 240 layers, `filament used = 3854.0 mm (10.20 g, 9270 mm3)` — so the two
are the same engine, not merely the same revision string.

**Three class questions were chased to the end on 2026-12-09 and two of them are not defects.** Gap
fill: the references lap their strands 15 % onto the walls (their beads measure 0.49 and 0.57 mm wide
against this engine's 0.41 at the same length), and lapping here was measured and rejected — it inflates
a free-standing 0.3 mm wall by **38 %** and puts a 1.06 mm bar at 1.107 of its own area. Internal bridges:
squashing them closes the cube to −0.7 % and bridge30 to −0.6 % but takes `overhang_span` to +8.6 % and
the coupon to +2.0 %, and a depth guard does not separate them because both are 10 mm deep. HR-2:
PrusaSlicer's own layer 160 carries the same 0.300 mm sideways move and the same 0.06–0.12 mm chords, so
both items are **withdrawn** — what looked wrong was the renderer, which no longer drops beads. HFW's
`docs/BUGS.md` B-7 has the three tables; the two decisions it leaves (over-extrude 15 % on purpose, or
keep exact sections; and what separates a span from solid fill over sparse) are the owner's, not a bug fix.

**Gap fill had an unprintable bead in it, and that is closed.** The gap pass measures the gap at every
sample and the writer takes the width per point, but the lane count is cut from the piece's mean, so a
local pinch left a single bead at that width: on the Benchy this engine emitted gap-fill beads **1.15 mm**
wide, which is 2.9 line widths, against PrusaSlicer's widest 0.68 and OrcaSlicer's 0.65. Each point
width is now clamped to `w_max` and a test holds it; no panel row moved by more than 0.1 %. **What is
still open is which strips count as a gap**: the Benchy's thin class is 502.6 mm³ against 565.0 and
632.4, taper_wall's is 19.0 against 59.3 and 65.2, and the torus's is 19.1 against 4.5 and 7.0 — two
errors in opposite directions that one number cannot tune. HFW's `docs/BUGS.md` B-6 has the tables.

**The one short layer of a boxy part is an internal bridge, and it stays short for now.** On the cube
z = 19.20 is the only layer outside 1.6 % of the reference mean (77.86 against 106.22), and it is the
one layer of that shape this engine prints as an internal bridge. Both references squash an internal
bridge to a nozzle-diameter bead — measured off their own G-code, 0.1284 and 0.1256 mm³/mm against this
engine's 0.0800 — so squashing it here closes the cube to −0.7 %. It was measured and **not shipped**:
the same change takes the torus to +4.9 %, the coupon to +4.0 % and the Benchy to +4.1 %, because this
engine tags four torus layers (32-35) as bridges and both references tag none — a shell band 1 mm deep
against the cube's 7 mm. HFW's `docs/BUGS.md` B-5 has the tables, the ruled-out causes and the question
that settles it.

**Three rows moved again on 2026-12-08, and the second half of HFW's B-4 is the reason.** A bridge over
air and a bridge resting on sparse fill are now two kinds, and only the first gets the nozzle-tall bead:
bridge30 **-3.8 -> -2.2 %** (its deck 967.4 against the references' 946.9-1 057.4), torus
**+1.2 -> -0.2 %**, overhang **-1.6 -> -1.4 %**. The cost is `overhang_span` **+1.4 -> +3.3 %**, the one
row above both references, because this engine tags its whole 800 mm² underside as a span and they
tag less of it.

**Three instrument defects were found and fixed while making this table, and each had been shaping a
published claim.** (1) `--layers` printed nothing when `--markdown` was also given, because the
per-layer reporter sat inside the other output branch — so "the per-layer mode does not work" was a
switch bug, not a missing feature. (2) The class buckets knew Orca's and this engine's "Gap infill"
but not PrusaSlicer's "**Gap fill**", so 632 mm3 of the Benchy's gap fill was filed under `other` and
the `thin` row read as though Prusa emitted none: the Benchy's thin class is **−15.1 %**, not the
+79.9 % this file carried for a day. (3) This engine's own "Overhang wall" and "Bridge" matched no
bucket, so they were counted in the total and in no class; the table now prints `other` whenever it
is non-zero, so its classes add up to its own total.

**What the references cannot tell you.** They are two builds of one lineage, so their agreement
bounds noise, not truth. Where they disagree by 6 % (the cone) or 9.5 % (supports) the conformance
question is "is this engine between them", not "is it close to them". The plate row is the strongest
of the set because it also tests additivity: this engine's plate (10439.8) is **−0.05 %** of its three
parts sliced alone (3233.7 + 4898.0 + 2312.9 = 10444.6).

Every number before 2026-12-07 in this file's history was a comparison against **PrusaSlicer alone**:
OrcaSlicer 2.5 stores its presets in a binary `ZCRO` format the script could not read, and the report
then printed `reference spread 0.0%` — one reference compared with itself. Anything read from that
history is one-sided.

**By class on the Benchy**: wall **−0.3 %**, skin **+6.5 %**, sparse **−8.8 %**, thin **−16.0 %**. Wall
was −3.2 % before HFW `6754b07`; the missing hatch rim was 20.9 % of the wall class on the
`island-in-hole` job and 173.3 mm3 of the Benchy's 186.4 mm3 gain. The old 13.8 % "wall disagreement"
was itself an instrument fault: PrusaSlicer runs Arachne and OrcaSlicer classic, and under Arachne a
thin wall is classed as perimeter, so 624 mm3 moved between two rows while the total changed by 0.4 %;
with `perimeter_generator = classic` on both, the references' walls read 5787.8 against 5651.5
(2026-12-07's run; on the table above, a later run, OrcaSlicer's walls read 5667.6). The
differences that remain are skin and infill policy, not walls.

**The infill anchor is still the one unexplained mechanism.** Re-measured 2026-12-07 on the torus at
the oracle's settings:

| | filament |
| --- | ---: |
| HFW, `infill_anchor` at its default | 927.6 mm |
| HFW, `infill_anchor = 0` | 832.4 mm |
| PrusaSlicer, its default | 964.6 mm |
| PrusaSlicer, `--infill-anchor 0` | **964.6 mm - unchanged** |

The reference's anchor costs it nothing; this engine's costs 95.2 mm on this shape (it was 149.8 mm
before `link_zigzag` was confined to the ZigZag pattern). The torus is `+1.8 %` of the two-reference
mean with the anchor on, so it is no longer a defect on the total - but the mechanism is unexplained,
and a mechanism that happens to land inside a band is not the same as a right one.

## Done 2026-12-06: the profile reaches objects, and the internal bridge is a re-plan

HFW `9e40310` on `origin`; the five `rev =` lines name it. HFW's DECISION-20 has the diagnosis.

Two things landed, one of them a defect the round-trip test had been holding:

- **The profile now reaches an object that carries an override.** `capi::plan_plate` layered the
  profile onto the plate's settings alone, so an overridden object printed with
  `Settings::default()` plus its override — `bridge_density` 1.00 where `profiles/voron_klipper.cfg`
  says 1.05. `Plate::with_settings` layers the profile everywhere and puts each object's own keys
  back on top.
- **The internal bridge is a re-plan.** A solid layer resting on sparse fill has its solid lines
  replaced by one bridge family at the angle that lands on the most of the sparse below; the layer
  above rests on that solid and is skin again.

Gate after the bump: **432 passed, 17 skipped**. HFW's own: 712 run, 711 passed, 1 failed (the
engraving test, open).

Benchy, re-measured through the cockpit (`tools/nl-cockpit start --file ~/downloads/3DBenchy.stl`,
`cmd "preset machine Voron 2.4 350"`, `cmd slice`, `cmd "wait 300"`, `state`): **240 layers,
3.68 m, 9.74 g, 96 128 moves, 1h18m**, with the feature panel split **`Bridge` 0.7 % / 817 mm** and
**`Internal bridge` 9.2 % / 11.29 m** — the split both reference slicers make, where before the
whole 11.29 m was carried by `Bridge`. The 9.74 g is not comparable with the 10.89 g above: that
figure is PLA at 1.24 g/cm³, this one is the `2.4 ABS` preset at 1.04. On the cube the same build
shows `Internal bridge` 2.0 % / 784 mm and `Bridge` 0.0 %, the row lighting up on a model with no
overhang at all — which is what makes it the internal class rather than an overhang bridge. Moves
against the earlier 81 294: **96 128**, and the volumetric cap now applies to internal bridges as
it does to external ones, which is why the filament reads 3.68 m where the relabelled run read
3.65 m.

**Follow-on, same day: `internal_bridge_speed` and `internal_bridge_acceleration`** are real keys in
HFW `4eb72a5` (DECISION-22) — before that, `internal_bridge_speed` was a dialect *alias for
`bridge_speed`*, so an Orca profile asking for a 150 % internal bridge speed set the external
bridge's speed instead. The default is the bridge's own value, so the pin bump changes nothing this
application prints: the Benchy re-measured at the same 3.68 m, 9.74 g, 96 128 moves, `Bridge`
0.7 % / 817 mm and `Internal bridge` 9.2 % / 11.29 m.

Both keys are on the layout's `NOT_PLACED` list, with the reason written next to it: **Qt's panel has
no such control**, so drawing one would add a control the reference application does not have. The
layout test is what noticed them — it fails on any engine setting that is on no page and not named,
which is exactly the guard it was written to be.

**Follow-on: a plate is not the sum of its objects.** HFW `d93e780` (DECISION-25). The vertical
shell's band was read from the whole layer's area and perimeter, so an island tapering beside a
cube gave the *cube* a band it had not earned — 8672 cells of skin against 0 with the cube alone —
and the bridge re-plan then turned the cube's fill into internal bridges on nine layers. The band
is now a property of one body (`bodies()` splits a ring group from its holes), and on a
single-object layer the arithmetic is identical by construction, which is why this application's
usual models were unaffected. HFW's gate is **green for the first time**: exit 0, *ALL HFW ENGINE
CHECKS PASSED*, 713 tests (713 passed, 13 skipped) and 89 verified shell checks.

**And the plate caught what the gate could not.** The first pin of that fix made the Benchy's
planning worker panic — a slice contour can arrive empty, and `bodies()` probed `rings[0][0]` on it;
after that, a body too narrow for the ring it was asked to carry sent a degenerate segment into
`i_overlay`, which asserts on it. HFW's fixtures have neither, so the engine's own gate was green
over both. Two guards and two tests later (`d93e780`), the Benchy slices at **3.71 m, 9.81 g,
97 005 moves** — slightly more shell than the 3.68 m before it, because a layer with disjoint rings
now gives each its own band instead of one shared one.

**A trap this run paid for, now closed in the tool.** `tools/nl-build gate` runs clippy, which
checks the binary and never links it, so a green gate sat over an executable built before the class
existed; and an engine pinned by git revision leaves no local file whose timestamp would give the
staleness away. `tools/nl-cockpit start` now builds before it launches — 2.7 s when nothing
changed — so what the loop photographs is always what the tree says.
## Done 2026-12-06: a wall's bead width comes from the strip it runs along

HFW commit **f0f1ff3** (local; see "the pin" below). D124 named it, D125 records it.

Before: four wall thicknesses mis-filled — 1.5 mm laid 106.4 % of its own area, 1.7 mm 94.4 %,
2.2 mm 108.5 %, 3.2 mm 93.7 %. After: **all 28 swept widths from 0.46 to 3.2 mm are within 1.2 %**
of their own area, worst 98.8 %. The pinned test is now the sweep, not a table of eight.

Nothing that carries a pinned number moved: Benchy 3614.6 mm, cube 1138.6 mm, the three oracle
totals (−1.7 % / −3.3 % / −10.7 % against PrusaSlicer), the Benchy's z = 10.8 plan at 504 wall
vertices and 7 gap strands. Slice CPU **not measured** — see the note below.

**Slice CPU: measured with `perf`, and the instrument was the whole problem.** Wall time on this
machine spreads 80 % between minutes when something else is slicing. `perf stat -e instructions:u`
spreads **0.016 %** over five runs of the same binary. That is how this engine gets timed from now
on, loaded or not:

```
perf stat -e instructions:u ./target/release/hfw-cli <model> --profile <p> --gcode /tmp/x.gcode
```

Measured for the sphere shell change, load average 0.6, five runs: **10.571 G** instructions before
the band and **13.413 G** after — +27 %, which is the setting's own 12 % more plastic plus a denser
solid class, not a regression: instructions per millimetre of filament move 5.74 M → 6.49 M, and
user time 2.17 s → 2.61 s. Rebuilding the band on a rasterised distance field was tried and measured
13.28 G — 1 % cheaper and 0.8 % less accurate, so it was rejected. **Every absolute CPU figure in
this file's history before this line was a wall clock under load and cannot be compared with
anything**, the 7.465 s and 9.09 s included.

The engine's own suite is **705 passed, 1 failed**; the one failure is
`hfw-capi --test abi::text_crosses_the_abi_and_engraving_removes_material`, which reproduces with
this change stashed. It is its own open defect (HFW `docs/BUGS.md`).

**Pushed and pinned.** HFW `master` is at `f0f1ff3` on `origin` (it has since moved to
`4eb72a5`; the pin, the gate and the capture below are what today's lines record), and the five `rev =` lines in
`crates/nextlayer-hfw/Cargo.toml` now name it, so the application slices with the new rule. Gate
after the bump: **432 passed, 17 skipped**. Photographed at yaw −45, pitch 32, distance 113.8:
240 layers, 3.44 m, 9.10 g, 81 294 moves, 9 roles — **those totals are now stale**: with HFW
`630b073` the engine lays 3791.0 mm of filament on the Benchy against the 3614.6 mm recorded when
this capture was made, so the preview must be re-photographed. The old capture is kept because it is
still the record of what that build produced, which is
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
2. ~~**`ensure_vertical_shell_thickness = enabled`**~~ — **done, HFW `215f600`.** Measured
   first, then implemented: the sphere's `enabled` went **1842.0 → 2065.9 mm** against the
   reference's 2074.72 (**−0.43 %**), `partial` stayed at 1842.0, cube 1359.3 and torus 877.3 did
   not move, and the settings surface's row flips `partial` → `applied`. The rule, the ten layers
   that still differ and the trap (a band measured from the part boundary is invisible, because the
   perimeters have already covered it) are in HFW `docs/BUGS.md` and `DECISION-18`.
3. ~~**The engraving bug.**~~ **Closed:** the test was wrong, not the engine. An engraving costs
   more wall than the void it cuts saves, so a falling total was never the property to check;
   the instrument now checks the per-layer rise, the walls a stroke earns and the bridge over
   it.    the suite is green for the first time in its recorded history: 716 of
   716 HFW tests, and `fish scripts/test-hfw.fish` exits 0.
4. ~~**HR-1, the settings labels.**~~ **Done 2026-12-07** (HFW `c651608`): the surface publishes
   `label` and `full_label` per setting, read from the reference own definition table, never typed, and the
   settings page draws `Max`, `Min`, `Perimeters` - the reference rows. Photographed.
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
| sphere | shell thickness on a dome | **−0.43 %** with `enabled` (was −11.2 %); −0.7 % at `partial` |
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

The tool rail draws **4 of Qt's 13** — the whole first group, `move · rotate · scale · face`
(D138, and `face` complete since D140). **Home / Welcome / Device / the setup flow** and the
**per-scope preset editors** are not started; **Save-as for presets** is the next library step;
**G-code thumbnails** and **Moonraker upload** are stage 12; **calibration** is stage 14.

The preview legend gained its picker (D141): **Feature type**, **Height** and **Line width**, on
libvgcode's own eleven-colour ramp, with a row per value the print actually has. That is 3 of Qt's
**13** view types. The rest, and the **Options** group of **nine** toggles
(`GcodeView.cpp`, `VIEW_TYPE_ENTRIES` and `OPTION_TYPE_ENTRIES`), need engine data and are asked
for as **HR-4** (travel/wipe/retract/seam geometry) and **HR-5** (speed, flow, fan, temperature per
move, plus per-layer time — Qt's `Time` column is in the same request).

Two defects of the same family as D137/D139 were found by clicking rather than by command and are
worth remembering when the rail grows again: a control can answer `cmd` and not a pointer.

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
