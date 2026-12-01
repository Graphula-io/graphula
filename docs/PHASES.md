---
repo: graphula
schema: phases/v1
current_phase: M5-complete
updated: 2026-12-01
updated_by: M5 (exact joint 2D convex-polygon parameter/weight tuning, zero-CDN 2D polygon heatmap HTML, direct exact scalar point evaluator, linear-time JSON parser, tune2d CLI/C/WASM/Python parity, deterministic release throughput benchmark) verified green under sh hack/ci.sh and sh hack/bench.sh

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
    title: Per-regime lever optimization, multi-period transitions, and C/Python/WASM bindings
    status: done
    completed: 2026-11-30
    depends_on:
      - M1
    subphases:
      - id: M2.1
        title: Per-regime lever optimizer, counterfactual flips, and multi-period transition engine
        status: done
        deliverables:
          - id: M2.1-d1
            done: true
            desc: docs/design/m2-lever-optimization.md, crates/graphula-core/src/optimize.rs (optimize_1d, optimize_2d, flip_1d, flip_2d, transition_1d), CLI subcommands optimize/optimize2d/flip/flip2d/transition, and fixtures/us-tax-2025.json
        acceptance:
          - id: M2.1-a1
            met: true
            check: hack/acceptance/m2.sh proves non-convex Saver's Credit cliff optimization (83275/22), Roth full-eligibility optimization (9000), 2D FICA+Roth optimization (146000, 0), weighted-L1 2D categorization flips (-135/13 and +135/7), and 2024->2025 transition diff (1/50 Roth flip fraction) (2026-11-30)
            method: e2e
      - id: M2.2
        title: C/Python/WASM FFI bindings and zero-CDN interactive static HTML regime explorer
        status: done
        deliverables:
          - id: M2.2-d1
            done: true
            desc: crates/graphula-ffi (zero-dep C ABI + include/graphula.h + wasm32 linear-memory exports), bindings/python/graphula.py (stdlib ctypes), and crates/graphula-core/src/html.rs + graphula export-html
        acceptance:
          - id: M2.2-a1
            met: true
            check: hack/acceptance/m2.sh compiles & runs a C test with cc -Wall -Wextra -Werror against libgraphula_ffi, verifies Python ctypes FFI + float rejection, and validates zero-CDN 1D/2D interactive HTML+SVG explorers (wasm32 target built conditionally when rustup wasm32-unknown-unknown is installed) (2026-11-30)
            method: e2e

  - id: M3
    title: Multi-signal sensitivity radar, batch policy auditing, attained counterfactuals, and visual curve exports
    status: done
    completed: 2026-11-30
    depends_on:
      - M2
    subphases:
      - id: M3.1
        title: Human decimal formatting, verified --step counterfactual snapping, and SVG curve/arrow explorers
        status: done
        deliverables:
          - id: M3.1-d1
            done: true
            desc: docs/design/m3-sensitivity-and-batch.md, ActionableFlip1D/ActionableFlip2D (--step snapping), format_human_rational human CLI UX, true piecewise-linear 1D SVG curve + cliff arrows and 2D counterfactual flip arrow in crates/graphula-core/src/html.rs
        acceptance:
          - id: M3.1-a1
            met: true
            check: hack/acceptance/m3.sh verifies decimal+exact human formatting (3785.23), verified --step 1 (64,20) and --step 0.01 (64.61) attained counterfactuals, and zero-CDN 1D SVG curve/cliff + 2D flip-arrow HTML outputs (2026-11-30)
            method: e2e
      - id: M3.2
        title: Multi-axis rank-axes radar, deterministic JSONL batch evaluator/comparator, and clean-room web categorization pack
        status: done
        deliverables:
          - id: M3.2-d1
            done: true
            desc: crates/graphula-core/src/analysis.rs (rank_axes, parse_batch_jsonl, batch_eval), CLI rank-axes and batch commands, FFI graphula_rank_axes_json + Python ctypes rank_axes, fixtures/web-categorization{,-v2}.json + sample.jsonl, docs/user/web-categorization.md
        acceptance:
          - id: M3.2-a1
            met: true
            check: hack/acceptance/m3.sh proves 8-signal rank-axes + blocklist zero-influence pruning across all 8 signals, 12-record batch --compare migration matrix + continuous transition flip fraction (1/10), Python FFI rank_axes, and float batch rejection (2026-11-30)
            method: e2e

  - id: M4
    title: Exact corpus calibration, continuous 1D threshold/weight tuning, plain-English explainability, and Python GraphBuilder SDK
    status: done
    completed: 2026-11-30
    depends_on:
      - M3
    subphases:
      - id: M4.1
        title: Ground-truth calibration forensics, continuous 1D event-line tuning, plain-English explain, and step-curve HTML export
        status: done
        deliverables:
          - id: M4.1-d1
            done: true
            desc: docs/design/m4-calibration-tuning-and-explain.md, crates/graphula-core/src/calibrate.rs (parse_labeled_jsonl, calibrate_corpus with branch blame & error margin forensics, tune_1d exact open/closed continuous sweep & Pareto frontier, explain_point plain-English cards), render_tune_html in html.rs, and crates/graphula-cli/src/m4.rs
        acceptance:
          - id: M4.1-a1
            met: true
            check: cargo test -p graphula-core proves exact (64, 72] threshold tuning with direct eval_point parity on every witness, exact feature-weight tuning (25, 100], branch blame, near-miss vs override-locked explainability, zero-CDN tune HTML, and float JSONL rejection (2026-11-30)
            method: unit
      - id: M4.2
        title: Full C/WASM FFI parity, zero-dependency Python GraphBuilder DSL, and clean-room brand-impersonation reference pack
        status: done
        deliverables:
          - id: M4.2-d1
            done: true
            desc: crates/graphula-ffi/src/m4.rs + include/graphula.h (atlas2d, transition, batch, explain, calibrate, tune, export_html C/WASM exports), bindings/python/graphula.py (GraphBuilder/Expr/Cond DSL + full ctypes parity rejecting raw Python floats), fixtures/brand-impersonation{,-v2}.json + labeled.jsonl, docs/user/brand-detection.md, and hack/acceptance/m4.sh
        acceptance:
          - id: M4.2-a1
            met: true
            check: hack/acceptance/m4.sh proves calibrate v1->v2 comparison (FP 1->0), exact threshold Pareto wall vs visual_weight breakthrough (16300/231, 100] achieving 100% F1, borderline vs verified-owner explain cards, zero-CDN tune HTML, compiled C ABI test (-Wall -Wextra -Werror), and live Python GraphBuilder + ctypes workflow (2026-11-30)
            method: e2e

  - id: M5
    title: Exact 2D joint parameter/weight polygon tuning, 2D heatmap visualization, and deterministic release throughput benchmarks
    status: done
    completed: 2026-12-01
    depends_on:
      - M4
    subphases:
      - id: M5.1
        title: Exact 2D hyperplane-arrangement parameter tuning, zero-CDN 2D heatmap HTML, and direct exact scalar point evaluation
        status: done
        deliverables:
          - id: M5.1-d1
            done: true
            desc: docs/design/m5-joint-2d-tuning-and-benchmarks.md, crates/graphula-core/src/tune2d.rs (exact 2D separating-hyperplane arrangement via Sutherland-Hodgman splitting, centroid evaluation, optimal_area_fraction, (FPR, Recall) Pareto frontier), render_tune_2d_html in html.rs, direct scalar PointCtx evaluator in engine.rs, linear-time UTF-8 string scanner in graphula-ir/src/json.rs
        acceptance:
          - id: M5.1-a1
            met: true
            check: cargo test --workspace (19/19) proves exact 2D area conservation (7500), F1=1 optimum (TP=8, FP=0, TN=10, FN=0), direct eval_point witness parity on all 22 polygons, scalar-vs-PWA eval parity, fail-closed max_cells overflow rejection, and zero-CDN 2D SVG heatmap rendering (2026-12-01)
            method: unit
      - id: M5.2
        title: CLI tune2d, C/WASM/Python FFI parity, deterministic release throughput benchmark, and M5 acceptance gate
        status: done
        deliverables:
          - id: M5.2-d1
            done: true
            desc: crates/graphula-cli/src/m5.rs (graphula tune2d), crates/graphula-ffi (graphula_tune2d_json, graphula_wasm_tune2d, export_html mode tune2d, include/graphula.h), bindings/python/graphula.py (ffi.tune2d with strict float rejection), hack/bench.sh, and hack/acceptance/m5.sh
        acceptance:
          - id: M5.2-a1
            met: true
            check: hack/acceptance/m5.sh proves CLI tune2d exact area conservation (7500), optimal plateau fraction (5329/136125), direct CLI eval parity across all 20 records, zero-CDN 2D SVG heatmap, Python FFI tune2d + float rejection, compiled C ABI test (-Wall -Wextra -Werror), fail-closed --max-cells overflow, and infeasible exit code 2; sh hack/bench.sh verifies release throughput across all 5 workloads (2026-12-01)
            method: e2e
---

# Graphula Delivery Ledger

This document is the authoritative delivery ledger for Graphula. Milestone proofs are mapped in [hack/acceptance/phases.json](../hack/acceptance/phases.json) and executed through [hack/ci.sh](../hack/ci.sh).

## Evidence log

- **2026-12-01 (M5 complete — exact 2D joint parameter tuning, heatmap explorer & release throughput benchmarks):** Added `tune_2d` (exact 2D convex-polygon separating-hyperplane arrangement, interior centroid witness evaluation, exact `optimal_area_fraction`, and `(FPR, Recall)` Pareto frontier), zero-CDN interactive 2D SVG heatmap `render_tune_2d_html`, direct exact scalar `PointCtx` evaluator in `engine.rs`, linear-time JSON string scanner in `graphula-ir`, `graphula tune2d` CLI, `graphula_tune2d_json` / `graphula_wasm_tune2d` / `export_html(mode="tune2d")` C/WASM FFI, Python `ffi.tune2d(...)` with strict float rejection, deterministic release throughput benchmark `hack/bench.sh`, and `hack/acceptance/m5.sh`. On `fixtures/brand-impersonation.json` (`impersonation_threshold × visual_weight`), exact 2D tuning finds 11 separating lines -> 22 convex polygons conserving exact area `7500`, isolating the unique `F1 = 1` (`TP=8, FP=0, TN=10, FN=0`) optimal polygon `#C5` covering exact area fraction `5329/136125` (`3.91%`) with centroid witness `(3364/55, 94300/1089)`. `sh hack/ci.sh` GREEN (19/19 unit tests, `m0.sh`..`m5.sh` PASS) and `sh hack/bench.sh` GREEN (50k+ rows/sec via Python release FFI batch).

- **2026-11-30 (M4 complete — exact calibration, continuous 1D tuning, plain-English explainability & Python SDK):** Added `calibrate` (exact rational confusion matrix, branch blame, error-margin forensics, `--compare`), `tune` (exact continuous 1D threshold & feature-weight event-line sweep with exact `(FPR, Recall)` Pareto frontier and zero-CDN `--html` step curves), `explain` (plain-English decision cards & stability verdicts), 7 new C/WASM FFI endpoints, zero-dependency Python `GraphBuilder` DSL rejecting floats fail-closed, and the clean-room synthetic `fixtures/brand-impersonation*.json` pack. `sh hack/ci.sh` GREEN (17/17 unit tests, `m0.sh` + `m1.sh` + `m2.sh` + `m3.sh` + `m4.sh` PASS).

- **2026-11-30 (M3 complete — production UX & clean-room web categorization pack):** Added human decimal+exact formatting, `--step` verified attained counterfactuals, `rank-axes` multi-signal sensitivity radar, deterministic `batch [--compare]` corpus migration auditing, true 1D SVG piecewise-linear curve + cliff markers & 2D flip-arrow overlays in `export-html`, `graphula_rank_axes_json` C/Python/WASM FFI, and the clean-room 8-signal `fixtures/web-categorization*.json` pack. `sh hack/ci.sh` GREEN (16/16 unit tests, `m0.sh` + `m1.sh` + `m2.sh` + `m3.sh` PASS).

- **2026-11-30 (M2 complete + CraneQ witness alignment):** Added exact rational `--grid` discrete probing and optional `engine_revision` to `graphula.witness/v1`, aligned `fixtures/craneq-parity.json` & stub to Lean's verbatim `unresolved` strings and `Framework.lean` context gating, and completed M2 (`optimize`, `optimize2d`, `flip`, `flip2d`, `transition`, `export-html`, `crates/graphula-ffi` C/Python/WASM ABI, `fixtures/us-tax-2025.json`). `sh hack/ci.sh` GREEN (15/15 unit tests, `m0.sh` + `m1.sh` + `m2.sh` PASS).
- **2026-11-29 (M1 hardened after cross-track review):** Enforced mandatory `unit` parity (`usd_cents` vs `usd`, zero implicit conversion) on both sides of `graphula.witness/v1`, aligned `fixtures/craneq-parity.json` to `usd_cents` for `PropertyBasis` and `usd` for `Section63`, added `--inject-unit-bug` check to `m1.sh`, added fail-closed 2D cell-limit and bilinear tests, and ran the 8-hyperplane prime-slope `i128` stress spike (30 regimes, 50 adjacencies, `max_vertex_den=1,909,809`, checked LCM area-sum overflow cleanly trapped). `sh hack/ci.sh` GREEN (11/11 unit tests, `m0.sh` + `m1.sh` PASS, `m2.sh` skeleton unmet).
