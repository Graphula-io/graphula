use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{
    parse_json, FormulaGraph, JsonValue, Outcome, Rational, ValueType, WideRational,
};

use crate::analysis::{
    duplicate_id_error, parse_record_state, rank_axes, record_context, RankAxesReport,
};
use crate::engine::{
    discretize_1d, discretize_line, eval_point, format_line_axis, resolve_param_line,
    select_outputs, Atlas, StateInput,
};
use crate::html::format_human_rational;
use crate::margin::interval_margin;
use crate::optimize::{flip_1d, Constraint};
use crate::pwa::{CellFormula, CoreError, Interval, ScalarValue};
use crate::set_axis::{flip_set_axis, format_set_exact, SetAxisSensitivity, DEFAULT_MAX_SET_BITS};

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
    let plan = crate::plan::EvalPlan::compile(graph)?;
    let mut scratch = crate::plan::EvalScratch::new();

    for rec in records {
        let Some(exp) = rec.expected.get(output) else {
            continue;
        };
        labeled_records += 1;

        let ev = plan.eval_point_by_names(&rec.state, &out_list, &mut scratch)?;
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
    /// Low-denominator exact rational inside the middle half of `interval` (equals `witness`
    /// whenever the midpoint already has at least as small a denominator).
    pub simple_witness: Rational,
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

/// Exact report for a 1D directional line search `p(t) = origin + t * direction`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneLineReport {
    /// Resolved origin coordinates for every pinned or swept parameter.
    pub origin: BTreeMap<String, Rational>,
    /// Active non-zero rational direction components (`d_j != 0`).
    pub direction: BTreeMap<String, Rational>,
    /// Exact 1D tuning report over scalar step `t in [t_lo, t_hi]`.
    pub report: TuneReport,
    /// Exact parameter vector `origin + best.witness * direction` when `report.best` is `Some`.
    pub best_point: Option<BTreeMap<String, Rational>>,
}

/// Evaluates `p(t) = origin + t * direction` at exact scalar `t`.
///
/// Fails closed if any active (non-zero) key in `direction` is missing from `origin`
/// or if checked rational arithmetic overflows.
pub fn line_point_at(
    origin: &BTreeMap<String, Rational>,
    direction: &BTreeMap<String, Rational>,
    t: Rational,
) -> Result<BTreeMap<String, Rational>, CoreError> {
    for (k, &d) in direction {
        if !d.is_zero() && !origin.contains_key(k) {
            return Err(CoreError::InvalidInput(format!(
                "missing origin coordinate for parameter '{}'",
                k
            )));
        }
    }
    let mut point = BTreeMap::new();
    for (k, &p0) in origin {
        let d = direction.get(k).copied().unwrap_or(Rational::ZERO);
        let coord = p0.checked_add(t.checked_mul(d)?)?;
        point.insert(k.clone(), coord);
    }
    Ok(point)
}

/// Computes the exact scalar interval `[t_lo, t_hi]` where `p(t) = origin + t * direction`
/// remains inside the parameter box `bounds`.
///
/// Fails closed if `direction` has no non-zero component, if any active parameter is missing
/// from `origin` or `bounds`, if a pinned origin coordinate lies outside its box bound, or if
/// the line misses the box (`t_lo > t_hi`).
pub fn box_line_bounds(
    origin: &BTreeMap<String, Rational>,
    direction: &BTreeMap<String, Rational>,
    bounds: &BTreeMap<String, (Rational, Rational)>,
) -> Result<(Rational, Rational), CoreError> {
    let mut t_lo: Option<Rational> = None;
    let mut t_hi: Option<Rational> = None;
    let mut any_active = false;

    for (k, &d) in direction {
        if d.is_zero() {
            continue;
        }
        any_active = true;
        let &p0 = origin.get(k).ok_or_else(|| {
            CoreError::InvalidInput(format!("missing origin coordinate for parameter '{}'", k))
        })?;
        let &(lo_k, hi_k) = bounds.get(k).ok_or_else(|| {
            CoreError::InvalidInput(format!("missing box bounds for parameter '{}'", k))
        })?;
        if lo_k > hi_k {
            return Err(CoreError::InvalidRange(format!(
                "parameter '{}' min ({}) exceeds max ({})",
                k, lo_k, hi_k
            )));
        }
        let a = lo_k.checked_sub(p0)?.checked_div(d)?;
        let b = hi_k.checked_sub(p0)?.checked_div(d)?;
        let (k_lo, k_hi) = if d.is_positive() { (a, b) } else { (b, a) };
        t_lo = Some(t_lo.map_or(k_lo, |cur| cur.max(k_lo)));
        t_hi = Some(t_hi.map_or(k_hi, |cur| cur.min(k_hi)));
    }
    if !any_active {
        return Err(CoreError::InvalidInput(
            "line direction must have at least one non-zero component".to_string(),
        ));
    }

    for (k, &p0) in origin {
        let active = direction.get(k).is_some_and(|d| !d.is_zero());
        if !active {
            if let Some(&(lo_k, hi_k)) = bounds.get(k) {
                if lo_k > hi_k {
                    return Err(CoreError::InvalidRange(format!(
                        "parameter '{}' min ({}) exceeds max ({})",
                        k, lo_k, hi_k
                    )));
                }
                if p0 < lo_k || p0 > hi_k {
                    return Err(CoreError::InvalidRange(format!(
                        "pinned origin '{}' = {} lies outside [{}, {}]",
                        k, p0, lo_k, hi_k
                    )));
                }
            }
        }
    }

    let lo = t_lo.expect("at least one active direction component");
    let hi = t_hi.expect("at least one active direction component");
    if lo > hi {
        return Err(CoreError::InvalidRange(format!(
            "line does not intersect parameter bounds (t_lo={} > t_hi={})",
            lo, hi
        )));
    }
    Ok((lo, hi))
}

#[allow(clippy::too_many_arguments)]
fn tune_with_discretizer<F>(
    graph: &FormulaGraph,
    axis_label: &str,
    lo: Rational,
    hi: Rational,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    objective: TuneObjective,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
    mut discretize_record: F,
) -> Result<TuneReport, CoreError>
where
    F: FnMut(&LabeledRecord, &[String]) -> Result<Atlas, CoreError>,
{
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
    let mut breakpoint_vec: Vec<Rational> = Vec::with_capacity(records.len() * 2 + 2);
    breakpoint_vec.push(lo);
    breakpoint_vec.push(hi);

    struct RecSweep {
        id: String,
        truth_pos: bool,
        segs: Vec<(Interval, PredClass)>,
    }

    let mut sweeps: Vec<RecSweep> = Vec::with_capacity(records.len());
    let mut skipped_unlabeled = 0usize;

    for rec in records {
        let Some(exp) = rec.expected.get(output) else {
            skipped_unlabeled += 1;
            continue;
        };
        let atlas = discretize_record(rec, &out_list)?;
        let mut segs = Vec::with_capacity(atlas.regimes.len());
        for reg in &atlas.regimes {
            let ro = reg.outputs.get(output).ok_or_else(|| {
                CoreError::Internal(format!("missing output '{}' in regime", output))
            })?;
            let pc = regime_pred_class(&ro.formula, positive_label)?;
            breakpoint_vec.push(reg.interval.lo);
            breakpoint_vec.push(reg.interval.hi);
            segs.push((reg.interval, pc));
        }
        sweeps.push(RecSweep {
            id: rec.id.clone(),
            truth_pos: exp.is_positive(positive_label),
            segs,
        });
    }

    breakpoint_vec.sort_unstable();
    breakpoint_vec.dedup();
    let pts = breakpoint_vec;

    let add_class =
        |counts: &mut ConfusionTuple, truth_pos: bool, pc: PredClass| match (truth_pos, pc) {
            (true, PredClass::Positive) => counts.tp += 1,
            (false, PredClass::Positive) => counts.fp += 1,
            (false, PredClass::Negative) => counts.tn += 1,
            (true, PredClass::Negative) => counts.fn_count += 1,
            (_, PredClass::Unresolved) => counts.unresolved += 1,
            (_, PredClass::OutsideScope) => counts.outside_scope += 1,
        };
    let sub_class =
        |counts: &mut ConfusionTuple, truth_pos: bool, pc: PredClass| match (truth_pos, pc) {
            (true, PredClass::Positive) => counts.tp -= 1,
            (false, PredClass::Positive) => counts.fp -= 1,
            (false, PredClass::Negative) => counts.tn -= 1,
            (true, PredClass::Negative) => counts.fn_count -= 1,
            (_, PredClass::Unresolved) => counts.unresolved -= 1,
            (_, PredClass::OutsideScope) => counts.outside_scope -= 1,
        };

    struct FlipEvent {
        atom_idx: usize,
        record_idx: usize,
        old_pc: PredClass,
        new_pc: PredClass,
    }

    let mut counts = ConfusionTuple {
        tp: 0,
        fp: 0,
        tn: 0,
        fn_count: 0,
        unresolved: 0,
        outside_scope: 0,
    };
    let mut events: Vec<FlipEvent> = Vec::new();

    for (r_idx, sw) in sweeps.iter().enumerate() {
        let Some(&(first_iv, first_pc)) = sw.segs.first() else {
            return Err(CoreError::Internal(format!(
                "sweep partition coverage failure for record '{}': empty regimes",
                sw.id
            )));
        };
        let Some(&(last_iv, _)) = sw.segs.last() else {
            unreachable!();
        };
        if first_iv.lo != lo || !first_iv.lo_inc || last_iv.hi != hi || !last_iv.hi_inc {
            return Err(CoreError::Internal(format!(
                "sweep partition coverage failure for record '{}' across [{}, {}]",
                sw.id, lo, hi
            )));
        }
        add_class(&mut counts, sw.truth_pos, first_pc);
        for pair in sw.segs.windows(2) {
            let (iv_a, pc_a) = pair[0];
            let (iv_b, pc_b) = pair[1];
            if iv_a.hi != iv_b.lo || iv_a.hi_inc == iv_b.lo_inc {
                return Err(CoreError::Internal(format!(
                    "sweep partition coverage failure for record '{}' between {} and {}",
                    sw.id, iv_a, iv_b
                )));
            }
            if pc_a == pc_b {
                continue;
            }
            let pt_idx = pts.binary_search(&iv_a.hi).map_err(|_| {
                CoreError::Internal(format!(
                    "breakpoint {} missing for record '{}'",
                    iv_a.hi, sw.id
                ))
            })?;
            let atom_idx = if !iv_a.hi_inc && iv_b.lo_inc {
                pt_idx * 2
            } else {
                pt_idx * 2 + 1
            };
            if atom_idx == 0 {
                return Err(CoreError::Internal(format!(
                    "sweep partition coverage failure for record '{}' at {}",
                    sw.id, iv_a.hi
                )));
            }
            events.push(FlipEvent {
                atom_idx,
                record_idx: r_idx,
                old_pc: pc_a,
                new_pc: pc_b,
            });
        }
    }

    events.sort_unstable_by_key(|e| (e.atom_idx, e.record_idx));

    struct MergedCell {
        interval: Interval,
        counts: ConfusionTuple,
        left_flip_ids: Vec<String>,
        right_flip_ids: Vec<String>,
    }

    let mut merged: Vec<MergedCell> = Vec::new();
    let mut cur_lo = lo;
    let mut cur_lo_inc = true;
    let mut cur_counts = counts;
    let mut cur_left_flips: Vec<String> = Vec::new();

    let mut ev_i = 0usize;
    while ev_i < events.len() {
        let atom_idx = events[ev_i].atom_idx;
        let group_start = ev_i;
        let mut next_counts = cur_counts;
        while ev_i < events.len() && events[ev_i].atom_idx == atom_idx {
            let ev = &events[ev_i];
            let truth_pos = sweeps[ev.record_idx].truth_pos;
            sub_class(&mut next_counts, truth_pos, ev.old_pc);
            add_class(&mut next_counts, truth_pos, ev.new_pc);
            ev_i += 1;
        }
        if next_counts == cur_counts {
            continue;
        }
        let pt = pts[atom_idx / 2];
        let boundary_starts_closed = (atom_idx & 1) == 0;
        let flips: Vec<String> = events[group_start..ev_i]
            .iter()
            .map(|e| sweeps[e.record_idx].id.clone())
            .collect();
        merged.push(MergedCell {
            interval: Interval {
                lo: cur_lo,
                lo_inc: cur_lo_inc,
                hi: pt,
                hi_inc: !boundary_starts_closed,
            },
            counts: cur_counts,
            left_flip_ids: cur_left_flips,
            right_flip_ids: flips.clone(),
        });
        cur_lo = pt;
        cur_lo_inc = boundary_starts_closed;
        cur_counts = next_counts;
        cur_left_flips = flips;
    }

    merged.push(MergedCell {
        interval: Interval {
            lo: cur_lo,
            lo_inc: cur_lo_inc,
            hi,
            hi_inc: true,
        },
        counts: cur_counts,
        left_flip_ids: cur_left_flips,
        right_flip_ids: Vec::new(),
    });

    let mut intervals: Vec<TuneInterval> = Vec::with_capacity(merged.len());
    for (idx, m) in merged.into_iter().enumerate() {
        let c = m.counts;
        let width = m.interval.hi.checked_sub(m.interval.lo)?;
        let margin = interval_margin(m.interval, lo, hi)?;
        let witness = m.interval.midpoint()?;
        let simple_witness = m.interval.simple_witness()?;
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
            simple_witness,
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
            left_flip_ids: m.left_flip_ids,
            right_flip_ids: m.right_flip_ids,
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
    let mut unique_pts: Vec<((Rational, Rational), TuneInterval)> =
        best_by_point.into_iter().collect();
    unique_pts.sort_by(|((af, ar), a), ((bf, br), b)| {
        af.cmp(bf)
            .then_with(|| br.cmp(ar))
            .then_with(|| a.interval.lo.cmp(&b.interval.lo))
    });
    let mut pareto_frontier: Vec<((Rational, Rational), TuneInterval)> = Vec::new();
    let mut highest_recall: Option<Rational> = None;
    for ((cf, cr), cand) in unique_pts {
        if highest_recall.is_none_or(|hr| cr > hr) {
            highest_recall = Some(cr);
            pareto_frontier.push(((cf, cr), cand));
        }
    }
    let pareto_frontier: Vec<TuneInterval> =
        pareto_frontier.into_iter().map(|(_, iv)| iv).collect();

    Ok(TuneReport {
        graph_id: graph.id.clone(),
        axis: axis_label.to_string(),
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
    tune_with_discretizer(
        graph,
        axis,
        lo,
        hi,
        records,
        output,
        positive_label,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        |rec, out_list| {
            let mut sweep_state = rec.state.clone();
            sweep_state.params.remove(axis);
            discretize_1d(graph, axis, lo, hi, &sweep_state, out_list)
        },
    )
}

/// Exact 1D tuning along a rational line `p(t) = origin + t * direction` over `t in [t_lo, t_hi]`.
///
/// Every parameter with non-zero direction becomes affine in `t`, every parameter in `origin`
/// with zero (or absent) direction stays pinned to its origin coordinate, and all other parameters
/// retain their per-record values. Fails closed with `CoreError::NonAffineSweep` whenever two
/// expressions that both vary along `t` are multiplied.
#[allow(clippy::too_many_arguments)]
pub fn tune_line(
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
) -> Result<TuneLineReport, CoreError> {
    let (resolved_origin, active_direction, _) = resolve_param_line(graph, origin, direction)?;
    let axis_label = format_line_axis(&active_direction);
    let report = tune_with_discretizer(
        graph,
        &axis_label,
        t_lo,
        t_hi,
        records,
        output,
        positive_label,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        |rec, out_list| {
            discretize_line(
                graph,
                &resolved_origin,
                &active_direction,
                t_lo,
                t_hi,
                &rec.state,
                out_list,
            )
        },
    )?;
    let best_point = match &report.best {
        Some(best) => Some(line_point_at(
            &resolved_origin,
            &active_direction,
            best.witness,
        )?),
        None => None,
    };
    Ok(TuneLineReport {
        origin: resolved_origin,
        direction: active_direction,
        report,
        best_point,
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
pub struct SetActionableRecommendation {
    pub axis: String,
    pub current_set: BTreeSet<String>,
    pub target_set: BTreeSet<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub distance: usize,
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
    pub set_recommendation: Option<SetActionableRecommendation>,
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

    let has_any_axis = !sensitivity.axes.is_empty() || !sensitivity.set_axes.is_empty();
    let all_outputs_determined = ev
        .outputs
        .values()
        .all(|o| matches!(o, Outcome::Determined(_)));
    let has_skipped_axes = !sensitivity.skipped_unbounded_axes.is_empty();
    let truncated_set_axes: Vec<&str> = sensitivity
        .set_axes
        .iter()
        .filter(|sa| sa.search_truncated && sa.nearest_flip.is_none())
        .map(|sa| sa.axis.as_str())
        .collect();
    let has_truncated_set_axis = !truncated_set_axes.is_empty();
    let has_scalar_circumstance = graph
        .circumstances
        .iter()
        .any(|c| c.kind == graphula_ir::CircumstanceKind::Scalar);
    let all_numeric_pruned = sensitivity.axes.iter().all(|a| a.pruned_zero_influence);
    let all_set_pruned = sensitivity.set_axes.iter().all(|s| s.pruned_zero_influence);
    let all_pruned_single_axes =
        has_any_axis && all_numeric_pruned && all_set_pruned && !has_truncated_set_axis;
    let locked_by_override = all_pruned_single_axes
        && all_outputs_determined
        && !has_skipped_axes
        && has_scalar_circumstance;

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

    let top_set_axis = sensitivity.set_axes.iter().find_map(|sa| {
        (!sa.pruned_zero_influence)
            .then_some(sa.nearest_flip.as_ref())
            .flatten()
            .map(|flip| (sa, flip))
    });

    let numeric_stability = if let Some((_, info)) = top_flip_axis.or(top_any_axis) {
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

    let set_stability = match top_set_axis {
        Some((_, flip)) if flip.distance <= 1 => StabilityLevel::Borderline,
        Some((_, flip)) if flip.distance == 2 => StabilityLevel::Moderate,
        _ => StabilityLevel::Stable,
    };

    let fragility_rank = |lvl: StabilityLevel| -> u8 {
        match lvl {
            StabilityLevel::Borderline => 3,
            StabilityLevel::Moderate => 2,
            StabilityLevel::Stable => 1,
            StabilityLevel::LockedByOverride => 0,
        }
    };

    let stability = if locked_by_override {
        StabilityLevel::LockedByOverride
    } else if fragility_rank(set_stability) > fragility_rank(numeric_stability) {
        set_stability
    } else {
        numeric_stability
    };

    let set_drives_tipping = !locked_by_override
        && top_set_axis.is_some()
        && (top_flip_axis.or(top_any_axis).is_none()
            || fragility_rank(set_stability) > fragility_rank(numeric_stability));

    let format_set_edit_phrase = |add: &[String], remove: &[String]| -> String {
        let mut parts = Vec::new();
        if !add.is_empty() {
            let quoted: Vec<String> = add.iter().map(|s| format!("\"{}\"", s)).collect();
            parts.push(format!("adding {}", quoted.join(", ")));
        }
        if !remove.is_empty() {
            let quoted: Vec<String> = remove.iter().map(|s| format!("\"{}\"", s)).collect();
            parts.push(format!("removing {}", quoted.join(", ")));
        }
        parts.join(" and ")
    };

    let format_set_flip_outcome = |sa: &SetAxisSensitivity,
                                   target_outputs: &BTreeMap<String, Outcome<ScalarValue>>|
     -> String {
        if let Some(mf) = sa.single_member_flips.iter().find(|mf| {
            sa.nearest_flip.as_ref().is_some_and(|nf| {
                nf.distance == 1 && (nf.add.contains(&mf.member) || nf.remove.contains(&mf.member))
            })
        }) {
            if let Some((node, (from_s, to_s))) = mf.label_flips.iter().next() {
                return format!("flips {} from \"{}\" to \"{}\"", node, from_s, to_s);
            }
            if let Some((node, (added, removed))) = mf.tag_flips.iter().next() {
                let mut changes = Vec::new();
                for a in added {
                    changes.push(format!("+{}", a));
                }
                for r in removed {
                    changes.push(format!("-{}", r));
                }
                return format!("changes {} tags ({})", node, changes.join(", "));
            }
            if let Some((node, jump)) = mf.value_jumps.iter().next() {
                return format!(
                    "hits a cliff on {} (jump of {})",
                    node,
                    format_human_rational(*jump)
                );
            }
        }
        for oid in &out_ids {
            if let (Some(base_v), Some(next_v)) = (ev.outputs.get(oid), target_outputs.get(oid)) {
                if base_v != next_v {
                    return format!(
                        "changes {} from {} to {}",
                        oid,
                        format_outcome_plain(base_v),
                        format_outcome_plain(next_v)
                    );
                }
            }
        }
        "changes the decision".to_string()
    };

    let stability_summary = match stability {
        StabilityLevel::LockedByOverride => {
            if sensitivity.set_axes.is_empty() {
                format!(
                    "Decision is locked by current categorical circumstances — all {} bounded numeric signals were pruned to zero influence.",
                    sensitivity.axes.len()
                )
            } else if sensitivity.axes.is_empty() {
                format!(
                    "Decision is locked by current categorical circumstances — all {} set-valued circumstances were pruned to zero influence.",
                    sensitivity.set_axes.len()
                )
            } else {
                format!(
                    "Decision is locked by current categorical circumstances — all {} bounded numeric signals and {} set-valued circumstances were pruned to zero influence.",
                    sensitivity.axes.len(),
                    sensitivity.set_axes.len()
                )
            }
        }
        StabilityLevel::Borderline if set_drives_tipping => {
            let (sa, _) = top_set_axis.unwrap();
            format!(
                "Decision is borderline: a 1-member edit on set circumstance '{}' flips the outcome.",
                sa.axis
            )
        }
        StabilityLevel::Borderline => {
            "Decision is borderline: a small movement (<= 10% of range) on a single signal flips the outcome.".to_string()
        }
        StabilityLevel::Moderate if set_drives_tipping => {
            let (sa, flip) = top_set_axis.unwrap();
            format!(
                "Decision has a moderate safety margin: a {}-member edit on set circumstance '{}' flips the outcome.",
                flip.distance, sa.axis
            )
        }
        StabilityLevel::Moderate => {
            "Decision has a moderate safety margin (10%–25% of range to the nearest single-signal flip).".to_string()
        }
        StabilityLevel::Stable if has_truncated_set_axis => {
            format!(
                "No 1-member set flip found, but set search was truncated (>16 active members) on {}; edits of distance >= 2 were not exhaustively checked.",
                truncated_set_axes.join(", ")
            )
        }
        StabilityLevel::Stable if all_pruned_single_axes && !locked_by_override => {
            if !all_outputs_determined || has_skipped_axes {
                "No single bounded signal or set edit flips the current outcome (some inputs are missing or unresolved).".to_string()
            } else {
                "No single bounded signal or set edit flips the outcome (joint multi-axis edits were not searched).".to_string()
            }
        }
        StabilityLevel::Stable => {
            "Decision is stable: no single bounded signal or set edit is close to flipping the outcome.".to_string()
        }
    };

    let closest_tipping_point = if locked_by_override {
        Some(format!(
            "No numeric or set-edit tipping point exists under current circumstances (all {} bounded numeric axes and {} set axes are pruned).",
            sensitivity.axes.len(),
            sensitivity.set_axes.len()
        ))
    } else if all_pruned_single_axes {
        None
    } else if set_drives_tipping {
        let (sa, flip) = top_set_axis.unwrap();
        let edit_phrase = format_set_edit_phrase(&flip.add, &flip.remove);
        let outcome_phrase = format_set_flip_outcome(sa, &flip.outputs_at_target);
        Some(format!(
            "{} on {} (from {} to {}) {} ({}-member set edit).",
            edit_phrase,
            sa.axis,
            format_set_exact(&sa.current_set),
            format_set_exact(&flip.target_set),
            outcome_phrase,
            flip.distance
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

    let target_desc: Vec<String> = targets.iter().map(|t| t.to_expr_string()).collect();
    let target_joined = target_desc.join(" and ");

    let recommendation = if !targets.is_empty() {
        let mut best_rec: Option<(Rational, ActionableRecommendation)> = None;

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

    let set_recommendation = if !targets.is_empty() && !sensitivity.set_axes.is_empty() {
        let mut best_set_rec: Option<SetActionableRecommendation> = None;
        for sa in &sensitivity.set_axes {
            let rep = match flip_set_axis(
                graph,
                &sa.axis,
                state,
                targets,
                &out_ids,
                DEFAULT_MAX_SET_BITS,
            ) {
                Ok(r) => r,
                Err(CoreError::CellLimitExceeded(_)) => continue,
                Err(e) => return Err(e),
            };
            if rep.already_satisfied {
                best_set_rec = Some(SetActionableRecommendation {
                    axis: sa.axis.clone(),
                    current_set: sa.current_set.clone(),
                    target_set: sa.current_set.clone(),
                    add: Vec::new(),
                    remove: Vec::new(),
                    distance: 0,
                    summary: format!(
                        "Target ({}) is already satisfied at the current state.",
                        target_joined
                    ),
                });
                break;
            }
            if let Some(cand) = rep.best {
                let edit_phrase = format_set_edit_phrase(&cand.add, &cand.remove);
                let summary = format!(
                    "To achieve {}, update {} by {} (from {} to {}; {}-member set edit).",
                    target_joined,
                    sa.axis,
                    edit_phrase,
                    format_set_exact(&sa.current_set),
                    format_set_exact(&cand.target_set),
                    cand.distance
                );
                let rec = SetActionableRecommendation {
                    axis: sa.axis.clone(),
                    current_set: sa.current_set.clone(),
                    target_set: cand.target_set,
                    add: cand.add,
                    remove: cand.remove,
                    distance: cand.distance,
                    summary,
                };
                let take = match &best_set_rec {
                    None => true,
                    Some(prev) => {
                        rec.distance < prev.distance
                            || (rec.distance == prev.distance && rec.axis < prev.axis)
                    }
                };
                if take {
                    best_set_rec = Some(rec);
                }
            }
        }
        best_set_rec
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
        set_recommendation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphula_ir::FormulaGraph;

    fn threshold_graph_json() -> &'static str {
        r#"{
            "schema": "graphula/v1",
            "id": "tune-1d-edge-test",
            "title": "Tune 1D Edge Test",
            "params": [
                {"name": "score", "unit": "score", "default": "50"},
                {"name": "cutoff", "unit": "score", "default": "50"}
            ],
            "circumstances": [],
            "nodes": [
                {
                    "id": "verdict",
                    "expr": {
                        "op": "when",
                        "cond": {
                            "op": "cmp",
                            "cmp": ">=",
                            "lhs": {"op": "param", "name": "score"},
                            "rhs": {"op": "param", "name": "cutoff"}
                        },
                        "then": {"op": "sym", "value": "pos"},
                        "else": {"op": "sym", "value": "neg"}
                    }
                }
            ]
        }"#
    }

    fn rec(id: &str, score: i128, truth: Option<&str>) -> LabeledRecord {
        let mut state = StateInput::default();
        state
            .params
            .insert("score".to_string(), Some(Rational::from_int(score)));
        let mut expected = BTreeMap::new();
        if let Some(label) = truth {
            expected.insert("verdict".to_string(), ExpectedValue::Sym(label.to_string()));
        }
        LabeledRecord {
            id: id.to_string(),
            state,
            expected,
        }
    }

    #[test]
    fn tune_1d_handles_empty_unlabeled_degenerate_and_point_boundary_flips() {
        let g = FormulaGraph::from_json_str(threshold_graph_json()).unwrap();
        let constraints = TuneConstraints::default();

        // Empty and all-unlabeled corpora produce a single [lo, hi] interval with zero counts.
        for corpus in [vec![], vec![rec("u1", 50, None)]] {
            let rep = tune_1d(
                &g,
                "cutoff",
                Rational::from_int(0),
                Rational::from_int(100),
                &corpus,
                "verdict",
                "pos",
                TuneObjective::F1,
                Rational::ONE,
                Rational::ONE,
                &constraints,
            )
            .unwrap();
            assert_eq!(rep.intervals.len(), 1);
            assert_eq!(rep.intervals[0].interval.to_string(), "[0, 100]");
            assert!(rep.intervals[0].left_flip_ids.is_empty());
            assert!(rep.intervals[0].right_flip_ids.is_empty());
        }

        // Degenerate lo == hi produces a single point interval [50, 50].
        let deg = tune_1d(
            &g,
            "cutoff",
            Rational::from_int(50),
            Rational::from_int(50),
            &[rec("r1", 50, Some("pos")), rec("r2", 40, Some("neg"))],
            "verdict",
            "pos",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &constraints,
        )
        .unwrap();
        assert_eq!(deg.intervals.len(), 1);
        assert_eq!(deg.intervals[0].interval.to_string(), "[50, 50]");
        assert_eq!((deg.intervals[0].tp, deg.intervals[0].tn), (1, 1));

        // Boundary at lo (=0), interior (=50), and hi (=100) plus simultaneous multi-record flips.
        let corpus = vec![
            rec("at_lo", 0, Some("pos")),
            rec("mid_a", 50, Some("pos")),
            rec("mid_b", 50, Some("neg")),
            rec("at_hi", 100, Some("pos")),
        ];
        let rep = tune_1d(
            &g,
            "cutoff",
            Rational::from_int(0),
            Rational::from_int(100),
            &corpus,
            "verdict",
            "pos",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &constraints,
        )
        .unwrap();
        // Intervals: [0, 0] (at_lo flips after 0), (0, 50] (mid_a & mid_b flip after 50), (50, 100].
        assert_eq!(rep.intervals.len(), 3);
        assert_eq!(rep.intervals[0].interval.to_string(), "[0, 0]");
        assert_eq!(rep.intervals[0].right_flip_ids, vec!["at_lo"]);
        assert_eq!(rep.intervals[1].interval.to_string(), "(0, 50]");
        assert_eq!(rep.intervals[1].left_flip_ids, vec!["at_lo"]);
        assert_eq!(rep.intervals[1].right_flip_ids, vec!["mid_a", "mid_b"]);
        assert_eq!(rep.intervals[2].interval.to_string(), "(50, 100]");
        assert_eq!(rep.intervals[2].left_flip_ids, vec!["mid_a", "mid_b"]);
        assert!(rep.intervals[2].right_flip_ids.is_empty());
    }

    #[test]
    fn tune_1d_merges_cancelling_simultaneous_flips_without_spurious_boundary() {
        // Two true-positive records where one turns Positive->Negative and another turns
        // Negative->Positive at the exact same cutoff = 50: counts stay identical across 50.
        let json = r#"{
            "schema": "graphula/v1",
            "id": "tune-1d-cancel-test",
            "title": "Tune 1D Cancel Test",
            "params": [
                {"name": "dir", "unit": "sign", "default": "1"},
                {"name": "cutoff", "unit": "score", "default": "50"}
            ],
            "circumstances": [],
            "nodes": [
                {
                    "id": "verdict",
                    "expr": {
                        "op": "when",
                        "cond": {
                            "op": "cmp",
                            "cmp": ">",
                            "lhs": {
                                "op": "mul",
                                "lhs": {"op": "param", "name": "dir"},
                                "rhs": {
                                    "op": "sub",
                                    "lhs": {"op": "param", "name": "cutoff"},
                                    "rhs": {"op": "const", "value": "50"}
                                }
                            },
                            "rhs": {"op": "const", "value": "0"}
                        },
                        "then": {"op": "sym", "value": "pos"},
                        "else": {"op": "sym", "value": "neg"}
                    }
                }
            ]
        }"#;
        let g = FormulaGraph::from_json_str(json).unwrap();
        let mk = |id: &str, dir: i128| {
            let mut state = StateInput::default();
            state
                .params
                .insert("dir".to_string(), Some(Rational::from_int(dir)));
            let mut expected = BTreeMap::new();
            expected.insert("verdict".to_string(), ExpectedValue::Sym("pos".to_string()));
            LabeledRecord {
                id: id.to_string(),
                state,
                expected,
            }
        };
        // For cutoff < 50: dir=-1 is pos (TP=1, FN=1). At cutoff == 50: both are neg (TP=0, FN=2).
        // For cutoff > 50: dir=1 is pos (TP=1, FN=1). Add a second pair with >= 0 so at 50 they cancel?
        // Easier: two records both changing at (50, 100] with opposite truth? No, identical truth:
        // Use dir=1 (>50 -> pos, <=50 -> neg) vs dir=-1 (<50 -> pos, >=50 -> neg):
        // At [0, 50): TP=1, FN=1. At [50, 50]: TP=0, FN=2 (point regime!). At (50, 100]: TP=1, FN=1.
        let rep = tune_1d(
            &g,
            "cutoff",
            Rational::from_int(0),
            Rational::from_int(100),
            &[mk("down", -1), mk("up", 1)],
            "verdict",
            "pos",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
        )
        .unwrap();
        assert_eq!(rep.intervals.len(), 3);
        assert_eq!(rep.intervals[0].interval.to_string(), "[0, 50)");
        assert_eq!(rep.intervals[0].right_flip_ids, vec!["down"]);
        assert_eq!(rep.intervals[1].interval.to_string(), "[50, 50]");
        assert_eq!(rep.intervals[1].left_flip_ids, vec!["down"]);
        assert_eq!(rep.intervals[1].right_flip_ids, vec!["up"]);
        assert_eq!(rep.intervals[2].interval.to_string(), "(50, 100]");
        assert_eq!(rep.intervals[2].left_flip_ids, vec!["up"]);

        // Now test true cancelling simultaneous flips at the exact same atom:
        // mode=0: cutoff <= 50 -> pos, cutoff > 50 -> neg (flips entering (50, 100])
        // mode=1: cutoff > 50 -> pos, cutoff <= 50 -> neg (flips entering (50, 100])
        // mode=2: cutoff <= 75 -> pos, cutoff > 75 -> neg (flips entering (75, 100])
        // At atom (50, 75), mode=0 and mode=1 cancel out (TP=2, FN=1 unchanged), so [0, 75]
        // stays merged into one interval and the boundary at (75, 100] attributes only "late".
        let cancel_json = r#"{
            "schema": "graphula/v1",
            "id": "tune-1d-true-cancel",
            "title": "Tune 1D True Cancel",
            "params": [{"name": "cutoff", "unit": "score", "default": "50"}],
            "circumstances": [{"name": "mode", "values": ["le50", "gt50", "le75"], "default": "le50"}],
            "nodes": [
                {
                    "id": "verdict",
                    "expr": {
                        "op": "first_match",
                        "cases": [
                            {
                                "name": "c_le50",
                                "cond": {
                                    "op": "and",
                                    "args": [
                                        {"op": "circumstance_eq", "name": "mode", "value": "le50"},
                                        {"op": "cmp", "cmp": "<=", "lhs": {"op": "param", "name": "cutoff"}, "rhs": {"op": "const", "value": "50"}}
                                    ]
                                },
                                "then": {"op": "sym", "value": "pos"}
                            },
                            {
                                "name": "c_gt50",
                                "cond": {
                                    "op": "and",
                                    "args": [
                                        {"op": "circumstance_eq", "name": "mode", "value": "gt50"},
                                        {"op": "cmp", "cmp": ">", "lhs": {"op": "param", "name": "cutoff"}, "rhs": {"op": "const", "value": "50"}}
                                    ]
                                },
                                "then": {"op": "sym", "value": "pos"}
                            },
                            {
                                "name": "c_le75",
                                "cond": {
                                    "op": "and",
                                    "args": [
                                        {"op": "circumstance_eq", "name": "mode", "value": "le75"},
                                        {"op": "cmp", "cmp": "<=", "lhs": {"op": "param", "name": "cutoff"}, "rhs": {"op": "const", "value": "75"}}
                                    ]
                                },
                                "then": {"op": "sym", "value": "pos"}
                            }
                        ],
                        "default": {"op": "sym", "value": "neg"}
                    }
                }
            ]
        }"#;
        let cg = FormulaGraph::from_json_str(cancel_json).unwrap();
        let mk_mode = |id: &str, mode: &str| {
            let mut state = StateInput::default();
            state
                .circumstances
                .insert("mode".to_string(), mode.to_string());
            let mut expected = BTreeMap::new();
            expected.insert("verdict".to_string(), ExpectedValue::Sym("pos".to_string()));
            LabeledRecord {
                id: id.to_string(),
                state,
                expected,
            }
        };
        let crep = tune_1d(
            &cg,
            "cutoff",
            Rational::from_int(0),
            Rational::from_int(100),
            &[
                mk_mode("a", "le50"),
                mk_mode("b", "gt50"),
                mk_mode("late", "le75"),
            ],
            "verdict",
            "pos",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
        )
        .unwrap();
        assert_eq!(crep.intervals.len(), 2);
        assert_eq!(crep.intervals[0].interval.to_string(), "[0, 75]");
        assert_eq!((crep.intervals[0].tp, crep.intervals[0].fn_count), (2, 1));
        assert!(crep.intervals[0].left_flip_ids.is_empty());
        assert_eq!(crep.intervals[0].right_flip_ids, vec!["late"]);
        assert_eq!(crep.intervals[1].interval.to_string(), "(75, 100]");
        assert_eq!((crep.intervals[1].tp, crep.intervals[1].fn_count), (1, 2));
        assert_eq!(crep.intervals[1].left_flip_ids, vec!["late"]);
        assert!(crep.intervals[1].right_flip_ids.is_empty());
    }

    #[test]
    fn line_point_at_and_box_line_bounds_validate_and_handle_signs() {
        let origin = BTreeMap::from([
            ("a".to_string(), Rational::from_int(20)),
            ("b".to_string(), Rational::from_int(30)),
        ]);
        let missing_dir = BTreeMap::from([
            ("a".to_string(), Rational::ONE),
            ("c".to_string(), Rational::from_int(-2)),
        ]);
        let err = line_point_at(&origin, &missing_dir, Rational::ONE).unwrap_err();
        assert!(matches!(err, CoreError::InvalidInput(_)), "got {:?}", err);

        // Zero component absent from origin is ignored; overflow traps cleanly.
        let zero_extra = BTreeMap::from([
            ("a".to_string(), Rational::from_int(2)),
            ("unused".to_string(), Rational::ZERO),
        ]);
        let pt = line_point_at(&origin, &zero_extra, Rational::from_int(5)).unwrap();
        assert_eq!(pt["a"], Rational::from_int(30));
        assert_eq!(pt["b"], Rational::from_int(30));
        let ovf_dir = BTreeMap::from([("a".to_string(), Rational::from_int(i128::MAX / 2))]);
        let ovf = line_point_at(&origin, &ovf_dir, Rational::from_int(4)).unwrap_err();
        assert!(matches!(ovf, CoreError::Rational(_)), "got {:?}", ovf);

        // box_line_bounds with opposite-sign slopes: a in [0, 100], b in [0, 100],
        // a(t) = 20 + 2t => t in [-10, 40]; b(t) = 30 - 3t => t in [-70/3, 10].
        // Intersection is [-10, 10].
        let bounds = BTreeMap::from([
            ("a".to_string(), (Rational::ZERO, Rational::from_int(100))),
            ("b".to_string(), (Rational::ZERO, Rational::from_int(100))),
        ]);
        let dir = BTreeMap::from([
            ("a".to_string(), Rational::from_int(2)),
            ("b".to_string(), Rational::from_int(-3)),
        ]);
        let (lo, hi) = box_line_bounds(&origin, &dir, &bounds).unwrap();
        assert_eq!((lo, hi), (Rational::from_int(-10), Rational::from_int(10)));

        // Pinned origin outside box fails closed.
        let out_origin = BTreeMap::from([
            ("a".to_string(), Rational::from_int(20)),
            ("b".to_string(), Rational::from_int(120)),
        ]);
        let dir_a = BTreeMap::from([("a".to_string(), Rational::ONE)]);
        assert!(matches!(
            box_line_bounds(&out_origin, &dir_a, &bounds),
            Err(CoreError::InvalidRange(_))
        ));

        // Line missing box (t_lo > t_hi) fails closed:
        // a(t) = 150 + t in [0, 100] => [-150, -50]; b(t) = -50 + t in [0, 100] => [50, 150].
        let miss_origin = BTreeMap::from([
            ("a".to_string(), Rational::from_int(150)),
            ("b".to_string(), Rational::from_int(-50)),
        ]);
        let dir_diag = BTreeMap::from([
            ("a".to_string(), Rational::ONE),
            ("b".to_string(), Rational::ONE),
        ]);
        assert!(matches!(
            box_line_bounds(&miss_origin, &dir_diag, &bounds),
            Err(CoreError::InvalidRange(_))
        ));

        // All-zero direction fails closed.
        let zero_dir = BTreeMap::from([("a".to_string(), Rational::ZERO)]);
        assert!(matches!(
            box_line_bounds(&origin, &zero_dir, &bounds),
            Err(CoreError::InvalidInput(_))
        ));
    }

    #[test]
    fn discretize_line_errors_and_kfold_tune_line_parity() {
        let g = FormulaGraph::from_json_str(
            r#"{
                "schema": "graphula/v1",
                "id": "line-err-test",
                "title": "Line Error Test",
                "params": [
                    {"name": "x", "min": "0", "max": "100", "default": "50"},
                    {"name": "y", "min": "0", "max": "100"},
                    {"name": "s", "default": "50"}
                ],
                "circumstances": [],
                "nodes": [
                    {
                        "id": "verdict",
                        "expr": {
                            "op": "when",
                            "cond": {
                                "op": "cmp",
                                "cmp": ">=",
                                "lhs": {"op": "add", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "param", "name": "s"}},
                                "rhs": {"op": "param", "name": "y"}
                            },
                            "then": {"op": "sym", "value": "pos"},
                            "else": {"op": "sym", "value": "neg"}
                        }
                    }
                ]
            }"#,
        )
        .unwrap();
        let st = StateInput::default();
        // Unknown parameter in direction / origin.
        assert!(matches!(
            crate::discretize_line(
                &g,
                &BTreeMap::new(),
                &BTreeMap::from([("ghost".to_string(), Rational::ONE)]),
                Rational::ZERO,
                Rational::ONE,
                &st,
                &["verdict".to_string()]
            ),
            Err(CoreError::InvalidInput(_))
        ));
        assert!(matches!(
            crate::discretize_line(
                &g,
                &BTreeMap::from([("ghost".to_string(), Rational::ZERO)]),
                &BTreeMap::from([("x".to_string(), Rational::ONE)]),
                Rational::ZERO,
                Rational::ONE,
                &st,
                &["verdict".to_string()]
            ),
            Err(CoreError::InvalidInput(_))
        ));
        // Active parameter y has no default and is omitted from origin.
        assert!(matches!(
            crate::discretize_line(
                &g,
                &BTreeMap::from([("x".to_string(), Rational::from_int(10))]),
                &BTreeMap::from([("y".to_string(), Rational::ONE)]),
                Rational::ZERO,
                Rational::from_int(10),
                &st,
                &["verdict".to_string()]
            ),
            Err(CoreError::InvalidInput(_))
        ));
        // All-zero direction fails closed.
        assert!(matches!(
            crate::discretize_line(
                &g,
                &BTreeMap::from([("x".to_string(), Rational::from_int(10))]),
                &BTreeMap::from([("x".to_string(), Rational::ZERO)]),
                Rational::ZERO,
                Rational::from_int(10),
                &st,
                &["verdict".to_string()]
            ),
            Err(CoreError::InvalidInput(_))
        ));

        // kfold_tune_line matches kfold_tune_1d along a coordinate direction.
        let mk = |id: &str, s: i128, label: &str| {
            let mut state = StateInput::default();
            state
                .params
                .insert("s".to_string(), Some(Rational::from_int(s)));
            state
                .params
                .insert("y".to_string(), Some(Rational::from_int(100)));
            let mut expected = BTreeMap::new();
            expected.insert("verdict".to_string(), ExpectedValue::Sym(label.to_string()));
            LabeledRecord {
                id: id.to_string(),
                state,
                expected,
            }
        };
        let recs = vec![
            mk("r1", 20, "neg"),
            mk("r2", 30, "neg"),
            mk("r3", 70, "pos"),
            mk("r4", 80, "pos"),
        ];
        let origin = BTreeMap::from([("x".to_string(), Rational::ZERO)]);
        let dir = BTreeMap::from([("x".to_string(), Rational::ONE)]);
        let kf_line = crate::kfold_tune_line(
            &g,
            &origin,
            &dir,
            Rational::ZERO,
            Rational::from_int(100),
            &recs,
            "verdict",
            "pos",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
            2,
        )
        .unwrap();
        let kf_1d = crate::kfold_tune_1d(
            &g,
            "x",
            Rational::ZERO,
            Rational::from_int(100),
            &recs,
            "verdict",
            "pos",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
            2,
        )
        .unwrap();
        assert_eq!(kf_line.folds.len(), 2);
        assert_eq!(kf_line.consensus.intervals, kf_1d.consensus.intervals);
        assert_eq!(kf_line.consensus.witness, kf_1d.consensus.witness);
    }

    #[test]
    fn tune_1d_emits_compact_simple_witness_for_70bit_interval() {
        let two_70 = 1i128 << 70;
        let lo_cut = Rational::new((37 * two_70) / 100 + 1, two_70).unwrap();
        let hi_cut = lo_cut.checked_add(Rational::new(1, 1000).unwrap()).unwrap();
        let g = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "simple-witness-test",
              "title": "Simple witness regression",
              "params": [
                {"name": "s", "min": "0", "max": "1", "default": "0"},
                {"name": "cut", "min": "0", "max": "1", "default": "1/2"}
              ],
              "nodes": [
                {
                  "id": "verdict",
                  "expr": {
                    "op": "when",
                    "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "s"}, "rhs": {"op": "param", "name": "cut"}},
                    "then": {"op": "sym", "value": "pos"},
                    "else": {"op": "sym", "value": "neg"}
                  }
                }
              ]
            }"#,
        )
        .unwrap();
        let mk = |id: &str, s: Rational, label: &str| {
            let mut state = StateInput::default();
            state.params.insert("s".to_string(), Some(s));
            let mut expected = BTreeMap::new();
            expected.insert("verdict".to_string(), ExpectedValue::Sym(label.to_string()));
            LabeledRecord {
                id: id.to_string(),
                state,
                expected,
            }
        };
        let recs = vec![mk("neg", lo_cut, "neg"), mk("pos", hi_cut, "pos")];
        let rep = tune_1d(
            &g,
            "cut",
            Rational::ZERO,
            Rational::ONE,
            &recs,
            "verdict",
            "pos",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
        )
        .unwrap();
        let best = rep.best.expect("expected optimal interval");
        assert!(best.witness.den() > 1_000_000_000);
        assert!(best.simple_witness.den() <= 2000);
        assert!(best.interval.contains(best.simple_witness));
        assert!(best.simple_witness > best.interval.lo && best.simple_witness < best.interval.hi);
    }
}
