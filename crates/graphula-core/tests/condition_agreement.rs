//! The regime engine and the direct point evaluator must give the same answer at a point,
//! and the regime engine's answer must not depend on the window it sweeps.
//!
//! These tests pin the left-to-right semantics of `and` and `or` stated in
//! `spec/graphula-v1.md`: once an operand decides the result, or leaves it undetermined,
//! later operands are not consulted.

use graphula_core::{
    discretize_1d, discretize_2d, eval_point, ScalarValue, StateInput, DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Outcome, Rational};

fn r(n: i128) -> Rational {
    Rational::from_int(n)
}

/// `when(<op>(x <cmp> 5, y > 0), "yes", "no")` over params `x`, `y` and an unused `z`.
fn graph(op: &str, cmp: &str) -> FormulaGraph {
    let json = format!(
        r#"{{
            "schema": "graphula/v1",
            "id": "condition-agreement",
            "title": "Two-operand condition with a missing second operand",
            "params": [
                {{"name": "x", "min": "0", "max": "10", "default": "7"}},
                {{"name": "y"}},
                {{"name": "z", "min": "0", "max": "1", "default": "0"}}
            ],
            "circumstances": [],
            "nodes": [
                {{"id": "verdict", "expr": {{"op": "when",
                    "cond": {{"op": "{op}", "args": [
                        {{"op": "cmp", "cmp": "{cmp}",
                          "lhs": {{"op": "param", "name": "x"}},
                          "rhs": {{"op": "const", "value": "5"}}}},
                        {{"op": "cmp", "cmp": ">",
                          "lhs": {{"op": "param", "name": "y"}},
                          "rhs": {{"op": "const", "value": "0"}}}}
                    ]}},
                    "then": {{"op": "sym", "value": "yes"}},
                    "else": {{"op": "sym", "value": "no"}}}}}}
            ]
        }}"#
    );
    let mut g = FormulaGraph::from_json_str(&json).expect("graph parses");
    g.validate().expect("graph validates");
    g
}

/// State with `y` explicitly omitted and `x`, `z` set.
fn state(x: Rational, z: Rational) -> StateInput {
    let mut st = StateInput::default();
    st.params.insert("x".to_string(), Some(x));
    st.params.insert("y".to_string(), None);
    st.params.insert("z".to_string(), Some(z));
    st
}

fn outs() -> Vec<String> {
    vec!["verdict".to_string()]
}

fn direct(g: &FormulaGraph, x: Rational) -> Outcome<ScalarValue> {
    let ev = eval_point(g, &state(x, r(0)), None, &outs()).expect("direct evaluation");
    ev.outputs["verdict"].clone()
}

/// The regime engine's answer at `x`, sweeping `x` over `[lo, hi]`.
fn through_regimes(
    g: &FormulaGraph,
    x: Rational,
    lo: Rational,
    hi: Rational,
) -> Outcome<ScalarValue> {
    let atlas = discretize_1d(g, "x", lo, hi, &state(x, r(0)), &outs()).expect("1D atlas");
    let holders: Vec<_> = atlas
        .regimes
        .iter()
        .filter(|reg| reg.interval.contains(x))
        .collect();
    assert_eq!(holders.len(), 1, "exactly one regime holds x = {}", x);
    holders[0].outputs["verdict"]
        .formula
        .clone()
        .try_map(|f| f.eval_at(x))
        .expect("regime formula evaluates")
}

fn sym(s: &str) -> Outcome<ScalarValue> {
    Outcome::Determined(ScalarValue::Sym(s.to_string()))
}

fn unresolved_y() -> Outcome<ScalarValue> {
    Outcome::Unresolved("y".to_string())
}

#[test]
fn and_does_not_consult_a_missing_operand_once_the_first_is_false() {
    let g = graph("and", "<");

    // x = 7: the first operand is false, so the conjunction is false whatever y is.
    assert_eq!(direct(&g, r(7)), sym("no"));
    assert_eq!(through_regimes(&g, r(7), r(0), r(10)), sym("no"));
    assert_eq!(through_regimes(&g, r(7), r(6), r(10)), sym("no"));

    // x = 3: the first operand is true, so the missing y decides and the result is unresolved.
    assert_eq!(direct(&g, r(3)), unresolved_y());
    assert_eq!(through_regimes(&g, r(3), r(0), r(10)), unresolved_y());
    assert_eq!(through_regimes(&g, r(3), r(0), r(4)), unresolved_y());
}

#[test]
fn or_does_not_consult_a_missing_operand_once_the_first_is_true() {
    let g = graph("or", ">=");

    // x = 7: the first operand is true, so the disjunction is true whatever y is.
    assert_eq!(direct(&g, r(7)), sym("yes"));
    assert_eq!(through_regimes(&g, r(7), r(0), r(10)), sym("yes"));
    assert_eq!(through_regimes(&g, r(7), r(6), r(10)), sym("yes"));

    // x = 3: the first operand is false, so the missing y decides and the result is unresolved.
    assert_eq!(direct(&g, r(3)), unresolved_y());
    assert_eq!(through_regimes(&g, r(3), r(0), r(10)), unresolved_y());
    assert_eq!(through_regimes(&g, r(3), r(0), r(4)), unresolved_y());
}

#[test]
fn every_1d_regime_agrees_with_direct_evaluation_at_its_midpoint() {
    for (op, cmp) in [("and", "<"), ("or", ">=")] {
        let g = graph(op, cmp);
        let atlas =
            discretize_1d(&g, "x", r(0), r(10), &state(r(0), r(0)), &outs()).expect("1D atlas");
        assert_eq!(
            atlas.regimes.len(),
            2,
            "{}: one regime on each side of x = 5",
            op
        );
        for reg in &atlas.regimes {
            let mid = reg.interval.midpoint().expect("midpoint");
            let via_regime = reg.outputs["verdict"]
                .formula
                .clone()
                .try_map(|f| f.eval_at(mid))
                .expect("regime formula evaluates");
            assert_eq!(via_regime, direct(&g, mid), "{} at x = {}", op, mid);
        }
    }
}

#[test]
fn every_2d_regime_agrees_with_direct_evaluation_at_its_witness() {
    for (op, cmp) in [("and", "<"), ("or", ">=")] {
        let g = graph(op, cmp);
        let atlas = discretize_2d(
            &g,
            "x",
            r(0),
            r(10),
            "z",
            r(0),
            r(1),
            &state(r(0), r(0)),
            &outs(),
            DEFAULT_MAX_CELLS_2D,
        )
        .expect("2D atlas");
        assert_eq!(
            atlas.regimes.len(),
            2,
            "{}: one regime on each side of x = 5",
            op
        );
        for reg in &atlas.regimes {
            let w = reg.witness;
            let ev = eval_point(&g, &state(w.x, w.y), None, &outs()).expect("direct evaluation");
            assert_eq!(
                reg.outputs["verdict"].at_witness, ev.outputs["verdict"],
                "{} at ({}, {})",
                op, w.x, w.y
            );
        }
    }
}
