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

## v0.3 — Lever Optimization, Temporal Transitions & Interactive WebAssembly Explorer (M2 — planned)

- **Per-regime lever optimization:** solve controllable decisions (e.g., optimal pre-tax vs. Roth split, deduction bunching, gain harvesting) by optimizing each cell's adapted closed form and selecting the global optimum across reachable regimes.
- **Multi-period state transitions:** chain annual/event transitions across time horizons with carryover state.
- **WASM + Python/C bindings:** compile `graphula-core` to WebAssembly for interactive browser graph visualization and expose Python (`PyO3`) / C ABI bindings.
