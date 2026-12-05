# Graphula System Architecture

Graphula is organized as a strict layered workspace following the repository binding hierarchy: **Rust core & CLI** (`crates/graphula-{ir,core,cli}`) -> **Go primary SDK** (`bindings/go/`, stdlib-only, `CGO_ENABLED=0`) -> **C/WASM ABI** (`crates/graphula-ffi`) -> **Python secondary binding** (`bindings/python/graphula.py`).

## Component Architecture

```mermaid
flowchart TD
    subgraph Spec["Specifications & Reference Verification"]
        S1["spec/graphula-v1.md"]
        S2["spec/graphula-witness-v1.md"]
        BIL["spec/bil/ (kernel.bil + vectors.bil)"]
    end

    subgraph Rust["Zero-Dependency Rust Workspace"]
        IR["crates/graphula-ir (Rational, WideSum, Outcome, DAG Validator, JSON Codec)"]
        CORE["crates/graphula-core (1D Pwa, 2D Polytopes, Dual-Graph Tune2D, Optimize/Flip, HTML2D & HTML3D)"]
        CLI["crates/graphula-cli (21 Commands, Text + Canonical JSON)"]
        FFI["crates/graphula-ffi (15 C ABI & wasm32 JSON Endpoints)"]
    end

    subgraph Bindings["Language Bindings & Interactive Viz"]
        GO["bindings/go (Primary SDK: GraphBuilder DSL, CGO_ENABLED=0, Hardened Client)"]
        PY["bindings/python/graphula.py (Secondary ctypes SDK)"]
        VIZ["viz/ (Live WebGL2 + WASM 3D Studio)"]
    end

    S1 --> IR
    S2 --> CORE
    BIL -.-> CORE
    IR --> CORE
    CORE --> CLI
    CORE --> FFI
    CLI --> GO
    FFI --> PY
    FFI --> VIZ
```

## Subsystems & Crate Responsibilities

| Subsystem | Path | Key Responsibilities |
|---|---|---|
| **IR & Exact Math** | `crates/graphula-ir/` | Checked `i128` `Rational` (`rational.rs`), exact arbitrary-size accumulator `WideSum`/`WideRational` (`wide.rs`), 3-valued `Outcome` (`outcome.rs`), typed `FormulaGraph` AST/DAG validator (`model.rs`), strict zero-dep JSON parser/serializer (`json.rs`). |
| **Exact Geometry Engine** | `crates/graphula-core/src/` | Point scalar evaluator (`engine.rs`), 1D piecewise-affine solver (`pwa.rs`), 2D Sutherland-Hodgman polygon discretizer (`poly2d.rs`, `regions2d.rs`, `sweep2d.rs`), cliff/transition/sensitivity analysis (`analysis.rs`), constrained optimization & weighted-L1 counterfactuals (`optimize.rs`), batch & calibration (`calibrate.rs`), 2D arrangement dual-graph tuning (`tune2d.rs`), external oracle bridge (`oracle.rs`), standalone 2D SVG HTML exporter (`html.rs`). |
| **CLI Binary** | `crates/graphula-cli/` | Exposes all 21 commands (`main.rs`, `m2.rs`–`m5.rs`) with human decimal+exact formatting, `--json` output, and fail-closed option bounds. |
| **Primary SDK (Go)** | `bindings/go/` | Zero-dependency Go `GraphBuilder` DSL (`builder.go`), float-free `Scalar` (`scalar.go`), typed report structs (`types.go`), and hardened CLI runner (`client.go`, `proc_unix.go`, `proc_other.go`). |
| **C / WASM ABI** | `crates/graphula-ffi/` | C ABI (`include/graphula.h`) + `wasm32-unknown-unknown` linear-memory ABI (`graphula_wasm_*`), uniform `max_cells` validation, panic-guarded JSON responses (`lib.rs`, `m4.rs`). |
| **Secondary Binding** | `bindings/python/` | Stdlib Python 3 `GraphBuilder` + `ctypes` wrapper (`graphula.py`) rejecting raw floats. |
| **Verification & Gates** | `hack/` & tests | `hack/ci.sh`, `hack/acceptance/m0.sh`–`m11.sh`, `hack/bench.sh`, `hack/soak.sh`, differential property suites (`differential_*.rs`, `condition_order.rs`, `tune2d_paths.rs`). |

## Discretization & M7 Arrangement Pipeline

1. **Parse & Validate (`graphula-ir`):** Input JSON is parsed strictly (no floats allowed for thresholds; exact integer/decimal/fraction representation) into `FormulaGraph`. Topological sorting rejects cycles, missing node references, and static `Num`/`Sym`/`Set` mismatches.
2. **Cone-of-Influence & Condition Evaluation (`engine.rs`, `pwa.rs`, `poly2d.rs`):** Discrete circumstances and constant guards prune unreachable `first_match` branches. Order-independent `and`/`or` propagation evaluates operands uniformly so condition order never alters outcomes or stability margins.
3. **Exact Partitioning:**
   - **1D (`Pwa`):** Splits `[min, max]` into disjoint open/closed/point segments covering the entire range, coalescing adjacent intervals only when both exact affine law (`slope * x + intercept`, `Sym`, or `Set`) and active branch provenance match.
   - **2D (`Atlas2D`):** Splits the rectangle `[min_x, max_x] x [min_y, max_y]` via rational Sutherland-Hodgman half-space clipping, checking convexity, area conservation, and shared-edge adjacencies.
4. **M7 Plane-Sweep & Region Merging (`tune2d.rs`, `regions2d.rs`, `sweep2d.rs`):**
   - Classifies labeled corpus records once to extract directed separating half-space lines rather than re-evaluating every record per cell.
   - Builds arrangement cells via plane sweep (holding only active sweep-line cells, scaling the default budget to `1,048,576` cells), propagates confusion counts across shared cell edges, sums areas via `WideSum`, and merges zero-diff adjacent cells into **connected constant-classification regions**.
5. **Downstream Solvers & Exporters:** Consumes exact intervals/polygons/regions to solve constrained extrema (`optimize`, `optimize2d`), weighted-L1 counterfactuals (`flip`, `flip2d`, `rank-axes`), multi-version transition diffs (`transition`, `batch --compare`), calibration forensics (`calibrate`), 1D/2D Pareto frontiers (`tune`, `tune2d`), or standalone zero-CDN 2D SVG HTML pages.

## Execution Sequence Across Interfaces

```mermaid
sequenceDiagram
    participant Caller as "User / Go SDK / Browser App"
    participant Bridge as "CLI / FFI / wasm-bridge.js"
    participant IR as "graphula-ir (Validator)"
    participant Core as "graphula-core (Discretizer)"
    participant Out as "JSON / HTML3D / Oracle"

    Caller->>Bridge: "Submit graphula/v1 + bounds + params/records"
    Bridge->>IR: "parse_json & FormulaGraph::validate"
    IR-->>Bridge: "Validated DAG or structured error"
    Bridge->>Core: "discretize_1d / discretize_2d / tune_2d / solve"
    alt Nonlinear or budget exceeded
        Core-->>Bridge: "NonAffineSweep / CellLimitExceeded / RationalError"
        Bridge-->>Caller: "Exit 1 or {ok:false, error:...}"
    else Exact solution computed
        Core->>Out: "Format JSON, text card, or html/html3d bundle"
        Out-->>Caller: "Exact rationals, regions, Pareto & 3D geometry"
    end
```

## Outcome & Discretization Lifecycle

```mermaid
stateDiagram-v2
    [*] --> ParseJSON
    ParseJSON --> SchemaError: "Invalid syntax / type / cycle / bad escape"
    ParseJSON --> ValidatedDAG: "Topological & Num/Sym/Set OK"
    ValidatedDAG --> PointEval: "eval / batch / explain"
    ValidatedDAG --> Sweep1D: "atlas / cliffs / optimize / flip / tune"
    ValidatedDAG --> Sweep2D: "atlas2d / optimize2d / flip2d / tune2d"
    Sweep1D --> Infeasible: "No solution meets constraints (exit 2)"
    Sweep2D --> NonAffineOrBudget: "Bilinear product or max_cells exceeded (exit 1)"
    Sweep2D --> ArrangementRegions: "Sweep + dual-graph count carry + region merge"
    ArrangementRegions --> Infeasible: "Constraints / FPR / Recall unmet (exit 2)"
    ArrangementRegions --> ExactArtifact: "JSON / Text / SVG / WebGL2 3D HTML (exit 0)"
    Sweep1D --> ExactArtifact: "JSON / Text / SVG HTML (exit 0)"
    PointEval --> ExactArtifact: "Determined / Unresolved / OutsideScope"
    SchemaError --> [*]
    NonAffineOrBudget --> [*]
    Infeasible --> [*]
    ExactArtifact --> [*]
```
