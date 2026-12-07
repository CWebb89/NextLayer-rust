# Requests to the engine

An application need this repository cannot satisfy itself. HFW owns its own surface; adding a
field here and reading it there would fork one truth into two, so a need that belongs to the
engine is written down and asked for, never worked around.

Rules: one entry per need, `HR-<n>`, with the exact shape wanted, who calls it, and what the
application does today instead. An entry is closed by a pin bump and a line saying where it
landed — not by deletion.

## HR-1 — a display label on every setting of the settings surface  **done 2026-12-07**

Closed by HFW `c651608`. `surface::json()` version 4 carries `label` and `full_label` per
setting, extracted by `tools/external_inputs.py` from the same `def->label = L("...")` /`def->full_label`
lines the ledger already reads, so nothing is typed by hand: 313 of 385 rows carry a label and 18
carry a full_label upstream. `max_layer_height` is `"Max"`, `perimeters` is `"Perimeters"`.

`nextlayer_hfw::settings::SettingRow` parses both fields, `label()` prefers the reference's title
and falls back to the derived one, and `full_label()` is there for a tooltip or a search result.
Photographed: the Layer height section draws `First layer height`, `Layer height`, `Max`, `Min`,
and ten rows fit where eight did.

**Wanted**, on `hfw_config::surface::json()`, one field per setting:

```json
{ "name": "max_layer_height", "label": "Max", "full_label": "Max layer height", ... }
```

`full_label` is the unambiguous name; `label` is what a panel draws when the section heading
already carries the context. libslic3r publishes exactly this pair (`ConfigOptionDef::label`
and `::full_label`), which is why the reference application's rows read `Max` and `Min` under
the heading `Layer height`, and `Default`, `Perimeters`, `External perimeters` under
`Line width`.

**Who calls it**: `apps/nextlayer-desktop/src/settings_page.rs`, through
`nextlayer_hfw::settings::SettingRow` — every one of the 383 rows on the Process page.

**What happens today**: `SettingRow::label()` calls `prettify(&self.name)`, so
`max_layer_height` draws as `Max layer height`. Measured 2026-12-06 against the reference frame
(`QT_QPA_PLATFORM=eglfs build/src/next-layer-qt/next-layer-qt ../oracle/models/cube_20.stl
--smoke --shot /tmp/qt-model.png` in `~/dev/NextLayer/upstream`): Qt shows 11 rows where we show
8 in the same height, and every label is longer. The surface's own doc comment
(`crates/config/src/surface.rs`) lists the fields it carries; none is a label.

**Why it belongs here**: the label is a property of the setting, not of the panel. The dialect
table already renames reference keys onto engine keys (`dialect_table.rs`), so it is the same
table that knows the reference's own titles. A panel that guesses from the key will drift from
the reference the first time a key is renamed.
