---
repo: graphula
schema: phases/v1
current_phase: M1
updated: 2026-11-29
updated_by: M0 implementation verified green under sh hack/ci.sh

phases:
  - id: M0
    title: Walking skeleton — graphula/v1 IR, 1D exact structural discretization, graph adaptation, and tax/finance proof
    status: done
    completed: 2026-11-29
    depends_on: []
    subphases:
      - id: M0.1
        title: Exact rational IR, 3-valued Outcome, DAG validator, and zero-dep JSON codec (graphula-ir)
        status: done
        deliverables:
          - id: M0.1-d1
            done: true
            desc: crates/graphula-ir — checked i128 Rational arithmetic, Outcome (outsideScope > unresolved > determined), FormulaGraph AST/DAG validator, and strict JSON parser/emitter matching spec/graphula-v1.md
        acceptance:
          - id: M0.1-a1
            met: true
            check: cargo test -p graphula-ir passes exact rational, precedence, cycle/missing-ref rejection, and JSON round-trip tests (4/4 passing, 2026-11-29)
            method: unit
      - id: M0.2
        title: 1D structural Pwa discretizer, graph adaptation, cliff/kink analyzer, and scenario diff (graphula-core)
        status: done
        deliverables:
          - id: M0.2-d1
            done: true
            desc: crates/graphula-core — exact open/closed interval Pwa solver for affine, min/max/clamp, when, brackets, and linear_phaseout operators; dead-branch pruning, cell-local affine collapse, marginal slopes, cliff/kink boundary diffs, and cross-stratum scenario diff
        acceptance:
          - id: M0.2-a1
            met: true
            check: cargo test -p graphula-core proves interval coverage/disjointness invariants, exact dual-basis gift splitting, cliff vs kink classification, and non-affine rejection (3/3 passing, 2026-11-29)
            method: unit
      - id: M0.3
        title: CLI binary, synthetic CraneQ-parity and 2024 federal tax fixtures, and local gate (graphula-cli + hack/)
        status: done
        deliverables:
          - id: M0.3-d1
            done: true
            desc: crates/graphula-cli (validate, eval, atlas, cliffs, diff, version with text and --json), fixtures/craneq-parity.json, fixtures/us-tax-2024.json, hack/ci.sh, and hack/acceptance/m0.sh
        acceptance:
          - id: M0.3-a1
            met: true
            check: sh hack/ci.sh passes end-to-end including hack/acceptance/m0.sh (positive regime/cliff/diff checks and 3 negative discriminating failure checks; M1/M2 skeleton gates honestly fail with exit 1, 2026-11-29)
            method: e2e

  - id: M1
    title: Multi-dimensional discretization, adaptive oracle modality, and second non-tax domain pack
    status: planned
    depends_on:
      - M0
    subphases:
      - id: M1.1
        title: 2D/multi-D hyperplane discretization and adjacency graph
        status: planned
        deliverables:
          - id: M1.1-d1
            done: false
            desc: docs/design/m1-polyhedral-discretization.md reviewed and 2D joint parameter sweeps (e.g. salary x capital_gains) implemented with exact rational cell boundaries
        acceptance:
          - id: M1.1-a1
            met: false
            check: hack/acceptance/m1.sh proves exact 2D cell count, witness agreement, and adjacency edges
            method: e2e
      - id: M1.2
        title: Adaptive oracle modality and differential CraneQ verification bridge
        status: planned
        deliverables:
          - id: M1.2-d1
            done: false
            desc: docs/design/m1-oracle-modality.md reviewed; adaptive bisection + JSON-over-stdio witness verifier cross-checking Graphula regimes against external evaluators such as craneq-io/engine
        acceptance:
          - id: M1.2-a1
            met: false
            check: hack/acceptance/m1.sh cross-checks discretized witness points against a stub/compiled external oracle and fails cleanly on injected discrepancy
            method: e2e
      - id: M1.3
        title: Second non-tax reference domain pack
        status: planned
        deliverables:
          - id: M1.3-d1
            done: false
            desc: Non-tax fixture (e.g. tiered cloud/API pricing or benefits cliff schedule) proving zero domain coupling in core crates
        acceptance:
          - id: M1.3-a1
            met: false
            check: hack/acceptance/m1.sh discretizes the non-tax fixture without core changes
            method: e2e

  - id: M2
    title: Per-regime lever optimization, multi-period transitions, and WASM/FFI bindings
    status: planned
    depends_on:
      - M1
    subphases:
      - id: M2.1
        title: Per-regime lever optimizer and multi-period transition engine
        status: planned
        deliverables:
          - id: M2.1-d1
            done: false
            desc: docs/design/m2-lever-optimization.md reviewed; optimize command solving exact per-cell optima across reachable regimes
        acceptance:
          - id: M2.1-a1
            met: false
            check: hack/acceptance/m2.sh proves exact optimal pre-tax/Roth allocation across a synthetic tax cliff
            method: e2e
      - id: M2.2
        title: WebAssembly and C/Python bindings
        status: planned
        deliverables:
          - id: M2.2-d1
            done: false
            desc: wasm32 build of graphula-core plus interactive static HTML regime explorer and C ABI header
        acceptance:
          - id: M2.2-a1
            met: false
            check: hack/acceptance/m2.sh builds and verifies the WASM/FFI artifact
            method: e2e
---

# Graphula Delivery Ledger

This document is the authoritative delivery ledger for Graphula. Milestone proofs are mapped in [hack/acceptance/phases.json](../hack/acceptance/phases.json) and executed through [hack/ci.sh](../hack/ci.sh).

## Evidence log

- **2026-11-29 (M0 verified):** `sh hack/ci.sh` passed green on macOS (`rustc 1.99.0`, `cargo 1.99.0`, zero external dependencies): `cargo fmt --check` clean, `cargo test --workspace` 7/7 passed (`graphula-ir` 4, `graphula-core` 3), `hack/acceptance/m0.sh` passed (exact 3-regime § 1015 dual-basis gift parity, § 63 standard deduction parity, `unresolved`/`outsideScope` verification, 13-regime / 12-boundary 2024 federal salary atlas including \$200 Saver's Credit cliff at \$38,250, Roth MAGI phase-out, SS wage cap kink at \$168,600, Additional Medicare kink at \$200,000, proximity radar, counterfactual scenario diff, plus 3 discriminating negative failure tests), and `m1.sh`/`m2.sh` skeleton gates honestly failed (exit 1).
