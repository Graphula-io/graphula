pub mod json;
pub mod model;
pub mod outcome;
pub mod rational;
pub mod wide;

pub use json::{parse_json, write_escaped_json_string, JsonError, JsonValue};
pub use model::{
    BracketTier, CircumstanceDef, CircumstanceKind, CmpOp, Condition, Expr, FormulaGraph, IrError,
    MatchCase, NodeDef, ParamDef, ValueType, SCHEMA_V1, WITNESS_SCHEMA_V1,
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
    fn rational_fast_paths_preserve_reduction_and_overflow_semantics() {
        // gcd_u128 across u64 fast path and >64-bit drop-down
        let p = (1u128 << 80) + 13;
        assert_eq!(rational::gcd_u128(p * 35, p * 49), p * 7);
        assert_eq!(rational::gcd_u128(48, 18), 6);
        assert_eq!(rational::gcd_u128(0, p), p);

        // checked_add: same denominator, coprime denominators, shared factor, cancellation to zero
        let third = Rational::new(1, 3).unwrap();
        let two_thirds = Rational::new(2, 3).unwrap();
        assert_eq!(third.checked_add(two_thirds).unwrap(), Rational::ONE);
        assert_eq!(
            third.checked_add(third.checked_neg().unwrap()).unwrap(),
            Rational::ZERO
        );
        let sixth = Rational::new(1, 6).unwrap();
        let tenth = Rational::new(1, 10).unwrap();
        let sum = sixth.checked_add(tenth).unwrap();
        assert_eq!((sum.num(), sum.den()), (4, 15));
        let coprime_sum = Rational::new(2, 7)
            .unwrap()
            .checked_add(Rational::new(3, 11).unwrap())
            .unwrap();
        assert_eq!((coprime_sum.num(), coprime_sum.den()), (43, 77));

        // checked_mul and checked_div: cross-reduction stays reduced and handles signs & i128::MIN
        let a = Rational::new(-15, 28).unwrap();
        let b = Rational::new(14, 25).unwrap();
        let prod = a.checked_mul(b).unwrap();
        assert_eq!((prod.num(), prod.den()), (-3, 10));
        let quot = a.checked_div(b).unwrap();
        assert_eq!((quot.num(), quot.den()), (-375, 392));
        let quot_cancel = a.checked_div(Rational::new(25, 14).unwrap()).unwrap();
        assert_eq!((quot_cancel.num(), quot_cancel.den()), (-3, 10));
        assert_eq!(
            Rational::ONE.checked_div(Rational::from_int(i128::MIN)),
            Err(RationalError::Overflow)
        );
        assert_eq!(
            Rational::ONE.checked_div(Rational::ZERO),
            Err(RationalError::ZeroDenominator)
        );
        assert_eq!(
            Rational::ZERO
                .checked_div(Rational::from_int(i128::MIN))
                .unwrap(),
            Rational::ZERO
        );
        assert_eq!(
            Rational::ONE.checked_div(Rational::from_int(i128::MIN)),
            Err(RationalError::Overflow)
        );
        // i128::MIN reduction on checked_add with common denominator factor
        let half_min = Rational::new(i128::MIN / 2, 2).unwrap();
        assert_eq!(
            half_min.checked_add(half_min).unwrap(),
            Rational::new(i128::MIN / 2, 1).unwrap()
        );

        // Zero-alloc decimal parse_exact edge cases
        assert_eq!(
            Rational::parse_exact(".5").unwrap(),
            Rational::new(1, 2).unwrap()
        );
        assert_eq!(
            Rational::parse_exact("-.25").unwrap(),
            Rational::new(-1, 4).unwrap()
        );
        assert_eq!(Rational::parse_exact("0.000").unwrap(), Rational::ZERO);
        assert!(matches!(
            Rational::parse_exact("12a.34"),
            Err(RationalError::InvalidFormat(_))
        ));
        assert!(matches!(
            Rational::parse_exact("."),
            Err(RationalError::InvalidFormat(_))
        ));
        assert_eq!(
            Rational::parse_exact("999999999999999999999999999999999999999.1"),
            Err(RationalError::Overflow)
        );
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

    #[test]
    fn set_circumstance_parsing_and_predicate_validation() {
        let valid = r#"{
            "schema": "graphula/v1",
            "id": "set-policy",
            "title": "Set Policy",
            "circumstances": [
                {"name": "tier", "values": ["dev", "prod"], "default": "dev"},
                {"name": "domains", "kind": "set", "values": ["web", "database", "payment", "personal"], "default": ["web"]}
            ],
            "nodes": [
                {
                    "id": "controls",
                    "expr": {
                        "op": "set_union",
                        "args": [
                            {"op": "tag_if", "cond": {"op": "set_intersects", "name": "domains", "values": ["payment", "personal"]}, "tag": "encrypt"},
                            {"op": "tag_if", "cond": {"op": "set_contains", "name": "domains", "value": "web"}, "tag": "waf"},
                            {"op": "tag_if", "cond": {"op": "set_contains", "name": "domains", "values": ["web", "database"]}, "tag": "segment"},
                            {"op": "tag_if", "cond": {"op": "set_subset", "name": "domains", "values": ["web"]}, "tag": "web_only"}
                        ]
                    }
                }
            ]
        }"#;
        let g = FormulaGraph::from_json_str(valid).expect("valid set graph");
        let tier = g.circumstance_def("tier").unwrap();
        assert_eq!(tier.kind, CircumstanceKind::Scalar);
        let dom = g.circumstance_def("domains").unwrap();
        assert_eq!(dom.kind, CircumstanceKind::Set);
        assert_eq!(
            dom.default_set
                .as_ref()
                .unwrap()
                .iter()
                .cloned()
                .collect::<Vec<_>>(),
            vec!["web".to_string()]
        );

        // Scalar predicate on set circumstance rejected
        let bad_scalar_on_set = r#"{
            "schema": "graphula/v1",
            "id": "bad1",
            "title": "Bad 1",
            "circumstances": [{"name": "d", "kind": "set", "values": ["a", "b"]}],
            "nodes": [{"id": "n", "expr": {"op": "when", "cond": {"op": "circumstance_eq", "name": "d", "value": "a"}, "then": {"op": "const", "value": "1"}, "else": {"op": "const", "value": "0"}}}]
        }"#;
        assert!(FormulaGraph::from_json_str(bad_scalar_on_set)
            .unwrap_err()
            .to_string()
            .contains("set circumstance"));

        // Set predicate on scalar circumstance rejected
        let bad_set_on_scalar = r#"{
            "schema": "graphula/v1",
            "id": "bad2",
            "title": "Bad 2",
            "circumstances": [{"name": "s", "values": ["a", "b"]}],
            "nodes": [{"id": "n", "expr": {"op": "when", "cond": {"op": "set_intersects", "name": "s", "values": ["a"]}, "then": {"op": "const", "value": "1"}, "else": {"op": "const", "value": "0"}}}]
        }"#;
        assert!(FormulaGraph::from_json_str(bad_set_on_scalar)
            .unwrap_err()
            .to_string()
            .contains("scalar circumstance"));

        // Undeclared value in set default rejected
        let bad_default = r#"{
            "schema": "graphula/v1",
            "id": "bad3",
            "title": "Bad 3",
            "circumstances": [{"name": "d", "kind": "set", "values": ["a"], "default": ["bogus"]}],
            "nodes": [{"id": "n", "expr": {"op": "const", "value": "1"}}]
        }"#;
        assert!(FormulaGraph::from_json_str(bad_default)
            .unwrap_err()
            .to_string()
            .contains("not in declared universe"));

        // Scalar string default on set circumstance rejected
        let bad_str_default = r#"{
            "schema": "graphula/v1",
            "id": "bad4",
            "title": "Bad 4",
            "circumstances": [{"name": "d", "kind": "set", "values": ["a"], "default": "a"}],
            "nodes": [{"id": "n", "expr": {"op": "const", "value": "1"}}]
        }"#;
        assert!(FormulaGraph::from_json_str(bad_str_default)
            .unwrap_err()
            .to_string()
            .contains("expected JSON array"));

        // Both value and values on set_contains rejected
        let bad_both = r#"{
            "schema": "graphula/v1",
            "id": "bad5",
            "title": "Bad 5",
            "circumstances": [{"name": "d", "kind": "set", "values": ["a"]}],
            "nodes": [{"id": "n", "expr": {"op": "when", "cond": {"op": "set_contains", "name": "d", "value": "a", "values": ["a"]}, "then": {"op": "const", "value": "1"}, "else": {"op": "const", "value": "0"}}}]
        }"#;
        assert!(FormulaGraph::from_json_str(bad_both)
            .unwrap_err()
            .to_string()
            .contains("not both"));

        // Empty array default [] is distinct from omitted/null and accepted
        let empty_default = r#"{
            "schema": "graphula/v1",
            "id": "empty-def",
            "title": "Empty Default",
            "circumstances": [{"name": "d", "kind": "set", "values": ["a", "b"], "default": []}],
            "nodes": [{"id": "n", "expr": {"op": "const", "value": "1"}}]
        }"#;
        let g_empty = FormulaGraph::from_json_str(empty_default).expect("empty set default valid");
        let d_empty = g_empty.circumstance_def("d").unwrap();
        assert_eq!(d_empty.default_set, Some(std::collections::BTreeSet::new()));

        // Negative cases: duplicate default, unknown kind, array default on scalar, undeclared
        // predicate values, circumstance_in on set, set_contains/set_subset on scalar.
        for (label, doc) in [
            (
                "duplicate default",
                r#"{"schema":"graphula/v1","id":"e1","title":"E1","circumstances":[{"name":"d","kind":"set","values":["a"],"default":["a","a"]}],"nodes":[{"id":"n","expr":{"op":"const","value":"1"}}]}"#,
            ),
            (
                "unknown kind",
                r#"{"schema":"graphula/v1","id":"e2","title":"E2","circumstances":[{"name":"d","kind":"map","values":["a"]}],"nodes":[{"id":"n","expr":{"op":"const","value":"1"}}]}"#,
            ),
            (
                "array default on scalar",
                r#"{"schema":"graphula/v1","id":"e3","title":"E3","circumstances":[{"name":"s","values":["a"],"default":["a"]}],"nodes":[{"id":"n","expr":{"op":"const","value":"1"}}]}"#,
            ),
            (
                "undeclared set_intersects member",
                r#"{"schema":"graphula/v1","id":"e4","title":"E4","circumstances":[{"name":"d","kind":"set","values":["a"]}],"nodes":[{"id":"n","expr":{"op":"when","cond":{"op":"set_intersects","name":"d","values":["bogus"]},"then":{"op":"const","value":"1"},"else":{"op":"const","value":"0"}}}]}"#,
            ),
            (
                "undeclared set_contains member",
                r#"{"schema":"graphula/v1","id":"e5","title":"E5","circumstances":[{"name":"d","kind":"set","values":["a"]}],"nodes":[{"id":"n","expr":{"op":"when","cond":{"op":"set_contains","name":"d","value":"bogus"},"then":{"op":"const","value":"1"},"else":{"op":"const","value":"0"}}}]}"#,
            ),
            (
                "undeclared set_subset member",
                r#"{"schema":"graphula/v1","id":"e6","title":"E6","circumstances":[{"name":"d","kind":"set","values":["a"]}],"nodes":[{"id":"n","expr":{"op":"when","cond":{"op":"set_subset","name":"d","values":["bogus"]},"then":{"op":"const","value":"1"},"else":{"op":"const","value":"0"}}}]}"#,
            ),
            (
                "circumstance_in on set",
                r#"{"schema":"graphula/v1","id":"e7","title":"E7","circumstances":[{"name":"d","kind":"set","values":["a"]}],"nodes":[{"id":"n","expr":{"op":"when","cond":{"op":"circumstance_in","name":"d","values":["a"]},"then":{"op":"const","value":"1"},"else":{"op":"const","value":"0"}}}]}"#,
            ),
            (
                "set_contains on scalar",
                r#"{"schema":"graphula/v1","id":"e8","title":"E8","circumstances":[{"name":"s","values":["a"]}],"nodes":[{"id":"n","expr":{"op":"when","cond":{"op":"set_contains","name":"s","value":"a"},"then":{"op":"const","value":"1"},"else":{"op":"const","value":"0"}}}]}"#,
            ),
            (
                "set_subset on scalar",
                r#"{"schema":"graphula/v1","id":"e9","title":"E9","circumstances":[{"name":"s","values":["a"]}],"nodes":[{"id":"n","expr":{"op":"when","cond":{"op":"set_subset","name":"s","values":["a"]},"then":{"op":"const","value":"1"},"else":{"op":"const","value":"0"}}}]}"#,
            ),
        ] {
            assert!(
                FormulaGraph::from_json_str(doc).is_err(),
                "expected error for {}",
                label
            );
        }
    }
}
