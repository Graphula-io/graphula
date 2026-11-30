# Changelog

All notable changes to Graphula are recorded in this file. Graphula is currently pre-release (`M0` working on `main`; no tagged release yet).

## Unreleased

### Added
- `spec/graphula-v1.md` and `spec/graphula-witness-v1.md`: language-neutral Formula Graph IR (typed `Num`, `Sym`, `Set` values and priority `first_match` chains) and decoupled JSONL differential witness protocol.
- `crates/graphula-ir`: zero-dependency exact `i128` rational arithmetic, 3-valued `Outcome` (`determined`, `unresolved`, `outsideScope`), static `ValueType` DAG validator, and strict JSON/JSONL codec.
- `crates/graphula-core`: exact 1D piecewise-affine/symbolic/tag-set discretizer with cone-of-influence pruning, exact 2D convex-polygon (`poly2d`) discretizer with shared-edge adjacency graphs, cliff/kink/`label_flip` boundary analyzer, counterfactual scenario diff, differential oracle verifier, and adaptive black-box oracle prober.
- `crates/graphula-cli`: `graphula` CLI supporting `validate`, `eval`, `atlas`, `atlas2d`, `cliffs`, `diff`, `verify`, `probe`, and `version` with human-readable and `--json` output.
- `fixtures/craneq-parity.json`, `fixtures/us-tax-2024.json`, and `fixtures/derived-categorization.json`: synthetic federal tax/finance and clean-room derived-rule categorization packs.
- `hack/ci.sh` and `hack/acceptance/`: local commit gate, acceptance manifest (`phases.json`), real M0 and M1 proving scripts (`m0.sh`, `m1.sh`, `craneq_oracle_stub.py`), and explicitly unmet M2 skeleton gate.
