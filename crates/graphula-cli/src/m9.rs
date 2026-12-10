use std::collections::BTreeMap;

use graphula_core::{
    build_direction_set, descent, descent_report_json, evaluate_held_out_line,
    format_human_rational, format_pct, parse_labeled_jsonl, resolve_param_bounds, DescentConfig,
    DescentReport, DirectionPreset, EvalSummary, TuneConstraints, TuneObjective,
    DEFAULT_DESCENT_ITERS, DEFAULT_DESCENT_RESTARTS,
};
use graphula_ir::Rational;

use crate::{fmt_opt_pct, load_graph, next_arg, parse_kv, read_jsonl_input};

/// Parses comma-separated `key=rational` entries (for `--direction`, `--origin`, `--start`),
/// rejecting empty entries or duplicate parameter keys within a single map.
pub(crate) fn insert_rational_entries(
    dst: &mut BTreeMap<String, Rational>,
    raw: &str,
    flag: &str,
) -> Result<(), String> {
    let mut count = 0usize;
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(format!("{} contains an empty entry in '{}'", flag, raw));
        }
        let (k, v) = parse_kv(part, flag)?;
        if k.is_empty() {
            return Err(format!(
                "{} expects non-empty parameter name in '{}'",
                flag, part
            ));
        }
        let r = Rational::parse_exact(&v)
            .map_err(|e| format!("invalid rational for {} '{}'='{}': {}", flag, k, v, e))?;
        if dst.insert(k.clone(), r).is_some() {
            return Err(format!("duplicate parameter '{}' in {}", k, flag));
        }
        count += 1;
    }
    if count == 0 {
        return Err(format!("{} requires at least one key=value entry", flag));
    }
    Ok(())
}

/// Parses comma-separated `param=lo:hi` bound override entries for `descent --bounds`.
fn insert_bound_entries(
    dst: &mut BTreeMap<String, (Rational, Rational)>,
    raw: &str,
) -> Result<(), String> {
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(format!("--bounds contains an empty entry in '{}'", raw));
        }
        let (k, span) = parse_kv(part, "--bounds")?;
        if k.is_empty() {
            return Err(format!(
                "--bounds expects non-empty parameter name in '{}'",
                part
            ));
        }
        let (lo_s, hi_s) = span
            .split_once(':')
            .ok_or_else(|| format!("--bounds expects param=lo:hi, got '{}={}'", k, span))?;
        let lo = Rational::parse_exact(lo_s.trim())
            .map_err(|e| format!("invalid --bounds min for '{}': {}", k, e))?;
        let hi = Rational::parse_exact(hi_s.trim())
            .map_err(|e| format!("invalid --bounds max for '{}': {}", k, e))?;
        if dst.insert(k.clone(), (lo, hi)).is_some() {
            return Err(format!("duplicate parameter '{}' in --bounds", k));
        }
    }
    Ok(())
}

pub fn cmd_descent(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut input_path: Option<String> = None;
    let mut params: Vec<String> = Vec::new();
    let mut bound_overrides: BTreeMap<String, (Rational, Rational)> = BTreeMap::new();
    let mut preset: Option<DirectionPreset> = None;
    let mut explicit_directions: Vec<BTreeMap<String, Rational>> = Vec::new();
    let mut start: Option<BTreeMap<String, Rational>> = None;
    let mut seed: u64 = 0;
    let mut restarts: usize = DEFAULT_DESCENT_RESTARTS;
    let mut max_iters: usize = DEFAULT_DESCENT_ITERS;
    let mut output: Option<String> = None;
    let mut positive: Option<String> = None;
    let mut objective = TuneObjective::F1;
    let mut fp_cost = Rational::ONE;
    let mut fn_cost = Rational::ONE;
    let mut constraints = TuneConstraints::default();
    let mut held_out_path: Option<String> = None;
    let mut strict_missing = false;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => input_path = Some(next_arg(args, &mut i, "--input")?.to_string()),
            "--params" | "-p" => {
                let raw = next_arg(args, &mut i, "--params")?;
                for part in raw.split(',') {
                    let name = part.trim();
                    if name.is_empty() {
                        return Err(format!("--params contains an empty entry in '{}'", raw));
                    }
                    params.push(name.to_string());
                }
            }
            "--bounds" => {
                let raw = next_arg(args, &mut i, "--bounds")?;
                insert_bound_entries(&mut bound_overrides, raw)?;
            }
            "--directions" => {
                let raw = next_arg(args, &mut i, "--directions")?;
                preset = Some(DirectionPreset::parse(raw).map_err(|e| e.to_string())?);
            }
            "--direction" => {
                let raw = next_arg(args, &mut i, "--direction")?;
                let mut dir = BTreeMap::new();
                insert_rational_entries(&mut dir, raw, "--direction")?;
                explicit_directions.push(dir);
            }
            "--start" => {
                let raw = next_arg(args, &mut i, "--start")?;
                let map = start.get_or_insert_with(BTreeMap::new);
                insert_rational_entries(map, raw, "--start")?;
            }
            "--seed" => {
                let raw = next_arg(args, &mut i, "--seed")?;
                seed = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --seed '{}': expected unsigned integer", raw))?;
            }
            "--restarts" => {
                let raw = next_arg(args, &mut i, "--restarts")?;
                restarts = raw.parse::<usize>().map_err(|_| {
                    format!("invalid --restarts '{}': expected positive integer", raw)
                })?;
            }
            "--max-iters" => {
                let raw = next_arg(args, &mut i, "--max-iters")?;
                max_iters = raw.parse::<usize>().map_err(|_| {
                    format!("invalid --max-iters '{}': expected positive integer", raw)
                })?;
            }
            "--output" | "-o" => output = Some(next_arg(args, &mut i, "--output")?.to_string()),
            "--positive" => positive = Some(next_arg(args, &mut i, "--positive")?.to_string()),
            "--objective" => {
                objective = TuneObjective::parse(next_arg(args, &mut i, "--objective")?)
                    .map_err(|e| e.to_string())?;
            }
            "--fp-cost" => {
                fp_cost = Rational::parse_exact(next_arg(args, &mut i, "--fp-cost")?)
                    .map_err(|e| e.to_string())?;
            }
            "--fn-cost" => {
                fn_cost = Rational::parse_exact(next_arg(args, &mut i, "--fn-cost")?)
                    .map_err(|e| e.to_string())?;
            }
            "--max-fpr" => {
                constraints.max_fpr = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-fpr")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--min-precision" => {
                constraints.min_precision = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-precision")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--min-recall" => {
                constraints.min_recall = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-recall")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--min-margin" => {
                constraints.min_margin = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-margin")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--held-out" => {
                held_out_path = Some(next_arg(args, &mut i, "--held-out")?.to_string());
            }
            "--strict-missing" => strict_missing = true,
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

    let path = path.ok_or_else(|| "descent requires <graph.json>".to_string())?;
    let input_path =
        input_path.ok_or_else(|| "descent requires --input <file.jsonl|->".to_string())?;
    if params.is_empty() {
        return Err("descent requires --params <p1,p2,...>".to_string());
    }
    let output = output.ok_or_else(|| "descent requires --output <node>".to_string())?;
    let positive = positive.ok_or_else(|| "descent requires --positive <label>".to_string())?;
    if preset.is_some() && !explicit_directions.is_empty() {
        return Err(
            "descent accepts either --directions <preset> or explicit --direction flags, not both"
                .to_string(),
        );
    }
    if input_path == "-" && held_out_path.as_deref() == Some("-") {
        return Err("--input and --held-out cannot both read from stdin ('-')".to_string());
    }

    let graph = load_graph(&path)?;
    let bounds =
        resolve_param_bounds(&graph, &params, &bound_overrides).map_err(|e| e.to_string())?;
    let directions = if !explicit_directions.is_empty() {
        explicit_directions
    } else {
        build_direction_set(&params, preset.unwrap_or(DirectionPreset::Coordinate))
            .map_err(|e| e.to_string())?
    };

    let raw = read_jsonl_input(&input_path)?;
    let mut records = parse_labeled_jsonl(&raw).map_err(|e| e.to_string())?;
    if strict_missing {
        for rec in &mut records {
            rec.state.strict_missing = true;
        }
    }
    let held_out_records = match held_out_path.as_deref() {
        Some(hp) => {
            let ho_raw = read_jsonl_input(hp)?;
            let mut ho_recs = parse_labeled_jsonl(&ho_raw).map_err(|e| e.to_string())?;
            if strict_missing {
                for rec in &mut ho_recs {
                    rec.state.strict_missing = true;
                }
            }
            Some(ho_recs)
        }
        None => None,
    };

    let cfg = DescentConfig {
        params,
        bounds,
        directions,
        seed,
        restarts,
        start,
        max_iters,
        objective,
        fp_cost,
        fn_cost,
        constraints,
    };
    let report = descent(&graph, &records, &output, &positive, &cfg).map_err(|e| e.to_string())?;

    let held_out_eval: Option<Option<EvalSummary>> = match held_out_records.as_deref() {
        Some(ho_recs) => match &report.final_point {
            Some(pt) => Some(Some(
                evaluate_held_out_line(&graph, pt, ho_recs, &output, &positive, fp_cost, fn_cost)
                    .map_err(|e| e.to_string())?,
            )),
            None => Some(None),
        },
        None => None,
    };

    if json {
        outln!(
            "{}",
            descent_report_json(&report, held_out_eval.as_ref().map(|o| o.as_ref()))
                .to_pretty_string()
        );
    } else {
        print_descent(&report, held_out_eval.as_ref().and_then(|o| o.as_ref()));
    }

    if report.final_point.is_some() {
        Ok(0)
    } else {
        Ok(2)
    }
}

fn fmt_point(pt: &BTreeMap<String, Rational>) -> String {
    pt.iter()
        .map(|(k, v)| format!("{}={}", k, format_human_rational(*v)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn fmt_objective_value(obj: TuneObjective, ev: &EvalSummary) -> String {
    match obj {
        TuneObjective::F1 => format!("F1 {}", fmt_opt_pct(ev.f1)),
        TuneObjective::Cost => format!("Cost {}", format_human_rational(ev.weighted_cost)),
        TuneObjective::Recall => format!("Recall {}", fmt_opt_pct(ev.recall)),
        TuneObjective::Precision => format!("Precision {}", fmt_opt_pct(ev.precision)),
        TuneObjective::Accuracy => format!("Accuracy {}", fmt_opt_pct(ev.accuracy)),
    }
}

fn print_descent(r: &DescentReport, held_out: Option<&EvalSummary>) {
    outln!(
        "Graph: {} | Descent over [{}] ({} directions, seed={}, restarts={}, max_iters={})",
        r.graph_id,
        r.params.join(", "),
        r.directions.len(),
        r.seed,
        r.restarts_requested,
        r.max_iters
    );
    outln!(
        "Output: '{}' (positive='{}') | Objective: {} | Evaluated: {}/{} records",
        r.output,
        r.positive_label,
        r.objective.as_str(),
        r.evaluated_records,
        r.total_records
    );
    outln!("Scope: {}", r.scope_label);
    outln!(
        "Certificate: {} (certified={})",
        r.certificate.status.as_str(),
        r.certificate.certified
    );
    outln!();

    match (&r.final_point, &r.final_eval) {
        (Some(pt), Some(ev)) => {
            let winner = &r.restarts[r.best_restart_index];
            outln!(
                "BEST RESULT (restart #{}, {} steps, {} exact line searches):",
                r.best_restart_index,
                winner.steps.len(),
                winner.line_searches
            );
            outln!("  Final point: {}", fmt_point(pt));
            outln!(
                "  Counts: TP={} FP={} TN={} FN={} (unresolved={}, outsideScope={})",
                ev.tp,
                ev.fp,
                ev.tn,
                ev.fn_count,
                ev.unresolved,
                ev.outside_scope
            );
            outln!(
                "  Metrics: Precision={} | Recall={} | FPR={} | F1={} | Accuracy={} | Cost={}",
                fmt_opt_pct(ev.precision),
                fmt_opt_pct(ev.recall),
                fmt_opt_pct(ev.fpr),
                fmt_opt_pct(ev.f1),
                fmt_opt_pct(ev.accuracy),
                format_human_rational(ev.weighted_cost)
            );
            if !winner.steps.is_empty() {
                outln!("  Accepted steps:");
                for s in &winner.steps {
                    outln!(
                        "    step {}: dir[{}] ({}) t*={} in [{}, {}] margin={} | {} -> {} | to: {}",
                        s.step_index,
                        s.direction_index,
                        fmt_point(&s.direction),
                        format_human_rational(s.t_star),
                        format_human_rational(s.t_lo),
                        format_human_rational(s.t_hi),
                        format_pct(s.interval.margin),
                        fmt_objective_value(r.objective, &s.before),
                        fmt_objective_value(r.objective, &s.after),
                        fmt_point(&s.to)
                    );
                }
            }
            if r.certificate.certified {
                outln!(
                    "  Certificate check at final point ({}/{} directions checked, none improves objective):",
                    r.certificate.directions_checked.len(),
                    r.directions.len()
                );
            } else {
                outln!(
                    "  Certificate check at final point ({}/{} directions checked, uncertified: {}):",
                    r.certificate.directions_checked.len(),
                    r.directions.len(),
                    r.certificate.status.as_str()
                );
            }
            for chk in &r.certificate.directions_checked {
                outln!(
                    "    - dir[{}] ({}) over [{}, {}]: {} intervals, improves={}",
                    chk.direction_index,
                    fmt_point(&chk.direction),
                    format_human_rational(chk.t_lo),
                    format_human_rational(chk.t_hi),
                    chk.intervals_count,
                    chk.improves_objective
                );
            }
        }
        _ => {
            outln!("NO FEASIBLE POINT FOUND along any searched direction under the stated constraints.");
        }
    }

    if let Some(ho) = held_out {
        outln!();
        outln!(
            "HELD-OUT EVALUATION AT FINAL POINT ({} labeled, {} determined, {} unresolved, {} outsideScope):",
            ho.labeled_records,
            ho.determined_records,
            ho.unresolved,
            ho.outside_scope
        );
        outln!(
            "  Counts: TP={} FP={} TN={} FN={}",
            ho.tp,
            ho.fp,
            ho.tn,
            ho.fn_count
        );
        outln!(
            "  Metrics: Precision={} | Recall={} | FPR={} | F1={} | Accuracy={} | Cost={}",
            fmt_opt_pct(ho.precision),
            fmt_opt_pct(ho.recall),
            fmt_opt_pct(ho.fpr),
            fmt_opt_pct(ho.f1),
            fmt_opt_pct(ho.accuracy),
            format_human_rational(ho.weighted_cost)
        );
    }
}
