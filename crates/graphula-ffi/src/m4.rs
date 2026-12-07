use std::collections::BTreeMap;

use graphula_core::{
    batch_eval, calibrate_corpus, discretize_1d, discretize_2d, eval_summary_json,
    evaluate_held_out_1d, evaluate_held_out_2d, explain_point, flip_2d, kfold_1d_json,
    kfold_2d_json, kfold_tune_1d, kfold_tune_2d, optimize_1d, optimize_2d, parse_batch_jsonl,
    parse_labeled_jsonl, render_atlas_1d_html, render_atlas_2d_html, render_tune_2d_html,
    render_tune_html, transition_1d, tune_1d, tune_2d, BatchRecord, BinaryMetrics, CellFormula2D,
    Constraint, LabeledRecord, OptDirection, Point2D, SingleCalibration, StateInput, TuneCell2D,
    TuneConstraints, TuneInterval, TuneObjective, DEFAULT_MAX_CELLS_2D, DEFAULT_MAX_TUNE_CELLS_2D,
};
use graphula_ir::{parse_json, FormulaGraph, JsonValue, Outcome, Rational};

use crate::{
    err_json, get_opt_bool, get_opt_rat, get_req_str, outcome_scalar_json, parse_graph_field,
    parse_state, parse_string_list, resolve_bounds, set_json,
};

fn parse_graph_named(obj: &BTreeMap<String, JsonValue>, key: &str) -> Result<FormulaGraph, String> {
    let gval = obj
        .get(key)
        .ok_or_else(|| format!("missing required field '{}'", key))?;
    let gstr = match gval {
        JsonValue::Str(s) => s.clone(),
        JsonValue::Object(_) => gval.to_compact_string(),
        _ => {
            return Err(format!(
                "'{}' must be a graphula/v1 JSON object or JSON string",
                key
            ))
        }
    };
    FormulaGraph::from_json_str(&gstr).map_err(|e| e.to_string())
}

fn parse_opt_graph_named(
    obj: &BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<Option<FormulaGraph>, String> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        _ => Ok(Some(parse_graph_named(obj, key)?)),
    }
}

fn opt_rat_json(r: Option<Rational>) -> JsonValue {
    match r {
        Some(v) => JsonValue::Str(v.to_exact_string()),
        None => JsonValue::Null,
    }
}

fn parse_records_batch(obj: &BTreeMap<String, JsonValue>) -> Result<Vec<BatchRecord>, String> {
    let strict_missing = get_opt_bool(obj, "strict_missing")?;
    let mut records = if let Some(JsonValue::Str(jsonl)) = obj.get("jsonl") {
        parse_batch_jsonl(jsonl).map_err(|e| e.to_string())?
    } else if let Some(JsonValue::Array(arr)) = obj.get("records") {
        let mut lines = Vec::with_capacity(arr.len());
        for item in arr {
            lines.push(item.to_compact_string());
        }
        parse_batch_jsonl(&lines.join("\n")).map_err(|e| e.to_string())?
    } else {
        return Err("expected 'records' (array) or 'jsonl' (string)".to_string());
    };
    if strict_missing {
        for rec in &mut records {
            rec.state.strict_missing = true;
        }
    }
    Ok(records)
}

fn parse_records_labeled(obj: &BTreeMap<String, JsonValue>) -> Result<Vec<LabeledRecord>, String> {
    parse_records_labeled_keys(obj, "jsonl", "records")?
        .ok_or_else(|| "expected 'records' (array) or 'jsonl' (string)".to_string())
}

fn parse_records_labeled_keys(
    obj: &BTreeMap<String, JsonValue>,
    jsonl_key: &str,
    records_key: &str,
) -> Result<Option<Vec<LabeledRecord>>, String> {
    let strict_missing = get_opt_bool(obj, "strict_missing")?;
    let has_jsonl = matches!(obj.get(jsonl_key), Some(v) if !matches!(v, JsonValue::Null));
    let has_records = matches!(obj.get(records_key), Some(v) if !matches!(v, JsonValue::Null));
    if !has_jsonl && !has_records {
        return Ok(None);
    }
    let mut out = if has_jsonl {
        match obj.get(jsonl_key) {
            Some(JsonValue::Str(jsonl)) => parse_labeled_jsonl(jsonl).map_err(|e| e.to_string())?,
            _ => return Err(format!("'{}' must be a JSONL string", jsonl_key)),
        }
    } else {
        match obj.get(records_key) {
            Some(JsonValue::Array(arr)) => {
                // Route through the strict JSONL parser so FFI records get the same
                // unknown-key, non-object and duplicate-id rejection as the CLI.
                let mut lines = Vec::with_capacity(arr.len());
                for (idx, item) in arr.iter().enumerate() {
                    if !matches!(item, JsonValue::Object(_)) {
                        return Err(format!("{}[{}]: expected JSON object", records_key, idx));
                    }
                    lines.push(item.to_compact_string());
                }
                parse_labeled_jsonl(&lines.join("\n")).map_err(|e| e.to_string())?
            }
            _ => {
                return Err(format!(
                    "'{}' must be an array of record objects",
                    records_key
                ))
            }
        }
    };
    if strict_missing {
        for rec in &mut out {
            rec.state.strict_missing = true;
        }
    }
    Ok(Some(out))
}

fn parse_opt_folds(obj: &BTreeMap<String, JsonValue>) -> Result<Option<usize>, String> {
    match obj.get("folds") {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::Int(n)) => {
            let k =
                usize::try_from(*n).map_err(|_| "'folds' must be an integer >= 2".to_string())?;
            if k < 2 {
                return Err(format!("'folds' must be >= 2, got {}", k));
            }
            Ok(Some(k))
        }
        _ => Err("'folds' must be an integer >= 2".to_string()),
    }
}

fn parse_state_field(
    obj: &BTreeMap<String, JsonValue>,
    circ_key: &str,
    param_key: &str,
) -> Result<StateInput, String> {
    let mut sub = BTreeMap::new();
    if let Some(v) = obj.get(circ_key) {
        sub.insert("circumstances".to_string(), v.clone());
    }
    if let Some(v) = obj.get(param_key) {
        sub.insert("params".to_string(), v.clone());
    }
    parse_state(&sub)
}

fn binary_metrics_json(b: &BinaryMetrics) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "positive_label".to_string(),
        JsonValue::Str(b.positive_label.clone()),
    );
    m.insert("tp".to_string(), JsonValue::Int(b.tp as i128));
    m.insert("fp".to_string(), JsonValue::Int(b.fp as i128));
    m.insert("tn".to_string(), JsonValue::Int(b.tn as i128));
    m.insert("fn".to_string(), JsonValue::Int(b.fn_count as i128));
    m.insert("precision".to_string(), opt_rat_json(b.precision));
    m.insert("recall".to_string(), opt_rat_json(b.recall));
    m.insert("fpr".to_string(), opt_rat_json(b.fpr));
    m.insert("fnr".to_string(), opt_rat_json(b.fnr));
    m.insert("f1".to_string(), opt_rat_json(b.f1));
    JsonValue::Object(m)
}

fn single_cal_json(c: &SingleCalibration) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("graph_id".to_string(), JsonValue::Str(c.graph_id.clone()));
    m.insert(
        "total_records".to_string(),
        JsonValue::Int(c.total_records as i128),
    );
    m.insert(
        "labeled_records".to_string(),
        JsonValue::Int(c.labeled_records as i128),
    );
    m.insert(
        "determined_records".to_string(),
        JsonValue::Int(c.determined_records as i128),
    );
    m.insert(
        "unresolved_records".to_string(),
        JsonValue::Int(c.unresolved_records as i128),
    );
    m.insert(
        "outside_scope_records".to_string(),
        JsonValue::Int(c.outside_scope_records as i128),
    );
    m.insert(
        "correct_records".to_string(),
        JsonValue::Int(c.correct_records as i128),
    );
    m.insert(
        "incorrect_records".to_string(),
        JsonValue::Int(c.incorrect_records as i128),
    );
    m.insert("accuracy".to_string(), opt_rat_json(c.accuracy));
    m.insert(
        "confusion_matrix".to_string(),
        JsonValue::Object(
            c.confusion_matrix
                .iter()
                .map(|(exp, row)| {
                    (
                        exp.clone(),
                        JsonValue::Object(
                            row.iter()
                                .map(|(pred, cnt)| (pred.clone(), JsonValue::Int(*cnt as i128)))
                                .collect(),
                        ),
                    )
                })
                .collect(),
        ),
    );
    m.insert(
        "binary".to_string(),
        match &c.binary {
            Some(b) => binary_metrics_json(b),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "branch_blame".to_string(),
        JsonValue::Array(
            c.branch_blame
                .iter()
                .map(|bb| {
                    let mut bm = BTreeMap::new();
                    bm.insert(
                        "branch_id".to_string(),
                        JsonValue::Str(bb.branch_id.clone()),
                    );
                    bm.insert("total".to_string(), JsonValue::Int(bb.total as i128));
                    bm.insert("correct".to_string(), JsonValue::Int(bb.correct as i128));
                    bm.insert(
                        "incorrect".to_string(),
                        JsonValue::Int(bb.incorrect as i128),
                    );
                    bm.insert("fp".to_string(), JsonValue::Int(bb.fp as i128));
                    bm.insert("fn".to_string(), JsonValue::Int(bb.fn_count as i128));
                    JsonValue::Object(bm)
                })
                .collect(),
        ),
    );
    m.insert(
        "error_forensics".to_string(),
        JsonValue::Array(
            c.error_forensics
                .iter()
                .map(|ef| {
                    let mut em = BTreeMap::new();
                    em.insert("id".to_string(), JsonValue::Str(ef.id.clone()));
                    em.insert("expected".to_string(), JsonValue::Str(ef.expected.clone()));
                    em.insert(
                        "predicted".to_string(),
                        JsonValue::Str(ef.predicted.clone()),
                    );
                    em.insert(
                        "error_kind".to_string(),
                        JsonValue::Str(ef.error_kind.as_str().to_string()),
                    );
                    em.insert(
                        "margin_class".to_string(),
                        JsonValue::Str(ef.margin_class.as_str().to_string()),
                    );
                    em.insert(
                        "closest_axis".to_string(),
                        match &ef.closest_axis {
                            Some(s) => JsonValue::Str(s.clone()),
                            None => JsonValue::Null,
                        },
                    );
                    em.insert("closest_delta".to_string(), opt_rat_json(ef.closest_delta));
                    em.insert(
                        "closest_normalized_margin".to_string(),
                        opt_rat_json(ef.closest_normalized_margin),
                    );
                    JsonValue::Object(em)
                })
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

fn tune_interval_json(iv: &TuneInterval) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("index".to_string(), JsonValue::Int(iv.index as i128));
    m.insert(
        "interval".to_string(),
        JsonValue::Str(iv.interval.to_notation()),
    );
    m.insert(
        "width".to_string(),
        JsonValue::Str(iv.width.to_exact_string()),
    );
    m.insert(
        "margin".to_string(),
        JsonValue::Str(iv.margin.to_exact_string()),
    );
    m.insert(
        "witness".to_string(),
        JsonValue::Str(iv.witness.to_exact_string()),
    );
    m.insert("tp".to_string(), JsonValue::Int(iv.tp as i128));
    m.insert("fp".to_string(), JsonValue::Int(iv.fp as i128));
    m.insert("tn".to_string(), JsonValue::Int(iv.tn as i128));
    m.insert("fn".to_string(), JsonValue::Int(iv.fn_count as i128));
    m.insert("precision".to_string(), opt_rat_json(iv.precision));
    m.insert("recall".to_string(), opt_rat_json(iv.recall));
    m.insert("fpr".to_string(), opt_rat_json(iv.fpr));
    m.insert("fnr".to_string(), opt_rat_json(iv.fnr));
    m.insert("accuracy".to_string(), opt_rat_json(iv.accuracy));
    m.insert("f1".to_string(), opt_rat_json(iv.f1));
    m.insert(
        "weighted_cost".to_string(),
        JsonValue::Str(iv.weighted_cost.to_exact_string()),
    );
    m.insert("feasible".to_string(), JsonValue::Bool(iv.feasible));
    m.insert(
        "left_flip_ids".to_string(),
        JsonValue::Array(
            iv.left_flip_ids
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    m.insert(
        "right_flip_ids".to_string(),
        JsonValue::Array(
            iv.right_flip_ids
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

pub fn dispatch_atlas2d(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph = parse_graph_field(obj)?;
        let axis_x = get_req_str(obj, "axis_x")?;
        let axis_y = get_req_str(obj, "axis_y")?;
        let (x_lo, x_hi) = resolve_bounds(
            &graph,
            axis_x,
            get_opt_rat(obj, "min_x")?,
            get_opt_rat(obj, "max_x")?,
        )?;
        let (y_lo, y_hi) = resolve_bounds(
            &graph,
            axis_y,
            get_opt_rat(obj, "min_y")?,
            get_opt_rat(obj, "max_y")?,
        )?;
        let max_cells =
            parse_opt_max_cells(obj, DEFAULT_MAX_CELLS_2D, graphula_core::MAX_CELLS_CEILING)?;
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let atlas = discretize_2d(
            &graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, &state, &outputs, max_cells,
        )
        .map_err(|e| e.to_string())?;

        let regimes = atlas
            .regimes
            .iter()
            .map(|r| {
                let mut rm = BTreeMap::new();
                rm.insert("index".to_string(), JsonValue::Int(r.index as i128));
                rm.insert("area".to_string(), JsonValue::Str(r.area.to_exact_string()));
                rm.insert(
                    "witness".to_string(),
                    JsonValue::Array(vec![
                        JsonValue::Str(r.witness.x.to_exact_string()),
                        JsonValue::Str(r.witness.y.to_exact_string()),
                    ]),
                );
                let mut fms = BTreeMap::new();
                for (oid, ro) in &r.outputs {
                    let s = match &ro.formula {
                        Outcome::Determined(CellFormula2D::Num(a)) => {
                            a.to_formula_string(axis_x, axis_y)
                        }
                        Outcome::Determined(f) => f.to_formula_string(axis_x, axis_y),
                        Outcome::Unresolved(m) => format!("unresolved({})", m),
                        Outcome::OutsideScope(b) => format!("outsideScope({})", b),
                    };
                    fms.insert(oid.clone(), JsonValue::Str(s));
                }
                rm.insert("formulas".to_string(), JsonValue::Object(fms));
                JsonValue::Object(rm)
            })
            .collect();

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(atlas.graph_id));
        out.insert("defaulted".to_string(), set_json(&atlas.defaulted));
        out.insert(
            "total_area".to_string(),
            JsonValue::Str(atlas.total_area.to_exact_string()),
        );
        out.insert(
            "adjacencies_count".to_string(),
            JsonValue::Int(atlas.adjacencies.len() as i128),
        );
        out.insert("regimes".to_string(), JsonValue::Array(regimes));
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_transition(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph_a = parse_graph_named(obj, "graph_a")?;
        let graph_b = parse_graph_named(obj, "graph_b")?;
        let axis = get_req_str(obj, "axis")?;
        let (lo, hi) = resolve_bounds(
            &graph_a,
            axis,
            get_opt_rat(obj, "min")?,
            get_opt_rat(obj, "max")?,
        )?;
        let shared = parse_state(obj)?;
        let mut state_a = shared.clone();
        let mut state_b = shared;
        let extra_a = parse_state_field(obj, "a_circumstances", "a_params")?;
        let extra_b = parse_state_field(obj, "b_circumstances", "b_params")?;
        for (k, v) in extra_a.circumstances {
            state_a.missing_circumstances.remove(&k);
            state_a.circumstances.insert(k, v);
        }
        for k in extra_a.missing_circumstances {
            state_a.circumstances.remove(&k);
            state_a.missing_circumstances.insert(k);
        }
        for (k, v) in extra_a.params {
            state_a.params.insert(k, v);
        }
        for (k, v) in extra_b.circumstances {
            state_b.missing_circumstances.remove(&k);
            state_b.circumstances.insert(k, v);
        }
        for k in extra_b.missing_circumstances {
            state_b.circumstances.remove(&k);
            state_b.missing_circumstances.insert(k);
        }
        for (k, v) in extra_b.params {
            state_b.params.insert(k, v);
        }
        let outputs = parse_string_list(obj, "outputs")?;
        let tr = transition_1d(
            &graph_a, &graph_b, axis, lo, hi, &state_a, &state_b, &outputs,
        )
        .map_err(|e| e.to_string())?;

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_a_id".to_string(), JsonValue::Str(tr.graph_a_id));
        out.insert("graph_b_id".to_string(), JsonValue::Str(tr.graph_b_id));
        out.insert(
            "segments_count".to_string(),
            JsonValue::Int(tr.segments.len() as i128),
        );
        out.insert(
            "sym_flip_fractions".to_string(),
            JsonValue::Object(
                tr.sym_flip_fractions
                    .iter()
                    .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                    .collect(),
            ),
        );
        out.insert(
            "max_numeric_divergences".to_string(),
            JsonValue::Object(
                tr.max_numeric_divergences
                    .iter()
                    .map(|(k, d)| {
                        let mut dm = BTreeMap::new();
                        dm.insert("at".to_string(), JsonValue::Str(d.at.to_exact_string()));
                        dm.insert(
                            "delta".to_string(),
                            JsonValue::Str(d.delta.to_exact_string()),
                        );
                        dm.insert(
                            "abs_delta".to_string(),
                            JsonValue::Str(d.abs_delta.to_exact_string()),
                        );
                        (k.clone(), JsonValue::Object(dm))
                    })
                    .collect(),
            ),
        );
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_batch(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph_a = parse_graph_field(obj)?;
        let graph_b = parse_opt_graph_named(obj, "compare_graph")?;
        let records = parse_records_batch(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let rep = batch_eval(&graph_a, graph_b.as_ref(), &records, &outputs)
            .map_err(|e| e.to_string())?;

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_a_id".to_string(), JsonValue::Str(rep.graph_a_id));
        out.insert(
            "graph_b_id".to_string(),
            match rep.graph_b_id {
                Some(s) => JsonValue::Str(s),
                None => JsonValue::Null,
            },
        );
        out.insert(
            "total_records".to_string(),
            JsonValue::Int(rep.total_records as i128),
        );
        out.insert(
            "defaulted_records".to_string(),
            JsonValue::Int(rep.defaulted_records as i128),
        );
        out.insert(
            "drifted_records".to_string(),
            JsonValue::Int(rep.drifted_records as i128),
        );
        out.insert(
            "transition_matrix".to_string(),
            JsonValue::Object(
                rep.transition_matrix
                    .iter()
                    .map(|(k, tm)| {
                        (
                            k.clone(),
                            JsonValue::Object(
                                tm.iter()
                                    .map(|(tr_k, cnt)| (tr_k.clone(), JsonValue::Int(*cnt as i128)))
                                    .collect(),
                            ),
                        )
                    })
                    .collect(),
            ),
        );
        out.insert(
            "items".to_string(),
            JsonValue::Array(
                rep.items
                    .iter()
                    .map(|it| {
                        let mut im = BTreeMap::new();
                        im.insert("id".to_string(), JsonValue::Str(it.id.clone()));
                        im.insert("defaulted".to_string(), set_json(&it.defaulted));
                        im.insert("drifted".to_string(), JsonValue::Bool(it.drifted));
                        im.insert(
                            "outputs".to_string(),
                            JsonValue::Object(
                                it.outputs
                                    .iter()
                                    .map(|(k, v)| (k.clone(), outcome_scalar_json(v)))
                                    .collect(),
                            ),
                        );
                        JsonValue::Object(im)
                    })
                    .collect(),
            ),
        );
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_explain(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph = parse_graph_field(obj)?;
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let raw_targets = parse_string_list(obj, "targets")?;
        let mut targets = Vec::with_capacity(raw_targets.len());
        for t in &raw_targets {
            targets.push(Constraint::parse_for_graph(t, &graph).map_err(|e| e.to_string())?);
        }
        let step = get_opt_rat(obj, "step")?;
        let rep =
            explain_point(&graph, &state, &outputs, &targets, step).map_err(|e| e.to_string())?;

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id));
        out.insert("defaulted".to_string(), set_json(&rep.defaulted));
        out.insert(
            "stability".to_string(),
            JsonValue::Str(rep.stability.as_str().to_string()),
        );
        out.insert("headline".to_string(), JsonValue::Str(rep.headline));
        out.insert(
            "decision_lines".to_string(),
            JsonValue::Array(rep.decision_lines.into_iter().map(JsonValue::Str).collect()),
        );
        out.insert(
            "stability_summary".to_string(),
            JsonValue::Str(rep.stability_summary),
        );
        out.insert(
            "closest_tipping_point".to_string(),
            match rep.closest_tipping_point {
                Some(s) => JsonValue::Str(s),
                None => JsonValue::Null,
            },
        );
        out.insert(
            "recommendation".to_string(),
            match rep.recommendation {
                Some(rec) => {
                    let mut rm = BTreeMap::new();
                    rm.insert("axis".to_string(), JsonValue::Str(rec.axis));
                    rm.insert(
                        "exact_target".to_string(),
                        JsonValue::Str(rec.exact_target.to_exact_string()),
                    );
                    rm.insert(
                        "exact_delta".to_string(),
                        JsonValue::Str(rec.exact_delta.to_exact_string()),
                    );
                    rm.insert(
                        "actionable_target".to_string(),
                        opt_rat_json(rec.actionable_target),
                    );
                    rm.insert("summary".to_string(), JsonValue::Str(rec.summary));
                    JsonValue::Object(rm)
                }
                None => JsonValue::Null,
            },
        );
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_calibrate(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph_a = parse_graph_field(obj)?;
        let graph_b = parse_opt_graph_named(obj, "compare_graph")?;
        let records = parse_records_labeled(obj)?;
        let output = get_req_str(obj, "output")?;
        let positive = match obj.get("positive") {
            Some(JsonValue::Str(s)) => Some(s.as_str()),
            None | Some(JsonValue::Null) => None,
            _ => return Err("'positive' must be a string".to_string()),
        };
        let rep = calibrate_corpus(&graph_a, graph_b.as_ref(), &records, output, positive)
            .map_err(|e| e.to_string())?;

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("output".to_string(), JsonValue::Str(rep.output));
        out.insert("primary".to_string(), single_cal_json(&rep.primary));
        if let Some(cmp) = &rep.comparison {
            let mut cm = BTreeMap::new();
            cm.insert("graph_b".to_string(), single_cal_json(&cmp.graph_b));
            cm.insert(
                "fixed_ids".to_string(),
                JsonValue::Array(
                    cmp.fixed_ids
                        .iter()
                        .map(|s| JsonValue::Str(s.clone()))
                        .collect(),
                ),
            );
            cm.insert(
                "regressed_ids".to_string(),
                JsonValue::Array(
                    cmp.regressed_ids
                        .iter()
                        .map(|s| JsonValue::Str(s.clone()))
                        .collect(),
                ),
            );
            cm.insert(
                "accuracy_delta".to_string(),
                opt_rat_json(cmp.accuracy_delta),
            );
            out.insert("comparison".to_string(), JsonValue::Object(cm));
        }
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_tune(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph = parse_graph_field(obj)?;
        let axis = get_req_str(obj, "axis")?;
        let (lo, hi) = resolve_bounds(
            &graph,
            axis,
            get_opt_rat(obj, "min")?,
            get_opt_rat(obj, "max")?,
        )?;
        let records = parse_records_labeled(obj)?;
        let output = get_req_str(obj, "output")?;
        let positive = get_req_str(obj, "positive")?;
        let objective = match obj.get("objective") {
            Some(JsonValue::Str(s)) => TuneObjective::parse(s).map_err(|e| e.to_string())?,
            None | Some(JsonValue::Null) => TuneObjective::F1,
            _ => return Err("'objective' must be a string".to_string()),
        };
        let fp_cost = get_opt_rat(obj, "fp_cost")?.unwrap_or(Rational::ONE);
        let fn_cost = get_opt_rat(obj, "fn_cost")?.unwrap_or(Rational::ONE);
        let constraints = TuneConstraints {
            max_fpr: get_opt_rat(obj, "max_fpr")?,
            min_precision: get_opt_rat(obj, "min_precision")?,
            min_recall: get_opt_rat(obj, "min_recall")?,
            min_margin: get_opt_rat(obj, "min_margin")?,
        };
        let held_out_records =
            parse_records_labeled_keys(obj, "held_out_jsonl", "held_out_records")?;
        let folds = parse_opt_folds(obj)?;
        let rep = tune_1d(
            &graph,
            axis,
            lo,
            hi,
            &records,
            output,
            positive,
            objective,
            fp_cost,
            fn_cost,
            &constraints,
        )
        .map_err(|e| e.to_string())?;

        let held_out_val = match held_out_records.as_deref() {
            Some(ho_recs) => Some(match &rep.best {
                Some(b) => eval_summary_json(
                    &evaluate_held_out_1d(
                        &graph, axis, b.witness, ho_recs, output, positive, fp_cost, fn_cost,
                    )
                    .map_err(|e| e.to_string())?,
                ),
                None => JsonValue::Null,
            }),
            None => None,
        };
        let kfold_val = match folds {
            Some(k) => Some(kfold_1d_json(
                &kfold_tune_1d(
                    &graph,
                    axis,
                    lo,
                    hi,
                    &records,
                    output,
                    positive,
                    objective,
                    fp_cost,
                    fn_cost,
                    &constraints,
                    k,
                )
                .map_err(|e| e.to_string())?,
            )),
            None => None,
        };

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id));
        out.insert("axis".to_string(), JsonValue::Str(rep.axis));
        out.insert(
            "evaluated_records".to_string(),
            JsonValue::Int(rep.evaluated_records as i128),
        );
        out.insert(
            "best".to_string(),
            match &rep.best {
                Some(b) => tune_interval_json(b),
                None => JsonValue::Null,
            },
        );
        out.insert(
            "pareto_frontier".to_string(),
            JsonValue::Array(rep.pareto_frontier.iter().map(tune_interval_json).collect()),
        );
        out.insert(
            "intervals".to_string(),
            JsonValue::Array(rep.intervals.iter().map(tune_interval_json).collect()),
        );
        if let Some(ho) = held_out_val {
            out.insert("held_out".to_string(), ho);
        }
        if let Some(kf) = kfold_val {
            out.insert("kfold".to_string(), kf);
        }
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

fn point2d_json(p: Point2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("x".to_string(), JsonValue::Str(p.x.to_exact_string()));
    m.insert("y".to_string(), JsonValue::Str(p.y.to_exact_string()));
    JsonValue::Object(m)
}

fn tune_cell_2d_json(c: &TuneCell2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("index".to_string(), JsonValue::Int(c.index as i128));
    m.insert(
        "vertices".to_string(),
        JsonValue::Array(
            c.polygon
                .vertices
                .iter()
                .copied()
                .map(point2d_json)
                .collect(),
        ),
    );
    m.insert("area".to_string(), JsonValue::Str(c.area.to_exact_string()));
    m.insert(
        "area_fraction".to_string(),
        JsonValue::Str(c.area_fraction.to_exact_string()),
    );
    m.insert("witness".to_string(), point2d_json(c.witness));
    m.insert("tp".to_string(), JsonValue::Int(c.tp as i128));
    m.insert("fp".to_string(), JsonValue::Int(c.fp as i128));
    m.insert("tn".to_string(), JsonValue::Int(c.tn as i128));
    m.insert("fn".to_string(), JsonValue::Int(c.fn_count as i128));
    m.insert(
        "unresolved".to_string(),
        JsonValue::Int(c.unresolved as i128),
    );
    m.insert(
        "outside_scope".to_string(),
        JsonValue::Int(c.outside_scope as i128),
    );
    m.insert("precision".to_string(), opt_rat_json(c.precision));
    m.insert("recall".to_string(), opt_rat_json(c.recall));
    m.insert("fpr".to_string(), opt_rat_json(c.fpr));
    m.insert("fnr".to_string(), opt_rat_json(c.fnr));
    m.insert("accuracy".to_string(), opt_rat_json(c.accuracy));
    m.insert("f1".to_string(), opt_rat_json(c.f1));
    m.insert(
        "weighted_cost".to_string(),
        JsonValue::Str(c.weighted_cost.to_exact_string()),
    );
    m.insert("feasible".to_string(), JsonValue::Bool(c.feasible));
    JsonValue::Object(m)
}

/// Converts a caller-supplied `max_cells` to `usize`, rejecting negative,
/// non-representable, or above-ceiling values.
fn checked_max_cells(n: i128, ceiling: usize) -> Result<usize, String> {
    let v = usize::try_from(n)
        .map_err(|_| "'max_cells' must be a non-negative integer within range".to_string())?;
    if v > ceiling {
        return Err(format!("'max_cells' exceeds ceiling of {}", ceiling));
    }
    Ok(v)
}

/// Reads an optional `max_cells`: `default` when absent, otherwise at most `ceiling`.
pub(crate) fn parse_opt_max_cells(
    obj: &BTreeMap<String, JsonValue>,
    default: usize,
    ceiling: usize,
) -> Result<usize, String> {
    match obj.get("max_cells") {
        None | Some(JsonValue::Null) => Ok(default),
        Some(JsonValue::Int(n)) => checked_max_cells(*n, ceiling),
        _ => Err("'max_cells' must be a non-negative integer".to_string()),
    }
}

pub fn dispatch_tune2d(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph = parse_graph_field(obj)?;
        let axis_x = get_req_str(obj, "axis_x")?;
        let axis_y = get_req_str(obj, "axis_y")?;
        let (x_lo, x_hi) = resolve_bounds(
            &graph,
            axis_x,
            get_opt_rat(obj, "min_x")?,
            get_opt_rat(obj, "max_x")?,
        )?;
        let (y_lo, y_hi) = resolve_bounds(
            &graph,
            axis_y,
            get_opt_rat(obj, "min_y")?,
            get_opt_rat(obj, "max_y")?,
        )?;
        let max_cells = parse_opt_max_cells(
            obj,
            DEFAULT_MAX_TUNE_CELLS_2D,
            graphula_core::MAX_TUNE_CELLS_CEILING,
        )?;
        let records = parse_records_labeled(obj)?;
        let output = get_req_str(obj, "output")?;
        let positive = get_req_str(obj, "positive")?;
        let objective = match obj.get("objective") {
            Some(JsonValue::Str(s)) => TuneObjective::parse(s).map_err(|e| e.to_string())?,
            None | Some(JsonValue::Null) => TuneObjective::F1,
            _ => return Err("'objective' must be a string".to_string()),
        };
        let fp_cost = get_opt_rat(obj, "fp_cost")?.unwrap_or(Rational::ONE);
        let fn_cost = get_opt_rat(obj, "fn_cost")?.unwrap_or(Rational::ONE);
        let constraints = TuneConstraints {
            max_fpr: get_opt_rat(obj, "max_fpr")?,
            min_precision: get_opt_rat(obj, "min_precision")?,
            min_recall: get_opt_rat(obj, "min_recall")?,
            min_margin: get_opt_rat(obj, "min_margin")?,
        };
        let held_out_records =
            parse_records_labeled_keys(obj, "held_out_jsonl", "held_out_records")?;
        let folds = parse_opt_folds(obj)?;

        let rep = tune_2d(
            &graph,
            axis_x,
            x_lo,
            x_hi,
            axis_y,
            y_lo,
            y_hi,
            &records,
            output,
            positive,
            objective,
            fp_cost,
            fn_cost,
            &constraints,
            max_cells,
        )
        .map_err(|e| e.to_string())?;

        let held_out_val = match held_out_records.as_deref() {
            Some(ho_recs) => Some(match &rep.best_region {
                Some(reg) => eval_summary_json(
                    &evaluate_held_out_2d(
                        &graph,
                        axis_x,
                        axis_y,
                        reg.witness,
                        ho_recs,
                        output,
                        positive,
                        fp_cost,
                        fn_cost,
                    )
                    .map_err(|e| e.to_string())?,
                ),
                None => JsonValue::Null,
            }),
            None => None,
        };
        let kfold_val = match folds {
            Some(k) => Some(kfold_2d_json(
                &kfold_tune_2d(
                    &graph,
                    axis_x,
                    x_lo,
                    x_hi,
                    axis_y,
                    y_lo,
                    y_hi,
                    &records,
                    output,
                    positive,
                    objective,
                    fp_cost,
                    fn_cost,
                    &constraints,
                    max_cells,
                    k,
                )
                .map_err(|e| e.to_string())?,
            )),
            None => None,
        };

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
        out.insert("axis_x".to_string(), JsonValue::Str(rep.axis_x.clone()));
        out.insert(
            "x_lo".to_string(),
            JsonValue::Str(rep.x_lo.to_exact_string()),
        );
        out.insert(
            "x_hi".to_string(),
            JsonValue::Str(rep.x_hi.to_exact_string()),
        );
        out.insert("axis_y".to_string(), JsonValue::Str(rep.axis_y.clone()));
        out.insert(
            "y_lo".to_string(),
            JsonValue::Str(rep.y_lo.to_exact_string()),
        );
        out.insert(
            "y_hi".to_string(),
            JsonValue::Str(rep.y_hi.to_exact_string()),
        );
        out.insert(
            "total_area".to_string(),
            JsonValue::Str(rep.total_area.to_exact_string()),
        );
        out.insert(
            "evaluated_records".to_string(),
            JsonValue::Int(rep.evaluated_records as i128),
        );
        out.insert(
            "separating_lines_count".to_string(),
            JsonValue::Int(rep.separating_lines_count as i128),
        );
        out.insert(
            "cells_count".to_string(),
            JsonValue::Int(rep.cells_count as i128),
        );
        out.insert(
            "cells_listed".to_string(),
            JsonValue::Bool(rep.cells_listed),
        );
        let mut counters = BTreeMap::new();
        for (name, count) in rep.counters.entries() {
            counters.insert(name.to_string(), JsonValue::Int(count as i128));
        }
        out.insert("counters".to_string(), JsonValue::Object(counters));
        for (key, value) in graphula_core::tune_regions_2d_json(&rep, &tune_cell_2d_json) {
            out.insert(key, value);
        }
        out.insert(
            "optimal_area_fraction".to_string(),
            JsonValue::Str(rep.optimal_area_fraction.to_exact_string()),
        );
        out.insert(
            "optimal_cells_count".to_string(),
            JsonValue::Int(rep.optimal_cells_count as i128),
        );
        out.insert(
            "best".to_string(),
            match &rep.best {
                Some(b) => tune_cell_2d_json(b),
                None => JsonValue::Null,
            },
        );
        out.insert(
            "pareto_frontier".to_string(),
            JsonValue::Array(rep.pareto_frontier.iter().map(tune_cell_2d_json).collect()),
        );
        out.insert(
            "cells".to_string(),
            JsonValue::Array(rep.cells.iter().map(tune_cell_2d_json).collect()),
        );
        if let Some(ho) = held_out_val {
            out.insert("held_out".to_string(), ho);
        }
        if let Some(kf) = kfold_val {
            out.insert("kfold".to_string(), kf);
        }
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_export_html(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let mode = get_req_str(obj, "mode")?;
        let graph = parse_graph_field(obj)?;
        let html = match mode {
            "atlas1d" => {
                let axis = get_req_str(obj, "axis")?;
                let (lo, hi) = resolve_bounds(
                    &graph,
                    axis,
                    get_opt_rat(obj, "min")?,
                    get_opt_rat(obj, "max")?,
                )?;
                let state = parse_state(obj)?;
                let outputs = parse_string_list(obj, "outputs")?;
                let atlas = discretize_1d(&graph, axis, lo, hi, &state, &outputs)
                    .map_err(|e| e.to_string())?;
                let opt = if let (Some(JsonValue::Str(obj_node)), Some(JsonValue::Str(dir_s))) =
                    (obj.get("objective"), obj.get("direction"))
                {
                    let dir = match dir_s.as_str() {
                        "maximize" => OptDirection::Maximize,
                        "minimize" => OptDirection::Minimize,
                        other => return Err(format!("invalid direction '{}'", other)),
                    };
                    let mut cvec = Vec::new();
                    for cs in parse_string_list(obj, "constraints")? {
                        cvec.push(
                            Constraint::parse_for_graph(&cs, &graph).map_err(|e| e.to_string())?,
                        );
                    }
                    Some(
                        optimize_1d(&graph, axis, lo, hi, &state, obj_node, dir, &cvec, &outputs)
                            .map_err(|e| e.to_string())?,
                    )
                } else {
                    None
                };
                render_atlas_1d_html(&atlas, opt.as_ref())
            }
            "atlas2d" => {
                let axis_x = get_req_str(obj, "axis_x")?;
                let axis_y = get_req_str(obj, "axis_y")?;
                let (x_lo, x_hi) = resolve_bounds(
                    &graph,
                    axis_x,
                    get_opt_rat(obj, "min_x")?,
                    get_opt_rat(obj, "max_x")?,
                )?;
                let (y_lo, y_hi) = resolve_bounds(
                    &graph,
                    axis_y,
                    get_opt_rat(obj, "min_y")?,
                    get_opt_rat(obj, "max_y")?,
                )?;
                let max_cells = parse_opt_max_cells(
                    obj,
                    DEFAULT_MAX_CELLS_2D,
                    graphula_core::MAX_CELLS_CEILING,
                )?;
                let state = parse_state(obj)?;
                let outputs = parse_string_list(obj, "outputs")?;
                let atlas = discretize_2d(
                    &graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, &state, &outputs, max_cells,
                )
                .map_err(|e| e.to_string())?;
                let opt = if let (Some(JsonValue::Str(obj_node)), Some(JsonValue::Str(dir_s))) =
                    (obj.get("objective"), obj.get("direction"))
                {
                    let dir = match dir_s.as_str() {
                        "maximize" => OptDirection::Maximize,
                        "minimize" => OptDirection::Minimize,
                        other => return Err(format!("invalid direction '{}'", other)),
                    };
                    let mut cvec = Vec::new();
                    for cs in parse_string_list(obj, "constraints")? {
                        cvec.push(
                            Constraint::parse_for_graph(&cs, &graph).map_err(|e| e.to_string())?,
                        );
                    }
                    Some(
                        optimize_2d(
                            &graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, &state, obj_node, dir,
                            &cvec, &outputs, max_cells,
                        )
                        .map_err(|e| e.to_string())?,
                    )
                } else {
                    None
                };
                let flip = if let (Some(ax), Some(ay)) = (
                    get_opt_rat(obj, "flip_at_x")?,
                    get_opt_rat(obj, "flip_at_y")?,
                ) {
                    let mut tvec = Vec::new();
                    for ts in parse_string_list(obj, "targets")? {
                        tvec.push(
                            Constraint::parse_for_graph(&ts, &graph).map_err(|e| e.to_string())?,
                        );
                    }
                    let wx = get_opt_rat(obj, "weight_x")?.unwrap_or(Rational::ONE);
                    let wy = get_opt_rat(obj, "weight_y")?.unwrap_or(Rational::ONE);
                    let step = get_opt_rat(obj, "step")?;
                    Some(
                        flip_2d(
                            &graph,
                            axis_x,
                            x_lo,
                            x_hi,
                            axis_y,
                            y_lo,
                            y_hi,
                            Point2D { x: ax, y: ay },
                            wx,
                            wy,
                            &state,
                            &tvec,
                            &outputs,
                            max_cells,
                            step,
                        )
                        .map_err(|e| e.to_string())?,
                    )
                } else {
                    None
                };
                render_atlas_2d_html(&atlas, opt.as_ref(), flip.as_ref())
            }
            "tune" => {
                let axis = get_req_str(obj, "axis")?;
                let (lo, hi) = resolve_bounds(
                    &graph,
                    axis,
                    get_opt_rat(obj, "min")?,
                    get_opt_rat(obj, "max")?,
                )?;
                let records = parse_records_labeled(obj)?;
                let output = get_req_str(obj, "output")?;
                let positive = get_req_str(obj, "positive")?;
                let objective = match obj.get("objective") {
                    Some(JsonValue::Str(s)) => {
                        TuneObjective::parse(s).map_err(|e| e.to_string())?
                    }
                    None | Some(JsonValue::Null) => TuneObjective::F1,
                    _ => return Err("'objective' must be a string".to_string()),
                };
                let fp_cost = get_opt_rat(obj, "fp_cost")?.unwrap_or(Rational::ONE);
                let fn_cost = get_opt_rat(obj, "fn_cost")?.unwrap_or(Rational::ONE);
                let constraints = TuneConstraints {
                    max_fpr: get_opt_rat(obj, "max_fpr")?,
                    min_precision: get_opt_rat(obj, "min_precision")?,
                    min_recall: get_opt_rat(obj, "min_recall")?,
                    min_margin: get_opt_rat(obj, "min_margin")?,
                };
                let rep = tune_1d(
                    &graph,
                    axis,
                    lo,
                    hi,
                    &records,
                    output,
                    positive,
                    objective,
                    fp_cost,
                    fn_cost,
                    &constraints,
                )
                .map_err(|e| e.to_string())?;
                render_tune_html(&rep)
            }
            "tune2d" => {
                let axis_x = get_req_str(obj, "axis_x")?;
                let axis_y = get_req_str(obj, "axis_y")?;
                let (x_lo, x_hi) = resolve_bounds(
                    &graph,
                    axis_x,
                    get_opt_rat(obj, "min_x")?,
                    get_opt_rat(obj, "max_x")?,
                )?;
                let (y_lo, y_hi) = resolve_bounds(
                    &graph,
                    axis_y,
                    get_opt_rat(obj, "min_y")?,
                    get_opt_rat(obj, "max_y")?,
                )?;
                let max_cells = parse_opt_max_cells(
                    obj,
                    DEFAULT_MAX_TUNE_CELLS_2D,
                    graphula_core::MAX_TUNE_CELLS_CEILING,
                )?;
                let records = parse_records_labeled(obj)?;
                let output = get_req_str(obj, "output")?;
                let positive = get_req_str(obj, "positive")?;
                let objective = match obj.get("objective") {
                    Some(JsonValue::Str(s)) => {
                        TuneObjective::parse(s).map_err(|e| e.to_string())?
                    }
                    None | Some(JsonValue::Null) => TuneObjective::F1,
                    _ => return Err("'objective' must be a string".to_string()),
                };
                let fp_cost = get_opt_rat(obj, "fp_cost")?.unwrap_or(Rational::ONE);
                let fn_cost = get_opt_rat(obj, "fn_cost")?.unwrap_or(Rational::ONE);
                let constraints = TuneConstraints {
                    max_fpr: get_opt_rat(obj, "max_fpr")?,
                    min_precision: get_opt_rat(obj, "min_precision")?,
                    min_recall: get_opt_rat(obj, "min_recall")?,
                    min_margin: get_opt_rat(obj, "min_margin")?,
                };
                let rep = tune_2d(
                    &graph,
                    axis_x,
                    x_lo,
                    x_hi,
                    axis_y,
                    y_lo,
                    y_hi,
                    &records,
                    output,
                    positive,
                    objective,
                    fp_cost,
                    fn_cost,
                    &constraints,
                    max_cells,
                )
                .map_err(|e| e.to_string())?;
                render_tune_2d_html(&rep)
            }
            other => {
                return Err(format!(
                    "unknown export_html mode '{}' (expected atlas1d, atlas2d, tune, or tune2d)",
                    other
                ))
            }
        };
        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("html".to_string(), JsonValue::Str(html));
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}
