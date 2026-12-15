use graphula_core::{
    audit_omissions, omissions_report_json, parse_batch_jsonl, OmissionConfig, OmissionsReport,
    ScalarValue,
};
use graphula_ir::Outcome;

use crate::{load_graph, next_arg, read_jsonl_input};

pub fn cmd_omissions(args: &[String]) -> Result<i32, String> {
    let mut path: Option<String> = None;
    let mut input_path: Option<String> = None;
    let mut outputs: Vec<String> = Vec::new();
    let mut absent_only = false;
    let mut strict_missing = false;
    let mut fail_on_assumed = false;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => input_path = Some(next_arg(args, &mut i, "--input")?.to_string()),
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--absent-only" => absent_only = true,
            "--strict-missing" => strict_missing = true,
            "--fail-on-assumed" => fail_on_assumed = true,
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

    let path = path.ok_or_else(|| "omissions requires <graph.json>".to_string())?;
    let input_path =
        input_path.ok_or_else(|| "omissions requires --input <file.jsonl|->".to_string())?;
    let graph = load_graph(&path)?;
    let raw_jsonl = read_jsonl_input(&input_path)?;

    let mut records = parse_batch_jsonl(&raw_jsonl).map_err(|e| e.to_string())?;
    if strict_missing {
        for rec in &mut records {
            rec.state.strict_missing = true;
        }
    }

    let config = OmissionConfig {
        absent_only,
        strict_missing,
    };
    let report = audit_omissions(&graph, &records, &outputs, config).map_err(|e| e.to_string())?;
    if json {
        outln!("{}", omissions_report_json(&report).to_pretty_string());
    } else {
        print_omissions(&report);
    }

    if fail_on_assumed && report.has_unsafe_assumptions() {
        Ok(2)
    } else {
        Ok(0)
    }
}

fn fmt_outcome(o: &Outcome<ScalarValue>) -> String {
    match o {
        Outcome::Determined(v) => v.to_string(),
        Outcome::Unresolved(m) => format!("unresolved({})", m),
        Outcome::OutsideScope(b) => format!("outsideScope({})", b),
    }
}

fn print_omissions(rep: &OmissionsReport) {
    outln!("Omission Audit: {}", rep.graph_id);
    outln!(
        "  Records: {} | With changes: {} | With unproven: {} | Total changes: {}",
        rep.total_records,
        rep.records_with_changes,
        rep.records_with_unproven,
        rep.total_changes
    );
    if rep.absent_only || rep.strict_missing {
        outln!(
            "  Mode: absent_only={} strict_missing={}",
            rep.absent_only,
            rep.strict_missing
        );
    }
    if rep.items.is_empty() {
        outln!("  (no records)");
        return;
    }
    for item in &rep.items {
        let base_str = item
            .base_outputs
            .iter()
            .map(|(k, v)| format!("{}={}", k, fmt_outcome(v)))
            .collect::<Vec<_>>()
            .join(", ");
        outln!();
        outln!("Record {} [{}]", item.record, base_str);
        if item.audited_inputs.is_empty() {
            outln!("  (no omitted or default-valued inputs)");
            continue;
        }
        if !item.changes.is_empty() {
            for c in &item.changes {
                let assumed = c.assumed.as_deref().unwrap_or("missing");
                let mut probe_desc = c.probe.as_str().to_string();
                if let Some(pv) = &c.probe_value {
                    probe_desc.push('=');
                    probe_desc.push_str(pv);
                }
                if let Some(wv) = &c.witness_value {
                    probe_desc.push_str(&format!(" witness={}", wv));
                }
                if let Some(d) = c.flip_distance {
                    probe_desc.push_str(&format!(" dist={}", d));
                }
                if let Some(att) = c.attained {
                    if !att {
                        probe_desc.push_str(" (open)");
                    }
                }
                outln!(
                    "  CHANGE {} [{} {}, assumed={}]: {} -> {}: {} -> {}",
                    c.input,
                    c.input_kind.as_str(),
                    c.source.as_str(),
                    assumed,
                    probe_desc,
                    c.output,
                    fmt_outcome(&c.from),
                    fmt_outcome(&c.to)
                );
            }
        }
        if !item.unproven_inputs.is_empty() {
            for u in &item.unproven_inputs {
                let assumed = u.assumed.as_deref().unwrap_or("missing");
                outln!(
                    "  UNPROVEN {} [{} {}, assumed={}]: {}",
                    u.input,
                    u.input_kind.as_str(),
                    u.source.as_str(),
                    assumed,
                    u.reason
                );
            }
        }
        if !item.safe_inputs.is_empty() {
            outln!(
                "  SAFE (single-input invariant): {}",
                item.safe_inputs.join(", ")
            );
        }
    }
}
