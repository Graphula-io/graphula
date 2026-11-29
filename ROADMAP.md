# Graphula roadmap

> This roadmap groups scope by release line and separates implemented, verified behavior from planned work. Authoritative phase status and acceptance evidence live in [docs/PHASES.md](docs/PHASES.md).

Graphula is a standalone discretization modality for formulaic graph adaptation: it partitions continuous and categorical circumstance spaces into exact discrete regimes and adapts the formula graph per regime.

## v0.1 — Exact 1D Discretization & First Tax/Finance Pack (M0 — verified locally on `main`, pre-release)

No tagged release yet. Implemented and verified locally on `main` via `sh hack/ci.sh`:

- **Language-neutral IR (`spec/graphula-v1.md` + `graphula-ir`):** exact `i128` rational arithmetic, typed ordered parameters and discrete circumstances, DAG validation, piecewise operators (`when`, `min`, `max`, `clamp`, `brackets`, `linear_phaseout`), rule provenance citations, and 3-valued epistemic/scope `Outcome` (`determined`, `unresolved`, `outsideScope`).
- **1D Structural Exact Discretization & Graph Adaptation (`graphula-core`):** exact piecewise-affine partitioning (`Pwa`) with open/closed interval semantics, dead-branch pruning, cell-local affine collapse (`slope * x + intercept`), exact marginal slopes, boundary classification (kink vs. cliff with exact jump magnitudes), and cross-stratum scenario diffing.
- **CLI & Synthetic Tax/Finance Fixtures (`graphula-cli`, `fixtures/`):** `validate`, `eval`, `atlas`, `cliffs`, `diff`, `version` with human tables and `--json`; proven on `fixtures/craneq-parity.json` (aligned with `craneq-io/engine`'s § 1015 dual-basis gift and § 63 standard deduction rules) and `fixtures/us-tax-2024.json` (2024 federal salary/tax scenario model).

## v0.2 — Multi-Dimensional Discretization & External Oracle Bridge (M1 — planned)

- **2D / Multi-D polyhedral & box discretization:** joint parameter spaces (e.g., `salary × capital_gains` or `salary × pretax_401k`) with exact half-space splitting and regime adjacency graphs.
- **Adaptive Oracle Modality:** black-box / external-verifier bisection and differential verification harness that probes an external rule engine (starting with a compiled `craneq-io/engine` Lean binary) to discover and verify regime boundaries automatically.
- **Non-tax second domain pack:** prove domain-agnostic reuse with a second standalone pack (e.g., cloud/API tiered pricing or benefits cliff schedule).

## v0.3 — Lever Optimization, Temporal Transitions & Interactive WebAssembly Explorer (M2 — planned)

- **Per-regime lever optimization:** solve controllable decisions (e.g., optimal pre-tax vs. Roth split, deduction bunching, gain harvesting) by optimizing each cell's adapted closed form and selecting the global optimum across reachable regimes.
- **Multi-period state transitions:** chain annual/event transitions across time horizons with carryover state.
- **WASM + Python/C bindings:** compile `graphula-core` to WebAssembly for interactive browser graph visualization and expose Python (`PyO3`) / C ABI bindings.
