# AGENTS.md — NextLayer-Rust

Project rules for the agent. The machine-wide rules in `~/.pi/agent/AGENTS.md` and the
project brief in `NextLayer-Rust-Pi-Agent-Start.md` both apply; this file is what is specific
to *this* repository, and what is easy to get wrong on a fresh session.

## What this is

A standalone Rust desktop slicer on top of the **HFW** engine, intended to replace the
Qt/QML NextLayer over time. GPUI-CE for the interface, `wgpu` for the 3D viewport, HFW as a
**Rust dependency only** — never `hfw-capi`, never `extern "C"`, never a subprocess.

The owner is learning software engineering: explain decisions in plain language, keep stages
small and verifiable, and never report a result you did not run.

## Where the project is — read this first, every session

`docs/STATE.md` is the **only** document that describes the present: what works, what is broken,
the next piece of work and the numbers that decide it. The rest of `docs/` is reference, record
or archive, and its first section is the table saying which is which. If a change makes
`STATE.md` wrong, that file is updated in the same commit — it is the one file allowed to make a
claim about "now".

Decision records are numbered `D<n>` and never rewritten (`docs/DECISIONS.md`, indexed by
`docs/INDEX.md`); a need this repository cannot meet itself is asked for as `HR-<n>` in
`docs/HFW-REQUESTS.md` rather than worked around.

**The engine is HFW alone** (D122). PrusaSlicer and OrcaSlicer are oracles — programs run to
produce a number to compare against — and never a dependency, a fallback or a code path.

## The gate

```fish
tools/nl-build gate        # fmt --check, clippy -D warnings, then the workspace tests
tools/nl-build test        # tests alone: cargo nextest (every failure in one run) + doc tests
```

**Iterating is plain `cargo`.** `tools/nl-build` spawns a `systemd-run` memory-capped scope and
then runs the whole workspace clippy + test sweep, which is a minute of work — correct once, as
the thing a change is measured by, and far too slow inside an edit loop. While editing:

```fish
cargo check -p nextlayer-desktop --all-targets
cargo test -p nextlayer-desktop settings_page
cargo fmt -p nextlayer-desktop
```

and then **once**, before saying the change is done, `tools/nl-build gate`. The memory cap is
for heavy builds — a release build, a full clean build, `cargo build --workspace` from cold.
Incremental `check`/`test` of one crate is not heavy and does not need the scope.

Before saying a change is done: the gate, plus a look at the window (below). A test that passes
proves the model; the screenshot proves the look.

## Language server (pi) — type-aware questions, not a substitute for the gate

pi has no LSP of its own; `@gitawego/pi-lsp` is installed and runs `rust-analyzer` over a
persistent per-project session, configured by `~/.pi/agent/pi-lsp.json`. Use it *before* grepping
when the question is about types rather than text: `lsp_definition`, `lsp_references`,
`lsp_hover`, `lsp_symbols`, `lsp_workspace_symbol`, `lsp_call_hierarchy`, `lsp_rename` (preview
only, never `apply`) and `lsp_diagnostics` for one file.

- A position is a **0-based line/character at a usage site** — the tools do not take a symbol
name. Absolute and relative paths both work; the **first call of a session may answer `file not
found`** while rust-analyzer is still loading — retry it (or pass `wait: "full"` to
`lsp_diagnostics`) before concluding a path form is wrong.
- Its diagnostics are `cargo check` of the touched package (`check.workspace = false`), not
clippy. It is feedback, never the verdict: `tools/nl-build gate` decides.
- The first call after a session start pays the workspace load (~40 s measured on this crate set,
warm `cargo check --workspace --all-targets` is 10 s), so batch questions into one call.

`tools/nl-build test` uses `cargo nextest` when it is installed: process-per-test, and
`--no-fail-fast` means one run lists every failing test instead of stopping at the first. It
never runs doctests, so the script follows it with `cargo test --workspace --doc`; an invocation
that passes libtest flags after `--` (`--ignored --nocapture`) falls back to plain `cargo test`.

## Driving and seeing the app — `tools/nl-cockpit`

Nothing on this machine can inject pointer input, so a click cannot be tested by clicking.
The window listens on a Unix socket and takes text commands; the tool starts it, drives it and
photographs it:

```fish
tools/nl-cockpit start --file ~/downloads/3DBenchy.stl
tools/nl-cockpit state
tools/nl-cockpit cmd presets machine
tools/nl-cockpit cmd "preset machine Voron 2.4 350"
tools/nl-cockpit cmd "set layer_height=0.24"
tools/nl-cockpit cmd slice
tools/nl-cockpit cmd "wait 300"
tools/nl-cockpit shot /tmp/look.png            # this window only
tools/nl-cockpit shot /tmp/rows.png --crop 610,600,347,400
tools/nl-cockpit stop
```

If a UI change was not photographed, it was not checked. Look at the capture; describe what is
actually there, not what was intended.

## Test fixtures

Slicing is always tested with **`~/downloads/3DBenchy.stl`** (the owner's fixture, 225 706
triangles), never `cone.stl`. Small shapes are fine for fast unit tests, but a report about how
the application behaves uses the Benchy.

## Presets

Presets come from this machine's own store (`~/.local/share/next-layer/presets/local/…`, YAML),
read by `nextlayer-hfw::library`; the demo bundle in `fixtures/bundle` is the fallback so a
clone still slices. Do not write into the Qt application's store — it has its own indexes and
reads them. The library is read-only at the time of writing; the next piece of work is Save-as
(see `~/.pi/agent/projects-memory/nextlayer-rust/MEMORY.md`).

## Repo hygiene

- Public repo: no secrets, no machine-specific paths, no live printer addresses in tracked
  files. `git check-ignore -v <path>` before committing anything that looks local.
- HFW is pinned **by git revision** in `crates/nextlayer-hfw/Cargo.toml`; bump it deliberately
  and run the gate after.
- Generated files are generated: edit the tool, never the output.
- One source of truth for transforms: `nextlayer_core::Placement`.
- Do not push without an explicit request.

## Reading the docs without loading them

`docs/DECISIONS.md` is 140 KB and `docs/` is over 300 KB: read it whole and the context is gone
before the work starts. `tools/docs-index` writes `docs/INDEX.md`, one line per decision and per
`##` section of every other document, with its line number:

```fish
grep -n 'D7[0-9]' docs/INDEX.md      # find the decision
sed -n '2316,2349p' docs/DECISIONS.md
```

CI runs `tools/docs-index --check`, so a document edited without regenerating the index fails the
build rather than quietly drifting.

## Documentation that must stay true

- `docs/QT-PARITY-SPEC.md` — what the Qt NextLayer is, exactly (measured geometry, tokens,
  control anatomy, behaviour, shortcut table, and the two `--smoke --shot` commands that
  produce the reference frames). **Read the section you are about to touch.**
- `docs/HARVEST.md` — what is worth lifting out of the Qt repository and what is not, with
  what HFW already covers. Check it before writing anything that feels familiar.
- `docs/PARITY-PLAN.md` — stages 9–14, ordered by visible difference per hour.
- `docs/DECISIONS.md` — numbered decisions (D30 bed frame, D43–D50 the look, the tools, the
  presets, D56–D57 the reference and what the frame measured). A decision that changes gets
  a new entry, not a rewrite.
- `docs/ARCHITECTURE.md` — where each module lives and why.
- `docs/DEVELOPMENT.md` — how to build, time a slice, drive the window, where presets come from.
- A number quoted anywhere names the command that produced it.

**`~/dev/NextLayer` is the reference, not the destination** (D56). It is frozen: no more of
its C++ is ported to Rust, because that plan ends at the same QML front end this project
exists to replace. Take its data, artwork and freestanding Rust; never its QML, never its
C++.

## Look — the rule, in the owner's words

**"NextLayer should look and function exactly like NextLayer QML."** This is the owner's
standing requirement, stated repeatedly; treat a visible difference as a bug in this
application, not as a design choice. Concretely:

- Before touching a panel or the shell, read the QML that draws the Qt application's version of
  it (`~/dev/NextLayer/src/qt/qml/**`) and mirror its structure, its `Metrics.*` numbers and its
  `Colors.*` roles. Mirror token *values*; never copy QML files (AGPL, different licence).
- Compare **live, full size, on an empty workspace** — `hyprctl dispatch
  'hl.dsp.focus({workspace=N})'`, launch, then `grim -g "9,49 1902x1022"`. The headless
  `--smoke --shot` render is a second reference, not a substitute. Half-tiled windows hide
  layout differences.
- Do not substitute a different control for one Qt has. If a Qt control cannot be built yet,
  say what is missing and record it in `docs/DECISIONS.md` — no silent replacements, no
  "a button that does nothing is not a roadmap" shortcuts.
- Record what changed and what still differs in `docs/DECISIONS.md`, in that order.
