use std::collections::BTreeMap;
use std::fs;

use graphula_core::{
    box_line_bounds, calibrate_corpus, eval_summary_json, evaluate_held_out_1d,
    evaluate_held_out_line, explain_point, format_human_rational, format_pct, kfold_1d_json,
    kfold_tune_1d, kfold_tune_line, parse_labeled_jsonl, point_map_json, render_tune_html,
    resolve_param_line, set_axis_sensitivity_json, tune_1d, tune_line, BinaryMetrics,
    CalibrateReport, Constraint, EvalSummary, ExplainReport, KFoldReport1D, SingleCalibration,
    StateInput, TuneConstraints, TuneInterval, TuneLineReport, TuneObjective, TuneReport,
};
use graphula_ir::{JsonValue, Rational, SCHEMA_V1};

use crate::m9::insert_rational_entries;
use crate::{
    apply_circumstance_args, fmt_opt_pct, load_graph, next_arg, opt_rat_json,
    outcome_scalar_to_json, parse_kv, parse_kv_raw, parse_param_val, read_jsonl_input,
    resolve_axis_bounds, set_to_json, CircArg,
};

pub fn cmd_explain(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut raw_targets: Vec<String> = Vec::new();
    let mut step: Option<Rational> = None;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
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
            "--target" | "-t" => raw_targets.push(next_arg(args, &mut i, "--target")?.to_string()),
            "--step" => {
                let s = next_arg(args, &mut i, "--step")?;
                step = Some(Rational::parse_exact(s).map_err(|e| e.to_string())?);
            }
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

    let path = path.ok_or_else(|| "explain requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let mut targets = Vec::with_capacity(raw_targets.len());
    for t in &raw_targets {
        targets.push(Constraint::parse_for_graph(t, &graph).map_err(|e| e.to_string())?);
    }

    let report =
        explain_point(&graph, &state, &outputs, &targets, step).map_err(|e| e.to_string())?;
    if json {
        outln!("{}", explain_to_json(&report).to_pretty_string());
    } else {
        print_explain(&report);
    }
    Ok(())
}

pub fn cmd_calibrate(args: &[String]) -> Result<(), String> {
    let mut path_a: Option<String> = None;
    let mut compare_path: Option<String> = None;
    let mut input_path: Option<String> = None;
    let mut output: Option<String> = None;
    let mut positive: Option<String> = None;
    let mut strict_missing = false;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => input_path = Some(next_arg(args, &mut i, "--input")?.to_string()),
            "--compare" => compare_path = Some(next_arg(args, &mut i, "--compare")?.to_string()),
            "--output" | "-o" => output = Some(next_arg(args, &mut i, "--output")?.to_string()),
            "--positive" => positive = Some(next_arg(args, &mut i, "--positive")?.to_string()),
            "--strict-missing" => strict_missing = true,
            "--json" => json = true,
            a if a.starts_with('-') => return Err(format!("unknown flag '{}'", a)),
            a => {
                if path_a.is_none() {
                    path_a = Some(a.to_string());
                } else {
                    return Err(format!("unexpected positional argument '{}'", a));
                }
            }
        }
        i += 1;
    }

    let path_a = path_a.ok_or_else(|| "calibrate requires <graph.json>".to_string())?;
    let input_path =
        input_path.ok_or_else(|| "calibrate requires --input <file.jsonl|->".to_string())?;
    let output = output.ok_or_else(|| "calibrate requires --output <node>".to_string())?;

    let graph_a = load_graph(&path_a)?;
    let graph_b = match compare_path.as_deref() {
        Some(p) => Some(load_graph(p)?),
        None => None,
    };
    let raw = read_jsonl_input(&input_path)?;
    let mut records = parse_labeled_jsonl(&raw).map_err(|e| e.to_string())?;
    if strict_missing {
        for rec in &mut records {
            rec.state.strict_missing = true;
        }
    }
    let report = calibrate_corpus(
        &graph_a,
        graph_b.as_ref(),
        &records,
        &output,
        positive.as_deref(),
    )
    .map_err(|e| e.to_string())?;

    if json {
        outln!("{}", calibrate_to_json(&report).to_pretty_string());
    } else {
        print_calibrate(&report);
    }
    Ok(())
}

pub fn cmd_tune(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut input_path: Option<String> = None;
    let mut axis: Option<String> = None;
    let mut direction: BTreeMap<String, Rational> = BTreeMap::new();
    let mut origin: BTreeMap<String, Rational> = BTreeMap::new();
    let mut min_val: Option<Rational> = None;
    let mut max_val: Option<Rational> = None;
    let mut output: Option<String> = None;
    let mut positive: Option<String> = None;
    let mut objective = TuneObjective::F1;
    let mut fp_cost = Rational::ONE;
    let mut fn_cost = Rational::ONE;
    let mut constraints = TuneConstraints::default();
    let mut held_out_path: Option<String> = None;
    let mut folds: Option<usize> = None;
    let mut strict_missing = false;
    let mut html_out: Option<String> = None;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => input_path = Some(next_arg(args, &mut i, "--input")?.to_string()),
            "--param" | "--axis" | "-p" => {
                axis = Some(next_arg(args, &mut i, "--param")?.to_string())
            }
            "--direction" => {
                let raw = next_arg(args, &mut i, "--direction")?;
                insert_rational_entries(&mut direction, raw, "--direction")?;
            }
            "--origin" => {
                let raw = next_arg(args, &mut i, "--origin")?;
                insert_rational_entries(&mut origin, raw, "--origin")?;
            }
            "--min" => {
                min_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--max" => {
                max_val = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max")?)
                        .map_err(|e| e.to_string())?,
                );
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
            "--folds" => {
                let raw_k = next_arg(args, &mut i, "--folds")?;
                let k: usize = raw_k.parse().map_err(|_| {
                    format!("invalid --folds value '{}': expected integer >= 2", raw_k)
                })?;
                if k < 2 {
                    return Err(format!("--folds must be >= 2, got {}", k));
                }
                folds = Some(k);
            }
            "--strict-missing" => strict_missing = true,
            "--html" => html_out = Some(next_arg(args, &mut i, "--html")?.to_string()),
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

    let path = path.ok_or_else(|| "tune requires <graph.json>".to_string())?;
    let input_path =
        input_path.ok_or_else(|| "tune requires --input <file.jsonl|->".to_string())?;
    let has_dir = !direction.is_empty();
    if axis.is_some() && has_dir {
        return Err(
            "tune accepts either --param <axis> or --direction <p=d,...>, not both".to_string(),
        );
    }
    if axis.is_none() && !has_dir {
        return Err("tune requires --param <axis> or --direction <p=d,...>".to_string());
    }
    if !has_dir && !origin.is_empty() {
        return Err("--origin is only valid together with --direction".to_string());
    }
    let output = output.ok_or_else(|| "tune requires --output <node>".to_string())?;
    let positive = positive.ok_or_else(|| "tune requires --positive <label>".to_string())?;

    if input_path == "-" && held_out_path.as_deref() == Some("-") {
        return Err("--input and --held-out cannot both read from stdin ('-')".to_string());
    }
    let graph = load_graph(&path)?;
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

    if has_dir {
        let (resolved_origin, active_direction, _) =
            resolve_param_line(&graph, &origin, &direction).map_err(|e| e.to_string())?;
        let (t_lo, t_hi) = match (min_val, max_val) {
            (Some(lo), Some(hi)) => (lo, hi),
            (opt_lo, opt_hi) => {
                let mut bounds = BTreeMap::new();
                for name in active_direction.keys() {
                    let def = graph
                        .param_def(name)
                        .expect("validated by resolve_param_line");
                    let lo = def.min.ok_or_else(|| {
                        format!(
                            "parameter '{}' has no declared min bound; supply --min and --max",
                            name
                        )
                    })?;
                    let hi = def.max.ok_or_else(|| {
                        format!(
                            "parameter '{}' has no declared max bound; supply --min and --max",
                            name
                        )
                    })?;
                    bounds.insert(name.clone(), (lo, hi));
                }
                let (box_lo, box_hi) =
                    box_line_bounds(&resolved_origin, &active_direction, &bounds)
                        .map_err(|e| e.to_string())?;
                (opt_lo.unwrap_or(box_lo), opt_hi.unwrap_or(box_hi))
            }
        };

        let line_report = tune_line(
            &graph,
            &resolved_origin,
            &active_direction,
            t_lo,
            t_hi,
            &records,
            &output,
            &positive,
            objective,
            fp_cost,
            fn_cost,
            &constraints,
        )
        .map_err(|e| e.to_string())?;

        let held_out_eval: Option<Option<EvalSummary>> = match held_out_records.as_deref() {
            Some(ho_recs) => match &line_report.best_point {
                Some(pt) => Some(Some(
                    evaluate_held_out_line(
                        &graph, pt, ho_recs, &output, &positive, fp_cost, fn_cost,
                    )
                    .map_err(|e| e.to_string())?,
                )),
                None => Some(None),
            },
            None => None,
        };

        let kfold_report: Option<KFoldReport1D> = match folds {
            Some(k) => Some(
                kfold_tune_line(
                    &graph,
                    &resolved_origin,
                    &active_direction,
                    t_lo,
                    t_hi,
                    &records,
                    &output,
                    &positive,
                    objective,
                    fp_cost,
                    fn_cost,
                    &constraints,
                    k,
                )
                .map_err(|e| e.to_string())?,
            ),
            None => None,
        };

        if let Some(html_path) = &html_out {
            let html = render_tune_html(&line_report.report);
            fs::write(html_path, html)
                .map_err(|e| format!("failed to write '{}': {}", html_path, e))?;
            if !json {
                outln!("Wrote interactive tuning chart to {}", html_path);
            }
        }

        if json {
            outln!(
                "{}",
                tune_line_to_json(
                    &line_report,
                    held_out_eval.as_ref().map(|o| o.as_ref()),
                    kfold_report.as_ref(),
                )
                .to_pretty_string()
            );
        } else {
            let orig_s: Vec<String> = line_report
                .origin
                .iter()
                .map(|(k, v)| format!("{}={}", k, format_human_rational(*v)))
                .collect();
            let dir_s: Vec<String> = line_report
                .direction
                .iter()
                .map(|(k, v)| format!("{}={}", k, format_human_rational(*v)))
                .collect();
            outln!("Line origin:    {}", orig_s.join(", "));
            outln!("Line direction: {}", dir_s.join(", "));
            if let Some(pt) = &line_report.best_point {
                let pt_s: Vec<String> = pt
                    .iter()
                    .map(|(k, v)| format!("{}={}", k, format_human_rational(*v)))
                    .collect();
                outln!("Best point:     {}", pt_s.join(", "));
            }
            print_tune(
                &line_report.report,
                held_out_eval.as_ref().and_then(|o| o.as_ref()),
                kfold_report.as_ref(),
            );
        }

        return if line_report.report.best.is_some() {
            Ok(0)
        } else {
            Ok(2)
        };
    }

    let axis = axis.expect("checked above");
    let (lo, hi) = resolve_axis_bounds(&graph, &axis, min_val, max_val)?;

    let report = tune_1d(
        &graph,
        &axis,
        lo,
        hi,
        &records,
        &output,
        &positive,
        objective,
        fp_cost,
        fn_cost,
        &constraints,
    )
    .map_err(|e| e.to_string())?;

    let held_out_eval: Option<Option<EvalSummary>> = match held_out_records.as_deref() {
        Some(ho_recs) => match &report.best {
            Some(b) => Some(Some(
                evaluate_held_out_1d(
                    &graph, &axis, b.witness, ho_recs, &output, &positive, fp_cost, fn_cost,
                )
                .map_err(|e| e.to_string())?,
            )),
            None => Some(None),
        },
        None => None,
    };

    let kfold_report: Option<KFoldReport1D> = match folds {
        Some(k) => Some(
            kfold_tune_1d(
                &graph,
                &axis,
                lo,
                hi,
                &records,
                &output,
                &positive,
                objective,
                fp_cost,
                fn_cost,
                &constraints,
                k,
            )
            .map_err(|e| e.to_string())?,
        ),
        None => None,
    };

    if let Some(html_path) = &html_out {
        let html = render_tune_html(&report);
        fs::write(html_path, html)
            .map_err(|e| format!("failed to write '{}': {}", html_path, e))?;
        if !json {
            outln!("Wrote interactive tuning chart to {}", html_path);
        }
    }

    if json {
        outln!(
            "{}",
            tune_to_json(
                &report,
                held_out_eval.as_ref().map(|o| o.as_ref()),
                kfold_report.as_ref(),
            )
            .to_pretty_string()
        );
    } else {
        print_tune(
            &report,
            held_out_eval.as_ref().and_then(|o| o.as_ref()),
            kfold_report.as_ref(),
        );
    }

    if report.best.is_some() {
        Ok(0)
    } else {
        Ok(2)
    }
}

// --- JSON Serializers ---

fn binary_metrics_to_json(b: &BinaryMetrics) -> JsonValue {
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

fn single_cal_to_json(c: &SingleCalibration) -> JsonValue {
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
            Some(b) => binary_metrics_to_json(b),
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
                        "active_branches".to_string(),
                        set_to_json(&ef.active_branches),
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
                    em.insert(
                        "flip_detail".to_string(),
                        match &ef.flip_detail {
                            Some(s) => JsonValue::Str(s.clone()),
                            None => JsonValue::Null,
                        },
                    );
                    JsonValue::Object(em)
                })
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

fn calibrate_to_json(r: &CalibrateReport) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    m.insert("output".to_string(), JsonValue::Str(r.output.clone()));
    m.insert(
        "positive_label".to_string(),
        match &r.positive_label {
            Some(s) => JsonValue::Str(s.clone()),
            None => JsonValue::Null,
        },
    );
    m.insert("primary".to_string(), single_cal_to_json(&r.primary));
    if let Some(cmp) = &r.comparison {
        let mut cm = BTreeMap::new();
        cm.insert("graph_b".to_string(), single_cal_to_json(&cmp.graph_b));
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
            "still_wrong_ids".to_string(),
            JsonValue::Array(
                cmp.still_wrong_ids
                    .iter()
                    .map(|s| JsonValue::Str(s.clone()))
                    .collect(),
            ),
        );
        cm.insert(
            "accuracy_delta".to_string(),
            opt_rat_json(cmp.accuracy_delta),
        );
        cm.insert(
            "fp_delta".to_string(),
            match cmp.fp_delta {
                Some(d) => JsonValue::Int(d as i128),
                None => JsonValue::Null,
            },
        );
        cm.insert(
            "fn_delta".to_string(),
            match cmp.fn_delta {
                Some(d) => JsonValue::Int(d as i128),
                None => JsonValue::Null,
            },
        );
        m.insert("comparison".to_string(), JsonValue::Object(cm));
    }
    JsonValue::Object(m)
}

fn tune_interval_to_json(iv: &TuneInterval) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("index".to_string(), JsonValue::Int(iv.index as i128));
    m.insert(
        "interval".to_string(),
        JsonValue::Str(iv.interval.to_notation()),
    );
    m.insert(
        "lo".to_string(),
        JsonValue::Str(iv.interval.lo.to_exact_string()),
    );
    m.insert("lo_inc".to_string(), JsonValue::Bool(iv.interval.lo_inc));
    m.insert(
        "hi".to_string(),
        JsonValue::Str(iv.interval.hi.to_exact_string()),
    );
    m.insert("hi_inc".to_string(), JsonValue::Bool(iv.interval.hi_inc));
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
    m.insert(
        "simple_witness".to_string(),
        JsonValue::Str(iv.simple_witness.to_exact_string()),
    );
    m.insert("tp".to_string(), JsonValue::Int(iv.tp as i128));
    m.insert("fp".to_string(), JsonValue::Int(iv.fp as i128));
    m.insert("tn".to_string(), JsonValue::Int(iv.tn as i128));
    m.insert("fn".to_string(), JsonValue::Int(iv.fn_count as i128));
    m.insert(
        "unresolved".to_string(),
        JsonValue::Int(iv.unresolved as i128),
    );
    m.insert(
        "outside_scope".to_string(),
        JsonValue::Int(iv.outside_scope as i128),
    );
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

fn tune_to_json(
    r: &TuneReport,
    held_out: Option<Option<&EvalSummary>>,
    kfold: Option<&KFoldReport1D>,
) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    m.insert("graph_id".to_string(), JsonValue::Str(r.graph_id.clone()));
    m.insert("axis".to_string(), JsonValue::Str(r.axis.clone()));
    m.insert("lo".to_string(), JsonValue::Str(r.lo.to_exact_string()));
    m.insert("hi".to_string(), JsonValue::Str(r.hi.to_exact_string()));
    m.insert("output".to_string(), JsonValue::Str(r.output.clone()));
    m.insert(
        "positive_label".to_string(),
        JsonValue::Str(r.positive_label.clone()),
    );
    m.insert(
        "objective".to_string(),
        JsonValue::Str(r.objective.as_str().to_string()),
    );
    m.insert(
        "fp_cost".to_string(),
        JsonValue::Str(r.fp_cost.to_exact_string()),
    );
    m.insert(
        "fn_cost".to_string(),
        JsonValue::Str(r.fn_cost.to_exact_string()),
    );
    m.insert(
        "total_records".to_string(),
        JsonValue::Int(r.total_records as i128),
    );
    m.insert(
        "evaluated_records".to_string(),
        JsonValue::Int(r.evaluated_records as i128),
    );
    m.insert(
        "skipped_unlabeled".to_string(),
        JsonValue::Int(r.skipped_unlabeled as i128),
    );
    m.insert(
        "best".to_string(),
        match &r.best {
            Some(b) => tune_interval_to_json(b),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "pareto_frontier".to_string(),
        JsonValue::Array(
            r.pareto_frontier
                .iter()
                .map(tune_interval_to_json)
                .collect(),
        ),
    );
    m.insert(
        "intervals".to_string(),
        JsonValue::Array(r.intervals.iter().map(tune_interval_to_json).collect()),
    );
    if let Some(ho) = held_out {
        m.insert(
            "held_out".to_string(),
            match ho {
                Some(s) => eval_summary_json(s),
                None => JsonValue::Null,
            },
        );
    }
    if let Some(kf) = kfold {
        m.insert("kfold".to_string(), kfold_1d_json(kf));
    }
    JsonValue::Object(m)
}

fn tune_line_to_json(
    r: &TuneLineReport,
    held_out: Option<Option<&EvalSummary>>,
    kfold: Option<&KFoldReport1D>,
) -> JsonValue {
    let JsonValue::Object(mut m) = tune_to_json(&r.report, held_out, kfold) else {
        unreachable!("tune_to_json returns JsonValue::Object");
    };
    m.insert("origin".to_string(), point_map_json(&r.origin));
    m.insert("direction".to_string(), point_map_json(&r.direction));
    m.insert(
        "best_point".to_string(),
        match &r.best_point {
            Some(pt) => point_map_json(pt),
            None => JsonValue::Null,
        },
    );
    JsonValue::Object(m)
}

fn explain_to_json(r: &ExplainReport) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    m.insert("graph_id".to_string(), JsonValue::Str(r.graph_id.clone()));
    m.insert(
        "graph_title".to_string(),
        JsonValue::Str(r.graph_title.clone()),
    );
    m.insert(
        "stability".to_string(),
        JsonValue::Str(r.stability.as_str().to_string()),
    );
    m.insert("headline".to_string(), JsonValue::Str(r.headline.clone()));
    m.insert(
        "decision_lines".to_string(),
        JsonValue::Array(
            r.decision_lines
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    m.insert(
        "stability_summary".to_string(),
        JsonValue::Str(r.stability_summary.clone()),
    );
    m.insert(
        "closest_tipping_point".to_string(),
        match &r.closest_tipping_point {
            Some(s) => JsonValue::Str(s.clone()),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "base_outputs".to_string(),
        JsonValue::Object(
            r.base_outputs
                .iter()
                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                .collect(),
        ),
    );
    m.insert("defaulted".to_string(), set_to_json(&r.defaulted));
    m.insert(
        "active_branches".to_string(),
        set_to_json(&r.active_branches),
    );
    m.insert(
        "active_rules".to_string(),
        JsonValue::Array(
            r.active_rules
                .iter()
                .map(|rn| {
                    let mut rm = BTreeMap::new();
                    rm.insert("node_id".to_string(), JsonValue::Str(rn.node_id.clone()));
                    rm.insert(
                        "description".to_string(),
                        match &rn.description {
                            Some(d) => JsonValue::Str(d.clone()),
                            None => JsonValue::Null,
                        },
                    );
                    rm.insert(
                        "citations".to_string(),
                        JsonValue::Array(
                            rn.citations
                                .iter()
                                .map(|c| JsonValue::Str(c.clone()))
                                .collect(),
                        ),
                    );
                    JsonValue::Object(rm)
                })
                .collect(),
        ),
    );
    m.insert(
        "recommendation".to_string(),
        match &r.recommendation {
            Some(rec) => {
                let mut rm = BTreeMap::new();
                rm.insert("axis".to_string(), JsonValue::Str(rec.axis.clone()));
                rm.insert(
                    "current_value".to_string(),
                    JsonValue::Str(rec.current_value.to_exact_string()),
                );
                rm.insert(
                    "exact_target".to_string(),
                    JsonValue::Str(rec.exact_target.to_exact_string()),
                );
                rm.insert(
                    "exact_delta".to_string(),
                    JsonValue::Str(rec.exact_delta.to_exact_string()),
                );
                rm.insert("attained".to_string(), JsonValue::Bool(rec.attained));
                rm.insert(
                    "actionable_target".to_string(),
                    opt_rat_json(rec.actionable_target),
                );
                rm.insert(
                    "actionable_delta".to_string(),
                    opt_rat_json(rec.actionable_delta),
                );
                rm.insert("step".to_string(), opt_rat_json(rec.step));
                rm.insert("summary".to_string(), JsonValue::Str(rec.summary.clone()));
                JsonValue::Object(rm)
            }
            None => JsonValue::Null,
        },
    );
    m.insert(
        "set_axes".to_string(),
        JsonValue::Array(
            r.sensitivity
                .set_axes
                .iter()
                .map(set_axis_sensitivity_json)
                .collect(),
        ),
    );
    m.insert(
        "set_recommendation".to_string(),
        match &r.set_recommendation {
            Some(rec) => {
                let mut rm = BTreeMap::new();
                rm.insert("axis".to_string(), JsonValue::Str(rec.axis.clone()));
                rm.insert("current_set".to_string(), set_to_json(&rec.current_set));
                rm.insert("target_set".to_string(), set_to_json(&rec.target_set));
                rm.insert(
                    "add".to_string(),
                    JsonValue::Array(rec.add.iter().map(|s| JsonValue::Str(s.clone())).collect()),
                );
                rm.insert(
                    "remove".to_string(),
                    JsonValue::Array(
                        rec.remove
                            .iter()
                            .map(|s| JsonValue::Str(s.clone()))
                            .collect(),
                    ),
                );
                rm.insert("distance".to_string(), JsonValue::Int(rec.distance as i128));
                rm.insert("summary".to_string(), JsonValue::Str(rec.summary.clone()));
                JsonValue::Object(rm)
            }
            None => JsonValue::Null,
        },
    );
    JsonValue::Object(m)
}

// --- Human-Readable Printers ---

fn print_explain(r: &ExplainReport) {
    outln!("=== {} ({}) ===", r.graph_title, r.graph_id);
    outln!("{}", r.headline);
    outln!();
    outln!("Verdict:");
    for line in &r.decision_lines {
        outln!("  - {}", line);
    }
    if !r.defaulted.is_empty() {
        let defs: Vec<&str> = r.defaulted.iter().map(|s| s.as_str()).collect();
        outln!();
        outln!(
            "Defaulted inputs (omitted, evaluated at declared defaults): {}",
            defs.join(", ")
        );
    }
    outln!();
    outln!("Stability: {}", r.stability_summary);
    if let Some(tip) = &r.closest_tipping_point {
        outln!("Closest tipping point: {}", tip);
    }
    if let Some(rec) = &r.recommendation {
        outln!();
        outln!("How to change the outcome:");
        outln!("  -> {}", rec.summary);
        if let Some(srec) = &r.set_recommendation {
            outln!("  -> (set edit) {}", srec.summary);
        }
    } else if let Some(srec) = &r.set_recommendation {
        outln!();
        outln!("How to change the outcome:");
        outln!("  -> {}", srec.summary);
    }
    if !r.active_rules.is_empty() {
        outln!();
        outln!("Rules that drove this decision:");
        for rn in &r.active_rules {
            let desc = rn.description.as_deref().unwrap_or("(no description)");
            let cites = if rn.citations.is_empty() {
                String::new()
            } else {
                format!(" [{}]", rn.citations.join(", "))
            };
            outln!("  - {}: {}{}", rn.node_id, desc, cites);
        }
    }
}

fn print_single_cal(label: &str, c: &SingleCalibration) {
    outln!(
        "{} ({}): {} labeled | {} determined ({} unresolved, {} outsideScope)",
        label,
        c.graph_id,
        c.labeled_records,
        c.determined_records,
        c.unresolved_records,
        c.outside_scope_records
    );
    outln!(
        "  Accuracy: {} ({}/{} determined)",
        fmt_opt_pct(c.accuracy),
        c.correct_records,
        c.determined_records
    );
    if let Some(b) = &c.binary {
        outln!(
            "  Binary (positive=\"{}\"): TP={} FP={} TN={} FN={}",
            b.positive_label,
            b.tp,
            b.fp,
            b.tn,
            b.fn_count
        );
        outln!(
            "    Precision={} | Recall={} | FPR={} | F1={}",
            fmt_opt_pct(b.precision),
            fmt_opt_pct(b.recall),
            fmt_opt_pct(b.fpr),
            fmt_opt_pct(b.f1)
        );
    }
    if !c.branch_blame.is_empty() {
        outln!("  Branch blame (top error contributors):");
        for bb in c.branch_blame.iter().take(6) {
            outln!(
                "    - {:<34} total={:<3} ok={:<3} err={:<3} (FP={}, FN={})",
                bb.branch_id,
                bb.total,
                bb.correct,
                bb.incorrect,
                bb.fp,
                bb.fn_count
            );
        }
    }
    if !c.error_forensics.is_empty() {
        outln!(
            "  Error forensics ({} misclassified / non-determined):",
            c.error_forensics.len()
        );
        for ef in &c.error_forensics {
            let margin_str = match (
                &ef.closest_axis,
                ef.closest_delta,
                ef.closest_normalized_margin,
            ) {
                (Some(ax), Some(delta), Some(norm)) => format!(
                    "closest={} ({}, {} of range)",
                    ax,
                    format_human_rational(delta),
                    format_pct(norm)
                ),
                _ => "no single-axis flip (structural/override)".to_string(),
            };
            outln!(
                "    - {} [{} | {}]: expected={} got={} | {}",
                ef.id,
                ef.error_kind.as_str(),
                ef.margin_class.as_str(),
                ef.expected,
                ef.predicted,
                margin_str
            );
        }
    }
}

fn print_calibrate(r: &CalibrateReport) {
    outln!("Calibration report for output '{}':", r.output);
    print_single_cal("Primary", &r.primary);
    if let Some(cmp) = &r.comparison {
        outln!();
        print_single_cal("Compare", &cmp.graph_b);
        outln!();
        outln!("Comparison summary:");
        if let Some(d) = cmp.accuracy_delta {
            outln!("  Accuracy delta: {}", format_pct(d));
        }
        if let (Some(fp_d), Some(fn_d)) = (cmp.fp_delta, cmp.fn_delta) {
            outln!("  FP delta: {:+} | FN delta: {:+}", fp_d, fn_d);
        }
        outln!(
            "  Fixed ({}): {}",
            cmp.fixed_ids.len(),
            if cmp.fixed_ids.is_empty() {
                "none".to_string()
            } else {
                cmp.fixed_ids.join(", ")
            }
        );
        outln!(
            "  Regressed ({}): {}",
            cmp.regressed_ids.len(),
            if cmp.regressed_ids.is_empty() {
                "none".to_string()
            } else {
                cmp.regressed_ids.join(", ")
            }
        );
    }
}

fn print_tune(r: &TuneReport, held_out: Option<&EvalSummary>, kfold: Option<&KFoldReport1D>) {
    outln!(
        "Exact 1D Parameter Tune: {} | {} ∈ [{}, {}] | {} == \"{}\" | objective={}",
        r.graph_id,
        r.axis,
        format_human_rational(r.lo),
        format_human_rational(r.hi),
        r.output,
        r.positive_label,
        r.objective.as_str()
    );
    outln!(
        "Evaluated {} labeled records ({} skipped) -> {} exact constant-confusion intervals",
        r.evaluated_records,
        r.skipped_unlabeled,
        r.intervals.len()
    );
    outln!();
    match &r.best {
        Some(b) => {
            outln!(
                "OPTIMAL INTERVAL: {} ∈ {}  (width {}, margin {} ({}), witness {})",
                r.axis,
                b.interval.to_notation(),
                format_human_rational(b.width),
                format_pct(b.margin),
                b.margin,
                format_human_rational(b.witness)
            );
            if b.simple_witness != b.witness {
                outln!(
                    "  Simple witness: {}={} (den {})",
                    r.axis,
                    b.simple_witness.to_exact_string(),
                    b.simple_witness.den()
                );
            }
            outln!(
                "  Counts: TP={} FP={} TN={} FN={} (unresolved={}, outsideScope={})",
                b.tp,
                b.fp,
                b.tn,
                b.fn_count,
                b.unresolved,
                b.outside_scope
            );
            outln!(
                "  Metrics: Precision={} | Recall={} | FPR={} | F1={} | Cost={}",
                fmt_opt_pct(b.precision),
                fmt_opt_pct(b.recall),
                fmt_opt_pct(b.fpr),
                fmt_opt_pct(b.f1),
                format_human_rational(b.weighted_cost)
            );
            if !b.left_flip_ids.is_empty() || !b.right_flip_ids.is_empty() {
                outln!(
                    "  Boundary records: left=[{}] | right=[{}]",
                    b.left_flip_ids.join(", "),
                    b.right_flip_ids.join(", ")
                );
            }
        }
        None => {
            outln!("NO FEASIBLE INTERVAL satisfies the requested constraints.");
        }
    }
    if let Some(ho) = held_out {
        outln!();
        outln!(
            "HELD-OUT EVALUATION ({} labeled, {} determined | unresolved={}, outsideScope={}):",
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
    if let Some(kf) = kfold {
        outln!();
        outln!(
            "K-FOLD CROSS-VALIDATION (k={}, {}/{} folds feasible):",
            kf.k,
            kf.evaluated_folds,
            kf.k
        );
        for f in &kf.folds {
            match (&f.train, &f.val, f.best_witness, f.best_margin) {
                (Some(tr), Some(va), Some(w), Some(m)) => {
                    outln!(
                        "  Fold {}: witness={} margin={} | train TP={} FP={} TN={} FN={} (F1={}) | val TP={} FP={} TN={} FN={} (F1={})",
                        f.fold,
                        format_human_rational(w),
                        format_pct(m),
                        tr.tp, tr.fp, tr.tn, tr.fn_count, fmt_opt_pct(tr.f1),
                        va.tp, va.fp, va.tn, va.fn_count, fmt_opt_pct(va.f1)
                    );
                }
                _ => {
                    outln!(
                        "  Fold {}: INFEASIBLE (train={}, val={})",
                        f.fold,
                        f.train_records,
                        f.val_records
                    );
                }
            }
        }
        outln!(
            "  Aggregate validation: TP={} FP={} TN={} FN={} (unresolved={}, outsideScope={}) | Precision={} | Recall={} | FPR={} | F1={}",
            kf.aggregate_val.tp,
            kf.aggregate_val.fp,
            kf.aggregate_val.tn,
            kf.aggregate_val.fn_count,
            kf.aggregate_val.unresolved,
            kf.aggregate_val.outside_scope,
            fmt_opt_pct(kf.aggregate_val.precision),
            fmt_opt_pct(kf.aggregate_val.recall),
            fmt_opt_pct(kf.aggregate_val.fpr),
            fmt_opt_pct(kf.aggregate_val.f1),
        );
        if kf.consensus.empty {
            outln!("  Exact consensus across all {} folds: EMPTY (no parameter value is simultaneously optimal in every fold)", kf.k);
        } else {
            let ivs: Vec<String> = kf
                .consensus
                .intervals
                .iter()
                .map(|iv| iv.to_notation())
                .collect();
            outln!(
                "  Exact consensus across all {} folds: {} (width {}, {} of range)",
                kf.k,
                ivs.join(" ∪ "),
                format_human_rational(kf.consensus.total_width),
                format_pct(kf.consensus.width_fraction),
            );
            if let (Some(w), Some(m)) = (kf.consensus.witness, kf.consensus.margin) {
                outln!(
                    "  Consensus witness: {}={} | box margin: {} ({})",
                    r.axis,
                    format_human_rational(w),
                    format_pct(m),
                    m
                );
            }
        }
    }
    if !r.pareto_frontier.is_empty() {
        outln!();
        outln!("Exact (FPR, Recall) Pareto frontier:");
        for iv in &r.pareto_frontier {
            outln!(
                "  - {:<20} witness={:<12} FPR={:<16} Recall={:<16} Precision={}",
                iv.interval.to_notation(),
                format_human_rational(iv.witness),
                fmt_opt_pct(iv.fpr),
                fmt_opt_pct(iv.recall),
                fmt_opt_pct(iv.precision)
            );
        }
    }
}
