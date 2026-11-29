# Changelog

All notable changes to Graphula are recorded in this file. Graphula is currently pre-release (`M0` working on `main`; no tagged release yet).

## Unreleased

### Added
- `spec/graphula-v1.md`: language-neutral `graphula/v1` Formula Graph IR and Adapted Scenario Graph schema.
- `crates/graphula-ir`: zero-dependency exact `i128` rational arithmetic, 3-valued `Outcome` (`determined`, `unresolved`, `outsideScope`), Formula Graph IR types, validator, and strict JSON parser/emitter.
- `crates/graphula-core`: 1D exact structural discretization (`Pwa` piecewise-affine solver), circumstance stratification, per-cell formulaic graph adaptation (pruning, affine collapse, marginal slope, boundary cliff/kink detection), and query API (`eval`, `atlas`, `cliffs`, `diff`).
- `crates/graphula-cli`: `graphula` CLI supporting `validate`, `eval`, `atlas`, `cliffs`, `diff`, and `version` with human-readable and `--json` output.
- `fixtures/craneq-parity.json` and `fixtures/us-tax-2024.json`: synthetic federal tax & financial demonstration graphs.
- `hack/ci.sh` and `hack/acceptance/`: local commit gate, acceptance manifest (`phases.json`), real M0 proving script (`m0.sh`), and explicitly unmet M1/M2 skeleton gates.
