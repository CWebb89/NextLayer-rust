# NextLayer-Rust — Pi Agent Project Brief

**Purpose:** Build a new, standalone, Rust-authored desktop slicer application called **NextLayer-Rust**, using the existing **HFW** Rust slicing engine. This is a new application architecture, not a rewrite of HFW and not a destructive conversion of the existing NextLayer application.

**Owner / working style:** The project owner is learning software engineering while building these projects. Work must be technically sound, incremental, testable, and explained in plain language. Do not treat the owner as an experienced programmer. Explain important decisions and unfamiliar terms rather than silently making architectural choices.

**Starting rule:** Inspect the actual repositories and current dependency documentation before coding. Do not assume that an earlier plan, this document, or a remembered API exactly matches the checked-out source or the latest framework release.

---

## 1. The mission

Build a genuinely standalone Rust desktop application for 3D printing that will ultimately replace the existing Qt/QML-based NextLayer application.

The desired technology direction is:

- **Rust** for NextLayer's application logic, document/workspace state, commands, interactions, project handling, and integration with HFW.
- **GPUI-CE** for the desktop application interface, subject to proving that it is a suitable and maintainable choice.
- **GPUI Kit / gpui-component** for reusable interface components and docking/workspace UI, subject to checking the current package names, versions, compatibility, licensing, and APIs.
- **wgpu** for the custom 3D viewport renderer.
- **HFW** as the separate Rust slicing engine, called through its native Rust crates/API rather than through its C ABI from NextLayer-Rust.

The result should be a real slicer application, not just a demo window. However, it must be built in small working stages. A small, proven viewport comes before a complete slicer interface.

### Definition of the intended Rust-only boundary

The application code we own should be authored in Rust. Do not introduce our own C++, Qt, QML, `cxx`, `cxx-qt`, or C-ABI bridge into the new application.

Be precise about what “completely in Rust” means: operating systems and GPU drivers are not written by this project, and Rust libraries can rely on native platform libraries internally. That does not make our application C++-authored. The requirement is that **our application implementation and its UI are Rust-based**, without a Qt/QML/C++ application layer.

`wgpu` shaders may use WGSL. That is expected and does not violate the Rust application goal.

---

## 2. Keep the existing projects safe

There are three distinct working projects:

1. **Existing NextLayer** — the current working application. Preserve it.
2. **NextLayer-Rust** — this new repository and the new application being built here.
3. **HFW** — the existing Rust slicing engine. Reuse it; do not rewrite it merely to change the application UI.

### Non-negotiable safety rules

- Work only inside the **NextLayer-Rust** repository unless an explicitly approved HFW change is necessary.
- Never delete, rename, reset, clean, or overwrite the existing NextLayer project.
- Never make speculative changes to HFW just to make the prototype compile. First determine whether an existing public Rust API can be used.
- Do not copy HFW source files into NextLayer-Rust. Use Cargo dependencies against the existing HFW repository during development.
- Do not remove the existing HFW C API. It may remain useful to non-Rust consumers even though NextLayer-Rust should not need it.
- Do not remove any existing NextLayer QML/C++ implementation. The new application is built and tested separately.
- Before changing files, inspect `git status`, branch, remotes, and repository root. Preserve all uncommitted work. Never force-push or rewrite history.
- Do not commit or push unless the owner explicitly asks.

If the local paths differ from the examples below, discover the real paths. Likely paths are `~/dev/NextLayer-rust`, `~/dev/NextLayer` (or `~/dev/next-layer`), and `~/dev/HFW`, but **verify** them rather than assuming.

---

## 3. Understand the current projects before changing anything

### 3.1 Existing NextLayer

The current NextLayer is a hybrid application:

- **QML** describes much of the visible interface: windows, panels, controls, settings pages, layout, and user-facing UI.
- **Qt/C++** hosts the application and provides substantial existing application, scene, viewport, and integration functionality.
- **Rust** already implements part of the application backend. The current Rust crate is built as a static library and uses `cxx` / `cxx-qt` to communicate with the Qt/C++ and QML application.
- The current application also still links a large upstream C++ slicer/application dependency for functionality that HFW has not replaced yet. HFW is already the selected slicing engine; the remaining C++ dependency is not the same thing as HFW.

Important source locations in the existing NextLayer repository (verify they still exist in the local checkout):

- `src/app/Cargo.toml` — current Rust crate configuration.
- `src/app/src/lib.rs` — Rust backend and QML-facing registration.
- `src/app/src/bridge.rs` — C++/Rust data and function bridge using `cxx`.
- `src/app/src/hfw.rs` — Rust declarations/wrappers for HFW's C ABI.
- `src/app/src/HfwEngine.rs` — translates application plate/model data to and from HFW.
- `src/qt/qml/` — current QML interface.
- `src/qt/src/` — current C++/Qt application and viewport code.
- `docs/engine-boundary.md` and `docs/rust-engine-plan.md` — the existing plan to replace the remaining upstream C++ engine/backend responsibilities while retaining Qt/QML. That is a different plan from this new GPUI application.

The old NextLayer Rust backend is useful reference material, especially for project formats, presets, settings conversion, HFW data mapping, and application behaviour. It must not be blindly copied: some code exists specifically to bridge Qt/C++ and will not belong in a standalone Rust/GPUI application.

### 3.2 HFW

HFW is already a Rust workspace and is the slicing engine. Its crates separate responsibilities such as mesh import, geometry, slicing, walls, infill, supports, toolpaths, configuration, G-code, plate management, CLI, and language interoperability.

Important locations in HFW (verify the current tree):

- `Cargo.toml` — workspace members and workspace-wide Rust settings.
- `crates/engine/` — public headless engine facade and pipeline types.
- `crates/plate/` — plate/document-oriented structures and plate slicing.
- `crates/mesh/`, `crates/geometry/`, `crates/slicing/`, `crates/walls/`, `crates/infill/`, `crates/support/`, `crates/toolpath/`, `crates/config/`, `crates/gcode/` — engine components.
- `crates/capi/` — a Rust implementation of a C-compatible API, for consumers written in other languages.
- `docs/DESIGN.md`, `docs/EXPLAINED.md`, `docs/START-HERE.md`, `docs/ENGINE-PARITY.md`, `docs/SETTINGS-LEDGER.md`, and `docs/NEXTLAYER-BRIDGE.md` — important design and integration documentation, where present.

HFW's core is Rust. The `hfw-capi` crate is also implemented in Rust, but deliberately exports C ABI functions. The existence of `hfw.h`, `extern "C"`, opaque handles, or a small amount of `unsafe` inside that crate does **not** mean the slicing algorithms are written in C. The C API is an interoperability doorway for other languages.

### 3.3 The two bridges in the current application

The existing application has two different inter-language boundaries:

1. **Qt/C++ ↔ NextLayer Rust:** `cxx` and `cxx-qt` provide generated glue so the current C++/Qt/QML program can call Rust and expose Rust-backed objects to QML.
2. **NextLayer Rust ↔ HFW:** the `hfw.rs` wrapper declares HFW's C ABI functions, and `HfwEngine.rs` maps application data into HFW handles and records.

These are not the same bridge and they point in different directions. The new standalone Rust application should remove the need for both bridges in its own architecture:

- GPUI calls NextLayer Rust code directly because the app itself is Rust.
- NextLayer-Rust calls HFW's Rust crates/API directly through Cargo dependencies.

Do not confuse “HFW has a C API” with “HFW is written in C.”

---

## 4. Required research before implementation

The framework ecosystem and crate APIs can change. Use current primary sources and inspect actual examples before selecting versions or writing integration code.

### 4.1 GPUI-CE and GPUI Kit

Verify all of the following:

- The current GPUI-CE repository, crate/package name, release/tag, Rust version requirements, license, and Linux/Arch build requirements.
- Whether GPUI-CE is suitable for standalone applications without the Zed editor application, Zed account, Zed runtime, or Zed-specific application architecture.
- Which capabilities are actually available in the version being considered (custom GPU drawing, window lifecycle, input events, timers/tasks, text input, menus, accessibility, etc.).
- The current GPUI Kit / `gpui-component` package name, version, license, supported GPUI version, docking functionality, and example application.
- Whether GPUI Kit's docking/workspace system is stable enough to use or should be added later.
- Whether GPUI-CE and the chosen GPUI Kit versions are mutually compatible.

**Important Zed distinction:** GPUI originated in Zed, and GPUI-CE is derived from that GPUI code lineage. A standalone GPUI-CE app does not need to be the Zed editor or depend on the Zed application. Do not claim there is absolutely no Zed ancestry. If the owner requires zero Zed code lineage, GPUI-CE does not satisfy that stricter requirement and this must be raised explicitly before proceeding.

Do not silently substitute egui, Slint, Tauri, Qt, or another GUI toolkit. The owner's intended direction is GPUI-CE + GPUI Kit. If compatibility or feasibility is a blocker, report evidence and alternatives rather than changing frameworks without approval.

### 4.2 wgpu and the GPUI viewport integration

A 3D viewport is not automatically available just because the application uses GPUI. Verify the actual supported way to render custom GPU content inside the selected GPUI-CE version.

Investigate:

- Whether the GPUI window exposes a compatible GPU device/queue or custom GPU rendering hook.
- Whether the chosen integration requires sharing a `wgpu::Device`, using an offscreen texture, importing shared GPU resources, or another supported route.
- How resize, surface configuration, frame submission, synchronization, device loss, and window close are handled.
- How mouse and keyboard events reach the viewport.
- The state of Linux/Vulkan support on Arch first, and what will be required for Windows/macOS later.
- Whether there is a maintained working example of GPUI + wgpu. Treat experimental examples as references, not guaranteed drop-in libraries.

Do not build the whole app around an unproven GPU integration. First produce a very small standalone proof of concept that opens a GPUI window and renders a cube through the actual intended integration path.

### 4.3 HFW's native Rust API

Inspect the current HFW workspace and determine the real public APIs and crate dependencies required for:

- Loading an STL/3MF model and obtaining geometry for preview.
- Representing an object's placement and the plate it belongs to.
- Adding, removing, enabling, moving, rotating and scaling objects.
- Accessing printer/process/filament settings and resolving a profile.
- Slicing one object or a whole plate.
- Receiving planned toolpaths and their per-segment/per-vertex widths and feature classifications.
- Generating and independently verifying G-code.
- Progress, cancellation, and background execution.

Prefer the highest-level supported Rust API. Do not make NextLayer-Rust reimplement lower-level geometry or toolpath algorithms that already belong to HFW.

If there is not yet a convenient public Rust API for a required operation, document exactly what is missing and propose the smallest safe HFW API addition. Do not make a large engine refactor as a shortcut.

---

## 5. Target architecture and ownership rules

Use a Cargo workspace in this new repository. The exact crate layout may be adjusted after inspection, but keep responsibilities clearly separated.

Suggested starting structure:

```text
NextLayer-rust/
├── Cargo.toml                     # Cargo workspace root
├── Cargo.lock
├── README.md
├── apps/
│   └── nextlayer-desktop/
│       ├── Cargo.toml
│       └── src/
│           ├── main.rs
│           ├── app.rs
│           ├── workspace.rs
│           └── panels/
├── crates/
│   ├── nextlayer-core/            # app/document state, commands, selection, undo
│   ├── nextlayer-hfw/             # thin, safe adapter to HFW Rust APIs
│   ├── nextlayer-viewport/        # camera and viewport interactions
│   ├── nextlayer-render/          # wgpu rendering and shaders
│   └── nextlayer-project/         # application project serialization/import/export
├── assets/
└── docs/
    ├── ARCHITECTURE.md
    ├── LEARNING-GUIDE.md
    ├── DECISIONS.md
    └── DEVELOPMENT.md
```

Do not create every crate immediately if it would produce empty scaffolding. Start with the minimum compiling workspace and split components when the responsibility is real.

### 5.1 Ownership: one source of truth

This is a critical architectural rule.

- HFW should own slicing-domain concepts and algorithms: mesh/plate structures where appropriate, slicing settings it defines, planned paths, and G-code generation.
- NextLayer-Rust should own application/workspace state: open windows, active panel, selected item, UI preferences, viewport camera, transient tool interaction, and application-level commands.
- Determine whether HFW's `hfw-plate` types can be the canonical plate/object representation for the application. Do not create a competing second plate model without a documented reason.
- If a small application document layer is necessary, it must have a clear ownership boundary and a lossless/validated mapping to HFW. There must never be one transform for display and a different transform for slicing.
- The renderer must not own the authoritative model, object placement, or project state. It receives render data/snapshots from application state and draws them.
- A user's drag preview may be transient, but when the operation is committed the same transform must become the one HFW receives for slicing.
- Keep camera state separate from model transforms. Orbiting the camera must never move the model on the plate.
- Use stable IDs for objects, volumes, plates and selection. Do not use array positions as long-term identity.

### 5.2 Suggested dependency direction

```text
nextlayer-desktop (GPUI app)
       |
       +----> nextlayer-core
       |          |
       |          +----> nextlayer-hfw ----> HFW Rust crates
       |          |
       |          +----> nextlayer-project
       |
       +----> nextlayer-viewport ----> nextlayer-core interfaces
       |
       +----> nextlayer-render   ----> scene/render data
```

Keep the renderer and viewport controller independent of GPUI-specific widgets as much as practical. Keep HFW independent of GPUI and wgpu. HFW must remain usable without a GUI.

### 5.3 Proposed component responsibilities

**`nextlayer-core`**

- Application document/workspace abstractions where they are not already owned by HFW.
- Stable IDs, commands, selection and undo/redo.
- Validated object operations and application events.
- No GPUI widgets and no GPU rendering code.

**`nextlayer-hfw`**

- A thin adapter around the native HFW Rust API.
- Converts application-level requests only where necessary.
- Exposes clear, typed errors and progress/cancellation interfaces.
- Must not call `hfw-capi`, load `libhfw_capi`, declare `extern "C"` HFW functions, or copy FFI pointer wrappers from the old application.

**`nextlayer-viewport`**

- Camera state and orbit/pan/zoom behaviour.
- Screen-to-world rays and object picking.
- Translation/rotation/scale gizmo interaction.
- Snapping, drag preview, and committed edit commands.
- Keyboard shortcuts and viewport navigation semantics.

**`nextlayer-render`**

- wgpu device/render pipeline integration as selected by the GPUI proof of concept.
- Mesh buffers, normals, lighting, build plate, grid, axes, selection outline and overlays.
- Toolpath rendering using the actual extrusion width and height data where available.
- Layer visibility and feature colouring.
- Efficient buffer updates and large toolpath handling.

**`nextlayer-project`**

- Application project file persistence and compatibility rules.
- Import/export integration, preferably reusing HFW's supported project/model operations where appropriate.
- Validation, versioning, and safe failure messages.

**`nextlayer-desktop`**

- GPUI application entry point, workspace layout, menus, panels, settings UI and status/progress presentation.
- Connects user input to core commands and rendering updates.
- Does not contain slicing algorithms.

---

## 6. 3D viewport and interaction requirements

The viewport is a major part of a slicer. Treat it as a first-class subsystem, not a decorative preview.

### 6.1 First rendering target

Start with:

- A correctly sized build plate.
- A visible grid and world axes.
- A lit 3D cube with correct depth and perspective.
- A stable camera that continues working during window resize.
- No flicker, stale frame, GPU validation error, or unbounded resource growth during basic use.

Then replace the test cube with a real imported mesh.

### 6.2 Camera interaction target

Implement and document a consistent initial interaction scheme:

- Middle mouse drag: orbit camera.
- Shift + middle mouse drag: pan camera.
- Mouse wheel: zoom.
- Double-click an object: focus camera on it.
- `F`: frame/focus selected object or all objects.
- View presets: top, bottom, front, back, left, right, isometric.
- Perspective/orthographic toggle.

These are initial defaults, not immutable. Avoid conflicting GPUI shortcuts and make them configurable later.

### 6.3 Selection and transforms

Initial interaction goals:

- Left click an object: select it.
- Left click empty space: clear selection.
- Show selected-object highlighting and a transform gizmo.
- Drag axis handle: move along that axis.
- Drag plane handle: move on that plane.
- Provide numeric position/rotation/scale fields in the UI.
- Support sensible snapping increments, with a modifier key or setting to disable snapping.
- Support delete, duplicate, undo and redo.

Picking may begin with a CPU ray cast against a mesh BVH or another well-tested approach. Do not start with a complicated GPU ID-picking system unless measurements show it is needed.

For a transform drag:

1. Begin a transient interaction and remember the original transform.
2. Calculate preview transforms as the pointer moves.
3. Update the renderer from the preview state.
4. On release, validate and commit one command.
5. Record one undo step for the whole drag, not one per mouse movement.
6. On cancel/Escape, restore the original transform.

This avoids a 500-step undo history from one drag.

### 6.4 Rendering toolpaths

Do not render extrusion as only thin lines if the actual width data is available. HFW tracks variable path widths; the preview should use the geometry and width measurements HFW produces.

The eventual preview should support:

- Individual layer display and layer-range selection.
- Extrusion feature types such as outer wall, inner wall, infill, solid infill, support, support interface, skirt/brim and travel.
- Per-feature colours.
- Extrusion width/height representation.
- Travel moves shown distinctly from extrusion.
- Layer statistics and relevant print estimates.
- Large jobs without blocking the interface.

Start with a small real HFW toolpath result, not fabricated placeholder toolpaths, for the integration milestone.

---

## 7. Threading, responsiveness and correctness

Slicing can take enough time that the UI must remain responsive.

- Never run a long slice synchronously on the GPUI UI thread.
- Use a background task/thread with safe communication back to the UI.
- Expose progress, current stage, failure details, and cancellation where HFW supports them.
- Do not mutate the same document concurrently without a defined ownership/locking/message model.
- A slice should operate on a stable document snapshot or another well-defined consistent state.
- If the document changes during slicing, mark the result stale or cancel/restart according to an explicit policy. Never silently show a result for a different model/settings state.
- Capture the exact settings used for a slice so the result can be reproduced and diagnosed.
- Preserve HFW's independent G-code verification. A successful return from a writer is not sufficient evidence that the output is valid.

---

## 8. Development stages and acceptance gates

Build in the order below. Each stage must compile, run, and have a short test/verification note before moving on. Do not generate a huge one-shot implementation.

### Stage 0 — Repository and architecture audit

**Do:**

- Inspect the new repository's current files, branch, remotes, status and existing instructions (`AGENTS.md`, `README.md`, etc.).
- Locate the local existing NextLayer and HFW checkouts.
- Read the current NextLayer architecture documents and the relevant old integration code.
- Read HFW's current workspace manifest, design docs, engine/plate public APIs, and C API only to understand the old bridge.
- Verify GPUI-CE, GPUI Kit, and wgpu APIs and versions against current primary sources.
- Write `docs/ARCHITECTURE.md`, `docs/DECISIONS.md`, and a clear first milestone plan.

**Gate:** Owner receives an accurate map of the current architecture, real dependency choices, unresolved risks, and a proposed first vertical slice. No existing project is changed.

### Stage 1 — Minimal GPUI-CE desktop application

**Do:**

- Create the smallest standalone Rust GPUI-CE executable that opens and closes cleanly on the owner's Arch Linux machine.
- Use the actual current package versions and record them in Cargo files and documentation.
- Show a simple application shell with a title/header and a few placeholder panel regions.
- Do not add HFW or the 3D renderer yet unless needed by the framework's verified starter example.

**Gate:** `cargo check` and `cargo run` work from the new repository. The application opens, resizes, and closes. No Qt/QML/C++/cxx/cxx-qt dependency is introduced by our app.

### Stage 2 — GPUI + wgpu proof of concept

**Do:**

- Add the smallest real wgpu rendering surface using the supported GPUI-CE integration method discovered in Stage 0.
- Render a coloured test cube, build plate, grid and axes.
- Handle viewport resize and camera movement without corrupting the GPUI interface.
- Document the GPU device/queue/surface/resource ownership and the supported platform path.

**Gate:** A live 3D cube renders inside the GPUI window on Arch Linux through the chosen supported integration. This is the key framework feasibility checkpoint. If it fails, provide the exact blocker and evidence; do not fake the viewport using a screenshot or silently swap GUI frameworks.

### Stage 3 — Camera and interaction foundation

**Do:**

- Implement orbit, pan, zoom, focus, presets and projection mode.
- Keep camera code in `nextlayer-viewport`, not mixed into GPUI view declarations.
- Add tests for coordinate conversion and camera math where practical.

**Gate:** Camera controls work smoothly and predictably; resize does not break the camera.

### Stage 4 — Real model loading and selection

**Do:**

- Load an actual STL using HFW's Rust mesh facilities or another justified Rust parser if HFW's public loading interface is unsuitable for preview.
- Render the actual mesh, show bounds, and support picking/selection.
- Implement a basic translate gizmo and numeric transform entry.
- Ensure the document transform is the one later passed into HFW.

**Gate:** Import a real STL, view it, select it, move it, rotate it, scale it, and verify the saved/application transform matches what is displayed.

### Stage 5 — Direct native Rust HFW integration

**Do:**

- Add a local Cargo path dependency to the HFW repository's appropriate public crate(s) during development.
- Build a minimal adapter in `nextlayer-hfw` around HFW's actual Rust API.
- Send a real model/plate and a supported printer configuration into HFW.
- Generate G-code and confirm HFW's verifier accepts it.
- Compare key result values with a direct HFW CLI run using the same model/profile/settings.

**Gate:** NextLayer-Rust slices through native HFW Rust calls. No use of `hfw-capi`, `hfw.h`, `extern "C"`, subprocess scraping, or a duplicate slicer implementation. CLI comparison and HFW verification pass.

### Stage 6 — Real toolpath preview

**Do:**

- Obtain planned path/width/feature data from HFW through an appropriate native API.
- Render actual toolpaths with per-feature colour and layer selection.
- Add basic layer slider, visible layer range, and print statistics.

**Gate:** Preview corresponds to the exact HFW slice result and does not invent or approximate extrusion widths when HFW provides them.

### Stage 7 — Core slicer workflow

**Do:**

Implement the application workflow in a sensible order, reusing existing NextLayer behaviour as a reference:

1. Multiple objects and plates.
2. Transform, duplicate, remove, arrange, and bed-boundary checks.
3. Printer, process and filament selection.
4. Settings editing with clear applied/partial/missing capability handling from HFW's settings surface.
5. Project save/open and recovery/error handling.
6. Background slicing, progress, cancellation, and stale-result handling.
7. G-code export and print-host integration only after the core workflow is dependable.

**Gate:** A user can load a model, configure a supported printer/profile, position models, slice, inspect layers/toolpaths, save the project, reopen it, and export verified G-code.

### Stage 8 — Replacement readiness

**Do:**

- Build a feature-by-feature comparison against the existing NextLayer application.
- Compare generated results against HFW CLI baselines and the current application's known test cases.
- Run regression tests, malformed-input tests, project round-trip tests, and long-session UI/viewport checks.
- Test performance on models of increasing triangle count and toolpath size.
- Add Windows/macOS build work after Linux/Arch is proven.

**Gate:** Do not recommend retiring the existing QML application until the replacement passes agreed feature, correctness, stability, performance and packaging checks. Keep both applications available until the owner explicitly approves the switch.

---

## 9. How the application should behave from a user's perspective

The end goal remains a full 3D printer slicer. Use the existing NextLayer project as a product/behaviour reference, not as a framework or code dependency.

The long-term application should include:

- Multi-object, multi-plate project workspace.
- 3D build plate and accurate model viewport.
- Model import and supported mesh/project formats.
- Selection, transforms, arrange, duplicate and delete.
- Printer, process and filament presets.
- Clear slicing settings and capability indicators.
- Slice job progress, cancellation and understandable errors.
- Layer and toolpath preview based on HFW output.
- G-code export and independent verification.
- Project save/open and robust recovery from invalid files.
- Printer-host connectivity where already supported and appropriate.

Do not try to implement every feature at once. Keep a feature inventory and mark each feature as `implemented`, `in progress`, `not started`, `blocked`, or `intentionally excluded` with evidence.

---

## 10. Licensing, attribution and dependency hygiene

- Read the current license files of NextLayer, HFW, GPUI-CE, GPUI Kit, wgpu, and every added dependency.
- HFW currently declares MIT OR Apache-2.0 in its workspace metadata; verify the checked-out license files before making distribution decisions.
- Existing NextLayer has its own license and dependencies. Do not assume that the new repository inherits the old project's license automatically.
- Do not copy source from Zed, GPUI, GPUI Kit, Qt, PrusaSlicer, OrcaSlicer, or another slicer unless the exact source/license and permission are understood and recorded. Prefer consuming normal dependencies rather than copying code.
- Keep dependency versions deliberate and reproducible. Commit `Cargo.lock` for the application if appropriate for the binary workspace.
- Avoid adding dependencies just because they are convenient. Explain why each significant dependency is needed.
- Do not claim that a library is independent of Zed if its code lineage is derived from GPUI developed in Zed. State the difference accurately.

---

## 11. Quality standards

- Prefer safe Rust. `unsafe` requires a specific technical reason, a small isolated boundary, comments explaining the invariants, and tests. Do not introduce unsafe code merely to avoid designing a clean API.
- Use clear module and type names. Prefer Rust naming conventions (`snake_case` modules and functions, `UpperCamelCase` types) in the new code.
- Use typed errors with context. Avoid panics for normal user-facing failures.
- Format with `cargo fmt` and run Clippy/tests for affected crates.
- Add unit tests for geometry transforms, camera math, coordinate conversions, selection, commands, serialization and data mapping.
- Add integration tests for HFW calls and project round trips.
- Preserve deterministic behaviour where appropriate.
- Avoid blocking the interface with file I/O, model processing or slicing.
- Do not accept a build-only success as proof that the software works. Run the program and exercise the feature.
- Do not fabricate successful test output. Report exact commands and actual results.

---

## 12. Teach the owner while building

The owner is deliberately learning the engineering behind these projects. Every milestone report must include:

1. **What the goal was** — in ordinary language.
2. **What changed** — list the important files and explain each one's job.
3. **How the pieces connect** — describe the data flow, preferably with a small diagram.
4. **Why this design was chosen** — explain the trade-offs and alternatives.
5. **How to run it** — exact commands for fish on Arch Linux, starting from the repository root.
6. **How to test it manually** — what the owner should see or do and what success looks like.
7. **What is not finished** — explicit limitations and next risks.
8. **New terms** — explain unfamiliar concepts such as a crate, trait, async task, GPU device, render pipeline, FFI, or document model when they first become relevant.

Create and maintain:

- `docs/ARCHITECTURE.md` — current architecture and data-flow diagrams.
- `docs/LEARNING-GUIDE.md` — beginner-friendly explanation of the codebase, vocabulary, and how a user action flows through it.
- `docs/DECISIONS.md` — significant decisions, evidence, alternatives and consequences.
- `docs/DEVELOPMENT.md` — prerequisites, build, run, test, debug and common troubleshooting commands on Arch Linux/fish.

Keep these documents accurate as architecture changes. Do not allow them to become aspirational descriptions that disagree with the code.

Do not dump thousands of lines of code on the owner without explaining how they fit together. Work in small vertical slices and make the program visibly work at each stage.

---

## 13. First task: do this now

Start work in this order:

1. Confirm the current directory is the **NextLayer-Rust** repository. Inspect `pwd`, `git status --short --branch`, remotes, root files, and any `AGENTS.md` instructions.
2. Locate the existing NextLayer and HFW working trees. Read-only inspection first. Check their Git status before relying on local changes.
3. Inspect the actual HFW Rust API and the old NextLayer/HFW bridge. Identify the minimal native Rust API NextLayer-Rust can depend on.
4. Verify current GPUI-CE, GPUI Kit and wgpu versions, licenses, Linux build prerequisites and custom-rendering integration from primary sources.
5. Write the initial architecture and learning documents. Clearly separate verified facts from decisions that still need testing.
6. Implement **Stage 1 only**: a minimal standalone GPUI-CE window that builds and runs on the owner's Arch Linux machine.
7. If Stage 1 succeeds, proceed to **Stage 2** only after documenting the exact wgpu/GPUI integration approach. The cube viewport is the first major go/no-go checkpoint.

Do not stop after writing a plan. Complete Stage 1 if the real repository and environment make that possible. If a necessary dependency/API is unavailable, show the exact error and explain the next decision rather than inventing an API.

### Expected first report

Return:

- Confirmed repository paths and Git status (do not expose secrets or tokens).
- Summary of the current HFW native Rust APIs available for the app.
- GPUI-CE / GPUI Kit / wgpu versions and compatibility evidence.
- Exact architecture chosen for the first prototype and unresolved risks.
- Files created/changed.
- Exact commands executed and their real output/results.
- What the owner should run and look for next.

**Primary principle:** build a small, real, maintainable Rust slicer foundation that the owner can understand. Do not trade correctness or long-term architecture for the appearance of rapid progress.
