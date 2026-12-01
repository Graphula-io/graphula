# Changelog

All notable changes to Graphula are recorded in this file. Graphula is currently pre-release (`M0`, `M1`, and `M2` working on `main`; no tagged release yet).

## Unreleased

### Added
- `spec/graphula-v1.md` and `spec/graphula-witness-v1.md`: language-neutral Formula Graph IR (typed `Num`, `Sym`, `Set` values and priority `first_match` chains) and decoupled JSONL differential witness protocol with strict `unit` parity, explicit `context` gating, optional `engine_revision`, and discrete `--grid` probing.
- `crates/graphula-ir`: zero-dependency exact `i128` rational arithmetic, 3-valued `Outcome` (`determined`, `unresolved`, `outsideScope`), static `ValueType` DAG validator, and strict JSON/JSONL codec.
- `crates/graphula-core`: exact 1D piecewise-affine/symbolic/tag-set discretizer with cone-of-influence pruning, exact 2D convex-polygon (`poly2d`) discretizer with shared-edge adjacency graphs, cliff/kink/`label_flip` boundary analyzer, counterfactual scenario diff, differential oracle verifier, adaptive black-box oracle prober (with `--grid`), exact 1D/2D constrained lever optimizer (`optimize`, `optimize2d`), exact 1D/2D weighted-L1 counterfactual flip solvers (`flip`, `flip2d`), multi-period transition engine (`transition`), and zero-CDN interactive HTML+SVG explorer (`export-html`).
- `crates/graphula-cli`: `graphula` CLI supporting `validate`, `eval`, `atlas`, `atlas2d`, `cliffs`, `diff`, `verify`, `probe`, `optimize`, `optimize2d`, `flip`, `flip2d`, `transition`, `export-html`, and `version`.
- `crates/graphula-ffi` and `bindings/python/graphula.py`: zero-dependency C ABI (`include/graphula.h`), stdlib Python `ctypes` wrapper, and `wasm32` linear-memory exports.
- `fixtures/craneq-parity.json`, `fixtures/us-tax-2024.json`, `fixtures/us-tax-2025.json`, and `fixtures/derived-categorization.json`: synthetic federal tax/finance and clean-room derived-rule categorization packs.
- `hack/ci.sh` and `hack/acceptance/`: local commit gate, acceptance manifest (`phases.json`), and real proving gates for `M0`, `M1`, and `M2`.
