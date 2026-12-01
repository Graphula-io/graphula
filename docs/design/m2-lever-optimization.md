# M2 Design — Per-Regime Exact Lever Optimization, Counterfactual Flips, Multi-Period Transitions, and FFI/HTML Bindings

> Status: Implemented, 2026-11-30. Covers Milestone M2 (`M2.1` + `M2.2`) in [docs/PHASES.md](../PHASES.md).

## 1. Problem & Goal

Discretizing a formula graph into exact piecewise-affine regimes (`M0`–`M1`) exposes *where* rules change. Decision-makers in both reference domains immediately ask three higher-level questions:

1. **Non-convex constrained optimization (tax & finance):** *"Given fixed income and constraints (e.g. minimum take-home cashflow or full Roth IRA eligibility), what exact 1D or 2D lever choice minimizes `total_tax` or maximizes `net_cash` across hard cliffs?"* Convex/gradient solvers get trapped on disconnected feasible regions created by tax cliffs (such as the Saver's Credit cliff); enumerating exact per-regime cells solves the global problem in closed form.
2. **Minimal-perturbation counterfactuals (derived categorization & compliance):** *"Given an entity currently classified as `review` or `block` at `(x0, y0)`, what is the exact minimum feature perturbation (L1 weighted distance) that flips `verdict` to `allow` (or drops an escalation tag)?"*
3. **Multi-period & policy transitions (statutory updates & rule-set rollouts):** *"When a tax schedule moves from 2024 to 2025 or a categorization policy moves from v1 to v2, what is the exact piecewise-affine delta curve, where do boundaries shift, and what exact fraction of the domain flips classification?"*

Finally, M2 exposes the zero-dependency Rust engine to external runtimes via a clean C ABI (`graphula-ffi` + Python `ctypes` wrapper + `wasm32` linear-memory entrypoints) and a self-contained static HTML+SVG interactive regime explorer (`graphula export-html`).

## 2. Exact Algorithms (Zero Floating Point)

### 2.1 Constrained 1D & 2D Per-Regime Optimization (`optimize_1d`, `optimize_2d`)
- **Constraint language:** Numeric affine inequalities/equalities (`node >= v`, `node <= v`, `node > v`, `node < v`, `node == v`), symbolic equality (`node == sym`), and tag membership (`node has tag`, `node lacks tag`).
- **1D exact solve:** Discretize over `objective ∪ constraint_nodes ∪ extra_outputs`. For each regime interval `I`:
  - Reject if objective is `unresolved` or `outsideScope`, or if any `Sym`/`Set` constraint fails.
  - Intersect `I` with every cell-local numeric affine constraint `m*x + b op bound` preserving exact open/closed endpoint flags.
  - An affine objective `m*x + b` on a non-empty interval `I'` attains its extremum at an endpoint (or is constant on a plateau). Record `attained = endpoint_inc` (and verify closed attainment directly via `eval_point`).
- **2D exact solve:** Discretize over `(axis_x, axis_y)` into exact rational convex polygons. For each cell `R`:
  - Filter `Sym`/`Set` and 3-valued scope constraints.
  - Clip the vertex list of `R.polygon` by each cell-local numeric half-space `ax*x + ay*y + (c - bound) >= 0` (retaining degenerate 1D segments and 0D vertices so equality and tight constraints are exact).
  - By the Fundamental Theorem of Linear Programming, the cell-local affine objective attains its extremum at a clipped vertex `v*`. Verify `v*` with `eval_point` to distinguish true closed attainment (`attained: true`) from open-boundary supremum/infimum (`attained: false`).
- **Global optimum:** Rank all feasible cells in exact `Rational` order (preferring `attained == true` on exact value ties), returning the global witness, per-regime breakdown, and infeasible-regime count.

### 2.2 Exact Minimal-Perturbation Counterfactual Flip (`flip_1d`, `flip_2d`)
- **1D:** Given `x0` and target constraints, filter & clip every regime interval `I` to feasible `I'`, then compute exact distance `d(x0, I')` (zero if `x0 ∈ I'`, else `lo - x0` or `x0 - hi`).
- **2D (Exact Weighted L1 / Manhattan Distance):** For each feasible clipped convex vertex set `P` and reference point `(x0, y0)` with positive rational weights `(wx, wy)`:
  - Partition `P` along the two lines `x = x0` and `y = y0` into up to 4 quadrant convex pieces.
  - On each quadrant, `wx*|x - x0| + wy*|y - y0|` is strictly affine (`±wx*(x - x0) ± wy*(y - y0)`), so its exact global minimum over `P` is achieved at a quadrant vertex!
  - Zero square roots, zero floating point, 100% exact rational perturbation `(Δx, Δy)` verified against `eval_point`.

### 2.3 Multi-Period / Multi-Graph Policy Transition (`transition_1d`)
- Discretize `graph_a` (period 1 / policy v1) and `graph_b` (period 2 / policy v2) over the same axis `[lo, hi]`.
- Form the exact common interval refinement over the union of sorted endpoints (preserving open/closed point intervals so point-cliff differences are never lost).
- On each joint segment, compute:
  - Exact numeric delta formula `f_B(x) - f_A(x)` (`Affine`), slope delta, and exact max-abs divergence witness across `[lo, hi]`.
  - Exact symbolic label transitions (`from -> to`) and exact rational **flip fraction** `(total flipped width) / (hi - lo)`.
  - Exact tag additions/removals (`+added`, `-removed`) and status transitions (`determined` ↔ `unresolved` ↔ `outsideScope`).

### 2.4 C ABI, Python `ctypes`, WASM Linear Memory, and Static HTML Explorer
- **`crates/graphula-ffi`:** Zero external dependencies (`crate-type = ["cdylib", "staticlib", "rlib"]`). Exposes a minimal JSON-in / JSON-out C ABI (`include/graphula.h`: `graphula_version`, `graphula_validate_json`, `graphula_eval_json`, `graphula_atlas_json`, `graphula_optimize_json`, `graphula_free_string`) plus `#[cfg(target_arch = "wasm32")]` linear-memory exports (`graphula_wasm_alloc`, `graphula_wasm_free`, `graphula_wasm_dispatch`).
- **`bindings/python/graphula.py`:** Stdlib-only `ctypes` binding loading `libgraphula_ffi.{dylib,so}` cleanly.
- **`graphula export-html`:** Zero-CDN single-file interactive HTML5 + SVG explorer for 1D atlases (with optional optimal point overlay) and 2D convex-polygon atlases.

## 3. Non-Goals & Fail-Closed Boundaries
- Non-affine objectives or constraints fail closed (`CoreError::NonAffineSweep`) rather than approximating.
- 2D polyhedral cell explosion remains bounded by `--max-cells` (`DEFAULT_MAX_CELLS_2D = 2048`).
- `wasm32-unknown-unknown` binary compilation requires the optional Rust `wasm32-unknown-unknown` target; host gates verify native `cdylib` C/Python FFI and static HTML generation directly, and verify `wasm32` compilation automatically whenever `wasm32-unknown-unknown` is installed.
