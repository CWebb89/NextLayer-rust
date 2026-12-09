# Bugs

Live defects, smallest reproduction first. A defect that is fixed moves into `DECISIONS.md` with the
reason it could not recur; this file only holds what is still wrong.

## A wall standing on a surface floats in mid air

**Fixed** in `DECISIONS.md` D113 (second pass). The bead's section was an oval, and an oval's foot is a
*point*: every wall that starts on a surface — the cabin on the deck — had a wedge of air along its
whole foot. The section's foot is a flat face as wide as the bead, and a test now measures it instead of
describing it. Repro that caught it: `layers 1-86`, iso, `distance 36` — the void under the cabin's wall
was the wall's own taper.

**Corrected 2026-12-08:** the taper was real and D113 fixed it, but it was not the whole of the
"cabin floats" report. The Benchy's stern hatch rim was *absent from the plan* between z = 8.6 and
z = 10.6, so the walls above it started 2 mm in the air; that is HFW's B-2 (`region_from_contours`
could not express a solid island inside a hole) and is fixed in HFW `6754b07`. Both were real, and
only the plan one was visible at the window's zoom.

## The preview's mesh reads as plates rather than rope

**Fixed** in `DECISIONS.md` D113: the section was a rounded rectangle with three flat faces, its mitres
narrowed the bead by `cos(θ/2)`, and the light rig was ours rather than the reference's. What is left of
it is below, and none of it is the mesh's shape any more.

## A wall's crest shows one stub per bead

**Not the lids.** Re-tested by compiling the lid emission out rather than gating it on an environment
variable: `psnr average 44.03 dB` between the two frames, i.e. one bead's worth of difference on the
whole wall. What remains is one plate per layer at an aligned seam — HFW's seam reversal (HFW
`docs/BUGS.md`, "A perimeter can reverse direction at the seam"), drawn honestly as the 0.22 mm
out-and-back bead it is. Two per layer, in the same place, so they read as a column of teeth.

## A curved wall shows a rounded tooth at each contour step

The renderer sweeps a tube along the plan's polyline, so a contour that steps by 0.4 mm turns the tube
by ~26° and the turn rounds; the reference renders a flat facet there. The step is HFW's ("Wall contours
arrive staircased", 52 joints over 60° on the Benchy's layer 100 outer wall), not the renderer's.
