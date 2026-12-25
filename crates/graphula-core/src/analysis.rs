use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{parse_json, CircumstanceKind, FormulaGraph, JsonValue, Outcome, Rational};

use crate::engine::{
    analyze_cliffs, eval_point, select_outputs, Boundary, BoundaryKind, StateInput,
};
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
        Outcome::Determined(ScalarValue::Num(r)) => r.to_exact_string(),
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
    let out_ids = if requested_outputs.is_empty() {
        let a_ids = select_outputs(graph_a, &[])?;
        match graph_b {
            Some(gb) => {
                let b_set: BTreeSet<String> = gb.nodes.iter().map(|n| n.id.clone()).collect();
                let common: Vec<String> =
                    a_ids.into_iter().filter(|id| b_set.contains(id)).collect();
                if common.is_empty() {
                    return Err(CoreError::InvalidInput(
                        "graphs share no common output nodes; pass --output explicitly".to_string(),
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

    let plan_a = crate::plan::EvalPlan::compile(graph_a)?;
    let out_indices_a = plan_a.select_output_indices(&out_ids)?;
    let plan_b = match graph_b {
        Some(gb) => Some((crate::plan::EvalPlan::compile(gb)?, gb)),
        None => None,
    };
    let out_indices_b = match &plan_b {
        Some((pb, _)) => Some(pb.select_output_indices(&out_ids)?),
        None => None,
    };

    let mut scratch_a = crate::plan::EvalScratch::new();
    let mut scratch_b = crate::plan::EvalScratch::new();

    let mut items = Vec::with_capacity(records.len());
    let mut defaulted_records = 0usize;
    let mut drifted_records = 0usize;
    let mut status_counts: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut category_counts: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut transition_matrix: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut max_numeric_deltas: BTreeMap<String, (String, Rational)> = BTreeMap::new();

    for rec in records {
        let ea = plan_a.eval_point_slim(&rec.state, &out_indices_a, &mut scratch_a, true)?;
        if !ea.defaulted.is_empty() {
            defaulted_records += 1;
        }
        for oid in &out_ids {
            let val = &ea.outputs[oid];
            *status_counts
                .entry(oid.clone())
                .or_default()
                .entry(val.status_tag().to_string())
                .or_insert(0) += 1;
            if let Outcome::Determined(ScalarValue::Sym(sym)) = val {
                *category_counts
                    .entry(oid.clone())
                    .or_default()
                    .entry(sym.clone())
                    .or_insert(0) += 1;
            }
        }

        let mut compare_outputs = None;
        let mut drifted = false;
        let mut label_changes = BTreeMap::new();
        let mut numeric_deltas = BTreeMap::new();
        let mut tag_changes = BTreeMap::new();

        if let (Some((pb, _)), Some(ob_idx)) = (&plan_b, &out_indices_b) {
            let eb = pb.eval_point_slim(&rec.state, ob_idx, &mut scratch_b, false)?;
            for oid in &out_ids {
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
                            let abs_d = delta.checked_abs()?;
                            let replace = match max_numeric_deltas.get(oid) {
                                None => true,
                                Some((_, prev)) => abs_d > prev.checked_abs()?,
                            };
                            if replace {
                                max_numeric_deltas.insert(oid.clone(), (rec.id.clone(), delta));
                            }
                        }
                    }
                    (
                        Outcome::Determined(ScalarValue::Sym(sa)),
                        Outcome::Determined(ScalarValue::Sym(sb)),
                    ) => {
                        let key = format!("{} -> {}", sa, sb);
                        *transition_matrix
                            .entry(oid.clone())
                            .or_default()
                            .entry(key)
                            .or_insert(0) += 1;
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
                    _ => {
                        let key = format!(
                            "{} -> {}",
                            outcome_bucket_label(va),
                            outcome_bucket_label(vb)
                        );
                        *transition_matrix
                            .entry(oid.clone())
                            .or_default()
                            .entry(key)
                            .or_insert(0) += 1;
                    }
                }
            }
            if drifted {
                drifted_records += 1;
            }
            compare_outputs = Some(eb.outputs);
        }

        items.push(BatchEvalItem {
            id: rec.id.clone(),
            outputs: ea.outputs,
            defaulted: ea.defaulted,
            active_branches: ea.active_branches,
            compare_outputs,
            drifted,
            label_changes,
            numeric_deltas,
            tag_changes,
        });
    }

    Ok(BatchReport {
        graph_a_id: graph_a.id.clone(),
        graph_b_id: graph_b.map(|g| g.id.clone()),
        outputs: out_ids,
        total_records: records.len(),
        defaulted_records,
        drifted_records,
        status_counts,
        category_counts,
        transition_matrix,
        max_numeric_deltas,
        items,
    })
}
