Continue NextLayer-Rust **and HFW** — the owner approved both items below on 2026-12-07 and asked for
them to be done in a new session. Do them in this order; item 1 first because item 2 changes the same
crate and both are measured through the application.

Read, in this order: `AGENTS.md` (this repo), `~/dev/HFW/AGENTS.md`, then
`~/.pi/agent/projects-memory/nextlayer-rust/MEMORY.md` — the two sections dated 2026-12-07 say
everything this brief compresses — then `~/dev/HFW/docs/BUGS.md` entries "A perimeter can reverse
direction at the seam" and "Wall contours arrive staircased".

## State at the start of this session

- **`~/dev/NextLayer-rust`**: preview mesh done (D113: oval-in-ten-points → **rounded rectangle with
  arc corners**, mitre stretched by `1/cos(θ/2)`, flat foot so no wall floats, the reference's own
  light rig from `NextLayer/src/qt/src/GcodeView.cpp` `toolpathLights()`). Gate **431 passed, 16
  skipped**. Working tree **uncommitted** and it carries a **temporary patch**:

  ```toml
  [patch."https://github.com/CWebb89/HFW"]
  hfw-mesh = { path = "/home/cwebb/dev/HFW/crates/mesh" }
  ... (plate, engine, config, gcode)
  ```

  That block in `Cargo.toml`, plus the `Cargo.lock` it produced, is the only reason the app is running
  the fixed engine. It must come out in item 1.
- **`~/dev/HFW`**: local commit **`d8c96b5`** *"Stop the offsetting returning segments with no
  direction"* — **not pushed**. Gate: fmt ok, clippy ok, `696 passed / 4 failed` (the four
  `hfw-engine::closing` tests need `~/downloads/Revolver All Parts.3mf`, which this machine does not
  have), and the tail run separately: `ALL HFW ENGINE CHECKS PASSED`. Re-run it with
  `fish scripts/test-hfw-tail.fish` — a copy of the gate living in `scripts/` with Formatting/Lints/
  Tests removed, because those three sections cannot pass here for that missing file.

## Item 1 — push HFW and pin it

The owner's words: "Yes do 1 and 2 but in new session." Pushing was explicitly approved.

```fish
cd ~/dev/HFW
git branch --show-current         # master
git push origin master            # pushing is approved (the owner said so on 2026-12-07)
git log --oneline -1              # note the sha: it is the pin
```

Then in `~/dev/NextLayer-rust`:

1. Delete the `[patch."https://github.com/CWebb89/HFW"]` block from `Cargo.toml` (put `Cargo.toml` and
   `Cargo.lock` back from the pin, i.e. `git checkout -- Cargo.lock` after the pin change).
2. `crates/nextlayer-hfw/Cargo.toml`: bump all five `rev = "bcf98504..."` to the pushed sha — that is
   house rule "HFW is pinned by git revision; bump it deliberately and run the gate after".
3. `cargo update -p hfw-engine` (or let the lock resolve), then `tools/nl-build gate`.
4. Commit the app with the pin bump **plus** the uncommitted preview work, and run
   `tools/nl-build gate` once more on the committed tree.

Done-when: HFW pushed; the app's pin is the pushed sha; no `[patch]` anywhere; both gates green; the
captures below re-taken and unchanged in character.

## Item 2 — the planner amplifies corners 3.4×, and that is what is left

**The "staircased contours" diagnosis was wrong** and `~/dev/HFW/docs/BUGS.md` now says so. A turn
histogram counted *every* vertex and counted a corner as a defect; drawing the same section shows every
sharp turn on the Benchy's layer sits on a straight-edged feature — cabin, chimney, transom — and the
hull's curved contour has none. Do not re-run that hunt.

What *is* real, measured by `crates/engine/tests/wall_turns.rs` (new this session), counting turns only
between chords long enough to be drawn as a bead (0.1 mm — what the preview does not skip):

| stage | drawable turns > 60° | command |
| --- | --- | --- |
| sliced section | 24 (the model's own corners) | ← |
| region after closing | 16 | ← |
| kernel offset −0.4 mm | 26 | ← |
| **wall paths as planned** | **82** | ← |

```fish
cd ~/dev/HFW
HFW_TURNS_MODEL=~/downloads/3DBenchy.stl HFW_TURNS_Z=10.8 HFW_TURNS_DUMP=1 \
    cargo test --release -p hfw-engine --test wall_turns -- --ignored --nocapture one_layer
```

so 58 sharp corners a layer are the planner's own, **two per sliver**. The diagnostic names one:

```
180.0°  (-6.0628,-6.1133) -> (-2.9444,-6.2866) -> (-6.0619,-6.1127)   chords 3.1232 3.1223
```

three millimetres out and back with its ends 1.1 µm apart — a sliver of no width, created *after* the
kernel (whose output is now clean). Two suspects, in order:

1. **`crates/walls/src/poly.rs` `without_bead`** — the coverage bookkeeping grows and shrinks the path
   and differences the results; a pinch there produces exactly this. Check with a test that offsets a
   ring with a thin neck and asserts no output ring doubles back.
2. **`simplify`'s closed-ring pass** (`crates/walls/src/lib.rs:195`) — Douglas-Peucker anchored at the
   ring's first point; the segment that closes the loop is never examined, so a kept spike tip
   survives. A closed ring needs the wrap segment in the ladder.

Fix at the source, not with another downstream smoothing pass. The kernel's `without_spikes` is the
*clean-up* of last resort and must stay able to say "this cannot happen"; if a fix makes it redundant
there, say so explicitly rather than deleting the test.

**Numbers that must move**, and the rule that a number in a document names the command that produced
it — re-measure in the same commit:

- the 82 above, and the 26 at the kernel offset;
- `solid_infill_reproduces_the_published_volume_ratios` (cube 1.0070, sphere 1.0041, torus 1.0107) and
  the same three in `scripts/test-hfw.fish`, if the plan changes;
- the cube's filament total, 1138.6 mm over 100 layers (`scripts/test-hfw.fish`).

**Determinism is a feature**: same input, byte-identical G-code, single- and multi-threaded
(`HFW_THREADS`). The oracle sections are skipped here (neither slicer is installed).

## Traps that cost real time, from the session that wrote this

- **`cargo test --release -p hfw-engine --test wall_turns -- --ignored --nocapture`** is the instrument.
  `HFW_TURNS_DUMP=1` adds the worst joints with their neighbours *and* the section's input points near
  them; `HFW_TURNS_MODEL`/`HFW_TURNS_Z`/`HFW_TURNS_HEIGHT` pick the model and layer.
- **A threshold that collapses "shorter than X" leaves a residue just above X.** That is why the first
  version of the fix missed a 5.016 µm pair against a 5.000 µm threshold. Prefer a rule that tests a
  *property* (the ring returns to where it left) over one that tests a *length*.
- **A histogram cannot tell a staircase from a Benchy.** Draw the plan —
  `one_layer` writes `/tmp/hfw-slice.svg` — and rasterise it before believing a count:
  `chromium --headless --no-sandbox --disable-gpu --screenshot=/tmp/slice.png --window-size=1200,1100 file:///tmp/slice.svg`.
- **`slice_plane`'s `region.rings` are the region, not the contours**, and `PlannedLayer::reference`
  is the region *after* `compensate_one` (`close_gaps` → `xy_size` → `simplify_region`), so a stage
  table has to name which one it printed.
- **The nearest layer to a z is not at that z.** Print `layer.slice_z` before comparing two sections;
  a whole afternoon's numbers were once taken at a different height than the code claimed.
- **`fixtures/torus.stl` at z = 4.0 is a degenerate slice** (the plane passes through a row of
  vertices, giving a clean 128-gon); z = 4.1 is the honest case. Pick heights that cut facets, not
  edges.
- The gate cannot run its Formatting/Lints/Tests sections here; keep `scripts/test-hfw-tail.fish` in
  step with `scripts/test-hfw.fish` when you change a pinned number, or the tail contradicts the head.

## How to look at the result, always

**A UI change is not done until it is photographed at a quoted camera.**

```fish
cd ~/dev/NextLayer-rust
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "preset process Voron 0.2"
tools/nl-cockpit cmd slice && tools/nl-cockpit cmd "wait 600"
tools/nl-cockpit cmd "mode preview"        # `preview` only closes the settings panel, it does NOT
                                           # switch screens — this verb was added for exactly that
tools/nl-cockpit raise                      # the scene is built on the first *visible* frame, and
sleep 4                                     # that frame frames the plate and wipes the camera
tools/nl-cockpit view iso && tools/nl-cockpit frame && tools/nl-cockpit zoom 9
tools/nl-cockpit camera                     # yaw -45 pitch 32 distance 36 — quote it
tools/nl-cockpit shot /tmp/look.png
```

The sequence above is the whole of it; the helper scripts that ran it lived in `/tmp` and may be gone.
For the cabin's foot, add `cmd "layers 1-86"` and `zoom 14`. Reference frames: the Qt application
rendering **our own G-code** — it is the same renderer OrcaSlicer uses:

```fish
cd ~/dev/NextLayer-rust && tools/nl-cockpit cmd "save /tmp/ours-benchy.gcode"
cd ~/dev/NextLayer/upstream && build/src/next-layer-qt/next-layer-qt --preview /tmp/ours-benchy.gcode
```

(`--smoke --shot` writes the chrome only on this machine; the live window plus `grim` and `ydotool` for
the wheel is how the reference frames in this session were taken.)

Report as **ran and passed** / **ran what could be run** / **cannot run here**, and say plainly which
repository each change landed in: cross-project interface changes land in the project that owns them.
