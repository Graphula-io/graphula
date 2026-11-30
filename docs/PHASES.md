---
repo: graphula
schema: phases/v1
current_phase: M2
updated: 2026-11-29
updated_by: M1 (typed Num/Sym/Set rules, exact 2D polytopes, differential/adaptive oracle, derived categorization pack) verified green under sh hack/ci.sh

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
    title: Typed derived rules (Num/Sym/Set), exact 2D polytopes, adaptive oracle modality, and clean-room categorization pack
    status: done
    completed: 2026-11-29
    depends_on:
      - M0
    subphases:
      - id: M1.0
        title: Typed Num/Sym/Set values, first_match cone-of-influence pruning, tag aggregation, and LabelFlip boundaries
        status: done
        deliverables:
          - id: M1.0-d1
            done: true
            desc: docs/design/m1-typed-values-and-rules.md, spec/graphula-v1.md update, static ValueType checking in graphula-ir, polymorphic PwaVal/first_match/tag_if/set_union/set_diff and LabelFlip/TagFlip boundaries in graphula-core
        acceptance:
          - id: M1.0-a1
            met: true
            check: cargo test --workspace (9/9) and hack/acceptance/m1.sh prove static type mismatch rejection, cone-of-influence pruning to 1 regime under blocklist override, and exact LabelFlip/TagFlip detection (2026-11-29)
            method: e2e
      - id: M1.1
        title: Exact 2D convex-polygon discretization and shared-edge adjacency graph
        status: done
        deliverables:
          - id: M1.1-d1
            done: true
            desc: docs/design/m1-polyhedral-discretization.md, crates/graphula-core/src/poly2d.rs (exact rational Sutherland-Hodgman half-space splitting, centroid witnesses, exact area conservation, adjacency graph), and graphula atlas2d CLI
        acceptance:
          - id: M1.1-a1
            met: true
            check: hack/acceptance/m1.sh proves exact 2D area conservation, regime counts, adjacency edges, and centroid witness parity on both us-tax-2024.json (salary x pretax_401k) and derived-categorization.json (anomaly_score x trust_score) (2026-11-29)
            method: e2e
      - id: M1.2
        title: Adaptive oracle modality and differential CraneQ verification bridge
        status: done
        deliverables:
          - id: M1.2-d1
            done: true
            desc: spec/graphula-witness-v1.md, docs/design/m1-oracle-modality.md, crates/graphula-core/src/oracle.rs (graphula verify --oracle and graphula probe --oracle), and hack/acceptance/craneq_oracle_stub.py
        acceptance:
          - id: M1.2-a1
            met: true
            check: hack/acceptance/m1.sh verifies 7/7 gift witnesses and Section 63 witnesses against craneq_oracle_stub.py, fails cleanly on --inject-bug (1-cent discrepancy), and rediscovers exact [0, 80], [80, 100], [100, 200] regimes via black-box probe in 38 queries (2026-11-29)
            method: e2e
      - id: M1.3
        title: Second non-tax reference domain pack (clean-room derived-rule categorization)
        status: done
        deliverables:
          - id: M1.3-d1
            done: true
            desc: fixtures/derived-categorization.json (clean-room synthetic policy categorization with Num risk score, Set derived tags, Sym priority first_match verdict, and 3-valued scope/missing-signal gating) plus upgraded us-tax-2024.json (roth_eligibility_tier, required_forms)
        acceptance:
          - id: M1.3-a1
            met: true
            check: hack/acceptance/m1.sh discretizes fixtures/derived-categorization.json in 1D and 2D and verifies counterfactual verdict flips without domain-specific core code (2026-11-29)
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

- **2026-11-29 (M1 verified):** `sh hack/ci.sh` passed green (`rustc 1.99.0`, zero external crates): 9/9 unit tests passed (`graphula-ir` 5, `graphula-core` 4), `m0.sh` passed, `m1.sh` graduated from skeleton and passed (clean-room `derived-categorization.json` 1D/2D `LabelFlip` + cone-of-influence pruning + counterfactual diff; exact 2D area conservation on `us-tax-2024.json` `salary x pretax_401k` [9 regimes, 10 adjacencies, exact `Form8959` trigger] and `derived-categorization.json` `anomaly_score x trust_score` [5 regimes, 4 adjacencies]; differential `verify` passing 7/7 § 1015 + § 63 witnesses and failing cleanly on `--inject-bug`; adaptive black-box `probe` rediscovering `[0, 80]`, `[80, 100]`, `[100, 200]` in 38 queries; static type-mismatch discriminating failure check), and `m2.sh` skeleton honestly failed (exit 1).
