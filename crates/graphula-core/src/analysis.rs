use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Condvar, Mutex};

use graphula_ir::{parse_json, CircumstanceKind, FormulaGraph, JsonValue, Outcome, Rational};

use crate::engine::{
    analyze_cliffs, eval_point, select_outputs, Boundary, BoundaryKind, StateInput,
};
use crate::plan::{EvalPlan, EvalScratch};
use crate::pwa::{CoreError, ScalarValue};
use crate::set_axis::{analyze_set_axis_sensitivity, SetAxisSensitivity};

// --- Multi-Signal Sensitivity Radar (rank_axes) ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryJumpInfo {
    pub at: Rational,
    pub distance: Rational,
    pub signed_delta: Rational,
    pub normalized_margin: Rational,
    pub kind: BoundaryKind,
    pub label_flips: BTreeMap<String, (String, String)>,
    pub tag_flips: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    pub value_jumps: BTreeMap<String, Rational>,
    pub slope_jumps: BTreeMap<String, Rational>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AxisSensitivity {
    pub axis: String,
    pub unit: Option<String>,
    pub current_value: Rational,
    pub lo: Rational,
    pub hi: Rational,
    pub regimes_count: usize,
    pub boundaries_count: usize,
    pub pruned_zero_influence: bool,
    pub local_slopes: BTreeMap<String, Rational>,
    pub nearest_boundary: Option<BoundaryJumpInfo>,
    pub nearest_label_flip: Option<BoundaryJumpInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankAxesReport {
    pub graph_id: String,
    pub outputs: Vec<String>,
    pub base_outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub axes: Vec<AxisSensitivity>,
    pub set_axes: Vec<SetAxisSensitivity>,
    pub skipped_unbounded_axes: Vec<String>,
}

fn boundary_to_jump_info(
    b: &Boundary,
    at_val: Rational,
    span: Rational,
) -> Result<BoundaryJumpInfo, CoreError> {
    let signed_delta = b.at.checked_sub(at_val)?;
    let distance = signed_delta.checked_abs()?;
    let normalized_margin = if span.is_zero() {
        Rational::ZERO
    } else {
        distance.checked_div(span)?
    };
    Ok(BoundaryJumpInfo {
        at: b.at,
        distance,
        signed_delta,
        normalized_margin,
        kind: b.kind,
        label_flips: b.label_flips.clone(),
        tag_flips: b.tag_flips.clone(),
        value_jumps: b.value_jumps.clone(),
        slope_jumps: b.slope_jumps.clone(),
    })
}

/// Sweeps every declared bounded parameter axis around `state` and ranks axes by
/// exact normalized proximity to label flips / cliffs / boundaries and local sensitivity.
pub fn rank_axes(
    graph: &FormulaGraph,
    state: &StateInput,
    requested_outputs: &[String],
) -> Result<RankAxesReport, CoreError> {
    let out_ids = select_outputs(graph, requested_outputs)?;
    let base_eval = eval_point(graph, state, None, &out_ids)?;

    let mut axes = Vec::new();
    let mut skipped_unbounded_axes = Vec::new();

    for pdef in &graph.params {
        let (lo, hi) = match (pdef.min, pdef.max) {
            (Some(lo), Some(hi)) if lo < hi => (lo, hi),
            _ => {
                skipped_unbounded_axes.push(pdef.name.clone());
                continue;
            }
        };
        let cur = match base_eval.params.get(&pdef.name).copied().flatten() {
            Some(v) => v,
            None => {
                skipped_unbounded_axes.push(pdef.name.clone());
                continue;
            }
        };
        let span = hi.checked_sub(lo)?;
        let report = analyze_cliffs(graph, &pdef.name, lo, hi, state, Some(cur), &out_ids)?;

        let mut local_slopes = BTreeMap::new();
        if let Some(prox) = &report.proximity {
            let active_reg = &report.atlas.regimes[prox.active_regime];
            for (oid, ro) in &active_reg.outputs {
                if let Some(s) = ro.marginal_slope {
                    local_slopes.insert(oid.clone(), s);
                }
            }
        }

        let mut nearest_boundary: Option<BoundaryJumpInfo> = None;
        let mut nearest_label_flip: Option<BoundaryJumpInfo> = None;

        for b in &report.atlas.boundaries {
            let info = boundary_to_jump_info(b, cur, span)?;
            let take_any = match &nearest_boundary {
                None => true,
                Some(prev) => info.distance < prev.distance,
            };
            if take_any {
                nearest_boundary = Some(info.clone());
            }
            if !b.label_flips.is_empty() || b.kind == BoundaryKind::StatusChange {
                let take_flip = match &nearest_label_flip {
                    None => true,
                    Some(prev) => info.distance < prev.distance,
                };
                if take_flip {
                    nearest_label_flip = Some(info);
                }
            }
        }

        let all_zero_slope = local_slopes.values().all(|s| s.is_zero());
        let pruned_zero_influence = report.atlas.regimes.len() <= 1 && all_zero_slope;

        axes.push(AxisSensitivity {
            axis: pdef.name.clone(),
            unit: pdef.unit.clone(),
            current_value: cur,
            lo,
            hi,
            regimes_count: report.atlas.regimes.len(),
            boundaries_count: report.atlas.boundaries.len(),
            pruned_zero_influence,
            local_slopes,
            nearest_boundary,
            nearest_label_flip,
        });
    }

    // Rank most sensitive / closest-to-flip axes first; pruned zero-influence axes last.
    axes.sort_by(|a, b| {
        a.pruned_zero_influence
            .cmp(&b.pruned_zero_influence)
            .then_with(|| match (&a.nearest_label_flip, &b.nearest_label_flip) {
                (Some(fa), Some(fb)) => fa.normalized_margin.cmp(&fb.normalized_margin),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| match (&a.nearest_boundary, &b.nearest_boundary) {
                (Some(ba), Some(bb)) => ba.normalized_margin.cmp(&bb.normalized_margin),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| {
                let sa = a
                    .local_slopes
                    .values()
                    .filter_map(|v| v.checked_abs().ok())
                    .max()
                    .unwrap_or(Rational::ZERO);
                let sb = b
                    .local_slopes
                    .values()
                    .filter_map(|v| v.checked_abs().ok())
                    .max()
                    .unwrap_or(Rational::ZERO);
                sb.cmp(&sa)
            })
            .then_with(|| a.axis.cmp(&b.axis))
    });

    let mut set_axes = Vec::new();
    for cdef in &graph.circumstances {
        if cdef.kind != CircumstanceKind::Set {
            continue;
        }
        let Some(cur_set) = base_eval.set_circumstances.get(&cdef.name) else {
            skipped_unbounded_axes.push(cdef.name.clone());
            continue;
        };
        set_axes.push(analyze_set_axis_sensitivity(
            graph,
            &cdef.name,
            state,
            &base_eval.outputs,
            cur_set,
            &out_ids,
        )?);
    }
    set_axes.sort_by(|a, b| {
        a.pruned_zero_influence
            .cmp(&b.pruned_zero_influence)
            .then_with(|| {
                a.min_flip_distance
                    .unwrap_or(usize::MAX)
                    .cmp(&b.min_flip_distance.unwrap_or(usize::MAX))
            })
            .then_with(|| {
                b.single_member_flips
                    .len()
                    .cmp(&a.single_member_flips.len())
            })
            .then_with(|| a.axis.cmp(&b.axis))
    });

    Ok(RankAxesReport {
        graph_id: graph.id.clone(),
        outputs: out_ids,
        base_outputs: base_eval.outputs,
        axes,
        set_axes,
        skipped_unbounded_axes,
    })
}

// --- High-Throughput Deterministic JSONL Batch Evaluator & Drift Comparator ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchRecord {
    pub id: String,
    pub state: StateInput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchEvalItem {
    pub id: String,
    pub outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub defaulted: BTreeSet<String>,
    pub active_branches: BTreeSet<String>,
    pub compare_outputs: Option<BTreeMap<String, Outcome<ScalarValue>>>,
    pub drifted: bool,
    pub label_changes: BTreeMap<String, (String, String)>,
    pub numeric_deltas: BTreeMap<String, Rational>,
    pub tag_changes: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
}

/// Upper ceiling on worker thread count for `batch --jobs N`.
pub const MAX_BATCH_JOBS: usize = 256;

const STREAM_CHUNK_LINES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchSummary {
    pub graph_a_id: String,
    pub graph_b_id: Option<String>,
    pub outputs: Vec<String>,
    pub total_records: usize,
    pub defaulted_records: usize,
    pub drifted_records: usize,
    pub status_counts: BTreeMap<String, BTreeMap<String, usize>>,
    pub category_counts: BTreeMap<String, BTreeMap<String, usize>>,
    pub transition_matrix: BTreeMap<String, BTreeMap<String, usize>>,
    pub max_numeric_deltas: BTreeMap<String, (String, Rational)>,
}

impl BatchSummary {
    pub fn new(graph_a_id: String, graph_b_id: Option<String>, outputs: Vec<String>) -> Self {
        Self {
            graph_a_id,
            graph_b_id,
            outputs,
            total_records: 0,
            defaulted_records: 0,
            drifted_records: 0,
            status_counts: BTreeMap::new(),
            category_counts: BTreeMap::new(),
            transition_matrix: BTreeMap::new(),
            max_numeric_deltas: BTreeMap::new(),
        }
    }

    pub fn record_item(&mut self, item: &BatchEvalItem) -> Result<(), CoreError> {
        self.total_records += 1;
        if !item.defaulted.is_empty() {
            self.defaulted_records += 1;
        }
        for oid in &self.outputs {
            let val = &item.outputs[oid];
            *self
                .status_counts
                .entry(oid.clone())
                .or_default()
                .entry(val.status_tag().to_string())
                .or_insert(0) += 1;
            if let Outcome::Determined(ScalarValue::Sym(sym)) = val {
                *self
                    .category_counts
                    .entry(oid.clone())
                    .or_default()
                    .entry(sym.clone())
                    .or_insert(0) += 1;
            }
        }
        if let Some(comp) = &item.compare_outputs {
            for oid in &self.outputs {
                let va = &item.outputs[oid];
                let vb = &comp[oid];
                match (va, vb) {
                    (
                        Outcome::Determined(ScalarValue::Num(_)),
                        Outcome::Determined(ScalarValue::Num(_)),
                    ) => {
                        if let Some(&delta) = item.numeric_deltas.get(oid) {
                            let abs_d = delta.checked_abs()?;
                            let replace = match self.max_numeric_deltas.get(oid) {
                                None => true,
                                Some((_, prev)) => abs_d > prev.checked_abs()?,
                            };
                            if replace {
                                self.max_numeric_deltas
                                    .insert(oid.clone(), (item.id.clone(), delta));
                            }
                        }
                    }
                    (
                        Outcome::Determined(ScalarValue::Sym(sa)),
                        Outcome::Determined(ScalarValue::Sym(sb)),
                    ) => {
                        let key = format!("{} -> {}", sa, sb);
                        *self
                            .transition_matrix
                            .entry(oid.clone())
                            .or_default()
                            .entry(key)
                            .or_insert(0) += 1;
                    }
                    (
                        Outcome::Determined(ScalarValue::Set(_)),
                        Outcome::Determined(ScalarValue::Set(_)),
                    ) => {}
                    _ => {
                        let key = format!(
                            "{} -> {}",
                            outcome_bucket_label(va),
                            outcome_bucket_label(vb)
                        );
                        *self
                            .transition_matrix
                            .entry(oid.clone())
                            .or_default()
                            .entry(key)
                            .or_insert(0) += 1;
                    }
                }
            }
            if item.drifted {
                self.drifted_records += 1;
            }
        }
        Ok(())
    }

    /// Merges a strictly-later chunk's summary into `self`, preserving exact input-order
    /// first-record tie-breaking on `max_numeric_deltas`.
    pub fn merge(&mut self, later: BatchSummary) -> Result<(), CoreError> {
        self.total_records += later.total_records;
        self.defaulted_records += later.defaulted_records;
        self.drifted_records += later.drifted_records;
        for (oid, inner) in later.status_counts {
            let dst = self.status_counts.entry(oid).or_default();
            for (k, v) in inner {
                *dst.entry(k).or_insert(0) += v;
            }
        }
        for (oid, inner) in later.category_counts {
            let dst = self.category_counts.entry(oid).or_default();
            for (k, v) in inner {
                *dst.entry(k).or_insert(0) += v;
            }
        }
        for (oid, inner) in later.transition_matrix {
            let dst = self.transition_matrix.entry(oid).or_default();
            for (k, v) in inner {
                *dst.entry(k).or_insert(0) += v;
            }
        }
        for (oid, (rid, delta)) in later.max_numeric_deltas {
            let abs_d = delta.checked_abs()?;
            let replace = match self.max_numeric_deltas.get(&oid) {
                None => true,
                Some((_, prev)) => abs_d > prev.checked_abs()?,
            };
            if replace {
                self.max_numeric_deltas.insert(oid, (rid, delta));
            }
        }
        Ok(())
    }

    pub fn into_report(self, items: Vec<BatchEvalItem>) -> BatchReport {
        BatchReport {
            graph_a_id: self.graph_a_id,
            graph_b_id: self.graph_b_id,
            outputs: self.outputs,
            total_records: self.total_records,
            defaulted_records: self.defaulted_records,
            drifted_records: self.drifted_records,
            status_counts: self.status_counts,
            category_counts: self.category_counts,
            transition_matrix: self.transition_matrix,
            max_numeric_deltas: self.max_numeric_deltas,
            items,
        }
    }
}

/// Precompiled, immutable (`Send + Sync`) evaluator for single- and multi-core batch runs.
#[derive(Debug, Clone)]
pub struct BatchEngine {
    plan_a: EvalPlan,
    out_indices_a: Vec<usize>,
    plan_b: Option<(EvalPlan, Vec<usize>)>,
    out_ids: Vec<String>,
    fired_only: bool,
}

impl BatchEngine {
    pub fn compile(
        graph_a: &FormulaGraph,
        graph_b: Option<&FormulaGraph>,
        requested_outputs: &[String],
    ) -> Result<Self, CoreError> {
        let out_ids = if requested_outputs.is_empty() {
            let a_ids = select_outputs(graph_a, &[])?;
            match graph_b {
                Some(gb) => {
                    let b_set: BTreeSet<String> = gb.nodes.iter().map(|n| n.id.clone()).collect();
                    let common: Vec<String> =
                        a_ids.into_iter().filter(|id| b_set.contains(id)).collect();
                    if common.is_empty() {
                        return Err(CoreError::InvalidInput(
                            "graphs share no common output nodes; pass --output explicitly"
                                .to_string(),
                        ));
                    }
                    common
                }
                None => a_ids,
            }
        } else {
            for o in requested_outputs {
                if graph_a.node_def(o).is_none() {
                    return Err(CoreError::InvalidInput(format!(
                        "output '{}' not found in graph '{}'",
                        o, graph_a.id
                    )));
                }
                if let Some(gb) = graph_b {
                    if gb.node_def(o).is_none() {
                        return Err(CoreError::InvalidInput(format!(
                            "output '{}' not found in compare graph '{}'",
                            o, gb.id
                        )));
                    }
                }
            }
            requested_outputs.to_vec()
        };

        let plan_a = EvalPlan::compile(graph_a)?;
        let out_indices_a = plan_a.select_output_indices(&out_ids)?;
        let plan_b = match graph_b {
            Some(gb) => {
                let pb = EvalPlan::compile(gb)?;
                let ob = pb.select_output_indices(&out_ids)?;
                Some((pb, ob))
            }
            None => None,
        };
        Ok(Self {
            plan_a,
            out_indices_a,
            plan_b,
            out_ids,
            fired_only: false,
        })
    }

    /// Configures whether non-firing `tag_if` rules omit their `:off` branches (`M12 §3.7`).
    pub fn with_fired_only(mut self, fired_only: bool) -> Self {
        self.fired_only = fired_only;
        self
    }

    pub fn new_summary(&self) -> BatchSummary {
        BatchSummary::new(
            self.plan_a.graph_id().to_string(),
            self.plan_b
                .as_ref()
                .map(|(pb, _)| pb.graph_id().to_string()),
            self.out_ids.clone(),
        )
    }

    pub fn eval_record(
        &self,
        rec: &BatchRecord,
        scratch_a: &mut EvalScratch,
        scratch_b: &mut EvalScratch,
    ) -> Result<BatchEvalItem, CoreError> {
        let ea = self.plan_a.eval_point_slim_mode(
            &rec.state,
            &self.out_indices_a,
            scratch_a,
            true,
            self.fired_only,
        )?;

        let mut compare_outputs = None;
        let mut drifted = false;
        let mut label_changes = BTreeMap::new();
        let mut numeric_deltas = BTreeMap::new();
        let mut tag_changes = BTreeMap::new();

        if let Some((pb, ob_idx)) = &self.plan_b {
            let eb = pb.eval_point_slim(&rec.state, ob_idx, scratch_b, false)?;
            for oid in &self.out_ids {
                let va = &ea.outputs[oid];
                let vb = &eb.outputs[oid];
                if va != vb {
                    drifted = true;
                }
                match (va, vb) {
                    (
                        Outcome::Determined(ScalarValue::Num(na)),
                        Outcome::Determined(ScalarValue::Num(nb)),
                    ) => {
                        let delta = nb.checked_sub(*na)?;
                        if !delta.is_zero() {
                            numeric_deltas.insert(oid.clone(), delta);
                        }
                    }
                    (
                        Outcome::Determined(ScalarValue::Sym(sa)),
                        Outcome::Determined(ScalarValue::Sym(sb)),
                    ) => {
                        if sa != sb {
                            label_changes.insert(oid.clone(), (sa.clone(), sb.clone()));
                        }
                    }
                    (
                        Outcome::Determined(ScalarValue::Set(sa)),
                        Outcome::Determined(ScalarValue::Set(sb)),
                    ) => {
                        let added: BTreeSet<String> = sb.difference(sa).cloned().collect();
                        let removed: BTreeSet<String> = sa.difference(sb).cloned().collect();
                        if !added.is_empty() || !removed.is_empty() {
                            tag_changes.insert(oid.clone(), (added, removed));
                        }
                    }
                    _ => {}
                }
            }
            compare_outputs = Some(eb.outputs);
        }

        Ok(BatchEvalItem {
            id: rec.id.clone(),
            outputs: ea.outputs,
            defaulted: ea.defaulted,
            active_branches: ea.active_branches,
            compare_outputs,
            drifted,
            label_changes,
            numeric_deltas,
            tag_changes,
        })
    }
}

/// Parses a single JSONL record line (1-indexed `line_num`). Returns `Ok(None)` for blank lines.
pub fn parse_batch_line(
    raw_line: &str,
    line_num: usize,
    strict_missing: bool,
) -> Result<Option<BatchRecord>, CoreError> {
    let line = raw_line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    let val = parse_json(line)
        .map_err(|e| CoreError::InvalidInput(format!("batch JSONL line {}: {}", line_num, e)))?;
    let obj = match &val {
        JsonValue::Object(m) => m,
        _ => {
            return Err(CoreError::InvalidInput(format!(
                "batch JSONL line {}: expected JSON object",
                line_num
            )))
        }
    };
    let id = match obj.get("id") {
        Some(JsonValue::Str(s)) if !s.trim().is_empty() => s.clone(),
        _ => format!("row-{}", line_num),
    };
    let ctx = record_context("batch", line_num, obj);
    let mut state = parse_record_state(obj, &ctx)?;
    state.strict_missing = strict_missing;
    Ok(Some(BatchRecord { id, state }))
}

fn validate_jobs(jobs: usize) -> Result<usize, CoreError> {
    if jobs == 0 || jobs > MAX_BATCH_JOBS {
        return Err(CoreError::InvalidInput(format!(
            "--jobs must be between 1 and {}, got {}",
            MAX_BATCH_JOBS, jobs
        )));
    }
    Ok(jobs)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchReport {
    pub graph_a_id: String,
    pub graph_b_id: Option<String>,
    pub outputs: Vec<String>,
    pub total_records: usize,
    pub defaulted_records: usize,
    pub drifted_records: usize,
    pub status_counts: BTreeMap<String, BTreeMap<String, usize>>,
    pub category_counts: BTreeMap<String, BTreeMap<String, usize>>,
    pub transition_matrix: BTreeMap<String, BTreeMap<String, usize>>,
    pub max_numeric_deltas: BTreeMap<String, (String, Rational)>,
    pub items: Vec<BatchEvalItem>,
}

/// Top-level keys accepted in a batch/labeled JSONL record. `expected` is only
/// consumed by `calibrate`/`tune`; `batch` accepts and ignores it so one labeled
/// corpus can be reused across commands.
pub(crate) const RECORD_KEYS: [&str; 4] = ["id", "circumstances", "params", "expected"];

/// Human-readable record locator: `batch line 3 (id 'x')` (id only when explicit).
pub(crate) fn record_context(kind: &str, line: usize, obj: &BTreeMap<String, JsonValue>) -> String {
    match obj.get("id") {
        Some(JsonValue::Str(s)) if !s.trim().is_empty() => {
            format!("{} line {} (id '{}')", kind, line, s)
        }
        _ => format!("{} line {}", kind, line),
    }
}

pub(crate) fn duplicate_id_error(kind: &str, id: &str, first: usize, second: usize) -> CoreError {
    CoreError::InvalidInput(format!(
        "{} JSONL: duplicate record id '{}' on lines {} and {}",
        kind, id, first, second
    ))
}

/// Fail-closed record parse: rejects unknown top-level keys and non-object
/// `params`/`circumstances`, then builds the exact `StateInput`.
pub(crate) fn parse_record_state(
    obj: &BTreeMap<String, JsonValue>,
    ctx: &str,
) -> Result<StateInput, CoreError> {
    for k in obj.keys() {
        if !RECORD_KEYS.contains(&k.as_str()) {
            return Err(CoreError::InvalidInput(format!(
                "{}: unknown key '{}' (allowed: {})",
                ctx,
                k,
                RECORD_KEYS.join(", ")
            )));
        }
    }
    let mut state = StateInput::default();
    match obj.get("circumstances") {
        None => {}
        Some(JsonValue::Object(cm)) => {
            for (k, v) in cm {
                match v {
                    JsonValue::Null => {
                        state.missing_circumstances.insert(k.clone());
                    }
                    JsonValue::Str(s) => {
                        state.circumstances.insert(k.clone(), s.clone());
                    }
                    JsonValue::Array(arr) => {
                        let mut set = BTreeSet::new();
                        for (idx, item) in arr.iter().enumerate() {
                            match item {
                                JsonValue::Str(s) => {
                                    set.insert(s.clone());
                                }
                                _ => {
                                    return Err(CoreError::InvalidInput(format!(
                                        "{}: set circumstance '{}'[{}] must be a string",
                                        ctx, k, idx
                                    )))
                                }
                            }
                        }
                        state.set_circumstances.insert(k.clone(), set);
                    }
                    _ => {
                        return Err(CoreError::InvalidInput(format!(
                            "{}: circumstance '{}' must be a string, string array, or null",
                            ctx, k
                        )))
                    }
                }
            }
        }
        Some(_) => {
            return Err(CoreError::InvalidInput(format!(
                "{}: 'circumstances' must be a JSON object",
                ctx
            )))
        }
    }
    match obj.get("params") {
        None => {}
        Some(JsonValue::Object(pm)) => {
            for (k, v) in pm {
                match v {
                    JsonValue::Null => {
                        state.params.insert(k.clone(), None);
                    }
                    JsonValue::Str(s) => {
                        state.params.insert(k.clone(), Some(Rational::parse_exact(s)?));
                    }
                    JsonValue::Int(n) => {
                        state.params.insert(k.clone(), Some(Rational::from_int(*n)));
                    }
                    JsonValue::Float(raw) => {
                        return Err(CoreError::InvalidInput(format!(
                            "{}: floating-point literal '{}' is forbidden for param '{}'; encode exact decimals as strings",
                            ctx, raw, k
                        )))
                    }
                    _ => {
                        return Err(CoreError::InvalidInput(format!(
                            "{}: invalid value for param '{}'",
                            ctx, k
                        )))
                    }
                }
            }
        }
        Some(_) => {
            return Err(CoreError::InvalidInput(format!(
                "{}: 'params' must be a JSON object",
                ctx
            )))
        }
    }
    Ok(state)
}

pub fn parse_batch_jsonl(jsonl: &str) -> Result<Vec<BatchRecord>, CoreError> {
    let mut records = Vec::new();
    let mut seen_ids: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, raw_line) in jsonl.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let val = parse_json(line)
            .map_err(|e| CoreError::InvalidInput(format!("batch JSONL line {}: {}", idx + 1, e)))?;
        let obj = match &val {
            JsonValue::Object(m) => m,
            _ => {
                return Err(CoreError::InvalidInput(format!(
                    "batch JSONL line {}: expected JSON object",
                    idx + 1
                )))
            }
        };
        let id = match obj.get("id") {
            Some(JsonValue::Str(s)) if !s.trim().is_empty() => s.clone(),
            _ => format!("row-{}", idx + 1),
        };
        let ctx = record_context("batch", idx + 1, obj);
        let state = parse_record_state(obj, &ctx)?;
        if let Some(first) = seen_ids.insert(id.clone(), idx + 1) {
            return Err(duplicate_id_error("batch", &id, first, idx + 1));
        }
        records.push(BatchRecord { id, state });
    }
    Ok(records)
}

fn outcome_bucket_label(o: &Outcome<ScalarValue>) -> String {
    match o {
        Outcome::Determined(ScalarValue::Sym(s)) => s.clone(),
        Outcome::Determined(ScalarValue::Num(_)) => "determined:num".to_string(),
        Outcome::Determined(ScalarValue::Set(set)) => {
            let items: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
            format!("{{{}}}", items.join(","))
        }
        Outcome::Unresolved(m) => format!("unresolved:{}", m),
        Outcome::OutsideScope(b) => format!("outsideScope:{}", b),
    }
}

pub fn batch_eval(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    records: &[BatchRecord],
    requested_outputs: &[String],
) -> Result<BatchReport, CoreError> {
    batch_eval_parallel(graph_a, graph_b, records, requested_outputs, 1)
}

/// Evaluates `records` in deterministic input order using `jobs` stdlib threads (`1..=MAX_BATCH_JOBS`).
/// Like [`batch_eval_parallel`], with optional `fired_only` mode (`M12 §3.7`).
pub fn batch_eval_with_options(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    records: &[BatchRecord],
    requested_outputs: &[String],
    jobs: usize,
    fired_only: bool,
) -> Result<BatchReport, CoreError> {
    let jobs = validate_jobs(jobs)?;
    let engine =
        BatchEngine::compile(graph_a, graph_b, requested_outputs)?.with_fired_only(fired_only);
    if jobs == 1 || records.len() < 64 {
        let mut scratch_a = EvalScratch::new();
        let mut scratch_b = EvalScratch::new();
        let mut summary = engine.new_summary();
        let mut items = Vec::with_capacity(records.len());
        for rec in records {
            let item = engine.eval_record(rec, &mut scratch_a, &mut scratch_b)?;
            summary.record_item(&item)?;
            items.push(item);
        }
        return Ok(summary.into_report(items));
    }

    let worker_count = jobs.min(records.len());
    let chunk_size = records.len().div_ceil(worker_count);
    let chunks: Vec<&[BatchRecord]> = records.chunks(chunk_size).collect();
    let engine_ref = &engine;

    let chunk_results: Vec<Result<(Vec<BatchEvalItem>, BatchSummary), CoreError>> =
        std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(chunks.len());
            for slice in chunks {
                let handle = std::thread::Builder::new()
                    .stack_size(8 * 1024 * 1024)
                    .spawn_scoped(s, move || {
                        let mut scratch_a = EvalScratch::new();
                        let mut scratch_b = EvalScratch::new();
                        let mut summary = engine_ref.new_summary();
                        let mut items = Vec::with_capacity(slice.len());
                        for rec in slice {
                            let item =
                                engine_ref.eval_record(rec, &mut scratch_a, &mut scratch_b)?;
                            summary.record_item(&item)?;
                            items.push(item);
                        }
                        Ok((items, summary))
                    })
                    .expect("failed to spawn batch worker thread");
                handles.push(handle);
            }
            handles
                .into_iter()
                .map(|h| h.join().expect("batch worker thread panicked"))
                .collect()
        });

    let mut summary = engine.new_summary();
    let mut items = Vec::with_capacity(records.len());
    for res in chunk_results {
        let (chunk_items, chunk_summary) = res?;
        items.extend(chunk_items);
        summary.merge(chunk_summary)?;
    }
    Ok(summary.into_report(items))
}

pub fn batch_eval_parallel(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    records: &[BatchRecord],
    requested_outputs: &[String],
    jobs: usize,
) -> Result<BatchReport, CoreError> {
    batch_eval_with_options(graph_a, graph_b, records, requested_outputs, jobs, false)
}

struct StreamChunk {
    seq: u64,
    lines: Vec<(usize, String)>,
}

struct WorkQueueState {
    chunks: VecDeque<StreamChunk>,
    in_flight: usize,
    closed: bool,
    reader_err: Option<CoreError>,
}

struct BoundedWorkQueue {
    state: Mutex<WorkQueueState>,
    not_empty: Condvar,
    not_full: Condvar,
    max_inflight: usize,
    cancel: AtomicBool,
}

impl BoundedWorkQueue {
    fn new(max_inflight: usize) -> Self {
        Self {
            state: Mutex::new(WorkQueueState {
                chunks: VecDeque::new(),
                in_flight: 0,
                closed: false,
                reader_err: None,
            }),
            not_empty: Condvar::new(),
            not_full: Condvar::new(),
            max_inflight,
            cancel: AtomicBool::new(false),
        }
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        let _guard = self.state.lock().unwrap();
        self.not_empty.notify_all();
        self.not_full.notify_all();
    }

    fn push(&self, chunk: StreamChunk) -> bool {
        let mut st = self.state.lock().unwrap();
        while st.in_flight >= self.max_inflight && !self.cancel.load(Ordering::Acquire) {
            st = self.not_full.wait(st).unwrap();
        }
        if self.cancel.load(Ordering::Acquire) {
            return false;
        }
        st.chunks.push_back(chunk);
        st.in_flight += 1;
        self.not_empty.notify_one();
        true
    }

    fn pop(&self) -> Option<StreamChunk> {
        let mut st = self.state.lock().unwrap();
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return None;
            }
            if let Some(chunk) = st.chunks.pop_front() {
                return Some(chunk);
            }
            if st.closed {
                return None;
            }
            st = self.not_empty.wait(st).unwrap();
        }
    }

    fn retire_one(&self) {
        let mut st = self.state.lock().unwrap();
        st.in_flight = st.in_flight.saturating_sub(1);
        self.not_full.notify_one();
    }

    fn finish_reader(&self, err: Option<CoreError>) {
        let mut st = self.state.lock().unwrap();
        st.closed = true;
        if let Some(e) = err {
            st.reader_err = Some(e);
        }
        self.not_empty.notify_all();
    }

    fn take_reader_err(&self) -> Option<CoreError> {
        self.state.lock().unwrap().reader_err.take()
    }
}

/// Streams JSONL records in constant memory (bounded in-flight chunks) across `jobs` stdlib
/// threads, invoking `on_item` strictly in input order and returning the exact aggregate summary.
pub fn batch_eval_stream<R, F>(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    reader: R,
    requested_outputs: &[String],
    strict_missing: bool,
    jobs: usize,
    on_item: F,
) -> Result<BatchSummary, CoreError>
where
    R: BufRead + Send,
    F: FnMut(&BatchEvalItem) -> Result<(), CoreError>,
{
    let (summary, _) = batch_eval_stream_with_stats(
        graph_a,
        graph_b,
        reader,
        requested_outputs,
        strict_missing,
        jobs,
        on_item,
    )?;
    Ok(summary)
}

/// Like [`batch_eval_stream`], also returning per-worker evaluated record counts (length `jobs`).
pub fn batch_eval_stream_with_stats<R, F>(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    mut reader: R,
    requested_outputs: &[String],
    strict_missing: bool,
    jobs: usize,
    mut on_item: F,
) -> Result<(BatchSummary, Vec<usize>), CoreError>
where
    R: BufRead + Send,
    F: FnMut(&BatchEvalItem) -> Result<(), CoreError>,
{
    let jobs = validate_jobs(jobs)?;
    let engine = BatchEngine::compile(graph_a, graph_b, requested_outputs)?;
    if jobs == 1 {
        let mut scratch_a = EvalScratch::new();
        let mut scratch_b = EvalScratch::new();
        let mut summary = engine.new_summary();
        let mut line_buf = String::new();
        let mut line_num = 0usize;
        let mut count = 0usize;
        loop {
            line_buf.clear();
            let n = reader.read_line(&mut line_buf).map_err(|e| {
                CoreError::InvalidInput(format!("failed reading batch stream: {}", e))
            })?;
            if n == 0 {
                break;
            }
            line_num += 1;
            let Some(rec) = parse_batch_line(&line_buf, line_num, strict_missing)? else {
                continue;
            };
            let item = engine.eval_record(&rec, &mut scratch_a, &mut scratch_b)?;
            summary.record_item(&item)?;
            on_item(&item)?;
            count += 1;
        }
        return Ok((summary, vec![count]));
    }

    let max_inflight = jobs.saturating_mul(2).max(2);
    let queue = BoundedWorkQueue::new(max_inflight);
    let (tx, rx) = mpsc::channel::<(u64, Result<(Vec<BatchEvalItem>, BatchSummary), CoreError>)>();
    let engine_ref = &engine;
    let queue_ref = &queue;

    let (collector_res, worker_counts) = std::thread::scope(|s| {
        let reader_handle = std::thread::Builder::new()
            .spawn_scoped(s, move || {
                let mut seq = 0u64;
                let mut line_num = 0usize;
                let mut lines: Vec<(usize, String)> = Vec::with_capacity(STREAM_CHUNK_LINES);
                loop {
                    if queue_ref.cancel.load(Ordering::Acquire) {
                        queue_ref.finish_reader(None);
                        return;
                    }
                    let mut raw = String::new();
                    match reader.read_line(&mut raw) {
                        Ok(0) => {
                            if !lines.is_empty() {
                                let _ = queue_ref.push(StreamChunk { seq, lines });
                            }
                            queue_ref.finish_reader(None);
                            return;
                        }
                        Ok(_) => {
                            line_num += 1;
                            if raw.trim().is_empty() {
                                continue;
                            }
                            lines.push((line_num, raw));
                            if lines.len() >= STREAM_CHUNK_LINES {
                                let batch = std::mem::replace(
                                    &mut lines,
                                    Vec::with_capacity(STREAM_CHUNK_LINES),
                                );
                                if !queue_ref.push(StreamChunk { seq, lines: batch }) {
                                    queue_ref.finish_reader(None);
                                    return;
                                }
                                seq += 1;
                            }
                        }
                        Err(e) => {
                            if !lines.is_empty() {
                                let _ = queue_ref.push(StreamChunk { seq, lines });
                            }
                            queue_ref.finish_reader(Some(CoreError::InvalidInput(format!(
                                "failed reading batch stream: {}",
                                e
                            ))));
                            return;
                        }
                    }
                }
            })
            .expect("failed to spawn batch reader thread");

        let mut worker_handles = Vec::with_capacity(jobs);
        for _ in 0..jobs {
            let tx_w = tx.clone();
            let handle = std::thread::Builder::new()
                .stack_size(8 * 1024 * 1024)
                .spawn_scoped(s, move || {
                    let mut scratch_a = EvalScratch::new();
                    let mut scratch_b = EvalScratch::new();
                    let mut processed = 0usize;
                    while let Some(chunk) = queue_ref.pop() {
                        let mut items = Vec::with_capacity(chunk.lines.len());
                        let mut partial = engine_ref.new_summary();
                        let mut chunk_err: Option<CoreError> = None;
                        for (ln, raw) in chunk.lines {
                            if queue_ref.cancel.load(Ordering::Acquire) {
                                break;
                            }
                            match parse_batch_line(&raw, ln, strict_missing) {
                                Ok(Some(rec)) => {
                                    match engine_ref.eval_record(
                                        &rec,
                                        &mut scratch_a,
                                        &mut scratch_b,
                                    ) {
                                        Ok(item) => {
                                            if let Err(e) = partial.record_item(&item) {
                                                chunk_err = Some(e);
                                                break;
                                            }
                                            items.push(item);
                                            processed += 1;
                                        }
                                        Err(e) => {
                                            chunk_err = Some(e);
                                            break;
                                        }
                                    }
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    chunk_err = Some(e);
                                    break;
                                }
                            }
                        }
                        let payload = match chunk_err {
                            Some(e) => Err(e),
                            None => Ok((items, partial)),
                        };
                        if tx_w.send((chunk.seq, payload)).is_err() {
                            break;
                        }
                    }
                    processed
                })
                .expect("failed to spawn batch worker thread");
            worker_handles.push(handle);
        }
        drop(tx);

        let mut summary = engine_ref.new_summary();
        let mut pending: BTreeMap<u64, Result<(Vec<BatchEvalItem>, BatchSummary), CoreError>> =
            BTreeMap::new();
        let mut next_seq = 0u64;
        let mut first_err: Option<CoreError> = None;

        while let Ok((seq, res)) = rx.recv() {
            pending.insert(seq, res);
            while let Some(ordered_res) = pending.remove(&next_seq) {
                next_seq += 1;
                queue_ref.retire_one();
                match ordered_res {
                    Ok((items, partial)) => {
                        for item in &items {
                            if let Err(e) = on_item(item) {
                                first_err = Some(e);
                                queue_ref.cancel();
                                break;
                            }
                        }
                        if first_err.is_some() {
                            break;
                        }
                        if let Err(e) = summary.merge(partial) {
                            first_err = Some(e);
                            queue_ref.cancel();
                            break;
                        }
                    }
                    Err(e) => {
                        first_err = Some(e);
                        queue_ref.cancel();
                        break;
                    }
                }
            }
            if first_err.is_some() {
                break;
            }
        }

        drop(rx);
        reader_handle.join().expect("batch reader thread panicked");
        let counts: Vec<usize> = worker_handles
            .into_iter()
            .map(|h| h.join().expect("batch worker thread panicked"))
            .collect();

        let final_res = if let Some(e) = first_err {
            Err(e)
        } else if let Some(e) = queue_ref.take_reader_err() {
            Err(e)
        } else {
            Ok(summary)
        };
        (final_res, counts)
    });

    Ok((collector_res?, worker_counts))
}

/// Streams JSONL records in constant memory across `jobs` stdlib threads, formatting each
/// record on the worker thread into a per-chunk buffer (eliminating cross-thread `BatchEvalItem`
/// deallocation and single-thread serialization bottlenecks) and delivering formatted chunks in
/// strict input order.
///
/// Returning `Ok(false)` from `on_chunk` cancels workers immediately (e.g. on `BrokenPipe`) and
/// returns `Ok((summary, true))`.
#[allow(clippy::too_many_arguments)]
pub fn batch_eval_stream_formatted<R, F, W>(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    reader: R,
    requested_outputs: &[String],
    strict_missing: bool,
    jobs: usize,
    format_item: F,
    on_chunk: W,
) -> Result<(BatchSummary, bool), CoreError>
where
    R: BufRead + Send,
    F: Fn(&BatchEvalItem, &mut String) + Sync,
    W: FnMut(&str) -> Result<bool, CoreError>,
{
    batch_eval_stream_formatted_with_options(
        graph_a,
        graph_b,
        reader,
        requested_outputs,
        strict_missing,
        jobs,
        false,
        format_item,
        on_chunk,
    )
}

/// Like [`batch_eval_stream_formatted`], with optional `fired_only` mode (`M12 §3.7`).
#[allow(clippy::too_many_arguments)]
pub fn batch_eval_stream_formatted_with_options<R, F, W>(
    graph_a: &FormulaGraph,
    graph_b: Option<&FormulaGraph>,
    mut reader: R,
    requested_outputs: &[String],
    strict_missing: bool,
    jobs: usize,
    fired_only: bool,
    format_item: F,
    mut on_chunk: W,
) -> Result<(BatchSummary, bool), CoreError>
where
    R: BufRead + Send,
    F: Fn(&BatchEvalItem, &mut String) + Sync,
    W: FnMut(&str) -> Result<bool, CoreError>,
{
    let jobs = validate_jobs(jobs)?;
    let engine =
        BatchEngine::compile(graph_a, graph_b, requested_outputs)?.with_fired_only(fired_only);
    if jobs == 1 {
        let mut scratch_a = EvalScratch::new();
        let mut scratch_b = EvalScratch::new();
        let mut summary = engine.new_summary();
        let mut line_buf = String::new();
        let mut out_buf = String::with_capacity(64 * 1024);
        let mut line_num = 0usize;
        let mut stopped_early = false;
        loop {
            line_buf.clear();
            let n = reader.read_line(&mut line_buf).map_err(|e| {
                CoreError::InvalidInput(format!("failed reading batch stream: {}", e))
            })?;
            if n == 0 {
                break;
            }
            line_num += 1;
            let Some(rec) = parse_batch_line(&line_buf, line_num, strict_missing)? else {
                continue;
            };
            let item = engine.eval_record(&rec, &mut scratch_a, &mut scratch_b)?;
            summary.record_item(&item)?;
            format_item(&item, &mut out_buf);
            if out_buf.len() >= 32 * 1024 {
                if !on_chunk(&out_buf)? {
                    stopped_early = true;
                    break;
                }
                out_buf.clear();
            }
        }
        if !stopped_early && !out_buf.is_empty() && !on_chunk(&out_buf)? {
            stopped_early = true;
        }
        return Ok((summary, stopped_early));
    }

    let max_inflight = jobs.saturating_mul(2).max(2);
    let queue = BoundedWorkQueue::new(max_inflight);
    let (tx, rx) = mpsc::channel::<(u64, Result<(String, BatchSummary), CoreError>)>();
    let engine_ref = &engine;
    let queue_ref = &queue;
    let format_ref = &format_item;

    let res = std::thread::scope(|s| {
        let reader_handle = std::thread::Builder::new()
            .spawn_scoped(s, move || {
                let mut seq = 0u64;
                let mut line_num = 0usize;
                let mut line_buf = String::with_capacity(512);
                let mut lines: Vec<(usize, String)> = Vec::with_capacity(STREAM_CHUNK_LINES);
                loop {
                    if queue_ref.cancel.load(Ordering::Acquire) {
                        queue_ref.finish_reader(None);
                        return;
                    }
                    line_buf.clear();
                    match reader.read_line(&mut line_buf) {
                        Ok(0) => {
                            if !lines.is_empty() {
                                let _ = queue_ref.push(StreamChunk { seq, lines });
                            }
                            queue_ref.finish_reader(None);
                            return;
                        }
                        Ok(_) => {
                            line_num += 1;
                            if line_buf.trim().is_empty() {
                                continue;
                            }
                            lines.push((line_num, line_buf.clone()));
                            if lines.len() >= STREAM_CHUNK_LINES {
                                let batch = std::mem::replace(
                                    &mut lines,
                                    Vec::with_capacity(STREAM_CHUNK_LINES),
                                );
                                if !queue_ref.push(StreamChunk { seq, lines: batch }) {
                                    queue_ref.finish_reader(None);
                                    return;
                                }
                                seq += 1;
                            }
                        }
                        Err(e) => {
                            if !lines.is_empty() {
                                let _ = queue_ref.push(StreamChunk { seq, lines });
                            }
                            queue_ref.finish_reader(Some(CoreError::InvalidInput(format!(
                                "failed reading batch stream: {}",
                                e
                            ))));
                            return;
                        }
                    }
                }
            })
            .expect("failed to spawn batch reader thread");

        let mut worker_handles = Vec::with_capacity(jobs);
        for _ in 0..jobs {
            let tx_w = tx.clone();
            let handle = std::thread::Builder::new()
                .stack_size(8 * 1024 * 1024)
                .spawn_scoped(s, move || {
                    let mut scratch_a = EvalScratch::new();
                    let mut scratch_b = EvalScratch::new();
                    while let Some(chunk) = queue_ref.pop() {
                        let mut chunk_buf = String::with_capacity(chunk.lines.len() * 192);
                        let mut partial = engine_ref.new_summary();
                        let mut chunk_err: Option<CoreError> = None;
                        for (ln, raw) in chunk.lines {
                            if queue_ref.cancel.load(Ordering::Acquire) {
                                break;
                            }
                            match parse_batch_line(&raw, ln, strict_missing) {
                                Ok(Some(rec)) => {
                                    match engine_ref.eval_record(
                                        &rec,
                                        &mut scratch_a,
                                        &mut scratch_b,
                                    ) {
                                        Ok(item) => {
                                            if let Err(e) = partial.record_item(&item) {
                                                chunk_err = Some(e);
                                                break;
                                            }
                                            format_ref(&item, &mut chunk_buf);
                                        }
                                        Err(e) => {
                                            chunk_err = Some(e);
                                            break;
                                        }
                                    }
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    chunk_err = Some(e);
                                    break;
                                }
                            }
                        }
                        let payload = match chunk_err {
                            Some(e) => Err(e),
                            None => Ok((chunk_buf, partial)),
                        };
                        if tx_w.send((chunk.seq, payload)).is_err() {
                            break;
                        }
                    }
                })
                .expect("failed to spawn batch worker thread");
            worker_handles.push(handle);
        }
        drop(tx);

        let mut summary = engine_ref.new_summary();
        let mut pending: BTreeMap<u64, Result<(String, BatchSummary), CoreError>> = BTreeMap::new();
        let mut next_seq = 0u64;
        let mut first_err: Option<CoreError> = None;
        let mut stopped_early = false;

        while let Ok((seq, res)) = rx.recv() {
            pending.insert(seq, res);
            while let Some(ordered_res) = pending.remove(&next_seq) {
                next_seq += 1;
                queue_ref.retire_one();
                match ordered_res {
                    Ok((chunk_buf, partial)) => {
                        if !chunk_buf.is_empty() {
                            match on_chunk(&chunk_buf) {
                                Ok(true) => {}
                                Ok(false) => {
                                    stopped_early = true;
                                    queue_ref.cancel();
                                    break;
                                }
                                Err(e) => {
                                    first_err = Some(e);
                                    queue_ref.cancel();
                                    break;
                                }
                            }
                        }
                        if let Err(e) = summary.merge(partial) {
                            first_err = Some(e);
                            queue_ref.cancel();
                            break;
                        }
                    }
                    Err(e) => {
                        first_err = Some(e);
                        queue_ref.cancel();
                        break;
                    }
                }
            }
            if first_err.is_some() || stopped_early {
                break;
            }
        }

        drop(rx);
        reader_handle.join().expect("batch reader thread panicked");
        for h in worker_handles {
            h.join().expect("batch worker thread panicked");
        }

        if let Some(e) = first_err {
            Err(e)
        } else if stopped_early {
            Ok((summary, true))
        } else if let Some(e) = queue_ref.take_reader_err() {
            Err(e)
        } else {
            Ok((summary, false))
        }
    });

    res
}
