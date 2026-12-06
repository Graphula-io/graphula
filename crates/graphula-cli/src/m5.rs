use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};

use graphula_core::{
    format_human_rational, format_pct, format_pct_wide, parse_labeled_jsonl,
    render_tune_2d_3d_html, render_tune_2d_html, tune_2d, tune_regions_2d_json, TuneCell2D,
    TuneConstraints, TuneObjective, TuneReport2D, DEFAULT_MAX_TUNE_CELLS_2D,
    MAX_LISTED_TUNE_CELLS_2D,
};
use graphula_ir::{FormulaGraph, JsonValue, Rational, SCHEMA_V1};

use crate::{load_graph, next_arg, point2d_to_json};

fn resolve_bounds(
    graph: &FormulaGraph,
    axis: &str,
    min_opt: Option<Rational>,
    max_opt: Option<Rational>,
) -> Result<(Rational, Rational), String> {
    let pdef = graph
        .param_def(axis)
        .ok_or_else(|| format!("unknown tune parameter '{}'", axis))?;
    let lo = min_opt
        .or(pdef.min)
        .ok_or_else(|| format!("missing min bound for parameter '{}'", axis))?;
    let hi = max_opt
        .or(pdef.max)
        .ok_or_else(|| format!("missing max bound for parameter '{}'", axis))?;
    Ok((lo, hi))
}

fn read_jsonl_input(input_path: &str) -> Result<String, String> {
    if input_path == "-" {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed to read stdin: {}", e))?;
        Ok(buf)
    } else {
        fs::read_to_string(input_path)
            .map_err(|e| format!("failed to read '{}': {}", input_path, e))
    }
}

pub fn cmd_tune2d(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut input_path: Option<String> = None;
    let mut axis_x: Option<String> = None;
    let mut min_x: Option<Rational> = None;
    let mut max_x: Option<Rational> = None;
    let mut axis_y: Option<String> = None;
    let mut min_y: Option<Rational> = None;
    let mut max_y: Option<Rational> = None;
    let mut max_cells = DEFAULT_MAX_TUNE_CELLS_2D;
    let mut output: Option<String> = None;
    let mut positive: Option<String> = None;
    let mut objective = TuneObjective::F1;
    let mut fp_cost = Rational::ONE;
    let mut fn_cost = Rational::ONE;
    let mut constraints = TuneConstraints::default();
    let mut strict_missing = false;
    let mut html_out: Option<String> = None;
    let mut html_3d_out: Option<String> = None;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => input_path = Some(next_arg(args, &mut i, "--input")?.to_string()),
            "--param-x" | "--axis-x" => {
                axis_x = Some(next_arg(args, &mut i, "--param-x")?.to_string())
            }
            "--min-x" => {
                min_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-x")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--max-x" => {
                max_x = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-x")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--param-y" | "--axis-y" => {
                axis_y = Some(next_arg(args, &mut i, "--param-y")?.to_string())
            }
            "--min-y" => {
                min_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--min-y")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--max-y" => {
                max_y = Some(
                    Rational::parse_exact(next_arg(args, &mut i, "--max-y")?)
                        .map_err(|e| e.to_string())?,
                );
            }
            "--max-cells" => {
                max_cells = next_arg(args, &mut i, "--max-cells")?
                    .parse::<usize>()
                    .map_err(|_| "--max-cells expects a non-negative integer".to_string())?;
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
            "--strict-missing" => strict_missing = true,
            "--html" => html_out = Some(next_arg(args, &mut i, "--html")?.to_string()),
            "--html-3d" => html_3d_out = Some(next_arg(args, &mut i, "--html-3d")?.to_string()),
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

    let path = path.ok_or_else(|| "tune2d requires <graph.json>".to_string())?;
    let input_path =
        input_path.ok_or_else(|| "tune2d requires --input <file.jsonl|->".to_string())?;
    let ax = axis_x.ok_or_else(|| "tune2d requires --param-x <axis>".to_string())?;
    let ay = axis_y.ok_or_else(|| "tune2d requires --param-y <axis>".to_string())?;
    let output = output.ok_or_else(|| "tune2d requires --output <node>".to_string())?;
    let positive = positive.ok_or_else(|| "tune2d requires --positive <label>".to_string())?;

    let graph = load_graph(&path)?;
    let (x_lo, x_hi) = resolve_bounds(&graph, &ax, min_x, max_x)?;
    let (y_lo, y_hi) = resolve_bounds(&graph, &ay, min_y, max_y)?;
    let raw = read_jsonl_input(&input_path)?;
    let mut records = parse_labeled_jsonl(&raw).map_err(|e| e.to_string())?;
    if strict_missing {
        for rec in &mut records {
            rec.state.strict_missing = true;
        }
    }

    let report = tune_2d(
        &graph,
        &ax,
        x_lo,
        x_hi,
        &ay,
        y_lo,
        y_hi,
        &records,
        &output,
        &positive,
        objective,
        fp_cost,
        fn_cost,
        &constraints,
        max_cells,
    )
    .map_err(|e| e.to_string())?;

    if let Some(html_path) = &html_out {
        let html = render_tune_2d_html(&report);
        fs::write(html_path, html)
            .map_err(|e| format!("failed to write '{}': {}", html_path, e))?;
        if !json {
            println!("Wrote interactive 2D tuning heatmap to {}", html_path);
        }
    }
    if let Some(html3d_path) = &html_3d_out {
        let html = render_tune_2d_3d_html(&report);
        fs::write(html3d_path, html)
            .map_err(|e| format!("failed to write '{}': {}", html3d_path, e))?;
        if !json {
            println!("Wrote interactive 3D tuning plateau to {}", html3d_path);
        }
    }

    if json {
        println!("{}", tune2d_to_json(&report).to_pretty_string());
    } else {
        print_tune2d(&report);
    }

    if report.best.is_some() {
        Ok(0)
    } else {
        Ok(2)
    }
}

fn opt_rat_json(r: Option<Rational>) -> JsonValue {
    match r {
        Some(v) => JsonValue::Str(v.to_exact_string()),
        None => JsonValue::Null,
    }
}

fn tune_cell_2d_to_json(c: &TuneCell2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("index".to_string(), JsonValue::Int(c.index as i128));
    m.insert(
        "vertices".to_string(),
        JsonValue::Array(
            c.polygon
                .vertices
                .iter()
                .copied()
                .map(point2d_to_json)
                .collect(),
        ),
    );
    m.insert("area".to_string(), JsonValue::Str(c.area.to_exact_string()));
    m.insert(
        "area_fraction".to_string(),
        JsonValue::Str(c.area_fraction.to_exact_string()),
    );
    m.insert("witness".to_string(), point2d_to_json(c.witness));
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

fn tune2d_to_json(r: &TuneReport2D) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    m.insert("graph_id".to_string(), JsonValue::Str(r.graph_id.clone()));
    m.insert("axis_x".to_string(), JsonValue::Str(r.axis_x.clone()));
    m.insert("x_lo".to_string(), JsonValue::Str(r.x_lo.to_exact_string()));
    m.insert("x_hi".to_string(), JsonValue::Str(r.x_hi.to_exact_string()));
    m.insert("axis_y".to_string(), JsonValue::Str(r.axis_y.clone()));
    m.insert("y_lo".to_string(), JsonValue::Str(r.y_lo.to_exact_string()));
    m.insert("y_hi".to_string(), JsonValue::Str(r.y_hi.to_exact_string()));
    m.insert(
        "total_area".to_string(),
        JsonValue::Str(r.total_area.to_exact_string()),
    );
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
        "separating_lines_count".to_string(),
        JsonValue::Int(r.separating_lines_count as i128),
    );
    m.insert(
        "cells_count".to_string(),
        JsonValue::Int(r.cells_count as i128),
    );
    m.insert("cells_listed".to_string(), JsonValue::Bool(r.cells_listed));
    let mut counters = BTreeMap::new();
    for (name, count) in r.counters.entries() {
        counters.insert(name.to_string(), JsonValue::Int(count as i128));
    }
    m.insert("counters".to_string(), JsonValue::Object(counters));
    for (key, value) in tune_regions_2d_json(r, &tune_cell_2d_to_json) {
        m.insert(key, value);
    }
    m.insert(
        "optimal_area_fraction".to_string(),
        JsonValue::Str(r.optimal_area_fraction.to_exact_string()),
    );
    m.insert(
        "optimal_cells_count".to_string(),
        JsonValue::Int(r.optimal_cells_count as i128),
    );
    m.insert(
        "best".to_string(),
        match &r.best {
            Some(b) => tune_cell_2d_to_json(b),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "pareto_frontier".to_string(),
        JsonValue::Array(r.pareto_frontier.iter().map(tune_cell_2d_to_json).collect()),
    );
    m.insert(
        "cells".to_string(),
        JsonValue::Array(r.cells.iter().map(tune_cell_2d_to_json).collect()),
    );
    JsonValue::Object(m)
}

fn fmt_opt_pct(v: Option<Rational>) -> String {
    match v {
        Some(r) => format!("{} ({})", format_pct(r), r),
        None => "n/a".to_string(),
    }
}

fn print_tune2d(r: &TuneReport2D) {
    println!(
        "Exact 2D Joint Parameter Tune: {} | {} ∈ [{}, {}] × {} ∈ [{}, {}] | {} == \"{}\" | objective={}",
        r.graph_id,
        r.axis_x,
        format_human_rational(r.x_lo),
        format_human_rational(r.x_hi),
        r.axis_y,
        format_human_rational(r.y_lo),
        format_human_rational(r.y_hi),
        r.output,
        r.positive_label,
        r.objective.as_str()
    );
    println!(
        "Evaluated {} labeled records ({} skipped) -> {} separating lines -> {} exact convex polygons (total area {})",
        r.evaluated_records,
        r.skipped_unlabeled,
        r.separating_lines_count,
        r.cells_count,
        format_human_rational(r.total_area)
    );
    println!(
        "Counted by classifying each record once and carrying the counts across {} shared cell edges ({} class changes applied, at most {} cells crossed by the sweep line at once)",
        r.counters.dual_edges, r.counters.owner_updates, r.counters.peak_active_cells
    );
    println!(
        "Regions: {} (a region is a set of polygons on which no record changes class; shared edges that separate nothing: {} of {})",
        r.regions_count, r.counters.phantom_edges, r.counters.dual_edges
    );
    if !r.cells_listed {
        println!(
            "The cells and the regions are not listed: there are more than {} cells. The optimum, the plateau and the frontier cover all of them.",
            MAX_LISTED_TUNE_CELLS_2D
        );
    }
    println!();
    match &r.best {
        Some(b) => {
            println!(
                "OPTIMAL POLYGON #C{}: centroid witness ({}={}, {}={})",
                b.index,
                r.axis_x,
                format_human_rational(b.witness.x),
                r.axis_y,
                format_human_rational(b.witness.y)
            );
            let best_area = match b.area.to_rational() {
                Some(fits) => format_human_rational(fits),
                None => b.area.to_exact_string(),
            };
            println!(
                "  Polygon area: {} ({} of 2D plane) | Full optimal plateau: {} ({} polygon{})",
                best_area,
                format_pct_wide(&b.area_fraction),
                format_pct_wide(&r.optimal_area_fraction),
                r.optimal_cells_count,
                if r.optimal_cells_count == 1 { "" } else { "s" }
            );
            if let Some(region) = &r.best_region {
                // A region's area is exact in any size. It prints like a polygon's when it fits.
                let area = match region.area.to_rational() {
                    Some(fits) => format_human_rational(fits),
                    None => region.area.to_exact_string(),
                };
                // With the cells listed, the region and its neighbors can be looked up by number.
                let named = if r.cells_listed {
                    format!("Region #R{}", region.index)
                } else {
                    "Its region".to_string()
                };
                println!(
                    "  {}: {} ({} of 2D plane) in {} polygon{}, of which this one is the largest | regions at the optimum: {}{}",
                    named,
                    area,
                    format_pct_wide(&region.area_fraction),
                    region.pieces,
                    if region.pieces == 1 { "" } else { "s" },
                    r.optimal_regions_count,
                    if r.cells_listed {
                        ""
                    } else {
                        " | its borders are not given: the cells are not listed"
                    }
                );
                for boundary in &region.boundaries {
                    let shown: Vec<String> = boundary
                        .changes
                        .iter()
                        .take(4)
                        .map(|c| format!("{} {}->{}", c.id, c.from, c.to))
                        .collect();
                    let more = boundary.changes.len().saturating_sub(shown.len());
                    println!(
                        "    borders #R{}: {} ({}{})",
                        boundary.neighbor,
                        if boundary.changes.len() == 1 {
                            "1 record changes class".to_string()
                        } else {
                            format!("{} records change class", boundary.changes.len())
                        },
                        shown.join(", "),
                        if more > 0 {
                            format!(", and {} more", more)
                        } else {
                            String::new()
                        }
                    );
                }
            }
            println!(
                "  Counts: TP={} FP={} TN={} FN={} (unresolved={}, outsideScope={})",
                b.tp, b.fp, b.tn, b.fn_count, b.unresolved, b.outside_scope
            );
            println!(
                "  Metrics: Precision={} | Recall={} | FPR={} | F1={} | Cost={}",
                fmt_opt_pct(b.precision),
                fmt_opt_pct(b.recall),
                fmt_opt_pct(b.fpr),
                fmt_opt_pct(b.f1),
                format_human_rational(b.weighted_cost)
            );
        }
        None => {
            println!("NO FEASIBLE 2D POLYGON satisfies the requested constraints.");
        }
    }
    if !r.pareto_frontier.is_empty() {
        println!();
        println!("Exact 2D (FPR, Recall) Pareto frontier:");
        for c in &r.pareto_frontier {
            println!(
                "  - C{:<4} area={:<8} witness=({}, {}) FPR={:<16} Recall={:<16} F1={}",
                c.index,
                format_pct_wide(&c.area_fraction),
                format_human_rational(c.witness.x),
                format_human_rational(c.witness.y),
                fmt_opt_pct(c.fpr),
                fmt_opt_pct(c.recall),
                fmt_opt_pct(c.f1)
            );
        }
    }
}
