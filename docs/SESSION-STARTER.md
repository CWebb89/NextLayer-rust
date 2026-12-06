# Session starter

Paste this into a new session. It names the project, the goal and the file that holds the work.

```
HFW and NextLayer-rust. Goal: HFW must be better than libslic3r (PrusaSlicer/Orca's engine), and this
application better than PrusaSlicer/Orca. Read docs/NEXT-SESSION.md, docs/DECISIONS.md D114 and D116,
and ~/.pi/agent/projects-memory/nextlayer-rust/MEMORY.md, then do the work in NEXT-SESSION.md.

Rules: don't ask me to choose between options — measure, decide, do it. Report what you ran, in one of
the three forms (ran and passed / ran what could be run / cannot run here). A number names the command
that produced it. Use ~/downloads/3DBenchy.stl for slicing measurements. Test tiers: targeted
`cargo test -p <crate> --test <file>` while editing (seconds), `cargo test --workspace` (~2 min) when a
crate changes, `tools/nl-build gate` (app) or `fish scripts/test-hfw.fish` (HFW, 15+ min) once, before
calling it done — and not at all when only tests changed. Photograph the window; a UI change that was
not photographed was not checked.
```

## What "done" looks like for the current piece of work

`docs/NEXT-SESSION.md` holds the current one (an exact medial-axis wall) with the four numbers that
decide it, so the next session has a reachable target instead of an opinion.
