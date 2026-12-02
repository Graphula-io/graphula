# M5 Design — Exact 2D Joint Parameter Tuning, Heatmap Visualization, and Throughput Benchmarks

> Status: Proposed / In Progress, 2026-12-01. Covers Milestone M5 (`M5.1` + `M5.2`) in [docs/PHASES.md](../PHASES.md).

## 1. Motivation

Milestone `M4` introduced exact continuous 1D parameter and feature-weight tuning (`tune_1d`), showing on `fixtures/brand-impersonation.json` that sweeping a single alert threshold (`impersonation_threshold`) hits a Pareto wall (`Recall = 7/8` at `FPR = 0`), whereas sweeping a feature weight (`visual_weight`) breaks through that wall (`F1 = 1`). In practice, however, rule authors tune **thresholds and feature weights jointly** (for example, `impersonation_threshold × visual_weight`). Two-dimensional grid search suffers from three flaws:

1. **Grid resolution misses narrow optimal polytopes:** A finite lattice can step over an exact optimal polygon or misestimate its boundary margin.
2. **No exact plateau coverage:** Grid sampling only estimates what fraction of the parameter plane achieves peak performance, whereas an exact convex-polygon arrangement proves the exact rational `optimal_area_fraction`.
3. **Production latency visibility:** As Graphula moves into high-volume policy batch auditing, calibration, and 2D tuning workloads, teams need deterministic `--release` throughput benchmarks (`hack/bench.sh`) and a direct exact scalar evaluator that avoids 1D piecewise-affine allocation overhead during point evaluation.

## 2. Exact Algorithms

### 2.1 Direct Exact Scalar Point Evaluation (`eval_point` fast path)
When `eval_point(graph, state, None, outputs)` is called without an axis sweep window, every expression evaluates to a single exact `CellVal<ScalarValue>` over `Rational` (`i128`) without constructing `Pwa<T>` segment vectors, split-point sets, or interval coalescence passes. Every operator (`add`, `sub`, `scale`, `mul`, `min`, `max`, `clamp`, `when`, `first_match`, `brackets`, `linear_phaseout`, `tag_if`, `set_union`, `set_diff`, `and`/`or`/`not`) preserves exact 3-valued outcome precedence (`OutsideScope > Unresolved > Determined`) and branch/citation provenance bit-for-bit identically to `discretize_1d`.

### 2.2 Exact 2D Joint Parameter Tuning (`tune_2d`)
> Steps 3 and 4 below describe `v0.1.0`. Since M7.2, `tune_2d` builds the cells by the sweep of [m7-arrangement-dual-graph-tuning.md](m7-arrangement-dual-graph-tuning.md) §6 and counts them from the class each record has in its own regimes. The construction of step 3 is kept in `tune_2d_by_walk` and the loop of step 4 in `tune_2d_by_evaluation`, for the test that compares the three.

Given `graph`, distinct bounded numeric parameters `axis_x ∈ [x_lo, x_hi]` and `axis_y ∈ [y_lo, y_hi]`, labeled corpus `records`, categorical `output` (`Sym` or `Set`), `positive_label`, `objective` (`f1` | `cost` | `recall` | `precision` | `accuracy`), non-negative `fp_cost` / `fn_cost`, exact `TuneConstraints` (`max_fpr`, `min_precision`, `min_recall`), and a fail-closed polygon cap `max_cells`:

1. **Per-record exact 2D discretization:** For each labeled record `r_i` with an expected verdict for `output`, remove `axis_x` and `axis_y` from `r_i.state.params` and run `discretize_2d(graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, &sweep_state, &[output], max_cells)`. Map each resulting convex regime to its binary prediction class `PredClass ∈ { Positive, Negative, Unresolved, OutsideScope }`.
2. **Separating hyperplane extraction and canonicalization:** For every shared positive-length adjacency edge `(e1, e2)` between two regimes with **distinct** `PredClass` values, compute the exact supporting line `a*x + b*y + c = 0` (`a = -(e2.y - e1.y)`, `b = e2.x - e1.x`, `c = (e2.y - e1.y)*e1.x - (e2.x - e1.x)*e1.y`). Canonicalize by dividing `(a, b, c)` by the first non-zero coefficient of `(a, b)` into a unique rational triple `(an, bn, cn) ∈ Q^3`, skip any line coincident with the outer box boundary, and deduplicate in a deterministic `BTreeSet`.
   - **Correctness invariant:** Every open convex cell `C_k` of the arrangement formed by `[x_lo, x_hi] × [y_lo, y_hi]` and the extracted separating lines cannot be crossed by any `PredClass`-flipping edge of any record. Hence the entire corpus confusion tuple `(TP, FP, TN, FN, unresolved, outside_scope)` is mathematically constant across the open interior of `C_k`.
3. **Exact convex polygon arrangement construction:** Start with `cells = [Polygon::rect(x_lo, x_hi, y_lo, y_hi)]`. For each canonical separating line, optionally clear denominators to primitive `i128` integers `(A, B, C)` when LCM fits in `i128` (reducing intermediate denominator growth), then iteratively split every polygon using the exact rational Sutherland-Hodgman half-space splitter `Polygon::split_halfspaces`, discarding zero-area degenerate pieces and failing closed immediately with `CoreError::CellLimitExceeded(max_cells)` if `cells.len() > max_cells`.
4. **Exact interior witness evaluation:** Sort positive-area polygons deterministically by centroid `(w.x, w.y)`. For each convex polygon `C_k`, its exact rational vertex centroid `w_k = C_k.centroid()` lies strictly in the interior of `C_k`. Evaluate all labeled records at `(axis_x = w_k.x, axis_y = w_k.y)` using exact `eval_point` to compute `(tp, fp, tn, fn_count, unresolved, outside_scope)`, exact rational `precision`, `recall`, `fpr`, `fnr`, `accuracy`, `f1`, `weighted_cost`, exact `area`, `area_fraction = area / total_area`, and constraint feasibility.
   - **Area conservation invariant:** Every split partitions a convex polygon into disjoint positive-area halves summing to the parent area, so `sum(C_k.area) == (x_hi - x_lo) * (y_hi - y_lo)`.
5. **Global optimum, optimal plateau fraction, and exact Pareto frontier:**
   - Select `best: Option<TuneCell2D>` optimizing `objective` over feasible cells with deterministic tie-breaking: `(area desc, fp asc, tp desc, witness asc)`.
   - Compute `optimal_area_fraction: Rational` as the exact sum of `area` across **all** feasible cells achieving the exact same optimal objective value as `best`, divided by `total_area`.
   - Extract the exact non-dominated `(FPR, Recall)` `pareto_frontier: Vec<TuneCell2D>`, keeping the largest-area polygon for each distinct `(fpr, recall)` operating point, sorted by `(fpr asc, recall desc, witness asc)`.

### 2.3 Zero-CDN 2D Polygon Heatmap HTML (`render_tune_2d_html`)
`render_tune_2d_html(&TuneReport2D)` generates a self-contained, zero-CDN interactive HTML+SVG visualization:
- Exact rational SVG coordinate projection (`Rational::to_fixed_decimal(2)`, zero floating-point types in Rust).
- Semantic F1/feasibility polygon coloring: emerald (`#10b981`, `F1 >= 95%`), teal (`#06b6d4`, `>= 85%`), amber (`#f59e0b`, `>= 70%`), orange (`#f97316`, `>= 50%`), slate (`#475569`, `< 50%` or `n/a`), and muted crimson (`#7f1d1d`) for infeasible cells.
- Bold gold outline (`#facc15`) and centroid crosshair on `best`, with dashed gold borders on co-optimal plateau polygons.
- Synchronized hover/click polygon inspector and sorted polygon table displaying exact area %, exact centroid witness `(x, y)`, confusion counts, and exact rational metrics, plus the `(FPR, Recall)` Pareto frontier.

## 3. CLI, FFI, Python SDK, and Benchmarks

- **CLI (`graphula tune2d`):** Supports `--input <file.jsonl|->`, `--param-x`/`--min-x`/`--max-x`, `--param-y`/`--min-y`/`--max-y`, `--max-cells`, `--output`, `--positive`, `--objective`, `--fp-cost`, `--fn-cost`, `--max-fpr`, `--min-precision`, `--min-recall`, `--html <out.html>`, and `--json`. Exits `0` if a feasible polygon exists and `2` if infeasible.
- **FFI & Python parity:** Exposes `graphula_tune2d_json` in C ABI (`include/graphula.h`), `graphula_wasm_tune2d` in `wasm32`, `mode: "tune2d"` in `graphula_export_html_json`, and `GraphulaFFI.tune2d(...)` in `bindings/python/graphula.py` (with fail-closed Python `float` rejection).
- **Deterministic Release Throughput Benchmark (`hack/bench.sh`):** Builds `--release` CLI and `libgraphula_ffi`, synthesizes deterministic JSONL workloads in a temporary directory, and reports real wall-clock latency and rows/sec across:
  1. `graphula batch` on 10,000 web-categorization records
  2. `graphula calibrate` on 2,000 labeled brand-impersonation records
  3. `graphula tune` on 200 labeled brand-impersonation records
  4. `graphula tune2d` on `fixtures/brand-impersonation-labeled.jsonl` (`impersonation_threshold × visual_weight`)
  5. Python `ctypes` `ffi.batch` on 10,000 records
