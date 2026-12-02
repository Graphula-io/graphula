//! The answer of an `and` or an `or` must not depend on the order of its operands.
//!
//! Every generated graph is given a citation on each node, so that what a condition gathers from
//! the nodes it reads takes part, and a text of its own on each explicit `unresolved` and
//! `outside_scope` leaf, so that a choice among texts would show where two of them meet. Two
//! meet rarely: the hand-written tests are what pins that choice. The graph is then answered as
//! it stands and again with the operands of each `and` and `or` put in another order: reversed,
//! and moved round by one place, which differs from reversing once there are three operands.
//! Each node is asked for on its own, because a sweep of several outputs reports the union of
//! their active branches and citations, in which what one condition lost can be hidden by
//! another node. A node is compared only if it reads a reordered `and` or `or`, in its own
//! expression or through the nodes it refers to: no other node can change. The properties:
//!
//! - O1: a sweep of one parameter gives the same atlas for both orders, regime for regime and
//!   boundary for boundary.
//! - O2: `eval_point` gives the same outputs, active branches and citations for both orders.
//! - O3: the regime that holds a point of a one-parameter sweep and `eval_point` report the same
//!   active branches and citations, at every end and midpoint of a regime. At an end of a regime
//!   one known difference in how a `brackets` at input zero is labeled is tolerated and counted.
//! - O4: a sweep of two parameters gives every combination of closed forms, active branches and
//!   citations the same area for both orders. The cells themselves may differ: they are one
//!   convex decomposition of the same regimes.
//! - O5: at the witness of a cell of a two-parameter sweep, the cell and `eval_point` report the
//!   same active branches and citations, unless the witness lies on an equality locus, which a
//!   sweep of two parameters does not represent.
//!
//! A comparison is one such node of one graph in one reordering. The test also counts the
//! comparisons in which the rule this one replaced, left to right and stopping at the first operand that
//! settles the result or is not determined, answers differently for the two orders. That count
//! is what shows the generated graphs can tell the two rules apart.
//!
//! `GRAPHULA_CHECK_SEED` sets the first seed and `GRAPHULA_CHECK_CASES` the number of cases. The
//! floors below hold on any range of 200 cases or more.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use graphula_core::{
    discretize_1d, discretize_2d, eval_point, Atlas, Atlas2D, CoreError, Point2D, StateInput,
    DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{parse_json, FormulaGraph, JsonValue, Rational};

use support::common::{dump_graph, env_u64, fail, guarded, ties_that_do_not_persist, Failure};
use support::generator::{generate_1d, generate_2d, Case, Case2D};
use support::geometry::{nearby, strictly_inside};
use support::reference::Reference;

/// A first seed of its own, so that these cases are not the ones the other tests draw.
const DEFAULT_FIRST_SEED: u64 = 0x6772_6170_6875_6C61 ^ 0x4F;
const DEFAULT_CASES_1D: u64 = 1000;
const DEFAULT_CASES_2D: u64 = 500;

#[derive(Debug, Clone, Copy)]
enum Reorder {
    Reverse,
    Rotate,
}

const REORDERINGS: [Reorder; 2] = [Reorder::Reverse, Reorder::Rotate];

/// The nodes of a graph that read an `and` or an `or` whose operands a reordering would put in
/// another order: in their own expression, or through a node they refer to.
fn nodes_that_read_a_reordered_condition(json: &str, how: Reorder) -> BTreeSet<String> {
    /// Whether the subtree holds such an `and` or `or`, and the nodes it refers to.
    fn scan(v: &JsonValue, how: Reorder, refs: &mut BTreeSet<String>) -> bool {
        match v {
            JsonValue::Array(items) => items
                .iter()
                .fold(false, |found, item| scan(item, how, refs) | found),
            JsonValue::Object(map) => {
                let op = match map.get("op") {
                    Some(JsonValue::Str(op)) => op.as_str(),
                    _ => "",
                };
                if op == "ref" {
                    if let Some(JsonValue::Str(node)) = map.get("node") {
                        refs.insert(node.clone());
                    }
                }
                let mut found = false;
                if op == "and" || op == "or" {
                    if let Some(JsonValue::Array(args)) = map.get("args") {
                        let mut moved = args.clone();
                        match how {
                            Reorder::Reverse => moved.reverse(),
                            Reorder::Rotate => moved.rotate_left(1),
                        }
                        found = moved != *args;
                    }
                }
                map.values()
                    .fold(found, |found, child| scan(child, how, refs) | found)
            }
            _ => false,
        }
    }
    let doc = parse_json(json).expect("a generated graph is valid JSON");
    let mut reading: BTreeSet<String> = BTreeSet::new();
    let JsonValue::Object(map) = &doc else {
        return reading;
    };
    let Some(JsonValue::Array(nodes)) = map.get("nodes") else {
        return reading;
    };
    // Nodes are in topological order, so one pass settles every node from the ones before it.
    for node in nodes {
        let JsonValue::Object(fields) = node else {
            continue;
        };
        let Some(JsonValue::Str(id)) = fields.get("id") else {
            continue;
        };
        let mut refs = BTreeSet::new();
        let own = fields
            .get("expr")
            .map(|expr| scan(expr, how, &mut refs))
            .unwrap_or(false);
        if own || refs.iter().any(|r| reading.contains(r)) {
            reading.insert(id.clone());
        }
    }
    reading
}

/// The graph with the operands of every `and` and `or` reordered, and how many of them ended up
/// in an order that differs from the one generated.
fn reordered(json: &str, how: Reorder) -> (String, usize) {
    fn walk(v: &mut JsonValue, how: Reorder, changed: &mut usize) {
        match v {
            JsonValue::Array(items) => items.iter_mut().for_each(|i| walk(i, how, changed)),
            JsonValue::Object(map) => {
                let is_and_or = matches!(
                    map.get("op"),
                    Some(JsonValue::Str(op)) if op == "and" || op == "or"
                );
                map.values_mut().for_each(|child| walk(child, how, changed));
                if is_and_or {
                    if let Some(JsonValue::Array(args)) = map.get_mut("args") {
                        let before = args.clone();
                        match how {
                            Reorder::Reverse => args.reverse(),
                            Reorder::Rotate => args.rotate_left(1),
                        }
                        if *args != before {
                            *changed += 1;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut doc = parse_json(json).expect("a generated graph is valid JSON");
    let mut changed = 0;
    walk(&mut doc, how, &mut changed);
    (doc.to_compact_string(), changed)
}

/// The graph with a citation of its own on every node, and a text of its own on every explicit
/// `unresolved` and `outside_scope` leaf. The generator draws neither, and without them the
/// citations of a condition and the choice among several texts would be compared on nothing.
fn decorated(json: &str) -> String {
    fn walk(v: &mut JsonValue, leaves: &mut usize) {
        match v {
            JsonValue::Array(items) => items.iter_mut().for_each(|i| walk(i, leaves)),
            JsonValue::Object(map) => {
                let op = match map.get("op") {
                    Some(JsonValue::Str(op)) => op.clone(),
                    _ => String::new(),
                };
                // Five texts in an order that is not the order of the leaves.
                if op == "unresolved" {
                    *leaves += 1;
                    let text = format!("fact-{}", (*leaves * 7) % 5);
                    map.insert("missing".to_string(), JsonValue::Str(text));
                }
                if op == "outside_scope" {
                    *leaves += 1;
                    let text = format!("limit-{}", (*leaves * 7) % 5);
                    map.insert("boundary".to_string(), JsonValue::Str(text));
                }
                map.values_mut().for_each(|child| walk(child, leaves));
            }
            _ => {}
        }
    }
    let mut doc = parse_json(json).expect("a generated graph is valid JSON");
    let mut leaves = 0;
    walk(&mut doc, &mut leaves);
    if let JsonValue::Object(map) = &mut doc {
        if let Some(JsonValue::Array(nodes)) = map.get_mut("nodes") {
            for node in nodes.iter_mut() {
                if let JsonValue::Object(fields) = node {
                    let id = match fields.get("id") {
                        Some(JsonValue::Str(id)) => id.clone(),
                        _ => String::new(),
                    };
                    fields.insert(
                        "citations".to_string(),
                        JsonValue::Array(vec![JsonValue::Str(format!("cite-{}", id))]),
                    );
                }
            }
        }
    }
    doc.to_compact_string()
}

fn parse(json: &str) -> FormulaGraph {
    let mut g = FormulaGraph::from_json_str(json).expect("a reordered graph parses");
    g.validate().expect("a reordered graph validates");
    g
}

#[derive(Default)]
struct Stats {
    /// Nodes left out in a reordering because they read no `and` or `or` whose operands it puts
    /// in another order.
    nothing_to_reorder: usize,
    /// Comparisons in which a sweep was refused with an arithmetic overflow or a cell budget: by
    /// both orders with one parameter, by either with two.
    refused: usize,
    atlases_compared: usize,
    points_compared: usize,
    /// Points strictly inside a regime, where provenance is compared.
    points_inside: usize,
    /// Of those, the points at which the regime reports at least one active branch.
    points_with_branches: usize,
    /// Ends of regimes at which the regime and the point evaluator label a `brackets` at input
    /// zero differently, the one difference that is tolerated.
    ends_labeled_differently: usize,
    /// Comparisons in which the left-to-right rule gives the two orders different answers at
    /// some point.
    cases_left_to_right_differs: usize,
    /// Areas that could not be summed within `i128`.
    area_sums_skipped: usize,
    /// Witnesses of cells at which provenance was compared with the point evaluator.
    witnesses_compared: usize,
    /// Of those, the witnesses at which the cell reports at least one active branch.
    witnesses_with_branches: usize,
    /// Witnesses on an equality locus, which a sweep of two parameters does not represent.
    witnesses_on_locus: usize,
    /// Witnesses that could not be placed or evaluated within `i128`.
    witnesses_skipped: usize,
}

/// Breakpoints and midpoints of every regime.
fn points_of(atlas: &Atlas) -> Vec<Rational> {
    let two = Rational::from_int(2);
    let mut pts = Vec::new();
    for reg in &atlas.regimes {
        let (a, b) = (reg.interval.lo, reg.interval.hi);
        pts.push(a);
        pts.push(b);
        if let Some(mid) = a.checked_add(b).ok().and_then(|s| s.checked_div(two).ok()) {
            pts.push(mid);
        }
    }
    pts.sort();
    pts.dedup();
    pts
}

/// One node of one graph in one reordering, over one swept parameter. `graph` is the decorated
/// graph and `json` its text.
fn check_1d(
    case: &Case,
    graph: &FormulaGraph,
    json: &str,
    outputs: &[String],
    how: Reorder,
    stats: &mut Stats,
) -> Result<(), Failure> {
    let (json, changed) = reordered(json, how);
    if changed == 0 {
        stats.nothing_to_reorder += 1;
        return Ok(());
    }
    let other = parse(&json);
    let (axis, lo, hi) = (case.axis.as_str(), case.lo, case.hi);

    let as_generated = discretize_1d(graph, axis, lo, hi, &case.state, outputs);
    let as_reordered = discretize_1d(&other, axis, lo, hi, &case.state, outputs);
    let atlas = match (as_generated, as_reordered) {
        (Ok(a), Ok(b)) => {
            if a != b {
                return fail(
                    "O1",
                    format!(
                        "the two orders give different atlases ({:?})\n  as generated: {} regimes, {} boundaries\n  reordered:    {} regimes, {} boundaries",
                        how,
                        a.regimes.len(),
                        a.boundaries.len(),
                        b.regimes.len(),
                        b.boundaries.len()
                    ),
                );
            }
            a
        }
        (Err(CoreError::Rational(_)), Err(CoreError::Rational(_))) => {
            stats.refused += 1;
            return Ok(());
        }
        (a, b) => {
            return fail(
                "O1",
                format!(
                    "one order is answered and the other is not ({:?}): as generated {:?}, reordered {:?}",
                    how,
                    a.err().map(|e| e.to_string()),
                    b.err().map(|e| e.to_string())
                ),
            )
        }
    };
    stats.atlases_compared += 1;

    let mut left_to_right_differs = false;
    for p in points_of(&atlas) {
        let mut state = case.state.clone();
        state.params.insert(case.axis.clone(), Some(p));
        let direct = match (
            eval_point(graph, &state, None, outputs),
            eval_point(&other, &state, None, outputs),
        ) {
            (Ok(a), Ok(b)) => {
                if a != b {
                    return fail(
                        "O2",
                        format!(
                            "eval_point differs between the two orders at {} = {} ({:?})\n  as generated: {:?}\n  reordered:    {:?}",
                            axis, p, how, a, b
                        ),
                    );
                }
                a
            }
            (Err(CoreError::Rational(_)), Err(CoreError::Rational(_))) => continue,
            (a, b) => {
                return fail(
                    "O2",
                    format!(
                    "eval_point answers one order and not the other at {} = {} ({:?}): {:?} / {:?}",
                    axis,
                    p,
                    how,
                    a.err().map(|e| e.to_string()),
                    b.err().map(|e| e.to_string())
                ),
                )
            }
        };
        stats.points_compared += 1;

        let holders: Vec<_> = atlas
            .regimes
            .iter()
            .filter(|r| r.interval.contains(p))
            .collect();
        if holders.len() != 1 {
            return fail(
                "O3",
                format!("{} regimes hold {} = {}", holders.len(), axis, p),
            );
        }
        let regime = holders[0];
        // Strictly inside a regime the two must report the same provenance. At an end of one,
        // a single difference is tolerated and counted; it is described below.
        let inside = regime.interval.lo < p && p < regime.interval.hi;
        if inside {
            stats.points_inside += 1;
            if !regime.active_branches.is_empty() {
                stats.points_with_branches += 1;
            }
            if regime.active_branches != direct.active_branches
                || regime.citations != direct.citations
            {
                return fail(
                    "O3",
                    format!(
                        "the regime and eval_point disagree on provenance at {} = {}\n  regime:     {:?} {:?}\n  eval_point: {:?} {:?}",
                        axis, p, regime.active_branches, regime.citations, direct.active_branches, direct.citations
                    ),
                );
            }
        } else if regime.active_branches != direct.active_branches
            || regime.citations != direct.citations
        {
            // One difference is known at an end (section 7 of the harness design): where the
            // input of a labelled `brackets` is exactly zero, the point evaluator names the
            // `zero` branch and the regime that holds the point names the first tier.
            let regime_only: Vec<&String> = regime
                .active_branches
                .difference(&direct.active_branches)
                .collect();
            let direct_only: BTreeSet<&String> = direct
                .active_branches
                .difference(&regime.active_branches)
                .collect();
            let known = regime.citations == direct.citations
                && !regime_only.is_empty()
                && regime_only.len() == direct_only.len()
                && regime_only.iter().all(|branch| {
                    branch
                        .strip_suffix(":tier_1")
                        .map(|label| direct_only.contains(&format!("{}:zero", label)))
                        .unwrap_or(false)
                });
            if !known {
                return fail(
                    "O3",
                    format!(
                        "the regime and eval_point disagree on provenance at an end, {} = {}\n  regime:     {:?} {:?}\n  eval_point: {:?} {:?}",
                        axis, p, regime.active_branches, regime.citations, direct.active_branches, direct.citations
                    ),
                );
            }
            stats.ends_labeled_differently += 1;
        }

        if !left_to_right_differs {
            for oid in outputs {
                let a = Reference::new(graph, &atlas.circumstances, &state.params)
                    .left_to_right()
                    .node(oid);
                let b = Reference::new(&other, &atlas.circumstances, &state.params)
                    .left_to_right()
                    .node(oid);
                if let (Ok(a), Ok(b)) = (a, b) {
                    if a != b {
                        left_to_right_differs = true;
                        break;
                    }
                }
            }
        }
    }
    if left_to_right_differs {
        stats.cases_left_to_right_differs += 1;
    }
    Ok(())
}

/// The area each combination of closed forms, active branches and citations covers.
fn area_by_class(atlas: &Atlas2D) -> Option<BTreeMap<String, Rational>> {
    let mut classes: BTreeMap<String, Rational> = BTreeMap::new();
    for reg in &atlas.regimes {
        let forms: Vec<String> = reg
            .outputs
            .iter()
            .map(|(id, out)| format!("{}={:?}", id, out.formula))
            .collect();
        let key = format!("{:?} {:?} {:?}", forms, reg.active_branches, reg.citations);
        let sum = classes.entry(key).or_insert(Rational::ZERO);
        *sum = sum.checked_add(reg.area).ok()?;
    }
    Some(classes)
}

fn state_at(case: &Case2D, p: Point2D) -> StateInput {
    let mut st = case.state.clone();
    st.params.insert("x".to_string(), Some(p.x));
    st.params.insert("y".to_string(), Some(p.y));
    st
}

/// The comparisons whose two sides are equal numbers at `p`, or `None` when the reference could
/// not evaluate every output there.
fn ties_at(
    case: &Case2D,
    graph: &FormulaGraph,
    outputs: &[String],
    atlas: &Atlas2D,
    p: Point2D,
) -> Option<BTreeSet<usize>> {
    let st = state_at(case, p);
    let mut reference = Reference::new(graph, &atlas.circumstances, &st.params);
    for oid in outputs {
        reference.node(oid).ok()?;
    }
    Some(reference.ties().clone())
}

/// One node of one graph in one reordering, over two swept parameters. `graph` is the decorated
/// graph and `json` its text.
fn check_2d(
    case: &Case2D,
    graph: &FormulaGraph,
    json: &str,
    outputs: &[String],
    how: Reorder,
    stats: &mut Stats,
) -> Result<(), Failure> {
    let (json, changed) = reordered(json, how);
    if changed == 0 {
        stats.nothing_to_reorder += 1;
        return Ok(());
    }
    let other = parse(&json);
    let sweep = |g: &FormulaGraph| {
        discretize_2d(
            g,
            "x",
            case.x_lo,
            case.x_hi,
            "y",
            case.y_lo,
            case.y_hi,
            &case.state,
            outputs,
            DEFAULT_MAX_CELLS_2D,
        )
    };
    // The two orders cut the box into different cells, so one can exceed a budget or leave
    // `i128` where the other does not. A refusal is not an answer, and is not compared.
    let (a, b) = match (sweep(graph), sweep(&other)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(CoreError::Rational(_)) | Err(CoreError::CellLimitExceeded(_)), _)
        | (_, Err(CoreError::Rational(_)) | Err(CoreError::CellLimitExceeded(_))) => {
            stats.refused += 1;
            return Ok(());
        }
        (a, b) => {
            return fail(
                "O4",
                format!(
                    "discretize_2d failed on an affine case ({:?}): {:?} / {:?}",
                    how,
                    a.err().map(|e| e.to_string()),
                    b.err().map(|e| e.to_string())
                ),
            )
        }
    };
    let (Some(ca), Some(cb)) = (area_by_class(&a), area_by_class(&b)) else {
        stats.area_sums_skipped += 1;
        return Ok(());
    };
    stats.atlases_compared += 1;
    if ca != cb {
        let only_a: Vec<_> = ca.iter().filter(|(k, v)| cb.get(*k) != Some(v)).collect();
        let only_b: Vec<_> = cb.iter().filter(|(k, v)| ca.get(*k) != Some(v)).collect();
        return fail(
            "O4",
            format!(
                "the two orders give a class different areas ({:?})\n  as generated: {:?}\n  reordered:    {:?}",
                how, only_a, only_b
            ),
        );
    }

    for reg in &a.regimes {
        let p = reg.witness;
        let (Some(true), Some((q1, q2))) =
            (strictly_inside(&reg.polygon, p), nearby(&reg.polygon, p))
        else {
            stats.witnesses_skipped += 1;
            continue;
        };
        let (Some(t), Some(t1), Some(t2)) = (
            ties_at(case, graph, outputs, &a, p),
            ties_at(case, graph, outputs, &a, q1),
            ties_at(case, graph, outputs, &a, q2),
        ) else {
            stats.witnesses_skipped += 1;
            continue;
        };
        if ties_that_do_not_persist(&t, &t1, &t2) {
            stats.witnesses_on_locus += 1;
            continue;
        }
        let direct = match eval_point(graph, &state_at(case, p), None, outputs) {
            Ok(ev) => ev,
            Err(CoreError::Rational(_)) => {
                stats.witnesses_skipped += 1;
                continue;
            }
            Err(e) => {
                return fail(
                    "engine",
                    format!("eval_point failed at ({}, {}): {}", p.x, p.y, e),
                )
            }
        };
        stats.witnesses_compared += 1;
        if !reg.active_branches.is_empty() {
            stats.witnesses_with_branches += 1;
        }
        if reg.active_branches != direct.active_branches || reg.citations != direct.citations {
            return fail(
                "O5",
                format!(
                    "cell {} and eval_point disagree on provenance at ({}, {})\n  cell:       {:?} {:?}\n  eval_point: {:?} {:?}",
                    reg.index, p.x, p.y, reg.active_branches, reg.citations, direct.active_branches, direct.citations
                ),
            );
        }
    }
    Ok(())
}

#[test]
fn a_sweep_of_one_parameter_does_not_depend_on_the_order_of_operands() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_CASES_1D);

    let mut stats = Stats::default();
    let mut comparisons = 0usize;
    for i in 0..cases {
        let seed = first.wrapping_add(i);
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_1d(seed)
        });
        let json = decorated(&case.json);
        let graph = parse(&json);
        let dump = || dump_graph("order-1d", case.seed, &json);
        for how in REORDERINGS {
            let reading = nodes_that_read_a_reordered_condition(&json, how);
            for oid in &case.outputs {
                if !reading.contains(oid) {
                    stats.nothing_to_reorder += 1;
                    continue;
                }
                comparisons += 1;
                let checked = guarded(seed, &dump, || {
                    check_1d(
                        &case,
                        &graph,
                        &json,
                        std::slice::from_ref(oid),
                        how,
                        &mut stats,
                    )
                });
                if let Err(f) = checked {
                    panic!(
                        "property {} failed for seed {}, node {}\n{}\nwindow: {} in [{}, {}]\ngraph: {}\nreproduce: GRAPHULA_CHECK_SEED={} GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test condition_order",
                        f.property, seed, oid, f.detail, case.axis, case.lo, case.hi, dump(), seed
                    );
                }
            }
        }
    }

    println!(
        "condition_order 1D: {} cases from seed {}, in {} orders every node that reads a reordered and/or; {} atlases compared, {} points compared, provenance compared at {} points inside a regime ({} with active branches) and at the ends, where {} carry the known difference in the label of a brackets at zero, {} nodes with nothing to reorder, {} refused by both orders; the left-to-right rule depends on the order in {}",
        cases,
        first,
        REORDERINGS.len(),
        stats.atlases_compared,
        stats.points_compared,
        stats.points_inside,
        stats.points_with_branches,
        stats.ends_labeled_differently,
        stats.nothing_to_reorder,
        stats.refused,
        stats.cases_left_to_right_differs
    );

    // A run of some size must compare something, must be able to tell the two rules apart, and
    // must look at active branches and at citations. Few of its sweeps may be refused.
    if cases >= 200 {
        assert!(
            stats.atlases_compared as u64 >= cases
                && 10 * stats.atlases_compared >= 9 * comparisons,
            "too few atlases compared: {} of {} comparisons over {} cases",
            stats.atlases_compared,
            comparisons,
            cases
        );
        // Few generated conditions have an operand that is not determined beside one that
        // settles, which is what it takes: one comparison in two hundred is required.
        assert!(
            200 * stats.cases_left_to_right_differs >= stats.atlases_compared,
            "the generated graphs hardly ever tell the two rules apart: {} of {}",
            stats.cases_left_to_right_differs,
            stats.atlases_compared
        );
        assert!(
            2 * stats.points_with_branches >= stats.points_inside,
            "too few points carry an active branch: {} of {}",
            stats.points_with_branches,
            stats.points_inside
        );
        assert!(
            20 * stats.refused <= comparisons,
            "too many sweeps refused: {} of {}",
            stats.refused,
            comparisons
        );
    }
}

#[test]
fn a_sweep_of_two_parameters_does_not_depend_on_the_order_of_operands() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_CASES_2D);

    let mut stats = Stats::default();
    let mut comparisons = 0usize;
    for i in 0..cases {
        let seed = first.wrapping_add(i);
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_2d(seed)
        });
        let json = decorated(&case.json);
        let graph = parse(&json);
        let dump = || dump_graph("order-2d", case.seed, &json);
        for how in REORDERINGS {
            let reading = nodes_that_read_a_reordered_condition(&json, how);
            for oid in &case.outputs {
                if !reading.contains(oid) {
                    stats.nothing_to_reorder += 1;
                    continue;
                }
                comparisons += 1;
                let checked = guarded(seed, &dump, || {
                    check_2d(
                        &case,
                        &graph,
                        &json,
                        std::slice::from_ref(oid),
                        how,
                        &mut stats,
                    )
                });
                if let Err(f) = checked {
                    panic!(
                        "property {} failed for seed {}, node {}\n{}\ngraph: {}\nreproduce: GRAPHULA_CHECK_SEED={} GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test condition_order",
                        f.property, seed, oid, f.detail, dump(), seed
                    );
                }
            }
        }
    }

    println!(
        "condition_order 2D: {} cases from seed {}, in {} orders every node that reads a reordered and/or; {} pairs of atlases compared, provenance compared at {} witnesses ({} with active branches, {} on an equality locus, {} skipped), {} nodes with nothing to reorder, {} refused in one order or both, {} area sums skipped",
        cases,
        first,
        REORDERINGS.len(),
        stats.atlases_compared,
        stats.witnesses_compared,
        stats.witnesses_with_branches,
        stats.witnesses_on_locus,
        stats.witnesses_skipped,
        stats.nothing_to_reorder,
        stats.refused,
        stats.area_sums_skipped
    );

    if cases >= 200 {
        assert!(
            stats.atlases_compared as u64 >= cases
                && 10 * stats.atlases_compared >= 9 * comparisons,
            "too few pairs of atlases compared: {} of {} comparisons over {} cases",
            stats.atlases_compared,
            comparisons,
            cases
        );
        assert!(
            stats.witnesses_compared >= stats.atlases_compared
                && 2 * stats.witnesses_with_branches >= stats.witnesses_compared,
            "too few witnesses carry an active branch: {} compared over {} pairs, {} with active branches",
            stats.witnesses_compared,
            stats.atlases_compared,
            stats.witnesses_with_branches
        );
        assert!(
            20 * (stats.refused + stats.area_sums_skipped) <= comparisons
                && 20 * (stats.witnesses_on_locus + stats.witnesses_skipped)
                    <= stats.witnesses_compared,
            "too much set aside: {} sweeps refused and {} area sums skipped of {} comparisons, {} witnesses on a locus and {} skipped beside {} compared",
            stats.refused,
            stats.area_sums_skipped,
            comparisons,
            stats.witnesses_on_locus,
            stats.witnesses_skipped,
            stats.witnesses_compared
        );
    }
}
