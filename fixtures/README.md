# Test fixtures

Small, checked-in inputs so the gate does not depend on this machine's HFW
checkout.

| Path | What | Origin |
| --- | --- | --- |
| `models/cone.stl` | 20 mm cone, 106 triangles | HFW `fixtures/cone.stl` |
| `models/cube_20mm_binary.stl` | 20 mm binary STL cube, 12 triangles | HFW `fixtures/cube_20mm_binary.stl` |
| `bundle/machine/demo.json` | machine preset `Demo Klipper 220` (220 x 220 bed) | HFW `fixtures/bundle/machine/demo.json` |
| `bundle/machine/orca.json` | machine preset `Demo Orca 350` (350 x 350 bed) | HFW `fixtures/bundle/machine/orca.json` |
| `bundle/process/demo.json` | process preset `0.20mm Demo` | HFW `fixtures/bundle/process/demo.json` |
| `bundle/filament/demo.json` | filament preset `Demo PLA` | HFW `fixtures/bundle/filament/demo.json` |
| `projects/plate-overrides.3mf` | a saved plate with per-object overrides | HFW `fixtures/plate-overrides.3mf` |

The models and presets are copies of test data from HFW
(<https://github.com/CWebb89/HFW>, MIT OR Apache-2.0). They are data, not source:
no HFW code is vendored here. The copies exist because `nextlayer-hfw`'s slicing
tests really slice, and a gate that only works on a machine with a second checkout
is not a gate. When HFW's fixtures change deliberately, copy them again.
