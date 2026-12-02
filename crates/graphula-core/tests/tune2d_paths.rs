//! The two ways of counting the cells of 2D tuning, compared: slice M7.1 of
//! `docs/design/m7-arrangement-dual-graph-tuning.md`.
//!
//! `tune_2d` classifies the corpus once and carries the counts across the edges that cells share.
//! `tune_2d_by_evaluation` is the counting of M5, kept as a reference: it evaluates every record
//! at the witness of every cell.
//!
//! For every cell of every case the test recomputes, at the cell's witness and for every record,
//! the class of the regimes of the record's own atlas that contain the witness (the *regime
//! class*) and the class `eval_point` gives there. It then requires:
//!
//! - `tune_2d` reports the tuple of the regime classes, and the reference path the tuple of the
//!   point evaluations.
//! - A record whose point evaluation differs from its regime class has the witness on a locus of
//!   finding R13: some comparison ties at the witness and not at both of two nearby points. Such a
//!   record at a witness in general position is a failure. When the test cannot decide which it
//!   is within `i128`, the record is counted as undecided. None may be undecided on the fixture
//!   corpus or on the pinned seeds, and at most one in ten on a generated range of 200 cases or
//!   more. So every difference between the counts of the two reports that the test can decide is
//!   explained by a witness on a locus.
//! - When no cell of a case differs, the two reports are equal in every field but the counters.
//! - A record's regime class differs between two cells that share an edge exactly as often as
//!   `tune_2d` says an owner entry was applied (Lemma 2 of the design), with the shared edges
//!   found here by the test and not taken from the engine.
//! - In every record's atlas, the left regime of an adjacency lies to the left of its edge and the
//!   right regime to its right. `tune_2d` reads the side of a class change from that direction.
//! - The counters: `tune_2d` reads every labeled record once and calls the point evaluator not at
//!   all; the reference path calls it once for every record at every cell.
//!
//! The cases are the labeled fixture corpus on every pair of bounded parameters of the two graphs
//! it was written for, and the generated corpora of `differential_tune2d.rs` with its pinned
//! seeds. `GRAPHULA_CHECK_SEED` and `GRAPHULA_CHECK_CASES` work as in `differential_1d.rs`.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use graphula_core::{
    discretize_2d, eval_point, parse_labeled_jsonl, tune_2d, tune_2d_by_evaluation, Atlas2D,
    CoreError, ExpectedValue, LabeledRecord, Point2D, Polygon, StateInput, TuneConstraints,
    TuneCounters2D, TuneObjective, TuneReport2D, DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Rational};

use support::common::{dump_graph, env_u64, fail, guarded, ties_that_do_not_persist, Failure};
use support::confusion::{class_of, Class, Tuple};
use support::generator::{generate_tune_2d, TUNE_2D_CASES, TUNE_2D_FIRST_SEED, TUNE_2D_R13_SEEDS};
use support::geometry::{cross, nearby, on_boundary, strictly_inside};
use support::reference::{RefError, Reference};

/// The first seed and the case count of `differential_tune2d.rs`, so that both tests read the
/// same generated corpora.
const DEFAULT_FIRST_SEED: u64 = TUNE_2D_FIRST_SEED;
const DEFAULT_CASES: u64 = TUNE_2D_CASES;

/// The seeds `differential_tune2d.rs` pins for finding R13. On each, the reference path counts at
/// least one cell from a witness on a locus, so the two reports must differ there.
const R13_SEEDS: [u64; 2] = TUNE_2D_R13_SEEDS;

/// One tuning problem.
struct Case<'a> {
    graph: &'a FormulaGraph,
    axis_x: &'a str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &'a str,
    y_lo: Rational,
    y_hi: Rational,
    records: &'a [LabeledRecord],
    output: &'a str,
    positive: &'a str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &'a TuneConstraints,
}

#[derive(Default)]
struct Stats {
    cases: usize,
    /// Cases in which both paths returned a report.
    compared: usize,
    /// Cases both paths refused with the same error.
    refused_alike: usize,
    /// Of those, cases refused because a product of two swept parameters is not affine.
    refused_non_affine: usize,
    /// Cases in which the owner entries applied were compared with the class changes across
    /// shared edges. A case is left out when one of its cells could not be recomputed.
    owner_counts_checked: usize,
    /// Cases one path refused on `i128` overflow while the other returned a report.
    walk_alone_overflowed: usize,
    reference_alone_overflowed: usize,
    cells: usize,
    /// Cells the test could not recompute within `i128`.
    cells_skipped: usize,
    /// Cells whose tuples differ between the two paths.
    cells_differing: usize,
    /// Pairs of a cell and a record whose point evaluation at the witness is not its regime class.
    records_on_locus: usize,
    /// Of those, pairs for which the test could not decide within `i128` whether the witness is in
    /// general position.
    records_undecided: usize,
    dual_edges: usize,
    /// Dual edges on which the conservative check ran: those the walk did not need.
    edges_checked: usize,
    owner_updates: usize,
    /// Adjacencies of the records' atlases whose edge direction was checked.
    adjacencies_checked: usize,
    record_classifications: usize,
    point_evaluations: usize,
}

/// The signature `tune_2d` and `tune_2d_by_evaluation` share.
type Tuner = fn(
    &FormulaGraph,
    &str,
    Rational,
    Rational,
    &str,
    Rational,
    Rational,
    &[LabeledRecord],
    &str,
    &str,
    TuneObjective,
    Rational,
    Rational,
    &TuneConstraints,
    usize,
) -> Result<TuneReport2D, CoreError>;

fn run(case: &Case, tuner: Tuner) -> Result<TuneReport2D, CoreError> {
    tuner(
        case.graph,
        case.axis_x,
        case.x_lo,
        case.x_hi,
        case.axis_y,
        case.y_lo,
        case.y_hi,
        case.records,
        case.output,
        case.positive,
        case.objective,
        case.fp_cost,
        case.fn_cost,
        case.constraints,
        DEFAULT_MAX_CELLS_2D,
    )
}

/// The state of a record with the two swept parameters set to `p`.
fn state_at(case: &Case, rec: &LabeledRecord, p: Point2D) -> StateInput {
    let mut st = rec.state.clone();
    st.params.insert(case.axis_x.to_string(), Some(p.x));
    st.params.insert(case.axis_y.to_string(), Some(p.y));
    st
}

/// The class of the regimes of `atlas` that contain `p`, edges included. `None` when exact
/// arithmetic leaves `i128`.
fn regime_class(case: &Case, atlas: &Atlas2D, p: Point2D) -> Result<Option<Class>, Failure> {
    let mut found: Option<Class> = None;
    for reg in &atlas.regimes {
        let (Some(inside), Some(on_edge)) = (
            strictly_inside(&reg.polygon, p),
            on_boundary(&reg.polygon, p),
        ) else {
            return Ok(None);
        };
        if !inside && !on_edge {
            continue;
        }
        let class = class_of(&reg.outputs[case.output].at_witness, case.positive)?;
        match found {
            None => found = Some(class),
            Some(c) if c == class => {}
            Some(c) => {
                return fail(
                    "cell",
                    format!(
                        "({}, {}) is a cell's witness and lies in regimes of class {:?} and {:?}",
                        p.x, p.y, c, class
                    ),
                )
            }
        }
    }
    match found {
        Some(c) => Ok(Some(c)),
        None => fail(
            "cell",
            format!("no regime of a record's atlas contains ({}, {})", p.x, p.y),
        ),
    }
}

/// Whether the witness `p` of the cell `poly` lies on a locus for `rec`: a comparison ties at `p`
/// and not at both of two nearby points. `None` when that cannot be decided within `i128`.
fn on_locus(
    case: &Case,
    rec: &LabeledRecord,
    poly: &Polygon,
    p: Point2D,
) -> Result<Option<bool>, Failure> {
    let Some((q1, q2)) = nearby(poly, p) else {
        return Ok(None);
    };
    let mut ties: Vec<BTreeSet<usize>> = Vec::with_capacity(3);
    for at in [p, q1, q2] {
        let st = state_at(case, rec, at);
        let mut reference = Reference::new(case.graph, &st.circumstances, &st.params);
        match reference.node(case.output) {
            Ok(_) => ties.push(reference.ties().clone()),
            Err(RefError::Malformed(m)) => {
                return fail("harness", format!("reference could not evaluate: {}", m))
            }
            Err(_) => return Ok(None),
        }
    }
    Ok(Some(ties_that_do_not_persist(&ties[0], &ties[1], &ties[2])))
}

/// Every field of a report but its counters.
fn without_counters(report: &TuneReport2D) -> TuneReport2D {
    TuneReport2D {
        counters: TuneCounters2D::default(),
        ..report.clone()
    }
}

/// The shared edges of the cells, found from the cells alone: pairs of cells that have an edge
/// with the same two ends. Also checks Euler's formula for the subdivision of the box.
fn shared_edges(case: &Case, report: &TuneReport2D) -> Result<Vec<(usize, usize)>, Failure> {
    let mut by_ends: BTreeMap<(Point2D, Point2D), Vec<usize>> = BTreeMap::new();
    let mut vertices: BTreeSet<Point2D> = BTreeSet::new();
    for cell in &report.cells {
        let v = &cell.polygon.vertices;
        for k in 0..v.len() {
            let (p, q) = (v[k], v[(k + 1) % v.len()]);
            vertices.insert(p);
            by_ends
                .entry((p.min(q), p.max(q)))
                .or_default()
                .push(cell.index);
        }
    }
    let mut shared = Vec::new();
    let mut on_box = 0usize;
    for ((p, q), cells) in &by_ends {
        match cells.as_slice() {
            [a, b] => shared.push((*a, *b)),
            [_] => {
                let on_side = (p.x == case.x_lo && q.x == case.x_lo)
                    || (p.x == case.x_hi && q.x == case.x_hi)
                    || (p.y == case.y_lo && q.y == case.y_lo)
                    || (p.y == case.y_hi && q.y == case.y_hi);
                if !on_side {
                    return fail(
                        "arrangement",
                        format!(
                            "the edge ({}, {}) to ({}, {}) is inside the box and belongs to one cell",
                            p.x, p.y, q.x, q.y
                        ),
                    );
                }
                on_box += 1;
            }
            _ => {
                return fail(
                    "arrangement",
                    format!(
                        "{} cells have the edge ({}, {}) to ({}, {})",
                        cells.len(),
                        p.x,
                        p.y,
                        q.x,
                        q.y
                    ),
                )
            }
        }
    }
    // Vertices - edges + cells = 1 for a connected subdivision of the box, the outside not counted.
    if vertices.len() + report.cells.len() != shared.len() + on_box + 1 {
        return fail(
            "arrangement",
            format!(
                "Euler's formula fails: {} vertices, {} shared edges, {} edges on the box, {} cells",
                vertices.len(),
                shared.len(),
                on_box,
                report.cells.len()
            ),
        );
    }
    Ok(shared)
}

/// What a case came to: the number of cells whose tuples differ between the two paths, or `None`
/// when the two paths were not both there to compare.
fn check_case(case: &Case, stats: &mut Stats) -> Result<Option<usize>, Failure> {
    stats.cases += 1;
    let walk = run(case, tune_2d);
    let reference = run(case, tune_2d_by_evaluation);
    let (walk, reference) = match (walk, reference) {
        (Ok(w), Ok(r)) => (w, Some(r)),
        (Ok(w), Err(CoreError::Rational(_))) => {
            stats.reference_alone_overflowed += 1;
            (w, None)
        }
        (Err(CoreError::Rational(_)), Ok(_)) => {
            stats.walk_alone_overflowed += 1;
            return Ok(None);
        }
        (Err(w), Err(r)) => {
            let alike = w.to_string() == r.to_string()
                || matches!((&w, &r), (CoreError::Rational(_), CoreError::Rational(_)));
            let refusal = matches!(
                w,
                CoreError::Rational(_)
                    | CoreError::CellLimitExceeded(_)
                    | CoreError::NonAffineSweep(_)
            );
            if !alike || !refusal {
                return fail(
                    "paths",
                    format!(
                        "tune_2d failed with '{}', the reference path with '{}'",
                        w, r
                    ),
                );
            }
            stats.refused_alike += 1;
            if matches!(w, CoreError::NonAffineSweep(_)) {
                stats.refused_non_affine += 1;
            }
            return Ok(None);
        }
        (Err(w), Ok(_)) => return fail("paths", format!("tune_2d alone failed: {}", w)),
        (Ok(_), Err(r)) => return fail("paths", format!("the reference path alone failed: {}", r)),
    };

    // The records in the order both paths read them, each with its own atlas.
    let outputs = vec![case.output.to_string()];
    let mut labeled: Vec<(&LabeledRecord, bool, Atlas2D)> = Vec::new();
    for rec in case.records {
        let Some(expected) = rec.expected.get(case.output) else {
            continue;
        };
        let mut sweep_state = rec.state.clone();
        sweep_state.params.remove(case.axis_x);
        sweep_state.params.remove(case.axis_y);
        let atlas = match discretize_2d(
            case.graph,
            case.axis_x,
            case.x_lo,
            case.x_hi,
            case.axis_y,
            case.y_lo,
            case.y_hi,
            &sweep_state,
            &outputs,
            DEFAULT_MAX_CELLS_2D,
        ) {
            Ok(a) => a,
            Err(e) => return fail("harness", format!("discretize_2d failed: {}", e)),
        };
        // `tune_2d` reads the side of a class change from the direction of the shared edge: the
        // left regime of an adjacency lies to the left of its edge, the right regime to its right.
        for adj in &atlas.adjacencies {
            let (from, to) = adj.edge;
            let left = cross(from, to, atlas.regimes[adj.left_regime].witness);
            let right = cross(from, to, atlas.regimes[adj.right_regime].witness);
            match (left, right) {
                (Some(l), Some(r)) if l.is_positive() && r.is_negative() => {
                    stats.adjacencies_checked += 1
                }
                (Some(_), Some(_)) => {
                    return fail(
                        "direction",
                        format!(
                            "record {}: regime {} is not to the left, or regime {} not to the right, of the edge ({}, {}) to ({}, {})",
                            rec.id, adj.left_regime, adj.right_regime, from.x, from.y, to.x, to.y
                        ),
                    )
                }
                _ => {}
            }
        }
        labeled.push((rec, expected.is_positive(case.positive), atlas));
    }

    // Counters.
    let n_cells = walk.cells.len();
    let c = walk.counters;
    if c.record_classifications != walk.evaluated_records
        || c.point_evaluations != 0
        || c.cells != n_cells
        || walk.evaluated_records != labeled.len()
    {
        return fail(
            "counters",
            format!(
                "tune_2d: {:?} with {} cells and {} evaluated records of {} labeled",
                c,
                n_cells,
                walk.evaluated_records,
                labeled.len()
            ),
        );
    }
    if let Some(r) = &reference {
        let rc = r.counters;
        if rc.record_classifications != 0
            || rc.point_evaluations != n_cells * r.evaluated_records
            || rc.cells != n_cells
            || rc.dual_edges != 0
            || rc.owner_updates != 0
        {
            return fail(
                "counters",
                format!(
                    "reference path: {:?} with {} cells and {} evaluated records",
                    rc, n_cells, r.evaluated_records
                ),
            );
        }
        // The cells themselves are the same in both reports.
        let same_cells = r.cells.len() == n_cells
            && walk.cells.iter().zip(&r.cells).all(|(a, b)| {
                a.index == b.index
                    && a.polygon == b.polygon
                    && a.witness == b.witness
                    && a.area == b.area
            });
        if !same_cells {
            return fail("paths", "the two paths report different cells".to_string());
        }
    }

    // Both tuples at every cell, by brute force, and every record's regime class there.
    let mut classes: Vec<Option<Vec<Class>>> = Vec::with_capacity(n_cells);
    let mut differing = 0usize;
    for cell in &walk.cells {
        let mut by_regime = Tuple::default();
        let mut by_point = Tuple::default();
        let mut here: Vec<Class> = Vec::with_capacity(labeled.len());
        let mut skipped = false;
        for (rec, truth, atlas) in &labeled {
            let Some(regime) = regime_class(case, atlas, cell.witness)? else {
                skipped = true;
                break;
            };
            by_regime.count(*truth, regime);
            here.push(regime);
            if reference.is_none() {
                continue;
            }
            let point = match eval_point(
                case.graph,
                &state_at(case, rec, cell.witness),
                None,
                &outputs,
            ) {
                Ok(ev) => class_of(&ev.outputs[case.output], case.positive)?,
                Err(e) => {
                    return fail(
                        "harness",
                        format!("eval_point failed where the reference path did not: {}", e),
                    )
                }
            };
            by_point.count(*truth, point);
            if point == regime {
                continue;
            }
            stats.records_on_locus += 1;
            match on_locus(case, rec, &cell.polygon, cell.witness)? {
                Some(true) => {}
                None => stats.records_undecided += 1,
                Some(false) => {
                    return fail(
                        "explained",
                        format!(
                            "record {} at the witness ({}, {}) of cell {}: eval_point gives {:?}, its regime {:?}, and the witness is in general position",
                            rec.id, cell.witness.x, cell.witness.y, cell.index, point, regime
                        ),
                    )
                }
            }
        }
        stats.cells += 1;
        if skipped {
            stats.cells_skipped += 1;
            classes.push(None);
            continue;
        }
        classes.push(Some(here));

        let walked = Tuple::of_cell(cell);
        if walked != by_regime {
            return fail(
                "walk",
                format!(
                    "cell {} with witness ({}, {})\n  tune_2d: {:?}\n  regime classes: {:?}",
                    cell.index, cell.witness.x, cell.witness.y, walked, by_regime
                ),
            );
        }
        if let Some(r) = &reference {
            let evaluated = Tuple::of_cell(&r.cells[cell.index]);
            if evaluated != by_point {
                return fail(
                    "reference path",
                    format!(
                        "cell {} with witness ({}, {})\n  reference path: {:?}\n  eval_point: {:?}",
                        cell.index, cell.witness.x, cell.witness.y, evaluated, by_point
                    ),
                );
            }
            if evaluated != walked {
                differing += 1;
            }
        }
    }
    stats.cells_differing += differing;

    // Lemma 2, counted: across every shared edge, as many records change regime class as tune_2d
    // applied owner entries.
    let shared = shared_edges(case, &walk)?;
    if shared.len() != c.dual_edges {
        return fail(
            "counters",
            format!(
                "tune_2d reports {} dual edges; the cells share {} edges",
                c.dual_edges,
                shared.len()
            ),
        );
    }
    let mut changes = Some(0usize);
    for (a, b) in &shared {
        match (&classes[*a], &classes[*b], &mut changes) {
            (Some(ca), Some(cb), Some(n)) => {
                *n += ca.iter().zip(cb).filter(|(x, y)| x != y).count()
            }
            _ => changes = None,
        }
    }
    if let Some(n) = changes {
        if n != c.owner_updates {
            return fail(
                "counters",
                format!(
                    "tune_2d applied {} owner entries; {} class changes lie across shared edges",
                    c.owner_updates, n
                ),
            );
        }
        stats.owner_counts_checked += 1;
    }
    stats.dual_edges += c.dual_edges;
    stats.edges_checked += c.dual_edges + 1 - n_cells;
    stats.owner_updates += c.owner_updates;
    stats.record_classifications += c.record_classifications;

    let Some(reference) = reference else {
        return Ok(None);
    };
    stats.compared += 1;
    stats.point_evaluations += reference.counters.point_evaluations;
    if differing == 0 && without_counters(&walk) != without_counters(&reference) {
        return fail(
            "paths",
            "no cell differs and the two reports are not equal".to_string(),
        );
    }
    Ok(Some(differing))
}

#[test]
fn the_walk_and_the_reference_path_agree_on_the_fixture_corpus() {
    let corpus = parse_labeled_jsonl(include_str!(
        "../../../fixtures/brand-impersonation-labeled.jsonl"
    ))
    .unwrap();
    let graphs = [
        (
            "brand-impersonation.json",
            include_str!("../../../fixtures/brand-impersonation.json"),
        ),
        (
            "brand-impersonation-v2.json",
            include_str!("../../../fixtures/brand-impersonation-v2.json"),
        ),
    ];
    let labels: BTreeSet<String> = corpus
        .iter()
        .filter_map(|r| r.expected.get("verdict"))
        .flat_map(|e| match e {
            ExpectedValue::Sym(s) => vec![s.clone()],
            ExpectedValue::Set(set) => set.iter().cloned().collect(),
        })
        .collect();
    assert!(labels.len() >= 2, "the fixture corpus has one label only");
    let constraints = TuneConstraints::default();

    let mut stats = Stats::default();
    for (name, text) in graphs {
        let graph = FormulaGraph::from_json_str(text).unwrap();
        let bounded: Vec<(&str, Rational, Rational)> = graph
            .params
            .iter()
            .filter_map(|p| Some((p.name.as_str(), p.min?, p.max?)))
            .collect();
        assert!(
            bounded.len() >= 2,
            "{} has fewer than two bounded parameters",
            name
        );
        let before = stats.compared;
        for (i, (axis_x, x_lo, x_hi)) in bounded.iter().enumerate() {
            for (axis_y, y_lo, y_hi) in &bounded[i + 1..] {
                for positive in &labels {
                    let case = Case {
                        graph: &graph,
                        axis_x,
                        x_lo: *x_lo,
                        x_hi: *x_hi,
                        axis_y,
                        y_lo: *y_lo,
                        y_hi: *y_hi,
                        records: &corpus,
                        output: "verdict",
                        positive,
                        objective: TuneObjective::F1,
                        fp_cost: Rational::ONE,
                        fn_cost: Rational::ONE,
                        constraints: &constraints,
                    };
                    if let Err(f) = check_case(&case, &mut stats) {
                        panic!(
                            "{} failed for {} on {} x {} with positive label {}\n{}",
                            f.property, name, axis_x, axis_y, positive, f.detail
                        );
                    }
                }
            }
        }
        assert!(
            stats.compared > before,
            "no pair of parameters of {} was compared",
            name
        );
    }
    report("fixture corpus", &stats);
    assert_eq!(
        stats.walk_alone_overflowed + stats.reference_alone_overflowed,
        0,
        "a path overflowed on the fixture corpus"
    );
    assert_eq!(
        stats.cells_skipped, 0,
        "a fixture cell could not be recomputed"
    );
    assert_eq!(
        stats.records_undecided, 0,
        "a difference on the fixture corpus could not be placed on a locus"
    );
    // The only cases refused are those in which the two swept parameters are multiplied.
    assert_eq!(
        stats.refused_alike, stats.refused_non_affine,
        "a fixture case was refused for a reason other than a non-affine sweep"
    );
    assert!(
        10 * stats.compared >= 9 * stats.cases,
        "{} of {} fixture cases were compared",
        stats.compared,
        stats.cases
    );
    assert_eq!(
        stats.owner_counts_checked, stats.compared,
        "the owner entries applied were not compared in every fixture case"
    );
    assert!(
        stats.cells > stats.compared
            && stats.edges_checked > 0
            && stats.owner_updates > 0
            && stats.adjacencies_checked > 0,
        "too little was checked on the fixture corpus"
    );
}

#[test]
fn the_walk_and_the_reference_path_agree_on_generated_corpora() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_CASES);

    let check_seed = |seed: u64, stats: &mut Stats| -> Option<usize> {
        let generated = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_tune_2d(seed)
        });
        let dump = || dump_graph("tune2d-paths", seed, &generated.json);
        let case = Case {
            graph: &generated.graph,
            axis_x: "x",
            x_lo: generated.x_lo,
            x_hi: generated.x_hi,
            axis_y: "y",
            y_lo: generated.y_lo,
            y_hi: generated.y_hi,
            records: &generated.records,
            output: &generated.output,
            positive: &generated.positive,
            objective: generated.objective,
            fp_cost: generated.fp_cost,
            fn_cost: generated.fn_cost,
            constraints: &generated.constraints,
        };
        match guarded(seed, &dump, || check_case(&case, stats)) {
            Ok(differing) => differing,
            Err(f) => panic!(
                "{} failed for seed {}\n{}\ngraph: {}\nreproduce: GRAPHULA_CHECK_SEED={} GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test tune2d_paths generated",
                f.property,
                seed,
                f.detail,
                dump(),
                seed
            ),
        }
    };

    let mut stats = Stats::default();
    for i in 0..cases {
        check_seed(first.wrapping_add(i), &mut stats);
    }
    report("generated corpora", &stats);

    // The pinned seeds are counted apart, so that the totals above describe the drawn range.
    for seed in R13_SEEDS {
        let mut pinned = Stats::default();
        let differing = check_seed(seed, &mut pinned);
        assert!(
            matches!(differing, Some(n) if n > 0),
            "pinned seed {}: the reference path no longer counts a cell from a witness on a locus",
            seed
        );
        assert!(
            pinned.records_on_locus > 0 && pinned.records_undecided == 0,
            "pinned seed {}: {} point evaluations are off their regime class, and {} of them could not be placed on a locus",
            seed,
            pinned.records_on_locus,
            pinned.records_undecided
        );
        println!(
            "tune2d_paths: pinned seed {}: {} of {} cells differ, each explained by a witness on a locus",
            seed,
            differing.unwrap_or(0),
            pinned.cells
        );
    }

    // A run that checks nothing must not pass.
    let runs = cases as usize;
    assert_eq!(stats.cases, runs, "every case is counted");
    let one_sided = stats.walk_alone_overflowed + stats.reference_alone_overflowed;
    assert_eq!(
        stats.compared + stats.refused_alike + one_sided,
        runs,
        "every case is compared or counted as refused"
    );
    // The ratios below are asserted only for runs large enough for a ratio to mean something.
    if runs >= 200 {
        assert!(
            20 * (stats.refused_alike + one_sided) <= runs,
            "{} of {} cases were refused",
            stats.refused_alike + one_sided,
            runs
        );
        assert!(
            stats.cells >= 3 * stats.compared,
            "boundaries rarely cut the box: {} cells over {} cases",
            stats.cells,
            stats.compared
        );
        assert!(
            20 * stats.cells_skipped <= stats.cells,
            "{} of {} cells could not be recomputed",
            stats.cells_skipped,
            stats.cells
        );
        assert!(
            stats.edges_checked > 0 && stats.owner_updates > 0 && stats.adjacencies_checked > 0,
            "the walk was not exercised: {} edges checked, {} owner entries applied, {} adjacencies checked",
            stats.edges_checked,
            stats.owner_updates,
            stats.adjacencies_checked
        );
        assert!(
            10 * stats.records_undecided <= stats.records_on_locus,
            "{} of {} differences could not be placed on a locus",
            stats.records_undecided,
            stats.records_on_locus
        );
        let walked = stats.compared + stats.reference_alone_overflowed;
        assert!(
            20 * (walked - stats.owner_counts_checked) <= walked,
            "the owner entries applied were compared in {} of {} cases",
            stats.owner_counts_checked,
            walked
        );
    }
}

fn report(what: &str, s: &Stats) {
    println!(
        "tune2d_paths: {}: {} cases: {} compared, {} refused alike, {} where tune_2d alone overflowed, {} where the reference path alone overflowed; {} cells, {} skipped, {} differing; {} record evaluations off their regime class, {} undecided; {} dual edges, {} checked for conservation, {} owner entries applied and compared in {} cases; {} atlas adjacencies with their direction checked; {} record classifications by tune_2d against {} point evaluations by the reference path",
        what,
        s.cases,
        s.compared,
        s.refused_alike,
        s.walk_alone_overflowed,
        s.reference_alone_overflowed,
        s.cells,
        s.cells_skipped,
        s.cells_differing,
        s.records_on_locus,
        s.records_undecided,
        s.dual_edges,
        s.edges_checked,
        s.owner_updates,
        s.owner_counts_checked,
        s.adjacencies_checked,
        s.record_classifications,
        s.point_evaluations
    );
}
