use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use graphula_ir::rational::gcd_u128;
use graphula_ir::{
    FormulaGraph, JsonValue, Outcome, Rational, RationalError, WideRational, WideSum,
};

use crate::calibrate::{
    ensure_categorical_output, eval_confusion_metrics, ConfusionEval, LabeledRecord, PredClass,
    TuneConstraints, TuneObjective,
};
use crate::engine::StateInput;
use crate::margin::{cell_bbox_margin_upper_bound, region_max_margin};
use crate::poly2d::{discretize_2d_output_cells, shared_edge, CellFormula2D, Point2D, Polygon};
use crate::pwa::{CoreError, ScalarValue};
use crate::regions2d::{ClosedRegion, Piece, RegionTracker};
use crate::sweep2d::{sweep_cells, ClassChange, SweepSink};

/// Exact canonical line `a*x + b*y + c = 0` normalized so the first non-zero of `(a, b)` is `1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CanonicalLine {
    pub(crate) a: Rational,
    pub(crate) b: Rational,
    pub(crate) c: Rational,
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
    /// Exact area of this convex polygon in integers of any size.
    pub area: WideRational,
    pub area_fraction: WideRational,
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

/// A record whose class differs between two neighboring regions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionChange2D {
    /// The record's identifier in the corpus.
    pub id: String,
    /// Its class in the region that lists the boundary: `positive`, `negative`, `unresolved` or
    /// `outside_scope`.
    pub from: &'static str,
    /// Its class in the neighboring region.
    pub to: &'static str,
}

/// What separates a region from one of its neighbors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionBoundary2D {
    /// The index of the neighboring region.
    pub neighbor: usize,
    /// Exact total number of records whose class differs between the two regions.
    pub changes_count: usize,
    /// Up to `max_border_records` records whose class differs between the two regions, in corpus
    /// order (or every differing record when `max_border_records` is `None`). Never empty.
    pub changes: Vec<RegionChange2D>,
}

/// A region: a largest set of cells, joined edge to edge, on which every record keeps one class.
/// Two cells are in one region when a path of cells leads from one to the other and crosses only
/// edges on which no record changes class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneRegion2D {
    /// With the regions listed, the region's place in the order of the witnesses of their
    /// largest cells. Otherwise its place in the order in which the sweep completed the regions.
    pub index: usize,
    /// The areas of its cells, summed exactly. It is a `Rational` whenever it fits one.
    pub area: WideRational,
    pub area_fraction: WideRational,
    /// How many convex cells the region is made of.
    pub pieces: usize,
    /// Its largest cell, and of several the one with the least witness. The counts and metrics
    /// of that cell are those of the whole region.
    pub largest_cell: TuneCell2D,
    /// Exact normalized box half-width margin of the region in `[0, 1/2]`: the largest `m` such
    /// that `[x - m*S_x, x + m*S_x] x [y - m*S_y, y + m*S_y]` fits inside the region.
    pub margin: WideRational,
    /// Exact max-margin witness point attaining `margin` inside the region.
    pub witness: Point2D,
    /// Whether this region meets all numeric constraints including `min_margin`.
    pub feasible: bool,
    /// The indices in `cells` of the cells of the region, increasing. Empty when the cells are
    /// not listed.
    pub cells: Vec<usize>,
    /// One entry per neighboring region, in order of `neighbor`. Empty when the cells are not
    /// listed.
    pub boundaries: Vec<RegionBoundary2D>,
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
    /// either way; when the cells are not listed, a cell's index is the number the sweep gave it
    /// when the cell opened.
    pub cells: Vec<TuneCell2D>,
    /// The largest cell of `best_region`.
    pub best: Option<TuneCell2D>,
    /// The share of the box where the best objective value holds: the areas of the cells of the
    /// plateau, summed exactly, over the area of the box. It is a `Rational` whenever it fits one.
    pub optimal_area_fraction: WideRational,
    pub optimal_cells_count: usize,
    /// The number of regions of the arrangement.
    pub regions_count: usize,
    /// Every region in increasing order of the witness of its largest cell, or nothing when the
    /// cells are too many to list.
    pub regions: Vec<TuneRegion2D>,
    /// The feasible region with the best objective value, and of several the one with the
    /// greatest area. It carries its cells and boundaries when the regions are listed.
    pub best_region: Option<TuneRegion2D>,
    /// How many regions share the best objective value.
    pub optimal_regions_count: usize,
    /// Maximum number of differing records listed per region border (`None` = unlimited).
    pub max_border_records: Option<usize>,
    /// One cell for every point of the frontier: the largest cell of the largest region there.
    pub pareto_frontier: Vec<TuneCell2D>,
    pub counters: TuneCounters2D,
}

/// Default per-border cap on listed records in a 2D tuning report (`M12 §3.5`).
///
/// Every border still reports its exact total (`changes_count`); callers that want every record
/// pass `None` (`--all-border-records` / `--max-border-records 0`).
pub const DEFAULT_MAX_BORDER_RECORDS: usize = 16;

/// The most cells a report lists. The default cell budget of `v0.1.0` was this number, so a run
/// that `v0.1.0` accepted under its default budget lists every cell.
pub const MAX_LISTED_TUNE_CELLS_2D: usize = 2048;

/// The default budget of cells for 2D tuning. A run that would make more fails closed.
pub const DEFAULT_MAX_TUNE_CELLS_2D: usize = 1 << 20;

/// Hard upper bound on a caller-supplied cell budget for 2D tuning at untrusted boundaries
/// (FFI/WASM, CLI). Sixteen times the default; the sweep holds only the cells its line crosses.
pub const MAX_TUNE_CELLS_CEILING: usize = 1 << 24;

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
    /// Sums over cells that failed in `i128` and went on in integers of any size. `tune_2d` sums
    /// the area of the plateau and the area of every region.
    pub wide_sums: usize,
    /// Regions of the arrangement.
    pub regions: usize,
    /// Edges of the dual graph on which no record changes class. The others separate two regions.
    pub phantom_edges: usize,
    /// The most sets of joined cells the sweep held open at once. A cell that has just opened is
    /// a set of its own until an edge joins it to another, so this can exceed the number of
    /// regions the sweep line crosses. It never exceeds `peak_active_cells`. Zero when the cells
    /// were not built by sweep.
    pub peak_open_regions: usize,
}

impl TuneCounters2D {
    /// Every counter under the name a JSON report gives it, in the order of the fields. The CLI
    /// and the C interface both print this list, so the two cannot drift apart.
    pub fn entries(&self) -> [(&'static str, usize); 11] {
        [
            ("record_classifications", self.record_classifications),
            ("point_evaluations", self.point_evaluations),
            ("cells", self.cells),
            ("dual_edges", self.dual_edges),
            ("owner_updates", self.owner_updates),
            ("peak_active_cells", self.peak_active_cells),
            ("peak_queued_events", self.peak_queued_events),
            ("wide_sums", self.wide_sums),
            ("regions", self.regions),
            ("phantom_edges", self.phantom_edges),
            ("peak_open_regions", self.peak_open_regions),
        ]
    }
}

fn point_2d_json(pt: Point2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("x".to_string(), JsonValue::Str(pt.x.to_exact_string()));
    m.insert("y".to_string(), JsonValue::Str(pt.y.to_exact_string()));
    JsonValue::Object(m)
}

fn region_2d_json(region: &TuneRegion2D, cell: &dyn Fn(&TuneCell2D) -> JsonValue) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("index".to_string(), JsonValue::Int(region.index as i128));
    m.insert(
        "area".to_string(),
        JsonValue::Str(region.area.to_exact_string()),
    );
    m.insert(
        "area_fraction".to_string(),
        JsonValue::Str(region.area_fraction.to_exact_string()),
    );
    m.insert("pieces".to_string(), JsonValue::Int(region.pieces as i128));
    m.insert(
        "margin".to_string(),
        JsonValue::Str(region.margin.to_exact_string()),
    );
    m.insert("witness".to_string(), point_2d_json(region.witness));
    m.insert("feasible".to_string(), JsonValue::Bool(region.feasible));
    m.insert("largest_cell".to_string(), cell(&region.largest_cell));
    m.insert(
        "cells".to_string(),
        JsonValue::Array(
            region
                .cells
                .iter()
                .map(|c| JsonValue::Int(*c as i128))
                .collect(),
        ),
    );
    let boundaries = region
        .boundaries
        .iter()
        .map(|boundary| {
            let changes = boundary
                .changes
                .iter()
                .map(|change| {
                    let mut c = BTreeMap::new();
                    c.insert("id".to_string(), JsonValue::Str(change.id.clone()));
                    c.insert("from".to_string(), JsonValue::Str(change.from.to_string()));
                    c.insert("to".to_string(), JsonValue::Str(change.to.to_string()));
                    JsonValue::Object(c)
                })
                .collect();
            let mut b = BTreeMap::new();
            b.insert(
                "neighbor".to_string(),
                JsonValue::Int(boundary.neighbor as i128),
            );
            b.insert(
                "changes_count".to_string(),
                JsonValue::Int(boundary.changes_count as i128),
            );
            b.insert("changes".to_string(), JsonValue::Array(changes));
            JsonValue::Object(b)
        })
        .collect();
    m.insert("boundaries".to_string(), JsonValue::Array(boundaries));
    JsonValue::Object(m)
}

/// The entries a JSON report of 2D tuning gives for the regions: `regions_count`,
/// `optimal_regions_count`, `max_border_records`, `best_region` and `regions`. `cell` renders a
/// cell the way the caller renders the cells of the report. The CLI and the C interface both
/// insert these.
pub fn tune_regions_2d_json(
    report: &TuneReport2D,
    cell: &dyn Fn(&TuneCell2D) -> JsonValue,
) -> Vec<(String, JsonValue)> {
    vec![
        (
            "regions_count".to_string(),
            JsonValue::Int(report.regions_count as i128),
        ),
        (
            "optimal_regions_count".to_string(),
            JsonValue::Int(report.optimal_regions_count as i128),
        ),
        (
            "max_border_records".to_string(),
            match report.max_border_records {
                Some(k) => JsonValue::Int(k as i128),
                None => JsonValue::Null,
            },
        ),
        (
            "best_region".to_string(),
            match &report.best_region {
                Some(region) => region_2d_json(region, cell),
                None => JsonValue::Null,
            },
        ),
        (
            "regions".to_string(),
            JsonValue::Array(
                report
                    .regions
                    .iter()
                    .map(|region| region_2d_json(region, cell))
                    .collect(),
            ),
        ),
    ]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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
    /// The identifier of every labeled record, in the same order.
    pub(crate) ids: Vec<String>,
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
    let mut corpus = Corpus {
        records: Vec::new(),
        ids: Vec::new(),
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

        let cells = discretize_2d_output_cells(
            graph,
            axis_x,
            x_lo,
            x_hi,
            axis_y,
            y_lo,
            y_hi,
            &sweep_state,
            output,
            max_cells,
        )?;

        let mut pred_classes: Vec<PredClass> = Vec::with_capacity(cells.len());
        for (_, formula) in &cells {
            pred_classes.push(regime_pred_class_2d(formula, positive_label)?);
        }

        // Every positive-length edge shared by two cells of different class. `shared_edge`
        // returns `(e1, e2)` running CCW along `cells[i].0`, so `cells[i]` lies to its left.
        let record = corpus.records.len();
        for i in 0..cells.len() {
            let left_class = pred_classes[i];
            for j in (i + 1)..cells.len() {
                let right_class = pred_classes[j];
                if left_class == right_class {
                    continue;
                }
                let Some((e1, e2)) = shared_edge(&cells[i].0, &cells[j].0)? else {
                    continue;
                };
                let Some((line, left_is_positive)) = CanonicalLine::from_directed_edge(e1, e2)?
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
                    from: e1,
                    to: e2,
                    left_class,
                    right_class,
                });
            }
        }

        corpus.class_maps.push(
            cells
                .into_iter()
                .zip(pred_classes)
                .map(|((polygon, _), class)| ClassRegion { polygon, class })
                .collect(),
        );
        corpus
            .records
            .push((sweep_state, exp.is_positive(positive_label)));
        corpus.ids.push(rec.id.clone());
    }
    Ok(corpus)
}

/// The cells of the arrangement of `lines` inside `domain`, each with its interior witness, in
/// increasing order of that witness. Every line is cut across every cell, so two cells that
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
        let w = poly.interior_witness()?;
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
) -> Result<(Vec<Tuple>, Vec<Vec<PredClass>>), CoreError> {
    let out_list = vec![output.to_string()];
    let axis_x_key = axis_x.to_string();
    let axis_y_key = axis_y.to_string();
    let mut tuples = Vec::with_capacity(cells.len());
    let mut classes = Vec::with_capacity(cells.len());
    let plan = crate::plan::EvalPlan::compile(graph)?;
    let mut scratch = crate::plan::EvalScratch::new();
    for (witness, _) in cells {
        let mut tuple = Tuple::default();
        let mut of_cell = Vec::with_capacity(records.len());
        for (st, truth_pos) in records.iter_mut() {
            st.params.insert(axis_x_key.clone(), Some(witness.x));
            st.params.insert(axis_y_key.clone(), Some(witness.y));
            let ev = plan.eval_point_by_names(st, &out_list, &mut scratch)?;
            counters.point_evaluations += 1;
            let out_val = ev.outputs.get(output).ok_or_else(|| {
                CoreError::Internal(format!("missing output '{}' in 2D witness eval", output))
            })?;
            let pc = scalar_pred_class(out_val, positive_label)?;
            tuple.0[bucket(*truth_pos, pc)] += 1;
            of_cell.push(pc);
        }
        tuples.push(tuple);
        classes.push(of_cell);
    }
    Ok((tuples, classes))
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
    tune_2d_with_border_limit(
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
        Some(DEFAULT_MAX_BORDER_RECORDS),
    )
}

/// Like [`tune_2d`], with an explicit per-border record cap (`None` lists every record on every
/// border; `Some(k)` with `k >= 1` lists the first `k` records in corpus order alongside the exact
/// total `changes_count`).
#[allow(clippy::too_many_arguments)]
pub fn tune_2d_with_border_limit(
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
    max_border_records: Option<usize>,
) -> Result<TuneReport2D, CoreError> {
    if matches!(max_border_records, Some(0)) {
        return Err(CoreError::InvalidInput(
            "max_border_records must be >= 1 when set (use None for unlimited)".to_string(),
        ));
    }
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
        max_border_records,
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
        Some(DEFAULT_MAX_BORDER_RECORDS),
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
        Some(DEFAULT_MAX_BORDER_RECORDS),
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
        Some(DEFAULT_MAX_BORDER_RECORDS),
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
    max_border_records: Option<usize>,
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
    if let Some(floor) = constraints.min_margin {
        if floor.is_negative() {
            return Err(CoreError::InvalidInput(
                "min_margin must be non-negative".to_string(),
            ));
        }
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
        x_lo,
        x_hi,
        y_lo,
        y_hi,
        metrics_cache: RefCell::new(HashMap::new()),
    };

    let mut counters = TuneCounters2D::default();
    let selection = match counting {
        Counting::Sweep => {
            let mut sink = RegionSink::with_border_limit(&scoring, max_listed, max_border_records);
            sweep_cells(
                &corpus,
                x_lo,
                x_hi,
                y_lo,
                y_hi,
                max_cells,
                &mut counters,
                &mut sink,
            )?;
            sink.finish(&corpus.ids, &mut counters)?
        }
        Counting::Walk => {
            let placed = build_cells(domain, &corpus.lines, max_cells)?;
            counters.cells = placed.len();
            let tuples = count_by_walk(&corpus, &placed, x_lo, x_hi, y_lo, y_hi, &mut counters)?;
            let (keys, edges, phantom) = regions_by_owner_entries(
                &corpus,
                &placed,
                x_lo,
                x_hi,
                y_lo,
                y_hi,
                max_border_records,
            )?;
            counters.phantom_edges = phantom;
            select_among_all(&scoring, &corpus.ids, placed, tuples, &keys, &edges)?
        }
        Counting::Evaluation => {
            let placed = build_cells(domain, &corpus.lines, max_cells)?;
            counters.cells = placed.len();
            let (tuples, classes) = count_by_evaluation(
                graph,
                axis_x,
                axis_y,
                output,
                positive_label,
                &mut corpus.records,
                &placed,
                &mut counters,
            )?;
            let (keys, edges, phantom) = regions_by_class_vectors(
                &classes,
                &placed,
                x_lo,
                x_hi,
                y_lo,
                y_hi,
                max_border_records,
            )?;
            counters.phantom_edges = phantom;
            select_among_all(&scoring, &corpus.ids, placed, tuples, &keys, &edges)?
        }
    };

    counters.wide_sums = selection.wide_sums;
    // The sweep counted its regions as it went. The two retained paths find theirs afterwards.
    counters.regions = selection.regions_count;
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
        regions_count: selection.regions_count,
        regions: selection.regions,
        best_region: selection.best_region,
        optimal_regions_count: selection.optimal_regions_count,
        max_border_records,
        pareto_frontier: selection.pareto_frontier,
        counters,
    })
}

#[cfg(test)]
thread_local! {
    /// How many cells this thread has scored. Tests read it to show that a cell is scored once.
    static SCORINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What turns the counts of a cell into its metrics and says whether it is feasible.
struct Scoring<'a> {
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &'a TuneConstraints,
    total_area: Rational,
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
    /// Exact confusion metrics memoized by `[tp, fp, tn, fn]` (never iterated, deterministic).
    metrics_cache: RefCell<HashMap<[usize; 4], ConfusionEval>>,
}

impl Scoring<'_> {
    fn eval_metrics(
        &self,
        tp: usize,
        fp: usize,
        tn: usize,
        fn_count: usize,
    ) -> Result<ConfusionEval, CoreError> {
        let key = [tp, fp, tn, fn_count];
        if let Some(&ev) = self.metrics_cache.borrow().get(&key) {
            return Ok(ev);
        }
        let ev = eval_confusion_metrics(
            tp,
            fp,
            tn,
            fn_count,
            self.fp_cost,
            self.fn_cost,
            self.constraints,
        )?;
        self.metrics_cache.borrow_mut().insert(key, ev);
        Ok(ev)
    }

    fn cell(
        &self,
        index: usize,
        witness: Point2D,
        polygon: Polygon,
        tuple: Tuple,
    ) -> Result<TuneCell2D, CoreError> {
        let area = polygon.wide_area()?;
        self.cell_with_area(index, witness, polygon, area, tuple)
    }

    fn cell_with_area(
        &self,
        index: usize,
        witness: Point2D,
        polygon: Polygon,
        area: WideRational,
        tuple: Tuple,
    ) -> Result<TuneCell2D, CoreError> {
        #[cfg(test)]
        SCORINGS.with(|n| n.set(n.get() + 1));
        // Every path lists a cell's vertices from its least vertex, so equal cells compare equal.
        let polygon = polygon.starting_at_least_vertex();
        let area_fraction = area.checked_div(self.total_area)?;
        self.build_cell(index, witness, polygon, area, area_fraction, tuple)
    }

    /// Scores an unlisted cell without computing its interior witness, vertex rotation, or
    /// `area_fraction`; any surviving winner or tie-break finalizes those lazily.
    fn cell_unlisted_with_area(
        &self,
        index: usize,
        polygon: Polygon,
        area: WideRational,
        tuple: Tuple,
    ) -> Result<TuneCell2D, CoreError> {
        #[cfg(test)]
        SCORINGS.with(|n| n.set(n.get() + 1));
        let placeholder_witness = Point2D {
            x: Rational::ZERO,
            y: Rational::ZERO,
        };
        self.build_cell(
            index,
            placeholder_witness,
            polygon,
            area,
            WideRational::zero(),
            tuple,
        )
    }

    fn build_cell(
        &self,
        index: usize,
        witness: Point2D,
        polygon: Polygon,
        area: WideRational,
        area_fraction: WideRational,
        tuple: Tuple,
    ) -> Result<TuneCell2D, CoreError> {
        let tp = tuple.0[TP];
        let fp = tuple.0[FP];
        let tn = tuple.0[TN];
        let fn_count = tuple.0[FN];
        let unresolved = tuple.0[UNRESOLVED];
        let outside_scope = tuple.0[OUTSIDE_SCOPE];

        let ev = self.eval_metrics(tp, fp, tn, fn_count)?;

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
            precision: ev.precision,
            recall: ev.recall,
            fpr: ev.fpr,
            fnr: ev.fnr,
            accuracy: ev.accuracy,
            f1: ev.f1,
            weighted_cost: ev.weighted_cost,
            feasible: ev.metrics_feasible,
        })
    }
}

/// The parts of a report that are chosen among the cells and the regions.
#[derive(Debug)]
struct Selection {
    cells_count: usize,
    cells_listed: bool,
    cells: Vec<TuneCell2D>,
    best: Option<TuneCell2D>,
    optimal_area_fraction: WideRational,
    optimal_cells_count: usize,
    regions_count: usize,
    regions: Vec<TuneRegion2D>,
    best_region: Option<TuneRegion2D>,
    optimal_regions_count: usize,
    pareto_frontier: Vec<TuneCell2D>,
    /// How many of its sums over cells went on in wide integers.
    wide_sums: usize,
}

/// An edge between two cells on which some record changes class. `changes` holds the sorted
/// prefix (capped by `max_border_records` when bounded) while `total_changes` and the exact
/// FNV-1a digests cover every differing record so border consistency checks remain complete
/// without holding unbounded lists in memory (`M12 §3.5`).
struct RealEdge {
    a: usize,
    b: usize,
    total_changes: usize,
    forward_digest: u64,
    backward_digest: u64,
    changes: Vec<ClassChange>,
}

fn hash_class_changes(sorted: &[ClassChange], reverse: bool) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for c in sorted {
        let (from, to) = if reverse {
            (c.above, c.below)
        } else {
            (c.below, c.above)
        };
        for byte in (c.record as u64).to_le_bytes() {
            h ^= byte as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= (from as u64) | ((to as u64) << 4);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl RealEdge {
    fn from_changes(
        a: usize,
        b: usize,
        raw: &[ClassChange],
        max_border_records: Option<usize>,
    ) -> Self {
        let mut sorted = raw.to_vec();
        sorted.sort_by_key(|c| c.record);
        let total_changes = sorted.len();
        let forward_digest = hash_class_changes(&sorted, false);
        let backward_digest = hash_class_changes(&sorted, true);
        if let Some(cap) = max_border_records {
            sorted.truncate(cap);
        }
        RealEdge {
            a,
            b,
            total_changes,
            forward_digest,
            backward_digest,
            changes: sorted,
        }
    }
}

/// A region as the selection weighs it.
#[derive(Debug, Clone)]
struct Candidate {
    /// What names the region while the regions are being found. No two regions share one.
    key: usize,
    /// Its place in the order in which the regions were completed.
    order: usize,
    /// Its largest cell, scored. Every cell of the region has these counts and metrics.
    cell: TuneCell2D,
    /// Whether `cell.witness` holds `cell.polygon.interior_witness()`.
    cell_witness_ready: bool,
    /// Whether `cell.polygon` is rotated to its least vertex and `cell.area_fraction` is exact.
    cell_finalized: bool,
    area: WideRational,
    pieces: usize,
    /// Exact normalized box margin of the region (`0` if skipped on a non-winning unlisted cell).
    margin: WideRational,
    /// Exact max-margin witness of the region.
    witness: Point2D,
    /// Whether the region satisfies all constraints including `min_margin`.
    feasible: bool,
}

impl Candidate {
    fn ensure_cell_witness(&mut self) -> Result<(), CoreError> {
        if !self.cell_witness_ready {
            self.cell.witness = self.cell.polygon.interior_witness()?;
            self.cell_witness_ready = true;
        }
        Ok(())
    }

    fn finalize_cell(&mut self, scoring: &Scoring) -> Result<(), CoreError> {
        self.ensure_cell_witness()?;
        if !self.cell_finalized {
            self.cell.polygon.rotate_to_least_vertex();
            self.cell.area_fraction = self.cell.area.checked_div(scoring.total_area)?;
            self.cell_finalized = true;
        }
        Ok(())
    }

    /// The region as a report gives it when the regions are not listed.
    fn unlisted(&mut self, scoring: &Scoring) -> Result<TuneRegion2D, CoreError> {
        self.finalize_cell(scoring)?;
        Ok(TuneRegion2D {
            index: self.order,
            area_fraction: self.area.checked_div(scoring.total_area)?,
            area: self.area.clone(),
            pieces: self.pieces,
            largest_cell: self.cell.clone(),
            margin: self.margin.clone(),
            witness: self.witness,
            feasible: self.feasible,
            cells: Vec::new(),
            boundaries: Vec::new(),
        })
    }
}

/// The order in which regions are preferred: the better objective value, then the greater box
/// margin (R7), then the greater area, then fewer false positives, more true positives, and the
/// lesser witness.
fn compare_region_candidates(a: &Candidate, b: &Candidate, objective: TuneObjective) -> Ordering {
    compare_objective_2d(&a.cell, &b.cell, objective)
        .then_with(|| b.margin.cmp(&a.margin))
        .then_with(|| b.area.cmp(&a.area))
        .then_with(|| a.cell.fp.cmp(&b.cell.fp))
        .then_with(|| b.cell.tp.cmp(&a.cell.tp))
        .then_with(|| a.cell.witness.cmp(&b.cell.witness))
        .then_with(|| a.witness.cmp(&b.witness))
}

/// Same order as [`compare_region_candidates`], resolving deferred unlisted cell witnesses only
/// when all earlier tie-breakers are equal.
fn compare_region_candidates_lazy(
    a: &mut Candidate,
    b: &mut Candidate,
    objective: TuneObjective,
) -> Result<Ordering, CoreError> {
    let primary = compare_objective_2d(&a.cell, &b.cell, objective)
        .then_with(|| b.margin.cmp(&a.margin))
        .then_with(|| b.area.cmp(&a.area))
        .then_with(|| a.cell.fp.cmp(&b.cell.fp))
        .then_with(|| b.cell.tp.cmp(&a.cell.tp));
    if primary != Ordering::Equal {
        return Ok(primary);
    }
    a.ensure_cell_witness()?;
    b.ensure_cell_witness()?;
    Ok(a.cell
        .witness
        .cmp(&b.cell.witness)
        .then_with(|| a.witness.cmp(&b.witness)))
}

/// Whether `a` is kept over `b` at one point of the frontier: the larger region, and of two of
/// equal area the one whose largest cell has the lesser witness.
fn larger_region(a: &Candidate, b: &Candidate) -> bool {
    a.area > b.area || (a.area == b.area && a.cell.witness < b.cell.witness)
}

/// Same order as [`larger_region`], resolving deferred unlisted cell witnesses only on equal area.
fn larger_region_lazy(a: &mut Candidate, b: &mut Candidate) -> Result<bool, CoreError> {
    if a.area != b.area {
        return Ok(a.area > b.area);
    }
    a.ensure_cell_witness()?;
    b.ensure_cell_witness()?;
    Ok(a.cell.witness < b.cell.witness)
}

/// The regions as a report lists them.
///
/// `cells` are the listed cells, in their final order and with their final indices.
/// `key_of_cell[i]` names the region of `cells[i]`, and `candidates` holds one entry for every
/// region under the same names. `edges` are the real edges, their cells given as places in
/// `cells`. Returns the regions in order of the witness of their largest cell, and the place of
/// every key in that order.
fn list_regions(
    scoring: &Scoring,
    ids: &[String],
    cells: &[TuneCell2D],
    key_of_cell: &[usize],
    mut candidates: Vec<Candidate>,
    edges: &[RealEdge],
) -> Result<(Vec<TuneRegion2D>, BTreeMap<usize, usize>), CoreError> {
    let internal = |message: &str| CoreError::Internal(message.to_string());
    candidates.sort_by_key(|c| c.cell.witness);
    let index_of_key: BTreeMap<usize, usize> = candidates
        .iter()
        .enumerate()
        .map(|(index, c)| (c.key, index))
        .collect();
    if index_of_key.len() != candidates.len() {
        return Err(internal("two regions go by one name"));
    }
    let region_of = |cell: usize| -> Result<usize, CoreError> {
        key_of_cell
            .get(cell)
            .and_then(|key| index_of_key.get(key))
            .copied()
            .ok_or_else(|| internal("a listed cell is in no region"))
    };

    let mut members: Vec<Vec<usize>> = vec![Vec::new(); candidates.len()];
    for cell in 0..cells.len() {
        members[region_of(cell)?].push(cell);
    }

    // What separates each pair of neighboring regions. Every record has one class throughout a
    // region, so every edge two regions share names the same records with the same classes.
    let mut between: BTreeMap<(usize, usize), (usize, u64, Vec<ClassChange>)> = BTreeMap::new();
    for edge in edges {
        let (ra, rb) = (region_of(edge.a)?, region_of(edge.b)?);
        if ra == rb {
            return Err(internal(
                "a record changes class across an edge inside one region",
            ));
        }
        if edge.total_changes == 0 || edge.changes.is_empty() {
            return Err(internal("an edge between two regions changes no record"));
        }
        let forward = edge.changes.clone();
        let backward: Vec<ClassChange> = forward
            .iter()
            .map(|c| ClassChange {
                record: c.record,
                below: c.above,
                above: c.below,
            })
            .collect();
        for (pair, total, digest, changes) in [
            ((ra, rb), edge.total_changes, edge.forward_digest, forward),
            ((rb, ra), edge.total_changes, edge.backward_digest, backward),
        ] {
            match between.get(&pair) {
                None => {
                    between.insert(pair, (total, digest, changes));
                }
                Some((held_total, held_digest, held_changes))
                    if *held_total == total
                        && *held_digest == digest
                        && *held_changes == changes => {}
                Some(_) => {
                    return Err(internal(
                        "two edges between the same two regions change different records",
                    ))
                }
            }
        }
    }

    let mut regions = Vec::with_capacity(candidates.len());
    for (index, candidate) in candidates.into_iter().enumerate() {
        if members[index].len() != candidate.pieces {
            return Err(internal(
                "a region does not have as many listed cells as pieces",
            ));
        }
        let mut largest_cell = candidate.cell;
        largest_cell.index = cells
            .binary_search_by_key(&largest_cell.witness, |c| c.witness)
            .map_err(|_| internal("the largest cell of a region is not among the listed cells"))?;
        let boundaries = between
            .range((index, 0)..=(index, usize::MAX))
            .map(
                |((_, neighbor), (total, _digest, changes))| RegionBoundary2D {
                    neighbor: *neighbor,
                    changes_count: *total,
                    changes: changes
                        .iter()
                        .map(|c| RegionChange2D {
                            id: ids[c.record].clone(),
                            from: c.below.name(),
                            to: c.above.name(),
                        })
                        .collect(),
                },
            )
            .collect();
        regions.push(TuneRegion2D {
            index,
            area_fraction: candidate.area.checked_div(scoring.total_area)?,
            area: candidate.area,
            pieces: candidate.pieces,
            largest_cell,
            margin: candidate.margin,
            witness: candidate.witness,
            feasible: candidate.feasible,
            cells: std::mem::take(&mut members[index]),
            boundaries,
        });
    }
    Ok((regions, index_of_key))
}

/// The selection made with every cell in hand: `placed` in increasing order of witness, with the
/// region of every cell and the real edges found by the caller. `tune_2d` does not use it. The
/// two retained paths do, each with its own way of finding the regions, so that a test can
/// compare three.
fn select_among_all(
    scoring: &Scoring,
    ids: &[String],
    placed: Vec<(Point2D, Polygon)>,
    tuples: Vec<Tuple>,
    key_of_cell: &[usize],
    edges: &[RealEdge],
) -> Result<Selection, CoreError> {
    let objective = scoring.objective;
    let mut cells: Vec<TuneCell2D> = Vec::with_capacity(placed.len());
    for (idx, ((witness, polygon), tuple)) in placed.into_iter().zip(tuples).enumerate() {
        cells.push(scoring.cell(idx, witness, polygon, tuple)?);
    }

    // One candidate for every region, from the cells that carry its key.
    let mut by_key: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (cell, key) in key_of_cell.iter().enumerate() {
        by_key.entry(*key).or_default().push(cell);
    }
    let mut candidates: Vec<Candidate> = Vec::with_capacity(by_key.len());
    let mut wide_sums = 0usize;
    let mut region_feasible_by_key: BTreeMap<usize, bool> = BTreeMap::new();
    for (order, (key, members)) in by_key.iter().enumerate() {
        let mut area = WideSum::new();
        let mut largest = &cells[members[0]];
        let mut member_polys = Vec::with_capacity(members.len());
        for &m in members {
            let cell = &cells[m];
            if (
                cell.tp,
                cell.fp,
                cell.tn,
                cell.fn_count,
                cell.unresolved,
                cell.outside_scope,
            ) != (
                largest.tp,
                largest.fp,
                largest.tn,
                largest.fn_count,
                largest.unresolved,
                largest.outside_scope,
            ) {
                return Err(CoreError::Internal(
                    "two cells of one region have different counts".to_string(),
                ));
            }
            area.add_wide(&cell.area);
            member_polys.push(cell.polygon.clone());
            if cell.area > largest.area
                || (cell.area == largest.area && cell.witness < largest.witness)
            {
                largest = cell;
            }
        }
        wide_sums += area.is_wide() as usize;
        let rm = region_max_margin(
            &member_polys,
            scoring.x_lo,
            scoring.x_hi,
            scoring.y_lo,
            scoring.y_hi,
        )?;
        let feasible = largest.feasible
            && scoring
                .constraints
                .min_margin
                .is_none_or(|floor| rm.margin >= floor);
        region_feasible_by_key.insert(*key, feasible);
        candidates.push(Candidate {
            key: *key,
            order,
            cell: largest.clone(),
            cell_witness_ready: true,
            cell_finalized: true,
            area: area.total(),
            pieces: members.len(),
            margin: rm.margin,
            witness: rm.witness,
            feasible,
        });
    }

    let best = candidates
        .iter()
        .filter(|c| c.feasible)
        .min_by(|a, b| compare_region_candidates(a, b, objective))
        .cloned();
    // The plateau: every cell of a feasible region with the best objective value, summed as M5 summed it.
    let (optimal_area_fraction, optimal_cells_count) = match &best {
        None => (Rational::ZERO, 0),
        Some(b) => {
            let opt_areas: Vec<Rational> = cells
                .iter()
                .enumerate()
                .filter(|(idx, c)| {
                    region_feasible_by_key
                        .get(&key_of_cell[*idx])
                        .copied()
                        .unwrap_or(false)
                        && compare_objective_2d(c, &b.cell, objective) == Ordering::Equal
                })
                .map(|(_, c)| {
                    c.area
                        .to_rational()
                        .ok_or(CoreError::Rational(RationalError::Overflow))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let count = opt_areas.len();
            let area_sum = checked_sum_balanced(&opt_areas)?;
            (area_sum.checked_div(scoring.total_area)?, count)
        }
    };
    let optimal_regions_count = match &best {
        None => 0,
        Some(b) => candidates
            .iter()
            .filter(|c| {
                c.feasible && compare_objective_2d(&c.cell, &b.cell, objective) == Ordering::Equal
            })
            .count(),
    };

    // The largest region at every (FPR, Recall) point, and of those the points no other dominates.
    let mut by_point: BTreeMap<(Rational, Rational), &Candidate> = BTreeMap::new();
    for candidate in &candidates {
        if let (Some(fpr), Some(recall)) = (candidate.cell.fpr, candidate.cell.recall) {
            let replace = match by_point.get(&(fpr, recall)) {
                None => true,
                Some(held) => larger_region(candidate, held),
            };
            if replace {
                by_point.insert((fpr, recall), candidate);
            }
        }
    }
    let points: Vec<((Rational, Rational), &Candidate)> = by_point.into_iter().collect();
    let mut frontier_keys: Vec<usize> = Vec::new();
    for ((cf, cr), candidate) in &points {
        let dominated = points
            .iter()
            .any(|((of, or), _)| of <= cf && or >= cr && (of < cf || or > cr));
        if !dominated {
            frontier_keys.push(candidate.key);
        }
    }

    let regions_count = candidates.len();
    let best_key = best.map(|b| b.key);
    let (regions, index_of_key) =
        list_regions(scoring, ids, &cells, key_of_cell, candidates, edges)?;
    let region_by_key = |key: usize| -> &TuneRegion2D { &regions[index_of_key[&key]] };
    let best_region = best_key.map(|key| region_by_key(key).clone());
    let pareto_frontier: Vec<TuneCell2D> = frontier_keys
        .into_iter()
        .map(|key| region_by_key(key).largest_cell.clone())
        .collect();

    Ok(Selection {
        cells_count: cells.len(),
        cells_listed: true,
        cells,
        best: best_region.as_ref().map(|r| r.largest_cell.clone()),
        optimal_area_fraction: optimal_area_fraction.into(),
        optimal_cells_count,
        regions_count,
        regions,
        best_region,
        optimal_regions_count,
        pareto_frontier,
        wide_sums,
    })
}

/// The selection made as the sweep goes. It takes every cell for the plateau and for the list,
/// and every region once the sweep has completed it. It keeps the best region, the largest
/// region at every `(FPR, Recall)` point that no point seen so far dominates, the exact area
/// and the number of the cells that share the best objective value, and the cells and regions
/// themselves while the cells are few enough to list.
struct Collector<'a> {
    scoring: &'a Scoring<'a>,
    max_listed: usize,
    count: usize,
    /// The cells, each under the number the sweep gave it, while they are few enough to list.
    listed: Option<Vec<(usize, TuneCell2D)>>,
    /// The area of the regions with the best objective value, and how many cells they hold. The
    /// sum cannot overflow, so neither the order of the regions nor a plateau that a better region
    /// replaces can make it fail.
    optimal_area: WideSum,
    optimal_count: usize,
    regions: usize,
    /// The regions while the cells are few enough to list.
    listed_regions: Option<Vec<Candidate>>,
    best: Option<Candidate>,
    /// How many regions have the objective value of `best`.
    optimal_regions: usize,
    /// The points no other point seen so far dominates, each with its largest region. In order
    /// of FPR their recall rises.
    by_point: BTreeMap<(Rational, Rational), Candidate>,
    /// How many region areas went on in wide integers.
    wide_region_sums: usize,
}

impl<'a> Collector<'a> {
    fn new(scoring: &'a Scoring<'a>, max_listed: usize) -> Self {
        Collector {
            scoring,
            max_listed,
            count: 0,
            listed: Some(Vec::new()),
            optimal_area: WideSum::new(),
            optimal_count: 0,
            regions: 0,
            listed_regions: Some(Vec::new()),
            best: None,
            optimal_regions: 0,
            by_point: BTreeMap::new(),
            wide_region_sums: 0,
        }
    }

    /// Whether the cells are still few enough to list.
    fn listing(&self) -> bool {
        self.listed.is_some()
    }

    /// Whether the next cell passed to `add_cell` will be retained in `self.listed`.
    fn will_list_next(&self) -> bool {
        self.listed.is_some() && self.count < self.max_listed
    }

    /// Offers a region for the frontier. A point that another point dominates is not kept, and
    /// cannot come back: whatever replaces the point that dominates it dominates it too.
    fn offer_point(
        &mut self,
        candidate: &mut Candidate,
        fpr: Rational,
        recall: Rational,
    ) -> Result<(), CoreError> {
        if let Some(held) = self.by_point.get_mut(&(fpr, recall)) {
            if larger_region_lazy(candidate, held)? {
                *held = candidate.clone();
            }
            return Ok(());
        }
        // Recall is at most one, so this is the last held point whose FPR is not above `fpr`.
        if let Some((&(f, r), _)) = self.by_point.range(..=(fpr, Rational::ONE)).next_back() {
            if r >= recall {
                return Ok(());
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
        self.by_point.insert((fpr, recall), candidate.clone());
        Ok(())
    }

    /// Takes a cell the sweep line has left: `id` is the number the sweep gave it.
    fn add_cell(&mut self, id: usize, cell: &TuneCell2D) {
        self.count += 1;
        if self.count > self.max_listed {
            self.listed = None;
            self.listed_regions = None;
        } else if let Some(listed) = &mut self.listed {
            listed.push((id, cell.clone()));
        }
    }

    /// Takes a region the sweep has completed.
    fn add_region(&mut self, region: ClosedRegion) -> Result<(), CoreError> {
        // The largest cell was scored when the sweep line left it, with the counts every cell of
        // the region has. It is the region scored, and nothing is computed again here.
        let scored = &region.largest.cell;
        let counts = [
            scored.tp,
            scored.fp,
            scored.tn,
            scored.fn_count,
            scored.unresolved,
            scored.outside_scope,
        ];
        let t = &region.tuple.0;
        if counts != [t[TP], t[FP], t[TN], t[FN], t[UNRESOLVED], t[OUTSIDE_SCOPE]] {
            return Err(CoreError::Internal(
                "the largest cell of a region was scored with other counts than the region's"
                    .to_string(),
            ));
        }
        let order = self.regions;
        self.regions += 1;
        self.wide_region_sums += region.area.is_wide() as usize;
        let objective = self.scoring.objective;
        let min_margin = self.scoring.constraints.min_margin;
        let cell_feasible = scored.feasible;

        // Always compute exact region margin when listing regions; when unlisted (>2048 cells),
        // skip both the bbox upper bound and the exact LP on regions that cannot be feasible,
        // beat the current best, or join the optimal plateau.
        let need_margin = if self.listing() {
            true
        } else if !cell_feasible {
            false
        } else {
            let bbox_ub_ge = |threshold: &WideRational| -> Result<bool, CoreError> {
                if region.pieces > 1 {
                    return Ok(true);
                }
                let ub = cell_bbox_margin_upper_bound(
                    &scored.polygon,
                    self.scoring.x_lo,
                    self.scoring.x_hi,
                    self.scoring.y_lo,
                    self.scoring.y_hi,
                )?;
                Ok(&ub >= threshold)
            };
            match &self.best {
                None => match min_margin {
                    Some(floor) => bbox_ub_ge(&WideRational::from_rational(floor))?,
                    None => true,
                },
                Some(best) => match compare_objective_2d(scored, &best.cell, objective) {
                    Ordering::Greater => false,
                    Ordering::Less => match min_margin {
                        Some(floor) => bbox_ub_ge(&WideRational::from_rational(floor))?,
                        None => true,
                    },
                    Ordering::Equal => match min_margin {
                        Some(floor) => bbox_ub_ge(&WideRational::from_rational(floor))?,
                        None => bbox_ub_ge(&best.margin)?,
                    },
                },
            }
        };

        let (margin, witness, feasible) = if need_margin {
            let rm = if region.pieces == 1 {
                region_max_margin(
                    std::slice::from_ref(&scored.polygon),
                    self.scoring.x_lo,
                    self.scoring.x_hi,
                    self.scoring.y_lo,
                    self.scoring.y_hi,
                )?
            } else {
                region_max_margin(
                    &region.polygons,
                    self.scoring.x_lo,
                    self.scoring.x_hi,
                    self.scoring.y_lo,
                    self.scoring.y_hi,
                )?
            };
            let feas = cell_feasible && min_margin.is_none_or(|floor| rm.margin >= floor);
            (rm.margin, rm.witness, feas)
        } else {
            // Skipped LP only when unlisted and either infeasible or cannot win on margin.
            let feas = cell_feasible && min_margin.is_none();
            (WideRational::zero(), scored.witness, feas)
        };

        let mut candidate = Candidate {
            key: region.key,
            order,
            cell: region.largest.cell,
            cell_witness_ready: region.largest.witness_ready,
            cell_finalized: region.largest.finalized,
            area: region.area.total(),
            pieces: region.pieces,
            margin,
            witness,
            feasible,
        };

        if candidate.feasible {
            let against_best = match &self.best {
                None => Ordering::Less,
                Some(best) => compare_objective_2d(&candidate.cell, &best.cell, objective),
            };
            match against_best {
                Ordering::Less => {
                    self.optimal_regions = 1;
                    self.optimal_area = WideSum::new();
                    self.optimal_area.absorb(&region.area);
                    self.optimal_count = region.pieces;
                }
                Ordering::Equal => {
                    self.optimal_regions += 1;
                    self.optimal_area.absorb(&region.area);
                    self.optimal_count += region.pieces;
                }
                Ordering::Greater => {}
            }
            let better = match &mut self.best {
                None => true,
                Some(best) => {
                    compare_region_candidates_lazy(&mut candidate, best, objective)?
                        == Ordering::Less
                }
            };
            if better {
                debug_assert!(
                    need_margin,
                    "best candidate must have exact margin and witness"
                );
                self.best = Some(candidate.clone());
            }
        }

        if let (Some(fpr), Some(recall)) = (candidate.cell.fpr, candidate.cell.recall) {
            self.offer_point(&mut candidate, fpr, recall)?;
        }
        if let Some(listed) = &mut self.listed_regions {
            listed.push(candidate);
        }
        Ok(())
    }

    /// Ends the selection. `tracker` tells which region each listed cell ended in, and `edges`
    /// are the real edges, their cells under the numbers the sweep gave them.
    fn finish(
        mut self,
        ids: &[String],
        tracker: &mut RegionTracker,
        edges: Option<Vec<RealEdge>>,
    ) -> Result<Selection, CoreError> {
        let internal = |message: &str| CoreError::Internal(message.to_string());
        // The points in order of FPR, the highest recall first where two share an FPR. A point is
        // on the frontier when its recall is above that of every point before it. Dominated
        // points were dropped as the regions arrived, so this keeps every point that is left.
        let mut frontier: Vec<Candidate> = Vec::new();
        let mut points: Vec<Candidate> = std::mem::take(&mut self.by_point).into_values().collect();
        for point in &mut points {
            point.finalize_cell(self.scoring)?;
        }
        points.sort_by(|a, b| {
            (a.cell.fpr, b.cell.recall, a.cell.witness).cmp(&(
                b.cell.fpr,
                a.cell.recall,
                b.cell.witness,
            ))
        });
        let mut highest_recall: Option<Rational> = None;
        for point in points {
            if point.cell.recall > highest_recall {
                highest_recall = point.cell.recall;
                frontier.push(point);
            }
        }

        let optimal_area_fraction = self
            .optimal_area
            .total()
            .checked_div(self.scoring.total_area)?;
        let wide_sums = self.optimal_area.is_wide() as usize + self.wide_region_sums;

        // With the cells listed, a cell's index is its place in the order of witnesses, and the
        // regions are listed with their cells and their boundaries.
        let listed = match (self.listed.take(), self.listed_regions.take(), edges) {
            (Some(cells), Some(candidates), Some(edges)) => Some((cells, candidates, edges)),
            (None, None, _) => None,
            _ => return Err(internal("the cells are listed and the regions are not")),
        };
        let (cells, regions, best_region, pareto_frontier) = match listed {
            None => {
                let best_region = match &mut self.best {
                    None => None,
                    Some(best) => Some(best.unlisted(self.scoring)?),
                };
                let cells_of_frontier = frontier.into_iter().map(|c| c.cell).collect();
                (Vec::new(), Vec::new(), best_region, cells_of_frontier)
            }
            Some((mut listed, candidates, edges)) => {
                listed.sort_by_key(|(_, cell)| cell.witness);
                let mut place_of: BTreeMap<usize, usize> = BTreeMap::new();
                let mut cells = Vec::with_capacity(listed.len());
                let mut key_of_cell = Vec::with_capacity(listed.len());
                for (index, (id, mut cell)) in listed.into_iter().enumerate() {
                    cell.index = index;
                    place_of.insert(id, index);
                    key_of_cell.push(tracker.region_key(id)?);
                    cells.push(cell);
                }
                let place = |id: usize| -> Result<usize, CoreError> {
                    place_of
                        .get(&id)
                        .copied()
                        .ok_or_else(|| internal("an edge names a cell that is not listed"))
                };
                let mut placed_edges = Vec::with_capacity(edges.len());
                for edge in edges {
                    placed_edges.push(RealEdge {
                        a: place(edge.a)?,
                        b: place(edge.b)?,
                        total_changes: edge.total_changes,
                        forward_digest: edge.forward_digest,
                        backward_digest: edge.backward_digest,
                        changes: edge.changes,
                    });
                }
                let (regions, index_of_key) = list_regions(
                    self.scoring,
                    ids,
                    &cells,
                    &key_of_cell,
                    candidates,
                    &placed_edges,
                )?;
                let region_by_key = |key: usize| -> Result<&TuneRegion2D, CoreError> {
                    index_of_key
                        .get(&key)
                        .map(|index| &regions[*index])
                        .ok_or_else(|| internal("a chosen region is not among the listed regions"))
                };
                let best_region = match &self.best {
                    None => None,
                    Some(best) => Some(region_by_key(best.key)?.clone()),
                };
                let mut cells_of_frontier = Vec::with_capacity(frontier.len());
                for candidate in &frontier {
                    cells_of_frontier.push(region_by_key(candidate.key)?.largest_cell.clone());
                }
                (cells, regions, best_region, cells_of_frontier)
            }
        };

        Ok(Selection {
            cells_count: self.count,
            cells_listed: self.count <= self.max_listed,
            cells,
            best: best_region.as_ref().map(|r| r.largest_cell.clone()),
            optimal_area_fraction,
            optimal_cells_count: self.optimal_count,
            regions_count: self.regions,
            regions,
            best_region,
            optimal_regions_count: self.optimal_regions,
            pareto_frontier,
            wide_sums,
        })
    }
}

/// What `tune_2d` makes of the sweep. Each cell is scored and offered to the selection, and the
/// tracker joins the cells into regions, which are offered too as the sweep completes them.
struct RegionSink<'a> {
    scoring: &'a Scoring<'a>,
    tracker: RegionTracker,
    collector: Collector<'a>,
    /// Per-border record cap applied directly as edges arrive (`None` = unlimited).
    max_border_records: Option<usize>,
    /// The real edges while the cells are few enough to list, their cells under the numbers the
    /// sweep gave them.
    edges: Option<Vec<RealEdge>>,
}

impl<'a> RegionSink<'a> {
    #[cfg(test)]
    fn new(scoring: &'a Scoring<'a>, max_listed: usize) -> Self {
        Self::with_border_limit(scoring, max_listed, Some(DEFAULT_MAX_BORDER_RECORDS))
    }

    fn with_border_limit(
        scoring: &'a Scoring<'a>,
        max_listed: usize,
        max_border_records: Option<usize>,
    ) -> Self {
        RegionSink {
            scoring,
            tracker: RegionTracker::new(),
            collector: Collector::new(scoring, max_listed),
            max_border_records,
            edges: Some(Vec::new()),
        }
    }

    fn finish(
        mut self,
        ids: &[String],
        counters: &mut TuneCounters2D,
    ) -> Result<Selection, CoreError> {
        self.tracker.finish()?;
        counters.regions = self.tracker.counts.regions;
        counters.phantom_edges = self.tracker.counts.phantom_edges;
        counters.peak_open_regions = self.tracker.counts.peak_open_regions;
        self.collector.finish(ids, &mut self.tracker, self.edges)
    }
}

impl SweepSink for RegionSink<'_> {
    fn open(&mut self, id: usize) -> Result<(), CoreError> {
        self.tracker.open(id)
    }

    fn edge(
        &mut self,
        below: usize,
        above: usize,
        changes: &[ClassChange],
    ) -> Result<(), CoreError> {
        self.tracker.edge(below, above, !changes.is_empty())?;
        if !changes.is_empty() {
            if let Some(edges) = &mut self.edges {
                edges.push(RealEdge::from_changes(
                    below,
                    above,
                    changes,
                    self.max_border_records,
                ));
            }
        }
        Ok(())
    }

    fn needs_edge_changes(&self) -> bool {
        self.edges.is_some()
    }

    fn edge_flag(&mut self, below: usize, above: usize, real: bool) -> Result<(), CoreError> {
        self.tracker.edge(below, above, real)
    }

    fn cell(&mut self, id: usize, polygon: Polygon, tuple: Tuple) -> Result<(), CoreError> {
        let area = polygon.wide_area()?;
        self.cell_with_area(id, polygon, area, tuple)
    }

    fn cell_with_area(
        &mut self,
        id: usize,
        polygon: Polygon,
        area: WideRational,
        tuple: Tuple,
    ) -> Result<(), CoreError> {
        let will_list = self.collector.will_list_next();
        let cell = if will_list {
            let witness = polygon.interior_witness()?;
            self.scoring
                .cell_with_area(id, witness, polygon, area, tuple)?
        } else {
            self.scoring
                .cell_unlisted_with_area(id, polygon, area, tuple)?
        };
        self.collector.add_cell(id, &cell);
        if !self.collector.listing() && self.edges.is_some() {
            // Nothing will be listed: the real edges and the names of the finished regions were
            // kept for the listing only.
            self.edges = None;
            self.tracker.forget_finished();
        }
        if let Some(region) = self.tracker.close(
            Piece {
                id,
                cell,
                witness_ready: will_list,
                finalized: will_list,
            },
            tuple,
        )? {
            self.collector.add_region(region)?;
        }
        Ok(())
    }
}

/// The least index among the cells joined with `cell` in a plain union-find forest.
fn least_of(parent: &mut [usize], cell: usize) -> usize {
    let mut root = cell;
    while parent[root] != root {
        root = parent[root];
    }
    let mut at = cell;
    while parent[at] != root {
        let next = parent[at];
        parent[at] = root;
        at = next;
    }
    root
}

/// Joins two cells, keeping the lesser index as the name of the set.
fn join(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (least_of(parent, a), least_of(parent, b));
    if ra != rb {
        parent[ra.max(rb)] = ra.min(rb);
    }
}

/// The regions read from the dual graph and the owner entries: two cells are joined across
/// every shared edge that no owner entry covers. This is the way the retained walk finds them.
/// Returns the name of every cell's region, the real edges and the number of phantom edges.
fn regions_by_owner_entries(
    corpus: &Corpus,
    cells: &[(Point2D, Polygon)],
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
    max_border_records: Option<usize>,
) -> Result<(Vec<usize>, Vec<RealEdge>, usize), CoreError> {
    let owners = owner_entries(&corpus.class_edges, &|line, p| Ok(line.position(p)))?;
    let mut parent: Vec<usize> = (0..cells.len()).collect();
    let mut real = Vec::new();
    let mut phantom = 0usize;
    for edge in dual_graph(cells, x_lo, x_hi, y_lo, y_hi)? {
        let (line, left_is_positive) = CanonicalLine::from_directed_edge(edge.lo, edge.hi)?
            .ok_or_else(|| CoreError::Internal("a shared cell edge has no length".to_string()))?;
        let (p, q) = (line.position(edge.lo), line.position(edge.hi));
        let (lo, hi) = (p.min(q), p.max(q));
        let (negative, positive) = if left_is_positive {
            (edge.right, edge.left)
        } else {
            (edge.left, edge.right)
        };
        let changes: Vec<ClassChange> = owners
            .get(&line)
            .map(|entries| entries.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter(|entry| entry.lo <= lo && hi <= entry.hi)
            .map(|entry| ClassChange {
                record: entry.record,
                below: entry.neg,
                above: entry.pos,
            })
            .collect();
        if changes.is_empty() {
            phantom += 1;
            join(&mut parent, negative, positive);
        } else {
            real.push(RealEdge::from_changes(
                negative,
                positive,
                &changes,
                max_border_records,
            ));
        }
    }
    let keys = (0..cells.len()).map(|c| least_of(&mut parent, c)).collect();
    Ok((keys, real, phantom))
}

/// The regions read from the class the point evaluator gave every record at the witness of
/// every cell, which is how the counting of M5 counts: two cells are joined across a shared edge
/// when no record's class differs between them. It uses neither owner entries nor the sweep.
/// Where a witness lies on an equality locus the point evaluator can give a class that holds on
/// that locus only, and the regions then follow the counts of this path, not those of `tune_2d`.
fn regions_by_class_vectors(
    classes: &[Vec<PredClass>],
    cells: &[(Point2D, Polygon)],
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
    max_border_records: Option<usize>,
) -> Result<(Vec<usize>, Vec<RealEdge>, usize), CoreError> {
    let records = classes.first().map_or(0, |of_cell| of_cell.len());
    let mut parent: Vec<usize> = (0..cells.len()).collect();
    let mut real = Vec::new();
    let mut phantom = 0usize;
    for edge in dual_graph(cells, x_lo, x_hi, y_lo, y_hi)? {
        let changes: Vec<ClassChange> = (0..records)
            .filter(|r| classes[edge.left][*r] != classes[edge.right][*r])
            .map(|record| ClassChange {
                record,
                below: classes[edge.left][record],
                above: classes[edge.right][record],
            })
            .collect();
        if changes.is_empty() {
            phantom += 1;
            join(&mut parent, edge.left, edge.right);
        } else {
            real.push(RealEdge::from_changes(
                edge.left,
                edge.right,
                &changes,
                max_border_records,
            ));
        }
    }
    let keys = (0..cells.len()).map(|c| least_of(&mut parent, c)).collect();
    Ok((keys, real, phantom))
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
    use crate::sweep2d::CellsOnly;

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
            ids: (0..records).map(|r| format!("r{}", r)).collect(),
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
        let (mut x_lo, mut x_hi, mut y_lo, mut y_hi) =
            (Rational::ZERO, Rational::ONE, Rational::ZERO, Rational::ONE);
        for (poly, _) in cells {
            let (a, b, c, d) = poly.bounding_box();
            if a < x_lo {
                x_lo = a;
            }
            if b > x_hi {
                x_hi = b;
            }
            if c < y_lo {
                y_lo = c;
            }
            if d > y_hi {
                y_hi = d;
            }
        }
        let scoring = Scoring {
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints: &constraints,
            total_area: Rational::ONE,
            x_lo,
            x_hi,
            y_lo,
            y_hi,
            metrics_cache: RefCell::new(HashMap::new()),
        };
        // No edge is handed over, so every cell is a region of its own.
        let mut sink = RegionSink::new(&scoring, max_listed);
        for (id, (polygon, tuple)) in cells.iter().enumerate() {
            sink.open(id)?;
            sink.cell(id, polygon.clone(), *tuple)?;
        }
        sink.finish(&[], &mut TuneCounters2D::default())
    }

    /// A strip of height one and width `numerator/denominator`, standing at `x = at`.
    fn strip(at: i128, numerator: i128, denominator: i128) -> Polygon {
        let width = Rational::new(numerator, denominator).unwrap();
        Polygon::rect(int(at), int(at).checked_add(width).unwrap(), int(0), int(1)).unwrap()
    }

    /// The scoring every selection test uses, with the area of the box given.
    fn scoring_over(constraints: &TuneConstraints, total_area: i128) -> Scoring<'_> {
        let span = total_area.max(10);
        Scoring {
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints,
            total_area: int(total_area),
            x_lo: int(0),
            x_hi: int(span),
            y_lo: int(0),
            y_hi: int(span),
            metrics_cache: RefCell::new(HashMap::new()),
        }
    }

    /// The quarter of `the_sweep_hands_over_every_edge_with_the_records_that_change_on_it`,
    /// swept into a selection: one record, positive in the lower right quarter of a box two wide
    /// and two high, negative in the other three.
    fn quarter_selected(max_listed: usize) -> (Selection, TuneCounters2D) {
        let c = corpus(
            1,
            &[x1(), y1()],
            vec![
                class_edge(0, pt(1, 0), pt(1, 1), Negative, Positive),
                class_edge(0, pt(1, 1), pt(2, 1), Negative, Positive),
            ],
        );
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 4);
        let mut sink = RegionSink::new(&scoring, max_listed);
        let mut counters = TuneCounters2D::default();
        crate::sweep2d::sweep_cells(
            &c,
            int(0),
            int(2),
            int(0),
            int(2),
            64,
            &mut counters,
            &mut sink,
        )
        .unwrap();
        let selection = sink.finish(&c.ids, &mut counters).unwrap();
        (selection, counters)
    }

    #[test]
    fn three_cells_no_record_tells_apart_are_one_region() {
        let (s, counters) = quarter_selected(64);
        assert_eq!((s.cells_count, s.regions_count), (4, 2));
        assert_eq!(
            (
                counters.regions,
                counters.phantom_edges,
                counters.dual_edges
            ),
            (2, 2, 4)
        );
        // Both regions are open at once, and no more sets of cells than the line crosses cells.
        assert!(counters.peak_open_regions >= 2);
        assert!(counters.peak_open_regions <= counters.peak_active_cells);

        // In order of witness: the three quarters where the record is negative, then its quarter.
        let (rest, quarter) = (&s.regions[0], &s.regions[1]);
        assert_eq!((rest.index, quarter.index), (0, 1));
        assert_eq!((rest.pieces, quarter.pieces), (3, 1));
        assert_eq!(
            (rest.area.clone(), quarter.area.clone()),
            (int(3).into(), int(1).into())
        );
        assert_eq!(rest.area_fraction, Rational::new(3, 4).unwrap());
        assert_eq!(quarter.area_fraction, Rational::new(1, 4).unwrap());
        // Every cell is in one of the two, and the quarter is the cell right of x = 1 below y = 1.
        let mut all: Vec<usize> = rest.cells.iter().chain(&quarter.cells).copied().collect();
        all.sort();
        assert_eq!(all, vec![0, 1, 2, 3]);
        let w = s.cells[quarter.cells[0]].witness;
        assert!(w.x > int(1) && w.y < int(1));
        // The record is truly negative, so it is a true negative outside its quarter and a
        // false positive inside.
        assert_eq!((rest.largest_cell.tn, rest.largest_cell.fp), (1, 0));
        assert_eq!((quarter.largest_cell.tn, quarter.largest_cell.fp), (0, 1));
        // Of three cells of equal area, the largest is the one with the least witness.
        assert_eq!(rest.largest_cell, s.cells[rest.cells[0]]);

        // Each lists the other, with the record and its class on either side.
        let change = |from: &'static str, to: &'static str| RegionChange2D {
            id: "r0".to_string(),
            from,
            to,
        };
        assert_eq!(
            rest.boundaries,
            vec![RegionBoundary2D {
                neighbor: 1,
                changes_count: 1,
                changes: vec![change("negative", "positive")],
            }]
        );
        assert_eq!(
            quarter.boundaries,
            vec![RegionBoundary2D {
                neighbor: 0,
                changes_count: 1,
                changes: vec![change("positive", "negative")],
            }]
        );
    }

    #[test]
    fn regions_that_are_not_listed_are_still_counted_and_chosen_among() {
        let (listed, _) = quarter_selected(64);
        let (unlisted, counters) = quarter_selected(3);
        assert!(!unlisted.cells_listed);
        assert!(unlisted.cells.is_empty() && unlisted.regions.is_empty());
        assert_eq!((unlisted.regions_count, counters.regions), (2, 2));
        assert_eq!(unlisted.optimal_regions_count, listed.optimal_regions_count);
        assert_eq!(unlisted.optimal_area_fraction, listed.optimal_area_fraction);

        // The same region is chosen, without its cells and its boundaries.
        let (a, b) = (
            listed.best_region.as_ref().unwrap(),
            unlisted.best_region.as_ref().unwrap(),
        );
        assert_eq!((&a.area, a.pieces), (&b.area, b.pieces));
        assert_eq!(
            without_index(&a.largest_cell),
            without_index(&b.largest_cell)
        );
        assert!(b.cells.is_empty() && b.boundaries.is_empty());
        assert_eq!(
            without_index(unlisted.best.as_ref().unwrap()),
            without_index(&b.largest_cell)
        );
    }

    #[test]
    fn a_region_of_several_cells_is_preferred_to_a_larger_single_cell() {
        // Three cells with the same counts. The first is two wide and alone. The other two are
        // one and a half wide each and joined by an edge on which nothing changes, so together
        // they are the larger region although neither is the largest cell.
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 5);
        let cells = [
            Polygon::rect(int(0), int(2), int(0), int(1)).unwrap(),
            strip(2, 3, 2),
            Polygon::rect(Rational::new(7, 2).unwrap(), int(5), int(0), int(1)).unwrap(),
        ];
        let mut sink = RegionSink::new(&scoring, 64);
        for id in 0..3 {
            sink.open(id).unwrap();
        }
        let change = ClassChange {
            record: 0,
            below: PredClass::Negative,
            above: PredClass::Positive,
        };
        sink.edge(0, 1, &[change]).unwrap();
        sink.edge(1, 2, &[]).unwrap();
        // One true positive and one true negative, so that the cells have a place on the frontier.
        let mut tuple = counts(1, 0, 0);
        tuple.0[TN] = 1;
        for (id, polygon) in cells.iter().enumerate() {
            sink.cell(id, polygon.clone(), tuple).unwrap();
        }
        let s = sink
            .finish(&["r0".to_string()], &mut TuneCounters2D::default())
            .unwrap();

        assert_eq!(
            (
                s.regions_count,
                s.optimal_regions_count,
                s.optimal_cells_count
            ),
            (2, 2, 3)
        );
        let best = s.best_region.as_ref().unwrap();
        assert_eq!((best.pieces, best.area.clone()), (2, int(3).into()));
        assert_eq!(best.cells, vec![1, 2]);
        // The cell reported as best is the largest cell of that region, not the largest cell.
        assert_eq!(s.best.as_ref().unwrap().index, 1);
        assert_eq!(s.best.as_ref().unwrap().area, Rational::new(3, 2).unwrap());
        // The frontier has one point, and keeps the larger region there too.
        assert_eq!(s.pareto_frontier.len(), 1);
        assert_eq!(s.pareto_frontier[0].index, 1);
    }

    #[test]
    fn a_region_whose_area_does_not_fit_i128_is_summed_exactly_and_counted() {
        // Two strips whose areas have denominators too large to add within i128, joined by an
        // edge on which nothing changes: one region, with an area that needs wide integers.
        let (p, q) = (
            18_446_744_073_709_551_557i128,
            18_446_744_073_709_551_533i128,
        );
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 1);
        for max_listed in [0, usize::MAX] {
            let mut sink = RegionSink::new(&scoring, max_listed);
            sink.open(0).unwrap();
            sink.open(1).unwrap();
            sink.edge(0, 1, &[]).unwrap();
            sink.cell(0, strip(0, 1, p), counts(1, 1, 0)).unwrap();
            sink.cell(1, strip(1, 1, q), counts(1, 1, 0)).unwrap();
            let s = sink.finish(&[], &mut TuneCounters2D::default()).unwrap();

            assert_eq!((s.regions_count, s.optimal_regions_count), (1, 1));
            let region = s.best_region.as_ref().unwrap();
            assert_eq!(region.pieces, 2);
            assert_eq!(region.area.to_rational(), None);
            assert_eq!(
                region.area.to_exact_string(),
                "36893488147419103090/340282366920938460843936948965011886881"
            );
            // The plateau is the same two cells, and the area of the region is a second sum
            // that went on in wide integers.
            assert_eq!(s.optimal_area_fraction, region.area_fraction);
            assert_eq!(s.wide_sums, 2);
        }
    }

    #[test]
    fn a_cell_of_an_unlisted_report_carries_the_number_the_sweep_gave_it() {
        // Two cells, each a region of its own. Cell 0 opens first, stands to the right and is
        // the wider; cell 1 opens second, stands to the left and closes first. So for cell 0 the
        // number the sweep gave it (0), its place among the witnesses (1) and the place of its
        // region in the order of completion (1) are told apart.
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 3);
        let run = |max_listed: usize| {
            let mut sink = RegionSink::new(&scoring, max_listed);
            sink.open(0).unwrap();
            sink.open(1).unwrap();
            let change = ClassChange {
                record: 0,
                below: PredClass::Negative,
                above: PredClass::Positive,
            };
            sink.edge(1, 0, &[change]).unwrap();
            sink.cell(1, rect(0, 1, 0, 1), counts(1, 0, 0)).unwrap();
            sink.cell(0, rect(1, 3, 0, 1), counts(1, 0, 0)).unwrap();
            sink.finish(&["r0".to_string()], &mut TuneCounters2D::default())
                .unwrap()
        };
        // Listed: the cell's place among the witnesses, and its region's place in that order.
        let listed = run(64);
        assert_eq!(listed.best.as_ref().unwrap().index, 1);
        assert_eq!(listed.best_region.as_ref().unwrap().index, 1);
        // Not listed: the number the cell was opened under, and the place of its region in the
        // order in which the regions were completed.
        let unlisted = run(1);
        assert!(!unlisted.cells_listed);
        assert_eq!(unlisted.best.as_ref().unwrap().index, 0);
        let region = unlisted.best_region.as_ref().unwrap();
        assert_eq!((region.index, region.largest_cell.index), (1, 0));
        assert_eq!(
            without_index(unlisted.best.as_ref().unwrap()),
            without_index(listed.best.as_ref().unwrap())
        );

        // The numbers the other way round: the wider cell opens second. Its number is then 1,
        // which a cell that had lost its number on the way to the report would not carry.
        let mut sink = RegionSink::new(&scoring, 1);
        sink.open(0).unwrap();
        sink.open(1).unwrap();
        let change = ClassChange {
            record: 0,
            below: PredClass::Negative,
            above: PredClass::Positive,
        };
        sink.edge(0, 1, &[change]).unwrap();
        sink.cell(0, rect(0, 1, 0, 1), counts(1, 0, 0)).unwrap();
        sink.cell(1, rect(1, 3, 0, 1), counts(1, 0, 0)).unwrap();
        let swapped = sink
            .finish(&["r0".to_string()], &mut TuneCounters2D::default())
            .unwrap();
        assert!(!swapped.cells_listed);
        assert_eq!(swapped.best.as_ref().unwrap().index, 1);
        let region = swapped.best_region.as_ref().unwrap();
        assert_eq!((region.index, region.largest_cell.index), (1, 1));
    }

    #[test]
    fn regions_that_tie_on_objective_and_area_are_told_apart_by_their_counts() {
        // With both costs at zero every region costs nothing, and every cell here has the same
        // area. What is left is the rest of the order: fewer false positives, then more true
        // positives, then the lesser witness.
        let constraints = TuneConstraints::default();
        let scoring = Scoring {
            objective: TuneObjective::Cost,
            fp_cost: Rational::ZERO,
            fn_cost: Rational::ZERO,
            constraints: &constraints,
            total_area: int(8),
            x_lo: int(0),
            x_hi: int(8),
            y_lo: int(0),
            y_hi: int(1),
            metrics_cache: RefCell::new(HashMap::new()),
        };
        // (false positives, true positives) of the cell standing at x = 0, 1, 2, ...
        let best_of = |cells: &[(usize, usize)]| -> TuneCell2D {
            let mut sink = RegionSink::new(&scoring, 64);
            for (id, (fp, tp)) in cells.iter().enumerate() {
                sink.open(id).unwrap();
                let at = id as i128;
                sink.cell(id, rect(at, at + 1, 0, 1), counts(*tp, *fp, 0))
                    .unwrap();
            }
            let s = sink.finish(&[], &mut TuneCounters2D::default()).unwrap();
            assert_eq!(s.optimal_regions_count, cells.len());
            s.best.unwrap()
        };
        // Fewer false positives first, wherever the cell stands.
        assert_eq!(best_of(&[(2, 2), (0, 0), (2, 1)]).index, 1);
        assert_eq!(best_of(&[(0, 0), (2, 2), (2, 1)]).index, 0);
        // As many false positives: more true positives.
        assert_eq!(best_of(&[(0, 0), (0, 1), (2, 2)]).index, 1);
        assert_eq!(best_of(&[(0, 1), (0, 0), (2, 2)]).index, 0);
        // The same counts: the lesser witness, which is the leftmost cell.
        assert_eq!(best_of(&[(2, 1), (0, 1), (0, 1)]).index, 1);
    }

    #[test]
    fn past_the_listing_limit_the_selection_keeps_no_edge_and_no_region_name() {
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 2);
        let mut sink = RegionSink::new(&scoring, 1);
        sink.open(0).unwrap();
        sink.open(1).unwrap();
        let change = ClassChange {
            record: 0,
            below: PredClass::Negative,
            above: PredClass::Positive,
        };
        sink.edge(0, 1, &[change]).unwrap();
        // One cell is within the limit of one: the edge and the names are still held.
        sink.cell(0, rect(0, 1, 0, 1), counts(1, 0, 0)).unwrap();
        assert_eq!(sink.edges.as_ref().map(|edges| edges.len()), Some(1));
        assert_eq!(sink.tracker.region_key(0).unwrap(), 0);
        // The second cell is past it. Nothing will be listed, and what was held for the
        // listing is let go.
        sink.cell(1, rect(1, 2, 0, 1), counts(1, 0, 0)).unwrap();
        assert!(sink.edges.is_none());
        assert_eq!(
            internal_error(sink.tracker.region_key(0)),
            "the regions handed over were forgotten"
        );
    }

    #[test]
    fn a_sweep_that_ends_with_a_cell_open_is_an_error_at_the_selection() {
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 2);
        let mut sink = RegionSink::new(&scoring, 64);
        sink.open(0).unwrap();
        sink.open(1).unwrap();
        sink.cell(0, rect(0, 1, 0, 1), counts(1, 0, 0)).unwrap();
        assert_eq!(
            internal_error(sink.finish(&[], &mut TuneCounters2D::default())),
            "the sweep ended with a region still open"
        );
    }

    #[test]
    fn a_cell_is_scored_once_whether_or_not_it_is_a_region_by_itself() {
        // Three cells that are each a region, then the quarter, whose three negative cells are
        // one region. Scoring a cell computes its area and every metric in exact arithmetic, so
        // a region handed over must reuse the score of its largest cell.
        let cells = vec![
            (rect(0, 1, 0, 1), counts(1, 0, 0)),
            (rect(1, 2, 0, 1), counts(0, 1, 0)),
            (rect(2, 3, 0, 1), counts(0, 0, 1)),
        ];
        let before = SCORINGS.with(|n| n.get());
        let selection = selected(&cells, 10).unwrap();
        assert_eq!((selection.cells_count, selection.regions_count), (3, 3));
        assert_eq!(SCORINGS.with(|n| n.get()) - before, 3);

        let before = SCORINGS.with(|n| n.get());
        let (selection, _) = quarter_selected(10);
        assert_eq!((selection.cells_count, selection.regions_count), (4, 2));
        assert_eq!(SCORINGS.with(|n| n.get()) - before, 4);
    }

    #[test]
    fn a_region_whose_largest_cell_was_scored_with_other_counts_is_an_error() {
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 1);
        let polygon = rect(0, 1, 0, 1);
        let region = |scored_with: Tuple, tuple: Tuple| {
            let cell = scoring
                .cell(0, polygon.centroid().unwrap(), polygon.clone(), scored_with)
                .unwrap();
            let mut area = WideSum::new();
            area.add_wide(&cell.area);
            ClosedRegion {
                key: 0,
                tuple,
                area,
                pieces: 1,
                largest: Piece {
                    id: 0,
                    cell,
                    witness_ready: true,
                    finalized: true,
                },
                polygons: Vec::new(),
            }
        };
        let mut collector = Collector::new(&scoring, 10);
        collector
            .add_region(region(counts(1, 0, 0), counts(1, 0, 0)))
            .unwrap();
        // Each of the six counts is compared, and a region that is refused is not counted.
        for at in [TP, FP, TN, FN, UNRESOLVED, OUTSIDE_SCOPE] {
            let mut other = counts(1, 0, 0);
            other.0[at] += 1;
            assert_eq!(
                internal_error(collector.add_region(region(counts(1, 0, 0), other))),
                "the largest cell of a region was scored with other counts than the region's",
                "count {}",
                at
            );
        }
        assert_eq!(collector.regions, 1);
    }

    #[test]
    fn the_listing_rejects_regions_and_edges_that_contradict_each_other() {
        let constraints = TuneConstraints::default();
        let scoring = scoring_over(&constraints, 2);
        let placed = || -> Vec<(Point2D, Polygon)> {
            [rect(0, 1, 0, 1), rect(1, 2, 0, 1)]
                .into_iter()
                .map(|polygon| (polygon.centroid().unwrap(), polygon))
                .collect()
        };
        let tuples = || vec![counts(1, 0, 0), counts(1, 0, 0)];
        let ids = ["r0".to_string(), "r1".to_string()];
        let change = |record: usize| ClassChange {
            record,
            below: PredClass::Negative,
            above: PredClass::Positive,
        };
        let edge = |a: usize, b: usize, changes: Vec<ClassChange>| {
            RealEdge::from_changes(a, b, &changes, None)
        };

        // Both cells in one region, and an edge between them on which a record changes class.
        assert_eq!(
            internal_error(select_among_all(
                &scoring,
                &ids,
                placed(),
                tuples(),
                &[0, 0],
                &[edge(0, 1, vec![change(0)])],
            )),
            "a record changes class across an edge inside one region"
        );
        // Two regions, and two edges between them that name different records.
        assert_eq!(
            internal_error(select_among_all(
                &scoring,
                &ids,
                placed(),
                tuples(),
                &[0, 1],
                &[edge(0, 1, vec![change(0)]), edge(0, 1, vec![change(1)])],
            )),
            "two edges between the same two regions change different records"
        );
        // An edge between two regions on which nothing changes.
        assert_eq!(
            internal_error(select_among_all(
                &scoring,
                &ids,
                placed(),
                tuples(),
                &[0, 1],
                &[edge(0, 1, vec![])],
            )),
            "an edge between two regions changes no record"
        );
        // One region whose two cells have different counts.
        assert_eq!(
            internal_error(select_among_all(
                &scoring,
                &ids,
                placed(),
                vec![counts(1, 0, 0), counts(0, 1, 0)],
                &[0, 0],
                &[],
            )),
            "two cells of one region have different counts"
        );
        // The same two regions stated consistently are accepted, in either direction of the edge.
        for (a, b) in [(0, 1), (1, 0)] {
            let s = select_among_all(
                &scoring,
                &ids,
                placed(),
                tuples(),
                &[0, 1],
                &[edge(a, b, vec![change(1)])],
            )
            .unwrap();
            let towards = if a == 0 { "positive" } else { "negative" };
            assert_eq!(s.regions[0].boundaries[0].changes[0].id, "r1");
            assert_eq!(s.regions[0].boundaries[0].changes[0].to, towards);
        }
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
            x_lo: int(0),
            x_hi: int(4),
            y_lo: int(0),
            y_hi: int(1),
            metrics_cache: RefCell::new(HashMap::new()),
        };
        let placed: Vec<(Point2D, Polygon)> = cells
            .iter()
            .map(|(polygon, _)| (polygon.centroid().unwrap(), polygon.clone()))
            .collect();
        let tuples: Vec<Tuple> = cells.iter().map(|(_, tuple)| *tuple).collect();
        // Each cell is a region of its own.
        let keys: Vec<usize> = (0..placed.len()).collect();
        assert!(matches!(
            select_among_all(&scoring, &[], placed, tuples, &keys, &[]),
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

    #[test]
    fn unlisted_min_margin_bbox_pruning_matches_listed_selection() {
        // Box [0, 10] x [0, 10]. For a rectangle of width w and height h inside this 10x10 box,
        // exact normalized box margin is min(w, h) / 20. Floor = 1/10 requires min(w, h) >= 2.
        // Cells exercise every unlisted min_margin branch:
        //   0: 1x1 rect (ub = 1/20 < floor) while best is None (pruned on None)
        //   1: 3x3 rect (margin = 3/20 >= floor, F1 = 2/3) -> first feasible best
        //   2: right triangle with 3x3 bbox (ub = 3/20 >= floor) but exact margin = 3/40 < floor
        //      and better objective F1 = 1 -> ub passes, exact LP disqualifies
        //   3: 1x1 rect (ub = 1/20 < floor) with F1 = 1 -> pruned on Less
        //   4: 4x4 rect (margin = 4/20 >= floor, F1 = 1) -> becomes best
        //   5: 2x2 rect (margin = 2/20: floor <= margin < best.margin, F1 = 1) -> joins plateau
        //   6: 1x1 rect (ub = 1/20 < floor, F1 = 1) -> pruned on Equal
        //   7 & 8: two 1x2 slabs joined by a phantom edge into a 2x2 region (pieces == 2,
        //      margin = 2/20 >= floor, F1 = 1) -> bypasses single-cell bbox pruning, joins plateau
        let tri = Polygon::from_ccw_vertices(vec![pt(0, 7), pt(3, 7), pt(0, 10)])
            .unwrap()
            .unwrap();
        let constraints = TuneConstraints {
            min_margin: Some(Rational::new(1, 10).unwrap()),
            ..TuneConstraints::default()
        };
        let scoring = Scoring {
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints: &constraints,
            total_area: int(100),
            x_lo: int(0),
            x_hi: int(10),
            y_lo: int(0),
            y_hi: int(10),
            metrics_cache: RefCell::new(HashMap::new()),
        };

        let run = |max_listed: usize| -> Selection {
            let mut sink = RegionSink::new(&scoring, max_listed);
            let single_cells = [
                (rect(0, 1, 0, 1), counts(1, 0, 0)),
                (rect(0, 3, 2, 5), counts(1, 1, 0)),
                (tri.clone(), counts(1, 0, 0)),
                (rect(4, 5, 0, 1), counts(1, 0, 0)),
                (rect(6, 10, 0, 4), counts(1, 0, 0)),
                (rect(6, 8, 5, 7), counts(1, 0, 0)),
                (rect(9, 10, 9, 10), counts(1, 0, 0)),
            ];
            for (id, (poly, tuple)) in single_cells.iter().enumerate() {
                sink.open(id).unwrap();
                sink.cell(id, poly.clone(), *tuple).unwrap();
            }
            sink.open(7).unwrap();
            sink.open(8).unwrap();
            sink.edge(7, 8, &[]).unwrap();
            sink.cell(7, rect(4, 5, 5, 7), counts(1, 0, 0)).unwrap();
            sink.cell(8, rect(5, 6, 5, 7), counts(1, 0, 0)).unwrap();
            sink.finish(&[], &mut TuneCounters2D::default()).unwrap()
        };

        let listed = run(64);
        assert!(listed.cells_listed);
        assert_eq!(listed.optimal_regions_count, 3);
        assert_eq!(listed.optimal_cells_count, 4);
        assert_eq!(
            listed.optimal_area_fraction,
            WideRational::from_rational(Rational::new(24, 100).unwrap())
        );
        let best_listed = listed.best_region.as_ref().unwrap();
        assert_eq!(
            best_listed.margin,
            WideRational::from_rational(Rational::new(4, 20).unwrap())
        );

        for max_listed in [0, 1, 3] {
            let unlisted = run(max_listed);
            assert!(!unlisted.cells_listed);
            assert_eq!(unlisted.cells_count, listed.cells_count);
            assert_eq!(unlisted.regions_count, listed.regions_count);
            assert_eq!(unlisted.optimal_regions_count, listed.optimal_regions_count);
            assert_eq!(unlisted.optimal_cells_count, listed.optimal_cells_count);
            assert_eq!(unlisted.optimal_area_fraction, listed.optimal_area_fraction);
            let best_u = unlisted.best_region.as_ref().unwrap();
            assert_eq!(best_u.margin, best_listed.margin);
            assert_eq!(best_u.witness, best_listed.witness);
            assert_eq!(best_u.area, best_listed.area);
            assert_eq!(best_u.area_fraction, best_listed.area_fraction);
            assert_eq!(
                best_u.largest_cell.polygon,
                best_listed.largest_cell.polygon
            );
            assert_eq!(
                best_u.largest_cell.witness,
                best_listed.largest_cell.witness
            );
            assert_eq!(
                best_u.largest_cell.area_fraction,
                best_listed.largest_cell.area_fraction
            );
            assert_eq!(unlisted.pareto_frontier.len(), listed.pareto_frontier.len());
            for (u, l) in unlisted
                .pareto_frontier
                .iter()
                .zip(listed.pareto_frontier.iter())
            {
                assert_eq!(u.polygon, l.polygon);
                assert_eq!(u.witness, l.witness);
                assert_eq!(u.area_fraction, l.area_fraction);
            }
        }
    }
}
