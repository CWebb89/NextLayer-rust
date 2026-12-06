Continue NextLayer-Rust. **One thing only this session: the preview's mesh. The owner's words are
"the renderer of the model does not look good at all… this needs to be fixed before anything… the
model needs to look as good, if not better than orca/prusa when sliced."** Nothing else gets worked on.

Project: `~/dev/NextLayer-rust` (Rust desktop slicer over HFW; `docs/DECISIONS.md` D112 is this task,
`docs/BUGS.md` lists what is broken). Read, in this order: `AGENTS.md` (this repo), then
`~/.pi/agent/projects-memory/nextlayer-rust/MEMORY.md` (section "THE ONE THING" first), then
`docs/DECISIONS.md` D105-D112 for how the bead got here.

Current state: 430 tests green (`tools/nl-build gate`), HFW pinned at `bcf9850`, everything pushed.

Evidence of what's wrong: the owner's captures in `~/pictures/screenshots/` (Benchy, 0.2 mm, 240
layers, layer 54 and layer 240, all line types on) — beads read as **flat plates with square ends**
standing out of the wall, instead of stacked rounded rope.

Already ruled out by measurement, do not repeat: contour resolution (0.12 and 0.25 mm change nothing);
HFW's seam-sliver and collapsed-ring passes (`bcf9850`); two unrelated loops mitred together (fixed by
`ToolpathMove::path`, D110); the cabin's "missing layer" (the plan is correct — `wall_loops_per_layer`
shows the deck's top surface inside the cabin footprint on layers 39-41; the crevice was the section's
pointed foot, fixed by the flat-foot section, D111). The no-lid test was **suspect**: the build was
pixel-identical, which is more likely an env var failing to reach an app the cockpit spawns than a real
null result — redo it by compiling the lid emission out.

The shape of the fix (D112): one tube per plan path; bisector at a joint, perpendicular at an end, with
the section stretched by `1/cos(θ/2)` so a mitre does not narrow the bead; enough facets to read as
rope (six corners is a rounded rectangle, eight to ten is rope — measure the vertex cost, 74k beads);
per-vertex normals across the section **plus ambient occlusion along the creases**, which is most of
what the reference's preview is.

Two runs are always one command away — the reference, and our own G-code in the reference's renderer:

```fish
# Orca's own numbers, from its sliced file
grep -m1 '; total layer number' ~/downloads/3DBenchy_PLA_39m45s.gcode
# the Qt application rendering OUR g-code (it writes its own window shot)
cd ~/dev/NextLayer/upstream && build/src/next-layer-qt/next-layer-qt \
    --preview /tmp/ours-benchy.gcode --smoke --shot /tmp/qt-ours.png
```

Driving and looking — the camera and the legend's state are scriptable, so a capture is reproducible:

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd "preset process Voron 0.2"      # 0.2 mm: the reference's own layer height
tools/nl-cockpit cmd slice && tools/nl-cockpit cmd "wait 600"
tools/nl-cockpit cmd "select 1"
tools/nl-cockpit view top && tools/nl-cockpit frame && tools/nl-cockpit pan -368 0   # centre the bow
tools/nl-cockpit view iso && tools/nl-cockpit zoom 9
tools/nl-cockpit camera                              # yaw/pitch/distance: quote these beside a capture
tools/nl-cockpit cmd roles                           # which line types are drawn
tools/nl-cockpit shot /tmp/look.png
```

`ydotool` is installed and working (pointer position 1:1 by halving: `ydotool mousemove -a -- X/2 Y/2`
lands at X,Y; wheel is `ydotool mousemove -w -- 0 1`; click `ydotool click 0xC0`). A click in the
viewport selects and clears correctly; a click on a legend row does nothing (`docs/BUGS.md`) — use
`cmd "legend NAME"` instead.

The gate is `tools/nl-build gate`, and a UI change is not done until it has been photographed at a
*quoted* camera. Report results as ran-and-passed / ran-what-could-be-run / cannot-run-here.
