mod m4;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

use graphula_core::{
    discretize_1d, discretize_set_axis, flip_2d, optimize_1d, optimize_2d, rank_axes,
    set_atlas_json, set_axis_sensitivity_json, CellFormula, Constraint, OptDirection, Point2D,
    ScalarValue, StateInput, DEFAULT_MAX_CELLS_2D, DEFAULT_MAX_SET_BITS,
};
use graphula_ir::{parse_json, FormulaGraph, JsonValue, Outcome, Rational};

pub use m4::{
    dispatch_atlas2d, dispatch_batch, dispatch_calibrate, dispatch_descent, dispatch_explain,
    dispatch_export_html, dispatch_local_cell, dispatch_omissions, dispatch_transition,
    dispatch_tune, dispatch_tune2d, dispatch_tune_line,
};

const VERSION_CSTR: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();

pub(crate) fn err_json(msg: &str) -> String {
    let mut m = BTreeMap::new();
    m.insert("ok".to_string(), JsonValue::Bool(false));
    m.insert("error".to_string(), JsonValue::Str(msg.to_string()));
    JsonValue::Object(m).to_compact_string()
}

pub(crate) fn outcome_scalar_json(o: &Outcome<ScalarValue>) -> JsonValue {
    let mut obj = BTreeMap::new();
    match o {
        Outcome::Determined(ScalarValue::Num(r)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("num".to_string()));
            obj.insert("value".to_string(), JsonValue::Str(r.to_exact_string()));
        }
        Outcome::Determined(ScalarValue::Sym(s)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("sym".to_string()));
            obj.insert("sym".to_string(), JsonValue::Str(s.clone()));
        }
        Outcome::Determined(ScalarValue::Set(set)) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("type".to_string(), JsonValue::Str("set".to_string()));
            obj.insert(
                "tags".to_string(),
                JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect()),
            );
        }
        Outcome::Unresolved(m) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("unresolved".to_string()),
            );
            obj.insert("missing".to_string(), JsonValue::Str(m.clone()));
        }
        Outcome::OutsideScope(b) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("outsideScope".to_string()),
            );
            obj.insert("boundary".to_string(), JsonValue::Str(b.clone()));
        }
    }
    JsonValue::Object(obj)
}

pub(crate) fn get_opt_bool(obj: &BTreeMap<String, JsonValue>, key: &str) -> Result<bool, String> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(false),
        Some(JsonValue::Bool(b)) => Ok(*b),
        _ => Err(format!("'{}' must be a boolean", key)),
    }
}

pub(crate) fn set_json(set: &std::collections::BTreeSet<String>) -> JsonValue {
    JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect())
}

pub(crate) fn parse_state_values(obj: &BTreeMap<String, JsonValue>) -> Result<StateInput, String> {
    let mut state = StateInput::default();
    match obj.get("circumstances") {
        None | Some(JsonValue::Null) => {}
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
                                    return Err(format!(
                                        "set circumstance '{}'[{}] must be a string",
                                        k, idx
                                    ))
                                }
                            }
                        }
                        state.set_circumstances.insert(k.clone(), set);
                    }
                    _ => {
                        return Err(format!(
                            "circumstance '{}' must be a string, string array, or null",
                            k
                        ))
                    }
                }
            }
        }
        Some(_) => return Err("'circumstances' must be a JSON object".to_string()),
    }
    if let Some(JsonValue::Object(pm)) = obj.get("params") {
        for (k, v) in pm {
            match v {
                JsonValue::Null => {
                    state.params.insert(k.clone(), None);
                }
                JsonValue::Str(s) => {
                    let r = Rational::parse_exact(s).map_err(|e| e.to_string())?;
                    state.params.insert(k.clone(), Some(r));
                }
                JsonValue::Int(n) => {
                    state.params.insert(k.clone(), Some(Rational::from_int(*n)));
                }
                JsonValue::Float(raw) => {
                    return Err(format!(
                        "floating-point param '{}' = {} is forbidden; pass exact string",
                        k, raw
                    ))
                }
                _ => return Err(format!("invalid param value for '{}'", k)),
            }
        }
    }
    Ok(state)
}

pub(crate) fn parse_state(obj: &BTreeMap<String, JsonValue>) -> Result<StateInput, String> {
    let mut state = parse_state_values(obj)?;
    state.strict_missing = get_opt_bool(obj, "strict_missing")?;
    Ok(state)
}

pub(crate) fn parse_string_list(
    obj: &BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<Vec<String>, String> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(Vec::new()),
        Some(JsonValue::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for v in arr {
                match v {
                    JsonValue::Str(s) => out.push(s.clone()),
                    _ => return Err(format!("'{}' entries must be strings", key)),
                }
            }
            Ok(out)
        }
        _ => Err(format!("'{}' must be an array of strings", key)),
    }
}

pub(crate) fn get_req_str<'a>(
    obj: &'a BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<&'a str, String> {
    match obj.get(key) {
        Some(JsonValue::Str(s)) => Ok(s.as_str()),
        _ => Err(format!("missing required string field '{}'", key)),
    }
}

pub(crate) fn get_opt_rat(
    obj: &BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<Option<Rational>, String> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::Str(s)) => Ok(Some(Rational::parse_exact(s).map_err(|e| e.to_string())?)),
        Some(JsonValue::Int(n)) => Ok(Some(Rational::from_int(*n))),
        Some(JsonValue::Float(raw)) => Err(format!(
            "floating-point literal '{}' is forbidden for '{}'",
            raw, key
        )),
        _ => Err(format!("invalid exact rational field '{}'", key)),
    }
}

pub(crate) fn parse_graph_named(
    obj: &BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<FormulaGraph, String> {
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

pub(crate) fn parse_graph_field(obj: &BTreeMap<String, JsonValue>) -> Result<FormulaGraph, String> {
    parse_graph_named(obj, "graph")
}

pub(crate) fn resolve_bounds(
    graph: &FormulaGraph,
    axis: &str,
    min_opt: Option<Rational>,
    max_opt: Option<Rational>,
) -> Result<(Rational, Rational), String> {
    let pdef = graph
        .param_def(axis)
        .ok_or_else(|| format!("unknown sweep axis '{}'", axis))?;
    let lo = min_opt
        .or(pdef.min)
        .ok_or_else(|| format!("missing min bound for axis '{}'", axis))?;
    let hi = max_opt
        .or(pdef.max)
        .ok_or_else(|| format!("missing max bound for axis '{}'", axis))?;
    Ok((lo, hi))
}

pub fn dispatch_validate(graph_json: &str) -> String {
    match FormulaGraph::from_json_str(graph_json) {
        Ok(g) => {
            let mut m = BTreeMap::new();
            m.insert("ok".to_string(), JsonValue::Bool(true));
            m.insert("id".to_string(), JsonValue::Str(g.id));
            m.insert("nodes".to_string(), JsonValue::Int(g.nodes.len() as i128));
            JsonValue::Object(m).to_compact_string()
        }
        Err(e) => err_json(&e.to_string()),
    }
}

pub fn dispatch_eval(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph = parse_graph_field(obj)?;
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let fired_only = match obj.get("fired_only") {
            None | Some(JsonValue::Null) => false,
            Some(JsonValue::Bool(b)) => *b,
            _ => return Err("'fired_only' must be a boolean".to_string()),
        };
        let ev = graphula_core::eval_point_fired_only(&graph, &state, None, &outputs, fired_only)
            .map_err(|e| e.to_string())?;
        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(ev.graph_id));
        out.insert("defaulted".to_string(), set_json(&ev.defaulted));
        out.insert("active_branches".to_string(), set_json(&ev.active_branches));
        out.insert("citations".to_string(), set_json(&ev.citations));
        out.insert(
            "outputs".to_string(),
            JsonValue::Object(
                ev.outputs
                    .iter()
                    .map(|(k, v)| (k.clone(), outcome_scalar_json(v)))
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

pub fn dispatch_atlas(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph = parse_graph_field(obj)?;
        let axis = get_req_str(obj, "axis")?;
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        if graph.circumstance_def(axis).is_some_and(|c| c.is_set()) {
            if get_opt_rat(obj, "min")?.is_some() || get_opt_rat(obj, "max")?.is_some() {
                return Err(format!(
                    "'min'/'max' do not apply to discrete set-circumstance axis '{}'",
                    axis
                ));
            }
            let atlas = discretize_set_axis(&graph, axis, &state, &outputs, DEFAULT_MAX_SET_BITS)
                .map_err(|e| e.to_string())?;
            let JsonValue::Object(mut out) = set_atlas_json(&atlas) else {
                unreachable!("set_atlas_json returns JsonValue::Object");
            };
            out.insert("ok".to_string(), JsonValue::Bool(true));
            return Ok(JsonValue::Object(out));
        }
        let (lo, hi) = resolve_bounds(
            &graph,
            axis,
            get_opt_rat(obj, "min")?,
            get_opt_rat(obj, "max")?,
        )?;
        let atlas =
            discretize_1d(&graph, axis, lo, hi, &state, &outputs).map_err(|e| e.to_string())?;

        let regimes = atlas
            .regimes
            .iter()
            .map(|r| {
                let mut rm = BTreeMap::new();
                rm.insert("index".to_string(), JsonValue::Int(r.index as i128));
                rm.insert(
                    "interval".to_string(),
                    JsonValue::Str(r.interval.to_notation()),
                );
                let mut outs = BTreeMap::new();
                for (oid, ro) in &r.outputs {
                    let formula_str = match &ro.formula {
                        Outcome::Determined(CellFormula::Num(a)) => a.to_formula_string(axis),
                        Outcome::Determined(f) => f.to_formula_string(axis),
                        other => other.to_string(),
                    };
                    outs.insert(oid.clone(), JsonValue::Str(formula_str));
                }
                rm.insert("formulas".to_string(), JsonValue::Object(outs));
                JsonValue::Object(rm)
            })
            .collect();

        let boundaries = atlas
            .boundaries
            .iter()
            .map(|b| {
                let mut bm = BTreeMap::new();
                bm.insert("at".to_string(), JsonValue::Str(b.at.to_exact_string()));
                bm.insert(
                    "kind".to_string(),
                    JsonValue::Str(b.kind.as_str().to_string()),
                );
                JsonValue::Object(bm)
            })
            .collect();

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(atlas.graph_id));
        out.insert("axis".to_string(), JsonValue::Str(atlas.axis));
        out.insert("defaulted".to_string(), set_json(&atlas.defaulted));
        out.insert("regimes".to_string(), JsonValue::Array(regimes));
        out.insert("boundaries".to_string(), JsonValue::Array(boundaries));
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_optimize(req_json: &str) -> String {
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
        let objective = get_req_str(obj, "objective")?;
        let dir = match get_req_str(obj, "direction")? {
            "maximize" | "max" => OptDirection::Maximize,
            "minimize" | "min" => OptDirection::Minimize,
            other => {
                return Err(format!(
                    "unknown direction '{}' (expected 'maximize' or 'minimize')",
                    other
                ))
            }
        };
        let raw_constraints = parse_string_list(obj, "constraints")?;
        let mut constraints = Vec::with_capacity(raw_constraints.len());
        for rc in &raw_constraints {
            constraints.push(Constraint::parse_for_graph(rc, &graph).map_err(|e| e.to_string())?);
        }
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let rep = optimize_1d(
            &graph,
            axis,
            lo,
            hi,
            &state,
            objective,
            dir,
            &constraints,
            &outputs,
        )
        .map_err(|e| e.to_string())?;

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert(
            "feasible_regimes".to_string(),
            JsonValue::Int(rep.feasible_regimes as i128),
        );
        out.insert(
            "best".to_string(),
            match rep.best {
                None => JsonValue::Null,
                Some(b) => {
                    let mut bm = BTreeMap::new();
                    bm.insert(
                        "regime_index".to_string(),
                        JsonValue::Int(b.regime_index as i128),
                    );
                    bm.insert(
                        "optimal_at".to_string(),
                        JsonValue::Str(b.optimal_at.to_exact_string()),
                    );
                    bm.insert(
                        "objective_value".to_string(),
                        JsonValue::Str(b.objective_value.to_exact_string()),
                    );
                    bm.insert("attained".to_string(), JsonValue::Bool(b.attained));
                    bm.insert(
                        "outputs".to_string(),
                        JsonValue::Object(
                            b.outputs_at_optimum
                                .iter()
                                .map(|(k, v)| (k.clone(), outcome_scalar_json(v)))
                                .collect(),
                        ),
                    );
                    JsonValue::Object(bm)
                }
            },
        );
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_optimize2d(req_json: &str) -> String {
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
        let objective = get_req_str(obj, "objective")?;
        let dir = match get_req_str(obj, "direction")? {
            "maximize" | "max" => OptDirection::Maximize,
            "minimize" | "min" => OptDirection::Minimize,
            other => {
                return Err(format!(
                    "unknown direction '{}' (expected 'maximize' or 'minimize')",
                    other
                ))
            }
        };
        let raw_constraints = parse_string_list(obj, "constraints")?;
        let mut constraints = Vec::with_capacity(raw_constraints.len());
        for rc in &raw_constraints {
            constraints.push(Constraint::parse_for_graph(rc, &graph).map_err(|e| e.to_string())?);
        }
        let max_cells =
            m4::parse_opt_max_cells(obj, DEFAULT_MAX_CELLS_2D, graphula_core::MAX_CELLS_CEILING)?;
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let rep = optimize_2d(
            &graph,
            axis_x,
            x_lo,
            x_hi,
            axis_y,
            y_lo,
            y_hi,
            &state,
            objective,
            dir,
            &constraints,
            &outputs,
            max_cells,
        )
        .map_err(|e| e.to_string())?;

        let encode_regime_opt = |b: &graphula_core::RegimeOpt2D| -> JsonValue {
            let mut bm = BTreeMap::new();
            bm.insert(
                "regime_index".to_string(),
                JsonValue::Int(b.regime_index as i128),
            );
            bm.insert(
                "optimal_x".to_string(),
                JsonValue::Str(b.optimal_at.x.to_exact_string()),
            );
            bm.insert(
                "optimal_y".to_string(),
                JsonValue::Str(b.optimal_at.y.to_exact_string()),
            );
            bm.insert(
                "objective_value".to_string(),
                JsonValue::Str(b.objective_value.to_exact_string()),
            );
            bm.insert("attained".to_string(), JsonValue::Bool(b.attained));
            bm.insert(
                "formula".to_string(),
                JsonValue::Str(b.formula.to_formula_string(&rep.axis_x, &rep.axis_y)),
            );
            bm.insert(
                "outputs".to_string(),
                JsonValue::Object(
                    b.outputs_at_optimum
                        .iter()
                        .map(|(k, v)| (k.clone(), outcome_scalar_json(v)))
                        .collect(),
                ),
            );
            bm.insert("active_branches".to_string(), set_json(&b.active_branches));
            bm.insert("citations".to_string(), set_json(&b.citations));
            JsonValue::Object(bm)
        };

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
        out.insert("axis_x".to_string(), JsonValue::Str(rep.axis_x.clone()));
        out.insert("axis_y".to_string(), JsonValue::Str(rep.axis_y.clone()));
        out.insert(
            "objective".to_string(),
            JsonValue::Str(rep.objective.clone()),
        );
        out.insert(
            "direction".to_string(),
            JsonValue::Str(rep.direction.as_str().to_string()),
        );
        out.insert(
            "total_regimes".to_string(),
            JsonValue::Int(rep.total_regimes as i128),
        );
        out.insert(
            "feasible_regimes".to_string(),
            JsonValue::Int(rep.feasible_regimes as i128),
        );
        out.insert(
            "infeasible_regimes".to_string(),
            JsonValue::Int(rep.infeasible_regimes as i128),
        );
        out.insert(
            "best".to_string(),
            match &rep.best {
                None => JsonValue::Null,
                Some(b) => encode_regime_opt(b),
            },
        );
        out.insert(
            "per_regime".to_string(),
            JsonValue::Array(rep.per_regime.iter().map(encode_regime_opt).collect()),
        );
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_flip2d(req_json: &str) -> String {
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
        let at_x = get_opt_rat(obj, "at_x")?
            .ok_or_else(|| "missing required rational 'at_x'".to_string())?;
        let at_y = get_opt_rat(obj, "at_y")?
            .ok_or_else(|| "missing required rational 'at_y'".to_string())?;
        let weight_x = get_opt_rat(obj, "weight_x")?.unwrap_or(Rational::ONE);
        let weight_y = get_opt_rat(obj, "weight_y")?.unwrap_or(Rational::ONE);
        let step = get_opt_rat(obj, "step")?;
        let raw_targets = parse_string_list(obj, "targets")?;
        let mut targets = Vec::with_capacity(raw_targets.len());
        for rt in &raw_targets {
            targets.push(Constraint::parse_for_graph(rt, &graph).map_err(|e| e.to_string())?);
        }
        let max_cells =
            m4::parse_opt_max_cells(obj, DEFAULT_MAX_CELLS_2D, graphula_core::MAX_CELLS_CEILING)?;
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let rep = flip_2d(
            &graph,
            axis_x,
            x_lo,
            x_hi,
            axis_y,
            y_lo,
            y_hi,
            Point2D { x: at_x, y: at_y },
            weight_x,
            weight_y,
            &state,
            &targets,
            &outputs,
            max_cells,
            step,
        )
        .map_err(|e| e.to_string())?;

        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert(
            "already_satisfied".to_string(),
            JsonValue::Bool(rep.already_satisfied),
        );
        out.insert(
            "best".to_string(),
            match rep.best {
                None => JsonValue::Null,
                Some(b) => {
                    let mut bm = BTreeMap::new();
                    bm.insert(
                        "delta_x".to_string(),
                        JsonValue::Str(b.delta_x.to_exact_string()),
                    );
                    bm.insert(
                        "delta_y".to_string(),
                        JsonValue::Str(b.delta_y.to_exact_string()),
                    );
                    bm.insert(
                        "weighted_l1_distance".to_string(),
                        JsonValue::Str(b.weighted_l1_distance.to_exact_string()),
                    );
                    bm.insert(
                        "target_x".to_string(),
                        JsonValue::Str(b.target_at.x.to_exact_string()),
                    );
                    bm.insert(
                        "target_y".to_string(),
                        JsonValue::Str(b.target_at.y.to_exact_string()),
                    );
                    bm.insert("attained".to_string(), JsonValue::Bool(b.attained));
                    if let Some(act) = b.actionable {
                        let mut am = BTreeMap::new();
                        am.insert(
                            "step".to_string(),
                            JsonValue::Str(act.step.to_exact_string()),
                        );
                        am.insert(
                            "target_x".to_string(),
                            JsonValue::Str(act.target_at.x.to_exact_string()),
                        );
                        am.insert(
                            "target_y".to_string(),
                            JsonValue::Str(act.target_at.y.to_exact_string()),
                        );
                        am.insert(
                            "delta_x".to_string(),
                            JsonValue::Str(act.delta_x.to_exact_string()),
                        );
                        am.insert(
                            "delta_y".to_string(),
                            JsonValue::Str(act.delta_y.to_exact_string()),
                        );
                        bm.insert("actionable".to_string(), JsonValue::Object(am));
                    }
                    JsonValue::Object(bm)
                }
            },
        );
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

pub fn dispatch_rank_axes(req_json: &str) -> String {
    let run = || -> Result<JsonValue, String> {
        let root = parse_json(req_json).map_err(|e| e.to_string())?;
        let obj = match &root {
            JsonValue::Object(m) => m,
            _ => return Err("request must be a JSON object".to_string()),
        };
        let graph = parse_graph_field(obj)?;
        let state = parse_state(obj)?;
        let outputs = parse_string_list(obj, "outputs")?;
        let rep = rank_axes(&graph, &state, &outputs).map_err(|e| e.to_string())?;
        let axes = rep
            .axes
            .iter()
            .map(|a| {
                let mut m = BTreeMap::new();
                m.insert("axis".to_string(), JsonValue::Str(a.axis.clone()));
                m.insert(
                    "regimes_count".to_string(),
                    JsonValue::Int(a.regimes_count as i128),
                );
                m.insert(
                    "pruned_zero_influence".to_string(),
                    JsonValue::Bool(a.pruned_zero_influence),
                );
                m.insert(
                    "nearest_label_flip_margin".to_string(),
                    match &a.nearest_label_flip {
                        Some(j) => JsonValue::Str(j.normalized_margin.to_exact_string()),
                        None => JsonValue::Null,
                    },
                );
                m.insert(
                    "nearest_label_flip_delta".to_string(),
                    match &a.nearest_label_flip {
                        Some(j) => JsonValue::Str(j.signed_delta.to_exact_string()),
                        None => JsonValue::Null,
                    },
                );
                JsonValue::Object(m)
            })
            .collect();
        let mut out = BTreeMap::new();
        out.insert("ok".to_string(), JsonValue::Bool(true));
        out.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id));
        out.insert("axes".to_string(), JsonValue::Array(axes));
        out.insert(
            "set_axes".to_string(),
            JsonValue::Array(rep.set_axes.iter().map(set_axis_sensitivity_json).collect()),
        );
        Ok(JsonValue::Object(out))
    };
    match run() {
        Ok(v) => v.to_compact_string(),
        Err(e) => err_json(&e),
    }
}

// --- C ABI Exports ---

fn to_c_string_ptr(s: String) -> *mut c_char {
    let clean = s.replace('\0', "");
    match CString::new(clean) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Runs `f`, converting any panic into the standard JSON error envelope so
/// that unwinding never crosses the `extern "C"` boundary.
fn guard_json<F: FnOnce() -> String>(f: F) -> String {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(s) => s,
        Err(_) => err_json("internal error: panic caught at FFI boundary"),
    }
}

unsafe fn from_c_str<'a>(ptr: *const c_char) -> Result<&'a str, String> {
    if ptr.is_null() {
        return Err("null C string pointer".to_string());
    }
    CStr::from_ptr(ptr)
        .to_str()
        .map_err(|e| format!("invalid UTF-8 input: {}", e))
}

unsafe fn c_json_call(ptr: *const c_char, dispatch: fn(&str) -> String) -> *mut c_char {
    let res = guard_json(|| match from_c_str(ptr) {
        Ok(s) => dispatch(s),
        Err(e) => err_json(&e),
    });
    to_c_string_ptr(res)
}

#[no_mangle]
pub extern "C" fn graphula_version() -> *const c_char {
    // Static constant pointer; cannot panic.
    VERSION_CSTR.as_ptr() as *const c_char
}

/// Validates a `graphula/v1` JSON document and returns a newly allocated JSON response string.
///
/// # Safety
/// `graph_json` must be either null or a valid, NUL-terminated C string that remains readable
/// for the duration of this call. Non-null return values must be freed with
/// [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_validate_json(graph_json: *const c_char) -> *mut c_char {
    c_json_call(graph_json, dispatch_validate)
}

/// Evaluates a formula graph at a single point.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_eval_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_eval)
}

/// Computes an exact 1D regime atlas.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_atlas_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_atlas)
}

/// Computes an exact 1D constrained per-regime optimum.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_optimize_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_optimize)
}

/// Computes an exact 2D constrained polyhedral vertex optimum.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_optimize2d_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_optimize2d)
}

/// Computes an exact 2D weighted-L1 minimal-perturbation counterfactual flip.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_flip2d_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_flip2d)
}

/// Ranks every bounded numeric axis by normalized proximity to label flips and boundaries.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_rank_axes_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_rank_axes)
}

/// Computes an exact 2D convex-polygon regime atlas.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_atlas2d_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_atlas2d)
}

/// Computes an exact 1D policy or period transition diff between two graphs.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_transition_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_transition)
}

/// Evaluates a batch of records (and optional comparison graph) deterministically.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_batch_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_batch)
}

/// Audits omitted, missing, and default-valued inputs across a batch of records.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_omissions_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_omissions)
}

/// Generates a plain-English decision card with stability classification and tipping points.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_explain_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_explain)
}

/// Calibrates a graph against labeled records with branch blame and error-margin forensics.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_calibrate_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_calibrate)
}

/// Tunes one bounded numeric parameter continuously over a labeled corpus.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_tune_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_tune)
}

/// Tunes two bounded numeric parameters jointly over a labeled corpus via exact 2D polygons.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_tune2d_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_tune2d)
}

/// Tunes along an exact rational direction `p(t) = origin + t * direction` over a labeled corpus.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_tune_line_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_tune_line)
}

/// Runs deterministic multi-start descent built from exact directional line searches.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_descent_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_descent)
}

/// Extracts an exact multi-D local half-space cell, inscribed L-infinity solid core, and
/// optional 1-hop wall crossing (`step_wall`) around a concrete evaluation point.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_local_cell_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_local_cell)
}

/// Renders a zero-CDN interactive HTML+SVG chart.
///
/// # Safety
/// `request_json` must be either null or a valid, NUL-terminated C string readable for the
/// duration of this call. Non-null return values must be freed with [`graphula_free_string`].
#[no_mangle]
pub unsafe extern "C" fn graphula_export_html_json(request_json: *const c_char) -> *mut c_char {
    c_json_call(request_json, dispatch_export_html)
}

/// Frees a UTF-8 JSON string previously returned by a `graphula_*_json` function.
///
/// # Safety
/// `ptr` must be either null or a pointer previously returned by one of the `graphula_*_json`
/// entrypoints that has not already been freed.
#[no_mangle]
pub unsafe extern "C" fn graphula_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drop(CString::from_raw(ptr));
        }));
    }
}

// --- Zero-Dependency WebAssembly Linear-Memory Exports ---

#[cfg(any(target_arch = "wasm32", test))]
mod wasm_mem {
    /// Allocates an exact-length zero-initialized byte buffer owned by `Box<[u8]>`.
    /// Returns null if `len > isize::MAX as usize`.
    /// The caller must release non-null pointers via `free_boxed(ptr, len)` with the same `len`.
    pub(crate) fn alloc_boxed(len: usize) -> *mut u8 {
        if len > isize::MAX as usize {
            return std::ptr::null_mut();
        }
        let boxed: Box<[u8]> = vec![0u8; len].into_boxed_slice();
        Box::into_raw(boxed) as *mut u8
    }

    /// Packs a UTF-8 `String` into an exact-length `Box<[u8]>` so the deallocation layout
    /// always matches `len`, regardless of the original `String` capacity.
    pub(crate) fn pack_string(s: String) -> (*mut u8, usize) {
        let boxed: Box<[u8]> = s.into_bytes().into_boxed_slice();
        let len = boxed.len();
        let ptr = Box::into_raw(boxed) as *mut u8;
        (ptr, len)
    }

    /// Reads a UTF-8 string slice from caller-provided linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes and must not be mutated for the lifetime `'a`.
    pub(crate) unsafe fn read_utf8<'a>(ptr: *const u8, len: usize) -> Result<&'a str, String> {
        if ptr.is_null() {
            return Err("null input pointer".to_string());
        }
        if len > isize::MAX as usize {
            return Err("input length exceeds isize::MAX".to_string());
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        std::str::from_utf8(slice).map_err(|e| format!("invalid UTF-8: {}", e))
    }

    /// Frees a buffer previously allocated by `alloc_boxed(len)` or `pack_string`.
    /// Null pointers and lengths exceeding `isize::MAX` are ignored.
    ///
    /// # Safety
    /// Non-null `ptr` with `len <= isize::MAX as usize` must have been returned by
    /// `alloc_boxed(len)` or `pack_string` with the exact same `len`, and must not be freed twice.
    pub(crate) unsafe fn free_boxed(ptr: *mut u8, len: usize) {
        if !ptr.is_null() && len <= isize::MAX as usize {
            let raw = std::ptr::slice_from_raw_parts_mut(ptr, len);
            drop(Box::from_raw(raw));
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_abi {
    use super::*;

    fn pack_result(s: String) -> u64 {
        let (ptr, len) = wasm_mem::pack_string(s);
        let ptr = ptr as usize as u32;
        let len = len as u32;
        ((ptr as u64) << 32) | (len as u64)
    }

    unsafe fn wasm_json_call(ptr: *const u8, len: usize, dispatch: fn(&str) -> String) -> u64 {
        let out = match wasm_mem::read_utf8(ptr, len) {
            Ok(s) => dispatch(s),
            Err(e) => err_json(&e),
        };
        pack_result(out)
    }

    #[no_mangle]
    pub extern "C" fn graphula_wasm_alloc(len: usize) -> *mut u8 {
        wasm_mem::alloc_boxed(len)
    }

    /// Frees a linear-memory buffer previously returned by `graphula_wasm_alloc` or a
    /// `graphula_wasm_*` entrypoint.
    ///
    /// # Safety
    /// Non-null `ptr` must match the exact `len` with which it was allocated and must not be
    /// freed more than once.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_free(ptr: *mut u8, len: usize) {
        wasm_mem::free_boxed(ptr, len);
    }

    /// Validates a UTF-8 `graphula/v1` JSON document in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_validate(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_validate)
    }

    /// Evaluates a formula graph from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_eval(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_eval)
    }

    /// Computes a 1D regime atlas from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_atlas(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_atlas)
    }

    /// Computes a 1D constrained optimum from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_optimize(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_optimize)
    }

    /// Computes a 2D constrained polyhedral optimum from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_optimize2d(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_optimize2d)
    }

    /// Computes a 2D weighted-L1 flip from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_flip2d(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_flip2d)
    }

    /// Ranks bounded numeric axes from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_rank_axes(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_rank_axes)
    }

    /// Computes a 2D regime atlas from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_atlas2d(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_atlas2d)
    }

    /// Computes a 1D transition diff from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_transition(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_transition)
    }

    /// Evaluates a JSONL/array batch from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_batch(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_batch)
    }

    /// Audits omitted and default-valued inputs from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_omissions(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_omissions)
    }

    /// Explains a single decision from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_explain(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_explain)
    }

    /// Calibrates a graph from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_calibrate(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_calibrate)
    }

    /// Runs exact 1D tuning from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_tune(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_tune)
    }

    /// Runs exact 2D tuning from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_tune2d(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_tune2d)
    }

    /// Runs exact 1D directional line search from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_tune_line(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_tune_line)
    }

    /// Runs deterministic multi-start directional descent from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_descent(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_descent)
    }

    /// Extracts an exact multi-D local half-space cell (or 1-hop wall crossing) from a UTF-8 JSON
    /// request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_local_cell(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_local_cell)
    }

    /// Exports an interactive HTML+SVG chart from a UTF-8 JSON request in linear memory.
    ///
    /// # Safety
    /// If `ptr` is non-null and `len <= isize::MAX as usize`, `ptr` must be valid for reads of
    /// `len` initialized bytes.
    #[no_mangle]
    pub unsafe extern "C" fn graphula_wasm_export_html(ptr: *const u8, len: usize) -> u64 {
        wasm_json_call(ptr, len, dispatch_export_html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_dispatch_validates_optimizes_and_flips() {
        let tax = include_str!("../../../fixtures/us-tax-2024.json");
        let v = parse_json(&dispatch_validate(tax)).unwrap();
        assert_eq!(
            match &v {
                JsonValue::Object(m) => m.get("ok"),
                _ => None,
            },
            Some(&JsonValue::Bool(true))
        );

        let opt_req = format!(
            r#"{{"graph":{},"axis":"pretax_401k","min":"0","max":"23000","objective":"total_tax","direction":"minimize","constraints":["net_cash>=32600"],"circumstances":{{"filing_status":"single","qualifying_children":"0"}},"params":{{"salary":"42000"}},"outputs":["savers_credit_cliff"]}}"#,
            tax
        );
        let opt_res = dispatch_optimize(&opt_req);
        assert!(
            opt_res.contains("\"optimal_at\":\"83275/22\""),
            "got: {}",
            opt_res
        );

        let web = include_str!("../../../fixtures/web-categorization.json");
        let ex_req = format!(
            r#"{{"graph":{},"params":{{"lexical_entropy":"60","domain_age_days":"10","brand_similarity":"60","script_obfuscation":"35","reputation_score":"20"}},"outputs":["action"],"targets":["action==allow"],"step":"1"}}"#,
            web
        );
        let ex_res = dispatch_explain(&ex_req);
        assert!(
            ex_res.contains("\"ok\":true") && ex_res.contains("\"stability\":\"borderline\""),
            "got: {}",
            ex_res
        );

        let html_req = format!(
            r#"{{"mode":"atlas1d","graph":{},"axis":"brand_similarity","min":"0","max":"100","outputs":["risk_score","action"]}}"#,
            web
        );
        let html_res = dispatch_export_html(&html_req);
        assert!(
            html_res.contains("\"ok\":true") && html_res.contains("<svg"),
            "got: {}",
            html_res
        );

        let brand = include_str!("../../../fixtures/brand-impersonation.json");
        let brand_jsonl = include_str!("../../../fixtures/brand-impersonation-labeled.jsonl");
        let jsonl_str = JsonValue::Str(brand_jsonl.to_string()).to_compact_string();
        let t2_req = format!(
            r#"{{"graph":{},"axis_x":"impersonation_threshold","axis_y":"visual_weight","output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            brand, jsonl_str
        );
        let t2_res = dispatch_tune2d(&t2_req);
        assert!(
            t2_res.contains("\"ok\":true")
                && t2_res.contains("\"f1\":\"1\"")
                && t2_res.contains("\"total_area\":\"7500\""),
            "got: {}",
            t2_res
        );

        let t2_html_req = format!(
            r#"{{"mode":"tune2d","graph":{},"axis_x":"impersonation_threshold","axis_y":"visual_weight","output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            brand, jsonl_str
        );
        let t2_html_res = dispatch_export_html(&t2_html_req);
        assert!(
            t2_html_res.contains("\"ok\":true")
                && t2_html_res.contains("<polygon")
                && !t2_html_res.contains("https://"),
            "got: {}",
            t2_html_res
        );
    }

    #[test]
    fn ffi_reports_defaulted_and_supports_strict_missing_and_null_circumstances() {
        let graph = r#"{
            "schema": "graphula/v1",
            "id": "absent-vs-default",
            "title": "Absent fact with default",
            "params": [{ "name": "x", "min": "0", "max": "10", "default": "0" }],
            "circumstances": [{ "name": "mode", "values": ["none", "active"], "default": "none" }],
            "nodes": [
                {
                    "id": "y",
                    "expr": {
                        "op": "when",
                        "cond": { "op": "circumstance_eq", "name": "mode", "value": "active" },
                        "then": { "op": "const", "value": "100" },
                        "else": {
                            "op": "add",
                            "lhs": { "op": "param", "name": "x" },
                            "rhs": { "op": "const", "value": "1" }
                        }
                    }
                }
            ]
        }"#;

        // Omitted inputs report defaulted: ["mode", "x"]
        let ev_default = dispatch_eval(&format!(r#"{{"graph":{},"outputs":["y"]}}"#, graph));
        assert!(
            ev_default.contains("\"ok\":true")
                && ev_default.contains("\"defaulted\":[\"mode\",\"x\"]")
                && ev_default.contains("\"value\":\"1\""),
            "got: {}",
            ev_default
        );

        // strict_missing treats omitted inputs as unresolved and clears defaulted
        let ev_strict = dispatch_eval(&format!(
            r#"{{"graph":{},"outputs":["y"],"strict_missing":true}}"#,
            graph
        ));
        assert!(
            ev_strict.contains("\"ok\":true")
                && ev_strict.contains("\"defaulted\":[]")
                && ev_strict.contains("\"status\":\"unresolved\"")
                && ev_strict.contains("\"missing\":\"mode\""),
            "got: {}",
            ev_strict
        );

        // Explicit null circumstance evaluates unresolved without strict_missing
        let ev_null_c = dispatch_eval(&format!(
            r#"{{"graph":{},"circumstances":{{"mode":null}},"params":{{"x":"3"}},"outputs":["y"]}}"#,
            graph
        ));
        assert!(
            ev_null_c.contains("\"ok\":true")
                && ev_null_c.contains("\"defaulted\":[]")
                && ev_null_c.contains("\"missing\":\"mode\""),
            "got: {}",
            ev_null_c
        );

        // Batch exposes per-item defaulted + defaulted_records and obeys top-level strict_missing
        let batch_def = dispatch_batch(&format!(
            r#"{{"graph":{},"records":[{{"id":"r1","params":{{}}}},{{"id":"r2","circumstances":{{"mode":"none"}},"params":{{"x":"0"}}}}],"outputs":["y"]}}"#,
            graph
        ));
        assert!(
            batch_def.contains("\"defaulted_records\":1")
                && batch_def.contains("\"defaulted\":[\"mode\",\"x\"]"),
            "got: {}",
            batch_def
        );
        let batch_strict = dispatch_batch(&format!(
            r#"{{"graph":{},"strict_missing":true,"records":[{{"id":"r1","params":{{}}}}],"outputs":["y"]}}"#,
            graph
        ));
        assert!(
            batch_strict.contains("\"defaulted_records\":0")
                && batch_strict.contains("\"missing\":\"mode\""),
            "got: {}",
            batch_strict
        );

        // Non-boolean strict_missing fails closed
        let bad = dispatch_eval(&format!(
            r#"{{"graph":{},"strict_missing":"yes","outputs":["y"]}}"#,
            graph
        ));
        assert!(bad.contains("\"ok\":false"), "got: {}", bad);

        // Atlas, Atlas2D, Explain, and Transition expose defaulted / honor strict_missing & overrides.
        let atlas_def = dispatch_atlas(&format!(
            r#"{{"graph":{},"axis":"x","outputs":["y"]}}"#,
            graph
        ));
        assert!(
            atlas_def.contains("\"ok\":true") && atlas_def.contains("\"defaulted\":[\"mode\"]"),
            "got: {}",
            atlas_def
        );
        let atlas_strict = dispatch_atlas(&format!(
            r#"{{"graph":{},"axis":"x","strict_missing":true,"outputs":["y"]}}"#,
            graph
        ));
        assert!(
            atlas_strict.contains("\"ok\":true")
                && atlas_strict.contains("\"defaulted\":[]")
                && atlas_strict.contains("unresolved(mode)"),
            "got: {}",
            atlas_strict
        );

        let graph_2d = r#"{
            "schema": "graphula/v1",
            "id": "atlas2d-default",
            "title": "Atlas2D default test",
            "params": [
                { "name": "x", "min": "0", "max": "10", "default": "0" },
                { "name": "y", "min": "0", "max": "10", "default": "0" }
            ],
            "circumstances": [{ "name": "mode", "values": ["none", "active"], "default": "none" }],
            "nodes": [
                {
                    "id": "out",
                    "expr": {
                        "op": "when",
                        "cond": { "op": "circumstance_eq", "name": "mode", "value": "active" },
                        "then": { "op": "param", "name": "x" },
                        "else": { "op": "param", "name": "y" }
                    }
                }
            ]
        }"#;
        let a2d_def = dispatch_atlas2d(&format!(
            r#"{{"graph":{},"axis_x":"x","axis_y":"y","outputs":["out"]}}"#,
            graph_2d
        ));
        assert!(
            a2d_def.contains("\"ok\":true") && a2d_def.contains("\"defaulted\":[\"mode\"]"),
            "got: {}",
            a2d_def
        );
        let a2d_strict = dispatch_atlas2d(&format!(
            r#"{{"graph":{},"axis_x":"x","axis_y":"y","strict_missing":true,"outputs":["out"]}}"#,
            graph_2d
        ));
        assert!(
            a2d_strict.contains("\"ok\":true")
                && a2d_strict.contains("\"defaulted\":[]")
                && a2d_strict.contains("unresolved(mode)"),
            "got: {}",
            a2d_strict
        );

        let exp_def = dispatch_explain(&format!(r#"{{"graph":{},"outputs":["y"]}}"#, graph));
        assert!(
            exp_def.contains("\"ok\":true") && exp_def.contains("\"defaulted\":[\"mode\",\"x\"]"),
            "got: {}",
            exp_def
        );

        let tr_res = dispatch_transition(&format!(
            r#"{{"graph_a":{},"graph_b":{},"axis":"x","circumstances":{{"mode":"active"}},"a_circumstances":{{"mode":null}},"outputs":["y"]}}"#,
            graph, graph
        ));
        assert!(tr_res.contains("\"ok\":true"), "got: {}", tr_res);

        // records vs jsonl invariance: unknown per-record keys fail identically in both shapes,
        // and clean records agree identically in both shapes.
        let sym_graph = r#"{
            "schema": "graphula/v1",
            "id": "records-vs-jsonl",
            "title": "Records vs JSONL parity",
            "params": [{ "name": "x", "min": "0", "max": "10", "default": "5" }],
            "circumstances": [],
            "nodes": [
                {
                    "id": "v",
                    "expr": {
                        "op": "when",
                        "cond": { "op": "cmp", "cmp": ">=", "lhs": { "op": "param", "name": "x" }, "rhs": { "op": "const", "value": "3" } },
                        "then": { "op": "sym", "value": "pos" },
                        "else": { "op": "sym", "value": "neg" }
                    }
                }
            ]
        }"#;
        let row_with_strict =
            r#"{"id":"r1","strict_missing":true,"params":{},"expected":{"v":"pos"}}"#;
        let jsonl_str = JsonValue::Str(row_with_strict.to_string()).to_compact_string();
        let cal_records = dispatch_calibrate(&format!(
            r#"{{"graph":{},"output":"v","positive":"pos","records":[{}]}}"#,
            sym_graph, row_with_strict
        ));
        let cal_jsonl = dispatch_calibrate(&format!(
            r#"{{"graph":{},"output":"v","positive":"pos","jsonl":{}}}"#,
            sym_graph, jsonl_str
        ));
        assert_eq!(cal_records, cal_jsonl);
        assert!(
            cal_records.contains("\"ok\":false")
                && cal_records.contains("unknown key 'strict_missing'"),
            "got: {}",
            cal_records
        );

        let batch_records_bad = dispatch_batch(&format!(
            r#"{{"graph":{},"records":[{}],"outputs":["v"]}}"#,
            sym_graph, row_with_strict
        ));
        let batch_jsonl_bad = dispatch_batch(&format!(
            r#"{{"graph":{},"jsonl":{},"outputs":["v"]}}"#,
            sym_graph, jsonl_str
        ));
        assert_eq!(batch_records_bad, batch_jsonl_bad);
        assert!(
            batch_records_bad.contains("\"ok\":false")
                && batch_records_bad.contains("unknown key 'strict_missing'"),
            "got: {}",
            batch_records_bad
        );

        let row_clean = r#"{"id":"r1","params":{},"expected":{"v":"pos"}}"#;
        let clean_jsonl_str = JsonValue::Str(row_clean.to_string()).to_compact_string();
        let cal_clean_records = dispatch_calibrate(&format!(
            r#"{{"graph":{},"output":"v","positive":"pos","records":[{}]}}"#,
            sym_graph, row_clean
        ));
        let cal_clean_jsonl = dispatch_calibrate(&format!(
            r#"{{"graph":{},"output":"v","positive":"pos","jsonl":{}}}"#,
            sym_graph, clean_jsonl_str
        ));
        assert_eq!(cal_clean_records, cal_clean_jsonl);
        assert!(
            cal_clean_records.contains("\"tp\":1"),
            "got: {}",
            cal_clean_records
        );

        let cal_top_strict = dispatch_calibrate(&format!(
            r#"{{"graph":{},"output":"v","positive":"pos","strict_missing":true,"records":[{}]}}"#,
            sym_graph, row_clean
        ));
        assert!(
            cal_top_strict.contains("\"unresolved_records\":1"),
            "got: {}",
            cal_top_strict
        );

        let batch_records = dispatch_batch(&format!(
            r#"{{"graph":{},"records":[{}],"outputs":["v"]}}"#,
            sym_graph, row_clean
        ));
        let batch_jsonl = dispatch_batch(&format!(
            r#"{{"graph":{},"jsonl":{},"outputs":["v"]}}"#,
            sym_graph, clean_jsonl_str
        ));
        assert_eq!(batch_records, batch_jsonl);
        assert!(
            batch_records.contains("\"ok\":true"),
            "got: {}",
            batch_records
        );
    }

    mod layout_check {
        use std::alloc::{GlobalAlloc, Layout, System};
        use std::cell::{Cell, UnsafeCell};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        const CAP: usize = 1024;
        const EMPTY: u8 = 0;
        const OCCUPIED: u8 = 1;
        const DELETED: u8 = 2;

        #[derive(Copy, Clone)]
        struct Slot {
            state: u8,
            ptr: usize,
            size: usize,
            align: usize,
        }

        const BLANK: Slot = Slot {
            state: EMPTY,
            ptr: 0,
            size: 0,
            align: 0,
        };

        struct Table {
            slots: UnsafeCell<[Slot; CAP]>,
        }

        unsafe impl Sync for Table {}

        static TABLE: Table = Table {
            slots: UnsafeCell::new([BLANK; CAP]),
        };
        static LOCK: AtomicBool = AtomicBool::new(false);
        static ACTIVE: AtomicUsize = AtomicUsize::new(0);
        static MISMATCHES: AtomicUsize = AtomicUsize::new(0);

        thread_local! {
            static TRACK_THREAD: Cell<bool> = const { Cell::new(false) };
        }

        fn tracking_this_thread() -> bool {
            TRACK_THREAD.try_with(Cell::get).unwrap_or(false)
        }

        struct SpinGuard;

        impl SpinGuard {
            fn acquire() -> Self {
                while LOCK
                    .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
                    .is_err()
                {
                    std::hint::spin_loop();
                }
                SpinGuard
            }
        }

        impl Drop for SpinGuard {
            fn drop(&mut self) {
                LOCK.store(false, Ordering::Release);
            }
        }

        #[inline]
        fn hash_ptr(ptr: usize) -> usize {
            #[cfg(target_pointer_width = "64")]
            const MUL: usize = 0x9e37_79b9_7f4a_7c15;
            #[cfg(target_pointer_width = "32")]
            const MUL: usize = 0x9e37_79b9;
            (ptr.wrapping_mul(MUL)) >> (usize::BITS - 10)
        }

        unsafe fn table_insert(ptr: usize, layout: Layout) {
            let _g = SpinGuard::acquire();
            if ACTIVE.load(Ordering::Relaxed) >= (CAP * 3) / 4 {
                return;
            }
            let slots = &mut *TABLE.slots.get();
            let mut idx = hash_ptr(ptr);
            let mut first_deleted: Option<usize> = None;
            for _ in 0..CAP {
                let s = &mut slots[idx];
                match s.state {
                    EMPTY => {
                        let target = first_deleted.unwrap_or(idx);
                        slots[target] = Slot {
                            state: OCCUPIED,
                            ptr,
                            size: layout.size(),
                            align: layout.align(),
                        };
                        ACTIVE.fetch_add(1, Ordering::Relaxed);
                        return;
                    }
                    DELETED => {
                        if first_deleted.is_none() {
                            first_deleted = Some(idx);
                        }
                    }
                    OCCUPIED if s.ptr == ptr => {
                        s.size = layout.size();
                        s.align = layout.align();
                        return;
                    }
                    _ => {}
                }
                idx = (idx + 1) & (CAP - 1);
            }
        }

        unsafe fn table_remove_and_check(ptr: usize, layout: Layout) -> bool {
            let _g = SpinGuard::acquire();
            let slots = &mut *TABLE.slots.get();
            let mut idx = hash_ptr(ptr);
            for _ in 0..CAP {
                let s = &mut slots[idx];
                match s.state {
                    EMPTY => return false,
                    OCCUPIED if s.ptr == ptr => {
                        if s.size != layout.size() || s.align != layout.align() {
                            MISMATCHES.fetch_add(1, Ordering::SeqCst);
                        }
                        s.state = DELETED;
                        s.ptr = 0;
                        ACTIVE.fetch_sub(1, Ordering::Relaxed);
                        return true;
                    }
                    _ => {}
                }
                idx = (idx + 1) & (CAP - 1);
            }
            false
        }

        pub(super) fn recorded_layout(ptr: *const u8) -> Option<(usize, usize)> {
            let addr = ptr as usize;
            let _g = SpinGuard::acquire();
            let slots = unsafe { &*TABLE.slots.get() };
            let mut idx = hash_ptr(addr);
            for _ in 0..CAP {
                let s = &slots[idx];
                match s.state {
                    EMPTY => return None,
                    OCCUPIED if s.ptr == addr => return Some((s.size, s.align)),
                    _ => {}
                }
                idx = (idx + 1) & (CAP - 1);
            }
            None
        }

        pub(super) fn mismatches() -> usize {
            MISMATCHES.load(Ordering::SeqCst)
        }

        pub(super) struct RecordGuard;

        impl RecordGuard {
            pub(super) fn start() -> Self {
                TRACK_THREAD.with(|c| c.set(true));
                RecordGuard
            }
        }

        impl Drop for RecordGuard {
            fn drop(&mut self) {
                TRACK_THREAD.with(|c| c.set(false));
            }
        }

        pub(super) struct CheckingAlloc;

        unsafe impl GlobalAlloc for CheckingAlloc {
            unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
                let ptr = System.alloc(layout);
                if !ptr.is_null() && tracking_this_thread() {
                    table_insert(ptr as usize, layout);
                }
                ptr
            }

            unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
                let ptr = System.alloc_zeroed(layout);
                if !ptr.is_null() && tracking_this_thread() {
                    table_insert(ptr as usize, layout);
                }
                ptr
            }

            unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
                if !ptr.is_null() && ACTIVE.load(Ordering::Acquire) > 0 {
                    table_remove_and_check(ptr as usize, layout);
                }
                System.dealloc(ptr, layout);
            }

            unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
                let was_tracked = if !ptr.is_null() && ACTIVE.load(Ordering::Acquire) > 0 {
                    table_remove_and_check(ptr as usize, layout)
                } else {
                    false
                };
                let new_ptr = System.realloc(ptr, layout, new_size);
                if !new_ptr.is_null() && (was_tracked || tracking_this_thread()) {
                    if let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) {
                        table_insert(new_ptr as usize, new_layout);
                    }
                }
                new_ptr
            }
        }
    }

    #[global_allocator]
    static TEST_ALLOC: layout_check::CheckingAlloc = layout_check::CheckingAlloc;

    #[test]
    fn wasm_boxed_buffer_round_trip_and_null_guards() {
        let _record = layout_check::RecordGuard::start();
        let mismatches_before = layout_check::mismatches();

        unsafe {
            // Null pointer frees are no-ops and null/oversized inputs fail closed with distinct errors.
            let oversized = (isize::MAX as usize) + 1;
            assert!(wasm_mem::alloc_boxed(oversized).is_null());
            wasm_mem::free_boxed(std::ptr::null_mut(), 0);
            wasm_mem::free_boxed(std::ptr::null_mut(), 16);
            assert!(wasm_mem::read_utf8(std::ptr::null(), 0)
                .unwrap_err()
                .contains("null input pointer"));
            assert!(wasm_mem::read_utf8(std::ptr::null(), 4)
                .unwrap_err()
                .contains("null input pointer"));

            // Zero-length allocation performs no heap allocation and returns a non-null aligned
            // pointer safe to read and free.
            let p0 = wasm_mem::alloc_boxed(0);
            assert!(!p0.is_null());
            assert_eq!(layout_check::recorded_layout(p0), None);
            assert!(wasm_mem::read_utf8(p0, oversized)
                .unwrap_err()
                .contains("isize::MAX"));
            wasm_mem::free_boxed(p0, oversized);
            assert_eq!(wasm_mem::read_utf8(p0, 0).unwrap(), "");
            wasm_mem::free_boxed(p0, 0);

            // Non-zero allocation has exact Layout(len, 1), is zero-initialized, ignores oversized
            // free calls without freeing the live buffer, and deallocates with matching layout.
            let payload = b"{\"ok\":true}";
            let p = wasm_mem::alloc_boxed(payload.len());
            assert!(!p.is_null());
            assert_eq!(layout_check::recorded_layout(p), Some((payload.len(), 1)));
            assert!(std::slice::from_raw_parts(p, payload.len())
                .iter()
                .all(|&b| b == 0));
            std::ptr::copy_nonoverlapping(payload.as_ptr(), p, payload.len());
            wasm_mem::free_boxed(p, oversized);
            assert_eq!(layout_check::recorded_layout(p), Some((payload.len(), 1)));
            assert_eq!(
                wasm_mem::read_utf8(p, payload.len()).unwrap(),
                "{\"ok\":true}"
            );
            wasm_mem::free_boxed(p, payload.len());
            assert_eq!(layout_check::recorded_layout(p), None);

            // Over-allocated empty String releases its heap buffer when boxed and
            // returns a non-null dangling pointer with no live heap allocation.
            let empty_over = String::with_capacity(4096);
            assert!(empty_over.capacity() >= 4096 && empty_over.is_empty());
            let orig_empty_ptr = empty_over.as_ptr();
            let orig_empty_cap = empty_over.capacity();
            assert_eq!(
                layout_check::recorded_layout(orig_empty_ptr),
                Some((orig_empty_cap, 1))
            );
            let (empty_ptr, empty_len) = wasm_mem::pack_string(empty_over);
            assert!(!empty_ptr.is_null() && empty_len == 0);
            assert_ne!(empty_ptr as *const u8, orig_empty_ptr);
            assert_eq!(layout_check::recorded_layout(orig_empty_ptr), None);
            assert_eq!(layout_check::recorded_layout(empty_ptr), None);
            assert_eq!(wasm_mem::read_utf8(empty_ptr, empty_len).unwrap(), "");
            wasm_mem::free_boxed(empty_ptr, empty_len);

            // Over-allocated String (capacity >> len) shrinks to an exact Box<[u8]> whose
            // recorded allocation and deallocation layout strictly equals (11, 1).
            let mut over = String::with_capacity(4096);
            over.push_str("{\"ok\":true}");
            assert!(over.capacity() >= 4096 && over.len() == 11);
            assert_eq!(
                layout_check::recorded_layout(over.as_ptr()),
                Some((over.capacity(), 1))
            );
            let (packed_ptr, packed_len) = wasm_mem::pack_string(over);
            assert_eq!(packed_len, 11);
            assert_eq!(layout_check::recorded_layout(packed_ptr), Some((11, 1)));
            assert_eq!(
                wasm_mem::read_utf8(packed_ptr, packed_len).unwrap(),
                "{\"ok\":true}"
            );
            wasm_mem::free_boxed(packed_ptr, packed_len);
            assert_eq!(layout_check::recorded_layout(packed_ptr), None);

            // Invalid UTF-8 bytes fail closed without panicking.
            let bad = [0xffu8, 0xfeu8];
            assert!(wasm_mem::read_utf8(bad.as_ptr(), bad.len())
                .unwrap_err()
                .contains("invalid UTF-8"));
        }

        assert_eq!(
            layout_check::mismatches(),
            mismatches_before,
            "allocator observed dealloc/realloc layout mismatch"
        );
    }

    fn call_json(f: unsafe extern "C" fn(*const c_char) -> *mut c_char, req: &str) -> String {
        let c = CString::new(req).unwrap();
        unsafe {
            let p = f(c.as_ptr());
            assert!(!p.is_null());
            let out = CStr::from_ptr(p).to_str().unwrap().to_string();
            graphula_free_string(p);
            out
        }
    }

    #[test]
    fn guard_json_converts_panic_to_error_envelope() {
        let out = guard_json(|| -> String { panic!("boom") });
        let v = parse_json(&out).unwrap();
        match &v {
            JsonValue::Object(m) => {
                assert_eq!(m.get("ok"), Some(&JsonValue::Bool(false)));
                assert!(matches!(m.get("error"), Some(JsonValue::Str(e)) if e.contains("panic")));
            }
            _ => panic!("not an object"),
        }
        assert_eq!(guard_json(|| "fine".to_string()), "fine");
    }

    #[test]
    fn free_string_tolerates_null() {
        unsafe { graphula_free_string(std::ptr::null_mut()) };
    }

    fn max_cells_req(max_cells: &str) -> (String, String) {
        let brand = include_str!("../../../fixtures/brand-impersonation.json");
        let jsonl = include_str!("../../../fixtures/brand-impersonation-labeled.jsonl");
        let jsonl_str = JsonValue::Str(jsonl.to_string()).to_compact_string();
        let atlas = format!(
            r#"{{"graph":{},"axis_x":"impersonation_threshold","axis_y":"visual_weight","outputs":["verdict"],"max_cells":{}}}"#,
            brand, max_cells
        );
        let tune = format!(
            r#"{{"graph":{},"axis_x":"impersonation_threshold","axis_y":"visual_weight","output":"verdict","positive":"impersonation","jsonl":{},"max_cells":{}}}"#,
            brand, jsonl_str, max_cells
        );
        (atlas, tune)
    }

    #[test]
    fn max_cells_rejects_out_of_range_values() {
        let huge = "170141183460469231731687303715884105727";
        let atlas_over = (graphula_core::MAX_CELLS_CEILING + 1).to_string();
        let tune_over = (graphula_core::MAX_TUNE_CELLS_CEILING + 1).to_string();
        let neg_huge = "-170141183460469231731687303715884105727";
        let mut outs = Vec::new();
        for v in ["-1", huge, neg_huge, atlas_over.as_str()] {
            outs.push((v, call_json(graphula_atlas2d_json, &max_cells_req(v).0)));
        }
        for v in ["-1", huge, neg_huge, tune_over.as_str()] {
            outs.push((v, call_json(graphula_tune2d_json, &max_cells_req(v).1)));
        }
        for (v, out) in outs {
            assert!(
                out.contains("\"ok\":false") && out.contains("max_cells"),
                "max_cells={} got: {}",
                v,
                out
            );
        }
    }

    #[test]
    fn max_cells_at_ceiling_is_accepted() {
        let atlas = max_cells_req(&graphula_core::MAX_CELLS_CEILING.to_string()).0;
        let tune = max_cells_req(&graphula_core::MAX_TUNE_CELLS_CEILING.to_string()).1;
        assert!(call_json(graphula_atlas2d_json, &atlas).contains("\"ok\":true"));
        assert!(call_json(graphula_tune2d_json, &tune).contains("\"ok\":true"));
    }

    #[test]
    fn max_cells_null_uses_endpoint_default() {
        // null means "use the endpoint default": 2048 for atlas2d, 1 << 20 for tune2d.
        let atlas = max_cells_req("null").0;
        let tune = max_cells_req("null").1;
        assert!(call_json(graphula_atlas2d_json, &atlas).contains("\"ok\":true"));
        assert!(call_json(graphula_tune2d_json, &tune).contains("\"ok\":true"));
    }

    fn flip2d_and_export_req(max_cells: &str) -> (String, String) {
        let cat = include_str!("../../../fixtures/derived-categorization.json");
        let flip = format!(
            r#"{{"graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","at_x":"75","at_y":"20","targets":["verdict==allow"],"step":"1","max_cells":{}}}"#,
            cat, max_cells
        );
        let export = format!(
            r#"{{"mode":"atlas2d","graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","flip_at_x":"75","flip_at_y":"20","targets":["verdict==allow"],"step":"1","max_cells":{}}}"#,
            cat, max_cells
        );
        (flip, export)
    }

    #[test]
    fn flip2d_and_atlas2d_export_honor_caller_max_cells() {
        // Default budget: both succeed.
        let (flip, export) = flip2d_and_export_req("null");
        let ok_flip = call_json(graphula_flip2d_json, &flip);
        let ok_export = call_json(graphula_export_html_json, &export);
        assert!(ok_flip.contains("\"ok\":true"), "got: {}", ok_flip);
        assert!(ok_export.contains("\"ok\":true"), "got: {}", ok_export);
        // A budget of one cell must be applied, not replaced by the default.
        let (flip, export) = flip2d_and_export_req("1");
        for out in [
            call_json(graphula_flip2d_json, &flip),
            call_json(graphula_export_html_json, &export),
        ] {
            assert!(out.contains("\"ok\":false"), "got: {}", out);
        }
        // Values above the ceiling are rejected before any work.
        let over = (graphula_core::MAX_CELLS_CEILING + 1).to_string();
        let (flip, export) = flip2d_and_export_req(&over);
        for out in [
            call_json(graphula_flip2d_json, &flip),
            call_json(graphula_export_html_json, &export),
        ] {
            assert!(
                out.contains("\"ok\":false") && out.contains("max_cells"),
                "got: {}",
                out
            );
        }
    }

    #[test]
    fn ffi_tune_and_tune2d_support_m8_margin_held_out_and_folds() {
        let g = include_str!("../../../fixtures/brand-impersonation.json");
        let lines: Vec<&str> = include_str!("../../../fixtures/brand-impersonation-labeled.jsonl")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect();
        let train = lines[..14].join("\n");
        let held_out = lines[14..].join("\n");
        let train_js = graphula_ir::JsonValue::Str(train).to_compact_string();
        let ho_js = graphula_ir::JsonValue::Str(held_out).to_compact_string();
        let all_js = graphula_ir::JsonValue::Str(lines.join("\n")).to_compact_string();

        let req1 = format!(
            r#"{{"graph":{},"axis":"visual_weight","output":"verdict","positive":"impersonation","jsonl":{},"min_margin":"1/20","held_out_jsonl":{},"folds":3}}"#,
            g, train_js, ho_js
        );
        let out1 = call_json(graphula_tune_json, &req1);
        assert!(
            out1.contains("\"ok\":true")
                && out1.contains("\"margin\":")
                && out1.contains("\"held_out\":")
                && out1.contains("\"kfold\":"),
            "got: {}",
            out1
        );

        let req2 = format!(
            r#"{{"graph":{},"axis_x":"impersonation_threshold","axis_y":"visual_weight","output":"verdict","positive":"impersonation","jsonl":{},"held_out_jsonl":{},"folds":4}}"#,
            g, all_js, ho_js
        );
        let out2 = call_json(graphula_tune2d_json, &req2);
        assert!(
            out2.contains("\"ok\":true")
                && out2.contains("\"margin\":\"73/1113\"")
                && out2.contains("\"held_out\":")
                && out2.contains("\"kfold\":"),
            "got: {}",
            out2
        );

        let bad_folds = format!(
            r#"{{"graph":{},"axis":"visual_weight","output":"verdict","positive":"impersonation","jsonl":{},"folds":1}}"#,
            g, train_js
        );
        let out_bad = call_json(graphula_tune_json, &bad_folds);
        assert!(
            out_bad.contains("\"ok\":false") && out_bad.contains("folds"),
            "got: {}",
            out_bad
        );

        let line_req = format!(
            r#"{{"graph":{},"direction":{{"visual_weight":"1","impersonation_threshold":"-1"}},"origin":{{"visual_weight":"50","impersonation_threshold":"60"}},"output":"verdict","positive":"impersonation","jsonl":{},"held_out_jsonl":{}}}"#,
            g, train_js, ho_js
        );
        let line_out = call_json(graphula_tune_line_json, &line_req);
        assert!(
            line_out.contains("\"ok\":true")
                && line_out.contains("\"best_point\":")
                && line_out.contains("\"held_out\":"),
            "got: {}",
            line_out
        );

        let desc_req = format!(
            r#"{{"graph":{},"params":["visual_weight","impersonation_threshold"],"directions_preset":"coordinate+diagonal","seed":7,"restarts":2,"output":"verdict","positive":"impersonation","jsonl":{},"held_out_jsonl":{}}}"#,
            g, train_js, ho_js
        );
        let desc_out = call_json(graphula_descent_json, &desc_req);
        assert!(
            desc_out.contains("\"ok\":true")
                && desc_out.contains("\"certified\":true")
                && desc_out.contains("optimal along the searched directions")
                && desc_out.contains("\"held_out\":"),
            "got: {}",
            desc_out
        );

        // Negative FFI checks for M9 tune_line and descent (null ptr, float literals, conflicting flags, NonAffineSweep).
        unsafe {
            let p1 = graphula_tune_line_json(std::ptr::null());
            let s1 = CStr::from_ptr(p1).to_str().unwrap().to_string();
            graphula_free_string(p1);
            assert!(s1.contains("\"ok\":false"), "got: {}", s1);

            let p2 = graphula_descent_json(std::ptr::null());
            let s2 = CStr::from_ptr(p2).to_str().unwrap().to_string();
            graphula_free_string(p2);
            assert!(s2.contains("\"ok\":false"), "got: {}", s2);
        }

        let float_dir = format!(
            r#"{{"graph":{},"direction":{{"visual_weight":1.5}},"output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            g, train_js
        );
        let out_fdir = call_json(graphula_tune_line_json, &float_dir);
        assert!(
            out_fdir.contains("\"ok\":false") && out_fdir.contains("floating-point"),
            "got: {}",
            out_fdir
        );

        let float_orig = format!(
            r#"{{"graph":{},"direction":{{"visual_weight":"1"}},"origin":{{"visual_weight":50.25}},"output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            g, train_js
        );
        let out_forig = call_json(graphula_tune_line_json, &float_orig);
        assert!(
            out_forig.contains("\"ok\":false") && out_forig.contains("floating-point"),
            "got: {}",
            out_forig
        );

        let float_bounds = format!(
            r#"{{"graph":{},"params":["visual_weight"],"bounds":{{"visual_weight":{{"min":0.5,"max":"100"}}}},"output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            g, train_js
        );
        let out_fb = call_json(graphula_descent_json, &float_bounds);
        assert!(
            out_fb.contains("\"ok\":false") && out_fb.contains("floating-point"),
            "got: {}",
            out_fb
        );

        let float_start = format!(
            r#"{{"graph":{},"params":["visual_weight"],"start":{{"visual_weight":50.5}},"output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            g, train_js
        );
        let out_fs = call_json(graphula_descent_json, &float_start);
        assert!(
            out_fs.contains("\"ok\":false") && out_fs.contains("floating-point"),
            "got: {}",
            out_fs
        );

        let conflict_dirs = format!(
            r#"{{"graph":{},"params":["visual_weight"],"directions_preset":"coordinate","directions":[{{"visual_weight":"1"}}],"output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            g, train_js
        );
        let out_conf = call_json(graphula_descent_json, &conflict_dirs);
        assert!(out_conf.contains("\"ok\":false"), "got: {}", out_conf);

        // Bilinear product of two simultaneously swept parameters fails closed with NonAffineSweep.
        let bilinear_req = format!(
            r#"{{"graph":{},"direction":{{"visual_weight":"1","visual_similarity":"1"}},"origin":{{"visual_weight":"50","visual_similarity":"50"}},"min":"0","max":"10","output":"verdict","positive":"impersonation","jsonl":{}}}"#,
            g, train_js
        );
        let out_bilin = call_json(graphula_tune_line_json, &bilinear_req);
        assert!(
            out_bilin.contains("\"ok\":false") && out_bilin.contains("non-affine"),
            "got: {}",
            out_bilin
        );
    }

    #[test]
    fn ffi_omissions_audits_defaults_and_fails_closed() {
        let g = r#"{
            "schema": "graphula/v1",
            "id": "ffi-omissions",
            "title": "FFI Omissions Test",
            "circumstances": [
                {"name": "override", "values": ["none", "allowlist"], "default": "none"}
            ],
            "params": [
                {"name": "risk", "min": "0", "max": "100", "default": "40"},
                {"name": "dead", "min": "0", "max": "100", "default": "5"}
            ],
            "nodes": [
                {
                    "id": "verdict",
                    "expr": {
                        "op": "first_match",
                        "label": "verdict",
                        "cases": [
                            {"name": "allow", "cond": {"op": "circumstance_eq", "name": "override", "value": "allowlist"}, "then": {"op": "sym", "value": "benign"}},
                            {"name": "alert", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "risk"}, "rhs": {"op": "const", "value": "70"}}, "then": {"op": "sym", "value": "block"}}
                        ],
                        "default": {"op": "sym", "value": "benign"}
                    }
                }
            ]
        }"#;

        let req_records = format!(
            r#"{{"graph":{},"records":[{{"id":"r1","params":{{}}}},{{"id":"r2","circumstances":{{"override":"allowlist"}},"params":{{}}}}],"outputs":["verdict"]}}"#,
            g
        );
        let out_records = call_json(graphula_omissions_json, &req_records);
        assert!(
            out_records.contains("\"ok\":true")
                && out_records.contains("\"records_with_changes\":1")
                && out_records.contains("\"flip_distance\":\"30\""),
            "got: {}",
            out_records
        );

        let jsonl = JsonValue::Str(
            "{\"id\":\"r1\",\"params\":{}}\n{\"id\":\"r2\",\"circumstances\":{\"override\":\"allowlist\"},\"params\":{}}".to_string(),
        )
        .to_compact_string();
        let req_jsonl = format!(
            r#"{{"graph":{},"jsonl":{},"outputs":["verdict"]}}"#,
            g, jsonl
        );
        let out_jsonl = call_json(graphula_omissions_json, &req_jsonl);
        assert_eq!(out_records, out_jsonl);

        // absent_only skips explicit equals-default
        let req_absent = format!(
            r#"{{"graph":{},"absent_only":true,"records":[{{"id":"r3","circumstances":{{"override":"none"}},"params":{{"risk":"85","dead":"5"}}}}],"outputs":["verdict"]}}"#,
            g
        );
        let out_absent = call_json(graphula_omissions_json, &req_absent);
        assert!(
            out_absent.contains("\"ok\":true")
                && out_absent.contains("\"absent_only\":true")
                && out_absent.contains("\"records_with_changes\":0"),
            "got: {}",
            out_absent
        );

        // Null pointer and invalid types fail closed
        unsafe {
            let p = graphula_omissions_json(std::ptr::null());
            let s = CStr::from_ptr(p).to_str().unwrap().to_string();
            graphula_free_string(p);
            assert!(s.contains("\"ok\":false"), "got: {}", s);
        }
        let bad_bool = format!(r#"{{"graph":{},"absent_only":"yes","records":[]}}"#, g);
        assert!(call_json(graphula_omissions_json, &bad_bool).contains("\"ok\":false"));
        let bad_float = format!(
            r#"{{"graph":{},"records":[{{"id":"r1","params":{{"risk":40.5}}}}]}}"#,
            g
        );
        assert!(call_json(graphula_omissions_json, &bad_float).contains("\"ok\":false"));

        // Empty corpus preserves strict_missing: true; non-bool strict_missing fails closed.
        let empty_strict = format!(r#"{{"graph":{},"records":[],"strict_missing":true}}"#, g);
        let out_empty_strict = call_json(graphula_omissions_json, &empty_strict);
        assert!(
            out_empty_strict.contains("\"ok\":true")
                && out_empty_strict.contains("\"strict_missing\":true"),
            "got: {}",
            out_empty_strict
        );
        let bad_strict = format!(r#"{{"graph":{},"records":[],"strict_missing":"yes"}}"#, g);
        assert!(call_json(graphula_omissions_json, &bad_strict).contains("\"ok\":false"));

        // Non-object record entry, wrong-typed sibling fields, and dual records+jsonl fail closed.
        let non_obj_rec = format!(r#"{{"graph":{},"records":[123]}}"#, g);
        assert!(call_json(graphula_omissions_json, &non_obj_rec).contains("\"ok\":false"));
        let bad_jsonl_sibling = format!(r#"{{"graph":{},"jsonl":123,"records":[]}}"#, g);
        assert!(call_json(graphula_omissions_json, &bad_jsonl_sibling).contains("\"ok\":false"));
        let bad_records_sibling = format!(r#"{{"graph":{},"records":123,"jsonl":""}}"#, g);
        assert!(call_json(graphula_omissions_json, &bad_records_sibling).contains("\"ok\":false"));
        let both_inputs = format!(
            r#"{{"graph":{},"jsonl":"{{\"id\":\"a\",\"params\":{{}}}}","records":[{{"id":"b","params":{{}}}}]}}"#,
            g
        );
        assert!(call_json(graphula_omissions_json, &both_inputs).contains("\"ok\":false"));
    }

    #[test]
    fn ffi_supports_set_circumstances_across_eval_atlas_transition_rank_and_batch() {
        let v1 = r#"{
            "schema": "graphula/v1",
            "id": "ffi-set-v1",
            "title": "FFI Set v1",
            "circumstances": [
                {"name": "surface", "kind": "set", "values": ["web", "database", "payment", "unused"], "default": ["web"]}
            ],
            "nodes": [
                {
                    "id": "controls",
                    "expr": {
                        "op": "set_union",
                        "args": [
                            {"op": "tag_if", "cond": {"op": "set_intersects", "name": "surface", "values": ["payment"]}, "tag": "encrypt"},
                            {"op": "tag_if", "cond": {"op": "set_contains", "name": "surface", "values": ["web", "database"]}, "tag": "segment"}
                        ]
                    }
                }
            ]
        }"#;
        let v2 = r#"{
            "schema": "graphula/v1",
            "id": "ffi-set-v2",
            "title": "FFI Set v2",
            "circumstances": [
                {"name": "surface", "kind": "set", "values": ["web", "database", "payment", "unused"], "default": ["web"]}
            ],
            "nodes": [
                {
                    "id": "controls",
                    "expr": {
                        "op": "set_union",
                        "args": [
                            {"op": "tag_if", "cond": {"op": "set_intersects", "name": "surface", "values": ["payment"]}, "tag": "encrypt"},
                            {"op": "tag_if", "cond": {"op": "set_contains", "name": "surface", "values": ["web", "database"]}, "tag": "segment"},
                            {"op": "tag_if", "cond": {"op": "set_contains", "name": "surface", "value": "web"}, "tag": "waf"}
                        ]
                    }
                }
            ]
        }"#;

        let ev = call_json(
            graphula_eval_json,
            &format!(
                r#"{{"graph":{},"circumstances":{{"surface":["web","database","payment"]}},"outputs":["controls"]}}"#,
                v1
            ),
        );
        assert!(
            ev.contains("\"ok\":true") && ev.contains("\"encrypt\"") && ev.contains("\"segment\""),
            "got: {}",
            ev
        );

        let atlas = call_json(
            graphula_atlas_json,
            &format!(
                r#"{{"graph":{},"axis":"surface","outputs":["controls"]}}"#,
                v1
            ),
        );
        assert!(
            atlas.contains("\"ok\":true")
                && atlas.contains("\"axis_kind\":\"set\"")
                && atlas.contains("\"pruned_members\":[\"unused\"]"),
            "got: {}",
            atlas
        );

        let tr = call_json(
            graphula_transition_json,
            &format!(
                r#"{{"graph_a":{},"graph_b":{},"axis":"surface","outputs":["controls"]}}"#,
                v1, v2
            ),
        );
        assert!(
            tr.contains("\"ok\":true")
                && tr.contains("\"axis_kind\":\"set\"")
                && tr.contains("\"changed_fraction\":\"0.5\""),
            "got: {}",
            tr
        );

        let rk = call_json(
            graphula_rank_axes_json,
            &format!(
                r#"{{"graph":{},"circumstances":{{"surface":["web"]}},"outputs":["controls"]}}"#,
                v1
            ),
        );
        assert!(
            rk.contains("\"ok\":true") && rk.contains("\"min_flip_distance\":1"),
            "got: {}",
            rk
        );

        let bad_elem = call_json(
            graphula_eval_json,
            &format!(
                r#"{{"graph":{},"circumstances":{{"surface":["web",123]}},"outputs":["controls"]}}"#,
                v1
            ),
        );
        assert!(bad_elem.contains("\"ok\":false"), "got: {}", bad_elem);
    }

    #[test]
    fn ffi_optimize2d_and_export_html_3d_modes_work_and_fail_closed() {
        let derived = include_str!("../../../fixtures/derived-categorization.json");
        let brand = include_str!("../../../fixtures/brand-impersonation.json");
        let brand_jsonl = include_str!("../../../fixtures/brand-impersonation-labeled.jsonl");
        let jsonl_str = JsonValue::Str(brand_jsonl.to_string()).to_compact_string();

        // 1. graphula_optimize2d_json success
        let opt_res = call_json(
            graphula_optimize2d_json,
            &format!(
                r#"{{"graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","objective":"composite_risk","direction":"maximize","constraints":["verdict==review"],"outputs":["composite_risk","verdict"]}}"#,
                derived
            ),
        );
        assert!(
            opt_res.contains("\"ok\":true")
                && opt_res.contains("\"best\":{")
                && opt_res.contains("\"per_regime\":["),
            "got: {}",
            opt_res
        );

        // 2. graphula_optimize2d_json infeasible returns ok:true, best:null
        let infeas = call_json(
            graphula_optimize2d_json,
            &format!(
                r#"{{"graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","objective":"composite_risk","direction":"maximize","constraints":["composite_risk>1000"]}}"#,
                derived
            ),
        );
        assert!(
            infeas.contains("\"ok\":true") && infeas.contains("\"best\":null"),
            "got: {}",
            infeas
        );

        // 3. graphula_optimize2d_json rejects out-of-range max_cells and null pointer
        let bad_cells = call_json(
            graphula_optimize2d_json,
            &format!(
                r#"{{"graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","objective":"composite_risk","direction":"maximize","max_cells":1000001}}"#,
                derived
            ),
        );
        assert!(bad_cells.contains("\"ok\":false"), "got: {}", bad_cells);

        let null_ptr_res = unsafe {
            let p = graphula_optimize2d_json(std::ptr::null());
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            graphula_free_string(p);
            s
        };
        assert!(
            null_ptr_res.contains("\"ok\":false"),
            "got: {}",
            null_ptr_res
        );

        // 4. export_html mode atlas2d_3d (zero CDN, WebGL2, valid & invalid z_output)
        let html3d = call_json(
            graphula_export_html_json,
            &format!(
                r#"{{"mode":"atlas2d_3d","graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","z_output":"composite_risk","outputs":["verdict"]}}"#,
                derived
            ),
        );
        assert!(
            html3d.contains("\"ok\":true")
                && html3d.contains("atlas2d_3d")
                && html3d.contains("#version 300 es")
                && !html3d.contains("http://")
                && !html3d.contains("https://"),
            "got len {}",
            html3d.len()
        );

        let bad_z = call_json(
            graphula_export_html_json,
            &format!(
                r#"{{"mode":"atlas2d_3d","graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","z_output":"verdict"}}"#,
                derived
            ),
        );
        assert!(bad_z.contains("\"ok\":false"), "got: {}", bad_z);

        // 5. export_html mode tune2d_3d (zero CDN, WebGL2)
        let tune3d = call_json(
            graphula_export_html_json,
            &format!(
                r#"{{"mode":"tune2d_3d","graph":{},"axis_x":"impersonation_threshold","axis_y":"visual_weight","output":"verdict","positive":"impersonation","jsonl":{}}}"#,
                brand, jsonl_str
            ),
        );
        assert!(
            tune3d.contains("\"ok\":true")
                && tune3d.contains("tune2d_3d")
                && tune3d.contains("#version 300 es")
                && !tune3d.contains("http://")
                && !tune3d.contains("https://"),
            "got len {}",
            tune3d.len()
        );

        // 6. graphula_optimize2d_json rejects JSON float literals in bounds and params
        let bad_float_bound = call_json(
            graphula_optimize2d_json,
            &format!(
                r#"{{"graph":{},"axis_x":"anomaly_score","min_x":0.5,"axis_y":"trust_score","objective":"composite_risk","direction":"maximize"}}"#,
                derived
            ),
        );
        assert!(
            bad_float_bound.contains("\"ok\":false"),
            "got: {}",
            bad_float_bound
        );

        let bad_float_param = call_json(
            graphula_optimize2d_json,
            &format!(
                r#"{{"graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","params":{{"entity_age_days":1.5}},"objective":"composite_risk","direction":"maximize"}}"#,
                derived
            ),
        );
        assert!(
            bad_float_param.contains("\"ok\":false"),
            "got: {}",
            bad_float_param
        );

        // 7. export_html rejects z_output on all non-atlas2d_3d modes and unknown z_output on atlas2d_3d
        for (bad_mode_req, expected_substr) in [
            (
                format!(
                    r#"{{"mode":"atlas1d","graph":{},"axis":"anomaly_score","z_output":"composite_risk"}}"#,
                    derived
                ),
                "only supported for mode 'atlas2d_3d'",
            ),
            (
                format!(
                    r#"{{"mode":"atlas2d","graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","z_output":"composite_risk"}}"#,
                    derived
                ),
                "only supported for mode 'atlas2d_3d'",
            ),
            (
                format!(
                    r#"{{"mode":"tune2d_3d","graph":{},"axis_x":"impersonation_threshold","axis_y":"visual_weight","output":"verdict","positive":"impersonation","z_output":"composite_risk","jsonl":{}}}"#,
                    brand, jsonl_str
                ),
                "only supported for mode 'atlas2d_3d'",
            ),
            (
                format!(
                    r#"{{"mode":"atlas2d_3d","graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","z_output":"no_such_node"}}"#,
                    derived
                ),
                "unknown z_output node",
            ),
        ] {
            let r = call_json(graphula_export_html_json, &bad_mode_req);
            assert!(
                r.contains("\"ok\":false") && r.contains(expected_substr),
                "expected error containing '{}', got: {}",
                expected_substr,
                r
            );
        }
    }

    #[test]
    fn ffi_eval_and_atlas2d_emit_additive_vertices_affine_and_provenance() {
        let derived = include_str!("../../../fixtures/derived-categorization.json");

        // eval additive fields: active_branches + citations
        let ev = call_json(
            graphula_eval_json,
            &format!(
                r#"{{"graph":{},"params":{{"anomaly_score":"75","trust_score":"20","entity_age_days":"5"}},"outputs":["composite_risk","verdict"]}}"#,
                derived
            ),
        );
        let ev_v = parse_json(&ev).expect("valid eval json");
        let ev_obj = match &ev_v {
            JsonValue::Object(m) => m,
            _ => panic!("expected object"),
        };
        assert_eq!(ev_obj.get("ok"), Some(&JsonValue::Bool(true)));
        assert!(matches!(
            ev_obj.get("active_branches"),
            Some(JsonValue::Array(a)) if !a.is_empty()
        ));
        assert!(matches!(
            ev_obj.get("citations"),
            Some(JsonValue::Array(a)) if !a.is_empty()
        ));

        // atlas2d additive fields: axis_x, axis_y, x_range, y_range, per-regime vertices, outputs.{formula,at_witness,affine}, active_branches, citations
        let a2 = call_json(
            graphula_atlas2d_json,
            &format!(
                r#"{{"graph":{},"axis_x":"anomaly_score","axis_y":"trust_score","outputs":["composite_risk","verdict"]}}"#,
                derived
            ),
        );
        let a2_v = parse_json(&a2).expect("valid atlas2d json");
        let a2_obj = match &a2_v {
            JsonValue::Object(m) => m,
            _ => panic!("expected object"),
        };
        assert_eq!(a2_obj.get("ok"), Some(&JsonValue::Bool(true)));
        assert_eq!(
            a2_obj.get("axis_x"),
            Some(&JsonValue::Str("anomaly_score".to_string()))
        );
        assert_eq!(
            a2_obj.get("axis_y"),
            Some(&JsonValue::Str("trust_score".to_string()))
        );
        assert_eq!(
            a2_obj.get("x_range"),
            Some(&JsonValue::Array(vec![
                JsonValue::Str("0".to_string()),
                JsonValue::Str("100".to_string()),
            ]))
        );
        assert_eq!(
            a2_obj.get("y_range"),
            Some(&JsonValue::Array(vec![
                JsonValue::Str("0".to_string()),
                JsonValue::Str("100".to_string()),
            ]))
        );
        let regimes = match a2_obj.get("regimes") {
            Some(JsonValue::Array(r)) if !r.is_empty() => r,
            other => panic!("expected non-empty regimes, got {:?}", other),
        };
        let mut saw_affine = false;
        for reg in regimes {
            let robj = match reg {
                JsonValue::Object(m) => m,
                _ => panic!("expected regime object"),
            };
            // Preserve legacy fields alongside additive fields.
            assert!(robj.contains_key("formulas"));
            assert!(robj.contains_key("witness"));
            assert!(matches!(
                robj.get("vertices"),
                Some(JsonValue::Array(vs)) if vs.len() >= 3
            ));
            assert!(matches!(
                robj.get("active_branches"),
                Some(JsonValue::Array(_))
            ));
            assert!(matches!(robj.get("citations"), Some(JsonValue::Array(_))));
            let outs = match robj.get("outputs") {
                Some(JsonValue::Object(o)) => o,
                other => panic!("expected outputs object, got {:?}", other),
            };
            let cr = match outs.get("composite_risk") {
                Some(JsonValue::Object(o)) => o,
                other => panic!("expected composite_risk output, got {:?}", other),
            };
            assert!(cr.contains_key("formula"));
            assert!(cr.contains_key("at_witness"));
            if let Some(JsonValue::Object(aff)) = cr.get("affine") {
                assert!(matches!(aff.get("ax"), Some(JsonValue::Str(_))));
                assert!(matches!(aff.get("ay"), Some(JsonValue::Str(_))));
                assert!(matches!(aff.get("c"), Some(JsonValue::Str(_))));
                saw_affine = true;
            }
        }
        assert!(
            saw_affine,
            "expected at least one regime with exact string affine coefficients"
        );
    }

    #[test]
    fn ffi_local_cell_full_compact_step_wall_and_set_valued_inputs() {
        let g = include_str!("../../../fixtures/multi-signal-scoring.json");
        let full_req = format!(
            r#"{{"graph":{},"axes":["weight_a","weight_b","weight_c","alert_threshold"],"params":{{"signal_a":"80","signal_b":"40","signal_c":"20","signal_d":"10","weight_a":"30","weight_b":"25","weight_c":"15","alert_threshold":"50"}},"outputs":["weighted_score","verdict"]}}"#,
            g
        );
        let full_raw = dispatch_local_cell(&full_req);
        let full = parse_json(&full_raw).unwrap();
        let JsonValue::Object(fobj) = &full else {
            panic!("expected object");
        };
        assert_eq!(fobj.get("ok"), Some(&JsonValue::Bool(true)));
        assert_eq!(
            fobj.get("kind"),
            Some(&JsonValue::Str("local_cell".to_string()))
        );
        assert_eq!(fobj.get("dimension"), Some(&JsonValue::Int(4)));
        assert!(fobj.contains_key("axis_reaches"));
        let cell_id = fobj.get("cell_id").cloned().unwrap();

        let compact_req = format!(
            r#"{{"graph":{},"axes":["weight_a","weight_b","weight_c","alert_threshold"],"params":{{"signal_a":"80","signal_b":"40","signal_c":"20","signal_d":"10","weight_a":"30","weight_b":"25","weight_c":"15","alert_threshold":"50"}},"outputs":["weighted_score","verdict"],"compact":true}}"#,
            g
        );
        let compact = parse_json(&dispatch_local_cell(&compact_req)).unwrap();
        let JsonValue::Object(cobj) = &compact else {
            panic!("expected object");
        };
        assert_eq!(cobj.get("ok"), Some(&JsonValue::Bool(true)));
        assert_eq!(cobj.get("cell_id"), Some(&cell_id));
        assert!(!cobj.contains_key("axis_reaches"));

        // Find a non-param-bound policy wall and step across it.
        let JsonValue::Array(walls) = fobj.get("walls").unwrap() else {
            panic!("expected walls");
        };
        let policy_wall_id = walls
            .iter()
            .find_map(|w| {
                let JsonValue::Object(wm) = w else {
                    return None;
                };
                if wm.get("is_param_bound") == Some(&JsonValue::Bool(false)) {
                    if let Some(JsonValue::Int(id)) = wm.get("id") {
                        return Some(*id);
                    }
                }
                None
            })
            .expect("expected policy wall");
        let step_req = format!(
            r#"{{"graph":{},"axes":["weight_a","weight_b","weight_c","alert_threshold"],"params":{{"signal_a":"80","signal_b":"40","signal_c":"20","signal_d":"10","weight_a":"30","weight_b":"25","weight_c":"15","alert_threshold":"50"}},"outputs":["weighted_score","verdict"],"step_wall":{},"nudge":"1/100"}}"#,
            g, policy_wall_id
        );
        let step = parse_json(&dispatch_local_cell(&step_req)).unwrap();
        let JsonValue::Object(sobj) = &step else {
            panic!("expected object");
        };
        assert_eq!(sobj.get("ok"), Some(&JsonValue::Bool(true)));
        assert_eq!(
            sobj.get("kind"),
            Some(&JsonValue::Str("local_cell_step".to_string()))
        );
        assert_eq!(sobj.get("same_cell"), Some(&JsonValue::Bool(false)));

        // Reject compact + step_wall, nudge without step_wall, and negative step_wall fail-closed.
        let bad1 = parse_json(&dispatch_local_cell(&format!(
            r#"{{"graph":{},"compact":true,"step_wall":0}}"#,
            g
        )))
        .unwrap();
        assert!(
            matches!(bad1, JsonValue::Object(m) if m.get("ok") == Some(&JsonValue::Bool(false)))
        );
        let bad2 = parse_json(&dispatch_local_cell(&format!(
            r#"{{"graph":{},"nudge":"1/10"}}"#,
            g
        )))
        .unwrap();
        assert!(
            matches!(bad2, JsonValue::Object(m) if m.get("ok") == Some(&JsonValue::Bool(false)))
        );
        let bad3 = parse_json(&dispatch_local_cell(&format!(
            r#"{{"graph":{},"step_wall":-1}}"#,
            g
        )))
        .unwrap();
        assert!(
            matches!(bad3, JsonValue::Object(m) if m.get("ok") == Some(&JsonValue::Bool(false)))
        );

        // Set-valued pure-set graph exercised directly through the extern "C" ABI + NULL/bad UTF-8 guards.
        let set_graph = r#"{"schema":"graphula/v1","id":"ffi-set-lc","title":"FFI Set","circumstances":[{"name":"surface","kind":"set","values":["web","db"],"default":["web"]}],"params":[],"nodes":[{"id":"tier","expr":{"op":"when","label":"db_g","cond":{"op":"set_contains","name":"surface","values":["db"]},"then":{"op":"sym","value":"strict"},"else":{"op":"sym","value":"standard"}}}]}"#;
        let set_req = format!(
            r#"{{"graph":{},"axes":["surface"],"set_circumstances":{{"surface":["web"]}},"outputs":["tier"]}}"#,
            set_graph
        );
        let c_req = CString::new(set_req).unwrap();
        let raw_ptr = unsafe { graphula_local_cell_json(c_req.as_ptr()) };
        assert!(!raw_ptr.is_null());
        let set_resp = unsafe { CStr::from_ptr(raw_ptr).to_string_lossy().into_owned() };
        unsafe { graphula_free_string(raw_ptr) };
        let JsonValue::Object(set_obj) = parse_json(&set_resp).unwrap() else {
            panic!("expected object");
        };
        assert_eq!(set_obj.get("ok"), Some(&JsonValue::Bool(true)));
        assert_eq!(set_obj.get("dimension"), Some(&JsonValue::Int(0)));
        assert_eq!(
            set_obj.get("active_set_axes"),
            Some(&JsonValue::Array(vec![JsonValue::Str(
                "surface".to_string()
            )]))
        );
        let JsonValue::Array(sa) = set_obj.get("set_axes").unwrap() else {
            panic!("expected set_axes array");
        };
        assert_eq!(sa.len(), 1);

        // C ABI NULL and invalid UTF-8 inputs must return ok:false JSON without panicking.
        let null_ptr = unsafe { graphula_local_cell_json(std::ptr::null()) };
        assert!(!null_ptr.is_null());
        let null_resp = unsafe { CStr::from_ptr(null_ptr).to_string_lossy().into_owned() };
        unsafe { graphula_free_string(null_ptr) };
        assert!(matches!(
            parse_json(&null_resp).unwrap(),
            JsonValue::Object(m) if m.get("ok") == Some(&JsonValue::Bool(false))
        ));

        let bad_utf8: [u8; 3] = [0xff, 0xfe, 0x00];
        let utf8_ptr = unsafe { graphula_local_cell_json(bad_utf8.as_ptr() as *const c_char) };
        assert!(!utf8_ptr.is_null());
        let utf8_resp = unsafe { CStr::from_ptr(utf8_ptr).to_string_lossy().into_owned() };
        unsafe { graphula_free_string(utf8_ptr) };
        assert!(matches!(
            parse_json(&utf8_resp).unwrap(),
            JsonValue::Object(m) if m.get("ok") == Some(&JsonValue::Bool(false))
        ));

        // M12 §3.7: FFI eval and batch honor fired_only=true and reject non-boolean fired_only.
        let dc_json = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/derived-categorization.json"),
        )
        .unwrap();
        let ev_full = parse_json(&dispatch_eval(&format!(
            r#"{{"graph":{},"params":{{"anomaly_score":"20","trust_score":"80"}},"outputs":["derived_tags","verdict"]}}"#,
            dc_json
        )))
        .unwrap();
        let ev_sparse = parse_json(&dispatch_eval(&format!(
            r#"{{"graph":{},"params":{{"anomaly_score":"20","trust_score":"80"}},"outputs":["derived_tags","verdict"],"fired_only":true}}"#,
            dc_json
        )))
        .unwrap();
        let (JsonValue::Object(ef), JsonValue::Object(es)) = (ev_full, ev_sparse) else {
            panic!("expected objects");
        };
        assert_eq!(ef.get("outputs"), es.get("outputs"));
        let (JsonValue::Array(fb), JsonValue::Array(sb)) = (
            ef.get("active_branches").unwrap(),
            es.get("active_branches").unwrap(),
        ) else {
            panic!("expected arrays");
        };
        assert!(sb.len() < fb.len());
        assert!(!sb
            .iter()
            .any(|v| matches!(v, JsonValue::Str(s) if s.ends_with(":off"))));

        let batch_sparse = parse_json(&dispatch_batch(&format!(
            r#"{{"graph":{},"records":[{{"id":"r1","params":{{"anomaly_score":"20","trust_score":"80"}}}}],"outputs":["derived_tags"],"fired_only":true}}"#,
            dc_json
        )))
        .unwrap();
        assert!(matches!(
            batch_sparse,
            JsonValue::Object(ref m) if m.get("ok") == Some(&JsonValue::Bool(true))
        ));
        let batch_bad = parse_json(&dispatch_batch(&format!(
            r#"{{"graph":{},"records":[],"fired_only":"yes"}}"#,
            dc_json
        )))
        .unwrap();
        assert!(matches!(
            batch_bad,
            JsonValue::Object(ref m) if m.get("ok") == Some(&JsonValue::Bool(false))
        ));

        // M12 §3.5: FFI tune2d honors max_border_records and all_border_records and rejects conflicts.
        let bi_graph = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/brand-impersonation.json"),
        )
        .unwrap();
        let bi_jsonl = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/brand-impersonation-labeled.jsonl"),
        )
        .unwrap();
        let bi_jsonl_escaped = JsonValue::Str(bi_jsonl).to_compact_string();
        let t2d_cap = parse_json(&dispatch_tune2d(&format!(
            r#"{{"graph":{},"axis_x":"lexical_similarity","axis_y":"domain_age_days","output":"verdict","positive":"impersonation","objective":"precision","jsonl":{},"max_border_records":2}}"#,
            bi_graph, bi_jsonl_escaped
        )))
        .unwrap();
        let JsonValue::Object(t2d_map) = t2d_cap else {
            panic!("expected object");
        };
        assert_eq!(t2d_map.get("ok"), Some(&JsonValue::Bool(true)));
        assert_eq!(t2d_map.get("max_border_records"), Some(&JsonValue::Int(2)));
        let JsonValue::Object(br) = t2d_map.get("best_region").unwrap() else {
            panic!("expected best_region");
        };
        let JsonValue::Array(bnds) = br.get("boundaries").unwrap() else {
            panic!("expected boundaries");
        };
        assert!(!bnds.is_empty());
        for b in bnds {
            let JsonValue::Object(bm) = b else {
                panic!("expected boundary object");
            };
            let JsonValue::Int(cnt) = bm.get("changes_count").unwrap() else {
                panic!("expected changes_count");
            };
            let JsonValue::Array(ch) = bm.get("changes").unwrap() else {
                panic!("expected changes");
            };
            assert!(ch.len() <= 2 && *cnt as usize >= ch.len());
        }
        let t2d_conflict = parse_json(&dispatch_tune2d(&format!(
            r#"{{"graph":{},"axis_x":"lexical_similarity","axis_y":"domain_age_days","output":"verdict","positive":"impersonation","jsonl":{},"max_border_records":2,"all_border_records":true}}"#,
            bi_graph, bi_jsonl_escaped
        )))
        .unwrap();
        assert!(matches!(
            t2d_conflict,
            JsonValue::Object(ref m) if m.get("ok") == Some(&JsonValue::Bool(false))
        ));
    }
}
