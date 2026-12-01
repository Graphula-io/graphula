use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{FormulaGraph, Outcome, Rational};

use crate::calibrate::{
    ensure_categorical_output, exact_ratio, LabeledRecord, PredClass, TuneConstraints,
    TuneObjective,
};
use crate::engine::{eval_point, StateInput};
use crate::poly2d::{discretize_2d, CellFormula2D, Point2D, Polygon};
use crate::pwa::{CoreError, ScalarValue};

/// Exact canonical line `a*x + b*y + c = 0` normalized so the first non-zero of `(a, b)` is `1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct CanonicalLine {
    a: Rational,
    b: Rational,
    c: Rational,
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
    fn from_edge(e1: Point2D, e2: Point2D) -> Result<Option<Self>, CoreError> {
        let dx = e2.x.checked_sub(e1.x)?;
        let dy = e2.y.checked_sub(e1.y)?;
        if dx.is_zero() && dy.is_zero() {
            return Ok(None);
        }
        // (-dy)*x + dx*y + (dy*x1 - dx*y1) = 0
        let a = dy.checked_neg()?;
        let b = dx;
        let c = dy.checked_mul(e1.x)?.checked_sub(dx.checked_mul(e1.y)?)?;
        let lead = if !a.is_zero() { a } else { b };
        Ok(Some(Self {
            a: a.checked_div(lead)?,
            b: b.checked_div(lead)?,
            c: c.checked_div(lead)?,
        }))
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
    fn to_split_coeffs(self) -> (Rational, Rational, Rational) {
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
    pub cells: Vec<TuneCell2D>,
    pub best: Option<TuneCell2D>,
    pub optimal_area_fraction: Rational,
    pub optimal_cells_count: usize,
    pub pareto_frontier: Vec<TuneCell2D>,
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

/// Exact joint 2D parameter/weight tuning across `[x_lo, x_hi] x [y_lo, y_hi]` over a labeled corpus.
///
/// Builds the exact convex-polygon arrangement induced by every record's `PredClass`-flipping
/// separating hyperplanes, evaluates every cell at its strictly interior rational centroid, and
/// returns the exact global optimum, exact optimal plateau area fraction, and `(FPR, Recall)` Pareto frontier.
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

    let out_list = vec![output.to_string()];
    let mut unique_lines: BTreeSet<CanonicalLine> = BTreeSet::new();
    let mut skipped_unlabeled = 0usize;
    let mut eval_records: Vec<(StateInput, bool)> = Vec::new();

    for rec in records {
        let Some(exp) = rec.expected.get(output) else {
            skipped_unlabeled += 1;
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

        // Extract every positive-length shared edge separating two regimes with distinct PredClass.
        for adj in &atlas.adjacencies {
            if pred_classes[adj.left_regime] != pred_classes[adj.right_regime] {
                if let Some(line) = CanonicalLine::from_edge(adj.edge.0, adj.edge.1)? {
                    if !line.is_outer_box_edge(x_lo, x_hi, y_lo, y_hi) {
                        unique_lines.insert(line);
                    }
                }
            }
        }

        eval_records.push((sweep_state, exp.is_positive(positive_label)));
    }

    // Build exact convex-polygon arrangement by iterative Sutherland-Hodgman splitting.
    let separating_lines_count = unique_lines.len();
    let mut polys: Vec<Polygon> = vec![domain];
    for line in &unique_lines {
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

    // Deterministic spatial ordering by strictly interior centroid (x, y).
    let mut with_witness: Vec<(Point2D, Polygon)> = Vec::with_capacity(polys.len());
    for poly in polys {
        let w = poly.centroid()?;
        with_witness.push((w, poly));
    }
    with_witness.sort_by_key(|(w, _)| *w);

    let axis_x_key = axis_x.to_string();
    let axis_y_key = axis_y.to_string();
    let mut cells: Vec<TuneCell2D> = Vec::with_capacity(with_witness.len());

    for (idx, (witness, polygon)) in with_witness.into_iter().enumerate() {
        let area = polygon.area()?;
        let area_fraction = area.checked_div(total_area)?;

        let mut tp = 0usize;
        let mut fp = 0usize;
        let mut tn = 0usize;
        let mut fn_count = 0usize;
        let mut unresolved = 0usize;
        let mut outside_scope = 0usize;

        for (st, truth_pos) in &mut eval_records {
            st.params.insert(axis_x_key.clone(), Some(witness.x));
            st.params.insert(axis_y_key.clone(), Some(witness.y));
            let ev = eval_point(graph, st, None, &out_list)?;
            let out_val = ev.outputs.get(output).ok_or_else(|| {
                CoreError::Internal(format!("missing output '{}' in 2D witness eval", output))
            })?;
            let pc = scalar_pred_class(out_val, positive_label)?;
            match (*truth_pos, pc) {
                (true, PredClass::Positive) => tp += 1,
                (false, PredClass::Positive) => fp += 1,
                (false, PredClass::Negative) => tn += 1,
                (true, PredClass::Negative) => fn_count += 1,
                (_, PredClass::Unresolved) => unresolved += 1,
                (_, PredClass::OutsideScope) => outside_scope += 1,
            }
        }

        let determined = tp + fp + tn + fn_count;
        let precision = exact_ratio(tp, tp + fp);
        let recall = exact_ratio(tp, tp + fn_count);
        let fpr = exact_ratio(fp, fp + tn);
        let fnr = exact_ratio(fn_count, tp + fn_count);
        let accuracy = exact_ratio(tp + tn, determined);
        let f1 = exact_ratio(2 * tp, 2 * tp + fp + fn_count);
        let weighted_cost = fp_cost
            .checked_mul(Rational::from_int(fp as i128))?
            .checked_add(fn_cost.checked_mul(Rational::from_int(fn_count as i128))?)?;

        let fpr_ok = match constraints.max_fpr {
            Some(cap) => fpr.map_or(true, |v| v <= cap),
            None => true,
        };
        let prec_ok = match constraints.min_precision {
            Some(floor) => precision.map_or(false, |v| v >= floor),
            None => true,
        };
        let rec_ok = match constraints.min_recall {
            Some(floor) => recall.map_or(false, |v| v >= floor),
            None => true,
        };
        let feasible = fpr_ok && prec_ok && rec_ok;

        cells.push(TuneCell2D {
            index: idx,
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
        });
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
            (area_sum.checked_div(total_area)?, count)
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
        evaluated_records: eval_records.len(),
        skipped_unlabeled,
        separating_lines_count,
        cells,
        best,
        optimal_area_fraction,
        optimal_cells_count,
        pareto_frontier,
    })
}
