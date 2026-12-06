# Bugs

Live defects, smallest reproduction first. A defect that is fixed moves into `DECISIONS.md` with the
reason it could not recur; this file only holds what is still wrong.

## The legend's rows do not answer a click

**Found 2026-12-06**, with `ydotool` driving a real pointer for the first time.

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd roles                       # every line type, on or off
ydotool mousemove -a -- 725 236                  # a row in the legend card
ydotool click 0xC0
tools/nl-cockpit cmd roles                       # unchanged: the click did nothing
tools/nl-cockpit cmd "legend Sparse infill"      # the same toggle, over the channel: works
```

A real left click anywhere on a legend row leaves the role visible; the channel command with the same
label toggles it. The row carries `.on_click(...)` and `.cursor_pointer()` and is inside the card, so
the suspect is the card's scroll container (`overflow_y_scroll`) swallowing the click, or the hitbox
being rebuilt each frame without the row's id. A click in the *viewport* is delivered correctly
(selecting and clearing an object both work), so the injection path is fine.

## The preview's mesh reads as plates rather than rope

The whole of `DECISIONS.md` D112. One defect, with its own list of what has been ruled out.

## A wall's crest shows one stub per bead

Same entry (D112). Isolated to outer-wall geometry by hiding every other line type; survives
`resolution` 0.25 mm, HFW's sliver and collapsed-ring passes, and (suspiciously) disabling the lids.
