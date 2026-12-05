# Development

Machine: Arch Linux + Hyprland (Wayland), Intel CometLake UHD graphics (Mesa,
`vulkan-intel`), Rust 1.100.1, fish shell.

## Prerequisites (already present on this machine)

Build libraries GPUI needs: `wayland`, `libxkbcommon`, `libx11`, `libxcb`,
`fontconfig`, `pkgconf`. Runtime: a Wayland or X11 session plus a Vulkan or GL
driver (`mesa`, `vulkan-intel`).

```fish
pkg-config --modversion wayland-client xkbcommon x11 xcb fontconfig
```

## Build and run

Heavy builds are memory-capped on this machine (16 GB, zram swap only):

```fish
cd ~/dev/NextLayer-rust
# with a model (STL, 3MF or OBJ — HFW's own fixtures are handy)
./run.sh ~/dev/HFW/fixtures/cone.stl
# first build only (heavy: memory-capped)
systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo build -p nextlayer-desktop
# every day: run it
./run.sh
```

First build ≈ 6–9 min (~420 crates). Incremental builds are seconds.

## Checks that belong to every change

```fish
cargo fmt --check
systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo clippy --workspace --all-targets -- -D warnings
systemd-run --user --scope -q -p MemoryMax=6G -p MemorySwapMax=2G -- cargo test --workspace
```

Expected test count today: **138** — `nextlayer-core` (bed, document, placement,
undo) 24, `nextlayer-viewport` (camera, projection, picking, gizmo and bed-drag
maths) 45, `nextlayer-render` (scene, GPU layout) 18, `nextlayer-hfw` (import,
units, slicing, G-code verification) 15, and `nextlayer-desktop` (GPUI input,
shortcuts, selection, gizmo drag, body drag, edit keys, bed following, import
placement) 28 plus its transform panel 8.

The `nextlayer-hfw` suite takes ~20 s because six of its tests really slice: HFW's
cost is roughly triangles x layers. They use this repository's `fixtures/`
(checked in from HFW, see `fixtures/README.md`), so the gate needs no neighbouring
checkout — only the pinned HFW revision, which Cargo fetches from GitHub.

## Slicing by hand today

There is no Slice button yet (Stage 5B). To exercise the slicing path, run that
crate's tests with output:

```fish
cd ~/dev/NextLayer-rust
cargo test -p nextlayer-hfw slice:: -- --nocapture
```

Expected: nine slice tests pass, the fastest a couple of seconds, the real-model one
~6 s. A failure message from HFW's verifier means the engine disagrees with its own
output — that is a genuine finding, not a flaky test.

## Manual verification (what "it works" looks like)

1. Start the binary from a terminal: no output, window appears within a few
   seconds (first frames take ~4 s while shaders compile).
2. Header reads "NextLayer / Rust" left, "Stage 4B — import, select, transform"
   right.
3. Centre panel shows a 220 mm bed outline with its origin at the front-left
   corner (where the red/green/blue axes start), a 10 mm grid, and a lit orange cube
   standing in the middle of the plate (the placeholder used when the plate is
   empty). Bottom-left of the viewport shows the GPU name (e.g.
   `Intel(R) UHD Graphics (CML GT2)`), the projection, the orbit distance and the
   snap step.
4. **Middle-drag** orbits, **shift + middle-drag** pans, **wheel** zooms. The cube
   must not move relative to the bed — only the camera moves.
5. Resize the window: the bed stays fully visible at any shape (the vertical field
   of view widens in narrow panels), no flicker, no stale pixels.
6. Press `2` (top view), `4` (front), `1` (iso), `p` (orthographic), `f` (frame).
   The toolbar chip highlight follows the number keys.
7. Start it with a model path: the test cube is replaced by the model, dropped onto
   the middle of the bed with its lowest point on `Z = 0`, selected automatically, and the status bar shows
   `#1 name · N tris · H mm tall · 1 on plate · undo 1`. The left panel lists it;
   clicking a row selects it.
8. With a selection the viewport draws the translate gizmo over the object: red X,
   green Y, blue Z arrows plus three amber/teal/violet plane squares. Drag an
   arrow: the object slides along that axis in 1 mm steps, and releasing leaves
   **one** undo step (`Undo: N` in the status bar goes up by one for the whole
   drag). Hold Alt while dragging: no snapping.
8b. **Grab the model itself** anywhere away from the gizmo and drag: it slides
   across the bed like Orca/PrusaSlicer's move tool, keeping its height, in 1 mm
   steps, one undo step. Pressing the body also selects it. Pressing a handle
   still wins over the body.
9. Press `Escape` mid-drag: the object returns to where it was and the status bar
   does not gain an undo step.
10. Right panel: click a value, type a number, Enter. The object moves by exactly
    that much and the drawn position matches. `−`/`+` step the value. Typing a
    zero scale shows a refusal instead of collapsing the model.
11. `Del` removes the selection, `Ctrl+D` duplicates it (offset 10 mm, named
    `… copy`) and selects the copy, `Ctrl+Z` undoes, `Ctrl+Shift+Z` redoes.
12. Close the window: the process exits (`pgrep -f debug/nextlayer-desktop$` empty).

### Controls

| Input | Action |
| --- | --- |
| middle-drag | orbit |
| shift + middle-drag | pan |
| wheel | zoom |
| `1` | isometric (default) |
| `2` / `3` | top / bottom |
| `4` / `5` | front / back |
| `6` / `7` | left / right |
| `F` | frame the selection, or the whole plate when nothing is selected |
| `P` | perspective ↔ orthographic |
| left click | select the object under the pointer / clear the selection |
| drag a gizmo handle | move the selection along that axis or plane (1 mm snap) |
| drag the model body | slide the model across the bed, height unchanged (1 mm snap) |
| Alt (held while dragging) | no snapping |
| arrows / PageUp / PageDown | nudge the selection 1 mm in X·Y / Z |
| `Delete` | delete the selection |
| `Ctrl+D` | duplicate the selection |
| `Ctrl+Z` | undo |
| `Ctrl+Shift+Z` or `Ctrl+Y` | redo |
| `Escape` | cancel a drag, else clear the selection |
| click a value in the panel | type a number (Enter commits, Escape cancels) |

The toolbar in the top-left of the viewport does the same things with the mouse.
A click inside the viewport gives it keyboard focus.

## Machine-specific traps

- **Screenshots of an unfocused window are colour-shifted.** `decorations.lua`
  sets `inactive_opacity = 0.75`, so an unfocused app is blended 25 % with the
  wallpaper. Numbers looked like `29,33,43` instead of `27,30,36`. Focus the
  window before capturing (`hyprctl dispatch focuswindow …`, or just launch it
  and don't steal focus), otherwise numeric pixel checks are meaningless.
- **Hyprland tiles the window** at 948x1022 instead of honouring the requested
  1280x800: there is no floating rule for class `nextlayer-rust`. That rule
  belongs in `dotfiles`, not in this repo.
- `shot app <out> -- <cmd>` captures too early for this app (the first frame takes
  ~4 s), so it produced a wallpaper-only image. Use `shot full` after `sleep 9`,
  then crop to the window rectangle from `hyprctl clients -j`.
- **After a resize, wait ~2 s before capturing.** GPUI can render one or two
  frames at a transient window size (observed: a 1904x1024 frame for a 948x1022
  window), so a screenshot taken immediately shows a wrongly-scaled scene.
- Never `hyprctl dispatch 'hl.dsp.window.move(...)'` to reach the app window: it
  acts on whatever is focused, which may be the terminal you are typing in. If a
  window must be focused, launch it and capture immediately, before anything else
  takes focus.
- lean-ctx's shell allowlist blocks `lspci`/`vulkaninfo`; use the native bash tool
  for hardware probing.
- **Model colours are lit, so exact-colour checks need the light term.** A model
  vertex of `0.62, 0.67, 0.75` appears as roughly `146,158,177` on an upward face
  and darker on the sides. Check for a *cluster* of bright pixels, not one value.

## Capturing for review

```fish
hyprctl dispatch 'hl.dsp.window.center()'
shot full ~/pictures/screenshots/screenshot-(date +%Y-%m-%d)_stage2-viewport.png
```

Then either look at it, or check it numerically (see `DECISIONS.md` D10):

```fish
python3 - <<'EOF'
from PIL import Image
from collections import Counter
# Any capture of the window; `shot full` writes the PNG and prints its path.
im = Image.open("screenshot-YYYY-MM-DD_label.png").convert("RGB")
vp = im.crop((240, 48, 720, 1010))          # inside the window, left panel excluded
c = Counter(vp.get_flattened_data())
print("grid", c[(51, 56, 66)], "bed", c[(106, 114, 127)], "cube", c[(216, 149, 63)])
EOF
```

## Troubleshooting

| Symptom | Likely cause |
| --- | --- |
| Window never appears, process alive | GPU/EGL init problem; add `RUST_LOG=info` and `env_logger::init()` |
| Viewport panel is empty, no error | no `WgpuContextHandle` (headless/test window, or device lost) — `draw()` returns `None` by design |
| `wgpu` validation panic in the log | zero-sized render target or a pipeline/attachment format mismatch; check the clamp in `ViewportView::target_size` |
| `error: failed to run custom build command for … wayland/x11` | missing `pkg-config` development package |
| Linker OOM during build | the build was not run under `systemd-run … MemoryMax=6G` |

## Known state

- Stages 1–4B complete: shell, viewport, camera controls, model import through
  HFW, selection, translate gizmo, numeric transform fields, snapping, undo/redo.
- Translate is the only gizmo mode; rotation and scale are numeric fields.
- Still missing: slicing, toolpaths, project files, multiple plates, settings UI.
- `Cargo.lock` is kept (binary workspace): versions are deliberate.
- The repository is public at <https://github.com/CWebb89/NextLayer-rust>. HFW is
  pinned by git revision, so a clone needs no neighbouring checkout; the slicing
  fixtures are checked in.
