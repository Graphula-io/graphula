//! The three ways `graphula-core` can tune two parameters, compared: slices M7.1, M7.2 and M7.4
//! of `docs/design/m7-arrangement-dual-graph-tuning.md`.
//!
//! - `tune_2d` sweeps a line across the arrangement, holds only the cells that line crosses, and
//!   gives each new cell its counts from a neighbor (M7.2).
//! - `tune_2d_by_walk` builds and holds every cell, classifies the corpus once and carries the
//!   counts across the edges that cells share (M7.1). It is kept as a reference.
//! - `tune_2d_by_evaluation` is the counting of M5, kept as a reference: it evaluates every
//!   record at the witness of every cell.
//!
//! For every cell of every case the test recomputes, at the cell's witness and for every record,
//! the class of the regimes of the record's own atlas that contain the witness (the *regime
//! class*) and the class `eval_point` gives there. It then requires:
//!
//! - `tune_2d` reports the tuple of the regime classes, and the counting of M5 the tuple of the
//!   point evaluations.
//! - A record whose point evaluation differs from its regime class has the witness on a locus of
//!   finding R13: some comparison ties at the witness and not at both of two nearby points. Such a
//!   record at a witness in general position is a failure. When the test cannot decide which it
//!   is within `i128`, the record is counted as undecided. None may be undecided on the fixture
//!   corpus or on the pinned seeds, and at most one in ten on a generated range of 200 cases or
//!   more. So every difference between the counts of `tune_2d` and of M5 that the test can decide
//!   is explained by a witness on a locus.
//! - When no cell of a case differs, the reports of `tune_2d` and of M5 are equal in every field
//!   but the counters.
//! - The reports of `tune_2d` and of the walk are equal in every field but the counters, and the
//!   two count the same cells, shared edges, owner entries applied and records read. A case in
//!   which the walk alone leaves `i128` is counted and not compared: none is allowed on the
//!   fixture corpus or among the dense arrangements, and at most one in twenty on a generated
//!   range of 200 cases or more.
//! - `tune_2d` lists its cells when there are at most `MAX_LISTED_TUNE_CELLS_2D`. With more it
//!   lists none and chooses the same optimum, plateau and frontier as with every cell listed.
//! - The sweep line never crosses more cells at once than there are lines, plus one, and the
//!   sweep never has more points queued than three times the lines, plus twelve.
//! - A record's regime class differs between two cells that share an edge exactly as often as
//!   `tune_2d` says an owner entry was applied (Lemma 2 of the design), with the shared edges
//!   found here by the test and not taken from the engine.
//! - In every record's atlas, the left regime of an adjacency lies to the left of its edge and the
//!   right regime to its right. Both constructions read the side of a class change from that
//!   direction.
//! - The counters: `tune_2d` and the walk read every labeled record once and call the point
//!   evaluator not at all; the counting of M5 calls it once for every record at every cell.
//!
//! The cases are the labeled fixture corpus on every pair of bounded parameters of the two graphs
//! it was written for; the generated corpora of `differential_tune2d.rs` with its pinned seeds;
//! and generated arrangements of up to 128 lines, a share of them through common points and
//! through corners of the box, of which the largest has more cells than a report lists and is
//! not put through the counting of M5. `GRAPHULA_CHECK_SEED` and `GRAPHULA_CHECK_CASES` work as
//! in `differential_1d.rs`; the dense arrangements read the seed only.
//!
//! A fourth test is for M7.4. On arrangements made so that cell areas are hard to sum, with every
//! cell optimal, `tune_2d` must report a plateau of exactly the whole box. Where the balanced
//! `i128` sum of M5 overflows on the same areas, the walk and the counting of M5 must fail with
//! an overflow. The test counts the cases in which the sum of `tune_2d` itself went on in wide
//! integers and requires a minimum of them.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use graphula_core::{
    discretize_2d, eval_point, parse_labeled_jsonl, tune_2d, tune_2d_by_evaluation,
    tune_2d_by_walk, tune_2d_listing, Atlas2D, CoreError, ExpectedValue, LabeledRecord, Point2D,
    Polygon, StateInput, TuneCell2D, TuneConstraints, TuneCounters2D, TuneObjective, TuneReport2D,
    DEFAULT_MAX_CELLS_2D, MAX_LISTED_TUNE_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Rational, RationalError};

use support::common::{dump_graph, env_u64, fail, guarded, ties_that_do_not_persist, Failure};
use support::confusion::{class_of, Class, Tuple};
use support::generator::{
    generate_fine_arrangement, generate_line_arrangement, generate_tune_2d, TUNE_2D_CASES,
    TUNE_2D_FIRST_SEED, TUNE_2D_R13_SEEDS,
};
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
    /// The cell budget every path is given.
    max_cells: usize,
    /// Whether to run the counting of M5 and recompute every cell with `eval_point`. That is one
    /// point evaluation for every record at every cell, twice over, so the largest case leaves
    /// it out and compares the sweep with the walk and with regime classes only.
    with_reference: bool,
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
    /// Cases one path refused on `i128` overflow while `tune_2d` or the reference path returned a
    /// report.
    sweep_alone_overflowed: usize,
    reference_alone_overflowed: usize,
    walk_alone_overflowed: usize,
    /// Cases in which the report of the sweep was compared with the report of the walk.
    sweep_and_walk_compared: usize,
    /// Cases with more cells than a report lists.
    cases_not_listed: usize,
    /// The most cells the sweep line crossed at once in any case, and the most queued points.
    peak_active_cells: usize,
    peak_queued_events: usize,
    /// Cases with a point inside the box where three or more lines meet, and cases with a line
    /// through a corner of the box.
    cases_with_many_lines_through_a_point: usize,
    cases_with_a_line_through_a_corner: usize,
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
    /// Dual edges beyond a spanning tree of the cells: each closes a cycle around which the
    /// changes must cancel.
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
        case.max_cells,
    )
}

/// `tune_2d` with every cell listed, however many there are.
fn run_listing_all(case: &Case) -> Result<TuneReport2D, CoreError> {
    tune_2d_listing(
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
        case.max_cells,
        usize::MAX,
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

/// What the cells alone say about the arrangement.
struct Arrangement {
    /// Pairs of cells that have an edge with the same two ends.
    shared: Vec<(usize, usize)>,
    /// Whether six or more cells meet at a point inside the box, as they do where three or more
    /// lines cross.
    many_lines_through_a_point: bool,
    /// Whether two or more cells meet at a corner of the box, as they do where a line passes
    /// through it.
    line_through_a_corner: bool,
}

/// The shared edges of the cells, found from the cells alone. Also checks Euler's formula for the
/// subdivision of the box.
fn shared_edges(case: &Case, report: &TuneReport2D) -> Result<Arrangement, Failure> {
    let mut by_ends: BTreeMap<(Point2D, Point2D), Vec<usize>> = BTreeMap::new();
    let mut vertices: BTreeMap<Point2D, usize> = BTreeMap::new();
    for cell in &report.cells {
        let v = &cell.polygon.vertices;
        for k in 0..v.len() {
            let (p, q) = (v[k], v[(k + 1) % v.len()]);
            *vertices.entry(p).or_default() += 1;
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
    let on_side =
        |p: &Point2D| p.x == case.x_lo || p.x == case.x_hi || p.y == case.y_lo || p.y == case.y_hi;
    let at_corner = |p: &Point2D| {
        (p.x == case.x_lo || p.x == case.x_hi) && (p.y == case.y_lo || p.y == case.y_hi)
    };
    Ok(Arrangement {
        shared,
        many_lines_through_a_point: vertices.iter().any(|(p, cells)| !on_side(p) && *cells >= 6),
        line_through_a_corner: vertices
            .iter()
            .any(|(p, cells)| at_corner(p) && *cells >= 2),
    })
}

/// `swept` is the report of the sweep with every cell listed. The walk of M7.1 builds and holds
/// every cell and must return the same report, with the same counts of work where both count.
/// The sweep's own counters must stay within the bounds the design gives.
fn compare_with_walk(case: &Case, swept: &TuneReport2D, stats: &mut Stats) -> Result<(), Failure> {
    let lines = swept.separating_lines_count;
    let c = swept.counters;
    if c.peak_active_cells > lines + 1 || c.peak_queued_events > 3 * (lines + 4) {
        return fail(
            "counters",
            format!(
                "with {} lines the sweep line crossed {} cells at once and queued {} points",
                lines, c.peak_active_cells, c.peak_queued_events
            ),
        );
    }
    stats.peak_active_cells = stats.peak_active_cells.max(c.peak_active_cells);
    stats.peak_queued_events = stats.peak_queued_events.max(c.peak_queued_events);

    let walked = match run(case, tune_2d_by_walk) {
        Ok(w) => w,
        Err(CoreError::Rational(_)) => {
            stats.walk_alone_overflowed += 1;
            return Ok(());
        }
        Err(e) => return fail("paths", format!("the walk alone failed: {}", e)),
    };
    let w = walked.counters;
    if without_counters(swept) != without_counters(&walked) {
        return fail(
            "sweep",
            "the sweep and the walk return different reports".to_string(),
        );
    }
    if (
        c.cells,
        c.dual_edges,
        c.owner_updates,
        c.record_classifications,
    ) != (
        w.cells,
        w.dual_edges,
        w.owner_updates,
        w.record_classifications,
    ) || w.peak_active_cells != 0
        || w.peak_queued_events != 0
        || w.wide_sums != 0
    {
        return fail(
            "counters",
            format!("the sweep counted {:?}, the walk {:?}", c, w),
        );
    }
    stats.sweep_and_walk_compared += 1;
    Ok(())
}

/// A chosen cell with its index left out. When the cells are not listed, an index is a place in
/// the order of the sweep and says nothing about the cell.
fn without_index(cell: &TuneCell2D) -> TuneCell2D {
    TuneCell2D {
        index: 0,
        ..cell.clone()
    }
}

/// `tune_2d` itself lists at most `MAX_LISTED_TUNE_CELLS_2D` cells. With that many cells or
/// fewer its report is the report with every cell listed. With more it lists none, and chooses
/// the same optimum, plateau and frontier.
fn compare_with_default_listing(
    case: &Case,
    swept: &TuneReport2D,
    stats: &mut Stats,
) -> Result<(), Failure> {
    let default = match run(case, tune_2d) {
        Ok(d) => d,
        Err(e) => return fail("listing", format!("tune_2d failed: {}", e)),
    };
    if swept.cells_count <= MAX_LISTED_TUNE_CELLS_2D {
        if default != *swept {
            return fail(
                "listing",
                "tune_2d differs from the sweep with every cell listed".to_string(),
            );
        }
        return Ok(());
    }
    stats.cases_not_listed += 1;
    let chosen = |r: &TuneReport2D| {
        (
            r.best.as_ref().map(without_index),
            r.pareto_frontier
                .iter()
                .map(without_index)
                .collect::<Vec<_>>(),
            r.optimal_area_fraction.clone(),
            r.optimal_cells_count,
            r.cells_count,
            r.counters,
        )
    };
    if default.cells_listed || !default.cells.is_empty() || chosen(&default) != chosen(swept) {
        return fail(
            "listing",
            format!(
                "with {} cells, tune_2d lists {} and does not choose as the sweep with every cell listed does",
                swept.cells_count,
                default.cells.len()
            ),
        );
    }
    Ok(())
}

/// What a case came to: the number of cells whose tuples differ between the two paths, or `None`
/// when the two paths were not both there to compare.
fn check_case(case: &Case, stats: &mut Stats) -> Result<Option<usize>, Failure> {
    stats.cases += 1;
    let swept = run_listing_all(case);
    let reference = if case.with_reference {
        run(case, tune_2d_by_evaluation).map(Some)
    } else {
        Ok(None)
    };
    let (swept, reference) = match (swept, reference) {
        (Ok(w), Ok(r)) => (w, r),
        (Ok(w), Err(CoreError::Rational(_))) => {
            stats.reference_alone_overflowed += 1;
            (w, None)
        }
        (Err(CoreError::Rational(_)), Ok(Some(_))) => {
            stats.sweep_alone_overflowed += 1;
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
    compare_with_walk(case, &swept, stats)?;
    compare_with_default_listing(case, &swept, stats)?;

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
            case.max_cells,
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
    let n_cells = swept.cells.len();
    let c = swept.counters;
    if c.record_classifications != swept.evaluated_records
        || c.point_evaluations != 0
        || c.cells != n_cells
        || swept.cells_count != n_cells
        || !swept.cells_listed
        || swept.evaluated_records != labeled.len()
    {
        return fail(
            "counters",
            format!(
                "tune_2d: {:?} with {} cells and {} evaluated records of {} labeled",
                c,
                n_cells,
                swept.evaluated_records,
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
            || rc.wide_sums != 0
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
            && swept.cells.iter().zip(&r.cells).all(|(a, b)| {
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
    for cell in &swept.cells {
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

        let counted = Tuple::of_cell(cell);
        if counted != by_regime {
            return fail(
                "counts",
                format!(
                    "cell {} with witness ({}, {})\n  tune_2d: {:?}\n  regime classes: {:?}",
                    cell.index, cell.witness.x, cell.witness.y, counted, by_regime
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
            if evaluated != counted {
                differing += 1;
            }
        }
    }
    stats.cells_differing += differing;

    // Lemma 2, counted: across every shared edge, as many records change regime class as tune_2d
    // applied owner entries.
    let arrangement = shared_edges(case, &swept)?;
    stats.cases_with_many_lines_through_a_point += arrangement.many_lines_through_a_point as usize;
    stats.cases_with_a_line_through_a_corner += arrangement.line_through_a_corner as usize;
    let shared = arrangement.shared;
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
    if differing == 0 && without_counters(&swept) != without_counters(&reference) {
        return fail(
            "paths",
            "no cell differs and the two reports are not equal".to_string(),
        );
    }
    Ok(Some(differing))
}

#[test]
fn tune_2d_agrees_with_both_references_on_the_fixture_corpus() {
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
                        max_cells: DEFAULT_MAX_CELLS_2D,
                        with_reference: true,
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
        stats.sweep_alone_overflowed + stats.reference_alone_overflowed,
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
    assert_eq!(
        (stats.sweep_and_walk_compared, stats.walk_alone_overflowed),
        (stats.compared, 0),
        "a fixture case was not compared with the walk"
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
fn tune_2d_agrees_with_both_references_on_generated_corpora() {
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
            max_cells: DEFAULT_MAX_CELLS_2D,
            with_reference: true,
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
    let one_sided = stats.sweep_alone_overflowed + stats.reference_alone_overflowed;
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
            "the counting was not exercised: {} edges checked, {} owner entries applied, {} adjacencies checked",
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
        let counted = stats.compared + stats.reference_alone_overflowed;
        assert!(
            20 * stats.walk_alone_overflowed <= runs,
            "the walk alone overflowed in {} of {} cases",
            stats.walk_alone_overflowed,
            runs
        );
        assert!(
            20 * (counted - stats.owner_counts_checked) <= counted,
            "the owner entries applied were compared in {} of {} cases",
            stats.owner_counts_checked,
            counted
        );
    }
}

/// Line counts of the dense arrangements, and how many cases of each. The last case is there to
/// have more cells than a report lists, which the test asserts it does; it is compared with the
/// walk and with regime classes, and not with the counting of M5.
const DENSE_CASES: [(usize, u64); 6] = [(6, 12), (12, 12), (24, 8), (40, 4), (64, 2), (128, 1)];
/// The line count from which a dense case leaves out the counting of M5.
const DENSE_WITHOUT_REFERENCE: usize = 100;
/// The cell budget of the dense cases. 128 lines make at most 8257 cells.
const DENSE_MAX_CELLS: usize = 16384;

#[test]
fn tune_2d_agrees_with_both_references_on_dense_arrangements() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let mut stats = Stats::default();
    let mut seed = first;
    for (lines, cases) in DENSE_CASES {
        for _ in 0..cases {
            seed = seed.wrapping_add(1);
            let generated = guarded(seed, &|| "(not generated)".to_string(), || {
                generate_line_arrangement(seed, lines)
            });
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
                max_cells: DENSE_MAX_CELLS,
                with_reference: lines < DENSE_WITHOUT_REFERENCE,
            };
            let lines_drawn: Vec<String> = generated
                .records
                .iter()
                .map(|r| {
                    let get = |name: &str| r.state.params[name].expect("set by the generator");
                    format!("{}*x + {}*y = {}", get("u"), get("v"), get("t"))
                })
                .collect();
            let dump = || format!("lines: {}", lines_drawn.join("; "));
            if let Err(f) = guarded(seed, &dump, || check_case(&case, &mut stats)) {
                panic!(
                    "{} failed for seed {} with {} lines\n{}\n{}",
                    f.property,
                    seed,
                    lines,
                    f.detail,
                    dump()
                );
            }
        }
    }
    report("dense arrangements", &stats);
    println!(
        "tune2d_paths: dense arrangements: {} cases with three or more lines through a point, {} with a line through a corner, {} with more cells than a report lists; at most {} cells crossed at once and {} points queued",
        stats.cases_with_many_lines_through_a_point,
        stats.cases_with_a_line_through_a_corner,
        stats.cases_not_listed,
        stats.peak_active_cells,
        stats.peak_queued_events
    );

    let runs: usize = DENSE_CASES.iter().map(|(_, n)| *n as usize).sum();
    let with_reference: usize = DENSE_CASES
        .iter()
        .filter(|(lines, _)| *lines < DENSE_WITHOUT_REFERENCE)
        .map(|(_, n)| *n as usize)
        .sum();
    assert_eq!(stats.cases, runs, "every case is counted");
    assert_eq!(
        (stats.compared, stats.sweep_and_walk_compared),
        (with_reference, runs),
        "every dense case is compared with the walk, and all but the largest with the reference path"
    );
    assert_eq!(
        (
            stats.cells_skipped,
            stats.cells_differing,
            stats.records_on_locus
        ),
        (0, 0, 0),
        "a witness of a dense case is on no line, so the counts of every path agree at every cell"
    );
    assert_eq!(
        stats.owner_counts_checked, runs,
        "the owner entries applied were compared in every dense case"
    );
    assert!(
        stats.cases_with_many_lines_through_a_point >= 4
            && stats.cases_with_a_line_through_a_corner >= 4
            && stats.cases_not_listed >= 1,
        "the dense cases do not exercise what they are for: {} with many lines through a point, {} with a line through a corner, {} not listed",
        stats.cases_with_many_lines_through_a_point,
        stats.cases_with_a_line_through_a_corner,
        stats.cases_not_listed
    );
    assert!(
        stats.cells >= 100 * runs && 2 * stats.edges_checked > stats.cells,
        "the dense cases are not dense: {} cells and {} cycles over {} cases",
        stats.cells,
        stats.edges_checked,
        runs
    );
}

fn report(what: &str, s: &Stats) {
    println!(
        "tune2d_paths: {}: {} cases: {} compared, {} refused alike, {} where tune_2d alone overflowed, {} where the reference path alone overflowed, {} where the walk alone overflowed, {} compared with the walk; {} cells, {} skipped, {} differing; {} record evaluations off their regime class, {} undecided; {} dual edges, {} checked for conservation, {} owner entries applied and compared in {} cases; {} atlas adjacencies with their direction checked; {} record classifications by tune_2d against {} point evaluations by the reference path",
        what,
        s.cases,
        s.compared,
        s.refused_alike,
        s.sweep_alone_overflowed,
        s.reference_alone_overflowed,
        s.walk_alone_overflowed,
        s.sweep_and_walk_compared,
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

/// Line counts of the cases whose cell areas are made hard to sum, and how many cases of each.
/// With 14 lines most plateaus still sum in `i128`; with 22 most do not.
const FINE_CASES: [(usize, u64); 2] = [(14, 20), (22, 20)];

/// `base^exp mod m`.
fn pow_mod(mut base: u128, mut exp: u128, m: u128) -> u128 {
    let mut result = 1u128;
    base %= m;
    while exp > 0 {
        if exp & 1 == 1 {
            result = result * base % m;
        }
        base = base * base % m;
        exp >>= 1;
    }
    result
}

/// The residue of a rational modulo the prime `m`, or `None` when `m` divides its denominator.
fn residue(r: Rational, m: u128) -> Option<u128> {
    let den = r.den().unsigned_abs() % m;
    if den == 0 {
        return None;
    }
    let num = r.num().unsigned_abs() % m;
    let value = num * pow_mod(den, m - 2, m) % m;
    Some(if r.num() < 0 { (m - value) % m } else { value })
}

/// Whether the areas sum to `total` modulo each of five primes below 2^61, computed without any
/// big integer. `None` when a prime divides a denominator.
fn sums_to_modulo_primes(areas: &[Rational], total: Rational) -> Option<bool> {
    // The five largest primes below 2^61. Products of two residues stay inside u128.
    const PRIMES: [u128; 5] = [
        2_305_843_009_213_693_951,
        2_305_843_009_213_693_921,
        2_305_843_009_213_693_907,
        2_305_843_009_213_693_723,
        2_305_843_009_213_693_693,
    ];
    for m in PRIMES {
        let mut sum = 0u128;
        for area in areas {
            sum = (sum + residue(*area, m)?) % m;
        }
        if sum != residue(total, m)? {
            return Some(false);
        }
    }
    Some(true)
}

/// The sum M5 takes: the two halves of the list, each summed the same way, then added.
fn balanced_sum(areas: &[Rational]) -> Option<Rational> {
    match areas.len() {
        0 => Some(Rational::ZERO),
        1 => Some(areas[0]),
        n => balanced_sum(&areas[..n / 2])?
            .checked_add(balanced_sum(&areas[n / 2..])?)
            .ok(),
    }
}

#[test]
fn tune_2d_sums_a_plateau_where_the_sum_of_m5_overflows() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let (mut overflowed, mut summed_by_all, mut residues_checked) = (0usize, 0usize, 0usize);
    let (mut went_wide, mut cases) = (0usize, 0usize);
    let seeds = FINE_CASES
        .iter()
        .flat_map(|(lines, n)| (0..*n).map(move |i| (*lines, i)));
    for (lines, i) in seeds {
        cases += 1;
        let seed = first.wrapping_add(i);
        let generated = generate_fine_arrangement(seed, lines);
        // What a failure names: each seed is drawn once for every line count.
        let seed = format!("{} with {} lines", seed, lines);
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
            max_cells: DENSE_MAX_CELLS,
            with_reference: true,
        };
        let swept = match run_listing_all(&case) {
            Ok(s) => s,
            Err(e) => panic!("seed {}: tune_2d failed: {}", seed, e),
        };

        // Costs are zero, so every cell is optimal: the plateau is every cell and its area is
        // the area of the box.
        assert_eq!(
            (swept.optimal_cells_count, swept.cells_listed),
            (swept.cells_count, true),
            "seed {}: not every cell is on the plateau",
            seed
        );
        assert_eq!(
            swept.optimal_area_fraction,
            Rational::ONE,
            "seed {}: the plateau of every cell is not the whole box",
            seed
        );
        // Whether the sum of tune_2d itself failed in i128 and went on in wide integers.
        went_wide += swept.counters.wide_sums;
        // The same total without a big integer: the areas sum to the area of the box modulo
        // each of five primes.
        let areas: Vec<Rational> = swept.cells.iter().map(|c| c.area).collect();
        match sums_to_modulo_primes(&areas, swept.total_area) {
            Some(true) => residues_checked += 1,
            Some(false) => panic!("seed {}: the cell areas do not sum to the box", seed),
            None => {}
        }

        // The walk and the counting of M5 sum the plateau in a balanced order within i128.
        let in_m5_order = balanced_sum(&areas);
        for (name, report) in [
            ("the walk", run(&case, tune_2d_by_walk)),
            ("the counting of M5", run(&case, tune_2d_by_evaluation)),
        ] {
            match (report, in_m5_order) {
                (Ok(r), Some(sum)) => {
                    assert_eq!(sum, swept.total_area, "seed {}", seed);
                    assert_eq!(
                        without_counters(&r).optimal_area_fraction,
                        swept.optimal_area_fraction,
                        "seed {}: {} gives another plateau",
                        seed,
                        name
                    );
                }
                (Err(CoreError::Rational(RationalError::Overflow)), None) => {}
                (Ok(_), None) => panic!(
                    "seed {}: {} returned a report although its sum of the plateau overflows",
                    seed, name
                ),
                (Err(e), _) => panic!("seed {}: {} failed: {}", seed, name, e),
            }
        }
        if in_m5_order.is_none() {
            overflowed += 1;
        } else {
            summed_by_all += 1;
        }
    }
    println!(
        "tune2d_paths: fine arrangements: {} cases: in {} the balanced sum of M5 leaves i128 and tune_2d returns the whole box, in {} every path sums the plateau; in {} the sum of tune_2d itself went on in wide integers; the areas sum to the box modulo five primes in {}",
        cases, overflowed, summed_by_all, went_wide, residues_checked
    );
    assert_eq!(overflowed + summed_by_all, cases);
    assert!(
        overflowed >= 10 && summed_by_all >= 5 && went_wide >= 10,
        "the cases do not show what they are for: {} overflow in the sum of M5, {} do not, {} went wide in tune_2d",
        overflowed,
        summed_by_all,
        went_wide
    );
    assert!(
        2 * residues_checked >= cases,
        "the areas were checked modulo primes in {} of {} cases",
        residues_checked,
        cases
    );
}
