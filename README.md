# Graphula

**Graphula** (*graph + formula*) is a standalone **discretization modality for formulaic graph adaptation**.

Instead of evaluating a piecewise rule graph at one point at a time or brute-forcing dense numeric grids, Graphula uses the structure of the formula graph itself to **partition continuous and categorical circumstance spaces into exact discrete regimes**, then **adapts the graph per regime** — pruning inactive rules, collapsing active branches into cell-local closed forms, computing exact marginal slopes and boundary cliff jumps, and tracking rule-level provenance across scenario transitions.

The methodology and core engine are **domain-agnostic** — a single engine handles **numeric piecewise systems** (taxes, personal finance, pricing tiers, tariffs), **formula-driven web categorization**, and **brand-impersonation / risk scoring** with exact ground-truth calibration, continuous threshold & weight tuning, and plain-English decision cards. Three clean-room reference domain packs ship in `fixtures/`: **U.S. federal taxes & personal finance** (including a parity fixture aligned with [`craneq-io/engine`](https://github.com/craneq-io/engine)), **formulaic web categorization**, and **synthetic brand-impersonation detection**.

> **Maturity:** Pre-release (`M0`–`M4` verified locally on `main`, no tagged release yet). Exact 1D & 2D convex-polygon discretization (`atlas`, `atlas2d`), typed `Num`/`Sym`/`Set` outputs, `first_match` cone-of-influence pruning, cliff/kink/`label_flip` boundary detection, scenario & multi-period transition diffing (`diff`, `transition`), exact constrained 1D/2D lever optimization (`optimize`, `optimize2d`), exact weighted-L1 counterfactual flips with `--step` verified snapping (`flip`, `flip2d`), multi-axis sensitivity radar (`rank-axes`), deterministic JSONL batch auditing (`batch`), plain-English decision cards (`explain`), ground-truth corpus calibration with branch blame & error-margin forensics (`calibrate`), exact continuous 1D threshold & feature-weight tuning with Pareto frontiers (`tune`), differential oracle verification & integer-grid adaptive probing (`verify`, `probe`), zero-CDN interactive SVG curve/polygon/step-curve HTML export (`export-html`, `tune --html`), and full C/WASM FFI + zero-dependency Python `GraphBuilder` SDK (`crates/graphula-ffi`, `bindings/python/graphula.py`) all work today. See [ROADMAP.md](ROADMAP.md), [docs/user/brand-detection.md](docs/user/brand-detection.md), [docs/user/web-categorization.md](docs/user/web-categorization.md), and [docs/user/limitations.md](docs/user/limitations.md).

## In plain English (60 seconds)

Most calculators and classifiers are black boxes that only score one row at a time. Graphula reads your formula rules directly and answers four questions with exact rational math (zero floats, zero grid-search guesswork):

1. **Explain one decision (`explain`):** *"Why did this candidate trigger an alert, which rule fired, and what's the smallest change that flips it?"*
2. **Find hidden cliffs & best levers (`atlas`, `optimize`, `flip2d`):** *"Where are the exact tax cliffs or category boundaries, and what choice maximizes savings or clears a cliff?"*
3. **Debug false alarms (`calibrate`):** *"On my labeled dataset, which exact rule branch caused false positives, and were they near-miss threshold errors or override-locked?"*
4. **Tune thresholds & weights continuously (`tune`):** *"Across the entire continuous range of a cutoff or signal weight, what exact safe interval maximizes F1 or recall under `FPR <= cap` — with no grid blind spots?"*

## What Graphula produces

Given a `graphula/v1` formula graph, one command extracts the exact regime atlas instead of sampling thousands of points:

```sh
cargo run -p graphula-cli -- atlas fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --circumstance filing_status=single \
  --param pretax_401k=0 \
  --output total_tax --output roth_ira_limit --output net_cash
```

Every resulting regime carries:
- Its exact rational interval (with open/closed endpoint semantics)
- Each requested output's collapsed affine formula (`slope * x + intercept`), exact marginal rate (`slope`), and boundary values
- The adapted active rule subgraph (active branch IDs and statutory/domain citations)
- Exact boundary transitions classified as **kinks** (marginal slope jumps) or **cliffs** (discontinuous value jumps)

## CLI commands

| Command | What it does |
|---|---|
| `graphula validate <graph.json>` | Validate schema version, acyclic DAG ordering, static value types (`Num`/`Sym`/`Set`), and exact rationals |
| `graphula eval <graph.json> ...` | Evaluate one state with active regime bounds, marginal slope, active branches, and citations |
| `graphula atlas <graph.json> ...` | Exact 1D structural discretization across `[min, max]` for a circumstance stratum |
| `graphula atlas2d <graph.json> ...` | Exact 2D convex-polygon discretization across `[x_min, x_max] × [y_min, y_max]` with exact areas, centroid witnesses, and adjacency graph |
| `graphula cliffs <graph.json> ...` | List every kink, cliff, and `label_flip` boundary (with value jumps, slope jumps, tag/label flips, and rule diffs), plus proximity from `--at <value>` |
| `graphula diff <graph.json> ...` | Compare two scenarios (parameter and/or circumstance changes) with exact numeric deltas, label/tag flips, and active-rule diffs |
| `graphula verify <graph.json> --oracle ...` | Differentially verify discretized witness points against any external `graphula.witness/v1` oracle process |
| `graphula probe --oracle ...` | Adaptively bisect a black-box external oracle across `[min, max]` (with optional `--grid <step>` for integer-domain oracles) |
| `graphula optimize <graph.json> ...` | Exact 1D constrained per-regime optimization (`--maximize`/`--minimize` + `--where` numeric, symbolic, and tag constraints) |
| `graphula optimize2d <graph.json> ...` | Exact 2D constrained polyhedral vertex optimization across convex regimes |
| `graphula flip <graph.json> ...` | Exact 1D minimal-perturbation counterfactual solver (`--target`, optional `--step` verified snapping) |
| `graphula flip2d <graph.json> ...` | Exact 2D weighted-L1 counterfactual solver via 4-quadrant affine polygon splitting (`--step` verified snapping) |
| `graphula transition <a.json> <b.json> ...` | Exact common-refinement policy/period transition diff with max-divergence witnesses and label-flip fractions |
| `graphula rank-axes <graph.json> ...` | Sweep every bounded numeric axis to rank normalized flip margins, local slopes, and pruned zero-influence axes |
| `graphula batch <graph.json> --input ...` | Deterministic JSONL batch evaluator with `--compare <b.json>` category migration matrix and drift ledger |
| `graphula explain <graph.json> ...` | Plain-English decision card: verdict, stability (`LOCKED` / `BORDERLINE` / `STABLE`), closest tipping point, active rules, and optional `--target` recommendation |
| `graphula calibrate <graph.json> --input ...` | Ground-truth JSONL confusion matrix, exact precision/recall/FPR/F1, rule-branch FP/FN blame, error-margin forensics, and `--compare` regression diff |
| `graphula tune <graph.json> --input ...` | Exact continuous 1D sweep over any threshold or feature weight to prove optimal safe intervals, `(FPR, Recall)` Pareto frontier, and optional `--html` step chart |
| `graphula export-html <graph.json> ...` | Generate a zero-CDN single-file interactive HTML+SVG explorer (1D curve+cliff plot, 2D polygons, optimum & flip-arrow overlays) |
| `graphula version` | Print Graphula version and supported IR / witness schemas |

All analysis commands accept `--json` for machine-readable output.

## Quick start

Requires Rust (`rustc` / `cargo`, zero external crate dependencies — builds completely offline):

```sh
cargo build --workspace
sh hack/ci.sh
```

See [docs/user/quickstart.md](docs/user/quickstart.md) for worked examples on both `fixtures/craneq-parity.json` and `fixtures/us-tax-2024.json`.

## Repository map

| Path | Responsibility |
|---|---|
| [spec/graphula-v1.md](spec/graphula-v1.md) | Language-neutral `graphula/v1` Formula Graph IR and Adapted Scenario Graph contract |
| `crates/graphula-ir/` | Zero-dependency exact `i128` rational arithmetic, 3-valued `Outcome`, IR types, validator, JSON codec |
| `crates/graphula-core/` | Structural 1D & 2D piecewise-affine discretizer, graph adaptation, optimizer, counterfactual flips, transitions, oracle client, and HTML exporter |
| `crates/graphula-cli/` | `graphula` CLI binary (`validate`, `eval`, `atlas`, `atlas2d`, `cliffs`, `diff`, `verify`, `probe`, `optimize`, `optimize2d`, `flip`, `flip2d`, `transition`, `rank-axes`, `batch`, `explain`, `calibrate`, `tune`, `export-html`, `version`) |
| `crates/graphula-ffi/` | Zero-dependency C ABI (`include/graphula.h`) and `wasm32` linear-memory exports across all analysis, calibration, tuning, and HTML commands |
| `bindings/python/` | Zero-dependency Python 3 `GraphBuilder` DSL + `ctypes` FFI wrapper (`graphula.py`) |
| `fixtures/` | Synthetic reference graphs (`craneq-parity.json`, `us-tax-2024.json`, `us-tax-2025.json`, `derived-categorization.json`, `web-categorization*.json`, `brand-impersonation*.json`) |
| [docs/DESIGN.md](docs/DESIGN.md) | Authoritative engineering design (sections §1–§10) |
| [docs/PHASES.md](docs/PHASES.md) | Authoritative delivery ledger (`phases/v1`) |
| [docs/setup-review.md](docs/setup-review.md) | Setup parity comparison record |
| [docs/user/](docs/user/README.md) | User documentation, quickstart, concepts, and limitations |
| [hack/ci.sh](hack/ci.sh) | Single local commit gate (format, tests, manifest check, M0 acceptance, DCO check) |

## Contributing & governance

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.
- All commits require a [DCO](DCO) sign-off (`git commit -s`) and Conventional Commit formatting.
- Maintainers and decision rules live in [MAINTAINERS.md](MAINTAINERS.md) and [GOVERNANCE.md](GOVERNANCE.md).
- Licensed under [Apache-2.0](LICENSE).
