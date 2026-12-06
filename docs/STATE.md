# STATE — what works, what does not, and how to check

> Written 2026-12-08 after a session that fixed four small things and broke the user's trust
> doing it. Read this before touching anything. **Nothing new is built until every line under
> "broken" is either fixed or moved to "decided not to fix" with a reason.**

## Run it

```fish
next-layer-rust          # ~/.local/bin shim -> tools/nl-run; prints the binary and its build time
tools/nl-run --release   # the release build
```

`nl-run` prints `target/debug/nextlayer-desktop (debug), built HH:MM:SS`. If a window looks
older than the tree, that line is where to look first — and a missing feature is either a bug
or a stale binary, which one line answers.

## The gate

```fish
tools/nl-build gate          # fmt, clippy -D warnings, every test  (last: 432 passed, 17 skipped)
fish scripts/test-hfw.fish   # the engine, in ~/dev/HFW               (last: ALL CHECKS PASSED)
```

Nothing is reported as done on less than: the gate, plus a capture of the window at a quoted
camera for anything a reader sees. A test proves the model; the capture proves the look.

## Working, verified by a measurement or a capture

- Slicing the Benchy through the engine: 240 layers at 0.2 mm, 3.42 m of filament, the
  material ratios 1.0070 / 1.0037 / 1.0151, the cube's G-code total 1138.6 mm.
- The Model screen: plate strip, bed chrome on every plate (**including an empty one**),
  object drawer, transform cards, object settings, close guard, project save/open.
- The Preview screen: role-coloured toolpath, the Feature type card (every line type the
  reference lists, the unused ones dimmed, the list bounded and scrollable), the layer
  slider (which no longer orbits the camera), the G-code card.
- A window with nothing loaded opens as a bare plate: no placeholder cube.

## Broken — the list that has to empty

1. **A wall's foot still reads as a gap at some junctions.** The bead's foot now sinks two
   chamfers into the layer below; photographed at the deck's rim it is closed, but a capture
   at 20 mm on the Benchy still shows a dark band under the cabin's rim. Not diagnosed.
2. **Walls that start above a cavity are painted as overhang.** The engine's measurement is
   right (HFW `cabin_base`, `HFW_CABIN_OVERHANG=1`: `7 wall paths say they hang over air; 0 of
   them sit on material`, and the raw sections at z=10.5/10.7 confirm a cavity below), so the
   question is whether the *plan* should bridge that cavity instead of starting walls in air.
3. **Gap fill is 3.8 % of the material on the Benchy** where the reference prints walls. The
   ladder drops a loop and the pass fills it; whether that looks right is unresolved.
4. **`Internal bridge` has a row and no producer**: HFW cannot yet tell a bridge over infill
   from a bridge over air.
5. **No skirt** on the Voron 0.2 preset (it sets `skirts: 0`), so the row reads 0 mm — correct
   for the preset, unverified against a preset that asks for one.

## Rules for the next session, to stop the churn

- One change at a time, its gate, its capture, its commit. No "while I am here".
- A number in a document names the command that produced it.
- If a UI change was not photographed, it is not done.
- When a report is about a *picture*, measure the plan before touching the renderer, and the
  renderer before touching the engine: three of the last five "engine bugs" were one of those
  two.
- Every diagnostic that answered a question stays in the tree (HFW `cabin_base`, app
  `cabin_roles`, `scene`'s section test) — they are why the last two questions took minutes
  instead of hours.

## How this got messy, in one paragraph

The wall generator was changed to fix thin bars, and that moved the plan on real walls; the
preview's bead section was changed to close a seam; a feature list was added and the legend
grew past the viewport; the launcher ran a debug binary whose plate furniture was missing when
no model was loaded. Each was a small change and none was checked against the others. That is
the process failure, not a run of bad luck.
