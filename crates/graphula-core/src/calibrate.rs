use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{
    parse_json, FormulaGraph, JsonValue, Outcome, Rational, ValueType, WideRational,
};

use crate::analysis::{
    duplicate_id_error, parse_record_state, rank_axes, record_context, RankAxesReport,
};
use crate::engine::{discretize_1d, eval_point, select_outputs, StateInput};
use crate::html::format_human_rational;
use crate::margin::interval_margin;
use crate::optimize::{flip_1d, Constraint};
use crate::pwa::{CellFormula, CoreError, Interval, ScalarValue};

// --- Labeled Corpus Parsing ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpectedValue {
    Sym(String),
    Set(BTreeSet<String>),
}

impl ExpectedValue {
    pub fn display_text(&self) -> String {
        match self {
            ExpectedValue::Sym(s) => s.clone(),
            ExpectedValue::Set(set) => {
                let items: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
                format!("{{{}}}", items.join(", "))
            }
        }
    }

    pub fn is_positive(&self, positive_label: &str) -> bool {
        match self {
            ExpectedValue::Sym(s) => s == positive_label,
            ExpectedValue::Set(set) => set.contains(positive_label),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabeledRecord {
    pub id: String,
    pub state: StateInput,
    pub expected: BTreeMap<String, ExpectedValue>,
}

pub fn parse_labeled_jsonl(jsonl: &str) -> Result<Vec<LabeledRecord>, CoreError> {
    let mut records = Vec::new();
    let mut seen_ids: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, raw_line) in jsonl.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let val = parse_json(line).map_err(|e| {
            CoreError::InvalidInput(format!("labeled JSONL line {}: {}", idx + 1, e))
        })?;
        let obj = match &val {
            JsonValue::Object(m) => m,
            _ => {
                return Err(CoreError::InvalidInput(format!(
                    "labeled JSONL line {}: expected JSON object",
                    idx + 1
                )))
            }
        };
        let id = match obj.get("id") {
            Some(JsonValue::Str(s)) if !s.trim().is_empty() => s.clone(),
            _ => format!("row-{}", idx + 1),
        };
        let ctx = record_context("labeled", idx + 1, obj);
        let state = parse_record_state(obj, &ctx)?;
        if let Some(first) = seen_ids.insert(id.clone(), idx + 1) {
            return Err(duplicate_id_error("labeled", &id, first, idx + 1));
        }
        let mut expected = BTreeMap::new();
        if let Some(exp_val) = obj.get("expected") {
            match exp_val {
                JsonValue::Object(em) => {
                    for (k, v) in em {
                        match v {
                            JsonValue::Str(s) => {
                                expected.insert(k.clone(), ExpectedValue::Sym(s.clone()));
                            }
                            JsonValue::Array(arr) => {
                                let mut set = BTreeSet::new();
                                for item in arr {
                                    match item {
                                        JsonValue::Str(s) => {
                                            set.insert(s.clone());
                                        }
                                        _ => {
                                            return Err(CoreError::InvalidInput(format!(
                                                "labeled line {}: expected tag array for '{}' must contain only strings",
                                                idx + 1,
                                                k
                                            )))
                                        }
                                    }
                                }
                                expected.insert(k.clone(), ExpectedValue::Set(set));
                            }
                            _ => {
                                return Err(CoreError::InvalidInput(format!(
                                    "labeled line {}: expected value for '{}' must be a string or array of strings",
                                    idx + 1,
                                    k
                                )))
                            }
                        }
                    }
                }
                _ => {
                    return Err(CoreError::InvalidInput(format!(
                        "labeled line {}: 'expected' must be a JSON object",
                        idx + 1
                    )))
                }
            }
        }
        records.push(LabeledRecord {
            id,
            state,
            expected,
        });
    }
    Ok(records)
}

// --- Exact Rational Metric Helpers ---

#[derive(Debug, Clone, Copy)]
pub(crate) struct ConfusionEval {
    pub(crate) precision: Option<Rational>,
    pub(crate) recall: Option<Rational>,
    pub(crate) fpr: Option<Rational>,
    pub(crate) fnr: Option<Rational>,
    pub(crate) accuracy: Option<Rational>,
    pub(crate) f1: Option<Rational>,
    pub(crate) weighted_cost: Rational,
    pub(crate) metrics_feasible: bool,
}

/// Evaluates exact binary confusion ratios, weighted cost, and metric constraints
/// (`max_fpr`, `min_precision`, `min_recall`). Callers combine `metrics_feasible`
/// with any interval- or region-level `min_margin` check.
pub(crate) fn eval_confusion_metrics(
    tp: usize,
    fp: usize,
    tn: usize,
    fn_count: usize,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
) -> Result<ConfusionEval, CoreError> {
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

    let fpr_ok = constraints
        .max_fpr
        .is_none_or(|cap| fpr.is_none_or(|v| v <= cap));
    let prec_ok = constraints
        .min_precision
        .is_none_or(|floor| precision.is_some_and(|v| v >= floor));
    let rec_ok = constraints
        .min_recall
        .is_none_or(|floor| recall.is_some_and(|v| v >= floor));

    Ok(ConfusionEval {
        precision,
        recall,
        fpr,
        fnr,
        accuracy,
        f1,
        weighted_cost,
        metrics_feasible: fpr_ok && prec_ok && rec_ok,
    })
}

pub(crate) fn exact_ratio(num: usize, den: usize) -> Option<Rational> {
    if den == 0 {
        None
    } else {
        Rational::new(num as i128, den as i128).ok()
    }
}

/// Formats a fraction as a percentage with two decimals.
///
/// If `r * 100` is not representable in `i128`, returns `"n/a"` rather than a
/// misleading `0.00%`; the result is always valid inside HTML text and JSON
/// strings.
pub fn format_pct(r: Rational) -> String {
    match r.checked_mul(Rational::from_int(100)) {
        Ok(pct) => format!("{}%", pct.to_fixed_decimal(2)),
        Err(_) => "n/a".to_string(),
    }
}

/// `format_pct` for a number that need not fit `Rational`.
pub fn format_pct_wide(w: &WideRational) -> String {
    format!("{}%", w.times(100).to_fixed_decimal(2))
}

fn outcome_matches_expected(outcome: &Outcome<ScalarValue>, expected: &ExpectedValue) -> bool {
    match (outcome, expected) {
        (Outcome::Determined(ScalarValue::Sym(s)), ExpectedValue::Sym(e)) => s == e,
        (Outcome::Determined(ScalarValue::Set(set)), ExpectedValue::Set(e)) => set == e,
        _ => false,
    }
}

fn outcome_is_positive(outcome: &Outcome<ScalarValue>, positive_label: &str) -> Option<bool> {
    match outcome {
        Outcome::Determined(ScalarValue::Sym(s)) => Some(s == positive_label),
        Outcome::Determined(ScalarValue::Set(set)) => Some(set.contains(positive_label)),
        _ => None,
    }
}

fn outcome_label_key(outcome: &Outcome<ScalarValue>) -> String {
    match outcome {
        Outcome::Determined(ScalarValue::Sym(s)) => s.clone(),
        Outcome::Determined(ScalarValue::Set(set)) => {
            let items: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
            format!("{{{}}}", items.join(", "))
        }
        Outcome::Determined(ScalarValue::Num(r)) => r.to_exact_string(),
        Outcome::Unresolved(m) => format!("unresolved({})", m),
        Outcome::OutsideScope(b) => format!("outsideScope({})", b),
    }
}

pub(crate) fn ensure_categorical_output(
    graph: &FormulaGraph,
    output: &str,
) -> Result<ValueType, CoreError> {
    let ndef = graph
        .node_def(output)
        .ok_or_else(|| CoreError::InvalidInput(format!("unknown output node '{}'", output)))?;
    match ndef.value_type {
        ValueType::Sym | ValueType::Set => Ok(ndef.value_type),
        ValueType::Num => Err(CoreError::TypeMismatch(format!(
            "output '{}' has numeric type; calibration and tuning require a categorical 'sym' or 'set' verdict node",
            output
        ))),
        ValueType::Any => Ok(ValueType::Any),
    }
}

// --- Ground-Truth Calibration & Forensics ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryMetrics {
    pub positive_label: String,
    pub tp: usize,
    pub fp: usize,
    pub tn: usize,
    pub fn_count: usize,
    pub precision: Option<Rational>,
    pub recall: Option<Rational>,
    pub fpr: Option<Rational>,
    pub fnr: Option<Rational>,
    pub f1: Option<Rational>,
}

impl BinaryMetrics {
    fn from_counts(
        positive_label: String,
        tp: usize,
        fp: usize,
        tn: usize,
        fn_count: usize,
    ) -> Self {
        Self {
            positive_label,
            tp,
            fp,
            tn,
            fn_count,
            precision: exact_ratio(tp, tp + fp),
            recall: exact_ratio(tp, tp + fn_count),
            fpr: exact_ratio(fp, fp + tn),
            fnr: exact_ratio(fn_count, tp + fn_count),
            f1: exact_ratio(2 * tp, 2 * tp + fp + fn_count),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchBlame {
    pub branch_id: String,
    pub total: usize,
    pub correct: usize,
    pub incorrect: usize,
    pub fp: usize,
    pub fn_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    FalsePositive,
    FalseNegative,
    Misclassified,
    NonDetermined,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::FalsePositive => "false_positive",
            ErrorKind::FalseNegative => "false_negative",
            ErrorKind::Misclassified => "misclassified",
            ErrorKind::NonDetermined => "non_determined",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginClass {
    NearMiss,
    Reachable,
    StructuralLocked,
}

impl MarginClass {
    pub fn as_str(self) -> &'static str {
        match self {
            MarginClass::NearMiss => "near_miss",
            MarginClass::Reachable => "reachable",
            MarginClass::StructuralLocked => "structural_locked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorForensic {
    pub id: String,
    pub expected: String,
    pub predicted: String,
    pub error_kind: ErrorKind,
    pub active_branches: BTreeSet<String>,
    pub margin_class: MarginClass,
    pub closest_axis: Option<String>,
    pub closest_delta: Option<Rational>,
    pub closest_normalized_margin: Option<Rational>,
    pub flip_detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingleCalibration {
    pub graph_id: String,
    pub total_records: usize,
    pub labeled_records: usize,
    pub determined_records: usize,
    pub unresolved_records: usize,
    pub outside_scope_records: usize,
    pub correct_records: usize,
    pub incorrect_records: usize,
    pub accuracy: Option<Rational>,
    pub confusion_matrix: BTreeMap<String, BTreeMap<String, usize>>,
    pub binary: Option<BinaryMetrics>,
    pub branch_blame: Vec<BranchBlame>,
    pub error_forensics: Vec<ErrorForensic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalibrateComparison {
    pub graph_b: SingleCalibration,
    pub fixed_ids: Vec<String>,
    pub regressed_ids: Vec<String>,
    pub still_wrong_ids: Vec<String>,
    pub accuracy_delta: Option<Rational>,
    pub fp_delta: Option<isize>,
    pub fn_delta: Option<isize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalibrateReport {
    pub output: String,
    pub positive_label: Option<String>,
    pub primary: SingleCalibration,
    pub comparison: Option<CalibrateComparison>,
}

fn calibrate_single(
    graph: &FormulaGraph,
    records: &[LabeledRecord],
    output: &str,
    positive_label: Option<&str>,
) -> Result<(SingleCalibration, BTreeMap<String, bool>), CoreError> {
    let out_ty = ensure_categorical_output(graph, output)?;
    let out_list = vec![output.to_string()];
    let near_miss_cutoff = Rational::new(1, 10)?;

    let mut labeled_records = 0usize;
    let mut determined_records = 0usize;
    let mut unresolved_records = 0usize;
    let mut outside_scope_records = 0usize;
    let mut correct_records = 0usize;
    let mut incorrect_records = 0usize;

    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut tn = 0usize;
    let mut fn_count = 0usize;

    let mut confusion_matrix: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut branch_map: BTreeMap<String, BranchBlame> = BTreeMap::new();
    let mut error_forensics: Vec<ErrorForensic> = Vec::new();
    let mut row_correct: BTreeMap<String, bool> = BTreeMap::new();

    for rec in records {
        let Some(exp) = rec.expected.get(output) else {
            continue;
        };
        labeled_records += 1;

        let ev = eval_point(graph, &rec.state, None, &out_list)?;
        let out_val = ev.outputs.get(output).ok_or_else(|| {
            CoreError::Internal(format!("missing output '{}' in point eval", output))
        })?;

        let exp_key = exp.display_text();
        let pred_key = outcome_label_key(out_val);
        *confusion_matrix
            .entry(exp_key.clone())
            .or_default()
            .entry(pred_key.clone())
            .or_insert(0) += 1;

        let mut is_fp = false;
        let mut is_fn = false;

        let is_determined = match out_val {
            Outcome::Determined(_) => {
                determined_records += 1;
                true
            }
            Outcome::Unresolved(_) => {
                unresolved_records += 1;
                false
            }
            Outcome::OutsideScope(_) => {
                outside_scope_records += 1;
                false
            }
        };

        let is_correct = if is_determined {
            if let Some(pos) = positive_label {
                let exp_pos = exp.is_positive(pos);
                let pred_pos = outcome_is_positive(out_val, pos).unwrap_or(false);
                match (exp_pos, pred_pos) {
                    (true, true) => {
                        tp += 1;
                        true
                    }
                    (false, true) => {
                        fp += 1;
                        is_fp = true;
                        false
                    }
                    (false, false) => {
                        tn += 1;
                        true
                    }
                    (true, false) => {
                        fn_count += 1;
                        is_fn = true;
                        false
                    }
                }
            } else {
                outcome_matches_expected(out_val, exp)
            }
        } else {
            false
        };

        if is_determined {
            if is_correct {
                correct_records += 1;
            } else {
                incorrect_records += 1;
            }
            row_correct.insert(rec.id.clone(), is_correct);
        } else {
            row_correct.insert(rec.id.clone(), false);
        }

        for b in &ev.active_branches {
            let entry = branch_map.entry(b.clone()).or_insert_with(|| BranchBlame {
                branch_id: b.clone(),
                total: 0,
                correct: 0,
                incorrect: 0,
                fp: 0,
                fn_count: 0,
            });
            entry.total += 1;
            if is_determined {
                if is_correct {
                    entry.correct += 1;
                } else {
                    entry.incorrect += 1;
                }
                if is_fp {
                    entry.fp += 1;
                }
                if is_fn {
                    entry.fn_count += 1;
                }
            }
        }

        if !is_correct {
            let error_kind = if !is_determined {
                ErrorKind::NonDetermined
            } else if is_fp {
                ErrorKind::FalsePositive
            } else if is_fn {
                ErrorKind::FalseNegative
            } else {
                ErrorKind::Misclassified
            };

            let (margin_class, closest_axis, closest_delta, closest_norm, flip_detail) =
                if is_determined {
                    let rank = rank_axes(graph, &rec.state, &out_list)?;
                    let mut best_flip: Option<(String, Rational, Rational, String)> = None;
                    for ax in &rank.axes {
                        if ax.pruned_zero_influence {
                            continue;
                        }
                        let cand_info = if out_ty == ValueType::Set {
                            ax.nearest_label_flip.as_ref().or(ax
                                .nearest_boundary
                                .as_ref()
                                .filter(|b| !b.tag_flips.is_empty()))
                        } else {
                            ax.nearest_label_flip.as_ref()
                        };
                        if let Some(info) = cand_info {
                            let detail = if let Some((l, r)) = info.label_flips.get(output) {
                                format!(
                                    "{} ({} -> {}) at {}={}",
                                    output,
                                    l,
                                    r,
                                    ax.axis,
                                    format_human_rational(info.at)
                                )
                            } else {
                                format!(
                                    "{} boundary at {}={}",
                                    info.kind.as_str(),
                                    ax.axis,
                                    format_human_rational(info.at)
                                )
                            };
                            let take = match &best_flip {
                                None => true,
                                Some((_, _, prev_norm, _)) => info.normalized_margin < *prev_norm,
                            };
                            if take {
                                best_flip = Some((
                                    ax.axis.clone(),
                                    info.signed_delta,
                                    info.normalized_margin,
                                    detail,
                                ));
                            }
                        }
                    }
                    match best_flip {
                        Some((axis, delta, norm, detail)) => {
                            let mc = if norm <= near_miss_cutoff {
                                MarginClass::NearMiss
                            } else {
                                MarginClass::Reachable
                            };
                            (mc, Some(axis), Some(delta), Some(norm), Some(detail))
                        }
                        None => (MarginClass::StructuralLocked, None, None, None, None),
                    }
                } else {
                    (MarginClass::StructuralLocked, None, None, None, None)
                };

            error_forensics.push(ErrorForensic {
                id: rec.id.clone(),
                expected: exp_key,
                predicted: pred_key,
                error_kind,
                active_branches: ev.active_branches,
                margin_class,
                closest_axis,
                closest_delta,
                closest_normalized_margin: closest_norm,
                flip_detail,
            });
        }
    }

    let mut branch_blame: Vec<BranchBlame> = branch_map.into_values().collect();
    branch_blame.sort_by(|a, b| {
        b.fp.cmp(&a.fp)
            .then_with(|| b.incorrect.cmp(&a.incorrect))
            .then_with(|| b.total.cmp(&a.total))
            .then_with(|| a.branch_id.cmp(&b.branch_id))
    });

    error_forensics.sort_by(|a, b| {
        let rank_mc = |m: MarginClass| match m {
            MarginClass::NearMiss => 0u8,
            MarginClass::Reachable => 1u8,
            MarginClass::StructuralLocked => 2u8,
        };
        rank_mc(a.margin_class)
            .cmp(&rank_mc(b.margin_class))
            .then_with(
                || match (&a.closest_normalized_margin, &b.closest_normalized_margin) {
                    (Some(x), Some(y)) => x.cmp(y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                },
            )
            .then_with(|| a.id.cmp(&b.id))
    });

    let accuracy = exact_ratio(correct_records, determined_records);
    let binary =
        positive_label.map(|pos| BinaryMetrics::from_counts(pos.to_string(), tp, fp, tn, fn_count));

    Ok((
        SingleCalibration {
            graph_id: graph.id.clone(),
            total_records: records.len(),
            labeled_records,
            determined_records,
            unresolved_records,
            outside_scope_records,
            correct_records,
            incorrect_records,
            accuracy,
            confusion_matrix,
            binary,
            branch_blame,
            error_forensics,
        },
        row_correct,
    ))
}

pub fn calibrate_corpus(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    records: &[LabeledRecord],
    output: &str,
    positive_label: Option<&str>,
) -> Result<CalibrateReport, CoreError> {
    let (primary, map_a) = calibrate_single(graph_a, records, output, positive_label)?;
    let comparison = if let Some(gb) = graph_b {
        let (cal_b, map_b) = calibrate_single(gb, records, output, positive_label)?;
        let mut fixed_ids = Vec::new();
        let mut regressed_ids = Vec::new();
        let mut still_wrong_ids = Vec::new();
        for (id, ok_a) in &map_a {
            let ok_b = map_b.get(id).copied().unwrap_or(false);
            match (*ok_a, ok_b) {
                (false, true) => fixed_ids.push(id.clone()),
                (true, false) => regressed_ids.push(id.clone()),
                (false, false) => still_wrong_ids.push(id.clone()),
                (true, true) => {}
            }
        }
        let accuracy_delta = match (primary.accuracy, cal_b.accuracy) {
            (Some(a), Some(b)) => b.checked_sub(a).ok(),
            _ => None,
        };
        let (fp_delta, fn_delta) = match (&primary.binary, &cal_b.binary) {
            (Some(ba), Some(bb)) => (
                Some(bb.fp as isize - ba.fp as isize),
                Some(bb.fn_count as isize - ba.fn_count as isize),
            ),
            _ => (None, None),
        };
        Some(CalibrateComparison {
            graph_b: cal_b,
            fixed_ids,
            regressed_ids,
            still_wrong_ids,
            accuracy_delta,
            fp_delta,
            fn_delta,
        })
    } else {
        None
    };

    Ok(CalibrateReport {
        output: output.to_string(),
        positive_label: positive_label.map(|s| s.to_string()),
        primary,
        comparison,
    })
}

// --- Exact Continuous 1D Parameter / Threshold Tuning ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuneObjective {
    F1,
    Cost,
    Recall,
    Precision,
    Accuracy,
}

impl TuneObjective {
    pub fn as_str(self) -> &'static str {
        match self {
            TuneObjective::F1 => "f1",
            TuneObjective::Cost => "cost",
            TuneObjective::Recall => "recall",
            TuneObjective::Precision => "precision",
            TuneObjective::Accuracy => "accuracy",
        }
    }

    pub fn parse(s: &str) -> Result<Self, CoreError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "f1" => Ok(TuneObjective::F1),
            "cost" => Ok(TuneObjective::Cost),
            "recall" => Ok(TuneObjective::Recall),
            "precision" => Ok(TuneObjective::Precision),
            "accuracy" => Ok(TuneObjective::Accuracy),
            other => Err(CoreError::InvalidInput(format!(
                "unknown tune objective '{}' (expected f1, cost, recall, precision, or accuracy)",
                other
            ))),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TuneConstraints {
    pub max_fpr: Option<Rational>,
    pub min_precision: Option<Rational>,
    pub min_recall: Option<Rational>,
    pub min_margin: Option<Rational>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PredClass {
    Positive,
    Negative,
    Unresolved,
    OutsideScope,
}

impl PredClass {
    /// The name a report gives the class.
    pub(crate) fn name(self) -> &'static str {
        match self {
            PredClass::Positive => "positive",
            PredClass::Negative => "negative",
            PredClass::Unresolved => "unresolved",
            PredClass::OutsideScope => "outside_scope",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ConfusionTuple {
    tp: usize,
    fp: usize,
    tn: usize,
    fn_count: usize,
    unresolved: usize,
    outside_scope: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneInterval {
    pub index: usize,
    pub interval: Interval,
    pub width: Rational,
    /// Exact normalized box half-width margin `width / (2 * (hi - lo))` in `[0, 1/2]`.
    pub margin: Rational,
    pub witness: Rational,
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
    pub left_flip_ids: Vec<String>,
    pub right_flip_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneReport {
    pub graph_id: String,
    pub axis: String,
    pub lo: Rational,
    pub hi: Rational,
    pub output: String,
    pub positive_label: String,
    pub objective: TuneObjective,
    pub fp_cost: Rational,
    pub fn_cost: Rational,
    pub constraints: TuneConstraints,
    pub total_records: usize,
    pub evaluated_records: usize,
    pub skipped_unlabeled: usize,
    pub intervals: Vec<TuneInterval>,
    pub best: Option<TuneInterval>,
    pub pareto_frontier: Vec<TuneInterval>,
}

fn regime_pred_class(
    outcome: &Outcome<CellFormula>,
    positive_label: &str,
) -> Result<PredClass, CoreError> {
    match outcome {
        Outcome::Determined(CellFormula::Sym(s)) => {
            if s == positive_label {
                Ok(PredClass::Positive)
            } else {
                Ok(PredClass::Negative)
            }
        }
        Outcome::Determined(CellFormula::Set(set)) => {
            if set.contains(positive_label) {
                Ok(PredClass::Positive)
            } else {
                Ok(PredClass::Negative)
            }
        }
        Outcome::Unresolved(_) => Ok(PredClass::Unresolved),
        Outcome::OutsideScope(_) => Ok(PredClass::OutsideScope),
        Outcome::Determined(CellFormula::Num(_)) => Err(CoreError::TypeMismatch(
            "numeric cell encountered during categorical threshold tuning".to_string(),
        )),
    }
}

pub fn compare_objective_1d(
    a: &TuneInterval,
    b: &TuneInterval,
    objective: TuneObjective,
) -> std::cmp::Ordering {
    let opt_desc = |x: Option<Rational>, y: Option<Rational>| match (x, y) {
        (Some(vx), Some(vy)) => vy.cmp(&vx),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    };
    match objective {
        TuneObjective::F1 => opt_desc(a.f1, b.f1),
        TuneObjective::Recall => opt_desc(a.recall, b.recall),
        TuneObjective::Precision => opt_desc(a.precision, b.precision),
        TuneObjective::Accuracy => opt_desc(a.accuracy, b.accuracy),
        TuneObjective::Cost => a.weighted_cost.cmp(&b.weighted_cost),
    }
}

fn compare_tune_candidates(
    a: &TuneInterval,
    b: &TuneInterval,
    objective: TuneObjective,
) -> std::cmp::Ordering {
    compare_objective_1d(a, b, objective)
        .then_with(|| b.margin.cmp(&a.margin))
        .then_with(|| b.width.cmp(&a.width))
        .then_with(|| a.fp.cmp(&b.fp))
        .then_with(|| b.tp.cmp(&a.tp))
        .then_with(|| a.interval.lo.cmp(&b.interval.lo))
}

#[allow(clippy::too_many_arguments)]
pub fn tune_1d(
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
) -> Result<TuneReport, CoreError> {
    if graph.param_def(axis).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "unknown tune parameter '{}'",
            axis
        )));
    }
    if lo > hi {
        return Err(CoreError::InvalidRange(format!(
            "tune min ({}) exceeds max ({})",
            lo, hi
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

    let out_list = vec![output.to_string()];
    let mut breakpoints: BTreeSet<Rational> = BTreeSet::new();
    breakpoints.insert(lo);
    breakpoints.insert(hi);

    struct RecSweep {
        id: String,
        truth_pos: bool,
        segs: Vec<(Interval, PredClass)>,
    }

    let mut sweeps: Vec<RecSweep> = Vec::new();
    let mut skipped_unlabeled = 0usize;

    for rec in records {
        let Some(exp) = rec.expected.get(output) else {
            skipped_unlabeled += 1;
            continue;
        };
        let mut sweep_state = rec.state.clone();
        sweep_state.params.remove(axis);
        let atlas = discretize_1d(graph, axis, lo, hi, &sweep_state, &out_list)?;
        let mut segs = Vec::with_capacity(atlas.regimes.len());
        for reg in &atlas.regimes {
            let ro = reg.outputs.get(output).ok_or_else(|| {
                CoreError::Internal(format!("missing output '{}' in regime", output))
            })?;
            let pc = regime_pred_class(&ro.formula, positive_label)?;
            breakpoints.insert(reg.interval.lo);
            breakpoints.insert(reg.interval.hi);
            segs.push((reg.interval, pc));
        }
        sweeps.push(RecSweep {
            id: rec.id.clone(),
            truth_pos: exp.is_positive(positive_label),
            segs,
        });
    }

    let pts: Vec<Rational> = breakpoints.into_iter().collect();
    let mut elem_cells: Vec<Interval> = Vec::with_capacity(pts.len() * 2);
    for i in 0..pts.len() {
        elem_cells.push(Interval::point(pts[i]));
        if i + 1 < pts.len() {
            elem_cells.push(Interval::open(pts[i], pts[i + 1]));
        }
    }

    let mut cursors: Vec<usize> = vec![0; sweeps.len()];

    struct MergedCell {
        interval: Interval,
        counts: ConfusionTuple,
        first_preds: Vec<PredClass>,
        last_preds: Vec<PredClass>,
    }

    let mut merged: Vec<MergedCell> = Vec::new();

    for cell in elem_cells {
        let mut counts = ConfusionTuple {
            tp: 0,
            fp: 0,
            tn: 0,
            fn_count: 0,
            unresolved: 0,
            outside_scope: 0,
        };
        let mut preds = Vec::with_capacity(sweeps.len());

        for (r_idx, sw) in sweeps.iter().enumerate() {
            let cur = &mut cursors[r_idx];
            if cell.is_point() {
                while *cur + 1 < sw.segs.len() {
                    let iv = sw.segs[*cur].0;
                    if iv.hi < cell.lo || (iv.hi == cell.lo && !iv.hi_inc) {
                        *cur += 1;
                    } else {
                        break;
                    }
                }
            } else {
                while *cur + 1 < sw.segs.len() {
                    let iv = sw.segs[*cur].0;
                    if iv.hi <= cell.lo {
                        *cur += 1;
                    } else {
                        break;
                    }
                }
            }

            let (iv, pc) = sw.segs[*cur];
            let covered = if cell.is_point() {
                iv.contains(cell.lo)
            } else {
                iv.covers_open(cell.lo, cell.hi)
            };
            if !covered {
                return Err(CoreError::Internal(format!(
                    "sweep partition coverage failure for record '{}' on cell {}",
                    sw.id, cell
                )));
            }
            preds.push(pc);
            match (sw.truth_pos, pc) {
                (true, PredClass::Positive) => counts.tp += 1,
                (false, PredClass::Positive) => counts.fp += 1,
                (false, PredClass::Negative) => counts.tn += 1,
                (true, PredClass::Negative) => counts.fn_count += 1,
                (_, PredClass::Unresolved) => counts.unresolved += 1,
                (_, PredClass::OutsideScope) => counts.outside_scope += 1,
            }
        }

        if let Some(last) = merged.last_mut() {
            if last.counts == counts {
                last.interval.hi = cell.hi;
                last.interval.hi_inc = cell.hi_inc;
                last.last_preds = preds;
                continue;
            }
        }
        merged.push(MergedCell {
            interval: cell,
            counts,
            first_preds: preds.clone(),
            last_preds: preds,
        });
    }

    let mut intervals: Vec<TuneInterval> = Vec::with_capacity(merged.len());
    for (idx, m) in merged.iter().enumerate() {
        let mut left_flip_ids = Vec::new();
        if idx > 0 {
            let prev = &merged[idx - 1];
            for (r_idx, sw) in sweeps.iter().enumerate() {
                if prev.last_preds[r_idx] != m.first_preds[r_idx] {
                    left_flip_ids.push(sw.id.clone());
                }
            }
        }
        let mut right_flip_ids = Vec::new();
        if idx + 1 < merged.len() {
            let next = &merged[idx + 1];
            for (r_idx, sw) in sweeps.iter().enumerate() {
                if m.last_preds[r_idx] != next.first_preds[r_idx] {
                    right_flip_ids.push(sw.id.clone());
                }
            }
        }

        let c = m.counts;
        let width = m.interval.hi.checked_sub(m.interval.lo)?;
        let margin = interval_margin(m.interval, lo, hi)?;
        let witness = m.interval.midpoint()?;
        let ev =
            eval_confusion_metrics(c.tp, c.fp, c.tn, c.fn_count, fp_cost, fn_cost, constraints)?;
        let margin_ok = constraints.min_margin.is_none_or(|floor| margin >= floor);
        let feasible = ev.metrics_feasible && margin_ok;

        intervals.push(TuneInterval {
            index: idx,
            interval: m.interval,
            width,
            margin,
            witness,
            tp: c.tp,
            fp: c.fp,
            tn: c.tn,
            fn_count: c.fn_count,
            unresolved: c.unresolved,
            outside_scope: c.outside_scope,
            precision: ev.precision,
            recall: ev.recall,
            fpr: ev.fpr,
            fnr: ev.fnr,
            accuracy: ev.accuracy,
            f1: ev.f1,
            weighted_cost: ev.weighted_cost,
            feasible,
            left_flip_ids,
            right_flip_ids,
        });
    }

    let mut feasible_cands: Vec<TuneInterval> =
        intervals.iter().filter(|i| i.feasible).cloned().collect();
    feasible_cands.sort_by(|a, b| compare_tune_candidates(a, b, objective));
    let best = feasible_cands.into_iter().next();

    // Non-dominated exact Pareto frontier on (fpr asc, recall desc), deduplicated by widest interval.
    let mut best_by_point: BTreeMap<(Rational, Rational), TuneInterval> = BTreeMap::new();
    for iv in &intervals {
        if let (Some(fpr), Some(rec)) = (iv.fpr, iv.recall) {
            let key = (fpr, rec);
            let replace = match best_by_point.get(&key) {
                None => true,
                Some(prev) => {
                    iv.width > prev.width
                        || (iv.width == prev.width && iv.interval.lo < prev.interval.lo)
                }
            };
            if replace {
                best_by_point.insert(key, iv.clone());
            }
        }
    }
    let unique_pts: Vec<((Rational, Rational), TuneInterval)> = best_by_point.into_iter().collect();
    let mut pareto_frontier: Vec<((Rational, Rational), TuneInterval)> = Vec::new();
    for ((cf, cr), cand) in &unique_pts {
        let dominated = unique_pts
            .iter()
            .any(|((of, or), _)| of <= cf && or >= cr && (of < cf || or > cr));
        if !dominated {
            pareto_frontier.push(((*cf, *cr), cand.clone()));
        }
    }
    pareto_frontier.sort_by(|((af, ar), a), ((bf, br), b)| {
        af.cmp(bf)
            .then_with(|| br.cmp(ar))
            .then_with(|| a.interval.lo.cmp(&b.interval.lo))
    });
    let pareto_frontier: Vec<TuneInterval> =
        pareto_frontier.into_iter().map(|(_, iv)| iv).collect();

    Ok(TuneReport {
        graph_id: graph.id.clone(),
        axis: axis.to_string(),
        lo,
        hi,
        output: output.to_string(),
        positive_label: positive_label.to_string(),
        objective,
        fp_cost,
        fn_cost,
        constraints: constraints.clone(),
        total_records: records.len(),
        evaluated_records: sweeps.len(),
        skipped_unlabeled,
        intervals,
        best,
        pareto_frontier,
    })
}

// --- Plain-English Decision Explainability ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StabilityLevel {
    LockedByOverride,
    Borderline,
    Moderate,
    Stable,
}

impl StabilityLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            StabilityLevel::LockedByOverride => "locked_by_override",
            StabilityLevel::Borderline => "borderline",
            StabilityLevel::Moderate => "moderate",
            StabilityLevel::Stable => "stable",
        }
    }

    pub fn human_label(self) -> &'static str {
        match self {
            StabilityLevel::LockedByOverride => "LOCKED BY POLICY OVERRIDE",
            StabilityLevel::Borderline => "BORDERLINE",
            StabilityLevel::Moderate => "MODERATE MARGIN",
            StabilityLevel::Stable => "STABLE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveRuleNote {
    pub node_id: String,
    pub description: Option<String>,
    pub citations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionableRecommendation {
    pub axis: String,
    pub current_value: Rational,
    pub exact_target: Rational,
    pub exact_delta: Rational,
    pub attained: bool,
    pub actionable_target: Option<Rational>,
    pub actionable_delta: Option<Rational>,
    pub step: Option<Rational>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplainReport {
    pub graph_id: String,
    pub graph_title: String,
    pub outputs: Vec<String>,
    pub base_outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub defaulted: BTreeSet<String>,
    pub stability: StabilityLevel,
    pub headline: String,
    pub decision_lines: Vec<String>,
    pub stability_summary: String,
    pub closest_tipping_point: Option<String>,
    pub active_branches: BTreeSet<String>,
    pub active_rules: Vec<ActiveRuleNote>,
    pub sensitivity: RankAxesReport,
    pub recommendation: Option<ActionableRecommendation>,
}

fn format_outcome_plain(outcome: &Outcome<ScalarValue>) -> String {
    match outcome {
        Outcome::Determined(ScalarValue::Num(r)) => format_human_rational(*r),
        Outcome::Determined(ScalarValue::Sym(s)) => format!("\"{}\"", s),
        Outcome::Determined(ScalarValue::Set(set)) => {
            if set.is_empty() {
                "none".to_string()
            } else {
                let items: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
                items.join(", ")
            }
        }
        Outcome::Unresolved(m) => format!("unresolved (missing: {})", m),
        Outcome::OutsideScope(b) => format!("outside scope ({})", b),
    }
}

pub fn explain_point(
    graph: &FormulaGraph,
    state: &StateInput,
    requested_outputs: &[String],
    targets: &[Constraint],
    step: Option<Rational>,
) -> Result<ExplainReport, CoreError> {
    let out_ids = select_outputs(graph, requested_outputs)?;
    let ev = eval_point(graph, state, None, &out_ids)?;
    let sensitivity = rank_axes(graph, state, &out_ids)?;

    let mut active_rules = Vec::new();
    let mut seen_nodes = BTreeSet::new();
    for oid in &out_ids {
        if seen_nodes.insert(oid.clone()) {
            if let Some(ndef) = graph.node_def(oid) {
                active_rules.push(ActiveRuleNote {
                    node_id: ndef.id.clone(),
                    description: ndef.description.clone(),
                    citations: ndef.citations.clone(),
                });
            }
        }
    }
    for ndef in &graph.nodes {
        if seen_nodes.contains(&ndef.id) {
            continue;
        }
        let cited = ndef.citations.iter().any(|c| ev.citations.contains(c));
        let branch_hit = ev
            .active_branches
            .iter()
            .any(|b| b == &ndef.id || b.starts_with(&format!("{}:", ndef.id)));
        if cited || branch_hit {
            seen_nodes.insert(ndef.id.clone());
            active_rules.push(ActiveRuleNote {
                node_id: ndef.id.clone(),
                description: ndef.description.clone(),
                citations: ndef.citations.clone(),
            });
        }
    }

    let mut decision_lines = Vec::new();
    let mut headline_parts = Vec::new();
    for oid in &out_ids {
        if let Some(val) = ev.outputs.get(oid) {
            let formatted = format_outcome_plain(val);
            headline_parts.push(format!("{} = {}", oid, formatted));
            let desc_suffix = graph
                .node_def(oid)
                .and_then(|n| n.description.as_ref())
                .map(|d| format!(" — {}", d))
                .unwrap_or_default();
            decision_lines.push(format!("{}: {}{}", oid, formatted, desc_suffix));
        }
    }

    let borderline_cap = Rational::new(1, 10)?;
    let moderate_cap = Rational::new(1, 4)?;

    let all_pruned =
        !sensitivity.axes.is_empty() && sensitivity.axes.iter().all(|a| a.pruned_zero_influence);

    let top_flip_axis = sensitivity.axes.iter().find_map(|a| {
        (!a.pruned_zero_influence)
            .then_some(a.nearest_label_flip.as_ref())
            .flatten()
            .map(|info| (a, info))
    });

    let top_any_axis = sensitivity.axes.iter().find_map(|a| {
        (!a.pruned_zero_influence)
            .then_some(a.nearest_boundary.as_ref())
            .flatten()
            .map(|info| (a, info))
    });

    let stability = if all_pruned {
        StabilityLevel::LockedByOverride
    } else if let Some((_, info)) = top_flip_axis.or(top_any_axis) {
        let norm = info.normalized_margin;
        if norm <= borderline_cap {
            StabilityLevel::Borderline
        } else if norm <= moderate_cap {
            StabilityLevel::Moderate
        } else {
            StabilityLevel::Stable
        }
    } else {
        StabilityLevel::Stable
    };

    let stability_summary = match stability {
        StabilityLevel::LockedByOverride => format!(
            "Decision is locked by current categorical circumstances — all {} bounded numeric signals were pruned to zero influence.",
            sensitivity.axes.len()
        ),
        StabilityLevel::Borderline => {
            "Decision is borderline: a small movement (<= 10% of range) on a single signal flips the outcome.".to_string()
        }
        StabilityLevel::Moderate => {
            "Decision has a moderate safety margin (10%–25% of range to the nearest single-signal flip).".to_string()
        }
        StabilityLevel::Stable => {
            "Decision is stable: no single bounded signal is close to flipping the outcome.".to_string()
        }
    };

    let closest_tipping_point = if all_pruned {
        Some(format!(
            "No numeric tipping point exists under current circumstances (all {} bounded axes are pruned).",
            sensitivity.axes.len()
        ))
    } else if let Some((ax, info)) = top_flip_axis.or(top_any_axis) {
        let verb = if info.signed_delta.is_negative() {
            "lowering"
        } else {
            "raising"
        };
        let mag = info.distance;
        let flip_phrase = if let Some((node, (l, r))) = info.label_flips.iter().next() {
            let (from_s, to_s) = if info.signed_delta.is_negative() {
                (r, l)
            } else {
                (l, r)
            };
            format!("flips {} from \"{}\" to \"{}\"", node, from_s, to_s)
        } else if let Some((node, jump)) = info.value_jumps.iter().next() {
            format!(
                "hits a cliff on {} (jump of {})",
                node,
                format_human_rational(*jump)
            )
        } else if let Some((node, jump)) = info.slope_jumps.iter().next() {
            format!(
                "hits a kink on {} (slope change {})",
                node,
                format_human_rational(*jump)
            )
        } else {
            format!("crosses a {} boundary", info.kind.as_str())
        };
        Some(format!(
            "{} {} by {} (from {} to {}) {} ({} of full [{}, {}] range).",
            verb,
            ax.axis,
            format_human_rational(mag),
            format_human_rational(ax.current_value),
            format_human_rational(info.at),
            flip_phrase,
            format_pct(info.normalized_margin),
            format_human_rational(ax.lo),
            format_human_rational(ax.hi)
        ))
    } else {
        None
    };

    let recommendation = if !targets.is_empty() {
        let mut best_rec: Option<(Rational, ActionableRecommendation)> = None;
        let target_desc: Vec<String> = targets.iter().map(|t| t.to_expr_string()).collect();
        let target_joined = target_desc.join(" and ");

        for ax in &sensitivity.axes {
            let span = ax.hi.checked_sub(ax.lo)?;
            if span.is_zero() {
                continue;
            }
            let rep = flip_1d(
                graph,
                &ax.axis,
                ax.lo,
                ax.hi,
                ax.current_value,
                state,
                targets,
                &out_ids,
                step,
            )?;
            if rep.already_satisfied {
                let rec = ActionableRecommendation {
                    axis: ax.axis.clone(),
                    current_value: ax.current_value,
                    exact_target: ax.current_value,
                    exact_delta: Rational::ZERO,
                    attained: true,
                    actionable_target: Some(ax.current_value),
                    actionable_delta: Some(Rational::ZERO),
                    step,
                    summary: format!(
                        "Target ({}) is already satisfied at the current state.",
                        target_joined
                    ),
                };
                best_rec = Some((Rational::ZERO, rec));
                break;
            }
            if let Some(cand) = rep.best {
                let score_dist = cand
                    .actionable
                    .as_ref()
                    .map(|a| a.distance)
                    .unwrap_or(cand.distance);
                let norm = score_dist.checked_div(span)?;
                let verb = if cand.delta.is_negative() {
                    "lower"
                } else {
                    "raise"
                };
                let summary = if let Some(act) = &cand.actionable {
                    let act_mag = act.distance;
                    format!(
                        "To achieve {}, {} {} by {} (from {} to {}; exact boundary {}, step {} verified).",
                        target_joined,
                        verb,
                        ax.axis,
                        format_human_rational(act_mag),
                        format_human_rational(ax.current_value),
                        format_human_rational(act.target_at),
                        format_human_rational(cand.target_at),
                        format_human_rational(act.step)
                    )
                } else {
                    let bound_note = if cand.attained {
                        "exact"
                    } else {
                        "strictly past open boundary"
                    };
                    format!(
                        "To achieve {}, {} {} by {} (from {} to {}; {}).",
                        target_joined,
                        verb,
                        ax.axis,
                        format_human_rational(cand.distance),
                        format_human_rational(ax.current_value),
                        format_human_rational(cand.target_at),
                        bound_note
                    )
                };
                let rec = ActionableRecommendation {
                    axis: ax.axis.clone(),
                    current_value: ax.current_value,
                    exact_target: cand.target_at,
                    exact_delta: cand.delta,
                    attained: cand.attained,
                    actionable_target: cand.actionable.as_ref().map(|a| a.target_at),
                    actionable_delta: cand.actionable.as_ref().map(|a| a.delta),
                    step,
                    summary,
                };
                let take = match &best_rec {
                    None => true,
                    Some((prev_norm, _)) => norm < *prev_norm,
                };
                if take {
                    best_rec = Some((norm, rec));
                }
            }
        }
        best_rec.map(|(_, r)| r)
    } else {
        None
    };

    let headline = format!(
        "Decision: {} ({})",
        headline_parts.join(", "),
        stability.human_label()
    );

    Ok(ExplainReport {
        graph_id: graph.id.clone(),
        graph_title: graph.title.clone(),
        outputs: out_ids,
        base_outputs: ev.outputs,
        defaulted: ev.defaulted,
        stability,
        headline,
        decision_lines,
        stability_summary,
        closest_tipping_point,
        active_branches: ev.active_branches,
        active_rules,
        sensitivity,
        recommendation,
    })
}
