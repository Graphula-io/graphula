use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::process;

use graphula_core::{
    analyze_cliffs, diff_scenarios, discretize_1d, eval_point, Affine, Atlas, Boundary,
    CliffReport, Interval, PointEval, ScenarioDiff, StateInput,
};
use graphula_ir::{FormulaGraph, JsonValue, Outcome, Rational, SCHEMA_V1};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(err) = run(&args) {
        eprintln!("error: {}", err);
        process::exit(1);
    }
}

fn usage() -> &'static str {
    "Usage:
  graphula version [--json]
  graphula validate <graph.json> [--json]
  graphula eval <graph.json> [--circumstance k=v]... [--param k=v|missing]...
                [--axis name [--min lo] [--max hi]] [--output id]... [--json]
  graphula atlas <graph.json> --axis name [--min lo] [--max hi]
                 [--circumstance k=v]... [--param k=v|missing]... [--output id]... [--json]
  graphula cliffs <graph.json> --axis name [--min lo] [--max hi] [--at val]
                  [--circumstance k=v]... [--param k=v|missing]... [--output id]... [--json]
  graphula diff <graph.json> [--axis name [--min lo] [--max hi]]
                [--a-circumstance k=v]... [--a-param k=v|missing]...
                [--b-circumstance k=v]... [--b-param k=v|missing]...
                [--output id]... [--json]"
}

fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!("{}", usage());
        return Ok(());
    }
    match args[0].as_str() {
        "version" => cmd_version(&args[1..]),
        "validate" => cmd_validate(&args[1..]),
        "eval" => cmd_eval(&args[1..]),
        "atlas" => cmd_atlas(&args[1..]),
        "cliffs" => cmd_cliffs(&args[1..]),
        "diff" => cmd_diff(&args[1..]),
        other => Err(format!("unknown subcommand '{}'\n\n{}", other, usage())),
    }
}

fn load_graph(path: &str) -> Result<FormulaGraph, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("failed to read '{}': {}", path, e))?;
    FormulaGraph::from_json_str(&text).map_err(|e| e.to_string())
}

fn parse_kv(raw: &str, flag: &str) -> Result<(String, String), String> {
    raw.split_once('=')
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .ok_or_else(|| format!("{} expects key=value, got '{}'", flag, raw))
}

fn parse_param_val(v: &str) -> Result<Option<Rational>, String> {
    if v.eq_ignore_ascii_case("missing")
        || v.eq_ignore_ascii_case("null")
        || v.eq_ignore_ascii_case("none")
    {
        Ok(None)
    } else {
        Rational::parse_exact(v)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

fn resolve_axis_bounds(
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
        .ok_or_else(|| format!("--min required for axis '{}' (no min in graph)", axis))?;
    let hi = max_opt
        .or(pdef.max)
        .ok_or_else(|| format!("--max required for axis '{}' (no max in graph)", axis))?;
    Ok((lo, hi))
}

fn next_arg<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> Result<&'a str, String> {
    *idx += 1;
    args.get(*idx)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("missing value for {}", flag))
}

fn cmd_version(args: &[String]) -> Result<(), String> {
    let json = args.iter().any(|a| a == "--json");
    if json {
        let mut obj = BTreeMap::new();
        obj.insert("version".to_string(), JsonValue::Str(VERSION.to_string()));
        obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
        println!("{}", JsonValue::Object(obj).to_pretty_string());
    } else {
        println!("graphula {} (schema {})", VERSION, SCHEMA_V1);
    }
    Ok(())
}

fn cmd_validate(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut json = false;
    for a in args {
        if a == "--json" {
            json = true;
        } else if a.starts_with('-') {
            return Err(format!("unknown flag '{}'", a));
        } else if path.is_none() {
            path = Some(a.clone());
        } else {
            return Err(format!("unexpected positional argument '{}'", a));
        }
    }
    let path = path.ok_or_else(|| "validate requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    if json {
        let mut obj = BTreeMap::new();
        obj.insert("valid".to_string(), JsonValue::Bool(true));
        obj.insert("id".to_string(), JsonValue::Str(graph.id));
        obj.insert("schema".to_string(), JsonValue::Str(graph.schema));
        obj.insert(
            "params".to_string(),
            JsonValue::Int(graph.params.len() as i128),
        );
        obj.insert(
            "circumstances".to_string(),
            JsonValue::Int(graph.circumstances.len() as i128),
        );
        obj.insert(
            "nodes".to_string(),
            JsonValue::Int(graph.nodes.len() as i128),
        );
        println!("{}", JsonValue::Object(obj).to_pretty_string());
    } else {
        println!(
            "valid: {} ({}, {} params, {} circumstances, {} nodes)",
            graph.id,
            graph.schema,
            graph.params.len(),
            graph.circumstances.len(),
            graph.nodes.len()
        );
    }
    Ok(())
}

fn cmd_eval(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                state.circumstances.insert(k, v);
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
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

    let path = path.ok_or_else(|| "eval requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    let axis_window = match axis.as_deref() {
        Some(ax) => {
            let (lo, hi) = resolve_axis_bounds(&graph, ax, min_val, max_val)?;
            Some((ax, lo, hi))
        }
        None => None,
    };
    let res = eval_point(&graph, &state, axis_window, &outputs).map_err(|e| e.to_string())?;
    if json {
        println!("{}", point_eval_to_json(&res).to_pretty_string());
    } else {
        print_point_eval(&res);
    }
    Ok(())
}

fn cmd_atlas(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                state.circumstances.insert(k, v);
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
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

    let path = path.ok_or_else(|| "atlas requires <graph.json>".to_string())?;
    let axis = axis.ok_or_else(|| "atlas requires --axis <param>".to_string())?;
    let graph = load_graph(&path)?;
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;
    let atlas =
        discretize_1d(&graph, &axis, lo, hi, &state, &outputs).map_err(|e| e.to_string())?;
    if json {
        println!("{}", atlas_to_json(&atlas).to_pretty_string());
    } else {
        print_atlas(&atlas);
    }
    Ok(())
}

fn cmd_cliffs(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut at_val: Option<Rational> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--circumstance" | "-c" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--circumstance")?, "--circumstance")?;
                state.circumstances.insert(k, v);
            }
            "--param" | "-p" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--param")?, "--param")?;
                state.params.insert(k, parse_param_val(&v)?);
            }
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

    let path = path.ok_or_else(|| "cliffs requires <graph.json>".to_string())?;
    let axis = axis.ok_or_else(|| "cliffs requires --axis <param>".to_string())?;
    let graph = load_graph(&path)?;
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;
    let report = analyze_cliffs(&graph, &axis, lo, hi, &state, at_val, &outputs)
        .map_err(|e| e.to_string())?;
    if json {
        println!("{}", cliff_report_to_json(&report).to_pretty_string());
    } else {
        print_cliff_report(&report);
    }
    Ok(())
}

fn cmd_diff(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state_a = StateInput::default();
    let mut state_b = StateInput::default();
    let mut axis: Option<String> = None;
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--a-circumstance" => {
                let (k, v) = parse_kv(
                    next_arg(args, &mut i, "--a-circumstance")?,
                    "--a-circumstance",
                )?;
                state_a.circumstances.insert(k, v);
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
                state_b.circumstances.insert(k, v);
            }
            "--b-param" => {
                let (k, v) = parse_kv(next_arg(args, &mut i, "--b-param")?, "--b-param")?;
                state_b.params.insert(k, parse_param_val(&v)?);
            }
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

    let path = path.ok_or_else(|| "diff requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    let axis_window = match axis.as_deref() {
        Some(ax) => {
            let (lo, hi) = resolve_axis_bounds(&graph, ax, min_val, max_val)?;
            Some((ax, lo, hi))
        }
        None => None,
    };
    let diff = diff_scenarios(&graph, &state_a, &state_b, axis_window, &outputs)
        .map_err(|e| e.to_string())?;
    if json {
        println!("{}", scenario_diff_to_json(&diff).to_pretty_string());
    } else {
        print_scenario_diff(&diff);
    }
    Ok(())
}

// --- JSON serialization helpers ---

fn set_to_json(set: &BTreeSet<String>) -> JsonValue {
    JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect())
}

fn interval_to_json(i: Interval) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("lo".to_string(), JsonValue::Str(i.lo.to_exact_string()));
    obj.insert("lo_inclusive".to_string(), JsonValue::Bool(i.lo_inc));
    obj.insert("hi".to_string(), JsonValue::Str(i.hi.to_exact_string()));
    obj.insert("hi_inclusive".to_string(), JsonValue::Bool(i.hi_inc));
    obj.insert("notation".to_string(), JsonValue::Str(i.to_notation()));
    JsonValue::Object(obj)
}

fn outcome_rational_to_json(o: &Outcome<Rational>) -> JsonValue {
    let mut obj = BTreeMap::new();
    match o {
        Outcome::Determined(r) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert("value".to_string(), JsonValue::Str(r.to_exact_string()));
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

fn outcome_affine_to_json(o: &Outcome<Affine>, axis: &str) -> JsonValue {
    let mut obj = BTreeMap::new();
    match o {
        Outcome::Determined(aff) => {
            obj.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            obj.insert(
                "slope".to_string(),
                JsonValue::Str(aff.slope.to_exact_string()),
            );
            obj.insert(
                "intercept".to_string(),
                JsonValue::Str(aff.intercept.to_exact_string()),
            );
            obj.insert(
                "expr".to_string(),
                JsonValue::Str(aff.to_formula_string(axis)),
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

fn boundary_to_json(b: &Boundary) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("at".to_string(), JsonValue::Str(b.at.to_exact_string()));
    obj.insert(
        "left_regime".to_string(),
        JsonValue::Int(b.left_regime as i128),
    );
    obj.insert(
        "right_regime".to_string(),
        JsonValue::Int(b.right_regime as i128),
    );
    obj.insert(
        "kind".to_string(),
        JsonValue::Str(b.kind.as_str().to_string()),
    );
    let vj = b
        .value_jumps
        .iter()
        .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
        .collect();
    let sj = b
        .slope_jumps
        .iter()
        .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
        .collect();
    obj.insert("value_jumps".to_string(), JsonValue::Object(vj));
    obj.insert("slope_jumps".to_string(), JsonValue::Object(sj));
    obj.insert(
        "activated_branches".to_string(),
        set_to_json(&b.activated_branches),
    );
    obj.insert(
        "deactivated_branches".to_string(),
        set_to_json(&b.deactivated_branches),
    );
    JsonValue::Object(obj)
}

fn atlas_to_json(a: &Atlas) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(a.graph_id.clone()));
    root.insert("axis".to_string(), JsonValue::Str(a.axis.clone()));
    root.insert(
        "range".to_string(),
        interval_to_json(Interval {
            lo: a.lo,
            lo_inc: true,
            hi: a.hi,
            hi_inc: true,
        }),
    );
    root.insert(
        "circumstances".to_string(),
        JsonValue::Object(
            a.circumstances
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.clone())))
                .collect(),
        ),
    );
    root.insert(
        "fixed_params".to_string(),
        JsonValue::Object(
            a.fixed_params
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Some(r) => JsonValue::Str(r.to_exact_string()),
                            None => JsonValue::Null,
                        },
                    )
                })
                .collect(),
        ),
    );
    let regimes = a
        .regimes
        .iter()
        .map(|r| {
            let mut robj = BTreeMap::new();
            robj.insert("index".to_string(), JsonValue::Int(r.index as i128));
            robj.insert("interval".to_string(), interval_to_json(r.interval));
            let mut outs = BTreeMap::new();
            for (oid, ro) in &r.outputs {
                let mut oobj = BTreeMap::new();
                oobj.insert(
                    "formula".to_string(),
                    outcome_affine_to_json(&ro.formula, &a.axis),
                );
                oobj.insert("at_lo".to_string(), outcome_rational_to_json(&ro.at_lo));
                oobj.insert("at_hi".to_string(), outcome_rational_to_json(&ro.at_hi));
                oobj.insert(
                    "marginal_slope".to_string(),
                    match ro.marginal_slope {
                        Some(s) => JsonValue::Str(s.to_exact_string()),
                        None => JsonValue::Null,
                    },
                );
                outs.insert(oid.clone(), JsonValue::Object(oobj));
            }
            robj.insert("outputs".to_string(), JsonValue::Object(outs));
            robj.insert(
                "active_branches".to_string(),
                set_to_json(&r.active_branches),
            );
            robj.insert("citations".to_string(), set_to_json(&r.citations));
            JsonValue::Object(robj)
        })
        .collect();
    root.insert("regimes".to_string(), JsonValue::Array(regimes));
    root.insert(
        "boundaries".to_string(),
        JsonValue::Array(a.boundaries.iter().map(boundary_to_json).collect()),
    );
    JsonValue::Object(root)
}

fn point_eval_to_json(p: &PointEval) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    obj.insert("graph_id".to_string(), JsonValue::Str(p.graph_id.clone()));
    obj.insert(
        "circumstances".to_string(),
        JsonValue::Object(
            p.circumstances
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.clone())))
                .collect(),
        ),
    );
    obj.insert(
        "params".to_string(),
        JsonValue::Object(
            p.params
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Some(r) => JsonValue::Str(r.to_exact_string()),
                            None => JsonValue::Null,
                        },
                    )
                })
                .collect(),
        ),
    );
    obj.insert(
        "outputs".to_string(),
        JsonValue::Object(
            p.outputs
                .iter()
                .map(|(k, v)| (k.clone(), outcome_rational_to_json(v)))
                .collect(),
        ),
    );
    obj.insert(
        "marginal_slopes".to_string(),
        JsonValue::Object(
            p.marginal_slopes
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    obj.insert(
        "regime_interval".to_string(),
        match p.regime_interval {
            Some(i) => interval_to_json(i),
            None => JsonValue::Null,
        },
    );
    obj.insert(
        "active_branches".to_string(),
        set_to_json(&p.active_branches),
    );
    obj.insert("citations".to_string(), set_to_json(&p.citations));
    JsonValue::Object(obj)
}

fn cliff_report_to_json(r: &CliffReport) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    obj.insert(
        "graph_id".to_string(),
        JsonValue::Str(r.atlas.graph_id.clone()),
    );
    obj.insert("axis".to_string(), JsonValue::Str(r.atlas.axis.clone()));
    obj.insert(
        "regime_count".to_string(),
        JsonValue::Int(r.atlas.regimes.len() as i128),
    );
    obj.insert(
        "boundaries".to_string(),
        JsonValue::Array(r.atlas.boundaries.iter().map(boundary_to_json).collect()),
    );
    obj.insert(
        "proximity".to_string(),
        match &r.proximity {
            None => JsonValue::Null,
            Some(p) => {
                let mut pobj = BTreeMap::new();
                pobj.insert("at".to_string(), JsonValue::Str(p.at.to_exact_string()));
                pobj.insert(
                    "active_regime".to_string(),
                    JsonValue::Int(p.active_regime as i128),
                );
                pobj.insert(
                    "regime_interval".to_string(),
                    interval_to_json(p.regime_interval),
                );
                pobj.insert(
                    "nearest_lower".to_string(),
                    match &p.nearest_lower {
                        None => JsonValue::Null,
                        Some((d, b)) => {
                            let mut m = BTreeMap::new();
                            m.insert("distance".to_string(), JsonValue::Str(d.to_exact_string()));
                            m.insert("boundary".to_string(), boundary_to_json(b));
                            JsonValue::Object(m)
                        }
                    },
                );
                pobj.insert(
                    "nearest_upper".to_string(),
                    match &p.nearest_upper {
                        None => JsonValue::Null,
                        Some((d, b)) => {
                            let mut m = BTreeMap::new();
                            m.insert("distance".to_string(), JsonValue::Str(d.to_exact_string()));
                            m.insert("boundary".to_string(), boundary_to_json(b));
                            JsonValue::Object(m)
                        }
                    },
                );
                JsonValue::Object(pobj)
            }
        },
    );
    JsonValue::Object(obj)
}

fn scenario_diff_to_json(d: &ScenarioDiff) -> JsonValue {
    let mut obj = BTreeMap::new();
    obj.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    obj.insert("graph_id".to_string(), JsonValue::Str(d.graph_id.clone()));
    obj.insert("a".to_string(), point_eval_to_json(&d.a));
    obj.insert("b".to_string(), point_eval_to_json(&d.b));
    obj.insert(
        "output_deltas".to_string(),
        JsonValue::Object(
            d.output_deltas
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Some(r) => JsonValue::Str(r.to_exact_string()),
                            None => JsonValue::Null,
                        },
                    )
                })
                .collect(),
        ),
    );
    obj.insert(
        "slope_deltas".to_string(),
        JsonValue::Object(
            d.slope_deltas
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    obj.insert(
        "activated_branches".to_string(),
        set_to_json(&d.activated_branches),
    );
    obj.insert(
        "deactivated_branches".to_string(),
        set_to_json(&d.deactivated_branches),
    );
    obj.insert(
        "added_citations".to_string(),
        set_to_json(&d.added_citations),
    );
    obj.insert(
        "removed_citations".to_string(),
        set_to_json(&d.removed_citations),
    );
    JsonValue::Object(obj)
}

// --- Human-readable output formatters ---

fn print_point_eval(p: &PointEval) {
    println!("Graph: {}", p.graph_id);
    if !p.circumstances.is_empty() {
        let cs: Vec<String> = p
            .circumstances
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        println!("Circumstances: {}", cs.join(", "));
    }
    if let Some(intv) = p.regime_interval {
        println!("Active regime: {}", intv);
    }
    println!("Outputs:");
    for (oid, val) in &p.outputs {
        let slope_note = p
            .marginal_slopes
            .get(oid)
            .map(|s| format!("  (marginal slope: {})", s))
            .unwrap_or_default();
        println!("  {:24} = {}{}", oid, val, slope_note);
    }
    if !p.active_branches.is_empty() {
        let b: Vec<&str> = p.active_branches.iter().map(|s| s.as_str()).collect();
        println!("Active branches: {}", b.join(", "));
    }
    if !p.citations.is_empty() {
        let c: Vec<&str> = p.citations.iter().map(|s| s.as_str()).collect();
        println!("Citations: {}", c.join("; "));
    }
}

fn print_atlas(a: &Atlas) {
    println!(
        "Graphula Regime Atlas — {} (axis: {} in [{}, {}])",
        a.graph_id, a.axis, a.lo, a.hi
    );
    if !a.circumstances.is_empty() {
        let cs: Vec<String> = a
            .circumstances
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        println!("Stratum: {}", cs.join(", "));
    }
    println!(
        "Regimes: {} | Boundaries: {}\n",
        a.regimes.len(),
        a.boundaries.len()
    );
    for r in &a.regimes {
        println!("Regime #{}: {}", r.index, r.interval);
        for (oid, ro) in &r.outputs {
            match &ro.formula {
                Outcome::Determined(aff) => {
                    println!(
                        "  {:20} = {:32}  slope={:<10} [lo: {}, hi: {}]",
                        oid,
                        aff.to_formula_string(&a.axis),
                        aff.slope,
                        ro.at_lo,
                        ro.at_hi
                    );
                }
                other => {
                    println!("  {:20} = {}", oid, other);
                }
            }
        }
        if !r.active_branches.is_empty() {
            let b: Vec<&str> = r.active_branches.iter().map(|s| s.as_str()).collect();
            println!("  active: {}", b.join(", "));
        }
    }
    if !a.boundaries.is_empty() {
        println!("\nBoundaries:");
        for b in &a.boundaries {
            print_boundary_line(b);
        }
    }
}

fn print_boundary_line(b: &Boundary) {
    let mut notes = Vec::new();
    for (k, v) in &b.value_jumps {
        notes.push(format!("Δ{}={}", k, v));
    }
    for (k, s) in &b.slope_jumps {
        notes.push(format!("Δslope({})={}", k, s));
    }
    let act: Vec<String> = b
        .activated_branches
        .iter()
        .map(|s| format!("+{}", s))
        .collect();
    let deact: Vec<String> = b
        .deactivated_branches
        .iter()
        .map(|s| format!("-{}", s))
        .collect();
    let mut diff = Vec::new();
    diff.extend(act);
    diff.extend(deact);
    println!(
        "  @ {:>10}  [{:<13}] R{} -> R{}  {}  {}",
        b.at,
        b.kind.as_str(),
        b.left_regime,
        b.right_regime,
        notes.join(", "),
        if diff.is_empty() {
            String::new()
        } else {
            format!("({})", diff.join(" "))
        }
    );
}

fn print_cliff_report(r: &CliffReport) {
    println!(
        "Graphula Cliff & Boundary Radar — {} (axis: {} in [{}, {}])",
        r.atlas.graph_id, r.atlas.axis, r.atlas.lo, r.atlas.hi
    );
    if let Some(p) = &r.proximity {
        println!(
            "Current position: {} = {} (Regime #{}, interval {})",
            r.atlas.axis, p.at, p.active_regime, p.regime_interval
        );
        match &p.nearest_lower {
            Some((dist, b)) => println!(
                "  Nearest lower boundary: -{} at {} [{}]",
                dist,
                b.at,
                b.kind.as_str()
            ),
            None => println!("  Nearest lower boundary: none (at lower edge)"),
        }
        match &p.nearest_upper {
            Some((dist, b)) => println!(
                "  Nearest upper boundary: +{} at {} [{}]",
                dist,
                b.at,
                b.kind.as_str()
            ),
            None => println!("  Nearest upper boundary: none (at upper edge)"),
        }
        println!();
    }
    if r.atlas.boundaries.is_empty() {
        println!("No regime boundaries in range.");
    } else {
        println!("All boundaries ({}):", r.atlas.boundaries.len());
        for b in &r.atlas.boundaries {
            print_boundary_line(b);
        }
    }
}

fn print_scenario_diff(d: &ScenarioDiff) {
    println!("Graphula Scenario Diff — {}", d.graph_id);
    println!("Outputs (Scenario A -> Scenario B | Delta):");
    for (oid, va) in &d.a.outputs {
        let vb = &d.b.outputs[oid];
        let exact_delta = match d.output_deltas.get(oid).and_then(|x| *x) {
            Some(r) => {
                if r.is_positive() {
                    format!("+{}", r)
                } else {
                    r.to_exact_string()
                }
            }
            None => "n/a".to_string(),
        };
        let slope_str = d
            .slope_deltas
            .get(oid)
            .map(|sd| {
                let s = if sd.is_positive() {
                    format!("+{}", sd)
                } else {
                    sd.to_exact_string()
                };
                format!("  (Δmarginal slope: {})", s)
            })
            .unwrap_or_default();
        println!(
            "  {:20}: {} -> {}  [Δ {}]{}",
            oid, va, vb, exact_delta, slope_str
        );
    }
    if !d.activated_branches.is_empty() {
        let list: Vec<&str> = d.activated_branches.iter().map(|s| s.as_str()).collect();
        println!("Activated branches:   +{}", list.join(", +"));
    }
    if !d.deactivated_branches.is_empty() {
        let list: Vec<&str> = d.deactivated_branches.iter().map(|s| s.as_str()).collect();
        println!("Deactivated branches: -{}", list.join(", -"));
    }
}
