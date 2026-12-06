# 3D Visualization & Live WASM Studio

Graphula renders exact 2D polyhedral partitions and joint 2D parameter tuning arrangements in interactive 3D through two complementary zero-CDN surfaces:

1. **Standalone Zero-CDN WebGL2 HTML Exporter** ([`crates/graphula-core/src/html3d.rs`](../crates/graphula-core/src/html3d.rs)) — self-contained single `.html` artifacts emitted by CLI or FFI/WASM.
2. **Live Interactive WASM 3D Studio** ([`viz/`](../viz/index.html)) — browser application driving compiled `graphula_ffi.wasm` directly in client linear memory.

---

## 1. Standalone WebGL2 3D HTML Exporter (`html3d.rs`)

### Entrypoints

| Interface | Invocation | Modes |
|---|---|---|
| **CLI (`export-html`)** | `graphula export-html <graph.json> --axis-x ... --axis-y ... --3d [--z-output <node>] --out scene.html` | `atlas2d_3d` (with optional `--maximize`/`--minimize` optimum & `--flip-at-x`/`--flip-at-y` weighted-L1 counterfactual trajectory) |
| **CLI (`tune2d`)** | `graphula tune2d <graph.json> --input <rows.jsonl> --param-x ... --param-y ... --output ... --positive ... --html-3d scene.html` | `tune2d_3d` (joint 2D confusion-matrix optimization plateau & frontier relief) |
| **C / WASM FFI** | `graphula_export_html_json(request_json)` / `graphula_wasm_export_html` | `"mode": "atlas2d_3d"` (optional `"z_output"`) and `"mode": "tune2d_3d"` |

### Geometric & Rendering Design

- **Zero External Assets:** No CDNs, external shaders, or JS frameworks; each file embeds the exact rational geometry payload, a custom WebGL2 vertex/fragment shader pipeline with directional + ambient lighting, and orbit/pan/zoom camera controls.
- **Exact Polygon Triangulation:** Convex 2D regime polygons (`cells` / `regimes`) from `Poly2D` and `TuneCell2D` are fan-triangulated directly from exact coordinates normalized to scene space (`[-1, 1]`), extruding vertical prism walls from base floor to regime height (`--z-output` value in `atlas2d_3d`, or F1/accuracy/cost objective height in `tune2d_3d`).
- **Discontinuity & Solution Overlays:**
  - Vertical **cliff walls** highlight discontinuous jumps across shared adjacencies.
  - **Optimum beacons** mark constrained `optimize2d` witnesses or `tune2d` best-region witnesses.
  - **3D counterfactual flight arcs** trace weighted-L1 `flip2d` perturbations from the starting point `(at_x, at_y)` to the snapped target witness.
- **Interactive Controls & Security:** Live vertical exaggeration slider, wireframe & cliff-wall toggles, click/hover inspector displaying exact rational strings, and strict HTML escaping (`esc(...)`) on every string entering `innerHTML` to prevent stored XSS from untrusted graphs or record IDs.

---

## 2. Live Interactive WASM 3D Studio (`viz/`)

### Architecture

| File | Responsibility |
|---|---|
| [`viz/index.html`](../viz/index.html) & [`viz/styles.css`](../viz/styles.css) | Dark-mode WebGL2 viewport, scene switcher, live parameter sliders, inspector dock, and HTML export download button |
| [`viz/js/wasm-bridge.js`](../viz/js/wasm-bridge.js) | Loads `assets/graphula_ffi.wasm`, marshals UTF-8 strings across `graphula_wasm_alloc`/`free`, unpacks 64-bit `(ptr << 32) \| len` envelopes for `atlas2d`, `optimize2d`, `flip2d`, `tune2d`, and `export_html` |
| [`viz/js/geometry.js`](../viz/js/geometry.js) | Converts exact JSON polygons, cliff walls, counterfactual vectors, and tuning plateaus into indexed WebGL2 vertex/normal/color buffers |
| [`viz/js/engine3d.js`](../viz/js/engine3d.js) | WebGL2 renderer with smooth orbit/pan/zoom controls, lighting, grid, wireframe overlay, and ray/screen-space cell picking |
| [`viz/js/presets.js`](../viz/js/presets.js) | 3 synthetic interactive scenarios wired to `assets/fixtures/` |
| [`viz/js/app.js`](../viz/js/app.js) | Orchestrates live WASM recomputation on slider/circumstance changes and one-click `atlas2d_3d`/`tune2d_3d` HTML export |

### Built-In Presets

1. **U.S. Tax 2024 Cliff Landscape** (`us-tax-2024.json`): `salary × pretax_401k` with live `filing_status` selector, `qualifying_children` slider, `total_tax` height extrusion, and `net_cash` constrained `optimize2d` marker.
2. **Brand Impersonation Joint 2D Tuning** (`brand-impersonation.json` + `brand-impersonation-labeled.jsonl`): live `impersonation_threshold × visual_weight` M7 arrangement plateau, exact optimal region highlight, and frontier metrics.
3. **Derived Categorization Counterfactual Flip** (`derived-categorization.json`): `anomaly_score × trust_score` polytopes with interactive start coordinates `(at_x, at_y)` and weighted-L1 `flip2d` flight arc.

### Building & Serving Locally

```sh
# Prerequisites: rustup target add wasm32-unknown-unknown
sh hack/build-viz.sh
python3 -m http.server --bind 127.0.0.1 -d viz 8080
```

`hack/build-viz.sh` compiles `graphula_ffi.wasm` in release mode into `viz/assets/`, copies `fixtures/*.json*` into `viz/assets/fixtures/`, and pre-renders three standalone zero-CDN exports into `viz/exports/` (`tax-cliff-3d.html`, `tune2d-plateau-3d.html`, `categorization-flip-3d.html`).
