# The parity contract — what the Qt NextLayer is, exactly

The owner's standing rule is that this application must look **and behave exactly**
like the Qt NextLayer (`~/dev/NextLayer`). This file is what "exactly" means: the
measured geometry, the token values, the control anatomy, the behaviour behind each
one, the full shortcut table, and the traps that have already produced wrong answers.

Read a section before you change the surface it describes. Where a number is given it
was measured from a reference frame or read out of a named QML file — both are cited,
so a stale claim can be re-checked rather than argued about.

**The Qt application is frozen as the reference.** No more of its C++ is ported to
Rust (see `DECISIONS.md` D56); it stays runnable, and it is the thing this one is
compared against. `docs/HARVEST.md` says what is still worth lifting out of it.

## How to produce the reference frames

Two commands, run from `~/dev/NextLayer/upstream`. Both render **one real GL frame,
headless, 1920×1080**, and neither opens a window on the desktop:

```fish
# Model mode — the shell, the sidebar, the plate, the plate toolbar
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt \
    ../oracle/models/cube_20.stl --smoke --shot /tmp/qt-model.png

# Preview mode — the legend, the g-code window, both sliders, the footer
QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt \
    ../oracle/models/cube_20.stl --preview ../oracle/baseline/gcode/cube_default.gcode \
    --smoke --shot /tmp/qt-preview.png
```

Both print `frame 1920x1080, covered NN.NN%`; a frame that covered nothing is a
failure, not a pass. Useful flags: `--panel-left`, `--settings-tab process`,
`--dump-tabs`, `--dump-subtab process/surface`.

For a **live** comparison (the owner's preferred one) launch both applications on an
empty workspace at full size and capture the window geometry, not the screen:

```fish
hyprctl dispatch 'hl.dsp.focus({workspace=5})'
hyprctl dispatch 'hl.dsp.exec_cmd("/home/cwebb/.local/bin/next-layer /home/cwebb/downloads/3DBenchy.stl")'
sleep 20; grim -g "9,49 1902x1022" /tmp/qt-live.png
```

Never argue about a look without one of these beside our own `tools/nl-cockpit shot`.
The headless frame is the tie-breaker for numbers; the live capture is the tie-breaker
for feel.

## Measured geometry (1920×1080 frame)

| element | size | where it comes from |
| --- | --- | --- |
| header | **56 px**, hairline under it | `Metrics.headerHeight`, measured y = 0…55 |
| settings sidebar | **514 px** docked either side | `Metrics.settingsWidth`, measured x = 0…513 |
| sidebar resize handle | **10 px**, `SizeHorCursor`, double-click resets to 514 | `main.qml` `panelResizeHandle`, min/max clamp `minPanelWidth`/`maxPanelWidth` |
| tool rail | **48 px wide**, inset **8 px** from the viewport's left edge | measured x = 535…583 |
| plate toolbar | **56 px** tall strip, `rowHeight + md*2` | `ViewportToolbar.qml` |
| preview right column (`rightStack`) | `min(430, viewport.width * 0.46)` | `main.qml` `rightStack` |
| g-code window | **330 px** wide | `GcodeWindow.qml` |
| layer slider | **132 px** wide, `min(0.8 * viewport.height, 560)` tall, right margin 6, vertically centred | `LayerSlider.qml`, `main.qml` |
| layer-mode chip (`RANGE`/`ALL`/`1 LAYER`) | **74 × 24**, centred above the slider, 6 px gap | `main.qml` `layerModeButton` |
| moves slider | full viewport width, one strip just above the footer, label `Move a-b / n` above its right end | `MovesSlider.qml`, measured track y ≈ 992…997 |
| footer | **64 px**, hairline above it, **always present** | `Metrics.footerHeight`, measured y = 1016…1079 |
| status toast | bottom-left of the viewport, 8 px margin, shifts right by the drawer width + 6 when the object drawer is open | `main.qml` `statusToast` |
| object card (selection) | **300 px** wide, bottom-left of the viewport | `SelectionCard.qml` |
| transform card | **300 px** wide, floats top-left of the viewport, only while Move/Rotate/Scale/Cut/Duplicate is armed | `TransformPanel.qml` |
| object drawer | **386 px** wide, handle column 18 px | `Metrics.drawerWidth`, `drawerHandleWidth` |
| object settings dialog | `min(720, w − 32) × min(680, h − 32)` | `ObjectSettingsDialog.qml` |
| preset editor dialog | `min(1180, w − 32) × min(880, h − 32)` | `PresetEditorDialog.qml` |
| calibration dialog | `min(940, w − 140) × min(620, h − 110)` | `CalibrationDialog.qml` |
| settings row | **40 px** pitch; label left at 16 px, control cell right-aligned, **227 × 38**, panel content inset 16 | measured; `Metrics.rowHeight`, `controlHeight` |

`windowWidth`/`windowHeight` are 1600 × 950 as the designed size; the reference frames
are 1920 × 1080 because that is this machine's panel.

## Design tokens

Three singleton files hold every value. Mirror the **values**; never copy the files
(they are AGPL-3.0-or-later, this repository is not).

### `theme/Colors.qml` — matugen MD3 palette

36 role values, then derived tokens computed from them, so a palette handed over by
matugen recolours the whole application. **Read the roles, not the hex.**
`Colors.qml`'s literals are compiled-in defaults; on this machine `Host.palette`
(matugen output) overwrites them at start-up, which is why the live frames measure
`(30,16,11)` where the default is `#1a110e` = `(26,17,14)`. Our `Palette` already
follows the same rule (`Scheme::NextLayer` is the default; matugen overrides it).

Roles: `primary #ffb597`, `primaryText #552107`, `primaryContainer #71361b`,
`primaryContainerText #ffdbcd`, `secondary #e7beae`, `secondaryText #442a1f`,
`secondaryContainer #5d4034`, `secondaryContainerText #ffdbcd`, `tertiary #d3c78f`,
`tertiaryText #373106`, `tertiaryContainer #4f471b`, `tertiaryContainerText #efe3a8`,
`error #ffb4ab`, `errorText #690005`, `errorContainer #93000a`,
`errorContainerText #ffdad6`, `background #1a110e`, `backgroundText #f1dfd9`,
`surface #1a110e`, `surfaceText #f1dfd9`, `surfaceVariant #53433e`,
`surfaceVariantText #d8c2ba`, `surfaceDim #1a110e`, `surfaceBright #423733`,
`surfaceContainerLowest #140c09`, `surfaceContainerLow #231a16`,
`surfaceContainer #271e1a`, `surfaceContainerHigh #322824`,
`surfaceContainerHighest #3d322e`, `outline #a08d86`, `outlineVariant #53433e`,
`inverseSurface #f1dfd9`, `inverseOnSurface #382e2a`, `inversePrimary #8e4d30`,
`shadow #000000`, `scrim #000000`.

Derived (all relative to the roles, so they follow a palette swap):

| token | rule |
| --- | --- |
| `textPrimary` | `surfaceText` |
| `accent` | `primary` |
| `textSecondary` | `surfaceVariantText` |
| `textTertiary` | `surfaceVariantText` at 70 % |
| `textMuted` | `surfaceVariantText` at 42 % — disabled and placeholder only |
| `edge` / `edgeStrong` | `outlineVariant` / `outline` |
| `success` | `#4ade80` |
| `selectedFill`, `hoverFill` | `surfaceText` at 8 % |
| `pressedFill` | `surfaceText` at 22 % |
| `separator` | `surfaceText` at 12 % |
| `accentDim`, `errorDim` | `primary` / `error` at 16 % |
| `urgent` | `error` |

Viewport — **ratios, not roles.** The 3D scene is three flat tones apart by a fixed
amount (background 0.329, plate 0.2666, plate side 0.133 in the dark scheme) with grid
lines a tenth brighter than the plate, reproduced on the theme's own hue:

```
viewportBackground = mix(surfaceVariant, outline, 0.25)      measured (105,85,79)
viewportPlate      = mix(viewportBackground, black, 0.38)    measured  (65,52,48)
viewportPlateSide  = mix(viewportBackground, black, 0.62)
viewportGrid       = mix(viewportPlate, surfaceVariantText, 0.42)
```

Temperature ramp for the preview's temperature colouring: `tempCool = primary`,
`tempWarm #f59e0b`, `tempHot #dc2626`.

### `theme/Metrics.qml`

`hairline 1`, `spacing 8`, `sectionGap 8`, `panelPadding 22`, `panelMargin 20`,
radii `8 / 13 / 17`, `borderWidth 1`, `cardBorderWidth 2`, `controlHeight 38`,
`rowHeight 40`, `controlGap 8`, `controlPaddingX 16`, `controlPaddingY 8`,
a spacing ladder `xxs 2 · xs 4 · sm 6 · md 8 · lg 12 · xl 16 · xxl 20 · huge 24`,
gauge `track 5`, `knob 19`, window `1600 × 950`, `gripSize 16`, `headerHeight 56`,
`footerHeight 64`, `settingsWidth 514`, `drawerWidth 386`, `drawerHandleWidth 18`.

### `theme/Type.qml`

Family **`JetBrainsMono Nerd Font Mono`** (installed here; the Mono Nerd variant puts
every icon inside one letter cell, so an icon needs no vertical correction against the
text it leads). Sizes `caption 14 · small 16 · body 18 · title 19 · heading 22 ·
large 27 · medium 33 · xlarge 38`. Icon cells `inline 14 · lead 18 · standalone 22`.

Glyphs are **Material Symbols Outlined by ligature name** — the same font families Qt
loads (`src/qt/assets/fonts/MaterialSymbolsOutlined.ttf`, and this machine has them
system-wide). Our `icons.rs` draws the identical glyphs; pin the line box with
`.line_height(px(size))` or the font's tall metrics push glyphs out of their buttons.

### `theme/Units.qml`

Display units only: `system` (`mm` or `in`), `perMillimetre`, `lengthSuffix`,
`lengthDecimals` (4 imperial, 2 metric), `lengthText()`. Everything stored — presets,
projects, the engine — is millimetres; only length fields convert, at the editor
boundary. Percentages, angles, temperatures and speeds pass through untouched.

## The shell, top to bottom

### Header (`views/Header.qml`, 56 px)

Left to right: the product **mark** (22 px cell), the wordmark **`NextLayer`**
(heading 22), the **version chip** (`0.1.2`, bordered, `sm` padding, caption type), a
vertical hairline, the **`≡ File`** button (control height 38, bordered, menu glyph
then the word), a vertical hairline, then the **document name** in `textSecondary` —
or `no model open`.

Right side: **`Save preset`** (bordered pill, hidden unless the sidebar is showing),
then the **mode switch**: one bordered pill of four segments `Home · Model · Preview ·
Device`, the active one filled with `surfaceContainerHigh`, `controlHeight` 38.

`Save preset` + the mode switch are the only header controls. Everything else lives in
the File menu, the plate toolbar and the tool rail.

### The File menu

`New plate`, `Add model`, `Open project…`, `Save project`, `Save project as…`,
`Send to printer…`, `Export G-code…`, `Export configuration`, `Load configuration`,
`Export preset bundle`, `Calibration…`, `Preferences…`, `Keyboard shortcuts`, `About`,
`Quit` — each row shows its shortcut on the right (`main.qml` `fileMenu.entries`).

### Settings sidebar (`views/SettingsPanel.qml`, `views/SettingsTree.qml`)

Docked left or right (draggable with the 10 px handle, remembered across launches,
double-click resets the width). Top to bottom:

1. **Three preset rows** — `Printer`, `Process`, `Filament`. Each row: a dim caption
   label, a combo of that name, and **two** square buttons on the right (the machine
   row has a grid icon that opens the full catalogue, then a gear; the other two have
   the gear alone). A gear opens the **per-scope preset editor window**, it does not
   switch the sidebar.
2. **Scope tab strip** — `Process | Filament | Printer`, active tab underlined in
   `accent`, and a revert-all glyph at the right end.
3. **Page row** — the pages of the current scope, wrapping to as many lines as fit,
   with the active page filled (`surfaceVariant`-ish) and the row's own overflow
   chevron; at the right end three 22 px glyph buttons: **revert**, **search**,
   **list** (the object drawer). The pages come from `assets/settings-layout.json`,
   not from the engine's taxonomy — see `docs/HARVEST.md`.
4. **Sections and rows** for the active page. Each section: a **heading** row
   (caption type, `textSecondary`) then its rows.
5. A thin scrollbar drawn at the panel's right edge, inside the padding.

**Row anatomy** — 40 px pitch, label at the left in `surfaceText` (body type,
`line_clamp(2)` because some labels are long), the control right-aligned in a
**227 × 38** cell:

- **number** — `− value unit +` in one bordered rounded cell: the `−` and `+` are
  glyph buttons at each end, the value centred in accent-ish white, the unit right
  after the value in `textMuted`; a `FloatOrPercentage` setting adds a two-state
  `mm / %` switch inside the same cell.
- **boolean** — a **square checkbox** at the right edge, 20 px, bordered, filled with
  `accent` when set.
- **enum** — a bordered cell with the value and a `▾` at the right; opening it lists
  the vocabulary.
- **modified** — a `⟲` appears at the right of the row for any value that differs from
  the preset; clicking it reverts that one setting.
- **search results** — the section heading becomes the path
  `Tab › Sub-tab › Group`.

Measured in the reference frame: rows are `Layer height / first_layer_height 0.24 mm
or %`, `Line width / Default extrusion width 0.42 mm or %`, `Seam / Staggered inner
seams [✓]`, `Seam gap distance 15% mm or %`.

The Rust application is not a substitute here: a text field where Qt draws a stepper
is a **parity bug**, and so is a flat 383-row list where Qt draws 8 curated pages.

### Viewport (`views/Viewport.qml`)

- **Plate toolbar** across the top, 56 px rounded strip, inset 8: `Plate 1 ▾`
  (accent, with a lock glyph when the plate is locked), `+`, duplicate, lock, delete,
  `⋮` (the plate menu), then a second group (bed/grid actions, undo, redo, view),
  then `Slice plate ▾` and `Export G-code ▾` as bordered split pills at the right.
  Both chevrons open a menu (Slice: this plate / all plates; Export: save / send).
- **Tool rail** down the left, 48 px, 13 icons in **5 groups separated by dividers**
  (from `main.qml` `tools`, in rail order): `move, rotate, scale, face` ·
  `cut, measure` · `text, fuzzy` · `support, seam, colour` · `layers, calibrate`.
  A tool the engine cannot drive is **left out**, not drawn greyed.
- **The bed** is a real plate: a slab ~4 mm thick with its top face at −0.03 mm, drawn
  as four faces, **unlit** in Qt, with a grid (10 mm lines, every fifth heavier,
  anchored on the print origin, one-pixel-wide at any zoom, fading out when a cell
  would cover only a few pixels), **printed artwork** on the top face (the bed picture
  with the manufacturer's logo and `Plate N` label), the plate's own `Plate N ✎` label
  at its back-right corner, and a **vertical column of round icon buttons standing on
  the bed's right side** — delete, auto-orient, arrange, lock, `⋯`, `✕` — which
  foreshorten with the bed like any decal.
- **Origin axes**: small red X / green Y / blue Z arrows at the print origin (the
  bed's front-left corner).
- **Object card** bottom-left while one object is selected: name, measured
  `w × d × h mm`, then `x y z`; several selected adds a count badge.
- **Camera / view cluster** bottom-right: reset, arrow-up, square, grid, grid, layers,
  info, gear — the row that switches projection, framing and bed display.
- **Status toast** bottom-left: the last action's message, going away after a timer.

### Footer (`views/FooterBar.qml`, 64 px, always present)

This is the correction to a claim recorded in `DECISIONS.md` D55 — see D56. The footer
exists in **every** mode; it is only *empty* until there is something to say.

- Left: the status line — `Slicing…`, else the last error (in `error`), else
  `Session.error`, else the cost line once a slice exists:
  `3h25m · 4.3 g · 200 layers · 90452 moves · 812 ms`.
- Right: the layer Z in preview mode (`19.80 mm Z`), drawn only when layers exist.

### Preview chrome

- **Right column** (`rightStack`, `min(430, 0.46 w)`), top-right of the viewport,
  stopping above the camera bar:
  - **`PreviewLegend`** — header row `< >` + a full-width **colour-mode combo**
    (`Feature type`, and the numeric modes list their bands) + a collapse chevron.
    Then a table with the columns **Line type · Time · % · Usage**: a colour swatch,
    the name, the time, the share, then length (`273mm`) and mass (`818mg`) in two
    tones, and a colour-mode dot at the row's right. Below it, **Total estimation**:
    Total filament, Cost, Prepare time, Model printing time, Total time, values
    right-aligned.
  - **`GcodeWindow`** (330 px) — header `< > G-code` + collapse chevron, then
    monospace numbered lines; the line that produced the current move is boxed with a
    white border.
- **Layer slider** at the right edge: a vertical two-handle track, the mode chip
  (`RANGE` / `ALL` / `1 LAYER`) above it, `Layer N` + `19.80 mm` at the top and
  `Layer 1` at the bottom. Markers (custom G-code, pause, tool change) draw as ticks;
  right-click opens the marker menu.
- **Moves slider** along the bottom, two handles, one tick per move, and
  `Move 1-555 / 555` above its right end.
- **`PreviewLegend` per-line-type show/hide** dims the row and rebuilds the geometry.

### Screens

`Home` (recent projects and models, three action cards), `Model` (the shell above),
`Preview` (the shell above with the preview chrome), `Device` (the printer's web UI
in a `WebView`), plus `Welcome` (first run), `SetupFlow` (machine → material →
quality → review, keyboard navigable, `Ctrl+,` reopens), `AlphaNotice`, and the
dialogs: `PresetEditorDialog`, `PresetDiffDialog`, `ObjectSettingsDialog`,
`BedShapeDialog`, `PrintHostDialog`, `CalibrationDialog`, `TextObjectDialog`,
`HollowDialog`, `LayerGcodeDialog`, `StatisticsDialog`, `ShortcutMapDialog`,
`AboutDialog`, `ColourDialog`, `StringListDialog`, `SubstitutionsDialog`,
`PreferencesDialog`, `TextPromptDialog`.

## Behaviour contract

### Viewport

| rule | detail |
| --- | --- |
| left drag | **orbits**, always — and moves an object only with the Move tool armed. Without that guard a rotate that started on the model committed a move |
| middle / right drag | pans; wheel zooms about the cursor |
| clip planes | near = distance × 0.004, far = distance × 8 + plate radius × 8 + 500; a fixed 1 mm near plane clipped into the model |
| framing | **the bed**, never the models — adding/moving/deleting does not rescale the view; a newly opened model is framed once |
| picking | Möller–Trumbore against every visible object's triangles in printer coordinates, nearest hit wins; a click outside the plate's outline is ignored |
| selection | accent **tint**, not axis handles — Qt draws no handles on a bare selection; handles belong to the Move tool |
| multi-select | `Ctrl`-click toggles, `Shift`-click extends from the anchor, drag-rectangle takes every object whose box it touches, `Ctrl+A` selects the plate, and a drag moves every selected object by the same delta, undoably |
| toolpaths | survive orbiting, panning and zooming |
| camera presets | `1`–`7` = iso, top, bottom, front, rear, left, right; `R` resets; `F` frames the plate; `O` toggles ortho (the ortho camera keeps the perspective framing so switching does not resize the plate) |
| off-bed | an object past the usable plate (plate minus skirt/brim margin and 2 mm) is tinted `urgent` and the slice refuses in one line |
| visibility | per-object hide, `Ctrl+I` isolate, `Ctrl+Shift+H` show all; hidden objects are excluded from the slice |

### Settings

Per-field revert (`⟲`), per-page reset, per-page and per-scope modified counters,
search across every scope with results labelled `Tab › Sub-tab › Group`, one editor per
setting type (boolean checkbox, closed enum, open enum, number with the definition's
range and unit, mm/% pair, X/Y pair, point list, bed shape, colour, file picker, G-code
substitutions, string list, multi-line G-code), and the engine's own description on
every row's hover. Preset visibility modes (Simple/Advanced/Expert) are **`n/a` by
decision**: every setting is shown from the first launch, and navigation comes from the
curated pages plus search.

### Presets

Three scopes (`Printer`, `Process`, `Filament`). A gear opens that scope's editor
window (`min(1180, w−32) × min(880, h−32)`) with a page strip named and ordered like
the reference slicer's, a preset combo, revert, **Save / Save as / Rename / Delete /
Add printer / Compare…**, and it re-reads the settings model on every change so an
edit shows and Save enables. A vendor preset cannot be renamed or deleted, and the
reason is shown. `Compare…` opens two presets of the same kind side by side, listing
every value they set differently; the panel's "N changed" label opens the same window
in its pending-edits mode.

Presets also import from another slicer (every Orca/Bambu/Prusa/SuperSlicer/Slic3r
install found under the config home, or one shared `.json`/`.ini` file), with
`inherits` chains resolved, a report of what was taken / refused / belongs to another
kind / is unknown here, and the printer catalog (67 vendors, 428 machines) generated
into a bundle.

### Preview

The plan is sliced object by object, so the layer table climbs twice on a two-object
plate: a layer range selects by **height** (`print_z <= the nth entry's`), not by layer
index. `T` toggles the toolpath, `[` / `]` step a layer, `Space` switches model ↔
preview. The legend's totals must agree with the sliced file's own footer, and the
preview's role colours come from the same `feature_of(kind)` classification the writer
uses, so a colour and a `;TYPE:` comment cannot disagree.

### File and window lifecycle

`Ctrl+N` new plate, `Ctrl+O` add a model, `Ctrl+Shift+O` open a project, `Ctrl+S` /
`Ctrl+Shift+S` save / save as, `Ctrl+E` export G-code, `Ctrl+Shift+E` export the
configuration, `Ctrl+Shift+I` load a configuration, `Ctrl+Shift+B` export the preset
bundle, `Ctrl+,` preferences, `Ctrl+Alt+S` reopen setup, `?` the shortcut map,
`Ctrl+Q` quit. Closing with an unsaved plate asks **save / discard / cancel**. A file
that is already a print (`.gcode`, or a `.gcode.3mf`) opens in the toolpath preview
instead of being imported as a mesh.

### The full shortcut table (`main.qml` `shortcutList`)

| key | action | group |
| --- | --- | --- |
| `Ctrl+N` | New plate | File |
| `Ctrl+O` | Add a model | File |
| `Ctrl+Shift+O` | Open a project | File |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / save as | File |
| `Ctrl+Q` | Quit | Application |
| `Return` | Slice the plate | File |
| `Ctrl+E` | Export G-code | File |
| `Ctrl+Shift+E` / `Ctrl+Shift+I` | Export / load configuration | File |
| `Ctrl+Shift+B` | Export the preset bundle | File |
| `Ctrl+,` | Preferences | Application |
| `?` | Shortcut map | Application |
| `Ctrl+Alt+S` | Reopen the setup flow | Application |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo | Edit |
| `Delete` | Delete the selection | Edit |
| `Ctrl+D` | Duplicate | Edit |
| `Ctrl+A` | Select every object | Select |
| `Escape` | Deselect, then leave the current tool | Select |
| `Ctrl+I` / `Ctrl+Shift+H` | Isolate / show everything | View |
| `Ctrl+L` | Object list | View |
| `Ctrl+Shift+A` | Arrange the plate | Tools |
| `Ctrl+R` | Auto-orient the selection | Tools |
| `L` | Lay on face | Tools |
| `M` | Move tool | Tools |
| `U` | Measure | Tools |
| `Ctrl+Shift+P` | This object's settings | Object |
| `Ctrl+Shift+D` | Settings changed from the preset | Presets |
| `Space` | Model ↔ preview | View |
| `R` | Reset the camera | Camera |
| `F` | Frame the plate | Camera |
| `O` | Orthographic | Camera |
| `1`–`7` | The seven view presets | Camera |
| `↑` / `↓` | Step one layer | Preview |

The table drives the key handling *and* the `?` window, so help cannot drift from code.
One table, one source.

### Engine capability filtering

The Qt application hides the settings HFW does not apply: `assets/engine-capabilities.json`
marks 175 settings as unavailable on this engine, and the panel hides them by default
(`--engine-capabilities none` switches it off). We do **not** ship that JSON: HFW's own
settings surface already carries each row's status, and deriving the filter from the
live document is the honest version of the same feature.

## Traps — things that have already produced a wrong answer

1. **The footer exists.** It is 64 px in every mode, with a hairline above it, and it is
   simply empty until there is a status or a result. Measured on the current build:
   y = 1016…1079 is `(30,16,11)` with the hairline at y = 1016, while the viewport's
   `(105,85,79)` stops at 1015. D55's "the Qt application has no footer in Model mode"
   was read off a screenshot whose footer happened to be empty. D56 corrects it.
2. **The palette on this machine is matugen's, not `Colors.qml`'s literals.** Compare
   roles, and expect the live values to differ by a few points from the defaults.
3. **The header's mode switch has four segments** (`Home · Model · Preview · Device`),
   not two, and `Save preset` sits to its left.
4. **The settings panel docks either side** and is resizable; our fixed right-hand
   column is a simplification, not parity.
5. **A screenshot taken before the first slice is not a look reference for the
   footer, the legend, the sliders or the G-code window** — those are empty then.
6. **`--smoke` prints `covered NN%`**: a frame with nothing in it is a failure. The
   preview frame also warns `GcodeView never initialized` when the toolpath did not
   load; the chrome is still drawn, the toolpath is not.
7. **Qt draws no axis handles on a selection.** A tint. Handles are a tool.
8. **The bed is unlit in Qt**, one flat tone per face. This renderer lights
   everything, so `stage_colors` pre-divides by the face's lighting to land on the
   same tone — a documented compromise until the plate artwork stage carries a
   texture (which is where the honest per-vertex "no lighting" flag belongs).
9. **Glyph choice matters**: only Nerd Font codepoints exist in the family (test with
   `fc-list ":charset=f0349"`). `U+26B2`/`U+27F2` are not in it; `U+F0349`/`U+F006F`
   are.

## Definition of done for parity

Side by side, at full size, for each of Model and Preview: the same regions in the same
places with the same sizes, the same 3D content, the same rows drawn with the same
controls, and the same behaviour behind the same keys. Concretely, a parity review runs:

1. `--smoke --shot` of the Qt application in Model mode, beside `nl-cockpit start
   --file <the same model>` + `nl-cockpit shot`.
2. The same pair in Preview mode, after a slice, with the layer slider on a middle
   layer.
3. `nl-cockpit cmd "slice"` + `wait`, then compare the footer's cost line and the
   legend's totals against Qt's for the same preset and model.
4. Every shortcut in the table above exercised through the cockpit, or named as
   missing.
