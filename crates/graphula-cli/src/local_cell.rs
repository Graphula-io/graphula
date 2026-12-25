use graphula_core::{
    extract_local_cell, extract_local_cell_compact, local_cell_report_compact_json,
    local_cell_report_json, step_across_wall, wall_step_report_json, LocalCellConfig,
    LocalCellReport, LocalFormula, ScalarValue, StateInput, WallStepReport,
};
use graphula_ir::{Outcome, Rational};

use crate::{
    apply_circumstance_args, load_graph, next_arg, parse_kv, parse_kv_raw, parse_param_val, CircArg,
};

pub fn cmd_local_cell(args: &[String]) -> Result<(), String> {
    let mut path: Option<String> = None;
    let mut active_axes: Vec<String> = Vec::new();
    let mut state = StateInput::default();
    let mut raw_circs: Vec<CircArg> = Vec::new();
    let mut outputs: Vec<String> = Vec::new();
    let mut include_param_bounds = true;
    let mut step_wall: Option<usize> = None;
    let mut nudge: Option<Rational> = None;
    let mut json = false;
    let mut compact = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--axes" => {
                let raw = next_arg(args, &mut i, "--axes")?;
                for part in raw.split(',') {
                    let trimmed = part.trim();
                    if !trimmed.is_empty() {
                        active_axes.push(trimmed.to_string());
                    }
                }
            }
            "--axis" => {
                let a = next_arg(args, &mut i, "--axis")?.trim().to_string();
                if a.is_empty() {
                    return Err("--axis expects a non-empty parameter name".to_string());
                }
                active_axes.push(a);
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
            "--no-param-bounds" => include_param_bounds = false,
            "--step-wall" => {
                let raw = next_arg(args, &mut i, "--step-wall")?;
                let id = raw.parse::<usize>().map_err(|_| {
                    format!("--step-wall expects a non-negative integer, got '{}'", raw)
                })?;
                step_wall = Some(id);
            }
            "--nudge" => {
                let raw = next_arg(args, &mut i, "--nudge")?;
                let r = Rational::parse_exact(raw).map_err(|e| e.to_string())?;
                nudge = Some(r);
            }
            "--output" | "-o" => outputs.push(next_arg(args, &mut i, "--output")?.to_string()),
            "--json" => json = true,
            "--compact" => compact = true,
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

    if nudge.is_some() && step_wall.is_none() {
        return Err("--nudge requires --step-wall <wall_id>".to_string());
    }
    if compact && step_wall.is_some() {
        return Err("--compact cannot be combined with --step-wall".to_string());
    }

    let path = path.ok_or_else(|| "local-cell requires <graph.json>".to_string())?;
    let graph = load_graph(&path)?;
    apply_circumstance_args(&graph, &mut state, &raw_circs)?;

    let config = LocalCellConfig {
        active_axes,
        include_param_bounds,
    };

    if compact {
        let report = extract_local_cell_compact(&graph, &state, &config, &outputs)
            .map_err(|e| e.to_string())?;
        if json {
            outln!(
                "{}",
                local_cell_report_compact_json(&report).to_compact_string()
            );
        } else {
            print_local_cell(&report);
        }
        return Ok(());
    }

    let report =
        extract_local_cell(&graph, &state, &config, &outputs).map_err(|e| e.to_string())?;

    if let Some(wall_id) = step_wall {
        let step_nudge = nudge.unwrap_or_else(|| Rational::new(1, 1000).expect("valid rational"));
        let step = step_across_wall(
            &graph, &state, &config, &outputs, &report, wall_id, step_nudge,
        )
        .map_err(|e| e.to_string())?;
        if json {
            outln!("{}", wall_step_report_json(&step).to_pretty_string());
        } else {
            print_local_cell(&report);
            outln!();
            print_wall_step(&step);
        }
    } else if json {
        outln!("{}", local_cell_report_json(&report).to_pretty_string());
    } else {
        print_local_cell(&report);
    }

    Ok(())
}

fn fmt_scalar_outcome(o: &Outcome<ScalarValue>) -> String {
    match o {
        Outcome::Determined(v) => v.to_string(),
        Outcome::Unresolved(m) => format!("unresolved({})", m),
        Outcome::OutsideScope(b) => format!("outsideScope({})", b),
    }
}

fn fmt_formula_outcome(o: &Outcome<LocalFormula>) -> String {
    match o {
        Outcome::Determined(f) => f.to_formula_string(),
        Outcome::Unresolved(m) => format!("unresolved({})", m),
        Outcome::OutsideScope(b) => format!("outsideScope({})", b),
    }
}

fn fmt_point_inline(pt: &std::collections::BTreeMap<String, Rational>) -> String {
    pt.iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_local_cell(rep: &LocalCellReport) {
    outln!(
        "Local Cell: {} ({}D: {})",
        rep.graph_id,
        rep.active_axes.len(),
        rep.active_axes.join(", ")
    );
    outln!("  Cell ID: {}", rep.cell_id);
    outln!("  Point:   {}", fmt_point_inline(&rep.point));
    if !rep.fixed_params.is_empty() {
        let fixed = rep
            .fixed_params
            .iter()
            .map(|(k, v)| match v {
                Some(r) => format!("{}={}", k, r),
                None => format!("{}=missing", k),
            })
            .collect::<Vec<_>>()
            .join(", ");
        outln!("  Fixed:   {}", fixed);
    }

    outln!("  Outputs:");
    for (oid, out) in &rep.outputs {
        outln!(
            "    {} = {}  [formula: {}]",
            oid,
            fmt_scalar_outcome(&out.value),
            fmt_formula_outcome(&out.formula)
        );
    }
    if !rep.active_branches.is_empty() {
        let branches: Vec<&str> = rep.active_branches.iter().map(String::as_str).collect();
        outln!("  Branches:  {}", branches.join(", "));
    }
    if !rep.citations.is_empty() {
        let cites: Vec<&str> = rep.citations.iter().map(String::as_str).collect();
        outln!("  Citations: {}", cites.join(", "));
    }

    outln!();
    outln!("Solid Core (inscribed L-inf hypercube):");
    match rep.solid_core.linf_radius {
        None => outln!("  Radius: unbounded (0 walls constrain active axes)"),
        Some(r) => {
            let closure = if rep.solid_core.closed {
                "closed"
            } else {
                "open"
            };
            let walls_s = rep
                .solid_core
                .tightest_walls
                .iter()
                .map(|id| format!("#{}", id))
                .collect::<Vec<_>>()
                .join(", ");
            outln!(
                "  Radius: {} ({}{}) | tightest walls: {}",
                r,
                closure,
                if rep.solid_core.on_boundary {
                    ", on_boundary"
                } else {
                    ""
                },
                walls_s
            );
            if rep.solid_core.policy_linf_radius != rep.solid_core.linf_radius {
                if let Some(pr) = rep.solid_core.policy_linf_radius {
                    let pclosure = if rep.solid_core.policy_closed {
                        "closed"
                    } else {
                        "open"
                    };
                    let pwalls = rep
                        .solid_core
                        .tightest_policy_walls
                        .iter()
                        .map(|id| format!("#{}", id))
                        .collect::<Vec<_>>()
                        .join(", ");
                    outln!(
                        "  Policy Radius (excl. domain bounds): {} ({}) | walls: {}",
                        pr,
                        pclosure,
                        pwalls
                    );
                } else {
                    outln!("  Policy Radius (excl. domain bounds): unbounded");
                }
            }
            for (axis, (lo, hi)) in &rep.solid_core.box_bounds {
                let lb = if rep.solid_core.closed { '[' } else { '(' };
                let rb = if rep.solid_core.closed { ']' } else { ')' };
                outln!("    {}: {}{}, {}{}", axis, lb, lo, hi, rb);
            }
        }
    }

    outln!();
    outln!("Axis Reaches (1D exact clearance per axis):");
    for ar in rep.axis_reaches.values() {
        let lo_str = match (ar.lower_bound, ar.lower_clearance, ar.lower_wall_id) {
            (Some(b), Some(d), Some(id)) => format!(
                "{}{} (dist {}, wall #{})",
                if ar.lower_closed { "[" } else { "(" },
                b,
                d,
                id
            ),
            _ => "(-inf".to_string(),
        };
        let hi_str = match (ar.upper_bound, ar.upper_clearance, ar.upper_wall_id) {
            (Some(b), Some(d), Some(id)) => format!(
                "{}{} (dist {}, wall #{})",
                b,
                if ar.upper_closed { "]" } else { ")" },
                d,
                id
            ),
            _ => "+inf)".to_string(),
        };
        outln!("  {} (at {}): {} .. {}", ar.axis, ar.at, lo_str, hi_str);
    }

    outln!();
    outln!("Half-Space Walls ({} total):", rep.walls.len());
    for w in &rep.walls {
        let tight = if rep.solid_core.tightest_walls.contains(&w.id) {
            "*"
        } else {
            " "
        };
        let srcs = w
            .sources
            .iter()
            .map(|s| format!("{}:{}", s.node, s.detail))
            .collect::<Vec<_>>()
            .join("; ");
        outln!(
            "  {}[#{}] {}  | slack={} | L1={} | L-inf={} | [{}]",
            tight,
            w.id,
            w.formula_string(),
            w.slack,
            w.l1_norm,
            w.linf_clearance,
            srcs
        );
    }

    if !rep.set_axes.is_empty() {
        outln!();
        outln!(
            "Set-Valued Circumstance Boundaries ({} active):",
            rep.set_axes.len()
        );
        for sa in &rep.set_axes {
            let cur: Vec<&str> = sa.current_set.iter().map(String::as_str).collect();
            if sa.pruned_zero_influence {
                outln!(
                    "  {} = [{}] [PRUNED / zero influence]",
                    sa.axis,
                    cur.join(", ")
                );
            } else {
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
                    None if sa.search_truncated => {
                        "no 1-edit flip (multi-edit truncated)".to_string()
                    }
                    None => "no flip".to_string(),
                };
                outln!(
                    "  {} = [{}] ({} active, {} pruned)  {}",
                    sa.axis,
                    cur.join(", "),
                    sa.active_members.len(),
                    sa.pruned_members.len(),
                    flip_desc
                );
            }
        }
    }
}

fn print_wall_step(step: &WallStepReport) {
    outln!("Wall Step (1-Hop Neighbor across wall #{}):", step.wall_id);
    outln!(
        "  Wall:        {} ({})",
        step.wall_formula,
        step.wall_kind.as_str()
    );
    outln!("  Touch Point: {}", fmt_point_inline(&step.touch_point));
    outln!(
        "  Cross Point: {} (nudge={})",
        fmt_point_inline(&step.cross_point),
        step.nudge
    );
    outln!(
        "  Transition:  {} -> {} (same_cell={})",
        step.from_cell_id,
        step.to_cell_id,
        step.same_cell
    );
    if !step.output_changes.is_empty() {
        outln!("  Output Changes:");
        for (oid, (from_v, to_v)) in &step.output_changes {
            outln!(
                "    {}: {} -> {}",
                oid,
                fmt_scalar_outcome(from_v),
                fmt_scalar_outcome(to_v)
            );
        }
    } else {
        outln!("  Output Changes: (none at cross point)");
    }
    if !step.activated_branches.is_empty() {
        let bs: Vec<&str> = step.activated_branches.iter().map(String::as_str).collect();
        outln!("  Activated Branches:   {}", bs.join(", "));
    }
    if !step.deactivated_branches.is_empty() {
        let bs: Vec<&str> = step
            .deactivated_branches
            .iter()
            .map(String::as_str)
            .collect();
        outln!("  Deactivated Branches: {}", bs.join(", "));
    }
    match step.to_cell.solid_core.linf_radius {
        None => outln!("  Neighbor Solid Core:  unbounded"),
        Some(r) => outln!(
            "  Neighbor Solid Core:  radius={} ({}, {} walls)",
            r,
            if step.to_cell.solid_core.closed {
                "closed"
            } else {
                "open"
            },
            step.to_cell.walls.len()
        ),
    }
}
