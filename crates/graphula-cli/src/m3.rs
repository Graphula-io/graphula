use std::collections::BTreeMap;

use graphula_core::{
    batch_eval, format_human_rational, format_pct, parse_batch_jsonl, rank_axes,
    set_axis_sensitivity_json, BatchReport, BoundaryJumpInfo, RankAxesReport, StateInput,
};
use graphula_ir::{JsonValue, Outcome, Rational, SCHEMA_V1};

use crate::{
    apply_circumstance_args, label_flips_to_json, load_graph, next_arg, outcome_scalar_to_json,
    parse_kv, parse_kv_raw, parse_param_val, read_jsonl_input, set_to_json, tag_flips_to_json,
    CircArg,
};

pub fn cmd_rank_axes(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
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

    let path = path.ok_or_else(|| "rank-axes requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;
    let report = rank_axes(&graph, &state, &outputs).map_err(|e| e.to_string())?;
    if json {
        outln!("{}", rank_axes_to_json(&report).to_pretty_string());
    } else {
        print_rank_axes(&report);
    }
    Ok(())
}

pub fn cmd_batch(args: &[String]) -> Result<(), String> {
    let mut path_a: Option<String> = None;
    let mut compare_path: Option<String> = None;
    let mut input_path: Option<String> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut drifted_only = false;
    let mut strict_missing = false;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => input_path = Some(next_arg(args, &mut i, "--input")?.to_string()),
            "--compare" => compare_path = Some(next_arg(args, &mut i, "--compare")?.to_string()),
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--drifted-only" => drifted_only = true,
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

    let path_a = path_a.ok_or_else(|| "batch requires <graph.json>".to_string())?;
    let input_path =
        input_path.ok_or_else(|| "batch requires --input <file.jsonl|->".to_string())?;
    let graph_a = load_graph(&path_a)?;
    let graph_b = match compare_path.as_deref() {
        Some(p) => Some(load_graph(p)?),
        None => None,
    };

    let raw_jsonl = read_jsonl_input(&input_path)?;

    let mut records = parse_batch_jsonl(&raw_jsonl).map_err(|e| e.to_string())?;
    if strict_missing {
        for rec in &mut records {
            rec.state.strict_missing = true;
        }
    }
    let report =
        batch_eval(&graph_a, graph_b.as_ref(), &records, &outputs).map_err(|e| e.to_string())?;

    if json {
        outln!(
            "{}",
            batch_to_json(&report, drifted_only).to_pretty_string()
        );
    } else {
        print_batch(&report, drifted_only);
    }
    Ok(())
}

// --- JSON Serializers ---

fn jump_info_to_json(j: &BoundaryJumpInfo) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("at".to_string(), JsonValue::Str(j.at.to_exact_string()));
    m.insert(
        "distance".to_string(),
        JsonValue::Str(j.distance.to_exact_string()),
    );
    m.insert(
        "signed_delta".to_string(),
        JsonValue::Str(j.signed_delta.to_exact_string()),
    );
    m.insert(
        "normalized_margin".to_string(),
        JsonValue::Str(j.normalized_margin.to_exact_string()),
    );
    m.insert(
        "kind".to_string(),
        JsonValue::Str(j.kind.as_str().to_string()),
    );
    m.insert(
        "label_flips".to_string(),
        label_flips_to_json(&j.label_flips),
    );
    m.insert("tag_flips".to_string(), tag_flips_to_json(&j.tag_flips));
    m.insert(
        "value_jumps".to_string(),
        JsonValue::Object(
            j.value_jumps
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    m.insert(
        "slope_jumps".to_string(),
        JsonValue::Object(
            j.slope_jumps
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

fn rank_axes_to_json(rep: &RankAxesReport) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
    root.insert(
        "outputs".to_string(),
        JsonValue::Array(
            rep.outputs
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    root.insert(
        "base_outputs".to_string(),
        JsonValue::Object(
            rep.base_outputs
                .iter()
                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                .collect(),
        ),
    );
    let axes = rep
        .axes
        .iter()
        .map(|a| {
            let mut m = BTreeMap::new();
            m.insert("axis".to_string(), JsonValue::Str(a.axis.clone()));
            m.insert(
                "unit".to_string(),
                match &a.unit {
                    Some(u) => JsonValue::Str(u.clone()),
                    None => JsonValue::Null,
                },
            );
            m.insert(
                "current_value".to_string(),
                JsonValue::Str(a.current_value.to_exact_string()),
            );
            m.insert("min".to_string(), JsonValue::Str(a.lo.to_exact_string()));
            m.insert("max".to_string(), JsonValue::Str(a.hi.to_exact_string()));
            m.insert(
                "regimes_count".to_string(),
                JsonValue::Int(a.regimes_count as i128),
            );
            m.insert(
                "boundaries_count".to_string(),
                JsonValue::Int(a.boundaries_count as i128),
            );
            m.insert(
                "pruned_zero_influence".to_string(),
                JsonValue::Bool(a.pruned_zero_influence),
            );
            m.insert(
                "local_slopes".to_string(),
                JsonValue::Object(
                    a.local_slopes
                        .iter()
                        .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                        .collect(),
                ),
            );
            m.insert(
                "nearest_boundary".to_string(),
                match &a.nearest_boundary {
                    Some(j) => jump_info_to_json(j),
                    None => JsonValue::Null,
                },
            );
            m.insert(
                "nearest_label_flip".to_string(),
                match &a.nearest_label_flip {
                    Some(j) => jump_info_to_json(j),
                    None => JsonValue::Null,
                },
            );
            JsonValue::Object(m)
        })
        .collect();
    root.insert("axes".to_string(), JsonValue::Array(axes));
    root.insert(
        "set_axes".to_string(),
        JsonValue::Array(rep.set_axes.iter().map(set_axis_sensitivity_json).collect()),
    );
    root.insert(
        "skipped_unbounded_axes".to_string(),
        JsonValue::Array(
            rep.skipped_unbounded_axes
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    JsonValue::Object(root)
}

fn nested_counts_to_json(map: &BTreeMap<String, BTreeMap<String, usize>>) -> JsonValue {
    JsonValue::Object(
        map.iter()
            .map(|(k, inner)| {
                (
                    k.clone(),
                    JsonValue::Object(
                        inner
                            .iter()
                            .map(|(ik, &cnt)| (ik.clone(), JsonValue::Int(cnt as i128)))
                            .collect(),
                    ),
                )
            })
            .collect(),
    )
}

fn batch_to_json(rep: &BatchReport, drifted_only: bool) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert(
        "graph_a_id".to_string(),
        JsonValue::Str(rep.graph_a_id.clone()),
    );
    root.insert(
        "graph_b_id".to_string(),
        match &rep.graph_b_id {
            Some(id) => JsonValue::Str(id.clone()),
            None => JsonValue::Null,
        },
    );
    root.insert(
        "total_records".to_string(),
        JsonValue::Int(rep.total_records as i128),
    );
    root.insert(
        "defaulted_records".to_string(),
        JsonValue::Int(rep.defaulted_records as i128),
    );
    root.insert(
        "drifted_records".to_string(),
        JsonValue::Int(rep.drifted_records as i128),
    );
    root.insert(
        "status_counts".to_string(),
        nested_counts_to_json(&rep.status_counts),
    );
    root.insert(
        "category_counts".to_string(),
        nested_counts_to_json(&rep.category_counts),
    );
    root.insert(
        "transition_matrix".to_string(),
        nested_counts_to_json(&rep.transition_matrix),
    );
    root.insert(
        "max_numeric_deltas".to_string(),
        JsonValue::Object(
            rep.max_numeric_deltas
                .iter()
                .map(|(k, (rid, delta))| {
                    let mut m = BTreeMap::new();
                    m.insert("record_id".to_string(), JsonValue::Str(rid.clone()));
                    m.insert("delta".to_string(), JsonValue::Str(delta.to_exact_string()));
                    (k.clone(), JsonValue::Object(m))
                })
                .collect(),
        ),
    );
    let items: Vec<JsonValue> = rep
        .items
        .iter()
        .filter(|it| !drifted_only || it.drifted)
        .map(|it| {
            let mut m = BTreeMap::new();
            m.insert("id".to_string(), JsonValue::Str(it.id.clone()));
            m.insert(
                "outputs".to_string(),
                JsonValue::Object(
                    it.outputs
                        .iter()
                        .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                        .collect(),
                ),
            );
            m.insert("defaulted".to_string(), set_to_json(&it.defaulted));
            m.insert(
                "active_branches".to_string(),
                set_to_json(&it.active_branches),
            );
            if let Some(comp) = &it.compare_outputs {
                m.insert(
                    "compare_outputs".to_string(),
                    JsonValue::Object(
                        comp.iter()
                            .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                            .collect(),
                    ),
                );
                m.insert("drifted".to_string(), JsonValue::Bool(it.drifted));
                m.insert(
                    "label_changes".to_string(),
                    label_flips_to_json(&it.label_changes),
                );
                m.insert(
                    "numeric_deltas".to_string(),
                    JsonValue::Object(
                        it.numeric_deltas
                            .iter()
                            .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
                            .collect(),
                    ),
                );
                m.insert(
                    "tag_changes".to_string(),
                    tag_flips_to_json(&it.tag_changes),
                );
            }
            JsonValue::Object(m)
        })
        .collect();
    root.insert("items".to_string(), JsonValue::Array(items));
    JsonValue::Object(root)
}

// --- Human-Readable Printers ---

fn format_signed(r: Rational) -> String {
    if r.is_positive() {
        format!("+{}", format_human_rational(r))
    } else {
        format_human_rational(r)
    }
}

fn print_rank_axes(rep: &RankAxesReport) {
    outln!("Graphula Multi-Axis Sensitivity Radar — {}", rep.graph_id);
    out!("Base point outputs:");
    for (oid, val) in &rep.base_outputs {
        out!("  {}={}", oid, val);
    }
    outln!("\n");
    for (rank, a) in rep.axes.iter().enumerate() {
        if a.pruned_zero_influence {
            outln!(
                "  #{:<2} {:<22} @ {:<8} [PRUNED / zero influence across [{}, {}]]",
                rank + 1,
                a.axis,
                format_human_rational(a.current_value),
                a.lo,
                a.hi
            );
            continue;
        }
        let mut details = Vec::new();
        if let Some(lf) = &a.nearest_label_flip {
            let flips: Vec<String> = lf
                .label_flips
                .iter()
                .map(|(k, (f, t))| format!("{}: {}->{}", k, f, t))
                .collect();
            details.push(format!(
                "nearest flip {} ({} of span) => {}",
                format_signed(lf.signed_delta),
                format_pct(lf.normalized_margin),
                if flips.is_empty() {
                    lf.kind.as_str().to_string()
                } else {
                    flips.join(", ")
                }
            ));
        } else if let Some(nb) = &a.nearest_boundary {
            details.push(format!(
                "nearest {} {} ({} of span)",
                nb.kind.as_str(),
                format_signed(nb.signed_delta),
                format_pct(nb.normalized_margin)
            ));
        }
        for (oid, sl) in &a.local_slopes {
            if !sl.is_zero() {
                details.push(format!("∂{}/∂x={}", oid, format_human_rational(*sl)));
            }
        }
        outln!(
            "  #{:<2} {:<22} @ {:<8} ({} regimes)  {}",
            rank + 1,
            a.axis,
            format_human_rational(a.current_value),
            a.regimes_count,
            details.join(" | ")
        );
    }
    if !rep.set_axes.is_empty() {
        outln!("\nSet-Valued Circumstance Axes:");
        for (rank, sa) in rep.set_axes.iter().enumerate() {
            let cur: Vec<&str> = sa.current_set.iter().map(String::as_str).collect();
            if sa.pruned_zero_influence {
                outln!(
                    "  #{:<2} {:<22} = [{}] [PRUNED / zero influence]",
                    rank + 1,
                    sa.axis,
                    cur.join(", ")
                );
                continue;
            }
            let flip_desc = match &sa.nearest_flip {
                Some(f) => {
                    let mut edits = Vec::new();
                    for a in &f.add {
                        edits.push(format!("+{}", a));
                    }
                    for r in &f.remove {
                        edits.push(format!("-{}", r));
                    }
                    format!("min edit dist={} ({})", f.distance, edits.join(", "))
                }
                None if sa.search_truncated => "no 1-edit flip (multi-edit truncated)".to_string(),
                None => "no flip".to_string(),
            };
            outln!(
                "  #{:<2} {:<22} = [{}] ({} active, {} pruned)  {}",
                rank + 1,
                sa.axis,
                cur.join(", "),
                sa.active_members.len(),
                sa.pruned_members.len(),
                flip_desc
            );
        }
    }
}

fn print_batch(rep: &BatchReport, drifted_only: bool) {
    match &rep.graph_b_id {
        Some(gb) => outln!(
            "Graphula Batch Policy Audit — {} vs {} ({} records, {} drifted)",
            rep.graph_a_id,
            gb,
            rep.total_records,
            rep.drifted_records
        ),
        None => outln!(
            "Graphula Batch Evaluation — {} ({} records)",
            rep.graph_a_id,
            rep.total_records
        ),
    }
    if rep.defaulted_records > 0 {
        outln!(
            "Defaulted records (Graph A): {} of {}",
            rep.defaulted_records,
            rep.total_records
        );
    }
    if !rep.category_counts.is_empty() {
        outln!("\nCategory distribution (Graph A):");
        for (oid, map) in &rep.category_counts {
            let parts: Vec<String> = map.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
            outln!("  {:20}: {}", oid, parts.join(", "));
        }
    }
    if !rep.transition_matrix.is_empty() {
        outln!("\nTransition matrix (Graph A -> Graph B):");
        for (oid, map) in &rep.transition_matrix {
            let changed: Vec<String> = map
                .iter()
                .filter(|(k, _)| k.split_once(" -> ").is_none_or(|(a, b)| a != b))
                .map(|(k, v)| format!("{} ({})", k, v))
                .collect();
            if !changed.is_empty() {
                outln!("  {:20}: {}", oid, changed.join(", "));
            }
        }
    }
    if !rep.max_numeric_deltas.is_empty() {
        outln!("\nMax numeric drift:");
        for (oid, (rid, delta)) in &rep.max_numeric_deltas {
            outln!(
                "  {:20}: {} on record '{}'",
                oid,
                format_signed(*delta),
                rid
            );
        }
    }
    outln!("\nRecords:");
    for it in &rep.items {
        if drifted_only && !it.drifted {
            continue;
        }
        let outs: Vec<String> = it
            .outputs
            .iter()
            .map(|(k, v)| match v {
                Outcome::Determined(graphula_core::ScalarValue::Num(r)) => {
                    format!("{}={}", k, format_human_rational(*r))
                }
                _ => format!("{}={}", k, v),
            })
            .collect();
        if rep.graph_b_id.is_some() {
            let tag = if it.drifted { "DRIFT" } else { "same " };
            let mut diffs = Vec::new();
            for (k, (a, b)) in &it.label_changes {
                diffs.push(format!("{}: {}->{}", k, a, b));
            }
            for (k, d) in &it.numeric_deltas {
                diffs.push(format!("Δ{}={}", k, format_signed(*d)));
            }
            outln!(
                "  [{}] {:24}  {}  {}",
                tag,
                it.id,
                outs.join(", "),
                if diffs.is_empty() {
                    String::new()
                } else {
                    format!("=> {}", diffs.join(", "))
                }
            );
        } else {
            outln!("  {:24}  {}", it.id, outs.join(", "));
        }
    }
}
