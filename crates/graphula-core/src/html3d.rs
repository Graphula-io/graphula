//! Zero-CDN interactive WebGL2 3D HTML exporters for 2D regime atlases (`atlas2d_3d`) and
//! 2D joint parameter tuning (`tune2d_3d`).
//!
//! All coordinates and metrics are computed in exact checked `i128` rationals and normalized via
//! exact rational arithmetic to fixed-decimal display coordinates for the WebGL2 vertex buffer
//! while preserving exact rational strings in the inspector panel. No external network URLs or
//! CDN dependencies are emitted.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use graphula_ir::{Outcome, Rational};

use crate::calibrate::{format_pct_wide, TuneObjective};
use crate::html::{
    format_human_rational, format_opt_pct, format_tick, html_escape, json_escape, JS_HTML_ESCAPE,
};
use crate::optimize::{FlipReport2D, OptimizeReport2D};
use crate::poly2d::{Atlas2D, CellFormula2D};
use crate::pwa::ScalarValue;
use crate::tune2d::{
    compare_objective_2d, compare_tune_2d_candidates, TuneCell2D, TuneReport2D,
    MAX_LISTED_TUNE_CELLS_2D,
};

/// Normalized signed coordinate in `[-1.0, 1.0]` computed in exact rationals.
fn norm_signed(val: Rational, lo: Rational, span: Rational) -> String {
    if span.is_zero() {
        return "0".to_string();
    }
    let rel = val
        .checked_sub(lo)
        .and_then(|d| d.checked_div(span))
        .unwrap_or(Rational::ZERO);
    let signed = rel
        .checked_mul(Rational::from_int(2))
        .and_then(|v| v.checked_sub(Rational::ONE))
        .unwrap_or(Rational::ZERO);
    signed.to_fixed_decimal(6)
}

/// Normalized height in `[0.08, 0.96]` computed in exact rationals.
fn norm_height(val: Rational, lo: Rational, span: Rational) -> String {
    let base = Rational::new(8, 100).unwrap_or(Rational::ZERO);
    let range = Rational::new(88, 100).unwrap_or(Rational::ONE);
    let frac = if span.is_zero() {
        Rational::new(1, 2).unwrap_or(Rational::ZERO)
    } else {
        let raw = val
            .checked_sub(lo)
            .and_then(|d| d.checked_div(span))
            .unwrap_or(Rational::ZERO);
        if raw < Rational::ZERO {
            Rational::ZERO
        } else if raw > Rational::ONE {
            Rational::ONE
        } else {
            raw
        }
    };
    let h = base
        .checked_add(frac.checked_mul(range).unwrap_or(Rational::ZERO))
        .unwrap_or(base);
    h.to_fixed_decimal(6)
}

fn spectral_palette(idx: usize) -> &'static str {
    const COLORS: &[&str] = &[
        "#22d3ee", "#3b82f6", "#a78bfa", "#10b981", "#f59e0b", "#38bdf8", "#818cf8", "#14b8a6",
        "#f97316", "#c084fc", "#06b6d4", "#eab308",
    ];
    COLORS[idx % COLORS.len()]
}

fn format_scalar_val(v: &Outcome<ScalarValue>) -> String {
    match v {
        Outcome::Determined(ScalarValue::Num(r)) => format_human_rational(*r),
        Outcome::Determined(ScalarValue::Sym(s)) => s.clone(),
        Outcome::Determined(ScalarValue::Set(set)) => {
            let items: Vec<&str> = set.iter().map(String::as_str).collect();
            format!("{{{}}}", items.join(", "))
        }
        Outcome::Unresolved(u) => format!("unresolved({})", u),
        Outcome::OutsideScope(b) => format!("outsideScope({})", b),
    }
}

fn collect_atlas_output_ids(atlas: &Atlas2D) -> Vec<String> {
    let mut ids = BTreeSet::new();
    for r in &atlas.regimes {
        for k in r.outputs.keys() {
            ids.insert(k.clone());
        }
    }
    ids.into_iter().collect()
}

fn select_atlas_z_output(atlas: &Atlas2D, requested: Option<&str>) -> Option<String> {
    if let Some(req) = requested {
        return Some(req.to_string());
    }
    collect_atlas_output_ids(atlas).into_iter().find(|oid| {
        atlas.regimes.iter().any(|r| {
            matches!(
                r.outputs.get(oid).map(|ro| &ro.formula),
                Some(Outcome::Determined(CellFormula2D::Num(_)))
            )
        })
    })
}

fn tune_metric_value(cell: &TuneCell2D, obj: TuneObjective) -> Option<Rational> {
    match obj {
        TuneObjective::F1 => cell.f1,
        TuneObjective::Recall => cell.recall,
        TuneObjective::Precision => cell.precision,
        TuneObjective::Accuracy => cell.accuracy,
        TuneObjective::Cost => Some(cell.weighted_cost),
    }
}

fn tune_cell_color(cell: &TuneCell2D, feasible: bool, obj: TuneObjective) -> &'static str {
    if !feasible {
        return "#7f1d1d";
    }
    let c95 = Rational::new(95, 100).unwrap_or(Rational::ONE);
    let c85 = Rational::new(85, 100).unwrap_or(Rational::ONE);
    let c70 = Rational::new(70, 100).unwrap_or(Rational::ONE);
    let c50 = Rational::new(50, 100).unwrap_or(Rational::ONE);
    let metric = match obj {
        TuneObjective::Cost => cell.f1,
        _ => tune_metric_value(cell, obj).or(cell.f1),
    };
    match metric {
        Some(v) if v >= c95 => "#10b981",
        Some(v) if v >= c85 => "#22d3ee",
        Some(v) if v >= c70 => "#a78bfa",
        Some(v) if v >= c50 => "#f59e0b",
        _ => "#475569",
    }
}

/// Renders a zero-CDN interactive WebGL2 3D HTML page for a 2D regime atlas (`atlas2d_3d`).
///
/// Exact 2D convex polygons are extruded into 3D prisms (sloped roofs when `z_output` or an
/// auto-selected numeric output is affine over `(axis_x, axis_y)`, or terraced regime tiers when
/// all outputs are symbolic/set). Optional exact optimum and counterfactual flip overlays render
/// as luminous 3D beacons and flight arcs. Falls back gracefully to a 2D Canvas 3D projection if
/// WebGL2 is unavailable.
pub fn render_atlas_2d_3d_html(
    atlas: &Atlas2D,
    z_output: Option<&str>,
    opt: Option<&OptimizeReport2D>,
    flip: Option<&FlipReport2D>,
) -> String {
    let x_span = atlas.x_hi.checked_sub(atlas.x_lo).unwrap_or(Rational::ONE);
    let y_span = atlas.y_hi.checked_sub(atlas.y_lo).unwrap_or(Rational::ONE);

    let active_z = select_atlas_z_output(atlas, z_output);
    let z_label = active_z
        .clone()
        .unwrap_or_else(|| "regime tier".to_string());

    // Compute exact per-regime vertex Z values and global [z_min, z_max] for normalization.
    let mut regime_z_vals: Vec<Option<Vec<Rational>>> = Vec::with_capacity(atlas.regimes.len());
    let mut z_min: Option<Rational> = None;
    let mut z_max: Option<Rational> = None;

    for reg in &atlas.regimes {
        let mut zs_opt: Option<Vec<Rational>> = None;
        if let Some(ref zid) = active_z {
            if let Some(ro) = reg.outputs.get(zid) {
                if let Outcome::Determined(CellFormula2D::Num(aff)) = ro.formula {
                    let mut verts_z = Vec::with_capacity(reg.polygon.vertices.len());
                    let mut ok = true;
                    for &v in &reg.polygon.vertices {
                        if let Ok(zv) = aff.eval(v) {
                            z_min = Some(match z_min {
                                Some(cur) if cur <= zv => cur,
                                _ => zv,
                            });
                            z_max = Some(match z_max {
                                Some(cur) if cur >= zv => cur,
                                _ => zv,
                            });
                            verts_z.push(zv);
                        } else {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        zs_opt = Some(verts_z);
                    }
                }
            }
        } else {
            let tier = Rational::from_int((reg.index + 1) as i128);
            z_min = Some(match z_min {
                Some(cur) if cur <= tier => cur,
                _ => tier,
            });
            z_max = Some(match z_max {
                Some(cur) if cur >= tier => cur,
                _ => tier,
            });
            zs_opt = Some(vec![tier; reg.polygon.vertices.len()]);
        }
        regime_z_vals.push(zs_opt);
    }

    let z_lo = z_min.unwrap_or(Rational::ZERO);
    let z_hi = z_max.unwrap_or(Rational::ONE);
    let z_span = z_hi.checked_sub(z_lo).unwrap_or(Rational::ZERO);

    let mut cell_json_items: Vec<String> = Vec::with_capacity(atlas.regimes.len());
    let mut rows_html = String::new();

    for (r_idx, reg) in atlas.regimes.iter().enumerate() {
        let has_refusal = reg
            .outputs
            .values()
            .any(|o| !matches!(o.formula, Outcome::Determined(_)));
        let color = if has_refusal {
            "#64748b"
        } else {
            spectral_palette(reg.index)
        };

        let mut poly_pts_json = Vec::with_capacity(reg.polygon.vertices.len());
        let mut verts_text = Vec::with_capacity(reg.polygon.vertices.len());
        for (vi, v) in reg.polygon.vertices.iter().enumerate() {
            let nx = norm_signed(v.x, atlas.x_lo, x_span);
            let ny = norm_signed(v.y, atlas.y_lo, y_span);
            let nz = match &regime_z_vals[r_idx] {
                Some(zs) => norm_height(zs[vi], z_lo, z_span),
                None => "0.060000".to_string(),
            };
            poly_pts_json.push(format!("[{},{},{}]", nx, ny, nz));
            verts_text.push(format!("({}, {})", format_tick(v.x), format_tick(v.y)));
        }

        let wx_n = norm_signed(reg.witness.x, atlas.x_lo, x_span);
        let wy_n = norm_signed(reg.witness.y, atlas.y_lo, y_span);
        let wz_exact_opt = if let Some(ref zid) = active_z {
            reg.outputs.get(zid).and_then(|ro| match ro.at_witness {
                Outcome::Determined(ScalarValue::Num(r)) => Some(r),
                _ => None,
            })
        } else {
            Some(Rational::from_int((reg.index + 1) as i128))
        };
        let wz_n = match wz_exact_opt {
            Some(zv) => norm_height(zv, z_lo, z_span),
            None => "0.060000".to_string(),
        };

        let mut outs_summary = Vec::new();
        let mut outs_kv_json = Vec::new();
        for (oid, ro) in &reg.outputs {
            let formula_txt = match &ro.formula {
                Outcome::Determined(f) => f.to_formula_string(&atlas.axis_x, &atlas.axis_y),
                Outcome::Unresolved(u) => format!("unresolved({})", u),
                Outcome::OutsideScope(b) => format!("outsideScope({})", b),
            };
            let wit_txt = format_scalar_val(&ro.at_witness);
            outs_summary.push(format!("{} = {}", oid, formula_txt));
            outs_kv_json.push(format!(
                "{{\"id\":\"{}\",\"formula\":\"{}\",\"witness\":\"{}\"}}",
                json_escape(oid),
                json_escape(&formula_txt),
                json_escape(&wit_txt),
            ));
        }
        let branches: Vec<&str> = reg.active_branches.iter().map(String::as_str).collect();
        let cites: Vec<&str> = reg.citations.iter().map(String::as_str).collect();
        let area_pct = if atlas.total_area.is_zero() {
            "0%".to_string()
        } else {
            reg.area
                .checked_div(atlas.total_area)
                .map(crate::calibrate::format_pct)
                .unwrap_or_else(|_| "n/a".to_string())
        };
        let z_witness_txt = match (&active_z, wz_exact_opt) {
            (Some(_), Some(zv)) => format_human_rational(zv),
            (Some(_), None) => "non-numeric / refusal".to_string(),
            (None, _) => format!("tier #{}", reg.index + 1),
        };
        let is_opt = opt
            .and_then(|o| o.best.as_ref())
            .is_some_and(|b| b.regime_index == reg.index);

        cell_json_items.push(format!(
            "{{\"id\":\"R{idx}\",\"index\":{idx},\"color\":\"{color}\",\"role\":\"{role}\",\"pts\":[{pts}],\"witness\":[{wx},{wy},{wz}],\"witness_exact\":\"({wxe}, {wye})\",\"z_exact\":\"{ze}\",\"area\":\"{area}\",\"area_pct\":\"{apct}\",\"vertices\":\"{verts}\",\"outputs\":[{outs}],\"branches\":\"{br}\",\"citations\":\"{ci}\"}}",
            idx = reg.index,
            color = color,
            role = if is_opt {
                "optimal"
            } else if has_refusal {
                "refusal"
            } else {
                "regime"
            },
            pts = poly_pts_json.join(","),
            wx = wx_n,
            wy = wy_n,
            wz = wz_n,
            wxe = json_escape(&format_human_rational(reg.witness.x)),
            wye = json_escape(&format_human_rational(reg.witness.y)),
            ze = json_escape(&z_witness_txt),
            area = json_escape(&format_human_rational(reg.area)),
            apct = json_escape(&area_pct),
            verts = json_escape(&verts_text.join(" -> ")),
            outs = outs_kv_json.join(","),
            br = json_escape(&branches.join(", ")),
            ci = json_escape(&cites.join(", ")),
        ));

        let badge = if is_opt {
            " <span class=\"badge-gold\">OPTIMAL</span>"
        } else {
            ""
        };
        let _ = writeln!(
            rows_html,
            "<tr class=\"cell-row\" data-idx=\"{rpos}\"><td><span class=\"swatch\" style=\"background:{color}\"></span>R{idx}{badge}</td><td>{apct}</td><td><code>({wx}, {wy})</code></td><td><code>{ze}</code></td><td><code>{outs}</code></td></tr>",
            rpos = r_idx,
            idx = reg.index,
            color = color,
            badge = badge,
            apct = html_escape(&area_pct),
            wx = html_escape(&format_tick(reg.witness.x)),
            wy = html_escape(&format_tick(reg.witness.y)),
            ze = html_escape(&z_witness_txt),
            outs = html_escape(&outs_summary.join(" | ")),
        );
    }

    // Build optional beacons & flip flight arc payloads.
    let mut beacons_json = Vec::new();
    let mut banners_html = String::new();

    if let Some(o) = opt {
        if let Some(best) = &o.best {
            let bx = norm_signed(best.optimal_at.x, atlas.x_lo, x_span);
            let by = norm_signed(best.optimal_at.y, atlas.y_lo, y_span);
            let bz_val = if active_z.as_deref() == Some(o.objective.as_str()) {
                Some(best.objective_value)
            } else if let Some(ref zid) = active_z {
                best.outputs_at_optimum.get(zid).and_then(|v| match v {
                    Outcome::Determined(ScalarValue::Num(r)) => Some(*r),
                    _ => None,
                })
            } else {
                Some(Rational::from_int((best.regime_index + 1) as i128))
            };
            let bz = match bz_val {
                Some(zv) => norm_height(zv, z_lo, z_span),
                None => "0.500000".to_string(),
            };
            beacons_json.push(format!(
                "{{\"kind\":\"optimum\",\"label\":\"Optimum ({dir} {obj})\",\"color\":\"#f59e0b\",\"pos\":[{bx},{by},{bz}],\"detail\":\"({ax}={ox}, {ay}={oy}) -> {obj}={ov}\"}}",
                dir = json_escape(o.direction.as_str()),
                obj = json_escape(&o.objective),
                bx = bx,
                by = by,
                bz = bz,
                ax = json_escape(&atlas.axis_x),
                ox = json_escape(&format_human_rational(best.optimal_at.x)),
                ay = json_escape(&atlas.axis_y),
                oy = json_escape(&format_human_rational(best.optimal_at.y)),
                ov = json_escape(&format_human_rational(best.objective_value)),
            ));
            let _ = write!(
                banners_html,
                "<div class=\"banner banner-gold\"><strong>Exact 2D Optimum ({dir} {obj}):</strong> <code>{ax}={ox}</code>, <code>{ay}={oy}</code> &rarr; <code>{obj}={ov}</code> (Regime #R{ridx}{att})</div>",
                dir = html_escape(o.direction.as_str()),
                obj = html_escape(&o.objective),
                ax = html_escape(&atlas.axis_x),
                ox = html_escape(&format_human_rational(best.optimal_at.x)),
                ay = html_escape(&atlas.axis_y),
                oy = html_escape(&format_human_rational(best.optimal_at.y)),
                ov = html_escape(&format_human_rational(best.objective_value)),
                ridx = best.regime_index,
                att = if best.attained { "" } else { ", open boundary supremum" },
            );
        } else {
            let _ = write!(
                banners_html,
                "<div class=\"banner banner-red\"><strong>No feasible 2D optimum</strong> satisfies the requested constraints across this plane.</div>"
            );
        }
    }

    let mut flip_arc_json = "null".to_string();
    if let Some(f) = flip {
        let sx = norm_signed(f.start_at.x, atlas.x_lo, x_span);
        let sy = norm_signed(f.start_at.y, atlas.y_lo, y_span);
        let sz = active_z
            .as_ref()
            .and_then(|zid| match f.start_outputs.get(zid) {
                Some(Outcome::Determined(ScalarValue::Num(r))) => {
                    Some(norm_height(*r, z_lo, z_span))
                }
                _ => None,
            })
            .unwrap_or_else(|| "0.400000".to_string());
        beacons_json.push(format!(
            "{{\"kind\":\"start\",\"label\":\"Start\",\"color\":\"#22d3ee\",\"pos\":[{sx},{sy},{sz}],\"detail\":\"({ax}={x}, {ay}={y})\"}}",
            sx = sx,
            sy = sy,
            sz = sz,
            ax = json_escape(&atlas.axis_x),
            x = json_escape(&format_human_rational(f.start_at.x)),
            ay = json_escape(&atlas.axis_y),
            y = json_escape(&format_human_rational(f.start_at.y)),
        ));
        if let Some(best) = &f.best {
            let tx = norm_signed(best.target_at.x, atlas.x_lo, x_span);
            let ty = norm_signed(best.target_at.y, atlas.y_lo, y_span);
            let tz = active_z
                .as_ref()
                .and_then(|zid| match best.outputs_at_target.get(zid) {
                    Some(Outcome::Determined(ScalarValue::Num(r))) => {
                        Some(norm_height(*r, z_lo, z_span))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| "0.600000".to_string());
            beacons_json.push(format!(
                "{{\"kind\":\"flip_target\",\"label\":\"Flip Target\",\"color\":\"#fbbf24\",\"pos\":[{tx},{ty},{tz}],\"detail\":\"({ax}={x}, {ay}={y}) | L1={l1}\"}}",
                tx = tx,
                ty = ty,
                tz = tz,
                ax = json_escape(&atlas.axis_x),
                x = json_escape(&format_human_rational(best.target_at.x)),
                ay = json_escape(&atlas.axis_y),
                y = json_escape(&format_human_rational(best.target_at.y)),
                l1 = json_escape(&format_human_rational(best.weighted_l1_distance)),
            ));
            flip_arc_json = format!(
                "{{\"from\":[{sx},{sy},{sz}],\"to\":[{tx},{ty},{tz}]}}",
                sx = sx,
                sy = sy,
                sz = sz,
                tx = tx,
                ty = ty,
                tz = tz
            );
            let _ = write!(
                banners_html,
                "<div class=\"banner banner-cyan\"><strong>Exact 2D Flip Trajectory:</strong> <code>({sx}, {sy})</code> &rarr; <code>({tx}, {ty})</code> (delta <code>{dx}, {dy}</code>, weighted L1 = <code>{l1}</code>)</div>",
                sx = html_escape(&format_human_rational(f.start_at.x)),
                sy = html_escape(&format_human_rational(f.start_at.y)),
                tx = html_escape(&format_human_rational(best.target_at.x)),
                ty = html_escape(&format_human_rational(best.target_at.y)),
                dx = html_escape(&format_human_rational(best.delta_x)),
                dy = html_escape(&format_human_rational(best.delta_y)),
                l1 = html_escape(&format_human_rational(best.weighted_l1_distance)),
            );
        } else {
            let _ = write!(
                banners_html,
                "<div class=\"banner banner-red\"><strong>No feasible 2D flip</strong> reaches the requested target constraints across this plane.</div>"
            );
        }
    }

    let scene_json = format!(
        "{{\"mode\":\"atlas2d_3d\",\"axis_x\":\"{ax}\",\"axis_y\":\"{ay}\",\"axis_z\":\"{az}\",\"x_range\":[\"{xlo}\",\"{xhi}\"],\"y_range\":[\"{ylo}\",\"{yhi}\"],\"z_range\":[\"{zlo}\",\"{zhi}\"],\"cells\":[{cells}],\"beacons\":[{beacons}],\"flip_arc\":{arc},\"margin_box\":null}}",
        ax = json_escape(&atlas.axis_x),
        ay = json_escape(&atlas.axis_y),
        az = json_escape(&z_label),
        xlo = json_escape(&format_tick(atlas.x_lo)),
        xhi = json_escape(&format_tick(atlas.x_hi)),
        ylo = json_escape(&format_tick(atlas.y_lo)),
        yhi = json_escape(&format_tick(atlas.y_hi)),
        zlo = json_escape(&format_tick(z_lo)),
        zhi = json_escape(&format_tick(z_hi)),
        cells = cell_json_items.join(","),
        beacons = beacons_json.join(","),
        arc = flip_arc_json,
    );

    let default_idx = opt
        .and_then(|o| o.best.as_ref())
        .map(|b| b.regime_index)
        .unwrap_or(0);

    let subtitle = format!(
        "<code>{}</code> in [{}, {}] &times; <code>{}</code> in [{}, {}] &middot; height <code>{}</code> &middot; {} exact convex 3D polytopes &middot; zero CDN, zero floating-point engine",
        html_escape(&atlas.axis_x),
        html_escape(&format_tick(atlas.x_lo)),
        html_escape(&format_tick(atlas.x_hi)),
        html_escape(&atlas.axis_y),
        html_escape(&format_tick(atlas.y_lo)),
        html_escape(&format_tick(atlas.y_hi)),
        html_escape(&z_label),
        atlas.regimes.len(),
    );

    let legend_html = r#"
      <span><i class="swatch" style="background:#22d3ee"></i>Exact regime prism</span>
      <span><i class="swatch" style="background:#a78bfa"></i>Sloped/terraced plane</span>
      <span><i class="swatch" style="background:#f59e0b"></i>Optimum / flip target beacon</span>
      <span><i class="swatch" style="background:#64748b"></i>Unresolved / outside scope</span>
    "#;

    let table_head = format!(
        "<tr><th>Regime</th><th>Area %</th><th>Witness ({}, {})</th><th>Z ({})</th><th>Closed-Form Outputs</th></tr>",
        html_escape(&atlas.axis_x),
        html_escape(&atlas.axis_y),
        html_escape(&z_label),
    );

    render_webgl2_page(
        &format!(
            "Graphula 3D Atlas — {} ({} x {})",
            html_escape(&atlas.graph_id),
            html_escape(&atlas.axis_x),
            html_escape(&atlas.axis_y)
        ),
        &format!("Graphula 3D Regime Atlas: {}", html_escape(&atlas.graph_id)),
        &subtitle,
        &banners_html,
        legend_html,
        &table_head,
        &rows_html,
        &scene_json,
        default_idx,
    )
}

/// Renders a zero-CDN interactive WebGL2 3D HTML page for exact 2D joint parameter tuning
/// (`tune2d_3d`).
///
/// Each exact convex tuning cell is extruded by the active objective metric (higher = better; for
/// `cost`, lower weighted cost extrudes higher). Highlights the optimal plateau, max-margin
/// witness beacon with box-margin footprint, and Pareto frontier cells. When `!report.cells_listed`,
/// gracefully notes the listing cap and still renders the best cell and Pareto frontier polygons.
pub fn render_tune_2d_3d_html(report: &TuneReport2D) -> String {
    let x_span = report
        .x_hi
        .checked_sub(report.x_lo)
        .unwrap_or(Rational::ONE);
    let y_span = report
        .y_hi
        .checked_sub(report.y_lo)
        .unwrap_or(Rational::ONE);

    let mut cell_feasible_map: BTreeMap<usize, bool> = BTreeMap::new();
    for reg in &report.regions {
        for &ci in &reg.cells {
            cell_feasible_map.insert(ci, reg.feasible);
        }
    }
    let effective_feasible = |cell: &TuneCell2D| -> bool {
        cell_feasible_map
            .get(&cell.index)
            .copied()
            .unwrap_or(cell.feasible)
    };

    // Choose rendered cells: all listed cells when available, otherwise best + Pareto frontier so
    // the 3D scene remains informative even when cells_count > MAX_LISTED_TUNE_CELLS_2D.
    let mut rendered_cells: Vec<&TuneCell2D> = Vec::new();
    if report.cells_listed {
        rendered_cells.extend(report.cells.iter());
    } else {
        let mut seen = BTreeSet::new();
        if let Some(ref b) = report.best {
            if seen.insert(b.index) {
                rendered_cells.push(b);
            }
        }
        for pc in &report.pareto_frontier {
            if seen.insert(pc.index) {
                rendered_cells.push(pc);
            }
        }
    }

    let pareto_indices: BTreeSet<usize> = report.pareto_frontier.iter().map(|c| c.index).collect();
    let best_idx = report.best.as_ref().map(|b| b.index);
    let best_region_cells: BTreeSet<usize> = report
        .best_region
        .as_ref()
        .map(|r| r.cells.iter().copied().collect())
        .unwrap_or_default();

    // Cost range for inverting weighted_cost so lower cost = taller 3D prism.
    let mut max_cost = Rational::ZERO;
    for c in &rendered_cells {
        if c.weighted_cost > max_cost {
            max_cost = c.weighted_cost;
        }
    }
    let height_for_cell = |cell: &TuneCell2D, is_feasible: bool| -> String {
        if !is_feasible {
            return "0.080000".to_string();
        }
        match report.objective {
            TuneObjective::Cost => {
                if max_cost.is_zero() {
                    "0.920000".to_string()
                } else {
                    let inverted = max_cost
                        .checked_sub(cell.weighted_cost)
                        .unwrap_or(Rational::ZERO);
                    norm_height(inverted, Rational::ZERO, max_cost)
                }
            }
            obj => match tune_metric_value(cell, obj) {
                Some(v) => norm_height(v, Rational::ZERO, Rational::ONE),
                None => "0.100000".to_string(),
            },
        }
    };

    let mut cell_json_items = Vec::with_capacity(rendered_cells.len());
    let mut default_render_pos = 0usize;

    for (render_pos, cell) in rendered_cells.iter().enumerate() {
        let is_feasible = effective_feasible(cell);
        let is_best = best_idx == Some(cell.index);
        if is_best {
            default_render_pos = render_pos;
        }
        let in_best_region = !is_best && best_region_cells.contains(&cell.index);
        let is_co_optimal = !is_best
            && is_feasible
            && report.best.as_ref().is_some_and(|b| {
                compare_objective_2d(cell, b, report.objective) == Ordering::Equal
            });
        let is_pareto = pareto_indices.contains(&cell.index);
        let color = tune_cell_color(cell, is_feasible, report.objective);
        let h_str = height_for_cell(cell, is_feasible);

        let role = if is_best {
            "optimal"
        } else if in_best_region || is_co_optimal {
            "plateau"
        } else if is_pareto && is_feasible {
            "pareto"
        } else if !is_feasible {
            "infeasible"
        } else {
            "feasible"
        };

        let mut poly_pts_json = Vec::with_capacity(cell.polygon.vertices.len());
        let mut verts_text = Vec::with_capacity(cell.polygon.vertices.len());
        for v in &cell.polygon.vertices {
            let nx = norm_signed(v.x, report.x_lo, x_span);
            let ny = norm_signed(v.y, report.y_lo, y_span);
            poly_pts_json.push(format!("[{},{},{}]", nx, ny, h_str));
            verts_text.push(format!("({}, {})", format_tick(v.x), format_tick(v.y)));
        }

        let wx_n = norm_signed(cell.witness.x, report.x_lo, x_span);
        let wy_n = norm_signed(cell.witness.y, report.y_lo, y_span);
        let z_txt = match report.objective {
            TuneObjective::Cost => format!("cost {}", format_human_rational(cell.weighted_cost)),
            obj => format!(
                "{} {}",
                obj.as_str(),
                format_opt_pct(tune_metric_value(cell, obj))
            ),
        };
        let cell_area_human = match cell.area.to_rational() {
            Some(r) => format_human_rational(r),
            None => cell.area.to_exact_string(),
        };
        let metrics_list = format!(
            "[{{\"id\":\"F1\",\"formula\":\"{}\",\"witness\":\"TP={} FP={} TN={} FN={}\"}},{{\"id\":\"Precision / Recall\",\"formula\":\"{} / {}\",\"witness\":\"FPR {} | Acc {}\"}},{{\"id\":\"Weighted Cost\",\"formula\":\"{}\",\"witness\":\"unresolved={} outside={}\"}}]",
            json_escape(&format_opt_pct(cell.f1)),
            cell.tp,
            cell.fp,
            cell.tn,
            cell.fn_count,
            json_escape(&format_opt_pct(cell.precision)),
            json_escape(&format_opt_pct(cell.recall)),
            json_escape(&format_opt_pct(cell.fpr)),
            json_escape(&format_opt_pct(cell.accuracy)),
            json_escape(&format_human_rational(cell.weighted_cost)),
            cell.unresolved,
            cell.outside_scope,
        );

        cell_json_items.push(format!(
            "{{\"id\":\"C{idx}\",\"index\":{rpos},\"cell_id\":{idx},\"color\":\"{color}\",\"role\":\"{role}\",\"pts\":[{pts}],\"witness\":[{wx},{wy},{wz}],\"witness_exact\":\"({wxe}, {wye})\",\"z_exact\":\"{ze}\",\"area\":\"{area}\",\"area_pct\":\"{apct}\",\"vertices\":\"{verts}\",\"outputs\":{outs},\"branches\":\"{status}\",\"citations\":\"\"}}",
            idx = cell.index,
            rpos = render_pos,
            color = color,
            role = role,
            pts = poly_pts_json.join(","),
            wx = wx_n,
            wy = wy_n,
            wz = h_str,
            wxe = json_escape(&format_human_rational(cell.witness.x)),
            wye = json_escape(&format_human_rational(cell.witness.y)),
            ze = json_escape(&z_txt),
            area = json_escape(&cell_area_human),
            apct = json_escape(&format_pct_wide(&cell.area_fraction)),
            verts = json_escape(&verts_text.join(" -> ")),
            outs = metrics_list,
            status = json_escape(role),
        ));
    }

    // Build sorted rows table (best-first).
    let mut sorted_with_pos: Vec<(usize, &TuneCell2D)> =
        rendered_cells.iter().copied().enumerate().collect();
    sorted_with_pos.sort_by(|(_, a), (_, b)| {
        let rank = |c: &TuneCell2D| {
            if best_idx == Some(c.index) {
                0
            } else if best_region_cells.contains(&c.index) {
                1
            } else {
                2
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| effective_feasible(b).cmp(&effective_feasible(a)))
            .then_with(|| compare_tune_2d_candidates(a, b, report.objective))
    });

    let mut rows_html = String::new();
    for (render_pos, cell) in sorted_with_pos {
        let is_feasible = effective_feasible(cell);
        let color = tune_cell_color(cell, is_feasible, report.objective);
        let is_best = best_idx == Some(cell.index);
        let is_pareto = pareto_indices.contains(&cell.index);
        let badge = if is_best {
            " <span class=\"badge-gold\">OPTIMAL</span>"
        } else if best_region_cells.contains(&cell.index) {
            " <span class=\"badge-cyan\">PLATEAU</span>"
        } else if is_pareto && is_feasible {
            " <span class=\"badge-violet\">PARETO</span>"
        } else if !is_feasible {
            " <span class=\"badge-red\">INFEASIBLE</span>"
        } else {
            ""
        };
        let _ = writeln!(
            rows_html,
            "<tr class=\"cell-row\" data-idx=\"{rpos}\"><td><span class=\"swatch\" style=\"background:{color}\"></span>C{idx}{badge}</td><td>{apct}</td><td><code>({wx}, {wy})</code></td><td>TP={tp} FP={fp} TN={tn} FN={fn_c}</td><td>P={prec} &middot; R={rec} &middot; FPR={fpr} &middot; F1={f1}</td></tr>",
            rpos = render_pos,
            color = color,
            idx = cell.index,
            badge = badge,
            apct = html_escape(&format_pct_wide(&cell.area_fraction)),
            wx = html_escape(&format_tick(cell.witness.x)),
            wy = html_escape(&format_tick(cell.witness.y)),
            tp = cell.tp,
            fp = cell.fp,
            tn = cell.tn,
            fn_c = cell.fn_count,
            prec = html_escape(&format_opt_pct(cell.precision)),
            rec = html_escape(&format_opt_pct(cell.recall)),
            fpr = html_escape(&format_opt_pct(cell.fpr)),
            f1 = html_escape(&format_opt_pct(cell.f1)),
        );
    }

    // Optimal witness beacon + exact max-margin safety box footprint + Pareto beacons.
    let mut beacons_json = Vec::new();
    let mut margin_box_json = "null".to_string();
    let mut banners_html = String::new();

    if !report.cells_listed {
        let _ = write!(
            banners_html,
            "<div class=\"banner banner-cyan\"><strong>Large arrangement ({n} cells &gt; {cap} listing limit):</strong> rendering exact best polygon and {np} Pareto frontier polygons in 3D; full region totals and exact max-margin witness remain exact.</div>",
            n = report.cells_count,
            cap = MAX_LISTED_TUNE_CELLS_2D,
            np = report.pareto_frontier.len(),
        );
    }

    if let Some(best) = &report.best {
        let best_h = height_for_cell(best, true);
        if let Some(reg) = &report.best_region {
            let mwx = norm_signed(reg.witness.x, report.x_lo, x_span);
            let mwy = norm_signed(reg.witness.y, report.y_lo, y_span);
            beacons_json.push(format!(
                "{{\"kind\":\"optimum\",\"label\":\"Max-Margin Witness\",\"color\":\"#f59e0b\",\"pos\":[{x},{y},{z}],\"detail\":\"({ax}={wx}, {ay}={wy}) | margin {m}\"}}",
                x = mwx,
                y = mwy,
                z = best_h,
                ax = json_escape(&report.axis_x),
                wx = json_escape(&format_human_rational(reg.witness.x)),
                ay = json_escape(&report.axis_y),
                wy = json_escape(&format_human_rational(reg.witness.y)),
                m = json_escape(&format_pct_wide(&reg.margin)),
            ));
            if let Some(m_rat) = reg.margin.to_rational() {
                if m_rat.is_positive() {
                    if let (Ok(dx), Ok(dy)) = (m_rat.checked_mul(x_span), m_rat.checked_mul(y_span))
                    {
                        if let (Ok(x0), Ok(x1), Ok(y0), Ok(y1)) = (
                            reg.witness.x.checked_sub(dx),
                            reg.witness.x.checked_add(dx),
                            reg.witness.y.checked_sub(dy),
                            reg.witness.y.checked_add(dy),
                        ) {
                            margin_box_json = format!(
                                "{{\"x0\":{},\"x1\":{},\"y0\":{},\"y1\":{},\"z\":{}}}",
                                norm_signed(x0, report.x_lo, x_span),
                                norm_signed(x1, report.x_lo, x_span),
                                norm_signed(y0, report.y_lo, y_span),
                                norm_signed(y1, report.y_lo, y_span),
                                best_h,
                            );
                        }
                    }
                }
            }
            let _ = write!(
                banners_html,
                "<div class=\"banner banner-gold\"><strong>Exact 2D Optimal Region ({obj}):</strong> Region <code>#R{ridx}</code> ({pieces} polygon{pl}, plateau <code>{opct}</code>) &middot; max-margin witness <code>({ax}={wx}, {ay}={wy})</code> (box margin <code>{m}</code>) &middot; TP={tp} FP={fp} TN={tn} FN={fn_c} &middot; F1={f1}, FPR={fpr}</div>",
                obj = html_escape(report.objective.as_str()),
                ridx = reg.index,
                pieces = reg.pieces,
                pl = if reg.pieces == 1 { "" } else { "s" },
                opct = html_escape(&format_pct_wide(&report.optimal_area_fraction)),
                ax = html_escape(&report.axis_x),
                wx = html_escape(&format_human_rational(reg.witness.x)),
                ay = html_escape(&report.axis_y),
                wy = html_escape(&format_human_rational(reg.witness.y)),
                m = html_escape(&format_pct_wide(&reg.margin)),
                tp = best.tp,
                fp = best.fp,
                tn = best.tn,
                fn_c = best.fn_count,
                f1 = html_escape(&format_opt_pct(best.f1)),
                fpr = html_escape(&format_opt_pct(best.fpr)),
            );
        } else {
            let bx = norm_signed(best.witness.x, report.x_lo, x_span);
            let by = norm_signed(best.witness.y, report.y_lo, y_span);
            beacons_json.push(format!(
                "{{\"kind\":\"optimum\",\"label\":\"Optimal Witness\",\"color\":\"#f59e0b\",\"pos\":[{x},{y},{z}],\"detail\":\"({ax}={wx}, {ay}={wy})\"}}",
                x = bx,
                y = by,
                z = best_h,
                ax = json_escape(&report.axis_x),
                wx = json_escape(&format_human_rational(best.witness.x)),
                ay = json_escape(&report.axis_y),
                wy = json_escape(&format_human_rational(best.witness.y)),
            ));
        }
    } else {
        let _ = write!(
            banners_html,
            "<div class=\"banner banner-red\"><strong>No feasible 2D polygon</strong> satisfies the requested constraints across this parameter plane.</div>"
        );
    }

    for pc in &report.pareto_frontier {
        if best_idx == Some(pc.index) {
            continue;
        }
        let px = norm_signed(pc.witness.x, report.x_lo, x_span);
        let py = norm_signed(pc.witness.y, report.y_lo, y_span);
        let pz = height_for_cell(pc, effective_feasible(pc));
        beacons_json.push(format!(
            "{{\"kind\":\"pareto\",\"label\":\"Pareto C{idx}\",\"color\":\"#a78bfa\",\"pos\":[{x},{y},{z}],\"detail\":\"F1={f1} | FPR={fpr}\"}}",
            idx = pc.index,
            x = px,
            y = py,
            z = pz,
            f1 = json_escape(&format_opt_pct(pc.f1)),
            fpr = json_escape(&format_opt_pct(pc.fpr)),
        ));
    }

    let z_label = match report.objective {
        TuneObjective::Cost => "inverse cost".to_string(),
        obj => obj.as_str().to_string(),
    };
    let (z_lo_txt, z_hi_txt) = match report.objective {
        TuneObjective::Cost => (format_tick(max_cost), "0".to_string()),
        _ => ("0%".to_string(), "100%".to_string()),
    };

    let scene_json = format!(
        "{{\"mode\":\"tune2d_3d\",\"axis_x\":\"{ax}\",\"axis_y\":\"{ay}\",\"axis_z\":\"{az}\",\"x_range\":[\"{xlo}\",\"{xhi}\"],\"y_range\":[\"{ylo}\",\"{yhi}\"],\"z_range\":[\"{zlo}\",\"{zhi}\"],\"cells\":[{cells}],\"beacons\":[{beacons}],\"flip_arc\":null,\"margin_box\":{mbox}}}",
        ax = json_escape(&report.axis_x),
        ay = json_escape(&report.axis_y),
        az = json_escape(&z_label),
        xlo = json_escape(&format_tick(report.x_lo)),
        xhi = json_escape(&format_tick(report.x_hi)),
        ylo = json_escape(&format_tick(report.y_lo)),
        yhi = json_escape(&format_tick(report.y_hi)),
        zlo = json_escape(&z_lo_txt),
        zhi = json_escape(&z_hi_txt),
        cells = cell_json_items.join(","),
        beacons = beacons_json.join(","),
        mbox = margin_box_json,
    );

    let subtitle = format!(
        "<code>{}</code> in [{}, {}] &times; <code>{}</code> in [{}, {}] &middot; target <code>{} == \"{}\"</code> &middot; {} labeled records &middot; {} separating lines &rarr; {} cells in {} region{} &middot; zero CDN, zero floats",
        html_escape(&report.axis_x),
        html_escape(&format_tick(report.x_lo)),
        html_escape(&format_tick(report.x_hi)),
        html_escape(&report.axis_y),
        html_escape(&format_tick(report.y_lo)),
        html_escape(&format_tick(report.y_hi)),
        html_escape(&report.output),
        html_escape(&report.positive_label),
        report.evaluated_records,
        report.separating_lines_count,
        report.cells_count,
        report.regions_count,
        if report.regions_count == 1 { "" } else { "s" },
    );

    let legend_html = r#"
      <span><i class="swatch" style="background:#10b981"></i>Metric &ge; 95%</span>
      <span><i class="swatch" style="background:#22d3ee"></i>85–95%</span>
      <span><i class="swatch" style="background:#a78bfa"></i>70–85% / Pareto</span>
      <span><i class="swatch" style="background:#f59e0b"></i>50–70% / Max-margin beacon</span>
      <span><i class="swatch" style="background:#7f1d1d"></i>Infeasible</span>
    "#;

    let table_head = format!(
        "<tr><th>Polygon</th><th>Area %</th><th>Witness ({}, {})</th><th>Confusion</th><th>Exact Metrics</th></tr>",
        html_escape(&report.axis_x),
        html_escape(&report.axis_y),
    );

    render_webgl2_page(
        &format!(
            "Graphula 3D Tuning Relief — {} ({} x {})",
            html_escape(&report.graph_id),
            html_escape(&report.axis_x),
            html_escape(&report.axis_y)
        ),
        &format!(
            "Graphula 3D Joint Tuning Relief: {}",
            html_escape(&report.graph_id)
        ),
        &subtitle,
        &banners_html,
        legend_html,
        &table_head,
        &rows_html,
        &scene_json,
        default_render_pos,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_webgl2_page(
    page_title: &str,
    heading: &str,
    subtitle_html: &str,
    banners_html: &str,
    legend_html: &str,
    table_head_html: &str,
    rows_html: &str,
    scene_json: &str,
    default_idx: usize,
) -> String {
    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>{page_title}</title>
<style>
  :root {{
    --bg: #060911;
    --panel: rgba(11, 18, 32, 0.88);
    --panel-solid: #0b1220;
    --border: rgba(56, 189, 248, 0.22);
    --border-soft: #1e293b;
    --fg: #f1f5f9;
    --muted: #94a3b8;
    --cyan: #22d3ee;
    --violet: #a78bfa;
    --amber: #f59e0b;
    --emerald: #10b981;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    padding: 20px 24px 32px;
    font-family: ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    background: radial-gradient(ellipse at 50% 0%, #0f1b33 0%, var(--bg) 62%);
    color: var(--fg);
    min-height: 100vh;
  }}
  header {{ display: flex; flex-wrap: wrap; justify-content: space-between; align-items: baseline; gap: 10px; margin-bottom: 10px; }}
  h1 {{ margin: 0; font-size: 1.3rem; letter-spacing: -0.01em; }}
  .renderer-pill {{
    font-size: 11px;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    padding: 3px 9px;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--cyan);
    background: rgba(34, 211, 238, 0.08);
  }}
  .meta {{ color: var(--muted); font-size: 0.86rem; margin: 0 0 12px; line-height: 1.45; }}
  .banner {{ border-radius: 8px; padding: 10px 14px; margin-bottom: 10px; font-size: 0.86rem; line-height: 1.45; border: 1px solid; }}
  .banner-gold {{ background: rgba(245, 158, 11, 0.10); border-color: rgba(245, 158, 11, 0.45); color: #fde68a; }}
  .banner-cyan {{ background: rgba(34, 211, 238, 0.09); border-color: rgba(34, 211, 238, 0.4); color: #cffafe; }}
  .banner-red {{ background: rgba(127, 29, 29, 0.42); border-color: #991b1b; color: #fecaca; }}
  .stage-grid {{ display: grid; grid-template-columns: minmax(0, 1fr) 340px; gap: 14px; margin-bottom: 14px; }}
  @media (max-width: 980px) {{ .stage-grid {{ grid-template-columns: 1fr; }} }}
  .stage-card, .inspector-card, .table-card {{
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 12px;
    backdrop-filter: blur(10px);
  }}
  .stage-card {{ padding: 12px; display: flex; flex-direction: column; gap: 10px; }}
  .toolbar {{ display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px; }}
  .legend {{ display: flex; flex-wrap: wrap; gap: 12px; font-size: 0.78rem; color: #cbd5e1; align-items: center; }}
  .controls {{ display: flex; flex-wrap: wrap; gap: 6px; }}
  button {{
    background: rgba(15, 23, 42, 0.9);
    color: #e2e8f0;
    border: 1px solid #334155;
    border-radius: 6px;
    padding: 5px 10px;
    font-size: 12px;
    cursor: pointer;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }}
  button:hover {{ border-color: var(--cyan); color: var(--cyan); }}
  button.active {{ background: rgba(34, 211, 238, 0.16); border-color: var(--cyan); color: var(--cyan); }}
  .canvas-wrap {{
    position: relative;
    width: 100%;
    height: 520px;
    border-radius: 9px;
    overflow: hidden;
    background: radial-gradient(circle at 50% 42%, #0e192f 0%, #050810 75%);
    border: 1px solid #1e293b;
  }}
  canvas {{ width: 100%; height: 100%; display: block; cursor: grab; touch-action: none; }}
  canvas:active {{ cursor: grabbing; }}
  .hud-hint {{
    position: absolute;
    left: 12px;
    bottom: 10px;
    font-size: 11px;
    color: #94a3b8;
    background: rgba(6, 9, 17, 0.72);
    padding: 4px 9px;
    border-radius: 6px;
    border: 1px solid rgba(148, 163, 184, 0.18);
    pointer-events: none;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }}
  .axis-hud {{
    position: absolute;
    right: 12px;
    bottom: 10px;
    font-size: 11px;
    color: #cbd5e1;
    background: rgba(6, 9, 17, 0.72);
    padding: 4px 9px;
    border-radius: 6px;
    border: 1px solid rgba(56, 189, 248, 0.22);
    pointer-events: none;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }}
  .inspector-card {{ padding: 16px; display: flex; flex-direction: column; gap: 12px; font-size: 0.85rem; line-height: 1.5; }}
  .insp-title {{ font-size: 0.72rem; letter-spacing: 0.1em; text-transform: uppercase; color: var(--cyan); font-weight: 700; }}
  .insp-big {{ font-size: 1.25rem; font-weight: 700; color: #f8fafc; display: flex; align-items: center; gap: 8px; }}
  .insp-block {{ padding-top: 10px; border-top: 1px solid var(--border-soft); }}
  .insp-kv {{ display: flex; justify-content: space-between; gap: 8px; font-size: 0.82rem; margin: 3px 0; }}
  .insp-kv span:first-child {{ color: var(--muted); }}
  .out-row {{ background: rgba(15, 23, 42, 0.72); border: 1px solid #1e293b; border-radius: 7px; padding: 7px 9px; margin-top: 6px; }}
  .swatch {{ display: inline-block; width: 10px; height: 10px; border-radius: 2px; margin-right: 6px; vertical-align: -1px; }}
  .badge-gold, .badge-cyan, .badge-violet, .badge-red {{
    display: inline-block; font-size: 10px; padding: 1px 6px; border-radius: 4px; font-weight: 700; margin-left: 4px;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }}
  .badge-gold {{ background: rgba(245, 158, 11, 0.18); color: #fcd34d; border: 1px solid rgba(245, 158, 11, 0.45); }}
  .badge-cyan {{ background: rgba(34, 211, 238, 0.16); color: #67e8f9; border: 1px solid rgba(34, 211, 238, 0.4); }}
  .badge-violet {{ background: rgba(167, 139, 250, 0.18); color: #ddd6fe; border: 1px solid rgba(167, 139, 250, 0.45); }}
  .badge-red {{ background: rgba(239, 68, 68, 0.18); color: #fca5a5; border: 1px solid rgba(239, 68, 68, 0.4); }}
  .table-card {{ padding: 14px; overflow-x: auto; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 0.83rem; }}
  th, td {{ text-align: left; padding: 7px 9px; border-bottom: 1px solid var(--border-soft); vertical-align: top; }}
  th {{ color: var(--muted); font-weight: 600; }}
  tr.cell-row {{ cursor: pointer; }}
  tr.cell-row:hover, tr.cell-row.active {{ background: rgba(34, 211, 238, 0.10); }}
  code {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; color: var(--cyan); font-size: 0.82rem; }}
</style>
</head>
<body>
  <header>
    <h1>{heading}</h1>
    <span class="renderer-pill" id="renderer-pill">Initializing WebGL2...</span>
  </header>
  <div class="meta">{subtitle_html}</div>
  {banners_html}
  <div class="stage-grid">
    <div class="stage-card">
      <div class="toolbar">
        <div class="legend">{legend_html}</div>
        <div class="controls">
          <button type="button" id="btn-orbit" class="active">3D Orbit</button>
          <button type="button" id="btn-top">Top Plan</button>
          <button type="button" id="btn-side">Cliff Side</button>
          <button type="button" id="btn-wire" class="active">Wireframe</button>
          <button type="button" id="btn-reset">Reset</button>
        </div>
      </div>
      <div class="canvas-wrap">
        <canvas id="gl-canvas" aria-label="Interactive 3D Exact Polytope Canvas"></canvas>
        <div class="hud-hint">Drag orbit &middot; Shift+drag pan &middot; Scroll zoom &middot; Click prism to inspect</div>
        <div class="axis-hud" id="axis-hud"></div>
      </div>
    </div>
    <aside class="inspector-card" id="inspector">
      <div class="insp-title">Exact Polytope Inspector</div>
      <div>Click or hover any 3D prism or table row to inspect exact i128 rational coordinates, formulas, and vertices.</div>
    </aside>
  </div>
  <div class="table-card">
    <table>
      <thead>{table_head_html}</thead>
      <tbody>{rows_html}</tbody>
    </table>
  </div>
<script>
{js_esc}
const SCENE = {scene_json};

(function() {{
  let canvas = document.getElementById('gl-canvas');
  const pill = document.getElementById('renderer-pill');
  const axisHud = document.getElementById('axis-hud');
  axisHud.textContent = 'X: ' + SCENE.axis_x + ' [' + SCENE.x_range[0] + '..' + SCENE.x_range[1] + '] | Y: ' + SCENE.axis_y + ' [' + SCENE.y_range[0] + '..' + SCENE.y_range[1] + '] | Z: ' + SCENE.axis_z;

  let selectedIdx = SCENE.cells.length > 0 ? Math.min({default_idx}, SCENE.cells.length - 1) : -1;
  let hoveredIdx = -1;
  let showWire = true;
  let cam = {{ yaw: -0.68, pitch: 0.62, dist: 3.35, panX: 0, panY: -0.18 }};

  function hexToRgba(hex, a) {{
    const v = parseInt(hex.replace('#', ''), 16);
    return [((v >> 16) & 255) / 255, ((v >> 8) & 255) / 255, (v & 255) / 255, a];
  }}

  // Map normalized (x in [-1,1], y in [-1,1], z in [0,1]) to right-handed WebGL (X, Y-up, Z-depth).
  function toWorld(p) {{ return [p[0], p[2], -p[1]]; }}

  // Minimal 4x4 column-major matrix math (zero dependencies).
  function matMul(a, b) {{
    const out = new Float32Array(16);
    for (let c = 0; c < 4; c++) {{
      for (let r = 0; r < 4; r++) {{
        out[c * 4 + r] =
          a[r] * b[c * 4] +
          a[4 + r] * b[c * 4 + 1] +
          a[8 + r] * b[c * 4 + 2] +
          a[12 + r] * b[c * 4 + 3];
      }}
    }}
    return out;
  }}
  function perspective(fovRad, aspect, near, far) {{
    const f = 1 / Math.tan(fovRad / 2);
    const nf = 1 / (near - far);
    return new Float32Array([
      f / aspect, 0, 0, 0,
      0, f, 0, 0,
      0, 0, (far + near) * nf, -1,
      0, 0, 2 * far * near * nf, 0
    ]);
  }}
  function lookAt(eye, target, up) {{
    let zx = eye[0] - target[0], zy = eye[1] - target[1], zz = eye[2] - target[2];
    let zl = Math.hypot(zx, zy, zz) || 1;
    zx /= zl; zy /= zl; zz /= zl;
    let xx = up[1] * zz - up[2] * zy;
    let xy = up[2] * zx - up[0] * zz;
    let xz = up[0] * zy - up[1] * zx;
    let xl = Math.hypot(xx, xy, xz) || 1;
    xx /= xl; xy /= xl; xz /= xl;
    let yx = zy * xz - zz * xy;
    let yy = zz * xx - zx * xz;
    let yz = zx * xy - zy * xx;
    return new Float32Array([
      xx, yx, zx, 0,
      xy, yy, zy, 0,
      xz, yz, zz, 0,
      -(xx * eye[0] + xy * eye[1] + xz * eye[2]),
      -(yx * eye[0] + yy * eye[1] + yz * eye[2]),
      -(zx * eye[0] + zy * eye[1] + zz * eye[2]),
      1
    ]);
  }}
  function currentMVP(width, height) {{
    const cp = Math.cos(cam.pitch), sp = Math.sin(cam.pitch);
    const cy = Math.cos(cam.yaw), sy = Math.sin(cam.yaw);
    const tx = cam.panX, ty = 0.25 + cam.panY, tz = 0;
    const eye = [tx + cam.dist * cp * sy, ty + cam.dist * sp, tz + cam.dist * cp * cy];
    const proj = perspective(Math.PI / 4, Math.max(width, 1) / Math.max(height, 1), 0.1, 40);
    const view = lookAt(eye, [tx, ty, tz], [0, 1, 0]);
    return {{ mvp: matMul(proj, view), eye }};
  }}
  function projectPt(mvp, w, h, p3) {{
    const x = mvp[0]*p3[0] + mvp[4]*p3[1] + mvp[8]*p3[2] + mvp[12];
    const y = mvp[1]*p3[0] + mvp[5]*p3[1] + mvp[9]*p3[2] + mvp[13];
    const z = mvp[2]*p3[0] + mvp[6]*p3[1] + mvp[10]*p3[2] + mvp[14];
    const pw = mvp[3]*p3[0] + mvp[7]*p3[1] + mvp[11]*p3[2] + mvp[15];
    if (pw <= 0.0001) return null;
    return [((x / pw) * 0.5 + 0.5) * w, (1 - ((y / pw) * 0.5 + 0.5)) * h, z / pw];
  }}

  function pointInPoly2D(px, py, poly) {{
    let inside = false;
    for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {{
      const xi = poly[i][0], yi = poly[i][1];
      const xj = poly[j][0], yj = poly[j][1];
      const hit = ((yi > py) !== (yj > py)) && (px < ((xj - xi) * (py - yi)) / ((yj - yi) || 1e-9) + xi);
      if (hit) inside = !inside;
    }}
    return inside;
  }}

  function pickCellAt(clientX, clientY) {{
    const rect = canvas.getBoundingClientRect();
    const mx = clientX - rect.left;
    const my = clientY - rect.top;
    const {{ mvp }} = currentMVP(rect.width, rect.height);
    let best = -1;
    let bestZ = Infinity;
    for (let i = 0; i < SCENE.cells.length; i++) {{
      const c = SCENE.cells[i];
      const proj = [];
      let avgZ = 0;
      let ok = true;
      for (const p of c.pts) {{
        const sp = projectPt(mvp, rect.width, rect.height, toWorld(p));
        if (!sp) {{ ok = false; break; }}
        proj.push(sp);
        avgZ += sp[2];
      }}
      if (!ok || proj.length < 3) continue;
      avgZ /= proj.length;
      if (avgZ < bestZ && pointInPoly2D(mx, my, proj)) {{
        bestZ = avgZ;
        best = i;
      }}
    }}
    return best;
  }}

  function updateInspector(idx) {{
    const el = document.getElementById('inspector');
    document.querySelectorAll('.cell-row').forEach(r => r.classList.toggle('active', Number(r.dataset.idx) === idx));
    const c = SCENE.cells[idx];
    if (!c) {{
      el.innerHTML = '<div class="insp-title">Exact Polytope Inspector</div><div>No cells listed in scene.</div>';
      return;
    }}
    let outsHtml = '';
    for (const o of c.outputs) {{
      outsHtml += '<div class="out-row"><div><code>' + esc(o.id) + '</code> &rarr; <code>' + esc(o.formula) + '</code></div>' +
        '<div style="color:#94a3b8;font-size:0.78rem;margin-top:2px">at witness: ' + esc(o.witness) + '</div></div>';
    }}
    const branchHtml = c.branches ? '<div class="insp-block"><div style="color:#94a3b8;font-size:0.76rem">Active branches / status</div><code>' + esc(c.branches) + '</code></div>' : '';
    const citeHtml = c.citations ? '<div class="insp-block"><div style="color:#94a3b8;font-size:0.76rem">Citations</div><code>' + esc(c.citations) + '</code></div>' : '';
    el.innerHTML =
      '<div class="insp-title">Exact Polytope Inspector</div>' +
      '<div class="insp-big"><span class="swatch" style="width:13px;height:13px;background:' + esc(c.color) + '"></span>' + esc(c.id) + '</div>' +
      '<div class="insp-block">' +
        '<div class="insp-kv"><span>Role</span><code>' + esc(c.role) + '</code></div>' +
        '<div class="insp-kv"><span>Area Share</span><code>' + esc(c.area_pct) + '</code></div>' +
        '<div class="insp-kv"><span>Exact Area</span><code>' + esc(c.area) + '</code></div>' +
        '<div class="insp-kv"><span>Witness</span><code>' + esc(c.witness_exact) + '</code></div>' +
        '<div class="insp-kv"><span>Height (' + esc(SCENE.axis_z) + ')</span><code>' + esc(c.z_exact) + '</code></div>' +
      '</div>' +
      '<div class="insp-block"><div style="color:#94a3b8;font-size:0.76rem">Exact Outputs</div>' + outsHtml + '</div>' +
      branchHtml + citeHtml +
      '<div class="insp-block"><div style="color:#94a3b8;font-size:0.76rem">Convex Vertices (CCW)</div><code style="word-break:break-word">' + esc(c.vertices) + '</code></div>';
  }}

  // Build static triangle & line geometry buffers.
  function buildGeometry() {{
    const triPos = [], triNorm = [], triCol = [];
    const linePos = [], lineCol = [];

    // Subtle floor grid at y = 0 in [-1, 1] x [-1, 1].
    const gridCol = [0.14, 0.23, 0.38, 0.55];
    for (let k = -4; k <= 4; k++) {{
      const t = k / 4;
      linePos.push(-1, 0, t, 1, 0, t, t, 0, -1, t, 0, 1);
      lineCol.push(...gridCol, ...gridCol, ...gridCol, ...gridCol);
    }}
    // Axis spines: X cyan, Y violet, Z amber.
    linePos.push(-1.08, 0, 1.05, 1.08, 0, 1.05);
    lineCol.push(0.13, 0.83, 0.93, 0.95, 0.13, 0.83, 0.93, 0.95);
    linePos.push(-1.05, 0, 1.08, -1.05, 0, -1.08);
    lineCol.push(0.65, 0.55, 0.98, 0.95, 0.65, 0.55, 0.98, 0.95);
    linePos.push(-1.05, 0, 1.05, -1.05, 1.08, 1.05);
    lineCol.push(0.96, 0.62, 0.04, 0.95, 0.96, 0.62, 0.04, 0.95);

    for (let ci = 0; ci < SCENE.cells.length; ci++) {{
      const c = SCENE.cells[ci];
      const isSel = ci === selectedIdx;
      const isHov = ci === hoveredIdx;
      const alpha = c.role === 'infeasible' ? 0.56 : (isSel ? 0.95 : (isHov ? 0.90 : 0.78));
      const baseCol = hexToRgba(c.color, alpha);
      const wallCol = [baseCol[0] * 0.68, baseCol[1] * 0.68, baseCol[2] * 0.76, alpha * 0.92];
      const top = c.pts.map(toWorld);
      const n = top.length;
      if (n < 3) continue;

      // Top face triangle fan with exact plane normal.
      const p0 = top[0];
      for (let i = 1; i + 1 < n; i++) {{
        const p1 = top[i], p2 = top[i + 1];
        const ux = p1[0] - p0[0], uy = p1[1] - p0[1], uz = p1[2] - p0[2];
        const vx = p2[0] - p0[0], vy = p2[1] - p0[1], vz = p2[2] - p0[2];
        let nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
        if (ny < 0) {{ nx = -nx; ny = -ny; nz = -nz; }}
        const nl = Math.hypot(nx, ny, nz) || 1;
        nx /= nl; ny /= nl; nz /= nl;
        triPos.push(...p0, ...p1, ...p2);
        triNorm.push(nx, ny, nz, nx, ny, nz, nx, ny, nz);
        triCol.push(...baseCol, ...baseCol, ...baseCol);
      }}

      // Side cliff walls + wireframe edges.
      const edgeCol = isSel
        ? [1.0, 1.0, 1.0, 1.0]
        : (c.role === 'optimal' || c.role === 'plateau'
          ? [0.98, 0.80, 0.08, 0.96]
          : (c.role === 'pareto' ? [0.75, 0.58, 0.99, 0.9] : [0.42, 0.84, 0.96, 0.55]));

      for (let i = 0; i < n; i++) {{
        const a = top[i], b = top[(i + 1) % n];
        const a0 = [a[0], 0, a[2]], b0 = [b[0], 0, b[2]];
        const dx = b[0] - a[0], dz = b[2] - a[2];
        // Polygon vertices are CCW in (x, y) and toWorld maps [x, y, z] -> [x, z, -y]
        // (CW in XZ from +Y), so the outward side-wall normal is (-dz, 0, dx).
        let nx = -dz, nz = dx;
        const nl = Math.hypot(nx, nz) || 1;
        nx /= nl; nz /= nl;
        triPos.push(...a0, ...b0, ...b, ...a0, ...b, ...a);
        for (let k = 0; k < 6; k++) {{
          triNorm.push(nx, 0.05, nz);
          triCol.push(...wallCol);
        }}
        if (showWire || isSel || isHov || c.role === 'optimal' || c.role === 'plateau') {{
          linePos.push(...a, ...b, ...a0, ...a);
          lineCol.push(...edgeCol, ...edgeCol, edgeCol[0]*0.6, edgeCol[1]*0.6, edgeCol[2]*0.6, edgeCol[3]*0.55, edgeCol[0]*0.6, edgeCol[1]*0.6, edgeCol[2]*0.6, edgeCol[3]*0.55);
        }}
      }}
    }}

    // Max-margin safety box footprint overlay (tune2d_3d).
    if (SCENE.margin_box) {{
      const mb = SCENE.margin_box;
      const y = mb.z + 0.012;
      const corners = [
        toWorld([mb.x0, mb.y0, y]),
        toWorld([mb.x1, mb.y0, y]),
        toWorld([mb.x1, mb.y1, y]),
        toWorld([mb.x0, mb.y1, y])
      ];
      const mc = [0.22, 0.74, 0.97, 1.0];
      for (let i = 0; i < 4; i++) {{
        const a = corners[i], b = corners[(i + 1) % 4];
        linePos.push(...a, ...b);
        lineCol.push(...mc, ...mc);
      }}
    }}

    // Luminous beacons (optimum, max-margin witness, flip start/target, Pareto).
    for (const b of SCENE.beacons) {{
      const w = toWorld(b.pos);
      const topY = w[1] + 0.34;
      const col = hexToRgba(b.color, 1.0);
      linePos.push(w[0], w[1], w[2], w[0], topY, w[2]);
      lineCol.push(...col, 1, 1, 1, 1);
      const segs = 16, r = 0.045;
      for (let s = 0; s < segs; s++) {{
        const a0 = (s / segs) * Math.PI * 2;
        const a1 = ((s + 1) / segs) * Math.PI * 2;
        linePos.push(w[0] + Math.cos(a0)*r, topY, w[2] + Math.sin(a0)*r, w[0] + Math.cos(a1)*r, topY, w[2] + Math.sin(a1)*r);
        lineCol.push(...col, ...col);
      }}
    }}

    // Parabolic counterfactual flip flight arc (cyan -> amber).
    if (SCENE.flip_arc) {{
      const p0 = toWorld(SCENE.flip_arc.from);
      const p1 = toWorld(SCENE.flip_arc.to);
      const steps = 28;
      const peak = Math.max(p0[1], p1[1]) + 0.42;
      for (let s = 0; s < steps; s++) {{
        const t0 = s / steps, t1 = (s + 1) / steps;
        const q = (t) => [
          p0[0] + (p1[0] - p0[0]) * t,
          (1 - t) * (1 - t) * p0[1] + 2 * (1 - t) * t * peak + t * t * p1[1],
          p0[2] + (p1[2] - p0[2]) * t
        ];
        const a = q(t0), b = q(t1);
        linePos.push(...a, ...b);
        lineCol.push(0.13 + 0.83*t0, 0.83 - 0.21*t0, 0.93 - 0.89*t0, 1.0, 0.13 + 0.83*t1, 0.83 - 0.21*t1, 0.93 - 0.89*t1, 1.0);
      }}
    }}

    return {{
      triPos: new Float32Array(triPos),
      triNorm: new Float32Array(triNorm),
      triCol: new Float32Array(triCol),
      linePos: new Float32Array(linePos),
      lineCol: new Float32Array(lineCol)
    }};
  }}

  const gl = canvas.getContext('webgl2', {{ antialias: true, alpha: true }});
  let renderFn = null;

  if (gl) {{
    try {{
      const vsLit = `#version 300 es
        in vec3 aPos;
        in vec3 aNorm;
        in vec4 aCol;
        uniform mat4 uMVP;
        out vec3 vNorm;
        out vec4 vCol;
        out vec3 vPos;
        void main() {{
          vNorm = aNorm;
          vCol = aCol;
          vPos = aPos;
          gl_Position = uMVP * vec4(aPos, 1.0);
        }}`;
      const fsLit = `#version 300 es
        precision mediump float;
        in vec3 vNorm;
        in vec4 vCol;
        in vec3 vPos;
        uniform vec3 uEye;
        out vec4 outColor;
        void main() {{
          vec3 n = normalize(vNorm);
          vec3 l1 = normalize(vec3(0.55, 0.95, 0.45));
          vec3 l2 = normalize(vec3(-0.65, 0.40, -0.55));
          float d1 = max(dot(n, l1), 0.0);
          float d2 = max(dot(n, l2), 0.0);
          vec3 v = normalize(uEye - vPos);
          float ndv = clamp(dot(n, v), 0.0, 1.0);
          float rim = pow(1.0 - ndv, 2.6) * 0.28;
          vec3 lit = vCol.rgb * (0.42 + 0.56 * d1 + 0.22 * d2) + vec3(0.14, 0.72, 0.92) * rim;
          outColor = vec4(lit, vCol.a);
        }}`;
      const vsLine = `#version 300 es
        in vec3 aPos;
        in vec4 aCol;
        uniform mat4 uMVP;
        out vec4 vCol;
        void main() {{
          vCol = aCol;
          gl_Position = uMVP * vec4(aPos, 1.0);
        }}`;
      const fsLine = `#version 300 es
        precision mediump float;
        in vec4 vCol;
        out vec4 outColor;
        void main() {{ outColor = vCol; }}`;

      function compile(type, src) {{
        const s = gl.createShader(type);
        gl.shaderSource(s, src);
        gl.compileShader(s);
        if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
        return s;
      }}
      function link(vs, fs) {{
        const p = gl.createProgram();
        gl.attachShader(p, compile(gl.VERTEX_SHADER, vs));
        gl.attachShader(p, compile(gl.FRAGMENT_SHADER, fs));
        gl.linkProgram(p);
        if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
        return p;
      }}

      const progLit = link(vsLit, fsLit);
      const progLine = link(vsLine, fsLine);
      const bufTriPos = gl.createBuffer(), bufTriNorm = gl.createBuffer(), bufTriCol = gl.createBuffer();
      const bufLinePos = gl.createBuffer(), bufLineCol = gl.createBuffer();
      pill.textContent = 'WebGL2 · Exact i128 Geometry';

      renderFn = function drawWebGL() {{
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const rect = canvas.getBoundingClientRect();
        const w = Math.max(Math.round(rect.width * dpr), 1);
        const h = Math.max(Math.round(rect.height * dpr), 1);
        if (canvas.width !== w || canvas.height !== h) {{
          canvas.width = w;
          canvas.height = h;
        }}
        gl.viewport(0, 0, w, h);
        gl.clearColor(0.024, 0.035, 0.067, 1.0);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
        gl.enable(gl.DEPTH_TEST);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

        const geom = buildGeometry();
        const {{ mvp, eye }} = currentMVP(w, h);

        if (geom.triPos.length > 0) {{
          gl.useProgram(progLit);
          gl.uniformMatrix4fv(gl.getUniformLocation(progLit, 'uMVP'), false, mvp);
          gl.uniform3fv(gl.getUniformLocation(progLit, 'uEye'), new Float32Array(eye));

          const locP = gl.getAttribLocation(progLit, 'aPos');
          gl.bindBuffer(gl.ARRAY_BUFFER, bufTriPos);
          gl.bufferData(gl.ARRAY_BUFFER, geom.triPos, gl.DYNAMIC_DRAW);
          gl.enableVertexAttribArray(locP);
          gl.vertexAttribPointer(locP, 3, gl.FLOAT, false, 0, 0);

          const locN = gl.getAttribLocation(progLit, 'aNorm');
          gl.bindBuffer(gl.ARRAY_BUFFER, bufTriNorm);
          gl.bufferData(gl.ARRAY_BUFFER, geom.triNorm, gl.DYNAMIC_DRAW);
          gl.enableVertexAttribArray(locN);
          gl.vertexAttribPointer(locN, 3, gl.FLOAT, false, 0, 0);

          const locC = gl.getAttribLocation(progLit, 'aCol');
          gl.bindBuffer(gl.ARRAY_BUFFER, bufTriCol);
          gl.bufferData(gl.ARRAY_BUFFER, geom.triCol, gl.DYNAMIC_DRAW);
          gl.enableVertexAttribArray(locC);
          gl.vertexAttribPointer(locC, 4, gl.FLOAT, false, 0, 0);

          gl.drawArrays(gl.TRIANGLES, 0, geom.triPos.length / 3);
        }}

        if (geom.linePos.length > 0) {{
          gl.useProgram(progLine);
          gl.uniformMatrix4fv(gl.getUniformLocation(progLine, 'uMVP'), false, mvp);

          const locLP = gl.getAttribLocation(progLine, 'aPos');
          gl.bindBuffer(gl.ARRAY_BUFFER, bufLinePos);
          gl.bufferData(gl.ARRAY_BUFFER, geom.linePos, gl.DYNAMIC_DRAW);
          gl.enableVertexAttribArray(locLP);
          gl.vertexAttribPointer(locLP, 3, gl.FLOAT, false, 0, 0);

          const locLC = gl.getAttribLocation(progLine, 'aCol');
          gl.bindBuffer(gl.ARRAY_BUFFER, bufLineCol);
          gl.bufferData(gl.ARRAY_BUFFER, geom.lineCol, gl.DYNAMIC_DRAW);
          gl.enableVertexAttribArray(locLC);
          gl.vertexAttribPointer(locLC, 4, gl.FLOAT, false, 0, 0);

          gl.drawArrays(gl.LINES, 0, geom.linePos.length / 3);
        }}
      }};
    }} catch (_glErr) {{
      // Replace canvas before falling back so getContext('2d') succeeds cleanly.
      const fresh = canvas.cloneNode(false);
      if (canvas.parentNode) canvas.parentNode.replaceChild(fresh, canvas);
      canvas = fresh;
      renderFn = null;
    }}
  }}
  if (!renderFn) {{
    // Graceful 2D Canvas 3D projection fallback when WebGL2 is unavailable.
    pill.textContent = 'Canvas 2D 3D-Fallback · Exact Geometry';
    const ctx = canvas.getContext('2d');
    renderFn = function drawFallback() {{
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const rect = canvas.getBoundingClientRect();
      const w = Math.max(Math.round(rect.width * dpr), 1);
      const h = Math.max(Math.round(rect.height * dpr), 1);
      if (canvas.width !== w || canvas.height !== h) {{
        canvas.width = w;
        canvas.height = h;
      }}
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.fillStyle = '#060911';
      ctx.fillRect(0, 0, w, h);
      const {{ mvp }} = currentMVP(w, h);
      const faces = [];
      for (let i = 0; i < SCENE.cells.length; i++) {{
        const c = SCENE.cells[i];
        const pts = c.pts.map(p => projectPt(mvp, w, h, toWorld(p))).filter(Boolean);
        if (pts.length < 3) continue;
        const depth = pts.reduce((s, p) => s + p[2], 0) / pts.length;
        faces.push({{ i, c, pts, depth }});
      }}
      faces.sort((a, b) => b.depth - a.depth);
      for (const f of faces) {{
        ctx.beginPath();
        ctx.moveTo(f.pts[0][0], f.pts[0][1]);
        for (let k = 1; k < f.pts.length; k++) ctx.lineTo(f.pts[k][0], f.pts[k][1]);
        ctx.closePath();
        ctx.fillStyle = f.c.color;
        ctx.globalAlpha = f.i === selectedIdx ? 0.92 : 0.72;
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.strokeStyle = f.i === selectedIdx ? '#ffffff' : '#38bdf8';
        ctx.lineWidth = f.i === selectedIdx ? 2.5 * dpr : 1 * dpr;
        ctx.stroke();
      }}
    }};
  }}

  function redraw() {{ if (renderFn) renderFn(); }}

  // Pointer orbit / pan / click-pick controls.
  let drag = null;
  canvas.addEventListener('pointerdown', (e) => {{
    canvas.setPointerCapture(e.pointerId);
    drag = {{ x: e.clientX, y: e.clientY, sx: e.clientX, sy: e.clientY, pan: e.shiftKey || e.button === 2 }};
  }});
  canvas.addEventListener('contextmenu', (e) => e.preventDefault());
  canvas.addEventListener('pointermove', (e) => {{
    if (drag) {{
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      drag.x = e.clientX;
      drag.y = e.clientY;
      if (drag.pan) {{
        cam.panX -= dx * 0.004;
        cam.panY += dy * 0.004;
      }} else {{
        cam.yaw -= dx * 0.008;
        cam.pitch = Math.max(0.08, Math.min(1.52, cam.pitch + dy * 0.008));
      }}
      redraw();
    }} else {{
      const hit = pickCellAt(e.clientX, e.clientY);
      if (hit !== hoveredIdx) {{
        hoveredIdx = hit;
        canvas.style.cursor = hit >= 0 ? 'pointer' : 'grab';
        redraw();
      }}
    }}
  }});
  canvas.addEventListener('pointerup', (e) => {{
    if (drag && Math.hypot(e.clientX - drag.sx, e.clientY - drag.sy) < 5) {{
      const hit = pickCellAt(e.clientX, e.clientY);
      if (hit >= 0) {{
        selectedIdx = hit;
        updateInspector(selectedIdx);
        redraw();
      }}
    }}
    drag = null;
  }});
  canvas.addEventListener('wheel', (e) => {{
    e.preventDefault();
    cam.dist = Math.max(1.4, Math.min(9.0, cam.dist * (1 + e.deltaY * 0.0012)));
    redraw();
  }}, {{ passive: false }});

  function setPreset(yaw, pitch, dist, btnId) {{
    cam.yaw = yaw; cam.pitch = pitch; cam.dist = dist; cam.panX = 0; cam.panY = -0.18;
    ['btn-orbit', 'btn-top', 'btn-side'].forEach(id => document.getElementById(id).classList.toggle('active', id === btnId));
    redraw();
  }}
  document.getElementById('btn-orbit').addEventListener('click', () => setPreset(-0.68, 0.62, 3.35, 'btn-orbit'));
  document.getElementById('btn-top').addEventListener('click', () => setPreset(0.0, 1.50, 3.1, 'btn-top'));
  document.getElementById('btn-side').addEventListener('click', () => setPreset(-0.08, 0.16, 3.2, 'btn-side'));
  document.getElementById('btn-wire').addEventListener('click', (e) => {{
    showWire = !showWire;
    e.currentTarget.classList.toggle('active', showWire);
    redraw();
  }});
  document.getElementById('btn-reset').addEventListener('click', () => setPreset(-0.68, 0.62, 3.35, 'btn-orbit'));

  document.querySelectorAll('.cell-row').forEach(row => {{
    row.addEventListener('click', () => {{
      selectedIdx = Number(row.dataset.idx);
      updateInspector(selectedIdx);
      redraw();
    }});
  }});

  window.addEventListener('resize', redraw);
  if (selectedIdx >= 0) updateInspector(selectedIdx);
  redraw();
}})();
</script>
</body>
</html>
"##,
        page_title = page_title,
        heading = heading,
        subtitle_html = subtitle_html,
        banners_html = banners_html,
        legend_html = legend_html,
        table_head_html = table_head_html,
        rows_html = rows_html,
        js_esc = JS_HTML_ESCAPE,
        scene_json = scene_json,
        default_idx = default_idx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibrate::{parse_labeled_jsonl, TuneConstraints, TuneObjective};
    use crate::engine::StateInput;
    use crate::optimize::{flip_2d, optimize_2d, Constraint, OptDirection};
    use crate::poly2d::{discretize_2d, Point2D, DEFAULT_MAX_CELLS_2D};
    use crate::tune2d::{tune_2d, DEFAULT_MAX_TUNE_CELLS_2D};
    use graphula_ir::FormulaGraph;

    #[test]
    fn atlas_2d_3d_html_is_zero_cdn_webgl2_with_opt_and_flip_overlays() {
        let g = FormulaGraph::from_json_str(include_str!(
            "../../../fixtures/derived-categorization.json"
        ))
        .expect("derived fixture");
        let lo = Rational::ZERO;
        let hi = Rational::from_int(100);
        let st = StateInput::default();
        let outs = vec!["composite_risk".to_string(), "verdict".to_string()];

        let atlas = discretize_2d(
            &g,
            "anomaly_score",
            lo,
            hi,
            "trust_score",
            lo,
            hi,
            &st,
            &outs,
            DEFAULT_MAX_CELLS_2D,
        )
        .expect("atlas2d");
        let opt = optimize_2d(
            &g,
            "anomaly_score",
            lo,
            hi,
            "trust_score",
            lo,
            hi,
            &st,
            "composite_risk",
            OptDirection::Maximize,
            &[],
            &outs,
            DEFAULT_MAX_CELLS_2D,
        )
        .expect("opt2d");
        let target = Constraint::parse_for_graph("verdict==allow", &g).expect("target");
        let flip = flip_2d(
            &g,
            "anomaly_score",
            lo,
            hi,
            "trust_score",
            lo,
            hi,
            Point2D {
                x: Rational::from_int(90),
                y: Rational::from_int(10),
            },
            Rational::ONE,
            Rational::ONE,
            &st,
            &[target],
            &outs,
            DEFAULT_MAX_CELLS_2D,
            None,
        )
        .expect("flip2d");

        let html = render_atlas_2d_3d_html(&atlas, Some("composite_risk"), Some(&opt), Some(&flip));
        assert!(
            !html.contains("http://"),
            "unexpected http:// URL in 3D HTML"
        );
        assert!(
            !html.contains("https://"),
            "unexpected https:// URL in 3D HTML"
        );
        assert!(html.contains("<canvas id=\"gl-canvas\""));
        assert!(html.contains("getContext('webgl2'"));
        assert!(html.contains("#version 300 es"));
        assert!(html.contains("\"mode\":\"atlas2d_3d\""));
        assert!(html.contains("\"kind\":\"optimum\""));
        assert!(html.contains("\"kind\":\"flip_target\""));
        assert!(html.contains("function esc(v)"));
        assert!(
            html.contains("let nx = -dz, nz = dx;"),
            "side-wall normal must point outward after CCW (x,y) -> (x,z,-y) world mapping"
        );
        assert!(
            html.contains("float ndv = clamp(dot(n, v), 0.0, 1.0);"),
            "Fresnel pow base must clamp dot(n, v) to [0, 1] under mediump float"
        );
        assert!(
            html.contains("catch (_glErr)"),
            "WebGL2 shader setup must fall back to Canvas 2D on driver failure"
        );

        // Verify the outward normal sign formula directly on a CCW unit square mapped via toWorld.
        let ccw_square = [(0.0_f64, 0.0_f64), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let world: Vec<(f64, f64)> = ccw_square.iter().map(|&(x, y)| (x, -y)).collect();
        let cx = world.iter().map(|p| p.0).sum::<f64>() / 4.0;
        let cz = world.iter().map(|p| p.1).sum::<f64>() / 4.0;
        for i in 0..4 {
            let a = world[i];
            let b = world[(i + 1) % 4];
            let dx = b.0 - a.0;
            let dz = b.1 - a.1;
            let (nx, nz) = (-dz, dx);
            let mx = (a.0 + b.0) * 0.5 - cx;
            let mz = (a.1 + b.1) * 0.5 - cz;
            assert!(
                nx * mx + nz * mz > 0.0,
                "edge {} normal ({},{}) points inward relative to centroid offset ({},{})",
                i,
                nx,
                nz,
                mx,
                mz
            );
        }
    }

    #[test]
    fn atlas_2d_3d_html_escapes_xss_and_handles_infeasible_constant_z_negative_and_refusals() {
        let payload = "</script><img src=x onerror=alert(1)>\"'";
        let json = format!(
            r#"{{
              "schema": "graphula/v1",
              "id": {id},
              "title": "XSS & Edge 3D Graph",
              "params": [
                {{"name": {ax}, "min": "-50", "max": "-10", "default": "-30"}},
                {{"name": {ay}, "min": "-40", "max": "-5", "default": "-20"}}
              ],
              "circumstances": [],
              "nodes": [
                {{
                  "id": {zn},
                  "citations": [{cit}],
                  "expr": {{
                    "op": "when",
                    "label": {lbl},
                    "cond": {{"op": "cmp", "cmp": "<", "lhs": {{"op": "param", "name": {ax}}}, "rhs": {{"op": "const", "value": "-30"}}}},
                    "then": {{"op": "outside_scope", "boundary": {bnd}}},
                    "else": {{"op": "const", "value": "42"}}
                  }}
                }},
                {{
                  "id": "clean_gate",
                  "expr": {{"op": "const", "value": "42"}}
                }}
              ]
            }}"#,
            id = graphula_ir::JsonValue::Str(payload.to_string()).to_compact_string(),
            ax = graphula_ir::JsonValue::Str(format!("ax_{}", payload)).to_compact_string(),
            ay = graphula_ir::JsonValue::Str(format!("ay_{}", payload)).to_compact_string(),
            zn = graphula_ir::JsonValue::Str(format!("zn_{}", payload)).to_compact_string(),
            cit = graphula_ir::JsonValue::Str(format!("cit:{}", payload)).to_compact_string(),
            lbl = graphula_ir::JsonValue::Str(format!("lbl:{}", payload)).to_compact_string(),
            bnd = graphula_ir::JsonValue::Str(format!("bnd:{}", payload)).to_compact_string(),
        );
        let g = FormulaGraph::from_json_str(&json).expect("edge graph");
        let ax = format!("ax_{}", payload);
        let ay = format!("ay_{}", payload);
        let zn = format!("zn_{}", payload);
        let st = StateInput::default();
        let outs = vec![zn.clone()];

        let atlas = discretize_2d(
            &g,
            &ax,
            Rational::from_int(-50),
            Rational::from_int(-10),
            &ay,
            Rational::from_int(-40),
            Rational::from_int(-5),
            &st,
            &outs,
            DEFAULT_MAX_CELLS_2D,
        )
        .expect("atlas2d");
        let bad_constraint = Constraint::parse_for_graph("clean_gate>1000", &g).unwrap();
        let opt_infeas = optimize_2d(
            &g,
            &ax,
            Rational::from_int(-50),
            Rational::from_int(-10),
            &ay,
            Rational::from_int(-40),
            Rational::from_int(-5),
            &st,
            &zn,
            OptDirection::Maximize,
            std::slice::from_ref(&bad_constraint),
            &outs,
            DEFAULT_MAX_CELLS_2D,
        )
        .expect("infeasible opt2d");
        assert!(opt_infeas.best.is_none());

        let flip_infeas = flip_2d(
            &g,
            &ax,
            Rational::from_int(-50),
            Rational::from_int(-10),
            &ay,
            Rational::from_int(-40),
            Rational::from_int(-5),
            Point2D {
                x: Rational::from_int(-20),
                y: Rational::from_int(-20),
            },
            Rational::ONE,
            Rational::ONE,
            &st,
            &[bad_constraint],
            &outs,
            DEFAULT_MAX_CELLS_2D,
            None,
        )
        .expect("infeasible flip2d");
        assert!(flip_infeas.best.is_none());

        let html =
            render_atlas_2d_3d_html(&atlas, Some(&zn), Some(&opt_infeas), Some(&flip_infeas));
        assert!(!html.contains("<img src=x onerror=alert(1)>"));
        assert!(!html.contains("</script><img"));
        assert!(!html.contains("http://") && !html.contains("https://"));
        assert!(html.contains("No feasible 2D optimum"));
        assert!(html.contains("No feasible 2D flip"));
        // Refusal regime pinned to flat floor 0.060000; constant numeric regime mapped to midpoint 0.520000.
        assert!(html.contains("0.060000"), "missing flat refusal floor");
        assert!(
            html.contains("0.520000"),
            "missing span==0 constant numeric Z height"
        );
    }

    #[test]
    fn tune_2d_3d_html_handles_cost_objective_with_zero_max_cost() {
        let g =
            FormulaGraph::from_json_str(include_str!("../../../fixtures/brand-impersonation.json"))
                .expect("brand fixture");
        let recs = parse_labeled_jsonl(include_str!(
            "../../../fixtures/brand-impersonation-labeled.jsonl"
        ))
        .expect("labeled records");
        let mut rep = tune_2d(
            &g,
            "impersonation_threshold",
            Rational::from_int(20),
            Rational::from_int(95),
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &recs,
            "verdict",
            "impersonation",
            TuneObjective::Cost,
            Rational::ZERO,
            Rational::ZERO,
            &TuneConstraints::default(),
            DEFAULT_MAX_TUNE_CELLS_2D,
        )
        .expect("tune2d cost=0");
        assert_eq!(rep.objective, TuneObjective::Cost);
        // Ensure zero max_cost never panics or divides by zero.
        for c in &mut rep.cells {
            c.weighted_cost = Rational::ZERO;
        }
        let html = render_tune_2d_3d_html(&rep);
        assert!(html.contains("\"mode\":\"tune2d_3d\""));
        assert!(html.contains("0.920000"));
        assert!(!html.contains("NaN"));
    }

    #[test]
    fn tune_2d_3d_html_is_zero_cdn_and_escapes_xss_and_handles_unlisted_cells() {
        let g =
            FormulaGraph::from_json_str(include_str!("../../../fixtures/brand-impersonation.json"))
                .expect("brand fixture");
        let recs = parse_labeled_jsonl(include_str!(
            "../../../fixtures/brand-impersonation-labeled.jsonl"
        ))
        .expect("labeled records");
        let mut rep = tune_2d(
            &g,
            "impersonation_threshold",
            Rational::from_int(20),
            Rational::from_int(95),
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &recs,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &TuneConstraints::default(),
            DEFAULT_MAX_TUNE_CELLS_2D,
        )
        .expect("tune2d");

        let html = render_tune_2d_3d_html(&rep);
        assert!(!html.contains("http://"));
        assert!(!html.contains("https://"));
        assert!(html.contains("\"mode\":\"tune2d_3d\""));
        assert!(html.contains("\"kind\":\"optimum\""));
        assert!(html.contains("\"margin_box\":{"));

        // Inject XSS payload into graph_id & simulate !cells_listed large-arrangement fallback.
        rep.graph_id = "</script><img src=x onerror=alert(1)>".to_string();
        rep.cells_listed = false;
        rep.cells.clear();
        let html_unlisted = render_tune_2d_3d_html(&rep);
        assert!(!html_unlisted.contains("<img src=x onerror=alert(1)>"));
        assert!(!html_unlisted.contains("</script><img"));
        assert!(html_unlisted.contains("listing limit"));
        assert!(html_unlisted.contains("\"cells\":[{"));
    }
}
