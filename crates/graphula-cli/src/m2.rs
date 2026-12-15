use std::collections::BTreeMap;
use std::fs;

use graphula_core::{
    discretize_1d, discretize_2d, flip_1d, flip_2d, flip_set_axis, flip_set_json,
    format_human_rational, format_pct, optimize_1d, optimize_2d, render_atlas_1d_html,
    render_atlas_2d_3d_html, render_atlas_2d_html, set_transition_json, transition_1d,
    transition_set_axis, Constraint, FlipCandidate1D, FlipCandidate2D, FlipReport1D, FlipReport2D,
    FlipSetReport, OptDirection, OptimizeReport1D, OptimizeReport2D, OutputTransition, Point2D,
    RegimeOpt1D, RegimeOpt2D, ScalarValue, SetTransitionReport, StateInput, TransitionReport1D,
    DEFAULT_MAX_CELLS_2D, DEFAULT_MAX_SET_BITS,
};
use graphula_ir::{JsonValue, Outcome, Rational, ValueType, SCHEMA_V1};

use crate::{
    apply_circumstance_args, interval_to_json, load_graph, next_arg, outcome_formula_to_json,
    outcome_scalar_to_json, parse_kv, parse_kv_raw, parse_param_val, point2d_to_json,
    resolve_axis_bounds, set_to_json, CircArg,
};

pub fn cmd_optimize(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut objective: Option<(String, OptDirection)> = None;
    let mut raw_constraints: Vec<String> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--maximize" => {
                objective = Some((
                    next_arg(args, &mut i, "--maximize")?.to_string(),
                    OptDirection::Maximize,
                ));
            }
            "--minimize" => {
                objective = Some((
                    next_arg(args, &mut i, "--minimize")?.to_string(),
                    OptDirection::Minimize,
                ));
            }
            "--where" | "-w" => {
                raw_constraints.push(next_arg(args, &mut i, "--where")?.to_string());
            }
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "optimize requires <graph.json>".to_string())?;
    let axis = axis.ok_or_else(|| "optimize requires --axis <param>".to_string())?;
    let (objective, direction) = objective
        .ok_or_else(|| "optimize requires --maximize <node> or --minimize <node>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;
    let mut constraints = Vec::with_capacity(raw_constraints.len());
    for rc in &raw_constraints {
        constraints.push(Constraint::parse_for_graph(rc, &graph).map_err(|e| e.to_string())?);
    }

    let report = optimize_1d(
        &graph,
        &axis,
        lo,
        hi,
        &state,
        &objective,
        direction,
        &constraints,
        &outputs,
    )
    .map_err(|e| e.to_string())?;

    if json {
        outln!("{}", optimize1d_to_json(&report).to_pretty_string());
    } else {
        print_optimize1d(&report);
    }
    Ok(if report.best.is_some() { 0 } else { 2 })
}

pub fn cmd_optimize2d(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut axis_x: Option<String> = None;
    let mut min_x: Option<Rational> = None;
    let mut max_x: Option<Rational> = None;
    let mut axis_y: Option<String> = None;
    let mut min_y: Option<Rational> = None;
    let mut max_y: Option<Rational> = None;
    let mut max_cells: usize = DEFAULT_MAX_CELLS_2D;
    let mut objective: Option<(String, OptDirection)> = None;
    let mut raw_constraints: Vec<String> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--axis-x" => axis_x = Some(next_arg(args, &mut i, "--axis-x")?.to_string()),
            "--min-x" => {
                min_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-x" => {
                max_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--axis-y" => axis_y = Some(next_arg(args, &mut i, "--axis-y")?.to_string()),
            "--min-y" => {
                min_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-y" => {
                max_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-cells" => {
                max_cells = crate::parse_max_cells(
                    next_arg(args, &mut i, "--max-cells")?,
                    graphula_core::MAX_CELLS_CEILING,
                )?;
            }
            "--maximize" => {
                objective = Some((
                    next_arg(args, &mut i, "--maximize")?.to_string(),
                    OptDirection::Maximize,
                ));
            }
            "--minimize" => {
                objective = Some((
                    next_arg(args, &mut i, "--minimize")?.to_string(),
                    OptDirection::Minimize,
                ));
            }
            "--where" | "-w" => {
                raw_constraints.push(next_arg(args, &mut i, "--where")?.to_string());
            }
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "optimize2d requires <graph.json>".to_string())?;
    let axis_x = axis_x.ok_or_else(|| "optimize2d requires --axis-x <param>".to_string())?;
    let axis_y = axis_y.ok_or_else(|| "optimize2d requires --axis-y <param>".to_string())?;
    let (objective, direction) = objective
        .ok_or_else(|| "optimize2d requires --maximize <node> or --minimize <node>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let (x_lo, x_hi) = resolve_axis_bounds(&graph, &axis_x, min_x, max_x)?;
    let (y_lo, y_hi) = resolve_axis_bounds(&graph, &axis_y, min_y, max_y)?;
    let mut constraints = Vec::with_capacity(raw_constraints.len());
    for rc in &raw_constraints {
        constraints.push(Constraint::parse_for_graph(rc, &graph).map_err(|e| e.to_string())?);
    }

    let report = optimize_2d(
        &graph,
        &axis_x,
        x_lo,
        x_hi,
        &axis_y,
        y_lo,
        y_hi,
        &state,
        &objective,
        direction,
        &constraints,
        &outputs,
        max_cells,
    )
    .map_err(|e| e.to_string())?;

    if json {
        outln!("{}", optimize2d_to_json(&report).to_pretty_string());
    } else {
        print_optimize2d(&report);
    }
    Ok(if report.best.is_some() { 0 } else { 2 })
}

pub fn cmd_flip(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut at_val: Option<Rational> = None;
    let mut step_val: Option<Rational> = None;
    let mut raw_targets: Vec<String> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--at" => {
                at_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--at")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--step" => {
                step_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--step")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--target" | "-t" => raw_targets.push(next_arg(args, &mut i, "--target")?.to_string()),
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "flip requires <graph.json>".to_string())?;
    let axis = axis.ok_or_else(|| "flip requires --axis <param|set_circumstance>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let mut targets = Vec::with_capacity(raw_targets.len());
    for rt in &raw_targets {
        targets.push(Constraint::parse_for_graph(rt, &graph).map_err(|e| e.to_string())?);
    }
    if graph.circumstance_def(&axis).is_some_and(|c| c.is_set()) {
        if at_val.is_some() || min_val.is_some() || max_val.is_some() || step_val.is_some() {
            return Err(format!(
                "--at/--min/--max/--step do not apply to set-circumstance flip axis '{}'; pass the starting set via --circumstance",
                axis
            ));
        }
        let report = flip_set_axis(
            &graph,
            &axis,
            &state,
            &targets,
            &outputs,
            DEFAULT_MAX_SET_BITS,
        )
        .map_err(|e| e.to_string())?;
        if json {
            outln!("{}", flip_set_json(&report).to_pretty_string());
        } else {
            print_flip_set(&report);
        }
        return Ok(if report.best.is_some() { 0 } else { 2 });
    }
    let start_at = at_val.ok_or_else(|| "flip requires --at <val>".to_string())?;
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;

    let report = flip_1d(
        &graph, &axis, lo, hi, start_at, &state, &targets, &outputs, step_val,
    )
    .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", flip1d_to_json(&report).to_pretty_string());
    } else {
        print_flip1d(&report);
    }
    Ok(if report.best.is_some() { 0 } else { 2 })
}

pub fn cmd_flip2d(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut axis_x: Option<String> = None;
    let mut min_x: Option<Rational> = None;
    let mut max_x: Option<Rational> = None;
    let mut axis_y: Option<String> = None;
    let mut min_y: Option<Rational> = None;
    let mut max_y: Option<Rational> = None;
    let mut at_x: Option<Rational> = None;
    let mut at_y: Option<Rational> = None;
    let mut weight_x = Rational::ONE;
    let mut weight_y = Rational::ONE;
    let mut step_val: Option<Rational> = None;
    let mut max_cells: usize = DEFAULT_MAX_CELLS_2D;
    let mut raw_targets: Vec<String> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--axis-x" => axis_x = Some(next_arg(args, &mut i, "--axis-x")?.to_string()),
            "--min-x" => {
                min_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-x" => {
                max_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--axis-y" => axis_y = Some(next_arg(args, &mut i, "--axis-y")?.to_string()),
            "--min-y" => {
                min_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-y" => {
                max_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--at-x" => {
                at_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--at-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--at-y" => {
                at_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--at-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--weight-x" => {
                weight_x = Rational::parse_exact(next_arg(args, &mut i, "--weight-x")?)
                    .map_err(|e| e.to_string())?;
            }
            "--weight-y" => {
                weight_y = Rational::parse_exact(next_arg(args, &mut i, "--weight-y")?)
                    .map_err(|e| e.to_string())?;
            }
            "--step" => {
                step_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--step")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-cells" => {
                max_cells = crate::parse_max_cells(
                    next_arg(args, &mut i, "--max-cells")?,
                    graphula_core::MAX_CELLS_CEILING,
                )?;
            }
            "--target" | "-t" => raw_targets.push(next_arg(args, &mut i, "--target")?.to_string()),
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "flip2d requires <graph.json>".to_string())?;
    let axis_x = axis_x.ok_or_else(|| "flip2d requires --axis-x <param>".to_string())?;
    let axis_y = axis_y.ok_or_else(|| "flip2d requires --axis-y <param>".to_string())?;
    let start_at = Point2D {
        x: at_x.ok_or_else(|| "flip2d requires --at-x <val>".to_string())?,
        y: at_y.ok_or_else(|| "flip2d requires --at-y <val>".to_string())?,
    };
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let (x_lo, x_hi) = resolve_axis_bounds(&graph, &axis_x, min_x, max_x)?;
    let (y_lo, y_hi) = resolve_axis_bounds(&graph, &axis_y, min_y, max_y)?;
    let mut targets = Vec::with_capacity(raw_targets.len());
    for rt in &raw_targets {
        targets.push(Constraint::parse_for_graph(rt, &graph).map_err(|e| e.to_string())?);
    }

    let report = flip_2d(
        &graph, &axis_x, x_lo, x_hi, &axis_y, y_lo, y_hi, start_at, weight_x, weight_y, &state,
        &targets, &outputs, max_cells, step_val,
    )
    .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", flip2d_to_json(&report).to_pretty_string());
    } else {
        print_flip2d(&report);
    }
    Ok(if report.best.is_some() { 0 } else { 2 })
}

pub fn cmd_transition(args: &[String]) -> Result<(), String> {
    let mut path_a: Option<String> = None;
    let mut path_b: Option<String> = None;
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut state_a = StateInput::default();
    let mut state_b = StateInput::default();
    let mut raw_circs_a: Vec<CircArg> = Vec::new();
    let mut raw_circs_b: Vec<CircArg> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs_a.push(CircArg::Raw(k.clone(), v.clone()));
                raw_circs_b.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs_a.push(CircArg::Json(k.clone(), v.clone()));
                raw_circs_b.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                let parsed = parse_param_val(&v)?;
                state_a.params.insert(k.clone(), parsed);
                state_b.params.insert(k, parsed);
            }
            "--a-circumstance" => {
                let (k, v) = parse_kv(
                    next_arg(args, &mut i, "--a-circumstance")?,
                    "--a-circumstance",
                )?;
                raw_circs_a.push(CircArg::Raw(k, v));
            }
            "--a-circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--a-circumstance-json")?,
                    "--a-circumstance-json",
                )?;
                raw_circs_a.push(CircArg::Json(k, v));
            }
            "--a-param" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--a-param")?, "--a-param")?;
                state_a.params.insert(k, parse_param_val(&v)?);
            }
            "--b-circumstance" => {
                let (k, v) = parse_kv(
                    next_arg(args, &mut i, "--b-circumstance")?,
                    "--b-circumstance",
                )?;
                raw_circs_b.push(CircArg::Raw(k, v));
            }
            "--b-circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--b-circumstance-json")?,
                    "--b-circumstance-json",
                )?;
                raw_circs_b.push(CircArg::Json(k, v));
            }
            "--b-param" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--b-param")?, "--b-param")?;
                state_b.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => {
                state_a.strict_missing = true;
                state_b.strict_missing = true;
            }
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path_a.is_none() {
                    path_a = Some(a.to_string());
                } else if path_b.is_none() {
                    path_b = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path_a =
        path_a.ok_or_else(|| "transition requires <graph_a.json> <graph_b.json>".to_string())?;
    let path_b =
        path_b.ok_or_else(|| "transition requires <graph_a.json> <graph_b.json>".to_string())?;
    let axis =
        axis.ok_or_else(|| "transition requires --axis <param|set_circumstance>".to_string())?;
    let graph_a = load_graph(&path_a)?;
    let graph_b = load_graph(&path_b)?;
    apply_circumstance_args(&graph_a, &mut state_a, &raw_circs_a)?;
    apply_circumstance_args(&graph_b, &mut state_b, &raw_circs_b)?;
    if graph_a.circumstance_def(&axis).is_some_and(|c| c.is_set())
        || graph_b.circumstance_def(&axis).is_some_and(|c| c.is_set())
    {
        if min_val.is_some() || max_val.is_some() {
            return Err(format!(
                "--min/--max do not apply to discrete set-circumstance transition axis '{}'",
                axis
            ));
        }
        let report = transition_set_axis(
            &graph_a,
            &graph_b,
            &axis,
            &state_a,
            &state_b,
            &outputs,
            DEFAULT_MAX_SET_BITS,
        )
        .map_err(|e| e.to_string())?;
        if json {
            outln!("{}", set_transition_json(&report).to_pretty_string());
        } else {
            print_set_transition(&report);
        }
        return Ok(());
    }
    let (lo, hi) = resolve_axis_bounds(&graph_a, &axis, min_val, max_val)?;
    let report = transition_1d(
        &graph_a, &graph_b, &axis, lo, hi, &state_a, &state_b, &outputs,
    )
    .map_err(|e| e.to_string())?;
    if json {
        outln!("{}", transition1d_to_json(&report).to_pretty_string());
    } else {
        print_transition1d(&report);
    }
    Ok(())
}

pub fn cmd_export_html(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut axis_x: Option<String> = None;
    let mut min_x: Option<Rational> = None;
    let mut max_x: Option<Rational> = None;
    let mut axis_y: Option<String> = None;
    let mut min_y: Option<Rational> = None;
    let mut max_y: Option<Rational> = None;
    let mut max_cells: usize = DEFAULT_MAX_CELLS_2D;
    let mut objective: Option<(String, OptDirection)> = None;
    let mut raw_constraints: Vec<String> = Vec::new();
    let mut flip_at_x: Option<Rational> = None;
    let mut flip_at_y: Option<Rational> = None;
    let mut flip_weight_x = Rational::ONE;
    let mut flip_weight_y = Rational::ONE;
    let mut flip_step: Option<Rational> = None;
    let mut raw_targets: Vec<String> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut three_d = false;
    let mut z_output: Option<String> = None;
    let mut out_file: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--axis" => axis = Some(next_arg(args, &mut i, "--axis")?.to_string()),
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--axis-x" => axis_x = Some(next_arg(args, &mut i, "--axis-x")?.to_string()),
            "--min-x" => {
                min_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-x" => {
                max_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--axis-y" => axis_y = Some(next_arg(args, &mut i, "--axis-y")?.to_string()),
            "--min-y" => {
                min_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-y" => {
                max_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--max-cells" => {
                max_cells = crate::parse_max_cells(
                    next_arg(args, &mut i, "--max-cells")?,
                    graphula_core::MAX_CELLS_CEILING,
                )?;
            }
            "--maximize" => {
                objective = Some((
                    next_arg(args, &mut i, "--maximize")?.to_string(),
                    OptDirection::Maximize,
                ));
            }
            "--minimize" => {
                objective = Some((
                    next_arg(args, &mut i, "--minimize")?.to_string(),
                    OptDirection::Minimize,
                ));
            }
            "--where" | "-w" => {
                raw_constraints.push(next_arg(args, &mut i, "--where")?.to_string());
            }
            "--flip-at-x" => {
                flip_at_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--flip-at-x")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--flip-at-y" => {
                flip_at_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--flip-at-y")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--weight-x" => {
                flip_weight_x = Rational::parse_exact(next_arg(args, &mut i, "--weight-x")?)
                    .map_err(|e| e.to_string())?;
            }
            "--weight-y" => {
                flip_weight_y = Rational::parse_exact(next_arg(args, &mut i, "--weight-y")?)
                    .map_err(|e| e.to_string())?;
            }
            "--step" => {
                flip_step = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--step")?)
                        .map_err(|e| e.to_string())?,
                )
            }
            "--target" | "-t" => raw_targets.push(next_arg(args, &mut i, "--target")?.to_string()),
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                raw_circs.push(CircArg::Raw(k, v));
            }
            "--circumstance-json" => {
                let (k, v) = parse_kv_raw(
                    next_arg(args, &mut i, "--circumstance-json")?,
                    "--circumstance-json",
                )?;
                raw_circs.push(CircArg::Json(k, v));
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
            "--strict-missing" => state.strict_missing = true,
            "--3d" => three_d = true,
            "--z-output" => z_output = Some(next_arg(args, &mut i, "--z-output")?.to_string()),
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--out" => out_file = Some(next_arg(args, &mut i, "--out")?.to_string()),
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path.is_none() {
                    path = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path = path.ok_or_else(|| "export-html requires <graph.json>".to_string())?;
    if z_output.is_some() && !three_d {
        return Err("--z-output requires --3d".to_string());
    }
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    if let Some(ref z_node) = z_output {
        let ndef = graph
            .node_def(z_node)
            .ok_or_else(|| format!("unknown --z-output node '{}'", z_node))?;
        if matches!(ndef.value_type, ValueType::Sym | ValueType::Set) {
            return Err(format!(
                "--z-output '{}' has non-numeric type ({:?}); expected a numeric node",
                z_node, ndef.value_type
            ));
        }
        if !outputs.is_empty() && !outputs.contains(z_node) {
            outputs.push(z_node.clone());
        }
    }
    let mut constraints = Vec::with_capacity(raw_constraints.len());
    for rc in &raw_constraints {
        constraints.push(Constraint::parse_for_graph(rc, &graph).map_err(|e| e.to_string())?);
    }
    let mut targets = Vec::with_capacity(raw_targets.len());
    for rt in &raw_targets {
        targets.push(Constraint::parse_for_graph(rt, &graph).map_err(|e| e.to_string())?);
    }

    let html = if let (Some(ax), Some(ay)) = (axis_x, axis_y) {
        let (x_lo, x_hi) = resolve_axis_bounds(&graph, &ax, min_x, max_x)?;
        let (y_lo, y_hi) = resolve_axis_bounds(&graph, &ay, min_y, max_y)?;
        let atlas = discretize_2d(
            &graph, &ax, x_lo, x_hi, &ay, y_lo, y_hi, &state, &outputs, max_cells,
        )
        .map_err(|e| e.to_string())?;
        let opt = match &objective {
            Some((obj, dir)) => Some(
                optimize_2d(
                    &graph,
                    &ax,
                    x_lo,
                    x_hi,
                    &ay,
                    y_lo,
                    y_hi,
                    &state,
                    obj,
                    *dir,
                    &constraints,
                    &outputs,
                    max_cells,
                )
                .map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        let flip = match (flip_at_x, flip_at_y) {
            (Some(fx), Some(fy)) if !targets.is_empty() => Some(
                flip_2d(
                    &graph,
                    &ax,
                    x_lo,
                    x_hi,
                    &ay,
                    y_lo,
                    y_hi,
                    Point2D { x: fx, y: fy },
                    flip_weight_x,
                    flip_weight_y,
                    &state,
                    &targets,
                    &outputs,
                    max_cells,
                    flip_step,
                )
                .map_err(|e| e.to_string())?,
            ),
            _ => None,
        };
        if three_d {
            render_atlas_2d_3d_html(&atlas, z_output.as_deref(), opt.as_ref(), flip.as_ref())
        } else {
            render_atlas_2d_html(&atlas, opt.as_ref(), flip.as_ref())
        }
    } else if let Some(ax) = axis {
        if three_d {
            return Err("--3d requires 2D mode (--axis-x and --axis-y)".to_string());
        }
        let (lo, hi) = resolve_axis_bounds(&graph, &ax, min_val, max_val)?;
        let atlas =
            discretize_1d(&graph, &ax, lo, hi, &state, &outputs).map_err(|e| e.to_string())?;
        let opt = match &objective {
            Some((obj, dir)) => Some(
                optimize_1d(
                    &graph,
                    &ax,
                    lo,
                    hi,
                    &state,
                    obj,
                    *dir,
                    &constraints,
                    &outputs,
                )
                .map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        render_atlas_1d_html(&atlas, opt.as_ref())
    } else {
        return Err(
            "export-html requires --axis <name> (1D) or --axis-x <x> --axis-y <y> (2D)".to_string(),
        );
    };

    if let Some(dest) = out_file {
        fs::write(&dest, &html).map_err(|e| format!("failed to write '{}': {}", dest, e))?;
    } else {
        out!("{}", html);
    }
    Ok(())
}

// --- JSON Serializers ---

fn regime_opt1d_to_json(r: &RegimeOpt1D, axis: &str) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "regime_index".to_string(),
        JsonValue::Int(r.regime_index as i128),
    );
    m.insert(
        "feasible_interval".to_string(),
        interval_to_json(r.feasible_interval),
    );
    m.insert(
        "optimal_at".to_string(),
        JsonValue::Str(r.optimal_at.to_exact_string()),
    );
    m.insert(
        "objective_value".to_string(),
        JsonValue::Str(r.objective_value.to_exact_string()),
    );
    m.insert("attained".to_string(), JsonValue::Bool(r.attained));
    m.insert("plateau".to_string(), JsonValue::Bool(r.plateau));
    m.insert(
        "formula".to_string(),
        JsonValue::Str(r.formula.to_formula_string(axis)),
    );
    m.insert(
        "outputs".to_string(),
        JsonValue::Object(
            r.outputs_at_optimum
                .iter()
                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                .collect(),
        ),
    );
    m.insert(
        "active_branches".to_string(),
        set_to_json(&r.active_branches),
    );
    m.insert("citations".to_string(), set_to_json(&r.citations));
    JsonValue::Object(m)
}

fn optimize1d_to_json(rep: &OptimizeReport1D) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
    root.insert("axis".to_string(), JsonValue::Str(rep.axis.clone()));
    root.insert(
        "objective".to_string(),
        JsonValue::Str(rep.objective.clone()),
    );
    root.insert(
        "direction".to_string(),
        JsonValue::Str(rep.direction.as_str().to_string()),
    );
    root.insert(
        "constraints".to_string(),
        JsonValue::Array(
            rep.constraints
                .iter()
                .map(|c| JsonValue::Str(c.to_expr_string()))
                .collect(),
        ),
    );
    root.insert(
        "total_regimes".to_string(),
        JsonValue::Int(rep.total_regimes as i128),
    );
    root.insert(
        "feasible_regimes".to_string(),
        JsonValue::Int(rep.feasible_regimes as i128),
    );
    root.insert(
        "infeasible_regimes".to_string(),
        JsonValue::Int(rep.infeasible_regimes as i128),
    );
    root.insert(
        "best".to_string(),
        match &rep.best {
            Some(b) => regime_opt1d_to_json(b, &rep.axis),
            None => JsonValue::Null,
        },
    );
    root.insert(
        "per_regime".to_string(),
        JsonValue::Array(
            rep.per_regime
                .iter()
                .map(|r| regime_opt1d_to_json(r, &rep.axis))
                .collect(),
        ),
    );
    JsonValue::Object(root)
}

fn regime_opt2d_to_json(r: &RegimeOpt2D, ax: &str, ay: &str) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "regime_index".to_string(),
        JsonValue::Int(r.regime_index as i128),
    );
    m.insert(
        "feasible_vertices".to_string(),
        JsonValue::Array(
            r.feasible_vertices
                .iter()
                .copied()
                .map(point2d_to_json)
                .collect(),
        ),
    );
    m.insert("optimal_at".to_string(), point2d_to_json(r.optimal_at));
    m.insert(
        "objective_value".to_string(),
        JsonValue::Str(r.objective_value.to_exact_string()),
    );
    m.insert("attained".to_string(), JsonValue::Bool(r.attained));
    m.insert(
        "formula".to_string(),
        JsonValue::Str(r.formula.to_formula_string(ax, ay)),
    );
    m.insert(
        "outputs".to_string(),
        JsonValue::Object(
            r.outputs_at_optimum
                .iter()
                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                .collect(),
        ),
    );
    m.insert(
        "active_branches".to_string(),
        set_to_json(&r.active_branches),
    );
    m.insert("citations".to_string(), set_to_json(&r.citations));
    JsonValue::Object(m)
}

fn optimize2d_to_json(rep: &OptimizeReport2D) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
    root.insert("axis_x".to_string(), JsonValue::Str(rep.axis_x.clone()));
    root.insert("axis_y".to_string(), JsonValue::Str(rep.axis_y.clone()));
    root.insert(
        "objective".to_string(),
        JsonValue::Str(rep.objective.clone()),
    );
    root.insert(
        "direction".to_string(),
        JsonValue::Str(rep.direction.as_str().to_string()),
    );
    root.insert(
        "constraints".to_string(),
        JsonValue::Array(
            rep.constraints
                .iter()
                .map(|c| JsonValue::Str(c.to_expr_string()))
                .collect(),
        ),
    );
    root.insert(
        "total_regimes".to_string(),
        JsonValue::Int(rep.total_regimes as i128),
    );
    root.insert(
        "feasible_regimes".to_string(),
        JsonValue::Int(rep.feasible_regimes as i128),
    );
    root.insert(
        "infeasible_regimes".to_string(),
        JsonValue::Int(rep.infeasible_regimes as i128),
    );
    root.insert(
        "best".to_string(),
        match &rep.best {
            Some(b) => regime_opt2d_to_json(b, &rep.axis_x, &rep.axis_y),
            None => JsonValue::Null,
        },
    );
    root.insert(
        "per_regime".to_string(),
        JsonValue::Array(
            rep.per_regime
                .iter()
                .map(|r| regime_opt2d_to_json(r, &rep.axis_x, &rep.axis_y))
                .collect(),
        ),
    );
    JsonValue::Object(root)
}

fn flip_cand1d_to_json(c: &FlipCandidate1D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "regime_index".to_string(),
        JsonValue::Int(c.regime_index as i128),
    );
    m.insert(
        "target_at".to_string(),
        JsonValue::Str(c.target_at.to_exact_string()),
    );
    m.insert(
        "delta".to_string(),
        JsonValue::Str(c.delta.to_exact_string()),
    );
    m.insert(
        "distance".to_string(),
        JsonValue::Str(c.distance.to_exact_string()),
    );
    m.insert("attained".to_string(), JsonValue::Bool(c.attained));
    m.insert(
        "actionable".to_string(),
        match &c.actionable {
            None => JsonValue::Null,
            Some(act) => {
                let mut am = BTreeMap::new();
                am.insert(
                    "step".to_string(),
                    JsonValue::Str(act.step.to_exact_string()),
                );
                am.insert(
                    "target_at".to_string(),
                    JsonValue::Str(act.target_at.to_exact_string()),
                );
                am.insert(
                    "delta".to_string(),
                    JsonValue::Str(act.delta.to_exact_string()),
                );
                am.insert(
                    "distance".to_string(),
                    JsonValue::Str(act.distance.to_exact_string()),
                );
                am.insert(
                    "outputs".to_string(),
                    JsonValue::Object(
                        act.outputs_at_target
                            .iter()
                            .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                            .collect(),
                    ),
                );
                JsonValue::Object(am)
            }
        },
    );
    m.insert(
        "outputs".to_string(),
        JsonValue::Object(
            c.outputs_at_target
                .iter()
                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                .collect(),
        ),
    );
    m.insert(
        "active_branches".to_string(),
        set_to_json(&c.active_branches),
    );
    m.insert("citations".to_string(), set_to_json(&c.citations));
    JsonValue::Object(m)
}

fn flip1d_to_json(rep: &FlipReport1D) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
    root.insert("axis".to_string(), JsonValue::Str(rep.axis.clone()));
    root.insert(
        "start_at".to_string(),
        JsonValue::Str(rep.start_at.to_exact_string()),
    );
    root.insert(
        "already_satisfied".to_string(),
        JsonValue::Bool(rep.already_satisfied),
    );
    root.insert(
        "targets".to_string(),
        JsonValue::Array(
            rep.targets
                .iter()
                .map(|t| JsonValue::Str(t.to_expr_string()))
                .collect(),
        ),
    );
    root.insert(
        "best".to_string(),
        match &rep.best {
            Some(b) => flip_cand1d_to_json(b),
            None => JsonValue::Null,
        },
    );
    root.insert(
        "candidates".to_string(),
        JsonValue::Array(rep.candidates.iter().map(flip_cand1d_to_json).collect()),
    );
    JsonValue::Object(root)
}

fn flip_cand2d_to_json(c: &FlipCandidate2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "regime_index".to_string(),
        JsonValue::Int(c.regime_index as i128),
    );
    m.insert("target_at".to_string(), point2d_to_json(c.target_at));
    m.insert(
        "delta_x".to_string(),
        JsonValue::Str(c.delta_x.to_exact_string()),
    );
    m.insert(
        "delta_y".to_string(),
        JsonValue::Str(c.delta_y.to_exact_string()),
    );
    m.insert(
        "weighted_l1_distance".to_string(),
        JsonValue::Str(c.weighted_l1_distance.to_exact_string()),
    );
    m.insert("attained".to_string(), JsonValue::Bool(c.attained));
    m.insert(
        "actionable".to_string(),
        match &c.actionable {
            None => JsonValue::Null,
            Some(act) => {
                let mut am = BTreeMap::new();
                am.insert(
                    "step".to_string(),
                    JsonValue::Str(act.step.to_exact_string()),
                );
                am.insert("target_at".to_string(), point2d_to_json(act.target_at));
                am.insert(
                    "delta_x".to_string(),
                    JsonValue::Str(act.delta_x.to_exact_string()),
                );
                am.insert(
                    "delta_y".to_string(),
                    JsonValue::Str(act.delta_y.to_exact_string()),
                );
                am.insert(
                    "weighted_l1_distance".to_string(),
                    JsonValue::Str(act.weighted_l1_distance.to_exact_string()),
                );
                am.insert(
                    "outputs".to_string(),
                    JsonValue::Object(
                        act.outputs_at_target
                            .iter()
                            .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                            .collect(),
                    ),
                );
                JsonValue::Object(am)
            }
        },
    );
    m.insert(
        "outputs".to_string(),
        JsonValue::Object(
            c.outputs_at_target
                .iter()
                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                .collect(),
        ),
    );
    m.insert(
        "active_branches".to_string(),
        set_to_json(&c.active_branches),
    );
    m.insert("citations".to_string(), set_to_json(&c.citations));
    JsonValue::Object(m)
}

fn flip2d_to_json(rep: &FlipReport2D) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
    root.insert("axis_x".to_string(), JsonValue::Str(rep.axis_x.clone()));
    root.insert("axis_y".to_string(), JsonValue::Str(rep.axis_y.clone()));
    root.insert("start_at".to_string(), point2d_to_json(rep.start_at));
    root.insert(
        "weight_x".to_string(),
        JsonValue::Str(rep.weight_x.to_exact_string()),
    );
    root.insert(
        "weight_y".to_string(),
        JsonValue::Str(rep.weight_y.to_exact_string()),
    );
    root.insert(
        "already_satisfied".to_string(),
        JsonValue::Bool(rep.already_satisfied),
    );
    root.insert(
        "targets".to_string(),
        JsonValue::Array(
            rep.targets
                .iter()
                .map(|t| JsonValue::Str(t.to_expr_string()))
                .collect(),
        ),
    );
    root.insert(
        "best".to_string(),
        match &rep.best {
            Some(b) => flip_cand2d_to_json(b),
            None => JsonValue::Null,
        },
    );
    root.insert(
        "candidates".to_string(),
        JsonValue::Array(rep.candidates.iter().map(flip_cand2d_to_json).collect()),
    );
    JsonValue::Object(root)
}

fn transition1d_to_json(rep: &TransitionReport1D) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert(
        "graph_a_id".to_string(),
        JsonValue::Str(rep.graph_a_id.clone()),
    );
    root.insert(
        "graph_b_id".to_string(),
        JsonValue::Str(rep.graph_b_id.clone()),
    );
    root.insert("axis".to_string(), JsonValue::Str(rep.axis.clone()));
    root.insert(
        "changed_segments".to_string(),
        JsonValue::Int(rep.changed_segments as i128),
    );
    root.insert(
        "changed_domain_fraction".to_string(),
        JsonValue::Str(rep.changed_domain_fraction.to_exact_string()),
    );
    let max_divs = rep
        .max_numeric_divergences
        .iter()
        .map(|(k, d)| {
            let mut m = BTreeMap::new();
            m.insert("at".to_string(), JsonValue::Str(d.at.to_exact_string()));
            m.insert(
                "delta".to_string(),
                JsonValue::Str(d.delta.to_exact_string()),
            );
            m.insert(
                "abs_delta".to_string(),
                JsonValue::Str(d.abs_delta.to_exact_string()),
            );
            (k.clone(), JsonValue::Object(m))
        })
        .collect();
    root.insert(
        "max_numeric_divergences".to_string(),
        JsonValue::Object(max_divs),
    );
    root.insert(
        "sym_flip_fractions".to_string(),
        JsonValue::Object(
            rep.sym_flip_fractions
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    let segs = rep
        .segments
        .iter()
        .map(|s| {
            let mut sm = BTreeMap::new();
            sm.insert("index".to_string(), JsonValue::Int(s.index as i128));
            sm.insert("interval".to_string(), interval_to_json(s.interval));
            sm.insert("regime_a".to_string(), JsonValue::Int(s.regime_a as i128));
            sm.insert("regime_b".to_string(), JsonValue::Int(s.regime_b as i128));
            sm.insert("any_change".to_string(), JsonValue::Bool(s.any_change));
            let mut outs = BTreeMap::new();
            for (oid, tr) in &s.outputs {
                let mut om = BTreeMap::new();
                match tr {
                    OutputTransition::NumDelta {
                        delta_formula,
                        delta_at_lo,
                        delta_at_hi,
                        changed,
                        ..
                    } => {
                        om.insert("kind".to_string(), JsonValue::Str("num_delta".to_string()));
                        om.insert("changed".to_string(), JsonValue::Bool(*changed));
                        om.insert(
                            "delta_expr".to_string(),
                            JsonValue::Str(delta_formula.to_formula_string(&rep.axis)),
                        );
                        om.insert(
                            "delta_slope".to_string(),
                            JsonValue::Str(delta_formula.slope.to_exact_string()),
                        );
                        om.insert(
                            "delta_at_lo".to_string(),
                            JsonValue::Str(delta_at_lo.to_exact_string()),
                        );
                        om.insert(
                            "delta_at_hi".to_string(),
                            JsonValue::Str(delta_at_hi.to_exact_string()),
                        );
                    }
                    OutputTransition::SymTransition { from, to, flipped } => {
                        om.insert(
                            "kind".to_string(),
                            JsonValue::Str("sym_transition".to_string()),
                        );
                        om.insert("from".to_string(), JsonValue::Str(from.clone()));
                        om.insert("to".to_string(), JsonValue::Str(to.clone()));
                        om.insert("flipped".to_string(), JsonValue::Bool(*flipped));
                    }
                    OutputTransition::SetTransition {
                        added,
                        removed,
                        changed,
                        ..
                    } => {
                        om.insert(
                            "kind".to_string(),
                            JsonValue::Str("set_transition".to_string()),
                        );
                        om.insert("changed".to_string(), JsonValue::Bool(*changed));
                        om.insert("added".to_string(), set_to_json(added));
                        om.insert("removed".to_string(), set_to_json(removed));
                    }
                    OutputTransition::StatusChange { from, to, changed } => {
                        om.insert(
                            "kind".to_string(),
                            JsonValue::Str("status_change".to_string()),
                        );
                        om.insert("changed".to_string(), JsonValue::Bool(*changed));
                        om.insert("from".to_string(), outcome_formula_to_json(from, &rep.axis));
                        om.insert("to".to_string(), outcome_formula_to_json(to, &rep.axis));
                    }
                }
                outs.insert(oid.clone(), JsonValue::Object(om));
            }
            sm.insert("outputs".to_string(), JsonValue::Object(outs));
            JsonValue::Object(sm)
        })
        .collect();
    root.insert("segments".to_string(), JsonValue::Array(segs));
    JsonValue::Object(root)
}

// --- Human-Readable Printers ---

fn fmt_outcome_human(v: &Outcome<ScalarValue>) -> String {
    match v {
        Outcome::Determined(ScalarValue::Num(r)) => format_human_rational(*r),
        other => other.to_string(),
    }
}

fn print_optimize1d(rep: &OptimizeReport1D) {
    outln!(
        "Graphula Exact Lever Optimizer — {} ({} {} over {} in [{}, {}])",
        rep.graph_id,
        rep.direction.as_str(),
        rep.objective,
        rep.axis,
        rep.lo,
        rep.hi
    );
    if !rep.constraints.is_empty() {
        let cs: Vec<String> = rep.constraints.iter().map(|c| c.to_expr_string()).collect();
        outln!("Constraints: {}", cs.join(" AND "));
    }
    outln!(
        "Regimes: {} feasible / {} total ({} infeasible)\n",
        rep.feasible_regimes,
        rep.total_regimes,
        rep.infeasible_regimes
    );
    match &rep.best {
        None => outln!("No feasible regime satisfies all constraints."),
        Some(b) => {
            outln!(
                "Global Optimum: {} = {}  =>  {} = {}  (Regime #{}, attained: {}{})",
                rep.axis,
                format_human_rational(b.optimal_at),
                rep.objective,
                format_human_rational(b.objective_value),
                b.regime_index,
                b.attained,
                if b.plateau { ", plateau" } else { "" }
            );
            for (oid, v) in &b.outputs_at_optimum {
                outln!("  {:24} = {}", oid, fmt_outcome_human(v));
            }
            outln!("\nPer-regime ranking:");
            for r in &rep.per_regime {
                outln!(
                    "  R{:<2} {:<24} @ {} => {} = {} (attained: {})",
                    r.regime_index,
                    r.feasible_interval.to_notation(),
                    format_human_rational(r.optimal_at),
                    rep.objective,
                    format_human_rational(r.objective_value),
                    r.attained
                );
            }
        }
    }
}

fn print_optimize2d(rep: &OptimizeReport2D) {
    outln!(
        "Graphula 2D Exact Optimizer — {} ({} {} over {} x {})",
        rep.graph_id,
        rep.direction.as_str(),
        rep.objective,
        rep.axis_x,
        rep.axis_y
    );
    outln!(
        "Regimes: {} feasible / {} total ({} infeasible)\n",
        rep.feasible_regimes,
        rep.total_regimes,
        rep.infeasible_regimes
    );
    match &rep.best {
        None => outln!("No feasible 2D regime satisfies all constraints."),
        Some(b) => {
            outln!(
                "Global Optimum: ({}={}, {}={})  =>  {} = {}  (Regime #{}, attained: {})",
                rep.axis_x,
                format_human_rational(b.optimal_at.x),
                rep.axis_y,
                format_human_rational(b.optimal_at.y),
                rep.objective,
                format_human_rational(b.objective_value),
                b.regime_index,
                b.attained
            );
            for (oid, v) in &b.outputs_at_optimum {
                outln!("  {:24} = {}", oid, fmt_outcome_human(v));
            }
        }
    }
}

fn print_flip1d(rep: &FlipReport1D) {
    outln!(
        "Graphula Minimal-Perturbation Counterfactual — {} (axis {} in [{}, {}], start={})",
        rep.graph_id,
        rep.axis,
        rep.lo,
        rep.hi,
        format_human_rational(rep.start_at)
    );
    match &rep.best {
        None => outln!("No reachable regime in range satisfies target constraints."),
        Some(b) => {
            outln!(
                "Nearest flip: {} = {} (Δ = {}, |Δ| = {}, Regime #{}, attained: {})",
                rep.axis,
                format_human_rational(b.target_at),
                format_human_rational(b.delta),
                format_human_rational(b.distance),
                b.regime_index,
                b.attained
            );
            for (oid, v) in &b.outputs_at_target {
                outln!("  {:24} = {}", oid, fmt_outcome_human(v));
            }
            if let Some(act) = &b.actionable {
                outln!(
                    "Verified actionable point (step={}): {} = {} (Δ = {}, |Δ| = {})",
                    act.step,
                    rep.axis,
                    format_human_rational(act.target_at),
                    format_human_rational(act.delta),
                    format_human_rational(act.distance)
                );
                for (oid, v) in &act.outputs_at_target {
                    outln!("  {:24} = {}", oid, fmt_outcome_human(v));
                }
            }
        }
    }
}

fn print_flip2d(rep: &FlipReport2D) {
    outln!(
        "Graphula 2D Exact L1 Counterfactual — {} (start=({}, {}), weights=({}, {}))",
        rep.graph_id,
        format_human_rational(rep.start_at.x),
        format_human_rational(rep.start_at.y),
        rep.weight_x,
        rep.weight_y
    );
    match &rep.best {
        None => outln!("No reachable 2D regime in range satisfies target constraints."),
        Some(b) => {
            outln!(
                "Nearest weighted L1 flip: ({}={}, {}={})  Δ=({}, {})  L1={}  (Regime #{}, attained: {})",
                rep.axis_x,
                format_human_rational(b.target_at.x),
                rep.axis_y,
                format_human_rational(b.target_at.y),
                format_human_rational(b.delta_x),
                format_human_rational(b.delta_y),
                format_human_rational(b.weighted_l1_distance),
                b.regime_index,
                b.attained
            );
            for (oid, v) in &b.outputs_at_target {
                outln!("  {:24} = {}", oid, fmt_outcome_human(v));
            }
            if let Some(act) = &b.actionable {
                outln!(
                    "Verified actionable point (step={}): ({}={}, {}={})  Δ=({}, {})  L1={}",
                    act.step,
                    rep.axis_x,
                    format_human_rational(act.target_at.x),
                    rep.axis_y,
                    format_human_rational(act.target_at.y),
                    format_human_rational(act.delta_x),
                    format_human_rational(act.delta_y),
                    format_human_rational(act.weighted_l1_distance)
                );
                for (oid, v) in &act.outputs_at_target {
                    outln!("  {:24} = {}", oid, fmt_outcome_human(v));
                }
            }
        }
    }
}

fn print_transition1d(rep: &TransitionReport1D) {
    outln!(
        "Graphula Policy/Period Transition — {} -> {} (axis {} in [{}, {}])",
        rep.graph_a_id,
        rep.graph_b_id,
        rep.axis,
        rep.lo,
        rep.hi
    );
    outln!(
        "Joint segments: {} ({} changed, changed domain fraction = {})\n",
        rep.segments.len(),
        rep.changed_segments,
        format_human_rational(rep.changed_domain_fraction)
    );
    for (oid, d) in &rep.max_numeric_divergences {
        outln!(
            "  Max |Δ{}| = {} (Δ={} at {}={})",
            oid,
            format_human_rational(d.abs_delta),
            format_human_rational(d.delta),
            rep.axis,
            format_human_rational(d.at)
        );
    }
    for (oid, frac) in &rep.sym_flip_fractions {
        outln!(
            "  Label flip fraction ({}) = {}",
            oid,
            format_human_rational(*frac)
        );
    }
    outln!("\nSegments:");
    for s in &rep.segments {
        let mut parts = Vec::new();
        for (oid, tr) in &s.outputs {
            match tr {
                OutputTransition::NumDelta {
                    delta_formula,
                    changed,
                    ..
                } => {
                    if *changed {
                        parts.push(format!(
                            "Δ{}={}",
                            oid,
                            delta_formula.to_formula_string(&rep.axis)
                        ));
                    }
                }
                OutputTransition::SymTransition { from, to, flipped } => {
                    if *flipped {
                        parts.push(format!("{}: {} -> {}", oid, from, to));
                    }
                }
                OutputTransition::SetTransition {
                    added,
                    removed,
                    changed,
                    ..
                } => {
                    if *changed {
                        parts.push(format!("{} (+{} / -{})", oid, added.len(), removed.len()));
                    }
                }
                OutputTransition::StatusChange { changed, .. } => {
                    if *changed {
                        parts.push(format!("{}: status changed", oid));
                    }
                }
            }
        }
        outln!(
            "  S{:<2} {:<24} [R{} -> R{}]  {}",
            s.index,
            s.interval.to_notation(),
            s.regime_a,
            s.regime_b,
            if parts.is_empty() {
                "unchanged".to_string()
            } else {
                parts.join(", ")
            }
        );
    }
}

fn print_flip_set(rep: &FlipSetReport) {
    let start: Vec<&str> = rep.start_set.iter().map(String::as_str).collect();
    outln!(
        "Graphula Minimal Set-Edit Flip — {} (set axis: {}, start=[{}])",
        rep.graph_id,
        rep.axis,
        start.join(", ")
    );
    let tstrs: Vec<String> = rep.targets.iter().map(|t| t.to_expr_string()).collect();
    outln!("Targets: {}", tstrs.join(" AND "));
    if !rep.pruned_members.is_empty() {
        outln!("Pruned members: {}", rep.pruned_members.join(", "));
    }
    if rep.already_satisfied {
        outln!("Already satisfied at starting set (edit distance 0).");
        return;
    }
    match &rep.best {
        None => outln!(
            "INFEASIBLE: no subset of '{}' satisfies all targets.",
            rep.axis
        ),
        Some(best) => {
            let mut edits = Vec::new();
            for a in &best.add {
                edits.push(format!("+{}", a));
            }
            for r in &best.remove {
                edits.push(format!("-{}", r));
            }
            let target: Vec<&str> = best.target_set.iter().map(String::as_str).collect();
            outln!(
                "MINIMAL SET EDIT (distance {}): {} -> [{}]",
                best.distance,
                edits.join(", "),
                target.join(", ")
            );
            for (oid, val) in &best.outputs_at_target {
                outln!("  {:22} = {}", oid, val);
            }
        }
    }
}

fn print_set_transition(rep: &SetTransitionReport) {
    outln!(
        "Graphula Set-Axis Transition — {} -> {} (set axis: {})",
        rep.graph_a_id,
        rep.graph_b_id,
        rep.axis
    );
    outln!(
        "Active members ({}): {} | Pruned ({}): {}",
        rep.active_members.len(),
        rep.active_members.join(", "),
        rep.pruned_members.len(),
        if rep.pruned_members.is_empty() {
            "(none)".to_string()
        } else {
            rep.pruned_members.join(", ")
        }
    );
    outln!(
        "Changed subsets: {}/{} ({}) | Migration groups: {}",
        rep.changed_subsets,
        rep.total_subsets,
        format_pct(rep.changed_fraction),
        rep.migrations.len()
    );
    for (idx, mig) in rep.migrations.iter().enumerate() {
        let wit: Vec<&str> = mig.witness.iter().map(String::as_str).collect();
        outln!(
            "  M{:<2} {} subsets ({}) | witness=[{}]",
            idx,
            mig.subset_count,
            format_pct(mig.fraction),
            wit.join(", ")
        );
        for (oid, (added, removed)) in &mig.tag_flips {
            let add_v: Vec<&str> = added.iter().map(String::as_str).collect();
            let rem_v: Vec<&str> = removed.iter().map(String::as_str).collect();
            outln!(
                "    {}: +[{}] -[{}]",
                oid,
                add_v.join(", "),
                rem_v.join(", ")
            );
        }
        for (oid, (from, to)) in &mig.label_flips {
            outln!("    {}: {} -> {}", oid, from, to);
        }
        for (oid, delta) in &mig.value_jumps {
            let sign = if delta.is_negative() { "" } else { "+" };
            outln!("    {}: {}{}", oid, sign, format_human_rational(*delta));
        }
    }
}
