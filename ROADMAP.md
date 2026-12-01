# Graphula roadmap

> This roadmap groups scope by release line and separates implemented, verified behavior from planned work. Authoritative phase status and acceptance evidence live in [docs/PHASES.md](docs/PHASES.md).

Graphula is a standalone discretization modality for formulaic graph adaptation: it partitions continuous and categorical circumstance spaces into exact discrete regimes and adapts the formula graph per regime.

## v0.1 — Exact 1D Discretization & First Tax/Finance Pack (M0 — verified locally on `main`, pre-release)

No tagged release yet. Implemented and verified locally on `main` via `sh hack/ci.sh`:

- **Language-neutral IR (`spec/graphula-v1.md` + `graphula-ir`):** exact `i128` rational arithmetic, typed ordered parameters and discrete circumstances, DAG validation, piecewise operators (`when`, `min`, `max`, `clamp`, `brackets`, `linear_phaseout`), rule provenance citations, and 3-valued epistemic/scope `Outcome` (`determined`, `unresolved`, `outsideScope`).
- **1D Structural Exact Discretization & Graph Adaptation (`graphula-core`):** exact piecewise-affine partitioning (`Pwa`) with open/closed interval semantics, dead-branch pruning, cell-local affine collapse (`slope * x + intercept`), exact marginal slopes, boundary classification (kink vs. cliff with exact jump magnitudes), and cross-stratum scenario diffing.
- **CLI & Synthetic Tax/Finance Fixtures (`graphula-cli`, `fixtures/`):** `validate`, `eval`, `atlas`, `cliffs`, `diff`, `version` with human tables and `--json`; proven on `fixtures/craneq-parity.json` (aligned with `craneq-io/engine`'s § 1015 dual-basis gift and § 63 standard deduction rules) and `fixtures/us-tax-2024.json` (2024 federal salary/tax scenario model).

## v0.2 — Typed Derived Rules, Exact 2D Polytopes & Adaptive Oracle Bridge (M1 — verified locally on `main`, pre-release)

Implemented and verified locally on `main` via `sh hack/ci.sh`:

- **Typed node outputs & derived rule operators (`graphula-ir`, `graphula-core`):** static type discipline for `Num`, `Sym`, and `Set` nodes; `sym`, `tags`, `tag_if`, `set_union`, `set_diff`, `first_match` priority chains with cone-of-influence pruning, `sym_eq`/`sym_in`/`has_tag` predicates, and `label_flip` boundary reporting.
- **Exact 2D convex-polygon discretization (`graphula atlas2d`):** Sutherland-Hodgman rational half-space splitting over `[x_min, x_max] × [y_min, y_max]`, exact area conservation, centroid witnesses, and shared-edge regime adjacency graphs.
- **Decoupled oracle modality (`spec/graphula-witness-v1.md`, `graphula verify`, `graphula probe`):** batch JSONL differential verification (enforcing strict `unit` parity on requests and responses) and black-box adaptive bisection, proven against a synthetic CraneQ reference oracle stub (awaiting a public `graphula.witness/v1` CLI entrypoint in `craneq-io/engine`).
- **Dual reference domain packs:** upgraded `fixtures/us-tax-2024.json` (adding derived `roth_eligibility_tier` and `required_forms`) alongside clean-room `fixtures/derived-categorization.json` proving zero domain coupling in core crates.

## v0.3 — Lever Optimization, Temporal Transitions & FFI/HTML Explorer (M2 — verified locally on `main`, pre-release)

Implemented and verified locally on `main` via `sh hack/ci.sh`:

- **Exact 1D & 2D constrained lever optimization (`optimize`, `optimize2d`):** solves non-convex disconnected tax cliffs and 2D convex-polygon optima across numeric, symbolic, and tag constraints.
- **Exact minimal-perturbation counterfactuals (`flip`, `flip2d`):** 1D exact boundary distance and 2D weighted-L1 counterfactual perturbation via 4-quadrant affine polygon splitting.
- **Multi-period & policy transitions (`transition`):** common-refinement exact delta curves, max-divergence witnesses, and exact rational label-flip fractions across two graph versions.
- **Zero-dependency C/Python/WASM bindings & HTML explorer (`crates/graphula-ffi`, `bindings/python/graphula.py`, `export-html`):** C ABI + stdlib Python `ctypes` + `wasm32` linear-memory exports + zero-CDN static HTML+SVG explorers.

## v0.4 — Multi-Signal Sensitivity, Batch Policy Auditing & Formulaic Web Categorization (M3 — verified locally on `main`, pre-release)

Implemented and verified locally on `main` via `sh hack/ci.sh`:

- **Multi-axis sensitivity radar (`rank-axes`):** sweeps all declared bounded numeric axes around a state, ranks normalized flip margins and local slopes, and identifies cone-of-influence pruned zero-influence axes.
- **Deterministic JSONL batch evaluator & drift comparator (`batch [--compare]`):** evaluates JSONL corpora in one pass (rejecting floats fail-closed) and computes exact v1→v2 category migration matrices and max numeric drift.
- **Actionable discrete counterfactuals & visual exports:** `--step <val>` verified attained counterfactual snapping, human decimal+exact CLI formatting, true 1D piecewise-linear SVG curves with cliff jump markers, and 2D counterfactual flip arrows.
- **Clean-room 8-signal web categorization pack:** `fixtures/web-categorization.json`, `fixtures/web-categorization-v2.json`, `fixtures/web-categorization-sample.jsonl`, and `docs/user/web-categorization.md`.

## v0.5 — Exact Corpus Calibration, Continuous 1D Tuning, Plain-English Explainability & Python SDK (M4 — verified locally on `main`, pre-release)

Implemented and verified locally on `main` via `sh hack/ci.sh`:

- **Ground-truth calibration & error forensics (`calibrate`):** exact rational confusion matrices, precision/recall/FPR/F1, active-branch FP/FN blame attribution, near-miss vs. override-locked error margin classification, and `--compare` fixed/regressed record diffs.
- **Exact continuous 1D parameter & weight tuning (`tune [--html]`):** zero-grid event-line sweep over any continuous threshold or feature weight producing exact constant-confusion intervals, safety-width optimal midpoint witnesses, boundary flip record IDs, exact `(FPR, Recall)` Pareto frontiers, and zero-CDN interactive SVG step-curve HTML charts.
- **Plain-English decision cards (`explain`):** human-readable stability verdicts (`LOCKED BY POLICY OVERRIDE`, `BORDERLINE`, `MODERATE MARGIN`, `STABLE`), closest tipping-point narratives, active rule descriptions/citations, and optional `--target` + `--step` recommendations.
- **Full C/WASM FFI parity & Python `GraphBuilder` DSL (`crates/graphula-ffi`, `bindings/python/graphula.py`):** 13 C/WASM endpoints (`atlas2d`, `transition`, `batch`, `explain`, `calibrate`, `tune`, `export_html` added) plus a zero-dependency Python `GraphBuilder` DSL rejecting raw floats fail-closed, proven on the clean-room `fixtures/brand-impersonation*.json` pack.

## v0.6 — Exact 2D Joint Tuning & Release Throughput Benchmarks (M5 — verified locally on `main`, pre-release)

Implemented and verified locally on `main` via `sh hack/ci.sh` and `sh hack/bench.sh`:

- **Exact 2D joint parameter tuning (`tune2d [--html]`):** overlays canonical separating half-spaces across a labeled corpus via exact Sutherland-Hodgman polygon splitting, conserving exact total area, selecting the largest-area optimal safe polygon with interior centroid witness, computing exact optimal plateau area fractions and `(FPR, Recall)` Pareto frontiers, and exporting zero-CDN interactive 2D SVG polygon heatmaps across CLI, C/WASM FFI (`graphula_tune2d_json`), and Python (`ffi.tune2d`).
- **Hot-loop performance & deterministic release benchmark (`PointCtx`, linear-time JSON parser, `hack/bench.sh`):** direct exact scalar evaluation in `eval_point` plus linear-time JSON string parsing deliver ~49.7k rows/sec Python `ctypes` batch throughput and ~31k rows/sec calibration throughput with zero floats and zero external dependencies.
