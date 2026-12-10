# nextlayer-rust-claude.md

**Revision 2 — 2026-12-08, after an external review.** Six things changed, all of them the
reviewer's: the conformance metric is now reported as two questions (symmetric tolerance *and* strict
interval membership) instead of one loose one; the filament-accounting percentages are corrected to
13.3 % and 34.3 %; the `thin` class figure is corrected from +79.9 % to −15.1 % (a bucket bug in
`scripts/oracle.py`, not an engine defect); T1's record requirement is a numbered decision, not a
commit message; a corpus band is described as a guard and never as proof; and this file's paths are
written as variables (`$HFW_REPO`, `$APP_REPO`, `$BENCHY_STL`, `$CAPTURE_DIR`) rather than as
home directories, because it is tracked in a public repository.

> **As of 2026-12-08.** This is a work order, not a status report: its "state you inherit" section
> describes the day it was written, and it predates the whole Device/CEF arc (D148-D173), so it says
> nothing about the printer screen, the embedded page or the current 504-test gate. The present is
> `docs/STATE.md`; the numbered record is `docs/DECISIONS.md`.

**This file is a work order, not a status report.** It is written by the pi agent that has been
working in these repositories, addressed to the next agent (Claude) that will review and continue the
work. Everything the previous agent learned, could not verify, or got wrong is in here, together with
the tasks, the acceptance criteria and the return format. Nothing in it needs to be relayed to the
owner first: the owner hands this file over and reads what comes back.

Two repositories, one program:

| repo | what it is | relationship |
| --- | --- | --- |
| `$HFW_REPO` | the slicing engine, 69 k lines of Rust | owned by this project; pinned by the app |
| `$APP_REPO` | the desktop application (GPUI + wgpu) | depends on HFW by git revision, never by C ABI |

`$QT_REPO` (Qt/QML) is the **reference**: it runs the same HFW engine, so it is the standard
for the *interface* and never for the engine.

---

## 0. The goal, and what "as good" means

The owner's standing requirement, in their words:

> "I want HFW and nextlayer-rust to be better or at least as good as libslic3r and prusa/orca."

That splits into two claims that are measured differently, and mixing them up has burned this project
repeatedly:

1. **The engine, against libslic3r** (OrcaSlicer and PrusaSlicer are the instruments — programs run to
   produce a number, never dependencies). "As good" = the deposited plastic on a fixed corpus is
   inside the two references' own disagreement, on every shape, and the *classes* agree where the
   references agree with each other.
2. **The application, against the Qt NextLayer** = same look and same function on the same model.
   "As good" = `docs/QT-PARITY-SPEC.md`'s measured geometry, tokens and behaviour, compared on live
   full-size captures, and the parity table in `docs/STATE.md` closed row by row.

Where the project stands today, measured (details and commands in §2 and §3):

- the engine's total on the Benchy is **−0.4 %** of the reference mean, inside their **6.0 %** spread;
- two different questions, and this file reported only the loose one until an external review
  pointed it out. The oracle gates on `|total − mean| / mean ≤ tolerance` (10 %), a symmetric band
  around the mean. "Between the two references" is stricter: 6 of the 13 rows with two references
  are between, **7 are below both, none is above both**; median gap **−1.60 %**, mean −1.79 %. The
  engine is systematically low, not noisy;
- by class on the Benchy: wall **−0.3 %**, skin **+6.7 %**, sparse **−9.0 %**, thin **−15.1 %** —
  so the two that disagree are skin, which is over, and sparse plus thin, which are under;
- the application is at parity on most surfaces and behind on a finite, listed set (§5.5).

The engine is **not** a rewrite candidate and neither is the application. 41 746 lines of Rust in the
app, 69 523 in the engine, 432 application tests, 724 engine tests, a window that slices a Benchy.

---

## 1. Read this before anything else

### 1.1 Reading order, and the one document that means "now"

`AGENTS.md` here (repo rules) → `$AGENT_HOME/agent/AGENTS.md` (machine rules) → `docs/STATE.md`
(**the only file that claims to describe the present**) → `docs/DECISIONS.md` only through
`docs/INDEX.md` (it is 949 lines; whole-file reads eat the context before the work starts) →
`docs/ARCHITECTURE.md` / `DEVELOPMENT.md` for the code map and the build.

Everything else in `docs/` is reference, record or archive: `QT-PARITY-SPEC.md` (the target),
`FEATURES.md` (an inventory), `PARITY-PLAN.md` (the order), `HARVEST.md` (what is worth lifting
from the Qt repository), `BUGS.md` (live defects), `LEARNING-GUIDE.md`.

### 1.2 The project memory is unreadable to an agent in this sandbox

`AGENTS.md` says to read `$AGENT_HOME/projects-memory/nextlayer-rust/MEMORY.md` first and to write
findings there "at the moment of discovery". In this harness that path is refused:

    path escapes project root: $AGENT_HOME/projects-memory/nextlayer-rust/MEMORY.md
    (root: $APP_REPO). $AGENT_HOME is a protected location …

It can be lifted with `lean-ctx allow-path $AGENT_HOME/projects-memory/nextlayer-rust`, which has not
been done. Consequence: **the durable memory rule silently does not apply, and every session
re-derives the same findings** — this is why the same defect was "fixed" twice in the renderer before
being found in the engine. Until the path is allowed, findings belong in HFW `docs/BUGS.md`,
`docs/STATE.md`, or a numbered decision.

### 1.3 A pin bump cannot name an unpushed commit

`crates/nextlayer-hfw/Cargo.toml` pins HFW by git revision against
`https://github.com/CWebb89/HFW`. Cargo cannot resolve a commit that only exists locally, so **engine
work cannot reach the application until HFW is on GitHub**. The order that works:

    fix in HFW → fish scripts/test-hfw.fish → commit → push → bump the five rev = lines
    → tools/nl-build gate → tools/nl-cockpit start … shot

For a *look* before the push, an untracked `.cargo/config.toml` with
`[patch."https://github.com/CWebb89/HFW"] hfw-engine = { path = "…" }` (all five crates) builds the app
against the working tree; restore `Cargo.lock` and delete `.cargo/` afterwards. That is how today's
before/after captures were made.

### 1.4 There is no pointer injection on this machine

Nothing here can click. The window takes text on a Unix socket (`tools/nl-cockpit`) and captures
itself. A control that cannot be driven by a command cannot be checked — that is why the legend row's
click defect (§5.2) is still open.

### 1.5 Tool cheat sheet (all of these exist today)

    $AGENT_HOME/agent/bin/pi-lsp-clean / pi-lsp-fix     # only after pi update --extensions
    tools/nl-build gate|test|check|build|release  # memory-capped cargo; gate = fmt+clippy+tests
    tools/nl-cockpit start|cmd|state|run|shot|stop|view|orbit|zoom|frame|reset|camera|select
    tools/docs-index [--check]                    # regenerates docs/INDEX.md; CI checks it
    tools/nl-run                                  # the app, built first
    fish scripts/test-hfw.fish                    # HFW's gate, ~13 min, run it whole
    python3 scripts/oracle.py <models…> --markdown [--layers] [--keep]   # engine vs references
    python3 scripts/corpus.py --record|--check|--show                    # fixed jobs, drift guard
    python3 scripts/make_island_fixture.py                               # regenerates the B-2 fixture
    git check-ignore -v <path>                    # before committing anything that looks local

Machine facts that break scripts: shell is **fish** (the agent's shell is POSIX sh — do not paste
fish); `hyprctl dispatch workspace N` is a no-op, use
`hyprctl dispatch 'hl.dsp.focus({workspace="N"})'`; never `pkill quickshell` (it takes the live
desktop shell); 16 GB RAM and zram-only swap, so heavy builds go through
`systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- <cmd>`.

---

## 2. The state you inherit — verified 2026-12-08, on this machine

| repo | HEAD | tree | remote |
| --- | --- | --- | --- |
| `$HFW_REPO` | `9eb36b3` "The bead's section is the writer's contract, and ;WIDTH: names the bead" | clean | **5 commits unpushed** (`887146c`, `0173e88`, `e20458a`, `a2d926f`, `9eb36b3`) |
| `$APP_REPO` | the newest of its unpushed commits (two HFW pin bumps, a STATE/BUGS correction, the corrected engine table) | clean | **unpushed** — `git log --oneline @{u}..HEAD` lists them |

Gates, run today, read not inferred:

| gate | command | result |
| --- | --- | --- |
| engine | `fish scripts/test-hfw.fish` | `ALL HFW ENGINE CHECKS PASSED`, exit 0; **724 tests run, 724 passed, 13 skipped**; `corpus PASS` over six jobs. Run twice today, both green. |
| application | `tools/nl-build gate` | **432 passed, 17 skipped**; fmt and clippy clean. Run three times today (each pin). |

Slice, Benchy, app preset (Voron 2.4 350 / Voron 0.2 / 2.4 ABS), engine at `06a6f5a`:

| | value |
| --- | --- |
| layers | 240 at 0.2 mm, top 48.00 mm |
| filament / mass / moves (footer and G-code header) | **3.78 m / 10.01 g / 103 667 moves**; header `filament used = 3782.7 mm (10.01 g, 9098 mm3)` |
| G-code written by `--slice --save-gcode` | 4 269 646 bytes, exit **0** |
| preview | 84k beads, 10 roles |
| before today (HFW `f6ccb67`) | 3.70 m / 9.80 g / 100 855 moves |

Captures made today, in `$CAPTURE_DIR/` (all of them are full-window, 1920×1080):

- `screenshot-2026-12-08_11-46-27.png` — the owner's report, before anything: everything orange and the
  stern hatch rim apparently floating.
- `screenshot-2026-12-08_layer43-z8.6-no-rim.png` — before: layer 43 (z = 8.6), the rim is **absent**
  from the plan.
- `screenshot-2026-12-08_layer54-z10.8-rim-appears.png` — before: layer 54 (z = 10.8), the rim
  appears for the first time, **pink (`Overhang wall`)**, 2.1 mm above the deck.
- `screenshot-2026-12-08_fixed_layer43-z8.6-rim-present.png` / `…_fixed_layer54-z10.8-rim-on-deck.png`
  — after the fix: present at 8.6, orange, meeting the deck.
- `screenshot-2026-12-08_pinned_layer43-z8.6.png`, `…_pinned_benchy-240-layers.png` — the same, on the
  **pinned** revision, so they are what the tree builds, not what a local patch built.
- `screenshot-2026-12-08_plan-z9.0-model-vs-hfw-vs-orca.png` — three 2-D panels at z = 9.0: the mesh's
  own cross-section, HFW's plan, OrcaSlicer's plan. The mesh and Orca have the rim; HFW's does not.

---

## 3. The parity evidence

### 3.1 The engine against both references, 12 models, one run, 2026-12-08

`python3 scripts/oracle.py fixtures/cube.stl fixtures/sphere.stl fixtures/torus.stl
fixtures/cone.stl fixtures/bridge30.stl fixtures/overhang.stl fixtures/overhang_span.stl
fixtures/overhang_tall.stl fixtures/stress_gear.stl fixtures/taper_wall.stl
fixtures/thin_wall.stl $BENCHY_STL --markdown` → 12/12 `PASS`, mm³ of plastic:

| fixture | HFW | Orca | Prusa | vs mean | references agree to |
| --- | ---: | ---: | ---: | ---: | ---: |
| cube | 3233.7 | 3274.7 | 3307.6 | −1.7 % | 1.0 % |
| sphere | 4898.0 | 4878.0 | 4990.9 | −0.7 % | 2.3 % |
| torus | 2312.9 | 2244.1 | 2328.3 | +1.2 % | 3.6 % |
| cone | 3351.4 | 3152.1 | 3355.9 | +3.0 % | 6.1 % |
| bridge30 | 2199.9 | 2257.1 | 2391.3 | −5.3 % | 5.6 % |
| overhang | 2449.5 | 2451.7 | 2527.2 | −1.6 % | 3.0 % |
| overhang_span | 4655.0 | 4637.9 | 4769.2 | −1.0 % | 2.8 % |
| overhang_tall | 4550.5 | 4599.4 | 4696.8 | −2.1 % | 2.1 % |
| stress_gear | 4488.7 | 4537.3 | 4603.1 | −1.8 % | 1.4 % |
| taper_wall | 539.5 | 543.1 | 585.8 | −4.4 % | 7.3 % (expected divergence: widths below one bead) |
| thin_wall | 89.0 | — | 90.0 | −1.1 % | one reference only (references substitute a full-width bead for a 0.3 mm wall) |
| **the Benchy** | **10194.5** | 9913.7 | 10547.2 | **−0.4 %** | **6.0 %** | between |
| **plate** (cube+sphere+torus, `--plate`) | 10439.8 | 10396.8 | 10626.7 | −0.7 % | 2.2 % | between |
| `overhang_tall` **with supports** (`--support`) | 7297.5 | 8299.5 | 7509.4 | −7.7 % | 9.5 % | below both |

Add the last column to the first eleven rows from the same log: sphere, torus, cone, overhang_span and
the Benchy are between; cube, bridge30, overhang, overhang_tall, stress_gear and taper_wall are below
both; thin_wall has one reference. The plate is −0.05 % of its three parts sliced alone, which is the
additivity check.

Three instrument defects in `scripts/oracle.py` were found and fixed while making this table, and the
reviewing agent must assume the same class of defect exists elsewhere in it: `--layers` printed
nothing under `--markdown` (the reporter sat inside the other output branch); the buckets knew
"gap infill" but not PrusaSlicer's "**gap fill**", so 632 mm³ of the Benchy's gap fill was filed as
`other` and the `thin` row read as if Prusa emitted none; and this engine's own "Overhang wall" and
"Bridge" matched no bucket, so they were counted in the total and in no class. The table now prints
`other` whenever it is non-zero so its classes add up to its own total.

### 3.2 The corpus: six fixed jobs, the drift guard, and what the gate actually enforces

`corpus/jobs.toml` (each job's settings are held equal for all three slicers) and
`corpus/baseline.json`:

| job | HFW | Orca | Prusa | gap | band |
| --- | ---: | ---: | ---: | ---: | ---: |
| cube-0.2 | 3233.7 | 3274.7 | 3307.6 | −1.75 % | 10 % |
| sphere-0.2 | 4898.0 | 4878.0 | 4990.9 | −0.74 % | 10 % |
| stress-pattern (grid, density 0.5) | 5585.4 | 5574.5 | 5670.5 | −0.66 % | 10 % |
| thin-wall (density 0, 2 walls) | 89.0 | — | 90.0 | −1.13 % | 10 % |
| overhang-support (supports on) | 6734.7 | 7652.7 | 6623.9 | −5.65 % | 6 % |
| island-in-hole (**new today**) | 4201.0 | 3785.5 | 3834.7 | **+10.26 %** | **12 %** |

The corpus enforces two things, and they are different: **drift** (default 1 %: the engine's own number
may not move from the recorded baseline, whatever the references say) and **band** (the gap to the
reference mean). `--check` fails on either. It runs inside `fish scripts/test-hfw.fish`.

### 3.3 The Benchy by class, before and after today's fix

| class | before | after | Orca | Prusa | after vs mean |
| --- | ---: | ---: | ---: | ---: | ---: |
| wall | 5535.2 | **5708.5** | 5667.6 | 5787.8 | **−0.3 %** |
| skin | 2823.4 | 2888.3 | 2456.8 | 2958.2 | +6.7 % |
| sparse | 1085.2 | 1089.4 | 1224.3 | 1168.8 | −9.0 % |

The before column is the 2026-12-08 unpatched run at the same settings for wall/skin/sparse/thin; the
after column is the single-session run above. The `+79.9 %` this file carried for a day was the
Prusa "Gap fill" bucket bug, and the true thin figure is −15.1 %.
| thin | 499.9 | 508.3 | 565.0 | **632.4** | **−15.1 %** |
| total | 10008.1 | **10194.5** | 9913.7 | 10547.2 | −0.4 % (−2.2 % before) |

### 3.4 Where today's extra plastic went (app preset, role by `;TYPE:`)

| role | Δ path | Δ volume |
| --- | ---: | ---: |
| Inner wall | +3.4 % | +3.5 % |
| Outer wall | +2.8 % | +3.0 % |
| Internal solid infill | +12.3 % | +12.6 % |
| Sparse infill | −0.4 % | −0.3 % |
| Gap infill | +2.5 % | +1.4 % |
| Top surface | −4.1 % | −4.1 % |
| Internal bridge | −10.8 % | −10.8 % |
| Bridge | −10.4 % | −10.4 % |
| **total** | **+2.3 %** | **+2.3 %** |

So ~145 mm³ left the top-surface and bridge classes and arrived as walls and internal solid infill.
The totals moved toward the references; the *names* moved too, which matters for §5.1's sibling
finding and for anything that quotes a class.

### 3.5 The new fixture, and why it is sensitive

`fixtures/island_in_hole.stl` — a tube (outer radius 18, bore radius 10, 10 mm tall) with a
10 × 10 × 10 pillar standing in the bore, so every layer is three loops: outside, hole, and a solid
island inside the hole. 780 triangles, signed volume **8032.14 mm³** against **8037.17** for the exact
shape (the difference is the 96-gon bore), sha256
`5692cfc2e77471a370bf042e6527b27308fef559732fc49d8197cbb31b89b56b`, regenerated by
`scripts/make_island_fixture.py` (deterministic; rerunning it must not change the file's slice).

Sensitivity, measured by adding and deleting the pillar's 12 triangles:

| | this engine | Orca | Prusa |
| --- | ---: | ---: | ---: |
| wall class with the pillar | 1519.4 | 1518.1 | 1519.0 |
| wall class without it | 1256.6 | 1255.6 | 1255.3 |
| **wall class change** | **+262.8** | **+262.5** | **+263.7** |
| total without the pillar | 3241.9 (−1.1 %) | 3257.3 | 3296.4 |

A resolver that drops the island loses 20.9 % of the wall class, which is far outside the 1 % drift
guard. That is what makes the job a guard rather than decoration.


---

## 4. What was fixed today, and the evidence trail

**Symptom.** In the window, the 3DBenchy's stern hatch rim read as floating: its walls first appeared
at z = 10.8, about 2 mm above the deck, and the engine coloured them `Overhang wall` (pink) — its own
statement that nothing was under them.

**Cause.** HFW `region_from_contours` sorted a layer's contours by winding (counter-clockwise adds
material, clockwise removes it), unioned each group, and subtracted one from the other. That algebra
cannot express **a solid island inside a hole**, and the rim is exactly that. Either it joined the
solid union — swallowed, because it lies inside the hull's outline — and the interior hole then
subtracted it, or it joined the hole union and vanished into the interior. Both routes deleted the
feature, on every layer between z = 8.6 and z = 10.6.

**Proof, three independent readers at z = 9.0** (same model, same placement):

| reader | the rim is in the layer |
| --- | --- |
| the STL's own triangle/plane intersection | yes — 158.8 mm² at x −17.6…−1.8 |
| OrcaSlicer 2.5.3's G-code | yes |
| PrusaSlicer 2.9's G-code | yes — `Perimeter` walks it from (−17.7, 4.55) round |
| this engine, before the fix | **5 contours sliced, 3 rings in the region, 6 wall paths** |
| this engine, after the fix | **11 wall paths** |

**Fix.** HFW `6754b07`: `hfw_kernel::resolve_rings` resolves the whole contour soup in one pass by
winding number (`i_overlay`, `OverlayRule::Subject` + `FillRule::Positive`), and
`region_from_contours` is that one call. HFW `44a5ab7` added the fixture and the corpus job; HFW
`06a6f5a` added the generator for the fixture. The application pinned `06a6f5a` in its newest unpushed
commit.

**Why the renderer was innocent, and how that went wrong before.** Two earlier sessions "fixed" this
in `crates/nextlayer-render/src/scene.rs` — D105, D106, D111, D112, D113 changed the bead's
cross-section because a wall's foot looked like a wedge of air. Those changes are real improvements
and are tested (`a_bead_has_a_flat_foot_so_a_wall_does_not_float`), but the 2 mm void was not a
drawing artefact: the plan had a hole in it. `docs/BUGS.md` in the app carried the wrong conclusion
and was corrected today. **The general rule this cost four sessions to learn: a "looks wrong" report
is a plan question until the plan has been checked, and the plan can be checked in two captures
(`layer N`, `layer N+1`) plus one per-layer class count.**

**What to re-run to confirm all of it:**

    cd $HFW_REPO
    ./target/release/hfw-cli fixtures/island_in_hole.stl --z 5 --svg /tmp/island.svg
        # "3 contours", "9 walls" with the pillar; 6 walls with its 12 triangles removed
    scripts/oracle.py fixtures/island_in_hole.stl --density 0.15 --walls 2 --markdown
    scripts/corpus.py --check
    fish scripts/test-hfw.fish
    cd $APP_REPO && tools/nl-build gate
    tools/nl-cockpit start --file $BENCHY_STL
    tools/nl-cockpit cmd slice
    tools/nl-cockpit select 1; tools/nl-cockpit frame; tools/nl-cockpit cmd 'zoom 4'
    tools/nl-cockpit cmd 'layer 43'; tools/nl-cockpit shot /tmp/l43.png
    tools/nl-cockpit cmd 'layer 54'; tools/nl-cockpit shot /tmp/l54.png
    tools/nl-cockpit stop

---

## 5. Open defects — every one I know of, with its measurement

### 5.1 HFW B-3 — a thin vertical pillar is filled solid where the references leave sparse (open)

The `island-in-hole` job sits at **+10.26 %** of the reference mean while its wall class agrees to
**+0.1 %**. Adding the 10 × 10 × 10 pillar adds **967.4 mm³ of skin** here against **139.3 / 145.0**
in the references, and **0.0 / +126.3 / +129.7** of sparse. The pillar encloses 1 000 mm³, so this
engine fills it solid and they do not. Hypothesis (not tested): the vertical-shell rule
(`DECISION-18`, `ensure_vertical_shell_thickness`), whose threshold decides "solid to the top" for a
feature 2.6 mm too wide for the walls to close. Recorded as B-3 in HFW `docs/BUGS.md`, banded at
0.12 so the drift guard can still catch the island. **This is the most likely owner-visible engine
defect after the one fixed today.**

### 5.2 The legend's rows do not answer a click

Real click on a legend row: nothing. `tools/nl-cockpit cmd "legend Sparse infill"`: works. Suspect
the card's `overflow_y_scroll` swallowing the click, or a hitbox rebuilt each frame. Repro in
`docs/BUGS.md`. Needs a pointer, which this machine cannot inject — the fix has to be reasoned from
the GPUI hitbox graph, or verified by the owner's own click.

### 5.3 A perimeter can reverse direction at the seam (engine)

HFW's writer emits an out-and-back pair of beads at the seam, twice per layer, in the same place; the
preview draws them honestly and they read as a column of teeth up a wall. Named in HFW `docs/BUGS.md`,
not fixed. The renderer already refuses to mitre the fold (`FOLD_COS`), which is why it is a tooth and
not a spike.

### 5.4 Wall contours arrive staircased (engine)

52 joints over 60° on the Benchy's layer 100 outer wall. The preview sweeps a tube, so those joints
round where the reference renders flat facets. HFW's problem, not the renderer's.

### 5.5 Interface parity — the six open rows (`docs/STATE.md`)

No Home/Preview/Device modes (Qt has four, we have two); one icon per preset row instead of two; the
category strip wraps to two lines where Qt fits one; the tool rail draws 3 tools in 2 groups against
Qt's 11 in 5; the plate toolbar carries 7 controls against Qt's ~16; the bed has no artwork and no
`Plate N` label (D58 — the Qt artwork is AGPL; the owner supplies a PNG).

### 5.6 Seventeen `#[ignore] tests, and what the gate therefore cannot catch

`#[ignore]` sites (all in `crates/*/src` plus one integration test): `settings_page.rs:1546`
(`how_many_rows_each_status_has`), `shell/mod.rs:3844` (timing), `viewport_view.rs:3116` (timing),
`nextlayer-hfw/src/library.rs:617` (reads the owner's preset store), `slice.rs:839` (times the Benchy),
`nextlayer-hfw/src/toolpath.rs` at 404, 461, 543, 637, 681, 753, 843, 947, 1034, 1092 (`wall_loop_
spacing_on_a_cube`, `do_beads_tile`, `how_loops_close`, `beads_per_layer`, `short_beads_on_one_layer`,
`wall_loops_per_layer`, `how_sharply_the_walls_turn`, `one_layer_is_one_height_and_connected`,
`roles_on_the_top_layer`, `what_the_plan_looks_like`), `nextlayer-hfw/tests/cabin_roles.rs:33`,
`nextlayer-render/src/scene.rs:1378` (timing).

**`roles_on_the_top_layer` is the only test that checks the plan's roles become the right preview
colours, and it does not run in the gate.** A bad index there changes every colour in the legend with
a green gate. Test counts by crate (`#[test]` in `src`): core 80, hfw 74, render 44, viewport 46.

### 5.7 No test links the plan to the picture

Every "it looks wrong" report in this repository's history has been diagnosed by hand. The new corpus
job closes exactly one case (an island in a hole). Nothing tests "the layer's material is covered by
planned beads", which is what `crates/engine/tests/cabin_base.rs` in HFW measures as a diagnostic —
it should be a gate case.

### 5.8 Resolved 2026-12-08: the three counters were never the same quantity

The open question was that `path × ;WIDTH: × ;HEIGHT:` disagrees with the file's net `E` by 13–34 %
(Benchy 12 214.6 / 9 098, cube 3 103.5 / 2 740 — re-measured today at 13 697.1 / 9 924 and
3 083.5 / 2 738, the same ratios on a different profile). D131 in `docs/DECISIONS.md` is the answer:
`;WIDTH:` is the bead's *nominal* width, a perimeter's section loses its four corners (10.7 % of
0.4 × 0.2), every move carries a scarf flow of at most 1, the comment is quantised at 0.02 mm, and a
bridge is thinned on purpose. The rectangle is the upper bound; the `E` side is the plastic — so the
window's footer, the legend masses and the header are right, and the arithmetic is written down in
`docs/DEVELOPMENT.md` ("What `;WIDTH:` means…") with two HFW tests pinning it.

## 6. Claims in the repositories that are wrong, stale or unverified — every one

1. **`docs/STATE.md` is two documents in one file.** It declares itself the only description of "now"
   and then carries dated history (`## Done 2026-12-06: …` at lines 232 and 296) whose numbers
   contradict the "now" text: 3.44 / 3.65 / 3.78 m for the same slice, 81 240 / 81 294 / 96 128 /
   103 667 moves, "712 passed, 1 failed" / "713 passed" / "716 of 716" / today's 724. Some of it is
   deliberate record-keeping, but nothing marks where the record starts. **Decide and record** whether
   history moves to `docs/archive/`.
2. **"383 of HFW's settings"** (`README.md:18`, `settings_page.rs:2`, four comments in
   `nextlayer-hfw/src/{layout,settings}.rs`) is pinned by no test. HFW has since grown
   `internal_bridge_speed` and `internal_bridge_acceleration`, and `layout.rs`'s `NOT_PLACED` holds
   **33** entries. Probably stale; assert it or delete it.
3. **`docs/BUGS.md`'s "A wall standing on a surface floats in mid air — Fixed in D113"** concluded the
   void under the cabin's wall was the bead section's taper. The taper was real; the 2 mm void was the
   missing rim (§4). Corrected today.
4. **`STATE.md` item 1 (2026-12-07)**: "not reproducible … the geometry is not missing … a picture
   defect with no geometry behind it" — wrong, corrected today. It was reached by comparing wall *path
   lengths* (32 182 vs 32 593 mm), which cannot see a 2 mm vertical hole.
5. **`STATE.md`'s `--slice` bullet**: "does not exit, needs `timeout`" — it exits 0 now (verified).
   Corrected today.
6. **The oracle table in `STATE.md` mixes dates**: the Benchy row is 2026-12-08, the rest 2026-12-07,
   and the plate and support rows are 2026-12-07 and were not re-run today. The heading says so now.
   **Re-run the whole table in one sitting before quoting any row.**
7. **`docs/DECISIONS.md` is append-only, 949 lines**, and D105/106/111/112/113 describe renderer
   changes made against what turned out to be a plan defect. They are not wrong (those section changes
   are real and tested) but a reader chaining them concludes the float was a drawing problem. Nothing
   in DECISIONS points at HFW B-2.
8. **`AGENTS.md`'s sizes are stale**: it says `DECISIONS.md` is 140 KB and `docs/` over 300 KB;
   actual is 949 lines (≈ 60 KB) and ≈ 4 300 lines across `docs/`.
9. **`QT-PARITY-SPEC.md`'s reference frames are not in the tree** (`/tmp/qt-model.png`,
   `/tmp/qt-preview.png`). The commands that regenerate them need
   `$QT_REPO/upstream/build/src/next-layer-qt/next-layer-qt`; they were not run today, so every
   parity number in that document is **unverified as of this commit**.
10. **The Qt application runs the same HFW** (it prints `engine hfw: 175 settings not offered`), so
    "the Rust app is worse than NextLayer" can only ever be an interface claim. Today's defect was an
    *engine* defect and the Qt application has it too.
11. **`fixtures/bundle`** is the fallback so a clone slices without the owner's preset store; the real
    store is `~/.local/share/next-layer/presets/local/` (YAML, read-only from here). Never write into
    the Qt application's store — it has its own indexes.
12. **`docs/INDEX.md` is generated** and CI runs `tools/docs-index --check`. Any heading edit needs
    `tools/docs-index`. It passes today.
13. **This file is tracked** as `nextlayer-rust-claude.md` at the repository root, in an unpushed
    commit. It is sanitised (no machine paths) so that it can be committed at all; keep it that way.

---

## 7. Measurement traps — each of these has already cost a session

**(a) Never sum positive E in a HFW G-code.** The writer emits one unretract of **+0.8 mm** before each
path and one retraction of **−0.8 mm** after it. Benchy: **2 464 primes = 1 971.2 mm** and **2 464
retractions = −1 971.2 mm**. Summing every positive E reads **5 753.9 mm**; the header reads
**3 782.7 mm**; the difference *is* the restores, and net E equals the header exactly. Cube for scale:
201 retractions, 100.5 mm, 8.8 % of a naive sum. I nearly filed a "52 % over-extrusion" defect on
this. Check `grep -cE '^G1 E-' file.gcode` before believing any E total.

**(b) `;WIDTH:` names the bead, the section is not a rectangle, and the app's figures are right.**
Settled 2026-12-08 (D131, with two HFW tests). `;WIDTH:` is the bead's nominal width for the move —
the number the writer multiplies into the bead's cross-section to get `E`, not a promise that the
section is `width × height`. A **perimeter** bead is the rectangle less the four corners it does not
fill, `h²(1 − π/4)` = **10.7 %** of 0.4 × 0.2 (both reference slicers subtract it); skin and infill
keep the rectangle, because their corners belong to their neighbours. Every move also carries a
per-vertex flow ≤ 1 (the scarf), and a bridge is thinned by `bridge_span_flow`. So
`path × ;WIDTH: × ;HEIGHT:` is an **upper bound**, and `E` is the plastic:

| file, `profiles/voron_klipper.cfg` | path × W × H | net `E` → mm³ | ratio |
| --- | ---: | ---: | ---: |
| cube | 3 083.5 | 2 738.3 | 1.126 |
| 3DBenchy | 13 697.1 | 9 924 | 1.380 |

The review's +13 % and +34 %, reproduced; per class the excess is walls 1.17–1.21, solids 1.05 (the
comment's own 0.02 mm quantisation), sparse 1.10, bridges 1.11–1.26. The header's filament is the
file's net `E` exactly, its mass is that volume × density, and the window's footer reads the header —
**so the app's footer, legend masses and `filament used` are the deposited plastic and are
consistent**. Nothing was wrong with the numbers; what was missing was the section model next to the
comment a reader multiplies. HFW `crates/gcode/tests/gcode.rs` now asserts that no move deposits more
bead than its note and that every class except a bridge reaches its declared width, and
`crates/toolpath/src/metrics.rs` pins the corner term and the `bead_width`/`bead_area` round trip.

**(c) The two references disagree with themselves by 1-6 %** (9.5 % on supports). Always compare
against the *spread*, not just the mean: where they differ by 6 % the conformance question is "is the
engine between them", not "is it close to them".

**(d) `tools/nl-build gate` never links the binary.** A green gate can sit over an executable built
before the change. `tools/nl-cockpit start` builds first (since 2026-12-06) — rely on that, or build.

**(e) PrusaSlicer's default first layer is 0.35 mm**, so its layers are at 0.35, 0.55, 0.75 … and the
layer comparable with HFW's 9.0 is **8.55**. Its coordinates are the model's, not the plate's. I lost
time comparing the wrong plane.

**(f) `hyprctl dispatch workspace N` is a no-op here** — use
`hyprctl dispatch 'hl.dsp.focus({workspace="N"})'`. Never `pkill quickshell`; that is the live
desktop shell. Capture with `shot` and stage with `/ss`, never raw grim/slurp.

**(g) OrcaSlicer 2.5 stores presets in a binary `ZCRO` format.** When the oracle's Orca column reads
`0.0`, it is comparing one reference with itself; every number before 2026-12-07 was Prusa-only.

**(h) The slice fixture is `$BENCHY_STL`** (225 706 triangles, 60.0 × 31.0 × 48.0 mm) for
anything a human will look at. Small shapes for unit tests: `fixtures/cube.stl`, `cone.stl`,
`fixtures/sphere.stl`.

**(i) The engine's print order and the preview's layer indices are not the same thing.** The plan is
sliced object by object; the layer slider selects by *height*, not index, on a multi-object plate.

---

## 8. What I ran today, and what I did not

**Ran and passed:** HFW gate six times (724/724, 728/728 with the four resolver tests, 729/729 with
the threshold test, 731/731 with the coverage gate, 733/733 with the bead-section tests, 13 skipped,
corpus PASS each); the whole oracle table (three invocations, one
sitting, fourteen rows) and `corpus.py --check`/`--record` after the threshold change; the oracle over 12 models
(12/12 PASS) and then a single-session run of all fourteen rows including plate and supports; corpus
`--record` and `--check`; the app gate three times (432/432, 17 skipped); the headless
`--slice --save-gcode` (exit 0); the window slice and six captures; `tools/docs-index --check`; a
`git grep` for machine paths over the app tree (clean).

**Changed after the review, and not yet gated or pushed:** three fixes in `$HFW_REPO/scripts/oracle.py`
(the `--layers` switch, the "gap fill" bucket, the "overhang wall"/"bridge" buckets, and the interval
clause in every status line). A script is not covered by `test-hfw.fish`; the run above exercises it,
and `python3 -m py_compile scripts/oracle.py` is the only static check that exists. These are the
**first unpushed commits in HFW** as well as the app's.

**Ran and failed, deliberately or not:** the new corpus job at +10.26 % (banded, §5.1); the
`--layers` oracle mode printed only the total table, not the per-layer split I wanted (§10 T9).

**Did not run, and why:**

- `fish scripts/test-hfw.fish` **before** the engine change (13 min; the "before" evidence came from a
  stashed rebuild instead of a recorded baseline — `corpus.py` exists to make that cheap).
- The **plate** row of the oracle (`--plate`) and the **supports** row, both from 2026-12-07.
- The **Qt reference frames** (`--smoke --shot`), so no parity claim in this document is re-verified.
- Any **pointer-driven** check; this machine cannot inject a pointer.
- A **print**; that is a gate the owner keeps closed (D127, `$HFW_REPO/docs/PRINT-TESTS.md` is empty on
  purpose and no session should propose printing as a next step).

---

## 9. Failure modes of the agent that was here — with evidence

1. **Diagnosed the wrong object from the screenshot.** The report said "the cabin floats"; I spent ~40
   minutes on the large cabin with the arch before stepping the slider to layer 43. Two captures
   answered it: rim absent at 8.6, rim present-and-pink at 10.8. **Bisect with the slider first.**
2. **Believed `STATE.md`'s "not reproducible / no geometry behind it"** because it is the file the
   project says to trust. It cost the first hour.
3. **Wrote a contour walker with inconsistent edge orientation** and briefly "confirmed" a winding
   theory the data did not support. The engine's own output (5 contours → 3 rings → 6 walls) was the
   reliable evidence; hand-rolled geometry from a 3-line script was not.
4. **Typed a commit sha from memory** when bumping the pin (`44a5ab7dea5e…`, invented). Use
   `git rev-parse HEAD`.
5. **Nearly reported a 52 % over-extrusion** from a naive E sum (§7a).
6. **Recorded an out-of-band corpus job** (+10.26 %) and banded it at 0.12 instead of fixing B-3 first.
7. **Changed the engine before running the gate**, and measured "before" from a stashed rebuild rather
   than a recorded baseline.
8. **Left the fixture generator in `/tmp`** and had to add it afterwards (`06a6f5a`).
9. **Left `/tmp` captures referenced by documents** (`/tmp/c2_big.png`, `/tmp/labels.png`).

---

## 10. Your work order

Every task names its command, its acceptance criterion and where the outcome is recorded. **Every
decision in this list is yours to make and record** — as a numbered entry in `docs/DECISIONS.md`
(next free `D` number; they are never rewritten) or, for an engine defect, in HFW `docs/BUGS.md`.

**T1 — DONE 2026-12-08 (HFW `0173e88`, `DECISION-26`).** The claim this file made — that no
test covered "a shell drawn inside another with the same winding is still material" or "two shells
that overlap print their union" — was **wrong**: `a_counter_clockwise_shell_inside_another_stays_material`
and `two_overlapping_shells_are_united` already existed in `crates/engine/src/lib.rs`, and so did
`the_bridge_subtracts_a_clockwise_contour_as_a_hole`. They all still pass under the new rule, which
is what makes the change a replacement of the algebra rather than a change of contract. What was
genuinely missing was **nesting depth**, and four tests now cover it:

| test | asserts |
| --- | --- |
| `a_solid_island_inside_a_hole_is_material` | shell − hole + island = 600 mm², three rings, island occupied |
| `four_levels_of_nesting_alternate_cleanly` | shell − hole + island − hole = 516 mm², occupancy per band |
| `a_lone_clockwise_contour_is_air` | the `Positive`/`NonZero` difference: a clockwise ring alone fills nothing |
| `the_island_fixture_keeps_its_pillar` | `fixtures/island_in_hole.stl` at z = 5: three contours, three rings, 803.5 mm², one 10 × 10 ring |

The rule stays `FillRule::Positive`; `DECISION-26` in HFW records why (`NonZero` would print a lone
clockwise ring as material — a new policy for inverted meshes, not a repair), lists the seven tests,
and `docs/BUGS.md` B-2 links to it. The reviewing agent should re-check the assertions rather than
trust this row.

**T2 — DONE 2026-12-08 (HFW `e20458a`, `DECISION-27`).** The instruction was to measure the
vertical-shell threshold before changing anything; measuring it **refuted the hypothesis this file
and HFW's `docs/BUGS.md` both carried**. With `ensure_vertical_shell_thickness = disabled` the
pillar's share is *identical*: +696.4 mm3 of skin and +0.0 sparse, against +696.3 with the setting
on. On a body whose cross-section never changes `band_for` reads a zero recession — `HFW_BAND_PROBE`
printed `band 0.0000` for both bodies on every layer. What the setting *does* change is the top
skin's depth (five layers to one), which moved the whole job from +10.3 % to -7.3 %: a different
question, measured and discarded.

**The real cause is `solid_infill_below_area`, compared against an area the two engines define
differently.** The dialect compares the region at the perimeter's ink (0.80 mm inside the boundary);
this engine compares the fillable region (0.96 mm). With the same 70 mm2 the two sides of the step
are 9.97 mm and 10.29 mm across, and the fixture's pillar is 10.00 mm — it sat between them. Two
more errors were found in B-3 while doing this: its table printed the pillar's skin share as
+967.4 mm3 when its own rows give **+696.3** (1759.2 - 1062.9), and the number did not add up to the
total's +959.1; the wrong figure was the one used to argue for the vertical-shell cause.

**Fix:** the threshold is now **64.75 mm2**, the dialect's 70 expressed at this engine's inset
((9.97 - 1.92)²). Evidence that it is a conversion and not a fit to one row:

| | before | after |
| --- | ---: | ---: |
| island-in-hole total | 4201.0, **+10.3 %** | 3782.7, **-0.7 %** (references 3785.5 … 3834.7) |
| its skin class | 1759.2 | 1200.2 (references 1236.5 … 1267.1) |
| cone | 3351.4, +3.0 % | **3331.5, +2.4 %** (four of its islands crossed) |
| sphere | 4898.0, -0.7 % | 4898.0, -0.7 % |
| every other corpus job | — | **0.00 % drift** |

`corpus/jobs.toml`'s `band = 0.12` is gone: the job is at -0.7 % with every class compared at 1 %,
and the baseline was re-recorded. The residual is stated in `DECISION-27`: the conversion is exact
at two walls and 3-wall bodies get slightly more solid than the reference would give them (52.6 mm2
would be the exact 3-wall number); the 3-wall panel rows bound the cost at 0.0 % and -0.6 %.

`crates/infill/src/lib.rs` pins the arithmetic (`the_small_island_threshold_is_a_size_stated_in_this_engines_units`),
so a return to 70 fails a test rather than only a corpus row.

**T3 — DONE 2026-12-08 (measured at HFW `e20458a`).** All fourteen rows re-measured in one
sitting (14:37 UTC), both references, one engine revision: eleven fixtures in one `oracle.py`
invocation, the plate with `--plate cube sphere torus`, supports with `overhang_tall --support`. The
section now names the revision (`git rev-parse --short=9 HEAD` → `e20458aba`), the `sha256sum` line
that hashes the fixtures, and the three commands, so every row is from one run and reproducible.

**Two rows moved, both from the B-3 threshold and nothing else:**

| row | before | after |
| --- | ---: | ---: |
| cone | 3351.4, +3.0 % | **3331.5, +2.4 %** |
| the Benchy | 10194.5, −0.4 % | **10190.1, −0.4 %** (−4.4 mm³) |

Everything else is identical to the previous table, including the **plate** (10439.8 / 10396.8 /
10626.7) and **supports** (7297.5 / 8299.5 / 7509.4) rows, which is the check that a re-measurement
did not drift: those two are the same numbers as before to the tenth of a millimetre.

**The summary statistics were recounted, not copied.** Of the 13 rows with two references, **6 are
between, 7 are below both, 0 above both** (unchanged); the median gap is **−1.60 %** (unchanged) and
the mean **−1.84 %** (was −1.79 %). The Benchy's by-class figures moved with the total: skin
**+6.4 %** (was +6.7 %) and sparse **−8.8 %** (was −9.0 %); wall −0.3 % and thin −15.1 % are
unchanged, and the plate's additivity claim re-checks (−0.05 % of its three parts sliced alone).

**One stale number was labelled rather than silently rewritten.** The paragraph on the 13.8 % "wall
disagreement" quotes OrcaSlicer's walls at 5651.5 from the 2026-12-07 run; today's run reads 5667.6.
Both are real, so the sentence now says which run each belongs to instead of replacing one with the
other.

**What the table still cannot answer** is unchanged and is still the engine's open parity question:
7 of 13 rows sit below both references and the mean gap is −1.84 %, which is a systematic
under-deposit rather than noise. The table is a measurement, not a verdict on why.

**T4 — DONE 2026-12-08 (HFW `a2d926f`, `DECISION-28`).** The plan-to-picture question is a
measurement now: *is any point of a planned cross-section further from a bead than a bead and a
half?* A grid at 0.1 mm, every cell within half its bead's width of a path marked, a two-pass chamfer
distance transform for the rest, worst distance over the cells inside the layer's own region.

**Measured on the current plan, with the headroom named:**

| case | worst | threshold |
| --- | ---: | ---: |
| island fixture, z 4.0–6.0, density 1.0 | **0.100–0.200 mm** | 0.6 mm |
| the Benchy's deck, z 8.6–10.6 (ten layers) | **0.200–0.300 mm** | 0.6 mm |

Density is 1.0 by design: at the profile's 15 % the interior is air on purpose and every cell of it
is legitimately far from a bead, so the measure only means something where the layer is meant to be
solid. That limitation is in the docs, not implied away.

**It fails if a feature is dropped, proved inside the suite.**
`the_check_notices_a_feature_the_plan_dropped` deletes every path inside the island's 10 × 10 pillar
and asserts the measure then reports a hole *in that box* — so the gate's own liveness is tested, not
assumed.

**One thing it cannot catch, said plainly:** a contour the *resolver* drops is missing from the
region too, so the plan reads as covered. That class belongs to `the_island_fixture_keeps_its_pillar`
(T1). The two are complements: one asks whether the cross-section is the model's, the other whether
the plan covers the cross-section.

**In the gate:** the island case is an ordinary `#[test]` (so nextest and `cargo test` both run it;
a clone gates it with nothing installed). The Benchy's deck is machine-local, so `test-hfw.fish` runs
the same test with `HFW_CABIN_MODEL`/`HFW_CABIN_Z`/`HFW_CABIN_Z2`, prints the ten per-layer numbers,
and says "skipped the deck: … not on this machine" when the model is absent instead of passing
quietly. Gate: **731 tests (729 + 2), 13 skipped, corpus PASS**.

**Two traps met while writing it, both recorded in `DECISION-28` because each nearly produced a false
number:** a closed path's last vertex joins its first (leaving that segment out read 0.883 mm
"uncovered" on a plan that covers to 0.1 mm), and the file's older band-subtracting diagnostic
reports a solid layer's interior as uncovered (550 mm² of 803 mm²) because the "ring" of an open
polyline has no area.

**T5 — DONE 2026-12-08 (app `D130`; gate 435 passed, 15 skipped).** The count in this file said 17
ignored tests; the workspace held **14**, ten of them with no reason on the attribute. All fourteen
are now decided, one at a time:

**Gated (two, both were the review's examples of what must not stay untested):**

| test | the invariant |
| --- | --- |
| `roles_on_the_top_layer` | a solid box's top layer is top surface (61 beads) inside both walls, no sparse fill, no bridge label, and exactly **4** outer-wall beads — one per side. The role *is* the preview's colour, so this is the only test tying a bead's role to the plan. |
| `how_loops_close` | every wall chain closes to within **0.01 mm** of its own start, and no two consecutive beads reverse by more than **100°** (a reversal is a fold). Cube layer 46: 3 chains, all 0.000 mm, 0 spikes. |

**Plus the palette, which had no test:** `the_preview_palette_is_the_references_value_for_value` pins
all sixteen rows of `role_color` against Qt's `FeatureColors.hpp`. The renderer's other colour tests
used `role_color` as their own oracle, so a single wrong row would have gone unseen in every window.

**Named instead (twelve).** Each carries its reason on the attribute now — the eight printing
diagnostics in `nextlayer-hfw::toolpath` (each names the `NEXTLAYER_DIAG_*` variable it needs), the
preset-store reader (this machine's store), the real-model slicer, the cabin-roles dump, and the
renderer's timing harness. The rule applied is in D130: *a diagnostic becomes a gate when its question
has a number with a right answer.*

**Gate:** `tools/nl-build gate` → **435 passed, 15 skipped**, fmt and clippy clean (was 432/17: two
gated, one palette test added, none skipped silently). HFW's gate, last run 14:52: **731 tests, 731
passed, 13 skipped**, corpus PASS.

**What this found, and fixed first, is bigger than the tests.** `docs/DECISIONS.md` was **949 lines**
and its preamble promises that `D114` means the same thing everywhere it is cited — while **71 cited
numbers, D47 to D128, had no entry at all**. The cause is in the history: commit `fbd42b0`
(2026-12-07, "A command-line save ends the process") replaced the file with **a truncated read of
itself** plus one new entry — 3 990 deleted lines and a literal `[Showing lines 1-931 of 4906 …]`
marker left in the text. The record is restored from `c30133e:docs/DECISIONS.md` (4 905 lines,
D1–D128); that commit's own entry is kept as **D129** and this session's decision is **D130**.
`docs/INDEX.md` is regenerated (D130).

**One gap the repair cannot close:** `D107` is cited four times in `scene.rs` and no revision of the
file ever held that heading (`git log -S'## D107'` matches nothing) — the number was used in comments
before the entry existed. It is named in D130 and left unreconstructed rather than invented.

**The reviewer should re-check two things rather than trust the above:** that `grep -rn '#\[ignore'
crates/` is fourteen lines and each carries a reason, and that the restored `DECISIONS.md` contains
every `D` cited anywhere (`git log -S` found the loss; a script comparing cited numbers with headings
should now report only D107).

**T6 — DONE 2026-12-08 (D131 in this repository, HFW `9eb36b3` / `DECISION-29`).** The three
counters were never the same quantity, and none of them was wrong:

- **`;WIDTH:` is the bead's nominal width** for the move — the number the writer multiplies into the
  bead's cross-section to get `E`, not a promise that the section is `width × height`;
- a **perimeter** bead is the rectangle less the four corners it does not fill, `h²(1 − π/4)` =
  **10.7 %** of 0.4 × 0.2 (both reference slicers subtract it); skin and infill keep the rectangle,
  because their corners belong to their neighbours;
- every move also carries a per-vertex **scarf flow ≤ 1**, a bridge is thinned further by
  `bridge_span_flow`, and the comment is only re-emitted when the width moves by more than 0.02 mm.

So `path × ;WIDTH: × ;HEIGHT:` is an **upper bound** and the `E` side is the plastic. The header's
filament is the file's net `E` exactly, its mass is that volume at the filament's density, and the
window's footer reads the header — **the app's figures are right and internally consistent.**

**Measured** (`G1` moves, arcs excluded, `profiles/voron_klipper.cfg`) — the review's own ratios,
reproduced on today's profile:

| file | path × W × H | net `E` → mm³ | ratio |
| --- | ---: | ---: | ---: |
| cube | 3 083.5 | 2 738.3 | 1.126 |
| 3DBenchy | 13 697.1 | 9 924 | 1.380 |

Per class the excess is exactly where the model says: walls 1.17–1.21, solids and top surfaces 1.05
(the comment's 0.02 mm quantisation), sparse 1.10, bridges 1.11–1.26 (the span thinning).

**Written down, and tested.** `docs/DECISIONS.md` D131 and `docs/DEVELOPMENT.md`'s "What `;WIDTH:`
means…" carry the derivation and the commands; HFW `crates/gcode/tests/gcode.rs` adds
`the_width_comment_names_the_bead_the_e_values_deposit` (no move deposits more bead than its note;
every class except a bridge reaches its declared width, with the bridge's 0.360-of-0.400 exemption
measured rather than assumed) and `crates/toolpath/src/metrics.rs` adds
`a_wall_bead_loses_its_corners_and_a_skin_bead_does_not` (the 10.7 % term, and `bead_width`
inverting `bead_area`, which is what the verifier's written-width check depends on).

**Is it a bug?** No — so the "test if the answer is a bug" branch turned into a test that pins the
answer. What *was* defective is the record: §7b listed three candidate causes, all three are real,
and none of them was written next to the comment a reader multiplies. HFW's gate: **733 tests
(731 + 2), 13 skipped, corpus PASS.**

**T7 — DONE 2026-12-08 (app gate 436 passed, 15 skipped).** The claim "383 of HFW's settings" was
**stale, and the real number is 385** — measured from the pinned engine's own surface, not from HFW's
HEAD:

```fish
hfw-cli --settings-surface /tmp/s.json && python3 -c "import json;print(json.load(open('/tmp/s.json'))['counts'])"
# {'settings': 385, 'applicable': 374, 'applied': 312, 'partial': 5, 'missing': 57, 'not_applicable': 11}
```

The panel, however, was never wrong: it parses `hfw_config::surface::json()` at runtime, so it has been
drawing 385 rows while six comments, one README line and two `settings_page` comments said 383. The two
the review predicted (HFW's `internal_bridge_speed` and `internal_bridge_acceleration`, DECISION-22) are
exactly what the surface grew.

**Pinned.** `the_row_count_is_the_engines_and_the_documents_quote_it` in
`crates/nextlayer-hfw/src/settings.rs` asserts two things: the panel parses **every** row the engine
publishes (so a row can never be silently dropped from every preset), and the published count is the
number the documents quote — with a failure message that names the six files to update. The number is
now 385 in all seven places, and the prose is gone: `README.md`, `settings_page.rs` (×3),
`slice_panel.rs`, `layout.rs`, `settings.rs` (×4).

**Gate:** `tools/nl-build gate` → **436 passed, 15 skipped**, fmt and clippy clean.

**T8 — Restore the Qt reference frames** with the two `--smoke --shot` commands in
`docs/QT-PARITY-SPEC.md`, compare them with live captures of this app on an empty workspace, and bring
that document's numbers back to verified. Acceptance: both frames exist, the coverage percentage each
prints is recorded, and the parity table in `STATE.md` is narrowed accordingly.

**T9 — Re-run the oracle in `--layers` mode on the Benchy** and finish what I could not: the per-layer
table and the class split over the layers that carry the difference. Then decide whether the skin
+6.9 % and sparse −9.0 % are one finding (a naming/policy difference) or two. Acceptance: a written
finding with the layer table, recorded in HFW `docs/BUGS.md`.

**T10 — Decide the shape of `docs/STATE.md`** (history in or out) and fix the file so that every "now"
number is from one run of one command. Acceptance: `tools/docs-index --check` green and no two
contradicting counts in the file.

**T11 — Review §6 and §5 against the code** and correct what is wrong. Everything in §6 is a claim I
could not verify; several may be fine. Acceptance: each item is either fixed or shown to be correct,
with the command in the report.

---

## 11. The only three things that need the owner's word

Everything else is yours to decide. Ask the owner only for:

1. **Pushing a repository.** `$APP_REPO` has unpushed commits (two HFW pin bumps, the correction of
   two claims the first of them falsified, the corrected engine table, T1's, T2's and T3's records) and
   `$HFW_REPO` has **5 unpushed commits** (the oracle instrument fixes, the resolver tests, the
   small-island threshold, the coverage gate, and the bead-section tests). HFW was pushed earlier today on instruction, before this file's review
   arrived; nothing since then has been pushed. Note the dependency: while the oracle fix is unpushed,
   the app's pin cannot name it, and the application does not consume it anyway — the script is not
   part of the engine build.
2. **Accepting a permanent divergence from libslic3r** where the fix would be a policy choice, not a
   defect (for example B-3 if the vertical-shell rule is judged intentional; or a class-naming
   difference that cannot be reconciled).
3. **Changing the goal itself** (§0) or opening the printing gate (`$HFW_REPO/docs/PRINT-TESTS.md`,
   D127 — closed on purpose).

While waiting on any of those, everything in §10 can proceed.

---

## 12. How to return this file

The owner hands the reply back to the pi agent that wrote this one, so it must stand alone. Return:

1. **A table of every claim in this document**, with a verdict per row: *confirmed* / *wrong* /
   *could not check*, and the command that produced the verdict. §3's numbers are the ones most worth
   attacking.
2. **The eight-to-eleven tasks from §10**, each with what you did, the acceptance criterion met, the
   commit hash, and the gate result in the form *ran and passed* / *ran what could be run* / *cannot
   run here*.
3. **Every decision you made**, as the number it now carries in `docs/DECISIONS.md`.
4. **Anything you found that is not in this document** — especially anything that contradicts §3, §4
   or §6.
5. **The state of the two repositories**: HEAD, tree clean or not, pushed or not, and the gate counts.

Do not summarise this document back; correct it.

---

## 13. Do not

- Do not push either repository without the owner's word (§11.1).
- Do not put machine paths, secrets or live printer addresses in a tracked file; these repositories are
  public. This file is sanitised for that reason — keep it that way if you commit it.
- Do not `cargo clean` without naming the project, and never delete
  `$QT_REPO/upstream/build` (HFW rebuild ≈ 1 min; the Qt build is hours).
- Do not run two next-layer builds at once; they share `/tmp/nl-check-*`.
- Do not `pkill quickshell`, and do not use plain `hyprctl dispatch workspace`.
- Do not edit a generated file (`docs/INDEX.md`, `corpus/baseline.json`, `fixtures/island_in_hole.stl`)
  — edit the tool and regenerate.
- Do not treat a reference as truth: two builds of one lineage disagree with each other by up to 9.5 %.
- Do not add work to this repository that belongs to the engine: the engine owns slicing, the app owns
  the interface. Today's defect looked like a drawing bug and was an engine bug, and the fix plus its
  guard both belong in HFW.
- Do not propose a test print. D127 closes that gate on purpose.

