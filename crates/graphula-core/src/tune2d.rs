use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use graphula_ir::{FormulaGraph, Outcome, Rational, WideRational, WideSum};

use crate::calibrate::{
    ensure_categorical_output, exact_ratio, LabeledRecord, PredClass, TuneConstraints,
    TuneObjective,
};
use crate::engine::{eval_point, StateInput};
use crate::poly2d::{discretize_2d, CellFormula2D, Point2D, Polygon};
use crate::pwa::{CoreError, ScalarValue};
use crate::sweep2d::{sweep_cells, CellsOnly};

/// Exact canonical line `a*x + b*y + c = 0` normalized so the first non-zero of `(a, b)` is `1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CanonicalLine {
    pub(crate) a: Rational,
    pub(crate) b: Rational,
    pub(crate) c: Rational,
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

fn lcm_i128(a: i128, b: i128) -> Option<i128> {
    let g = gcd_u128(a.unsigned_abs(), b.unsigned_abs()) as i128;
    if g == 0 {
        return Some(0);
    }
    (a / g).checked_mul(b)
}

impl CanonicalLine {
    /// The line through `e1` and `e2`, and whether the points to the left of the direction
    /// `e1 -> e2` are the points where `a*x + b*y + c > 0`.
    pub(crate) fn from_directed_edge(
        e1: Point2D,
        e2: Point2D,
    ) -> Result<Option<(Self, bool)>, CoreError> {
        let dx = e2.x.checked_sub(e1.x)?;
        let dy = e2.y.checked_sub(e1.y)?;
        if dx.is_zero() && dy.is_zero() {
            return Ok(None);
        }
        // (-dy)*x + dx*y + (dy*x1 - dx*y1) is the cross product of (dx, dy) with the vector from
        // `e1` to (x, y). It is positive exactly to the left of `e1 -> e2`.
        let a = dy.checked_neg()?;
        let b = dx;
        let c = dy.checked_mul(e1.x)?.checked_sub(dx.checked_mul(e1.y)?)?;
        let lead = if !a.is_zero() { a } else { b };
        Ok(Some((
            Self {
                a: a.checked_div(lead)?,
                b: b.checked_div(lead)?,
                c: c.checked_div(lead)?,
            },
            lead.is_positive(),
        )))
    }

    /// Where a point of this line sits along it: its `y` on a vertical line, its `x` otherwise.
    fn position(&self, p: Point2D) -> Rational {
        if self.b.is_zero() {
            p.y
        } else {
            p.x
        }
    }

    fn is_outer_box_edge(
        &self,
        x_lo: Rational,
        x_hi: Rational,
        y_lo: Rational,
        y_hi: Rational,
    ) -> bool {
        if self.b.is_zero() {
            let neg_lo = x_lo.checked_neg().ok();
            let neg_hi = x_hi.checked_neg().ok();
            return Some(self.c) == neg_lo || Some(self.c) == neg_hi;
        }
        if self.a.is_zero() {
            let neg_lo = y_lo.checked_neg().ok();
            let neg_hi = y_hi.checked_neg().ok();
            return Some(self.c) == neg_lo || Some(self.c) == neg_hi;
        }
        false
    }

    /// Clears denominators to primitive `i128` integer coefficients when representable,
    /// reducing intermediate denominator growth during Sutherland-Hodgman clipping.
    pub(crate) fn to_split_coeffs(self) -> (Rational, Rational, Rational) {
        let try_int = || -> Option<(Rational, Rational, Rational)> {
            let l1 = lcm_i128(self.a.den(), self.b.den())?;
            let lcm = lcm_i128(l1, self.c.den())?;
            let ai = self.a.num().checked_mul(lcm / self.a.den())?;
            let bi = self.b.num().checked_mul(lcm / self.b.den())?;
            let ci = self.c.num().checked_mul(lcm / self.c.den())?;
            let g = gcd_u128(
                gcd_u128(ai.unsigned_abs(), bi.unsigned_abs()),
                ci.unsigned_abs(),
            ) as i128;
            if g <= 0 {
                return None;
            }
            Some((
                Rational::from_int(ai / g),
                Rational::from_int(bi / g),
                Rational::from_int(ci / g),
            ))
        };
        try_int().unwrap_or((self.a, self.b, self.c))
    }
}

fn regime_pred_class_2d(
    outcome: &Outcome<CellFormula2D>,
    positive_label: &str,
) -> Result<PredClass, CoreError> {
    match outcome {
        Outcome::Determined(CellFormula2D::Sym(s)) => {
            if s == positive_label {
                Ok(PredClass::Positive)
            } else {
                Ok(PredClass::Negative)
            }
        }
        Outcome::Determined(CellFormula2D::Set(set)) => {
            if set.contains(positive_label) {
                Ok(PredClass::Positive)
            } else {
                Ok(PredClass::Negative)
            }
        }
        Outcome::Unresolved(_) => Ok(PredClass::Unresolved),
        Outcome::OutsideScope(_) => Ok(PredClass::OutsideScope),
        Outcome::Determined(CellFormula2D::Num(_)) => Err(CoreError::TypeMismatch(
            "numeric 2D cell encountered during categorical 2D tuning".to_string(),
        )),
    }
}

fn scalar_pred_class(
    outcome: &Outcome<ScalarValue>,
    positive_label: &str,
) -> Result<PredClass, CoreError> {
    match outcome {
        Outcome::Determined(ScalarValue::Sym(s)) => {
            if s == positive_label {
                Ok(PredClass::Positive)
            } else {
                Ok(PredClass::Negative)
            }
        }
        Outcome::Determined(ScalarValue::Set(set)) => {
            if set.contains(positive_label) {
                Ok(PredClass::Positive)
            } else {
                Ok(PredClass::Negative)
            }
        }
        Outcome::Unresolved(_) => Ok(PredClass::Unresolved),
        Outcome::OutsideScope(_) => Ok(PredClass::OutsideScope),
        Outcome::Determined(ScalarValue::Num(_)) => Err(CoreError::TypeMismatch(
            "numeric scalar output encountered during categorical 2D tuning".to_string(),
        )),
    }
}

/// Exact convex polygon cell in the 2D parameter plane where the corpus confusion tuple is constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneCell2D {
    pub index: usize,
    pub polygon: Polygon,
    pub area: Rational,
    pub area_fraction: Rational,
    pub witness: Point2D,
    pub tp: usize,
    pub fp: usize,
    pub tn: usize,
    pub fn_count: usize,
    pub unresolved: usize,
    pub outside_scope: usize,
    pub precision: Option<Rational>,
    pub recall: Option<Rational>,
    pub fpr: Option<Rational>,
    pub fnr: Option<Rational>,
    pub accuracy: Option<Rational>,
    pub f1: Option<Rational>,
    pub weighted_cost: Rational,
    pub feasible: bool,
}

/// Complete report for exact joint 2D parameter/weight tuning over a labeled corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneReport2D {
    pub graph_id: String,
    pub axis_x: String,
    pub x_lo: Rational,
    pub x_hi: Rational,
    pub axis_y: String,
    pub y_lo: Rational,
    pub y_hi: Rational,
    pub total_area: Rational,
    pub output: String,
    pub positive_label: String,
    pub objective: TuneObjective,
    pub fp_cost: Rational,
    pub fn_cost: Rational,
    pub constraints: TuneConstraints,
    pub total_records: usize,
    pub evaluated_records: usize,
    pub skipped_unlabeled: usize,
    pub separating_lines_count: usize,
    /// The number of cells of the arrangement.
    pub cells_count: usize,
    /// Whether `cells` holds every cell. It does when there are at most `MAX_LISTED_TUNE_CELLS_2D`.
    pub cells_listed: bool,
    /// Every cell in increasing order of witness, each with its place in that order as its index,
    /// or nothing when the cells are too many to list. `best` and `pareto_frontier` are filled
    /// either way; when the cells are not listed, a cell's index is its place in the order in
    /// which the sweep left the cells.
    pub cells: Vec<TuneCell2D>,
    pub best: Option<TuneCell2D>,
    /// The share of the box where the best objective value holds: the areas of the cells of the
    /// plateau, summed exactly, over the area of the box. It is a `Rational` whenever it fits one.
    pub optimal_area_fraction: WideRational,
    pub optimal_cells_count: usize,
    pub pareto_frontier: Vec<TuneCell2D>,
    pub counters: TuneCounters2D,
}

/// The most cells a report lists. The default cell budget of `v0.1.0` was this number, so a run
/// that `v0.1.0` accepted under its default budget lists every cell.
pub const MAX_LISTED_TUNE_CELLS_2D: usize = 2048;

/// The default budget of cells for 2D tuning. A run that would make more fails closed.
pub const DEFAULT_MAX_TUNE_CELLS_2D: usize = 1 << 20;

/// Counts of the work one run of 2D tuning did. They do not depend on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TuneCounters2D {
    /// Records whose class was read from their own atlas. `tune_2d` reads each labeled record
    /// once, at the first cell.
    pub record_classifications: usize,
    /// Calls of the point evaluator. `tune_2d` makes none.
    pub point_evaluations: usize,
    /// Cells of the arrangement.
    pub cells: usize,
    /// Edges of the dual graph: cell edges shared by two cells.
    pub dual_edges: usize,
    /// Times an owner entry moved a record from one bucket to another, each dual edge taken once.
    pub owner_updates: usize,
    /// The most cells the sweep line crossed at once. Zero when the cells were not built by sweep.
    pub peak_active_cells: usize,
    /// The most points the sweep had queued at once. Zero when the cells were not built by sweep.
    pub peak_queued_events: usize,
    /// Sums over cells that failed in `i128` and went on in integers of any size. `tune_2d` takes
    /// one sum over cells, the area of the plateau, so this is zero or one.
    pub wide_sums: usize,
}

fn opt_desc(x: Option<Rational>, y: Option<Rational>) -> Ordering {
    match (x, y) {
        (Some(vx), Some(vy)) => vy.cmp(&vx),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

pub fn compare_objective_2d(a: &TuneCell2D, b: &TuneCell2D, objective: TuneObjective) -> Ordering {
    match objective {
        TuneObjective::F1 => opt_desc(a.f1, b.f1),
        TuneObjective::Recall => opt_desc(a.recall, b.recall),
        TuneObjective::Precision => opt_desc(a.precision, b.precision),
        TuneObjective::Accuracy => opt_desc(a.accuracy, b.accuracy),
        TuneObjective::Cost => a.weighted_cost.cmp(&b.weighted_cost),
    }
}

pub fn compare_tune_2d_candidates(
    a: &TuneCell2D,
    b: &TuneCell2D,
    objective: TuneObjective,
) -> Ordering {
    compare_objective_2d(a, b, objective)
        .then_with(|| b.area.cmp(&a.area))
        .then_with(|| a.fp.cmp(&b.fp))
        .then_with(|| b.tp.cmp(&a.tp))
        .then_with(|| a.witness.cmp(&b.witness))
}

fn checked_sum_balanced(vals: &[Rational]) -> Result<Rational, CoreError> {
    match vals.len() {
        0 => Ok(Rational::ZERO),
        1 => Ok(vals[0]),
        n => {
            let mid = n / 2;
            let left = checked_sum_balanced(&vals[..mid])?;
            let right = checked_sum_balanced(&vals[mid..])?;
            Ok(left.checked_add(right)?)
        }
    }
}

/// Which bucket of the confusion tuple a record with this truth and this class is counted in.
pub(crate) fn bucket(truth_pos: bool, class: PredClass) -> usize {
    match (truth_pos, class) {
        (true, PredClass::Positive) => TP,
        (false, PredClass::Positive) => FP,
        (false, PredClass::Negative) => TN,
        (true, PredClass::Negative) => FN,
        (_, PredClass::Unresolved) => UNRESOLVED,
        (_, PredClass::OutsideScope) => OUTSIDE_SCOPE,
    }
}

const TP: usize = 0;
const FP: usize = 1;
const TN: usize = 2;
const FN: usize = 3;
const UNRESOLVED: usize = 4;
const OUTSIDE_SCOPE: usize = 5;

/// The confusion tuple of one cell, indexed by the bucket constants above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Tuple(pub(crate) [usize; 6]);

impl Tuple {
    /// This tuple after `delta` is applied `sign` times, or `None` if a count would leave `usize`.
    pub(crate) fn shifted(self, delta: &[i64; 6], sign: i64) -> Option<Tuple> {
        let mut out = [0usize; 6];
        for k in 0..6 {
            let moved = i64::try_from(self.0[k])
                .ok()?
                .checked_add(sign.checked_mul(delta[k])?)?;
            out[k] = usize::try_from(moved).ok()?;
        }
        Some(Tuple(out))
    }
}

/// One regime of a record's own atlas: where it is, and the class the record has there.
pub(crate) struct ClassRegion {
    pub(crate) polygon: Polygon,
    pub(crate) class: PredClass,
}

/// An edge of one record's atlas across which the record changes class.
pub(crate) struct ClassEdge {
    pub(crate) record: usize,
    pub(crate) line: CanonicalLine,
    /// Whether the points to the left of `from -> to` are on the positive side of `line`.
    pub(crate) left_is_positive: bool,
    pub(crate) from: Point2D,
    pub(crate) to: Point2D,
    /// The record's class in the regime to the left of `from -> to`, and in the one to its right.
    pub(crate) left_class: PredClass,
    pub(crate) right_class: PredClass,
}

/// What one pass over the corpus leaves behind: the first step of
/// `docs/design/m7-arrangement-dual-graph-tuning.md` §5.
pub(crate) struct Corpus {
    /// Sweep state and truth of every labeled record, in corpus order.
    pub(crate) records: Vec<(StateInput, bool)>,
    pub(crate) skipped_unlabeled: usize,
    /// The distinct lines on which some record changes class.
    pub(crate) lines: BTreeSet<CanonicalLine>,
    /// For every record, the regimes of its own atlas.
    pub(crate) class_maps: Vec<Vec<ClassRegion>>,
    pub(crate) class_edges: Vec<ClassEdge>,
}

#[allow(clippy::too_many_arguments)]
fn read_corpus(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    max_cells: usize,
) -> Result<Corpus, CoreError> {
    let out_list = vec![output.to_string()];
    let mut corpus = Corpus {
        records: Vec::new(),
        skipped_unlabeled: 0,
        lines: BTreeSet::new(),
        class_maps: Vec::new(),
        class_edges: Vec::new(),
    };

    for rec in records {
        let Some(exp) = rec.expected.get(output) else {
            corpus.skipped_unlabeled += 1;
            continue;
        };
        let mut sweep_state = rec.state.clone();
        sweep_state.params.remove(axis_x);
        sweep_state.params.remove(axis_y);

        let atlas = discretize_2d(
            graph,
            axis_x,
            x_lo,
            x_hi,
            axis_y,
            y_lo,
            y_hi,
            &sweep_state,
            &out_list,
            max_cells,
        )?;

        let mut pred_classes: Vec<PredClass> = Vec::with_capacity(atlas.regimes.len());
        for reg in &atlas.regimes {
            let ro = reg.outputs.get(output).ok_or_else(|| {
                CoreError::Internal(format!("missing output '{}' in 2D regime", output))
            })?;
            pred_classes.push(regime_pred_class_2d(&ro.formula, positive_label)?);
        }

        // Every positive-length edge shared by two regimes of different class. `adj.edge` runs
        // along the counter-clockwise boundary of `adj.left_regime`, so that regime is to its left.
        let record = corpus.records.len();
        for adj in &atlas.adjacencies {
            let left_class = pred_classes[adj.left_regime];
            let right_class = pred_classes[adj.right_regime];
            if left_class == right_class {
                continue;
            }
            let Some((line, left_is_positive)) =
                CanonicalLine::from_directed_edge(adj.edge.0, adj.edge.1)?
            else {
                continue;
            };
            if line.is_outer_box_edge(x_lo, x_hi, y_lo, y_hi) {
                continue;
            }
            corpus.lines.insert(line);
            corpus.class_edges.push(ClassEdge {
                record,
                line,
                left_is_positive,
                from: adj.edge.0,
                to: adj.edge.1,
                left_class,
                right_class,
            });
        }

        corpus.class_maps.push(
            atlas
                .regimes
                .into_iter()
                .zip(pred_classes)
                .map(|(reg, class)| ClassRegion {
                    polygon: reg.polygon,
                    class,
                })
                .collect(),
        );
        corpus
            .records
            .push((sweep_state, exp.is_positive(positive_label)));
    }
    Ok(corpus)
}

/// The cells of the arrangement of `lines` inside `domain`, each with its vertex centroid, in
/// increasing order of that centroid. Every line is cut across every cell, so two cells that
/// touch along a segment have that whole segment as a common edge.
fn build_cells(
    domain: Polygon,
    lines: &BTreeSet<CanonicalLine>,
    max_cells: usize,
) -> Result<Vec<(Point2D, Polygon)>, CoreError> {
    let mut polys: Vec<Polygon> = vec![domain];
    for line in lines {
        let (a, b, c) = line.to_split_coeffs();
        let mut next = Vec::with_capacity(polys.len());
        for poly in polys {
            let (le_poly, ge_poly) = poly.split_halfspaces(a, b, c)?;
            if let Some(p) = le_poly {
                next.push(p);
            }
            if let Some(p) = ge_poly {
                next.push(p);
            }
            if next.len() > max_cells {
                return Err(CoreError::CellLimitExceeded(max_cells));
            }
        }
        polys = next;
    }

    let mut with_witness: Vec<(Point2D, Polygon)> = Vec::with_capacity(polys.len());
    for poly in polys {
        let w = poly.centroid()?;
        with_witness.push((w, poly));
    }
    with_witness.sort_by_key(|(w, _)| *w);
    Ok(with_witness)
}

/// A record's class boundary along one separating line: on the closed stretch from `lo` to `hi`
/// (positions along the line), the record has class `neg` where `a*x + b*y + c < 0` and class
/// `pos` on the other side.
pub(crate) struct OwnerEntry {
    pub(crate) record: usize,
    pub(crate) lo: Rational,
    pub(crate) hi: Rational,
    pub(crate) neg: PredClass,
    pub(crate) pos: PredClass,
}

/// The owner entries of every separating line, each record's entries merged into maximal
/// stretches with one pair of classes. `position` says where a point of a line sits along it. It
/// must increase or decrease steadily along every line.
pub(crate) fn owner_entries(
    class_edges: &[ClassEdge],
    position: &dyn Fn(&CanonicalLine, Point2D) -> Result<Rational, CoreError>,
) -> Result<BTreeMap<CanonicalLine, Vec<OwnerEntry>>, CoreError> {
    let mut by_line: BTreeMap<CanonicalLine, Vec<OwnerEntry>> = BTreeMap::new();
    for e in class_edges {
        let (neg, pos) = if e.left_is_positive {
            (e.right_class, e.left_class)
        } else {
            (e.left_class, e.right_class)
        };
        let (p, q) = (position(&e.line, e.from)?, position(&e.line, e.to)?);
        by_line.entry(e.line).or_default().push(OwnerEntry {
            record: e.record,
            lo: p.min(q),
            hi: p.max(q),
            neg,
            pos,
        });
    }
    for entries in by_line.values_mut() {
        entries.sort_by_key(|e| (e.record, e.lo, e.hi));
        let mut merged: Vec<OwnerEntry> = Vec::with_capacity(entries.len());
        for e in entries.drain(..) {
            match merged.last_mut() {
                Some(last) if last.record == e.record && e.lo <= last.hi => {
                    if (last.neg, last.pos) == (e.neg, e.pos) {
                        last.hi = last.hi.max(e.hi);
                    } else if e.lo < last.hi {
                        return Err(CoreError::Internal(format!(
                            "record #{} has two different class changes on one stretch of a separating line",
                            e.record
                        )));
                    } else {
                        merged.push(e);
                    }
                }
                _ => merged.push(e),
            }
        }
        *entries = merged;
    }
    Ok(by_line)
}

/// Two cells and the edge they share.
struct DualEdge {
    /// The ends of the edge, in increasing order.
    lo: Point2D,
    hi: Point2D,
    /// The cell whose counter-clockwise boundary runs `lo -> hi`, which is the cell to the left of
    /// that direction.
    left: usize,
    /// The cell on the other side.
    right: usize,
}

/// The dual graph of the cells: one edge for every cell edge that two cells share.
fn dual_graph(
    cells: &[(Point2D, Polygon)],
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
) -> Result<Vec<DualEdge>, CoreError> {
    // Keyed by the two ends in increasing order. The value holds the cell that runs the edge in
    // that order and the cell that runs it the other way.
    type Sides = (Option<usize>, Option<usize>);
    let mut by_ends: BTreeMap<(Point2D, Point2D), Sides> = BTreeMap::new();
    for (ci, (_, poly)) in cells.iter().enumerate() {
        let n = poly.vertices.len();
        for k in 0..n {
            let p = poly.vertices[k];
            let q = poly.vertices[(k + 1) % n];
            let forward = p < q;
            let key = if forward { (p, q) } else { (q, p) };
            let sides = by_ends.entry(key).or_insert((None, None));
            let slot = if forward { &mut sides.0 } else { &mut sides.1 };
            if slot.is_some() {
                return Err(CoreError::Internal(format!(
                    "two cells lie on the same side of the edge {} to {}",
                    key.0, key.1
                )));
            }
            *slot = Some(ci);
        }
    }

    let mut edges = Vec::new();
    for ((lo, hi), sides) in by_ends {
        match sides {
            (Some(left), Some(right)) => edges.push(DualEdge {
                lo,
                hi,
                left,
                right,
            }),
            _ => {
                // An edge with a cell on one side only lies on the boundary of the box.
                let on_box = (lo.x == x_lo && hi.x == x_lo)
                    || (lo.x == x_hi && hi.x == x_hi)
                    || (lo.y == y_lo && hi.y == y_lo)
                    || (lo.y == y_hi && hi.y == y_hi);
                if !on_box {
                    return Err(CoreError::Internal(format!(
                        "the edge {} to {} is inside the box and has a cell on one side only",
                        lo, hi
                    )));
                }
            }
        }
    }
    Ok(edges)
}

/// The class of a record at `p`, read from the regimes of its own atlas that contain `p`.
pub(crate) fn class_at(
    regions: &[ClassRegion],
    p: Point2D,
    record: usize,
) -> Result<PredClass, CoreError> {
    let mut found: Option<PredClass> = None;
    for region in regions {
        if !region.polygon.contains(p)? {
            continue;
        }
        match found {
            None => found = Some(region.class),
            Some(c) if c == region.class => {}
            Some(_) => {
                return Err(CoreError::Internal(format!(
                    "{} is inside a cell and on a class boundary of record #{}",
                    p, record
                )))
            }
        }
    }
    found.ok_or_else(|| {
        CoreError::Internal(format!("no regime of record #{} contains {}", record, p))
    })
}

/// The change the owner entries covering `edge` make to a tuple when the edge is crossed from its
/// negative side to its positive side, with the cell on the negative side.
fn edge_delta(
    edge: &DualEdge,
    owners: &BTreeMap<CanonicalLine, Vec<OwnerEntry>>,
    truth: &[(StateInput, bool)],
    counters: &mut TuneCounters2D,
) -> Result<(usize, [i64; 6]), CoreError> {
    let (line, left_is_positive) = CanonicalLine::from_directed_edge(edge.lo, edge.hi)?
        .ok_or_else(|| CoreError::Internal("a shared cell edge has no length".to_string()))?;
    let entries = owners.get(&line).ok_or_else(|| {
        CoreError::Internal(format!(
            "the shared edge {} to {} is on no separating line",
            edge.lo, edge.hi
        ))
    })?;
    let (p, q) = (line.position(edge.lo), line.position(edge.hi));
    let (lo, hi) = (p.min(q), p.max(q));

    let mut delta = [0i64; 6];
    for entry in entries {
        if entry.hi <= lo || hi <= entry.lo {
            continue;
        }
        // Lemma 1: an arrangement edge is inside a class boundary or does not meet it. The entries
        // of one record do not overlap, so at most one of them covers the edge.
        if !(entry.lo <= lo && hi <= entry.hi) {
            return Err(CoreError::Internal(format!(
                "the class boundary of record #{} ends inside the edge {} to {}",
                entry.record, edge.lo, edge.hi
            )));
        }
        let truth_pos = truth[entry.record].1;
        delta[bucket(truth_pos, entry.neg)] -= 1;
        delta[bucket(truth_pos, entry.pos)] += 1;
        counters.owner_updates += 1;
    }
    let negative_cell = if left_is_positive {
        edge.right
    } else {
        edge.left
    };
    Ok((negative_cell, delta))
}

/// Counts every cell by classifying the corpus at one cell and carrying the counts across shared
/// edges: steps 3 to 6 of `docs/design/m7-arrangement-dual-graph-tuning.md` §5.
fn count_by_walk(
    corpus: &Corpus,
    cells: &[(Point2D, Polygon)],
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
    counters: &mut TuneCounters2D,
) -> Result<Vec<Tuple>, CoreError> {
    let owners = owner_entries(&corpus.class_edges, &|line, p| Ok(line.position(p)))?;
    let edges = dual_graph(cells, x_lo, x_hi, y_lo, y_hi)?;
    counters.dual_edges = edges.len();
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); cells.len()];
    for (ei, e) in edges.iter().enumerate() {
        incident[e.left].push(ei);
        incident[e.right].push(ei);
    }

    // The one classification of the corpus, at the first cell.
    let mut first = Tuple::default();
    for (ri, (_, truth_pos)) in corpus.records.iter().enumerate() {
        let class = class_at(&corpus.class_maps[ri], cells[0].0, ri)?;
        first.0[bucket(*truth_pos, class)] += 1;
        counters.record_classifications += 1;
    }

    let mut tuples: Vec<Option<Tuple>> = vec![None; cells.len()];
    tuples[0] = Some(first);
    let mut crossed = vec![false; edges.len()];
    let mut queue = VecDeque::from([0usize]);
    while let Some(ci) = queue.pop_front() {
        let here = tuples[ci].expect("a queued cell has its tuple");
        for &ei in &incident[ci] {
            if crossed[ei] {
                continue;
            }
            crossed[ei] = true;
            let edge = &edges[ei];
            let (negative_cell, delta) = edge_delta(edge, &owners, &corpus.records, counters)?;
            let other = if edge.left == ci {
                edge.right
            } else {
                edge.left
            };
            let sign = if ci == negative_cell { 1 } else { -1 };
            let there = here.shifted(&delta, sign).ok_or_else(|| {
                CoreError::Internal(format!(
                    "a count leaves its range across the edge {} to {}",
                    edge.lo, edge.hi
                ))
            })?;
            match tuples[other] {
                None => {
                    tuples[other] = Some(there);
                    queue.push_back(other);
                }
                // The cell was reached before by another route. Both routes must agree.
                Some(known) if known == there => {}
                Some(_) => {
                    return Err(CoreError::Internal(format!(
                        "two routes give different counts across the edge {} to {}",
                        edge.lo, edge.hi
                    )))
                }
            }
        }
    }
    tuples
        .into_iter()
        .map(|t| {
            t.ok_or_else(|| {
                CoreError::Internal("a cell cannot be reached across shared edges".to_string())
            })
        })
        .collect()
}

/// Counts every cell by evaluating every record at the cell's witness, as M5 did.
#[allow(clippy::too_many_arguments)]
fn count_by_evaluation(
    graph: &FormulaGraph,
    axis_x: &str,
    axis_y: &str,
    output: &str,
    positive_label: &str,
    records: &mut [(StateInput, bool)],
    cells: &[(Point2D, Polygon)],
    counters: &mut TuneCounters2D,
) -> Result<Vec<Tuple>, CoreError> {
    let out_list = vec![output.to_string()];
    let axis_x_key = axis_x.to_string();
    let axis_y_key = axis_y.to_string();
    let mut tuples = Vec::with_capacity(cells.len());
    for (witness, _) in cells {
        let mut tuple = Tuple::default();
        for (st, truth_pos) in records.iter_mut() {
            st.params.insert(axis_x_key.clone(), Some(witness.x));
            st.params.insert(axis_y_key.clone(), Some(witness.y));
            let ev = eval_point(graph, st, None, &out_list)?;
            counters.point_evaluations += 1;
            let out_val = ev.outputs.get(output).ok_or_else(|| {
                CoreError::Internal(format!("missing output '{}' in 2D witness eval", output))
            })?;
            let pc = scalar_pred_class(out_val, positive_label)?;
            tuple.0[bucket(*truth_pos, pc)] += 1;
        }
        tuples.push(tuple);
    }
    Ok(tuples)
}

/// How the cells of the arrangement get their confusion tuples.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Counting {
    Sweep,
    Walk,
    Evaluation,
}

/// Exact joint 2D parameter/weight tuning across `[x_lo, x_hi] x [y_lo, y_hi]` over a labeled corpus.
///
/// Sweeps a line across the arrangement of the lines on which some record changes class. The
/// sweep holds only the cells that line crosses. It classifies the corpus once, at the first cell
/// it opens, and gives every other cell its confusion counts from a neighbor, changing only the
/// records whose class changes at the edge between the two
/// (`docs/design/m7-arrangement-dual-graph-tuning.md` §6). Returns the exact global optimum, the
/// exact optimal plateau area fraction and the `(FPR, Recall)` Pareto frontier, and lists the
/// cells when there are at most `MAX_LISTED_TUNE_CELLS_2D`.
///
/// A cell's counts are the classes the regime engine gives the records on that cell. No count
/// depends on the cell's witness, and the point evaluator is not called. `max_cells` is a budget
/// on the number of cells: a run that would make more fails closed.
#[allow(clippy::too_many_arguments)]
pub fn tune_2d(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    max_cells: usize,
) -> Result<TuneReport2D, CoreError> {
    tune_2d_counting(
        graph,
        axis_x,
        x_lo,
        x_hi,
        axis_y,
        y_lo,
        y_hi,
        records,
        output,
        positive_label,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        max_cells,
        Counting::Sweep,
        MAX_LISTED_TUNE_CELLS_2D,
    )
}

/// `tune_2d` listing up to `max_listed` cells in place of `MAX_LISTED_TUNE_CELLS_2D`.
///
/// Kept so that `tests/tune2d_paths.rs` can read every cell of a large arrangement. It is not
/// part of the supported interface.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn tune_2d_listing(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    max_cells: usize,
    max_listed: usize,
) -> Result<TuneReport2D, CoreError> {
    tune_2d_counting(
        graph,
        axis_x,
        x_lo,
        x_hi,
        axis_y,
        y_lo,
        y_hi,
        records,
        output,
        positive_label,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        max_cells,
        Counting::Sweep,
        max_listed,
    )
}

/// `tune_2d` on the cell construction of M5 with the walk of M7.1: every cell is built and held,
/// the corpus is classified once at the first cell, and the counts are carried breadth-first
/// across the edges that cells share.
///
/// Kept as the reference that `tests/tune2d_paths.rs` compares the sweep with. It is not part of
/// the supported interface.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn tune_2d_by_walk(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    max_cells: usize,
) -> Result<TuneReport2D, CoreError> {
    tune_2d_counting(
        graph,
        axis_x,
        x_lo,
        x_hi,
        axis_y,
        y_lo,
        y_hi,
        records,
        output,
        positive_label,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        max_cells,
        Counting::Walk,
        usize::MAX,
    )
}

/// `tune_2d` with the counting of M5: every record is evaluated at the witness of every cell.
///
/// Kept as the reference that `tests/tune2d_paths.rs` compares `tune_2d` with. It is not part of
/// the supported interface. It counts every cell before it computes any area, where M5 did both
/// cell by cell. The report is the same; when a run would fail for more than one reason, the
/// error returned can be a different one.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn tune_2d_by_evaluation(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    max_cells: usize,
) -> Result<TuneReport2D, CoreError> {
    tune_2d_counting(
        graph,
        axis_x,
        x_lo,
        x_hi,
        axis_y,
        y_lo,
        y_hi,
        records,
        output,
        positive_label,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        max_cells,
        Counting::Evaluation,
        usize::MAX,
    )
}

#[allow(clippy::too_many_arguments)]
fn tune_2d_counting(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    max_cells: usize,
    counting: Counting,
    max_listed: usize,
) -> Result<TuneReport2D, CoreError> {
    if axis_x == axis_y {
        return Err(CoreError::InvalidInput(format!(
            "2D tuning requires two distinct parameters, got '{}' twice",
            axis_x
        )));
    }
    if graph.param_def(axis_x).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "unknown tune parameter '{}'",
            axis_x
        )));
    }
    if graph.param_def(axis_y).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "unknown tune parameter '{}'",
            axis_y
        )));
    }
    if fp_cost.is_negative() || fn_cost.is_negative() {
        return Err(CoreError::InvalidInput(
            "fp_cost and fn_cost must be non-negative".to_string(),
        ));
    }
    ensure_categorical_output(graph, output)?;

    let domain = Polygon::rect(x_lo, x_hi, y_lo, y_hi)?;
    let total_area = domain.area()?;
    if max_cells == 0 {
        return Err(CoreError::CellLimitExceeded(0));
    }

    let mut corpus = read_corpus(
        graph,
        axis_x,
        x_lo,
        x_hi,
        axis_y,
        y_lo,
        y_hi,
        records,
        output,
        positive_label,
        max_cells,
    )?;
    let separating_lines_count = corpus.lines.len();
    let scoring = Scoring {
        objective,
        fp_cost,
        fn_cost,
        constraints,
        total_area,
    };

    let mut counters = TuneCounters2D::default();
    let selection = match counting {
        Counting::Sweep => {
            let mut collector = Collector::new(&scoring, max_listed);
            sweep_cells(
                &corpus,
                x_lo,
                x_hi,
                y_lo,
                y_hi,
                max_cells,
                &mut counters,
                &mut CellsOnly(|polygon, tuple| collector.add(polygon, tuple)),
            )?;
            collector.finish()?
        }
        Counting::Walk => {
            let placed = build_cells(domain, &corpus.lines, max_cells)?;
            counters.cells = placed.len();
            let tuples = count_by_walk(&corpus, &placed, x_lo, x_hi, y_lo, y_hi, &mut counters)?;
            select_among_all(&scoring, placed, tuples)?
        }
        Counting::Evaluation => {
            let placed = build_cells(domain, &corpus.lines, max_cells)?;
            counters.cells = placed.len();
            let tuples = count_by_evaluation(
                graph,
                axis_x,
                axis_y,
                output,
                positive_label,
                &mut corpus.records,
                &placed,
                &mut counters,
            )?;
            select_among_all(&scoring, placed, tuples)?
        }
    };

    counters.wide_sums = selection.wide_sums;
    Ok(TuneReport2D {
        graph_id: graph.id.clone(),
        axis_x: axis_x.to_string(),
        x_lo,
        x_hi,
        axis_y: axis_y.to_string(),
        y_lo,
        y_hi,
        total_area,
        output: output.to_string(),
        positive_label: positive_label.to_string(),
        objective,
        fp_cost,
        fn_cost,
        constraints: constraints.clone(),
        total_records: records.len(),
        evaluated_records: corpus.records.len(),
        skipped_unlabeled: corpus.skipped_unlabeled,
        separating_lines_count,
        cells_count: selection.cells_count,
        cells_listed: selection.cells_listed,
        cells: selection.cells,
        best: selection.best,
        optimal_area_fraction: selection.optimal_area_fraction,
        optimal_cells_count: selection.optimal_cells_count,
        pareto_frontier: selection.pareto_frontier,
        counters,
    })
}

/// What turns the counts of a cell into its metrics and says whether it is feasible.
struct Scoring<'a> {
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &'a TuneConstraints,
    total_area: Rational,
}

impl Scoring<'_> {
    fn cell(
        &self,
        index: usize,
        witness: Point2D,
        polygon: Polygon,
        tuple: Tuple,
    ) -> Result<TuneCell2D, CoreError> {
        // Every path lists a cell's vertices from its least vertex, so equal cells compare equal.
        let polygon = polygon.starting_at_least_vertex();
        let area = polygon.area()?;
        let area_fraction = area.checked_div(self.total_area)?;

        let tp = tuple.0[TP];
        let fp = tuple.0[FP];
        let tn = tuple.0[TN];
        let fn_count = tuple.0[FN];
        let unresolved = tuple.0[UNRESOLVED];
        let outside_scope = tuple.0[OUTSIDE_SCOPE];

        let determined = tp + fp + tn + fn_count;
        let precision = exact_ratio(tp, tp + fp);
        let recall = exact_ratio(tp, tp + fn_count);
        let fpr = exact_ratio(fp, fp + tn);
        let fnr = exact_ratio(fn_count, tp + fn_count);
        let accuracy = exact_ratio(tp + tn, determined);
        let f1 = exact_ratio(2 * tp, 2 * tp + fp + fn_count);
        let weighted_cost = self
            .fp_cost
            .checked_mul(Rational::from_int(fp as i128))?
            .checked_add(
                self.fn_cost
                    .checked_mul(Rational::from_int(fn_count as i128))?,
            )?;

        let fpr_ok = match self.constraints.max_fpr {
            Some(cap) => fpr.map_or(true, |v| v <= cap),
            None => true,
        };
        let prec_ok = match self.constraints.min_precision {
            Some(floor) => precision.map_or(false, |v| v >= floor),
            None => true,
        };
        let rec_ok = match self.constraints.min_recall {
            Some(floor) => recall.map_or(false, |v| v >= floor),
            None => true,
        };
        let feasible = fpr_ok && prec_ok && rec_ok;

        Ok(TuneCell2D {
            index,
            polygon,
            area,
            area_fraction,
            witness,
            tp,
            fp,
            tn,
            fn_count,
            unresolved,
            outside_scope,
            precision,
            recall,
            fpr,
            fnr,
            accuracy,
            f1,
            weighted_cost,
            feasible,
        })
    }
}

/// The parts of a report that are chosen among the cells.
struct Selection {
    cells_count: usize,
    cells_listed: bool,
    cells: Vec<TuneCell2D>,
    best: Option<TuneCell2D>,
    optimal_area_fraction: WideRational,
    optimal_cells_count: usize,
    pareto_frontier: Vec<TuneCell2D>,
    /// How many of its sums over cells went on in wide integers.
    wide_sums: usize,
}

/// The selection of M5, made with every cell in hand: `placed` in increasing order of witness.
fn select_among_all(
    scoring: &Scoring,
    placed: Vec<(Point2D, Polygon)>,
    tuples: Vec<Tuple>,
) -> Result<Selection, CoreError> {
    let objective = scoring.objective;
    let mut cells: Vec<TuneCell2D> = Vec::with_capacity(placed.len());
    for (idx, ((witness, polygon), tuple)) in placed.into_iter().zip(tuples).enumerate() {
        cells.push(scoring.cell(idx, witness, polygon, tuple)?);
    }

    let mut feasible_cands: Vec<TuneCell2D> =
        cells.iter().filter(|c| c.feasible).cloned().collect();
    feasible_cands.sort_by(|a, b| compare_tune_2d_candidates(a, b, objective));
    let best = feasible_cands.into_iter().next();

    let (optimal_area_fraction, optimal_cells_count) = match &best {
        None => (Rational::ZERO, 0),
        Some(b) => {
            let opt_areas: Vec<Rational> = cells
                .iter()
                .filter(|c| c.feasible && compare_objective_2d(c, b, objective) == Ordering::Equal)
                .map(|c| c.area)
                .collect();
            let count = opt_areas.len();
            let area_sum = checked_sum_balanced(&opt_areas)?;
            (area_sum.checked_div(scoring.total_area)?, count)
        }
    };

    // Exact non-dominated (FPR asc, Recall desc) Pareto frontier, keeping largest-area cell per point.
    let mut best_by_point: BTreeMap<(Rational, Rational), TuneCell2D> = BTreeMap::new();
    for cell in &cells {
        if let (Some(fpr), Some(rec)) = (cell.fpr, cell.recall) {
            let key = (fpr, rec);
            let replace = match best_by_point.get(&key) {
                None => true,
                Some(prev) => {
                    cell.area > prev.area || (cell.area == prev.area && cell.witness < prev.witness)
                }
            };
            if replace {
                best_by_point.insert(key, cell.clone());
            }
        }
    }
    let unique_pts: Vec<TuneCell2D> = best_by_point.into_values().collect();
    let mut pareto_frontier = Vec::new();
    for cand in &unique_pts {
        let cf = cand.fpr.unwrap();
        let cr = cand.recall.unwrap();
        let dominated = unique_pts.iter().any(|other| {
            let of = other.fpr.unwrap();
            let or = other.recall.unwrap();
            of <= cf && or >= cr && (of < cf || or > cr)
        });
        if !dominated {
            pareto_frontier.push(cand.clone());
        }
    }
    pareto_frontier.sort_by(|a, b| {
        a.fpr
            .unwrap()
            .cmp(&b.fpr.unwrap())
            .then_with(|| b.recall.unwrap().cmp(&a.recall.unwrap()))
            .then_with(|| a.witness.cmp(&b.witness))
    });

    Ok(Selection {
        cells_count: cells.len(),
        cells_listed: true,
        cells,
        best,
        optimal_area_fraction: optimal_area_fraction.into(),
        optimal_cells_count,
        pareto_frontier,
        wide_sums: 0,
    })
}

/// The selection made one cell at a time, as the sweep hands the cells over. It keeps the best
/// cell, the exact area and the number of the cells that share its objective value, the largest
/// cell at every `(FPR, Recall)` point that no point seen so far dominates, and the cells
/// themselves while they are few enough to list.
struct Collector<'a> {
    scoring: &'a Scoring<'a>,
    max_listed: usize,
    count: usize,
    listed: Option<Vec<TuneCell2D>>,
    best: Option<TuneCell2D>,
    /// The area of the cells with the objective value of `best`, and how many they are. The sum
    /// cannot overflow, so neither the order of the cells nor a plateau that a better cell
    /// replaces can make it fail.
    optimal_area: WideSum,
    optimal_count: usize,
    /// The points no other point seen so far dominates, each with its largest cell. In order of
    /// FPR their recall rises.
    by_point: BTreeMap<(Rational, Rational), TuneCell2D>,
}

impl<'a> Collector<'a> {
    fn new(scoring: &'a Scoring<'a>, max_listed: usize) -> Self {
        Collector {
            scoring,
            max_listed,
            count: 0,
            listed: Some(Vec::new()),
            best: None,
            optimal_area: WideSum::new(),
            optimal_count: 0,
            by_point: BTreeMap::new(),
        }
    }

    /// Offers a cell for the frontier. A point that another point dominates is not kept, and
    /// cannot come back: whatever replaces the point that dominates it dominates it too.
    fn offer_point(&mut self, cell: &TuneCell2D, fpr: Rational, recall: Rational) {
        if let Some(held) = self.by_point.get_mut(&(fpr, recall)) {
            if cell.area > held.area || (cell.area == held.area && cell.witness < held.witness) {
                *held = cell.clone();
            }
            return;
        }
        // Recall is at most one, so this is the last held point whose FPR is not above `fpr`.
        if let Some((&(f, r), _)) = self.by_point.range(..=(fpr, Rational::ONE)).next_back() {
            if r >= recall {
                return;
            }
            if f == fpr {
                self.by_point.remove(&(f, r));
            }
        }
        // Held points with a higher FPR and no higher recall are dominated by the new point.
        let dominated: Vec<(Rational, Rational)> = self
            .by_point
            .range((fpr, recall)..)
            .take_while(|((_, r), _)| *r <= recall)
            .map(|(key, _)| *key)
            .collect();
        for key in dominated {
            self.by_point.remove(&key);
        }
        self.by_point.insert((fpr, recall), cell.clone());
    }

    fn add(&mut self, polygon: Polygon, tuple: Tuple) -> Result<(), CoreError> {
        let witness = polygon.centroid()?;
        let cell = self.scoring.cell(self.count, witness, polygon, tuple)?;
        self.count += 1;
        let objective = self.scoring.objective;

        if cell.feasible {
            let against_best = match &self.best {
                None => Ordering::Less,
                Some(best) => compare_objective_2d(&cell, best, objective),
            };
            match against_best {
                Ordering::Less => {
                    self.optimal_area = WideSum::new();
                    self.optimal_area.add(cell.area);
                    self.optimal_count = 1;
                }
                Ordering::Equal => {
                    self.optimal_area.add(cell.area);
                    self.optimal_count += 1;
                }
                Ordering::Greater => {}
            }
            let better = match &self.best {
                None => true,
                Some(best) => compare_tune_2d_candidates(&cell, best, objective) == Ordering::Less,
            };
            if better {
                self.best = Some(cell.clone());
            }
        }

        if let (Some(fpr), Some(recall)) = (cell.fpr, cell.recall) {
            self.offer_point(&cell, fpr, recall);
        }

        if self.count > self.max_listed {
            self.listed = None;
        } else if let Some(listed) = &mut self.listed {
            listed.push(cell);
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Selection, CoreError> {
        // The points in order of FPR, the highest recall first where two share an FPR. A point is
        // on the frontier when its recall is above that of every point before it. Dominated
        // points were dropped as the cells arrived, so this keeps every point that is left.
        let mut pareto_frontier: Vec<TuneCell2D> = Vec::new();
        let mut points: Vec<TuneCell2D> =
            std::mem::take(&mut self.by_point).into_values().collect();
        points.sort_by(|a, b| (a.fpr, b.recall, a.witness).cmp(&(b.fpr, a.recall, b.witness)));
        let mut highest_recall: Option<Rational> = None;
        for point in points {
            if point.recall > highest_recall {
                highest_recall = point.recall;
                pareto_frontier.push(point);
            }
        }

        // With the cells listed, a cell's index is its place in the order of witnesses.
        let cells = match self.listed.take() {
            None => Vec::new(),
            Some(mut listed) => {
                listed.sort_by_key(|c| c.witness);
                for (index, cell) in listed.iter_mut().enumerate() {
                    cell.index = index;
                }
                let place = |cell: &mut TuneCell2D| -> Result<(), CoreError> {
                    cell.index = listed
                        .binary_search_by_key(&cell.witness, |c| c.witness)
                        .map_err(|_| {
                            CoreError::Internal(
                                "a chosen cell is not among the listed cells".to_string(),
                            )
                        })?;
                    Ok(())
                };
                if let Some(best) = &mut self.best {
                    place(best)?;
                }
                for cell in &mut pareto_frontier {
                    place(cell)?;
                }
                listed
            }
        };

        let optimal_area_fraction = self
            .optimal_area
            .total()
            .checked_div(self.scoring.total_area)?;
        Ok(Selection {
            cells_count: self.count,
            cells_listed: self.count <= self.max_listed,
            cells,
            best: self.best,
            optimal_area_fraction,
            optimal_cells_count: self.optimal_count,
            pareto_frontier,
            wide_sums: self.optimal_area.is_wide() as usize,
        })
    }
}

#[cfg(test)]
mod tests {
    //! The walk, the sweep and the streaming selection on hand-built input.
    //!
    //! For the walk and for the sweep there is a consistent case, and tests that each break one
    //! thing a record's atlas or the cells guarantee and expect the internal error that names it.
    //! `discretize_2d` and the cell constructions do not produce such input, so those errors
    //! cannot be reached through `tune_2d`. The remaining tests pin the cell budget of the sweep
    //! and what the selection does at its limits.

    use super::*;

    fn int(n: i128) -> Rational {
        Rational::from_int(n)
    }

    fn pt(x: i128, y: i128) -> Point2D {
        Point2D {
            x: int(x),
            y: int(y),
        }
    }

    fn rect(x_lo: i128, x_hi: i128, y_lo: i128, y_hi: i128) -> Polygon {
        Polygon::rect(int(x_lo), int(x_hi), int(y_lo), int(y_hi)).unwrap()
    }

    /// A class change of `record` across `from -> to`: class `left` to the left of that direction
    /// and `right` to its right.
    fn class_edge(
        record: usize,
        from: Point2D,
        to: Point2D,
        left: PredClass,
        right: PredClass,
    ) -> ClassEdge {
        let (line, left_is_positive) = CanonicalLine::from_directed_edge(from, to)
            .unwrap()
            .unwrap();
        ClassEdge {
            record,
            line,
            left_is_positive,
            from,
            to,
            left_class: left,
            right_class: right,
        }
    }

    /// A corpus of `records` records, all labeled negative, on the box `[0, 2] x [0, 2]`. Every
    /// class map is the whole box with class `Negative`, which is each record's class at the first
    /// cell, the one nearest the origin.
    fn corpus(records: usize, lines: &[(Point2D, Point2D)], class_edges: Vec<ClassEdge>) -> Corpus {
        Corpus {
            records: (0..records)
                .map(|_| (StateInput::default(), false))
                .collect(),
            skipped_unlabeled: 0,
            lines: lines
                .iter()
                .map(|(a, b)| {
                    CanonicalLine::from_directed_edge(*a, *b)
                        .unwrap()
                        .unwrap()
                        .0
                })
                .collect(),
            class_maps: (0..records)
                .map(|_| {
                    vec![ClassRegion {
                        polygon: rect(0, 2, 0, 2),
                        class: PredClass::Negative,
                    }]
                })
                .collect(),
            class_edges,
        }
    }

    fn walk(corpus: &Corpus) -> Result<Vec<Tuple>, CoreError> {
        let cells = build_cells(rect(0, 2, 0, 2), &corpus.lines, 64).unwrap();
        count_by_walk(
            corpus,
            &cells,
            int(0),
            int(2),
            int(0),
            int(2),
            &mut TuneCounters2D::default(),
        )
    }

    fn internal_error<T: std::fmt::Debug>(result: Result<T, CoreError>) -> String {
        match result {
            Err(CoreError::Internal(message)) => message,
            other => panic!("expected an internal error, got {:?}", other),
        }
    }

    use PredClass::{Negative, Positive, Unresolved};

    /// The line `x = 1` across the box, and the line `y = 1`.
    fn x1() -> (Point2D, Point2D) {
        (pt(1, 0), pt(1, 2))
    }

    fn y1() -> (Point2D, Point2D) {
        (pt(0, 1), pt(2, 1))
    }

    #[test]
    fn a_consistent_class_change_moves_one_record() {
        // Negative where x < 1, positive where x > 1. Going up the line x = 1, x < 1 is to the left.
        let c = corpus(
            1,
            &[x1()],
            vec![class_edge(0, pt(1, 0), pt(1, 2), Negative, Positive)],
        );
        let mut tn = Tuple::default();
        tn.0[TN] = 1;
        let mut fp = Tuple::default();
        fp.0[FP] = 1;
        assert_eq!(walk(&c).unwrap(), vec![tn, fp]);
    }

    #[test]
    fn two_routes_that_disagree_are_an_error() {
        // Record 0 changes class across the lower half of x = 1 only, and its upper half is left
        // without a change. Record 1 changes across all of y = 1. Around the point (1, 1) record 0
        // changes once, so the cell above and to the right gets two different tuples.
        let c = corpus(
            2,
            &[x1(), y1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 1), Negative, Positive),
                class_edge(1, pt(0, 1), pt(2, 1), Positive, Negative),
            ],
        );
        let message = internal_error(walk(&c));
        assert!(
            message.contains("two routes give different counts"),
            "{}",
            message
        );
    }

    #[test]
    fn a_class_boundary_that_ends_inside_a_cell_edge_is_an_error() {
        // The only line is x = 1, so its one cell edge runs from y = 0 to y = 2. The class change
        // covers the lower half of it.
        let c = corpus(
            1,
            &[x1()],
            vec![class_edge(0, pt(1, 0), pt(1, 1), Negative, Positive)],
        );
        let message = internal_error(walk(&c));
        assert!(message.contains("ends inside the edge"), "{}", message);
    }

    #[test]
    fn a_count_that_leaves_its_range_is_an_error() {
        // The record is negative at the first cell, and the class change says it is positive there.
        let c = corpus(
            1,
            &[x1()],
            vec![class_edge(0, pt(1, 0), pt(1, 2), Positive, Negative)],
        );
        let message = internal_error(walk(&c));
        assert!(message.contains("a count leaves its range"), "{}", message);
    }

    #[test]
    fn two_class_changes_of_one_record_on_one_stretch_are_an_error() {
        let c = corpus(
            1,
            &[x1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 2), Negative, Positive),
                class_edge(0, pt(1, 0), pt(1, 1), Negative, Unresolved),
            ],
        );
        let message = internal_error(walk(&c));
        assert!(
            message.contains("two different class changes"),
            "{}",
            message
        );
    }

    #[test]
    fn a_shared_edge_on_no_separating_line_is_an_error() {
        // The cells are cut by x = 1, and no record changes class there.
        let c = corpus(1, &[x1()], Vec::new());
        let message = internal_error(walk(&c));
        assert!(message.contains("is on no separating line"), "{}", message);
    }

    #[test]
    fn a_cell_that_cannot_be_reached_is_an_error() {
        // The four quarters of the box and, laid over them, the whole box as a fifth cell. Every
        // edge of the whole box is a full side of the box, which no quarter has, so the whole box
        // shares no edge with another cell.
        let c = corpus(
            2,
            &[x1(), y1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 2), Negative, Positive),
                class_edge(1, pt(0, 1), pt(2, 1), Positive, Negative),
            ],
        );
        let mut cells: Vec<(Point2D, Polygon)> = [
            rect(0, 1, 0, 1),
            rect(1, 2, 0, 1),
            rect(0, 1, 1, 2),
            rect(1, 2, 1, 2),
            rect(0, 2, 0, 2),
        ]
        .into_iter()
        .map(|p| (p.centroid().unwrap(), p))
        .collect();
        cells.sort_by_key(|(w, _)| *w);
        let message = internal_error(count_by_walk(
            &c,
            &cells,
            int(0),
            int(2),
            int(0),
            int(2),
            &mut TuneCounters2D::default(),
        ));
        assert!(
            message.contains("cannot be reached across shared edges"),
            "{}",
            message
        );
    }

    /// The same corpora through the sweep: the tuple of every cell, in the order the sweep line
    /// leaves the cells.
    fn swept(corpus: &Corpus) -> Result<Vec<Tuple>, CoreError> {
        let mut tuples = Vec::new();
        crate::sweep2d::sweep_cells(
            corpus,
            int(0),
            int(2),
            int(0),
            int(2),
            64,
            &mut TuneCounters2D::default(),
            &mut CellsOnly(|_, tuple| {
                tuples.push(tuple);
                Ok(())
            }),
        )?;
        Ok(tuples)
    }

    /// Everything the sweep hands over, in order.
    #[derive(Default)]
    struct Recorded {
        opened: Vec<usize>,
        /// `(below, above, changes)` of every edge.
        edges: Vec<(usize, usize, Vec<crate::sweep2d::ClassChange>)>,
        /// `(number, polygon)` of every closed cell.
        closed: Vec<(usize, Polygon)>,
        /// Whether an edge named a cell that was not open at the time.
        edge_to_a_cell_not_open: bool,
    }

    impl crate::sweep2d::SweepSink for Recorded {
        fn open(&mut self, id: usize) -> Result<(), CoreError> {
            self.opened.push(id);
            Ok(())
        }

        fn edge(
            &mut self,
            below: usize,
            above: usize,
            changes: &[crate::sweep2d::ClassChange],
        ) -> Result<(), CoreError> {
            for id in [below, above] {
                let open =
                    self.opened.contains(&id) && !self.closed.iter().any(|(done, _)| *done == id);
                self.edge_to_a_cell_not_open |= !open;
            }
            self.edges.push((below, above, changes.to_vec()));
            Ok(())
        }

        fn cell(&mut self, id: usize, polygon: Polygon, _tuple: Tuple) -> Result<(), CoreError> {
            self.closed.push((id, polygon));
            Ok(())
        }
    }

    #[test]
    fn the_sweep_hands_over_every_edge_with_the_records_that_change_on_it() {
        // One record is positive in the lower right quarter of the box and negative elsewhere.
        // Its boundary is the lower half of x = 1 and the right half of y = 1. Both lines are
        // extended across the box, so the upper half of x = 1 and the left half of y = 1 are
        // edges of the arrangement on which nothing changes.
        let c = corpus(
            1,
            &[x1(), y1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 1), Negative, Positive),
                class_edge(0, pt(1, 1), pt(2, 1), Negative, Positive),
            ],
        );
        let mut seen = Recorded::default();
        crate::sweep2d::sweep_cells(
            &c,
            int(0),
            int(2),
            int(0),
            int(2),
            64,
            &mut TuneCounters2D::default(),
            &mut seen,
        )
        .unwrap();

        // Four cells, numbered in the order in which they opened, each closed once.
        assert_eq!(seen.opened, vec![0, 1, 2, 3]);
        let mut closed: Vec<usize> = seen.closed.iter().map(|(id, _)| *id).collect();
        closed.sort();
        assert_eq!(closed, vec![0, 1, 2, 3]);
        assert!(!seen.edge_to_a_cell_not_open);

        // The quarter each cell is: (right of x = 1, above y = 1).
        let quarter = |id: usize| -> (bool, bool) {
            let (_, polygon) = seen.closed.iter().find(|(done, _)| *done == id).unwrap();
            let w = polygon.centroid().unwrap();
            (w.x > int(1), w.y > int(1))
        };
        let lower_right = (true, false);

        // Four edges: each of the four half lines lies between two cells.
        assert_eq!(seen.edges.len(), 4);
        let (mut real, mut phantom) = (0, 0);
        for (below, above, changes) in &seen.edges {
            let (qb, qa) = (quarter(*below), quarter(*above));
            assert_ne!(qb, qa);
            if qb == lower_right || qa == lower_right {
                // The record changes class, and is positive on the side of the lower right cell.
                real += 1;
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].record, 0);
                let (in_cell, outside) = if qb == lower_right {
                    (changes[0].below, changes[0].above)
                } else {
                    (changes[0].above, changes[0].below)
                };
                assert_eq!((in_cell, outside), (Positive, Negative));
            } else {
                phantom += 1;
                assert!(changes.is_empty());
            }
        }
        assert_eq!((real, phantom), (2, 2));
    }

    #[test]
    fn the_sweep_moves_one_record_across_a_consistent_class_change() {
        let c = corpus(
            1,
            &[x1()],
            vec![class_edge(0, pt(1, 0), pt(1, 2), Negative, Positive)],
        );
        let mut tn = Tuple::default();
        tn.0[TN] = 1;
        let mut fp = Tuple::default();
        fp.0[FP] = 1;
        // The sweep line leaves the cell with x < 1 first.
        assert_eq!(swept(&c).unwrap(), vec![tn, fp]);
    }

    #[test]
    fn the_sweep_rejects_two_routes_that_disagree() {
        let c = corpus(
            2,
            &[x1(), y1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 1), Negative, Positive),
                class_edge(1, pt(0, 1), pt(2, 1), Positive, Negative),
            ],
        );
        let message = internal_error(swept(&c));
        assert!(
            message.contains("two routes give different counts"),
            "{}",
            message
        );
    }

    #[test]
    fn the_sweep_rejects_a_class_boundary_that_ends_inside_an_edge() {
        let c = corpus(
            1,
            &[x1()],
            vec![class_edge(0, pt(1, 0), pt(1, 1), Negative, Positive)],
        );
        let message = internal_error(swept(&c));
        assert!(message.contains("ends inside an edge"), "{}", message);
    }

    #[test]
    fn the_sweep_rejects_a_class_boundary_that_starts_inside_an_edge() {
        let c = corpus(
            1,
            &[x1()],
            vec![class_edge(0, pt(1, 1), pt(1, 2), Negative, Positive)],
        );
        let message = internal_error(swept(&c));
        assert!(message.contains("starts inside an edge"), "{}", message);
    }

    #[test]
    fn the_sweep_rejects_a_count_that_leaves_its_range() {
        let c = corpus(
            1,
            &[x1()],
            vec![class_edge(0, pt(1, 0), pt(1, 2), Positive, Negative)],
        );
        let message = internal_error(swept(&c));
        assert!(message.contains("a count leaves its range"), "{}", message);
    }

    #[test]
    fn the_sweep_rejects_a_separating_line_with_no_owner_entry() {
        let c = corpus(1, &[x1()], Vec::new());
        let message = internal_error(swept(&c));
        assert!(message.contains("has no owner entry"), "{}", message);
    }

    #[test]
    fn the_sweep_stops_at_its_cell_budget() {
        // Two lines make four cells.
        let c = corpus(
            2,
            &[x1(), y1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 2), Negative, Positive),
                class_edge(1, pt(0, 1), pt(2, 1), Positive, Negative),
            ],
        );
        let mut seen = 0usize;
        let result = crate::sweep2d::sweep_cells(
            &c,
            int(0),
            int(2),
            int(0),
            int(2),
            3,
            &mut TuneCounters2D::default(),
            &mut CellsOnly(|_, _| {
                seen += 1;
                Ok(())
            }),
        );
        assert!(matches!(result, Err(CoreError::CellLimitExceeded(3))));
        assert!(seen < 4);
    }

    #[test]
    fn the_sweep_rejects_a_class_boundary_that_starts_inside_a_later_edge() {
        // The line x = 1 has edges from y = 0 to 1 and from 1 to 2, cut by y = 1. Record 0 changes
        // class from y = 1/2 on, so its boundary is still to come when the first edge ends.
        let half = Point2D {
            x: int(1),
            y: Rational::new(1, 2).unwrap(),
        };
        let c = corpus(
            2,
            &[x1(), y1()],
            vec![
                class_edge(0, half, pt(1, 2), Negative, Positive),
                class_edge(1, pt(0, 1), pt(2, 1), Positive, Negative),
            ],
        );
        let message = internal_error(swept(&c));
        assert!(message.contains("starts inside an edge"), "{}", message);
    }

    #[test]
    fn the_sweep_accepts_a_budget_equal_to_its_cells() {
        let c = corpus(
            2,
            &[x1(), y1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 2), Negative, Positive),
                class_edge(1, pt(0, 1), pt(2, 1), Positive, Negative),
            ],
        );
        let mut seen = 0usize;
        crate::sweep2d::sweep_cells(
            &c,
            int(0),
            int(2),
            int(0),
            int(2),
            4,
            &mut TuneCounters2D::default(),
            &mut CellsOnly(|_, _| {
                seen += 1;
                Ok(())
            }),
        )
        .unwrap();
        assert_eq!(seen, 4);
    }

    /// A tuple with the given true positives, false positives and false negatives.
    fn counts(tp: usize, fp: usize, fn_count: usize) -> Tuple {
        let mut t = Tuple::default();
        t.0[TP] = tp;
        t.0[FP] = fp;
        t.0[FN] = fn_count;
        t
    }

    /// The selection over `cells`, in the order given, listing at most `max_listed` of them and
    /// choosing by F1.
    fn selected(cells: &[(Polygon, Tuple)], max_listed: usize) -> Result<Selection, CoreError> {
        let constraints = TuneConstraints::default();
        let scoring = Scoring {
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints: &constraints,
            total_area: Rational::ONE,
        };
        let mut collector = Collector::new(&scoring, max_listed);
        for (polygon, tuple) in cells {
            collector.add(polygon.clone(), *tuple)?;
        }
        collector.finish()
    }

    /// A strip of height one and width `numerator/denominator`, standing at `x = at`.
    fn strip(at: i128, numerator: i128, denominator: i128) -> Polygon {
        let width = Rational::new(numerator, denominator).unwrap();
        Polygon::rect(int(at), int(at).checked_add(width).unwrap(), int(0), int(1)).unwrap()
    }

    #[test]
    fn the_selection_lists_exactly_up_to_its_limit() {
        let cells = vec![
            (rect(0, 1, 0, 1), counts(1, 0, 0)),
            (rect(1, 2, 0, 1), counts(1, 1, 0)),
        ];
        let at_limit = selected(&cells, 2).unwrap();
        assert!(at_limit.cells_listed);
        assert_eq!((at_limit.cells_count, at_limit.cells.len()), (2, 2));
        // Listed cells are in order of witness, and the best cell carries its place among them.
        assert_eq!(at_limit.best.as_ref().unwrap().index, 0);
        assert_eq!(
            at_limit.cells[0].witness,
            at_limit.best.as_ref().unwrap().witness
        );

        let over_limit = selected(&cells, 1).unwrap();
        assert!(!over_limit.cells_listed);
        assert_eq!((over_limit.cells_count, over_limit.cells.len()), (2, 0));
        assert_eq!(
            without_index(over_limit.best.as_ref().unwrap()),
            without_index(at_limit.best.as_ref().unwrap())
        );
        assert_eq!(
            over_limit.optimal_area_fraction,
            at_limit.optimal_area_fraction
        );
    }

    fn without_index(cell: &TuneCell2D) -> TuneCell2D {
        TuneCell2D {
            index: 0,
            ..cell.clone()
        }
    }

    #[test]
    fn the_frontier_keeps_the_lesser_witness_among_equal_cells() {
        // Two cells of one area at one (FPR, Recall) point. Whichever comes first, the frontier
        // keeps the one with the lesser witness.
        let left = (rect(0, 1, 0, 1), counts(1, 1, 0));
        let right = (rect(1, 2, 0, 1), counts(1, 1, 0));
        for cells in [vec![left.clone(), right.clone()], vec![right, left]] {
            for max_listed in [0, usize::MAX] {
                let selection = selected(&cells, max_listed).unwrap();
                assert_eq!(selection.pareto_frontier.len(), 1);
                assert_eq!(
                    selection.pareto_frontier[0].witness,
                    Point2D {
                        x: Rational::new(1, 2).unwrap(),
                        y: Rational::new(1, 2).unwrap(),
                    }
                );
            }
        }
    }

    #[test]
    fn the_frontier_drops_dominated_points_in_any_order() {
        // (FPR, Recall) of the three cells: (1/2, 1), (0, 1/2) and (1/2, 1/2). The third is
        // dominated by each of the others, and neither of those dominates the other.
        let mut high = counts(2, 1, 0);
        high.0[TN] = 1;
        let mut low = counts(1, 0, 1);
        low.0[TN] = 2;
        let mut dominated = counts(1, 1, 1);
        dominated.0[TN] = 1;
        let cells = [
            (rect(0, 1, 0, 1), high),
            (rect(1, 2, 0, 1), low),
            (rect(2, 3, 0, 1), dominated),
        ];
        let orders = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for order in orders {
            let arriving: Vec<(Polygon, Tuple)> = order.iter().map(|&i| cells[i].clone()).collect();
            let frontier = selected(&arriving, 0).unwrap().pareto_frontier;
            let points: Vec<(Option<Rational>, Option<Rational>)> =
                frontier.iter().map(|c| (c.fpr, c.recall)).collect();
            let half = Some(Rational::new(1, 2).unwrap());
            assert_eq!(
                points,
                vec![(Some(Rational::ZERO), half), (half, Some(Rational::ONE))],
                "order {:?}",
                order
            );
        }
    }

    #[test]
    fn a_wide_share_prints_as_a_percentage() {
        use crate::calibrate::{format_pct, format_pct_wide};
        // Where the share fits a Rational, the two functions print the same.
        for (n, d) in [(0, 1), (1, 1), (1, 3), (2, 3), (1, 400), (5329, 136125)] {
            let share = Rational::new(n, d).unwrap();
            assert_eq!(
                format_pct_wide(&WideRational::from_rational(share)),
                format_pct(share)
            );
        }
        let third = WideRational::from_rational(Rational::new(1, 3).unwrap());
        assert_eq!(format_pct_wide(&third), "33.33%");
        // A share that does not fit: 1/3 + 1/p + 1/q, a little above a third.
        let (p, q) = (
            18_446_744_073_709_551_557i128,
            18_446_744_073_709_551_533i128,
        );
        let mut sum = WideSum::new();
        for (n, d) in [(1, 3), (1, p), (1, q)] {
            sum.add(Rational::new(n, d).unwrap());
        }
        assert_eq!(sum.total().to_rational(), None);
        assert_eq!(format_pct_wide(&sum.total()), "33.33%");
        assert_eq!(format_pct_wide(&sum.total().times(2)), "66.67%");
    }

    #[test]
    fn a_plateau_whose_area_does_not_fit_i128_is_reported_exactly() {
        // Two strips whose areas have denominators too large to add within i128, both with an F1
        // of 2/3, and then a cell with an F1 of 1.
        let (p, q) = (
            18_446_744_073_709_551_557i128,
            18_446_744_073_709_551_533i128,
        );
        assert!(Rational::new(1, p)
            .unwrap()
            .checked_add(Rational::new(1, q).unwrap())
            .is_err());
        let cells = vec![
            (strip(0, 1, p), counts(1, 1, 0)),
            (strip(1, 1, q), counts(1, 1, 0)),
            (rect(2, 3, 0, 1), counts(1, 0, 0)),
        ];
        for max_listed in [0, usize::MAX] {
            // The better cell replaces the plateau of the two strips.
            let selection = selected(&cells, max_listed).unwrap();
            assert_eq!(selection.optimal_cells_count, 1);
            assert_eq!(selection.optimal_area_fraction, Rational::ONE);
            assert_eq!(selection.wide_sums, 0);
            // With the two strips as the last plateau, their area is 1/p + 1/q, in full.
            let strips = selected(&cells[..2], max_listed).unwrap();
            assert_eq!(strips.optimal_cells_count, 2);
            assert_eq!(strips.wide_sums, 1);
            assert_eq!(strips.optimal_area_fraction.to_rational(), None);
            assert_eq!(
                strips.optimal_area_fraction.to_exact_string(),
                "36893488147419103090/340282366920938460843936948965011886881"
            );
        }
    }

    #[test]
    fn a_plateau_is_summed_where_the_balanced_sum_of_m5_overflows() {
        // Four cells of one F1. In order of witness their areas are 1/p, 1/q, (p-1)/p and
        // (q-1)/q, so the balanced sum of M5 starts with 1/p + 1/q and leaves i128. The total
        // is exactly 2.
        let (p, q) = (
            18_446_744_073_709_551_557i128,
            18_446_744_073_709_551_533i128,
        );
        let cells = [
            (strip(0, 1, p), counts(1, 1, 0)),
            (strip(1, 1, q), counts(1, 1, 0)),
            (strip(2, p - 1, p), counts(1, 1, 0)),
            (strip(3, q - 1, q), counts(1, 1, 0)),
        ];
        let constraints = TuneConstraints::default();
        let scoring = Scoring {
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints: &constraints,
            total_area: Rational::ONE,
        };
        let placed: Vec<(Point2D, Polygon)> = cells
            .iter()
            .map(|(polygon, _)| (polygon.centroid().unwrap(), polygon.clone()))
            .collect();
        let tuples: Vec<Tuple> = cells.iter().map(|(_, tuple)| *tuple).collect();
        assert!(matches!(
            select_among_all(&scoring, placed, tuples),
            Err(CoreError::Rational(_))
        ));

        // The streaming selection returns it, in any order of arrival, listed or not.
        for order in [[0, 1, 2, 3], [0, 2, 1, 3], [3, 1, 2, 0]] {
            let arriving: Vec<(Polygon, Tuple)> = order.iter().map(|&i| cells[i].clone()).collect();
            for max_listed in [0, usize::MAX] {
                let selection = selected(&arriving, max_listed).unwrap();
                assert_eq!(selection.optimal_cells_count, 4);
                assert_eq!(selection.optimal_area_fraction, int(2));
            }
        }
    }

    #[test]
    fn regimes_of_two_classes_at_one_point_are_an_error() {
        let regions = vec![
            ClassRegion {
                polygon: rect(0, 2, 0, 2),
                class: Negative,
            },
            ClassRegion {
                polygon: rect(0, 1, 0, 1),
                class: Positive,
            },
        ];
        let inside_both = Point2D {
            x: Rational::new(1, 2).unwrap(),
            y: Rational::new(1, 2).unwrap(),
        };
        let message = internal_error(class_at(&regions, inside_both, 0));
        assert!(message.contains("on a class boundary"), "{}", message);
    }

    #[test]
    fn a_point_in_no_regime_is_an_error() {
        let regions = vec![ClassRegion {
            polygon: rect(0, 1, 0, 1),
            class: Negative,
        }];
        let message = internal_error(class_at(&regions, pt(2, 2), 0));
        assert!(
            message.contains("no regime of record #0 contains"),
            "{}",
            message
        );
    }

    #[test]
    fn two_cells_on_one_side_of_an_edge_are_an_error() {
        let cell = rect(0, 2, 0, 2);
        let cells = vec![
            (cell.centroid().unwrap(), cell.clone()),
            (cell.centroid().unwrap(), cell),
        ];
        let message =
            internal_error(dual_graph(&cells, int(0), int(2), int(0), int(2)).map(|e| e.len()));
        assert!(
            message.contains("two cells lie on the same side"),
            "{}",
            message
        );
    }

    #[test]
    fn an_edge_inside_the_box_with_one_cell_is_an_error() {
        // The left half of the box alone: its edge on x = 1 has no cell on the other side.
        let cell = rect(0, 1, 0, 2);
        let cells = vec![(cell.centroid().unwrap(), cell)];
        let message =
            internal_error(dual_graph(&cells, int(0), int(2), int(0), int(2)).map(|e| e.len()));
        assert!(
            message.contains("has a cell on one side only"),
            "{}",
            message
        );
    }
}
