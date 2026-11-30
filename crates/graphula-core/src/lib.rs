pub mod engine;
pub mod oracle;
pub mod poly2d;
pub mod pwa;

pub use engine::{
    analyze_cliffs, diff_scenarios, discretize_1d, eval_point, select_outputs, Atlas, Boundary,
    BoundaryKind, CliffProximity, CliffReport, PointEval, Regime, RegimeOutput, ScenarioDiff,
    StateInput,
};
pub use oracle::{
    invoke_oracle_batch, probe_oracle_1d, verify_against_oracle, ProbeReport, ProbedModel,
    ProbedRegime, VerifyReport, WitnessMismatch, WitnessRequest, WitnessResponse,
};
pub use poly2d::{
    discretize_2d, Adjacency2D, Affine2D, Atlas2D, CellFormula2D, Point2D, Polygon, Regime2D,
    RegimeOutput2D, DEFAULT_MAX_CELLS_2D,
};
pub use pwa::{
    Affine, CellFormula, CellVal, CoreError, Interval, Pwa, PwaBool, PwaNum, PwaVal, ScalarValue,
    Segment,
};

#[cfg(test)]
mod tests {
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
}
