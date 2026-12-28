//! The three ways `graphula-core` can tune two parameters, compared: slices M7.1 to M7.4 of
//! `docs/design/m7-arrangement-dual-graph-tuning.md`.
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
//! - When no point evaluation of a case is off its regime class, the reports of `tune_2d` and of
//!   M5 are equal in every field but the counters, regions included. Each path finds the regions
//!   in its own way: the sweep with a tracker that follows it, the walk from owner entries on its
//!   dual graph, and M5 from its point evaluations.
//! - The regions `tune_2d` reports hold against classes this test recomputes and shared edges it
//!   finds from the vertices of the cells; `check_regions` lists what is required.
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

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use graphula_core::{
    compare_objective_2d, discretize_2d, eval_point, parse_labeled_jsonl, tune_2d,
    tune_2d_by_evaluation, tune_2d_by_walk, tune_2d_listing, Atlas2D, CoreError, ExpectedValue,
    LabeledRecord, Point2D, Polygon, StateInput, TuneCell2D, TuneConstraints, TuneCounters2D,
    TuneObjective, TuneRegion2D, TuneReport2D, DEFAULT_MAX_CELLS_2D, MAX_LISTED_TUNE_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Rational, RationalError, WideSum};

use support::common::{dump_graph, env_u64, fail, guarded, ties_that_do_not_persist, Failure};
use support::confusion::{class_of, Class, Tuple};
use support::generator::{
    generate_fine_arrangement, generate_line_arrangement, generate_tune_2d,
    generate_wedge_arrangement, TUNE_2D_CASES, TUNE_2D_FIRST_SEED, TUNE_2D_R13_SEEDS,
};
use support::geometry::{cross, nearby, on_boundary, strictly_inside};
use support::reference::{RefError, Reference};

/// The first seed and the case count of `differential_tune2d.rs`, so that both tests read the
/// same generated corpora.
const DEFAULT_FIRST_SEED: u64 = TUNE_2D_FIRST_SEED;
const DEFAULT_CASES: u64 = TUNE_2D_CASES;

/// Seeds on which the counting of M5 failed while its regions followed regime classes: a witness
/// on a locus lay in a cell that shares a region with another cell, so two cells of one region
/// had different counts. Its regions now follow its own point evaluations, and it must answer
/// on these. What is asserted is that it answers and that every differing cell is explained.
const REGION_ON_LOCUS_SEEDS: [u64; 2] = [0x6772_6170_6875_5045, 0x6772_6170_6875_89A8];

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
    /// Regions checked by brute force, and the cases they came from.
    regions: usize,
    cases_with_regions_checked: usize,
    /// Cases with a region of more than one cell, and the most cells in one region.
    cases_with_a_region_of_several_cells: usize,
    most_cells_in_a_region: usize,
    /// Shared edges on which no record changes class, and the others.
    phantom_edges: usize,
    real_edges: usize,
    /// Pairs of neighboring regions whose listed boundary was compared with the classes.
    boundaries_checked: usize,
    /// The most sets of joined cells the sweep held open at once in any case.
    peak_open_regions: usize,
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
        || w.peak_open_regions != 0
        || (w.regions, w.phantom_edges) != (c.regions, c.phantom_edges)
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
    // What a report chooses, whether or not it lists its cells: the best cell and the cells of
    // the frontier without their indices, and the best region by its area, the number of its
    // cells and its largest cell.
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
            r.regions_count,
            r.optimal_regions_count,
            r.best_region.as_ref().map(|region| {
                (
                    region.area.clone(),
                    region.area_fraction.clone(),
                    region.pieces,
                    without_index(&region.largest_cell),
                )
            }),
        )
    };
    let listed_nothing = default.regions.is_empty()
        && default
            .best_region
            .as_ref()
            .is_none_or(|r| r.cells.is_empty() && r.boundaries.is_empty());
    if default.cells_listed
        || !default.cells.is_empty()
        || !listed_nothing
        || chosen(&default) != chosen(swept)
    {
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

fn class_name(class: Class) -> &'static str {
    match class {
        Class::Positive => "positive",
        Class::Negative => "negative",
        Class::Unresolved => "unresolved",
        Class::OutsideScope => "outside_scope",
    }
}

/// The order in which `tune_2d` prefers regions, restated: the better objective value, the
/// greater area, fewer false positives, more true positives, the lesser witness.
fn compare_regions(a: &TuneRegion2D, b: &TuneRegion2D, objective: TuneObjective) -> Ordering {
    let (ca, cb) = (&a.largest_cell, &b.largest_cell);
    compare_objective_2d(ca, cb, objective)
        .then_with(|| b.margin.cmp(&a.margin))
        .then_with(|| b.area.cmp(&a.area))
        .then_with(|| ca.fp.cmp(&cb.fp))
        .then_with(|| cb.tp.cmp(&ca.tp))
        .then_with(|| ca.witness.cmp(&cb.witness))
        .then_with(|| a.witness.cmp(&b.witness))
}

/// The regions of a report against the classes the test recomputed: M7.3 of the design.
///
/// `classes[i]` holds the regime class of every labeled record at the witness of cell `i`, or
/// nothing when the test could not recompute it. `shared` are the pairs of cells that share an
/// edge, found by the test from the vertices of the cells. Neither comes from the engine.
///
/// - Every cell is in exactly one region, and a region has as many cells as it says.
/// - Every record has one class at the witnesses of all the cells of a region.
/// - Two cells that share an edge are in one region exactly when no record's class differs
///   between them. So no region can be made larger, and no two neighboring regions agree on
///   every record.
/// - Two regions list each other as neighbors exactly when two of their cells share an edge,
///   and the boundary names the records whose class differs, with the class on each side.
/// - A region's area is the exact sum of the areas of its cells, and the areas of all the cells
///   sum to the area of the box.
/// - Its largest cell is the cell of greatest area, the least witness among equals, and the
///   counts of all its cells are equal.
/// - The best region, the number of regions that share its objective value and the cells of the
///   frontier are the ones the order above gives.
fn check_regions(
    case: &Case,
    report: &TuneReport2D,
    classes: &[Option<Vec<Class>>],
    shared: &[(usize, usize)],
    ids: &[&str],
    stats: &mut Stats,
) -> Result<(), Failure> {
    let regions = &report.regions;
    let n_cells = report.cells.len();
    let c = report.counters;
    if report.regions_count != regions.len() || c.regions != regions.len() {
        return fail(
            "regions",
            format!(
                "{} regions listed, {} reported, {} counted",
                regions.len(),
                report.regions_count,
                c.regions
            ),
        );
    }
    if c.peak_open_regions > c.peak_active_cells || (n_cells > 0 && c.peak_open_regions == 0) {
        return fail(
            "regions",
            format!(
                "the sweep held {} sets of joined cells open while its line crossed at most {} cells",
                c.peak_open_regions, c.peak_active_cells
            ),
        );
    }
    stats.peak_open_regions = stats.peak_open_regions.max(c.peak_open_regions);

    // A partition of the cells.
    let mut region_of: Vec<Option<usize>> = vec![None; n_cells];
    for (index, region) in regions.iter().enumerate() {
        if region.index != index || region.pieces != region.cells.len() || region.cells.is_empty() {
            return fail(
                "regions",
                format!(
                    "region {} is listed at {} with {} pieces and {} cells",
                    region.index,
                    index,
                    region.pieces,
                    region.cells.len()
                ),
            );
        }
        if index > 0 && regions[index - 1].largest_cell.witness >= region.largest_cell.witness {
            return fail(
                "regions",
                "the regions are not in order of witness".to_string(),
            );
        }
        for &cell in &region.cells {
            if cell >= n_cells || region_of[cell].replace(index).is_some() {
                return fail(
                    "regions",
                    format!("cell {} is in two regions or is not a cell", cell),
                );
            }
        }
    }
    if region_of.iter().any(|r| r.is_none()) {
        return fail("regions", "a cell is in no region".to_string());
    }
    let region_of: Vec<usize> = region_of.into_iter().flatten().collect();

    // Areas, the largest cell, and one tuple for the whole region.
    let mut whole = WideSum::new();
    for cell in &report.cells {
        whole.add_wide(&cell.area);
    }
    if whole.total() != report.total_area {
        return fail(
            "regions",
            "the areas of the cells do not sum to the box".to_string(),
        );
    }
    for region in regions {
        let mut area = WideSum::new();
        let mut largest = &report.cells[region.cells[0]];
        for &i in &region.cells {
            let cell = &report.cells[i];
            area.add_wide(&cell.area);
            if cell.area > largest.area
                || (cell.area == largest.area && cell.witness < largest.witness)
            {
                largest = cell;
            }
            if Tuple::of_cell(cell) != Tuple::of_cell(&region.largest_cell) {
                return fail(
                    "regions",
                    format!("region {} holds cells of different counts", region.index),
                );
            }
        }
        if area.total() != region.area || *largest != region.largest_cell {
            return fail(
                "regions",
                format!(
                    "region {}: its area or its largest cell is not that of its cells",
                    region.index
                ),
            );
        }
        stats.most_cells_in_a_region = stats.most_cells_in_a_region.max(region.cells.len());
    }
    if regions.iter().any(|r| r.cells.len() > 1) {
        stats.cases_with_a_region_of_several_cells += 1;
    }

    // One class for every record throughout a region.
    let mut every_cell_recomputed = true;
    for region in regions {
        let mut first: Option<&Vec<Class>> = None;
        for &i in &region.cells {
            match (&classes[i], first) {
                (None, _) => every_cell_recomputed = false,
                (Some(here), None) => first = Some(here),
                (Some(here), Some(held)) => {
                    if here != held {
                        return fail(
                            "regions",
                            format!("a record has two classes inside region {}", region.index),
                        );
                    }
                }
            }
        }
    }

    // Across every shared edge: one region exactly when no record changes class.
    let mut neighbors: BTreeSet<(usize, usize)> = BTreeSet::new();
    let (mut phantom, mut real) = (0usize, 0usize);
    for &(a, b) in shared {
        let (ra, rb) = (region_of[a], region_of[b]);
        if ra == rb {
            phantom += 1;
        } else {
            real += 1;
            neighbors.insert((ra, rb));
            neighbors.insert((rb, ra));
        }
        let (Some(ca), Some(cb)) = (&classes[a], &classes[b]) else {
            continue;
        };
        if (ca == cb) != (ra == rb) {
            return fail(
                "regions",
                format!(
                    "cells {} and {} share an edge, are in regions {} and {}, and their classes are {}",
                    a,
                    b,
                    ra,
                    rb,
                    if ca == cb { "equal" } else { "different" }
                ),
            );
        }
    }
    if c.phantom_edges != phantom || phantom + real != c.dual_edges {
        return fail(
            "regions",
            format!(
                "tune_2d counts {} phantom edges of {}; the cells share {} edges inside one region and {} between two",
                c.phantom_edges, c.dual_edges, phantom, real
            ),
        );
    }
    stats.phantom_edges += phantom;
    stats.real_edges += real;

    // The boundaries listed are the pairs of regions that share an edge, with the records that
    // differ and the class of each on either side.
    let mut listed: BTreeSet<(usize, usize)> = BTreeSet::new();
    for region in regions {
        let mut last: Option<usize> = None;
        for boundary in &region.boundaries {
            if last.is_some_and(|n| n >= boundary.neighbor)
                || !listed.insert((region.index, boundary.neighbor))
            {
                return fail(
                    "regions",
                    format!(
                        "region {} lists its neighbors out of order or twice",
                        region.index
                    ),
                );
            }
            last = Some(boundary.neighbor);
            let other = &regions[boundary.neighbor];
            let (Some(here), Some(there)) = (&classes[region.cells[0]], &classes[other.cells[0]])
            else {
                continue;
            };
            let expected: Vec<(&str, &str, &str)> = (0..ids.len())
                .filter(|r| here[*r] != there[*r])
                .map(|r| (ids[r], class_name(here[r]), class_name(there[r])))
                .collect();
            let got: Vec<(&str, &str, &str)> = boundary
                .changes
                .iter()
                .map(|ch| (ch.id.as_str(), ch.from, ch.to))
                .collect();
            let expected_prefix = match report.max_border_records {
                Some(cap) => &expected[..expected.len().min(cap)],
                None => &expected[..],
            };
            if boundary.changes_count != expected.len() || got != expected_prefix || got.is_empty()
            {
                return fail(
                    "regions",
                    format!(
                        "the boundary of region {} with region {} lists {} of {} ({:?}); the classes differ in {} ({:?})",
                        region.index,
                        boundary.neighbor,
                        got.len(),
                        boundary.changes_count,
                        got,
                        expected.len(),
                        expected_prefix
                    ),
                );
            }
            stats.boundaries_checked += 1;
        }
    }
    if listed != neighbors {
        return fail(
            "regions",
            "the neighbors listed are not the regions that share an edge".to_string(),
        );
    }

    // The selection.
    let objective = case.objective;
    let best = regions
        .iter()
        .filter(|r| r.feasible)
        .min_by(|a, b| compare_regions(a, b, objective));
    if best != report.best_region.as_ref() || best.map(|r| &r.largest_cell) != report.best.as_ref()
    {
        return fail(
            "regions",
            "the best region is not the one the order of preference gives".to_string(),
        );
    }
    let sharing = match best {
        None => 0,
        Some(b) => regions
            .iter()
            .filter(|r| {
                r.feasible
                    && compare_objective_2d(&r.largest_cell, &b.largest_cell, objective)
                        == Ordering::Equal
            })
            .count(),
    };
    if sharing != report.optimal_regions_count {
        return fail(
            "regions",
            format!(
                "{} regions share the best objective value; tune_2d says {}",
                sharing, report.optimal_regions_count
            ),
        );
    }
    // The frontier: at every point no other dominates, the largest cell of the largest region.
    let mut at_point: BTreeMap<(Rational, Rational), &TuneRegion2D> = BTreeMap::new();
    for region in regions {
        let cell = &region.largest_cell;
        if let (Some(fpr), Some(recall)) = (cell.fpr, cell.recall) {
            let keep = match at_point.get(&(fpr, recall)) {
                None => true,
                Some(held) => {
                    region.area > held.area
                        || (region.area == held.area && cell.witness < held.largest_cell.witness)
                }
            };
            if keep {
                at_point.insert((fpr, recall), region);
            }
        }
    }
    let mut frontier: Vec<&TuneCell2D> = Vec::new();
    for ((fpr, recall), region) in &at_point {
        let dominated = at_point
            .keys()
            .any(|(f, r)| f <= fpr && r >= recall && (f < fpr || r > recall));
        if !dominated {
            frontier.push(&region.largest_cell);
        }
    }
    if frontier != report.pareto_frontier.iter().collect::<Vec<_>>() {
        return fail(
            "regions",
            "the frontier is not the largest cell of the largest region at each of its points"
                .to_string(),
        );
    }

    stats.regions += regions.len();
    if every_cell_recomputed {
        stats.cases_with_regions_checked += 1;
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
            || rc.peak_open_regions != 0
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
    // Records whose point evaluation at some witness of this case is not their regime class.
    let mut off_class = 0usize;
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
            off_class += 1;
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

    let ids: Vec<&str> = labeled.iter().map(|(rec, _, _)| rec.id.as_str()).collect();
    check_regions(case, &swept, &classes, &shared, &ids, stats)?;

    let Some(reference) = reference else {
        return Ok(None);
    };
    stats.compared += 1;
    stats.point_evaluations += reference.counters.point_evaluations;
    // The counting of M5 builds its regions from its own point evaluations. Where every one of
    // them is the regime class, its report must be that of the sweep. Where one is not, its
    // counts and its regions can both differ, and the witness was shown above to be on a locus.
    if off_class == 0 && without_counters(&swept) != without_counters(&reference) {
        return fail(
            "paths",
            "no point evaluation is off its regime class and the two reports are not equal"
                .to_string(),
        );
    }
    let rc = reference.counters;
    if off_class == 0 && (rc.regions, rc.phantom_edges) != (c.regions, c.phantom_edges) {
        return fail(
            "counters",
            format!(
                "no point evaluation is off its regime class: the sweep counted {} regions and {} phantom edges, the reference path {} and {}",
                c.regions, c.phantom_edges, rc.regions, rc.phantom_edges
            ),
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
    for seed in REGION_ON_LOCUS_SEEDS {
        let mut pinned = Stats::default();
        let differing = check_seed(seed, &mut pinned);
        assert!(
            matches!(differing, Some(n) if n > 0)
                && pinned.records_on_locus > 0
                && pinned.records_undecided == 0,
            "pinned seed {}: the reference path no longer counts a cell of a shared region from a witness on a locus",
            seed
        );
        println!(
            "tune2d_paths: pinned seed {}: {} of {} cells differ, each explained by a witness on a locus, and the reference path answers",
            seed,
            differing.unwrap_or(0),
            pinned.cells
        );
    }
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

/// Line counts and the number of cases at each, for arrangements whose lines separate two
/// classes along part of their length only. The largest has more cells than a report lists and,
/// like the largest dense case, leaves out the counting of M5.
const WEDGE_CASES: [(usize, u64); 5] = [(6, 12), (12, 12), (24, 8), (40, 4), (128, 1)];

#[test]
fn tune_2d_finds_the_regions_where_lines_separate_along_part_of_their_length() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let mut stats = Stats::default();
    let mut seed = first;
    for (lines, cases) in WEDGE_CASES {
        for _ in 0..cases {
            seed = seed.wrapping_add(1);
            let generated = guarded(seed, &|| "(not generated)".to_string(), || {
                generate_wedge_arrangement(seed, lines)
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
            let dump = || dump_graph("tune2d-wedges", seed, &generated.json);
            if let Err(f) = guarded(seed, &dump, || check_case(&case, &mut stats)) {
                panic!(
                    "{} failed for seed {} with {} lines\n{}\ngraph: {}",
                    f.property,
                    seed,
                    lines,
                    f.detail,
                    dump()
                );
            }
        }
    }
    report("wedge arrangements", &stats);

    let runs: usize = WEDGE_CASES.iter().map(|(_, n)| *n as usize).sum();
    let with_reference: usize = WEDGE_CASES
        .iter()
        .filter(|(lines, _)| *lines < DENSE_WITHOUT_REFERENCE)
        .map(|(_, n)| *n as usize)
        .sum();
    assert_eq!(stats.cases, runs, "every case is counted");
    assert_eq!(
        (stats.compared, stats.sweep_and_walk_compared),
        (with_reference, runs),
        "every wedge case is compared with the walk, and all but the largest with the reference path"
    );
    assert!(
        stats.cases_not_listed >= 1,
        "no wedge case has more cells than a report lists"
    );
    assert_eq!(
        (
            stats.cells_skipped,
            stats.cells_differing,
            stats.records_on_locus
        ),
        (0, 0, 0),
        "a witness of a wedge case is on no line, so the counts of every path agree at every cell"
    );
    assert_eq!(
        stats.cases_with_regions_checked, runs,
        "the regions of every wedge case were checked with every cell recomputed"
    );
    // The cases are for regions of several cells: three cases in four must have one, one shared
    // edge in five must separate nothing, and there must be four regions or fewer to five cells.
    assert!(
        4 * stats.cases_with_a_region_of_several_cells >= 3 * runs
            && 5 * stats.phantom_edges >= stats.dual_edges
            && 5 * stats.regions <= 4 * stats.cells
            && stats.most_cells_in_a_region >= 10,
        "the wedge cases do not exercise regions: {} of {} cases with a region of several cells, {} of {} shared edges inside a region, {} regions over {} cells, at most {} cells in one region",
        stats.cases_with_a_region_of_several_cells,
        runs,
        stats.phantom_edges,
        stats.dual_edges,
        stats.regions,
        stats.cells,
        stats.most_cells_in_a_region
    );
}

fn report(what: &str, s: &Stats) {
    println!(
        "tune2d_paths: {}: {} cases: {} compared, {} refused alike, {} where tune_2d alone overflowed, {} where the reference path alone overflowed, {} where the walk alone overflowed, {} compared with the walk; {} cells, {} skipped, {} differing; {} record evaluations off their regime class, {} undecided; {} dual edges, {} checked for conservation, {} owner entries applied and compared in {} cases; {} atlas adjacencies with their direction checked; {} record classifications by tune_2d against {} point evaluations by the reference path; {} regions checked against recomputed classes, in {} cases with every cell recomputed, {} cases with a region of several cells and at most {} cells in one region; {} shared edges inside a region and {} between two regions; {} boundaries compared with the classes; at most {} sets of joined cells held open at once",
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
        s.point_evaluations,
        s.regions,
        s.cases_with_regions_checked,
        s.cases_with_a_region_of_several_cells,
        s.most_cells_in_a_region,
        s.phantom_edges,
        s.real_edges,
        s.boundaries_checked,
        s.peak_open_regions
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
        let areas: Vec<Rational> = swept
            .cells
            .iter()
            .map(|c| c.area.to_rational().unwrap())
            .collect();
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

#[test]
fn tune_2d_handles_high_degree_cell_whose_centroid_and_area_exceed_i128() {
    // Purely synthetic 14-row corpus over a 3-signal affine blend:
    //   aux = (s_b + s_c) / 2
    //   risk = (w * s_a + (100 - w) * aux) / 100
    //   verdict = "pos" if risk >= cut else "neg"
    // Seven upper and seven lower parabolic-tangent lines with prime slope steps enclose a
    // central 14-gon where verdict is positive on the upper 7 records and negative on the lower 7
    // (F1 = 1), and whose full-vertex centroid, exact area, and area_fraction all leave i128.
    let graph_json = r#"{
        "schema": "graphula/v1",
        "id": "high-degree-wide-cell",
        "title": "High-Degree 2D Cell Overflow Regression",
        "params": [
            {"name": "s_a", "min": "0", "max": "100", "default": "0"},
            {"name": "s_b", "min": "0", "max": "100", "default": "0"},
            {"name": "s_c", "min": "0", "max": "100", "default": "0"},
            {"name": "cut", "min": "0", "max": "100", "default": "50"},
            {"name": "w",   "min": "0", "max": "100", "default": "50"}
        ],
        "circumstances": [],
        "nodes": [
            {
                "id": "aux",
                "expr": {
                    "op": "scale",
                    "factor": "1/2",
                    "expr": {
                        "op": "add",
                        "lhs": {"op": "param", "name": "s_b"},
                        "rhs": {"op": "param", "name": "s_c"}
                    }
                }
            },
            {
                "id": "risk",
                "expr": {
                    "op": "scale",
                    "factor": "1/100",
                    "expr": {
                        "op": "add",
                        "lhs": {
                            "op": "mul",
                            "lhs": {"op": "param", "name": "w"},
                            "rhs": {"op": "param", "name": "s_a"}
                        },
                        "rhs": {
                            "op": "mul",
                            "lhs": {
                                "op": "sub",
                                "lhs": {"op": "const", "value": "100"},
                                "rhs": {"op": "param", "name": "w"}
                            },
                            "rhs": {"op": "ref", "node": "aux"}
                        }
                    }
                }
            },
            {
                "id": "verdict",
                "expr": {
                    "op": "first_match",
                    "label": "verdict",
                    "cases": [
                        {
                            "name": "above_cut",
                            "cond": {
                                "op": "cmp",
                                "cmp": ">=",
                                "lhs": {"op": "ref", "node": "risk"},
                                "rhs": {"op": "param", "name": "cut"}
                            },
                            "then": {"op": "sym", "value": "pos"}
                        }
                    ],
                    "default": {"op": "sym", "value": "neg"}
                }
            }
        ]
    }"#;
    let corpus_jsonl = concat!(
        r#"{"id":"syn-01","circumstances":{},"params":{"s_a":"1207/25","s_b":"4289/50","s_c":"4289/50"},"expected":{"verdict":"pos"}}"#,
        "\n",
        r#"{"id":"syn-02","circumstances":{},"params":{"s_a":"5063/100","s_b":"7561/100","s_c":"3781/50"},"expected":{"verdict":"pos"}}"#,
        "\n",
        r#"{"id":"syn-03","circumstances":{},"params":{"s_a":"2729/50","s_b":"1674/25","s_c":"1674/25"},"expected":{"verdict":"pos"}}"#,
        "\n",
        r#"{"id":"syn-04","circumstances":{},"params":{"s_a":"3007/50","s_b":"2993/50","s_c":"5987/100"},"expected":{"verdict":"pos"}}"#,
        "\n",
        r#"{"id":"syn-05","circumstances":{},"params":{"s_a":"6733/100","s_b":"1359/25","s_c":"1359/25"},"expected":{"verdict":"pos"}}"#,
        "\n",
        r#"{"id":"syn-06","circumstances":{},"params":{"s_a":"3807/50","s_b":"1009/20","s_c":"2523/50"},"expected":{"verdict":"pos"}}"#,
        "\n",
        r#"{"id":"syn-07","circumstances":{},"params":{"s_a":"433/5","s_b":"4817/100","s_c":"4817/100"},"expected":{"verdict":"pos"}}"#,
        "\n",
        r#"{"id":"syn-08","circumstances":{},"params":{"s_a":"299/20","s_b":"5161/100","s_c":"2581/50"},"expected":{"verdict":"neg"}}"#,
        "\n",
        r#"{"id":"syn-09","circumstances":{},"params":{"s_a":"2467/100","s_b":"1232/25","s_c":"1232/25"},"expected":{"verdict":"neg"}}"#,
        "\n",
        r#"{"id":"syn-10","circumstances":{},"params":{"s_a":"824/25","s_b":"1137/25","s_c":"4549/100"},"expected":{"verdict":"neg"}}"#,
        "\n",
        r#"{"id":"syn-11","circumstances":{},"params":{"s_a":"199/5","s_b":"4021/100","s_c":"4021/100"},"expected":{"verdict":"neg"}}"#,
        "\n",
        r#"{"id":"syn-12","circumstances":{},"params":{"s_a":"226/5","s_b":"1671/50","s_c":"3343/100"},"expected":{"verdict":"neg"}}"#,
        "\n",
        r#"{"id":"syn-13","circumstances":{},"params":{"s_a":"1228/25","s_b":"1257/50","s_c":"1257/50"},"expected":{"verdict":"neg"}}"#,
        "\n",
        r#"{"id":"syn-14","circumstances":{},"params":{"s_a":"1031/20","s_b":"1533/100","s_c":"767/50"},"expected":{"verdict":"neg"}}"#,
        "\n",
    );

    let graph = FormulaGraph::from_json_str(graph_json).expect("valid regression graph");
    let records = parse_labeled_jsonl(corpus_jsonl).expect("valid regression corpus");
    let constraints = TuneConstraints::default();
    let zero = Rational::ZERO;
    let hundred = Rational::from_int(100);

    let swept = tune_2d(
        &graph,
        "cut",
        zero,
        hundred,
        "w",
        zero,
        hundred,
        &records,
        "verdict",
        "pos",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("tune_2d must succeed when high-degree cells exceed i128 centroid and area");

    assert!(swept.cells_listed);
    let best = swept.best.as_ref().expect("expected optimal 14-gon");
    assert_eq!(best.f1, Some(Rational::ONE));
    assert_eq!(best.polygon.vertices.len(), 14);
    assert_eq!(
        best.area.to_rational(),
        None,
        "optimal 14-gon area itself must exceed i128"
    );
    assert_eq!(
        best.area_fraction.to_rational(),
        None,
        "optimal 14-gon area_fraction must exceed i128"
    );
    assert!(matches!(
        best.polygon.centroid(),
        Err(CoreError::Rational(RationalError::Overflow))
    ));

    // Confirm exact wide area conservation and strict interiority on every cell.
    let mut wide_area_cells = 0usize;
    let mut wide_area_fraction_cells = 0usize;
    let mut centroid_overflow_cells = 0usize;
    let mut total_area = WideSum::new();
    for cell in &swept.cells {
        total_area.add_wide(&cell.area);
        assert_eq!(
            strictly_inside(&cell.polygon, cell.witness),
            Some(true),
            "cell #{} witness {} must lie strictly inside its polygon",
            cell.index,
            cell.witness
        );
        if matches!(
            cell.polygon.centroid(),
            Err(CoreError::Rational(RationalError::Overflow))
        ) {
            centroid_overflow_cells += 1;
        }
        if cell.area.to_rational().is_none() {
            wide_area_cells += 1;
        }
        if cell.area_fraction.to_rational().is_none() {
            wide_area_fraction_cells += 1;
        }
    }
    assert!(centroid_overflow_cells >= 1);
    assert!(wide_area_cells >= 1);
    assert!(wide_area_fraction_cells >= 1);
    assert_eq!(
        total_area.total(),
        swept.total_area,
        "exact wide sum of all cell areas must equal total domain area"
    );

    // HTML export renders the wide optimal cell area in full and its share as a percentage.
    let html = graphula_core::render_tune_2d_html(&swept);
    assert!(
        html.contains(&best.area.to_exact_string()),
        "HTML inspector must embed the exact wide cell area"
    );

    // The retained M5 plateau sum in tune_2d_by_walk stays in i128 and fails closed here because
    // the optimal 14-gon's area itself exceeds i128.
    let walked = tune_2d_by_walk(
        &graph,
        "cut",
        zero,
        hundred,
        "w",
        zero,
        hundred,
        &records,
        "verdict",
        "pos",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        DEFAULT_MAX_CELLS_2D,
    );
    assert!(matches!(
        walked,
        Err(CoreError::Rational(RationalError::Overflow))
    ));
}
