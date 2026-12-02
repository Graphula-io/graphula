pub mod json;
pub mod model;
pub mod outcome;
pub mod rational;
pub mod wide;

pub use json::{parse_json, JsonError, JsonValue};
pub use model::{
    BracketTier, CircumstanceDef, CmpOp, Condition, Expr, FormulaGraph, IrError, MatchCase,
    NodeDef, ParamDef, ValueType, SCHEMA_V1, WITNESS_SCHEMA_V1,
};
pub use outcome::Outcome;
pub use rational::{Rational, RationalError};
pub use wide::{WideRational, WideSum};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_exact_decimal_and_arithmetic() {
        let a = Rational::parse_exact("0.1").unwrap();
        let b = Rational::parse_exact("0.2").unwrap();
        let c = Rational::parse_exact("0.3").unwrap();
        assert_eq!(a.checked_add(b).unwrap(), c);
        assert_eq!(c.to_exact_string(), "0.3");

        let frac = Rational::parse_exact("-100.50").unwrap();
        assert_eq!(frac.num(), -201);
        assert_eq!(frac.den(), 2);
        assert_eq!(frac.to_exact_string(), "-100.5");

        let third = Rational::new(1, 3).unwrap();
        assert_eq!(third.to_exact_string(), "1/3");
        assert_eq!(third.to_fixed_decimal(2), "0.33");
    }

    #[test]
    fn rational_overflow_and_div_zero_are_errors() {
        assert_eq!(Rational::new(1, 0), Err(RationalError::ZeroDenominator));
        let big = Rational::from_int(i128::MAX);
        assert_eq!(big.checked_add(Rational::ONE), Err(RationalError::Overflow));
    }

    #[test]
    fn outcome_precedence_outside_over_unresolved_over_determined() {
        let out: Outcome<i32> = Outcome::combine(
            Outcome::Unresolved("basis".to_string()),
            Outcome::OutsideScope("year".to_string()),
            |a: i32, b: i32| Ok::<i32, ()>(a + b),
        )
        .unwrap();
        assert_eq!(out, Outcome::OutsideScope("year".to_string()));

        let out2: Outcome<i32> = Outcome::combine(
            Outcome::Determined(10),
            Outcome::Unresolved("income".to_string()),
            |a: i32, b: i32| Ok::<i32, ()>(a + b),
        )
        .unwrap();
        assert_eq!(out2, Outcome::Unresolved("income".to_string()));
    }

    #[test]
    fn json_rejects_float_in_formula_graph_and_cycles() {
        let with_float = r#"{
            "schema": "graphula/v1",
            "id": "bad-float",
            "title": "Bad Float",
            "nodes": [{"id": "a", "expr": {"op": "const", "value": 0.24}}]
        }"#;
        let err = FormulaGraph::from_json_str(with_float).unwrap_err();
        assert!(err.to_string().contains("floating-point"), "got: {}", err);

        let cyclic = r#"{
            "schema": "graphula/v1",
            "id": "bad-cycle",
            "title": "Cycle",
            "nodes": [
                {"id": "a", "expr": {"op": "ref", "node": "b"}},
                {"id": "b", "expr": {"op": "ref", "node": "a"}}
            ]
        }"#;
        let err2 = FormulaGraph::from_json_str(cyclic).unwrap_err();
        assert!(
            err2.to_string().contains("cycles forbidden"),
            "got: {}",
            err2
        );
    }

    #[test]
    fn static_type_checker_validates_sym_set_and_rejects_mismatches() {
        let valid_typed = r#"{
            "schema": "graphula/v1",
            "id": "typed-ok",
            "title": "Typed OK",
            "params": [{"name": "score", "min": "0", "max": "100", "default": "50"}],
            "nodes": [
                {
                    "id": "flags",
                    "expr": {
                        "op": "set_union",
                        "args": [
                            {"op": "tags", "values": ["base"]},
                            {
                                "op": "tag_if",
                                "label": "hi",
                                "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "score"}, "rhs": {"op": "const", "value": "70"}},
                                "tag": "high"
                            }
                        ]
                    }
                },
                {
                    "id": "verdict",
                    "expr": {
                        "op": "first_match",
                        "label": "policy",
                        "cases": [
                            {
                                "name": "escalate",
                                "cond": {"op": "has_tag", "expr": {"op": "ref", "node": "flags"}, "tag": "high"},
                                "then": {"op": "sym", "value": "block"}
                            }
                        ],
                        "default": {"op": "sym", "value": "allow"}
                    }
                }
            ]
        }"#;
        let g = FormulaGraph::from_json_str(valid_typed).unwrap();
        assert_eq!(g.node_def("flags").unwrap().value_type, ValueType::Set);
        assert_eq!(g.node_def("verdict").unwrap().value_type, ValueType::Sym);

        let mixed = r#"{
            "schema": "graphula/v1",
            "id": "typed-bad",
            "title": "Typed Bad",
            "nodes": [
                {"id": "s", "expr": {"op": "sym", "value": "block"}},
                {"id": "bad", "expr": {"op": "add", "lhs": {"op": "ref", "node": "s"}, "rhs": {"op": "const", "value": "1"}}}
            ]
        }"#;
        let err = FormulaGraph::from_json_str(mixed).unwrap_err();
        assert!(err.to_string().contains("type mismatch"), "got: {}", err);
    }
}
