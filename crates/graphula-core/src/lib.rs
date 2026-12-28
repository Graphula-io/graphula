pub mod analysis;
pub mod calibrate;
pub mod descent;
pub mod engine;
pub mod html;
pub mod html3d;
pub mod local_cell;
pub mod margin;
pub mod omissions;
pub mod optimize;
pub mod oracle;
pub mod plan;
pub mod poly2d;
pub mod pwa;
mod regions2d;
pub mod set_axis;
mod sweep2d;
pub mod tune2d;
pub mod validation;

pub use analysis::{
    batch_eval, batch_eval_parallel, batch_eval_stream, batch_eval_stream_formatted,
    batch_eval_stream_formatted_with_options, batch_eval_stream_with_stats,
    batch_eval_with_options, parse_batch_jsonl, parse_batch_line, rank_axes, AxisSensitivity,
    BatchEngine, BatchEvalItem, BatchRecord, BatchReport, BatchSummary, BoundaryJumpInfo,
    RankAxesReport, MAX_BATCH_JOBS,
};
pub use calibrate::{
    box_line_bounds, calibrate_corpus, compare_objective_1d, explain_point, format_pct,
    format_pct_wide, line_point_at, parse_labeled_jsonl, tune_1d, tune_line,
    ActionableRecommendation, ActiveRuleNote, BinaryMetrics, BranchBlame, CalibrateComparison,
    CalibrateReport, ErrorForensic, ErrorKind, ExpectedValue, ExplainReport, LabeledRecord,
    MarginClass, SetActionableRecommendation, SingleCalibration, StabilityLevel, TuneConstraints,
    TuneInterval, TuneLineReport, TuneObjective, TuneReport,
};
pub use descent::{
    build_direction_set, compare_objective_eval, descent, descent_report_json, point_map_json,
    resolve_param_bounds, DescentCertificate, DescentConfig, DescentReport, DescentRestart,
    DescentStatus, DescentStep, DirectionCheck, DirectionPreset, DEFAULT_DESCENT_ITERS,
    DEFAULT_DESCENT_RESTARTS, DESCENT_SCOPE_LABEL, MAX_DESCENT_ITERS, MAX_DESCENT_RESTARTS,
};
pub use engine::{
    analyze_cliffs, diff_scenarios, discretize_1d, discretize_line, eval_point,
    eval_point_fired_only, format_line_axis, resolve_param_line, select_outputs, Atlas, Boundary,
    BoundaryKind, CliffProximity, CliffReport, PointEval, Regime, RegimeOutput, ScenarioDiff,
    StateInput,
};
pub use html::{
    format_human_rational, render_atlas_1d_html, render_atlas_2d_html, render_tune_2d_html,
    render_tune_html,
};
pub use html3d::{render_atlas_2d_3d_html, render_tune_2d_3d_html};
pub use local_cell::{
    extract_local_cell, extract_local_cell_compact, local_cell_contains,
    local_cell_report_compact_json, local_cell_report_json, solid_core_contains, step_across_wall,
    wall_step_report_json, AxisReach, AxisWallClearance, HalfSpaceOp, HalfSpaceWall,
    LocalCellConfig, LocalCellReport, LocalFormula, LocalOutput, MultiAffine, SolidCore, WallKind,
    WallSource, WallStepReport,
};
pub use margin::{
    cell_bbox_margin_upper_bound, coalesce_intervals, intersect_interval, intersect_interval_sets,
    intersect_intervals, intersect_polygon_sets, interval_margin, point_margin_in_region,
    poly_intersect, region_max_margin, RegionMargin2D,
};
pub use omissions::{
    audit_omissions, omissions_report_json, OmissionChange, OmissionConfig, OmissionInputKind,
    OmissionProbeKind, OmissionRecordReport, OmissionSource, OmissionsReport, UnprovenInput,
};
pub use optimize::{
    flip_1d, flip_2d, optimize_1d, optimize_2d, transition_1d, ActionableFlip1D, ActionableFlip2D,
    Constraint, FlipCandidate1D, FlipCandidate2D, FlipReport1D, FlipReport2D, MaxDivergence,
    OptDirection, OptimizeReport1D, OptimizeReport2D, OutputTransition, RegimeOpt1D, RegimeOpt2D,
    TransitionReport1D, TransitionSegment,
};
pub use oracle::{
    invoke_oracle_batch, probe_oracle_1d, verify_against_oracle, ProbeReport, ProbedModel,
    ProbedRegime, VerifyReport, WitnessMismatch, WitnessRequest, WitnessResponse, MAX_PROBE_DEPTH,
};
pub use plan::{EvalPlan, EvalScratch, SlimPointEval};
pub use poly2d::{
    discretize_2d, Adjacency2D, Affine2D, Atlas2D, CellFormula2D, Point2D, Polygon, Regime2D,
    RegimeOutput2D, DEFAULT_MAX_CELLS_2D, MAX_CELLS_CEILING,
};
pub use pwa::{
    Affine, CellFormula, CellVal, CoreError, Interval, Pwa, PwaBool, PwaNum, PwaVal, ScalarValue,
    Segment,
};
pub use set_axis::{
    analyze_set_axis_sensitivity, analyze_set_cliffs, collect_read_set_members,
    discretize_set_axis, flip_set_axis, flip_set_json, format_set_exact, set_atlas_json,
    set_axis_sensitivity_json, set_cliff_report_json, set_flip_candidate_json, set_transition_json,
    transition_set_axis, FlipSetReport, SetAtlas, SetAxisSensitivity, SetCliffProximity,
    SetCliffReport, SetFlipCandidate, SetMemberFlip, SetMigration, SetRegime, SetTransition,
    SetTransitionReport, DEFAULT_MAX_SET_BITS, MAX_SET_BITS_CEILING,
};
pub use tune2d::{
    compare_objective_2d, compare_tune_2d_candidates, tune_2d, tune_2d_by_evaluation,
    tune_2d_by_walk, tune_2d_listing, tune_2d_with_border_limit, tune_regions_2d_json,
    RegionBoundary2D, RegionChange2D, TuneCell2D, TuneCounters2D, TuneRegion2D, TuneReport2D,
    DEFAULT_MAX_BORDER_RECORDS, DEFAULT_MAX_TUNE_CELLS_2D, MAX_LISTED_TUNE_CELLS_2D,
    MAX_TUNE_CELLS_CEILING,
};
pub use validation::{
    eval_summary_json, evaluate_held_out_1d, evaluate_held_out_2d, evaluate_held_out_line,
    evaluate_witness_on_records, kfold_1d_json, kfold_2d_json, kfold_tune_1d, kfold_tune_2d,
    kfold_tune_line, Consensus1D, Consensus2D, EvalSummary, FoldResult1D, FoldResult2D,
    KFoldReport1D, KFoldReport2D,
};

#[cfg(test)]
mod input_validation_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use graphula_ir::{FormulaGraph, Outcome, Rational};

    #[test]
    fn dual_basis_gift_discretizes_into_exact_three_regimes() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "gift-test",
            "title": "Section 1015 Dual Basis Gift",
            "params": [
                {"name": "proceeds", "min": "0", "max": "200", "default": "90"},
                {"name": "carryover_basis", "default": "100"},
                {"name": "gift_fmv", "default": "80"}
            ],
            "circumstances": [
                {"name": "basis_mode", "values": ["outright_gift", "unclassified", "special_treatment"], "default": "outright_gift"}
            ],
            "nodes": [
                {
                    "id": "loss_basis",
                    "citations": ["26 USC 1015(a)"],
                    "expr": {
                        "op": "min",
                        "args": [
                            {"op": "param", "name": "carryover_basis"},
                            {"op": "param", "name": "gift_fmv"}
                        ]
                    }
                },
                {
                    "id": "realized",
                    "citations": ["26 USC 1001(a)", "26 USC 1015(a)"],
                    "expr": {
                        "op": "when",
                        "label": "scope",
                        "cond": {"op": "circumstance_eq", "name": "basis_mode", "value": "special_treatment"},
                        "then": {"op": "outside_scope", "boundary": "special basis or adjustment rule"},
                        "else": {
                            "op": "when",
                            "label": "classified",
                            "cond": {"op": "circumstance_eq", "name": "basis_mode", "value": "unclassified"},
                            "then": {"op": "unresolved", "missing": "basis treatment"},
                            "else": {
                                "op": "when",
                                "label": "gain_zone",
                                "cond": {
                                    "op": "cmp",
                                    "cmp": ">",
                                    "lhs": {"op": "param", "name": "proceeds"},
                                    "rhs": {"op": "param", "name": "carryover_basis"}
                                },
                                "then": {
                                    "op": "sub",
                                    "lhs": {"op": "param", "name": "proceeds"},
                                    "rhs": {"op": "param", "name": "carryover_basis"}
                                },
                                "else": {
                                    "op": "when",
                                    "label": "loss_zone",
                                    "cond": {
                                        "op": "cmp",
                                        "cmp": "<",
                                        "lhs": {"op": "param", "name": "proceeds"},
                                        "rhs": {"op": "ref", "node": "loss_basis"}
                                    },
                                    "then": {
                                        "op": "sub",
                                        "lhs": {"op": "param", "name": "proceeds"},
                                        "rhs": {"op": "ref", "node": "loss_basis"}
                                    },
                                    "else": {"op": "const", "value": "0"}
                                }
                            }
                        }
                    }
                }
            ]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let atlas = discretize_1d(
            &graph,
            "proceeds",
            Rational::from_int(0),
            Rational::from_int(200),
            &StateInput::default(),
            &["realized".to_string()],
        )
        .unwrap();

        assert_eq!(atlas.regimes.len(), 3);
        assert_eq!(atlas.regimes[0].interval.to_notation(), "[0, 80)");
        assert_eq!(atlas.regimes[1].interval.to_notation(), "[80, 100]");
        assert_eq!(atlas.regimes[2].interval.to_notation(), "(100, 200]");

        assert_eq!(
            atlas.regimes[0].outputs["realized"].formula,
            Outcome::Determined(CellFormula::Num(Affine {
                slope: Rational::ONE,
                intercept: Rational::from_int(-80)
            }))
        );
        assert_eq!(
            atlas.regimes[1].outputs["realized"].formula,
            Outcome::Determined(CellFormula::Num(Affine::constant(Rational::ZERO)))
        );
        assert_eq!(
            atlas.regimes[2].outputs["realized"].formula,
            Outcome::Determined(CellFormula::Num(Affine {
                slope: Rational::ONE,
                intercept: Rational::from_int(-100)
            }))
        );
    }

    #[test]
    fn cliff_and_phaseout_boundaries_detected_exactly() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "cliff-phaseout",
            "title": "Cliff and Phaseout",
            "params": [{"name": "income", "min": "0", "max": "1000", "default": "100"}],
            "nodes": [
                {
                    "id": "subsidy",
                    "expr": {
                        "op": "when",
                        "label": "hard_cliff",
                        "cond": {"op": "cmp", "cmp": "<=", "lhs": {"op": "param", "name": "income"}, "rhs": {"op": "const", "value": "500"}},
                        "then": {"op": "const", "value": "100"},
                        "else": {"op": "const", "value": "0"}
                    }
                },
                {
                    "id": "credit",
                    "expr": {
                        "op": "linear_phaseout",
                        "label": "credit_po",
                        "base": {"op": "const", "value": "200"},
                        "metric": {"op": "param", "name": "income"},
                        "start": "200",
                        "end": "400"
                    }
                }
            ]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let report = analyze_cliffs(
            &graph,
            "income",
            Rational::from_int(0),
            Rational::from_int(1000),
            &StateInput::default(),
            Some(Rational::from_int(300)),
            &["subsidy".to_string(), "credit".to_string()],
        )
        .unwrap();

        assert_eq!(report.atlas.regimes.len(), 4);
        assert_eq!(report.atlas.boundaries.len(), 3);
        assert_eq!(report.atlas.boundaries[2].at, Rational::from_int(500));
        assert_eq!(report.atlas.boundaries[2].kind, BoundaryKind::Cliff);
        assert_eq!(
            report.atlas.boundaries[2].value_jumps["subsidy"],
            Rational::from_int(-100)
        );
    }

    #[test]
    fn non_affine_sweep_returns_clean_error() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "quadratic",
            "title": "Quadratic",
            "params": [{"name": "x", "min": "0", "max": "10", "default": "1"}],
            "nodes": [{
                "id": "x2",
                "expr": {"op": "mul", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "param", "name": "x"}}
            }]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let err = discretize_1d(
            &graph,
            "x",
            Rational::from_int(0),
            Rational::from_int(10),
            &StateInput::default(),
            &["x2".to_string()],
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::NonAffineSweep(_)));
    }

    #[test]
    fn typed_categorization_first_match_prunes_override_and_detects_label_flips() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "cat-test",
            "title": "Derived Categorization",
            "params": [
                {"name": "anomaly", "min": "0", "max": "100", "default": "50"},
                {"name": "trust", "min": "0", "max": "100", "default": "20"}
            ],
            "circumstances": [
                {"name": "override", "values": ["none", "blocklist"], "default": "none"}
            ],
            "nodes": [
                {
                    "id": "risk",
                    "expr": {
                        "op": "sub",
                        "lhs": {"op": "scale", "factor": "0.8", "expr": {"op": "param", "name": "anomaly"}},
                        "rhs": {"op": "scale", "factor": "0.2", "expr": {"op": "param", "name": "trust"}}
                    }
                },
                {
                    "id": "tags",
                    "expr": {
                        "op": "tag_if",
                        "label": "hi_anom",
                        "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "anomaly"}, "rhs": {"op": "const", "value": "70"}},
                        "tag": "high_anomaly"
                    }
                },
                {
                    "id": "verdict",
                    "expr": {
                        "op": "first_match",
                        "label": "policy",
                        "cases": [
                            {
                                "name": "blocklist",
                                "cond": {"op": "circumstance_eq", "name": "override", "value": "blocklist"},
                                "then": {"op": "sym", "value": "block"}
                            },
                            {
                                "name": "high_risk",
                                "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "ref", "node": "risk"}, "rhs": {"op": "const", "value": "50"}},
                                "then": {"op": "sym", "value": "block"}
                            },
                            {
                                "name": "mid_risk",
                                "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "ref", "node": "risk"}, "rhs": {"op": "const", "value": "20"}},
                                "then": {"op": "sym", "value": "review"}
                            }
                        ],
                        "default": {"op": "sym", "value": "allow"}
                    }
                }
            ]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        // 1D sweep with override=none: risk = 0.8*anomaly - 4
        // review boundary: 0.8*a - 4 = 20 => a = 30
        // block boundary: 0.8*a - 4 = 50 => a = 67.5
        let atlas = discretize_1d(
            &graph,
            "anomaly",
            Rational::from_int(0),
            Rational::from_int(100),
            &StateInput::default(),
            &["verdict".to_string(), "tags".to_string()],
        )
        .unwrap();
        assert_eq!(atlas.regimes.len(), 4);
        assert_eq!(atlas.boundaries[0].at, Rational::from_int(30));
        assert_eq!(atlas.boundaries[0].kind, BoundaryKind::LabelFlip);
        assert_eq!(
            atlas.boundaries[0].label_flips["verdict"],
            ("allow".to_string(), "review".to_string())
        );
        assert_eq!(
            atlas.boundaries[1].at,
            Rational::parse_exact("67.5").unwrap()
        );
        assert_eq!(
            atlas.boundaries[1].label_flips["verdict"],
            ("review".to_string(), "block".to_string())
        );
        assert_eq!(atlas.boundaries[2].at, Rational::from_int(70));
        assert!(atlas.boundaries[2].tag_flips["tags"]
            .0
            .contains("high_anomaly"));

        // Cone-of-influence pruning: override=blocklist collapses to 1 regime with zero downstream splits!
        let mut st_blk = StateInput::default();
        st_blk
            .circumstances
            .insert("override".to_string(), "blocklist".to_string());
        let pruned = discretize_1d(
            &graph,
            "anomaly",
            Rational::from_int(0),
            Rational::from_int(100),
            &st_blk,
            &["verdict".to_string()],
        )
        .unwrap();
        assert_eq!(pruned.regimes.len(), 1);
        assert!(pruned.regimes[0]
            .active_branches
            .contains("policy:blocklist"));

        // Exact 2D convex-polygon discretization over anomaly x trust in [0, 100] x [0, 100]:
        let a2 = discretize_2d(
            &graph,
            "anomaly",
            Rational::from_int(0),
            Rational::from_int(100),
            "trust",
            Rational::from_int(0),
            Rational::from_int(100),
            &StateInput::default(),
            &["verdict".to_string()],
            DEFAULT_MAX_CELLS_2D,
        )
        .unwrap();
        assert_eq!(a2.regimes.len(), 3);
        let sum_area: Rational = a2
            .regimes
            .iter()
            .fold(Rational::ZERO, |acc, r| acc.checked_add(r.area).unwrap());
        assert_eq!(sum_area, Rational::from_int(10000));
        assert_eq!(a2.adjacencies.len(), 2);
        // Every 2D regime witness agrees identically with point evaluation!
        for r in &a2.regimes {
            let mut st = StateInput::default();
            st.params.insert("anomaly".to_string(), Some(r.witness.x));
            st.params.insert("trust".to_string(), Some(r.witness.y));
            let pt = eval_point(&graph, &st, None, &["verdict".to_string()]).unwrap();
            assert_eq!(pt.outputs["verdict"], r.outputs["verdict"].at_witness);
        }
    }

    #[test]
    fn poly2d_non_affine_bilinear_and_cell_limit_fail_closed() {
        // 1. Bilinear x * y must fail closed with NonAffineSweep in 2D.
        let bilinear = r#"{
            "schema": "graphula/v1",
            "id": "bilinear-2d",
            "title": "Bilinear",
            "params": [
                {"name": "x", "min": "0", "max": "10", "default": "1"},
                {"name": "y", "min": "0", "max": "10", "default": "1"}
            ],
            "nodes": [{
                "id": "xy",
                "expr": {"op": "mul", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "param", "name": "y"}}
            }]
        }"#;
        let g_bi = FormulaGraph::from_json_str(bilinear).unwrap();
        let err = discretize_2d(
            &g_bi,
            "x",
            Rational::from_int(0),
            Rational::from_int(10),
            "y",
            Rational::from_int(0),
            Rational::from_int(10),
            &StateInput::default(),
            &["xy".to_string()],
            DEFAULT_MAX_CELLS_2D,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::NonAffineSweep(_)));

        // 2. Exceeding --max-cells must fail closed with CellLimitExceeded instead of OOMing.
        let grid = r#"{
            "schema": "graphula/v1",
            "id": "grid-limit",
            "title": "Grid Limit",
            "params": [
                {"name": "x", "min": "0", "max": "100", "default": "10"},
                {"name": "y", "min": "0", "max": "100", "default": "10"}
            ],
            "nodes": [
                {
                    "id": "bx",
                    "expr": {
                        "op": "brackets",
                        "label": "bx",
                        "input": {"op": "param", "name": "x"},
                        "tiers": [
                            {"up_to": "20", "rate": "0.1"},
                            {"up_to": "40", "rate": "0.2"},
                            {"up_to": "60", "rate": "0.3"},
                            {"up_to": null, "rate": "0.4"}
                        ]
                    }
                },
                {
                    "id": "by",
                    "expr": {
                        "op": "brackets",
                        "label": "by",
                        "input": {"op": "param", "name": "y"},
                        "tiers": [
                            {"up_to": "20", "rate": "0.1"},
                            {"up_to": "40", "rate": "0.2"},
                            {"up_to": "60", "rate": "0.3"},
                            {"up_to": null, "rate": "0.4"}
                        ]
                    }
                },
                {"id": "sum", "expr": {"op": "add", "lhs": {"op": "ref", "node": "bx"}, "rhs": {"op": "ref", "node": "by"}}}
            ]
        }"#;
        let g_grid = FormulaGraph::from_json_str(grid).unwrap();
        // 4 x 4 = 16 cells; capping at max_cells = 8 must fail closed.
        let err_lim = discretize_2d(
            &g_grid,
            "x",
            Rational::from_int(0),
            Rational::from_int(100),
            "y",
            Rational::from_int(0),
            Rational::from_int(100),
            &StateInput::default(),
            &["sum".to_string()],
            8,
        )
        .unwrap_err();
        assert!(matches!(err_lim, CoreError::CellLimitExceeded(8)));
    }

    #[test]
    fn poly2d_prime_slope_chained_hyperplanes_stress_i128() {
        // Stress spike for DESIGN.md Assumption A1:
        // 8 distinct prime-ratio diagonal hyperplanes intersecting on [0, 1000] x [0, 1000].
        let json = r#"{
            "schema": "graphula/v1",
            "id": "prime-hyperplanes",
            "title": "Prime Slope 2D Stress Spike",
            "params": [
                {"name": "x", "min": "0", "max": "1000", "default": "500"},
                {"name": "y", "min": "0", "max": "1000", "default": "500"}
            ],
            "nodes": [
                {"id": "t1", "expr": {"op": "tag_if", "label": "p1", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "add", "lhs": {"op": "scale", "factor": "3/7", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "5/11", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "401"}}, "tag": "t1"}},
                {"id": "t2", "expr": {"op": "tag_if", "label": "p2", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "sub", "lhs": {"op": "scale", "factor": "13/17", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "7/19", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "197"}}, "tag": "t2"}},
                {"id": "t3", "expr": {"op": "tag_if", "label": "p3", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "add", "lhs": {"op": "scale", "factor": "11/23", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "17/29", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "521"}}, "tag": "t3"}},
                {"id": "t4", "expr": {"op": "tag_if", "label": "p4", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "sub", "lhs": {"op": "scale", "factor": "19/31", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "23/37", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "-53"}}, "tag": "t4"}},
                {"id": "t5", "expr": {"op": "tag_if", "label": "p5", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "add", "lhs": {"op": "scale", "factor": "29/41", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "31/43", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "683"}}, "tag": "t5"}},
                {"id": "t6", "expr": {"op": "tag_if", "label": "p6", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "sub", "lhs": {"op": "scale", "factor": "37/47", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "41/53", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "13"}}, "tag": "t6"}},
                {"id": "t7", "expr": {"op": "tag_if", "label": "p7", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "add", "lhs": {"op": "scale", "factor": "43/59", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "47/61", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "751"}}, "tag": "t7"}},
                {"id": "t8", "expr": {"op": "tag_if", "label": "p8", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "sub", "lhs": {"op": "scale", "factor": "53/67", "expr": {"op": "param", "name": "x"}}, "rhs": {"op": "scale", "factor": "59/71", "expr": {"op": "param", "name": "y"}}}, "rhs": {"op": "const", "value": "-101"}}, "tag": "t8"}},
                {"id": "all_tags", "expr": {"op": "set_union", "args": [
                    {"op": "ref", "node": "t1"}, {"op": "ref", "node": "t2"},
                    {"op": "ref", "node": "t3"}, {"op": "ref", "node": "t4"},
                    {"op": "ref", "node": "t5"}, {"op": "ref", "node": "t6"},
                    {"op": "ref", "node": "t7"}, {"op": "ref", "node": "t8"}
                ]}}
            ]
        }"#;
        let g = FormulaGraph::from_json_str(json).unwrap();
        let res = discretize_2d(
            &g,
            "x",
            Rational::from_int(0),
            Rational::from_int(1000),
            "y",
            Rational::from_int(0),
            Rational::from_int(1000),
            &StateInput::default(),
            &["all_tags".to_string()],
            DEFAULT_MAX_CELLS_2D,
        );
        let atlas = res.expect("8-hyperplane 2D prime-slope arrangement fits i128 per cell");
        assert_eq!(atlas.regimes.len(), 30);
        assert_eq!(atlas.adjacencies.len(), 50);
        let max_den = atlas
            .regimes
            .iter()
            .flat_map(|r| {
                r.polygon
                    .vertices
                    .iter()
                    .flat_map(|v| [v.x.den(), v.y.den()])
            })
            .max()
            .unwrap_or(1);
        assert_eq!(max_den, 1_909_809);
        // Summing all 30 coprime cell areas demonstrates checked i128 LCM overflow (no silent wrap).
        let sum_area = atlas
            .regimes
            .iter()
            .try_fold(Rational::ZERO, |acc, r| acc.checked_add(r.area));
        assert_eq!(sum_area, Err(graphula_ir::RationalError::Overflow));
    }

    #[test]
    fn optimize_1d_jumps_disconnected_nonconvex_tax_cliff() {
        let tax_json = include_str!("../../../fixtures/us-tax-2024.json");
        let graph = FormulaGraph::from_json_str(tax_json).unwrap();

        // Single filer at salary=42000 needing net_cash >= 32600:
        // Below pretax_401k=3750, net_cash drops below 32600 before reaching the cliff, then JUMPS
        // back above 32600 at pretax_401k=3750 (+$200 Saver's Credit cliff). Exact global min tax
        // lies in the post-cliff feasible island at pretax_401k = 3785 + 5/22 = 83275/22.
        let mut st = StateInput::default();
        st.circumstances
            .insert("filing_status".to_string(), "single".to_string());
        st.circumstances
            .insert("qualifying_children".to_string(), "0".to_string());
        st.params
            .insert("salary".to_string(), Some(Rational::from_int(42000)));
        let c = Constraint::parse_for_graph("net_cash>=32600", &graph).unwrap();
        let rep = optimize_1d(
            &graph,
            "pretax_401k",
            Rational::from_int(0),
            Rational::from_int(23000),
            &st,
            "total_tax",
            OptDirection::Minimize,
            &[c],
            &["savers_credit_cliff".to_string()],
        )
        .unwrap();

        assert!(rep.feasible_regimes >= 2);
        let best = rep.best.expect("expected feasible global optimum");
        assert!(best.attained);
        assert_eq!(best.optimal_at, Rational::new(83275, 22).unwrap());
        assert_eq!(
            best.outputs_at_optimum["net_cash"],
            Outcome::Determined(ScalarValue::Num(Rational::from_int(32600)))
        );
        assert_eq!(
            best.outputs_at_optimum["savers_credit_cliff"],
            Outcome::Determined(ScalarValue::Num(Rational::from_int(200)))
        );

        // Symbolic constraint: at salary=155000, maximize net_cash subject to roth_eligibility_tier == full.
        // Minimum deferral hitting AGI <= 146000 is exactly pretax_401k = 9000.
        let mut st2 = st.clone();
        st2.params
            .insert("salary".to_string(), Some(Rational::from_int(155000)));
        let c_roth = Constraint::parse_for_graph("roth_eligibility_tier==full", &graph).unwrap();
        let rep_roth = optimize_1d(
            &graph,
            "pretax_401k",
            Rational::from_int(0),
            Rational::from_int(23000),
            &st2,
            "net_cash",
            OptDirection::Maximize,
            &[c_roth],
            &["roth_ira_limit".to_string()],
        )
        .unwrap();
        let best_roth = rep_roth.best.expect("expected feasible Roth optimum");
        assert!(best_roth.attained);
        assert_eq!(best_roth.optimal_at, Rational::from_int(9000));
        assert_eq!(
            best_roth.outputs_at_optimum["roth_ira_limit"],
            Outcome::Determined(ScalarValue::Num(Rational::from_int(7000)))
        );
    }

    #[test]
    fn flip_2d_exact_weighted_l1_counterfactual_on_categorization() {
        let cat_json = include_str!("../../../fixtures/derived-categorization.json");
        let graph = FormulaGraph::from_json_str(cat_json).unwrap();
        let target = Constraint::parse_for_graph("verdict==allow", &graph).unwrap();

        // At (anomaly=75, trust=20), composite_risk = 0.65*75 - 0.35*20 = 41.75 (review).
        // Reaching allow requires composite_risk < 35 (infimum at 35).
        // Under unit weights (1, 1), slope 0.65 > 0.35 so moving anomaly alone by -6.75/0.65 = -135/13
        // beats moving trust by +6.75/0.35 = +135/7.
        let rep_unit = flip_2d(
            &graph,
            "anomaly_score",
            Rational::from_int(0),
            Rational::from_int(100),
            "trust_score",
            Rational::from_int(0),
            Rational::from_int(100),
            Point2D {
                x: Rational::from_int(75),
                y: Rational::from_int(20),
            },
            Rational::ONE,
            Rational::ONE,
            &StateInput::default(),
            std::slice::from_ref(&target),
            &["composite_risk".to_string()],
            DEFAULT_MAX_CELLS_2D,
            Some(Rational::ONE),
        )
        .unwrap();
        assert!(!rep_unit.already_satisfied);
        let best_u = rep_unit.best.expect("expected flip candidate");
        assert_eq!(best_u.delta_x, Rational::new(-135, 13).unwrap());
        assert_eq!(best_u.delta_y, Rational::ZERO);
        assert_eq!(best_u.weighted_l1_distance, Rational::new(135, 13).unwrap());
        let act_u = best_u
            .actionable
            .expect("expected verified integer actionable step");
        assert_eq!(act_u.target_at.x, Rational::from_int(64));
        assert_eq!(act_u.target_at.y, Rational::from_int(20));
        assert_eq!(
            act_u.outputs_at_target["verdict"],
            Outcome::Determined(ScalarValue::Sym("allow".to_string()))
        );

        // Under weights (wx=3, wy=1), moving anomaly costs 3*(135/13) = 405/13 ~= 31.15 > 135/7 ~= 19.29,
        // so exact weighted L1 switches cleanly to increasing trust_score alone by +135/7!
        let rep_w = flip_2d(
            &graph,
            "anomaly_score",
            Rational::from_int(0),
            Rational::from_int(100),
            "trust_score",
            Rational::from_int(0),
            Rational::from_int(100),
            Point2D {
                x: Rational::from_int(75),
                y: Rational::from_int(20),
            },
            Rational::from_int(3),
            Rational::ONE,
            &StateInput::default(),
            &[target],
            &["composite_risk".to_string()],
            DEFAULT_MAX_CELLS_2D,
            Some(Rational::ONE),
        )
        .unwrap();
        let best_w = rep_w.best.expect("expected weighted flip candidate");
        assert_eq!(best_w.delta_x, Rational::ZERO);
        assert_eq!(best_w.delta_y, Rational::new(135, 7).unwrap());
        assert_eq!(best_w.weighted_l1_distance, Rational::new(135, 7).unwrap());
        let act_w = best_w
            .actionable
            .expect("expected verified integer actionable trust step");
        assert_eq!(act_w.target_at.x, Rational::from_int(75));
        assert_eq!(act_w.target_at.y, Rational::from_int(40));
    }

    #[test]
    fn rank_axes_and_batch_audit_on_8_signal_web_categorization() {
        let v1_json = include_str!("../../../fixtures/web-categorization.json");
        let v2_json = include_str!("../../../fixtures/web-categorization-v2.json");
        let sample_jsonl = include_str!("../../../fixtures/web-categorization-sample.jsonl");
        let g1 = FormulaGraph::from_json_str(v1_json).unwrap();
        let g2 = FormulaGraph::from_json_str(v2_json).unwrap();

        // 1. Multi-signal sensitivity radar on borderline brand-lookalike URL
        let mut st = StateInput::default();
        st.params
            .insert("lexical_entropy".to_string(), Some(Rational::from_int(60)));
        st.params
            .insert("domain_age_days".to_string(), Some(Rational::from_int(10)));
        st.params
            .insert("brand_similarity".to_string(), Some(Rational::from_int(60)));
        st.params.insert(
            "script_obfuscation".to_string(),
            Some(Rational::from_int(35)),
        );
        st.params
            .insert("reputation_score".to_string(), Some(Rational::from_int(20)));
        let ranked = rank_axes(
            &g1,
            &st,
            &[
                "risk_score".to_string(),
                "content_category".to_string(),
                "action".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(ranked.axes.len(), 8);
        // Closest flip is brand_similarity (+5 -> 65 fires brand_impersonation -> phishing_suspect/block, 5% of span)
        // or domain_age_days (+20 -> 30 drops fresh_domain -> 20/3650 = 0.55% of span!).
        assert!(ranked.axes[0].nearest_label_flip.is_some());
        assert!(!ranked.axes[0].pruned_zero_influence);

        // 2. Under policy_override=blocklist, ALL 8 numeric axes are pruned to zero influence on `action`!
        let mut st_blk = st.clone();
        st_blk
            .circumstances
            .insert("policy_override".to_string(), "blocklist".to_string());
        let ranked_pruned = rank_axes(&g1, &st_blk, &["action".to_string()]).unwrap();
        assert_eq!(ranked_pruned.axes.len(), 8);
        assert!(ranked_pruned
            .axes
            .iter()
            .all(|a| a.pruned_zero_influence && a.regimes_count == 1));

        // 3. Batch corpus evaluation & v1 -> v2 drift matrix
        let recs = parse_batch_jsonl(sample_jsonl).unwrap();
        assert_eq!(recs.len(), 12);
        let batch = batch_eval(
            &g1,
            Some(&g2),
            &recs,
            &[
                "risk_score".to_string(),
                "content_category".to_string(),
                "action".to_string(),
            ],
        )
        .unwrap();
        assert_eq!(batch.total_records, 12);
        assert!(batch.drifted_records >= 2);
        assert_eq!(
            batch.transition_matrix["action"].get("warn -> block"),
            Some(&1)
        );
        assert_eq!(
            batch.transition_matrix["action"].get("allow -> warn"),
            Some(&1)
        );
        assert_eq!(batch.status_counts["action"].get("unresolved"), Some(&1));
        assert_eq!(batch.status_counts["action"].get("outsideScope"), Some(&1));
    }

    #[test]
    fn transition_1d_and_html_export_exactness() {
        let v1 = r#"{
            "schema": "graphula/v1",
            "id": "policy-v1",
            "title": "Policy v1",
            "params": [{"name": "score", "min": "0", "max": "100", "default": "50"}],
            "nodes": [
                {"id": "fee", "expr": {"op": "scale", "factor": "2", "expr": {"op": "param", "name": "score"}}},
                {"id": "verdict", "expr": {
                    "op": "when", "label": "cut",
                    "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "score"}, "rhs": {"op": "const", "value": "60"}},
                    "then": {"op": "sym", "value": "block"},
                    "else": {"op": "sym", "value": "allow"}
                }}
            ]
        }"#;
        let v2 = r#"{
            "schema": "graphula/v1",
            "id": "policy-v2",
            "title": "Policy v2",
            "params": [{"name": "score", "min": "0", "max": "100", "default": "50"}],
            "nodes": [
                {"id": "fee", "expr": {"op": "add", "lhs": {"op": "scale", "factor": "2", "expr": {"op": "param", "name": "score"}}, "rhs": {"op": "const", "value": "10"}}},
                {"id": "verdict", "expr": {
                    "op": "when", "label": "cut",
                    "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "score"}, "rhs": {"op": "const", "value": "50"}},
                    "then": {"op": "sym", "value": "block"},
                    "else": {"op": "sym", "value": "allow"}
                }}
            ]
        }"#;
        let g1 = FormulaGraph::from_json_str(v1).unwrap();
        let g2 = FormulaGraph::from_json_str(v2).unwrap();
        let tr = transition_1d(
            &g1,
            &g2,
            "score",
            Rational::from_int(0),
            Rational::from_int(100),
            &StateInput::default(),
            &StateInput::default(),
            &["fee".to_string(), "verdict".to_string()],
        )
        .unwrap();
        // Threshold moved from 60 -> 50: exactly 10/100 = 1/10 of the domain flips allow -> block!
        assert_eq!(
            tr.sym_flip_fractions["verdict"],
            Rational::new(1, 10).unwrap()
        );
        assert_eq!(
            tr.max_numeric_divergences["fee"].abs_delta,
            Rational::from_int(10)
        );

        let a1 = discretize_1d(
            &g1,
            "score",
            Rational::from_int(0),
            Rational::from_int(100),
            &StateInput::default(),
            &["fee".to_string(), "verdict".to_string()],
        )
        .unwrap();
        let html = render_atlas_1d_html(&a1, None);
        assert!(html.contains("<svg") && html.contains("policy-v1"));
        assert!(!html.contains("https://") && !html.contains("http://"));
    }

    #[test]
    fn calibrate_tune_and_explain_exact_parity() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "tune-test",
            "title": "Exact Threshold and Weight Tuning Test",
            "params": [
                {"name": "visual", "min": "0", "max": "100", "default": "50"},
                {"name": "lexical", "min": "0", "max": "100", "default": "50"},
                {"name": "w_visual", "min": "0", "max": "100", "default": "50"},
                {"name": "cutoff", "min": "0", "max": "100", "default": "60"}
            ],
            "circumstances": [
                {"name": "override", "values": ["none", "allowlist"], "default": "none"}
            ],
            "nodes": [
                {
                    "id": "score",
                    "description": "Weighted visual and lexical lookalike score",
                    "citations": ["TEST-SCORE-1"],
                    "expr": {
                        "op": "scale",
                        "factor": "1/100",
                        "expr": {
                            "op": "add",
                            "lhs": {"op": "mul", "lhs": {"op": "param", "name": "w_visual"}, "rhs": {"op": "param", "name": "visual"}},
                            "rhs": {
                                "op": "mul",
                                "lhs": {"op": "sub", "lhs": {"op": "const", "value": "100"}, "rhs": {"op": "param", "name": "w_visual"}},
                                "rhs": {"op": "param", "name": "lexical"}
                            }
                        }
                    }
                },
                {
                    "id": "verdict",
                    "description": "Final alert verdict",
                    "citations": ["TEST-VERDICT-1"],
                    "expr": {
                        "op": "first_match",
                        "label": "verdict",
                        "cases": [
                            {
                                "name": "allowlisted",
                                "cond": {"op": "circumstance_eq", "name": "override", "value": "allowlist"},
                                "then": {"op": "sym", "value": "benign"}
                            },
                            {
                                "name": "alert_cut",
                                "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "ref", "node": "score"}, "rhs": {"op": "param", "name": "cutoff"}},
                                "then": {"op": "sym", "value": "alert"}
                            }
                        ],
                        "default": {"op": "sym", "value": "benign"}
                    }
                }
            ]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let jsonl = concat!(
            r#"{"id":"p1","params":{"visual":"90","lexical":"70"},"expected":{"verdict":"alert"}}"#,
            "\n",
            r#"{"id":"p2","params":{"visual":"80","lexical":"64"},"expected":{"verdict":"alert"}}"#,
            "\n",
            r#"{"id":"n1","params":{"visual":"64","lexical":"64"},"expected":{"verdict":"benign"}}"#,
            "\n",
            r#"{"id":"n2","params":{"visual":"30","lexical":"70"},"expected":{"verdict":"benign"}}"#,
            "\n"
        );
        let records = parse_labeled_jsonl(jsonl).unwrap();

        // 1. Calibration at default cutoff=60 catches n1 as a near-miss FP (score=64 >= 60).
        let cal = calibrate_corpus(&graph, None, &records, "verdict", Some("alert")).unwrap();
        let bin = cal.primary.binary.as_ref().unwrap();
        assert_eq!((bin.tp, bin.fp, bin.tn, bin.fn_count), (2, 1, 1, 0));
        assert_eq!(cal.primary.error_forensics.len(), 1);
        assert_eq!(cal.primary.error_forensics[0].id, "n1");
        assert_eq!(
            cal.primary.error_forensics[0].margin_class,
            MarginClass::NearMiss
        );
        assert!(cal
            .primary
            .branch_blame
            .iter()
            .any(|b| b.branch_id == "verdict:alert_cut" && b.fp == 1));

        // 2. Exact continuous threshold tuning on cutoff ∈ [0, 100]:
        // Scores at w_visual=50 are p1=80, p2=72, n1=64, n2=50.
        // Perfect separation occurs strictly on (64, 72] -> witness = 68, width = 8!
        let tuned = tune_1d(
            &graph,
            "cutoff",
            Rational::from_int(0),
            Rational::from_int(100),
            &records,
            "verdict",
            "alert",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
        )
        .unwrap();
        let best = tuned.best.as_ref().unwrap();
        assert_eq!(best.interval.to_notation(), "(64, 72]");
        assert_eq!(best.witness, Rational::from_int(68));
        assert_eq!(best.width, Rational::from_int(8));
        assert_eq!((best.tp, best.fp, best.tn, best.fn_count), (2, 0, 2, 0));
        assert_eq!(best.f1, Some(Rational::ONE));
        assert!(best.left_flip_ids.contains(&"n1".to_string()));
        assert!(best.right_flip_ids.contains(&"p2".to_string()));

        // Verify direct eval_point matches every interval's witness!
        for iv in &tuned.intervals {
            let mut tp = 0usize;
            let mut fp = 0usize;
            for rec in &records {
                let mut st = rec.state.clone();
                st.params.insert("cutoff".to_string(), Some(iv.witness));
                let ev = eval_point(&graph, &st, None, &["verdict".to_string()]).unwrap();
                let pred_pos =
                    ev.outputs["verdict"] == Outcome::Determined(ScalarValue::Sym("alert".into()));
                let truth_pos = rec.expected["verdict"].is_positive("alert");
                if pred_pos && truth_pos {
                    tp += 1;
                } else if pred_pos && !truth_pos {
                    fp += 1;
                }
            }
            assert_eq!(
                (tp, fp),
                (iv.tp, iv.fp),
                "witness parity at {}",
                iv.interval
            );
        }

        // 3. Exact continuous feature-weight tuning on w_visual ∈ [0, 100] at cutoff=60!
        // p1: 70+0.2w >= 60 always; p2: 64+0.16w >= 60 always; n1: 64 >= 60 always;
        // n2: 70 - 0.4w >= 60 <=> w <= 25 -> for w > 25, n2 becomes benign (FP drops 2 -> 1)!
        let wtuned = tune_1d(
            &graph,
            "w_visual",
            Rational::from_int(0),
            Rational::from_int(100),
            &records,
            "verdict",
            "alert",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
        )
        .unwrap();
        let wbest = wtuned.best.as_ref().unwrap();
        assert_eq!(wbest.interval.to_notation(), "(25, 100]");
        assert_eq!((wbest.tp, wbest.fp), (2, 1));

        // 4. HTML step-curve rendering is strictly zero-CDN.
        let tune_html = render_tune_html(&tuned);
        assert!(tune_html.contains("<svg") && tune_html.contains("tune-test"));
        assert!(!tune_html.contains("https://") && !tune_html.contains("http://"));

        // 5. Plain-English explainability on borderline vs allowlist-locked state.
        let mut st_border = StateInput::default();
        st_border
            .params
            .insert("visual".to_string(), Some(Rational::from_int(64)));
        st_border
            .params
            .insert("lexical".to_string(), Some(Rational::from_int(64)));
        let target = vec![Constraint::parse_for_graph("verdict==benign", &graph).unwrap()];
        let ex = explain_point(
            &graph,
            &st_border,
            &["verdict".to_string()],
            &target,
            Some(Rational::ONE),
        )
        .unwrap();
        assert_eq!(ex.stability, StabilityLevel::Borderline);
        assert!(ex.recommendation.is_some());
        assert!(ex.closest_tipping_point.is_some());

        let mut st_locked = st_border.clone();
        st_locked
            .circumstances
            .insert("override".to_string(), "allowlist".to_string());
        let ex_locked =
            explain_point(&graph, &st_locked, &["verdict".to_string()], &[], None).unwrap();
        assert_eq!(ex_locked.stability, StabilityLevel::LockedByOverride);

        // 6. Float rejection on labeled JSONL.
        assert!(parse_labeled_jsonl(
            r#"{"id":"bad","params":{"visual":64.5},"expected":{"verdict":"alert"}}"#
        )
        .is_err());
    }

    #[test]
    fn scalar_eval_point_matches_pwa_discretization_across_fixtures() {
        // 1. Tax fixture: brackets, linear_phaseout, cliffs, Sym, Set
        let tax = FormulaGraph::from_json_str(include_str!("../../../fixtures/us-tax-2024.json"))
            .unwrap();
        let tax_outs = vec![
            "total_tax".to_string(),
            "net_cash".to_string(),
            "roth_eligibility_tier".to_string(),
            "required_forms".to_string(),
        ];
        for sal in [0i128, 10_000, 35_000, 42_000, 155_000, 220_000] {
            let mut st = StateInput::default();
            st.params
                .insert("salary".to_string(), Some(Rational::from_int(sal)));
            let p_scalar = eval_point(&tax, &st, None, &tax_outs).unwrap();
            let p_pwa = eval_point(
                &tax,
                &st,
                Some(("salary", Rational::ZERO, Rational::from_int(300_000))),
                &tax_outs,
            )
            .unwrap();
            assert_eq!(p_scalar.outputs, p_pwa.outputs, "salary={}", sal);
            if sal > 0 {
                assert_eq!(
                    p_scalar.active_branches, p_pwa.active_branches,
                    "salary={}",
                    sal
                );
            }
            assert_eq!(p_scalar.citations, p_pwa.citations, "salary={}", sal);
        }

        // 2. Brand-impersonation fixture: all 20 labeled records including Unresolved & OutsideScope
        let brand =
            FormulaGraph::from_json_str(include_str!("../../../fixtures/brand-impersonation.json"))
                .unwrap();
        let records = parse_labeled_jsonl(include_str!(
            "../../../fixtures/brand-impersonation-labeled.jsonl"
        ))
        .unwrap();
        let b_outs = vec![
            "composite_risk".to_string(),
            "signals".to_string(),
            "verdict".to_string(),
        ];
        for rec in &records {
            let p_scalar = eval_point(&brand, &rec.state, None, &b_outs).unwrap();
            let p_pwa = eval_point(
                &brand,
                &rec.state,
                Some((
                    "impersonation_threshold",
                    Rational::from_int(20),
                    Rational::from_int(95),
                )),
                &b_outs,
            )
            .unwrap();
            assert_eq!(p_scalar.outputs, p_pwa.outputs, "rec={}", rec.id);
            assert_eq!(
                p_scalar.active_branches, p_pwa.active_branches,
                "rec={}",
                rec.id
            );
            assert_eq!(p_scalar.citations, p_pwa.citations, "rec={}", rec.id);
        }
    }

    #[test]
    fn tune_2d_exact_area_conservation_witness_parity_and_heatmap_html() {
        let brand =
            FormulaGraph::from_json_str(include_str!("../../../fixtures/brand-impersonation.json"))
                .unwrap();
        let records = parse_labeled_jsonl(include_str!(
            "../../../fixtures/brand-impersonation-labeled.jsonl"
        ))
        .unwrap();

        let rep = tune_2d(
            &brand,
            "impersonation_threshold",
            Rational::from_int(20),
            Rational::from_int(95),
            "visual_weight",
            Rational::from_int(0),
            Rational::from_int(100),
            &records,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
            DEFAULT_MAX_CELLS_2D,
        )
        .unwrap();

        assert_eq!(rep.evaluated_records, 20);
        assert_eq!(rep.total_area, Rational::from_int(7500));
        assert!(rep.cells.len() >= 10);

        // Exact area conservation across all 2D polygons!
        fn sum_bal(vals: &[Rational]) -> Rational {
            match vals.len() {
                0 => Rational::ZERO,
                1 => vals[0],
                n => {
                    let m = n / 2;
                    sum_bal(&vals[..m])
                        .checked_add(sum_bal(&vals[m..]))
                        .unwrap()
                }
            }
        }
        let areas: Vec<Rational> = rep
            .cells
            .iter()
            .map(|c| c.area.to_rational().unwrap())
            .collect();
        assert_eq!(sum_bal(&areas), Rational::from_int(7500));

        // Optimal cell hits exact F1 = 1 (TP=8, FP=0, TN=10, FN=0) with exact positive plateau area.
        let best = rep.best.as_ref().expect("expected feasible 2D optimum");
        assert_eq!((best.tp, best.fp, best.tn, best.fn_count), (8, 0, 10, 0));
        assert_eq!((best.unresolved, best.outside_scope), (1, 1));
        assert_eq!(best.f1, Some(Rational::ONE));
        assert_eq!(best.fpr, Some(Rational::ZERO));
        assert_eq!(best.recall, Some(Rational::ONE));
        assert!(rep.optimal_area_fraction > Rational::ZERO);
        assert!(rep.optimal_area_fraction < Rational::ONE);
        assert!(rep.optimal_cells_count >= 1);

        // Exact Pareto frontier contains the (FPR=0, Recall=1) utopia point!
        assert_eq!(rep.pareto_frontier.len(), 1);
        assert_eq!(rep.pareto_frontier[0].fpr, Some(Rational::ZERO));
        assert_eq!(rep.pareto_frontier[0].recall, Some(Rational::ONE));

        // Direct eval_point witness parity on EVERY polygon cell!
        for cell in &rep.cells {
            let mut tp = 0usize;
            let mut fp = 0usize;
            let mut tn = 0usize;
            let mut fn_c = 0usize;
            let mut unr = 0usize;
            let mut oos = 0usize;
            for rec in &records {
                let mut st = rec.state.clone();
                st.params
                    .insert("impersonation_threshold".to_string(), Some(cell.witness.x));
                st.params
                    .insert("visual_weight".to_string(), Some(cell.witness.y));
                let ev = eval_point(&brand, &st, None, &["verdict".to_string()]).unwrap();
                let truth_pos = rec.expected["verdict"].is_positive("impersonation");
                match &ev.outputs["verdict"] {
                    Outcome::Determined(ScalarValue::Sym(s)) => {
                        match (truth_pos, s == "impersonation") {
                            (true, true) => tp += 1,
                            (false, true) => fp += 1,
                            (false, false) => tn += 1,
                            (true, false) => fn_c += 1,
                        }
                    }
                    Outcome::Unresolved(_) => unr += 1,
                    Outcome::OutsideScope(_) => oos += 1,
                    other => panic!("unexpected verdict: {:?}", other),
                }
            }
            assert_eq!(
                (tp, fp, tn, fn_c, unr, oos),
                (
                    cell.tp,
                    cell.fp,
                    cell.tn,
                    cell.fn_count,
                    cell.unresolved,
                    cell.outside_scope
                ),
                "witness parity failed on cell #{} at {}",
                cell.index,
                cell.witness
            );
        }

        // Fail-closed --max-cells overflow rejection.
        let err = tune_2d(
            &brand,
            "impersonation_threshold",
            Rational::from_int(20),
            Rational::from_int(95),
            "visual_weight",
            Rational::from_int(0),
            Rational::from_int(100),
            &records,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
            5,
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::CellLimitExceeded(5)));

        // Zero-CDN standalone 2D heatmap HTML rendering.
        let html = render_tune_2d_html(&rep);
        assert!(html.contains("<svg") && html.contains("<polygon"));
        assert!(html.contains("#facc15") && html.contains("brand-impersonation-v1-synthetic"));
        assert!(!html.contains("http://") && !html.contains("https://"));
    }

    #[test]
    fn defaulted_inputs_and_strict_missing_distinguish_absent_from_stated() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "absent-vs-default",
            "title": "Absent fact vs declared default",
            "params": [
                { "name": "x", "min": "0", "max": "10", "default": "0" },
                { "name": "z", "min": "0", "max": "10" }
            ],
            "circumstances": [
                { "name": "mode", "values": ["none", "active"], "default": "none" },
                { "name": "req", "values": ["a", "b"] }
            ],
            "nodes": [
                {
                    "id": "y",
                    "expr": {
                        "op": "add",
                        "lhs": { "op": "param", "name": "x" },
                        "rhs": { "op": "const", "value": "1" }
                    }
                },
                {
                    "id": "flag",
                    "expr": {
                        "op": "when",
                        "cond": { "op": "circumstance_eq", "name": "mode", "value": "active" },
                        "then": { "op": "sym", "value": "on" },
                        "else": { "op": "sym", "value": "off" }
                    }
                },
                {
                    "id": "req_flag",
                    "expr": {
                        "op": "when",
                        "cond": { "op": "circumstance_in", "name": "req", "values": ["a"] },
                        "then": { "op": "sym", "value": "yes" },
                        "else": { "op": "sym", "value": "no" }
                    }
                },
                {
                    "id": "z_out",
                    "expr": { "op": "param", "name": "z" }
                }
            ]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let outs = vec![
            "y".to_string(),
            "flag".to_string(),
            "req_flag".to_string(),
            "z_out".to_string(),
        ];

        // 1. Default mode: omitting a circumstance without a default fails closed.
        let empty = StateInput::default();
        assert!(matches!(
            eval_point(&graph, &empty, None, &outs),
            Err(CoreError::InvalidInput(_))
        ));

        // 2. Default mode with required circumstance present: omitted x and mode fall back
        // to declared defaults and are reported in `defaulted`; omitted z (no default) is unresolved.
        let mut omitted = StateInput::default();
        omitted
            .circumstances
            .insert("req".to_string(), "a".to_string());
        let ev_omitted = eval_point(&graph, &omitted, None, &outs).unwrap();
        assert_eq!(
            ev_omitted.outputs["y"],
            Outcome::Determined(ScalarValue::Num(Rational::ONE))
        );
        assert_eq!(
            ev_omitted.outputs["flag"],
            Outcome::Determined(ScalarValue::Sym("off".to_string()))
        );
        assert_eq!(
            ev_omitted.outputs["req_flag"],
            Outcome::Determined(ScalarValue::Sym("yes".to_string()))
        );
        assert_eq!(
            ev_omitted.outputs["z_out"],
            Outcome::Unresolved("z".to_string())
        );
        assert_eq!(
            ev_omitted.defaulted,
            BTreeSet::from(["mode".to_string(), "x".to_string()])
        );

        // 3. Explicitly stating the default values keeps `defaulted` empty (including literal "none").
        let mut stated = omitted.clone();
        stated.params.insert("x".to_string(), Some(Rational::ZERO));
        stated
            .circumstances
            .insert("mode".to_string(), "none".to_string());
        let ev_stated = eval_point(&graph, &stated, None, &outs).unwrap();
        assert_eq!(ev_stated.outputs, ev_omitted.outputs);
        assert!(ev_stated.defaulted.is_empty());

        // 4. Explicitly missing x and mode override their declared defaults and are never defaulted.
        let mut explicit_missing = omitted.clone();
        explicit_missing.params.insert("x".to_string(), None);
        explicit_missing
            .missing_circumstances
            .insert("mode".to_string());
        let ev_missing = eval_point(&graph, &explicit_missing, None, &outs).unwrap();
        assert_eq!(
            ev_missing.outputs["y"],
            Outcome::Unresolved("x".to_string())
        );
        assert_eq!(
            ev_missing.outputs["flag"],
            Outcome::Unresolved("mode".to_string())
        );
        assert!(ev_missing.defaulted.is_empty());
        assert_eq!(
            ev_missing.missing_circumstances,
            BTreeSet::from(["mode".to_string()])
        );

        // 5. strict_missing treats every omitted param and circumstance (with or without default)
        // as unresolved and leaves `defaulted` empty.
        let strict = StateInput {
            strict_missing: true,
            ..Default::default()
        };
        let ev_strict = eval_point(&graph, &strict, None, &outs).unwrap();
        assert_eq!(ev_strict.outputs["y"], Outcome::Unresolved("x".to_string()));
        assert_eq!(
            ev_strict.outputs["flag"],
            Outcome::Unresolved("mode".to_string())
        );
        assert_eq!(
            ev_strict.outputs["req_flag"],
            Outcome::Unresolved("req".to_string())
        );
        assert_eq!(
            ev_strict.outputs["z_out"],
            Outcome::Unresolved("z".to_string())
        );
        assert!(ev_strict.defaulted.is_empty());
        assert_eq!(
            ev_strict.missing_circumstances,
            BTreeSet::from(["mode".to_string(), "req".to_string()])
        );

        // 6. Conflict (both set and marked missing), unknown missing circumstance, and standalone
        // resolve_circumstances/resolve_params_excluding contracts.
        let mut conflict = stated.clone();
        conflict.missing_circumstances.insert("mode".to_string());
        assert!(matches!(
            eval_point(&graph, &conflict, None, &outs),
            Err(CoreError::InvalidInput(_))
        ));
        let mut unknown = stated.clone();
        unknown.missing_circumstances.insert("nope".to_string());
        assert!(matches!(
            eval_point(&graph, &unknown, None, &outs),
            Err(CoreError::InvalidInput(_))
        ));
        // Standalone resolve_params_excluding succeeds even when defaultless circumstance `req` is omitted.
        let resolved_params_only = empty.resolve_params_excluding(&graph, &[]).unwrap();
        assert_eq!(resolved_params_only["x"], Some(Rational::ZERO));
        // Standalone resolve_circumstances fails closed when a circumstance is missing.
        assert!(matches!(
            explicit_missing.resolve_circumstances(&graph),
            Err(CoreError::InvalidInput(_))
        ));

        // 7. eval_point with axis_window defaults omitted axis under standard mode and fails closed
        // under strict_missing; ParamMissing tracks standard default vs explicit null vs strict_missing.
        let ev_axis_default = eval_point(
            &graph,
            &omitted,
            Some(("x", Rational::ZERO, Rational::from_int(10))),
            &["y".to_string()],
        )
        .unwrap();
        assert_eq!(
            ev_axis_default.outputs["y"],
            Outcome::Determined(ScalarValue::Num(Rational::ONE))
        );
        assert!(ev_axis_default.defaulted.contains("x"));
        assert!(matches!(
            eval_point(
                &graph,
                &strict,
                Some(("x", Rational::ZERO, Rational::from_int(10))),
                &["y".to_string()],
            ),
            Err(CoreError::InvalidInput(_))
        ));

        let pm_graph = FormulaGraph::from_json_str(
            r#"{
                "schema": "graphula/v1",
                "id": "param-missing-test",
                "title": "ParamMissing vs default and strict_missing",
                "params": [{ "name": "x", "min": "0", "max": "10", "default": "0" }],
                "circumstances": [],
                "nodes": [
                    {
                        "id": "is_missing",
                        "expr": {
                            "op": "when",
                            "cond": { "op": "param_missing", "name": "x" },
                            "then": { "op": "sym", "value": "missing" },
                            "else": { "op": "sym", "value": "present" }
                        }
                    }
                ]
            }"#,
        )
        .unwrap();
        let pm_out = vec!["is_missing".to_string()];
        let pm_def = eval_point(&pm_graph, &StateInput::default(), None, &pm_out).unwrap();
        assert_eq!(
            pm_def.outputs["is_missing"],
            Outcome::Determined(ScalarValue::Sym("present".to_string()))
        );
        assert_eq!(pm_def.defaulted, BTreeSet::from(["x".to_string()]));
        let mut pm_null = StateInput::default();
        pm_null.params.insert("x".to_string(), None);
        let pm_null_ev = eval_point(&pm_graph, &pm_null, None, &pm_out).unwrap();
        assert_eq!(
            pm_null_ev.outputs["is_missing"],
            Outcome::Determined(ScalarValue::Sym("missing".to_string()))
        );
        assert!(pm_null_ev.defaulted.is_empty());
        let pm_strict = StateInput {
            strict_missing: true,
            ..Default::default()
        };
        let pm_strict_ev = eval_point(&pm_graph, &pm_strict, None, &pm_out).unwrap();
        assert_eq!(
            pm_strict_ev.outputs["is_missing"],
            Outcome::Determined(ScalarValue::Sym("missing".to_string()))
        );
        assert!(pm_strict_ev.defaulted.is_empty());

        // 8. verify_against_oracle fails closed rather than dropping missing circumstances.
        let verify_err = verify_against_oracle(
            &graph,
            "true",
            "test.rule",
            "x",
            Rational::ZERO,
            Rational::from_int(10),
            &strict,
            "y",
            "usd",
            &std::collections::BTreeMap::new(),
            None,
        )
        .unwrap_err();
        assert!(matches!(verify_err, CoreError::InvalidInput(_)));
    }

    #[test]
    fn missing_circumstance_agrees_across_point_1d_and_2d_and_boolean_order() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "missing-circ-agreement",
            "title": "Missing circumstance agreement across evaluators",
            "params": [
                { "name": "x", "min": "0", "max": "100", "default": "10" },
                { "name": "y", "min": "0", "max": "100", "default": "20" },
                { "name": "extra", "min": "0", "max": "10", "default": "5" }
            ],
            "circumstances": [
                { "name": "tier", "values": ["std", "vip"], "default": "std" },
                { "name": "region", "values": ["us", "eu", "uk"], "default": "us" }
            ],
            "nodes": [
                {
                    "id": "and_ab",
                    "expr": {
                        "op": "when",
                        "cond": {
                            "op": "and",
                            "args": [
                                { "op": "circumstance_eq", "name": "tier", "value": "vip" },
                                { "op": "cmp", "cmp": ">=", "lhs": { "op": "param", "name": "x" }, "rhs": { "op": "const", "value": "50" } }
                            ]
                        },
                        "then": { "op": "sym", "value": "yes" },
                        "else": { "op": "sym", "value": "no" }
                    }
                },
                {
                    "id": "and_ba",
                    "expr": {
                        "op": "when",
                        "cond": {
                            "op": "and",
                            "args": [
                                { "op": "cmp", "cmp": ">=", "lhs": { "op": "param", "name": "x" }, "rhs": { "op": "const", "value": "50" } },
                                { "op": "circumstance_eq", "name": "tier", "value": "vip" }
                            ]
                        },
                        "then": { "op": "sym", "value": "yes" },
                        "else": { "op": "sym", "value": "no" }
                    }
                },
                {
                    "id": "or_ab",
                    "expr": {
                        "op": "when",
                        "cond": {
                            "op": "or",
                            "args": [
                                { "op": "circumstance_in", "name": "region", "values": ["eu", "uk"] },
                                { "op": "cmp", "cmp": ">=", "lhs": { "op": "param", "name": "y" }, "rhs": { "op": "const", "value": "80" } }
                            ]
                        },
                        "then": { "op": "sym", "value": "hit" },
                        "else": { "op": "sym", "value": "miss" }
                    }
                }
            ]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let outs = vec![
            "and_ab".to_string(),
            "and_ba".to_string(),
            "or_ab".to_string(),
        ];

        // Standard atlas2d reports non-swept defaulted inputs only (excludes x and y).
        let default_a2d = discretize_2d(
            &graph,
            "x",
            Rational::ZERO,
            Rational::from_int(100),
            "y",
            Rational::ZERO,
            Rational::from_int(100),
            &StateInput::default(),
            &outs,
            DEFAULT_MAX_CELLS_2D,
        )
        .unwrap();
        assert_eq!(
            default_a2d.defaulted,
            BTreeSet::from([
                "extra".to_string(),
                "region".to_string(),
                "tier".to_string()
            ])
        );

        // Under strict_missing, x and y are swept cleanly while tier, region, extra are unresolved.
        let strict = StateInput {
            strict_missing: true,
            ..Default::default()
        };
        let a2d = discretize_2d(
            &graph,
            "x",
            Rational::ZERO,
            Rational::from_int(100),
            "y",
            Rational::ZERO,
            Rational::from_int(100),
            &strict,
            &outs,
            DEFAULT_MAX_CELLS_2D,
        )
        .unwrap();
        assert!(a2d.defaulted.is_empty());
        assert_eq!(
            a2d.missing_circumstances,
            BTreeSet::from(["region".to_string(), "tier".to_string()])
        );
        assert_eq!(a2d.regimes.len(), 4);

        // Verify 2D regimes, 1D slices, and direct point evaluation agree at every quadrant witness.
        for reg in &a2d.regimes {
            assert_eq!(
                reg.outputs["and_ab"].at_witness,
                reg.outputs["and_ba"].at_witness
            );
            let mut pt_state = strict.clone();
            pt_state.params.insert("x".to_string(), Some(reg.witness.x));
            pt_state.params.insert("y".to_string(), Some(reg.witness.y));
            let pt = eval_point(&graph, &pt_state, None, &outs).unwrap();
            let a1d = discretize_1d(
                &graph,
                "x",
                Rational::ZERO,
                Rational::from_int(100),
                &pt_state,
                &outs,
            )
            .unwrap();
            assert!(a1d.defaulted.is_empty());
            let r1d = a1d
                .regimes
                .iter()
                .find(|r| r.interval.contains(reg.witness.x))
                .unwrap();
            for oid in &outs {
                let v1d = r1d.outputs[oid]
                    .formula
                    .clone()
                    .try_map(|f| f.eval_at(reg.witness.x))
                    .unwrap();
                assert_eq!(pt.outputs[oid], reg.outputs[oid].at_witness);
                assert_eq!(v1d, reg.outputs[oid].at_witness);
            }
            // Spot-check settling semantics: x < 50 settles `and` to "no" despite missing tier.
            if reg.witness.x < Rational::from_int(50) {
                assert_eq!(
                    pt.outputs["and_ab"],
                    Outcome::Determined(ScalarValue::Sym("no".to_string()))
                );
            } else {
                assert_eq!(
                    pt.outputs["and_ab"],
                    Outcome::Unresolved("tier".to_string())
                );
            }
            // y >= 80 settles `or` to "hit" despite missing region.
            if reg.witness.y >= Rational::from_int(80) {
                assert_eq!(
                    pt.outputs["or_ab"],
                    Outcome::Determined(ScalarValue::Sym("hit".to_string()))
                );
            } else {
                assert_eq!(
                    pt.outputs["or_ab"],
                    Outcome::Unresolved("region".to_string())
                );
            }
        }
    }

    #[test]
    fn batch_explain_and_tune_respect_missing_circumstances_and_strict_missing() {
        let brand =
            FormulaGraph::from_json_str(include_str!("../../../fixtures/brand-impersonation.json"))
                .unwrap();

        // Batch JSONL supports null circumstances alongside omitted defaults.
        let batch_jsonl = concat!(
            r#"{"id":"r1","circumstances":{},"params":{"visual_similarity":"90"}}"#,
            "\n",
            r#"{"id":"r2","circumstances":{"allowlist_status":null,"tld_tier":"standard","content_availability":"rendered"},"params":{"visual_similarity":"90","lexical_similarity":"90","login_form_score":"90","domain_age_days":"5","cert_age_days":"5","hosting_trust":"10"}}"#,
            "\n"
        );
        let mut records = parse_batch_jsonl(batch_jsonl).unwrap();
        let rep_default = batch_eval(&brand, None, &records, &["verdict".to_string()]).unwrap();
        assert_eq!(rep_default.defaulted_records, 2);
        assert!(rep_default.items[0].defaulted.contains("allowlist_status"));
        assert!(rep_default.items[0]
            .defaulted
            .contains("lexical_similarity"));
        // r2 explicitly marked allowlist_status null -> unresolved(allowlist_status), NOT defaulted!
        assert!(!rep_default.items[1].defaulted.contains("allowlist_status"));
        assert_eq!(
            rep_default.items[1].outputs["verdict"],
            Outcome::Unresolved("allowlist_status".to_string())
        );

        // Enabling strict_missing eliminates all defaulting on r1 and turns omitted inputs unresolved.
        for rec in &mut records {
            rec.state.strict_missing = true;
        }
        let rep_strict = batch_eval(&brand, None, &records, &["verdict".to_string()]).unwrap();
        assert_eq!(rep_strict.defaulted_records, 0);
        assert!(rep_strict.items[0].defaulted.is_empty());
        assert!(matches!(
            rep_strict.items[0].outputs["verdict"],
            Outcome::Unresolved(_)
        ));

        // Explain surfaces defaulted inputs under default mode and clears them under strict_missing.
        let mut st = StateInput::default();
        st.params.insert(
            "visual_similarity".to_string(),
            Some(Rational::from_int(80)),
        );
        let exp_default = explain_point(&brand, &st, &["verdict".to_string()], &[], None).unwrap();
        assert!(exp_default.defaulted.contains("allowlist_status"));
        assert!(!exp_default.defaulted.contains("visual_similarity"));
        st.strict_missing = true;
        let exp_strict = explain_point(&brand, &st, &["verdict".to_string()], &[], None).unwrap();
        assert!(exp_strict.defaulted.is_empty());
        assert!(matches!(
            exp_strict.base_outputs["verdict"],
            Outcome::Unresolved(_)
        ));

        // Labeled JSONL also accepts null circumstances and strict_missing during tune_1d & tune_2d:
        // l1 is fully specified (impersonation), l2 has explicit null circumstance (always unresolved),
        // l3 omits defaulted `lexical_similarity` (benign under standard defaults, unresolved under strict_missing).
        let labeled_jsonl = concat!(
            r#"{"id":"l1","circumstances":{"allowlist_status":"none","tld_tier":"standard","content_availability":"rendered"},"params":{"visual_similarity":"90","lexical_similarity":"90","login_form_score":"90","domain_age_days":"5","cert_age_days":"5","hosting_trust":"10","impersonation_threshold":"65","visual_weight":"50"},"expected":{"verdict":"impersonation"}}"#,
            "\n",
            r#"{"id":"l2","circumstances":{"allowlist_status":null,"tld_tier":"standard","content_availability":"rendered"},"params":{"visual_similarity":"10","lexical_similarity":"10","login_form_score":"10","domain_age_days":"300","cert_age_days":"100","hosting_trust":"90","impersonation_threshold":"65","visual_weight":"50"},"expected":{"verdict":"benign"}}"#,
            "\n",
            r#"{"id":"l3","circumstances":{"allowlist_status":"none","tld_tier":"standard","content_availability":"rendered"},"params":{"visual_similarity":"10","login_form_score":"10","domain_age_days":"300","cert_age_days":"100","hosting_trust":"90","impersonation_threshold":"65","visual_weight":"50"},"expected":{"verdict":"benign"}}"#,
            "\n"
        );
        let labeled_default = parse_labeled_jsonl(labeled_jsonl).unwrap();
        let t1_def = tune_1d(
            &brand,
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &labeled_default,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
        )
        .unwrap();
        assert_eq!(t1_def.best.as_ref().unwrap().tp, 1);
        assert_eq!(t1_def.best.as_ref().unwrap().tn, 1);
        assert_eq!(t1_def.best.as_ref().unwrap().unresolved, 1);

        let t2_def = tune_2d(
            &brand,
            "impersonation_threshold",
            Rational::from_int(20),
            Rational::from_int(95),
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &labeled_default,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
            DEFAULT_MAX_CELLS_2D,
        )
        .unwrap();
        assert_eq!(t2_def.best.as_ref().unwrap().tp, 1);
        assert_eq!(t2_def.best.as_ref().unwrap().tn, 1);
        assert_eq!(t2_def.best.as_ref().unwrap().unresolved, 1);

        let mut labeled_strict = labeled_default;
        for rec in &mut labeled_strict {
            rec.state.strict_missing = true;
        }
        let t1_strict = tune_1d(
            &brand,
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &labeled_strict,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
        )
        .unwrap();
        assert_eq!(t1_strict.best.as_ref().unwrap().tp, 1);
        assert_eq!(t1_strict.best.as_ref().unwrap().tn, 0);
        assert_eq!(t1_strict.best.as_ref().unwrap().unresolved, 2);

        let t2_strict = tune_2d(
            &brand,
            "impersonation_threshold",
            Rational::from_int(20),
            Rational::from_int(95),
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &labeled_strict,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
            DEFAULT_MAX_CELLS_2D,
        )
        .unwrap();
        assert_eq!(t2_strict.best.as_ref().unwrap().tp, 1);
        assert_eq!(t2_strict.best.as_ref().unwrap().tn, 0);
        assert_eq!(t2_strict.best.as_ref().unwrap().unresolved, 2);
    }

    #[test]
    fn html_inspectors_escape_untrusted_strings_at_innerhtml_sink() {
        // Citations, output ids, branch ids and record ids are user-supplied free text; the
        // inspector panels must HTML-escape them client-side, not just protect the <script>.
        let payload = "<img src=x onerror=alert(1)>";
        let json = format!(
            r#"{{
            "schema": "graphula/v1",
            "id": "xss-probe",
            "title": "Inspector escaping probe",
            "params": [{{"name": "x", "min": "0", "max": "10", "default": "5"}}],
            "nodes": [
                {{
                    "id": "y",
                    "citations": ["{payload}"],
                    "expr": {{"op": "param", "name": "x"}}
                }}
            ]
        }}"#
        );
        let graph = FormulaGraph::from_json_str(&json).unwrap();
        let atlas = discretize_1d(
            &graph,
            "x",
            Rational::from_int(0),
            Rational::from_int(10),
            &StateInput::default(),
            &["y".to_string()],
        )
        .unwrap();
        let html = render_atlas_1d_html(&atlas, None);
        assert!(
            !html.contains(payload),
            "raw payload leaked into exported HTML"
        );
        assert!(html.contains("function esc(v)"));
        assert!(html.contains("esc(r.citations || 'none')"));

        // Every inspector in every renderer must route each interpolated field through esc().
        let src = include_str!("html.rs");
        let mut sinks = 0;
        for block in src.split("innerHTML =").skip(1) {
            let body = block.split("}}").next().unwrap_or("");
            sinks += 1;
            for unsafe_concat in ["+ r.", "+ c.", "+ (r.", "+ (c."] {
                assert!(
                    !body.contains(unsafe_concat),
                    "unescaped inspector field `{unsafe_concat}` in:\n{body}"
                );
            }
        }
        assert_eq!(sinks, 4, "expected four inspector innerHTML sinks");
    }

    fn deep_first_match_graph(n: usize) -> FormulaGraph {
        let mut cases = String::new();
        for i in 0..n {
            if i > 0 {
                cases.push(',');
            }
            cases.push_str(&format!(
                r#"{{"name":"c{}","cond":{{"op":"circumstance_eq","name":"mode","value":"never"}},"then":{{"op":"const","value":"{}"}}}}"#,
                i,
                i % 7
            ));
        }
        let json = format!(
            r#"{{
            "schema": "graphula/v1",
            "id": "deep-first-match",
            "title": "Deep first_match",
            "params": [
                {{"name": "x", "min": "0", "max": "100", "default": "10"}},
                {{"name": "y", "min": "0", "max": "100", "default": "10"}}
            ],
            "circumstances": [
                {{"name": "mode", "values": ["a", "never"], "default": "a"}}
            ],
            "nodes": [
                {{
                    "id": "out",
                    "expr": {{
                        "op": "first_match",
                        "label": "deep",
                        "cases": [{}],
                        "default": {{"op": "param", "name": "x"}}
                    }}
                }}
            ]
        }}"#,
            cases
        );
        FormulaGraph::from_json_str(&json).unwrap()
    }

    fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(f)
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn first_match_with_huge_case_count_does_not_overflow_stack_1d() {
        on_small_stack(|| {
            let graph = deep_first_match_graph(200_000);
            let atlas = discretize_1d(
                &graph,
                "x",
                Rational::from_int(0),
                Rational::from_int(100),
                &StateInput::default(),
                &["out".to_string()],
            )
            .unwrap();
            assert_eq!(atlas.regimes.len(), 1);
            assert!(atlas.regimes[0].active_branches.contains("deep:default"));
        });
    }

    #[test]
    fn first_match_with_huge_case_count_does_not_overflow_stack_2d() {
        on_small_stack(|| {
            let graph = deep_first_match_graph(200_000);
            let atlas = discretize_2d(
                &graph,
                "x",
                Rational::from_int(0),
                Rational::from_int(100),
                "y",
                Rational::from_int(0),
                Rational::from_int(100),
                &StateInput::default(),
                &["out".to_string()],
                DEFAULT_MAX_CELLS_2D,
            )
            .unwrap();
            assert_eq!(atlas.regimes.len(), 1);
        });
    }

    #[test]
    fn first_match_branch_tags_and_regimes_are_stable() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "fm-small",
            "title": "Small first_match",
            "params": [{"name": "x", "min": "0", "max": "100", "default": "10"}],
            "nodes": [{
                "id": "out",
                "expr": {
                    "op": "first_match",
                    "label": "p",
                    "cases": [
                        {"name": "lo", "cond": {"op": "cmp", "cmp": "<", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "10"}}, "then": {"op": "sym", "value": "A"}},
                        {"name": "mid", "cond": {"op": "cmp", "cmp": "<", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "60"}}, "then": {"op": "sym", "value": "B"}},
                        {"name": "hi", "cond": {"op": "cmp", "cmp": "<", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "90"}}, "then": {"op": "sym", "value": "C"}}
                    ],
                    "default": {"op": "sym", "value": "D"}
                }
            }]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let atlas = discretize_1d(
            &graph,
            "x",
            Rational::from_int(0),
            Rational::from_int(100),
            &StateInput::default(),
            &["out".to_string()],
        )
        .unwrap();
        let got: Vec<(String, Vec<String>)> = atlas
            .regimes
            .iter()
            .map(|r| {
                (
                    format!("{}", r.interval.lo),
                    r.active_branches.iter().cloned().collect(),
                )
            })
            .collect();
        let expect: Vec<(String, Vec<String>)> = [
            ("0", "p:lo"),
            ("10", "p:mid"),
            ("60", "p:hi"),
            ("90", "p:default"),
        ]
        .iter()
        .map(|(lo, tag)| (lo.to_string(), vec![tag.to_string()]))
        .collect();
        assert_eq!(got, expect);
    }

    #[test]
    fn unvalidated_empty_graph_returns_error_instead_of_panicking() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "empty-guard",
            "title": "Empty Guard",
            "params": [{"name": "x", "min": "0", "max": "10", "default": "5"}],
            "nodes": [{"id": "out", "expr": {"op": "param", "name": "x"}}]
        }"#;
        let mut graph = FormulaGraph::from_json_str(json).unwrap();
        graph.nodes.clear();

        let err_sel = select_outputs(&graph, &[]).unwrap_err();
        assert!(
            matches!(err_sel, CoreError::InvalidInput(_)),
            "{:?}",
            err_sel
        );

        let err_eval = eval_point(&graph, &StateInput::default(), None, &[]).unwrap_err();
        assert!(
            matches!(err_eval, CoreError::InvalidInput(_)),
            "{:?}",
            err_eval
        );

        let err_1d = discretize_1d(
            &graph,
            "x",
            Rational::ZERO,
            Rational::from_int(10),
            &StateInput::default(),
            &[],
        )
        .unwrap_err();
        assert!(matches!(err_1d, CoreError::InvalidInput(_)), "{:?}", err_1d);
    }
}
