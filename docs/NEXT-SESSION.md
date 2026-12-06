Read this first, then `docs/DECISIONS.md` D114, then `~/dev/HFW/docs/BUGS.md` — the entry "A perimeter
can reverse direction at the seam" and the tail of "Wall contours arrive staircased".

**The standard, in the owner's words: HFW must be better than libslic3r (the engine behind PrusaSlicer
and OrcaSlicer), and NextLayer-Rust better than the applications around it.** A place where libslic3r
does the right thing and HFW does not is a defect. Do not ask which of two defects to fix; fix the one
that makes HFW worse than libslic3r and say what it cost.

## State at the start of this session

- **`~/dev/HFW`**: `ea3505c` pushed, and it is the pin. fmt clean, clippy clean, **700 passed / 4
  failed** — the four are `hfw-engine::closing`, which need `~/downloads/Revolver All Parts.3mf`, a file
  this machine does not have. `fish scripts/test-hfw-tail.fish` → `ALL HFW ENGINE CHECKS PASSED`.
- **`~/dev/NextLayer-rust`**: pin `ea3505c`, `[patch]` gone, gate **431 passed / 16 skipped**, working
  tree clean. D113's bead (rounded rectangle in ten points, flat foot, mitre stretched by `1/cos(θ/2)`,
  the reference's light rig) and D114's pin bump are both committed.

## DONE since this brief was written: the loop with no room

HFW `4a22916` is the pin and it does what this brief asked: a loop whose two sides are closer than an
eighth of its bead is not emitted, its strip goes to the gap pass, and the hull's 2.0 mm wall gets five
centre lines where PrusaSlicer puts five (measured in D115 and HFW `docs/BUGS.md`). Leave that alone.

## The one piece of work now: a wall *between* whole-bead widths, where the ladder cannot re-space

The ladder's offsets are fixed at `0.5 w + k·w`, so a 1.4 mm wall gets two loops where three beads fit
and covers 14 % more than the wall holds. libslic3r chooses the count from the measured thickness and
spreads the beads. HFW already has the generator that does that — `Mode::Field`, beads traced from a
distance field, variable width — and it covers every bar from 0.46 to 2.4 mm within 1 %
(`crates/walls/tests/field_beads.rs`, `what_each_mode_covers_on_a_bar`).

So: make `Mode::Field` the engine's wall mode (it is `Mode::Hfw` today, `crates/engine/src/lib.rs`),
measure what that does to slice time (it scales with the area under the layer, not the boundary — the
Benchy is the test) and to the preview, and fix what it gets wrong: it over-covers a 1.0 mm bar (45.10
mm² against 40.00).

The measurement it replaces, kept for the record:

| | a 2.0 mm wall, three perimeters requested |
| --- | --- |
| PrusaSlicer | **five** centre lines across it, ~0.42 mm apart |
| HFW | **six**, with the third loop from each side on the same line |

The command that produces the reference number:

```fish
prusa-slicer --export-gcode --perimeters 3 --layer-height 0.2 ~/downloads/3DBenchy.stl -o /tmp/ref.gcode
```

then count the crossings of `y=109.304` on its `Z=10.8` layer among `Perimeter`/`External perimeter`
moves: `x` = 70.238, 70.655, 71.089, 71.499, 71.938 (~0.42 mm apart). HFW's instruments, all in
`~/dev/HFW`:

```fish
cd ~/dev/HFW
HFW_TURNS_MODEL=~/downloads/3DBenchy.stl HFW_TURNS_Z=10.9 \
    cargo test --release -p hfw-engine --test wall_turns -- --ignored --nocapture \
    a_wall_that_is_exactly_twice_the_offset_has_no_room   # each eroded ring's strip, in mm
HFW_TURNS_MODEL=~/downloads/3DBenchy.stl HFW_TURNS_Z=10.9 \
    cargo test --release -p hfw-engine --test wall_turns -- --ignored --nocapture \
    where_the_corners_are                                 # every sharp turn, with its place
```

Where the fix goes: `crates/walls/src/poly.rs`, `ladder`. A loop's path is the boundary of the region
eroded by its own offset; where the eroded region is a strip thinner than the narrowest bead there is
no room for that loop, and the material there belongs to the gap pass (`without_bead` +
`generate_with_gaps` already compute exactly that strip). The ladder must stop a loop that has no room
instead of emitting it, and the strip it leaves must reach the gap pass. Keep the ladder's *offsets*
where they are — a bead must not move — and change only whether a loop is emitted.

Numbers that move, and must be re-measured in the same commit:

- the Benchy's filament (3433.4 mm now, `hfw <model> --profile profiles/voron_klipper.cfg --gcode out.gcode`);
- `scripts/test-hfw.fish`'s pinned cube total (1138.6 mm) and the three fixture material ratios
  (cube 1.0070, sphere 1.0041, torus 1.0107), if the plan changes for them at all;
- determinism: same input, byte-identical G-code, single- and multi-threaded (`HFW_THREADS`).

When HFW moves, the application follows: bump the five `rev =` pins in `crates/nextlayer-hfw/Cargo.toml`,
`cargo metadata` to resolve the lock, `tools/nl-build gate`, then photograph the preview.

## How to look, always

```fish
cd ~/dev/NextLayer-rust
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "preset process Voron 0.2"
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd "wait 600"
tools/nl-cockpit cmd "mode preview"
tools/nl-cockpit raise && sleep 4                                   # the first visible frame rebuilds
                                                                    # the scene and wipes the camera
tools/nl-cockpit view iso && tools/nl-cockpit frame && tools/nl-cockpit zoom 20
tools/nl-cockpit camera                                             # quote it beside the capture
tools/nl-cockpit shot /tmp/look.png
tools/nl-cockpit stop
```

A UI change is not done until it is photographed at a quoted camera, and the capture looked at.

**Do not run `tools/nl-build bench-slice` to answer a question the CLI already answers.** It slices
headless, prints its audit lines, and leaves a window that never exits; the last session lost time to
it for a number (`3439.3 → 3433.4 mm`, +4.7 % CPU) that a single `/tmp/hfw-before` vs `/tmp/hfw-after`
CLI run with `getrusage` gives in thirty seconds.
