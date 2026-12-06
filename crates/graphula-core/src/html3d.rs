use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{Outcome, Rational};

use crate::calibrate::{format_pct, format_pct_wide};
use crate::engine::BoundaryKind;
use crate::html::format_human_rational;
use crate::optimize::{FlipReport2D, OptimizeReport2D};
use crate::poly2d::{Atlas2D, CellFormula2D, Point2D};
use crate::pwa::ScalarValue;
use crate::tune2d::{compare_objective_2d, compare_tune_2d_candidates, TuneCell2D, TuneReport2D};

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            _ => out.push(ch),
        }
    }
    out
}

/// Client-side HTML escaper injected into every exported 3D page's `<script>`.
/// All untrusted strings from graphs/records (ids, branches, citations, labels)
/// pass through `esc(...)` before touching `innerHTML`.
const JS_HTML_ESCAPE: &str = r#"function esc(v) { return String(v).replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]); }"#;

fn norm_coord(val: Rational, lo: Rational, span: Rational) -> String {
    if span.is_zero() {
        return "0.500000".to_string();
    }
    val.checked_sub(lo)
        .and_then(|d| d.checked_div(span))
        .map(|r| r.to_fixed_decimal(6))
        .unwrap_or_else(|_| "0.500000".to_string())
}

fn boundary_kind_str(kind: BoundaryKind) -> &'static str {
    kind.as_str()
}

fn pick_z_output(atlas: &Atlas2D, explicit: Option<&str>) -> Option<String> {
    if let Some(id) = explicit {
        return Some(id.to_string());
    }
    let mut first_any: Option<String> = None;
    for r in &atlas.regimes {
        for (oid, ro) in &r.outputs {
            if first_any.is_none() {
                first_any = Some(oid.clone());
            }
            if matches!(ro.formula, Outcome::Determined(CellFormula2D::Num(_))) {
                return Some(oid.clone());
            }
        }
    }
    first_any
}

fn eval_z_at_point(
    atlas: &Atlas2D,
    regime_idx: usize,
    z_out: Option<&str>,
    pt: Point2D,
    sym_levels: &BTreeMap<String, usize>,
) -> (f64, String, &'static str) {
    let Some(oid) = z_out else {
        return (0.0, "0".to_string(), "none");
    };
    let Some(reg) = atlas.regimes.get(regime_idx) else {
        return (0.0, "0".to_string(), "none");
    };
    let Some(ro) = reg.outputs.get(oid) else {
        return (0.0, "0".to_string(), "none");
    };
    match &ro.formula {
        Outcome::Determined(CellFormula2D::Num(aff)) => match aff.eval(pt) {
            Ok(r) => {
                let dec = r.to_fixed_decimal(6);
                let num = dec.parse::<f64>().unwrap_or(0.0);
                (num, r.to_exact_string(), "num")
            }
            Err(_) => (0.0, "overflow".to_string(), "num"),
        },
        Outcome::Determined(CellFormula2D::Sym(s)) => {
            let lvl = sym_levels.get(s).copied().unwrap_or(0);
            let z = (lvl + 1) as f64;
            (z, format!("\"{}\"", s), "sym")
        }
        Outcome::Determined(CellFormula2D::Set(tags)) => {
            let key = tags.iter().cloned().collect::<Vec<_>>().join(",");
            let lvl = sym_levels.get(&key).copied().unwrap_or(0);
            let z = (lvl + 1) as f64;
            (z, format!("{{{}}}", key), "set")
        }
        Outcome::Unresolved(m) => (0.0, format!("unresolved({})", m), "unresolved"),
        Outcome::OutsideScope(b) => (0.0, format!("outsideScope({})", b), "outsideScope"),
    }
}

/// Renders a zero-CDN single-file interactive WebGL2 3D explorer for a 2D convex-polygon atlas,
/// with vertical cliff walls, crease overlays, optional 2D optimization beacon, and optional 2D
/// weighted-L1 counterfactual trajectory.
pub fn render_atlas_2d_3d_html(
    atlas: &Atlas2D,
    z_output: Option<&str>,
    opt: Option<&OptimizeReport2D>,
    flip: Option<&FlipReport2D>,
) -> String {
    let z_out = pick_z_output(atlas, z_output);
    let x_span = atlas.x_hi.checked_sub(atlas.x_lo).unwrap_or(Rational::ONE);
    let y_span = atlas.y_hi.checked_sub(atlas.y_lo).unwrap_or(Rational::ONE);

    // Collect distinct categorical values for stepped Z elevation when z_output is Sym or Set.
    let mut sym_labels: BTreeSet<String> = BTreeSet::new();
    if let Some(oid) = z_out.as_deref() {
        for r in &atlas.regimes {
            if let Some(ro) = r.outputs.get(oid) {
                match &ro.formula {
                    Outcome::Determined(CellFormula2D::Sym(s)) => {
                        sym_labels.insert(s.clone());
                    }
                    Outcome::Determined(CellFormula2D::Set(tags)) => {
                        sym_labels.insert(tags.iter().cloned().collect::<Vec<_>>().join(","));
                    }
                    _ => {}
                }
            }
        }
    }
    let sym_levels: BTreeMap<String, usize> = sym_labels
        .into_iter()
        .enumerate()
        .map(|(idx, s)| (s, idx))
        .collect();

    let mut regime_z_min = f64::INFINITY;
    let mut regime_z_max = f64::NEG_INFINITY;
    let mut regimes_json = String::from("[");
    for (idx, r) in atlas.regimes.iter().enumerate() {
        if idx > 0 {
            regimes_json.push(',');
        }
        let mut verts_json = String::from("[");
        let mut zs_num = Vec::with_capacity(r.polygon.vertices.len());
        let mut zs_exact = Vec::with_capacity(r.polygon.vertices.len());
        for (vi, v) in r.polygon.vertices.iter().enumerate() {
            if vi > 0 {
                verts_json.push(',');
            }
            let nx = norm_coord(v.x, atlas.x_lo, x_span);
            let ny = norm_coord(v.y, atlas.y_lo, y_span);
            let (zv, zex, _) = eval_z_at_point(atlas, idx, z_out.as_deref(), *v, &sym_levels);
            if zv < regime_z_min {
                regime_z_min = zv;
            }
            if zv > regime_z_max {
                regime_z_max = zv;
            }
            zs_num.push(zv);
            zs_exact.push(zex);
            verts_json.push_str(&format!(
                r#"{{"nx":{},"ny":{},"z":{:.6},"x":"{}","y":"{}","zx":"{}"}}"#,
                nx,
                ny,
                zv,
                json_escape(&v.x.to_exact_string()),
                json_escape(&v.y.to_exact_string()),
                json_escape(&zs_exact[vi]),
            ));
        }
        verts_json.push(']');

        let (wz, wz_exact, status) =
            eval_z_at_point(atlas, idx, z_out.as_deref(), r.witness, &sym_levels);
        if wz < regime_z_min {
            regime_z_min = wz;
        }
        if wz > regime_z_max {
            regime_z_max = wz;
        }

        let mut formula_str = String::from("n/a");
        let mut slope_x_str = String::from("n/a");
        let mut slope_y_str = String::from("n/a");
        let mut sym_key = String::new();
        if let Some(oid) = z_out.as_deref() {
            if let Some(ro) = r.outputs.get(oid) {
                formula_str = match &ro.formula {
                    Outcome::Determined(f) => f.to_formula_string(&atlas.axis_x, &atlas.axis_y),
                    Outcome::Unresolved(m) => format!("unresolved({})", m),
                    Outcome::OutsideScope(b) => format!("outsideScope({})", b),
                };
                if let Outcome::Determined(CellFormula2D::Sym(s)) = &ro.formula {
                    sym_key = s.clone();
                } else if let Outcome::Determined(CellFormula2D::Set(tags)) = &ro.formula {
                    sym_key = tags.iter().cloned().collect::<Vec<_>>().join(",");
                }
                if let Some(sx) = ro.slope_x {
                    slope_x_str = format_human_rational(sx);
                }
                if let Some(sy) = ro.slope_y {
                    slope_y_str = format_human_rational(sy);
                }
            }
        }

        let mut all_outs = Vec::new();
        for (oid, ro) in &r.outputs {
            let f_txt = match &ro.formula {
                Outcome::Determined(f) => f.to_formula_string(&atlas.axis_x, &atlas.axis_y),
                Outcome::Unresolved(m) => format!("unresolved({})", m),
                Outcome::OutsideScope(b) => format!("outsideScope({})", b),
            };
            let w_txt = match &ro.at_witness {
                Outcome::Determined(ScalarValue::Num(v)) => format_human_rational(*v),
                Outcome::Determined(ScalarValue::Sym(s)) => format!("\"{}\"", s),
                Outcome::Determined(ScalarValue::Set(tags)) => {
                    let items: Vec<&str> = tags.iter().map(|t| t.as_str()).collect();
                    format!("{{{}}}", items.join(", "))
                }
                Outcome::Unresolved(m) => format!("unresolved({})", m),
                Outcome::OutsideScope(b) => format!("outsideScope({})", b),
            };
            all_outs.push(format!("{}: {} (at witness: {})", oid, f_txt, w_txt));
        }

        let branches: Vec<&str> = r.active_branches.iter().map(|s| s.as_str()).collect();
        let citations: Vec<&str> = r.citations.iter().map(|s| s.as_str()).collect();
        let w_nx = norm_coord(r.witness.x, atlas.x_lo, x_span);
        let w_ny = norm_coord(r.witness.y, atlas.y_lo, y_span);

        regimes_json.push_str(&format!(
            r#"{{"index":{},"verts":{},"wnx":{},"wny":{},"wz":{:.6},"wx":"{}","wy":"{}","wzx":"{}","status":"{}","sym":"{}","formula":"{}","slopeX":"{}","slopeY":"{}","area":"{}","areaFrac":"{}","outputs":"{}","branches":"{}","citations":"{}"}}"#,
            r.index,
            verts_json,
            w_nx,
            w_ny,
            wz,
            json_escape(&r.witness.x.to_exact_string()),
            json_escape(&r.witness.y.to_exact_string()),
            json_escape(&wz_exact),
            status,
            json_escape(&sym_key),
            json_escape(&formula_str),
            json_escape(&slope_x_str),
            json_escape(&slope_y_str),
            json_escape(&format_human_rational(r.area)),
            json_escape(&format_pct(r.area_fraction)),
            json_escape(&all_outs.join(" | ")),
            json_escape(&branches.join(", ")),
            json_escape(&citations.join(", ")),
        ));
    }
    regimes_json.push(']');

    if !regime_z_min.is_finite() {
        regime_z_min = 0.0;
        regime_z_max = 1.0;
    }

    // Build cliff walls and crease edges from exact 2D adjacencies.
    let mut walls_json = String::from("[");
    let mut wall_count = 0usize;
    for adj in &atlas.adjacencies {
        let (p0, p1) = adj.edge;
        let (zl0, _, _) =
            eval_z_at_point(atlas, adj.left_regime, z_out.as_deref(), p0, &sym_levels);
        let (zl1, _, _) =
            eval_z_at_point(atlas, adj.left_regime, z_out.as_deref(), p1, &sym_levels);
        let (zr0, _, _) =
            eval_z_at_point(atlas, adj.right_regime, z_out.as_deref(), p0, &sym_levels);
        let (zr1, _, _) =
            eval_z_at_point(atlas, adj.right_regime, z_out.as_deref(), p1, &sym_levels);
        let has_step = (zl0 - zr0).abs() > 1e-9 || (zl1 - zr1).abs() > 1e-9;
        let is_sig = has_step
            || adj.kind != BoundaryKind::RuleChange
            || !adj.value_jumps.is_empty()
            || !adj.label_flips.is_empty()
            || !adj.tag_flips.is_empty();
        if !has_step && !is_sig {
            continue;
        }
        if wall_count > 0 {
            walls_json.push(',');
        }
        wall_count += 1;
        let mut desc = Vec::new();
        for (oid, j) in &adj.value_jumps {
            desc.push(format!("{} Δ {}", oid, format_human_rational(*j)));
        }
        for (oid, (a, b)) in &adj.label_flips {
            desc.push(format!("{}: {} → {}", oid, a, b));
        }
        for (oid, (a, b)) in &adj.tag_flips {
            let a_s: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
            let b_s: Vec<&str> = b.iter().map(|s| s.as_str()).collect();
            desc.push(format!(
                "{}: {{{}}} → {{{}}}",
                oid,
                a_s.join(","),
                b_s.join(",")
            ));
        }
        walls_json.push_str(&format!(
            r#"{{"left":{},"right":{},"kind":"{}","step":{},"nx0":{},"ny0":{},"nx1":{},"ny1":{},"zl0":{:.6},"zl1":{:.6},"zr0":{:.6},"zr1":{:.6},"info":"{}"}}"#,
            adj.left_regime,
            adj.right_regime,
            boundary_kind_str(adj.kind),
            has_step,
            norm_coord(p0.x, atlas.x_lo, x_span),
            norm_coord(p0.y, atlas.y_lo, y_span),
            norm_coord(p1.x, atlas.x_lo, x_span),
            norm_coord(p1.y, atlas.y_lo, y_span),
            zl0,
            zl1,
            zr0,
            zr1,
            json_escape(&desc.join(" | ")),
        ));
    }
    walls_json.push(']');

    let opt_json = match opt.and_then(|o| o.best.as_ref().map(|b| (o, b))) {
        Some((o, b)) => {
            let (bz, _, _) = eval_z_at_point(
                atlas,
                b.regime_index,
                z_out.as_deref(),
                b.optimal_at,
                &sym_levels,
            );
            let dir_s = match o.direction {
                crate::optimize::OptDirection::Maximize => "maximize",
                crate::optimize::OptDirection::Minimize => "minimize",
            };
            format!(
                r#"{{"nx":{},"ny":{},"z":{:.6},"regime":{},"x":"{}","y":"{}","obj":"{}","dir":"{}","val":"{}","attained":{}}}"#,
                norm_coord(b.optimal_at.x, atlas.x_lo, x_span),
                norm_coord(b.optimal_at.y, atlas.y_lo, y_span),
                bz,
                b.regime_index,
                json_escape(&b.optimal_at.x.to_exact_string()),
                json_escape(&b.optimal_at.y.to_exact_string()),
                json_escape(&o.objective),
                dir_s,
                json_escape(&format_human_rational(b.objective_value)),
                b.attained,
            )
        }
        None => "null".to_string(),
    };

    let flip_json = match flip {
        Some(f) => {
            let sx = norm_coord(f.start_at.x, atlas.x_lo, x_span);
            let sy = norm_coord(f.start_at.y, atlas.y_lo, y_span);
            let start_reg = atlas
                .regimes
                .iter()
                .position(|r| {
                    let (bx0, bx1, by0, by1) = r.polygon.bounding_box();
                    f.start_at.x >= bx0
                        && f.start_at.x <= bx1
                        && f.start_at.y >= by0
                        && f.start_at.y <= by1
                })
                .unwrap_or(0);
            let (sz, _, _) =
                eval_z_at_point(atlas, start_reg, z_out.as_deref(), f.start_at, &sym_levels);
            if let Some(b) = &f.best {
                let (tz, _, _) = eval_z_at_point(
                    atlas,
                    b.regime_index,
                    z_out.as_deref(),
                    b.target_at,
                    &sym_levels,
                );
                let act = match &b.actionable {
                    Some(a) => format!(
                        r#"{{"nx":{},"ny":{},"x":"{}","y":"{}","step":"{}"}}"#,
                        norm_coord(a.target_at.x, atlas.x_lo, x_span),
                        norm_coord(a.target_at.y, atlas.y_lo, y_span),
                        json_escape(&a.target_at.x.to_exact_string()),
                        json_escape(&a.target_at.y.to_exact_string()),
                        json_escape(&a.step.to_exact_string()),
                    ),
                    None => "null".to_string(),
                };
                format!(
                    r#"{{"snx":{},"sny":{},"sz":{:.6},"sx":"{}","sy":"{}","tnx":{},"tny":{},"tz":{:.6},"tx":"{}","ty":"{}","dx":"{}","dy":"{}","dist":"{}","attained":{},"actionable":{}}}"#,
                    sx,
                    sy,
                    sz,
                    json_escape(&f.start_at.x.to_exact_string()),
                    json_escape(&f.start_at.y.to_exact_string()),
                    norm_coord(b.target_at.x, atlas.x_lo, x_span),
                    norm_coord(b.target_at.y, atlas.y_lo, y_span),
                    tz,
                    json_escape(&b.target_at.x.to_exact_string()),
                    json_escape(&b.target_at.y.to_exact_string()),
                    json_escape(&format_human_rational(b.delta_x)),
                    json_escape(&format_human_rational(b.delta_y)),
                    json_escape(&format_human_rational(b.weighted_l1_distance)),
                    b.attained,
                    act,
                )
            } else {
                format!(
                    r#"{{"snx":{},"sny":{},"sz":{:.6},"sx":"{}","sy":"{}","tnx":{},"tny":{},"tz":{:.6},"tx":"n/a","ty":"n/a","dx":"0","dy":"0","dist":"infeasible","attained":false,"actionable":null}}"#,
                    sx,
                    sy,
                    sz,
                    json_escape(&f.start_at.x.to_exact_string()),
                    json_escape(&f.start_at.y.to_exact_string()),
                    sx,
                    sy,
                    sz,
                )
            }
        }
        None => "null".to_string(),
    };

    let z_label = z_out.as_deref().unwrap_or("value");
    let title = format!("Graphula 3D Atlas — {}", atlas.graph_id);
    let subtitle = format!(
        "{} ∈ [{}, {}] × {} ∈ [{}, {}] · Z: {} · {} exact convex regimes · {} cliff/boundary edges",
        atlas.axis_x,
        format_human_rational(atlas.x_lo),
        format_human_rational(atlas.x_hi),
        atlas.axis_y,
        format_human_rational(atlas.y_lo),
        format_human_rational(atlas.y_hi),
        z_label,
        atlas.regimes.len(),
        wall_count
    );

    let payload = format!(
        r#"{{"mode":"atlas2d","graphId":"{}","axisX":"{}","axisY":"{}","zLabel":"{}","xLo":"{}","xHi":"{}","yLo":"{}","yHi":"{}","zMin":{:.6},"zMax":{:.6},"regimes":{},"walls":{},"opt":{},"flip":{}}}"#,
        json_escape(&atlas.graph_id),
        json_escape(&atlas.axis_x),
        json_escape(&atlas.axis_y),
        json_escape(z_label),
        json_escape(&format_human_rational(atlas.x_lo)),
        json_escape(&format_human_rational(atlas.x_hi)),
        json_escape(&format_human_rational(atlas.y_lo)),
        json_escape(&format_human_rational(atlas.y_hi)),
        regime_z_min,
        regime_z_max,
        regimes_json,
        walls_json,
        opt_json,
        flip_json,
    );

    render_webgl3d_page(&title, &subtitle, &payload)
}

fn opt_rat_f64(r: Option<Rational>) -> Option<f64> {
    r.and_then(|v| v.to_fixed_decimal(6).parse::<f64>().ok())
}

fn opt_rat_pct(r: Option<Rational>) -> String {
    r.map(format_pct).unwrap_or_else(|| "n/a".to_string())
}

/// Renders a zero-CDN single-file interactive WebGL2 3D tuning plateau for a 2D parameter sweep,
/// extruding every exact convex polygon into a 3D prism with live metric switching, optimal
/// region highlighting, and clickable region-boundary record-flip walls.
pub fn render_tune_2d_3d_html(report: &TuneReport2D) -> String {
    let x_span = report
        .x_hi
        .checked_sub(report.x_lo)
        .unwrap_or(Rational::ONE);
    let y_span = report
        .y_hi
        .checked_sub(report.y_lo)
        .unwrap_or(Rational::ONE);

    let best_idx = report.best.as_ref().map(|b| b.index);
    let best_reg_idx = report.best_region.as_ref().map(|r| r.index);
    let best_reg_cells: BTreeSet<usize> = report
        .best_region
        .as_ref()
        .map(|r| r.cells.iter().copied().collect())
        .unwrap_or_default();

    let mut cell_to_region: BTreeMap<usize, usize> = BTreeMap::new();
    for reg in &report.regions {
        for &cid in &reg.cells {
            cell_to_region.insert(cid, reg.index);
        }
    }

    let max_cost = report
        .cells
        .iter()
        .filter_map(|c| c.weighted_cost.to_fixed_decimal(6).parse::<f64>().ok())
        .fold(1.0_f64, f64::max)
        .max(1.0);

    let mut ordered: Vec<&TuneCell2D> = report.cells.iter().collect();
    ordered.sort_by(|a, b| {
        let a_best = Some(a.index) == best_idx;
        let b_best = Some(b.index) == best_idx;
        let a_in_reg = best_reg_cells.contains(&a.index);
        let b_in_reg = best_reg_cells.contains(&b.index);
        b_best
            .cmp(&a_best)
            .then_with(|| b_in_reg.cmp(&a_in_reg))
            .then_with(|| b.feasible.cmp(&a.feasible))
            .then_with(|| compare_tune_2d_candidates(a, b, report.objective))
    });

    let mut cells_json = String::from("[");
    for (pos, c) in ordered.iter().enumerate() {
        if pos > 0 {
            cells_json.push(',');
        }
        let mut verts_json = String::from("[");
        for (vi, v) in c.polygon.vertices.iter().enumerate() {
            if vi > 0 {
                verts_json.push(',');
            }
            verts_json.push_str(&format!(
                r#"{{"nx":{},"ny":{},"x":"{}","y":"{}"}}"#,
                norm_coord(v.x, report.x_lo, x_span),
                norm_coord(v.y, report.y_lo, y_span),
                json_escape(&v.x.to_exact_string()),
                json_escape(&v.y.to_exact_string()),
            ));
        }
        verts_json.push(']');

        let is_best = Some(c.index) == best_idx;
        let is_co_opt = !is_best
            && report.best.as_ref().is_some_and(|b| {
                c.feasible
                    && compare_objective_2d(c, b, report.objective) == std::cmp::Ordering::Equal
            });
        let in_best_region = best_reg_cells.contains(&c.index);
        let reg_id = cell_to_region.get(&c.index).copied().unwrap_or(c.index);

        let f1_val = opt_rat_f64(c.f1).unwrap_or(0.0);
        let prec_val = opt_rat_f64(c.precision).unwrap_or(0.0);
        let rec_val = opt_rat_f64(c.recall).unwrap_or(0.0);
        let acc_val = opt_rat_f64(c.accuracy).unwrap_or(0.0);
        let cost_raw = c
            .weighted_cost
            .to_fixed_decimal(6)
            .parse::<f64>()
            .unwrap_or(max_cost);
        let cost_inv = ((max_cost - cost_raw) / max_cost).clamp(0.02, 1.0);

        let mut boundary_notes = Vec::new();
        if let Some(reg) = report.regions.iter().find(|r| r.index == reg_id) {
            for b in &reg.boundaries {
                let flips: Vec<String> = b
                    .changes
                    .iter()
                    .take(8)
                    .map(|ch| format!("{}: {}→{}", ch.id, ch.from, ch.to))
                    .collect();
                let extra = if b.changes.len() > 8 {
                    format!(" (+{} more)", b.changes.len() - 8)
                } else {
                    String::new()
                };
                boundary_notes.push(format!("#R{}: {}{}", b.neighbor, flips.join(", "), extra));
            }
        }

        cells_json.push_str(&format!(
            r#"{{"index":{},"region":{},"verts":{},"wnx":{},"wny":{},"wx":"{}","wy":"{}","f1":{:.6},"prec":{:.6},"rec":{:.6},"acc":{:.6},"costInv":{:.6},"f1Str":"{}","precStr":"{}","recStr":"{}","fprStr":"{}","accStr":"{}","costStr":"{}","tp":{},"fp":{},"tn":{},"fn":{},"unres":{},"oos":{},"area":"{}","areaFrac":"{}","feasible":{},"isBest":{},"isCoOpt":{},"inBestReg":{},"bounds":"{}"}}"#,
            c.index,
            reg_id,
            verts_json,
            norm_coord(c.witness.x, report.x_lo, x_span),
            norm_coord(c.witness.y, report.y_lo, y_span),
            json_escape(&c.witness.x.to_exact_string()),
            json_escape(&c.witness.y.to_exact_string()),
            f1_val,
            prec_val,
            rec_val,
            acc_val,
            cost_inv,
            json_escape(&opt_rat_pct(c.f1)),
            json_escape(&opt_rat_pct(c.precision)),
            json_escape(&opt_rat_pct(c.recall)),
            json_escape(&opt_rat_pct(c.fpr)),
            json_escape(&opt_rat_pct(c.accuracy)),
            json_escape(&format_human_rational(c.weighted_cost)),
            c.tp,
            c.fp,
            c.tn,
            c.fn_count,
            c.unresolved,
            c.outside_scope,
            json_escape(&c.area.to_exact_string()),
            json_escape(&format_pct_wide(&c.area_fraction)),
            c.feasible,
            is_best,
            is_co_opt,
            in_best_region,
            json_escape(&boundary_notes.join(" | ")),
        ));
    }
    cells_json.push(']');

    let default_metric = match report.objective {
        crate::calibrate::TuneObjective::F1 => "f1",
        crate::calibrate::TuneObjective::Precision => "prec",
        crate::calibrate::TuneObjective::Recall => "rec",
        crate::calibrate::TuneObjective::Accuracy => "acc",
        crate::calibrate::TuneObjective::Cost => "costInv",
    };

    let opt_marker = match &report.best {
        Some(b) => {
            let h = match report.objective {
                crate::calibrate::TuneObjective::F1 => opt_rat_f64(b.f1).unwrap_or(0.0),
                crate::calibrate::TuneObjective::Precision => {
                    opt_rat_f64(b.precision).unwrap_or(0.0)
                }
                crate::calibrate::TuneObjective::Recall => opt_rat_f64(b.recall).unwrap_or(0.0),
                crate::calibrate::TuneObjective::Accuracy => opt_rat_f64(b.accuracy).unwrap_or(0.0),
                crate::calibrate::TuneObjective::Cost => {
                    let c = b
                        .weighted_cost
                        .to_fixed_decimal(6)
                        .parse::<f64>()
                        .unwrap_or(max_cost);
                    ((max_cost - c) / max_cost).clamp(0.02, 1.0)
                }
            };
            format!(
                r#"{{"nx":{},"ny":{},"z":{:.6},"x":"{}","y":"{}","reg":{}}}"#,
                norm_coord(b.witness.x, report.x_lo, x_span),
                norm_coord(b.witness.y, report.y_lo, y_span),
                h,
                json_escape(&b.witness.x.to_exact_string()),
                json_escape(&b.witness.y.to_exact_string()),
                best_reg_idx.unwrap_or(b.index),
            )
        }
        None => "null".to_string(),
    };

    let title = format!("Graphula 3D Tuning Plateau — {}", report.graph_id);
    let subtitle = format!(
        "{} ∈ [{}, {}] × {} ∈ [{}, {}] · {}==\"{}\" · {} cells in {} regions · Optimal plateau: {}",
        report.axis_x,
        format_human_rational(report.x_lo),
        format_human_rational(report.x_hi),
        report.axis_y,
        format_human_rational(report.y_lo),
        format_human_rational(report.y_hi),
        report.output,
        report.positive_label,
        report.cells_count,
        report.regions_count,
        format_pct_wide(&report.optimal_area_fraction),
    );

    let payload = format!(
        r#"{{"mode":"tune2d","graphId":"{}","axisX":"{}","axisY":"{}","xLo":"{}","xHi":"{}","yLo":"{}","yHi":"{}","defaultMetric":"{}","cellsListed":{},"cellsCount":{},"regionsCount":{},"optFrac":"{}","cells":{},"opt":{}}}"#,
        json_escape(&report.graph_id),
        json_escape(&report.axis_x),
        json_escape(&report.axis_y),
        json_escape(&format_human_rational(report.x_lo)),
        json_escape(&format_human_rational(report.x_hi)),
        json_escape(&format_human_rational(report.y_lo)),
        json_escape(&format_human_rational(report.y_hi)),
        default_metric,
        report.cells_listed,
        report.cells_count,
        report.regions_count,
        json_escape(&format_pct_wide(&report.optimal_area_fraction)),
        cells_json,
        opt_marker,
    );

    render_webgl3d_page(&title, &subtitle, &payload)
}

fn render_webgl3d_page(title: &str, subtitle: &str, data_json: &str) -> String {
    let mut html = String::with_capacity(28 * 1024 + data_json.len());
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\"/>\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"/>\n<title>");
    html.push_str(&html_escape(title));
    html.push_str("</title>\n<style>\n");
    html.push_str(HTML3D_CSS);
    html.push_str("\n</style>\n</head>\n<body>\n<div class=\"app\">\n<header class=\"topbar\">\n  <div class=\"brand\">\n    <span class=\"badge\">3D EXACT GEOMETRY</span>\n    <div>\n      <h1>");
    html.push_str(&html_escape(title));
    html.push_str("</h1>\n      <p class=\"sub\">");
    html.push_str(&html_escape(subtitle));
    html.push_str("</p>\n    </div>\n  </div>\n  <div class=\"toolbar\">\n    <span id=\"metricWrap\" class=\"ctrl-group\" style=\"display:none\">\n      <label>Metric</label>\n      <select id=\"metricSel\">\n        <option value=\"f1\">F1 Score</option>\n        <option value=\"prec\">Precision</option>\n        <option value=\"rec\">Recall</option>\n        <option value=\"acc\">Accuracy</option>\n        <option value=\"costInv\">Inv. Cost</option>\n      </select>\n    </span>\n    <span class=\"ctrl-group\">\n      <label>Z-Scale</label>\n      <input id=\"zScale\" type=\"range\" min=\"0.25\" max=\"2.4\" step=\"0.05\" value=\"1.0\"/>\n    </span>\n    <button id=\"btnIso\" class=\"btn active\" type=\"button\">Iso</button>\n    <button id=\"btnTop\" class=\"btn\" type=\"button\">Top</button>\n    <button id=\"btnSide\" class=\"btn\" type=\"button\">Cliff</button>\n    <button id=\"btnSpin\" class=\"btn\" type=\"button\">Spin</button>\n    <button id=\"btnWire\" class=\"btn active\" type=\"button\">Wire</button>\n    <button id=\"btnContour\" class=\"btn active\" type=\"button\">Contours</button>\n  </div>\n</header>\n<main class=\"stage\">\n  <canvas id=\"glCanvas\"></canvas>\n  <div id=\"labelsLayer\" class=\"labels-layer\"></div>\n  <aside id=\"inspector\" class=\"hud\"></aside>\n  <div class=\"hint\">Drag: Orbit · Shift/Right-Drag: Pan · Scroll: Zoom · Click Polygon: Inspect Exact Rational Cell</div>\n</main>\n</div>\n<script>\n");
    html.push_str(JS_HTML_ESCAPE);
    html.push_str("\nconst SCENE = ");
    html.push_str(data_json);
    html.push_str(";\n");
    html.push_str(HTML3D_JS);
    html.push_str("\n</script>\n</body>\n</html>\n");
    html
}

const HTML3D_CSS: &str = r#"
:root {
  --bg: #050811;
  --panel: rgba(15, 23, 42, 0.84);
  --border: rgba(56, 189, 248, 0.22);
  --fg: #f8fafc;
  --muted: #94a3b8;
  --accent: #38bdf8;
  --gold: #facc15;
  --mono: ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
  --sans: -apple-system, BlinkMacSystemFont, 'Inter', 'Segoe UI', sans-serif;
}
* { box-sizing: border-box; }
html, body { margin: 0; padding: 0; width: 100%; height: 100%; overflow: hidden; background: var(--bg); color: var(--fg); font-family: var(--sans); }
.app { display: flex; flex-direction: column; width: 100%; height: 100%; }
.topbar {
  display: flex; align-items: center; justify-content: space-between; gap: 14px; flex-wrap: wrap;
  padding: 10px 18px; border-bottom: 1px solid var(--border);
  background: linear-gradient(180deg, rgba(15, 23, 42, 0.96), rgba(9, 13, 24, 0.92));
}
.brand { display: flex; align-items: center; gap: 12px; min-width: 0; }
.badge {
  font-family: var(--mono); font-size: 10px; font-weight: 700; letter-spacing: 0.08em;
  padding: 4px 8px; border-radius: 6px; color: #0b1120;
  background: linear-gradient(135deg, #38bdf8, #2dd4bf);
}
h1 { margin: 0; font-size: 15px; font-weight: 700; letter-spacing: -0.01em; }
.sub { margin: 2px 0 0; font-size: 11px; color: var(--muted); font-family: var(--mono); }
.toolbar { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.ctrl-group { display: inline-flex; align-items: center; gap: 6px; padding: 3px 8px; border: 1px solid var(--border); border-radius: 8px; background: rgba(15, 23, 42, 0.7); font-size: 11px; color: var(--muted); }
.ctrl-group select { background: #0f172a; color: var(--fg); border: 1px solid #334155; border-radius: 5px; font-size: 11px; padding: 2px 6px; }
.ctrl-group input[type=range] { width: 76px; accent-color: var(--accent); }
.btn {
  border: 1px solid #334155; background: #0f172a; color: #cbd5e1;
  font-size: 11px; font-weight: 600; padding: 5px 10px; border-radius: 7px; cursor: pointer;
}
.btn:hover { border-color: var(--accent); color: var(--fg); }
.btn.active { border-color: var(--accent); background: rgba(56, 189, 248, 0.16); color: #e0f2fe; }
.stage { position: relative; flex: 1; min-height: 0; overflow: hidden;
  background: radial-gradient(circle at 50% 42%, rgba(56, 189, 248, 0.08), transparent 60%), var(--bg);
}
#glCanvas { width: 100%; height: 100%; display: block; cursor: grab; }
#glCanvas:active { cursor: grabbing; }
.labels-layer { position: absolute; inset: 0; pointer-events: none; overflow: hidden; }
.axis-lbl {
  position: absolute; transform: translate(-50%, -50%);
  font-family: var(--mono); font-size: 10px; color: #cbd5e1;
  background: rgba(5, 8, 17, 0.78); padding: 2px 6px; border-radius: 4px;
  border: 1px solid rgba(148, 163, 184, 0.22); white-space: nowrap;
}
.axis-lbl.title { color: #38bdf8; font-weight: 700; border-color: rgba(56, 189, 248, 0.4); }
.hud {
  position: absolute; top: 14px; right: 14px; width: 330px; max-height: calc(100% - 56px);
  overflow-y: auto; padding: 14px; border-radius: 12px;
  background: var(--panel); backdrop-filter: blur(12px);
  border: 1px solid var(--border); box-shadow: 0 18px 40px rgba(0, 0, 0, 0.55);
  font-size: 12px; line-height: 1.45;
}
.hud h2 { margin: 0 0 8px; font-size: 13px; color: var(--accent); font-family: var(--mono); }
.hud .kv { display: flex; justify-content: space-between; gap: 10px; border-bottom: 1px solid rgba(148, 163, 184, 0.12); padding: 4px 0; }
.hud .k { color: var(--muted); }
.hud .v { color: var(--fg); font-family: var(--mono); text-align: right; word-break: break-word; }
.hud .pill { display: inline-block; padding: 2px 7px; border-radius: 999px; font-size: 10px; font-weight: 700; font-family: var(--mono); margin-bottom: 8px; }
.pill.gold { background: rgba(250, 204, 21, 0.2); color: #fde047; border: 1px solid rgba(250, 204, 21, 0.5); }
.pill.teal { background: rgba(45, 212, 191, 0.18); color: #5eead4; border: 1px solid rgba(45, 212, 191, 0.45); }
.pill.rose { background: rgba(251, 113, 133, 0.18); color: #fda4af; border: 1px solid rgba(251, 113, 133, 0.45); }
.hud .sec { margin-top: 8px; padding-top: 8px; border-top: 1px solid rgba(148, 163, 184, 0.16); color: #cbd5e1; font-size: 11px; word-break: break-word; }
.hint {
  position: absolute; left: 14px; bottom: 12px; font-size: 11px; color: var(--muted);
  background: rgba(5, 8, 17, 0.78); padding: 5px 10px; border-radius: 8px;
  border: 1px solid rgba(148, 163, 184, 0.18); pointer-events: none;
}
"#;

const HTML3D_JS: &str = r#"
(() => {
  const canvas = document.getElementById('glCanvas');
  const labelsLayer = document.getElementById('labelsLayer');
  const inspector = document.getElementById('inspector');
  const metricWrap = document.getElementById('metricWrap');
  const metricSel = document.getElementById('metricSel');
  const zScaleEl = document.getElementById('zScale');

  let state = {
    yaw: -0.72, pitch: 0.62, dist: 2.35, target: [0, 0.18, 0],
    zScale: 1.0, showWire: true, showContour: true, spin: false,
    metric: SCENE.defaultMetric || 'f1',
    selectedIdx: 0, hoverIdx: -1
  };
  if (SCENE.mode === 'tune2d') {
    metricWrap.style.display = 'inline-flex';
    metricSel.value = state.metric;
  }

  const PALETTE = [
    [0.22, 0.74, 0.97], [0.08, 0.72, 0.65], [0.51, 0.55, 0.97],
    [0.96, 0.62, 0.04], [0.98, 0.44, 0.52], [0.66, 0.33, 0.97],
    [0.20, 0.83, 0.60], [0.39, 0.40, 0.95]
  ];
  function colorRamp(t) {
    const c = Math.max(0, Math.min(1, t));
    if (c < 0.35) {
      const u = c / 0.35;
      return [0.09 + 0.05 * u, 0.24 + 0.35 * u, 0.46 + 0.38 * u];
    } else if (c < 0.72) {
      const u = (c - 0.35) / 0.37;
      return [0.14 + 0.08 * u, 0.59 + 0.24 * u, 0.84 - 0.24 * u];
    } else {
      const u = (c - 0.72) / 0.28;
      return [0.22 + 0.76 * u, 0.83 - 0.03 * u, 0.60 - 0.52 * u];
    }
  }

  function mat4Persp(fov, aspect, near, far) {
    const f = 1 / Math.tan(fov / 2), nf = 1 / (near - far);
    return new Float32Array([
      f / aspect, 0, 0, 0,
      0, f, 0, 0,
      0, 0, (far + near) * nf, -1,
      0, 0, 2 * far * near * nf, 0
    ]);
  }
  function mat4LookAt(eye, tgt, up) {
    let zx = eye[0] - tgt[0], zy = eye[1] - tgt[1], zz = eye[2] - tgt[2];
    let zl = Math.hypot(zx, zy, zz) || 1; zx /= zl; zy /= zl; zz /= zl;
    let xx = up[1] * zz - up[2] * zy, xy = up[2] * zx - up[0] * zz, xz = up[0] * zy - up[1] * zx;
    let xl = Math.hypot(xx, xy, xz) || 1; xx /= xl; xy /= xl; xz /= xl;
    let yx = zy * xz - zz * xy, yy = zz * xx - zx * xz, yz = zx * xy - zy * xx;
    return new Float32Array([
      xx, yx, zx, 0,
      xy, yy, zy, 0,
      xz, yz, zz, 0,
      -(xx*eye[0]+xy*eye[1]+xz*eye[2]),
      -(yx*eye[0]+yy*eye[1]+yz*eye[2]),
      -(zx*eye[0]+zy*eye[1]+zz*eye[2]), 1
    ]);
  }
  function mat4Mul(a, b) {
    const o = new Float32Array(16);
    for (let c = 0; c < 4; c++) {
      for (let r = 0; r < 4; r++) {
        o[c*4+r] = a[r]*b[c*4] + a[4+r]*b[c*4+1] + a[8+r]*b[c*4+2] + a[12+r]*b[c*4+3];
      }
    }
    return o;
  }
  function mat4Inv(m) {
    const inv = new Float32Array(16);
    inv[0] = m[5]*m[10]*m[15]-m[5]*m[11]*m[14]-m[9]*m[6]*m[15]+m[9]*m[7]*m[14]+m[13]*m[6]*m[11]-m[13]*m[7]*m[10];
    inv[4] = -m[4]*m[10]*m[15]+m[4]*m[11]*m[14]+m[8]*m[6]*m[15]-m[8]*m[7]*m[14]-m[12]*m[6]*m[11]+m[12]*m[7]*m[10];
    inv[8] = m[4]*m[9]*m[15]-m[4]*m[11]*m[13]-m[8]*m[5]*m[15]+m[8]*m[7]*m[13]+m[12]*m[5]*m[11]-m[12]*m[7]*m[9];
    inv[12] = -m[4]*m[9]*m[14]+m[4]*m[10]*m[13]+m[8]*m[5]*m[14]-m[8]*m[6]*m[13]-m[12]*m[5]*m[10]+m[12]*m[6]*m[9];
    inv[1] = -m[1]*m[10]*m[15]+m[1]*m[11]*m[14]+m[9]*m[2]*m[15]-m[9]*m[3]*m[14]-m[13]*m[2]*m[11]+m[13]*m[3]*m[10];
    inv[5] = m[0]*m[10]*m[15]-m[0]*m[11]*m[14]-m[8]*m[2]*m[15]+m[8]*m[3]*m[14]+m[12]*m[2]*m[11]-m[12]*m[3]*m[10];
    inv[9] = -m[0]*m[9]*m[15]+m[0]*m[11]*m[13]+m[8]*m[1]*m[15]-m[8]*m[3]*m[13]-m[12]*m[1]*m[11]+m[12]*m[3]*m[9];
    inv[13] = m[0]*m[9]*m[14]-m[0]*m[10]*m[13]-m[8]*m[1]*m[14]+m[8]*m[2]*m[13]+m[12]*m[1]*m[10]-m[12]*m[2]*m[9];
    inv[2] = m[1]*m[6]*m[15]-m[1]*m[7]*m[14]-m[5]*m[2]*m[15]+m[5]*m[3]*m[14]+m[13]*m[2]*m[7]-m[13]*m[3]*m[6];
    inv[6] = -m[0]*m[6]*m[15]+m[0]*m[7]*m[14]+m[4]*m[2]*m[15]-m[4]*m[3]*m[14]-m[12]*m[2]*m[7]+m[12]*m[3]*m[6];
    inv[10] = m[0]*m[5]*m[15]-m[0]*m[7]*m[13]-m[4]*m[1]*m[15]+m[4]*m[3]*m[13]+m[12]*m[1]*m[7]-m[12]*m[3]*m[5];
    inv[14] = -m[0]*m[5]*m[14]+m[0]*m[6]*m[13]+m[4]*m[1]*m[14]-m[4]*m[2]*m[13]-m[12]*m[1]*m[6]+m[12]*m[2]*m[5];
    inv[3] = -m[1]*m[6]*m[11]+m[1]*m[7]*m[10]+m[5]*m[2]*m[11]-m[5]*m[3]*m[10]-m[9]*m[2]*m[7]+m[9]*m[3]*m[6];
    inv[7] = m[0]*m[6]*m[11]-m[0]*m[7]*m[10]-m[4]*m[2]*m[11]+m[4]*m[3]*m[10]+m[8]*m[2]*m[7]-m[8]*m[3]*m[6];
    inv[11] = -m[0]*m[5]*m[11]+m[0]*m[7]*m[9]+m[4]*m[1]*m[11]-m[4]*m[3]*m[9]-m[8]*m[1]*m[7]+m[8]*m[3]*m[5];
    inv[15] = m[0]*m[5]*m[10]-m[0]*m[6]*m[9]-m[4]*m[1]*m[10]+m[4]*m[2]*m[9]+m[8]*m[1]*m[6]-m[8]*m[2]*m[5];
    const det = m[0]*inv[0]+m[1]*inv[4]+m[2]*inv[8]+m[3]*inv[12];
    if (Math.abs(det) < 1e-12) return null;
    for (let i = 0; i < 16; i++) inv[i] /= det;
    return inv;
  }
  function unproject(ndcX, ndcY, ndcZ, invVP) {
    const x = invVP[0]*ndcX + invVP[4]*ndcY + invVP[8]*ndcZ + invVP[12];
    const y = invVP[1]*ndcX + invVP[5]*ndcY + invVP[9]*ndcZ + invVP[13];
    const z = invVP[2]*ndcX + invVP[6]*ndcY + invVP[10]*ndcZ + invVP[14];
    const w = invVP[3]*ndcX + invVP[7]*ndcY + invVP[11]*ndcZ + invVP[15];
    return [x / w, y / w, z / w];
  }
  function triNormal(a, b, c) {
    const ux = b[0]-a[0], uy = b[1]-a[1], uz = b[2]-a[2];
    const vx = c[0]-a[0], vy = c[1]-a[1], vz = c[2]-a[2];
    let nx = uy*vz - uz*vy, ny = uz*vx - ux*vz, nz = ux*vy - uy*vx;
    if (ny < 0 && Math.abs(ny) > 1e-7) { nx = -nx; ny = -ny; nz = -nz; }
    const l = Math.hypot(nx, ny, nz) || 1;
    return [nx/l, ny/l, nz/l];
  }

  function buildGeometry() {
    const triPos = [], triNorm = [], triCol = [], triMeta = [], pickTris = [];
    const wirePos = [], wireCol = [];
    const wallPos = [], wallCol = [];
    const markerPos = [], markerCol = [];
    const worldX = nx => (nx - 0.5) * 1.4;
    const worldZ = ny => (0.5 - ny) * 1.4;

    function pushTri(a, b, c, col, itemIdx, isTop) {
      const n = triNormal(a, b, c);
      triPos.push(...a, ...b, ...c);
      triNorm.push(...n, ...n, ...n);
      triCol.push(...col, ...col, ...col);
      triMeta.push(itemIdx, itemIdx, itemIdx);
      if (isTop) pickTris.push({ a, b, c, idx: itemIdx });
    }
    function pushLine(a, b, col) {
      wirePos.push(...a, ...b);
      wireCol.push(...col, ...col);
    }

    let zMin = 0, zMax = 1;
    if (SCENE.mode === 'atlas2d') {
      zMin = SCENE.zMin;
      zMax = SCENE.zMax;
      const span = Math.max(1e-9, zMax - zMin);
      const mapY = z => (0.04 + 0.68 * ((z - zMin) / span)) * state.zScale;
      const baseY = 0.0;

      for (let i = 0; i < SCENE.regimes.length; i++) {
        const r = SCENE.regimes[i];
        const pts = r.verts.map(v => [worldX(v.nx), mapY(v.z), worldZ(v.ny)]);
        let col;
        if (r.status === 'unresolved') col = [0.78, 0.56, 0.16];
        else if (r.status === 'outsideScope') col = [0.42, 0.25, 0.34];
        else if (r.status === 'sym' || r.status === 'set') col = PALETTE[i % PALETTE.length];
        else col = colorRamp((r.wz - zMin) / span);

        for (let k = 1; k + 1 < pts.length; k++) {
          pushTri(pts[0], pts[k], pts[k + 1], col, i, true);
        }
        const wc = i === state.selectedIdx ? [0.98, 0.80, 0.08] : [0.85, 0.94, 1.0];
        for (let k = 0; k < pts.length; k++) {
          const p0 = pts[k], p1 = pts[(k + 1) % pts.length];
          pushLine([p0[0], p0[1] + 0.002, p0[2]], [p1[0], p1[1] + 0.002, p1[2]], wc);
          pushLine([p0[0], baseY, p0[2]], [p1[0], baseY, p1[2]], [0.16, 0.26, 0.42]);
        }
      }

      for (const w of SCENE.walls) {
        const x0 = worldX(w.nx0), z0 = worldZ(w.ny0);
        const x1 = worldX(w.nx1), z1 = worldZ(w.ny1);
        const yl0 = mapY(w.zl0), yl1 = mapY(w.zl1);
        const yr0 = mapY(w.zr0), yr1 = mapY(w.zr1);
        const wc = w.kind === 'cliff' ? [0.98, 0.44, 0.52] : w.kind === 'label_flip' ? [0.75, 0.52, 0.99] : [0.22, 0.74, 0.97];
        if (w.step) {
          wallPos.push(x0, yl0, z0, x1, yl1, z1, x1, yr1, z1);
          wallPos.push(x0, yl0, z0, x1, yr1, z1, x0, yr0, z0);
          for (let q = 0; q < 6; q++) wallCol.push(...wc);
        }
        const top0 = Math.max(yl0, yr0) + 0.004, top1 = Math.max(yl1, yr1) + 0.004;
        pushLine([x0, top0, z0], [x1, top1, z1], wc);
      }

      if (SCENE.opt) {
        const ox = worldX(SCENE.opt.nx), oz = worldZ(SCENE.opt.ny), oy = mapY(SCENE.opt.z);
        pushLine([ox, 0, oz], [ox, oy + 0.22, oz], [0.98, 0.80, 0.08]);
        markerPos.push(ox, oy + 0.24, oz);
        markerCol.push(0.98, 0.80, 0.08);
      }
      if (SCENE.flip) {
        const sx = worldX(SCENE.flip.snx), sz = worldZ(SCENE.flip.sny), sy = mapY(SCENE.flip.sz);
        const tx = worldX(SCENE.flip.tnx), tz = worldZ(SCENE.flip.tny), ty = mapY(SCENE.flip.tz);
        const segs = 24;
        for (let s = 0; s < segs; s++) {
          const t0 = s / segs, t1 = (s + 1) / segs;
          const arc = t => Math.sin(t * Math.PI) * 0.24;
          pushLine(
            [sx + (tx - sx) * t0, sy + (ty - sy) * t0 + arc(t0), sz + (tz - sz) * t0],
            [sx + (tx - sx) * t1, sy + (ty - sy) * t1 + arc(t1), sz + (tz - sz) * t1],
            [0.20, 0.83, 0.60]
          );
        }
        markerPos.push(sx, sy + 0.03, sz, tx, ty + 0.03, tz);
        markerCol.push(0.98, 0.44, 0.52, 0.20, 0.83, 0.60);
      }
    } else {
      const cells = SCENE.cells || [];
      for (let i = 0; i < cells.length; i++) {
        const c = cells[i];
        const rawH = Math.max(0.02, Number(c[state.metric] || 0));
        const h = (0.04 + 0.68 * rawH) * state.zScale;
        const ptsTop = c.verts.map(v => [worldX(v.nx), h, worldZ(v.ny)]);
        const ptsBot = c.verts.map(v => [worldX(v.nx), 0.0, worldZ(v.ny)]);
        let col;
        if (c.isBest) col = [0.98, 0.80, 0.08];
        else if (c.inBestReg) col = [0.92, 0.70, 0.16];
        else if (c.isCoOpt) col = [0.20, 0.83, 0.60];
        else if (!c.feasible) col = [0.24, 0.28, 0.36];
        else col = colorRamp(rawH);

        for (let k = 1; k + 1 < ptsTop.length; k++) {
          pushTri(ptsTop[0], ptsTop[k], ptsTop[k + 1], col, i, true);
        }
        const sideCol = [col[0] * 0.68, col[1] * 0.68, col[2] * 0.68];
        for (let k = 0; k < ptsTop.length; k++) {
          const nk = (k + 1) % ptsTop.length;
          pushTri(ptsBot[k], ptsBot[nk], ptsTop[nk], sideCol, i, false);
          pushTri(ptsBot[k], ptsTop[nk], ptsTop[k], sideCol, i, false);
          const wc = i === state.selectedIdx ? [0.98, 0.80, 0.08] : [0.75, 0.86, 0.98];
          pushLine([ptsTop[k][0], h + 0.002, ptsTop[k][2]], [ptsTop[nk][0], h + 0.002, ptsTop[nk][2]], wc);
        }
      }
      if (SCENE.opt) {
        const ox = worldX(SCENE.opt.nx), oz = worldZ(SCENE.opt.ny);
        const oy = (0.04 + 0.68 * SCENE.opt.z) * state.zScale;
        pushLine([ox, 0, oz], [ox, oy + 0.22, oz], [0.98, 0.80, 0.08]);
        markerPos.push(ox, oy + 0.24, oz);
        markerCol.push(0.98, 0.80, 0.08);
      }
    }

    // Reference floor grid lines.
    for (let g = 0; g <= 8; g++) {
      const p = -0.7 + (1.4 * g) / 8;
      const gc = (g === 0 || g === 8) ? [0.28, 0.42, 0.62] : [0.10, 0.16, 0.26];
      pushLine([-0.7, -0.002, p], [0.7, -0.002, p], gc);
      pushLine([p, -0.002, -0.7], [p, -0.002, 0.7], gc);
    }

    return {
      triPos: new Float32Array(triPos), triNorm: new Float32Array(triNorm),
      triCol: new Float32Array(triCol), triMeta: new Float32Array(triMeta),
      wirePos: new Float32Array(wirePos), wireCol: new Float32Array(wireCol),
      wallPos: new Float32Array(wallPos), wallCol: new Float32Array(wallCol),
      markerPos: new Float32Array(markerPos), markerCol: new Float32Array(markerCol),
      pickTris, zMin, zMax
    };
  }

  function renderInspector(idx) {
    if (SCENE.mode === 'atlas2d') {
      const r = SCENE.regimes[idx] || SCENE.regimes[0];
      if (!r) { inspector.innerHTML = '<h2>No regimes</h2>'; return; }
      const pillCls = r.status === 'unresolved' ? 'gold' : r.status === 'outsideScope' ? 'rose' : 'teal';
      inspector.innerHTML =
        '<div class="pill ' + pillCls + '">' + esc(r.status.toUpperCase()) + '</div>' +
        '<h2>Regime #' + esc(r.index) + '</h2>' +
        '<div class="kv"><span class="k">' + esc(SCENE.zLabel) + '</span><span class="v">' + esc(r.formula) + '</span></div>' +
        '<div class="kv"><span class="k">Witness</span><span class="v">(' + esc(r.wx) + ', ' + esc(r.wy) + ')</span></div>' +
        '<div class="kv"><span class="k">At Witness</span><span class="v">' + esc(r.wzx) + '</span></div>' +
        '<div class="kv"><span class="k">Slope ∂z/∂x</span><span class="v">' + esc(r.slopeX) + '</span></div>' +
        '<div class="kv"><span class="k">Slope ∂z/∂y</span><span class="v">' + esc(r.slopeY) + '</span></div>' +
        '<div class="kv"><span class="k">Area Share</span><span class="v">' + esc(r.areaFrac) + '</span></div>' +
        '<div class="kv"><span class="k">Exact Area</span><span class="v">' + esc(r.area) + '</span></div>' +
        '<div class="sec"><strong>Outputs:</strong> ' + esc(r.outputs || 'none') + '</div>' +
        '<div class="sec"><strong>Active Branches:</strong> ' + esc(r.branches || 'none') + '</div>' +
        '<div class="sec"><strong>Citations:</strong> ' + esc(r.citations || 'none') + '</div>' +
        (SCENE.opt ? '<div class="sec"><strong>Optimum (' + esc(SCENE.opt.dir) + ' ' + esc(SCENE.opt.obj) + '):</strong> (' + esc(SCENE.opt.x) + ', ' + esc(SCENE.opt.y) + ') = ' + esc(SCENE.opt.val) + '</div>' : '') +
        (SCENE.flip ? '<div class="sec"><strong>Flip Trajectory:</strong> (' + esc(SCENE.flip.sx) + ', ' + esc(SCENE.flip.sy) + ') → (' + esc(SCENE.flip.tx) + ', ' + esc(SCENE.flip.ty) + ') · L1=' + esc(SCENE.flip.dist) + '</div>' : '');
    } else {
      const c = SCENE.cells[idx] || SCENE.cells[0];
      if (!c) {
        inspector.innerHTML = '<div class="pill gold">SUMMARY</div><h2>' + esc(SCENE.cellsCount) + ' Cells / ' + esc(SCENE.regionsCount) + ' Regions</h2><div class="kv"><span class="k">Optimal Plateau</span><span class="v">' + esc(SCENE.optFrac) + '</span></div>';
        return;
      }
      const badge = c.isBest ? 'OPTIMAL CELL · #R' + c.region : c.inBestReg ? 'BEST REGION #R' + c.region : c.isCoOpt ? 'CO-OPTIMAL · #R' + c.region : c.feasible ? 'REGION #R' + c.region : 'INFEASIBLE';
      const cls = c.isBest || c.inBestReg ? 'gold' : c.feasible ? 'teal' : 'rose';
      inspector.innerHTML =
        '<div class="pill ' + cls + '">' + esc(badge) + '</div>' +
        '<h2>Cell #' + esc(c.index) + '</h2>' +
        '<div class="kv"><span class="k">Witness</span><span class="v">(' + esc(c.wx) + ', ' + esc(c.wy) + ')</span></div>' +
        '<div class="kv"><span class="k">F1 / Prec / Rec</span><span class="v">' + esc(c.f1Str) + ' / ' + esc(c.precStr) + ' / ' + esc(c.recStr) + '</span></div>' +
        '<div class="kv"><span class="k">Accuracy / FPR</span><span class="v">' + esc(c.accStr) + ' / ' + esc(c.fprStr) + '</span></div>' +
        '<div class="kv"><span class="k">Weighted Cost</span><span class="v">' + esc(c.costStr) + '</span></div>' +
        '<div class="kv"><span class="k">TP / FP / TN / FN</span><span class="v">' + esc(c.tp) + ' / ' + esc(c.fp) + ' / ' + esc(c.tn) + ' / ' + esc(c.fn) + '</span></div>' +
        '<div class="kv"><span class="k">Area Share</span><span class="v">' + esc(c.areaFrac) + '</span></div>' +
        '<div class="sec"><strong>Region Boundary Flips:</strong> ' + esc(c.bounds || 'none') + '</div>';
    }
  }

  let geom = buildGeometry();
  renderInspector(state.selectedIdx);

  const gl = canvas.getContext('webgl2', { antialias: true, alpha: true });
  let program = null, wallProg = null, lineProg = null, buffers = null;

  function initGL() {
    if (!gl) return false;
    function compile(type, src) {
      const sh = gl.createShader(type);
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(sh));
      return sh;
    }
    function link(vs, fs) {
      const p = gl.createProgram();
      gl.attachShader(p, compile(gl.VERTEX_SHADER, vs));
      gl.attachShader(p, compile(gl.FRAGMENT_SHADER, fs));
      gl.linkProgram(p);
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
      return p;
    }

    program = link(
      `#version 300 es
      layout(location=0) in vec3 aPos;
      layout(location=1) in vec3 aNorm;
      layout(location=2) in vec3 aCol;
      layout(location=3) in float aMeta;
      uniform mat4 uMVP;
      out vec3 vNorm; out vec3 vCol; out vec3 vPos; out float vMeta;
      void main() {
        gl_Position = uMVP * vec4(aPos, 1.0);
        vNorm = aNorm; vCol = aCol; vPos = aPos; vMeta = aMeta;
      }`,
      `#version 300 es
      precision highp float;
      in vec3 vNorm; in vec3 vCol; in vec3 vPos; in float vMeta;
      uniform vec3 uEye;
      uniform float uSel;
      uniform float uHover;
      uniform float uShowContour;
      out vec4 fragColor;
      void main() {
        vec3 n = normalize(vNorm);
        vec3 l = normalize(vec3(0.55, 0.90, 0.45));
        vec3 v = normalize(uEye - vPos);
        float diff = max(dot(n, l), 0.0);
        float hemi = 0.42 + 0.25 * n.y;
        float fres = pow(1.0 - max(dot(n, v), 0.0), 3.0) * 0.22;
        vec3 col = vCol * (hemi + 0.52 * diff) + vec3(0.25, 0.65, 0.95) * fres;
        if (uShowContour > 0.5) {
          float g = abs(fract(vPos.y * 12.0) - 0.5) / max(fwidth(vPos.y * 12.0), 0.001);
          float line = 1.0 - min(g, 1.0);
          col = mix(col, vec3(0.95, 0.98, 1.0), line * 0.24);
        }
        if (abs(vMeta - uSel) < 0.25) col = mix(col, vec3(1.0, 0.88, 0.35), 0.28);
        else if (abs(vMeta - uHover) < 0.25) col = mix(col, vec3(0.45, 0.90, 1.0), 0.22);
        fragColor = vec4(col, 1.0);
      }`
    );

    lineProg = link(
      `#version 300 es
      layout(location=0) in vec3 aPos;
      layout(location=1) in vec3 aCol;
      uniform mat4 uMVP;
      uniform float uPointSize;
      out vec3 vCol;
      void main() { gl_Position = uMVP * vec4(aPos, 1.0); gl_PointSize = uPointSize; vCol = aCol; }`,
      `#version 300 es
      precision highp float;
      in vec3 vCol;
      uniform float uAlpha;
      out vec4 fragColor;
      void main() { fragColor = vec4(vCol, uAlpha); }`
    );
    wallProg = lineProg;
    return true;
  }

  function uploadBuffers() {
    if (!gl) return;
    if (buffers) {
      for (const k of Object.keys(buffers)) gl.deleteBuffer(buffers[k]);
    }
    const mk = (data) => {
      const b = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, b);
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
      return b;
    };
    buffers = {
      triPos: mk(geom.triPos), triNorm: mk(geom.triNorm), triCol: mk(geom.triCol), triMeta: mk(geom.triMeta),
      wirePos: mk(geom.wirePos), wireCol: mk(geom.wireCol),
      wallPos: mk(geom.wallPos), wallCol: mk(geom.wallCol),
      markerPos: mk(geom.markerPos), markerCol: mk(geom.markerCol)
    };
  }

  const hasGL = (() => { try { return initGL(); } catch (_) { return false; } })();
  if (hasGL) uploadBuffers();

  function currentEye() {
    const cp = Math.cos(state.pitch);
    return [
      state.target[0] + state.dist * cp * Math.cos(state.yaw),
      state.target[1] + state.dist * Math.sin(state.pitch),
      state.target[2] + state.dist * cp * Math.sin(state.yaw)
    ];
  }

  function currentMVP() {
    const aspect = Math.max(1, canvas.width) / Math.max(1, canvas.height);
    const proj = mat4Persp(0.68, aspect, 0.05, 40.0);
    const view = mat4LookAt(currentEye(), state.target, [0, 1, 0]);
    return mat4Mul(proj, view);
  }

  function updateLabels(mvp) {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    const pts = [
      { p: [0, -0.02, 0.86], txt: SCENE.axisX + ' [' + SCENE.xLo + ' .. ' + SCENE.xHi + ']', cls: 'title' },
      { p: [-0.88, -0.02, 0], txt: SCENE.axisY + ' [' + SCENE.yLo + ' .. ' + SCENE.yHi + ']', cls: 'title' },
      { p: [-0.74, 0.72 * state.zScale, -0.72], txt: (SCENE.zLabel || state.metric.toUpperCase()), cls: 'title' }
    ];
    let html = '';
    for (const item of pts) {
      const p = item.p;
      const cx = mvp[0]*p[0]+mvp[4]*p[1]+mvp[8]*p[2]+mvp[12];
      const cy = mvp[1]*p[0]+mvp[5]*p[1]+mvp[9]*p[2]+mvp[13];
      const cw = mvp[3]*p[0]+mvp[7]*p[1]+mvp[11]*p[2]+mvp[15];
      if (cw > 0.05) {
        const sx = (cx / cw * 0.5 + 0.5) * w;
        const sy = (-cy / cw * 0.5 + 0.5) * h;
        if (sx >= 0 && sx <= w && sy >= 0 && sy <= h) {
          html += '<div class="axis-lbl ' + item.cls + '" style="left:' + sx.toFixed(1) + 'px;top:' + sy.toFixed(1) + 'px">' + esc(item.txt) + '</div>';
        }
      }
    }
    labelsLayer.innerHTML = html;
  }

  function draw() {
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const w = Math.floor(canvas.clientWidth * dpr), h = Math.floor(canvas.clientHeight * dpr);
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
    if (state.spin) state.yaw += 0.004;
    const mvp = currentMVP();
    updateLabels(mvp);

    if (!hasGL) {
      const ctx = canvas.getContext('2d');
      if (ctx) {
        ctx.fillStyle = '#050811';
        ctx.fillRect(0, 0, w, h);
        ctx.fillStyle = '#94a3b8';
        ctx.font = '14px monospace';
        ctx.fillText('WebGL2 unavailable — inspect cells via polygon list', 24, 36);
      }
      requestAnimationFrame(draw);
      return;
    }

    gl.viewport(0, 0, w, h);
    gl.clearColor(0.02, 0.03, 0.07, 1.0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);

    // 1. Solid polyhedral surfaces
    const triCount = geom.triPos.length / 3;
    if (triCount > 0) {
      gl.useProgram(program);
      gl.uniformMatrix4fv(gl.getUniformLocation(program, 'uMVP'), false, mvp);
      gl.uniform3fv(gl.getUniformLocation(program, 'uEye'), currentEye());
      gl.uniform1f(gl.getUniformLocation(program, 'uSel'), state.selectedIdx);
      gl.uniform1f(gl.getUniformLocation(program, 'uHover'), state.hoverIdx);
      gl.uniform1f(gl.getUniformLocation(program, 'uShowContour'), state.showContour ? 1.0 : 0.0);

      for (const [loc, buf, sz] of [[0, buffers.triPos, 3], [1, buffers.triNorm, 3], [2, buffers.triCol, 3], [3, buffers.triMeta, 1]]) {
        gl.bindBuffer(gl.ARRAY_BUFFER, buf);
        gl.enableVertexAttribArray(loc);
        gl.vertexAttribPointer(loc, sz, gl.FLOAT, false, 0, 0);
      }
      gl.drawArrays(gl.TRIANGLES, 0, triCount);
      gl.disableVertexAttribArray(3);
    }

    // 2. Translucent vertical cliff walls
    const wallCount = geom.wallPos.length / 3;
    if (wallCount > 0) {
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
      gl.depthMask(false);
      gl.useProgram(wallProg);
      gl.uniformMatrix4fv(gl.getUniformLocation(wallProg, 'uMVP'), false, mvp);
      gl.uniform1f(gl.getUniformLocation(wallProg, 'uAlpha'), 0.42);
      gl.uniform1f(gl.getUniformLocation(wallProg, 'uPointSize'), 1.0);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffers.wallPos);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffers.wallCol);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
      gl.drawArrays(gl.TRIANGLES, 0, wallCount);
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    }

    // 3. Wireframe & floor grid
    const wireCount = geom.wirePos.length / 3;
    if (state.showWire && wireCount > 0) {
      gl.useProgram(lineProg);
      gl.uniformMatrix4fv(gl.getUniformLocation(lineProg, 'uMVP'), false, mvp);
      gl.uniform1f(gl.getUniformLocation(lineProg, 'uAlpha'), 0.85);
      gl.uniform1f(gl.getUniformLocation(lineProg, 'uPointSize'), 1.0);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffers.wirePos);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffers.wireCol);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
      gl.drawArrays(gl.LINES, 0, wireCount);
    }

    // 4. Beacons & counterfactual endpoints
    const mCount = geom.markerPos.length / 3;
    if (mCount > 0) {
      gl.useProgram(lineProg);
      gl.uniformMatrix4fv(gl.getUniformLocation(lineProg, 'uMVP'), false, mvp);
      gl.uniform1f(gl.getUniformLocation(lineProg, 'uAlpha'), 1.0);
      gl.uniform1f(gl.getUniformLocation(lineProg, 'uPointSize'), 12.0);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffers.markerPos);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
      gl.bindBuffer(gl.ARRAY_BUFFER, buffers.markerCol);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
      gl.drawArrays(gl.POINTS, 0, mCount);
    }

    requestAnimationFrame(draw);
  }

  function pickAt(clientX, clientY) {
    const rect = canvas.getBoundingClientRect();
    const ndcX = ((clientX - rect.left) / rect.width) * 2 - 1;
    const ndcY = 1 - ((clientY - rect.top) / rect.height) * 2;
    const inv = mat4Inv(currentMVP());
    if (!inv) return -1;
    const p0 = unproject(ndcX, ndcY, -1, inv);
    const p1 = unproject(ndcX, ndcY, 1, inv);
    const dx = p1[0]-p0[0], dy = p1[1]-p0[1], dz = p1[2]-p0[2];
    const dl = Math.hypot(dx, dy, dz) || 1;
    const dir = [dx/dl, dy/dl, dz/dl];

    let bestT = Infinity, bestIdx = -1;
    for (const tri of geom.pickTris) {
      const e1 = [tri.b[0]-tri.a[0], tri.b[1]-tri.a[1], tri.b[2]-tri.a[2]];
      const e2 = [tri.c[0]-tri.a[0], tri.c[1]-tri.a[1], tri.c[2]-tri.a[2]];
      const h = [dir[1]*e2[2]-dir[2]*e2[1], dir[2]*e2[0]-dir[0]*e2[2], dir[0]*e2[1]-dir[1]*e2[0]];
      const a = e1[0]*h[0]+e1[1]*h[1]+e1[2]*h[2];
      if (Math.abs(a) < 1e-7) continue;
      const f = 1 / a;
      const s = [p0[0]-tri.a[0], p0[1]-tri.a[1], p0[2]-tri.a[2]];
      const u = f * (s[0]*h[0]+s[1]*h[1]+s[2]*h[2]);
      if (u < 0 || u > 1) continue;
      const q = [s[1]*e1[2]-s[2]*e1[1], s[2]*e1[0]-s[0]*e1[2], s[0]*e1[1]-s[1]*e1[0]];
      const v = f * (dir[0]*q[0]+dir[1]*q[1]+dir[2]*q[2]);
      if (v < 0 || u + v > 1) continue;
      const t = f * (e2[0]*q[0]+e2[1]*q[1]+e2[2]*q[2]);
      if (t > 0 && t < bestT) { bestT = t; bestIdx = tri.idx; }
    }
    return bestIdx;
  }

  let drag = null, moved = false;
  canvas.addEventListener('pointerdown', e => {
    drag = { x: e.clientX, y: e.clientY, pan: e.shiftKey || e.button === 2 };
    moved = false;
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener('contextmenu', e => e.preventDefault());
  canvas.addEventListener('pointermove', e => {
    if (!drag) {
      state.hoverIdx = pickAt(e.clientX, e.clientY);
      return;
    }
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
    if (Math.hypot(dx, dy) > 3) moved = true;
    drag.x = e.clientX; drag.y = e.clientY;
    if (drag.pan) {
      const s = state.dist * 0.0014;
      state.target[0] -= (Math.sin(state.yaw) * dx) * s;
      state.target[2] += (Math.cos(state.yaw) * dx) * s;
      state.target[1] += dy * s;
    } else {
      state.yaw += dx * 0.007;
      state.pitch = Math.max(0.08, Math.min(1.52, state.pitch + dy * 0.007));
    }
  });
  canvas.addEventListener('pointerup', e => {
    if (drag && !moved) {
      const hit = pickAt(e.clientX, e.clientY);
      if (hit >= 0) {
        state.selectedIdx = hit;
        geom = buildGeometry();
        uploadBuffers();
        renderInspector(hit);
      }
    }
    drag = null;
  });
  canvas.addEventListener('wheel', e => {
    e.preventDefault();
    state.dist = Math.max(0.85, Math.min(7.5, state.dist * (1 + e.deltaY * 0.001)));
  }, { passive: false });

  function rebuild() {
    geom = buildGeometry();
    uploadBuffers();
    renderInspector(state.selectedIdx);
  }
  zScaleEl.addEventListener('input', () => { state.zScale = parseFloat(zScaleEl.value) || 1.0; rebuild(); });
  metricSel.addEventListener('change', () => { state.metric = metricSel.value; rebuild(); });
  document.getElementById('btnIso').onclick = () => { state.yaw = -0.72; state.pitch = 0.62; state.dist = 2.35; state.target = [0, 0.18, 0]; };
  document.getElementById('btnTop').onclick = () => { state.yaw = -1.57; state.pitch = 1.50; state.dist = 2.25; state.target = [0, 0.1, 0]; };
  document.getElementById('btnSide').onclick = () => { state.yaw = -0.15; state.pitch = 0.22; state.dist = 2.20; state.target = [0, 0.22, 0]; };
  document.getElementById('btnSpin').onclick = e => { state.spin = !state.spin; e.target.classList.toggle('active', state.spin); };
  document.getElementById('btnWire').onclick = e => { state.showWire = !state.showWire; e.target.classList.toggle('active', state.showWire); };
  document.getElementById('btnContour').onclick = e => { state.showContour = !state.showContour; e.target.classList.toggle('active', state.showContour); };

  requestAnimationFrame(draw);
})();
"#;
