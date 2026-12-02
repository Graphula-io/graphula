//! The regime engine and the direct point evaluator must give the same answer at a point,
//! and the regime engine's answer must not depend on the window it sweeps.
//!
//! These tests pin the rule for `and` and `or` stated in `spec/graphula-v1.md`. A `false` operand
//! makes an `and` false and a `true` operand makes an `or` true, whatever the other operands are.
//! A condition that an operand settles is explained by one settling operand, the one that reads
//! the least, so an operand that settles it and cites nothing prunes every other operand. The
//! order of the operands changes nothing.

use std::collections::BTreeSet;

use graphula_core::{
    discretize_1d, discretize_2d, eval_point, Atlas2D, CoreError, ScalarValue, StateInput,
    DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Outcome, Rational};

fn r(n: i128) -> Rational {
    Rational::from_int(n)
}

/// `x <cmp> 5`. `x` is swept, so this operand is determined everywhere.
fn x_cmp_5(cmp: &str) -> String {
    format!(
        r#"{{"op": "cmp", "cmp": "{cmp}", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "const", "value": "5"}}}}"#
    )
}

/// `<name> > 0`. With the parameter omitted, this operand is `unresolved(<name>)`.
fn positive(name: &str) -> String {
    format!(
        r#"{{"op": "cmp", "cmp": ">", "lhs": {{"op": "param", "name": "{name}"}}, "rhs": {{"op": "const", "value": "0"}}}}"#
    )
}

/// An operand that is `outside_scope(<boundary>)` everywhere.
fn out_of_scope(boundary: &str) -> String {
    format!(
        r#"{{"op": "cmp", "cmp": ">", "lhs": {{"op": "outside_scope", "boundary": "{boundary}"}}, "rhs": {{"op": "const", "value": "0"}}}}"#
    )
}

/// A comparison of two constants that is false everywhere and reads nothing.
fn never() -> String {
    r#"{"op": "cmp", "cmp": "<", "lhs": {"op": "const", "value": "1"}, "rhs": {"op": "const", "value": "0"}}"#.to_string()
}

/// `when(<op>(<operands>), "yes", "no")` over a swept `x`, the omitted `y` and `w`, and a second
/// swept parameter `z` that no operand reads.
fn graph(op: &str, operands: &[String]) -> FormulaGraph {
    let json = format!(
        r#"{{
            "schema": "graphula/v1",
            "id": "condition-agreement",
            "title": "A condition whose operands can be put in any order",
            "params": [
                {{"name": "x", "min": "0", "max": "10", "default": "7"}},
                {{"name": "y"}},
                {{"name": "w"}},
                {{"name": "z", "min": "0", "max": "1", "default": "0"}}
            ],
            "circumstances": [],
            "nodes": [
                {{"id": "verdict", "expr": {{"op": "when",
                    "cond": {{"op": "{op}", "args": [{args}]}},
                    "then": {{"op": "sym", "value": "yes"}},
                    "else": {{"op": "sym", "value": "no"}}}}}}
            ]
        }}"#,
        args = operands.join(", ")
    );
    let mut g = FormulaGraph::from_json_str(&json).expect("graph parses");
    g.validate().expect("graph validates");
    g
}

/// The same operands in every order: as given, reversed, and each rotation.
fn orders(operands: &[String]) -> Vec<Vec<String>> {
    let mut all = Vec::new();
    for k in 0..operands.len() {
        let mut rotated = operands.to_vec();
        rotated.rotate_left(k);
        all.push(rotated.clone());
        rotated.reverse();
        all.push(rotated);
    }
    all
}

/// State with `y` and `w` explicitly omitted and `x`, `z` set.
fn state(x: Rational, z: Rational) -> StateInput {
    let mut st = StateInput::default();
    st.params.insert("x".to_string(), Some(x));
    st.params.insert("y".to_string(), None);
    st.params.insert("w".to_string(), None);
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

fn sweep_2d(g: &FormulaGraph) -> Atlas2D {
    discretize_2d(
        g,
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
    .expect("2D atlas")
}

/// Every way of asking for the answer at `x` gives `expected`: directly, and through a sweep of
/// the whole range and of a window that holds `x`.
fn assert_everywhere(
    g: &FormulaGraph,
    x: i128,
    window: (i128, i128),
    expected: &Outcome<ScalarValue>,
) {
    assert_eq!(&direct(g, r(x)), expected, "direct at x = {}", x);
    assert_eq!(
        &through_regimes(g, r(x), r(0), r(10)),
        expected,
        "whole sweep at x = {}",
        x
    );
    assert_eq!(
        &through_regimes(g, r(x), r(window.0), r(window.1)),
        expected,
        "window [{}, {}] at x = {}",
        window.0,
        window.1,
        x
    );
}

fn sym(s: &str) -> Outcome<ScalarValue> {
    Outcome::Determined(ScalarValue::Sym(s.to_string()))
}

fn unresolved(name: &str) -> Outcome<ScalarValue> {
    Outcome::Unresolved(name.to_string())
}

fn outside(boundary: &str) -> Outcome<ScalarValue> {
    Outcome::OutsideScope(boundary.to_string())
}

#[test]
fn and_is_false_wherever_an_operand_is_false_in_either_order() {
    for operands in orders(&[x_cmp_5("<"), positive("y")]) {
        let g = graph("and", &operands);
        // x = 7: `x < 5` is false, so the conjunction is false although y is missing.
        assert_everywhere(&g, 7, (6, 10), &sym("no"));
        // x = 3: `x < 5` is true and settles nothing, so the missing y leaves it unresolved.
        assert_everywhere(&g, 3, (0, 4), &unresolved("y"));
    }
}

#[test]
fn or_is_true_wherever_an_operand_is_true_in_either_order() {
    for operands in orders(&[x_cmp_5(">="), positive("y")]) {
        let g = graph("or", &operands);
        // x = 7: `x >= 5` is true, so the disjunction is true although y is missing.
        assert_everywhere(&g, 7, (6, 10), &sym("yes"));
        // x = 3: `x >= 5` is false and settles nothing, so the missing y leaves it unresolved.
        assert_everywhere(&g, 3, (0, 4), &unresolved("y"));
    }
}

#[test]
fn an_operand_out_of_scope_outranks_a_missing_one_in_any_order() {
    for operands in orders(&[x_cmp_5("<"), positive("y"), out_of_scope("limit")]) {
        let g = graph("and", &operands);
        assert_everywhere(&g, 3, (0, 4), &outside("limit"));
        // A false operand settles the conjunction over both.
        assert_everywhere(&g, 7, (6, 10), &sym("no"));
    }
    for operands in orders(&[x_cmp_5(">="), positive("y"), out_of_scope("limit")]) {
        let g = graph("or", &operands);
        assert_everywhere(&g, 3, (0, 4), &outside("limit"));
        // A true operand settles the disjunction over both.
        assert_everywhere(&g, 7, (6, 10), &sym("yes"));
    }
}

#[test]
fn of_several_operands_of_one_kind_the_text_that_sorts_first_is_reported() {
    for op in ["and", "or"] {
        for operands in orders(&[positive("y"), positive("w")]) {
            let g = graph(op, &operands);
            assert_everywhere(&g, 3, (0, 4), &unresolved("w"));
        }
        for operands in orders(&[out_of_scope("north"), out_of_scope("east"), positive("y")]) {
            let g = graph(op, &operands);
            assert_everywhere(&g, 3, (0, 4), &outside("east"));
        }
    }
}

#[test]
fn every_1d_regime_agrees_with_direct_evaluation_at_its_midpoint() {
    for (op, cmp) in [("and", "<"), ("or", ">=")] {
        for operands in orders(&[x_cmp_5(cmp), positive("y")]) {
            let g = graph(op, &operands);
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
}

#[test]
fn every_2d_regime_agrees_with_direct_evaluation_at_its_witness() {
    for (op, cmp) in [("and", "<"), ("or", ">=")] {
        for operands in orders(&[x_cmp_5(cmp), positive("y")]) {
            let g = graph(op, &operands);
            let atlas = sweep_2d(&g);
            assert_eq!(
                atlas.regimes.len(),
                2,
                "{}: one regime on each side of x = 5",
                op
            );
            for reg in &atlas.regimes {
                let w = reg.witness;
                let ev =
                    eval_point(&g, &state(w.x, w.y), None, &outs()).expect("direct evaluation");
                assert_eq!(
                    reg.outputs["verdict"].at_witness, ev.outputs["verdict"],
                    "{} at ({}, {})",
                    op, w.x, w.y
                );
            }
        }
    }
}

#[test]
fn an_operand_that_changes_nothing_does_not_cut_a_cell_in_either_order() {
    // Neither operand settles the conjunction, so both are overlaid. The first is out of scope
    // over the whole box. The second is missing a fact everywhere, `y` below x = 5 and `w` from
    // there on, so it has two cells. Out of scope outranks missing, and the conjunction has one
    // value everywhere: the cut at x = 5 separates nothing and must not survive, whichever
    // operand comes first.
    let missing_either_side = format!(
        r#"{{"op": "cmp", "cmp": ">", "lhs": {{"op": "when", "cond": {below_5},
            "then": {{"op": "param", "name": "y"}}, "else": {{"op": "param", "name": "w"}}}},
            "rhs": {{"op": "const", "value": "0"}}}}"#,
        below_5 = x_cmp_5("<")
    );
    // The control: the second operand alone does cut the box.
    let alone = sweep_2d(&graph("and", &[always(), missing_either_side.clone()]));
    assert_eq!(
        alone.regimes.len(),
        2,
        "the operand has a cell on each side of x = 5"
    );
    for operands in orders(&[out_of_scope("limit"), missing_either_side]) {
        let atlas = sweep_2d(&graph("and", &operands));
        assert_eq!(atlas.regimes.len(), 1, "the whole box is one cell");
        assert_eq!(atlas.regimes[0].area, r(10));
        assert_eq!(
            atlas.regimes[0].outputs["verdict"].at_witness,
            outside("limit")
        );
    }
}

/// Two nodes that each carry a citation and a labeled branch, and a verdict whose condition reads
/// both: `<op>(a > 0, b > 0)`. `a` is 1 below x = 5 and 0 from there on; `b` is 1 everywhere.
fn graph_with_provenance(op: &str, a_first: bool) -> FormulaGraph {
    let a = r#"{"op": "cmp", "cmp": ">", "lhs": {"op": "ref", "node": "a"}, "rhs": {"op": "const", "value": "0"}}"#;
    let b = r#"{"op": "cmp", "cmp": ">", "lhs": {"op": "ref", "node": "b"}, "rhs": {"op": "const", "value": "0"}}"#;
    let args = if a_first {
        format!("{a}, {b}")
    } else {
        format!("{b}, {a}")
    };
    let json = format!(
        r#"{{
            "schema": "graphula/v1",
            "id": "condition-provenance",
            "title": "Operands that carry citations and labeled branches",
            "params": [
                {{"name": "x", "min": "0", "max": "10", "default": "7"}},
                {{"name": "z", "min": "0", "max": "1", "default": "0"}}
            ],
            "circumstances": [],
            "nodes": [
                {{"id": "a", "citations": ["cite-a"], "expr": {{"op": "when", "label": "la",
                    "cond": {{"op": "cmp", "cmp": "<", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "const", "value": "5"}}}},
                    "then": {{"op": "const", "value": "1"}},
                    "else": {{"op": "const", "value": "0"}}}}}},
                {{"id": "b", "citations": ["cite-b"], "expr": {{"op": "when", "label": "lb",
                    "cond": {{"op": "cmp", "cmp": ">=", "lhs": {{"op": "param", "name": "z"}}, "rhs": {{"op": "const", "value": "0"}}}},
                    "then": {{"op": "const", "value": "1"}},
                    "else": {{"op": "const", "value": "0"}}}}}},
                {{"id": "verdict", "expr": {{"op": "when", "label": "v",
                    "cond": {{"op": "{op}", "args": [{args}]}},
                    "then": {{"op": "sym", "value": "yes"}},
                    "else": {{"op": "sym", "value": "no"}}}}}}
            ]
        }}"#
    );
    let mut g = FormulaGraph::from_json_str(&json).expect("graph parses");
    g.validate().expect("graph validates");
    g
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_condition_that_an_operand_settles_cites_that_operand_alone() {
    // x = 7: `a > 0` is false and settles the `and`, and `b > 0` is true and settles the `or`.
    // In both, the other operand changes nothing and is not cited.
    let cases = [
        ("and", "no", set(&["la:else", "v:else"]), set(&["cite-a"])),
        ("or", "yes", set(&["lb:then", "v:then"]), set(&["cite-b"])),
    ];
    for (op, verdict, branches, citations) in cases {
        for a_first in [true, false] {
            let g = graph_with_provenance(op, a_first);
            let mut st = StateInput::default();
            st.params.insert("x".to_string(), Some(r(7)));
            st.params.insert("z".to_string(), Some(r(0)));

            let ev = eval_point(&g, &st, None, &outs()).expect("direct evaluation");
            assert_eq!(ev.outputs["verdict"], sym(verdict), "{}", op);
            assert_eq!(ev.active_branches, branches, "{} direct", op);
            assert_eq!(ev.citations, citations, "{} direct", op);

            let atlas = discretize_1d(&g, "x", r(0), r(10), &st, &outs()).expect("1D atlas");
            let reg = atlas
                .regimes
                .iter()
                .find(|reg| reg.interval.contains(r(7)))
                .expect("a regime holds x = 7");
            assert_eq!(reg.active_branches, branches, "{} 1D", op);
            assert_eq!(reg.citations, citations, "{} 1D", op);

            let atlas = discretize_2d(
                &g,
                "x",
                r(0),
                r(10),
                "z",
                r(0),
                r(1),
                &st,
                &outs(),
                DEFAULT_MAX_CELLS_2D,
            )
            .expect("2D atlas");
            let cell = atlas
                .regimes
                .iter()
                .find(|reg| reg.witness.x > r(5))
                .expect("a cell lies beyond x = 5");
            assert_eq!(cell.active_branches, branches, "{} 2D", op);
            assert_eq!(cell.citations, citations, "{} 2D", op);
        }
    }
}

#[test]
fn a_condition_that_no_operand_settles_cites_every_operand() {
    // x = 3: `a > 0` and `b > 0` are both true. Neither settles the `and`, which needs both.
    for a_first in [true, false] {
        let g = graph_with_provenance("and", a_first);
        let mut st = StateInput::default();
        st.params.insert("x".to_string(), Some(r(3)));
        st.params.insert("z".to_string(), Some(r(0)));
        let ev = eval_point(&g, &st, None, &outs()).expect("direct evaluation");
        assert_eq!(ev.outputs["verdict"], sym("yes"));
        assert_eq!(ev.active_branches, set(&["la:then", "lb:then", "v:then"]));
        assert_eq!(ev.citations, set(&["cite-a", "cite-b"]));
        let atlas = discretize_1d(&g, "x", r(0), r(10), &st, &outs()).expect("1D atlas");
        let reg = atlas
            .regimes
            .iter()
            .find(|reg| reg.interval.contains(r(3)))
            .expect("a regime holds x = 3");
        assert_eq!(reg.active_branches, ev.active_branches);
        assert_eq!(reg.citations, ev.citations);
    }
}

/// `when(<op>(<operands>), "yes", "no")` under the label `v`, over the nodes `a` and `b` of
/// [`graph_with_provenance`]: `a` is 1 below x = 5 and 0 from there on, with a citation and a
/// labeled branch, and `b` is the same along `z`, from z = 1/2.
fn guarded_graph(op: &str, operands: &[String]) -> FormulaGraph {
    let json = format!(
        r#"{{
            "schema": "graphula/v1",
            "id": "condition-guard",
            "title": "A condition with a guard that cites nothing",
            "params": [
                {{"name": "x", "min": "0", "max": "10", "default": "7"}},
                {{"name": "z", "min": "0", "max": "1", "default": "0"}}
            ],
            "circumstances": [],
            "nodes": [
                {{"id": "a", "citations": ["cite-a"], "expr": {{"op": "when", "label": "la",
                    "cond": {{"op": "cmp", "cmp": "<", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "const", "value": "5"}}}},
                    "then": {{"op": "const", "value": "1"}},
                    "else": {{"op": "const", "value": "0"}}}}}},
                {{"id": "b", "citations": ["cite-b"], "expr": {{"op": "when", "label": "lb",
                    "cond": {{"op": "cmp", "cmp": "<", "lhs": {{"op": "param", "name": "z"}}, "rhs": {{"op": "const", "value": "1/2"}}}},
                    "then": {{"op": "const", "value": "1"}},
                    "else": {{"op": "const", "value": "0"}}}}}},
                {{"id": "verdict", "expr": {{"op": "when", "label": "v",
                    "cond": {{"op": "{op}", "args": [{args}]}},
                    "then": {{"op": "sym", "value": "yes"}},
                    "else": {{"op": "sym", "value": "no"}}}}}}
            ]
        }}"#,
        args = operands.join(", ")
    );
    let mut g = FormulaGraph::from_json_str(&json).expect("graph parses");
    g.validate().expect("graph validates");
    g
}

/// `<node> > 0`.
fn node_positive(node: &str) -> String {
    format!(
        r#"{{"op": "cmp", "cmp": ">", "lhs": {{"op": "ref", "node": "{node}"}}, "rhs": {{"op": "const", "value": "0"}}}}"#
    )
}

/// A comparison of two constants that is true everywhere and reads nothing.
fn always() -> String {
    r#"{"op": "cmp", "cmp": "<", "lhs": {"op": "const", "value": "0"}, "rhs": {"op": "const", "value": "1"}}"#.to_string()
}

fn guard_state() -> StateInput {
    let mut st = StateInput::default();
    st.params.insert("x".to_string(), Some(r(7)));
    st.params.insert("z".to_string(), Some(r(0)));
    st
}

fn sweep_2d_of(g: &FormulaGraph, max_cells: usize) -> Result<Atlas2D, CoreError> {
    discretize_2d(
        g,
        "x",
        r(0),
        r(10),
        "z",
        r(0),
        r(1),
        &guard_state(),
        &outs(),
        max_cells,
    )
}

#[test]
fn a_guard_that_cites_nothing_prunes_every_other_operand_in_any_order() {
    // The guard is false in an `and` and true in an `or`, everywhere, and reads nothing. The
    // other two operands read nodes that change along x and along z. They cannot change the
    // answer, so they must leave no regime, no cell, no active branch and no citation behind,
    // wherever the guard was written.
    for (op, guard, verdict, branch) in [
        ("and", never(), "no", "v:else"),
        ("or", always(), "yes", "v:then"),
    ] {
        for operands in orders(&[guard, node_positive("a"), node_positive("b")]) {
            let g = guarded_graph(op, &operands);
            let ev = eval_point(&g, &guard_state(), None, &outs()).expect("direct evaluation");
            assert_eq!(ev.outputs["verdict"], sym(verdict), "{}", op);
            assert_eq!(ev.active_branches, set(&[branch]), "{} direct", op);
            assert!(ev.citations.is_empty(), "{} direct", op);

            let atlas =
                discretize_1d(&g, "x", r(0), r(10), &guard_state(), &outs()).expect("1D atlas");
            assert_eq!(atlas.regimes.len(), 1, "{}: one regime along x", op);
            assert!(atlas.boundaries.is_empty(), "{}: no boundary along x", op);
            assert_eq!(
                atlas.regimes[0].active_branches,
                set(&[branch]),
                "{} 1D",
                op
            );
            assert!(atlas.regimes[0].citations.is_empty(), "{} 1D", op);

            let atlas = sweep_2d_of(&g, DEFAULT_MAX_CELLS_2D).expect("2D atlas");
            assert_eq!(atlas.regimes.len(), 1, "{}: one cell", op);
            assert!(atlas.adjacencies.is_empty(), "{}: no adjacency", op);
            assert_eq!(
                atlas.regimes[0].active_branches,
                set(&[branch]),
                "{} 2D",
                op
            );
            assert!(atlas.regimes[0].citations.is_empty(), "{} 2D", op);
        }
    }
}

#[test]
fn without_the_guard_the_same_operands_cut_the_sweep() {
    // The control for the test above: with the guard the other way, nothing is pruned, and the
    // nodes `a` and `b` show in the regimes.
    let g = guarded_graph("and", &[always(), node_positive("a"), node_positive("b")]);
    let atlas = discretize_1d(&g, "x", r(0), r(10), &guard_state(), &outs()).expect("1D atlas");
    assert_eq!(atlas.regimes.len(), 2);
    let atlas = sweep_2d_of(&g, DEFAULT_MAX_CELLS_2D).expect("2D atlas");
    assert!(atlas.regimes.len() >= 3);
}

/// `x * x > 0`, which no sweep of `x` can represent, and `x * z > 0`, which no sweep of `x` and
/// `z` can.
fn product_positive(with: &str) -> String {
    format!(
        r#"{{"op": "cmp", "cmp": ">", "lhs": {{"op": "mul", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "param", "name": "{with}"}}}}, "rhs": {{"op": "const", "value": "0"}}}}"#
    )
}

/// A product of two constants that leaves `i128`, compared with zero.
fn overflowing() -> String {
    let big = "1000000000000000000000000000000";
    format!(
        r#"{{"op": "cmp", "cmp": ">", "lhs": {{"op": "mul", "lhs": {{"op": "const", "value": "{big}"}}, "rhs": {{"op": "const", "value": "{big}"}}}}, "rhs": {{"op": "const", "value": "0"}}}}"#
    )
}

#[test]
fn a_guard_that_cites_nothing_prunes_an_operand_the_engine_would_refuse() {
    // Without the guard each of these is refused. With it, the refused operand cannot change
    // the answer, and the answer is given in whatever order the two were written.
    for operands in orders(&[never(), product_positive("x")]) {
        let g = guarded_graph("and", &operands);
        let atlas = discretize_1d(&g, "x", r(0), r(10), &guard_state(), &outs())
            .expect("a pruned product does not stop a 1D sweep");
        assert_eq!(atlas.regimes.len(), 1);
    }
    for operands in orders(&[never(), product_positive("z")]) {
        let g = guarded_graph("and", &operands);
        let atlas = sweep_2d_of(&g, DEFAULT_MAX_CELLS_2D)
            .expect("a pruned product does not stop a 2D sweep");
        assert_eq!(atlas.regimes.len(), 1);
    }
    for operands in orders(&[never(), overflowing()]) {
        let g = guarded_graph("and", &operands);
        let ev = eval_point(&g, &guard_state(), None, &outs())
            .expect("a pruned overflow does not stop a point evaluation");
        assert_eq!(ev.outputs["verdict"], sym("no"));
    }

    // The controls: the same operands beside a guard that settles nothing are refused.
    let g = guarded_graph("and", &[always(), product_positive("x")]);
    assert!(matches!(
        discretize_1d(&g, "x", r(0), r(10), &guard_state(), &outs()),
        Err(CoreError::NonAffineSweep(_))
    ));
    let g = guarded_graph("and", &[always(), product_positive("z")]);
    assert!(matches!(
        sweep_2d_of(&g, DEFAULT_MAX_CELLS_2D),
        Err(CoreError::NonAffineSweep(_))
    ));
    let g = guarded_graph("and", &[always(), overflowing()]);
    assert!(matches!(
        eval_point(&g, &guard_state(), None, &outs()),
        Err(CoreError::Rational(_))
    ));
}

#[test]
fn of_two_refused_operands_the_same_refusal_is_reported_in_either_order() {
    for operands in orders(&[overflowing(), product_positive("x")]) {
        let g = guarded_graph("and", &operands);
        assert!(matches!(
            discretize_1d(&g, "x", r(0), r(10), &guard_state(), &outs()),
            Err(CoreError::NonAffineSweep(_))
        ));
    }
}

#[test]
fn the_overlay_of_two_operands_is_held_to_the_cell_budget() {
    // `a > 0` cuts the box in two along x and `b > 0` in two along z. Overlaid they make four
    // pieces, of which the two beyond x = 5 are kept as one cell: three cells in the end. The
    // budget is on the pieces, which are all held at once, so three is not enough and four is.
    for operands in orders(&[node_positive("a"), node_positive("b")]) {
        let g = guarded_graph("and", &operands);
        assert!(matches!(
            sweep_2d_of(&g, 3),
            Err(CoreError::CellLimitExceeded(3))
        ));
        let atlas = sweep_2d_of(&g, 4).expect("four pieces fit a budget of four");
        assert_eq!(atlas.regimes.len(), 3);
    }
}

#[test]
fn an_overlay_that_leaves_i128_one_way_round_is_taken_the_other_way_round() {
    // Two half-planes with coefficients of ten digits. Clipping the cells of the first by those
    // of the second stays inside `i128`, and clipping the second by the first does not. Both
    // orders of the operands must be answered, and alike.
    let half_plane = |fx: &str, fy: &str, bound: &str| {
        format!(
            r#"{{"op": "cmp", "cmp": ">=", "lhs": {{"op": "add",
                "lhs": {{"op": "scale", "factor": "{fx}", "expr": {{"op": "param", "name": "x"}}}},
                "rhs": {{"op": "scale", "factor": "{fy}", "expr": {{"op": "param", "name": "z"}}}}}},
                "rhs": {{"op": "const", "value": "{bound}"}}}}"#
        )
    };
    let first = half_plane("-104729/1000003", "1000003/1000000007", "9/7919");
    let second = half_plane("1", "-1000000007/104729", "4/7919");
    let sweep = |operands: &[String]| {
        let g = guarded_graph("and", operands);
        discretize_2d(
            &g,
            "x",
            r(0),
            r(10),
            "z",
            r(0),
            r(10),
            &guard_state(),
            &outs(),
            DEFAULT_MAX_CELLS_2D,
        )
    };
    let one = sweep(&[first.clone(), second.clone()]).expect("the operands as written");
    let other = sweep(&[second, first]).expect("the operands the other way round");
    let area_of = |atlas: &Atlas2D, verdict: &str| -> Rational {
        atlas
            .regimes
            .iter()
            .filter(|reg| reg.outputs["verdict"].at_witness == sym(verdict))
            .fold(Rational::ZERO, |sum, reg| {
                sum.checked_add(reg.area).unwrap()
            })
    };
    for verdict in ["yes", "no"] {
        assert_eq!(
            area_of(&one, verdict),
            area_of(&other, verdict),
            "{}",
            verdict
        );
    }
    assert_eq!(
        area_of(&one, "yes")
            .checked_add(area_of(&one, "no"))
            .unwrap(),
        r(100)
    );
}

/// A graph of its own nodes and a `verdict` under the label `v` on the given condition, over a
/// swept `x` and `z`.
fn graph_of(nodes: &str, cond: &str) -> FormulaGraph {
    let json = format!(
        r#"{{"schema": "graphula/v1", "id": "condition-pins", "title": "Pins of the rule",
            "params": [{{"name": "x", "min": "0", "max": "10", "default": "7"}},
                       {{"name": "z", "min": "0", "max": "10", "default": "3"}}],
            "circumstances": [],
            "nodes": [{nodes}{{"id": "verdict", "expr": {{"op": "when", "label": "v", "cond": {cond},
                "then": {{"op": "sym", "value": "yes"}}, "else": {{"op": "sym", "value": "no"}}}}}}]}}"#
    );
    let mut g = FormulaGraph::from_json_str(&json).expect("graph parses");
    g.validate().expect("graph validates");
    g
}

fn pin_state() -> StateInput {
    let mut st = StateInput::default();
    st.params.insert("x".to_string(), Some(r(7)));
    st.params.insert("z".to_string(), Some(r(3)));
    st
}

/// `when(x < 5, 1, 0)` under a label: 1 below x = 5 and 0 from there on.
fn labeled_step(label: &str) -> String {
    format!(
        r#"{{"op": "when", "label": "{label}", "cond": {below_5}, "then": {{"op": "const", "value": "1"}}, "else": {{"op": "const", "value": "0"}}}}"#,
        below_5 = x_cmp_5("<")
    )
}

/// `x * <with> > 50`, a product no sweep of both its factors can represent.
fn product_above_50(with: &str) -> String {
    format!(
        r#"{{"op": "cmp", "cmp": ">", "lhs": {{"op": "mul", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "param", "name": "{with}"}}}}, "rhs": {{"op": "const", "value": "50"}}}}"#
    )
}

fn and_of(operands: &[String]) -> String {
    format!(r#"{{"op": "and", "args": [{}]}}"#, operands.join(", "))
}

#[test]
fn a_guard_that_holds_on_part_of_a_sweep_does_not_drop_a_refusal() {
    // `x < 5` settles the conjunction only from x = 5 on. Over [0, 10] the product is needed
    // below 5, so the sweep is refused. Over [6, 10] the guard prunes everywhere, and the sweep
    // is answered. Dropping the refusal over [0, 10] would report an answer below 5 that the
    // product decides.
    for operands in orders(&[x_cmp_5("<"), product_above_50("x")]) {
        let g = graph_of("", &and_of(&operands));
        assert!(matches!(
            discretize_1d(&g, "x", r(0), r(10), &pin_state(), &outs()),
            Err(CoreError::NonAffineSweep(_))
        ));
        let atlas = discretize_1d(&g, "x", r(6), r(10), &pin_state(), &outs())
            .expect("the guard prunes over the whole window");
        assert_eq!(atlas.regimes.len(), 1);
    }
    for operands in orders(&[x_cmp_5("<"), product_above_50("z")]) {
        let g = graph_of("", &and_of(&operands));
        let sweep = |lo: i128| {
            discretize_2d(
                &g,
                "x",
                r(lo),
                r(10),
                "z",
                r(0),
                r(10),
                &pin_state(),
                &outs(),
                DEFAULT_MAX_CELLS_2D,
            )
        };
        assert!(matches!(sweep(0), Err(CoreError::NonAffineSweep(_))));
        assert_eq!(
            sweep(6)
                .expect("the guard prunes over the whole box")
                .regimes
                .len(),
            1
        );
    }
}

#[test]
fn an_operand_that_settles_and_cites_something_does_not_drop_a_refusal() {
    // `c > 0` is false everywhere and cites `cite-c`. It settles the conjunction, but which
    // operand the condition cites depends on the other operand too, and that one cannot be
    // evaluated. Only an operand that cites nothing makes the others unnecessary.
    let nodes = r#"{"id": "c", "citations": ["cite-c"], "expr": {"op": "const", "value": "0"}},"#;
    for operands in orders(&[node_positive("c"), overflowing()]) {
        let g = graph_of(nodes, &and_of(&operands));
        assert!(matches!(
            eval_point(&g, &pin_state(), None, &outs()),
            Err(CoreError::Rational(_))
        ));
    }
    for operands in orders(&[node_positive("c"), product_above_50("x")]) {
        let g = graph_of(nodes, &and_of(&operands));
        assert!(matches!(
            discretize_1d(&g, "x", r(0), r(10), &pin_state(), &outs()),
            Err(CoreError::NonAffineSweep(_))
        ));
    }
}

#[test]
fn of_two_settling_operands_that_cite_as_much_the_sets_decide_element_by_element() {
    // Two active branches and no citation against one branch and one citation: as many taken
    // together. `a:else` sorts before `z:else`, so the first operand is taken although it has
    // more branches.
    let nodes = format!(
        r#"{{"id": "p", "expr": {{"op": "add", "lhs": {a}, "rhs": {b}}}}},
           {{"id": "q", "citations": ["c"], "expr": {z}}},"#,
        a = labeled_step("a"),
        b = labeled_step("b"),
        z = labeled_step("z")
    );
    for operands in orders(&[node_positive("p"), node_positive("q")]) {
        let g = graph_of(&nodes, &and_of(&operands));
        let ev = eval_point(&g, &pin_state(), None, &outs()).expect("direct evaluation");
        assert_eq!(ev.outputs["verdict"], sym("no"));
        assert_eq!(ev.active_branches, set(&["a:else", "b:else", "v:else"]));
        assert!(ev.citations.is_empty());
    }
    // The same branches and different citations: the citation that sorts first is taken.
    let nodes = format!(
        r#"{{"id": "p", "citations": ["c2"], "expr": {k}}},
           {{"id": "q", "citations": ["c1"], "expr": {k}}},"#,
        k = labeled_step("k")
    );
    for operands in orders(&[node_positive("p"), node_positive("q")]) {
        let g = graph_of(&nodes, &and_of(&operands));
        let ev = eval_point(&g, &pin_state(), None, &outs()).expect("direct evaluation");
        assert_eq!(ev.active_branches, set(&["k:else", "v:else"]));
        assert_eq!(ev.citations, set(&["c1"]));
    }
}
