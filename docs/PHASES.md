---
repo: graphula
schema: phases/v1
current_phase: M12-complete
updated: 2026-12-29
updated_by: v0.3.1 patch release shipping M12 §3.6 open-cell RegionTracker, release archive packager & workflow, and fail-closed tag-provenance guard (superseding the post-tag v0.3.0 macOS binary archive). M10.2 remains blocked on an external witness runner; M12 proposal 3.4 remains open.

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
            check: cargo test -p graphula-core proves exact (64, 72] threshold tuning on the synthetic in-test alert graph with direct eval_point parity on every witness, exact feature-weight tuning (25, 100], branch blame, near-miss vs override-locked explainability, zero-CDN tune HTML, and float JSONL rejection (2026-11-30)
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

  - id: M6
    title: Randomized differential harness over generated formula graphs
    status: done
    completed: 2026-12-02
    depends_on:
      - M5
    design: docs/DESIGN.md §7 (M6), docs/design/m6-randomized-differential-harness.md
    subphases:
      - id: M6.0
        title: Both evaluators agree on a boolean condition whose later operand is not determined (finding R12)
        status: done
        deliverables:
          - id: M6.0-d1
            done: true
            desc: spec/graphula-v1.md states how conditions propagate outcomes, the regime engine evaluates and/or left to right in 1D and 2D as the point evaluator does, and crates/graphula-core/tests/condition_agreement.rs pins the reproduction
        acceptance:
          - id: M6.0-a1
            met: true
            check: cargo test -p graphula-core --test condition_agreement passes over both boolean operators, two sweep windows and the 1D and 2D engines (4/4 passing, 2026-12-01)
            method: integration
      - id: M6.1
        title: Seeded generator, reference interpreter written from spec/graphula-v1.md, and the 1D properties
        status: done
        deliverables:
          - id: M6.1-d1
            done: true
            desc: spec/graphula-v1.md states how expressions propagate outcomes, crates/graphula-core/tests/support holds SplitMix64 draws, the graph generator and the reference interpreter, and crates/graphula-core/tests/differential_1d.rs checks properties P1 to P6
        acceptance:
          - id: M6.1-a1
            met: true
            check: cargo test -p graphula-core --test differential_1d passes P1 to P6 on the fixed seeds with the regime engine, eval_point and the reference interpreter in exact agreement, and every generated graph with a non-affine node is refused with NonAffineSweep (2000 cases and one pinned seed, 58502 points, 410204 comparisons, 234 graphs with a non-affine node refused, 2026-12-01)
            method: integration
      - id: M6.2
        title: 2D and tuning properties over generated graphs and labeled corpora
        status: done
        deliverables:
          - id: M6.2-d1
            done: true
            desc: spec/graphula-v1.md states the 2D contract of finding R13, crates/graphula-core/tests/differential_2d.rs checks P7 to P9, crates/graphula-core/tests/differential_tune.rs checks P10 and P11, and crates/graphula-core/tests/differential_tune2d.rs checks P12 and P13, with a labeled-corpus generator in tests/support
        acceptance:
          - id: M6.2-a1
            met: true
            check: cargo test -p graphula-core --test differential_2d --test differential_tune --test differential_tune2d passes P7 to P11 on the fixed seeds and P12 and P13 with the accounting the design gives for cells whose witness is not in general position, with exact area conservation, brute-force confusion counts at every drawn point in general position, and printed counts of the points and cells set aside (2D sweeps with 1500 cases and one pinned seed, 4001 regimes, 203471 comparisons and 35 points set aside; 1D tuning with 300 cases and one pinned seed and 3465 tuples recomputed; 2D tuning with 200 cases, 967 cells and none set aside, plus two pinned seeds that set aside 1 and 7 cells; 2026-12-01). Since M7.1 the 2D tuning test sets no cell aside, as the M7.1 entry of the evidence log records
            method: integration
      - id: M6.3
        title: Proof that the harness can fail, reproduction from a seed, and the soak run
        status: done
        deliverables:
          - id: M6.3-d1
            done: true
            desc: mutant reference interpreter with one comparison flipped, seed and graph dump on failure, hack/soak.sh, and hack/acceptance/m6.sh, which also exports the sources of the tag v0.1.0 to a temporary directory, copies the harness into them and runs it there
        acceptance:
          - id: M6.3-a1
            met: true
            check: hack/acceptance/m6.sh passes the fixed-seed run, fails the mutant reference on P3, reproduces one case from its printed seed, prints a case count per operator with none at zero, shows the tests of M6.0 and the pinned seeds failing against the v0.1.0 sources, and completes sh hack/soak.sh at the case count that script fixes (31 operators and predicates drawn in each sweep test; the wrong reference reproduced from its seed; 4 of 4 M6.0 tests and 3 of 3 pinned seeds failing against v0.1.0; soak at 5000 and 500 cases; 2026-12-01)
            method: e2e
      - id: M6.4
        title: The outcome of and/or does not depend on the order of the operands
        status: done
        deliverables:
          - id: M6.4-d1
            done: true
            desc: spec/graphula-v1.md states the rule (an operand that settles decides, the precedence of the specification applies across all operands otherwise, a settled condition cites one settling operand so that a guard that cites nothing prunes the others, and a refusal in a pruned operand is dropped), the point evaluator and the 1D and 2D regime engines follow it through one shared step, the reference interpreter follows it for outcomes, crates/graphula-core/tests/condition_agreement.rs restates the tests of M6.0 for every order of the operands, and crates/graphula-core/tests/condition_order.rs checks properties O1 to O5 on generated graphs
        acceptance:
          - id: M6.4-a1
            met: true
            check: cargo test -p graphula-core passes with the three evaluators agreeing on generated graphs under the new rule and with O1 to O5 holding for every node of a generated graph that reads an and/or when the operands are reversed and rotated, and hack/acceptance/m6.sh shows the hand-written tests and properties O1 and O4 failing against the v0.1.0 sources (16 of 18 hand-written tests failing there and the two that state what v0.1.0 also did passing; 2155 atlases of one parameter and 1166 pairs of atlases of two parameters compared; active branches and citations compared with the point evaluator at 7381 points and 1826 witnesses; left to right answers the two orders differently in 39 of the 2155; 2026-12-02)
            method: integration

      - id: M6.5
        title: The point evaluator settles a condition without copying its operands
        status: done
        deliverables:
          - id: M6.5-d1
            done: true
            desc: the point evaluator folds the operands of an and/or as it evaluates them and moves the operand it keeps (settle_owned in crates/graphula-core/src/pwa.rs), where it collected them in a list and copied the one it kept with its branches and citations; no output changes
        acceptance:
          - id: M6.5-a1
            met: true
            check: cargo test -p graphula-core passes with settle_owned equal to settle_step on 1800 pairs of operands, with the three evaluators still agreeing on generated graphs and with O1 to O5 still holding, and the output of graphula batch on 1,000,000 generated records is equal byte for byte before and after
            method: integration

  - id: M7
    title: 2D tuning that carries confusion counts across the arrangement's dual graph
    status: done
    completed: 2026-12-02
    depends_on:
      - M6
    design: docs/DESIGN.md §7 (M7), docs/design/m7-arrangement-dual-graph-tuning.md
    subphases:
      - id: M7.1
        title: Tracer bullet, owner entries and a breadth-first walk over an explicit dual graph on the M5 cell construction
        status: done
        deliverables:
          - id: M7.1-d1
            done: true
            desc: owner entries per separating line, dual graph keyed by shared cell edges, one classification of the corpus from regime classes, delta walk with the conservative check on unused edges, report counters, and the M5 evaluation loop retained in crates/graphula-core/src/tune2d.rs as a public, undocumented reference for the integration test
        acceptance:
          - id: M7.1-a1
            met: true
            check: cargo test -p graphula-core --test tune2d_paths proves on the labeled fixture corpus and on the M6 generated corpora that each difference between the counts of the walk and of the retained M5 path that the test can decide is explained by an M5 witness on a locus of finding R13, that the reports are equal otherwise in every field but the counters, and that counters.record_classifications equals evaluated_records with counters.point_evaluations at zero (136 fixture cases and 200 generated cases compared with no cell differing; 8 of 8 cells differing on the two seeds pinned for R13, each on a locus and none undecided; 2026-12-01)
            method: integration
      - id: M7.2
        title: Steel thread, plane-sweep construction whose own state is linear in the number of lines
        status: done
        deliverables:
          - id: M7.2-d1
            done: true
            desc: sheared plane sweep with exact event ordering and grouped handling of several lines through one point, streamed cells, a listing limit separate from the fail-closed cell budget, and the seeded corpus generator of hack/bench.sh extended to corpora of increasing size that print the counters
        acceptance:
          - id: M7.2-a1
            met: true
            check: cargo test -p graphula-core --test tune2d_paths proves the sweep and the M7.1 path return equal reports wherever both run, apart from the counters, with counters.peak_active_cells at most the number of lines plus one and counters.peak_queued_events at most three times the number of lines plus twelve, and sh hack/bench.sh completes its largest generated corpus (136 fixture cases, 200 generated cases and 39 dense arrangements of up to 128 lines compared with the walk and equal; at most 76 cells crossed at once and 195 points queued; the benchmark completes 3200 records with 1606 lines and 291761 cells; 2026-12-01)
            method: e2e
      - id: M7.3
        title: Regions of constant classification and boundaries labeled with the records that change class
        status: done
        deliverables:
          - id: M7.3-d1
            done: true
            desc: union-find over cells across phantom edges in crates/graphula-core/src/regions2d.rs, regions in the report with tuple, exact area, piece count and labeled neighbor boundaries, selection by region, the same region entries and counters from the CLI and the C interface (which the Python binding and the WASM entry point return), and the region named and outlined in the HTML export
        acceptance:
          - id: M7.3-a1
            met: true
            check: hack/acceptance/m7.sh proves region areas sum exactly to the box area, each region's tuple equals the tuple built from regime classes at a point inside it, and no two regions sharing an edge have the same class for every record (from the CLI's JSON with exact fractions on 34 pairs of parameters of the labeled fixture, 839 cells in 465 regions and 1388 boundaries equal to the records whose class differs; and in cargo test -p graphula-core --test tune2d_paths against classes the test recomputes, 19615 cells in 14776 regions over 412 cases, with 52574 boundaries compared; 2026-12-02)
            method: e2e
      - id: M7.4
        title: Cross-cell sums that cannot overflow
        status: done
        deliverables:
          - id: M7.4-d1
            done: true
            desc: wide exact accumulator in crates/graphula-ir used for the sum over cells that a report takes, the area of the optimal plateau, with comparison of such sums implemented for the regions of M7.3, and reported as an exact rational string when the result exceeds i128
        acceptance:
          - id: M7.4-a1
            met: true
            check: cargo test -p graphula-core --test tune2d_paths proves that a stress case in which a partial sum of cell areas overflows i128 under the M5 summation returns the exact total, the box area, where the M5 path returns RationalError::Overflow (25 of 40 generated arrangements of 14 and 22 lines are such cases, and in the other 15 every path sums the plateau; in 22 the sum of tune_2d itself went on in wide integers; the cell areas sum to the box modulo five primes in all 40; 2026-12-01)
            method: integration

      - id: M7.5
        title: A cell that is a region by itself costs what a cell cost before regions
        status: done
        deliverables:
          - id: M7.5-d1
            done: true
            desc: a region handed over carries its largest cell as the selection scored it when the sweep line left the cell, so no cell is scored twice; the tracker in crates/graphula-core/src/regions2d.rs keeps a record only for a set of cells that an edge has joined and one 32-bit entry for every cell behind the sweep line; no report changes
        acceptance:
          - id: M7.5-a1
            met: true
            check: cargo test -p graphula-core passes with a cell scored once whether or not it is a region by itself, with no record held for a cell that no edge joined, and with the totals of tests/tune2d_paths.rs unchanged; hack/acceptance/m7.sh and hack/bench.sh pass, and the tune2d reports of the two largest corpora measured are equal byte for byte before and after
            method: integration

  - id: M8
    title: Margin of a tuned region and its performance on records it did not see
    status: done
    completed: 2026-12-06
    depends_on:
      - M7
    design: docs/DESIGN.md §7 (M8), docs/design/m8-margin-and-held-out-evidence.md
    subphases:
      - id: M8.1
        title: Max-margin witness and a minimum-margin constraint in 1D and 2D
        status: done
        deliverables:
          - id: M8.1-d1
            done: true
            desc: docs/design/m8-margin-and-held-out-evidence.md, WideRational exact field arithmetic in crates/graphula-ir/src/wide.rs, exact normalized box margin and 2D max-margin solver in crates/graphula-core/src/margin.rs (3D->2D->1D LP + canonical ridge centroid + exact disjunctive branch-and-bound for non-convex unions/holes + 1D interval edge cancellation across T-junctions), margin-first region tie-breaking, and --min-margin constraint on tune and tune2d across CLI, FFI, Go SDK, and Python
        acceptance:
          - id: M8.1-a1
            met: true
            check: hack/acceptance/m8.sh and cargo test -p graphula-core --test m8_margin_and_heldout prove on all labeled fixture pairs and 60 M6 generated 2D cases that the reported max-margin witness has exact box margin >= every M5 witness and >= every point of a fixed grid drawn inside the region, strictly beats the M5 centroid on brand-impersonation (73/1113 on the fixture; 353/5288 vs 1801/57575 on the generated corpus), and exits 2 when --min-margin is infeasible (2026-12-06)
            method: e2e
      - id: M8.2
        title: Held-out and k-fold evaluation with the exact intersection of per-fold optimal sets
        status: done
        deliverables:
          - id: M8.2-d1
            done: true
            desc: crates/graphula-core/src/validation.rs (--held-out EvalSummary matching eval_point/calibrate, deterministic i % k --folds k-fold CV, exact Consensus1D interval intersection and exact Consensus2D Sutherland-Hodgman polygon intersection with max-margin witness), wired with full JSON/text parity across CLI, C/WASM FFI, Go SDK (bindings/go), and Python (bindings/python/graphula.py)
        acceptance:
          - id: M8.2-a1
            met: true
            check: hack/acceptance/m8.sh proves held-out counts and exact rational metrics equal graphula calibrate at the witness on the held-out file in 1D and 2D, and proves reported 1D and 2D 5-fold consensus sets equal the exact intersection of per-fold optimal sets computed from separate CLI invocations, with FFI/Python and Go SDK parity (2026-12-06)
            method: e2e
      - id: M8.3
        title: Case study rewritten on a generated corpus with a held-out split
        status: done
        deliverables:
          - id: M8.3-d1
            done: true
            desc: hack/generate_brand_corpus.py (deterministic zero-float integer JSONL generator) and docs/case-study-pareto-wall.md rewritten around the 120-record train / 80-record held-out split reporting baseline calibration, threshold Pareto wall (empty 5-fold consensus), visual_weight breakthrough, and 2D joint region margin + held-out + 5-fold consensus
        acceptance:
          - id: M8.3-a1
            met: true
            check: hack/acceptance/m8.sh verifies byte-for-byte determinism and zero floats in hack/generate_brand_corpus.py and asserts all 53 verified numerical figures and exact tokens in docs/case-study-pareto-wall.md (2026-12-06)
            method: e2e

  - id: M9
    title: Exact line search along any direction through any number of parameters
    status: done
    completed: 2026-12-10
    depends_on:
      - M6
    design: docs/design/m9-exact-line-search.md
    subphases:
      - id: M9.1
        title: Exact 1D sweep along a rational direction
        status: done
        deliverables:
          - id: M9.1-d1
            done: true
            desc: docs/design/m9-exact-line-search.md, discretize_line/tune_line/box_line_bounds in graphula-core, and --direction/--origin on graphula tune (plus FFI/Go/Python parity) making multiple parameters affine in one sweep variable and failing closed with NonAffineSweep when two active parameters are multiplied
        acceptance:
          - id: M9.1-a1
            met: true
            check: cargo test -p graphula-core --test differential_tune verifies 100 coordinate-direction parity cases (origin=0 and shifted) against tune_1d, 200 generated multi-parameter directional sweeps passing properties P10 and P11, and 57 bilinear NonAffineSweep refusals (2026-12-10)
            method: integration
      - id: M9.2
        title: Deterministic descent built from exact line searches, ending with a stated certificate
        status: done
        deliverables:
          - id: M9.2-d1
            done: true
            desc: crates/graphula-core/src/descent.rs, graphula descent CLI subcommand, C/WASM FFI graphula_descent_json, Go Client.Descent, Python GraphulaFFI.descent, and four-parameter synthetic pack fixtures/multi-signal-scoring.json + fixtures/multi-signal-scoring-labeled.jsonl
        acceptance:
          - id: M9.2-a1
            met: true
            check: hack/acceptance/m9.sh proves on fixtures/multi-signal-scoring.json (4 parameters) that every accepted descent step equals a standalone tune --direction line search, the directional optimality certificate holds at final_point across every searched direction, and identical seeds produce byte-identical paths (2026-12-10)
            method: e2e
      - id: M9.3
        title: The documented limit
        status: done
        deliverables:
          - id: M9.3-d1
            done: true
            desc: DESCENT_SCOPE_LABEL ("optimal along the searched directions (not a global optimum over >2 parameters)") in every descent text and JSON report, and explicit O(n^d) global-optimum boundary statements in docs/user/limitations.md and docs/user/concepts.md
        acceptance:
          - id: M9.3-a1
            met: true
            check: hack/acceptance/m9.sh asserts the scope label in both JSON and text descent reports and verifies the exactness/O(n^d) limit statements in docs/user/limitations.md and docs/user/concepts.md (2026-12-10)
            method: e2e

  - id: M10
    title: Cited reference pack verified against a live external oracle
    status: blocked
    depends_on:
      - M6
    design: docs/design/m10-cited-reference-pack.md
    subphases:
      - id: M10.1
        title: A domain pack in which every figure cites its published source
        status: done
        deliverables:
          - id: M10.1-d1
            done: true
            desc: docs/design/m10-cited-reference-pack.md, a fixture pack built from published figures with a citation on every node and constant, its exact atlas with a citation on every regime, and a sentence in AGENTS.md rule 5 saying that published reference figures are not personal records and that the scenarios evaluated against them stay synthetic
        acceptance:
          - id: M10.1-a1
            met: true
            check: hack/acceptance/m10_1_check.py (invoked by hack/acceptance/m10.sh) proves every node and constant in fixtures/cited-reference-pack.json carries a citation and the atlas reproduces fixtures/cited-reference-pack-witnesses.json, each witness with its source (2026-12-11)
            method: e2e
      - id: M10.2
        title: Differential verification against a compiled external rule engine
        status: blocked
        blocked_on: an external engine exposing a graphula.witness/v1 runner; M1.2 verifies against a stub
        deliverables:
          - id: M10.2-d1
            done: false
            desc: graphula verify and graphula probe run against a compiled external engine for the M10.1 pack, with the engine revision recorded in the evidence log
        acceptance:
          - id: M10.2-a1
            met: false
            check: graphula verify --oracle passes every witness of the M10.1 pack against the compiled engine and fails on an injected one-unit discrepancy
            method: manual
      - id: M10.3
        title: A boundary that a fixed grid misses
        status: done
        deliverables:
          - id: M10.3-d1
            done: true
            desc: exact fixed-grid vs. exact-atlas comparator (hack/acceptance/m10_grid_miss.py) wired into hack/acceptance/m10.sh on the M10.1 pack
        acceptance:
          - id: M10.3-a1
            met: true
            check: hack/acceptance/m10.sh invokes hack/acceptance/m10_grid_miss.py to prove two skipped-regime misses (Saver's $10,000 grid over [0, 40000] and Roth $1,000 grid over [160000, 161000]), one sub-grid rational threshold miss (Roth $1 grid over [160570, 160573] missing 1124000/7 inside (160571, 160572) confirmed by 2247997/14 vs. 1124002/7), and a passing negative control (Saver's [20000, 30000] at delta 1000 exiting non-zero) (2026-12-12)
            method: e2e

  - id: M11
    title: Lineage and the v0.2.0 release
    status: done
    completed: 2026-12-14
    depends_on:
      - M8
      - M9
    design: docs/DESIGN.md §7 (M11)
    subphases:
      - id: M11.1
        title: Lineage page separating established technique from what Graphula adds
        status: done
        deliverables:
          - id: M11.1-d1
            done: true
            desc: docs/lineage.md covering discretization and tuning, with each citation recording where and when it was checked against its source (2026-12-11), linked from docs/DESIGN.md §1
        acceptance:
          - id: M11.1-a1
            met: true
            check: every citation on the page (S1-S11) names its source and the date it was checked (2026-12-11), and maintainer @veronaimars completed read-through verification on 2026-12-13
            method: manual
      - id: M11.2
        title: One plain sentence saying what the tool does, and refreshed limitations
        status: done
        deliverables:
          - id: M11.2-d1
            done: true
            desc: README.md and docs/user/README.md open with one sentence a reader new to the project can follow, and docs/user/limitations.md matches shipped M0-M11 behavior (including M6-M9 and M10.1/M10.3). The hosted landing on gh-pages is a separate branch and stays unchanged
        acceptance:
          - id: M11.2-a1
            met: true
            check: hack/acceptance/m11.sh reproduces every limitation listed and runs every command shown in README.md as written (2026-12-13; re-verified at tag v0.2.0 on 2026-12-14)
            method: e2e
          - id: M11.2-a2
            met: true
            check: maintainer @veronaimars (who did not author the sentence) confirmed on 2026-12-13 that a reader new to the project can say from the opening sentence what the tool does
            method: manual
      - id: M11.3
        title: Tagged release v0.2.0
        status: done
        deliverables:
          - id: M11.3-d1
            done: true
            desc: workspace version 0.2.0, CHANGELOG.md [0.2.0], annotated git tag v0.2.0 (tag object 0d65ce630e6553712129ea9ebab55af9df1839c8 -> commit 8bef9a6924319bdfc0e3db27f1522b070db25a15) on main, and GitHub Release v0.2.0
        acceptance:
          - id: M11.3-a1
            met: true
            check: hosted CI run 49307232129 (ubuntu-latest 5m3s, macos-latest 6m29s), local sh hack/bench.sh, and local sh hack/acceptance/m11.sh all passed at tagged commit 8bef9a6924319bdfc0e3db27f1522b070db25a15 (2026-12-14)
            method: e2e

  - id: M12
    title: Throughput of batches, bounded reports, multi-D local-cell parity, and v0.3.0 release
    status: done
    completed: 2026-12-28
    depends_on:
      - M11
    design: docs/design/m12-throughput-and-bounded-reports.md
    subphases:
      - id: M12.1
        title: Indexed EvalPlan (§3.3), streaming batch --jsonl (§3.1), and multi-core --jobs N (§3.2)
        status: done
        deliverables:
          - id: M12.1-d1
            done: true
            desc: crates/graphula-core/src/plan.rs (EvalPlan + EvalScratch + IdSet + iterative chain unwinding, hoisted across batch/set_axis/calibrate/omissions/tune2d), streaming batch --jsonl with stdlib worker threads (--jobs 1..256, byte-identical output, O(1) memory, BrokenPipe cancellation), Go SDK BatchStream + BatchOptions.Jobs, and spec/graphula-v1.md §6
        acceptance:
          - id: M12.1-a1
            met: true
            check: cargo test -p graphula-core --test m12_eval_plan, cargo test -p graphula-cli --test batch_stream_cli, CGO_ENABLED=0 go test ./..., and python3 -B hack/bench_m12.py (10k-rule CLI eval 67.34 ms; 100k streaming batch --jobs 1 3.56 MB RSS / --jobs 8 71.07 ms, 1.41M rec/s, 10.98 MB RSS) (2026-12-28)
            method: e2e
      - id: M12.2
        title: Sparse branch mode --fired-only (§3.7) and bounded tune2d border witness lists (§3.5)
        status: done
        deliverables:
          - id: M12.2-d1
            done: true
            desc: --fired-only across eval/batch/FFI/Go/Python omitting non-firing tag_if :off branches; bounded RegionBoundary2D.changes (default max_border_records=16, exact changes_count, --max-border-records / --all-border-records, O(E*K) sweep RAM with full-set FNV-1a cross-edge verification); spec/graphula-v1.md §6-§7 and hack/bench_m12.py §3.5/§3.7 workloads
        acceptance:
          - id: M12.2-a1
            met: true
            check: hack/acceptance/m7.sh, hack/acceptance/m12.sh, and python3 -B hack/bench_m12.py (1k-rule sparse batch 29.9x smaller output & 4.26x faster; 25k-record 400-cell tune2d 119.75 MB -> 3.55 MB JSON & 1,127 MB -> 188 MB RSS) (2026-12-28)
            method: e2e
      - id: M12.3
        title: Multi-D local-cell parity, set-valued cliffs/explain, simple_witness, --help, and v0.3.0 release
        status: done
        deliverables:
          - id: M12.3-d1
            done: true
            desc: multi-D local-cell (--compact, --step-wall, set_axes) across core/CLI/C99/WASM/Python/Go + spec §5 + hack/acceptance/local_cell.sh, set-valued cliffs/explain, Stern-Brocot simple_witness, edge_strict, subcommand --help across 24 commands, workspace 0.3.0, CHANGELOG.md [0.3.0], hack/acceptance/m12.sh, and annotated tag v0.3.0 on main
        acceptance:
          - id: M12.3-a1
            met: true
            check: full sh hack/ci.sh (M0-M12 + 5b local_cell.sh + wasm32 + Go CGO_ENABLED=0 + DCO) and sh hack/bench.sh GREEN at v0.3.0 (2026-12-28)
            method: e2e
---

# Graphula Delivery Ledger

This document is the authoritative delivery ledger for Graphula. Milestone proofs are mapped in [hack/acceptance/phases.json](../hack/acceptance/phases.json) and executed through [hack/ci.sh](../hack/ci.sh).

## Open work

M6 to M11 shipped in `v0.2.0` (`8bef9a6924319bdfc0e3db27f1522b070db25a15`), M12 (§3.1, §3.2, §3.3, §3.5, and §3.7 of [docs/design/m12-throughput-and-bounded-reports.md](design/m12-throughput-and-bounded-reports.md), plus multi-D `local-cell` parity, set-valued `cliffs`/`local-cell`/`explain`, `simple_witness`, `edge_strict`, and subcommand `--help`) shipped in `v0.3.0`, and M12 §3.6 (open-cell-only region tracker behind the sweep line) plus tag-verified release archive packaging ships in `v0.3.1`. M10.2 remains blocked on an external `graphula.witness/v1` runner, and M12 proposal §3.4 (fixed-order condition short-circuiting) remains open by design. The `gh-pages` hosted landing lives on a separate branch.

- **Status words:** `done`, `active`, `open`, `blocked`. A subphase is `done` when its acceptance check passes under the command it names, and not before. A check marked `manual` passes when a maintainer records its result in the evidence log.
- **Two terms:** a *tracer bullet* is the thinnest end-to-end version of a slice, built to show that the path exists and expected to be replaced. A *steel thread* is the version that stays.
- **How to pick work:** take the lowest-numbered `open` subphase whose milestone dependencies are `done`, unless a later subphase removes a failure the earlier one would add, as M7.4 did for M7.3. M9 and M10 depend only on M6, which is done, so they can proceed beside M8.
- **Design first:** M6 and M7 have subsystem designs in [docs/design/](design/README.md). M8, M9 and M10 name a design document as their first deliverable; it is reviewed before the code it governs merges. M10.1's design is [docs/design/m10-cited-reference-pack.md](design/m10-cited-reference-pack.md).
- **Blocked:** M10.2 waits on something outside this repository. It does not hold the release; M11 depends on M8 and M9.

## Evidence log

- **2026-12-29 (`v0.3.1` patch release — M12 §3.6 & tag-verified release packaging):** Cut `v0.3.1` on `main` shipping M12 §3.6 (`aeeb5d1`: open-cell-only `RegionTracker` behind the `tune2d` sweep line), release archive packager & hosted workflow (`e2f5b44`, `a912e7b`, `790ae01`), and fail-closed `HEAD == refs/tags/v<VERSION>` provenance enforcement in `hack/package-release.sh` (addressing the `v0.3.0` macOS binary archive mismatch without silently replacing the published `v0.3.0` asset). Verified full `sh hack/ci.sh` GREEN before cutting annotated tag `v0.3.1`.

- **2026-12-28 (M12 complete & `v0.3.0` release cut on `main`):** Shipped M12 §3.1 (`batch --jsonl`), §3.2 (`--jobs N`), §3.3 (indexed `EvalPlan` + `EvalScratch` + iterative chain unwinding), §3.5 (bounded `tune2d` border witness lists, default `16`, exact `changes_count`, `O(E*K)` sweep memory via FNV-1a cross-edge digests), and §3.7 (`--fired-only` sparse branch mode), alongside multi-D `local-cell` parity (core, CLI, C99/WASM FFI, Python, Go SDK, `spec/graphula-v1.md` §5, `hack/acceptance/local_cell.sh`), set-valued `cliffs`/`local-cell`/`explain`, `WideRational::simplest_in_open_interval` (`simple_witness`), `edge_strict`, subcommand `--help` across all 24 CLI commands, and `"Pareto Wall"` → `"Pareto Frontier"` (`#76`). Added `hack/acceptance/m12.sh` to `hack/acceptance/phases.json`, bumped workspace to `0.3.0`, and promoted `CHANGELOG.md [0.3.0]`.
  - *Observed `python3 -B hack/bench_m12.py` (release, median of 3 runs, arm64 macOS, 2026-12-28):* 10,000-rule (20,000-node) CLI `eval --json` `67.34 ms` (`108.77 MB` RSS); 100,000-record `web-categorization.json` `batch` doc `--json` `623.33 ms` (`871.2 MB` RSS) vs streaming `--jsonl --jobs 1` `403.87 ms` (`3.56 MB` RSS, `244.7×` lower) and `--jsonl --jobs 8` `71.07 ms` (`1,407,053.6 rec/s`, `10.98 MB` RSS); 1,000-rule sparse `tag_if` batch (10k records, mean `16.47` matches/rec, `--jsonl --jobs 4`) full `442.97 ms` / `162.81 MB` (`16,280.6 B/rec`) / `51.11 MB` RSS vs `--fired-only` `104.05 ms` (`96,111.9 rec/s`, `4.26×` faster) / `5.44 MB` (`544.1 B/rec`, `29.9×` smaller) / `13.97 MB` RSS; 25,000-record listed `tune2d` (400 cells, 362 regions, 1,442 directed borders) `--all-border-records` `665.83 ms` / `119.75 MB` JSON / `1,127.31 MB` RSS vs default cap `16` `324.06 ms` / `3.55 MB` JSON (`33.7×` smaller) / `187.89 MB` RSS (`6.00×` lower) and cap `4` `314.64 ms` / `1.51 MB` JSON / `167.81 MB` RSS.
  - *Checked by.* Full `sh hack/ci.sh` (`M0`–`M12`, `5b local_cell.sh`, `wasm32`, Go `CGO_ENABLED=0`, DCO) and `sh hack/bench.sh` GREEN locally; M12 proposals §3.4 and §3.6 remain open and M10.2 remains blocked on an external `graphula.witness/v1` runner.

- **2026-12-14 (M11.3 complete: annotated tag `v0.2.0` and GitHub Release published from `main`):** Rebase-merged PR #70 onto `main` at `8bef9a6924319bdfc0e3db27f1522b070db25a15`, verified hosted CI run `49307232129` green on both `ubuntu-latest` (5m3s, job `151714857835`) and `macos-latest` (6m29s, job `151714858281`), cut and pushed annotated tag `v0.2.0` (tag object `0d65ce630e6553712129ea9ebab55af9df1839c8` -> commit `8bef9a6924319bdfc0e3db27f1522b070db25a15`), verified `sh hack/acceptance/m11.sh` (`[m11] PASS`) and `sh hack/bench.sh` directly at the tagged commit, published GitHub Release `v0.2.0`, and closed superseded PR #67 plus completed milestone slice issues #16–#22 and #24–#27 (`#23` M10.2 stays open).
  - *Observed `sh hack/bench.sh` at tag `v0.2.0` (`8bef9a69`).* `CLI batch` 10,000 records in 193.91 ms (51,569.2 rows/sec); `CLI calibrate` 2,000 records in 61.95 ms (32,282.0 rows/sec, 115 forensic errors); `CLI tune 1D` 200 records in 13.93 ms (14,359.7 rows/sec, 16 exact intervals); `CLI tune2d` 20 records in 5.33 ms (3,751.0 rows/sec, 22 exact polygons, F1=1); `Python ctypes ffi.batch` 10,000 records in 196.03 ms (51,011.5 rows/sec); `tune2d` scaling 3,200 records / 1,606 lines / 291,761 cells & regions / 566,582 shared edges / 0 phantom edges / 577,813 class changes / 3,200 records read / 0 point evals / 1,516 peak cells & regions / 1,584 peak queue in 1,292.20 ms.
  - *Checked by.* Hosted CI run `49307232129`, local `sh hack/acceptance/m11.sh` at `refs/tags/v0.2.0`, local `sh hack/bench.sh` at `refs/tags/v0.2.0`, and local `sh hack/ci.sh` on this post-tag ledger update.

- **2026-12-13 (M11.1 and M11.2 complete; `v0.2.0` release prepared for `main`):** Rebased the M11 lineage, opening-sentence, limitations, version `0.2.0`, changelog, and acceptance-gate work onto `main` (incorporating M10.1/M10.3 and the Markframe README layout), completed the two manual maintainer sign-offs, and verified local benchmarks and full `sh hack/ci.sh`. `M11.3` stays `active` until hosted CI passes on `main` and annotated tag `v0.2.0` is cut (then closes in a post-tag ledger update recording the tag SHA and hosted CI run).
  - *M11.1-a1 (maintainer read of lineage sources).* Maintainer `@veronaimars` reviewed all eleven citations (`S1`–`S11`) in `docs/lineage.md` (Gal & Nedoma 1972; Bemporad et al. 2002; Herceg et al. 2013 MPT3; Sutherland & Hodgman 1974; Edelsbrunner, O'Rourke & Seidel 1986; Bentley & Ottmann 1979; Merigoux et al. 2021 Catala; Fawcett 2006; Nocedal & Wright 2006; Boyd & Vandenberghe 2004; Kohavi 1995) and verified the separation between established methods and Graphula-specific additions.
  - *M11.2-a2 (maintainer confirmation of plain opening sentence).* Maintainer `@veronaimars` (not the sentence's author) confirmed the plain opening sentence in `README.md` and `docs/user/README.md` clearly explains what Graphula does without domain or geometry jargon; `docs/user/limitations.md` updated to cover `M0`–`M11` including `fixtures/cited-reference-pack.json` and `v0.2.0` packaging status.
  - *M11.3 (`v0.2.0` release prep checks).* `hack/acceptance/m11.sh` verifies workspace semver `>= 0.2.0` against `graphula version --json`, enforces annotated-tag + ancestor + `0.2.0` tree checks whenever `refs/tags/v0.2.0` exists, uses hermetic `GIT_CONFIG_GLOBAL=/dev/null` git calls, checks cross-OS private paths and `.yml`/`.yaml` workflows, and verifies non-vacuous region merging (`72` cells -> `23` regions across `51` phantom edges). Observed local `sh hack/bench.sh` results (`--release`, 2026-12-13): `CLI batch` 10,000 records in 223.55 ms (44,733.1 rows/sec); `CLI calibrate` 2,000 records in 70.97 ms (28,181.1 rows/sec, 115 forensic errors); `CLI tune 1D` 200 records in 14.67 ms (16 exact intervals); `CLI tune2d` 20 records in 6.02 ms (22 exact polygons, F1=1); `Python ctypes ffi.batch` 10,000 records in 219.48 ms (45,563.1 rows/sec); `tune2d` scaling 3,200 records / 1,606 lines / 291,761 cells / 291,761 regions / 566,582 shared edges / 0 phantom edges / 577,813 class changes / 3,200 records read / 0 point evals / 1,516 peak cells & regions / 1,584 peak queue in 1,457.63 ms.
  - *Checked by.* `sh hack/bench.sh` and `sh hack/ci.sh` (`M0`–`M11` PASS, DCO PASS) locally; `M11.3-a1` stays `met: false` until `.github/workflows/ci.yml` (`ubuntu-latest` and `macos-latest`) passes on the merged commit and annotated tag `v0.2.0` is cut. `gh-pages` hosted demo landing remains on its separate branch.

- **2026-12-12 (M10.3 complete; M10.1 pack compacted deterministically; M10.2 remains blocked):** Integrated `hack/acceptance/m10_grid_miss.py` (`--mode same-endpoints`, `--mode skipped-regime`, `--mode subgrid-boundary`; exact `fractions.Fraction`, zero floats) into `hack/acceptance/m10.sh`, flipped `M10.skeleton` to `false` in `hack/acceptance/phases.json`, and updated `hack/gen_cited_reference_pack.py` to emit `fixtures/cited-reference-pack.json` in deterministic hybrid JSON (873 nodes, 1,104,176 bytes, 6,734 lines, semantically identical, zero floats).
  - *M10.3 proofs verified in `hack/acceptance/m10.sh`.* (1) Saver's credit `--mode skipped-regime` on `[0, 40000]` `--delta 10000` proves `(20000, 30000)` skips `($23,000, $25,000]` (`$400`/`twenty_percent` at `$24,000`); (2) Roth IRA `--mode skipped-regime` on `[160000, 161000]` `--delta 1000` proves `(160000, 161000)` skips interior `$10` regimes (`[1120100/7, 1120250/7)` at `$460`); (3) Roth IRA `--mode subgrid-boundary` on `[160570, 160573]` `--delta 1` proves `1124000/7` lies strictly inside `($160,571, $160,572)` confirmed by `2247997/14 -> $210` and `1124002/7 -> $200`; (4) Negative control on Saver's `[20000, 30000]` `--delta 1000` exits non-zero because `$24,000` hits `($23,000, $25,000]`.
  - *Checked by.* `sh hack/acceptance/m10.sh` (`[m10] PASS`, exit `0`) and full `sh hack/ci.sh` (`[M10] PASS`, `==> [ci] GREEN`). M10 remains `status: blocked` overall because `M10.2` stays blocked on an external `graphula.witness/v1` runner.

- **2026-12-11 (M11 automated deliverables in tree; maintainer signoff and the tag still open):** The lineage page, the plain opening sentence on the in-repo landings, the limitations page, and `hack/acceptance/m11.sh` are in the worktree. The workspace version is `0.2.0` and `CHANGELOG.md` has a `[0.2.0]` section. The git tag `v0.2.0` was not created. The hosted landing on `gh-pages` was not edited.
  - *M11.1-d1.* `docs/lineage.md` separates established discretization and tuning technique from what Graphula adds. Each of the eleven citations names the source it was checked against on 2026-12-11. `docs/DESIGN.md` §1 links the page. M11.1-a1, the maintainer read of those sources, is not met.
  - *M11.2-d1 and M11.2-a1.* `README.md` and `docs/user/README.md` open with one plain sentence. `docs/user/limitations.md` matches the shipped M6–M9 behavior, including order-independent `and`/`or`, arrangement regions, box margin, `--min-margin`, `--held-out`, `--folds`, and directional `descent` with the stated \(O(n^d)\) limit. `hack/acceptance/m11.sh` is the end-to-end check, and `hack/acceptance/phases.json` marks M11 `skeleton: false`. M11.2-a2, a new-reader signoff of the sentence, is not met. The `gh-pages` landing is unchanged.
  - *M11.3.* Version and changelog notes are prepared. M11.3-d1 stays undone because the tag is part of that deliverable. M11.3-a1 (hosted runners and `sh hack/bench.sh` at the tagged commit) is not met.
  - *Checked by.* `sh hack/ci.sh` and `sh hack/bench.sh` on this worktree. That local run is not the hosted-runner check M11.3-a1 names, and it is not a check of a `v0.2.0` tag.

- **2026-12-11 (M10.1 complete: a 2024 statutory pack in which every figure cites its published source):** `fixtures/cited-reference-pack.json` (873 nodes) cites Rev. Proc. 2023-34 §3.01 Tables 1–4 and §3.15(1), Notice 2023-75, and the structural rules of 26 USC 1(j), 63(c)(2), 25B(a)–(b), 219(b)(5), 219(g)(2)(B)–(C), 219(g)(4), and 408A(c)(3). No crate changed. Scenarios in `fixtures/cited-reference-pack-witnesses.json` (68 witnesses) are synthetic. M10.2 stays blocked.
  - *Sweeps.* `magi` on `[0, 250000]` and `taxable_income` on `[0, 800000]`.
  - *Narrow boundaries.* Unmarried, under age 50, the Roth $200 floor starts at modified AGI `1124000/7` (between $160,571 and $160,572). The previous piece is $210 on `[$160,550, 1124000/7)`, and $0 begins at $161,000. The first $10 cut is `1022150/7`. Joint, under age 50, the floor starts at `1678000/7`. Married filing separately and not living apart, the full $7,000 lasts only below `100/7` and the floor starts at `68000/7`. The saver's-credit 20% band for all other filers is `($23,000, $25,000]`.
  - *Regime counts from `graphula atlas --json`.* Roth on `magi` `[0, 250000]`: 682 regimes unmarried under 50, 782 unmarried age 50, 682 joint under 50, 682 married filing separately under 50. Saver's credit: 4 regimes for unmarried, joint, and head of household. Ordinary income tax on `taxable_income` `[0, 800000]`: 7 regimes for each of the four tables. Basic standard deduction, unmarried, on `magi`: 1 regime.
  - *Checked by.* `python3 -I -B hack/acceptance/m10_1_check.py` (citation coverage, `graphula validate`, 68 witnesses via `eval --json` and `atlas --json`, and an independent recomputation of every regime midpoint on the sweeps above).

- **2026-12-10 (M9 complete: exact 1D directional line search, deterministic multi-parameter descent with optimality certificate, and documented $O(n^d)$ limit):** Bounds Assumption A3 from `docs/DESIGN.md` §3 across Rust core, CLI, C/WASM FFI, Go SDK, and Python bindings without approximation or external dependencies.
  - *M9.1 (Exact 1D sweep along a rational direction).* Authored `docs/design/m9-exact-line-search.md`, generalized `EvalCtx` in `crates/graphula-core/src/engine.rs` (`SweepBinding::Line`, `resolve_param_line`, `discretize_line`), added `box_line_bounds`, `line_point_at`, and `tune_line` (`TuneLineReport`) in `crates/graphula-core/src/calibrate.rs`, and added `evaluate_held_out_line` / `kfold_tune_line` in `crates/graphula-core/src/validation.rs`. Wired `--direction` and `--origin` on `graphula tune` (`crates/graphula-cli/src/m4.rs`), `graphula_tune_line_json` / `graphula_wasm_tune_line` in `graphula-ffi`, `Client.TuneLine` in `bindings/go/`, and `GraphulaFFI.tune_line` in `bindings/python/graphula.py`. Any product of two simultaneously swept parameters fails closed with `CoreError::NonAffineSweep`.
  - *M9.2 (Deterministic descent and certificate).* Implemented `crates/graphula-core/src/descent.rs` (`descent`, `DirectionPreset::Coordinate` / `CoordinateAndDiagonal`, pure integer `SplitMix64` multi-start seeding, exact standalone `tune_line` steps accepting strictly improving exact objective transitions only, and a directional optimality certificate checking every searched direction freshly at `final_point`, plus honest `max_iters_reached` and `infeasible` exit-2 states). Added `graphula descent` (`crates/graphula-cli/src/m9.rs`), `graphula_descent_json` / `graphula_wasm_descent`, `Client.Descent`, `GraphulaFFI.descent`, and clean-room 4-parameter synthetic fixture `fixtures/multi-signal-scoring.json` + `fixtures/multi-signal-scoring-labeled.jsonl`.
  - *M9.3 (Documented limit).* Embedded `DESCENT_SCOPE_LABEL` (`"optimal along the searched directions (not a global optimum over >2 parameters)"`) in every descent JSON and text report, and updated `docs/user/limitations.md` and `docs/user/concepts.md` to state that each 1D line and 2D slice is exact while global optimality over $>2$ parameters is not claimed due to $O(n^d)$ arrangement scaling.
  - *Checked by.* `cargo test -p graphula-core --test differential_tune` (100 coordinate-direction parity cases including shifted origins, 200 generated multi-parameter directional sweeps passing P10/P11 across 68,126 record evaluations, and 57 bilinear `NonAffineSweep` refusals, while keeping `m6.sh` `v0.1.0` compilation clean via default `line-search` feature), `cargo test -p graphula-core --lib descent::tests`, `cargo test -p graphula-ffi`, `CGO_ENABLED=0 go test ./...` (`TestM9TuneLineAndDescent`), `hack/acceptance/m9.sh` (verifying every accepted descent step equals a standalone `tune --direction` call on the 4-parameter pack, independent re-verification of all 16 searched directions at `final_point`, byte-for-byte seed determinism, `--held-out` parity with `calibrate`, FFI parity, and M9.3 scope/doc checks), and full `sh hack/ci.sh`.

- **2026-12-06 (M8 complete: exact normalized box margin, held-out & k-fold consensus, and generated-corpus case study):** Answers findings R7 (witness is not a margin) and R10 (tuned metrics are in-sample) from `docs/DESIGN.md` §3 across 1D and 2D tuning, CLI, C/WASM FFI, Go SDK, and Python bindings.
  - *M8.1 (Exact box margin & max-margin witness).* Added exact field arithmetic (`one`, `neg`, `abs`, `add`, `sub`, `mul`, `checked_div_wide`) to `WideRational` in `crates/graphula-ir/src/wide.rs` and implemented `crates/graphula-core/src/margin.rs`: 1D normalized box margin `width / (2 * span)` on `TuneInterval`, and exact 2D normalized box margin + max-margin witness on `TuneRegion2D` via Separating Axis Theorem $L_\infty$ distance (zero floats, zero square roots), 1D supporting-line interval cancellation (handling phantom splits, collinear merges, T-junctions, holes, and disconnected unions), an exact 3D->2D->1D `WideRational` LP with canonical optimal-ridge centroid, and exact disjunctive branch-and-bound for non-convex multi-cell regions and holes. Tied optimal regions now prefer larger `margin` before `area`, and `--min-margin` filters both 1D and 2D candidates (exiting `2` when infeasible, `1` when negative). Unlisted large sweeps (`cells_count > 2048`) prune non-winning cells with an $O(k)$ bounding-box upper bound before invoking the LP so M7.5 large-corpus throughput is preserved.
  - *M8.2 (Held-out evaluation & deterministic k-fold consensus).* Implemented `crates/graphula-core/src/validation.rs`: `--held-out <file.jsonl>` scores the held-out split at the exact reported witness (`best.witness` in 1D; `best_region.witness` in 2D) through `eval_point` with identical 3-valued semantics to `graphula calibrate`; `--folds <k>` partitions labeled records deterministically (`i % k`), reports per-fold train/val and aggregate out-of-fold metrics, and computes the exact geometric intersection of per-fold optimal sets (`Consensus1D` via exact interval intersection, `Consensus2D` via exact Sutherland-Hodgman polygon intersection + max-margin witness). Wired across `graphula-cli`, `graphula-ffi` (`include/graphula.h`), `bindings/go`, `bindings/python/graphula.py`, and zero-CDN HTML exports (`render_tune_html`, `render_tune_2d_html`).
  - *M8.3 (Deterministic generator & case study).* Added `hack/generate_brand_corpus.py` (`--seed 20261206 --train 120 --held-out 80`, pure integer JSONL, zero floats) and rewrote `docs/case-study-pareto-wall.md` around its train/held-out split: baseline v1 hits `F1=76.79%` train / `81.08%` held-out; 1D threshold tuning (`--max-fpr 0`) stalls at `48.00%` train recall / `53.13%` held-out recall with `0.70%` box margin and an empty 5-fold consensus; 1D `visual_weight` reaches `100.00%` F1 on both train and held-out with `12.95%` (`104/803`) box margin and exact 5-fold consensus `(59500/803, 100]`; 2D joint tuning finds optimal region `#R132` (`3.62%` of plane) where the M8 max-margin witness `(3171057/52880, 123375/1322)` achieves exact box margin `6.68%` (`353/5288`) — over 2.13× the M5 vertex centroid's `3.13%` (`1801/57575`) — with `100.00%` held-out F1 and exact 1-cell 5-fold consensus.
  - *Checked by.* `cargo test -p graphula-ir` (18 unit + 2 vector tests), `cargo test -p graphula-core` (including `margin::` unit tests on phantom diagonal splits, non-convex T-junction L-shapes, and regions with interior holes, `tests/m8_margin_and_heldout.rs` over all labeled fixture pairs + 60 M6 generated 2D cases, and `tests/tune2d_paths.rs` across 412 cases), `cargo test -p graphula-ffi` (10 unit tests), `CGO_ENABLED=0 go test ./...` (`TestTuneM8MarginHeldOutAndFolds`), `hack/acceptance/m8.sh` (asserting generator determinism, zero floats, `calibrate` parity, independent 5-fold 1D/2D intersection parity, FFI/Python parity, `--min-margin` exit `2`, and all 53 figures in `docs/case-study-pareto-wall.md`), and full `sh hack/ci.sh` + `sh hack/bench.sh` (3,200 records / 1,606 lines / 291,761 cells in 3,332 ms with unchanged work counts: 566,582 shared edges, 0 point evals, 1,516 peak active cells).

- **2026-12-02 (M7.5 complete: a cell that is a region by itself costs what a cell cost before regions):** On the largest corpus of `hack/bench.sh`, 3,200 records and 291,761 cells that are each a region, M7.3 made `tune2d` take 18% longer and 7.7 MB more at peak, and bought nothing there. A profile of the release build gave three causes, and each is removed with no report changed.
  - *What was wrong.* The selection scored the largest cell of every region a second time when the region was handed over: its area and every metric, computed again in exact arithmetic. The tracker put a record into an ordered map for every cell that opened and took it out at a join or when the cell's region was handed over. And it kept a number as wide as a pointer and a flag for every cell behind the sweep line, nine bytes on a 64-bit machine.
  - *What changed.* A piece handed to the tracker is the cell as the selection scored it, and a region handed over carries its largest piece, so nothing is scored again; the selection checks that the counts of that cell are the region's. A cell that no edge has joined to another has no record: when it closes it is a region by itself and is handed over at once. The entry of a cell behind the line is 32 bits, its parent in the forest and one bit that says it is closed.
  - *Measured.* Medians of nine runs of the release build on one laptop: 2.99 seconds and 27.8 MB at peak before M7.3, 3.52 seconds and 35.5 MB at M7.3, 3.08 seconds and 31.7 MB now. One change at a time: 3.20 seconds and 36.7 MB with a cell scored once, 3.04 seconds and 34.0 MB with no record for a cell that is never joined, 3.08 seconds and 31.7 MB with the 32-bit entry. The report of that corpus, and the 92,030,465-byte report of 25,000 records on 381 cells (the 87.77 MB of the entry on M7.3, which counts a megabyte as 1,048,576 bytes, as every figure in MB here does), are equal byte for byte before and after.
  - *Checked by.* Unit tests: a cell is scored once whether or not it is a region by itself, counted with a counter that exists only in test builds; a region whose largest cell differs from it in any one of the six counts is an error; a cell of a report that lists nothing keeps the number it opened under when that number is not zero; a cell that no edge joined leaves no record and is handed over with its key, its area and its count; the most sets open at once is counted across a join and across both kinds of handover; a closed cell stays closed when its path in the forest is shortened. The totals of `tests/tune2d_paths.rs` are unchanged, and `hack/acceptance/m7.sh` and `hack/bench.sh` pass.
  - *Able to fail.* Sixteen deliberate breakages of the tracker and the selection were tried against `cargo test -p graphula-core`, among them a region scored again, each of the three places where the count of open sets goes down, a closed flag lost when a path is shortened, and a record that starts with no open cell. All sixteen were caught. A second reader then tried forty-two of its own and three got through that matter: a chosen cell that loses its number, and two that weaken the check of the counts. The tests were strengthened and catch all three. The same reader reports having driven the old tracker and the new one through 160,000 random sequences of openings, edges and closings with every region, counter and error equal; that harness is not in the tree.
  - *Not done.* Three percent and 3.9 MB remain over the sweep without regions: four bytes per cell, the list of records the sweep makes for every edge, and the selection among regions. A sweep cannot number more than 2147483648 cells; the check for that is not exercised by a test. The list of records on a boundary of a listed report is still not capped.

- **2026-12-02 (M6.5 complete: the point evaluator settles a condition without copying its operands):** M6.4 made the point evaluator evaluate every operand of an `and` or an `or` unless one prunes. Measured against `v0.1.0` on the 10,000-record batch of its own benchmark, that took 15.4% longer through the CLI and 14.1% longer through the Python binding. Most of it was not the rule: the evaluator kept the operands in a list and combined them by copying the one it kept, with its sets of branches and citations.
  - *What changed.* The point evaluator folds the operands as it evaluates them and moves the one it keeps. `settle_owned` in `pwa.rs` gives what `settle_step` gives for two operands it owns. Where no operand settles it still copies the text of an outcome that is not determined, and it moves the second operand's branches and citations into the sets of the first. No output changes.
  - *Measured.* The 10,000-record batch of `hack/bench.sh` as `v0.1.0` generated it, each binary started once before it is timed, medians of fifteen runs on one laptop: `graphula batch --json`, 172.9 ms in `v0.1.0`, 199.6 ms at M6.4 and 181.1 ms now; `ffi.batch` through the Python binding, 173.8 ms, 198.3 ms and 180.8 ms. Of the other workloads of that benchmark, run nine times through the script, `calibrate` and `tune` moved by about one percent either way, and `tune2d` on the labeled fixture takes 4.95 ms where `v0.1.0` took 7.14 ms. Twenty-six commands of the acceptance gates of `v0.1.0`, run fifteen times each, have medians of 1.89 to 5.66 ms in `v0.1.0` and of 1.90 to 4.10 ms now. None takes more than 6.6% longer, on times that are mostly the start of the process.
  - *The benchmark was misleading.* `hack/bench.sh` builds the binary and then timed its first workload, the CLI batch, from the first start of that new file, which costs 200 to 300 ms on the laptop used here. Through the script the three builds read 394.2, 426.5 and 404.3 ms, which hid half of what M6.4 cost and half of how fast the path is. The script now starts the binary once before it times anything, and prints about 183 ms for that workload.
  - *Checked by.* A unit test compares `settle_owned` with `settle_step` on 1800 pairs of operands, every pairing of six outcomes and five sets of branches and citations for both kinds of condition. The properties of M6.4 over generated graphs still hold. The output of `graphula batch` on 1,000,000 generated records, 971,373,490 bytes, is equal byte for byte before and after.
  - *Able to fail.* Six deliberate breakages were tried: four of `settle_owned`, each caught by the comparison, and two of the fold in the point evaluator, each caught by the batch audit of the web-categorization fixture.
  - *Not done.* The batch is still 4.7% slower than `v0.1.0` through the CLI and 4.0% slower through the Python binding. That is the operands evaluation from left to right skipped, and it is the cost of the rule. `batch` still holds its whole input and its whole result in memory, about 10 KB for every record of the 1,000,000 measured, as it did in `v0.1.0`.

- **2026-12-02 (M7.3 complete, and M7 with it: 2D tuning reports its regions and chooses among them):** A separating line is extended across the whole box, so it also cuts cells that no record tells apart (finding R6). An edge between two cells is real when some record changes class across it and phantom when none does, and a region is a largest set of cells joined through phantom edges. `tune_2d` now finds the regions as its sweep goes, reports them, and chooses the best region where it chose the best cell.
  - *How.* The sweep numbers its cells and hands over each cell opening, each edge between two open cells with the records that change class on it, and each cell closing (`crates/graphula-core/src/sweep2d.rs`). `crates/graphula-core/src/regions2d.rs` joins two open cells on a phantom edge in a union-find forest, adds a closing cell to its set, and hands a set over as a finished region when its last open cell closes. A cell opens beside open cells only, so nothing can join a region after that, and the tracker holds the sums and the largest cell of the regions the sweep line is crossing only. Behind the line it keeps one number and one flag per cell, and what it holds for listing the regions it lets go once there are too many cells to list. Two partly summed regions that join add their areas with `WideSum::absorb`, new in `graphula-ir`.
  - *The report.* `regions_count`, `regions`, `best_region` and `optimal_regions_count`, with the counters `regions`, `phantom_edges` and `peak_open_regions`. A region gives its exact area, the number of its cells, its largest cell, its cells, and for each neighboring region the records whose class differs between the two with the class on each side. Regions are listed when the cells are, with at most 2048 cells; with more they are counted and chosen among. `best` is the largest cell of the best region, and a frontier point keeps the largest cell of its largest region; the plateau is unchanged. The CLI prints the region the optimum lies in and the records that change class at each of its borders, the C interface returns the same entries, taken from one function in `graphula-core`, and the HTML heatmap names and outlines the region.
  - *Checked by.* `tests/tune2d_paths.rs` compares the reports of the sweep, of the walk of M7.1 and of the counting of M5 whole, each finding the regions in its own way: the tracker, the owner entries on an explicit dual graph, and the class the point evaluator gives every record at the witness of every cell. The last is how the counting of M5 counts, so where one of its witnesses lies on a locus of R13 its regions follow its own counts, and the whole reports are compared only where no point evaluation is off its regime class; two seeds on which that matters are pinned. It also checks the regions of the sweep against classes it recomputes from each record's own atlas and shared edges it finds from the vertices: every cell in one region, one class per record throughout a region, two cells that share an edge in one region exactly when no class differs, every listed boundary equal to the records that differ, areas exact, the largest cell, and the selection. Totals of a default run: the fixture corpus, 136 cases, 3546 cells in 1478 regions, 72 cases with a region of several cells and at most 26 cells in one; the generated corpora, 200 cases, 967 cells in 641 regions; the dense arrangements, 39 cases, 8739 cells that are each a region; and arrangements made for this slice in which every line separates along one ray only, 37 cases of 6 to 128 lines, of which the largest has more cells than a report lists, 6363 cells in 3918 regions, and 36 cases with a region of several cells. 52574 boundaries were compared with the classes in all. `hack/acceptance/m7.sh`, a skeleton until now, repeats the properties from outside the tests: it reads the regions of the labeled fixture from the CLI for every pair of bounded parameters and checks them in Python with exact fractions, the classes coming from point evaluation through the C interface at the witness of every cell. 34 pairs were checked and 2 refused as not affine: 839 cells in 465 regions, 12 pairs with a region of several cells, 1388 boundaries equal to the records whose class differs. The gate also checks that the text report says what the JSON says, that the C interface returns the regions and counters the CLI prints, that the heatmap outlines the best region and lists it first on two pairs, one of them with a plateau larger than its best region, that a C program compiled with `-Wall -Wextra -Werror` reads two regions of four cells, that `hack/wide-vectors.py` prints the reference sums that are checked in, and that `hack/bench.sh` completes.
  - *What it shows on the fixture.* Tuning `login_form_score` with `domain_age_days` gives 72 cells in 23 regions, with 51 of 117 shared edges separating nothing. The optimal plateau was reported as 18 cells with one of them chosen; it is one region, with ten neighbors, and the report names the records that change class at each border. The cell chosen is the same one on this input.
  - *Able to fail.* Twenty-two deliberate breakages of the tracker, the selection and the sweep's edge reports were tried. Eighteen were caught at once. The four that survived led to three tests: a join of two regions that each hold a closed cell, with the edge given both ways round; a region whose area leaves `i128`; and the index of a cell of a report that lists none. A second reader then found more that survived, and each of these is caught now: the last three keys of the order among regions, by a test of regions that tie on objective and area; two wrong indices in a report that lists nothing, by a rewritten test in which the number a cell opened under, its place among the witnesses and the place of its region differ; and edges kept past the listing limit. The same reader found that the counting of M5 could fail on valid input, with two cells of one region counted differently where a witness lies on a locus; it now builds its regions from its own point evaluations. A second pass by that reader left seven breakages standing, and each is caught now: the counting of M5 reporting no phantom edge or no region, by the comparison of its counters with the sweep's; a border line of the text report that prints one record, a region's pieces printed as the plateau's, and one counter printed under another's name, by `hack/acceptance/m7.sh`; and the two things the text report says when nothing is listed, by `hack/bench.sh`.
  - *Cost.* On the largest corpus of `hack/bench.sh`, 3,200 records and 291,761 cells, three runs of the release build on one laptop took 3.58 to 3.78 seconds and 35.4 to 37.2 MB at peak, against 3.02 to 3.24 seconds and 27.8 to 28.1 MB before this slice.
  - *Not done.* `atlas2d` still reports cells and no regions. The regions of an arrangement with more cells than a report lists are not listed, and their boundaries are not given. The list of records on a boundary is not capped, so a listed report over few lines and many records is large: the 50-record corpus of `hack/bench.sh` repeated 500 times, 25,000 records on 381 cells, gave 87.77 MB of JSON and 838.3 to 852.6 MB at peak over three runs, against 0.30 MB and 164.7 to 165.3 MB before this slice. It is listed in `docs/user/limitations.md`. The WASM entry point returns the response of the C interface and is built by the gate of M2 where the target is installed; nothing runs it. The witness of the best region is a point of its largest cell, with no claim about its distance from the boundary of the region, which is M8.1. The gate now runs the benchmark, which builds the release profile.

- **2026-12-02 (M6.4 complete: the outcome of `and` and `or` does not depend on the order of the operands):** M6.0 had written down the rule of the point evaluator, left to right and stopping at the first operand that settles the result or is not determined. Under it `and(y > 0, x < 5)` with `y` missing was `unresolved` everywhere while `and(x < 5, y > 0)` was `false` wherever `x >= 5`. Under the new rule an operand that settles decides (`false` in an `and`, `true` in an `or`), the precedence of the specification applies across all operands otherwise, and of several operands with the reported outcome the text that sorts first is reported. `settle_outcome` and `settle_step` in `crates/graphula-core/src/pwa.rs` are the one implementation, used by the point evaluator and by the 1D and 2D regime engines; `spec/graphula-v1.md` states the rule and the three cases in which an outcome differs from left to right, none of which arises when every operand is determined.
  - *What a condition cites.* A condition that an operand settles cites one settling operand, the one with the fewest active branches and citations, and one that no operand settles cites them all. So an operand that settles and cites nothing, such as a check of a circumstance, prunes the others wherever it was written. Two other readings were built and dropped, and the design records why: citing every operand lost that pruning, so that `explain` named a tipping point at which no output changes, as `v0.1.0` did when a guard was written last; citing every settling operand ended a regime where one of them stopped settling beside another that went on.
  - *Refusals.* An operand that prunes over the whole sweep, or at the point evaluated, makes the others unnecessary, and a refusal met in one of them is dropped. In a sweep that covers the operand's own expression only, since a sweep evaluates every node of the graph. Otherwise every operand is evaluated, a refusal in any refuses the condition, and of several the same one is reported in any order. A sweep or a point evaluation can therefore be refused, and a sweep cut into more cells on the way, where `v0.1.0` stopped early; `docs/user/limitations.md` says so.
  - *Two dimensions.* The cells of the operands are overlaid, and a cut often separates nothing because another operand settled both sides. `settle_2d` in `crates/graphula-core/src/poly2d.rs` keeps a cell of either operand whole when all its pieces received one value and uses the side that leaves fewer cells. Where clipping one cell by another leaves `i128` it clips the other by the one. The cells still depend on the order of the operands; the outcome, active branches and citations at every point the sweep describes do not, and one order can still be refused where another is answered.
  - *Checked by.* Twelve unit tests of the step and its helpers, among them the whole value in any order and any grouping over every pair and triple of eighteen values. `tests/condition_agreement.rs`, 18 tests over every order of two and three operands: the outcome directly and through sweeps of two windows, the precedence, the reported text, what a settled and an unsettled condition cite, which of two settling operands is cited when they cite as much, a guard that prunes two operands in 1D, in 2D and at a point, the same guard pruning an operand that is refused, a guard that holds on part of a sweep or cites something not dropping a refusal, the refusal reported, a cell that stays whole through an overlay, the overlay's budget and an overlay that overflows one way round. `tests/condition_order.rs`, properties O1 to O5, on generated graphs given a citation on every node and distinct texts, with the operands of every `and` and `or` reversed and rotated, each node that reads one of them asked for on its own: over one parameter 2155 whole atlases compared and equal, and 7381 points at which `eval_point` agrees between the orders and with the regime on active branches and citations, 2613 of them inside a regime, 12 at an end of a regime with the one known difference in how a `brackets` at input zero is labeled; over two parameters 1166 pairs of atlases with equal area for every combination of closed forms, active branches and citations, and 1826 witnesses at which the cell and `eval_point` agree, 12 more being on an equality locus. Left to right answers the two orders differently in 39 of the 2155 comparisons, and the test requires one in two hundred. `hack/soak.sh` runs the order properties too: at its 5000 cases, 12245 atlases of one parameter and 11110 pairs of atlases of two were compared, with no difference. The differential tests of M6.1 and M6.2 pass with the reference interpreter following the new rule.
  - *Able to fail.* 16 of the 18 hand-written tests and both order tests fail against the sources of the commit before this slice, and `hack/acceptance/m6.sh` requires the same of `v0.1.0`; the two that pass state what the old rule also did. Thirty deliberate breakages of the new code were each caught. Six of them survived an earlier version of these tests when a second reader tried them, and three tests were added for those: a refusal dropped where a guard holds on part of a sweep, where an operand settles and cites something, or wherever an operand settles at a point, and the choice between two settling operands made by the number of their branches or with their citations compared the wrong way round.
  - *On the fixtures.* Compared with the commit before, over the sweep of every bounded parameter for every node of every fixture in its default state (302 atlases) and 29 two-parameter sweeps, the first six pairs of bounded parameters of each fixture for its last node: no closed form changes anywhere. 16 of the 302 differ in what some regime cites and have the same regimes. Of the 27 two-parameter sweeps both builds answer, 15 are identical and 12 have fewer cells, 111 cells becoming 87.
  - *Not done.* The reference interpreter tracks no provenance, so active branches and citations are compared between the two production paths and with the hand-written expectations, not with a third answer. The generator draws few conditions with an operand that is not determined beside one that settles, and none in which a refusal is set aside, so the treatment of refusals rests on the hand-written tests. A region of one value is still reported as several convex cells in two dimensions.

- **2026-12-01 (M7.4 complete, ahead of M7.3: sums over cells that cannot overflow):** `crates/graphula-ir/src/wide.rs` adds `WideSum`, a running sum of rationals that adds with the checked addition of `Rational` while that succeeds and goes on in integers of any size from the first addition that fails, and `WideRational`, its total: a `Rational` when it fits and an exact `numerator/denominator` when it does not. The big integers underneath are private to the module and use no external crate. The selection of the sweep adds each cell of the plateau to a `WideSum`, so `TuneReport2D.optimal_area_fraction` is a `WideRational` and the selection no longer keeps the witness and area of the plateau's cells. The walk and the counting of M5 still sum in `i128`. The order was changed because the regions of M7.3 are sums of cell areas, and the second reader's stress of M7.2 had shown the plateau, a sum of the same kind, leaving `i128` on input the walk answers. Acceptance M7.4-a1: `cargo test -p graphula-core --test tune2d_paths` generates 40 arrangements of 14 and of 22 lines with prime coefficients through points with prime denominators, with zero costs so that every cell is optimal. `tune_2d` reports the whole box in all 40. In 25 the balanced `i128` sum of M5 overflows, and there the walk and the counting of M5 both fail with an overflow; in 15 every path sums the plateau. The new counter `wide_sums` shows the sum of `tune_2d` itself going on in wide integers in 22 cases, 20 of them among the 25, and the test requires at least 10. The cell areas sum to the box modulo each of the five largest primes below 2^61 in all 40, a check that uses no big integer. Unit tests in `graphula-ir` cover the big integers against `u128` and across whole limbs, the two ends of `i128`, signs and zero, a partial sum that overflows on the way to a total of 2 in four orders, and the harmonic sum to 1/120 taken up and down. `crates/graphula-ir/tests/wide_vectors.rs` checks `WideSum` against 68 sums that `hack/wide-vectors.py` computed with Python's exact integers, 30 of them with totals beyond `i128`. A second reader checked the same code against Python on its own, reported as 240000 sums, and found that `to_rational` refused every number whose numerator is the least `i128`, although such a number fits; that is fixed and pinned. The same reader found eleven deliberate breakages of `wide.rs` that the tests then missed; each now fails a test. On the 800-record corpus of `hack/bench.sh` with zero costs `tune2d` reports a share of one over 20395 cells, where the code before this slice stops with an overflow. The deliverable's wording was narrowed: the accumulator is used for the one sum over cells a report takes today, and comparison of sums, implemented and tested, has its first use in M7.3. Full gate: `sh hack/ci.sh`.

- **2026-12-01 (M7.2 complete: the cells are built by a plane sweep):** `tune_2d` now sweeps a line across the box in `crates/graphula-core/src/sweep2d.rs`. The sweep runs in sheared coordinates so that no line is vertical, holds the segments its line crosses and one active cell between each consecutive pair, handles all segments through one point together, and keeps in its queue only the ends of segments and the crossings of segments that are neighbors now. It classifies the corpus once at a point of the first cell, gives each new cell its counts from a neighboring cell, and at every event with a cell on both sides requires the counts carried across the top segment to be those of the cell above. Each line's owner entries are followed along the line, so an edge costs the entries that start or end at its first point. Cells are handed over as the sweep line leaves them, and the optimum, the plateau and the frontier are chosen as they arrive. A report lists its cells when there are at most 2048, the default budget of `v0.1.0`, and says in `cells_listed` when it does not. The default cell budget of 2D tuning is 1048576. Every cell's vertex list now starts at its least vertex. The walk of M7.1 is kept as `tune_2d_by_walk`, hidden from the documentation. Acceptance M7.2-a1: `cargo test -p graphula-core --test tune2d_paths` runs the sweep, the walk and the counting of M5 on every case and requires the reports of the sweep and of the walk to be equal in every field but the counters: 136 fixture cases with 3546 cells, 200 generated cases with 967 cells, and 39 generated arrangements of 6 to 128 lines with 8739 cells, of which 19 have a point where three or more lines meet, 30 a line through a corner of the box, and 1 more cells than a report lists. Over those arrangements the sweep line crossed at most 76 cells at once and the queue held at most 195 points; for 128 lines the bounds are 129 and 396. A run of 20000 generated cases in the release profile compared all of them with the walk and with M5, with 98169 cells and no path overflowing alone. `sh hack/bench.sh` runs `tune2d` on generated corpora of 50, 200, 800 and 3200 records, asserts the same bounds and that the C ABI gives the counters the CLI gives, and completes the largest, with 1606 lines and 291761 cells, where `v0.1.0` under its default budget refused anything above 2048 cells. Fourteen unit tests hand the sweep and the selection hand-built input, six of them to make an internal error of the sweep fire. A second reader's own stress, reported as about 94000 cases, found no wrong result from the sweep and one regression in the selection, which summed the areas of plateaus that a better cell replaced and so overflowed on input the walk answers; it was fixed before this slice was published, and on 4000 cases of that stress the sweep alone then overflowed in none, where it had in 223 (counts from that reader's harness, which is not in the repository; a unit test pins the case). Checked by hand that the comparison test fails when the sweep is broken in each of four ways, among them never dropping a crossing from the queue, which the sweep's own count of queued crossings catches. Not in this slice: regions (M7.3), sums that cannot overflow (M7.4), and `hack/acceptance/m7.sh`, which stays a skeleton until M7 is done. Full gate: `sh hack/ci.sh`.

- **2026-12-01 (M7.1 complete: one classification and a walk over the dual graph):** `tune_2d` in `crates/graphula-core/src/tune2d.rs` now keeps, for every record, the polygon and class of each regime of its own atlas and every edge across which it changes class; builds the cells as M5 did; joins two cells when they have an edge with the same two ends; classifies the corpus once at the first cell; and carries the confusion counts breadth-first across shared edges, changing only the records whose class boundary covers the edge crossed. It returns an internal error and no report if a class boundary ends inside a cell edge, if a count leaves its range, if two routes to a cell disagree, or if a cell cannot be reached. Ten unit tests in the same file each make one of the walk's internal errors fire on hand-built input, and an eleventh runs a consistent case. The report gains `counters`. The counting of M5 is kept as `tune_2d_by_evaluation`, hidden from the documentation. Acceptance M7.1-a1, `cargo test -p graphula-core --test tune2d_paths`, recomputes every cell at its witness by brute force from regime classes and from `eval_point`: on the labeled fixture corpus (36 parameter pairs, 2 graphs, 2 labels) 136 of 144 cases were compared and 8 were refused by both paths as non-affine, with 3546 cells and none differing, 2720 record classifications against 70920 point evaluations; on the 200 generated cases, 967 cells and none differing; on the two seeds pinned for finding R13, 1 of 1 and 7 of 7 cells differ, each with the M5 witness on a locus. A record for which the test cannot decide within `i128` whether the witness is on a locus is counted as undecided, and there was none. The same test finds the shared edges from the cells alone, checks Euler's formula, and requires the owner entries applied to equal the class changes across shared edges. A run of 20000 generated cases in the release profile gave 98169 cells, 47 differing, every one on a locus, and no case where one path alone overflowed. `crates/graphula-core/tests/differential_tune2d.rs` no longer sets a cell aside for a witness on a locus; run by hand against the sources of `v0.1.0` it fails P12 on the first pinned seed. The acceptance text said "every fixture"; it now says "the labeled fixture corpus", because one fixture corpus carries labels. Not in this slice: the CLI and the bindings do not print the counters, every cell is still split by every line, and `hack/acceptance/m7.sh` stays a skeleton until M7 is done. Full gate: `sh hack/ci.sh`.

- **2026-12-01 (M6 complete: acceptance gate, run against v0.1.0, soak):** Added `hack/acceptance/m6.sh` and `hack/soak.sh`, and a switch that lets the main 1D test compare against the wrong reference. The gate runs every differential test on its fixed seeds; checks that both sweep tests draw all 21 expression operators and all 10 condition predicates; takes the seed at which the wrong reference was caught and shows the main test failing P3 there against the wrong reference and passing against the true one; exports the sources of the tag `v0.1.0`, copies the harness into them, and requires the four M6.0 tests and the three seeds pinned for finding R12 to fail there on P3, P7 and P10; and runs the soak at 5000 cases for each sweep test and 500 for each tuning test. This makes mechanical what the M6.0 to M6.2 entries below record as observed. The hosted workflow now fetches tags, which the gate needs. `sh hack/ci.sh` GREEN (28 tests; `m0.sh` to `m6.sh` PASS; five skeleton gates unmet).

- **2026-12-01 (M6.2 complete: 2D and tuning properties):** Added `crates/graphula-core/tests/differential_2d.rs` (P7 to P9), `crates/graphula-core/tests/differential_tune.rs` (P10 and P11) and `crates/graphula-core/tests/differential_tune2d.rs` (P12 and P13). `spec/graphula-v1.md` now states what a 2D regime describes (finding R13). 2D sweeps: 1500 cases and one pinned seed, 4001 regimes, 35936 points checked in general position, 203471 comparisons, and 35 points set aside on an equality locus. 1D tuning: 300 cases and one pinned seed, 1582 intervals, 3465 confusion tuples recomputed from 508977 record evaluations. 2D tuning: 200 cases, 967 cells, 8659 points checked, and no cell set aside. Two pinned seeds reproduce the tuning half of R13: in one report 1 of 1 cells, and in the other 7 of 7, are counted by `tune_2d` from a witness on a locus, and the test requires that until M7. Each test asserts floors on what it checked. The seeds pinned for R12 in the 2D and 1D tuning tests were run with `pwa.rs` and `poly2d.rs` restored from the parent of the M6.0 fix: the first failed P7, and in the second `tune_1d` reported three records as unresolved in an interval where direct evaluation determines all of them. `sh hack/ci.sh` GREEN (28 tests: 19 unit, 4 in `condition_agreement`, 2 in `differential_1d`, 1 each in `differential_2d`, `differential_tune` and `differential_tune2d`; `m0.sh` to `m5.sh` PASS; six skeleton gates unmet).

- **2026-12-01 (M6.1 complete: 1D differential harness):** Added `crates/graphula-core/tests/support` (SplitMix64 draws, a generator that emits `graphula/v1` JSON and parses it with `graphula-ir`, a reference interpreter written from the specification, and shared helpers) and `crates/graphula-core/tests/differential_1d.rs` (properties P1 to P6). `spec/graphula-v1.md` now states how expressions propagate outcomes, which the reference is written from. The default run draws 2000 cases and one pinned seed: 58502 points and 410204 three-way comparisons, with all 21 expression operators and all 10 condition predicates drawn, and 234 graphs with a non-affine node refused with `NonAffineSweep`. The test asserts floors on these counts, so a run that checks nothing fails. A reference that reads `<` as `<=` is caught by P3 at the fourth case. The pinned seed was run with `pwa.rs` and `poly2d.rs` restored from the parent of the M6.0 fix, and failed P3 there. `docs/user/limitations.md` lists four engine behaviors met while building the harness.

- **2026-12-01 (M6.0 complete: both evaluators agree on boolean conditions):** The regime engine now evaluates `and` and `or` left to right in 1D and 2D, as the point evaluator does (`short_circuit_step` in `crates/graphula-core/src/pwa.rs`, used by `pwa_bool_and`, `pwa_bool_or` and `poly2d.rs`). `spec/graphula-v1.md` states how conditions propagate outcomes, including that an operand that is not consulted takes no part in precedence or provenance. `crates/graphula-core/tests/condition_agreement.rs` pins the reproduction of finding R12 with four tests. All four were run on the parent of the fix, where the engine is that of `v0.1.0`, and failed there; they pass with the fix. The fix also changes provenance: a regime no longer lists the active branches and citations of an operand that was not consulted, so some atlases list fewer than `v0.1.0` did (`graphula atlas fixtures/web-categorization.json --axis brand_similarity --output content_category` is one). No output asserted by `m0.sh` to `m5.sh` moved: they PASS unchanged. A mechanical check against the `v0.1.0` sources is part of M6.3.

- **2026-12-01 (v0.2.0 plan opened):** Opened M6 to M11 from the `v0.1.0` review recorded in [docs/DESIGN.md](DESIGN.md) §3 (findings R5 to R13). No deliverable of M6 to M11 is done. The manifest carries six skeleton gates (`m6.sh` to `m11.sh`) that fail by design. `sh hack/ci.sh` GREEN (19/19 unit tests, `m0.sh` to `m5.sh` PASS, six skeleton gates unmet with exit 1).

- **2026-12-01 (M5 complete — exact 2D joint parameter tuning, heatmap explorer & release throughput benchmarks):** Added `tune_2d` (exact 2D convex-polygon separating-hyperplane arrangement, interior centroid witness evaluation, exact `optimal_area_fraction`, and `(FPR, Recall)` Pareto frontier), zero-CDN interactive 2D SVG heatmap `render_tune_2d_html`, direct exact scalar `PointCtx` evaluator in `engine.rs`, linear-time JSON string scanner in `graphula-ir`, `graphula tune2d` CLI, `graphula_tune2d_json` / `graphula_wasm_tune2d` / `export_html(mode="tune2d")` C/WASM FFI, Python `ffi.tune2d(...)` with strict float rejection, deterministic release throughput benchmark `hack/bench.sh`, and `hack/acceptance/m5.sh`. On `fixtures/brand-impersonation.json` (`impersonation_threshold × visual_weight`), exact 2D tuning finds 11 separating lines -> 22 convex polygons conserving exact area `7500`, isolating the unique `F1 = 1` (`TP=8, FP=0, TN=10, FN=0`) optimal polygon `#C5` covering exact area fraction `5329/136125` (`3.91%`) with centroid witness `(3364/55, 94300/1089)`. `sh hack/ci.sh` GREEN (19/19 unit tests, `m0.sh`..`m5.sh` PASS) and `sh hack/bench.sh` GREEN (50k+ rows/sec via Python release FFI batch).

- **2026-11-30 (M4 complete — exact calibration, continuous 1D tuning, plain-English explainability & Python SDK):** Added `calibrate` (exact rational confusion matrix, branch blame, error-margin forensics, `--compare`), `tune` (exact continuous 1D threshold & feature-weight event-line sweep with exact `(FPR, Recall)` Pareto frontier and zero-CDN `--html` step curves), `explain` (plain-English decision cards & stability verdicts), 7 new C/WASM FFI endpoints, zero-dependency Python `GraphBuilder` DSL rejecting floats fail-closed, and the clean-room synthetic `fixtures/brand-impersonation*.json` pack. `sh hack/ci.sh` GREEN (17/17 unit tests, `m0.sh` + `m1.sh` + `m2.sh` + `m3.sh` + `m4.sh` PASS).

- **2026-11-30 (M3 complete — production UX & clean-room web categorization pack):** Added human decimal+exact formatting, `--step` verified attained counterfactuals, `rank-axes` multi-signal sensitivity radar, deterministic `batch [--compare]` corpus migration auditing, true 1D SVG piecewise-linear curve + cliff markers & 2D flip-arrow overlays in `export-html`, `graphula_rank_axes_json` C/Python/WASM FFI, and the clean-room 8-signal `fixtures/web-categorization*.json` pack. `sh hack/ci.sh` GREEN (16/16 unit tests, `m0.sh` + `m1.sh` + `m2.sh` + `m3.sh` PASS).

- **2026-11-30 (M2 complete + CraneQ witness alignment):** Added exact rational `--grid` discrete probing and optional `engine_revision` to `graphula.witness/v1`, aligned `fixtures/craneq-parity.json` & stub to Lean's verbatim `unresolved` strings and `Framework.lean` context gating, and completed M2 (`optimize`, `optimize2d`, `flip`, `flip2d`, `transition`, `export-html`, `crates/graphula-ffi` C/Python/WASM ABI, `fixtures/us-tax-2025.json`). `sh hack/ci.sh` GREEN (15/15 unit tests, `m0.sh` + `m1.sh` + `m2.sh` PASS).
- **2026-11-29 (M1 hardened after cross-track review):** Enforced mandatory `unit` parity (`usd_cents` vs `usd`, zero implicit conversion) on both sides of `graphula.witness/v1`, aligned `fixtures/craneq-parity.json` to `usd_cents` for `PropertyBasis` and `usd` for `Section63`, added `--inject-unit-bug` check to `m1.sh`, added fail-closed 2D cell-limit and bilinear tests, and ran the 8-hyperplane prime-slope `i128` stress spike (30 regimes, 50 adjacencies, `max_vertex_den=1,909,809`, checked LCM area-sum overflow cleanly trapped). `sh hack/ci.sh` GREEN (11/11 unit tests, `m0.sh` + `m1.sh` PASS, `m2.sh` skeleton unmet).
