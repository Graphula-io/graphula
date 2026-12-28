# Graphula roadmap

> This roadmap records delivered capability tracks across **[v0.1.0](CHANGELOG.md)** (`M0`–`M5`), **[v0.2.0](CHANGELOG.md)** (`M6`–`M9`, `M10.1`/`M10.3`, and `M11`), and **[v0.3.0](CHANGELOG.md)** (`M12` throughput & bounded reports plus `local-cell` and set-axis parity), and separates verified behavior from blocked work (`M10.2` awaits an external `graphula.witness/v1` runner). Authoritative phase status and acceptance evidence live in [docs/PHASES.md](docs/PHASES.md).

Graphula is a standalone discretization modality for formulaic graph adaptation: it partitions continuous and categorical circumstance spaces into exact discrete regimes and adapts the formula graph per regime.

## Milestone M0 — Exact 1D Discretization & First Tax/Finance Pack (shipped in `v0.1.0`)

Implemented and verified via `sh hack/ci.sh`:

- **Language-neutral IR (`spec/graphula-v1.md` + `graphula-ir`):** exact `i128` rational arithmetic, typed ordered parameters and discrete circumstances, DAG validation, piecewise operators (`when`, `min`, `max`, `clamp`, `brackets`, `linear_phaseout`), rule provenance citations, and 3-valued epistemic/scope `Outcome` (`determined`, `unresolved`, `outsideScope`).
- **1D Structural Exact Discretization & Graph Adaptation (`graphula-core`):** exact piecewise-affine partitioning (`Pwa`) with open/closed interval semantics, dead-branch pruning, cell-local affine collapse (`slope * x + intercept`), exact marginal slopes, boundary classification (kink vs. cliff with exact jump magnitudes), and cross-stratum scenario diffing.
- **CLI & Synthetic Tax/Finance Fixtures (`graphula-cli`, `fixtures/`):** `validate`, `eval`, `atlas`, `cliffs`, `diff`, `version` with human tables and `--json`; proven on `fixtures/craneq-parity.json` (aligned with `craneq-io/engine`'s § 1015 dual-basis gift and § 63 standard deduction rules) and `fixtures/us-tax-2024.json` (2024 federal salary/tax scenario model).

## Milestone M1 — Typed Derived Rules, Exact 2D Polytopes & Adaptive Oracle Bridge (shipped in `v0.1.0`)

Implemented and verified via `sh hack/ci.sh`:

- **Typed node outputs & derived rule operators (`graphula-ir`, `graphula-core`):** static type discipline for `Num`, `Sym`, and `Set` nodes; `sym`, `tags`, `tag_if`, `set_union`, `set_diff`, `first_match` priority chains with cone-of-influence pruning, `sym_eq`/`sym_in`/`has_tag` predicates, and `label_flip` boundary reporting.
- **Exact 2D convex-polygon discretization (`graphula atlas2d`):** Sutherland-Hodgman rational half-space splitting over `[x_min, x_max] × [y_min, y_max]`, exact area conservation, centroid witnesses, and shared-edge regime adjacency graphs.
- **Decoupled oracle modality (`spec/graphula-witness-v1.md`, `graphula verify`, `graphula probe`):** batch JSONL differential verification (enforcing strict `unit` parity on requests and responses) and black-box adaptive bisection, proven against a synthetic CraneQ reference oracle stub (awaiting a public `graphula.witness/v1` CLI entrypoint in `craneq-io/engine`).
- **Dual reference domain packs:** upgraded `fixtures/us-tax-2024.json` (adding derived `roth_eligibility_tier` and `required_forms`) alongside clean-room `fixtures/derived-categorization.json` proving zero domain coupling in core crates.

## Milestone M2 — Lever Optimization, Temporal Transitions & FFI/HTML Explorer (shipped in `v0.1.0`)

Implemented and verified via `sh hack/ci.sh`:

- **Exact 1D & 2D constrained lever optimization (`optimize`, `optimize2d`):** solves non-convex disconnected tax cliffs and 2D convex-polygon optima across numeric, symbolic, and tag constraints.
- **Exact minimal-perturbation counterfactuals (`flip`, `flip2d`):** 1D exact boundary distance and 2D weighted-L1 counterfactual perturbation via 4-quadrant affine polygon splitting.
- **Multi-period & policy transitions (`transition`):** common-refinement exact delta curves, max-divergence witnesses, and exact rational label-flip fractions across two graph versions.
- **Zero-dependency C/Python/WASM bindings & HTML explorer (`crates/graphula-ffi`, `bindings/python/graphula.py`, `export-html`):** C ABI + stdlib Python `ctypes` + `wasm32` linear-memory exports + zero-CDN static HTML+SVG explorers.

## Milestone M3 — Multi-Signal Sensitivity, Batch Policy Auditing & Formulaic Web Categorization (shipped in `v0.1.0`)

Implemented and verified via `sh hack/ci.sh`:

- **Multi-axis sensitivity radar (`rank-axes`):** sweeps all declared bounded numeric axes around a state, ranks normalized flip margins and local slopes, and identifies cone-of-influence pruned zero-influence axes.
- **Deterministic JSONL batch evaluator & drift comparator (`batch [--compare]`):** evaluates JSONL corpora in one pass (rejecting floats fail-closed) and computes exact v1→v2 category migration matrices and max numeric drift.
- **Actionable discrete counterfactuals & visual exports:** `--step <val>` verified attained counterfactual snapping, human decimal+exact CLI formatting, true 1D piecewise-linear SVG curves with cliff jump markers, and 2D counterfactual flip arrows.
- **Clean-room 8-signal web categorization pack:** `fixtures/web-categorization.json`, `fixtures/web-categorization-v2.json`, `fixtures/web-categorization-sample.jsonl`, and `docs/user/web-categorization.md`.

## Milestone M4 — Exact Corpus Calibration, Continuous 1D Tuning, Plain-English Explainability & Python SDK (shipped in `v0.1.0`)

Implemented and verified via `sh hack/ci.sh`:

- **Ground-truth calibration & error forensics (`calibrate`):** exact rational confusion matrices, precision/recall/FPR/F1, active-branch FP/FN blame attribution, near-miss vs. override-locked error margin classification, and `--compare` fixed/regressed record diffs.
- **Exact continuous 1D parameter & weight tuning (`tune [--html]`):** zero-grid event-line sweep over any continuous threshold or feature weight producing exact constant-confusion intervals, safety-width optimal midpoint witnesses, boundary flip record IDs, exact `(FPR, Recall)` Pareto frontiers, and zero-CDN interactive SVG step-curve HTML charts.
- **Plain-English decision cards (`explain`):** human-readable stability verdicts (`LOCKED BY POLICY OVERRIDE`, `BORDERLINE`, `MODERATE MARGIN`, `STABLE`), closest tipping-point narratives, active rule descriptions/citations, and optional `--target` + `--step` recommendations.
- **Full C/WASM FFI parity & Python `GraphBuilder` DSL (`crates/graphula-ffi`, `bindings/python/graphula.py`):** 14 JSON endpoints across the C ABI and `wasm32` exports (M4 added `atlas2d`, `transition`, `batch`, `explain`, `calibrate`, `tune`, `export_html`; M5 added `tune2d`) plus a zero-dependency Python `GraphBuilder` DSL rejecting raw floats fail-closed, proven on the clean-room `fixtures/brand-impersonation*.json` pack.

## Milestone M5 — Exact 2D Joint Tuning & Release Throughput Benchmarks (shipped in `v0.1.0`)

Implemented and verified via `sh hack/ci.sh` and `sh hack/bench.sh`:

- **Exact 2D joint parameter tuning (`tune2d [--html]`):** overlays canonical separating half-spaces across a labeled corpus via exact Sutherland-Hodgman polygon splitting, conserving exact total area, selecting the largest-area optimal safe polygon with interior centroid witness, computing exact optimal plateau area fractions and `(FPR, Recall)` Pareto frontiers, and exporting zero-CDN interactive 2D SVG polygon heatmaps across CLI, C/WASM FFI (`graphula_tune2d_json`), and Python (`ffi.tune2d`).
- **Hot-loop performance & deterministic release benchmark (`PointCtx`, linear-time JSON parser, `hack/bench.sh`):** direct exact scalar evaluation in `eval_point` plus linear-time JSON string parsing deliver ~49.7k rows/sec Python `ctypes` batch throughput and ~31k rows/sec calibration throughput with zero floats and zero external dependencies.

---

# Shipped in `v0.2.0`

Milestones M6, M7, M8, M9, M10.1, M10.3, and M11 ship in `v0.2.0` (`M10.2` remains blocked on an external `graphula.witness/v1` runner). `v0.1.0` checked the engine on fixed fixtures. `v0.2.0` strengthens verification and extends exact tuning: fixes the two wrong results the review found, checks exactness on graphs nobody wrote by hand, stops 2D tuning from re-evaluating the whole corpus in every cell, reports margins and held-out results beside every optimum, adds exact directional line search and deterministic descent with an explicit $O(n^d)$ limit, ships a cited 2024 statutory pack with grid-miss proofs, and records checked prior-art lineage.

Each milestone is one thread: what enters, what comes out, and what proves it. Milestones are ordered by dependency and carry no dates. Status and acceptance checks live in [docs/PHASES.md](docs/PHASES.md). The review that produced this plan is in [docs/DESIGN.md](docs/DESIGN.md) §3, findings R5 to R13.

## Milestone M6: Randomized differential harness (shipped in `v0.2.0`)

- **Started with a fix (M6.0, done):** the regime engine and the point evaluator disagreed when a later operand of `and` or `or` was not determined and an earlier one had already decided the result (finding R12). The specification now states the rule and both follow it.
- **Ended with a change of rule (M6.4, done):** the rule M6.0 wrote down took the operands of `and` and `or` from left to right, so the order in which two conditions were written could change an answer. The outcome no longer depends on that order: a `false` operand makes an `and` false and a `true` operand makes an `or` true, whatever the others are. Evaluating every operand costs time for every record of a batch; M6.5 (done) removed the part of it that was copying, and the batch of the benchmark now takes about 5% longer than in `v0.1.0`, where it took about 15%.
- **Enters:** a seed.
- **Comes out:** a generated formula graph with points and labeled records, answered three ways: by the regime engine, by the direct point evaluator, and by a reference interpreter written from [spec/graphula-v1.md](spec/graphula-v1.md) for the harness alone. The answers are equal, or the run prints the seed that reproduces the difference.
- **Proved by:** `sh hack/ci.sh` on fixed seeds, `sh hack/soak.sh` for a long run, and `hack/acceptance/m6.sh`, which shows that a deliberately wrong reference is caught.
- **Design:** [docs/design/m6-randomized-differential-harness.md](docs/design/m6-randomized-differential-harness.md).

## Milestone M7: 2D tuning over the arrangement's dual graph (shipped in `v0.2.0`)

- **Done (M7.1 to M7.5):** `tune2d` classifies the corpus once and carries the counts across the edges cells share. This also fixes the count of a cell whose witness lies on an equality locus (finding R13). It builds the cells by a sweep that holds only the cells its line crosses, so its default cell budget rose from 2048 to 1048576. It sums the area of the optimal plateau in integers of any size, so that sum cannot overflow on the way to its total. It joins the cells that no record tells apart into regions, chooses the best region where it chose the best cell, and names the records that change class at each boundary of a region.
- **Enters:** a labeled corpus and two parameters.
- **Comes out:** the report `tune2d` gives today, computed by classifying the corpus once and carrying confusion counts across the edge between neighboring cells. Then regions of constant classification in place of over-split cells, with each boundary labeled by the records that change class there.
- **Proved by:** reports equal to the `v0.1.0` path, in every field but the counts of work, on the labeled fixture corpus and every generated corpus, apart from the one case the design names, where the `v0.1.0` count is taken at a point on a boundary or an equality locus (finding R13). Counts of work done, which hold on any machine. Wall-clock time is printed and never asserted. For the regions, properties checked against classes recomputed outside the engine: every record has one class throughout a region, and no two regions that share an edge agree on every record.
- **Design:** [docs/design/m7-arrangement-dual-graph-tuning.md](docs/design/m7-arrangement-dual-graph-tuning.md).

## Milestone M8: Margin and held-out evidence (shipped in `v0.2.0`)

- **Done (M8.1 to M8.3):** `tune` and `tune2d` compute exact normalized box margins (`WideRational` 3D LP and exact disjunctive branch-and-bound for non-convex unions and holes in 2D), rank tied optima by margin before area, enforce `--min-margin`, evaluate `--held-out` corpora at the chosen witness with exact `calibrate` parity, and run deterministic `--folds` k-fold evaluation with exact 1D/2D geometric consensus intersection across CLI, C/WASM FFI, Go SDK, and Python. The brand-impersonation case study is rebuilt on a deterministic 120/80 train/held-out split.
- **Enters:** a tuned region.
- **Comes out:** its margin, which is the largest box centred on the witness that fits inside the region, with half-widths in proportion to the swept ranges; a way to require a minimum margin; and exact results on a held-out file or across k folds, including the set of parameter values that is optimal on every fold.
- **Proved by:** `cargo test -p graphula-core --test m8_margin_and_heldout`, `hack/acceptance/m8.sh`, and `docs/case-study-pareto-wall.md` (every figure asserted by `m8.sh`).
- **Design:** [docs/design/m8-margin-and-held-out-evidence.md](docs/design/m8-margin-and-held-out-evidence.md).

## Milestone M9: Exact line search in any direction (shipped in `v0.2.0`)

- **Done (M9.1 to M9.3):** `graphula tune --direction` solves exact 1D sweeps along $p(t) = p_0 + t \cdot d$ through any number of parameters and fails closed with `NonAffineSweep` on bilinear products; `graphula descent` repeats exact line searches from seeded starts over fixed direction presets and emits a directional optimality certificate (`certified_directional_optimum`) plus the explicit scope label across CLI, C/WASM FFI, Go SDK, and Python.
- **Enters:** a start point and a rational direction through any number of parameters.
- **Comes out:** exact constant-count intervals along that line, and a deterministic descent built from such line searches that stops when no searched direction improves and says so in its report.
- **Proved by:** agreement with `tune` along coordinate directions, the M6 properties along generated directions (`cargo test -p graphula-core --test differential_tune`), and `hack/acceptance/m9.sh`.
- **Design:** [docs/design/m9-exact-line-search.md](docs/design/m9-exact-line-search.md).
- **Limit:** each line and each 2D slice is exact. A global optimum over more than two parameters is not claimed.

## Milestone M10: Cited reference pack and a live oracle (M10.1 & M10.3 shipped in `v0.2.0`; M10.2 blocked)

- **Done (M10.1 & M10.3):** `fixtures/cited-reference-pack.json` (873 nodes, every figure citing Rev. Proc. 2023-34, Notice 2023-75, and 26 USC sections), `fixtures/cited-reference-pack-witnesses.json` (68 synthetic witnesses), and `hack/acceptance/m10_grid_miss.py` proving skipped regimes and sub-grid rational boundaries (such as Roth `1124000/7`) under `hack/acceptance/m10.sh`.
- **Enters:** a domain pack in which every figure cites its published source.
- **Comes out:** an exact atlas with a citation on every regime, verified against a compiled external rule engine through [spec/graphula-witness-v1.md](spec/graphula-witness-v1.md) once M10.2 unblocks, and a comparison in which a fixed grid misses a boundary that the atlas reports.
- **Proved by:** `hack/acceptance/m10.sh` for the pack and the comparison. The live verification (M10.2) is a manual check.
- **Design:** [docs/design/m10-cited-reference-pack.md](docs/design/m10-cited-reference-pack.md).
- **Blocked:** M10.2 (live verification) waits on an external engine that exposes a witness runner. It does not hold `v0.2.0`.

## Milestone M11: Lineage and the `v0.2.0` release (shipped in `v0.2.0`)

- **Done (M11.1 to M11.3):** [docs/lineage.md](docs/lineage.md) separates established discretization and tuning techniques (S1–S11, each checked against primary sources and reviewed by a maintainer) from what Graphula adds; `README.md` and `docs/user/README.md` open with one plain sentence; [docs/user/limitations.md](docs/user/limitations.md) matches shipped `M0`–`M11` behavior; `hack/acceptance/m11.sh` verifies every documented limit and README shell command; workspace `0.2.0`, `CHANGELOG.md [0.2.0]`, and annotated tag `v0.2.0` ship on `main`.
- **Enters:** M6 to M9, done.
- **Comes out:** a lineage page that separates established technique from what Graphula adds, with every citation checked against its source; one plain sentence on the README saying what the tool does; limitations that match shipped behavior; the `v0.2.0` release tag.
- **Proved by:** `sh hack/ci.sh` green locally and on the hosted runners, `sh hack/bench.sh` green locally, and `hack/acceptance/m11.sh`.

---

# Shipped in `v0.3.0`

## Milestone M12: Throughput of batches, bounded reports, and multi-D `local-cell` parity (shipped in `v0.3.0`)

- **Done (M12.1 to M12.3):** Indexed `EvalPlan` + `EvalScratch` + iterative chain unwinding (§3.3), streaming `batch --jsonl` with `O(1)` memory (§3.1) and stdlib multi-core `--jobs N` byte-identical output (§3.2), `--fired-only` sparse `tag_if` branch reporting (§3.7), bounded `tune2d` border witness lists with exact `changes_count` and $O(E \cdot K)$ sweep RAM (§3.5), full multi-D `local-cell` parity across CLI/C99/WASM/Python/Go + `spec/graphula-v1.md` §5, set-valued `cliffs`/`local-cell`/`explain`, Stern-Brocot `simple_witness`, `edge_strict`, and subcommand `--help` across all 24 CLI commands.
- **Proved by:** `cargo test -p graphula-core --test m12_eval_plan`, `cargo test -p graphula-cli --test batch_stream_cli`, `hack/acceptance/local_cell.sh`, `hack/acceptance/m12.sh`, `python3 -B hack/bench_m12.py`, and full `sh hack/ci.sh`.
- **Design:** [docs/design/m12-throughput-and-bounded-reports.md](docs/design/m12-throughput-and-bounded-reports.md) (§3.4 fixed-order condition short-circuiting and §3.6 open-cell-only region tracker remain open).

## Not planned

- **Exact arrangements in three or more parameters.** The number of cells grows as the number of boundaries to the power of the dimension. M9 offers exact lines and 2D slices instead.
- **Floating-point fast paths.** Every comparison on a threshold stays exact.
- **Domain logic in the core crates.** Domain rules stay in packs under `fixtures/`.
- **Fitting models.** Graphula tunes the parameters of an explicit formula graph against labeled records. It does not learn the graph.
