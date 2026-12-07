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

## The next piece of work: an exact medial-axis wall (engine side)

D116 measured the medial-axis mode and it is not ready to become the default: it gets better
material ratios (torus 1.0027 against 1.0151) but its wall paths are iso-lines of a distance
field sampled on a 0.2 mm grid, so on the Benchy's tapered bow they step by 0.1–0.2 mm with
slivers between — the −6.7 % of filament is those slivers. The references do not sample; they
decompose the layer's skeleton and offset the true polygon along each branch.

Acceptance, all four measurable on this machine:

1. The eleven bars in `crates/walls/tests/field_beads.rs` (`what_each_mode_covers_on_a_bar`)
   cover their own area within 2 %. Today the ladder misses 1.4 mm (+14 %) and 0.46 mm (+73 %).
2. The Benchy's z = 10.8 outer wall is as smooth as `--mode hfw`'s: same order of vertex
   count, no 0.1 mm steps.
3. Material ratios no worse than today's: cube 1.0070, sphere 1.0037, torus 1.0151.
4. Slice CPU on the Benchy (240 layers, `profiles/voron_klipper.cfg`) within 10 % of 8.50 s.

Until all four pass, `Mode::Hfw` stays the default: a hole in a wall is worse than an extra
bead. Where it goes: `crates/walls/src/poly.rs`, `ladder`; the instruments and the pinned
numbers are in `docs/archive/NEXT-SESSION.md`.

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
