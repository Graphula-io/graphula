# Changelog

All notable changes to Graphula are recorded in this file.

## Unreleased

### Added
- A randomized differential harness for `graphula-core` under `crates/graphula-core/tests/`: seeded generators of formula graphs and labeled corpora, a reference interpreter written from the specification, and thirteen properties over 1D sweeps, 2D sweeps and tuning. A drawn point is answered by the regime engine, by direct evaluation and by the reference, and the three must agree: at every point in a sweep of one parameter, and at every point in general position in a sweep of two. `hack/acceptance/m6.sh` is its gate and `hack/soak.sh` its long run.
- `crates/graphula-core/tests/tune2d_paths.rs` compares three ways of tuning two parameters, the sweep, a walk over cells that are all held, and the counting of `v0.1.0`, the last two kept for the test. It runs on the labeled fixture corpus, on generated corpora and on generated arrangements of up to 128 lines, and requires every difference it can decide in exact arithmetic to be a `v0.1.0` witness on an equality locus.
- `hack/bench.sh` runs `tune2d` on generated corpora of 50 to 3200 records, prints the counts of work of each run, and asserts bounds on them and that the C ABI reports the same counts as the CLI.
- `spec/graphula-v1.md` now states how expressions and conditions propagate outcomes, and what a regime describes in one and in two dimensions.

### Changed
- `tune2d` classifies the corpus once and gives every cell its confusion counts from a neighboring cell, changing only the records whose class changes at the edge between the two. It no longer evaluates every record inside every cell. Design: `docs/design/m7-arrangement-dual-graph-tuning.md`.
- `tune2d` builds its cells by a plane sweep that holds only the cells the sweep line crosses, where it held every cell. Its default cell budget is 1048576, where it was 2048. `--max-cells` still sets it, and a run that would make more cells still fails closed. The default of `atlas2d` and the other 2D commands is unchanged.
- A `tune2d` report lists its cells only when there are at most 2048. With more it gives the optimum, the plateau and the frontier and no list. `cells_listed` says which, and `cells_count` is the number of cells of the arrangement. When the cells are not listed, a cell's `index` is its place in the order in which the sweep left the cells, and the HTML export draws no cells.
- The vertex list of a `tune2d` cell starts at its least vertex, by `x` and then `y`. The cyclic order is unchanged.
- `graphula tune2d --json` and `graphula_tune2d_json` gain `counters`, the counts of work of the run, and `cells_listed`.
- The new counting and the sweep do some arithmetic `v0.1.0` did not and leave out arithmetic `v0.1.0` did, so one can exceed `i128` on an input where the other does not; both fail closed.

### Fixed
- `tune2d` counted a cell by evaluating every record at one point of it, the vertex centroid. When that point lay on a line where an `==` holds, the whole cell could be reported with a count that is true only on that line. A cell's count now comes from the classes of the regimes that cover the cell (finding R13 in `docs/DESIGN.md` §3).
- `and` and `or` in the regime engine (`atlas`, `atlas2d`, and every command built on them) now evaluate left to right, as the direct point evaluator always has. Before this fix, an operand that was `unresolved` or `outside_scope` could override an earlier operand that had already decided the result, so `atlas` and `eval` could disagree at the same point, and the answer of `eval --axis` at a fixed point could change with the sweep window. A regime also listed the active branches and citations of operands that were never consulted. It now lists only those of the operands that were consulted, as `eval` does, so some regimes list fewer than before. `spec/graphula-v1.md` states the rule under "Outcomes in conditions".

## [0.1.0] — 2026-11-30

First public tagged release (`M0`–`M5` verified locally via `sh hack/ci.sh` and in GitHub Actions on Linux, macOS, and `wasm32`).

### Added
- `spec/graphula-v1.md` and `spec/graphula-witness-v1.md`: language-neutral Formula Graph IR (typed `Num`, `Sym`, `Set` values and priority `first_match` chains) and decoupled JSONL differential witness protocol with strict `unit` parity, explicit `context` gating, optional `engine_revision`, and discrete `--grid` probing.
- `crates/graphula-ir`: zero-dependency exact `i128` rational arithmetic, 3-valued `Outcome` (`determined`, `unresolved`, `outsideScope`), static `ValueType` DAG validator, and strict linear-time JSON/JSONL codec.
- `crates/graphula-core`: exact 1D piecewise-affine/symbolic/tag-set discretizer with cone-of-influence pruning, exact 2D convex-polygon (`poly2d`) discretizer with shared-edge adjacency graphs, direct exact scalar point evaluator (`PointCtx`), cliff/kink/`label_flip` boundary analyzer, counterfactual scenario diff, differential oracle verifier, adaptive black-box oracle prober (with `--grid`), exact 1D/2D constrained lever optimizer (`optimize`, `optimize2d`), exact 1D/2D weighted-L1 counterfactual flip solvers with `--step` verified snapping (`flip`, `flip2d`), multi-period transition engine (`transition`), multi-axis sensitivity radar (`rank_axes`), deterministic JSONL batch evaluator & drift comparator (`batch_eval`), ground-truth corpus calibration with branch blame & error-margin forensics (`calibrate_corpus`), exact continuous 1D & 2D joint threshold/feature-weight tuning with `(FPR, Recall)` Pareto frontiers (`tune_1d`, `tune_2d`), plain-English decision cards (`explain_point`), and zero-CDN interactive SVG curve/polygon/step-curve/2D-heatmap HTML exports (`export-html`, `tune --html`, `tune2d --html`).
- `crates/graphula-cli`: `graphula` CLI supporting 21 commands (`validate`, `eval`, `atlas`, `atlas2d`, `cliffs`, `diff`, `verify`, `probe`, `optimize`, `optimize2d`, `flip`, `flip2d`, `transition`, `rank-axes`, `batch`, `explain`, `calibrate`, `tune`, `tune2d`, `export-html`, and `version`) with human decimal+exact formatting and canonical `--json`.
- `crates/graphula-ffi` and `bindings/python/graphula.py`: zero-dependency C ABI (`include/graphula.h`) and `wasm32` linear-memory exports across 14 JSON endpoints plus a stdlib Python 3 `GraphBuilder` DSL + `ctypes` wrapper rejecting raw Python floats fail-closed.
- `fixtures/`: synthetic federal tax/finance packs (`craneq-parity.json`, `us-tax-2024.json`, `us-tax-2025.json`), clean-room derived-rule & 8-signal web categorization packs (`derived-categorization.json`, `web-categorization*.json`, `web-categorization-sample.jsonl`), and clean-room brand-impersonation pack (`brand-impersonation*.json`, `brand-impersonation-labeled.jsonl`).
- `docs/case-study-pareto-wall.md`, `assets/`, and live zero-CDN interactive demo gallery on GitHub Pages (`https://veronaimars.github.io/graphula/`).
- `hack/ci.sh`, `.github/workflows/ci.yml`, `hack/bench.sh`, and `hack/acceptance/`: single commit gate mirrored in GitHub Actions (Linux, macOS, `wasm32`), release throughput benchmark harness, acceptance manifest (`phases.json`), and proving gates for `M0`–`M5`.
