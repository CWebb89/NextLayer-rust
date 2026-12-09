# Bugs

Live defects, smallest reproduction first. A defect that is fixed moves into `DECISIONS.md` with the
reason it could not recur; this file only holds what is still wrong.

Two entries that used to sit here — "a wall standing on a surface floats in mid air" and "the
preview's mesh reads as plates rather than rope" — are closed (D113 for the section's foot, HFW
`6754b07` for the plan's missing rim) and are recorded in those places. What remains is drawn from
this application's own preview of this engine's plan, and every item is the plan's, not the
renderer's: `docs/HFW-REQUESTS.md` HR-3 is the open one that a person sees first.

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
