//! Held-out evaluation and deterministic k-fold exact consensus intersection (M8.2).
//!
//! Evaluates a tuned 1D or 2D witness on unseen labeled records using the exact same
//! classification semantics as `calibrate`, and computes deterministic round-robin k-fold
//! cross-validation alongside the exact geometric intersection of all per-fold optimal sets.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use graphula_ir::{FormulaGraph, JsonValue, Outcome, Rational, WideRational, WideSum};

use crate::calibrate::{
    compare_objective_1d, ensure_categorical_output, exact_ratio, tune_1d, tune_line,
    LabeledRecord, TuneConstraints, TuneObjective,
};
use crate::engine::eval_point;
use crate::margin::{
    coalesce_intervals, intersect_interval_sets, intersect_polygon_sets, interval_margin,
    region_max_margin,
};
use crate::poly2d::{Point2D, Polygon};
use crate::pwa::{CoreError, Interval, ScalarValue};
use crate::tune2d::{compare_objective_2d, tune_2d, MAX_LISTED_TUNE_CELLS_2D};

/// Exact rational binary confusion counts and metrics evaluated at a fixed parameter witness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalSummary {
    pub labeled_records: usize,
    pub determined_records: usize,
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
}

impl EvalSummary {
    #[allow(clippy::too_many_arguments)]
    pub fn from_counts(
        tp: usize,
        fp: usize,
        tn: usize,
        fn_count: usize,
        unresolved: usize,
        outside_scope: usize,
        fp_cost: Rational,
        fn_cost: Rational,
    ) -> Result<Self, CoreError> {
        let determined_records = tp + fp + tn + fn_count;
        let labeled_records = determined_records + unresolved + outside_scope;
        let precision = exact_ratio(tp, tp + fp);
        let recall = exact_ratio(tp, tp + fn_count);
        let fpr = exact_ratio(fp, fp + tn);
        let fnr = exact_ratio(fn_count, tp + fn_count);
        let accuracy = exact_ratio(tp + tn, determined_records);
        let f1 = exact_ratio(2 * tp, 2 * tp + fp + fn_count);
        let weighted_cost = fp_cost
            .checked_mul(Rational::from_int(fp as i128))?
            .checked_add(fn_cost.checked_mul(Rational::from_int(fn_count as i128))?)?;
        Ok(Self {
            labeled_records,
            determined_records,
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
        })
    }
}

/// Evaluates `records` at fixed parameter overrides using `eval_point`, matching `calibrate`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_witness_on_records(
    graph: &FormulaGraph,
    overrides: &[(&str, Rational)],
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    fp_cost: Rational,
    fn_cost: Rational,
) -> Result<EvalSummary, CoreError> {
    ensure_categorical_output(graph, output)?;
    let out_list = vec![output.to_string()];
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut tn = 0usize;
    let mut fn_count = 0usize;
    let mut unresolved = 0usize;
    let mut outside_scope = 0usize;

    for rec in records {
        let Some(exp) = rec.expected.get(output) else {
            continue;
        };
        let mut state = rec.state.clone();
        for &(k, v) in overrides {
            state.params.insert(k.to_string(), Some(v));
        }
        let ev = eval_point(graph, &state, None, &out_list)?;
        let out_val = ev.outputs.get(output).ok_or_else(|| {
            CoreError::Internal(format!(
                "missing output '{}' during held-out evaluation",
                output
            ))
        })?;
        let truth_pos = exp.is_positive(positive_label);
        match out_val {
            Outcome::Unresolved(_) => unresolved += 1,
            Outcome::OutsideScope(_) => outside_scope += 1,
            Outcome::Determined(ScalarValue::Sym(s)) => match (truth_pos, s == positive_label) {
                (true, true) => tp += 1,
                (false, true) => fp += 1,
                (false, false) => tn += 1,
                (true, false) => fn_count += 1,
            },
            Outcome::Determined(ScalarValue::Set(set)) => {
                match (truth_pos, set.contains(positive_label)) {
                    (true, true) => tp += 1,
                    (false, true) => fp += 1,
                    (false, false) => tn += 1,
                    (true, false) => fn_count += 1,
                }
            }
            Outcome::Determined(ScalarValue::Num(_)) => {
                return Err(CoreError::TypeMismatch(
                    "numeric scalar output encountered during held-out categorical evaluation"
                        .to_string(),
                ));
            }
        }
    }

    EvalSummary::from_counts(
        tp,
        fp,
        tn,
        fn_count,
        unresolved,
        outside_scope,
        fp_cost,
        fn_cost,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_held_out_1d(
    graph: &FormulaGraph,
    axis: &str,
    witness: Rational,
    held_out: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    fp_cost: Rational,
    fn_cost: Rational,
) -> Result<EvalSummary, CoreError> {
    evaluate_witness_on_records(
        graph,
        &[(axis, witness)],
        held_out,
        output,
        positive_label,
        fp_cost,
        fn_cost,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_held_out_line(
    graph: &FormulaGraph,
    point: &BTreeMap<String, Rational>,
    held_out: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    fp_cost: Rational,
    fn_cost: Rational,
) -> Result<EvalSummary, CoreError> {
    let overrides: Vec<(&str, Rational)> = point.iter().map(|(k, &v)| (k.as_str(), v)).collect();
    evaluate_witness_on_records(
        graph,
        &overrides,
        held_out,
        output,
        positive_label,
        fp_cost,
        fn_cost,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_held_out_2d(
    graph: &FormulaGraph,
    axis_x: &str,
    axis_y: &str,
    witness: Point2D,
    held_out: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    fp_cost: Rational,
    fn_cost: Rational,
) -> Result<EvalSummary, CoreError> {
    evaluate_witness_on_records(
        graph,
        &[(axis_x, witness.x), (axis_y, witness.y)],
        held_out,
        output,
        positive_label,
        fp_cost,
        fn_cost,
    )
}

type FoldSplit = (Vec<LabeledRecord>, Vec<LabeledRecord>);

fn split_kfold_labeled(
    records: &[LabeledRecord],
    output: &str,
    k: usize,
) -> Result<Vec<FoldSplit>, CoreError> {
    if k < 2 {
        return Err(CoreError::InvalidInput(format!(
            "k-fold requires --folds >= 2, got {}",
            k
        )));
    }
    let labeled: Vec<&LabeledRecord> = records
        .iter()
        .filter(|r| r.expected.contains_key(output))
        .collect();
    if k > labeled.len() {
        return Err(CoreError::InvalidInput(format!(
            "k-fold requires --folds ({}) <= labeled records ({})",
            k,
            labeled.len()
        )));
    }
    let mut folds = Vec::with_capacity(k);
    for f in 0..k {
        let mut train = Vec::with_capacity(labeled.len());
        let mut val = Vec::with_capacity(labeled.len() / k + 1);
        for (pos, &rec) in labeled.iter().enumerate() {
            if pos % k == f {
                val.push(rec.clone());
            } else {
                train.push(rec.clone());
            }
        }
        folds.push((train, val));
    }
    Ok(folds)
}

// --- 1D K-Fold & Consensus ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldResult1D {
    pub fold: usize,
    pub train_records: usize,
    pub val_records: usize,
    pub best_witness: Option<Rational>,
    pub best_margin: Option<Rational>,
    pub train: Option<EvalSummary>,
    pub val: Option<EvalSummary>,
    pub optimal_intervals: Vec<Interval>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consensus1D {
    pub intervals: Vec<Interval>,
    pub total_width: Rational,
    pub width_fraction: Rational,
    pub empty: bool,
    pub witness: Option<Rational>,
    pub margin: Option<Rational>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KFoldReport1D {
    pub k: usize,
    pub folds: Vec<FoldResult1D>,
    pub evaluated_folds: usize,
    pub aggregate_val: EvalSummary,
    pub consensus: Consensus1D,
}

#[allow(clippy::too_many_arguments)]
pub fn kfold_tune_1d(
    graph: &FormulaGraph,
    axis: &str,
    lo: Rational,
    hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    k: usize,
) -> Result<KFoldReport1D, CoreError> {
    let splits = split_kfold_labeled(records, output, k)?;
    let mut folds = Vec::with_capacity(k);
    let mut per_fold_optimal: Vec<Vec<Interval>> = Vec::with_capacity(k);
    let mut all_feasible = true;
    let mut evaluated_folds = 0usize;
    let (mut agg_tp, mut agg_fp, mut agg_tn, mut agg_fn, mut agg_unr, mut agg_oos) =
        (0, 0, 0, 0, 0, 0);

    for (fold_idx, (train_recs, val_recs)) in splits.into_iter().enumerate() {
        let rep = tune_1d(
            graph,
            axis,
            lo,
            hi,
            &train_recs,
            output,
            positive_label,
            objective,
            fp_cost,
            fn_cost,
            constraints,
        )?;
        match &rep.best {
            Some(best) => {
                let opt_ivs: Vec<Interval> = coalesce_intervals(
                    rep.intervals
                        .iter()
                        .filter(|iv| {
                            iv.feasible
                                && compare_objective_1d(iv, best, objective) == Ordering::Equal
                        })
                        .map(|iv| iv.interval)
                        .collect(),
                );
                let train_sum = EvalSummary::from_counts(
                    best.tp,
                    best.fp,
                    best.tn,
                    best.fn_count,
                    best.unresolved,
                    best.outside_scope,
                    fp_cost,
                    fn_cost,
                )?;
                let val_sum = evaluate_held_out_1d(
                    graph,
                    axis,
                    best.witness,
                    &val_recs,
                    output,
                    positive_label,
                    fp_cost,
                    fn_cost,
                )?;
                evaluated_folds += 1;
                agg_tp += val_sum.tp;
                agg_fp += val_sum.fp;
                agg_tn += val_sum.tn;
                agg_fn += val_sum.fn_count;
                agg_unr += val_sum.unresolved;
                agg_oos += val_sum.outside_scope;
                per_fold_optimal.push(opt_ivs.clone());
                folds.push(FoldResult1D {
                    fold: fold_idx,
                    train_records: train_recs.len(),
                    val_records: val_recs.len(),
                    best_witness: Some(best.witness),
                    best_margin: Some(best.margin),
                    train: Some(train_sum),
                    val: Some(val_sum),
                    optimal_intervals: opt_ivs,
                });
            }
            None => {
                all_feasible = false;
                per_fold_optimal.push(Vec::new());
                folds.push(FoldResult1D {
                    fold: fold_idx,
                    train_records: train_recs.len(),
                    val_records: val_recs.len(),
                    best_witness: None,
                    best_margin: None,
                    train: None,
                    val: None,
                    optimal_intervals: Vec::new(),
                });
            }
        }
    }

    let consensus_ivs = if all_feasible {
        intersect_interval_sets(&per_fold_optimal)
    } else {
        Vec::new()
    };
    let mut total_width_wide = WideSum::new();
    let mut best_iv: Option<(Rational, Interval)> = None;
    for &iv in &consensus_ivs {
        let w = iv.hi.checked_sub(iv.lo)?;
        total_width_wide.add(w);
        let take = match best_iv {
            None => true,
            Some((bw, bi)) => w > bw || (w == bw && iv.lo < bi.lo),
        };
        if take {
            best_iv = Some((w, iv));
        }
    }
    let total_width = total_width_wide
        .total()
        .to_rational()
        .ok_or(CoreError::Rational(graphula_ir::RationalError::Overflow))?;
    let span = hi.checked_sub(lo)?;
    let width_fraction = if span.is_positive() {
        total_width.checked_div(span)?
    } else {
        Rational::ZERO
    };
    let (witness, margin) = match best_iv {
        Some((_, iv)) => (Some(iv.midpoint()?), Some(interval_margin(iv, lo, hi)?)),
        None => (None, None),
    };
    let aggregate_val = EvalSummary::from_counts(
        agg_tp, agg_fp, agg_tn, agg_fn, agg_unr, agg_oos, fp_cost, fn_cost,
    )?;

    Ok(KFoldReport1D {
        k,
        folds,
        evaluated_folds,
        aggregate_val,
        consensus: Consensus1D {
            empty: consensus_ivs.is_empty(),
            intervals: consensus_ivs,
            total_width,
            width_fraction,
            witness,
            margin,
        },
    })
}

/// Deterministic round-robin k-fold evaluation and exact 1D consensus intersection along a
/// rational line `p(t) = origin + t * direction` over `t in [t_lo, t_hi]`.
#[allow(clippy::too_many_arguments)]
pub fn kfold_tune_line(
    graph: &FormulaGraph,
    origin: &BTreeMap<String, Rational>,
    direction: &BTreeMap<String, Rational>,
    t_lo: Rational,
    t_hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    k: usize,
) -> Result<KFoldReport1D, CoreError> {
    let splits = split_kfold_labeled(records, output, k)?;
    let mut folds = Vec::with_capacity(k);
    let mut per_fold_optimal: Vec<Vec<Interval>> = Vec::with_capacity(k);
    let mut all_feasible = true;
    let mut evaluated_folds = 0usize;
    let (mut agg_tp, mut agg_fp, mut agg_tn, mut agg_fn, mut agg_unr, mut agg_oos) =
        (0, 0, 0, 0, 0, 0);

    for (fold_idx, (train_recs, val_recs)) in splits.into_iter().enumerate() {
        let line_rep = tune_line(
            graph,
            origin,
            direction,
            t_lo,
            t_hi,
            &train_recs,
            output,
            positive_label,
            objective,
            fp_cost,
            fn_cost,
            constraints,
        )?;
        match (&line_rep.report.best, &line_rep.best_point) {
            (Some(best), Some(best_pt)) => {
                let opt_ivs: Vec<Interval> = coalesce_intervals(
                    line_rep
                        .report
                        .intervals
                        .iter()
                        .filter(|iv| {
                            iv.feasible
                                && compare_objective_1d(iv, best, objective) == Ordering::Equal
                        })
                        .map(|iv| iv.interval)
                        .collect(),
                );
                let train_sum = EvalSummary::from_counts(
                    best.tp,
                    best.fp,
                    best.tn,
                    best.fn_count,
                    best.unresolved,
                    best.outside_scope,
                    fp_cost,
                    fn_cost,
                )?;
                let val_sum = evaluate_held_out_line(
                    graph,
                    best_pt,
                    &val_recs,
                    output,
                    positive_label,
                    fp_cost,
                    fn_cost,
                )?;
                evaluated_folds += 1;
                agg_tp += val_sum.tp;
                agg_fp += val_sum.fp;
                agg_tn += val_sum.tn;
                agg_fn += val_sum.fn_count;
                agg_unr += val_sum.unresolved;
                agg_oos += val_sum.outside_scope;
                per_fold_optimal.push(opt_ivs.clone());
                folds.push(FoldResult1D {
                    fold: fold_idx,
                    train_records: train_recs.len(),
                    val_records: val_recs.len(),
                    best_witness: Some(best.witness),
                    best_margin: Some(best.margin),
                    train: Some(train_sum),
                    val: Some(val_sum),
                    optimal_intervals: opt_ivs,
                });
            }
            _ => {
                all_feasible = false;
                per_fold_optimal.push(Vec::new());
                folds.push(FoldResult1D {
                    fold: fold_idx,
                    train_records: train_recs.len(),
                    val_records: val_recs.len(),
                    best_witness: None,
                    best_margin: None,
                    train: None,
                    val: None,
                    optimal_intervals: Vec::new(),
                });
            }
        }
    }

    let consensus_ivs = if all_feasible {
        intersect_interval_sets(&per_fold_optimal)
    } else {
        Vec::new()
    };
    let mut total_width_wide = WideSum::new();
    let mut best_iv: Option<(Rational, Interval)> = None;
    for &iv in &consensus_ivs {
        let w = iv.hi.checked_sub(iv.lo)?;
        total_width_wide.add(w);
        let take = match best_iv {
            None => true,
            Some((bw, bi)) => w > bw || (w == bw && iv.lo < bi.lo),
        };
        if take {
            best_iv = Some((w, iv));
        }
    }
    let total_width = total_width_wide
        .total()
        .to_rational()
        .ok_or(CoreError::Rational(graphula_ir::RationalError::Overflow))?;
    let span = t_hi.checked_sub(t_lo)?;
    let width_fraction = if span.is_positive() {
        total_width.checked_div(span)?
    } else {
        Rational::ZERO
    };
    let (witness, margin) = match best_iv {
        Some((_, iv)) => (Some(iv.midpoint()?), Some(interval_margin(iv, t_lo, t_hi)?)),
        None => (None, None),
    };
    let aggregate_val = EvalSummary::from_counts(
        agg_tp, agg_fp, agg_tn, agg_fn, agg_unr, agg_oos, fp_cost, fn_cost,
    )?;

    Ok(KFoldReport1D {
        k,
        folds,
        evaluated_folds,
        aggregate_val,
        consensus: Consensus1D {
            empty: consensus_ivs.is_empty(),
            intervals: consensus_ivs,
            total_width,
            width_fraction,
            witness,
            margin,
        },
    })
}

// --- 2D K-Fold & Consensus ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldResult2D {
    pub fold: usize,
    pub train_records: usize,
    pub val_records: usize,
    pub best_witness: Option<Point2D>,
    pub best_margin: Option<WideRational>,
    pub train: Option<EvalSummary>,
    pub val: Option<EvalSummary>,
    pub optimal_cells_count: usize,
    pub optimal_regions_count: usize,
    pub optimal_area_fraction: WideRational,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consensus2D {
    pub cells: Vec<Polygon>,
    pub cells_count: usize,
    pub total_area: WideRational,
    pub area_fraction: WideRational,
    pub empty: bool,
    pub witness: Option<Point2D>,
    pub margin: Option<WideRational>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KFoldReport2D {
    pub k: usize,
    pub folds: Vec<FoldResult2D>,
    pub evaluated_folds: usize,
    pub aggregate_val: EvalSummary,
    pub consensus: Consensus2D,
}

#[allow(clippy::too_many_arguments)]
pub fn kfold_tune_2d(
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
    k: usize,
) -> Result<KFoldReport2D, CoreError> {
    let splits = split_kfold_labeled(records, output, k)?;
    let box_area = Polygon::rect(x_lo, x_hi, y_lo, y_hi)?.area()?;
    let mut folds = Vec::with_capacity(k);
    let mut per_fold_optimal: Vec<Vec<Polygon>> = Vec::with_capacity(k);
    let mut all_feasible = true;
    let mut evaluated_folds = 0usize;
    let (mut agg_tp, mut agg_fp, mut agg_tn, mut agg_fn, mut agg_unr, mut agg_oos) =
        (0, 0, 0, 0, 0, 0);

    for (fold_idx, (train_recs, val_recs)) in splits.into_iter().enumerate() {
        let rep = tune_2d(
            graph,
            axis_x,
            x_lo,
            x_hi,
            axis_y,
            y_lo,
            y_hi,
            &train_recs,
            output,
            positive_label,
            objective,
            fp_cost,
            fn_cost,
            constraints,
            max_cells,
        )?;
        match &rep.best_region {
            Some(best_reg) => {
                if !rep.cells_listed {
                    return Err(CoreError::CellLimitExceeded(MAX_LISTED_TUNE_CELLS_2D));
                }
                let mut opt_polys = Vec::new();
                for reg in &rep.regions {
                    if reg.feasible
                        && compare_objective_2d(
                            &reg.largest_cell,
                            &best_reg.largest_cell,
                            objective,
                        ) == Ordering::Equal
                    {
                        for &cidx in &reg.cells {
                            opt_polys.push(rep.cells[cidx].polygon.clone());
                        }
                    }
                }
                let lc = &best_reg.largest_cell;
                let train_sum = EvalSummary::from_counts(
                    lc.tp,
                    lc.fp,
                    lc.tn,
                    lc.fn_count,
                    lc.unresolved,
                    lc.outside_scope,
                    fp_cost,
                    fn_cost,
                )?;
                let val_sum = evaluate_held_out_2d(
                    graph,
                    axis_x,
                    axis_y,
                    best_reg.witness,
                    &val_recs,
                    output,
                    positive_label,
                    fp_cost,
                    fn_cost,
                )?;
                evaluated_folds += 1;
                agg_tp += val_sum.tp;
                agg_fp += val_sum.fp;
                agg_tn += val_sum.tn;
                agg_fn += val_sum.fn_count;
                agg_unr += val_sum.unresolved;
                agg_oos += val_sum.outside_scope;
                per_fold_optimal.push(opt_polys);
                folds.push(FoldResult2D {
                    fold: fold_idx,
                    train_records: train_recs.len(),
                    val_records: val_recs.len(),
                    best_witness: Some(best_reg.witness),
                    best_margin: Some(best_reg.margin.clone()),
                    train: Some(train_sum),
                    val: Some(val_sum),
                    optimal_cells_count: rep.optimal_cells_count,
                    optimal_regions_count: rep.optimal_regions_count,
                    optimal_area_fraction: rep.optimal_area_fraction.clone(),
                });
            }
            None => {
                all_feasible = false;
                per_fold_optimal.push(Vec::new());
                folds.push(FoldResult2D {
                    fold: fold_idx,
                    train_records: train_recs.len(),
                    val_records: val_recs.len(),
                    best_witness: None,
                    best_margin: None,
                    train: None,
                    val: None,
                    optimal_cells_count: 0,
                    optimal_regions_count: 0,
                    optimal_area_fraction: WideRational::zero(),
                });
            }
        }
    }

    let consensus_cells = if all_feasible {
        intersect_polygon_sets(&per_fold_optimal, max_cells)?
    } else {
        Vec::new()
    };
    let mut area_sum = WideSum::new();
    for poly in &consensus_cells {
        area_sum.add_wide(&poly.wide_area()?);
    }
    let total_area = area_sum.total();
    let area_fraction = total_area.checked_div(box_area)?;
    let (witness, margin) = if consensus_cells.is_empty() {
        (None, None)
    } else {
        let rm = region_max_margin(&consensus_cells, x_lo, x_hi, y_lo, y_hi)?;
        (Some(rm.witness), Some(rm.margin))
    };
    let aggregate_val = EvalSummary::from_counts(
        agg_tp, agg_fp, agg_tn, agg_fn, agg_unr, agg_oos, fp_cost, fn_cost,
    )?;

    Ok(KFoldReport2D {
        k,
        folds,
        evaluated_folds,
        aggregate_val,
        consensus: Consensus2D {
            cells_count: consensus_cells.len(),
            empty: consensus_cells.is_empty(),
            cells: consensus_cells,
            total_area,
            area_fraction,
            witness,
            margin,
        },
    })
}

// --- Canonical Shared JSON Encoders (CLI + FFI) ---

fn opt_rat_json(r: Option<Rational>) -> JsonValue {
    match r {
        Some(v) => JsonValue::Str(v.to_exact_string()),
        None => JsonValue::Null,
    }
}

fn opt_wide_json(r: Option<&WideRational>) -> JsonValue {
    match r {
        Some(v) => JsonValue::Str(v.to_exact_string()),
        None => JsonValue::Null,
    }
}

fn point2d_json(pt: Point2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("x".to_string(), JsonValue::Str(pt.x.to_exact_string()));
    m.insert("y".to_string(), JsonValue::Str(pt.y.to_exact_string()));
    JsonValue::Object(m)
}

fn interval_json(iv: Interval) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("notation".to_string(), JsonValue::Str(iv.to_string()));
    m.insert("lo".to_string(), JsonValue::Str(iv.lo.to_exact_string()));
    m.insert("lo_inclusive".to_string(), JsonValue::Bool(iv.lo_inc));
    m.insert("hi".to_string(), JsonValue::Str(iv.hi.to_exact_string()));
    m.insert("hi_inclusive".to_string(), JsonValue::Bool(iv.hi_inc));
    JsonValue::Object(m)
}

pub fn eval_summary_json(s: &EvalSummary) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "labeled_records".to_string(),
        JsonValue::Int(s.labeled_records as i128),
    );
    m.insert(
        "determined_records".to_string(),
        JsonValue::Int(s.determined_records as i128),
    );
    m.insert("tp".to_string(), JsonValue::Int(s.tp as i128));
    m.insert("fp".to_string(), JsonValue::Int(s.fp as i128));
    m.insert("tn".to_string(), JsonValue::Int(s.tn as i128));
    m.insert("fn".to_string(), JsonValue::Int(s.fn_count as i128));
    m.insert(
        "unresolved".to_string(),
        JsonValue::Int(s.unresolved as i128),
    );
    m.insert(
        "outside_scope".to_string(),
        JsonValue::Int(s.outside_scope as i128),
    );
    m.insert("precision".to_string(), opt_rat_json(s.precision));
    m.insert("recall".to_string(), opt_rat_json(s.recall));
    m.insert("fpr".to_string(), opt_rat_json(s.fpr));
    m.insert("fnr".to_string(), opt_rat_json(s.fnr));
    m.insert("accuracy".to_string(), opt_rat_json(s.accuracy));
    m.insert("f1".to_string(), opt_rat_json(s.f1));
    m.insert(
        "weighted_cost".to_string(),
        JsonValue::Str(s.weighted_cost.to_exact_string()),
    );
    JsonValue::Object(m)
}

pub fn kfold_1d_json(kf: &KFoldReport1D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("k".to_string(), JsonValue::Int(kf.k as i128));
    m.insert(
        "evaluated_folds".to_string(),
        JsonValue::Int(kf.evaluated_folds as i128),
    );
    m.insert(
        "aggregate_val".to_string(),
        eval_summary_json(&kf.aggregate_val),
    );
    m.insert(
        "folds".to_string(),
        JsonValue::Array(
            kf.folds
                .iter()
                .map(|f| {
                    let mut fm = BTreeMap::new();
                    fm.insert("fold".to_string(), JsonValue::Int(f.fold as i128));
                    fm.insert(
                        "train_records".to_string(),
                        JsonValue::Int(f.train_records as i128),
                    );
                    fm.insert(
                        "val_records".to_string(),
                        JsonValue::Int(f.val_records as i128),
                    );
                    fm.insert("best_witness".to_string(), opt_rat_json(f.best_witness));
                    fm.insert("best_margin".to_string(), opt_rat_json(f.best_margin));
                    fm.insert(
                        "train".to_string(),
                        match &f.train {
                            Some(s) => eval_summary_json(s),
                            None => JsonValue::Null,
                        },
                    );
                    fm.insert(
                        "val".to_string(),
                        match &f.val {
                            Some(s) => eval_summary_json(s),
                            None => JsonValue::Null,
                        },
                    );
                    fm.insert(
                        "optimal_intervals".to_string(),
                        JsonValue::Array(
                            f.optimal_intervals
                                .iter()
                                .copied()
                                .map(interval_json)
                                .collect(),
                        ),
                    );
                    JsonValue::Object(fm)
                })
                .collect(),
        ),
    );
    let mut cm = BTreeMap::new();
    cm.insert("empty".to_string(), JsonValue::Bool(kf.consensus.empty));
    cm.insert(
        "intervals".to_string(),
        JsonValue::Array(
            kf.consensus
                .intervals
                .iter()
                .copied()
                .map(interval_json)
                .collect(),
        ),
    );
    cm.insert(
        "total_width".to_string(),
        JsonValue::Str(kf.consensus.total_width.to_exact_string()),
    );
    cm.insert(
        "width_fraction".to_string(),
        JsonValue::Str(kf.consensus.width_fraction.to_exact_string()),
    );
    cm.insert("witness".to_string(), opt_rat_json(kf.consensus.witness));
    cm.insert("margin".to_string(), opt_rat_json(kf.consensus.margin));
    m.insert("consensus".to_string(), JsonValue::Object(cm));
    JsonValue::Object(m)
}

pub fn kfold_2d_json(kf: &KFoldReport2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("k".to_string(), JsonValue::Int(kf.k as i128));
    m.insert(
        "evaluated_folds".to_string(),
        JsonValue::Int(kf.evaluated_folds as i128),
    );
    m.insert(
        "aggregate_val".to_string(),
        eval_summary_json(&kf.aggregate_val),
    );
    m.insert(
        "folds".to_string(),
        JsonValue::Array(
            kf.folds
                .iter()
                .map(|f| {
                    let mut fm = BTreeMap::new();
                    fm.insert("fold".to_string(), JsonValue::Int(f.fold as i128));
                    fm.insert(
                        "train_records".to_string(),
                        JsonValue::Int(f.train_records as i128),
                    );
                    fm.insert(
                        "val_records".to_string(),
                        JsonValue::Int(f.val_records as i128),
                    );
                    fm.insert(
                        "best_witness".to_string(),
                        match f.best_witness {
                            Some(pt) => point2d_json(pt),
                            None => JsonValue::Null,
                        },
                    );
                    fm.insert(
                        "best_margin".to_string(),
                        opt_wide_json(f.best_margin.as_ref()),
                    );
                    fm.insert(
                        "train".to_string(),
                        match &f.train {
                            Some(s) => eval_summary_json(s),
                            None => JsonValue::Null,
                        },
                    );
                    fm.insert(
                        "val".to_string(),
                        match &f.val {
                            Some(s) => eval_summary_json(s),
                            None => JsonValue::Null,
                        },
                    );
                    fm.insert(
                        "optimal_cells_count".to_string(),
                        JsonValue::Int(f.optimal_cells_count as i128),
                    );
                    fm.insert(
                        "optimal_regions_count".to_string(),
                        JsonValue::Int(f.optimal_regions_count as i128),
                    );
                    fm.insert(
                        "optimal_area_fraction".to_string(),
                        JsonValue::Str(f.optimal_area_fraction.to_exact_string()),
                    );
                    JsonValue::Object(fm)
                })
                .collect(),
        ),
    );
    let mut cm = BTreeMap::new();
    cm.insert("empty".to_string(), JsonValue::Bool(kf.consensus.empty));
    cm.insert(
        "cells_count".to_string(),
        JsonValue::Int(kf.consensus.cells_count as i128),
    );
    cm.insert(
        "cells".to_string(),
        JsonValue::Array(
            kf.consensus
                .cells
                .iter()
                .map(|poly| {
                    JsonValue::Array(poly.vertices.iter().copied().map(point2d_json).collect())
                })
                .collect(),
        ),
    );
    cm.insert(
        "total_area".to_string(),
        JsonValue::Str(kf.consensus.total_area.to_exact_string()),
    );
    cm.insert(
        "area_fraction".to_string(),
        JsonValue::Str(kf.consensus.area_fraction.to_exact_string()),
    );
    cm.insert(
        "witness".to_string(),
        match kf.consensus.witness {
            Some(pt) => point2d_json(pt),
            None => JsonValue::Null,
        },
    );
    cm.insert(
        "margin".to_string(),
        opt_wide_json(kf.consensus.margin.as_ref()),
    );
    m.insert("consensus".to_string(), JsonValue::Object(cm));
    JsonValue::Object(m)
}
