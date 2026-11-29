pub mod engine;
pub mod pwa;

pub use engine::{
    analyze_cliffs, diff_scenarios, discretize_1d, eval_point, Atlas, Boundary, BoundaryKind,
    CliffProximity, CliffReport, PointEval, Regime, RegimeOutput, ScenarioDiff, StateInput,
};
pub use pwa::{Affine, CellVal, CoreError, Interval, Pwa, PwaBool, PwaNum, Segment};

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
            Outcome::Determined(Affine {
                slope: Rational::ONE,
                intercept: Rational::from_int(-80)
            })
        );
        assert_eq!(
            atlas.regimes[1].outputs["realized"].formula,
            Outcome::Determined(Affine::constant(Rational::ZERO))
        );
        assert_eq!(
            atlas.regimes[2].outputs["realized"].formula,
            Outcome::Determined(Affine {
                slope: Rational::ONE,
                intercept: Rational::from_int(-100)
            })
        );

        assert_eq!(atlas.boundaries.len(), 2);
        assert_eq!(atlas.boundaries[0].at, Rational::from_int(80));
        assert_eq!(atlas.boundaries[0].kind, BoundaryKind::Kink);
        assert_eq!(atlas.boundaries[1].at, Rational::from_int(100));
        assert_eq!(atlas.boundaries[1].kind, BoundaryKind::Kink);

        // Verify outsideScope and unresolved strata
        let mut st_out = StateInput::default();
        st_out
            .circumstances
            .insert("basis_mode".to_string(), "special_treatment".to_string());
        let out_atlas = discretize_1d(
            &graph,
            "proceeds",
            Rational::from_int(0),
            Rational::from_int(200),
            &st_out,
            &["realized".to_string()],
        )
        .unwrap();
        assert_eq!(out_atlas.regimes.len(), 1);
        assert_eq!(
            out_atlas.regimes[0].outputs["realized"].formula,
            Outcome::OutsideScope("special basis or adjustment rule".to_string())
        );

        let mut st_missing = StateInput::default();
        st_missing
            .params
            .insert("carryover_basis".to_string(), None);
        let unres = discretize_1d(
            &graph,
            "proceeds",
            Rational::from_int(0),
            Rational::from_int(200),
            &st_missing,
            &["realized".to_string()],
        )
        .unwrap();
        assert_eq!(
            unres.regimes[0].outputs["realized"].formula,
            Outcome::Unresolved("carryover_basis".to_string())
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
        // 200 -> kink (-1 slope), 400 -> kink (+1 slope), 500 -> cliff (-100 value jump!)
        assert_eq!(report.atlas.boundaries[0].at, Rational::from_int(200));
        assert_eq!(report.atlas.boundaries[0].kind, BoundaryKind::Kink);
        assert_eq!(report.atlas.boundaries[1].at, Rational::from_int(400));
        assert_eq!(report.atlas.boundaries[1].kind, BoundaryKind::Kink);
        assert_eq!(report.atlas.boundaries[2].at, Rational::from_int(500));
        assert_eq!(report.atlas.boundaries[2].kind, BoundaryKind::Cliff);
        assert_eq!(
            report.atlas.boundaries[2].value_jumps["subsidy"],
            Rational::from_int(-100)
        );

        let prox = report.proximity.unwrap();
        assert_eq!(prox.nearest_lower.unwrap().0, Rational::from_int(100));
        assert_eq!(prox.nearest_upper.unwrap().0, Rational::from_int(100));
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
}
